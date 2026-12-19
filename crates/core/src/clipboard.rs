use crate::db::{StateStore, StoredPeer};
use crate::discovery::PeerRegistry;
use crate::error::{ArgoError, Result};
use crate::identity::DeviceIdentity;
use crate::pairing::format_host;
use crate::tls::{build_pinned_client_config, build_reqwest_client};
use crate::types::{
    ArgoEvent, ClipboardItem, ClipboardPushRequest, ClipboardPushResponse, ClipboardSyncResult,
    IncomingPolicy, TransferDirection, DEFAULT_TRANSFER_PORT, MAX_CLIPBOARD_BYTES,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::broadcast;
use uuid::Uuid;

const RECENT_HASH_TTL: Duration = Duration::from_secs(30);

struct ClipboardSyncState {
    last_hash: Option<String>,
    recent_hashes: HashMap<String, Instant>,
}

impl ClipboardSyncState {
    fn new() -> Self {
        Self {
            last_hash: None,
            recent_hashes: HashMap::new(),
        }
    }

    fn prune(&mut self) {
        let now = Instant::now();
        self.recent_hashes
            .retain(|_, ts| now.duration_since(*ts) <= RECENT_HASH_TTL);
    }

    fn record(&mut self, hash: &str) {
        self.prune();
        self.last_hash = Some(hash.to_string());
        self.recent_hashes.insert(hash.to_string(), Instant::now());
    }
}

#[derive(Clone)]
pub struct ClipboardManager {
    identity: DeviceIdentity,
    db: StateStore,
    registry: PeerRegistry,
    events: broadcast::Sender<ArgoEvent>,
    state: Arc<Mutex<ClipboardSyncState>>,
}

impl ClipboardManager {
    pub fn new(
        identity: DeviceIdentity,
        db: StateStore,
        registry: PeerRegistry,
        events: broadcast::Sender<ArgoEvent>,
    ) -> Self {
        Self {
            identity,
            db,
            registry,
            events,
            state: Arc::new(Mutex::new(ClipboardSyncState::new())),
        }
    }

    pub fn mark_local_hash(&self, text: &str) {
        if text.is_empty() {
            return;
        }
        let hash = blake3::hash(text.as_bytes()).to_hex().to_string();
        self.state.lock().unwrap().record(&hash);
    }

    pub fn handle_incoming(
        &self,
        peer: &StoredPeer,
        req: ClipboardPushRequest,
    ) -> Result<ClipboardPushResponse> {
        if req.text.is_empty() {
            return Err(ArgoError::Protocol("clipboard text cannot be empty".into()));
        }
        if req.text.len() > MAX_CLIPBOARD_BYTES {
            return Err(ArgoError::Protocol(format!(
                "clipboard text exceeds max size ({} bytes)",
                MAX_CLIPBOARD_BYTES
            )));
        }

        let settings = self.db.get_settings()?;
        if peer.incoming_policy == IncomingPolicy::Block
            || !peer.clipboard_sync
            || !settings.clipboard_sync_enabled
        {
            return Err(ArgoError::TransferRejected(
                "Clipboard sync disabled or blocked".into(),
            ));
        }

        let hash = blake3::hash(req.text.as_bytes()).to_hex().to_string();
        if !req.content_hash.is_empty() && req.content_hash != hash {
            return Err(ArgoError::ChecksumMismatch("clipboard".into()));
        }

        {
            let mut st = self.state.lock().unwrap();
            st.prune();
            if st.last_hash.as_deref() == Some(hash.as_str()) {
                return Ok(ClipboardPushResponse {
                    accepted: true,
                    duplicate: true,
                });
            }
            st.record(&hash);
        }

        let item = ClipboardItem {
            id: if req.id.is_empty() {
                Uuid::new_v4().to_string()
            } else {
                req.id
            },
            peer_id: peer.device_id.clone(),
            peer_name: peer.name.clone(),
            direction: TransferDirection::Receive,
            text: req.text,
            content_hash: hash,
            created_at: chrono::Utc::now().timestamp(),
        };

        self.db.insert_clipboard_item(&item)?;
        let _ = self
            .events
            .send(ArgoEvent::ClipboardReceived { item });

        Ok(ClipboardPushResponse {
            accepted: true,
            duplicate: false,
        })
    }

    pub async fn push_local(
        &self,
        text: String,
        target_peer_id: Option<&str>,
        auto: bool,
    ) -> Result<ClipboardSyncResult> {
        if text.is_empty() {
            return Err(ArgoError::Protocol("clipboard text cannot be empty".into()));
        }
        if text.len() > MAX_CLIPBOARD_BYTES {
            return Err(ArgoError::Protocol(format!(
                "clipboard text exceeds max size ({} bytes)",
                MAX_CLIPBOARD_BYTES
            )));
        }

        let hash = blake3::hash(text.as_bytes()).to_hex().to_string();

        if auto {
            let settings = self.db.get_settings()?;
            if !settings.clipboard_sync_enabled {
                return Ok(ClipboardSyncResult {
                    item: None,
                    delivered_to: vec![],
                    failed_peers: vec![],
                });
            }
            let mut st = self.state.lock().unwrap();
            st.prune();
            if st.last_hash.as_deref() == Some(hash.as_str()) {
                return Ok(ClipboardSyncResult {
                    item: None,
                    delivered_to: vec![],
                    failed_peers: vec![],
                });
            }
            st.record(&hash);
        } else {
            self.state.lock().unwrap().record(&hash);
        }

        let targets = self.resolve_targets(target_peer_id)?;
        if targets.is_empty() {
            if auto {
                return Ok(ClipboardSyncResult {
                    item: None,
                    delivered_to: vec![],
                    failed_peers: vec![],
                });
            }
            return Ok(ClipboardSyncResult {
                item: None,
                delivered_to: vec![],
                failed_peers: vec![],
            });
        }

        let id = Uuid::new_v4().to_string();
        let now = chrono::Utc::now().timestamp();
        let payload = ClipboardPushRequest {
            id: id.clone(),
            mime_type: "text/plain".into(),
            text: text.clone(),
            content_hash: hash.clone(),
            timestamp: now,
        };

        let mut handles = Vec::with_capacity(targets.len());
        for (peer, host, port) in targets {
            let identity = self.identity.clone();
            let req_body = payload.clone();
            handles.push(tokio::spawn(async move {
                let name = peer.name.clone();
                let res = send_clipboard_to_peer(&identity, &peer, &host, port, &req_body).await;
                (name, res)
            }));
        }

        let mut delivered_to = Vec::new();
        let mut failed_peers = Vec::new();
        for handle in handles {
            match handle.await {
                Ok((name, Ok(()))) => delivered_to.push(name),
                Ok((name, Err(e))) => failed_peers.push(format!("{name}: {e}")),
                Err(e) => failed_peers.push(format!("task error: {e}")),
            }
        }

        let item = if !delivered_to.is_empty() || !auto {
            let peer_label = if delivered_to.len() == 1 {
                delivered_to[0].clone()
            } else if delivered_to.is_empty() {
                "No peers reached".into()
            } else {
                format!("{} devices", delivered_to.len())
            };
            let item = ClipboardItem {
                id,
                peer_id: target_peer_id.unwrap_or("broadcast").to_string(),
                peer_name: peer_label,
                direction: TransferDirection::Send,
                text,
                content_hash: hash,
                created_at: now,
            };
            self.db.insert_clipboard_item(&item)?;
            let _ = self.events.send(ArgoEvent::ClipboardSent {
                item: item.clone(),
                delivered_count: delivered_to.len(),
            });
            Some(item)
        } else {
            None
        };

        Ok(ClipboardSyncResult {
            item,
            delivered_to,
            failed_peers,
        })
    }

    fn resolve_targets(
        &self,
        target_peer_id: Option<&str>,
    ) -> Result<Vec<(StoredPeer, String, u16)>> {
        if let Some(pid) = target_peer_id {
            let peer = self
                .db
                .get_peer(pid)?
                .ok_or_else(|| ArgoError::PeerNotPaired(pid.to_string()))?;
            let view = self.registry.get_peer_view(pid);
            let host = view
                .as_ref()
                .and_then(|v| v.ip.clone())
                .or_else(|| peer.last_ip.clone())
                .ok_or_else(|| ArgoError::PeerNotFound(format!("no IP known for {pid}")))?;
            let port = view
                .as_ref()
                .and_then(|v| v.port)
                .or(peer.last_port)
                .unwrap_or(DEFAULT_TRANSFER_PORT);
            return Ok(vec![(peer, host, port)]);
        }

        let mut out = Vec::new();
        for view in self.registry.list_peers() {
            if !view.paired || !view.online || !view.clipboard_sync {
                continue;
            }
            let Some(peer) = self.db.get_peer(&view.device_id)? else {
                continue;
            };
            let Some(host) = view.ip.or_else(|| peer.last_ip.clone()) else {
                continue;
            };
            let port = view
                .port
                .or(peer.last_port)
                .unwrap_or(DEFAULT_TRANSFER_PORT);
            out.push((peer, host, port));
        }
        Ok(out)
    }
}

async fn send_clipboard_to_peer(
    identity: &DeviceIdentity,
    peer: &StoredPeer,
    host: &str,
    port: u16,
    payload: &ClipboardPushRequest,
) -> Result<()> {
    let tls_cfg = build_pinned_client_config(identity, peer.cert_der.clone())?;
    let client = build_reqwest_client(tls_cfg)?;
    let url = format!("https://{}:{}/v1/clipboard", format_host(host), port);
    let resp = client
        .post(&url)
        .timeout(Duration::from_secs(4))
        .json(payload)
        .send()
        .await?;
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(ArgoError::Protocol(format!("HTTP {status}: {body}")));
    }
    Ok(())
}

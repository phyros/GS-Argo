use crate::browse::{
    list_local_dir, list_local_roots, local_delete, local_mkdir, local_rename, BrowseManager,
};
use crate::clipboard::ClipboardManager;
use crate::db::{StateStore, StoredPeer};
use crate::discovery::{spawn_discovery_tasks, PeerRegistry};
use crate::error::{ArgoError, Result};
use crate::identity::{
    cert_fingerprint, format_device_id, verify_cert_matches_ed25519_pubkey, DeviceIdentity,
    FileKeyStore, KeyStore,
};
use crate::pairing::{format_host, PairingManager};
use crate::server::{start_https_server, ServerState};
use crate::storage::{LocalFsStorage, LocalFsStorageProvider, StorageProvider};
use crate::tls::{
    build_pairing_client_config, build_pinned_client_config, build_reqwest_client,
    build_server_config, ensure_crypto_provider,
};
use crate::transfer::{ReceiveManager, SendManager};
use crate::types::{
    ActiveHostBrowseSession, AppSettings, ArgoConfig, ArgoEvent, BrowseDeleteRequest,
    BrowseListResponse, BrowseMkdirRequest, BrowseRenameRequest, BrowseRootsResponse,
    BrowseSessionResponse, BrowseSessionStatus, ClipboardItem, ClipboardSyncResult,
    ConflictPolicy, DeviceOs, FsEntry, IncomingPolicy,
    InfoResponse, LocalDeviceInfo, PairingStartResult, PeerView, TransferRecord,
};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
struct ClientBrowseSession {
    session_id: String,
    host: String,
    port: u16,
    peer: StoredPeer,
    client: reqwest::Client,
}

pub struct ArgoEngine {
    identity: DeviceIdentity,
    db: StateStore,
    registry: PeerRegistry,
    pairing: PairingManager,
    receive: ReceiveManager,
    send: SendManager,
    browse: BrowseManager,
    clipboard: ClipboardManager,
    client_browse: Arc<Mutex<HashMap<String, ClientBrowseSession>>>,
    events: broadcast::Sender<ArgoEvent>,
    listen_port: u16,
    cancel: CancellationToken,
}

impl ArgoEngine {
    pub async fn start(config: ArgoConfig) -> Result<Arc<Self>> {
        let key_store = FileKeyStore::new(&config.data_dir);
        Self::start_with_keystore(config, &key_store).await
    }

    pub async fn start_with_keystore(config: ArgoConfig, key_store: &dyn KeyStore) -> Result<Arc<Self>> {
        Self::start_with_providers(config, key_store, Arc::new(LocalFsStorageProvider)).await
    }

    pub async fn start_with_providers(
        config: ArgoConfig,
        key_store: &dyn KeyStore,
        storage_provider: Arc<dyn StorageProvider>,
    ) -> Result<Arc<Self>> {
        ensure_crypto_provider();
        std::fs::create_dir_all(&config.data_dir)?;
        if !config.default_download_dir.to_string_lossy().starts_with("content://") {
            std::fs::create_dir_all(&config.default_download_dir)?;
        }

        let identity = DeviceIdentity::load_or_create(&config.data_dir, key_store)?;
        let host_name = config.device_name.clone().unwrap_or_else(|| {
            hostname::get()
                .ok()
                .and_then(|s| s.into_string().ok())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Argo Device".into())
        });

        let default_settings = AppSettings {
            device_name: host_name.clone(),
            default_download_dir: config.default_download_dir.to_string_lossy().to_string(),
            default_conflict_policy: ConflictPolicy::AutoRename,
            listen_port: config.listen_port,
            launch_at_login: false,
            clipboard_sync_enabled: true,
        };

        let db = StateStore::open(config.data_dir.join("argo.db"), &default_settings)?;
        if let Some(explicit_name) = &config.device_name {
            let mut s = db.get_settings()?;
            if s.device_name != *explicit_name {
                s.device_name = explicit_name.clone();
                db.save_settings(&s)?;
            }
        }

        let (events, _) = broadcast::channel(2048);
        let registry = PeerRegistry::new(identity.device_id.clone(), db.clone(), events.clone());
        let pairing = PairingManager::new(
            identity.clone(),
            db.clone(),
            registry.clone(),
            events.clone(),
        );
        let storage = LocalFsStorage::new();
        let staging_dir = config.data_dir.join("parts");
        let _ = std::fs::create_dir_all(&staging_dir);
        let receive = ReceiveManager::new_with_provider(
            db.clone(),
            storage,
            storage_provider,
            staging_dir,
            events.clone(),
        );
        let send = SendManager::new(identity.clone(), db.clone(), events.clone());
        let browse = BrowseManager::new(events.clone());
        let clipboard = ClipboardManager::new(
            identity.clone(),
            db.clone(),
            registry.clone(),
            events.clone(),
        );

        let cancel = CancellationToken::new();
        let tls_cfg = build_server_config(&identity)?;
        let bind_port = if config.listen_port == 0 {
            0
        } else {
            db.get_settings()
                .map(|s| s.listen_port)
                .unwrap_or(config.listen_port)
        };
        let bind_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), bind_port);

        let srv_state = ServerState {
            identity: identity.clone(),
            db: db.clone(),
            pairing: pairing.clone(),
            receive: receive.clone(),
            browse: browse.clone(),
            clipboard: clipboard.clone(),
            listen_port: bind_port,
        };

        let actual_port = start_https_server(
            bind_addr,
            config.allow_non_lan,
            tls_cfg,
            srv_state,
            cancel.clone(),
        )
        .await?;

        if config.enable_discovery {
            spawn_discovery_tasks(
                registry.clone(),
                identity.device_id.clone(),
                identity.cert_fp.clone(),
                actual_port,
                db.clone(),
                cancel.clone(),
            );
        }

        // Sweep idle/stalled incoming transfers so receiver UI never stays stuck
        {
            let rx_mgr = receive.clone();
            let tok = cancel.clone();
            tokio::spawn(async move {
                let mut ticker = tokio::time::interval(std::time::Duration::from_secs(15));
                loop {
                    tokio::select! {
                        _ = tok.cancelled() => break,
                        _ = ticker.tick() => {
                            rx_mgr.sweep_stale_transfers(std::time::Duration::from_secs(60));
                        }
                    }
                }
            });
        }

        Ok(Arc::new(Self {
            identity,
            db,
            registry,
            pairing,
            receive,
            send,
            browse,
            clipboard,
            client_browse: Arc::new(Mutex::new(HashMap::new())),
            events,
            listen_port: actual_port,
            cancel,
        }))
    }

    pub fn subscribe_events(&self) -> broadcast::Receiver<ArgoEvent> {
        self.events.subscribe()
    }

    pub fn local_info(&self) -> Result<LocalDeviceInfo> {
        let settings = self.db.get_settings()?;
        Ok(LocalDeviceInfo {
            device_id: self.identity.device_id.clone(),
            display_id: format_device_id(&self.identity.device_id),
            name: settings.device_name,
            os: DeviceOs::current(),
            port: self.listen_port,
            cert_fp: self.identity.cert_fp.clone(),
        })
    }

    pub fn list_peers(&self) -> Vec<PeerView> {
        self.registry.list_peers()
    }

    pub fn report_discovered_peer(
        &self,
        device_id: String,
        name: String,
        os: DeviceOs,
        ip: String,
        port: u16,
        cert_fp: String,
    ) {
        self.registry
            .upsert_discovered(device_id, name, os, ip, port, cert_fp);
    }

    pub async fn add_peer_by_ip(&self, host: &str, port: u16) -> Result<PeerView> {
        let captured = Arc::new(Mutex::new(None));
        let tls_cfg = build_pairing_client_config(&self.identity, captured.clone())?;
        let client = build_reqwest_client(tls_cfg)?;
        let url = format!("https://{}:{}/v1/info", format_host(host), port);
        let info: InfoResponse = client.get(&url).send().await?.error_for_status()?.json().await?;

        let pubkey_vec = B64
            .decode(&info.pubkey_b64)
            .map_err(|e| ArgoError::Protocol(format!("bad pubkey_b64: {e}")))?;
        let pubkey: [u8; 32] = pubkey_vec
            .try_into()
            .map_err(|_| ArgoError::Protocol("pubkey must be 32 bytes".into()))?;
        let cert_der = B64
            .decode(&info.cert_der_b64)
            .map_err(|e| ArgoError::Protocol(format!("bad cert_der_b64: {e}")))?;

        if let Some(tls_cert) = captured.lock().unwrap().as_ref() {
            if tls_cert.as_slice() != cert_der.as_slice() {
                return Err(ArgoError::Crypto(
                    "TLS cert mismatch on /v1/info".into(),
                ));
            }
        }
        verify_cert_matches_ed25519_pubkey(&cert_der, &pubkey, &info.device_id)?;
        let fp = cert_fingerprint(&cert_der);

        self.registry.upsert_discovered(
            info.device_id.clone(),
            info.name,
            info.os,
            host.to_string(),
            port,
            fp,
        );

        self.registry
            .get_peer_view(&info.device_id)
            .ok_or_else(|| ArgoError::PeerNotFound(info.device_id))
    }

    pub async fn start_pairing(&self, host: &str, port: u16) -> Result<PairingStartResult> {
        self.pairing.initiate_start(host, port).await
    }

    pub async fn start_pairing_peer(&self, device_id: &str) -> Result<PairingStartResult> {
        let view = self
            .registry
            .get_peer_view(device_id)
            .ok_or_else(|| ArgoError::PeerNotFound(device_id.to_string()))?;
        let ip = view
            .ip
            .ok_or_else(|| ArgoError::PeerNotFound(format!("{device_id} has no known IP")))?;
        let port = view.port.unwrap_or(crate::types::DEFAULT_TRANSFER_PORT);
        self.start_pairing(&ip, port).await
    }

    pub async fn submit_pairing_pin(&self, session_id: &str, pin: &str) -> Result<PeerView> {
        let peer_id = self.pairing.complete_with_pin(session_id, pin).await?;
        self.registry
            .get_peer_view(&peer_id)
            .ok_or(ArgoError::PeerNotFound(peer_id))
    }

    pub fn unpair_peer(&self, device_id: &str) -> Result<()> {
        self.db.revoke_peer(device_id)?;
        let _ = self.events.send(ArgoEvent::PeerUnpaired {
            device_id: device_id.to_string(),
        });
        if let Some(view) = self.registry.get_peer_view(device_id) {
            let _ = self.events.send(ArgoEvent::PeerUpdated { peer: view });
        }
        Ok(())
    }

    pub fn set_peer_policy(
        &self,
        device_id: &str,
        incoming_policy: IncomingPolicy,
        destination_dir: Option<String>,
        conflict_policy: ConflictPolicy,
    ) -> Result<PeerView> {
        self.db.update_peer_policy(
            device_id,
            incoming_policy,
            destination_dir.as_deref(),
            conflict_policy,
        )?;
        let view = self
            .registry
            .get_peer_view(device_id)
            .ok_or_else(|| ArgoError::PeerNotFound(device_id.to_string()))?;
        let _ = self.events.send(ArgoEvent::PeerUpdated { peer: view.clone() });
        Ok(view)
    }

    pub async fn send_paths(&self, peer_id: &str, paths: Vec<PathBuf>) -> Result<String> {
        let peer = self
            .db
            .get_peer(peer_id)?
            .ok_or_else(|| ArgoError::PeerNotPaired(peer_id.to_string()))?;

        let view = self.registry.get_peer_view(peer_id);
        let host = view
            .as_ref()
            .and_then(|v| v.ip.clone())
            .or_else(|| peer.last_ip.clone())
            .ok_or_else(|| ArgoError::PeerNotFound(format!("no IP known for {peer_id}")))?;
        let port = view
            .as_ref()
            .and_then(|v| v.port)
            .or(peer.last_port)
            .unwrap_or(crate::types::DEFAULT_TRANSFER_PORT);

        self.send.send_paths(peer, host, port, paths).await
    }

    pub async fn send_paths_to_addr(
        &self,
        host: &str,
        port: u16,
        paths: Vec<PathBuf>,
    ) -> Result<String> {
        let view = self.add_peer_by_ip(host, port).await?;
        self.send_paths(&view.device_id, paths).await
    }

    pub async fn respond_incoming_transfer(
        &self,
        transfer_id: &str,
        accept: bool,
        destination_override: Option<PathBuf>,
    ) -> Result<()> {
        self.receive
            .respond(transfer_id, accept, destination_override)
            .await
    }

    pub async fn cancel_transfer(&self, transfer_id: &str) -> Result<()> {
        if self.send.cancel_send(transfer_id) {
            return Ok(());
        }
        self.receive.cancel_transfer(transfer_id, None).await
    }

    pub fn list_transfers(&self, limit: usize) -> Result<Vec<TransferRecord>> {
        self.db.list_transfers(limit)
    }

    pub fn get_settings(&self) -> Result<AppSettings> {
        self.db.get_settings()
    }

    pub fn update_settings(&self, settings: AppSettings) -> Result<AppSettings> {
        if !settings.default_download_dir.starts_with("content://") {
            std::fs::create_dir_all(&settings.default_download_dir)?;
        }
        self.db.save_settings(&settings)?;
        Ok(settings)
    }

    // --- Local File Manager ---

    pub fn local_browse_roots(&self) -> BrowseRootsResponse {
        list_local_roots()
    }

    pub async fn local_browse_list(&self, path: String) -> Result<BrowseListResponse> {
        tokio::task::spawn_blocking(move || list_local_dir(&path))
            .await
            .map_err(|e| ArgoError::Protocol(format!("local list failed: {e}")))?
    }

    pub async fn local_mkdir(&self, parent_path: String, name: String) -> Result<FsEntry> {
        tokio::task::spawn_blocking(move || local_mkdir(&parent_path, &name))
            .await
            .map_err(|e| ArgoError::Protocol(format!("local mkdir failed: {e}")))?
    }

    pub async fn local_rename(&self, path: String, new_name: String) -> Result<FsEntry> {
        tokio::task::spawn_blocking(move || local_rename(&path, &new_name))
            .await
            .map_err(|e| ArgoError::Protocol(format!("local rename failed: {e}")))?
    }

    pub async fn local_delete(&self, paths: Vec<String>) -> Result<()> {
        tokio::task::spawn_blocking(move || local_delete(&paths))
            .await
            .map_err(|e| ArgoError::Protocol(format!("local delete failed: {e}")))?
    }

    // --- Host Browse Session Controls ---

    pub fn respond_browse_request(&self, session_id: &str, allow: bool) -> Result<()> {
        self.browse.respond_session(session_id, allow)
    }

    pub fn disconnect_host_browse_session(&self, session_id: &str) -> Result<()> {
        self.browse.close_session(session_id, None)
    }

    pub fn list_active_host_browse_sessions(&self) -> Vec<ActiveHostBrowseSession> {
        self.browse.list_active_host_sessions()
    }

    // --- Client Remote File Manager ---

    fn resolve_peer_endpoint(&self, peer_id: &str) -> Result<(StoredPeer, String, u16)> {
        let peer = self
            .db
            .get_peer(peer_id)?
            .ok_or_else(|| ArgoError::PeerNotPaired(peer_id.to_string()))?;
        let view = self.registry.get_peer_view(peer_id);
        let host = view
            .as_ref()
            .and_then(|v| v.ip.clone())
            .or_else(|| peer.last_ip.clone())
            .ok_or_else(|| ArgoError::PeerNotFound(format!("no IP known for {peer_id}")))?;
        let port = view
            .as_ref()
            .and_then(|v| v.port)
            .or(peer.last_port)
            .unwrap_or(crate::types::DEFAULT_TRANSFER_PORT);
        Ok((peer, host, port))
    }

    fn get_client_browse_session(&self, peer_id: &str) -> Result<ClientBrowseSession> {
        self.client_browse
            .lock()
            .unwrap()
            .get(peer_id)
            .cloned()
            .ok_or_else(|| ArgoError::Protocol(format!("no active browse session for {peer_id}")))
    }

    pub async fn open_browse_session(&self, peer_id: &str) -> Result<BrowseSessionResponse> {
        let (peer, host, port) = self.resolve_peer_endpoint(peer_id)?;
        let tls_cfg = build_pinned_client_config(&self.identity, peer.cert_der.clone())?;
        let client = build_reqwest_client(tls_cfg)?;
        let base_url = format!("https://{}:{}", format_host(&host), port);

        let resp = client
            .post(format!("{base_url}/v1/browse/sessions"))
            .send()
            .await?;
        if !resp.status().is_success() {
            let txt = resp.text().await.unwrap_or_default();
            return Err(ArgoError::Protocol(format!("browse session failed: {txt}")));
        }

        let mut sess: BrowseSessionResponse = resp.json().await?;
        while sess.status == BrowseSessionStatus::Pending {
            let poll = client
                .get(format!(
                    "{base_url}/v1/browse/sessions/{}?wait=true",
                    sess.session_id
                ))
                .send()
                .await?;
            if !poll.status().is_success() {
                let txt = poll.text().await.unwrap_or_default();
                return Err(ArgoError::Protocol(format!("browse poll failed: {txt}")));
            }
            sess = poll.json().await?;
        }

        if sess.status == BrowseSessionStatus::Rejected {
            return Err(ArgoError::TransferRejected(
                sess.message
                    .unwrap_or_else(|| "Browse request declined".into()),
            ));
        }
        if sess.status != BrowseSessionStatus::Active {
            return Err(ArgoError::Protocol("browse session closed".into()));
        }

        self.client_browse.lock().unwrap().insert(
            peer_id.to_string(),
            ClientBrowseSession {
                session_id: sess.session_id.clone(),
                host,
                port,
                peer,
                client,
            },
        );

        let _ = self.events.send(ArgoEvent::BrowseSessionActive {
            session_id: sess.session_id.clone(),
            peer_id: sess.peer_id.clone(),
            peer_name: sess.peer_name.clone(),
            role: "client".into(),
        });

        Ok(sess)
    }

    pub async fn close_browse_session(&self, peer_id: &str) -> Result<()> {
        let removed = self.client_browse.lock().unwrap().remove(peer_id);
        if let Some(sess) = removed {
            let url = format!(
                "https://{}:{}/v1/browse/sessions/{}",
                format_host(&sess.host),
                sess.port,
                sess.session_id
            );
            let _ = sess.client.delete(&url).send().await;
            let _ = self.events.send(ArgoEvent::BrowseSessionClosed {
                session_id: sess.session_id,
                peer_id: sess.peer.device_id,
                peer_name: sess.peer.name,
            });
        }
        Ok(())
    }

    pub async fn remote_browse_roots(&self, peer_id: &str) -> Result<BrowseRootsResponse> {
        let sess = self.get_client_browse_session(peer_id)?;
        let url = format!(
            "https://{}:{}/v1/browse/sessions/{}/roots",
            format_host(&sess.host),
            sess.port,
            sess.session_id
        );
        let resp = sess.client.get(&url).send().await?;
        parse_json_or_err(resp).await
    }

    pub async fn remote_browse_list(
        &self,
        peer_id: &str,
        path: &str,
    ) -> Result<BrowseListResponse> {
        let sess = self.get_client_browse_session(peer_id)?;
        let url = format!(
            "https://{}:{}/v1/browse/sessions/{}/list",
            format_host(&sess.host),
            sess.port,
            sess.session_id
        );
        let resp = sess.client.get(&url).query(&[("path", path)]).send().await?;
        parse_json_or_err(resp).await
    }

    pub async fn remote_mkdir(
        &self,
        peer_id: &str,
        parent_path: &str,
        name: &str,
    ) -> Result<FsEntry> {
        let sess = self.get_client_browse_session(peer_id)?;
        let url = format!(
            "https://{}:{}/v1/browse/sessions/{}/mkdir",
            format_host(&sess.host),
            sess.port,
            sess.session_id
        );
        let resp = sess
            .client
            .post(&url)
            .json(&BrowseMkdirRequest {
                parent_path: parent_path.to_string(),
                name: name.to_string(),
            })
            .send()
            .await?;
        parse_json_or_err(resp).await
    }

    pub async fn remote_rename(
        &self,
        peer_id: &str,
        path: &str,
        new_name: &str,
    ) -> Result<FsEntry> {
        let sess = self.get_client_browse_session(peer_id)?;
        let url = format!(
            "https://{}:{}/v1/browse/sessions/{}/rename",
            format_host(&sess.host),
            sess.port,
            sess.session_id
        );
        let resp = sess
            .client
            .post(&url)
            .json(&BrowseRenameRequest {
                path: path.to_string(),
                new_name: new_name.to_string(),
            })
            .send()
            .await?;
        parse_json_or_err(resp).await
    }

    pub async fn remote_delete(&self, peer_id: &str, paths: Vec<String>) -> Result<()> {
        let sess = self.get_client_browse_session(peer_id)?;
        let url = format!(
            "https://{}:{}/v1/browse/sessions/{}/delete",
            format_host(&sess.host),
            sess.port,
            sess.session_id
        );
        let resp = sess
            .client
            .post(&url)
            .json(&BrowseDeleteRequest { paths })
            .send()
            .await?;
        if !resp.status().is_success() {
            let txt = resp.text().await.unwrap_or_default();
            return Err(ArgoError::Protocol(txt));
        }
        Ok(())
    }

    pub async fn browse_upload(
        &self,
        peer_id: &str,
        remote_dest_dir: String,
        local_paths: Vec<PathBuf>,
    ) -> Result<String> {
        let sess = self.get_client_browse_session(peer_id)?;
        self.send
            .send_paths_to_browse_session(
                sess.peer,
                sess.host,
                sess.port,
                sess.session_id,
                remote_dest_dir,
                local_paths,
            )
            .await
    }

    pub async fn browse_download(
        &self,
        peer_id: &str,
        remote_paths: Vec<String>,
        local_dest_dir: PathBuf,
    ) -> Result<String> {
        let sess = self.get_client_browse_session(peer_id)?;
        self.send
            .download_from_browse_session(
                sess.peer,
                sess.host,
                sess.port,
                sess.session_id,
                remote_paths,
                local_dest_dir,
            )
            .await
    }

    pub fn shutdown(&self) {
        self.cancel.cancel();
    }

    // --- Clipboard Sync ---

    pub async fn push_clipboard(
        &self,
        text: String,
        target_peer_id: Option<String>,
        auto: bool,
    ) -> Result<ClipboardSyncResult> {
        self.clipboard
            .push_local(text, target_peer_id.as_deref(), auto)
            .await
    }

    pub fn mark_local_clipboard_hash(&self, text: &str) {
        self.clipboard.mark_local_hash(text);
    }

    pub fn list_clipboard_history(&self, limit: usize) -> Result<Vec<ClipboardItem>> {
        self.db.list_clipboard_history(limit)
    }

    pub fn delete_clipboard_item(&self, id: &str) -> Result<()> {
        self.db.delete_clipboard_item(id)
    }

    pub fn clear_clipboard_history(&self) -> Result<()> {
        self.db.clear_clipboard_history()
    }

    pub fn set_clipboard_sync_enabled(&self, enabled: bool) -> Result<AppSettings> {
        let mut settings = self.db.get_settings()?;
        settings.clipboard_sync_enabled = enabled;
        self.db.save_settings(&settings)?;
        Ok(settings)
    }

    pub fn set_peer_clipboard_sync(&self, device_id: &str, enabled: bool) -> Result<PeerView> {
        self.db.update_peer_clipboard_sync(device_id, enabled)?;
        let view = self
            .registry
            .get_peer_view(device_id)
            .ok_or_else(|| ArgoError::PeerNotFound(device_id.to_string()))?;
        let _ = self
            .events
            .send(ArgoEvent::PeerUpdated { peer: view.clone() });
        Ok(view)
    }
}

async fn parse_json_or_err<T: serde::de::DeserializeOwned>(resp: reqwest::Response) -> Result<T> {
    if !resp.status().is_success() {
        let txt = resp.text().await.unwrap_or_default();
        return Err(ArgoError::Protocol(txt));
    }
    resp.json().await.map_err(ArgoError::Http)
}

impl Drop for ArgoEngine {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

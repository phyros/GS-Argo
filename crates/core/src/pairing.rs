use crate::db::StateStore;
use crate::discovery::PeerRegistry;
use crate::error::{ArgoError, Result};
use crate::identity::{cert_fingerprint, verify_cert_matches_ed25519_pubkey, DeviceIdentity};
use crate::tls::{build_pairing_client_config, build_reqwest_client};
use crate::types::{
    ArgoEvent, DeviceOs, PairConfirmRequest, PairConfirmResponse, PairExchangeRequest,
    PairExchangeResponse, PairStartRequest, PairStartResponse, PairingStartResult,
};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use ed25519_dalek::{Signature, Signer, Verifier, VerifyingKey};
use rand::Rng;
use spake2::{Ed25519Group, Identity, Password, Spake2};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;
use tokio::sync::broadcast;
use uuid::Uuid;

const PAIRING_TTL: Duration = Duration::from_secs(120);
const MAX_ATTEMPTS: u8 = 3;
const RATE_WINDOW: Duration = Duration::from_secs(60);
const RATE_MAX_REQUESTS: usize = 10;

struct ResponderSession {
    session_id: String,
    pin: String,
    attempts_remaining: u8,
    expires_at: Instant,
    peer_id: String,
    peer_name: String,
    peer_os: DeviceOs,
    peer_ip: String,
    peer_pubkey: [u8; 32],
    peer_cert_der: Vec<u8>,
    expected_initiator_mac: Option<[u8; 32]>,
    transcript_hash: Option<[u8; 32]>,
}

struct InitiatorSession {
    session_id: String,
    host: String,
    port: u16,
    peer_id: String,
    peer_name: String,
    peer_os: DeviceOs,
    peer_pubkey: [u8; 32],
    peer_cert_der: Vec<u8>,
    client: reqwest::Client,
}

#[derive(Clone)]
pub struct PairingManager {
    identity: DeviceIdentity,
    db: StateStore,
    registry: PeerRegistry,
    events: broadcast::Sender<ArgoEvent>,
    responder_sessions: Arc<Mutex<HashMap<String, ResponderSession>>>,
    initiator_sessions: Arc<Mutex<HashMap<String, InitiatorSession>>>,
    rate_limits: Arc<Mutex<HashMap<IpAddr, Vec<Instant>>>>,
}

impl PairingManager {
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
            responder_sessions: Arc::new(Mutex::new(HashMap::new())),
            initiator_sessions: Arc::new(Mutex::new(HashMap::new())),
            rate_limits: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn check_rate_limit(&self, ip: IpAddr) -> Result<()> {
        let now = Instant::now();
        let mut guard = self.rate_limits.lock().unwrap();
        let list = guard.entry(ip).or_default();
        list.retain(|t| now.duration_since(*t) < RATE_WINDOW);
        if list.len() >= RATE_MAX_REQUESTS {
            return Err(ArgoError::RateLimited);
        }
        list.push(now);
        Ok(())
    }

    pub fn handle_start(
        &self,
        remote_ip: IpAddr,
        req: PairStartRequest,
    ) -> Result<PairStartResponse> {
        self.check_rate_limit(remote_ip)?;

        let peer_pubkey_vec = B64
            .decode(&req.pubkey_b64)
            .map_err(|e| ArgoError::Protocol(format!("bad pubkey_b64: {e}")))?;
        let peer_pubkey: [u8; 32] = peer_pubkey_vec
            .try_into()
            .map_err(|_| ArgoError::Protocol("pubkey must be 32 bytes".into()))?;
        let peer_cert_der = B64
            .decode(&req.cert_der_b64)
            .map_err(|e| ArgoError::Protocol(format!("bad cert_der_b64: {e}")))?;

        verify_cert_matches_ed25519_pubkey(&peer_cert_der, &peer_pubkey, &req.device_id)?;

        let pin_num: u32 = rand::thread_rng().gen_range(0..1_000_000);
        let pin = format!("{pin_num:06}");
        let session_id = Uuid::new_v4().to_string();
        let expires_unix = chrono::Utc::now().timestamp() + PAIRING_TTL.as_secs() as i64;

        let session = ResponderSession {
            session_id: session_id.clone(),
            pin: pin.clone(),
            attempts_remaining: MAX_ATTEMPTS,
            expires_at: Instant::now() + PAIRING_TTL,
            peer_id: req.device_id.clone(),
            peer_name: req.name.clone(),
            peer_os: req.os,
            peer_ip: remote_ip.to_string(),
            peer_pubkey,
            peer_cert_der,
            expected_initiator_mac: None,
            transcript_hash: None,
        };

        {
            let mut guard = self.responder_sessions.lock().unwrap();
            let now = Instant::now();
            guard.retain(|_, s| s.expires_at > now);
            guard.insert(session_id.clone(), session);
        }

        let _ = self.events.send(ArgoEvent::PairingPinRequired {
            session_id: session_id.clone(),
            peer_id: req.device_id,
            peer_name: req.name,
            peer_os: req.os,
            pin,
            expires_at: expires_unix,
        });

        let local_name = self
            .db
            .get_settings()
            .map(|s| s.device_name)
            .unwrap_or_else(|_| "Argo".into());

        Ok(PairStartResponse {
            session_id,
            device_id: self.identity.device_id.clone(),
            name: local_name,
            os: DeviceOs::current(),
            pubkey_b64: self.identity.pubkey_b64(),
            cert_der_b64: self.identity.cert_der_b64(),
            expires_at: expires_unix,
        })
    }

    pub fn handle_exchange(&self, req: PairExchangeRequest) -> Result<PairExchangeResponse> {
        let msg_a = B64
            .decode(&req.spake_msg_b64)
            .map_err(|e| ArgoError::Protocol(format!("bad spake_msg_b64: {e}")))?;

        let mut guard = self.responder_sessions.lock().unwrap();
        let session = guard
            .get_mut(&req.session_id)
            .ok_or(ArgoError::PinExpired)?;

        if Instant::now() > session.expires_at || session.attempts_remaining == 0 {
            guard.remove(&req.session_id);
            return Err(ArgoError::PinExpired);
        }

        let (spake_b, msg_b) = Spake2::<Ed25519Group>::start_b(
            &Password::new(session.pin.as_bytes()),
            &Identity::new(b"argo-pair-init"),
            &Identity::new(b"argo-pair-resp"),
        );

        let shared_key = match spake_b.finish(&msg_a) {
            Ok(k) => k,
            Err(_) => {
                session.attempts_remaining = session.attempts_remaining.saturating_sub(1);
                let rem = session.attempts_remaining;
                if rem == 0 {
                    guard.remove(&req.session_id);
                    return Err(ArgoError::PinExpired);
                }
                return Err(ArgoError::InvalidPin {
                    attempts_remaining: rem,
                });
            }
        };

        let transcript = compute_transcript(
            &session.session_id,
            &shared_key,
            &session.peer_cert_der,
            &self.identity.cert_der,
        );
        let resp_mac = compute_mac(b"argo-pair-mac-r", &shared_key, &transcript);
        let init_mac = compute_mac(b"argo-pair-mac-i", &shared_key, &transcript);
        let resp_sig = self.identity.signing_key.sign(&transcript);

        session.expected_initiator_mac = Some(init_mac);
        session.transcript_hash = Some(transcript);

        Ok(PairExchangeResponse {
            spake_msg_b64: B64.encode(msg_b),
            mac_b64: B64.encode(resp_mac),
            sig_b64: B64.encode(resp_sig.to_bytes()),
        })
    }

    pub fn handle_confirm(&self, req: PairConfirmRequest) -> Result<PairConfirmResponse> {
        let mac_bytes = B64
            .decode(&req.mac_b64)
            .map_err(|e| ArgoError::Protocol(format!("bad mac_b64: {e}")))?;
        let sig_bytes = B64
            .decode(&req.sig_b64)
            .map_err(|e| ArgoError::Protocol(format!("bad sig_b64: {e}")))?;

        let (peer_id, peer_name, peer_os, peer_ip, peer_pubkey, peer_cert_der) = {
            let mut guard = self.responder_sessions.lock().unwrap();
            let session = guard
                .get_mut(&req.session_id)
                .ok_or(ArgoError::PinExpired)?;

            if Instant::now() > session.expires_at || session.attempts_remaining == 0 {
                guard.remove(&req.session_id);
                return Err(ArgoError::PinExpired);
            }

            let expected_mac = session
                .expected_initiator_mac
                .ok_or_else(|| ArgoError::Protocol("confirm called before exchange".into()))?;
            let transcript = session
                .transcript_hash
                .ok_or_else(|| ArgoError::Protocol("missing transcript".into()))?;

            let mac_ok = mac_bytes.len() == 32 && expected_mac.ct_eq(&mac_bytes).into();
            if !mac_ok {
                session.attempts_remaining = session.attempts_remaining.saturating_sub(1);
                let rem = session.attempts_remaining;
                if rem == 0 {
                    guard.remove(&req.session_id);
                    return Err(ArgoError::PinExpired);
                }
                return Err(ArgoError::InvalidPin {
                    attempts_remaining: rem,
                });
            }

            let sig = Signature::from_slice(&sig_bytes)
                .map_err(|e| ArgoError::Crypto(format!("invalid signature format: {e}")))?;
            let vk = VerifyingKey::from_bytes(&session.peer_pubkey)
                .map_err(|e| ArgoError::Crypto(format!("invalid verifying key: {e}")))?;
            vk.verify(&transcript, &sig)
                .map_err(|e| ArgoError::Crypto(format!("initiator signature invalid: {e}")))?;

            let s = guard.remove(&req.session_id).unwrap();
            (
                s.peer_id,
                s.peer_name,
                s.peer_os,
                s.peer_ip,
                s.peer_pubkey,
                s.peer_cert_der,
            )
        };

        let fp = cert_fingerprint(&peer_cert_der);
        self.db.upsert_paired_peer(
            &peer_id,
            &peer_name,
            peer_os,
            &peer_pubkey,
            &peer_cert_der,
            &fp,
            Some(&peer_ip),
            None,
        )?;

        if let Some(view) = self.registry.get_peer_view(&peer_id) {
            let _ = self.events.send(ArgoEvent::PeerPaired { peer: view });
        }

        Ok(PairConfirmResponse {
            paired: true,
            device_id: self.identity.device_id.clone(),
        })
    }

    pub async fn initiate_start(&self, host: &str, port: u16) -> Result<PairingStartResult> {
        let captured_cert = Arc::new(Mutex::new(None));
        let tls_cfg = build_pairing_client_config(&self.identity, captured_cert.clone())?;
        let client = build_reqwest_client(tls_cfg)?;

        let local_name = self
            .db
            .get_settings()
            .map(|s| s.device_name)
            .unwrap_or_else(|_| "Argo".into());

        let url = format!("https://{}:{}/v1/pair/start", format_host(host), port);
        let resp = client
            .post(&url)
            .json(&PairStartRequest {
                device_id: self.identity.device_id.clone(),
                name: local_name,
                os: DeviceOs::current(),
                pubkey_b64: self.identity.pubkey_b64(),
                cert_der_b64: self.identity.cert_der_b64(),
            })
            .send()
            .await?;

        if resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
            return Err(ArgoError::RateLimited);
        }
        if !resp.status().is_success() {
            let txt = resp.text().await.unwrap_or_default();
            return Err(ArgoError::Protocol(format!("pair/start failed: {txt}")));
        }

        let start: PairStartResponse = resp.json().await?;
        let peer_pubkey_vec = B64
            .decode(&start.pubkey_b64)
            .map_err(|e| ArgoError::Protocol(format!("bad peer pubkey: {e}")))?;
        let peer_pubkey: [u8; 32] = peer_pubkey_vec
            .try_into()
            .map_err(|_| ArgoError::Protocol("peer pubkey must be 32 bytes".into()))?;
        let peer_cert_der = B64
            .decode(&start.cert_der_b64)
            .map_err(|e| ArgoError::Protocol(format!("bad peer cert: {e}")))?;

        // Ensure TLS handshake cert matches the cert returned in /v1/pair/start
        if let Some(tls_cert) = captured_cert.lock().unwrap().as_ref() {
            if tls_cert.as_slice() != peer_cert_der.as_slice() {
                return Err(ArgoError::Crypto(
                    "TLS server certificate does not match pairing response certificate".into(),
                ));
            }
        }
        verify_cert_matches_ed25519_pubkey(&peer_cert_der, &peer_pubkey, &start.device_id)?;

        let session_id = start.session_id.clone();
        let result = PairingStartResult {
            session_id: start.session_id,
            peer_id: start.device_id.clone(),
            peer_name: start.name.clone(),
            peer_os: start.os,
            expires_at: start.expires_at,
        };

        self.initiator_sessions.lock().unwrap().insert(
            session_id.clone(),
            InitiatorSession {
                session_id,
                host: host.to_string(),
                port,
                peer_id: start.device_id,
                peer_name: start.name,
                peer_os: start.os,
                peer_pubkey,
                peer_cert_der,
                client,
            },
        );

        Ok(result)
    }

    pub async fn complete_with_pin(&self, session_id: &str, pin: &str) -> Result<String> {
        let sess = {
            let guard = self.initiator_sessions.lock().unwrap();
            let s = guard.get(session_id).ok_or(ArgoError::PinExpired)?;
            (
                s.host.clone(),
                s.port,
                s.peer_id.clone(),
                s.peer_name.clone(),
                s.peer_os,
                s.peer_pubkey,
                s.peer_cert_der.clone(),
                s.client.clone(),
            )
        };
        let (host, port, peer_id, peer_name, peer_os, peer_pubkey, peer_cert_der, client) = sess;

        let (spake_a, msg_a) = Spake2::<Ed25519Group>::start_a(
            &Password::new(pin.as_bytes()),
            &Identity::new(b"argo-pair-init"),
            &Identity::new(b"argo-pair-resp"),
        );

        let ex_url = format!("https://{}:{}/v1/pair/exchange", format_host(&host), port);
        let ex_resp = client
            .post(&ex_url)
            .json(&PairExchangeRequest {
                session_id: session_id.to_string(),
                spake_msg_b64: B64.encode(msg_a),
            })
            .send()
            .await?;

        if !ex_resp.status().is_success() {
            return Err(parse_pairing_error(ex_resp).await);
        }

        let ex_body: PairExchangeResponse = ex_resp.json().await?;
        let msg_b = B64
            .decode(&ex_body.spake_msg_b64)
            .map_err(|e| ArgoError::Protocol(format!("bad spake_msg_b64: {e}")))?;
        let resp_mac_bytes = B64
            .decode(&ex_body.mac_b64)
            .map_err(|e| ArgoError::Protocol(format!("bad mac_b64: {e}")))?;
        let resp_sig_bytes = B64
            .decode(&ex_body.sig_b64)
            .map_err(|e| ArgoError::Protocol(format!("bad sig_b64: {e}")))?;

        let shared_key = spake_a
            .finish(&msg_b)
            .map_err(|_| ArgoError::Crypto("SPAKE2 finish failed".into()))?;

        let transcript = compute_transcript(
            session_id,
            &shared_key,
            &self.identity.cert_der,
            &peer_cert_der,
        );
        let expected_resp_mac = compute_mac(b"argo-pair-mac-r", &shared_key, &transcript);
        let init_mac = compute_mac(b"argo-pair-mac-i", &shared_key, &transcript);
        let init_sig = self.identity.signing_key.sign(&transcript);

        // Even if responder MAC mismatches (wrong PIN), send our confirm so responder
        // counts the failed attempt accurately and returns attemptsRemaining.
        let mac_ok = resp_mac_bytes.len() == 32 && expected_resp_mac.ct_eq(&resp_mac_bytes).into();
        if mac_ok {
            let sig = Signature::from_slice(&resp_sig_bytes)
                .map_err(|e| ArgoError::Crypto(format!("bad responder sig: {e}")))?;
            let vk = VerifyingKey::from_bytes(&peer_pubkey)
                .map_err(|e| ArgoError::Crypto(format!("bad peer pubkey: {e}")))?;
            vk.verify(&transcript, &sig)
                .map_err(|e| ArgoError::Crypto(format!("responder signature invalid: {e}")))?;
        }

        let conf_url = format!("https://{}:{}/v1/pair/confirm", format_host(&host), port);
        let conf_resp = client
            .post(&conf_url)
            .json(&PairConfirmRequest {
                session_id: session_id.to_string(),
                mac_b64: B64.encode(init_mac),
                sig_b64: B64.encode(init_sig.to_bytes()),
            })
            .send()
            .await?;

        if !conf_resp.status().is_success() {
            let err = parse_pairing_error(conf_resp).await;
            if matches!(err, ArgoError::PinExpired) {
                self.initiator_sessions.lock().unwrap().remove(session_id);
            }
            return Err(err);
        }

        if !mac_ok {
            return Err(ArgoError::InvalidPin {
                attempts_remaining: 0,
            });
        }

        let _: PairConfirmResponse = conf_resp.json().await?;
        self.initiator_sessions.lock().unwrap().remove(session_id);

        let fp = cert_fingerprint(&peer_cert_der);
        self.db.upsert_paired_peer(
            &peer_id,
            &peer_name,
            peer_os,
            &peer_pubkey,
            &peer_cert_der,
            &fp,
            Some(&host),
            Some(port),
        )?;

        self.registry.upsert_discovered(
            peer_id.clone(),
            peer_name,
            peer_os,
            host,
            port,
            fp,
        );

        if let Some(view) = self.registry.get_peer_view(&peer_id) {
            let _ = self.events.send(ArgoEvent::PeerPaired { peer: view });
        }

        Ok(peer_id)
    }
}

async fn parse_pairing_error(resp: reqwest::Response) -> ArgoError {
    let status = resp.status();
    let txt = resp.text().await.unwrap_or_default();
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
        if let Some("invalid_pin") = v.get("error").and_then(|e| e.as_str()) {
            let rem = v
                .get("attemptsRemaining")
                .and_then(|n| n.as_u64())
                .unwrap_or(0) as u8;
            return ArgoError::InvalidPin {
                attempts_remaining: rem,
            };
        }
        if let Some("pin_expired") = v.get("error").and_then(|e| e.as_str()) {
            return ArgoError::PinExpired;
        }
    }
    if status == reqwest::StatusCode::GONE {
        return ArgoError::PinExpired;
    }
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return ArgoError::RateLimited;
    }
    ArgoError::Protocol(format!("pairing failed ({status}): {txt}"))
}

fn compute_transcript(
    session_id: &str,
    shared_key: &[u8],
    initiator_cert_der: &[u8],
    responder_cert_der: &[u8],
) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(b"argo-pair-v1");
    h.update(session_id.as_bytes());
    h.update(shared_key);
    h.update(initiator_cert_der);
    h.update(responder_cert_der);
    *h.finalize().as_bytes()
}

fn compute_mac(domain: &[u8], shared_key: &[u8], transcript: &[u8; 32]) -> [u8; 32] {
    let mut kh = blake3::Hasher::new();
    kh.update(domain);
    kh.update(shared_key);
    let key = *kh.finalize().as_bytes();
    *blake3::keyed_hash(&key, transcript).as_bytes()
}

pub fn format_host(host: &str) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    }
}

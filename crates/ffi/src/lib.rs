use argo_core::{
    AppSettings, ArgoConfig, ArgoEngine, ArgoError, ConflictPolicy, DeviceOs, IncomingPolicy,
    KeyStore, StorageProvider,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::runtime::Runtime;

uniffi::setup_scaffolding!();

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum FfiError {
    #[error("{msg}")]
    Message { msg: String },
}

impl From<ArgoError> for FfiError {
    fn from(value: ArgoError) -> Self {
        Self::Message {
            msg: value.to_string(),
        }
    }
}

impl From<serde_json::Error> for FfiError {
    fn from(value: serde_json::Error) -> Self {
        Self::Message {
            msg: value.to_string(),
        }
    }
}

fn err_msg(e: impl std::fmt::Display) -> FfiError {
    FfiError::Message { msg: e.to_string() }
}

#[uniffi::export(callback_interface)]
pub trait FfiKeyStore: Send + Sync {
    fn load_private_key(&self) -> Result<Option<Vec<u8>>, FfiError>;
    fn save_private_key(&self, pkcs8_der: Vec<u8>) -> Result<(), FfiError>;
}

#[uniffi::export(callback_interface)]
pub trait FfiStorageProvider: Send + Sync {
    fn create_dir_all(&self, dest_dir: String, rel_dir: String) -> Result<(), FfiError>;
    fn commit_file(
        &self,
        dest_dir: String,
        rel_path: String,
        staged_part_path: String,
        conflict_policy: String,
        mtime: Option<i64>,
    ) -> Result<bool, FfiError>;
}

#[uniffi::export(callback_interface)]
pub trait FfiEventListener: Send + Sync {
    fn on_event_json(&self, event_json: String);
}

struct KeyStoreBridge(Box<dyn FfiKeyStore>);

impl KeyStore for KeyStoreBridge {
    fn load_private_key_pkcs8(&self) -> argo_core::Result<Option<Vec<u8>>> {
        self.0
            .load_private_key()
            .map_err(|e| ArgoError::Crypto(e.to_string()))
    }

    fn save_private_key_pkcs8(&self, pkcs8_der: &[u8]) -> argo_core::Result<()> {
        self.0
            .save_private_key(pkcs8_der.to_vec())
            .map_err(|e| ArgoError::Crypto(e.to_string()))
    }
}

struct StorageProviderBridge(Box<dyn FfiStorageProvider>);

impl StorageProvider for StorageProviderBridge {
    fn create_dir_all(&self, dest_dir: &str, rel_dir: &str) -> argo_core::Result<()> {
        self.0
            .create_dir_all(dest_dir.to_string(), rel_dir.to_string())
            .map_err(|e| ArgoError::Protocol(e.to_string()))
    }

    fn commit_file(
        &self,
        dest_dir: &str,
        rel_path: &str,
        staged_part_path: &Path,
        conflict_policy: ConflictPolicy,
        mtime: Option<i64>,
    ) -> argo_core::Result<bool> {
        self.0
            .commit_file(
                dest_dir.to_string(),
                rel_path.to_string(),
                staged_part_path.to_string_lossy().to_string(),
                conflict_policy.as_str().to_string(),
                mtime,
            )
            .map_err(|e| ArgoError::Protocol(e.to_string()))
    }
}

#[derive(uniffi::Object)]
pub struct ArgoHandle {
    rt: Runtime,
    engine: Arc<ArgoEngine>,
}

#[uniffi::export]
impl ArgoHandle {
    #[uniffi::constructor]
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        data_dir: String,
        default_download_dir: String,
        device_name: Option<String>,
        listen_port: u16,
        key_store: Box<dyn FfiKeyStore>,
        storage_provider: Box<dyn FfiStorageProvider>,
        event_listener: Box<dyn FfiEventListener>,
    ) -> Result<Arc<Self>, FfiError> {
        #[cfg(target_os = "android")]
        {
            let _ = android_logger::init_once(
                android_logger::Config::default()
                    .with_max_level(tracing::log::LevelFilter::Info)
                    .with_tag("ArgoCore"),
            );
        }

        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(err_msg)?;

        let cfg = ArgoConfig {
            data_dir: PathBuf::from(data_dir),
            default_download_dir: PathBuf::from(default_download_dir),
            device_name,
            listen_port,
            enable_discovery: true,
            allow_non_lan: false,
        };

        let ks_bridge = KeyStoreBridge(key_store);
        let sp_bridge = Arc::new(StorageProviderBridge(storage_provider));
        let engine = rt
            .block_on(ArgoEngine::start_with_providers(cfg, &ks_bridge, sp_bridge))
            .map_err(FfiError::from)?;

        let mut rx = engine.subscribe_events();
        let listener: Arc<dyn FfiEventListener> = Arc::from(event_listener);
        rt.spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(ev) => {
                        if let Ok(json) = serde_json::to_string(&ev) {
                            listener.on_event_json(json);
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });

        Ok(Arc::new(Self { rt, engine }))
    }

    pub fn local_info_json(&self) -> Result<String, FfiError> {
        let info = self.engine.local_info()?;
        Ok(serde_json::to_string(&info)?)
    }

    pub fn list_peers_json(&self) -> String {
        let peers = self.engine.list_peers();
        serde_json::to_string(&peers).unwrap_or_else(|_| "[]".into())
    }

    pub fn report_discovered_peer(
        &self,
        device_id: String,
        name: String,
        os: String,
        ip: String,
        port: u16,
        cert_fp: String,
    ) {
        self.engine.report_discovered_peer(
            device_id,
            name,
            DeviceOs::from_str_lossy(&os),
            ip,
            port,
            cert_fp,
        );
    }

    pub fn add_peer_by_ip_json(&self, host: String, port: u16) -> Result<String, FfiError> {
        let view = self.rt.block_on(self.engine.add_peer_by_ip(&host, port))?;
        Ok(serde_json::to_string(&view)?)
    }

    pub fn start_pairing_json(&self, device_id: String) -> Result<String, FfiError> {
        let res = self
            .rt
            .block_on(self.engine.start_pairing_peer(&device_id))?;
        Ok(serde_json::to_string(&res)?)
    }

    pub fn submit_pairing_pin_json(
        &self,
        session_id: String,
        pin: String,
    ) -> Result<String, FfiError> {
        let peer = self
            .rt
            .block_on(self.engine.submit_pairing_pin(&session_id, &pin))?;
        Ok(serde_json::to_string(&peer)?)
    }

    pub fn unpair_peer(&self, device_id: String) -> Result<(), FfiError> {
        self.engine.unpair_peer(&device_id)?;
        Ok(())
    }

    pub fn set_peer_policy_json(
        &self,
        device_id: String,
        incoming_policy: String,
        destination_dir: Option<String>,
        conflict_policy: String,
    ) -> Result<String, FfiError> {
        let view = self.engine.set_peer_policy(
            &device_id,
            IncomingPolicy::from_db(&incoming_policy),
            destination_dir,
            ConflictPolicy::from_db(&conflict_policy),
        )?;
        Ok(serde_json::to_string(&view)?)
    }

    pub fn send_paths(&self, peer_id: String, paths: Vec<String>) -> Result<String, FfiError> {
        let pb: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
        let tid = self.rt.block_on(self.engine.send_paths(&peer_id, pb))?;
        Ok(tid)
    }

    pub fn respond_incoming_transfer(
        &self,
        transfer_id: String,
        accept: bool,
        destination_override: Option<String>,
    ) -> Result<(), FfiError> {
        self.rt
            .block_on(self.engine.respond_incoming_transfer(
                &transfer_id,
                accept,
                destination_override.map(PathBuf::from),
            ))?;
        Ok(())
    }

    pub fn cancel_transfer(&self, transfer_id: String) -> Result<(), FfiError> {
        self.rt
            .block_on(self.engine.cancel_transfer(&transfer_id))?;
        Ok(())
    }

    pub fn respond_browse_request(&self, session_id: String, allow: bool) -> Result<(), FfiError> {
        self.engine.respond_browse_request(&session_id, allow)?;
        Ok(())
    }

    pub fn disconnect_host_browse_session(&self, session_id: String) -> Result<(), FfiError> {
        self.engine.disconnect_host_browse_session(&session_id)?;
        Ok(())
    }

    pub fn list_transfers_json(&self, limit: u32) -> Result<String, FfiError> {
        let recs = self.engine.list_transfers(limit as usize)?;
        Ok(serde_json::to_string(&recs)?)
    }

    pub fn get_settings_json(&self) -> Result<String, FfiError> {
        let s = self.engine.get_settings()?;
        Ok(serde_json::to_string(&s)?)
    }

    pub fn update_settings_json(&self, settings_json: String) -> Result<String, FfiError> {
        let parsed: AppSettings = serde_json::from_str(&settings_json)?;
        let saved = self.engine.update_settings(parsed)?;
        Ok(serde_json::to_string(&saved)?)
    }

    pub fn push_clipboard_json(
        &self,
        text: String,
        target_peer_id: Option<String>,
        auto: bool,
    ) -> Result<String, FfiError> {
        let res = self
            .rt
            .block_on(self.engine.push_clipboard(text, target_peer_id, auto))?;
        Ok(serde_json::to_string(&res)?)
    }

    pub fn mark_local_clipboard_hash(&self, text: String) {
        self.engine.mark_local_clipboard_hash(&text);
    }

    pub fn list_clipboard_history_json(&self, limit: u32) -> Result<String, FfiError> {
        let items = self.engine.list_clipboard_history(limit as usize)?;
        Ok(serde_json::to_string(&items)?)
    }

    pub fn delete_clipboard_item(&self, id: String) -> Result<(), FfiError> {
        self.engine.delete_clipboard_item(&id)?;
        Ok(())
    }

    pub fn clear_clipboard_history(&self) -> Result<(), FfiError> {
        self.engine.clear_clipboard_history()?;
        Ok(())
    }

    pub fn set_clipboard_sync_enabled_json(&self, enabled: bool) -> Result<String, FfiError> {
        let s = self.engine.set_clipboard_sync_enabled(enabled)?;
        Ok(serde_json::to_string(&s)?)
    }

    pub fn set_peer_clipboard_sync_json(
        &self,
        device_id: String,
        enabled: bool,
    ) -> Result<String, FfiError> {
        let peer = self.engine.set_peer_clipboard_sync(&device_id, enabled)?;
        Ok(serde_json::to_string(&peer)?)
    }

    pub fn shutdown(&self) {
        self.engine.shutdown();
    }
}

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

pub const MULTICAST_ADDR: &str = "239.255.77.77";
pub const DISCOVERY_PORT: u16 = 53317;
pub const DEFAULT_TRANSFER_PORT: u16 = 53318;
pub const MDNS_SERVICE_TYPE: &str = "_argo._tcp.local.";
pub const MAX_MANIFEST_BYTES: u64 = 100 * 1024 * 1024 * 1024; // 100 GiB safety cap
pub const MAX_CLIPBOARD_BYTES: usize = 1024 * 1024; // 1 MiB clipboard text limit

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceOs {
    Windows,
    Android,
    Other,
}

impl DeviceOs {
    pub fn current() -> Self {
        if cfg!(target_os = "windows") {
            Self::Windows
        } else if cfg!(target_os = "android") {
            Self::Android
        } else {
            Self::Other
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Android => "android",
            Self::Other => "other",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "windows" => Self::Windows,
            "android" => Self::Android,
            _ => Self::Other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum IncomingPolicy {
    #[default]
    Ask,
    AutoAccept,
    Block,
}

impl IncomingPolicy {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::AutoAccept => "auto_accept",
            Self::Block => "block",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "auto_accept" => Self::AutoAccept,
            "block" => Self::Block,
            _ => Self::Ask,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ConflictPolicy {
    #[default]
    AutoRename,
    Overwrite,
    Skip,
}

impl ConflictPolicy {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::AutoRename => "auto_rename",
            Self::Overwrite => "overwrite",
            Self::Skip => "skip",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "overwrite" => Self::Overwrite,
            "skip" => Self::Skip,
            _ => Self::AutoRename,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferDirection {
    Send,
    Receive,
}

impl TransferDirection {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Send => "send",
            Self::Receive => "receive",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "send" => Self::Send,
            _ => Self::Receive,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferStatus {
    Pending,
    Accepted,
    InProgress,
    Completed,
    Rejected,
    Cancelled,
    Failed,
}

impl TransferStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Accepted => "accepted",
            Self::InProgress => "in_progress",
            Self::Completed => "completed",
            Self::Rejected => "rejected",
            Self::Cancelled => "cancelled",
            Self::Failed => "failed",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "pending" => Self::Pending,
            "accepted" => Self::Accepted,
            "in_progress" => Self::InProgress,
            "completed" => Self::Completed,
            "rejected" => Self::Rejected,
            "cancelled" => Self::Cancelled,
            _ => Self::Failed,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalDeviceInfo {
    pub device_id: String,
    pub display_id: String,
    pub name: String,
    pub os: DeviceOs,
    pub port: u16,
    pub cert_fp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerView {
    pub device_id: String,
    pub display_id: String,
    pub name: String,
    pub os: DeviceOs,
    pub online: bool,
    pub paired: bool,
    pub ip: Option<String>,
    pub port: Option<u16>,
    pub cert_fp: Option<String>,
    pub incoming_policy: IncomingPolicy,
    pub destination_dir: Option<String>,
    pub conflict_policy: ConflictPolicy,
    #[serde(default = "default_true")]
    pub clipboard_sync: bool,
    pub last_seen_at: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EntryType {
    Dir,
    File,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestEntry {
    pub id: u64,
    pub path: String,
    #[serde(rename = "type")]
    pub entry_type: EntryType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mtime: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blake3: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferManifest {
    pub transfer_id: String,
    pub root: String,
    pub total_bytes: u64,
    pub entries: Vec<ManifestEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferRecord {
    pub transfer_id: String,
    pub peer_id: String,
    pub peer_name: String,
    pub direction: TransferDirection,
    pub root_name: String,
    pub total_bytes: u64,
    pub transferred_bytes: u64,
    pub file_count: u64,
    pub status: TransferStatus,
    pub destination_dir: Option<String>,
    pub error_message: Option<String>,
    pub created_at: i64,
    pub finished_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub device_name: String,
    pub default_download_dir: String,
    pub default_conflict_policy: ConflictPolicy,
    pub listen_port: u16,
    pub launch_at_login: bool,
    #[serde(default = "default_true")]
    pub clipboard_sync_enabled: bool,
}

#[derive(Debug, Clone)]
pub struct ArgoConfig {
    pub data_dir: PathBuf,
    pub default_download_dir: PathBuf,
    pub device_name: Option<String>,
    pub listen_port: u16,
    pub enable_discovery: bool,
    pub allow_non_lan: bool,
}

impl ArgoConfig {
    pub fn with_defaults() -> Self {
        let proj = directories::ProjectDirs::from("dev", "argo", "Argo");
        let data_dir = proj
            .as_ref()
            .map(|p| p.data_local_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from(".argo-data"));
        let downloads = directories::UserDirs::new()
            .and_then(|u| u.download_dir().map(|d| d.join("Argo")))
            .unwrap_or_else(|| data_dir.join("Downloads"));

        Self {
            data_dir,
            default_download_dir: downloads,
            device_name: None,
            listen_port: DEFAULT_TRANSFER_PORT,
            enable_discovery: true,
            allow_non_lan: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ArgoEvent {
    #[serde(rename_all = "camelCase")]
    PeerUpdated { peer: PeerView },
    #[serde(rename_all = "camelCase")]
    PeerOffline { device_id: String },
    #[serde(rename_all = "camelCase")]
    PairingPinRequired {
        session_id: String,
        peer_id: String,
        peer_name: String,
        peer_os: DeviceOs,
        pin: String,
        expires_at: i64,
    },
    #[serde(rename_all = "camelCase")]
    PeerPaired { peer: PeerView },
    #[serde(rename_all = "camelCase")]
    PeerUnpaired { device_id: String },
    #[serde(rename_all = "camelCase")]
    IncomingTransferRequest {
        transfer_id: String,
        peer_id: String,
        peer_name: String,
        root_name: String,
        total_bytes: u64,
        file_count: u64,
        destination_dir: String,
    },
    #[serde(rename_all = "camelCase")]
    TransferProgress {
        transfer_id: String,
        peer_id: String,
        peer_name: String,
        direction: TransferDirection,
        root_name: String,
        bytes_transferred: u64,
        total_bytes: u64,
        files_completed: u64,
        file_count: u64,
        speed_bytes_per_sec: u64,
    },
    #[serde(rename_all = "camelCase")]
    TransferCompleted {
        transfer_id: String,
        peer_id: String,
        direction: TransferDirection,
        root_name: String,
        destination_dir: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    TransferFailed {
        transfer_id: String,
        peer_id: String,
        direction: TransferDirection,
        root_name: String,
        error: String,
    },
    #[serde(rename_all = "camelCase")]
    TransferCancelled {
        transfer_id: String,
        peer_id: String,
        direction: TransferDirection,
        root_name: String,
    },
    #[serde(rename_all = "camelCase")]
    TransferRejected {
        transfer_id: String,
        peer_id: String,
        direction: TransferDirection,
        root_name: String,
    },
    #[serde(rename_all = "camelCase")]
    IncomingBrowseRequest {
        session_id: String,
        peer_id: String,
        peer_name: String,
    },
    #[serde(rename_all = "camelCase")]
    BrowseSessionActive {
        session_id: String,
        peer_id: String,
        peer_name: String,
        role: String,
    },
    #[serde(rename_all = "camelCase")]
    BrowseSessionClosed {
        session_id: String,
        peer_id: String,
        peer_name: String,
    },
    #[serde(rename_all = "camelCase")]
    ClipboardReceived { item: ClipboardItem },
    #[serde(rename_all = "camelCase")]
    ClipboardSent {
        item: ClipboardItem,
        delivered_count: usize,
    },
}

// --- Wire DTOs ---

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InfoResponse {
    pub v: u8,
    pub device_id: String,
    pub display_id: String,
    pub name: String,
    pub os: DeviceOs,
    pub port: u16,
    pub cert_fp: String,
    pub pubkey_b64: String,
    pub cert_der_b64: String,
    pub capabilities: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairStartRequest {
    pub device_id: String,
    pub name: String,
    pub os: DeviceOs,
    pub pubkey_b64: String,
    pub cert_der_b64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairStartResponse {
    pub session_id: String,
    pub device_id: String,
    pub name: String,
    pub os: DeviceOs,
    pub pubkey_b64: String,
    pub cert_der_b64: String,
    pub expires_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairExchangeRequest {
    pub session_id: String,
    pub spake_msg_b64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairExchangeResponse {
    pub spake_msg_b64: String,
    pub mac_b64: String,
    pub sig_b64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairConfirmRequest {
    pub session_id: String,
    pub mac_b64: String,
    pub sig_b64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairConfirmResponse {
    pub paired: bool,
    pub device_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferOfferResponse {
    pub transfer_id: String,
    pub status: TransferStatus,
    pub resume_offsets: HashMap<String, u64>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferStatusResponse {
    pub transfer_id: String,
    pub status: TransferStatus,
    pub resume_offsets: HashMap<String, u64>,
    pub received_bytes: u64,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileUploadResponse {
    pub file_id: u64,
    pub bytes_written: u64,
    pub verified: bool,
    pub skipped: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferCompleteResponse {
    pub transfer_id: String,
    pub status: TransferStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingStartResult {
    pub session_id: String,
    pub peer_id: String,
    pub peer_name: String,
    pub peer_os: DeviceOs,
    pub expires_at: i64,
}

// --- Remote File Manager (Browse Mode) DTOs ---

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowseSessionStatus {
    Pending,
    Active,
    Rejected,
    Closed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowseRoot {
    pub label: String,
    pub path: String,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowseRootsResponse {
    pub os: DeviceOs,
    pub separator: String,
    pub drives: Vec<BrowseRoot>,
    pub shortcuts: Vec<BrowseRoot>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FsEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub mtime: Option<i64>,
    pub readonly: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowseListResponse {
    pub path: String,
    pub parent_path: Option<String>,
    pub entries: Vec<FsEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowseSessionResponse {
    pub session_id: String,
    pub peer_id: String,
    pub peer_name: String,
    pub status: BrowseSessionStatus,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveHostBrowseSession {
    pub session_id: String,
    pub peer_id: String,
    pub peer_name: String,
    pub started_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowseMkdirRequest {
    pub parent_path: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowseRenameRequest {
    pub path: String,
    pub new_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowseDeleteRequest {
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowseUploadOfferRequest {
    pub dest_dir: String,
    pub manifest: TransferManifest,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowseDownloadManifestRequest {
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowseDownloadManifestResponse {
    pub download_id: String,
    pub manifest: TransferManifest,
}

// --- Clipboard Sync DTOs ---

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardItem {
    pub id: String,
    pub peer_id: String,
    pub peer_name: String,
    pub direction: TransferDirection,
    pub text: String,
    pub content_hash: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardPushRequest {
    pub id: String,
    pub mime_type: String,
    pub text: String,
    pub content_hash: String,
    pub timestamp: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardPushResponse {
    pub accepted: bool,
    pub duplicate: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardSyncResult {
    pub item: Option<ClipboardItem>,
    pub delivered_to: Vec<String>,
    pub failed_peers: Vec<String>,
}

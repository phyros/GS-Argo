use crate::db::StoredPeer;
use crate::error::{ArgoError, Result};
use crate::path_safety::validate_and_sanitize_rel_path;
use crate::transfer::build_manifest_from_paths;
use crate::types::{
    ActiveHostBrowseSession, ArgoEvent, BrowseDownloadManifestResponse, BrowseListResponse,
    BrowseRoot, BrowseRootsResponse, BrowseSessionResponse, BrowseSessionStatus, DeviceOs,
    FsEntry, IncomingPolicy,
};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{broadcast, Notify};
use uuid::Uuid;

pub fn list_local_roots() -> BrowseRootsResponse {
    let mut drives = Vec::new();
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::GetLogicalDrives;
        let mask = unsafe { GetLogicalDrives() };
        for i in 0..26u32 {
            if (mask & (1 << i)) != 0 {
                let letter = (b'A' + i as u8) as char;
                let root = format!("{letter}:\\");
                drives.push(BrowseRoot {
                    label: format!("Local Disk ({letter}:)"),
                    path: root,
                    kind: "drive".into(),
                });
            }
        }
    }
    #[cfg(not(windows))]
    {
        drives.push(BrowseRoot {
            label: "Filesystem (/)".into(),
            path: "/".into(),
            kind: "drive".into(),
        });
    }

    let mut shortcuts = Vec::new();
    if let Some(ud) = directories::UserDirs::new() {
        let mut add = |label: &str, p: Option<&Path>| {
            if let Some(dir) = p {
                if dir.exists() {
                    shortcuts.push(BrowseRoot {
                        label: label.into(),
                        path: dir.to_string_lossy().to_string(),
                        kind: "shortcut".into(),
                    });
                }
            }
        };
        add("Home", Some(ud.home_dir()));
        add("Desktop", ud.desktop_dir());
        add("Documents", ud.document_dir());
        add("Downloads", ud.download_dir());
    }

    BrowseRootsResponse {
        os: DeviceOs::current(),
        separator: std::path::MAIN_SEPARATOR.to_string(),
        drives,
        shortcuts,
    }
}

pub fn list_local_dir(path: &str) -> Result<BrowseListResponse> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        let roots = list_local_roots();
        let entries = roots
            .drives
            .into_iter()
            .map(|d| FsEntry {
                name: d.label,
                path: d.path,
                is_dir: true,
                size: 0,
                mtime: None,
                readonly: false,
            })
            .collect();
        return Ok(BrowseListResponse {
            path: String::new(),
            parent_path: None,
            entries,
        });
    }

    let normalized = normalize_browse_path(trimmed);
    let dir_path = Path::new(&normalized);
    if !dir_path.is_dir() {
        return Err(ArgoError::Protocol(format!(
            "not a directory: {}",
            dir_path.display()
        )));
    }

    let read = std::fs::read_dir(dir_path)?;
    let mut entries = Vec::new();
    for item in read.flatten() {
        let p = item.path();
        let name = item.file_name().to_string_lossy().to_string();
        if let Ok(meta) = std::fs::metadata(&p) {
            let mtime = meta.modified().ok().and_then(|st| {
                st.duration_since(std::time::UNIX_EPOCH)
                    .ok()
                    .map(|d| d.as_secs() as i64)
            });
            entries.push(FsEntry {
                name,
                path: p.to_string_lossy().to_string(),
                is_dir: meta.is_dir(),
                size: if meta.is_dir() { 0 } else { meta.len() },
                mtime,
                readonly: meta.permissions().readonly(),
            });
        } else if let Ok(meta) = item.metadata() {
            entries.push(FsEntry {
                name,
                path: p.to_string_lossy().to_string(),
                is_dir: meta.is_dir(),
                size: 0,
                mtime: None,
                readonly: false,
            });
        }
    }

    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    let parent_path = compute_parent_path(dir_path);

    Ok(BrowseListResponse {
        path: normalized,
        parent_path,
        entries,
    })
}

pub fn local_mkdir(parent_path: &str, name: &str) -> Result<FsEntry> {
    let clean_name = validate_single_name(name)?;
    let parent = normalize_browse_path(parent_path.trim());
    if parent.is_empty() {
        return Err(ArgoError::PathInvalid(
            "cannot create folder at drive root list".into(),
        ));
    }
    let target = PathBuf::from(&parent).join(&clean_name);
    if target.exists() {
        return Err(ArgoError::Protocol(format!(
            "target already exists: {}",
            target.display()
        )));
    }
    std::fs::create_dir(&target)?;
    fs_entry_from_path(&target)
}

pub fn local_rename(path: &str, new_name: &str) -> Result<FsEntry> {
    let clean_name = validate_single_name(new_name)?;
    let normalized = normalize_browse_path(path.trim());
    let src = Path::new(&normalized);
    if is_filesystem_root(src) {
        return Err(ArgoError::PathInvalid(
            "cannot rename a filesystem or drive root".into(),
        ));
    }
    let parent = src.parent().ok_or_else(|| {
        ArgoError::PathInvalid("cannot rename root path".into())
    })?;
    let dst = parent.join(&clean_name);
    if dst.exists() {
        return Err(ArgoError::Protocol(format!(
            "destination already exists: {}",
            dst.display()
        )));
    }
    std::fs::rename(src, &dst)?;
    fs_entry_from_path(&dst)
}

pub fn local_delete(paths: &[String]) -> Result<()> {
    if paths.is_empty() {
        return Err(ArgoError::Protocol("no paths specified for deletion".into()));
    }
    for raw in paths {
        let normalized = normalize_browse_path(raw.trim());
        if normalized.is_empty() {
            return Err(ArgoError::PathInvalid("cannot delete empty path".into()));
        }
        let target = Path::new(&normalized);
        if is_filesystem_root(target) {
            return Err(ArgoError::PathInvalid(format!(
                "refusing to delete filesystem root: {}",
                target.display()
            )));
        }
        if !target.exists() {
            continue;
        }
        let meta = std::fs::symlink_metadata(target)?;
        if meta.is_dir() {
            std::fs::remove_dir_all(target)?;
        } else {
            std::fs::remove_file(target)?;
        }
    }
    Ok(())
}

fn validate_single_name(name: &str) -> Result<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return Err(ArgoError::PathInvalid(format!("invalid name: {name}")));
    }
    if trimmed.contains('/') || trimmed.contains('\\') {
        return Err(ArgoError::PathInvalid(format!(
            "name must not contain path separators: {name}"
        )));
    }
    let sanitized = validate_and_sanitize_rel_path(trimmed)?;
    Ok(sanitized.to_string_lossy().to_string())
}

fn normalize_browse_path(raw: &str) -> String {
    #[cfg(windows)]
    {
        let b = raw.as_bytes();
        if b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
            return format!("{}:\\", b[0] as char);
        }
    }
    raw.to_string()
}

fn is_filesystem_root(path: &Path) -> bool {
    let mut comps = path.components();
    match (comps.next(), comps.next(), comps.next()) {
        (Some(Component::Prefix(_)), Some(Component::RootDir), None) => true,
        (Some(Component::Prefix(_)), None, None) => true,
        (Some(Component::RootDir), None, None) => true,
        _ => path.parent().is_none(),
    }
}

fn compute_parent_path(dir: &Path) -> Option<String> {
    if is_filesystem_root(dir) {
        #[cfg(windows)]
        {
            // Navigate up from C:\ to the logical drives view ("")
            return Some(String::new());
        }
        #[cfg(not(windows))]
        {
            return None;
        }
    }
    dir.parent().map(|p| p.to_string_lossy().to_string())
}

fn fs_entry_from_path(path: &Path) -> Result<FsEntry> {
    let meta = std::fs::metadata(path)?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_string();
    let mtime = meta.modified().ok().and_then(|st| {
        st.duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs() as i64)
    });
    Ok(FsEntry {
        name,
        path: path.to_string_lossy().to_string(),
        is_dir: meta.is_dir(),
        size: if meta.is_dir() { 0 } else { meta.len() },
        mtime,
        readonly: meta.permissions().readonly(),
    })
}

// --- Host-side Browse Session Manager ---

struct BrowseMutable {
    status: BrowseSessionStatus,
    message: Option<String>,
    downloads: HashMap<String, HashMap<u64, PathBuf>>,
}

pub struct HostBrowseSession {
    pub session_id: String,
    pub peer_id: String,
    pub peer_name: String,
    pub started_at: i64,
    notify: Arc<Notify>,
    inner: Mutex<BrowseMutable>,
}

#[derive(Clone)]
pub struct BrowseManager {
    events: broadcast::Sender<ArgoEvent>,
    sessions: Arc<Mutex<HashMap<String, Arc<HostBrowseSession>>>>,
}

impl BrowseManager {
    pub fn new(events: broadcast::Sender<ArgoEvent>) -> Self {
        Self {
            events,
            sessions: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn handle_open_session(&self, peer: &StoredPeer) -> BrowseSessionResponse {
        let session_id = Uuid::new_v4().to_string();
        let now = chrono::Utc::now().timestamp();

        let status = match peer.incoming_policy {
            IncomingPolicy::Block => BrowseSessionStatus::Rejected,
            IncomingPolicy::AutoAccept => BrowseSessionStatus::Active,
            IncomingPolicy::Ask => BrowseSessionStatus::Pending,
        };

        if status == BrowseSessionStatus::Rejected {
            return BrowseSessionResponse {
                session_id,
                peer_id: peer.device_id.clone(),
                peer_name: peer.name.clone(),
                status,
                message: Some("Blocked by peer policy".into()),
            };
        }

        let session = Arc::new(HostBrowseSession {
            session_id: session_id.clone(),
            peer_id: peer.device_id.clone(),
            peer_name: peer.name.clone(),
            started_at: now,
            notify: Arc::new(Notify::new()),
            inner: Mutex::new(BrowseMutable {
                status,
                message: None,
                downloads: HashMap::new(),
            }),
        });

        self.sessions
            .lock()
            .unwrap()
            .insert(session_id.clone(), session);

        if status == BrowseSessionStatus::Active {
            let _ = self.events.send(ArgoEvent::BrowseSessionActive {
                session_id: session_id.clone(),
                peer_id: peer.device_id.clone(),
                peer_name: peer.name.clone(),
                role: "host".into(),
            });
        } else {
            let _ = self.events.send(ArgoEvent::IncomingBrowseRequest {
                session_id: session_id.clone(),
                peer_id: peer.device_id.clone(),
                peer_name: peer.name.clone(),
            });
        }

        BrowseSessionResponse {
            session_id,
            peer_id: peer.device_id.clone(),
            peer_name: peer.name.clone(),
            status,
            message: None,
        }
    }

    pub fn respond_session(&self, session_id: &str, allow: bool) -> Result<()> {
        let session = {
            let guard = self.sessions.lock().unwrap();
            guard
                .get(session_id)
                .cloned()
                .ok_or_else(|| ArgoError::Protocol(format!("browse session not found: {session_id}")))?
        };

        {
            let mut inner = session.inner.lock().unwrap();
            if inner.status != BrowseSessionStatus::Pending {
                return Err(ArgoError::Protocol("browse session is not pending".into()));
            }
            if allow {
                inner.status = BrowseSessionStatus::Active;
            } else {
                inner.status = BrowseSessionStatus::Rejected;
                inner.message = Some("Declined by host user".into());
            }
        }

        if allow {
            let _ = self.events.send(ArgoEvent::BrowseSessionActive {
                session_id: session.session_id.clone(),
                peer_id: session.peer_id.clone(),
                peer_name: session.peer_name.clone(),
                role: "host".into(),
            });
        } else {
            self.sessions.lock().unwrap().remove(session_id);
        }

        session.notify.notify_waiters();
        Ok(())
    }

    pub async fn get_session_status(
        &self,
        session_id: &str,
        peer_id: &str,
        wait: bool,
    ) -> Result<BrowseSessionResponse> {
        let session = {
            let guard = self.sessions.lock().unwrap();
            guard.get(session_id).cloned()
        };

        let Some(session) = session else {
            return Ok(BrowseSessionResponse {
                session_id: session_id.to_string(),
                peer_id: peer_id.to_string(),
                peer_name: String::new(),
                status: BrowseSessionStatus::Closed,
                message: Some("Session closed".into()),
            });
        };

        if session.peer_id != peer_id {
            return Err(ArgoError::Protocol("browse session peer mismatch".into()));
        }

        if wait {
            let is_pending = session.inner.lock().unwrap().status == BrowseSessionStatus::Pending;
            if is_pending {
                let _ = tokio::time::timeout(
                    Duration::from_secs(25),
                    session.notify.notified(),
                )
                .await;
            }
        }

        let inner = session.inner.lock().unwrap();
        Ok(BrowseSessionResponse {
            session_id: session.session_id.clone(),
            peer_id: session.peer_id.clone(),
            peer_name: session.peer_name.clone(),
            status: inner.status,
            message: inner.message.clone(),
        })
    }

    pub fn close_session(&self, session_id: &str, peer_id_opt: Option<&str>) -> Result<()> {
        let session = {
            let mut guard = self.sessions.lock().unwrap();
            if let Some(s) = guard.get(session_id) {
                if let Some(pid) = peer_id_opt {
                    if s.peer_id != pid {
                        return Err(ArgoError::Protocol("browse session peer mismatch".into()));
                    }
                }
            }
            guard.remove(session_id)
        };

        if let Some(s) = session {
            {
                let mut inner = s.inner.lock().unwrap();
                inner.status = BrowseSessionStatus::Closed;
                inner.downloads.clear();
            }
            s.notify.notify_waiters();
            let _ = self.events.send(ArgoEvent::BrowseSessionClosed {
                session_id: s.session_id.clone(),
                peer_id: s.peer_id.clone(),
                peer_name: s.peer_name.clone(),
            });
        }
        Ok(())
    }

    pub fn require_active_session(
        &self,
        session_id: &str,
        peer_id: &str,
    ) -> Result<Arc<HostBrowseSession>> {
        let session = {
            let guard = self.sessions.lock().unwrap();
            guard
                .get(session_id)
                .cloned()
                .ok_or_else(|| ArgoError::Protocol("browse session closed or not found".into()))?
        };
        if session.peer_id != peer_id {
            return Err(ArgoError::Protocol("browse session peer mismatch".into()));
        }
        let status = session.inner.lock().unwrap().status;
        if status != BrowseSessionStatus::Active {
            return Err(ArgoError::Protocol(format!(
                "browse session is not active ({status:?})"
            )));
        }
        Ok(session)
    }

    pub fn list_active_host_sessions(&self) -> Vec<ActiveHostBrowseSession> {
        let guard = self.sessions.lock().unwrap();
        guard
            .values()
            .filter_map(|s| {
                let inner = s.inner.lock().unwrap();
                if inner.status == BrowseSessionStatus::Active {
                    Some(ActiveHostBrowseSession {
                        session_id: s.session_id.clone(),
                        peer_id: s.peer_id.clone(),
                        peer_name: s.peer_name.clone(),
                        started_at: s.started_at,
                    })
                } else {
                    None
                }
            })
            .collect()
    }

    pub async fn prepare_download_manifest(
        &self,
        session_id: &str,
        peer_id: &str,
        paths: &[String],
    ) -> Result<BrowseDownloadManifestResponse> {
        let session = self.require_active_session(session_id, peer_id)?;
        let path_bufs: Vec<PathBuf> = paths
            .iter()
            .map(|p| PathBuf::from(normalize_browse_path(p.trim())))
            .collect();
        let (manifest, files) = build_manifest_from_paths(&path_bufs).await?;
        let download_id = Uuid::new_v4().to_string();

        let mut file_map = HashMap::new();
        for lf in files {
            file_map.insert(lf.entry.id, lf.abs_path);
        }

        {
            let mut inner = session.inner.lock().unwrap();
            if inner.status != BrowseSessionStatus::Active {
                return Err(ArgoError::Protocol("browse session closed".into()));
            }
            inner.downloads.insert(download_id.clone(), file_map);
        }

        Ok(BrowseDownloadManifestResponse {
            download_id,
            manifest,
        })
    }

    pub fn resolve_download_file(
        &self,
        session_id: &str,
        peer_id: &str,
        download_id: &str,
        file_id: u64,
    ) -> Result<PathBuf> {
        let session = self.require_active_session(session_id, peer_id)?;
        let inner = session.inner.lock().unwrap();
        inner
            .downloads
            .get(download_id)
            .and_then(|m| m.get(&file_id))
            .cloned()
            .ok_or_else(|| ArgoError::Protocol(format!("download file {file_id} not found")))
    }

    pub fn cleanup_download(&self, session_id: &str, peer_id: &str, download_id: &str) {
        if let Ok(session) = self.require_active_session(session_id, peer_id) {
            session.inner.lock().unwrap().downloads.remove(download_id);
        }
    }
}

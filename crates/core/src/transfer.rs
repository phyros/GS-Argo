use crate::db::{StateStore, StoredPeer};
use crate::error::{ArgoError, Result};
use crate::identity::DeviceIdentity;
use crate::pairing::format_host;
use crate::path_safety::validate_and_sanitize_rel_path;
use crate::storage::{LocalFsStorage, LocalFsStorageProvider, StorageProvider};
use crate::tls::{build_pinned_client_config, build_reqwest_client};
use crate::types::{
    ArgoEvent, BrowseDownloadManifestRequest, BrowseDownloadManifestResponse,
    BrowseUploadOfferRequest, ConflictPolicy, EntryType, FileUploadResponse, IncomingPolicy,
    ManifestEntry, TransferCompleteResponse, TransferDirection, TransferManifest,
    TransferOfferResponse, TransferRecord, TransferStatus, TransferStatusResponse,
    MAX_MANIFEST_BYTES,
};
use axum::body::Body;
use futures_util::stream::{self, StreamExt};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncSeekExt, AsyncWriteExt, BufWriter, SeekFrom};
use tokio::sync::{broadcast, Notify};
use tokio_util::io::ReaderStream;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const PARALLEL_UPLOADS: usize = 4;

struct IncomingFileState {
    entry: ManifestEntry,
    rel_path: PathBuf,
    completed: bool,
    skipped: bool,
}

struct IncomingMutable {
    status: TransferStatus,
    dest_dir: PathBuf,
    message: Option<String>,
    files: HashMap<u64, IncomingFileState>,
    resume_offsets: HashMap<String, u64>,
}

struct IncomingTransferState {
    transfer_id: String,
    peer_id: String,
    peer_name: String,
    root_name: String,
    total_bytes: u64,
    file_count: u64,
    conflict_policy: ConflictPolicy,
    dir_paths: Vec<PathBuf>,
    started_at: Instant,
    received_bytes: Arc<AtomicU64>,
    completed_files: Arc<AtomicU64>,
    cancel: CancellationToken,
    notify: Arc<Notify>,
    last_emit: Mutex<Instant>,
    last_activity: Mutex<Instant>,
    inner: Mutex<IncomingMutable>,
}

#[derive(Clone)]
pub struct ReceiveManager {
    db: StateStore,
    storage: LocalFsStorage,
    storage_provider: Arc<dyn StorageProvider>,
    staging_dir: PathBuf,
    events: broadcast::Sender<ArgoEvent>,
    transfers: Arc<Mutex<HashMap<String, Arc<IncomingTransferState>>>>,
}

impl ReceiveManager {
    pub fn new(
        db: StateStore,
        storage: LocalFsStorage,
        events: broadcast::Sender<ArgoEvent>,
    ) -> Self {
        Self::new_with_provider(
            db,
            storage,
            Arc::new(LocalFsStorageProvider),
            std::env::temp_dir().join("argo-parts"),
            events,
        )
    }

    pub fn new_with_provider(
        db: StateStore,
        storage: LocalFsStorage,
        storage_provider: Arc<dyn StorageProvider>,
        staging_dir: PathBuf,
        events: broadcast::Sender<ArgoEvent>,
    ) -> Self {
        Self {
            db,
            storage,
            storage_provider,
            staging_dir,
            events,
            transfers: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn is_uri_dest(dest_dir: &Path) -> bool {
        dest_dir.to_string_lossy().starts_with("content://")
    }

    fn part_path_for(&self, dest_dir: &Path, transfer_id: &str, rel_path: &Path) -> PathBuf {
        if Self::is_uri_dest(dest_dir) {
            LocalFsStorage::part_path(&self.staging_dir.join(transfer_id), rel_path)
        } else {
            LocalFsStorage::part_path(dest_dir, rel_path)
        }
    }

    async fn create_dest_dirs(&self, dest_dir: &Path, dir_paths: &[PathBuf]) -> Result<()> {
        if Self::is_uri_dest(dest_dir) {
            let dest_str = dest_dir.to_string_lossy().to_string();
            let provider = self.storage_provider.clone();
            let rels: Vec<String> = dir_paths
                .iter()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .collect();
            tokio::task::spawn_blocking(move || -> Result<()> {
                provider.create_dir_all(&dest_str, "")?;
                for rel in rels {
                    provider.create_dir_all(&dest_str, &rel)?;
                }
                Ok(())
            })
            .await
            .map_err(|e| ArgoError::Protocol(format!("create_dest_dirs panicked: {e}")))??;
        } else {
            self.storage.create_dir_all(dest_dir).await?;
            for rel_dir in dir_paths {
                self.storage.create_dir_all(&dest_dir.join(rel_dir)).await?;
            }
        }
        Ok(())
    }

    pub async fn handle_offer(
        &self,
        peer: &StoredPeer,
        manifest: TransferManifest,
    ) -> Result<TransferOfferResponse> {
        if manifest.total_bytes > MAX_MANIFEST_BYTES {
            return Err(ArgoError::Protocol(
                "manifest exceeds maximum allowed size".into(),
            ));
        }

        let mut dir_paths = Vec::new();
        let mut files = HashMap::new();
        let mut file_count: u64 = 0;

        for entry in &manifest.entries {
            let rel = validate_and_sanitize_rel_path(&entry.path)?;
            match entry.entry_type {
                EntryType::Dir => dir_paths.push(rel),
                EntryType::File => {
                    file_count += 1;
                    files.insert(
                        entry.id,
                        IncomingFileState {
                            entry: entry.clone(),
                            rel_path: rel,
                            completed: false,
                            skipped: false,
                        },
                    );
                }
            }
        }

        let settings = self.db.get_settings()?;
        let default_peer_dir = if settings.default_download_dir.starts_with("content://") {
            PathBuf::from(&settings.default_download_dir)
        } else {
            PathBuf::from(&settings.default_download_dir).join(&peer.name)
        };
        let dest_dir = peer
            .destination_dir
            .as_ref()
            .map(PathBuf::from)
            .unwrap_or(default_peer_dir);

        self.register_incoming_transfer(
            peer,
            manifest,
            dir_paths,
            files,
            file_count,
            dest_dir,
            false,
        )
        .await
    }

    pub async fn handle_browse_upload_offer(
        &self,
        peer: &StoredPeer,
        dest_dir: PathBuf,
        manifest: TransferManifest,
    ) -> Result<TransferOfferResponse> {
        if manifest.total_bytes > MAX_MANIFEST_BYTES {
            return Err(ArgoError::Protocol(
                "manifest exceeds maximum allowed size".into(),
            ));
        }

        let mut dir_paths = Vec::new();
        let mut files = HashMap::new();
        let mut file_count: u64 = 0;

        for entry in &manifest.entries {
            let rel = validate_and_sanitize_rel_path(&entry.path)?;
            match entry.entry_type {
                EntryType::Dir => dir_paths.push(rel),
                EntryType::File => {
                    file_count += 1;
                    files.insert(
                        entry.id,
                        IncomingFileState {
                            entry: entry.clone(),
                            rel_path: rel,
                            completed: false,
                            skipped: false,
                        },
                    );
                }
            }
        }

        self.register_incoming_transfer(
            peer,
            manifest,
            dir_paths,
            files,
            file_count,
            dest_dir,
            true,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn register_incoming_transfer(
        &self,
        peer: &StoredPeer,
        manifest: TransferManifest,
        dir_paths: Vec<PathBuf>,
        files: HashMap<u64, IncomingFileState>,
        file_count: u64,
        dest_dir: PathBuf,
        force_accept: bool,
    ) -> Result<TransferOfferResponse> {
        let now = chrono::Utc::now().timestamp();

        if !force_accept && peer.incoming_policy == IncomingPolicy::Block {
            let rec = TransferRecord {
                transfer_id: manifest.transfer_id.clone(),
                peer_id: peer.device_id.clone(),
                peer_name: peer.name.clone(),
                direction: TransferDirection::Receive,
                root_name: manifest.root.clone(),
                total_bytes: manifest.total_bytes,
                transferred_bytes: 0,
                file_count,
                status: TransferStatus::Rejected,
                destination_dir: Some(dest_dir.to_string_lossy().to_string()),
                error_message: Some("Blocked by peer policy".into()),
                created_at: now,
                finished_at: Some(now),
            };
            self.db.upsert_transfer(&rec)?;
            let _ = self.events.send(ArgoEvent::TransferRejected {
                transfer_id: manifest.transfer_id.clone(),
                peer_id: peer.device_id.clone(),
                direction: TransferDirection::Receive,
                root_name: manifest.root.clone(),
            });
            return Ok(TransferOfferResponse {
                transfer_id: manifest.transfer_id,
                status: TransferStatus::Rejected,
                resume_offsets: HashMap::new(),
                message: Some("Rejected by receiver policy".into()),
            });
        }

        let dest_str = dest_dir.to_string_lossy().to_string();
        if let Some(avail) = self
            .storage_provider
            .available_space(&dest_str)
            .or_else(|| {
                if Self::is_uri_dest(&dest_dir) {
                    self.storage.available_space(&self.staging_dir).ok()
                } else {
                    self.storage.available_space(&dest_dir).ok()
                }
            })
        {
            if avail < manifest.total_bytes {
                return Err(ArgoError::InsufficientSpace {
                    needed: manifest.total_bytes,
                    available: avail,
                });
            }
        }

        let resume_offsets = self
            .compute_resume_offsets(&dest_dir, &manifest.transfer_id, &files)
            .await;

        let initial_status = if force_accept {
            TransferStatus::Accepted
        } else {
            match peer.incoming_policy {
                IncomingPolicy::AutoAccept => TransferStatus::Accepted,
                IncomingPolicy::Ask => TransferStatus::Pending,
                IncomingPolicy::Block => TransferStatus::Rejected,
            }
        };

        if initial_status == TransferStatus::Accepted {
            self.create_dest_dirs(&dest_dir, &dir_paths).await?;
        }

        let rec = TransferRecord {
            transfer_id: manifest.transfer_id.clone(),
            peer_id: peer.device_id.clone(),
            peer_name: peer.name.clone(),
            direction: TransferDirection::Receive,
            root_name: manifest.root.clone(),
            total_bytes: manifest.total_bytes,
            transferred_bytes: 0,
            file_count,
            status: initial_status,
            destination_dir: Some(dest_dir.to_string_lossy().to_string()),
            error_message: None,
            created_at: now,
            finished_at: None,
        };
        self.db.upsert_transfer(&rec)?;

        let state = Arc::new(IncomingTransferState {
            transfer_id: manifest.transfer_id.clone(),
            peer_id: peer.device_id.clone(),
            peer_name: peer.name.clone(),
            root_name: manifest.root.clone(),
            total_bytes: manifest.total_bytes,
            file_count,
            conflict_policy: peer.conflict_policy,
            dir_paths,
            started_at: Instant::now(),
            received_bytes: Arc::new(AtomicU64::new(0)),
            completed_files: Arc::new(AtomicU64::new(0)),
            cancel: CancellationToken::new(),
            notify: Arc::new(Notify::new()),
            last_emit: Mutex::new(Instant::now() - Duration::from_secs(1)),
            last_activity: Mutex::new(Instant::now()),
            inner: Mutex::new(IncomingMutable {
                status: initial_status,
                dest_dir: dest_dir.clone(),
                message: None,
                files,
                resume_offsets: resume_offsets.clone(),
            }),
        });

        self.transfers
            .lock()
            .unwrap()
            .insert(manifest.transfer_id.clone(), state);

        if initial_status == TransferStatus::Pending {
            let _ = self.events.send(ArgoEvent::IncomingTransferRequest {
                transfer_id: manifest.transfer_id.clone(),
                peer_id: peer.device_id.clone(),
                peer_name: peer.name.clone(),
                root_name: manifest.root,
                total_bytes: manifest.total_bytes,
                file_count,
                destination_dir: dest_dir.to_string_lossy().to_string(),
            });
        }

        Ok(TransferOfferResponse {
            transfer_id: manifest.transfer_id,
            status: initial_status,
            resume_offsets,
            message: None,
        })
    }

    async fn compute_resume_offsets(
        &self,
        dest_dir: &Path,
        transfer_id: &str,
        files: &HashMap<u64, IncomingFileState>,
    ) -> HashMap<String, u64> {
        let mut offsets = HashMap::new();
        for (id, fstate) in files {
            let p = self.part_path_for(dest_dir, transfer_id, &fstate.rel_path);
            let len = self.storage.get_part_len(&p).await.unwrap_or(0);
            let max_size = fstate.entry.size.unwrap_or(0);
            let valid = if len <= max_size { len } else { 0 };
            offsets.insert(id.to_string(), valid);
        }
        offsets
    }

    pub async fn respond(
        &self,
        transfer_id: &str,
        accept: bool,
        destination_override: Option<PathBuf>,
    ) -> Result<()> {
        let state = {
            let guard = self.transfers.lock().unwrap();
            guard
                .get(transfer_id)
                .cloned()
                .ok_or_else(|| ArgoError::TransferNotFound(transfer_id.to_string()))?
        };

        let (dest_dir, dir_paths, files_snapshot) = {
            let mut inner = state.inner.lock().unwrap();
            if inner.status != TransferStatus::Pending {
                return Err(ArgoError::Protocol(format!(
                    "transfer {transfer_id} is not pending"
                )));
            }
            if let Some(ov) = destination_override {
                inner.dest_dir = ov;
            }
            if !accept {
                inner.status = TransferStatus::Rejected;
                inner.message = Some("Declined by receiver".into());
                drop(inner);
                self.transfers.lock().unwrap().remove(transfer_id);
                self.db.finish_transfer(
                    transfer_id,
                    TransferStatus::Rejected,
                    0,
                    Some("Declined by receiver"),
                )?;
                let _ = self.events.send(ArgoEvent::TransferRejected {
                    transfer_id: transfer_id.to_string(),
                    peer_id: state.peer_id.clone(),
                    direction: TransferDirection::Receive,
                    root_name: state.root_name.clone(),
                });
                state.notify.notify_waiters();
                return Ok(());
            }

            let avail_opt = self
                .storage_provider
                .available_space(&inner.dest_dir.to_string_lossy())
                .or_else(|| {
                    if Self::is_uri_dest(&inner.dest_dir) {
                        self.storage.available_space(&self.staging_dir).ok()
                    } else {
                        self.storage.available_space(&inner.dest_dir).ok()
                    }
                });
            if let Some(avail) = avail_opt {
                if avail < state.total_bytes {
                    return Err(ArgoError::InsufficientSpace {
                        needed: state.total_bytes,
                        available: avail,
                    });
                }
            }

            let files_snap: Vec<(u64, PathBuf, u64)> = inner
                .files
                .iter()
                .map(|(id, f)| (*id, f.rel_path.clone(), f.entry.size.unwrap_or(0)))
                .collect();
            (
                inner.dest_dir.clone(),
                state.dir_paths.clone(),
                files_snap,
            )
        };

        self.create_dest_dirs(&dest_dir, &dir_paths).await?;

        let mut recomputed = HashMap::new();
        for (id, rel, max_size) in files_snapshot {
            let p = self.part_path_for(&dest_dir, transfer_id, &rel);
            let len = self.storage.get_part_len(&p).await.unwrap_or(0);
            recomputed.insert(id.to_string(), if len <= max_size { len } else { 0 });
        }

        {
            let mut inner = state.inner.lock().unwrap();
            inner.resume_offsets = recomputed;
            inner.status = TransferStatus::Accepted;
        }
        *state.last_activity.lock().unwrap() = Instant::now();
        let rec = TransferRecord {
            transfer_id: transfer_id.to_string(),
            peer_id: state.peer_id.clone(),
            peer_name: state.peer_name.clone(),
            direction: TransferDirection::Receive,
            root_name: state.root_name.clone(),
            total_bytes: state.total_bytes,
            transferred_bytes: 0,
            file_count: state.file_count,
            status: TransferStatus::Accepted,
            destination_dir: Some(dest_dir.to_string_lossy().to_string()),
            error_message: None,
            created_at: chrono::Utc::now().timestamp(),
            finished_at: None,
        };
        let _ = self.db.upsert_transfer(&rec);
        state.notify.notify_waiters();
        Ok(())
    }

    pub async fn get_status(
        &self,
        transfer_id: &str,
        peer_id: &str,
        wait: bool,
    ) -> Result<TransferStatusResponse> {
        let state = {
            let guard = self.transfers.lock().unwrap();
            guard
                .get(transfer_id)
                .cloned()
                .ok_or_else(|| ArgoError::TransferNotFound(transfer_id.to_string()))?
        };
        if state.peer_id != peer_id {
            return Err(ArgoError::TransferNotFound(transfer_id.to_string()));
        }

        if wait {
            let is_pending = state.inner.lock().unwrap().status == TransferStatus::Pending;
            if is_pending {
                let _ = tokio::time::timeout(
                    Duration::from_secs(25),
                    state.notify.notified(),
                )
                .await;
            }
        }

        let inner = state.inner.lock().unwrap();
        Ok(TransferStatusResponse {
            transfer_id: state.transfer_id.clone(),
            status: inner.status,
            resume_offsets: inner.resume_offsets.clone(),
            received_bytes: state.received_bytes.load(Ordering::Relaxed),
            message: inner.message.clone(),
        })
    }

    pub async fn receive_file_chunk(
        &self,
        transfer_id: &str,
        peer_id: &str,
        file_id: u64,
        offset: u64,
        body: Body,
    ) -> Result<FileUploadResponse> {
        let state = {
            let guard = self.transfers.lock().unwrap();
            guard
                .get(transfer_id)
                .cloned()
                .ok_or_else(|| ArgoError::TransferNotFound(transfer_id.to_string()))?
        };
        if state.peer_id != peer_id {
            return Err(ArgoError::TransferNotFound(transfer_id.to_string()));
        }

        let (dest_dir, rel_path, expected_size, expected_hash, mtime) = {
            let mut inner = state.inner.lock().unwrap();
            match inner.status {
                TransferStatus::Accepted | TransferStatus::InProgress => {
                    inner.status = TransferStatus::InProgress;
                }
                TransferStatus::Cancelled => return Err(ArgoError::Cancelled),
                TransferStatus::Rejected => {
                    return Err(ArgoError::TransferRejected("transfer rejected".into()))
                }
                _ => {
                    return Err(ArgoError::Protocol(format!(
                        "cannot upload in status {:?}",
                        inner.status
                    )))
                }
            }
            let dest = inner.dest_dir.clone();
            let f = inner
                .files
                .get(&file_id)
                .ok_or_else(|| ArgoError::Protocol(format!("unknown fileId {file_id}")))?;
            (
                dest,
                f.rel_path.clone(),
                f.entry.size.unwrap_or(0),
                f.entry.blake3.clone(),
                f.entry.mtime,
            )
        };

        if offset > expected_size {
            return Err(ArgoError::Protocol(format!(
                "offset {offset} exceeds expected size {expected_size}"
            )));
        }

        let part_path = self.part_path_for(&dest_dir, transfer_id, &rel_path);
        let file = self.storage.open_part_for_write(&part_path, offset).await?;
        let mut writer = BufWriter::with_capacity(256 * 1024, file);

        // Credit resumed bytes if starting mid-file
        if offset > 0 {
            state.received_bytes.fetch_add(offset, Ordering::Relaxed);
        }

        let mut stream = body.into_data_stream();
        let mut bytes_written = offset;
        *state.last_activity.lock().unwrap() = Instant::now();

        while let Some(chunk_res) = tokio::select! {
            _ = state.cancel.cancelled() => {
                let _ = writer.flush().await;
                return Err(ArgoError::Cancelled);
            }
            item = stream.next() => item,
        } {
            let chunk = chunk_res.map_err(|e| ArgoError::Protocol(format!("body stream error: {e}")))?;
            writer.write_all(&chunk).await?;
            let len = chunk.len() as u64;
            bytes_written += len;
            *state.last_activity.lock().unwrap() = Instant::now();
            let total_rx = state.received_bytes.fetch_add(len, Ordering::Relaxed) + len;
            self.maybe_emit_receive_progress(&state, total_rx);
        }

        writer.flush().await?;
        drop(writer);

        if bytes_written != expected_size {
            return Err(ArgoError::Protocol(format!(
                "incomplete upload for file {file_id}: got {bytes_written}, expected {expected_size}"
            )));
        }

        if let Some(ref exp_hash) = expected_hash {
            let actual_hash = self.storage.hash_file_blake3(&part_path).await?;
            if &actual_hash != exp_hash {
                let _ = self.storage.remove_part(&part_path).await;
                return Err(ArgoError::ChecksumMismatch(
                    rel_path.to_string_lossy().to_string(),
                ));
            }
        }

        let skipped = if Self::is_uri_dest(&dest_dir) {
            let dest_str = dest_dir.to_string_lossy().to_string();
            let rel_str = rel_path.to_string_lossy().replace('\\', "/");
            let provider = self.storage_provider.clone();
            let part_clone = part_path.clone();
            let cp = state.conflict_policy;
            let committed = tokio::task::spawn_blocking(move || {
                provider.commit_file(&dest_str, &rel_str, &part_clone, cp, mtime)
            })
            .await
            .map_err(|e| ArgoError::Protocol(format!("commit_file panicked: {e}")))??;
            let _ = self.storage.remove_part(&part_path).await;
            !committed
        } else {
            let target_path = LocalFsStorage::final_target_path(&dest_dir, &rel_path);
            let final_opt = self
                .storage
                .finalize_part(&part_path, &target_path, state.conflict_policy, mtime)
                .await?;
            final_opt.is_none()
        };
        {
            let mut inner = state.inner.lock().unwrap();
            if let Some(f) = inner.files.get_mut(&file_id) {
                f.completed = true;
                f.skipped = skipped;
            }
        }
        state.completed_files.fetch_add(1, Ordering::Relaxed);

        Ok(FileUploadResponse {
            file_id,
            bytes_written,
            verified: true,
            skipped,
        })
    }

    fn maybe_emit_receive_progress(&self, state: &IncomingTransferState, total_rx: u64) {
        let mut last = state.last_emit.lock().unwrap();
        if last.elapsed() < Duration::from_millis(120) {
            return;
        }
        *last = Instant::now();
        let elapsed = state.started_at.elapsed().as_secs_f64().max(0.05);
        let speed = (total_rx as f64 / elapsed) as u64;
        let _ = self.events.send(ArgoEvent::TransferProgress {
            transfer_id: state.transfer_id.clone(),
            peer_id: state.peer_id.clone(),
            peer_name: state.peer_name.clone(),
            direction: TransferDirection::Receive,
            root_name: state.root_name.clone(),
            bytes_transferred: total_rx.min(state.total_bytes),
            total_bytes: state.total_bytes,
            files_completed: state.completed_files.load(Ordering::Relaxed),
            file_count: state.file_count,
            speed_bytes_per_sec: speed,
        });
    }

    pub async fn complete_transfer(
        &self,
        transfer_id: &str,
        peer_id: &str,
    ) -> Result<TransferCompleteResponse> {
        let state = {
            let guard = self.transfers.lock().unwrap();
            guard
                .get(transfer_id)
                .cloned()
                .ok_or_else(|| ArgoError::TransferNotFound(transfer_id.to_string()))?
        };
        if state.peer_id != peer_id {
            return Err(ArgoError::TransferNotFound(transfer_id.to_string()));
        }

        let (dest_dir, all_done) = {
            let inner = state.inner.lock().unwrap();
            let all_done = inner.files.values().all(|f| f.completed);
            (inner.dest_dir.clone(), all_done)
        };

        if !all_done {
            return Err(ArgoError::Protocol(
                "cannot complete transfer: some files are still missing".into(),
            ));
        }

        self.create_dest_dirs(&dest_dir, &state.dir_paths).await?;
        if Self::is_uri_dest(&dest_dir) {
            let _ = tokio::fs::remove_dir_all(self.staging_dir.join(transfer_id)).await;
        }

        {
            let mut inner = state.inner.lock().unwrap();
            inner.status = TransferStatus::Completed;
        }
        self.transfers.lock().unwrap().remove(transfer_id);

        self.db.finish_transfer(
            transfer_id,
            TransferStatus::Completed,
            state.total_bytes,
            None,
        )?;

        let _ = self.events.send(ArgoEvent::TransferCompleted {
            transfer_id: transfer_id.to_string(),
            peer_id: state.peer_id.clone(),
            direction: TransferDirection::Receive,
            root_name: state.root_name.clone(),
            destination_dir: Some(dest_dir.to_string_lossy().to_string()),
        });

        Ok(TransferCompleteResponse {
            transfer_id: transfer_id.to_string(),
            status: TransferStatus::Completed,
        })
    }

    pub async fn cancel_transfer(&self, transfer_id: &str, peer_id_opt: Option<&str>) -> Result<()> {
        let state = {
            let mut guard = self.transfers.lock().unwrap();
            if let Some(pid) = peer_id_opt {
                if let Some(s) = guard.get(transfer_id) {
                    if s.peer_id != pid {
                        return Err(ArgoError::TransferNotFound(transfer_id.to_string()));
                    }
                }
            }
            guard.remove(transfer_id)
        };
        if let Some(state) = state {
            state.cancel.cancel();
            {
                let mut inner = state.inner.lock().unwrap();
                inner.status = TransferStatus::Cancelled;
                inner.message = Some("Cancelled".into());
            }
            state.notify.notify_waiters();
            let rx = state.received_bytes.load(Ordering::Relaxed);
            let _ = self.db.finish_transfer(
                transfer_id,
                TransferStatus::Cancelled,
                rx,
                Some("Cancelled"),
            );
            let _ = self.events.send(ArgoEvent::TransferCancelled {
                transfer_id: transfer_id.to_string(),
                peer_id: state.peer_id.clone(),
                direction: TransferDirection::Receive,
                root_name: state.root_name.clone(),
            });
            Ok(())
        } else {
            Err(ArgoError::TransferNotFound(transfer_id.to_string()))
        }
    }

    pub fn sweep_stale_transfers(&self, max_idle: Duration) {
        let stale: Vec<Arc<IncomingTransferState>> = {
            let mut guard = self.transfers.lock().unwrap();
            let stale_ids: Vec<String> = guard
                .iter()
                .filter_map(|(id, st)| {
                    let status = st.inner.lock().unwrap().status;
                    let idle = st.last_activity.lock().unwrap().elapsed();
                    if matches!(status, TransferStatus::Accepted | TransferStatus::InProgress)
                        && idle > max_idle
                    {
                        Some(id.clone())
                    } else {
                        None
                    }
                })
                .collect();
            stale_ids
                .into_iter()
                .filter_map(|id| guard.remove(&id))
                .collect()
        };

        for state in stale {
            state.cancel.cancel();
            {
                let mut inner = state.inner.lock().unwrap();
                inner.status = TransferStatus::Failed;
                inner.message = Some("Transfer timed out".into());
            }
            state.notify.notify_waiters();
            let rx = state.received_bytes.load(Ordering::Relaxed);
            let _ = self.db.finish_transfer(
                &state.transfer_id,
                TransferStatus::Failed,
                rx,
                Some("Transfer timed out"),
            );
            let _ = self.events.send(ArgoEvent::TransferFailed {
                transfer_id: state.transfer_id.clone(),
                peer_id: state.peer_id.clone(),
                direction: TransferDirection::Receive,
                root_name: state.root_name.clone(),
                error: "Transfer timed out".into(),
            });
        }
    }
}

#[derive(Clone)]
pub(crate) struct LocalSourceFile {
    pub(crate) entry: ManifestEntry,
    pub(crate) abs_path: PathBuf,
}

#[derive(Clone)]
pub struct SendManager {
    identity: DeviceIdentity,
    db: StateStore,
    events: broadcast::Sender<ArgoEvent>,
    active_cancels: Arc<Mutex<HashMap<String, CancellationToken>>>,
}

impl SendManager {
    pub fn new(
        identity: DeviceIdentity,
        db: StateStore,
        events: broadcast::Sender<ArgoEvent>,
    ) -> Self {
        Self {
            identity,
            db,
            events,
            active_cancels: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn cancel_send(&self, transfer_id: &str) -> bool {
        if let Some(tok) = self.active_cancels.lock().unwrap().get(transfer_id) {
            tok.cancel();
            true
        } else {
            false
        }
    }

    pub async fn send_paths(
        &self,
        peer: StoredPeer,
        host: String,
        port: u16,
        paths: Vec<PathBuf>,
    ) -> Result<String> {
        if paths.is_empty() {
            return Err(ArgoError::Protocol("no paths selected to send".into()));
        }

        let (manifest, local_files) = build_manifest_from_paths(&paths).await?;
        let transfer_id = manifest.transfer_id.clone();
        let file_count = local_files.len() as u64;
        let total_bytes = manifest.total_bytes;
        let root_name = manifest.root.clone();

        let tls_cfg = build_pinned_client_config(&self.identity, peer.cert_der.clone())?;
        let client = build_reqwest_client(tls_cfg)?;
        let base_url = format!("https://{}:{}", format_host(&host), port);

        let now = chrono::Utc::now().timestamp();
        self.db.upsert_transfer(&TransferRecord {
            transfer_id: transfer_id.clone(),
            peer_id: peer.device_id.clone(),
            peer_name: peer.name.clone(),
            direction: TransferDirection::Send,
            root_name: root_name.clone(),
            total_bytes,
            transferred_bytes: 0,
            file_count,
            status: TransferStatus::Pending,
            destination_dir: None,
            error_message: None,
            created_at: now,
            finished_at: None,
        })?;

        let cancel = CancellationToken::new();
        self.active_cancels
            .lock()
            .unwrap()
            .insert(transfer_id.clone(), cancel.clone());

        let offer_resp = client
            .post(format!("{base_url}/v1/transfers"))
            .json(&manifest)
            .send()
            .await?;

        if !offer_resp.status().is_success() {
            let txt = offer_resp.text().await.unwrap_or_default();
            self.active_cancels.lock().unwrap().remove(&transfer_id);
            let _ = self.db.finish_transfer(
                &transfer_id,
                TransferStatus::Failed,
                0,
                Some(&txt),
            );
            return Err(ArgoError::Protocol(format!("transfer offer failed: {txt}")));
        }

        let mut offer: TransferOfferResponse = offer_resp.json().await?;
        let mut resume_offsets = offer.resume_offsets;

        while offer.status == TransferStatus::Pending {
            if cancel.is_cancelled() {
                let _ = client
                    .delete(format!("{base_url}/v1/transfers/{transfer_id}"))
                    .send()
                    .await;
                self.active_cancels.lock().unwrap().remove(&transfer_id);
                let _ = self.db.finish_transfer(
                    &transfer_id,
                    TransferStatus::Cancelled,
                    0,
                    Some("Cancelled by sender"),
                );
                return Err(ArgoError::Cancelled);
            }

            let status_resp = tokio::select! {
                _ = cancel.cancelled() => {
                    let _ = client.delete(format!("{base_url}/v1/transfers/{transfer_id}")).send().await;
                    self.active_cancels.lock().unwrap().remove(&transfer_id);
                    let _ = self.db.finish_transfer(&transfer_id, TransferStatus::Cancelled, 0, Some("Cancelled by sender"));
                    return Err(ArgoError::Cancelled);
                }
                r = client.get(format!("{base_url}/v1/transfers/{transfer_id}?wait=true")).send() => r?,
            };
            let st: TransferStatusResponse = status_resp.json().await?;
            offer.status = st.status;
            offer.message = st.message;
            resume_offsets = st.resume_offsets;
        }

        if offer.status == TransferStatus::Rejected {
            self.active_cancels.lock().unwrap().remove(&transfer_id);
            let msg = offer.message.unwrap_or_else(|| "Rejected by receiver".into());
            let _ = self.db.finish_transfer(
                &transfer_id,
                TransferStatus::Rejected,
                0,
                Some(&msg),
            );
            let _ = self.events.send(ArgoEvent::TransferRejected {
                transfer_id: transfer_id.clone(),
                peer_id: peer.device_id.clone(),
                direction: TransferDirection::Send,
                root_name,
            });
            return Err(ArgoError::TransferRejected(msg));
        }

        if offer.status == TransferStatus::Cancelled {
            self.active_cancels.lock().unwrap().remove(&transfer_id);
            let _ = self.db.finish_transfer(
                &transfer_id,
                TransferStatus::Cancelled,
                0,
                Some("Cancelled"),
            );
            return Err(ArgoError::Cancelled);
        }

        let _ = self
            .db
            .update_transfer_progress(&transfer_id, 0, TransferStatus::InProgress);

        self.upload_files_and_complete(
            peer,
            client,
            base_url,
            transfer_id,
            root_name,
            total_bytes,
            local_files,
            resume_offsets,
            cancel,
        )
        .await
    }

    pub async fn send_paths_to_browse_session(
        &self,
        peer: StoredPeer,
        host: String,
        port: u16,
        session_id: String,
        dest_dir: String,
        paths: Vec<PathBuf>,
    ) -> Result<String> {
        if paths.is_empty() {
            return Err(ArgoError::Protocol("no paths selected to send".into()));
        }
        let (manifest, local_files) = build_manifest_from_paths(&paths).await?;
        let transfer_id = manifest.transfer_id.clone();
        let file_count = local_files.len() as u64;
        let total_bytes = manifest.total_bytes;
        let root_name = manifest.root.clone();

        let tls_cfg = build_pinned_client_config(&self.identity, peer.cert_der.clone())?;
        let client = build_reqwest_client(tls_cfg)?;
        let base_url = format!("https://{}:{}", format_host(&host), port);

        let now = chrono::Utc::now().timestamp();
        self.db.upsert_transfer(&TransferRecord {
            transfer_id: transfer_id.clone(),
            peer_id: peer.device_id.clone(),
            peer_name: peer.name.clone(),
            direction: TransferDirection::Send,
            root_name: root_name.clone(),
            total_bytes,
            transferred_bytes: 0,
            file_count,
            status: TransferStatus::InProgress,
            destination_dir: Some(dest_dir.clone()),
            error_message: None,
            created_at: now,
            finished_at: None,
        })?;

        let cancel = CancellationToken::new();
        self.active_cancels
            .lock()
            .unwrap()
            .insert(transfer_id.clone(), cancel.clone());

        let offer_resp = client
            .post(format!("{base_url}/v1/browse/sessions/{session_id}/upload"))
            .json(&BrowseUploadOfferRequest { dest_dir, manifest })
            .send()
            .await?;

        if !offer_resp.status().is_success() {
            let txt = offer_resp.text().await.unwrap_or_default();
            self.active_cancels.lock().unwrap().remove(&transfer_id);
            let _ = self
                .db
                .finish_transfer(&transfer_id, TransferStatus::Failed, 0, Some(&txt));
            return Err(ArgoError::Protocol(format!("browse upload offer failed: {txt}")));
        }

        let offer: TransferOfferResponse = offer_resp.json().await?;
        self.upload_files_and_complete(
            peer,
            client,
            base_url,
            transfer_id,
            root_name,
            total_bytes,
            local_files,
            offer.resume_offsets,
            cancel,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn upload_files_and_complete(
        &self,
        peer: StoredPeer,
        client: reqwest::Client,
        base_url: String,
        transfer_id: String,
        root_name: String,
        total_bytes: u64,
        local_files: Vec<LocalSourceFile>,
        resume_offsets: HashMap<String, u64>,
        cancel: CancellationToken,
    ) -> Result<String> {
        let file_count = local_files.len() as u64;

        let sent_bytes = Arc::new(AtomicU64::new(0));
        let completed_files = Arc::new(AtomicU64::new(0));
        let started_at = Instant::now();
        let last_emit = Arc::new(Mutex::new(Instant::now() - Duration::from_secs(1)));

        let upload_results: Vec<Result<()>> = stream::iter(local_files.into_iter())
            .map(|lf| {
                let client = client.clone();
                let base_url = base_url.clone();
                let tid = transfer_id.clone();
                let pid = peer.device_id.clone();
                let pname = peer.name.clone();
                let rname = root_name.clone();
                let cancel = cancel.clone();
                let sent_bytes = sent_bytes.clone();
                let completed_files = completed_files.clone();
                let last_emit = last_emit.clone();
                let events = self.events.clone();
                let offset = *resume_offsets.get(&lf.entry.id.to_string()).unwrap_or(&0);

                async move {
                    if cancel.is_cancelled() {
                        return Err(ArgoError::Cancelled);
                    }
                    let size = lf.entry.size.unwrap_or(0);
                    let valid_offset = if offset <= size { offset } else { 0 };
                    if valid_offset > 0 {
                        sent_bytes.fetch_add(valid_offset, Ordering::Relaxed);
                    }

                    let mut file = tokio::fs::File::open(&lf.abs_path).await?;
                    if valid_offset > 0 {
                        file.seek(SeekFrom::Start(valid_offset)).await?;
                    }

                    let sb = sent_bytes.clone();
                    let cf = completed_files.clone();
                    let le = last_emit.clone();
                    let ev = events.clone();
                    let tid_c = tid.clone();
                    let pid_c = pid.clone();
                    let pname_c = pname.clone();
                    let rname_c = rname.clone();

                    let reader_stream = ReaderStream::with_capacity(file, 256 * 1024).map(move |res| {
                        if let Ok(ref bytes) = res {
                            let cur = sb.fetch_add(bytes.len() as u64, Ordering::Relaxed) + bytes.len() as u64;
                            let mut guard = le.lock().unwrap();
                            if guard.elapsed() >= Duration::from_millis(120) {
                                *guard = Instant::now();
                                let elapsed = started_at.elapsed().as_secs_f64().max(0.05);
                                let speed = (cur as f64 / elapsed) as u64;
                                let _ = ev.send(ArgoEvent::TransferProgress {
                                    transfer_id: tid_c.clone(),
                                    peer_id: pid_c.clone(),
                                    peer_name: pname_c.clone(),
                                    direction: TransferDirection::Send,
                                    root_name: rname_c.clone(),
                                    bytes_transferred: cur.min(total_bytes),
                                    total_bytes,
                                    files_completed: cf.load(Ordering::Relaxed),
                                    file_count,
                                    speed_bytes_per_sec: speed,
                                });
                            }
                        }
                        res
                    });

                    let url = format!(
                        "{base_url}/v1/transfers/{tid}/files/{}?offset={valid_offset}",
                        lf.entry.id
                    );
                    let resp = tokio::select! {
                        _ = cancel.cancelled() => return Err(ArgoError::Cancelled),
                        r = client.put(&url).body(reqwest::Body::wrap_stream(reader_stream)).send() => r?,
                    };

                    if !resp.status().is_success() {
                        let txt = resp.text().await.unwrap_or_default();
                        return Err(ArgoError::Protocol(format!(
                            "file upload {} failed: {txt}",
                            lf.entry.path
                        )));
                    }

                    completed_files.fetch_add(1, Ordering::Relaxed);
                    Ok(())
                }
            })
            .buffer_unordered(PARALLEL_UPLOADS)
            .collect()
            .await;

        self.active_cancels.lock().unwrap().remove(&transfer_id);

        if cancel.is_cancelled() {
            let _ = client
                .delete(format!("{base_url}/v1/transfers/{transfer_id}"))
                .send()
                .await;
            let sx = sent_bytes.load(Ordering::Relaxed);
            let _ = self.db.finish_transfer(
                &transfer_id,
                TransferStatus::Cancelled,
                sx,
                Some("Cancelled"),
            );
            let _ = self.events.send(ArgoEvent::TransferCancelled {
                transfer_id: transfer_id.clone(),
                peer_id: peer.device_id,
                direction: TransferDirection::Send,
                root_name,
            });
            return Err(ArgoError::Cancelled);
        }

        for r in upload_results {
            if let Err(e) = r {
                let _ = client
                    .delete(format!("{base_url}/v1/transfers/{transfer_id}"))
                    .send()
                    .await;
                let msg = e.to_string();
                let sx = sent_bytes.load(Ordering::Relaxed);
                let _ = self
                    .db
                    .finish_transfer(&transfer_id, TransferStatus::Failed, sx, Some(&msg));
                let _ = self.events.send(ArgoEvent::TransferFailed {
                    transfer_id: transfer_id.clone(),
                    peer_id: peer.device_id,
                    direction: TransferDirection::Send,
                    root_name,
                    error: msg,
                });
                return Err(e);
            }
        }

        let comp_resp = client
            .post(format!("{base_url}/v1/transfers/{transfer_id}/complete"))
            .send()
            .await?;
        if !comp_resp.status().is_success() {
            let txt = comp_resp.text().await.unwrap_or_default();
            let _ = client
                .delete(format!("{base_url}/v1/transfers/{transfer_id}"))
                .send()
                .await;
            let _ = self.db.finish_transfer(
                &transfer_id,
                TransferStatus::Failed,
                sent_bytes.load(Ordering::Relaxed),
                Some(&txt),
            );
            return Err(ArgoError::Protocol(format!(
                "transfer complete failed: {txt}"
            )));
        }

        let _ = self.events.send(ArgoEvent::TransferProgress {
            transfer_id: transfer_id.clone(),
            peer_id: peer.device_id.clone(),
            peer_name: peer.name.clone(),
            direction: TransferDirection::Send,
            root_name: root_name.clone(),
            bytes_transferred: total_bytes,
            total_bytes,
            files_completed: file_count,
            file_count,
            speed_bytes_per_sec: (total_bytes as f64 / started_at.elapsed().as_secs_f64().max(0.05))
                as u64,
        });

        self.db
            .finish_transfer(&transfer_id, TransferStatus::Completed, total_bytes, None)?;

        let _ = self.events.send(ArgoEvent::TransferCompleted {
            transfer_id: transfer_id.clone(),
            peer_id: peer.device_id,
            direction: TransferDirection::Send,
            root_name,
            destination_dir: None,
        });

        Ok(transfer_id)
    }

    pub async fn download_from_browse_session(
        &self,
        peer: StoredPeer,
        host: String,
        port: u16,
        session_id: String,
        remote_paths: Vec<String>,
        local_dest_dir: PathBuf,
    ) -> Result<String> {
        if remote_paths.is_empty() {
            return Err(ArgoError::Protocol("no remote paths selected".into()));
        }

        let tls_cfg = build_pinned_client_config(&self.identity, peer.cert_der.clone())?;
        let client = build_reqwest_client(tls_cfg)?;
        let base_url = format!("https://{}:{}", format_host(&host), port);

        let manifest_resp = client
            .post(format!(
                "{base_url}/v1/browse/sessions/{session_id}/download/manifest"
            ))
            .json(&BrowseDownloadManifestRequest {
                paths: remote_paths,
            })
            .send()
            .await?;

        if !manifest_resp.status().is_success() {
            let txt = manifest_resp.text().await.unwrap_or_default();
            return Err(ArgoError::Protocol(format!(
                "download manifest request failed: {txt}"
            )));
        }

        let dl: BrowseDownloadManifestResponse = manifest_resp.json().await?;
        let download_id = dl.download_id;
        let manifest = dl.manifest;
        let transfer_id = manifest.transfer_id.clone();
        let total_bytes = manifest.total_bytes;
        let root_name = manifest.root.clone();

        let storage = LocalFsStorage::new();
        if let Ok(avail) = storage.available_space(&local_dest_dir) {
            if avail < total_bytes {
                let _ = client
                    .delete(format!(
                        "{base_url}/v1/browse/sessions/{session_id}/download/{download_id}"
                    ))
                    .send()
                    .await;
                return Err(ArgoError::InsufficientSpace {
                    needed: total_bytes,
                    available: avail,
                });
            }
        }

        storage.create_dir_all(&local_dest_dir).await?;
        let mut download_files = Vec::new();
        for entry in &manifest.entries {
            let rel = validate_and_sanitize_rel_path(&entry.path)?;
            match entry.entry_type {
                EntryType::Dir => {
                    storage.create_dir_all(&local_dest_dir.join(&rel)).await?;
                }
                EntryType::File => {
                    download_files.push((entry.clone(), rel));
                }
            }
        }

        let file_count = download_files.len() as u64;
        let now = chrono::Utc::now().timestamp();
        self.db.upsert_transfer(&TransferRecord {
            transfer_id: transfer_id.clone(),
            peer_id: peer.device_id.clone(),
            peer_name: peer.name.clone(),
            direction: TransferDirection::Receive,
            root_name: root_name.clone(),
            total_bytes,
            transferred_bytes: 0,
            file_count,
            status: TransferStatus::InProgress,
            destination_dir: Some(local_dest_dir.to_string_lossy().to_string()),
            error_message: None,
            created_at: now,
            finished_at: None,
        })?;

        let cancel = CancellationToken::new();
        self.active_cancels
            .lock()
            .unwrap()
            .insert(transfer_id.clone(), cancel.clone());

        let rx_bytes = Arc::new(AtomicU64::new(0));
        let completed_files = Arc::new(AtomicU64::new(0));
        let started_at = Instant::now();
        let last_emit = Arc::new(Mutex::new(Instant::now() - Duration::from_secs(1)));

        let results: Vec<Result<()>> = stream::iter(download_files.into_iter())
            .map(|(entry, rel_path)| {
                let client = client.clone();
                let base_url = base_url.clone();
                let session_id = session_id.clone();
                let download_id = download_id.clone();
                let storage = storage.clone();
                let local_dest_dir = local_dest_dir.clone();
                let cancel = cancel.clone();
                let rx_bytes = rx_bytes.clone();
                let completed_files = completed_files.clone();
                let last_emit = last_emit.clone();
                let events = self.events.clone();
                let tid = transfer_id.clone();
                let pid = peer.device_id.clone();
                let pname = peer.name.clone();
                let rname = root_name.clone();
                let conflict_policy = peer.conflict_policy;

                async move {
                    if cancel.is_cancelled() {
                        return Err(ArgoError::Cancelled);
                    }
                    let expected_size = entry.size.unwrap_or(0);
                    let part_path = LocalFsStorage::part_path(&local_dest_dir, &rel_path);
                    let existing_len = storage.get_part_len(&part_path).await.unwrap_or(0);
                    let offset = if existing_len <= expected_size {
                        existing_len
                    } else {
                        0
                    };
                    if offset > 0 {
                        rx_bytes.fetch_add(offset, Ordering::Relaxed);
                    }

                    let file = storage.open_part_for_write(&part_path, offset).await?;
                    let mut writer = BufWriter::with_capacity(256 * 1024, file);
                    let mut written = offset;

                    if offset < expected_size || expected_size == 0 {
                        let url = format!(
                            "{base_url}/v1/browse/sessions/{session_id}/download/{download_id}/files/{}?offset={offset}",
                            entry.id
                        );
                        let resp = tokio::select! {
                            _ = cancel.cancelled() => return Err(ArgoError::Cancelled),
                            r = client.get(&url).send() => r?,
                        };
                        if !resp.status().is_success() {
                            let txt = resp.text().await.unwrap_or_default();
                            return Err(ArgoError::Protocol(format!(
                                "download file {} failed: {txt}",
                                entry.path
                            )));
                        }

                        let mut byte_stream = resp.bytes_stream();
                        while let Some(chunk_res) = tokio::select! {
                            _ = cancel.cancelled() => {
                                let _ = writer.flush().await;
                                return Err(ArgoError::Cancelled);
                            }
                            item = byte_stream.next() => item,
                        } {
                            let chunk = chunk_res?;
                            writer.write_all(&chunk).await?;
                            let len = chunk.len() as u64;
                            written += len;
                            let cur = rx_bytes.fetch_add(len, Ordering::Relaxed) + len;
                            let mut guard = last_emit.lock().unwrap();
                            if guard.elapsed() >= Duration::from_millis(120) {
                                *guard = Instant::now();
                                let elapsed = started_at.elapsed().as_secs_f64().max(0.05);
                                let speed = (cur as f64 / elapsed) as u64;
                                let _ = events.send(ArgoEvent::TransferProgress {
                                    transfer_id: tid.clone(),
                                    peer_id: pid.clone(),
                                    peer_name: pname.clone(),
                                    direction: TransferDirection::Receive,
                                    root_name: rname.clone(),
                                    bytes_transferred: cur.min(total_bytes),
                                    total_bytes,
                                    files_completed: completed_files.load(Ordering::Relaxed),
                                    file_count,
                                    speed_bytes_per_sec: speed,
                                });
                            }
                        }
                    }

                    writer.flush().await?;
                    drop(writer);

                    if written != expected_size {
                        return Err(ArgoError::Protocol(format!(
                            "incomplete download for {}: got {written}, expected {expected_size}",
                            entry.path
                        )));
                    }

                    if let Some(ref exp_hash) = entry.blake3 {
                        let actual = storage.hash_file_blake3(&part_path).await?;
                        if &actual != exp_hash {
                            let _ = storage.remove_part(&part_path).await;
                            return Err(ArgoError::ChecksumMismatch(
                                rel_path.to_string_lossy().to_string(),
                            ));
                        }
                    }

                    let target_path = LocalFsStorage::final_target_path(&local_dest_dir, &rel_path);
                    storage
                        .finalize_part(&part_path, &target_path, conflict_policy, entry.mtime)
                        .await?;
                    completed_files.fetch_add(1, Ordering::Relaxed);
                    Ok(())
                }
            })
            .buffer_unordered(PARALLEL_UPLOADS)
            .collect()
            .await;

        self.active_cancels.lock().unwrap().remove(&transfer_id);
        let _ = client
            .delete(format!(
                "{base_url}/v1/browse/sessions/{session_id}/download/{download_id}"
            ))
            .send()
            .await;

        if cancel.is_cancelled() {
            let rx = rx_bytes.load(Ordering::Relaxed);
            let _ = self.db.finish_transfer(
                &transfer_id,
                TransferStatus::Cancelled,
                rx,
                Some("Cancelled"),
            );
            let _ = self.events.send(ArgoEvent::TransferCancelled {
                transfer_id,
                peer_id: peer.device_id,
                direction: TransferDirection::Receive,
                root_name,
            });
            return Err(ArgoError::Cancelled);
        }

        for r in results {
            if let Err(e) = r {
                let msg = e.to_string();
                let rx = rx_bytes.load(Ordering::Relaxed);
                let _ = self
                    .db
                    .finish_transfer(&transfer_id, TransferStatus::Failed, rx, Some(&msg));
                let _ = self.events.send(ArgoEvent::TransferFailed {
                    transfer_id,
                    peer_id: peer.device_id,
                    direction: TransferDirection::Receive,
                    root_name,
                    error: msg,
                });
                return Err(e);
            }
        }

        let _ = self.events.send(ArgoEvent::TransferProgress {
            transfer_id: transfer_id.clone(),
            peer_id: peer.device_id.clone(),
            peer_name: peer.name.clone(),
            direction: TransferDirection::Receive,
            root_name: root_name.clone(),
            bytes_transferred: total_bytes,
            total_bytes,
            files_completed: file_count,
            file_count,
            speed_bytes_per_sec: (total_bytes as f64 / started_at.elapsed().as_secs_f64().max(0.05))
                as u64,
        });

        self.db
            .finish_transfer(&transfer_id, TransferStatus::Completed, total_bytes, None)?;

        let _ = self.events.send(ArgoEvent::TransferCompleted {
            transfer_id: transfer_id.clone(),
            peer_id: peer.device_id,
            direction: TransferDirection::Receive,
            root_name,
            destination_dir: Some(local_dest_dir.to_string_lossy().to_string()),
        });

        Ok(transfer_id)
    }
}

pub(crate) async fn build_manifest_from_paths(
    paths: &[PathBuf],
) -> Result<(TransferManifest, Vec<LocalSourceFile>)> {
    let paths = paths.to_vec();
    tokio::task::spawn_blocking(move || -> Result<(TransferManifest, Vec<LocalSourceFile>)> {
        let mut entries = Vec::new();
        let mut files = Vec::new();
        let mut seen_dirs = HashSet::new();
        let mut next_id: u64 = 1;
        let mut total_bytes: u64 = 0;

        let root_name = if paths.len() == 1 {
            paths[0]
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Transfer")
                .to_string()
        } else {
            format!("{} items", paths.len())
        };

        for p in &paths {
            if !p.exists() {
                return Err(ArgoError::Protocol(format!(
                    "path does not exist: {}",
                    p.display()
                )));
            }
            let base_name = p
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| ArgoError::PathInvalid(format!("invalid path: {}", p.display())))?
                .to_string();

            if p.is_dir() {
                let root_dir_wire = format!("{base_name}/");
                if seen_dirs.insert(root_dir_wire.clone()) {
                    entries.push(ManifestEntry {
                        id: next_id,
                        path: root_dir_wire,
                        entry_type: EntryType::Dir,
                        size: None,
                        mtime: None,
                        blake3: None,
                    });
                    next_id += 1;
                }
                walk_dir_sync(
                    p,
                    &base_name,
                    &mut entries,
                    &mut files,
                    &mut seen_dirs,
                    &mut next_id,
                    &mut total_bytes,
                )?;
            } else {
                let (size, mtime, hash) = inspect_and_hash_file(p)?;
                total_bytes += size;
                let entry = ManifestEntry {
                    id: next_id,
                    path: base_name,
                    entry_type: EntryType::File,
                    size: Some(size),
                    mtime,
                    blake3: Some(hash),
                };
                next_id += 1;
                files.push(LocalSourceFile {
                    entry: entry.clone(),
                    abs_path: p.clone(),
                });
                entries.push(entry);
            }
        }

        let manifest = TransferManifest {
            transfer_id: Uuid::new_v4().to_string(),
            root: root_name,
            total_bytes,
            entries,
        };
        Ok((manifest, files))
    })
    .await
    .map_err(|e| ArgoError::Protocol(format!("manifest builder panicked: {e}")))?
}

fn walk_dir_sync(
    abs_dir: &Path,
    rel_prefix: &str,
    entries: &mut Vec<ManifestEntry>,
    files: &mut Vec<LocalSourceFile>,
    seen_dirs: &mut HashSet<String>,
    next_id: &mut u64,
    total_bytes: &mut u64,
) -> Result<()> {
    let mut children: Vec<_> = std::fs::read_dir(abs_dir)?.collect::<std::io::Result<Vec<_>>>()?;
    children.sort_by_key(|e| e.file_name());

    for child in children {
        let path = child.path();
        let name = child.file_name().to_string_lossy().to_string();
        let rel = format!("{rel_prefix}/{name}");
        let meta = std::fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            let dir_wire = format!("{rel}/");
            if seen_dirs.insert(dir_wire.clone()) {
                entries.push(ManifestEntry {
                    id: *next_id,
                    path: dir_wire,
                    entry_type: EntryType::Dir,
                    size: None,
                    mtime: None,
                    blake3: None,
                });
                *next_id += 1;
            }
            walk_dir_sync(
                &path,
                &rel,
                entries,
                files,
                seen_dirs,
                next_id,
                total_bytes,
            )?;
        } else if meta.is_file() {
            let (size, mtime, hash) = inspect_and_hash_file(&path)?;
            *total_bytes += size;
            let entry = ManifestEntry {
                id: *next_id,
                path: rel,
                entry_type: EntryType::File,
                size: Some(size),
                mtime,
                blake3: Some(hash),
            };
            *next_id += 1;
            files.push(LocalSourceFile {
                entry: entry.clone(),
                abs_path: path,
            });
            entries.push(entry);
        }
    }
    Ok(())
}

fn inspect_and_hash_file(path: &Path) -> Result<(u64, Option<i64>, String)> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let meta = file.metadata()?;
    let size = meta.len();
    let mtime = meta.modified().ok().and_then(|st| {
        st.duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs() as i64)
    });

    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok((size, mtime, hasher.finalize().to_hex().to_string()))
}

use crate::error::Result;
use crate::path_safety::resolve_conflict_path;
use crate::types::ConflictPolicy;
use filetime::FileTime;
use std::io::Read;
use std::path::{Path, PathBuf};
use tokio::fs::OpenOptions;
use tokio::io::{AsyncSeekExt, SeekFrom};

/// Platform storage abstraction for committing received files and directories.
/// Desktop uses `LocalFsStorageProvider`; Android implements a SAF `DocumentFile` provider via UniFFI.
pub trait StorageProvider: Send + Sync {
    fn create_dir_all(&self, dest_dir: &str, rel_dir: &str) -> Result<()>;
    fn commit_file(
        &self,
        dest_dir: &str,
        rel_path: &str,
        staged_part_path: &Path,
        conflict_policy: ConflictPolicy,
        mtime: Option<i64>,
    ) -> Result<bool>;
    fn available_space(&self, _dest_dir: &str) -> Option<u64> {
        None
    }
}

#[derive(Clone, Default)]
pub struct LocalFsStorageProvider;

impl StorageProvider for LocalFsStorageProvider {
    fn create_dir_all(&self, dest_dir: &str, rel_dir: &str) -> Result<()> {
        let mut target = PathBuf::from(dest_dir);
        for seg in rel_dir.trim_matches('/').split('/').filter(|s| !s.is_empty()) {
            target.push(seg);
        }
        std::fs::create_dir_all(target)?;
        Ok(())
    }

    fn commit_file(
        &self,
        dest_dir: &str,
        rel_path: &str,
        staged_part_path: &Path,
        conflict_policy: ConflictPolicy,
        mtime: Option<i64>,
    ) -> Result<bool> {
        let mut target = PathBuf::from(dest_dir);
        for seg in rel_path.trim_matches('/').split('/').filter(|s| !s.is_empty()) {
            target.push(seg);
        }
        let Some(final_path) = resolve_conflict_path(&target, conflict_policy)? else {
            let _ = std::fs::remove_file(staged_part_path);
            return Ok(false);
        };
        if let Some(parent) = final_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if conflict_policy == ConflictPolicy::Overwrite && final_path.exists() {
            let _ = std::fs::remove_file(&final_path);
        }
        std::fs::rename(staged_part_path, &final_path)?;
        if let Some(ts) = mtime {
            let ft = FileTime::from_unix_time(ts, 0);
            let _ = filetime::set_file_mtime(&final_path, ft);
        }
        Ok(true)
    }

    fn available_space(&self, dest_dir: &str) -> Option<u64> {
        LocalFsStorage::new().available_space(Path::new(dest_dir)).ok()
    }
}

/// Low-level local filesystem helper for staging/hashing `.argo-part` files.
#[derive(Clone, Default)]
pub struct LocalFsStorage;

impl LocalFsStorage {
    pub fn new() -> Self {
        Self
    }

    pub fn part_path(dest_root: &Path, rel_path: &Path) -> PathBuf {
        let target = dest_root.join(rel_path);
        let mut os = target.into_os_string();
        os.push(".argo-part");
        PathBuf::from(os)
    }

    pub fn final_target_path(dest_root: &Path, rel_path: &Path) -> PathBuf {
        dest_root.join(rel_path)
    }

    pub async fn create_dir_all(&self, path: &Path) -> Result<()> {
        tokio::fs::create_dir_all(path).await?;
        Ok(())
    }

    pub async fn get_part_len(&self, part_path: &Path) -> Result<u64> {
        match tokio::fs::metadata(part_path).await {
            Ok(meta) => Ok(meta.len()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(0),
            Err(e) => Err(e.into()),
        }
    }

    pub async fn open_part_for_write(
        &self,
        part_path: &Path,
        offset: u64,
    ) -> Result<tokio::fs::File> {
        if let Some(parent) = part_path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(part_path)
            .await?;

        let current_len = file.metadata().await?.len();
        if current_len > offset {
            file.set_len(offset).await?;
        }
        file.seek(SeekFrom::Start(offset)).await?;
        Ok(file)
    }

    pub async fn hash_file_blake3(&self, path: &Path) -> Result<String> {
        let path = path.to_path_buf();
        tokio::task::spawn_blocking(move || -> Result<String> {
            let mut file = std::fs::File::open(&path)?;
            let mut hasher = blake3::Hasher::new();
            let mut buf = vec![0u8; 256 * 1024];
            loop {
                let n = file.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
            }
            Ok(hasher.finalize().to_hex().to_string())
        })
        .await
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?
    }

    /// Renames `part_path` to the resolved conflict path for `target_path` and sets `mtime`.
    /// Returns `Ok(Some(final_path))` or `Ok(None)` if skipped due to `ConflictPolicy::Skip`.
    pub async fn finalize_part(
        &self,
        part_path: &Path,
        target_path: &Path,
        conflict_policy: ConflictPolicy,
        mtime: Option<i64>,
    ) -> Result<Option<PathBuf>> {
        let part_path = part_path.to_path_buf();
        let target_path = target_path.to_path_buf();

        tokio::task::spawn_blocking(move || -> Result<Option<PathBuf>> {
            let Some(final_path) = resolve_conflict_path(&target_path, conflict_policy)? else {
                let _ = std::fs::remove_file(&part_path);
                return Ok(None);
            };
            if let Some(parent) = final_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            if conflict_policy == ConflictPolicy::Overwrite && final_path.exists() {
                let _ = std::fs::remove_file(&final_path);
            }
            std::fs::rename(&part_path, &final_path)?;
            if let Some(ts) = mtime {
                let ft = FileTime::from_unix_time(ts, 0);
                let _ = filetime::set_file_mtime(&final_path, ft);
            }
            Ok(Some(final_path))
        })
        .await
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?
    }

    pub async fn remove_part(&self, part_path: &Path) -> Result<()> {
        match tokio::fs::remove_file(part_path).await {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn available_space(&self, dir: &Path) -> Result<u64> {
        let mut probe = dir.to_path_buf();
        while !probe.exists() {
            if let Some(parent) = probe.parent() {
                probe = parent.to_path_buf();
            } else {
                break;
            }
        }
        available_space_impl(&probe)
    }
}

#[cfg(windows)]
fn available_space_impl(path: &Path) -> Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    let mut free_bytes_available: u64 = 0;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free_bytes_available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(free_bytes_available)
}

#[cfg(not(windows))]
fn available_space_impl(_path: &Path) -> Result<u64> {
    Ok(u64::MAX)
}

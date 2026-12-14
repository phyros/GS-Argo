use crate::error::{ArgoError, Result};
use crate::types::ConflictPolicy;
use std::path::{Path, PathBuf};

const RESERVED_WINDOWS_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Validates a relative wire path from a manifest and sanitizes each segment
/// for safe local filesystem storage (rejecting traversal, drive letters,
/// backslashes, and escaping Windows-illegal/reserved names).
pub fn validate_and_sanitize_rel_path(raw: &str) -> Result<PathBuf> {
    if raw.is_empty() {
        return Err(ArgoError::PathInvalid("empty path".into()));
    }
    if raw.starts_with('/') || raw.starts_with('\\') {
        return Err(ArgoError::PathInvalid(format!(
            "absolute path not allowed: {raw}"
        )));
    }
    if raw.contains('\\') {
        return Err(ArgoError::PathInvalid(format!(
            "backslash not allowed in wire path: {raw}"
        )));
    }
    if raw.chars().any(|c| (c as u32) < 0x20) {
        return Err(ArgoError::PathInvalid(format!(
            "control characters not allowed: {raw}"
        )));
    }

    // Reject Windows drive letter prefix like "C:" or "c:foo"
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(ArgoError::PathInvalid(format!(
            "drive letter prefix not allowed: {raw}"
        )));
    }

    let trimmed = raw.trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(ArgoError::PathInvalid("path resolves to root".into()));
    }

    let mut out = PathBuf::new();
    for seg in trimmed.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(ArgoError::PathInvalid(format!(
                "invalid path segment '{seg}' in '{raw}'"
            )));
        }
        out.push(sanitize_segment(seg));
    }
    Ok(out)
}

fn sanitize_segment(seg: &str) -> String {
    let mut s: String = seg
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
            _ => c,
        })
        .collect();

    // Windows filenames cannot end with a space or a dot
    let mut chars: Vec<char> = s.chars().collect();
    for c in chars.iter_mut().rev() {
        if *c == '.' || *c == ' ' {
            *c = '_';
        } else {
            break;
        }
    }
    s = chars.into_iter().collect();
    if s.is_empty() {
        s = "_".to_string();
    }

    let stem = s.split('.').next().unwrap_or(&s);
    if RESERVED_WINDOWS_NAMES
        .iter()
        .any(|r| r.eq_ignore_ascii_case(stem))
    {
        format!("_{s}")
    } else {
        s
    }
}

/// Resolves the final file path given an existing file and a conflict policy.
/// Returns `Ok(None)` when `ConflictPolicy::Skip` and the target already exists.
pub fn resolve_conflict_path(target: &Path, policy: ConflictPolicy) -> Result<Option<PathBuf>> {
    if !target.exists() {
        return Ok(Some(target.to_path_buf()));
    }

    match policy {
        ConflictPolicy::Overwrite => Ok(Some(target.to_path_buf())),
        ConflictPolicy::Skip => Ok(None),
        ConflictPolicy::AutoRename => {
            let parent = target.parent().unwrap_or_else(|| Path::new("."));
            let stem = target
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("file");
            let ext = target.extension().and_then(|e| e.to_str());

            for idx in 1..100_000u32 {
                let candidate_name = match ext {
                    Some(e) if !e.is_empty() => format!("{stem} ({idx}).{e}"),
                    _ => format!("{stem} ({idx})"),
                };
                let candidate = parent.join(candidate_name);
                if !candidate.exists() {
                    return Ok(Some(candidate));
                }
            }
            Err(ArgoError::Protocol(format!(
                "too many filename conflicts for {}",
                target.display()
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn rejects_traversal_and_invalid_paths() {
        assert!(validate_and_sanitize_rel_path("").is_err());
        assert!(validate_and_sanitize_rel_path("/etc/passwd").is_err());
        assert!(validate_and_sanitize_rel_path("\\Windows\\System32").is_err());
        assert!(validate_and_sanitize_rel_path("../secret").is_err());
        assert!(validate_and_sanitize_rel_path("a/../../b").is_err());
        assert!(validate_and_sanitize_rel_path("./file").is_err());
        assert!(validate_and_sanitize_rel_path("C:foo.txt").is_err());
        assert!(validate_and_sanitize_rel_path("C:/foo.txt").is_err());
        assert!(validate_and_sanitize_rel_path("a\\b.txt").is_err());
        assert!(validate_and_sanitize_rel_path("bad\0name").is_err());
        assert!(validate_and_sanitize_rel_path("a//b").is_err());
    }

    #[test]
    fn sanitizes_windows_illegal_and_reserved_names() {
        let p = validate_and_sanitize_rel_path("Photos/CON/aux.txt").unwrap();
        assert_eq!(p, PathBuf::from("Photos").join("_CON").join("_aux.txt"));

        let p2 = validate_and_sanitize_rel_path("Notes/12:00*?.txt.").unwrap();
        assert_eq!(p2, PathBuf::from("Notes").join("12_00__.txt_"));
    }

    #[test]
    fn resolves_conflicts_correctly() {
        let dir = tempdir().unwrap();
        let target = dir.path().join("photo.jpg");
        std::fs::write(&target, b"existing").unwrap();

        assert_eq!(
            resolve_conflict_path(&target, ConflictPolicy::Overwrite).unwrap(),
            Some(target.clone())
        );
        assert_eq!(
            resolve_conflict_path(&target, ConflictPolicy::Skip).unwrap(),
            None
        );
        assert_eq!(
            resolve_conflict_path(&target, ConflictPolicy::AutoRename).unwrap(),
            Some(dir.path().join("photo (1).jpg"))
        );

        std::fs::write(dir.path().join("photo (1).jpg"), b"1").unwrap();
        assert_eq!(
            resolve_conflict_path(&target, ConflictPolicy::AutoRename).unwrap(),
            Some(dir.path().join("photo (2).jpg"))
        );
    }
}

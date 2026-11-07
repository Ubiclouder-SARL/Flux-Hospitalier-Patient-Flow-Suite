//! Offline, staged updates.
//!
//! The ward server is air-gapped: it will not phone home for a new build. So an
//! update arrives the way everything else here does — someone drops a file in a
//! folder. The operator copies a fresh `patient-management.exe` into
//! `<data_dir>/update/`, the running server notices and says so, and the swap
//! happens on the operator's terms, not mid-shift.
//!
//! We never overwrite the running binary in place. On Windows you cannot
//! overwrite a running exe, but you *can* rename it, so `apply` renames the
//! live binary to `*.old` and copies the staged one into its place. The next
//! start runs the new code; the `.old` file is the rollback.

use std::path::{Path, PathBuf};

/// Errors from the update helpers.
#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("no update is staged in {0}")]
    NothingStaged(PathBuf),
    #[error("could not determine the running executable path")]
    NoCurrentExe,
}

/// What we found in the update folder.
#[derive(Debug, Clone)]
pub struct UpdateStatus {
    /// The folder we look in.
    pub dir: PathBuf,
    /// The staged binary, if present.
    pub staged_path: PathBuf,
    /// Whether a staged binary exists.
    pub staged: bool,
    /// Whether the staged binary differs from the one currently running.
    pub differs: bool,
}

/// The staged binary's path for this platform.
pub fn staged_path(data_dir: &Path) -> PathBuf {
    data_dir
        .join("update")
        .join(format!("patient-management{}", std::env::consts::EXE_SUFFIX))
}

/// Inspect the update folder without changing anything.
pub fn check(data_dir: &Path) -> UpdateStatus {
    let dir = data_dir.join("update");
    let staged_path = staged_path(data_dir);
    let staged = staged_path.exists();

    let differs = if staged {
        match std::env::current_exe() {
            Ok(current) => match (hash_file(&staged_path), hash_file(&current)) {
                (Ok(a), Ok(b)) => a != b,
                // If we cannot hash one of them, treat it as "different" so the
                // operator is told there is something to apply rather than
                // silently ignoring a staged file.
                _ => true,
            },
            Err(_) => true,
        }
    } else {
        false
    };

    UpdateStatus {
        dir,
        staged_path,
        staged,
        differs,
    }
}

/// Swap the staged binary into place. The new code runs on the next start.
///
/// Returns the path the previous binary was moved to (the rollback copy).
pub fn apply(data_dir: &Path) -> Result<PathBuf, UpdateError> {
    let status = check(data_dir);
    if !status.staged {
        return Err(UpdateError::NothingStaged(status.dir));
    }
    let current = std::env::current_exe().map_err(|_| UpdateError::NoCurrentExe)?;

    // Rename the live binary out of the way. Windows forbids overwriting a
    // running exe but permits renaming it, so this is the safe dance.
    let backup = backup_path(&current);
    if backup.exists() {
        std::fs::remove_file(&backup).ok();
    }
    std::fs::rename(&current, &backup)?;

    // Copy the staged binary into the vacated slot.
    if let Err(e) = std::fs::copy(&status.staged_path, &current) {
        // Try to put the old one back so we never leave the exe missing.
        let _ = std::fs::rename(&backup, &current);
        return Err(UpdateError::Io(e));
    }

    Ok(backup)
}

fn backup_path(exe: &Path) -> PathBuf {
    let mut p = exe.as_os_str().to_os_string();
    p.push(".old");
    PathBuf::from(p)
}

/// A short content hash used only to tell two files apart, not for security.
fn hash_file(path: &Path) -> std::io::Result<u64> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut buf = Vec::with_capacity(1 << 16);
    f.read_to_end(&mut buf)?;
    // FNV-1a, 64-bit.
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in &buf {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    Ok(h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_update_when_folder_absent() {
        let dir = std::env::temp_dir().join(format!("pm-upd-none-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = check(&dir);
        assert!(!s.staged);
        assert!(!s.differs);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn staged_file_is_detected_as_differing() {
        let dir = std::env::temp_dir().join(format!("pm-upd-some-{}", std::process::id()));
        let upd = dir.join("update");
        std::fs::create_dir_all(&upd).unwrap();
        std::fs::write(staged_path(&dir), b"not the real binary").unwrap();
        let s = check(&dir);
        assert!(s.staged);
        // Differs from the running test binary (which is not these bytes).
        assert!(s.differs);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_without_staged_errors() {
        let dir = std::env::temp_dir().join(format!("pm-upd-empty-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(matches!(
            apply(&dir),
            Err(UpdateError::NothingStaged(_))
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

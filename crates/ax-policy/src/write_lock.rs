//! One policy writer at a time per project.
//!
//! An index pass reads the policy files and then writes (and prunes) the
//! rows; a save writes a file and then its row. Run side by side (the
//! Command Center's background watcher indexes while a user saves), the pass
//! can prune the new rule or put an older body back. Every policy row writer
//! takes this lock: the index pass, the database-mode refresh in
//! `ensure_policy_ready`, saves, deletes, renames, storage changes and
//! enable/disable. A writer that reads an item and writes it back (rename,
//! storage change, clearing a storage override, enable/disable) does the
//! read, the write and any follow-up cleanup under one hold. The lock is not
//! reentrant, so a holder calls the `*_locked` helpers. It covers writers in
//! this process only.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tokio::sync::OwnedMutexGuard;

fn locks() -> &'static Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>> {
    static LOCKS: std::sync::OnceLock<Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>> =
        std::sync::OnceLock::new();
    LOCKS.get_or_init(Default::default)
}

/// Waits for, then holds, the policy write lock of `project_root`.
pub(crate) async fn policy_write_lock(project_root: &Path) -> OwnedMutexGuard<()> {
    let key = std::fs::canonicalize(project_root).unwrap_or_else(|_| project_root.to_path_buf());
    let lock = locks()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(key)
        .or_default()
        .clone();
    lock.lock_owned().await
}

/// An exclusive lock on `.ax/agents.lock`, held while an agent is written.
/// The lock above covers this process; this one covers the CLI and a server
/// writing the same project at once, so a save that names the version it was
/// based on cannot pass its check in two processes (SPEC-04 R6).
pub(crate) struct AgentFileLock(std::fs::File);

impl Drop for AgentFileLock {
    fn drop(&mut self) {
        let _ = fs2::FileExt::unlock(&self.0);
    }
}

/// Waits for, then holds, the agent file lock of `project_root`.
pub(crate) async fn agent_file_lock(project_root: &Path) -> Result<AgentFileLock, String> {
    let dir = project_root.join(".ax");
    let path = dir.join("agents.lock");
    tokio::task::spawn_blocking(move || {
        use fs2::FileExt;
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        file.lock_exclusive()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(AgentFileLock(file))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The agent file lock for a read that indexes. A read goes on without it
/// only where the lock cannot exist: no `.ax` folder, or a lock file the
/// process may not open (a read-only checkout, or one owned by another
/// user). Any other error is returned.
pub(crate) async fn agent_file_lock_for_read(
    project_root: &Path,
) -> Result<Option<AgentFileLock>, String> {
    if !project_root.join(".ax").is_dir() {
        return Ok(None);
    }
    let path = project_root.join(".ax").join("agents.lock");
    let opened = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path);
    match opened {
        Err(e)
            if e.kind() == std::io::ErrorKind::PermissionDenied
                || e.kind() == std::io::ErrorKind::ReadOnlyFilesystem =>
        {
            Ok(None)
        }
        Err(e) => Err(format!("{}: {e}", path.display())),
        Ok(file) => {
            // A file system without advisory locks (some network shares)
            // reads on under the in-process lock, as before this lock existed.
            tokio::task::spawn_blocking(move || match fs2::FileExt::lock_exclusive(&file) {
                Ok(()) => Ok(Some(AgentFileLock(file))),
                Err(e)
                    if e.kind() == std::io::ErrorKind::Unsupported
                        || e.raw_os_error() == Some(37) /* ENOLCK */ =>
                {
                    Ok(None)
                }
                Err(e) => Err(format!("{}: {e}", path.display())),
            })
            .await
            .map_err(|e| e.to_string())?
        }
    }
}

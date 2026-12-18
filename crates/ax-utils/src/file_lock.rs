//! Cross-process file lock using ax.lock (PID stamped).
//!
//! Index/sync writers wait for the lock instead of failing immediately, so a
//! concurrent `ax sync`, MCP catch-up, or sync --watch does not surface as
//! `database is locked` / LockUnavailable under normal contention.
//!
//! The lock is an advisory `flock` on one stable file. The file is never
//! deleted: unlinking it while another process holds the lock lets a third
//! process create a new inode and lock that one, so two writers would run at
//! once. The kernel drops the lock when its holder exits (also after
//! `kill -9`), so a leftover file never blocks anyone. The PID inside is only
//! for messages and `ax unlock`.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use fs2::FileExt;

use crate::errors::AxError;
use crate::process::is_pid_alive;

/// How long writers wait for `.ax/ax.lock` before giving up.
pub const DEFAULT_LOCK_WAIT: Duration = Duration::from_secs(180);

pub struct FileLock {
    path: PathBuf,
    file: Option<File>,
}

impl FileLock {
    pub fn new(ax_dir: &Path) -> Self {
        Self {
            path: ax_dir.join("ax.lock"),
            file: None,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Kept for API compatibility; a leftover lock file needs no cleanup.
    pub fn prepare(&self) {}

    /// Wait up to [`DEFAULT_LOCK_WAIT`] for an exclusive lock.
    pub fn acquire(&mut self) -> Result<(), AxError> {
        self.acquire_wait(DEFAULT_LOCK_WAIT)
    }

    /// Wait up to `timeout` for an exclusive lock, sleeping the thread
    /// between attempts. Async code must use [`Self::acquire_wait_async`].
    pub fn acquire_wait(&mut self, timeout: Duration) -> Result<(), AxError> {
        let deadline = Instant::now() + timeout;
        let mut attempt = 0u32;
        loop {
            match self.try_acquire_once() {
                Ok(()) => return Ok(()),
                Err(AxError::LockUnavailable(_)) if Instant::now() < deadline => {
                    std::thread::sleep(retry_delay(attempt));
                    attempt = attempt.saturating_add(1);
                }
                Err(AxError::LockUnavailable(_)) => return Err(self.lock_unavailable_error()),
                Err(e) => return Err(e),
            }
        }
    }

    /// [`Self::acquire`] for async code.
    pub async fn acquire_async(&mut self) -> Result<(), AxError> {
        self.acquire_wait_async(DEFAULT_LOCK_WAIT).await
    }

    /// [`Self::acquire_wait`] that yields to the runtime between attempts
    /// instead of blocking a worker thread for up to `timeout`.
    pub async fn acquire_wait_async(&mut self, timeout: Duration) -> Result<(), AxError> {
        let started = Instant::now();
        let deadline = started + timeout;
        let mut attempt = 0u32;
        let mut next_notice = started + LOCK_WAIT_NOTICE;
        loop {
            match self.try_acquire_once() {
                Ok(()) => {
                    if attempt > 0 {
                        tracing::info!(
                            "got {} after waiting {}ms",
                            self.path.display(),
                            started.elapsed().as_millis()
                        );
                    }
                    return Ok(());
                }
                Err(AxError::LockUnavailable(_)) if Instant::now() < deadline => {
                    if attempt == 0 {
                        tracing::info!("{}", self.wait_notice(started));
                    } else if Instant::now() >= next_notice {
                        // A long wait is what a run with no output is doing: say so.
                        tracing::warn!("{}", self.wait_notice(started));
                        next_notice = Instant::now() + LOCK_WAIT_NOTICE;
                    }
                    tokio::time::sleep(retry_delay(attempt)).await;
                    attempt = attempt.saturating_add(1);
                }
                Err(AxError::LockUnavailable(_)) => return Err(self.lock_unavailable_error()),
                Err(e) => return Err(e),
            }
        }
    }

    fn try_acquire_once(&mut self) -> Result<(), AxError> {
        if self.file.is_some() {
            return Ok(());
        }

        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                AxError::File(crate::errors::FileError::with_path(
                    e.to_string(),
                    parent.display().to_string(),
                ))
            })?;
        }

        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&self.path)
            .map_err(|e| {
                AxError::File(crate::errors::FileError::with_path(
                    e.to_string(),
                    self.path.display().to_string(),
                ))
            })?;

        match file.try_lock_exclusive() {
            Ok(()) => {
                // An older ax may have unlinked the path after we opened it. A
                // lock on an unlinked inode excludes nobody, so try again.
                if !same_file(&file, &self.path) {
                    let _ = file.unlock();
                    return Err(self.lock_unavailable_error());
                }
                stamp_pid(&file)?;
                self.file = Some(file);
                Ok(())
            }
            Err(e) if is_contention(&e) => Err(self.lock_unavailable_error()),
            // ENOLCK on NFS, EBADF, ...: waiting will not help.
            Err(e) => Err(AxError::File(crate::errors::FileError::with_path(
                format!("cannot lock: {e}"),
                self.path.display().to_string(),
            ))),
        }
    }

    fn lock_unavailable_error(&self) -> AxError {
        let holder = read_lock_pid(&self.path);
        let hint = match holder {
            Some(pid) if is_pid_alive(pid) => {
                format!(
                    "lock unavailable: {} (held by PID {pid} — wait for that sync to finish, or run `ax unlock` / `ax daemon restart`)",
                    self.path.display()
                )
            }
            Some(pid) => {
                format!(
                    "lock unavailable: {} (stale PID {pid} — run `ax unlock`)",
                    self.path.display()
                )
            }
            None => format!(
                "lock unavailable: {} (run `ax unlock` or `ax daemon restart`)",
                self.path.display()
            ),
        };
        AxError::LockUnavailable(hint)
    }

    /// Unlock if this instance holds the lock. Never touches a lock it does
    /// not hold, and never deletes the file.
    pub fn release(&mut self) -> Result<(), AxError> {
        if let Some(file) = self.file.take() {
            // Clear the PID first so `ax unlock` and messages do not name us.
            let _ = file.set_len(0);
            file.unlock().map_err(|e| {
                AxError::File(crate::errors::FileError::with_path(
                    e.to_string(),
                    self.path.display().to_string(),
                ))
            })?;
        }
        Ok(())
    }

    pub fn is_held(&self) -> bool {
        self.file.is_some()
    }
}

/// Whether another process holds the index lock of `ax_dir` right now,
/// checked without waiting. `Some(Some(pid))` names it; `Some(None)` when its
/// pid cannot be read (Windows keeps a locked file unreadable). A lock ends
/// with its process, so a held lock means a live holder. `None` when free.
pub fn live_holder(ax_dir: &Path) -> Option<Option<u32>> {
    let mut probe = FileLock::new(ax_dir);
    if !probe.path.exists() {
        return None;
    }
    match probe.try_acquire_once() {
        Ok(()) => {
            let _ = probe.release();
            None
        }
        Err(AxError::LockUnavailable(_)) => Some(read_lock_pid(&probe.path)),
        Err(_) => None,
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = self.release();
    }
}

/// 50 ms, 100 ms, ... up to 1 s between attempts.
/// How often a long lock wait is reported.
const LOCK_WAIT_NOTICE: Duration = Duration::from_secs(10);

impl FileLock {
    /// "waiting for <lock> (held by pid N) for Xs, giving up after …".
    fn wait_notice(&self, started: Instant) -> String {
        let holder = read_lock_pid(&self.path)
            .map(|pid| format!(" (held by pid {pid})"))
            .unwrap_or_default();
        format!(
            "waiting for {}{holder} for {}s; another ax is indexing this project",
            self.path.display(),
            started.elapsed().as_secs()
        )
    }
}

fn retry_delay(attempt: u32) -> Duration {
    Duration::from_millis(50u64.saturating_mul((attempt + 1).min(20) as u64))
}

/// Whether a failed `try_lock_exclusive` means another holder (retry) rather
/// than a lock the filesystem cannot give (fail now).
fn is_contention(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::WouldBlock
        || e.raw_os_error() == fs2::lock_contended_error().raw_os_error()
}

/// Clear a leftover PID from a lock file nobody holds. Returns true when the
/// file existed and was free.
///
/// Whether the lock is held is decided by `flock` itself, not by the PID: a
/// PID from another container's PID namespace, or a missing `kill` binary,
/// must never make a live lock look stale. The file is never deleted.
pub fn clear_stale_lock(lock_path: &Path) -> bool {
    let Ok(file) = OpenOptions::new().read(true).write(true).open(lock_path) else {
        return false;
    };
    if file.try_lock_exclusive().is_err() {
        return false;
    }
    let _ = file.set_len(0);
    let _ = file.unlock();
    true
}

#[cfg(unix)]
fn same_file(file: &File, path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (file.metadata(), std::fs::metadata(path)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

#[cfg(not(unix))]
fn same_file(_file: &File, path: &Path) -> bool {
    path.exists()
}

/// PID of the live process that stamped `.ax/ax.lock`, if any. The stamp is
/// cleared on release, so `Some` means an index or sync is running right now.
pub fn live_lock_holder(ax_dir: &Path) -> Option<u32> {
    read_lock_pid(&ax_dir.join("ax.lock")).filter(|pid| is_pid_alive(*pid))
}

fn read_lock_pid(path: &Path) -> Option<u32> {
    let raw = std::fs::read_to_string(path).ok()?;
    raw.trim().parse().ok()
}

fn stamp_pid(file: &File) -> Result<(), AxError> {
    let pid = std::process::id();
    file.set_len(0).map_err(|e| AxError::Other(e.to_string()))?;
    let mut f = file;
    write!(f, "{pid}").map_err(|e| AxError::Other(e.to_string()))?;
    f.sync_all().map_err(|e| AxError::Other(e.to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn clear_stale_lock_clears_unheld_file_without_deleting_it() {
        let dir = std::env::temp_dir().join(format!("ax-file-lock-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let lock = dir.join("ax.lock");
        fs::write(&lock, "999999999\n").unwrap();
        assert!(clear_stale_lock(&lock));
        assert!(lock.exists());
        assert_eq!(fs::read_to_string(&lock).unwrap(), "");
        let _ = fs::remove_dir_all(&dir);
    }

    /// A held lock is never cleared, whatever PID the file names (another
    /// container's PID namespace, or no `kill` binary in a distroless image).
    #[cfg(unix)]
    #[test]
    fn clear_stale_lock_keeps_held_lock_with_foreign_pid() {
        let dir = std::env::temp_dir().join(format!("ax-file-lock-held-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut holder = FileLock::new(&dir);
        holder.acquire().unwrap();
        let lock = dir.join("ax.lock");
        fs::write(&lock, "999999999").unwrap();
        assert!(!clear_stale_lock(&lock));
        assert!(lock.exists());
        drop(holder);
        let _ = fs::remove_dir_all(&dir);
    }

    /// Dropping a `FileLock` that never acquired must not delete the holder's
    /// file; before the fix the next writer then locked a fresh inode.
    #[cfg(unix)]
    #[test]
    fn dropping_unheld_lock_keeps_the_holders_lock() {
        let dir = std::env::temp_dir().join(format!("ax-file-lock-drop-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut holder = FileLock::new(&dir);
        holder.acquire().unwrap();
        drop(FileLock::new(&dir));
        let mut bystander = FileLock::new(&dir);
        let _ = bystander.release();
        drop(bystander);
        assert!(dir.join("ax.lock").exists());
        let mut writer = FileLock::new(&dir);
        let err = writer.acquire_wait(Duration::from_millis(200)).unwrap_err();
        assert!(matches!(err, AxError::LockUnavailable(_)), "{err:?}");
        drop(holder);
        writer.acquire_wait(Duration::from_secs(2)).unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    /// Windows `LockFileEx` does not conflict across handles in the same process;
    /// this test only verifies cross-handle wait semantics on Unix.
    #[cfg(unix)]
    #[test]
    fn acquire_wait_times_out_while_held() {
        let dir = std::env::temp_dir().join(format!("ax-file-lock-wait-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut holder = FileLock::new(&dir);
        holder.acquire().unwrap();
        let mut waiter = FileLock::new(&dir);
        let err = waiter.acquire_wait(Duration::from_millis(200)).unwrap_err();
        assert!(matches!(err, AxError::LockUnavailable(_)), "{err:?}");
        drop(holder);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_contention_is_retried() {
        assert!(is_contention(&fs2::lock_contended_error()));
        assert!(is_contention(&std::io::Error::from(
            std::io::ErrorKind::WouldBlock
        )));
        #[cfg(unix)]
        assert!(!is_contention(&std::io::Error::from_raw_os_error(
            libc::ENOLCK
        )));
        assert!(!is_contention(&std::io::Error::from(
            std::io::ErrorKind::PermissionDenied
        )));
    }

    /// The async wait yields, so other tasks on a single-threaded runtime
    /// keep running while the lock is held elsewhere.
    #[cfg(unix)]
    #[tokio::test(flavor = "current_thread")]
    async fn async_wait_lets_other_tasks_run() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        let dir = std::env::temp_dir().join(format!("ax-file-lock-async-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut holder = FileLock::new(&dir);
        holder.acquire().unwrap();
        let releaser = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            drop(holder);
        });
        let ticks = Arc::new(AtomicUsize::new(0));
        let t = ticks.clone();
        let ticker = tokio::spawn(async move {
            loop {
                t.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
        let mut waiter = FileLock::new(&dir);
        waiter
            .acquire_wait_async(Duration::from_secs(5))
            .await
            .unwrap();
        ticker.abort();
        releaser.join().unwrap();
        assert!(ticks.load(Ordering::SeqCst) >= 5, "the runtime was blocked");
        drop(waiter);
        let _ = fs::remove_dir_all(&dir);
    }

    /// Waiting for the lock inside async code must not block the runtime
    /// thread: on a current-thread runtime the holder's task (which releases
    /// the lock) could otherwise never run, and the wait always timed out.
    #[cfg(unix)]
    #[tokio::test(flavor = "current_thread")]
    async fn acquire_wait_async_lets_other_tasks_release_the_lock() {
        let dir = tempfile::tempdir().unwrap();
        let mut holder = FileLock::new(dir.path());
        holder.acquire().unwrap();
        let releaser = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            drop(holder);
        });
        let mut waiter = FileLock::new(dir.path());
        waiter
            .acquire_wait_async(Duration::from_secs(3))
            .await
            .expect("the lock is released by the other task while we wait");
        assert!(waiter.is_held());
        releaser.await.unwrap();
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "current_thread")]
    async fn acquire_wait_async_times_out_while_held() {
        let dir = tempfile::tempdir().unwrap();
        let mut holder = FileLock::new(dir.path());
        holder.acquire().unwrap();
        let mut waiter = FileLock::new(dir.path());
        let err = waiter
            .acquire_wait_async(Duration::from_millis(200))
            .await
            .unwrap_err();
        assert!(matches!(err, AxError::LockUnavailable(_)), "{err:?}");
        drop(holder);
    }
}

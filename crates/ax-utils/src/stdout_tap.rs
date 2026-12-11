//! Keeps a copy of what this process writes to standard output while it still
//! goes out as usual, so a CLI command can log its reply the way an MCP call
//! does. Only when standard output is not a terminal (an agent reads it through
//! a pipe): a terminal keeps its colours and pager. Unix only; elsewhere
//! [`StdoutTap::start`] gives `None`.

/// The copy is cut at this many bytes; the output itself never is.
const KEEP_BYTES: usize = 1 << 20;

/// How long [`StdoutTap::finish`] waits for the last bytes.
const DRAIN_WAIT: std::time::Duration = std::time::Duration::from_millis(300);

#[cfg(unix)]
pub struct StdoutTap {
    saved: libc::c_int,
    kept: std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    done: std::sync::mpsc::Receiver<()>,
}

#[cfg(unix)]
impl StdoutTap {
    /// Starts copying standard output. `None` when it is a terminal or the
    /// pipe cannot be made; output is then left alone.
    pub fn start() -> Option<Self> {
        use std::io::{IsTerminal, Write};
        if std::io::stdout().is_terminal() {
            return None;
        }
        let _ = std::io::stdout().flush();
        let mut ends = [0 as libc::c_int; 2];
        // SAFETY: plain fd calls on descriptors this function owns.
        unsafe {
            if libc::pipe(ends.as_mut_ptr()) != 0 {
                return None;
            }
            let saved = libc::dup(1);
            if saved < 0 {
                libc::close(ends[0]);
                libc::close(ends[1]);
                return None;
            }
            // Children spawned from here on do not keep the pipe open.
            libc::fcntl(ends[0], libc::F_SETFD, libc::FD_CLOEXEC);
            libc::fcntl(saved, libc::F_SETFD, libc::FD_CLOEXEC);
            if libc::dup2(ends[1], 1) < 0 {
                libc::close(ends[0]);
                libc::close(ends[1]);
                libc::close(saved);
                return None;
            }
            libc::close(ends[1]);
            let out = libc::dup(saved);
            let read_end = ends[0];
            let kept = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let sink = kept.clone();
            let (tx, done) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                use std::io::Read;
                use std::os::fd::FromRawFd;
                let mut from = std::fs::File::from_raw_fd(read_end);
                let mut to = std::fs::File::from_raw_fd(out);
                let mut buf = [0u8; 16 * 1024];
                loop {
                    match from.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let _ = to.write_all(&buf[..n]);
                            if let Ok(mut kept) = sink.lock() {
                                let room = KEEP_BYTES.saturating_sub(kept.len());
                                kept.extend_from_slice(&buf[..n.min(room)]);
                            }
                        }
                    }
                }
                let _ = to.flush();
                let _ = tx.send(());
            });
            Some(Self { saved, kept, done })
        }
    }

    /// Puts standard output back and returns what was written (lossy UTF-8).
    pub fn finish(self) -> String {
        use std::io::Write;
        let _ = std::io::stdout().flush();
        // SAFETY: restores fd 1 from the copy made in `start`.
        unsafe {
            libc::dup2(self.saved, 1);
            libc::close(self.saved);
        }
        // A child that still holds the pipe keeps it open: do not wait for it.
        let _ = self.done.recv_timeout(DRAIN_WAIT);
        let kept = self.kept.lock().map(|k| k.clone()).unwrap_or_default();
        String::from_utf8_lossy(&kept).into_owned()
    }
}

#[cfg(not(unix))]
pub struct StdoutTap;

#[cfg(not(unix))]
impl StdoutTap {
    pub fn start() -> Option<Self> {
        None
    }

    pub fn finish(self) -> String {
        String::new()
    }
}

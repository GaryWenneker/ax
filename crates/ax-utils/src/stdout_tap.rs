//! Keeps a copy of what this process writes to standard output while it still
//! goes out as usual, so a CLI command can log its reply the way an MCP call
//! does. Only when standard output is not a terminal (an agent reads it through
//! a pipe): a terminal keeps its colours and pager. Unix swaps file
//! descriptor 1; Windows swaps the process's standard output handle, which
//! Rust's `stdout()` reads on every write.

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

/// Copies `from` to `to` and keeps the first [`KEEP_BYTES`] in `sink`.
#[cfg(windows)]
fn pump(mut from: std::fs::File, to: &mut std::fs::File, sink: &std::sync::Mutex<Vec<u8>>) {
    use std::io::{Read, Write};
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
}

#[cfg(windows)]
pub struct StdoutTap {
    /// The standard output handle before the tap, as an address.
    original: usize,
    write_end: Option<std::fs::File>,
    kept: std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    done: std::sync::mpsc::Receiver<()>,
}

#[cfg(windows)]
impl StdoutTap {
    /// Starts copying standard output. `None` when it is a console or the
    /// pipe cannot be made; output is then left alone.
    pub fn start() -> Option<Self> {
        use std::io::{IsTerminal, Write};
        use std::os::windows::io::{FromRawHandle, RawHandle};
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Console::{GetStdHandle, SetStdHandle, STD_OUTPUT_HANDLE};
        use windows_sys::Win32::System::Pipes::CreatePipe;
        if std::io::stdout().is_terminal() {
            return None;
        }
        let _ = std::io::stdout().flush();
        // SAFETY: handle calls on handles this function owns or reads.
        unsafe {
            let original = GetStdHandle(STD_OUTPUT_HANDLE);
            if original.is_null() || original == INVALID_HANDLE_VALUE {
                return None;
            }
            let mut read = std::ptr::null_mut();
            let mut write = std::ptr::null_mut();
            if CreatePipe(&mut read, &mut write, std::ptr::null(), 0) == 0 {
                return None;
            }
            if SetStdHandle(STD_OUTPUT_HANDLE, write) == 0 {
                CloseHandle(read);
                CloseHandle(write);
                return None;
            }
            let from = std::fs::File::from_raw_handle(read as RawHandle);
            let write_end = std::fs::File::from_raw_handle(write as RawHandle);
            let address = original as usize;
            let kept = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let sink = kept.clone();
            let (tx, done) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                // The original handle stays the process's; it is not closed here.
                let mut to = std::mem::ManuallyDrop::new(std::fs::File::from_raw_handle(
                    address as RawHandle,
                ));
                pump(from, &mut to, &sink);
                let _ = tx.send(());
            });
            Some(Self {
                original: address,
                write_end: Some(write_end),
                kept,
                done,
            })
        }
    }

    /// Puts standard output back and returns what was written (lossy UTF-8).
    pub fn finish(mut self) -> String {
        use std::io::Write;
        use windows_sys::Win32::System::Console::{SetStdHandle, STD_OUTPUT_HANDLE};
        let _ = std::io::stdout().flush();
        // SAFETY: restores the handle saved in `start`.
        unsafe {
            SetStdHandle(STD_OUTPUT_HANDLE, self.original as _);
        }
        // Closing our write end lets the reader see the end of the pipe.
        drop(self.write_end.take());
        let _ = self.done.recv_timeout(DRAIN_WAIT);
        let kept = self.kept.lock().map(|k| k.clone()).unwrap_or_default();
        String::from_utf8_lossy(&kept).into_owned()
    }
}

#[cfg(not(any(unix, windows)))]
pub struct StdoutTap;

#[cfg(not(any(unix, windows)))]
impl StdoutTap {
    pub fn start() -> Option<Self> {
        None
    }

    pub fn finish(self) -> String {
        String::new()
    }
}

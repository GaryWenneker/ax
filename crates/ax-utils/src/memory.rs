//! Memory monitoring.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::task::JoinHandle;

/// Monitors process RSS and fires a callback when threshold is exceeded.
pub struct MemoryMonitor {
    threshold_bytes: u64,
    running: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl MemoryMonitor {
    pub fn new(threshold_bytes: u64) -> Self {
        Self {
            threshold_bytes,
            running: Arc::new(AtomicBool::new(false)),
            handle: None,
        }
    }

    pub fn start<F>(&mut self, callback: F)
    where
        F: Fn(u64) + Send + Sync + 'static,
    {
        // One loop per monitor, even when two callers race to start it.
        if self
            .running
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        let running = self.running.clone();
        let threshold = self.threshold_bytes;
        self.handle = Some(tokio::spawn(async move {
            while running.load(Ordering::SeqCst) {
                // 0 means "unknown" (no reader on this platform), not small.
                let rss = current_rss_bytes();
                if rss > 0 && rss >= threshold {
                    callback(rss);
                }
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        }));
    }

    pub fn stop(&mut self) {
        self.running.store(false, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            handle.abort();
        }
    }
}

/// Current process RSS in bytes when the platform provides a reader; otherwise 0.
pub fn current_rss_bytes() -> u64 {
    #[cfg(target_os = "linux")]
    {
        if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
            for line in status.lines() {
                if line.starts_with("VmRSS:") {
                    let parts: Vec<&str> = line.split_whitespace().collect();
                    if parts.len() >= 2 {
                        if let Ok(kb) = parts[1].parse::<u64>() {
                            return kb * 1024;
                        }
                    }
                }
            }
        }
        0
    }
    #[cfg(target_os = "macos")]
    {
        // proc_pidinfo reads the kernel's task info in-process; spawning
        // `ps` every few seconds cost a fork per probe and failed where
        // `ps` is not installed.
        let mut info = std::mem::MaybeUninit::<libc::proc_taskinfo>::zeroed();
        let size = std::mem::size_of::<libc::proc_taskinfo>() as libc::c_int;
        // SAFETY: the buffer is a properly sized and aligned proc_taskinfo;
        // the kernel writes at most `size` bytes and returns how many.
        let written = unsafe {
            libc::proc_pidinfo(
                libc::getpid(),
                libc::PROC_PIDTASKINFO,
                0,
                info.as_mut_ptr().cast(),
                size,
            )
        };
        if written == size {
            // SAFETY: the kernel filled the whole struct.
            return unsafe { info.assume_init() }.pti_resident_size;
        }
        0
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn rss_is_read_in_process() {
        let rss = current_rss_bytes();
        // A test binary uses well over 1 MiB and far less than 1 TiB.
        assert!(rss > 1 << 20 && rss < 1 << 40, "rss = {rss}");
    }

    #[tokio::test]
    async fn starting_twice_runs_one_loop() {
        use std::sync::atomic::AtomicUsize;
        let calls = Arc::new(AtomicUsize::new(0));
        let mut m = MemoryMonitor::new(1);
        for _ in 0..2 {
            let c = calls.clone();
            m.start(move |_| {
                c.fetch_add(1, Ordering::SeqCst);
            });
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        m.stop();
        assert!(calls.load(Ordering::SeqCst) <= 1);
    }
}

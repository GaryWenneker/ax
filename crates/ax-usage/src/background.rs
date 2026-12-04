//! Background writes a short-lived process must wait for.
//!
//! The MCP pipeline records a call (call log, session event) on spawned tasks so
//! the reply is not held up. A long-running server lets them finish on their own;
//! a CLI process (`ax tool`) exits right after the reply and would drop them. It
//! calls [`track_background_writes`] first and [`wait_for_background_writes`]
//! before it exits.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

static TRACK: AtomicBool = AtomicBool::new(false);
static PENDING: Mutex<Vec<tokio::task::JoinHandle<()>>> = Mutex::new(Vec::new());

/// Keep the handles of background writes from now on, for [`wait_for_background_writes`].
pub fn track_background_writes() {
    TRACK.store(true, Ordering::SeqCst);
}

/// Spawn `fut`, keeping its handle when this process tracks background writes.
pub(crate) fn spawn_write<F>(fut: F)
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    let handle = tokio::spawn(fut);
    if TRACK.load(Ordering::SeqCst) {
        PENDING
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(handle);
    }
}

/// Wait until every tracked background write finished (including writes they started).
pub async fn wait_for_background_writes() {
    loop {
        let batch: Vec<_> = std::mem::take(&mut *PENDING.lock().unwrap_or_else(|e| e.into_inner()));
        if batch.is_empty() {
            return;
        }
        for handle in batch {
            let _ = handle.await;
        }
    }
}

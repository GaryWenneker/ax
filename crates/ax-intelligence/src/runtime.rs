//! Deadline and cancellation around one provider call.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::Notify;

use crate::contract::{IntelligenceRequest, IntelligenceResponse};
use crate::error::IntelligenceError;
use crate::provider::IntelligenceProvider;

/// Cloneable handle that stops a running request.
#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    inner: Arc<CancelInner>,
}

#[derive(Debug, Default)]
struct CancelInner {
    cancelled: AtomicBool,
    notify: Notify,
}

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.inner.cancelled.store(true, Ordering::SeqCst);
        self.inner.notify.notify_waiters();
    }

    pub fn is_cancelled(&self) -> bool {
        self.inner.cancelled.load(Ordering::SeqCst)
    }

    /// Resolves when `cancel` is called, also when it was called before.
    pub async fn cancelled(&self) {
        loop {
            let waiting = self.inner.notify.notified();
            if self.is_cancelled() {
                return;
            }
            waiting.await;
        }
    }
}

/// Run `request` on `provider`. Ends with `timeout` at `deadline_ms` and with
/// `cancelled` when the token fires; in both cases the provider call is
/// dropped, which closes its connection.
pub async fn run(
    provider: &dyn IntelligenceProvider,
    request: IntelligenceRequest,
    cancel: &CancelToken,
) -> Result<IntelligenceResponse, IntelligenceError> {
    if cancel.is_cancelled() {
        return Err(IntelligenceError::Cancelled);
    }
    if request.deadline_ms == 0 {
        return Err(IntelligenceError::Timeout);
    }
    let deadline = Duration::from_millis(request.deadline_ms);
    let started = Instant::now();
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(IntelligenceError::Cancelled),
        outcome = tokio::time::timeout(deadline, provider.execute(request)) => match outcome {
            Err(_) => Err(IntelligenceError::Timeout),
            Ok(Err(error)) => Err(error),
            Ok(Ok(mut response)) => {
                response.execution.latency_ms = started.elapsed().as_millis() as u64;
                Ok(response)
            }
        },
    }
}

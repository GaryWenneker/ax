//! Cancellation (plan decision 5).
//!
//! **In the runner's process**: a [`CancelToken`] passed in
//! `RunHooks::cancel`. When it fires, the runner moves the job to
//! `cancelling`, writes `{"type":"cancel"}` on the trainer's stdin, waits
//! `cancelGraceSeconds` for the trainer to exit, then kills its process
//! group; the job ends `cancelled`.
//!
//! **From another process**: [`cancel_job`].
//!
//! - A `queued` job becomes `cancelled` at once.
//! - A `running` job becomes `cancelling` in the store. If a runner holds
//!   the project's run lock, that runner sees the state on its next poll
//!   (`RunOptions::poll_interval`, 2 s by default) and performs the same
//!   graceful cancel as the token: cancel line, grace period, group kill.
//!   `cancel_job` does not signal the trainer itself then, so the trainer
//!   still gets its grace period.
//! - If no runner holds the lock (the runner died and the trainer may be
//!   orphaned), `cancel_job` takes the lock and recovers the job: it kills
//!   the recorded pid's process group when that process is the job's
//!   trainer (unix), and closes the job as `cancelled`.
//!
//! Within the runner's own process, use the token: `cancel_job` from the
//! same process also works (the file lock is per open file, so the
//! running job's lock is seen as held), through the store poll.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde::Serialize;
use tokio::sync::Notify;

use crate::error::{Result, TrainingError};
use crate::jobs::model::{JobRecord, JobState};
use crate::jobs::store::{JobStore, TransitionDetail};
use crate::runner::recover::recover_locked;

/// The error text of a job cancelled before it ran.
pub const CANCELLED_TEXT: &str = "cancelled on request";

#[derive(Debug, Default)]
struct Inner {
    cancelled: AtomicBool,
    notify: Notify,
}

/// A shared cancel flag. Cloning shares it.
#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    inner: Arc<Inner>,
}

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    /// Ask for cancellation. Idempotent.
    pub fn cancel(&self) {
        self.inner.cancelled.store(true, Ordering::SeqCst);
        self.inner.notify.notify_waiters();
    }

    pub fn is_cancelled(&self) -> bool {
        self.inner.cancelled.load(Ordering::SeqCst)
    }

    /// Resolves once [`Self::cancel`] was called (at once if it already
    /// was). Cancel safe.
    pub async fn cancelled(&self) {
        loop {
            // Register before checking, so a cancel between the check and
            // the await is not missed.
            let notified = self.inner.notify.notified();
            if self.is_cancelled() {
                return;
            }
            notified.await;
        }
    }
}

/// What [`cancel_job`] did.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CancelOutcome {
    /// The job after the request.
    pub record: JobRecord,
    /// A runner holds the run lock and will finish the cancel (grace
    /// period, then kill).
    pub runner_alive: bool,
    /// The orphaned trainer's process group was killed.
    pub killed: bool,
}

/// Move a running job to `cancelling`, retrying when the row changed under
/// us. Other states are left alone. Returns the job afterwards.
pub(crate) async fn mark_cancelling(store: &JobStore, job_id: &str) -> Result<JobRecord> {
    for _ in 0..3 {
        let current = store.require(job_id).await?;
        if current.state != JobState::Running {
            return Ok(current);
        }
        match store
            .transition(job_id, JobState::Cancelling, TransitionDetail::default())
            .await
        {
            Ok(record) => return Ok(record),
            Err(TrainingError::Busy(_)) => continue,
            Err(error) => return Err(error),
        }
    }
    store.require(job_id).await
}

/// Cancel `job_id` from any process; see the module documentation.
/// `invalid` when the job has already finished.
pub async fn cancel_job(store: &JobStore, job_id: &str) -> Result<CancelOutcome> {
    let record = store.require(job_id).await?;
    match record.state {
        JobState::Queued => {
            let record = store
                .transition(
                    job_id,
                    JobState::Cancelled,
                    TransitionDetail {
                        error: Some(CANCELLED_TEXT.into()),
                        ..TransitionDetail::default()
                    },
                )
                .await?;
            return Ok(CancelOutcome {
                record,
                runner_alive: false,
                killed: false,
            });
        }
        JobState::Running | JobState::Cancelling => {}
        state => {
            return Err(TrainingError::Invalid(format!(
                "job {job_id} is already {state}"
            )))
        }
    }
    let record = mark_cancelling(store, job_id).await?;
    if record.state.is_terminal() {
        return Ok(CancelOutcome {
            record,
            runner_alive: false,
            killed: false,
        });
    }
    match store.lock_run().await {
        Err(TrainingError::Busy(_)) => Ok(CancelOutcome {
            record,
            runner_alive: true,
            killed: false,
        }),
        Err(error) => Err(error),
        Ok(lock) => {
            let report = recover_locked(store).await;
            drop(lock);
            let report = report?;
            let record = store.require(job_id).await?;
            Ok(CancelOutcome {
                record,
                runner_alive: false,
                killed: report.killed.iter().any(|id| id == job_id),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn the_token_wakes_waiters_and_stays_set() {
        let token = CancelToken::new();
        assert!(!token.is_cancelled());
        let waiter = {
            let token = token.clone();
            tokio::spawn(async move { token.cancelled().await })
        };
        tokio::time::sleep(Duration::from_millis(20)).await;
        token.cancel();
        tokio::time::timeout(Duration::from_secs(5), waiter)
            .await
            .expect("woken")
            .expect("joined");
        assert!(token.is_cancelled());
        // Already cancelled: resolves at once.
        tokio::time::timeout(Duration::from_secs(1), token.cancelled())
            .await
            .expect("immediate");
    }
}

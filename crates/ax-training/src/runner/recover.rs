//! Recovery after a crash (plan decision 5).
//!
//! [`recover`] takes the project's run lock and closes every active job:
//! while ax holds that lock no runner of this project is alive, so a
//! `running` or `cancelling` job is left over from a runner that died. For
//! each such job with a recorded pid that is still alive and is that job's
//! trainer ([`process::ownership`]), the trainer's process group is killed
//! (it can no longer report to anyone) and recovery waits briefly for it
//! to go. Then `JobStore::recover_interrupted` closes the jobs with a real
//! liveness check: `running` becomes `failed (interrupted)`, `cancelling`
//! becomes `cancelled`. A trainer that survives SIGKILL (stuck in the
//! kernel) keeps its job active and is reported in `still_alive`.
//!
//! When the lock is held, a runner is alive and nothing is touched
//! (`busy: true`).

use std::collections::BTreeSet;
use std::time::Duration;

use serde::Serialize;

use crate::error::{Result, TrainingError};
use crate::jobs::store::JobStore;
use crate::runner::process::{self, Ownership};

/// How long recovery waits for a killed trainer to go.
pub const KILL_WAIT: Duration = Duration::from_secs(2);

/// What recovery did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct RecoveryReport {
    /// A runner holds the project's run lock; nothing was done.
    pub busy: bool,
    /// Jobs closed (failed `interrupted`, or cancelled).
    pub recovered: Vec<String>,
    /// Jobs whose orphaned trainer process group was killed.
    pub killed: Vec<String>,
    /// Jobs whose trainer is still alive after the kill; left active.
    pub still_alive: Vec<String>,
}

/// Recover the project's interrupted jobs; see the module documentation.
pub async fn recover(store: &JobStore) -> Result<RecoveryReport> {
    let lock = match store.lock_run().await {
        Ok(lock) => lock,
        Err(TrainingError::Busy(_)) => {
            return Ok(RecoveryReport {
                busy: true,
                ..RecoveryReport::default()
            })
        }
        Err(error) => return Err(error),
    };
    let report = recover_locked(store).await;
    drop(lock);
    report
}

/// [`recover`] for a caller that already holds the run lock.
pub(crate) async fn recover_locked(store: &JobStore) -> Result<RecoveryReport> {
    let mut report = RecoveryReport::default();
    let mut surviving: BTreeSet<u32> = BTreeSet::new();
    for job in store.active_jobs().await? {
        let Some(pid) = job.pid else {
            continue;
        };
        if !process::is_alive(pid) {
            continue;
        }
        let ours = match process::ownership(pid, &job.job_id) {
            Ownership::Trainer => true,
            Ownership::Other => false,
            // Cannot tell: only a process that still leads its own group
            // (as the trainer does) is treated as the trainer.
            Ownership::Unknown => process::is_group_leader(pid),
        };
        if !ours {
            continue;
        }
        process::kill_group(pid);
        report.killed.push(job.job_id.clone());
        if !process::wait_gone(pid, KILL_WAIT).await {
            surviving.insert(pid);
            report.still_alive.push(job.job_id.clone());
        }
    }
    report.recovered = store
        .recover_interrupted(|pid| surviving.contains(&pid))
        .await?;
    Ok(report)
}

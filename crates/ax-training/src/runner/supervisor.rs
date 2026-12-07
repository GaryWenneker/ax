//! The jobs this process supervises (P08-R06-F01).
//!
//! A job's limits (wall time, memory, output, cancel grace) are enforced
//! only by the runner that supervises it. A process that leaves through
//! `std::process::exit` runs no destructors, so neither the runner's group
//! guard nor `kill_on_drop` fires and the trainer would run on without
//! supervision. Every run therefore registers here for its whole life
//! ([`Supervision`]), and a process that is about to exit calls
//! [`shutdown_supervised`] first:
//!
//! 1. every supervised run's cancel token fires (a runner that still gets
//!    to run writes the `cancel` line);
//! 2. every trainer's process group gets SIGTERM, and the call waits up to
//!    `grace` for the groups to go;
//! 3. what is left is killed with SIGKILL (the group, and on Linux every
//!    process that carries the job's marker);
//! 4. each job is recorded in its store: `running` becomes `failed
//!    (interrupted)`, `queued` or `cancelling` becomes `cancelled`, with
//!    [`SHUTDOWN_TEXT`]. The store is written from a short-lived thread
//!    with its own runtime, so the call works from inside an async task.
//!
//! The MCP daemon also counts [`active_supervised`] as activity, so it
//! does not exit on idle while a job it started runs.
//!
//! As a second line of defence the trainer protocol says that EOF on
//! stdin means cancel: when ax dies without running this code (SIGKILL,
//! a crash), the kernel closes the trainer's stdin.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use ax_knowledge::ProjectKey;

use crate::error::{Result, TrainingError};
use crate::jobs::model::{FailureReason, JobState};
use crate::jobs::store::{JobStore, TransitionDetail, OUTPUT_DIR};
use crate::runner::cancel::CancelToken;
use crate::runner::process;

/// How long [`shutdown_supervised`] waits for trainers to leave after
/// SIGTERM, by default.
pub const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);
/// The error text of a job closed by [`shutdown_supervised`].
pub const SHUTDOWN_TEXT: &str = "ax shut down while the job ran (interrupted)";

#[derive(Debug, Clone)]
struct JobRef {
    job_id: String,
    jobs_dir: PathBuf,
    project: ProjectKey,
}

#[derive(Debug, Clone)]
struct Entry {
    job: Option<JobRef>,
    pgid: Option<u32>,
    cancel: CancelToken,
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static REGISTRY: Mutex<BTreeMap<u64, Entry>> = Mutex::new(BTreeMap::new());

fn registry() -> MutexGuard<'static, BTreeMap<u64, Entry>> {
    REGISTRY
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// One supervised run. Registered on creation, removed on drop.
#[derive(Debug)]
pub struct Supervision {
    id: u64,
}

impl Supervision {
    /// Register a run whose cancel token is `cancel`.
    pub fn register(cancel: &CancelToken) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
        registry().insert(
            id,
            Entry {
                job: None,
                pgid: None,
                cancel: cancel.clone(),
            },
        );
        Self { id }
    }

    /// The run's job, in `store`.
    pub fn set_job(&self, store: &JobStore, job_id: &str) {
        if let Some(entry) = registry().get_mut(&self.id) {
            entry.job = Some(JobRef {
                job_id: job_id.to_string(),
                jobs_dir: store.dir().to_path_buf(),
                project: store.project().clone(),
            });
        }
    }

    /// The trainer's process group (its pid), once it was spawned.
    pub fn set_pgid(&self, pgid: Option<u32>) {
        if let Some(entry) = registry().get_mut(&self.id) {
            entry.pgid = pgid;
        }
    }
}

impl Drop for Supervision {
    fn drop(&mut self) {
        registry().remove(&self.id);
    }
}

/// How many runs this process supervises now.
pub fn active_supervised() -> usize {
    registry().len()
}

/// The job ids of the runs this process supervises now.
pub fn supervised_jobs() -> Vec<String> {
    registry()
        .values()
        .filter_map(|entry| entry.job.as_ref().map(|job| job.job_id.clone()))
        .collect()
}

/// Cancel, stop and record every run this process supervises; see the
/// module documentation. Synchronous: call it right before
/// `std::process::exit`. Returns the job ids it closed (or found closed).
pub fn shutdown_supervised(grace: Duration) -> Vec<String> {
    shutdown_supervised_matching(grace, |_| true)
}

/// [`shutdown_supervised`] for the runs whose job id `wanted` accepts
/// (a run whose job is not known yet counts as the job id `""`). The
/// tests use it to stop their own run only; the process exits use
/// [`shutdown_supervised`].
pub fn shutdown_supervised_matching(grace: Duration, wanted: impl Fn(&str) -> bool) -> Vec<String> {
    let entries: Vec<Entry> = {
        let mut map = registry();
        let ids: Vec<u64> = map
            .iter()
            .filter(|(_, entry)| wanted(entry.job.as_ref().map_or("", |job| job.job_id.as_str())))
            .map(|(id, _)| *id)
            .collect();
        ids.into_iter().filter_map(|id| map.remove(&id)).collect()
    };
    if entries.is_empty() {
        return Vec::new();
    }
    for entry in &entries {
        entry.cancel.cancel();
        if let Some(pgid) = entry.pgid {
            process::terminate_group(pgid);
        }
    }
    let deadline = Instant::now() + grace;
    while entries
        .iter()
        .filter_map(|entry| entry.pgid)
        .any(process::group_alive)
        && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(50));
    }
    for entry in &entries {
        if let Some(pgid) = entry.pgid {
            process::kill_group(pgid);
        }
        if let Some(job) = &entry.job {
            process::kill_marked(&job.job_id);
        }
    }
    let jobs: Vec<JobRef> = entries.into_iter().filter_map(|entry| entry.job).collect();
    if jobs.is_empty() {
        return Vec::new();
    }
    let ids: Vec<String> = jobs.iter().map(|job| job.job_id.clone()).collect();
    // A thread of its own with its own runtime: this may run inside an
    // async task, where blocking on the caller's runtime would panic.
    let recorder = std::thread::spawn(move || {
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return;
        };
        runtime.block_on(async {
            for job in &jobs {
                if let Err(error) = record_interrupted(job).await {
                    ax_utils::logger::log_debug(&format!(
                        "training: could not record job {} as interrupted: {error}",
                        job.job_id
                    ));
                }
            }
        });
    });
    let _ = recorder.join();
    ids
}

async fn record_interrupted(job: &JobRef) -> Result<()> {
    let store = JobStore::open_at(&job.jobs_dir, &job.project).await?;
    let result = close_interrupted(&store, &job.job_id).await;
    if let Ok(dir) = store.job_dir(&job.job_id) {
        // The partial output, temporary files and staged inputs of a run
        // that did not finish; checkpoints stay for a resume.
        for name in [OUTPUT_DIR, super::TMP_DIR, super::INPUTS_DIR] {
            let _ = std::fs::remove_dir_all(dir.join(name));
        }
    }
    store.close().await;
    result
}

/// Close `job_id` as interrupted unless it already finished.
pub(crate) async fn close_interrupted(store: &JobStore, job_id: &str) -> Result<()> {
    for _ in 0..3 {
        let current = store.require(job_id).await?;
        let (to, detail) = match current.state {
            JobState::Running => (
                JobState::Failed,
                TransitionDetail {
                    failure_reason: Some(FailureReason::Interrupted),
                    error: Some(SHUTDOWN_TEXT.into()),
                    adapter_id: None,
                },
            ),
            JobState::Queued | JobState::Cancelling => (
                JobState::Cancelled,
                TransitionDetail {
                    error: Some(SHUTDOWN_TEXT.into()),
                    ..TransitionDetail::default()
                },
            ),
            JobState::Failed | JobState::Cancelled | JobState::Succeeded => return Ok(()),
        };
        match store.transition(job_id, to, detail).await {
            Ok(_) => return Ok(()),
            Err(TrainingError::Busy(_)) => continue,
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_are_registered_until_dropped() {
        let token = CancelToken::new();
        let run = Supervision::register(&token);
        run.set_pgid(Some(4_000_000));
        let id = run.id;
        assert!(registry()
            .get(&id)
            .is_some_and(|entry| entry.pgid == Some(4_000_000) && entry.job.is_none()));
        assert!(active_supervised() >= 1);
        drop(run);
        assert!(registry().get(&id).is_none());
    }
}

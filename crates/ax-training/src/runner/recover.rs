//! Recovery after a crash (plan decision 5).
//!
//! [`recover`] takes the project's run lock and closes every active job:
//! while ax holds that lock no runner of this project is alive, so a
//! `running` or `cancelling` job is left over from a runner that died.
//!
//! For each such job:
//! - a recorded pid that is alive and is that job's trainer
//!   ([`process::ownership`]: its environment carries the job marker) has
//!   its process group killed. A pid whose environment cannot be read, or
//!   that belongs to another program, is **never** signalled (P08-R06-F06);
//! - every live process that still carries the job's marker
//!   ([`process::kill_marked`], Linux) is killed with its group. This
//!   catches a trainer whose pid was never recorded (a crash between spawn
//!   and `set_pid`, P08-R06-F18), group members whose leader is gone, and
//!   helpers that left the group (P08-R06-F05). On other systems a group
//!   whose leader is gone is left alone (documented);
//! - recovery waits briefly for them to go.
//!
//! Then `JobStore::recover_interrupted` closes the jobs with a real
//! liveness check: `running` becomes `failed (interrupted)`, `cancelling`
//! becomes `cancelled`. A recorded trainer that survives SIGKILL (stuck in
//! the kernel) keeps its job active and is reported in `still_alive`.
//!
//! **Revoked datasets** ([`sweep_revoked`], P08-R06-F03). Recovery also
//! deletes the checkpoints, partial output, staged inputs and trainer log
//! of every finished job whose dataset is now revoked (its manifest is
//! kept and its item files are gone, the P07 revocation). A succeeded
//! job keeps its `adapter.json`; its artifact is deleted and an
//! [`ARTIFACT_REVOKED_FILE`] marker is written beside the manifest.
//!
//! When the lock is held, a runner is alive and nothing is touched
//! (`busy: true`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ax_knowledge::dataset::manifest::{ITEMS_FILE, MANIFEST_FILE};
use ax_knowledge::reflection::store::DATASETS_DIR;
use ax_knowledge::Partition;
use serde::Serialize;
use serde_json::json;

use crate::error::{Result, TrainingError};
use crate::jobs::model::{JobRecord, JobState};
use crate::jobs::store::{JobStore, CHECKPOINTS_DIR, OUTPUT_DIR};
use crate::package::ADAPTER_MANIFEST_FILE;
use crate::runner::process::{self, Ownership};
use crate::runner::{INPUTS_DIR, TMP_DIR, TRAINER_LOG};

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
    /// Finished jobs whose files were deleted because their dataset is
    /// revoked.
    pub revoked_files_deleted: Vec<String>,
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
        let mut killed = false;
        let mut waiting: BTreeSet<u32> = BTreeSet::new();
        if let Some(pid) = job.pid.filter(|pid| process::is_alive(*pid)) {
            match process::ownership(pid, &job.job_id) {
                Ownership::Trainer => {
                    process::kill_group(pid);
                    killed = true;
                    waiting.insert(pid);
                }
                // A reused pid, or one whose environment cannot be read:
                // not ours, never signalled; the job closes as
                // interrupted.
                Ownership::Other | Ownership::Unknown => {}
            }
        }
        // Marked processes: no pid recorded, a leader that is gone with
        // members left, or helpers that left the group.
        let marked = process::kill_marked(&job.job_id);
        if !marked.is_empty() {
            killed = true;
            waiting.extend(marked);
        }
        if killed {
            report.killed.push(job.job_id.clone());
        }
        let mut alive = false;
        for pid in waiting {
            if !process::wait_gone(pid, KILL_WAIT).await {
                alive = true;
                if job.pid == Some(pid) {
                    surviving.insert(pid);
                }
            }
        }
        if alive {
            report.still_alive.push(job.job_id.clone());
        }
    }
    report.recovered = store
        .recover_interrupted(|pid| surviving.contains(&pid))
        .await?;
    if let Some(datasets_dir) = datasets_dir_of(store) {
        report.revoked_files_deleted = sweep_revoked(store, &datasets_dir).await?;
    }
    Ok(report)
}

/// `<project dir>/datasets` for a store at `<project dir>/jobs`.
pub(crate) fn datasets_dir_of(store: &JobStore) -> Option<PathBuf> {
    store
        .dir()
        .parent()
        .map(|project| project.join(DATASETS_DIR))
}

/// Whether `dataset_version` is revoked on disk: its manifest is kept and
/// its train items are gone (what P07 revocation leaves). A dataset that
/// never existed here is not revoked.
pub fn dataset_revoked_on_disk(datasets_dir: &Path, dataset_version: &str) -> bool {
    if !ax_knowledge::dataset::manifest::is_dataset_version(dataset_version) {
        return false;
    }
    let dir = datasets_dir.join(dataset_version);
    dir.join(MANIFEST_FILE).is_file()
        && !dir
            .join(Partition::Train.as_str())
            .join(ITEMS_FILE)
            .is_file()
}

/// The marker written beside a draft adapter's manifest when its artifact
/// was deleted because its dataset was revoked.
pub const ARTIFACT_REVOKED_FILE: &str = "artifact-revoked.json";

/// Delete the files of finished jobs whose dataset is revoked on disk
/// ([`dataset_revoked_on_disk`]); see the module documentation. Returns
/// the jobs whose files were deleted. Best effort per file.
pub(crate) async fn sweep_revoked(store: &JobStore, datasets_dir: &Path) -> Result<Vec<String>> {
    sweep(store, |job| {
        dataset_revoked_on_disk(datasets_dir, &job.dataset_version)
    })
    .await
}

/// Delete the files of every finished job of `dataset_version` (the
/// caller found it revoked).
pub(crate) async fn sweep_dataset(store: &JobStore, dataset_version: &str) -> Result<Vec<String>> {
    sweep(store, |job| job.dataset_version == dataset_version).await
}

async fn sweep(store: &JobStore, revoked: impl Fn(&JobRecord) -> bool) -> Result<Vec<String>> {
    let mut swept = Vec::new();
    for job in store.terminal_jobs().await? {
        if !revoked(&job) {
            continue;
        }
        let Ok(job_dir) = store.job_dir(&job.job_id) else {
            continue;
        };
        if delete_revoked_files(&job_dir, job.state) {
            swept.push(job.job_id);
        }
    }
    Ok(swept)
}

fn remove_entry(path: &Path) -> bool {
    let removed = match std::fs::symlink_metadata(path) {
        Err(_) => return false,
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
    };
    removed.is_ok()
}

/// Delete what a finished job keeps of a revoked dataset. `true` when
/// anything was deleted. A succeeded job keeps `adapter.json`; its
/// artifact goes and [`ARTIFACT_REVOKED_FILE`] marks it.
pub(crate) fn delete_revoked_files(job_dir: &Path, state: JobState) -> bool {
    let mut deleted = false;
    for name in [CHECKPOINTS_DIR, TMP_DIR, INPUTS_DIR, TRAINER_LOG] {
        deleted |= remove_entry(&job_dir.join(name));
    }
    let output = job_dir.join(OUTPUT_DIR);
    if state != JobState::Succeeded {
        deleted |= remove_entry(&output);
        return deleted;
    }
    let artifact = std::fs::read(output.join(ADAPTER_MANIFEST_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|value| value["artifact"]["path"].as_str().map(str::to_string))
        .filter(|name| crate::package::is_single_artifact_name(name));
    if let Some(name) = artifact {
        if remove_entry(&output.join(&name)) {
            deleted = true;
            let marker = json!({
                "artifact": name,
                "reason": "dataset_revoked",
                "deleted_at_ms": ax_knowledge::model::now_ms(),
            });
            let _ = std::fs::write(output.join(ARTIFACT_REVOKED_FILE), marker.to_string());
        }
    }
    deleted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revocation_on_disk_needs_a_kept_manifest_without_items() {
        let dir = tempfile::tempdir().expect("dir");
        let version = format!("ds_{}", "a".repeat(32));
        assert!(!dataset_revoked_on_disk(dir.path(), &version), "unknown");
        let dataset = dir.path().join(&version);
        std::fs::create_dir_all(dataset.join("train")).expect("dirs");
        std::fs::write(dataset.join(MANIFEST_FILE), b"{}").expect("manifest");
        std::fs::write(dataset.join("train").join(ITEMS_FILE), b"").expect("items");
        assert!(!dataset_revoked_on_disk(dir.path(), &version), "built");
        std::fs::remove_dir_all(dataset.join("train")).expect("revoke");
        assert!(dataset_revoked_on_disk(dir.path(), &version), "revoked");
        assert!(!dataset_revoked_on_disk(dir.path(), "not-a-version"));
    }

    #[test]
    fn a_revoked_adapter_keeps_its_manifest_and_loses_its_artifact() {
        let dir = tempfile::tempdir().expect("dir");
        let job = dir.path();
        let output = job.join(OUTPUT_DIR);
        std::fs::create_dir_all(&output).expect("output");
        std::fs::write(output.join("adapter.bin"), b"w").expect("artifact");
        std::fs::write(
            output.join(ADAPTER_MANIFEST_FILE),
            json!({"artifact": {"path": "adapter.bin"}}).to_string(),
        )
        .expect("manifest");
        std::fs::write(job.join(TRAINER_LOG), b"log").expect("log");
        assert!(delete_revoked_files(job, JobState::Succeeded));
        assert!(output.join(ADAPTER_MANIFEST_FILE).is_file());
        assert!(!output.join("adapter.bin").exists());
        assert!(output.join(ARTIFACT_REVOKED_FILE).is_file());
        assert!(!job.join(TRAINER_LOG).exists());
        // Nothing left to delete the second time.
        assert!(!delete_revoked_files(job, JobState::Succeeded));

        std::fs::create_dir_all(job.join(CHECKPOINTS_DIR)).expect("checkpoints");
        assert!(delete_revoked_files(job, JobState::Failed));
        assert!(!output.exists() && !job.join(CHECKPOINTS_DIR).exists());
    }
}

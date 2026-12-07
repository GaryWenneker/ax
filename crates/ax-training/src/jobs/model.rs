//! Job ids, states, transitions and records (plan decision 5).
//!
//! - **Id.** `job_id = "job_" + 32 hex digits` of a length-prefixed blake3
//!   over the project key, dataset version, base model revision, method,
//!   canonical hyperparameters and seed ([`JobSpec::job_id`]). Identical
//!   inputs give the same id whatever the key order of the
//!   hyperparameters, so an identical job is refused as a duplicate (spec
//!   P11.E, prepared here).
//! - **States.** `queued → running → (cancelling →) cancelled | failed |
//!   succeeded`. A queued job may also be cancelled, or fail before it
//!   starts (dataset or model revalidation). A failed or cancelled job may
//!   be queued again as a new attempt (resume from the last checkpoint). A
//!   succeeded job is final. [`transition`] enforces exactly this table.

use serde::{Deserialize, Serialize};

use crate::error::{Result, TrainingError};
use crate::protocol::{Hyperparameters, TrainingMethod};

/// Prefix of a job id.
pub const JOB_ID_PREFIX: &str = "job_";
/// Hex digits of a job id after the prefix.
pub const JOB_ID_HEX_LEN: usize = 32;

string_enum! {
    /// The lifecycle state of a job.
    pub enum JobState {
        Queued => "queued",
        Running => "running",
        /// `cancel` was sent; waiting for the trainer or the grace period.
        Cancelling => "cancelling",
        Cancelled => "cancelled",
        Failed => "failed",
        Succeeded => "succeeded",
    }
}

impl JobState {
    /// `cancelled`, `failed` or `succeeded`.
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            JobState::Cancelled | JobState::Failed | JobState::Succeeded
        )
    }

    /// `running` or `cancelling`: a trainer process may be alive.
    pub fn is_active(self) -> bool {
        matches!(self, JobState::Running | JobState::Cancelling)
    }
}

/// Whether `from → to` is allowed.
pub fn is_allowed(from: JobState, to: JobState) -> bool {
    use JobState::*;
    matches!(
        (from, to),
        (Queued, Running)
            | (Queued, Cancelled)
            | (Queued, Failed)
            | (Running, Cancelling)
            | (Running, Cancelled)
            | (Running, Failed)
            | (Running, Succeeded)
            | (Cancelling, Cancelled)
            | (Cancelling, Failed)
            | (Failed, Queued)
            | (Cancelled, Queued)
    )
}

/// `Ok` when `from → to` is allowed, `invalid` otherwise.
pub fn transition(from: JobState, to: JobState) -> Result<()> {
    if is_allowed(from, to) {
        Ok(())
    } else {
        Err(TrainingError::Invalid(format!(
            "a job cannot go from {from} to {to}"
        )))
    }
}

string_enum! {
    /// Why a job failed.
    pub enum FailureReason {
        /// The process died with ax (crash, reboot); found by recovery.
        Interrupted => "interrupted",
        /// The trainer reported `error` or exited non-zero.
        TrainerError => "trainer_error",
        /// A malformed or unexpected protocol line.
        ProtocolError => "protocol_error",
        /// The trainer could not be started.
        SpawnFailed => "spawn_failed",
        /// `maxWallSeconds` was reached.
        WallTime => "wall_time",
        /// `maxOutputBytes` was reached.
        OutputQuota => "output_quota",
        /// `maxMemoryMb` was reached.
        MemoryLimit => "memory_limit",
        /// The dataset failed revalidation.
        DatasetInvalid => "dataset_invalid",
        /// The dataset was revoked.
        DatasetRevoked => "dataset_revoked",
        /// The base model failed validation.
        ModelInvalid => "model_invalid",
        /// The artifact could not be packaged.
        PackagingFailed => "packaging_failed",
        /// The hardware does not support the method.
        UnsupportedHardware => "unsupported_hardware",
    }
}

string_enum! {
    /// What a job event records.
    pub enum JobEventKind {
        Created => "created",
        /// A state change (also the requeue of a new attempt).
        Transition => "transition",
        Pid => "pid",
        Progress => "progress",
        Checkpoint => "checkpoint",
        Metric => "metric",
        Cost => "cost",
        /// Recovery closed a job whose process was gone.
        Recovered => "recovered",
    }
}

/// The inputs that identify a job.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobSpec {
    pub project_key: String,
    pub dataset_version: String,
    /// `blake3:` + hex of the dataset's `manifest.json`.
    pub dataset_manifest_hash: String,
    pub base_model_id: String,
    pub base_model_revision: String,
    pub method: TrainingMethod,
    pub hyperparameters: Hyperparameters,
    pub seed: u64,
}

fn absorb(hasher: &mut blake3::Hasher, field: &[u8]) {
    hasher.update(&(field.len() as u64).to_le_bytes());
    hasher.update(field);
}

impl JobSpec {
    /// The stable job id (see the module documentation).
    pub fn job_id(&self) -> String {
        let mut hasher = blake3::Hasher::new();
        absorb(&mut hasher, b"ax-training/job/v1");
        let seed = self.seed.to_string();
        let hyperparameters = self.hyperparameters.canonical_json();
        for field in [
            self.project_key.as_str(),
            self.dataset_version.as_str(),
            self.base_model_revision.as_str(),
            self.method.as_str(),
            hyperparameters.as_str(),
            seed.as_str(),
        ] {
            absorb(&mut hasher, field.as_bytes());
        }
        let hex = hasher.finalize().to_hex();
        format!("{JOB_ID_PREFIX}{}", &hex.as_str()[..JOB_ID_HEX_LEN])
    }

    /// Check the spec's shape: a project key, a dataset version, an exact
    /// base model revision, a model id and a manifest hash.
    pub fn validate(&self) -> Result<()> {
        if self.project_key.is_empty() || self.project_key.trim() != self.project_key {
            return Err(TrainingError::Invalid(
                "project key is empty or padded".into(),
            ));
        }
        if !ax_knowledge::dataset::manifest::is_dataset_version(&self.dataset_version) {
            return Err(TrainingError::Invalid("not a dataset version".into()));
        }
        if !crate::models::is_exact_revision(&self.base_model_revision) {
            return Err(TrainingError::Invalid(
                "the base model revision must be exact".into(),
            ));
        }
        if self.base_model_id.is_empty() {
            return Err(TrainingError::Invalid("the base model id is empty".into()));
        }
        if !self.dataset_manifest_hash.starts_with("blake3:") {
            return Err(TrainingError::Invalid(
                "the dataset manifest hash must be a blake3: digest".into(),
            ));
        }
        Ok(())
    }
}

/// Whether `text` has the form of a job id (`job_` + 32 lowercase hex
/// digits). Callers check this before using an id in a path.
pub fn is_job_id(text: &str) -> bool {
    text.strip_prefix(JOB_ID_PREFIX).is_some_and(|hex| {
        hex.len() == JOB_ID_HEX_LEN
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

/// One row of the `jobs` table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobRecord {
    pub job_id: String,
    pub project_key: String,
    pub dataset_version: String,
    pub dataset_manifest_hash: String,
    pub base_model_id: String,
    pub base_model_revision: String,
    pub method: TrainingMethod,
    pub hyperparameters: Hyperparameters,
    pub seed: u64,
    pub state: JobState,
    /// Starts at 1; a requeue adds one.
    pub attempt: u32,
    /// The trainer's process id while it runs.
    pub pid: Option<u32>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    /// When the current attempt started running.
    pub started_at_ms: Option<i64>,
    /// When the job last reached a terminal state.
    pub finished_at_ms: Option<i64>,
    /// The last checkpoint the trainer reported, relative to the job's
    /// checkpoint directory.
    pub last_checkpoint: Option<String>,
    pub last_checkpoint_step: Option<u64>,
    pub progress_step: Option<u64>,
    pub progress_total: Option<u64>,
    /// The latest value of every metric.
    pub metrics: std::collections::BTreeMap<String, f64>,
    pub failure_reason: Option<FailureReason>,
    pub error: Option<String>,
    pub adapter_id: Option<String>,
    /// Local cost: CPU and wall seconds over all attempts.
    pub cpu_seconds: f64,
    pub wall_seconds: f64,
}

impl JobRecord {
    /// The spec this job was created from.
    pub fn spec(&self) -> JobSpec {
        JobSpec {
            project_key: self.project_key.clone(),
            dataset_version: self.dataset_version.clone(),
            dataset_manifest_hash: self.dataset_manifest_hash.clone(),
            base_model_id: self.base_model_id.clone(),
            base_model_revision: self.base_model_revision.clone(),
            method: self.method,
            hyperparameters: self.hyperparameters.clone(),
            seed: self.seed,
        }
    }
}

/// One row of the append-only `job_events` table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobEvent {
    pub seq: i64,
    pub job_id: String,
    pub attempt: u32,
    pub kind: JobEventKind,
    pub from_state: Option<JobState>,
    pub to_state: Option<JobState>,
    pub detail: serde_json::Value,
    pub at_ms: i64,
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    pub(crate) fn spec() -> JobSpec {
        JobSpec {
            project_key: "proj-1".into(),
            dataset_version: format!("ds_{}", "a".repeat(32)),
            dataset_manifest_hash: format!("blake3:{}", "b".repeat(64)),
            base_model_id: "org/small-model".into(),
            base_model_revision: crate::models::tests::REVISION.into(),
            method: TrainingMethod::Lora,
            hyperparameters: Hyperparameters::from_value(json!({"rank": 8, "alpha": 16}))
                .expect("hp"),
            seed: 42,
        }
    }

    #[test]
    fn job_ids_are_stable_over_canonical_hyperparameters() {
        let a = spec();
        let mut b = spec();
        b.hyperparameters = Hyperparameters::from_json(r#"{"alpha":16,"rank":8}"#).expect("hp");
        assert_eq!(a.job_id(), b.job_id());
        assert!(is_job_id(&a.job_id()));
        assert!(a.validate().is_ok());

        let changes: [fn(&mut JobSpec); 5] = [
            |s| s.project_key = "proj-2".into(),
            |s| s.dataset_version = format!("ds_{}", "c".repeat(32)),
            |s| s.base_model_revision = "f".repeat(40),
            |s| s.seed = 43,
            |s| {
                s.hyperparameters =
                    Hyperparameters::from_value(json!({"rank": 16, "alpha": 16})).expect("hp")
            },
        ];
        for change in changes {
            let mut other = spec();
            change(&mut other);
            assert_ne!(other.job_id(), a.job_id());
        }
        assert!(!is_job_id("job_xyz"));
        assert!(!is_job_id(&format!("job_{}", "A".repeat(32))));
    }

    #[test]
    fn only_listed_transitions_are_allowed() {
        use JobState::*;
        let allowed = [
            (Queued, Running),
            (Queued, Cancelled),
            (Queued, Failed),
            (Running, Cancelling),
            (Running, Cancelled),
            (Running, Failed),
            (Running, Succeeded),
            (Cancelling, Cancelled),
            (Cancelling, Failed),
            (Failed, Queued),
            (Cancelled, Queued),
        ];
        for from in JobState::ALL {
            for to in JobState::ALL {
                let expected = allowed.contains(&(*from, *to));
                assert_eq!(transition(*from, *to).is_ok(), expected, "{from} -> {to}");
            }
        }
        assert_eq!(
            transition(Succeeded, Queued).expect_err("final").code(),
            "invalid"
        );
        assert!(Succeeded.is_terminal() && !Succeeded.is_active());
        assert!(Cancelling.is_active() && !Cancelling.is_terminal());
    }

    #[test]
    fn specs_are_validated() {
        let mut bad = spec();
        bad.base_model_revision = "main".into();
        assert!(bad.validate().is_err());
        let mut bad = spec();
        bad.dataset_version = "ds_x".into();
        assert!(bad.validate().is_err());
        let mut bad = spec();
        bad.dataset_manifest_hash = "sha256:x".into();
        assert!(bad.validate().is_err());
    }
}

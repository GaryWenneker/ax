//! The dataset a job trains on (plan decision 5): full P07 validation
//! before start and before packaging, and the checks on what the trainer
//! is given.
//!
//! - [`DatasetSource`] is how the runner validates a dataset. The
//!   production source is [`P07Datasets`], which calls
//!   `ax_knowledge::service::dataset_validate_in`: the manifest hash, every
//!   items line against the manifest, the items the store recorded, every
//!   reflection still valid and every evidence record unchanged (and, for
//!   answer items, active), and every source of an evidence record still
//!   present and admitted by the replica lease (the read-time source check,
//!   P14-R10-F03), so a memory purged after the build refuses training
//!   without a consolidation in between. A test may supply its own source.
//! - [`DatasetVerdict`] keeps ids-free reasons only; no item text.
//! - [`check_inputs`] asserts that the trainer gets exactly the train and
//!   validation item files of this dataset, never `held_out` or `test`.
//! - [`stage_inputs`] copies those two files (read-only) into the job's
//!   `inputs/` directory; the request names the staged files, never the
//!   dataset directory.
//! - [`check_project`] asserts that the dataset belongs to the job store's
//!   project.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;

use ax_knowledge::dataset::manifest::{read_manifest, ITEMS_FILE};
use ax_knowledge::reflection::store::DATASETS_DIR;
use ax_knowledge::{DatasetValidateResult, Locations, Partition, ProjectKey, ServiceCaller};
use serde::Serialize;
use sqlx::SqlitePool;

use crate::error::{Result, TrainingError};
use crate::protocol::DatasetInputs;

/// The code in the error of a pre-start refusal for a revoked dataset.
pub const DATASET_REVOKED: &str = "dataset_revoked";
/// The code in the error of a pre-start refusal for an invalid dataset.
pub const DATASET_INVALID: &str = "dataset_invalid";

/// A boxed, sendable future.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What a dataset validation found. No text, no paths.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DatasetVerdict {
    /// Everything holds (P07 `ok`).
    pub ok: bool,
    /// The dataset is revoked, or its next build will revoke it (evidence
    /// or reflections no longer hold).
    pub revoked: bool,
    /// Why it is not ok, as fixed texts with counts.
    pub problems: Vec<String>,
}

impl DatasetVerdict {
    /// The verdict of a P07 `dataset_validate` result. Pure.
    pub fn from_validation(result: &DatasetValidateResult) -> Self {
        let mut problems = Vec::new();
        if result.revoked {
            problems.push("the dataset is revoked".to_string());
        }
        if result.revocation_pending {
            problems.push("the dataset's next build revokes it".to_string());
        }
        if !result.manifest_ok {
            problems.push("the manifest does not verify".to_string());
        }
        if !result.item_count_matches || !result.recorded_items_match {
            problems.push("the recorded items differ from the manifest".to_string());
        }
        if result.items_ok != Some(true) {
            problems.push("the items files are missing or do not match the manifest".to_string());
        }
        if !result.stale_evidence.is_empty() {
            problems.push(format!(
                "{} evidence records are missing, changed, inactive or without a valid source",
                result.stale_evidence.len()
            ));
        }
        if !result.invalid_reflections.is_empty() {
            problems.push(format!(
                "{} reflections are no longer valid",
                result.invalid_reflections.len()
            ));
        }
        if !result.ok && problems.is_empty() {
            problems.push("the dataset is not in the built state".to_string());
        }
        Self {
            ok: result.ok,
            revoked: result.revoked || result.revocation_pending,
            problems,
        }
    }

    /// The problems in one sentence.
    pub fn summary(&self) -> String {
        if self.problems.is_empty() {
            "the dataset is valid".to_string()
        } else {
            self.problems.join("; ")
        }
    }

    /// `Ok` when the dataset may be trained on; otherwise `prohibited`
    /// (`dataset_revoked: ...`) or `invalid` (`dataset_invalid: ...`).
    pub fn require_trainable(&self, dataset_version: &str) -> Result<()> {
        if self.revoked {
            return Err(TrainingError::Prohibited(format!(
                "{DATASET_REVOKED}: dataset {dataset_version}: {}",
                self.summary()
            )));
        }
        if !self.ok {
            return Err(TrainingError::Invalid(format!(
                "{DATASET_INVALID}: dataset {dataset_version}: {}",
                self.summary()
            )));
        }
        Ok(())
    }
}

/// How the runner validates the dataset of a job.
pub trait DatasetSource: Send + Sync {
    /// The project's datasets directory
    /// (`<learned-memory>/<project>/datasets`).
    fn datasets_dir(&self) -> PathBuf;

    /// Validate `dataset_version` (full P07 semantics for [`P07Datasets`]).
    fn validate<'a>(&'a self, dataset_version: &'a str) -> BoxFuture<'a, Result<DatasetVerdict>>;

    /// Whether `dataset_version` is revoked now: a state check, not a
    /// full validation, for the check on every job ending
    /// (P08-C01-N07). By default it asks [`DatasetSource::validate`].
    fn is_revoked<'a>(&'a self, dataset_version: &'a str) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async move { Ok(self.validate(dataset_version).await?.revoked) })
    }
}

/// The P07 datasets of one project.
#[derive(Debug, Clone)]
pub struct P07Datasets {
    pub locations: Locations,
    /// The project root.
    pub root: PathBuf,
    /// The project's `ax.db` pool (P07 resolves the project key from it).
    pub pool: SqlitePool,
    pub caller: ServiceCaller,
    datasets_dir: PathBuf,
}

impl P07Datasets {
    /// The datasets of `project` under `locations`.
    pub fn new(
        locations: Locations,
        root: PathBuf,
        pool: SqlitePool,
        caller: ServiceCaller,
        project: &ProjectKey,
    ) -> Result<Self> {
        let datasets_dir = locations
            .learned_memory_root
            .as_ref()
            .ok_or_else(|| TrainingError::Io("no home directory".into()))?
            .join(project.directory_name())
            .join(DATASETS_DIR);
        Ok(Self {
            locations,
            root,
            pool,
            caller,
            datasets_dir,
        })
    }

    /// The machine's own locations and the local user.
    pub fn current(root: PathBuf, pool: SqlitePool, project: &ProjectKey) -> Result<Self> {
        Self::new(
            Locations::current(),
            root,
            pool,
            ServiceCaller::local(),
            project,
        )
    }

    async fn validate_p07(&self, dataset_version: &str) -> Result<DatasetVerdict> {
        let result = ax_knowledge::service::dataset_validate_in(
            &self.locations,
            &self.root,
            &self.pool,
            dataset_version,
            &self.caller,
        )
        .await?;
        Ok(DatasetVerdict::from_validation(&result))
    }

    /// The dataset's state row only: no items, reflection or evidence
    /// check (P08-C01-N07).
    async fn revoked_p07(&self, dataset_version: &str) -> Result<bool> {
        let list = ax_knowledge::service::dataset_list_in(
            &self.locations,
            &self.root,
            &self.pool,
            &self.caller,
        )
        .await?;
        Ok(list.datasets.iter().any(|entry| {
            entry.dataset_version == dataset_version
                && entry.state == ax_knowledge::DatasetState::Revoked
        }))
    }
}

impl DatasetSource for P07Datasets {
    fn datasets_dir(&self) -> PathBuf {
        self.datasets_dir.clone()
    }

    fn validate<'a>(&'a self, dataset_version: &'a str) -> BoxFuture<'a, Result<DatasetVerdict>> {
        Box::pin(self.validate_p07(dataset_version))
    }

    fn is_revoked<'a>(&'a self, dataset_version: &'a str) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.revoked_p07(dataset_version))
    }
}

/// The trainer gets exactly `<datasets>/<version>/train/items.jsonl` and,
/// when present, `<datasets>/<version>/validation/items.jsonl`: never
/// `held_out` or `test`, never a file of another dataset. Pure.
pub fn check_inputs(datasets_dir: &Path, inputs: &DatasetInputs) -> Result<()> {
    let dir = datasets_dir.join(&inputs.dataset_version);
    let expected = |partition: Partition| dir.join(partition.as_str()).join(ITEMS_FILE);
    if inputs.train_items != expected(Partition::Train) {
        return Err(TrainingError::Invalid(
            "the trainer may only get the dataset's train items".into(),
        ));
    }
    if let Some(validation) = &inputs.validation_items {
        if *validation != expected(Partition::Validation) {
            return Err(TrainingError::Invalid(
                "the trainer may only get the dataset's validation items".into(),
            ));
        }
    }
    for path in std::iter::once(&inputs.train_items).chain(inputs.validation_items.iter()) {
        for partition in [Partition::HeldOut, Partition::Test] {
            if *path == expected(partition) {
                return Err(TrainingError::Invalid(
                    "held-out and test items are never given to the trainer".into(),
                ));
            }
        }
    }
    Ok(())
}

/// The inputs as staged under `staging_dir`:
/// `<staging_dir>/train/items.jsonl` and, when the dataset has one,
/// `<staging_dir>/validation/items.jsonl`. Pure.
pub fn staged_inputs(inputs: &DatasetInputs, staging_dir: &Path) -> DatasetInputs {
    let file = |partition: Partition| staging_dir.join(partition.as_str()).join(ITEMS_FILE);
    DatasetInputs {
        dataset_version: inputs.dataset_version.clone(),
        manifest_hash: inputs.manifest_hash.clone(),
        train_items: file(Partition::Train),
        validation_items: inputs
            .validation_items
            .as_ref()
            .map(|_| file(Partition::Validation)),
    }
}

/// Stage the train and validation item files of `inputs` (already checked
/// with [`check_inputs`]) into `staging_dir` (the job's `inputs/`) as
/// read-only copies, so the trainer is never pointed at the dataset
/// directory and cannot change a dataset file (P08-R06/SV-F06,
/// P08-C01-N06). Blocking: async callers run it on a blocking thread.
/// Returns the staged inputs and their size in bytes (left out of the
/// output quota). The runner deletes the directory when the job ends.
pub fn stage_inputs(inputs: &DatasetInputs, staging_dir: &Path) -> Result<(DatasetInputs, u64)> {
    let staged = staged_inputs(inputs, staging_dir);
    let pairs = std::iter::once((&inputs.train_items, &staged.train_items)).chain(
        inputs
            .validation_items
            .iter()
            .zip(staged.validation_items.iter()),
    );
    let mut bytes: u64 = 0;
    for (from, to) in pairs {
        let parent = to
            .parent()
            .ok_or_else(|| TrainingError::Invalid("a staged file needs a directory".into()))?;
        crate::jobs::store::make_private_dir(parent)?;
        match std::fs::remove_file(to) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        // Always a copy, never a hard link: a link shares the dataset's
        // inode, so a trainer that wrote to its input would change the
        // dataset itself (P08-C01-N06).
        std::fs::copy(from, to)?;
        make_read_only(to)?;
        bytes = bytes.saturating_add(std::fs::metadata(to)?.len());
    }
    Ok((staged, bytes))
}

/// Make a staged copy read-only for its owner (0400). Only ever applied to
/// the job's own copy, never to a dataset file. Unix only: elsewhere a
/// read-only file could not be deleted with its directory.
#[cfg(unix)]
fn make_read_only(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o400))?;
    Ok(())
}

#[cfg(not(unix))]
fn make_read_only(_path: &Path) -> Result<()> {
    Ok(())
}

/// The dataset's manifest names `project_key`.
pub fn check_project(datasets_dir: &Path, dataset_version: &str, project_key: &str) -> Result<()> {
    let manifest = read_manifest(datasets_dir, dataset_version)?;
    if manifest.project_key != project_key {
        return Err(TrainingError::Invalid(format!(
            "dataset {dataset_version} belongs to another project"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ax_knowledge::DatasetState;

    const VERSION: &str = "ds_0123456789abcdef0123456789abcdef";

    fn result() -> DatasetValidateResult {
        DatasetValidateResult {
            dataset_version: VERSION.into(),
            state: DatasetState::Built,
            revoked: false,
            ok: true,
            manifest_ok: true,
            manifest_error: None,
            item_count_matches: true,
            recorded_items_match: true,
            items_present: true,
            items_ok: Some(true),
            items_error: None,
            items_checked: 3,
            evidence_checked: 3,
            stale_evidence: Vec::new(),
            invalid_reflections: Vec::new(),
            revocation_pending: false,
            orphan_dirs: 0,
        }
    }

    #[test]
    fn verdicts_follow_the_p07_result() {
        let verdict = DatasetVerdict::from_validation(&result());
        assert!(verdict.ok && !verdict.revoked && verdict.problems.is_empty());
        assert!(verdict.require_trainable(VERSION).is_ok());

        let revoked = DatasetValidateResult {
            state: DatasetState::Revoked,
            revoked: true,
            ok: false,
            items_present: false,
            items_ok: None,
            ..result()
        };
        let verdict = DatasetVerdict::from_validation(&revoked);
        assert!(verdict.revoked);
        let error = verdict.require_trainable(VERSION).expect_err("revoked");
        assert_eq!(error.code(), "prohibited");
        assert!(error.message().starts_with(DATASET_REVOKED));

        let stale = DatasetValidateResult {
            ok: false,
            revocation_pending: true,
            stale_evidence: vec![ax_knowledge::service::StaleEvidence {
                reflection_id: "r".into(),
                knowledge_id: "k".into(),
                problem: "changed".into(),
            }],
            ..result()
        };
        let verdict = DatasetVerdict::from_validation(&stale);
        assert!(verdict.revoked, "a pending revocation counts as revoked");
        assert!(verdict.summary().contains("1 evidence records"));

        let broken = DatasetValidateResult {
            ok: false,
            items_ok: Some(false),
            ..result()
        };
        let verdict = DatasetVerdict::from_validation(&broken);
        assert!(!verdict.revoked);
        let error = verdict.require_trainable(VERSION).expect_err("invalid");
        assert_eq!(error.code(), "invalid");
        assert!(error.message().starts_with(DATASET_INVALID));
    }

    #[test]
    fn only_train_and_validation_reach_the_trainer() {
        let datasets = Path::new("/lm/p/datasets");
        let dir = datasets.join(VERSION);
        let good = DatasetInputs {
            dataset_version: VERSION.into(),
            manifest_hash: "blake3:00".into(),
            train_items: dir.join("train").join(ITEMS_FILE),
            validation_items: Some(dir.join("validation").join(ITEMS_FILE)),
        };
        assert!(check_inputs(datasets, &good).is_ok());
        let no_validation = DatasetInputs {
            validation_items: None,
            ..good.clone()
        };
        assert!(check_inputs(datasets, &no_validation).is_ok());
        for partition in ["held_out", "test"] {
            let leak = DatasetInputs {
                validation_items: Some(dir.join(partition).join(ITEMS_FILE)),
                ..good.clone()
            };
            assert!(check_inputs(datasets, &leak).is_err(), "{partition}");
            let leak = DatasetInputs {
                train_items: dir.join(partition).join(ITEMS_FILE),
                ..good.clone()
            };
            assert!(check_inputs(datasets, &leak).is_err(), "{partition}");
        }
        let other = DatasetInputs {
            train_items: datasets
                .join("ds_ffffffffffffffffffffffffffffffff")
                .join("train")
                .join(ITEMS_FILE),
            ..good
        };
        assert!(check_inputs(datasets, &other).is_err());
    }

    #[test]
    fn inputs_are_staged_into_the_job_directory() {
        let dir = tempfile::tempdir().expect("dir");
        let dataset = dir.path().join("datasets").join(VERSION);
        for partition in ["train", "validation"] {
            std::fs::create_dir_all(dataset.join(partition)).expect("dirs");
            std::fs::write(
                dataset.join(partition).join(ITEMS_FILE),
                format!("{partition}\n"),
            )
            .expect("items");
        }
        let inputs = DatasetInputs {
            dataset_version: VERSION.into(),
            manifest_hash: "blake3:00".into(),
            train_items: dataset.join("train").join(ITEMS_FILE),
            validation_items: Some(dataset.join("validation").join(ITEMS_FILE)),
        };
        let staging = dir.path().join("job").join("inputs");
        let (staged, bytes) = stage_inputs(&inputs, &staging).expect("staged");
        assert_eq!(staged.train_items, staging.join("train").join(ITEMS_FILE));
        assert_eq!(
            staged.validation_items,
            Some(staging.join("validation").join(ITEMS_FILE))
        );
        assert_eq!(bytes, ("train\n".len() + "validation\n".len()) as u64);
        assert_eq!(
            std::fs::read_to_string(&staged.train_items).expect("read"),
            "train\n"
        );
        assert!(!staged.train_items.starts_with(dir.path().join("datasets")));
        // A copy, never a hard link: the staged file is read-only, the
        // dataset file keeps its own inode and stays writable (P08-C01-N06).
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            let source = std::fs::metadata(&inputs.train_items).expect("source");
            let copy = std::fs::metadata(&staged.train_items).expect("copy");
            assert_ne!(source.ino(), copy.ino(), "the staged file is a copy");
            assert_eq!(source.nlink(), 1, "the dataset file is not linked");
            assert_eq!(copy.permissions().mode() & 0o777, 0o400);
            assert!(!source.permissions().readonly());
        }
        // Staging again (a new attempt) replaces the files.
        stage_inputs(&inputs, &staging).expect("staged again");
        let without = DatasetInputs {
            validation_items: None,
            ..inputs
        };
        assert_eq!(staged_inputs(&without, &staging).validation_items, None);
    }
}

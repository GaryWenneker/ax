//! The evaluation contract (P08.H, plan decision 8).
//!
//! - [`EvaluationSet`]: the items of one P07 dataset's `held_out`
//!   partition, the independent evaluation set. A dataset without held-out
//!   items falls back to `test`, and the set says so
//!   ([`EvaluationSet::fallback`] and a note). Train and validation items
//!   are never evaluated. The set holds the question text the systems are
//!   queried with; it is never serialised.
//! - [`SystemResult`]: one system's status (`measured`, or `not_measured`
//!   with a reason), metrics, item counts, latency and configuration.
//! - [`EvaluationReport`]: the stored result, at
//!   `<learned-memory>/<project>/evaluations/<eval_id>.json`. It holds ids,
//!   hashes, counts, metrics, configuration and the hardware report, and
//!   **never** question or answer text, so it is safe to show any reader of
//!   the project.
//!
//! **Identity.** `eval_id = "evl_" + 32 hex` of a length-prefixed blake3
//! over the project key, the dataset version, the manifest hash, the set
//! partition, the hash of the sorted item ids ([`items_hash`]) and each
//! system's name and configuration (sorted by name). Time, metrics,
//! latency and hardware are left out, so evaluating the same inputs again
//! gives the same id and the newer report replaces the older one
//! atomically (temporary file, flush, rename).

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};

use ax_knowledge::dataset::manifest::{
    is_dataset_version, read_items, read_manifest, MANIFEST_FILE,
};
use ax_knowledge::{AnswerKind, Partition, ReflectionCategory};
use serde::{Deserialize, Serialize};

use super::metrics::{LatencySummary, RetrievalMetrics};
use crate::error::{Result, TrainingError};
use crate::hardware::HardwareReport;
use crate::jobs::store::make_private_dir;

/// Version of the [`EvaluationReport`] document.
pub const EVALUATION_SCHEMA_VERSION: u32 = 1;
/// Prefix of an evaluation id.
pub const EVAL_ID_PREFIX: &str = "evl_";
/// Hex digits of an evaluation id after the prefix.
pub const EVAL_ID_HEX_LEN: usize = 32;
/// The retrieval baseline (the existing ax memory recall).
pub const SYSTEM_RETRIEVAL_BASELINE: &str = "retrieval_baseline";
/// The learned memory model.
pub const SYSTEM_LEARNED: &str = "learned";
/// Why the learned side is not measured in P08.
pub const LEARNED_NOT_MEASURED_REASON: &str = "no capable hardware (OD-26)";
/// The note of a set that fell back to the test partition.
pub const FALLBACK_NOTE: &str =
    "the dataset has no held_out partition; the test partition is evaluated instead";
/// The largest report read back (bytes).
pub(crate) const MAX_DOCUMENT_BYTES: u64 = 4 * 1024 * 1024;
/// The most systems one report may hold.
pub const MAX_SYSTEMS: usize = 16;

fn invalid(message: impl Into<String>) -> TrainingError {
    TrainingError::Invalid(message.into())
}

pub(crate) fn absorb(hasher: &mut blake3::Hasher, field: &[u8]) {
    hasher.update(&(field.len() as u64).to_le_bytes());
    hasher.update(field);
}

/// One item of the evaluation set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvaluationItem {
    pub reflection_id: String,
    pub category: ReflectionCategory,
    pub answer_kind: AnswerKind,
    /// The question the systems are queried with. Never written to a report.
    pub question: String,
    /// Knowledge ids of the evidence, sorted.
    pub evidence_ids: Vec<String>,
}

/// The items of one dataset's evaluation partition, sorted by reflection
/// id. Not serialisable: it holds question text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvaluationSet {
    pub project_key: String,
    pub dataset_version: String,
    /// `blake3:` + hex of the dataset's `manifest.json` bytes.
    pub manifest_hash: String,
    /// `held_out`, or `test` when the dataset has no held-out items.
    pub partition: Partition,
    /// Whether the set fell back to `test`.
    pub fallback: bool,
    /// Fixed notes about the set (never source text).
    pub notes: Vec<String>,
    pub items: Vec<EvaluationItem>,
}

/// The partition to evaluate among `partitions` (those a dataset has
/// items in): `(held_out, false)`, else `(test, true)`, else `None`. Train
/// and validation are never evaluated.
pub fn select_partition(
    partitions: impl IntoIterator<Item = Partition>,
) -> Option<(Partition, bool)> {
    let present: BTreeSet<Partition> = partitions.into_iter().collect();
    if present.contains(&Partition::HeldOut) {
        Some((Partition::HeldOut, false))
    } else if present.contains(&Partition::Test) {
        Some((Partition::Test, true))
    } else {
        None
    }
}

impl EvaluationSet {
    /// The evaluation set of `dataset_version` in `datasets_dir`: reads and
    /// verifies the manifest and the items (`read_manifest`, `read_items`),
    /// hashes `manifest.json`, and takes the held-out items (or the test
    /// items, see [`select_partition`]). `invalid` when the dataset has
    /// neither, or an item has no question; `not_found` when the dataset or
    /// its items (revoked) are gone.
    pub fn from_dataset(datasets_dir: &Path, dataset_version: &str) -> Result<Self> {
        if !is_dataset_version(dataset_version) {
            return Err(invalid("not a dataset version"));
        }
        let manifest = read_manifest(datasets_dir, dataset_version)?;
        let manifest_hash =
            crate::package::checksum_file(&datasets_dir.join(dataset_version).join(MANIFEST_FILE))?
                .digest;
        let (partition, fallback) = select_partition(
            manifest.items.iter().map(|item| item.partition),
        )
        .ok_or_else(|| {
            invalid(format!(
                "dataset {dataset_version} has neither held-out nor test items"
            ))
        })?;
        let mut by_partition = read_items(datasets_dir, &manifest)?;
        let reflections = by_partition.remove(&partition).unwrap_or_default();
        let mut items = Vec::with_capacity(reflections.len());
        for reflection in reflections {
            let question = reflection.question.clone().ok_or_else(|| {
                invalid(format!(
                    "item {} of {dataset_version} has no question",
                    reflection.reflection_id
                ))
            })?;
            let mut evidence_ids = reflection.evidence_ids.clone();
            evidence_ids.sort();
            evidence_ids.dedup();
            items.push(EvaluationItem {
                reflection_id: reflection.reflection_id,
                category: reflection.category,
                answer_kind: reflection.answer_kind,
                question,
                evidence_ids,
            });
        }
        items.sort_by(|a, b| a.reflection_id.cmp(&b.reflection_id));
        Ok(Self {
            project_key: manifest.project_key,
            dataset_version: manifest.dataset_version,
            manifest_hash,
            partition,
            fallback,
            notes: if fallback {
                vec![FALLBACK_NOTE.to_string()]
            } else {
                Vec::new()
            },
            items,
        })
    }

    /// The hash of the set's item ids ([`items_hash`]).
    pub fn items_hash(&self) -> String {
        items_hash(self.items.iter().map(|item| item.reflection_id.as_str()))
    }
}

/// `blake3:` + 64 hex over the sorted, deduplicated reflection ids.
pub fn items_hash<'a>(ids: impl IntoIterator<Item = &'a str>) -> String {
    let sorted: BTreeSet<&str> = ids.into_iter().collect();
    let mut hasher = blake3::Hasher::new();
    absorb(&mut hasher, b"ax-evaluation/items/v1");
    for id in sorted {
        absorb(&mut hasher, id.as_bytes());
    }
    format!("blake3:{}", hasher.finalize().to_hex())
}

/// Whether a system was measured.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SystemStatus {
    Measured,
    NotMeasured { reason: String },
}

impl SystemStatus {
    pub fn is_measured(&self) -> bool {
        matches!(self, SystemStatus::Measured)
    }
}

/// How many items of each kind a system saw.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemCounts {
    /// Every item of the set.
    pub total: u64,
    /// Items with answer kind `answer`.
    pub answer: u64,
    /// Answer items the system could be scored on.
    pub answer_applicable: u64,
    /// Answer items whose evidence the system cannot retrieve (for the
    /// retrieval baseline: evidence with no memory source, such as spec,
    /// plan or code records).
    pub answer_not_applicable: u64,
    /// Items with answer kind `abstain`.
    pub abstain: u64,
    /// Items with answer kind `contradiction`; not scored.
    pub contradiction: u64,
    /// Items in the abstention metrics.
    pub abstention_evaluated: u64,
}

/// One system's result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemResult {
    /// [`SYSTEM_RETRIEVAL_BASELINE`], [`SYSTEM_LEARNED`], ...
    pub system: String,
    pub status: SystemStatus,
    /// Present when measured.
    pub metrics: Option<RetrievalMetrics>,
    pub counts: Option<ItemCounts>,
    pub latency: Option<LatencySummary>,
    /// The recorded configuration; part of the evaluation id.
    pub config: std::collections::BTreeMap<String, String>,
}

impl SystemResult {
    /// A system that was not measured, with `reason`.
    pub fn not_measured(system: &str, reason: &str) -> Self {
        Self {
            system: system.to_string(),
            status: SystemStatus::NotMeasured {
                reason: reason.to_string(),
            },
            metrics: None,
            counts: None,
            latency: None,
            config: Default::default(),
        }
    }

    /// The learned side in P08: not measured under OD-26.
    pub fn learned_not_measured() -> Self {
        let mut result = Self::not_measured(SYSTEM_LEARNED, LEARNED_NOT_MEASURED_REASON);
        result.config.insert("decided_by".into(), "OD-26".into());
        result
    }

    /// Whether the system was measured.
    pub fn is_measured(&self) -> bool {
        self.status.is_measured()
    }

    fn check(&self) -> Result<()> {
        let name_ok = !self.system.is_empty()
            && self.system.len() <= 64
            && self
                .system
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        if !name_ok {
            return Err(invalid("a system name is lowercase letters, digits and _"));
        }
        match &self.status {
            SystemStatus::Measured if self.metrics.is_none() => Err(invalid(format!(
                "system {} is measured but has no metrics",
                self.system
            ))),
            SystemStatus::NotMeasured { reason } if reason.trim().is_empty() => Err(invalid(
                format!("system {} is not measured without a reason", self.system),
            )),
            SystemStatus::NotMeasured { .. } if self.metrics.is_some() => Err(invalid(format!(
                "system {} is not measured but has metrics",
                self.system
            ))),
            _ => Ok(()),
        }
    }
}

/// The stored result of one evaluation. Ids, counts and metrics only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvaluationReport {
    pub schema_version: u32,
    /// See the module documentation.
    pub eval_id: String,
    pub project_key: String,
    pub dataset_version: String,
    pub manifest_hash: String,
    pub set_partition: Partition,
    /// Whether the set fell back to `test`.
    pub set_fallback: bool,
    /// See [`items_hash`].
    pub items_hash: String,
    pub item_count: u64,
    pub systems: Vec<SystemResult>,
    /// ISO-8601; not part of the id.
    pub created_at: String,
    /// Every input that was not deterministic (wall-clock latency, recall
    /// ranking by age, environment overrides), sorted.
    pub nondeterminism: Vec<String>,
    /// Fixed notes about the set.
    pub notes: Vec<String>,
    pub hardware: HardwareReport,
}

/// Whether `text` has the form of an evaluation id. Callers check this
/// before using an id in a path.
pub fn is_eval_id(text: &str) -> bool {
    text.strip_prefix(EVAL_ID_PREFIX).is_some_and(|hex| {
        hex.len() == EVAL_ID_HEX_LEN
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

/// The id of `report` (see the module documentation).
pub fn compute_eval_id(report: &EvaluationReport) -> String {
    let mut hasher = blake3::Hasher::new();
    absorb(&mut hasher, b"ax-evaluation/id/v1");
    absorb(&mut hasher, report.project_key.as_bytes());
    absorb(&mut hasher, report.dataset_version.as_bytes());
    absorb(&mut hasher, report.manifest_hash.as_bytes());
    absorb(&mut hasher, report.set_partition.as_str().as_bytes());
    absorb(&mut hasher, report.items_hash.as_bytes());
    let mut systems: Vec<&SystemResult> = report.systems.iter().collect();
    systems.sort_by(|a, b| a.system.cmp(&b.system));
    for system in systems {
        absorb(&mut hasher, system.system.as_bytes());
        // A BTreeMap of strings serialises in key order; this cannot fail.
        let config = serde_json::to_vec(&system.config).unwrap_or_default();
        absorb(&mut hasher, &config);
    }
    let hex = hasher.finalize().to_hex();
    format!("{EVAL_ID_PREFIX}{}", &hex.as_str()[..EVAL_ID_HEX_LEN])
}

impl EvaluationReport {
    /// The report of `systems` on `set`. Sorts and deduplicates the
    /// nondeterminism notes, computes the id and verifies the result.
    pub fn new(
        set: &EvaluationSet,
        systems: Vec<SystemResult>,
        hardware: HardwareReport,
        nondeterminism: Vec<String>,
        created_at_ms: i64,
    ) -> Result<Self> {
        let mut nondeterminism = nondeterminism;
        nondeterminism.sort();
        nondeterminism.dedup();
        let mut report = Self {
            schema_version: EVALUATION_SCHEMA_VERSION,
            eval_id: String::new(),
            project_key: set.project_key.clone(),
            dataset_version: set.dataset_version.clone(),
            manifest_hash: set.manifest_hash.clone(),
            set_partition: set.partition,
            set_fallback: set.fallback,
            items_hash: set.items_hash(),
            item_count: set.items.len() as u64,
            systems,
            created_at: ax_knowledge::model::iso_from_ms(created_at_ms),
            nondeterminism,
            notes: set.notes.clone(),
            hardware,
        };
        report.eval_id = compute_eval_id(&report);
        report.verify()?;
        Ok(report)
    }

    /// The result of `system`, if the report has one.
    pub fn system(&self, system: &str) -> Option<&SystemResult> {
        self.systems.iter().find(|result| result.system == system)
    }

    /// Check the document on its own: known schema, a well-formed id that
    /// matches the hash, an evaluable partition, unique and consistent
    /// systems.
    pub fn verify(&self) -> Result<()> {
        if self.schema_version != EVALUATION_SCHEMA_VERSION {
            return Err(invalid(format!(
                "evaluation schema {} is not one this build reads ({EVALUATION_SCHEMA_VERSION})",
                self.schema_version
            )));
        }
        if !is_eval_id(&self.eval_id) || compute_eval_id(self) != self.eval_id {
            return Err(invalid("the evaluation id does not match its inputs"));
        }
        if self.project_key.is_empty() || !is_dataset_version(&self.dataset_version) {
            return Err(invalid("an evaluation names its project and dataset"));
        }
        if !self.manifest_hash.starts_with("blake3:") || !self.items_hash.starts_with("blake3:") {
            return Err(invalid("malformed hashes in the evaluation"));
        }
        let expected_fallback = match self.set_partition {
            Partition::HeldOut => false,
            Partition::Test => true,
            _ => {
                return Err(invalid(
                    "only held-out (or, as a fallback, test) items are evaluated",
                ))
            }
        };
        if self.set_fallback != expected_fallback {
            return Err(invalid("the set fallback does not match its partition"));
        }
        if self.systems.is_empty() || self.systems.len() > MAX_SYSTEMS {
            return Err(invalid(format!(
                "an evaluation has 1 to {MAX_SYSTEMS} systems"
            )));
        }
        let mut names = BTreeSet::new();
        for system in &self.systems {
            system.check()?;
            if !names.insert(system.system.as_str()) {
                return Err(invalid(format!("system {} is listed twice", system.system)));
            }
        }
        Ok(())
    }
}

/// Create `dir/file_name` with `value` as pretty JSON, atomically: a
/// private temporary file beside it (0600), flushed, then renamed over the
/// target. Returns the path.
pub(crate) fn write_json_atomic<T: Serialize>(
    dir: &Path,
    file_name: &str,
    value: &T,
) -> Result<PathBuf> {
    make_private_dir(dir)?;
    let target = dir.join(file_name);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    let temp = dir.join(format!(".{file_name}.tmp-{}-{nanos}", std::process::id()));
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    let written = (|| -> Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(error) = written {
        let _ = std::fs::remove_file(&temp);
        return Err(error);
    }
    if let Err(error) = std::fs::rename(&temp, &target) {
        let _ = std::fs::remove_file(&temp);
        return Err(error.into());
    }
    #[cfg(unix)]
    {
        if let Ok(handle) = std::fs::File::open(dir) {
            let _ = handle.sync_all();
        }
    }
    Ok(target)
}

/// The bytes of `path`, at most [`MAX_DOCUMENT_BYTES`]; `None` when it
/// does not exist.
pub(crate) fn read_document(path: &Path) -> Result<Option<Vec<u8>>> {
    use std::io::Read;
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut bytes = Vec::new();
    file.take(MAX_DOCUMENT_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_DOCUMENT_BYTES {
        return Err(invalid("the evaluation document is too large"));
    }
    Ok(Some(bytes))
}

/// Write `report` as `evaluations_dir/<eval_id>.json` after
/// [`EvaluationReport::verify`], replacing an earlier report of the same
/// inputs. Returns the path.
pub fn write_report(evaluations_dir: &Path, report: &EvaluationReport) -> Result<PathBuf> {
    report.verify()?;
    write_json_atomic(evaluations_dir, &format!("{}.json", report.eval_id), report)
}

/// Read and verify the report `eval_id`. `not_found` when there is none.
pub fn read_report(evaluations_dir: &Path, eval_id: &str) -> Result<EvaluationReport> {
    if !is_eval_id(eval_id) {
        return Err(invalid("not an evaluation id"));
    }
    let Some(bytes) = read_document(&evaluations_dir.join(format!("{eval_id}.json")))? else {
        return Err(TrainingError::NotFound(format!("no evaluation {eval_id}")));
    };
    let report: EvaluationReport = serde_json::from_slice(&bytes)
        .map_err(|_| invalid(format!("the evaluation {eval_id} is malformed")))?;
    if report.eval_id != eval_id {
        return Err(invalid(format!(
            "the file of {eval_id} names another evaluation"
        )));
    }
    report.verify()?;
    Ok(report)
}

/// The ids of every stored report, sorted. Empty when the directory does
/// not exist.
pub fn list_reports(evaluations_dir: &Path) -> Result<Vec<String>> {
    let entries = match std::fs::read_dir(evaluations_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut out = Vec::new();
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(id) = name.strip_suffix(".json") {
            if is_eval_id(id) && entry.file_type()?.is_file() {
                out.push(id.to_string());
            }
        }
    }
    out.sort();
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::evaluation::metrics::{
        compute_retrieval_metrics, summarise_latency, BootstrapConfig, RankingOutcome,
    };

    pub(crate) fn hardware() -> HardwareReport {
        HardwareReport {
            os: "linux".into(),
            arch: "x86_64".into(),
            cpu_cores: 4,
            total_memory_mb: Some(15_000),
            apple_silicon: false,
            unified_memory_mb: None,
            nvidia_smi_found: false,
            nvidia_gpus: Vec::new(),
            notes: Vec::new(),
        }
    }

    pub(crate) const QUESTIONS: [&str; 3] = [
        "Which storage engine does the orchestrator persist jobs in?",
        "What is the zebra quartz protocol of the vault?",
        "Do the two sources agree on the retry budget?",
    ];

    pub(crate) fn item(
        id: &str,
        category: ReflectionCategory,
        question: &str,
        evidence: &[&str],
    ) -> EvaluationItem {
        EvaluationItem {
            reflection_id: id.to_string(),
            category,
            answer_kind: category.answer_kind(),
            question: question.to_string(),
            evidence_ids: evidence.iter().map(|id| id.to_string()).collect(),
        }
    }

    pub(crate) fn set() -> EvaluationSet {
        EvaluationSet {
            project_key: "project-key".into(),
            dataset_version: format!("ds_{}", "a".repeat(32)),
            manifest_hash: format!("blake3:{}", "b".repeat(64)),
            partition: Partition::HeldOut,
            fallback: false,
            notes: Vec::new(),
            items: vec![
                item(
                    "ref_1",
                    ReflectionCategory::Factual,
                    QUESTIONS[0],
                    &["knw_a"],
                ),
                item(
                    "ref_2",
                    ReflectionCategory::InsufficientInformation,
                    QUESTIONS[1],
                    &["knw_b"],
                ),
                item(
                    "ref_3",
                    ReflectionCategory::Contradiction,
                    QUESTIONS[2],
                    &["knw_c", "knw_d"],
                ),
            ],
        }
    }

    fn measured() -> SystemResult {
        let ranking = [RankingOutcome {
            first_relevant_rank: Some(2),
            evidence_with_source: 1,
            evidence_covered: 1,
        }];
        let mut config = std::collections::BTreeMap::new();
        config.insert("depth".into(), "10".into());
        SystemResult {
            system: SYSTEM_RETRIEVAL_BASELINE.into(),
            status: SystemStatus::Measured,
            metrics: Some(compute_retrieval_metrics(
                &ranking,
                &[],
                BootstrapConfig::default(),
            )),
            counts: Some(ItemCounts::default()),
            latency: Some(summarise_latency(&[1.5])),
            config,
        }
    }

    fn report() -> EvaluationReport {
        EvaluationReport::new(
            &set(),
            vec![measured(), SystemResult::learned_not_measured()],
            hardware(),
            vec!["latency".into(), "latency".into()],
            1_700_000_000_000,
        )
        .expect("report")
    }

    #[test]
    fn partition_selection_prefers_held_out_and_never_trains() {
        use Partition::*;
        assert_eq!(
            select_partition([Train, Test, HeldOut]),
            Some((HeldOut, false))
        );
        assert_eq!(
            select_partition([Train, Validation, Test]),
            Some((Test, true))
        );
        assert_eq!(select_partition([Train, Validation]), None);
        assert_eq!(select_partition(Vec::<Partition>::new()), None);
    }

    #[test]
    fn a_report_never_contains_question_text() {
        let report = report();
        let text = serde_json::to_string_pretty(&report).expect("json");
        for question in QUESTIONS {
            assert!(!text.contains(question), "question leaked: {question}");
        }
        for word in ["orchestrator", "zebra", "retry budget"] {
            assert!(!text.contains(word), "question words leaked: {word}");
        }
        assert!(text.contains(&report.eval_id));
    }

    #[test]
    fn the_eval_id_is_stable_and_excludes_time_metrics_and_hardware() {
        let first = report();
        assert!(is_eval_id(&first.eval_id));
        assert_eq!(first.nondeterminism, vec!["latency".to_string()]);
        let mut other_hardware = hardware();
        other_hardware.cpu_cores = 64;
        let mut different_metrics = measured();
        different_metrics.latency = Some(summarise_latency(&[99.0]));
        let later = EvaluationReport::new(
            &set(),
            vec![SystemResult::learned_not_measured(), different_metrics],
            other_hardware,
            Vec::new(),
            1_800_000_000_000,
        )
        .expect("later");
        assert_eq!(
            first.eval_id, later.eval_id,
            "order, time, latency, hardware"
        );

        let mut reconfigured = measured();
        reconfigured.config.insert("depth".into(), "20".into());
        let changed = EvaluationReport::new(
            &set(),
            vec![reconfigured, SystemResult::learned_not_measured()],
            hardware(),
            Vec::new(),
            1_700_000_000_000,
        )
        .expect("changed");
        assert_ne!(first.eval_id, changed.eval_id, "configuration is an input");

        let mut fewer = set();
        fewer.items.pop();
        let smaller = EvaluationReport::new(
            &fewer,
            vec![measured(), SystemResult::learned_not_measured()],
            hardware(),
            Vec::new(),
            1_700_000_000_000,
        )
        .expect("smaller");
        assert_ne!(first.eval_id, smaller.eval_id, "the items are an input");
    }

    #[test]
    fn verify_refuses_inconsistent_reports() {
        let mut tampered = report();
        tampered.dataset_version = format!("ds_{}", "c".repeat(32));
        assert_eq!(tampered.verify().unwrap_err().code(), "invalid");

        let mut no_metrics = measured();
        no_metrics.metrics = None;
        assert!(EvaluationReport::new(&set(), vec![no_metrics], hardware(), vec![], 0).is_err());

        let twice = vec![measured(), measured()];
        assert!(EvaluationReport::new(&set(), twice, hardware(), vec![], 0).is_err());

        let mut train = set();
        train.partition = Partition::Train;
        assert!(EvaluationReport::new(&train, vec![measured()], hardware(), vec![], 0).is_err());

        let mut fallback = set();
        fallback.partition = Partition::Test;
        assert!(
            EvaluationReport::new(&fallback, vec![measured()], hardware(), vec![], 0).is_err(),
            "a test set must be flagged as a fallback"
        );
        fallback.fallback = true;
        assert!(EvaluationReport::new(&fallback, vec![measured()], hardware(), vec![], 0).is_ok());
    }

    #[test]
    fn reports_round_trip_atomically() {
        let dir = tempfile::tempdir().expect("tempdir");
        let evaluations = dir.path().join("evaluations");
        let report = report();
        let path = write_report(&evaluations, &report).expect("write");
        assert_eq!(path, evaluations.join(format!("{}.json", report.eval_id)));
        assert_eq!(
            read_report(&evaluations, &report.eval_id).expect("read"),
            report
        );
        // A second write of the same inputs replaces the first.
        write_report(&evaluations, &report).expect("rewrite");
        assert_eq!(
            list_reports(&evaluations).expect("list"),
            vec![report.eval_id.clone()]
        );
        let leftovers = std::fs::read_dir(&evaluations)
            .expect("dir")
            .filter(|entry| {
                entry
                    .as_ref()
                    .map(|entry| entry.file_name().to_string_lossy().starts_with('.'))
                    .unwrap_or(false)
            })
            .count();
        assert_eq!(leftovers, 0, "no temporary files are left");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).expect("meta").permissions().mode();
            assert_eq!(mode & 0o077, 0, "{mode:o}");
        }
        assert_eq!(
            read_report(&evaluations, &format!("evl_{}", "0".repeat(32)))
                .unwrap_err()
                .code(),
            "not_found"
        );
        assert_eq!(
            read_report(&evaluations, "../x").unwrap_err().code(),
            "invalid"
        );
        assert!(list_reports(&dir.path().join("missing"))
            .expect("empty")
            .is_empty());
    }
}

//! The run-time gate and the store limits (decisions 1 and 2, ADR-007).
//!
//! **Gate.** Learned memory is on only when the `memoryProviders` layer is
//! enabled and `memoryProviders.providers.learned` is true, read through
//! `ax_memory::provider::load_config`: the machine (`~/.ax/config.json`)
//! decides, the project (`<root>/ax.json`) may only restrict, and an
//! unusable file fails closed. Both default to off, so a fresh install has
//! learned memory off. When it is off only `status` may run; every other
//! action is refused with `prohibited`.
//!
//! **Limits.** Under the `learnedMemory.knowledge` key of the same two
//! files (camelCase, ADR-007). The machine sets them; the project may only
//! lower them. Unknown keys are ignored; a value of the wrong type or out of
//! range keeps the previous value and adds a warning.
//!
//! | Key | Default | Meaning |
//! |---|---|---|
//! | `maxRecords` | 100 000 | Live (not invalidated) records in one project's store; a write that would add more is refused with `quota`. |
//! | `maxDatabaseBytes` | 268 435 456 (256 MiB) | Pages in use in `knowledge.db`; at or above it every write batch is refused with `quota`. |
//! | `invalidatedRetentionDays` | 90 | Invalidated records (already without text) unchanged for longer than this are purged with their lineage at the start and end of every run; their older events are trimmed. Quarantined records are kept while their source exists. |
//! | `batchSize` | 200 | Source rows per transaction during a run. |
//!
//! The values are starting points (spec §6.2) to validate against real use.
//!
//! **Replica lease (P14 decision 5).** `learnedMemory.replication.leaseDays`
//! (default 30, 0 to 3650): the machine sets it, the project may only
//! shorten it; see [`ReplicationLimits`].

use std::path::{Path, PathBuf};

use ax_memory::provider::{load_config, ProviderKind};
use serde_json::{Map, Value};

use crate::error::{KnowledgeError, Result};

/// The top-level key of the limits.
pub const LIMITS_KEY: &str = "learnedMemory";

/// Default `maxRecords`.
pub const DEFAULT_MAX_RECORDS: u64 = 100_000;
/// Default `maxDatabaseBytes` (256 MiB).
pub const DEFAULT_MAX_DATABASE_BYTES: u64 = 256 * 1024 * 1024;
/// Default `invalidatedRetentionDays`.
pub const DEFAULT_INVALIDATED_RETENTION_DAYS: u64 = 90;
/// Default `batchSize`.
pub const DEFAULT_BATCH_SIZE: u64 = 200;

/// The machine's config file: `<home>/.ax/config.json`
/// (`ax_utils::paths::home_dir`, so `AX_HOME_DIR` redirects it in tests).
pub fn machine_config_path() -> Option<PathBuf> {
    ax_utils::paths::home_dir().map(|home| home.join(".ax").join("config.json"))
}

/// Whether learned memory may run for the project at `root`, and what was
/// ignored on the way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gate {
    pub enabled: bool,
    pub warnings: Vec<String>,
}

impl Gate {
    /// `Ok` when on, `prohibited` otherwise.
    pub fn require(&self) -> Result<()> {
        if self.enabled {
            Ok(())
        } else {
            Err(KnowledgeError::Prohibited(
                "learned memory is off: enable memoryProviders and memoryProviders.providers.learned in ~/.ax/config.json".into(),
            ))
        }
    }
}

/// The gate from explicit files (`machine` is the machine config file, if
/// any). Reads only; never fails: a broken file means off plus a warning.
pub fn gate_with(machine: Option<&Path>, root: &Path) -> Gate {
    let loaded = load_config(machine, root);
    Gate {
        enabled: loaded.config.kind_enabled(ProviderKind::Learned),
        warnings: loaded.warnings,
    }
}

/// The gate for `root` with the machine file at [`machine_config_path`].
pub fn gate(root: &Path) -> Gate {
    let machine = machine_config_path();
    gate_with(machine.as_deref(), root)
}

/// Whether learned memory is enabled for `root`. Off by default.
pub fn enabled(root: &Path) -> Result<bool> {
    Ok(gate(root).enabled)
}

/// Quotas and retention of one project's store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoreLimits {
    pub max_records: u64,
    pub max_database_bytes: u64,
    pub invalidated_retention_days: u64,
    pub batch_size: u64,
}

impl Default for StoreLimits {
    fn default() -> Self {
        Self {
            max_records: DEFAULT_MAX_RECORDS,
            max_database_bytes: DEFAULT_MAX_DATABASE_BYTES,
            invalidated_retention_days: DEFAULT_INVALIDATED_RETENTION_DAYS,
            batch_size: DEFAULT_BATCH_SIZE,
        }
    }
}

impl StoreLimits {
    /// The retention window in milliseconds.
    pub fn retention_ms(&self) -> i64 {
        let days = i64::try_from(self.invalidated_retention_days).unwrap_or(i64::MAX);
        days.saturating_mul(86_400_000)
    }
}

/// Limits and what was ignored on the way.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LoadedLimits {
    pub limits: StoreLimits,
    pub warnings: Vec<String>,
}

const RANGES: [(&str, u64, u64); 4] = [
    ("maxRecords", 1, 10_000_000),
    ("maxDatabaseBytes", 1024 * 1024, 64 * 1024 * 1024 * 1024),
    ("invalidatedRetentionDays", 0, 3650),
    ("batchSize", 1, 10_000),
];

fn slot<'a>(limits: &'a mut StoreLimits, key: &str) -> Option<&'a mut u64> {
    match key {
        "maxRecords" => Some(&mut limits.max_records),
        "maxDatabaseBytes" => Some(&mut limits.max_database_bytes),
        "invalidatedRetentionDays" => Some(&mut limits.invalidated_retention_days),
        "batchSize" => Some(&mut limits.batch_size),
        _ => None,
    }
}

fn knowledge_object<'a>(
    value: &'a Value,
    label: &str,
    warnings: &mut Vec<String>,
) -> Option<&'a Map<String, Value>> {
    let knowledge = value.get(LIMITS_KEY)?.get("knowledge")?;
    match knowledge.as_object() {
        Some(object) => Some(object),
        None => {
            warnings.push(format!(
                "{label}: {LIMITS_KEY}.knowledge is not an object; ignored"
            ));
            None
        }
    }
}

fn apply_limits(
    limits: &mut StoreLimits,
    object: &Map<String, Value>,
    label: &str,
    project: bool,
    warnings: &mut Vec<String>,
) {
    for (key, low, high) in RANGES {
        let Some(value) = object.get(key) else {
            continue;
        };
        let Some(number) = value.as_u64().filter(|n| (low..=high).contains(n)) else {
            warnings.push(format!(
                "{label}: {LIMITS_KEY}.knowledge.{key} must be an integer from {low} to {high}; ignored"
            ));
            continue;
        };
        let Some(current) = slot(limits, key) else {
            continue;
        };
        if project && number > *current {
            warnings.push(format!(
                "{label}: {LIMITS_KEY}.knowledge.{key} would widen what the machine allows; ignored"
            ));
        } else {
            *current = number;
        }
    }
}

/// Combine the machine's and the project's whole config documents. Pure.
pub fn resolve_limits(machine: Option<&Value>, project: Option<&Value>) -> LoadedLimits {
    let mut loaded = LoadedLimits::default();
    if let Some(object) =
        machine.and_then(|value| knowledge_object(value, "config.json", &mut loaded.warnings))
    {
        apply_limits(
            &mut loaded.limits,
            object,
            "config.json",
            false,
            &mut loaded.warnings,
        );
    }
    if let Some(object) =
        project.and_then(|value| knowledge_object(value, "ax.json", &mut loaded.warnings))
    {
        apply_limits(
            &mut loaded.limits,
            object,
            "ax.json",
            true,
            &mut loaded.warnings,
        );
    }
    loaded
}

fn read_document(path: &Path, label: &str, warnings: &mut Vec<String>) -> Option<Value> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(_) => {
            warnings.push(format!("{label}: could not be read; default limits"));
            return None;
        }
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(value) if value.is_object() => Some(value),
        _ => {
            warnings.push(format!("{label}: is not a JSON object; default limits"));
            None
        }
    }
}

/// Read the limits from `machine` and `<root>/ax.json`. Reads only. A file
/// that cannot be used is skipped with a warning, so an unusable project
/// file leaves the machine limits in force. Limits only bound resource use;
/// the security gate is [`gate`], which fails closed.
pub fn load_limits(machine: Option<&Path>, root: &Path) -> LoadedLimits {
    let mut warnings = Vec::new();
    let machine_value = machine.and_then(|path| read_document(path, "config.json", &mut warnings));
    let project_value = read_document(&root.join("ax.json"), "ax.json", &mut warnings);
    let mut loaded = resolve_limits(machine_value.as_ref(), project_value.as_ref());
    warnings.append(&mut loaded.warnings);
    loaded.warnings = warnings;
    loaded
}

// ---- replication lease (P14 decision 5) ----
//
// Under `learnedMemory.replication` of the same two files (camelCase).
//
// | Key | Default | Meaning |
// |---|---|---|
// | `leaseDays` | 30 | Days after this node's last successful sync with its primary during which replica-origin sources (replicated memories) still count in learned memory. After it, or at once when the primary refused this node, the next run invalidates what they supported (`source_revoked`). 0 to 3650; 0 means replica-origin sources never count. |
//
// The machine sets it; the project may only shorten it (ADR-007). A value
// of the wrong type or out of range is ignored with a warning. Learned
// memory only: ordinary replicated memories, graphs and logs are not
// affected.

/// Default `leaseDays`.
pub const DEFAULT_LEASE_DAYS: u64 = 30;
/// Largest accepted `leaseDays` (ten years).
pub const MAX_LEASE_DAYS: u64 = 3650;

/// The replica lease of learned memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplicationLimits {
    pub lease_days: u64,
}

impl Default for ReplicationLimits {
    fn default() -> Self {
        Self {
            lease_days: DEFAULT_LEASE_DAYS,
        }
    }
}

impl ReplicationLimits {
    /// The lease in milliseconds.
    pub fn lease_ms(&self) -> i64 {
        let days = i64::try_from(self.lease_days).unwrap_or(i64::MAX);
        days.saturating_mul(ax_db::replication_binding::DAY_MS)
    }
}

/// Replication limits and what was ignored on the way.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LoadedReplicationLimits {
    pub limits: ReplicationLimits,
    pub warnings: Vec<String>,
}

fn apply_replication_limits(
    limits: &mut ReplicationLimits,
    value: &Value,
    label: &str,
    project: bool,
    warnings: &mut Vec<String>,
) {
    let Some(replication) = value.get(LIMITS_KEY).and_then(|v| v.get("replication")) else {
        return;
    };
    let Some(object) = replication.as_object() else {
        warnings.push(format!(
            "{label}: {LIMITS_KEY}.replication is not an object; ignored"
        ));
        return;
    };
    let Some(value) = object.get("leaseDays") else {
        return;
    };
    let Some(days) = value.as_u64().filter(|days| *days <= MAX_LEASE_DAYS) else {
        warnings.push(format!(
            "{label}: {LIMITS_KEY}.replication.leaseDays must be an integer from 0 to {MAX_LEASE_DAYS}; ignored"
        ));
        return;
    };
    if project && days > limits.lease_days {
        warnings.push(format!(
            "{label}: {LIMITS_KEY}.replication.leaseDays would lengthen the machine's lease; ignored"
        ));
    } else {
        limits.lease_days = days;
    }
}

/// Combine the machine's and the project's whole config documents into the
/// replication lease. Pure. The project may only shorten it.
pub fn resolve_replication_limits(
    machine: Option<&Value>,
    project: Option<&Value>,
) -> LoadedReplicationLimits {
    let mut loaded = LoadedReplicationLimits::default();
    if let Some(value) = machine {
        apply_replication_limits(
            &mut loaded.limits,
            value,
            "config.json",
            false,
            &mut loaded.warnings,
        );
    }
    if let Some(value) = project {
        apply_replication_limits(
            &mut loaded.limits,
            value,
            "ax.json",
            true,
            &mut loaded.warnings,
        );
    }
    loaded
}

/// Read the replication lease from `machine` and `<root>/ax.json`. Reads
/// only; an unusable file is skipped with a warning, so an unusable project
/// file leaves the machine's lease in force.
pub fn load_replication_limits(machine: Option<&Path>, root: &Path) -> LoadedReplicationLimits {
    let mut warnings = Vec::new();
    let machine_value = machine.and_then(|path| read_document(path, "config.json", &mut warnings));
    let project_value = read_document(&root.join("ax.json"), "ax.json", &mut warnings);
    let mut loaded = resolve_replication_limits(machine_value.as_ref(), project_value.as_ref());
    warnings.append(&mut loaded.warnings);
    loaded.warnings = warnings;
    loaded
}

// ---- dataset limits (P07) ----
//
// Under `learnedMemory.dataset` of the same two files (camelCase). Unknown
// keys are ignored; a value of the wrong type or out of range keeps the
// previous value and adds a warning.
//
// | Key | Default | Meaning |
// |---|---|---|
// | `trainPercent` | 80 | Share of leakage groups in the train partition. |
// | `validationPercent` | 10 | Share in the validation partition. |
// | `testPercent` | 10 | Share in the test partition. The three must sum to 100, or all three keep their defaults with a warning. |
// | `heldOutPercent` | 10 | Share of groups set aside first for the independent held-out evaluation set (1 to 50), which has its own seed; the rest is split by the three shares above. 0 is out of range (ignored with a warning): every dataset has a held-out partition. A build given 0 through the API builds none and warns. |
// | `maxReflectionsPerBuild` | 50 000 | Accepted reflections one build keeps. A build with more is not refused: it keeps the lowest ids, reports the cut as `capped` next to the cap in its quality report, and returns a warning. The project may only lower it. |
//
// The split shares do not widen access, so either file may set them (the
// project's value wins). The values are starting points to validate
// against real use.

/// Default `trainPercent`.
pub const DEFAULT_TRAIN_PERCENT: u64 = 80;
/// Default `validationPercent`.
pub const DEFAULT_VALIDATION_PERCENT: u64 = 10;
/// Default `testPercent`.
pub const DEFAULT_TEST_PERCENT: u64 = 10;
/// Default `heldOutPercent`.
pub const DEFAULT_HELD_OUT_PERCENT: u64 = 10;
/// Default `maxReflectionsPerBuild`.
pub const DEFAULT_MAX_REFLECTIONS_PER_BUILD: u64 = 50_000;

/// How a dataset build splits and how much it may generate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DatasetLimits {
    pub train_percent: u64,
    pub validation_percent: u64,
    pub test_percent: u64,
    pub held_out_percent: u64,
    pub max_reflections_per_build: u64,
}

impl Default for DatasetLimits {
    fn default() -> Self {
        Self {
            train_percent: DEFAULT_TRAIN_PERCENT,
            validation_percent: DEFAULT_VALIDATION_PERCENT,
            test_percent: DEFAULT_TEST_PERCENT,
            held_out_percent: DEFAULT_HELD_OUT_PERCENT,
            max_reflections_per_build: DEFAULT_MAX_REFLECTIONS_PER_BUILD,
        }
    }
}

/// Dataset limits and what was ignored on the way.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LoadedDatasetLimits {
    pub limits: DatasetLimits,
    pub warnings: Vec<String>,
}

/// `(key, low, high, project may only lower)`.
const DATASET_RANGES: [(&str, u64, u64, bool); 5] = [
    ("trainPercent", 0, 100, false),
    ("validationPercent", 0, 100, false),
    ("testPercent", 0, 100, false),
    ("heldOutPercent", 1, 50, false),
    ("maxReflectionsPerBuild", 1, 10_000_000, true),
];

fn dataset_slot<'a>(limits: &'a mut DatasetLimits, key: &str) -> Option<&'a mut u64> {
    match key {
        "trainPercent" => Some(&mut limits.train_percent),
        "validationPercent" => Some(&mut limits.validation_percent),
        "testPercent" => Some(&mut limits.test_percent),
        "heldOutPercent" => Some(&mut limits.held_out_percent),
        "maxReflectionsPerBuild" => Some(&mut limits.max_reflections_per_build),
        _ => None,
    }
}

fn dataset_object<'a>(
    value: &'a Value,
    label: &str,
    warnings: &mut Vec<String>,
) -> Option<&'a Map<String, Value>> {
    let dataset = value.get(LIMITS_KEY)?.get("dataset")?;
    match dataset.as_object() {
        Some(object) => Some(object),
        None => {
            warnings.push(format!(
                "{label}: {LIMITS_KEY}.dataset is not an object; ignored"
            ));
            None
        }
    }
}

fn apply_dataset_limits(
    limits: &mut DatasetLimits,
    object: &Map<String, Value>,
    label: &str,
    project: bool,
    warnings: &mut Vec<String>,
) {
    for (key, low, high, lower_only) in DATASET_RANGES {
        let Some(value) = object.get(key) else {
            continue;
        };
        let Some(number) = value.as_u64().filter(|n| (low..=high).contains(n)) else {
            warnings.push(format!(
                "{label}: {LIMITS_KEY}.dataset.{key} must be an integer from {low} to {high}; ignored"
            ));
            continue;
        };
        let Some(current) = dataset_slot(limits, key) else {
            continue;
        };
        if project && lower_only && number > *current {
            warnings.push(format!(
                "{label}: {LIMITS_KEY}.dataset.{key} would widen what the machine allows; ignored"
            ));
        } else {
            *current = number;
        }
    }
}

/// Combine the machine's and the project's whole config documents into
/// dataset limits. Pure. When the three partition shares do not sum to 100
/// they all fall back to their defaults with a warning.
pub fn resolve_dataset_limits(
    machine: Option<&Value>,
    project: Option<&Value>,
) -> LoadedDatasetLimits {
    let mut loaded = LoadedDatasetLimits::default();
    if let Some(object) =
        machine.and_then(|value| dataset_object(value, "config.json", &mut loaded.warnings))
    {
        apply_dataset_limits(
            &mut loaded.limits,
            object,
            "config.json",
            false,
            &mut loaded.warnings,
        );
    }
    if let Some(object) =
        project.and_then(|value| dataset_object(value, "ax.json", &mut loaded.warnings))
    {
        apply_dataset_limits(
            &mut loaded.limits,
            object,
            "ax.json",
            true,
            &mut loaded.warnings,
        );
    }
    let limits = &mut loaded.limits;
    let sum = limits.train_percent + limits.validation_percent + limits.test_percent;
    if sum != 100 {
        loaded.warnings.push(format!(
            "{LIMITS_KEY}.dataset: trainPercent, validationPercent and testPercent sum to {sum}, not 100; defaults used"
        ));
        limits.train_percent = DEFAULT_TRAIN_PERCENT;
        limits.validation_percent = DEFAULT_VALIDATION_PERCENT;
        limits.test_percent = DEFAULT_TEST_PERCENT;
    }
    loaded
}

/// Read the dataset limits from `machine` and `<root>/ax.json`. Reads
/// only; an unusable file is skipped with a warning.
pub fn load_dataset_limits(machine: Option<&Path>, root: &Path) -> LoadedDatasetLimits {
    let mut warnings = Vec::new();
    let machine_value = machine.and_then(|path| read_document(path, "config.json", &mut warnings));
    let project_value = read_document(&root.join("ax.json"), "ax.json", &mut warnings);
    let mut loaded = resolve_dataset_limits(machine_value.as_ref(), project_value.as_ref());
    warnings.append(&mut loaded.warnings);
    loaded.warnings = warnings;
    loaded
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn dataset_limits_default_and_resolve() {
        let loaded = resolve_dataset_limits(None, None);
        assert_eq!(loaded.limits, DatasetLimits::default());
        assert_eq!(
            (
                loaded.limits.train_percent,
                loaded.limits.validation_percent,
                loaded.limits.test_percent
            ),
            (80, 10, 10)
        );
        assert!(loaded.warnings.is_empty());

        let machine = json!({ "learnedMemory": { "dataset": {
            "maxReflectionsPerBuild": 1000, "heldOutPercent": 20
        } } });
        let project = json!({ "learnedMemory": { "dataset": {
            "maxReflectionsPerBuild": 5000, "trainPercent": 70, "validationPercent": 15,
            "testPercent": 15, "heldOutPercent": 60
        } } });
        let loaded = resolve_dataset_limits(Some(&machine), Some(&project));
        assert_eq!(loaded.limits.max_reflections_per_build, 1000);
        assert_eq!(loaded.limits.train_percent, 70);
        assert_eq!(loaded.limits.test_percent, 15);
        assert_eq!(loaded.limits.held_out_percent, 20);
        assert_eq!(loaded.warnings.len(), 2, "{:?}", loaded.warnings);

        // P07-R06-F18: a dataset always has a held-out partition.
        let no_held_out = json!({ "learnedMemory": { "dataset": { "heldOutPercent": 0 } } });
        let loaded = resolve_dataset_limits(Some(&no_held_out), None);
        assert_eq!(loaded.limits.held_out_percent, DEFAULT_HELD_OUT_PERCENT);
        assert_eq!(loaded.warnings.len(), 1, "{:?}", loaded.warnings);

        let bad_sum = json!({ "learnedMemory": { "dataset": { "trainPercent": 50 } } });
        let loaded = resolve_dataset_limits(Some(&bad_sum), None);
        assert_eq!(loaded.limits, DatasetLimits::default());
        assert_eq!(loaded.warnings.len(), 1);
    }

    fn write(path: &Path, value: &Value) {
        std::fs::write(path, serde_json::to_vec(value).expect("json")).expect("write");
    }

    #[test]
    fn off_by_default() {
        let dir = tempfile::tempdir().expect("tempdir");
        let gate = gate_with(None, dir.path());
        assert!(!gate.enabled);
        assert_eq!(gate.require().expect_err("off").code(), "prohibited");
        let missing = dir.path().join("missing.json");
        assert!(!gate_with(Some(missing.as_path()), dir.path()).enabled);
    }

    #[test]
    fn the_machine_decides_and_the_project_restricts() {
        let dir = tempfile::tempdir().expect("tempdir");
        let machine = dir.path().join("config.json");
        let root = dir.path().join("project");
        std::fs::create_dir_all(&root).expect("root");

        // The layer alone is not enough; learned must be switched on too.
        write(&machine, &json!({ "memoryProviders": { "enabled": true } }));
        assert!(!gate_with(Some(machine.as_path()), &root).enabled);

        write(
            &machine,
            &json!({ "memoryProviders": { "enabled": true, "providers": { "learned": true } } }),
        );
        assert!(gate_with(Some(machine.as_path()), &root).enabled);
        assert!(gate_with(Some(machine.as_path()), &root).require().is_ok());

        // The project may switch it off ...
        write(
            &root.join("ax.json"),
            &json!({ "memoryProviders": { "providers": { "learned": false } } }),
        );
        assert!(!gate_with(Some(machine.as_path()), &root).enabled);

        // ... but never on when the machine has it off.
        write(&machine, &json!({ "memoryProviders": { "enabled": true } }));
        write(
            &root.join("ax.json"),
            &json!({ "memoryProviders": { "providers": { "learned": true } } }),
        );
        let gate = gate_with(Some(machine.as_path()), &root);
        assert!(!gate.enabled);
        assert!(!gate.warnings.is_empty());
    }

    #[test]
    fn a_broken_project_file_fails_closed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let machine = dir.path().join("config.json");
        write(
            &machine,
            &json!({ "memoryProviders": { "enabled": true, "providers": { "learned": true } } }),
        );
        std::fs::write(dir.path().join("ax.json"), b"{ not json").expect("write");
        let gate = gate_with(Some(machine.as_path()), dir.path());
        assert!(!gate.enabled);
        assert!(!gate.warnings.is_empty());
    }

    #[test]
    fn limits_default_and_project_only_lowers() {
        let loaded = resolve_limits(None, None);
        assert_eq!(loaded.limits, StoreLimits::default());
        assert!(loaded.warnings.is_empty());

        let machine = json!({ "learnedMemory": { "knowledge": {
            "maxRecords": 500, "batchSize": 50, "somethingNew": 1
        } } });
        let project = json!({ "learnedMemory": { "knowledge": {
            "maxRecords": 100, "batchSize": 80, "invalidatedRetentionDays": "x"
        } } });
        let loaded = resolve_limits(Some(&machine), Some(&project));
        assert_eq!(loaded.limits.max_records, 100);
        assert_eq!(loaded.limits.batch_size, 50);
        assert_eq!(
            loaded.limits.invalidated_retention_days,
            DEFAULT_INVALIDATED_RETENTION_DAYS
        );
        assert_eq!(loaded.warnings.len(), 2, "{:?}", loaded.warnings);
        assert_eq!(StoreLimits::default().retention_ms(), 90 * 86_400_000);
    }

    /// P14 decision 5 (ADR-007): the machine sets the lease, the project may
    /// only shorten it, and bad values keep the previous one.
    #[test]
    fn project_may_only_shorten_the_lease() {
        let loaded = resolve_replication_limits(None, None);
        assert_eq!(loaded.limits.lease_days, DEFAULT_LEASE_DAYS);
        assert_eq!(loaded.limits.lease_ms(), 30 * 86_400_000);
        assert!(loaded.warnings.is_empty());

        let machine = json!({ "learnedMemory": { "replication": { "leaseDays": 10 } } });
        let longer = json!({ "learnedMemory": { "replication": { "leaseDays": 60 } } });
        let loaded = resolve_replication_limits(Some(&machine), Some(&longer));
        assert_eq!(loaded.limits.lease_days, 10);
        assert_eq!(loaded.warnings.len(), 1, "{:?}", loaded.warnings);

        let shorter = json!({ "learnedMemory": { "replication": { "leaseDays": 3 } } });
        let loaded = resolve_replication_limits(Some(&machine), Some(&shorter));
        assert_eq!(loaded.limits.lease_days, 3);
        assert!(loaded.warnings.is_empty());

        // Without a machine value the project may still shorten the default.
        let loaded = resolve_replication_limits(None, Some(&shorter));
        assert_eq!(loaded.limits.lease_days, 3);
        let loaded = resolve_replication_limits(None, Some(&longer));
        assert_eq!(loaded.limits.lease_days, DEFAULT_LEASE_DAYS);
        assert_eq!(loaded.warnings.len(), 1);

        // The machine may lengthen it up to the bound; 0 is allowed.
        let long = json!({ "learnedMemory": { "replication": { "leaseDays": 365 } } });
        assert_eq!(
            resolve_replication_limits(Some(&long), None)
                .limits
                .lease_days,
            365
        );
        let zero = json!({ "learnedMemory": { "replication": { "leaseDays": 0 } } });
        assert_eq!(
            resolve_replication_limits(Some(&zero), None)
                .limits
                .lease_days,
            0
        );

        for bad in [
            json!({ "learnedMemory": { "replication": { "leaseDays": "x" } } }),
            json!({ "learnedMemory": { "replication": { "leaseDays": -1 } } }),
            json!({ "learnedMemory": { "replication": { "leaseDays": MAX_LEASE_DAYS + 1 } } }),
            json!({ "learnedMemory": { "replication": 7 } }),
        ] {
            let loaded = resolve_replication_limits(Some(&bad), None);
            assert_eq!(loaded.limits.lease_days, DEFAULT_LEASE_DAYS, "{bad}");
            assert_eq!(loaded.warnings.len(), 1, "{bad}");
        }

        // From files, with a broken project file leaving the machine's lease.
        let dir = tempfile::tempdir().expect("tempdir");
        let machine_path = dir.path().join("config.json");
        write(&machine_path, &machine);
        std::fs::write(dir.path().join("ax.json"), b"{ not json").expect("write");
        let loaded = load_replication_limits(Some(machine_path.as_path()), dir.path());
        assert_eq!(loaded.limits.lease_days, 10);
        assert_eq!(loaded.warnings.len(), 1, "{:?}", loaded.warnings);
    }

    #[test]
    fn limits_are_read_from_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let machine = dir.path().join("config.json");
        write(
            &machine,
            &json!({ "learnedMemory": { "knowledge": { "maxRecords": 7 } } }),
        );
        let loaded = load_limits(Some(machine.as_path()), dir.path());
        assert_eq!(loaded.limits.max_records, 7);
        assert!(loaded.warnings.is_empty());
    }
}

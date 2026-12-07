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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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

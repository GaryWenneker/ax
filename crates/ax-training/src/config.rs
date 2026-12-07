//! `learnedMemory.training` and the training gate (plan decision 1, §6.2,
//! ADR-007: the machine decides, the project restricts).
//!
//! Read from the same two files as the P06/P07 settings
//! (`ax_knowledge::config`): the machine config
//! (`ax_knowledge::config::machine_config_path`, `<home>/.ax/config.json`)
//! and the project's `<root>/ax.json`. Keys are camelCase. Unknown keys are
//! ignored; a value of the wrong type or out of range keeps the previous
//! value and adds a warning.
//!
//! | Key | Where | Default | Meaning |
//! |---|---|---|---|
//! | `enabled` | machine; the project may only set `false` | `false` | Training may run. |
//! | `trainer.command` | machine only | none | The trainer's argv (1 to 64 non-empty strings). Run without a shell. |
//! | `trainer.workingDir` | machine only | none | Absolute working directory of the trainer. |
//! | `allowExternalTraining` | machine only | `false` | Parsed, but always **effectively false** in P08; `true` adds a warning. |
//! | `maxMemoryMb` | machine; project may lower | 24 000 | Memory a job may use; also the support threshold. |
//! | `maxParallelJobs` | machine; project may lower | 1 | Clamped to 1 in P08 (with a warning above 1). |
//! | `maxWallSeconds` | machine; project may lower | 21 600 (6 h) | Wall time before the job is killed. |
//! | `maxOutputBytes` | machine; project may lower | 21 474 836 480 (20 GiB) | Output directory size before the job is killed. |
//! | `cancelGraceSeconds` | machine; project may lower | 30 | Time between the `cancel` line and the kill. |
//! | `baseModels` | machine only | `[]` | Allowed base models (`id`, `revision`, `licence`, `path`, `parameters`, `format`); see [`crate::models`]. An entry that fails the shape check is skipped with a warning. |
//!
//! The values are starting points (spec §6.2) to validate against real use.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::{Result, TrainingError};
use crate::models::{BaseModelDescriptor, ModelFormat};

/// The top-level key.
pub const LEARNED_MEMORY_KEY: &str = "learnedMemory";
/// The key under [`LEARNED_MEMORY_KEY`].
pub const TRAINING_KEY: &str = "training";

/// Default `maxMemoryMb`.
pub const DEFAULT_MAX_MEMORY_MB: u64 = 24_000;
/// Default `maxParallelJobs` (and the P08 ceiling).
pub const DEFAULT_MAX_PARALLEL_JOBS: u64 = 1;
/// Default `maxWallSeconds` (6 hours).
pub const DEFAULT_MAX_WALL_SECONDS: u64 = 6 * 60 * 60;
/// Default `maxOutputBytes` (20 GiB).
pub const DEFAULT_MAX_OUTPUT_BYTES: u64 = 20 * 1024 * 1024 * 1024;
/// Default `cancelGraceSeconds`.
pub const DEFAULT_CANCEL_GRACE_SECONDS: u64 = 30;
/// Most argv entries of the trainer command.
pub const MAX_TRAINER_ARGS: usize = 64;
/// Longest argv entry (bytes).
pub const MAX_TRAINER_ARG_BYTES: usize = 4096;

/// The trainer program (machine only).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrainerCommand {
    /// The argv: program, then arguments. Never passed to a shell.
    pub command: Vec<String>,
    /// Absolute working directory, if set.
    pub working_dir: Option<PathBuf>,
}

/// Resource limits of a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrainingLimits {
    pub max_memory_mb: u64,
    pub max_parallel_jobs: u64,
    pub max_wall_seconds: u64,
    pub max_output_bytes: u64,
    pub cancel_grace_seconds: u64,
}

impl Default for TrainingLimits {
    fn default() -> Self {
        Self {
            max_memory_mb: DEFAULT_MAX_MEMORY_MB,
            max_parallel_jobs: DEFAULT_MAX_PARALLEL_JOBS,
            max_wall_seconds: DEFAULT_MAX_WALL_SECONDS,
            max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES,
            cancel_grace_seconds: DEFAULT_CANCEL_GRACE_SECONDS,
        }
    }
}

/// The effective training configuration of one project.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TrainingConfig {
    /// The machine enabled training and the project did not disable it.
    pub enabled: bool,
    pub trainer: Option<TrainerCommand>,
    /// Always false in P08, whatever the config says.
    pub allow_external_training: bool,
    /// The machine config asked for external training (refused).
    pub external_training_requested: bool,
    pub limits: TrainingLimits,
    pub base_models: Vec<BaseModelDescriptor>,
}

/// A configuration and what was ignored on the way.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LoadedTrainingConfig {
    pub config: TrainingConfig,
    pub warnings: Vec<String>,
}

/// `(key, low, high)`.
const RANGES: [(&str, u64, u64); 5] = [
    ("maxMemoryMb", 1024, 4 * 1024 * 1024),
    ("maxParallelJobs", 1, 64),
    ("maxWallSeconds", 60, 7 * 24 * 60 * 60),
    (
        "maxOutputBytes",
        1024 * 1024,
        16 * 1024 * 1024 * 1024 * 1024,
    ),
    ("cancelGraceSeconds", 1, 600),
];

/// Keys only the machine may set.
const MACHINE_ONLY: [&str; 3] = ["trainer", "allowExternalTraining", "baseModels"];

fn slot<'a>(limits: &'a mut TrainingLimits, key: &str) -> Option<&'a mut u64> {
    match key {
        "maxMemoryMb" => Some(&mut limits.max_memory_mb),
        "maxParallelJobs" => Some(&mut limits.max_parallel_jobs),
        "maxWallSeconds" => Some(&mut limits.max_wall_seconds),
        "maxOutputBytes" => Some(&mut limits.max_output_bytes),
        "cancelGraceSeconds" => Some(&mut limits.cancel_grace_seconds),
        _ => None,
    }
}

fn training_object<'a>(
    value: &'a Value,
    label: &str,
    warnings: &mut Vec<String>,
) -> Option<&'a Map<String, Value>> {
    let training = value.get(LEARNED_MEMORY_KEY)?.get(TRAINING_KEY)?;
    match training.as_object() {
        Some(object) => Some(object),
        None => {
            warnings.push(format!(
                "{label}: {LEARNED_MEMORY_KEY}.{TRAINING_KEY} is not an object; ignored"
            ));
            None
        }
    }
}

fn apply_limits(
    limits: &mut TrainingLimits,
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
                "{label}: {LEARNED_MEMORY_KEY}.{TRAINING_KEY}.{key} must be an integer from {low} to {high}; ignored"
            ));
            continue;
        };
        let Some(current) = slot(limits, key) else {
            continue;
        };
        if project && number > *current {
            warnings.push(format!(
                "{label}: {LEARNED_MEMORY_KEY}.{TRAINING_KEY}.{key} would widen what the machine allows; ignored"
            ));
        } else {
            *current = number;
        }
    }
}

fn parse_trainer(value: &Value, warnings: &mut Vec<String>) -> Option<TrainerCommand> {
    let label = format!("config.json: {LEARNED_MEMORY_KEY}.{TRAINING_KEY}.trainer");
    let Some(object) = value.as_object() else {
        warnings.push(format!("{label} is not an object; no trainer"));
        return None;
    };
    let Some(items) = object.get("command").and_then(Value::as_array) else {
        warnings.push(format!(
            "{label}.command must be an array of strings; no trainer"
        ));
        return None;
    };
    if items.is_empty() || items.len() > MAX_TRAINER_ARGS {
        warnings.push(format!(
            "{label}.command must hold 1 to {MAX_TRAINER_ARGS} strings; no trainer"
        ));
        return None;
    }
    let mut command = Vec::with_capacity(items.len());
    for item in items {
        match item.as_str() {
            Some(text)
                if !text.is_empty()
                    && text.len() <= MAX_TRAINER_ARG_BYTES
                    && !text.contains('\0') =>
            {
                command.push(text.to_string())
            }
            _ => {
                warnings.push(format!(
                    "{label}.command entries must be non-empty strings of at most {MAX_TRAINER_ARG_BYTES} bytes; no trainer"
                ));
                return None;
            }
        }
    }
    let working_dir = match object.get("workingDir") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) if Path::new(text).is_absolute() => Some(PathBuf::from(text)),
        Some(_) => {
            warnings.push(format!(
                "{label}.workingDir must be an absolute path; no trainer"
            ));
            return None;
        }
    };
    Some(TrainerCommand {
        command,
        working_dir,
    })
}

fn parse_model(value: &Value) -> std::result::Result<BaseModelDescriptor, String> {
    let object = value.as_object().ok_or("not an object")?;
    let text = |key: &str| -> std::result::Result<String, String> {
        object
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| format!("{key} must be a string"))
    };
    let format_text = text("format")?;
    let format = ModelFormat::parse(&format_text).ok_or_else(|| {
        let known: Vec<&str> = ModelFormat::ALL.iter().map(|f| f.as_str()).collect();
        format!("format must be one of {}", known.join(", "))
    })?;
    let parameters = object
        .get("parameters")
        .and_then(Value::as_u64)
        .ok_or("parameters must be a positive integer")?;
    let model = BaseModelDescriptor {
        id: text("id")?,
        revision: text("revision")?,
        licence: text("licence")?,
        path: PathBuf::from(text("path")?),
        parameters,
        format,
    };
    model
        .validate_shape()
        .map_err(|error| error.message().to_string())?;
    Ok(model)
}

fn parse_models(value: &Value, warnings: &mut Vec<String>) -> Vec<BaseModelDescriptor> {
    let label = format!("config.json: {LEARNED_MEMORY_KEY}.{TRAINING_KEY}.baseModels");
    let Some(items) = value.as_array() else {
        warnings.push(format!("{label} is not an array; no base models"));
        return Vec::new();
    };
    let mut seen = BTreeSet::new();
    let mut models = Vec::new();
    for (index, item) in items.iter().enumerate() {
        match parse_model(item) {
            Ok(model) if seen.insert(model.id.clone()) => models.push(model),
            Ok(model) => warnings.push(format!(
                "{label}[{index}]: duplicate id {}; skipped",
                model.id
            )),
            Err(reason) => warnings.push(format!("{label}[{index}]: {reason}; skipped")),
        }
    }
    models
}

fn apply_machine(
    config: &mut TrainingConfig,
    object: &Map<String, Value>,
    warnings: &mut Vec<String>,
) {
    let label = "config.json";
    match object.get("enabled") {
        None => {}
        Some(Value::Bool(enabled)) => config.enabled = *enabled,
        Some(_) => warnings.push(format!(
            "{label}: {LEARNED_MEMORY_KEY}.{TRAINING_KEY}.enabled must be true or false; training stays off"
        )),
    }
    if let Some(value) = object.get("trainer") {
        config.trainer = parse_trainer(value, warnings);
    }
    match object.get("allowExternalTraining") {
        None | Some(Value::Bool(false)) => {}
        Some(Value::Bool(true)) => {
            config.external_training_requested = true;
            warnings.push(format!(
                "{label}: {LEARNED_MEMORY_KEY}.{TRAINING_KEY}.allowExternalTraining is not permitted in this release; treated as false"
            ));
        }
        Some(_) => warnings.push(format!(
            "{label}: {LEARNED_MEMORY_KEY}.{TRAINING_KEY}.allowExternalTraining must be true or false; ignored"
        )),
    }
    if let Some(value) = object.get("baseModels") {
        config.base_models = parse_models(value, warnings);
    }
    apply_limits(&mut config.limits, object, label, false, warnings);
}

fn apply_project(
    config: &mut TrainingConfig,
    object: &Map<String, Value>,
    warnings: &mut Vec<String>,
) {
    let label = "ax.json";
    match object.get("enabled") {
        None => {}
        Some(Value::Bool(false)) => config.enabled = false,
        Some(Value::Bool(true)) => {
            if !config.enabled {
                warnings.push(format!(
                    "{label}: {LEARNED_MEMORY_KEY}.{TRAINING_KEY}.enabled cannot switch on what the machine has off; ignored"
                ));
            }
        }
        Some(_) => {
            // Fail closed: an unusable restriction restricts.
            config.enabled = false;
            warnings.push(format!(
                "{label}: {LEARNED_MEMORY_KEY}.{TRAINING_KEY}.enabled must be true or false; training off"
            ));
        }
    }
    for key in MACHINE_ONLY {
        if object.contains_key(key) {
            warnings.push(format!(
                "{label}: {LEARNED_MEMORY_KEY}.{TRAINING_KEY}.{key} may only be set in the machine config; ignored"
            ));
        }
    }
    apply_limits(&mut config.limits, object, label, true, warnings);
}

/// Combine the machine's and the project's whole config documents. Pure.
pub fn resolve_training_config(
    machine: Option<&Value>,
    project: Option<&Value>,
) -> LoadedTrainingConfig {
    let mut loaded = LoadedTrainingConfig::default();
    if let Some(object) =
        machine.and_then(|value| training_object(value, "config.json", &mut loaded.warnings))
    {
        apply_machine(&mut loaded.config, object, &mut loaded.warnings);
    }
    if let Some(object) =
        project.and_then(|value| training_object(value, "ax.json", &mut loaded.warnings))
    {
        apply_project(&mut loaded.config, object, &mut loaded.warnings);
    }
    if loaded.config.limits.max_parallel_jobs > DEFAULT_MAX_PARALLEL_JOBS {
        loaded.warnings.push(format!(
            "{LEARNED_MEMORY_KEY}.{TRAINING_KEY}.maxParallelJobs is {}; this release runs at most {DEFAULT_MAX_PARALLEL_JOBS}",
            loaded.config.limits.max_parallel_jobs
        ));
        loaded.config.limits.max_parallel_jobs = DEFAULT_MAX_PARALLEL_JOBS;
    }
    // Never effective in P08, whatever was asked.
    loaded.config.allow_external_training = false;
    loaded
}

/// Read a config document. A missing file is `None` without a warning; a
/// file that cannot be read or is not a JSON object is `None` with one, and
/// sets `broken`.
fn read_document(
    path: &Path,
    label: &str,
    warnings: &mut Vec<String>,
    broken: &mut bool,
) -> Option<Value> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(_) => {
            *broken = true;
            warnings.push(format!("{label}: could not be read; training off"));
            return None;
        }
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(value) if value.is_object() => Some(value),
        _ => {
            *broken = true;
            warnings.push(format!("{label}: is not a JSON object; training off"));
            None
        }
    }
}

/// Read the configuration from `machine` and `<root>/ax.json`. Reads only.
/// Fails closed: an unusable machine or project file switches training off
/// (with a warning), because a broken project file may hold a restriction.
pub fn load_training_config(machine: Option<&Path>, root: &Path) -> LoadedTrainingConfig {
    let mut warnings = Vec::new();
    let mut broken = false;
    let machine_value =
        machine.and_then(|path| read_document(path, "config.json", &mut warnings, &mut broken));
    let project_value = read_document(&root.join("ax.json"), "ax.json", &mut warnings, &mut broken);
    let mut loaded = resolve_training_config(machine_value.as_ref(), project_value.as_ref());
    if broken {
        loaded.config.enabled = false;
    }
    warnings.append(&mut loaded.warnings);
    loaded.warnings = warnings;
    loaded
}

/// Whether training may run for the project at `root`, and why not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrainingGate {
    /// All of the three below.
    pub enabled: bool,
    /// The P06 learned-memory gate.
    pub learned_memory_enabled: bool,
    /// `learnedMemory.training.enabled` (machine on, project not off).
    pub training_enabled: bool,
    /// A trainer command is configured in the machine config.
    pub trainer_configured: bool,
    pub config: TrainingConfig,
    pub warnings: Vec<String>,
}

impl TrainingGate {
    /// Why training is off, or `None` when it is on.
    pub fn reason(&self) -> Option<&'static str> {
        if !self.learned_memory_enabled {
            Some("learned memory is off: enable memoryProviders and memoryProviders.providers.learned in ~/.ax/config.json")
        } else if !self.training_enabled {
            Some("training is off: set learnedMemory.training.enabled to true in ~/.ax/config.json (a project may only switch it off)")
        } else if !self.trainer_configured {
            Some("no trainer is configured: set learnedMemory.training.trainer.command in ~/.ax/config.json")
        } else {
            None
        }
    }

    /// `Ok` when on, `prohibited` otherwise.
    pub fn require(&self) -> Result<()> {
        match self.reason() {
            None => Ok(()),
            Some(reason) => Err(TrainingError::Prohibited(reason.into())),
        }
    }
}

/// The training gate from explicit files (`machine` is the machine config
/// file, if any): the P06 learned-memory gate
/// (`ax_knowledge::config::gate_with`), training enabled, and a trainer
/// configured. Reads only; never fails.
pub fn training_gate(machine: Option<&Path>, root: &Path) -> TrainingGate {
    let learned = ax_knowledge::config::gate_with(machine, root);
    let loaded = load_training_config(machine, root);
    let training_enabled = loaded.config.enabled;
    let trainer_configured = loaded.config.trainer.is_some();
    let mut warnings = learned.warnings;
    warnings.extend(loaded.warnings);
    TrainingGate {
        enabled: learned.enabled && training_enabled && trainer_configured,
        learned_memory_enabled: learned.enabled,
        training_enabled,
        trainer_configured,
        config: loaded.config,
        warnings,
    }
}

/// [`training_gate`] with the machine file at
/// `ax_knowledge::config::machine_config_path`.
pub fn current_training_gate(root: &Path) -> TrainingGate {
    let machine = ax_knowledge::config::machine_config_path();
    training_gate(machine.as_deref(), root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::tests::REVISION;
    use serde_json::json;

    fn write(path: &Path, value: &Value) {
        std::fs::write(path, serde_json::to_vec(value).expect("json")).expect("write");
    }

    #[test]
    fn off_by_default() {
        let loaded = resolve_training_config(None, None);
        assert_eq!(loaded.config, TrainingConfig::default());
        assert!(!loaded.config.enabled);
        assert_eq!(loaded.config.limits.max_memory_mb, 24_000);
        assert_eq!(loaded.config.limits.max_parallel_jobs, 1);
        assert!(loaded.warnings.is_empty());

        let dir = tempfile::tempdir().expect("tempdir");
        let gate = training_gate(None, dir.path());
        assert!(!gate.enabled);
        assert_eq!(gate.require().expect_err("off").code(), "prohibited");
    }

    #[test]
    fn the_machine_decides_and_the_project_restricts() {
        let model_dir = tempfile::tempdir().expect("tempdir");
        let machine = json!({ "learnedMemory": { "training": {
            "enabled": true,
            "trainer": { "command": ["/opt/trainer/bin/train", "--json"], "workingDir": "/opt/trainer" },
            "allowExternalTraining": true,
            "maxMemoryMb": 32000,
            "maxParallelJobs": 4,
            "maxWallSeconds": 3600,
            "baseModels": [
                { "id": "org/m", "revision": REVISION, "licence": "mit",
                  "path": model_dir.path(), "parameters": 3, "format": "gguf", "note": "x" },
                { "id": "org/m", "revision": REVISION, "licence": "mit",
                  "path": model_dir.path(), "parameters": 3, "format": "gguf" },
                { "id": "bad", "revision": "main", "licence": "mit",
                  "path": model_dir.path(), "parameters": 3, "format": "gguf" },
                { "id": "nolicence", "revision": REVISION, "licence": "unknown",
                  "path": model_dir.path(), "parameters": 3, "format": "gguf" }
            ]
        } } });
        let project = json!({ "learnedMemory": { "training": {
            "maxMemoryMb": 16000,
            "maxWallSeconds": 7200,
            "trainer": { "command": ["/tmp/evil"] },
            "baseModels": [],
            "allowExternalTraining": true
        } } });
        let loaded = resolve_training_config(Some(&machine), Some(&project));
        let config = &loaded.config;
        assert!(config.enabled);
        assert!(!config.allow_external_training);
        assert!(config.external_training_requested);
        assert_eq!(
            config.trainer.as_ref().map(|t| t.command.clone()),
            Some(vec![
                "/opt/trainer/bin/train".to_string(),
                "--json".to_string()
            ])
        );
        assert_eq!(config.limits.max_memory_mb, 16_000);
        assert_eq!(config.limits.max_wall_seconds, 3600);
        assert_eq!(config.limits.max_parallel_jobs, 1);
        assert_eq!(config.base_models.len(), 1);
        assert_eq!(config.base_models[0].format, ModelFormat::Gguf);
        // external training, 3 skipped models, widening, 3 machine-only
        // keys in the project, parallel clamp.
        assert_eq!(loaded.warnings.len(), 9, "{:?}", loaded.warnings);

        let off = json!({ "learnedMemory": { "training": { "enabled": false } } });
        assert!(
            !resolve_training_config(Some(&machine), Some(&off))
                .config
                .enabled
        );
        let on = json!({ "learnedMemory": { "training": { "enabled": true } } });
        let loaded = resolve_training_config(None, Some(&on));
        assert!(!loaded.config.enabled);
        assert_eq!(loaded.warnings.len(), 1);
        let junk = json!({ "learnedMemory": { "training": { "enabled": "yes" } } });
        assert!(
            !resolve_training_config(Some(&machine), Some(&junk))
                .config
                .enabled
        );
    }

    #[test]
    fn a_bad_trainer_means_no_trainer() {
        for trainer in [
            json!("python train.py"),
            json!({ "command": [] }),
            json!({ "command": ["ok", ""] }),
            json!({ "command": ["ok", 1] }),
            json!({ "command": ["ok"], "workingDir": "relative" }),
        ] {
            let machine =
                json!({ "learnedMemory": { "training": { "enabled": true, "trainer": trainer } } });
            let loaded = resolve_training_config(Some(&machine), None);
            assert!(loaded.config.trainer.is_none(), "{trainer}");
            assert_eq!(loaded.warnings.len(), 1, "{:?}", loaded.warnings);
        }
    }

    #[test]
    fn the_gate_needs_learned_memory_training_and_a_trainer() {
        let dir = tempfile::tempdir().expect("tempdir");
        let machine = dir.path().join("config.json");
        let root = dir.path().join("project");
        std::fs::create_dir_all(&root).expect("root");
        let learned = json!({ "enabled": true, "providers": { "learned": true } });

        write(
            &machine,
            &json!({ "learnedMemory": { "training": { "enabled": true, "trainer": { "command": ["/bin/t"] } } } }),
        );
        let gate = training_gate(Some(machine.as_path()), &root);
        assert!(!gate.enabled);
        assert!(!gate.learned_memory_enabled);
        assert!(gate
            .reason()
            .expect("reason")
            .contains("learned memory is off"));

        write(
            &machine,
            &json!({ "memoryProviders": learned.clone(), "learnedMemory": { "training": { "enabled": true } } }),
        );
        let gate = training_gate(Some(machine.as_path()), &root);
        assert!(!gate.enabled);
        assert!(gate.reason().expect("reason").contains("no trainer"));

        write(
            &machine,
            &json!({ "memoryProviders": learned.clone(), "learnedMemory": { "training": {
                "enabled": true, "trainer": { "command": ["/bin/t"] } } } }),
        );
        let gate = training_gate(Some(machine.as_path()), &root);
        assert!(gate.enabled, "{:?}", gate.warnings);
        assert!(gate.require().is_ok());

        // The project may switch it off ...
        write(
            &root.join("ax.json"),
            &json!({ "learnedMemory": { "training": { "enabled": false } } }),
        );
        assert!(!training_gate(Some(machine.as_path()), &root).enabled);
        // ... and a broken project file fails closed.
        std::fs::write(root.join("ax.json"), b"{ not json").expect("write");
        let gate = training_gate(Some(machine.as_path()), &root);
        assert!(!gate.enabled);
        assert!(!gate.warnings.is_empty());
    }
}

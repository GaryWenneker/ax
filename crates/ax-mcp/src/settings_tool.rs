//! `ax_settings`: read and change the project settings an admin manages from
//! another machine (docs/specs/remote-admin-settings/SPEC.md).
//!
//! The settings live where the Command Center already keeps them:
//! `.ax/ship.toml` and the project's `ax.json`. The optional modules (agent
//! orchestration) keep their machine settings in `~/.ax/config.json`, which
//! decides; a project can only restrict them in its `ax.json`. Learned memory
//! and training (P13 decision 1) follow the same rule: three machine
//! switches, two project restrictions, and the trainer command, paths and
//! limits shown read-only; only the CLI and the remote server (admin grant)
//! may switch them, never the local stdio MCP server or an agent run. A `set`
//! validates every value first and writes nothing when one of them is wrong.
//! Each file is replaced atomically under the lock its other writers use.

use std::path::Path;

use ax_remote::{AzureDevOpsSection, ShipConfig};
use serde_json::{json, Map, Value};

const MIN_BUDGET: u64 = 1_000;
const MAX_BUDGET: u64 = 64_000;
const DEFAULT_AZDO_TOKEN_ENV: &str = "AZDO_PAT";

const VERBOSE: &str = "ui.verbose_mcp";
const BUDGET: &str = "context.budgetTokens";
const TIMEZONE: &str = "ui.timezone";
const LANGUAGE: &str = "reviews.commentLanguage";
const BRANCH: &str = "ship.target_branch";
const RUNNER: &str = "quality_gate.tests.runner";
const INDEX_MODE: &str = "quality_gate.index_mode";
const PROVIDER: &str = "remote.provider";
const AZDO_ORG: &str = "remote.azure_devops.org";
const AZDO_PROJECT: &str = "remote.azure_devops.project";
const AZDO_REPO: &str = "remote.azure_devops.repo_id";
const AZDO_TOKEN_ENV: &str = "remote.azure_devops.token_env";
const WEB_PORT: &str = "ship.web_port";
const GIT_ROOTS: &str = "ship.git_roots";
const POLICY_SYNC: &str = "policy.sync";
const POLICY_REVIEW: &str = "policy.requireReview";
const POLICY_STORAGE: &str = "policy.storage";
const POLICY_DIR: &str = "policy.agentsDir";
// Chat style: emoji only at fixed moments (ax.json `chat`, machine config as fallback).
const CHAT_EMOJI: &str = "chat.emoji";
const CHAT_MOMENTS: &str = "chat.emojiMoments";
// Optional modules: agent orchestration. Machine keys live in ~/.ax/config.json.
const ORCH_ENABLED: &str = "orchestration.enabled";
const ORCH_AUTO_START: &str = "orchestration.autoStart";
const ORCH_MAX: &str = "orchestration.maxConcurrency";
const ORCH_RUNTIME: &str = "orchestration.defaultRuntime";
const ORCH_TIMEOUT: &str = "orchestration.defaultTimeoutSecs";
const ORCH_TURNS: &str = "orchestration.defaultMaxTurns";
const ORCH_COST: &str = "orchestration.defaultMaxCostUsd";
const ORCH_MONTHLY: &str = "orchestration.monthlyLimitUsd";
// What a project may restrict, in its ax.json.
const ORCH_PROJECT: &str = "orchestration.project.enabled";
const ORCH_PROJECT_MAX: &str = "orchestration.project.maxConcurrency";
// Neural Intelligence: the parts a project switches on in its ax.json.
const NEURAL_FEEDBACK: &str = "neural.learning.feedback_collection";
const NEURAL_PREDICTION: &str = "neural.prediction.enabled";
const NEURAL_CONFIDENCE: &str = "neural.prediction.minimum_confidence";
const NEURAL_GRAPH: &str = "neural.graph.enabled";
const NEURAL_SEMANTIC: &str = "neural.semantic.enabled";
// Learned memory and training (P13 decision 1). The machine switches live in
// ~/.ax/config.json at the paths the gate code reads; a project may only
// restrict them in its ax.json.
const LM_LAYER: &str = "memoryProviders.enabled";
const LM_LEARNED: &str = "memoryProviders.providers.learned";
const LM_TRAINING: &str = "learnedMemory.training.enabled";
const LM_PROJECT_LEARNED: &str = "memoryProviders.project.learned";
const LM_PROJECT_TRAINING: &str = "learnedMemory.training.project.enabled";
// Machine-file only: shown with their effective values, never written here.
// A remote write of a process argv would be remote code execution.
const LM_TRAINER_COMMAND: &str = "learnedMemory.training.trainer.command";
const LM_TRAINER_DIR: &str = "learnedMemory.training.trainer.workingDir";
const LM_BASE_MODELS: &str = "learnedMemory.training.baseModels";
const LM_EXTERNAL: &str = "learnedMemory.training.allowExternalTraining";
const LM_MAX_MEMORY: &str = "learnedMemory.training.maxMemoryMb";
const LM_MAX_JOBS: &str = "learnedMemory.training.maxParallelJobs";
const LM_MAX_WALL: &str = "learnedMemory.training.maxWallSeconds";
const LM_MAX_OUTPUT: &str = "learnedMemory.training.maxOutputBytes";
const LM_CANCEL_GRACE: &str = "learnedMemory.training.cancelGraceSeconds";
const LM_MAX_RECORDS: &str = "learnedMemory.knowledge.maxRecords";
const LM_MAX_DB: &str = "learnedMemory.knowledge.maxDatabaseBytes";
const LM_RETENTION: &str = "learnedMemory.knowledge.invalidatedRetentionDays";
const LM_BATCH: &str = "learnedMemory.knowledge.batchSize";
const LM_MAX_REFLECTIONS: &str = "learnedMemory.dataset.maxReflectionsPerBuild";
/// The learned rows that are read-only: machine-file only.
const LEARNED_READ_ONLY: &[&str] = &[
    LM_TRAINER_COMMAND,
    LM_TRAINER_DIR,
    LM_BASE_MODELS,
    LM_EXTERNAL,
    LM_MAX_MEMORY,
    LM_MAX_JOBS,
    LM_MAX_WALL,
    LM_MAX_OUTPUT,
    LM_CANCEL_GRACE,
    LM_MAX_RECORDS,
    LM_MAX_DB,
    LM_RETENTION,
    LM_BATCH,
    LM_MAX_REFLECTIONS,
];
/// The machine keys, each with its path in `~/.ax/config.json`.
const MACHINE_KEYS: &[(&str, &[&str])] = &[
    (ORCH_ENABLED, &["orchestration", "enabled"]),
    (ORCH_AUTO_START, &["orchestration", "autoStart"]),
    (ORCH_MAX, &["orchestration", "maxConcurrency"]),
    (ORCH_RUNTIME, &["orchestration", "defaultRuntime"]),
    (ORCH_TIMEOUT, &["orchestration", "defaultTimeoutSecs"]),
    (ORCH_TURNS, &["orchestration", "defaultMaxTurns"]),
    (ORCH_COST, &["orchestration", "defaultMaxCostUsd"]),
    (ORCH_MONTHLY, &["orchestration", "monthlyLimitUsd"]),
    (LM_LAYER, &["memoryProviders", "enabled"]),
    (LM_LEARNED, &["memoryProviders", "providers", "learned"]),
    (LM_TRAINING, &["learnedMemory", "training", "enabled"]),
];
/// The machine-wide learned memory switches: they change recall and
/// training for every project on the machine, so only `ax settings set` on
/// that machine ([`Origin::Cli`]) changes them (OD-36). Every other origin
/// sees them read-only with [`MACHINE_WIDE_REASON`].
pub const MACHINE_WIDE_SWITCHES: [&str; 3] = [LM_LAYER, LM_LEARNED, LM_TRAINING];
/// Why a [`MACHINE_WIDE_SWITCHES`] row is read-only outside the CLI.
pub const MACHINE_WIDE_REASON: &str =
    "machine-wide; change it with `ax settings set` on the server";
/// The start of the remote server's 403 for a `set` of a machine-wide
/// switch ([`remote_machine_wide_refusal`]).
pub const REMOTE_MACHINE_WIDE_REFUSAL: &str = "Machine-wide settings are read-only remotely";
const RUNTIME_OPTIONS: &[(&str, &str)] = &[
    ("", "None: each agent names its runtime"),
    ("claude", "Claude Code"),
];

const INDEX_MODES: &[(&str, &str)] = &[
    ("incremental", "Incremental (sync)"),
    ("full", "Full codebase"),
];
const STORAGES: &[(&str, &str)] = &[("files", "Files in the project"), ("database", "Database")];
const PROVIDERS: &[(&str, &str)] = &[("azure_devops", "Azure DevOps"), ("github", "GitHub")];

/// One `set` at a time: each reads both files, changes them and writes them back.
static WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Where an `ax_settings` call comes from. Only the CLI changes the
/// machine-wide learned memory and training switches (OD-36). The remote
/// server (whose `ax_settings` needs the admin grant) may set the project
/// restrictions only. The local stdio MCP server may set neither (OD-35
/// answer 1), so no agent call switches them (`ENABLE_DISABLE_REASON`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// `ax settings` on this machine.
    Cli,
    /// The local stdio MCP server.
    LocalMcp,
    /// The remote server (MCP or the generic REST route), behind its grant check.
    Remote,
}

/// The origin of an `ax_settings` call that came through the MCP tool
/// dispatch: the remote server runs every request inside its caller scope
/// (`offline_tool::with_remote_caller`); outside one it is the local stdio
/// MCP server.
fn call_origin() -> Origin {
    if crate::offline_tool::is_remote_call() {
        Origin::Remote
    } else {
        Origin::LocalMcp
    }
}

/// Whether `key` is a learned memory or training setting.
fn is_learned(key: &str) -> bool {
    key.starts_with("memoryProviders.") || key.starts_with("learnedMemory.")
}

/// Runs `ax_settings` for the project at `root`, for a caller with no
/// project store open (`ax settings`, which passes [`Origin::Cli`]). Who asks
/// matters only for a change of an `orchestration.*` or a learned memory
/// setting; for that, the store is opened read-only (no migration, no new
/// file, a short wait for a lock), so a run is found the same way as on
/// every other interface: its token, its process group (Unix) or its job
/// (Windows). A store that exists but cannot be read refuses the change,
/// never takes the caller for the owner.
#[cfg(feature = "orchestration")]
pub async fn settings_tool(root: &Path, params: &Value, origin: Origin) -> Result<Value, String> {
    let guarded = params.get("action").and_then(Value::as_str) == Some("set")
        && params
            .get("values")
            .and_then(Value::as_object)
            .is_some_and(|values| {
                values
                    .keys()
                    .any(|key| key.starts_with("orchestration.") || is_learned(key))
            });
    if !guarded {
        return settings_from(
            root,
            params,
            &ax_orchestrator::gate::Identity::Owner,
            origin,
        );
    }
    let database = root.join(".ax").join("ax.db");
    let identity = if database.is_file() {
        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&database)
            .read_only(true)
            .busy_timeout(std::time::Duration::from_secs(5));
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .map_err(|error| store_unreadable(&error.to_string()))?;
        if let Err(error) = sqlx::query("SELECT count(*) FROM sqlite_master")
            .fetch_one(&pool)
            .await
        {
            pool.close().await;
            return Err(store_unreadable(&error.to_string()));
        }
        let identity = ax_orchestrator::gate::detect_local(Some(&pool)).await;
        pool.close().await;
        identity
    } else {
        ax_orchestrator::gate::detect_local(None).await
    };
    let out = settings_from(root, params, &identity, origin)?;
    // The change is stored; its audit entry needs a writable store.
    if database.is_file() && has_orchestration_change(&out) {
        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&database)
            .busy_timeout(std::time::Duration::from_secs(5));
        match sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
        {
            Ok(pool) => {
                audit_orchestration_changes(&pool, &identity, params, &out).await;
                pool.close().await;
            }
            Err(error) => tracing::warn!("settings change not audited: {error}"),
        }
    }
    Ok(out)
}

/// Whether a `set` answer names a changed `orchestration.*` setting.
#[cfg(feature = "orchestration")]
fn has_orchestration_change(out: &Value) -> bool {
    out.get("changed")
        .and_then(Value::as_array)
        .is_some_and(|keys| {
            keys.iter()
                .filter_map(Value::as_str)
                .any(|key| key.starts_with("orchestration."))
        })
}

/// One audit entry (`settings.change`) per changed `orchestration.*` setting,
/// with the value asked for. A failure to write it is logged: the setting is
/// already stored.
#[cfg(feature = "orchestration")]
pub async fn audit_orchestration_changes(
    pool: &sqlx::SqlitePool,
    identity: &ax_orchestrator::gate::Identity,
    params: &Value,
    out: &Value,
) {
    let Some(changed) = out.get("changed").and_then(Value::as_array) else {
        return;
    };
    // With the module off and nothing stored, no orchestration table is created
    // (SPEC-04 R8): the audit trail starts when the module is first turned on.
    let turns_on = params
        .get("values")
        .and_then(|values| values.get("orchestration.enabled"))
        .is_some_and(|value| value == &Value::Bool(true) || value == "true");
    if !turns_on && !ax_orchestrator::has_tables(pool).await.unwrap_or(false) {
        return;
    }
    let actor = identity.actor("local");
    for key in changed
        .iter()
        .filter_map(Value::as_str)
        .filter(|key| key.starts_with("orchestration."))
    {
        let value = params
            .get("values")
            .and_then(|values| values.get(key))
            .map(Value::to_string)
            .unwrap_or_default();
        if let Err(error) =
            ax_orchestrator::runs::audit(pool, &actor, "settings.change", key, &value).await
        {
            tracing::warn!("settings change of {key} not audited: {error}");
        }
    }
}

/// Runs `ax_settings` for the project at `root`. Built without the
/// `orchestration` feature there are no agent runs of this build, so the
/// caller is the person at this machine unless `AX_RUN_ID` says otherwise;
/// every `orchestration.*` change is refused.
#[cfg(not(feature = "orchestration"))]
pub async fn settings_tool(root: &Path, params: &Value, origin: Origin) -> Result<Value, String> {
    settings_local_from(root, params, origin)
}

/// `ax_settings` through the MCP tool dispatch, in a build without the
/// `orchestration` feature (SPEC-12 V8). The origin is the local stdio MCP
/// server, or the remote server when the call runs in its caller scope.
#[cfg(not(feature = "orchestration"))]
pub fn settings_tool_local(root: &Path, params: &Value) -> Result<Value, String> {
    settings_local_from(root, params, call_origin())
}

#[cfg(not(feature = "orchestration"))]
fn settings_local_from(root: &Path, params: &Value, origin: Origin) -> Result<Value, String> {
    let machine = Machine {
        path: ax_utils::paths::home_dir().map(|home| home.join(".ax").join("config.json")),
        text: None,
        // No orchestration here; a process that names a run is still one.
        in_run: std::env::var_os("AX_RUN_ID").is_some(),
        origin,
    };
    settings_with(root, params, &machine)
}

/// Why an `orchestration.*` key is refused in a build without the module.
#[cfg(not(feature = "orchestration"))]
fn not_built_in(key: &str) -> String {
    format!("{key}: {NOT_BUILT_IN}")
}

#[cfg(not(feature = "orchestration"))]
use crate::ORCHESTRATION_NOT_BUILT_IN as NOT_BUILT_IN;

#[cfg(feature = "orchestration")]
fn store_unreadable(error: &str) -> String {
    format!(
        "the project store cannot be read ({error}), so it cannot be told whether an agent run \
         asks; the orchestration and learned memory settings are not changed. Try again."
    )
}

/// Runs `ax_settings` for `identity` through the MCP tool dispatch. A run
/// may read the settings but not change the orchestration module (SPEC-05
/// X13: an operator operation) or learned memory. The origin is the local
/// stdio MCP server, or the remote server when the call runs in its caller
/// scope.
#[cfg(feature = "orchestration")]
pub fn settings_tool_as(
    root: &Path,
    params: &Value,
    identity: &ax_orchestrator::gate::Identity,
) -> Result<Value, String> {
    settings_from(root, params, identity, call_origin())
}

#[cfg(feature = "orchestration")]
fn settings_from(
    root: &Path,
    params: &Value,
    identity: &ax_orchestrator::gate::Identity,
    origin: Origin,
) -> Result<Value, String> {
    // The same home the enforcing code reads (`AX_HOME_DIR` first), so the
    // page shows and changes the config that actually applies.
    let machine = Machine {
        path: ax_utils::paths::home_dir().map(|home| home.join(".ax").join("config.json")),
        text: None,
        in_run: !identity.allows(ax_orchestrator::gate::Operation::ChangeModule.class()),
        origin,
    };
    settings_with(root, params, &machine)
}

/// The machine config: where it is, or (in tests) its text.
struct Machine {
    path: Option<std::path::PathBuf>,
    text: Option<String>,
    /// The caller is an agent run: it may read but not change the module.
    in_run: bool,
    /// Where the call comes from; decides who may switch learned memory.
    origin: Origin,
}

impl Machine {
    fn text(&self) -> Option<String> {
        self.text.clone().or_else(|| {
            self.path
                .as_ref()
                .and_then(|path| std::fs::read_to_string(path).ok())
        })
    }
}

/// `global` is the raw text of `~/.ax/config.json`, for tests that only read.
#[cfg(all(test, feature = "orchestration"))]
fn settings_with_global(
    root: &Path,
    params: &Value,
    global: Option<&str>,
) -> Result<Value, String> {
    let machine = Machine {
        path: None,
        text: global.map(str::to_string),
        in_run: false,
        origin: Origin::Cli,
    };
    settings_with(root, params, &machine)
}

fn settings_with(root: &Path, params: &Value, machine: &Machine) -> Result<Value, String> {
    let global = machine.text();
    let mut out = match params
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("get")
    {
        "get" => get(root, global.as_deref(), machine.path.as_deref())?,
        "set" => set(root, params, machine)?,
        other => return Err(format!("unknown action {other:?}: use get or set")),
    };
    if machine.origin == Origin::Remote {
        hide_server_paths(&mut out);
    }
    if machine.origin != Origin::Cli {
        lock_machine_wide_switches(&mut out);
    }
    Ok(out)
}

/// Marks each [`MACHINE_WIDE_SWITCHES`] row of the answer's schema as
/// read-only with [`MACHINE_WIDE_REASON`]: outside the CLI nobody changes
/// them (OD-36).
fn lock_machine_wide_switches(out: &mut Value) {
    let Some(schema) = out.get_mut("schema").and_then(Value::as_array_mut) else {
        return;
    };
    for entry in schema {
        let wide = entry
            .get("key")
            .and_then(Value::as_str)
            .is_some_and(|key| MACHINE_WIDE_SWITCHES.contains(&key));
        if wide {
            entry["readOnly"] = json!(true);
            entry["readOnlyReason"] = json!(MACHINE_WIDE_REASON);
        }
    }
}

/// The first [`MACHINE_WIDE_SWITCHES`] key a `set` names, if any.
fn machine_wide_key(params: &Value) -> Option<&str> {
    if params.get("action").and_then(Value::as_str) != Some("set") {
        return None;
    }
    params
        .get("values")
        .and_then(Value::as_object)?
        .keys()
        .map(String::as_str)
        .find(|key| MACHINE_WIDE_SWITCHES.contains(key))
}

/// The remote server's refusal of an `ax_settings set` that names a
/// machine-wide switch (OD-36), or `None` for any other call. The server
/// answers it with 403 before the tool runs and logs a `denied` row; the
/// tool refuses the same call on its own as well ([`learned_refusal`]).
pub fn remote_machine_wide_refusal(params: &Value) -> Option<String> {
    machine_wide_key(params)
        .map(|key| format!("{REMOTE_MACHINE_WIDE_REFUSAL}: {key} is {MACHINE_WIDE_REASON}"))
}

/// The machine-file rows that name programs, folders or model files on the
/// server machine. A remote answer shows only whether each is set; the
/// `ax settings` CLI on the machine shows the value (P13-C01, SV-F05).
const SERVER_PATH_ROWS: [&str; 3] = [LM_TRAINER_COMMAND, LM_TRAINER_DIR, LM_BASE_MODELS];

/// What a remote answer shows for a [`SERVER_PATH_ROWS`] row that is set.
pub const SET_ON_SERVER: &str = "set on the server machine (not shown remotely)";

/// Replaces the value of each [`SERVER_PATH_ROWS`] row of `out` that is set
/// with [`SET_ON_SERVER`]; a row that is not set stays empty.
fn hide_server_paths(out: &mut Value) {
    let Some(settings) = out.get_mut("settings").and_then(Value::as_object_mut) else {
        return;
    };
    for key in SERVER_PATH_ROWS {
        if let Some(value) = settings.get_mut(key) {
            let set = value.as_str().is_some_and(|text| !text.is_empty());
            *value = json!(if set { SET_ON_SERVER } else { "" });
        }
    }
}

fn get(root: &Path, global: Option<&str>, machine_path: Option<&Path>) -> Result<Value, String> {
    let mut warnings = Vec::new();
    let ship = read_ship(root).unwrap_or_else(|err| {
        warnings.push(err);
        ShipConfig::default()
    });
    let ax_json = read_ax_json(root).unwrap_or_else(|err| {
        warnings.push(err);
        json!({})
    });
    let view = with_local(root, &ax_json);
    let settings = current(&ship, &view, global);
    let mut out = respond(format!("{} settings", settings.len()), settings);
    add_module_status(&mut out, &ax_json, global);
    add_learned_status(&mut out, root, machine_path, &ax_json);
    add_sources(&mut out, root);
    if !warnings.is_empty() {
        out["warnings"] = json!(warnings);
    }
    Ok(out)
}

/// The state of each optional module, as its own code reads it. The admin
/// shows or hides a module's pages from this.
#[cfg(feature = "orchestration")]
fn add_module_status(out: &mut Value, ax_json: &Value, global: Option<&str>) {
    let project = serde_json::to_string(ax_json).ok();
    let status = ax_orchestrator::settings::status_from(global, project.as_deref());
    out["status"]["modules"] = json!({
        "orchestration": {
            "builtIn": true,
            "enabled": status.enabled,
            "reason": status.reason,
            "maxConcurrency": status.max_concurrency,
            "notes": status.notes,
        }
    });
}

/// Built without the `orchestration` feature: the module is not built in,
/// whatever the settings files say (SPEC-12 V8).
#[cfg(not(feature = "orchestration"))]
fn add_module_status(out: &mut Value, _ax_json: &Value, _global: Option<&str>) {
    out["status"]["modules"] = json!({
        "orchestration": {
            "builtIn": false,
            "enabled": false,
            "reason": NOT_BUILT_IN,
            "maxConcurrency": 0,
            "notes": [],
        }
    });
}

/// `status.modules.learnedMemory`: learned memory and training as their own
/// gate code reads them (`ax_knowledge::config::gate_with`,
/// `ax_training::training_gate`, `ax_memory::provider::load_config`) from
/// the machine file at `machine` and the project's `ax.json`. Reads only.
/// The admin shows or hides the Learned Memory pages from this.
fn add_learned_status(out: &mut Value, root: &Path, machine: Option<&Path>, ax_json: &Value) {
    use ax_memory::provider::ProviderKind;
    let providers = ax_memory::provider::load_config(machine, root).config;
    let learned = ax_knowledge::config::gate_with(machine, root);
    let training = ax_training::training_gate(machine, root);
    // The machine's own switches, as the settings rows show them.
    let (layer_on, learned_on, training_on) = {
        let on = |key: &str| out["settings"][key] == json!(true);
        (on(LM_LAYER), on(LM_LEARNED), on(LM_TRAINING))
    };
    let project_off = |pointer: &str| ax_json.pointer(pointer) == Some(&json!(false));
    let reason = if learned.enabled {
        None
    } else if !layer_on {
        Some("the memory provider layer is off on this machine: switch on memoryProviders.enabled")
    } else if !learned_on {
        Some("learned memory is off on this machine: switch on memoryProviders.providers.learned")
    } else if project_off("/memoryProviders/enabled") {
        Some("this project switches the memory provider layer off in its ax.json")
    } else if project_off("/memoryProviders/providers/learned") {
        Some("learned memory is off for this project")
    } else {
        Some("a settings file cannot be used, so learned memory stays off; see the warnings")
    };
    let training_reason = if training.enabled {
        None
    } else if !learned.enabled {
        Some("learned memory is off, so training is off too")
    } else if !training_on {
        Some("training is off on this machine: switch on learnedMemory.training.enabled")
    } else if !training.training_enabled {
        Some("training is off for this project")
    } else {
        training.reason()
    };
    let mut warnings: Vec<String> = Vec::new();
    for warning in learned.warnings.into_iter().chain(training.warnings) {
        if !warnings.contains(&warning) {
            warnings.push(warning);
        }
    }
    let kinds: Vec<&str> = ProviderKind::ALL
        .into_iter()
        .filter(|kind| providers.kind_enabled(*kind))
        .map(ProviderKind::as_str)
        .collect();
    let order: Vec<&str> = providers.order.iter().map(|kind| kind.as_str()).collect();
    out["status"]["modules"]["learnedMemory"] = json!({
        "enabled": learned.enabled,
        "reason": reason,
        "training": { "enabled": training.enabled, "reason": training_reason },
        "providers": {
            "enabled": providers.enabled,
            "kinds": kinds,
            "order": order,
            "timeoutMs": providers.timeout_ms,
        },
        "warnings": warnings,
    });
}

/// The machine config as a JSON object. A file that does not parse is never
/// replaced: saving would drop its other settings.
fn machine_root(text: Option<&str>) -> Result<Value, String> {
    match text {
        None => Ok(json!({})),
        Some(text) if text.trim().is_empty() => Ok(json!({})),
        Some(text) => match serde_json::from_str::<Value>(text) {
            Ok(value) if value.is_object() => Ok(value),
            _ => Err(
                "~/.ax/config.json is not a JSON object; fix it before changing machine settings"
                    .into(),
            ),
        },
    }
}

/// The path of a writable machine key in `~/.ax/config.json`.
fn machine_field(key: &str) -> Option<&'static [&'static str]> {
    MACHINE_KEYS
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, path)| *path)
}

/// Why a learned memory or training key cannot be changed by this caller.
fn learned_refusal(key: &str, machine: &Machine) -> Option<String> {
    if machine.in_run {
        return Some(format!(
            "{key}: an agent run cannot change the learned memory settings; a person changes them with `ax settings set` on the server"
        ));
    }
    // OD-36: the switches every project on the machine shares.
    if machine.origin != Origin::Cli && MACHINE_WIDE_SWITCHES.contains(&key) {
        return Some(format!("{key}: {MACHINE_WIDE_REASON}"));
    }
    match machine.origin {
        Origin::Cli | Origin::Remote => None,
        Origin::LocalMcp => Some(format!(
            "{key}: learned memory and training are switched only with `ax settings set` on this machine, or for this project in AX Admin (admin grant), not through the local MCP server"
        )),
    }
}

fn set(root: &Path, params: &Value, machine: &Machine) -> Result<Value, String> {
    let values = match params.get("values") {
        Some(Value::Object(values)) if !values.is_empty() => values,
        Some(Value::Object(_)) | None | Some(Value::Null) => return Err("no settings given".into()),
        Some(_) => return Err("values must be an object of setting key to value".into()),
    };
    #[cfg(not(feature = "orchestration"))]
    if let Some(key) = values.keys().find(|key| key.starts_with("orchestration.")) {
        return Err(not_built_in(key));
    }
    if machine.in_run && values.keys().any(|key| key.starts_with("orchestration.")) {
        return Err("an agent run cannot change the orchestration settings; a person changes them under Settings > Optional modules".into());
    }
    if let Some(problem) = values
        .keys()
        .filter(|key| is_learned(key))
        .find_map(|key| learned_refusal(key, machine))
    {
        return Err(problem);
    }
    let _one_writer = WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // A file that does not parse is never overwritten: saving would drop its content.
    let mut ship = read_ship(root)?;
    let mut ax_json = read_ax_json(root)?;
    let read_ax_json_text = serde_json::to_string(&ax_json).map_err(|e| e.to_string())?;
    let global_before = machine.text();
    let touches_machine = values.keys().any(|key| machine_field(key).is_some());
    let mut machine_json = if touches_machine {
        if machine.path.is_none() {
            return Err("no machine config file: the home folder is unknown".into());
        }
        machine_root(global_before.as_deref())?
    } else {
        json!({})
    };
    // Personal keys (the context budget) live in `.ax/settings.json`, which wins
    // over ax.json; a folder without `.ax/` keeps them in ax.json.
    let personal = ax_usage::local_settings::local_settings_path(root).is_some();
    let mut local = Value::Object(ax_usage::local_settings::read_local(root));
    let before = current(&ship, &with_local(root, &ax_json), global_before.as_deref());
    for (key, value) in values {
        if machine_field(key).is_some() {
            apply_machine(key, value, &mut machine_json)?;
        } else if personal && key == BUDGET {
            set_budget(key, value, &mut local)?;
        } else {
            apply(key, value, &mut ship, &mut ax_json)?;
        }
    }
    let global_after = if touches_machine {
        Some(serde_json::to_string(&machine_json).map_err(|e| e.to_string())?)
    } else {
        global_before.clone()
    };
    let global = global_after.as_deref();
    let mut view = ax_json.clone();
    if let (Some(view), Some(local)) = (view.as_object_mut(), local.as_object()) {
        if personal {
            // The stored ax.json value is moved out on save; the local one decides.
            if let Some(context) = view.get_mut("context").and_then(Value::as_object_mut) {
                context.remove("budgetTokens");
            }
        }
        ax_usage::local_settings::overlay(view, local);
    }
    let after = current(&ship, &view, global);
    if before.get(WEB_PORT) != after.get(WEB_PORT) {
        let listening = before
            .get(WEB_PORT)
            .and_then(Value::as_u64)
            .and_then(|port| u16::try_from(port).ok())
            .is_some_and(port_in_use);
        if listening {
            return Err(format!(
                "{WEB_PORT} cannot change while a program listens on the current port; stop that program on the server machine first"
            ));
        }
    }
    let changed: Vec<&str> = SCHEMA
        .iter()
        .map(|def| def.key)
        .filter(|key| before.get(*key) != after.get(*key))
        .collect();
    let ax_text = serde_json::to_string_pretty(&ax_json).map_err(|e| e.to_string())? + "\n";
    // ax.json is written last, under its lock and only when unchanged. Check it
    // before any other file is written, so a concurrent edit refuses the whole
    // set instead of leaving the machine config saved and ax.json not.
    let local_changed = personal && changed.contains(&BUDGET);
    let in_ax_json = |key: &&str| in_ax_json(key) && !(personal && *key == BUDGET);
    if changed.iter().any(in_ax_json) {
        let now = serde_json::to_string(&read_ax_json(root)?).map_err(|e| e.to_string())?;
        if now != read_ax_json_text {
            return Err(
                "ax.json changed while the settings were saved; load them again and retry".into(),
            );
        }
    }
    // Renaming the rules folder moves it on disk. That can still fail (a
    // folder with the new name exists), so it goes first: when it fails,
    // nothing else is saved.
    if changed.contains(&POLICY_DIR) {
        let name = after.get(POLICY_DIR).and_then(Value::as_str).unwrap_or("");
        ax_policy::set_agents_dir(root, name)
            .map_err(|problem| format!("{POLICY_DIR} {problem}"))?;
    }
    let machine_changed: Vec<(&str, &[&str])> = changed
        .iter()
        .filter_map(|key| machine_field(key).map(|path| (*key, path)))
        .collect();
    if !machine_changed.is_empty() {
        let path = machine.path.as_deref().ok_or("no machine config file")?;
        save_machine(path, &machine_changed, &after)?;
    }
    if changed.iter().any(|key| in_ship_toml(key)) {
        ax_remote::save_ship_config(root, &ship)?;
    }
    if changed.iter().any(in_ax_json) {
        // The rename above wrote the folder name to ax.json itself: that is
        // this set's own change, so the file as it is now is the baseline.
        let baseline = if changed.contains(&POLICY_DIR) {
            serde_json::to_string(&read_ax_json(root)?).map_err(|e| e.to_string())?
        } else {
            read_ax_json_text
        };
        if let Err(problem) = save_ax_json(root, &baseline, ax_text) {
            // Another process wrote ax.json after the check: put the machine
            // keys back exactly as they were stored. (A rules-folder rename and
            // ship.toml, written above, are not rolled back.)
            if !machine_changed.is_empty() {
                if let Some(path) = machine.path.as_deref() {
                    let prior = machine_root(global_before.as_deref()).ok();
                    if let Err(undo) = restore_machine(path, &machine_changed, prior.as_ref()) {
                        return Err(format!(
                            "{problem}; the machine settings could not be restored: {undo}"
                        ));
                    }
                }
            }
            return Err(problem);
        }
    }
    if local_changed {
        let tokens = after.get(BUDGET).and_then(Value::as_u64);
        ax_usage::local_settings::edit_personal(root, |obj| {
            match tokens {
                Some(tokens) => {
                    obj.entry("context")
                        .or_insert_with(|| json!({}))
                        .as_object_mut()
                        .ok_or("context is not an object")?
                        .insert("budgetTokens".into(), json!(tokens));
                }
                None => {
                    if let Some(context) = obj.get_mut("context").and_then(Value::as_object_mut) {
                        context.remove("budgetTokens");
                    }
                }
            }
            Ok(())
        })?;
    }
    let text = if changed.is_empty() {
        "No changes".to_string()
    } else {
        format!("Changed: {}", changed.join(", "))
    };
    let mut out = respond(text, after);
    out["changed"] = json!(changed);
    add_module_status(&mut out, &ax_json, global);
    add_learned_status(&mut out, root, machine.path.as_deref(), &ax_json);
    add_sources(&mut out, root);
    Ok(out)
}

/// How errors name the machine config.
const MACHINE_LABEL: &str = "~/.ax/config.json";

/// ax.json with the personal keys of `.ax/settings.json` laid over it.
fn with_local(root: &Path, ax_json: &Value) -> Value {
    let mut view = ax_json.clone();
    let local = ax_usage::local_settings::read_local(root);
    if let Some(map) = view.as_object_mut() {
        ax_usage::local_settings::overlay(map, &local);
    }
    view
}

/// Where each personal setting comes from: `.ax/settings.json`, `ax.json` or the default.
fn add_sources(out: &mut Value, root: &Path) {
    out["sources"] = json!({
        BUDGET: ax_usage::local_settings::source_of(root, BUDGET).label(),
    });
}

/// Writes the changed machine keys into `~/.ax/config.json` under its lock,
/// on the file as it is now: every other key, and a change another writer
/// made meanwhile, stays. Switching the orchestration module on records
/// `enabledAt`.
fn save_machine(
    path: &Path,
    changed: &[(&str, &[&str])],
    after: &Map<String, Value>,
) -> Result<(), String> {
    let mut refusal: Option<String> = None;
    let result = ax_utils::update_locked(path, |current| {
        let text = current.map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        let mut root = match machine_root(text.as_deref()) {
            Ok(root) => root,
            Err(problem) => {
                refusal = Some(problem.clone());
                return Err(std::io::Error::other(problem));
            }
        };
        #[cfg(feature = "orchestration")]
        let was_on = root.pointer("/orchestration/enabled") == Some(&json!(true));
        for (key, fields) in changed {
            let Some((field, parents)) = fields.split_last() else {
                continue;
            };
            let section = match object_path(&mut root, parents, MACHINE_LABEL) {
                Ok(section) => section,
                Err(problem) => {
                    refusal = Some(problem.clone());
                    return Err(std::io::Error::other(problem));
                }
            };
            match after.get(*key).cloned().unwrap_or(Value::Null) {
                Value::Null => {
                    section.remove(*field);
                }
                Value::String(text) if text.is_empty() => {
                    section.remove(*field);
                }
                value => {
                    section.insert((*field).to_string(), value);
                }
            }
        }
        #[cfg(feature = "orchestration")]
        if !was_on && root.pointer("/orchestration/enabled") == Some(&json!(true)) {
            if let Some(section) = root
                .pointer_mut("/orchestration")
                .and_then(Value::as_object_mut)
            {
                section.insert("enabledAt".into(), json!(ax_orchestrator::runs::now_ms()));
            }
        }
        let body = serde_json::to_string_pretty(&root).map_err(std::io::Error::other)? + "\n";
        Ok(Some(body.into_bytes()))
    });
    if let Some(problem) = refusal {
        return Err(problem);
    }
    result
        .map(|_| ())
        .map_err(|e| format!("{MACHINE_LABEL}: {e}"))
}

/// Puts the changed machine keys, and `orchestration.enabledAt` when the
/// orchestration switch is among them, back to their raw stored values in
/// `prior` (the whole machine config before the set); a field that was
/// absent is removed again, and an object the set made for it goes again
/// once it is empty.
fn restore_machine(
    path: &Path,
    changed: &[(&str, &[&str])],
    prior: Option<&Value>,
) -> Result<(), String> {
    let result = ax_utils::update_locked(path, |current| {
        let text = current.map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        let mut root = machine_root(text.as_deref()).map_err(std::io::Error::other)?;
        // `enabledAt` is only stamped by a set that switches the module on.
        let stamped = changed.iter().any(|(key, _)| *key == ORCH_ENABLED);
        let enabled_at: &[&str] = &["orchestration", "enabledAt"];
        let paths = changed
            .iter()
            .map(|(_, path)| *path)
            .chain(stamped.then_some(enabled_at));
        for fields in paths {
            let Some((field, parents)) = fields.split_last() else {
                continue;
            };
            let stored = prior.and_then(|prior| prior.pointer(&pointer_of(fields)));
            let section =
                object_path(&mut root, parents, MACHINE_LABEL).map_err(std::io::Error::other)?;
            match stored {
                Some(value) => {
                    section.insert((*field).to_string(), value.clone());
                }
                None => {
                    section.remove(*field);
                }
            }
            prune_made(&mut root, parents, prior);
        }
        let body = serde_json::to_string_pretty(&root).map_err(std::io::Error::other)? + "\n";
        Ok(Some(body.into_bytes()))
    });
    result
        .map(|_| ())
        .map_err(|e| format!("{MACHINE_LABEL}: {e}"))
}

/// The JSON pointer of a path of object keys.
fn pointer_of(path: &[&str]) -> String {
    path.iter().map(|name| format!("/{name}")).collect()
}

/// The object at `parents` in `doc`, made where it is missing. `label`
/// names the file in an error.
fn object_path<'a>(
    doc: &'a mut Value,
    parents: &[&str],
    label: &str,
) -> Result<&'a mut Map<String, Value>, String> {
    let mut walked: Vec<&str> = Vec::with_capacity(parents.len());
    let mut current = doc
        .as_object_mut()
        .ok_or_else(|| format!("{label} is not a JSON object"))?;
    for name in parents {
        walked.push(*name);
        current = current
            .entry(*name)
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .ok_or_else(|| {
                format!(
                    "{label}: {} is not a JSON object; fix it first",
                    walked.join(".")
                )
            })?;
    }
    Ok(current)
}

/// Removes the objects at `parents`, innermost first, that are empty now
/// and did not exist in `prior`: a restore leaves no object the set made.
fn prune_made(root: &mut Value, parents: &[&str], prior: Option<&Value>) {
    for depth in (1..=parents.len()).rev() {
        let pointer = pointer_of(&parents[..depth]);
        let existed = prior.is_some_and(|prior| prior.pointer(&pointer).is_some());
        let empty = root
            .pointer(&pointer)
            .and_then(Value::as_object)
            .is_some_and(Map::is_empty);
        if existed || !empty {
            return;
        }
        if let Some(holder) = root
            .pointer_mut(&pointer_of(&parents[..depth - 1]))
            .and_then(Value::as_object_mut)
        {
            holder.remove(parents[depth - 1]);
        }
    }
}

/// Replaces `ax.json` atomically under the lock its other writers use, and
/// only when it still holds what this `set` read: a change made meanwhile is
/// never lost.
fn save_ax_json(root: &Path, read: &str, text: String) -> Result<(), String> {
    let path = root.join("ax.json");
    let lock = root.join(".ax").join("ax.json.lock");
    let mut refusal: Option<String> = None;
    let result = ax_utils::update_locked_at(&path, &lock, |current| {
        let now = match current {
            None => json!({}),
            Some(bytes) => serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null),
        };
        let now = if now.is_null() { json!({}) } else { now };
        if serde_json::to_string(&now).ok().as_deref() != Some(read) {
            let problem =
                "ax.json changed while the settings were saved; load them again and retry"
                    .to_string();
            refusal = Some(problem.clone());
            return Err(std::io::Error::other(problem));
        }
        Ok(Some(text.into_bytes()))
    });
    if let Some(problem) = refusal {
        return Err(problem);
    }
    result.map(|_| ()).map_err(|e| format!("ax.json: {e}"))
}

/// Validates one machine key and sets it at its path in `root`.
fn apply_machine(key: &str, value: &Value, root: &mut Value) -> Result<(), String> {
    let path = machine_field(key).ok_or_else(|| format!("unknown setting {key:?}"))?;
    let stored = if is_learned(key) {
        json!(boolean(key, value)?)
    } else {
        orchestration_value(key, value)?
    };
    let Some((field, parents)) = path.split_last() else {
        return Err(format!("unknown setting {key:?}"));
    };
    object_path(root, parents, MACHINE_LABEL)?.insert((*field).to_string(), stored);
    Ok(())
}

/// Validates one machine key of the orchestration module.
#[cfg(feature = "orchestration")]
fn orchestration_value(key: &str, value: &Value) -> Result<Value, String> {
    use ax_orchestrator::settings::{MAX_CONCURRENCY, MAX_COST_USD, MAX_TURNS, TIMEOUT_RANGE};
    Ok(match key {
        ORCH_ENABLED | ORCH_AUTO_START => json!(boolean(key, value)?),
        ORCH_MAX => json!(whole(key, value, 1, u64::from(MAX_CONCURRENCY))?),
        ORCH_RUNTIME => json!(one_of(key, value, RUNTIME_OPTIONS)?),
        ORCH_TIMEOUT => json!(whole(key, value, TIMEOUT_RANGE.0, TIMEOUT_RANGE.1)?),
        ORCH_TURNS if value.is_null() => Value::Null,
        ORCH_TURNS => json!(whole(key, value, 1, u64::from(MAX_TURNS))?),
        ORCH_COST | ORCH_MONTHLY if value.is_null() => Value::Null,
        ORCH_COST | ORCH_MONTHLY => json!(money(key, value, MAX_COST_USD)?),
        _ => return Err(format!("unknown setting {key:?}")),
    })
}

/// Built without the `orchestration` feature every `orchestration.*` key is
/// refused; `set` refuses them before this.
#[cfg(not(feature = "orchestration"))]
fn orchestration_value(key: &str, _value: &Value) -> Result<Value, String> {
    Err(not_built_in(key))
}

#[cfg(feature = "orchestration")]
fn whole(key: &str, value: &Value, min: u64, max: u64) -> Result<u64, String> {
    value
        .as_u64()
        .filter(|n| (min..=max).contains(n))
        .ok_or_else(|| format!("{key} must be a whole number from {min} to {max}"))
}

/// An amount in US dollars: above 0, at most `max`, to the cent.
#[cfg(feature = "orchestration")]
fn money(key: &str, value: &Value, max: f64) -> Result<f64, String> {
    value
        .as_f64()
        .filter(|n| n.is_finite() && *n >= 0.01 && *n <= max)
        .map(|n| (n * 100.0).round() / 100.0)
        .ok_or_else(|| {
            format!("{key} must be an amount in US dollars from 0.01 to {max}, or null for none")
        })
}

fn respond(text: String, settings: Map<String, Value>) -> Value {
    let embed = ax_memory::embed::embed_status();
    json!({
        "text": text,
        "settings": settings,
        "schema": schema_json(),
        "status": { "embeddings": { "backend": embed.backend, "model": embed.model } },
    })
}

/// Whether a program on this machine accepts connections on `port`. The
/// Command Center refuses a new dashboard port while it runs on the old one.
fn port_in_use(port: u16) -> bool {
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    std::net::TcpStream::connect_timeout(&address, std::time::Duration::from_millis(300)).is_ok()
}

fn in_ship_toml(key: &str) -> bool {
    key != BUDGET
        && key != LANGUAGE
        && !key.starts_with("policy.")
        && !key.starts_with("chat.")
        && !key.starts_with("neural.")
        && !key.starts_with("orchestration.")
        && !is_learned(key)
}

fn in_ax_json(key: &str) -> bool {
    !in_ship_toml(key) && machine_field(key).is_none()
}

fn ship_path(root: &Path) -> std::path::PathBuf {
    root.join(".ax").join("ship.toml")
}

fn read_ship(root: &Path) -> Result<ShipConfig, String> {
    match std::fs::read_to_string(ship_path(root)) {
        Ok(text) => toml::from_str(&text)
            .map_err(|_| ".ax/ship.toml is not valid; fix it before changing settings".to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(ShipConfig::default()),
        Err(e) => Err(format!(".ax/ship.toml: {e}")),
    }
}

fn read_ax_json(root: &Path) -> Result<Value, String> {
    match std::fs::read_to_string(root.join("ax.json")) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(value) if value.is_object() => Ok(value),
            _ => Err("ax.json is not a JSON object; fix it before changing settings".into()),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(e) => Err(format!("ax.json: {e}")),
    }
}

fn current(ship: &ShipConfig, ax_json: &Value, global: Option<&str>) -> Map<String, Value> {
    let azdo = ship.remote.azure_devops.as_ref();
    let field = |pick: fn(&AzureDevOpsSection) -> &String, default: &str| {
        json!(azdo.map(pick).map_or(default, String::as_str))
    };
    let project = serde_json::to_string(ax_json).ok();
    // An invalid stored code reads as English, the value preflight falls back to as well.
    let language = ax_core::review_language::resolve_review_language(project.as_deref(), global)
        .map_or("en", |lang| lang.code);
    let mut map = Map::new();
    map.insert(VERBOSE.into(), json!(ship.ui.verbose_mcp));
    map.insert(
        BUDGET.into(),
        ax_json
            .pointer("/context/budgetTokens")
            .filter(|v| v.is_u64())
            .cloned()
            .unwrap_or(Value::Null),
    );
    map.insert(TIMEZONE.into(), json!(ship.ui.timezone));
    map.insert(LANGUAGE.into(), json!(language));
    map.insert(BRANCH.into(), json!(ship.ship.target_branch));
    map.insert(RUNNER.into(), json!(ship.quality_gate.tests.runner));
    map.insert(INDEX_MODE.into(), json!(ship.quality_gate.index_mode));
    // A config that never named a provider holds an empty string; the loader's default applies.
    let provider = match ship.remote.provider.as_str() {
        "" => "azure_devops",
        named => named,
    };
    map.insert(PROVIDER.into(), json!(provider));
    map.insert(AZDO_ORG.into(), field(|s| &s.org, ""));
    map.insert(AZDO_PROJECT.into(), field(|s| &s.project, ""));
    map.insert(AZDO_REPO.into(), field(|s| &s.repo_id, ""));
    map.insert(
        AZDO_TOKEN_ENV.into(),
        field(|s| &s.token_env, DEFAULT_AZDO_TOKEN_ENV),
    );
    map.insert(WEB_PORT.into(), json!(ship.ship.web_port));
    map.insert(GIT_ROOTS.into(), json!(ship.ship.git_roots.join("\n")));
    // The policy engine reads these from the project's ax.json, then from the
    // global config; the same order applies here.
    let global_policy = global
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .and_then(|config| config.get("policy").cloned());
    let layers = [ax_json.get("policy"), global_policy.as_ref()];
    let review = layers
        .iter()
        .find_map(|layer| {
            layer
                .and_then(|p| p.get("requireReview"))
                .and_then(Value::as_bool)
        })
        .unwrap_or(false);
    let storage = layers
        .iter()
        .find_map(|layer| {
            layer
                .and_then(|p| p.get("storage"))
                .and_then(Value::as_str)
                .and_then(ax_policy::PolicyStorage::parse)
        })
        .unwrap_or(ax_policy::PolicyStorage::Files);
    let agents_dir = ax_json
        .pointer("/policy/agentsDir")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .and_then(|name| ax_policy::validate_agents_dir_name(name).ok())
        .unwrap_or_else(|| ".agents".to_string());
    map.insert(
        POLICY_SYNC.into(),
        json!(ax_json
            .get("policySync")
            .and_then(Value::as_bool)
            .unwrap_or(false)),
    );
    map.insert(POLICY_REVIEW.into(), json!(review));
    map.insert(POLICY_STORAGE.into(), json!(storage.as_str()));
    map.insert(POLICY_DIR.into(), json!(agents_dir));
    let global_json = global.and_then(|text| serde_json::from_str::<Value>(text).ok());
    let style = ax_policy::emoji::EmojiStyle::from_layers(&[Some(ax_json), global_json.as_ref()]);
    map.insert(CHAT_EMOJI.into(), json!(style.mode.as_str()));
    map.insert(CHAT_MOMENTS.into(), style.moments_json());
    // Read by the code that enforces them, so an invalid stored value shows
    // as the default that actually applies.
    let neural = ax_neural::config::from_ax_json(ax_json);
    map.insert(NEURAL_FEEDBACK.into(), json!(neural.feedback_collection));
    map.insert(NEURAL_PREDICTION.into(), json!(neural.prediction_enabled));
    map.insert(NEURAL_CONFIDENCE.into(), json!(neural.minimum_confidence));
    map.insert(NEURAL_GRAPH.into(), json!(neural.graph_enabled));
    map.insert(NEURAL_SEMANTIC.into(), json!(neural.semantic_enabled));
    // The orchestration module, read by the same code that enforces it. A
    // build without it has no `orchestration.*` setting (SPEC-12 V8).
    #[cfg(feature = "orchestration")]
    current_orchestration(&mut map, global, project.as_deref());
    current_learned(&mut map, global, ax_json);
    map
}

/// The learned memory and training rows. The machine switches show the
/// machine file alone, read by the same resolvers the gate code uses; the
/// project rows show whether `ax.json` restricts; the read-only rows show
/// the effective values (machine, lowered by the project).
fn current_learned(map: &mut Map<String, Value>, global: Option<&str>, ax_json: &Value) {
    let machine = global
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .filter(Value::is_object);
    let machine = machine.as_ref();
    let layer = ax_memory::provider::resolve_config(
        machine.and_then(|doc| doc.get(ax_memory::provider::CONFIG_KEY)),
        None,
    )
    .config;
    map.insert(LM_LAYER.into(), json!(layer.enabled));
    map.insert(LM_LEARNED.into(), json!(layer.providers.learned));
    map.insert(
        LM_TRAINING.into(),
        json!(
            ax_training::resolve_training_config(machine, None)
                .config
                .enabled
        ),
    );
    // A project only restricts: anything but `true` or nothing is off.
    let allows = |pointer: &str| matches!(ax_json.pointer(pointer), None | Some(Value::Bool(true)));
    map.insert(
        LM_PROJECT_LEARNED.into(),
        json!(allows("/memoryProviders/providers/learned")),
    );
    map.insert(
        LM_PROJECT_TRAINING.into(),
        json!(allows("/learnedMemory/training/enabled")),
    );
    let training = ax_training::resolve_training_config(machine, Some(ax_json)).config;
    let trainer = training.trainer.as_ref();
    map.insert(
        LM_TRAINER_COMMAND.into(),
        json!(trainer.map(|t| t.command.join("\n")).unwrap_or_default()),
    );
    map.insert(
        LM_TRAINER_DIR.into(),
        json!(trainer
            .and_then(|t| t.working_dir.as_ref())
            .map(|dir| dir.display().to_string())
            .unwrap_or_default()),
    );
    let models: Vec<String> = training
        .base_models
        .iter()
        .map(|model| format!("{}@{}", model.id, model.revision))
        .collect();
    map.insert(LM_BASE_MODELS.into(), json!(models.join("\n")));
    map.insert(LM_EXTERNAL.into(), json!(training.allow_external_training));
    let limits = training.limits;
    map.insert(LM_MAX_MEMORY.into(), json!(limits.max_memory_mb));
    map.insert(LM_MAX_JOBS.into(), json!(limits.max_parallel_jobs));
    map.insert(LM_MAX_WALL.into(), json!(limits.max_wall_seconds));
    map.insert(LM_MAX_OUTPUT.into(), json!(limits.max_output_bytes));
    map.insert(LM_CANCEL_GRACE.into(), json!(limits.cancel_grace_seconds));
    let store = ax_knowledge::config::resolve_limits(machine, Some(ax_json)).limits;
    map.insert(LM_MAX_RECORDS.into(), json!(store.max_records));
    map.insert(LM_MAX_DB.into(), json!(store.max_database_bytes));
    map.insert(LM_RETENTION.into(), json!(store.invalidated_retention_days));
    map.insert(LM_BATCH.into(), json!(store.batch_size));
    let dataset = ax_knowledge::config::resolve_dataset_limits(machine, Some(ax_json)).limits;
    map.insert(
        LM_MAX_REFLECTIONS.into(),
        json!(dataset.max_reflections_per_build),
    );
}

#[cfg(feature = "orchestration")]
fn current_orchestration(
    map: &mut Map<String, Value>,
    global: Option<&str>,
    project: Option<&str>,
) {
    let module = ax_orchestrator::settings::status_from(global, project);
    let m = &module.machine;
    map.insert(ORCH_ENABLED.into(), json!(m.enabled));
    map.insert(ORCH_AUTO_START.into(), json!(m.auto_start));
    map.insert(ORCH_MAX.into(), json!(m.max_concurrency));
    map.insert(
        ORCH_RUNTIME.into(),
        json!(m.default_runtime.clone().unwrap_or_default()),
    );
    map.insert(ORCH_TIMEOUT.into(), json!(m.default_timeout_secs));
    map.insert(ORCH_TURNS.into(), json!(m.default_max_turns));
    map.insert(ORCH_COST.into(), json!(m.default_max_cost_usd));
    map.insert(ORCH_MONTHLY.into(), json!(m.monthly_limit_usd));
    map.insert(
        ORCH_PROJECT.into(),
        json!(module.project.enabled.unwrap_or(true)),
    );
    map.insert(
        ORCH_PROJECT_MAX.into(),
        json!(module.project.max_concurrency),
    );
}

fn apply(
    key: &str,
    value: &Value,
    ship: &mut ShipConfig,
    ax_json: &mut Value,
) -> Result<(), String> {
    match key {
        VERBOSE => ship.ui.verbose_mcp = boolean(key, value)?,
        BUDGET => set_budget(key, value, ax_json)?,
        TIMEZONE => ship.ui.timezone = timezone(key, value)?,
        LANGUAGE => {
            let code = one_of(key, value, ax_core::review_language::REVIEW_LANGUAGES)?;
            object_at(ax_json, "reviews")?.insert("commentLanguage".into(), json!(code));
        }
        BRANCH => ship.ship.target_branch = branch(key, value)?,
        RUNNER => ship.quality_gate.tests.runner = line(key, value, false)?,
        INDEX_MODE => ship.quality_gate.index_mode = one_of(key, value, INDEX_MODES)?,
        PROVIDER => ship.remote.provider = one_of(key, value, PROVIDERS)?,
        AZDO_ORG => azdo(ship).org = line(key, value, true)?,
        AZDO_PROJECT => azdo(ship).project = line(key, value, true)?,
        AZDO_REPO => azdo(ship).repo_id = line(key, value, true)?,
        AZDO_TOKEN_ENV => azdo(ship).token_env = env_name(key, value)?,
        WEB_PORT => ship.ship.web_port = port(key, value)?,
        GIT_ROOTS => return Err(format!("{key} is read-only")),
        POLICY_DIR => {
            // The policy engine's own rule: one folder name, never `.ax` or `.git`.
            let name = ax_policy::validate_agents_dir_name(text(key, value)?)
                .map_err(|problem| format!("{key} {problem}"))?;
            object_at(ax_json, "policy")?.insert("agentsDir".into(), json!(name));
        }
        POLICY_SYNC => {
            let on = boolean(key, value)?;
            ax_json
                .as_object_mut()
                .ok_or_else(|| "ax.json is not a JSON object".to_string())?
                .insert("policySync".into(), json!(on));
        }
        POLICY_REVIEW => {
            let on = boolean(key, value)?;
            object_at(ax_json, "policy")?.insert("requireReview".into(), json!(on));
        }
        POLICY_STORAGE => {
            let mode = one_of(key, value, STORAGES)?;
            object_at(ax_json, "policy")?.insert("storage".into(), json!(mode));
        }
        CHAT_EMOJI => {
            let mode = one_of(key, value, ax_policy::emoji::EmojiMode::OPTIONS)?;
            object_at(ax_json, "chat")?.insert("emoji".into(), json!(mode));
        }
        CHAT_MOMENTS => set_moments(key, value, ax_json)?,
        NEURAL_FEEDBACK => {
            let on = boolean(key, value)?;
            neural_section(ax_json, "learning")?.insert("feedback_collection".into(), json!(on));
        }
        NEURAL_PREDICTION => {
            let on = boolean(key, value)?;
            neural_section(ax_json, "prediction")?.insert("enabled".into(), json!(on));
        }
        NEURAL_CONFIDENCE => {
            let share = value
                .as_f64()
                .filter(|share| (0.0..=1.0).contains(share))
                .ok_or_else(|| format!("{key} must be a number from 0 to 1"))?;
            neural_section(ax_json, "prediction")?
                .insert("minimum_confidence".into(), json!(share));
        }
        NEURAL_GRAPH => {
            let on = boolean(key, value)?;
            neural_section(ax_json, "graph")?.insert("enabled".into(), json!(on));
        }
        NEURAL_SEMANTIC => {
            let on = boolean(key, value)?;
            neural_section(ax_json, "semantic")?.insert("enabled".into(), json!(on));
        }
        #[cfg(feature = "orchestration")]
        ORCH_PROJECT => {
            let on = boolean(key, value)?;
            let section = object_at(ax_json, "orchestration")?;
            // Back on after an off period: runs queued before it do not start.
            if on && section.get("enabled") == Some(&json!(false)) {
                section.insert("enabledAt".into(), json!(ax_orchestrator::runs::now_ms()));
            }
            section.insert("enabled".into(), json!(on));
        }
        #[cfg(feature = "orchestration")]
        ORCH_PROJECT_MAX => {
            let limit = if value.is_null() {
                Value::Null
            } else {
                json!(whole(
                    key,
                    value,
                    1,
                    u64::from(ax_orchestrator::settings::MAX_CONCURRENCY)
                )?)
            };
            let section = object_at(ax_json, "orchestration")?;
            if limit.is_null() {
                section.remove("maxConcurrency");
            } else {
                section.insert("maxConcurrency".into(), limit);
            }
        }
        LM_PROJECT_LEARNED => restrict(
            ax_json,
            &["memoryProviders", "providers", "learned"],
            boolean(key, value)?,
        )?,
        LM_PROJECT_TRAINING => restrict(
            ax_json,
            &["learnedMemory", "training", "enabled"],
            boolean(key, value)?,
        )?,
        other if LEARNED_READ_ONLY.contains(&other) => {
            return Err(format!(
                "{other} is read-only: it is set only in ~/.ax/config.json on the server machine"
            ));
        }
        other => return Err(format!("unknown setting {other:?}")),
    }
    Ok(())
}

fn azdo(ship: &mut ShipConfig) -> &mut AzureDevOpsSection {
    ship.remote
        .azure_devops
        .get_or_insert_with(|| AzureDevOpsSection {
            org: String::new(),
            project: String::new(),
            repo_id: String::new(),
            token_env: DEFAULT_AZDO_TOKEN_ENV.into(),
        })
}

fn object_at<'a>(ax_json: &'a mut Value, name: &str) -> Result<&'a mut Map<String, Value>, String> {
    ax_json
        .as_object_mut()
        .ok_or_else(|| "ax.json is not a JSON object".to_string())?
        .entry(name)
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| format!("ax.json {name} is not a JSON object"))
}

/// A project restriction at `path` in `ax.json`: off writes `false`; on
/// removes the restriction (a project never switches on what the machine
/// has off), and the objects that held only it.
fn restrict(ax_json: &mut Value, path: &[&str], allow: bool) -> Result<(), String> {
    let Some((field, parents)) = path.split_last() else {
        return Ok(());
    };
    if !allow {
        object_path(ax_json, parents, "ax.json")?.insert((*field).to_string(), json!(false));
        return Ok(());
    }
    let Some(section) = ax_json
        .pointer_mut(&pointer_of(parents))
        .and_then(Value::as_object_mut)
    else {
        return Ok(());
    };
    section.remove(*field);
    prune_made(ax_json, parents, None);
    Ok(())
}

/// The object `neural.<name>` of `ax.json`, made when it is absent. Every
/// other key of the `neural` section stays as it is.
fn neural_section<'a>(
    ax_json: &'a mut Value,
    name: &str,
) -> Result<&'a mut Map<String, Value>, String> {
    object_at(ax_json, "neural")?
        .entry(name)
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| format!("ax.json neural.{name} is not a JSON object"))
}

fn set_budget(key: &str, value: &Value, ax_json: &mut Value) -> Result<(), String> {
    if value.is_null() {
        if let Some(context) = ax_json.get_mut("context").and_then(Value::as_object_mut) {
            context.remove("budgetTokens");
        }
        return Ok(());
    }
    let tokens = value
        .as_u64()
        .filter(|tokens| (MIN_BUDGET..=MAX_BUDGET).contains(tokens))
        .ok_or_else(|| {
            format!("{key} must be a whole number from {MIN_BUDGET} to {MAX_BUDGET}, or null for the default")
        })?;
    object_at(ax_json, "context")?.insert("budgetTokens".into(), json!(tokens));
    Ok(())
}

/// `chat.emojiMoments`: a map of moment to one emoji, merged into the stored
/// one; `null` goes back to the defaults.
fn set_moments(key: &str, value: &Value, ax_json: &mut Value) -> Result<(), String> {
    let chat = object_at(ax_json, "chat")?;
    let given = match value {
        Value::Null => {
            chat.remove("emojiMoments");
            return Ok(());
        }
        Value::Object(given) => given,
        _ => {
            return Err(format!(
                "{key} must be an object of moment to emoji, or null"
            ))
        }
    };
    let known: Vec<&str> = ax_policy::emoji::MOMENTS.iter().map(|m| m.0).collect();
    let mut stored = chat
        .get("emojiMoments")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for (moment, emoji) in given {
        if !known.contains(&moment.as_str()) {
            return Err(format!(
                "{key}: unknown moment {moment:?}: use {}",
                known.join(", ")
            ));
        }
        let emoji = emoji.as_str().map(str::trim).unwrap_or("");
        if !ax_policy::emoji::is_single_emoji(emoji) {
            return Err(format!("{key}.{moment} must be exactly one emoji"));
        }
        stored.insert(moment.clone(), json!(emoji));
    }
    chat.insert("emojiMoments".into(), Value::Object(stored));
    Ok(())
}

fn port(key: &str, value: &Value) -> Result<u16, String> {
    value
        .as_u64()
        .and_then(|port| u16::try_from(port).ok())
        .filter(|port| *port >= 1)
        .ok_or_else(|| format!("{key} must be a whole number from 1 to 65535"))
}

fn boolean(key: &str, value: &Value) -> Result<bool, String> {
    value
        .as_bool()
        .ok_or_else(|| format!("{key} must be true or false"))
}

fn text<'a>(key: &str, value: &'a Value) -> Result<&'a str, String> {
    value
        .as_str()
        .map(str::trim)
        .ok_or_else(|| format!("{key} must be text"))
}

/// One line of text of at most 200 characters.
fn line(key: &str, value: &Value, may_be_empty: bool) -> Result<String, String> {
    let text = text(key, value)?;
    if text.is_empty() && !may_be_empty {
        return Err(format!("{key} must not be empty"));
    }
    if text.chars().count() > 200 || text.chars().any(char::is_control) {
        return Err(format!("{key} must be one line of at most 200 characters"));
    }
    Ok(text.to_string())
}

fn branch(key: &str, value: &Value) -> Result<String, String> {
    let name = line(key, value, false)?;
    let bad = name.starts_with('-')
        || name.contains("..")
        || name
            .chars()
            .any(|c| c.is_whitespace() || "~^:?*[\\".contains(c));
    if bad {
        return Err(format!("{key} must be a git branch name"));
    }
    Ok(name)
}

fn one_of(key: &str, value: &Value, options: &[(&str, &str)]) -> Result<String, String> {
    let chosen = value.as_str().unwrap_or("");
    if options.iter().any(|(code, _)| *code == chosen) {
        return Ok(chosen.to_string());
    }
    let allowed = options
        .iter()
        .map(|(code, _)| *code)
        .collect::<Vec<_>>()
        .join(", ");
    Err(format!("{key} must be one of: {allowed}"))
}

/// Empty means the viewer's own zone. Otherwise the IANA shape `Area/Location`,
/// or `UTC`. The name is checked by shape; this crate carries no zone database.
fn timezone(key: &str, value: &Value) -> Result<String, String> {
    let zone = text(key, value)?;
    let part = |part: &str| {
        !part.is_empty()
            && part.len() <= 32
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_+-".contains(c))
    };
    let parts: Vec<&str> = zone.split('/').collect();
    let shaped = (2..=3).contains(&parts.len())
        && parts.iter().all(|p| part(p))
        && parts[0].chars().all(|c| c.is_ascii_alphabetic());
    if zone.is_empty() || zone == "UTC" || shaped {
        Ok(zone.to_string())
    } else {
        Err(format!(
            "{key} must be an IANA timezone such as Europe/Amsterdam, UTC, or empty for local time"
        ))
    }
}

/// The name of an environment variable. The variable itself is never read here.
fn env_name(key: &str, value: &Value) -> Result<String, String> {
    let name = text(key, value)?;
    let mut chars = name.chars();
    let first = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
    if first && name.len() <= 64 && chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        Ok(name.to_string())
    } else {
        Err(format!(
            "{key} must be the name of an environment variable, not its value"
        ))
    }
}

struct Def {
    key: &'static str,
    group: &'static str,
    label: &'static str,
    description: &'static str,
    kind: &'static str,
    default: fn() -> Value,
    options: &'static [(&'static str, &'static str)],
}

const NO_OPTIONS: &[(&str, &str)] = &[];

const SCHEMA: &[Def] = &[
    Def { key: VERBOSE, group: "agent", label: "MCP output", description: "Write inbound, outbound and enrichment traces of every MCP call to the agent's output panel.", kind: "boolean", default: || json!(true), options: NO_OPTIONS },
    Def { key: BUDGET, group: "agent", label: "Context budget", description: "Most tokens one Ax answer may put in the agent's context. Off uses the built-in default.", kind: "integer", default: || Value::Null, options: NO_OPTIONS },
    Def { key: TIMEZONE, group: "agent", label: "Timezone", description: "Zone for log timestamps. Empty shows each viewer their own local time.", kind: "timezone", default: || json!(""), options: NO_OPTIONS },
    Def { key: LANGUAGE, group: "reviews", label: "Review comment language", description: "Language of the comments an agent posts on a pull request.", kind: "enum", default: || json!("en"), options: ax_core::review_language::REVIEW_LANGUAGES },
    Def { key: BRANCH, group: "ship", label: "Target branch", description: "Base branch for ship comparisons.", kind: "string", default: || json!("main"), options: NO_OPTIONS },
    Def { key: RUNNER, group: "ship", label: "Test runner", description: "Command executed during the tests quality step.", kind: "string", default: || json!("cargo test"), options: NO_OPTIONS },
    Def { key: INDEX_MODE, group: "ship", label: "Index scope", description: "Incremental syncs changed files; full re-indexes the entire codebase.", kind: "enum", default: || json!("incremental"), options: INDEX_MODES },
    Def { key: PROVIDER, group: "provider", label: "PR provider", description: "Where ship opens and updates pull requests.", kind: "enum", default: || json!("azure_devops"), options: PROVIDERS },
    Def { key: AZDO_ORG, group: "provider", label: "Organization", description: "Azure DevOps organization slug.", kind: "string", default: || json!(""), options: NO_OPTIONS },
    Def { key: AZDO_PROJECT, group: "provider", label: "Project", description: "Azure DevOps project name.", kind: "string", default: || json!(""), options: NO_OPTIONS },
    Def { key: AZDO_REPO, group: "provider", label: "Repository ID", description: "UUID of the Azure DevOps repository.", kind: "string", default: || json!(""), options: NO_OPTIONS },
    Def { key: AZDO_TOKEN_ENV, group: "provider", label: "Token variable", description: "Name of the environment variable on the server that holds the Azure DevOps token. The token itself is never shown or stored here.", kind: "envName", default: || json!(DEFAULT_AZDO_TOKEN_ENV), options: NO_OPTIONS },
    Def { key: WEB_PORT, group: "ship", label: "Dashboard port", description: "Local port for the ship dashboard on the server machine. A headless Ax has no dashboard and only keeps the number. It cannot change while a program listens on the current port.", kind: "integer", default: || json!(7070), options: NO_OPTIONS },
    Def { key: GIT_ROOTS, group: "ship", label: "Git repositories", description: "Folders with a git repository that were found in this project, one per line. Ship compares each of them.", kind: "text", default: || json!(""), options: NO_OPTIONS },
    Def { key: POLICY_SYNC, group: "policy", label: "Policy sync", description: "Keep rules and skills in step between this project and its policy roots. Hooks pick a change up at the next sync.", kind: "boolean", default: || json!(false), options: NO_OPTIONS },
    Def { key: POLICY_REVIEW, group: "policy", label: "Review required", description: "A new or changed rule or skill waits for approval before agents receive it.", kind: "boolean", default: || json!(false), options: NO_OPTIONS },
    Def { key: POLICY_STORAGE, group: "policy", label: "Default storage", description: "Where a new rule or skill is kept. Existing ones stay where they are.", kind: "enum", default: || json!("files"), options: STORAGES },
    Def { key: POLICY_DIR, group: "policy", label: "Rules folder", description: "Name of the folder with rules and skills in the project. Saving another name moves that folder on the server machine.", kind: "string", default: || json!(".agents"), options: NO_OPTIONS },
    Def { key: CHAT_EMOJI, group: "chat", label: "Emoji in answers", description: "Whether agents connected to this project may use emoji in their answers, and when.", kind: "enum", default: || json!("moments"), options: ax_policy::emoji::EmojiMode::OPTIONS },
    Def { key: CHAT_MOMENTS, group: "chat", label: "Moment emoji", description: "The emoji for each moment, used while emoji in answers is Moments.", kind: "emojiMap", default: || ax_policy::emoji::EmojiStyle::default().moments_json(), options: NO_OPTIONS },
    Def { key: NEURAL_FEEDBACK, group: "neural", label: "Feedback collection", description: "Store what an agent reports after a task: which rules, skills and context it had and how the task ended. Prediction and the statistical graph learn from these rows. They stay in this project's database; text that looks like a secret is refused. Costs a few hundred bytes per report.", kind: "boolean", default: || json!(false), options: NO_OPTIONS },
    Def { key: NEURAL_PREDICTION, group: "neural", label: "Prediction", description: "Predict which rules, skills and context a new task needs from the feedback of earlier tasks like it, and say so in preflight. Needs feedback collection: without stored feedback there is nothing to predict from. Runs on the CPU, no model download.", kind: "boolean", default: || json!(false), options: NO_OPTIONS },
    Def { key: NEURAL_CONFIDENCE, group: "neural", label: "Prediction confidence", description: "How sure a prediction must be before it is shown, from 0 to 1. Lower shows more predictions, with more wrong ones among them.", kind: "number", default: || json!(0.75), options: NO_OPTIONS },
    Def { key: NEURAL_GRAPH, group: "neural", label: "Statistical graph", description: "Suggest links between pieces of context that are used together in successful tasks or share neighbours in the code graph. Computed on request from the code graph and stored feedback; it is statistics, not a neural network.", kind: "boolean", default: || json!(false), options: NO_OPTIONS },
    Def { key: NEURAL_SEMANTIC, group: "neural", label: "Semantic search", description: "Let ax_neural_search rank stored vectors by meaning. It only ranks with a retrieval model that passed the built-in measurement; until then the answer stays on hash-v1 and says so.", kind: "boolean", default: || json!(true), options: NO_OPTIONS },
    Def { key: ORCH_ENABLED, group: "modules", label: "Agent orchestration", description: "The master switch of the optional Agent orchestration module on this machine. Off (the default): no agent run, schedule, event, workflow, retry or replay starts, running runs are stopped, and its pages are hidden. Stored data stays. A project can switch it off for itself, never on.", kind: "boolean", default: || json!(false), options: NO_OPTIONS },
    Def { key: ORCH_AUTO_START, group: "modules", label: "Start the service automatically", description: "Run the orchestration service inside the long-running ax process of this machine (ax mcp remote serve, ax server run): it starts when the module is switched on and stops when it is switched off. Off: nothing runs by itself; `ax schedule serve` runs it in a terminal.", kind: "boolean", default: || json!(true), options: NO_OPTIONS },
    Def { key: ORCH_MAX, group: "modules", label: "Maximum concurrent runs", description: "Most agent runs that may be active at once in a project on this machine. A project can lower it.", kind: "integer", default: || json!(1), options: NO_OPTIONS },
    Def { key: ORCH_RUNTIME, group: "modules", label: "Default runtime", description: "The runtime for an agent that names none. Only runtimes ax can execute are offered.", kind: "enum", default: || json!(""), options: RUNTIME_OPTIONS },
    Def { key: ORCH_TIMEOUT, group: "modules", label: "Default timeout", description: "How long a run of an agent without its own timeout may take before it is stopped.", kind: "integer", default: || json!(900), options: NO_OPTIONS },
    Def { key: ORCH_TURNS, group: "modules", label: "Default turn limit", description: "Most turns for an agent that sets no limit of its own. Off: the runtime's own limit.", kind: "integer", default: || Value::Null, options: NO_OPTIONS },
    Def { key: ORCH_COST, group: "modules", label: "Default cost limit per run", description: "Reserved against the budget for a run of an agent that sets no cost limit, so a cost limit can bind it. Off: such a run waits for approval under a cost limit.", kind: "number", default: || Value::Null, options: NO_OPTIONS },
    Def { key: ORCH_MONTHLY, group: "modules", label: "Default 30-day cost limit", description: "The cost limit over 30 days for a project that has set no period limits of its own.", kind: "number", default: || Value::Null, options: NO_OPTIONS },
    Def { key: ORCH_PROJECT, group: "modules", label: "Allow in this project", description: "Switch Agent orchestration off for this project only. It cannot switch it on where the machine has it off.", kind: "boolean", default: || json!(true), options: NO_OPTIONS },
    Def { key: ORCH_PROJECT_MAX, group: "modules", label: "Project concurrency limit", description: "Lower the machine's maximum of concurrent runs for this project. It never raises it.", kind: "integer", default: || Value::Null, options: NO_OPTIONS },
    Def { key: LM_LAYER, group: "learned", label: "Memory provider layer", description: "The memory provider layer on this machine. Switching it on also routes recall through the providers, not only learned memory. Learned memory needs it. Off by default. A project can switch it off for itself, never on.", kind: "boolean", default: || json!(false), options: NO_OPTIONS },
    Def { key: LM_LEARNED, group: "learned", label: "Learned memory", description: "Derived knowledge records built from this machine's memories, advisory only. Needs the memory provider layer. Off by default; switching it off keeps the stored records. A project can switch it off for itself, never on.", kind: "boolean", default: || json!(false), options: NO_OPTIONS },
    Def { key: LM_TRAINING, group: "learned", label: "Training", description: "Training jobs may run on this machine. Needs learned memory and a trainer command set in the machine config file. A project can switch it off for itself, never on.", kind: "boolean", default: || json!(false), options: NO_OPTIONS },
    Def { key: LM_PROJECT_LEARNED, group: "learned", label: "Allow learned memory in this project", description: "Switch learned memory off for this project only. It cannot switch it on where the machine has it off.", kind: "boolean", default: || json!(true), options: NO_OPTIONS },
    Def { key: LM_PROJECT_TRAINING, group: "learned", label: "Allow training in this project", description: "Switch training off for this project only. It cannot switch it on where the machine has it off.", kind: "boolean", default: || json!(true), options: NO_OPTIONS },
    Def { key: LM_TRAINER_COMMAND, group: "learned", label: "Trainer command", description: "The trainer program and its arguments, one per line. Set only in ~/.ax/config.json on the server machine.", kind: "text", default: || json!(""), options: NO_OPTIONS },
    Def { key: LM_TRAINER_DIR, group: "learned", label: "Trainer working folder", description: "The folder the trainer runs in. Set only in ~/.ax/config.json on the server machine.", kind: "string", default: || json!(""), options: NO_OPTIONS },
    Def { key: LM_BASE_MODELS, group: "learned", label: "Base models", description: "The base models training may use, one id@revision per line. Set only in ~/.ax/config.json on the server machine.", kind: "text", default: || json!(""), options: NO_OPTIONS },
    Def { key: LM_EXTERNAL, group: "learned", label: "External training", description: "Training outside this machine. Not permitted in this release, whatever the machine config says.", kind: "boolean", default: || json!(false), options: NO_OPTIONS },
    Def { key: LM_MAX_MEMORY, group: "learned", label: "Memory per training job", description: "Most memory one training job may use, in MB. The project may lower it in ax.json.", kind: "integer", default: || json!(ax_training::config::DEFAULT_MAX_MEMORY_MB), options: NO_OPTIONS },
    Def { key: LM_MAX_JOBS, group: "learned", label: "Parallel training jobs", description: "Most training jobs at once. This release runs one.", kind: "integer", default: || json!(ax_training::config::DEFAULT_MAX_PARALLEL_JOBS), options: NO_OPTIONS },
    Def { key: LM_MAX_WALL, group: "learned", label: "Training time limit", description: "Wall time before a training job is stopped. The project may lower it in ax.json.", kind: "integer", default: || json!(ax_training::config::DEFAULT_MAX_WALL_SECONDS), options: NO_OPTIONS },
    Def { key: LM_MAX_OUTPUT, group: "learned", label: "Training output limit", description: "Size of a training job's output folder before the job is stopped. The project may lower it in ax.json.", kind: "integer", default: || json!(ax_training::config::DEFAULT_MAX_OUTPUT_BYTES), options: NO_OPTIONS },
    Def { key: LM_CANCEL_GRACE, group: "learned", label: "Cancel grace time", description: "Time between asking a training job to stop and stopping it. The project may lower it in ax.json.", kind: "integer", default: || json!(ax_training::config::DEFAULT_CANCEL_GRACE_SECONDS), options: NO_OPTIONS },
    Def { key: LM_MAX_RECORDS, group: "learned", label: "Knowledge records", description: "Most live knowledge records in this project's store. The project may lower it in ax.json.", kind: "integer", default: || json!(ax_knowledge::config::DEFAULT_MAX_RECORDS), options: NO_OPTIONS },
    Def { key: LM_MAX_DB, group: "learned", label: "Knowledge store size", description: "Largest size of this project's knowledge store. The project may lower it in ax.json.", kind: "integer", default: || json!(ax_knowledge::config::DEFAULT_MAX_DATABASE_BYTES), options: NO_OPTIONS },
    Def { key: LM_RETENTION, group: "learned", label: "Invalidated record retention", description: "Days an invalidated record is kept, without its text, before it is purged. The project may lower it in ax.json.", kind: "integer", default: || json!(ax_knowledge::config::DEFAULT_INVALIDATED_RETENTION_DAYS), options: NO_OPTIONS },
    Def { key: LM_BATCH, group: "learned", label: "Consolidation batch size", description: "Source rows per transaction while records are built. The project may lower it in ax.json.", kind: "integer", default: || json!(ax_knowledge::config::DEFAULT_BATCH_SIZE), options: NO_OPTIONS },
    Def { key: LM_MAX_REFLECTIONS, group: "learned", label: "Reflections per dataset", description: "Most generated reflections one dataset build keeps. The project may lower it in ax.json.", kind: "integer", default: || json!(ax_knowledge::config::DEFAULT_MAX_REFLECTIONS_PER_BUILD), options: NO_OPTIONS },
];

fn schema_json() -> Value {
    SCHEMA
        .iter()
        // A build without the module has none of its settings (SPEC-12 V8).
        .filter(|def| cfg!(feature = "orchestration") || !def.key.starts_with("orchestration."))
        .map(|def| {
            let mut entry = json!({
                "key": def.key,
                "group": def.group,
                "label": def.label,
                "description": def.description,
                "type": def.kind,
                "default": (def.default)(),
            });
            if !def.options.is_empty() {
                entry["options"] = def
                    .options
                    .iter()
                    .map(|(value, label)| json!({ "value": value, "label": label }))
                    .collect();
            }
            if def.key == BUDGET {
                entry["min"] = json!(MIN_BUDGET);
                entry["max"] = json!(MAX_BUDGET);
                entry["nullable"] = json!(true);
            }
            if def.key == WEB_PORT {
                entry["min"] = json!(1);
                entry["max"] = json!(65535);
            }
            if def.key == GIT_ROOTS || LEARNED_READ_ONLY.contains(&def.key) {
                entry["readOnly"] = json!(true);
            }
            if let Some(unit) = learned_unit(def.key) {
                entry["unit"] = json!(unit);
            }
            if def.key.starts_with("remote.azure_devops.") {
                entry["when"] = json!({ "key": PROVIDER, "equals": "azure_devops" });
            }
            if def.key == CHAT_MOMENTS {
                entry["moments"] = ax_policy::emoji::MOMENTS
                    .iter()
                    .map(|(key, _, words)| json!({ "key": key, "label": moment_label(key, words) }))
                    .collect();
            }
            if def.key == NEURAL_CONFIDENCE {
                entry["min"] = json!(0);
                entry["max"] = json!(1);
                entry["when"] = json!({ "key": NEURAL_PREDICTION, "equals": true });
            }
            // Where a value is kept: the machine decides, a project only restricts.
            entry["scope"] = json!(if machine_field(def.key).is_some()
                || LEARNED_READ_ONLY.contains(&def.key)
            {
                "machine"
            } else {
                "project"
            });
            #[cfg(feature = "orchestration")]
            if let Some((min, max, unit, initial)) = orchestration_bounds(def.key) {
                entry["min"] = min;
                entry["max"] = max;
                entry["unit"] = json!(unit);
                if let Some(initial) = initial {
                    entry["nullable"] = json!(true);
                    entry["initial"] = initial;
                }
            }
            if def.key == BUDGET {
                entry["unit"] = json!("tokens");
                entry["initial"] = json!(8000);
            }
            entry
        })
        .collect()
}

/// The unit of a read-only learned memory limit.
fn learned_unit(key: &str) -> Option<&'static str> {
    match key {
        LM_MAX_MEMORY => Some("MB"),
        LM_MAX_WALL | LM_CANCEL_GRACE => Some("seconds"),
        LM_MAX_OUTPUT | LM_MAX_DB => Some("bytes"),
        LM_MAX_JOBS => Some("jobs"),
        LM_MAX_RECORDS => Some("records"),
        LM_RETENTION => Some("days"),
        LM_BATCH => Some("rows"),
        LM_MAX_REFLECTIONS => Some("reflections"),
        _ => None,
    }
}

fn moment_label(key: &str, words: &str) -> String {
    match key {
        "passed" => "Build or tests passed".into(),
        "failed" => "Build or tests failed".into(),
        "waiting" => "Waiting for your decision or password".into(),
        _ => {
            let mut chars = words.chars();
            chars
                .next()
                .map(|c| c.to_uppercase().chain(chars).collect())
                .unwrap_or_default()
        }
    }
}

/// The bounds the admin shows for an orchestration setting: min, max, unit
/// and the value a switched-on nullable setting starts at.
#[cfg(feature = "orchestration")]
fn orchestration_bounds(key: &str) -> Option<(Value, Value, &'static str, Option<Value>)> {
    use ax_orchestrator::settings::{MAX_CONCURRENCY, MAX_COST_USD, MAX_TURNS, TIMEOUT_RANGE};
    match key {
        ORCH_MAX => Some((json!(1), json!(MAX_CONCURRENCY), "runs", None)),
        ORCH_PROJECT_MAX => Some((json!(1), json!(MAX_CONCURRENCY), "runs", Some(json!(1)))),
        ORCH_TIMEOUT => Some((
            json!(TIMEOUT_RANGE.0),
            json!(TIMEOUT_RANGE.1),
            "seconds",
            None,
        )),
        ORCH_TURNS => Some((json!(1), json!(MAX_TURNS), "turns", Some(json!(50)))),
        ORCH_COST => Some((json!(0.01), json!(MAX_COST_USD), "USD", Some(json!(1.0)))),
        ORCH_MONTHLY => Some((json!(0.01), json!(MAX_COST_USD), "USD", Some(json!(100.0)))),
        _ => None,
    }
}

#[cfg(all(test, feature = "orchestration"))]
mod tests {
    use super::*;

    fn run(root: &Path, params: Value) -> Result<Value, String> {
        settings_with_global(root, &params, None)
    }

    fn set_one(root: &Path, key: &str, value: Value) -> Result<Value, String> {
        run(root, json!({ "action": "set", "values": { key: value } }))
    }

    fn ship_text(root: &Path) -> Option<String> {
        std::fs::read_to_string(ship_path(root)).ok()
    }

    #[test]
    fn chat_emoji_is_stored_in_ax_json_and_changes_the_rule() {
        let dir = tempfile::tempdir().unwrap();
        let out = run(dir.path(), json!({})).unwrap();
        assert_eq!(out["settings"][CHAT_EMOJI], json!("moments"));
        assert_eq!(
            out["settings"][CHAT_MOMENTS]["warning"],
            json!("\u{26A0}\u{FE0F}")
        );
        let schema = out["schema"].as_array().unwrap();
        let map = schema.iter().find(|d| d["key"] == CHAT_MOMENTS).unwrap();
        assert_eq!(map["type"], json!("emojiMap"));
        assert_eq!(map["moments"].as_array().unwrap().len(), 6);

        let out = run(
            dir.path(),
            json!({"action":"set","values":{CHAT_EMOJI:"off", CHAT_MOMENTS:{"done":"\u{1F389}"}}}),
        )
        .unwrap();
        assert_eq!(out["changed"], json!([CHAT_EMOJI, CHAT_MOMENTS]));
        assert_eq!(out["settings"][CHAT_MOMENTS]["done"], json!("\u{1F389}"));
        assert!(
            ship_text(dir.path()).is_none(),
            "chat keys never go to ship.toml"
        );
        let stored = read_ax_json(dir.path()).unwrap();
        let style = ax_policy::emoji::EmojiStyle::from_layers(&[Some(&stored)]);
        assert_eq!(style.mode, ax_policy::emoji::EmojiMode::Off);
        assert!(style.rule_body().unwrap().contains("Never use emoji"));

        for bad in [
            json!({"done":"two \u{2705}"}),
            json!({"nope":"\u{2705}"}),
            json!("x"),
        ] {
            assert!(set_one(dir.path(), CHAT_MOMENTS, bad).is_err());
        }
        assert!(set_one(dir.path(), CHAT_EMOJI, json!("loud")).is_err());
        let out = set_one(dir.path(), CHAT_MOMENTS, Value::Null).unwrap();
        assert_eq!(out["settings"][CHAT_MOMENTS]["done"], json!("\u{2705}"));
    }

    #[test]
    fn neural_switches_are_stored_in_ax_json_and_read_by_the_neural_code() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("ax.json"),
            r#"{"neural":{"mode":"local","semantic":{"similarity_threshold":0.5}},"policySync":true}"#,
        )
        .unwrap();
        let out = run(dir.path(), json!({})).unwrap();
        assert_eq!(out["settings"][NEURAL_FEEDBACK], json!(false));
        assert_eq!(out["settings"][NEURAL_PREDICTION], json!(false));
        assert_eq!(out["settings"][NEURAL_CONFIDENCE], json!(0.75));
        assert_eq!(out["settings"][NEURAL_GRAPH], json!(false));
        assert_eq!(out["settings"][NEURAL_SEMANTIC], json!(true));

        let out = run(
            dir.path(),
            json!({ "action": "set", "values": {
                NEURAL_FEEDBACK: true, NEURAL_PREDICTION: true, NEURAL_CONFIDENCE: 0.6,
                NEURAL_GRAPH: true, NEURAL_SEMANTIC: false,
            } }),
        )
        .unwrap();
        assert_eq!(
            out["changed"],
            json!([
                NEURAL_FEEDBACK,
                NEURAL_PREDICTION,
                NEURAL_CONFIDENCE,
                NEURAL_GRAPH,
                NEURAL_SEMANTIC
            ])
        );
        // The code that enforces them reads the same file.
        let cfg = ax_neural::load(dir.path());
        assert!(cfg.feedback_active() && cfg.prediction_active() && cfg.graph_enabled);
        assert!(!cfg.semantic_enabled);
        assert_eq!(cfg.minimum_confidence, 0.6);
        assert_eq!(cfg.config_error, None);
        // What was already in the section, and beside it, stays.
        assert_eq!(cfg.mode, "local");
        assert_eq!(cfg.similarity_threshold, 0.5);
        let stored: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.path().join("ax.json")).unwrap())
                .unwrap();
        assert_eq!(stored["policySync"], json!(true));

        let out = set_one(dir.path(), NEURAL_FEEDBACK, json!(false)).unwrap();
        assert_eq!(out["changed"], json!([NEURAL_FEEDBACK]));
        assert!(!ax_neural::load(dir.path()).feedback_active());
        assert!(ax_neural::load(dir.path()).prediction_active());
    }

    #[test]
    fn an_invalid_neural_value_is_refused_and_nothing_is_written() {
        let dir = tempfile::tempdir().unwrap();
        for (key, value, problem) in [
            (NEURAL_FEEDBACK, json!("yes"), "must be true or false"),
            (NEURAL_GRAPH, json!(1), "must be true or false"),
            (
                NEURAL_CONFIDENCE,
                json!(1.5),
                "must be a number from 0 to 1",
            ),
            (
                NEURAL_CONFIDENCE,
                json!("high"),
                "must be a number from 0 to 1",
            ),
        ] {
            let err = run(
                dir.path(),
                json!({ "action": "set", "values": { NEURAL_PREDICTION: true, key: value } }),
            )
            .unwrap_err();
            assert!(err.contains(problem), "{err}");
            assert!(!dir.path().join("ax.json").exists());
        }
        std::fs::write(dir.path().join("ax.json"), r#"{"neural":{"graph":true}}"#).unwrap();
        let err = set_one(dir.path(), NEURAL_GRAPH, json!(true)).unwrap_err();
        assert_eq!(err, "ax.json neural.graph is not a JSON object");
    }

    // Behavior 1
    #[test]
    fn get_returns_every_setting_with_its_default_and_schema() {
        let dir = tempfile::tempdir().unwrap();
        for params in [json!({}), json!({ "action": "get" })] {
            let out = run(dir.path(), params).unwrap();
            let schema = out["schema"].as_array().unwrap();
            // 25 project rows, 10 rows of the optional orchestration module
            // and 19 learned memory rows (P13 decision 1).
            assert_eq!(schema.len(), 54);
            for def in schema {
                let key = def["key"].as_str().unwrap();
                assert_eq!(out["settings"][key], def["default"], "{key}");
                for field in ["group", "label", "description", "type"] {
                    assert!(
                        def[field].as_str().is_some_and(|s| !s.is_empty()),
                        "{key}.{field}"
                    );
                }
            }
            assert_eq!(out["settings"].as_object().unwrap().len(), 54);
            assert_eq!(out["settings"][WEB_PORT], json!(7070));
            assert_eq!(out["settings"][GIT_ROOTS], json!(""));
            assert_eq!(out["settings"][VERBOSE], json!(true));
            assert_eq!(out["settings"][BUDGET], Value::Null);
            assert_eq!(out["settings"][LANGUAGE], json!("en"));
            assert_eq!(out["settings"][BRANCH], json!("main"));
            assert_eq!(out["settings"][AZDO_TOKEN_ENV], json!("AZDO_PAT"));
            assert_eq!(
                out["status"]["embeddings"]["model"],
                json!(ax_memory::embed::ACTIVE_MODEL)
            );
            assert!(out.get("changed").is_none());
            assert!(out.get("warnings").is_none());
        }
        assert!(ship_text(dir.path()).is_none(), "get must not create files");
        assert!(!dir.path().join("ax.json").exists());
    }

    #[test]
    fn schema_lists_options_bounds_and_provider_condition() {
        let schema = schema_json();
        let def = |key: &str| {
            schema
                .as_array()
                .unwrap()
                .iter()
                .find(|d| d["key"] == key)
                .unwrap()
                .clone()
        };
        assert_eq!(
            def(INDEX_MODE)["options"],
            json!([{"value":"incremental","label":"Incremental (sync)"},{"value":"full","label":"Full codebase"}])
        );
        assert_eq!(def(LANGUAGE)["options"].as_array().unwrap().len(), 11);
        assert_eq!(def(BUDGET)["min"], json!(1000));
        assert_eq!(def(BUDGET)["max"], json!(64000));
        assert_eq!(def(BUDGET)["nullable"], json!(true));
        assert_eq!(
            def(AZDO_ORG)["when"],
            json!({"key":"remote.provider","equals":"azure_devops"})
        );
        assert!(def(PROVIDER).get("when").is_none());
        assert!(def(VERBOSE).get("options").is_none());
    }

    // Behavior 2
    #[test]
    fn set_writes_only_the_named_key_and_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let mut seeded = ShipConfig::default();
        seeded.ship.target_branch = "develop".into();
        seeded.ship.web_port = 9191;
        seeded.auto_commit.enabled = true;
        seeded
            .reviewers
            .insert("alice".into(), "a@example.test".into());
        ax_remote::save_ship_config(dir.path(), &seeded).unwrap();

        let out = set_one(dir.path(), VERBOSE, json!(false)).unwrap();
        assert_eq!(out["changed"], json!([VERBOSE]));
        assert_eq!(out["text"], json!("Changed: ui.verbose_mcp"));
        assert_eq!(out["settings"][VERBOSE], json!(false));
        assert_eq!(out["settings"][BRANCH], json!("develop"));
        assert!(out["schema"].is_array());

        let stored = ax_remote::load_ship_config(dir.path());
        assert!(!stored.ui.verbose_mcp);
        assert_eq!(stored.ship.target_branch, "develop");
        assert_eq!(stored.ship.web_port, 9191);
        assert!(stored.auto_commit.enabled);
        assert_eq!(stored.reviewers["alice"], "a@example.test");
        assert!(
            !dir.path().join("ax.json").exists(),
            "a ship setting must not touch ax.json"
        );
    }

    #[test]
    fn set_to_the_current_value_changes_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let out = set_one(dir.path(), BRANCH, json!("main")).unwrap();
        assert_eq!(out["changed"], json!([]));
        assert_eq!(out["text"], json!("No changes"));
        assert!(ship_text(dir.path()).is_none());
        assert!(!dir.path().join("ax.json").exists());
    }

    #[test]
    fn every_ship_setting_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let values = json!({
            VERBOSE: false, TIMEZONE: "Europe/Amsterdam", BRANCH: "release/2.x",
            RUNNER: "npm test", INDEX_MODE: "full", PROVIDER: "github",
            AZDO_ORG: "contoso", AZDO_PROJECT: "Ax Team", AZDO_REPO: "0000-1111", AZDO_TOKEN_ENV: "MY_PAT",
        });
        let out = run(
            dir.path(),
            json!({ "action": "set", "values": values.clone() }),
        )
        .unwrap();
        assert_eq!(out["changed"].as_array().unwrap().len(), 10);
        let read = run(dir.path(), json!({})).unwrap();
        for (key, value) in values.as_object().unwrap() {
            assert_eq!(&read["settings"][key], value, "{key}");
        }
        let stored = ax_remote::load_ship_config(dir.path());
        assert_eq!(stored.quality_gate.tests.runner, "npm test");
        assert_eq!(stored.remote.azure_devops.unwrap().project, "Ax Team");
    }

    // Behavior 3
    #[test]
    fn unknown_key_fails_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let err = run(
            dir.path(),
            json!({ "action": "set", "values": { VERBOSE: false, "ui.nope": 1 } }),
        )
        .unwrap_err();
        assert_eq!(err, "unknown setting \"ui.nope\"");
        assert!(ship_text(dir.path()).is_none());
    }

    // Behavior 4
    #[test]
    fn invalid_values_name_the_key_and_write_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let bad: &[(&str, Value)] = &[
            (VERBOSE, json!("yes")),
            (VERBOSE, json!(1)),
            (BUDGET, json!(-1)),
            (BUDGET, json!(999)),
            (BUDGET, json!(64001)),
            (BUDGET, json!(8000.5)),
            (BUDGET, json!("8000")),
            (TIMEZONE, json!("Not A Zone")),
            (TIMEZONE, json!("Europe")),
            (TIMEZONE, json!("Europe/")),
            (TIMEZONE, json!("9x/Amsterdam")),
            (TIMEZONE, json!("a/b/c/d")),
            (TIMEZONE, json!(3)),
            (LANGUAGE, json!("xx")),
            (LANGUAGE, json!(null)),
            (BRANCH, json!("")),
            (BRANCH, json!("  ")),
            (BRANCH, json!("my branch")),
            (BRANCH, json!("-rf")),
            (BRANCH, json!("a..b")),
            (BRANCH, json!("a:b")),
            (BRANCH, json!(7)),
            (RUNNER, json!("")),
            (RUNNER, json!("a\nb")),
            (RUNNER, json!("x".repeat(201))),
            (INDEX_MODE, json!("sometimes")),
            (PROVIDER, json!("gitlab")),
            (AZDO_ORG, json!(false)),
            (AZDO_TOKEN_ENV, json!("")),
            (AZDO_TOKEN_ENV, json!("my pat")),
            (AZDO_TOKEN_ENV, json!("1PAT")),
            (AZDO_TOKEN_ENV, json!("A=B")),
            (AZDO_TOKEN_ENV, json!("x".repeat(65))),
        ];
        for (key, value) in bad {
            let err = set_one(dir.path(), key, value.clone()).unwrap_err();
            assert!(err.starts_with(key), "{key}={value}: {err}");
        }
        // All or nothing: the valid key next to an invalid one is not written either.
        let err = run(dir.path(), json!({ "action": "set", "values": { BRANCH: "develop", LANGUAGE: "nl", INDEX_MODE: "sometimes" } })).unwrap_err();
        assert_eq!(
            err,
            "quality_gate.index_mode must be one of: incremental, full"
        );
        assert!(ship_text(dir.path()).is_none());
        assert!(!dir.path().join("ax.json").exists());
    }

    #[test]
    fn boundary_values_are_accepted() {
        let dir = tempfile::tempdir().unwrap();
        for (key, value) in [
            (BUDGET, json!(1000)),
            (BUDGET, json!(64000)),
            (TIMEZONE, json!("UTC")),
            (TIMEZONE, json!("America/Argentina/Buenos_Aires")),
            (TIMEZONE, json!("Etc/GMT+5")),
            (TIMEZONE, json!("")),
            (RUNNER, json!("x".repeat(200))),
            (AZDO_TOKEN_ENV, json!("_X9")),
            (AZDO_TOKEN_ENV, json!("x".repeat(64))),
            (AZDO_ORG, json!("")),
            (BRANCH, json!("feature/a-b_c.1")),
        ] {
            let out = set_one(dir.path(), key, value.clone()).unwrap();
            assert_eq!(out["settings"][key], value, "{key}");
        }
        assert_eq!(
            set_one(dir.path(), BRANCH, json!("  develop  ")).unwrap()["settings"][BRANCH],
            json!("develop")
        );
    }

    // Behavior 5
    #[test]
    fn set_without_values_fails() {
        let dir = tempfile::tempdir().unwrap();
        for params in [
            json!({"action":"set"}),
            json!({"action":"set","values":{}}),
            json!({"action":"set","values":null}),
        ] {
            assert_eq!(run(dir.path(), params).unwrap_err(), "no settings given");
        }
        assert_eq!(
            run(dir.path(), json!({"action":"set","values":[1]})).unwrap_err(),
            "values must be an object of setting key to value"
        );
    }

    // Behavior 6
    #[test]
    fn unknown_action_fails() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            run(dir.path(), json!({"action":"reset"})).unwrap_err(),
            "unknown action \"reset\": use get or set"
        );
    }

    // Behavior 7
    #[test]
    fn token_setting_holds_the_variable_name_and_never_its_value() {
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("AX_SETTINGS_TEST_PAT", "s3cr3t-token-value");
        let out = set_one(dir.path(), AZDO_TOKEN_ENV, json!("AX_SETTINGS_TEST_PAT")).unwrap();
        assert_eq!(
            out["settings"][AZDO_TOKEN_ENV],
            json!("AX_SETTINGS_TEST_PAT")
        );
        let read = run(dir.path(), json!({})).unwrap();
        for text in [
            out.to_string(),
            read.to_string(),
            ship_text(dir.path()).unwrap(),
        ] {
            assert!(!text.contains("s3cr3t-token-value"));
        }
    }

    // Behavior 8
    #[test]
    fn review_language_is_the_one_preflight_reports() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("ax.json"),
            r#"{"name":"keep","reviews":{"other":1}}"#,
        )
        .unwrap();
        let out = set_one(dir.path(), LANGUAGE, json!("nl")).unwrap();
        assert_eq!(out["changed"], json!([LANGUAGE]));
        let text = std::fs::read_to_string(dir.path().join("ax.json")).unwrap();
        let line = ax_core::review_language::resolve_review_language(Some(&text), None)
            .map(ax_core::review_language::review_language_line)
            .unwrap();
        assert_eq!(
            line,
            "PR review comments: Nederlands (reviews.commentLanguage=nl)"
        );
        let stored: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(stored["name"], json!("keep"));
        assert_eq!(stored["reviews"]["other"], json!(1));
        assert!(
            ship_text(dir.path()).is_none(),
            "an ax.json setting must not touch ship.toml"
        );
    }

    #[test]
    fn review_language_falls_back_to_the_global_config() {
        let dir = tempfile::tempdir().unwrap();
        let global = r#"{"reviews":{"commentLanguage":"de"}}"#;
        let out = settings_with_global(dir.path(), &json!({}), Some(global)).unwrap();
        assert_eq!(out["settings"][LANGUAGE], json!("de"));
    }

    #[test]
    fn context_budget_is_stored_where_the_engine_reads_it_and_null_clears_it() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("ax.json"),
            r#"{"context":{"memoryTokens":500}}"#,
        )
        .unwrap();
        let out = set_one(dir.path(), BUDGET, json!(8000)).unwrap();
        assert_eq!(out["settings"][BUDGET], json!(8000));
        let stored: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.path().join("ax.json")).unwrap())
                .unwrap();
        assert_eq!(
            stored["context"],
            json!({"memoryTokens":500,"budgetTokens":8000})
        );

        let out = set_one(dir.path(), BUDGET, Value::Null).unwrap();
        assert_eq!(out["changed"], json!([BUDGET]));
        assert_eq!(out["settings"][BUDGET], Value::Null);
        let stored: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.path().join("ax.json")).unwrap())
                .unwrap();
        assert_eq!(stored["context"], json!({"memoryTokens":500}));
    }

    #[test]
    fn in_a_project_the_context_budget_is_personal_and_wins_over_ax_json() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        std::fs::write(
            dir.path().join("ax.json"),
            r#"{"context":{"memoryTokens":500,"budgetTokens":4000}}"#,
        )
        .unwrap();
        let out = run(dir.path(), json!({"action": "get"})).unwrap();
        assert_eq!(out["settings"][BUDGET], json!(4000));
        assert_eq!(out["sources"][BUDGET], json!("ax.json"));

        let out = set_one(dir.path(), BUDGET, json!(8000)).unwrap();
        assert_eq!(out["settings"][BUDGET], json!(8000));
        assert_eq!(out["sources"][BUDGET], json!(".ax/settings.json"));
        // Moved out of the shared file; every other key stays there.
        assert_eq!(ax_json(dir.path()), json!({"context":{"memoryTokens":500}}));
        let local: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join(".ax/settings.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(local["context"]["budgetTokens"], json!(8000));
        // The engine reads the local value.
        assert_eq!(
            ax_usage::load_settings(Some(dir.path())).context_budget_tokens,
            Some(8000)
        );

        let out = set_one(dir.path(), BUDGET, Value::Null).unwrap();
        assert_eq!(out["settings"][BUDGET], Value::Null);
        assert_eq!(out["sources"][BUDGET], json!("default"));
    }

    #[test]
    fn a_broken_config_file_is_reported_and_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        std::fs::write(ship_path(dir.path()), "[ship\nbroken").unwrap();
        let err = set_one(dir.path(), LANGUAGE, json!("nl")).unwrap_err();
        assert_eq!(
            err,
            ".ax/ship.toml is not valid; fix it before changing settings"
        );
        assert_eq!(ship_text(dir.path()).unwrap(), "[ship\nbroken");
        assert!(!dir.path().join("ax.json").exists());
        let out = run(dir.path(), json!({})).unwrap();
        assert_eq!(
            out["warnings"],
            json!([".ax/ship.toml is not valid; fix it before changing settings"])
        );
        assert_eq!(out["settings"][BRANCH], json!("main"));

        let dir = tempfile::tempdir().unwrap();
        for broken in ["{nope", "[1,2]"] {
            std::fs::write(dir.path().join("ax.json"), broken).unwrap();
            let err = set_one(dir.path(), VERBOSE, json!(false)).unwrap_err();
            assert_eq!(
                err,
                "ax.json is not a JSON object; fix it before changing settings"
            );
            assert_eq!(
                std::fs::read_to_string(dir.path().join("ax.json")).unwrap(),
                broken
            );
            assert!(ship_text(dir.path()).is_none());
            assert_eq!(
                run(dir.path(), json!({})).unwrap()["warnings"]
                    .as_array()
                    .unwrap()
                    .len(),
                1
            );
        }
    }

    #[test]
    fn a_nested_value_of_the_wrong_shape_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("ax.json"), r#"{"reviews":3,"context":"x"}"#).unwrap();
        assert_eq!(
            set_one(dir.path(), LANGUAGE, json!("nl")).unwrap_err(),
            "ax.json reviews is not a JSON object"
        );
        assert_eq!(
            set_one(dir.path(), BUDGET, json!(2000)).unwrap_err(),
            "ax.json context is not a JSON object"
        );
    }
    /// A port nothing listens on: bound once, then released.
    fn free_port() -> u16 {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.local_addr().unwrap().port()
    }

    fn with_port(port: u16) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        std::fs::write(
            ship_path(dir.path()),
            format!("[ship]\nweb_port = {port}\n"),
        )
        .unwrap();
        dir
    }

    // Slice D, D2
    #[test]
    fn the_dashboard_port_is_saved_when_nothing_listens_on_the_current_one() {
        let dir = with_port(free_port());
        let next = free_port();
        let out = set_one(dir.path(), WEB_PORT, json!(next)).unwrap();
        assert_eq!(out["settings"][WEB_PORT], json!(next));
        assert_eq!(out["changed"], json!([WEB_PORT]));
        assert!(ship_text(dir.path())
            .unwrap()
            .contains(&format!("web_port = {next}")));
        for edge in [1u16, 65535] {
            assert_eq!(
                set_one(dir.path(), WEB_PORT, json!(edge)).unwrap()["settings"][WEB_PORT],
                json!(edge)
            );
        }
    }

    #[test]
    fn the_dashboard_port_is_not_changed_under_a_running_command_center() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let current = listener.local_addr().unwrap().port();
        let dir = with_port(current);
        let before = ship_text(dir.path());
        let err = set_one(dir.path(), WEB_PORT, json!(free_port())).unwrap_err();
        assert_eq!(
            err,
            "ship.web_port cannot change while a program listens on the current port; stop that program on the server machine first"
        );
        assert_eq!(ship_text(dir.path()), before);
        // Saving the same port, or another setting, is not a change of the port.
        assert_eq!(
            set_one(dir.path(), WEB_PORT, json!(current)).unwrap()["changed"],
            json!([])
        );
        assert_eq!(
            set_one(dir.path(), VERBOSE, json!(false)).unwrap()["changed"],
            json!([VERBOSE])
        );
        drop(listener);
        set_one(dir.path(), WEB_PORT, json!(free_port())).unwrap();
    }

    #[test]
    fn a_bad_dashboard_port_names_the_key_and_writes_nothing() {
        let dir = with_port(free_port());
        let before = ship_text(dir.path());
        for bad in [
            json!(0),
            json!(65536),
            json!(-1),
            json!(7070.5),
            json!("7070"),
            Value::Null,
            json!(true),
        ] {
            assert_eq!(
                set_one(dir.path(), WEB_PORT, bad.clone()).unwrap_err(),
                "ship.web_port must be a whole number from 1 to 65535",
                "{bad}"
            );
        }
        assert_eq!(ship_text(dir.path()), before);
    }

    #[test]
    fn the_git_repositories_are_shown_one_per_line_and_cannot_be_written() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        std::fs::write(
            ship_path(dir.path()),
            "[ship]\ngit_roots = [\"api\", \"web ui\"]\n",
        )
        .unwrap();
        let before = ship_text(dir.path());
        let out = run(dir.path(), json!({})).unwrap();
        assert_eq!(out["settings"][GIT_ROOTS], json!("api\nweb ui"));
        for value in [json!("other"), json!(""), json!(["api"]), Value::Null] {
            assert_eq!(
                set_one(dir.path(), GIT_ROOTS, value).unwrap_err(),
                "ship.git_roots is read-only"
            );
        }
        // Also when a valid change comes with it: nothing is saved.
        let err = run(
            dir.path(),
            json!({ "action": "set", "values": { VERBOSE: false, GIT_ROOTS: "x" } }),
        )
        .unwrap_err();
        assert_eq!(err, "ship.git_roots is read-only");
        assert_eq!(ship_text(dir.path()), before);
    }

    #[test]
    fn the_schema_describes_the_command_center_rows() {
        let schema = schema_json();
        let def = |key: &str| {
            schema
                .as_array()
                .unwrap()
                .iter()
                .find(|d| d["key"] == key)
                .unwrap()
                .clone()
        };
        let port = def(WEB_PORT);
        assert_eq!(port["group"], "ship");
        assert_eq!(port["type"], "integer");
        assert_eq!(
            (port["min"].clone(), port["max"].clone()),
            (json!(1), json!(65535))
        );
        assert!(port.get("nullable").is_none());
        let roots = def(GIT_ROOTS);
        assert_eq!(roots["group"], "ship");
        assert_eq!(roots["type"], "text");
        assert_eq!(roots["readOnly"], json!(true));
        assert_eq!(def(POLICY_SYNC).get("readOnly"), None);
    }
    // Slice E, E1
    fn ax_json(root: &Path) -> Value {
        serde_json::from_str(&std::fs::read_to_string(root.join("ax.json")).unwrap()).unwrap()
    }

    #[test]
    fn policy_settings_default_to_what_the_policy_engine_reads() {
        let dir = tempfile::tempdir().unwrap();
        let out = run(dir.path(), json!({})).unwrap();
        assert_eq!(out["settings"][POLICY_SYNC], json!(false));
        assert_eq!(out["settings"][POLICY_REVIEW], json!(false));
        assert_eq!(out["settings"][POLICY_STORAGE], json!("files"));
        assert_eq!(out["settings"][POLICY_DIR], json!(".agents"));
        assert_eq!(
            out["settings"][POLICY_SYNC],
            json!(ax_policy::policy_sync_enabled(dir.path()))
        );
        assert_eq!(
            out["settings"][POLICY_DIR],
            json!(ax_policy::agents_dir_name(dir.path()))
        );
    }

    #[test]
    fn policy_settings_are_saved_where_the_policy_engine_reads_them() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("ax.json"),
            r#"{"name":"demo","policy":{"stacks":["rust"]}}"#,
        )
        .unwrap();
        let out = run(
            dir.path(),
            json!({ "action": "set", "values": { POLICY_SYNC: true, POLICY_REVIEW: true, POLICY_STORAGE: "database" } }),
        )
        .unwrap();
        assert_eq!(
            out["changed"],
            json!([POLICY_SYNC, POLICY_REVIEW, POLICY_STORAGE])
        );
        assert_eq!(
            ax_json(dir.path()),
            json!({"name":"demo","policySync":true,"policy":{"stacks":["rust"],"requireReview":true,"storage":"database"}})
        );
        assert!(ax_policy::policy_sync_enabled(dir.path()));
        assert!(ship_text(dir.path()).is_none(), "no ship setting changed");
        // One at a time, and back again.
        assert_eq!(
            set_one(dir.path(), POLICY_SYNC, json!(false)).unwrap()["changed"],
            json!([POLICY_SYNC])
        );
        assert!(!ax_policy::policy_sync_enabled(dir.path()));
        assert_eq!(
            set_one(dir.path(), POLICY_STORAGE, json!("files")).unwrap()["settings"]
                [POLICY_STORAGE],
            json!("files")
        );
        assert_eq!(
            set_one(dir.path(), POLICY_REVIEW, json!(false)).unwrap()["settings"][POLICY_REVIEW],
            json!(false)
        );
        assert_eq!(ax_json(dir.path())["policy"]["stacks"], json!(["rust"]));
    }

    #[test]
    fn a_bad_policy_value_names_the_key_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        for (key, bad, message) in [
            (
                POLICY_STORAGE,
                json!("cloud"),
                "policy.storage must be one of: files, database",
            ),
            (
                POLICY_STORAGE,
                json!(true),
                "policy.storage must be one of: files, database",
            ),
            (
                POLICY_SYNC,
                json!("yes"),
                "policy.sync must be true or false",
            ),
            (
                POLICY_REVIEW,
                json!(1),
                "policy.requireReview must be true or false",
            ),
        ] {
            assert_eq!(set_one(dir.path(), key, bad).unwrap_err(), message);
        }
        // A good value next to a bad one is not saved either.
        let err = run(
            dir.path(),
            json!({ "action": "set", "values": { POLICY_SYNC: true, POLICY_STORAGE: "cloud" } }),
        )
        .unwrap_err();
        assert_eq!(err, "policy.storage must be one of: files, database");
        assert!(!dir.path().join("ax.json").exists());
        std::fs::write(dir.path().join("ax.json"), r#"{"policy":7}"#).unwrap();
        assert_eq!(
            set_one(dir.path(), POLICY_REVIEW, json!(true)).unwrap_err(),
            "ax.json policy is not a JSON object"
        );
    }

    // Slice L, L2: the rules folder is renamed by moving it, under the policy engine's rules.
    fn rules_project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".agents/rules")).unwrap();
        std::fs::write(dir.path().join(".agents/rules/one.mdc"), "# one\n").unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        std::fs::write(dir.path().join(".ax/keep"), "x").unwrap();
        dir
    }

    #[test]
    fn renaming_the_rules_folder_moves_it_and_saves_the_name() {
        let dir = rules_project();
        assert_eq!(
            run(dir.path(), json!({})).unwrap()["settings"][POLICY_DIR],
            json!(".agents")
        );
        let out = set_one(dir.path(), POLICY_DIR, json!("team-rules")).unwrap();
        assert_eq!(out["changed"], json!([POLICY_DIR]));
        assert_eq!(out["settings"][POLICY_DIR], json!("team-rules"));
        assert!(
            dir.path().join("team-rules/rules/one.mdc").is_file(),
            "the folder moved with its files"
        );
        assert!(!dir.path().join(".agents").exists());
        assert_eq!(ax_policy::agents_dir_name(dir.path()), "team-rules");
        assert_eq!(
            ax_json(dir.path())["policy"]["agentsDir"],
            json!("team-rules")
        );
        // The same name again changes and moves nothing.
        assert_eq!(
            set_one(dir.path(), POLICY_DIR, json!("team-rules")).unwrap()["changed"],
            json!([])
        );
        // An empty name is the default again, and the folder moves back.
        let out = set_one(dir.path(), POLICY_DIR, json!("  ")).unwrap();
        assert_eq!(out["settings"][POLICY_DIR], json!(".agents"));
        assert!(dir.path().join(".agents/rules/one.mdc").is_file());
        assert!(!dir.path().join("team-rules").exists());
    }

    #[test]
    fn a_refused_rename_moves_and_saves_nothing() {
        let dir = rules_project();
        std::fs::create_dir_all(dir.path().join("taken")).unwrap();
        std::fs::write(dir.path().join("ax.json"), r#"{"name":"demo"}"#).unwrap();
        let before = std::fs::read_to_string(dir.path().join("ax.json")).unwrap();
        for bad in [
            json!(".ax"),
            json!(".git"),
            json!("a/b"),
            json!("..\\up"),
            json!("../up"),
            json!("/abs"),
            json!("C:rules"),
            json!(7),
            Value::Null,
        ] {
            let err = set_one(dir.path(), POLICY_DIR, bad.clone()).unwrap_err();
            assert!(err.starts_with("policy.agentsDir "), "{bad}: {err}");
        }
        // A folder with that name is already there.
        let err = set_one(dir.path(), POLICY_DIR, json!("taken")).unwrap_err();
        assert_eq!(
            err,
            "policy.agentsDir cannot rename policy directory to taken: that folder already exists"
        );
        // A bad value next to a good name: checked before anything moves.
        let err = run(
            dir.path(),
            json!({ "action": "set", "values": { POLICY_DIR: "fine", POLICY_STORAGE: "cloud" } }),
        )
        .unwrap_err();
        assert_eq!(err, "policy.storage must be one of: files, database");
        // A move that fails saves none of the other values either.
        let err = run(dir.path(), json!({ "action": "set", "values": { POLICY_DIR: "taken", POLICY_SYNC: true, VERBOSE: false } })).unwrap_err();
        assert!(err.contains("already exists"), "{err}");
        assert!(
            dir.path().join(".agents/rules/one.mdc").is_file(),
            "the folder stayed"
        );
        assert!(!dir.path().join("fine").exists());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("ax.json")).unwrap(),
            before
        );
        assert!(ship_text(dir.path()).is_none());
        assert!(dir.path().join(".ax/keep").is_file(), ".ax is never moved");
    }

    #[test]
    fn a_rename_is_saved_together_with_the_other_values() {
        let dir = rules_project();
        let out = run(dir.path(), json!({ "action": "set", "values": { POLICY_DIR: "shared", POLICY_REVIEW: true, BRANCH: "develop" } })).unwrap();
        assert_eq!(out["changed"], json!([BRANCH, POLICY_REVIEW, POLICY_DIR]));
        assert!(dir.path().join("shared/rules/one.mdc").is_file());
        assert_eq!(
            ax_json(dir.path())["policy"],
            json!({"agentsDir":"shared","requireReview":true})
        );
        assert!(ship_text(dir.path()).unwrap().contains("develop"));
        // A project without a rules folder just takes the name.
        let empty = tempfile::tempdir().unwrap();
        set_one(empty.path(), POLICY_DIR, json!("later")).unwrap();
        assert_eq!(ax_policy::agents_dir_name(empty.path()), "later");
        assert!(!empty.path().join("later").exists());
    }

    #[test]
    fn policy_storage_and_review_fall_back_to_the_global_config() {
        let dir = tempfile::tempdir().unwrap();
        let global = r#"{"policy":{"storage":"database","requireReview":true}}"#;
        let out = settings_with_global(dir.path(), &json!({}), Some(global)).unwrap();
        assert_eq!(out["settings"][POLICY_STORAGE], json!("database"));
        assert_eq!(out["settings"][POLICY_REVIEW], json!(true));
        // The project's own value wins.
        std::fs::write(
            dir.path().join("ax.json"),
            r#"{"policy":{"storage":"files","requireReview":false}}"#,
        )
        .unwrap();
        let out = settings_with_global(dir.path(), &json!({}), Some(global)).unwrap();
        assert_eq!(out["settings"][POLICY_STORAGE], json!("files"));
        assert_eq!(out["settings"][POLICY_REVIEW], json!(false));
        // A global file that is not JSON is ignored.
        let out = settings_with_global(
            tempfile::tempdir().unwrap().path(),
            &json!({}),
            Some("{nope"),
        )
        .unwrap();
        assert_eq!(out["settings"][POLICY_STORAGE], json!("files"));
    }

    #[test]
    fn the_schema_describes_the_policy_rows() {
        let schema = schema_json();
        let def = |key: &str| {
            schema
                .as_array()
                .unwrap()
                .iter()
                .find(|d| d["key"] == key)
                .unwrap()
                .clone()
        };
        for key in [POLICY_SYNC, POLICY_REVIEW, POLICY_STORAGE, POLICY_DIR] {
            assert_eq!(def(key)["group"], "policy", "{key}");
        }
        assert_eq!(
            def(POLICY_STORAGE)["options"],
            json!([{"value":"files","label":"Files in the project"},{"value":"database","label":"Database"}])
        );
        assert_eq!(def(POLICY_DIR).get("readOnly"), None);
        assert_eq!(def(POLICY_DIR)["type"], "string");
        assert_eq!(
            schema
                .as_array()
                .unwrap()
                .iter()
                .filter(|d| d.get("readOnly").is_some() && d["group"] != "learned")
                .count(),
            1
        );
    }

    // Optional modules: agent orchestration (agent-orchestration-overhaul SPEC-02).

    fn machine_at(home: &Path, in_run: bool) -> Machine {
        Machine {
            path: Some(home.join(".ax").join("config.json")),
            text: None,
            in_run,
            origin: Origin::Cli,
        }
    }

    fn with_machine(root: &Path, home: &Path, params: Value) -> Result<Value, String> {
        settings_with(root, &params, &machine_at(home, false))
    }

    fn machine_file(home: &Path) -> Option<String> {
        std::fs::read_to_string(home.join(".ax").join("config.json")).ok()
    }

    #[test]
    fn m1_the_module_rows_default_to_off_and_name_their_scope() {
        let (root, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let out = with_machine(root.path(), home.path(), json!({})).unwrap();
        let schema = out["schema"].as_array().unwrap();
        let modules: Vec<&Value> = schema.iter().filter(|d| d["group"] == "modules").collect();
        assert_eq!(modules.len(), 10);
        for def in &modules {
            let key = def["key"].as_str().unwrap();
            let scope = if key.starts_with("orchestration.project.") {
                "project"
            } else {
                "machine"
            };
            assert_eq!(def["scope"], scope, "{key}");
            assert_eq!(out["settings"][key], def["default"], "{key}");
        }
        // Every other row but the learned memory rows is a project row.
        assert!(schema
            .iter()
            .filter(|d| d["group"] != "modules" && d["group"] != "learned")
            .all(|d| d["scope"] == "project"));
        assert_eq!(out["settings"][ORCH_ENABLED], json!(false));
        assert_eq!(out["settings"][ORCH_PROJECT], json!(true));
        assert_eq!(
            out["status"]["modules"]["orchestration"]["enabled"],
            json!(false)
        );
        assert!(machine_file(home.path()).is_none(), "get writes no file");
        assert!(!root.path().join("ax.json").exists());
        let def = |key: &str| schema.iter().find(|d| d["key"] == key).unwrap().clone();
        assert_eq!(def(ORCH_COST)["type"], "number");
        assert_eq!(def(ORCH_COST)["unit"], "USD");
        assert_eq!(def(ORCH_TIMEOUT)["min"], json!(30));
        assert_eq!(def(ORCH_TURNS)["nullable"], json!(true));
        assert_eq!(def(ORCH_RUNTIME)["options"][1]["value"], "claude");
    }

    #[test]
    fn m2_machine_settings_are_saved_in_the_machine_config_and_keep_its_other_keys() {
        let (root, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::fs::create_dir_all(home.path().join(".ax")).unwrap();
        std::fs::write(
            home.path().join(".ax").join("config.json"),
            r#"{"agents":{"keep":1},"orchestration":{"futureKey":"kept"}}"#,
        )
        .unwrap();
        let out = with_machine(
            root.path(),
            home.path(),
            json!({ "action": "set", "values": {
                ORCH_ENABLED: true, ORCH_AUTO_START: false, ORCH_MAX: 4, ORCH_RUNTIME: "claude",
                ORCH_TIMEOUT: 600, ORCH_TURNS: 30, ORCH_COST: 2.505, ORCH_MONTHLY: 150
            }}),
        )
        .unwrap();
        assert_eq!(out["changed"].as_array().unwrap().len(), 8);
        assert_eq!(
            out["status"]["modules"]["orchestration"]["enabled"],
            json!(true)
        );
        let saved: Value = serde_json::from_str(&machine_file(home.path()).unwrap()).unwrap();
        assert_eq!(saved["agents"], json!({ "keep": 1 }));
        let o = &saved["orchestration"];
        assert_eq!(o["futureKey"], "kept");
        assert_eq!(o["enabled"], true);
        assert!(o["enabledAt"].as_i64().unwrap() > 1_700_000_000_000);
        assert_eq!(o["autoStart"], false);
        assert_eq!(o["maxConcurrency"], 4);
        assert_eq!(o["defaultRuntime"], "claude");
        assert_eq!(o["defaultTimeoutSecs"], 600);
        assert_eq!(o["defaultMaxTurns"], 30);
        assert_eq!(o["defaultMaxCostUsd"], json!(2.51), "rounded to the cent");
        assert_eq!(o["monthlyLimitUsd"], json!(150.0));
        // The project files are not touched by machine keys.
        assert!(!root.path().join("ax.json").exists());
        assert!(ship_text(root.path()).is_none());
        // The enforcing code reads the same values.
        let status =
            ax_orchestrator::settings::status_from(machine_file(home.path()).as_deref(), None);
        assert!(status.enabled && status.notes.is_empty());
        assert_eq!(status.machine.max_concurrency, 4);
        // Null switches a default off; an empty runtime is "none".
        with_machine(
            root.path(),
            home.path(),
            json!({ "action": "set", "values": {
                ORCH_COST: null, ORCH_RUNTIME: ""
            }}),
        )
        .unwrap();
        let saved: Value = serde_json::from_str(&machine_file(home.path()).unwrap()).unwrap();
        assert!(saved["orchestration"].get("defaultMaxCostUsd").is_none());
        assert!(saved["orchestration"].get("defaultRuntime").is_none());
        // No temporary file is left next to the config.
        let names: Vec<String> = std::fs::read_dir(home.path().join(".ax"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            names
                .iter()
                .all(|n| n == "config.json" || n == "config.json.lock"),
            "{names:?}"
        );
    }

    #[test]
    fn m3_switching_on_records_when_and_switching_off_keeps_the_data() {
        let (root, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let set = |on: bool| {
            with_machine(
                root.path(),
                home.path(),
                json!({ "action": "set", "values": { ORCH_ENABLED: on } }),
            )
            .unwrap()
        };
        set(true);
        let first: Value = serde_json::from_str(&machine_file(home.path()).unwrap()).unwrap();
        let at = first["orchestration"]["enabledAt"].as_i64().unwrap();
        set(false);
        let off: Value = serde_json::from_str(&machine_file(home.path()).unwrap()).unwrap();
        assert_eq!(off["orchestration"]["enabled"], false);
        std::thread::sleep(std::time::Duration::from_millis(3));
        set(true);
        let again: Value = serde_json::from_str(&machine_file(home.path()).unwrap()).unwrap();
        assert!(again["orchestration"]["enabledAt"].as_i64().unwrap() > at);
    }

    #[test]
    fn m4_a_bad_module_value_names_the_key_and_writes_nothing() {
        let (root, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for (key, value) in [
            (ORCH_ENABLED, json!("yes")),
            (ORCH_MAX, json!(0)),
            (ORCH_MAX, json!(33)),
            (ORCH_RUNTIME, json!("cursor")),
            (ORCH_TIMEOUT, json!(10)),
            (ORCH_TURNS, json!(0)),
            (ORCH_COST, json!(0)),
            (ORCH_MONTHLY, json!(-5)),
            (ORCH_PROJECT, json!("no")),
            (ORCH_PROJECT_MAX, json!(99)),
        ] {
            let problem = with_machine(
                root.path(),
                home.path(),
                json!({ "action": "set", "values": { key: value } }),
            )
            .unwrap_err();
            assert!(problem.contains(key), "{key}: {problem}");
        }
        // A valid key next to an invalid one is not saved either.
        with_machine(
            root.path(),
            home.path(),
            json!({ "action": "set", "values": {
                ORCH_ENABLED: true, ORCH_MAX: 0
            }}),
        )
        .unwrap_err();
        assert!(machine_file(home.path()).is_none());
        assert!(!root.path().join("ax.json").exists());
    }

    #[test]
    fn m5_a_project_restricts_and_never_overrides_the_machine() {
        let (root, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        // The machine is off: the project saying yes changes nothing.
        let out = with_machine(
            root.path(),
            home.path(),
            json!({ "action": "set", "values": { ORCH_PROJECT: true } }),
        )
        .unwrap();
        assert_eq!(
            out["status"]["modules"]["orchestration"]["enabled"],
            json!(false)
        );
        with_machine(
            root.path(),
            home.path(),
            json!({ "action": "set", "values": { ORCH_ENABLED: true, ORCH_MAX: 4 } }),
        )
        .unwrap();
        let out = with_machine(
            root.path(),
            home.path(),
            json!({ "action": "set", "values": {
                ORCH_PROJECT: false, ORCH_PROJECT_MAX: 2
            }}),
        )
        .unwrap();
        let status = &out["status"]["modules"]["orchestration"];
        assert_eq!(status["enabled"], json!(false));
        assert_eq!(
            status["reason"],
            json!("agent orchestration is off for this project")
        );
        assert_eq!(status["maxConcurrency"], json!(2));
        let project: Value =
            serde_json::from_str(&std::fs::read_to_string(root.path().join("ax.json")).unwrap())
                .unwrap();
        assert_eq!(
            project["orchestration"],
            json!({ "enabled": false, "maxConcurrency": 2 })
        );
        // The machine config holds no project value.
        let machine: Value = serde_json::from_str(&machine_file(home.path()).unwrap()).unwrap();
        assert_eq!(machine["orchestration"]["maxConcurrency"], 4);
        // Null removes the project limit again.
        with_machine(
            root.path(),
            home.path(),
            json!({ "action": "set", "values": { ORCH_PROJECT_MAX: null } }),
        )
        .unwrap();
        let project: Value =
            serde_json::from_str(&std::fs::read_to_string(root.path().join("ax.json")).unwrap())
                .unwrap();
        assert!(project["orchestration"].get("maxConcurrency").is_none());
    }

    #[test]
    fn m6_an_agent_run_cannot_change_the_module() {
        let (root, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let in_run = machine_at(home.path(), true);
        for key in [ORCH_ENABLED, ORCH_PROJECT, ORCH_MAX] {
            let value = if key == ORCH_MAX {
                json!(2)
            } else {
                json!(true)
            };
            let problem = settings_with(
                root.path(),
                &json!({ "action": "set", "values": { key: value } }),
                &in_run,
            )
            .unwrap_err();
            assert!(problem.contains("agent run"), "{problem}");
        }
        assert!(machine_file(home.path()).is_none());
        // Reading works, and other settings stay changeable.
        settings_with(root.path(), &json!({}), &in_run).unwrap();
        settings_with(
            root.path(),
            &json!({ "action": "set", "values": { BRANCH: "develop" } }),
            &in_run,
        )
        .unwrap();
    }

    /// Review round 6: `ax settings` finds a run through the project store.
    /// A store that exists but cannot be opened is never the owner.
    #[tokio::test]
    async fn a_project_store_that_cannot_be_opened_is_never_the_owner() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join(".ax")).unwrap();
        std::fs::write(root.path().join(".ax").join("ax.db"), "not a database").unwrap();
        // P13: a learned memory switch is guarded the same way.
        for key in [ORCH_PROJECT_MAX, LM_PROJECT_LEARNED] {
            let value = if key == ORCH_PROJECT_MAX {
                json!(2)
            } else {
                json!(false)
            };
            let problem = settings_tool(
                root.path(),
                &json!({ "action": "set", "values": { key: value } }),
                Origin::Cli,
            )
            .await
            .unwrap_err();
            assert!(problem.contains("cannot be read"), "{key}: {problem}");
        }
        assert!(!root.path().join("ax.json").exists());
        // Review round 7: reading the settings, and changing one that is not
        // an orchestration setting, never open the store.
        settings_tool(root.path(), &json!({ "action": "get" }), Origin::Cli)
            .await
            .unwrap();
        settings_tool(
            root.path(),
            &json!({ "action": "set", "values": { BRANCH: "develop" } }),
            Origin::Cli,
        )
        .await
        .unwrap();
    }

    #[test]
    fn m7_a_broken_machine_config_is_reported_and_never_replaced() {
        let (root, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::fs::create_dir_all(home.path().join(".ax")).unwrap();
        let path = home.path().join(".ax").join("config.json");
        std::fs::write(&path, "{ broken").unwrap();
        let problem = with_machine(
            root.path(),
            home.path(),
            json!({ "action": "set", "values": { ORCH_ENABLED: true } }),
        )
        .unwrap_err();
        assert!(problem.contains("config.json"), "{problem}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ broken");
        // Reading still answers, with the module off.
        let out = with_machine(root.path(), home.path(), json!({})).unwrap();
        assert_eq!(out["settings"][ORCH_ENABLED], json!(false));
        assert_eq!(
            out["status"]["modules"]["orchestration"]["enabled"],
            json!(false)
        );
    }

    #[test]
    fn m8_ax_json_changed_meanwhile_is_not_overwritten() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("ax.json"), r#"{"someone":"else"}"#).unwrap();
        let problem = save_ax_json(root.path(), "{}", "{\"mine\":1}\n".into()).unwrap_err();
        assert!(problem.contains("changed"), "{problem}");
        assert_eq!(
            std::fs::read_to_string(root.path().join("ax.json")).unwrap(),
            r#"{"someone":"else"}"#
        );
        save_ax_json(
            root.path(),
            r#"{"someone":"else"}"#,
            "{\"mine\":1}\n".into(),
        )
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(root.path().join("ax.json")).unwrap(),
            "{\"mine\":1}\n"
        );
        assert!(
            root.path().join(".ax").join("ax.json.lock").exists(),
            "the shared lock was used"
        );
    }

    #[test]
    fn m9_a_restore_puts_back_the_raw_machine_values_and_keeps_enabled_at() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".ax")).unwrap();
        let path = home.path().join(".ax").join("config.json");
        const ENABLED: &[&str] = &["orchestration", "enabled"];
        const MAX: &[&str] = &["orchestration", "maxConcurrency"];
        let prior = json!({"enabled": true, "enabledAt": 111, "keep": 1});
        let prior_root = json!({"agents": {}, "orchestration": prior});
        std::fs::write(&path, prior_root.to_string()).unwrap();
        // A set switched it off and set a concurrency the file never had.
        let mut after = Map::new();
        after.insert(ORCH_ENABLED.into(), json!(false));
        after.insert(ORCH_MAX.into(), json!(3));
        let changed = [(ORCH_ENABLED, ENABLED), (ORCH_MAX, MAX)];
        save_machine(&path, &changed, &after).unwrap();
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            saved["orchestration"]["enabledAt"],
            json!(111),
            "switching off stamps nothing"
        );
        restore_machine(&path, &changed, Some(&prior_root)).unwrap();
        let back: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(back["orchestration"], prior, "exactly as stored");

        // A set that did not touch the switch leaves enabledAt alone, even a newer one.
        let only_max = [(ORCH_MAX, MAX)];
        save_machine(&path, &only_max, &after).unwrap();
        let mut newer: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        newer["orchestration"]["enabledAt"] = json!(222);
        std::fs::write(&path, newer.to_string()).unwrap();
        restore_machine(&path, &only_max, Some(&prior_root)).unwrap();
        let back: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(back["orchestration"]["enabledAt"], json!(222));
        assert!(back["orchestration"].get("maxConcurrency").is_none());
        assert_eq!(back["agents"], json!({}));

        // Switched on by the set: the stamp it wrote goes again.
        let off = json!({"enabled": false});
        std::fs::write(&path, json!({"orchestration": off}).to_string()).unwrap();
        let mut on = Map::new();
        on.insert(ORCH_ENABLED.into(), json!(true));
        let changed = [(ORCH_ENABLED, ENABLED)];
        save_machine(&path, &changed, &on).unwrap();
        let stamped: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(
            stamped["orchestration"]["enabledAt"].is_i64(),
            "the set stamped it"
        );
        restore_machine(&path, &changed, Some(&json!({"orchestration": off}))).unwrap();
        let back: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(back["orchestration"], off);

        // No orchestration section before: none after.
        std::fs::write(&path, json!({"agents": {"x": 1}}).to_string()).unwrap();
        save_machine(&path, &changed, &on).unwrap();
        restore_machine(&path, &changed, None).unwrap();
        let back: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(back, json!({"agents": {"x": 1}}));
    }

    // Learned memory and training (P13 decision 1, OD-35 answers 1 and 2).

    const LEARNED_SWITCHES: [&str; 3] = [LM_LAYER, LM_LEARNED, LM_TRAINING];
    const LEARNED_PROJECT_ROWS: [&str; 2] = [LM_PROJECT_LEARNED, LM_PROJECT_TRAINING];

    fn write_machine(home: &Path, value: &Value) {
        std::fs::create_dir_all(home.join(".ax")).unwrap();
        std::fs::write(home.join(".ax").join("config.json"), value.to_string()).unwrap();
    }

    fn project_json(root: &Path) -> Value {
        serde_json::from_str(&std::fs::read_to_string(root.join("ax.json")).unwrap()).unwrap()
    }

    fn learned_status(out: &Value) -> &Value {
        &out["status"]["modules"]["learnedMemory"]
    }

    #[test]
    fn m6_learned_rows_default_to_off_with_machine_scope() {
        let (root, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let out = with_machine(root.path(), home.path(), json!({})).unwrap();
        let schema = out["schema"].as_array().unwrap();
        let learned: Vec<&Value> = schema.iter().filter(|d| d["group"] == "learned").collect();
        assert_eq!(learned.len(), 19);
        for def in &learned {
            let key = def["key"].as_str().unwrap();
            let scope = if LEARNED_PROJECT_ROWS.contains(&key) {
                "project"
            } else {
                "machine"
            };
            assert_eq!(def["scope"], scope, "{key}");
            assert_eq!(out["settings"][key], def["default"], "{key}");
            assert_eq!(
                def["type"] == "boolean",
                def["default"].is_boolean(),
                "{key}"
            );
        }
        for key in LEARNED_SWITCHES {
            assert_eq!(out["settings"][key], json!(false), "{key}");
            assert!(machine_field(key).is_some(), "{key}");
        }
        for key in LEARNED_PROJECT_ROWS {
            assert_eq!(out["settings"][key], json!(true), "{key}");
        }
        let layer = learned.iter().find(|d| d["key"] == LM_LAYER).unwrap();
        assert!(
            layer["description"].as_str().unwrap().contains("recall"),
            "the layer row says it also routes recall"
        );
        let status = learned_status(&out);
        assert_eq!(status["enabled"], json!(false));
        assert!(status["reason"]
            .as_str()
            .unwrap()
            .contains("memoryProviders.enabled"));
        assert_eq!(status["training"]["enabled"], json!(false));
        assert!(status["training"]["reason"].is_string());
        assert_eq!(status["providers"]["enabled"], json!(false));
        assert_eq!(status["providers"]["kinds"], json!([]));
        assert_eq!(status["providers"]["order"], json!(["hybrid", "lexical"]));
        assert_eq!(status["providers"]["timeoutMs"], json!(250));
        assert_eq!(status["warnings"], json!([]));
        assert!(machine_file(home.path()).is_none(), "get writes no file");
        assert!(!root.path().join("ax.json").exists());
    }

    #[test]
    fn m7_learned_switch_is_saved_in_the_machine_file_and_keeps_other_keys() {
        let (root, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        write_machine(
            home.path(),
            &json!({
                "agents": { "keep": 1 },
                "memoryProviders": { "schemaVersion": 1, "timeoutMs": 100, "providers": { "lexical": false } },
                "learnedMemory": { "training": { "trainer": { "command": ["trainer", "--run"] } } }
            }),
        );
        let out = with_machine(
            root.path(),
            home.path(),
            json!({ "action": "set", "values": {
                LM_LAYER: true, LM_LEARNED: true, LM_TRAINING: true
            }}),
        )
        .unwrap();
        assert_eq!(out["changed"], json!(LEARNED_SWITCHES));
        let status = learned_status(&out);
        assert_eq!(status["enabled"], json!(true));
        assert_eq!(status["reason"], Value::Null);
        assert_eq!(status["training"]["enabled"], json!(true));
        assert_eq!(status["providers"]["timeoutMs"], json!(100));
        assert!(status["providers"]["kinds"]
            .as_array()
            .unwrap()
            .contains(&json!("learned")));
        assert!(!status["providers"]["kinds"]
            .as_array()
            .unwrap()
            .contains(&json!("lexical")));
        let saved: Value = serde_json::from_str(&machine_file(home.path()).unwrap()).unwrap();
        assert_eq!(saved["agents"], json!({ "keep": 1 }));
        assert_eq!(saved["memoryProviders"]["enabled"], json!(true));
        assert_eq!(saved["memoryProviders"]["schemaVersion"], json!(1));
        assert_eq!(saved["memoryProviders"]["timeoutMs"], json!(100));
        assert_eq!(
            saved["memoryProviders"]["providers"],
            json!({ "lexical": false, "learned": true })
        );
        assert_eq!(saved["learnedMemory"]["training"]["enabled"], json!(true));
        assert_eq!(
            saved["learnedMemory"]["training"]["trainer"],
            json!({ "command": ["trainer", "--run"] })
        );
        assert!(
            saved.get("orchestration").is_none(),
            "no other module section is made"
        );
        // The project files are not touched by machine keys.
        assert!(!root.path().join("ax.json").exists());
        assert!(ship_text(root.path()).is_none());
        // The gate code reads the same file.
        let path = home.path().join(".ax").join("config.json");
        assert!(ax_knowledge::config::gate_with(Some(&path), root.path()).enabled);
        // Switching learned memory off keeps the layer and the trainer.
        let out = with_machine(
            root.path(),
            home.path(),
            json!({ "action": "set", "values": { LM_LEARNED: false } }),
        )
        .unwrap();
        assert_eq!(learned_status(&out)["enabled"], json!(false));
        assert_eq!(learned_status(&out)["training"]["enabled"], json!(false));
        let saved: Value = serde_json::from_str(&machine_file(home.path()).unwrap()).unwrap();
        assert_eq!(saved["memoryProviders"]["enabled"], json!(true));
        assert_eq!(
            saved["memoryProviders"]["providers"]["learned"],
            json!(false)
        );
        assert_eq!(
            saved["learnedMemory"]["training"]["trainer"]["command"],
            json!(["trainer", "--run"])
        );
        // A bad value names the key and writes nothing.
        let before = machine_file(home.path());
        let problem = with_machine(
            root.path(),
            home.path(),
            json!({ "action": "set", "values": { LM_LEARNED: "yes" } }),
        )
        .unwrap_err();
        assert!(problem.contains(LM_LEARNED), "{problem}");
        assert_eq!(machine_file(home.path()), before);
    }

    #[test]
    fn m8_a_project_restricts_learned_memory_and_training_never_enables() {
        let (root, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        // The machine is off: the project saying yes changes nothing.
        let out = with_machine(
            root.path(),
            home.path(),
            json!({ "action": "set", "values": {
                LM_PROJECT_LEARNED: true, LM_PROJECT_TRAINING: true
            }}),
        )
        .unwrap();
        assert_eq!(out["changed"], json!([]));
        assert_eq!(learned_status(&out)["enabled"], json!(false));
        assert!(!root.path().join("ax.json").exists());
        // An ax.json that says yes cannot switch on what the machine has off.
        std::fs::write(
            root.path().join("ax.json"),
            json!({ "memoryProviders": { "enabled": true, "providers": { "learned": true } } })
                .to_string(),
        )
        .unwrap();
        let out = with_machine(root.path(), home.path(), json!({})).unwrap();
        assert_eq!(learned_status(&out)["enabled"], json!(false));
        std::fs::remove_file(root.path().join("ax.json")).unwrap();

        write_machine(
            home.path(),
            &json!({ "learnedMemory": { "training": { "trainer": { "command": ["trainer"] } } } }),
        );
        let out = with_machine(
            root.path(),
            home.path(),
            json!({ "action": "set", "values": {
                LM_LAYER: true, LM_LEARNED: true, LM_TRAINING: true
            }}),
        )
        .unwrap();
        assert_eq!(learned_status(&out)["enabled"], json!(true));
        assert_eq!(learned_status(&out)["training"]["enabled"], json!(true));
        let machine_before = machine_file(home.path());

        // The project switches both off for itself.
        let out = with_machine(
            root.path(),
            home.path(),
            json!({ "action": "set", "values": {
                LM_PROJECT_LEARNED: false, LM_PROJECT_TRAINING: false
            }}),
        )
        .unwrap();
        let status = learned_status(&out);
        assert_eq!(status["enabled"], json!(false));
        assert_eq!(
            status["reason"],
            json!("learned memory is off for this project")
        );
        assert_eq!(status["training"]["enabled"], json!(false));
        assert_eq!(
            project_json(root.path()),
            json!({
                "memoryProviders": { "providers": { "learned": false } },
                "learnedMemory": { "training": { "enabled": false } }
            })
        );
        assert_eq!(
            machine_file(home.path()),
            machine_before,
            "the machine file holds no project value"
        );

        // Training only: learned memory stays on.
        let out = with_machine(
            root.path(),
            home.path(),
            json!({ "action": "set", "values": { LM_PROJECT_LEARNED: true } }),
        )
        .unwrap();
        let status = learned_status(&out);
        assert_eq!(status["enabled"], json!(true));
        assert_eq!(status["training"]["enabled"], json!(false));
        assert_eq!(
            status["training"]["reason"],
            json!("training is off for this project")
        );
        assert_eq!(
            project_json(root.path()),
            json!({ "learnedMemory": { "training": { "enabled": false } } }),
            "lifting a restriction removes it and the objects that only held it"
        );

        // Lifting the last restriction restores the machine's decision.
        let out = with_machine(
            root.path(),
            home.path(),
            json!({ "action": "set", "values": { LM_PROJECT_TRAINING: true } }),
        )
        .unwrap();
        assert_eq!(learned_status(&out)["training"]["enabled"], json!(true));
        assert_eq!(project_json(root.path()), json!({}));
    }

    #[test]
    fn m9_trainer_command_and_limits_are_read_only() {
        let (root, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        write_machine(
            home.path(),
            &json!({ "learnedMemory": {
                "training": {
                    "trainer": { "command": ["python", "train.py"] },
                    "allowExternalTraining": true,
                    "maxMemoryMb": 8000
                },
                "knowledge": { "maxRecords": 500 }
            }}),
        );
        std::fs::write(
            root.path().join("ax.json"),
            json!({ "learnedMemory": { "training": { "maxMemoryMb": 4000 } } }).to_string(),
        )
        .unwrap();
        let out = with_machine(root.path(), home.path(), json!({})).unwrap();
        let settings = &out["settings"];
        assert_eq!(settings[LM_TRAINER_COMMAND], json!("python\ntrain.py"));
        assert_eq!(settings[LM_TRAINER_DIR], json!(""));
        assert_eq!(settings[LM_BASE_MODELS], json!(""));
        assert_eq!(
            settings[LM_EXTERNAL],
            json!(false),
            "never effective in this release"
        );
        assert_eq!(
            settings[LM_MAX_MEMORY],
            json!(4000),
            "the project lowers it"
        );
        assert_eq!(settings[LM_MAX_RECORDS], json!(500));
        assert_eq!(
            settings[LM_MAX_JOBS],
            json!(ax_training::config::DEFAULT_MAX_PARALLEL_JOBS)
        );
        let schema = out["schema"].as_array().unwrap();
        for key in LEARNED_READ_ONLY {
            let def = schema.iter().find(|d| d["key"] == *key).unwrap();
            assert_eq!(def["readOnly"], json!(true), "{key}");
            assert_eq!(def["scope"], "machine", "{key}");
        }
        for key in LEARNED_SWITCHES.iter().chain(&LEARNED_PROJECT_ROWS) {
            let def = schema.iter().find(|d| d["key"] == *key).unwrap();
            assert!(def.get("readOnly").is_none(), "{key}");
        }
        let machine_before = machine_file(home.path());
        let project_before = std::fs::read_to_string(root.path().join("ax.json")).unwrap();
        for origin in [Origin::Cli, Origin::Remote] {
            let machine = Machine {
                origin,
                ..machine_at(home.path(), false)
            };
            for key in LEARNED_READ_ONLY {
                let value = if *key == LM_TRAINER_COMMAND {
                    json!("sh\n-c\nanything")
                } else if *key == LM_EXTERNAL {
                    json!(true)
                } else {
                    json!(1)
                };
                let problem = settings_with(
                    root.path(),
                    &json!({ "action": "set", "values": { *key: value } }),
                    &machine,
                )
                .unwrap_err();
                assert!(
                    problem.contains(key) && problem.contains("read-only"),
                    "{problem}"
                );
            }
        }
        assert_eq!(machine_file(home.path()), machine_before);
        assert_eq!(
            std::fs::read_to_string(root.path().join("ax.json")).unwrap(),
            project_before
        );
    }

    #[test]
    fn m10_status_reports_the_gate_the_knowledge_code_reads() {
        let (root, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let path = home.path().join(".ax").join("config.json");
        let trainer =
            json!({ "training": { "enabled": true, "trainer": { "command": ["trainer"] } } });
        let cases = [
            (json!({}), None),
            (json!({ "memoryProviders": { "enabled": true } }), None),
            (
                json!({ "memoryProviders": { "enabled": true, "providers": { "learned": true } } }),
                None,
            ),
            (
                json!({
                    "memoryProviders": { "enabled": true, "providers": { "learned": true } },
                    "learnedMemory": trainer.clone()
                }),
                None,
            ),
            (
                json!({
                    "memoryProviders": { "enabled": true, "providers": { "learned": true } },
                    "learnedMemory": trainer.clone()
                }),
                Some(json!({ "learnedMemory": { "training": { "enabled": false } } }).to_string()),
            ),
            (
                json!({
                    "memoryProviders": { "enabled": true, "providers": { "learned": true } },
                    "learnedMemory": trainer.clone()
                }),
                Some(json!({ "memoryProviders": { "enabled": false } }).to_string()),
            ),
            (
                json!({ "memoryProviders": { "enabled": true, "providers": { "learned": true } } }),
                Some("{ not json".to_string()),
            ),
        ];
        let mut seen_on = (false, false);
        for (machine, project) in cases {
            write_machine(home.path(), &machine);
            let ax_json = root.path().join("ax.json");
            match &project {
                Some(text) => std::fs::write(&ax_json, text).unwrap(),
                None => {
                    let _ = std::fs::remove_file(&ax_json);
                }
            }
            let out = with_machine(root.path(), home.path(), json!({})).unwrap();
            let status = learned_status(&out);
            let gate = ax_knowledge::config::gate_with(Some(&path), root.path());
            let training = ax_training::training_gate(Some(&path), root.path());
            let layer = ax_memory::provider::load_config(Some(&path), root.path()).config;
            let case = format!("{machine} / {project:?}");
            assert_eq!(status["enabled"], json!(gate.enabled), "{case}");
            assert_eq!(
                status["training"]["enabled"],
                json!(training.enabled),
                "{case}"
            );
            assert_eq!(
                status["providers"]["enabled"],
                json!(layer.enabled),
                "{case}"
            );
            assert_eq!(status["reason"].is_null(), gate.enabled, "{case}");
            assert_eq!(
                status["training"]["reason"].is_null(),
                training.enabled,
                "{case}"
            );
            for warning in &gate.warnings {
                assert!(
                    status["warnings"]
                        .as_array()
                        .unwrap()
                        .contains(&json!(warning)),
                    "{case}: {warning}"
                );
            }
            seen_on.0 |= gate.enabled;
            seen_on.1 |= training.enabled;
        }
        assert_eq!(seen_on, (true, true), "the cases switch both gates on");
        // A broken project file fails closed and says so.
        let out = with_machine(root.path(), home.path(), json!({})).unwrap();
        assert_eq!(learned_status(&out)["enabled"], json!(false));
        assert!(!learned_status(&out)["warnings"]
            .as_array()
            .unwrap()
            .is_empty());
    }

    #[test]
    fn m11_learned_keys_are_refused_from_an_agent_run_and_the_local_mcp_server() {
        let (root, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let in_run = machine_at(home.path(), true);
        let local = Machine {
            origin: Origin::LocalMcp,
            ..machine_at(home.path(), false)
        };
        // A run is refused whatever it came through.
        let run_over_remote = Machine {
            origin: Origin::Remote,
            ..machine_at(home.path(), true)
        };
        for (machine, why) in [
            (&in_run, "agent run"),
            (&run_over_remote, "agent run"),
            (&local, "local MCP server"),
        ] {
            for key in LEARNED_SWITCHES.iter().chain(&LEARNED_PROJECT_ROWS) {
                let value = json!(!LEARNED_PROJECT_ROWS.contains(key));
                let problem = settings_with(
                    root.path(),
                    &json!({ "action": "set", "values": { *key: value } }),
                    machine,
                )
                .unwrap_err();
                // OD-36: outside a run, a machine-wide switch names the CLI.
                let why = if machine.in_run || LEARNED_PROJECT_ROWS.contains(key) {
                    why
                } else {
                    MACHINE_WIDE_REASON
                };
                assert!(problem.contains(key) && problem.contains(why), "{problem}");
            }
            // Next to an allowed key: nothing is saved.
            let ship_before = ship_text(root.path());
            settings_with(
                root.path(),
                &json!({ "action": "set", "values": { BRANCH: "release", LM_LEARNED: true } }),
                machine,
            )
            .unwrap_err();
            assert_eq!(ship_text(root.path()), ship_before);
            assert!(machine_file(home.path()).is_none());
            assert!(!root.path().join("ax.json").exists());
            // Reading works, and other settings stay changeable.
            let out = settings_with(root.path(), &json!({}), machine).unwrap();
            assert_eq!(learned_status(&out)["enabled"], json!(false));
            settings_with(
                root.path(),
                &json!({ "action": "set", "values": { BRANCH: "develop" } }),
                machine,
            )
            .unwrap();
        }
        // The MCP tool dispatch outside the remote server is the local MCP server.
        assert_eq!(call_origin(), Origin::LocalMcp);
    }

    /// The read-only flag and reason of `key` in an answer's schema.
    fn lock_of(out: &Value, key: &str) -> (Value, Value) {
        let def = out["schema"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["key"] == key)
            .unwrap_or_else(|| panic!("{key}"));
        (def["readOnly"].clone(), def["readOnlyReason"].clone())
    }

    /// OD-36: only `ax settings set` on the machine (the CLI) switches the
    /// machine-wide rows; the remote admin and the local MCP server see them
    /// read-only with the reason. The remote admin still sets the project
    /// restrictions.
    #[tokio::test]
    async fn m12_only_the_cli_switches_the_machine_wide_rows() {
        let (root, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let cli = machine_at(home.path(), false);
        let out = settings_with(
            root.path(),
            &json!({ "action": "set", "values": { LM_LAYER: true, LM_LEARNED: true } }),
            &cli,
        )
        .unwrap();
        assert_eq!(learned_status(&out)["enabled"], json!(true));
        for key in LEARNED_SWITCHES {
            assert_eq!(lock_of(&out, key), (Value::Null, Value::Null), "{key}");
        }
        let out = settings_with(
            root.path(),
            &json!({ "action": "set", "values": { LM_LEARNED: false } }),
            &cli,
        )
        .unwrap();
        assert_eq!(learned_status(&out)["enabled"], json!(false));

        for origin in [Origin::Remote, Origin::LocalMcp] {
            let machine = Machine {
                origin,
                ..machine_at(home.path(), false)
            };
            let out = settings_with(root.path(), &json!({}), &machine).unwrap();
            for key in LEARNED_SWITCHES {
                assert_eq!(
                    lock_of(&out, key),
                    (json!(true), json!(MACHINE_WIDE_REASON)),
                    "{origin:?} {key}"
                );
            }
            for key in LEARNED_PROJECT_ROWS {
                assert_eq!(
                    lock_of(&out, key),
                    (Value::Null, Value::Null),
                    "{origin:?} {key}"
                );
            }
            // A set of each switch, on or off, is refused and writes nothing.
            let before = machine_file(home.path());
            for key in LEARNED_SWITCHES {
                for value in [true, false] {
                    let params = json!({ "action": "set", "values": { key: value } });
                    let problem = settings_with(root.path(), &params, &machine).unwrap_err();
                    assert_eq!(
                        problem,
                        format!("{key}: {MACHINE_WIDE_REASON}"),
                        "{origin:?}"
                    );
                    let remote = remote_machine_wide_refusal(&params).unwrap();
                    assert!(
                        remote.starts_with(REMOTE_MACHINE_WIDE_REFUSAL)
                            && remote.contains(key)
                            && remote.contains(MACHINE_WIDE_REASON),
                        "{remote}"
                    );
                }
            }
            assert_eq!(machine_file(home.path()), before, "{origin:?}");
        }

        // The remote admin sets the project restrictions; the machine file
        // stays as the CLI left it.
        let remote = Machine {
            origin: Origin::Remote,
            ..machine_at(home.path(), false)
        };
        let before = machine_file(home.path());
        let params = json!({ "action": "set", "values": {
            LM_PROJECT_LEARNED: false, LM_PROJECT_TRAINING: false
        }});
        assert_eq!(remote_machine_wide_refusal(&params), None);
        let out = settings_with(root.path(), &params, &remote).unwrap();
        assert_eq!(out["changed"], json!(LEARNED_PROJECT_ROWS));
        assert_eq!(
            project_json(root.path()),
            json!({
                "memoryProviders": { "providers": { "learned": false } },
                "learnedMemory": { "training": { "enabled": false } }
            })
        );
        let out = settings_with(
            root.path(),
            &json!({ "action": "set", "values": {
                LM_PROJECT_LEARNED: true, LM_PROJECT_TRAINING: true
            }}),
            &remote,
        )
        .unwrap();
        assert_eq!(out["changed"], json!(LEARNED_PROJECT_ROWS));
        assert_eq!(project_json(root.path()), json!({}));
        assert_eq!(machine_file(home.path()), before);
        // Next to a project row, a switch refuses the whole set.
        let problem = settings_with(
            root.path(),
            &json!({ "action": "set", "values": {
                LM_PROJECT_LEARNED: false, LM_TRAINING: true
            }}),
            &remote,
        )
        .unwrap_err();
        assert!(problem.contains(MACHINE_WIDE_REASON), "{problem}");
        assert_eq!(project_json(root.path()), json!({}));
        // A get or a set without a switch is no remote refusal.
        assert_eq!(remote_machine_wide_refusal(&json!({})), None);
        assert_eq!(
            remote_machine_wide_refusal(&json!({ "values": { LM_LAYER: true } })),
            None
        );

        // Inside the remote server's caller scope the dispatch is `Remote`.
        let submitter = crate::offline_tool::remote_submitter(true, true, None);
        let origin = crate::offline_tool::with_submitter(submitter, async { call_origin() }).await;
        assert_eq!(origin, Origin::Remote);
    }

    /// P13-C01 (SV-F05): a remote answer shows only whether the trainer
    /// command, its working folder and the base models are set; the CLI on
    /// the machine shows them. Both `get` and the answer of a `set`.
    #[test]
    fn m13_a_remote_answer_hides_the_trainer_and_model_paths() {
        let (root, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let secret_dir = home.path().join("secret-trainer-dir");
        write_machine(
            home.path(),
            &json!({ "learnedMemory": { "training": {
                "trainer": {
                    "command": ["/opt/secret/train", "--token=abc"],
                    "workingDir": secret_dir
                }
            }}}),
        );
        let cli = machine_at(home.path(), false);
        let out = settings_with(root.path(), &json!({}), &cli).unwrap();
        assert_eq!(
            out["settings"][LM_TRAINER_COMMAND],
            json!("/opt/secret/train\n--token=abc")
        );
        let remote = Machine {
            origin: Origin::Remote,
            ..machine_at(home.path(), false)
        };
        for params in [
            json!({}),
            json!({ "action": "set", "values": { BRANCH: "develop" } }),
        ] {
            let out = settings_with(root.path(), &params, &remote).unwrap();
            let settings = &out["settings"];
            assert_eq!(
                settings[LM_TRAINER_COMMAND],
                json!(SET_ON_SERVER),
                "{params}"
            );
            assert_eq!(settings[LM_TRAINER_DIR], json!(SET_ON_SERVER), "{params}");
            assert_eq!(settings[LM_BASE_MODELS], json!(""), "not set: {params}");
            let text = out.to_string();
            for hidden in ["/opt/secret/train", "--token=abc", "secret-trainer-dir"] {
                assert!(!text.contains(hidden), "{hidden}: {text}");
            }
        }
    }
}

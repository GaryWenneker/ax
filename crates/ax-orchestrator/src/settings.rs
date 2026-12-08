//! The optional orchestration module: whether it is on, its machine settings,
//! what a project may restrict, and how a change of state is applied.
//!
//! The machine (`~/.ax/config.json`, key `orchestration`) decides. A project
//! (`ax.json`, key `orchestration`) can only take away: switch the module off
//! for itself or lower the concurrency. Nothing here opens a database, so a
//! status check costs two small file reads.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;
use serde_json::Value;

use crate::error::{Error, Result};

/// Most runs at once on one machine.
pub const MAX_CONCURRENCY: u32 = 32;
/// Shortest and longest default timeout, in seconds.
pub const TIMEOUT_RANGE: (u64, u64) = (30, 86_400);
/// Most turns an agent may be given by default.
pub const MAX_TURNS: u32 = 1_000;
/// Highest default cost limit, in US dollars.
pub const MAX_COST_USD: f64 = 100_000.0;
/// Runtimes a default may name: the ones ax can execute.
pub const RUNTIMES: &[&str] = &["claude"];

/// The machine settings of the module. Defaults: off, nothing automatic,
/// one run at a time, no default runtime, 15 minutes, no turn or cost default.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineSettings {
    pub enabled: bool,
    /// When the module was last switched on (ms since the epoch). A run queued
    /// before it is not started: it waited through an off period.
    pub enabled_at: Option<i64>,
    /// Start the orchestration service with a long-running ax process
    /// (`ax mcp remote serve`, `ax server run`). On by default.
    pub auto_start: bool,
    pub max_concurrency: u32,
    pub default_runtime: Option<String>,
    pub default_timeout_secs: u64,
    pub default_max_turns: Option<u32>,
    /// Reserved for a run whose agent sets no `budget.maxCostUsd`.
    pub default_max_cost_usd: Option<f64>,
    /// Before 11-B: a 30-day cost limit for a project that set no period
    /// limits. It is read as an installation limit per calendar month until
    /// [`crate::runs::migrate_period_limits`] moves it into
    /// `budget.orchestrationLimits` and removes it (SPEC-11 Q11-5).
    pub monthly_limit_usd: Option<f64>,
    /// The orchestration limits of the budget settings: `budget.orchestrationLimits`
    /// in this file and in the project's `ax.json`, with what in them cannot
    /// be read (SPEC-11 U3). Not shown with the machine settings.
    #[serde(skip)]
    pub limits: ax_usage::budget_limits::OrchestrationLimits,
}

impl Default for MachineSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            enabled_at: None,
            auto_start: true,
            max_concurrency: 1,
            default_runtime: None,
            default_timeout_secs: 900,
            default_max_turns: None,
            default_max_cost_usd: None,
            monthly_limit_usd: None,
            limits: Default::default(),
        }
    }
}

/// What a project says. It can only restrict.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectRestrictions {
    /// `Some(false)` switches the module off for this project.
    pub enabled: Option<bool>,
    /// Lowers the machine's maximum; never raises it.
    pub max_concurrency: Option<u32>,
    /// When the project last switched the module back on (ms).
    pub enabled_at: Option<i64>,
}

/// The module state one operation sees.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleStatus {
    pub enabled: bool,
    /// Why it is off; `None` when on.
    pub reason: Option<String>,
    pub machine: MachineSettings,
    pub project: ProjectRestrictions,
    /// The concurrency that applies: the machine's, lowered by the project.
    pub max_concurrency: u32,
    /// The later of the machine's and the project's last switch-on: a run
    /// that entered the queue before it does not start.
    pub enabled_at: Option<i64>,
    /// Values that were ignored, each with the reason.
    pub notes: Vec<String>,
}

/// What an operation does, for the gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Look at definitions, runs, logs and status.
    Read,
    /// Stop work: cancel a run, turn the kill switch on, export data.
    Shutdown,
    /// Create or change definitions and limits.
    Author,
    /// Anything that can start or continue a run.
    Execute,
}

impl ModuleStatus {
    /// The module on with default settings; for tests and embedders.
    pub fn on() -> Self {
        Self::from_parts(
            MachineSettings {
                enabled: true,
                ..MachineSettings::default()
            },
            ProjectRestrictions::default(),
            Vec::new(),
        )
    }

    /// The module off for `reason`.
    pub fn off(reason: impl Into<String>) -> Self {
        let mut status = Self::from_parts(
            MachineSettings::default(),
            ProjectRestrictions::default(),
            Vec::new(),
        );
        status.reason = Some(reason.into());
        status
    }

    fn from_parts(
        machine: MachineSettings,
        project: ProjectRestrictions,
        notes: Vec<String>,
    ) -> Self {
        let reason = if !machine.enabled {
            Some("agent orchestration is off on this machine".to_string())
        } else if project.enabled == Some(false) {
            Some("agent orchestration is off for this project".to_string())
        } else {
            None
        };
        let max_concurrency = project
            .max_concurrency
            .map_or(machine.max_concurrency, |p| p.min(machine.max_concurrency))
            .max(1);
        let enabled_at = machine.enabled_at.max(project.enabled_at);
        Self {
            enabled: reason.is_none(),
            reason,
            machine,
            project,
            max_concurrency,
            enabled_at,
            notes,
        }
    }

    /// Ok when the module allows `access`. Off, it allows reading and stopping only.
    pub fn require(&self, access: Access) -> Result<()> {
        if self.enabled || matches!(access, Access::Read | Access::Shutdown) {
            return Ok(());
        }
        // Name the switch that is off: the project's own, or the machine's.
        let key = if self.machine.enabled {
            "orchestration.project.enabled"
        } else {
            "orchestration.enabled"
        };
        Err(Error::Disabled(format!(
            "{}. Turn it on under Settings > Optional modules, or with \
             `ax settings set {key}=true`",
            self.reason
                .as_deref()
                .unwrap_or("agent orchestration is off")
        )))
    }
}

/// Where the module state comes from. Read again for every check, so a change
/// in the settings applies to the next operation without a restart.
pub trait ModuleSource: Send + Sync + std::fmt::Debug {
    fn status(&self) -> ModuleStatus;
}

/// A fixed state, for tests and for callers that decided already.
impl ModuleSource for ModuleStatus {
    fn status(&self) -> ModuleStatus {
        self.clone()
    }
}

/// The machine config file and the project's `ax.json`.
#[derive(Debug, Clone)]
pub struct ConfigFiles {
    pub machine: Option<PathBuf>,
    pub project_root: Option<PathBuf>,
}

impl ConfigFiles {
    /// `~/.ax/config.json` (through `home`) and the project at `root`.
    pub fn new(home: Option<&Path>, root: Option<&Path>) -> Self {
        Self {
            machine: home.map(|home| home.join(".ax").join("config.json")),
            project_root: root.map(Path::to_path_buf),
        }
    }

    pub fn shared(self) -> Arc<dyn ModuleSource> {
        Arc::new(self)
    }
}

impl ModuleSource for ConfigFiles {
    fn status(&self) -> ModuleStatus {
        let read = |path: Option<PathBuf>| path.and_then(|p| std::fs::read_to_string(p).ok());
        status_from(
            read(self.machine.clone()).as_deref(),
            read(self.project_root.as_ref().map(|r| r.join("ax.json"))).as_deref(),
        )
    }
}

/// The module state from the raw text of the machine config and of `ax.json`.
/// A file that does not parse turns the module off and is named in `notes`.
pub fn status_from(machine_json: Option<&str>, project_json: Option<&str>) -> ModuleStatus {
    let mut notes = Vec::new();
    // A broken machine file is read as "off": the default.
    let mut machine = section("global config", machine_json, &mut notes)
        .map(|s| machine_settings(&s, &mut notes))
        .unwrap_or_default();
    // The limits are read whatever the module's state; with the module off
    // nothing checks them, and no database is opened to read them.
    machine.limits =
        ax_usage::budget_limits::parse_orchestration_limits(machine_json, project_json);
    let project = match section("ax.json", project_json, &mut notes) {
        Ok(s) => project_restrictions(&s, &mut notes),
        // A project file that does not parse cannot be read as "allowed".
        Err(true) => ProjectRestrictions {
            enabled: Some(false),
            ..ProjectRestrictions::default()
        },
        Err(false) => ProjectRestrictions::default(),
    };
    ModuleStatus::from_parts(machine, project, notes)
}

/// The `orchestration` object of a config file. `Err(true)`: the file is
/// broken; `Err(false)`: there is no file or no section.
fn section(
    label: &str,
    text: Option<&str>,
    notes: &mut Vec<String>,
) -> std::result::Result<serde_json::Map<String, Value>, bool> {
    let Some(text) = text else { return Err(false) };
    if text.trim().is_empty() {
        return Err(false);
    }
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        notes.push(format!("{label}: not valid JSON, so orchestration is off"));
        return Err(true);
    };
    match value.get("orchestration") {
        None | Some(Value::Null) => Err(false),
        Some(Value::Object(map)) => Ok(map.clone()),
        Some(_) => {
            notes.push(format!(
                "{label}: orchestration must be an object, so orchestration is off"
            ));
            Err(true)
        }
    }
}

fn note_bad(notes: &mut Vec<String>, key: &str, rule: &str) {
    notes.push(format!("orchestration.{key} {rule}; the default is used"));
}

fn machine_settings(
    map: &serde_json::Map<String, Value>,
    notes: &mut Vec<String>,
) -> MachineSettings {
    let mut out = MachineSettings::default();
    match map.get("enabled") {
        None | Some(Value::Null) => {}
        Some(Value::Bool(on)) => out.enabled = *on,
        Some(_) => notes
            .push("global config: orchestration.enabled must be true or false; it is off".into()),
    }
    if let Some(at) = map.get("enabledAt").and_then(Value::as_i64) {
        out.enabled_at = Some(at);
    }
    match map.get("autoStart") {
        None | Some(Value::Null) => {}
        Some(Value::Bool(on)) => out.auto_start = *on,
        Some(_) => note_bad(notes, "autoStart", "must be true or false"),
    }
    if let Some(value) = map.get("maxConcurrency").filter(|v| !v.is_null()) {
        match value.as_u64().and_then(|n| u32::try_from(n).ok()) {
            Some(n) if (1..=MAX_CONCURRENCY).contains(&n) => out.max_concurrency = n,
            _ => note_bad(
                notes,
                "maxConcurrency",
                &format!("must be 1 to {MAX_CONCURRENCY}"),
            ),
        }
    }
    if let Some(value) = map.get("defaultRuntime").filter(|v| !v.is_null()) {
        match value.as_str() {
            Some("") => {}
            Some(name) if RUNTIMES.contains(&name) => out.default_runtime = Some(name.into()),
            _ => note_bad(notes, "defaultRuntime", "names no runtime ax can execute"),
        }
    }
    if let Some(value) = map.get("defaultTimeoutSecs").filter(|v| !v.is_null()) {
        match value.as_u64() {
            Some(n) if (TIMEOUT_RANGE.0..=TIMEOUT_RANGE.1).contains(&n) => {
                out.default_timeout_secs = n;
            }
            _ => note_bad(
                notes,
                "defaultTimeoutSecs",
                &format!("must be {} to {} seconds", TIMEOUT_RANGE.0, TIMEOUT_RANGE.1),
            ),
        }
    }
    if let Some(value) = map.get("defaultMaxTurns").filter(|v| !v.is_null()) {
        match value.as_u64().and_then(|n| u32::try_from(n).ok()) {
            Some(n) if (1..=MAX_TURNS).contains(&n) => out.default_max_turns = Some(n),
            _ => note_bad(
                notes,
                "defaultMaxTurns",
                &format!("must be 1 to {MAX_TURNS}"),
            ),
        }
    }
    for (key, slot) in [
        ("defaultMaxCostUsd", &mut out.default_max_cost_usd),
        ("monthlyLimitUsd", &mut out.monthly_limit_usd),
    ] {
        if let Some(value) = map.get(key).filter(|v| !v.is_null()) {
            match value.as_f64() {
                Some(n) if n.is_finite() && n > 0.0 && n <= MAX_COST_USD => *slot = Some(n),
                _ => note_bad(notes, key, "must be above 0 and at most 100000"),
            }
        }
    }
    out
}

fn project_restrictions(
    map: &serde_json::Map<String, Value>,
    notes: &mut Vec<String>,
) -> ProjectRestrictions {
    let mut out = ProjectRestrictions {
        enabled_at: map.get("enabledAt").and_then(Value::as_i64),
        ..ProjectRestrictions::default()
    };
    match map.get("enabled") {
        None | Some(Value::Null) => {}
        Some(Value::Bool(on)) => out.enabled = Some(*on),
        Some(_) => {
            notes.push("ax.json: orchestration.enabled must be true or false; it is off".into());
            out.enabled = Some(false);
        }
    }
    if let Some(value) = map.get("maxConcurrency").filter(|v| !v.is_null()) {
        match value.as_u64().and_then(|n| u32::try_from(n).ok()) {
            Some(n) if (1..=MAX_CONCURRENCY).contains(&n) => out.max_concurrency = Some(n),
            // An unreadable restriction restricts most: one at a time.
            _ => {
                notes.push(format!(
                    "ax.json: orchestration.maxConcurrency must be 1 to {MAX_CONCURRENCY}; 1 is used"
                ));
                out.max_concurrency = Some(1);
            }
        }
    }
    out
}

/// On only when the machine config says `true` and the project does not say
/// `false`. A project cannot turn it on. Returns the notes for ignored values.
pub fn orchestration_enabled_from(
    global_json: Option<&str>,
    project_json: Option<&str>,
) -> (bool, Vec<String>) {
    let status = status_from(global_json, project_json);
    (status.enabled, status.notes)
}

/// Reads the machine config file and the project's `ax.json`. A file that is
/// missing or unreadable sets nothing.
pub fn orchestration_enabled(global_config: Option<&Path>, project_root: Option<&Path>) -> bool {
    ConfigFiles {
        machine: global_config.map(Path::to_path_buf),
        project_root: project_root.map(Path::to_path_buf),
    }
    .status()
    .enabled
}

/// A change between two observed states, for whatever hosts the module.
#[derive(Debug, Clone, PartialEq)]
pub enum Transition {
    /// Nothing that matters to a host changed.
    None,
    /// Off to on: a host may start (when `autoStart`, phase 03).
    Enabled,
    /// On to off: stop claiming and stop active runs ([`crate::runs::stop_for_disable`]).
    Disabled(String),
    /// Still on, other settings changed: a host applies them to new runs.
    Reconfigured,
}

/// What changed from `before` to `after`.
pub fn transition(before: &ModuleStatus, after: &ModuleStatus) -> Transition {
    match (before.enabled, after.enabled) {
        (false, true) => Transition::Enabled,
        (true, false) => Transition::Disabled(
            after
                .reason
                .clone()
                .unwrap_or_else(|| "agent orchestration was turned off".into()),
        ),
        (true, true) if before != after => Transition::Reconfigured,
        _ => Transition::None,
    }
}

/// The interface a host (a foreground scheduler today, the supervised service
/// of phase 03) uses: it calls [`ModuleWatch::observe`] once per tick and acts
/// on the transition it gets back.
pub struct ModuleWatch {
    source: Arc<dyn ModuleSource>,
    last: ModuleStatus,
}

impl ModuleWatch {
    pub fn new(source: Arc<dyn ModuleSource>) -> Self {
        let last = source.status();
        Self { source, last }
    }

    pub fn current(&self) -> &ModuleStatus {
        &self.last
    }

    /// Reads the state again and returns what changed since the last call.
    pub fn observe(&mut self) -> Transition {
        let next = self.source.status();
        let change = transition(&self.last, &next);
        self.last = next;
        change
    }
}

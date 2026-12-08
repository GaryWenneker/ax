//! Orchestration limits in the budget settings (SPEC-11 U3, Q11-2, Q11-5).
//!
//! A limit binds the runs of one scope over one calendar period in UTC:
//!
//! - scopes: `project`, `agent`, `schedule`, `workflow`, `vendor` (each of
//!   these four names its `target`) and `installation` (machine-wide);
//! - periods: `day`, `week` (ISO, from Monday) and `month` (calendar);
//! - amounts: `maxRuns`, `maxCostUsd` and `perRunDefaultUsd` (what a run
//!   reserves under the limit when its agent sets no `budget.maxCostUsd`).
//!
//! They are stored as `budget.orchestrationLimits`, a list: installation
//! limits in `~/.ax/config.json`, the others in the project's `ax.json`.
//! This module reads and writes the settings only. The ledger the limits
//! are checked against stays in the orchestrator's database, which nothing
//! here opens (SPEC master N1).

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The key under `budget` that holds the list.
pub const LIMITS_KEY: &str = "orchestrationLimits";

/// The machine config file's name, as errors and reports name it.
pub const MACHINE_FILE: &str = "config.json";
/// The project config file's name.
pub const PROJECT_FILE: &str = "ax.json";

const DAY_MS: i64 = 86_400_000;

/// What a limit binds. Ordered from the narrowest scope to the widest: the
/// narrowest limit that refuses a run is the one named.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LimitScope {
    Schedule,
    Workflow,
    Agent,
    Vendor,
    Project,
    Installation,
}

impl LimitScope {
    pub const ALL: [LimitScope; 6] = [
        LimitScope::Project,
        LimitScope::Agent,
        LimitScope::Schedule,
        LimitScope::Workflow,
        LimitScope::Vendor,
        LimitScope::Installation,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            LimitScope::Schedule => "schedule",
            LimitScope::Workflow => "workflow",
            LimitScope::Agent => "agent",
            LimitScope::Vendor => "vendor",
            LimitScope::Project => "project",
            LimitScope::Installation => "installation",
        }
    }

    pub fn parse(raw: &str) -> Option<LimitScope> {
        LimitScope::ALL
            .into_iter()
            .find(|scope| scope.as_str() == raw.trim().to_ascii_lowercase())
    }

    /// True when the scope names one agent, schedule, workflow or vendor.
    pub fn needs_target(self) -> bool {
        !matches!(self, LimitScope::Project | LimitScope::Installation)
    }

    /// The file the scope's limits are stored in.
    pub fn file(self) -> &'static str {
        match self {
            LimitScope::Installation => MACHINE_FILE,
            _ => PROJECT_FILE,
        }
    }
}

/// A calendar period in UTC. Ordered from the shortest to the longest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LimitPeriod {
    Day,
    Week,
    Month,
}

impl LimitPeriod {
    pub const ALL: [LimitPeriod; 3] = [LimitPeriod::Day, LimitPeriod::Week, LimitPeriod::Month];

    pub fn as_str(self) -> &'static str {
        match self {
            LimitPeriod::Day => "day",
            LimitPeriod::Week => "week",
            LimitPeriod::Month => "month",
        }
    }

    pub fn parse(raw: &str) -> Option<LimitPeriod> {
        LimitPeriod::ALL
            .into_iter()
            .find(|period| period.as_str() == raw.trim().to_ascii_lowercase())
    }

    /// `daily`, `weekly` or `monthly`.
    pub fn adjective(self) -> &'static str {
        match self {
            LimitPeriod::Day => "daily",
            LimitPeriod::Week => "weekly",
            LimitPeriod::Month => "monthly",
        }
    }

    /// The period that holds `now_ms`: its start (included) and end
    /// (excluded), in Unix milliseconds. Calendar boundaries in UTC: the day
    /// from midnight, the ISO week from Monday midnight, the month from the
    /// first at midnight.
    pub fn window(self, now_ms: i64) -> (i64, i64) {
        let day = now_ms.div_euclid(DAY_MS);
        match self {
            LimitPeriod::Day => (day * DAY_MS, (day + 1) * DAY_MS),
            LimitPeriod::Week => {
                // 1970-01-01 was a Thursday: Monday is 3 days before it.
                let since_monday = (day + 3).rem_euclid(7);
                let start = (day - since_monday) * DAY_MS;
                (start, start + 7 * DAY_MS)
            }
            LimitPeriod::Month => {
                use chrono::Datelike;
                let date = chrono::DateTime::from_timestamp_millis(now_ms)
                    .unwrap_or_default()
                    .date_naive();
                let first =
                    chrono::NaiveDate::from_ymd_opt(date.year(), date.month(), 1).unwrap_or(date);
                let next = if date.month() == 12 {
                    chrono::NaiveDate::from_ymd_opt(date.year() + 1, 1, 1)
                } else {
                    chrono::NaiveDate::from_ymd_opt(date.year(), date.month() + 1, 1)
                }
                .unwrap_or(first);
                let at = |d: chrono::NaiveDate| {
                    d.and_hms_opt(0, 0, 0)
                        .unwrap_or_default()
                        .and_utc()
                        .timestamp_millis()
                };
                (at(first), at(next))
            }
        }
    }
}

/// One limit as stored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OrchestrationLimit {
    pub scope: LimitScope,
    /// The agent, schedule, workflow or vendor id; none for project and
    /// installation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    pub period: LimitPeriod,
    /// Most runs started in the period.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_runs: Option<u64>,
    /// Most money in the period: reported cost, or the reservation of an
    /// attempt without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_cost_usd: Option<f64>,
    /// What a run reserves under this limit when its agent sets no
    /// `budget.maxCostUsd`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per_run_default_usd: Option<f64>,
}

impl OrchestrationLimit {
    /// `project`, `installation`, or the scope and its target: `agent reviewer`.
    pub fn name(&self) -> String {
        match &self.target {
            Some(target) if self.scope.needs_target() => {
                format!("{} {target}", self.scope.as_str())
            }
            _ => self.scope.as_str().to_string(),
        }
    }

    /// True when `other` has the same scope, target and period: the key a
    /// limit is saved and removed by.
    pub fn same_key(&self, other: &OrchestrationLimit) -> bool {
        self.scope == other.scope && self.target == other.target && self.period == other.period
    }

    /// Why the limit cannot be stored, if it cannot.
    pub fn validate(&self) -> Result<(), String> {
        let name = self.name();
        match (&self.target, self.scope.needs_target()) {
            (None, true) => {
                return Err(format!(
                    "a {} limit names its target (the {} id)",
                    self.scope.as_str(),
                    self.scope.as_str()
                ))
            }
            (Some(target), true) if target.trim().is_empty() || target.trim() != target => {
                return Err(format!(
                    "the target of a {} limit is an id without spaces around it",
                    self.scope.as_str()
                ))
            }
            (Some(_), false) => {
                return Err(format!("a {} limit has no target", self.scope.as_str()))
            }
            _ => {}
        }
        if self.max_runs.is_none()
            && self.max_cost_usd.is_none()
            && self.per_run_default_usd.is_none()
        {
            return Err(format!(
                "{name} ({}): set at least one of maxRuns, maxCostUsd and perRunDefaultUsd",
                self.period.as_str()
            ));
        }
        if self.max_runs == Some(0) {
            return Err(format!("{name}: maxRuns is above 0"));
        }
        for (key, value) in [
            ("maxCostUsd", self.max_cost_usd),
            ("perRunDefaultUsd", self.per_run_default_usd),
        ] {
            if value.is_some_and(|v| !(v.is_finite() && v > 0.0)) {
                return Err(format!("{name}: {key} is above 0"));
            }
        }
        Ok(())
    }
}

/// A file whose limits cannot be read: which file, the value as stored and
/// why. Limits that cannot be read fail closed: every run under them needs
/// approval (SPEC-11 U2).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitsError {
    /// `config.json` or `ax.json`.
    pub file: String,
    pub raw: String,
    pub error: String,
}

/// The limits of both files, and what in them cannot be read.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrchestrationLimits {
    /// Machine limits first, then the project's, each in stored order.
    pub limits: Vec<OrchestrationLimit>,
    pub errors: Vec<LimitsError>,
}

impl OrchestrationLimits {
    /// True when everything set can be read.
    pub fn readable(&self) -> bool {
        self.errors.is_empty()
    }
}

/// Reads the limits from the raw text of `~/.ax/config.json` and of the
/// project's `ax.json`. A file that is missing or empty sets none. A file
/// that is not JSON, a value that is not a list, an entry that cannot be
/// read or is not valid, an entry in the wrong file, and a scope, target and
/// period set twice are errors; the entries that can be read are kept.
pub fn parse_orchestration_limits(
    machine_json: Option<&str>,
    project_json: Option<&str>,
) -> OrchestrationLimits {
    let mut out = OrchestrationLimits::default();
    for (file, text) in [(MACHINE_FILE, machine_json), (PROJECT_FILE, project_json)] {
        if let Some(text) = text {
            read_file(file, text, &mut out);
        }
    }
    out
}

fn read_file(file: &str, text: &str, out: &mut OrchestrationLimits) {
    let root = match crate::budget::parse_config_json(text.as_bytes()) {
        Ok(root) => root,
        Err(error) => {
            out.errors.push(LimitsError {
                file: file.into(),
                raw: text.chars().take(200).collect(),
                error: format!("the file is not valid JSON ({error})"),
            });
            return;
        }
    };
    let Some(value) = root.get("budget").and_then(|b| b.get(LIMITS_KEY)) else {
        return;
    };
    if value.is_null() {
        return;
    }
    let raw = value.to_string();
    let fail = |out: &mut OrchestrationLimits, error: String| {
        out.errors.push(LimitsError {
            file: file.into(),
            raw: raw.clone(),
            error,
        });
    };
    let Some(entries) = value.as_array() else {
        fail(out, format!("budget.{LIMITS_KEY} is not a list"));
        return;
    };
    let mut problems = Vec::new();
    let mut seen: Vec<OrchestrationLimit> = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let at = format!("budget.{LIMITS_KEY}[{index}]");
        let limit = match serde_json::from_value::<OrchestrationLimit>(entry.clone()) {
            Ok(limit) => limit,
            Err(error) => {
                problems.push(format!("{at}: {error}"));
                continue;
            }
        };
        if let Err(error) = limit.validate() {
            problems.push(format!("{at}: {error}"));
            continue;
        }
        if limit.scope.file() != file {
            problems.push(format!(
                "{at}: {} limits are stored in {}, not {file}",
                limit.scope.as_str(),
                limit.scope.file()
            ));
            continue;
        }
        if seen.iter().any(|other| other.same_key(&limit)) {
            problems.push(format!(
                "{at}: {} ({}) is set twice",
                limit.name(),
                limit.period.as_str()
            ));
            continue;
        }
        seen.push(limit);
    }
    out.limits.extend(seen);
    if !problems.is_empty() {
        fail(out, problems.join("; "));
    }
}

/// Reads both files: `machine` is `~/.ax/config.json`, `project_root` the
/// folder that holds `ax.json`. A file that is missing sets nothing.
pub fn load_orchestration_limits(
    machine: Option<&Path>,
    project_root: Option<&Path>,
) -> OrchestrationLimits {
    let read =
        |path: Option<std::path::PathBuf>| path.and_then(|p| std::fs::read_to_string(p).ok());
    parse_orchestration_limits(
        read(machine.map(Path::to_path_buf)).as_deref(),
        read(project_root.map(|root| root.join(PROJECT_FILE))).as_deref(),
    )
}

/// The `budget.orchestrationLimits` list of `obj`, made a list when it is
/// missing or is not one.
fn limits_list(obj: &mut serde_json::Map<String, Value>) -> Result<&mut Vec<Value>, String> {
    let budget = obj
        .entry("budget")
        .or_insert_with(|| Value::Object(Default::default()))
        .as_object_mut()
        .ok_or_else(|| "budget is not an object".to_string())?;
    let list = budget
        .entry(LIMITS_KEY)
        .or_insert_with(|| Value::Array(Vec::new()));
    if !list.is_array() {
        *list = Value::Array(Vec::new());
    }
    Ok(list.as_array_mut().expect("a list"))
}

/// True when the stored `entry` has this scope, target and period.
fn entry_has_key(
    entry: &Value,
    scope: LimitScope,
    target: Option<&str>,
    period: LimitPeriod,
) -> bool {
    entry.get("scope").and_then(Value::as_str) == Some(scope.as_str())
        && entry.get("target").and_then(Value::as_str) == target
        && entry.get("period").and_then(Value::as_str) == Some(period.as_str())
}

/// Stores `limit` in `path` (the file of its scope), in place of a limit
/// with the same scope, target and period. Every other key stays. A limit
/// that is not valid, or that belongs in the other file, is refused and
/// nothing is written.
pub fn save_orchestration_limit(path: &Path, limit: &OrchestrationLimit) -> Result<(), String> {
    limit.validate()?;
    let file = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if file != limit.scope.file() {
        return Err(format!(
            "{} limits are stored in {}, not {file}",
            limit.scope.as_str(),
            limit.scope.file()
        ));
    }
    let stored = serde_json::to_value(limit).map_err(|e| e.to_string())?;
    crate::budget::edit_json_file(path, |obj| {
        let list = limits_list(obj)?;
        let target = limit.target.as_deref();
        match list
            .iter()
            .position(|entry| entry_has_key(entry, limit.scope, target, limit.period))
        {
            Some(at) => list[at] = stored,
            None => list.push(stored),
        }
        Ok(())
    })
}

/// Removes the limit with this scope, target and period from `path`. True
/// when one was there.
pub fn remove_orchestration_limit(
    path: &Path,
    scope: LimitScope,
    target: Option<&str>,
    period: LimitPeriod,
) -> Result<bool, String> {
    let mut removed = false;
    if !path.exists() {
        return Ok(false);
    }
    crate::budget::edit_json_file(path, |obj| {
        let list = limits_list(obj)?;
        let before = list.len();
        list.retain(|entry| !entry_has_key(entry, scope, target, period));
        removed = list.len() != before;
        Ok(())
    })?;
    Ok(removed)
}

/// Removes from `path` every limit of `scope` (every limit with `None`) and
/// every entry that cannot be read as a limit, so stored values that fail
/// closed can always be cleared (SPEC-11 U2). A value that is not a list is
/// removed as a whole. Returns how many entries went.
pub fn clear_orchestration_limits(path: &Path, scope: Option<LimitScope>) -> Result<usize, String> {
    let mut removed = 0;
    if !path.exists() {
        return Ok(0);
    }
    crate::budget::edit_json_file(path, |obj| {
        let Some(budget) = obj.get_mut("budget").and_then(Value::as_object_mut) else {
            return Ok(());
        };
        let Some(value) = budget.get_mut(LIMITS_KEY) else {
            return Ok(());
        };
        let Some(list) = value.as_array_mut() else {
            budget.remove(LIMITS_KEY);
            removed = 1;
            return Ok(());
        };
        let before = list.len();
        list.retain(
            |entry| match serde_json::from_value::<OrchestrationLimit>(entry.clone()) {
                Ok(limit) if limit.validate().is_ok() => {
                    scope.is_some_and(|scope| limit.scope != scope)
                }
                _ => false,
            },
        );
        removed = before - list.len();
        Ok(())
    })?;
    Ok(removed)
}

/// Moves the machine's `orchestration.monthlyLimitUsd` of before 11-B into
/// an installation limit per calendar month (Q11-5), in one write of
/// `path`: the limit is added unless an installation month limit is set
/// already, and the old key is removed. Returns the old value when it was
/// moved; `None` when there was nothing to move. Running it again changes
/// nothing.
pub fn migrate_machine_monthly_limit(path: &Path) -> Result<Option<f64>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let mut moved = None;
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let root = crate::budget::parse_config_json(&bytes)
        .map_err(|e| format!("{} is not valid JSON ({e})", path.display()))?;
    let old = root
        .get("orchestration")
        .and_then(|o| o.get("monthlyLimitUsd"))
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite() && *v > 0.0);
    if old.is_none() {
        return Ok(None);
    }
    crate::budget::edit_json_file(path, |obj| {
        let Some(limit) = obj
            .get("orchestration")
            .and_then(|o| o.get("monthlyLimitUsd"))
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite() && *v > 0.0)
        else {
            return Ok(());
        };
        let list = limits_list(obj)?;
        if !list
            .iter()
            .any(|entry| entry_has_key(entry, LimitScope::Installation, None, LimitPeriod::Month))
        {
            list.push(
                serde_json::to_value(OrchestrationLimit {
                    scope: LimitScope::Installation,
                    target: None,
                    period: LimitPeriod::Month,
                    max_runs: None,
                    max_cost_usd: Some(limit),
                    per_run_default_usd: None,
                })
                .map_err(|e| e.to_string())?,
            );
        }
        if let Some(orchestration) = obj.get_mut("orchestration").and_then(Value::as_object_mut) {
            orchestration.remove("monthlyLimitUsd");
        }
        moved = Some(limit);
        Ok(())
    })?;
    Ok(moved)
}

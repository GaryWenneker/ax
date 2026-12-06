//! The `"offline"` section of `ax.json` (SPEC.md section 7).
//!
//! Precedence: the project file (`ax.json`, or `.ax.json` when only that one
//! exists) over the user file (`~/.ax/config.json`) over the defaults, with
//! two security exceptions. `enabled: false` in either file wins, and the
//! size limits (`max_event_size_bytes`, `max_storage_mb`) take the smaller
//! value, so a project cannot loosen what the user restricted. Out-of-range
//! values are clamped and reported; unknown keys are reported, never fatal.
//!
//! The same files carry a `"transports"` object (spec
//! AX-SPEC-INTELLIGENCE-001 P04.B, plan decision 1), read by
//! [`load_transports`]. Its rules differ: there the machine file decides and
//! the project file may only restrict (see [`load_transports_from`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::limits::Limits;
use crate::transport::{Permissions, Transport};

/// Effective offline settings for one project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OfflineConfig {
    /// Offline persistence and import. False also stops every trigger.
    pub enabled: bool,
    /// Automatic imports (startup, preflight, reconnect, periodic). Manual
    /// `ax offline sync` works either way.
    pub auto_sync: bool,
    pub sync_on_startup: bool,
    pub sync_on_preflight: bool,
    pub sync_on_reconnect: bool,
    /// Seconds between periodic imports while the MCP server runs; 0 = off.
    pub sync_interval_seconds: u64,
    /// Time a preflight may spend importing.
    pub preflight_budget_ms: u64,
    /// Events a preflight imports at most.
    pub preflight_max_events: usize,
    pub max_batch_size: usize,
    pub max_event_size_bytes: u64,
    pub max_storage_mb: u64,
    /// Keep imported events in `synced/` until `retention_days`; false prunes
    /// them (only acknowledged ones) right after an explicit or periodic sync.
    pub archive_synced_events: bool,
    pub retention_days: u64,
    pub export_context_snapshots: bool,
    /// Only `defer` exists: conflicts wait for a person.
    pub conflict_policy: String,
    pub claim_timeout_seconds: u64,
    pub malformed_grace_seconds: u64,
}

impl Default for OfflineConfig {
    fn default() -> Self {
        let limits = Limits::default();
        Self {
            enabled: true,
            auto_sync: true,
            sync_on_startup: true,
            sync_on_preflight: true,
            sync_on_reconnect: true,
            sync_interval_seconds: 30,
            preflight_budget_ms: 50,
            preflight_max_events: 25,
            max_batch_size: limits.max_batch_size,
            max_event_size_bytes: limits.max_event_size_bytes,
            max_storage_mb: limits.max_storage_bytes / (1024 * 1024),
            archive_synced_events: true,
            retention_days: limits.retention.as_secs() / 86_400,
            export_context_snapshots: true,
            conflict_policy: "defer".into(),
            claim_timeout_seconds: limits.claim_timeout.as_secs(),
            malformed_grace_seconds: limits.malformed_grace.as_secs(),
        }
    }
}

impl OfflineConfig {
    /// The spool limits these settings describe.
    pub fn limits(&self) -> Limits {
        Limits {
            max_event_size_bytes: self.max_event_size_bytes,
            max_storage_bytes: self.max_storage_mb.saturating_mul(1024 * 1024),
            max_batch_size: self.max_batch_size,
            claim_timeout: Duration::from_secs(self.claim_timeout_seconds),
            malformed_grace: Duration::from_secs(self.malformed_grace_seconds),
            retention: Duration::from_secs(self.retention_days.saturating_mul(86_400)),
            ..Limits::default()
        }
    }

    /// Whether a trigger may import now.
    pub fn trigger_allowed(&self, trigger: Trigger) -> bool {
        if !self.enabled {
            return false;
        }
        match trigger {
            Trigger::Manual => true,
            Trigger::Startup => self.auto_sync && self.sync_on_startup,
            Trigger::Preflight => self.auto_sync && self.sync_on_preflight,
            Trigger::Reconnect => self.auto_sync && self.sync_on_reconnect,
            Trigger::Periodic => self.auto_sync && self.sync_interval_seconds > 0,
        }
    }
}

/// What started an import.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    Manual,
    Startup,
    Preflight,
    Reconnect,
    Periodic,
}

impl Trigger {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Startup => "startup",
            Self::Preflight => "preflight",
            Self::Reconnect => "reconnect",
            Self::Periodic => "periodic",
        }
    }
}

#[derive(Debug, Default, Deserialize)]
struct Section {
    enabled: Option<bool>,
    auto_sync: Option<bool>,
    sync_on_startup: Option<bool>,
    sync_on_preflight: Option<bool>,
    sync_on_reconnect: Option<bool>,
    sync_interval_seconds: Option<u64>,
    preflight_budget_ms: Option<u64>,
    preflight_max_events: Option<u64>,
    max_batch_size: Option<u64>,
    max_event_size_bytes: Option<u64>,
    max_storage_mb: Option<u64>,
    archive_synced_events: Option<bool>,
    retention_days: Option<u64>,
    export_context_snapshots: Option<bool>,
    conflict_policy: Option<String>,
    claim_timeout_seconds: Option<u64>,
    malformed_grace_seconds: Option<u64>,
    #[serde(flatten)]
    unknown: BTreeMap<String, Value>,
}

/// The settings plus what was noticed while reading them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LoadedConfig {
    pub config: OfflineConfig,
    /// Clamped values, unknown keys, unreadable files. Never values of keys.
    pub warnings: Vec<String>,
    /// Files that had an `"offline"` section.
    pub sources: Vec<PathBuf>,
}

/// `ax.json` of `dir`, or `.ax.json` when only that one exists.
pub fn project_config_path(dir: &Path) -> PathBuf {
    let primary = dir.join("ax.json");
    if !primary.exists() {
        let alias = dir.join(".ax.json");
        if alias.exists() {
            return alias;
        }
    }
    primary
}

/// `~/.ax/config.json`.
pub fn user_config_path() -> Option<PathBuf> {
    ax_utils::paths::home_dir().map(|h| h.join(".ax").join("config.json"))
}

/// Settings for the project at `project_root`.
pub fn load(project_root: &Path) -> LoadedConfig {
    let user = user_config_path();
    load_from(Some(&project_config_path(project_root)), user.as_deref())
}

/// Which configuration file a setting comes from (ADR-007: the machine
/// decides, the project restricts).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layer {
    /// `~/.ax/config.json`.
    Machine,
    /// The project's `ax.json` (or `.ax.json`).
    Project,
}

/// How a warning names a configuration file of `layer`: the machine file by
/// its path, a project file by its file name only (`ax.json`), so no
/// project path reaches MCP output (OD-18).
fn shown_name(path: &Path, layer: Layer) -> String {
    match layer {
        Layer::Machine => path.display().to_string(),
        Layer::Project => path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "ax.json".to_string()),
    }
}

/// What a broken file's offline settings amount to: offline forbidden.
fn offline_forbidden_section() -> Section {
    Section {
        enabled: Some(false),
        ..Section::default()
    }
}

fn read_section(
    path: &Path,
    layer: Layer,
    warnings: &mut Vec<String>,
    sources: &mut Vec<PathBuf>,
) -> Section {
    let shown = shown_name(path, layer);
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Section::default(),
        Err(e) => {
            // Read as `load_transports` reads it (OD-18): the file may hold
            // a prohibition, so offline is forbidden until it can be read.
            warnings.push(format!(
                "{shown}: cannot be read ({}); its offline settings are ignored and offline is forbidden until it is fixed",
                e.kind()
            ));
            return offline_forbidden_section();
        }
    };
    let root: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(_) => {
            // The same file as `load_transports` reads it (OD-18): a broken
            // machine file forbids every transport, a broken project file
            // every transport except the CLI. Offline is forbidden either way.
            warnings.push(match layer {
                Layer::Machine => format!(
                    "{shown}: not valid JSON; its offline settings are ignored, and every transport is forbidden until it is fixed"
                ),
                Layer::Project => format!(
                    "{shown}: not valid JSON; its offline settings are ignored, and every transport except the CLI is forbidden until it is fixed"
                ),
            });
            return offline_forbidden_section();
        }
    };
    let Some(section) = root.get("offline") else {
        return Section::default();
    };
    sources.push(path.to_path_buf());
    match serde_json::from_value::<Section>(section.clone()) {
        Ok(s) => {
            for key in s.unknown.keys() {
                warnings.push(format!("{}: unknown offline key `{key}`", path.display()));
            }
            s
        }
        Err(e) => {
            warnings.push(format!("{}: offline section ignored ({e})", path.display()));
            Section::default()
        }
    }
}

fn clamp(name: &str, value: u64, min: u64, max: u64, warnings: &mut Vec<String>) -> u64 {
    if value < min || value > max {
        let clamped = value.clamp(min, max);
        warnings.push(format!(
            "offline.{name} {value} is outside {min}..={max}; {clamped} used"
        ));
        clamped
    } else {
        value
    }
}

fn smaller(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// Settings from explicit files (tests, tools). Missing files are defaults.
pub fn load_from(project_file: Option<&Path>, user_file: Option<&Path>) -> LoadedConfig {
    let mut warnings = Vec::new();
    let mut sources = Vec::new();
    let user = user_file
        .map(|p| read_section(p, Layer::Machine, &mut warnings, &mut sources))
        .unwrap_or_default();
    let local = project_file
        .map(|p| read_section(p, Layer::Project, &mut warnings, &mut sources))
        .unwrap_or_default();
    let d = OfflineConfig::default();
    let w = &mut warnings;
    let pick_bool = |l: Option<bool>, u: Option<bool>, d: bool| l.or(u).unwrap_or(d);
    let pick = |l: Option<u64>, u: Option<u64>, d: u64| l.or(u).unwrap_or(d);
    let conflict_policy = match local.conflict_policy.or(user.conflict_policy) {
        None => d.conflict_policy.clone(),
        Some(p) if p == "defer" => p,
        Some(_) => {
            w.push("offline.conflict_policy: only \"defer\" is supported; defer used".into());
            d.conflict_policy.clone()
        }
    };
    let config = OfflineConfig {
        // Security: a `false` anywhere wins.
        enabled: local.enabled != Some(false) && user.enabled != Some(false),
        auto_sync: pick_bool(local.auto_sync, user.auto_sync, d.auto_sync),
        sync_on_startup: pick_bool(
            local.sync_on_startup,
            user.sync_on_startup,
            d.sync_on_startup,
        ),
        sync_on_preflight: pick_bool(
            local.sync_on_preflight,
            user.sync_on_preflight,
            d.sync_on_preflight,
        ),
        sync_on_reconnect: pick_bool(
            local.sync_on_reconnect,
            user.sync_on_reconnect,
            d.sync_on_reconnect,
        ),
        sync_interval_seconds: {
            let v = pick(
                local.sync_interval_seconds,
                user.sync_interval_seconds,
                d.sync_interval_seconds,
            );
            if v == 0 {
                0
            } else {
                clamp("sync_interval_seconds", v, 5, 86_400, w)
            }
        },
        preflight_budget_ms: clamp(
            "preflight_budget_ms",
            pick(
                local.preflight_budget_ms,
                user.preflight_budget_ms,
                d.preflight_budget_ms,
            ),
            1,
            5_000,
            w,
        ),
        preflight_max_events: clamp(
            "preflight_max_events",
            pick(
                local.preflight_max_events,
                user.preflight_max_events,
                d.preflight_max_events as u64,
            ),
            1,
            1_000,
            w,
        ) as usize,
        max_batch_size: clamp(
            "max_batch_size",
            pick(
                local.max_batch_size,
                user.max_batch_size,
                d.max_batch_size as u64,
            ),
            1,
            10_000,
            w,
        ) as usize,
        // Security: the smaller limit wins.
        max_event_size_bytes: clamp(
            "max_event_size_bytes",
            smaller(local.max_event_size_bytes, user.max_event_size_bytes)
                .unwrap_or(d.max_event_size_bytes),
            1024,
            16 * 1024 * 1024,
            w,
        ),
        max_storage_mb: clamp(
            "max_storage_mb",
            smaller(local.max_storage_mb, user.max_storage_mb).unwrap_or(d.max_storage_mb),
            1,
            10_240,
            w,
        ),
        archive_synced_events: pick_bool(
            local.archive_synced_events,
            user.archive_synced_events,
            d.archive_synced_events,
        ),
        retention_days: clamp(
            "retention_days",
            pick(local.retention_days, user.retention_days, d.retention_days),
            0,
            3_650,
            w,
        ),
        export_context_snapshots: pick_bool(
            local.export_context_snapshots,
            user.export_context_snapshots,
            d.export_context_snapshots,
        ),
        conflict_policy,
        claim_timeout_seconds: clamp(
            "claim_timeout_seconds",
            pick(
                local.claim_timeout_seconds,
                user.claim_timeout_seconds,
                d.claim_timeout_seconds,
            ),
            10,
            86_400,
            w,
        ),
        malformed_grace_seconds: clamp(
            "malformed_grace_seconds",
            pick(
                local.malformed_grace_seconds,
                user.malformed_grace_seconds,
                d.malformed_grace_seconds,
            ),
            1,
            86_400,
            w,
        ),
    };
    LoadedConfig {
        config,
        warnings,
        sources,
    }
}

/// How a key of the `"offline"` section is checked when it is saved.
#[derive(Debug, Clone, Copy)]
enum Kind {
    Bool,
    /// Inclusive range; `zero_off` also allows 0 (switched off).
    Num {
        min: u64,
        max: u64,
        zero_off: bool,
    },
    Policy,
}

/// Every key, with the range `load_from` clamps to.
const KEYS: &[(&str, Kind)] = &[
    ("enabled", Kind::Bool),
    ("auto_sync", Kind::Bool),
    ("sync_on_startup", Kind::Bool),
    ("sync_on_preflight", Kind::Bool),
    ("sync_on_reconnect", Kind::Bool),
    (
        "sync_interval_seconds",
        Kind::Num {
            min: 5,
            max: 86_400,
            zero_off: true,
        },
    ),
    (
        "preflight_budget_ms",
        Kind::Num {
            min: 1,
            max: 5_000,
            zero_off: false,
        },
    ),
    (
        "preflight_max_events",
        Kind::Num {
            min: 1,
            max: 1_000,
            zero_off: false,
        },
    ),
    (
        "max_batch_size",
        Kind::Num {
            min: 1,
            max: 10_000,
            zero_off: false,
        },
    ),
    (
        "max_event_size_bytes",
        Kind::Num {
            min: 1024,
            max: 16 * 1024 * 1024,
            zero_off: false,
        },
    ),
    (
        "max_storage_mb",
        Kind::Num {
            min: 1,
            max: 10_240,
            zero_off: false,
        },
    ),
    ("archive_synced_events", Kind::Bool),
    (
        "retention_days",
        Kind::Num {
            min: 0,
            max: 3_650,
            zero_off: false,
        },
    ),
    ("export_context_snapshots", Kind::Bool),
    ("conflict_policy", Kind::Policy),
    (
        "claim_timeout_seconds",
        Kind::Num {
            min: 10,
            max: 86_400,
            zero_off: false,
        },
    ),
    (
        "malformed_grace_seconds",
        Kind::Num {
            min: 1,
            max: 86_400,
            zero_off: false,
        },
    ),
];

fn check(key: &str, value: &Value) -> Result<(), String> {
    let kind = KEYS
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, kind)| *kind)
        .ok_or_else(|| format!("unknown offline key `{key}`"))?;
    match kind {
        Kind::Bool if value.is_boolean() => Ok(()),
        Kind::Bool => Err(format!("offline.{key} is true or false")),
        Kind::Num { min, max, zero_off } => match value.as_u64() {
            Some(0) if zero_off => Ok(()),
            Some(n) if (min..=max).contains(&n) => Ok(()),
            _ if zero_off => Err(format!("offline.{key} is 0 (off) or {min} to {max}")),
            _ => Err(format!(
                "offline.{key} is a whole number from {min} to {max}"
            )),
        },
        Kind::Policy if value.as_str() == Some("defer") => Ok(()),
        Kind::Policy => Err("offline.conflict_policy: only \"defer\" is supported".into()),
    }
}

/// The `"offline"` section of the project file as written (no defaults).
pub fn project_section(project_root: &Path) -> Value {
    std::fs::read_to_string(project_config_path(project_root))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.get("offline").cloned())
        .unwrap_or(Value::Null)
}

/// Keys the user file `~/.ax/config.json` sets (names only, no values).
pub fn user_keys() -> Vec<String> {
    user_config_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| {
            v.get("offline")
                .and_then(Value::as_object)
                .map(|o| o.keys().cloned().collect())
        })
        .unwrap_or_default()
}

/// Change keys of the project's `"offline"` section (the admin page, the
/// `ax_offline configure` action). `null` removes a key, so the user file or
/// the default applies again. Every value is checked first: nothing is
/// written when one is wrong, and other keys of the file are kept.
pub fn save_project(
    project_root: &Path,
    changes: &serde_json::Map<String, Value>,
) -> Result<PathBuf, String> {
    if changes.is_empty() {
        return Err("no offline settings to change".into());
    }
    for (key, value) in changes {
        if !value.is_null() {
            check(key, value)?;
        } else if !KEYS.iter().any(|(k, _)| k == key) {
            return Err(format!("unknown offline key `{key}`"));
        }
    }
    let path = project_config_path(project_root);
    let shown = path.display().to_string();
    let mut failure = None;
    let result = ax_utils::update_locked(&path, |current| {
        let mut root = match current {
            None => Value::Object(Default::default()),
            Some(bytes) if bytes.iter().all(u8::is_ascii_whitespace) => {
                Value::Object(Default::default())
            }
            Some(bytes) => match serde_json::from_slice::<Value>(&bytes) {
                Ok(v) if v.is_object() => v,
                _ => {
                    failure = Some(format!(
                        "{shown} is not a JSON object; it was left unchanged"
                    ));
                    return Ok(None);
                }
            },
        };
        let obj = root.as_object_mut().expect("checked above");
        let section = obj
            .entry("offline")
            .or_insert_with(|| Value::Object(Default::default()));
        let Some(section) = section.as_object_mut() else {
            failure = Some(format!(
                "{shown}: \"offline\" is not an object; it was left unchanged"
            ));
            return Ok(None);
        };
        for (key, value) in changes {
            if value.is_null() {
                section.remove(key);
            } else {
                section.insert(key.clone(), value.clone());
            }
        }
        if section.is_empty() {
            obj.remove("offline");
        }
        let text = serde_json::to_string_pretty(&root)
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        Ok(Some((text + "\n").into_bytes()))
    });
    if let Some(msg) = failure {
        return Err(msg);
    }
    result.map(|_| path).map_err(|e| format!("{shown}: {e}"))
}

/// Which transports may carry ax operations, and in what order: the
/// `"transports"` object of `~/.ax/config.json` and the project's `ax.json`
/// (P04 plan decision 1, ADR-007).
///
/// ```json
/// {"transports": {"order": ["mcp", "cli", "rest", "offline"],
///                 "mcp": true, "cli": true, "rest": true, "offline": true}}
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportConfig {
    /// The permitted transports, most preferred first. A transport that is
    /// not permitted is not in this list.
    pub order: Vec<Transport>,
    pub permissions: Permissions,
}

impl Default for TransportConfig {
    /// The spec order (MCP, CLI, REST, offline), every transport permitted.
    fn default() -> Self {
        Self {
            order: Transport::PRIORITY.to_vec(),
            permissions: Permissions::default(),
        }
    }
}

impl TransportConfig {
    /// Permitted and in the order.
    pub fn allows(&self, t: Transport) -> bool {
        self.permissions.allows(t) && self.order.contains(&t)
    }

    /// The transports this configuration forbids, in the default order.
    pub fn forbidden(&self) -> Vec<Transport> {
        Transport::PRIORITY
            .into_iter()
            .filter(|t| !self.allows(*t))
            .collect()
    }
}

/// The transport settings plus what was noticed while reading them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedTransports {
    pub config: TransportConfig,
    /// Unknown keys, wrong types, adjusted orders, unreadable files. Never
    /// values of keys.
    pub warnings: Vec<String>,
    /// Files that had a `"transports"` object.
    pub sources: Vec<PathBuf>,
}

/// One file's `"transports"` object as written.
#[derive(Debug, Default)]
struct TransportsSection {
    /// Known transport names in their first place; `None` when not set.
    order: Option<Vec<Transport>>,
    flags: BTreeMap<Transport, bool>,
}

impl TransportsSection {
    fn flag(&self, t: Transport) -> Option<bool> {
        self.flags.get(&t).copied()
    }

    /// Every transport forbidden: what a file whose object cannot be read
    /// as one restricts to.
    fn deny_all() -> Self {
        Self {
            order: None,
            flags: Transport::PRIORITY
                .into_iter()
                .map(|t| (t, false))
                .collect(),
        }
    }

    /// Every transport but the CLI forbidden: what a project file that
    /// cannot be read or parsed restricts to (OD-18). The CLI stays, so the
    /// file can be repaired and ax can still report.
    fn cli_only() -> Self {
        Self {
            order: None,
            flags: Transport::PRIORITY
                .into_iter()
                .filter(|t| *t != Transport::Cli)
                .map(|t| (t, false))
                .collect(),
        }
    }
}

fn parse_order(list: &[Value], shown: &str, warnings: &mut Vec<String>) -> Vec<Transport> {
    let mut out = Vec::new();
    for item in list {
        match item.as_str().and_then(Transport::parse) {
            Some(t) if out.contains(&t) => warnings.push(format!(
                "{shown}: transports.order names `{}` twice; the first place counts",
                t.as_str()
            )),
            Some(t) => out.push(t),
            None => warnings.push(format!(
                "{shown}: transports.order has an entry that is not mcp, cli, rest or offline; it is ignored"
            )),
        }
    }
    out
}

/// Read one file's `"transports"` object. A wrong type fails closed: a flag
/// that is not true or false forbids that transport, and an object that is
/// not an object forbids every transport for this file. An `order` that is
/// not a list is ignored (the file sets no order).
///
/// A file that does not exist sets nothing (the defaults). A file that
/// exists but cannot be read (permissions, not a file), or is not valid
/// JSON, fails closed, with a warning, so a prohibition it may hold is
/// never lost (OD-18, replacing the P04-C01-F03 fallback):
/// - the machine file forbids every transport;
/// - a project file forbids every transport except the CLI, until it is
///   fixed. The warning names the project file by its file name only
///   (`ax status`, `ax_status`, `ax_offline status`, preflight).
fn read_transports(
    path: &Path,
    layer: Layer,
    warnings: &mut Vec<String>,
    sources: &mut Vec<PathBuf>,
) -> TransportsSection {
    let shown = shown_name(path, layer);
    let failed_closed = |warnings: &mut Vec<String>, why: String| {
        warnings.push(match layer {
            Layer::Machine => format!("{shown}: {why}; this file forbids every transport"),
            Layer::Project => format!(
                "{shown}: {why}; every transport except the CLI is forbidden until it is fixed"
            ),
        });
        match layer {
            Layer::Machine => TransportsSection::deny_all(),
            Layer::Project => TransportsSection::cli_only(),
        }
    };
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return TransportsSection::default();
        }
        Err(e) => {
            sources.push(path.to_path_buf());
            return failed_closed(warnings, format!("cannot be read ({})", e.kind()));
        }
    };
    let root: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(_) => {
            sources.push(path.to_path_buf());
            return failed_closed(warnings, "not valid JSON".to_string());
        }
    };
    let section = match root.get("transports") {
        None | Some(Value::Null) => return TransportsSection::default(),
        Some(section) => section,
    };
    sources.push(path.to_path_buf());
    let Some(obj) = section.as_object() else {
        warnings.push(format!(
            "{shown}: \"transports\" is not an object; this file forbids every transport"
        ));
        return TransportsSection::deny_all();
    };
    let mut s = TransportsSection::default();
    for (key, value) in obj {
        if key == "order" {
            match value.as_array() {
                Some(list) => s.order = Some(parse_order(list, &shown, warnings)),
                None => warnings.push(format!(
                    "{shown}: transports.order is not a list; it is ignored"
                )),
            }
        } else if let Some(t) = Transport::parse(key) {
            match value.as_bool() {
                Some(b) => {
                    s.flags.insert(t, b);
                }
                None => {
                    warnings.push(format!(
                        "{shown}: transports.{key} is not true or false; `{key}` is forbidden"
                    ));
                    s.flags.insert(t, false);
                }
            }
        } else {
            warnings.push(format!("{shown}: unknown transports key `{key}`"));
        }
    }
    s
}

/// Transport settings for the project at `project_root`: the machine file
/// `~/.ax/config.json` and the project's `ax.json` (or `.ax.json`).
///
/// Cached per pair of files: a call that finds both files unchanged (same
/// modification time and size, or still absent) costs two `stat` calls and
/// returns the settings read before. `Spool::publish` and every import ask
/// for them, so preflight must not parse JSON each time. A file whose
/// metadata cannot be read is never cached; it is read again (and fails
/// closed). A file modified less than `CACHE_SETTLE` (3 seconds) ago is
/// read again on every call: on a filesystem with coarse modification
/// times, a same-size edit within that window would otherwise keep the old
/// settings (P04-C01-F04).
pub fn load_transports(project_root: &Path) -> LoadedTransports {
    let machine = user_config_path();
    cached_transports(&project_config_path(project_root), machine.as_deref())
}

/// Why offline publication and import refuse when the transports
/// configuration forbids the offline transport.
pub const OFFLINE_FORBIDDEN: &str =
    "offline transport forbidden by the transports configuration (ax.json or ~/.ax/config.json)";

/// The reason the transports configuration of the project at
/// `project_root` forbids the offline transport, or `None` when it is
/// permitted. Offline publication and import refuse with this reason
/// (OD-15).
pub fn offline_refusal(project_root: &Path) -> Option<String> {
    if load_transports(project_root)
        .config
        .allows(Transport::Spool)
    {
        None
    } else {
        Some(OFFLINE_FORBIDDEN.to_string())
    }
}

/// One version of a configuration file: `None` when it does not exist,
/// otherwise its modification time and size.
type FileStamp = Option<(std::time::SystemTime, u64)>;

/// `Err` when the metadata cannot be read for another reason than absence.
fn file_stamp(path: &Path) -> Result<FileStamp, ()> {
    match std::fs::metadata(path) {
        Ok(meta) => Ok(Some((
            meta.modified().unwrap_or(std::time::UNIX_EPOCH),
            meta.len(),
        ))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(()),
    }
}

/// How long after its last modification a configuration file is read again
/// on every call instead of coming from the cache. Covers the coarsest
/// common modification-time granularity (2 seconds on FAT).
const CACHE_SETTLE: std::time::Duration = std::time::Duration::from_secs(3);

/// Whether a file stamp tells versions apart: the file is absent, or was
/// last modified at least [`CACHE_SETTLE`] ago (a time in the future is
/// not settled either).
fn settled(stamp: &FileStamp, now: std::time::SystemTime) -> bool {
    match stamp {
        None => true,
        Some((modified, _)) => now
            .duration_since(*modified)
            .is_ok_and(|age| age >= CACHE_SETTLE),
    }
}

type TransportsKey = (PathBuf, Option<PathBuf>);
type TransportsEntry = (FileStamp, Option<FileStamp>, LoadedTransports);
type TransportsCache = std::sync::Mutex<std::collections::HashMap<TransportsKey, TransportsEntry>>;

/// Entries kept at most; the cache is emptied when it would grow past this.
const TRANSPORTS_CACHE_MAX: usize = 64;

fn transports_cache() -> &'static TransportsCache {
    static CACHE: std::sync::OnceLock<TransportsCache> = std::sync::OnceLock::new();
    CACHE.get_or_init(Default::default)
}

fn cached_transports(project_file: &Path, machine_file: Option<&Path>) -> LoadedTransports {
    let (Ok(project_stamp), Ok(machine_stamp)) = (
        file_stamp(project_file),
        machine_file.map(file_stamp).transpose(),
    ) else {
        return load_transports_from(Some(project_file), machine_file);
    };
    let key: TransportsKey = (
        project_file.to_path_buf(),
        machine_file.map(Path::to_path_buf),
    );
    let now = std::time::SystemTime::now();
    let unchanged_long_enough = settled(&project_stamp, now)
        && machine_stamp
            .as_ref()
            .is_none_or(|stamp| settled(stamp, now));
    if unchanged_long_enough {
        if let Some((p, m, loaded)) = transports_cache()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&key)
        {
            if *p == project_stamp && *m == machine_stamp {
                return loaded.clone();
            }
        }
    }
    let loaded = load_transports_from(Some(project_file), machine_file);
    let mut cache = transports_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if cache.len() >= TRANSPORTS_CACHE_MAX {
        cache.clear();
    }
    cache.insert(key, (project_stamp, machine_stamp, loaded.clone()));
    loaded
}

/// Transport settings from explicit files (tests, tools). Missing files are
/// defaults: the spec order, every transport permitted.
///
/// The machine file decides; the project file may only restrict (ADR-007):
/// - A transport is permitted only when neither file sets it to `false` and
///   every `order` that is set lists it. Leaving a transport out of `order`
///   forbids it. A project `true` never permits what the machine forbids.
/// - The machine order is the preference. A project `order` is read as
///   demotions: each transport's slot is the later of its machine slot and
///   its project slot, and ties follow the project order. So the result
///   only departs from the machine order where the project asked for it,
///   and the project can push a transport down but never pull one up past a
///   transport the machine prefers and the project does not demote. When
///   the project order cannot be followed exactly, a warning says so.
pub fn load_transports_from(
    project_file: Option<&Path>,
    machine_file: Option<&Path>,
) -> LoadedTransports {
    let mut warnings = Vec::new();
    let mut sources = Vec::new();
    let machine = machine_file
        .map(|p| read_transports(p, Layer::Machine, &mut warnings, &mut sources))
        .unwrap_or_default();
    let project = project_file
        .map(|p| read_transports(p, Layer::Project, &mut warnings, &mut sources))
        .unwrap_or_default();
    let machine_order = machine
        .order
        .clone()
        .unwrap_or_else(|| Transport::PRIORITY.to_vec());
    let mut permissions = Permissions::NONE;
    for t in Transport::PRIORITY {
        let machine_permits = machine.flag(t) != Some(false) && machine_order.contains(&t);
        let project_lists = match &project.order {
            None => true,
            Some(o) => o.contains(&t),
        };
        let project_permits = project.flag(t) != Some(false) && project_lists;
        if !machine_permits && project.flag(t) == Some(true) {
            warnings.push(format!(
                "transports.{}: the machine configuration forbids it; a project cannot permit it",
                t.as_str()
            ));
        }
        permissions.set(t, machine_permits && project_permits);
    }
    let permitted = |list: &[Transport]| -> Vec<Transport> {
        list.iter()
            .copied()
            .filter(|t| permissions.allows(*t))
            .collect()
    };
    let machine_ranked = permitted(machine_order.as_slice());
    let order = match &project.order {
        None => machine_ranked,
        Some(project_order) => {
            // Every permitted transport is in both lists: a project order
            // that leaves one out forbids it.
            let project_ranked = permitted(project_order.as_slice());
            let rank = |list: &[Transport], t: Transport| {
                list.iter().position(|x| *x == t).unwrap_or(list.len())
            };
            let mut merged = machine_ranked.clone();
            merged.sort_by_key(|t| {
                let m = rank(machine_ranked.as_slice(), *t);
                let p = rank(project_ranked.as_slice(), *t);
                (m.max(p), p)
            });
            if merged != project_ranked {
                warnings.push(
                    "transports.order: a project may move a transport later than the machine order, never earlier; the project order was adjusted"
                        .into(),
                );
            }
            merged
        }
    };
    LoadedTransports {
        config: TransportConfig { order, permissions },
        warnings,
        sources,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, name: &str, body: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, body).unwrap();
        p
    }

    #[test]
    fn no_files_give_the_spec_defaults() {
        let loaded = load_from(None, None);
        assert_eq!(loaded.config, OfflineConfig::default());
        assert!(loaded.warnings.is_empty());
        assert_eq!(loaded.config.limits(), Limits::default());
        assert_eq!(loaded.config.preflight_budget_ms, 50);
    }

    #[test]
    fn the_project_overrides_the_user_except_for_security() {
        let dir = tempfile::tempdir().unwrap();
        let user = write(
            dir.path(),
            "user.json",
            r#"{"offline":{"enabled":false,"max_storage_mb":10,"retention_days":7,"sync_interval_seconds":60}}"#,
        );
        let project = write(
            dir.path(),
            "ax.json",
            r#"{"offline":{"enabled":true,"max_storage_mb":500,"retention_days":3}}"#,
        );
        let c = load_from(Some(&project), Some(&user)).config;
        assert!(!c.enabled, "a user-level false wins");
        assert_eq!(c.max_storage_mb, 10, "the smaller storage limit wins");
        assert_eq!(c.retention_days, 3, "project overrides user");
        assert_eq!(c.sync_interval_seconds, 60, "user overrides default");
        assert!(!c.trigger_allowed(Trigger::Manual));
    }

    #[test]
    fn bad_values_are_clamped_and_reported_never_fatal() {
        let dir = tempfile::tempdir().unwrap();
        let project = write(
            dir.path(),
            "ax.json",
            r#"{"offline":{"max_event_size_bytes":1,"conflict_policy":"newest_wins","surprise":1,"sync_interval_seconds":0}}"#,
        );
        let loaded = load_from(Some(&project), None);
        assert_eq!(loaded.config.max_event_size_bytes, 1024);
        assert_eq!(loaded.config.conflict_policy, "defer");
        assert_eq!(loaded.config.sync_interval_seconds, 0);
        assert!(!loaded.config.trigger_allowed(Trigger::Periodic));
        assert_eq!(loaded.warnings.len(), 3, "{:?}", loaded.warnings);
        // OD-18: a broken file forbids offline until it is fixed.
        let broken = write(dir.path(), "broken.json", "{not json");
        let loaded = load_from(Some(&broken), None);
        assert_eq!(
            loaded.config,
            OfflineConfig {
                enabled: false,
                ..OfflineConfig::default()
            }
        );
        assert_eq!(loaded.warnings.len(), 1);
    }

    #[test]
    fn auto_sync_off_leaves_manual_sync() {
        let dir = tempfile::tempdir().unwrap();
        let project = write(dir.path(), "ax.json", r#"{"offline":{"auto_sync":false}}"#);
        let c = load_from(Some(&project), None).config;
        assert!(c.trigger_allowed(Trigger::Manual));
        for t in [
            Trigger::Startup,
            Trigger::Preflight,
            Trigger::Reconnect,
            Trigger::Periodic,
        ] {
            assert!(!c.trigger_allowed(t), "{t:?}");
        }
    }

    #[test]
    fn the_alias_file_is_read_when_ax_json_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            ".ax.json",
            r#"{"offline":{"retention_days":1}}"#,
        );
        assert_eq!(project_config_path(dir.path()), dir.path().join(".ax.json"));
        let c = load_from(Some(&project_config_path(dir.path())), None).config;
        assert_eq!(c.retention_days, 1);
    }

    #[test]
    fn saving_checks_every_value_and_keeps_other_keys() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "ax.json",
            r#"{"budget": {"monthly": 5}, "offline": {"retention_days": 9}}"#,
        );
        let map = |v: Value| v.as_object().unwrap().clone();
        // Nothing is written when one value is wrong.
        assert!(save_project(
            dir.path(),
            &map(serde_json::json!({"retention_days": 30, "max_storage_mb": 0}))
        )
        .is_err());
        assert!(save_project(dir.path(), &map(serde_json::json!({"bogus": true}))).is_err());
        assert!(save_project(dir.path(), &map(serde_json::json!({"auto_sync": "yes"}))).is_err());
        assert_eq!(project_section(dir.path())["retention_days"], 9);
        save_project(
            dir.path(),
            &map(serde_json::json!({"retention_days": 30, "sync_interval_seconds": 0})),
        )
        .unwrap();
        let loaded = load_from(Some(&dir.path().join("ax.json")), None);
        assert_eq!(
            (
                loaded.config.retention_days,
                loaded.config.sync_interval_seconds
            ),
            (30, 0)
        );
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        let text = std::fs::read_to_string(dir.path().join("ax.json")).unwrap();
        assert!(text.contains("\"monthly\": 5"));
        // null removes a key; an empty section disappears.
        save_project(
            dir.path(),
            &map(serde_json::json!({"retention_days": null, "sync_interval_seconds": null})),
        )
        .unwrap();
        assert_eq!(project_section(dir.path()), Value::Null);
    }

    #[test]
    fn the_save_ranges_load_without_clamping() {
        let dir = tempfile::tempdir().unwrap();
        for (key, kind) in KEYS {
            let values: Vec<Value> = match kind {
                Kind::Bool => vec![Value::Bool(false)],
                Kind::Num { min, max, .. } => vec![(*min).into(), (*max).into()],
                Kind::Policy => vec!["defer".into()],
            };
            for value in values {
                let file = write(dir.path(), "ax.json", "{}");
                let mut m = serde_json::Map::new();
                m.insert((*key).to_string(), value.clone());
                save_project(dir.path(), &m).unwrap();
                let loaded = load_from(Some(&file), None);
                assert!(
                    loaded.warnings.is_empty(),
                    "{key}={value}: {:?}",
                    loaded.warnings
                );
            }
        }
    }

    use crate::transport::Transport::{Cli, Mcp, Rest, Spool};

    fn transports(machine: Option<&str>, project: Option<&str>) -> LoadedTransports {
        let dir = tempfile::tempdir().unwrap();
        let m = machine.map(|b| write(dir.path(), "machine.json", b));
        let p = project.map(|b| write(dir.path(), "ax.json", b));
        load_transports_from(p.as_deref(), m.as_deref())
    }

    #[test]
    fn no_transport_settings_give_the_spec_order_all_permitted() {
        let loaded = transports(None, None);
        assert_eq!(loaded.config, TransportConfig::default());
        assert_eq!(loaded.config.order, vec![Mcp, Cli, Rest, Spool]);
        assert_eq!(loaded.config.permissions, Permissions::default());
        assert!(loaded.warnings.is_empty());
        assert!(loaded.config.forbidden().is_empty());
        // An `"offline"` section alone does not touch the transports.
        let loaded = transports(Some(r#"{"offline":{"enabled":false}}"#), None);
        assert_eq!(loaded.config, TransportConfig::default());
        assert!(loaded.sources.is_empty());
    }

    #[test]
    fn a_project_cannot_permit_what_the_machine_forbids() {
        let loaded = transports(
            Some(r#"{"transports":{"rest":false}}"#),
            Some(r#"{"transports":{"rest":true,"order":["rest","mcp","cli","offline"]}}"#),
        );
        let c = &loaded.config;
        assert!(!c.permissions.rest);
        assert!(!c.allows(Rest));
        assert!(!c.order.contains(&Rest));
        assert_eq!(c.forbidden(), vec![Rest]);
        assert!(
            loaded
                .warnings
                .iter()
                .any(|w| w.contains("transports.rest") && w.contains("cannot permit")),
            "{:?}",
            loaded.warnings
        );
        // Leaving a transport out of the machine order forbids it as well.
        let loaded = transports(
            Some(r#"{"transports":{"order":["cli","mcp"]}}"#),
            Some(r#"{"transports":{"rest":true,"offline":true}}"#),
        );
        assert_eq!(loaded.config.order, vec![Cli, Mcp]);
        assert_eq!(loaded.config.forbidden(), vec![Rest, Spool]);
    }

    #[test]
    fn a_project_may_forbid_and_remove_transports() {
        let loaded = transports(
            None,
            Some(r#"{"transports":{"cli":false,"order":["mcp","cli","rest"]}}"#),
        );
        let c = &loaded.config;
        assert_eq!(c.order, vec![Mcp, Rest]);
        assert_eq!(
            c.permissions,
            Permissions {
                mcp: true,
                cli: false,
                rest: true,
                spool: false,
            }
        );
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    }

    #[test]
    fn a_project_may_move_a_transport_later_never_earlier() {
        // MCP moved to the end: followed exactly.
        let loaded = transports(
            None,
            Some(r#"{"transports":{"order":["cli","rest","offline","mcp"]}}"#),
        );
        assert_eq!(loaded.config.order, vec![Cli, Rest, Spool, Mcp]);
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        // Offline pulled to the front: refused; only the demotion of REST
        // below offline is kept.
        let loaded = transports(
            None,
            Some(r#"{"transports":{"order":["offline","mcp","cli","rest"]}}"#),
        );
        assert_eq!(loaded.config.order, vec![Mcp, Cli, Spool, Rest]);
        assert!(
            loaded.warnings.iter().any(|w| w.contains("never earlier")),
            "{:?}",
            loaded.warnings
        );
        // REST pulled to the front: it may not ask for a slot before its
        // machine slot (2), so MCP stays first; it passes the CLI only
        // because the project put the CLI in slot 2.
        let loaded = transports(
            None,
            Some(r#"{"transports":{"order":["rest","mcp","cli","offline"]}}"#),
        );
        assert_eq!(loaded.config.order, vec![Mcp, Rest, Cli, Spool]);
        assert_eq!(loaded.warnings.len(), 1, "{:?}", loaded.warnings);
        // Under a machine order that prefers the CLI, the slots are the
        // machine's: offline asks for slot 0 and keeps its machine slot 3;
        // the CLI and MCP are demoted to the project's slots 3 and 2.
        let loaded = transports(
            Some(r#"{"transports":{"order":["cli","mcp","rest","offline"]}}"#),
            Some(r#"{"transports":{"order":["offline","rest","mcp","cli"]}}"#),
        );
        assert_eq!(loaded.config.order, vec![Rest, Mcp, Spool, Cli]);
    }

    #[test]
    fn the_merged_order_only_departs_from_the_machine_where_the_project_asked() {
        let machine = ["mcp", "cli", "rest", "offline"];
        let mut perms: Vec<Vec<&str>> = vec![vec![]];
        for name in machine {
            let mut next = Vec::new();
            for p in &perms {
                for i in 0..=p.len() {
                    let mut q = p.clone();
                    q.insert(i, name);
                    next.push(q);
                }
            }
            perms = next;
        }
        assert_eq!(perms.len(), 24);
        for project in perms {
            let body = serde_json::json!({"transports": {"order": &project}}).to_string();
            let order = transports(None, Some(&body)).config.order;
            assert_eq!(order.len(), 4);
            let pos = |list: &[&str], t: Transport| list.iter().position(|n| *n == t.as_str());
            for (i, a) in order.iter().enumerate() {
                for b in &order[i + 1..] {
                    // `a` before `b` against the machine order: the project
                    // must have asked for it.
                    if pos(&machine[..], *a) > pos(&machine[..], *b) {
                        assert!(
                            pos(&project[..], *a) < pos(&project[..], *b),
                            "{project:?} -> {order:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn bad_transport_settings_warn_and_fail_closed() {
        let loaded = transports(
            None,
            Some(
                r#"{"transports":{"mcp":"yes","order":["mcp","cli","cli","ftp","rest","offline"],"retry":3}}"#,
            ),
        );
        assert!(!loaded.config.permissions.mcp, "a non-boolean flag forbids");
        assert_eq!(loaded.config.order, vec![Cli, Rest, Spool]);
        assert_eq!(loaded.warnings.len(), 4, "{:?}", loaded.warnings);
        assert!(loaded
            .warnings
            .iter()
            .any(|w| w.contains("unknown transports key `retry`")));
        let loaded = transports(Some(r#"{"transports":["mcp"]}"#), None);
        assert!(loaded.config.order.is_empty());
        assert_eq!(loaded.config.permissions, Permissions::NONE);
        let loaded = transports(None, Some(r#"{"transports":{"order":"mcp"}}"#));
        assert_eq!(loaded.config, TransportConfig::default());
        assert_eq!(loaded.warnings.len(), 1);
    }

    /// P04-R05-F06: a file that exists but cannot be read forbids every
    /// transport for its layer, and so does a machine file that is not
    /// valid JSON; only a missing file means defaults.
    #[test]
    fn an_unreadable_or_broken_file_forbids_every_transport() {
        let loaded = transports(Some("{not json"), None);
        assert!(loaded.config.order.is_empty(), "{:?}", loaded.config);
        assert_eq!(loaded.config.permissions, Permissions::NONE);
        assert!(
            loaded
                .warnings
                .iter()
                .any(|w| w.contains("not valid JSON; this file forbids every transport")),
            "{:?}",
            loaded.warnings
        );
        // A broken machine file wins over a valid project file.
        let loaded = transports(Some("{not json"), Some(r#"{"transports":{"mcp":true}}"#));
        assert_eq!(loaded.config.permissions, Permissions::NONE);
        // A directory where the file should be: it exists, but cannot be
        // read. As the machine file it forbids everything; as the project
        // file everything but the CLI (OD-18).
        let dir = tempfile::tempdir().unwrap();
        let unreadable = dir.path().join("ax.json");
        std::fs::create_dir(&unreadable).unwrap();
        let loaded = load_transports_from(None, Some(&unreadable));
        assert_eq!(loaded.config.permissions, Permissions::NONE);
        assert!(loaded.config.order.is_empty());
        let loaded = load_transports_from(Some(&unreadable), None);
        assert_eq!(loaded.config.order, vec![Cli]);
        assert_eq!(loaded.config.forbidden(), vec![Mcp, Rest, Spool]);
        assert!(
            loaded.warnings.iter().any(|w| w.contains("cannot be read")
                && w.contains("every transport except the CLI is forbidden")),
            "{:?}",
            loaded.warnings
        );
        // The offline settings read it the same way: offline forbidden.
        let offline = load_from(Some(&unreadable), None);
        assert!(!offline.config.enabled);
        assert!(
            offline
                .warnings
                .iter()
                .any(|w| w.contains("cannot be read")),
            "{:?}",
            offline.warnings
        );
        // A missing file is the defaults, without a warning.
        let missing = dir.path().join("absent.json");
        let loaded = load_transports_from(Some(&missing), Some(&missing));
        assert_eq!(loaded.config, TransportConfig::default());
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    }

    /// OD-18 (replacing the P04-C01-F03 fallback): a project file that is
    /// not valid JSON keeps restricting. Every transport except the CLI is
    /// forbidden until it is fixed, with a warning that names the file by
    /// its file name only; the machine's own prohibitions stay in force.
    /// The offline settings read it the same way: offline forbidden.
    #[test]
    fn a_broken_project_file_forbids_every_transport_except_the_cli() {
        let dir = tempfile::tempdir().unwrap();
        let project = write(dir.path(), "ax.json", "{not json");
        let loaded = load_transports_from(Some(&project), None);
        assert_eq!(loaded.config.order, vec![Cli]);
        assert_eq!(loaded.config.forbidden(), vec![Mcp, Rest, Spool]);
        assert_eq!(loaded.sources, vec![project.clone()]);
        assert_eq!(loaded.warnings.len(), 1, "{:?}", loaded.warnings);
        let warning = &loaded.warnings[0];
        assert!(
            warning.starts_with("ax.json: not valid JSON")
                && warning.contains("every transport except the CLI is forbidden"),
            "{warning}"
        );
        // The file name only, never the project path.
        let folder = dir.path().display().to_string();
        assert!(!warning.contains(&folder), "{warning}");

        // A merge conflict cannot drop the project's restrictions, and the
        // machine's prohibitions still hold.
        let loaded = transports(
            Some(r#"{"transports":{"cli":false}}"#),
            Some("<<<<<<< HEAD\n{\"transports\":{\"mcp\":false}}"),
        );
        assert_eq!(loaded.config.permissions, Permissions::NONE);
        assert!(loaded.config.order.is_empty());
        let loaded = transports(
            Some(r#"{"transports":{"order":["cli","mcp","rest","offline"]}}"#),
            Some("<<<<<<< HEAD\n{\"transports\":{\"mcp\":true}}"),
        );
        assert_eq!(loaded.config.order, vec![Cli]);

        // `config::load` reads the same file the same way.
        let machine = write(
            dir.path(),
            "machine.json",
            r#"{"offline":{"retention_days":9}}"#,
        );
        let offline = load_from(Some(&project), Some(&machine));
        assert_eq!(offline.config.retention_days, 9);
        assert!(!offline.config.enabled);
        assert!(
            offline.warnings.iter().any(|w| w.starts_with("ax.json:")
                && w.contains("every transport except the CLI is forbidden")),
            "{:?}",
            offline.warnings
        );
        // A broken machine file still forbids every transport.
        let broken_machine = load_from(None, Some(&project));
        assert!(!broken_machine.config.enabled);
        assert!(
            broken_machine
                .warnings
                .iter()
                .any(|w| w.contains("every transport is forbidden")),
            "{:?}",
            broken_machine.warnings
        );
        let loaded = load_transports_from(None, Some(&project));
        assert_eq!(loaded.config.permissions, Permissions::NONE);
    }

    /// P04-C01-F04: an edit that keeps the size, made within the coarse
    /// modification-time window, is seen at once: a file changed less than
    /// `CACHE_SETTLE` ago is never served from the cache.
    #[test]
    fn a_same_size_edit_within_the_mtime_window_is_seen() {
        let dir = tempfile::tempdir().unwrap();
        let project = write(dir.path(), "ax.json", r#"{"transports":{"mcp":false}}"#);
        let modified = std::fs::metadata(&project).unwrap().modified().unwrap();
        let first = cached_transports(&project, None);
        assert!(!first.config.permissions.mcp);
        // Same size, and the same modification time as a coarse
        // filesystem would record it.
        std::fs::write(&project, r#"{"transports":{"cli":false}}"#).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&project)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        let second = cached_transports(&project, None);
        assert!(second.config.permissions.mcp, "{:?}", second.config);
        assert!(!second.config.permissions.cli, "{:?}", second.config);
        // A settled stamp is trusted; a recent or future one is not.
        let now = std::time::SystemTime::now();
        assert!(settled(&None, now));
        assert!(settled(&Some((now - CACHE_SETTLE, 1)), now));
        assert!(!settled(
            &Some((now - std::time::Duration::from_secs(1), 1)),
            now
        ));
        assert!(!settled(&Some((now + CACHE_SETTLE, 1)), now));
    }

    #[test]
    fn the_cached_loader_sees_a_changed_file_and_names_the_offline_refusal() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        // The machine file is the caller's own; the project restricts it.
        let permitted_by_machine = offline_refusal(root).is_none();
        write(root, "ax.json", r#"{"transports":{"offline":false}}"#);
        assert_eq!(offline_refusal(root).as_deref(), Some(OFFLINE_FORBIDDEN));
        assert_eq!(offline_refusal(root).as_deref(), Some(OFFLINE_FORBIDDEN));
        // A different size is a new version, whatever the clock says.
        write(
            root,
            "ax.json",
            r#"{"transports":{"offline":true, "mcp":true}}"#,
        );
        assert_eq!(offline_refusal(root).is_none(), permitted_by_machine);
    }
}

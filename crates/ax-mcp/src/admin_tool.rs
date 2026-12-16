//! `ax_admin` (AX-SPEC-INTELLIGENCE-001 P13.G, plan decisions 5 and 6):
//! read-only admin views of one project.
//!
//! - `log`: the AX administrative actions of this project, newest first and
//!   paged by row id. They are the `security_audit_log` rows of the
//!   machine's global database whose `details.project` is the served
//!   project ([`ax_global_db::access::audit_list`] filters in SQL). This is
//!   neither the operational call log (`ax_logs`) nor the orchestration
//!   audit of agent runs: rows without a project (access, machine sign-in)
//!   belong to the Access settings and are never returned.
//! - `governance`: the project's own governance state file, only when the
//!   project opts in with `ax.json` `governance.stateFile` (ADR-010). The
//!   path must be relative and stay inside the project, and the file is at
//!   most [`GOVERNANCE_MAX_BYTES`] and is only read. Pink Gate is reported
//!   from code as [`pink_gate`] (always PAUSED); a file that says otherwise
//!   adds a warning and is never read as a switch. Without the setting the
//!   answer has `state: "disabled"`: a state in the answer, not an error.
//!
//! The remote server answers `ax_admin` itself with the admin grant
//! (`remote::server`); the local stdio MCP server does not serve it
//! ([`capability::ADMIN_LOCAL_MCP_EXCEPTION`]); `ax admin log|governance`
//! reads the same answers on the machine.
//!
//! This module also builds the rows the remote server writes after an admin
//! write ([`write_entry`]) and after a refused one ([`denied_entry`]): action
//! names, setting keys and ids only, never a value or an argument text.

use std::io::Read;
use std::path::{Component, Path, PathBuf};

use ax_global_db::access::{AuditFilter, AuditRow};
use ax_remote_client::capability;
use serde_json::{json, Map, Value};

/// The tool id.
pub const TOOL: &str = "ax_admin";
/// The largest governance state file read.
pub const GOVERNANCE_MAX_BYTES: u64 = 1024 * 1024;
/// The `ax.json` key that opts a project in to the governance view.
pub const GOVERNANCE_STATE_FILE_KEY: &str = "governance.stateFile";
/// The only Pink Gate status ax reports (spec §1.6).
pub const PINK_GATE_STATUS: &str = "PAUSED";

/// Why the governance view is off without the setting.
const GOVERNANCE_DISABLED: &str = "governance is internal unless the project opts in: set governance.stateFile in ax.json to a JSON file inside the project (ADR-010)";

/// Audit subject types of the rows the remote server writes for admin writes.
pub const SETTINGS_SUBJECT: &str = "settings";
pub const SEEDING_SUBJECT: &str = "seeding";
pub const LEARNED_MEMORY_SUBJECT: &str = "learned_memory";
pub const ADMIN_SUBJECT: &str = "admin";
/// `ax_answer` `backend` and `test` over remote MCP and REST (OD-40).
pub const ANSWER_SUBJECT: &str = "answer";

/// The answer backends an `answer.*` row may name: the values of the
/// `ax_answer` schema's `backend` enum. Any other text is left out.
const ANSWER_BACKENDS: [&str; 5] = ["local", "claude", "copilot", "codex", "cursor"];

/// The `ax_seeding` writes that honour `dryRun`: with it they write nothing.
const SEEDING_DRY_RUN_ACTIONS: [&str; 3] = ["import", "remove_internal", "repair"];

/// The `ax_learned_memory` actions whose successful call writes an audit row
/// (P13 plan decision 5, OD-35 answer 4), and `sweep` (P14 decision 4).
/// `affected` reads, so it has none.
pub const LEARNED_MEMORY_AUDITED: [&str; 7] = [
    "consolidate",
    "resolve",
    "dataset_build",
    "train",
    "train_cancel",
    "evaluate",
    "sweep",
];

/// The counts of a `sweep` answer its audit row keeps (P14 decision 4):
/// `(row key, path in the answer)`. A number, or the length of an id list;
/// never an id or a text.
const SWEEP_COUNTS: [(&str, &str); 7] = [
    ("records_invalidated", "/consolidate/invalidated"),
    (
        "reflections_invalidated",
        "/regeneration/reflections_invalidated",
    ),
    ("datasets_revoked", "/regeneration/datasets_revoked"),
    ("item_dirs_deleted", "/revoked_items_deleted"),
    ("reflections_purged", "/reflections_purged"),
    ("adapters_revoked", "/adapters/revoked"),
    ("records_purged", "/records_purged"),
];

/// The counts of a `sweep` answer: [`SWEEP_COUNTS`], each a whole number
/// (0 when the answer has none).
fn sweep_counts(answer: Option<&Value>) -> Map<String, Value> {
    SWEEP_COUNTS
        .iter()
        .map(|(key, pointer)| {
            let count = match answer.and_then(|a| a.pointer(pointer)) {
                Some(Value::Array(ids)) => ids.len() as u64,
                Some(value) => value.as_u64().unwrap_or(0),
                None => 0,
            };
            ((*key).to_owned(), json!(count))
        })
        .collect()
}

/// Most setting keys one row names.
const MAX_KEYS: usize = 64;
/// Bounds of what is taken over from a governance state file.
const MAX_PHASES: usize = 500;
const MAX_STEPS: usize = 100;
const MAX_TEXT: usize = 300;

/// The tool definition the remote server lists to a caller with the admin
/// grant. The action enum is the registry's (`ADMIN_ACTIONS`).
pub fn definition() -> Value {
    let actions: Vec<&str> = capability::actions::ADMIN_ACTIONS
        .iter()
        .map(|a| a.name)
        .collect();
    json!({
        "name": TOOL,
        "description": "Remote MCP and REST only, admin grant. Read-only. log (default): this project's AX administrative actions (settings changes by key, seeding writes, learned-memory admin actions, refusals), newest first, paged with before; never values or arguments, and not the operational call log (ax_logs). governance: the project's governance state file when ax.json sets governance.stateFile (else state disabled), with Pink Gate always PAUSED.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": actions, "description": "Default log" },
                "limit": { "type": "integer", "minimum": 1, "maximum": ax_global_db::access::AUDIT_LIST_MAX, "description": "log: rows per page (default 50)" },
                "before": { "type": "integer", "minimum": 1, "description": "log: the next value of the previous page" },
                "subjectType": { "type": "string", "description": "log: only rows of this subject type (settings, seeding, learned_memory, admin, ...)" },
                "event": { "type": "string", "description": "log: only rows of this event (settings.set, seeding.apply, ...)" }
            }
        }
    })
}

/// Runs `ax_admin` for the project `project_id` at `root`. `log` reads the
/// machine's global database.
pub async fn admin_tool(root: &Path, project_id: &str, args: &Value) -> Result<Value, String> {
    match action(args)? {
        "log" => {
            let filter = log_filter(project_id, args)?;
            let path = ax_global_db::global_db_path().map_err(|e| e.to_string())?;
            if !path.exists() {
                return Ok(log_answer(project_id, Vec::new(), None));
            }
            let pool = ax_global_db::open_and_init(&path)
                .await
                .map_err(|_| "unavailable: the admin log cannot be read".to_string())?;
            let answer = log_with(&pool, &filter).await;
            pool.close().await;
            answer
        }
        _ => {
            let root = root.to_path_buf();
            tokio::task::spawn_blocking(move || governance(&root))
                .await
                .map_err(|_| "internal: the governance view failed".to_string())
        }
    }
}

/// The action of a call: `log` (default) or `governance`.
fn action(args: &Value) -> Result<&'static str, String> {
    if !(args.is_object() || args.is_null()) {
        return Err("invalid: tool arguments must be an object".into());
    }
    match args.get("action") {
        None | Some(Value::Null) => Ok("log"),
        Some(Value::String(name)) => capability::actions::ADMIN_ACTIONS
            .iter()
            .map(|a| a.name)
            .find(|known| *known == name.as_str())
            .ok_or_else(|| "invalid: action must be log or governance".to_string()),
        Some(_) => Err("invalid: action must be a string".into()),
    }
}

/// The `log` filter of a call for `project_id`.
pub fn log_filter(project_id: &str, args: &Value) -> Result<AuditFilter, String> {
    let number = |key: &str| -> Result<Option<i64>, String> {
        match args.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => value
                .as_i64()
                .filter(|n| *n >= 1)
                .map(Some)
                .ok_or_else(|| format!("invalid: {key} must be a whole number of at least 1")),
        }
    };
    let name = |key: &str| -> Result<Option<String>, String> {
        match args.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(text)) if is_name(text) => Ok(Some(text.clone())),
            Some(_) => Err(format!(
                "invalid: {key} must be a name of lowercase letters, digits, '.', '_' or '-'"
            )),
        }
    };
    let limit = number("limit")?
        .map(|n| u32::try_from(n).unwrap_or(u32::MAX))
        .map(|n| n.min(ax_global_db::access::AUDIT_LIST_MAX));
    Ok(AuditFilter {
        project: project_id.to_owned(),
        subject_type: name("subjectType")?,
        event_type: name("event")?,
        before: number("before")?,
        limit,
    })
}

/// The `log` answer from the global database `pool`.
pub async fn log_with(pool: &sqlx::SqlitePool, filter: &AuditFilter) -> Result<Value, String> {
    let page = ax_global_db::access::audit_list(pool, filter)
        .await
        .map_err(|_| "unavailable: the admin log cannot be read".to_string())?;
    Ok(log_answer(&filter.project, page.rows, page.next))
}

fn log_answer(project: &str, rows: Vec<AuditRow>, next: Option<i64>) -> Value {
    let text = match (rows.len(), next) {
        (0, _) => format!("No administrative actions recorded for project {project}."),
        (n, Some(_)) => format!(
            "{n} administrative actions of project {project}, newest first; more with before."
        ),
        (n, None) => format!("{n} administrative actions of project {project}, newest first."),
    };
    let rows: Vec<Value> = rows.into_iter().map(row_value).collect();
    json!({
        "project": project,
        "rows": rows,
        "next": next,
        "text": text,
    })
}

/// One row as `log` answers it. The stored details are action names, keys
/// and ids (the writers keep them so).
fn row_value(row: AuditRow) -> Value {
    json!({
        "id": row.id,
        "at": row.created_at,
        "event": row.event_type,
        "subjectType": row.subject_type,
        "subject": row.subject_id,
        "actorMember": row.actor_member_id,
        "actorClient": row.actor_client_id,
        "details": row.details,
    })
}

/// A name a filter or a stored id may be: 1 to 64 ASCII letters, digits,
/// `.`, `_`, `-` or `:`, not starting with a dot.
fn is_id(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 64
        && !text.starts_with('.')
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':'))
}

/// A filter name: lowercase [`is_id`].
fn is_name(text: &str) -> bool {
    is_id(text) && !text.chars().any(|c| c.is_ascii_uppercase())
}

// ---------------------------------------------------------------------------
// Audit rows of admin writes (written by `remote::server`).
// ---------------------------------------------------------------------------

/// One `security_audit_log` row to write; the remote server adds the actor
/// and `via` and uses the project as the subject id.
#[derive(Debug, Clone, PartialEq)]
pub struct AuditEntry {
    pub subject_type: &'static str,
    pub event: String,
    pub details: Value,
}

/// The subject type of an audited admin tool.
fn subject_of(name: &str) -> Option<&'static str> {
    match name {
        "ax_settings" => Some(SETTINGS_SUBJECT),
        "ax_seeding" => Some(SEEDING_SUBJECT),
        "ax_learned_memory" => Some(LEARNED_MEMORY_SUBJECT),
        "ax_answer" => Some(ANSWER_SUBJECT),
        TOOL => Some(ADMIN_SUBJECT),
        _ => None,
    }
}

/// The action of an audited call, only if it is a known one of the tool;
/// any other text is "other", so a row never holds the caller's own text.
fn known_action(name: &str, args: &Value) -> &'static str {
    let given = args.get("action").and_then(Value::as_str);
    let known: Vec<&'static str> = match name {
        "ax_settings" => vec!["get", "set"],
        "ax_seeding" => capability::actions::SEEDING_ACTIONS
            .iter()
            .map(|a| a.name)
            .collect(),
        "ax_learned_memory" => capability::actions::LEARNED_MEMORY_ACTIONS
            .iter()
            .map(|a| a.name)
            .collect(),
        TOOL => capability::actions::ADMIN_ACTIONS
            .iter()
            .map(|a| a.name)
            .collect(),
        // Only the actions the admin grant decides remotely (OD-40).
        "ax_answer" => capability::get(name)
            .map(|c| c.remote_admin_actions.to_vec())
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    match given {
        None => match name {
            "ax_settings" => "get",
            "ax_seeding" => "list",
            TOOL => "log",
            _ => "none",
        },
        Some(action) => known.into_iter().find(|k| *k == action).unwrap_or("other"),
    }
}

/// The row of a successful admin write of `name` with `args` in project
/// `project` (P13 plan decision 5), or `None` for a call that is not one:
/// - `ax_settings set`: the changed keys, never the values;
/// - `ax_seeding` writes: the action;
/// - the six `ax_learned_memory` admin actions: the action and the job,
///   dataset or conflict id (an id-shaped value only), never a dry run;
/// - `ax_learned_memory` `sweep` (P14): the action and its counts only;
/// - `ax_answer` `backend` and `test` (OD-40): the action and the backend,
///   when it is one of the schema's names.
///
/// `answer` is the tool's `structuredContent`, read only for the id of a
/// job `train` started and the counts of a `sweep`. The caller decides
/// which calls write (`remote::server`); this function only shapes the row.
pub fn write_entry(
    name: &str,
    args: &Value,
    answer: Option<&Value>,
    project: &str,
) -> Option<AuditEntry> {
    let subject_type = subject_of(name)?;
    let action = known_action(name, args);
    let mut details = Map::new();
    details.insert("project".into(), json!(project));
    details.insert("action".into(), json!(action));
    match name {
        "ax_settings" => {
            if action != "set" {
                return None;
            }
            let mut keys: Vec<&str> = args
                .get("values")
                .and_then(Value::as_object)
                .map(|values| {
                    values
                        .keys()
                        .map(String::as_str)
                        .filter(|k| is_id(k))
                        .collect()
                })
                .unwrap_or_default();
            keys.sort_unstable();
            keys.truncate(MAX_KEYS);
            details.insert("keys".into(), json!(keys));
        }
        "ax_seeding" => {
            // A dry run of an action that honours `dryRun` wrote nothing,
            // so it has no row; an action that ignores it (`apply`) wrote,
            // so its row never says dry run (P13-C01, SV-F01).
            let dry = args.get("dryRun").and_then(Value::as_bool) == Some(true);
            if action == "other" || (dry && SEEDING_DRY_RUN_ACTIONS.contains(&action)) {
                return None;
            }
        }
        "ax_learned_memory" => {
            if !LEARNED_MEMORY_AUDITED.contains(&action)
                || args.get("dryRun").and_then(Value::as_bool) == Some(true)
            {
                return None;
            }
            let id = |value: Option<&Value>| {
                value
                    .and_then(Value::as_str)
                    .filter(|text| is_id(text))
                    .map(str::to_owned)
            };
            if action == "sweep" {
                // Counts only: no argument and no id of the answer.
                details.insert("counts".into(), Value::Object(sweep_counts(answer)));
                return Some(AuditEntry {
                    subject_type,
                    event: format!("{subject_type}.{action}"),
                    details: Value::Object(details),
                });
            }
            if let Some(job) = id(args.get("job"))
                .or_else(|| answer.and_then(|a| id(a.get("job_id")).or_else(|| id(a.get("jobId")))))
            {
                details.insert("job".into(), json!(job));
            }
            if let Some(dataset) = id(args.get("version")) {
                details.insert("dataset".into(), json!(dataset));
            }
            if let Some(conflict) = id(args.get("conflictId")) {
                details.insert("conflict".into(), json!(conflict));
            }
        }
        "ax_answer" => {
            if !capability::remote_admin_action(name, Some(action)) {
                return None;
            }
            if let Some(backend) = args
                .get("backend")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|backend| ANSWER_BACKENDS.contains(backend))
            {
                details.insert("backend".into(), json!(backend));
            }
        }
        _ => return None,
    }
    Some(AuditEntry {
        subject_type,
        event: format!("{subject_type}.{action}"),
        details: Value::Object(details),
    })
}

/// The row of a refused admin call of `name` (P13 plan decision 5): the
/// action name and the project only.
pub fn denied_entry(name: &str, args: &Value, project: &str) -> Option<AuditEntry> {
    let subject_type = subject_of(name)?;
    Some(AuditEntry {
        subject_type,
        event: format!("{subject_type}.denied"),
        details: json!({ "project": project, "action": known_action(name, args) }),
    })
}

// ---------------------------------------------------------------------------
// Governance view (plan decision 6).
// ---------------------------------------------------------------------------

/// Pink Gate as ax reports it: always PAUSED, with no threshold, no scoring
/// and nothing automatic. A constant of the code; no file or setting
/// changes it.
pub fn pink_gate() -> Value {
    json!({
        "status": PINK_GATE_STATUS,
        "threshold": null,
        "scoringEnabled": false,
        "automaticActivation": false,
        "automaticCorrectiveRounds": false,
    })
}

/// The `governance` answer for the project at `root`. Never an error: a
/// missing setting is `disabled`, a setting or file that cannot be used is
/// `invalid` with the reason.
pub fn governance(root: &Path) -> Value {
    let configured = match state_file_setting(root) {
        Ok(Some(path)) => path,
        Ok(None) => return governance_state("disabled", GOVERNANCE_DISABLED, None),
        Err(reason) => return governance_state("invalid", &reason, None),
    };
    let text = match read_state_file(root, &configured) {
        Ok(text) => text,
        Err(reason) => return governance_state("invalid", &reason, Some(&configured)),
    };
    let Ok(file) = serde_json::from_str::<Value>(&text) else {
        return governance_state(
            "invalid",
            "the governance state file is not valid JSON",
            Some(&configured),
        );
    };
    if !file.is_object() {
        return governance_state(
            "invalid",
            "the governance state file is not a JSON object",
            Some(&configured),
        );
    }
    let phases = phases(&file);
    let mut decisions: Vec<String> = phases
        .iter()
        .flat_map(|p| {
            p["ownerDecisions"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|d| d.as_str().map(str::to_owned))
        })
        .chain(decision_ids(
            file.get("owner_decisions")
                .or_else(|| file.get("ownerDecisions")),
        ))
        .collect();
    decisions.sort_unstable();
    decisions.dedup();
    let warnings = pink_gate_warnings(&file);
    let mut text = format!(
        "Governance from {configured}: {} phases, {} owner decisions. Pink Gate is PAUSED.",
        phases.len(),
        decisions.len()
    );
    if !warnings.is_empty() {
        text.push_str(&format!(" {} warning(s).", warnings.len()));
    }
    json!({
        "state": "enabled",
        "reason": null,
        "stateFile": configured,
        "phases": phases,
        "ownerDecisions": decisions,
        "pinkGate": pink_gate(),
        "warnings": warnings,
        "text": text,
    })
}

fn governance_state(state: &str, reason: &str, file: Option<&str>) -> Value {
    json!({
        "state": state,
        "reason": reason,
        "stateFile": file,
        "phases": [],
        "ownerDecisions": [],
        "pinkGate": pink_gate(),
        "warnings": [],
        "text": format!("Governance view {state}: {reason}. Pink Gate is PAUSED."),
    })
}

/// `governance.stateFile` of the project's `ax.json`: `None` when the file
/// or the key is absent.
fn state_file_setting(root: &Path) -> Result<Option<String>, String> {
    let path = root.join("ax.json");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("ax.json cannot be read".into()),
    };
    let Ok(config) = serde_json::from_str::<Value>(&text) else {
        return Err("ax.json is not valid JSON".into());
    };
    match config.get("governance").and_then(|g| g.get("stateFile")) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(path)) if !path.trim().is_empty() && path.len() <= 512 => {
            Ok(Some(path.clone()))
        }
        Some(_) => Err(format!(
            "{GOVERNANCE_STATE_FILE_KEY} must be a relative path inside the project"
        )),
    }
}

/// The resolved state file, only when `configured` is relative, has no `..`
/// and still lies inside the project after symbolic links are resolved.
pub fn resolve_state_file(root: &Path, configured: &str) -> Result<PathBuf, String> {
    let outside =
        || format!("{GOVERNANCE_STATE_FILE_KEY} must be a relative path inside the project");
    let relative = Path::new(configured);
    if relative.as_os_str().is_empty()
        || !relative
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
        || (configured.contains('\\') && cfg!(not(windows)))
    {
        return Err(outside());
    }
    let root =
        std::fs::canonicalize(root).map_err(|_| "the project folder cannot be read".to_string())?;
    let file = std::fs::canonicalize(root.join(relative))
        .map_err(|_| "the governance state file does not exist".to_string())?;
    if !file.starts_with(&root) || file == root {
        return Err(outside());
    }
    Ok(file)
}

/// Reads the state file, at most [`GOVERNANCE_MAX_BYTES`].
fn read_state_file(root: &Path, configured: &str) -> Result<String, String> {
    let path = resolve_state_file(root, configured)?;
    let meta = std::fs::metadata(&path)
        .map_err(|_| "the governance state file cannot be read".to_string())?;
    if !meta.is_file() {
        return Err("the governance state file is not a file".into());
    }
    if meta.len() > GOVERNANCE_MAX_BYTES {
        return Err("the governance state file is larger than 1 MiB".into());
    }
    let mut text = String::new();
    std::fs::File::open(&path)
        .and_then(|f| f.take(GOVERNANCE_MAX_BYTES + 1).read_to_string(&mut text))
        .map_err(|_| "the governance state file cannot be read as text".to_string())?;
    if text.len() as u64 > GOVERNANCE_MAX_BYTES {
        return Err("the governance state file is larger than 1 MiB".into());
    }
    Ok(text)
}

/// Text from the file, cut to [`MAX_TEXT`] characters.
fn short(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?;
    Some(text.chars().take(MAX_TEXT).collect())
}

/// The phases of the file: `phases` as an object of id to phase, or a list
/// of phases with `id`. Each with title, status, steps and owner decisions.
fn phases(file: &Value) -> Vec<Value> {
    let entries: Vec<(String, &Value)> = match file.get("phases") {
        Some(Value::Object(map)) => map.iter().map(|(id, p)| (id.clone(), p)).collect(),
        Some(Value::Array(list)) => list
            .iter()
            .filter_map(|p| short(p.get("id")).map(|id| (id, p)))
            .collect(),
        _ => Vec::new(),
    };
    entries
        .into_iter()
        .take(MAX_PHASES)
        .map(|(id, phase)| {
            let steps: Vec<Value> = match phase.get("steps") {
                Some(Value::Object(map)) => map
                    .iter()
                    .take(MAX_STEPS)
                    .map(|(step, status)| json!({ "id": step, "status": step_status(status) }))
                    .collect(),
                Some(Value::Array(list)) => list
                    .iter()
                    .take(MAX_STEPS)
                    .filter_map(|s| {
                        short(s.get("id"))
                            .map(|step| json!({ "id": step, "status": step_status(s) }))
                    })
                    .collect(),
                _ => Vec::new(),
            };
            let decisions = decision_ids(
                phase
                    .get("owner_decisions")
                    .or_else(|| phase.get("ownerDecisions")),
            );
            json!({
                "id": id.chars().take(MAX_TEXT).collect::<String>(),
                "title": short(phase.get("title")),
                "status": short(phase.get("status")),
                "steps": steps,
                "ownerDecisions": decisions,
            })
        })
        .collect()
}

fn step_status(step: &Value) -> Option<String> {
    match step {
        Value::String(_) => short(Some(step)),
        _ => short(step.get("status")),
    }
}

/// Owner-decision ids: a list of ids, or the keys of an object. A file
/// name or any other text is not an id and is left out.
fn decision_ids(value: Option<&Value>) -> Vec<String> {
    let ids: Vec<String> = match value {
        Some(Value::Array(list)) => list
            .iter()
            .filter_map(|d| match d {
                Value::String(id) => Some(id.clone()),
                other => other.get("id").and_then(Value::as_str).map(str::to_owned),
            })
            .collect(),
        Some(Value::Object(map)) => map.keys().cloned().collect(),
        _ => Vec::new(),
    };
    ids.into_iter()
        .filter(|id| id.len() <= 32 && is_id(id) && !id.contains('.'))
        .collect()
}

/// A warning for every Pink Gate field the file sets to something other
/// than [`pink_gate`]. The file's value is only named, never used.
fn pink_gate_warnings(file: &Value) -> Vec<String> {
    let Some(gate) = file.get("pink_gate").or_else(|| file.get("pinkGate")) else {
        return Vec::new();
    };
    let Some(gate) = gate.as_object() else {
        return vec!["the state file's pink_gate is not an object; Pink Gate stays PAUSED".into()];
    };
    let expected = pink_gate();
    let fields = [
        ("status", "status"),
        ("threshold", "threshold"),
        ("scoring_enabled", "scoringEnabled"),
        ("automatic_activation", "automaticActivation"),
        ("automatic_corrective_rounds", "automaticCorrectiveRounds"),
    ];
    let mut warnings = Vec::new();
    for (snake, camel) in fields {
        let Some((key, value)) = gate
            .get_key_value(snake)
            .or_else(|| gate.get_key_value(camel))
        else {
            continue;
        };
        if *value != expected[camel] {
            let shown: String = value.to_string().chars().take(40).collect();
            warnings.push(format!(
                "the state file sets pink_gate {key} to {shown}; ax reports {} and never reads the file's value as a switch",
                expected[camel]
            ));
        }
    }
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn pool() -> (tempfile::TempDir, sqlx::SqlitePool) {
        let dir = tempfile::tempdir().unwrap();
        let pool = ax_global_db::open_and_init(&dir.path().join("global.db"))
            .await
            .unwrap();
        (dir, pool)
    }

    async fn write(pool: &sqlx::SqlitePool, entry: AuditEntry) {
        ax_global_db::access::audit(
            pool,
            None,
            None,
            &entry.event,
            entry.subject_type,
            entry.details["project"].as_str().unwrap_or(""),
            &entry.details,
        )
        .await
        .unwrap();
    }

    fn project(ax_json: Option<Value>) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        if let Some(config) = ax_json {
            std::fs::write(dir.path().join("ax.json"), config.to_string()).unwrap();
        }
        dir
    }

    /// Plan decision 5 (AC03): `log` returns this project's admin rows only,
    /// never another project's and never a machine-level row; the subject
    /// filter and paging by id work through the tool's arguments.
    #[tokio::test]
    async fn admin_log_returns_only_this_projects_admin_rows() {
        let (_dir, pool) = pool().await;
        let set = json!({"action": "set", "values": {"orchestration.enabled": true}});
        write(
            &pool,
            write_entry("ax_settings", &set, None, "alpha").unwrap(),
        )
        .await;
        write(
            &pool,
            write_entry("ax_settings", &set, None, "beta").unwrap(),
        )
        .await;
        write(
            &pool,
            write_entry("ax_seeding", &json!({"action": "repair"}), None, "alpha").unwrap(),
        )
        .await;
        write(
            &pool,
            denied_entry("ax_learned_memory", &json!({"action": "train"}), "alpha").unwrap(),
        )
        .await;
        // A machine-level row (access) has no project.
        ax_global_db::access::audit(
            &pool,
            None,
            None,
            "client.created",
            "client",
            "c1",
            &json!({"scopes": ["context:read"]}),
        )
        .await
        .unwrap();

        let filter = log_filter("alpha", &json!({"action": "log"})).unwrap();
        let answer = log_with(&pool, &filter).await.unwrap();
        let events: Vec<&str> = answer["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["event"].as_str().unwrap())
            .collect();
        assert_eq!(
            events,
            ["learned_memory.denied", "seeding.repair", "settings.set"]
        );
        assert!(answer["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["details"]["project"] == "alpha"));
        assert_eq!(answer["next"], Value::Null);

        let beta = log_with(&pool, &log_filter("beta", &json!({})).unwrap())
            .await
            .unwrap();
        assert_eq!(beta["rows"].as_array().unwrap().len(), 1);

        let only_seeding = log_filter("alpha", &json!({"subjectType": "seeding"})).unwrap();
        let answer = log_with(&pool, &only_seeding).await.unwrap();
        assert_eq!(answer["rows"].as_array().unwrap().len(), 1);

        let page = log_filter("alpha", &json!({"limit": 2})).unwrap();
        let first = log_with(&pool, &page).await.unwrap();
        assert_eq!(first["rows"].as_array().unwrap().len(), 2);
        let next = first["next"].as_i64().expect("a next page");
        let rest = log_filter("alpha", &json!({"limit": 2, "before": next})).unwrap();
        let second = log_with(&pool, &rest).await.unwrap();
        assert_eq!(second["rows"][0]["event"], "settings.set");
        assert_eq!(second["next"], Value::Null);

        for bad in [
            json!({"limit": 0}),
            json!({"before": "x"}),
            json!({"subjectType": "Settings"}),
            json!({"event": "a b"}),
        ] {
            assert!(log_filter("alpha", &bad).is_err(), "{bad}");
        }
        assert!(action(&json!({"action": "purge"})).is_err());
        assert_eq!(action(&json!({})).unwrap(), "log");
    }

    /// Plan decision 5 (T14): a row names the action, the setting keys and
    /// ids, never a value, a free argument text or a dry run's content.
    #[test]
    fn admin_log_rows_hold_no_arguments() {
        let secret = "sk-secret-value";
        let settings = write_entry(
            "ax_settings",
            &json!({"action": "set", "values": {
                "memoryProviders.providers.learned": true,
                "trainer.command": secret,
                "bad key with spaces": secret,
            }}),
            None,
            "p",
        )
        .unwrap();
        assert_eq!(settings.event, "settings.set");
        assert_eq!(
            settings.details["keys"],
            json!(["memoryProviders.providers.learned", "trainer.command"])
        );
        let seeding = write_entry(
            "ax_seeding",
            &json!({"action": "apply", "content": secret, "path": secret}),
            None,
            "p",
        )
        .unwrap();
        assert_eq!(seeding.event, "seeding.apply");
        let learned = write_entry(
            "ax_learned_memory",
            &json!({"action": "resolve", "conflictId": "cfl_1", "resolution": secret}),
            None,
            "p",
        )
        .unwrap();
        assert_eq!(learned.details["conflict"], "cfl_1");
        let train = write_entry(
            "ax_learned_memory",
            &json!({"action": "train", "version": "ds_2", "hyperparameters": {"note": secret}}),
            Some(&json!({"job_id": "job_9", "log": secret})),
            "p",
        )
        .unwrap();
        assert_eq!(train.details["job"], "job_9");
        assert_eq!(train.details["dataset"], "ds_2");
        let odd = write_entry(
            "ax_learned_memory",
            &json!({"action": "train_cancel", "job": format!("{secret} and more text")}),
            None,
            "p",
        )
        .unwrap();
        assert!(odd.details.get("job").is_none());
        let denied = denied_entry("ax_seeding", &json!({"action": secret}), "p").unwrap();
        assert_eq!(denied.event, "seeding.denied");
        assert_eq!(denied.details["action"], "other");
        for entry in [settings, seeding, learned, train, odd, denied] {
            let text = entry.details.to_string();
            assert!(!text.contains(secret), "{text}");
            assert!(!text.contains("true"), "{text}");
            assert_eq!(entry.details["project"], "p");
        }
        // Not admin writes: reads, dry runs, other tools.
        assert!(write_entry("ax_settings", &json!({"action": "get"}), None, "p").is_none());
        assert!(write_entry(
            "ax_learned_memory",
            &json!({"action": "consolidate", "dryRun": true}),
            None,
            "p"
        )
        .is_none());
        assert!(
            write_entry("ax_learned_memory", &json!({"action": "status"}), None, "p").is_none()
        );
        assert!(write_entry("ax_remember", &json!({"action": "save"}), None, "p").is_none());
    }

    /// OD-40: `ax_answer` `backend` and `test` leave an `answer.*` row with
    /// the action and a known backend name only; its other actions leave
    /// none, and a refusal is `answer.denied`.
    #[test]
    fn answer_backend_and_test_rows_name_the_action_and_backend_only() {
        let secret = "sk-secret-value";
        let backend = write_entry(
            "ax_answer",
            &json!({"action": "backend", "backend": "codex", "question": secret}),
            Some(&json!({"chosen": "codex", "text": secret})),
            "p",
        )
        .unwrap();
        assert_eq!(backend.subject_type, ANSWER_SUBJECT);
        assert_eq!(backend.event, "answer.backend");
        assert_eq!(
            backend.details,
            json!({"project": "p", "action": "backend", "backend": "codex"})
        );
        let test = write_entry(
            "ax_answer",
            &json!({"action": "test", "backend": secret}),
            None,
            "p",
        )
        .unwrap();
        assert_eq!(test.event, "answer.test");
        assert!(test.details.get("backend").is_none(), "{}", test.details);
        for read in ["status", "start", "poll", "backends"] {
            assert!(
                write_entry("ax_answer", &json!({"action": read}), None, "p").is_none(),
                "{read}"
            );
        }
        let denied = denied_entry("ax_answer", &json!({"action": "backend"}), "p").unwrap();
        assert_eq!(denied.event, "answer.denied");
        assert_eq!(denied.details["action"], "backend");
        let odd = denied_entry("ax_answer", &json!({"action": secret}), "p").unwrap();
        assert_eq!(odd.details["action"], "other");
        for entry in [backend, test, denied, odd] {
            assert!(!entry.details.to_string().contains(secret));
        }
    }

    /// P14 decision 4 (T14): a `sweep` leaves one row with the action and
    /// its counts, never an argument, an id or a text of the answer; a dry
    /// run and `affected` (a read) leave none, and a refused `affected` is
    /// still named in a `denied` row by its known action only.
    #[test]
    fn sweep_writes_an_audit_row_with_counts_only() {
        let secret = "Invoices are issued monthly in euros.";
        assert!(LEARNED_MEMORY_AUDITED.contains(&"sweep"));
        assert!(!LEARNED_MEMORY_AUDITED.contains(&"affected"));
        let answer = json!({
            "dry_run": false,
            "project_key": "key_secret_project",
            "consolidate": {"run_id": "run_1", "invalidated": 3},
            "regeneration": {
                "reflections_invalidated": 2,
                "datasets_revoked": ["ds_a", "ds_b"]
            },
            "revoked_items_deleted": 4,
            "reflections_purged": 1,
            "adapters": {"revoked": ["adp_1"], "already_revoked": 5, "unreadable": 0},
            "records_purged": 6,
            "model": "deferred (OD-26)",
            "note": secret,
            "text": secret
        });
        let args =
            json!({"action": "sweep", "sourceId": "memory:m1", "version": "ds_a", "note": secret});
        let row = write_entry("ax_learned_memory", &args, Some(&answer), "p").unwrap();
        assert_eq!(row.event, "learned_memory.sweep");
        assert_eq!(
            row.details,
            json!({
                "project": "p",
                "action": "sweep",
                "counts": {
                    "records_invalidated": 3,
                    "reflections_invalidated": 2,
                    "datasets_revoked": 2,
                    "item_dirs_deleted": 4,
                    "reflections_purged": 1,
                    "adapters_revoked": 1,
                    "records_purged": 6
                }
            })
        );
        let text = row.details.to_string();
        for leaked in [
            secret,
            "ds_a",
            "adp_1",
            "memory:m1",
            "key_secret_project",
            "run_1",
        ] {
            assert!(!text.contains(leaked), "{leaked}: {text}");
        }
        // A sweep without a store answers no counts: zeros.
        let empty = write_entry(
            "ax_learned_memory",
            &json!({"action": "sweep"}),
            Some(&json!({"dry_run": false, "consolidate": null, "adapters": null})),
            "p",
        )
        .unwrap();
        assert!(empty.details["counts"]
            .as_object()
            .unwrap()
            .values()
            .all(|count| count == &json!(0)));
        // No row for a dry run or for `affected`.
        assert!(write_entry(
            "ax_learned_memory",
            &json!({"action": "sweep", "dryRun": true}),
            Some(&answer),
            "p"
        )
        .is_none());
        assert!(write_entry(
            "ax_learned_memory",
            &json!({"action": "affected", "sourceId": "memory:m1"}),
            None,
            "p"
        )
        .is_none());
        let denied = denied_entry(
            "ax_learned_memory",
            &json!({"action": "affected", "sourceId": secret}),
            "p",
        )
        .unwrap();
        assert_eq!(
            denied.details,
            json!({"project": "p", "action": "affected"})
        );
    }

    /// P13-C01 (SV-F01): a seeding dry run that wrote nothing has no row,
    /// and a row is never marked as a dry run: `apply` ignores `dryRun` and
    /// writes, so its row is an ordinary write.
    #[test]
    fn seeding_rows_never_log_a_dry_run() {
        for action in ["repair", "import", "remove_internal"] {
            let args = json!({"action": action, "dryRun": true});
            assert!(
                write_entry("ax_seeding", &args, None, "p").is_none(),
                "{action}"
            );
            let wrote = write_entry("ax_seeding", &json!({"action": action}), None, "p").unwrap();
            assert_eq!(wrote.event, format!("seeding.{action}"));
        }
        let apply = write_entry(
            "ax_seeding",
            &json!({"action": "apply", "dryRun": true}),
            None,
            "p",
        )
        .unwrap();
        assert_eq!(apply.event, "seeding.apply");
        assert!(apply.details.get("dryRun").is_none(), "{}", apply.details);
    }

    /// Plan decision 6 (ADR-010): without `governance.stateFile` the view is
    /// a `disabled` state with its reason, not an error; Pink Gate is still
    /// reported PAUSED.
    #[test]
    fn governance_disabled_without_state_file() {
        for config in [None, Some(json!({})), Some(json!({"governance": {}}))] {
            let dir = project(config);
            let answer = governance(dir.path());
            assert_eq!(answer["state"], "disabled");
            assert!(answer["reason"].as_str().unwrap().contains("ADR-010"));
            assert_eq!(answer["pinkGate"], pink_gate());
            assert_eq!(answer["phases"], json!([]));
        }
    }

    /// Plan decision 6: an absolute path, `..`, or a link out of the project
    /// is refused; so is a file over 1 MiB. Nothing outside is read.
    #[test]
    fn governance_path_must_stay_inside_the_project() {
        let outside = tempfile::tempdir().unwrap();
        let secret = outside.path().join("state.json");
        std::fs::write(&secret, r#"{"phases":{"X":{"title":"outside"}}}"#).unwrap();
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut refused = vec![
            secret.display().to_string(),
            "../state.json".to_string(),
            "docs/../../state.json".to_string(),
        ];
        let dir = project(None);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&secret, dir.path().join("link.json")).unwrap();
            refused.push("link.json".into());
        }
        for path in refused {
            std::fs::write(
                dir.path().join("ax.json"),
                json!({"governance": {"stateFile": path}}).to_string(),
            )
            .unwrap();
            let answer = governance(dir.path());
            assert_eq!(answer["state"], "invalid", "{path}");
            assert_eq!(answer["phases"], json!([]), "{path}");
            assert!(!answer.to_string().contains("outside\""), "{path}");
        }
        std::fs::write(
            dir.path().join("big.json"),
            vec![b' '; GOVERNANCE_MAX_BYTES as usize + 1],
        )
        .unwrap();
        std::fs::write(
            dir.path().join("ax.json"),
            json!({"governance": {"stateFile": "big.json"}}).to_string(),
        )
        .unwrap();
        let answer = governance(dir.path());
        assert_eq!(answer["state"], "invalid");
        assert!(answer["reason"].as_str().unwrap().contains("1 MiB"));
        // A file inside the project is read.
        std::fs::create_dir_all(dir.path().join("gov")).unwrap();
        std::fs::write(
            dir.path().join("gov/state.json"),
            json!({"phases": {"P01": {"title": "One", "status": "VERIFIED", "steps": {"A": "VERIFIED"}, "owner_decisions": ["OD-01"]}}, "owner_decisions": "OWNER-DECISIONS.md"}).to_string(),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("ax.json"),
            json!({"governance": {"stateFile": "./gov/state.json"}}).to_string(),
        )
        .unwrap();
        let answer = governance(dir.path());
        assert_eq!(answer["state"], "enabled");
        assert_eq!(answer["phases"][0]["id"], "P01");
        assert_eq!(
            answer["phases"][0]["steps"][0],
            json!({"id": "A", "status": "VERIFIED"})
        );
        assert_eq!(answer["ownerDecisions"], json!(["OD-01"]));
    }

    /// Plan decision 6 (AC06): Pink Gate comes from code. Whatever the file
    /// says, the answer is PAUSED with no threshold and nothing automatic.
    #[test]
    fn governance_reports_pink_gate_paused_whatever_the_file_says() {
        let dir = project(Some(json!({"governance": {"stateFile": "state.json"}})));
        for gate in [
            json!({"status": "PAUSED", "threshold": null, "scoring_enabled": false}),
            json!({"status": "ACTIVE", "threshold": 0.9, "scoring_enabled": true, "automatic_activation": true, "automatic_corrective_rounds": true}),
            json!({"status": "OPEN"}),
            json!("ACTIVE"),
        ] {
            std::fs::write(
                dir.path().join("state.json"),
                json!({"pink_gate": gate, "phases": {}}).to_string(),
            )
            .unwrap();
            let answer = governance(dir.path());
            assert_eq!(answer["state"], "enabled", "{gate}");
            assert_eq!(answer["pinkGate"], pink_gate(), "{gate}");
            assert_eq!(answer["pinkGate"]["status"], PINK_GATE_STATUS);
        }
        assert_eq!(
            pink_gate(),
            json!({"status": "PAUSED", "threshold": null, "scoringEnabled": false, "automaticActivation": false, "automaticCorrectiveRounds": false})
        );
    }

    /// Plan decision 6: a file whose Pink Gate is not the paused constant
    /// gets one warning per differing field; a paused file gets none.
    #[test]
    fn governance_warns_on_a_non_paused_file() {
        let dir = project(Some(json!({"governance": {"stateFile": "state.json"}})));
        std::fs::write(
            dir.path().join("state.json"),
            json!({"pink_gate": {"status": "PAUSED", "threshold": null, "scoring_enabled": false, "automatic_activation": false, "automatic_corrective_rounds": false, "evidence_collection": true}}).to_string(),
        )
        .unwrap();
        assert_eq!(governance(dir.path())["warnings"], json!([]));
        std::fs::write(
            dir.path().join("state.json"),
            json!({"pinkGate": {"status": "ACTIVE", "scoringEnabled": true}}).to_string(),
        )
        .unwrap();
        let answer = governance(dir.path());
        let warnings: Vec<&str> = answer["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(warnings[0].contains("status") && warnings[0].contains("\"PAUSED\""));
        assert!(warnings[1].contains("scoringEnabled"));
        assert_eq!(answer["pinkGate"]["status"], "PAUSED");
    }

    /// The definition lists the registry's actions and is the admin tier's
    /// own (not a remote-only tool): `ax_admin` has no local schema.
    #[test]
    fn the_definition_follows_the_registry() {
        let definition = definition();
        assert_eq!(definition["name"], TOOL);
        let c = capability::get(TOOL).expect("registered");
        assert_eq!(c.remote, capability::RemoteTier::Admin);
        assert!(!c.cli.tool);
        let names: Vec<&str> = c.actions.iter().map(|a| a.name).collect();
        assert_eq!(
            definition["inputSchema"]["properties"]["action"]["enum"],
            json!(names)
        );
        assert!(crate::tools::ToolHandler::tool_definitions(&[TOOL]).is_empty());
    }
}

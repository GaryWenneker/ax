//! `ax_orchestration` on the remote server: agents, schedules, workflows,
//! runs, events, vendors and workers of the project of the connection.
//!
//! Every action calls `ax-orchestrator`; nothing is decided here. The actions
//! record runs; the orchestration service that this server hosts (see
//! `orchestration_host`) executes them. Admin grant only.

use std::path::Path;

use ax_orchestrator::gate::{Identity, Operation};
use ax_orchestrator::runs::{self, NewRun};
use ax_orchestrator::{
    describe, events, schedule, vendor, workflow, Access, ConfigFiles, Expect, ModuleSource,
    ModuleStatus, Registry,
};
use serde_json::{json, Value};

const ACTIONS: &[&str] = &[
    "agents",
    "agent",
    "agentSave",
    "agentEnable",
    "agentDisable",
    "agentHistory",
    "agentMigrate",
    "schedules",
    "scheduleSave",
    "schedulePause",
    "scheduleResume",
    "scheduleTrigger",
    "scheduleNext",
    "runs",
    "run",
    "runSnapshot",
    "runReplay",
    "runStart",
    "runCancel",
    "runApprove",
    "runRetry",
    "killSwitch",
    "limits",
    "workflows",
    "workflowSave",
    "workflowRuns",
    "workflowRun",
    "workflowStart",
    "workflowApprove",
    "workflowCancel",
    "events",
    "vendors",
    "workers",
    "overview",
    "health",
    "schedulePreview",
    "workflowValidate",
    "limitsSet",
    "templates",
    "templateInstall",
    "module",
    "scheduleDelete",
    "workflowDelete",
    "audit",
    "agentPreview",
    "agentValidate",
    "contextOptions",
    "agentClone",
    "agentRestore",
    "scheduleDuplicate",
    "scheduleShow",
    "scheduleUpcoming",
    "scheduleHistory",
    "event",
    "eventTypes",
    "eventEmit",
    "workflowShow",
    "workflowHistory",
    "workflowRestore",
    "workflowRetry",
    "workflowReject",
    "workflowTemplates",
    "workflowTemplateInstall",
];

pub fn definition() -> Value {
    let mut definition = json!({
        "name": "ax_orchestration",
        "description": "Remote MCP only. Agents, schedules, workflows, runs, events, vendors and workers of this project. Read actions: module (whether the optional module is on, and its settings; opens no database), overview (counts and readiness; running, queued, waitingForApproval and blocked are SQL counts over every run, the failures, success rate and cost count the latest 200; health holds the health model), health (the one health model, as `ax worker health --json` gives it: ready and blockers; module; service from the live lease (state running, expired or none, owner, host, fencing, heartbeatAgeMs); components: the heartbeats the lease holder reported per component (scheduler, workers, ...) with ageMs and consecutiveFailures; runtimes: the cached runtime detection; database: schemaVersion, expectedVersion, busyErrors since this process started, walBytes, incident (the last integrity incident); runs: queueDepth, queued, retrying, pending, active, waitingForApproval and blocked as SQL counts; killSwitch; with the module off only the module is read), agentPreview (id, body or item {frontmatter, body} as ax_policy_manage saves it; vendor?, prompt?: the merged agent with the layers that set each field, the context a run would get, each control with whether the vendor enforces it, the cost bound (cost.cap: post-hoc when the agent sets budget.maxCostUsd), unenforced (what the runtime does not enforce while the agent runs, with cost cap (post-hoc)) and what keeps a run from starting), agentValidate (body or item: the checks of a save, nothing stored), contextOptions (the rules, skills, specs, plans and memory tags an agent can select), vendors (the matrix, detection, and readiness per vendor: installed, runtime, runnable, the matrix state; authentication is not checked), audit (the audit trail, newest first), agents, agent, agentHistory, schedules (each with lastFire {at, outcome, reason, runId, notFiring}: the last fire attempt since the schedule was last changed or resumed, started (the reason says when the run waits for approval), skipped, refused (also a run stopped by the period limits: over budget), rate_limited, cooldown, missed or expired (a debounced fire that came due more than maxAgeSecs after its quiet period ended); notFiring is set for a refused one only: \"Not firing: <reason> — <what to do>\", the sentence the admin shows; and description: the trigger, overlap and missed policies and clock changes in words), scheduleShow (id: one schedule with its lastFire and description), scheduleUpcoming (from?, to?: milliseconds, default now to 7 days later; ids?: the fire times of every enabled cron, interval and once schedule in the window, ordered, at most 500 (capped says when more fall in it); each with scheduleId, agent, workflow (set instead of agent, which is then empty, when the schedule starts a workflow), at, atUtc, local (on the schedule's clock with offset and zone), dstShift (its offset differs from the schedule's previous entry), trigger, overlap and missed in words; unplanned: [{scheduleId, error}] names each enabled schedule whose fire times cannot be worked out, the others still listed), scheduleNext (id, count?: 1 to 100, default 10; times, entries with at, atUtc, local and overdue, and overdue, how many entries are overdue: a stored time that passed without a fire and that the missed policy still fires on the scheduler's next pass once it runs, or for a paused once when it is resumed; for an active schedule from the stored next fire time, for a paused one from now), scheduleHistory (id, limit?: {id, runs, workflowRuns, lastFire}: the schedule's agent runs and the workflow runs it started, each newest first and read by the schedule's id, and its lastFire), schedulePreview (body: the checks of a save, its target included (the workflow exists and needs no input without a default, or the agent exists), and the next 60 fire times, nothing stored), runs (filtered by the server, newest first, a page of limit runs: id?: agent; state?; trigger?: manual, schedule, event, replay, workflow, ...; vendor?; from? and to?: the creation time, milliseconds, from inclusive and to exclusive; query?: text found in the run id, the agent or the reason, whatever its case; event?: the event that started them; correlation?; cursor?: the nextCursor of the previous page; answers runs and nextCursor, null on the last page), run (the run with agentVersion (its agent's revision), vendor (runtime), model, triggerKind and triggerRef, costUsd with costKind; events; blockingReason: what keeps it from going on (a blocked run's reason, and the reason of a run that waits for approval, went over a budget or was skipped), else null; snapshot: {hash, manifestId} or null; logs: the lines after afterSeq, at most limit when limit is given, with logsMore), runSnapshot (the sealed context manifest of a run), workflows, workflowShow (id: the stored workflow with its version, unknownKeys (keys of the stored body ax does not know, left out) and problems (what workflowValidate finds in it now)), workflowHistory (id: its revisions, oldest first), workflowValidate (body: {valid, order, problems}: every problem at once, each {node?, edge? {from, to}, field, message}: references, required settings and bounds, connectivity, cycles, mappings and guards, unknown keys with their path, and for each agent node whether its agent exists, is enabled and approved, its runtime is ready here, its grants are present, and the node does not widen its limits; nothing stored), workflowRuns, workflowRun (id: the run with workflow, the definition it was started with, nodes and layout included), workflowTemplates (the built-in workflows, each with the agents it runs and the schedules it installs), events (type?, outcome?, correlation?, fromRun?, limit: filtered by the server; correlation and fromRun take an id or its first 8 or more characters, a shorter value is refused; newest first; each with sourceLabel, outcomeCounts per outcome and outcomeSummary), event (id: the event with its redacted payload and rows: one per schedule outcome (scheduleId, agent, workflow (set instead of agent, which is then null, when the schedule starts a workflow: runId is then a workflow run id), outcome, reason, runId) and one per listening schedule without one (paused, waiting, not_matched)), eventTypes (the event types ax records, with their source, and the custom.* rule), workers, limits (the orchestration limits of the budget settings (SPEC-11 U3): limits, each with scope (project, agent, schedule, workflow, vendor or installation), target (the agent, schedule, workflow or vendor id), period (day, week (ISO) or month (calendar), in UTC), maxRuns, maxCostUsd, perRunDefaultUsd and source (ax.json, config.json, or a setting of before 11-B not yet migrated); every limit that applies to a run binds it and the narrowest refusing one is named; source (settings, none or unreadable), raw, error and errors [{file, raw, error}] when something cannot be read (every run then needs approval); usage: each limit with scope, target, period, periodStart, periodEnd, kind (hard: checked before the run with a reservation; estimate: checked after the run), used and remaining; and agents: the cost per agent over every attempt, unknown cost in words; the limits of before 11-B are moved into the settings once while the module is on), templates. Change actions: templateInstall (newId: install under this id), limitsSet (body: one scoped limit {scope, target?, period, maxRuns?, maxCostUsd?, perRunDefaultUsd?: what a run reserves under it when its agent sets no budget.maxCostUsd}, stored in place of the limit with the same scope, target and period (installation limits in ~/.ax/config.json, the others in the project's ax.json); {scope, target?, period, remove: true} removes one; {scope, clear: true} removes every limit of the scope and entries that cannot be read; a body without scope (maxRunsPerDay, maxCostPerDayUsd, maxCostPerMonthUsd or its old name maxCostPer30DaysUsd, perRunDefaultUsd) replaces the project's day and month limits; answers with the limits report), agentSave, agentClone (id, newId: a new, disabled copy), agentRestore (id, version, basedOn: an earlier version as a new revision), agentEnable, agentDisable, scheduleSave, scheduleDuplicate (id, newId: a copy with every other field, stored paused; refused with exists when newId is taken), scheduleDelete, schedulePause, scheduleResume, scheduleTrigger (requestId?: a repeated request is the first run), runStart (vendor: run with this vendor; acceptUnenforced: run although the runtime does not enforce a restriction, operator only and audited), runCancel, runApprove, runReplay (id, mode?: original (default, the agent as that run got it) or latest (as it is now), vendor?: another runtime where its matrix cell nonInteractiveExecution is supported, acceptUnenforced?: replay although the runtime does not enforce a restriction, operator only and audited, which also passes the variables the agent holds env: grants for; a new run with trigger replay and replayOf, without push or deployment permission whatever was accepted; without acceptUnenforced it uses none of the agent's grants; the run start gate applies and it is audited as run.replay; a run without a snapshot is refused), runRetry (approve and retry check the budget again: past a limit the run becomes budget_exceeded; with nothing to reserve under a cost limit they are refused), killSwitch, workflowSave (refused with every problem workflowValidate finds; a body may hold layout: {nodeId: {x, y}}, which the engine ignores; id?: the stored workflow an edit starts from, a body with another id is refused), workflowRestore (id, version, basedOn?: an earlier revision as a new version, checked as a save), workflowTemplateInstall (id, newId?: a template as a new workflow, with the template's schedules stored paused and renamed after newId; refused with exists when the workflow or a schedule id is taken, and refused while an agent it runs does not exist), workflowDelete (refused while a run of the workflow is active or a schedule starts it), workflowStart (id, input?: the text of {{input}} (prompt is its older name), inputs?: values of the declared inputs, checked at start), workflowApprove (id, node: an approval node that waits, or an agent node whose run waits for run approval, whose run is then approved), workflowReject (id, node, reason?: such a node fails with the reason; the waiting run of an agent node is cancelled), workflowRetry (id, node: a new attempt of a failed, blocked or cancelled node; its skipped dependants and the workflow run go on), workflowCancel, eventEmit (type, payload?, source?, key?: record a custom.<name> event from outside ax, as `ax event emit`; run.*, git.*, spec.*, plan.* and memory.* are reserved for ax and refused, and any other type is refused because no trigger can listen to it; source is 1 to 64 of A-Z, a-z, 0-9 and . _ : @ / - and is shown as external: <source>; a repeated key is the first event, and a key never matches an event ax records itself). agentSave, scheduleSave and workflowSave take create (refused with exists when the id is taken) or basedOn (the stored version the change starts from; refused with conflict when another version is stored); a save of a stored definition that names neither is refused with conflict. The server records runs and its orchestration service executes them; workers reports whether that service runs. While the module is off (Settings > Optional modules), only reading and stopping are allowed, and only on data that is stored already.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ACTIONS },
                "id": { "type": "string", "description": "Agent, schedule, run, workflow or workflow run id" },
                "node": { "type": "string", "description": "Workflow node id, for workflowApprove, workflowReject and workflowRetry" },
                "body": { "type": "object", "description": "Definition for agentSave, scheduleSave, workflowSave" },
                "prompt": { "type": "string" },
                "state": { "type": "string", "description": "on or off, for killSwitch; runs: only runs in this state" },
                "limit": { "type": "integer", "minimum": 1, "maximum": 500, "description": "How many entries a list returns (default 50); run: at most this many log lines" },
                "resolved": { "type": "boolean" },
                "vendor": { "type": "string" },
                "create": { "type": "boolean", "description": "agentSave, scheduleSave, workflowSave: create only; a taken id is refused with exists" },
                "basedOn": { "type": "integer", "minimum": 1, "description": "agentSave, scheduleSave, workflowSave: the stored version this change starts from; another stored version is refused with conflict" },
                "afterSeq": { "type": "integer", "minimum": 0, "description": "run: return only the log lines after this sequence number" },
                "newId": { "type": "string", "description": "agentClone, templateInstall: the id of the new agent; scheduleDuplicate: the id of the copy; workflowTemplateInstall: the id of the new workflow" },
                "version": { "type": "integer", "minimum": 1, "description": "agentRestore, workflowRestore: the version to write again" },
                "acceptUnenforced": { "type": "boolean", "description": "runStart, runReplay: run although the runtime does not enforce a restriction (operator only); a replay still gets no push or deployment permission" },
                "requestId": { "type": "string", "maxLength": 128, "description": "scheduleTrigger: the caller's key for this request; the same key again returns the first run. Without it, triggers within 2 seconds are one run" },
                "from": { "type": "integer", "description": "scheduleUpcoming: the start of the window, milliseconds since the epoch (default now; 0 to the year 9999); runs: created at or after, milliseconds since the epoch" },
                "to": { "type": "integer", "description": "scheduleUpcoming: the end of the window, milliseconds since the epoch (default from + 7 days; at most 366 days; 0 to the year 9999); runs: created before, milliseconds since the epoch" },
                "ids": { "type": "array", "items": { "type": "string" }, "description": "scheduleUpcoming: only these schedules" },
                "count": { "type": "integer", "minimum": 1, "maximum": 100, "description": "scheduleNext: how many fire times (default 10)" },
                "type": { "type": "string", "description": "events: only this event type; eventEmit: the type to record (custom.<name>)" },
                "outcome": { "type": "string", "description": "events: only events with this outcome for a schedule (started, skipped, pending, debounced, cooldown, rate_limited, expired, refused, ...)" },
                "correlation": { "type": "string", "description": "events, runs: only this correlation id" },
                "fromRun": { "type": "string", "description": "events: only events caused by this run" },
                "event": { "type": "string", "description": "runs: only runs this event started" },
                "payload": { "description": "eventEmit: the event's JSON payload (default {}); schedules can filter on its fields" },
                "input": { "type": "string", "description": "workflowStart: the text of {{input}} in the workflow's prompts (prompt is its older name)" },
                "inputs": { "type": "object", "description": "workflowStart: values of the workflow's declared inputs; a missing required input or a wrong type refuses the start" },
                "reason": { "type": "string", "maxLength": 2000, "description": "workflowReject: why the approval is rejected; the node's message" },
                "source": { "type": "string", "description": "eventEmit: who sends it (default mcp): 1 to 64 of A-Z, a-z, 0-9 and . _ : @ / -; shown as external: <source>" },
                "key": { "type": "string", "description": "eventEmit: a second event with this key is the first one; it never matches an event ax records itself" }
            },
            "required": ["action"],
            "additionalProperties": false
        }
    });
    // The arguments of slice 11-D, added here: one json! of the whole
    // schema reaches the macro recursion limit.
    let properties = &mut definition["inputSchema"]["properties"];
    properties["trigger"] = json!({ "type": "string", "description": "runs: only runs with this trigger kind (manual, schedule, event, replay, workflow, ...)" });
    properties["query"] = json!({ "type": "string", "description": "runs: only runs whose id, agent or reason holds this text, whatever its case" });
    properties["cursor"] =
        json!({ "type": "string", "description": "runs: the nextCursor of the previous page" });
    properties["offset"] = json!({ "type": "number", "description": "runs: a window of the list, skipping this many runs; the answer then carries total, the number of runs that match" });
    properties["mode"] = json!({ "type": "string", "enum": ["original", "latest"], "description": "runReplay: original (default) replays the agent as that run got it; latest as it is now" });
    definition
}

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn text<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("{key} is required"))
}

fn value(item: &impl serde::Serialize) -> Result<Value, String> {
    serde_json::to_value(item).map_err(err)
}

/// An optional whole-number argument.
fn whole(args: &Value, key: &str) -> Result<Option<i64>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_i64()
            .map(Some)
            .ok_or_else(|| format!("{key} is a whole number")),
    }
}

/// An optional string argument; an empty string is no filter.
fn optional_text(args: &Value, key: &str) -> Result<Option<String>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if text.is_empty() => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(format!("{key} is a string")),
    }
}

/// The refusal of a save that names neither `create` nor `basedOn` while the
/// definition is stored. Over remote MCP several people change the same
/// definitions; a save that names no version would overwrite a change its
/// sender never read.
fn needs_base(kind: &str, id: &str, version: i64) -> String {
    format!(
        "conflict: {kind} {id} is stored at version {version}; a save of a stored {kind} names \
         the version it starts from (basedOn). Reload it, compare and send basedOn"
    )
}

/// What a save expects to find stored: `create` or `basedOn` (SPEC-07 U4).
fn expect(args: &Value) -> Result<Expect, String> {
    let create = match args.get("create") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(create)) => *create,
        Some(_) => return Err("create is true or false".into()),
    };
    let based_on = match args.get("basedOn") {
        None | Some(Value::Null) => None,
        Some(value) => Some(
            value
                .as_i64()
                .filter(|version| *version >= 1)
                .ok_or("basedOn is a stored version: a whole number of 1 or more")?,
        ),
    };
    match (create, based_on) {
        (true, Some(_)) => Err("create and basedOn cannot be used together: create makes a new id, basedOn changes a stored one".into()),
        (true, None) => Ok(Expect::New),
        (false, Some(version)) => Ok(Expect::Version(version)),
        (false, None) => Ok(Expect::Any),
    }
}

/// The registry's answer to an agent save, in the words of the other saves:
/// a taken id is `exists`, a changed version is `conflict`.
fn agent_save_error(id: &str, error: ax_orchestrator::Error) -> String {
    match error {
        ax_orchestrator::Error::AlreadyExists { .. } => {
            format!("exists: {error}; choose another id")
        }
        ax_orchestrator::Error::Conflict { current, based_on } => ax_orchestrator::Error::Changed {
            kind: "agent".into(),
            id: id.into(),
            current,
            based_on,
        }
        .to_string(),
        other => other.to_string(),
    }
}

async fn open(
    root: &Path,
    module: &ModuleStatus,
    access: Access,
) -> Result<(Registry, sqlx::SqlitePool, Option<String>), String> {
    let global_path = ax_global_db::global_db_path().map_err(err)?;
    let global = ax_global_db::open_and_init(&global_path)
        .await
        .map_err(err)?;
    let database = ax_db::Database::open(&root.join(".ax").join("ax.db"))
        .await
        .map_err(err)?;
    let project = database.pool().clone();
    let warning = crate::orchestration_host::refresh_policy_agents(&project, root).await;
    let definitions = crate::orchestration_host::policy_definitions(&project, root);
    // Off, a read takes the stored data as it is (AOO-02-04, review 12
    // RD-1): a store this build's schema reads is held, one an older ax
    // wrote is read through a private copy, and nothing in either is created
    // or upgraded. Stopping work changes the store, as it did before.
    let (global, pool) = if module.enabled || access == Access::Shutdown {
        (global, project)
    } else {
        (
            ax_orchestrator::stored_view(&global).await.map_err(err)?,
            ax_orchestrator::stored_view(&project).await.map_err(err)?,
        )
    };
    let registry = Registry::new(global, Some(pool.clone()))
        .with_module(module_source(root))
        .with_definitions(definitions);
    Ok((registry, pool, warning))
}

/// The machine config and the project's `ax.json`, read again for every check.
fn module_source(root: &Path) -> std::sync::Arc<dyn ModuleSource> {
    ConfigFiles::new(ax_utils::paths::home_dir().as_deref(), Some(root)).shared()
}

/// One schedule in words, with its last fire attempt (SPEC-09 C7): the time
/// on the schedule's clock with its offset and zone, as `ax schedule show`
/// prints it, and for a refused fire the `Not firing: …` sentence (U7).
fn schedule_text(described: &describe::Described<'_>) -> String {
    let record = described.record;
    // The planned next fire, as `ax schedule show` prints it (review 09
    // round 12); one that cannot be worked out is said, never "finished"
    // (round 13).
    let state = if described.finished() {
        "finished: no fire time left".to_string()
    } else {
        format!(
            "{}; next fire {}",
            if record.enabled { "active" } else { "paused" },
            described.next_fire_line()
        )
    };
    match &record.last_fire {
        None => format!("{} is {state}; it has not fired yet", record.schedule.id),
        Some(fire) => {
            let mut text = format!(
                "{} is {state}; last fire at {}: {}",
                record.schedule.id,
                describe::wall_time(fire.at, &record.schedule.timezone),
                fire.outcome
            );
            if !fire.reason.is_empty() {
                text.push_str(&format!(" ({})", fire.reason));
            }
            if let Some(sentence) = &fire.not_firing {
                text.push_str(&format!(". {sentence}"));
            }
            text
        }
    }
}

/// One row of the call-site table (SPEC-12 V9): an action, its module
/// access and gate operation, and the one service function it calls.
#[derive(Debug, Clone, Copy)]
pub struct CallSite {
    pub action: &'static str,
    /// The module access and the gate operation. Where the `state` argument
    /// decides them, the entry for that state; else the entry with no state.
    pub gates: &'static [(Option<&'static str>, Access, Operation)],
    /// The one service function the action calls, as `module::function` of
    /// `ax-orchestrator` or of this crate's host modules; `a | b` where the
    /// action takes one of two paths. Pure parsing, checks and formatting
    /// are not counted (`evidence/12/call-sites.md`).
    pub service: &'static str,
}

/// Every action with its access, gate operation and service function. An
/// action without a row is refused, never gated as a read (SPEC-12 V9).
pub const CALL_SITES: &[CallSite] = &[
    CallSite {
        action: "module",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "ModuleSource::status",
    },
    CallSite {
        action: "overview",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "health::overview",
    },
    CallSite {
        action: "health",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "health::read",
    },
    CallSite {
        action: "agents",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "runs::agent_activity",
    },
    CallSite {
        action: "agent",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "runs::agent_detail",
    },
    CallSite {
        action: "agentHistory",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "Registry::history",
    },
    CallSite {
        action: "agentPreview",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "agent_editor::preview",
    },
    CallSite {
        action: "agentValidate",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "agent_editor::check_save | orchestration_host::check_policy_item",
    },
    CallSite {
        action: "contextOptions",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "agent_editor::context_options",
    },
    CallSite {
        action: "agentSave",
        gates: &[(None, Access::Author, Operation::ChangeAgent)],
        service: "Registry::save_expected",
    },
    CallSite {
        action: "agentClone",
        gates: &[(None, Access::Author, Operation::ChangeAgent)],
        service: "Registry::clone_agent",
    },
    CallSite {
        action: "agentRestore",
        gates: &[(None, Access::Author, Operation::ChangeAgent)],
        service: "Registry::restore_based_on",
    },
    CallSite {
        action: "agentEnable",
        gates: &[(None, Access::Author, Operation::EnableAgent)],
        service: "Registry::set_enabled_audited",
    },
    CallSite {
        action: "agentDisable",
        gates: &[(None, Access::Shutdown, Operation::DisableAgent)],
        service: "Registry::set_enabled_audited",
    },
    CallSite {
        action: "templates",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "templates::templates",
    },
    CallSite {
        action: "templateInstall",
        gates: &[(None, Access::Author, Operation::ChangeAgent)],
        service: "templates::install",
    },
    CallSite {
        action: "schedules",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "schedule::list",
    },
    CallSite {
        action: "scheduleShow",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "schedule::get",
    },
    CallSite {
        action: "scheduleUpcoming",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "schedule::list",
    },
    CallSite {
        action: "scheduleNext",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "schedule::get",
    },
    CallSite {
        action: "scheduleHistory",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "schedule::history",
    },
    CallSite {
        action: "schedulePreview",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "schedule::check_preview",
    },
    CallSite {
        action: "scheduleSave",
        gates: &[(None, Access::Author, Operation::ChangeSchedule)],
        service: "schedule::save_as",
    },
    CallSite {
        action: "scheduleDuplicate",
        gates: &[(None, Access::Author, Operation::ChangeSchedule)],
        service: "schedule::duplicate",
    },
    CallSite {
        action: "schedulePause",
        gates: &[(None, Access::Shutdown, Operation::ChangeSchedule)],
        service: "schedule::set_enabled",
    },
    CallSite {
        action: "scheduleResume",
        gates: &[(None, Access::Author, Operation::ChangeSchedule)],
        service: "schedule::set_enabled",
    },
    CallSite {
        action: "scheduleDelete",
        gates: &[(None, Access::Author, Operation::ChangeSchedule)],
        service: "schedule::delete",
    },
    CallSite {
        action: "scheduleTrigger",
        gates: &[(None, Access::Execute, Operation::StartRun)],
        service: "schedule::trigger_fired",
    },
    CallSite {
        action: "runs",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "runs::list_runs_page",
    },
    CallSite {
        action: "run",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "runs::run_with_logs",
    },
    CallSite {
        action: "runSnapshot",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "runs::snapshot",
    },
    CallSite {
        action: "runStart",
        gates: &[(None, Access::Execute, Operation::StartRun)],
        service: "exec::start",
    },
    CallSite {
        action: "runReplay",
        gates: &[(None, Access::Execute, Operation::StartRun)],
        service: "exec::start",
    },
    CallSite {
        action: "runRetry",
        gates: &[(None, Access::Execute, Operation::StartRun)],
        service: "runs::retry_run",
    },
    CallSite {
        action: "runApprove",
        gates: &[(None, Access::Execute, Operation::Approve)],
        service: "runs::approve_run",
    },
    CallSite {
        action: "runCancel",
        gates: &[(None, Access::Shutdown, Operation::Cancel)],
        service: "runs::cancel",
    },
    CallSite {
        action: "audit",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "runs::audit_trail",
    },
    CallSite {
        action: "limits",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "runs::limits_report",
    },
    CallSite {
        action: "limitsSet",
        gates: &[(None, Access::Author, Operation::SetBudget)],
        service: "runs::limits_report",
    },
    CallSite {
        action: "workflows",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "workflow::list",
    },
    CallSite {
        action: "workflowShow",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "workflow::show",
    },
    CallSite {
        action: "workflowHistory",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "workflow::revisions",
    },
    CallSite {
        action: "workflowValidate",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "workflow::check",
    },
    CallSite {
        action: "workflowTemplates",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "workflow::templates",
    },
    CallSite {
        action: "workflowRuns",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "workflow::history",
    },
    CallSite {
        action: "workflowRun",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "workflow::status_with_definition",
    },
    CallSite {
        action: "workflowSave",
        gates: &[(None, Access::Author, Operation::ChangeWorkflow)],
        service: "workflow::save_value",
    },
    CallSite {
        action: "workflowRestore",
        gates: &[(None, Access::Author, Operation::ChangeWorkflow)],
        service: "workflow::restore",
    },
    CallSite {
        action: "workflowTemplateInstall",
        gates: &[(None, Access::Author, Operation::ChangeWorkflow)],
        service: "workflow::install_template",
    },
    CallSite {
        action: "workflowDelete",
        gates: &[(None, Access::Author, Operation::ChangeWorkflow)],
        service: "workflow::delete",
    },
    CallSite {
        action: "workflowStart",
        gates: &[(None, Access::Execute, Operation::StartRun)],
        service: "workflow::start_with",
    },
    CallSite {
        action: "workflowRetry",
        gates: &[(None, Access::Execute, Operation::StartRun)],
        service: "workflow::retry_node",
    },
    CallSite {
        action: "workflowApprove",
        gates: &[(None, Access::Execute, Operation::Approve)],
        service: "workflow::approve_node",
    },
    CallSite {
        action: "workflowReject",
        gates: &[(None, Access::Execute, Operation::Approve)],
        service: "workflow::reject_node",
    },
    CallSite {
        action: "workflowCancel",
        gates: &[(None, Access::Shutdown, Operation::Cancel)],
        service: "workflow::cancel",
    },
    CallSite {
        action: "events",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "events::query",
    },
    CallSite {
        action: "event",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "events::detail",
    },
    CallSite {
        action: "eventTypes",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "events::types",
    },
    // Remote callers are the owner, a project admin or a client key: only
    // the first two may emit, as only they may do operator actions.
    CallSite {
        action: "eventEmit",
        gates: &[(None, Access::Execute, Operation::EmitEvent)],
        service: "events::emit_external",
    },
    CallSite {
        action: "vendors",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "agent_editor::vendor_readiness",
    },
    CallSite {
        action: "workers",
        gates: &[(None, Access::Read, Operation::Read)],
        service: "service::workers",
    },
    // A dry run only reads; the gate operation stays a change of agents.
    CallSite {
        action: "agentMigrate",
        gates: &[
            (Some("dryRun"), Access::Read, Operation::ChangeAgent),
            (None, Access::Author, Operation::ChangeAgent),
        ],
        service: "agent_migration::apply",
    },
    // On is a stop, never refused; off (and any other state, which the
    // action refuses) lifts it.
    CallSite {
        action: "killSwitch",
        gates: &[
            (Some("on"), Access::Shutdown, Operation::KillSwitchOn),
            (None, Access::Author, Operation::KillSwitchOff),
        ],
        service: "runs::set_kill_switch",
    },
];

/// The module access and the gate operation of one action (SPEC-05 X13,
/// SPEC-12 V9), from [`CALL_SITES`]; `None` for an action without a row.
fn gate_of(action: &str, args: &Value) -> Option<(Access, Operation)> {
    let site = CALL_SITES.iter().find(|site| site.action == action)?;
    let state = args.get("state").and_then(Value::as_str);
    site.gates
        .iter()
        .find(|(when, _, _)| when.is_some() && *when == state)
        .or_else(|| site.gates.iter().find(|(when, _, _)| when.is_none()))
        .map(|(_, access, operation)| (*access, *operation))
}

fn module_text(status: &ModuleStatus) -> String {
    match &status.reason {
        None => "Agent orchestration is on".to_string(),
        Some(reason) => format!("{reason}; turn it on under Settings > Optional modules"),
    }
}

/// Runs one `ax_orchestration` action for the project at `root`, as the
/// machine's owner. `actor` is written to the audit trail of every change.
pub async fn tool(root: &Path, args: &Value, actor: &str) -> Result<Value, String> {
    // Boxed: the action match is a large future, and a debug build's test
    // thread (2 MB) overflows when it is kept on the stack (phase 11-A).
    Box::pin(tool_as(root, args, &Identity::Owner, actor)).await
}

/// The actions that read each argument that only some actions take
/// (SPEC-08 U10). Any other action refuses it; the admin's contract
/// fixture is generated from this list.
pub const ARGUMENT_TAKERS: &[(&str, &[&str])] = &[
    ("create", &["agentSave", "scheduleSave", "workflowSave"]),
    (
        "basedOn",
        &[
            "agentSave",
            "scheduleSave",
            "workflowSave",
            "agentRestore",
            "workflowRestore",
        ],
    ),
    ("afterSeq", &["run"]),
    (
        "newId",
        &[
            "agentClone",
            "templateInstall",
            "scheduleDuplicate",
            "workflowTemplateInstall",
        ],
    ),
    ("version", &["agentRestore", "workflowRestore"]),
    ("acceptUnenforced", &["runStart", "runReplay"]),
    ("item", &["agentPreview", "agentValidate"]),
    ("requestId", &["scheduleTrigger"]),
    ("from", &["scheduleUpcoming", "runs"]),
    ("to", &["scheduleUpcoming", "runs"]),
    ("trigger", &["runs"]),
    ("query", &["runs"]),
    ("cursor", &["runs"]),
    ("offset", &["runs"]),
    ("mode", &["runReplay"]),
    ("ids", &["scheduleUpcoming"]),
    ("count", &["scheduleNext"]),
    ("type", &["events", "eventEmit"]),
    ("outcome", &["events"]),
    ("correlation", &["events", "runs"]),
    ("fromRun", &["events"]),
    ("event", &["runs"]),
    ("payload", &["eventEmit"]),
    ("input", &["workflowStart"]),
    ("inputs", &["workflowStart"]),
    ("reason", &["workflowReject"]),
    ("source", &["eventEmit"]),
    ("key", &["eventEmit"]),
];

/// Runs one `ax_orchestration` action for a remote credential: the gate
/// checks its operation class, global agents are refused (SPEC-05 X18), and
/// the credential's id is the audit actor.
pub async fn remote_tool(root: &Path, args: &Value, identity: &Identity) -> Result<Value, String> {
    let actor = identity.actor("remote");
    Box::pin(tool_as(root, args, identity, &actor)).await
}

async fn tool_as(
    root: &Path,
    args: &Value,
    identity: &Identity,
    actor: &str,
) -> Result<Value, String> {
    let arguments = args.as_object().ok_or("Tool arguments must be an object")?;
    const KNOWN: &[&str] = &[
        "action",
        "id",
        "node",
        "body",
        "prompt",
        "state",
        "limit",
        "resolved",
        "vendor",
        "session",
        "create",
        "basedOn",
        "afterSeq",
        "newId",
        "version",
        "acceptUnenforced",
        "item",
        "requestId",
        "from",
        "to",
        "ids",
        "count",
        "type",
        "outcome",
        "correlation",
        "fromRun",
        "event",
        "payload",
        "input",
        "inputs",
        "reason",
        "source",
        "key",
        "trigger",
        "query",
        "cursor",
        "offset",
        "mode",
    ];
    if let Some(unknown) = arguments.keys().find(|key| !KNOWN.contains(&key.as_str())) {
        return Err(format!("unknown argument {unknown}"));
    }
    let action = text(args, "action")?;
    if !ACTIONS.contains(&action) {
        return Err(format!("unknown action {action}"));
    }
    // An action without a call-site row is refused, not gated as a read.
    let (access, operation) =
        gate_of(action, args).ok_or_else(|| format!("unknown action {action}"))?;
    // An argument the action does not read is refused, not ignored: a
    // caller must not believe a create or a version check was applied.
    for (argument, takers) in ARGUMENT_TAKERS.iter().copied() {
        if arguments.contains_key(argument) && !takers.contains(&action) {
            return Err(format!(
                "{argument} is not an argument of {action}; {} take it",
                takers.join(", ")
            ));
        }
    }
    // The gate comes first: an action the module refuses opens no database.
    let module = module_source(root).status();
    if action == "module" {
        return Ok(json!({ "text": module_text(&module), "module": value(&module)? }));
    }
    module.require(access).map_err(err)?;
    let (registry, pool, warning) = open(root, &module, access).await?;
    // Grants and other changes are checked against this caller (SPEC-05 X15).
    let registry = registry.with_identity(identity.clone());
    ax_orchestrator::gate::check(Some(&pool), identity, operation)
        .await
        .map_err(err)?;
    let accept_unenforced = match args.get("acceptUnenforced") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(accept)) => *accept,
        Some(_) => return Err("acceptUnenforced is true or false".into()),
    };
    if accept_unenforced {
        // Accepting a restriction nobody enforces is an operator's decision.
        ax_orchestrator::gate::check(Some(&pool), identity, Operation::AcceptUnenforced)
            .await
            .map_err(err)?;
    }
    let remote = matches!(
        identity,
        Identity::ProjectAdmin { .. } | Identity::Client { .. }
    );
    if remote
        && matches!(
            action,
            "agentSave" | "agentEnable" | "agentDisable" | "agentRestore"
        )
    {
        // Global agents belong to the machine: no remote credential writes
        // them. A new id is created in the project.
        let id = match action {
            "agentSave" => args
                .get("body")
                .and_then(|body| body.get("id"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            _ => text(args, "id")?.to_string(),
        };
        if let Ok(current) = registry.get(&id).await {
            if current.scope == ax_orchestrator::Scope::Global {
                return Err(format!(
                    "{id}: global agents are changed on the machine (ax agent …)"
                ));
            }
        }
    }
    // Agent definitions are policy agents and exist whatever the module
    // state, so their reads go on; they create no table either.
    let reads_policy = matches!(
        action,
        "agents" | "agent" | "agentHistory" | "agentPreview" | "agentValidate" | "contextOptions"
    );
    // Every answer, an error too, carries a failed refresh: the agents it
    // speaks of are the ones indexed before.
    let answered: Result<Value, String> = async {
    let stored = ax_orchestrator::has_tables(&pool).await.map_err(err)?;
    if !module.enabled && !reads_policy && !stored && action != "health" {
        // Off, with nothing stored: answer without creating a table.
        return Ok(json!({
            "text": format!("{}. Nothing is stored for it in this project.", module_text(&module)),
            "module": value(&module)?,
            "empty": true,
        }));
    }
    let limit = args
        .get("limit")
        .and_then(Value::as_i64)
        .unwrap_or(50)
        .clamp(1, 500);
    let body = || {
        args.get("body")
            .cloned()
            .ok_or("body is required".to_string())
    };
    // The editor's draft (SPEC-08 U4, U9): policy frontmatter and body, read
    // as a policy save reads them. Its error is the save's error.
    let item = || -> Option<Result<(ax_policy::AgentFrontmatter, String), String>> {
        let item = args.get("item")?;
        Some((|| {
            let frontmatter = item
                .get("frontmatter")
                .ok_or("item.frontmatter is required")?;
            if let Some(problem) = crate::orchestration_host::save_shape_problem(frontmatter) {
                return Err(problem);
            }
            let body = item
                .get("body")
                .and_then(Value::as_str)
                .ok_or("item.body is required")?;
            Ok((
                ax_policy::AgentFrontmatter::from_json(frontmatter)?,
                body.to_string(),
            ))
        })())
    };
    let (summary, data) = match action {
        "overview" => {
            const WINDOW: i64 = 200;
            // The one health model (SPEC-11 U5); the run counts are SQL
            // counts over every run, not over the window below.
            let ax_orchestrator::health::Overview {
                agents,
                schedules,
                recent,
                blocked,
                workflow_approvals,
                service,
                health,
                counts,
                kill_switch,
            } = Box::pin(ax_orchestrator::health::overview(
                &registry, &pool, root, &module, WINDOW,
            ))
            .await
            .map_err(err)?;
            let (runtimes, runtimes_checked_at) = match &health.runtimes {
                Some(found) => (value(&found.found)?, Some(found.checked_at)),
                None => (Value::Null, None),
            };
            // A blocked run never ran: it is counted as blocked, not as a failure or
            // an attempt, and it has no cost to be unknown.
            let ran = |run: &&runs::Run| !blocked.contains(&run.id);
            let count = |state: &str| {
                recent
                    .iter()
                    .filter(ran)
                    .filter(|run| run.state.as_str() == state)
                    .count()
            };
            let finished = count("completed") + count("failed") + count("timed_out");
            let data = json!({
                "orchestrationEnabled": module.enabled,
                "module": value(&module)?,
                "service": value(&service)?,
                // Failures, success rate and cost count the latest runs only;
                // running, queued, waiting and blocked count every run.
                "window": {
                    "counted": recent.len(), "limit": WINDOW, "latest": true,
                    "fields": ["recentFailures", "successRate", "knownCostUsd", "runsWithUnknownCost"],
                },
                "killSwitch": kill_switch,
                "agents": agents.len(),
                "enabledAgents": agents.iter().filter(|agent| agent.enabled).count(),
                "schedules": schedules.len(),
                "activeSchedules": schedules.iter().filter(|record| record.enabled).count(),
                "running": counts.active,
                "queued": counts.queue_depth,
                "waitingForApproval": counts.waiting_for_approval + workflow_approvals,
                "workflowApprovals": workflow_approvals,
                "blocked": counts.blocked,
                "recentFailures": count("failed") + count("timed_out"),
                "successRate": (finished > 0).then(|| count("completed") as f64 / finished as f64),
                "knownCostUsd": recent.iter().filter_map(|run| run.cost_usd).sum::<f64>(),
                "runsWithUnknownCost": recent.iter().filter(|run| run.cost_usd.is_none() && run.state.is_finished() && run.started_at.is_some()).count(),
                "readiness": {
                    "module": value(&module)?,
                    "service": if service.as_ref().is_some_and(|holder| holder.live) { "running" } else { "absent" },
                    "runtimes": runtimes,
                    "runtimesCheckedAt": runtimes_checked_at,
                },
                "health": value(&health)?,
                "upcoming": schedules.iter().filter_map(|record| record.next_run_at.map(|at| json!({ "schedule": record.schedule.id, "at": at }))).collect::<Vec<_>>(),
            });
            ("Overview".to_string(), data)
        }
        "health" => {
            // With the module off nothing but the module is read (N1).
            let health = Box::pin(ax_orchestrator::health::read(
                root,
                &module,
                module.enabled.then_some(&pool),
            ))
            .await
            .map_err(err)?;
            let summary = if health.ready {
                "Ready: runs can execute here".to_string()
            } else {
                format!("Not ready: {}", health.blockers.join("; "))
            };
            (summary, value(&health)?)
        }
        "agents" => {
            // Without orchestration tables there are no schedules or runs,
            // and reading must not create the tables.
            // The cost per agent is the budget ledger over every attempt, as
            // `limits.agents`, `ax run budget` and the admin's Budgets page
            // give it (SPEC-11 U4); the newest 500 runs give the last run
            // and the success rate only.
            let runs::AgentActivity {
                agents,
                schedules,
                runs: recent,
                costs,
            } = runs::agent_activity(&registry, &pool, stored, 500)
                .await
                .map_err(err)?;
            let rows: Vec<Value> = agents
                .iter()
                .map(|agent| {
                    let id = &agent.definition.id;
                    let mine: Vec<_> = recent.iter().filter(|run| &run.agent_id == id).collect();
                    let done = mine.iter().filter(|run| run.state.as_str() == "completed").count();
                    let ended = mine.iter().filter(|run| run.state.is_finished()).count();
                    let cost = costs.iter().find(|cost| &cost.id == id);
                    let known = cost.map_or(0.0, |cost| cost.known_cost_usd);
                    let unknown = cost.map_or(0, |cost| cost.runs_with_unknown_cost);
                    json!({
                        "id": id,
                        "name": agent.definition.name,
                        "scope": agent.scope,
                        "vendor": agent.definition.vendor,
                        "model": agent.definition.model,
                        "status": if agent.archived { "archived" } else if agent.enabled { "enabled" } else { "disabled" },
                        "schedules": schedules.iter().filter(|record| &record.schedule.agent == id).count(),
                        "lastRun": mine.first().map(|run| run.created_at),
                        "nextRun": schedules.iter().filter(|record| &record.schedule.agent == id).filter_map(|record| record.next_run_at).min(),
                        "successRate": (ended > 0).then_some(done as f64 / ended as f64),
                        "knownCostUsd": known,
                        "runsWithUnknownCost": unknown,
                        // In words: unknown cost is never shown as $0.00 (SPEC-11 U4).
                        "cost": cost.map_or_else(|| runs::cost_text(0.0, 0), |cost| cost.cost.clone()),
                        "version": agent.version,
                    })
                })
                .collect();
            (format!("{} agents", rows.len()), json!({ "agents": rows }))
        }
        "agent" => {
            let id = text(args, "id")?;
            let detail = runs::agent_detail(
                &registry,
                &pool,
                id,
                args.get("vendor").and_then(Value::as_str),
                limit,
                stored,
            )
            .await
            .map_err(err)?;
            let record = detail.record;
            let resolved = detail.resolved.map(|agent| value(&agent)).map_err(err);
            let data = json!({
                "agent": value(&record)?,
                "resolved": resolved.clone().ok().transpose()?,
                "resolveError": resolved.err(),
                "runs": value(&detail.runs)?,
            });
            (format!("{id} v{}", record.version), data)
        }
        "agentHistory" => {
            let history = registry.history(text(args, "id")?).await.map_err(err)?;
            (
                format!("{} revisions", history.len()),
                json!({ "revisions": value(&history)? }),
            )
        }
        "agentSave" => {
            let definition = ax_orchestrator::parse_definition(&body()?.to_string()).map_err(err)?;
            let id = definition.id.clone();
            let expect = expect(args)?;
            if matches!(expect, Expect::Any) {
                if let Ok(current) = registry.get(&id).await {
                    return Err(needs_base("agent", &id, current.version));
                }
            }
            let saved = registry
                .save_expected(definition, expect, actor)
                .await
                .map_err(|error| agent_save_error(&id, error))?;
            (
                format!("{} is at v{}", saved.definition.id, saved.version),
                value(&saved)?,
            )
        }
        "agentPreview" => {
            let subjects = ["id", "body", "item"]
                .iter()
                .filter(|key| args.get(**key).is_some())
                .count();
            if subjects > 1 {
                return Err("agentPreview takes one of id, body or item, not both".to_string());
            }
            let draft = match args.get("body") {
                Some(body) => Some(
                    ax_orchestrator::parse_definition(&body.to_string()).map_err(err)?,
                ),
                None => None,
            };
            // The editor's item is previewed as its save maps it: a project
            // agent, or this project's override of a global agent (review 08-2).
            let policy = item().transpose()?;
            let subject = match (&draft, &policy) {
                (Some(definition), _) => crate::agent_editor::Subject::Draft(definition),
                (None, Some((frontmatter, body))) => {
                    crate::agent_editor::Subject::Policy(frontmatter, body)
                }
                (None, None) if args.get("id").is_some() => {
                    crate::agent_editor::Subject::Stored(text(args, "id")?)
                }
                (None, None) => return Err("agentPreview takes id, body or item".to_string()),
            };
            let preview = crate::agent_editor::preview(
                &registry,
                root,
                subject,
                args.get("vendor").and_then(Value::as_str),
                args.get("prompt").and_then(Value::as_str).unwrap_or_default(),
            )
            .await?;
            let runnable = preview["readiness"]["runnable"].as_bool() == Some(true);
            (
                format!(
                    "preview of {}: {}",
                    preview["resolved"]["id"].as_str().unwrap_or_default(),
                    if runnable { "ready to run" } else { "not ready to run" }
                ),
                preview,
            )
        }
        "agentValidate" => {
            if args.get("body").is_some() && args.get("item").is_some() {
                return Err("agentValidate takes body or item, not both".to_string());
            }
            let checked = match item() {
                // The editor's item: exactly the check its save makes.
                Some(Err(problem)) => Err(ax_orchestrator::Error::Invalid(problem)),
                Some(Ok((frontmatter, body))) => {
                    crate::orchestration_host::check_policy_item(&registry, &frontmatter, &body)
                        .await
                }
                // The checks of the agentSave this interface would make
                // (review 08-1): a remote credential cannot save a global
                // agent, and a store that cannot be read is not a new agent.
                None => match ax_orchestrator::parse_definition(&body()?.to_string()) {
                    Err(error) => Err(error),
                    Ok(definition) => {
                        crate::agent_editor::check_save(&registry, &definition, remote).await
                    }
                },
            };
            match checked {
                Ok(()) => ("valid".to_string(), json!({ "valid": true })),
                // A store that cannot be read is a failed request, not a verdict.
                Err(error @ ax_orchestrator::Error::Storage(_)) => return Err(err(error)),
                Err(error) => (
                    format!("not valid: {error}"),
                    json!({ "valid": false, "problem": error.to_string() }),
                ),
            }
        }
        "contextOptions" => {
            let options = crate::agent_editor::context_options(&pool, root).await?;
            ("context options".to_string(), options)
        }
        "agentClone" => {
            let id = text(args, "id")?;
            let new_id = text(args, "newId")?;
            let copy = registry
                .clone_agent(id, new_id, ax_orchestrator::Scope::Project, actor)
                .await
                .map_err(|error| agent_save_error(new_id, error))?;
            (
                format!("{new_id} is a disabled copy of {id}"),
                value(&copy)?,
            )
        }
        "agentRestore" => {
            let id = text(args, "id")?;
            let version = args
                .get("version")
                .and_then(Value::as_i64)
                .filter(|version| *version >= 1)
                .ok_or("version is required: a stored version of 1 or more")?;
            let based_on = match expect(args)? {
                Expect::Version(based_on) => Some(based_on),
                _ => None,
            };
            let restored = registry
                .restore_based_on(id, version, based_on, actor)
                .await
                .map_err(|error| agent_save_error(id, error))?;
            (
                format!("{id} is at v{} with the body of v{version}", restored.version),
                value(&restored)?,
            )
        }
        "agentMigrate" => {
            // `state`: `dryRun` (report only), `run`, or `rollback`.
            let state = args
                .get("state")
                .and_then(Value::as_str)
                .unwrap_or("dryRun");
            let report =
                crate::agent_migration::apply(&registry, &pool, root, state, actor, action).await?;
            (format!("agent migration: {state}"), report)
        }
        "agentEnable" | "agentDisable" => {
            let id = text(args, "id")?;
            registry
                .set_enabled_audited(id, action == "agentEnable", actor, action)
                .await
                .map_err(err)?;
            (format!("{id}: {action}"), json!({ "id": id }))
        }
        "schedules" => {
            let schedules = schedule::list(&pool).await.map_err(err)?;
            // Each with its planned next fire, read at now as `scheduleNext`
            // reads it (review 09 round 12).
            let now = runs::now_ms();
            let described: Vec<_> = schedules
                .iter()
                .map(|record| describe::described(record, now))
                .collect();
            // Each schedule that cannot fire says so, as on the Schedules page
            // and in `ax schedule show` (SPEC-09 U7).
            // So does one whose next fire cannot be worked out (review 09
            // round 13).
            let mut text = format!("{} schedules", schedules.len());
            for item in &described {
                let record = item.record;
                if let Some(sentence) = record.last_fire.as_ref().and_then(|f| f.not_firing.as_ref()) {
                    text.push_str(&format!("\n{}: {sentence}", record.schedule.id));
                }
                if let Some(error) = &item.next_fire_error {
                    text.push_str(&format!(
                        "\n{}: next fire cannot be worked out: {error}",
                        record.schedule.id
                    ));
                }
            }
            (text, json!({ "schedules": value(&described)? }))
        }
        "scheduleSave" => {
            let parsed: schedule::Schedule = serde_json::from_value(body()?).map_err(err)?;
            let expect = expect(args)?;
            if matches!(expect, Expect::Any) {
                if let Some(pool) = registry.project() {
                    if let Ok(current) = schedule::get(pool, &parsed.id).await {
                        return Err(needs_base("schedule", &parsed.id, current.version));
                    }
                }
            }
            let saved = schedule::save_as(&registry, parsed, actor, expect)
                .await
                .map_err(err)?;
            (
                format!("{} is at v{}", saved.schedule.id, saved.version),
                value(&saved)?,
            )
        }
        "scheduleShow" => {
            let record = schedule::get(&pool, text(args, "id")?)
                .await
                .map_err(err)?;
            let described = describe::described(&record, runs::now_ms());
            (schedule_text(&described), value(&described)?)
        }
        "scheduleUpcoming" => {
            // Read at now, as the scheduler fires (review 09 round 10).
            let now = runs::now_ms();
            let from = whole(args, "from")?.unwrap_or(now);
            // Caller input: no unchecked arithmetic on it (review 09 L5);
            // `upcoming` refuses a time outside 0 to the year 9999.
            let to = match whole(args, "to")? {
                Some(to) => to,
                None => from.checked_add(7 * 86_400_000).ok_or_else(|| {
                    format!("from {from} is out of range: milliseconds since the epoch")
                })?,
            };
            let ids = match args.get("ids") {
                None | Some(Value::Null) => None,
                Some(Value::Array(items)) => Some(
                    items
                        .iter()
                        .map(|item| {
                            item.as_str()
                                .map(str::to_string)
                                .ok_or("ids is a list of schedule ids".to_string())
                        })
                        .collect::<Result<Vec<String>, String>>()?,
                ),
                Some(_) => return Err("ids is a list of schedule ids".into()),
            };
            let schedules = schedule::list(&pool).await.map_err(err)?;
            let upcoming =
                schedule::upcoming(&schedules, now, from, to, ids.as_deref()).map_err(err)?;
            let mut text = if upcoming.capped {
                format!(
                    "{} fire times; more fall in the window, the first {} are listed",
                    upcoming.entries.len(),
                    upcoming.cap
                )
            } else {
                format!("{} fire times", upcoming.entries.len())
            };
            // A schedule that cannot be planned is named, not a failed
            // answer (review 09 round 14); `ax schedule upcoming` says the same.
            for unplanned in &upcoming.unplanned {
                text.push_str(&format!(
                    "; {}",
                    schedule::unplanned_text(unplanned)
                ));
            }
            (text, value(&upcoming)?)
        }
        "scheduleHistory" => {
            let id = text(args, "id")?;
            // The workflow runs it started, read by its id in the store
            // (review round 8 F1); `ax schedule history` says the same.
            let schedule::History {
                record,
                runs: found,
                workflow_runs: started,
            } = schedule::history(&pool, id, limit).await.map_err(err)?;
            let text = if record.schedule.workflow.is_some() || !started.is_empty() {
                format!(
                    "{} runs and {} workflow runs of schedule {id}",
                    found.len(),
                    started.len()
                )
            } else {
                format!("{} runs of schedule {id}", found.len())
            };
            (
                text,
                json!({ "id": id, "runs": value(&found)?, "workflowRuns": value(&started)?,
                    "lastFire": value(&record.last_fire)? }),
            )
        }
        "scheduleDuplicate" => {
            let id = text(args, "id")?;
            let copy = schedule::duplicate(&registry, id, text(args, "newId")?, actor)
                .await
                .map_err(err)?;
            (
                format!(
                    "{} is a paused copy of {id} at v{}",
                    copy.schedule.id, copy.version
                ),
                value(&copy)?,
            )
        }
        "scheduleDelete" => {
            let id = text(args, "id")?;
            schedule::delete(&registry, id, actor).await.map_err(err)?;
            (
                format!("Schedule {id} was deleted; its runs stay"),
                json!({ "id": id, "deleted": true }),
            )
        }
        "workflowDelete" => {
            let id = text(args, "id")?;
            workflow::delete(&pool, id, actor).await.map_err(err)?;
            (
                format!("Workflow {id} was deleted; its runs stay"),
                json!({ "id": id, "deleted": true }),
            )
        }
        "audit" => {
            let entries = runs::audit_trail(&pool, limit).await.map_err(err)?;
            (
                format!("{} audit entries, newest first", entries.len()),
                json!({ "entries": value(&entries)? }),
            )
        }
        "schedulePause" | "scheduleResume" => {
            let id = text(args, "id")?;
            let record = schedule::set_enabled(&registry, id, action == "scheduleResume", actor)
                .await
                .map_err(err)?;
            (format!("{id}: {action}"), value(&record)?)
        }
        "scheduleTrigger" => {
            let request = match args.get("requestId") {
                None | Some(Value::Null) => None,
                Some(Value::String(request)) => Some(request.as_str()),
                Some(_) => return Err("requestId is a string".into()),
            };
            // An agent run, or the workflow run of a schedule that starts a
            // workflow (SPEC-10 U2).
            match schedule::trigger_fired(&registry, text(args, "id")?, actor, request)
                .await
                .map_err(err)?
            {
                schedule::Fired::Run(run) => (
                    format!("run {} is {}", run.id, run.state.as_str()),
                    value(&run)?,
                ),
                schedule::Fired::Workflow(run) => (
                    format!(
                        "workflow run {} of {} is {}",
                        run.id, run.workflow_id, run.state
                    ),
                    value(&run)?,
                ),
            }
        }
        "scheduleNext" => {
            let count = whole(args, "count")?.unwrap_or(10);
            if !(1..=100).contains(&count) {
                return Err(format!("count is 1 to 100, not {count}"));
            }
            // From the stored next fire time, as the scheduler fires and
            // `scheduleUpcoming` lists; one that passed is `overdue` (the
            // twin of `ax schedule next`, review 09 round 9).
            let record = schedule::get(&pool, text(args, "id")?).await.map_err(err)?;
            let zone = &record.schedule.timezone;
            let fires = schedule::next_fires(&record, runs::now_ms(), count as usize)
                .map_err(err)?;
            let times: Vec<i64> = fires.iter().map(|fire| fire.at).collect();
            let overdue = fires.iter().filter(|fire| fire.overdue).count();
            let entries: Vec<Value> = fires
                .iter()
                .map(|fire| {
                    json!({ "at": fire.at, "atUtc": describe::utc_iso(fire.at),
                        "local": describe::wall_time(fire.at, zone), "overdue": fire.overdue })
                })
                .collect();
            let text = if overdue > 0 && !record.enabled {
                // Paused: no pass fires it; resuming does (review 09 round
                // 14), the note `ax schedule next` prints too.
                format!(
                    "{} fire times; {overdue} {}",
                    times.len(),
                    schedule::PAUSED_OVERDUE_NOTE
                )
            } else if overdue > 0 {
                format!(
                    "{} fire times; {overdue} overdue: passed without a fire, fired on the \
                     scheduler's next pass once it runs",
                    times.len()
                )
            } else {
                format!("{} fire times", times.len())
            };
            (
                text,
                json!({ "times": times, "entries": entries, "timezone": zone,
                    "overdue": overdue }),
            )
        }
        "runs" => {
            // Filtered by the server, a page at a time (SPEC-11 U6, Q11-13).
            let filter = runs::RunFilter {
                agent: optional_text(args, "id")?,
                event: optional_text(args, "event")?,
                correlation: optional_text(args, "correlation")?,
                state: optional_text(args, "state")?,
                trigger: optional_text(args, "trigger")?,
                vendor: optional_text(args, "vendor")?,
                from: whole(args, "from")?,
                to: whole(args, "to")?,
                text: optional_text(args, "query")?,
                cursor: optional_text(args, "cursor")?,
                offset: match args.get("offset") {
                    None | Some(Value::Null) => None,
                    Some(value) => Some(
                        value
                            .as_i64()
                            .filter(|n| *n >= 0)
                            .ok_or("offset is a number of runs to skip: 0 or more")?,
                    ),
                },
                ..runs::RunFilter::default()
            };
            let page = runs::list_runs_page(&pool, &filter, limit)
                .await
                .map_err(err)?;
            (
                match &page.next_cursor {
                    Some(_) => format!("{} runs; more with nextCursor", page.runs.len()),
                    None => format!("{} runs", page.runs.len()),
                },
                value(&page)?,
            )
        }
        "run" => {
            let id = text(args, "id")?;
            let after_seq = match args.get("afterSeq") {
                None | Some(Value::Null) => 0,
                Some(value) => value
                    .as_i64()
                    .filter(|seq| *seq >= 0)
                    .ok_or("afterSeq is a log sequence number: a whole number of 0 or more")?,
            };
            // The whole log after afterSeq, unless a limit is given (SPEC-11 U6).
            let lines = match args.get("limit") {
                None | Some(Value::Null) => None,
                Some(_) => Some(limit),
            };
            let (detail, page) = runs::run_with_logs(&pool, id, after_seq, lines)
                .await
                .map_err(err)?;
            let mut data = value(&detail)?;
            data["logs"] = value(&page.lines)?;
            data["logsMore"] = json!(page.more);
            data["afterSeq"] = json!(after_seq);
            (format!("run {id} is {}", detail.run.state.as_str()), data)
        }
        "runSnapshot" => {
            // The sealed context manifest (SPEC-05 X20), as `ax run snapshot`
            // prints it; a run from before manifests has its snapshot.
            let id = text(args, "id")?;
            let runs::Snapshot { body, manifest } =
                runs::snapshot(&pool, id)
                    .await
                    .map_err(|error| match error {
                        ax_orchestrator::Error::NotFound { .. } => {
                            format!("run {id} has no snapshot")
                        }
                        other => other.to_string(),
                    })?;
            (
                format!("context snapshot of run {id} (context reproducible)"),
                json!({
                    "runId": id,
                    "manifestId": manifest.as_ref().map(|(m, _, _)| m.clone()),
                    "hash": manifest.as_ref().map(|(_, h, _)| h.clone()),
                    "snapshot": body,
                }),
            )
        }
        "runReplay" => {
            // The replay of `ax run replay` (SPEC-05 X21, SPEC-11 U6): the run
            // start gate above, and the engine audits it.
            let id = text(args, "id")?;
            let mode = optional_text(args, "mode")?.unwrap_or_else(|| "original".into());
            let vendor = optional_text(args, "vendor")?;
            let replay = match Box::pin(ax_orchestrator::exec::start(
                &registry,
                ax_orchestrator::exec::Start::Replay {
                    id: id.to_string(),
                    mode,
                    vendor,
                    accept_unenforced,
                },
                actor,
                None,
            ))
            .await
            .map_err(err)?
            {
                ax_orchestrator::exec::Started::Run(run)
                | ax_orchestrator::exec::Started::Queued { run, .. } => run,
            };
            (
                format!(
                    "replay {} of {id} is {} (context reproducible; the output may differ)",
                    replay.id,
                    replay.state.as_str()
                ),
                value(&replay)?,
            )
        }
        "runStart" => {
            let started = Box::pin(ax_orchestrator::exec::start(
                &registry,
                ax_orchestrator::exec::Start::Manual(Box::new(NewRun {
                    agent_id: text(args, "id")?.to_string(),
                    prompt: args
                        .get("prompt")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    trigger_kind: "manual".into(),
                    trigger_ref: Some(actor.to_string()),
                    vendor: args
                        .get("vendor")
                        .and_then(Value::as_str)
                        .filter(|vendor| !vendor.is_empty())
                        .map(str::to_string),
                    accept_unenforced,
                    ..NewRun::default()
                })),
                actor,
                None,
            ))
            .await
            .map_err(err)?;
            let (ax_orchestrator::exec::Started::Run(run)
            | ax_orchestrator::exec::Started::Queued { run, .. }) = started;
            (
                format!("run {} is {}", run.id, run.state.as_str()),
                value(&run)?,
            )
        }
        "runCancel" => {
            let run = runs::cancel(&pool, text(args, "id")?, actor)
                .await
                .map_err(err)?;
            (
                format!("run {} is {}", run.id, run.state.as_str()),
                value(&run)?,
            )
        }
        "runApprove" => {
            let run = Box::pin(runs::approve_run(&registry, text(args, "id")?, actor))
                .await
                .map_err(err)?;
            (
                format!("run {} is {}", run.id, run.state.as_str()),
                value(&run)?,
            )
        }
        "runRetry" => {
            let run = Box::pin(runs::retry_run(&registry, text(args, "id")?, actor))
                .await
                .map_err(err)?;
            (
                format!("run {} is {}", run.id, run.state.as_str()),
                value(&run)?,
            )
        }
        "killSwitch" => {
            let on = match text(args, "state")? {
                "on" => true,
                "off" => false,
                other => return Err(format!("{other}: state is on or off")),
            };
            let stopped = runs::set_kill_switch(&pool, on, actor).await.map_err(err)?;
            (
                format!("The kill switch is {}", if on { "on" } else { "off" }),
                json!({ "on": on, "stopped": stopped }),
            )
        }
        "schedulePreview" => {
            // Checks a schedule that is not stored yet and says when it would
            // fire: 60 times, within the 1 to 100 that `ax schedule preview
            // --count` and `scheduleNext` take. The checks of a save: the
            // body, then its target (10-R11 S2) and, for a stored id, its
            // kind (10-R13 S1), nothing stored.
            let parsed: schedule::Schedule = serde_json::from_value(body()?).map_err(err)?;
            schedule::validate(&parsed).map_err(err)?;
            schedule::check_preview(&registry, &parsed)
                .await
                .map_err(err)?;
            let times = schedule::next_times(&parsed, runs::now_ms(), 60).map_err(err)?;
            (
                format!("valid; {} fire times ahead", times.len()),
                json!({ "valid": true, "times": times }),
            )
        }
        "workflowValidate" => {
            // Every problem at once, the agents' included (SPEC-10 U4): a
            // verdict, not a failed request, as agentValidate answers.
            let body = body()?;
            let problems = workflow::check(&registry, &body).await.map_err(err)?;
            if problems.is_empty() {
                let flow: workflow::Workflow = serde_json::from_value(body).map_err(err)?;
                let order = workflow::validate(&flow).map_err(err)?;
                (
                    "valid".to_string(),
                    json!({ "valid": true, "order": order, "problems": [] }),
                )
            } else {
                (
                    format!(
                        "not valid: {}",
                        ax_orchestrator::Error::Problems(problems.clone())
                    ),
                    json!({ "valid": false, "problems": value(&problems)? }),
                )
            }
        }
        "limitsSet" => {
            let files = ConfigFiles::new(ax_utils::paths::home_dir().as_deref(), Some(root));
            let report = Box::pin(runs::limits_report(
                &registry,
                &pool,
                &files,
                false,
                runs::LimitsChange::Body(body()?),
                actor,
            ))
            .await
            .map_err(err)?;
            (report.text(), value(&report)?)
        }
        "templates" => {
            let all = ax_orchestrator::templates::templates();
            (
                format!("{} templates", all.len()),
                json!({ "templates": value(&all)? }),
            )
        }
        "templateInstall" => {
            let installed = ax_orchestrator::templates::install(
                &registry,
                text(args, "id")?,
                // Present, it is a new id: an empty or non-text one is
                // refused, not ignored (review 08-2).
                match args.get("newId") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(id)) if !id.trim().is_empty() => Some(id.as_str()),
                    Some(_) => return Err("newId must be a non-empty agent id".to_string()),
                },
                ax_orchestrator::Scope::Project,
                actor,
            )
            .await
            .map_err(err)?;
            (
                format!(
                    "Installed {}: disabled, {}, no permissions",
                    installed.definition.id,
                    match &installed.definition.vendor {
                        Some(vendor) => format!("vendor {vendor}"),
                        None => "no vendor".to_string(),
                    }
                ),
                value(&installed)?,
            )
        }
        "limits" => {
            // The limits of before 11-B move into the budget settings once,
            // while the module is on (SPEC-11 Q11-5). Limits that cannot be
            // parsed are shown with their text and error, not as a failed
            // read (SPEC-11 U2).
            // Boxed: this match's future stays small (a test thread's stack).
            let module = registry.module();
            let files = ConfigFiles::new(ax_utils::paths::home_dir().as_deref(), Some(root));
            let report = Box::pin(runs::limits_report(
                &registry,
                &pool,
                &files,
                module.enabled,
                runs::LimitsChange::None,
                actor,
            ))
            .await
            .map_err(err)?;
            (report.text(), value(&report)?)
        }
        "workflows" => {
            let all = workflow::list(&pool).await.map_err(err)?;
            let rows: Vec<Value> = all
                .iter()
                .map(|(flow, version)| json!({ "workflow": flow, "version": version }))
                .collect();
            (
                format!("{} workflows", rows.len()),
                json!({ "workflows": rows }),
            )
        }
        "workflowSave" => {
            // The body as sent: its unknown keys are refused with their path.
            let body = body()?;
            let id = body
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            // `id` names the stored workflow an edit starts from: a body with
            // another id would store that one, checked against a version read
            // from this one (review round 5, A1).
            if let Some(from) = optional_text(args, "id")? {
                if from != id {
                    return Err(format!(
                        "this save starts from workflow {from}, but its body has the id {id}; \
                         a stored workflow keeps its id: save it as a new workflow (create) \
                         to store it under {id}"
                    ));
                }
            }
            let expect = expect(args)?;
            if matches!(expect, Expect::Any) {
                if let Some(pool) = registry.project() {
                    if let Ok((_, current)) = workflow::get(pool, &id).await {
                        return Err(needs_base("workflow", &id, current));
                    }
                }
            }
            let version = workflow::save_value(&registry, &body, actor, expect)
                .await
                .map_err(err)?;
            (
                format!("{id} is at v{version}"),
                json!({ "id": id, "version": version }),
            )
        }
        "workflowRuns" => {
            let found = workflow::history(&pool, args.get("id").and_then(Value::as_str), limit)
                .await
                .map_err(err)?;
            (
                format!("{} workflow runs", found.len()),
                json!({ "workflowRuns": value(&found)? }),
            )
        }
        "workflowRun" => {
            let id = text(args, "id")?;
            // With the definition it started with, for the designer's run view.
            let (run, definition) = workflow::status_with_definition(&pool, id)
                .await
                .map_err(err)?;
            let mut answer = value(&run)?;
            answer["workflow"] = definition;
            (format!("workflow run {} is {}", run.id, run.state), answer)
        }
        "workflowStart" => {
            // `input`, as `ax workflow run --input` (SPEC-10 U8); `prompt` is
            // its older name and still read.
            let input = match (optional_text(args, "input")?, optional_text(args, "prompt")?) {
                (Some(_), Some(_)) => {
                    return Err(
                        "input and prompt are the same value: send input (prompt is its older name)"
                            .to_string(),
                    )
                }
                (Some(input), None) | (None, Some(input)) => input,
                (None, None) => String::new(),
            };
            let input = input.as_str();
            // The values of the workflow's declared inputs (SPEC-10 U3),
            // checked by the start.
            let inputs = match args.get("inputs") {
                None | Some(Value::Null) => serde_json::Map::new(),
                Some(Value::Object(values)) => values.clone(),
                Some(_) => return Err("inputs is an object of input values".to_string()),
            };
            let run = workflow::start_with(&registry, text(args, "id")?, input, &inputs, actor)
                .await
                .map_err(err)?;
            (
                format!("workflow run {} is {}", run.id, run.state),
                value(&run)?,
            )
        }
        "workflowApprove" => {
            let run =
                workflow::approve_node(&registry, text(args, "id")?, text(args, "node")?, actor)
                    .await
                    .map_err(err)?;
            (
                format!("workflow run {} is {}", run.id, run.state),
                value(&run)?,
            )
        }
        "workflowReject" => {
            let reason = optional_text(args, "reason")?.unwrap_or_default();
            let run = workflow::reject_node(
                &registry,
                text(args, "id")?,
                text(args, "node")?,
                actor,
                &reason,
            )
            .await
            .map_err(err)?;
            (
                format!("workflow run {} is {}", run.id, run.state),
                value(&run)?,
            )
        }
        "workflowRetry" => {
            let run =
                workflow::retry_node(&registry, text(args, "id")?, text(args, "node")?, actor)
                    .await
                    .map_err(err)?;
            (
                format!("workflow run {} is {}", run.id, run.state),
                value(&run)?,
            )
        }
        "workflowShow" => {
            let shown = workflow::show(&registry, text(args, "id")?)
                .await
                .map_err(err)?;
            let mut summary = format!("{} v{}", shown.workflow.id, shown.version);
            if !shown.problems.is_empty() {
                summary.push_str(&format!(
                    "; {}",
                    ax_orchestrator::Error::Problems(shown.problems.clone())
                ));
            }
            if !shown.unknown_keys.is_empty() {
                summary.push_str(&format!(
                    "; the stored body has keys ax does not know, left out: {}",
                    workflow::joined(&shown.unknown_keys)
                ));
            }
            (summary, value(&shown)?)
        }
        "workflowHistory" => {
            let revisions = workflow::revisions(&pool, text(args, "id")?)
                .await
                .map_err(err)?;
            (
                format!("{} revisions", revisions.len()),
                json!({ "revisions": value(&revisions)? }),
            )
        }
        "workflowRestore" => {
            let id = text(args, "id")?;
            let version = args
                .get("version")
                .and_then(Value::as_i64)
                .filter(|version| *version >= 1)
                .ok_or("version is required: a stored version of 1 or more")?;
            let based_on = match expect(args)? {
                Expect::Version(based_on) => Some(based_on),
                _ => None,
            };
            let written = workflow::restore(&registry, id, version, based_on, actor)
                .await
                .map_err(err)?;
            (
                format!("{id} is at v{written} with the body of v{version}"),
                json!({ "id": id, "version": written }),
            )
        }
        "workflowTemplates" => {
            let all = workflow::templates();
            (
                format!("{} workflow templates", all.len()),
                json!({ "templates": value(&all)? }),
            )
        }
        "workflowTemplateInstall" => {
            let template = text(args, "id")?;
            let new_id = match args.get("newId") {
                None | Some(Value::Null) => None,
                Some(Value::String(id)) if !id.trim().is_empty() => Some(id.as_str()),
                Some(_) => return Err("newId must be a non-empty workflow id".to_string()),
            };
            let installed = workflow::install_template(&registry, template, new_id, actor)
                .await
                .map_err(err)?;
            let paused = if installed.schedules.is_empty() {
                String::new()
            } else {
                format!(
                    "; schedules {} stored paused",
                    installed.schedules.join(", ")
                )
            };
            (
                format!(
                    "Installed workflow {} from template {template} at v{}{paused}",
                    installed.id, installed.version
                ),
                json!({ "id": installed.id, "version": installed.version,
                        "schedules": installed.schedules }),
            )
        }
        "workflowCancel" => {
            let run = workflow::cancel(&registry, text(args, "id")?, actor)
                .await
                .map_err(err)?;
            (
                format!("workflow run {} is {}", run.id, run.state),
                value(&run)?,
            )
        }
        "events" => {
            let query = events::EventQuery {
                r#type: optional_text(args, "type")?,
                outcome: optional_text(args, "outcome")?,
                correlation: optional_text(args, "correlation")?,
                from_run: optional_text(args, "fromRun")?,
                limit,
            };
            let found = events::query(&pool, &query).await.map_err(err)?;
            (
                format!("{} events", found.len()),
                json!({ "events": value(&found)? }),
            )
        }
        "event" => {
            let detail = events::detail(&pool, text(args, "id")?)
                .await
                .map_err(err)?;
            (
                format!(
                    "event {} ({}) from {}: {} schedule rows",
                    detail.event.id,
                    detail.event.r#type,
                    detail.source_label,
                    detail.rows.len()
                ),
                value(&detail)?,
            )
        }
        "eventTypes" => {
            let types = events::types();
            (
                format!("{} event types ax records, and custom.*", types.types.len()),
                value(&types)?,
            )
        }
        "eventEmit" => {
            // From outside ax: a reserved type is refused and the source is
            // marked external (SPEC-09 U6), as `ax event emit` does.
            let event = Box::pin(events::emit_external(
                &pool,
                events::NewEvent {
                    r#type: text(args, "type")?.to_string(),
                    source: optional_text(args, "source")?.unwrap_or_else(|| "mcp".into()),
                    payload: args.get("payload").cloned().unwrap_or_else(|| json!({})),
                    dedupe_key: optional_text(args, "key")?,
                    causation_run: identity.run_id().map(str::to_string),
                },
            ))
            .await
            .map_err(err)?;
            (
                format!("event {} ({}) recorded", event.id, event.r#type),
                value(&event)?,
            )
        }
        "vendors" => {
            let matrix = vendor::matrix().map_err(err)?;
            // Detection runs version commands (up to 10 s each): off the
            // async workers.
            let folder = root.to_path_buf();
            let detected = tokio::task::spawn_blocking(move || vendor::detect_all(&folder))
                .await
                .map_err(|error| error.to_string())?
                .map_err(err)?;
            let readiness = crate::agent_editor::vendor_readiness(&registry, &detected)?;
            (
                "Vendor capability matrix".to_string(),
                json!({ "matrix": matrix, "detected": value(&detected)?, "readiness": readiness }),
            )
        }
        "workers" => {
            // Detection runs version commands: off the async workers.
            let folder = root.to_path_buf();
            let runtimes = tokio::task::spawn_blocking(move || vendor::detect_runtimes(&folder))
                .await
                .map_err(|error| error.to_string())?
                .map_err(err)?;
            // The worker is the orchestration service that holds this project's
            // lease, as it reported itself; none when no service runs.
            let ax_orchestrator::service::Workers {
                service,
                claims: holders,
            } = ax_orchestrator::service::workers(&pool, 200)
                .await
                .map_err(err)?;
            let isolation = ax_orchestrator::exec::isolation(
                root,
                ax_orchestrator::exec::ExecOptions::local(root, module.enabled).worktrees,
            );
            let workers: Vec<Value> = service
                .iter()
                .map(|holder| {
                    json!({
                        "id": holder.owner, "kind": holder.host, "os": std::env::consts::OS,
                        "arch": std::env::consts::ARCH, "orchestrationEnabled": module.enabled,
                        "module": module, "runtimes": runtimes, "activeClaims": holders,
                        "isolation": [isolation.text],
                        "service": holder.health, "since": holder.started_at,
                        "heartbeatAt": holder.heartbeat_at,
                    })
                })
                .collect();
            let text = match workers.len() {
                0 => "No orchestration service runs for this project".to_string(),
                _ => "1 worker: the orchestration service".to_string(),
            };
            (
                text,
                json!({
                    "workers": workers,
                    "host": if service.is_some() { "running" } else { "absent" },
                    "isolation": value(&isolation)?,
                }),
            )
        }
        _ => return Err(format!("unknown action {action}")),
    };
    let mut result = match data {
        Value::Object(map) => Value::Object(map),
        other => json!({ "value": other }),
    };
    result["text"] = json!(summary);
    // SPEC-07 C1: a read of stored data while the module is off says so, so an
    // open page shows the off panel. Policy agents exist whatever the state;
    // one agent's read is marked all the same, as it carries the agent's runs.
    let marked = !reads_policy || action == "agent";
    if !module.enabled && marked && result.get("module").is_none() {
        result["module"] = value(&module)?;
    }
    Ok(result)
    }
    .await;
    match (answered, warning) {
        (answer, None) => answer,
        (Ok(mut result), Some(warning)) => {
            let summary = result["text"].as_str().unwrap_or_default().to_string();
            result["text"] = json!(format!("{summary}. Warning: {warning}"));
            result["warning"] = json!(warning);
            Ok(result)
        }
        (Err(error), Some(warning)) => Err(format!("{error}. Warning: {warning}")),
    }
}

#[cfg(test)]
mod contract {
    use super::{ACTIONS, ARGUMENT_TAKERS};
    use ax_orchestrator::runs::RunState;
    use serde_json::{json, Value};

    /// What ax-admin may send and which run states it acts on (SPEC-07 U12),
    /// as the fixture its tests read. Set `AX_UPDATE_FIXTURES=1` to rewrite it.
    fn contract() -> Value {
        let names = |keep: fn(RunState) -> bool| -> Vec<&'static str> {
            RunState::all()
                .iter()
                .copied()
                .filter(|state| keep(*state))
                .map(RunState::as_str)
                .collect()
        };
        let takers: serde_json::Map<String, Value> = ARGUMENT_TAKERS
            .iter()
            .map(|(argument, actions)| (argument.to_string(), json!(actions)))
            .collect();
        json!({
            "actions": ACTIONS,
            "argumentTakers": takers,
            "runStates": names(|_| true),
            "finishedRunStates": names(RunState::is_finished),
            // A person can cancel a run that may still move to cancelled or
            // cancelling; a run that is cancelling already finishes on its own.
            "cancellableRunStates": names(|state| state != RunState::Cancelling
                && state
                    .next()
                    .iter()
                    .any(|to| matches!(to, RunState::Cancelled | RunState::Cancelling))),
        })
    }

    /// SPEC-10 U8: each workflow action of slice 10-C has the module access
    /// and the gate operation of its agent or run equivalent.
    #[test]
    fn each_workflow_action_has_its_access_and_gate() {
        use super::gate_of;
        use ax_orchestrator::gate::Operation;
        use ax_orchestrator::Access;
        let args = json!({});
        for (action, module, gate) in [
            ("workflowShow", Access::Read, Operation::Read),
            ("workflowHistory", Access::Read, Operation::Read),
            ("workflowTemplates", Access::Read, Operation::Read),
            ("workflowValidate", Access::Read, Operation::Read),
            ("workflowRestore", Access::Author, Operation::ChangeWorkflow),
            (
                "workflowTemplateInstall",
                Access::Author,
                Operation::ChangeWorkflow,
            ),
            ("workflowRetry", Access::Execute, Operation::StartRun),
            ("workflowReject", Access::Execute, Operation::Approve),
            ("workflowApprove", Access::Execute, Operation::Approve),
        ] {
            assert!(ACTIONS.contains(&action), "{action}");
            assert_eq!(gate_of(action, &args), Some((module, gate)), "{action}");
        }
    }

    /// SPEC-12 V9: an action without a row has no gate, so the dispatcher
    /// refuses it; the state decides the gate of the kill switch and of a
    /// migration's dry run, as before.
    #[test]
    fn the_gate_comes_from_the_table_only() {
        use super::gate_of;
        use ax_orchestrator::gate::Operation;
        use ax_orchestrator::Access;
        assert_eq!(gate_of("agentErase", &json!({})), None);
        assert_eq!(gate_of("", &json!({})), None);
        for (action, state, want) in [
            (
                "killSwitch",
                Some("on"),
                (Access::Shutdown, Operation::KillSwitchOn),
            ),
            (
                "killSwitch",
                Some("off"),
                (Access::Author, Operation::KillSwitchOff),
            ),
            (
                "killSwitch",
                None,
                (Access::Author, Operation::KillSwitchOff),
            ),
            (
                "agentMigrate",
                Some("dryRun"),
                (Access::Read, Operation::ChangeAgent),
            ),
            (
                "agentMigrate",
                Some("run"),
                (Access::Author, Operation::ChangeAgent),
            ),
            (
                "agentMigrate",
                None,
                (Access::Author, Operation::ChangeAgent),
            ),
            (
                "agentDisable",
                Some("on"),
                (Access::Shutdown, Operation::DisableAgent),
            ),
            ("runs", Some("failed"), (Access::Read, Operation::Read)),
        ] {
            let args = match state {
                Some(state) => json!({ "state": state }),
                None => json!({}),
            };
            assert_eq!(gate_of(action, &args), Some(want), "{action} {state:?}");
        }
    }

    /// SPEC-12 V9: the interface runs no SQL of its own; every read and
    /// write goes through a service function.
    #[test]
    fn the_interface_holds_no_sql() {
        let source = include_str!("orchestration.rs");
        let code = source.split("#[cfg(test)]").next().unwrap_or_default();
        let found = sql_in(code);
        assert!(found.is_empty(), "SQL in the MCP interface: {found:?}");
    }

    /// The lines of `code` that run SQL: a sqlx query, or a statement word
    /// at the start of a string.
    pub(crate) fn sql_in(code: &str) -> Vec<String> {
        const MARKS: &[&str] = &[
            "sqlx::query",
            "query_as(",
            "query_scalar(",
            ".execute(",
            ".fetch_one(",
            ".fetch_all(",
            ".fetch_optional(",
            "\"SELECT ",
            "\"INSERT ",
            "\"UPDATE ",
            "\"DELETE ",
            "\"WITH ",
            "\"PRAGMA ",
        ];
        code.lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .filter(|line| MARKS.iter().any(|mark| line.contains(mark)))
            .map(|line| line.trim().to_string())
            .collect()
    }

    #[test]
    fn the_sql_check_finds_sql() {
        let found = sql_in(
            "let n = sqlx::query_scalar(\"SELECT COUNT(*) FROM orch_runs\")\n    .fetch_one(&pool);\n// SELECT in a comment\nlet help = \"select an agent\";",
        );
        assert_eq!(found.len(), 2, "{found:?}");
    }

    /// SPEC-12 V9: every action the dispatcher accepts has exactly one row in
    /// the call-site table, and every row names an action.
    #[test]
    fn every_action_has_one_call_site() {
        use super::CALL_SITES;
        let missing: Vec<&str> = ACTIONS
            .iter()
            .copied()
            .filter(|action| {
                CALL_SITES
                    .iter()
                    .filter(|site| site.action == *action)
                    .count()
                    != 1
            })
            .collect();
        let unknown: Vec<&str> = CALL_SITES
            .iter()
            .map(|site| site.action)
            .filter(|action| !ACTIONS.contains(action))
            .collect();
        let unnamed: Vec<&str> = CALL_SITES
            .iter()
            .filter(|site| site.service.trim().is_empty() || site.gates.is_empty())
            .map(|site| site.action)
            .collect();
        assert!(
            unnamed.is_empty(),
            "rows without a gate or a service function: {unnamed:?}"
        );
        assert!(
            missing.is_empty() && unknown.is_empty(),
            "actions without exactly one call-site row: {missing:?}; rows of no action: {unknown:?}"
        );
    }

    #[test]
    fn the_admin_fixture_matches_the_server() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../ax-admin/web-ui/src/orchestrationContract.json");
        let want = format!(
            "{}\n",
            serde_json::to_string_pretty(&contract()).expect("json")
        );
        if std::env::var_os("AX_UPDATE_FIXTURES").is_some() {
            std::fs::write(&path, &want).expect("write the fixture");
        }
        // A Windows checkout with `core.autocrlf` turns the fixture's line ends into CRLF; the
        // contract is the text, not its line ends (`.gitattributes` also keeps this file LF).
        let have = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        assert_eq!(
            have,
            want,
            "{} is out of date; run this test with AX_UPDATE_FIXTURES=1",
            path.display()
        );
    }
}

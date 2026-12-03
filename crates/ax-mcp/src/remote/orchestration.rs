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
    events, schedule, vendor, workflow, Access, ConfigFiles, ModuleSource, ModuleStatus, Registry,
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
    "schedulePreview",
    "workflowValidate",
    "limitsSet",
    "templates",
    "templateInstall",
    "module",
];

pub fn definition() -> Value {
    json!({
        "name": "ax_orchestration",
        "description": "Remote MCP only. Agents, schedules, workflows, runs, events, vendors and workers of this project. Read actions: module (whether the optional module is on, and its settings; opens no database), overview, agents, agent, agentHistory, schedules, scheduleNext, schedulePreview, runs, run, runSnapshot (the sealed context manifest of a run), workflows, workflowValidate, workflowRuns, workflowRun, events, vendors, workers, limits, templates. Change actions: templateInstall, limitsSet, agentSave, agentEnable, agentDisable, scheduleSave, schedulePause, scheduleResume, scheduleTrigger, runStart, runCancel, runApprove, runRetry, killSwitch, workflowSave, workflowStart, workflowApprove, workflowCancel. The server records runs and its orchestration service executes them; workers reports whether that service runs. While the module is off (Settings > Optional modules), only reading and stopping are allowed, and only on data that is stored already.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ACTIONS },
                "id": { "type": "string", "description": "Agent, schedule, run, workflow or workflow run id" },
                "node": { "type": "string", "description": "Workflow node id, for workflowApprove" },
                "body": { "type": "object", "description": "Definition for agentSave, scheduleSave, workflowSave" },
                "prompt": { "type": "string" },
                "state": { "type": "string", "description": "on or off, for killSwitch" },
                "limit": { "type": "integer", "minimum": 1, "maximum": 500 },
                "resolved": { "type": "boolean" },
                "vendor": { "type": "string" }
            },
            "required": ["action"],
            "additionalProperties": false
        }
    })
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

async fn open(root: &Path) -> Result<(Registry, sqlx::SqlitePool, Option<String>), String> {
    let global_path = ax_global_db::global_db_path().map_err(err)?;
    let global = ax_global_db::open_and_init(&global_path)
        .await
        .map_err(err)?;
    let database = ax_db::Database::open(&root.join(".ax").join("ax.db"))
        .await
        .map_err(err)?;
    let pool = database.pool().clone();
    let warning = crate::orchestration_host::refresh_policy_agents(&pool, root).await;
    let registry = Registry::new(global, Some(pool.clone()))
        .with_module(module_source(root))
        .with_definitions(crate::orchestration_host::policy_definitions(&pool, root));
    Ok((registry, pool, warning))
}

/// The machine config and the project's `ax.json`, read again for every check.
fn module_source(root: &Path) -> std::sync::Arc<dyn ModuleSource> {
    ConfigFiles::new(ax_utils::paths::home_dir().as_deref(), Some(root)).shared()
}

/// What an action does, for the module gate.
fn access(action: &str, args: &Value) -> Access {
    match action {
        "runCancel" | "schedulePause" | "agentDisable" | "workflowCancel" => Access::Shutdown,
        "killSwitch" if args.get("state").and_then(Value::as_str) == Some("on") => Access::Shutdown,
        "runStart" | "runApprove" | "runRetry" | "scheduleTrigger" | "workflowStart"
        | "workflowApprove" => Access::Execute,
        "agentMigrate" if args.get("state").and_then(Value::as_str) == Some("dryRun") => {
            Access::Read
        }
        "agentSave" | "agentEnable" | "agentMigrate" | "scheduleSave" | "scheduleResume"
        | "limitsSet" | "templateInstall" | "workflowSave" | "killSwitch" => Access::Author,
        _ => Access::Read,
    }
}

fn module_text(status: &ModuleStatus) -> String {
    match &status.reason {
        None => "Agent orchestration is on".to_string(),
        Some(reason) => format!("{reason}; turn it on under Settings > Optional modules"),
    }
}

/// The gate operation of one action (SPEC-05 X13).
fn operation(action: &str, args: &Value) -> Operation {
    match action {
        "agentSave" | "agentMigrate" | "templateInstall" => Operation::ChangeAgent,
        "agentEnable" => Operation::EnableAgent,
        "agentDisable" => Operation::DisableAgent,
        "scheduleSave" | "schedulePause" | "scheduleResume" => Operation::ChangeSchedule,
        "scheduleTrigger" | "runStart" | "runRetry" | "workflowStart" => Operation::StartRun,
        "runCancel" | "workflowCancel" => Operation::Cancel,
        "runApprove" | "workflowApprove" => Operation::Approve,
        "killSwitch" if args.get("state").and_then(Value::as_str) == Some("on") => {
            Operation::KillSwitchOn
        }
        "killSwitch" => Operation::KillSwitchOff,
        "limitsSet" => Operation::SetBudget,
        "workflowSave" => Operation::ChangeWorkflow,
        _ => Operation::Read,
    }
}

/// Runs one `ax_orchestration` action for the project at `root`, as the
/// machine's owner. `actor` is written to the audit trail of every change.
pub async fn tool(root: &Path, args: &Value, actor: &str) -> Result<Value, String> {
    tool_as(root, args, &Identity::Owner, actor).await
}

/// Runs one `ax_orchestration` action for a remote credential: the gate
/// checks its operation class, global agents are refused (SPEC-05 X18), and
/// the credential's id is the audit actor.
pub async fn remote_tool(root: &Path, args: &Value, identity: &Identity) -> Result<Value, String> {
    let actor = identity.actor("remote");
    tool_as(root, args, identity, &actor).await
}

async fn tool_as(
    root: &Path,
    args: &Value,
    identity: &Identity,
    actor: &str,
) -> Result<Value, String> {
    let arguments = args.as_object().ok_or("Tool arguments must be an object")?;
    const KNOWN: &[&str] = &[
        "action", "id", "node", "body", "prompt", "state", "limit", "resolved", "vendor", "session",
    ];
    if let Some(unknown) = arguments.keys().find(|key| !KNOWN.contains(&key.as_str())) {
        return Err(format!("unknown argument {unknown}"));
    }
    let action = text(args, "action")?;
    if !ACTIONS.contains(&action) {
        return Err(format!("unknown action {action}"));
    }
    // The gate comes first: an action the module refuses opens no database.
    let module = module_source(root).status();
    if action == "module" {
        return Ok(json!({ "text": module_text(&module), "module": value(&module)? }));
    }
    module.require(access(action, args)).map_err(err)?;
    let (registry, pool, warning) = open(root).await?;
    // Grants and other changes are checked against this caller (SPEC-05 X15).
    let registry = registry.with_identity(identity.clone());
    ax_orchestrator::gate::check(Some(&pool), identity, operation(action, args))
        .await
        .map_err(err)?;
    let remote = matches!(
        identity,
        Identity::ProjectAdmin { .. } | Identity::Client { .. }
    );
    if remote && matches!(action, "agentSave" | "agentEnable" | "agentDisable") {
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
    let reads_policy = matches!(action, "agents" | "agent" | "agentHistory");
    // Every answer, an error too, carries a failed refresh: the agents it
    // speaks of are the ones indexed before.
    let answered: Result<Value, String> = async {
    let stored = ax_orchestrator::has_tables(&pool).await.map_err(err)?;
    if !module.enabled && !reads_policy && !stored {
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
    let (summary, data) = match action {
        "overview" => {
            let agents = registry.list(false).await.map_err(err)?;
            let schedules = schedule::list(&pool).await.map_err(err)?;
            let recent = runs::list_runs(&pool, None, None, 200).await.map_err(err)?;
            let count = |state: &str| {
                recent
                    .iter()
                    .filter(|run| run.state.as_str() == state)
                    .count()
            };
            let finished = count("completed") + count("failed") + count("timed_out");
            let data = json!({
                "orchestrationEnabled": module.enabled,
                "module": value(&module)?,
                "service": value(&ax_orchestrator::service::lease_holder(&pool).await.map_err(err)?)?,
                "killSwitch": runs::kill_switch(&pool).await.map_err(err)?,
                "agents": agents.len(),
                "enabledAgents": agents.iter().filter(|agent| agent.enabled).count(),
                "schedules": schedules.len(),
                "activeSchedules": schedules.iter().filter(|record| record.enabled).count(),
                "running": count("running") + count("preparing"),
                "queued": count("queued"),
                "waitingForApproval": count("waiting_for_approval"),
                "recentFailures": count("failed") + count("timed_out"),
                "successRate": (finished > 0).then(|| count("completed") as f64 / finished as f64),
                "knownCostUsd": recent.iter().filter_map(|run| run.cost_usd).sum::<f64>(),
                "runsWithUnknownCost": recent.iter().filter(|run| run.cost_usd.is_none() && run.state.is_finished()).count(),
                "upcoming": schedules.iter().filter_map(|record| record.next_run_at.map(|at| json!({ "schedule": record.schedule.id, "at": at }))).collect::<Vec<_>>(),
            });
            ("Overview".to_string(), data)
        }
        "agents" => {
            let agents = registry.list(true).await.map_err(err)?;
            // Without orchestration tables there are no schedules or runs,
            // and reading must not create the tables.
            let (schedules, recent) = if stored {
                (
                    schedule::list(&pool).await.map_err(err)?,
                    runs::list_runs(&pool, None, None, 500).await.map_err(err)?,
                )
            } else {
                (Vec::new(), Vec::new())
            };
            let rows: Vec<Value> = agents
                .iter()
                .map(|agent| {
                    let id = &agent.definition.id;
                    let mine: Vec<_> = recent.iter().filter(|run| &run.agent_id == id).collect();
                    let done = mine.iter().filter(|run| run.state.as_str() == "completed").count();
                    let ended = mine.iter().filter(|run| run.state.is_finished()).count();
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
                        "successRate": (ended > 0).then(|| done as f64 / ended as f64),
                        "knownCostUsd": mine.iter().filter_map(|run| run.cost_usd).sum::<f64>(),
                        "version": agent.version,
                    })
                })
                .collect();
            (format!("{} agents", rows.len()), json!({ "agents": rows }))
        }
        "agent" => {
            let id = text(args, "id")?;
            let record = registry.get(id).await.map_err(err)?;
            let resolved = registry
                .resolve(id, args.get("vendor").and_then(Value::as_str))
                .await
                .map(|agent| value(&agent))
                .map_err(err);
            let data = json!({
                "agent": value(&record)?,
                "resolved": resolved.clone().ok().transpose()?,
                "resolveError": resolved.err(),
                "runs": value(&if stored {
                    runs::list_runs(&pool, Some(id), None, limit).await.map_err(err)?
                } else {
                    Vec::new()
                })?,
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
            let definition: ax_orchestrator::AgentDefinition =
                serde_json::from_value(body()?).map_err(err)?;
            let saved = match registry.get(&definition.id).await {
                Ok(current) => {
                    registry
                        .save(&definition.id.clone(), definition, current.version, actor)
                        .await
                }
                Err(_) => {
                    registry
                        .create(ax_orchestrator::Scope::Project, definition, actor)
                        .await
                }
            }
            .map_err(err)?;
            (
                format!("{} is at v{}", saved.definition.id, saved.version),
                value(&saved)?,
            )
        }
        "agentMigrate" => {
            // `state`: `dryRun` (report only), `run`, or `rollback`.
            let state = args
                .get("state")
                .and_then(Value::as_str)
                .unwrap_or("dryRun");
            let report = match state {
                "dryRun" | "run" => {
                    let report =
                        crate::agent_migration::migrate(&registry, &pool, root, state == "dryRun")
                            .await?;
                    value(&report)?
                }
                "rollback" => {
                    let report = crate::agent_migration::rollback(&pool, root, None).await?;
                    value(&report)?
                }
                other => {
                    return Err(format!(
                        "unknown state {other}: use dryRun, run or rollback"
                    ))
                }
            };
            if state != "dryRun" {
                runs::audit(&pool, actor, action, state, "")
                    .await
                    .map_err(err)?;
            }
            (format!("agent migration: {state}"), report)
        }
        "agentEnable" | "agentDisable" => {
            let id = text(args, "id")?;
            registry
                .set_enabled(id, action == "agentEnable")
                .await
                .map_err(err)?;
            runs::audit(&pool, actor, action, id, "")
                .await
                .map_err(err)?;
            (format!("{id}: {action}"), json!({ "id": id }))
        }
        "schedules" => {
            let schedules = schedule::list(&pool).await.map_err(err)?;
            (
                format!("{} schedules", schedules.len()),
                json!({ "schedules": value(&schedules)? }),
            )
        }
        "scheduleSave" => {
            let parsed: schedule::Schedule = serde_json::from_value(body()?).map_err(err)?;
            let saved = schedule::save(&registry, parsed, actor)
                .await
                .map_err(err)?;
            (
                format!("{} is at v{}", saved.schedule.id, saved.version),
                value(&saved)?,
            )
        }
        "schedulePause" | "scheduleResume" => {
            let id = text(args, "id")?;
            let record = schedule::set_enabled(&pool, id, action == "scheduleResume", actor)
                .await
                .map_err(err)?;
            (format!("{id}: {action}"), value(&record)?)
        }
        "scheduleTrigger" => {
            let run = schedule::trigger_now(&registry, text(args, "id")?, actor)
                .await
                .map_err(err)?;
            (
                format!("run {} is {}", run.id, run.state.as_str()),
                value(&run)?,
            )
        }
        "scheduleNext" => {
            let record = schedule::get(&pool, text(args, "id")?).await.map_err(err)?;
            let times = schedule::next_times(&record.schedule, runs::now_ms(), 10).map_err(err)?;
            (
                format!("{} fire times", times.len()),
                json!({ "times": times }),
            )
        }
        "runs" => {
            let found = runs::list_runs(&pool, args.get("id").and_then(Value::as_str), None, limit)
                .await
                .map_err(err)?;
            (
                format!("{} runs", found.len()),
                json!({ "runs": value(&found)? }),
            )
        }
        "run" => {
            let id = text(args, "id")?;
            let run = runs::get_run(&pool, id).await.map_err(err)?;
            let data = json!({
                "run": value(&run)?,
                "events": value(&runs::events(&pool, id).await.map_err(err)?)?,
                "logs": value(&runs::logs(&pool, id, 0).await.map_err(err)?)?,
            });
            (format!("run {id} is {}", run.state.as_str()), data)
        }
        "runSnapshot" => {
            // The sealed context manifest (SPEC-05 X20), as `ax run snapshot`
            // prints it; a run from before manifests has its snapshot.
            let id = text(args, "id")?;
            let body = runs::sealed_body(&pool, id)
                .await
                .map_err(|error| match error {
                    ax_orchestrator::Error::NotFound(_) => format!("run {id} has no snapshot"),
                    other => other.to_string(),
                })?;
            let manifest = runs::manifest(&pool, id).await.map_err(err)?;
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
        "runStart" => {
            let run = runs::create_run(
                &registry,
                NewRun {
                    agent_id: text(args, "id")?.to_string(),
                    prompt: args
                        .get("prompt")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    trigger_kind: "manual".into(),
                    trigger_ref: Some(actor.to_string()),
                    ..NewRun::default()
                },
            )
            .await
            .map_err(err)?;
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
            let run = runs::approve_run(&registry, text(args, "id")?, actor)
                .await
                .map_err(err)?;
            (
                format!("run {} is {}", run.id, run.state.as_str()),
                value(&run)?,
            )
        }
        "runRetry" => {
            let run = runs::retry_run(&registry, text(args, "id")?, actor)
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
            // Checks a schedule that is not stored yet and says when it would fire.
            let parsed: schedule::Schedule = serde_json::from_value(body()?).map_err(err)?;
            schedule::validate(&parsed).map_err(err)?;
            let times = schedule::next_times(&parsed, runs::now_ms(), 60).map_err(err)?;
            (
                format!("valid; {} fire times ahead", times.len()),
                json!({ "valid": true, "times": times }),
            )
        }
        "workflowValidate" => {
            let flow: workflow::Workflow = serde_json::from_value(body()?).map_err(err)?;
            let order = workflow::validate(&flow).map_err(err)?;
            (
                "valid".to_string(),
                json!({ "valid": true, "order": order }),
            )
        }
        "limitsSet" => {
            let limits: runs::PeriodLimits = serde_json::from_value(body()?).map_err(err)?;
            runs::set_period_limits(&pool, limits, actor)
                .await
                .map_err(err)?;
            ("Period limits stored".to_string(), value(&limits)?)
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
                None,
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
            let limits = runs::period_limits(&pool).await.map_err(err)?;
            ("Period limits".to_string(), value(&limits)?)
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
            let flow: workflow::Workflow = serde_json::from_value(body()?).map_err(err)?;
            let id = flow.id.clone();
            let version = workflow::save(&registry, flow, actor).await.map_err(err)?;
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
            let run = workflow::status(&pool, text(args, "id")?)
                .await
                .map_err(err)?;
            (
                format!("workflow run {} is {}", run.id, run.state),
                value(&run)?,
            )
        }
        "workflowStart" => {
            let input = args
                .get("prompt")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let run = workflow::start(&registry, text(args, "id")?, input, actor)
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
            let found = events::list(&pool, limit).await.map_err(err)?;
            (
                format!("{} events", found.len()),
                json!({ "events": value(&found)? }),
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
            (
                "Vendor capability matrix".to_string(),
                json!({ "matrix": matrix, "detected": value(&detected)? }),
            )
        }
        "workers" => {
            let runtimes: Vec<vendor::Detection> = vendor::adapters()
                .iter()
                .map(|adapter| adapter.detect(root))
                .collect::<Result<Vec<_>, _>>()
                .map_err(err)?
                .into_iter()
                .filter(|detection| detection.executable.is_some())
                .collect();
            let active = runs::list_runs(&pool, None, None, 200).await.map_err(err)?;
            let holders: std::collections::BTreeSet<String> = active
                .iter()
                .filter(|run| run.state.is_active())
                .filter_map(|run| run.lease_owner.clone())
                .collect();
            // The worker is the orchestration service that holds this project's
            // lease, as it reported itself; none when no service runs.
            let service = ax_orchestrator::service::lease_holder(&pool)
                .await
                .map_err(err)?
                .filter(|holder| holder.live);
            let workers: Vec<Value> = service
                .iter()
                .map(|holder| {
                    json!({
                        "id": holder.owner, "kind": holder.host, "os": std::env::consts::OS,
                        "arch": std::env::consts::ARCH, "orchestrationEnabled": module.enabled,
                        "module": module, "runtimes": runtimes, "activeClaims": holders,
                        "isolation": ["git worktree per run that writes files, in a Git repository"],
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
                json!({ "workers": workers, "host": if service.is_some() { "running" } else { "absent" } }),
            )
        }
        _ => return Err(format!("unknown action {action}")),
    };
    let mut result = match data {
        Value::Object(map) => Value::Object(map),
        other => json!({ "value": other }),
    };
    result["text"] = json!(summary);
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

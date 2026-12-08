//! The reads behind the structured agent editor (agent-orchestration-overhaul
//! SPEC-08 U3, U4): one preview of an agent or a draft, and the items its
//! context pickers offer. The remote `ax_orchestration` actions
//! `agentPreview` and `contextOptions` and the CLI's `ax agent preview` and
//! `ax agent context-options` call these, so both answer the same.

use std::path::Path;

use ax_orchestrator::exec::{unenforced_controls, ContextProvider, Enforced};
use ax_orchestrator::{AgentDefinition, Registry, ResolvedAgent, Scope};
use serde_json::{json, Value};

/// What a preview is of: a stored agent, or a definition that is not stored.
#[derive(Clone, Copy)]
pub enum Subject<'a> {
    Stored(&'a str),
    Draft(&'a AgentDefinition),
    /// A policy agent as `ax_policy_manage` saves it: a project agent, or with
    /// `overrides: global` this project's override of a global agent.
    Policy(&'a ax_policy::AgentFrontmatter, &'a str),
}

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// The five controls a definition can restrict, by grant key.
const CONTROLS: [(&str, &str); 5] = [
    ("network", "Network"),
    ("filesystem", "Filesystem"),
    ("git", "Git commit and push"),
    ("deploy", "Deployment"),
    ("tools", "Tool lists"),
];

/// Each control: whether the agent restricts it and whether the vendor's
/// runtime on this machine enforces that restriction. A restriction the
/// runtime does not enforce is an instruction only.
fn controls(agent: &ResolvedAgent, vendor: Option<&str>) -> Value {
    // As a run does: push and deployment are switched off without their grant.
    let granted = |key: &str| agent.grants.contains_key(key);
    let mut agent = agent.clone();
    if !granted("git") {
        agent.merged.permissions.git_push = false;
    }
    if !granted("deploy") {
        agent.merged.permissions.deploy = false;
    }
    let agent = &agent;
    // With nothing enforced, every restriction the agent makes is listed.
    let restricted = unenforced_controls(agent, Enforced::default());
    let adapter = vendor.and_then(|vendor| ax_orchestrator::vendor::adapter(vendor).ok());
    let unenforced = unenforced_controls(
        agent,
        adapter
            .as_ref()
            .map(|adapter| adapter.enforced())
            .unwrap_or_default(),
    );
    let claims = adapter
        .as_ref()
        .map(|adapter| adapter.claims())
        .unwrap_or_else(|| json!({}));
    let rows: Vec<Value> = CONTROLS
        .iter()
        .map(|(key, label)| {
            let restricts = restricted.iter().any(|(name, _)| name == key);
            let enforced = restricts && !unenforced.iter().any(|(name, _)| name == key);
            json!({
                "key": key,
                "label": label,
                "restricted": restricts,
                "enforced": enforced,
                "claim": claims.get(*key).cloned().unwrap_or(Value::Null),
                "granted": granted(key),
            })
        })
        .collect();
    Value::Array(rows)
}

/// What the vendor's runtime does not enforce while the agent runs, as
/// `exec::unenforced` lists it for a run: the restrictions (push and
/// deployment switched off without their grant, as a run does) and
/// `cost cap (post-hoc)` when the agent sets `budget.maxCostUsd`.
fn unenforced_labels(agent: &ResolvedAgent, vendor: Option<&str>) -> Vec<String> {
    let mut agent = agent.clone();
    if !agent.grants.contains_key("git") {
        agent.merged.permissions.git_push = false;
    }
    if !agent.grants.contains_key("deploy") {
        agent.merged.permissions.deploy = false;
    }
    let enforced = vendor
        .and_then(|vendor| ax_orchestrator::vendor::adapter(vendor).ok())
        .map(|adapter| adapter.enforced())
        .unwrap_or_default();
    ax_orchestrator::exec::unenforced(&agent, enforced)
}

/// The agent resolved for `vendor`, the stored record of its id, and whether
/// a draft differs from that record.
async fn resolve(
    registry: &Registry,
    subject: Subject<'_>,
    vendor: Option<&str>,
) -> Result<
    (
        ax_orchestrator::Preview,
        Option<ax_orchestrator::AgentRecord>,
        bool,
    ),
    String,
> {
    // `unsaved`: a draft that differs from the stored agent of its id; a run
    // uses the stored version, not the draft.
    Ok(match subject {
        Subject::Stored(id) => (
            registry.preview(id, vendor).await.map_err(err)?,
            Some(registry.get(id).await.map_err(err)?),
            false,
        ),
        Subject::Draft(definition) => draft(registry, definition, vendor).await?,
        Subject::Policy(frontmatter, body) => {
            let definition =
                crate::orchestration_host::definition_of(frontmatter, body).map_err(err)?;
            let record = stored_record(registry, &definition.id).await?;
            let global = record
                .as_ref()
                .is_some_and(|record| record.scope == Scope::Global);
            let overrides = frontmatter.properties.get("overrides") == Some(&json!("global"));
            if overrides {
                // The global agent with this draft in place of the stored
                // override (review 08-2), as a save would make it.
                let patch = definition.patch();
                let (preview, stored) = registry
                    .preview_override(&definition.id, &patch, vendor)
                    .await
                    .map_err(err)?;
                let unsaved = stored.as_ref() != Some(&patch);
                (preview, record, unsaved)
            } else if global {
                // The save refuses it; the preview does not pretend otherwise.
                return Err(format!(
                    "policy agent {} has the id of a global agent: add `overrides: global` to make it this project's override",
                    definition.id
                ));
            } else {
                draft(registry, &definition, vendor).await?
            }
        }
    })
}

/// The stored record of `id`, and why the stored agent cannot be read when
/// it cannot. A global agent stays its record also beside a project file that
/// conflicts with it (review 08-5); an unreadable project agent is no record,
/// so a draft that fixes it is previewed (review 08-4). A store that cannot be
/// read is an error, not a new agent.
pub async fn stored_state(
    registry: &Registry,
    id: &str,
) -> Result<(Option<ax_orchestrator::AgentRecord>, Option<String>), String> {
    match registry.lookup(id).await.map_err(err)? {
        (Some(record), _) if record.scope == Scope::Global => Ok((Some(record), None)),
        (_, Some(ax_orchestrator::Error::Invalid(problem))) => Ok((None, Some(problem))),
        (_, Some(problem)) => Err(err(problem)),
        (record, None) => Ok((record, None)),
    }
}

/// The checks of the `agentSave` a definition would make, nothing stored
/// (MCP `agentValidate`, review 08-1): a remote credential cannot save a
/// global agent, and a store that cannot be read is not a new agent. The
/// body is judged, not a stored file of its id that cannot be read (review
/// 08-5): that is no record here.
pub async fn check_save(
    registry: &Registry,
    definition: &AgentDefinition,
    remote: bool,
) -> ax_orchestrator::Result<()> {
    match stored_state(registry, &definition.id).await {
        Ok((Some(record), _)) if remote && record.scope == Scope::Global => {
            Err(ax_orchestrator::Error::Invalid(format!(
                "{}: global agents are changed on the machine (ax agent …)",
                definition.id
            )))
        }
        Ok((Some(record), _)) => registry.check_definition(record.scope, definition).await,
        Ok((None, _)) => registry.check_definition(Scope::Project, definition).await,
        Err(error) => Err(ax_orchestrator::Error::Storage(error)),
    }
}

async fn stored_record(
    registry: &Registry,
    id: &str,
) -> Result<Option<ax_orchestrator::AgentRecord>, String> {
    Ok(stored_state(registry, id).await?.0)
}

/// Why the stored agent `id` cannot be read, when it cannot.
async fn unreadable(registry: &Registry, id: &str) -> Option<String> {
    stored_state(registry, id)
        .await
        .ok()
        .and_then(|(_, problem)| problem)
}

/// A definition that is not stored, merged as if it were saved in the scope
/// of the stored agent of its id (project when there is none).
async fn draft(
    registry: &Registry,
    definition: &AgentDefinition,
    vendor: Option<&str>,
) -> Result<
    (
        ax_orchestrator::Preview,
        Option<ax_orchestrator::AgentRecord>,
        bool,
    ),
    String,
> {
    let record = stored_record(registry, &definition.id).await?;
    let unsaved = match &record {
        Some(record) => {
            ax_orchestrator::policy_view::as_stored(definition).map_err(err)?
                != ax_orchestrator::policy_view::as_stored(&record.definition).map_err(err)?
        }
        None => true,
    };
    let scope = record
        .as_ref()
        .map_or(Scope::Project, |record| record.scope);
    let preview = registry
        .preview_draft(scope, definition, vendor)
        .await
        .map_err(err)?;
    Ok((preview, record, unsaved))
}

/// The preview of an agent or a draft for one vendor and prompt (SPEC-08 U4):
/// the merged agent and the layers that set each field; the context built by
/// the provider a run uses; each control with its enforcement for the vendor;
/// the cost bound the queue would reserve; and what keeps a run from starting.
pub async fn preview(
    registry: &Registry,
    root: &Path,
    subject: Subject<'_>,
    vendor: Option<&str>,
    prompt: &str,
) -> Result<Value, String> {
    let module = registry.module();
    let (first, stored, unsaved) = resolve(registry, subject, vendor).await?;
    // The vendor a run would get, chosen as the queue chooses it; the agent
    // is resolved for it, as a run resolves it, so that vendor's overrides
    // are in the preview also when no vendor was asked for (review 08-1).
    let runtime = vendor
        .map(str::to_string)
        .or_else(|| first.resolved.merged.vendor.clone())
        .or_else(|| module.machine.default_runtime.clone());
    let preview = match (vendor, runtime.as_deref()) {
        (None, Some(runtime)) => resolve(registry, subject, Some(runtime)).await?.0,
        _ => first,
    };
    let resolved = &preview.resolved;
    // The same provider a run's context comes from (SPEC-05 F), not a copy.
    let context = ax_mcp_context(root, resolved, prompt).await;
    let budget = &resolved.merged.budget;
    // What the queue reserves: the agent's cap, else the perRunDefaultUsd of
    // the narrowest limit that applies to its runs, else the machine's
    // default (SPEC-11 U1, U3). An off module reads no orchestration state.
    let per_run_default = match registry.project() {
        Some(pool) if module.enabled => ax_orchestrator::runs::per_run_default(
            pool,
            &module.machine,
            &ax_orchestrator::runs::BudgetTarget {
                agent_id: resolved.id.clone(),
                vendor: runtime.clone(),
                ..Default::default()
            },
        )
        .await
        .ok()
        .flatten(),
        _ => None,
    };
    let (bound, bound_from) = match (
        budget.max_cost_usd,
        per_run_default,
        module.machine.default_max_cost_usd,
    ) {
        (Some(cost), _, _) => (Some(cost), Some("agent".to_string())),
        (None, Some((cost, limit)), _) => (Some(cost), Some(format!("limit {limit}"))),
        (None, None, Some(cost)) => (Some(cost), Some("machine default".to_string())),
        (None, None, None) => (None, None),
    };
    let mut blockers = Vec::new();
    if !module.enabled {
        blockers.push(format!(
            "{}; turn it on under Settings > Optional modules",
            module.reason.clone().unwrap_or_default()
        ));
    }
    if resolved.kind == ax_orchestrator::AgentKind::Template {
        blockers.push("a template cannot run".to_string());
    }
    match &stored {
        Some(record) if !record.enabled => {
            blockers.push(format!("agent {} is disabled", record.definition.id))
        }
        Some(record) if record.archived => {
            blockers.push(format!("agent {} is archived", record.definition.id))
        }
        Some(_) => {}
        None => match unreadable(registry, &resolved.id).await {
            Some(problem) => blockers.push(format!(
                "the stored agent cannot be read ({problem}); a run starts once a fixed version is saved"
            )),
            None => blockers.push("this definition is not saved".to_string()),
        },
    }
    if let (Some(record), true) = (&stored, unsaved) {
        blockers.push(format!(
            "the draft has changes that are not saved; a run uses the stored v{}",
            record.version
        ));
    }
    match runtime.as_deref() {
        // Runnable as the vendors readiness says it: a runtime here and its
        // command found (review 08-2).
        Some(name) if registry.has_runtime(name) => {
            if ax_orchestrator::vendor::command_found(name) == Some(false) {
                blockers.push(format!(
                    "vendor '{name}' is not installed here: its command is not found on PATH"
                ));
            }
        }
        Some(name) => blockers.push(format!("no runtime for vendor '{name}'")),
        None => blockers.push(
            "no runtime: the agent names no vendor and the machine sets no default".to_string(),
        ),
    }
    let shown_controls = controls(resolved, runtime.as_deref());
    // What a run is refused on unless an operator accepts it for that run.
    let unaccepted: Vec<Value> = shown_controls
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| {
            row["restricted"] == json!(true)
                && row["enforced"] == json!(false)
                && row["granted"] == json!(false)
        })
        .map(|row| row["key"].clone())
        .collect();
    Ok(json!({
        "resolved": serde_json::to_value(resolved).map_err(err)?,
        "origins": serde_json::to_value(&preview.origins).map_err(err)?,
        "context": context,
        "controls": shown_controls,
        // The per-run cap is checked after the run, for every runtime
        // (SPEC-11 U4): `cap` says so when the agent sets one.
        "cost": {
            "boundUsd": bound,
            "from": bound_from,
            "cap": budget.max_cost_usd.map(|_| "post-hoc"),
        },
        "unenforced": unenforced_labels(resolved, runtime.as_deref()),
        "limits": {
            // The run's limits: the machine's defaults fill what the agent
            // leaves open, as a run fills them (review 08-1).
            "maxTurns": budget.max_turns.or(module.machine.default_max_turns.map(u64::from)),
            "maxTurnsFrom": match (budget.max_turns, module.machine.default_max_turns) {
                (Some(_), _) => Some("agent"),
                (None, Some(_)) => Some("machine default"),
                (None, None) => None,
            },
            "timeoutSecs": resolved
                .merged
                .execution_policy
                .timeout_secs
                .unwrap_or(module.machine.default_timeout_secs),
            "timeoutFrom": if resolved.merged.execution_policy.timeout_secs.is_some() {
                "agent"
            } else {
                "machine default"
            },
            "requiresApproval": resolved.merged.execution_policy.requires_approval,
        },
        "readiness": {
            "vendor": runtime,
            "runtimes": ax_orchestrator::exec::RUNTIME_VENDORS,
            "runnable": blockers.is_empty(),
            "blockers": blockers,
            "unaccepted": unaccepted,
        },
        "version": stored.as_ref().map(|record| record.version),
    }))
}

/// The context a run of `agent` with `prompt` gets, or why it cannot be
/// built. A failure is reported as one, never as an empty context.
async fn ax_mcp_context(root: &Path, agent: &ResolvedAgent, prompt: &str) -> Value {
    let provider = crate::orchestration_host::AxContext {
        root: root.to_path_buf(),
    };
    // As a run takes it: empty text adds nothing, and the text is redacted
    // before anyone sees it (review 08-3; exec.rs does the same).
    match provider.context(agent, prompt).await {
        Ok(Some(built)) if !built.text.trim().is_empty() => json!({
            "built": true,
            "text": ax_orchestrator::redact(&built.text),
            "matchedRules": built.matched_rules,
            "matchedSkills": built.matched_skills,
            "budget": built.budget,
        }),
        Ok(_) => json!({
            "built": true,
            "text": "",
            "matchedRules": [],
            "matchedSkills": [],
            "budget": Value::Null,
            "note": "nothing to add: the agent has no description and the prompt is empty",
        }),
        Err(error) => json!({ "built": false, "error": error }),
    }
}

/// What the editor's context pickers offer (SPEC-08 U3): the project's rules
/// and skills, its specs with their plans, and the memory tags in use.
pub async fn context_options(pool: &sqlx::SqlitePool, root: &Path) -> Result<Value, String> {
    let rules = ax_policy::list_rules_enriched(pool, root)
        .await
        .map_err(|error| format!("rules: {error}"))?;
    let skills = ax_policy::list_skills_enriched(pool, root)
        .await
        .map_err(|error| format!("skills: {error}"))?;
    let specs = ax_usage::list_specs(pool)
        .await
        .map_err(|error| format!("specs: {error}"))?;
    // Every kept memory, as a run's tag selection reads them (review 08-3).
    let mut tags: std::collections::BTreeMap<String, usize> = Default::default();
    crate::tools::each_kept_memory(pool, |memory| {
        for tag in memory.tags {
            *tags.entry(tag).or_default() += 1;
        }
    })
    .await?;
    let plans: Vec<Value> = specs
        .iter()
        .flat_map(|spec| {
            spec.plans.iter().map(move |plan| {
                json!({
                    "id": plan.id,
                    "title": plan.title,
                    "spec": spec.id,
                    "status": plan.latest_status,
                })
            })
        })
        .collect();
    Ok(json!({
        "rules": rules.iter().map(|rule| json!({
            "id": rule.id,
            "level": rule.level,
            "alwaysApply": rule.always_apply,
            "scope": rule.scope,
            "enabled": rule.enabled,
            "status": rule.status,
            "tags": rule.tags,
        })).collect::<Vec<_>>(),
        "skills": skills.iter().map(|skill| json!({
            "name": skill.name,
            "description": skill.description,
            "alwaysApply": skill.always_apply,
            "scope": skill.scope,
            "enabled": skill.enabled,
            "status": skill.status,
            "tags": skill.tags,
        })).collect::<Vec<_>>(),
        "specs": specs.iter().map(|spec| json!({
            "id": spec.id,
            "title": spec.title,
            "status": spec.latest_status,
            "approvedVersion": spec.approved_version,
        })).collect::<Vec<_>>(),
        "plans": plans,
        "memoryTags": tags.into_iter().map(|(tag, count)| json!({ "tag": tag, "count": count })).collect::<Vec<_>>(),
    }))
}

/// Readiness per vendor (SPEC-08 U5, Q8-4): whether its CLI is installed
/// (detection), whether ax has a runtime for it here, the matrix state of
/// its runtime (`not_verified` until a run is recorded), and authentication,
/// which is not checked: ax runs no sign-in probe. A vendor is runnable when
/// it is installed and ax has a runtime for it. No model catalog is given.
pub fn vendor_readiness(
    registry: &Registry,
    detected: &[ax_orchestrator::vendor::Detection],
) -> Result<Value, String> {
    let matrix = ax_orchestrator::vendor::matrix().map_err(err)?;
    let rows: Vec<Value> = matrix["vendors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let id = entry["id"].as_str()?;
            let detection = detected.iter().find(|found| found.vendor == id);
            let installed = detection.is_some_and(|found| found.executable.is_some());
            let runtime = registry.has_runtime(id);
            let state = entry["runtime"].as_str().unwrap_or("not_verified");
            Some(json!({
                "vendor": id,
                "name": entry["name"],
                "installed": installed,
                "version": detection.and_then(|found| found.version.clone()),
                "runtime": runtime,
                "runnable": installed && runtime,
                "matrixRuntime": state,
                "verified": state != "not_verified",
                "authentication": "not checked",
            }))
        })
        .collect();
    Ok(Value::Array(rows))
}

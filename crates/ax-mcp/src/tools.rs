//! MCP tools - ax_explore, ax_search, ax_status, policy tools, etc.

use std::path::{Path, PathBuf};

use ax_context::{format_context_as_markdown, format_explore_text};
use ax_core::Ax;
use ax_extraction::orchestrator::IndexOptions;
use ax_policy::{
    detect_directive, finalize_proposal, propose_rule_from_prompt, GuardOp, MatchInput,
    MatchResult, PolicyStatus, PolicyStore, RuleFrontmatter,
};
use ax_reasoning::{maybe_synthesize_explore, ExploreOffloadMeta};
use ax_types::{
    BuildContextOptions, ExploreOptions, Node, SearchOptions, SearchResult, Subgraph, TaskInput,
};
use serde_json::{json, Value};

pub struct ToolHandler;

impl ToolHandler {
    pub async fn list_tools(project_has_policy: bool) -> Value {
        let mut tools = vec![explore_tool()];
        // ax_preflight + ax_policy_capture are ALWAYS advertised, even when the
        // project has no policy yet. Otherwise directive capture can never
        // bootstrap: the tool that would create the first rule is hidden until
        // a rule already exists (chicken-and-egg). The first capture save
        // creates the policy store. Tools that only make sense with existing
        // policy (rules/skill/guard) stay gated.
        tools.push(preflight_tool());
        tools.push(capture_tool());
        if project_has_policy {
            tools.push(rules_tool());
            tools.push(skill_tool());
            tools.push(guard_tool());
        }
        tools.extend(extra_tools());
        advertise_fresh(&mut tools);
        // Lean default: core tools only. Extras via AX_MCP_TOOLS=all|name,name.
        // Unlisted tools remain callable (call_tool is not filtered).
        crate::tool_filter::filter_tools_list(&mut tools);
        json!({ "tools": tools })
    }

    /// Definitions of the named tools from the full catalog, ignoring the
    /// `AX_MCP_TOOLS` discovery filter. Unknown names are skipped.
    pub fn tool_definitions(names: &[&str]) -> Vec<Value> {
        let catalog = extra_tools();
        names
            .iter()
            .filter_map(|name| catalog.iter().find(|tool| tool["name"] == *name).cloned())
            .collect()
    }

    pub async fn call_tool(ax: &mut Ax, name: &str, params: Value) -> Result<Value, String> {
        crate::request_context::validate(ax.project_root(), &params)?;
        match name {
            "ax_explore" => explore(ax, params).await,
            "ax_preflight" => preflight(ax, params).await,
            "ax_rules" => rules(ax, params).await,
            "ax_skill" => skill(ax, params).await,
            "ax_policy_capture" => policy_capture(ax, params).await,
            "ax_policy_manage" => policy_manage(ax, params).await,
            "ax_seeding" => seeding_tool(ax, params).await,
            "ax_agents" => agents(ax, params).await,
            "ax_memory_manage" => memory_manage(ax, params).await,
            "ax_sessions" => sessions_tool(ax, params).await,
            "ax_specs" => specs_tool(ax, params).await,
            "ax_guard" => guard(ax, params).await,
            "ax_diagnostics" => diagnostics(ax, params).await,
            "ax_search" => {
                let query = params.get("query").and_then(|v| v.as_str()).unwrap_or("");
                let results = ax
                    .search_nodes(
                        query,
                        &SearchOptions {
                            limit: Some(capped_limit(&params, 20, MAX_SEARCH_LIMIT) as u32),
                            ..Default::default()
                        },
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                let text = format_search_results_text(&format!("Search: {query}"), &results);
                Ok(json!({ "text": text, "results": results }))
            }
            "ax_status" => status(ax).await,
            "ax_budget" => budget_tool(ax, params).await,
            "ax_logs" => logs_tool(ax, params).await,
            "ax_settings" => crate::settings_tool::settings_tool(ax.project_root(), &params),
            "ax_index" => index_tool(ax, params).await,
            "ax_sync" => sync_tool(ax).await,
            "ax_lsp" => lsp_tool(ax, params).await,
            "ax_ship" => ship_tool(ax, params).await,
            "ax_policy_index" => policy_index_tool(ax, params).await,
            "ax_session" => {
                let conversation = chat_of(&params);
                let fingerprint = match ax_usage::IndexView::of_project(ax.db_pool()).await {
                    Ok(index) => index.fingerprint().to_string(),
                    Err(_) => String::new(),
                };
                let action = params
                    .get("action")
                    .and_then(Value::as_str)
                    .unwrap_or("get");
                if matches!(action, "fork" | "handoff") {
                    let child = crate::chat_session::mint_session();
                    let text = if action == "fork" {
                        ax_usage::fork_working_context(
                            ax.project_root(),
                            &conversation,
                            &child,
                            &fingerprint,
                        )
                        .await?
                    } else {
                        ax_usage::handoff_working_context(
                            ax.project_root(),
                            &conversation,
                            &child,
                            &params,
                            &fingerprint,
                        )
                        .await?
                    };
                    return Ok(json!({ "text": text, "session": child }));
                }
                let text = ax_usage::working_context_apply(
                    ax.project_root(),
                    &conversation,
                    &params,
                    &fingerprint,
                )
                .await?;
                Ok(json!({ "text": text }))
            }
            "ax_durable" => {
                let conversation = chat_of(&params);
                let text =
                    ax_usage::durable_project_apply(ax.project_root(), &conversation, &params)
                        .await?;
                Ok(json!({ "text": text }))
            }
            "ax_tool_economics" => pi_economics_tool(ax, params).await,
            "ax_optimization_advice" => pi_optimization_tool(ax, params).await,
            "ax_cost" => pi_cost_tool(ax, params).await,
            "ax_context" => {
                let task = params.get("task").and_then(|v| v.as_str()).unwrap_or("");
                let ctx = ax
                    .build_context(
                        TaskInput::Text(task.to_string()),
                        BuildContextOptions::default(),
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                let text = format_context_as_markdown(&ctx);
                let mut value = serde_json::to_value(&ctx).map_err(|e| e.to_string())?;
                if let Some(obj) = value.as_object_mut() {
                    obj.insert("text".to_string(), Value::String(text));
                    match crate::pi_knowledge::pi_context_for_task(ax, task).await {
                        Ok(pi) => {
                            if let Ok(encoded) = serde_json::to_value(&pi) {
                                obj.insert("piContext".to_string(), encoded);
                            }
                        }
                        Err(err) => {
                            tracing::warn!("AX_PI_INTEGRATION_ERROR {err}");
                            obj.insert("piContext".to_string(), json!({ "degraded": true }));
                        }
                    }
                }
                Ok(value)
            }
            "ax_callers" => {
                let sym = params.get("symbol").and_then(|v| v.as_str()).unwrap_or("");
                let nodes = ax
                    .search_nodes(
                        sym,
                        &SearchOptions {
                            limit: Some(1),
                            ..Default::default()
                        },
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                if let Some(first) = nodes.first() {
                    let callers = ax
                        .get_callers(&first.node.id, graph_depth(&params))
                        .await
                        .map_err(|e| e.to_string())?;
                    let text = format_nodes_text(&format!("Callers of '{sym}'"), &callers);
                    Ok(json!({ "text": text, "callers": callers }))
                } else {
                    Ok(json!({ "text": format!("No symbol matching '{sym}'"), "callers": [] }))
                }
            }
            "ax_callees" => {
                let sym = params.get("symbol").and_then(|v| v.as_str()).unwrap_or("");
                let nodes = ax
                    .search_nodes(
                        sym,
                        &SearchOptions {
                            limit: Some(1),
                            ..Default::default()
                        },
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                if let Some(first) = nodes.first() {
                    let callees = ax
                        .get_callees(&first.node.id, graph_depth(&params))
                        .await
                        .map_err(|e| e.to_string())?;
                    let text = format_nodes_text(&format!("Callees of '{sym}'"), &callees);
                    Ok(json!({ "text": text, "callees": callees }))
                } else {
                    Ok(json!({ "text": format!("No symbol matching '{sym}'"), "callees": [] }))
                }
            }
            "ax_impact" => {
                let sym = params.get("symbol").and_then(|v| v.as_str()).unwrap_or("");
                let nodes = ax
                    .search_nodes(
                        sym,
                        &SearchOptions {
                            limit: Some(1),
                            ..Default::default()
                        },
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                if let Some(first) = nodes.first() {
                    let sg = ax
                        .get_impact_radius(&first.node.id, graph_depth(&params))
                        .await
                        .map_err(|e| e.to_string())?;
                    let text = format_subgraph_text(sym, &sg);
                    let mut value = serde_json::to_value(&sg).map_err(|e| e.to_string())?;
                    if let Some(obj) = value.as_object_mut() {
                        obj.insert("text".to_string(), Value::String(text));
                    }
                    Ok(value)
                } else {
                    Ok(json!({ "text": format!("No symbol matching '{sym}'") }))
                }
            }
            "ax_cycles" => {
                let limit = capped_limit(&params, 50, MAX_LIST_LIMIT);
                let cycles = ax.find_cycles(limit).await.map_err(|e| e.to_string())?;
                let text = if cycles.is_empty() {
                    "No call-graph cycles found.".to_string()
                } else {
                    let mut s = format!("## Call-graph cycles ({})\n\n", cycles.len());
                    for (i, c) in cycles.iter().enumerate() {
                        let mut names = Vec::with_capacity(c.nodes.len());
                        for id in &c.nodes {
                            let name = ax
                                .get_node(id)
                                .await
                                .ok()
                                .flatten()
                                .map(|n| n.qualified_name)
                                .unwrap_or_else(|| id.clone());
                            names.push(name);
                        }
                        s.push_str(&format!("{}. {}\n", i + 1, names.join(" → ")));
                    }
                    s
                };
                Ok(json!({ "text": text, "cycles": cycles }))
            }
            "ax_path" => {
                let from = params.get("from").and_then(|v| v.as_str()).unwrap_or("");
                let to = params.get("to").and_then(|v| v.as_str()).unwrap_or("");
                if from.is_empty() || to.is_empty() {
                    return Err("from and to are required".into());
                }
                let from_hits = ax
                    .search_nodes(
                        from,
                        &SearchOptions {
                            limit: Some(1),
                            ..Default::default()
                        },
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                let to_hits = ax
                    .search_nodes(
                        to,
                        &SearchOptions {
                            limit: Some(1),
                            ..Default::default()
                        },
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                let (Some(f), Some(t)) = (from_hits.first(), to_hits.first()) else {
                    return Ok(json!({
                        "text": format!("Could not resolve symbols '{from}' / '{to}'"),
                        "path": Value::Null
                    }));
                };
                let path = ax
                    .find_path(&f.node.id, &t.node.id)
                    .await
                    .map_err(|e| e.to_string())?;
                let text = match &path {
                    Some(ids) if !ids.is_empty() => {
                        let mut out = format!("Path ({} hops):\n", ids.len().saturating_sub(1));
                        for id in ids {
                            match ax.get_node(id).await.map_err(|e| e.to_string())? {
                                Some(n) => out.push_str(&format!(
                                    "- {} — {}:{}-{}\n",
                                    n.qualified_name, n.file_path, n.start_line, n.end_line
                                )),
                                None => out.push_str(&format!("- {id}\n")),
                            }
                        }
                        out
                    }
                    _ => format!(
                        "No Calls/References path from '{}' to '{}'.",
                        f.node.qualified_name, t.node.qualified_name
                    ),
                };
                Ok(json!({
                    "text": text,
                    "from": f.node.qualified_name,
                    "to": t.node.qualified_name,
                    "path": path
                }))
            }
            "ax_api" => {
                let module = params.get("module").and_then(|v| v.as_str()).unwrap_or("");
                if module.is_empty() {
                    return Err("module is required".into());
                }
                let limit = capped_limit(&params, 200, MAX_LIST_LIMIT);
                let nodes = ax
                    .module_api(module, limit)
                    .await
                    .map_err(|e| e.to_string())?;
                let text = if nodes.is_empty() {
                    format!("No exported symbols matching module '{module}'.")
                } else {
                    let mut s = format!("## API surface: {module} ({} symbols)\n\n", nodes.len());
                    for n in &nodes {
                        s.push_str(&format!("- {} — {}\n", n.qualified_name, n.file_path));
                    }
                    s
                };
                Ok(json!({ "text": text, "module": module, "symbols": nodes }))
            }
            "ax_files" if params.get("action").and_then(|v| v.as_str()) == Some("exclusions") => {
                Ok(exclusions_report(
                    ax.project_root(),
                    ax_utils::paths::home_dir().as_deref(),
                ))
            }
            "ax_files" => {
                let files = ax
                    .queries()
                    .get_all_files()
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(json!({ "files": files }))
            }
            "ax_node" => node(ax, params).await,
            "ax_affected" => {
                let files: Vec<String> = params
                    .get("files")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                let affected = ax
                    .get_affected_files(&files)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(json!({ "affected": affected }))
            }
            "ax_remember" => remember(ax, params).await,
            "ax_spec_create" => spec_create(ax, params).await,
            "ax_spec_plan" => spec_plan(ax, params).await,
            "ax_spec_revise" => spec_revise(ax, params).await,
            "ax_spec_amend" => spec_amend(ax, params).await,
            "ax_spec_link" => spec_link(ax, params).await,
            "ax_spec_select" => spec_select(ax, params).await,
            "ax_spec_compare" => spec_compare(ax, params).await,
            "ax_spec_tree" => spec_tree(ax, params).await,
            "ax_spec_provenance" => spec_provenance(ax, params).await,
            "ax_spec_approve" => spec_approve(ax, params).await,
            "ax_spec_flag" => spec_flag(ax, params).await,
            "ax_spec_review" => spec_review(ax).await,
            "ax_spec_policy" => spec_policy(ax, params).await,
            "ax_spec_compatibility" => spec_compatibility(ax, params).await,
            "ax_recall" => recall(ax, params).await,
            "ax_history" => history_tool(ax, params).await,
            "ax_expand" => expand_tool(ax, params).await,
            "ax_stash" => stash_tool(ax, params).await,
            "ax_cache_status" => cache_status_tool(params).await,
            "ax_insights" => insights(ax, params).await,
            "ax_graph" => crate::graph_view::tool(ax, params).await,
            "ax_report" => report(ax, params).await,
            name if name.starts_with("ax_neural_") => {
                ax_neural::dispatch::handle(ax.project_root(), name, &params, Some(ax.db_pool()))
                    .await
            }
            _ => Err(format!("unknown tool: {}", name)),
        }
    }
}

async fn explore(ax: &mut Ax, params: Value) -> Result<Value, String> {
    let query = params.get("query").and_then(|v| v.as_str()).unwrap_or("");
    let opts = explore_opts_from_params(&params);
    let result = ax.explore(query, opts).await.map_err(|e| e.to_string())?;
    let raw = format_explore_text(&result);
    let project = ax
        .project_root()
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_string);
    let meta = Some(ExploreOffloadMeta {
        source: "mcp_explore",
        project,
    });
    let text = maybe_synthesize_explore(query, &raw, meta).await;
    Ok(json!({
        "text": text,
        "query": result.query,
        "summary": result.summary,
        "blastRadius": result.blast_radius,
        "entries": result.entries,
    }))
}

async fn pi_economics_tool(ax: &Ax, params: Value) -> Result<Value, String> {
    let db = ax.project_root().join(".ax").join("ax.db");
    let session = params.get("sessionId").and_then(|v| v.as_str());
    let settings = ax_usage::load_settings(Some(ax.project_root()));
    let currency = match settings.currency {
        ax_usage::Currency::Eur => "EUR",
        ax_usage::Currency::Usd => "USD",
    };
    match ax_pi::read_economics(&db, session, currency, settings.usd_per_eur).await {
        Ok((text, value)) => Ok(json!({ "text": text, "report": value, "degraded": false })),
        Err(err) => {
            tracing::warn!("AX_PI_INTEGRATION_ERROR {err}");
            Ok(json!({ "text": "AX_PI_INTEGRATION_ERROR", "degraded": true, "error": err }))
        }
    }
}

async fn pi_optimization_tool(ax: &Ax, _params: Value) -> Result<Value, String> {
    let db = ax.project_root().join(".ax").join("ax.db");
    match ax_pi::read_optimization(&db).await {
        Ok((text, value)) => Ok(json!({ "text": text, "report": value, "degraded": false })),
        Err(err) => {
            tracing::warn!("AX_PI_INTEGRATION_ERROR {err}");
            Ok(json!({ "text": "AX_PI_INTEGRATION_ERROR", "degraded": true, "error": err }))
        }
    }
}

async fn pi_cost_tool(ax: &Ax, params: Value) -> Result<Value, String> {
    pi_economics_tool(ax, params).await
}

/// Read-only page of this project's MCP call log. No arguments or result bodies.
async fn logs_tool(ax: &Ax, params: Value) -> Result<Value, String> {
    let limit = ax_usage::mcp_call_log_limit(params.get("limit").and_then(Value::as_i64));
    let before = params.get("before").and_then(Value::as_i64);
    let tool = params
        .get("tool")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty());
    // Not `session`: that argument names the caller's own chat on every tool.
    let session = match params
        .get("fromSession")
        .and_then(Value::as_str)
        .map(str::trim)
    {
        Some(id) if !id.is_empty() => Some(session_id_checked(id)?),
        _ => None,
    };
    let project = ax.project_root().display().to_string();
    let entries = ax_usage::recent_mcp_calls(&project, Some(limit), before, tool, session).await?;
    let text = ax_usage::format_mcp_call_log(&entries);
    // A full page may have older rows behind it; a short page is the end.
    let next_before = (entries.len() as i64 == limit)
        .then(|| entries.last().map(|entry| entry.id))
        .flatten();
    Ok(json!({
        "text": text,
        "entries": entries,
        "limit": limit,
        "nextBefore": next_before,
    }))
}

/// `ax_budget` actions that change the stored budget.
pub const BUDGET_WRITE_ACTIONS: &[&str] = &["set"];

async fn budget_tool(ax: &Ax, params: Value) -> Result<Value, String> {
    match params
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("check")
    {
        "check" => {}
        "set" => return budget_set(ax.project_root(), &params),
        other => return Err(format!("unknown action {other:?}: use check or set")),
    }
    let root = ax.project_root();
    let (decision, text, snapshot, settings) = ax_usage::budget_status(Some(root)).await?;
    Ok(json!({
        "text": text,
        "decision": decision,
        "enforced": false,
        "note": "Ax did not block a provider API call. deny is advice for an integration that asked.",
        "settings": budget_settings_json(&settings, root),
        "month": budget_month_json(&snapshot),
    }))
}

fn budget_month_json(snapshot: &ax_usage::BudgetSnapshot) -> Value {
    json!({
        "spentUsd": snapshot.current_spend_usd,
        "projectedUsd": snapshot.projected_spend_usd,
        "budgetUsd": snapshot.monthly_budget_usd,
        "remainingUsd": snapshot.remaining_budget_usd,
        "recommendedDailyUsd": snapshot.recommended_daily_usd,
        "usagePercent": snapshot.usage_percent,
        "workingDays": snapshot.working_days,
        "elapsedWorkingDays": snapshot.elapsed_working_days,
        "fxKnown": snapshot.fx_known,
    })
}

fn budget_settings_json(settings: &ax_usage::BudgetSettings, root: &std::path::Path) -> Value {
    let currency = match settings.currency {
        ax_usage::Currency::Usd => "USD",
        ax_usage::Currency::Eur => "EUR",
    };
    json!({
        "enabled": settings.enabled,
        "monthly": settings.monthly,
        "currency": currency,
        "usdPerEur": settings.usd_per_eur,
        "workingDays": settings.working_days,
        "warningPercent": settings.warning_percent,
        "criticalPercent": settings.critical_percent,
        "hardLimitPercent": settings.hard_limit_percent,
        "projectFile": root.join("ax.json").is_file(),
    })
}

/// Store the budget in the project's `ax.json`. Remote admins manage one
/// project, so the host-wide `~/.ax/config.json` stays untouched.
fn budget_set(root: &std::path::Path, params: &Value) -> Result<Value, String> {
    let number = |key: &str| -> Result<Option<f64>, String> {
        match params.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v
                .as_f64()
                .map(Some)
                .ok_or_else(|| format!("{key} must be a number")),
        }
    };
    let enabled = match params.get("enabled") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(b)) => Some(*b),
        Some(_) => return Err("enabled must be true or false".into()),
    };
    let currency = match params.get("currency") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.trim().to_ascii_uppercase()),
        Some(_) => return Err("currency must be USD or EUR".into()),
    };
    let working_days = match number("workingDays")? {
        None => None,
        Some(d) if d.fract() == 0.0 && (0.0..=u32::MAX as f64).contains(&d) => Some(d as u32),
        Some(_) => return Err("workingDays must be a whole number".into()),
    };
    let patch = ax_usage::BudgetSectionPatch {
        enabled,
        monthly: number("monthly")?,
        currency,
        usd_per_eur: number("usdPerEur")?,
        working_days,
        ..Default::default()
    };
    if patch.enabled.is_none()
        && patch.monthly.is_none()
        && patch.currency.is_none()
        && patch.usd_per_eur.is_none()
        && patch.working_days.is_none()
    {
        return Err(
            "set needs at least one of monthly, currency, usdPerEur, workingDays, enabled".into(),
        );
    }
    ax_usage::validate_budget_patch(&patch)?;
    let path = ax_usage::save_project_budget(root, &patch)?;
    let settings = ax_usage::load_settings(Some(root));
    let mut note = String::new();
    if settings.enabled
        && settings.currency == ax_usage::Currency::Eur
        && !ax_usage::fx_known(&settings)
    {
        note = "The budget is in EUR without usdPerEur, so spend (in USD) is not compared with it."
            .into();
    }
    let amount = match settings.currency {
        ax_usage::Currency::Usd => format!("${:.2}", settings.monthly),
        ax_usage::Currency::Eur => format!("€{:.2}", settings.monthly),
    };
    let text = if settings.enabled {
        format!("Budget saved in {}: {amount} per month.", path.display())
    } else {
        format!("Budget switched off in {}.", path.display())
    };
    Ok(json!({
        "text": if note.is_empty() { text } else { format!("{text}\n{note}") },
        "saved": true,
        "path": path.display().to_string(),
        "settings": budget_settings_json(&settings, root),
    }))
}

/// `exclude` patterns of one JSON config file, at `pointer` (`/exclude`, `/index/exclude`).
fn config_exclude_patterns(path: &Path, pointer: &str) -> Vec<String> {
    let Ok(content) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(root) = serde_json::from_str::<Value>(&content) else {
        return Vec::new();
    };
    root.pointer(pointer)
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

/// `ax_files action=exclusions`: what the index scan leaves out and why. Read-only;
/// returns folder names and patterns, never other file contents.
fn exclusions_report(project_root: &Path, home: Option<&Path>) -> Value {
    let mut configured = Vec::new();
    if let Some(home) = home {
        for pattern in config_exclude_patterns(&home.join(".ax/config.json"), "/index/exclude") {
            configured.push(json!({ "pattern": pattern, "source": "~/.ax/config.json", "key": "index.exclude" }));
        }
    }
    let local = ax_context::directory::CONFIG_FILENAME;
    for pattern in config_exclude_patterns(&project_root.join(local), "/exclude") {
        configured.push(json!({ "pattern": pattern, "source": local, "key": "exclude" }));
    }
    let ignore = ax_extraction::ignore_report(project_root);
    json!({
        "text": format!(
            "{} built-in folders skipped, {} configured exclude pattern(s), git ignore {}",
            ax_extraction::builtin_skip_dirs().len(),
            configured.len(),
            if ignore.in_git_repo { "on" } else { "off (not a git repository)" },
        ),
        "builtin": ax_extraction::builtin_skip_dirs(),
        "dotDirsIndexed": ax_extraction::indexed_dot_dirs(),
        "configured": configured,
        "gitignore": {
            "enabled": ignore.in_git_repo,
            "gitRoot": ignore.git_root,
            "files": ignore.files,
        },
        "note": format!(
            "Built-in folders are skipped at any depth, as is every other name starting with a dot. \
             Add patterns (gitignore syntax) to \"exclude\" in {local} for this project or \"index.exclude\" \
             in ~/.ax/config.json for every project; both lists are combined. .gitignore, .ignore, \
             .git/info/exclude and the global git ignore file also apply, including nested .gitignore files. \
             Sync or rebuild afterwards."
        ),
    })
}

async fn status(ax: &mut Ax) -> Result<Value, String> {
    let stats = ax.get_stats().await.map_err(|e| e.to_string())?;
    let last = ax.get_last_indexed_at().await.map_err(|e| e.to_string())?;
    let pending = ax.get_pending_files().await;
    let text = ax_core::stats_format::format_status_text(&stats, last, &pending);
    let (pending, pending_total) = ax_core::stats_format::listed_pending(&pending);
    let mut out = json!({
        "text": text,
        "stats": stats,
        "lastIndexedAt": last,
        "pendingFiles": pending,
        "pendingFilesTotal": pending_total,
        "integrity": ax_core::database_incident_value(ax.project_root()),
    });
    if let Some(note) = ax_core::database_incident_notice(ax.project_root()) {
        let text = out["text"].as_str().unwrap_or("");
        out["text"] = serde_json::Value::String(format!("{text}{note}"));
    }
    if ax.policy_exists() {
        let policy = ax.policy_status().await.map_err(|e| e.to_string())?;
        out["policy"] = serde_json::to_value(policy).unwrap_or(Value::Null);
    }
    Ok(out)
}

async fn sync_tool(ax: &mut Ax) -> Result<Value, String> {
    let root = ax.project_root().to_path_buf();
    ax_usage::log_workspace(Some(&root), "sync start via=mcp");
    let result = match ax.sync(IndexOptions::default(), None).await {
        Ok(r) => r,
        Err(e) => {
            ax_usage::log_workspace(Some(&root), "sync fail via=mcp");
            return Err(e.to_string());
        }
    };
    ax_usage::log_workspace(
        Some(&root),
        format!(
            "sync ok files={} duration_ms={} via=mcp",
            result.files_indexed, result.duration_ms
        ),
    );
    Ok(json!({
        "text": format!(
            "Synced {} file(s) in {}ms",
            result.files_indexed, result.duration_ms
        ),
        "filesIndexed": result.files_indexed,
        "durationMs": result.duration_ms,
    }))
}

async fn index_tool(ax: &mut Ax, params: Value) -> Result<Value, String> {
    let force = params
        .get("force")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let root = ax.project_root().to_path_buf();
    if !force {
        return sync_tool(ax).await;
    }
    ax_usage::log_workspace(Some(&root), "index start force=1 via=mcp");
    // No clear first: index_all replaces each file's rows and then drops files
    // that are gone, so a failed run leaves the previous graph usable.
    let opts = IndexOptions {
        force: true,
        quiet: true,
        ..IndexOptions::default()
    };
    let result = match ax.index_all(opts, None).await {
        Ok(r) => r,
        Err(e) => {
            ax_usage::log_workspace(Some(&root), "index fail stage=index via=mcp");
            return Err(e.to_string());
        }
    };
    ax_usage::log_workspace(
        Some(&root),
        format!(
            "index ok files={} duration_ms={} force=1 via=mcp",
            result.files_indexed, result.duration_ms
        ),
    );
    Ok(json!({
        "text": format!(
            "Indexed {} files in {}ms (force)",
            result.files_indexed, result.duration_ms
        ),
        "filesIndexed": result.files_indexed,
        "durationMs": result.duration_ms,
        "force": true,
    }))
}

async fn lsp_tool(ax: &mut Ax, params: Value) -> Result<Value, String> {
    let action = params
        .get("action")
        .and_then(|v| v.as_str())
        .unwrap_or("status");
    let root = ax.project_root().to_path_buf();
    match action {
        "status" => {
            let servers = ax_lsp::discover_servers_in(Some(&root));
            let text = {
                let mut lines = vec!["LSP servers:".to_string()];
                for s in &servers {
                    let mark = if s.available { "ok" } else { "--" };
                    let path = s.path.as_deref().unwrap_or("(not found)");
                    lines.push(format!("  [{mark}] {} {path}", s.id));
                }
                lines.join("\n")
            };
            Ok(json!({ "text": text, "servers": servers, "action": "status" }))
        }
        "enrich" => {
            let limit = params
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(200)
                .min(5_000) as usize;
            ax_usage::log_lsp(Some(&root), format!("enrich start limit={limit} via=mcp"));
            let report = match ax_lsp::enrich_project(&root, ax.queries(), limit).await {
                Ok(r) => r,
                Err(e) => {
                    ax_usage::log_lsp(Some(&root), "enrich fail via=mcp");
                    return Err(e.to_string());
                }
            };
            ax_usage::log_lsp(
                Some(&root),
                format!(
                    "enrich examined={} resolved={} no_server={} no_def={} errors={} via=mcp",
                    report.examined,
                    report.resolved,
                    report.skipped_no_server,
                    report.skipped_no_definition,
                    report.errors.len()
                ),
            );
            Ok(json!({
                "text": format!(
                    "LSP enrich: examined={} resolved={} errors={}",
                    report.examined,
                    report.resolved,
                    report.errors.len()
                ),
                "action": "enrich",
                "report": report,
            }))
        }
        other => Err(format!(
            "ax_lsp action must be status or enrich, got {other}"
        )),
    }
}

async fn ship_tool(ax: &mut Ax, params: Value) -> Result<Value, String> {
    let mode = params
        .get("mode")
        .and_then(|v| v.as_str())
        .unwrap_or("evaluate");
    if mode != "ci" && mode != "evaluate" {
        return Err(format!("ax_ship mode must be ci or evaluate, got {mode}"));
    }
    let root = ax.project_root().to_path_buf();
    if mode == "ci" {
        ax_usage::log_ship_ci(Some(&root), "start via=mcp");
    } else {
        ax_usage::log_ship(Some(&root), "start mode=evaluate via=mcp");
    }
    let report = match ax_ship::evaluate_project(root.clone()).await {
        Ok(r) => r,
        Err(e) => {
            if mode == "ci" {
                ax_usage::log_ship_ci(Some(&root), "fail stage=evaluate via=mcp");
            } else {
                ax_usage::log_ship(Some(&root), "fail mode=evaluate via=mcp");
            }
            return Err(e);
        }
    };
    let passed = report.quality_gate.passed;
    let status = if passed { "passed" } else { "failed" };
    if mode == "ci" {
        ax_usage::log_ship_ci(
            Some(&root),
            format!(
                "status={status} steps={} via=mcp",
                report.quality_gate.steps.len()
            ),
        );
    } else {
        ax_usage::log_ship(
            Some(&root),
            format!(
                "ok mode=evaluate passed={} via=mcp",
                if passed { "1" } else { "0" }
            ),
        );
    }
    let text = format!(
        "ax ship --{mode}: status={status} steps={}",
        report.quality_gate.steps.len()
    );
    // Soft error for CI gate failure — never process::exit from MCP.
    let is_error = mode == "ci" && !passed;
    Ok(json!({
        "text": text,
        "mode": mode,
        "passed": passed,
        "isError": is_error,
        "report": report,
    }))
}

/// Argument of `ax_policy_index action=restore` that keeps a restore inside the
/// project. The remote server sets it on every restore it passes on.
pub const PROJECT_ONLY: &str = "__axProjectOnly";

async fn policy_index_tool(ax: &mut Ax, params: Value) -> Result<Value, String> {
    match params.get("action").and_then(Value::as_str) {
        Some("history") => {
            let events = ax_policy::history::read_events(
                &ax_policy::history::project_history_path(ax.project_root()),
            )
            .map_err(|err| err.to_string())?;
            return Ok(json!({
                "entries": events,
                "count": events.len(),
            }));
        }
        Some("restore") => {
            let id = params
                .get("id")
                .and_then(Value::as_str)
                .ok_or("id is required")?;
            // Set by the remote server: only this project is restored, and the
            // answer names no path of the server machine.
            let project_only = params.get(PROJECT_ONLY) == Some(&Value::Bool(true));
            let restored = if project_only {
                ax_policy::restore_removed_project_item(ax.project_root(), id)
            } else {
                ax_policy::restore_removed_item(ax.project_root(), id)
            }
            .map_err(|err| err.to_string())?;
            let _ = ax_policy::history::mirror_project(ax.db_pool(), ax.project_root()).await;
            let mut answer = json!({
                "ok": restored.ok,
                "id": restored.id,
                "kind": restored.kind,
                "action": restored.action,
            });
            if !project_only {
                answer["path"] = json!(restored.path);
            }
            return Ok(answer);
        }
        _ => {}
    }
    if params.get("action").and_then(Value::as_str) == Some("audit") {
        return ax_policy::audit::inventory(ax.db_pool(), ax.project_root())
            .await
            .map_err(|e| e.to_string());
    }
    let force = params
        .get("force")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let root = ax.project_root().to_path_buf();
    ax_usage::log_policy(
        Some(&root),
        format!(
            "index start force={} via=mcp",
            if force { "1" } else { "0" }
        ),
    );
    let result = match ax.index_policy(force).await {
        Ok(r) => r,
        Err(e) => {
            ax_usage::log_policy(Some(&root), "index fail via=mcp");
            return Err(e.to_string());
        }
    };
    ax_usage::log_policy(
        Some(&root),
        format!(
            "index ok rules={} skills={} via=mcp",
            result.rules_indexed, result.skills_indexed
        ),
    );
    let agents = ax_policy::index_agents(ax.db_pool(), &root, force).await?;
    let mut text = format!(
        "Policy indexed: {} rules, {} skills, {} agents (force={force})",
        result.rules_indexed, result.skills_indexed, agents.agents_indexed
    );
    for skip in result.skipped.iter().chain(&agents.skipped) {
        text.push_str(&format!(
            "\nSkipped {} ({}): {}",
            skip.path,
            skip.outcome(),
            skip.reason
        ));
    }
    Ok(json!({
        "text": text,
        "rulesIndexed": result.rules_indexed,
        "skillsIndexed": result.skills_indexed,
        "agentsIndexed": agents.agents_indexed,
        "skipped": result.skipped.iter().chain(&agents.skipped).collect::<Vec<_>>(),
        "force": force,
    }))
}

fn resolve_preflight_cwd(ax: &Ax, params: &Value) -> Result<PathBuf, String> {
    crate::request_context::validate(ax.project_root(), params)?;
    Ok(ax.project_root().to_path_buf())
}

async fn preflight(ax: &mut Ax, params: Value) -> Result<Value, String> {
    let prompt = params
        .get("prompt")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let files = string_array(params.get("files"));
    let cwd = resolve_preflight_cwd(ax, &params)?;
    let input = MatchInput {
        prompt: prompt.clone(),
        cwd,
        open_files: files.iter().map(PathBuf::from).collect(),
        changed_files: vec![],
    };
    // Preflight must always return a payload. Policy match/status failures
    // degrade to an empty inject + error note — never MCP isError.
    let mut policy_error: Option<String> = None;
    let mut result = match ax.match_policy(input).await {
        Ok(r) => r,
        Err(e) => {
            let msg = e.to_string();
            policy_error = Some(msg.clone());
            crate::verbose::push_line(format!("enrich policy match failed: {msg}"));
            MatchResult {
                rules: vec![],
                skills: vec![],
                inject: format!(
                    "<ax_policy note=\"preflight degraded: policy match failed — {msg}\">\n</ax_policy>\n"
                ),
            }
        }
    };
    let status = match ax.policy_status().await {
        Ok(s) => s,
        Err(e) => {
            let msg = e.to_string();
            crate::verbose::push_line(format!("enrich policy status failed: {msg}"));
            if policy_error.is_none() {
                policy_error = Some(msg);
            }
            PolicyStatus {
                indexed: false,
                rules: 0,
                skills: 0,
                mode: "degraded".into(),
            }
        }
    };
    // Durable memories ride along with the policy inject. Failures here must
    // never break preflight — memories are additive context.
    let mut memories = ax_memory::recall_for_prompt_near(ax.db_pool(), &prompt, &files, 3)
        .await
        .unwrap_or_default();
    if crate::links::has_links(&result, &memories) {
        let rows = ax.policy_rows().await;
        if let Ok((rules, skills)) = rows {
            match crate::links::expand_project_links(
                ax.db_pool(),
                &mut result,
                &mut memories,
                &rules,
                &skills,
            )
            .await
            {
                Ok(added) => crate::verbose::push_line(format!("enrich links added={added}")),
                Err(error) => {
                    crate::verbose::push_line(format!("enrich links unavailable: {error}"))
                }
            }
        }
    }
    let meta = ax_policy::build_preflight_meta(&status, &result);
    let session_delivered: Option<std::collections::HashMap<String, u64>> = params
        .get(crate::server::SESSION_ARG)
        .and_then(|s| s.get("delivered"))
        .and_then(|d| serde_json::from_value(d.clone()).ok());
    let required_result = MatchResult {
        rules: result
            .rules
            .iter()
            .filter(|r| r.always_apply || r.level.eq_ignore_ascii_case("CRITICAL"))
            .cloned()
            .collect(),
        skills: result
            .skills
            .iter()
            .filter(|s| s.always_apply)
            .cloned()
            .collect(),
        inject: String::new(),
    };
    let session = params.get(crate::server::SESSION_ARG);
    let (mut policy_inject, mut delivered) = policy_block(ax, session, &required_result);
    if policy_error.is_some() {
        policy_inject.push_str(&result.inject);
    }
    if let Ok(audits) = ax_skill_catalog::project_briefs(ax.project_root()) {
        if !audits.is_empty() {
            policy_inject.push_str(&audits);
        }
    }
    if let Some(note) = ax_core::database_incident_notice(ax.project_root()) {
        policy_inject.push_str(&note);
    }
    let mut policy_blocks = Vec::new();
    for r in result
        .rules
        .iter()
        .filter(|r| !r.always_apply && !r.level.eq_ignore_ascii_case("CRITICAL"))
    {
        let item = MatchResult {
            rules: vec![r.clone()],
            skills: vec![],
            inject: String::new(),
        };
        let (text, sent) = policy_block(ax, session, &item);
        delivered.extend(sent);
        policy_blocks.push(ax_usage::ContextBlock {
            id: format!("rule:{}", r.id),
            class: ax_usage::ContextClass::HighValue,
            text: crate::smart_output::policy_markdown(&text),
        });
    }
    for s in result.skills.iter().filter(|s| !s.always_apply) {
        let item = MatchResult {
            rules: vec![],
            skills: vec![s.clone()],
            inject: String::new(),
        };
        let (text, sent) = policy_block(ax, session, &item);
        delivered.extend(sent);
        policy_blocks.push(ax_usage::ContextBlock {
            id: format!("skill:{}", s.name),
            class: ax_usage::ContextClass::HighValue,
            text: crate::smart_output::policy_markdown(&text),
        });
    }
    crate::verbose::push_line(format!(
        "enrich policy matched_rules={} matched_skills={} inject_chars={} mode={}",
        meta.matched_rules,
        meta.matched_skills,
        policy_inject.len(),
        meta.mode
    ));

    // Index snapshot rides along with policy inject — failures must never
    // break preflight; stats are additive context.
    let index_stats = ax.get_stats().await.ok();
    let pending = ax.get_pending_files().await;

    let mut optional_blocks: Vec<ax_usage::ContextBlock> = policy_blocks;
    let mut inject = format!(
        "# Ax context\n\nProject: `{}`\n\n{}",
        ax_usage::project_scope(ax.project_root()),
        crate::smart_output::policy_markdown(&policy_inject)
    );
    if let Some(ref stats) = index_stats {
        let block = crate::smart_output::index_context(stats, &pending);
        if !block.is_empty() {
            let mut index_text = String::new();
            push_once(
                &mut index_text,
                "block:index",
                &block,
                session_delivered.as_ref(),
                &mut delivered,
            );
            if !index_text.is_empty() {
                optional_blocks.push(ax_usage::ContextBlock {
                    id: "block:index".into(),
                    class: if pending.is_empty()
                        && ax_core::stats_format::source_store_warning(stats).is_none()
                    {
                        ax_usage::ContextClass::Optional
                    } else {
                        ax_usage::ContextClass::HardRequired
                    },
                    text: index_text,
                });
            }
            crate::verbose::push_line(format!(
                "enrich index block_chars={} pending_files={}",
                block.len(),
                pending.len()
            ));
        } else {
            crate::verbose::push_line("enrich index skipped (empty block)");
        }
    } else {
        crate::verbose::push_line("enrich index skipped (stats unavailable)");
    }
    if !memories.is_empty() {
        let block = ax_memory::format_memory_match_titles(&memories);
        if !block.is_empty() {
            optional_blocks.push(ax_usage::ContextBlock {
                id: "memories".into(),
                class: ax_usage::ContextClass::HighValue,
                text: crate::smart_output::generated_markdown(
                    &block,
                    "ax_memories",
                    "Relevant memories — ax_recall by ID for full content",
                ),
            });
            crate::verbose::push_line(format!(
                "enrich memories count={} block_chars={}",
                memories.len(),
                block.len()
            ));
        }
        let archive_hits = ax_memory::search(
            ax.db_pool(),
            &ax_memory::SearchRequest {
                query: prompt.clone(),
                cue: None,
                id: None,
                depth: ax_memory::Depth::Archive,
                files: files.clone(),
                limit: 5,
            },
        )
        .await
        .unwrap_or_default();
        if !archive_hits.is_empty() {
            let cues: Vec<String> = archive_hits
                .iter()
                .take(3)
                .map(|m| m.memory.title.clone())
                .collect();
            let line = format!(
                "archive: {} related, cues: {}",
                archive_hits.len(),
                cues.join("; ")
            );
            optional_blocks.push(ax_usage::ContextBlock {
                id: "metamemory".into(),
                class: ax_usage::ContextClass::Optional,
                text: format!("<ax_metamemory>{line}</ax_metamemory>"),
            });
        }
    } else {
        crate::verbose::push_line("enrich memories none");
    }
    let open_files = project_relative_files(ax.project_root(), &files).await;
    let turns = ax_memory::related_turns(ax.db_pool(), &prompt, &open_files, 3)
        .await
        .unwrap_or_default();
    let turn_block = ax_memory::format_turn_history_block(&turns, 1_200);
    if !turn_block.is_empty() {
        optional_blocks.push(ax_usage::ContextBlock {
            id: "history".into(),
            class: ax_usage::ContextClass::Optional,
            text: turn_block.clone(),
        });
        crate::verbose::push_line(format!(
            "enrich turn history count={} block_chars={}",
            turns.len(),
            turn_block.len()
        ));
    }
    if ax_memory::is_history_question(&prompt) {
        if !inject.is_empty() {
            inject.push('\n');
        }
        inject.push_str("<ax_history_hint>This asks when something changed: call ax_history with the file, symbol, or topic. It lists dated agent turns (prompt, outcome, files, commits) and git commits.</ax_history_hint>");
    }

    match ax_core::review_language::resolve_for_project(ax.project_root()) {
        Ok(language) => {
            if !inject.is_empty() {
                inject.push('\n');
            }
            inject.push_str(&ax_core::review_language::review_language_line(language));
        }
        Err(error) => {
            if !inject.is_empty() {
                inject.push('\n');
            }
            inject.push_str(&error);
        }
    }

    if ax_usage::cache_enabled() {
        if !inject.is_empty() {
            inject.push('\n');
        }
        push_once(
            &mut inject,
            "block:cache_help",
            CONTEXT_CACHE_LINE,
            session_delivered.as_ref(),
            &mut delivered,
        );
        let conversation = chat_of(&params);
        // One row of the index generation; hashes are loaded only for the
        // files the listed replies cite.
        let index = ax_usage::IndexView::of_project(ax.db_pool()).await;
        let graph = index.as_ref().ok().map(|v| v.fingerprint().to_string());
        inject.push('\n');
        inject.push_str(&chat_line(&conversation, graph.as_deref()));
        if let Ok(index) = index.as_ref() {
            let unseen: Vec<_> = ax_usage::reuse_session_entries(
                ax.project_root(),
                params
                    .get("__axGraphChat")
                    .and_then(Value::as_str)
                    .unwrap_or(&conversation),
                index,
            )
            .await
            .into_iter()
            .filter(|e| {
                !session_delivered
                    .as_ref()
                    .is_some_and(|m| m.contains_key(&format!("reuse:{}", e.id)))
            })
            .collect();
            let known = ax_usage::format_session_context(&unseen, ax_usage::SESSION_CONTEXT_TOKENS);
            if !known.is_empty() {
                if session_delivered.is_some() {
                    delivered.extend(
                        unseen
                            .iter()
                            .filter(|e| known.contains(&e.id))
                            .map(|e| (format!("reuse:{}", e.id), 1)),
                    );
                }
                optional_blocks.push(ax_usage::ContextBlock {
                    id: "reuse".into(),
                    class: ax_usage::ContextClass::Optional,
                    text: known,
                });
            }
            let fingerprint = index.fingerprint();
            let known = params.get("known_context").and_then(Value::as_str);
            let working = ax_usage::working_context_block(
                ax.project_root(),
                &conversation,
                fingerprint,
                known,
            )
            .await;
            if !working.is_empty() {
                inject.push('\n');
                inject.push_str(&ax_section("session", &working));
            }
            let turns = params.get(TURNS_ARG).and_then(Value::as_u64).unwrap_or(0) as u32;
            let stale = working
                .lines()
                .next()
                .is_some_and(|header| header.contains("stale=true"));
            if let Some(nudge) = ax_usage::session_nudge(turns, stale) {
                inject.push('\n');
                inject.push_str(&ax_section("nudge", &nudge));
            }
        }
    }

    let spec_text =
        ax_usage::gated_preflight_block(ax.db_pool(), ax.project_root(), &chat_of(&params)).await;
    if !spec_text.is_empty() {
        if !inject.is_empty() {
            inject.push('\n');
        }
        inject.push_str(&ax_section("spec", &spec_text));
    }

    if let Ok((decision, text)) = ax_usage::budget_check(Some(ax.project_root())).await {
        if decision != "allow" && !text.is_empty() {
            if !inject.is_empty() {
                inject.push('\n');
            }
            inject.push_str(&text);
        }
    }

    let has_directive = detect_directive(&prompt);

    // When the prompt carries a durable directive, build the rule proposal
    // right here so the agent has it in hand (no extra round-trip) and can go
    // straight to the confirm-then-save flow.
    let capture_proposal = if has_directive {
        let proposal = propose_rule_from_prompt(&prompt, &files);
        let existing: Vec<String> = ax_policy::list_rules(ax.db_pool())
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|r| r.id)
            .collect();
        Some(finalize_proposal(proposal, &existing, ax.project_root()))
    } else {
        None
    };

    if has_directive && !inject.is_empty() {
        inject.push('\n');
    }
    if has_directive {
        inject.push_str("<ax_capture_hint>Directive detected — the proposed rule and its questions follow. Ask the user each question, then call ax_policy_capture({ action: \"save\", rule }) after they confirm; ax_policy_capture({ action: \"propose\", prompt }) returns the rule again.</ax_capture_hint>");
        crate::verbose::push_line("enrich directive capture_hint appended");
    } else {
        crate::verbose::push_line("enrich directive none");
    }

    let mut instruction =
        "Apply CRITICAL rules before editing. If a skill matched, follow its workflow.".to_string();
    if has_directive {
        instruction.push_str(" DIRECTIVE DETECTED — captureProposal holds a ready rule. Ask the user the questions in captureProposal.questions, then call ax_policy_capture(action=\"save\", rule) after they say yes. This persists even in a project with no prior policy.");
    }

    crate::verbose::push_line(format!(
        "enrich done final_inject_chars={} directive={}",
        inject.len(),
        has_directive
    ));

    if let Some(proposal) = capture_proposal.as_ref() {
        inject.push_str("\n\n## Directive proposal\n\n");
        inject.push_str(&proposal.preview);
        inject.push_str("\n\n");
        inject.push_str(&proposal.interview_instruction);
        for question in &proposal.questions {
            inject.push_str(&format!(
                "\n- {} (current: {}; options: {})",
                question.question,
                question.current,
                question.options.join(", ")
            ));
        }
    }
    // ICE is opt-in until retrieval quality and budget gates are verified.
    // It cannot call ax_reasoning, an external model, or read the working tree.
    let context_mode = params
        .get("contextMode")
        .and_then(Value::as_str)
        .unwrap_or("auto");
    let ice_enabled = context_mode != "off"
        && (params.get("contextMode").and_then(Value::as_str).is_some()
            || std::env::var("AX_ICE_ENABLE").ok().as_deref() == Some("1"));
    let mut ice_context = None;
    let mut ice_error: Option<String> = None;
    if ice_enabled && !prompt.trim().is_empty() {
        let max_blocks = if context_mode == "expanded" { 6 } else { 3 };
        let max_chars = if context_mode == "expanded" {
            3000
        } else {
            1500
        };
        let mut hints = ax_context::retrieval::RetrievalHints {
            paths: files
                .iter()
                .filter_map(|f| ax_context::task_analyzer::safe_relative_path(f))
                .collect(),
            ..Default::default()
        };
        // Approved/matched rules may supply optional retrieval preferences.
        // Rule bodies remain policy, never assertions of code relationships.
        for rule in &result.rules {
            if let Some(values) = rule
                .properties
                .get("contextTerms")
                .and_then(Value::as_array)
            {
                for value in values.iter().filter_map(Value::as_str).take(12) {
                    if value.len() <= 100 {
                        hints.terms.push(value.to_string());
                    }
                }
            }
            if let Some(values) = rule
                .properties
                .get("contextPaths")
                .and_then(Value::as_array)
            {
                for value in values.iter().filter_map(Value::as_str).take(12) {
                    if let Some(path) = ax_context::task_analyzer::safe_relative_path(value) {
                        hints.paths.push(path);
                    }
                }
            }
        }
        hints.terms.truncate(20);
        hints.paths.sort();
        hints.paths.dedup();
        match ax_context::retrieval::retrieve_with_hints(
            ax.queries(),
            &prompt,
            max_blocks,
            max_chars,
            &hints,
        )
        .await
        {
            Ok(found) => ice_context = Some(found),
            Err(err) => ice_error = Some(err.to_string()),
        }
    }
    let settings = ax_usage::load_settings(Some(ax.project_root()));
    let budget = settings.context_budget_tokens;
    let reserve = settings
        .context_memory_tokens
        .unwrap_or(ax_usage::MEMORY_RESERVE_TOKENS);
    let mut blocks = vec![ax_usage::ContextBlock {
        id: "required".into(),
        class: ax_usage::ContextClass::HardRequired,
        text: inject,
    }];
    blocks.extend(optional_blocks);
    if let Some(context) = &ice_context {
        for (i, source) in context.evidence.iter().enumerate() {
            blocks.push(ax_usage::ContextBlock {
                id: format!("source:{i}"),
                class: ax_usage::ContextClass::HighValue,
                text: ax_context::retrieval::evidence_text(source),
            });
        }
        if !context.warnings.is_empty() {
            blocks.push(ax_usage::ContextBlock {
                id: "source:warnings".into(),
                class: ax_usage::ContextClass::Optional,
                text: context.warnings.join("\n"),
            });
        }
    }
    let (rule_rows, skill_rows) = match ax.policy_rows().await {
        Ok(rows) => rows,
        Err(error) => {
            let message = format!("Policy provenance unavailable: {error}");
            blocks.push(ax_usage::ContextBlock {
                id: "policy-provenance-error".into(),
                class: ax_usage::ContextClass::HardRequired,
                text: message.clone(),
            });
            policy_error = Some(message);
            (Vec::new(), Vec::new())
        }
    };
    let mut sources = Vec::new();
    let source_candidates = rule_rows.iter().filter(|r| result.rules.iter().any(|m| m.id == r.id))
        .map(|r| json!({"kind":"rule","id":r.id,"scope":r.scope,"sourcePath":r.source_path,
            "origin":r.source,"rootId":r.root_id,"bodyHash":ax_policy::revisions::content_hash(&r.body)}))
        .chain(skill_rows.iter().filter(|s| result.skills.iter().any(|m| m.name == s.name))
        .map(|s| json!({"kind":"skill","id":s.name,"scope":s.scope,"sourcePath":s.source_path,
            "origin":s.source,"rootId":s.root_id,"bodyHash":ax_policy::revisions::content_hash(&s.body)})));
    for source in source_candidates {
        let key = format!(
            "source:{}:{}",
            source["kind"].as_str().unwrap_or_default(),
            source["id"].as_str().unwrap_or_default()
        );
        let hash = ax_policy::format::content_hash(&source.to_string());
        if session_delivered.as_ref().and_then(|d| d.get(&key)) != Some(&hash) {
            sources.push(source);
            delivered.push((key, hash));
        }
    }
    let (pending_listed, pending_total) = ax_core::stats_format::listed_pending(&pending);
    let mut out = json!({
        "policySources":sources,
        "project": { "path": ax_usage::project_scope(ax.project_root()) },
        "session": { "id": chat_of(&params), "contextEpoch": params.get("__axEpoch") },
        "policyStatus": meta.policy_status,
        "matchedRules": meta.matched_rules,
        "matchedSkills": meta.matched_skills,
        "matchedMemories": memories.len(),
        "guardRequired": meta.guard_required,
        "mode": meta.mode,
        "directiveDetected": has_directive,
        "captureProposal": capture_proposal,
        "rules": result.rules,
        "skills": result.skills,
        "memories": memories,
        "indexStats": index_stats,
        "pendingFiles": pending_listed,
        "pendingFilesTotal": pending_total,
        "integrity": ax_core::database_incident_value(ax.project_root()),
        "sourceContext": ice_context.as_ref().map(|c| serde_json::json!({
            "status": c.status,
            "selectionVersion": c.selection_version,
            "evidence": c.evidence.iter().enumerate().map(|(i, e)| serde_json::json!({
                "blockId": format!("source:{i}"),
                "path": e.path, "startLine": e.start_line, "endLine": e.end_line,
                "reason": e.reason, "freshness": e.freshness
            })).collect::<Vec<_>>(),
            "warnings": c.warnings,
        })),
        "retrievalError": ice_error,
        "inject": "",
        "instruction": instruction,
    });
    if let Some(err) = policy_error {
        if let Some(obj) = out.as_object_mut() {
            obj.insert("policyError".to_string(), Value::String(err));
        }
    }
    if let Some(block) =
        crate::neural_tool::predicted_block(ax.project_root(), ax.db_pool(), &prompt).await
    {
        blocks.push(block);
    }
    let ranked = crate::neural_tool::maybe_reorder(ax.project_root(), &prompt, &mut blocks);
    out = match &ranked {
        Some(outcome) => crate::context_budget::finish_with_neural(
            out,
            &blocks,
            budget,
            reserve,
            &outcome.budget,
        )?,
        None => crate::context_budget::finish_with_memory_reserve(out, &blocks, budget, reserve)?,
    };
    if let Some(outcome) = &ranked {
        crate::neural_tool::record_totals(ax.db_pool(), ax.project_root(), outcome).await;
    }
    let included: Vec<String> = out["contextBudget"]["included"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();
    let kept = |id: &str| included.iter().any(|item| item == id);
    delivered.retain(|(key, _)| match key.as_str() {
        "block:index" => kept("block:index"),
        k if k.starts_with("reuse:") => kept("reuse"),
        k if k.starts_with("source:") => {
            let block = k.trim_start_matches("source:");
            !policy_blocks_id(block, &blocks) || kept(block)
        }
        k if policy_blocks_id(k, &blocks) => kept(k),
        _ => true,
    });
    if !delivered.is_empty() {
        out[crate::server::DELIVERED_KEY] = json!(delivered);
    }
    Ok(out)
}

fn policy_blocks_id(key: &str, blocks: &[ax_usage::ContextBlock]) -> bool {
    blocks
        .iter()
        .any(|b| b.class != ax_usage::ContextClass::HardRequired && b.id == key)
}

fn policy_block(
    ax: &Ax,
    session: Option<&Value>,
    result: &MatchResult,
) -> (String, Vec<(String, u64)>) {
    match session {
        Some(session) => session_policy_inject(ax, session, result),
        None => (
            ax_policy::format_inject_block(&result.rules, &result.skills, usize::MAX),
            Vec::new(),
        ),
    }
}

/// Append `block` unless this session already received the identical text.
fn push_once(
    inject: &mut String,
    key: &str,
    block: &str,
    session: Option<&std::collections::HashMap<String, u64>>,
    delivered: &mut Vec<(String, u64)>,
) {
    let hash = ax_policy::format::content_hash(block);
    if session.and_then(|m| m.get(key)) == Some(&hash) {
        return;
    }
    if session.is_some() {
        delivered.push((key.to_string(), hash));
    }
    if !inject.is_empty() {
        inject.push('\n');
    }
    inject.push_str(block);
}

/// Private args key: the chat the server resolved for this call.
pub(crate) const CHAT_ARG: &str = "__axChat";
/// Private args key: preflight calls in this chat since its last `ax_session` write.
pub(crate) const TURNS_ARG: &str = "__axTurns";

fn chat_of(params: &Value) -> String {
    match params.get(CHAT_ARG).and_then(Value::as_str) {
        Some(chat) => chat.to_string(),
        None => {
            ax_usage::session_from_args(params).unwrap_or_else(crate::chat_session::mint_session)
        }
    }
}

fn ax_section(name: &str, body: &str) -> String {
    format!("<ax_section name=\"{name}\">\n{body}\n</ax_section>")
}

fn chat_line(chat: &str, fingerprint: Option<&str>) -> String {
    let graph = fingerprint
        .map(|f| format!(" graph={}", &f[..f.len().min(16)]))
        .unwrap_or_default();
    format!(
        "<ax_chat session={chat}{graph}>Pass \"session\": \"{chat}\" to ax_preflight and to every ax tool call in this chat. A preflight without it starts a new chat.</ax_chat>"
    )
}

/// Policy inject for one MCP connection: skip bodies the agent already holds.
fn session_policy_inject(
    ax: &Ax,
    session: &Value,
    result: &MatchResult,
) -> (String, Vec<(String, u64)>) {
    let delivered: std::collections::HashMap<String, u64> = session
        .get("delivered")
        .and_then(|d| serde_json::from_value(d.clone()).ok())
        .unwrap_or_default();
    let client = session.get("client").and_then(|v| v.as_str()).unwrap_or("");
    let client_loaded = if client.to_ascii_lowercase().contains("cursor")
        && !session
            .get("reset")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    {
        let mut roots = vec![ax.project_root().to_path_buf()];
        roots.extend(ax_utils::paths::home_dir());
        ax_policy::ide_loaded::ide_loaded_keys(&roots, &result.rules, &result.skills)
    } else {
        std::collections::HashSet::new()
    };
    let out = ax_policy::format::format_inject_block_with(
        &result.rules,
        &result.skills,
        usize::MAX,
        ax_policy::format::InjectOptions {
            delivered: Some(&delivered),
            client_loaded: Some(&client_loaded),
            skill_inline_chars: None,
            rule_inline_chars: None,
        },
    );
    (out.text, out.delivered)
}

/// Actions of `ax_specs` that change a spec.
pub const SPECS_WRITE_ACTIONS: &[&str] = &["save", "approve", "import"];

fn spec_history_json(rows: &[ax_usage::SpecHistoryRow]) -> Vec<Value> {
    rows.iter()
        .map(|row| {
            json!({
                "version": row.version,
                "status": row.status,
                "source": row.source,
                "body": row.body,
                "hash": row.content_hash,
                "basedOn": row.based_on,
                "createdAt": row.created_at,
            })
        })
        .collect()
}

fn spec_id_arg(params: &Value) -> Result<&str, String> {
    let id = params
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .ok_or("id is required")?;
    if id.len() > 200 || id.contains(['/', '\\']) || id.contains("..") {
        return Err(format!("not a spec id: {id}"));
    }
    Ok(id)
}

/// The specs and plans this project has registered, their revisions, and a
/// human's edit or approval. Lists only what the project database holds: it
/// never scans plan folders outside the project.
async fn specs_tool(ax: &mut Ax, params: Value) -> Result<Value, String> {
    let action = params
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("list");
    let root = ax.project_root().to_path_buf();
    let pool = ax.db_pool();
    match action {
        "list" => {
            let items = ax_usage::list_specs(pool).await?;
            let mut text = if items.is_empty() {
                "No specs registered in this project.".to_string()
            } else {
                format!("{} specs, newest first.\n", items.len())
            };
            let specs: Vec<Value> = items
                .iter()
                .map(|item| {
                    text.push_str(&format!(
                        "- {} {} (v{}, {}{})\n",
                        item.id,
                        item.title,
                        item.latest_version,
                        item.latest_status,
                        item.approved_version
                            .map(|v| format!(", approved v{v}"))
                            .unwrap_or_default()
                    ));
                    json!({
                        "id": item.id,
                        "title": item.title,
                        "path": item.markdown_path,
                        "kind": item.kind,
                        "detectedKind": item.detected_kind,
                        "approvedVersion": item.approved_version,
                        "latestVersion": item.latest_version,
                        "latestStatus": item.latest_status,
                        "latestSource": item.latest_source,
                        "latestBasedOn": item.latest_based_on,
                        "revisionCount": item.revision_count,
                        "pointerVersion": item.pointer_version,
                        "updatedAt": item.updated_at,
                        "plans": item.plans.iter().map(|plan| json!({
                            "id": plan.id,
                            "title": plan.title,
                            "latestVersion": plan.latest_version,
                            "latestStatus": plan.latest_status,
                        })).collect::<Vec<_>>(),
                    })
                })
                .collect();
            Ok(json!({ "text": text, "specs": specs }))
        }
        "get" => {
            let id = spec_id_arg(&params)?;
            let rows = ax_usage::list_revisions(pool, id).await?;
            if rows.is_empty() {
                return Err(format!("spec not found: {id}"));
            }
            let text = format!("Spec {id}: {} revisions.", rows.len());
            Ok(json!({ "text": text, "id": id, "revisions": spec_history_json(&rows) }))
        }
        "plan" => {
            let id = spec_id_arg(&params)?;
            let rows = ax_usage::list_plan_revisions(pool, id).await?;
            let text = format!("Plan {id}: {} revisions.", rows.len());
            Ok(json!({ "text": text, "id": id, "revisions": spec_history_json(&rows) }))
        }
        "save" => {
            let id = spec_id_arg(&params)?;
            let based_on = params
                .get("basedOn")
                .and_then(Value::as_i64)
                .ok_or("basedOn is required: the version this edit starts from")?;
            let body = params
                .get("body")
                .and_then(Value::as_str)
                .ok_or("body is required")?;
            let revision = ax_usage::save_revision(pool, id, based_on, body).await?;
            Ok(json!({
                "text": format!("Saved {id} as draft v{}.", revision.version),
                "ok": true,
                "version": revision.version,
                "status": revision.status,
                "hash": revision.content_hash,
            }))
        }
        "approve" => {
            let id = spec_id_arg(&params)?;
            let version = params
                .get("version")
                .and_then(Value::as_i64)
                .ok_or("version is required")?;
            let revision = ax_usage::approve_revision(pool, &root, id, version, &[]).await?;
            Ok(json!({
                "text": format!("Approved {id} v{}.", revision.version),
                "ok": true,
                "version": revision.version,
                "status": revision.status,
            }))
        }
        "import" => {
            // The project's own agent plan folders only (.claude/plans, .cursor/plans, …);
            // never the home folder or other projects. The project id matches the Command Center.
            let stored = ax_usage::import_plan_mode_files(pool, &root, "local").await?;
            Ok(json!({
                "text": format!("Imported {stored} plan files from this project."),
                "ok": true,
                "imported": stored,
            }))
        }
        other => Err(format!(
            "unknown action: {other} (list, get, plan, save, approve, import)"
        )),
    }
}

async fn spec_create(ax: &mut Ax, params: Value) -> Result<Value, String> {
    Ok(ax_usage::create_hierarchy_from_json(ax.db_pool(), params).await)
}

async fn spec_plan(ax: &mut Ax, params: Value) -> Result<Value, String> {
    Ok(ax_usage::alternative_plan_from_json(ax.db_pool(), params).await)
}

async fn spec_amend(ax: &mut Ax, params: Value) -> Result<Value, String> {
    Ok(ax_usage::revise_spec_from_json(ax.db_pool(), params).await)
}

async fn spec_revise(ax: &mut Ax, params: Value) -> Result<Value, String> {
    Ok(ax_usage::revise_plan_from_json(ax.db_pool(), params).await)
}

async fn spec_link(ax: &mut Ax, params: Value) -> Result<Value, String> {
    Ok(ax_usage::link_session_from_json(ax.db_pool(), params).await)
}

async fn spec_select(ax: &mut Ax, params: Value) -> Result<Value, String> {
    Ok(ax_usage::select_plan_from_json(ax.db_pool(), params).await)
}

async fn spec_compare(ax: &mut Ax, params: Value) -> Result<Value, String> {
    Ok(ax_usage::compare_plan_from_json(ax.db_pool(), params).await)
}

async fn spec_tree(ax: &mut Ax, params: Value) -> Result<Value, String> {
    Ok(ax_usage::list_hierarchy_from_json(ax.db_pool(), params).await)
}

async fn spec_provenance(ax: &mut Ax, params: Value) -> Result<Value, String> {
    Ok(ax_usage::provenance_from_json(ax.db_pool(), params).await)
}

async fn spec_flag(ax: &mut Ax, params: Value) -> Result<Value, String> {
    Ok(ax_usage::hierarchy_flag_from_json(ax.db_pool(), params).await)
}

async fn spec_review(ax: &mut Ax) -> Result<Value, String> {
    Ok(ax_usage::import_review_from_json(ax.db_pool()).await)
}

async fn spec_policy(ax: &mut Ax, params: Value) -> Result<Value, String> {
    Ok(ax_usage::link_policy_from_json(ax.db_pool(), params).await)
}

async fn spec_compatibility(ax: &mut Ax, params: Value) -> Result<Value, String> {
    Ok(ax_usage::confirm_compatibility_from_json(ax.db_pool(), params).await)
}

async fn spec_approve(ax: &mut Ax, mut params: Value) -> Result<Value, String> {
    if let Some(object) = params.as_object_mut() {
        object.insert("actorKind".into(), Value::String("agent".into()));
    }
    let path = ax_global_db::global_db_path().map_err(|error| error.to_string())?;
    let membership = ax_global_db::open_and_init(&path)
        .await
        .map_err(|error| error.to_string())?;
    Ok(ax_usage::approve_from_json(ax.db_pool(), &membership, params).await)
}

async fn remember(ax: &mut Ax, params: Value) -> Result<Value, String> {
    if params.get("action").and_then(Value::as_str) == Some("confirm") {
        let id = params
            .get("id")
            .and_then(Value::as_str)
            .ok_or("id required")?;
        let confirmed = ax_memory::confirm_memory(ax.db_pool(), id)
            .await
            .map_err(|e| e.to_string())?;
        return Ok(json!({ "ok": confirmed, "id": id, "confirmed": confirmed }));
    }
    if params.get("action").and_then(Value::as_str) == Some("useful")
        || params.get("action").and_then(Value::as_str) == Some("wrong")
    {
        let useful = params.get("action").and_then(Value::as_str) == Some("useful");
        let id = params
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "id required for useful/wrong".to_string())?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let ok = ax_memory::record_feedback(ax.db_pool(), id, useful, now)
            .await
            .map_err(|e| e.to_string())?;
        return Ok(
            json!({ "ok": ok, "id": id, "action": if useful { "useful" } else { "wrong" } }),
        );
    }
    if params.get("action").and_then(Value::as_str) == Some("purge") {
        let id = params
            .get("id")
            .and_then(Value::as_str)
            .ok_or("id required")?;
        let purged = ax_memory::purge_memory(ax.db_pool(), id)
            .await
            .map_err(|e| e.to_string())?;
        return Ok(json!({ "ok": purged, "id": id, "purged": purged }));
    }
    let body = params
        .get("body")
        .or_else(|| params.get("text"))
        .and_then(|v| v.as_str())
        .ok_or("body required")?
        .to_string();
    let input = ax_memory::RememberInput {
        title: params
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        body,
        kind: params
            .get("kind")
            .and_then(|v| v.as_str())
            .map(String::from),
        tags: string_array(params.get("tags")),
        files: string_array(params.get("files")),
        source: Some("mcp".into()),
    };
    ax_memory::assert_scope(ax.project_root(), &input.files).map_err(|e| e.to_string())?;
    let triggers = string_array(params.get("triggers"));
    let row = ax_memory::remember_with_triggers(ax.db_pool(), input, &triggers)
        .await
        .map_err(|e| e.to_string())?;
    let similar = ax_memory::find_similar(
        ax.db_pool(),
        &format!("{} {}", row.title, row.body),
        Some(&row.id),
        0.80,
        3,
    )
    .await
    .unwrap_or_default();
    let suggestions = ax_memory::suggested_triggers(&row.title, &row.files, &row.body, &triggers);
    let instruction = if similar.is_empty() {
        "Memory saved. It will surface in future ax_preflight and ax_recall calls when relevant."
            .to_string()
    } else {
        "Memory saved, but very similar memories already exist (see similar[]). If they contradict the new memory, tell the user and consider deleting the stale one.".to_string()
    };
    Ok(json!({
        "ok": true,
        "id": row.id,
        "title": row.title,
        "kind": row.kind,
        "similar": similar,
        "suggested_triggers": suggestions,
        "instruction": instruction,
    }))
}

async fn recall(ax: &mut Ax, params: Value) -> Result<Value, String> {
    let depth =
        ax_memory::Depth::parse(params.get("depth").and_then(Value::as_str).unwrap_or("hot"))?;
    let limit = params
        .get("limit")
        .and_then(|v| v.as_u64())
        .unwrap_or(5)
        .min(25) as usize;
    let request = ax_memory::SearchRequest {
        query: params
            .get("query")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        cue: params
            .get("cue")
            .and_then(Value::as_str)
            .map(str::to_string),
        id: params.get("id").and_then(Value::as_str).map(str::to_string),
        depth,
        files: string_array(params.get("files")),
        limit,
    };
    if request.id.as_deref().unwrap_or("").is_empty()
        && request.cue.as_deref().unwrap_or("").is_empty()
        && request.query.trim().is_empty()
    {
        return Err("query, cue, or id required".into());
    }
    let mut matches = ax_memory::search(ax.db_pool(), &request)
        .await
        .map_err(|e| e.to_string())?;
    let filter = memory_filter_from_params(&params);
    ax_memory::apply_memory_filter(ax.db_pool(), &mut matches, &filter)
        .await
        .map_err(|e| e.to_string())?;
    let cues = match request.id.as_deref().filter(|id| !id.is_empty()) {
        Some(id) => ax_memory::cues_for(ax.db_pool(), id)
            .await
            .unwrap_or_default(),
        None => Vec::new(),
    };
    let label = request
        .cue
        .clone()
        .or(request.id.clone())
        .unwrap_or(request.query.clone());
    if matches.is_empty() && request.id.as_deref().is_some_and(|id| !id.is_empty()) {
        return Err(format!("No memory with id '{label}'."));
    }
    let text = if matches.is_empty() {
        format!("No memories match '{label}'.")
    } else if request.id.is_some() {
        matches
            .first()
            .map(|hit| {
                format!(
                    "## {} [{}]\n\n{}\n\nFiles: {}\n\nCues: {}",
                    hit.memory.title,
                    hit.memory.id,
                    hit.memory.body,
                    hit.memory.files.join(", "),
                    cues.join(", ")
                )
            })
            .unwrap_or_else(|| format!("No memories match '{label}'."))
    } else {
        crate::smart_output::memory_results(&matches)
    };
    Ok(json!({
        "matches": matches,
        "cues": cues,
        "inject": text,
    }))
}

const HISTORY_OUTCOME_CHARS: usize = 600;

async fn history_tool(ax: &mut Ax, params: Value) -> Result<Value, String> {
    if let Some(id) = params.get("id").and_then(|v| v.as_str()) {
        let entry = ax_memory::history_entry(ax.db_pool(), id)
            .await
            .map_err(|e| e.to_string())?;
        let text = match entry {
            Some(entry) => ax_memory::format_history(&[entry], usize::MAX),
            None => format!("No turn memory with id {id}."),
        };
        return Ok(json!({ "text": text }));
    }
    let query = params
        .get("query")
        .and_then(|v| v.as_str())
        .filter(|q| !q.trim().is_empty())
        .ok_or("query or id required")?;
    let since_ms = match params.get("since").and_then(|v| v.as_str()) {
        Some(date) => Some(ax_memory::parse_since(date).ok_or("since must be YYYY-MM-DD")?),
        None => None,
    };
    let limit = params
        .get("limit")
        .and_then(|v| v.as_u64())
        .unwrap_or(20)
        .clamp(1, 50) as usize;
    let depth =
        ax_memory::Depth::parse(params.get("depth").and_then(Value::as_str).unwrap_or("hot"))?;
    let history_query = ax_memory::HistoryQuery {
        query: query.to_string(),
        since_ms,
        limit,
        archive: depth == ax_memory::Depth::Archive,
    };
    let entries = ax_memory::history(ax.db_pool(), ax.project_root(), &history_query)
        .await
        .map_err(|e| e.to_string())?;
    Ok(json!({
        "text": ax_memory::format_history(&entries, HISTORY_OUTCOME_CHARS),
        "count": entries.len(),
        "entries": entries,
    }))
}

/// Preflight `files` as project-relative `/` paths, the form turn memories store.
async fn project_relative_files(root: &Path, files: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(files.len());
    for file in files {
        let path = Path::new(file);
        let relative = match path.strip_prefix(root) {
            Ok(relative) => relative.to_path_buf(),
            Err(_) => match tokio::fs::canonicalize(path).await {
                Ok(canonical) => canonical
                    .strip_prefix(root)
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|_| path.to_path_buf()),
                Err(_) => path.to_path_buf(),
            },
        };
        let text = relative.to_string_lossy().replace('\\', "/");
        out.push(text.trim_start_matches("./").to_string());
    }
    out
}

async fn expand_tool(ax: &Ax, params: Value) -> Result<Value, String> {
    let id = params
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or("id required")?;
    let offset = params.get("offset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let limit = params
        .get("limit")
        .and_then(|v| v.as_u64())
        .map(|n| n as usize);
    match ax_usage::expand_project_cached(ax.project_root(), id, offset, limit).await {
        Ok(page) => Ok(json!({
            "text": page.text,
            "id": id,
            "offset": offset,
            "nextOffset": page.next_offset,
            "chars": page.chars,
            "total": page.total,
        })),
        Err(msg) => Ok(json!({ "text": msg, "isError": true })),
    }
}

async fn cache_status_tool(params: Value) -> Result<Value, String> {
    let requested = params
        .get("session")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let fallback = crate::verbose::active_session_id();
    let session = requested.as_deref().or(fallback.as_deref());
    let status = ax_usage::load_cache_status(session).await;
    let lines = ax_usage::format_cache_status_lines(session, &status);
    for line in &lines {
        crate::verbose::push_line(line);
    }
    Ok(json!({
        "text": lines.join("\n"),
        "group": ax_usage::cache_group_key(session),
        "context": {
            "enabled": status.enabled,
            "threshold": status.threshold,
            "rows": status.live_rows,
            "storedTokens": status.stored_tokens,
            "expired": status.expired_rows,
            "sessionRows": status.session_rows,
            "sessionStoredTokens": status.session_stored_tokens,
            "sessionInlineTokens": status.session_inline_tokens,
            "error": status.context_error,
        },
        "tokenCache": {
            "entries": status.tokens.entries,
            "capacity": status.tokens.capacity,
            "hits": status.tokens.hits,
            "misses": status.tokens.misses,
            "evictions": status.tokens.evictions,
            "tokenizer": status.tokens.tokenizer,
            "lockOk": status.tokens.lock_ok,
        },
    }))
}

async fn stash_tool(ax: &Ax, params: Value) -> Result<Value, String> {
    let text = params
        .get("text")
        .and_then(|v| v.as_str())
        .ok_or("text required")?;
    let label = params.get("label").and_then(|v| v.as_str());
    match ax_usage::stash_project_text(ax.project_root(), label, text).await {
        Ok(receipt) => Ok(json!({
            "text": format!(
                "Stashed {} tokens as {}. Call ax_expand with that id. The body is not repeated here.",
                receipt.original_tokens, receipt.id
            ),
            "id": receipt.id,
            "originalTokens": receipt.original_tokens,
        })),
        Err(msg) => Ok(json!({ "text": msg, "isError": true })),
    }
}

async fn insights(ax: &mut Ax, params: Value) -> Result<Value, String> {
    let resolution = params
        .get("resolution")
        .and_then(|v| v.as_f64())
        .filter(|r| *r > 0.0)
        .unwrap_or(1.0);
    let god_limit = params
        .get("godLimit")
        .and_then(|v| v.as_u64())
        .unwrap_or(20)
        .clamp(1, 200) as usize;
    let surprising_limit = params
        .get("surprisingLimit")
        .and_then(|v| v.as_u64())
        .unwrap_or(20)
        .clamp(1, 200) as usize;
    let insights = ax
        .insights(resolution, god_limit, surprising_limit)
        .await
        .map_err(|e| e.to_string())?;
    let community_limit = params
        .get("communityLimit")
        .and_then(|v| v.as_u64())
        .map(|n| n.clamp(1, 100_000) as usize);
    let mut value = serde_json::to_value(&insights).map_err(|e| e.to_string())?;
    if let Some(obj) = value.as_object_mut() {
        obj.insert(
            "suggestedQuestions".to_string(),
            json!(ax_core::report::suggested_questions(&insights)),
        );
        if let Some(limit) = community_limit {
            limit_communities(obj, limit);
        }
    }
    Ok(value)
}

/// Keeps the `limit` largest communities; `numCommunities` still counts all of them.
fn limit_communities(obj: &mut serde_json::Map<String, Value>, limit: usize) {
    let Some(Value::Array(list)) = obj.get_mut("communities") else {
        return;
    };
    if list.len() <= limit {
        return;
    }
    let size = |c: &Value| c.get("size").and_then(Value::as_u64).unwrap_or(0);
    list.sort_by_key(|c| std::cmp::Reverse(size(c)));
    list.truncate(limit);
    obj.insert("communitiesTruncated".to_string(), json!(true));
}

async fn report(ax: &mut Ax, params: Value) -> Result<Value, String> {
    let resolution = params
        .get("resolution")
        .and_then(|v| v.as_f64())
        .filter(|r| *r > 0.0)
        .unwrap_or(1.0);
    let markdown = ax
        .architecture_report(resolution)
        .await
        .map_err(|e| e.to_string())?;
    Ok(json!({ "markdown": markdown }))
}

async fn rules(ax: &mut Ax, params: Value) -> Result<Value, String> {
    let prompt = params
        .get("prompt")
        .and_then(|v| v.as_str())
        .map(String::from);
    if let Some(p) = prompt {
        let files = string_array(params.get("files"));
        let input = MatchInput {
            prompt: p,
            cwd: ax.project_root().to_path_buf(),
            open_files: files.iter().map(PathBuf::from).collect(),
            changed_files: vec![],
        };
        let result = ax.match_policy(input).await.map_err(|e| e.to_string())?;
        let ids: Vec<String> = result.rules.iter().map(|rule| rule.id.clone()).collect();
        Ok(json!({ "rules": result.rules, "audits": rule_audit_briefs(ax, &ids) }))
    } else {
        let mut all = ax_policy::list_rules(ax.db_pool())
            .await
            .map_err(|e| e.to_string())?;
        // Resolve each rule's catalog group, as the Command Center does.
        let storage = ax_policy::load_policy_config(ax.project_root()).storage;
        for row in &mut all {
            ax_policy::enrich_rule_row(row, storage);
        }
        let ids: Vec<String> = all.iter().map(|rule| rule.id.clone()).collect();
        Ok(json!({
            "rules": all,
            "groups": ax_policy::skill_groups_json(),
            "audits": rule_audit_briefs(ax, &ids),
        }))
    }
}

fn rule_audit_briefs(ax: &Ax, ids: &[String]) -> serde_json::Map<String, Value> {
    let mut audits = serde_json::Map::new();
    let root = ax.project_root().join(".ax").join("rule-audits");
    for id in ids {
        let Ok(Some(report)) = ax_skill_catalog::load_latest(&root, id) else {
            continue;
        };
        if !ax_skill_catalog::needs_edit(&report) {
            continue;
        }
        let file = if report.edit_file.is_empty() {
            format!("{}/{id}.mdc", report.directory)
        } else {
            report.edit_file.clone()
        };
        audits.insert(
            id.clone(),
            json!(ax_skill_catalog::agent_brief(&report, &file)),
        );
    }
    audits
}

async fn policy_capture(ax: &mut Ax, params: Value) -> Result<Value, String> {
    let action = params
        .get("action")
        .and_then(|v| v.as_str())
        .unwrap_or("propose");
    let prompt = params
        .get("prompt")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let files = string_array(params.get("files"));

    if action == "save" {
        let rule = params.get("rule").ok_or("rule required for save action")?;
        let frontmatter = rule
            .get("frontmatter")
            .cloned()
            .ok_or("rule.frontmatter required")?;
        let store = PolicyStore::new(ax.db_pool().clone(), ax.project_root().to_path_buf());
        checked_caller_paths(&store, PolicyKind::Rule, &frontmatter).await?;
        let fm: RuleFrontmatter = serde_json::from_value(frontmatter).map_err(|e| e.to_string())?;
        let body = rule
            .get("body")
            .and_then(|v| v.as_str())
            .ok_or("rule.body required")?
            .to_string();

        let storage = store.storage();
        let doc = store
            .save_rule(fm.clone(), body)
            .await
            .map_err(|e| e.error)?;
        let storage_label = match storage {
            ax_policy::PolicyStorage::Database => "database",
            ax_policy::PolicyStorage::Files => "files",
        };
        return Ok(json!({
            "ok": true,
            "action": "save",
            "id": doc.frontmatter.id,
            "storage": storage_label,
            "path": format!(".agents/rules/{}.mdc", doc.frontmatter.id),
            "instruction": format!(
                "Rule saved to {storage_label}. It will match on future turns via ax_preflight."
            ),
        }));
    }

    let proposal = propose_rule_from_prompt(&prompt, &files);
    if !proposal.detected {
        return Ok(json!({
            "ok": false,
            "action": "propose",
            "detected": false,
            "instruction": "No directive language found. Use explicit markers (@rule, #rule) or phrases like 'je moet', 'always', 'never'.",
        }));
    }

    let existing: Vec<String> = ax_policy::list_rules(ax.db_pool())
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|r| r.id)
        .collect();
    let proposal = finalize_proposal(proposal, &existing, ax.project_root());

    Ok(json!({
        "ok": true,
        "action": "propose",
        "detected": true,
        "proposal": proposal,
        "preview": proposal.preview,
        "questions": proposal.questions,
        "instruction": "Ask the user each question in questions[] before save. Apply answers to rule.frontmatter/body. Save only after explicit yes — ax_policy_capture action=save writes to ax.db in database mode.",
    }))
}

async fn skill(ax: &mut Ax, params: Value) -> Result<Value, String> {
    if params.get("name").is_none_or(Value::is_null) {
        return skill_list(ax).await;
    }
    let name = params
        .get("name")
        .and_then(|v| v.as_str())
        .ok_or("name required")?;
    let Some(row) = ax
        .get_policy_skill(name)
        .await
        .map_err(|e| e.to_string())?
    else {
        // A core answer for the startup fallback when the optional skill is off.
        if let Some(body) = ax_policy::seeding::core_skill_notice(name) {
            return Ok(json!({ "name": name, "core": true, "enabled": false, "body": body }));
        }
        return Err(format!("skill not found: {name}"));
    };
    let key = format!("skill_full:{name}");
    let hash = ax_policy::format::delivered_body_hash(&row.body, &row.properties);
    let session = params.get(crate::server::SESSION_ARG);
    let seen = session
        .and_then(|s| s.get("delivered"))
        .and_then(|d| d.get(&key))
        .and_then(Value::as_u64);
    if seen == Some(hash) {
        let mut value = json!({
            "text": format!("Skill '{name}' is unchanged since you loaded it earlier in this session; use the copy in your context."),
            "name": name,
            "unchanged": true,
        });
        attach_skill_audit(&mut value, ax, name, &row.source_path);
        return Ok(value);
    }
    let source_path = row.source_path.clone();
    let mut value = json!(row);
    attach_skill_audit(&mut value, ax, name, &source_path);
    if session.is_some() {
        value[crate::server::DELIVERED_KEY] = json!([[key, hash]]);
    }
    Ok(value)
}

fn attach_skill_audit(value: &mut Value, ax: &Ax, name: &str, source_path: &str) {
    let Ok(Some(report)) =
        ax_skill_catalog::load_latest(&ax.project_root().join(".ax").join("skill-audits"), name)
    else {
        return;
    };
    let file = if source_path.is_empty() {
        format!("{}/SKILL.md", report.directory)
    } else {
        source_path.to_string()
    };
    value["audit"] = json!(ax_skill_catalog::agent_brief(&report, &file));
}

/// `ax_skill` without `name`: every skill `ax_skill` can load (project and
/// global), metadata only. Bodies stay behind `ax_skill(name)`.
async fn skill_list(ax: &Ax) -> Result<Value, String> {
    let storage = ax_policy::load_policy_config(ax.project_root()).storage;
    let mut rows = ax.list_policy_skills().await.map_err(|e| e.to_string())?;
    let mut text = format!("{} skills. Load one with ax_skill(name).\n", rows.len());
    let skills: Vec<Value> = rows
        .iter_mut()
        .map(|row| {
            ax_policy::enrich_skill_row(row, storage);
            let mut item = json!({
                "name": row.name,
                "description": row.description,
                "scope": row.scope,
                "enabled": row.enabled,
                "alwaysApply": row.always_apply,
                "priority": row.priority,
                "tags": row.tags,
                "status": row.status,
                "group": row.group,
            });
            if let Some(level) = row.properties.get("level").and_then(Value::as_str) {
                item["level"] = json!(level);
            }
            let state = if row.enabled { "" } else { ", disabled" };
            text.push_str(&format!(
                "- {} ({}{state}): {}\n",
                row.name,
                row.scope,
                row.description.lines().next().unwrap_or("")
            ));
            item
        })
        .collect();
    Ok(json!({ "text": text, "skills": skills, "groups": ax_policy::skill_groups_json() }))
}

const POLICY_ID_MAX_CHARS: usize = 128;

/// A rule id or skill name that is safe to use as a file name.
fn policy_item_id(id: &str) -> Result<&str, String> {
    if id.is_empty()
        || id.chars().count() > POLICY_ID_MAX_CHARS
        || id.contains(['/', '\\'])
        || id.contains("..")
        || id.trim() != id
        || id.chars().any(char::is_control)
    {
        return Err(format!(
            "invalid id: use 1-{POLICY_ID_MAX_CHARS} characters without path separators or '..'"
        ));
    }
    Ok(id)
}

#[derive(Clone, Copy, PartialEq)]
enum PolicyKind {
    Rule,
    Skill,
}

impl PolicyKind {
    fn label(self) -> &'static str {
        match self {
            PolicyKind::Rule => "rule",
            PolicyKind::Skill => "skill",
        }
    }
}

/// The item as `ax_policy_manage` returns it: frontmatter, body and raw text,
/// without server file paths.
struct ManagedItem {
    scope: String,
    root_id: Option<String>,
    source: Option<String>,
    value: Value,
}

/// Checks the parts of caller-supplied frontmatter that name a place on disk:
/// the id (it becomes a file name) and `source` (an external file the item is
/// written to). A caller may keep the source an item already has, but never set
/// or change it: otherwise any caller with write access could make the server
/// write a file anywhere it can write. Returns the checked id.
async fn checked_caller_paths(
    store: &PolicyStore,
    kind: PolicyKind,
    frontmatter: &Value,
) -> Result<String, String> {
    let id_field = if kind == PolicyKind::Rule {
        "id"
    } else {
        "name"
    };
    let id = frontmatter
        .get(id_field)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("frontmatter.{id_field} is required"))?;
    let id = policy_item_id(id)?.to_string();
    let source = frontmatter
        .get("source")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    if let Some(source) = source {
        let existing = managed_item(store, kind, &id).await?;
        if Some(source) != existing.as_ref().and_then(|e| e.source.as_deref()) {
            return Err("source cannot be set here".into());
        }
    }
    Ok(id)
}

async fn managed_item(
    store: &PolicyStore,
    kind: PolicyKind,
    id: &str,
) -> Result<Option<ManagedItem>, String> {
    let item = match kind {
        PolicyKind::Rule => store
            .get_rule_doc(id)
            .await
            .map_err(|e| e.to_string())?
            .map(|doc| ManagedItem {
                scope: doc.frontmatter.scope.clone(),
                root_id: doc.frontmatter.root_id.clone(),
                source: doc.frontmatter.source.clone(),
                value: json!({ "frontmatter": doc.frontmatter, "body": doc.body, "raw": doc.raw }),
            }),
        PolicyKind::Skill => store
            .get_skill_doc(id)
            .await
            .map_err(|e| e.to_string())?
            .map(|doc| ManagedItem {
                scope: doc.frontmatter.scope.clone(),
                root_id: doc.frontmatter.root_id.clone(),
                source: doc.frontmatter.source.clone(),
                value: json!({ "frontmatter": doc.frontmatter, "body": doc.body, "raw": doc.raw }),
            }),
    };
    Ok(item)
}

/// A write may only touch a project item that lives in the project itself.
fn writable_project_item(kind: PolicyKind, id: &str, item: &ManagedItem) -> Result<(), String> {
    if item.scope != "project" {
        return Err(format!(
            "{} '{id}' has scope {}; only project scope can be changed here",
            kind.label(),
            item.scope
        ));
    }
    if item.root_id.as_deref().is_some_and(|r| !r.is_empty()) {
        return Err(format!(
            "{} '{id}' lives in a configured policy root; it cannot be changed here",
            kind.label()
        ));
    }
    Ok(())
}

/// One agent as `ax_agents` lists it: no body.
fn agent_summary(root: &std::path::Path, agent: &ax_policy::PolicyAgent) -> Value {
    let fm = &agent.frontmatter;
    json!({
        "name": fm.name,
        "description": fm.description,
        "model": fm.model,
        "tools": fm.tools,
        "maxTurns": fm.max_turns,
        "enabled": fm.enabled,
        "status": fm.status,
        "scope": fm.scope,
        "export": ax_policy::agent_export_state(root, agent),
    })
}

/// `ax_agents`: every agent definition of the project without bodies, or one
/// agent with its body. Read-only.
async fn agents(ax: &mut Ax, params: Value) -> Result<Value, String> {
    let root = ax.project_root().to_path_buf();
    if let Some(name) = params.get("name").filter(|v| !v.is_null()) {
        let name = name.as_str().ok_or("name must be text")?;
        let agent = ax_policy::get_agent(ax.db_pool(), &root, policy_item_id(name)?)
            .await?
            .ok_or_else(|| format!("agent not found: {name}"))?;
        let mut value = agent_summary(&root, &agent);
        value["body"] = json!(agent.body);
        value["text"] = json!(format!("agent {name} ({})", agent.frontmatter.scope));
        return Ok(value);
    }
    let ax_policy::AgentList {
        agents,
        unmanaged,
        problems,
    } = ax_policy::list_agents(ax.db_pool(), &root).await?;
    let mut text = format!("{} agents. Load one with ax_agents(name).\n", agents.len());
    for agent in &agents {
        let fm = &agent.frontmatter;
        let state = if fm.enabled { "" } else { ", disabled" };
        text.push_str(&format!(
            "- {} ({}{state}): {}\n",
            fm.name,
            fm.scope,
            fm.description.lines().next().unwrap_or("")
        ));
    }
    for file in &unmanaged {
        text.push_str(&format!("Not managed by Ax: {}\n", file.path));
    }
    for problem in &problems {
        text.push_str(&format!("Not used: {} ({})\n", problem.path, problem.reason));
    }
    let rows: Vec<Value> = agents.iter().map(|a| agent_summary(&root, a)).collect();
    // Paths are inside the project; the server's own folders are not named.
    let problems: Vec<Value> = problems
        .iter()
        .map(|p| json!({ "path": p.path, "reason": p.reason }))
        .collect();
    Ok(json!({ "text": text, "agents": rows, "unmanaged": unmanaged, "problems": problems }))
}

/// `ax_policy_manage` with `kind: "agent"`: the same actions as for a rule or
/// a skill, and `import` for a file found in the IDE folder.
async fn agent_manage(ax: &mut Ax, action: &str, params: &Value) -> Result<Value, String> {
    let root = ax.project_root().to_path_buf();
    let pool = ax.db_pool().clone();
    let id_param = || -> Result<String, String> {
        let id = params
            .get("id")
            .and_then(Value::as_str)
            .ok_or("id is required")?;
        policy_item_id(id).map(str::to_owned)
    };
    let answer = |text: String, id: &str, saved: Option<&ax_policy::SavedAgent>| {
        // A file in the IDE folder that Ax may not touch is said in the text.
        let conflict = saved
            .filter(|s| s.export.state == "conflict")
            .and_then(|s| s.export.reason.as_deref());
        let text = match conflict {
            Some(reason) => format!("{text}. {reason}"),
            None => text,
        };
        let mut value = json!({ "text": text, "ok": true, "kind": "agent", "id": id });
        if let Some(saved) = saved {
            value["item"] = saved.agent.item_json();
            value["export"] = json!(saved.export);
        }
        value
    };
    match action {
        "get" => {
            let id = id_param()?;
            let agent = ax_policy::get_agent(&pool, &root, &id)
                .await?
                .ok_or_else(|| format!("agent not found: {id}"))?;
            Ok(json!({
                "text": format!("agent {id} ({})", agent.frontmatter.scope),
                "ok": true,
                "kind": "agent",
                "id": id,
                "item": agent.item_json(),
                "export": ax_policy::agent_export_state(&root, &agent),
            }))
        }
        "save" => {
            let item = params.get("item").ok_or("item is required")?;
            let fm = item
                .get("frontmatter")
                .filter(|fm| fm.is_object())
                .ok_or("item.frontmatter is required")?;
            let body = item
                .get("body")
                .and_then(Value::as_str)
                .ok_or("item.body is required")?;
            if fm
                .get("scope")
                .is_some_and(|s| !s.is_null() && s.as_str() != Some("project"))
            {
                return Err("only project scope can be saved here".into());
            }
            if fm.get("rootId").is_some_and(|v| !v.is_null())
                || fm.get("root_id").is_some_and(|v| !v.is_null())
            {
                return Err("rootId is not accepted; only project scope can be saved".into());
            }
            let frontmatter = ax_policy::AgentFrontmatter::from_json(fm)?;
            let id = frontmatter.name.clone();
            let saved = ax_policy::save_agent(&pool, &root, frontmatter, body).await?;
            let verb = if saved.created { "created" } else { "updated" };
            Ok(answer(format!("agent {id} {verb}"), &id, Some(&saved)))
        }
        "set_enabled" => {
            let id = id_param()?;
            let enabled = params
                .get("enabled")
                .and_then(Value::as_bool)
                .ok_or("enabled (true or false) is required")?;
            let saved = ax_policy::set_agent_enabled(&pool, &root, &id, enabled)
                .await?
                .ok_or_else(|| format!("agent not found: {id}"))?;
            let state = if enabled { "enabled" } else { "disabled" };
            Ok(answer(format!("agent {id} {state}"), &id, Some(&saved)))
        }
        "delete" => {
            let id = id_param()?;
            let deleted = ax_policy::delete_agent(&pool, &root, &id)
                .await?
                .ok_or_else(|| format!("agent not found: {id}"))?;
            let export = &deleted.export;
            // Every file Ax had to leave in place is named in the text.
            let mut text = format!("agent {id} deleted");
            if let Some(reason) = export.reason.as_deref().filter(|_| export.state == "conflict") {
                text.push_str(&format!(". {reason}"));
            }
            if let Some(reason) = &deleted.policy_file_left {
                text.push_str(&format!(". {reason}"));
            }
            let mut value = answer(text, &id, None);
            value["export"] = json!(export);
            value["policyFileLeft"] = json!(deleted.policy_file_left);
            Ok(value)
        }
        "import" => {
            let id = id_param()?;
            let saved = ax_policy::import_agent(&pool, &root, &id).await?;
            Ok(answer(format!("agent {id} imported"), &id, Some(&saved)))
        }
        other => Err(format!(
            "unknown action {other}: use get, save, set_enabled, delete or import"
        )),
    }
}

/// Create, read, enable/disable and delete project rules and skills, the same
/// way the Command Center does through `PolicyStore`. Each store write updates
/// the policy index row itself, so the next `ax_rules`, `ax_skill` and
/// `ax_preflight` see the change.
/// `ax_seeding`: the optional skills and rules of this project (or this
/// machine) through the same service as `ax configure` and ax-admin.
async fn seeding_tool(ax: &mut Ax, params: Value) -> Result<Value, String> {
    use ax_policy::seeding::{self, ComponentKind, Request, Target};
    let action = params.get("action").and_then(Value::as_str).unwrap_or("list");
    let target = match params.get("scope").and_then(Value::as_str) {
        None | Some("project") => Target::project(ax.project_root()),
        Some("machine") => Target::machine().ok_or("no home directory")?,
        Some(other) => return Err(format!("scope must be project or machine, not '{other}'")),
    };
    let kind = match params.get("kind").and_then(Value::as_str) {
        None => None,
        Some(k) => Some(ComponentKind::parse(k).ok_or("kind must be rule or skill")?),
    };
    match action {
        "list" => {
            let mut status = seeding::status(&target)?;
            if let Some(kind) = kind {
                status.components.retain(|c| c.component.kind == kind);
            }
            serde_json::to_value(status).map_err(|e| e.to_string())
        }
        "export" => serde_json::to_value(seeding::export(&target)?).map_err(|e| e.to_string()),
        "plan" | "apply" | "import" => {
            let (request, unknown) = if action == "import" {
                let selection = params
                    .get("selection")
                    .cloned()
                    .ok_or("selection is required: the object export returned")?;
                let export: seeding::SelectionExport =
                    serde_json::from_value(selection).map_err(|e| format!("selection: {e}"))?;
                let (desired, unknown) = seeding::desired_from_export(target.scope(), &export)?;
                let request = Request {
                    select: Some(desired.into_iter().collect()),
                    with_deps: true,
                    ..Default::default()
                };
                (request, unknown)
            } else {
                let request: Request =
                    serde_json::from_value(params.clone()).map_err(|e| e.to_string())?;
                (request, Vec::new())
            };
            let plan = seeding::plan_request(&target, &request, kind)?;
            let dry = action == "plan"
                || (action == "import" && params.get("dryRun").and_then(Value::as_bool) == Some(true));
            if dry || plan.is_blocked() {
                return Ok(json!({ "plan": plan, "applied": false, "unknown": unknown }));
            }
            let report = match &target {
                Target::Project(root) => seeding::apply_and_index(ax.db_pool(), root, &plan).await?,
                Target::Machine { .. } => seeding::apply(&target, &plan)?,
            };
            Ok(json!({ "plan": plan, "applied": true, "report": report, "unknown": unknown }))
        }
        other => Err(format!(
            "unknown action '{other}': use list, plan, apply, export or import"
        )),
    }
}

async fn policy_manage(ax: &mut Ax, params: Value) -> Result<Value, String> {
    let action = params
        .get("action")
        .and_then(Value::as_str)
        .ok_or("action is required: get, save, set_enabled or delete")?;
    let kind = match params.get("kind").and_then(Value::as_str) {
        Some("rule") => Some(PolicyKind::Rule),
        Some("skill") => Some(PolicyKind::Skill),
        Some("agent") => None,
        _ => return Err("kind must be rule, skill or agent".into()),
    };
    if params.get("rootId").is_some_and(|v| !v.is_null())
        || params.get("root_id").is_some_and(|v| !v.is_null())
    {
        return Err("rootId is not accepted; only project scope can be managed".into());
    }
    // An agent has its own store; a rule and a skill share the one below.
    let Some(kind) = kind else {
        return agent_manage(ax, action, &params).await;
    };
    let store = PolicyStore::new(ax.db_pool().clone(), ax.project_root().to_path_buf());
    let label = kind.label();
    let id_param = || -> Result<String, String> {
        let id = params
            .get("id")
            .and_then(Value::as_str)
            .ok_or("id is required")?;
        policy_item_id(id).map(str::to_owned)
    };
    match action {
        "get" => {
            let id = id_param()?;
            let item = managed_item(&store, kind, &id)
                .await?
                .ok_or_else(|| format!("{label} not found: {id}"))?;
            Ok(json!({
                "text": format!("{label} {id} ({})", item.scope),
                "ok": true,
                "kind": label,
                "id": id,
                "item": item.value,
            }))
        }
        "save" => {
            let item = params.get("item").ok_or("item is required")?;
            let fm = item
                .get("frontmatter")
                .filter(|fm| fm.is_object())
                .ok_or("item.frontmatter is required")?;
            let body = item
                .get("body")
                .and_then(Value::as_str)
                .ok_or("item.body is required")?
                .to_string();
            if fm
                .get("scope")
                .is_some_and(|s| !s.is_null() && s.as_str() != Some("project"))
            {
                return Err("only project scope can be saved here".into());
            }
            if fm.get("rootId").is_some_and(|v| !v.is_null())
                || fm.get("root_id").is_some_and(|v| !v.is_null())
            {
                return Err("rootId is not accepted; only project scope can be saved".into());
            }
            // The id and any external source file are checked like every caller's.
            let id = checked_caller_paths(&store, kind, fm).await?;
            let existing = managed_item(&store, kind, &id).await?;
            if let Some(existing) = &existing {
                writable_project_item(kind, &id, existing)?;
            }
            let mut fm = fm.clone();
            fm["scope"] = json!("project");
            let saved = match kind {
                PolicyKind::Rule => {
                    let fm: RuleFrontmatter = serde_json::from_value(fm)
                        .map_err(|e| format!("invalid frontmatter: {e}"))?;
                    let doc = store.save_rule(fm, body).await.map_err(|e| e.error)?;
                    json!({ "frontmatter": doc.frontmatter, "body": doc.body, "raw": doc.raw })
                }
                PolicyKind::Skill => {
                    let fm: ax_policy::SkillFrontmatter = serde_json::from_value(fm)
                        .map_err(|e| format!("invalid frontmatter: {e}"))?;
                    let doc = store.save_skill(fm, body).await.map_err(|e| e.error)?;
                    json!({ "frontmatter": doc.frontmatter, "body": doc.body, "raw": doc.raw })
                }
            };
            let verb = if existing.is_some() {
                "updated"
            } else {
                "created"
            };
            Ok(json!({
                "text": format!("{label} {id} {verb}"),
                "ok": true,
                "kind": label,
                "id": id,
                "item": saved,
            }))
        }
        "set_enabled" => {
            let id = id_param()?;
            let enabled = params
                .get("enabled")
                .and_then(Value::as_bool)
                .ok_or("enabled (true or false) is required")?;
            let existing = managed_item(&store, kind, &id)
                .await?
                .ok_or_else(|| format!("{label} not found: {id}"))?;
            writable_project_item(kind, &id, &existing)?;
            // Same steps as PolicyStore::set_enabled, but for this kind only:
            // a rule and a skill may share an id.
            let saved = match kind {
                PolicyKind::Rule => {
                    let mut doc = store
                        .get_rule_doc(&id)
                        .await
                        .map_err(|e| e.to_string())?
                        .ok_or_else(|| format!("{label} not found: {id}"))?;
                    doc.frontmatter.enabled = enabled;
                    let doc = store
                        .save_rule(doc.frontmatter, doc.body)
                        .await
                        .map_err(|e| e.error)?;
                    json!({ "frontmatter": doc.frontmatter, "body": doc.body, "raw": doc.raw })
                }
                PolicyKind::Skill => {
                    let mut doc = store
                        .get_skill_doc(&id)
                        .await
                        .map_err(|e| e.to_string())?
                        .ok_or_else(|| format!("{label} not found: {id}"))?;
                    doc.frontmatter.enabled = enabled;
                    let doc = store
                        .save_skill(doc.frontmatter, doc.body)
                        .await
                        .map_err(|e| e.error)?;
                    json!({ "frontmatter": doc.frontmatter, "body": doc.body, "raw": doc.raw })
                }
            };
            let state = if enabled { "enabled" } else { "disabled" };
            Ok(json!({
                "text": format!("{label} {id} {state}"),
                "ok": true,
                "kind": label,
                "id": id,
                "item": saved,
            }))
        }
        "delete" => {
            let id = id_param()?;
            let existing = managed_item(&store, kind, &id)
                .await?
                .ok_or_else(|| format!("{label} not found: {id}"))?;
            writable_project_item(kind, &id, &existing)?;
            let removed = match kind {
                PolicyKind::Rule => store.delete_rule(&id).await,
                PolicyKind::Skill => store.delete_skill(&id).await,
            }
            .map_err(|e| e.to_string())?;
            if !removed {
                return Err(format!("{label} not found: {id}"));
            }
            Ok(json!({
                "text": format!("{label} {id} deleted"),
                "ok": true,
                "kind": label,
                "id": id,
            }))
        }
        other => Err(format!(
            "unknown action {other}: use get, save, set_enabled or delete"
        )),
    }
}

/// Rows per page of `ax_memory_manage list` and `ax_sessions list`.
const MANAGE_DEFAULT_LIMIT: u64 = 50;
const MANAGE_MAX_LIMIT: u64 = 100;
const MEMORY_SUMMARY_CHARS: usize = 200;
const MEMORY_TITLE_MAX_CHARS: usize = 300;
const MEMORY_BODY_MAX_CHARS: usize = 100_000;
const MEMORY_TAG_MAX_CHARS: usize = 100;
const MEMORY_MAX_TAGS: usize = 50;
const MEMORY_FILTER_MAX_CHARS: usize = 200;

/// `ax_memory_manage` actions that change a memory. The rest only read.
pub const MEMORY_MANAGE_WRITE_ACTIONS: &[&str] = &["update", "set_enabled", "forget"];

fn page_params(params: &Value) -> Result<(usize, usize), String> {
    let number = |key: &str, default: u64| -> Result<u64, String> {
        match params.get(key) {
            None | Some(Value::Null) => Ok(default),
            Some(v) => v
                .as_u64()
                .ok_or_else(|| format!("{key} must be a whole number of 0 or more")),
        }
    };
    let limit = number("limit", MANAGE_DEFAULT_LIMIT)?.clamp(1, MANAGE_MAX_LIMIT);
    let offset = number("offset", 0)?;
    Ok((
        limit as usize,
        usize::try_from(offset).unwrap_or(usize::MAX),
    ))
}

/// A memory id is used as a key only, but ids that look like paths are refused
/// everywhere, as for rules and skills.
fn memory_id_param(params: &Value) -> Result<String, String> {
    let id = params
        .get("id")
        .and_then(Value::as_str)
        .ok_or("id is required")?;
    policy_item_id(id).map(str::to_owned)
}

/// A session id as chats and hooks write it: letters, digits, `-`, `_`, `.`, `:`.
fn session_id_checked(id: &str) -> Result<&str, String> {
    let usable = ax_usage::session_from_args(&json!({ "session": id }));
    if usable.as_deref() != Some(id) || id.contains("..") {
        return Err(
            "invalid session id: use letters, digits, '-', '_', '.' or ':' (no '..', no spaces)"
                .into(),
        );
    }
    Ok(id)
}

/// The body as one line of at most `MEMORY_SUMMARY_CHARS` characters.
fn memory_summary(body: &str) -> String {
    let line = body.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= MEMORY_SUMMARY_CHARS {
        return line;
    }
    let mut short: String = line.chars().take(MEMORY_SUMMARY_CHARS - 1).collect();
    short.push('…');
    short
}

/// A stored session id that names a real session (not empty, not the backfill marker).
fn known_session(session: Option<&String>) -> Option<&str> {
    session
        .map(String::as_str)
        .filter(|s| !s.trim().is_empty() && *s != "Unlinked")
}

fn memory_list_row(row: &ax_memory::MemoryRow, session: Option<&String>) -> Value {
    let mut item = json!({
        "id": row.id,
        "kind": row.kind,
        "title": row.title,
        "summary": memory_summary(&row.body),
        "tags": row.tags,
        "files": row.files,
        "confidence": row.confidence,
        "source": row.source,
        "enabled": row.enabled,
        "tier": row.tier,
        "createdAt": row.created_at,
        "updatedAt": row.updated_at,
    });
    if let Some(session) = known_session(session) {
        item["sessionId"] = json!(session);
    }
    item
}

async fn memory_rows_with_sessions(
    pool: &sqlx::SqlitePool,
    rows: &[ax_memory::MemoryRow],
) -> Result<Vec<Value>, String> {
    let ids: Vec<String> = rows.iter().map(|row| row.id.clone()).collect();
    let sessions = ax_memory::session_ids(pool, &ids)
        .await
        .map_err(|e| e.to_string())?;
    Ok(rows
        .iter()
        .map(|row| memory_list_row(row, sessions.get(&row.id)))
        .collect())
}

fn optional_filter_text(params: &Value, key: &str) -> Result<Option<String>, String> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let s = s.trim();
            if s.chars().count() > MEMORY_FILTER_MAX_CHARS {
                return Err(format!(
                    "{key} is longer than {MEMORY_FILTER_MAX_CHARS} characters"
                ));
            }
            Ok((!s.is_empty()).then(|| s.to_string()))
        }
        Some(_) => Err(format!("{key} must be a string")),
    }
}

fn memory_list_filter(params: &Value) -> Result<ax_memory::MemoryListFilter, String> {
    let kind = optional_filter_text(params, "kind")?;
    let text = optional_filter_text(params, "text")?;
    let session = optional_filter_text(params, "fromSession")?
        .map(|s| session_id_checked(&s).map(str::to_owned))
        .transpose()?;
    let enabled = match params.get("enabled") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(b)) => Some(*b),
        Some(_) => return Err("enabled must be true or false".into()),
    };
    Ok(ax_memory::MemoryListFilter {
        kind,
        text,
        session,
        enabled,
    })
}

fn memory_tags_param(value: &Value) -> Result<Vec<String>, String> {
    let items = value.as_array().ok_or("tags must be an array of strings")?;
    if items.len() > MEMORY_MAX_TAGS {
        return Err(format!("at most {MEMORY_MAX_TAGS} tags"));
    }
    let mut tags = Vec::with_capacity(items.len());
    for item in items {
        let tag = item
            .as_str()
            .ok_or("tags must be an array of strings")?
            .trim();
        if tag.is_empty() || tag.chars().count() > MEMORY_TAG_MAX_CHARS {
            return Err(format!(
                "each tag needs 1-{MEMORY_TAG_MAX_CHARS} characters"
            ));
        }
        if !tags.iter().any(|t| t == tag) {
            tags.push(tag.to_string());
        }
    }
    Ok(tags)
}

/// Tokens of one memory's parts, as a recall puts them into an agent's context.
fn memory_tokens_json(row: &ax_memory::MemoryRow) -> Value {
    let count = |text: &str| ax_usage::count_tokens(text) as i64;
    let title = count(&row.title);
    let body = count(&row.body);
    let tags = count(&row.tags.join(", "));
    let files = count(&row.files.join("\n"));
    json!({
        "total": title + body + tags + files,
        "title": title,
        "body": body,
        "tags": tags,
        "files": files,
    })
}

/// List, read, edit, switch off and forget memories of this project.
async fn memory_manage(ax: &mut Ax, params: Value) -> Result<Value, String> {
    let action = params
        .get("action")
        .and_then(Value::as_str)
        .ok_or("action is required: list, get, update, set_enabled or forget")?;
    let pool = ax.db_pool();
    match action {
        "list" => {
            let (limit, offset) = page_params(&params)?;
            let filter = memory_list_filter(&params)?;
            let (rows, total) = ax_memory::list_filtered(pool, &filter, limit, offset)
                .await
                .map_err(|e| e.to_string())?;
            let memories = memory_rows_with_sessions(pool, &rows).await?;
            let mut text = if rows.is_empty() {
                format!("No memories on this page ({total} match).")
            } else {
                format!(
                    "Memories {}-{} of {total}, newest first. Open one with action get.\n",
                    offset + 1,
                    offset + rows.len()
                )
            };
            for row in &rows {
                let state = if row.enabled { "" } else { ", off" };
                text.push_str(&format!(
                    "- [{}] {} ({}{state})\n",
                    row.kind, row.title, row.id
                ));
            }
            Ok(json!({ "text": text, "total": total, "memories": memories }))
        }
        "get" => {
            let id = memory_id_param(&params)?;
            let row = ax_memory::get(pool, &id)
                .await
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("memory not found: {id}"))?;
            let session = ax_memory::session_ids(pool, std::slice::from_ref(&row.id))
                .await
                .map_err(|e| e.to_string())?;
            let mut memory = memory_list_row(&row, session.get(&row.id));
            memory["body"] = json!(row.body);
            memory["tokens"] = memory_tokens_json(&row);
            let tags = if row.tags.is_empty() {
                String::new()
            } else {
                format!(" · tags: {}", row.tags.join(", "))
            };
            let text = format!(
                "{} ({}, {}{tags})\n\n{}",
                row.title,
                row.kind,
                if row.enabled { "on" } else { "off" },
                row.body
            );
            Ok(json!({ "text": text, "memory": memory }))
        }
        "update" => {
            let id = memory_id_param(&params)?;
            let row = ax_memory::get(pool, &id)
                .await
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("memory not found: {id}"))?;
            let mut changed = false;
            let title = match params.get("title") {
                None | Some(Value::Null) => row.title.clone(),
                Some(Value::String(t)) => {
                    let t = t.trim();
                    if t.is_empty() || t.chars().count() > MEMORY_TITLE_MAX_CHARS {
                        return Err(format!("title needs 1-{MEMORY_TITLE_MAX_CHARS} characters"));
                    }
                    changed = true;
                    t.to_string()
                }
                Some(_) => return Err("title must be a string".into()),
            };
            let body = match params.get("body") {
                None | Some(Value::Null) => row.body.clone(),
                Some(Value::String(b)) => {
                    if b.trim().is_empty() || b.chars().count() > MEMORY_BODY_MAX_CHARS {
                        return Err(format!("body needs 1-{MEMORY_BODY_MAX_CHARS} characters"));
                    }
                    changed = true;
                    b.clone()
                }
                Some(_) => return Err("body must be a string".into()),
            };
            let kind = match params.get("kind") {
                None | Some(Value::Null) => row.kind.clone(),
                Some(Value::String(k)) => {
                    if !ax_memory::MEMORY_KINDS.contains(&k.as_str()) {
                        return Err(format!(
                            "kind must be one of: {}",
                            ax_memory::MEMORY_KINDS.join(", ")
                        ));
                    }
                    changed = true;
                    k.clone()
                }
                Some(_) => return Err("kind must be a string".into()),
            };
            let tags = match params.get("tags") {
                None | Some(Value::Null) => row.tags.clone(),
                Some(v) => {
                    changed = true;
                    memory_tags_param(v)?
                }
            };
            if !changed {
                return Err("nothing to update: pass title, body, tags or kind".into());
            }
            let updated = ax_memory::update(
                pool,
                &id,
                ax_memory::RememberInput {
                    title,
                    body,
                    kind: Some(kind),
                    tags,
                    files: row.files.clone(),
                    source: None,
                },
            )
            .await
            .map_err(|e| e.to_string())?;
            if !updated {
                return Err(format!("memory not found: {id}"));
            }
            let row = ax_memory::get(pool, &id)
                .await
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("memory not found: {id}"))?;
            let session = ax_memory::session_ids(pool, std::slice::from_ref(&row.id))
                .await
                .map_err(|e| e.to_string())?;
            let mut memory = memory_list_row(&row, session.get(&row.id));
            memory["body"] = json!(row.body);
            Ok(json!({
                "text": format!("Memory {id} updated."),
                "ok": true,
                "memory": memory,
            }))
        }
        "set_enabled" => {
            let id = memory_id_param(&params)?;
            let enabled = params
                .get("enabled")
                .and_then(Value::as_bool)
                .ok_or("enabled (true or false) is required")?;
            let found = ax_memory::set_enabled(pool, &id, enabled)
                .await
                .map_err(|e| e.to_string())?;
            if !found {
                return Err(format!("memory not found: {id}"));
            }
            let state = if enabled { "on" } else { "off" };
            Ok(json!({
                "text": format!("Memory {id} switched {state}."),
                "ok": true,
                "memoryId": id,
                "enabled": enabled,
            }))
        }
        "forget" => {
            let id = memory_id_param(&params)?;
            // Purge, not a plain delete: the memory's cues, links and vectors go too,
            // and a tombstone keeps a sync or restore from bringing it back.
            let purged = ax_memory::purge_memory(pool, &id)
                .await
                .map_err(|e| e.to_string())?;
            if !purged {
                return Err(format!("memory not found: {id}"));
            }
            Ok(json!({
                "text": format!("Memory {id} forgotten."),
                "ok": true,
                "memoryId": id,
                "forgotten": true,
            }))
        }
        other => Err(format!(
            "unknown action {other}: use list, get, update, set_enabled or forget"
        )),
    }
}

/// Unix seconds (working-context rows) as Unix milliseconds, like every other time here.
fn seconds_to_ms(seconds: i64) -> i64 {
    seconds.saturating_mul(1000)
}

/// Turns returned by `ax_sessions get`, newest first.
const SESSION_TURNS_MAX: usize = 50;
/// A newest turn with a call in this window still counts as active.
const SESSION_TURN_ACTIVE_MS: i64 = 10 * 60 * 1000;

/// Turns (newest first) as JSON, each with the memories created while it ran.
fn session_turns_json(
    turns: &[ax_usage::SessionTurn],
    memories: &[ax_memory::MemoryRow],
    now_ms: i64,
) -> Vec<Value> {
    turns
        .iter()
        .take(SESSION_TURNS_MAX)
        .enumerate()
        .map(|(index, turn)| {
            // turns[index - 1] is the next newer turn; its start ends this one.
            let next_start = index.checked_sub(1).map(|i| turns[i].started_at_ms);
            let active = next_start.is_none() && now_ms - turn.last_at_ms < SESSION_TURN_ACTIVE_MS;
            let made: Vec<Value> = memories
                .iter()
                .filter(|m| {
                    m.created_at >= turn.started_at_ms
                        && next_start.is_none_or(|next| m.created_at < next)
                })
                .map(|m| json!({ "id": m.id, "kind": m.kind, "title": m.title }))
                .collect();
            let tools: Vec<Value> = turn
                .tools
                .iter()
                .map(|(tool, count)| json!({ "tool": tool, "count": count }))
                .collect();
            let mut item = json!({
                "id": format!("turn-{}", turn.number),
                "number": turn.number,
                "startedAt": turn.started_at_ms,
                "status": if active { "active" } else { "finished" },
                "calls": turn.calls,
                "tools": tools,
                "memories": made,
            });
            if !active {
                item["endedAt"] = json!(turn.last_at_ms);
            }
            if let Some(title) = &turn.title {
                item["summary"] = json!(title);
            }
            if turn.context_tokens > 0 {
                item["contextTokens"] = json!(turn.context_tokens);
            }
            item
        })
        .collect()
}

/// What ax put into a session's context, as `ax_sessions get` returns it.
fn session_context_json(context: &ax_usage::SessionContext) -> Value {
    let parts: Vec<Value> = context
        .parts
        .iter()
        .map(|part| {
            let tools: Vec<Value> = part
                .tools
                .iter()
                .map(|t| json!({ "tool": t.tool, "tokens": t.tokens, "calls": t.calls }))
                .collect();
            json!({
                "id": part.id,
                "label": part.label,
                "tokens": part.tokens,
                "calls": part.calls,
                "tools": tools,
            })
        })
        .collect();
    json!({
        "totalTokens": context.total_tokens,
        "calls": context.calls,
        "shortenedCalls": context.shortened_calls,
        "parts": parts,
    })
}

/// `ax_sessions context`: what ax put into a session's context up to and including the
/// second of `until` (Unix ms), or over the whole session without it. The session index
/// keeps seconds, so a call in the same second as `until` counts.
fn session_context_until_json(calls: &[ax_usage::SessionCall], until: Option<i64>) -> Value {
    let upto: Vec<ax_usage::SessionCall> = calls
        .iter()
        .filter(|call| until.is_none_or(|u| call.at_ms.div_euclid(1000) <= u.div_euclid(1000)))
        .cloned()
        .collect();
    let context = ax_usage::session_context(&upto);
    json!({
        "text": session_context_line(&context),
        "context": session_context_json(&context),
        "until": until,
    })
}

/// The last line of the `ax_sessions get` text.
fn session_context_line(context: &ax_usage::SessionContext) -> String {
    format!(
        "Context from ax: {} tokens over {} calls.\n",
        context.total_tokens, context.calls
    )
}

/// `contextTokens` of a list row: only a session with calls has one.
fn list_context_tokens(calls: &[ax_usage::SessionCall]) -> Option<i64> {
    let context = ax_usage::session_context(calls);
    (context.calls > 0).then_some(context.total_tokens)
}

/// The working-context sessions of this project, with their memories and activity.
/// How many sessions of a project the list considers (notes and activity each).
const SESSIONS_SCAN_MAX: usize = 1000;

/// One session of the list: its notes when it has any, and when it was last active.
struct MergedSession<'a> {
    id: String,
    stored: Option<&'a ax_usage::StoredWorkingContext>,
    last_ms: i64,
    events: i64,
}

/// Sessions with notes and sessions with activity, once each, most recently active first.
fn merge_sessions<'a>(
    stored: &'a [ax_usage::StoredWorkingContext],
    active: &[ax_usage::ProjectSessionActivity],
) -> Vec<MergedSession<'a>> {
    let mut merged: Vec<MergedSession<'a>> = stored
        .iter()
        .map(|row| MergedSession {
            id: row.chat.clone(),
            stored: Some(row),
            last_ms: seconds_to_ms(row.updated_at),
            events: 0,
        })
        .collect();
    for a in active {
        if let Some(found) = merged.iter_mut().find(|m| m.id == a.session_id) {
            found.last_ms = found.last_ms.max(a.last_at_ms);
            found.events = a.events;
        } else {
            merged.push(MergedSession {
                id: a.session_id.clone(),
                stored: None,
                last_ms: a.last_at_ms,
                events: a.events,
            });
        }
    }
    merged.sort_by(|a, b| b.last_ms.cmp(&a.last_ms).then_with(|| a.id.cmp(&b.id)));
    merged
}

async fn sessions_tool(ax: &mut Ax, params: Value) -> Result<Value, String> {
    let action = params
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("list");
    let root = ax.project_root().to_path_buf();
    let pool = ax.db_pool();
    match action {
        "list" => {
            let (limit, offset) = page_params(&params)?;
            // A session shows up when it wrote notes (working context) or when it
            // was active in this project at all; newest activity first.
            let (stored, _) =
                ax_usage::list_project_working_contexts(&root, SESSIONS_SCAN_MAX, 0).await?;
            let active = ax_usage::project_session_activity(&root, SESSIONS_SCAN_MAX).await?;
            // The asking connection itself (ax-admin, say) is not an agent session,
            // unless it wrote notes; it would always be the most recent one.
            let own = params.get(CHAT_ARG).and_then(Value::as_str);
            let merged: Vec<MergedSession> = merge_sessions(&stored, &active)
                .into_iter()
                .filter(|m| m.stored.is_some() || Some(m.id.as_str()) != own)
                .collect();
            let total = merged.len();
            let day_ago = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0)
                - 86_400_000;
            let active_today = merged.iter().filter(|m| m.last_ms > day_ago).count();
            let page: Vec<&MergedSession> = merged.iter().skip(offset).take(limit).collect();
            let mut sessions = Vec::with_capacity(page.len());
            let mut text = if page.is_empty() {
                format!("No sessions on this page ({total} in this project).")
            } else {
                format!(
                    "Sessions {}-{} of {total}, most recently active first. Open one with action get.\n",
                    offset + 1,
                    offset + page.len()
                )
            };
            let empty = ax_usage::WorkingContext::default();
            // Memories per session in one pass: counting per row scans the vault once per session.
            let memory_counts: std::collections::HashMap<String, i64> = sqlx::query_as::<_, (String, i64)>(
                "SELECT session_id, COUNT(*) FROM memories WHERE session_id <> '' GROUP BY session_id",
            )
            .fetch_all(pool)
            .await
            .map_err(|e| e.to_string())?
            .into_iter()
            .collect();
            // One store connection for the whole page: opening it per row runs the schema each time.
            let page_ids: Vec<String> = page.iter().map(|entry| entry.id.clone()).collect();
            let mut activities = ax_usage::session_activity_many(&root, &page_ids).await?;
            let call_lists = ax_usage::session_calls_many(&page_ids).await?;
            for entry in page {
                let ctx = entry.stored.map(|row| &row.context).unwrap_or(&empty);
                let memories = memory_counts.get(&entry.id).copied().unwrap_or(0);
                let mut item = json!({
                    "id": entry.id,
                    "objective": ctx.objective,
                    "updatedAt": entry.last_ms,
                    "notes": entry.stored.is_some(),
                    "counts": {
                        "facts": ctx.facts.len(),
                        "decisions": ctx.decisions.len(),
                        "openQuestions": ctx.open_questions.len(),
                        "files": ctx.files.len(),
                        "symbols": ctx.symbols.len(),
                    },
                    "memories": memories,
                });
                let activity = activities.remove(&entry.id).unwrap_or_default();
                if let Some(agent) = &activity.agent {
                    item["agent"] = json!(agent);
                }
                if let Some(model) = &activity.model {
                    item["model"] = json!(model);
                }
                let calls = activity.events.max(entry.events);
                if calls > 0 {
                    item["calls"] = json!(calls);
                }
                let last = activity.last_event_ms.unwrap_or(0).max(entry.last_ms);
                if last > 0 {
                    item["lastActivityAt"] = json!(last);
                }
                let index_rows = call_lists.get(&entry.id).map_or(&[][..], Vec::as_slice);
                let turn_count = ax_usage::group_session_calls(index_rows).len();
                if turn_count > 0 {
                    item["turns"] = json!(turn_count);
                }
                if let Some(tokens) = list_context_tokens(index_rows) {
                    item["contextTokens"] = json!(tokens);
                }
                let objective = if ctx.objective.is_empty() {
                    "(no objective)"
                } else {
                    ctx.objective.as_str()
                };
                text.push_str(&format!(
                    "- {} {objective} ({} decisions, {} open questions, {memories} memories)\n",
                    entry.id,
                    ctx.decisions.len(),
                    ctx.open_questions.len()
                ));
                sessions.push(item);
            }
            Ok(
                json!({ "text": text, "total": total, "activeToday": active_today, "sessions": sessions }),
            )
        }
        "get" => {
            let id = params
                .get("id")
                .and_then(Value::as_str)
                .ok_or("id is required")?;
            let id = session_id_checked(id)?.to_string();
            let row = ax_usage::project_working_context(&root, &id).await?;
            // A session without notes still belongs here when it was active in this project.
            let last_active = ax_usage::project_session_activity(&root, SESSIONS_SCAN_MAX)
                .await?
                .into_iter()
                .find(|a| a.session_id == id)
                .map(|a| a.last_at_ms);
            let (rows, _) = ax_memory::list_filtered(
                pool,
                &ax_memory::MemoryListFilter {
                    session: Some(id.clone()),
                    ..Default::default()
                },
                MANAGE_MAX_LIMIT as usize,
                0,
            )
            .await
            .map_err(|e| e.to_string())?;
            // A session that only left memories still belongs here: the Vault links to it.
            if row.is_none() && last_active.is_none() && rows.is_empty() {
                return Err(format!("session not found in this project: {id}"));
            }
            let empty = ax_usage::WorkingContext::default();
            let ctx = row.as_ref().map(|r| &r.context).unwrap_or(&empty);
            let newest_memory = rows
                .iter()
                .map(|m| seconds_to_ms(m.updated_at.max(m.created_at)))
                .max()
                .unwrap_or(0);
            let updated = row
                .as_ref()
                .map(|r| seconds_to_ms(r.updated_at))
                .unwrap_or(0)
                .max(last_active.unwrap_or(0))
                .max(newest_memory);
            let mut session = json!({
                "id": id,
                "objective": ctx.objective,
                "facts": ctx.facts,
                "files": ctx.files,
                "symbols": ctx.symbols,
                "decisions": ctx.decisions,
                "openQuestions": ctx.open_questions,
                "updatedAt": updated,
                "notes": row.is_some(),
            });
            let activity = ax_usage::session_activity(&root, &id).await?;
            if let Some(agent) = &activity.agent {
                session["agent"] = json!(agent);
            }
            if let Some(model) = &activity.model {
                session["model"] = json!(model);
            }
            let memories = memory_rows_with_sessions(pool, &rows).await?;
            let events = ax_usage::list_activity(&root, None, Some(&id), 50).await?;
            let calls: Vec<Value> = events
                .iter()
                .map(|event| {
                    let mut call = json!({
                        "tool": event.operation,
                        "at": event.timestamp_ms,
                        "ok": event.status == ax_usage::ActivityStatus::Success,
                    });
                    if let Some(ms) = event.duration_ms {
                        call["durationMs"] = json!(ms);
                    }
                    call
                })
                .collect();
            let mut text = format!(
                "Session {id}\nObjective: {}\n",
                if ctx.objective.is_empty() {
                    "(none)"
                } else {
                    ctx.objective.as_str()
                }
            );
            for (label, items) in [
                ("Decisions", &ctx.decisions),
                ("Open questions", &ctx.open_questions),
                ("Facts", &ctx.facts),
                ("Files", &ctx.files),
                ("Symbols", &ctx.symbols),
            ] {
                if !items.is_empty() {
                    text.push_str(&format!("{label}:\n"));
                    for item in items {
                        text.push_str(&format!("- {item}\n"));
                    }
                }
            }
            let index_rows = ax_usage::session_calls(&id).await?;
            let all_turns = ax_usage::group_session_calls(&index_rows);
            let context = ax_usage::session_context(&index_rows);
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            let turns = session_turns_json(&all_turns, &rows, now_ms);
            if !all_turns.is_empty() {
                session["turnCount"] = json!(all_turns.len());
            }
            text.push_str(&format!(
                "{} memories, {} recent activity events, {} turns.\n",
                rows.len(),
                calls.len(),
                all_turns.len()
            ));
            text.push_str(&session_context_line(&context));
            Ok(json!({
                "text": text,
                "session": session,
                "memories": memories,
                "calls": calls,
                "turns": turns,
                "context": session_context_json(&context),
            }))
        }
        "context" => {
            let id = params
                .get("id")
                .and_then(Value::as_str)
                .ok_or("id is required")?;
            let id = session_id_checked(id)?.to_string();
            let until = match params.get("until") {
                None | Some(Value::Null) => None,
                Some(v) => Some(v.as_i64().ok_or("until must be a time in Unix milliseconds")?),
            };
            // Only a session of this project: one with notes, activity or calls in its call log here.
            let project = root.display().to_string();
            let known = ax_usage::project_working_context(&root, &id).await?.is_some()
                || ax_usage::project_session_activity(&root, SESSIONS_SCAN_MAX)
                    .await?
                    .iter()
                    .any(|a| a.session_id == id)
                || !ax_usage::recent_mcp_calls(&project, Some(1), None, None, Some(id.as_str()))
                    .await?
                    .is_empty();
            if !known {
                return Err(format!("no session {id} in this project"));
            }
            let calls = ax_usage::session_calls(&id).await?;
            Ok(session_context_until_json(&calls, until))
        }
        other => Err(format!("unknown action {other}: use list, get or context")),
    }
}

/// Largest file ax_guard and ax_diagnostics read to check content rules.
const GUARD_READ_LIMIT: u64 = 2 * 1024 * 1024;

/// Reads a file for content rules only when `path_str` names a regular file
/// inside the project (relative, or absolute under the project root) that
/// does not leave it through `..` or a symbolic link and is at most
/// [`GUARD_READ_LIMIT`] bytes. Anything else is checked by path alone.
async fn guard_file_content(root: &Path, path_str: &str) -> Option<Vec<u8>> {
    let root = root.to_path_buf();
    let path_str = path_str.to_string();
    tokio::task::spawn_blocking(move || read_guarded_project_file(&root, &path_str))
        .await
        .ok()
        .flatten()
}

fn read_guarded_project_file(root: &Path, path_str: &str) -> Option<Vec<u8>> {
    let candidate = Path::new(path_str);
    let rel = if candidate.is_absolute() {
        let real_root = root.canonicalize().ok();
        candidate
            .strip_prefix(root)
            .ok()
            .or_else(|| {
                real_root
                    .as_deref()
                    .and_then(|r| candidate.strip_prefix(r).ok())
            })?
            .to_str()?
            .to_string()
    } else {
        path_str.to_string()
    };
    let full = ax_utils::contained_join(root, &rel).ok()?;
    let meta = std::fs::metadata(&full).ok()?;
    if !meta.is_file() || meta.len() > GUARD_READ_LIMIT {
        return None;
    }
    ax_utils::read_bounded(&full, GUARD_READ_LIMIT).ok()
}

/// The guarded path relative to the project root, with `/` separators, so
/// `when:file:` globs match an absolute path the same way as a relative one.
/// A path outside the root is returned as given.
fn guard_relative_path(root: &std::path::Path, path: &std::path::Path) -> String {
    let to_slash = |p: &std::path::Path| p.to_string_lossy().replace('\\', "/");
    if let Ok(rel) = path.strip_prefix(root) {
        return to_slash(rel);
    }
    if let (Ok(real_root), Ok(real_path)) = (root.canonicalize(), path.canonicalize()) {
        if let Ok(rel) = real_path.strip_prefix(&real_root) {
            return to_slash(rel);
        }
    }
    to_slash(path)
}

async fn guard(ax: &mut Ax, params: Value) -> Result<Value, String> {
    let paths = guard_paths_from_params(&params)?;
    let op = guard_op_from_params(&params);
    if paths.len() == 1 {
        let path_str = &paths[0];
        let path = ax.project_root().join(path_str);
        let content = match guard_content_from_params(&params) {
            Some(content) => Some(content),
            None => guard_file_content(ax.project_root(), path_str).await,
        };
        let result = ax
            .guard_operation(&path, op, content.as_deref())
            .await
            .map_err(|e| e.to_string())?;
        let mut value = serde_json::to_value(&result).map_err(|e| e.to_string())?;
        let rel_path = guard_relative_path(ax.project_root(), &path);
        if let Ok((memories, _)) = ax_memory::list(ax.db_pool(), 200, 0).await {
            let hits: Vec<_> = memories
                .into_iter()
                .filter(|m| !ax_memory::prospective_tags_for_path(&m.tags, &rel_path).is_empty())
                .take(2)
                .map(|m| json!({ "id": m.id, "title": m.title, "kind": m.kind }))
                .collect();
            if let Some(obj) = value.as_object_mut() {
                obj.insert("memories".into(), json!(hits));
            }
        }
        return Ok(value);
    }
    let mut all_allowed = true;
    let mut violations = Vec::new();
    let mut results = Vec::new();
    for path_str in &paths {
        let path = ax.project_root().join(path_str);
        let content = match guard_content_from_params(&params) {
            Some(content) => Some(content),
            None => guard_file_content(ax.project_root(), path_str).await,
        };
        let result = ax
            .guard_operation(&path, op, content.as_deref())
            .await
            .map_err(|e| e.to_string())?;
        if !result.allowed {
            all_allowed = false;
        }
        for v in &result.violations {
            violations.push(json!({
                "path": path_str,
                "ruleId": v.rule_id,
                "message": v.message,
            }));
        }
        results.push(json!({
            "path": path_str,
            "allowed": result.allowed,
            "violations": result.violations,
        }));
    }
    Ok(json!({
        "allowed": all_allowed,
        "violations": violations,
        "results": results,
    }))
}

/// Diagnostics bridge — the agent gathers LSP/linter/compiler diagnostics from its
/// own host (Cursor's Problems panel, `tsc`, `ruff`, …) and feeds them in here.
/// ax has no way to read editor/IDE state itself, so this tool exists to receive
/// that state and correlate it with graph data ax *does* own: which CRITICAL-guarded
/// paths are affected, and which tests the graph says are impacted by those files.
async fn diagnostics(ax: &mut Ax, params: Value) -> Result<Value, String> {
    let entries = diagnostics_from_params(&params);
    if entries.is_empty() {
        return Ok(json!({
            "text": "No diagnostics provided — pass diagnostics: [{ path, line?, severity?, message, source? }].",
            "files": [],
        }));
    }

    let mut by_path: std::collections::BTreeMap<String, Vec<&DiagnosticEntry>> =
        std::collections::BTreeMap::new();
    for d in &entries {
        by_path.entry(d.path.clone()).or_default().push(d);
    }

    let error_count = entries.iter().filter(|d| d.severity == "error").count();
    let warning_count = entries.iter().filter(|d| d.severity == "warning").count();

    let paths: Vec<String> = by_path.keys().cloned().collect();
    let affected = ax.get_affected_files(&paths).await.unwrap_or_default();

    let mut guarded_paths = Vec::new();
    for path_str in &paths {
        let abs = ax.project_root().join(path_str);
        let content = guard_file_content(ax.project_root(), path_str).await;
        if let Ok(result) = ax
            .guard_operation(&abs, GuardOp::Write, content.as_deref())
            .await
        {
            if !result.allowed {
                guarded_paths.push(json!({
                    "path": path_str,
                    "violations": result.violations,
                }));
            }
        }
    }

    let mut lines = vec![format!(
        "# Diagnostics: {} error(s), {} warning(s) across {} file(s)",
        error_count,
        warning_count,
        by_path.len()
    )];
    for (path, ds) in &by_path {
        lines.push(format!("\n## {path}"));
        for d in ds.iter() {
            let loc = match d.line {
                Some(l) => format!(":{l}"),
                None => String::new(),
            };
            let src = d
                .source
                .as_ref()
                .map(|s| format!(" ({s})"))
                .unwrap_or_default();
            lines.push(format!("- [{}]{loc} {}{src}", d.severity, d.message));
        }
    }
    if !guarded_paths.is_empty() {
        lines.push("\n## CRITICAL policy overlap".to_string());
        lines.push("These diagnostic files are also guarded by CRITICAL rules — check ax_guard before writing a fix:".to_string());
        for g in &guarded_paths {
            lines.push(format!("- {}", g["path"]));
        }
    }
    if !affected.is_empty() {
        lines.push("\n## Affected tests (run after fixing)".to_string());
        for t in &affected {
            lines.push(format!("- {t}"));
        }
    }

    let mut lessons = Vec::new();
    let error_text: String = entries
        .iter()
        .filter(|d| d.severity == "error")
        .map(|d| d.message.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    if !error_text.trim().is_empty() {
        if let Ok(hits) = ax_memory::recall_filtered(
            ax.db_pool(),
            &error_text,
            3,
            &ax_memory::MemoryFilter {
                kind: Some("lesson".into()),
                ..Default::default()
            },
        )
        .await
        {
            if !hits.is_empty() {
                lines.push("\n## Seen before (lessons)".to_string());
                for hit in &hits {
                    lines.push(format!("- {} — {}", hit.memory.id, hit.memory.title));
                    lessons.push(json!({
                        "id": hit.memory.id,
                        "title": hit.memory.title,
                        "score": hit.score,
                    }));
                }
            }
        }
    }

    Ok(json!({
        "text": lines.join("\n"),
        "errorCount": error_count,
        "warningCount": warning_count,
        "files": paths,
        "guardedPaths": guarded_paths,
        "affectedTests": affected,
        "lessons": lessons,
    }))
}

struct DiagnosticEntry {
    path: String,
    line: Option<u64>,
    severity: String,
    message: String,
    source: Option<String>,
}

fn diagnostics_from_params(params: &Value) -> Vec<DiagnosticEntry> {
    params
        .get("diagnostics")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|d| {
                    let path = d
                        .get("path")
                        .or_else(|| d.get("file"))
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())?
                        .to_string();
                    let message = d
                        .get("message")
                        .and_then(|v| v.as_str())
                        .unwrap_or("(no message)")
                        .to_string();
                    let severity = d
                        .get("severity")
                        .and_then(|v| v.as_str())
                        .unwrap_or("error")
                        .to_ascii_lowercase();
                    let line = d.get("line").and_then(|v| v.as_u64());
                    let source = d.get("source").and_then(|v| v.as_str()).map(String::from);
                    Some(DiagnosticEntry {
                        path,
                        line,
                        severity,
                        message,
                        source,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Accept `path`, `file`/`filepath`, or a non-empty `paths` array (common agent mistakes).
fn guard_paths_from_params(params: &Value) -> Result<Vec<String>, String> {
    if let Some(p) = params
        .get("path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Ok(vec![p.to_string()]);
    }
    for key in ["file", "filepath", "filePath"] {
        if let Some(p) = params
            .get(key)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Ok(vec![p.to_string()]);
        }
    }
    if let Some(arr) = params.get("paths").and_then(|v| v.as_array()) {
        let paths: Vec<String> = arr
            .iter()
            .filter_map(|x| x.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
        if !paths.is_empty() {
            return Ok(paths);
        }
    }
    Err("path required".into())
}

fn guard_op_from_params(params: &Value) -> GuardOp {
    let op = params
        .get("operation")
        .or_else(|| params.get("action"))
        .and_then(|v| v.as_str())
        .unwrap_or("write")
        .trim()
        .to_ascii_lowercase();
    match op.as_str() {
        "delete" | "unlink" | "remove" => GuardOp::Delete,
        _ => GuardOp::Write, // write / edit / create / update / …
    }
}

fn guard_content_from_params(params: &Value) -> Option<Vec<u8>> {
    if let Some(b64) = params.get("contentBase64").and_then(|v| v.as_str()) {
        return base64_decode(b64);
    }
    params
        .get("content")
        .and_then(|v| v.as_str())
        .map(|s| s.as_bytes().to_vec())
}

fn base64_decode(input: &str) -> Option<Vec<u8>> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(input.trim())
        .ok()
}

fn string_array(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(|x| x.as_str().map(String::from))
            .collect(),
        Some(Value::String(s)) => vec![s.clone()],
        _ => vec![],
    }
}

fn memory_filter_from_params(params: &Value) -> ax_memory::MemoryFilter {
    let text = |key: &str| {
        params
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    };
    ax_memory::MemoryFilter {
        // `session` is the caller's own chat id on every ax call (remotely the server
        // sets it), never a filter: reading it here limited recall to memories stored
        // in the current chat. The session filter has its own name.
        session: text("fromSession"),
        turn: text("turn"),
        keyword: text("keyword"),
        trigger: text("trigger"),
        file: text("file"),
        symbol: text("symbol"),
        kind: text("kind"),
        since: params.get("since").and_then(Value::as_i64),
        until: params
            .get("as_of")
            .and_then(Value::as_i64)
            .or_else(|| params.get("until").and_then(Value::as_i64)),
    }
}

/// One compact line for a node: `qualifiedName — file:start-end (Kind)`.
fn node_line(n: &Node) -> String {
    format!(
        "- {} — {}:{}-{} ({:?})",
        n.qualified_name, n.file_path, n.start_line, n.end_line, n.kind
    )
}

/// Compact node list — far cheaper than serializing full `Node` JSON per hit.
fn format_nodes_text(header: &str, nodes: &[Node]) -> String {
    if nodes.is_empty() {
        return format!("{header}\n(none)");
    }
    let mut out = format!("{header} ({})\n", nodes.len());
    for n in nodes {
        out.push_str(&node_line(n));
        out.push('\n');
    }
    out
}

/// Compact search-result list (node + relevance score).
fn format_search_results_text(header: &str, results: &[SearchResult]) -> String {
    if results.is_empty() {
        return format!("{header}\n(no matches)");
    }
    let mut out = format!("{header} ({})\n", results.len());
    for r in results {
        let n = &r.node;
        out.push_str(&format!(
            "- {} — {}:{}-{} ({:?}) [score {:.2}]\n",
            n.qualified_name, n.file_path, n.start_line, n.end_line, n.kind, r.score
        ));
    }
    out
}

/// Compact impact summary: counts plus a stable (path-sorted) node list.
fn format_subgraph_text(sym: &str, sg: &Subgraph) -> String {
    let mut out = format!(
        "Impact radius for '{sym}': {} node(s), {} edge(s)\n",
        sg.nodes.len(),
        sg.edges.len()
    );
    let mut nodes: Vec<&Node> = sg.nodes.values().collect();
    nodes.sort_by(|a, b| {
        a.file_path
            .cmp(&b.file_path)
            .then(a.start_line.cmp(&b.start_line))
    });
    for n in nodes {
        out.push_str(&node_line(n));
        out.push('\n');
    }
    out
}

pub(crate) fn explore_tool() -> Value {
    json!({
        "name": "ax_explore",
        "description": "Semantic search + graph traversal with numbered source and call spine",
        "inputSchema": {
            "type": "object",
            "properties": {
                "query": { "type": "string" },
                "limit": { "type": "number" },
                "depth": { "type": "number" },
                "includeCode": { "type": "boolean" },
                "maxLinesPerSnippet": { "type": "number" },
                "maxSourceChars": { "type": "number" }
            },
            "required": ["query"]
        }
    })
}

fn preflight_tool() -> Value {
    json!({
        "name": "ax_preflight",
        "description": "MANDATORY first tool call each turn — never skip. Returns matched rules, skills, memories, and inject block. Detects durable directives (je moet/altijd/nooit/always/never/must/@rule): sets directiveDetected=true and returns a ready captureProposal (rule + interview questions) — ask the questions, then ax_policy_capture(action=save) after the user confirms. Works even with no existing policy. Pass the full user prompt.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "prompt": { "type": "string" },
                "files": {
                    "anyOf": [
                        { "type": "array", "items": { "type": "string" } },
                        { "type": "string" }
                    ]
                },
                "projectPath": {
                    "type": "string",
                    "description": "Optional project root when cwd differs from the MCP --path index (monorepos). Resolves to the nearest ax root."
                },
                "known_context": {
                    "type": "string",
                    "description": "The <ax_working_context> hash you already have; when it is still current, preflight sends one unchanged line instead of the notes"
                },
                "contextMode": {
                    "type": "string",
                    "enum": ["auto", "off", "compact", "expanded"],
                    "description": "Opt in to deterministic source retrieval during preflight; no model is called"
                }
            }
        }
    })
}

fn rules_tool() -> Value {
    json!({
        "name": "ax_rules",
        "description": "List or match policy rules",
        "inputSchema": {
            "type": "object",
            "properties": {
                "prompt": { "type": "string" },
                "files": { "type": "array", "items": { "type": "string" } }
            }
        }
    })
}

fn capture_tool() -> Value {
    json!({
        "name": "ax_policy_capture",
        "description": "Propose or save a policy rule from directive language in the user prompt (je moet, always, never, @rule). Propose returns interview questions (level, triggers, globs, alwaysApply, priority). Ask user each question; save only after yes — persisted to ax.db in database mode.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "prompt": { "type": "string", "description": "The user prompt (propose)" },
                "files": { "type": "array", "items": { "type": "string" } },
                "action": { "type": "string", "enum": ["propose", "save"], "description": "propose (default) needs prompt; save needs rule" },
                "rule": {
                    "type": "object",
                    "properties": {
                        "frontmatter": { "type": "object" },
                        "body": { "type": "string" }
                    }
                }
            }
        }
    })
}

fn skill_tool() -> Value {
    json!({
        "name": "ax_skill",
        "description": "Load a named skill workflow by name. Without name: list every skill (metadata, no bodies).",
        "inputSchema": {
            "type": "object",
            "properties": { "name": { "type": "string", "description": "Skill to load; omit to list all skills" } }
        }
    })
}

fn guard_tool() -> Value {
    json!({
        "name": "ax_guard",
        "description": "Pre-write guard for CRITICAL policy rules. Prefer path+operation; also accepts paths[] and action=edit|write|delete. Checks built-in encoding/secrets rules, plus any CRITICAL rule whose body contains a `guard: forbid-path: \"<glob>\"`, `guard: forbid-content: \"<substring or /regex/>\"` (scoped by that rule's globs when it has any), `guard: require-content: \"<substring or /regex/>\"` (scoped by that rule's globs), or `guard: require-skill: \"<name>\"` (skill must exist, be approved, and have alwaysApply) directive line.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "Relative file path (preferred)" },
                "paths": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Alternate to path — guard each path"
                },
                "file": { "type": "string", "description": "Alias for path" },
                "operation": { "type": "string", "enum": ["write", "delete"] },
                "action": {
                    "type": "string",
                    "description": "Alias for operation (edit/write → write, delete → delete)"
                },
                "content": { "type": "string", "description": "Proposed file content for new files (UTF-8 check)" },
                "contentBase64": { "type": "string", "description": "Base64-encoded proposed content" }
            },
            "description": "Pass path, paths or file."
        }
    })
}

fn advertise_fresh(tools: &mut [Value]) {
    for tool in tools.iter_mut() {
        let preflight = tool["name"] == "ax_preflight";
        if let Some(props) = tool["inputSchema"]["properties"].as_object_mut() {
            props.insert(
                "projectPath".into(),
                json!({"type":"string", "description":"Must match this server's project"}),
            );
            if preflight {
                props.insert("context_epoch".into(), json!({"type":"string", "description":"Change after compaction; echo session.contextEpoch"}));
                props.insert("context_reset".into(), json!({"type":"boolean", "description":"Resend required policy and notes after context loss"}));
                props.insert(
                    "window_id".into(),
                    json!({"type":"string", "description":"IDE window binding for session hooks"}),
                );
            }
        }
        let cacheable = tool["name"].as_str().is_some_and(ax_usage::reuse_cacheable);
        if let (true, Some(props)) = (cacheable, tool["inputSchema"]["properties"].as_object_mut())
        {
            props.insert(
                "fresh".to_string(),
                json!({ "type": "boolean", "description": "Skip the per-conversation cache and rerun the query" }),
            );
        }
        let name = tool["name"].as_str().unwrap_or_default();
        let chat_state = cacheable || matches!(name, "ax_preflight" | "ax_session" | "ax_durable");
        if let (true, Some(props)) = (
            chat_state,
            tool["inputSchema"]["properties"].as_object_mut(),
        ) {
            props.insert(
                "session".to_string(),
                json!({ "type": "string", "description": "The session id preflight printed in <ax_chat>; keeps this chat's cache and notes" }),
            );
        }
    }
}

fn extra_tools() -> Vec<Value> {
    vec![
        json!({
            "name": "ax_node",
            "description": "Open a symbol from the index: full numbered source (up to 400 lines) plus direct callers and callees for the best matches. Use this instead of Read for a function, class, or method.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Symbol name or qualified name" },
                    "limit": { "type": "number", "description": "Max matches (default 3, maximum 50)" },
                    "maxLinesPerSnippet": { "type": "number", "description": "Source lines per match (default 400, maximum 2000)" },
                    "mode": { "type": "string", "enum": ["signature"], "description": "signature: path, lines, and declaration only" },
                    "maxSourceChars": { "type": "number", "description": "Source chars per match (default 24000, maximum 200000)" }
                },
                "required": ["name"]
            }
        }),
        json!({ "name": "ax_search", "description": "FTS symbol search", "inputSchema": { "type": "object", "properties": { "query": { "type": "string" }, "limit": { "type": "number", "description": "Max results (default 20, maximum 100)" } }, "required": ["query"] } }),
        json!({ "name": "ax_status", "description": "Index stats and staleness", "inputSchema": { "type": "object", "properties": {} } }),
        json!({
            "name": "ax_budget",
            "description": "Local budget decision (allow, warn, or deny) with the stored settings and month-to-date spend. Does not block a provider API call. deny is advice for an integration that asked. action=set stores the monthly budget in the project's ax.json.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["check", "set"], "description": "check (default) reads the decision; set changes the project's budget" },
                    "monthly": { "type": "number", "description": "set: monthly budget, a positive amount in the budget currency" },
                    "currency": { "type": "string", "enum": ["USD", "EUR"], "description": "set: budget currency" },
                    "usdPerEur": { "type": "number", "description": "set: USD per 1 EUR; needed before a EUR budget is compared with spend" },
                    "workingDays": { "type": "number", "description": "set: working days per month (1 to 23)" },
                    "enabled": { "type": "boolean", "description": "set: false switches the budget check off; saving switches it on otherwise" }
                }
            }
        }),
        json!({
            "name": "ax_settings",
            "description": "Read or change the project settings an admin manages: MCP output, context budget, timezone, review comment language, and the ship target branch, test runner, index scope and PR provider, the Command Center dashboard port, policy sync, review and default storage, and (read-only) the git repositories it found and the rules folder name. get returns every value with its schema. set changes only the keys in values and writes nothing when one value is invalid.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["get", "set"], "description": "Default get" },
                    "values": { "type": "object", "description": "For set: setting key to new value, for example {\"ship.target_branch\": \"main\"}" }
                }
            }
        }),
        json!({
            "name": "ax_logs",
            "description": "Read-only MCP call log of this project, newest first: time, tool, transport, outcome, duration, response size and the session (chat) the call belongs to. Contains no arguments or result bodies.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "limit": { "type": "number", "description": "Rows per page (default 100, maximum 500)" },
                    "before": { "type": "number", "description": "Continue after an earlier page: pass its nextBefore" },
                    "tool": { "type": "string", "description": "Only calls of this tool, for example ax_explore" },
                    "fromSession": { "type": "string", "description": "Only calls of this session: an id from ax_sessions or a row's sessionId" }
                }
            }
        }),
        json!({
            "name": "ax_policy_manage",
            "description": "Manage this project's own rules, skills and agents: get one (frontmatter + body), save (create or replace), set_enabled, or delete. Project scope only: other scopes, rootId and external sources are refused. The change is visible to the next ax_rules, ax_skill, ax_agents and ax_preflight. For kind agent: an enabled agent is also written to .claude/agents/<name>.md when that file is absent or was written by Ax, and import (id) takes over a file found there.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["get", "save", "set_enabled", "delete", "import"] },
                    "kind": { "type": "string", "enum": ["rule", "skill", "agent"] },
                    "id": { "type": "string", "description": "Rule id, skill name or agent name (get, set_enabled, delete, import)" },
                    "enabled": { "type": "boolean", "description": "New state (set_enabled)" },
                    "item": {
                        "type": "object",
                        "description": "save: frontmatter (rule: id, level, ...; skill: name, description, ...; agent: name, description, tools, model, maxTurns, ...) and body. scope must be project or absent.",
                        "properties": {
                            "frontmatter": { "type": "object" },
                            "body": { "type": "string" }
                        },
                        "required": ["frontmatter", "body"]
                    }
                },
                "required": ["action", "kind"]
            }
        }),
        json!({
            "name": "ax_seeding",
            "description": "Which optional bundled skills and rules this project uses. ax works without any of them. list (default): every bundled item with its state (enabled, disabled, available), modified/missing/conflict flags, dependencies and the profile. plan: what a request would change, without changing anything. apply: carry the request out (writes or removes files, re-indexes; a file the user changed is moved to .ax/policy-inactive/, never deleted). export: the selection as JSON. import: plan (dryRun) or apply an exported selection. A request is a profile (clean, recommended, full, custom, existing) or select (exact ids), then enable/disable ids, enableAll/disableAll (rule, skill or all), withDeps, cascade.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["list", "plan", "apply", "export", "import"] },
                    "scope": { "type": "string", "enum": ["project", "machine"], "description": "project (default) or this machine's ~/.ax" },
                    "kind": { "type": "string", "enum": ["rule", "skill"], "description": "list: only this kind; plan/apply: how bare ids resolve" },
                    "profile": { "type": "string", "enum": ["clean", "recommended", "full", "custom", "existing"] },
                    "select": { "type": "array", "items": { "type": "string" }, "description": "Exactly these ids enabled (rule:<id>, skill:<name> or a bare id)" },
                    "enable": { "type": "array", "items": { "type": "string" } },
                    "disable": { "type": "array", "items": { "type": "string" } },
                    "enableAll": { "type": "string", "enum": ["rule", "skill", "all"] },
                    "disableAll": { "type": "string", "enum": ["rule", "skill", "all"] },
                    "withDeps": { "type": "boolean", "description": "Enable what newly enabled items need" },
                    "cascade": { "type": "boolean", "description": "Switch off what needs an item that is switched off" },
                    "selection": { "type": "object", "description": "import: an object written by export" },
                    "dryRun": { "type": "boolean", "description": "import: plan only" }
                }
            }
        }),
        json!({
            "name": "ax_agents",
            "description": "Agent definitions of this project (policy, next to rules and skills). Without name: every agent (name, description, model, tools, enabled, and whether .claude/agents/<name>.md is written, absent or in conflict) and the files in .claude/agents that Ax does not manage. With name: that agent with its body. Read-only; change agents with ax_policy_manage kind=agent.",
            "inputSchema": {
                "type": "object",
                "properties": { "name": { "type": "string", "description": "Agent to load; omit to list all agents" } }
            }
        }),
        json!({
            "name": "ax_memory_manage",
            "description": "Browse and maintain this project's memories. list: newest first with a one-line summary (no bodies), filtered by kind, text (title, body or tags), fromSession and enabled. get: one memory with its body. update (title, body, tags, kind), set_enabled and forget change it; forget removes it for good. The change shows in the next ax_recall.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["list", "get", "update", "set_enabled", "forget"] },
                    "id": { "type": "string", "description": "Memory id (get, update, set_enabled, forget)" },
                    "limit": { "type": "number", "description": "list: rows per page (default 50, maximum 100)" },
                    "offset": { "type": "number", "description": "list: rows to skip" },
                    "kind": { "type": "string", "description": "list: only this kind; update: the new kind" },
                    "text": { "type": "string", "description": "list: case-insensitive text in the title, body or tags" },
                    "fromSession": { "type": "string", "description": "list: only memories stored in this session" },
                    "enabled": { "type": "boolean", "description": "list: only on (true) or off (false) memories; set_enabled: the new state" },
                    "title": { "type": "string", "description": "update: new title" },
                    "body": { "type": "string", "description": "update: new body" },
                    "tags": { "type": "array", "items": { "type": "string" }, "description": "update: new tags (replace the old ones)" }
                },
                "required": ["action"]
            }
        }),
        json!({
            "name": "ax_sessions",
            "description": "The agents' sessions in this project: list (newest first: objective, last update, note counts, memories, agent and activity when known), get one session's working context with its memories and recent activity, or context: the tokens ax put into one session's context, by part and tool, up to a moment (until). Only sessions of this project are shown.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["list", "get", "context"], "description": "Default list" },
                    "id": { "type": "string", "description": "get, context: the session id" },
                    "until": { "type": "number", "description": "context: count only calls up to this time (Unix milliseconds), for example a call's time from ax_logs" },
                    "limit": { "type": "number", "description": "list: rows per page (default 50, maximum 100)" },
                    "offset": { "type": "number", "description": "list: rows to skip" }
                }
            }
        }),
        json!({
            "name": "ax_specs",
            "description": "The specs and plans registered in this project: list them, read one spec's revisions (get) or a plan's revisions (plan), save an edited body as a new draft revision (save, needs basedOn), approve a revision as a person (approve), or register the finished plans in this project's own agent plan folders (import). Approval is the human agreement agents build against.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["list", "get", "plan", "save", "approve", "import"], "description": "Default list" },
                    "id": { "type": "string", "description": "get, save, approve: the spec id; plan: the plan id" },
                    "basedOn": { "type": "integer", "description": "save: the version the edit starts from" },
                    "body": { "type": "string", "description": "save: the full new Markdown body" },
                    "version": { "type": "integer", "description": "approve: the revision to approve" }
                }
            }
        }),
        json!({
            "name": "ax_index",
            "description": "Re-index the project. Default is incremental sync (same as ax_sync). Pass force=true to clear and full-index.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "force": { "type": "boolean", "description": "When true, clear the index and rebuild from scratch" }
                }
            }
        }),
        json!({
            "name": "ax_sync",
            "description": "Incremental index sync (changed files only). Prefer this after local edits; use ax_index with force=true for a full rebuild.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "ax_lsp",
            "description": "Language server bridge: action=status lists discovered LSP servers; action=enrich resolves Exact edges via language servers (same as ax lsp enrich).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["status", "enrich"], "description": "Default status" },
                    "limit": { "type": "number", "description": "Max unresolved refs to enrich (enrich only, default 200)" }
                }
            }
        }),
        json!({
            "name": "ax_ship",
            "description": "Run the quality-gate pipeline (same as ax ship --evaluate / --ci). Returns the ShipReport JSON. For mode=ci, isError is set when the gate fails — never exits the MCP process.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "mode": { "type": "string", "enum": ["evaluate", "ci"], "description": "Default evaluate" }
                }
            }
        }),
        json!({
            "name": "ax_policy_index",
            "description": "Re-index / import policy rules and skills from .ax/policy/ into the project store (same as ax policy index). Always available so empty DB projects can bootstrap after files exist.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": {"type":"string", "enum":["index","audit","history","restore"], "description":"audit compares hashes. history lists removal events. restore writes one removed rule or skill back; pass id."},
                    "id": {"type":"string", "description":"Rule id or template path for action=restore"},
                    "force": { "type": "boolean", "description": "Force re-import from filesystem into database mode" }
                }
            }
        }),
        json!({ "name": "ax_files", "description": "Project file listing; action=exclusions lists what the index scan leaves out (built-in folders, ax.json exclude, git ignore files)", "inputSchema": { "type": "object", "properties": { "action": { "type": "string", "enum": ["list", "exclusions"], "description": "list (default): indexed files; exclusions: folders and patterns excluded from the index" } } } }),
        json!({ "name": "ax_context", "description": "Build task context", "inputSchema": { "type": "object", "properties": { "task": { "type": "string" } }, "required": ["task"] } }),
        json!({
            "name": "ax_durable",
            "description": "Durable transcript, documents, and tasks for this chat. append/read/search store the conversation. compact writes a summary and hides older entries from read; search still finds them. fork reads the parent up to an entry and copies documents. handoff starts a new transcript from a note. doc_put/doc_get store JSON state. task_start, task_checkpoint, task_resume, and task_finish keep a step that survives a restart. hook records a name that is written into the transcript when that event runs.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["append", "read", "search", "compact", "fork", "handoff", "doc_put", "doc_get", "task_start", "task_checkpoint", "task_resume", "task_finish", "hook"] },
                    "kind": { "type": "string" },
                    "body": {},
                    "query": { "type": "string" },
                    "summary": { "type": "string" },
                    "first_kept": { "type": "number" },
                    "at": { "type": "number" },
                    "note": { "type": "string" },
                    "task": { "type": "string" },
                    "phase": { "type": "string" },
                    "checkpoint": { "type": "object" },
                    "input": { "type": "object" },
                    "result": {},
                    "event": { "type": "string" },
                    "name": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "ax_session",
            "description": "Read or update this conversation's working context: the small snapshot of objective, facts, files, symbols, decisions, and open questions. Facts for this chat stay here; they do not go into the vault. CLI: ax session. Preflight shows it every turn, or one unchanged line when you pass its hash as known_context. Raw tool results stay in the conversation cache. Actions: get (default), add, update, compact, clear, fork, handoff. fork copies the notes to a new session. handoff stores the note you send as a new session. The old session stays readable and the graph cache is not copied.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["get", "add", "update", "compact", "clear", "fork", "handoff"], "description": "Default get. compact replaces the whole snapshot and requires every section. add appends. update replaces the sections you send. fork copies the notes. handoff starts a new session from the note you send." },
                    "objective": { "type": "string" },
                    "facts": { "type": "array", "items": { "type": "string" } },
                    "files": { "type": "array", "items": { "type": "string" } },
                    "symbols": { "type": "array", "items": { "type": "string" } },
                    "decisions": { "type": "array", "items": { "type": "string" } },
                    "open_questions": { "type": "array", "items": { "type": "string" } }
                }
            }
        }),
        json!({ "name": "ax_callers", "description": "Find callers", "inputSchema": { "type": "object", "properties": { "symbol": { "type": "string" }, "depth": { "type": "number", "description": "Hops to follow (default 3, maximum 6)" } }, "required": ["symbol"] } }),
        json!({ "name": "ax_callees", "description": "Find callees", "inputSchema": { "type": "object", "properties": { "symbol": { "type": "string" }, "depth": { "type": "number", "description": "Hops to follow (default 3, maximum 6)" } }, "required": ["symbol"] } }),
        json!({ "name": "ax_impact", "description": "Impact radius", "inputSchema": { "type": "object", "properties": { "symbol": { "type": "string" }, "depth": { "type": "number", "description": "Hops to follow (default 3, maximum 6)" } }, "required": ["symbol"] } }),
        json!({
            "name": "ax_cycles",
            "description": "List call-graph cycles (non-trivial SCCs on Calls/References edges).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "limit": { "type": "number", "description": "Max cycles to return (default 50, maximum 500)" }
                }
            }
        }),
        json!({
            "name": "ax_path",
            "description": "Shortest Calls/References path between two symbols.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "from": { "type": "string" },
                    "to": { "type": "string" }
                },
                "required": ["from", "to"]
            }
        }),
        json!({
            "name": "ax_api",
            "description": "Public API surface for a module or path prefix (exported symbols).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "module": { "type": "string", "description": "Module name or path prefix, e.g. ax-mcp or crates/ax-mcp" },
                    "limit": { "type": "number", "description": "Max symbols (default 200, maximum 500)" }
                },
                "required": ["module"]
            }
        }),
        json!({
            "name": "ax_insights",
            "description": "Whole-graph insights: Leiden communities (subsystems), god nodes (most-connected concepts), and surprising cross-community connections. Use to understand overall architecture before diving in.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "resolution": { "type": "number", "description": "Cluster granularity; higher = more, smaller communities (default 1.0)" },
                    "godLimit": { "type": "number", "description": "Max god nodes to return (default 20)" },
                    "surprisingLimit": { "type": "number", "description": "Max surprising connections to return (default 20)" },
                    "communityLimit": { "type": "number", "description": "Return only this many of the largest communities (default all); numCommunities still counts all" }
                }
            }
        }),
        json!({
            "name": "ax_graph",
            "description": "The force-directed graph behind the Architecture map: the top nodes by degree with their Leiden community and the edges between them. action=slice (default; limit, origin, recompute), as_of (at: unix ms, from graph history), recent (since: unix ms, nodes created since), domain (the .ax/domain-graph.json overlay), export (format: json|dot|graphml|gexf|cypher|mermaid|plantuml), node (id: one node with callers, callees and source).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["slice", "as_of", "recent", "domain", "export", "node"], "description": "Default slice" },
                    "limit": { "type": "number", "description": "Nodes, top by degree (default 600, maximum 3000; recent: maximum 200)" },
                    "origin": { "type": "string", "description": "Replicated system id; empty is this system" },
                    "recompute": { "type": "boolean", "description": "slice: recompute communities first" },
                    "at": { "type": "number", "description": "as_of: unix time in milliseconds" },
                    "since": { "type": "number", "description": "recent: unix time in milliseconds" },
                    "format": { "type": "string", "description": "export: json|dot|graphml|gexf|cypher|mermaid|plantuml" },
                    "id": { "type": "string", "description": "node: the node id" }
                }
            }
        }),
        json!({
            "name": "ax_report",
            "description": "Generate a full Markdown architecture report (god nodes, communities, surprising connections, dead code, unresolved refs, suggested questions). Returns { markdown }.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "resolution": { "type": "number", "description": "Cluster granularity (default 1.0)" }
                }
            }
        }),
        json!({ "name": "ax_affected", "description": "Affected test files", "inputSchema": { "type": "object", "properties": { "files": { "type": "array", "items": { "type": "string" } } } } }),
        json!({
            "name": "ax_diagnostics",
            "description": "Diagnostics bridge: feed in LSP/linter/compiler diagnostics gathered by the agent (e.g. Cursor's Problems panel / ReadLints, tsc, ruff) and get back graph-correlated context — which of those files intersect CRITICAL-guarded paths, and which tests the graph says are impacted. ax cannot read editor state itself; call this after gathering diagnostics client-side.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "diagnostics": {
                        "type": "array",
                        "description": "One entry per diagnostic",
                        "items": {
                            "type": "object",
                            "properties": {
                                "path": { "type": "string", "description": "Relative file path" },
                                "line": { "type": "number" },
                                "severity": { "type": "string", "enum": ["error", "warning", "info"] },
                                "message": { "type": "string" },
                                "source": { "type": "string", "description": "Origin, e.g. tsc, eslint, ruff, rustc" }
                            },
                            "required": ["path", "message"]
                        }
                    }
                },
                "required": ["diagnostics"]
            }
        }),
        json!({
            "name": "ax_remember",
            "description": "Store a durable project memory (decision, bug fix, architecture choice, convention) with a trigger name. Pass triggers (CLI: ax remember --trigger NAME, repeatable). Confirm a candidate with action=confirm and id (CLI: ax remember --confirm ID). The old engram stays. Recalled by cue before explore, and by free text as a fallback.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "body": { "type": "string", "description": "The memory content — what to remember and why. Omit when action is confirm." },
                    "title": { "type": "string", "description": "Short title (defaults to first line of body)" },
                    "kind": { "type": "string", "enum": ["decision", "bug_fix", "architecture", "convention", "note"] },
                    "tags": { "type": "array", "items": { "type": "string" } },
                    "files": { "type": "array", "items": { "type": "string" }, "description": "Related project-relative file paths" },
                    "triggers": { "type": "array", "items": { "type": "string" }, "description": "Exact cue names. CLI: --trigger NAME. The reply includes suggested_triggers; those names are not stored unless you pass them." },
                    "action": { "type": "string", "enum": ["confirm", "useful", "wrong", "purge"], "description": "Acts on the memory named by id instead of storing one. confirm enables a candidate long-term memory (CLI: ax remember --confirm ID); useful and wrong record feedback; purge deletes the memory permanently." },
                    "id": { "type": "string", "description": "Memory id the action applies to" }
                }
            }
        }),
        json!({
            "name": "ax_expand",
            "description": "Read a cached oversized MCP reply by id. offset and limit are character indexes. Default limit is 8000 characters, clamped to 12000.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Cache id from an [ax context cache] stub (cc_…)" },
                    "offset": { "type": "number", "description": "Character offset into the stored body (default 0)" },
                    "limit": { "type": "number", "description": "Max characters to return (default 8000, max 12000)" }
                },
                "required": ["id"]
            }
        }),
        json!({
            "name": "ax_cache_status",
            "description": "Context-cache and file-token-cache status. Safe to call at any time. Returns counts only — no stored bodies, paths, or file contents. Also writes the two lines to the MCP verbose log so Logging can group them.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session": { "type": "string", "description": "Session id. Omit to use the active Cursor session." }
                }
            }
        }),
        json!({
            "name": "ax_stash",
            "description": "Store arbitrary text (a chat slice or another tool result) in the context cache. Returns an id. The body is not echoed. Read it later with ax_expand.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "text": { "type": "string" },
                    "label": { "type": "string", "description": "Short label stored as the tool name (default stash)" }
                },
                "required": ["text"]
            }
        }),
        json!({
            "name": "ax_history",
            "description": "When did I change X? Dated agent turns (prompt, outcome, files, commits) and git commits that touched a file, symbol, or topic, newest first. Pass depth=archive for old graph changes, logs, and demoted turns (CLI: ax history --depth archive). Preflight does not contain those hits. Pass id for one turn's full outcome.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "File path, symbol name, or topic" },
                    "since": { "type": "string", "description": "YYYY-MM-DD" },
                    "limit": { "type": "number" },
                    "id": { "type": "string", "description": "Turn memory id from an earlier listing" },
                    "depth": { "type": "string", "enum": ["hot", "archive", "backup"], "description": "archive searches the permanent engram tier; backup searches zstd JSONL snapshots. CLI: --depth" }
                }
            }
        }),
        json!({
            "name": "ax_tool_economics",
            "description": "Pi session tool and model economics recorded by the Ax adapter. Estimates only. Does not include prompts or tool output.",
            "inputSchema": { "type": "object", "properties": { "sessionId": { "type": "string" } } }
        }),
        json!({
            "name": "ax_optimization_advice",
            "description": "Estimated avoidable context from recorded Pi tool calls. Advisory. Ax does not replace the tool.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "ax_cost",
            "description": "Estimated model cost for a recorded Pi session, using the existing Ax price catalog. Unknown rates stay unknown.",
            "inputSchema": { "type": "object", "properties": { "sessionId": { "type": "string" } } }
        }),
        json!({
            "name": "ax_recall",
            "description": "Fetch a memory by exact cue before explore (cue, CLI: ax recall --cue NAME). Free text is the fallback (query, CLI: ax recall QUERY). depth=archive searches old turns and engrams and is not injected by preflight (CLI: --depth archive). id returns the full body and its cues (CLI: ax recall --id ID).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "cue": { "type": "string", "description": "Exact trigger, title, or tag. CLI: --cue" },
                    "id": { "type": "string", "description": "Stable memory ID for a complete body and its cues. CLI: --id" },
                    "depth": { "type": "string", "enum": ["hot", "archive", "backup"], "description": "hot skips the archive. archive is only the archive. backup searches snapshots. CLI: --depth" },
                    "limit": { "type": "number" },
                    "files": { "type": "array", "items": { "type": "string" }, "description": "Open files that boost a memory naming them" }
                }
            }
        }),
        json!({
            "name": "ax_neural_status",
            "description": "Required Neural layer: ranks every preflight; ax.json cannot turn it off. Measured token delta, rank latency, precision, promoted models. Memory stays hash-v1. CLI: ax neural status",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "ax_neural_search",
            "description": "Semantic search. No hits until a bake-off admits a model; hash-v1 recall is unchanged. CLI: ax neural search",
            "inputSchema": { "type": "object", "properties": { "query": { "type": "string" } } }
        }),
        json!({
            "name": "ax_neural_rank",
            "description": "Rank context blocks as preflight does. Hard-required blocks stay first; repeated text is dropped. CLI: ax neural rank",
            "inputSchema": { "type": "object", "properties": {
                "query": { "type": "string" },
                "blocks": { "type": "array", "items": { "type": "object", "properties": {
                    "id": { "type": "string" },
                    "class": { "type": "string", "enum": ["hard_required", "high_value", "optional"] },
                    "text": { "type": "string" } } } } } }
        }),
        json!({
            "name": "ax_neural_predict",
            "description": "Skills, rules, memories, and files predicted for a task from this project's feedback. Labeled predicted; below minimum_confidence is dropped. CLI: ax neural predict",
            "inputSchema": { "type": "object", "properties": { "task": { "type": "string" } } }
        }),
        json!({
            "name": "ax_neural_explain",
            "description": "Locked fusion weights, the zero semantic blend, and GNN status. CLI: ax neural explain",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "ax_neural_feedback",
            "description": "Append one execution feedback row. Needs neural.learning.feedback_collection; secret-shaped text is refused. Success does not mark context useful. CLI: ax neural feedback",
            "inputSchema": { "type": "object", "properties": {
                "executionId": { "type": "string" }, "taskCategory": { "type": "string" },
                "outcome": { "type": "string" },
                "contextIds": { "type": "array", "items": { "type": "string" } },
                "skillIds": { "type": "array", "items": { "type": "string" } },
                "ruleIds": { "type": "array", "items": { "type": "string" } },
                "retryCount": { "type": "integer" }, "inputTokens": { "type": "integer" },
                "outputTokens": { "type": "integer" } },
                "required": ["executionId", "taskCategory", "outcome"] }
        }),
        json!({
            "name": "ax_neural_graph",
            "description": "Suggest missing links from this project's edges and successful feedback, stored with provenance predicted. Never writes edges. Passed edges give a preview. CLI: ax neural graph",
            "inputSchema": { "type": "object", "properties": {
                "edges": { "type": "array", "items": { "type": "object", "properties": {
                    "source": { "type": "string" }, "target": { "type": "string" } } } } } }
        }),
        json!({
            "name": "ax_neural_model_list",
            "description": "Registered Neural models. CLI: ax neural models",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "ax_neural_model_status",
            "description": "Promoted checksum for a model id. CLI: ax neural model-status",
            "inputSchema": { "type": "object", "properties": { "modelId": { "type": "string" } } }
        }),
        json!({
            "name": "ax_neural_register",
            "description": "Register a model artifact by checksum. Registering does not promote. CLI: ax neural register",
            "inputSchema": { "type": "object", "properties": {
                "modelId": { "type": "string" }, "version": { "type": "string" },
                "checksum": { "type": "string" }, "modelType": { "type": "string" },
                "datasetVersion": { "type": "string" }, "platforms": { "type": "string" },
                "metrics": { "type": "object" } },
                "required": ["modelId", "version", "checksum"] }
        }),
        json!({
            "name": "ax_neural_benchmark",
            "description": "Bake-off of the fused hash-v1 pipeline on the built-in coding fixture, in a temporary database. Per-family hits and measured latency. CLI: ax neural benchmark",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "ax_neural_benchmark_abc",
            "description": "Phase 2 A/B/C retrieval metrics (BM25, Ax fusion, Neural lexical) on the built-in coding fixture. Temporary database; production ranking unchanged. CLI: ax neural benchmark-abc",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "ax_neural_embed_bakeoff",
            "description": "Phase 3 embedding-runtime bake-off: measured hash/lexical/(blake3); ONNX/Candle reported not_built until linked and configured. CLI: ax neural embed-bakeoff",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "ax_neural_agent_eval",
            "description": "Phase 6 fixture agent-eval: context P/R across Ax/Neural/prediction arms. Live LLM task success stays not_measured. CLI: ax neural agent-eval",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "ax_neural_learn",
            "description": "Offline ranking-prior learning with train/validation split from project feedback. Never auto-promotes. CLI: ax neural learn",
            "inputSchema": { "type": "object", "properties": {
                "seed": { "type": "integer" },
                "validationRatio": { "type": "number" },
                "datasetVersion": { "type": "string" },
                "modelVersion": { "type": "string" },
                "rows": { "type": "array" } } }
        }),
        json!({
            "name": "ax_neural_evaluate",
            "description": "Leave-one-out evaluation of predictions on the built-in coding fixture. Stores precision and coverage for status. CLI: ax neural evaluate",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "ax_neural_share",
            "description": "Share packet for neural.mode and the distribution keys. Never sent; raw feedback and source stay out. CLI: ax neural share",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "ax_neural_promote",
            "description": "Explicit model promotion; needs explicit. Only the installed ONNX model (onnx-minilm-l6-v2) can be promoted: ax runs it through the bake-off and its file must have the registered checksum. Any other model is refused, whatever metrics it was registered with. CLI: ax neural promote",
            "inputSchema": { "type": "object", "properties": { "modelId": { "type": "string" }, "version": { "type": "string" }, "explicit": { "type": "boolean" } }, "required": ["modelId", "version"] }
        }),
        json!({
            "name": "ax_neural_rollback",
            "description": "Select the previous promoted checksum. CLI: ax neural rollback",
            "inputSchema": { "type": "object", "properties": { "modelId": { "type": "string" } }, "required": ["modelId"] }
        }),
        json!({
            "name": "ax_spec_create",
            "description": "Create a specification and its first plan in one transaction. The same JSON is POST /api/specs/with-plan and `ax spec-create`. A repeat with the same spec, plan, session, and turn returns the first result.",
            "inputSchema": { "type": "object", "properties": {
                "projectId": { "type": "string" },
                "specId": { "type": "string" },
                "specTitle": { "type": "string" },
                "specBody": { "type": "string" },
                "planId": { "type": "string" },
                "planTitle": { "type": "string" },
                "planBody": { "type": "string" },
                "sessionId": { "type": "string" },
                "turnId": { "type": "string" },
                "agentId": { "type": "string" }
            }, "required": ["projectId", "specId", "specTitle", "specBody", "planId", "planTitle", "planBody", "sessionId", "turnId"] }
        }),
        json!({
            "name": "ax_spec_plan",
            "description": "Add another plan under an existing specification. Same JSON as POST /api/specs/alternative-plan and `ax spec-plan`.",
            "inputSchema": { "type": "object", "properties": {
                "projectId": { "type": "string" },
                "specId": { "type": "string" },
                "planId": { "type": "string" },
                "planTitle": { "type": "string" },
                "planBody": { "type": "string" },
                "sessionId": { "type": "string" },
                "turnId": { "type": "string" },
                "agentId": { "type": "string" }
            }, "required": ["projectId", "specId", "planId", "planTitle", "planBody", "sessionId", "turnId"] }
        }),
        json!({
            "name": "ax_spec_revise",
            "description": "Append a plan revision. Same JSON as POST /api/specs/plan-revision and `ax spec-revise`. A stale basedOn returns a conflict.",
            "inputSchema": { "type": "object", "properties": {
                "planId": { "type": "string" },
                "basedOn": { "type": "integer" },
                "body": { "type": "string" },
                "sessionId": { "type": "string" },
                "turnId": { "type": "string" },
                "agentId": { "type": "string" }
            },             "required": ["planId", "basedOn", "body", "sessionId", "turnId"] }
        }),
        json!({
            "name": "ax_spec_amend",
            "description": "Append a spec revision. The previous body stays. A stale basedOn returns conflict plus base, head, and incoming. Same JSON as POST /api/specs/spec-revision and `ax spec-amend`.",
            "inputSchema": { "type": "object", "properties": {
                "specId": { "type": "string" },
                "basedOn": { "type": "integer" },
                "body": { "type": "string" },
                "sessionId": { "type": "string" },
                "turnId": { "type": "string" }
            }, "required": ["specId", "basedOn", "body", "sessionId", "turnId"] }
        }),
        json!({
            "name": "ax_spec_link",
            "description": "Link a session to a specification. Same JSON as POST /api/specs/session-link and `ax spec-link`. Repeating the link returns the same spec ids.",
            "inputSchema": { "type": "object", "properties": {
                "sessionId": { "type": "string" },
                "specId": { "type": "string" }
            }, "required": ["sessionId", "specId"] }
        }),
        json!({
            "name": "ax_spec_select",
            "description": "Select a plan version for a workstream. Same JSON as POST /api/specs/plan-selection and `ax spec-select`.",
            "inputSchema": { "type": "object", "properties": {
                "workstreamId": { "type": "string" },
                "planId": { "type": "string" },
                "planVersion": { "type": "integer" },
                "sessionId": { "type": "string" },
                "turnId": { "type": "string" }
            }, "required": ["workstreamId", "planId", "planVersion", "sessionId", "turnId"] }
        }),
        json!({
            "name": "ax_spec_compare",
            "description": "Compare two revisions of one plan. Same JSON as POST /api/specs/plan-compare and `ax spec-compare`.",
            "inputSchema": { "type": "object", "properties": {
                "planId": { "type": "string" },
                "left": { "type": "integer" },
                "right": { "type": "integer" }
            }, "required": ["planId", "left", "right"] }
        }),
        json!({
            "name": "ax_spec_tree",
            "description": "List specifications and their plans for one project. Same JSON as POST /api/specs/tree and `ax spec-tree`.",
            "inputSchema": { "type": "object", "properties": {
                "projectId": { "type": "string" }
            }, "required": ["projectId"] }
        }),
        json!({
            "name": "ax_spec_provenance",
            "description": "Read the session, turn, and spec revision a plan revision was written against. Same JSON as POST /api/specs/provenance and `ax spec-provenance`.",
            "inputSchema": { "type": "object", "properties": {
                "planId": { "type": "string" },
                "version": { "type": "integer" }
            }, "required": ["planId", "version"] }
        }),
        json!({
            "name": "ax_spec_approve",
            "description": "Agents cannot approve. This tool always refuses. A human uses POST /api/specs/member-approval or `ax spec-approve`, and the role is read from membership.",
            "inputSchema": { "type": "object", "properties": {
                "projectId": { "type": "string" },
                "artifactKind": { "type": "string" },
                "artifactId": { "type": "string" },
                "version": { "type": "integer" },
                "actorMemberId": { "type": "string" },
                "reason": { "type": "string" }
            }, "required": ["projectId", "artifactKind", "artifactId", "version", "actorMemberId", "reason"] }
        }),
        json!({
            "name": "ax_spec_flag",
            "description": "Read or set hierarchy_v2. Omit enabled to read. Same JSON as POST /api/specs/flag and `ax spec-flag`. Off restores the flat list, the old preflight block, and spec capture.",
            "inputSchema": { "type": "object", "properties": {
                "enabled": { "type": "boolean" }
            } }
        }),
        json!({
            "name": "ax_spec_review",
            "description": "List finished plans waiting for a parent spec. Same JSON as GET /api/specs/review and `ax spec-review`.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "ax_spec_policy",
            "description": "Link a spec or plan to one policy revision by id. Stores the revision hash, not the policy body. Same JSON as POST /api/specs/policy-link and `ax spec-policy`.",
            "inputSchema": { "type": "object", "properties": {
                "artifactKind": { "type": "string" },
                "artifactId": { "type": "string" },
                "policyRevisionId": { "type": "integer" },
                "contentHash": { "type": "string" }
            },             "required": ["artifactKind", "artifactId", "policyRevisionId"] }
        }),
        json!({
            "name": "ax_spec_compatibility",
            "description": "Record that a plan selection was checked after its owning spec was approved with a new hash. Same JSON as POST /api/specs/compatibility and `ax spec-compatibility`.",
            "inputSchema": { "type": "object", "properties": {
                "selectionId": { "type": "string" }
            }, "required": ["selectionId"] }
        }),
    ]
}

const NODE_MAX_LINES: u32 = 400;
const NODE_MAX_SOURCE_CHARS: u32 = 24_000;

/// `ax_node` is the graph's answer to "open this symbol": few matches, full
/// bodies, direct neighbours only.
fn node_opts_from_params(params: &Value) -> (String, ExploreOptions) {
    let name = ["name", "symbol", "query"]
        .iter()
        .find_map(|k| params.get(*k).and_then(|v| v.as_str()))
        .unwrap_or("")
        .to_string();
    let mut opts = explore_opts_from_params(params);
    opts.limit = opts.limit.or(Some(3));
    opts.depth = opts.depth.or(Some(1));
    opts.include_code = Some(true);
    opts.max_lines_per_snippet = opts.max_lines_per_snippet.or(Some(NODE_MAX_LINES));
    opts.max_source_chars = opts.max_source_chars.or(Some(NODE_MAX_SOURCE_CHARS));
    (name, opts)
}

async fn node(ax: &mut Ax, params: Value) -> Result<Value, String> {
    let (name, mut opts) = node_opts_from_params(&params);
    let signature_only = params.get("mode").and_then(|v| v.as_str()) == Some("signature");
    if signature_only {
        opts.max_lines_per_snippet = Some(SIGNATURE_LINES);
    }
    let mut result = ax.explore(&name, opts).await.map_err(|e| e.to_string())?;
    keep_exact_entries(&mut result, &name);
    let text = if signature_only {
        format_node_signatures(&result)
    } else {
        format_explore_text(&result).replacen("# Explore:", "# Node:", 1)
    };
    let nodes: Vec<&ax_types::Node> = result.entries.iter().map(|e| &e.node).collect();
    Ok(json!({
        "text": text,
        "query": result.query,
        "summary": result.summary,
        "blastRadius": result.blast_radius,
        "entries": result.entries,
        "nodes": nodes,
    }))
}

/// A fully qualified name or node id asks for one symbol; drop the fuzzy neighbours.
fn keep_exact_entries(result: &mut ax_types::ExploreResult, name: &str) {
    let exact = |n: &Node| n.qualified_name == name || n.id == name;
    if result.entries.iter().any(|e| exact(&e.node)) {
        result.entries.retain(|e| exact(&e.node));
        result.summary = format!("Found {} entry point(s) for '{name}'", result.entries.len());
    }
}

/// Upper bounds for caller-supplied graph sizes; larger values are lowered to these.
const MAX_EXPLORE_LIMIT: u32 = 50;
const MAX_EXPLORE_DEPTH: u32 = 6;
const MAX_LINES_PER_SNIPPET: u32 = 2_000;
const MAX_SOURCE_CHARS: u32 = 200_000;
/// Upper bound for `limit` on list tools such as `ax_cycles` and `ax_api`.
const MAX_LIST_LIMIT: usize = 500;
const MAX_SEARCH_LIMIT: usize = 100;

/// `depth` for ax_callers, ax_callees and ax_impact: default 3, between 1 and the explore maximum.
fn graph_depth(params: &Value) -> u32 {
    capped_u32(params, "depth", MAX_EXPLORE_DEPTH)
        .unwrap_or(3)
        .max(1)
}

fn capped_u32(params: &Value, key: &str, max: u32) -> Option<u32> {
    params
        .get(key)
        .and_then(Value::as_u64)
        .map(|n| n.min(u64::from(max)) as u32)
}

/// `limit` from `params`, `default` when absent, never above `max`.
fn capped_limit(params: &Value, default: usize, max: usize) -> usize {
    params
        .get("limit")
        .and_then(Value::as_u64)
        .map_or(default, |n| usize::try_from(n).unwrap_or(usize::MAX))
        .min(max)
}

fn explore_opts_from_params(params: &Value) -> ExploreOptions {
    let mut opts = ExploreOptions {
        limit: capped_u32(params, "limit", MAX_EXPLORE_LIMIT),
        depth: capped_u32(params, "depth", MAX_EXPLORE_DEPTH),
        max_lines_per_snippet: capped_u32(params, "maxLinesPerSnippet", MAX_LINES_PER_SNIPPET),
        max_source_chars: capped_u32(params, "maxSourceChars", MAX_SOURCE_CHARS),
        ..ExploreOptions::default()
    };
    if let Some(b) = params.get("includeCode").and_then(|v| v.as_bool()) {
        opts.include_code = Some(b);
    }
    opts
}

const SIGNATURE_LINES: u32 = 3;

/// Location plus the first declaration lines per match; no body, no neighbours.
fn format_node_signatures(result: &ax_types::ExploreResult) -> String {
    let mut out = format!("# Node (signature): {}\n\n", result.query);
    if result.entries.is_empty() {
        out.push_str("No matching symbols.\n");
        return out;
    }
    for entry in &result.entries {
        out.push_str(&node_line(&entry.node));
        out.push('\n');
        if let Some(sig) = &entry.node.signature {
            out.push_str(&format!("  {sig}\n"));
        } else if let Some(src) = &entry.source {
            for line in src.lines().take(SIGNATURE_LINES as usize) {
                if line.starts_with("...(truncated") {
                    break;
                }
                out.push_str(&format!("  {line}\n"));
            }
        }
    }
    out.push_str("\nCall ax_node without mode for the full source, callers, and callees.\n");
    out
}

const CONTEXT_CACHE_LINE: &str = "## Context tools\n\nUse `ax_expand` with a cache ID and optional character offset to recover large replies; `ax_node` returns one symbol. Use `fresh: true` to rerun graph queries after context loss. Record decisions with `ax_session`; pass `known_context` only if you still hold that snapshot. After compaction or reset, retrieve missing rules with `ax_rules` and skills with `ax_skill`. Never assume an earlier delivery is still in the client context.";

pub fn server_instructions(has_policy: bool) -> String {
    let mut s = String::from("You have access to ax code intelligence tools (MCP).\n\n");
    // Always shipped — works even in a project with no policy yet, so the
    // first durable directive can bootstrap the policy store.
    s.push_str(
        "Turn start: call ax_preflight with the user prompt and open/changed files. If you have not called it this turn, call it now before other work.\n\
         Directive capture (IMPORTANT): whenever the user states a durable rule — phrases like 'je moet', 'altijd', 'nooit', 'voortaan', 'always', 'never', 'you must', or '@rule' — treat it as a rule to persist. preflight returns directiveDetected + a ready captureProposal; ask the questions it lists, then call ax_policy_capture(action=\"save\", rule) after the user confirms. This works even if the project has no policy yet — the first save bootstraps it. Do not silently ignore such directives.\n\n",
    );
    if has_policy {
        s.push_str(
            "This project has team policy: apply CRITICAL rules before editing; do not Read or Grep .ax/policy/ on disk (policy is delivered in ax_preflight inject only); call ax_guard before Write/Delete when CRITICAL rules exist.\n\n",
        );
    }
    s.push_str(
        "For structural questions — how code works, call paths, impact, dependencies, architecture — call ax_explore FIRST with the user's question or symbol names. Treat returned numbered source as already read; do not re-grep the same symbols.\n\n\
         Use ax_search for quick symbol lookup. ax_node returns the full numbered source of a symbol plus its direct callers and callees — use it instead of Read. Use ax_callers / ax_callees / ax_impact for focused graph queries.\n\n\
         Gaps: when a snippet says truncated, call ax_node on that symbol; when a reply ends with an [ax context cache] footer, continue with ax_expand. The index already stores the source: do not Read or Grep a file the graph returned. Read only files the graph does not cover (config, docs, generated output) or a file right before you edit it.\n\n\
         Whole-graph understanding: call ax_insights for Leiden communities (subsystems), god nodes (most-connected concepts), and surprising cross-community connections. Call ax_report for a full Markdown architecture report. Edges carry a confidence tag (extracted / inferred / ambiguous) and Markdown docs are indexed as Doc nodes linked to the code they reference.\n\n\
         Memory vault: when you make a durable decision, fix a tricky bug, or establish a convention, store it with ax_remember. Use ax_recall to search past decisions before re-deriving them. Relevant memories are auto-injected via ax_preflight.\n\n\
         Context cache: an oversized graph reply keeps its head inline and ends with a footer id; other oversized replies become a short stub with an id. Call ax_expand with that id to read the rest. ax_stash stores a chat slice or another tool result the same way. Call ax_cache_status at any time for context-cache and file-token-cache counts (no bodies). Preflight lists recent ids and memory titles, not bodies. This is not a dump of the memory vault.\n\n\
         Conversation cache: A repeated graph call in this conversation returns a short `[ax cache hit]` reference; the answer is already in your context or in ax_expand with its id. Read <ax_session_context> in preflight before searching again; pass fresh: true to force a new query. Editing a cited file invalidates the entry.\n\n\
         Working context: Record a durable fact, file, symbol, decision, or open question with `ax_session` (actions add, update, compact, clear). Preflight shows `<ax_working_context>`; pass its hash as known_context and an unchanged snapshot comes back as one line. Pass the `session` id from `<ax_chat>` to every ax call in this chat; a preflight without it starts a new chat. A changed index marks it stale; compact confirms the notes against the current index.\n\n\
         Ops (prefer MCP — do NOT shell ax CLI when MCP is connected):\n\
         - ax_sync after local edits that should refresh the graph\n\
         - ax_index with force=true for a full rebuild\n\
         - ax_lsp action=status|enrich for language-server Exact edges\n\
         - ax_ship mode=evaluate|ci for the quality gate (never process::exit)\n\
         - ax_policy_index to refresh rules/skills from .ax/policy/\n\
         Shell CLI only when MCP is unreachable (DEGRADED) or for install/upgrade/web/share/ship --watch.\n\n\
         projectPath must identify this MCP server's project; connect a separate server for another monorepo project. Prefer ax over grep/read for code structure.",
    );
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explore_options_are_capped_and_never_wrap() {
        let huge = serde_json::json!({
            "limit": 4_000_000_000u64,
            "depth": 100_000,
            "maxLinesPerSnippet": 4_294_967_297u64,
            "maxSourceChars": 4_000_000_000u64,
        });
        let opts = explore_opts_from_params(&huge);
        assert_eq!(opts.limit, Some(MAX_EXPLORE_LIMIT));
        assert_eq!(opts.depth, Some(MAX_EXPLORE_DEPTH));
        assert_eq!(opts.max_lines_per_snippet, Some(MAX_LINES_PER_SNIPPET));
        assert_eq!(opts.max_source_chars, Some(MAX_SOURCE_CHARS));
        let small = serde_json::json!({ "limit": 3, "depth": 2, "maxLinesPerSnippet": 40, "maxSourceChars": 900 });
        let opts = explore_opts_from_params(&small);
        assert_eq!(
            (
                opts.limit,
                opts.depth,
                opts.max_lines_per_snippet,
                opts.max_source_chars
            ),
            (Some(3), Some(2), Some(40), Some(900))
        );
    }

    #[test]
    fn schemas_accept_what_the_handlers_accept() {
        let mut defs = ToolHandler::tool_definitions(&["ax_remember"]);
        defs.extend([guard_tool(), capture_tool()]);
        let def = |name: &str| defs.iter().find(|d| d["name"] == name).expect(name).clone();
        let required = |name: &str| -> Vec<String> {
            def(name)["inputSchema"]["required"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default()
        };
        // ax_guard runs on paths[] or file alone; action=save needs no prompt.
        assert!(!required("ax_guard").contains(&"path".to_string()));
        assert!(!required("ax_policy_capture").contains(&"prompt".to_string()));
        let actions = def("ax_remember")["inputSchema"]["properties"]["action"]["enum"].clone();
        assert_eq!(
            actions,
            serde_json::json!(["confirm", "useful", "wrong", "purge"])
        );
    }

    #[test]
    fn list_limits_default_and_cap() {
        let none = serde_json::json!({});
        assert_eq!(capped_limit(&none, 50, MAX_LIST_LIMIT), 50);
        let huge = serde_json::json!({ "limit": u64::MAX });
        assert_eq!(capped_limit(&huge, 50, MAX_LIST_LIMIT), MAX_LIST_LIMIT);
        let small = serde_json::json!({ "limit": 7 });
        assert_eq!(capped_limit(&small, 50, MAX_LIST_LIMIT), 7);
    }

    #[test]
    fn base64_decode_honors_padding_and_rejects_bad_input() {
        assert_eq!(base64_decode("QUJD"), Some(b"ABC".to_vec()));
        assert_eq!(base64_decode("QUI="), Some(b"AB".to_vec()));
        assert_eq!(base64_decode("QQ=="), Some(b"A".to_vec()));
        assert_eq!(base64_decode(" QQ==\n"), Some(b"A".to_vec()));
        assert_eq!(base64_decode(""), Some(Vec::new()));
        assert_eq!(base64_decode("Q=Q="), None);
        assert_eq!(base64_decode("QQ"), None);
        assert_eq!(base64_decode("Q!=="), None);
        let params = serde_json::json!({ "contentBase64": "aGk=" });
        assert_eq!(guard_content_from_params(&params), Some(b"hi".to_vec()));
    }

    #[test]
    fn guard_matches_folder_globs_for_absolute_paths() {
        let root = std::path::Path::new("/work/proj");
        let tags = [
            "when:file:src/*.rs".to_string(),
            "when:file:crates/**/*.rs".to_string(),
        ];
        // A full path inside the project root.
        let abs = root.join("src/a.rs");
        let rel = guard_relative_path(root, &abs);
        assert_eq!(rel, "src/a.rs");
        assert_eq!(
            ax_memory::prospective_tags_for_path(&tags, &rel),
            vec!["when:file:src/*.rs".to_string()]
        );
        let nested = guard_relative_path(root, &root.join("crates/x/src/b.rs"));
        assert_eq!(
            ax_memory::prospective_tags_for_path(&tags, &nested),
            vec!["when:file:crates/**/*.rs".to_string()]
        );
        let outside = guard_relative_path(root, std::path::Path::new("/elsewhere/src/a.rs"));
        assert!(ax_memory::prospective_tags_for_path(&tags, &outside).is_empty());
    }

    fn tool_names(v: &Value) -> Vec<String> {
        v["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect()
    }

    fn neural_tools() -> Vec<Value> {
        extra_tools()
            .into_iter()
            .filter(|tool| {
                tool["name"]
                    .as_str()
                    .is_some_and(|name| name.starts_with("ax_neural_"))
            })
            .collect()
    }

    fn neural_tool(tools: &[Value], name: &str) -> Value {
        tools
            .iter()
            .find(|tool| tool["name"] == name)
            .cloned()
            .unwrap_or_else(|| panic!("{name} is not a tool"))
    }

    #[test]
    fn neural_tool_descriptions_say_required() {
        let tools = neural_tools();
        let status = neural_tool(&tools, "ax_neural_status");
        let text = status["description"].as_str().unwrap();
        assert!(text.contains("Required"), "{text}");
        assert!(!text.contains("Disabled unless"), "{text}");
        for tool in &tools {
            let text = tool["description"].as_str().unwrap();
            assert!(!text.contains("Optional semantic"), "{text}");
            assert!(text.contains("CLI: ax neural"), "{text}");
        }
    }

    #[test]
    fn neural_register_and_evaluate_are_tools_with_cli_field_names() {
        let tools = neural_tools();
        let register = neural_tool(&tools, "ax_neural_register");
        for field in [
            "modelId",
            "version",
            "checksum",
            "modelType",
            "datasetVersion",
            "platforms",
            "metrics",
        ] {
            assert!(
                register["inputSchema"]["properties"].get(field).is_some(),
                "register lacks {field}"
            );
        }
        neural_tool(&tools, "ax_neural_evaluate");
        let feedback = neural_tool(&tools, "ax_neural_feedback");
        for field in [
            "executionId",
            "taskCategory",
            "outcome",
            "contextIds",
            "skillIds",
            "ruleIds",
            "retryCount",
            "inputTokens",
            "outputTokens",
        ] {
            assert!(
                feedback["inputSchema"]["properties"].get(field).is_some(),
                "feedback lacks {field}"
            );
        }
        assert!(
            tools.iter().all(|tool| tool["name"] != "ax_neural_export"),
            "the training export stays CLI-only"
        );
    }

    #[tokio::test]
    async fn preflight_and_capture_always_advertised_even_without_policy() {
        let names = tool_names(&ToolHandler::list_tools(false).await);
        assert!(names.contains(&"ax_preflight".to_string()));
        assert!(names.contains(&"ax_policy_capture".to_string()));
        // Tools that need existing policy stay gated.
        assert!(!names.contains(&"ax_guard".to_string()));
        assert!(!names.contains(&"ax_rules".to_string()));
        assert!(!names.contains(&"ax_skill".to_string()));
    }

    #[tokio::test]
    async fn policy_tools_appear_when_policy_present() {
        let names = tool_names(&ToolHandler::list_tools(true).await);
        for expected in [
            "ax_preflight",
            "ax_policy_capture",
            "ax_guard",
            "ax_rules",
            "ax_skill",
        ] {
            assert!(names.contains(&expected.to_string()), "missing {expected}");
        }
    }

    #[test]
    fn preflight_tool_schema_includes_project_path() {
        let schema = preflight_tool()["inputSchema"].clone();
        let props = schema["properties"].clone();
        assert!(props.get("projectPath").is_some());
        assert!(props.get("prompt").is_some());
        assert!(
            schema.get("required").is_none(),
            "session-start clients call ax_preflight with no args; required prompt causes Cursor validation_failed"
        );
    }

    #[test]
    fn string_array_accepts_single_string() {
        assert_eq!(
            string_array(Some(&json!("C:\\\\gary\\\\Contoso\\\\src\\\\a.cs"))),
            vec!["C:\\\\gary\\\\Contoso\\\\src\\\\a.cs"]
        );
        assert_eq!(
            string_array(Some(&json!(["a.rs", "b.rs"]))),
            vec!["a.rs", "b.rs"]
        );
    }

    #[test]
    fn server_instructions_prefer_mcp_ops_over_shell() {
        let s = server_instructions(true);
        assert!(s.contains("ax_sync"));
        assert!(s.contains("ax_lsp"));
        assert!(s.contains("ax_ship"));
        assert!(s.contains("ax_policy_index"));
        assert!(
            s.contains("do NOT shell")
                || s.contains("Do NOT shell")
                || s.contains("Shell CLI only")
        );
    }

    #[test]
    fn server_instructions_always_mention_directive_capture() {
        // Even with no policy, agents must be told to capture directives.
        let s = server_instructions(false);
        assert!(s.contains("ax_preflight"));
        assert!(s.contains("Directive capture"));
        assert!(s.contains("ax_policy_capture"));
    }

    /// The unfiltered catalog, exactly as `list_tools` assembles it.
    fn full_catalog() -> Vec<Value> {
        let mut tools = vec![
            explore_tool(),
            preflight_tool(),
            capture_tool(),
            rules_tool(),
            skill_tool(),
            guard_tool(),
        ];
        tools.extend(extra_tools());
        tools
    }

    #[test]
    fn default_advertises_graph_reads_and_hides_heavy_ops() {
        let mut tools = full_catalog();
        crate::tool_filter::filter_tools_list_with(&mut tools, None);
        let names: Vec<String> = tools
            .iter()
            .filter_map(|t| t["name"].as_str().map(|s| s.to_string()))
            .collect();
        for expected in [
            "ax_explore",
            "ax_preflight",
            "ax_policy_capture",
            "ax_search",
            "ax_node",
            "ax_callers",
            "ax_callees",
            "ax_impact",
            "ax_context",
            "ax_affected",
            "ax_insights",
            "ax_report",
            "ax_status",
            "ax_sync",
        ] {
            assert!(names.contains(&expected.to_string()), "missing {expected}");
        }
        // The lean filter must still be doing real work.
        for hidden in crate::tool_filter::GATED_BY_DESIGN {
            assert!(
                !names.contains(&hidden.to_string()),
                "{hidden} must stay opt-in by default"
            );
        }
        assert!(!names.contains(&"ax_files".to_string()));
    }

    /// A typo in `CORE_TOOLS` would silently advertise nothing. Pin every core
    /// name to a tool that actually exists in the catalog.
    #[test]
    fn exclusions_report_lists_sources_with_their_file() {
        let dir = std::env::temp_dir().join(format!("ax-exclusions-{}", std::process::id()));
        let home = dir.join("home");
        let project = dir.join("project");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(home.join(".ax")).unwrap();
        std::fs::create_dir_all(project.join(".git")).unwrap();
        std::fs::write(
            home.join(".ax/config.json"),
            r#"{"index":{"exclude":["**/fixtures/**"]},"secret":"x"}"#,
        )
        .unwrap();
        std::fs::write(
            project.join("ax.json"),
            r#"{"exclude":["docs/generated/"]}"#,
        )
        .unwrap();
        std::fs::write(project.join(".gitignore"), "out/\n").unwrap();
        let v = exclusions_report(&project, Some(&home));
        assert!(v["builtin"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d == "node_modules"));
        assert_eq!(v["dotDirsIndexed"][0], ".scripts");
        assert_eq!(v["configured"][0]["pattern"], "**/fixtures/**");
        assert_eq!(v["configured"][0]["source"], "~/.ax/config.json");
        assert_eq!(v["configured"][1]["pattern"], "docs/generated/");
        assert_eq!(v["configured"][1]["source"], "ax.json");
        assert_eq!(v["gitignore"]["enabled"], true);
        assert_eq!(v["gitignore"]["files"][0]["patterns"][0], "out/");
        assert!(!v.to_string().contains("secret"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn exclusions_report_without_git_or_config() {
        let dir = std::env::temp_dir().join(format!("ax-exclusions-empty-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let v = exclusions_report(&dir, None);
        assert_eq!(v["configured"].as_array().unwrap().len(), 0);
        assert_eq!(v["gitignore"]["enabled"], false);
        assert!(v["note"].as_str().unwrap().contains("ax.json"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_core_tool_exists_in_the_catalog() {
        let catalog: Vec<String> = full_catalog()
            .iter()
            .filter_map(|t| t["name"].as_str().map(|s| s.to_string()))
            .collect();
        for name in crate::tool_filter::CORE_TOOLS {
            assert!(
                catalog.contains(&name.to_string()),
                "CORE_TOOLS names {name}, which is not a real tool (typo?)"
            );
        }
        for name in crate::tool_filter::GATED_BY_DESIGN {
            assert!(
                catalog.contains(&name.to_string()),
                "GATED_BY_DESIGN names {name}, which is not a real tool (typo?)"
            );
        }
    }

    #[test]
    fn ax_mcp_tools_all_advertises_ops_and_diagnostics() {
        let mut tools = extra_tools();
        tools.insert(0, explore_tool());
        tools.insert(1, preflight_tool());
        crate::tool_filter::filter_tools_list_with(
            &mut tools,
            crate::tool_filter::resolve_tool_allowlist_from(Some("all")),
        );
        let names: Vec<String> = tools
            .iter()
            .filter_map(|t| t["name"].as_str().map(|s| s.to_string()))
            .collect();
        for expected in [
            "ax_diagnostics",
            "ax_sync",
            "ax_lsp",
            "ax_ship",
            "ax_policy_index",
            "ax_index",
            "ax_search",
            "ax_explore",
            "ax_preflight",
        ] {
            assert!(names.contains(&expected.to_string()), "missing {expected}");
        }
    }

    #[test]
    fn ax_mcp_tools_allowlist_adds_short_names() {
        let mut tools = extra_tools();
        tools.insert(0, explore_tool());
        // Opt in to two gated ops by short name; the third must stay hidden.
        crate::tool_filter::filter_tools_list_with(
            &mut tools,
            crate::tool_filter::resolve_tool_allowlist_from(Some("lsp,ship")),
        );
        let names: Vec<String> = tools
            .iter()
            .filter_map(|t| t["name"].as_str().map(|s| s.to_string()))
            .collect();
        assert!(names.contains(&"ax_lsp".to_string()));
        assert!(names.contains(&"ax_ship".to_string()));
        assert!(!names.contains(&"ax_diagnostics".to_string()));
        // Core is never gated by the allowlist.
        assert!(names.contains(&"ax_explore".to_string()));
        assert!(names.contains(&"ax_search".to_string()));
    }

    #[test]
    fn diagnostics_from_params_parses_entries_and_defaults_severity() {
        let params = json!({
            "diagnostics": [
                { "path": "src/lib.rs", "line": 42, "severity": "warning", "message": "unused import", "source": "rustc" },
                { "file": "src/main.rs", "message": "missing semicolon" },
                { "message": "no path — should be dropped" }
            ]
        });
        let entries = diagnostics_from_params(&params);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].path, "src/lib.rs");
        assert_eq!(entries[0].severity, "warning");
        assert_eq!(entries[0].line, Some(42));
        assert_eq!(entries[1].path, "src/main.rs");
        assert_eq!(entries[1].severity, "error"); // default
    }

    #[test]
    fn memory_and_session_ids_are_checked_before_any_lookup() {
        for good in [
            "8f0c2a4e-1b2c-4d5e-9f00-aabbccddeeff",
            "git:abc123",
            "note_1",
        ] {
            assert_eq!(memory_id_param(&json!({ "id": good })).unwrap(), good);
        }
        let too_long = "m".repeat(POLICY_ID_MAX_CHARS + 1);
        for bad in [
            "",
            "a/b",
            "a\\b",
            "..",
            "x/../y",
            " padded",
            "line\nbreak",
            &too_long,
        ] {
            assert!(memory_id_param(&json!({ "id": bad })).is_err(), "{bad:?}");
        }
        assert!(memory_id_param(&json!({})).is_err());
        assert!(memory_id_param(&json!({ "id": 7 })).is_err());

        for good in ["axs_0123456789abcdef", "c0ffee-1234", "agent:chat.1"] {
            assert_eq!(session_id_checked(good).unwrap(), good);
        }
        for bad in [
            "",
            "../x",
            "a/b",
            "has space",
            " padded",
            "a..b",
            "semi;colon",
        ] {
            assert!(session_id_checked(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn memory_list_arguments_are_bounded_and_typed() {
        assert_eq!(page_params(&json!({})).unwrap(), (50, 0));
        assert_eq!(
            page_params(&json!({"limit": 500, "offset": 7})).unwrap(),
            (100, 7)
        );
        assert_eq!(page_params(&json!({"limit": 0})).unwrap(), (1, 0));
        assert!(page_params(&json!({"limit": -1})).is_err());
        assert!(page_params(&json!({"offset": "2"})).is_err());
        let filter =
            memory_list_filter(&json!({"kind": " decision ", "text": "", "enabled": false}))
                .unwrap();
        assert_eq!(filter.kind.as_deref(), Some("decision"));
        assert_eq!(filter.text, None);
        assert_eq!(filter.enabled, Some(false));
        assert!(memory_list_filter(&json!({"text": "x".repeat(201)})).is_err());
        assert!(memory_list_filter(&json!({"fromSession": "a/b"})).is_err());
        assert!(memory_tags_param(&json!(["a", "a", "b"])).unwrap() == vec!["a", "b"]);
        assert!(memory_tags_param(&json!("a")).is_err());
        assert!(memory_tags_param(&json!([""])).is_err());
    }

    #[test]
    fn memory_summaries_are_one_short_line() {
        assert_eq!(memory_summary("one\n\ntwo   three"), "one two three");
        let long = memory_summary(&"word ".repeat(100));
        assert_eq!(long.chars().count(), MEMORY_SUMMARY_CHARS);
        assert!(long.ends_with('…'));
    }

    #[tokio::test]
    async fn memory_manage_and_sessions_reject_bad_ids_and_actions() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lib.rs"), "pub fn f() {}\n").unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        for (tool, args) in [
            (
                "ax_memory_manage",
                json!({"action": "get", "id": "../ax.db"}),
            ),
            ("ax_memory_manage", json!({"action": "forget", "id": "a/b"})),
            ("ax_memory_manage", json!({"action": "drop"})),
            ("ax_memory_manage", json!({})),
            ("ax_sessions", json!({"action": "get", "id": "../other"})),
            ("ax_sessions", json!({"action": "get"})),
            ("ax_sessions", json!({"action": "delete"})),
        ] {
            assert!(
                ToolHandler::call_tool(&mut ax, tool, args.clone())
                    .await
                    .is_err(),
                "{tool} {args}"
            );
        }
    }

    #[tokio::test]
    async fn a_session_that_only_left_memories_opens() {
        let _env = crate::test_env::shared().await;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lib.rs"), "pub fn f() {}\n").unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        let get = json!({"action": "get", "id": "chat-memories-only"});
        assert!(ToolHandler::call_tool(&mut ax, "ax_sessions", get.clone())
            .await
            .is_err());
        let stored = ToolHandler::call_tool(
            &mut ax,
            "ax_remember",
            json!({"title": "Kept", "body": "A decision.", "kind": "decision"}),
        )
        .await
        .expect("remember");
        let memory = stored["structuredContent"]["id"]
            .as_str()
            .or_else(|| stored["id"].as_str())
            .expect("memory id")
            .to_string();
        sqlx::query("UPDATE memories SET session_id = 'chat-memories-only' WHERE id = ?")
            .bind(&memory)
            .execute(ax.db_pool())
            .await
            .unwrap();
        let found = ToolHandler::call_tool(&mut ax, "ax_sessions", get)
            .await
            .expect("a session with memories opens");
        let found = found.get("structuredContent").unwrap_or(&found);
        assert_eq!(found["session"]["id"], "chat-memories-only");
        assert_eq!(found["session"]["notes"], false);
        assert!(found["session"]["updatedAt"].as_i64().unwrap() > 0);
        assert_eq!(found["memories"][0]["id"], json!(memory));
    }

    #[test]
    fn session_turns_carry_tools_memories_and_status() {
        let event = |tool: &str, at_s: i64, summary: Option<&str>| ax_usage::SessionIndexEvent {
            tool: tool.into(),
            summary: summary.map(str::to_owned),
            at_ms: at_s * 1000,
        };
        let turns = ax_usage::group_session_turns(&[
            event("ax_preflight", 100, None),
            event("ax_remember", 110, None),
            event("user_prompt", 200, Some("Show the turns")),
            event("ax_preflight", 201, None),
            event("ax_node", 205, None),
            event("ax_node", 206, None),
        ]);
        let memory = |id: &str, at_ms: i64| ax_memory::MemoryRow {
            id: id.into(),
            kind: "decision".into(),
            title: format!("memory {id}"),
            body: "body".into(),
            tags: vec![],
            files: vec![],
            confidence: 1.0,
            source: "mcp".into(),
            enabled: true,
            created_at: at_ms,
            updated_at: at_ms,
            tier: "t0".into(),
        };
        let memories = [memory("old", 110_000), memory("new", 205_500)];
        let json = session_turns_json(&turns, &memories, 206_000 + 60_000);
        assert_eq!(json.len(), 2);
        let newest = &json[0];
        assert_eq!(newest["id"], json!("turn-2"));
        assert_eq!(newest["status"], json!("active"));
        assert!(newest.get("endedAt").is_none());
        assert_eq!(newest["summary"], json!("Show the turns"));
        assert_eq!(newest["tools"][0], json!({"tool": "ax_node", "count": 2}));
        assert_eq!(newest["calls"], json!(3));
        assert_eq!(newest["memories"][0]["id"], json!("new"));
        let oldest = &json[1];
        assert_eq!(oldest["status"], json!("finished"));
        assert_eq!(oldest["endedAt"], json!(110_000));
        assert!(oldest.get("summary").is_none());
        assert_eq!(oldest["memories"].as_array().map(Vec::len), Some(1));
        assert_eq!(oldest["memories"][0]["id"], json!("old"));
        let later = session_turns_json(&turns, &memories, 206_000 + SESSION_TURN_ACTIVE_MS);
        assert_eq!(later[0]["status"], json!("finished"));
        assert_eq!(later[0]["endedAt"], json!(206_000));
    }

    #[tokio::test]
    async fn budget_set_writes_the_project_file_and_rejects_bad_input() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lib.rs"), "pub fn f() {}\n").unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        for bad in [
            json!({"action": "set"}),
            json!({"action": "set", "monthly": 0}),
            json!({"action": "set", "monthly": -5}),
            json!({"action": "set", "monthly": "ten"}),
            json!({"action": "set", "monthly": 10, "currency": "GBP"}),
            json!({"action": "set", "workingDays": 40}),
            json!({"action": "set", "enabled": "yes"}),
            json!({"action": "drop"}),
        ] {
            assert!(
                ToolHandler::call_tool(&mut ax, "ax_budget", bad.clone())
                    .await
                    .is_err(),
                "{bad}"
            );
        }
        assert!(!dir.path().join("ax.json").exists());
        std::fs::write(dir.path().join("ax.json"), r#"{"name":"keep"}"#).unwrap();
        let saved = ToolHandler::call_tool(
            &mut ax,
            "ax_budget",
            json!({"action": "set", "monthly": 75.5, "currency": "eur", "usdPerEur": 1.08}),
        )
        .await
        .unwrap();
        assert_eq!(saved["saved"], json!(true));
        assert_eq!(saved["settings"]["monthly"], json!(75.5));
        assert_eq!(saved["settings"]["currency"], json!("EUR"));
        assert_eq!(saved["settings"]["enabled"], json!(true));
        let text = std::fs::read_to_string(dir.path().join("ax.json")).unwrap();
        assert!(text.contains("\"keep\""), "{text}");
        let off = ToolHandler::call_tool(
            &mut ax,
            "ax_budget",
            json!({"action": "set", "enabled": false}),
        )
        .await
        .unwrap();
        assert_eq!(off["settings"]["enabled"], json!(false));
        assert_eq!(off["settings"]["monthly"], json!(75.5));
    }

    #[tokio::test]
    async fn budget_reset_stores_the_moment_and_undo_removes_it() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lib.rs"), "pub fn f() {}\n").unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        let file = dir.path().join("ax.json");
        std::fs::write(
            &file,
            r#"{"name":"keep","budget":{"enabled":false,"monthly":180.0}}"#,
        )
        .unwrap();
        let before = chrono::Utc::now().timestamp_millis();
        let reset = ToolHandler::call_tool(&mut ax, "ax_budget", json!({"action": "reset"}))
            .await
            .unwrap();
        let after = chrono::Utc::now().timestamp_millis();
        assert_eq!(reset["saved"], json!(true));
        let at = reset["resetAt"].as_i64().unwrap();
        assert!(
            (before..=after).contains(&at),
            "{before} <= {at} <= {after}"
        );
        assert_eq!(reset["settings"]["resetAt"], json!(at));
        assert!(
            reset["text"].as_str().unwrap().contains("not counted"),
            "{reset}"
        );
        let stored: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(
            stored,
            json!({"name": "keep", "budget": {"enabled": false, "monthly": 180.0, "resetAt": at}})
        );

        let undone = ToolHandler::call_tool(
            &mut ax,
            "ax_budget",
            json!({"action": "reset", "undo": true}),
        )
        .await
        .unwrap();
        assert_eq!(undone["saved"], json!(true));
        assert_eq!(undone["resetAt"], Value::Null);
        assert_eq!(undone["settings"]["resetAt"], Value::Null);
        let stored: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(
            stored,
            json!({"name": "keep", "budget": {"enabled": false, "monthly": 180.0}})
        );

        // Undo with nothing to undo succeeds and changes nothing.
        let again = ToolHandler::call_tool(
            &mut ax,
            "ax_budget",
            json!({"action": "reset", "undo": true}),
        )
        .await
        .unwrap();
        assert_eq!(again["saved"], json!(true));
        let unchanged: Value =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(unchanged, stored);
    }

    #[tokio::test]
    async fn budget_reset_rejects_a_bad_undo_and_an_unknown_action_names_the_valid_ones() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lib.rs"), "pub fn f() {}\n").unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        let err = ToolHandler::call_tool(
            &mut ax,
            "ax_budget",
            json!({"action": "reset", "undo": "yes"}),
        )
        .await
        .unwrap_err();
        assert!(err.contains("undo must be true or false"), "{err}");
        assert!(!dir.path().join("ax.json").exists());
        let err = ToolHandler::call_tool(&mut ax, "ax_budget", json!({"action": "wipe"}))
            .await
            .unwrap_err();
        assert!(err.contains("check, set or reset"), "{err}");
        assert!(BUDGET_WRITE_ACTIONS.contains(&"reset"));
    }

    #[test]
    fn budget_month_json_reports_the_reset_and_the_spend_before_it() {
        let day = |d| chrono::NaiveDate::from_ymd_opt(2026, 11, d).unwrap();
        let settings = ax_usage::BudgetSettings {
            enabled: true,
            monthly: 100.0,
            ..Default::default()
        };
        let mut snapshot = ax_usage::project_budget(
            &settings,
            day(1),
            day(20),
            &[ax_usage::DaySpend {
                date: day(20),
                usd: 4.0,
            }],
        );
        let plain = budget_month_json(&snapshot);
        assert_eq!(plain["spentUsd"], json!(4.0));
        assert_eq!(plain["resetAt"], Value::Null);
        assert_eq!(plain["spentBeforeResetUsd"], json!(0.0));
        assert_eq!(plain["budgetUsd"], json!(100.0));
        assert_eq!(plain["remainingUsd"], json!(96.0));
        assert_eq!(plain["usagePercent"], json!(4.0));
        assert_eq!(plain["workingDays"], json!(21));
        assert_eq!(plain["elapsedWorkingDays"], json!(15));
        assert_eq!(plain["fxKnown"], json!(true));
        snapshot.reset_at_ms = Some(1_795_000_000_000);
        snapshot.spend_before_reset_usd = 10.0;
        let reset = budget_month_json(&snapshot);
        assert_eq!(reset["resetAt"], json!(1_795_000_000_000i64));
        assert_eq!(reset["spentBeforeResetUsd"], json!(10.0));
    }

    #[tokio::test]
    async fn specs_start_empty_and_reject_bad_ids_and_actions() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lib.rs"), "pub fn f() {}\n").unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        let empty = ToolHandler::call_tool(&mut ax, "ax_specs", json!({}))
            .await
            .unwrap();
        assert_eq!(empty["specs"].as_array().map(Vec::len), Some(0));
        for bad in [
            json!({"action": "get", "id": "../x"}),
            json!({"action": "get"}),
            json!({"action": "get", "id": "missing"}),
            json!({"action": "save", "id": "missing"}),
            json!({"action": "approve", "id": "missing"}),
            json!({"action": "drop"}),
        ] {
            assert!(
                ToolHandler::call_tool(&mut ax, "ax_specs", bad.clone())
                    .await
                    .is_err(),
                "{bad}"
            );
        }
    }

    #[tokio::test]
    async fn specs_import_read_save_and_approve_a_project_plan() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lib.rs"), "pub fn f() {}\n").unwrap();
        let plans = dir.path().join(".claude").join("plans");
        std::fs::create_dir_all(&plans).unwrap();
        std::fs::write(
            plans.join("demo-plan.md"),
            "# Demo plan\n\nShip the admin.\n",
        )
        .unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        let imported = ToolHandler::call_tool(&mut ax, "ax_specs", json!({"action": "import"}))
            .await
            .unwrap();
        assert_eq!(imported["imported"], json!(1));
        let listed = ToolHandler::call_tool(&mut ax, "ax_specs", json!({}))
            .await
            .unwrap();
        let spec = &listed["specs"][0];
        let id = spec["id"].as_str().unwrap().to_string();
        let latest = spec["latestVersion"].as_i64().unwrap();
        let got = ToolHandler::call_tool(&mut ax, "ax_specs", json!({"action": "get", "id": id}))
            .await
            .unwrap();
        assert!(got["revisions"][0]["body"]
            .as_str()
            .unwrap()
            .contains("Ship the admin."));
        let saved = ToolHandler::call_tool(
            &mut ax,
            "ax_specs",
            json!({"action": "save", "id": id, "basedOn": latest, "body": "# Demo plan\n\nShip the admin with specs.\n"}),
        )
        .await
        .unwrap();
        let version = saved["version"].as_i64().unwrap();
        assert!(version > latest);
        let approved = ToolHandler::call_tool(
            &mut ax,
            "ax_specs",
            json!({"action": "approve", "id": id, "version": version}),
        )
        .await
        .unwrap();
        assert_eq!(approved["version"], json!(version));
        let after = ToolHandler::call_tool(&mut ax, "ax_specs", json!({}))
            .await
            .unwrap();
        assert_eq!(after["specs"][0]["approvedVersion"], json!(version));
    }

    fn index_call(tool: &str, at_s: i64, tokens: i64) -> ax_usage::SessionCall {
        ax_usage::SessionCall {
            tool: tool.into(),
            summary: None,
            at_ms: at_s * 1000,
            tokens,
            shortened: false,
        }
    }

    #[test]
    fn memory_tokens_split_title_body_tags_and_files() {
        let row = ax_memory::MemoryRow {
            id: "m".into(),
            kind: "decision".into(),
            title: "Use WAL mode".into(),
            body: "SQLite runs in WAL mode so readers never block the writer.".into(),
            tags: vec!["sqlite".into(), "db".into()],
            files: vec![],
            confidence: 1.0,
            source: "mcp".into(),
            enabled: true,
            created_at: 0,
            updated_at: 0,
            tier: "t2".into(),
        };
        let json = memory_tokens_json(&row);
        let part = |key: &str| json[key].as_i64().unwrap_or(-1);
        assert!(part("title") > 0 && part("body") > part("title") && part("tags") > 0);
        assert_eq!(part("files"), 0);
        assert_eq!(part("total"), part("title") + part("body") + part("tags") + part("files"));
    }

    #[test]
    fn session_context_until_counts_calls_up_to_that_second() {
        let calls = [
            index_call("ax_preflight", 1, 700),
            index_call("ax_explore", 2, 300),
            index_call("ax_recall", 3, 50),
        ];
        // A call logged at 2.400 s: the index has its second, 2, so it counts; 3 does not.
        let json = session_context_until_json(&calls, Some(2_400));
        assert_eq!(json["context"]["totalTokens"], json!(1000));
        assert_eq!(json["context"]["calls"], json!(2));
        assert_eq!(json["until"], json!(2_400));
        let all = session_context_until_json(&calls, None);
        assert_eq!(all["context"]["totalTokens"], json!(1050));
        let before = session_context_until_json(&calls, Some(500));
        assert_eq!(before["context"]["calls"], json!(0));
    }

    #[test]
    fn session_context_json_carries_parts_tools_and_the_text_line() {
        let mut big = index_call("ax_explore", 3, 9000);
        big.shortened = true;
        let calls = [
            index_call("ax_preflight", 1, 700),
            index_call("ax_skill", 2, 50),
            big,
            index_call("user_prompt", 4, 40),
        ];
        let context = ax_usage::session_context(&calls);
        let json = session_context_json(&context);
        assert_eq!(json["totalTokens"], json!(9750));
        assert_eq!(json["calls"], json!(3));
        assert_eq!(json["shortenedCalls"], json!(1));
        assert_eq!(
            json["parts"][0],
            json!({
                "id": "code", "label": "Code graph", "tokens": 9000, "calls": 1,
                "tools": [{ "tool": "ax_explore", "tokens": 9000, "calls": 1 }],
            })
        );
        assert_eq!(json["parts"][1]["id"], json!("policy"));
        assert_eq!(json["parts"][1]["tools"][1], json!({ "tool": "ax_skill", "tokens": 50, "calls": 1 }));
        assert_eq!(json["parts"].as_array().map(Vec::len), Some(2));
        assert_eq!(
            session_context_line(&context),
            "Context from ax: 9750 tokens over 3 calls.\n"
        );
        let empty = session_context_json(&ax_usage::session_context(&[]));
        assert_eq!(
            empty,
            json!({ "totalTokens": 0, "calls": 0, "shortenedCalls": 0, "parts": [] })
        );
    }

    #[test]
    fn list_carries_context_tokens_only_for_sessions_with_calls() {
        assert_eq!(list_context_tokens(&[]), None);
        assert_eq!(list_context_tokens(&[index_call("user_prompt", 1, 40)]), None);
        let calls = [index_call("ax_preflight", 1, 700), index_call("ax_node", 2, 200)];
        assert_eq!(list_context_tokens(&calls), Some(900));
        assert_eq!(list_context_tokens(&[index_call("ax_guard", 1, 0)]), Some(0));
    }

    #[test]
    fn session_turns_json_carries_context_tokens_per_turn() {
        let calls = [
            index_call("ax_preflight", 100, 700),
            index_call("ax_guard", 101, 0),
            index_call("user_prompt", 200, 40),
            index_call("ax_guard", 201, 0),
        ];
        let turns = ax_usage::group_session_calls(&calls);
        let json = session_turns_json(&turns, &[], 999_000_000);
        assert!(json[0].get("contextTokens").is_none(), "a turn without tokens has no field");
        assert_eq!(json[1]["contextTokens"], json!(700));
    }

    #[test]
    fn sessions_without_notes_are_listed_by_their_latest_activity() {
        let stored = vec![ax_usage::StoredWorkingContext {
            chat: "axs_notes".into(),
            context: ax_usage::WorkingContext::default(),
            updated_at: 100,
        }];
        let active = vec![
            ax_usage::ProjectSessionActivity {
                session_id: "axs_busy".into(),
                last_at_ms: 500_000,
                events: 29,
            },
            ax_usage::ProjectSessionActivity {
                session_id: "axs_notes".into(),
                last_at_ms: 200_000,
                events: 3,
            },
        ];
        let merged = merge_sessions(&stored, &active);
        let ids: Vec<&str> = merged.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["axs_busy", "axs_notes"]);
        assert!(merged[0].stored.is_none());
        assert_eq!((merged[1].last_ms, merged[1].events), (200_000, 3));
        assert!(merged[1].stored.is_some());
    }

    #[test]
    fn insights_keep_only_the_largest_communities_when_asked() {
        let mut obj = json!({"numCommunities": 3, "communities": [
            {"communityId": 1, "size": 5}, {"communityId": 2, "size": 50}, {"communityId": 3, "size": 9}
        ]});
        limit_communities(obj.as_object_mut().unwrap(), 2);
        let ids: Vec<u64> = obj["communities"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["communityId"].as_u64().unwrap())
            .collect();
        assert_eq!(ids, vec![2, 3]);
        assert_eq!(obj["numCommunities"], json!(3));
        assert_eq!(obj["communitiesTruncated"], json!(true));
        let mut small = json!({"communities": [{"size": 1}]});
        limit_communities(small.as_object_mut().unwrap(), 5);
        assert!(small.get("communitiesTruncated").is_none());
    }

    #[test]
    fn policy_item_ids_stay_inside_the_policy_folder() {
        for good in ["english-only", "a", "Rule_1.v2", &"x".repeat(128)] {
            assert!(policy_item_id(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "..",
            "../x",
            "a/b",
            "a\\b",
            " lead",
            "trail ",
            "a\nb",
            &"x".repeat(129),
        ] {
            assert!(policy_item_id(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn only_plain_project_items_are_writable() {
        let item = |scope: &str, root: Option<&str>| ManagedItem {
            scope: scope.into(),
            root_id: root.map(str::to_owned),
            source: None,
            value: Value::Null,
        };
        assert!(writable_project_item(PolicyKind::Rule, "r", &item("project", None)).is_ok());
        assert!(writable_project_item(PolicyKind::Rule, "r", &item("project", Some(""))).is_ok());
        for scope in ["company", "private", "workspace"] {
            let err =
                writable_project_item(PolicyKind::Skill, "s", &item(scope, None)).unwrap_err();
            assert!(err.contains("only project scope"), "{err}");
        }
        assert!(
            writable_project_item(PolicyKind::Rule, "r", &item("project", Some("team"))).is_err()
        );
    }

    #[tokio::test]
    async fn policy_manage_runs_on_stdio_and_refuses_bad_input() {
        let dir = tempfile::tempdir().unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        let save = json!({
            "action": "save",
            "kind": "skill",
            "item": {"frontmatter": {"name": "local-managed", "description": "d"}, "body": "Local body."}
        });
        let saved = ToolHandler::call_tool(&mut ax, "ax_policy_manage", save)
            .await
            .unwrap();
        assert_eq!(saved["ok"], true);
        assert_eq!(saved["item"]["frontmatter"]["scope"], "project");
        let listed = ToolHandler::call_tool(&mut ax, "ax_skill", json!({}))
            .await
            .unwrap();
        assert!(listed["skills"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["name"] == "local-managed" && s.get("body").is_none()));
        for bad in [
            json!({"action":"save","kind":"skill","item":{"frontmatter":{"name":"g","description":"d","scope":"company"},"body":"x"}}),
            json!({"action":"save","kind":"rule","item":{"frontmatter":{"id":"g","level":"INFO","rootId":"team"},"body":"x"}}),
            json!({"action":"get","kind":"rule","id":"x","rootId":"team"}),
            json!({"action":"get","kind":"rule","id":"../x"}),
            json!({"action":"get","kind":"other","id":"x"}),
        ] {
            assert!(
                ToolHandler::call_tool(&mut ax, "ax_policy_manage", bad.clone())
                    .await
                    .is_err(),
                "{bad}"
            );
        }
        let deleted = ToolHandler::call_tool(
            &mut ax,
            "ax_policy_manage",
            json!({"action":"delete","kind":"skill","id":"local-managed"}),
        )
        .await
        .unwrap();
        assert_eq!(deleted["ok"], true);
        assert!(
            ToolHandler::call_tool(&mut ax, "ax_skill", json!({"name":"local-managed"}))
                .await
                .is_err()
        );
    }

    async fn manage_tool(ax: &mut Ax, args: Value) -> Result<Value, String> {
        ToolHandler::call_tool(ax, "ax_policy_manage", args).await
    }

    fn agent_save(description: &str) -> Value {
        json!({
            "action": "save",
            "kind": "agent",
            "item": {
                "frontmatter": {
                    "name": "spec-validator",
                    "description": description,
                    "tools": "Read, Grep, Glob",
                    "model": "sonnet",
                    "maxTurns": 30,
                    "color": "blue"
                },
                "body": "You are a validator."
            }
        })
    }

    /// SPEC-1B A1, A2, A5 to A9.
    #[tokio::test]
    async fn policy_manage_handles_agents_like_rules_and_skills() {
        let dir = tempfile::tempdir().unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        let saved = ToolHandler::call_tool(&mut ax, "ax_policy_manage", agent_save("Validates."))
            .await
            .unwrap();
        assert_eq!(saved["text"], "agent spec-validator created");
        assert_eq!(saved["ok"], true);
        assert_eq!(saved["kind"], "agent");
        assert_eq!(saved["id"], "spec-validator");
        let fm = &saved["item"]["frontmatter"];
        assert_eq!(fm["tools"], "Read, Grep, Glob");
        assert_eq!(fm["model"], "sonnet");
        assert_eq!(fm["maxTurns"], 30);
        assert_eq!(fm["color"], "blue");
        assert_eq!(fm["scope"], "project");
        assert_eq!(saved["item"]["body"], "You are a validator.");
        let file = dir.path().join(".agents/agents/spec-validator.md");
        let on_disk = std::fs::read_to_string(&file).unwrap();
        assert_eq!(saved["item"]["raw"], on_disk);
        assert!(on_disk.contains("color: blue"), "{on_disk}");

        let again =
            ToolHandler::call_tool(&mut ax, "ax_policy_manage", agent_save("Another description."))
                .await
                .unwrap();
        assert_eq!(again["text"], "agent spec-validator updated");
        assert_eq!(std::fs::read_dir(dir.path().join(".agents/agents")).unwrap().count(), 1);
        assert!(std::fs::read_to_string(&file).unwrap().contains("Another description."));

        let got = manage_tool(&mut ax, json!({"action":"get","kind":"agent","id":"spec-validator"}))
            .await
            .unwrap();
        assert_eq!(got["item"]["frontmatter"]["color"], "blue");
        assert_eq!(got["item"]["frontmatter"]["description"], "Another description.");

        // A6: other scopes and roots, with the messages rules and skills give.
        let mut company = agent_save("d");
        company["item"]["frontmatter"]["scope"] = json!("company");
        assert_eq!(
            manage_tool(&mut ax, company).await.unwrap_err(),
            "only project scope can be saved here"
        );
        let mut rooted = agent_save("d");
        rooted["item"]["frontmatter"]["rootId"] = json!("team");
        assert_eq!(
            manage_tool(&mut ax, rooted).await.unwrap_err(),
            "rootId is not accepted; only project scope can be saved"
        );
        assert_eq!(
            manage_tool(&mut ax, json!({"action":"get","kind":"agent","id":"spec-validator","rootId":"team"}))
                .await
                .unwrap_err(),
            "rootId is not accepted; only project scope can be managed"
        );

        // A3, A4: refused input writes no file.
        for (key, value, message) in [
            ("name", json!(""), ax_policy::AGENT_NAME_RULE),
            ("name", json!("Has Upper"), ax_policy::AGENT_NAME_RULE),
            ("name", json!("a".repeat(65)), ax_policy::AGENT_NAME_RULE),
            ("description", Value::Null, "description is required"),
            ("maxTurns", json!(0), "maxTurns must be a positive whole number"),
            ("maxTurns", json!("many"), "maxTurns must be a positive whole number"),
        ] {
            let mut bad = agent_save("d");
            bad["item"]["frontmatter"]["name"] = json!("refused");
            bad["item"]["frontmatter"][key] = value;
            assert_eq!(manage_tool(&mut ax, bad).await.unwrap_err(), message, "{key}");
        }
        assert_eq!(std::fs::read_dir(dir.path().join(".agents/agents")).unwrap().count(), 1);

        // A8: disabled, the file stays with enabled: false.
        let off = manage_tool(
            &mut ax,
            json!({"action":"set_enabled","kind":"agent","id":"spec-validator","enabled":false}),
        )
        .await
        .unwrap();
        assert_eq!(off["text"], "agent spec-validator disabled");
        assert_eq!(off["item"]["frontmatter"]["enabled"], false);
        assert!(std::fs::read_to_string(&file).unwrap().contains("enabled: false"));

        // A7: a name that does not exist.
        for args in [
            json!({"action":"get","kind":"agent","id":"nobody"}),
            json!({"action":"set_enabled","kind":"agent","id":"nobody","enabled":true}),
            json!({"action":"delete","kind":"agent","id":"nobody"}),
        ] {
            assert_eq!(manage_tool(&mut ax, args).await.unwrap_err(), "agent not found: nobody");
        }

        // A9: delete, and a second delete.
        let delete = json!({"action":"delete","kind":"agent","id":"spec-validator"});
        let deleted = manage_tool(&mut ax, delete.clone()).await.unwrap();
        assert_eq!(deleted["text"], "agent spec-validator deleted");
        assert!(!file.exists());
        assert_eq!(
            manage_tool(&mut ax, delete).await.unwrap_err(),
            "agent not found: spec-validator"
        );
        assert!(manage_tool(&mut ax, json!({"action":"import","kind":"rule","id":"x"}))
            .await
            .is_err());
    }

    /// SPEC-1B A10, A11, C1, C4 to C6 through the tools.
    #[tokio::test]
    async fn ax_agents_lists_without_bodies_and_gets_one_with_its_body() {
        let dir = tempfile::tempdir().unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        let empty = ToolHandler::call_tool(&mut ax, "ax_agents", json!({})).await.unwrap();
        assert_eq!(empty["agents"], json!([]));
        assert_eq!(empty["unmanaged"], json!([]));

        std::fs::create_dir_all(dir.path().join(".claude/agents")).unwrap();
        std::fs::write(
            dir.path().join(".claude/agents/website-maintainer.md"),
            "---\nname: website-maintainer\ndescription: Keeps the site right.\n---\n\nYou maintain the site.\n",
        )
        .unwrap();
        let saved = ToolHandler::call_tool(&mut ax, "ax_policy_manage", agent_save("Validates."))
            .await
            .unwrap();
        assert_eq!(saved["export"]["state"], "written");
        assert!(dir.path().join(".claude/agents/spec-validator.md").is_file());

        let listed = ToolHandler::call_tool(&mut ax, "ax_agents", json!({})).await.unwrap();
        let agents = listed["agents"].as_array().unwrap();
        assert_eq!(agents.len(), 1);
        let row = &agents[0];
        assert_eq!(row["name"], "spec-validator");
        assert_eq!(row["description"], "Validates.");
        assert_eq!(row["model"], "sonnet");
        assert_eq!(row["tools"], "Read, Grep, Glob");
        assert_eq!(row["enabled"], true);
        assert_eq!(row["scope"], "project");
        assert_eq!(row["export"]["state"], "written");
        assert_eq!(row["export"]["path"], ".claude/agents/spec-validator.md");
        assert!(row.get("body").is_none(), "no bodies in the list");
        assert_eq!(
            listed["unmanaged"],
            json!([{ "name": "website-maintainer", "path": ".claude/agents/website-maintainer.md" }])
        );
        assert!(listed["text"].as_str().unwrap().contains("spec-validator"));

        let one = ToolHandler::call_tool(&mut ax, "ax_agents", json!({"name":"spec-validator"}))
            .await
            .unwrap();
        assert_eq!(one["body"], "You are a validator.");
        assert_eq!(one["name"], "spec-validator");
        assert_eq!(
            ToolHandler::call_tool(&mut ax, "ax_agents", json!({"name":"nobody"}))
                .await
                .unwrap_err(),
            "agent not found: nobody"
        );

        // A file edited by hand is a conflict, said in the answer and in the list.
        std::fs::write(dir.path().join(".claude/agents/spec-validator.md"), "mine").unwrap();
        let conflict = ToolHandler::call_tool(&mut ax, "ax_policy_manage", agent_save("Changed."))
            .await
            .unwrap();
        assert_eq!(conflict["export"]["state"], "conflict");
        assert!(conflict["text"].as_str().unwrap().contains(".claude/agents/spec-validator.md"));
        let listed = ToolHandler::call_tool(&mut ax, "ax_agents", json!({})).await.unwrap();
        assert_eq!(listed["agents"][0]["export"]["state"], "conflict");
        assert_eq!(
            std::fs::read_to_string(dir.path().join(".claude/agents/spec-validator.md")).unwrap(),
            "mine"
        );

        // Import takes over the unmanaged file; a second import is refused.
        let import = json!({"action":"import","kind":"agent","id":"website-maintainer"});
        let imported = ToolHandler::call_tool(&mut ax, "ax_policy_manage", import.clone())
            .await
            .unwrap();
        assert_eq!(imported["text"], "agent website-maintainer imported");
        assert_eq!(imported["item"]["body"], "You maintain the site.");
        assert!(dir.path().join(".agents/agents/website-maintainer.md").is_file());
        let listed = ToolHandler::call_tool(&mut ax, "ax_agents", json!({})).await.unwrap();
        assert_eq!(listed["unmanaged"], json!([]));
        assert_eq!(listed["agents"].as_array().unwrap().len(), 2);
        assert!(ToolHandler::call_tool(&mut ax, "ax_policy_manage", import)
            .await
            .is_err());
        for bad in ["../x", "a/b"] {
            assert!(ToolHandler::call_tool(
                &mut ax,
                "ax_policy_manage",
                json!({"action":"import","kind":"agent","id":bad})
            )
            .await
            .is_err());
        }
    }

    /// SPEC-1B P6: an agent is not matched to a prompt and adds nothing to preflight.
    #[tokio::test]
    async fn preflight_is_unchanged_by_agents() {
        let dir = tempfile::tempdir().unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        let prompt = json!({ "prompt": "check the implementation against the specification" });
        let ids = |value: &Value, list: &str, key: &str| -> Vec<String> {
            value[list]
                .as_array()
                .map(|rows| {
                    rows.iter()
                        .filter_map(|row| row[key].as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default()
        };
        let before = ToolHandler::call_tool(&mut ax, "ax_preflight", prompt.clone())
            .await
            .unwrap();
        let mut save = agent_save("Checks the implementation against the specification, marker-zq7.");
        save["item"]["body"] = json!("Agent body marker-zq8.");
        ToolHandler::call_tool(&mut ax, "ax_policy_manage", save)
            .await
            .unwrap();
        let after = ToolHandler::call_tool(&mut ax, "ax_preflight", prompt)
            .await
            .unwrap();
        assert_eq!(ids(&before, "rules", "id"), ids(&after, "rules", "id"));
        assert_eq!(ids(&before, "skills", "name"), ids(&after, "skills", "name"));
        let text = after.to_string();
        for marker in ["marker-zq7", "marker-zq8", "spec-validator"] {
            assert!(!text.contains(marker), "{marker} in {text}");
        }
    }

    #[tokio::test]
    async fn policy_lists_carry_resolved_groups_and_catalog() {
        let dir = tempfile::tempdir().unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        for save in [
            json!({"action":"save","kind":"rule","item":{"frontmatter":{"id":"english-only","level":"WARNING","alwaysApply":true},"body":"English."}}),
            json!({"action":"save","kind":"skill","item":{"frontmatter":{"name":"startup","description":"d"},"body":"Start."}}),
        ] {
            ToolHandler::call_tool(&mut ax, "ax_policy_manage", save)
                .await
                .unwrap();
        }
        let rules = ToolHandler::call_tool(&mut ax, "ax_rules", json!({}))
            .await
            .unwrap();
        let rule = rules["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == "english-only")
            .cloned()
            .unwrap();
        assert_eq!(rule["group"], "conventions");
        assert!(rules["groups"].as_array().is_some_and(|g| g.len() > 1));
        let skills = ToolHandler::call_tool(&mut ax, "ax_skill", json!({}))
            .await
            .unwrap();
        assert!(skills["skills"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["name"] == "startup" && s["group"] == "session-protocol"));
        assert!(skills["groups"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["id"] == "ungrouped" && g["label"] == "Ungrouped"));
    }

    #[test]
    fn node_opts_default_to_full_source_for_few_symbols() {
        let (name, opts) = node_opts_from_params(&json!({ "name": "choose_stacks_for_init" }));
        assert_eq!(name, "choose_stacks_for_init");
        assert_eq!(opts.limit, Some(3));
        assert_eq!(opts.depth, Some(1));
        assert_eq!(opts.include_code, Some(true));
        assert_eq!(opts.max_lines_per_snippet, Some(NODE_MAX_LINES));
        assert_eq!(opts.max_source_chars, Some(NODE_MAX_SOURCE_CHARS));
        const { assert!(NODE_MAX_LINES >= 400 && NODE_MAX_SOURCE_CHARS >= 20_000) };
    }

    #[test]
    fn node_opts_accept_symbol_alias_and_overrides() {
        let (name, opts) = node_opts_from_params(&json!({
            "symbol": "detect", "limit": 1, "maxLinesPerSnippet": 50, "maxSourceChars": 999
        }));
        assert_eq!(name, "detect");
        assert_eq!(opts.limit, Some(1));
        assert_eq!(opts.max_lines_per_snippet, Some(50));
        assert_eq!(opts.max_source_chars, Some(999));
    }

    #[test]
    fn node_schema_says_it_returns_source() {
        let tool = extra_tools()
            .into_iter()
            .find(|t| t["name"] == "ax_node")
            .unwrap();
        let desc = tool["description"].as_str().unwrap();
        assert!(desc.contains("full numbered source"), "{desc}");
        assert!(tool["inputSchema"]["properties"]
            .get("maxLinesPerSnippet")
            .is_some());
    }

    #[test]
    fn server_instructions_steer_gaps_back_to_the_graph() {
        let s = server_instructions(true);
        assert!(s.contains("ax_node returns the full numbered source"));
        assert!(s.contains("do not Read"));
    }

    #[test]
    fn diagnostics_from_params_empty_without_diagnostics_key() {
        assert!(diagnostics_from_params(&json!({})).is_empty());
    }

    const NOW_MS: i64 = 1_790_000_000_000;

    /// An initialised project with one turn memory that changed `src/a.rs`.
    async fn project_with_turn(outcome: &str) -> (tempfile::TempDir, Ax) {
        let dir = tempfile::tempdir().unwrap();
        let ax = Ax::init(dir.path()).await.unwrap();
        let record = ax_memory::TurnRecord {
            id: "turn-a".into(),
            title: "Fix the dropdown".into(),
            body: format!(
                "Fix the dropdown\n\nFiles: src/a.rs{}{outcome}",
                ax_memory::OUTCOME_MARKER
            ),
            files: vec!["src/a.rs".into()],
        };
        ax_memory::save_turn(ax.db_pool(), &record, NOW_MS)
            .await
            .unwrap();
        (dir, ax)
    }

    async fn preflight_inject(ax: &mut Ax, params: Value) -> String {
        let out = ToolHandler::call_tool(ax, "ax_preflight", params)
            .await
            .unwrap();
        out["inject"].as_str().unwrap_or_default().to_string()
    }

    #[tokio::test]
    async fn r1_preflight_injects_turns_that_changed_an_open_file() {
        let _env = crate::test_env::shared().await;
        let (dir, mut ax) = project_with_turn("Fixed it, 11 languages load.").await;
        let open = ax.project_root().join("src/a.rs");
        let inject = preflight_inject(
            &mut ax,
            json!({ "prompt": "zzz", "files": [open.to_string_lossy()] }),
        )
        .await;
        assert!(inject.contains("<ax_turn_history>"), "{inject}");
        assert!(inject.contains("Fix the dropdown"), "{inject}");
        assert!(inject.contains("Fixed it, 11 languages load."), "{inject}");

        let relative =
            preflight_inject(&mut ax, json!({ "prompt": "zzz", "files": ["src/a.rs"] })).await;
        assert!(relative.contains("<ax_turn_history>"), "{relative}");

        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/a.rs"), "fn a() {}\n").unwrap();
        let uncanonical = dir.path().join("src/a.rs");
        let inject = preflight_inject(
            &mut ax,
            json!({ "prompt": "zzz", "files": [uncanonical.to_string_lossy()] }),
        )
        .await;
        assert!(inject.contains("<ax_turn_history>"), "{inject}");
    }

    #[tokio::test]
    async fn r2_preflight_without_related_turns_has_no_block() {
        let _env = crate::test_env::shared().await;
        let (_dir, mut ax) = project_with_turn("Done.").await;
        let inject = preflight_inject(
            &mut ax,
            json!({ "prompt": "zzz", "files": ["src/other.rs"] }),
        )
        .await;
        assert!(!inject.contains("<ax_turn_history>"), "{inject}");
        assert!(!inject.contains("ax_history"), "{inject}");
    }

    #[tokio::test]
    async fn h2_history_question_points_the_agent_to_ax_history() {
        let _env = crate::test_env::shared().await;
        let (_dir, mut ax) = project_with_turn("Done.").await;
        let inject = preflight_inject(
            &mut ax,
            json!({ "prompt": "wanneer heb ik de review-taal aangepast?" }),
        )
        .await;
        assert!(inject.contains("<ax_history_hint>"), "{inject}");
        assert!(inject.contains("call ax_history"), "{inject}");
    }

    #[tokio::test]
    async fn ax_history_lists_turns_and_gives_one_in_full_by_id() {
        let _env = crate::test_env::shared().await;
        let outcome = "o".repeat(5_000);
        let (_dir, mut ax) = project_with_turn(&outcome).await;
        let listed = ToolHandler::call_tool(&mut ax, "ax_history", json!({ "query": "src/a.rs" }))
            .await
            .unwrap();
        let text = listed["text"].as_str().unwrap();
        assert!(
            text.contains("turn-a") && text.contains("Fix the dropdown"),
            "{text}"
        );
        assert!(
            text.contains(&"o".repeat(600)) && !text.contains(&"o".repeat(601)),
            "cut at 600"
        );
        assert_eq!(listed["count"], 1);

        let full = ToolHandler::call_tool(&mut ax, "ax_history", json!({ "id": "turn-a" }))
            .await
            .unwrap();
        assert!(full["text"].as_str().unwrap().contains(&outcome));

        let missing = ToolHandler::call_tool(&mut ax, "ax_history", json!({ "id": "nope" }))
            .await
            .unwrap();
        assert!(
            missing["text"].as_str().unwrap().contains("No turn memory"),
            "{missing}"
        );
    }

    #[tokio::test]
    async fn ax_history_since_filters_and_rejects_bad_dates() {
        let _env = crate::test_env::shared().await;
        let (_dir, mut ax) = project_with_turn("Done.").await;
        let later = ToolHandler::call_tool(
            &mut ax,
            "ax_history",
            json!({ "query": "src/a.rs", "since": "2026-09-23" }),
        )
        .await
        .unwrap();
        assert_eq!(later["count"], 0, "{later}");
        let earlier = ToolHandler::call_tool(
            &mut ax,
            "ax_history",
            json!({ "query": "src/a.rs", "since": "2026-09-01" }),
        )
        .await
        .unwrap();
        assert_eq!(earlier["count"], 1, "{earlier}");

        let bad = ToolHandler::call_tool(
            &mut ax,
            "ax_history",
            json!({ "query": "x", "since": "24-09" }),
        )
        .await;
        assert!(bad.unwrap_err().contains("YYYY-MM-DD"));
        let empty = ToolHandler::call_tool(&mut ax, "ax_history", json!({})).await;
        assert!(empty.unwrap_err().contains("query"));
    }

    #[tokio::test]
    async fn ax_history_is_in_the_default_catalog() {
        let names = tool_names(&ToolHandler::list_tools(false).await);
        assert!(names.contains(&"ax_history".to_string()), "{names:?}");
    }

    #[test]
    fn server_text_and_seeds_share_the_conversation_cache_sentence() {
        for has_policy in [true, false] {
            let text = server_instructions(has_policy);
            assert!(
                text.contains(ax_policy::CONVERSATION_CACHE_SENTENCE),
                "instructions({has_policy})"
            );
            assert!(text.contains("<ax_session_context>") && text.contains("fresh: true"));
        }
        assert!(CONTEXT_CACHE_LINE.contains("After compaction or reset"));
        assert!(CONTEXT_CACHE_LINE.contains("ax_expand"));
        assert!(CONTEXT_CACHE_LINE.contains("known_context"));
        assert!(CONTEXT_CACHE_LINE.contains("fresh: true"));
    }

    #[tokio::test]
    async fn cacheable_tools_advertise_fresh_and_others_do_not() {
        let listed = ToolHandler::list_tools(true).await;
        let tools = listed["tools"].as_array().unwrap();
        let schema_has_fresh = |name: &str| {
            tools
                .iter()
                .find(|t| t["name"] == name)
                .map(|t| t["inputSchema"]["properties"].get("fresh").is_some())
        };
        assert_eq!(schema_has_fresh("ax_node"), Some(true));
        assert_eq!(schema_has_fresh("ax_explore"), Some(true));
        assert_eq!(schema_has_fresh("ax_search"), Some(true));
        assert_eq!(schema_has_fresh("ax_preflight"), Some(false));
        assert_eq!(schema_has_fresh("ax_guard"), Some(false));
    }

    #[tokio::test]
    async fn session_is_advertised_where_chat_state_is_read() {
        let listed = ToolHandler::list_tools(true).await;
        let tools = listed["tools"].as_array().unwrap();
        let session_type = |name: &str| {
            tools.iter().find(|t| t["name"] == name).map(|t| {
                t["inputSchema"]["properties"]["session"]["type"].as_str() == Some("string")
            })
        };
        for name in [
            "ax_preflight",
            "ax_session",
            "ax_durable",
            "ax_node",
            "ax_explore",
            "ax_search",
            "ax_callers",
        ] {
            assert_eq!(session_type(name), Some(true), "{name}");
        }
        assert_eq!(session_type("ax_guard"), Some(false));
        assert_eq!(session_type("ax_sync"), Some(false));
        let preflight = tools.iter().find(|t| t["name"] == "ax_preflight").unwrap();
        assert_eq!(
            preflight["inputSchema"]["properties"]["known_context"]["type"],
            "string"
        );
    }

    fn rule_ids(rules: &Value) -> Vec<String> {
        rules["rules"]
            .as_array()
            .map(|a| a.iter().filter_map(|r| r["id"].as_str().map(str::to_string)).collect())
            .unwrap_or_default()
    }

    #[tokio::test]
    async fn seeding_switches_bundled_items_in_and_out_of_context() {
        let dir = tempfile::tempdir().unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        let list = ToolHandler::call_tool(&mut ax, "ax_seeding", json!({})).await.unwrap();
        assert_eq!(list["counts"]["rulesEnabled"], 0, "a new project is clean");
        assert_eq!(list["counts"]["skillsEnabled"], 0);
        let startup = ToolHandler::call_tool(&mut ax, "ax_skill", json!({"name": "startup"}))
            .await
            .unwrap();
        assert_eq!(startup["core"], true, "{startup}");

        let plan = ToolHandler::call_tool(
            &mut ax,
            "ax_seeding",
            json!({"action": "plan", "enable": ["skill:startup", "rule:utf8-no-bom"]}),
        )
        .await
        .unwrap();
        assert_eq!(plan["applied"], false);
        assert!(!dir.path().join(".agents/skills/startup").exists(), "plan writes nothing");

        let applied = ToolHandler::call_tool(
            &mut ax,
            "ax_seeding",
            json!({"action": "apply", "enable": ["skill:startup", "rule:utf8-no-bom"]}),
        )
        .await
        .unwrap();
        assert_eq!(applied["applied"], true, "{applied}");
        let startup = ToolHandler::call_tool(&mut ax, "ax_skill", json!({"name": "startup"}))
            .await
            .unwrap();
        assert!(startup.get("core").is_none(), "the real skill is served: {startup}");
        let rules = ToolHandler::call_tool(&mut ax, "ax_rules", json!({})).await.unwrap();
        assert!(rule_ids(&rules).iter().any(|id| id == "utf8-no-bom"), "{rules}");

        ToolHandler::call_tool(
            &mut ax,
            "ax_seeding",
            json!({"action": "apply", "disable": ["skill:startup", "rule:utf8-no-bom"]}),
        )
        .await
        .unwrap();
        let rules = ToolHandler::call_tool(&mut ax, "ax_rules", json!({})).await.unwrap();
        assert!(
            !rule_ids(&rules).iter().any(|id| id == "utf8-no-bom"),
            "a disabled rule leaks: {:?}",
            rule_ids(&rules)
        );
        let startup = ToolHandler::call_tool(&mut ax, "ax_skill", json!({"name": "startup"}))
            .await
            .unwrap();
        assert_eq!(startup["core"], true);

        let exported = ToolHandler::call_tool(&mut ax, "ax_seeding", json!({"action": "export"}))
            .await
            .unwrap();
        assert_eq!(exported["format"], "ax-seeding");
        assert!(ToolHandler::call_tool(&mut ax, "ax_seeding", json!({"action": "nope"}))
            .await
            .is_err());
        assert!(ToolHandler::call_tool(
            &mut ax,
            "ax_seeding",
            json!({"action": "apply", "enable": ["rule:not-bundled"]})
        )
        .await
        .is_err());
    }
}

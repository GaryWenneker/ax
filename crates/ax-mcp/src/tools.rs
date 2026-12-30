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

use crate::tool_schemas::{
    advertise_fresh, capture_tool, explore_tool, extra_tools, guard_tool, preflight_tool,
    rules_tool, skill_tool,
};

pub struct ToolHandler;

/// The run this process works for and what the attributable tables hold
/// now, or `None` outside a run. Only a process that carries a run's
/// variables (`AX_RUN_TOKEN`, `AX_RUN_ID`) is asked, so the owner's own
/// server pays nothing; the run is then confirmed by the gate (its token,
/// its process group, or an active run's id).
#[cfg(feature = "orchestration")]
async fn run_write_window(
    pool: &sqlx::SqlitePool,
) -> Option<(String, ax_orchestrator::sources::WriteWindow)> {
    if std::env::var_os(ax_orchestrator::gate::TOKEN_VAR).is_none()
        && std::env::var_os("AX_RUN_ID").is_none()
    {
        return None;
    }
    let identity = ax_orchestrator::gate::detect_local(Some(pool)).await;
    let run = identity.run_id()?.to_string();
    let window = ax_orchestrator::sources::WriteWindow::open(pool)
        .await
        .ok()?;
    Some((run, window))
}

impl ToolHandler {
    pub async fn list_tools(project_has_policy: bool) -> Value {
        Self::list_tools_for(
            project_has_policy,
            crate::tool_filter::resolve_tool_allowlist(),
        )
    }

    /// `tools/list` for one value of `AX_MCP_TOOLS` (see `tool_filter`).
    pub(crate) fn list_tools_for(
        project_has_policy: bool,
        allowlist: Option<std::collections::HashSet<String>>,
    ) -> Value {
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
        // Reaches every tool the list leaves out; it takes none of the shared arguments.
        tools.push(crate::any_tool::definition());
        // Default: core tools only. Extras via AX_MCP_TOOLS=all|name,name.
        // Unlisted tools remain callable (call_tool is not filtered).
        let lean = crate::tool_filter::is_lean(&allowlist);
        crate::tool_filter::filter_tools_list_with(&mut tools, allowlist);
        if lean {
            crate::lean_catalog::shorten(&mut tools);
        }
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

    /// Run one tool. In an MCP server an agent run started, what the call
    /// writes to specs, plans, approvals and memory is attributed to that
    /// run, so the events it causes cannot trigger its own agent again
    /// (SPEC-09 C5).
    #[cfg(feature = "orchestration")]
    pub async fn call_tool(ax: &mut Ax, name: &str, params: Value) -> Result<Value, String> {
        let window = run_write_window(ax.db_pool()).await;
        // Boxed: the tool futures are large, and holding one inline next to
        // the write window deepens every caller's stack.
        let result = Box::pin(Self::dispatch_tool(ax, name, params)).await;
        if let Some((run, window)) = window {
            if let Err(error) = window.attribute(ax.db_pool(), &run).await {
                tracing::warn!("the writes of run {run} were not attributed: {error}");
            }
        }
        result
    }

    /// Run one tool. Built without the `orchestration` feature there are no
    /// agent runs, so no write is attributed to one.
    #[cfg(not(feature = "orchestration"))]
    pub async fn call_tool(ax: &mut Ax, name: &str, params: Value) -> Result<Value, String> {
        Box::pin(Self::dispatch_tool(ax, name, params)).await
    }

    async fn dispatch_tool(ax: &mut Ax, name: &str, params: Value) -> Result<Value, String> {
        crate::request_context::validate(ax.project_root(), &params)?;
        if matches!(name, "ax_preflight" | "ax_session") {
            register_chat_session(ax.project_root(), &params).await;
        }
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
            "ax_project_memory" => project_memory_tool(ax, params),
            "ax_artifact" => crate::intel_tool::artifact_call(ax.project_root(), &params),
            "ax_intel" => {
                crate::intel_tool::intel_call(ax.project_root(), Some(ax.db_pool()), &params).await
            }
            "ax_sessions" => sessions_tool(ax, params).await,
            "ax_delivery" => crate::delivery_tool::tool(ax, params).await,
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
                let mut text = format_search_results_text(&format!("Search: {query}"), &results);
                if results.is_empty() {
                    if let Some(line) =
                        crate::checkout_note::elsewhere_for(ax.project_root(), query).await
                    {
                        text = format!("{text}\n{line}");
                    }
                }
                let mut out = json!({ "text": text, "results": results });
                // By meaning as well, when asked: an active embedding model ranks symbols.
                if params.get("semantic").and_then(Value::as_bool) == Some(true) {
                    let limit = capped_limit(&params, 20, MAX_SEARCH_LIMIT);
                    crate::code_meaning::attach(ax, query, limit, &mut out).await;
                }
                Ok(out)
            }
            "ax_status" => status(ax).await,
            "ax_budget" => budget_tool(ax, params).await,
            "ax_offline" => crate::offline_tool::offline_tool(ax, params).await,
            "ax_bridge" => crate::bridge_tool::bridge_tool(ax, params).await,
            "ax_logs" => logs_tool(ax, params).await,
            #[cfg(feature = "orchestration")]
            "ax_settings" => {
                // An MCP server an agent run started is part of that run.
                let identity = ax_orchestrator::gate::detect_local(Some(ax.db_pool())).await;
                let out =
                    crate::settings_tool::settings_tool_as(ax.project_root(), &params, &identity)?;
                crate::settings_tool::audit_orchestration_changes(
                    ax.db_pool(),
                    &identity,
                    &params,
                    &out,
                )
                .await;
                Ok(out)
            }
            #[cfg(not(feature = "orchestration"))]
            "ax_settings" => crate::settings_tool::settings_tool_local(ax.project_root(), &params),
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
                    // The child is a session of its own from here on: listed, found
                    // by id, and it names the session it came from.
                    let parent = ax_usage::get_session(ax.project_root(), &conversation)
                        .await
                        .ok()
                        .flatten();
                    if let Err(error) = ax_usage::register_session(
                        ax.project_root(),
                        ax_usage::RegisterSession {
                            session_id: child.clone(),
                            source: parent
                                .as_ref()
                                .map(|p| p.source.clone())
                                .unwrap_or_else(|| "mcp".into()),
                            agent: parent.as_ref().and_then(|p| p.agent.clone()),
                            parent_session_id: Some(conversation.clone()),
                            ..ax_usage::RegisterSession::default()
                        },
                    )
                    .await
                    {
                        tracing::warn!("session registry: {child} not registered ({error})");
                    }
                    return Ok(
                        json!({ "text": text, "session": child, "parentSession": conversation }),
                    );
                }
                // A finished turn of this chat, kept by the agent itself: for one
                // without hooks and without a shell for `ax turn` (a session over
                // the remote server).
                if action == "turn" {
                    return keep_session_turn(ax, &conversation, &params).await;
                }
                // Lifecycle: ending keeps notes, turns and memories; `clear` is the
                // separate, explicit way to drop the notes.
                if matches!(action, "end" | "resume") {
                    // Resuming at a turn: it must be a recorded turn of this session.
                    let at = match (action, checkpoint_turn(&params)) {
                        ("resume", Some(turn)) => Some(
                            ax_usage::checkpoint(ax.project_root(), &conversation, turn).await?,
                        ),
                        _ => None,
                    };
                    let (record, changed) = if action == "end" {
                        ax_usage::end_session(ax.project_root(), &conversation).await?
                    } else {
                        ax_usage::resume_session(ax.project_root(), &conversation).await?
                    };
                    let text = format!(
                        "Session {} is {}{}. Notes, turns and memories are kept.",
                        record.session_id,
                        record.status.as_str(),
                        if changed { "" } else { " (no change)" }
                    );
                    let mut reply = json!({
                        "text": text,
                        "session": record.session_id,
                        "changed": changed,
                        "record": ax_usage::session_json(&record),
                    });
                    if let Some(at) = at {
                        reply["text"] = json!(format!(
                            "{} Resumed at turn {}.",
                            reply["text"].as_str().unwrap_or_default(),
                            at["turnId"].as_str().unwrap_or_default()
                        ));
                        reply["checkpoint"] = at;
                    }
                    return Ok(reply);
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
            "ax_track" => {
                let session = params
                    .get(CHAT_ARG)
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| ax_usage::session_from_args(&params));
                let writer = ax_usage::tracker::Writer {
                    session,
                    turn: params
                        .get("turn")
                        .and_then(Value::as_str)
                        .filter(|t| !t.trim().is_empty())
                        .map(str::to_string),
                    agent: params
                        .get("agent")
                        .and_then(Value::as_str)
                        .filter(|t| !t.trim().is_empty())
                        .map(str::to_string),
                };
                ax_usage::tracker::track_call(ax.project_root(), &params, writer).await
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
            "ax_files" if params.get("action").and_then(|v| v.as_str()) == Some("table") => {
                let files = ax
                    .queries()
                    .get_all_files()
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(files_table(&files))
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
            crate::any_tool::NAME => {
                let has_policy = ax_policy::policy_tools_enabled(ax.project_root());
                crate::any_tool::answer(has_policy, &params)
            }
            "ax_insights" => insights(ax, params).await,
            "ax_graph" => crate::graph_view::tool(ax, params).await,
            "ax_report" => report(ax, params).await,
            "ax_neural_model" => crate::model_tool::handle(&params).await,
            "ax_answer" => answer_tool(ax, params).await,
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
    let mut text = maybe_synthesize_explore(query, &raw, meta).await;
    // A file or symbol the question names that exists only on main: say so first,
    // or the agent reports it does not exist.
    if let Some(line) = crate::checkout_note::elsewhere_for(ax.project_root(), query).await {
        text = format!("{line}\n{text}");
    }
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
    let session_report =
        match ax_pi::read_economics(&db, session, currency, settings.usd_per_eur).await {
            Ok((text, value)) => json!({ "text": text, "report": value, "degraded": false }),
            Err(err) => {
                tracing::warn!("AX_PI_INTEGRATION_ERROR {err}");
                json!({ "text": "AX_PI_INTEGRATION_ERROR", "degraded": true, "error": err })
            }
        };
    // The month's model use comes from agent transcripts. Read them here, so a
    // machine where nobody runs `ax costs` still has figures to show.
    let forced = params.get("import").and_then(Value::as_bool) == Some(true);
    // `wait: false` answers with the figures as they are while a stale import runs
    // on: AX Admin's live feed refreshes the card when the import writes usage.db.
    let no_wait = params.get("wait").and_then(Value::as_bool) == Some(false);
    let wait = if forced {
        ax_usage::IMPORT_FORCED_WAIT
    } else if no_wait {
        std::time::Duration::ZERO
    } else {
        ax_usage::IMPORT_READ_WAIT
    };
    let import = ax_usage::refresh_agent_logs(forced, wait).await;
    let usage = ax_usage::month_usage(Some(ax.project_root())).await;
    if let Err(err) = &usage {
        tracing::warn!("AX_USAGE_ERROR {err}");
    }
    let savings = ax_usage::project_savings_month(ax.project_root()).await;
    if let Err(err) = &savings {
        tracing::warn!("AX_USAGE_ERROR {err}");
    }
    let result = attach_month_usage(session_report, usage);
    Ok(attach_savings(attach_import(result, &import), savings))
}

/// Add the transcript import's status to an `ax_cost` result as `import`.
fn attach_import(result: Value, import: &ax_usage::ImportStatus) -> Value {
    let Value::Object(mut out) = result else {
        return result;
    };
    out.insert("import".into(), json!(import));
    Value::Object(out)
}

/// Add this month's savings of the project to an `ax_cost` result as
/// `savings`, and its one-line summary to the text. When the call log could
/// not be read, `savings` is null and `savingsError` says why.
fn attach_savings(result: Value, savings: Result<Value, String>) -> Value {
    let Value::Object(mut out) = result else {
        return result;
    };
    match savings {
        Ok(savings) => {
            if let Some(Value::String(text)) = out.get_mut("text") {
                text.push('\n');
                text.push_str(&ax_usage::project_savings_line(&savings));
            }
            out.insert("savings".into(), savings);
        }
        Err(err) => {
            out.insert("savings".into(), Value::Null);
            out.insert("savingsError".into(), Value::String(err));
        }
    }
    Value::Object(out)
}

/// Add this month's recorded model use to an `ax_cost` result as `usage`, and
/// its one-line summary to the text. When it could not be read, `usage` is
/// null and `usageError` says why; the rest of the result is kept as it is.
fn attach_month_usage(result: Value, usage: Result<Value, String>) -> Value {
    let Value::Object(mut out) = result else {
        return result;
    };
    match usage {
        Ok(usage) => {
            if let Some(Value::String(text)) = out.get_mut("text") {
                text.push_str("\n\n");
                text.push_str(&ax_usage::month_usage_line(&usage));
            }
            out.insert("usage".into(), usage);
        }
        Err(err) => {
            out.insert("usage".into(), Value::Null);
            out.insert("usageError".into(), Value::String(err));
        }
    }
    Value::Object(out)
}

/// The `ax_optimization_advice` result. `call_log_error` is why the call-log
/// advice is missing, when it is.
fn advice_result(text: String, report: Value, call_log_error: Option<String>) -> Value {
    let mut out = json!({ "text": text, "report": report, "degraded": false });
    if let Some(err) = call_log_error {
        out["callLogError"] = Value::String(err);
    }
    out
}

async fn pi_optimization_tool(ax: &Ax, _params: Value) -> Result<Value, String> {
    let db = ax.project_root().join(".ax").join("ax.db");
    let project = ax.project_root().display().to_string();
    match ax_pi::read_advice(&db, &project).await {
        Ok((text, value, call_log_error)) => {
            if let Some(err) = &call_log_error {
                tracing::warn!("AX_USAGE_ERROR {err}");
            }
            Ok(advice_result(text, value, call_log_error))
        }
        Err(err) => {
            tracing::warn!("AX_PI_INTEGRATION_ERROR {err}");
            Ok(json!({ "text": "AX_PI_INTEGRATION_ERROR", "degraded": true, "error": err }))
        }
    }
}

async fn pi_cost_tool(ax: &Ax, params: Value) -> Result<Value, String> {
    match params.get("action").and_then(Value::as_str).map(str::trim) {
        None | Some("") | Some("usage") => pi_economics_tool(ax, params).await,
        Some("limits") => {
            let range = params.get("range").and_then(Value::as_str).unwrap_or("30d");
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            let mut report = ax_usage::plan_limits::limits_report(range, now).await?;
            if let (Some(settings), Some(config)) = (
                ax_installer::statusline::claude_settings_path(),
                ax_installer::statusline::config_path(),
            ) {
                let state = ax_installer::statusline::state(
                    &settings,
                    &config,
                    &ax_installer::ax_command::current().path,
                );
                report["statusline"] = statusline_state_json(&state);
            }
            Ok(report)
        }
        Some(other) => Err(format!("action {other:?} is not one of usage, limits")),
    }
}

/// Whether Claude Code's status line runs ax, for the Usage page's empty state.
fn statusline_state_json(state: &ax_installer::statusline::StatuslineState) -> Value {
    use ax_installer::statusline::StatuslineState as S;
    match state {
        S::NotSet => json!({ "state": "not-set" }),
        S::Ax { command, chained } => {
            json!({ "state": "ax", "command": command, "chained": chained })
        }
        S::Other(command) => json!({ "state": "other", "command": command }),
        S::OptedOut { .. } => json!({ "state": "opted-out" }),
        S::Unreadable(error) => json!({ "state": "unreadable", "error": error }),
    }
}

/// Read-only page of this project's MCP call log. No arguments or result bodies.
async fn logs_tool(ax: &mut Ax, params: Value) -> Result<Value, String> {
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
    if let Some(summary) = params.get("summary").filter(|v| !v.is_null()) {
        return logs_summary(&project, summary).await;
    }
    if let Some(quality) = params.get("quality").filter(|v| !v.is_null()) {
        if let Some(prompt) = quality.get("probe").and_then(Value::as_str) {
            return quality_probe(ax, prompt, quality.get("files")).await;
        }
        return logs_quality(&project, quality).await;
    }
    if let Some(id) = params.get("callId").and_then(Value::as_i64) {
        let entry = ax_usage::mcp_call_entry(&project, id)
            .await?
            .ok_or_else(|| format!("call {id} is not in this project's call log"))?;
        return Ok(json!({
            "text": format!("Call {id}: {}", entry.tool),
            "call": entry,
            "previewMaxBytes": ax_usage::PREVIEW_MAX_BYTES,
        }));
    }
    // `offset`: a window of the list (virtual lists), with the total it scrolls over.
    // Without it the page is read as before, by `before` alone.
    let offset = match params.get("offset") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_i64()
                .filter(|n| *n >= 0)
                .ok_or("offset is a number of calls to skip: 0 or more")?,
        ),
    };
    // `outcome`: only failed calls, or only calls that saved tokens.
    let outcome = match params.get("outcome").and_then(Value::as_str).map(str::trim) {
        None | Some("") | Some("all") => None,
        Some(o @ ("failed" | "saving")) => Some(o),
        Some(other) => {
            return Err(format!(
                "outcome {other:?} is not one of all, failed, saving"
            ))
        }
    };
    let entries = match offset {
        Some(offset) => {
            ax_usage::mcp_call_window(
                &project,
                Some(limit),
                offset,
                before,
                tool,
                session,
                outcome,
            )
            .await?
        }
        None => ax_usage::recent_mcp_calls(&project, Some(limit), before, tool, session).await?,
    };
    let total = match offset {
        Some(_) => Some(ax_usage::mcp_call_count(&project, before, tool, session, outcome).await?),
        None => None,
    };
    // Average noise of the preflight calls this filter covers; an unreadable
    // figure leaves the page as it is. A window after the first needs none.
    let noise = match offset {
        Some(n) if n > 0 => None,
        _ => ax_usage::mcp_call_noise(&project, tool, session).await.ok(),
    };
    let text = ax_usage::format_mcp_call_log(&entries);
    // A full page may have older rows behind it; a short page is the end.
    let next_before = (entries.len() as i64 == limit)
        .then(|| entries.last().map(|entry| entry.id))
        .flatten();
    let mut out = json!({
        "text": text,
        "entries": entries,
        "limit": limit,
        "nextBefore": next_before,
        "noise": noise,
        "previewMaxBytes": ax_usage::PREVIEW_MAX_BYTES,
    });
    if let (Some(offset), Some(total)) = (offset, total) {
        out["offset"] = json!(offset);
        out["total"] = json!(total);
    }
    Ok(out)
}

/// `ax_logs` with `summary`: the Usage page's figures over every call of a
/// period (`since`, Unix ms, with an optional `until`) or of the latest `latest` calls, computed here
/// instead of from one page of the log.
async fn logs_summary(project: &str, summary: &Value) -> Result<Value, String> {
    use ax_usage::call_summary::{call_log_summary, CallScope};
    let since = summary.get("since").and_then(Value::as_i64);
    let latest = summary.get("latest").and_then(Value::as_i64);
    let until = summary.get("until").and_then(Value::as_i64);
    let scope = match (since, latest) {
        (Some(ms), None) => match until {
            Some(end) if end > ms => CallScope::Between(ms, end),
            Some(_) => return Err("summary until must be after since".into()),
            None => CallScope::Since(ms),
        },
        (None, Some(n)) if n > 0 => CallScope::Latest(n),
        _ => {
            return Err(
                "summary needs exactly one of since (Unix ms) or latest (a number of calls)".into(),
            )
        }
    };
    let buckets = summary.get("buckets").and_then(Value::as_u64).unwrap_or(24) as usize;
    let figures = call_log_summary(project, scope, buckets).await?;
    let text = format!(
        "{} calls, {} tokens saved of {} without ax, {} calls that count",
        figures.calls, figures.saved, figures.without_ax, figures.counting_calls
    );
    Ok(json!({ "text": text, "summary": figures }))
}

/// `ax_logs` with `quality.probe`: what `ax_preflight` gives a new chat for
/// this prompt, without a turn. It runs as a fresh agent would (no chat of the
/// caller is read or counted) and is not a preflight call in the quality list.
async fn quality_probe(ax: &mut Ax, prompt: &str, files: Option<&Value>) -> Result<Value, String> {
    let prompt = prompt.trim();
    if prompt.is_empty() {
        return Err("probe needs a prompt".into());
    }
    let started = std::time::Instant::now();
    let mut params = json!({ "prompt": prompt });
    if let Some(files) = files.filter(|f| f.is_array()) {
        params["files"] = files.clone();
    }
    let reply = preflight_as(ax, params, None).await?;
    let ms = started.elapsed().as_millis() as i64;
    let inject = reply.get("inject").and_then(Value::as_str).unwrap_or("");
    let tokens = ax_usage::count_tokens(inject) as i64;
    Ok(json!({
        "text": format!("Preflight for this prompt: {tokens} tokens in {ms} ms"),
        "probe": {
            "prompt": prompt,
            "inject": inject,
            "tokens": tokens,
            "chars": inject.chars().count(),
            "ms": ms,
            "blocks": reply.get("blocks").cloned().unwrap_or(Value::Null),
            "rules": reply.get("rules").cloned().unwrap_or(Value::Null),
            "skills": reply.get("skills").cloned().unwrap_or(Value::Null),
        },
    }))
}

/// `ax_logs` with `quality`: how good the context of each preflight call was
/// (relevance, noise, missing context, size and latency; see
/// `ax_usage::preflight_quality`). One call by `callId` with every item; the
/// trend (`trend`: day or week, `byAgent`) with averages; or a window of the
/// list (`offset`, `limit`, `before`) with the total it scrolls over.
pub async fn logs_quality(project: &str, quality: &Value) -> Result<Value, String> {
    use ax_usage::preflight_quality as pq;
    let num = |key: &str| quality.get(key).and_then(Value::as_i64);
    if let Some(id) = num("callId") {
        let call = pq::quality_call(project, id)
            .await?
            .ok_or_else(|| format!("call {id} is not a preflight call of this project"))?;
        let text = format!(
            "Preflight call {id}: {} of {} items used, {} missing fetches",
            call.row.quality.used_items, call.row.quality.items, call.row.quality.missing
        );
        return Ok(json!({ "text": text, "call": call }));
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let since = num("since").unwrap_or(now - 30 * 86_400_000).max(0);
    if let Some(rule) = quality.get("violations").and_then(Value::as_str) {
        if rule != "emoji" {
            return Err(format!("violations {rule:?} is not one of emoji"));
        }
        let limit = num("limit").unwrap_or(50).clamp(1, 500);
        // Rows stored before the detector learnt to skip quoted rule text are checked again
        // from their sample, so a turn that only quoted the rule no longer counts.
        let style = ax_policy::emoji::EmojiStyle::load(std::path::Path::new(project));
        let report = ax_usage::rule_violations::report(
            project,
            ax_policy::emoji::RULE_ID,
            since,
            limit,
            |sample| ax_policy::emoji::scan(sample, &style).violations > 0,
        )
        .await?;
        let violations: i64 = report.agents.iter().map(|a| a.violations).sum();
        return Ok(json!({
            "text": format!("Rule violations: emoji: {violations} in {} turns", report.total),
            "since": since,
            "rule": ax_policy::emoji::RULE_ID,
            "total": report.total,
            "agents": report.agents,
            "entries": report.entries,
        }));
    }
    if quality.get("items").and_then(Value::as_bool) == Some(true) {
        let stats = pq::item_stats(
            project,
            since,
            num("until"),
            quality
                .get("agent")
                .and_then(Value::as_str)
                .filter(|a| !a.is_empty()),
            num("limit").unwrap_or(5_000),
        )
        .await?;
        let kind = quality.get("kind").and_then(Value::as_str).unwrap_or("");
        let items: Vec<&pq::ItemStat> = stats
            .items
            .iter()
            .filter(|i| kind.is_empty() || i.kind == kind || (kind == "rule" && i.kind == "ref"))
            .collect();
        let mut text = format!(
            "{} preflight calls ({} with evidence of the turn), {} rules and skills:",
            stats.calls,
            stats.observed_calls,
            items.len()
        );
        for i in items.iter().take(40) {
            text.push_str(&format!(
                "\n- {} ({}): body {}, name {}, used {}/{} turns{}, opened {}, missed {}, {} chars",
                i.id,
                i.kind,
                i.delivered_body,
                i.delivered_pointer,
                i.used,
                i.scored,
                i.use_rate
                    .map_or(String::new(), |r| format!(" ({}%)", (r * 100.0).round())),
                i.opened,
                i.missed,
                i.chars
            ));
        }
        let mut value = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
        value["items"] = serde_json::to_value(&items).map_err(|e| e.to_string())?;
        value["text"] = json!(text);
        return Ok(value);
    }
    if let Some(trend) = quality.get("trend").and_then(Value::as_str) {
        let week = match trend {
            "day" => false,
            "week" => true,
            other => return Err(format!("trend {other:?} is not one of day, week")),
        };
        let by_agent = quality
            .get("byAgent")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let rows = pq::quality_rows_since(project, since, 5_000).await?;
        let refs: Vec<&pq::QualityRow> = rows.iter().collect();
        let overall = pq::averages(&refs);
        let mut agents: Vec<String> = rows.iter().map(|r| r.agent.clone()).collect();
        agents.sort();
        agents.dedup();
        let text = format!(
            "{} preflight calls ({} with a score, {} from the agent's transcript): relevance {}, noise {}, missing {}",
            overall.calls,
            overall.observed_calls,
            overall.transcript_calls,
            share(overall.relevance),
            share(overall.noise),
            share(overall.missing)
        );
        return Ok(json!({
            "text": text,
            "since": since,
            "bucket": trend,
            "overall": overall,
            "agents": agents,
            "trend": pq::trend(&rows, week, by_agent),
        }));
    }
    let offset = num("offset").unwrap_or(0).max(0);
    let limit = num("limit").unwrap_or(100).clamp(1, 500);
    let before = num("before");
    let total = pq::quality_count(project, since, before).await?;
    let entries = pq::quality_window(project, since, before, offset, limit).await?;
    Ok(json!({
        "text": format!("{} of {total} preflight calls from {offset}", entries.len()),
        "since": since,
        "offset": offset,
        "total": total,
        "entries": entries,
    }))
}

/// "62%" or "–".
fn share(v: Option<f64>) -> String {
    v.map_or("–".into(), |v| format!("{}%", (v * 100.0).round()))
}

/// `ax_budget` actions that change the stored budget.
pub const BUDGET_WRITE_ACTIONS: &[&str] = &["set", "reset"];

async fn budget_tool(ax: &Ax, params: Value) -> Result<Value, String> {
    match params
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("check")
    {
        "check" => {}
        "set" => return budget_set(ax.project_root(), &params),
        "reset" => return budget_reset(ax.project_root(), &params),
        other => return Err(format!("unknown action {other:?}: use check, set or reset")),
    }
    let root = ax.project_root();
    let (decision, text, snapshot, settings) = ax_usage::budget_status(Some(root)).await?;
    Ok(json!({
        "text": text,
        "decision": decision,
        "enforced": false,
        "note": "Ax did not block a provider API call. deny is advice for an integration that asked.",
        "settings": budget_settings_json(&settings, root),
        "month": ax_usage::budget_month_json(&snapshot),
        // The orchestration limits per scope (SPEC-11 U3); with the module
        // off no orchestrator database is opened.
        "orchestration": crate::orchestration_budget(root).await,
    }))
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
        "billing": settings.billing.as_str(),
        // configured, detected (a plan found on this machine) or default.
        "billingSource": settings.billing_source.as_str(),
        "plan": settings.plan,
        "workingDays": settings.working_days,
        "warningPercent": settings.warning_percent,
        "criticalPercent": settings.critical_percent,
        "hardLimitPercent": settings.hard_limit_percent,
        "resetAt": settings.reset_at_ms,
        "projectFile": root.join("ax.json").is_file(),
        "localFile": ax_usage::local_settings::local_settings_path(root).is_some_and(|p| p.is_file()),
        // Where the budget comes from: .ax/settings.json (personal), ax.json or the default.
        "source": ax_usage::local_settings::source_of(root, "budget").label(),
    })
}

/// Restart budget counting from now, or with `undo` count the whole month
/// again. Stored as `budget.resetAt` in the project's personal `.ax/settings.json`
/// (`ax.json` in a folder without `.ax/`); no usage row is touched.
fn budget_reset(root: &std::path::Path, params: &Value) -> Result<Value, String> {
    let undo = match params.get("undo") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err("undo must be true or false".into()),
    };
    let reset_at = (!undo).then(ax_usage::budget_reset_now_ms);
    let path = ax_usage::save_project_budget_reset(root, reset_at)?;
    let settings = ax_usage::load_settings(Some(root));
    let text = ax_usage::budget_reset_message(reset_at, &path.display().to_string());
    Ok(json!({
        "text": text,
        "saved": true,
        "path": path.display().to_string(),
        "resetAt": reset_at,
        "settings": budget_settings_json(&settings, root),
    }))
}

/// Store the budget for this project in `.ax/settings.json`, the personal
/// settings that win over `ax.json` (`ax.json` without `.ax/`). Remote admins manage one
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
    let billing = match params.get("billing") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.trim().to_ascii_lowercase()),
        Some(_) => return Err("billing must be api or subscription".into()),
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
        billing,
        working_days,
        ..Default::default()
    };
    if patch.enabled.is_none()
        && patch.monthly.is_none()
        && patch.currency.is_none()
        && patch.usd_per_eur.is_none()
        && patch.billing.is_none()
        && patch.working_days.is_none()
    {
        return Err(
            "set needs at least one of monthly, currency, usdPerEur, billing, workingDays, enabled"
                .into(),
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

/// `ax_files action=table`: every indexed file as one compact table, for a page
/// that shows the whole list. Folders and languages are named once and each row
/// refers to them by position, so the answer is a fraction of the plain list and
/// its short text keeps it out of the context cache: a client reads it in one call.
fn files_table(files: &[ax_types::FileRecord]) -> Value {
    use std::collections::HashMap;
    let mut dirs: Vec<String> = Vec::new();
    let mut dir_at: HashMap<String, usize> = HashMap::new();
    let mut languages: Vec<Value> = Vec::new();
    let mut language_at: HashMap<String, usize> = HashMap::new();
    let mut rows = Vec::with_capacity(files.len());
    let mut errors = serde_json::Map::new();
    for (index, file) in files.iter().enumerate() {
        let path = file.path.replace('\\', "/");
        let (dir, name) = match path.rfind('/') {
            Some(cut) => (&path[..cut], &path[cut + 1..]),
            None => ("", path.as_str()),
        };
        let dir_index = match dir_at.get(dir) {
            Some(at) => *at,
            None => {
                dirs.push(dir.to_string());
                dir_at.insert(dir.to_string(), dirs.len() - 1);
                dirs.len() - 1
            }
        };
        let language = serde_json::to_value(file.language).unwrap_or(Value::Null);
        let language_key = language.as_str().unwrap_or("unknown").to_string();
        let language_index = match language_at.get(&language_key) {
            Some(at) => *at,
            None => {
                languages.push(Value::String(language_key.clone()));
                language_at.insert(language_key, languages.len() - 1);
                languages.len() - 1
            }
        };
        let hash: String = file.content_hash.chars().take(16).collect();
        rows.push(json!([
            dir_index,
            name,
            language_index,
            file.size,
            file.node_count,
            file.modified_at,
            file.indexed_at,
            hash,
        ]));
        if let Some(list) = file.errors.as_ref().filter(|list| !list.is_empty()) {
            errors.insert(index.to_string(), json!(list));
        }
    }
    json!({
        "text": format!(
            "{} indexed files in {} folders, {} with parser problems",
            files.len(),
            dirs.len(),
            errors.len(),
        ),
        "columns": ["dir", "name", "language", "size", "nodeCount", "modifiedAt", "indexedAt", "contentHash"],
        "dirs": dirs,
        "languages": languages,
        "rows": rows,
        "errors": errors,
    })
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
    // A time a person (or a model wording an answer) can read, and which program this is.
    let text = text.replace(
        &format!("Last indexed: {last}\n"),
        &format!(
            "Last indexed: {}\nProgram: {}\n",
            if last > 0 {
                crate::build_info::local_time(last)
            } else {
                "never".to_string()
            },
            crate::build_info::line("ax")
        ),
    );
    let (pending, pending_total) = ax_core::stats_format::listed_pending(&pending);
    let mut out = json!({
        "text": text,
        "stats": stats,
        "build": crate::build_info::json("ax"),
        "lastIndexedAt": last,
        "lastIndexedAtLocal": if last > 0 { crate::build_info::local_time(last) } else { String::new() },
        "pendingFiles": pending,
        "pendingFilesTotal": pending_total,
        "integrity": ax_core::database_incident_value(ax.project_root()),
    });
    // The project's git remote (credentials dropped), so clients link PRs and commits to the forge.
    if let Some(remote) = ax_memory::commit_show::repo_remote(ax.project_root()) {
        out["remote"] = json!(remote);
    }
    if let Some(note) = ax_core::database_incident_notice(ax.project_root()) {
        let text = out["text"].as_str().unwrap_or("");
        out["text"] = serde_json::Value::String(format!("{text}{note}"));
    }
    if let Some(due) = ax_utils::init_stamp::due(ax.project_root(), env!("CARGO_PKG_VERSION")) {
        let text = out["text"].as_str().unwrap_or("").trim_end().to_string();
        out["text"] = json!(format!(
            "{text}\n\n### `ax init` is due\n{} Tell the user, and run `ax init` only when they agree.\n",
            due.reason()
        ));
        out["initDue"] = due.json();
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
    crate::index_stats_cache::forget(&root);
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
    crate::index_stats_cache::forget(&root);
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
        Some("shared") => {
            let external: Vec<ax_policy::shared::ExternalItem> = params
                .get("external")
                .cloned()
                .map(serde_json::from_value)
                .transpose()
                .map_err(|e| format!("external: {e}"))?
                .unwrap_or_default();
            let sync = params.get("sync").and_then(Value::as_bool) == Some(true);
            let root = ax.project_root().to_path_buf();
            let pool = ax.db_pool().clone();
            return Ok(ax_policy::shared::catalog_with(&pool, &root, &external, sync).await);
        }
        Some("export") => {
            return Ok(ax_policy::shared::export(ax.db_pool(), ax.project_root()).await);
        }
        Some("adopt") => {
            let kind = params
                .get("kind")
                .and_then(Value::as_str)
                .ok_or("kind is required")?;
            let id = params
                .get("id")
                .and_then(Value::as_str)
                .ok_or("id is required")?;
            let overwrite = params.get("overwrite").and_then(Value::as_bool) == Some(true);
            let text = match params.get("text").and_then(Value::as_str) {
                Some(t) => t.to_string(),
                None => {
                    let source = params
                        .get("source")
                        .and_then(Value::as_str)
                        .ok_or("text, or source and path, is required")?;
                    let path = params
                        .get("path")
                        .and_then(Value::as_str)
                        .ok_or("path is required")?;
                    ax_policy::shared_sources::file_text(source, path)?
                }
            };
            return ax_policy::shared::adopt(
                ax.db_pool(),
                ax.project_root(),
                kind,
                id,
                &text,
                overwrite,
            )
            .await;
        }
        Some("resolve") => {
            let choice: ax_policy::shared::resolve::Resolution =
                serde_json::from_value(params.clone()).map_err(|e| format!("resolve: {e}"))?;
            return ax_policy::shared::resolve::resolve(ax.db_pool(), ax.project_root(), &choice)
                .await;
        }
        Some("trash") => {
            return Ok(json!({
                "batches": ax_policy::shared::resolve::trash_list(ax.project_root()),
            }));
        }
        Some("trash-restore") => {
            let id = params
                .get("id")
                .and_then(Value::as_str)
                .ok_or("id is required")?;
            return ax_policy::shared::resolve::trash_restore(ax.db_pool(), ax.project_root(), id)
                .await;
        }
        Some("sources") => {
            return Ok(json!({
                "file": ax_policy::shared_sources::sources_file(),
                "sources": ax_policy::shared_sources::list(),
            }));
        }
        Some("source-add") => {
            let location = params
                .get("location")
                .and_then(Value::as_str)
                .ok_or("location is required")?;
            let name = params.get("name").and_then(Value::as_str);
            let source = ax_policy::shared_sources::add(location, name)?;
            return Ok(json!({ "source": source }));
        }
        Some("source-remove") => {
            let id = params
                .get("id")
                .and_then(Value::as_str)
                .ok_or("id is required")?;
            return Ok(json!({ "removed": ax_policy::shared_sources::remove(id)? }));
        }
        Some("source-sync") => {
            return Ok(match params.get("id").and_then(Value::as_str) {
                Some(id) => json!({ "sources": [ax_policy::shared_sources::sync_one(id)?] }),
                None => json!({ "sources": ax_policy::shared_sources::sync(true) }),
            });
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
    // T-011: the IDE copies are generated again from the ax copies. A remote
    // call (project only) leaves the server user's home folder alone.
    let project_only = params.get(PROJECT_ONLY) == Some(&Value::Bool(true));
    let mut exports = ax_policy::sync_project(&root);
    let mut private_agents = 0;
    if !project_only {
        if let Some(home) = ax_utils::paths::home_dir() {
            exports.extend(ax_policy::sync_private(&home));
            private_agents = ax_policy::list_private_agents(&home).0.len();
        }
    }
    if private_agents > 0 {
        text.push_str(&format!("\nPersonal agents: {private_agents}"));
    }
    for file in exports.iter().filter(|f| f.state != "unchanged") {
        text.push_str(&format!(
            "\nIDE copy {} ({}, {})",
            file.path, file.host, file.state
        ));
        if let Some(reason) = &file.reason {
            text.push_str(&format!(": {reason}"));
        }
    }
    Ok(json!({
        "text": text,
        "rulesIndexed": result.rules_indexed,
        "skillsIndexed": result.skills_indexed,
        "agentsIndexed": agents.agents_indexed,
        "privateAgents": private_agents,
        "exports": exports,
        "skipped": result.skipped.iter().chain(&agents.skipped).collect::<Vec<_>>(),
        "force": force,
    }))
}

fn resolve_preflight_cwd(ax: &Ax, params: &Value) -> Result<PathBuf, String> {
    crate::request_context::validate(ax.project_root(), params)?;
    Ok(ax.project_root().to_path_buf())
}

async fn preflight(ax: &mut Ax, params: Value) -> Result<Value, String> {
    match crate::preflight_model::before(&params).await {
        crate::preflight_model::Before::Run(params) => {
            let mut out = preflight_as(ax, params.clone(), None).await?;
            crate::preflight_model::after(&params, &mut out);
            Ok(out)
        }
        crate::preflight_model::Before::Reply(reply) => Ok(reply),
    }
}

/// What one agent run asks of the preflight engine (agent-orchestration-overhaul
/// SPEC-05 X19): the rules, skills, specs and plans its agent names, which
/// memories it takes, and its token budget.
#[derive(Debug, Clone, Default)]
pub struct RunSelectors {
    pub rules: Vec<String>,
    pub skills: Vec<String>,
    pub specs: Vec<String>,
    pub plans: Vec<String>,
    /// Only memories with one of these tags, when any are named.
    pub memory_tags: Vec<String>,
    pub memory_max_items: Option<usize>,
    pub max_tokens: u32,
    /// Add what the preflight engine matches by the task text (rules,
    /// skills, memories). Off by default (SPEC-08 C1): a run then receives
    /// what the agent names and the team's always-apply rules.
    pub matching: bool,
    /// `memory.scopes` names no `project`: no project memory is read.
    pub skip_project_memory: bool,
}

/// The context of one agent run, built by the preflight engine.
#[derive(Debug, Clone, PartialEq)]
pub struct RunContext {
    pub text: String,
    pub matched_rules: Vec<String>,
    pub matched_skills: Vec<String>,
    pub budget: Value,
}

/// Build an agent run's context with the engine behind `ax_preflight`. It
/// runs without a chat: no session, cache, memory or neural state is read
/// for a chat or written, so an interactive session's preflight is unchanged
/// (SPEC-05 X19, X22). An error is returned, never an empty context.
pub async fn run_context(
    ax: &mut Ax,
    task: &str,
    selectors: &RunSelectors,
) -> Result<RunContext, String> {
    let out = preflight_as(ax, json!({ "prompt": task }), Some(selectors)).await?;
    if let Some(error) = out.get("policyError").and_then(Value::as_str) {
        return Err(format!("policy: {error}"));
    }
    let names = |key: &str, field: &str| -> Vec<String> {
        out[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| item[field].as_str().map(str::to_string))
            .collect()
    };
    Ok(RunContext {
        text: out["inject"].as_str().unwrap_or_default().to_string(),
        matched_rules: names("rules", "id"),
        matched_skills: names("skills", "name"),
        budget: out["contextBudget"].clone(),
    })
}

/// The enabled, kept memories carrying one of `tags`, newest first: an
/// agent's memory selector without the task text (SPEC-08 C1).
async fn tagged_memories(
    pool: &sqlx::SqlitePool,
    tags: &[String],
) -> Result<Vec<ax_memory::MemoryMatch>, String> {
    let mut found = Vec::new();
    each_kept_memory(pool, |row| {
        if row.tags.iter().any(|tag| tags.contains(tag)) {
            found.push(ax_memory::MemoryMatch {
                memory: row,
                score: 0.0,
                why: None,
            });
        }
    })
    .await?;
    Ok(found)
}

/// Every enabled, kept memory, newest first, read page by page so none is
/// lost behind the newest page (review 08-2, 08-3). The run's tag selection
/// and the editor's tag picker both read them this way.
pub(crate) async fn each_kept_memory(
    pool: &sqlx::SqlitePool,
    mut visit: impl FnMut(ax_memory::MemoryRow),
) -> Result<(), String> {
    let filter = ax_memory::store::MemoryListFilter {
        enabled: Some(true),
        scope: ax_memory::store::MemoryScope::Kept,
        ..Default::default()
    };
    const PAGE: usize = 1000;
    let mut offset = 0;
    loop {
        let (rows, _) = ax_memory::store::list_filtered(pool, &filter, PAGE, offset)
            .await
            .map_err(|e| format!("memories: {e}"))?;
        let last = rows.len() < PAGE;
        offset += rows.len();
        rows.into_iter().for_each(&mut visit);
        if last {
            return Ok(());
        }
    }
}

/// The latest body of a spec or a plan the agent names.
async fn named_document(ax: &Ax, table: &str, id: &str) -> Result<String, String> {
    let (revisions, key) = match table {
        "specs" => ("spec_revisions", "spec_id"),
        _ => ("plan_revisions", "plan_id"),
    };
    let query =
        format!("SELECT body FROM {revisions} WHERE {key} = ?1 ORDER BY version DESC LIMIT 1");
    sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(query))
        .bind(id)
        .fetch_optional(ax.db_pool())
        .await
        .map_err(|e| format!("{table} {id}: {e}"))?
        .ok_or_else(|| format!("{table} {id} not found"))
}

async fn preflight_as(
    ax: &mut Ax,
    params: Value,
    run: Option<&RunSelectors>,
) -> Result<Value, String> {
    // Per-stage timings: `timings` in the reply, `preflight.<stage>`
    // percentiles in `ax_status.performance`, and a warning naming the slowest
    // stages when a preflight takes longer than `perf::SLOW_CALL`.
    let mut stages = crate::perf::Stages::new("preflight");
    let prompt = params
        .get("prompt")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let files = string_array(params.get("files"));
    let cwd = resolve_preflight_cwd(ax, &params)?;
    // "Yes" is about the question it answers: rules are matched on that too.
    let subject = prompt_subject(
        ax.project_root(),
        &prompt,
        &ax_usage::session_from_args(&params).unwrap_or_default(),
    )
    .await;
    let input = MatchInput {
        prompt: subject.clone(),
        cwd,
        open_files: files.iter().map(PathBuf::from).collect(),
        changed_files: vec![],
    };
    // Preflight must always return a payload. Policy match/status failures
    // degrade to an empty inject + error note — never MCP isError.
    let mut policy_error: Option<String> = None;
    stages.lap("input");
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
    stages.lap("policy_match");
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
    stages.lap("policy_status");
    // Resilient memory: import a bounded batch of offline spool events
    // (`.ax/offline`) first, so what an agent wrote while ax was unreachable
    // is recalled in this preflight. It never fails preflight.
    // An agent run's context build imports no offline work: that is the
    // interactive preflight's job (SPEC-05 X22).
    let offline = if run.is_none() {
        offline_sync_report(ax).await
    } else {
        None
    };
    stages.lap("offline_sync");
    // Durable memories ride along with the policy inject. Failures here must
    // never break preflight — memories are additive context.
    let mut memories = ax_memory::recall_for_prompt_near(ax.db_pool(), &prompt, &files, 3)
        .await
        .unwrap_or_default();
    // The answer model's search terms (both languages) find memories the prompt's own
    // words miss; they join the same memory block.
    let mut model_added: Option<usize> = None;
    if let Some(terms) = crate::preflight_model::terms_of(&params) {
        let extra = ax_memory::recall_for_prompt_near(ax.db_pool(), &terms, &files, 3)
            .await
            .unwrap_or_default();
        let mut added = 0;
        for hit in extra {
            if !memories.iter().any(|m| m.memory.id == hit.memory.id) {
                memories.push(hit);
                added += 1;
            }
        }
        model_added = Some(added);
    }
    stages.lap("memories");
    // The policy rows are read at most once per preflight: link expansion
    // and the provenance list below both use them.
    let mut policy_rows = None;
    if crate::links::has_links(&result, &memories) {
        if let Ok((rules, skills)) = ax.policy_rows().await {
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
            policy_rows = Some((rules, skills));
        }
    }
    if let Some(run) = run.filter(|run| !run.matching) {
        // Matching off (SPEC-08 C1): nothing found by the task text. Only
        // the team's always-apply rules and skills stay; a CRITICAL rule is
        // here only because its trigger, glob or a link from a recalled
        // memory matched, so it goes too. Memories come from the agent's
        // tags only.
        result.rules.retain(|r| r.always_apply);
        result.skills.retain(|s| s.always_apply);
        memories = if run.memory_tags.is_empty() {
            Vec::new()
        } else {
            tagged_memories(ax.db_pool(), &run.memory_tags).await?
        };
    }
    if let Some(run) = run {
        // The rules and skills the agent names are part of its context
        // whether or not the task text matches them.
        if !run.rules.is_empty() || !run.skills.is_empty() {
            let (rules, skills) = match policy_rows.take() {
                Some(rows) => rows,
                None => ax.policy_rows().await.map_err(|e| e.to_string())?,
            };
            for id in &run.rules {
                if let Some(matched) = result.rules.iter_mut().find(|r| &r.id == id) {
                    matched.always_apply = true;
                    continue;
                }
                let row = rules
                    .iter()
                    .find(|r| &r.id == id)
                    .ok_or_else(|| format!("rule {id} not found"))?;
                result.rules.push(ax_policy::types::MatchedRule {
                    id: row.id.clone(),
                    level: row.level.clone(),
                    score: 0,
                    reason: "agent".into(),
                    // Named by the agent: delivered with the required policy,
                    // never cut by the budget.
                    always_apply: true,
                    body: row.body.clone(),
                    properties: row.properties.clone(),
                });
            }
            for name in &run.skills {
                if let Some(matched) = result.skills.iter_mut().find(|s| &s.name == name) {
                    matched.always_apply = true;
                    continue;
                }
                let row = skills
                    .iter()
                    .find(|s| &s.name == name)
                    .ok_or_else(|| format!("skill {name} not found"))?;
                result.skills.push(ax_policy::types::MatchedSkill {
                    name: row.name.clone(),
                    score: 0,
                    reason: "agent".into(),
                    description: row.description.clone(),
                    body: row.body.clone(),
                    always_apply: true,
                    properties: row.properties.clone(),
                });
            }
            policy_rows = Some((rules, skills));
        }
        if !run.memory_tags.is_empty() {
            memories.retain(|m| {
                m.memory
                    .tags
                    .iter()
                    .any(|tag| run.memory_tags.contains(tag))
            });
        }
        if let Some(max) = run.memory_max_items {
            memories.truncate(max);
        }
        // `memory.scopes` without `project`: the project's memories are not
        // read (no machine-wide memory store exists).
        if run.skip_project_memory {
            memories.clear();
        }
    }
    // The relevance gate: an interactive preflight with a prompt sends only
    // what concerns it. An agent run keeps what its agent names.
    let gate_on = run.is_none()
        && !prompt.trim().is_empty()
        && crate::preflight_gate::gate_enabled(ax.project_root());
    let feedback = if gate_on {
        // In the background: reading transcripts must not slow this preflight;
        // the weights count from the next one.
        crate::preflight_gate::spawn_learn(ax.project_root());
        crate::preflight_gate::load_feedback(ax.project_root())
    } else {
        Default::default()
    };
    let mut gate = crate::preflight_gate::Gate::new(&subject, &files, feedback, gate_on);
    if gate_on && policy_rows.is_none() {
        policy_rows = ax.policy_rows().await.ok();
    }
    if gate_on {
        let before = memories.len();
        memories.retain(|m| {
            // A memory the prompt names by its trigger is the point of cues:
            // it is never left out as unrelated.
            if ax_memory::brain::is_trigger_hit(m) {
                return true;
            }
            let mut labels: Vec<&str> = m.memory.tags.iter().map(String::as_str).collect();
            labels.push(&m.memory.title);
            gate.score(
                &format!("memory:{}", m.memory.id),
                &ax_policy::relevance::Item {
                    labels,
                    text: &m.memory.body,
                    ..Default::default()
                },
            )
            .related()
        });
        let dropped = before - memories.len();
        if dropped > 0 {
            gate.leave_out(format!("{dropped} memories"), "ax_recall");
        }
    }
    let follow_up = params.get("modelJob").is_some();
    let shown_once: Vec<String> = params
        .get(crate::server::SESSION_ARG)
        .and_then(|s| s.get("shownOnce"))
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let mut newly_shown: Vec<String> = Vec::new();
    stages.lap("links");
    let meta = ax_policy::build_preflight_meta(&status, &result);
    let session_delivered: Option<std::collections::HashMap<String, u64>> = params
        .get(crate::server::SESSION_ARG)
        .and_then(|s| s.get("delivered"))
        .and_then(|d| serde_json::from_value(d.clone()).ok());
    let selection = {
        let (rule_rows, skill_rows) = policy_rows
            .as_ref()
            .map(|(r, k)| (r.as_slice(), k.as_slice()))
            .unwrap_or((&[], &[]));
        gate.select_policy(&result, rule_rows, skill_rows)
    };
    // Approved specs this prompt touches (shown in <ax_earlier> with their
    // Vault decision); their decision memories are not listed twice.
    let spec_hits = if gate.enabled {
        let bodies: Vec<(String, String)> = selection
            .required
            .rules
            .iter()
            .chain(selection.optional.rules.iter())
            .map(|r| (format!("rule:{}", r.id), r.body.clone()))
            .collect();
        crate::preflight_gate::matching_specs(ax.project_root(), &gate, &bodies, 2)
    } else {
        Vec::new()
    };
    memories.retain(|m| {
        !spec_hits
            .iter()
            .any(|h| m.memory.source == crate::spec_decisions::source_of(&h.id))
    });
    // CRITICAL and alwaysApply bodies are required; a rule the gate promoted
    // for relevance leads the optional blocks, so the budget may still drop it.
    let (required_rules, promoted_rules): (Vec<_>, Vec<_>) = selection
        .required
        .rules
        .iter()
        .cloned()
        .partition(|r| r.always_apply || r.level.eq_ignore_ascii_case("CRITICAL"));
    let required_result = MatchResult {
        rules: required_rules,
        skills: selection.required.skills.clone(),
        inject: String::new(),
    };
    let optional_result = MatchResult {
        rules: promoted_rules
            .into_iter()
            .chain(selection.optional.rules.iter().cloned())
            .collect(),
        skills: selection.optional.skills.clone(),
        inject: String::new(),
    };
    let session = params.get(crate::server::SESSION_ARG);
    let (mut policy_inject, mut delivered) = policy_block(ax, session, &required_result);
    if policy_error.is_some() {
        policy_inject.push_str(&result.inject);
    }
    gate.count("policy", policy_inject.len(), true);
    if gate.enabled {
        for r in &selection.required.rules {
            gate.shown.insert(format!("rule:{}", r.id));
        }
        for k in &selection.required.skills {
            gate.shown.insert(format!("skill:{}", k.name));
        }
        for p in &selection.pointers {
            gate.shown.insert(format!("ref:{}", p.id));
        }
    }
    // Rules that still apply but are not about this prompt: their names go in
    // the left-out line, not a block of their own (Preflight quality counted
    // every pointer as noise).
    let (always, named): (Vec<_>, Vec<_>) = selection
        .pointers
        .iter()
        .cloned()
        .partition(|p| p.always || !gate_on);
    for p in &named {
        gate.leave_out(format!("rule {}", p.id), format!("ax_rules name={}", p.id));
    }
    let refs = crate::preflight_gate::Gate::pointer_block(&always);
    // Always-apply pointers go with every reply: policy overhead, not noise.
    gate.count_overhead("policy_refs", refs.len());
    policy_inject.push_str(&refs);
    // Audits: only those of the rules and skills this prompt matched, once per
    // session, and never in a follow-up of a model job (same turn).
    if !gate_on {
        if let Ok(audits) = ax_skill_catalog::project_briefs(ax.project_root()) {
            if !audits.is_empty() {
                policy_inject.push_str(&audits);
            }
        }
    } else if !follow_up {
        let selected: Vec<String> = selection
            .required
            .rules
            .iter()
            .chain(selection.optional.rules.iter())
            .map(|r| r.id.clone())
            .chain(
                selection
                    .required
                    .skills
                    .iter()
                    .chain(selection.optional.skills.iter())
                    .map(|s| s.name.clone()),
            )
            .collect();
        let open = ax_skill_catalog::open_audit_names(ax.project_root());
        let (related, unrelated): (Vec<String>, Vec<String>) = open
            .into_iter()
            .partition(|name| selected.iter().any(|s| s.eq_ignore_ascii_case(name)));
        let (earlier, fresh): (Vec<String>, Vec<String>) = related
            .into_iter()
            .partition(|name| shown_once.contains(&format!("audit:{name}")));
        // Audits are work to do on a rule or skill: only with a prompt that asks
        // for a change.
        if !fresh.is_empty() && !gate.change {
            gate.leave_out(
                format!("open audits of {}", fresh.join(", ")),
                "ax skill brief <name>",
            );
        } else if !fresh.is_empty() {
            if let Ok(audits) =
                ax_skill_catalog::project_briefs_for(ax.project_root(), Some(&fresh))
            {
                gate.count("audits", audits.len(), true);
                gate.shown
                    .extend(fresh.iter().map(|n| format!("audit:{n}")));
                policy_inject.push_str(&audits);
                newly_shown.extend(fresh.iter().map(|n| format!("audit:{n}")));
            }
        }
        if !earlier.is_empty() {
            policy_inject.push_str(&format!(
                "<ax_audits_note>{} open audit(s) shown earlier in this session: {}. `ax skill brief <name>` shows one again.</ax_audits_note>\n",
                earlier.len(),
                earlier.join(", ")
            ));
        }
        if !unrelated.is_empty() {
            gate.leave_out(
                format!("open audits of {}", unrelated.join(", ")),
                "ax skill brief <name>",
            );
        }
    }
    if let Some(note) = ax_core::database_incident_notice(ax.project_root()) {
        policy_inject.push_str(&note);
    }
    let policy_blocks = optional_policy_blocks(ax, session, &optional_result, &mut delivered);
    crate::verbose::push_line(format!(
        "enrich policy matched_rules={} matched_skills={} inject_chars={} mode={}",
        meta.matched_rules,
        meta.matched_skills,
        policy_inject.len(),
        meta.mode
    ));

    stages.lap("policy_blocks");
    // Index snapshot rides along with policy inject — failures must never
    // break preflight; stats are additive context.
    // Counted at most once per `index_stats_cache::FRESH_FOR` and never waited
    // for longer than its budget: a full count of a large index took 12 s.
    let index_stats = {
        let queries = ax_db::queries::QueryBuilder::new(ax.db_pool().clone());
        crate::index_stats_cache::stats_within(
            ax.project_root(),
            crate::index_stats_cache::PREFLIGHT_BUDGET,
            async move { queries.get_stats().await.ok() },
        )
        .await
    };
    stages.lap("index_stats");
    let pending = ax.get_pending_files().await;
    stages.lap("pending_files");

    let mut optional_blocks: Vec<ax_usage::ContextBlock> = policy_blocks;
    // Before the rules: a long policy block pushes a line at its end out of sight.
    // Only for a question: with a task the note went unused 22 times in 24
    // (Preflight quality, round 16), the agent works on the checkout it has.
    let question = !crate::preflight_gate::asks_for_change(&prompt);
    let checkout = if question {
        crate::checkout_note::note_for(ax.project_root())
            .await
            .map(|line| format!("{line}\n\n"))
            .unwrap_or_default()
    } else {
        String::new()
    };
    // A question about a rule, in a checkout far behind main: the rules made since.
    let checkout = if !checkout.is_empty() && asks_about_rules(&prompt) {
        match crate::checkout_note::policy_for(ax.project_root(), &prompt).await {
            Some(note) => format!("{checkout}{note}\n\n"),
            None => checkout,
        }
    } else {
        checkout
    };
    stages.lap("checkout_note");
    let mut inject = format!(
        "# Ax context\n\nProject: `{}`\n\n{checkout}{}",
        ax_usage::project_scope(ax.project_root()),
        crate::smart_output::policy_markdown(&policy_inject)
    );
    if let Some(block) = index_block(
        index_stats.as_ref(),
        &pending,
        session_delivered.as_ref(),
        &mut delivered,
    ) {
        optional_blocks.push(block);
    }
    // The archive hint is found by the prompt: not for a run with matching off.
    let archive = run.is_none_or(|run| run.matching);
    optional_blocks.extend(memory_blocks(ax, &prompt, &files, &memories, archive).await);
    stages.lap("memory_blocks");
    if run.is_none() {
        optional_blocks.extend(turn_history_block(ax, &prompt, &files, &gate).await);
        let (period, blocks) = chat_history_blocks(ax, &prompt, &params).await;
        // The overview of a named period is the answer itself: it is always sent.
        if let Some(period) = period {
            if !inject.is_empty() {
                inject.push('\n');
            }
            inject.push_str(&period);
        }
        optional_blocks.extend(blocks);
    }
    stages.lap("turn_history");
    if let Some(run) = run {
        for (table, kind, ids) in [("specs", "spec", &run.specs), ("plans", "plan", &run.plans)] {
            for id in ids {
                let body = named_document(ax, table, id).await?;
                optional_blocks.push(ax_usage::ContextBlock {
                    id: format!("{kind}:{id}"),
                    class: ax_usage::ContextClass::HighValue,
                    text: format!("## {kind} {id}\n\n{body}"),
                });
            }
        }
    }
    if run.is_none() && ax_memory::is_history_question(&prompt) {
        if !inject.is_empty() {
            inject.push('\n');
        }
        inject.push_str("<ax_history_hint>This asks about earlier work: call ax_history with the file, symbol, topic or period (\"last week\", \"gisteren\", a date). A period alone lists every chat and commit per day; a topic lists dated turns, commits and the chats about it from every folder.</ax_history_hint>");
    }

    match ax_core::review_language::resolve_for_project(ax.project_root()) {
        Ok(language) => {
            if !inject.is_empty() {
                inject.push('\n');
            }
            let line = ax_core::review_language::review_language_line(language);
            if gate.keep(
                "review_language",
                &["pr", "pull request", "review", "comment", "github"],
                &line,
                "ax_status",
            ) {
                inject.push_str(&line);
            }
        }
        Err(error) => {
            if !inject.is_empty() {
                inject.push('\n');
            }
            inject.push_str(&error);
        }
    }

    stages.lap("review_language");
    // A run has no chat: no session notes, no chat-bound spec and no budget
    // notice of an interactive session.
    if run.is_none() {
        session_context(
            ax,
            &params,
            session_delivered.as_ref(),
            &mut delivered,
            &mut inject,
            &mut optional_blocks,
            &mut gate,
        )
        .await;
        stages.lap("session_context");

        let notes = ax_memory::project_notes::preflight_block(
            ax.project_root(),
            params.get("prompt").and_then(Value::as_str).unwrap_or(""),
            ax_memory::project_notes::PREFLIGHT_BUDGET_CHARS,
        );
        // Only the notes whose own line is about the prompt: the whole list went
        // with every prompt that shared one word with it, and was not used.
        // A question needs a note line that is clearly about it: one shared word
        // ("commit") brought the commit conventions to "what did commit X do".
        // 0.6 still let "admin" in install-admin.ps1 bring the admin-ui notes
        // to "when did install-admin.ps1 change" (round 19).
        let min = if gate.change { 0.3 } else { 0.75 };
        if let Some(notes) = gate.filter_lines_at(
            "project_memory",
            &notes,
            "ax_project_memory / ax notes show",
            min,
        ) {
            if !inject.is_empty() {
                inject.push('\n');
            }
            inject.push_str(&ax_section("project_memory", &notes));
        }
        stages.lap("project_memory");

        earlier_work_section(
            ax,
            params.get("prompt").and_then(Value::as_str).unwrap_or(""),
            &ax_usage::session_from_args(&params).unwrap_or_default(),
            gate.enabled,
            session_delivered.as_ref(),
            &mut delivered,
            &mut inject,
        )
        .await;
        stages.lap("earlier_work");

        // A chat whose context was compacted gets back what ax kept of it:
        // once per compaction, whichever of the prompt hook and this
        // preflight comes first.
        if let Some(block) = crate::recovery::block(
            ax.project_root(),
            &ax_usage::session_from_args(&params).unwrap_or_default(),
            params.get("prompt").and_then(Value::as_str).unwrap_or(""),
            // The notes went with this reply in full: not a "none" or an
            // "unchanged" line.
            inject.contains("<ax_working_context hash=") && !inject.contains(" unchanged/>"),
        )
        .await
        {
            gate.count("recovery", block.len(), true);
            if !inject.is_empty() {
                inject.push('\n');
            }
            inject.push_str(block.trim_end());
        }
        stages.lap("recovery");

        // A new chat knows nothing of the project's last sessions: once per
        // chat, where work was left, the sessions on this branch first.
        if !follow_up && !shown_once.iter().any(|n| n == "resume") {
            let current = ax_usage::session_from_args(&params).unwrap_or_default();
            // The prompt hook of this turn may have sent it already.
            let hooked = ax_memory::intel::resume_shown_within(
                ax.project_root(),
                ax_memory::intel::now_ms(),
                HOOK_RESUME_WINDOW_MS,
            );
            if hooked {
                newly_shown.push("resume".into());
            } else if let Some(block) = resume_block(
                ax,
                &current,
                params.get("prompt").and_then(Value::as_str).unwrap_or(""),
                None,
                // An agent that does not work in this checkout (a worktree, a
                // session over the remote server) names its own branch.
                params
                    .get("branch")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|b| !b.is_empty()),
            )
            .await
            {
                gate.count("resume", block.len(), false);
                if !inject.is_empty() {
                    inject.push('\n');
                }
                inject.push_str(&ax_section("where_you_left_off", &block));
                newly_shown.push("resume".into());
            }
            stages.lap("resume");
        }

        // What every kept turn holds on the subject the prompt names: the
        // sessions that worked on it, however long ago. The sections above look
        // two weeks back; a task on something older got nothing (recall lab).
        {
            let chat = ax_usage::session_from_args(&params).unwrap_or_default();
            let alike = AlikeCell::new();
            if let Some(block) = subject_history_block(
                ax,
                params.get("prompt").and_then(Value::as_str).unwrap_or(""),
                &chat,
                &inject,
                &alike,
            )
            .await
            {
                gate.count("subject_history", block.len(), false);
                if !inject.is_empty() {
                    inject.push('\n');
                }
                inject.push_str(&ax_section("subject_history", &block));
            }
            stages.lap("subject_history");
            // What the person asked before in other chats that reads like
            // this prompt: most tasks name no subject by a name.
            if let Some(block) = asked_before_block(
                ax,
                params.get("prompt").and_then(Value::as_str).unwrap_or(""),
                &chat,
                &inject,
                &alike,
            )
            .await
            {
                gate.count("asked_before", block.len(), false);
                if !inject.is_empty() {
                    inject.push('\n');
                }
                inject.push_str(&ax_section("asked_before", &block));
            }
            stages.lap("asked_before");
        }

        // A short prompt that fits two topics equally: say so, instead of guessing one.
        {
            let root = ax.project_root().to_path_buf();
            let text = params
                .get("prompt")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let tied = tokio::task::spawn_blocking(move || {
                ax_memory::intel::ambiguous_topics(&root, &text)
            })
            .await
            .unwrap_or_default();
            if !tied.is_empty() {
                let line = format!(
                    "This prompt fits these topics equally: {}. Ask which one is meant before building, or read each with ax_project_memory action=get.",
                    tied.join(", ")
                );
                if !inject.is_empty() {
                    inject.push('\n');
                }
                inject.push_str(&ax_section("which_topic", &line));
            }
            stages.lap("which_topic");
        }

        // One line for tracked PRs and work items the prompt names, with their age.
        if let Some(line) = ax_usage::tracker::pointer(
            ax.project_root(),
            params.get("prompt").and_then(Value::as_str).unwrap_or(""),
        )
        .await
        {
            if !inject.is_empty() {
                inject.push('\n');
            }
            inject.push_str(&format!("<ax_tracker>{line}</ax_tracker>"));
        }
        // Unread bridge messages for the calling agent: a short block, or nothing.
        let client = params
            .get(crate::server::SESSION_ARG)
            .and_then(|s| s.get("client"))
            .and_then(Value::as_str);
        if let Some(block) = crate::bridge_tool::preflight_inbox(client).await {
            if !inject.is_empty() {
                inject.push('\n');
            }
            inject.push_str(&block);
        }
        stages.lap("bridge_inbox");
        // Durable facts in the agents' session-state folders become proposals,
        // in the background, at most once per AX_STATE_SCAN_HOURS (default 6).
        if !cfg!(test) {
            crate::state_scan::spawn_if_due(ax.project_root(), Some(ax.db_pool().clone()));
        }

        let chat = chat_of(&params);
        let spec_text =
            ax_usage::gated_preflight_block(ax.db_pool(), ax.project_root(), &chat).await;
        stages.lap("spec");
        let spec_shown = !spec_text.is_empty()
            && spec_text != "none"
            && (!gate.enabled
                || ax_usage::session_has_bound_spec(ax.db_pool(), &chat).await
                || (gate.change
                    && gate.keep("spec", &[spec_text.as_str()], &spec_text, "ax spec show")));
        if gate.enabled && !spec_shown && !spec_text.is_empty() && spec_text != "none" {
            gate.leave_out("spec", "ax spec show");
        }
        if spec_shown {
            gate.shown.insert("spec".into());
        }
        if spec_shown || (!gate.enabled && !spec_text.is_empty()) {
            if !inject.is_empty() {
                inject.push('\n');
            }
            inject.push_str(&ax_section("spec", &spec_text));
        }

        // What this turn itself is bound to: the spec its prompt or its files
        // name, or the one the turns before it on its branch were bound to.
        // The session's binding above says nothing of that.
        if let Some(text) = turn_spec_block(
            ax.project_root(),
            params.get("prompt").and_then(Value::as_str).unwrap_or(""),
            &string_list(params.get("files")),
            params.get("branch").and_then(Value::as_str),
            None,
            newly_shown.iter().any(|n| n == "resume"),
        )
        .await
        {
            if !inject.is_empty() {
                inject.push('\n');
            }
            inject.push_str(&ax_section("turn_spec", &text));
        }

        // Approved specs (docs/specs/<id>/SPEC.md) this prompt touches: the
        // ones a sent rule names, and the closest by topic.
        if gate.enabled {
            let hits = spec_hits.as_slice();
            let mut decisions = Vec::new();
            for h in hits {
                decisions.push(crate::spec_decisions::decision_of(ax.db_pool(), &h.id).await);
            }
            let block = crate::preflight_gate::earlier_block(hits, &decisions);
            if !block.is_empty() {
                gate.count("earlier", block.len(), true);
                for (h, d) in hits.iter().zip(decisions.iter()) {
                    if d.is_some() {
                        gate.shown.insert(format!("decision:{}", h.id));
                    }
                    gate.shown.insert(format!("spec:{}", h.id));
                    gate.reasons.push((format!("spec:{}", h.id), h.via.clone()));
                }
                if !inject.is_empty() {
                    inject.push('\n');
                }
                inject.push_str(&block);
            }
        }

        if let Ok((decision, text)) = ax_usage::budget_check(Some(ax.project_root())).await {
            if decision != "allow" && !text.is_empty() {
                // The budget notice is shown once per session and compact,
                // unless the prompt is about budget or cost.
                let about_budget = gate
                    .score(
                        "budget",
                        &ax_policy::relevance::Item {
                            labels: vec![
                                "cost",
                                "costs",
                                "spend",
                                "spending",
                                "kosten",
                                "euro",
                                "overspend",
                            ],
                            ..Default::default()
                        },
                    )
                    .related();
                let first_time = !shown_once.iter().any(|n| n == "budget") && !follow_up;
                if !gate.enabled {
                    if !inject.is_empty() {
                        inject.push('\n');
                    }
                    inject.push_str(&text);
                } else if about_budget || first_time {
                    let line = compact_budget_notice(&text);
                    gate.count("budget", line.len(), about_budget);
                    if !inject.is_empty() {
                        inject.push('\n');
                    }
                    inject.push_str(&line);
                    newly_shown.push("budget".into());
                    gate.shown.insert("budget".into());
                } else {
                    gate.leave_out("budget notice (shown earlier)", "ax_status");
                }
            }
        }
    }

    stages.lap("budget_check");
    let has_directive = run.is_none() && detect_directive(&prompt);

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
    stages.lap("directive");
    // Where the symbols and files the prompt names live: a few lines, part of
    // the required context (the agent fetched exactly these right after
    // preflight; see tests/preflight_retrieval_eval.rs).
    if !follow_up {
        if let Some(block) = crate::prompt_code::block(ax.db_pool(), &prompt).await {
            inject.push_str("\n\n");
            inject.push_str(&block);
        }
    }
    stages.lap("prompt_code");
    let (ice_context, ice_error) = source_context(ax, &params, &prompt, &files, &result).await;
    stages.lap("source_context");
    let settings = ax_usage::load_settings(Some(ax.project_root()));
    let budget = match run {
        Some(run) => Some(run.max_tokens),
        None => settings.context_budget_tokens,
    };
    let reserve = settings
        .context_memory_tokens
        .unwrap_or(ax_usage::MEMORY_RESERVE_TOKENS);
    if gate.enabled {
        optional_blocks = optional_blocks
            .into_iter()
            .filter_map(|mut block| {
                match block.id.as_str() {
                    "history:chats" | "history:recent" => {
                        let fetch = "ax_history";
                        block.text = gate.filter_lines(&block.id, &block.text, fetch)?;
                    }
                    "metamemory" => {
                        let text = block.text.clone();
                        if !gate.keep(
                            "archive cues",
                            &[text.as_str()],
                            &text,
                            "ax_recall depth=archive",
                        ) {
                            return None;
                        }
                    }
                    _ => gate.count(&block.id, block.text.len(), true),
                }
                Some(block)
            })
            .collect();
        let line = gate.left_out_line();
        if !line.is_empty() {
            inject.push('\n');
            inject.push_str(&line);
        }
    }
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
    let rows = match policy_rows {
        Some(rows) => Ok(rows),
        None => ax.policy_rows().await,
    };
    stages.lap("assemble");
    let (rule_rows, skill_rows) = match rows {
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
    let sources = policy_sources(
        &rule_rows,
        &skill_rows,
        &result,
        session_delivered.as_ref(),
        &mut delivered,
    );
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
    stages.lap("policy_rows");
    // The neural ranker records its totals; a run leaves it alone.
    let neural = run.is_none();
    if neural {
        if let Some(block) =
            crate::neural_tool::predicted_block(ax.project_root(), ax.db_pool(), &prompt).await
        {
            blocks.push(block);
        }
    }
    let ranked = if neural {
        crate::neural_tool::maybe_reorder(ax.project_root(), &prompt, &mut blocks)
    } else {
        None
    };
    stages.lap("neural");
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
    let ctx_id = params
        .get(crate::server::SESSION_ARG)
        .and_then(|s| s.get("ctx"))
        .and_then(Value::as_str)
        .map(str::to_string);
    if let Some(ctx_id) = &ctx_id {
        // The marker the caller passes back as `ctx`: only then are bodies it
        // already holds sent as references.
        let mut held: std::collections::BTreeSet<&str> = session_delivered
            .as_ref()
            .map(|m| m.keys().map(String::as_str).collect())
            .unwrap_or_default();
        held.extend(delivered.iter().map(|(k, _)| k.as_str()));
        let marker = format!(
            "\n<ax_ctx id=\"{ctx_id}\" held=\"{}\">Pass ctx=\"{ctx_id}\" (CLI --ctx {ctx_id}) on your next preflight in this context window to get references instead of bodies you hold. A subagent, or this agent after a compaction or /clear, leaves it out.</ax_ctx>",
            held.len()
        );
        if let Some(text) = out.get("inject").and_then(Value::as_str) {
            out["inject"] = json!(format!("{text}{marker}"));
        }
        out["ctx"] = json!({ "id": ctx_id, "held": held.len() });
        out[crate::server::CTX_KEY] = json!(ctx_id);
    }
    if !newly_shown.is_empty() {
        out[crate::server::SHOWN_ONCE_KEY] = json!(newly_shown);
    }
    if gate.enabled {
        let total = out
            .get("inject")
            .and_then(Value::as_str)
            .map_or(0, str::len);
        out["noise"] = gate.noise(total);
        let used = crate::preflight_gate::used_arg(&params);
        let shown: Vec<String> = gate.shown.iter().cloned().collect();
        crate::preflight_gate::record_feedback(ax.project_root(), &shown, &used);
        out["blocks"] = json!(shown);
        out["relevance"] = json!(gate
            .reasons
            .iter()
            .map(|(k, v)| (k.clone(), json!(v)))
            .collect::<serde_json::Map<_, _>>());
    }
    if !delivered.is_empty() {
        out[crate::server::DELIVERED_KEY] = json!(delivered);
    }
    stages.lap("context_budget");
    if let Some(offline) = offline {
        out["offline"] = offline;
    }
    if let Some(added) = model_added {
        out["modelContext"] = json!({ "addedMemories": added });
    }
    // A run's context build is not an interactive preflight: it adds no
    // `preflight.*` timings.
    if run.is_none() {
        let timings = stages.finish();
        crate::verbose::push_line(format!("preflight timings {timings}"));
        out["timings"] = timings;
    }
    Ok(out)
}

/// The budget notice on one line: `AX BUDGET … · 1078% of monthly budget consumed · …`.
fn compact_budget_notice(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    format!(
        "<ax_budget>{}</ax_budget>",
        ax_utils::truncate_chars(&line, 240, "…")
    )
}

/// One bounded offline import for preflight. `None` when there is nothing
/// to report (no spool, or nothing pending); otherwise the counts, so an
/// agent sees that offline work arrived or is waiting.
async fn offline_sync_report(ax: &Ax) -> Option<Value> {
    use ax_memory::offline::SyncOutcome;
    // `"offline"` in ax.json decides whether preflight imports, and its budget.
    let result = ax_usage::offline::sync_for(
        ax.project_root(),
        ax.db_pool(),
        ax_offline::Trigger::Preflight,
    )
    .await?;
    if let Some(error) = &result.snapshot_error {
        crate::verbose::push_line(format!("offline snapshot: {error}"));
    }
    match result.outcome {
        SyncOutcome::NoSpool | SyncOutcome::Idle | SyncOutcome::Disabled => None,
        SyncOutcome::ProjectMismatch { manifest, database } => {
            crate::verbose::push_line(format!(
                "offline sync skipped: manifest project {manifest} is not this database ({database})"
            ));
            Some(json!({ "status": "project_mismatch" }))
        }
        SyncOutcome::Ran(r) => {
            crate::verbose::push_line(format!("offline sync {r:?}"));
            Some(json!({
                "status": if r.store_error.is_some() { "store_unavailable" } else if r.budget_exhausted { "partial" } else { "done" },
                "accepted": r.accepted,
                "alreadyImported": r.already_imported,
                "deferred": r.deferred,
                "conflicts": r.conflicts,
                "rejected": r.rejected,
            }))
        }
    }
}

/// One block per matched rule and skill that is not always delivered
/// (neither `alwaysApply` nor CRITICAL); the budget may drop them.
fn optional_policy_blocks(
    ax: &Ax,
    session: Option<&Value>,
    result: &MatchResult,
    delivered: &mut Vec<(String, u64)>,
) -> Vec<ax_usage::ContextBlock> {
    let mut policy_blocks = Vec::new();
    for r in result.rules.iter() {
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
    for s in result.skills.iter() {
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
    policy_blocks
}

/// The index snapshot block, unless this session already has the same one.
/// It is required while files are pending or the source store is behind.
fn index_block(
    index_stats: Option<&ax_types::GraphStats>,
    pending: &[ax_types::PendingFile],
    session_delivered: Option<&std::collections::HashMap<String, u64>>,
    delivered: &mut Vec<(String, u64)>,
) -> Option<ax_usage::ContextBlock> {
    let mut found = None;
    if index_stats.is_some() || !pending.is_empty() {
        let block = crate::smart_output::index_context(index_stats, pending);
        if !block.is_empty() {
            let mut index_text = String::new();
            push_once(
                &mut index_text,
                "block:index",
                &block,
                session_delivered,
                delivered,
            );
            if !index_text.is_empty() {
                found = Some(ax_usage::ContextBlock {
                    id: "block:index".into(),
                    class: if pending.is_empty()
                        && index_stats
                            .and_then(ax_core::stats_format::source_store_warning)
                            .is_none()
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
    found
}

/// The titles of the matched memories, plus a hint at related archived ones.
async fn memory_blocks(
    ax: &Ax,
    prompt: &str,
    files: &[String],
    memories: &[ax_memory::MemoryMatch],
    archive: bool,
) -> Vec<ax_usage::ContextBlock> {
    let mut blocks = Vec::new();
    if !memories.is_empty() {
        let block = ax_memory::format_memory_match_titles(memories);
        if !block.is_empty() {
            blocks.push(ax_usage::ContextBlock {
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
        let archive_hits = if !archive {
            Vec::new()
        } else {
            ax_memory::search(
                ax.db_pool(),
                &ax_memory::SearchRequest {
                    query: prompt.to_string(),
                    cue: None,
                    id: None,
                    depth: ax_memory::Depth::Archive,
                    files: files.to_vec(),
                    limit: 5,
                },
            )
            .await
            .unwrap_or_default()
        };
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
            blocks.push(ax_usage::ContextBlock {
                id: "metamemory".into(),
                class: ax_usage::ContextClass::Optional,
                text: format!("<ax_metamemory>{line}</ax_metamemory>"),
            });
        }
    } else {
        crate::verbose::push_line("enrich memories none");
    }
    blocks
}

/// Characters the chat history blocks of a preflight may use.
const CHAT_HISTORY_CHARS: usize = 1_500;
const OVERVIEW_CHARS: usize = 4_000;
const TOPIC_PERIOD_CHARS: usize = 3_000;

/// History from the chats of every folder: for a question about a period the
/// overview of that period; otherwise the earlier chats about the prompt and
/// this project's latest turns from other chats.
/// "Which pull requests were merged yesterday?": a question about merges, not words to search.
/// A question about what was asked, said or decided: its answer is in the chats of the
/// period, not in the overview of the work ("wat heb ik vorige week gedaan").
fn asks_what_was_said(rest: &str) -> bool {
    const VERBS: &[&str] = &[
        "gevraagd",
        "vroeg",
        "gezegd",
        "zei",
        "verteld",
        "besloten",
        "besloot",
        "afgesproken",
        "asked",
        "said",
        "told",
        "decided",
        "agreed",
    ];
    rest.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| VERBS.contains(&w))
}

/// A prompt that asks about a rule, agreement or convention.
pub fn asks_about_rules(prompt: &str) -> bool {
    let lower = prompt.to_lowercase();
    [
        "regel",
        "afspraak",
        "afgesproken",
        "conventie",
        "beleid",
        "rule",
        "policy",
        "convention",
        "agreement",
    ]
    .iter()
    .any(|w| lower.contains(w))
}

fn asks_merged_pull_requests(rest: &str) -> bool {
    let text = format!(" {} ", rest.to_lowercase());
    let pr = [
        "pull request",
        "pull-request",
        " pr ",
        " pr's",
        " prs ",
        " pr-",
    ]
    .iter()
    .any(|w| text.contains(w));
    pr && text.contains("merge")
}

/// The pull requests merged in the period, from the commits of this project.
async fn merged_pull_requests(root: &Path, since: i64, until: i64) -> Option<String> {
    let json = ax_usage::work_overview::overview_text(Some(root), since, until, 300, true)
        .await
        .ok()?;
    let value: Value = serde_json::from_str(&json).ok()?;
    let lines: Vec<String> = value
        .get("commits")?
        .as_array()?
        .iter()
        .filter_map(|c| {
            let subject = c.get("subject")?.as_str()?;
            let merged = subject.starts_with("Merge pull request #")
                || (subject.trim_end().ends_with(')') && subject.contains(" (#"));
            if !merged {
                return None;
            }
            let at = c.get("atMs").or_else(|| c.get("at_ms"))?.as_i64()?;
            let hash = c.get("hash")?.as_str()?;
            Some(format!(
                "- {} {hash} {subject}",
                ax_usage::work_overview::local_time(at, "%Y-%m-%d %H:%M")
            ))
        })
        .collect();
    let from = ax_usage::work_overview::local_time(since, "%Y-%m-%d");
    let to = ax_usage::work_overview::local_time(until - 1, "%Y-%m-%d");
    Some(format!(
        "<ax_period_history>Pull requests merged {from} – {to}, from the git history of every folder worked in ({} in all):\n{}</ax_period_history>",
        lines.len(),
        if lines.is_empty() { "(none)".to_string() } else { lines.join("\n") }
    ))
}

/// The answer to a prompt that names a period: the pull requests merged in it, the
/// history answer for a topic in it, or the overview of the whole period. The prompt
/// hook sends it too, for an agent that skips preflight. `session` is the
/// chat that asks: its own requests are left out of the period's work.
pub async fn period_answer(ax: &Ax, spoken: &str, session: &str, now: i64) -> Option<String> {
    if let Some(((since, until), rest)) = ax_memory::period_in_question(spoken, now) {
        if asks_merged_pull_requests(&rest) {
            if let Some(list) = merged_pull_requests(ax.project_root(), since, until).await {
                return Some(list);
            }
        }
        // "Wat heb ik je gisterochtend gevraagd over de embedding-modellen?": a topic in
        // a named period. Its answer is what ax_history gives; sent here, the agent
        // need not pick search words and dates of its own.
        if !ax_memory::is_period_only(&rest) && asks_what_was_said(&rest) {
            let ask = ax_usage::work_overview::HistoryAsk {
                query: Some(spoken.to_string()),
                now_ms: now,
                ..Default::default()
            };
            if let Ok(answer) =
                ax_usage::work_overview::answer_history(ax.db_pool(), ax.project_root(), &ask).await
            {
                let mut text: String = answer.text.chars().take(TOPIC_PERIOD_CHARS).collect();
                if text.chars().count() == TOPIC_PERIOD_CHARS {
                    if let Some(end) = text.rfind('\n') {
                        text.truncate(end);
                    }
                    text.push_str("\n…");
                }
                if !text.trim().is_empty() {
                    return Some(format!(
                        "<ax_period_history>What ax_history answers for this question (call it for more):\n{text}</ax_period_history>"
                    ));
                }
            }
        }
        // A question about the period and nothing else, also in words the
        // reader does not know as frame words ("wat heb ik vorige week
        // uitgespookt?"): those got nothing (recall lab, 2026-12-24).
        if ax_memory::is_period_only(&rest) || ax_memory::is_open_period_question(spoken, &rest) {
            // The chat that asks, under each id it has: the one it gave and
            // the sessions that just recorded this very prompt.
            let mut own: Vec<String> = Vec::new();
            if !session.is_empty() {
                own.push(session.to_string());
            }
            if let Some(registry) =
                ax_usage::subject_chats::ChatSubjects::open(ax.project_root()).await
            {
                own.extend(registry.same_chat(spoken, now).await);
            }
            // Every request when that fits; a longer period as its digest, so the
            // whole of it is there: cut at the budget, "last month" showed two days
            // of its twelve (recall lab, 2026-12-23).
            if let Ok(text) = ax_usage::work_overview::overview_within(
                Some(ax.project_root()),
                since,
                until,
                OVERVIEW_CHARS,
                &own,
            )
            .await
            {
                return Some(format!(
                    "<ax_period_history>The work of the period this prompt names, from every chat and folder (ax_history gives it in full):\n{text}</ax_period_history>"
                ));
            }
        }
    }
    None
}

async fn chat_history_blocks(
    ax: &Ax,
    prompt: &str,
    params: &Value,
) -> (Option<String>, Vec<ax_usage::ContextBlock>) {
    let mut blocks = Vec::new();
    let spoken = ax_usage::spoken_text(prompt);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let session = params.get("session").and_then(Value::as_str).unwrap_or("");
    if let Some(period) = period_answer(ax, &spoken, session, now).await {
        return (Some(period), blocks);
    }
    // Many chats that name no project wait under Unassigned: History misses them (F-039).
    if let Some(warning) =
        ax_usage::chat_sources::parked_warning(ax_usage::chat_sources::parked_total_here().await)
    {
        blocks.push(ax_usage::ContextBlock {
            id: "history:parked".into(),
            class: ax_usage::ContextClass::Optional,
            text: format!("<ax_history_parked>{warning}</ax_history_parked>"),
        });
    }
    let current = chat_of(params);
    let hits = ax_usage::work_overview::chat_hits(None, &spoken, None, None, 6)
        .await
        .unwrap_or_default();
    let hits: Vec<_> = hits
        .into_iter()
        .filter(|h| h.session != current && h.score >= 0.5)
        .take(3)
        .collect();
    if !hits.is_empty() {
        let mut text = ax_usage::work_overview::format_chat_hits(&hits, true);
        text.truncate(text.floor_char_boundary(CHAT_HISTORY_CHARS));
        let sessions: Vec<String> = hits.iter().map(|h| h.session.clone()).collect();
        ax_usage::history_use::record_use(
            ax.project_root(),
            ax_usage::history_use::UseKind::Conversation,
            &sessions,
            ax_usage::history_use::UseVia::Preflight,
        )
        .await;
        blocks.push(ax_usage::ContextBlock {
            id: "history:chats".into(),
            class: ax_usage::ContextClass::Optional,
            text: format!(
                "<ax_chat_history>Earlier chats about this (ax durable read --session <id> for one in full):\n{text}</ax_chat_history>"
            ),
        });
    }
    // This project's latest work in other chats, so a new chat starts where they ended.
    let project = ax_usage::project_scope(ax.project_root());
    let since = now - RECENT_WORK_MS;
    if let Ok(chats) =
        ax_usage::work_overview::chats_in_period(Some(&project), since, now, 40).await
    {
        let mut lines = Vec::new();
        let mut chats = chats;
        chats.sort_by_key(|c| std::cmp::Reverse(c.turns.last().map_or(0, |t| t.at_ms)));
        for chat in chats.iter().filter(|c| c.session != current).take(4) {
            if let Some(turn) = chat.turns.iter().rev().find(|t| !t.request.is_empty()) {
                lines.push(recent_work_line(
                    turn.at_ms,
                    &turn.request,
                    turn.answer.as_deref(),
                    chat.source_dir.as_deref(),
                    &chat.session,
                ));
            }
        }
        if !lines.is_empty() {
            blocks.push(ax_usage::ContextBlock {
                id: "history:recent".into(),
                class: ax_usage::ContextClass::Optional,
                text: format!(
                    "<ax_recent_work>Latest requests in this project's other chats (last two days; ax_history fromSession=<Chat> reads one):\n{}</ax_recent_work>",
                    lines.join("\n")
                ),
            });
        }
    }
    (None, blocks)
}

/// One `<ax_recent_work>` line: when, the request, the answer, the folder and
/// the chat it came from, so `ax_history fromSession=<chat>` reads it at once.
fn recent_work_line(
    at_ms: i64,
    request: &str,
    answer: Option<&str>,
    source_dir: Option<&str>,
    session: &str,
) -> String {
    let mut line = format!("- {} \"{}\"", ax_memory::format_when(at_ms), request);
    if let Some(answer) = answer {
        line.push_str(&format!(" → {answer}"));
    }
    if let Some(dir) = source_dir {
        line.push_str(&format!(" (in {dir})"));
    }
    if !session.is_empty() {
        line.push_str(&format!(" · Chat: {session}"));
    }
    line
}

/// How far back a preflight looks for this project's recent work.
const RECENT_WORK_MS: i64 = 2 * 24 * 60 * 60 * 1000;

/// Earlier agent turns about the prompt or the open files.
async fn turn_history_block(
    ax: &Ax,
    prompt: &str,
    files: &[String],
    gate: &crate::preflight_gate::Gate,
) -> Option<ax_usage::ContextBlock> {
    let open_files = project_relative_files(ax.project_root(), files).await;
    let mut turns = ax_memory::related_turns(ax.db_pool(), prompt, &open_files, 3)
        .await
        .unwrap_or_default();
    if gate.enabled {
        // A turn is sent when it is about the prompt's topic and recent, or
        // when it is very close to the prompt.
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        turns.retain(|row| {
            let touched_file = row.files.iter().any(|f| open_files.contains(f));
            let mut labels: Vec<&str> = row.tags.iter().map(String::as_str).collect();
            labels.push(&row.title);
            let score = gate.score(
                "history",
                &ax_policy::relevance::Item {
                    labels,
                    text: &row.body,
                    ..Default::default()
                },
            );
            touched_file
                || (score.related()
                    && crate::preflight_gate::turn_is_current(row.created_at, score.score, now))
        });
    }
    let ids: Vec<String> = turns.iter().map(|t| t.id.clone()).collect();
    let chats = ax_memory::store::session_ids_of(ax.db_pool(), &ids)
        .await
        .unwrap_or_default();
    let turn_block = ax_memory::format_turn_history_block_with_chats(&turns, &chats, 1_200);
    if turn_block.is_empty() {
        return None;
    }
    crate::verbose::push_line(format!(
        "enrich turn history count={} block_chars={}",
        turns.len(),
        turn_block.len()
    ));
    Some(ax_usage::ContextBlock {
        id: "history".into(),
        class: ax_usage::ContextClass::Optional,
        text: turn_block,
    })
}

/// With the context cache on: the cache help line, this chat's id and graph
/// fingerprint, the replies this chat may reuse, its working notes and the
/// nudge to record them.
async fn session_context(
    ax: &Ax,
    params: &Value,
    session_delivered: Option<&std::collections::HashMap<String, u64>>,
    delivered: &mut Vec<(String, u64)>,
    inject: &mut String,
    optional_blocks: &mut Vec<ax_usage::ContextBlock>,
    gate: &mut crate::preflight_gate::Gate,
) {
    if ax_usage::cache_enabled() {
        if !inject.is_empty() {
            inject.push('\n');
        }
        // The context-tool help is in the server instructions; sent here it was
        // never used (Preflight quality).
        let conversation = chat_of(params);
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
            if let Some(nudge) = ax_usage::session_nudge(turns, stale).filter(|nudge| {
                gate.keep(
                    "nudge",
                    &["session", "notes", "working context", "compact"],
                    nudge,
                    "ax_session action=get",
                )
            }) {
                inject.push('\n');
                inject.push_str(&ax_section("nudge", &nudge));
            }
        }
    }
}

/// Source evidence for the prompt (ICE), when `contextMode` asks for it or
/// `AX_ICE_ENABLE=1`. Deterministic retrieval only: no model is called and the
/// working tree is not read.
async fn source_context(
    ax: &Ax,
    params: &Value,
    prompt: &str,
    files: &[String],
    result: &MatchResult,
) -> (
    Option<ax_context::retrieval::RetrievedContext>,
    Option<String>,
) {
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
            prompt,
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
    (ice_context, ice_error)
}

/// Where each matched rule and skill comes from, for those whose provenance
/// this session has not received yet.
fn policy_sources(
    rule_rows: &[ax_policy::types::PolicyRuleRow],
    skill_rows: &[ax_policy::types::PolicySkillRow],
    result: &MatchResult,
    session_delivered: Option<&std::collections::HashMap<String, u64>>,
    delivered: &mut Vec<(String, u64)>,
) -> Vec<Value> {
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
        if session_delivered.and_then(|d| d.get(&key)) != Some(&hash) {
            sources.push(source);
            delivered.push((key, hash));
        }
    }
    sources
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
/// Private args key the remote server sets: the caller does not work in this
/// checkout, so nothing of its turn is read from it.
pub const REMOTE_ARG: &str = "__axRemote";

/// `ax_session action=turn`: keeps one finished turn of `conversation` (the
/// same record `ax turn begin` and `ax turn finish` make). `prompt` and
/// `outcome` are needed; `branch`, `files` and `commits` are the agent's own
/// when it did not work in this checkout (`elsewhere`, always so over the
/// remote server), and `spec`, `plan` and `step` say what the turn worked on.
async fn keep_session_turn(ax: &Ax, conversation: &str, params: &Value) -> Result<Value, String> {
    let text = |key: &str| {
        params
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default()
            .to_string()
    };
    let (prompt, outcome) = (text("prompt"), text("outcome"));
    if prompt.is_empty() || outcome.is_empty() {
        return Err("give prompt (what was asked) and outcome (how the turn ended)".into());
    }
    let remote = params.get(REMOTE_ARG).and_then(Value::as_bool) == Some(true);
    let mut reported = ax_usage::ReportedWork::from_json(params).unwrap_or_default();
    reported.elsewhere |= remote;
    let root = ax.project_root();
    register_chat_session(root, params).await;
    let agent = params.get("agent").and_then(Value::as_str);
    let snap = ax_usage::turn_begin(root, conversation, &prompt, agent).await?;
    let decisions: Vec<String> = params
        .get("decisions")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let receipt = ax_usage::turn_finish(
        root,
        ax.db_pool(),
        conversation,
        &snap.turn_id,
        ax_usage::TurnFinishInput {
            outcome,
            decisions,
            reported: Some(reported.clone()),
            ..Default::default()
        },
    )
    .await?;
    let kept = ax_memory::intel::turn_in(root, conversation, &snap.turn_id);
    let branch = kept.as_ref().map(|d| d.branch.as_str()).unwrap_or_default();
    let spec = kept.as_ref().map(|d| d.spec.as_str()).unwrap_or_default();
    let mut text = format!("Turn {} of session {conversation} is kept", snap.turn_id);
    if !branch.is_empty() {
        text.push_str(&format!(", on branch {branch}"));
    }
    if !spec.is_empty() {
        text.push_str(&format!(", bound to {spec}"));
    }
    text.push_str(&format!(
        ": {} file(s), {} commit(s).",
        receipt.files.len(),
        receipt.commits.len()
    ));
    if reported.elsewhere && reported.branch.is_empty() {
        text.push_str(" It names no branch, so it belongs to no feature: pass branch.");
    }
    Ok(json!({ "text": text, "session": conversation, "turn": snap.turn_id, "receipt": receipt }))
}

/// Private args key: preflight calls in this chat since its last `ax_session` write.
pub(crate) const TURNS_ARG: &str = "__axTurns";

/// Register the chat a preflight or session call names in the session registry, so a
/// session is listed from its first call on. Only a chat the caller named (the
/// connection's chat or an explicit `session`) is registered; a failure is logged and
/// never fails the call (`ax sessions repair` finds the session later).
async fn register_chat_session(root: &Path, params: &Value) {
    let named = params
        .get(CHAT_ARG)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| ax_usage::session_from_args(params));
    let Some(id) = named.filter(|id| ax_usage::checked_session_id(id).is_ok()) else {
        return;
    };
    let text = |keys: &[&str]| {
        keys.iter().find_map(|k| {
            params
                .get(*k)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        })
    };
    let input = ax_usage::RegisterSession {
        session_id: id.clone(),
        source: "mcp".into(),
        agent: text(&["agent", "agentProvider"]),
        external_chat_id: text(&["externalChatId", "external_chat_id"]),
        title: text(&["title"]),
        ..ax_usage::RegisterSession::default()
    };
    if let Err(error) = ax_usage::register_session(root, input).await {
        // A deleted session stays deleted; its next call is not a failure.
        if error.contains("was deleted") {
            tracing::debug!("session registry: {error}");
        } else {
            tracing::warn!("session registry: {id} not registered ({error})");
        }
    }
}

fn chat_of(params: &Value) -> String {
    match params.get(CHAT_ARG).and_then(Value::as_str) {
        Some(chat) => chat.to_string(),
        None => {
            ax_usage::session_from_args(params).unwrap_or_else(crate::chat_session::mint_session)
        }
    }
}

/// "Earlier work on <topic>": for the prompt's topic, the last turns about it
/// (with their session), commits, decisions, the note and the artifacts. A
/// later turn of the same session that would get the same block gets one line
/// instead, as the session already holds it (the delivered-hash mechanism).
async fn earlier_work_section(
    ax: &Ax,
    prompt: &str,
    session: &str,
    gated: bool,
    session_delivered: Option<&std::collections::HashMap<String, u64>>,
    delivered: &mut Vec<(String, u64)>,
    inject: &mut String,
) {
    let root = ax.project_root().to_path_buf();
    let (text, chat) = (prompt.to_string(), session.to_string());
    let work = tokio::task::spawn_blocking(move || {
        ax_memory::intel::earlier_work_for(&root, &text, &chat, 4)
    })
    .await
    .ok()
    .flatten();
    let Some(work) = work else {
        return;
    };
    // Gated: only when the prompt names the topic, picks up earlier work, or
    // an earlier turn covers most of what it names. Matched on topic alone it
    // went unused in every scored call (round 17).
    if gated && !work.close && !earlier_work_wanted(prompt, &work.topic) {
        return;
    }
    let decisions =
        crate::intel_tool::topic_memories(ax.db_pool(), &work.topic.replace('-', " "), 3).await;
    let block = ax_memory::intel::format_earlier_work(
        &work,
        &decisions,
        ax_memory::intel::EARLIER_WORK_BUDGET_CHARS,
    );
    let key = format!("block:earlier_work:{}", work.topic);
    let hash = ax_policy::format::content_hash(&block);
    let body = if session_delivered.and_then(|d| d.get(&key)) == Some(&hash) {
        ax_memory::intel::earlier_work_reminder(&work)
    } else {
        if session_delivered.is_some() {
            delivered.push((key, hash));
        }
        block
    };
    if !inject.is_empty() {
        inject.push('\n');
    }
    inject.push_str(&ax_section("earlier_work", &body));
}

/// What a prompt says and who sent it when that was not the person: the
/// reader [`ax_memory::intel::resume`] uses for a turn that never ended.
pub(crate) fn read_prompt(prompt: &str) -> (String, String) {
    (
        ax_usage::envelope::unwrap(prompt).text,
        ax_usage::envelope::speaker(prompt),
    )
}

/// How long after the prompt hook sent the new-chat block the agent's own first
/// preflight leaves it out.
const HOOK_RESUME_WINDOW_MS: i64 = 120_000;

/// What `prompt` is about, for matching rules and skills: its own words, and
/// for a reply ("yes", "go on") the question the chat's last turn closed with.
pub async fn prompt_subject(root: &Path, prompt: &str, session: &str) -> String {
    let (at, text, chat) = (root.to_path_buf(), prompt.to_string(), session.to_string());
    let asked =
        tokio::task::spawn_blocking(move || ax_memory::intel::answered_by(&at, &chat, &text))
            .await
            .ok()
            .flatten();
    match asked {
        Some(asked) => format!("{prompt}\n{asked}"),
        None => prompt.to_string(),
    }
}

/// The history a prompt hook adds for a chat: where work was left (the first
/// prompt of a new chat) and the earlier work the prompt is about. Empty when
/// there is neither; an agent that never calls preflight gets it this way.
pub async fn hook_history(ax: &Ax, prompt: &str, session: &str, folder: Option<&Path>) -> String {
    let mut out = String::new();
    // A chat whose context was compacted gets back what ax kept of it, first.
    if let Some(block) = crate::recovery::block(ax.project_root(), session, prompt, false).await {
        out.push_str(&block);
    }
    let root = ax.project_root().to_path_buf();
    let chat = session.to_string();
    let new_chat = tokio::task::spawn_blocking(move || {
        ax_memory::intel::claim_resume(&root, &chat, ax_memory::intel::now_ms())
    })
    .await
    .unwrap_or(false);
    let alike = AlikeCell::new();
    if new_chat {
        // The requests like the prompt, which the sections below read, are
        // looked up while git names the changed files: neither reads what the
        // other writes. After the chats are read in, as both read those.
        import_chats_for_new_chat().await;
        let (asked, speaker) = read_prompt(prompt);
        let asked = ax_usage::spoken_text(&asked);
        let by_person = speaker.is_empty() && !ax_memory::intel::is_unlabelled_notification(&asked);
        let (block, ()) = tokio::join!(
            resume_after_import(ax, session, prompt, folder, None),
            async {
                if by_person {
                    let now = ax_memory::intel::now_ms();
                    alike
                        .get_or_init(|| {
                            alike_requests(ax.db_pool(), ax.project_root(), &asked, session, now)
                        })
                        .await;
                }
            }
        );
        if let Some(block) = block {
            out.push_str(&ax_section("where_you_left_off", &block));
        }
    }
    // An agent that never calls preflight is told its turn's spec here.
    if let Some(text) =
        turn_spec_block(ax.project_root(), prompt, &[], None, folder, new_chat).await
    {
        out.push_str(&ax_section("turn_spec", &text));
    }
    let mut delivered = Vec::new();
    earlier_work_section(ax, prompt, session, true, None, &mut delivered, &mut out).await;
    if let Some(block) = subject_history_block(ax, prompt, session, &out, &alike).await {
        out.push_str(&ax_section("subject_history", &block));
    }
    if let Some(block) = asked_before_block(ax, prompt, session, &out, &alike).await {
        out.push_str(&ax_section("asked_before", &block));
    }
    // A project that keeps commands tells the chat how a check gets a status
    // of its own: when the chat starts, and after a check that left none.
    let (at, chat) = (ax.project_root().to_path_buf(), session.to_string());
    let hint = tokio::task::spawn_blocking(move || {
        ax_memory::intel::actions::chat_hint(&at, &chat, new_chat)
    })
    .await
    .ok()
    .flatten();
    if let Some(hint) = hint {
        out.push_str(&ax_section("checks", &hint));
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out
}

/// "Earlier work on <subject>, from every kept turn and recorded chat": the
/// next page of what the whole history holds on the subject the prompt names
/// (see [`ax_memory::subject`]): the kept turns, and the chats of the session
/// registry that ax kept no turn of ([`ax_usage::subject_chats`]). Only for
/// what the person wrote: a host's notification names no subject. `shown` is
/// the history this preflight already holds; a session it names is not given
/// twice.
async fn subject_history_block(
    ax: &Ax,
    prompt: &str,
    session: &str,
    shown: &str,
    alike: &AlikeCell,
) -> Option<String> {
    let (asked, speaker) = read_prompt(prompt);
    let asked = ax_usage::spoken_text(&asked);
    if !speaker.is_empty() || ax_memory::intel::is_unlabelled_notification(&asked) {
        return None;
    }
    let (pool, root) = (ax.db_pool(), ax.project_root());
    let now = ax_memory::intel::now_ms();
    let (named, chats, aliases) = subject_and_chats(pool, root, &asked, session, now).await?;
    // The sessions that asked something like this prompt come first. Not for
    // a follow-up that names no subject itself, and not for a prompt that got
    // its page a moment ago.
    let given = ax_memory::subject::given_page(root, session, &asked, now).is_some();
    let like = if named.is_empty() || given {
        Vec::new()
    } else {
        match alike
            .get_or_init(|| alike_requests(pool, root, &asked, session, now))
            .await
        {
            Some(found) => found.for_subject(&chats).await,
            None => Vec::new(),
        }
    };
    ax_memory::subject::subject_block_with(
        pool, root, &asked, session, shown, now, named, chats, aliases, &like,
    )
    .await
}

/// The subject `asked` names, in the kept turns or else in the registry's
/// chats; the registry's chats on the subject the block is about (that one,
/// or the one chat `session` named just before); and the other ids the
/// registry has for the chat that asks. The registry is opened only when
/// there is something to look up in it.
pub(crate) async fn subject_and_chats(
    pool: &sqlx::SqlitePool,
    root: &Path,
    asked: &str,
    session: &str,
    now: i64,
) -> Option<(
    Vec<String>,
    Vec<ax_memory::subject::SubjectSession>,
    Vec<String>,
)> {
    use ax_usage::subject_chats::ChatSubjects;
    let mut named = match ax_memory::subject::subject_of(pool, asked).await {
        Ok(named) => named,
        Err(error) => {
            tracing::warn!("subject history left out: {error}");
            return None;
        }
    };
    let mut registry: Option<ChatSubjects> = None;
    if named.is_empty() {
        // A name written as one that the kept turns do not hold. One they
        // hold and did not take (most turns hold it, or it is no name there)
        // is no subject in the chats either: "ax-admin" was one, as few chat
        // entries hold it (real-prompt replay, 2026-12-23).
        let mut names = Vec::new();
        for name in ax_memory::subject::name_candidates(asked) {
            if name.compound
                && ax_memory::subject::kept_turns_with(pool, &name.phrase)
                    .await
                    .unwrap_or(i64::MAX)
                    < 2
            {
                names.push(name);
            }
        }
        if !names.is_empty() {
            registry = ChatSubjects::open(root).await;
            if let Some(chats) = &registry {
                named = chats.subject_of(&names).await;
            }
        }
    }
    let about = if named.is_empty() {
        ax_memory::subject::carried_subject(root, session, asked, now)
    } else {
        Some(named.clone())
    };
    let Some(about) = about else {
        return Some((named, Vec::new(), Vec::new()));
    };
    if registry.is_none() {
        registry = ChatSubjects::open(root).await;
    }
    let Some(registry) = &registry else {
        return Some((named, Vec::new(), Vec::new()));
    };
    // The chat that asks, under each id it has: the one it gave, the ones an
    // earlier prompt of it showed, and the sessions that just recorded this
    // very prompt (the host's hook, an importer).
    let aliases: Vec<String> = registry
        .same_chat(asked, now)
        .await
        .into_iter()
        .filter(|id| id != session)
        .collect();
    let mut own = ax_memory::subject::known_aliases(root, session);
    own.extend(aliases.iter().cloned());
    if !session.is_empty() {
        own.push(session.to_string());
    }
    let chats = registry.sessions_on(&about, &own).await;
    Some((named, chats, aliases))
}

/// "Asked before in other chats": the earlier requests that read most like
/// the prompt, from the kept turns and from the registry's chats, each with
/// how it ended (see [`ax_memory::asked`]). A task names what it is about in
/// everyday words more often than by a name; the subject section needs a
/// name. Only for what the person wrote, once per chat and request. `shown`
/// is the history this preflight already holds: a session or a turn it names
/// is not given twice.
async fn asked_before_block(
    ax: &Ax,
    prompt: &str,
    session: &str,
    shown: &str,
    alike: &AlikeCell,
) -> Option<String> {
    use ax_memory::asked::Begin;
    let (asked, speaker) = read_prompt(prompt);
    let asked = ax_usage::spoken_text(&asked);
    if !speaker.is_empty() || ax_memory::intel::is_unlabelled_notification(&asked) {
        return None;
    }
    let (pool, root) = (ax.db_pool(), ax.project_root());
    let now = ax_memory::intel::now_ms();
    let already = match ax_memory::asked::begin(root, session, &asked, now) {
        Begin::Again(block) => return Some(block),
        Begin::Given => return None,
        Begin::Look { shown, .. } => shown,
    };
    let found = alike
        .get_or_init(|| alike_requests(pool, root, &asked, session, now))
        .await
        .as_ref()?;
    // What the prompt hook gave this prompt a moment ago under the host's id
    // is in the chat too: a session its subject page names is not said again.
    let hooked = ax_memory::subject::given_page(root, session, &asked, now);
    let shown = match &hooked {
        Some(page) => format!("{shown}\n{page}"),
        None => shown.to_string(),
    };
    let items = found.most_alike(&already, &shown).await;
    let block = ax_memory::asked::format_asked(&items, ax_memory::asked::ASKED_BUDGET_CHARS);
    ax_memory::asked::finish(root, session, &asked, now, &items, &block, &found.aliases);
    (!block.is_empty()).then_some(block)
}

/// The requests of other chats that read like a prompt, as the sections of
/// one preflight share them: the subject section puts the sessions first
/// that asked one, `asked_before` gives the most alike of the others.
pub(crate) struct AlikeRequests {
    kept: Vec<ax_memory::asked::Asked>,
    chats: Vec<ax_memory::asked::Asked>,
    requests: std::collections::HashMap<String, ax_usage::subject_chats::ChatRequest>,
    registry: Option<ax_usage::subject_chats::ChatSubjects>,
    /// The other ids the registry has for the chat that asks.
    aliases: Vec<String>,
}

/// Looked up once for a prompt, by the first section that needs it.
pub(crate) type AlikeCell = tokio::sync::OnceCell<Option<AlikeRequests>>;

/// The requests of other chats that read like `asked`, from the kept turns
/// and the registry's chats ([`ax_memory::asked`], from
/// [`ax_memory::asked::LIKE_SUBJECT`] on). `None` when the prompt gives
/// nothing to go on (a reply, too few words the kept turns hold).
pub(crate) async fn alike_requests(
    pool: &sqlx::SqlitePool,
    root: &Path,
    asked: &str,
    session: &str,
    now: i64,
) -> Option<AlikeRequests> {
    use ax_memory::asked::Asked;
    use ax_usage::subject_chats::{ChatRequest, ChatSubjects};
    let question = ax_memory::asked::question(pool, asked).await.ok()??;
    let registry = ChatSubjects::open(root).await;
    // The chat that asks, under each id an earlier prompt of it showed.
    let mut own: Vec<String> = ax_memory::asked::known_aliases(root, session);
    own.extend(ax_memory::subject::known_aliases(root, session));
    if !session.is_empty() {
        own.push(session.to_string());
    }
    let words = question.registry_words();
    let mut requests: std::collections::HashMap<String, ChatRequest> =
        std::collections::HashMap::new();
    let mut aliases: Vec<String> = Vec::new();
    let (kept, chats) = loop {
        let kept = ax_memory::asked::kept_like(pool, &question, &own)
            .await
            .unwrap_or_default();
        let mut chats: Vec<Asked> = Vec::new();
        requests.clear();
        if let (Some(registry), false) = (&registry, words.is_empty()) {
            for request in registry.requests_with(&words, &own).await {
                let Some((like, shared)) = question.like(&request.request) else {
                    continue;
                };
                let id = format!("{}#{}", request.session, request.entry);
                chats.push(Asked {
                    key: request.session.clone(),
                    id: id.clone(),
                    at_ms: request.at_ms,
                    request: request.request.clone(),
                    outcome: String::new(),
                    chat: true,
                    like,
                    shared,
                });
                requests.insert(id, request);
            }
        }
        // The chat that asks, under each id it has (see `subject_and_chats`):
        // looked up only when a request reads like the prompt, as most
        // prompts find none. A request of one of those ids is then left out.
        let Some(registry) = registry.as_ref().filter(|_| aliases.is_empty()) else {
            break (kept, chats);
        };
        if kept.is_empty() && chats.is_empty() {
            break (kept, chats);
        }
        aliases = registry
            .same_chat(asked, now)
            .await
            .into_iter()
            .filter(|id| id != session)
            .collect();
        if aliases.is_empty() {
            break (kept, chats);
        }
        own.extend(aliases.iter().cloned());
    };
    Some(AlikeRequests {
        kept,
        chats,
        requests,
        registry,
        aliases,
    })
}

impl AlikeRequests {
    /// The requests most like the prompt, to give by themselves: without the
    /// ones the chat got before (`already`) and the sessions and turns it is
    /// given now (`elsewhere`, the text of this preflight).
    pub(crate) async fn most_alike(
        &self,
        already: &std::collections::BTreeSet<String>,
        elsewhere: &str,
    ) -> Vec<ax_memory::asked::Asked> {
        use ax_memory::asked::Asked;
        let named = |id: &str| !id.is_empty() && elsewhere.contains(id);
        let mut items = ax_memory::asked::pick(
            self.kept.clone(),
            self.chats.clone(),
            ax_memory::asked::ASKED_ITEMS,
            &|item: &Asked| {
                already.contains(&item.id)
                    || named(&item.id)
                    // A session or a chat another section gives; a day of turns
                    // that name no chat is no session.
                    || (!item.key.starts_with("day:")
                        && named(item.key.strip_prefix("conv:").unwrap_or(&item.key)))
            },
        );
        // How it ended, for the ones given in full.
        for item in items.iter_mut().filter(|i| i.chat && i.sure()) {
            item.outcome = self.answer_to(&item.id).await;
        }
        items
    }

    /// Every request that reads like the prompt, for the subject section
    /// ([`ax_memory::subject::rank_alike`]): of the subject's recorded chats
    /// (`chats`) the three most alike say how they ended.
    pub(crate) async fn for_subject(
        &self,
        chats: &[ax_memory::subject::SubjectSession],
    ) -> Vec<ax_memory::asked::Asked> {
        let mut of_chats: Vec<ax_memory::asked::Asked> = self
            .chats
            .iter()
            .filter(|a| chats.iter().any(|c| c.key == a.key))
            .cloned()
            .collect();
        of_chats.sort_by(|a, b| b.like.total_cmp(&a.like).then(b.at_ms.cmp(&a.at_ms)));
        let mut seen: Vec<String> = Vec::new();
        let mut answered = Vec::new();
        for mut item in of_chats {
            if seen.contains(&item.key) {
                continue;
            }
            if seen.len() < 3 {
                item.outcome = self.answer_to(&item.id).await;
            }
            seen.push(item.key.clone());
            answered.push(item);
        }
        let mut all = self.kept.clone();
        all.extend(answered);
        all
    }

    async fn answer_to(&self, id: &str) -> String {
        match (&self.registry, self.requests.get(id)) {
            (Some(registry), Some(request)) => registry.answer_to(request).await,
            _ => String::new(),
        }
    }
}

/// Characters more a new chat gets when its prompt asks to go on: the turns
/// before the first session's last one.
const RESUME_DEPTH_CHARS: usize = 2_000;

/// Whether a new chat's first prompt asks to go on with earlier work ("ga
/// verder", "continue", a bare "ja"): it then gets the turns before the last
/// one of the first session too, and needs no second call for them.
fn asks_to_go_on(prompt: &str) -> bool {
    ax_memory::intel::is_reply(prompt) || earlier_work_wanted(prompt, "")
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        Some(Value::String(one)) if !one.trim().is_empty() => vec![one.clone()],
        _ => Vec::new(),
    }
}

/// The line that says which spec and step this turn is bound to, when its
/// prompt, its files or its branch tell one ([`ax_memory::intel::handoff::bind_turn`]).
/// The branch is the one the agent names, else the one of `folder` (the chat's
/// own folder), else the project's. A spec the branch only carries is said
/// to a new chat (`new_chat`) and not again on every later turn; one the
/// turn names itself is said whenever it does.
async fn turn_spec_block(
    root: &Path,
    prompt: &str,
    files: &[String],
    named_branch: Option<&str>,
    folder: Option<&Path>,
    new_chat: bool,
) -> Option<String> {
    let (root, asked, files) = (root.to_path_buf(), read_prompt(prompt).0, files.to_vec());
    let named = named_branch
        .map(str::trim)
        .filter(|b| !b.is_empty())
        .map(str::to_string);
    let at = folder.map(Path::to_path_buf);
    tokio::task::spawn_blocking(move || {
        let branch = named
            .or_else(|| ax_memory::intel::current_branch(at.as_deref().unwrap_or(&root)))
            .unwrap_or_default();
        ax_memory::intel::handoff::binding_for(&root, &asked, &files, &branch)
            .filter(|binding| new_chat || binding.by != "feature")
            .map(|binding| ax_memory::intel::handoff::format_binding(&binding, &branch))
    })
    .await
    .ok()
    .flatten()
}

/// How long the first preflight of a chat waits for the chats of other
/// agents to be read (`AX_CHAT_IMPORT_ON_PREFLIGHT=0` turns the read off).
const NEW_CHAT_IMPORT_MS: u64 = 400;

/// Reads the chats no hook saw before a new chat gets where work was left: at
/// most once in five minutes over all ax processes, and never longer than
/// [`NEW_CHAT_IMPORT_MS`]; what is not read by then is read the next time.
async fn import_chats_for_new_chat() {
    if cfg!(test) || std::env::var("AX_CHAT_IMPORT_ON_PREFLIGHT").is_ok_and(|v| v == "0") {
        return;
    }
    let budget = std::time::Duration::from_millis(NEW_CHAT_IMPORT_MS);
    let deadline = std::time::Instant::now() + budget;
    let _ = tokio::time::timeout(
        budget + std::time::Duration::from_millis(100),
        ax_usage::chat_sources::import_new_chats(
            &ax_context::directory::chat_place,
            Some(deadline),
        ),
    )
    .await;
}

/// "Where work in this project was left", for the first preflight of a chat:
/// the feature the chat starts on when its branch or its prompt tells one,
/// then the latest sessions other than this one, with how each ended; the
/// ones on the chat's branch or on the files changed now come first, then the
/// ones about what the prompt asks. `folder` is where the chat runs when that
/// is not the project root (a worktree has its own branch); `named_branch` is
/// the branch an agent names itself. `None` when the
/// project kept no other session of the last two weeks. An outcome is given
/// whole where the vault holds more of it than the turns file.
async fn resume_block(
    ax: &Ax,
    current_session: &str,
    prompt: &str,
    folder: Option<&Path>,
    named_branch: Option<&str>,
) -> Option<String> {
    import_chats_for_new_chat().await;
    resume_after_import(ax, current_session, prompt, folder, named_branch).await
}

/// [`resume_block`] once the chats of other agents are read in.
async fn resume_after_import(
    ax: &Ax,
    current_session: &str,
    prompt: &str,
    folder: Option<&Path>,
    named_branch: Option<&str>,
) -> Option<String> {
    let (root, current) = (ax.project_root().to_path_buf(), current_session.to_string());
    let (asked, at) = (
        read_prompt(prompt).0,
        folder.map_or_else(|| root.clone(), Path::to_path_buf),
    );
    let named = named_branch.map(str::to_string);
    let mut resume = tokio::task::spawn_blocking(move || {
        // A branch the agent names is not this checkout's: the files changed
        // here are then not its files.
        let (branch, files) = match named {
            Some(branch) => (branch, Vec::new()),
            None => (
                ax_memory::intel::current_branch(&at).unwrap_or_default(),
                ax_memory::intel::changed_files(&at),
            ),
        };
        let now_ms = ax_memory::intel::now_ms();
        ax_memory::intel::resume_for(
            &root,
            &branch,
            &files,
            &current,
            3,
            now_ms,
            &read_prompt,
            &asked,
        )
    })
    .await
    .ok()
    .flatten()?;
    ax_memory::intel::with_whole_outcomes(ax.db_pool(), &mut resume).await;
    let depth = if asks_to_go_on(prompt) {
        RESUME_DEPTH_CHARS
    } else {
        0
    };
    Some(ax_memory::intel::format_resume_with(
        &resume,
        ax_memory::intel::RESUME_BUDGET_CHARS,
        depth,
    ))
}

/// The prompt names the topic (`admin-ui` → "admin" and "ui" both in it) or
/// asks to pick up earlier work.
fn earlier_work_wanted(prompt: &str, topic: &str) -> bool {
    let lower = prompt.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let parts: Vec<&str> = topic
        .split(['-', '_', ' '])
        .filter(|p| !p.is_empty())
        .collect();
    if !parts.is_empty()
        && parts
            .iter()
            .all(|p| words.contains(&p.to_lowercase().as_str()))
    {
        return true;
    }
    const PAST: &[&str] = &[
        "eerder",
        "eerdere",
        "vorige",
        "vorig",
        "verder",
        "ga door",
        "ga verder",
        "waar waren",
        "waar was",
        "hervat",
        "laatst",
        "gisteren",
        "earlier",
        "previous",
        "last time",
        "continue",
        "pick up",
        "resume",
        "where were",
        "where was",
    ];
    PAST.iter().any(|p| lower.contains(p))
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
    // Bodies this connection sent earlier, for a caller that passed no known
    // `ctx`: its always-apply rules become one-line reminders.
    let reminded: std::collections::HashMap<String, u64> = session
        .get("connectionDelivered")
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
            reminded: Some(&reminded),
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
            // The approval is also a decision in the Vault, so recall,
            // history and preflight find it by topic.
            let path = format!("docs/specs/{id}/SPEC.md");
            let approval =
                crate::spec_decisions::parse(id, &path, &revision.body).unwrap_or_else(|| {
                    let mut spec = crate::spec_decisions::parse(
                        id,
                        &path,
                        &format!(
                            "Status: approved on {} (\"approved v{} with ax_specs\")\n{}",
                            today_ymd(),
                            revision.version,
                            revision.body
                        ),
                    )
                    .unwrap_or_default();
                    spec.id = id.to_string();
                    spec
                });
            let decision = crate::spec_decisions::sync(pool, &approval, true)
                .await
                .ok()
                .and_then(|(_, memory)| memory);
            Ok(json!({
                "text": format!("Approved {id} v{}.", revision.version),
                "ok": true,
                "version": revision.version,
                "status": revision.status,
                "decision": decision,
            }))
        }
        "decisions" => {
            // Backfill or refresh the Vault decision of every approved spec
            // under docs/specs. A dry run unless apply=true.
            let apply = params
                .get("apply")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            crate::spec_decisions::sync_all(pool, &root, apply).await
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
            "unknown action: {other} (list, get, plan, save, approve, decisions, import)"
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
    let stored = remember_inner(ax, &params).await?;
    note_decision(ax.project_root(), &params, stored)
}

/// A decision stored with a `topic` also lands in that project memory note,
/// as a dated line, so the next chat starts with it.
fn note_decision(root: &Path, params: &Value, mut stored: Value) -> Result<Value, String> {
    let Some(topic) = params
        .get("topic")
        .and_then(Value::as_str)
        .filter(|t| !t.trim().is_empty())
    else {
        return Ok(stored);
    };
    if params.get("action").is_some() {
        return Ok(stored);
    }
    let body = params.get("body").and_then(Value::as_str).unwrap_or("");
    let title = params.get("title").and_then(Value::as_str).unwrap_or("");
    let line = if title.is_empty() {
        body.lines().next().unwrap_or("").to_string()
    } else {
        title.to_string()
    };
    if line.trim().is_empty() {
        return Ok(stored);
    }
    let note = ax_memory::project_notes::append(root, topic, &line, "")?;
    if let Some(obj) = stored.as_object_mut() {
        obj.insert("projectMemory".into(), json!(note.topic));
    }
    Ok(stored)
}

async fn remember_inner(ax: &mut Ax, params: &Value) -> Result<Value, String> {
    let params = params.clone();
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
        // The lines ax derived from it in the topic notes go with it.
        let note_lines = if purged {
            ax_memory::topic_lines::forget_memory(ax.project_root(), id)
        } else {
            0
        };
        return Ok(
            json!({ "ok": purged, "id": id, "purged": purged, "noteLinesRemoved": note_lines }),
        );
    }
    let body = params
        .get("body")
        .or_else(|| params.get("text"))
        .and_then(|v| v.as_str())
        .ok_or("body required")?
        .to_string();
    if body.trim().is_empty() {
        return Err("memory body is empty: give the text to remember".into());
    }
    // A memory is injected into later prompts and synced to other machines: a
    // credential in it is replaced before it is stored, as in a turn record.
    let stored_body = ax_utils::redact::redact_text(&body);
    let body_redacted = stored_body != body;
    let body = stored_body;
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
    let operation = params
        .get("operationId")
        .or_else(|| params.get("operation_id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let (row, replayed) = match operation {
        Some(op) => ax_memory::offline::remember_operation(ax.db_pool(), op, input, &triggers)
            .await
            .map_err(|e| e.to_string())?,
        None => (
            ax_memory::remember_with_triggers(ax.db_pool(), input, &triggers)
                .await
                .map_err(|e| e.to_string())?,
            false,
        ),
    };
    if replayed {
        return Ok(json!({
            "ok": true,
            "id": row.id,
            "title": row.title,
            "kind": row.kind,
            "replayed": true,
            "instruction": "This operation id was already stored; nothing new was written.",
        }));
    }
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
    let mut instruction = if similar.is_empty() {
        "Memory saved. It will surface in future ax_preflight and ax_recall calls when relevant."
            .to_string()
    } else {
        "Memory saved, but very similar memories already exist (see similar[]). If they contradict the new memory, tell the user and consider deleting the stale one.".to_string()
    };
    if body_redacted {
        instruction.push_str(
            " A value that reads as a credential was replaced with [redacted] before storing.",
        );
    }
    Ok(json!({
        "ok": true,
        "id": row.id,
        "title": row.title,
        "kind": row.kind,
        "redacted": body_redacted,
        "similar": similar,
        "suggested_triggers": suggestions,
        "instruction": instruction,
    }))
}

/// The turn a `resume` names as its checkpoint, when it names one.
fn checkpoint_turn(params: &Value) -> Option<&str> {
    ["turnId", "turn_id", "turn"]
        .iter()
        .find_map(|key| params.get(*key).and_then(Value::as_str))
        .filter(|turn| !turn.is_empty())
}

async fn recall(ax: &mut Ax, params: Value) -> Result<Value, String> {
    // A count instead of a search: exact, not ranked and not limited.
    if let Some(text) = params.get("countText") {
        let text = text
            .as_str()
            .filter(|text| !text.is_empty())
            .ok_or("countText must be a text of at least one character")?;
        let count = ax_memory::count_holding(ax.db_pool(), text)
            .await
            .map_err(|e| e.to_string())?;
        return Ok(json!({ "count": count, "inject": count.to_string() }));
    }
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
    let filter = memory_filter_from_params(&params);
    // `all` with a kind lists every memory of that kind, unranked and without
    // the recall cap (T-012: a full dedupe pass needs all of them).
    let all = params.get("all").and_then(Value::as_bool).unwrap_or(false);
    if all {
        let kind = filter
            .kind
            .clone()
            .ok_or("all needs kind: every memory of one kind")?;
        let found = ax_memory::all_of_kind(ax.db_pool(), &kind)
            .await
            .map_err(|e| e.to_string())?;
        let text = if found.is_empty() {
            format!("No memories of kind '{kind}'.")
        } else {
            format!(
                "{} memories of kind '{kind}':\n{}",
                found.len(),
                found
                    .iter()
                    .map(|m| format!("- {} [{}]", m.memory.title, m.memory.id))
                    .collect::<Vec<_>>()
                    .join("\n")
            )
        };
        let mut matches = ax_memory::matches_with_origin(ax.db_pool(), &found)
            .await
            .map_err(|e| e.to_string())?;
        for (value, hit) in matches.iter_mut().zip(found.iter()) {
            if let Some(object) = value.as_object_mut() {
                object.insert("title".into(), json!(hit.memory.title));
                object.insert("createdAt".into(), json!(hit.memory.created_at));
            }
        }
        return Ok(json!({
            "matches": matches,
            "count": found.len(),
            "cues": [],
            "inject": text,
        }));
    }
    // Without a query, a session or a turn to list the memories of is enough.
    if request.id.as_deref().unwrap_or("").is_empty()
        && request.cue.as_deref().unwrap_or("").is_empty()
        && request.query.trim().is_empty()
        && filter.session.is_none()
        && filter.turn.is_none()
        && filter.file.is_none()
    {
        return Err(
            "query, cue, or id required (or fromSession / turn / file to list their memories)"
                .into(),
        );
    }
    let mut matches = ax_memory::recall_explicit(ax.db_pool(), &request, &filter)
        .await
        .map_err(|e| e.to_string())?;
    if request.id.is_none() && request.cue.is_none() && request.depth != ax_memory::Depth::Backup {
        ax_usage::add_turns_from_conversations(
            ax.project_root(),
            ax.db_pool(),
            &request.query,
            &mut matches,
            limit,
        )
        .await;
    }
    // A memory not consulted for a long time weighs less; one consulted often a
    // little more (ax_usage::history_use). An exact id or cue is not re-ranked.
    // A listing (no query: a session, a turn, a file) keeps its own order.
    if request.id.is_none() && request.cue.is_none() && !request.query.trim().is_empty() {
        ax_usage::history_use::weigh_memory_matches(ax.project_root(), &mut matches).await;
    }
    crate::model_tool::fuse_recall(ax.db_pool(), &request, &filter, &mut matches, limit).await;
    ax_usage::history_use::record_recalled(ax.project_root(), &matches).await;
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
    let found = matches;
    let mut matches = ax_memory::matches_with_origin(ax.db_pool(), &found)
        .await
        .map_err(|e| e.to_string())?;
    // A page lists the matches without parsing the text: title and when.
    for (value, hit) in matches.iter_mut().zip(found.iter()) {
        if let Some(object) = value.as_object_mut() {
            object.insert("title".into(), json!(hit.memory.title));
            object.insert("createdAt".into(), json!(hit.memory.created_at));
            if let Some(why) = hit.why.as_ref() {
                object.entry("why").or_insert_with(|| json!(why));
            }
        }
    }
    ax_usage::fill_origins(ax.project_root(), &mut matches).await;
    // The text names the session and turn of each memory that has them, so a
    // reader of the text alone can go on to `ax_sessions get` or `ax_history`.
    let mut text = text;
    let origins: Vec<String> = matches
        .iter()
        .filter_map(|m| {
            let session = m.get("sessionId").and_then(Value::as_str)?;
            let id = m.get("id").and_then(Value::as_str).unwrap_or("");
            Some(match m.get("turnId").and_then(Value::as_str) {
                Some(turn) => format!("- {id}: session {session}, turn {turn}"),
                None => format!("- {id}: session {session}"),
            })
        })
        .collect();
    if !origins.is_empty() {
        text.push_str("\n\nWritten in:\n");
        text.push_str(&origins.join("\n"));
    }
    Ok(json!({
        "matches": matches,
        "cues": cues,
        "inject": text,
    }))
}

/// Count each recalled memory and turn as consulted (best effort).
/// `ax_answer`: with no history or memories passed, ax finds them for the question first
/// (the history search and recall agents use), then the answer model words them.
/// Topic answers rerank by meaning with the semantic model that is on, for every
/// caller and answer backend: the backend only words what ax found.
pub fn register_topic_embedder() {
    ax_usage::topic_search::set_embedder(std::sync::Arc::new(|query: &str, texts: &[String]| {
        let spec = ax_neural::semantic::search_active()
            .ok_or("no semantic model is on (ax model use), or this ax is built without it")?;
        // Asked only which model is on: answer without loading it.
        if query.is_empty() && texts.is_empty() {
            return Ok(ax_usage::topic_search::Embedded {
                model: spec.id.to_string(),
                query: Vec::new(),
                passages: Vec::new(),
            });
        }
        Ok(ax_usage::topic_search::Embedded {
            model: spec.id.to_string(),
            query: ax_neural::semantic::embed_query(spec, query)?,
            passages: if texts.is_empty() {
                Vec::new()
            } else {
                ax_neural::semantic::embed_passages(spec, texts)?
            },
        })
    }));
}

/// A question about ax itself ("hoe laat is deze versie gebouwd?", "wanneer was de
/// laatste index?"), answered from this program's own state: its build stamp,
/// the index times, the models and the answer backend. Never a history search.
async fn system_answer(
    ax: &mut Ax,
    kind: ax_usage::system_ask::SystemAsk,
    question: &str,
) -> Result<Value, String> {
    use ax_usage::system_ask::SystemAsk;
    let build = crate::build_info::json("ax");
    let program = crate::build_info::line("ax");
    let mut value = json!({
        "system": kind.id(),
        "question": question,
        "build": build,
        "entries": [],
        "chats": [],
        "findings": [],
        "searched": ["ax's own state"],
    });
    let text = match kind {
        SystemAsk::Build | SystemAsk::Server => {
            let built = crate::build_info::built_at_ms();
            let when = if built > 0 {
                format!("was built on {}", crate::build_info::local_time(built))
            } else {
                "carries no build time".to_string()
            };
            let commit = if crate::build_info::COMMIT.is_empty() {
                String::new()
            } else {
                format!(
                    " from commit {}{}",
                    crate::build_info::COMMIT,
                    if crate::build_info::COMMIT_TIME.is_empty() {
                        String::new()
                    } else {
                        format!(" (committed {})", crate::build_info::COMMIT_TIME)
                    }
                )
            };
            format!(
                "The ax program that answers here (this ax server, version {}) {when}{commit}.\n{program}",
                crate::build_info::VERSION
            )
        }
        SystemAsk::Index => {
            let last = ax.get_last_indexed_at().await.map_err(|e| e.to_string())?;
            let stats = ax.get_stats().await.map_err(|e| e.to_string())?;
            let stats_value = serde_json::to_value(&stats).unwrap_or(Value::Null);
            let at = |ms: Option<i64>| ms.filter(|ms| *ms > 0).map(crate::build_info::local_time);
            let pending = ax.get_pending_files().await.len();
            value["lastIndexedAt"] = json!(last);
            value["stats"] = stats_value.clone();
            let mut text = if last > 0 {
                format!(
                    "The index of {} was last indexed on {}.",
                    ax.project_root().display(),
                    crate::build_info::local_time(last)
                )
            } else {
                format!("{} has not been indexed yet.", ax.project_root().display())
            };
            if let Some(checked) = at(stats.last_checked) {
                text.push_str(&format!(" Last checked for changes: {checked}."));
            }
            if let Some(updated) = at(Some(stats.last_updated)) {
                text.push_str(&format!(" Last change written: {updated}."));
            }
            text.push_str(&if pending == 0 {
                " No files are waiting to be synced.".to_string()
            } else {
                format!(" {pending} file(s) are waiting to be synced.")
            });
            text
        }
        SystemAsk::Models | SystemAsk::Backend => {
            let search = ax_neural::semantic::status_json();
            let answer = crate::answer_tool::handle(&json!({"action": "status"}), |_| async {
                crate::answer_tool::Found {
                    history: None,
                    memories: None,
                }
            })
            .await
            .unwrap_or(Value::Null);
            let search_model = ax_neural::semantic::search_active()
                .map(|m| m.id.to_string())
                .unwrap_or_else(|| "none (word search, hash-v1)".to_string());
            value["search"] = search;
            value["answer"] = answer.clone();
            format!(
                "Search model: {search_model}. {}",
                answer["text"].as_str().unwrap_or("No answer model is on.")
            )
        }
        SystemAsk::Cache | SystemAsk::Usage => {
            let status = status(ax).await?;
            value["status"] = status.clone();
            format!(
                "{} For cache and token numbers, see ax_cache_status and ax_tool_economics (through ax_tool when they are not listed).",
                program
            )
        }
    };
    value["text"] = json!(text);
    Ok(value)
}

async fn answer_tool(ax: &mut Ax, params: Value) -> Result<Value, String> {
    let needs_context = params.get("action").and_then(Value::as_str) == Some("start")
        && !params.get("history").is_some_and(Value::is_object)
        && !params.get("memories").is_some_and(Value::is_object)
        && ax_neural::semantic::answer_model::can_answer();
    let mut found = None;
    if needs_context {
        let question = params
            .get("question")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let history = history_tool(
            ax,
            json!({ "query": question, "format": "json", "limit": 200 }),
        )
        .await
        .ok();
        let memories = recall(ax, json!({ "query": question, "limit": 8 }))
            .await
            .ok();
        found = Some(crate::answer_tool::Found { history, memories });
    }
    // How ax found what the answer is written from, whichever backend writes it.
    let retrieval = found
        .as_ref()
        .and_then(|f| f.history.as_ref())
        .and_then(|h| h.get("retrieval"))
        .cloned();
    let mut value = crate::answer_tool::handle(&params, |_| async move {
        found.unwrap_or(crate::answer_tool::Found {
            history: None,
            memories: None,
        })
    })
    .await?;
    if let (Some(retrieval), Some(map)) = (retrieval, value.as_object_mut()) {
        map.insert("retrieval".into(), retrieval);
    }
    Ok(value)
}

/// `ax_history` actions for the claude.ai data export: `import` (a `path` on
/// the server, or the file's bytes as `dataBase64`), `unassigned` (the
/// conversations about ax that name no project), `assign` (`id`, the
/// conversation uuid, into `project`, this project by default) and `drop`
/// (`id` removed without importing; also `assign` with `drop: true`).
async fn history_import_tool(ax: &Ax, action: &str, params: &Value) -> Result<Value, String> {
    use ax_usage::claude_ai_import as cai;
    let text = |key: &str| {
        params
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
    };
    let project = match text("project") {
        Some(path) => {
            let path = std::path::PathBuf::from(path);
            if ax_usage::history_db_path(&path).is_none() {
                return Err(format!("{} is not an ax project", path.display()));
            }
            Some(path)
        }
        None => None,
    };
    match action {
        "import" => {
            let dry_run = params.get("dryRun").and_then(Value::as_bool) == Some(true);
            let report = if let Some(data) = text("dataBase64") {
                use base64::Engine as _;
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(data.as_bytes())
                    .map_err(|e| format!("dataBase64: {e}"))?;
                cai::import_export_bytes(&bytes, project.as_deref(), dry_run).await?
            } else if let Some(path) = text("path") {
                cai::import_export(std::path::Path::new(&path), project.as_deref(), dry_run).await?
            } else {
                return Err("import needs path (a file on this machine) or dataBase64".into());
            };
            let mut out = serde_json::to_value(&report).map_err(|e| e.to_string())?;
            out["text"] = json!(cai::format_report(&report));
            Ok(out)
        }
        "unassigned" => {
            let list = cai::list_unassigned().await?;
            let lines: Vec<String> = list
                .iter()
                .map(|c| format!("- {} {} ({} turns)", c.uuid, c.title, c.turns))
                .collect();
            Ok(json!({
                "text": if lines.is_empty() { "No unassigned conversations.".to_string() } else { lines.join("\n") },
                "conversations": list,
            }))
        }
        "assign" | "drop" => {
            let uuid = text("id")
                .or_else(|| text("uuid"))
                .ok_or("assign needs id: the conversation uuid")?;
            let drop =
                action == "drop" || params.get("drop").and_then(Value::as_bool) == Some(true);
            let target = if drop {
                None
            } else {
                Some(
                    project
                        .or_else(|| Some(ax.project_root().to_path_buf()))
                        .ok_or("assign needs project")?,
                )
            };
            if params.get("dryRun").and_then(Value::as_bool) == Some(true) {
                // Counts only: nothing is written or removed.
                let turns = cai::list_unassigned()
                    .await?
                    .into_iter()
                    .find(|c| c.uuid == uuid)
                    .map(|c| c.turns)
                    .ok_or_else(|| format!("no unassigned conversation {uuid}"))?;
                let text = match &target {
                    Some(root) => format!(
                        "Would assign {uuid} to {}: {turns} turn(s). Nothing was written.",
                        root.display()
                    ),
                    None => format!("Would remove {uuid} from the unassigned conversations."),
                };
                return Ok(json!({ "text": text, "turns": turns, "dryRun": true }));
            }
            let turns = cai::assign_unassigned(&uuid, target.as_deref()).await?;
            let text = match &target {
                Some(root) => format!(
                    "Assigned {uuid} to {}: {turns} turn(s) written.",
                    root.display()
                ),
                None => format!("Removed {uuid} from the unassigned conversations."),
            };
            Ok(json!({ "text": text, "turns": turns }))
        }
        "default_project" => history_default_project(params),
        "coverage" => history_coverage().await,
        other => Err(format!(
            "unknown ax_history action {other:?}: use sources, import, import_status, unassigned, assign, drop, default_project or coverage"
        )),
    }
}

/// `ax_history action=default_project`: the project chats that name none go to
/// (F-039). `path` sets it, `clear: true` clears it, neither shows it. Same
/// fields as `ax history default-project --json`.
pub fn history_default_project(params: &Value) -> Result<Value, String> {
    use ax_usage::chat_sources::default_project as dp;
    let path = params
        .get("path")
        .or_else(|| params.get("project"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|p| !p.is_empty());
    let clear = params.get("clear").and_then(Value::as_bool) == Some(true);
    let changed = if clear {
        dp::set(None)?;
        true
    } else if let Some(path) = path {
        dp::set(Some(std::path::Path::new(path)))?;
        true
    } else {
        false
    };
    let config = ax_usage::global_config_path();
    let set = config.as_deref().and_then(dp::raw_from);
    let usable = dp::configured();
    let text = match (&usable, &set) {
        (Some(root), _) => format!(
            "{}Chats that name no ax project go to {}.",
            if changed { "Saved. " } else { "" },
            root.display()
        ),
        (None, Some(raw)) => format!(
            "The default project {raw} is no ax project (any more): chats that name no project are parked under Unassigned. Set another with path, or clear it."
        ),
        (None, None) => format!(
            "{}No default project: chats that name no ax project are parked under Unassigned until assigned.",
            if changed { "Cleared. " } else { "" }
        ),
    };
    Ok(json!({
        "defaultProject": usable.map(|p| p.display().to_string()),
        "configured": set,
        "config": config.map(|p| p.display().to_string()),
        "changed": changed,
        "text": text,
    }))
}

/// `ax_history action=coverage`: per vendor, the chats in History, those parked
/// under Unassigned and the last import (F-039). Same fields as
/// `ax history coverage --json` and the `chat_import` check of `ax doctor`.
pub async fn history_coverage() -> Result<Value, String> {
    use ax_usage::chat_sources as cs;
    let pool = ax_usage::open_pool().await.map_err(|e| e.to_string())?;
    let rows = cs::coverage(&pool).await;
    let parked = cs::parked_total(&pool).await;
    let default = cs::default_project::configured();
    let mut text = cs::format_coverage(&rows, default.as_deref());
    let warning = cs::parked_warning(parked);
    if let Some(w) = &warning {
        text.push('\n');
        text.push_str(w);
    }
    Ok(json!({
        "vendors": rows,
        "parkedTotal": parked,
        "defaultProject": default.map(|p| p.display().to_string()),
        "warning": warning,
        "text": text,
    }))
}

/// `ax_history` actions for the chats of the agents on this machine:
/// `sources` (per vendor: found, new, already indexed; writes nothing),
/// `import` with `vendor` (one vendor or `all`; `dryRun`, `since`, `project`)
/// and `import_status` (`jobId`). A run that takes longer than a moment goes on
/// in the background and answers with its job id. Same fields as
/// `ax history import --vendor … --json`.
async fn history_chat_import_tool(action: &str, params: &Value) -> Result<Value, String> {
    use ax_usage::chat_sources as cs;
    let text = |key: &str| {
        params
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
    };
    if action == "import_status" {
        let id = text("jobId").ok_or("import_status needs jobId")?;
        let number = |key: &str| params.get(key).and_then(Value::as_u64).map(|n| n as usize);
        let range = match (number("offset"), number("limit")) {
            (None, None) => None,
            (offset, limit) => Some((offset.unwrap_or(0), limit.unwrap_or(100))),
        };
        let mut status = cs::job_status(&id, range).ok_or_else(|| format!("no import job {id}"))?;
        status["text"] = json!(chat_job_text(&status));
        return Ok(status);
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let options = chat_import_options(
        text("vendor").as_deref(),
        action == "sources" || params.get("dryRun").and_then(Value::as_bool) == Some(true),
        text("since").as_deref(),
        text("project").as_deref(),
        now,
    )?;
    let home = cs::SourceHome::detect().ok_or("no home folder to find agent chats in")?;
    if action == "sources" {
        let report = cs::import_chats(&home, &options, &ax_context::directory::chat_place).await?;
        let mut out = serde_json::to_value(&report).map_err(|e| e.to_string())?;
        out["text"] = json!(cs::format_report(&report));
        return Ok(out);
    }
    // An import, or its dry run, runs as a job: its preview rows are read a
    // range at a time with import_status (jobId, offset, limit).
    let id = cs::start_import_job(home, options, &ax_context::directory::chat_place);
    // A short run answers at once; a long one is followed with import_status.
    let wait_until = std::time::Instant::now() + CHAT_IMPORT_WAIT;
    loop {
        let status = cs::job_status(&id, None).ok_or("the import job went missing")?;
        if status["status"] != "running" || std::time::Instant::now() >= wait_until {
            let mut out = match status.get("report") {
                Some(report) if report.is_object() => {
                    let mut out = report.clone();
                    out["jobId"] = status["jobId"].clone();
                    out["status"] = status["status"].clone();
                    out
                }
                _ => status.clone(),
            };
            out["text"] = json!(chat_job_text(&status));
            return Ok(out);
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

/// How long `ax_history action=import` waits for a run before it answers with the job id.
const CHAT_IMPORT_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// The options of a chat import, from the `ax_history` / `ax history import` arguments.
pub fn chat_import_options(
    vendor: Option<&str>,
    dry_run: bool,
    since: Option<&str>,
    project: Option<&str>,
    now_ms: i64,
) -> Result<ax_usage::chat_sources::ImportOptions, String> {
    let since_ms = match since {
        Some(text) => Some(
            ax_memory::period_since(text, now_ms)
                .ok_or("since takes a date (YYYY-MM-DD) or a period")?,
        ),
        None => None,
    };
    let project = match project {
        Some(path) => {
            let path = std::path::PathBuf::from(path);
            let path = path.canonicalize().unwrap_or(path);
            if ax_usage::history_db_path(&path).is_none() {
                return Err(format!("{} is not an ax project", path.display()));
            }
            Some(path)
        }
        None => None,
    };
    Ok(ax_usage::chat_sources::ImportOptions {
        vendors: ax_usage::chat_sources::parse_vendors(vendor)?,
        dry_run,
        since_ms,
        project,
        // A chat that names no project goes to the person's default project, when one is set.
        default_project: ax_usage::chat_sources::default_project::configured(),
        ..Default::default()
    })
}

fn chat_job_text(status: &Value) -> String {
    let id = status["jobId"].as_str().unwrap_or("");
    match status["status"].as_str() {
        Some("done") => serde_json::from_value::<ax_usage::chat_sources::ChatImportReport>(
            status["report"].clone(),
        )
        .map(|r| ax_usage::chat_sources::format_report(&r))
        .unwrap_or_else(|_| "Import done.".into()),
        Some("failed") => format!(
            "Import {id} failed: {}",
            status["error"].as_str().unwrap_or("unknown error")
        ),
        _ => {
            let p = &status["progress"];
            format!(
                "Import {id} is running: {} of {} chats read ({}), {} new turns so far. Follow it with ax_history action=import_status jobId={id}.",
                p["sessionsDone"], p["sessionsTotal"], p["vendor"].as_str().unwrap_or(""), p["newTurns"]
            )
        }
    }
}

async fn history_tool(ax: &mut Ax, params: Value) -> Result<Value, String> {
    if let Some(action) = params.get("action").and_then(Value::as_str) {
        let vendor_import = matches!(action, "sources" | "import_status")
            || (action == "import"
                && params.get("path").is_none()
                && params.get("dataBase64").is_none());
        if vendor_import {
            return history_chat_import_tool(action, &params).await;
        }
        return history_import_tool(ax, action, &params).await;
    }
    // `ids`: the changed files of many commits at once (a period's file tree), two git
    // calls in all instead of several per commit.
    if let Some(ids) = params.get("ids").and_then(Value::as_array) {
        let ids: Vec<String> = ids
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();
        let root = ax.project_root().to_path_buf();
        let place = match params
            .get("folder")
            .and_then(Value::as_str)
            .filter(|f| !f.trim().is_empty())
            .map(std::path::PathBuf::from)
        {
            Some(folder) if folder != root && known_history_folder(&folder).await => folder,
            _ => root,
        };
        let commits = tokio::task::spawn_blocking(move || {
            ax_memory::commit_show::commits_changes(&place, &ids)
        })
        .await
        .map_err(|e| e.to_string())?;
        let text = format!("{} commits with their changed files", commits.len());
        return Ok(json!({ "text": text, "commits": commits }));
    }
    if let Some(id) = params.get("id").and_then(|v| v.as_str()) {
        let entry = ax_memory::history_entry(ax.db_pool(), id)
            .await
            .map_err(|e| e.to_string())?;
        if let Some(entry) = entry {
            return Ok(json!({ "text": ax_memory::format_history(&[entry], usize::MAX) }));
        }
        // A commit hash: the commit in full (message, files, diff) from the project's
        // repository, or from a folder History listed it in.
        if ax_memory::commit_show::is_commit_hash(id) {
            let diff_chars = params
                .get("diffChars")
                .and_then(Value::as_u64)
                .map_or(ax_memory::commit_show::DEFAULT_DIFF_CHARS, |n| n as usize);
            let root = ax.project_root().to_path_buf();
            let folder = params
                .get("folder")
                .and_then(Value::as_str)
                .filter(|f| !f.trim().is_empty())
                .map(std::path::PathBuf::from);
            let mut places = vec![root.clone()];
            if let Some(folder) = folder {
                if folder != root && known_history_folder(&folder).await {
                    places.insert(0, folder);
                }
            }
            let id = id.to_string();
            let path = params
                .get("path")
                .and_then(Value::as_str)
                .map(str::to_string);
            let found = tokio::task::spawn_blocking(move || {
                places.iter().find_map(|p| {
                    ax_memory::commit_show::commit_detail_for(p, &id, diff_chars, path.as_deref())
                })
            })
            .await
            .map_err(|e| e.to_string())?;
            if let Some(detail) = found {
                return Ok(json!({
                    "text": ax_memory::commit_show::format_commit(&detail),
                    "commit": detail,
                }));
            }
        }
        // A chat id as a conversation search shows it: `<session>` or `<session>#<entry>`.
        if let Some(text) = ax_usage::read_chat(id).await {
            return Ok(json!({ "text": text }));
        }
        return Ok(json!({ "text": format!("No turn memory, commit or chat with id {id}.") }));
    }
    // `first`: when the history starts, so a client can size one scrollbar over all of it.
    if params.get("first").and_then(Value::as_bool) == Some(true) {
        let first = ax_usage::work_overview::first_activity_ms(ax.project_root()).await;
        let text = match first {
            Some(ms) => format!("The history starts at {ms} (ms since 1970)."),
            None => "There is no history yet.".to_string(),
        };
        return Ok(json!({ "text": text, "firstMs": first }));
    }
    let text_param = |key: &str| {
        params
            .get(key)
            .and_then(Value::as_str)
            .filter(|v| !v.trim().is_empty())
            .map(str::to_string)
    };
    // A follow-up without a topic of its own refines the previous question.
    let query = text_param("query")
        .map(|q| ax_usage::system_ask::with_previous(&q, text_param("previous").as_deref()));
    // Questions about ax itself are answered from its own state, not from history.
    if params.get("id").is_none()
        && params.get("conversations").and_then(Value::as_bool) != Some(true)
    {
        if let Some(kind) = query.as_deref().and_then(ax_usage::system_ask::system_ask) {
            return system_answer(ax, kind, query.as_deref().unwrap_or("")).await;
        }
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    // Chats the hooks missed (another client, a folder without hooks) are found too; at
    // most once in CHAT_IMPORT_EVERY_MS, so a page that reads many weeks in a row does not
    // scan the chat folders for each of them.
    if !cfg!(test) {
        crate::state_scan::spawn_if_due(ax.project_root(), Some(ax.db_pool().clone()));
    }
    if chat_import_due(now) {
        // Every vendor's new chats, in the background: a first run reads them all.
        tokio::spawn(ax_usage::chat_sources::import_new_chats(
            &ax_context::directory::chat_place,
            None,
        ));
    }
    if params.get("conversations").and_then(Value::as_bool) != Some(true) {
        let depth =
            ax_memory::Depth::parse(params.get("depth").and_then(Value::as_str).unwrap_or("hot"))?;
        register_topic_embedder();
        let ask = ax_usage::work_overview::HistoryAsk {
            query: query.clone(),
            // `period` is what agents and models reach for ("today", "last week").
            since: text_param("since").or_else(|| text_param("period")),
            until: text_param("until"),
            limit: params
                .get("limit")
                .and_then(|v| v.as_u64())
                .map(|n| n as usize),
            archive: depth == ax_memory::Depth::Archive,
            now_ms: now,
            agent: text_param("agent"),
            // `session` names the caller's own chat on the remote server.
            session: text_param("fromSession"),
            folder: text_param("folder"),
            commit: text_param("commit"),
            all_folders: params.get("allProjects").and_then(Value::as_bool) == Some(true),
            cursor: text_param("cursor"),
        };
        let answer =
            ax_usage::work_overview::answer_history(ax.db_pool(), ax.project_root(), &ask).await?;
        let mut value = answer.value;
        // format=json: the text is the JSON itself, so a long answer that is kept
        // in the context cache still reads back as data through ax_expand.
        value["text"] = if params.get("format").and_then(Value::as_str) == Some("json") {
            json!(serde_json::to_string(&value).map_err(|e| e.to_string())?)
        } else {
            json!(answer.text)
        };
        return Ok(value);
    }
    let plan = ax_usage::work_overview::plan_history(
        text_param("query").as_deref(),
        text_param("since")
            .or_else(|| text_param("period"))
            .as_deref(),
        text_param("until").as_deref(),
        now,
    )?;
    let (query, since_ms, until_ms) = match plan {
        ax_usage::work_overview::HistoryPlan::Search {
            query,
            since_ms,
            until_ms,
        } => (query, since_ms, until_ms),
        ax_usage::work_overview::HistoryPlan::Overview { since_ms, until_ms } => (
            text_param("query").unwrap_or_default(),
            Some(since_ms),
            Some(until_ms),
        ),
    };
    {
        let text = |key: &str| {
            params
                .get(key)
                .and_then(Value::as_str)
                .filter(|v| !v.trim().is_empty())
                .map(str::to_string)
        };
        let search = ax_usage::ConversationSearch {
            all_projects: params.get("allProjects").and_then(Value::as_bool) == Some(true),
            query: query.to_string(),
            // `session` names the caller's own chat on the remote server.
            session: text("fromSession"),
            kind: text("kind"),
            since_ms,
            until_ms,
            limit: params
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(20)
                .clamp(1, 100) as usize,
        };
        let hits = ax_usage::search_conversations(ax.project_root(), &search).await?;
        Ok(json!({
            "text": ax_usage::format_conversation_hits(&hits),
            "count": hits.len(),
            "hits": hits,
        }))
    }
}

/// How often an `ax_history` read looks for chats the hooks missed.
const CHAT_IMPORT_EVERY_MS: i64 = 20_000;
static LAST_CHAT_IMPORT_MS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// Whether this read should look for new chats: the first one, then one every
/// CHAT_IMPORT_EVERY_MS.
fn chat_import_due(now_ms: i64) -> bool {
    use std::sync::atomic::Ordering;
    let last = LAST_CHAT_IMPORT_MS.load(Ordering::Relaxed);
    if last != 0 && now_ms.saturating_sub(last) < CHAT_IMPORT_EVERY_MS {
        return false;
    }
    LAST_CHAT_IMPORT_MS
        .compare_exchange(last, now_ms, Ordering::Relaxed, Ordering::Relaxed)
        .is_ok()
}

/// A folder History may read a commit from: one a recorded chat ran in during the
/// last year. Any other path is refused, so a caller cannot read arbitrary repositories.
async fn known_history_folder(folder: &Path) -> bool {
    if !folder.is_absolute() || !folder.is_dir() {
        return false;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let year = 366 * 86_400_000;
    ax_usage::work_overview::chat_folders(now - year, now)
        .await
        .iter()
        .any(|known| Path::new(known) == folder)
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
            prompt: p.clone(),
            cwd: ax.project_root().to_path_buf(),
            open_files: files.iter().map(PathBuf::from).collect(),
            changed_files: vec![],
        };
        let result = ax.match_policy(input).await.map_err(|e| e.to_string())?;
        let ids: Vec<String> = result.rules.iter().map(|rule| rule.id.clone()).collect();
        let mut out = json!({ "rules": result.rules, "audits": rule_audit_briefs(ax, &ids) });
        // A checkout far behind main misses rules made since; name them.
        if let Some(note) = crate::checkout_note::policy_for(ax.project_root(), &p).await {
            out["on_main"] = json!(note);
        }
        Ok(out)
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
        // T-011: a skill or an agent is captured too, in the scope it names.
        let kind = match params.get("kind").and_then(Value::as_str) {
            Some(kind) => kind,
            None if params.get("skill").is_some() => "skill",
            None if params.get("agent").is_some() => "agent",
            None => "rule",
        };
        match kind {
            "rule" => {}
            "skill" | "agent" => return capture_save_item(ax, kind, &params).await,
            other => return Err(format!("kind must be rule, skill or agent, not {other}")),
        }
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

/// `ax_policy_capture` `action=save` for a skill or an agent: `skill` (or
/// `agent`, or `item`) holds `frontmatter` and `body`; `frontmatter.scope`
/// picks project (default), private_user or company. A personal agent is
/// written to `~/.ax/private_policy/agents` and exported to the hosts its
/// `exportTo` names.
async fn capture_save_item(ax: &mut Ax, kind: &str, params: &Value) -> Result<Value, String> {
    let item = params
        .get(kind)
        .or_else(|| params.get("item"))
        .ok_or_else(|| format!("{kind} required for save action: {{frontmatter, body}}"))?;
    let frontmatter = item
        .get("frontmatter")
        .filter(|fm| fm.is_object())
        .cloned()
        .ok_or_else(|| format!("{kind}.frontmatter required"))?;
    let body = item
        .get("body")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{kind}.body required"))?
        .to_string();
    let scope = frontmatter
        .get("scope")
        .and_then(Value::as_str)
        .unwrap_or("project")
        .to_string();
    let parsed = ax_policy::PolicyScope::parse(&scope)
        .ok_or_else(|| format!("unknown scope {scope}: use project, private_user or company"))?;
    let instruction = "Saved in ax. Re-index (ax_policy_index) and confirm it is listed; never keep a second hand-written copy in an IDE folder.";
    if kind == "skill" {
        let store = PolicyStore::new(ax.db_pool().clone(), ax.project_root().to_path_buf());
        checked_caller_paths(&store, PolicyKind::Skill, &frontmatter).await?;
        let fm: ax_policy::SkillFrontmatter =
            serde_json::from_value(frontmatter).map_err(|e| format!("invalid frontmatter: {e}"))?;
        let doc = store.save_skill(fm, body).await.map_err(|e| e.error)?;
        let exports = match parsed {
            ax_policy::PolicyScope::PrivateUser => ax_utils::paths::home_dir()
                .map(|home| ax_policy::sync_private(&home))
                .unwrap_or_default(),
            ax_policy::PolicyScope::Project => ax_policy::sync_project(ax.project_root()),
            _ => Vec::new(),
        };
        return Ok(json!({
            "ok": true,
            "action": "save",
            "kind": "skill",
            "id": doc.frontmatter.name,
            "scope": doc.frontmatter.scope,
            "exports": exports,
            "instruction": instruction,
        }));
    }
    let mut fm = frontmatter;
    if let Some(map) = fm.as_object_mut() {
        map.remove("scope");
    }
    let agent = ax_policy::AgentFrontmatter::from_json(&fm)?;
    match parsed {
        ax_policy::PolicyScope::PrivateUser => {
            let home = ax_utils::paths::home_dir().ok_or("no home folder")?;
            let saved = ax_policy::save_private_agent(&home, agent, &body)?;
            Ok(json!({
                "ok": true,
                "action": "save",
                "kind": "agent",
                "id": saved.agent.agent.frontmatter.name,
                "scope": ax_policy::PRIVATE_SCOPE,
                "path": saved.agent.path,
                "exports": saved.exports,
                "instruction": instruction,
            }))
        }
        ax_policy::PolicyScope::Project => {
            let root = ax.project_root().to_path_buf();
            let pool = ax.db_pool().clone();
            agent_checks::check_policy_agent(&pool, &root, &agent, &body).await?;
            let saved = ax_policy::save_agent(&pool, &root, agent, &body).await?;
            Ok(json!({
                "ok": true,
                "action": "save",
                "kind": "agent",
                "id": saved.agent.frontmatter.name,
                "scope": "project",
                "export": saved.export,
                "instruction": instruction,
            }))
        }
        other => Err(format!(
            "an agent is saved in scope project or private_user, not {}",
            other.as_str()
        )),
    }
}

async fn skill(ax: &mut Ax, params: Value) -> Result<Value, String> {
    if params.get("name").is_none_or(Value::is_null) {
        return skill_list(ax).await;
    }
    let name = params
        .get("name")
        .and_then(|v| v.as_str())
        .ok_or("name required")?;
    let Some(row) = ax.get_policy_skill(name).await.map_err(|e| e.to_string())? else {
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
            "text": format!("Skill '{name}' is unchanged since you loaded it earlier in this context window (ctx); use the copy in your context, or call again without ctx."),
            "name": name,
            "unchanged": true,
        });
        attach_skill_audit(&mut value, ax, name, &row.source_path);
        return Ok(value);
    }
    let source_path = row.source_path.clone();
    let mut value = json!(row);
    attach_skill_audit(&mut value, ax, name, &source_path);
    if let Some(session) = session {
        value[crate::server::DELIVERED_KEY] = json!([[key, hash]]);
        // The body went to the caller's context: recorded under its marker.
        if let Some(ctx) = session.get("ctx").and_then(Value::as_str) {
            value[crate::server::CTX_KEY] = json!(ctx);
            value["ctx"] = json!(ctx);
        }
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
/// `wide` is set for the holder of the global policy capability
/// ([`crate::policy_scope_grant`]): the scope of the item is then free, a
/// configured policy root still is not.
fn writable_project_item(
    kind: PolicyKind,
    id: &str,
    item: &ManagedItem,
    wide: bool,
) -> Result<(), String> {
    if item.scope != "project" && !wide {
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

/// The scope a save writes to. Without the capability that is the project,
/// and any other scope in the frontmatter is refused. With it, an existing
/// item stays where it is and a new one goes where the frontmatter says.
fn save_scope(
    kind: PolicyKind,
    id: &str,
    frontmatter: &Value,
    existing: Option<&ManagedItem>,
    wide: bool,
) -> Result<String, String> {
    if !wide {
        return match save_shape_problem(frontmatter) {
            Some(problem) => Err(problem),
            None => Ok("project".into()),
        };
    }
    if frontmatter.get("rootId").is_some_and(|v| !v.is_null())
        || frontmatter.get("root_id").is_some_and(|v| !v.is_null())
    {
        return Err("rootId is not accepted; a policy root cannot be changed here".into());
    }
    let asked = match frontmatter.get("scope") {
        None | Some(Value::Null) => None,
        Some(Value::String(scope)) => Some(
            ax_policy::PolicyScope::parse(scope)
                .ok_or_else(|| {
                    format!(
                        "unknown scope {scope}: use project, {}",
                        crate::policy_scope_grant::WIDE_SCOPES.join(", ")
                    )
                })?
                .as_str(),
        ),
        Some(_) => return Err("scope must be a text".into()),
    };
    match existing {
        Some(item) => match asked {
            Some(asked) if asked != item.scope => Err(format!(
                "{} '{id}' is in scope {}; it cannot be moved to {asked} here",
                kind.label(),
                item.scope
            )),
            _ => Ok(item.scope.clone()),
        },
        None => Ok(asked.unwrap_or("project").into()),
    }
}

/// The audit row of a change outside the project scope by the holder of the
/// global policy capability.
async fn audit_wide_change(ax: &Ax, kind: PolicyKind, id: &str, scope: &str, change: &str) {
    if scope == "project" {
        return;
    }
    let Some(grant) = crate::policy_scope_grant::current() else {
        return;
    };
    crate::policy_scope_grant::audit(
        &grant,
        &format!("policy_scope.{}_{change}", kind.label()),
        kind.label(),
        id,
        scope,
        &ax.project_root().to_string_lossy(),
    )
    .await;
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
    let private_scope = match params.get("scope") {
        None | Some(Value::Null) => false,
        Some(Value::String(s)) if s == "project" => false,
        Some(Value::String(s)) if s == ax_policy::PRIVATE_SCOPE => true,
        Some(_) => {
            return Err(format!(
                "scope must be project or {}",
                ax_policy::PRIVATE_SCOPE
            ))
        }
    };
    if private_scope {
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .ok_or("name is required with scope private_user")?;
        let home = ax_utils::paths::home_dir().ok_or("no home folder")?;
        let agent = ax_policy::get_private_agent(&home, policy_item_id(name)?)?
            .ok_or_else(|| format!("personal agent not found: {name}"))?;
        let mut value = private_agent_summary(&agent, false);
        value["body"] = json!(agent.agent.body);
        value["text"] = json!(format!("agent {name} ({})", ax_policy::PRIVATE_SCOPE));
        return Ok(value);
    }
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
        found,
        private,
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
    // A file `found` names with more detail is not said twice.
    for file in unmanaged
        .iter()
        .filter(|file| !found.iter().any(|f| f.path == file.path))
    {
        text.push_str(&format!("Not managed by Ax: {}\n", file.path));
    }
    for file in &found {
        let note = match file.state {
            "new" => "can be imported".to_string(),
            _ => file.reason.clone().unwrap_or_default(),
        };
        text.push_str(&format!(
            "Found, not in policy: {} as {} ({note})\n",
            file.path, file.name
        ));
    }
    for problem in &problems {
        text.push_str(&format!(
            "Not used: {} ({})\n",
            problem.path, problem.reason
        ));
    }
    // Personal agents (T-015): their own list, since one may share a name
    // with a project agent and then shadows it for this user.
    if !private.is_empty() {
        text.push_str(&format!(
            "{} personal agents (scope {}). Load one with ax_agents(name, scope: \"{}\").\n",
            private.len(),
            ax_policy::PRIVATE_SCOPE,
            ax_policy::PRIVATE_SCOPE
        ));
    }
    let project_names: Vec<&str> = agents.iter().map(|a| a.frontmatter.name.as_str()).collect();
    let mut private_rows = Vec::new();
    for agent in &private {
        let fm = &agent.agent.frontmatter;
        let shadows = project_names.contains(&fm.name.as_str());
        let state = if fm.enabled { "" } else { ", disabled" };
        let note = if shadows {
            ", shadows the project agent of this name"
        } else {
            ""
        };
        text.push_str(&format!(
            "- {} (personal{state}{note}): {}\n",
            fm.name,
            fm.description.lines().next().unwrap_or("")
        ));
        private_rows.push(private_agent_summary(agent, shadows));
    }
    let mut rows: Vec<Value> = agents.iter().map(|a| agent_summary(&root, a)).collect();
    for row in &mut rows {
        let shadowed = row["name"]
            .as_str()
            .is_some_and(|name| private.iter().any(|p| p.agent.frontmatter.name == name));
        if shadowed {
            row["shadowedBy"] = json!(ax_policy::PRIVATE_SCOPE);
        }
    }
    // Paths are inside the project; the server's own folders are not named.
    let problems: Vec<Value> = problems
        .iter()
        .map(|p| json!({ "path": p.path, "reason": p.reason }))
        .collect();
    Ok(json!({
        "text": text,
        "agents": rows,
        "private": private_rows,
        "unmanaged": unmanaged,
        "found": found,
        "problems": problems,
    }))
}

/// One personal agent as `ax_agents` lists it: no body, its host copies.
fn private_agent_summary(agent: &ax_policy::PrivateAgent, shadows: bool) -> Value {
    let fm = &agent.agent.frontmatter;
    json!({
        "name": fm.name,
        "description": fm.description,
        "model": fm.model,
        "tools": fm.tools,
        "maxTurns": fm.max_turns,
        "enabled": fm.enabled,
        "status": fm.status,
        "scope": ax_policy::PRIVATE_SCOPE,
        "path": agent.path,
        "exports": agent.exports,
        "shadows": shadows,
    })
}

/// What `ax_policy_manage` refuses in a frontmatter before it maps it: a scope
/// other than project and a root id. `agentValidate {item}` refuses the same
/// (review 08-2).
pub fn save_shape_problem(frontmatter: &serde_json::Value) -> Option<String> {
    if frontmatter
        .get("scope")
        .is_some_and(|s| !s.is_null() && s.as_str() != Some("project"))
    {
        return Some("only project scope can be saved here".into());
    }
    if frontmatter.get("rootId").is_some_and(|v| !v.is_null())
        || frontmatter.get("root_id").is_some_and(|v| !v.is_null())
    {
        return Some("rootId is not accepted; only project scope can be saved".into());
    }
    None
}

/// The orchestration checks around a change of a policy agent: the run gate
/// (SPEC-05 X13), the orchestration rules of a save (SPEC-04 R3), the audit
/// of its grants (X15) and what still runs it (R11).
#[cfg(feature = "orchestration")]
mod agent_checks {
    pub use crate::orchestration_host::{
        agent_usages, audit_policy_grants, check_policy_agent, grants_of, project_agent_stored,
    };

    pub async fn gate(
        pool: &sqlx::SqlitePool,
        action: &str,
        enabled: Option<bool>,
    ) -> Result<(), String> {
        use ax_orchestrator::gate::{self, Operation};
        let operation = match (action, enabled) {
            ("set_enabled", Some(true)) => Operation::EnableAgent,
            ("set_enabled", _) => Operation::DisableAgent,
            _ => Operation::ChangeAgent,
        };
        let identity = gate::detect_local(Some(pool)).await;
        gate::check(Some(pool), &identity, operation)
            .await
            .map_err(|error| error.to_string())
    }

    pub fn changed(id: &str, current: i64, based_on: i64) -> String {
        ax_orchestrator::Error::Changed {
            kind: "agent".into(),
            id: id.to_string(),
            current,
            based_on,
        }
        .to_string()
    }
}

/// Built without the `orchestration` feature (SPEC-12 V8) there is no agent
/// run to gate, no orchestration store to check, audit or ask for usages: a
/// policy agent is checked by the policy engine alone.
#[cfg(not(feature = "orchestration"))]
mod agent_checks {
    use std::path::Path;

    pub async fn gate(
        _pool: &sqlx::SqlitePool,
        _action: &str,
        _enabled: Option<bool>,
    ) -> Result<(), String> {
        Ok(())
    }

    pub async fn check_policy_agent(
        _pool: &sqlx::SqlitePool,
        _root: &Path,
        _frontmatter: &ax_policy::AgentFrontmatter,
        _body: &str,
    ) -> Result<(), String> {
        Ok(())
    }

    /// No grants are kept without the module.
    pub struct NoGrants;

    pub async fn grants_of(_pool: &sqlx::SqlitePool, _root: &Path, _id: &str) -> NoGrants {
        NoGrants
    }

    pub async fn audit_policy_grants(
        _pool: &sqlx::SqlitePool,
        _root: &Path,
        _id: &str,
        _before: &NoGrants,
    ) -> Result<(), String> {
        Ok(())
    }

    pub async fn project_agent_stored(
        _pool: &sqlx::SqlitePool,
        _root: &Path,
        _id: &str,
    ) -> Result<bool, String> {
        Ok(false)
    }

    pub async fn agent_usages(
        _pool: &sqlx::SqlitePool,
        _root: &Path,
        _id: &str,
    ) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }

    pub fn changed(id: &str, current: i64, based_on: i64) -> String {
        format!("conflict: agent {id} is at version {current}; the save was based on version {based_on}. Reload it and compare")
    }
}

/// `ax_policy_manage` with `kind: "agent"`: the same actions as for a rule or
/// a skill, and `import` for a file found in the IDE folder.
/// `ax_policy_manage` `action=import_host` (T-011, same as `ax policy import
/// --from-host`): the host's own skills and agents move into ax under their
/// names, and the host files become generated copies. `user: true` reads the
/// personal folders and writes the personal policy, so it needs the global
/// policy capability, as every personal change here does.
async fn policy_import_host(ax: &mut Ax, params: &Value) -> Result<Value, String> {
    let host = params
        .get("host")
        .and_then(Value::as_str)
        .ok_or("host is required: copilot or claude")?;
    let user = params.get("user").and_then(Value::as_bool) == Some(true);
    let dry_run = params.get("dryRun").and_then(Value::as_bool) == Some(true);
    if user && crate::policy_scope_grant::current().is_none() {
        return Err("a personal import (user: true) needs the global policy capability; on this computer run `ax policy import --from-host <host> --user`".into());
    }
    let home = ax_utils::paths::home_dir().ok_or("no home folder")?;
    let root = ax.project_root().to_path_buf();
    let report = ax_policy::import_from_host(
        &home,
        (!user).then_some(root.as_path()),
        host,
        user,
        dry_run,
    )?;
    if !dry_run && !report.imported.is_empty() {
        // The next ax_rules, ax_skill and ax_agents see the imported items.
        ax.index_policy(false).await.map_err(|e| e.to_string())?;
        ax_policy::index_agents(ax.db_pool(), &root, false).await?;
    }
    let verb = if dry_run { "would import" } else { "imported" };
    let mut text = format!(
        "{} {verb}, {} conflicts",
        report.imported.len(),
        report.conflicts.len()
    );
    for c in &report.conflicts {
        text.push_str(&format!(
            "\nconflict: {} {}: {}",
            c.kind.as_str(),
            c.name,
            c.reason
        ));
    }
    let mut out = serde_json::to_value(&report).map_err(|e| e.to_string())?;
    out["text"] = json!(text);
    Ok(out)
}

/// Whether an `ax_policy_manage` agent call is about a personal agent: the
/// `scope` argument or the item's frontmatter says `private_user`, or an
/// import names a personal folder (`~/.copilot/agents`, `~/.claude/agents`)
/// without asking for the project scope.
fn private_agent_call(action: &str, params: &Value) -> bool {
    let scope = params.get("scope").filter(|v| !v.is_null()).or_else(|| {
        params
            .get("item")
            .and_then(|i| i.get("frontmatter"))
            .and_then(|f| f.get("scope"))
            .filter(|v| !v.is_null())
    });
    match scope {
        Some(Value::String(s)) if s == ax_policy::PRIVATE_SCOPE => true,
        // Any other scope takes the project path, which refuses it with the
        // words rules and skills use.
        Some(_) => false,
        None => {
            action == "import"
                && params
                    .get("source")
                    .and_then(Value::as_str)
                    .is_some_and(ax_policy::private_agents::is_personal_source)
        }
    }
}

/// `ax_policy_manage` for a personal agent (T-015). Its file is in the home
/// folder, so a change needs the global policy capability, as a change of a
/// private rule or skill does; reading one does not.
async fn private_agent_manage(
    root: &std::path::Path,
    action: &str,
    params: &Value,
) -> Result<Value, String> {
    let home = ax_utils::paths::home_dir().ok_or("no home folder")?;
    let wide = crate::policy_scope_grant::current().is_some();
    if action != "get" && !wide {
        return Err(format!(
            "a personal agent ({}) changes only with the global policy capability (AX Admin with an owner or manager key); on this computer use `ax policy import --from-host copilot --user` or ax_policy_capture with kind agent and scope {}",
            ax_policy::PRIVATE_SCOPE,
            ax_policy::PRIVATE_SCOPE
        ));
    }
    let id_param = || -> Result<String, String> {
        let id = params
            .get("id")
            .and_then(Value::as_str)
            .ok_or("id is required")?;
        policy_item_id(id).map(str::to_owned)
    };
    let answer = |text: String, saved: &ax_policy::SavedPrivateAgent| {
        let conflicts: Vec<String> = saved
            .exports
            .iter()
            .filter(|e| e.state == "conflict")
            .filter_map(|e| e.reason.clone())
            .collect();
        let text = if conflicts.is_empty() {
            text
        } else {
            format!("{text}. {}", conflicts.join("; "))
        };
        let id = saved.agent.agent.frontmatter.name.clone();
        json!({
            "text": text,
            "ok": true,
            "kind": "agent",
            "id": id,
            "scope": ax_policy::PRIVATE_SCOPE,
            "item": saved.agent.agent.item_json(),
            "exports": saved.exports,
        })
    };
    let audit = |id: String, change: &'static str| async move {
        if let Some(grant) = crate::policy_scope_grant::current() {
            crate::policy_scope_grant::audit(
                &grant,
                &format!("policy_scope.agent_{change}"),
                "agent",
                &id,
                ax_policy::PRIVATE_SCOPE,
                "",
            )
            .await;
        }
    };
    match action {
        "get" => {
            let id = id_param()?;
            let agent = ax_policy::get_private_agent(&home, &id)?
                .ok_or_else(|| format!("personal agent not found: {id}"))?;
            Ok(json!({
                "text": format!("agent {id} ({})", ax_policy::PRIVATE_SCOPE),
                "ok": true,
                "kind": "agent",
                "id": id,
                "scope": ax_policy::PRIVATE_SCOPE,
                "item": agent.agent.item_json(),
                "exports": agent.exports,
            }))
        }
        "save" => {
            let item = params.get("item").ok_or("item is required")?;
            let mut fm = item
                .get("frontmatter")
                .filter(|fm| fm.is_object())
                .cloned()
                .ok_or("item.frontmatter is required")?;
            let body = item
                .get("body")
                .and_then(Value::as_str)
                .ok_or("item.body is required")?;
            if let Some(map) = fm.as_object_mut() {
                map.remove("scope");
            }
            let frontmatter = ax_policy::AgentFrontmatter::from_json(&fm)?;
            let saved = ax_policy::save_private_agent(&home, frontmatter, body)?;
            let id = saved.agent.agent.frontmatter.name.clone();
            let verb = if saved.created { "created" } else { "updated" };
            audit(id.clone(), "save").await;
            Ok(answer(format!("personal agent {id} {verb}"), &saved))
        }
        "set_enabled" => {
            let id = id_param()?;
            let enabled = params
                .get("enabled")
                .and_then(Value::as_bool)
                .ok_or("enabled (true or false) is required")?;
            let saved = ax_policy::set_private_agent_enabled(&home, &id, enabled)?
                .ok_or_else(|| format!("personal agent not found: {id}"))?;
            let state = if enabled { "enabled" } else { "disabled" };
            audit(id.clone(), "save").await;
            Ok(answer(format!("personal agent {id} {state}"), &saved))
        }
        "delete" => {
            let id = id_param()?;
            let exports = ax_policy::delete_private_agent(&home, &id)?
                .ok_or_else(|| format!("personal agent not found: {id}"))?;
            audit(id.clone(), "delete").await;
            Ok(json!({
                "text": format!("personal agent {id} deleted; its file is backed up under ~/.ax/backups/host-import"),
                "ok": true,
                "kind": "agent",
                "id": id,
                "scope": ax_policy::PRIVATE_SCOPE,
                "exports": exports,
            }))
        }
        "import" => {
            let text_of = |key: &str| match params.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(s)) => Ok(Some(s.as_str())),
                Some(_) => Err(format!("{key} must be text")),
            };
            let path = text_of("path")?.ok_or("path is required to import a personal agent")?;
            let source = text_of("source")?.ok_or("source is required with path")?;
            let name = text_of("name")?;
            let replace = matches!(params.get("replace"), Some(Value::Bool(true)));
            let read = ax_policy::read_found_agent(root, source, path, name)?;
            let saved = ax_policy::private_agents::import_found_private(&home, read, replace)?;
            let id = saved.agent.agent.frontmatter.name.clone();
            audit(id.clone(), "save").await;
            Ok(answer(
                format!("agent {id} imported from {path} as a personal agent"),
                &saved,
            ))
        }
        other => Err(format!(
            "unknown action {other}: use get, save, set_enabled, delete or import"
        )),
    }
}

async fn agent_manage(ax: &mut Ax, action: &str, params: &Value) -> Result<Value, String> {
    if private_agent_call(action, params) {
        let root = ax.project_root().to_path_buf();
        return private_agent_manage(&root, action, params).await;
    }
    let root = ax.project_root().to_path_buf();
    let pool = ax.db_pool().clone();
    // The orchestration gate holds here too (SPEC-05 X13): an MCP server an
    // agent run started is part of that run, and a run changes no agent.
    if action != "get" {
        agent_checks::gate(
            &pool,
            action,
            params.get("enabled").and_then(Value::as_bool),
        )
        .await?;
    }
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
            // The version an edit starts from (`basedOn`, SPEC-08 U10), read
            // with the text under one lock (review 08-2).
            let (agent, version) = ax_policy::get_agent_versioned(&pool, &root, &id)
                .await?
                .ok_or_else(|| format!("agent not found: {id}"))?;
            Ok(json!({
                "text": format!("agent {id} ({})", agent.frontmatter.scope),
                "ok": true,
                "kind": "agent",
                "id": id,
                "version": version,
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
            if let Some(problem) = save_shape_problem(fm) {
                return Err(problem);
            }
            let frontmatter = ax_policy::AgentFrontmatter::from_json(fm)?;
            let id = frontmatter.name.clone();
            // The same rules as the orchestration interfaces (SPEC-04 R3).
            agent_checks::check_policy_agent(&pool, &root, &frontmatter, body).await?;
            let grants_before = agent_checks::grants_of(&pool, &root, &id).await;
            // `basedOn`: the version the caller read; a save on an older one
            // is a conflict (SPEC-04 R6), checked under the writer's lock.
            // `create: true`: the id must be free (`exists`, SPEC-08 U10).
            let create = match params.get("create") {
                None | Some(Value::Null) => false,
                Some(Value::Bool(create)) => *create,
                Some(_) => return Err("create is true or false".into()),
            };
            let based_on = match params.get("basedOn").filter(|v| !v.is_null()) {
                Some(based_on) => Some(
                    based_on
                        .as_i64()
                        .ok_or("basedOn must be a version number")?,
                ),
                None => None,
            };
            if create && based_on.is_some() {
                return Err("create and basedOn cannot be used together: create makes a new id, basedOn changes a stored one".into());
            }
            if create && agent_checks::project_agent_stored(&pool, &root, &id).await? {
                return Err(format!(
                    "exists: agent {id} is stored already; choose another id"
                ));
            }
            let saved = match (create, based_on) {
                (true, _) => ax_policy::save_agent_based_on(&pool, &root, frontmatter, body, 0)
                    .await
                    .map_err(|error| match ax_policy::parse_version_conflict(&error) {
                        Some(_) => {
                            format!("exists: agent {id} is stored already; choose another id")
                        }
                        None => error,
                    })?,
                (false, Some(based_on)) => {
                    ax_policy::save_agent_based_on(&pool, &root, frontmatter, body, based_on)
                        .await
                        .map_err(|error| match ax_policy::parse_version_conflict(&error) {
                            Some((current, based_on)) => {
                                agent_checks::changed(&id, current, based_on)
                            }
                            None => error,
                        })?
                }
                (false, None) => ax_policy::save_agent(&pool, &root, frontmatter, body).await?,
            };
            agent_checks::audit_policy_grants(&pool, &root, &id, &grants_before).await?;
            let verb = if saved.created { "created" } else { "updated" };
            let mut out = answer(format!("agent {id} {verb}"), &id, Some(&saved));
            out["version"] = json!(saved.version);
            Ok(out)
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
            // Nothing may lose the agent it runs (SPEC-04 R11).
            let usages = agent_checks::agent_usages(&pool, &root, &id).await?;
            if !usages.is_empty() {
                return Err(format!(
                    "agent {id} is still used by {}; change or remove those first",
                    usages.join(", ")
                ));
            }
            let deleted = ax_policy::delete_agent(&pool, &root, &id)
                .await?
                .ok_or_else(|| format!("agent not found: {id}"))?;
            let export = &deleted.export;
            // Every file Ax had to leave in place is named in the text.
            let mut text = format!("agent {id} deleted");
            if let Some(reason) = export
                .reason
                .as_deref()
                .filter(|_| export.state == "conflict")
            {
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
        // A file the listing found (`ax_agents` `found`), named by its source
        // and path. `name` gives the agent another name; `replace` lets it
        // take the place of the agent that has the name.
        "import" if params.get("path").is_some_and(|v| !v.is_null()) => {
            let text_of = |key: &str| match params.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(s)) => Ok(Some(s.as_str())),
                Some(_) => Err(format!("{key} must be text")),
            };
            let path = text_of("path")?.unwrap_or_default();
            let source = text_of("source")?.ok_or("source is required with path")?;
            let name = text_of("name")?;
            let replace = match params.get("replace") {
                None | Some(Value::Null) => false,
                Some(Value::Bool(replace)) => *replace,
                Some(_) => return Err("replace is true or false".into()),
            };
            let read = ax_policy::read_found_agent(&root, source, path, name)?;
            let id = read.frontmatter.name.clone();
            let stored = ax_policy::get_agent(&pool, &root, &id).await?.is_some();
            if stored && !replace {
                return Err(format!(
                    "exists: agent {id} is stored already; pass another name, or replace: true"
                ));
            }
            // The file is held to the same rules as a save (SPEC-04 R3).
            agent_checks::check_policy_agent(&pool, &root, &read.frontmatter, &read.body).await?;
            let grants_before = agent_checks::grants_of(&pool, &root, &id).await;
            let saved = if read.found.in_place && !stored {
                // `.claude/agents/<name>.md` as Ax expects it stays untouched.
                ax_policy::import_agent(&pool, &root, &id).await?
            } else {
                ax_policy::import_found_agent(&pool, &root, read, replace).await?
            };
            agent_checks::audit_policy_grants(&pool, &root, &id, &grants_before).await?;
            Ok(answer(
                format!("agent {id} imported from {path}"),
                &id,
                Some(&saved),
            ))
        }
        "import" => {
            let id = id_param()?;
            // The file is held to the same rules as a save (SPEC-04 R3).
            let file = root
                .join(ax_policy::IDE_AGENTS_DIR)
                .join(format!("{id}.md"));
            if ax_policy::is_valid_agent_name(&id) && !ax_policy::reached_through_link(&root, &id) {
                if let Ok(text) = std::fs::read_to_string(&file) {
                    let (frontmatter, body) = ax_policy::parse_agent(&text)?;
                    agent_checks::check_policy_agent(&pool, &root, &frontmatter, &body).await?;
                }
            }
            let grants_before = agent_checks::grants_of(&pool, &root, &id).await;
            let saved = ax_policy::import_agent(&pool, &root, &id).await?;
            agent_checks::audit_policy_grants(&pool, &root, &id, &grants_before).await?;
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
    let action = params
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("list");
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
                || (action == "import"
                    && params.get("dryRun").and_then(Value::as_bool) == Some(true));
            if dry || plan.is_blocked() {
                return Ok(json!({ "plan": plan, "applied": false, "unknown": unknown }));
            }
            let report = match &target {
                Target::Project(root) => {
                    seeding::apply_and_index(ax.db_pool(), root, &plan).await?
                }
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
    let action = params.get("action").and_then(Value::as_str).ok_or(
        "action is required: get, save, set_enabled, delete, import, pending, approve or reject",
    )?;
    if action == "pending" {
        return policy_pending(ax, &params).await;
    }
    if action == "import_host" {
        return policy_import_host(ax, &params).await;
    }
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
    // `create` and `basedOn` are checks of an agent save only: anywhere else
    // they are refused, so a caller never believes one was applied (review 08-3).
    let agent_save = kind.is_none() && action == "save";
    for key in ["create", "basedOn"] {
        if !agent_save && params.get(key).is_some_and(|v| !v.is_null()) {
            return Err(format!(
                "{key} is not an argument of {action} for kind {}; only an agent save takes it",
                params
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
            ));
        }
    }
    // An agent has its own store; a rule and a skill share the one below.
    let Some(kind) = kind else {
        return agent_manage(ax, action, &params).await;
    };
    let store = PolicyStore::new(ax.db_pool().clone(), ax.project_root().to_path_buf());
    let label = kind.label();
    // Set by the remote server for the holder of the global policy capability.
    let wide = crate::policy_scope_grant::current().is_some();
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
            if !wide {
                if let Some(problem) = save_shape_problem(fm) {
                    return Err(problem);
                }
            }
            // The id and any external source file are checked like every caller's.
            let id = checked_caller_paths(&store, kind, fm).await?;
            let existing = managed_item(&store, kind, &id).await?;
            if let Some(existing) = &existing {
                writable_project_item(kind, &id, existing, wide)?;
            }
            let scope = save_scope(kind, &id, fm, existing.as_ref(), wide)?;
            let mut fm = fm.clone();
            fm["scope"] = json!(scope);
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
            audit_wide_change(ax, kind, &id, &scope, "saved").await;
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
            writable_project_item(kind, &id, &existing, wide)?;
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
            audit_wide_change(ax, kind, &id, &existing.scope, state).await;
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
            writable_project_item(kind, &id, &existing, wide)?;
            let removed = match kind {
                PolicyKind::Rule => store.delete_rule(&id).await,
                PolicyKind::Skill => store.delete_skill(&id).await,
            }
            .map_err(|e| e.to_string())?;
            if !removed {
                return Err(format!("{label} not found: {id}"));
            }
            audit_wide_change(ax, kind, &id, &existing.scope, "deleted").await;
            Ok(json!({
                "text": format!("{label} {id} deleted"),
                "ok": true,
                "kind": label,
                "id": id,
            }))
        }
        "approve" | "reject" => {
            let id = id_param()?;
            let root = store.project_root().to_path_buf();
            let in_queue = ax_policy::list_pending(&root)
                .map_err(|e| e.to_string())?
                .iter()
                .any(|i| i.id == id && i.kind == label);
            let mut scope = "project".to_string();
            if !in_queue {
                // Pending in place: the item is changed where it lives, so the
                // same scope rule as every other change here holds.
                let existing = managed_item(&store, kind, &id)
                    .await?
                    .ok_or_else(|| format!("pending item not found: {id}"))?;
                writable_project_item(kind, &id, &existing, wide)?;
                scope = existing.scope;
            }
            let result = if action == "approve" {
                ax_policy::approve_pending_kind(ax.db_pool(), &root, &id, Some(label)).await
            } else {
                ax_policy::reject_pending_kind(ax.db_pool(), &root, &id, Some(label)).await
            }
            .map_err(|e| e.to_string())?;
            let done = if action == "approve" {
                "approved"
            } else {
                "rejected"
            };
            audit_wide_change(ax, kind, &id, &scope, done).await;
            Ok(json!({
                "text": format!("{label} {id} {done}"),
                "ok": result.ok,
                "kind": label,
                "id": id,
                "action": action,
                "origin": if in_queue { ax_policy::review::ORIGIN_QUEUE } else { ax_policy::review::ORIGIN_IN_PLACE },
            }))
        }
        other => Err(format!(
            "unknown action {other}: use get, save, set_enabled, delete, pending, approve or reject"
        )),
    }
}

/// `ax_policy_manage action=pending`: every rule and skill that waits for a
/// decision, from the review queue and marked `status: pending` in place
/// (F-007). `kind` (rule or skill) narrows the list.
async fn policy_pending(ax: &mut Ax, params: &Value) -> Result<Value, String> {
    let want = match params.get("kind").and_then(Value::as_str) {
        None => None,
        Some(k @ ("rule" | "skill")) => Some(k.to_string()),
        Some(_) => return Err("kind must be rule or skill for pending".into()),
    };
    let store = PolicyStore::new(ax.db_pool().clone(), ax.project_root().to_path_buf());
    let queue = ax_policy::list_review(&store)
        .await
        .map_err(|e| e.to_string())?;
    let root = ax.project_root().to_path_buf();
    let home = ax_utils::paths::home_dir();
    // Paths are shown inside the project or the home folder only, so a remote
    // caller learns nothing else about the machine.
    let shown = |path: &str| -> String {
        let p = Path::new(path);
        if let Ok(rel) = p.strip_prefix(&root) {
            return rel.to_string_lossy().replace('\\', "/");
        }
        if let Some(rel) = home.as_deref().and_then(|h| p.strip_prefix(h).ok()) {
            return format!("~/{}", rel.to_string_lossy().replace('\\', "/"));
        }
        p.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default()
    };
    let items: Vec<_> = queue
        .items
        .into_iter()
        .filter(|i| want.as_deref().is_none_or(|k| i.kind == k))
        .map(|mut i| {
            i.path = shown(&i.path);
            i
        })
        .collect();
    let invalid: Vec<_> = queue
        .invalid
        .into_iter()
        .filter(|i| want.as_deref().is_none_or(|k| i.kind == k))
        .map(|mut i| {
            i.path = shown(&i.path);
            i
        })
        .collect();
    let mut text = if items.is_empty() {
        "No pending policy items.".to_string()
    } else {
        items
            .iter()
            .map(|i| {
                let origin = if i.origin == ax_policy::review::ORIGIN_IN_PLACE {
                    "pending in place"
                } else {
                    "review queue"
                };
                format!("[{}] {} ({origin})", i.kind, i.id)
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    for bad in &invalid {
        text.push_str(&format!(
            "\n[{}] {} cannot be read: {}",
            bad.kind, bad.id, bad.error
        ));
    }
    Ok(json!({
        "text": text,
        "ok": true,
        "items": items,
        "invalid": invalid,
    }))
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
/// `ax_project_memory` actions that change a note.
pub const PROJECT_MEMORY_WRITE_ACTIONS: &[&str] = &["set", "append", "delete"];

/// Project memory (`.ax/memory/`): the index and one note per topic that
/// every preflight reads. list, get, preflight (what a prompt would get), set,
/// append (a dated line), delete.
fn project_memory_tool(ax: &mut Ax, params: Value) -> Result<Value, String> {
    project_memory_call(ax.project_root(), &params)
}

/// `ax_project_memory` for the project at `root`; `ax notes` gives the same answers.
pub fn project_memory_call(root: &Path, params: &Value) -> Result<Value, String> {
    use ax_memory::project_notes as notes;
    let root = root.to_path_buf();
    let text = |key: &str| {
        params
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let topic = text("topic");
    let need_topic = || {
        if topic.trim().is_empty() {
            Err("give topic".to_string())
        } else {
            Ok(())
        }
    };
    match params
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("list")
    {
        "list" => {
            let all = notes::list(&root);
            let listing = if all.is_empty() {
                format!(
                    "No project memory yet. Add a note with action=set; it is kept in {}/.",
                    notes::NOTES_DIR
                )
            } else {
                notes::index_text(&all)
            };
            Ok(json!({
                "text": listing,
                "folder": notes::notes_dir(&root).display().to_string(),
                "budgetChars": notes::PREFLIGHT_BUDGET_CHARS,
                "count": all.len(),
                "notes": all.iter().map(|n| json!({
                    "topic": n.topic, "description": n.description, "updated": n.updated, "chars": n.chars,
                })).collect::<Vec<_>>(),
            }))
        }
        "get" => {
            need_topic()?;
            match notes::get(&root, &topic)? {
                Some(note) => Ok(
                    json!({ "text": format!("# {}\n{}\n\n{}", note.topic, note.description, note.body), "note": note }),
                ),
                None => Err(format!("No project memory note \"{topic}\".")),
            }
        }
        "preflight" => {
            let block =
                notes::preflight_block(&root, &text("prompt"), notes::PREFLIGHT_BUDGET_CHARS);
            Ok(
                json!({ "text": if block.is_empty() { "No project memory yet.".to_string() } else { block.clone() }, "block": block, "budgetChars": notes::PREFLIGHT_BUDGET_CHARS, "picks": notes::preflight_picks(&root, &text("prompt"), notes::PREFLIGHT_BUDGET_CHARS) }),
            )
        }
        "set" => {
            need_topic()?;
            let note = notes::set(&root, &topic, &text("body"), &text("description"))?;
            Ok(
                json!({ "text": format!("Saved project memory note {} ({} characters).", note.topic, note.chars), "note": note }),
            )
        }
        "append" => {
            need_topic()?;
            let line = text("body");
            if line.trim().is_empty() {
                return Err("give body: the line to add".into());
            }
            let note = notes::append(&root, &topic, &line, &text("description"))?;
            Ok(
                json!({ "text": format!("Added to project memory note {}.", note.topic), "note": note }),
            )
        }
        "delete" => {
            need_topic()?;
            let gone = notes::delete(&root, &topic)?;
            Ok(
                json!({ "text": if gone { format!("Deleted project memory note {topic}.") } else { format!("No project memory note \"{topic}\".") }, "deleted": gone }),
            )
        }
        other => Err(format!(
            "unknown action {other}: list, get, preflight, set, append or delete"
        )),
    }
}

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

/// A line a turn memory body holds about itself, not what was asked.
fn is_turn_bookkeeping_line(line: &str) -> bool {
    [
        ax_memory::CONVERSATION_PREFIX,
        "Request: ",
        "Files: ",
        "Commits:",
        "Changes:",
        "Outcome: ",
    ]
    .iter()
    .any(|prefix| line.starts_with(prefix))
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
    // A turn kept from a wrapped message (a relay, a wake, a task notification) is
    // titled and summarised by its human text, at read time: the row is not changed.
    if row.kind == "turn" {
        let opened = ax_usage::envelope::unwrap(&row.body);
        if let Some(kind) = opened.kind {
            item["envelope"] = json!(kind.label());
            if !opened.text.is_empty() {
                item["summary"] = json!(memory_summary(&opened.text));
            }
        }
        // A turn without request text starts with its own bookkeeping lines
        // (`Conversation: …`); those are not a title, the stored one stays.
        let title = ax_usage::envelope::clean_title(&row.body, 120)
            .filter(|t| !is_turn_bookkeeping_line(t))
            .or_else(|| ax_usage::envelope::clean_title(&row.title, 120))
            .or_else(|| opened.kind.map(|k| format!("{} message", k.label())));
        if let Some(title) = title.filter(|t| *t != row.title) {
            item["title"] = json!(title);
        }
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
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let mut item = memory_list_row(row, sessions.get(&row.id));
        // The trigger names (cues) of each memory: a page is at most 100 rows.
        item["cues"] = json!(ax_memory::cues_for(pool, &row.id).await.unwrap_or_default());
        out.push(item);
    }
    Ok(out)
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
    let scope = match params.get("scope") {
        None | Some(Value::Null) => ax_memory::MemoryScope::All,
        Some(value) => value
            .as_str()
            .and_then(ax_memory::MemoryScope::parse)
            .ok_or("scope must be kept, automatic or all")?,
    };
    Ok(ax_memory::MemoryListFilter {
        kind,
        text,
        session,
        enabled,
        scope,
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
        .ok_or("action is required: list, get, cleanup, update, set_enabled or forget")?;
    let pool = ax.db_pool();
    match action {
        "list" => {
            let (limit, offset) = page_params(&params)?;
            let filter = memory_list_filter(&params)?;
            let (rows, total) = ax_memory::list_filtered(pool, &filter, limit, offset)
                .await
                .map_err(|e| e.to_string())?;
            let kinds: Vec<Value> = ax_memory::kind_counts(pool, &filter)
                .await
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(|(kind, count)| json!({ "kind": kind, "count": count }))
                .collect();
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
            for (row, item) in rows.iter().zip(&memories) {
                let state = if row.enabled { "" } else { ", off" };
                let tags = if row.tags.is_empty() {
                    String::new()
                } else {
                    format!(" · tags: {}", row.tags.join(", "))
                };
                let cues = item["cues"]
                    .as_array()
                    .filter(|c| !c.is_empty())
                    .map(|c| {
                        let names: Vec<&str> = c.iter().filter_map(Value::as_str).collect();
                        format!(" · cues: {}", names.join(", "))
                    })
                    .unwrap_or_default();
                text.push_str(&format!(
                    "- [{}] {} ({}{state}){tags}{cues}\n",
                    row.kind, row.title, row.id
                ));
            }
            Ok(json!({ "text": text, "total": total, "memories": memories, "kinds": kinds }))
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
        "cleanup" => {
            // Suggestions only: what was not consulted for long. Removing one is a
            // separate forget the owner confirms (AX Admin, Memory, Clean up).
            let idle_days = match params.get("idleDays") {
                None | Some(Value::Null) => ax_usage::history_use::DEFAULT_IDLE_DAYS,
                Some(v) => v
                    .as_i64()
                    .filter(|d| (0..=36_500).contains(d))
                    .ok_or("idleDays must be a whole number of days, 0 to 36500")?,
            };
            let limit = match params.get("limit") {
                None | Some(Value::Null) => 50,
                Some(v) => v
                    .as_u64()
                    .filter(|n| (1..=500).contains(n))
                    .ok_or("limit must be 1 to 500")? as usize,
            };
            let filter = memory_list_filter(&params)?;
            let (rows, _) = ax_memory::list_filtered(pool, &filter, 100_000, 0)
                .await
                .map_err(|e| e.to_string())?;
            let candidates: Vec<ax_usage::history_use::CleanupCandidate> = rows
                .iter()
                .map(|row| ax_usage::history_use::CleanupCandidate {
                    id: row.id.clone(),
                    title: row.title.clone(),
                    created: row.created_at,
                })
                .collect();
            let suggestions = ax_usage::history_use::cleanup_suggestions(
                ax.project_root(),
                ax_usage::history_use::UseKind::Memory,
                &candidates,
                idle_days,
                limit,
            )
            .await?;
            let kinds: std::collections::HashMap<&str, &str> = rows
                .iter()
                .map(|row| (row.id.as_str(), row.kind.as_str()))
                .collect();
            let suggestions: Vec<Value> = suggestions
                .into_iter()
                .map(|s| {
                    let mut v = json!(s);
                    v["memoryKind"] = json!(kinds.get(s.id.as_str()).copied().unwrap_or(""));
                    v
                })
                .collect();
            let mut text = if suggestions.is_empty() {
                format!("Every memory was consulted in the last {idle_days} days.")
            } else {
                format!(
                    "{} memories not consulted in {idle_days} days or more, longest first. Nothing is removed: forget one to remove it.\n",
                    suggestions.len()
                )
            };
            for s in &suggestions {
                text.push_str(&format!(
                    "- {} ({}): {} days, {} uses\n",
                    s["title"].as_str().unwrap_or(""),
                    s["id"].as_str().unwrap_or(""),
                    s["idleDays"],
                    s["uses"]
                ));
            }
            Ok(json!({
                "text": text,
                "idleDays": idle_days,
                "considered": rows.len(),
                "suggestions": suggestions,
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
            ax_usage::history_use::forget_use(
                ax.project_root(),
                ax_usage::history_use::UseKind::Memory,
                &id,
            )
            .await;
            let note_lines = ax_memory::topic_lines::forget_memory(ax.project_root(), &id);
            Ok(json!({
                "text": format!("Memory {id} forgotten."),
                "ok": true,
                "memoryId": id,
                "forgotten": true,
                "noteLinesRemoved": note_lines,
            }))
        }
        other => Err(format!(
            "unknown action {other}: use list, get, cleanup, update, set_enabled or forget"
        )),
    }
}

/// Unix seconds (working-context rows) as Unix milliseconds, like every other time here.
/// A stored time in milliseconds. Most rows hold seconds; turn memories hold
/// milliseconds already (a value past the year 5138 in seconds), and stay as they are.
fn seconds_to_ms(stored: i64) -> i64 {
    const ALREADY_MS: i64 = 100_000_000_000;
    if stored >= ALREADY_MS {
        stored
    } else {
        stored.saturating_mul(1000)
    }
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
                put_turn_summary(&mut item, title);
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

/// `merged` plus the sessions that only ran CLI turns, most recently active first.
fn with_cli_sessions<'a>(
    mut merged: Vec<MergedSession<'a>>,
    cli: &[ax_usage::CliSession],
) -> Vec<MergedSession<'a>> {
    for c in cli {
        match merged.iter_mut().find(|m| m.id == c.session_id) {
            Some(found) => found.last_ms = found.last_ms.max(c.last_at_ms),
            None => merged.push(MergedSession {
                id: c.session_id.clone(),
                stored: None,
                last_ms: c.last_at_ms,
                events: 0,
            }),
        }
    }
    merged.sort_by(|a, b| b.last_ms.cmp(&a.last_ms).then_with(|| a.id.cmp(&b.id)));
    merged
}

/// CLI turns in the shape of `session_turns_json`, newest first.
fn cli_turns_json(turns: &[ax_usage::CliTurn]) -> Vec<Value> {
    let total = turns.len();
    turns
        .iter()
        .enumerate()
        .map(|(index, turn)| {
            let number = total - index;
            let status = if turn.ended_at_ms.is_some() {
                "finished"
            } else {
                "active"
            };
            let mut item = json!({
                "id": format!("turn-{number}"),
                "number": number,
                "startedAt": turn.started_at_ms,
                "status": status,
                "calls": 0,
                "tools": [],
                "memories": [],
                "source": "cli",
            });
            if let Some(ended) = turn.ended_at_ms {
                item["endedAt"] = json!(ended);
            }
            if turn.failed {
                item["failed"] = json!(true);
            }
            if !turn.summary.is_empty() {
                put_turn_summary(&mut item, &turn.summary);
            }
            item
        })
        .collect()
}

/// `merged` plus every registered session, most recently active first. The registry is
/// the authority: a session it holds is listed even without notes, turns or activity.
fn with_registry_sessions<'a>(
    mut merged: Vec<MergedSession<'a>>,
    registry: &[ax_usage::SessionRecord],
) -> Vec<MergedSession<'a>> {
    for r in registry {
        let last = r.last_activity_ms();
        match merged.iter_mut().find(|m| m.id == r.session_id) {
            Some(found) => found.last_ms = found.last_ms.max(last),
            None => merged.push(MergedSession {
                id: r.session_id.clone(),
                stored: None,
                last_ms: last,
                events: 0,
            }),
        }
    }
    merged.sort_by(|a, b| b.last_ms.cmp(&a.last_ms).then_with(|| a.id.cmp(&b.id)));
    merged
}

/// A session found only in older stores (not yet registered), shaped as a registry
/// record so list filters treat it the same way. `ax sessions repair` registers it.
fn unregistered_record(project: &str, id: &str, last_ms: i64) -> ax_usage::SessionRecord {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    ax_usage::SessionRecord {
        session_id: id.into(),
        project_id: project.into(),
        status: ax_usage::derive_status("active", None, last_ms, now),
        stored_status: "active".into(),
        source: "unregistered".into(),
        agent: None,
        external_chat_id: None,
        title: None,
        spec_id: None,
        plan_id: None,
        parent_session_id: None,
        origin: "unregistered".into(),
        created_at_ms: last_ms,
        updated_at_ms: last_ms,
        completed_at_ms: None,
        turn_count: 0,
        open_turns: 0,
        failed_turns: 0,
        last_turn_at_ms: None,
    }
}

/// List filters from `ax_sessions` arguments (CLI flags map to the same names).
fn session_filter(params: &Value) -> Result<ax_usage::SessionFilter, String> {
    let text = |key: &str| {
        params
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let time = |key: &str| match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_i64()
            .map(Some)
            .ok_or_else(|| format!("{key} must be a time in Unix milliseconds")),
    };
    Ok(ax_usage::SessionFilter {
        status: text("status")
            .map(|s| ax_usage::SessionStatus::parse(&s))
            .transpose()?,
        agent: text("agent"),
        source: text("source"),
        spec_id: text("spec"),
        plan_id: text("plan"),
        since_ms: time("since")?,
        until_ms: time("createdBefore")?,
    })
}

/// The lowercased words of `ax_sessions list` `text`; empty when it is not given.
fn session_words(params: &Value) -> Vec<String> {
    params
        .get("text")
        .and_then(Value::as_str)
        .map(|t| t.split_whitespace().map(str::to_lowercase).collect())
        .unwrap_or_default()
}

/// Whether every word is in the session's id, objective, title, agent or source.
fn session_has_words(
    words: &[String],
    id: &str,
    stored: Option<&ax_usage::StoredWorkingContext>,
    record: &ax_usage::SessionRecord,
) -> bool {
    if words.is_empty() {
        return true;
    }
    let hay = format!(
        "{} {} {} {} {}",
        id,
        stored.map(|s| s.context.objective.as_str()).unwrap_or(""),
        record.title.as_deref().unwrap_or(""),
        record.agent.as_deref().unwrap_or(""),
        record.source
    )
    .to_lowercase();
    words.iter().all(|w| hay.contains(w.as_str()))
}

/// Specs and plans each session is linked to in the project database: explicit links,
/// bindings, and revisions written in the session. Tables an older database lacks count
/// as empty.
async fn session_spec_links(
    pool: &sqlx::SqlitePool,
) -> std::collections::HashMap<
    String,
    (
        std::collections::BTreeSet<String>,
        std::collections::BTreeSet<String>,
    ),
> {
    let mut out: std::collections::HashMap<
        String,
        (
            std::collections::BTreeSet<String>,
            std::collections::BTreeSet<String>,
        ),
    > = std::collections::HashMap::new();
    for (sql, is_plan) in [
        ("SELECT session_id, spec_id FROM spec_session_links", false),
        ("SELECT session_id, spec_id FROM spec_bindings", false),
        (
            "SELECT session_id, spec_id FROM spec_revisions WHERE session_id IS NOT NULL",
            false,
        ),
        ("SELECT session_id, plan_id FROM plan_revisions", true),
    ] {
        let Ok(rows) = sqlx::query_as::<_, (String, String)>(sql)
            .fetch_all(pool)
            .await
        else {
            continue;
        };
        for (session, id) in rows {
            let entry = out.entry(session).or_default();
            if is_plan {
                entry.1.insert(id);
            } else {
                entry.0.insert(id);
            }
        }
    }
    out
}

/// `filter` applied to `record`, with spec and plan matched against the registry link
/// and the project's spec links alike.
fn session_passes(
    record: &ax_usage::SessionRecord,
    filter: &ax_usage::SessionFilter,
    links: Option<&(
        std::collections::BTreeSet<String>,
        std::collections::BTreeSet<String>,
    )>,
) -> bool {
    let rest = ax_usage::SessionFilter {
        spec_id: None,
        plan_id: None,
        ..filter.clone()
    };
    if !ax_usage::matches_filter(record, &rest) {
        return false;
    }
    let linked = |wanted: &Option<String>,
                  own: &Option<String>,
                  set: Option<&std::collections::BTreeSet<String>>| {
        let Some(wanted) = wanted else {
            return true;
        };
        own.as_deref()
            .is_some_and(|o| o.eq_ignore_ascii_case(wanted))
            || set.is_some_and(|s| s.iter().any(|x| x.eq_ignore_ascii_case(wanted)))
    };
    linked(&filter.spec_id, &record.spec_id, links.map(|l| &l.0))
        && linked(&filter.plan_id, &record.plan_id, links.map(|l| &l.1))
}

/// Registry turns as `ax_sessions get` returns them, newest first.
fn registry_turns_json(turns: &[ax_usage::TurnRecord]) -> Vec<Value> {
    let newest = turns.iter().map(|t| t.seq).max().unwrap_or(0);
    turns
        .iter()
        .rev()
        .map(|turn| {
            // A turn that never ended while the chat went on with a later one was
            // interrupted: only the newest turn can still be open.
            let state = if turn.state == "open" && turn.seq < newest {
                "interrupted"
            } else {
                turn.state.as_str()
            };
            let status = match state {
                "open" => "active",
                "interrupted" => "interrupted",
                _ => "finished",
            };
            let mut item = json!({
                "id": format!("turn-{}", turn.seq),
                "turnId": turn.turn_id,
                "number": turn.seq,
                "state": state,
                "startedAt": turn.started_at_ms,
                "status": status,
                "calls": 0,
                "tools": [],
                "memories": [],
                "source": turn.source,
                "origin": turn.origin,
            });
            if let Some(ended) = turn.ended_at_ms {
                item["endedAt"] = json!(ended);
            }
            if turn.state == "failed" {
                item["failed"] = json!(true);
            }
            if !turn.prompt_summary.is_empty() {
                put_turn_summary(&mut item, &turn.prompt_summary);
            }
            if let Some(memory) = &turn.memory_id {
                item["memoryId"] = json!(memory);
                item["memories"] =
                    json!([{ "id": memory, "kind": "turn", "title": "Turn memory" }]);
            }
            if let Some(agent_turn) = &turn.agent_turn_id {
                item["agentTurnId"] = json!(agent_turn);
            }
            item
        })
        .collect()
}

/// A title, objective or request as people read it: the human text without
/// envelopes (`<relay>`, `<wake>`, `<task-notification>`, …), one line, cut at a word.
/// Empty when it holds no words of its own (also an old row that stored only a tag).
fn readable_line(text: &str) -> String {
    ax_usage::envelope::clean_title(text, 160).unwrap_or_default()
}

/// A turn's `summary` as clean text, its envelope as `envelope` ("Coordinator",
/// "Task update", …) and the stored form as `raw` when the two differ.
fn put_turn_summary(item: &mut Value, stored: &str) {
    let clean = ax_usage::clean_summary(stored);
    if let Some(kind) = ax_usage::envelope::unwrap(stored).kind {
        item["envelope"] = json!(kind.label());
    }
    if clean != stored.trim() {
        item["raw"] = json!(stored);
    }
    item["summary"] = json!(clean);
}

/// Each session's first real ask, for one whose stored title is only an envelope:
/// its first turn when that holds words of its own, else the earliest turn memory's
/// ask (a relay's cited user message: memories keep the whole prompt), else the
/// first later turn with words.
async fn first_real_asks(
    root: &std::path::Path,
    pool: &sqlx::SqlitePool,
    session_ids: &[String],
) -> std::collections::HashMap<String, String> {
    let turns = ax_usage::first_asks(root, session_ids)
        .await
        .unwrap_or_default();
    let memories = first_turn_memory_asks(pool, session_ids).await;
    pick_first_asks(session_ids, &turns, &memories)
}

fn pick_first_asks(
    session_ids: &[String],
    turns: &std::collections::HashMap<String, (bool, String)>,
    memories: &std::collections::HashMap<String, String>,
) -> std::collections::HashMap<String, String> {
    session_ids
        .iter()
        .filter_map(|id| {
            let turn = turns.get(id);
            turn.filter(|(first, _)| *first)
                .map(|(_, t)| t.clone())
                .or_else(|| memories.get(id).cloned())
                .or_else(|| turn.map(|(_, t)| t.clone()))
                .map(|t| (id.clone(), t))
        })
        .collect()
}

/// The ask of each session's earliest turn memory that holds one, unwrapped: a
/// relay's cited user message, a wake's message. Turn memories keep the whole
/// prompt, where the registry kept only its first line.
async fn first_turn_memory_asks(
    pool: &sqlx::SqlitePool,
    session_ids: &[String],
) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    if session_ids.is_empty() {
        return out;
    }
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT session_id, body FROM memories
         WHERE kind = 'turn' AND session_id IN (SELECT value FROM json_each(?1))
         ORDER BY session_id, created_at, id",
    )
    .bind(serde_json::to_string(session_ids).unwrap_or_else(|_| "[]".into()))
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    for (session, body) in rows {
        if out.contains_key(&session) {
            continue;
        }
        let request = body.split("\n\nOutcome: ").next().unwrap_or(&body);
        if let Some(title) = ax_usage::envelope::clean_title(request, 80) {
            out.insert(session, title);
        }
    }
    out
}

/// `openLink` of a session row: the URL that opens its chat in the IDE, when the vendor
/// has a known link scheme (F-038). Without one the row has no `openLink`.
fn put_open_link(item: &mut Value, source_dir: Option<&str>) {
    let agent = item
        .get("agent")
        .and_then(Value::as_str)
        .map(str::to_string);
    if let Some(link) = ax_usage::open_link::ide_open_link(agent.as_deref(), source_dir) {
        item["openLink"] = json!(link.url);
        item["openIde"] = json!(link.ide);
    }
}

/// Registry fields shared by a list row and `get`.
fn put_registry_fields(
    item: &mut Value,
    record: &ax_usage::SessionRecord,
    registered: bool,
    links: Option<&(
        std::collections::BTreeSet<String>,
        std::collections::BTreeSet<String>,
    )>,
) {
    item["status"] = json!(record.status.as_str());
    item["source"] = json!(record.source);
    item["origin"] = json!(record.origin);
    item["registered"] = json!(registered);
    item["createdAt"] = json!(record.created_at_ms);
    if let Some(done) = record.completed_at_ms {
        item["completedAt"] = json!(done);
    }
    if let Some(title) = record
        .title
        .as_deref()
        .map(readable_line)
        .filter(|t| !t.is_empty())
    {
        item["title"] = json!(title);
    }
    if let Some(chat) = &record.external_chat_id {
        item["externalChatId"] = json!(chat);
    }
    if let Some(parent) = &record.parent_session_id {
        item["parentSessionId"] = json!(parent);
    }
    if record.agent.is_some() && item.get("agent").is_none() {
        item["agent"] = json!(record.agent);
    }
    // A recovered session was rebuilt from older stores. What those stores never
    // held is named, so an absent field reads as "not recorded", not as unknown.
    if record.origin == "recovered" {
        let mut missing: Vec<&str> = Vec::new();
        if item.get("agent").is_none_or(Value::is_null) {
            missing.push("agent");
        }
        if record.external_chat_id.is_none() {
            missing.push("externalChatId");
        }
        let shown_turns = item
            .get("turnCount")
            .or_else(|| item.get("turns"))
            .and_then(Value::as_i64)
            .unwrap_or(record.turn_count);
        if shown_turns == 0 {
            missing.push("turns");
        }
        if !missing.is_empty() {
            item["notRecorded"] = json!(missing);
        }
    }
    let mut specs: std::collections::BTreeSet<String> =
        links.map(|l| l.0.clone()).unwrap_or_default();
    let mut plans: std::collections::BTreeSet<String> =
        links.map(|l| l.1.clone()).unwrap_or_default();
    specs.extend(record.spec_id.clone());
    plans.extend(record.plan_id.clone());
    if !specs.is_empty() {
        item["specIds"] = json!(specs);
    }
    if !plans.is_empty() {
        item["planIds"] = json!(plans);
    }
}

/// Integrity warnings a session view shows.
fn session_warnings(record: &ax_usage::SessionRecord, registered: bool) -> Vec<String> {
    let mut out = Vec::new();
    if !registered {
        out.push(
            "Not in the session registry yet: run ax sessions repair to register it.".to_string(),
        );
    }
    if record.status == ax_usage::SessionStatus::Interrupted {
        out.push(
            "A turn has been open for more than 6 hours: finish or fail it (ax turn finish|fail)."
                .to_string(),
        );
    }
    // A chat that came in as offline events is written after the fact as well,
    // by the importer: nothing was repaired, and its source says what it is.
    if record.origin == "recovered" && record.source != ax_usage::offline_sessions::OFFLINE_SOURCE {
        out.push("Recovered by ax sessions repair from older records.".to_string());
    }
    out
}

/// The warning for a turn that finished and names no memory. A turn that came
/// in as an offline event has none by design: it is kept in the turns file,
/// and the doctor has nothing to link it to.
fn turn_memory_warning(turn: &ax_usage::TurnRecord) -> Option<String> {
    (turn.state == "finished"
        && turn.memory_id.is_none()
        && turn.source != ax_usage::offline_sessions::OFFLINE_SOURCE)
        .then(|| {
            format!(
                "Turn {} finished without a memory id: run ax sessions doctor.",
                turn.turn_id
            )
        })
}

fn recovery_json(report: &ax_usage::RecoveryReport) -> Result<Value, String> {
    let mut text = format!(
        "{} sessions and {} turns registered; {} turn snapshots scanned.\n",
        report.registered_sessions, report.registered_turns, report.snapshots_scanned
    );
    if report.findings.is_empty() {
        text.push_str("No problems found.\n");
    }
    for f in &report.findings {
        let turn = f
            .turn_id
            .as_deref()
            .map(|t| format!(" turn {t}"))
            .unwrap_or_default();
        let fix = if f.action.is_some() {
            " [repairable]"
        } else {
            ""
        };
        text.push_str(&format!(
            "- {} {}: session {}{turn}: {}{fix}\n",
            f.severity, f.kind, f.session_id, f.detail
        ));
    }
    if report.dry_run {
        text.push_str(&format!(
            "{} change(s) planned. Nothing was written.\n",
            report.actions
        ));
    } else {
        text.push_str(&format!("{} change(s) applied.\n", report.applied));
        if let Some(path) = &report.backup_path {
            text.push_str(&format!("Backup: {path}\n"));
        }
    }
    if let Some(left) = report.remaining {
        text.push_str(&format!("{left} finding(s) left after this run.\n"));
    }
    let mut value = serde_json::to_value(report).map_err(|e| e.to_string())?;
    value["text"] = json!(text);
    Ok(value)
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
            // Agents that use ax through the CLI (`ax turn begin`) leave turn events
            // in the activity log instead of MCP events.
            let cli = ax_usage::project_cli_sessions(&root, SESSIONS_SCAN_MAX).await?;
            let cli_turns: std::collections::HashMap<&str, usize> = cli
                .iter()
                .map(|c| (c.session_id.as_str(), c.turns))
                .collect();
            // The asking connection itself (ax-admin, say) is not an agent session,
            // unless it wrote notes; it would always be the most recent one.
            let own = params.get(CHAT_ARG).and_then(Value::as_str);
            // The registry holds every session from its creation on, completed ones too;
            // the older stores are merged in so nothing listed before disappears.
            let filter = session_filter(&params)?;
            // `text`: every word must be in the session's id, objective, title, agent or source.
            let words = session_words(&params);
            let registry =
                ax_usage::list_sessions(&root, &ax_usage::SessionFilter::default()).await?;
            let records: std::collections::HashMap<&str, &ax_usage::SessionRecord> = registry
                .iter()
                .map(|r| (r.session_id.as_str(), r))
                .collect();
            let links = session_spec_links(pool).await;
            let project_id = ax_usage::project_scope(&root);
            // A deleted session is not listed for what the older stores still hold of it.
            let deleted = ax_usage::deleted_sessions(&root).await;
            let merged: Vec<MergedSession> = with_registry_sessions(
                with_cli_sessions(merge_sessions(&stored, &active), &cli),
                &registry,
            )
            .into_iter()
            .filter(|m| records.contains_key(m.id.as_str()) || !deleted.contains(&m.id))
            .filter(|m| {
                m.stored.is_some()
                    || records.contains_key(m.id.as_str())
                    || Some(m.id.as_str()) != own
            })
            .filter(|m| {
                let fallback;
                let record = match records.get(m.id.as_str()) {
                    Some(r) => *r,
                    None => {
                        fallback = unregistered_record(&project_id, &m.id, m.last_ms);
                        &fallback
                    }
                };
                session_passes(record, &filter, links.get(&m.id))
                    && session_has_words(&words, &m.id, m.stored, record)
            })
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
            // Titles for sessions whose stored title is only an envelope (`<relay …>`):
            // the first turn with words of its own, else the earliest turn memory's ask.
            let first_asks = first_real_asks(&root, pool, &page_ids).await;
            // The folder each chat ran in: a chat with a known IDE link scheme opens from its badge.
            let chat_dirs = ax_usage::open_link::session_source_dirs(&root, &page_ids).await;
            for entry in page {
                let ctx = entry.stored.map(|row| &row.context).unwrap_or(&empty);
                let memories = memory_counts.get(&entry.id).copied().unwrap_or(0);
                let mut item = json!({
                    "id": entry.id,
                    "objective": readable_line(&ctx.objective),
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
                let mcp_turns = ax_usage::group_session_calls(index_rows);
                let registered = records.get(entry.id.as_str()).copied();
                // Registered turns are counted rows; a session without any (MCP-only
                // chats) keeps the count derived from its calls.
                let (turn_count, turn_source) = match registered {
                    Some(r) if r.turn_count > 0 => (r.turn_count as usize, "registry"),
                    _ => (
                        mcp_turns
                            .len()
                            .max(cli_turns.get(entry.id.as_str()).copied().unwrap_or(0)),
                        "derived",
                    ),
                };
                item["turns"] = json!(turn_count);
                item["turnSource"] = json!(turn_source);
                if let Some(tokens) = list_context_tokens(index_rows) {
                    item["contextTokens"] = json!(tokens);
                }
                let fallback;
                let record = match registered {
                    Some(r) => r,
                    None => {
                        fallback = unregistered_record(&project_id, &entry.id, entry.last_ms);
                        &fallback
                    }
                };
                put_registry_fields(
                    &mut item,
                    record,
                    registered.is_some(),
                    links.get(&entry.id),
                );
                put_open_link(&mut item, chat_dirs.get(&entry.id).map(String::as_str));
                // A provisional title: the first real ask of a recorded turn or turn memory,
                // else the first prompt the MCP hook recorded. Never a tag.
                if item.get("title").is_none() {
                    let title = first_asks.get(&entry.id).cloned().or_else(|| {
                        mcp_turns
                            .last()
                            .and_then(|t| t.title.as_deref())
                            .map(readable_line)
                            .filter(|t| !t.is_empty())
                    });
                    if let Some(title) = title {
                        item["title"] = json!(title);
                    }
                }
                let warnings = session_warnings(record, registered.is_some());
                if !warnings.is_empty() {
                    item["warnings"] = json!(warnings);
                }
                let clean_objective = readable_line(&ctx.objective);
                let objective = if !clean_objective.is_empty() {
                    clean_objective.as_str()
                } else {
                    item.get("title")
                        .and_then(Value::as_str)
                        .unwrap_or("(no objective)")
                };
                text.push_str(&format!(
                    "- {} [{}] {objective} ({turn_count} turns, {} decisions, {} open questions, {memories} memories)\n",
                    entry.id,
                    record.status.as_str(),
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
            // A session that only ran CLI turns, or only left memories, still belongs
            // here: the Vault links to it.
            let cli_turns = ax_usage::session_cli_turns(&root, &id).await?;
            let last_active = last_active.max(
                cli_turns
                    .first()
                    .map(|t| t.ended_at_ms.unwrap_or(t.started_at_ms)),
            );
            // The registry knows every session from its creation on, turns or not.
            let registered = ax_usage::get_session(&root, &id).await?;
            if registered.is_none() && ax_usage::deleted_sessions(&root).await.contains(&id) {
                return Err(format!(
                    "session not found in this project: {id}. It was removed with ax sessions delete; ax sessions undelete {id} restores it."
                ));
            }
            let registry_turns = if registered.is_some() {
                ax_usage::session_turn_records(&root, &id).await?
            } else {
                Vec::new()
            };
            let last_active = last_active.max(registered.as_ref().map(|r| r.last_activity_ms()));
            if registered.is_none()
                && row.is_none()
                && last_active.is_none()
                && rows.is_empty()
                && cli_turns.is_empty()
            {
                return Err(format!(
                    "session not found in this project: {id}. If it ran here before, ax sessions doctor shows whether older records hold it."
                ));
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
                "objective": readable_line(&ctx.objective),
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
            let mut text = format!("Session {id}\nObjective: {}\n", {
                let clean = readable_line(&ctx.objective);
                if clean.is_empty() {
                    "(none)".to_string()
                } else {
                    clean
                }
            });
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
            // Registered turns are the record (with their memory ids). Without them, MCP
            // turns come from the call log and older CLI turns from turn events.
            let (turns, turn_count, turn_source) = if !registry_turns.is_empty() {
                (
                    registry_turns_json(&registry_turns),
                    registry_turns.len(),
                    "registry",
                )
            } else if all_turns.is_empty() {
                (cli_turns_json(&cli_turns), cli_turns.len(), "derived")
            } else {
                (
                    session_turns_json(&all_turns, &rows, now_ms),
                    all_turns.len().max(cli_turns.len()),
                    "derived",
                )
            };
            // One page of turns, newest first; `offset` reaches the earlier ones.
            let per_page = params
                .get("limit")
                .and_then(Value::as_u64)
                .map_or(SESSION_TURNS_MAX, |n| (n as usize).clamp(1, 500));
            let skipped = params
                .get("offset")
                .and_then(Value::as_u64)
                .map_or(0, |n| n as usize);
            let listed = turns.len();
            let turns: Vec<Value> = turns.into_iter().skip(skipped).take(per_page).collect();
            let next_offset = (skipped + turns.len() < listed).then_some(skipped + turns.len());
            session["turnCount"] = json!(turn_count);
            session["turnsShown"] = json!(turns.len());
            session["turnOffset"] = json!(skipped);
            session["turnsMore"] = json!(next_offset.is_some());
            if let Some(next) = next_offset {
                session["nextTurnOffset"] = json!(next);
            }
            session["turnSource"] = json!(turn_source);
            let project_id = ax_usage::project_scope(&root);
            let fallback = unregistered_record(&project_id, &id, updated);
            let record = registered.as_ref().unwrap_or(&fallback);
            let links = session_spec_links(pool).await;
            put_registry_fields(&mut session, record, registered.is_some(), links.get(&id));
            let chat_dirs =
                ax_usage::open_link::session_source_dirs(&root, std::slice::from_ref(&id)).await;
            put_open_link(&mut session, chat_dirs.get(&id).map(String::as_str));
            if session.get("title").is_none() {
                let ids = [id.clone()];
                let title = first_real_asks(&root, pool, &ids)
                    .await
                    .remove(&id)
                    .or_else(|| {
                        all_turns
                            .last()
                            .and_then(|t| t.title.as_deref())
                            .map(readable_line)
                            .filter(|t| !t.is_empty())
                    });
                if let Some(title) = title {
                    session["title"] = json!(title);
                }
            }
            let mut warnings = session_warnings(record, registered.is_some());
            warnings.extend(registry_turns.iter().filter_map(turn_memory_warning));
            session["warnings"] = json!(warnings);
            text.push_str(&format!(
                "Status: {} (source {}{})\n",
                record.status.as_str(),
                record.source,
                if registered.is_some() {
                    ""
                } else {
                    ", not registered"
                }
            ));
            if let Some(title) = session.get("title").and_then(Value::as_str) {
                text.push_str(&format!("Title: {title}\n"));
            }
            text.push_str(&format!(
                "{} memories, {} recent activity events, {turn_count} turns.\n",
                rows.len(),
                calls.len(),
            ));
            if let Some(next) = next_offset {
                text.push_str(&format!(
                    "Turns {} to {} of {listed} are listed, newest first. Earlier turns: ax sessions get {id} --offset {next} (ax_sessions offset).\n",
                    skipped + 1,
                    skipped + turns.len(),
                ));
            }
            for warning in &warnings {
                text.push_str(&format!("Warning: {warning}\n"));
            }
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
        "end" | "resume" => {
            let id = params
                .get("id")
                .and_then(Value::as_str)
                .ok_or("id is required")?;
            let id = session_id_checked(id)?.to_string();
            let at = match (action, checkpoint_turn(&params)) {
                ("resume", Some(turn)) => Some(ax_usage::checkpoint(&root, &id, turn).await?),
                _ => None,
            };
            let (record, changed) = if action == "end" {
                ax_usage::end_session(&root, &id).await?
            } else {
                ax_usage::resume_session(&root, &id).await?
            };
            let mut text = format!(
                "Session {id} is {}{}. Notes, turns and memories are kept.",
                record.status.as_str(),
                if changed { "" } else { " (no change)" }
            );
            let mut reply = json!({
                "changed": changed,
                "session": ax_usage::session_json(&record),
            });
            if let Some(at) = at {
                text.push_str(&format!(
                    " Resumed at turn {}.",
                    at["turnId"].as_str().unwrap_or_default()
                ));
                reply["checkpoint"] = at;
            }
            reply["text"] = json!(text);
            Ok(reply)
        }
        "doctor" => recovery_json(&ax_usage::session_doctor(&root, Some(pool)).await?),
        "repair" => {
            let flag = |camel: &str, snake: &str| {
                params
                    .get(camel)
                    .or_else(|| params.get(snake))
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
            };
            let options = ax_usage::RepairOptions {
                dry_run: flag("dryRun", "dry_run"),
                close_stale: flag("closeStale", "close_stale"),
                drop_dangling: flag("dropDangling", "drop_dangling"),
            };
            recovery_json(&ax_usage::session_repair_with_options(&root, Some(pool), options).await?)
        }
        "delete" | "undelete" => {
            let id = params
                .get("id")
                .and_then(Value::as_str)
                .ok_or("id is required")?;
            let id = session_id_checked(id)?.to_string();
            if action == "delete" {
                if ax_usage::is_session_deleted(&root, &id).await? {
                    return Err(format!(
                        "session {id} is already deleted (undo: action undelete)"
                    ));
                }
                let removed = ax_usage::delete_session(&root, &id).await?;
                let text = if removed {
                    format!("Session {id} deleted. Its call log and memories stay; ax sessions undelete {id} lets it be registered again.")
                } else {
                    format!("Session {id} is not registered in this project; it is marked deleted so older stores do not bring it back.")
                };
                Ok(json!({ "text": text, "id": id, "deleted": true, "registered": removed }))
            } else {
                let was = ax_usage::undelete_session(&root, &id).await?;
                let text = if was {
                    format!("Session {id} is no longer deleted. ax sessions repair recovers what older stores hold of it.")
                } else {
                    format!("Session {id} was not deleted.")
                };
                Ok(json!({ "text": text, "id": id, "undeleted": was }))
            }
        }
        "context" => {
            let id = params
                .get("id")
                .and_then(Value::as_str)
                .ok_or("id is required")?;
            let id = session_id_checked(id)?.to_string();
            let until = match params.get("until") {
                None | Some(Value::Null) => None,
                Some(v) => Some(
                    v.as_i64()
                        .ok_or("until must be a time in Unix milliseconds")?,
                ),
            };
            // Only a session of this project: one with notes, activity or calls in its call log here.
            let project = root.display().to_string();
            let known = ax_usage::project_working_context(&root, &id)
                .await?
                .is_some()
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
        other => Err(format!(
            "unknown action {other}: use list, get, context, end, resume, doctor, repair, delete or undelete"
        )),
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
        since: params
            .get("since")
            .and_then(Value::as_i64)
            .or_else(|| period_ms(params.get("since"), true)),
        until: params
            .get("as_of")
            .and_then(Value::as_i64)
            .or_else(|| params.get("until").and_then(Value::as_i64))
            .or_else(|| period_ms(params.get("until"), false))
            // A named `since` without `until` means that period ("last week").
            .or_else(|| {
                params
                    .get("until")
                    .is_none()
                    .then(|| period_end(params.get("since")))
                    .flatten()
            }),
    }
}

fn wall_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// A date (YYYY-MM-DD) or a named period in English or Dutch as Unix ms:
/// its start for `since`, its end for `until`.
fn period_ms(value: Option<&Value>, start: bool) -> Option<i64> {
    let text = value?.as_str()?.trim();
    if text.is_empty() {
        return None;
    }
    let now = wall_ms();
    if start {
        ax_memory::named_period(text, now).map(|(from, _)| from)
    } else {
        ax_memory::period_until(text, now)
    }
}

/// The end of a named `since` period ("last week" ends last Sunday); a plain
/// date has none.
fn period_end(value: Option<&Value>) -> Option<i64> {
    let text = value?.as_str()?.trim();
    if text.is_empty() || ax_memory::parse_since(text).is_some() {
        return None;
    }
    ax_memory::named_period(text, wall_ms()).map(|(_, end)| end)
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
        let mut text = format_explore_text(&result).replacen("# Explore:", "# Node:", 1);
        text.push_str(&symbol_histories(ax.project_root(), &result));
        text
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

/// For a project that keeps edits (`history.actions` is `edits`): under each
/// symbol, the turns whose edits wrote lines it still holds. The symbol's
/// lines are read from the file as it is now.
fn symbol_histories(root: &Path, result: &ax_types::ExploreResult) -> String {
    use ax_memory::intel::actions;
    if actions::mode(root) != actions::Mode::Edits {
        return String::new();
    }
    let mut out = String::new();
    for entry in result.entries.iter().take(3) {
        let node = &entry.node;
        let from = usize::try_from(node.start_line.max(1)).unwrap_or(1) - 1;
        let to = usize::try_from(node.end_line).unwrap_or(0).max(from + 1);
        let source = std::fs::read_to_string(root.join(&node.file_path))
            .ok()
            .map(|file| {
                file.lines()
                    .skip(from)
                    .take(to - from)
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .or_else(|| entry.source.clone());
        let Some(source) = source else {
            continue;
        };
        if let Some(history) = actions::symbol_history(root, &node.file_path, &source, 5) {
            out.push_str(&format!(
                "\n\n## Changed by: {}\n{history}",
                node.qualified_name
            ));
        }
    }
    out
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

#[cfg(test)]
const CONTEXT_CACHE_LINE: &str = "## Context tools\n\nUse `ax_expand` with a cache ID and optional character offset to recover large replies; `ax_node` returns one symbol. Use `fresh: true` to rerun graph queries after context loss. Record decisions with `ax_session`; pass `known_context` only if you still hold that snapshot. After compaction or reset, retrieve missing rules with `ax_rules` and skills with `ax_skill`. Never assume an earlier delivery is still in the client context.";

pub fn server_instructions(has_policy: bool) -> String {
    let mut s = String::from("You have access to ax code intelligence tools (MCP).\n\n");
    // Always shipped — works even in a project with no policy yet, so the
    // first durable directive can bootstrap the policy store.
    s.push_str(
        "Turn start: call ax_preflight with the user prompt and open/changed files. If you have not called it this turn, call it now before other work.\n\
         Directive capture (IMPORTANT): whenever the user states a durable rule — phrases like 'je moet', 'altijd', 'nooit', 'voortaan', 'always', 'never', 'you must', or '@rule' — treat it as a rule to persist. preflight returns directiveDetected + a ready captureProposal; ask the questions it lists, then call ax_policy_capture(action=\"save\", rule) after the user confirms. This works even if the project has no policy yet — the first save bootstraps it. Do not silently ignore such directives.\n\
         Answer model: when ax_preflight returns <ax_model_pending job=...> (no rules yet), tell the user in one line that ax is still searching and they can say skip; keep your turn and call ax_preflight {\"modelJob\": job, \"choice\": \"wait\"} again while it says still running (up to 7 s per call), or \"choice\": \"skip\" when the user says skip. modelWaitMs (0-7000) sets the quick wait.\n\n",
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
         Project intelligence: preflight's earlier_work section shows what earlier turns did on the prompt's topic (turns, commits, decisions, the note, artifacts). At the end of a turn store what matters in the right layer (skill capture): a decision, fix or convention with ax_remember and a trigger; topic knowledge or a user preference in a project note (ax_project_memory); a phase outcome as a dated line in that note; a plan or report as a versioned artifact (ax_artifact). Never store trivia or secrets. `ax intel proposals` lists the memories ax proposes.\n\n\
         Context cache: an oversized graph reply keeps its head inline and ends with a footer id; other oversized replies become a short stub with an id. Call ax_expand with that id to read the rest. ax_stash stores a chat slice or another tool result the same way. ax_cache_status (through ax_tool) reports context-cache and file-token-cache counts (no bodies). Preflight lists recent ids and memory titles, not bodies. This is not a dump of the memory vault.\n\n\
         Conversation cache: A repeated graph call in this conversation returns a short `[ax cache hit]` reference; the answer is already in your context or in ax_expand with its id. Read <ax_session_context> in preflight before searching again; pass fresh: true to force a new query. Editing a cited file invalidates the entry.\n\n\
         Working context: Record a durable fact, file, symbol, decision, or open question with `ax_session` (actions add, update, compact, clear). Preflight shows `<ax_working_context>`; pass its hash as known_context and an unchanged snapshot comes back as one line. Pass the `session` id from `<ax_chat>` to every ax call in this chat; a preflight without it starts a new chat. A changed index marks it stale; compact confirms the notes against the current index.\n\n\
         Ops (prefer MCP — do NOT shell ax CLI when MCP is connected). A tool that is not in tools/list runs through ax_tool {\"name\": \"<tool>\", \"arguments\": {...}}:\n\
         - ax_sync after local edits that should refresh the graph\n\
         - ax_index with force=true for a full rebuild\n\
         - ax_lsp action=status|enrich for language-server Exact edges\n\
         - ax_ship mode=evaluate|ci for the quality gate (never process::exit)\n\
         - ax_policy_index to refresh rules/skills from .ax/policy/\n\
         Shell CLI when MCP is unreachable (state Mode: CLI: a transport change with full functionality, not DEGRADED) or for install/upgrade/web/share/ship --watch. State Mode: DEGRADED only when an ax capability fails through the CLI too (the ax executable cannot be found or the command errors); `ax doctor --capabilities` shows which.\n\n\
         projectPath must identify this MCP server's project; connect a separate server for another monorepo project. Prefer ax over grep/read for code structure.",
    );
    s
}

/// Today as `YYYY-MM-DD` (UTC).
fn today_ymd() -> String {
    let days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() / 86_400)
        .unwrap_or(0) as i64;
    // Civil from days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests {
    #[test]
    fn recent_work_lines_name_their_chat() {
        let line = super::recent_work_line(
            1_800_000_000_000,
            "Fix the hook",
            Some("Done"),
            Some("crates"),
            "cpl_c4f55767-1",
        );
        assert!(
            line.contains("\"Fix the hook\" → Done (in crates) · Chat: cpl_c4f55767-1"),
            "{line}"
        );
        let bare = super::recent_work_line(1_800_000_000_000, "x", None, None, "");
        assert!(!bare.contains("Chat:"), "{bare}");
    }

    #[test]
    fn a_wrapped_turn_summary_reads_clean_with_its_envelope_and_raw_form() {
        let mut item = json!({});
        put_turn_summary(&mut item, "<task-notification>\n<summary>Background command \"Run e2e\" completed</summary>\n</task-notification>");
        assert_eq!(item["summary"], "Background command \"Run e2e\" completed");
        assert_eq!(item["envelope"], "Task update");
        assert!(item["raw"]
            .as_str()
            .unwrap()
            .starts_with("<task-notification>"));
        let mut tag_only = json!({});
        put_turn_summary(&mut tag_only, "<relay from=\"coordinator\" session=\"[redacted]\" current-time=\"2026-12-12T14:08:15Z\">");
        assert_eq!(tag_only["summary"], "Coordinator message");
        assert_eq!(tag_only["envelope"], "Coordinator");
        let mut plain = json!({});
        put_turn_summary(&mut plain, "Fix the login");
        assert_eq!(plain["summary"], "Fix the login");
        assert!(plain.get("raw").is_none() && plain.get("envelope").is_none());
        assert_eq!(
            readable_line("<wake reason=\"x\"><message from=\"human\">Status</message></wake>"),
            "Status"
        );
        assert_eq!(readable_line("https://example.org/a"), "");
    }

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
    fn only_a_question_about_what_was_said_gets_the_chat_answer() {
        assert!(asks_what_was_said(
            "wat heb ik je gevraagd over de embedding-modellen"
        ));
        assert!(!asks_what_was_said(
            "wat heb ik aan ax gedaan? noem de belangrijkste onderwerpen"
        ));
    }

    #[test]
    fn a_question_about_merged_pull_requests_is_known() {
        assert!(asks_merged_pull_requests(
            "Welke pull requests van ax zijn er op main gemerged? Noem de PR-nummers."
        ));
        assert!(asks_merged_pull_requests("which PRs were merged"));
        assert!(!asks_merged_pull_requests(
            "wat heb ik gedaan aan de merge-logica"
        ));
        assert!(!asks_merged_pull_requests(
            "hoe gaan we om met pull requests"
        ));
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
        tools.push(crate::any_tool::definition());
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
    fn files_table_names_folders_and_languages_once() {
        let file = |path: &str, language, errors| ax_types::FileRecord {
            path: path.to_string(),
            content_hash: "0123456789abcdef0123456789abcdef".to_string(),
            language,
            size: 10,
            modified_at: 1,
            indexed_at: 2,
            node_count: 3,
            errors,
        };
        let problem = ax_types::ExtractionError {
            message: "bad".to_string(),
            file_path: None,
            line: Some(4),
            column: None,
            severity: ax_types::ExtractionSeverity::Error,
            code: None,
        };
        let v = files_table(&[
            file("src/a.rs", ax_types::Language::Rust, None),
            file("src\\b.rs", ax_types::Language::Rust, Some(vec![problem])),
            file("top.ts", ax_types::Language::Typescript, Some(vec![])),
        ]);
        assert_eq!(v["dirs"], json!(["src", ""]));
        assert_eq!(v["languages"], json!(["rust", "typescript"]));
        assert_eq!(
            v["rows"][0],
            json!([0, "a.rs", 0, 10, 3, 1, 2, "0123456789abcdef"])
        );
        assert_eq!(v["rows"][1][1], "b.rs");
        assert_eq!(
            v["rows"][2],
            json!([1, "top.ts", 1, 10, 3, 1, 2, "0123456789abcdef"])
        );
        assert_eq!(v["errors"]["1"][0]["message"], "bad");
        assert!(v["errors"].get("2").is_none());
        assert_eq!(
            v["columns"].as_array().unwrap().len(),
            v["rows"][0].as_array().unwrap().len()
        );
        assert!(v["text"]
            .as_str()
            .unwrap()
            .starts_with("3 indexed files in 2 folders, 1 with"));
    }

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
        for name in crate::tool_filter::ON_REQUEST_TOOLS {
            assert!(
                catalog.contains(&name.to_string()),
                "ON_REQUEST_TOOLS names {name}, which is not a real tool (typo?)"
            );
        }
        // `AX_MCP_TOOLS` reads these two words as a catalog, never as a tool.
        for word in ["ax_lean", "ax_all"] {
            assert!(!catalog.contains(&word.to_string()), "{word} is a tool");
        }
    }

    #[test]
    fn the_lean_catalog_lists_the_default_tools_with_eight_in_a_short_form() {
        use crate::tool_filter::resolve_tool_allowlist_from as allow;
        let default = ToolHandler::list_tools_for(true, allow(None));
        let lean = ToolHandler::list_tools_for(true, allow(Some("lean")));
        assert_eq!(tool_names(&lean), tool_names(&default));

        let mut short = Vec::new();
        for (lean, default) in lean["tools"]
            .as_array()
            .unwrap()
            .iter()
            .zip(default["tools"].as_array().unwrap())
        {
            if lean == default {
                continue;
            }
            let name = lean["name"].as_str().unwrap();
            assert_eq!(
                Some(lean.clone()),
                crate::lean_catalog::short_form(name),
                "{name} differs from the default and is not its short form"
            );
            short.push(name);
        }
        short.sort_unstable();
        let mut expected = crate::lean_catalog::SHORT_FORMS.to_vec();
        expected.sort_unstable();
        assert_eq!(short, expected);

        // A tool named next to `lean` is listed in full, as it is by default.
        let with_ship = ToolHandler::list_tools_for(true, allow(Some("lean,ship")));
        let ship = with_ship["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == "ax_ship");
        assert_eq!(
            ship,
            ToolHandler::list_tools_for(true, allow(Some("ship")))["tools"]
                .as_array()
                .unwrap()
                .iter()
                .find(|tool| tool["name"] == "ax_ship")
        );
        assert!(ship.is_some());
    }

    #[test]
    fn ax_tool_is_listed_last_in_every_catalog_and_takes_no_shared_argument() {
        use crate::tool_filter::resolve_tool_allowlist_from as allow;
        for raw in [None, Some("lean"), Some("all"), Some("ship")] {
            for has_policy in [false, true] {
                let listed = ToolHandler::list_tools_for(has_policy, allow(raw));
                assert_eq!(
                    listed["tools"].as_array().unwrap().last(),
                    Some(&crate::any_tool::definition()),
                    "{raw:?}"
                );
            }
        }
        let default = tool_names(&ToolHandler::list_tools_for(true, allow(None)));
        for name in crate::tool_filter::ON_REQUEST_TOOLS {
            assert!(
                !default.contains(&name.to_string()),
                "{name} is listed by default"
            );
        }
        let all = tool_names(&ToolHandler::list_tools_for(true, allow(Some("all"))));
        for name in crate::tool_filter::ON_REQUEST_TOOLS {
            assert!(all.contains(&name.to_string()), "all does not list {name}");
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
    fn memory_list_filter_reads_scope() {
        use ax_memory::MemoryScope;
        let scope = |v: Value| memory_list_filter(&v).unwrap().scope;
        assert_eq!(scope(json!({})), MemoryScope::All);
        assert_eq!(scope(json!({"scope": null})), MemoryScope::All);
        assert_eq!(scope(json!({"scope": "all"})), MemoryScope::All);
        assert_eq!(scope(json!({"scope": "kept"})), MemoryScope::Kept);
        assert_eq!(scope(json!({"scope": "automatic"})), MemoryScope::Automatic);
    }

    #[test]
    fn memory_list_filter_rejects_unknown_scope() {
        for bad in [
            json!("everything"),
            json!("Kept"),
            json!(""),
            json!(1),
            json!(true),
        ] {
            assert_eq!(
                memory_list_filter(&json!({"scope": bad})).unwrap_err(),
                "scope must be kept, automatic or all",
                "{bad}"
            );
        }
    }

    #[tokio::test]
    async fn memory_list_returns_kind_counts() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lib.rs"), "pub fn f() {}\n").unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        for (title, kind) in [
            ("Use SQLite", "decision"),
            ("Use WAL mode", "decision"),
            ("Fix the retry loop", "fix"),
            ("changed doc a.md", "graph_diff"),
        ] {
            let row = ax_memory::remember(
                ax.db_pool(),
                ax_memory::RememberInput {
                    title: title.into(),
                    body: format!("Body of {title}."),
                    kind: Some("note".into()),
                    tags: vec![],
                    files: vec![],
                    source: Some("manual".into()),
                },
            )
            .await
            .unwrap();
            sqlx::query("UPDATE memories SET kind = ? WHERE id = ?")
                .bind(kind)
                .bind(&row.id)
                .execute(ax.db_pool())
                .await
                .unwrap();
        }

        let kept = ToolHandler::call_tool(
            &mut ax,
            "ax_memory_manage",
            json!({"action": "list", "scope": "kept", "kind": "fix"}),
        )
        .await
        .unwrap();
        assert_eq!(kept["total"], 1);
        assert_eq!(kept["memories"].as_array().unwrap().len(), 1);
        assert!(kept["memories"][0]["cues"].is_array());
        // A memory's trigger names (cues) and tags are on its row and in the text.
        let id = kept["memories"][0]["id"].as_str().unwrap().to_string();
        let row = ax_memory::get(ax.db_pool(), &id).await.unwrap().unwrap();
        ax_memory::brain::register_cues(ax.db_pool(), &row, &["retry-loop".to_string()])
            .await
            .unwrap();
        let with_cue = ToolHandler::call_tool(
            &mut ax,
            "ax_memory_manage",
            json!({"action": "list", "scope": "kept", "kind": "fix"}),
        )
        .await
        .unwrap();
        assert!(with_cue["memories"][0]["cues"]
            .as_array()
            .unwrap()
            .contains(&json!("retry-loop")));
        let text = with_cue["text"].as_str().unwrap();
        assert!(
            text.contains("cues: ") && text.contains("retry-loop"),
            "{text}"
        );
        assert_eq!(
            kept["kinds"],
            json!([{"kind": "decision", "count": 2}, {"kind": "fix", "count": 1}])
        );

        let automatic = ToolHandler::call_tool(
            &mut ax,
            "ax_memory_manage",
            json!({"action": "list", "scope": "automatic"}),
        )
        .await
        .unwrap();
        assert_eq!(automatic["total"], 1);
        assert_eq!(automatic["memories"][0]["kind"], "graph_diff");
        assert_eq!(
            automatic["kinds"],
            json!([{"kind": "graph_diff", "count": 1}])
        );

        let everything =
            ToolHandler::call_tool(&mut ax, "ax_memory_manage", json!({"action": "list"}))
                .await
                .unwrap();
        assert_eq!(everything["total"], 4);
        assert_eq!(everything["kinds"].as_array().unwrap().len(), 3);

        assert!(ToolHandler::call_tool(
            &mut ax,
            "ax_memory_manage",
            json!({"action": "list", "scope": "nope"})
        )
        .await
        .is_err());
    }

    #[test]
    fn memory_manage_schema_describes_scope() {
        let defs = extra_tools();
        let def = defs
            .iter()
            .find(|d| d["name"] == "ax_memory_manage")
            .expect("ax_memory_manage");
        let scope = &def["inputSchema"]["properties"]["scope"];
        assert_eq!(scope["type"], "string");
        assert_eq!(scope["enum"], json!(["kept", "automatic", "all"]));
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
    async fn recall_counts_its_memories_and_cleanup_suggests_the_unconsulted_without_removing() {
        let _env = crate::test_env::shared().await;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lib.rs"), "pub fn f() {}\n").unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        let mut ids = Vec::new();
        for (title, body) in [
            ("Zebra tokens decision", "We store zebra tokens per tenant."),
            (
                "Unrelated walrus note",
                "The walrus importer runs at night.",
            ),
        ] {
            let out = ToolHandler::call_tool(
                &mut ax,
                "ax_remember",
                json!({ "title": title, "body": body, "kind": "decision" }),
            )
            .await
            .unwrap();
            let id = out["id"]
                .as_str()
                .or_else(|| out["memory"]["id"].as_str())
                .unwrap_or_else(|| panic!("no id in {out}"))
                .to_string();
            ids.push(id);
        }
        let recalled =
            ToolHandler::call_tool(&mut ax, "ax_recall", json!({ "query": "zebra tokens" }))
                .await
                .unwrap();
        assert!(
            recalled["inject"].as_str().unwrap().contains("Zebra"),
            "{recalled}"
        );

        let pool = ax_usage::open_project_pool(ax.project_root())
            .await
            .unwrap();
        let project = ax_usage::project_scope(ax.project_root());
        let stats = ax_usage::history_use::use_stats_in(
            &pool,
            &project,
            ax_usage::history_use::UseKind::Memory,
            &ids,
        )
        .await
        .unwrap();
        assert_eq!(stats.get(&ids[0]).map(|s| s.uses), Some(1), "{stats:?}");
        assert!(!stats.contains_key(&ids[1]));

        // Suggestions only: the never-consulted memory comes first, and both stay.
        let cleanup = ToolHandler::call_tool(
            &mut ax,
            "ax_memory_manage",
            json!({ "action": "cleanup", "idleDays": 0, "scope": "kept" }),
        )
        .await
        .unwrap();
        let order: Vec<&str> = cleanup["suggestions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["id"].as_str().unwrap())
            .collect();
        assert_eq!(order, [ids[1].as_str(), ids[0].as_str()], "{cleanup}");
        assert_eq!(cleanup["suggestions"][1]["uses"], 1);
        assert!(ax_memory::get(ax.db_pool(), &ids[1])
            .await
            .unwrap()
            .is_some());
        let none = ToolHandler::call_tool(
            &mut ax,
            "ax_memory_manage",
            json!({ "action": "cleanup", "scope": "kept" }),
        )
        .await
        .unwrap();
        assert_eq!(
            none["suggestions"],
            json!([]),
            "fresh memories are not suggested"
        );
        assert!(ToolHandler::call_tool(
            &mut ax,
            "ax_memory_manage",
            json!({ "action": "cleanup", "idleDays": -1 }),
        )
        .await
        .is_err());

        // Forgetting a memory forgets its use.
        ToolHandler::call_tool(
            &mut ax,
            "ax_memory_manage",
            json!({ "action": "forget", "id": ids[0] }),
        )
        .await
        .unwrap();
        let after = ax_usage::history_use::use_stats_in(
            &pool,
            &project,
            ax_usage::history_use::UseKind::Memory,
            &ids,
        )
        .await
        .unwrap();
        assert!(after.is_empty(), "{after:?}");
    }

    /// A coordinator chat: every prompt is a relay, so the registry kept only
    /// `<relay from="coordinator" …>` as its title. It is named by the person's
    /// first cited message, never by the tag, and never left without a title.
    #[tokio::test]
    async fn a_session_whose_every_prompt_is_a_relay_is_named_by_the_first_ask() {
        let _env = crate::test_env::shared().await;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lib.rs"), "pub fn f() {}\n").unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        let id = "f2b2be56-relay-only-chat";
        ax_usage::register_session(
            dir.path(),
            ax_usage::RegisterSession {
                session_id: id.into(),
                source: "hook".into(),
                title: Some(r#"<relay from="coordinator" session="[redacted]" current-time="2026-12-11T07:39:30Z">"#.into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let relay = |cited: &str, note: &str| {
            format!(
                "<relay from=\"coordinator\" session=\"session_01T\" current-time=\"2026-12-11T07:39:30Z\">\n  The messages below are picked by the coordinator session.\n  <cited id=\"cmsg_01b\" author=\"user\" name=\"Gary\" at=\"2026-12-11T07:39:20Z\" where=\"timeline\">\n      {cited}\n  </cited>\n  <note>\n      {note}\n  </note>\n</relay>\n\nChat: {id}, turn 1\n\nOutcome: Done."
            )
        };
        for (n, (cited, note)) in [
            (
                "Make the History answers a real chat, with reactions",
                "Gary asks for a chat.",
            ),
            ("Now add a hover bar", "Second ask."),
        ]
        .into_iter()
        .enumerate()
        {
            sqlx::query(
                "INSERT INTO memories (id, kind, title, body, files, source, created_at, updated_at, session_id, tier)
                 VALUES (?, 'turn', ?, ?, '[]', 'turn-hook', ?, ?, ?, 't1')",
            )
            .bind(format!("turn-relay-{n}"))
            .bind(r#"<relay from="coordinator" session="session_01T" current-tim"#)
            .bind(relay(cited, note))
            .bind(1_800_000_000 + n as i64)
            .bind(1_800_000_000 + n as i64)
            .bind(id)
            .execute(ax.db_pool())
            .await
            .unwrap();
        }
        let list = ToolHandler::call_tool(&mut ax, "ax_sessions", json!({"action": "list"}))
            .await
            .expect("list");
        let list = list.get("structuredContent").unwrap_or(&list).clone();
        let row = list["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == id)
            .unwrap_or_else(|| panic!("listed: {list}"));
        assert_eq!(
            row["title"],
            "Make the History answers a real chat, with reactions"
        );
        let text = list["text"].as_str().unwrap();
        assert!(
            text.contains("Make the History answers a real chat"),
            "{text}"
        );
        assert!(
            !text.contains("<relay") && !text.contains("(no objective)"),
            "{text}"
        );
        let got =
            ToolHandler::call_tool(&mut ax, "ax_sessions", json!({"action": "get", "id": id}))
                .await
                .expect("get");
        let got = got.get("structuredContent").unwrap_or(&got);
        assert_eq!(
            got["session"]["title"],
            "Make the History answers a real chat, with reactions"
        );
        assert_eq!(
            got["memories"][0]["title"]
                .as_str()
                .map(|t| t.contains('<')),
            Some(false)
        );
    }

    #[tokio::test]
    async fn status_names_the_project_remote_without_credentials() {
        let _env = crate::test_env::shared().await;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lib.rs"), "pub fn f() {}\n").unwrap();
        let git = |args: &[&str]| {
            std::process::Command::new("git")
                .args(args)
                .current_dir(dir.path())
                .output()
                .unwrap()
        };
        git(&["init", "-q"]);
        git(&[
            "remote",
            "add",
            "origin",
            "https://user:secret@github.com/acme/ledger.git",
        ]);
        let mut ax = Ax::init(dir.path()).await.unwrap();
        let out = ToolHandler::call_tool(&mut ax, "ax_status", json!({}))
            .await
            .unwrap();
        let out = out.get("structuredContent").unwrap_or(&out);
        let remote = out["remote"].as_str().expect("remote");
        assert!(remote.contains("github.com/acme/ledger"), "{remote}");
        assert!(!remote.contains("secret"), "{remote}");
    }

    #[test]
    fn a_first_turn_with_words_wins_over_a_memory_and_a_later_turn_comes_last() {
        let ids = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        let turns = std::collections::HashMap::from([
            ("a".to_string(), (true, "First turn".to_string())),
            ("b".to_string(), (false, "Later turn".to_string())),
            ("c".to_string(), (false, "Later turn".to_string())),
        ]);
        let memories = std::collections::HashMap::from([
            ("a".to_string(), "Memory ask".to_string()),
            ("b".to_string(), "Memory ask".to_string()),
        ]);
        let picked = pick_first_asks(&ids, &turns, &memories);
        assert_eq!(picked["a"], "First turn");
        assert_eq!(picked["b"], "Memory ask");
        assert_eq!(picked["c"], "Later turn");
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

    #[test]
    fn month_usage_is_added_next_to_an_untouched_session_report() {
        let session = json!({ "session_id": "s1", "turns": 0, "input_tokens": 0 });
        let base = json!({ "text": "AX AGENT ECONOMICS", "report": session, "degraded": false });
        let usage = json!({ "currency": "EUR", "cost": 12.5, "events": 3 });
        let out = attach_month_usage(base.clone(), Ok(usage.clone()));
        assert_eq!(out["report"], base["report"]);
        assert_eq!(out["degraded"], json!(false));
        assert_eq!(out["usage"], usage);
        assert!(out.get("usageError").is_none(), "{out}");
        assert_eq!(
            out["text"],
            json!("AX AGENT ECONOMICS\n\nMonth to date: €12.50, 3 model calls")
        );
    }

    #[test]
    fn a_usage_read_that_fails_keeps_the_session_report_and_names_the_reason() {
        let base =
            json!({ "text": "AX AGENT ECONOMICS", "report": { "turns": 2 }, "degraded": false });
        let out = attach_month_usage(base.clone(), Err("database is locked".into()));
        assert_eq!(out["report"], base["report"]);
        assert_eq!(out["text"], base["text"]);
        assert_eq!(out["usage"], Value::Null);
        assert!(out.as_object().unwrap().contains_key("usage"));
        assert_eq!(out["usageError"], json!("database is locked"));
        // A degraded session report still gets the month's use.
        let degraded = json!({ "text": "AX_PI_INTEGRATION_ERROR", "degraded": true, "error": "x" });
        let out = attach_month_usage(degraded, Ok(json!({ "events": 1 })));
        assert_eq!(out["degraded"], json!(true));
        assert_eq!(out["usage"]["events"], json!(1));
    }

    // A7, B4, N1
    #[test]
    fn import_and_savings_are_added_and_the_rest_is_kept() {
        let base = json!({
            "text": "AX AGENT ECONOMICS\n\nMonth to date: $1.00, 3 model calls",
            "report": { "turns": 2 },
            "usage": { "events": 3 },
            "degraded": false
        });
        let import = ax_usage::ImportStatus {
            state: "done",
            at: Some(1_700_000_000_000),
            sources: vec![ax_usage::TranscriptSource {
                agent: "claude".into(),
                dir: Some("/home/me/.claude/projects".into()),
                exists: true,
                transcripts: 4,
                imported: 1,
            }],
            error: None,
        };
        let savings =
            json!({ "tokensSaved": 1000, "costSavedUsd": 0.003, "graphCalls": 2, "calls": 5 });
        let out = attach_savings(attach_import(base.clone(), &import), Ok(savings.clone()));
        assert_eq!(out["report"], base["report"]);
        assert_eq!(out["usage"], base["usage"]);
        assert_eq!(out["degraded"], json!(false));
        assert_eq!(
            out["import"],
            json!({
                "state": "done",
                "at": 1_700_000_000_000_i64,
                "sources": [{
                    "agent": "claude",
                    "dir": "/home/me/.claude/projects",
                    "exists": true,
                    "transcripts": 4,
                    "imported": 1
                }]
            })
        );
        assert_eq!(out["savings"], savings);
        assert!(out.get("savingsError").is_none(), "{out}");
        assert_eq!(
            out["text"],
            json!("AX AGENT ECONOMICS\n\nMonth to date: $1.00, 3 model calls\nSaved this month: 1000 tokens ($0.00), 2 graph calls of 5 calls")
        );
    }

    // A9, B3
    #[test]
    fn a_failed_import_or_savings_read_names_the_reason_and_keeps_the_rest() {
        let base = json!({ "text": "AX AGENT ECONOMICS", "report": { "turns": 2 } });
        let import = ax_usage::ImportStatus {
            state: "failed",
            at: Some(5),
            sources: Vec::new(),
            error: Some("disk full".into()),
        };
        let out = attach_savings(
            attach_import(base.clone(), &import),
            Err("database is locked".into()),
        );
        assert_eq!(out["report"], base["report"]);
        assert_eq!(out["text"], base["text"]);
        assert_eq!(out["import"]["state"], json!("failed"));
        assert_eq!(out["import"]["error"], json!("disk full"));
        assert!(out.as_object().unwrap().contains_key("savings"));
        assert_eq!(out["savings"], Value::Null);
        assert_eq!(out["savingsError"], json!("database is locked"));
    }

    #[test]
    fn the_advice_result_names_a_call_log_error_and_is_not_degraded_by_it() {
        let report = json!({ "items": [], "total_estimated_avoidable_tokens": 0 });
        let ok = advice_result("t".into(), report.clone(), None);
        assert_eq!(
            ok,
            json!({ "text": "t", "report": report, "degraded": false })
        );
        let failed = advice_result("t".into(), report.clone(), Some("locked".into()));
        assert_eq!(
            failed,
            json!({ "text": "t", "report": report, "degraded": false, "callLogError": "locked" })
        );
    }

    fn now_ms() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64
    }

    #[tokio::test]
    async fn history_imports_a_claude_ai_export_sent_as_bytes_once() {
        use base64::Engine as _;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lib.rs"), "pub fn f() {}\n").unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        let export = json!([{
            "uuid": "conv-mcp", "name": "Plan", "created_at": "2026-11-02T09:00:00Z",
            "chat_messages": [
                {"uuid": "q", "sender": "human", "created_at": "2026-11-02T09:00:00Z", "text": "Plan the change"},
                {"uuid": "a", "sender": "assistant", "created_at": "2026-11-02T09:01:00Z", "text": "Here it is"}
            ]
        }]);
        let data = base64::engine::general_purpose::STANDARD.encode(export.to_string());
        let project = dir.path().display().to_string();
        let args = |dry: bool| json!({"action": "import", "dataBase64": data, "project": project, "dryRun": dry});
        let dry = ToolHandler::call_tool(&mut ax, "ax_history", args(true))
            .await
            .unwrap();
        assert_eq!(dry["dryRun"], json!(true), "{dry}");
        let scope = ax_usage::project_scope(dir.path());
        assert_eq!(dry["projects"][&scope]["newTurns"], json!(1), "{dry}");
        let done = ToolHandler::call_tool(&mut ax, "ax_history", args(false))
            .await
            .unwrap();
        assert_eq!(done["projects"][&scope]["newTurns"], json!(1), "{done}");
        let again = ToolHandler::call_tool(&mut ax, "ax_history", args(false))
            .await
            .unwrap();
        assert_eq!(again["projects"][&scope]["newTurns"], json!(0), "{again}");
        let pool = ax_usage::open_project_pool(dir.path()).await.unwrap();
        let source: String =
            sqlx::query_scalar("SELECT source FROM ax_session_turn WHERE turn_id = 'cai_q'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(source, "claude.ai");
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
        let before = now_ms();
        let reset = ToolHandler::call_tool(&mut ax, "ax_budget", json!({"action": "reset"}))
            .await
            .unwrap();
        let after = now_ms();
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
        // The budget is personal: it moved out of the shared ax.json into .ax/settings.json.
        let local = dir.path().join(".ax").join("settings.json");
        let stored: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(stored, json!({"name": "keep"}));
        let personal: Value =
            serde_json::from_str(&std::fs::read_to_string(&local).unwrap()).unwrap();
        assert_eq!(
            personal,
            json!({"budget": {"enabled": false, "monthly": 180.0, "resetAt": at}})
        );
        assert_eq!(reset["settings"]["source"], json!(".ax/settings.json"));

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
        assert!(
            undone["text"].as_str().unwrap().contains("whole month"),
            "{undone}"
        );
        let personal: Value =
            serde_json::from_str(&std::fs::read_to_string(&local).unwrap()).unwrap();
        assert_eq!(
            personal,
            json!({"budget": {"enabled": false, "monthly": 180.0}})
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
        assert!(BUDGET_WRITE_ACTIONS.contains(&"set"));
        assert!(!BUDGET_WRITE_ACTIONS.contains(&"check"));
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
        assert_eq!(
            part("total"),
            part("title") + part("body") + part("tags") + part("files")
        );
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
        assert_eq!(
            json["parts"][1]["tools"][1],
            json!({ "tool": "ax_skill", "tokens": 50, "calls": 1 })
        );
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
        assert_eq!(
            list_context_tokens(&[index_call("user_prompt", 1, 40)]),
            None
        );
        let calls = [
            index_call("ax_preflight", 1, 700),
            index_call("ax_node", 2, 200),
        ];
        assert_eq!(list_context_tokens(&calls), Some(900));
        assert_eq!(
            list_context_tokens(&[index_call("ax_guard", 1, 0)]),
            Some(0)
        );
    }

    #[test]
    fn sessions_that_only_ran_cli_turns_are_listed_once_and_by_activity() {
        let mcp = vec![MergedSession {
            id: "axs_mcp".into(),
            stored: None,
            last_ms: 2_000,
            events: 3,
        }];
        let cli = [
            ax_usage::CliSession {
                session_id: "axs_cli".into(),
                last_at_ms: 3_000,
                turns: 2,
            },
            ax_usage::CliSession {
                session_id: "axs_mcp".into(),
                last_at_ms: 5_000,
                turns: 1,
            },
        ];
        let merged = with_cli_sessions(mcp, &cli);
        let ids: Vec<(&str, i64)> = merged.iter().map(|m| (m.id.as_str(), m.last_ms)).collect();
        // Once each, the newest activity first; a CLI turn makes a session newer.
        assert_eq!(ids, [("axs_mcp", 5_000), ("axs_cli", 3_000)]);
    }

    #[test]
    fn cli_turns_have_the_shape_of_session_turns_newest_first() {
        let turns = [
            ax_usage::CliTurn {
                turn_id: "t2".into(),
                started_at_ms: 300,
                ended_at_ms: None,
                failed: false,
                summary: "add a test".into(),
            },
            ax_usage::CliTurn {
                turn_id: "t1".into(),
                started_at_ms: 100,
                ended_at_ms: Some(200),
                failed: true,
                summary: "fix the login".into(),
            },
        ];
        let json = cli_turns_json(&turns);
        assert_eq!(json[0]["number"], 2);
        assert_eq!(json[0]["status"], "active");
        assert!(json[0].get("endedAt").is_none());
        assert_eq!(json[1]["number"], 1);
        assert_eq!(json[1]["status"], "finished");
        assert_eq!(json[1]["endedAt"], 200);
        assert_eq!(json[1]["failed"], true);
        assert_eq!(json[1]["summary"], "fix the login");
        assert_eq!(json[1]["source"], "cli");
    }

    /// A turn that never ended while the chat went on is shown as interrupted;
    /// the newest turn may still be open, and every turn is in the list.
    #[test]
    fn an_open_turn_before_a_later_one_is_interrupted() {
        let turn = |seq: i64, state: &str| ax_usage::TurnRecord {
            session_id: "s".into(),
            turn_id: format!("t{seq}"),
            seq,
            state: state.into(),
            prompt_summary: String::new(),
            agent_turn_id: None,
            memory_id: None,
            source: "hook".into(),
            origin: "registered".into(),
            started_at_ms: seq,
            ended_at_ms: None,
        };
        let mut turns = vec![turn(1, "open"), turn(2, "finished"), turn(3, "open")];
        turns.extend((4..=60).map(|n| turn(n, "finished")));
        turns.push(turn(61, "open"));
        let json = registry_turns_json(&turns);
        assert_eq!(json.len(), 61, "no turn is left out");
        let state = |n: i64| {
            let item = json.iter().find(|t| t["number"] == n).unwrap();
            (
                item["state"].as_str().unwrap().to_string(),
                item["status"].as_str().unwrap().to_string(),
            )
        };
        assert_eq!(state(1), ("interrupted".into(), "interrupted".into()));
        assert_eq!(state(3), ("interrupted".into(), "interrupted".into()));
        assert_eq!(state(2), ("finished".into(), "finished".into()));
        assert_eq!(state(61), ("open".into(), "active".into()));
    }

    /// A chat that came in as offline events was written by the importer, with
    /// turns that have no turn memory: its view warns of neither.
    #[test]
    fn an_imported_chat_is_shown_without_the_warnings_of_a_repair() {
        let session = |source: &str| ax_usage::SessionRecord {
            session_id: "s".into(),
            project_id: "/p".into(),
            status: ax_usage::SessionStatus::Active,
            stored_status: "active".into(),
            source: source.into(),
            agent: None,
            external_chat_id: None,
            title: None,
            spec_id: None,
            plan_id: None,
            parent_session_id: None,
            origin: "recovered".into(),
            created_at_ms: 1,
            updated_at_ms: 2,
            completed_at_ms: None,
            turn_count: 1,
            open_turns: 0,
            failed_turns: 0,
            last_turn_at_ms: Some(2),
        };
        assert_eq!(
            session_warnings(&session("offline"), true),
            Vec::<String>::new()
        );
        assert_eq!(
            session_warnings(&session("recovered"), true),
            ["Recovered by ax sessions repair from older records."]
        );
        let turn = |source: &str, state: &str, memory: Option<&str>| ax_usage::TurnRecord {
            session_id: "s".into(),
            turn_id: "t1".into(),
            seq: 1,
            state: state.into(),
            prompt_summary: String::new(),
            agent_turn_id: None,
            memory_id: memory.map(str::to_string),
            source: source.into(),
            origin: "recovered".into(),
            started_at_ms: 1,
            ended_at_ms: Some(2),
        };
        assert_eq!(
            turn_memory_warning(&turn("offline", "finished", None)),
            None
        );
        assert_eq!(
            turn_memory_warning(&turn("hook", "finished", None)).as_deref(),
            Some("Turn t1 finished without a memory id: run ax sessions doctor.")
        );
        assert_eq!(
            turn_memory_warning(&turn("hook", "finished", Some("m1"))),
            None
        );
        assert_eq!(turn_memory_warning(&turn("hook", "open", None)), None);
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
        assert!(
            json[0].get("contextTokens").is_none(),
            "a turn without tokens has no field"
        );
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
        assert!(
            writable_project_item(PolicyKind::Rule, "r", &item("project", None), false).is_ok()
        );
        assert!(
            writable_project_item(PolicyKind::Rule, "r", &item("project", Some("")), false).is_ok()
        );
        for scope in ["company", "private", "workspace"] {
            let err = writable_project_item(PolicyKind::Skill, "s", &item(scope, None), false)
                .unwrap_err();
            assert!(err.contains("only project scope"), "{err}");
        }
        assert!(writable_project_item(
            PolicyKind::Rule,
            "r",
            &item("project", Some("team")),
            false
        )
        .is_err());
    }

    /// F-007: `ax_policy_manage` lists items marked `status: pending` in
    /// place next to the review queue, and approves and rejects them where
    /// they live.
    #[tokio::test]
    async fn policy_manage_lists_and_decides_items_pending_in_place() {
        let _env = crate::test_env::shared().await;
        let dir = tempfile::tempdir().unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        for (name, status) in [
            ("waits", "pending"),
            ("drafted", "pending"),
            ("live", "approved"),
        ] {
            let saved = ToolHandler::call_tool(
                &mut ax,
                "ax_policy_manage",
                json!({
                    "action": "save",
                    "kind": "skill",
                    "item": {"frontmatter": {"name": name, "description": "d", "status": status}, "body": "Body."}
                }),
            )
            .await
            .unwrap();
            assert_eq!(saved["ok"], true, "{saved}");
        }
        let pending =
            ToolHandler::call_tool(&mut ax, "ax_policy_manage", json!({"action": "pending"}))
                .await
                .unwrap();
        let names: Vec<(&str, &str)> = pending["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| (i["id"].as_str().unwrap(), i["origin"].as_str().unwrap()))
            .collect();
        assert_eq!(names, vec![("drafted", "inPlace"), ("waits", "inPlace")]);
        let path = pending["items"][0]["path"].as_str().unwrap();
        assert!(!path.starts_with('/'), "a path inside the project: {path}");
        // Only skills are asked for: no rule is pending.
        let rules = ToolHandler::call_tool(
            &mut ax,
            "ax_policy_manage",
            json!({"action": "pending", "kind": "rule"}),
        )
        .await
        .unwrap();
        assert_eq!(rules["items"], json!([]));

        let approved = ToolHandler::call_tool(
            &mut ax,
            "ax_policy_manage",
            json!({"action": "approve", "kind": "skill", "id": "waits"}),
        )
        .await
        .unwrap();
        assert_eq!(
            (approved["ok"].clone(), approved["origin"].clone()),
            (json!(true), json!("inPlace"))
        );
        let rejected = ToolHandler::call_tool(
            &mut ax,
            "ax_policy_manage",
            json!({"action": "reject", "kind": "skill", "id": "drafted"}),
        )
        .await
        .unwrap();
        assert_eq!(rejected["ok"], true);
        let got = ToolHandler::call_tool(
            &mut ax,
            "ax_policy_manage",
            json!({"action": "get", "kind": "skill", "id": "drafted"}),
        )
        .await
        .unwrap();
        assert_eq!(got["item"]["frontmatter"]["status"], "rejected");
        let left =
            ToolHandler::call_tool(&mut ax, "ax_policy_manage", json!({"action": "pending"}))
                .await
                .unwrap();
        assert_eq!(left["items"], json!([]));
        // A decided item is not pending any more.
        assert!(ToolHandler::call_tool(
            &mut ax,
            "ax_policy_manage",
            json!({"action": "approve", "kind": "skill", "id": "live"}),
        )
        .await
        .is_err());
    }

    #[tokio::test]
    async fn policy_manage_runs_on_stdio_and_refuses_bad_input() {
        // Reaches global.db through AX_GLOBAL_DB / AX_HOME_DIR, which other
        // tests change: read them only under the shared guard.
        let _env = crate::test_env::shared().await;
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

    /// T-015: a personal agent is listed with its scope and the project agent
    /// it shadows, changes only with the grant, and keeps its Copilot copy in step.
    #[tokio::test]
    async fn personal_agents_are_listed_changed_with_the_grant_and_exported() {
        let _env = crate::test_env::exclusive().await;
        let home = tempfile::tempdir().unwrap();
        let _home = crate::test_env::EnvVar::set("AX_HOME_DIR", home.path());
        let _db = crate::test_env::EnvVar::set("AX_GLOBAL_DB", home.path().join("global.db"));
        let _copilot = crate::test_env::EnvVar::set("COPILOT_HOME", home.path().join(".copilot"));
        std::fs::create_dir_all(home.path().join(".copilot")).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        let grant = || {
            Some(crate::policy_scope_grant::Grant {
                label: "key:test".into(),
                member_id: None,
                client_id: None,
            })
        };
        // A project agent of the same name.
        manage_tool(
            &mut ax,
            json!({"action":"save","kind":"agent","item":{
                "frontmatter":{"name":"vlk-rfr","description":"Project copy."},"body":"Project text."}}),
        )
        .await
        .unwrap();
        let save = json!({"action":"save","kind":"agent","scope":"private_user","item":{
            "frontmatter":{"name":"vlk-rfr","description":"Mine."},"body":"Private text."}});
        let err = manage_tool(&mut ax, save.clone()).await.unwrap_err();
        assert!(err.contains("global policy capability"), "{err}");

        let saved = crate::policy_scope_grant::with(grant(), manage_tool(&mut ax, save))
            .await
            .unwrap();
        assert_eq!(saved["scope"], "private_user");
        let private_file = home.path().join(".ax/private_policy/agents/vlk-rfr.md");
        let copilot_file = home.path().join(".copilot/agents/vlk-rfr.agent.md");
        assert!(private_file.is_file());
        let exported = std::fs::read_to_string(&copilot_file).unwrap();
        assert!(exported.contains("generated by ax") && exported.contains("Private text."));
        // Never into the project's .github/agents.
        assert!(!dir.path().join(".github/agents").exists());

        let listed = ToolHandler::call_tool(&mut ax, "ax_agents", json!({}))
            .await
            .unwrap();
        let private = listed["private"].as_array().unwrap();
        assert_eq!(private.len(), 1);
        assert_eq!(private[0]["scope"], "private_user");
        assert_eq!(private[0]["shadows"], true);
        let project = listed["agents"].as_array().unwrap();
        assert_eq!(project[0]["shadowedBy"], "private_user");
        let one = ToolHandler::call_tool(
            &mut ax,
            "ax_agents",
            json!({"name":"vlk-rfr","scope":"private_user"}),
        )
        .await
        .unwrap();
        assert_eq!(one["body"].as_str().unwrap().trim(), "Private text.");

        // Edit, switch off (the copy goes), delete (backed up).
        let edit = json!({"action":"save","kind":"agent","scope":"private_user","item":{
            "frontmatter":{"name":"vlk-rfr","description":"Mine, edited."},"body":"Edited text."}});
        crate::policy_scope_grant::with(grant(), manage_tool(&mut ax, edit))
            .await
            .unwrap();
        assert!(std::fs::read_to_string(&copilot_file)
            .unwrap()
            .contains("Edited text."));
        let off = json!({"action":"set_enabled","kind":"agent","scope":"private_user","id":"vlk-rfr","enabled":false});
        crate::policy_scope_grant::with(grant(), manage_tool(&mut ax, off))
            .await
            .unwrap();
        assert!(!copilot_file.exists());
        let delete =
            json!({"action":"delete","kind":"agent","scope":"private_user","id":"vlk-rfr"});
        crate::policy_scope_grant::with(grant(), manage_tool(&mut ax, delete))
            .await
            .unwrap();
        assert!(!private_file.exists());
        assert!(home.path().join(".ax/backups/host-import").is_dir());
        let listed = ToolHandler::call_tool(&mut ax, "ax_agents", json!({}))
            .await
            .unwrap();
        assert!(listed["private"].as_array().unwrap().is_empty());
        // The project agent is untouched.
        assert_eq!(listed["agents"][0]["name"], "vlk-rfr");
    }

    /// T-011: the host's project skills and agents move into ax through
    /// ax_policy_manage, as `ax policy import --from-host` does; a personal
    /// import needs the grant.
    #[tokio::test]
    async fn policy_manage_imports_a_hosts_items() {
        let _env = crate::test_env::exclusive().await;
        let home = tempfile::tempdir().unwrap();
        let _home = crate::test_env::EnvVar::set("AX_HOME_DIR", home.path());
        let _db = crate::test_env::EnvVar::set("AX_GLOBAL_DB", home.path().join("global.db"));
        let _copilot = crate::test_env::EnvVar::set("COPILOT_HOME", home.path().join(".copilot"));
        let dir = tempfile::tempdir().unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        std::fs::create_dir_all(dir.path().join(".github/agents")).unwrap();
        std::fs::write(
            dir.path().join(".github/agents/triage.agent.md"),
            "---\nname: triage\ndescription: Triage issues.\n---\nYou triage.\n",
        )
        .unwrap();
        let dry = manage_tool(
            &mut ax,
            json!({"action":"import_host","host":"copilot","dryRun":true}),
        )
        .await
        .unwrap();
        assert_eq!(dry["imported"].as_array().unwrap().len(), 1, "{dry}");
        assert!(!dir.path().join(".agents/agents/triage.md").exists());
        manage_tool(&mut ax, json!({"action":"import_host","host":"copilot"}))
            .await
            .unwrap();
        assert!(dir.path().join(".agents/agents/triage.md").is_file());
        let copy =
            std::fs::read_to_string(dir.path().join(".github/agents/triage.agent.md")).unwrap();
        assert!(copy.contains("generated by ax"), "{copy}");
        let err = manage_tool(
            &mut ax,
            json!({"action":"import_host","host":"copilot","user":true}),
        )
        .await
        .unwrap_err();
        assert!(err.contains("global policy capability"), "{err}");
    }

    /// T-011: ax_policy_capture saves a skill and an agent in the scope they name.
    #[tokio::test]
    async fn policy_capture_saves_skills_and_agents() {
        let _env = crate::test_env::exclusive().await;
        let home = tempfile::tempdir().unwrap();
        let _home = crate::test_env::EnvVar::set("AX_HOME_DIR", home.path());
        let _db = crate::test_env::EnvVar::set("AX_GLOBAL_DB", home.path().join("global.db"));
        let _copilot = crate::test_env::EnvVar::set("COPILOT_HOME", home.path().join("no-copilot"));
        let dir = tempfile::tempdir().unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        let agent = ToolHandler::call_tool(
            &mut ax,
            "ax_policy_capture",
            json!({"action":"save","kind":"agent","agent":{
                "frontmatter":{"name":"my-helper","description":"Helps me.","scope":"private_user"},
                "body":"You help."}}),
        )
        .await
        .unwrap();
        assert_eq!(agent["scope"], "private_user");
        assert!(home
            .path()
            .join(".ax/private_policy/agents/my-helper.md")
            .is_file());
        let project_agent = ToolHandler::call_tool(
            &mut ax,
            "ax_policy_capture",
            json!({"action":"save","agent":{
                "frontmatter":{"name":"team-helper","description":"Helps the team."},
                "body":"You help the team."}}),
        )
        .await
        .unwrap();
        assert_eq!(project_agent["scope"], "project");
        let skill = ToolHandler::call_tool(
            &mut ax,
            "ax_policy_capture",
            json!({"action":"save","kind":"skill","skill":{
                "frontmatter":{"name":"release-notes","description":"Write release notes."},
                "body":"Steps."}}),
        )
        .await
        .unwrap();
        assert_eq!(skill["kind"], "skill");
        assert!(
            ToolHandler::call_tool(&mut ax, "ax_skill", json!({"name":"release-notes"}))
                .await
                .is_ok()
        );
        let err = ToolHandler::call_tool(
            &mut ax,
            "ax_policy_capture",
            json!({"action":"save","kind":"agent","agent":{
                "frontmatter":{"name":"x","description":"d","scope":"company"},"body":"b"}}),
        )
        .await
        .unwrap_err();
        assert!(err.contains("project or private_user"), "{err}");
    }

    /// docs/specs/admin-context-menus/SPEC.md A2 to A5: the scopes outside the
    /// project open for the holder of the global policy capability only.
    #[tokio::test]
    async fn policy_manage_changes_other_scopes_only_with_the_grant() {
        let _env = crate::test_env::exclusive().await;
        let home = tempfile::tempdir().unwrap();
        let _home = crate::test_env::EnvVar::set("AX_HOME_DIR", home.path());
        let _db = crate::test_env::EnvVar::set("AX_GLOBAL_DB", home.path().join("global.db"));
        let dir = tempfile::tempdir().unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        let grant = || {
            Some(crate::policy_scope_grant::Grant {
                label: "key:test".into(),
                member_id: None,
                client_id: None,
            })
        };
        let rule = |id: &str, scope: Option<&str>, body: &str| {
            let mut fm = json!({"id": id, "level": "INFO", "alwaysApply": true});
            if let Some(scope) = scope {
                fm["scope"] = json!(scope);
            }
            json!({"action":"save","kind":"rule","item":{"frontmatter":fm,"body":body}})
        };
        let skill = json!({"action":"save","kind":"skill","item":{
            "frontmatter":{"name":"wide-skill","description":"d","scope":"company"},"body":"Skill text."}});

        // Without the grant every other scope is refused, as before.
        for scope in ["company", "private_user", "workspace", "private_project"] {
            let err = manage_tool(&mut ax, rule("wide-rule", Some(scope), "x"))
                .await
                .unwrap_err();
            assert_eq!(err, "only project scope can be saved here", "{scope}");
        }

        // With it a private user rule and a company skill are written under the home of the machine.
        let saved = crate::policy_scope_grant::with(
            grant(),
            manage_tool(
                &mut ax,
                rule("wide-rule", Some("private_user"), "Say alder."),
            ),
        )
        .await
        .unwrap();
        assert_eq!(saved["item"]["frontmatter"]["scope"], "private_user");
        let rule_file = home.path().join(".ax/private_policy/rules/wide-rule.mdc");
        assert!(rule_file.is_file());
        let saved = crate::policy_scope_grant::with(grant(), manage_tool(&mut ax, skill))
            .await
            .unwrap();
        assert_eq!(saved["item"]["frontmatter"]["scope"], "company");
        assert!(home
            .path()
            .join(".ax/global_policy/skills/wide-skill")
            .exists());

        // An existing item keeps its scope; naming another one is refused.
        let saved = crate::policy_scope_grant::with(
            grant(),
            manage_tool(&mut ax, rule("wide-rule", None, "Say alder twice.")),
        )
        .await
        .unwrap();
        assert_eq!(saved["item"]["frontmatter"]["scope"], "private_user");
        assert!(std::fs::read_to_string(&rule_file)
            .unwrap()
            .contains("twice"));
        let err = crate::policy_scope_grant::with(
            grant(),
            manage_tool(&mut ax, rule("wide-rule", Some("company"), "x")),
        )
        .await
        .unwrap_err();
        assert!(err.contains("cannot be moved to company"), "{err}");
        for bad in [
            rule("wide-other", Some("nowhere"), "x"),
            json!({"action":"save","kind":"rule","item":{"frontmatter":{"id":"wide-other","level":"INFO","rootId":"team"},"body":"x"}}),
        ] {
            assert!(
                crate::policy_scope_grant::with(grant(), manage_tool(&mut ax, bad.clone()))
                    .await
                    .is_err(),
                "{bad}"
            );
        }

        // The caller without the grant cannot switch, overwrite or delete them.
        for args in [
            json!({"action":"set_enabled","kind":"rule","id":"wide-rule","enabled":false}),
            json!({"action":"delete","kind":"rule","id":"wide-rule"}),
            rule("wide-rule", None, "Overwritten."),
            json!({"action":"delete","kind":"skill","id":"wide-skill"}),
        ] {
            let err = manage_tool(&mut ax, args.clone()).await.unwrap_err();
            assert!(err.contains("only project scope"), "{args}: {err}");
        }
        assert!(std::fs::read_to_string(&rule_file)
            .unwrap()
            .contains("twice"));

        // The holder can.
        let off = crate::policy_scope_grant::with(
            grant(),
            manage_tool(
                &mut ax,
                json!({"action":"set_enabled","kind":"rule","id":"wide-rule","enabled":false}),
            ),
        )
        .await
        .unwrap();
        assert_eq!(off["item"]["frontmatter"]["enabled"], false);
        assert_eq!(off["item"]["frontmatter"]["scope"], "private_user");
        for (kind, id) in [("rule", "wide-rule"), ("skill", "wide-skill")] {
            crate::policy_scope_grant::with(
                grant(),
                manage_tool(&mut ax, json!({"action":"delete","kind":kind,"id":id})),
            )
            .await
            .unwrap();
        }
        assert!(!rule_file.exists());
        assert!(!home
            .path()
            .join(".ax/global_policy/skills/wide-skill/SKILL.md")
            .exists());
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
        // Reaches global.db through AX_GLOBAL_DB / AX_HOME_DIR, which other
        // tests change: read them only under the shared guard.
        let _env = crate::test_env::shared().await;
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

        let again = ToolHandler::call_tool(
            &mut ax,
            "ax_policy_manage",
            agent_save("Another description."),
        )
        .await
        .unwrap();
        assert_eq!(again["text"], "agent spec-validator updated");
        assert_eq!(
            std::fs::read_dir(dir.path().join(".agents/agents"))
                .unwrap()
                .count(),
            1
        );
        assert!(std::fs::read_to_string(&file)
            .unwrap()
            .contains("Another description."));

        let got = manage_tool(
            &mut ax,
            json!({"action":"get","kind":"agent","id":"spec-validator"}),
        )
        .await
        .unwrap();
        assert_eq!(got["item"]["frontmatter"]["color"], "blue");
        assert_eq!(
            got["item"]["frontmatter"]["description"],
            "Another description."
        );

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
            manage_tool(
                &mut ax,
                json!({"action":"get","kind":"agent","id":"spec-validator","rootId":"team"})
            )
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
            (
                "maxTurns",
                json!(0),
                "maxTurns must be a positive whole number",
            ),
            (
                "maxTurns",
                json!("many"),
                "maxTurns must be a positive whole number",
            ),
        ] {
            let mut bad = agent_save("d");
            bad["item"]["frontmatter"]["name"] = json!("refused");
            bad["item"]["frontmatter"][key] = value;
            assert_eq!(
                manage_tool(&mut ax, bad).await.unwrap_err(),
                message,
                "{key}"
            );
        }
        assert_eq!(
            std::fs::read_dir(dir.path().join(".agents/agents"))
                .unwrap()
                .count(),
            1
        );

        // A8: disabled, the file stays with enabled: false.
        let off = manage_tool(
            &mut ax,
            json!({"action":"set_enabled","kind":"agent","id":"spec-validator","enabled":false}),
        )
        .await
        .unwrap();
        assert_eq!(off["text"], "agent spec-validator disabled");
        assert_eq!(off["item"]["frontmatter"]["enabled"], false);
        assert!(std::fs::read_to_string(&file)
            .unwrap()
            .contains("enabled: false"));

        // A7: a name that does not exist.
        for args in [
            json!({"action":"get","kind":"agent","id":"nobody"}),
            json!({"action":"set_enabled","kind":"agent","id":"nobody","enabled":true}),
            json!({"action":"delete","kind":"agent","id":"nobody"}),
        ] {
            assert_eq!(
                manage_tool(&mut ax, args).await.unwrap_err(),
                "agent not found: nobody"
            );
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
        assert!(
            manage_tool(&mut ax, json!({"action":"import","kind":"rule","id":"x"}))
                .await
                .is_err()
        );
    }

    /// SPEC-1B A10, A11, C1, C4 to C6 through the tools.
    #[tokio::test]
    async fn ax_agents_lists_without_bodies_and_gets_one_with_its_body() {
        // Reaches global.db through AX_GLOBAL_DB / AX_HOME_DIR, which other
        // tests change: read them only under the shared guard.
        let _env = crate::test_env::shared().await;
        let dir = tempfile::tempdir().unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        let empty = ToolHandler::call_tool(&mut ax, "ax_agents", json!({}))
            .await
            .unwrap();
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
        assert!(dir
            .path()
            .join(".claude/agents/spec-validator.md")
            .is_file());

        let listed = ToolHandler::call_tool(&mut ax, "ax_agents", json!({}))
            .await
            .unwrap();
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
        assert!(conflict["text"]
            .as_str()
            .unwrap()
            .contains(".claude/agents/spec-validator.md"));
        let listed = ToolHandler::call_tool(&mut ax, "ax_agents", json!({}))
            .await
            .unwrap();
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
        assert!(dir
            .path()
            .join(".agents/agents/website-maintainer.md")
            .is_file());
        let listed = ToolHandler::call_tool(&mut ax, "ax_agents", json!({}))
            .await
            .unwrap();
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
    async fn ax_agents_finds_files_outside_policy_and_imports_them() {
        // Reaches global.db through AX_GLOBAL_DB / AX_HOME_DIR, which other
        // tests change: read them only under the shared guard.
        let _env = crate::test_env::shared().await;
        let dir = tempfile::tempdir().unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        std::fs::create_dir_all(dir.path().join(".claude/agents/team")).unwrap();
        std::fs::create_dir_all(dir.path().join(".cursor/agents")).unwrap();
        std::fs::write(
            dir.path().join(".claude/agents/team/Code_Reviewer.md"),
            "---\nname: Code Reviewer\ndescription: Reviews code.\n---\nYou review.\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join(".cursor/agents/helper.md"),
            "---\ndescription: Helps.\n---\nYou help.\n",
        )
        .unwrap();
        // The machine's own user folder may hold agents too: they are left out.
        let found_here = |listed: &Value| -> Vec<Value> {
            listed["found"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|f| f["source"] != "user")
                .cloned()
                .collect()
        };
        let listed = ToolHandler::call_tool(&mut ax, "ax_agents", json!({}))
            .await
            .unwrap();
        let found = found_here(&listed);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0]["path"], ".claude/agents/team/Code_Reviewer.md");
        assert_eq!(found[0]["name"], "code-reviewer");
        assert_eq!(found[0]["declaredName"], "Code Reviewer");
        assert_eq!(found[0]["state"], "new");
        assert_eq!(found[1]["sourceLabel"], "Cursor");
        assert!(listed["text"]
            .as_str()
            .unwrap()
            .contains("Found, not in policy: .cursor/agents/helper.md as helper"));

        let import = |source: &str, path: &str| json!({"action":"import","kind":"agent","source":source,"path":path});
        let imported = ToolHandler::call_tool(
            &mut ax,
            "ax_policy_manage",
            import("project", ".claude/agents/team/Code_Reviewer.md"),
        )
        .await
        .unwrap();
        assert_eq!(imported["id"], "code-reviewer");
        assert_eq!(imported["export"]["state"], "written");
        assert!(dir.path().join(".claude/agents/code-reviewer.md").is_file());
        assert!(!dir
            .path()
            .join(".claude/agents/team/Code_Reviewer.md")
            .exists());

        let helper = import("cursor", ".cursor/agents/helper.md");
        ToolHandler::call_tool(&mut ax, "ax_policy_manage", helper.clone())
            .await
            .unwrap();
        let listed = ToolHandler::call_tool(&mut ax, "ax_agents", json!({}))
            .await
            .unwrap();
        assert!(found_here(&listed).is_empty());
        assert_eq!(listed["agents"].as_array().unwrap().len(), 2);

        // A taken name is refused until the caller renames or replaces.
        let refused = ToolHandler::call_tool(&mut ax, "ax_policy_manage", helper.clone())
            .await
            .unwrap_err();
        assert!(refused.starts_with("exists: agent helper"), "{refused}");
        let mut renamed = helper.clone();
        renamed["name"] = json!("helper-2");
        let saved = ToolHandler::call_tool(&mut ax, "ax_policy_manage", renamed)
            .await
            .unwrap();
        assert_eq!(saved["id"], "helper-2");
        // A path the listing does not name is never read.
        for path in ["../outside.md", ".cursor/agents/../../.ax/x.md"] {
            assert!(
                ToolHandler::call_tool(&mut ax, "ax_policy_manage", import("cursor", path))
                    .await
                    .is_err()
            );
        }
    }

    #[tokio::test]
    async fn preflight_is_unchanged_by_agents() {
        // Reaches global.db through AX_GLOBAL_DB / AX_HOME_DIR, which other
        // tests change: read them only under the shared guard.
        let _env = crate::test_env::shared().await;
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
        let mut save =
            agent_save("Checks the implementation against the specification, marker-zq7.");
        save["item"]["body"] = json!("Agent body marker-zq8.");
        ToolHandler::call_tool(&mut ax, "ax_policy_manage", save)
            .await
            .unwrap();
        let after = ToolHandler::call_tool(&mut ax, "ax_preflight", prompt)
            .await
            .unwrap();
        assert_eq!(ids(&before, "rules", "id"), ids(&after, "rules", "id"));
        assert_eq!(
            ids(&before, "skills", "name"),
            ids(&after, "skills", "name")
        );
        let text = after.to_string();
        for marker in ["marker-zq7", "marker-zq8", "spec-validator"] {
            assert!(!text.contains(marker), "{marker} in {text}");
        }
    }

    #[tokio::test]
    async fn policy_lists_carry_resolved_groups_and_catalog() {
        // Reaches global.db through AX_GLOBAL_DB / AX_HOME_DIR, which other
        // tests change: read them only under the shared guard.
        let _env = crate::test_env::shared().await;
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

    #[tokio::test]
    async fn preflight_reports_its_stage_timings() {
        let dir = tempfile::tempdir().unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        let out = ToolHandler::call_tool(&mut ax, "ax_preflight", json!({ "prompt": "timings" }))
            .await
            .unwrap();
        let stages = out["timings"]["stages"]
            .as_object()
            .expect("timings.stages");
        for stage in [
            "policy_match",
            "memories",
            "index_stats",
            "source_context",
            "context_budget",
        ] {
            assert!(
                stages.contains_key(stage),
                "{stage} missing from {stages:?}"
            );
        }
        let total = out["timings"]["totalMs"].as_f64().unwrap();
        let sum: f64 = stages.values().filter_map(Value::as_f64).sum();
        // Each stage is rounded to 0.1 ms; the stages cover the whole call.
        assert!(
            (total - sum).abs() <= 0.1 * stages.len() as f64 + 1.0,
            "{total} vs {sum}"
        );
        let snap = crate::perf::snapshot();
        assert!(
            snap["latency"]["preflight.total"]["count"]
                .as_u64()
                .unwrap()
                >= 1
        );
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
        assert!(empty.unwrap_err().contains("period"));
        // Agents and models ask with `period`; it means the same as `since`.
        let today =
            ToolHandler::call_tool(&mut ax, "ax_history", json!({ "period": "today" })).await;
        assert!(today.is_ok(), "{today:?}");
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
            .map(|a| {
                a.iter()
                    .filter_map(|r| r["id"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    }

    #[tokio::test]
    async fn seeding_switches_bundled_items_in_and_out_of_context() {
        let dir = tempfile::tempdir().unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        let list = ToolHandler::call_tool(&mut ax, "ax_seeding", json!({}))
            .await
            .unwrap();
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
        assert!(
            !dir.path().join(".agents/skills/startup").exists(),
            "plan writes nothing"
        );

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
        assert!(
            startup.get("core").is_none(),
            "the real skill is served: {startup}"
        );
        let rules = ToolHandler::call_tool(&mut ax, "ax_rules", json!({}))
            .await
            .unwrap();
        assert!(
            rule_ids(&rules).iter().any(|id| id == "utf8-no-bom"),
            "{rules}"
        );

        ToolHandler::call_tool(
            &mut ax,
            "ax_seeding",
            json!({"action": "apply", "disable": ["skill:startup", "rule:utf8-no-bom"]}),
        )
        .await
        .unwrap();
        let rules = ToolHandler::call_tool(&mut ax, "ax_rules", json!({}))
            .await
            .unwrap();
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
        assert!(
            ToolHandler::call_tool(&mut ax, "ax_seeding", json!({"action": "nope"}))
                .await
                .is_err()
        );
        assert!(ToolHandler::call_tool(
            &mut ax,
            "ax_seeding",
            json!({"action": "apply", "enable": ["rule:not-bundled"]})
        )
        .await
        .is_err());
    }
}

#[cfg(test)]
mod history_default_project_tests {
    use super::*;

    #[tokio::test]
    async fn the_default_project_and_the_coverage_are_read_and_set_through_ax_history() {
        let _env = crate::test_env::exclusive().await;
        let home = crate::test_env::process_home();
        let project = home.join("notes");
        std::fs::create_dir_all(project.join(".ax")).unwrap();
        // Off until set: chats without a project are parked.
        let shown = history_default_project(&json!({})).unwrap();
        assert!(shown["defaultProject"].is_null(), "{shown}");
        // A folder that is no ax project is refused.
        let plain = home.join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        assert!(history_default_project(&json!({ "path": plain.display().to_string() })).is_err());
        let set =
            history_default_project(&json!({ "path": project.display().to_string() })).unwrap();
        let expected = project.canonicalize().unwrap().display().to_string();
        assert_eq!(set["defaultProject"], json!(expected), "{set}");
        assert_eq!(set["changed"], json!(true));
        let coverage = history_coverage().await.unwrap();
        assert!(
            coverage["vendors"]
                .as_array()
                .is_some_and(|v| !v.is_empty()),
            "{coverage}"
        );
        assert_eq!(coverage["defaultProject"], json!(expected));
        assert!(coverage["warning"].is_null());
        let cleared = history_default_project(&json!({ "clear": true })).unwrap();
        assert!(cleared["defaultProject"].is_null(), "{cleared}");
        let options = chat_import_options(Some("all"), true, None, None, 0).unwrap();
        assert_eq!(options.default_project, None);
    }
}

#[cfg(test)]
mod earlier_work_gate_tests {
    use super::earlier_work_wanted;

    #[test]
    fn earlier_work_only_when_the_prompt_names_the_topic_or_the_past() {
        assert!(!earlier_work_wanted("wat doet prompt_code.rs", "admin-ui"));
        assert!(earlier_work_wanted(
            "de admin ui knoppen zijn te klein",
            "admin-ui"
        ));
        assert!(earlier_work_wanted(
            "ga verder met de usage pagina",
            "admin-ui"
        ));
        assert!(!earlier_work_wanted("maak de knoppen groter", "admin-ui"));
    }
}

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

/// The ADR-002 error taxonomy, for the CLI exit path and the REST status.
pub use ax_remote_client::capability::ErrorCode;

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

    /// The argument keys a tool's input schema declares at the top level,
    /// from the full catalog (the `AX_MCP_TOOLS` discovery filter does not
    /// apply). `None` for a tool the catalog does not describe.
    pub fn declared_arguments(name: &str) -> Option<Vec<String>> {
        crate::tool_schemas::catalog()
            .iter()
            .find(|tool| tool["name"] == name)
            .map(schema_keys)
    }

    /// The tools whose input schema declares `key` at the top level, in
    /// catalog order.
    pub fn tools_declaring(key: &str) -> Vec<String> {
        crate::tool_schemas::catalog()
            .iter()
            .filter(|tool| schema_keys(tool).iter().any(|k| k == key))
            .filter_map(|tool| tool["name"].as_str().map(str::to_owned))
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
            "ax_learned_memory" => learned_memory_tool(ax, params).await,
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
            "ax_capabilities" => crate::capabilities::tool(ax.project_root(), &params),
            "ax_budget" => budget_tool(ax, params).await,
            "ax_offline" => crate::offline_tool::offline_tool(ax, params).await,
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
            "ax_insights" => insights(ax, params).await,
            "ax_graph" => crate::graph_view::tool(ax, params).await,
            "ax_report" => report(ax, params).await,
            "ax_neural_model" => crate::model_tool::handle(&params).await,
            "ax_answer" => answer_tool(ax, params).await,
            name if name.starts_with("ax_neural_") => {
                ax_neural::dispatch::handle(ax.project_root(), name, &params, Some(ax.db_pool()))
                    .await
            }
            #[cfg(feature = "intelligence")]
            "ax_intelligence" => intelligence_tool(ax, params).await,
            _ => Err(format!("unknown tool: {}", name)),
        }
    }
}

/// Key of the ADR-002 error data in a failed tool result:
/// `{"error": "<text>", "errorData": {"code": "<taxonomy code>"}}`. The
/// `error` text stays what it was; the data is added only when the cause is
/// known ([`error_code_for`]).
pub const ERROR_DATA_KEY: &str = "errorData";

/// Error texts of a policy refusal (ADR-002 `prohibited`).
const PROHIBITED_ERRORS: &[&str] = &["source cannot be set here"];

/// Error text of an operation id that an earlier, different write used.
const OPERATION_REUSED: &str = "was already used by";

/// The ADR-002 code of a failed call to `tool` with error text `message`,
/// when the cause is known: an unknown tool or a deferred `ax_learned_memory`
/// operation is `unsupported`, a switched-off
/// feature `disabled`, a policy refusal `prohibited`, a reused operation id
/// `conflict` and bad arguments `invalid`. `ax_intelligence` failures carry
/// their own code, mapped through [`ErrorCode::from_intelligence_code`].
/// `None` otherwise: the caller then reports a generic failure (CLI exit 1).
pub fn error_code_for(tool: &str, message: &str) -> Option<ErrorCode> {
    let message = message.trim();
    let message = message.strip_prefix("Error: ").unwrap_or(message);
    if message.starts_with("unknown tool: ") {
        return Some(ErrorCode::Unsupported);
    }
    if tool == "ax_intelligence" {
        let parsed: Option<Value> = serde_json::from_str(message).ok();
        if let Some(code) = parsed
            .as_ref()
            .and_then(|value| value.pointer("/error/code"))
            .and_then(Value::as_str)
        {
            return ErrorCode::from_intelligence_code(code);
        }
    }
    if tool == "ax_learned_memory" {
        // An operation that is not built (P12 decision 3: deferred, or
        // unsupported such as `doctor`) reads `unsupported: <message>`.
        if let Some(text) = message.strip_prefix("unsupported: ") {
            if ax_remote_client::capability::deferred::is_refused_message(text) {
                return Some(ax_remote_client::capability::deferred::DEFERRED_ERROR);
            }
        }
        // `KnowledgeError` reads `<code>: <message>`.
        if let Some(code) = message
            .split_once(": ")
            .and_then(|(code, _)| ErrorCode::from_knowledge_code(code))
        {
            return Some(code);
        }
    }
    let first = message.lines().next().unwrap_or("");
    if first.contains(" is disabled") {
        return Some(ErrorCode::Disabled);
    }
    if PROHIBITED_ERRORS.iter().any(|text| first.starts_with(text)) {
        return Some(ErrorCode::Prohibited);
    }
    if first.contains(OPERATION_REUSED) {
        return Some(ErrorCode::Conflict);
    }
    if is_argument_error(first) {
        return Some(ErrorCode::Invalid);
    }
    None
}

/// The error texts of rejected arguments, from the tools and from
/// `request_context::validate`.
fn is_argument_error(first: &str) -> bool {
    first.ends_with(" required")
        || first.contains(" required for ")
        || first.contains(" is required")
        || first.contains(" are required")
        || first.contains(" must be ")
        || first.contains(" must contain ")
        || first.starts_with("invalid ")
        || first.starts_with("unknown action")
        || first.contains("does not identify an initialized project")
        || first.contains("differs from this MCP server's project")
}

/// The result value of a failed call: `{"error": message}` as before, plus
/// [`ERROR_DATA_KEY`] when the cause is known. For the transports that turn a
/// tool error into an `isError` reply.
pub fn error_value(tool: &str, message: &str) -> Value {
    let mut value = json!({ "error": message });
    if let Some(code) = error_code_for(tool, message) {
        value[ERROR_DATA_KEY] = code.mcp_error_data();
    }
    value
}

/// The ADR-002 code of an `isError` reply to `tools/call` of `tool`: its
/// error data when it carries one, else the code of its error text
/// (`structuredContent.error`, or the `content` text when a client gets no
/// structured content). `None` for a successful reply or an unknown cause.
pub fn reply_error_code(tool: &str, reply: &Value) -> Option<ErrorCode> {
    if reply.get("isError").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let structured = reply.get("structuredContent");
    if let Some(code) = structured
        .and_then(|s| s.get(ERROR_DATA_KEY))
        .and_then(|data| data.get("code"))
        .and_then(Value::as_str)
    {
        return ErrorCode::parse(code);
    }
    let message = structured
        .and_then(|s| s.get("error"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| {
            reply
                .get("content")
                .and_then(Value::as_array)
                .and_then(|parts| parts.first())
                .and_then(|part| part.get("text"))
                .and_then(Value::as_str)
                .map(str::to_owned)
        })?;
    error_code_for(tool, &message)
}

/// The operation id of a write (`operationId`, or `operation_id`).
fn operation_id(params: &Value) -> Option<&str> {
    params
        .get("operationId")
        .or_else(|| params.get("operation_id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn invalid_operation_id(operation_id: &str) -> String {
    format!(
        "invalid operation id {operation_id:?}: use letters, digits, '.', '_' or '-', at most 128"
    )
}

/// One row of the operation ledger (`offline_applied`), which records both
/// imported offline events and online writes made with an operation id.
struct LedgerEntry {
    event_type: String,
    content_hash: String,
    ids: std::collections::BTreeMap<String, String>,
    applied_at: i64,
}

async fn ledger_entry(
    pool: &sqlx::SqlitePool,
    operation_id: &str,
) -> Result<Option<LedgerEntry>, String> {
    let row: Option<(String, String, String, i64)> = sqlx::query_as(
        "SELECT event_type, content_hash, canonical_ids, applied_at FROM offline_applied WHERE event_id = ?",
    )
    .bind(operation_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(
        row.map(|(event_type, content_hash, ids, applied_at)| LedgerEntry {
            event_type,
            content_hash,
            ids: serde_json::from_str(&ids).unwrap_or_default(),
            applied_at,
        }),
    )
}

/// Record an online write under its operation id, as `remember_operation`
/// does for `ax_remember`: a retry then replays it, and an offline copy with
/// this event id is recognised as already imported (`ONLINE_CONTENT_HASH`).
async fn record_operation(
    pool: &sqlx::SqlitePool,
    operation_id: &str,
    tool: &str,
    ids: &std::collections::BTreeMap<String, String>,
) -> Result<(), String> {
    let project = ax_memory::offline::project_identity(pool)
        .await
        .map_err(|e| e.to_string())?;
    let ids = serde_json::to_string(ids).unwrap_or_else(|_| "{}".into());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    sqlx::query(
        "INSERT OR IGNORE INTO offline_applied (event_id, content_hash, event_type, project_id, canonical_ids, applied_at)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(operation_id)
    .bind(ax_offline::ONLINE_CONTENT_HASH)
    .bind(tool)
    .bind(&project)
    .bind(&ids)
    .bind(now)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Write tools that take an `operationId` through the operation ledger, with
/// the result keys recorded as the ids the write produced. `ax_remember`
/// keeps its own path (`remember_operation`). Left out on purpose:
/// `ax_spec_create` and `ax_spec_link` (a repeat already returns the first
/// result), `ax_policy_capture` save (an upsert by rule id), `ax_session`
/// add/update (add merges, update replaces; the notes live in the usage
/// database, not in the project's ledger) and `end`/`resume` (a repeat
/// reports `changed: false`), and `ax_durable` (a transcript log, not a
/// project write).
pub const OPERATION_TOOLS: &[(&str, &[&str])] = &[
    ("ax_spec_plan", &["planId", "planVersion"]),
    ("ax_spec_revise", &["planId", "planVersion"]),
    ("ax_spec_amend", &["specId", "specVersion"]),
];

/// Run a write that returns `{"ok": ...}` once per operation id. Without an
/// id it runs as before. With one, a recorded id replays the first result
/// (`replayed: true`) and nothing is written. A write that succeeds records
/// its ids; when that record fails, the write stands and the reply says so,
/// because a retry would not be safe to treat as new.
///
/// Not one transaction: a crash between the write and its record leaves the
/// write unrecorded. The spec writes refuse a repeat themselves (a taken plan
/// id, a stale `basedOn`), so a retry then fails instead of duplicating.
async fn ledgered<'a, F, Fut>(
    pool: &'a sqlx::SqlitePool,
    tool: &str,
    mut params: Value,
    run: F,
) -> Result<Value, String>
where
    F: FnOnce(&'a sqlx::SqlitePool, Value) -> Fut,
    Fut: std::future::Future<Output = Value>,
{
    let Some(operation) = operation_id(&params).map(str::to_owned) else {
        return Ok(run(pool, params).await);
    };
    if !ax_offline::ids::is_valid_event_id(&operation) {
        return Err(invalid_operation_id(&operation));
    }
    if let Some(entry) = ledger_entry(pool, &operation).await? {
        if entry.event_type != tool {
            return Err(format!(
                "operation id {operation} {OPERATION_REUSED} {}; use a new id for a different write",
                entry.event_type
            ));
        }
        let mut reply = json!({
            "ok": true,
            "operationId": operation,
            "replayed": true,
            "instruction": "This operation id was already applied; nothing new was written.",
        });
        // The ledger keeps ids as text; versions are numbers in the reply.
        for (key, value) in entry.ids {
            let number = key
                .ends_with("Version")
                .then(|| value.parse::<i64>().ok())
                .flatten();
            reply[key] = number.map(Value::from).unwrap_or(Value::String(value));
        }
        return Ok(reply);
    }
    if let Some(map) = params.as_object_mut() {
        map.remove("operationId");
        map.remove("operation_id");
    }
    let mut result = run(pool, params).await;
    if result.get("ok").and_then(Value::as_bool) != Some(true) {
        return Ok(result);
    }
    let keys = OPERATION_TOOLS
        .iter()
        .find(|(name, _)| *name == tool)
        .map(|(_, keys)| *keys)
        .unwrap_or(&[]);
    let ids: std::collections::BTreeMap<String, String> = keys
        .iter()
        .filter_map(|key| {
            let value = result.get(*key)?;
            let text = value
                .as_str()
                .map(str::to_owned)
                .or_else(|| value.as_i64().map(|n| n.to_string()))?;
            Some((key.to_string(), text))
        })
        .collect();
    result["operationId"] = json!(operation);
    if let Err(error) = record_operation(pool, &operation, tool, &ids).await {
        result["operationWarning"] = json!(format!(
            "The write succeeded but its operation id was not recorded ({error}); do not retry it."
        ));
    }
    Ok(result)
}

/// The authoritative status of a write by its operation id, for
/// reconciliation before a retry (`ax_remember action=status`,
/// `ax offline status --operation`):
/// - `committed`: applied, online or from the offline spool, with its ids;
///   only a ledger row (`offline_applied`) says so;
/// - `id_taken`: no ledger row, but a memory has this id: not this
///   operation's write, and not retryable under this id;
/// - `pending`: an offline copy waits in the spool and is not committed;
/// - `conflict` / `rejected`: an offline copy was set aside with a reason;
/// - another receipt status (`deferred`, `unauthorized`, ...): decided
///   without being applied;
/// - `unknown`: nothing with this id, so the write did not take effect and a
///   retry with the same id is safe.
pub async fn operation_status(
    root: &Path,
    pool: &sqlx::SqlitePool,
    operation_id: &str,
) -> Result<Value, String> {
    let operation = operation_id.trim();
    if !ax_offline::ids::is_valid_event_id(operation) {
        return Err(invalid_operation_id(operation));
    }
    if let Some(entry) = ledger_entry(pool, operation).await? {
        let via = if entry.content_hash == ax_offline::ONLINE_CONTENT_HASH {
            "online"
        } else {
            "offline"
        };
        return Ok(operation_reply(
            operation,
            "committed",
            json!({
                "via": via,
                "eventType": entry.event_type,
                "ids": entry.ids,
                "appliedAt": entry.applied_at,
            }),
        ));
    }
    // Only a ledger row says committed (P04-R05-F08): `remember_operation`
    // writes its memory and its ledger row in one transaction. A memory
    // that merely has this id was not written by this operation (a memory
    // id passed as an operation id, or a memory from before operation
    // ids): not committed, and a retry under this id would only find that
    // memory, so the caller must use a new operation id.
    if ax_memory::store::get(pool, operation)
        .await
        .map_err(|e| e.to_string())?
        .is_some()
    {
        let mut reply = operation_reply(operation, "id_taken", json!({ "memoryWithThisId": true }));
        reply["text"] = json!(format!(
            "Operation {operation}: id_taken. No operation was recorded under this id, but a memory has it: \
             this is not the id of a write of yours. Do not retry under it; write again with a new operation id."
        ));
        return Ok(reply);
    }
    let limits = ax_offline::config::load(root).config.limits();
    if let Ok(spool) = ax_offline::Spool::open(root, limits) {
        use ax_offline::SpoolDir;
        for (dir, status) in [
            (SpoolDir::Pending, "pending"),
            (SpoolDir::Processing, "pending"),
            (SpoolDir::Conflicts, "conflict"),
            (SpoolDir::Rejected, "rejected"),
        ] {
            if spool.dir(dir).join(format!("{operation}.json")).is_file() {
                let reason = spool
                    .reason(operation, dir)
                    .map(|(code, detail)| json!({ "code": code, "detail": detail }));
                return Ok(operation_reply(
                    operation,
                    status,
                    json!({ "via": "offline", "folder": dir.name(), "reason": reason }),
                ));
            }
        }
        if let Ok(Some(receipt)) = spool.receipt(operation) {
            let status = serde_json::to_value(receipt.status)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_else(|| "unknown".into());
            let committed = receipt.status.permits_cleanup();
            return Ok(operation_reply(
                operation,
                if committed {
                    "committed"
                } else {
                    status.as_str()
                },
                json!({
                    "via": "offline",
                    "receipt": status,
                    "ids": receipt.canonical_ids,
                    "reason": receipt.reason,
                }),
            ));
        }
    }
    Ok(operation_reply(operation, "unknown", json!({})))
}

fn operation_reply(operation: &str, status: &str, extra: Value) -> Value {
    let advice = match status {
        "committed" => "It took effect: do not retry it.",
        "pending" => "It waits offline and is not committed yet: do not retry it; the next sync imports it.",
        "unknown" => "Nothing was written under this id: a retry with the same id is safe.",
        _ => "It was set aside without being applied: inspect it with `ax offline inspect` before anything else.",
    };
    let mut reply = json!({
        "ok": true,
        "operationId": operation,
        "status": status,
        "committed": status == "committed",
        "text": format!("Operation {operation}: {status}. {advice}"),
    });
    if let (Some(out), Some(extra)) = (reply.as_object_mut(), extra.as_object()) {
        for (key, value) in extra {
            if !value.is_null() {
                out.insert(key.clone(), value.clone());
            }
        }
    }
    reply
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
async fn logs_quality(project: &str, quality: &Value) -> Result<Value, String> {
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
    if ax.policy_exists() {
        let policy = ax.policy_status().await.map_err(|e| e.to_string())?;
        out["policy"] = serde_json::to_value(policy).unwrap_or(Value::Null);
    }
    // The transports section (P04-C01-F05), compact: the effective order,
    // the forbidden transports and what was noticed reading the files. File
    // paths are shown as `~/.ax/config.json` and the project file's name, so
    // a remote caller learns no server path. A text line is added only when
    // a transport is forbidden or a file needs attention.
    let loaded = ax_offline::config::load_transports(ax.project_root());
    let order = effective_transport_order(&loaded.config);
    let forbidden = loaded.config.forbidden();
    let warnings = transport_warnings_shown(ax.project_root(), &loaded.warnings);
    if !forbidden.is_empty() || !warnings.is_empty() {
        let mut line = format!(
            "\nTransports: {}; forbidden: {}",
            transport_list(&order, " > "),
            transport_list(&forbidden, ", ")
        );
        for warning in &warnings {
            line.push_str(&format!("\n  warning: {warning}"));
        }
        let text = out["text"].as_str().unwrap_or("").trim_end().to_string();
        out["text"] = Value::String(format!("{text}{line}\n"));
    }
    out["transports"] = json!({
        "order": order.iter().map(|t| t.as_str()).collect::<Vec<_>>(),
        "forbidden": forbidden.iter().map(|t| t.as_str()).collect::<Vec<_>>(),
        "warnings": warnings,
    });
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
    let input = MatchInput {
        prompt: prompt.clone(),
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
    // never break preflight — memories are additive context. With
    // `memoryProviders.enabled` the ranking runs through the memory
    // providers (P12.E); off, this is `recall_for_prompt_near` alone.
    let router = memory_router(ax, &params);
    let (mut memories, memory_providers) = match ax_memory::provider::route_prompt_memories(
        router.as_ref(),
        ax.db_pool(),
        &prompt,
        &files,
        3,
    )
    .await
    {
        Ok(routed) => (routed.value, routed.providers),
        Err(_) => (Vec::new(), None),
    };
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
        crate::preflight_gate::load_feedback(ax.project_root())
    } else {
        Default::default()
    };
    let mut gate = crate::preflight_gate::Gate::new(&prompt, &files, feedback, gate_on);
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
    gate.count("policy_refs", refs.len(), false);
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
    let checkout = crate::checkout_note::note_for(ax.project_root())
        .await
        .map(|line| format!("{line}\n\n"))
        .unwrap_or_default();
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

    let loaded_transports = ax_offline::config::load_transports(ax.project_root());
    let transports = &loaded_transports.config;
    let transports_line = transports_preflight_notice(ax.project_root(), &loaded_transports);
    if let Some(line) = &transports_line {
        if !inject.is_empty() {
            inject.push('\n');
        }
        inject.push_str(line);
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
        let min = if gate.change { 0.3 } else { 0.6 };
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
            session_delivered.as_ref(),
            &mut delivered,
            &mut inject,
        )
        .await;
        stages.lap("earlier_work");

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
    #[cfg(feature = "intelligence")]
    let intelligence_note =
        crate::intelligence_hook::apply(ax.project_root(), &prompt, &mut blocks);
    #[cfg(feature = "intelligence")]
    stages.lap("intelligence");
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
    #[cfg(feature = "intelligence")]
    if let (Some(note), Some(object)) = (intelligence_note, out.as_object_mut()) {
        object.insert("intelligence".to_string(), note);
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
    // Additive, and only while provider routing is on (P12.E).
    if let Some(providers) = memory_providers {
        out["providers"] = json!(providers);
    }
    if transports_line.is_some() {
        out["transports"] = json!({
            "order": effective_transport_order(transports)
                .iter()
                .map(|t| t.as_str())
                .collect::<Vec<_>>(),
            "forbidden": transports
                .forbidden()
                .iter()
                .map(|t| t.as_str())
                .collect::<Vec<_>>(),
        });
        if !loaded_transports.warnings.is_empty() {
            out["transports"]["warnings"] = json!(transport_warnings_shown(
                ax.project_root(),
                &loaded_transports.warnings
            ));
        }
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
fn asks_about_rules(prompt: &str) -> bool {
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

/// The pull requests merged in the period, from the commits of every folder worked in.
async fn merged_pull_requests(since: i64, until: i64) -> Option<String> {
    let json = ax_usage::work_overview::overview_text(None, since, until, 300, true)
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
/// hook sends it too, for an agent that skips preflight.
pub async fn period_answer(ax: &Ax, spoken: &str, now: i64) -> Option<String> {
    if let Some(((since, until), rest)) = ax_memory::period_in_question(spoken, now) {
        if asks_merged_pull_requests(&rest) {
            if let Some(list) = merged_pull_requests(since, until).await {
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
        if ax_memory::is_period_only(&rest) {
            if let Ok(text) =
                ax_usage::work_overview::overview_text(None, since, until, 300, false).await
            {
                let mut text: String = text.chars().take(OVERVIEW_CHARS).collect();
                if text.chars().count() == OVERVIEW_CHARS {
                    // Whole lines only; ax_history has the rest.
                    if let Some(end) = text.rfind('\n') {
                        text.truncate(end);
                    }
                    text.push_str("\n…");
                }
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
    if let Some(period) = period_answer(ax, &spoken, now).await {
        return (Some(period), blocks);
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
                let mut line = format!(
                    "- {} \"{}\"",
                    ax_memory::format_when(turn.at_ms),
                    turn.request
                );
                if let Some(answer) = &turn.answer {
                    line.push_str(&format!(" → {answer}"));
                }
                if let Some(dir) = &chat.source_dir {
                    line.push_str(&format!(" (in {dir})"));
                }
                lines.push(line);
            }
        }
        if !lines.is_empty() {
            blocks.push(ax_usage::ContextBlock {
                id: "history:recent".into(),
                class: ax_usage::ContextClass::Optional,
                text: format!(
                    "<ax_recent_work>Latest requests in this project's other chats (last two days):\n{}</ax_recent_work>",
                    lines.join("\n")
                ),
            });
        }
    }
    (None, blocks)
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
    let turn_block = ax_memory::format_turn_history_block(&turns, 1_200);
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

/// The top-level property names of a tool definition's input schema.
fn schema_keys(tool: &Value) -> Vec<String> {
    tool["inputSchema"]["properties"]
        .as_object()
        .map(|props| props.keys().cloned().collect())
        .unwrap_or_default()
}

/// The permitted transports of a `transports` configuration, most preferred
/// first.
pub fn effective_transport_order(
    config: &ax_offline::TransportConfig,
) -> Vec<ax_offline::Transport> {
    config
        .order
        .iter()
        .copied()
        .filter(|t| config.allows(*t))
        .collect()
}

/// Transport names joined for a report (`mcp > cli > offline`), or `none`.
pub fn transport_list(list: &[ax_offline::Transport], separator: &str) -> String {
    if list.is_empty() {
        return "none".to_string();
    }
    list.iter()
        .map(|t| t.as_str())
        .collect::<Vec<_>>()
        .join(separator)
}

/// The preflight line for a `transports` configuration that forbids a
/// transport or changes the order (OD-15): the effective order and the
/// forbidden transports. `None` when the defaults apply, so preflight stays
/// compact.
pub fn transports_notice(config: &ax_offline::TransportConfig) -> Option<String> {
    transports_rule(config).map(|rule| format!("<ax_transports>{rule}</ax_transports>"))
}

/// The text of [`transports_notice`] without its tags.
fn transports_rule(config: &ax_offline::TransportConfig) -> Option<String> {
    let order = effective_transport_order(config);
    let forbidden = config.forbidden();
    if forbidden.is_empty() && order.as_slice() == ax_offline::Transport::PRIORITY.as_slice() {
        return None;
    }
    Some(format!(
        "ax configuration: transport order {}; forbidden: {}. Never use a forbidden transport, not even as a fallback.",
        transport_list(&order, " > "),
        transport_list(&forbidden, ", ")
    ))
}

/// Warnings of the transports configuration preflight names at most.
const PREFLIGHT_TRANSPORT_WARNINGS: usize = 2;

/// Transports warnings of the project at `project_root` as `ax_status` and
/// preflight show them: the project file by its name and the machine file as
/// `~/.ax/config.json`, so a remote caller learns no server path.
pub fn transport_warnings_shown(project_root: &Path, warnings: &[String]) -> Vec<String> {
    let project_file = ax_offline::config::project_config_path(project_root);
    let project_name = project_file
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "ax.json".into());
    let machine_file = ax_offline::config::user_config_path();
    warnings
        .iter()
        .map(|warning| {
            let mut shown = warning.replace(&project_file.display().to_string(), &project_name);
            if let Some(machine) = &machine_file {
                shown = shown.replace(&machine.display().to_string(), "~/.ax/config.json");
            }
            shown
        })
        .collect()
}

/// The preflight `<ax_transports>` block: [`transports_notice`] plus the
/// warnings found while reading the configuration, such as a project
/// `ax.json` that is not valid JSON, which forbids every transport except
/// the CLI until it is fixed (OD-18). `None` when the defaults apply and
/// nothing was noticed, so preflight stays compact.
pub fn transports_preflight_notice(
    project_root: &Path,
    loaded: &ax_offline::LoadedTransports,
) -> Option<String> {
    let mut parts: Vec<String> = transports_rule(&loaded.config).into_iter().collect();
    if !loaded.warnings.is_empty() {
        let shown = transport_warnings_shown(project_root, &loaded.warnings);
        let more = match shown.len().saturating_sub(PREFLIGHT_TRANSPORT_WARNINGS) {
            0 => String::new(),
            n => format!(" (+{n} more)"),
        };
        parts.push(format!(
            "Configuration warning: {}{more}. See ax_status.",
            shown[..shown.len().min(PREFLIGHT_TRANSPORT_WARNINGS)].join(" | ")
        ));
    }
    (!parts.is_empty()).then(|| format!("<ax_transports>{}</ax_transports>", parts.join(" ")))
}

/// Private args key: the chat the server resolved for this call.
pub(crate) const CHAT_ARG: &str = "__axChat";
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
        tracing::warn!("session registry: {id} not registered ({error})");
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
    session_delivered: Option<&std::collections::HashMap<String, u64>>,
    delivered: &mut Vec<(String, u64)>,
    inject: &mut String,
) {
    let root = ax.project_root().to_path_buf();
    let text = prompt.to_string();
    let work = tokio::task::spawn_blocking(move || ax_memory::intel::earlier_work(&root, &text, 4))
        .await
        .ok()
        .flatten();
    let Some(work) = work else {
        return;
    };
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
    ledgered(
        ax.db_pool(),
        "ax_spec_plan",
        params,
        ax_usage::alternative_plan_from_json,
    )
    .await
}

async fn spec_amend(ax: &mut Ax, params: Value) -> Result<Value, String> {
    ledgered(
        ax.db_pool(),
        "ax_spec_amend",
        params,
        ax_usage::revise_spec_from_json,
    )
    .await
}

async fn spec_revise(ax: &mut Ax, params: Value) -> Result<Value, String> {
    ledgered(
        ax.db_pool(),
        "ax_spec_revise",
        params,
        ax_usage::revise_plan_from_json,
    )
    .await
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

/// The `replyCachesCleared.error` a remote caller gets when the reply caches
/// could not be cleared (P14-R10-F07). The local error can name the usage
/// database path under the server's home directory, so it stays in the
/// server's own log.
const REPLY_CACHES_NOT_CLEARED: &str = "the reply caches could not be cleared";

/// After a memory purge, drop this project's cached replies: a cached reply may
/// quote the purged memory, and both cache tables are replicated (P14 decision
/// 11). The purge already happened, so a failure here is reported in the
/// answer, not returned as an error. Call-log previews and verbose logs keep
/// their own retention.
async fn clear_reply_caches_after_purge(root: &std::path::Path) -> Value {
    match ax_usage::clear_project_reply_caches(root).await {
        Ok(cleared) => json!({
            "contextRows": cleared.context_rows,
            "reuseRows": cleared.reuse_rows,
        }),
        Err(error) => reply_caches_error(&error, crate::offline_tool::is_remote_call()),
    }
}

/// The `replyCachesCleared` answer for a failed clear: the detail for a
/// local caller, a fixed text for a remote one (the detail is logged on the
/// server instead, P14-R10-F07).
fn reply_caches_error(detail: &str, remote: bool) -> Value {
    if remote {
        tracing::warn!("the reply caches were not cleared after a purge: {detail}");
        json!({ "error": REPLY_CACHES_NOT_CLEARED })
    } else {
        json!({ "error": detail })
    }
}

async fn remember(ax: &mut Ax, params: Value) -> Result<Value, String> {
    if params.get("action").and_then(Value::as_str) == Some("status") {
        let operation = operation_id(&params).ok_or("operationId required for action=status")?;
        return operation_status(ax.project_root(), ax.db_pool(), operation).await;
    }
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
        if purged {
            let caches = clear_reply_caches_after_purge(ax.project_root()).await;
            return Ok(json!({
                "ok": true,
                "id": id,
                "purged": true,
                "replyCachesCleared": caches,
            }));
        }
        return Ok(json!({ "ok": purged, "id": id, "purged": purged }));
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
    let operation = operation_id(&params);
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

/// Private args key: the project id the remote host configured for the
/// project it serves (owner decision OD-30 answer 3). Server-owned:
/// `request_context::public_args` strips every `__ax` key a caller sends.
/// Without it the project is known by its canonical local root.
pub(crate) const HOST_PROJECT_ID_ARG: &str = "__axHostProjectId";

/// Memory provider routing for this project, or `None` while
/// `memoryProviders.enabled` is off (the default).
fn memory_router(ax: &Ax, params: &Value) -> Option<ax_memory::provider::Router> {
    ax_memory::provider::Router::load(
        ax.project_root(),
        params.get(HOST_PROJECT_ID_ARG).and_then(Value::as_str),
    )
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
    // With `memoryProviders.enabled` a free-text recall at hot depth runs
    // through the memory providers (P12.E) and then the filter. Off (the
    // default), or for an id, a cue or another depth, this is
    // `recall_explicit` alone.
    let router = memory_router(ax, &params).filter(|_| {
        request.id.as_deref().unwrap_or("").is_empty()
            && request.cue.as_deref().unwrap_or("").is_empty()
            && request.depth == ax_memory::Depth::Hot
            && !request.query.trim().is_empty()
    });
    let (mut matches, recall_providers) = match router {
        Some(router) => {
            let routed = ax_memory::provider::route_recall(Some(&router), ax.db_pool(), &request)
                .await
                .map_err(|e| e.to_string())?;
            let mut matches = routed.value;
            ax_memory::apply_memory_filter(ax.db_pool(), &mut matches, &filter)
                .await
                .map_err(|e| e.to_string())?;
            (matches, routed.providers)
        }
        None => (
            ax_memory::recall_explicit(ax.db_pool(), &request, &filter)
                .await
                .map_err(|e| e.to_string())?,
            None,
        ),
    };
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
    if request.id.is_none() && request.cue.is_none() {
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
    let mut out = json!({
        "matches": matches,
        "cues": cues,
        "inject": text,
    });
    // Additive, and only while provider routing is on.
    if let Some(providers) = recall_providers {
        out["providers"] = json!(providers);
    }
    Ok(out)
}

/// P12.E: provider routing in `ax_recall` and preflight. Off is today's
/// answer byte for byte; on adds the `providers` field and nothing else.
#[cfg(test)]
mod provider_routing_tests {
    use super::*;

    const PROMPT: &str = "how do we retry a lock?";

    async fn project() -> (tempfile::TempDir, Ax) {
        let dir = tempfile::tempdir().unwrap();
        let ax = Ax::init(dir.path()).await.unwrap();
        for (title, body) in [
            (
                "Retry locked database writes",
                "Wrap every write in retry_locked so a busy lock does not fail the turn.",
            ),
            (
                "Lock order for the vault",
                "Take the vault lock before the index lock to avoid a retry storm.",
            ),
            ("Theme colours", "The theme uses tokens for every colour."),
        ] {
            ax_memory::remember(
                ax.db_pool(),
                ax_memory::RememberInput {
                    title: title.into(),
                    body: body.into(),
                    kind: Some("decision".into()),
                    source: Some("test".into()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        }
        (dir, ax)
    }

    /// The memories `ax_recall` finds with routing off, for free-text
    /// requests (no id, no cue): `recall_explicit` for the same request and
    /// filter. Since the merge of main f0748efa, recall shapes its matches
    /// (origins, titles) after the search, so the tests compare ids and keys.
    async fn todays_recall(ax: &Ax, params: &Value) -> Value {
        let depth =
            ax_memory::Depth::parse(params.get("depth").and_then(Value::as_str).unwrap_or("hot"))
                .unwrap();
        let request = ax_memory::SearchRequest {
            query: params["query"].as_str().unwrap().to_string(),
            cue: None,
            id: None,
            depth,
            files: string_array(params.get("files")),
            limit: params
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(5)
                .min(25) as usize,
        };
        let matches =
            ax_memory::recall_explicit(ax.db_pool(), &request, &memory_filter_from_params(params))
                .await
                .unwrap();
        let text = if matches.is_empty() {
            format!("No memories match '{}'.", request.query)
        } else {
            crate::smart_output::memory_results(&matches)
        };
        json!({ "matches": matches, "cues": Vec::<String>::new(), "inject": text })
    }

    #[tokio::test]
    async fn recall_with_routing_off_is_byte_identical() {
        let _env = crate::test_env::shared().await;
        let (_dir, mut ax) = project().await;
        for params in [
            json!({ "query": "retry lock" }),
            json!({ "query": "retry lock", "limit": 1 }),
            json!({ "query": "nothing matches zebra" }),
            json!({ "query": "colours", "depth": "archive" }),
        ] {
            let out = recall(&mut ax, params.clone()).await.unwrap();
            assert!(out.get("providers").is_none(), "{out}");
            let today = todays_recall(&ax, &params).await;
            let keys = |value: &Value| -> Vec<String> {
                let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
                keys.sort();
                keys
            };
            assert_eq!(keys(&out), keys(&today), "{params}");
            let ids = |value: &Value| {
                value["matches"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|m| m["id"].to_string())
                    .collect::<std::collections::BTreeSet<String>>()
            };
            // Main's history-use weighting re-ranks by consultation, and each
            // recall records one: the same memories, not the same order.
            assert_eq!(ids(&out), ids(&today), "{params}");
        }
    }

    #[tokio::test]
    async fn preflight_memories_with_routing_off_are_byte_identical() {
        let _env = crate::test_env::shared().await;
        let (_dir, mut ax) = project().await;
        let out = preflight(&mut ax, json!({ "prompt": PROMPT }))
            .await
            .unwrap();
        assert!(out.get("providers").is_none());
        let today = ax_memory::recall_for_prompt_near(ax.db_pool(), PROMPT, &[], 3)
            .await
            .unwrap();
        // Before P12.E preflight put the matches into its `json!` reply as it
        // still does: the wire form is that `Value`, whose keys serde_json
        // writes sorted (no `preserve_order`), not the struct's field order.
        assert_eq!(
            serde_json::to_string(&out["memories"]).unwrap(),
            serde_json::to_string(&json!(today)).unwrap()
        );
        assert_eq!(out["matchedMemories"], json!(today.len()));
    }

    #[tokio::test]
    async fn routing_on_adds_only_the_providers_field() {
        let _env = crate::test_env::exclusive().await;
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".ax")).unwrap();
        std::fs::write(
            home.path().join(".ax").join("config.json"),
            r#"{"memoryProviders":{"schemaVersion":1,"enabled":true,"timeoutMs":60000}}"#,
        )
        .unwrap();
        let _home = crate::test_env::EnvVar::set("AX_HOME_DIR", home.path());
        let (_dir, mut ax) = project().await;

        let params = json!({ "query": "retry lock" });
        let out = recall(&mut ax, params.clone()).await.unwrap();
        let providers = &out["providers"];
        assert_eq!(providers["answered"], json!(["hybrid"]), "{out}");
        assert_eq!(providers["fallback"], json!(false));
        assert!(providers["latencyMs"].is_u64());
        let today = todays_recall(&ax, &params).await;
        let keys =
            |value: &Value| -> Vec<String> { value.as_object().unwrap().keys().cloned().collect() };
        let mut expected = keys(&today);
        expected.push("providers".into());
        expected.sort();
        let mut shown = keys(&out);
        shown.sort();
        assert_eq!(shown, expected);
        // The same memories; main's history-use weighting may reorder them.
        let ids = |value: &Value| {
            value["matches"]
                .as_array()
                .unwrap()
                .iter()
                .map(|m| m["id"].to_string())
                .collect::<std::collections::BTreeSet<String>>()
        };
        assert_eq!(ids(&out), ids(&today));

        // Lookups by cue are not routed: no metadata.
        let out = recall(&mut ax, json!({ "cue": "retry" })).await.unwrap();
        assert!(out.get("providers").is_none(), "{out}");

        let out = preflight(&mut ax, json!({ "prompt": PROMPT }))
            .await
            .unwrap();
        assert_eq!(out["providers"]["answered"], json!(["hybrid"]), "{out}");
    }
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
                "{} For cache and token numbers, see ax_cache_status and ax_tool_economics.",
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
        other => Err(format!(
            "unknown ax_history action {other:?}: use sources, import, import_status, unassigned, assign or drop"
        )),
    }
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
    let rows: Vec<Value> = agents.iter().map(|a| agent_summary(&root, a)).collect();
    // Paths are inside the project; the server's own folders are not named.
    let problems: Vec<Value> = problems
        .iter()
        .map(|p| json!({ "path": p.path, "reason": p.reason }))
        .collect();
    Ok(
        json!({ "text": text, "agents": rows, "unmanaged": unmanaged, "found": found, "problems": problems }),
    )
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
async fn agent_manage(ax: &mut Ax, action: &str, params: &Value) -> Result<Value, String> {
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
    // P05: the project's integrations (`agents.ides`, `agents.mode`). The
    // `integrations` action only reads them; `apply` with `ides` / `mode`
    // records them, so the remote write gate (an apply) covers the change.
    let integrations_change = ["ides", "mode"]
        .iter()
        .any(|k| params.get(*k).is_some_and(|v| !v.is_null()));
    if integrations_change && action != "apply" {
        return Err("ides and mode are recorded with action apply".into());
    }
    match action {
        "integrations" => {
            let Target::Project(root) = &target else {
                return Err("integrations belong to a project, not the machine scope".into());
            };
            Ok(json!({
                "integrations": ax_policy::config::integrations(root),
                "known": ax_policy::config::KNOWN_INTEGRATIONS,
            }))
        }
        "list" => {
            let mut status = seeding::status(&target)?;
            if let Some(kind) = kind {
                status.components.retain(|c| c.component.kind == kind);
            }
            serde_json::to_value(status).map_err(|e| e.to_string())
        }
        "export" => serde_json::to_value(seeding::export(&target)?).map_err(|e| e.to_string()),
        // P03-R05-F06: remove the unchanged copies ax wrote of internal
        // items this target no longer receives; a changed file is kept.
        "remove_internal" => {
            let dry = params.get("dryRun").and_then(Value::as_bool) == Some(true);
            let removal = seeding::remove_internal(&target, dry)?;
            if !dry && !removal.released.is_empty() {
                if let Target::Project(root) = &target {
                    // The policy index follows the files, as after an apply.
                    let report = seeding::ApplyReport {
                        removed: removal.released.clone(),
                        ..Default::default()
                    };
                    seeding::reindex(ax.db_pool(), root, &report).await?;
                }
            }
            serde_json::to_value(removal).map_err(|e| e.to_string())
        }
        "plan" | "apply" | "import" => {
            let (request, unknown) = if action == "import" {
                let selection = params
                    .get("selection")
                    .cloned()
                    .ok_or("selection is required: the object export returned")?;
                let export: seeding::SelectionExport =
                    serde_json::from_value(selection).map_err(|e| format!("selection: {e}"))?;
                let (desired, unknown) = seeding::desired_from_export(&target, &export)?;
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
            let integrations = if integrations_change {
                let Target::Project(root) = &target else {
                    return Err("ides and mode belong to a project, not the machine scope".into());
                };
                let mut integrations = ax_policy::config::integrations(root);
                if let Some(ides) = params.get("ides").filter(|v| !v.is_null()) {
                    let ides: Vec<String> = serde_json::from_value(ides.clone())
                        .map_err(|_| "ides must be an array of integration ids")?;
                    integrations.ides = ax_policy::config::validate_integrations(
                        &ides,
                        ax_policy::config::KNOWN_INTEGRATIONS,
                    )?;
                    integrations.recorded = true;
                }
                if let Some(mode) = params.get("mode").filter(|v| !v.is_null()) {
                    integrations.mode = mode
                        .as_str()
                        .and_then(ax_policy::config::Mode::parse)
                        .ok_or("mode must be mcp or cli-only")?;
                }
                ax_policy::config::record_integrations(root, &integrations)?;
                Some(integrations)
            } else {
                None
            };
            let report = match &target {
                Target::Project(root) => {
                    seeding::apply_and_index(ax.db_pool(), root, &plan).await?
                }
                Target::Machine { .. } => seeding::apply(&target, &plan)?,
            };
            let mut out =
                json!({ "plan": plan, "applied": true, "report": report, "unknown": unknown });
            if let Some(integrations) = integrations {
                out["integrations"] = json!(integrations);
            }
            Ok(out)
        }
        // P13 plan decision 2: the agent instruction files of the project.
        // `instructions` checks them (`ax policy sync`); `repair` creates
        // what is missing and updates unchanged ax blocks (`ax policy sync
        // --fix`) and never forces: an edited block or file is kept and
        // reported, not replaced. A `repair` with `dryRun` writes nothing
        // and answers as `instructions` (what a repair would act on).
        "instructions" | "repair" => {
            let Target::Project(root) = &target else {
                return Err("instruction files belong to a project, not the machine scope".into());
            };
            let dry = params.get("dryRun").and_then(Value::as_bool) == Some(true);
            let mut out = seeding_instructions(root, action == "repair" && !dry)?;
            if action == "repair" && dry {
                out["dryRun"] = json!(true);
            }
            Ok(out)
        }
        other => Err(format!(
            "unknown action '{other}': use list, plan, apply, export, import, remove_internal, integrations, instructions or repair"
        )),
    }
}

/// The `ax_seeding` actions `instructions` (`repair` false) and `repair`.
/// Each surface the project selected (`ax_policy::verify_ide_bootstrap`)
/// with its label, path relative to the project, state and issues; after a
/// repair, the files it wrote (`fixed`) and the ones it left as they are
/// (`kept`, each with its reason). `forced` is always false: the repair is
/// `ax_policy::sync_ide_bootstrap(root, true)`, which never replaces an
/// edited block or file. `transports` is the state of the action per
/// transport, from discovery. A remote answer names no local path.
fn seeding_instructions(root: &Path, repair: bool) -> Result<Value, String> {
    let remote = crate::offline_tool::is_remote_call();
    let result = ax_policy::sync_ide_bootstrap(root, repair).map_err(|e| e.to_string())?;
    let surfaces: Vec<Value> = result
        .checks
        .iter()
        .map(|check| instruction_check_value(root, check, remote))
        .collect();
    let kept: Vec<String> = result
        .kept
        .iter()
        .map(|entry| kept_entry_shown(entry, remote))
        .collect();
    let action = if repair { "repair" } else { "instructions" };
    let text = match (repair, result.fail_count) {
        (false, 0) => format!("{} instruction surfaces, all current.", surfaces.len()),
        (false, n) => format!(
            "{} instruction surfaces, {n} need attention; repair fixes what it may.",
            surfaces.len()
        ),
        (true, n) => format!(
            "Repaired {} files; {} kept as they are; {n} surfaces still need attention.",
            result.fixed.len(),
            kept.len()
        ),
    };
    let mut out = json!({
        "text": text,
        "action": action,
        "ok": result.fail_count == 0,
        "failCount": result.fail_count,
        "surfaces": surfaces,
        "integrations": ax_policy::config::integrations(root),
        "transports": seeding_action_transports(root, action, remote),
    });
    if repair {
        out["fixed"] = json!(result.fixed);
        out["kept"] = json!(kept);
        out["forced"] = json!(false);
    }
    Ok(out)
}

/// One instruction check, with its path relative to the project (`None`
/// when it is not inside it) and, for a file ax leaves alone because it
/// lies outside the project, `outside: true`. For a remote caller an issue
/// that says so, which names this machine's paths and where the link
/// leads, is cut to that fact, as [`kept_entry_shown`] does.
fn instruction_check_value(
    root: &Path,
    check: &ax_policy::InstructionCheck,
    remote: bool,
) -> Value {
    let path = check
        .path
        .strip_prefix(root)
        .ok()
        .map(|rel| rel.to_string_lossy().replace('\\', "/"));
    let outside =
        !check.ok && ax_policy::instructions::managed::outside_reason(root, &check.path).is_some();
    let issues: Vec<String> = check
        .issues
        .iter()
        .map(|issue| issue_shown(issue, remote))
        .collect();
    json!({
        "label": check.label,
        "path": path,
        "ok": check.ok,
        "issues": issues,
        "optional": check.optional,
        "outside": outside,
    })
}

/// A `kept` line of the repair (`<rel> (<reason>)`). For a remote caller
/// the reason of a file outside the project, which names where its link
/// leads on this machine, is cut to that fact.
fn kept_entry_shown(entry: &str, remote: bool) -> String {
    if !remote || !entry.contains("outside the project") {
        return entry.to_string();
    }
    let rel = entry.split(" (").next().unwrap_or(entry);
    format!("{rel} ({OUTSIDE_SHOWN})")
}

/// An instruction issue as a caller sees it: for a remote caller, the
/// reason of a file outside the project (its path on this machine and
/// where its link leads) is cut to that fact (P13-C01, audit F02).
fn issue_shown(issue: &str, remote: bool) -> String {
    if remote && issue.contains("outside the project") {
        OUTSIDE_SHOWN.to_string()
    } else {
        issue.to_string()
    }
}

/// What a remote caller is told of a file outside the project.
const OUTSIDE_SHOWN: &str = "outside the project; not written";

/// The state per transport (MCP, CLI, REST) of the `ax_seeding` action
/// `action` for this caller's surface, from discovery (`ax_capabilities`).
fn seeding_action_transports(root: &Path, action: &str, remote: bool) -> Value {
    use crate::capabilities::{build, Facts, Filter, Surface};
    let surface = if remote {
        Surface::Remote
    } else {
        Surface::Mcp
    };
    let filter = Filter {
        capability: Some("ax_seeding".into()),
        operation: Some(action.into()),
    };
    build(&Facts::gather(root, surface), &filter)
        .ok()
        .and_then(|answer| {
            answer["capabilities"][0]["actions"][0]
                .get("transports")
                .cloned()
        })
        .unwrap_or(Value::Null)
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
        let title = ax_usage::envelope::clean_title(&row.body, 120)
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
            for row in &rows {
                let state = if row.enabled { "" } else { ", off" };
                text.push_str(&format!(
                    "- [{}] {} ({}{state})\n",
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
            let caches = clear_reply_caches_after_purge(ax.project_root()).await;
            Ok(json!({
                "text": format!("Memory {id} forgotten."),
                "ok": true,
                "memoryId": id,
                "forgotten": true,
                "replyCachesCleared": caches,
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
        .take(SESSION_TURNS_MAX)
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
    turns
        .iter()
        .rev()
        .take(SESSION_TURNS_MAX)
        .map(|turn| {
            let status = if turn.state == "open" {
                "active"
            } else {
                "finished"
            };
            let mut item = json!({
                "id": format!("turn-{}", turn.seq),
                "turnId": turn.turn_id,
                "number": turn.seq,
                "state": turn.state,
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
    if record.origin == "recovered" {
        out.push("Recovered by ax sessions repair from older records.".to_string());
    }
    out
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
            let merged: Vec<MergedSession> = with_registry_sessions(
                with_cli_sessions(merge_sessions(&stored, &active), &cli),
                &registry,
            )
            .into_iter()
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
            session["turnCount"] = json!(turn_count);
            session["turnSource"] = json!(turn_source);
            let project_id = ax_usage::project_scope(&root);
            let fallback = unregistered_record(&project_id, &id, updated);
            let record = registered.as_ref().unwrap_or(&fallback);
            let links = session_spec_links(pool).await;
            put_registry_fields(&mut session, record, registered.is_some(), links.get(&id));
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
            for turn in &registry_turns {
                if turn.state == "finished" && turn.memory_id.is_none() {
                    warnings.push(format!(
                        "Turn {} finished without a memory id: run ax sessions doctor.",
                        turn.turn_id
                    ));
                }
            }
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
            let dry_run = params
                .get("dryRun")
                .or_else(|| params.get("dry_run"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            recovery_json(&ax_usage::session_repair(&root, Some(pool), dry_run).await?)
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
            "unknown action {other}: use list, get, context, end, resume, doctor or repair"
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

#[cfg(test)]
const CONTEXT_CACHE_LINE: &str = "## Context tools\n\nUse `ax_expand` with a cache ID and optional character offset to recover large replies; `ax_node` returns one symbol. Use `fresh: true` to rerun graph queries after context loss. Record decisions with `ax_session`; pass `known_context` only if you still hold that snapshot. After compaction or reset, retrieve missing rules with `ax_rules` and skills with `ax_skill`. Never assume an earlier delivery is still in the client context.";

pub fn server_instructions(has_policy: bool) -> String {
    let mut s = String::from("You have access to ax code intelligence tools (MCP).\n\n");
    // Always shipped — works even in a project with no policy yet, so the
    // first durable directive can bootstrap the policy store.
    s.push_str(
        "Turn start: call ax_preflight with the user prompt and open/changed files. If you have not called it this turn, call it now before other work.\n",
    );
    // Directive capture and memory come from the shared workflow source
    // (`ax_policy::instructions`), the same text the seeded IDE blocks carry.
    s.push_str("Directive capture (IMPORTANT): ");
    s.push_str(&ax_policy::instructions::directive_capture(
        ax_policy::instructions::Transport::Mcp,
    ));
    s.push_str("\n\n");
    s.push_str(
        "Answer model: when ax_preflight returns <ax_model_pending job=...> (no rules yet), tell the user in one line that ax is still searching and they can say skip; keep your turn and call ax_preflight {\"modelJob\": job, \"choice\": \"wait\"} again while it says still running (up to 7 s per call), or \"choice\": \"skip\" when the user says skip. modelWaitMs (0-7000) sets the quick wait.\n\n",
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
         Whole-graph understanding: call ax_insights for Leiden communities (subsystems), god nodes (most-connected concepts), and surprising cross-community connections. Call ax_report for a full Markdown architecture report. Edges carry a confidence tag (extracted / inferred / ambiguous) and Markdown docs are indexed as Doc nodes linked to the code they reference.\n\n",
    );
    s.push_str("Memory: ");
    s.push_str(&ax_policy::instructions::memory_procedure(
        ax_policy::instructions::Transport::Mcp,
    ));
    s.push_str(
        "\n\n\
         Project intelligence: preflight's earlier_work section shows what earlier turns did on the prompt's topic (turns, commits, decisions, the note, artifacts). At the end of a turn store what matters in the right layer (skill capture): a decision, fix or convention with ax_remember and a trigger; topic knowledge or a user preference in a project note (ax_project_memory); a phase outcome as a dated line in that note; a plan or report as a versioned artifact (ax_artifact). Never store trivia or secrets. `ax intel proposals` lists the memories ax proposes.\n\n\
         Context cache: an oversized graph reply keeps its head inline and ends with a footer id; other oversized replies become a short stub with an id. Call ax_expand with that id to read the rest. ax_stash stores a chat slice or another tool result the same way. Call ax_cache_status at any time for context-cache and file-token-cache counts (no bodies). Preflight lists recent ids and memory titles, not bodies. This is not a dump of the memory vault.\n\n\
         Conversation cache: A repeated graph call in this conversation returns a short `[ax cache hit]` reference; the answer is already in your context or in ax_expand with its id. Read <ax_session_context> in preflight before searching again; pass fresh: true to force a new query. Editing a cited file invalidates the entry.\n\n\
         Working context: Record a durable fact, file, symbol, decision, or open question with `ax_session` (actions add, update, compact, clear). Preflight shows `<ax_working_context>`; pass its hash as known_context and an unchanged snapshot comes back as one line. Pass the `session` id from `<ax_chat>` to every ax call in this chat; a preflight without it starts a new chat. A changed index marks it stale; compact confirms the notes against the current index.\n\n\
         Ops (prefer MCP — do NOT shell ax CLI when MCP is connected): refresh the graph after local edits, rebuild it, enrich language-server edges, run the quality gate and refresh policy with the MCP tools the reference below names. Arguments worth knowing: a full rebuild is ax_index with force=true; ax_lsp takes action=status|enrich; ax_ship takes mode=evaluate|ci (it never calls process::exit).\n\n",
    );
    // P03-R05-F04: the tool list is generated from the capability registry
    // and the workflows, for the features this server is built with.
    s.push_str(&ax_policy::instructions::tool_reference(
        ax_policy::instructions::Transport::Mcp,
        &built_feature,
    ));
    s.push_str(
        "\n\
         Shell CLI when MCP is unreachable (state Mode: CLI: a transport change with full functionality, not DEGRADED) or for install/upgrade/web/share/ship --watch. State Mode: DEGRADED only when an ax capability fails through the CLI too (the ax executable cannot be found or the command errors); `ax doctor --capabilities` shows which.\n\n\
         projectPath must identify this MCP server's project; connect a separate server for another monorepo project. Prefer ax over grep/read for code structure.",
    );
    // P03-R05-F03: the compact bootstrap (transport discovery, fallback
    // order, where the full reference is) travels with the instructions.
    s.push_str("\n\n");
    s.push_str(&ax_policy::instructions::compact_bootstrap_for(
        &built_feature,
    ));
    s
}

/// Whether a Cargo feature the capability registry names is built into this
/// server. Each arm is a `cfg!` constant, so with every feature on clippy
/// sees `true` arms; the match keeps one line per feature.
#[allow(clippy::match_like_matches_macro)]
fn built_feature(feature: &str) -> bool {
    match feature {
        "intelligence" => cfg!(feature = "intelligence"),
        "replication" => cfg!(feature = "replication"),
        "orchestration" => cfg!(feature = "orchestration"),
        _ => false,
    }
}

/// Whether an `ax_intelligence` call changes something. A build without the
/// feature has no such tool, so nothing it could change.
pub fn intelligence_writes(args: &Value) -> bool {
    #[cfg(feature = "intelligence")]
    {
        args.get("action")
            .and_then(Value::as_str)
            .is_some_and(|action| {
                ax_intelligence::dispatch::WRITE_ACTIONS.contains(&action)
                    || ax_intelligence::actions::WRITE_ACTIONS.contains(&action)
            })
    }
    #[cfg(not(feature = "intelligence"))]
    {
        let _ = args;
        false
    }
}

/// `ax_learned_memory` actions that only read. `dataset_list`,
/// `dataset_show` and `dataset_validate` (P07), `hardware`, `train_status`
/// and `feasibility` (P08), and `list` (P13) read with any project grant;
/// `dataset_build`, `train`, `train_cancel` and `evaluate` are not here, so
/// they are admin. The order is the registry's (`list` last), which the
/// OpenAPI GET enum follows.
pub const LEARNED_MEMORY_READ_ACTIONS: &[&str] = &[
    "status",
    "show",
    "conflicts",
    "dataset_list",
    "dataset_show",
    "dataset_validate",
    "hardware",
    "train_status",
    "feasibility",
    "list",
];

/// Whether an `ax_learned_memory` call needs the remote admin grant: every
/// call without an explicit read action (fail closed), so `consolidate`,
/// `resolve`, `dataset_build`, `train`, `train_cancel`, `evaluate` and any
/// unknown action are admin. Locally a missing action is `status`.
pub fn learned_memory_admin(args: &Value) -> bool {
    !args
        .get("action")
        .and_then(Value::as_str)
        .is_some_and(|action| LEARNED_MEMORY_READ_ACTIONS.contains(&action))
}

/// Whether an `ax_learned_memory` call may change state, from the registry
/// action table (`ActionSpec::writes_state`): `sweep` and the other writes
/// do, `affected` and the other reads do not. A call without a known action
/// counts as a write (fail closed). The remote client scope and the admin
/// log follow it; who may call is decided apart ([`learned_memory_admin`]:
/// `affected` reads but needs the admin grant, P14 decision 4).
pub fn learned_memory_writes(args: &Value) -> bool {
    let spec = args
        .get("action")
        .and_then(Value::as_str)
        .and_then(|action| {
            ax_remote_client::capability::actions::LEARNED_MEMORY_ACTIONS
                .iter()
                .find(|spec| spec.name == action)
        });
    match spec {
        Some(spec) => spec.writes_state(),
        None => true,
    }
}

/// The adapter step of `affected` and `sweep` (P14 decisions 4 and 9) over
/// `ax_training::service`, shared by the MCP tool and `ax learned-memory`:
/// `adapters_for` lists the draft adapters of the datasets that carry no
/// revocation marker yet (a dry run of the marking), and `revoke` marks
/// them. Ids and counts only. ax-knowledge keeps no ax-training dependency,
/// so the surface passes this step in.
pub struct TrainingAdapterStep {
    locations: ax_knowledge::Locations,
}

impl TrainingAdapterStep {
    /// The step over the machine's own learned-memory root.
    pub fn current() -> Self {
        Self::at(ax_knowledge::Locations::current())
    }

    /// The step over `locations` (tests pass their own).
    pub fn at(locations: ax_knowledge::Locations) -> Self {
        Self { locations }
    }
}

impl ax_knowledge::service::AdapterStep for TrainingAdapterStep {
    fn adapters_for(
        &self,
        project: &ax_knowledge::ProjectKey,
        datasets: &std::collections::BTreeSet<String>,
    ) -> ax_knowledge::Result<Vec<String>> {
        ax_training::service::revoke_adapters_in(&self.locations, project, datasets, true)
            .map(|report| report.revoked)
            .map_err(training_to_knowledge)
    }

    fn revoke(
        &self,
        project: &ax_knowledge::ProjectKey,
        datasets: &std::collections::BTreeSet<String>,
        dry_run: bool,
    ) -> ax_knowledge::Result<ax_knowledge::service::AdapterSweep> {
        let report =
            ax_training::service::revoke_adapters_in(&self.locations, project, datasets, dry_run)
                .map_err(training_to_knowledge)?;
        Ok(ax_knowledge::service::AdapterSweep {
            revoked: report.revoked,
            already_revoked: u64::try_from(report.already_revoked).unwrap_or(u64::MAX),
            unreadable: u64::try_from(report.unreadable).unwrap_or(u64::MAX),
        })
    }
}

/// A training error in the knowledge layer's codes: `revoked` is
/// `prohibited` (`TrainingError::surface_code`), every other code is
/// itself. The message carries no statement.
pub fn training_to_knowledge(error: ax_training::TrainingError) -> ax_knowledge::KnowledgeError {
    use ax_knowledge::KnowledgeError;
    use ax_training::TrainingError;
    match error {
        TrainingError::Prohibited(m) | TrainingError::Revoked(m) => KnowledgeError::Prohibited(m),
        TrainingError::Unauthorised(m) => KnowledgeError::Unauthorised(m),
        TrainingError::Invalid(m) => KnowledgeError::Invalid(m),
        TrainingError::NotFound(m) => KnowledgeError::NotFound(m),
        TrainingError::Busy(m) => KnowledgeError::Busy(m),
        TrainingError::Quota(m) => KnowledgeError::Quota(m),
        TrainingError::Storage(m) => KnowledgeError::Storage(m),
        TrainingError::Io(m) => KnowledgeError::Io(m),
    }
}

/// This machine's replication role as plan decision 10 needs it
/// (`ax_training::service::role_for_refusal`): the role of the
/// `local_replication_status` row of the global database; `standalone` when
/// there is no global database, no such table or no row (no replication
/// set up, as ax-orchestrator's `replication_role` reads it); `None` when it
/// cannot be read (refused, fail closed). Opens the database without
/// creating it.
pub async fn replication_role_for_training() -> Option<String> {
    ax_training::service::role_for_refusal(read_replication_role().await)
}

/// The recorded role, `Ok(None)` without a global database, a
/// `local_replication_status` table or a row.
async fn read_replication_role() -> anyhow::Result<Option<String>> {
    let path = ax_global_db::global_db_path()?;
    if !path.exists() {
        return Ok(None);
    }
    let pool = ax_global_db::open_pool(&path, false).await?;
    let found = ax_global_db::access::local_replication_status(&pool).await;
    pool.close().await;
    match found {
        Ok(row) => Ok(row.map(|row| row.role)),
        Err(error) if format!("{error:#}").contains("no such table") => Ok(None),
        Err(error) => Err(error),
    }
}

/// Plan decision 10 (owner question 7): `train`, and `train` with a dry
/// run, are `prohibited` on a Replica and while the role cannot be read.
/// MCP (local and remote, so REST too) and `ax learned-memory train` ask it
/// before anything else.
pub async fn refuse_training_on_replica() -> Result<(), ax_training::TrainingError> {
    let role = replication_role_for_training().await;
    ax_training::service::refuse_on_replica(role.as_deref())
}

/// The warning of owner question 6: the remote host serves this project
/// under another id than the replication project its checkout is bound to.
/// `None` without a host id (a local call) or without a binding.
fn host_binding_warning(report: &ax_knowledge::StatusReport, host: Option<&str>) -> Option<String> {
    let host = host?;
    let bound = report.replication.as_ref()?.project.as_deref()?;
    (bound != host).then(|| {
        format!(
            "this host serves the project as {host}, but its checkout is bound to replication project {bound}"
        )
    })
}

/// The text of `affected`: counts per kind, never an id list or a text.
fn affected_text(found: &ax_knowledge::service::AffectedResult) -> String {
    format!(
        "{} depends on: {} records, {} reflections, {} datasets, {}.",
        found.source_id,
        found.records.len(),
        found.reflections.len(),
        found.datasets.len(),
        if found.adapters_checked {
            format!("{} draft adapters", found.adapters.len())
        } else {
            "draft adapters not checked".to_string()
        }
    )
}

/// The text of `sweep`: counts per step and the deferred model step.
fn sweep_text(swept: &ax_knowledge::service::SweepResult) -> String {
    let mut text = format!(
        "{}: {} records invalidated, {} reflections invalidated, {} datasets revoked, {} item folders deleted, {} reflections and {} records purged, {} adapters marked revoked; model step {}.",
        if swept.dry_run { "Sweep dry run" } else { "Swept" },
        swept.consolidate.as_ref().map_or(0, |run| run.invalidated),
        swept
            .regeneration
            .as_ref()
            .map_or(0, |regeneration| regeneration.reflections_invalidated),
        swept
            .regeneration
            .as_ref()
            .map_or(0, |regeneration| regeneration.datasets_revoked.len()),
        swept.revoked_items_deleted,
        swept.reflections_purged,
        swept.records_purged,
        swept.adapters.as_ref().map_or(0, |adapters| adapters.revoked.len()),
        swept.model
    );
    if let Some(note) = &swept.note {
        text.push_str(&format!(" {note}."));
    }
    text
}

/// A short line for a learned-memory status report. Counts only.
fn learned_memory_status_text(report: &ax_knowledge::StatusReport) -> String {
    let state = if report.enabled { "on" } else { "off" };
    let mut text = format!("Learned memory is {state} for this project.");
    match &report.summary {
        Some(summary) => {
            let counts: Vec<String> = summary
                .records_by_status
                .iter()
                .filter(|(_, count)| **count > 0)
                .map(|(status, count)| format!("{count} {status}"))
                .collect();
            let records = if counts.is_empty() {
                "no records".to_string()
            } else {
                counts.join(", ")
            };
            text.push_str(&format!(
                " Store: {records}; {} open conflicts.",
                summary.open_conflicts
            ));
            if report.hidden_records > 0 {
                text.push_str(&format!(
                    " {} hidden from this caller (owner-only, derived from private memories).",
                    report.hidden_records
                ));
            }
        }
        None => {
            if let Some(note) = &report.note {
                text.push_str(&format!(" No store: {note}."));
            }
        }
    }
    // P14 decisions 5 and 6: the binding and the replica lease, ids and
    // states only.
    if let Some(replication) = &report.replication {
        match (&replication.cluster, &replication.project) {
            (Some(cluster), Some(project)) => text.push_str(&format!(
                " Replication: {} of {project} in {cluster}; replica lease {} ({} days).",
                replication.role.as_deref().unwrap_or("node"),
                replication.lease.as_str(),
                replication.lease_days
            )),
            _ => text.push_str(&format!(
                " Replication: replica lease {}.",
                replication.lease.as_str()
            )),
        }
    }
    for warning in &report.warnings {
        text.push_str(&format!("\nWarning: {warning}"));
    }
    text
}

/// `ax_learned_memory`: the service of `ax learned-memory`
/// (`ax_knowledge::service`), so both answer the same way. Off unless the
/// machine enables `memoryProviders.providers.learned`; then every action
/// but `status` fails with `prohibited`. Errors read `<code>: <message>`
/// with the knowledge error code, which [`error_code_for`] maps to the
/// taxonomy. A remote caller's principal decides owner-only records, and a
/// remote answer carries no local path.
///
/// Training and evaluation (P08, `ax_training::service`): `hardware` works
/// while learned memory is off; `train_status`, `feasibility`, `evaluate`
/// and `train_cancel` need learned memory; `train` needs the training gate
/// (an external trainer configured on the machine). `train` starts the job
/// in a background task and returns `{job_id, state}` once it is queued;
/// the runner's project run lock refuses a second job (`busy`). It never
/// takes the hardware override: `allowUnsupportedHardware` is refused, and
/// the service runs with the default options. The trainer's own text is
/// never returned. `train` with `dryRun: true` (P12 decision 6) returns the
/// plan of `ax learned-memory train --dry-run` (`training::train_plan`: no
/// job store, lock or process); a remote answer leaves out its local paths.
/// Both are `prohibited` on a Replica (P14 decision 10).
///
/// `affected` and `sweep` (P14 decision 4) run the deletion contract's
/// lineage read and run with [`TrainingAdapterStep`]; both answer ids and
/// counts only, and `status` names the replication binding and the replica
/// lease.
///
/// An operation that is not built (`ax_remote_client::capability::
/// DEFERRED_OPERATIONS` and `UNSUPPORTED_OPERATIONS`, P12 decision 3) is no
/// action: naming one fails with `unsupported: <message>` before any gate.
async fn learned_memory_tool(ax: &mut Ax, params: Value) -> Result<Value, String> {
    use ax_knowledge::service::{self, ServiceCaller};
    use ax_knowledge::{
        ConflictState, KnowledgeError, KnowledgeStatus, KnowledgeType, Locations, RunOptions,
    };
    use ax_training::service as training;
    use ax_training::{Hyperparameters, TrainingError};

    let remote = crate::offline_tool::is_remote_call();
    // A remote caller reads as its remote principal. The stdio server has
    // none: ax records no memory author, so there is no local identity to
    // carry, and records derived from private memories stay hidden from it
    // (counted in `hidden_records`) until per-user ACLs (P14).
    let caller = ServiceCaller {
        may_read: true,
        principal: crate::offline_tool::current_principal(),
    };
    let root = ax.project_root();
    let pool = ax.db_pool();
    let failed = |error: KnowledgeError| error.to_string();
    // `TrainingError` reads `<code>: <message>` with the same codes.
    let trained = |error: TrainingError| error.to_string();
    let optional = |key: &str| -> Result<Option<String>, String> {
        match params.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(text)) => Ok(Some(text.clone())),
            Some(_) => Err(format!("{key} must be text")),
        }
    };
    let flag = |key: &str| -> Result<bool, String> {
        match params.get(key) {
            None | Some(Value::Null) => Ok(false),
            Some(Value::Bool(value)) => Ok(*value),
            Some(_) => Err(format!("{key} must be true or false")),
        }
    };
    let required = |key: &str| -> Result<String, String> {
        params
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| format!("{key} is required"))
    };
    let action = params
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("status");
    if let Some(message) = ax_remote_client::capability::refused_learned_memory_action(action) {
        return Err(format!("unsupported: {message}"));
    }
    let (text, value) = match action {
        "status" => {
            let mut report = service::status(root, Some(pool), &caller)
                .await
                .map_err(failed)?;
            let host = params.get(HOST_PROJECT_ID_ARG).and_then(Value::as_str);
            if let Some(warning) = host_binding_warning(&report, host) {
                report.warnings.push(warning);
            }
            let text = learned_memory_status_text(&report);
            (
                text,
                serde_json::to_value(report).map_err(|e| e.to_string())?,
            )
        }
        "consolidate" => {
            let options = RunOptions {
                dry_run: flag("dryRun")?,
                refresh_all: flag("refreshAll")?,
                ..RunOptions::default()
            };
            let result = service::consolidate(root, pool, options, &caller)
                .await
                .map_err(failed)?;
            let report = &result.report;
            let text = format!(
                "{}: {} created, {} updated, {} unchanged, {} invalidated, {} quarantined, {} conflicts opened.",
                if report.dry_run { "Dry run" } else { "Consolidated" },
                report.created,
                report.updated,
                report.unchanged,
                report.invalidated,
                report.quarantined,
                report.conflicts_opened
            );
            (
                text,
                serde_json::to_value(result).map_err(|e| e.to_string())?,
            )
        }
        "show" => {
            let id = required("id")?;
            let shown = service::show(root, pool, &id, &caller)
                .await
                .map_err(failed)?;
            let record = &shown.record;
            let text = format!(
                "{}: {} {}, {}, {} sources, training eligible: {}.",
                record.knowledge_id,
                record.status,
                record.knowledge_type,
                record.verification_status,
                record.source_ids.len(),
                record.training_eligible
            );
            (
                text,
                serde_json::to_value(shown).map_err(|e| e.to_string())?,
            )
        }
        "conflicts" => {
            let state = match params.get("state").and_then(Value::as_str) {
                None => None,
                Some(name) => Some(
                    ConflictState::parse(name)
                        .ok_or_else(|| "state must be open or resolved".to_string())?,
                ),
            };
            let listed = service::conflicts(root, pool, state, &caller)
                .await
                .map_err(failed)?;
            let text = format!("{} conflicts.", listed.conflicts.len());
            (
                text,
                serde_json::to_value(listed).map_err(|e| e.to_string())?,
            )
        }
        "resolve" => {
            let conflict_id = required("conflictId")?;
            let resolution = required("resolution")?;
            let resolved =
                service::resolve_conflict(root, pool, &conflict_id, &resolution, &caller)
                    .await
                    .map_err(failed)?;
            let text = match &resolved.refresh_error {
                None => format!(
                    "Conflict {} resolved; records refreshed.",
                    resolved.conflict.conflict_id
                ),
                Some(error) => format!(
                    "Conflict {} resolved; the refresh did not run ({error}). Run consolidate with refreshAll later.",
                    resolved.conflict.conflict_id
                ),
            };
            (
                text,
                serde_json::to_value(resolved).map_err(|e| e.to_string())?,
            )
        }
        "dataset_list" => {
            let listed = service::dataset_list(root, pool, &caller)
                .await
                .map_err(failed)?;
            let text = format!("{} datasets.", listed.datasets.len());
            (
                text,
                serde_json::to_value(listed).map_err(|e| e.to_string())?,
            )
        }
        "dataset_show" => {
            let version = required("version")?;
            let items = match params.get("items") {
                None | Some(Value::Null) => 0,
                Some(value) => value
                    .as_u64()
                    .map(|n| u32::try_from(n).unwrap_or(u32::MAX))
                    .ok_or_else(|| "items must be a whole number".to_string())?,
            };
            let shown = service::dataset_show(root, pool, &version, items, &caller)
                .await
                .map_err(failed)?;
            let text = format!(
                "{}: {}, {} items; {} shown, {} withheld.",
                shown.dataset_version,
                shown.state.state,
                shown.state.item_count,
                shown.items.len(),
                shown.items_withheld
            );
            (
                text,
                serde_json::to_value(shown).map_err(|e| e.to_string())?,
            )
        }
        "dataset_validate" => {
            let version = required("version")?;
            let checked = service::dataset_validate(root, pool, &version, &caller)
                .await
                .map_err(failed)?;
            let text = format!(
                "{}: {}; {} stale evidence, {} invalid reflections.",
                checked.dataset_version,
                if checked.ok {
                    "valid"
                } else {
                    "does not validate"
                },
                checked.stale_evidence.len(),
                checked.invalid_reflections.len()
            );
            (
                text,
                serde_json::to_value(checked).map_err(|e| e.to_string())?,
            )
        }
        "dataset_build" => {
            let seed = match params.get("seed") {
                None | Some(Value::Null) => None,
                Some(value) => Some(
                    value
                        .as_u64()
                        .ok_or_else(|| "seed must be a whole number".to_string())?,
                ),
            };
            let built = service::dataset_build(root, pool, seed, flag("dryRun")?, &caller)
                .await
                .map_err(failed)?;
            let outcome = &built.outcome;
            let text = format!(
                "{}{}: {} items{}; {} rejected; {} reflections invalidated, {} datasets revoked.",
                if outcome.dry_run { "Dry run, " } else { "" },
                outcome.status.as_str(),
                outcome.report.items,
                outcome
                    .dataset_version
                    .as_deref()
                    .map(|version| format!(" in {version}"))
                    .unwrap_or_default(),
                outcome.report.rejected,
                outcome.regeneration.reflections_invalidated,
                outcome.regeneration.datasets_revoked.len()
            );
            (
                text,
                serde_json::to_value(built).map_err(|e| e.to_string())?,
            )
        }
        "hardware" => {
            let report = training::hardware(root).await.map_err(trained)?;
            let support: Vec<String> = report
                .support
                .iter()
                .map(|method| {
                    if method.state.is_supported() {
                        format!("{} supported", method.method)
                    } else {
                        format!("{} unsupported: {}", method.method, method.state.reason())
                    }
                })
                .collect();
            let text = format!(
                "Training is {}{}. {} {}, {} cores; {}.",
                if report.training_enabled { "on" } else { "off" },
                report
                    .training_off_reason
                    .as_deref()
                    .map(|reason| format!(" ({reason})"))
                    .unwrap_or_default(),
                report.hardware.os,
                report.hardware.arch,
                report.hardware.cpu_cores,
                support.join("; ")
            );
            (
                text,
                serde_json::to_value(report).map_err(|e| e.to_string())?,
            )
        }
        "train_status" => {
            let job = optional("job")?;
            let status = training::train_status(root, pool, job.as_deref(), &caller)
                .await
                .map_err(trained)?;
            let text = match (job.as_deref(), status.jobs.as_slice()) {
                (Some(_), [one]) => format!(
                    "{}: {}, attempt {}{}.",
                    one.job_id,
                    one.state,
                    one.attempt,
                    one.failure_reason
                        .map(|reason| format!(", failed: {reason}"))
                        .unwrap_or_default()
                ),
                (_, jobs) => format!(
                    "{} training jobs; training is {}.",
                    jobs.len(),
                    if status.training_enabled { "on" } else { "off" }
                ),
            };
            (
                text,
                serde_json::to_value(status).map_err(|e| e.to_string())?,
            )
        }
        "train" => {
            // P14 decision 10: no training on a Replica, nor while the role
            // cannot be read; the dry run included.
            refuse_training_on_replica().await.map_err(trained)?;
            // The hardware override is a local CLI flag only (P08-R02).
            for key in ["allowUnsupportedHardware", "allow_unsupported_hardware"] {
                if params.get(key).is_some() {
                    return Err(format!(
                        "invalid: {key} is not accepted here; it is an operator override of the local CLI only"
                    ));
                }
            }
            let hyperparameters = match params.get("hyperparameters") {
                None | Some(Value::Null) => Hyperparameters::empty(),
                Some(value) => Hyperparameters::from_value(value.clone()).map_err(trained)?,
            };
            let seed = match params.get("seed") {
                None | Some(Value::Null) => 0,
                Some(value) => value
                    .as_u64()
                    .ok_or_else(|| "seed must be a whole number".to_string())?,
            };
            let input = training::TrainInput {
                dataset_version: optional("version")?,
                base_model_id: optional("model")?,
                hyperparameters,
                seed,
            };
            if flag("dryRun")? {
                // The same plan as `ax learned-memory train --dry-run`,
                // without the CLI-only hardware override.
                let plan = training::train_plan(root, pool, &input, false, &caller)
                    .await
                    .map_err(trained)?;
                let text = match &plan.refused {
                    Some(reason) => format!(
                        "Dry run: job {} would be refused: {reason}. Nothing was started.",
                        plan.job_id
                    ),
                    None => format!(
                        "Dry run: job {} would start (attempt {}) on {} with {}. Nothing was started.",
                        plan.job_id,
                        plan.request.attempt,
                        plan.request.dataset.dataset_version,
                        plan.request.base_model.id
                    ),
                };
                return finish_learned_memory(
                    remote,
                    text,
                    serde_json::to_value(plan).map_err(|e| e.to_string())?,
                );
            }
            let started =
                training::start_train_in(&Locations::current(), root, pool, &input, &caller)
                    .await
                    .map_err(trained)?;
            let text = format!(
                "Job {} is {} (attempt {}) on {}; follow it with train_status.",
                started.job_id, started.state, started.attempt, started.dataset_version
            );
            (
                text,
                serde_json::to_value(started).map_err(|e| e.to_string())?,
            )
        }
        "train_cancel" => {
            let job = required("job")?;
            let cancelled = training::train_cancel(root, pool, &job, &caller)
                .await
                .map_err(trained)?;
            let text = format!(
                "{}: {}{}.",
                cancelled.record.job_id,
                cancelled.record.state,
                if cancelled.runner_alive {
                    "; the trainer gets its grace period, then is stopped"
                } else {
                    ""
                }
            );
            (
                text,
                serde_json::to_value(cancelled).map_err(|e| e.to_string())?,
            )
        }
        "evaluate" => {
            let version = optional("version")?;
            let evaluated = training::evaluate(root, pool, version.as_deref(), &caller)
                .await
                .map_err(trained)?;
            let text = format!(
                "Evaluation {} of {}: {} {} items; feasibility {} ({}).",
                evaluated.report.eval_id,
                evaluated.report.dataset_version,
                evaluated.report.item_count,
                evaluated.report.set_partition,
                evaluated.feasibility.state,
                evaluated.feasibility.reason
            );
            (
                text,
                serde_json::to_value(evaluated).map_err(|e| e.to_string())?,
            )
        }
        "feasibility" => {
            let result = training::feasibility(root, pool, &caller)
                .await
                .map_err(trained)?;
            let text = match &result.record {
                Some(record) => format!(
                    "Feasibility {} ({}; decided by {}); {} evaluations.",
                    record.state,
                    record.reason,
                    record.decided_by,
                    result.evaluations.len()
                ),
                None => "No feasibility record yet; evaluate records one.".to_string(),
            };
            (
                text,
                serde_json::to_value(result).map_err(|e| e.to_string())?,
            )
        }
        "list" => {
            let status = match optional("status")? {
                None => None,
                Some(name) => Some(KnowledgeStatus::parse(&name).ok_or_else(|| {
                    "status must be active, stale, conflicted, invalidated or quarantined"
                        .to_string()
                })?),
            };
            let knowledge_type = match optional("type")? {
                None => None,
                Some(name) => Some(
                    KnowledgeType::parse(&name)
                        .ok_or_else(|| format!("type must be a knowledge type, not {name}"))?,
                ),
            };
            let limit = match params.get("limit") {
                None | Some(Value::Null) => 0,
                Some(value) => value
                    .as_u64()
                    .filter(|n| *n >= 1)
                    .map(|n| u32::try_from(n).unwrap_or(u32::MAX))
                    .ok_or_else(|| "limit must be a whole number of at least 1".to_string())?,
            };
            let options = service::ListOptions {
                status,
                knowledge_type,
                after: optional("after")?,
                limit,
            };
            let page = service::list(root, pool, &options, &caller)
                .await
                .map_err(failed)?;
            let text = format!(
                "{} records{}{}{}.",
                page.records.len(),
                if page.hidden > 0 {
                    format!(", {} hidden from this caller", page.hidden)
                } else {
                    String::new()
                },
                if page.stale_sources > 0 {
                    format!(
                        ", {} without text because a source is gone (the next sweep invalidates them)",
                        page.stale_sources
                    )
                } else {
                    String::new()
                },
                match &page.next {
                    Some(next) => format!("; more after {next}"),
                    None => String::new(),
                }
            );
            (
                text,
                serde_json::to_value(page).map_err(|e| e.to_string())?,
            )
        }
        // P14 decision 4. Both are admin remotely (`learned_memory_admin`:
        // neither is in `LEARNED_MEMORY_READ_ACTIONS`); the answers hold ids
        // and counts only.
        "affected" => {
            let source_id = required("sourceId")?;
            let step = TrainingAdapterStep::current();
            let found = service::affected(root, pool, &source_id, Some(&step), &caller)
                .await
                .map_err(failed)?;
            let text = affected_text(&found);
            (
                text,
                serde_json::to_value(found).map_err(|e| e.to_string())?,
            )
        }
        "sweep" => {
            let step = TrainingAdapterStep::current();
            let swept = service::sweep(root, pool, flag("dryRun")?, Some(&step), &caller)
                .await
                .map_err(failed)?;
            let text = sweep_text(&swept);
            (
                text,
                serde_json::to_value(swept).map_err(|e| e.to_string())?,
            )
        }
        other => {
            return Err(format!(
                "unknown action {other}: use status, consolidate, show, conflicts, resolve, dataset_list, dataset_show, dataset_validate, dataset_build, hardware, train, train_status, train_cancel, evaluate, feasibility, list, affected or sweep"
            ))
        }
    };
    finish_learned_memory(remote, text, value)
}

/// The answer of an `ax_learned_memory` call: `value` with `text`, and for a
/// remote caller without local paths or trainer pids.
fn finish_learned_memory(remote: bool, text: String, mut value: Value) -> Result<Value, String> {
    if remote {
        if let Some(object) = value.as_object_mut() {
            object.remove("store_path");
            // P08: evaluation and feasibility file locations.
            object.remove("report_path");
            object.remove("feasibility_path");
            if let Some(outcome) = object.get_mut("outcome").and_then(Value::as_object_mut) {
                outcome.remove("dataset_dir");
            }
            // P08-R06/SV-F16: the trainer's pid is for the local user only.
            // The service already leaves it out for a caller with a
            // principal; this also covers a remote call without one.
            strip_trainer_pids(object);
            // P12: the local paths of a training dry run.
            strip_train_plan_paths(object);
        }
    }
    value["text"] = json!(text);
    Ok(value)
}

/// Remove the local paths of a training dry run (`TrainPlan::request`): the
/// base model's path, the staged dataset files and the job's output and
/// checkpoint directories. `resume_from` is relative and stays.
fn strip_train_plan_paths(object: &mut serde_json::Map<String, Value>) {
    let Some(request) = object.get_mut("request").and_then(Value::as_object_mut) else {
        return;
    };
    request.remove("output_dir");
    request.remove("checkpoint_dir");
    if let Some(model) = request.get_mut("base_model").and_then(Value::as_object_mut) {
        model.remove("path");
    }
    if let Some(dataset) = request.get_mut("dataset").and_then(Value::as_object_mut) {
        dataset.remove("train_items");
        dataset.remove("validation_items");
    }
}

/// Remove trainer pids from a training answer: `pid` of each job record
/// (`jobs[]`, `record`), `pid` events and the `pid` of any event detail.
fn strip_trainer_pids(object: &mut serde_json::Map<String, Value>) {
    if let Some(jobs) = object.get_mut("jobs").and_then(Value::as_array_mut) {
        for job in jobs.iter_mut().filter_map(Value::as_object_mut) {
            job.remove("pid");
        }
    }
    if let Some(record) = object.get_mut("record").and_then(Value::as_object_mut) {
        record.remove("pid");
    }
    if let Some(events) = object.get_mut("events").and_then(Value::as_array_mut) {
        events.retain(|event| event.get("kind").and_then(Value::as_str) != Some("pid"));
        for event in events.iter_mut() {
            if let Some(detail) = event.get_mut("detail").and_then(Value::as_object_mut) {
                detail.remove("pid");
            }
        }
    }
}

/// `ax_intelligence`: one tool, one `action`. The same JSON as `ax intelligence`.
#[cfg(feature = "intelligence")]
async fn intelligence_tool(ax: &mut Ax, params: Value) -> Result<Value, String> {
    let action = params
        .get("action")
        .and_then(Value::as_str)
        .ok_or_else(|| "action is required".to_string())?;
    let args = params.get("args").cloned().unwrap_or_else(|| json!({}));
    ax_intelligence::dispatch::handle_for_root(ax.project_root(), action, &args, Some(ax.db_pool()))
        .await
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

    /// P12: a remote training dry run names no local path.
    #[test]
    fn remote_train_plans_carry_no_local_path() {
        let plan = serde_json::json!({
            "job_id": "job_a",
            "request": {
                "job_id": "job_a",
                "base_model": {"id": "m", "path": "/home/me/models/m"},
                "dataset": {
                    "dataset_version": "ds_a",
                    "train_items": "/home/me/jobs/job_a/inputs/train/items.jsonl",
                    "validation_items": "/home/me/jobs/job_a/inputs/validation/items.jsonl"
                },
                "output_dir": "/home/me/jobs/job_a/output",
                "checkpoint_dir": "/home/me/jobs/job_a/checkpoints",
                "resume_from": "step-1"
            }
        });
        let local = finish_learned_memory(false, "t".into(), plan.clone()).unwrap();
        assert!(local.to_string().contains("/home/me"), "{local}");
        let remote = finish_learned_memory(true, "t".into(), plan).unwrap();
        assert!(!remote.to_string().contains("/home/me"), "{remote}");
        assert_eq!(remote["request"]["resume_from"], "step-1");
        assert_eq!(remote["request"]["dataset"]["dataset_version"], "ds_a");
        assert_eq!(remote["request"]["base_model"]["id"], "m");
        assert_eq!(remote["text"], "t");
    }

    /// P12 decision 3: a deferred operation is `unsupported`, an unknown
    /// action stays `invalid`.
    #[test]
    fn deferred_learned_memory_actions_are_unsupported() {
        use ax_remote_client::capability::DEFERRED_OPERATIONS;
        for deferred in DEFERRED_OPERATIONS {
            let text = format!("unsupported: {}", deferred.message());
            assert_eq!(
                error_code_for("ax_learned_memory", &text),
                Some(ErrorCode::Unsupported),
                "{text}"
            );
        }
        // P12-SV-F02: `doctor` is unsupported, not deferred, and answers
        // the same code.
        for unsupported in ax_remote_client::capability::UNSUPPORTED_OPERATIONS {
            let text = format!("unsupported: {}", unsupported.message());
            assert_eq!(
                error_code_for("ax_learned_memory", &text),
                Some(ErrorCode::Unsupported),
                "{text}"
            );
        }
        assert_eq!(
            error_code_for("ax_learned_memory", "unknown action nope: use status"),
            Some(ErrorCode::Invalid)
        );
    }

    #[test]
    fn remote_training_answers_carry_no_trainer_pid() {
        let mut value = serde_json::json!({
            "jobs": [{"job_id": "job_a", "pid": 4242}],
            "record": {"job_id": "job_a", "pid": 4242},
            "events": [
                {"kind": "pid", "detail": {"pid": 4242}},
                {"kind": "recovered", "detail": {"pid": 4242, "reason": "gone"}},
                {"kind": "metric", "detail": {"name": "loss"}}
            ]
        });
        strip_trainer_pids(value.as_object_mut().expect("object"));
        assert!(!value.to_string().contains("4242"), "{value}");
        assert_eq!(value["events"].as_array().map(Vec::len), Some(2));
        assert_eq!(value["jobs"][0]["job_id"], "job_a");
    }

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
        // P04-R02 added `status`: the reconciliation lookup by operation id.
        let actions = def("ax_remember")["inputSchema"]["properties"]["action"]["enum"].clone();
        assert_eq!(
            actions,
            serde_json::json!(["confirm", "useful", "wrong", "purge", "status"])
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

    /// P03-R05-F03/F04: the tool list is the generated reference, and the
    /// compact bootstrap travels with the instructions.
    #[test]
    fn server_instructions_carry_the_generated_reference_and_the_bootstrap() {
        use ax_policy::instructions::{compact_bootstrap_for, tool_reference, Transport};
        for has_policy in [true, false] {
            let s = server_instructions(has_policy);
            let tools = tool_reference(Transport::Mcp, &built_feature);
            assert_eq!(s.matches(tools.trim_end()).count(), 1);
            let bootstrap = compact_bootstrap_for(&built_feature);
            assert!(s.trim_end().ends_with(bootstrap.trim_end()));
            assert!(s.contains("`ax instructions --transport all`"));
            assert!(!s.contains("- ax_sync after local edits"), "hand list");
        }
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
        for hidden in crate::tool_filter::gated_by_design() {
            assert!(
                !names.contains(&hidden.to_string()),
                "{hidden} must stay opt-in by default"
            );
        }
        assert!(!names.contains(&"ax_files".to_string()));
    }

    /// A typo in `core_tools()` would silently advertise nothing. Pin every core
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
        for name in crate::tool_filter::core_tools() {
            assert!(
                catalog.contains(&name.to_string()),
                "core_tools() names {name}, which is not a real tool (typo?)"
            );
        }
        for name in crate::tool_filter::gated_by_design() {
            assert!(
                catalog.contains(&name.to_string()),
                "gated_by_design() names {name}, which is not a real tool (typo?)"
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
    async fn memory_purge_clears_reply_caches() {
        let _env = crate::test_env::shared().await;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lib.rs"), "pub fn f() {}\n").unwrap();
        let other = tempfile::tempdir().unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        let root = ax.project_root().to_path_buf();
        let other_root = other.path().to_path_buf();
        let usage = sqlx::SqlitePool::connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(std::env::var("AX_USAGE_DB").expect("isolated usage db")),
        )
        .await
        .unwrap();
        let reuse_rows = |project: std::path::PathBuf| {
            let usage = usage.clone();
            async move {
                let (count,): (i64,) =
                    sqlx::query_as("SELECT COUNT(*) FROM mcp_reuse_cache WHERE conversation = ?")
                        .bind(format!("chat\u{1f}{}", ax_usage::project_scope(&project)))
                        .fetch_one(&usage)
                        .await
                        .unwrap();
                count
            }
        };

        for (n, (tool, action)) in [("ax_remember", "purge"), ("ax_memory_manage", "forget")]
            .into_iter()
            .enumerate()
        {
            let secret = format!("rotate the staging key on Fridays, case {n}");
            let stored = ToolHandler::call_tool(
                &mut ax,
                "ax_remember",
                json!({"title": format!("Key rotation {n}"), "body": secret, "kind": "decision"}),
            )
            .await
            .expect("remember");
            let memory = stored["structuredContent"]["id"]
                .as_str()
                .or_else(|| stored["id"].as_str())
                .expect("memory id")
                .to_string();
            // A reply that quoted the memory, in this project and in another one.
            let reply = format!("# Recall\n{secret}\n");
            let mine = ax_usage::stash_project_text(&root, Some("ax_recall"), &reply)
                .await
                .unwrap();
            let theirs = ax_usage::stash_project_text(&other_root, Some("ax_recall"), &reply)
                .await
                .unwrap();
            for (project, cache_id) in [(&root, &mine.id), (&other_root, &theirs.id)] {
                sqlx::query(
                    "INSERT OR REPLACE INTO mcp_reuse_cache
                     (reuse_key, conversation, tool, args_summary, cache_id, body_bytes,
                      original_tokens, files_json, turn, created_at)
                     VALUES (?, ?, 'ax_recall', '{}', ?, 1, 1, '[]', 0, 1)",
                )
                .bind(format!("key-{n}-{cache_id}"))
                .bind(format!("chat\u{1f}{}", ax_usage::project_scope(project)))
                .bind(cache_id)
                .execute(&usage)
                .await
                .unwrap();
            }
            assert_eq!(reuse_rows(root.clone()).await, 1);

            let answer =
                ToolHandler::call_tool(&mut ax, tool, json!({"action": action, "id": memory}))
                    .await
                    .expect("purge");
            let answer = answer.get("structuredContent").unwrap_or(&answer);
            let cleared = &answer["replyCachesCleared"];
            assert!(cleared["contextRows"].as_u64().unwrap() >= 1, "{answer}");
            assert_eq!(cleared["reuseRows"], 1, "{answer}");

            assert!(
                ax_usage::expand_project_cached(&root, &mine.id, 0, None)
                    .await
                    .is_err(),
                "{tool}: the purged memory's reply must be gone"
            );
            assert_eq!(reuse_rows(root.clone()).await, 0, "{tool}");
            let (quoting,): (i64,) = sqlx::query_as(
                "SELECT COUNT(*) FROM mcp_context_cache WHERE project = ? AND body LIKE ?",
            )
            .bind(ax_usage::project_scope(&root))
            .bind(format!("%{secret}%"))
            .fetch_one(&usage)
            .await
            .unwrap();
            assert_eq!(quoting, 0, "{tool}");

            let kept = ax_usage::expand_project_cached(&other_root, &theirs.id, 0, None)
                .await
                .expect("another project's reply survives");
            assert!(kept.text.contains(&secret));
            assert_eq!(reuse_rows(other_root.clone()).await, n as i64 + 1);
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

    /// P01-F306: the server instructions teach the current memory procedure
    /// (trigger, cue, archive depth, confirm) from the shared workflow source,
    /// not the old "store it with ax_remember … auto-injected" wording.
    #[test]
    fn server_instructions_teach_the_shared_memory_procedure() {
        use ax_policy::instructions::{directive_capture, memory_procedure, Transport};
        for has_policy in [true, false] {
            let text = server_instructions(has_policy);
            let memory = memory_procedure(Transport::Mcp);
            assert_eq!(
                text.matches(memory.as_str()).count(),
                1,
                "instructions({has_policy})"
            );
            assert!(text.contains(ax_policy::MEMORY_PROCEDURE_SENTENCE));
            assert!(text.contains(directive_capture(Transport::Mcp).as_str()));
            for old in [
                "Memory vault: when you make a durable decision",
                "auto-injected",
                "Use ax_recall to search past decisions",
            ] {
                assert!(!text.contains(old), "instructions({has_policy}): {old}");
            }
        }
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
        // P05-R06-F14: the seeded text never depends on the machine's
        // Learned Memory setting.
        ax_policy::instructions::sections::set_test_machine_config(Some(None));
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

    #[tokio::test]
    async fn seeding_reads_integrations_and_records_them_on_apply() {
        // P05-R06-F14: the seeded text never depends on the machine's
        // Learned Memory setting.
        ax_policy::instructions::sections::set_test_machine_config(Some(None));
        let dir = tempfile::tempdir().unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        let read = ToolHandler::call_tool(&mut ax, "ax_seeding", json!({"action": "integrations"}))
            .await
            .unwrap();
        assert_eq!(read["integrations"]["recorded"], false, "{read}");
        assert_eq!(read["integrations"]["mode"], "mcp");
        assert!(read["known"]
            .as_array()
            .unwrap()
            .iter()
            .any(|id| id == "claude"));
        // The read action never writes.
        assert!(ToolHandler::call_tool(
            &mut ax,
            "ax_seeding",
            json!({"action": "integrations", "ides": ["cursor"]})
        )
        .await
        .is_err());
        assert!(ToolHandler::call_tool(
            &mut ax,
            "ax_seeding",
            json!({"action": "apply", "ides": ["cursor", "notepad"]})
        )
        .await
        .is_err());
        assert!(!ax_policy::config::integrations(dir.path()).recorded);

        let applied = ToolHandler::call_tool(
            &mut ax,
            "ax_seeding",
            json!({"action": "apply", "ides": ["claude", "codex"], "mode": "cli-only"}),
        )
        .await
        .unwrap();
        assert_eq!(applied["integrations"]["ides"], json!(["claude", "codex"]));
        let saved = ax_policy::config::integrations(dir.path());
        assert!(saved.recorded);
        assert_eq!(saved.mode, ax_policy::config::Mode::CliOnly);
        assert_eq!(saved.ides, vec!["claude".to_string(), "codex".to_string()]);

        let grouped = ToolHandler::call_tool(
            &mut ax,
            "ax_seeding",
            json!({"action": "plan", "enableGroups": ["testing"]}),
        )
        .await
        .unwrap();
        assert!(
            grouped["plan"]["activate"]
                .as_array()
                .unwrap()
                .iter()
                .any(|k| k == "skill:tdd"),
            "{grouped}"
        );
    }

    /// P13 plan decision 4: `list` pages the records the caller may read.
    /// It is a read: any project grant remotely, and a read in the event
    /// source, and it is refused with `prohibited` while learned memory is
    /// off.
    #[tokio::test]
    async fn learned_memory_list_action_answers_and_is_read_only() {
        let list = json!({"action": "list", "limit": 1});
        assert!(!learned_memory_admin(&list));
        assert_eq!(LEARNED_MEMORY_READ_ACTIONS.last(), Some(&"list"));
        assert!(crate::event_source::read_only_call(
            "ax_learned_memory",
            &list
        ));

        let _env = crate::test_env::exclusive().await;
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".ax")).unwrap();
        let _home = crate::test_env::EnvVar::set("AX_HOME_DIR", home.path());
        let dir = tempfile::tempdir().unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();

        let off = ToolHandler::call_tool(&mut ax, "ax_learned_memory", list.clone())
            .await
            .expect_err("off");
        assert_eq!(
            error_code_for("ax_learned_memory", &off),
            Some(ErrorCode::Prohibited),
            "{off}"
        );

        std::fs::write(
            home.path().join(".ax").join("config.json"),
            r#"{"memoryProviders":{"enabled":true,"providers":{"learned":true}}}"#,
        )
        .unwrap();
        let empty = ToolHandler::call_tool(&mut ax, "ax_learned_memory", list.clone())
            .await
            .expect("no store yet");
        assert_eq!(empty["records"], json!([]), "{empty}");
        assert_eq!(empty["next"], Value::Null);

        for id in ["m1", "m2"] {
            sqlx::query(
                "INSERT INTO memories
                   (id, kind, title, body, tags, source, created_at, updated_at,
                    status, enabled, trust_level, instruction_like, author)
                 VALUES (?1, 'decision', ?2, ?3, '[]', 'manual', 10, 10,
                         'active', 1, 'trusted', 0, '')",
            )
            .bind(id)
            .bind(format!("Billing decision {id}"))
            .bind(format!("Invoices for {id} are issued monthly in euros."))
            .execute(ax.db_pool())
            .await
            .unwrap();
        }
        ToolHandler::call_tool(
            &mut ax,
            "ax_learned_memory",
            json!({"action": "consolidate"}),
        )
        .await
        .expect("consolidate");

        // Page by one: every page but the last is full and names the next.
        let mut ids = Vec::new();
        let mut after = Value::Null;
        for _ in 0..10 {
            let page = ToolHandler::call_tool(
                &mut ax,
                "ax_learned_memory",
                json!({"action": "list", "limit": 1, "after": after}),
            )
            .await
            .expect("page");
            assert!(page["text"].is_string(), "{page}");
            assert_eq!(page["limit"], 1);
            assert_eq!(page["hidden"], 0);
            for record in page["records"].as_array().unwrap() {
                ids.push(record["knowledge_id"].as_str().unwrap().to_string());
            }
            after = page["next"].clone();
            if after.is_null() {
                break;
            }
            assert_eq!(page["records"].as_array().map(Vec::len), Some(1));
        }
        assert!(ids.len() >= 2, "{ids:?}");
        let mut sorted = ids.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted, ids, "id order, no repeats");

        // A filter, and arguments that are not valid.
        let active = ToolHandler::call_tool(
            &mut ax,
            "ax_learned_memory",
            json!({"action": "list", "status": "active", "type": "decision"}),
        )
        .await
        .expect("filtered");
        assert!(
            !active["records"].as_array().unwrap().is_empty(),
            "{active}"
        );
        for args in [
            json!({"action": "list", "status": "gone"}),
            json!({"action": "list", "type": "nothing"}),
            json!({"action": "list", "limit": 0}),
            json!({"action": "list", "after": 3}),
        ] {
            let error = ToolHandler::call_tool(&mut ax, "ax_learned_memory", args.clone())
                .await
                .expect_err("invalid");
            assert_eq!(
                error_code_for("ax_learned_memory", &error),
                Some(ErrorCode::Invalid),
                "{args}: {error}"
            );
        }
    }

    /// P14 decision 10 (owner question 7): `train` and its dry run are
    /// `prohibited` on a Replica over the local stdio server and for a remote
    /// caller (remote MCP and REST run the same tool), and while the role
    /// cannot be read (fail closed). No global database, no table or no row
    /// is no replication. `ax learned-memory train` asks the same function.
    #[tokio::test]
    async fn train_is_prohibited_on_a_replica_over_every_transport() {
        use ax_training::service::{REPLICA_REFUSAL_TEXT, ROLE_UNKNOWN_TEXT};

        let _env = crate::test_env::exclusive().await;
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".ax")).unwrap();
        let _home = crate::test_env::EnvVar::set("AX_HOME_DIR", home.path());
        let global = home.path().join(".ax").join("global.db");
        let _global = crate::test_env::EnvVar::set("AX_GLOBAL_DB", &global);
        let dir = tempfile::tempdir().unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();

        assert_eq!(
            replication_role_for_training().await.as_deref(),
            Some(ax_training::service::STANDALONE_ROLE),
            "no global database: no replication"
        );
        let pool = ax_global_db::open_and_init(&global).await.unwrap();
        assert_eq!(
            replication_role_for_training().await.as_deref(),
            Some(ax_training::service::STANDALONE_ROLE),
            "no row: no replication"
        );
        ax_global_db::access::record_local_node(
            &pool,
            "node-r",
            "replica",
            Some("https://primary.example"),
        )
        .await
        .unwrap();
        assert_eq!(
            replication_role_for_training().await.as_deref(),
            Some("replica")
        );

        let calls = [
            json!({"action": "train"}),
            json!({"action": "train", "dryRun": true}),
            json!({"action": "train", "dryRun": true, "version": "ds_x", "seed": 2}),
        ];
        for args in &calls {
            let local = ToolHandler::call_tool(&mut ax, "ax_learned_memory", args.clone())
                .await
                .expect_err("refused on a replica");
            let remote = crate::offline_tool::with_remote_caller(
                crate::offline_tool::remote_submitter(true, true, None),
                "admin-principal".to_string(),
                ToolHandler::call_tool(&mut ax, "ax_learned_memory", args.clone()),
            )
            .await
            .expect_err("refused on a replica, remotely");
            for error in [&local, &remote] {
                assert_eq!(
                    error_code_for("ax_learned_memory", error),
                    Some(ErrorCode::Prohibited),
                    "{args}: {error}"
                );
                assert!(error.contains(REPLICA_REFUSAL_TEXT), "{args}: {error}");
            }
        }
        // Reads and the other actions stay allowed on a Replica (they are
        // refused here only because learned memory is off).
        let status = ToolHandler::call_tool(&mut ax, "ax_learned_memory", json!({}))
            .await
            .expect("status");
        assert!(!status.to_string().contains(REPLICA_REFUSAL_TEXT));

        // The Primary passes the rule: training is then refused for being
        // off, with another text.
        ax_global_db::access::record_local_node(&pool, "node-p", "primary", None)
            .await
            .unwrap();
        pool.close().await;
        let error = ToolHandler::call_tool(
            &mut ax,
            "ax_learned_memory",
            json!({"action": "train", "dryRun": true}),
        )
        .await
        .expect_err("learned memory is off");
        assert!(!error.contains(REPLICA_REFUSAL_TEXT), "{error}");
        assert!(!error.contains(ROLE_UNKNOWN_TEXT), "{error}");

        // A role that cannot be read refuses (fail closed).
        for suffix in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", global.display()));
        }
        std::fs::write(&global, b"this is not a database file at all").unwrap();
        assert_eq!(replication_role_for_training().await, None);
        let error = ToolHandler::call_tool(
            &mut ax,
            "ax_learned_memory",
            json!({"action": "train", "dryRun": true}),
        )
        .await
        .expect_err("unreadable role");
        assert!(error.contains(ROLE_UNKNOWN_TEXT), "{error}");
        assert_eq!(
            error_code_for("ax_learned_memory", &error),
            Some(ErrorCode::Prohibited)
        );

        // A database without the table is no replication.
        std::fs::remove_file(&global).unwrap();
        let empty = ax_global_db::open_pool(&global, true).await.unwrap();
        empty.close().await;
        assert_eq!(
            replication_role_for_training().await.as_deref(),
            Some(ax_training::service::STANDALONE_ROLE)
        );
    }

    /// P14 (AC02): the `text` of every `ax_learned_memory` action, and every
    /// error, holds ids and counts only: a statement of a fixture memory
    /// never appears in it, while the structured answer of an authorised
    /// read may carry it. The call log, the verbose log and the reply cache
    /// keep only that text.
    #[tokio::test]
    async fn learned_memory_text_never_holds_a_statement() {
        const MARK: &str = "zebra-ledger-quarterly";
        let _env = crate::test_env::exclusive().await;
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".ax")).unwrap();
        let _home = crate::test_env::EnvVar::set("AX_HOME_DIR", home.path());
        let _global =
            crate::test_env::EnvVar::set("AX_GLOBAL_DB", home.path().join(".ax").join("global.db"));
        std::fs::write(
            home.path().join(".ax").join("config.json"),
            r#"{"memoryProviders":{"enabled":true,"providers":{"learned":true}}}"#,
        )
        .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        sqlx::query(
            "INSERT INTO memories
               (id, kind, title, body, tags, source, created_at, updated_at,
                status, enabled, trust_level, instruction_like, author)
             VALUES ('m1', 'decision', ?1, ?2, '[]', 'manual', 10, 10,
                     'active', 1, 'trusted', 0, '')",
        )
        .bind(format!("Billing {MARK}"))
        .bind(format!(
            "Invoices follow the {MARK} rule and are issued monthly."
        ))
        .execute(ax.db_pool())
        .await
        .unwrap();
        async fn call(ax: &mut Ax, args: Value) -> Result<Value, String> {
            ToolHandler::call_tool(ax, "ax_learned_memory", args).await
        }
        call(&mut ax, json!({"action": "consolidate"}))
            .await
            .expect("consolidate");
        let page = call(&mut ax, json!({"action": "list"}))
            .await
            .expect("list");
        assert!(
            page.to_string().contains(MARK),
            "the fixture statement is readable in the structured answer: {page}"
        );
        let id = page["records"][0]["knowledge_id"]
            .as_str()
            .expect("a record")
            .to_string();
        call(&mut ax, json!({"action": "dataset_build"}))
            .await
            .expect("dataset_build");
        let datasets = call(&mut ax, json!({"action": "dataset_list"}))
            .await
            .expect("dataset_list");
        let version = datasets["datasets"][0]["dataset_version"]
            .as_str()
            .unwrap_or("ds_none")
            .to_string();

        let args_for = |action: &str| -> Value {
            match action {
                "show" => json!({"action": action, "id": id}),
                "resolve" => {
                    json!({"action": action, "conflictId": "cfl_none", "resolution": "kept"})
                }
                "dataset_show" => json!({"action": action, "version": version, "items": 5}),
                "dataset_validate" | "evaluate" => json!({"action": action, "version": version}),
                "train" => json!({"action": action, "dryRun": true}),
                "train_cancel" => json!({"action": action, "job": "job_none"}),
                "affected" => json!({"action": action, "sourceId": "memory:m1"}),
                other => json!({ "action": other }),
            }
        };
        let mut checked = Vec::new();
        for spec in ax_remote_client::capability::actions::LEARNED_MEMORY_ACTIONS {
            let mut calls = vec![args_for(spec.name)];
            if spec.name == "sweep" {
                calls.insert(0, json!({"action": "sweep", "dryRun": true}));
            }
            for args in calls {
                let text = match call(&mut ax, args.clone()).await {
                    Ok(answer) => answer["text"].as_str().unwrap_or_default().to_string(),
                    Err(error) => error,
                };
                assert!(!text.contains(MARK), "{args}: {text}");
                assert!(!text.contains("Invoices follow"), "{args}: {text}");
            }
            checked.push(spec.name);
        }
        assert!(checked.contains(&"affected") && checked.contains(&"sweep"));
        let affected = call(
            &mut ax,
            json!({"action": "affected", "sourceId": "memory:m1"}),
        )
        .await
        .expect("affected");
        assert!(!affected.to_string().contains(MARK), "ids only: {affected}");
    }

    /// P13 plan decision 2: `instructions` checks every surface the project
    /// selected and writes nothing; paths are relative to the project.
    #[tokio::test]
    async fn seeding_instructions_reports_each_surface() {
        let _env = crate::test_env::shared().await;
        ax_policy::instructions::sections::set_test_machine_config(Some(None));
        let dir = tempfile::tempdir().unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        let agents = dir.path().join("AGENTS.md");
        let _ = std::fs::remove_file(&agents);

        let checked =
            ToolHandler::call_tool(&mut ax, "ax_seeding", json!({"action": "instructions"}))
                .await
                .expect("instructions");
        assert!(!agents.exists(), "instructions writes nothing");
        assert_eq!(checked["action"], "instructions");
        assert!(checked.get("fixed").is_none(), "{checked}");
        let surfaces = checked["surfaces"].as_array().expect("surfaces");
        assert!(!surfaces.is_empty(), "{checked}");
        for surface in surfaces {
            assert!(surface["label"].is_string(), "{surface}");
            assert!(surface["ok"].is_boolean(), "{surface}");
            assert!(surface["issues"].is_array(), "{surface}");
            assert!(surface["optional"].is_boolean(), "{surface}");
        }
        let agents_check = surfaces
            .iter()
            .find(|s| s["label"] == "AGENTS.md")
            .expect("AGENTS.md is a baseline surface");
        assert_eq!(agents_check["ok"], false, "missing: {agents_check}");
        assert_eq!(agents_check["path"], "AGENTS.md");
        assert_eq!(checked["ok"], false);
        let root = dir.path().to_string_lossy().into_owned();
        assert!(!checked.to_string().contains(&root), "{checked}");
        // The state per transport, from discovery.
        for t in ["mcp", "cli", "rest"] {
            assert!(checked["transports"][t]["state"].is_string(), "{checked}");
        }
        assert_eq!(checked["transports"]["cli"]["command"], "ax policy sync");

        // P13-C01 (SV-F01): a repair with `dryRun` writes nothing and
        // answers as `instructions`.
        let dry = ToolHandler::call_tool(
            &mut ax,
            "ax_seeding",
            json!({"action": "repair", "dryRun": true}),
        )
        .await
        .expect("dry-run repair");
        assert!(!agents.exists(), "a dry-run repair writes nothing");
        assert_eq!(dry["action"], "instructions", "{dry}");
        assert_eq!(dry["dryRun"], true, "{dry}");
        assert!(dry.get("fixed").is_none(), "{dry}");
        assert_eq!(dry["surfaces"], checked["surfaces"], "{dry}");

        ToolHandler::call_tool(&mut ax, "ax_seeding", json!({"action": "repair"}))
            .await
            .expect("repair");
        let again =
            ToolHandler::call_tool(&mut ax, "ax_seeding", json!({"action": "instructions"}))
                .await
                .expect("instructions");
        let agents_check = again["surfaces"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["label"] == "AGENTS.md")
            .cloned()
            .expect("AGENTS.md");
        assert_eq!(agents_check["ok"], true, "{again}");

        // Instruction files belong to a project.
        assert!(ToolHandler::call_tool(
            &mut ax,
            "ax_seeding",
            json!({"action": "instructions", "scope": "machine"}),
        )
        .await
        .is_err());
    }

    /// P13 plan decision 2: `repair` creates what is missing and never
    /// replaces a block the user edited; it reports it under `kept`.
    #[tokio::test]
    async fn seeding_repair_never_forces_an_edited_block() {
        let _env = crate::test_env::shared().await;
        ax_policy::instructions::sections::set_test_machine_config(Some(None));
        let dir = tempfile::tempdir().unwrap();
        // An installed project: the instruction files exist before the
        // database. A database without them reads as an install whose user
        // removed them (`history::establish`), which a repair respects.
        ax_policy::seed_ide_agent_workflow(dir.path()).unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        let first = ToolHandler::call_tool(&mut ax, "ax_seeding", json!({"action": "repair"}))
            .await
            .expect("repair");
        assert_eq!(first["forced"], false, "{first}");
        assert_eq!(first["action"], "repair");
        let agents = dir.path().join("AGENTS.md");
        let seeded = std::fs::read_to_string(&agents)
            .unwrap_or_else(|e| panic!("AGENTS.md written: {e}; {first}"));
        let edited = seeded.replace("## ax\n", "## ax\n\nOur team adds a line here.\n");
        assert_ne!(seeded, edited, "the block has its heading");
        std::fs::write(&agents, &edited).unwrap();

        let repaired = ToolHandler::call_tool(&mut ax, "ax_seeding", json!({"action": "repair"}))
            .await
            .expect("repair");
        assert_eq!(repaired["forced"], false);
        assert!(
            repaired["kept"]
                .as_array()
                .unwrap()
                .iter()
                .any(|k| k.as_str().is_some_and(|k| k.starts_with("AGENTS.md ("))),
            "{repaired}"
        );
        assert!(
            !repaired["fixed"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f == "AGENTS.md"),
            "{repaired}"
        );
        assert_eq!(
            std::fs::read_to_string(&agents).unwrap(),
            edited,
            "the edited block is left as it is"
        );
        // A force flag is not an argument of the tool: nothing forces.
        let forced = ToolHandler::call_tool(
            &mut ax,
            "ax_seeding",
            json!({"action": "repair", "force": true}),
        )
        .await
        .expect("repair ignores force");
        assert_eq!(forced["forced"], false);
        assert_eq!(std::fs::read_to_string(&agents).unwrap(), edited);
    }
}

#[cfg(test)]
mod error_and_operation_tests {
    use super::*;

    /// P14-R10-F07: a remote caller never sees the local error of a failed
    /// reply-cache clear (it may name the server's usage database path); a
    /// local caller still does.
    #[test]
    fn a_reply_cache_error_is_fixed_text_for_a_remote_caller() {
        let detail = "unable to open database file: /home/someone/.ax/usage.db";
        let remote = reply_caches_error(detail, true);
        assert_eq!(remote, json!({ "error": REPLY_CACHES_NOT_CLEARED }));
        assert!(!remote.to_string().contains(".ax"), "{remote}");
        let local = reply_caches_error(detail, false);
        assert_eq!(local, json!({ "error": detail }));
    }

    #[test]
    fn known_causes_get_their_taxonomy_code() {
        let cases: &[(&str, &str, Option<ErrorCode>)] = &[
            ("ax_nope", "unknown tool: ax_nope", Some(ErrorCode::Unsupported)),
            ("ax_remember", "body required", Some(ErrorCode::Invalid)),
            ("ax_path", "from and to are required", Some(ErrorCode::Invalid)),
            ("ax_budget", "undo must be true or false", Some(ErrorCode::Invalid)),
            (
                "ax_status",
                "session must contain 1..128 ASCII letters, digits or -_.:",
                Some(ErrorCode::Invalid),
            ),
            (
                "ax_offline",
                "offline import is disabled in ax.json",
                Some(ErrorCode::Disabled),
            ),
            (
                "ax_policy_capture",
                "source cannot be set here",
                Some(ErrorCode::Prohibited),
            ),
            (
                "ax_intelligence",
                r#"{"error":{"code":"budget_exceeded","message":"over"}}"#,
                Some(ErrorCode::Prohibited),
            ),
            (
                "ax_spec_amend",
                "operation id op-1 was already used by ax_spec_plan; use a new id for a different write",
                Some(ErrorCode::Conflict),
            ),
            ("ax_agents", "agent not found: nobody", None),
            ("ax_status", "database is locked", None),
        ];
        for (tool, message, expected) in cases {
            assert_eq!(
                error_code_for(tool, message),
                *expected,
                "{tool}: {message}"
            );
        }
    }

    #[test]
    fn error_data_is_added_only_for_a_known_cause_and_keeps_the_text() {
        let known = error_value("ax_nope", "unknown tool: ax_nope");
        assert_eq!(known["error"], "unknown tool: ax_nope");
        assert_eq!(known[ERROR_DATA_KEY], json!({"code": "unsupported"}));
        let unknown = error_value("ax_status", "database is locked");
        assert_eq!(unknown, json!({"error": "database is locked"}));
    }

    #[test]
    fn an_is_error_reply_maps_to_its_code() {
        let structured = json!({
            "content": [{"type": "text", "text": "Error: unknown tool: ax_nope"}],
            "isError": true,
            "structuredContent": {"error": "unknown tool: ax_nope"},
        });
        assert_eq!(
            reply_error_code("ax_nope", &structured),
            Some(ErrorCode::Unsupported)
        );
        let with_data = json!({
            "content": [{"type": "text", "text": "Error: x"}],
            "isError": true,
            "structuredContent": {"error": "x", "errorData": {"code": "conflict"}},
        });
        assert_eq!(
            reply_error_code("ax_status", &with_data),
            Some(ErrorCode::Conflict)
        );
        let text_only = json!({
            "content": [{"type": "text", "text": "Error: body required"}],
            "isError": true,
        });
        assert_eq!(
            reply_error_code("ax_remember", &text_only),
            Some(ErrorCode::Invalid)
        );
        let unknown = json!({
            "content": [{"type": "text", "text": "Error: database is locked"}],
            "isError": true,
        });
        assert_eq!(reply_error_code("ax_status", &unknown), None);
        let ok = json!({"content": [{"type": "text", "text": "fine"}], "isError": false});
        assert_eq!(reply_error_code("ax_status", &ok), None);
    }

    async fn project() -> (tempfile::TempDir, Ax) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lib.rs"), "pub fn f() {}\n").unwrap();
        let ax = Ax::init(dir.path()).await.unwrap();
        (dir, ax)
    }

    #[tokio::test]
    async fn an_operation_id_makes_a_spec_write_retry_safe_and_findable() {
        let (_dir, mut ax) = project().await;
        let created = ToolHandler::call_tool(
            &mut ax,
            "ax_spec_create",
            json!({
                "projectId": "ax", "specId": "spec-a", "specTitle": "Spec",
                "specBody": "Spec body.", "planId": "plan-a", "planTitle": "Plan",
                "planBody": "Plan body.", "sessionId": "session-1", "turnId": "turn-1"
            }),
        )
        .await
        .unwrap();
        assert_eq!(created["ok"], true, "{created}");
        let plan = json!({
            "projectId": "ax", "specId": "spec-a", "planId": "plan-b",
            "planTitle": "Other plan", "planBody": "Another way.",
            "sessionId": "session-1", "turnId": "turn-2", "operationId": "op-plan-b"
        });
        let first = ToolHandler::call_tool(&mut ax, "ax_spec_plan", plan.clone())
            .await
            .unwrap();
        assert_eq!(first["ok"], true, "{first}");
        assert_eq!(first["operationId"], "op-plan-b");
        assert!(first.get("replayed").is_none(), "{first}");
        let again = ToolHandler::call_tool(&mut ax, "ax_spec_plan", plan.clone())
            .await
            .unwrap();
        assert_eq!(again["ok"], true, "{again}");
        assert_eq!(again["replayed"], true);
        assert_eq!(again["planId"], "plan-b");
        assert_eq!(again["planVersion"], first["planVersion"]);
        let plans: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM plans WHERE id = 'plan-b'")
            .fetch_one(ax.db_pool())
            .await
            .unwrap();
        assert_eq!(plans, 1);
        // Without the id, the same retry is refused by the store, not duplicated.
        let mut bare = plan.clone();
        bare.as_object_mut().unwrap().remove("operationId");
        let refused = ToolHandler::call_tool(&mut ax, "ax_spec_plan", bare)
            .await
            .unwrap();
        assert_ne!(refused["ok"], true, "{refused}");

        let status = ToolHandler::call_tool(
            &mut ax,
            "ax_remember",
            json!({"action": "status", "operationId": "op-plan-b"}),
        )
        .await
        .unwrap();
        assert_eq!(status["status"], "committed", "{status}");
        assert_eq!(status["committed"], true);
        assert_eq!(status["via"], "online");
        assert_eq!(status["eventType"], "ax_spec_plan");
        assert_eq!(status["ids"]["planId"], "plan-b");

        // The same id for a different write is a conflict, never a replay.
        let reused = ToolHandler::call_tool(
            &mut ax,
            "ax_spec_amend",
            json!({"specId": "spec-a", "basedOn": 1, "body": "New body.",
                   "sessionId": "session-1", "turnId": "turn-3", "operationId": "op-plan-b"}),
        )
        .await
        .unwrap_err();
        assert_eq!(
            error_code_for("ax_spec_amend", &reused),
            Some(ErrorCode::Conflict),
            "{reused}"
        );
    }

    #[tokio::test]
    async fn the_status_lookup_covers_remember_unknown_and_bad_ids() {
        let (_dir, mut ax) = project().await;
        let stored = ToolHandler::call_tool(
            &mut ax,
            "ax_remember",
            json!({"body": "Keep the ledger.", "operationId": "op-mem-1"}),
        )
        .await
        .unwrap();
        assert_eq!(stored["id"], "op-mem-1", "{stored}");
        let status = ToolHandler::call_tool(
            &mut ax,
            "ax_remember",
            json!({"action": "status", "operationId": "op-mem-1"}),
        )
        .await
        .unwrap();
        assert_eq!(status["status"], "committed", "{status}");
        assert_eq!(status["eventType"], "memory.created");

        let unknown = ToolHandler::call_tool(
            &mut ax,
            "ax_remember",
            json!({"action": "status", "operationId": "never-written"}),
        )
        .await
        .unwrap();
        assert_eq!(unknown["status"], "unknown", "{unknown}");
        assert_eq!(unknown["committed"], false);

        let bad = ToolHandler::call_tool(
            &mut ax,
            "ax_remember",
            json!({"action": "status", "operationId": "../x"}),
        )
        .await
        .unwrap_err();
        assert_eq!(
            error_code_for("ax_remember", &bad),
            Some(ErrorCode::Invalid)
        );
        let missing = ToolHandler::call_tool(&mut ax, "ax_remember", json!({"action": "status"}))
            .await
            .unwrap_err();
        assert_eq!(
            error_code_for("ax_remember", &missing),
            Some(ErrorCode::Invalid),
            "{missing}"
        );
    }
}

#[cfg(test)]
mod transport_and_id_tests {
    use super::*;
    use ax_offline::{Permissions, Transport, TransportConfig};

    #[test]
    fn the_default_transports_add_nothing_to_preflight() {
        assert_eq!(transports_notice(&TransportConfig::default()), None);
    }

    #[test]
    fn a_forbidden_transport_or_a_new_order_is_named() {
        let no_rest = TransportConfig {
            order: vec![Transport::Mcp, Transport::Cli, Transport::Spool],
            permissions: Permissions {
                rest: false,
                ..Permissions::default()
            },
        };
        let line = transports_notice(&no_rest).expect("a notice");
        assert!(
            line.contains("transport order mcp > cli > offline; forbidden: rest."),
            "{line}"
        );
        assert!(line.contains("Never use a forbidden transport"), "{line}");

        let reordered = TransportConfig {
            order: vec![
                Transport::Cli,
                Transport::Mcp,
                Transport::Rest,
                Transport::Spool,
            ],
            permissions: Permissions::default(),
        };
        let line = transports_notice(&reordered).expect("a notice");
        assert!(
            line.contains("order cli > mcp > rest > offline; forbidden: none."),
            "{line}"
        );

        // A transport its flag forbids is out of the order even when listed.
        let listed = TransportConfig {
            order: Transport::PRIORITY.to_vec(),
            permissions: Permissions {
                spool: false,
                ..Permissions::default()
            },
        };
        let line = transports_notice(&listed).expect("a notice");
        assert!(
            line.contains("order mcp > cli > rest; forbidden: offline."),
            "{line}"
        );

        let nothing = TransportConfig {
            order: Vec::new(),
            permissions: Permissions::NONE,
        };
        let line = transports_notice(&nothing).expect("a notice");
        assert!(
            line.contains("order none; forbidden: mcp, cli, rest, offline."),
            "{line}"
        );
    }

    /// A warning of the transports configuration, such as a project
    /// `ax.json` that is not valid JSON (OD-18: every transport except the
    /// CLI is forbidden until it is fixed), reaches preflight without the
    /// file's path, whatever the effective settings are.
    #[test]
    fn preflight_names_transport_configuration_warnings() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let project_file = root.join("ax.json").display().to_string();
        let quiet = ax_offline::LoadedTransports {
            config: TransportConfig::default(),
            warnings: Vec::new(),
            sources: Vec::new(),
        };
        assert_eq!(transports_preflight_notice(root, &quiet), None);

        let broken = ax_offline::LoadedTransports {
            warnings: vec![format!(
                "{project_file}: not valid JSON; every transport except the CLI is forbidden until it is fixed"
            )],
            ..quiet.clone()
        };
        let line = transports_preflight_notice(root, &broken).expect("a notice");
        assert!(line.starts_with("<ax_transports>"), "{line}");
        assert!(
            line.contains("Configuration warning: ax.json: not valid JSON"),
            "{line}"
        );
        assert!(!line.contains(&project_file), "{line}");
        assert!(!line.contains("transport order"), "{line}");

        let many = ax_offline::LoadedTransports {
            config: TransportConfig {
                order: vec![Transport::Mcp, Transport::Cli, Transport::Spool],
                permissions: Permissions {
                    rest: false,
                    ..Permissions::default()
                },
            },
            warnings: vec![
                "transports.order: adjusted".into(),
                format!("{project_file}: unknown transports key `a`"),
                format!("{project_file}: unknown transports key `b`"),
            ],
            sources: Vec::new(),
        };
        let line = transports_preflight_notice(root, &many).expect("a notice");
        assert!(line.contains("forbidden: rest."), "{line}");
        assert!(
            line.contains(
                "transports.order: adjusted | ax.json: unknown transports key `a` (+1 more)"
            ),
            "{line}"
        );
        assert!(!line.contains(&project_file), "{line}");
    }

    #[test]
    fn the_catalog_names_the_tools_that_take_a_turn_or_agent_chat_id() {
        let turn = ToolHandler::tools_declaring("turnId");
        for name in [
            "ax_spec_create",
            "ax_spec_plan",
            "ax_spec_revise",
            "ax_spec_amend",
            "ax_spec_select",
        ] {
            assert!(turn.iter().any(|t| t == name), "{name}: {turn:?}");
        }
        // `turn` is a recall filter and ax_remember binds the chat's own
        // turn: neither declares a turn id.
        for name in ["ax_remember", "ax_recall", "ax_offline", "ax_preflight"] {
            assert!(!turn.iter().any(|t| t == name), "{name}: {turn:?}");
        }
        // register_chat_session reads `externalChatId` on these two only.
        assert_eq!(
            ToolHandler::tools_declaring("externalChatId"),
            vec!["ax_preflight".to_string(), "ax_session".to_string()]
        );
        let preflight = ToolHandler::declared_arguments("ax_preflight").expect("ax_preflight");
        assert!(preflight.iter().any(|k| k == "prompt"), "{preflight:?}");
        assert_eq!(ToolHandler::declared_arguments("ax_no_such_tool"), None);
    }

    #[tokio::test]
    async fn preflight_names_the_transports_the_project_forbids() {
        let dir = tempfile::tempdir().unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        let quiet =
            ToolHandler::call_tool(&mut ax, "ax_preflight", json!({ "prompt": "defaults" }))
                .await
                .unwrap();
        // A machine file of the developer may restrict transports already.
        let machine_restricts = quiet.get("transports").is_some();

        let config = ax.project_root().join("ax.json");
        let mut value: Value = std::fs::read_to_string(&config)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_else(|| json!({}));
        value["transports"] = json!({ "rest": false });
        std::fs::write(&config, value.to_string()).unwrap();

        let out =
            ToolHandler::call_tool(&mut ax, "ax_preflight", json!({ "prompt": "transports" }))
                .await
                .unwrap();
        let names = |key: &str| -> Vec<String> {
            out["transports"][key]
                .as_array()
                .unwrap_or_else(|| panic!("transports.{key} in {out}"))
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        };
        assert!(names("forbidden").iter().any(|t| t == "rest"), "{out}");
        assert!(!names("order").iter().any(|t| t == "rest"), "{out}");
        let inject = out["inject"].as_str().unwrap_or("");
        assert!(inject.contains("<ax_transports>"), "{inject}");
        if !machine_restricts {
            assert!(
                inject.contains("transport order mcp > cli > offline; forbidden: rest."),
                "{inject}"
            );
            // Nothing configured: preflight stays compact.
            assert!(
                !quiet["inject"]
                    .as_str()
                    .unwrap_or("")
                    .contains("<ax_transports>"),
                "{quiet}"
            );
        }
    }

    #[tokio::test]
    async fn preflight_shows_a_transports_configuration_warning() {
        // Warnings of the developer's machine file would come first.
        let machine = ax_offline::config::user_config_path();
        if !ax_offline::config::load_transports_from(None, machine.as_deref())
            .warnings
            .is_empty()
        {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let mut ax = Ax::init(dir.path()).await.unwrap();
        let config = ax.project_root().join("ax.json");
        let mut value: Value = std::fs::read_to_string(&config)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_else(|| json!({}));
        value["transports"] = json!({ "bogus": true });
        std::fs::write(&config, value.to_string()).unwrap();

        let out = ToolHandler::call_tool(&mut ax, "ax_preflight", json!({ "prompt": "warned" }))
            .await
            .unwrap();
        let inject = out["inject"].as_str().unwrap_or("");
        assert!(inject.contains("<ax_transports>"), "{inject}");
        assert!(
            inject.contains("ax.json: unknown transports key `bogus`"),
            "{inject}"
        );
        let block = inject
            .split("<ax_transports>")
            .nth(1)
            .and_then(|rest| rest.split("</ax_transports>").next())
            .unwrap_or("");
        assert!(
            !block.contains(&ax.project_root().display().to_string()),
            "{block}"
        );
        assert!(
            out["transports"]["warnings"].as_array().is_some_and(|w| w
                .iter()
                .any(|w| w.as_str().is_some_and(|w| w.contains("`bogus`")))),
            "{out}"
        );
    }
}

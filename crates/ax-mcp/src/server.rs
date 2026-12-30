//! MCP stdio server loop.

use serde_json::{json, Value};

use std::path::PathBuf;

use ax_context::directory::{find_nearest_ax_root, is_initialized};

use crate::engine::McpEngine;
use crate::liveness_watchdog::install_main_thread_watchdog;
use crate::ppid_watchdog::spawn_ppid_watchdog;
use crate::proxy::attach_or_spawn;
use crate::tools::{server_instructions, ToolHandler};
use crate::transport::{
    is_notification, StdioTransport, INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND, PARSE_ERROR,
};
use crate::verbose::{
    deliver_local, format_mcp_log_notification, push_error, push_inbound, push_internal, push_line,
    push_outbound, verbose_enabled, with_trace_buffer,
};
use ax_telemetry::telemetry;
use ax_usage::{estimate_savings, spawn_record_mcp_call, McpCallRecord};

/// Result of one MCP JSON-RPC request, plus optional verbose stderr lines.
pub struct RequestOutcome {
    pub result: Result<Value, String>,
    pub verbose_lines: Vec<String>,
    /// The JSON-RPC error code to answer with when `result` is an error.
    pub error_code: i32,
    /// The JSON-RPC error `data`, when the error carries one.
    pub error_data: Option<Value>,
    /// Whether `verbose_lines` may go to the client as `notifications/message`.
    /// A modern request that names no log level gets none.
    pub emit_log_notifications: bool,
}

impl RequestOutcome {
    fn ok(value: Value) -> Self {
        Self::with_lines(Ok(value), Vec::new())
    }

    /// A request that reached its handler: a failure is an internal error.
    fn with_lines(result: Result<Value, String>, verbose_lines: Vec<String>) -> Self {
        Self {
            result,
            verbose_lines,
            error_code: INTERNAL_ERROR,
            error_data: None,
            emit_log_notifications: true,
        }
    }

    /// The request's arguments were rejected before any work ran.
    fn invalid_params(message: String) -> Self {
        Self {
            error_code: INVALID_PARAMS,
            ..Self::with_lines(Err(message), Vec::new())
        }
    }

    fn method_not_found(method: &str) -> Self {
        Self {
            error_code: METHOD_NOT_FOUND,
            ..Self::with_lines(Err(format!("method not found: {method}")), Vec::new())
        }
    }

    /// A modern request named a version this server does not speak.
    fn unsupported_version(requested: &str) -> Self {
        Self {
            error_code: crate::protocol::UNSUPPORTED_PROTOCOL_VERSION,
            error_data: Some(crate::protocol::unsupported_version_data(Some(requested))),
            ..Self::with_lines(
                Err(crate::protocol::UNSUPPORTED_VERSION_MESSAGE.to_string()),
                Vec::new(),
            )
        }
    }
}

/// Resolve indexed project root for MCP: explicit `--path` first, then cwd walk-up.
pub fn resolve_mcp_project_root(explicit: Option<PathBuf>) -> Option<PathBuf> {
    if let Some(p) = explicit {
        if let Some(root) = find_nearest_ax_root(&p) {
            return Some(root);
        }
        if is_initialized(&p) {
            return Some(p);
        }
        return None;
    }
    let cwd = std::env::current_dir().ok()?;
    find_nearest_ax_root(&cwd)
}

pub async fn run_stdio_server(
    explicit_root: Option<PathBuf>,
) -> Result<(), Box<dyn std::error::Error>> {
    let explicit = explicit_root.is_some();
    let project_root = resolve_mcp_project_root(explicit_root);
    if explicit && project_root.is_none() {
        return Err("explicit MCP path does not identify an initialized project".into());
    }
    if let Some(ref root) = project_root {
        repair_hooks_at_startup(root);
        if attach_or_spawn(root).await.is_ok() {
            return Ok(());
        }
    }
    // Serving in this process: load the answer model in the background.
    ax_neural::semantic::answer_model::warm();

    spawn_ppid_watchdog(|| std::process::exit(0));
    let _liveness = install_main_thread_watchdog();

    let mut engine = match project_root {
        Some(root) => {
            McpEngine::start_background_services(&root);
            McpEngine::with_project_root(root)
        }
        None => McpEngine::new(),
    };
    // Lines from stdin on a thread, so the loop can poll the answer model while it waits
    // for the client's answer to a question (see `elicit`).
    let (tx, rx) = std::sync::mpsc::channel::<std::io::Result<String>>();
    std::thread::Builder::new()
        .name("ax-stdin".into())
        .spawn(move || {
            let stdin = std::io::stdin();
            loop {
                let mut line = String::new();
                let read = std::io::BufRead::read_line(&mut stdin.lock(), &mut line);
                let end = matches!(read, Ok(0) | Err(_));
                if tx.send(read.map(|_| line)).is_err() || end {
                    return;
                }
            }
        })?;
    let mut front = crate::elicit::Front::default();
    let mut work: std::collections::VecDeque<Value> = std::collections::VecDeque::new();
    loop {
        // The front's own calls run between client lines; a client line waits only as
        // long as one call (at most `elicit::POLL_WAIT_MS`).
        let line = if work.is_empty() {
            match rx.recv() {
                Ok(line) => Some(line),
                Err(_) => return Ok(()),
            }
        } else {
            match rx.try_recv() {
                Ok(line) => Some(line),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return Ok(()),
            }
        };
        let Some(line) = line else {
            let call = work.pop_front().expect("work is not empty");
            let reply = serve_line(&mut engine, &call).await;
            if let Some(reply) = reply {
                route_engine_reply(&mut front, &mut work, reply)?;
            }
            continue;
        };
        let line = match line {
            Ok(line) if line.is_empty() => return Ok(()),
            Ok(line) => line,
            Err(e) => return Err(e.into()),
        };
        if line.trim().is_empty() {
            continue;
        }
        let msg = match serde_json::from_str::<Value>(line.trim()) {
            Ok(msg) => msg,
            Err(e) => {
                StdioTransport::send_error(None, PARSE_ERROR, &e.to_string())?;
                continue;
            }
        };
        if let Some(outs) = front.on_client(&msg) {
            send_outs(outs, &mut work)?;
            continue;
        }
        // A response the front does not know (no method): nothing to answer.
        if msg.get("method").is_none() {
            continue;
        }
        if let Some(reply) = serve_line(&mut engine, &msg).await {
            route_engine_reply(&mut front, &mut work, reply)?;
        }
    }
}

/// Runs one JSON-RPC request on the engine; the response, or `None` for a notification.
async fn serve_line(engine: &mut McpEngine, msg: &Value) -> Option<Value> {
    let req: crate::transport::JsonRpcRequest = match serde_json::from_value(msg.clone()) {
        Ok(req) => req,
        Err(e) => {
            let _ = StdioTransport::send_error(None, PARSE_ERROR, &e.to_string());
            return None;
        }
    };
    let outcome = handle_request(engine, &req.method, req.params.unwrap_or(Value::Null)).await;
    // Embedded stdio path (no daemon proxy): stderr + log file +
    // MCP logging notifications on stdout for Cursor Output.
    deliver_local(
        &outcome.verbose_lines,
        engine.project_root().map(|p| p.as_path()),
    );
    if outcome.emit_log_notifications {
        for text in &outcome.verbose_lines {
            let _ = StdioTransport::send_notification_line(&format_mcp_log_notification(text));
        }
    }
    if is_notification(&req.id) {
        return None;
    }
    let id = req.id.clone().unwrap_or(Value::Null);
    let response = match outcome.result {
        Ok(value) => crate::transport::JsonRpcResponse {
            jsonrpc: "2.0".to_string(),
            id: Some(id),
            result: Some(value),
            error: None,
        },
        Err(message) => crate::transport::JsonRpcResponse {
            jsonrpc: "2.0".to_string(),
            id: Some(id),
            result: None,
            error: Some(crate::transport::JsonRpcError {
                code: outcome.error_code,
                message,
                data: outcome.error_data,
            }),
        },
    };
    serde_json::to_value(response).ok()
}

/// An engine response goes to the client, unless the front holds it back or answers it.
fn route_engine_reply(
    front: &mut crate::elicit::Front,
    work: &mut std::collections::VecDeque<Value>,
    reply: Value,
) -> std::io::Result<()> {
    match front.on_engine(&reply) {
        Some(outs) => send_outs(outs, work),
        None => send_value(&reply),
    }
}

fn send_outs(
    outs: Vec<crate::elicit::Out>,
    work: &mut std::collections::VecDeque<Value>,
) -> std::io::Result<()> {
    for out in outs {
        match out {
            crate::elicit::Out::Client(msg) => send_value(&msg)?,
            crate::elicit::Out::Engine(msg) => work.push_back(msg),
        }
    }
    Ok(())
}

fn send_value(msg: &Value) -> std::io::Result<()> {
    StdioTransport::send_notification_line(&format!("{msg}\n"))
}

fn repair_hooks_at_startup(root: &std::path::Path) {
    if let Err(e) = ax_sync::repair_git_hooks(root) {
        eprintln!("ax: git hook repair skipped: {e}");
    }
}

pub(crate) fn resolve_request_project_root(engine: &McpEngine) -> Option<PathBuf> {
    engine
        .project_root()
        .cloned()
        .or_else(|| resolve_mcp_project_root(None))
}

/// Answers one JSON-RPC request. A request whose `params._meta` names a
/// protocol version is a modern (stateless) one; anything else is legacy.
pub async fn handle_request(engine: &mut McpEngine, method: &str, params: Value) -> RequestOutcome {
    // `Some(logs)` for a modern request.
    let modern = match crate::protocol::request_version(&params) {
        None => None,
        Some(version) if !crate::protocol::is_modern(version) => {
            return RequestOutcome::unsupported_version(version);
        }
        Some(_) => Some(crate::protocol::wants_logs(&params)),
    };
    if modern.is_some() {
        if let Some(client) = crate::protocol::client_name(&params) {
            engine.policy_sessions().set_client_name(client);
        }
        // The handshake and `ping` do not exist in the stateless era.
        if matches!(method, "initialize" | "notifications/initialized" | "ping") {
            return RequestOutcome::method_not_found(method);
        }
    }
    // Boxed: the dispatch future is large, and callers that nest it (the
    // daemon, the remote server, tests) would otherwise carry it on the stack.
    let mut outcome = Box::pin(dispatch(engine, method, params, modern.is_some())).await;
    if let Some(logs) = modern {
        if let Ok(value) = outcome.result.as_mut() {
            if !value.is_null() {
                crate::protocol::mark_complete(value);
            }
        }
        outcome.emit_log_notifications = logs;
    }
    outcome
}

tokio::task_local! {
    /// Set for a read that ax-admin makes with the admin key (SPEC-11 U7,
    /// Q11-11): its polling is not project activity, so it writes no MCP call
    /// row and no session event to usage.db, and no verbose log line.
    static UNRECORDED: bool;
}

/// Runs `call` with its activity recorded or, with `unrecorded`, not.
pub async fn recording<F: std::future::Future>(unrecorded: bool, call: F) -> F::Output {
    UNRECORDED.scope(unrecorded, call).await
}

/// Whether this call's activity is recorded (see [`recording`]).
fn recorded() -> bool {
    !UNRECORDED
        .try_with(|unrecorded| *unrecorded)
        .unwrap_or(false)
}

async fn dispatch(
    engine: &mut McpEngine,
    method: &str,
    params: Value,
    modern: bool,
) -> RequestOutcome {
    let project_root = resolve_request_project_root(engine);
    let has_policy = project_root
        .as_ref()
        .map(|p| ax_policy::policy_tools_enabled(p.as_path()))
        .unwrap_or(false);

    match method {
        "initialize" => {
            let client = params
                .pointer("/clientInfo/name")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            engine.policy_sessions().begin(client);
            RequestOutcome::ok(json!({
            "protocolVersion": crate::protocol::negotiate_legacy(
                params.get("protocolVersion").and_then(Value::as_str),
            ),
            "capabilities": { "tools": {} },
            "serverInfo": {
                "name": "ax",
                "version": env!("CARGO_PKG_VERSION"),
                "commit": crate::build_info::COMMIT,
                "builtAt": crate::build_info::local_time(crate::build_info::built_at_ms()),
                "builtAtMs": crate::build_info::built_at_ms(),
                "icons": [{
                    "src": concat!("data:image/png;base64,", include_str!("../assets/ax-icon.png.b64")),
                    "mimeType": "image/png",
                    "sizes": ["128x128"]
                }]
            },
            "instructions": server_instructions(has_policy),
            }))
        }
        "server/discover" => RequestOutcome::ok(crate::protocol::discover_result(
            &server_instructions(has_policy),
        )),
        "tools/list" => {
            let mut tools = ToolHandler::list_tools_for(has_policy, engine.tool_allowlist());
            if modern {
                crate::protocol::mark_cacheable(&mut tools);
            }
            RequestOutcome::ok(tools)
        }
        "tools/call" => {
            let (name, mut args) = match called_tool(engine.is_remote(), &params) {
                Ok(call) => call,
                Err(message) => return RequestOutcome::invalid_params(message),
            };
            if engine.is_remote() && name == "ax_policy_index" && args.is_object() {
                // Private fields a caller sent are gone (`public_args`), so this
                // one is the server's: a remote restore stays in the project.
                args[crate::tools::PROJECT_ONLY] = json!(true);
            }
            if engine.is_remote() && name == "ax_session" && args.is_object() {
                // A remote caller does not work in this checkout: a turn it
                // keeps takes its branch, files and commits from what it says.
                args[crate::tools::REMOTE_ARG] = json!(true);
            }
            if let Some(root) = project_root.as_deref() {
                if let Err(message) = crate::request_context::validate(root, &args) {
                    return RequestOutcome::invalid_params(message);
                }
            }
            // F-033: a chat without a project still gets its global and
            // personal policy and memories, marked as having no project. A
            // remote server always serves a project.
            if project_root.is_none() && !engine.is_remote() && name == "ax_preflight" {
                let result = crate::projectless::preflight(&args)
                    .await
                    .map(|value| wrap_call_tool_result(value, false));
                return RequestOutcome::with_lines(result, Vec::new());
            }
            // An observer's reads leave no trace: they are not AX activity.
            let verbose = recorded()
                && verbose_enabled(project_root.as_deref())
                && crate::event_source::records_activity(engine.event_source(), &name, &args);
            if verbose {
                // Resolved once per call; remote callers never get the host's Cursor session.
                let session = if engine.is_remote() {
                    None
                } else {
                    crate::verbose::active_session_id()
                };
                let (result, verbose_lines) = with_trace_buffer(session, async {
                    call_tool_and_wrap(engine, &name, args, project_root.as_deref(), true).await
                })
                .await;
                RequestOutcome::with_lines(result, verbose_lines)
            } else {
                let result =
                    call_tool_and_wrap(engine, &name, args, project_root.as_deref(), false).await;
                RequestOutcome::with_lines(result, Vec::new())
            }
        }
        "notifications/initialized" => RequestOutcome::ok(Value::Null),
        _ => RequestOutcome::method_not_found(method),
    }
}

/// The tool a `tools/call` runs and its public arguments.
///
/// `ax_tool` running a tool is that tool's call from here on (`any_tool`), so
/// the server-owned keys are stripped from the arguments the tool gets, and
/// every later check sees the tool's own name. Never for a remote caller,
/// whose rights the remote server decided by the name it sent.
fn called_tool(remote: bool, params: &Value) -> Result<(String, Value), String> {
    let name = params
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let args = params.get("arguments").cloned().unwrap_or(Value::Null);
    let (name, args) = crate::any_tool::unwrap(remote, name, args)?;
    Ok((name, crate::request_context::public_args(args)))
}

/// Private args key: what this connection's agent already received.
pub(crate) const SESSION_ARG: &str = "__axSession";
/// Private result key: bodies preflight sent this time. Stripped before the reply.
pub(crate) const DELIVERED_KEY: &str = "__axDelivered";

fn policy_session_ttl() -> std::time::Duration {
    std::env::var("AX_POLICY_SESSION_TTL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .map(std::time::Duration::from_secs)
        .unwrap_or(crate::policy_session::DEFAULT_TTL)
}

fn attach_policy_session(engine: &mut McpEngine, mut args: Value) -> Value {
    let chat = args
        .get(crate::tools::CHAT_ARG)
        .and_then(Value::as_str)
        .map(str::to_string);
    // Bodies are only withheld for the caller that passes back the marker of
    // the context they went to (`ctx`); see policy_session::AgentContext.
    let ctx = args.get("ctx").and_then(Value::as_str).map(str::to_string);
    let reset_after = engine
        .project_root()
        .and_then(|root| ax_usage::context_reset::last_reset_ms(root));
    let view = engine.policy_sessions().view_context(
        chat.as_deref(),
        ctx.as_deref(),
        std::time::Instant::now(),
        policy_session_ttl(),
        reset_after,
    );
    if !args.is_object() {
        args = json!({});
    }
    args[SESSION_ARG] = json!({
        "client": view.client_name,
        "delivered": view.delivered,
        "ctx": view.ctx_id,
        "ctxKnown": view.known,
        "connectionDelivered": view.connection_delivered,
        "shownOnce": view.shown_once,
        "reset": args.get("__axContextReset").and_then(Value::as_bool).unwrap_or(false),
    });
    args
}

pub(crate) fn record_policy_delivery(engine: &mut McpEngine, mut value: Value) -> Value {
    value = record_shown_once(engine, value);
    let Some(obj) = value.as_object_mut() else {
        return value;
    };
    let ctx = obj
        .remove(CTX_KEY)
        .and_then(|v| v.as_str().map(str::to_string));
    let Some(delivered) = obj.remove(DELIVERED_KEY) else {
        return value;
    };
    let pairs: Vec<(String, u64)> = delivered
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|pair| Some((pair.get(0)?.as_str()?.to_string(), pair.get(1)?.as_u64()?)))
        .collect();
    match ctx {
        Some(ctx) => engine.policy_sessions().record_context(&ctx, pairs),
        None => engine.policy_sessions().record(pairs),
    }
    value
}

/// Private result key: notices preflight showed that appear once per session.
pub(crate) const SHOWN_ONCE_KEY: &str = "__axShownOnce";
/// Private result key: the context marker the delivered bodies belong to.
pub(crate) const CTX_KEY: &str = "__axCtx";

pub(crate) fn record_shown_once(engine: &mut McpEngine, mut value: Value) -> Value {
    if let Some(names) = value
        .as_object_mut()
        .and_then(|obj| obj.remove(SHOWN_ONCE_KEY))
    {
        let names: Vec<String> = names
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|n| n.as_str().map(str::to_string))
            .collect();
        engine.policy_sessions().mark_shown(names);
    }
    value
}

/// Whether the caller asked for the answer as data: `ax_history` with
/// `format: "json"`. Such an answer is returned whole, never as a cache stub.
fn asks_for_data(name: &str, args: &Value) -> bool {
    name == "ax_history" && args.get("format").and_then(Value::as_str) == Some("json")
}

#[cfg(test)]
static TOOL_RUNS: std::sync::Mutex<Vec<(PathBuf, String)>> = std::sync::Mutex::new(Vec::new());

/// How often `tool` really ran (not served from the reuse cache) for `root`.
#[cfg(test)]
pub(crate) fn tool_runs(root: &std::path::Path, tool: &str) -> usize {
    let runs = TOOL_RUNS.lock().unwrap_or_else(|e| e.into_inner());
    runs.iter().filter(|(r, t)| r == root && t == tool).count()
}

/// The chat this call belongs to, remembered as the connection's current chat.
fn resolve_chat(engine: &mut McpEngine, name: &str, args: &Value) -> String {
    use crate::chat_session::{mint_session, resolve_session, CallKind};
    let kind = if name == "ax_preflight" {
        CallKind::Preflight
    } else {
        CallKind::Tool
    };
    let chat = resolve_session(
        kind,
        ax_usage::session_from_args(args),
        engine
            .project_root()
            .filter(|_| !engine.is_remote())
            .and_then(|root| {
                let window = args.get("window_id").and_then(Value::as_str)?;
                ax_usage::read_bound_cursor_session(root, window, ax_usage::HOOK_SESSION_MAX_AGE)
            }),
        engine.policy_sessions().connection_session().as_deref(),
        mint_session,
    );
    engine.policy_sessions().remember_session(&chat);
    chat
}

fn with_chat(mut args: Value, chat: &str) -> Value {
    if !args.is_object() {
        args = json!({});
    }
    args[crate::tools::CHAT_ARG] = json!(chat);
    args
}

/// Shared transport/embedded context lifecycle after ownership validation.
pub(crate) fn prepare_call_args(
    engine: &mut McpEngine,
    name: &str,
    mut args: Value,
) -> (Value, String, String) {
    let conversation = resolve_chat(engine, name, &args);
    let (epoch, reset) = engine.policy_sessions().observe_context(
        args.get("context_epoch").and_then(Value::as_str),
        args.get("context_reset")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    );
    if !args.is_object() {
        args = json!({});
    }
    if reset {
        args.as_object_mut().map(|m| m.remove("known_context"));
    }
    let namespace = engine
        .policy_sessions()
        .context_namespace()
        .unwrap_or_default();
    let graph_conversation = format!("{conversation}:epoch:{epoch}:instance:{namespace}");
    args["__axEpoch"] = json!(epoch);
    args["__axContextReset"] = json!(reset);
    args["__axGraphChat"] = json!(graph_conversation);
    let args = with_chat(args, &conversation);
    let args = if matches!(name, "ax_preflight" | "ax_skill") {
        attach_policy_session(engine, args)
    } else if name == "ax_bridge" {
        // The bridge agent is the connection's client, never an argument.
        let mut args = args;
        args[crate::bridge_tool::CLIENT_ARG] = json!(engine.policy_sessions().client_name());
        args
    } else if name == crate::any_tool::NAME {
        // Its list is of the tools this caller's `tools/list` leaves out, so it
        // gets the caller's catalog, as that request had it.
        let mut args = args;
        args[crate::any_tool::CATALOG_ARG] = json!(engine.tools_setting());
        args
    } else {
        args
    };
    (args, conversation, graph_conversation)
}

/// Run one tool, wrap the reply for MCP, and log the call with its token
/// savings estimate via `spawn_record_mcp_call`.
async fn call_tool_and_wrap(
    engine: &mut McpEngine,
    name: &str,
    args: Value,
    project_root: Option<&std::path::Path>,
    verbose: bool,
) -> Result<Value, String> {
    // The remote server reads the chat and cache ids it issued out of the lean
    // payload, so it gets that payload and drops it itself just before sending
    // (`strip_for_text_only_client`).
    let mode = match client_structured_mode(engine) {
        StructuredMode::TextOnly if engine.is_remote() => StructuredMode::Lean,
        mode => mode,
    };
    let mut wrapped =
        call_tool_and_wrap_as(engine, name, args, project_root, verbose, mode).await?;
    if mode == StructuredMode::TextOnly {
        // Cache-hit, cache-stub and error replies build their own payload.
        if let Some(reply) = wrapped.as_object_mut() {
            reply.remove("structuredContent");
        }
    }
    Ok(wrapped)
}

/// The reply shape for the client on the active connection.
fn client_structured_mode(engine: &mut McpEngine) -> StructuredMode {
    let choice = std::env::var("AX_MCP_STRUCTURED").ok();
    structured_mode(
        engine.policy_sessions().client_name(),
        render_full(),
        choice.as_deref(),
    )
}

/// Last step of the remote transport: after the server has recorded the ids in
/// a reply, a text-only client gets it without `structuredContent`.
pub(crate) fn strip_for_text_only_client(engine: &mut McpEngine, reply: &mut Value) {
    if client_structured_mode(engine) == StructuredMode::TextOnly {
        if let Some(reply) = reply.as_object_mut() {
            reply.remove("structuredContent");
        }
    }
}

async fn call_tool_and_wrap_as(
    engine: &mut McpEngine,
    name: &str,
    args: Value,
    project_root: Option<&std::path::Path>,
    verbose: bool,
    mode: StructuredMode,
) -> Result<Value, String> {
    // handle_request already removed private keys and validated the arguments.
    let request_started = std::time::Instant::now();
    let transport = engine.transport();
    let policy = prepare_engine_for(engine, name).await?;
    // Whether this call is AX activity. A monitoring client's reads
    // (`EventSource::Observer`) write no call log row, session event,
    // transcript note or telemetry; its operations are recorded as usual.
    // An observer's reads (main) and an ax-admin read with the admin key
    // (SPEC-11 U7) leave no trace.
    let records =
        recorded() && crate::event_source::records_activity(engine.event_source(), name, &args);
    if verbose {
        push_inbound(name, &args);
    }
    // Calls from ax-admin and upkeep tools reach no agent: logged, never counted.
    let admin_client = engine.policy_sessions().client_name() == "ax-admin";
    let internal = ax_usage::is_internal_tool(name) || admin_client;
    let request_preview = ax_usage::request_preview_of(&args);
    // The user prompt the call carries and the earlier call a follow-up continues.
    let links = ax_usage::call_links::links_from_args(name, &args);
    let started = std::time::Instant::now();
    let (args, conversation, graph_conversation) = prepare_call_args(engine, name, args);
    let whole_reply = admin_client || asks_for_data(name, &args);
    let session_write = name == "ax_session"
        && matches!(
            args.get("action").and_then(Value::as_str),
            Some("add" | "update" | "compact" | "clear")
        );
    let args = match name {
        "ax_preflight" => {
            // A follow-up for the answer model's step (`modelJob`) finishes the same
            // turn: it is not counted again.
            let turns = if args.get("modelJob").is_some() {
                engine.turns().count(&conversation)
            } else {
                engine.turns().on_preflight(&conversation)
            };
            let mut args = with_chat(args, &conversation);
            args[crate::tools::TURNS_ARG] = json!(turns);
            args
        }
        "ax_session" | "ax_durable" | "ax_track" => with_chat(args, &conversation),
        _ => args,
    };
    let reuse_root =
        project_root.filter(|_| ax_usage::reuse_enabled() && ax_usage::reuse_cacheable(name));
    if let Some(root) = reuse_root {
        if let Some(hit) = confirmed_reuse_hit(engine, root, &graph_conversation, name, &args).await
        {
            let (wrapped, text, _sent, avoided) = reuse_hit_reply(&hit);
            // A failed hit counter only under-reports savings; the reply is already decided.
            let _ = ax_usage::reuse_record_hit(root, &hit.key, avoided).await;
            if verbose {
                push_outbound(name, &wrapped, false, started.elapsed().as_millis() as i64);
            }
            if records {
                spawn_record_mcp_call(McpCallRecord {
                    tool: name.to_string(),
                    project: project_root.map(|p| p.display().to_string()),
                    response_chars: sent_text(&wrapped).chars().count() as i64,
                    response_tokens_est: ax_usage::count_tokens(&sent_text(&wrapped)) as i64,
                    counterfactual_files: None,
                    counterfactual_exact_files: None,
                    counterfactual_tokens_est: Some(hit.original_tokens),
                    tokens_saved_est: Some(avoided),
                    duration_ms: Some(started.elapsed().as_millis() as i64),
                    ok: true,
                    savings_eligible: true,
                    response_preview: Some(text),
                    counterfactual_preview: None,
                    transport: transport.into(),
                    internal,
                    request_preview: request_preview.clone(),
                    session_id: Some(conversation.clone()),
                    prompt: links.prompt.clone(),
                    follow_up: links.follow_up.clone(),
                    noise_ratio: None,
                    inject_items: None,
                });
            }
            return Ok(wrapped);
        }
    }
    let reuse_args = reuse_root.map(|_| args.clone());
    // The index as it is before the tool runs. A sync that lands while the
    // tool runs then makes the stored reply look older than the index (a
    // miss), never newer (a stale hit).
    let reuse_index = match reuse_root {
        Some(_) => project_index_view(engine).await.ok(),
        None => None,
    };
    #[cfg(test)]
    if let Some(root) = project_root {
        TOOL_RUNS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((root.to_path_buf(), name.to_string()));
    }
    engine.wait_for_catch_up(name).await;
    // Calls on one engine run one at a time: they share its single Ax handle.
    let result = {
        // Time spent queued behind another call on this engine, per tool.
        let queued = std::time::Instant::now();
        let mut guard = engine.lock_ax().await;
        crate::perf::record_since(&format!("tool.{name}.engine_wait"), queued);
        if let Some(ax) = guard.as_mut() {
            ToolHandler::call_tool(ax, name, args).await
        } else {
            Err("ax not initialized".to_string())
        }
    };
    if session_write && result.is_ok() {
        engine.turns().on_write(&conversation);
    }
    if let (true, Ok(value)) = (records, result.as_ref()) {
        if name != "ax_durable" && !conversation.is_empty() {
            let summary: String = tool_result_text(value).chars().take(160).collect();
            if let Some(root) = project_root {
                // Recording failures only omit optional transcript diagnostics.
                let _ =
                    ax_usage::note_project_tool_if_open(root, &conversation, name, &summary).await;
            }
        }
    }
    // Record in memory only; the background flush persists the queue off this task.
    if records {
        if let Ok(mut t) = telemetry().lock() {
            t.record_usage("mcp_tool", name, result.is_ok(), None);
        }
        ax_telemetry::trigger_background_flush();
    }
    let result = result.map(|value| record_policy_delivery(engine, value));
    let result = result.map(|value| engine.note_catch_up(name, value));
    let result = result.map(|value| policy.annotate(value));
    let result = result.map(|value| annotate_performance(name, value));
    crate::perf::record_since(&format!("tool.{name}"), request_started);
    let duration_ms = started.elapsed().as_millis() as i64;
    let project = project_root.map(|p| p.display().to_string());
    match &result {
        Ok(value) => {
            if verbose {
                push_internal(name, value);
            }
            let text = tool_result_text(value);
            // Savings measurement always runs against the FULL value so
            // counterfactual file detection stays accurate even though the
            // wire payload below is leaner.
            let est = estimate_savings(name, value, &text, project_root);
            let full = mode == StructuredMode::Full;
            let structured = structured_payload(mode, name, value);
            let pending = project_root
                .map(ax_sync::global_pending_files)
                .unwrap_or_default();
            let annotated = crate::staleness::annotate_reply(name, &text, value, &pending);
            let is_error = value
                .get("isError")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if let (Some(root), Some(reuse_args)) = (reuse_root, reuse_args.as_ref()) {
                if !is_error {
                    if let Some(index) = reuse_index.as_ref() {
                        // A failed store only costs a future hit; this reply is unaffected.
                        let _ = ax_usage::reuse_store(
                            root,
                            &graph_conversation,
                            name,
                            reuse_args,
                            &annotated,
                            index,
                        )
                        .await;
                    }
                }
            }
            // A page in ax-admin needs the whole answer and holds no agent context to keep
            // small: a stub would cost it one ax_expand round trip per 12,000 characters.
            // So does a program that asked for the answer as data (`format: "json"`): a
            // stub kept the first lines of the JSON and dropped the structured part, so
            // the caller had to page the text back together to get one day's commits.
            let cached = if whole_reply {
                ax_usage::CacheOutcome::Passthrough
            } else {
                ax_usage::cache_project_reply(project_root, name, &annotated).await
            };
            let (model_text, structured, hint, _, _, tokens_saved) = match &cached {
                ax_usage::CacheOutcome::Stubbed {
                    text: stub,
                    id,
                    original_tokens,
                    sent_tokens,
                    removed_tokens,
                } => {
                    if let Some(line) = ax_usage::format_context_store_line(
                        crate::verbose::trace_session().as_deref(),
                        id,
                        *original_tokens,
                        *sent_tokens,
                        *removed_tokens,
                    ) {
                        push_line(line);
                    }
                    let saved = if est.savings_eligible {
                        est.tokens_saved_est.saturating_add(*removed_tokens)
                    } else {
                        est.tokens_saved_est
                    };
                    (
                        stub.clone(),
                        Some(json!({
                            "contextCacheId": id,
                            "originalTokens": original_tokens,
                            "sentTokens": sent_tokens,
                            "removedTokens": removed_tokens,
                            "tokenMeasurement": if ax_usage::tokenizer_available() { "o200k_base" } else { "estimate" },
                        })),
                        None,
                        *sent_tokens,
                        stub.chars().count() as i64,
                        saved,
                    )
                }
                ax_usage::CacheOutcome::Passthrough => {
                    let model_text = annotated.clone();
                    (
                        model_text.clone(),
                        structured,
                        token_budget_hint(name, est.response_tokens_est),
                        est.response_tokens_est,
                        model_text.chars().count() as i64,
                        est.tokens_saved_est,
                    )
                }
            };
            let text_source = json!({ "text": model_text });
            let wrapped = wrap_call_tool_result_parts(
                &text_source,
                structured,
                value
                    .get("isError")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                hint,
            );
            if verbose {
                push_outbound(name, &wrapped, full, duration_ms);
            }
            // The log counts exactly what the agent gets: the text with any
            // token-budget hint appended, measured after wrapping.
            let sent = sent_text(&wrapped);
            let (response_chars, response_tokens) = (
                sent.chars().count() as i64,
                ax_usage::count_tokens(&sent) as i64,
            );
            let cache_id = match &cached {
                ax_usage::CacheOutcome::Stubbed { id, .. } => Some(id.clone()),
                ax_usage::CacheOutcome::Passthrough => None,
            };
            if records {
                ax_usage::spawn_note_session_event(
                    Some(conversation.clone()),
                    name.to_string(),
                    annotated,
                    cache_id,
                    project_root.map(std::path::Path::to_path_buf),
                );
                spawn_record_mcp_call(McpCallRecord {
                    tool: name.to_string(),
                    project,
                    response_chars,
                    response_tokens_est: response_tokens,
                    counterfactual_files: if est.savings_eligible {
                        Some(est.counterfactual_files)
                    } else {
                        None
                    },
                    counterfactual_exact_files: if est.savings_eligible {
                        Some(est.counterfactual_exact_files)
                    } else {
                        None
                    },
                    counterfactual_tokens_est: if est.savings_eligible {
                        Some(est.counterfactual_tokens_est)
                    } else {
                        None
                    },
                    tokens_saved_est: if est.savings_eligible {
                        Some(tokens_saved)
                    } else {
                        None
                    },
                    duration_ms: Some(duration_ms),
                    ok: !is_error,
                    savings_eligible: est.savings_eligible,
                    response_preview: est.response_preview.clone(),
                    counterfactual_preview: est.counterfactual_preview.clone(),
                    transport: transport.into(),
                    internal,
                    request_preview: request_preview.clone(),
                    session_id: Some(conversation.clone()),
                    prompt: links.prompt.clone(),
                    follow_up: links.follow_up.clone(),
                    noise_ratio: ax_usage::call_links::noise_ratio_of(value),
                    inject_items: ax_usage::preflight_quality::manifest_json(name, &sent),
                });
            }
            Ok(wrapped)
        }
        Err(msg) => {
            if verbose {
                push_error(name, msg);
            }
            let err_val = json!({ "error": msg });
            let reply = wrap_call_tool_result(err_val, true);
            let text = sent_text(&reply);
            if records {
                spawn_record_mcp_call(McpCallRecord {
                    tool: name.to_string(),
                    project,
                    response_chars: text.chars().count() as i64,
                    response_tokens_est: ax_usage::count_tokens(&text) as i64,
                    counterfactual_files: None,
                    counterfactual_exact_files: None,
                    counterfactual_tokens_est: None,
                    tokens_saved_est: None,
                    duration_ms: Some(duration_ms),
                    ok: false,
                    savings_eligible: false,
                    response_preview: if text.is_empty() {
                        None
                    } else {
                        Some(ax_usage::truncate_utf8(&text, ax_usage::PREVIEW_MAX_BYTES))
                    },
                    counterfactual_preview: None,
                    transport: transport.into(),
                    internal,
                    request_preview: request_preview.clone(),
                    session_id: Some(conversation.clone()),
                    prompt: links.prompt.clone(),
                    follow_up: links.follow_up.clone(),
                    noise_ratio: None,
                    inject_items: None,
                });
            }
            Ok(reply)
        }
    }
}

/// The text an agent gets from a `tools/call` reply: every text part of
/// `content`, joined as a client shows them.
pub(crate) fn sent_text(wrapped: &Value) -> String {
    wrapped["content"]
        .as_array()
        .map(|parts| {
            parts
                .iter()
                .filter_map(|p| p["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

/// MCP `tools/call` must return `{ content: [{ type, text }], structuredContent?, isError? }`.
/// Raw JSON objects are invisible in strict clients (VS Code / Antigravity) and may not reach the model.
fn wrap_call_tool_result(value: Value, is_error: bool) -> Value {
    let structured = Some(value.clone());
    wrap_call_tool_result_parts(&value, structured, is_error, None)
}

/// Build the MCP `tools/call` envelope from an explicit text source and an
/// optional structured payload. `content.text` is what strict clients (and
/// Cursor) feed the model; `structuredContent` is machine-readable metadata for
/// clients that consume it. Passing `structured = None` omits it entirely so a
/// text-authoritative response is not duplicated on the wire.
/// The project index as one generation row. The engine lock is held only to
/// read it; per-file hashes are loaded later, for the files a reply cites.
async fn project_index_view(engine: &McpEngine) -> Result<ax_usage::IndexView, String> {
    let pool = {
        let guard = engine.lock_ax().await;
        let ax = guard.as_ref().ok_or("ax not initialized")?;
        ax.db_pool().clone()
    };
    ax_usage::IndexView::of_project(&pool).await
}

/// A stored reply whose cited files are unchanged on disk, and whose index is unchanged.
async fn confirmed_reuse_hit(
    engine: &McpEngine,
    root: &std::path::Path,
    conversation: &str,
    name: &str,
    args: &Value,
) -> Option<ax_usage::ReuseHit> {
    let candidate = ax_usage::reuse_lookup(root, conversation, name, args).await?;
    let current = project_index_view(engine).await.ok()?;
    ax_usage::index_matches(&candidate, &current)
        .await
        .then_some(candidate.hit)
}

/// Wire reply for a reuse hit: (wrapped value, text, sent tokens, tokens avoided).
fn reuse_hit_reply(hit: &ax_usage::ReuseHit) -> (Value, String, i64, i64) {
    let text = ax_usage::render_hit(hit);
    let sent = ax_usage::count_tokens(&text) as i64;
    let avoided = hit.original_tokens.saturating_sub(sent);
    let structured = json!({
        "contextCacheHit": hit.id,
        "originalTokens": hit.original_tokens,
        "sentTokens": sent,
        "tokensAvoided": avoided,
    });
    let wrapped =
        wrap_call_tool_result_parts(&json!({ "text": text }), Some(structured), false, None);
    (wrapped, text, sent, avoided)
}

fn wrap_call_tool_result_parts(
    text_source: &Value,
    structured: Option<Value>,
    is_error: bool,
    hint: Option<String>,
) -> Value {
    let mut text = tool_result_text(text_source);
    if let Some(hint) = hint {
        text.push_str("\n\n");
        text.push_str(&hint);
    }
    let mut out = json!({
        "content": [{ "type": "text", "text": text }],
        "isError": is_error,
    });
    if let Some(mut structured) = structured {
        if let Some(obj) = structured.as_object_mut() {
            obj.retain(|_, value| !value.is_null());
        }
        if structured.as_object().is_none_or(|obj| !obj.is_empty()) {
            out["structuredContent"] = structured;
        }
    }
    out
}

/// How much `structuredContent` a reply carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StructuredMode {
    /// The whole result object (`AX_MCP_FULL=1`).
    Full,
    /// Counts and machine-actionable fields; bodies only in `content.text`.
    Lean,
    /// No `structuredContent` at all: `content.text` is the reply.
    TextOnly,
}

/// Clients that hand the model `structuredContent` in place of `content.text`
/// when both are present. With the lean payload such a client's model sees
/// "matchedRules: 23" and never the rules, so these clients get text only.
const STRUCTURED_FIRST_CLIENTS: &[&str] = &["claude"];

/// `full` is `AX_MCP_FULL`; `choice` is `AX_MCP_STRUCTURED` (`off` or `lean`),
/// which overrides the per-client default. Any other value is ignored.
pub(crate) fn structured_mode(client: &str, full: bool, choice: Option<&str>) -> StructuredMode {
    if full {
        return StructuredMode::Full;
    }
    match choice
        .map(|value| value.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("off") => return StructuredMode::TextOnly,
        Some("lean") => return StructuredMode::Lean,
        _ => {}
    }
    let client = client.to_ascii_lowercase();
    if STRUCTURED_FIRST_CLIENTS
        .iter()
        .any(|name| client.contains(name))
    {
        StructuredMode::TextOnly
    } else {
        StructuredMode::Lean
    }
}

pub(crate) fn structured_payload(mode: StructuredMode, name: &str, value: &Value) -> Option<Value> {
    match mode {
        StructuredMode::Full => Some(value.clone()),
        StructuredMode::Lean => lean_structured(name, value),
        StructuredMode::TextOnly => None,
    }
}

/// Lean by default. Set `AX_MCP_FULL=1` (or `true`/`yes`) to restore the full
/// structuredContent payload for clients that rely on it.
pub(crate) fn render_full() -> bool {
    std::env::var("AX_MCP_FULL")
        .map(|v| {
            let v = v.trim();
            v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes")
        })
        .unwrap_or(false)
}

/// Project a tool's full result down to a lean `structuredContent` payload that
/// drops fields already carried verbatim in `content.text`. Returns `None` for
/// text-authoritative data tools so `structuredContent` is omitted entirely.
pub(crate) fn lean_structured(name: &str, value: &Value) -> Option<Value> {
    match name {
        // Numbered source, callers, and callees are already in content.text.
        // Keep only a compact entry index for programmatic use.
        "ax_explore" => Some(json!({
            "query": value.get("query"),
            "summary": value.get("summary"),
            "blastRadius": value.get("blastRadius"),
            "entries": explore_entries_compact(value),
        })),
        // The inject block (with full rule/skill/memory/index bodies) is in
        // content.text. Keep only counts and machine-actionable fields.
        "ax_preflight" => Some(json!({
            "policyStatus": value.get("policyStatus"),
            "matchedRules": value.get("matchedRules"),
            "matchedSkills": value.get("matchedSkills"),
            "matchedMemories": value.get("matchedMemories"),
            "guardRequired": value.get("guardRequired"),
            "mode": value.get("mode"),
            "directiveDetected": value.get("directiveDetected"),
            "captureProposal": value.get("captureProposal"),
            "instruction": value.get("instruction"),
            "indexStats": value.get("indexStats"),
            "pendingFiles": value.get("pendingFiles"),
            "pendingFilesTotal": value.get("pendingFilesTotal"),
            "integrity": value.get("integrity"),
            "project": value.get("project"),
            "session": value.get("session"),
            "contextBudget": value.get("contextBudget"),
            "policySources": value.get("policySources"),
            "policyError": value.get("policyError"),
            "policyFreshness": value.get("policyFreshness"),
            "timings": value.get("timings"),
            // The answer model step: a pending job to wait for or skip, or what it added.
            "modelPending": value.get("modelPending"),
            "modelContext": value.get("modelContext"),
            "modelJob": value.get("modelJob"),
        })),
        // Summary text is in content.text; keep structured stats for scripts.
        "ax_status" => Some(json!({
            "stats": value.get("stats"),
            "lastIndexedAt": value.get("lastIndexedAt"),
            "pendingFiles": value.get("pendingFiles"),
            "pendingFilesTotal": value.get("pendingFilesTotal"),
            "integrity": value.get("integrity"),
            "initDue": value.get("initDue"),
            "policy": value.get("policy"),
            "performance": value.get("performance"),
        })),
        // The markdown context is in content.text; drop the heavy graph payload.
        "ax_context" => Some(json!({
            "query": value.get("query"),
            "summary": value.get("summary"),
            "stats": value.get("stats"),
            "relatedFiles": value.get("relatedFiles"),
        })),
        // The skill body is content.text; keep the metadata envelope.
        "ax_skill" => {
            let mut trimmed = value.clone();
            if let Some(obj) = trimmed.as_object_mut() {
                obj.remove("body");
                obj.remove("text");
                obj.remove("inject");
            }
            Some(trimmed)
        }
        // A search by meaning keeps its block (model, coverage, hits) for AX Admin; the
        // word hits stay text only.
        "ax_search" if value.get("meaning").is_some() => {
            Some(json!({ "meaning": value.get("meaning") }))
        }
        // Data tools carry a compact text projection; the JSON would only
        // duplicate it, so omit structuredContent.
        // The exclusions report has a plain-text summary: its data stays structured.
        "ax_files" if value.get("builtin").is_some() => Some(value.clone()),
        // The file table is data for a page; its text is a one-line count.
        "ax_files" if value.get("rows").is_some() => {
            let mut table = value.clone();
            if let Some(obj) = table.as_object_mut() {
                obj.remove("text");
            }
            Some(table)
        }
        "ax_search" | "ax_node" | "ax_callers" | "ax_callees" | "ax_impact" | "ax_files"
        | "ax_affected" => None,
        "ax_recall" => Some(crate::smart_output::recall_metadata(value)),
        "ax_expand" | "ax_stash" | "ax_session" | "ax_durable" | "ax_cache_status"
        | "ax_report" | "ax_history" => {
            let mut meta = value.clone();
            if let Some(obj) = meta.as_object_mut() {
                obj.remove("text");
                obj.remove("inject");
                obj.remove("markdown");
            }
            Some(meta)
        }
        // Everything else (status, index, rules, capture, remember, recall,
        // insights, report) is already compact or machine-first — keep it.
        _ => Some(value.clone()),
    }
}

/// Reduce `entries[]` to `{name,file,startLine,endLine,score}` — dropping the
/// duplicated `source`, `callers`, and `callees` that live in content.text.
fn explore_entries_compact(value: &Value) -> Value {
    let entries = value.get("entries").and_then(|v| v.as_array());
    let compact: Vec<Value> = entries
        .map(|arr| {
            arr.iter()
                .map(|e| {
                    let node = e.get("node").unwrap_or(e);
                    json!({
                        "name": node.get("qualifiedName").or_else(|| node.get("name")),
                        "file": node.get("filePath"),
                        "startLine": node.get("startLine"),
                        "endLine": node.get("endLine"),
                        "score": e.get("score"),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Value::Array(compact)
}

/// Above this size, nudge the agent toward narrower queries instead of a follow-up dump.
const TOKEN_HINT_THRESHOLD: i64 = 3_000;

/// One-line budget hint appended to large tool responses so agents self-correct
/// (narrower depth/limit) instead of pulling ever-bigger contexts.
fn token_budget_hint(tool: &str, response_tokens: i64) -> Option<String> {
    // Preflight size follows team policy, not the query, so the advice would not help.
    if response_tokens < TOKEN_HINT_THRESHOLD || tool == "ax_preflight" {
        return None;
    }
    // Advice names only parameters the tool's schema accepts.
    let advice = match tool {
        "ax_explore" => "narrow the question or pass a smaller depth or limit",
        "ax_context" => "narrow the task",
        "ax_search" | "ax_recall" => "add a `limit` or a more specific query",
        "ax_impact" | "ax_callers" | "ax_callees" => {
            "reduce depth or target a more specific symbol"
        }
        "ax_affected" => "pass fewer files",
        _ => "use a more specific query",
    };
    Some(ax_usage::format_ax_tagged(format!(
        "token budget: this response is ~{}k tokens; {} to keep context small.",
        (response_tokens + 500) / 1000,
        advice
    )))
}

fn tool_result_text(value: &Value) -> String {
    crate::smart_output::model_text(value)
}

/// Opens (or reopens) the engine's handle for `name` and, for a tool that reads
/// policy, brings the policy up to date ([`crate::engine::policy_need`]). A
/// failed refresh is reported, aggregated over repeats, and the tool runs on
/// the policy as last stored. Shared by the stdio server, the remote server and
/// in-process calls.
pub(crate) async fn prepare_engine_for(
    engine: &mut McpEngine,
    name: &str,
) -> Result<crate::engine::PolicyRefresh, String> {
    let need = crate::engine::policy_need(name);
    match engine.refresh_policy(need).await {
        Ok(refresh) => Ok(refresh),
        Err(e) => {
            crate::perf::warn_repeated(
                "ensure_policy_fresh",
                &format!("ensure_policy_fresh failed (tool {name} continues): {e}"),
            );
            engine.ensure_initialized().await?;
            engine.reopen_if_replaced().await?;
            Ok(crate::engine::PolicyRefresh::NotNeeded)
        }
    }
}

/// `ax_status` reports this process's latency percentiles and repeated
/// warnings as `performance` (structured only; the text stays the same).
fn annotate_performance(name: &str, mut value: Value) -> Value {
    if name == "ax_status" {
        if let Some(obj) = value.as_object_mut() {
            obj.insert("performance".into(), crate::perf::snapshot());
        }
    }
    value
}

#[cfg(test)]
mod wrap_tests {
    use super::*;

    #[test]
    fn file_exclusions_keep_their_data_and_the_file_list_stays_text_only() {
        let report =
            json!({"text": "10 built-in folders skipped", "builtin": ["target"], "configured": []});
        assert_eq!(lean_structured("ax_files", &report), Some(report.clone()));
        assert_eq!(lean_structured("ax_files", &json!({"files": []})), None);
        assert_eq!(
            lean_structured(
                "ax_files",
                &json!({"text": "1 indexed files", "rows": [[0, "a.rs"]]})
            ),
            Some(json!({"rows": [[0, "a.rs"]]}))
        );
    }

    #[test]
    fn preflight_gets_no_token_budget_banner() {
        assert!(token_budget_hint("ax_preflight", 9_000).is_none());
        assert!(token_budget_hint("ax_explore", 9_000).is_some());
    }

    #[test]
    fn token_budget_advice_names_only_parameters_the_tool_accepts() {
        let tools = [
            "ax_explore",
            "ax_context",
            "ax_search",
            "ax_files",
            "ax_recall",
            "ax_impact",
            "ax_affected",
            "ax_callers",
            "ax_callees",
        ];
        let mut defs = crate::tools::ToolHandler::tool_definitions(&tools);
        defs.push(crate::tool_schemas::explore_tool());
        for name in tools {
            let hint = token_budget_hint(name, 9_000).expect(name);
            let def = defs.iter().find(|d| d["name"] == name).expect(name);
            let props = &def["inputSchema"]["properties"];
            for param in ["limit", "depth"] {
                if hint.contains(param) {
                    assert!(props.get(param).is_some(), "{name} lacks {param}: {hint}");
                }
            }
        }
    }

    #[test]
    fn wrap_preflight_puts_inject_in_content_text() {
        let raw = json!({
            "inject": "<ax_policy>team rules</ax_policy>",
            "matchedRules": 4,
        });
        let wrapped = wrap_call_tool_result(raw.clone(), false);
        let text = wrapped["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("<ax_policy>"));
        assert_eq!(wrapped["structuredContent"], raw);
        assert_eq!(wrapped["isError"], false);
    }

    #[test]
    fn wrap_error_sets_is_error() {
        let wrapped = wrap_call_tool_result(json!({ "error": "skill not found" }), true);
        assert_eq!(wrapped["isError"], true);
        assert!(wrapped["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("skill not found"));
    }

    #[test]
    fn lean_explore_drops_source_and_neighbors() {
        let raw = json!({
            "text": "# Explore: f\n...",
            "query": "f",
            "summary": "Found 1",
            "blastRadius": "1 entry",
            "entries": [{
                "node": { "qualifiedName": "f", "filePath": "a.rs", "startLine": 1, "endLine": 9, "kind": "Function" },
                "score": 0.9,
                "source": "1\tfn f() {}",
                "callers": [{ "qualifiedName": "c" }],
                "callees": []
            }]
        });
        let lean = lean_structured("ax_explore", &raw).expect("explore keeps structured");
        assert!(lean.get("text").is_none(), "text must not be duplicated");
        let entry = &lean["entries"][0];
        assert_eq!(entry["name"], "f");
        assert_eq!(entry["file"], "a.rs");
        assert_eq!(entry["startLine"], 1);
        assert!(
            entry.get("source").is_none(),
            "source lives in content.text"
        );
        assert!(
            entry.get("callers").is_none(),
            "callers live in content.text"
        );
    }

    #[test]
    fn lean_status_drops_text_keeps_stats() {
        let raw = json!({
            "text": "## ax Status\n\nDocs: 56 — 43 md, 10 json",
            "stats": { "nodeCount": 100, "docsByExtension": { "md": 43 } },
            "lastIndexedAt": 123,
            "pendingFiles": [],
        });
        let lean = lean_structured("ax_status", &raw).expect("status keeps structured");
        assert!(lean.get("text").is_none(), "text lives in content.text");
        assert_eq!(lean["stats"]["nodeCount"], 100);
    }

    #[test]
    fn lean_preflight_drops_bodies_keeps_actionable() {
        let raw = json!({
            "inject": "<ax_policy>huge bodies</ax_policy>",
            "rules": [{ "body": "full rule body" }],
            "skills": [{ "body": "full skill body" }],
            "memories": [{ "body": "memory" }],
            "matchedRules": 3,
            "matchedSkills": 1,
            "matchedMemories": 0,
            "directiveDetected": true,
            "captureProposal": { "questions": [] },
            "guardRequired": true,
            "mode": "enforce",
            "instruction": "Apply CRITICAL rules",
            "policyStatus": {}
        });
        let lean = lean_structured("ax_preflight", &raw).expect("preflight keeps structured");
        assert!(lean.get("rules").is_none());
        assert!(lean.get("skills").is_none());
        assert!(lean.get("memories").is_none());
        assert!(lean.get("inject").is_none());
        assert_eq!(lean["directiveDetected"], true);
        assert_eq!(lean["matchedRules"], 3);
        assert!(lean.get("captureProposal").is_some());
    }

    #[test]
    fn lean_data_tools_omit_structured() {
        assert!(lean_structured("ax_search", &json!({ "results": [] })).is_none());
        assert!(lean_structured("ax_node", &json!({ "nodes": [] })).is_none());
        assert!(lean_structured("ax_impact", &json!({ "nodes": {} })).is_none());
    }

    #[test]
    fn lean_context_drops_graph_payload() {
        let raw = json!({
            "text": "# Task Context",
            "query": "q",
            "summary": "s",
            "stats": { "nodeCount": 1 },
            "relatedFiles": ["a.rs"],
            "subgraph": { "nodes": {}, "edges": [] },
            "codeBlocks": [{ "content": "big" }]
        });
        let lean = lean_structured("ax_context", &raw).expect("context keeps structured");
        assert!(lean.get("subgraph").is_none());
        assert!(lean.get("codeBlocks").is_none());
        assert_eq!(lean["relatedFiles"][0], "a.rs");
    }

    #[test]
    fn wrap_parts_omits_structured_when_none() {
        let raw = json!({ "text": "compact list" });
        let wrapped = wrap_call_tool_result_parts(&raw, None, false, None);
        assert!(wrapped.get("structuredContent").is_none());
        assert_eq!(wrapped["content"][0]["text"], "compact list");
    }

    #[test]
    fn wrap_parts_keeps_structured_when_some() {
        let raw = json!({ "text": "t", "entries": [1, 2] });
        let wrapped = wrap_call_tool_result_parts(&raw, Some(raw.clone()), false, None);
        assert_eq!(wrapped["structuredContent"], raw);
    }
}

#[cfg(test)]
mod policy_integration {
    use super::*;
    use std::path::Path;

    const FIXTURE_RULES: [&str; 4] = [
        "fixture-alpha",
        "fixture-beta",
        "fixture-gamma",
        "fixture-delta",
    ];

    /// An indexed project with its own policy and code, so these tests assert
    /// the same things on every machine and never read this repository's
    /// live index or policy.
    async fn policy_fixture() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        // These fixtures test delivery, not relevance: every rule is sent.
        std::fs::write(
            root.join("ax.json"),
            r#"{ "preflight": { "relevanceGate": false } }"#,
        )
        .unwrap();
        let rules = root.join(".agents").join("rules");
        std::fs::create_dir_all(&rules).unwrap();
        for id in FIXTURE_RULES {
            std::fs::write(
                rules.join(format!("{id}.mdc")),
                format!(
                    "---\nid: {id}\nlevel: WARNING\nalwaysApply: true\n---\n\n## Rule {id}\n\n{}",
                    format!("- {id} applies to every change in this fixture.\n").repeat(20)
                ),
            )
            .unwrap();
        }
        let skill = root.join(".agents").join("skills").join("fixture-skill");
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(
            skill.join("SKILL.md"),
            format!(
                "---\nname: fixture-skill\ndescription: Steps for the policy integration fixture.\n---\n# Fixture skill\n\n## FIXTURE-SKILL-BODY\n\n{}",
                "- Follow the fixture step.\n".repeat(20)
            ),
        )
        .unwrap();
        let src = root.join("src");
        std::fs::create_dir_all(&src).unwrap();
        let steps: String = (0..30)
            .map(|i| format!("    let s{i} = value.rotate_left({i});\n"))
            .collect();
        std::fs::write(
            src.join("server.rs"),
            format!(
                "pub fn lean_structured(name: &str, value: u64) -> u64 {{\n{steps}    let _ = name;\n    explore_entries_compact(value)\n}}\n\
                 pub fn explore_entries_compact(value: u64) -> u64 {{ value }}\n\
                 pub fn lean_caller() -> u64 {{ lean_structured(\"x\", 1) }}\n"
            ),
        )
        .unwrap();
        std::fs::write(src.join("tools.rs"), "pub fn skill() -> u32 { 1 }\n").unwrap();
        std::fs::write(src.join("other.rs"), "pub fn skill() -> u32 { 2 }\n").unwrap();
        let mut ax = ax_core::Ax::init(root).await.unwrap();
        ax.index_all(
            ax_extraction::orchestrator::IndexOptions {
                quiet: true,
                ..Default::default()
            },
            None,
        )
        .await
        .unwrap();
        ax_policy::index_policy(ax.db_pool(), root, true)
            .await
            .unwrap();
        dir
    }

    fn engine_for(root: &Path) -> McpEngine {
        McpEngine::with_project_root(root.to_path_buf())
    }

    #[tokio::test]
    async fn mcp_ax_rules_returns_indexed_rules() {
        let _env = crate::test_env::shared().await;
        let dir = policy_fixture().await;
        let mut engine = engine_for(dir.path());
        let result = handle_request(
            &mut engine,
            "tools/call",
            json!({ "name": "ax_rules", "arguments": {} }),
        )
        .await
        .result
        .expect("ax_rules call");
        let structured = result
            .get("structuredContent")
            .expect("MCP structuredContent");
        let rules = structured
            .get("rules")
            .and_then(|v| v.as_array())
            .expect("rules array");
        let ids: Vec<&str> = rules
            .iter()
            .filter_map(|r| r.get("id").and_then(Value::as_str))
            .collect();
        for id in FIXTURE_RULES {
            assert!(ids.contains(&id), "{id} missing from {ids:?}");
        }
    }

    fn reply_text(result: &Value) -> String {
        result["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }

    /// A project whose only policy is three always-apply rules without links, so reply sizes
    /// depend on session skipping alone and not on this repo's live policy.
    /// The `<ax_ctx id="…">` marker of a preflight reply.
    fn ctx_of(text: &str) -> String {
        let start = text.find("<ax_ctx id=\"").expect("ctx marker") + "<ax_ctx id=\"".len();
        text[start..].split('"').next().unwrap().to_string()
    }

    async fn session_fixture() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        // These fixtures test delivery, not relevance: every rule is sent.
        std::fs::write(
            root.join("ax.json"),
            r#"{ "preflight": { "relevanceGate": false } }"#,
        )
        .unwrap();
        let rules = root.join(".agents").join("rules");
        std::fs::create_dir_all(&rules).unwrap();
        for id in ["alpha", "beta", "gamma"] {
            let body = format!(
                "## Rules\n\n{}",
                format!("- Rule {id} applies to every change.\n").repeat(80)
            );
            std::fs::write(
                rules.join(format!("{id}.mdc")),
                format!("---\nid: {id}\nlevel: WARNING\nalwaysApply: true\n---\n\n{body}"),
            )
            .unwrap();
        }
        let ax = ax_core::Ax::init(root).await.unwrap();
        ax_policy::index_policy(ax.db_pool(), root, true)
            .await
            .unwrap();
        dir
    }

    #[test]
    fn a_structured_mode_follows_env_then_client() {
        use StructuredMode::*;
        assert_eq!(structured_mode("claude-code", false, None), TextOnly);
        assert_eq!(structured_mode("Claude Desktop", false, None), TextOnly);
        assert_eq!(structured_mode("cursor-vscode", false, None), Lean);
        assert_eq!(structured_mode("", false, None), Lean);
        assert_eq!(
            structured_mode("cursor-vscode", false, Some("off")),
            TextOnly
        );
        assert_eq!(structured_mode("claude-code", false, Some("lean")), Lean);
        assert_eq!(
            structured_mode("claude-code", false, Some("nonsense")),
            TextOnly
        );
        // A4 / N3: AX_MCP_FULL wins over everything.
        assert_eq!(structured_mode("claude-code", true, None), Full);
        assert_eq!(structured_mode("cursor-vscode", true, Some("off")), Full);
    }

    #[test]
    fn a_structured_payload_per_mode() {
        let raw = json!({ "inject": "<ax_policy>x</ax_policy>", "matchedRules": 1, "session": {"id": "s"} });
        assert!(structured_payload(StructuredMode::TextOnly, "ax_preflight", &raw).is_none());
        assert!(structured_payload(StructuredMode::TextOnly, "ax_status", &raw).is_none());
        assert_eq!(
            structured_payload(StructuredMode::Full, "ax_preflight", &raw),
            Some(raw.clone())
        );
        assert_eq!(
            structured_payload(StructuredMode::Lean, "ax_preflight", &raw),
            lean_structured("ax_preflight", &raw)
        );
        assert!(structured_payload(StructuredMode::Lean, "ax_search", &raw).is_none());
    }

    async fn preflight_as(client: &str, prompt: &str) -> Value {
        let dir = session_fixture().await;
        let mut engine = McpEngine::with_project_root(dir.path().to_path_buf());
        handle_request(
            &mut engine,
            "initialize",
            json!({ "clientInfo": { "name": client } }),
        )
        .await;
        let call = json!({ "name": "ax_preflight", "arguments": { "prompt": prompt, "session": "a-test-chat" } });
        let out = handle_request(&mut engine, "tools/call", call)
            .await
            .result
            .expect("preflight");
        drop(dir);
        out
    }

    #[tokio::test]
    async fn a1_claude_client_gets_the_bodies_as_text_only() {
        let out = preflight_as("claude-code", "fix a bug").await;
        assert!(out.get("structuredContent").is_none(), "{out}");
        let text = out["content"][0]["text"].as_str().unwrap();
        assert!(
            text.contains("Rule alpha applies to every change."),
            "{text}"
        );
        assert!(text.contains("Rule gamma applies to every change."));
    }

    #[tokio::test]
    async fn a3_error_replies_are_text_only_for_claude_and_structured_for_others() {
        for (client, structured) in [("claude-code", false), ("gauntlet", true)] {
            let dir = session_fixture().await;
            let mut engine = McpEngine::with_project_root(dir.path().to_path_buf());
            handle_request(
                &mut engine,
                "initialize",
                json!({ "clientInfo": { "name": client } }),
            )
            .await;
            let call = json!({ "name": "ax_skill", "arguments": { "name": "no-such-skill" } });
            let out = handle_request(&mut engine, "tools/call", call)
                .await
                .result
                .expect("error reply");
            drop(dir);
            assert_eq!(out["isError"], true, "{client}: {out}");
            assert!(!out["content"][0]["text"].as_str().unwrap().is_empty());
            assert_eq!(
                out.get("structuredContent").is_some(),
                structured,
                "{client}: {out}"
            );
        }
    }

    #[tokio::test]
    async fn a1_other_clients_keep_the_lean_payload() {
        let out = preflight_as("gauntlet", "fix a bug").await;
        assert_eq!(out["structuredContent"]["session"]["id"], "a-test-chat");
        assert!(out["structuredContent"].get("inject").is_none());
        let text = out["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("Rule alpha applies to every change."));
    }

    #[tokio::test]
    async fn a2_text_only_preflight_carries_session_and_directive_questions() {
        let out = preflight_as("claude-code", "Always run the linter before a commit").await;
        assert!(out.get("structuredContent").is_none());
        let text = out["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("session=a-test-chat"), "{text}");
        assert!(text.contains("<ax_capture_hint>"), "{text}");
        assert!(
            text.contains("Save this as a durable team rule? (yes/no)"),
            "{text}"
        );
        assert!(
            text.contains("Always run the linter before a commit"),
            "{text}"
        );
        assert!(
            !text.contains("is in captureProposal"),
            "the hint must not point at a field the model cannot see: {text}"
        );
    }

    #[tokio::test]
    async fn second_preflight_on_a_connection_skips_unchanged_bodies() {
        let _env = crate::test_env::shared().await;
        let dir = session_fixture().await;
        let mut engine = engine_for(dir.path());
        handle_request(
            &mut engine,
            "initialize",
            json!({ "clientInfo": { "name": "gauntlet" } }),
        )
        .await;
        let call = json!({ "name": "ax_preflight", "arguments": { "prompt": "fix a bug", "session": "policy-test-chat" } });
        let first = handle_request(&mut engine, "tools/call", call.clone())
            .await
            .result
            .expect("first");
        let first = reply_text(&first);
        // Only the caller that passes its context marker back gets references.
        let ctx = ctx_of(&first);
        let mut again = call.clone();
        again["arguments"]["ctx"] = json!(ctx);
        let second = handle_request(&mut engine, "tools/call", again)
            .await
            .result
            .expect("second");
        let second = reply_text(&second);
        assert!(first.contains("## Rules (always apply)"), "{first}");
        assert!(!first.contains(DELIVERED_KEY) && !second.contains(DELIVERED_KEY));
        assert!(
            second.contains("Already sent to this context window"),
            "{second}"
        );
        // Another caller in the same chat (a subagent) passes no marker: the
        // connection sent these bodies already, so one reminder line each.
        let sub = reply_text(
            &handle_request(&mut engine, "tools/call", call.clone())
                .await
                .result
                .expect("subagent"),
        );
        assert_eq!(
            sub.matches("Rule alpha applies to every change.").count(),
            1,
            "{sub}"
        );
        assert!(
            sub.contains("- [WARNING] alpha: Rule alpha applies"),
            "{sub}"
        );
        // A wrong marker: the same reminder.
        let mut wrong = call.clone();
        wrong["arguments"]["ctx"] = json!("c_not_issued");
        let wrong = reply_text(
            &handle_request(&mut engine, "tools/call", wrong)
                .await
                .result
                .expect("wrong marker"),
        );
        assert_eq!(
            wrong.matches("Rule alpha applies to every change.").count(),
            1,
            "{wrong}"
        );
        // After a compaction (the hook records it), the same marker gets bodies again.
        std::thread::sleep(std::time::Duration::from_millis(5));
        ax_usage::context_reset::record_reset(dir.path(), "PreCompact").unwrap();
        let mut after = call.clone();
        after["arguments"]["ctx"] = json!(ctx);
        let after = reply_text(
            &handle_request(&mut engine, "tools/call", after)
                .await
                .result
                .expect("after compaction"),
        );
        assert!(
            after.matches("Rule alpha applies to every change.").count() > 1,
            "the full body after a compaction: {after}"
        );
        assert!(
            second.len() * 2 < first.len(),
            "first={} second={}",
            first.len(),
            second.len()
        );
    }

    #[tokio::test]
    async fn node_signature_mode_returns_location_and_declaration_only() {
        let _env = crate::test_env::shared().await;
        let dir = policy_fixture().await;
        let mut engine = engine_for(dir.path());
        let call = |mode: Option<&str>| {
            let mut args = json!({ "name": "lean_structured" });
            if let Some(m) = mode {
                args["mode"] = json!(m);
            }
            json!({ "name": "ax_node", "arguments": args })
        };
        let sig = handle_request(&mut engine, "tools/call", call(Some("signature")))
            .await
            .result
            .expect("sig");
        let full = handle_request(&mut engine, "tools/call", call(None))
            .await
            .result
            .expect("full");
        let (sig, full) = (reply_text(&sig), reply_text(&full));
        assert!(sig.contains("src/server.rs"), "{sig}");
        assert!(sig.contains("fn lean_structured"), "{sig}");
        assert!(!sig.contains("explore_entries_compact(value)"), "{sig}");
        assert!(!sig.contains("### Callers"), "{sig}");
        assert!(full.contains("explore_entries_compact(value)"), "{full}");
        assert!(
            sig.len() * 3 < full.len(),
            "sig={} full={}",
            sig.len(),
            full.len()
        );
    }

    #[tokio::test]
    async fn unchanged_catalog_and_memory_titles_are_sent_once_per_session() {
        let _env = crate::test_env::shared().await;
        let dir = policy_fixture().await;
        let mut engine = engine_for(dir.path());
        handle_request(
            &mut engine,
            "initialize",
            json!({ "clientInfo": { "name": "gauntlet" } }),
        )
        .await;
        let call = json!({ "name": "ax_preflight", "arguments": { "prompt": "fix a bug", "session": "policy-test-chat" } });
        let first = reply_text(
            &handle_request(&mut engine, "tools/call", call.clone())
                .await
                .result
                .expect("first"),
        );
        let mut call = call;
        call["arguments"]["ctx"] = json!(ctx_of(&first));
        let second = reply_text(
            &handle_request(&mut engine, "tools/call", call)
                .await
                .result
                .expect("second"),
        );
        assert!(
            !second.contains("<ax_memory_titles>"),
            "memory titles resent:\n{second}"
        );
        assert!(first.contains("## Index"), "{first}");
        assert!(
            !second.contains("## Index"),
            "unchanged index snapshot resent:\n{second}"
        );
        let catalog_ids = |text: &str| -> Vec<String> {
            text.split("<ax_context_catalog>")
                .nth(1)
                .map(|rest| {
                    rest.lines()
                        .filter_map(|l| {
                            l.strip_prefix("- ")?
                                .split_whitespace()
                                .next()
                                .map(str::to_string)
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        let first_ids = catalog_ids(&first);
        for id in catalog_ids(&second) {
            assert!(!first_ids.contains(&id), "catalog entry {id} resent");
        }
        assert!(
            !first.contains("<ax_memory_titles>"),
            "unrelated memory titles must not be injected:\n{first}"
        );
    }

    #[tokio::test]
    async fn node_with_exact_qualified_name_returns_only_that_symbol() {
        let _env = crate::test_env::shared().await;
        let dir = policy_fixture().await;
        let mut engine = engine_for(dir.path());
        let call = json!({ "name": "ax_node", "arguments": { "name": "src/tools.rs::skill" } });
        let text = reply_text(
            &handle_request(&mut engine, "tools/call", call)
                .await
                .result
                .expect("node"),
        );
        assert_eq!(text.matches("## Entry").count(), 1, "{text}");
        assert!(text.contains("src/tools.rs::skill"), "{text}");
        assert!(!text.contains("src/other.rs"), "{text}");
    }

    #[tokio::test]
    async fn second_skill_load_in_a_session_is_a_short_notice() {
        let _env = crate::test_env::shared().await;
        let dir = policy_fixture().await;
        let mut engine = engine_for(dir.path());
        handle_request(
            &mut engine,
            "initialize",
            json!({ "clientInfo": { "name": "gauntlet" } }),
        )
        .await;
        let preflight = json!({ "name": "ax_preflight", "arguments": { "prompt": "start" } });
        let ctx = ctx_of(&reply_text(
            &handle_request(&mut engine, "tools/call", preflight)
                .await
                .result
                .expect("preflight"),
        ));
        let call =
            json!({ "name": "ax_skill", "arguments": { "name": "fixture-skill", "ctx": ctx } });
        let first = reply_text(
            &handle_request(&mut engine, "tools/call", call.clone())
                .await
                .result
                .expect("first"),
        );
        let second = reply_text(
            &handle_request(&mut engine, "tools/call", call)
                .await
                .result
                .expect("second"),
        );
        assert!(
            first.contains("FIXTURE-SKILL-BODY"),
            "first load must carry the body:\n{first}"
        );
        assert!(
            !second.contains("FIXTURE-SKILL-BODY"),
            "second load resent the body:\n{second}"
        );
        assert!(second.contains("fixture-skill"), "{second}");
        assert!(second.len() < 400, "{second}");
    }

    #[tokio::test]
    async fn new_initialize_resends_bodies() {
        let _env = crate::test_env::shared().await;
        let dir = policy_fixture().await;
        let mut engine = engine_for(dir.path());
        let call = json!({ "name": "ax_preflight", "arguments": { "prompt": "fix a bug", "session": "policy-test-chat" } });
        handle_request(
            &mut engine,
            "initialize",
            json!({ "clientInfo": { "name": "gauntlet" } }),
        )
        .await;
        let first = handle_request(&mut engine, "tools/call", call.clone())
            .await
            .result
            .expect("first");
        handle_request(
            &mut engine,
            "initialize",
            json!({ "clientInfo": { "name": "gauntlet" } }),
        )
        .await;
        let again = handle_request(&mut engine, "tools/call", call)
            .await
            .result
            .expect("again");
        assert!(!reply_text(&again).contains("Unchanged since earlier in this session"));
        assert!(reply_text(&again).len() * 10 > reply_text(&first).len() * 9);
    }

    #[tokio::test]
    async fn mcp_ax_status_policy_counts() {
        let _env = crate::test_env::shared().await;
        let dir = policy_fixture().await;
        let mut engine = engine_for(dir.path());
        let result = handle_request(
            &mut engine,
            "tools/call",
            json!({ "name": "ax_status", "arguments": {} }),
        )
        .await
        .result
        .expect("ax_status call");
        let structured = result
            .get("structuredContent")
            .expect("MCP structuredContent");
        let policy = structured.get("policy").expect("policy block");
        let rules = policy.get("rules").and_then(|v| v.as_u64()).unwrap_or(0);
        assert!(
            rules >= FIXTURE_RULES.len() as u64,
            "policy.rules should count the fixture rules, got {rules}"
        );
    }

    async fn traced_search(engine: &mut McpEngine) -> Vec<String> {
        let call = json!({ "name": "ax_search", "arguments": { "query": "lean_structured" } });
        let outcome = handle_request(engine, "tools/call", call).await;
        assert!(outcome.result.is_ok(), "{:?}", outcome.result);
        outcome.verbose_lines
    }

    #[tokio::test]
    async fn remote_traces_never_carry_the_host_cursor_session() {
        let _env = crate::test_env::exclusive().await;
        let _sid = crate::test_env::EnvVar::set("AX_CURSOR_SESSION_ID", "host-cursor-sid");
        let dir = policy_fixture().await;

        let mut local = engine_for(dir.path());
        let lines = traced_search(&mut local).await;
        assert!(!lines.is_empty());
        assert!(
            lines.iter().all(|l| l.contains("session=host-cursor-sid")),
            "{lines:?}"
        );

        let mut remote = McpEngine::for_remote(dir.path().to_path_buf());
        let lines = traced_search(&mut remote).await;
        assert!(!lines.is_empty());
        assert!(
            lines.iter().all(|l| !l.contains("host-cursor-sid")),
            "{lines:?}"
        );
    }
}

#[cfg(test)]
mod hook_repair {
    use super::repair_hooks_at_startup;
    use std::fs;
    use std::path::PathBuf;

    fn temp_repo(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ax-hook-repair-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn startup_repairs_broken_ax_hook() {
        let dir = temp_repo("broken");
        let hooks = dir.join(".git").join("hooks");
        fs::create_dir_all(&hooks).unwrap();
        fs::write(hooks.join("post-commit"), "ax sync --quiet\n").unwrap();
        repair_hooks_at_startup(&dir);
        let content = fs::read_to_string(hooks.join("post-commit")).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        let bin = std::env::current_exe().unwrap();
        let raw = bin.to_string_lossy();
        let normalized = if cfg!(windows) {
            let stripped = if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
                format!("//{unc}")
            } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
                rest.to_string()
            } else {
                raw.into_owned()
            };
            stripped.replace('\\', "/")
        } else {
            raw.into_owned()
        };
        let shown = format!("'{}'", normalized.replace('\'', r"'\''"));
        // Repaired to the form that can never fail the git command.
        assert_eq!(
            content,
            format!("#!/bin/sh\n{shown} sync --quiet --git-hook || true\n")
        );
    }

    #[test]
    fn startup_repair_never_panics_on_unreadable_repo() {
        let dir = temp_repo("gitfile");
        fs::write(dir.join(".git"), "gitdir: elsewhere\n").unwrap();
        repair_hooks_at_startup(&dir);
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod reuse_integration {
    use super::*;

    /// These tests point `AX_HOME_DIR` at their own home, so they hold the
    /// crate-wide environment lock alone.
    async fn env_lock() -> tokio::sync::RwLockWriteGuard<'static, ()> {
        crate::test_env::exclusive().await
    }

    /// The `<ax_ctx id="…">` marker of a preflight reply.
    fn marker_of(text: &str) -> String {
        let start = text.find("<ax_ctx id=\"").expect("ctx marker") + "<ax_ctx id=\"".len();
        text[start..].split('"').next().unwrap().to_string()
    }

    async fn fixture() -> (tempfile::TempDir, McpEngine) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join("src/lib.rs"),
            fixture_source("reuse_beta_helper() + 1"),
        )
        .unwrap();
        // Session reuse and nudges are tested here, not relevance.
        std::fs::write(
            root.join("ax.json"),
            r#"{ "preflight": { "relevanceGate": false } }"#,
        )
        .unwrap();
        {
            let mut ax = ax_core::Ax::init(&root).await.unwrap();
            ax.index_all(
                ax_extraction::orchestrator::IndexOptions {
                    quiet: true,
                    ..Default::default()
                },
                None,
            )
            .await
            .unwrap();
        }
        let mut engine = McpEngine::with_project_root(root);
        handle_request(
            &mut engine,
            "initialize",
            json!({ "clientInfo": { "name": "reuse-test" } }),
        )
        .await;
        (dir, engine)
    }

    /// Large enough that `ax_node` and `ax_callers` replies clear the 200-token reuse minimum.
    fn fixture_source(alpha_tail: &str) -> String {
        let steps: String = (0..30)
            .map(|i| format!("    let s{i} = {i}u64.rotate_left({i});\n"))
            .collect();
        let callers: String = (0..15)
            .map(|i| format!("pub fn reuse_caller_{i}() -> u64 {{ reuse_beta_helper() + {i} }}\n"))
            .collect();
        format!(
            "pub fn reuse_alpha_target() -> u64 {{\n{steps}    {alpha_tail}\n}}\n\
             pub fn reuse_beta_helper() -> u64 {{ 41 }}\n{callers}"
        )
    }

    async fn call(engine: &mut McpEngine, name: &str, mut args: Value) -> Value {
        args["window_id"] = json!("test-window");
        handle_request(
            engine,
            "tools/call",
            json!({ "name": name, "arguments": args }),
        )
        .await
        .result
        .unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    /// The `<ax_session_context>` block itself; the cache instruction line also names the tag.
    fn session_block(text: &str) -> Option<&str> {
        let start = text.find("<ax_session_context>\n")?;
        let end = text[start..].find("</ax_session_context>")?;
        Some(&text[start..start + end])
    }

    fn text(v: &Value) -> String {
        v["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }

    fn working_block(body: &str) -> String {
        let start = body
            .find("<ax_working_context ")
            .unwrap_or_else(|| panic!("no working context:\n{body}"));
        let end = body[start..]
            .find("</ax_working_context>")
            .unwrap_or_else(|| panic!("unclosed working context:\n{body}"));
        body[start..start + end].to_string()
    }

    /// The `session` section of a preflight answer: the chat's notes, or the
    /// line that says they are unchanged.
    fn session_section(body: &str) -> &str {
        let start = body
            .find("<ax_section name=\"session\">")
            .unwrap_or_else(|| panic!("no session section:\n{body}"));
        let end = body[start..]
            .find("</ax_section>")
            .unwrap_or_else(|| panic!("unclosed session section:\n{body}"));
        &body[start..start + end]
    }

    fn hash_of(block: &str) -> String {
        block
            .split("hash=")
            .nth(1)
            .unwrap_or_else(|| panic!("no hash: {block}"))
            .split(|c: char| c.is_whitespace() || c == '>')
            .next()
            .unwrap()
            .to_string()
    }

    struct HomeGuard(#[allow(dead_code)] crate::test_env::EnvVar);

    impl HomeGuard {
        /// Only while holding [`env_lock`].
        fn set(path: &std::path::Path) -> Self {
            Self(crate::test_env::EnvVar::set("AX_HOME_DIR", path))
        }
    }

    fn set_chat(id: &str, root: &std::path::Path) {
        ax_usage::write_bound_cursor_session(root, "test-window", id).unwrap();
    }

    /// A temp home, so the real `~/.ax/active-cursor-session` never leaks into a test.
    fn isolated_home() -> (tempfile::TempDir, HomeGuard) {
        let home = tempfile::tempdir().unwrap();
        let guard = HomeGuard::set(home.path());
        (home, guard)
    }

    fn session_of(preflight: &str) -> String {
        let rest = preflight
            .split("<ax_chat session=")
            .nth(1)
            .unwrap_or_else(|| panic!("no session id:\n{preflight}"));
        rest.chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect()
    }

    fn with_session(mut args: Value, session: &str) -> Value {
        args["session"] = json!(session);
        args
    }

    #[tokio::test]
    async fn preflight_without_a_session_mints_and_prints_a_new_one() {
        let _guard = env_lock().await;
        let _home = isolated_home();
        let (_dir, mut engine) = fixture().await;
        let a = session_of(&text(
            &call(&mut engine, "ax_preflight", json!({ "prompt": "one" })).await,
        ));
        let b = session_of(&text(
            &call(&mut engine, "ax_preflight", json!({ "prompt": "two" })).await,
        ));
        assert!(a.starts_with("axs_") && a.len() == 20, "{a}");
        assert_ne!(a, b, "a preflight without a session is a new chat");
        let kept = text(
            &call(
                &mut engine,
                "ax_preflight",
                json!({ "prompt": "three", "session": a }),
            )
            .await,
        );
        assert_eq!(session_of(&kept), a, "a passed session is echoed back");
    }

    /// No hook file: each chat's id comes from its own preflight, not from the daemon process.
    #[tokio::test]
    async fn chats_on_one_daemon_without_a_hook_file_stay_apart() {
        let _guard = env_lock().await;
        let _home = isolated_home();
        let (_dir, mut engine) = fixture().await;
        let alpha = json!({ "name": "reuse_alpha_target" });
        let chat_a = session_of(&text(
            &call(&mut engine, "ax_preflight", json!({ "prompt": "chat a" })).await,
        ));
        assert!(!hit(&text(
            &call(&mut engine, "ax_node", alpha.clone()).await
        )));
        call(
            &mut engine,
            "ax_session",
            json!({ "action": "add", "facts": ["chat a note"] }),
        )
        .await;
        assert!(
            hit(&text(&call(&mut engine, "ax_node", alpha.clone()).await)),
            "a tool without session uses its connection's chat"
        );

        let pre_b = text(&call(&mut engine, "ax_preflight", json!({ "prompt": "chat b" })).await);
        let chat_b = session_of(&pre_b);
        assert_ne!(chat_a, chat_b);
        assert!(
            !pre_b.contains("chat a note"),
            "chat B must not see chat A's notes:\n{pre_b}"
        );
        assert_eq!(
            session_block(&pre_b),
            None,
            "chat B must not list chat A's entries:\n{pre_b}"
        );
        assert!(!hit(&text(
            &call(&mut engine, "ax_node", with_session(alpha.clone(), &chat_b)).await
        )));

        assert!(hit(&text(
            &call(&mut engine, "ax_node", with_session(alpha, &chat_a)).await
        )));
        let back = text(
            &call(
                &mut engine,
                "ax_preflight",
                json!({ "prompt": "chat a again", "session": chat_a }),
            )
            .await,
        );
        assert!(working_block(&back).contains("chat a note"), "{back}");
    }

    #[tokio::test]
    async fn the_same_session_survives_a_daemon_restart() {
        let _guard = env_lock().await;
        let _home = isolated_home();
        let (dir, mut engine) = fixture().await;
        let alpha = json!({ "name": "reuse_alpha_target" });
        let chat = session_of(&text(
            &call(&mut engine, "ax_preflight", json!({ "prompt": "before" })).await,
        ));
        call(&mut engine, "ax_node", alpha.clone()).await;
        call(
            &mut engine,
            "ax_session",
            json!({ "action": "add", "facts": ["kept across restarts"] }),
        )
        .await;
        drop(engine);

        let mut restarted = McpEngine::with_project_root(dir.path().canonicalize().unwrap());
        handle_request(
            &mut restarted,
            "initialize",
            json!({ "clientInfo": { "name": "reuse-test" } }),
        )
        .await;
        let pre = text(
            &call(
                &mut restarted,
                "ax_preflight",
                json!({ "prompt": "after", "session": chat }),
            )
            .await,
        );
        assert!(
            working_block(&pre).contains("kept across restarts"),
            "{pre}"
        );
        assert!(
            !hit(&text(&call(&mut restarted, "ax_node", alpha).await)),
            "a restarted context must retrieve the graph body even while durable notes survive"
        );
    }

    #[tokio::test]
    async fn preflight_sends_the_notes_once_per_change() {
        let _guard = env_lock().await;
        let _home = isolated_home();
        let (_dir, mut engine) = fixture().await;
        let chat = session_of(&text(
            &call(&mut engine, "ax_preflight", json!({ "prompt": "start" })).await,
        ));
        let first = text(
            &call(
                &mut engine,
                "ax_session",
                json!({ "action": "add", "facts": ["note one"], "session": chat }),
            )
            .await,
        );
        let hash = hash_of(&first);

        let full = text(
            &call(
                &mut engine,
                "ax_preflight",
                json!({ "prompt": "p", "session": chat }),
            )
            .await,
        );
        assert!(working_block(&full).contains("note one"), "{full}");
        let short = text(
            &call(
                &mut engine,
                "ax_preflight",
                json!({ "prompt": "p", "session": chat, "known_context": hash }),
            )
            .await,
        );
        assert!(
            short.contains(&format!("<ax_working_context hash={hash} unchanged/>")),
            "{short}"
        );
        assert!(!short.contains("note one"), "{short}");
        // The section with the notes is compared, not the whole answers: each
        // answer names a random context id of its own three times, and that
        // id's tokens vary by more than the notes save.
        assert!(
            ax_usage::count_tokens(session_section(&short))
                < ax_usage::count_tokens(session_section(&full)),
            "{short}\n---\n{full}"
        );

        call(
            &mut engine,
            "ax_session",
            json!({ "action": "add", "facts": ["note two"], "session": chat }),
        )
        .await;
        let changed = text(
            &call(
                &mut engine,
                "ax_preflight",
                json!({ "prompt": "p", "session": chat, "known_context": hash }),
            )
            .await,
        );
        let block = working_block(&changed);
        assert!(
            block.contains("note two") && block.contains("note one"),
            "{changed}"
        );
        assert_ne!(hash_of(&block), hash);
    }

    const NUDGE: &str = "<ax_session_nudge>";

    #[tokio::test]
    async fn preflight_nudges_after_five_quiet_turns_and_for_stale_notes() {
        let _guard = env_lock().await;
        let _home = isolated_home();
        let (dir, mut engine) = fixture().await;
        let chat = session_of(&text(
            &call(&mut engine, "ax_preflight", json!({ "prompt": "turn 1" })).await,
        ));
        let turn = json!({ "prompt": "next", "session": chat });
        for n in 2..=5 {
            let pre = text(&call(&mut engine, "ax_preflight", turn.clone()).await);
            assert!(!pre.contains(NUDGE), "turn {n}: {pre}");
        }
        let sixth = text(&call(&mut engine, "ax_preflight", turn.clone()).await);
        assert!(
            sixth.contains(NUDGE) && sixth.contains("5 turns"),
            "{sixth}"
        );

        call(
            &mut engine,
            "ax_session",
            json!({ "action": "add", "facts": ["noted"], "session": chat }),
        )
        .await;
        let after_write = text(&call(&mut engine, "ax_preflight", turn.clone()).await);
        assert!(
            !after_write.contains(NUDGE),
            "a write starts the count over: {after_write}"
        );

        std::fs::write(
            dir.path().join("src/lib.rs"),
            fixture_source("reuse_beta_helper() + 4"),
        )
        .unwrap();
        call(&mut engine, "ax_sync", json!({})).await;
        let stale = text(&call(&mut engine, "ax_preflight", turn).await);
        assert!(stale.contains("stale=true"), "{stale}");
        assert!(
            stale.contains(NUDGE) && stale.contains("stale"),
            "stale notes get the nudge: {stale}"
        );
    }

    #[tokio::test]
    async fn fork_and_handoff_do_not_restart_the_quiet_turn_count() {
        let _guard = env_lock().await;
        let _home = isolated_home();
        let (_dir, mut engine) = fixture().await;
        let chat = session_of(&text(
            &call(&mut engine, "ax_preflight", json!({ "prompt": "turn 1" })).await,
        ));
        call(
            &mut engine,
            "ax_session",
            json!({ "action": "add", "facts": ["noted"], "session": chat }),
        )
        .await;
        let turn = json!({ "prompt": "next", "session": chat });
        for _ in 2..=6 {
            call(&mut engine, "ax_preflight", turn.clone()).await;
        }
        let before = text(&call(&mut engine, "ax_preflight", turn.clone()).await);
        assert!(
            before.contains(NUDGE),
            "the parent is past the quiet window: {before}"
        );
        call(
            &mut engine,
            "ax_session",
            json!({ "action": "fork", "session": chat }),
        )
        .await;
        let note = json!({
            "action": "handoff",
            "objective": "Continue",
            "facts": ["still going"],
            "files": [],
            "symbols": [],
            "decisions": [],
            "open_questions": [],
            "session": chat
        });
        call(&mut engine, "ax_session", note).await;
        let after = text(&call(&mut engine, "ax_preflight", turn).await);
        assert!(
            after.contains(NUDGE),
            "fork and handoff leave the parent's count: {after}"
        );
    }

    async fn stored_row(root: &std::path::Path, tool: &str) -> (i64, String) {
        let _ = std::env::var("AX_USAGE_DB").expect("isolated usage db");
        // The reuse cache lives in the project's own history store.
        let pool = ax_usage::open_project_pool(root).await.unwrap();
        sqlx::query_as(
            "SELECT hits, cache_id FROM mcp_reuse_cache WHERE tool = ? AND conversation LIKE ?",
        )
        .bind(tool)
        .bind(format!("%\u{1f}{}", root.display()))
        .fetch_one(&pool)
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn a_hit_skips_the_tool_and_a_miss_reruns_it_and_replaces_the_row() {
        let _guard = env_lock().await;
        let _home = isolated_home();
        let (dir, mut engine) = fixture().await;
        let root = dir.path().canonicalize().unwrap();
        let args = json!({ "symbol": "reuse_beta_helper" });
        call(&mut engine, "ax_callers", args.clone()).await;
        assert_eq!(tool_runs(&root, "ax_callers"), 1);
        let (hits, first_id) = stored_row(&root, "ax_callers").await;
        assert_eq!(hits, 0);

        assert!(hit(&text(
            &call(&mut engine, "ax_callers", args.clone()).await
        )));
        assert_eq!(
            tool_runs(&root, "ax_callers"),
            1,
            "a hit must not run the tool"
        );
        assert_eq!(stored_row(&root, "ax_callers").await, (1, first_id.clone()));

        std::fs::write(
            root.join("src/extra.rs"),
            "pub fn reuse_late_caller() -> u64 { reuse_beta_helper() }\n",
        )
        .unwrap();
        call(&mut engine, "ax_sync", json!({})).await;
        assert!(!hit(&text(&call(&mut engine, "ax_callers", args).await)));
        assert_eq!(
            tool_runs(&root, "ax_callers"),
            2,
            "a miss runs the tool again"
        );
        let (hits, new_id) = stored_row(&root, "ax_callers").await;
        assert_eq!(hits, 0, "the miss replaced the row");
        assert_ne!(new_id, first_id, "the new answer has its own cache id");
    }

    fn graph_of(preflight: &str) -> String {
        let chat = preflight
            .split("<ax_chat ")
            .nth(1)
            .unwrap_or_else(|| panic!("no ax_chat:\n{preflight}"));
        let header = chat.split('>').next().unwrap();
        header
            .split("graph=")
            .nth(1)
            .unwrap_or_else(|| panic!("no graph version: {header}"))
            .chars()
            .take_while(char::is_ascii_hexdigit)
            .collect()
    }

    #[tokio::test]
    async fn preflight_shows_the_graph_version_and_it_moves_with_the_index() {
        let _guard = env_lock().await;
        let _home = isolated_home();
        let (dir, mut engine) = fixture().await;
        let root = dir.path().canonicalize().unwrap();
        let pre = text(&call(&mut engine, "ax_preflight", json!({ "prompt": "v1" })).await);
        let chat = session_of(&pre);
        let v1 = graph_of(&pre);
        let pool = sqlx::SqlitePool::connect_with(
            sqlx::sqlite::SqliteConnectOptions::new().filename(root.join(".ax/ax.db")),
        )
        .await
        .unwrap();
        let expected = ax_usage::IndexView::of_project(&pool)
            .await
            .unwrap()
            .fingerprint()
            .to_string();
        assert_eq!(v1, expected[..16], "{pre}");

        let same = text(
            &call(
                &mut engine,
                "ax_preflight",
                json!({ "prompt": "v1 again", "session": chat }),
            )
            .await,
        );
        assert_eq!(graph_of(&same), v1);
        std::fs::write(
            root.join("src/lib.rs"),
            fixture_source("reuse_beta_helper() + 6"),
        )
        .unwrap();
        call(&mut engine, "ax_sync", json!({})).await;
        let moved = text(
            &call(
                &mut engine,
                "ax_preflight",
                json!({ "prompt": "v2", "session": chat }),
            )
            .await,
        );
        assert_ne!(graph_of(&moved), v1, "a new index is a new graph version");
        assert_eq!(graph_of(&moved).len(), 16);
    }

    #[tokio::test]
    async fn the_session_argument_beats_the_hook_file() {
        let _guard = env_lock().await;
        let _home = isolated_home();
        let (_dir, mut engine) = fixture().await;
        set_chat("hook-chat", _dir.path());
        let alpha = json!({ "name": "reuse_alpha_target" });
        call(
            &mut engine,
            "ax_node",
            with_session(alpha.clone(), "axs_explicit"),
        )
        .await;
        assert!(
            !hit(&text(&call(&mut engine, "ax_node", alpha.clone()).await)),
            "no argument: the hook chat"
        );
        assert!(hit(&text(
            &call(&mut engine, "ax_node", with_session(alpha, "axs_explicit")).await
        )));
        let pre = text(
            &call(
                &mut engine,
                "ax_preflight",
                json!({ "prompt": "which chat" }),
            )
            .await,
        );
        assert_eq!(
            session_of(&pre),
            "hook-chat",
            "a recent hook id names the chat"
        );
    }

    fn child_of(kind: &str, body: &str) -> String {
        let tag = format!("<ax_session_{kind} ");
        let rest = body
            .split(&tag)
            .nth(1)
            .unwrap_or_else(|| panic!("no {kind}:\n{body}"));
        let child = rest
            .split(" child=")
            .nth(1)
            .unwrap_or_else(|| panic!("no child:\n{rest}"));
        child
            .chars()
            .take_while(|c| {
                c.is_ascii_alphanumeric() || *c == '_' || *c == '-' || *c == '.' || *c == ':'
            })
            .collect()
    }

    #[tokio::test]
    async fn fork_copies_notes_not_the_graph_cache_and_handoff_keeps_the_parent() {
        let _guard = env_lock().await;
        let _home = isolated_home();
        let (_dir, mut engine) = fixture().await;
        let started = text(&call(&mut engine, "ax_preflight", json!({ "prompt": "auth" })).await);
        let chat = session_of(&started);
        let empty = call(
            &mut engine,
            "ax_session",
            with_session(json!({ "action": "fork" }), &chat),
        )
        .await;
        assert!(text(&empty).contains("nothing to fork"), "{}", text(&empty));

        call(
            &mut engine,
            "ax_session",
            with_session(
                json!({ "action": "add", "facts": ["kept on the parent"] }),
                &chat,
            ),
        )
        .await;
        let node = json!({ "name": "reuse_alpha_target" });
        call(&mut engine, "ax_node", with_session(node.clone(), &chat)).await;
        assert!(hit(&text(
            &call(&mut engine, "ax_node", with_session(node.clone(), &chat)).await
        )));

        let forked = text(
            &call(
                &mut engine,
                "ax_session",
                with_session(json!({ "action": "fork" }), &chat),
            )
            .await,
        );
        let child = child_of("fork", &forked);
        assert!(forked.contains("kept on the parent"), "{forked}");
        let parent_notes = text(
            &call(
                &mut engine,
                "ax_preflight",
                with_session(json!({ "prompt": "still here" }), &chat),
            )
            .await,
        );
        assert!(
            parent_notes.contains("<ax_section name=\"session\">"),
            "{parent_notes}"
        );
        assert!(
            parent_notes.contains("kept on the parent"),
            "{parent_notes}"
        );
        let child_notes = text(
            &call(
                &mut engine,
                "ax_preflight",
                with_session(json!({ "prompt": "branch" }), &child),
            )
            .await,
        );
        assert!(child_notes.contains("kept on the parent"), "{child_notes}");
        assert!(
            !hit(&text(
                &call(&mut engine, "ax_node", with_session(node, &child)).await
            )),
            "the child cache starts empty"
        );

        let note = json!({
            "action": "handoff",
            "objective": "Continue auth",
            "facts": ["JWT is in TokenValidator"],
            "files": [],
            "symbols": [],
            "decisions": [],
            "open_questions": []
        });
        let handed = text(&call(&mut engine, "ax_session", with_session(note, &chat)).await);
        let next = child_of("handoff", &handed);
        assert!(
            handed.contains("TokenValidator") && !handed.contains("kept on the parent"),
            "{handed}"
        );
        let parent_after = text(
            &call(
                &mut engine,
                "ax_preflight",
                with_session(json!({ "prompt": "parent remains" }), &chat),
            )
            .await,
        );
        assert!(
            parent_after.contains("kept on the parent"),
            "{parent_after}"
        );
        let next_notes = text(
            &call(
                &mut engine,
                "ax_preflight",
                with_session(json!({ "prompt": "next" }), &next),
            )
            .await,
        );
        assert!(
            next_notes.contains("TokenValidator")
                && next_notes.contains("<ax_section name=\"session\">"),
            "{next_notes}"
        );
    }

    #[tokio::test]
    async fn durable_transcript_records_a_tool_and_compact_keeps_the_original_searchable() {
        let _guard = env_lock().await;
        let _home = isolated_home();
        let (_dir, mut engine) = fixture().await;
        let chat = session_of(&text(
            &call(&mut engine, "ax_preflight", json!({ "prompt": "durable" })).await,
        ));
        call(
            &mut engine,
            "ax_durable",
            with_session(
                json!({ "action": "append", "kind": "user", "body": "the secret token is pine" }),
                &chat,
            ),
        )
        .await;
        call(
            &mut engine,
            "ax_node",
            with_session(json!({ "name": "reuse_alpha_target" }), &chat),
        )
        .await;
        let view = text(
            &call(
                &mut engine,
                "ax_durable",
                with_session(json!({ "action": "read" }), &chat),
            )
            .await,
        );
        assert!(view.contains("pine") && view.contains("ax_node"), "{view}");
        call(
            &mut engine,
            "ax_durable",
            with_session(
                json!({ "action": "compact", "summary": "User mentioned a token." }),
                &chat,
            ),
        )
        .await;
        let after = text(
            &call(
                &mut engine,
                "ax_durable",
                with_session(json!({ "action": "read" }), &chat),
            )
            .await,
        );
        assert!(
            after.contains("User mentioned a token.") && !after.contains("pine"),
            "{after}"
        );
        let found = text(
            &call(
                &mut engine,
                "ax_durable",
                with_session(json!({ "action": "search", "query": "pine" }), &chat),
            )
            .await,
        );
        assert!(found.contains("pine"), "{found}");
    }

    #[tokio::test]
    async fn second_identical_node_call_is_a_short_hit_and_expand_is_byte_identical() {
        let _guard = env_lock().await;
        let _home = isolated_home();
        let (dir, mut engine) = fixture().await;
        let args = json!({ "name": "reuse_alpha_target" });
        let first = call(&mut engine, "ax_node", args.clone()).await;
        let first_text = text(&first);
        assert!(first_text.contains("reuse_alpha_target"), "{first_text}");
        assert!(!first_text.starts_with("[ax cache hit]"));

        let second = call(&mut engine, "ax_node", args).await;
        let second_text = text(&second);
        assert!(second_text.starts_with("[ax cache hit]"), "{second_text}");
        let sent = ax_usage::count_tokens(&second_text) as i64;
        let first_tokens = ax_usage::count_tokens(&first_text) as i64;
        assert!(
            sent < first_tokens,
            "hit {sent} tokens vs first {first_tokens}"
        );

        let meta = &second["structuredContent"];
        assert_eq!(meta["sentTokens"].as_i64(), Some(sent));
        let original = meta["originalTokens"].as_i64().unwrap();
        assert_eq!(meta["tokensAvoided"].as_i64(), Some(original - sent));

        let _ = std::env::var("AX_USAGE_DB").expect("isolated usage db");
        let pool = ax_usage::open_project_pool(dir.path()).await.unwrap();
        let (hits, avoided): (i64, i64) =
            sqlx::query_as("SELECT hits, tokens_avoided FROM mcp_reuse_cache WHERE cache_id = ? AND conversation LIKE ?")
                .bind(meta["contextCacheHit"].as_str().unwrap())
                .bind(format!("%\u{1f}{}", dir.path().canonicalize().unwrap().display()))
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(
            (hits, avoided),
            (1, original - sent),
            "hit counter and avoided tokens are recorded"
        );
        let id = meta["contextCacheHit"].as_str().unwrap().to_string();
        let expanded = call(
            &mut engine,
            "ax_expand",
            json!({ "id": id, "limit": 12_000 }),
        )
        .await;
        assert_eq!(
            text(&expanded),
            first_text,
            "expanded body must equal the first reply"
        );
        assert_eq!(ax_usage::count_tokens(&first_text) as i64, original);
    }

    #[tokio::test]
    async fn fresh_true_reruns_the_tool() {
        let _guard = env_lock().await;
        let _home = isolated_home();
        let (_dir, mut engine) = fixture().await;
        let args = json!({ "name": "reuse_alpha_target" });
        call(&mut engine, "ax_node", args).await;
        let again = call(
            &mut engine,
            "ax_node",
            json!({ "name": "reuse_alpha_target", "fresh": true }),
        )
        .await;
        assert!(text(&again).contains("reuse_alpha_target"));
        assert!(!text(&again).starts_with("[ax cache hit]"));
    }

    #[tokio::test]
    async fn edit_then_sync_is_a_miss_with_the_new_code() {
        let _guard = env_lock().await;
        let _home = isolated_home();
        let (dir, mut engine) = fixture().await;
        let args = json!({ "name": "reuse_alpha_target" });
        call(&mut engine, "ax_node", args.clone()).await;
        let edited = fixture_source("reuse_beta_helper() + 2 + edited_marker()")
            + "pub fn edited_marker() -> u64 { 0 }\n";
        std::fs::write(dir.path().join("src/lib.rs"), edited).unwrap();
        let miss_before_sync = call(&mut engine, "ax_node", args.clone()).await;
        assert!(
            !text(&miss_before_sync).starts_with("[ax cache hit]"),
            "stale hit before sync"
        );
        call(&mut engine, "ax_sync", json!({})).await;
        let after = call(&mut engine, "ax_node", args).await;
        let after_text = text(&after);
        assert!(!after_text.starts_with("[ax cache hit]"), "{after_text}");
        assert!(after_text.contains("edited_marker"), "{after_text}");
    }

    #[tokio::test]
    async fn new_caller_in_an_uncited_file_is_a_miss_after_sync() {
        let _guard = env_lock().await;
        let _home = isolated_home();
        let (dir, mut engine) = fixture().await;
        let args = json!({ "symbol": "reuse_beta_helper" });
        let before = text(&call(&mut engine, "ax_callers", args.clone()).await);
        assert!(before.contains("src/lib.rs:"), "{before}");
        assert!(!before.contains("reuse_new_caller"), "{before}");
        let repeat = text(&call(&mut engine, "ax_callers", args.clone()).await);
        assert!(
            repeat.starts_with("[ax cache hit]"),
            "the callers reply must be cached: {repeat}"
        );
        std::fs::write(
            dir.path().join("src/extra.rs"),
            "pub fn reuse_new_caller() -> u64 { reuse_beta_helper() }\n",
        )
        .unwrap();
        call(&mut engine, "ax_sync", json!({})).await;
        let after = text(&call(&mut engine, "ax_callers", args).await);
        assert!(!after.starts_with("[ax cache hit]"), "{after}");
        assert!(after.contains("reuse_new_caller"), "{after}");
    }

    #[tokio::test]
    async fn preflight_lists_what_the_conversation_already_knows() {
        let _guard = env_lock().await;
        let _home = isolated_home();
        let (_dir, mut engine) = fixture().await;
        let chat = session_of(&text(
            &call(&mut engine, "ax_preflight", json!({ "prompt": "start" })).await,
        ));
        call(
            &mut engine,
            "ax_node",
            json!({ "name": "reuse_alpha_target" }),
        )
        .await;
        let pre = call(
            &mut engine,
            "ax_preflight",
            json!({ "prompt": "continue", "session": chat }),
        )
        .await;
        let pre_text = text(&pre);
        let block = session_block(&pre_text).unwrap_or_else(|| panic!("no block: {pre_text}"));
        assert!(block.contains("reuse_alpha_target"), "{block}");
        assert!(block.contains("src/lib.rs"), "{block}");
    }

    #[tokio::test]
    async fn preflight_lists_each_known_entry_once_per_session() {
        let _guard = env_lock().await;
        let _home = isolated_home();
        let (_dir, mut engine) = fixture().await;
        let chat = session_of(&text(
            &call(&mut engine, "ax_preflight", json!({ "prompt": "start" })).await,
        ));
        let mut again = json!({ "prompt": "continue", "session": chat });
        call(
            &mut engine,
            "ax_node",
            json!({ "name": "reuse_alpha_target" }),
        )
        .await;
        let first = text(&call(&mut engine, "ax_preflight", again.clone()).await);
        assert!(
            session_block(&first).is_some_and(|b| b.contains("reuse_alpha_target")),
            "{first}"
        );
        // The same agent context passes its marker back.
        again["ctx"] = json!(marker_of(&first));
        let second = text(&call(&mut engine, "ax_preflight", again.clone()).await);
        assert_eq!(session_block(&second), None, "listed again: {second}");
        call(
            &mut engine,
            "ax_node",
            json!({ "name": "reuse_beta_helper" }),
        )
        .await;
        let third = text(&call(&mut engine, "ax_preflight", again).await);
        let block = session_block(&third).unwrap_or_else(|| panic!("no block: {third}"));
        assert!(block.contains("reuse_beta_helper"), "{block}");
        assert!(
            !block.contains("reuse_alpha_target"),
            "old entry listed again: {block}"
        );
    }

    fn hit(body: &str) -> bool {
        body.starts_with("[ax cache hit]")
    }

    async fn prompts_record_and_repeat(engine: &mut McpEngine) -> String {
        let alpha = json!({ "name": "reuse_alpha_target" });
        assert!(!hit(&text(&call(engine, "ax_node", alpha.clone()).await)));
        let noted = text(
            &call(
                engine,
                "ax_session",
                json!({
                    "action": "add",
                    "objective": "Understand reuse_alpha_target",
                    "facts": ["alpha returns u64"],
                    "files": ["src/lib.rs"],
                    "symbols": ["reuse_alpha_target"]
                }),
            )
            .await,
        );
        assert!(!hit(&noted), "ax_session must not be reused as a graph hit");
        let hash = hash_of(&noted);
        assert!(noted.contains("stale=false"));
        let second = text(
            &call(
                engine,
                "ax_preflight",
                json!({ "prompt": "what did we find?" }),
            )
            .await,
        );
        let block = working_block(&second);
        assert_eq!(hash_of(&block), hash);
        assert!(block.contains("alpha returns u64"));
        assert!(session_block(&second).is_some_and(|b| b.contains("reuse_alpha_target")));
        hash
    }

    async fn prompts_reuse_only_the_same_call(engine: &mut McpEngine, hash: &str) {
        let alpha = json!({ "name": "reuse_alpha_target" });
        let beta = json!({ "name": "reuse_beta_helper" });
        assert!(
            hit(&text(&call(engine, "ax_node", alpha.clone()).await)),
            "the second alpha prompt must hit"
        );
        assert!(
            !hit(&text(&call(engine, "ax_node", beta.clone()).await)),
            "a different symbol is a different entry"
        );
        assert!(hit(&text(&call(engine, "ax_node", beta).await)));
        assert!(
            hit(&text(&call(engine, "ax_node", alpha).await)),
            "a later prompt still hits the first answer"
        );
        let third = text(&call(engine, "ax_preflight", json!({ "prompt": "remind me" })).await);
        assert_eq!(
            hash_of(&working_block(&third)),
            hash,
            "working context is repeated, not delivered once"
        );
        let dup = text(
            &call(
                engine,
                "ax_session",
                json!({
                    "action": "add",
                    "facts": ["alpha returns u64"]
                }),
            )
            .await,
        );
        assert_eq!(
            hash_of(&dup),
            hash,
            "the same fact must not change the content hash"
        );
    }

    async fn prompts_keep_the_hash_when_the_index_changes(
        engine: &mut McpEngine,
        root: &std::path::Path,
        hash: &str,
    ) {
        let alpha = json!({ "name": "reuse_alpha_target" });
        let edited = fixture_source("reuse_beta_helper() + 9");
        std::fs::write(root.join("src/lib.rs"), edited).unwrap();
        call(engine, "ax_sync", json!({})).await;
        let missed = text(&call(engine, "ax_node", alpha).await);
        assert!(!hit(&missed), "a changed file must miss");
        assert!(
            missed.contains("reuse_beta_helper() + 9"),
            "the miss must be the new source"
        );
        let stale = working_block(&text(
            &call(
                engine,
                "ax_preflight",
                json!({ "prompt": "after the edit" }),
            )
            .await,
        ));
        assert!(stale.contains("stale=true"));
        assert_eq!(
            hash_of(&stale),
            hash,
            "the notes keep their hash when the index moves"
        );
        assert!(stale.contains("alpha returns u64"));
        let still = text(
            &call(
                engine,
                "ax_session",
                json!({
                    "action": "add",
                    "facts": ["alpha returns u64"]
                }),
            )
            .await,
        );
        assert!(
            still.contains("stale=true"),
            "repeating a fact does not confirm a stale snapshot"
        );
        let compact = text(
            &call(
                engine,
                "ax_session",
                json!({
                    "action": "compact",
                    "objective": "Understand reuse_alpha_target",
                    "facts": ["alpha returns u64"],
                    "files": ["src/lib.rs"],
                    "symbols": ["reuse_alpha_target"],
                    "decisions": [],
                    "open_questions": []
                }),
            )
            .await,
        );
        assert!(compact.contains("stale=false"));
        assert_eq!(
            hash_of(&compact),
            hash,
            "confirming the same notes keeps the hash"
        );
        let confirmed = working_block(&text(
            &call(engine, "ax_preflight", json!({ "prompt": "confirmed" })).await,
        ));
        assert!(confirmed.contains("stale=false"));
        assert_eq!(hash_of(&confirmed), hash);
    }

    async fn prompts_in_a_second_chat_start_cold(engine: &mut McpEngine, hash: &str) {
        let alpha = json!({ "name": "reuse_alpha_target" });
        set_chat("prompt-chat-b", engine.project_root().unwrap());
        let other = text(
            &call(
                engine,
                "ax_preflight",
                json!({ "prompt": "a different chat" }),
            )
            .await,
        );
        assert!(
            !other.contains("alpha returns u64"),
            "chat B must not see chat A's notes"
        );
        assert!(
            !hit(&text(&call(engine, "ax_node", alpha.clone()).await)),
            "chat B does not inherit chat A's graph hit"
        );
        assert!(
            hit(&text(&call(engine, "ax_node", alpha).await)),
            "chat B's own second call hits"
        );
        set_chat("prompt-chat-a", engine.project_root().unwrap());
        let back = working_block(&text(
            &call(
                engine,
                "ax_preflight",
                json!({ "prompt": "back to the first chat" }),
            )
            .await,
        ));
        assert_eq!(hash_of(&back), hash);
        assert!(back.contains("alpha returns u64"));
        assert!(back.contains("stale=false"));
    }

    /// Several prompts in one conversation, then a second conversation.
    /// The graph answer is reused only for the same call. The working snapshot
    /// is repeated on every later prompt, and its hash stays put until the notes change.
    #[tokio::test]
    async fn later_prompts_pick_up_the_snapshot_and_the_graph_cache() {
        let _guard = env_lock().await;
        let home = tempfile::tempdir().unwrap();
        let _home = HomeGuard::set(home.path());
        let (dir, mut engine) = fixture().await;
        set_chat("prompt-chat-a", dir.path());
        let hash = prompts_record_and_repeat(&mut engine).await;
        prompts_reuse_only_the_same_call(&mut engine, &hash).await;
        prompts_keep_the_hash_when_the_index_changes(&mut engine, dir.path(), &hash).await;
        prompts_in_a_second_chat_start_cold(&mut engine, &hash).await;
    }

    #[test]
    fn hit_reply_counts_match_the_tokenizer() {
        let hit = ax_usage::ReuseHit {
            key: "k".into(),
            id: "cc_1".into(),
            tool: "ax_node".into(),
            turn: 1,
            original_tokens: 900,
        };
        let (wrapped, text, sent, avoided) = reuse_hit_reply(&hit);
        assert_eq!(sent, ax_usage::count_tokens(&text) as i64);
        assert_eq!(avoided, 900 - sent);
        assert_eq!(wrapped["content"][0]["text"].as_str(), Some(text.as_str()));
        assert_eq!(wrapped["isError"].as_bool(), Some(false));
    }
    #[tokio::test]
    async fn smart_output_isolates_cache_and_rejects_foreign_project_overrides() {
        let _guard = env_lock().await;
        let _home = isolated_home();
        let (dir_a, mut a) = fixture().await;
        let (dir_b, mut b) = fixture().await;
        let receipt = call(&mut a, "ax_stash", json!({"text":"PRIVATE-A 🐝"})).await;
        let id = receipt["structuredContent"]["id"].as_str().unwrap();
        assert!(text(&call(&mut a, "ax_expand", json!({"id":id})).await).contains("PRIVATE-A"));
        let foreign = call(&mut b, "ax_expand", json!({"id":id})).await;
        assert_eq!(foreign["isError"], true);
        assert!(!text(&foreign).contains("PRIVATE-A"));
        let override_reply = handle_request(
            &mut a,
            "tools/call",
            json!({
                "name":"ax_preflight", "arguments":{"prompt":"start", "projectPath":dir_b.path()}
            }),
        )
        .await;
        assert!(override_reply.result.unwrap_err().contains("projectPath"));
        let local = call(
            &mut a,
            "ax_preflight",
            json!({"prompt":"start","projectPath":dir_a.path()}),
        )
        .await;
        assert_eq!(local["isError"], false);
        assert!(text(&local).starts_with("# Ax context"));
        assert!(local["structuredContent"].get("inject").is_none());
        assert!(local["structuredContent"]["project"]["path"]
            .as_str()
            .is_some());
    }

    #[tokio::test]
    async fn memory_id_retrieval_returns_full_body_and_errors_on_missing_id() {
        let _guard = env_lock().await;
        let _home = isolated_home();
        let (_dir, mut engine) = fixture().await;
        let body = format!("{}TAIL-EXCEPTION", "Memory constraint. ".repeat(30));
        let saved = call(
            &mut engine,
            "ax_remember",
            json!({"title":"Long decision","body":body}),
        )
        .await;
        let id = saved["structuredContent"]["id"].as_str().unwrap();
        let full = call(&mut engine, "ax_recall", json!({"id":id})).await;
        assert!(text(&full).contains("TAIL-EXCEPTION"));
        assert!(!full["structuredContent"]
            .to_string()
            .contains("TAIL-EXCEPTION"));
        let missing = call(&mut engine, "ax_recall", json!({"id":"foreign-memory"})).await;
        assert_eq!(missing["isError"], true);
    }

    #[test]
    fn a_history_asked_as_json_is_returned_whole() {
        use crate::server::asks_for_data;
        assert!(asks_for_data(
            "ax_history",
            &json!({"since":"today","format":"json"})
        ));
        assert!(!asks_for_data("ax_history", &json!({"since":"today"})));
        assert!(!asks_for_data("ax_history", &json!({"format":"text"})));
        assert!(!asks_for_data("ax_recall", &json!({"format":"json"})));
    }

    #[tokio::test]
    async fn history_json_text_and_recall_titles_serve_a_page() {
        let _home = isolated_home();
        let (_dir, mut engine) = fixture().await;
        let history = call(
            &mut engine,
            "ax_history",
            json!({"since":"2026-11-30","until":"2026-12-06","format":"json"}),
        )
        .await;
        // The text is the answer's JSON, so a cached answer still reads back as data.
        let parsed: Value = serde_json::from_str(text(&history).trim()).expect("json text");
        assert!(parsed.get("chats").is_some() && parsed.get("commits").is_some());
        call(
            &mut engine,
            "ax_remember",
            json!({"title":"Ledger total off by a cent","body":"The ledger summed floats."}),
        )
        .await;
        let recall = call(&mut engine, "ax_recall", json!({"query":"ledger total"})).await;
        let first = &recall["structuredContent"]["matches"][0];
        assert_eq!(first["title"], "Ledger total off by a cent");
        assert!(first["createdAt"].as_i64().is_some());
        assert!(!recall["structuredContent"]
            .to_string()
            .contains("summed floats"));
    }

    #[tokio::test]
    async fn explicit_session_changes_resend_policy_and_text_contains_directive_questions() {
        let _guard = env_lock().await;
        let _home = isolated_home();
        let (_dir, mut engine) = fixture().await;
        let first = call(
            &mut engine,
            "ax_preflight",
            json!({"prompt":"start","session":"same"}),
        )
        .await;
        let second = call(
            &mut engine,
            "ax_preflight",
            json!({"prompt":"start","session":"same","ctx": marker_of(&text(&first))}),
        )
        .await;
        assert!(text(&second).len() < text(&first).len());
        let next = call(
            &mut engine,
            "ax_preflight",
            json!({"prompt":"start","session":"different"}),
        )
        .await;
        assert!(!text(&next).contains("Unchanged since earlier in this session"));
        let directive = call(&mut engine,"ax_preflight",json!({"prompt":"Always validate project ownership before reading caches","session":"different"})).await;
        assert_eq!(directive["structuredContent"]["directiveDetected"], true);
        let questions = directive["structuredContent"]["captureProposal"]["questions"]
            .as_array()
            .unwrap();
        assert!(!questions.is_empty());
        for q in questions {
            assert!(text(&directive).contains(q["question"].as_str().unwrap()));
        }
    }
    #[tokio::test]
    async fn tiny_context_budget_keeps_required_rules_and_reports_over_budget() {
        let _guard = env_lock().await;
        let _home = isolated_home();
        let (dir, mut engine) = fixture().await;
        std::fs::write(
            dir.path().join("ax.json"),
            r#"{"context":{"budgetTokens":1}}"#,
        )
        .unwrap();
        // Bundled rules are optional: pick the ones that carry a CRITICAL rule.
        let target = ax_policy::seeding::Target::project(dir.path());
        ax_policy::seeding::select_profile(&target, ax_policy::seeding::Profile::Full).unwrap();
        ax_policy::seeding::reconcile(&target).unwrap();
        call(&mut engine, "ax_policy_index", json!({"action":"index"})).await;
        let reply = call(
            &mut engine,
            "ax_preflight",
            json!({"prompt":"start","session":"budget-test"}),
        )
        .await;
        assert_eq!(reply["isError"], false);
        assert_eq!(
            reply["structuredContent"]["contextBudget"]["overBudget"],
            true
        );
        assert!(text(&reply).contains("Context budget exceeded"));
        assert!(text(&reply).contains("[CRITICAL]"));
        assert!(!text(&reply).contains("<ax_memory_titles>"));
    }
}

#[cfg(test)]
mod error_codes {
    use super::*;
    use crate::transport::INVALID_PARAMS;

    #[tokio::test]
    async fn invalid_tool_arguments_answer_invalid_params() {
        let _env = crate::test_env::shared().await;
        let mine = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        for dir in [&mine, &other] {
            ax_core::Ax::init(dir.path()).await.unwrap();
        }
        let mut engine = McpEngine::with_project_root(mine.path().canonicalize().unwrap());
        for arguments in [
            json!({ "projectPath": other.path() }),
            json!({ "projectPath": "" }),
            json!("not an object"),
        ] {
            let outcome = handle_request(
                &mut engine,
                "tools/call",
                json!({ "name": "ax_rules", "arguments": arguments }),
            )
            .await;
            assert!(outcome.result.is_err(), "{arguments}");
            assert_eq!(outcome.error_code, INVALID_PARAMS, "{arguments}");
        }
        let unknown = handle_request(&mut engine, "resources/list", json!({})).await;
        assert_eq!(unknown.error_code, METHOD_NOT_FOUND);
    }
}

/// ax-admin observes AX: its reads are not AX activity (`event_source`).
#[cfg(test)]
mod any_tool_integration {
    use super::*;

    #[test]
    fn a_tool_run_through_ax_tool_gets_no_server_owned_key() {
        let wrapped = json!({
            "name": "ax_tool",
            "__axOuter": 1,
            "arguments": {
                "name": "ax_session",
                "__axRemote": true,
                "arguments": {
                    "action": "get",
                    "__axRemote": true,
                    "__axChat": "another-chat",
                    "__axProjectOnly": true
                }
            }
        });
        assert_eq!(
            called_tool(false, &wrapped),
            Ok(("ax_session".to_string(), json!({"action": "get"})))
        );
        // The same call made directly.
        let direct = json!({
            "name": "ax_session",
            "arguments": {"action": "get", "__axRemote": true, "__axChat": "another-chat"}
        });
        assert_eq!(
            called_tool(false, &direct),
            Ok(("ax_session".to_string(), json!({"action": "get"})))
        );
        // The list and a schema stay with ax_tool, without the private keys.
        let list = json!({"name": "ax_tool", "arguments": {"__axChat": "x"}});
        assert_eq!(
            called_tool(false, &list),
            Ok(("ax_tool".to_string(), json!({})))
        );
    }

    #[test]
    fn a_remote_call_is_never_unwrapped() {
        let wrapped = json!({
            "name": "ax_tool",
            "arguments": {"name": "ax_index", "arguments": {"force": true}}
        });
        assert_eq!(
            called_tool(true, &wrapped),
            Err(crate::any_tool::REMOTE_REFUSAL.to_string())
        );
        // Any other tool is the remote server's to decide, by its own name.
        let direct = json!({"name": "ax_index", "arguments": {"force": true}});
        assert_eq!(
            called_tool(true, &direct),
            Ok(("ax_index".to_string(), json!({"force": true})))
        );
    }

    async fn fixture() -> (tempfile::TempDir, McpEngine) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join("src/lib.rs"),
            "pub fn dispatched_fixture() -> u32 { 1 }\n",
        )
        .unwrap();
        {
            let mut ax = ax_core::Ax::init(&root).await.unwrap();
            ax.index_all(
                ax_extraction::orchestrator::IndexOptions {
                    quiet: true,
                    ..Default::default()
                },
                None,
            )
            .await
            .unwrap();
        }
        let mut engine = McpEngine::with_project_root(root);
        handle_request(
            &mut engine,
            "initialize",
            json!({ "clientInfo": { "name": "gauntlet" } }),
        )
        .await;
        (dir, engine)
    }

    async fn call(engine: &mut McpEngine, name: &str, args: Value) -> Value {
        handle_request(
            engine,
            "tools/call",
            json!({ "name": name, "arguments": args }),
        )
        .await
        .result
        .unwrap_or_else(|error| panic!("{name}: {error}"))
    }

    fn text(reply: &Value) -> String {
        reply["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }

    /// (tool, session) of every call log row of this project, oldest first.
    async fn call_log(root: &std::path::Path) -> Vec<(String, String)> {
        let db = std::env::var("AX_USAGE_DB").expect("isolated usage db");
        // The first row creates the database. A test that runs in a process of
        // its own, as under nextest, and records nothing has no file to open.
        if !std::path::Path::new(&db).is_file() {
            return Vec::new();
        }
        let pool =
            sqlx::SqlitePool::connect_with(sqlx::sqlite::SqliteConnectOptions::new().filename(&db))
                .await
                .unwrap();
        sqlx::query_as(
            "SELECT tool, COALESCE(session_id, '') FROM mcp_call_log WHERE project = ? ORDER BY id",
        )
        .bind(ax_usage::project_key::project_key(
            &root.display().to_string(),
        ))
        .fetch_all(&pool)
        .await
        .unwrap_or_default()
    }

    /// Rows are written by spawned tasks: waits for the call made last.
    async fn settled(root: &std::path::Path, last: &str) -> Vec<(String, String)> {
        for _ in 0..400 {
            if call_log(root).await.iter().any(|(_, s)| s == last) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        call_log(root).await
    }

    #[tokio::test]
    async fn a_tool_run_through_ax_tool_answers_and_is_recorded_as_that_tool() {
        let _env = crate::test_env::shared().await;
        let (_dir, mut engine) = fixture().await;
        let root = engine.project_root().unwrap().to_path_buf();

        let direct = call(
            &mut engine,
            "ax_search",
            json!({"query": "dispatched_fixture", "session": "chat-direct"}),
        )
        .await;
        assert_ne!(direct["isError"], json!(true), "{direct}");
        assert!(text(&direct).contains("dispatched_fixture"), "{direct}");

        // Another chat, so the conversation cache does not answer for it.
        let through = call(
            &mut engine,
            "ax_tool",
            json!({
                "name": "search",
                "arguments": {"query": "dispatched_fixture", "session": "chat-through"}
            }),
        )
        .await;
        assert_eq!(text(&through), text(&direct));
        assert_eq!(through["isError"], direct["isError"]);

        // The chat sent next to the name reaches the tool as well.
        let beside = call(
            &mut engine,
            "ax_tool",
            json!({
                "name": "ax_search",
                "arguments": {"query": "dispatched_fixture"},
                "session": "chat-beside"
            }),
        )
        .await;
        assert_eq!(text(&beside), text(&direct));

        let log = settled(&root, "chat-beside").await;
        for chat in ["chat-direct", "chat-through", "chat-beside"] {
            assert!(
                log.contains(&("ax_search".to_string(), chat.to_string())),
                "no ax_search row for {chat}: {log:?}"
            );
        }
        assert!(
            log.iter().all(|(tool, _)| tool != "ax_tool"),
            "a run is the tool's own call: {log:?}"
        );
    }

    #[tokio::test]
    async fn the_list_and_a_schema_come_from_ax_tool_itself() {
        let _env = crate::test_env::shared().await;
        let (_dir, mut engine) = fixture().await;
        let root = engine.project_root().unwrap().to_path_buf();

        let list = text(&call(&mut engine, "ax_tool", json!({})).await);
        assert!(list.contains(" ax tools are not in tools/list."), "{list}");
        assert!(list.contains("  ax_index "), "{list}");

        let schema = call(
            &mut engine,
            "ax_tool",
            json!({"name": "ax_history", "schema": true}),
        )
        .await;
        assert_ne!(schema["isError"], json!(true), "{schema}");
        let schema = text(&schema);
        assert!(schema.starts_with("ax_history\n"), "{schema}");
        assert!(schema.contains("  vendor (string)"), "{schema}");

        // A call that cannot run is a tool error the agent can read.
        for (args, why) in [
            (
                json!({"name": "ax_no_such_tool"}),
                "No ax tool named ax_no_such_tool",
            ),
            (
                json!({"name": "ax_tool", "arguments": {"name": "ax_index"}}),
                "does not run itself",
            ),
            (
                json!({"name": "ax_cost", "arguments": "limits"}),
                "arguments must be an object",
            ),
        ] {
            let reply = call(&mut engine, "ax_tool", args.clone()).await;
            assert_eq!(reply["isError"], json!(true), "{args}: {reply}");
            assert!(text(&reply).contains(why), "{args}: {reply}");
        }

        let marker = call(
            &mut engine,
            "ax_search",
            json!({"query": "dispatched_fixture", "session": "chat-last"}),
        )
        .await;
        assert_ne!(marker["isError"], json!(true), "{marker}");
        let log = settled(&root, "chat-last").await;
        let own = log.iter().filter(|(tool, _)| tool == "ax_tool").count();
        assert_eq!(own, 5, "the list, the schema and three refusals: {log:?}");
    }

    async fn listed(engine: &mut McpEngine) -> Value {
        handle_request(engine, "tools/list", json!({}))
            .await
            .result
            .expect("tools/list")
    }

    #[tokio::test]
    async fn the_list_and_ax_tool_follow_the_setting_of_the_request_s_client() {
        let _env = crate::test_env::shared().await;
        let (_dir, mut engine) = fixture().await;
        let default = listed(&mut engine).await;
        let names = |list: &Value| -> Vec<String> {
            list["tools"]
                .as_array()
                .expect("a tool list")
                .iter()
                .map(|tool| tool["name"].as_str().unwrap_or_default().to_string())
                .collect()
        };

        engine.set_client_tools(Some(Some("lean".into())));
        let lean = listed(&mut engine).await;
        assert_eq!(names(&lean), names(&default));
        assert!(lean.to_string().len() * 4 < default.to_string().len() * 3);
        let own = text(&call(&mut engine, "ax_tool", json!({})).await);
        assert!(own.contains("Listed in a short form"), "{own}");
        // Without arguments at all, as a client may send it.
        let bare = handle_request(&mut engine, "tools/call", json!({ "name": "ax_tool" }))
            .await
            .result
            .expect("ax_tool without arguments");
        assert_eq!(text(&bare), own);
        let schema = text(
            &call(
                &mut engine,
                "ax_tool",
                json!({"name": "ax_history", "schema": true}),
            )
            .await,
        );
        assert!(schema.contains("  vendor (string)"), "{schema}");
        assert!(
            schema.contains("Call: ax_history {}, or ax_tool"),
            "{schema}"
        );

        engine.set_client_tools(Some(Some("all".into())));
        assert!(names(&listed(&mut engine).await).len() > names(&default).len() + 40);
        let own = text(&call(&mut engine, "ax_tool", json!({})).await);
        assert!(
            own.starts_with("0 ax tools are not in tools/list."),
            "{own}"
        );

        // A client that set nothing gets the default, whatever the last one set.
        engine.set_client_tools(Some(None));
        assert_eq!(listed(&mut engine).await, default);
        // A caller cannot name its own catalog through the private key.
        let forged = text(&call(&mut engine, "ax_tool", json!({"__axTools": "all"})).await);
        assert!(!forged.starts_with("0 ax tools"), "{forged}");
    }

    #[tokio::test]
    async fn a_remote_caller_gets_full_definitions_whatever_the_setting_says() {
        let _env = crate::test_env::shared().await;
        let (dir, mut local) = fixture().await;
        let root = dir.path().canonicalize().unwrap();
        let default = listed(&mut local).await;
        let mut remote = McpEngine::for_remote(root);
        remote.set_client_tools(Some(Some("lean".into())));
        // The short forms end in "More arguments: ax_tool.", which no remote caller can call.
        assert_eq!(listed(&mut remote).await, default);
        remote.set_client_tools(Some(Some("lean,ship".into())));
        let with_ship = listed(&mut remote).await;
        let tools = with_ship["tools"].as_array().expect("a tool list");
        assert!(tools.iter().any(|tool| tool["name"] == "ax_ship"));
        let preflight = |list: &Value| {
            list["tools"]
                .as_array()
                .and_then(|tools| tools.iter().find(|tool| tool["name"] == "ax_preflight"))
                .cloned()
        };
        assert_eq!(preflight(&with_ship), preflight(&default));
    }

    #[tokio::test]
    async fn a_remote_engine_refuses_ax_tool_before_anything_runs() {
        let _env = crate::test_env::shared().await;
        let (dir, _local) = fixture().await;
        let root = dir.path().canonicalize().unwrap();
        let mut remote = McpEngine::for_remote(root.clone());
        for args in [
            json!({}),
            json!({"name": "ax_cost", "schema": true}),
            json!({"name": "ax_index", "arguments": {"force": true}}),
        ] {
            let outcome = handle_request(
                &mut remote,
                "tools/call",
                json!({ "name": "ax_tool", "arguments": args }),
            )
            .await;
            assert_eq!(
                outcome.result,
                Err(crate::any_tool::REMOTE_REFUSAL.to_string()),
                "{args}"
            );
            assert_eq!(outcome.error_code, INVALID_PARAMS, "{args}");
        }
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert_eq!(call_log(&root).await, Vec::new(), "nothing ran");
    }
}

#[cfg(test)]
mod event_source_integration {
    use super::*;
    use crate::event_source::EventSource;

    async fn fixture() -> (tempfile::TempDir, McpEngine) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join("src/lib.rs"),
            "pub fn observed_fixture() -> u32 { 1 }\n",
        )
        .unwrap();
        {
            let mut ax = ax_core::Ax::init(&root).await.unwrap();
            ax.index_all(
                ax_extraction::orchestrator::IndexOptions {
                    quiet: true,
                    ..Default::default()
                },
                None,
            )
            .await
            .unwrap();
        }
        let mut engine = McpEngine::with_project_root(root);
        handle_request(
            &mut engine,
            "initialize",
            json!({ "clientInfo": { "name": "ax-admin" } }),
        )
        .await;
        (dir, engine)
    }

    async fn call(engine: &mut McpEngine, name: &str, args: Value) {
        let outcome = handle_request(
            engine,
            "tools/call",
            json!({ "name": name, "arguments": args }),
        )
        .await;
        assert!(outcome.result.is_ok(), "{name}: {:?}", outcome.result);
    }

    async fn pool() -> sqlx::SqlitePool {
        let db = std::env::var("AX_USAGE_DB").expect("isolated usage db");
        sqlx::SqlitePool::connect_with(sqlx::sqlite::SqliteConnectOptions::new().filename(&db))
            .await
            .unwrap()
    }

    /// (tool, session) of every call log row of this project, oldest first.
    async fn call_log(root: &std::path::Path) -> Vec<(String, String)> {
        sqlx::query_as(
            "SELECT tool, COALESCE(session_id, '') FROM mcp_call_log WHERE project = ? ORDER BY id",
        )
        .bind(ax_usage::project_key::project_key(
            &root.display().to_string(),
        ))
        .fetch_all(&pool().await)
        .await
        .unwrap_or_default()
    }

    async fn session_events(session: &str) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM mcp_session_index WHERE session_id = ?")
            .bind(session)
            .fetch_one(&pool().await)
            .await
            .unwrap_or(0)
    }

    /// Rows are written by spawned tasks. Waits for the agent's control call,
    /// which was made last, then a little longer for anything spawned earlier.
    async fn settle(root: &std::path::Path, control: &str) -> Vec<(String, String)> {
        for _ in 0..200 {
            if call_log(root).await.iter().any(|(_, s)| s == control) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        call_log(root).await
    }

    #[tokio::test]
    async fn observer_reads_leave_no_activity_and_its_operations_are_recorded_once() {
        let _env = crate::test_env::shared().await;
        let (_dir, mut engine) = fixture().await;
        let root = engine.project_root().unwrap().to_path_buf();
        let observer = crate::chat_session::mint_session();
        let operation = crate::chat_session::mint_session();
        let agent = crate::chat_session::mint_session();

        engine.set_event_source(EventSource::Observer);
        // Dashboards and polling, many times over.
        for _ in 0..5 {
            for (name, args) in [
                ("ax_status", json!({})),
                ("ax_logs", json!({"limit": 100})),
                ("ax_cache_status", json!({})),
                ("ax_settings", json!({})),
                ("ax_memory_manage", json!({"action": "list"})),
                ("ax_search", json!({"query": "observed_fixture"})),
            ] {
                let mut args = args;
                args["session"] = json!(observer);
                call(&mut engine, name, args).await;
            }
        }
        // An operation started from ax-admin.
        call(&mut engine, "ax_sync", json!({"session": operation})).await;

        // An agent's read on the same engine is AX activity.
        engine.set_event_source(EventSource::Agent);
        call(
            &mut engine,
            "ax_search",
            json!({"query": "observed_fixture", "session": agent}),
        )
        .await;

        let rows = settle(&root, &agent).await;
        assert!(
            !rows.iter().any(|(_, s)| s == &observer),
            "observer reads are not in the call log: {rows:?}"
        );
        assert_eq!(
            rows.iter()
                .filter(|(_, s)| s == &operation)
                .collect::<Vec<_>>(),
            vec![&("ax_sync".to_string(), operation.clone())],
            "the operation is recorded exactly once: {rows:?}"
        );
        assert_eq!(
            rows.iter().filter(|(_, s)| s == &agent).count(),
            1,
            "agent calls are still recorded: {rows:?}"
        );
        assert_eq!(session_events(&observer).await, 0, "no session events");
    }

    /// The call log counts exactly what the agent gets, for every tool: the
    /// text of every content part, the token-budget hint included (a large
    /// `ax_rules` reply logged 104 characters less than it sent).
    #[tokio::test]
    async fn the_call_log_counts_what_the_agent_gets_for_every_tool() {
        let _env = crate::test_env::shared().await;
        let (_dir, engine) = fixture().await;
        let root = engine.project_root().unwrap().to_path_buf();
        drop(engine);
        // Enough policy for an ax_rules reply over the token-budget hint threshold.
        std::fs::create_dir_all(root.join(".agents/rules")).unwrap();
        for i in 0..12 {
            let body =
                format!("Rule body {i}: ").repeat(1) + &"keep each word measured. ".repeat(220);
            std::fs::write(
                root.join(format!(".agents/rules/big-{i}.mdc")),
                format!("---\nid: big-{i}\nlevel: CRITICAL\nalwaysApply: true\nenabled: true\nstatus: approved\n---\n\n# Big rule {i}\n\n{body}\n"),
            )
            .unwrap();
        }
        {
            let ax = ax_core::Ax::init(&root).await.unwrap();
            ax_policy::index_policy(ax.db_pool(), &root, true)
                .await
                .unwrap();
        }
        // An agent's client: its calls count tokens (ax-admin's are internal).
        let mut engine = McpEngine::with_project_root(root.clone());
        handle_request(
            &mut engine,
            "initialize",
            json!({ "clientInfo": { "name": "claude-code" } }),
        )
        .await;
        engine.set_event_source(EventSource::Agent);
        let session = crate::chat_session::mint_session();
        let tools: Vec<(&str, Value)> = vec![
            ("ax_rules", json!({})),
            ("ax_status", json!({})),
            ("ax_search", json!({"query": "observed_fixture"})),
            ("ax_explore", json!({"query": "observed_fixture"})),
            ("ax_recall", json!({"query": "fixture"})),
            ("ax_preflight", json!({"prompt": "change observed_fixture"})),
            ("ax_node", json!({"name": "no_such_symbol_here"})),
            ("ax_no_such_tool", json!({})),
        ];
        let mut sent: Vec<(String, usize, usize)> = Vec::new();
        for (name, args) in &tools {
            let mut args = args.clone();
            args["session"] = json!(session);
            let outcome = handle_request(
                &mut engine,
                "tools/call",
                json!({ "name": name, "arguments": args }),
            )
            .await;
            let Ok(reply) = outcome.result else { continue };
            let text = sent_text(&reply);
            sent.push((
                name.to_string(),
                text.chars().count(),
                ax_usage::count_tokens(&text),
            ));
        }
        assert!(
            sent.iter()
                .any(|(n, _, t)| n == "ax_rules" && *t as i64 >= TOKEN_HINT_THRESHOLD),
            "ax_rules is large enough for the hint: {sent:?}"
        );
        let mut rows: Vec<(String, i64, i64)> = Vec::new();
        for _ in 0..200 {
            rows = sqlx::query_as(
                "SELECT tool, response_chars, response_tokens_est FROM mcp_call_log WHERE session_id = ? ORDER BY id",
            )
            .bind(&session)
            .fetch_all(&pool().await)
            .await
            .unwrap_or_default();
            if rows.len() >= sent.len() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        for (name, chars, tokens) in &sent {
            let row = rows
                .iter()
                .find(|(t, _, _)| t == name)
                .unwrap_or_else(|| panic!("{name} is logged: {rows:?}"));
            assert_eq!(row.1, *chars as i64, "{name}: logged chars {rows:?}");
            assert_eq!(row.2, *tokens as i64, "{name}: logged tokens {rows:?}");
        }
    }
}

/// Dual-era MCP: stateless 2026-07-28 requests next to the legacy handshake.
/// Spec: specs/2026-12-04-mcp-dual-era/SPEC.md.
#[cfg(test)]
mod dual_era {
    use super::*;
    use crate::protocol::{self, Era, SUPPORTED};

    fn modern(version: &str, mut params: Value) -> Value {
        params["_meta"] = json!({
            protocol::META_PROTOCOL_VERSION: version,
            protocol::META_CLIENT_CAPABILITIES: {},
            protocol::META_CLIENT_INFO: {"name": "modern-test", "version": "1"},
        });
        params
    }

    async fn engine() -> (tempfile::TempDir, McpEngine) {
        let dir = tempfile::tempdir().unwrap();
        ax_core::Ax::init(dir.path()).await.unwrap();
        let engine = McpEngine::with_project_root(dir.path().canonicalize().unwrap());
        (dir, engine)
    }

    #[tokio::test]
    async fn stateless_tools_list_needs_no_initialize() {
        let _env = crate::test_env::shared().await;
        let (_dir, mut engine) = engine().await;
        let outcome =
            handle_request(&mut engine, "tools/list", modern("2026-07-28", json!({}))).await;
        let value = outcome.result.expect("tools/list");
        assert_eq!(value["resultType"], "complete");
        assert_eq!(value["ttlMs"], protocol::LIST_TTL_MS);
        assert_eq!(value["cacheScope"], protocol::CACHE_SCOPE);
        assert!(value["tools"].as_array().is_some_and(|t| !t.is_empty()));
        assert_eq!(engine.policy_sessions().client_name(), "modern-test");
    }

    #[tokio::test]
    async fn discover_matches_initialize() {
        let _env = crate::test_env::shared().await;
        let (_dir, mut engine) = engine().await;
        let discover = handle_request(
            &mut engine,
            "server/discover",
            modern("2026-07-28", json!({})),
        )
        .await
        .result
        .expect("discover");
        let init = handle_request(
            &mut engine,
            "initialize",
            json!({"protocolVersion": "2025-11-25", "clientInfo": {"name": "legacy"}}),
        )
        .await
        .result
        .expect("initialize");
        assert_eq!(discover["resultType"], "complete");
        assert_eq!(
            discover["supportedVersions"],
            json!(protocol::supported_ids())
        );
        assert_eq!(discover["capabilities"], json!({"tools": {}}));
        assert_eq!(discover["instructions"], init["instructions"]);
        assert_eq!(discover["_meta"][protocol::META_SERVER_INFO]["name"], "ax");
        assert_eq!(
            discover["_meta"][protocol::META_SERVER_INFO]["version"],
            env!("CARGO_PKG_VERSION")
        );
    }

    #[tokio::test]
    async fn unsupported_version_lists_supported_ones() {
        let _env = crate::test_env::shared().await;
        let (_dir, mut engine) = engine().await;
        let outcome =
            handle_request(&mut engine, "tools/list", modern("1900-01-01", json!({}))).await;
        assert!(outcome.result.is_err());
        assert_eq!(outcome.error_code, protocol::UNSUPPORTED_PROTOCOL_VERSION);
        let data = outcome.error_data.expect("error data");
        assert_eq!(data["supported"], json!(protocol::supported_ids()));
        assert_eq!(data["requested"], "1900-01-01");
    }

    #[tokio::test]
    async fn handshake_methods_do_not_exist_statelessly() {
        let _env = crate::test_env::shared().await;
        let (_dir, mut engine) = engine().await;
        for method in ["initialize", "ping"] {
            let outcome =
                handle_request(&mut engine, method, modern("2026-07-28", json!({}))).await;
            assert_eq!(outcome.error_code, METHOD_NOT_FOUND, "{method}");
        }
    }

    #[tokio::test]
    async fn legacy_initialize_never_offers_the_stateless_era() {
        let _env = crate::test_env::shared().await;
        let (_dir, mut engine) = engine().await;
        for requested in ["2026-07-28", "2024-11-05", "1900-01-01"] {
            let value = handle_request(
                &mut engine,
                "initialize",
                json!({"protocolVersion": requested}),
            )
            .await
            .result
            .unwrap();
            assert_eq!(
                value["protocolVersion"],
                protocol::LATEST_LEGACY,
                "{requested}"
            );
            assert!(value.get("resultType").is_none());
        }
    }

    #[tokio::test]
    async fn log_notifications_only_when_asked() {
        let _env = crate::test_env::shared().await;
        let (_dir, mut engine) = engine().await;
        let quiet =
            handle_request(&mut engine, "tools/list", modern("2026-07-28", json!({}))).await;
        assert!(!quiet.emit_log_notifications);
        let mut params = modern("2026-07-28", json!({}));
        params["_meta"][protocol::META_LOG_LEVEL] = json!("info");
        let loud = handle_request(&mut engine, "tools/list", params).await;
        assert!(loud.emit_log_notifications);
        let legacy = handle_request(&mut engine, "tools/list", json!({})).await;
        assert!(legacy.emit_log_notifications);
    }

    /// Every supported version works in its own era.
    #[tokio::test]
    async fn protocol_matrix() {
        let _env = crate::test_env::shared().await;
        for version in SUPPORTED {
            let (_dir, mut engine) = engine().await;
            let call = json!({"name": "ax_status", "arguments": {}});
            let value = match version.era {
                Era::Modern => {
                    handle_request(&mut engine, "tools/call", modern(version.id, call)).await
                }
                Era::Legacy => {
                    let init = handle_request(
                        &mut engine,
                        "initialize",
                        json!({"protocolVersion": version.id}),
                    )
                    .await
                    .result
                    .unwrap();
                    assert_eq!(init["protocolVersion"], version.id);
                    handle_request(&mut engine, "tools/call", call).await
                }
            }
            .result
            .unwrap_or_else(|e| panic!("{}: {e}", version.id));
            assert!(value["content"].is_array(), "{}: {value}", version.id);
            assert_eq!(
                value.get("resultType").is_some(),
                version.era == Era::Modern,
                "{}",
                version.id
            );
        }
    }
}

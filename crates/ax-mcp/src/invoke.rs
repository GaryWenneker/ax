//! In-process MCP tool invocation (for ax-agent / ax-web).

use serde_json::Value;

use crate::engine::McpEngine;
use crate::tools::ToolHandler;

pub fn format_tool_result(value: &Value) -> String {
    crate::smart_output::model_text(value)
}

/// Call an ax MCP tool in-process (no stdio JSON-RPC).
pub async fn call_tool(engine: &mut McpEngine, name: &str, args: Value) -> Result<Value, String> {
    // `ax preflight`, `ax turn begin` and `ax tool` import offline events
    // in-process: remote ones are checked against their uploader, as in the
    // MCP server (P05-C01-A-F02). A remote server's own check stays.
    if !engine.is_remote() {
        crate::server::ensure_local_principal_check();
    }
    let args = crate::request_context::public_args(args);
    let root = crate::server::resolve_request_project_root(engine)
        .ok_or("no initialized project for MCP request")?;
    crate::request_context::validate(&root, &args)?;
    let policy = crate::server::prepare_engine_for(engine, name).await?;
    let (mut args, conversation, _) = crate::server::prepare_call_args(engine, name, args);
    // Same turn count as the MCP server: preflights since the chat's last session write.
    if name == "ax_preflight" {
        let turns = engine.turns().on_preflight(&conversation);
        args[crate::tools::TURNS_ARG] = serde_json::json!(turns);
    }
    let session_write = name == "ax_session"
        && matches!(
            args.get("action").and_then(Value::as_str),
            Some("add" | "update" | "compact" | "clear")
        );
    engine.wait_for_catch_up(name).await;
    let result = {
        let mut guard = engine.lock_ax().await;
        let ax = guard.as_mut().ok_or("ax not initialized")?;
        ToolHandler::call_tool(ax, name, args).await?
    };
    if session_write {
        engine.turns().on_write(&conversation);
    }
    let result = crate::server::record_policy_delivery(engine, result);
    Ok(policy.annotate(engine.note_catch_up(name, result)))
}

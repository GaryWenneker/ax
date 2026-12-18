//! `ax_bridge`: messages and tasks between agents (ax.bridge v2). Same actions
//! and answers as `ax bridge` (ax_usage::bridge::ops). The calling agent is the
//! client's `clientInfo.name`, mapped through the `ax_agent` field of the
//! imported agents.json, or `AX_AGENT`. Hidden from the default tool list
//! (`AX_MCP_TOOLS=bridge` advertises it); always callable by name.

use ax_core::Ax;
use ax_usage::bridge::ops::{self, Identity};
use serde_json::{json, Value};

/// Private args key: the MCP client name of the connection (set by the server).
pub(crate) const CLIENT_ARG: &str = "__axClient";

/// The identity of an MCP call.
pub(crate) fn identity(params: &Value) -> Identity {
    Identity::mcp(params.get(CLIENT_ARG).and_then(Value::as_str))
}

/// Whether this call changes nothing in the store.
pub(crate) fn reads_only(params: &Value) -> bool {
    params
        .get("action")
        .and_then(Value::as_str)
        .is_none_or(|a| ops::READ_ACTIONS.contains(&a))
}

/// The arguments `ops` reads, from the tool's argument names. The CLI builds
/// the same object from its flags.
fn op_args(params: &Value) -> Value {
    let mut args = json!({});
    for key in [
        "to",
        "type",
        "thread",
        "payload",
        "priority",
        "inReplyTo",
        "requiresApproval",
        "references",
        "attachments",
        "expiresAt",
        "message",
        "messages",
        "all",
        "note",
        "limit",
        "since",
        "target",
        "source",
    ] {
        if let Some(v) = params.get(key).filter(|v| !v.is_null()) {
            args[key] = v.clone();
        }
    }
    args
}

pub async fn bridge_tool(ax: &Ax, params: Value) -> Result<Value, String> {
    let action = params
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("inbox");
    let pool = ax_usage::open_pool().await.map_err(|e| e.to_string())?;
    ops::run(
        &pool,
        action,
        &op_args(&params),
        &identity(&params),
        Some(ax.project_root()),
    )
    .await
}

/// The `<ax_inbox>` preflight block for the caller, or nothing.
pub(crate) async fn preflight_inbox(client: Option<&str>) -> Option<String> {
    let pool = ax_usage::open_pool().await.ok()?;
    let agent = Identity::mcp(client).resolve(&pool).await.ok()??;
    ops::inbox_block(&pool, &agent).await
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn ax_bridge_is_opt_in_and_its_schema_stays_small() {
        let tool = crate::tool_schemas::extra_tools()
            .into_iter()
            .find(|t| t["name"] == "ax_bridge")
            .expect("ax_bridge is in the catalog");
        let size = tool.to_string().len();
        assert!(size < 3_000, "ax_bridge schema is {size} bytes");
        assert!(!crate::tool_filter::is_core_tool("ax_bridge"));
        let actions: Vec<&str> = tool["inputSchema"]["properties"]["action"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a.as_str())
            .collect();
        assert_eq!(actions, ax_usage::bridge::ops::ACTIONS);
    }

    #[test]
    fn only_inbox_thread_tasks_and_findings_read_only() {
        for (action, read) in [
            ("inbox", true),
            ("thread", true),
            ("tasks", true),
            ("findings", true),
            ("read", false),
            ("ack", false),
            ("send", false),
            ("export", false),
            ("import", false),
        ] {
            assert_eq!(
                super::reads_only(&json!({ "action": action })),
                read,
                "{action}"
            );
        }
        assert!(super::reads_only(&json!({})));
    }

    #[test]
    fn the_client_name_comes_from_the_server_not_the_caller() {
        let forged = crate::request_context::public_args(json!({"__axClient": "user"}));
        assert!(forged.get("__axClient").is_none());
        let id = super::identity(&json!({"__axClient": "claude-code"}));
        assert_eq!(id.names.first().map(String::as_str), Some("claude-code"));
        assert_eq!(id.host.as_deref(), Some("claude-code"));
    }
}

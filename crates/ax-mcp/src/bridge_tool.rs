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

/// The identity of an MCP call: the connection's client and its ax chat.
pub(crate) fn identity(params: &Value) -> Identity {
    let session = params
        .get(crate::tools::CHAT_ARG)
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| ax_usage::session_from_args(params));
    Identity::mcp(params.get(CLIENT_ARG).and_then(Value::as_str)).in_session(session.as_deref())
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
        "remote",
        "keyEnv",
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
    if ops::REMOTE_ACTIONS.contains(&action) {
        return transfer(
            &pool,
            action,
            params.get("remote").and_then(Value::as_str),
            params.get("keyEnv").and_then(Value::as_str),
        )
        .await;
    }
    ops::run(
        &pool,
        action,
        &op_args(&params),
        &identity(&params),
        Some(ax.project_root()),
    )
    .await
}

/// Environment variable naming the remote MCP endpoint for push and pull.
pub const REMOTE_ENV: &str = "AX_BRIDGE_REMOTE";
/// Environment variable holding an API key for that endpoint.
pub const REMOTE_KEY_ENV: &str = "AX_BRIDGE_REMOTE_KEY";

fn env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// An endpoint push and pull may use: HTTPS, or plain HTTP on this machine
/// (the local `ax mcp remote serve`).
fn checked_url(url: &str) -> Result<String, String> {
    let parsed = url::Url::parse(url).map_err(|_| format!("{url} is not a URL"))?;
    let loopback = matches!(
        parsed.host_str(),
        Some("127.0.0.1" | "localhost" | "[::1]" | "::1")
    );
    if parsed.scheme() == "https" || (parsed.scheme() == "http" && loopback) {
        Ok(url.trim_end_matches('/').to_string())
    } else {
        Err(format!(
            "{url}: the ax remote server is reached over HTTPS (plain HTTP only on this machine)"
        ))
    }
}

/// The user's ax remote server for push and pull, in this order:
/// `remote` (`--remote`), `AX_BRIDGE_REMOTE`, else the one sign-in saved by
/// `ax mcp remote login`. The credential is the API key in `key_env`
/// (`--key-env`) or `AX_BRIDGE_REMOTE_KEY`, else that sign-in's access token.
pub async fn remote_target(
    action: &str,
    remote: Option<&str>,
    key_env: Option<&str>,
) -> Result<ax_usage::bridge::remote::Target, String> {
    use ax_usage::bridge::remote::{no_remote, Target};
    let remote = remote.map(str::trim).filter(|r| !r.is_empty());
    let (url, source) = match (remote, env(REMOTE_ENV)) {
        (Some(url), _) => (url.to_string(), "--remote".to_string()),
        (None, Some(url)) => (url, REMOTE_ENV.to_string()),
        (None, None) => {
            let saved: Vec<String> = ax_remote_client::credentials::connections()
                .unwrap_or_default()
                .into_iter()
                .filter(|c| {
                    c.users.is_empty()
                        || c.users
                            .iter()
                            .any(|u| u == ax_remote_client::credentials::USER_AX)
                })
                .map(|c| c.url)
                .collect();
            match saved.as_slice() {
                [] => return Err(no_remote(action)),
                [one] => (one.clone(), "ax mcp remote login".to_string()),
                many => {
                    return Err(format!(
                        "more than one ax remote server is signed in ({}); pass --remote <url> or set {REMOTE_ENV}",
                        many.join(", ")
                    ))
                }
            }
        }
    };
    let url = checked_url(&url)?;
    let token = match key_env.map(str::trim).filter(|k| !k.is_empty()) {
        Some(name) => env(name).ok_or_else(|| format!("set the API key for {url} in ${name}"))?,
        None => match env(REMOTE_KEY_ENV) {
            Some(key) => key,
            None => ax_remote_client::client::access_token(&url)
                .await
                .map_err(|e| {
                    format!(
                        "no credential for {url} ({e}): sign in with ax mcp remote login {url}, or put an API key in an environment variable and pass --key-env <VAR>"
                    )
                })?,
        },
    };
    Ok(Target { url, token, source })
}

/// `push` or `pull` with the user's ax remote server. The CLI calls this too.
pub async fn transfer(
    pool: &sqlx::SqlitePool,
    action: &str,
    remote: Option<&str>,
    key_env: Option<&str>,
) -> Result<Value, String> {
    let target = remote_target(action, remote, key_env).await?;
    ax_usage::bridge::remote::transfer(pool, action, &target).await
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
            ("push", false),
            ("pull", false),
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
        let with_chat = super::identity(&json!({"__axClient": "claude-code", "__axChat": "axs_1"}));
        assert_eq!(with_chat.session.as_deref(), Some("axs_1"));
    }

    #[test]
    fn push_and_pull_reach_https_or_this_machine_only() {
        assert!(super::checked_url("https://ax.example.com/mcp/p").is_ok());
        assert!(super::checked_url("http://127.0.0.1:7081/mcp/p").is_ok());
        assert!(super::checked_url("http://ax.example.com/mcp/p").is_err());
        assert!(super::checked_url("ftp://x").is_err());
    }
}

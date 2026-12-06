//! `ax tool` — call any ax MCP tool from the command line, through the MCP server's
//! own request pipeline.
//!
//! The call is a real `tools/call` request handled by `ax_mcp::server::handle_request`
//! in this process: the same argument checks, chat resolution, conversation reuse
//! cache (`[ax cache hit]`), context cache stubs, policy annotations, call log with
//! savings estimate, session events, durable transcript and verbose trace as a call
//! from an MCP client. The call log records it with transport `cli`. The chat is the
//! CLI session binding (`--session`, `AX_SESSION`, the current CLI session).
//!
//! `--turn` and `--agent-chat-id` pass the `turn` and `agentChatId` ids an MCP
//! client would send, so a write keeps its ids when it moves from MCP to the
//! CLI. A failed call exits with the ADR-002 status of its cause
//! (`ax_mcp::tools::reply_error_code`), or 1 when the cause is not known.

use std::io::Read;

use ax_mcp::tools::ErrorCode;
use serde_json::{json, Value};

use crate::coded_error;
use crate::commands::resolve_project_root;

pub struct ToolArgs {
    pub name: Option<String>,
    pub args: Option<String>,
    pub args_stdin: bool,
    pub list: bool,
    pub session: Option<String>,
    pub turn: Option<String>,
    pub agent_chat_id: Option<String>,
    pub path: Option<String>,
    pub json: bool,
}

pub async fn run(args: ToolArgs) -> Result<(), String> {
    let root = resolve_project_root(args.path.clone());
    // The pipeline records on background tasks; this process waits for them.
    ax_usage::track_background_writes();

    let Some(name) = args.name.clone().filter(|_| !args.list) else {
        let mut engine = crate::commands::cli_engine::engine_for(&root, None);
        return list(&mut engine, args.json).await;
    };
    let name = if name.starts_with("ax_") {
        name
    } else {
        format!("ax_{}", name.replace('-', "_"))
    };
    let mut arguments = read_arguments(&args)?;
    forward_id(&mut arguments, "turn", args.turn.as_deref())?;
    forward_id(&mut arguments, "agentChatId", args.agent_chat_id.as_deref())?;
    // A `session` in the arguments names the chat, as it does for an MCP client.
    let named = args.session.clone().or_else(|| {
        arguments
            .get("session")
            .and_then(Value::as_str)
            .map(str::to_owned)
    });
    let binding = ax_usage::cli_session::resolve(&root, named.as_deref()).await;
    if let Some(map) = arguments.as_object_mut() {
        map.insert("session".into(), json!(binding.session_id));
    }
    let mut engine = crate::commands::cli_engine::engine_for(&root, Some(&binding.session_id));
    // Same turn boundary as `ax preflight`: the previous turn is finished (its
    // memory written) and this prompt opens the next one.
    if name == "ax_preflight" && binding.origin != "hook-turn" {
        let prompt = arguments
            .get("prompt")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if !prompt.trim().is_empty() && crate::commands::turn_cmd::auto_turn_enabled() {
            let agent = ax_usage::detect_cli_agent();
            if let Err(error) = crate::commands::turn_cmd::begin_cli_turn(
                &root,
                &binding,
                &prompt,
                agent.as_deref(),
            )
            .await
            {
                ax_usage::log_cli(Some(&root), format!("cli turn not opened ({error})"));
            }
        }
    }

    let outcome = {
        let _spinner = crate::ui::SpinnerGuard::new(format!("running {name}"), false);
        ax_mcp::server::handle_request(
            &mut engine,
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        )
        .await
    };
    crate::commands::cli_engine::save(&engine, &root, Some(&binding.session_id));
    if !outcome.verbose_lines.is_empty() {
        ax_mcp::verbose::append_verbose_log_file(&outcome.verbose_lines, Some(&root));
    }
    ax_usage::wait_for_background_writes().await;

    let reply = match outcome.result {
        Ok(reply) => reply,
        Err(message) => {
            return Err(rpc_failure(
                message,
                outcome.error_code,
                outcome.error_data.as_ref(),
            ))
        }
    };
    let is_error = reply
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&reply).map_err(|e| e.to_string())?
        );
    } else {
        println!("{}", reply_text(&reply));
    }
    if is_error {
        return Err(reply_failure(&name, &reply));
    }
    Ok(())
}

/// Put an id flag into the arguments under the key an MCP client uses. The
/// same key in `--args` must then name the same id.
fn forward_id(arguments: &mut Value, key: &str, value: Option<&str>) -> Result<(), String> {
    let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(());
    };
    let Some(map) = arguments.as_object_mut() else {
        return Ok(());
    };
    match map.get(key).and_then(Value::as_str) {
        Some(given) if given != value => Err(coded_error(
            ErrorCode::Invalid,
            format!("--args names {key} {given:?} but the flag names {value:?}"),
        )),
        _ => {
            map.insert(key.into(), json!(value));
            Ok(())
        }
    }
}

/// The error for an `isError` reply, carrying its ADR-002 code when the
/// cause is known (exit 3 to 11), else a plain error (exit 1).
fn reply_failure(name: &str, reply: &Value) -> String {
    let message = format!("{name} returned an error");
    match ax_mcp::tools::reply_error_code(name, reply) {
        Some(code) => coded_error(code, message),
        None => message,
    }
}

/// The error for a request the server refused before the tool ran
/// (JSON-RPC error): its data's taxonomy code, else rejected arguments are
/// `invalid` and an unknown method `unsupported`; anything else exits 1.
fn rpc_failure(message: String, rpc_code: i32, data: Option<&Value>) -> String {
    let code = data
        .and_then(|d| d.get("code"))
        .and_then(Value::as_str)
        .and_then(ErrorCode::parse)
        .or(match rpc_code {
            ax_mcp::transport::INVALID_PARAMS => Some(ErrorCode::Invalid),
            ax_mcp::transport::METHOD_NOT_FOUND => Some(ErrorCode::Unsupported),
            _ => None,
        });
    match code {
        Some(code) => coded_error(code, message),
        None => message,
    }
}

/// Every tool the MCP server offers for this project, with its description.
async fn list(engine: &mut ax_mcp::McpEngine, json_out: bool) -> Result<(), String> {
    let tools = ax_mcp::server::handle_request(engine, "tools/list", json!({}))
        .await
        .result?;
    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&tools).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    let entries = tools
        .get("tools")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    println!(
        "{} MCP tools, callable as `ax tool <name> --args '<json>'`:\n",
        entries.len()
    );
    for tool in &entries {
        let name = tool.get("name").and_then(Value::as_str).unwrap_or("?");
        let description = tool
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .lines()
            .next()
            .unwrap_or("");
        let short: String = description.chars().take(100).collect();
        println!("  {name:<28} {short}");
    }
    Ok(())
}

fn read_arguments(args: &ToolArgs) -> Result<Value, String> {
    let raw = if args.args_stdin {
        let mut buf = String::new();
        std::io::stdin()
            .read_to_string(&mut buf)
            .map_err(|e| coded_error(ErrorCode::Invalid, e))?;
        buf
    } else {
        args.args.clone().unwrap_or_default()
    };
    if raw.trim().is_empty() {
        return Ok(json!({}));
    }
    let value: Value = serde_json::from_str(&raw)
        .map_err(|e| coded_error(ErrorCode::Invalid, format!("--args is not JSON: {e}")))?;
    if !value.is_object() {
        return Err(coded_error(
            ErrorCode::Invalid,
            "--args must be a JSON object",
        ));
    }
    Ok(value)
}

/// The text an MCP client shows for a `tools/call` reply.
fn reply_text(reply: &Value) -> String {
    let parts: Vec<&str> = reply
        .get("content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|c| c.get("text").and_then(Value::as_str))
        .collect();
    if parts.is_empty() {
        serde_json::to_string_pretty(reply).unwrap_or_default()
    } else {
        parts.join("\n")
    }
}

/// Command-line form of `ax tool`.
#[derive(clap::Args, Debug, Clone)]
pub struct ToolCli {
    /// MCP tool name (`ax_explore`, or `explore`); omit with --list
    pub name: Option<String>,
    /// Tool arguments as a JSON object, as an MCP client sends them
    #[arg(long, value_name = "JSON")]
    pub args: Option<String>,
    /// Read the JSON arguments from stdin
    #[arg(long = "args-stdin", action = clap::ArgAction::SetTrue, conflicts_with = "args")]
    pub args_stdin: bool,
    /// List every MCP tool this project offers
    #[arg(long)]
    pub list: bool,
    /// Chat session (default: AX_SESSION or the current CLI session)
    #[arg(long)]
    pub session: Option<String>,
    /// Turn id, passed to the tool as `turn`
    #[arg(long)]
    pub turn: Option<String>,
    /// Agent chat id, passed to the tool as `agentChatId`
    #[arg(long = "agent-chat-id", value_name = "ID")]
    pub agent_chat_id: Option<String>,
    #[arg(long, value_name = "DIR")]
    pub path: Option<String>,
    /// Print the full MCP reply (content, structuredContent, isError)
    #[arg(long)]
    pub json: bool,
}

impl From<ToolCli> for ToolArgs {
    fn from(c: ToolCli) -> Self {
        ToolArgs {
            name: c.name,
            args: c.args,
            args_stdin: c.args_stdin,
            list: c.list,
            session: c.session,
            turn: c.turn,
            agent_chat_id: c.agent_chat_id,
            path: c.path,
            json: c.json,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reply_text_is_what_an_mcp_client_shows() {
        let reply = json!({"content":[{"type":"text","text":"a"},{"type":"text","text":"b"}]});
        assert_eq!(reply_text(&reply), "a\nb");
    }

    #[test]
    fn arguments_must_be_a_json_object() {
        let mut a = ToolArgs {
            name: Some("ax_status".into()),
            args: Some("[1]".into()),
            args_stdin: false,
            list: false,
            session: None,
            turn: None,
            agent_chat_id: None,
            path: None,
            json: false,
        };
        assert!(read_arguments(&a).is_err());
        a.args = Some("{\"query\":\"x\"}".into());
        assert_eq!(read_arguments(&a).unwrap()["query"], "x");
        a.args = None;
        assert_eq!(read_arguments(&a).unwrap(), json!({}));
        a.args = Some("{not json".into());
        assert_eq!(crate::error_exit(&read_arguments(&a).unwrap_err()).0, 9);
    }

    fn failed(text: &str, structured: Option<Value>) -> Value {
        let mut reply = json!({
            "content": [{"type": "text", "text": format!("Error: {text}")}],
            "isError": true,
        });
        if let Some(structured) = structured {
            reply["structuredContent"] = structured;
        }
        reply
    }

    #[test]
    fn an_is_error_reply_exits_with_the_status_of_its_cause() {
        let exit = |name: &str, reply: &Value| crate::error_exit(&reply_failure(name, reply));
        let unknown_tool = failed(
            "unknown tool: ax_nope",
            Some(json!({"error": "unknown tool: ax_nope"})),
        );
        assert_eq!(
            exit("ax_nope", &unknown_tool),
            (3, "ax_nope returned an error".to_string())
        );
        assert_eq!(exit("ax_remember", &failed("body required", None)).0, 9);
        let refused = failed(
            "denied",
            Some(json!({"error": "denied", "errorData": {"code": "prohibited"}})),
        );
        assert_eq!(exit("ax_guard", &refused).0, 8);
        let disabled = failed("offline import is disabled in ax.json", None);
        assert_eq!(exit("ax_offline", &disabled).0, 4);
        assert_eq!(
            exit("ax_status", &failed("database is locked", None)),
            (1, "ax_status returned an error".to_string())
        );
    }

    #[test]
    fn a_request_refused_before_the_tool_ran_exits_with_its_status() {
        use ax_mcp::transport::{INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND};
        let exit = |code: i32, data: Option<Value>| {
            crate::error_exit(&rpc_failure("refused".into(), code, data.as_ref()))
        };
        assert_eq!(exit(INVALID_PARAMS, None), (9, "refused".to_string()));
        assert_eq!(exit(METHOD_NOT_FOUND, None).0, 3);
        assert_eq!(exit(INTERNAL_ERROR, None).0, 1);
        assert_eq!(
            exit(INTERNAL_ERROR, Some(json!({"code": "unauthorised"}))).0,
            7
        );
    }

    #[test]
    fn id_flags_reach_the_tool_under_the_mcp_keys() {
        let mut arguments = json!({"body": "x"});
        forward_id(&mut arguments, "turn", Some("turn-1")).unwrap();
        forward_id(&mut arguments, "agentChatId", Some("chat-9")).unwrap();
        forward_id(&mut arguments, "turn", None).unwrap();
        assert_eq!(
            arguments,
            json!({"body": "x", "turn": "turn-1", "agentChatId": "chat-9"})
        );
        // The same id twice is fine; two different ids are a usage mistake.
        forward_id(&mut arguments, "turn", Some("turn-1")).unwrap();
        let clash = forward_id(&mut arguments, "turn", Some("turn-2")).unwrap_err();
        assert_eq!(crate::error_exit(&clash).0, 9);
        assert_eq!(arguments["turn"], "turn-1");
    }
}

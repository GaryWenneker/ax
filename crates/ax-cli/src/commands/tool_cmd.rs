//! `ax tool` — call any ax MCP tool from the command line, through the MCP server's
//! own request pipeline.
//!
//! The call is a real `tools/call` request handled by `ax_mcp::server::handle_request`
//! in this process: the same argument checks, chat resolution, conversation reuse
//! cache (`[ax cache hit]`), context cache stubs, policy annotations, call log with
//! savings estimate, session events, durable transcript and verbose trace as a call
//! from an MCP client. The call log records it with transport `cli`. The chat is the
//! CLI session binding (`--session`, `AX_SESSION`, the current CLI session).

use std::io::Read;

use serde_json::{json, Value};

use crate::commands::resolve_project_root;

pub struct ToolArgs {
    pub name: Option<String>,
    pub args: Option<String>,
    pub args_stdin: bool,
    pub list: bool,
    pub schema: bool,
    pub session: Option<String>,
    pub path: Option<String>,
    pub json: bool,
}

/// `ax_explore`, `explore` and `explore-x` all name `ax_explore`/`ax_explore_x`.
fn tool_name(name: &str) -> String {
    if name.starts_with("ax_") {
        name.to_string()
    } else {
        format!("ax_{}", name.replace('-', "_"))
    }
}

pub async fn run(args: ToolArgs) -> Result<(), String> {
    let root = resolve_project_root(args.path.clone());
    // The pipeline records on background tasks; this process waits for them.
    ax_usage::track_background_writes();

    let Some(name) = args.name.clone().filter(|_| !args.list) else {
        let mut engine = crate::commands::cli_engine::engine_for(&root, None);
        return list(&mut engine, args.json).await;
    };
    let name = tool_name(&name);
    if args.schema {
        let mut engine = crate::commands::cli_engine::engine_for(&root, None);
        return schema(&mut engine, &name, args.json).await;
    }
    let mut arguments = read_arguments(&args)?;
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
                false,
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

    let reply = outcome.result?;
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
        return Err(format!("{name} returned an error"));
    }
    Ok(())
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

/// `ax tool <name> --schema`: the tool's description and arguments, from the
/// same `inputSchema` an MCP client reads in `tools/list`.
async fn schema(engine: &mut ax_mcp::McpEngine, name: &str, json_out: bool) -> Result<(), String> {
    let tools = ax_mcp::server::handle_request(engine, "tools/list", json!({}))
        .await
        .result?;
    let listed = tools
        .get("tools")
        .and_then(Value::as_array)
        .and_then(|all| {
            all.iter()
                .find(|t| t.get("name").and_then(Value::as_str) == Some(name))
        })
        .cloned();
    // A tool `AX_MCP_TOOLS` keeps out of `tools/list` (ax_track, ax_offline, ...) is
    // still callable by name, so its schema comes from the full registry.
    let tool = listed
        .or_else(|| unlisted_tool(name))
        .ok_or_else(|| format!("no MCP tool named {name}; `ax tool --list` shows them"))?;
    let tool = &tool;
    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(tool).map_err(|e| e.to_string())?
        );
    } else {
        print!("{}", render_schema(tool));
    }
    Ok(())
}

/// The definition of a tool that is not in the filtered `tools/list`.
fn unlisted_tool(name: &str) -> Option<Value> {
    ax_mcp::tool_catalog::registry()
        .into_iter()
        .find(|t| t.get("name").and_then(Value::as_str) == Some(name))
}

/// A JSON Schema type as one short word: `string`, `array of string`,
/// `integer|string` for an `anyOf`.
fn schema_type(prop: &Value) -> String {
    if let Some(alts) = prop
        .get("anyOf")
        .or_else(|| prop.get("oneOf"))
        .and_then(Value::as_array)
    {
        let names: Vec<String> = alts.iter().map(schema_type).collect();
        return names.join("|");
    }
    let base = match prop.get("type") {
        Some(Value::String(t)) => t.clone(),
        Some(Value::Array(ts)) => ts
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("|"),
        _ => "any".into(),
    };
    if base == "array" {
        if let Some(items) = prop.get("items") {
            return format!("array of {}", schema_type(items));
        }
    }
    base
}

/// Human-readable help for one MCP tool: description, then one line per
/// argument with its type, `required`, allowed values, default and
/// description.
fn render_schema(tool: &Value) -> String {
    let name = tool.get("name").and_then(Value::as_str).unwrap_or("?");
    let description = tool
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let mut out = format!("{name}\n");
    if !description.is_empty() {
        out.push_str(&format!("\n{description}\n"));
    }
    let input = tool.get("inputSchema").cloned().unwrap_or(Value::Null);
    let required: Vec<&str> = input
        .get("required")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let props = input.get("properties").and_then(Value::as_object);
    match props {
        Some(props) if !props.is_empty() => {
            out.push_str("\nArguments:\n");
            for (key, prop) in props {
                let mut head = format!("  {key} ({}", schema_type(prop));
                if required.contains(&key.as_str()) {
                    head.push_str(", required");
                }
                head.push(')');
                out.push_str(&head);
                out.push('\n');
                if let Some(values) = prop.get("enum").and_then(Value::as_array) {
                    let values: Vec<String> = values
                        .iter()
                        .map(|v| v.as_str().map(str::to_owned).unwrap_or(v.to_string()))
                        .collect();
                    out.push_str(&format!("      one of: {}\n", values.join(", ")));
                }
                if let Some(default) = prop.get("default") {
                    out.push_str(&format!("      default: {default}\n"));
                }
                if let Some(text) = prop.get("description").and_then(Value::as_str) {
                    for line in text.trim().lines() {
                        out.push_str(&format!("      {line}\n"));
                    }
                }
            }
        }
        _ => out.push_str("\nArguments: none\n"),
    }
    let example = required
        .first()
        .map(|k| format!("{{\"{k}\": ...}}"))
        .unwrap_or_else(|| "{}".into());
    out.push_str(&format!("\nCall: ax tool {name} --args '{example}'\n"));
    out
}

fn read_arguments(args: &ToolArgs) -> Result<Value, String> {
    let raw = if args.args_stdin {
        let mut buf = String::new();
        std::io::stdin()
            .read_to_string(&mut buf)
            .map_err(|e| e.to_string())?;
        buf
    } else {
        args.args.clone().unwrap_or_default()
    };
    if raw.trim().is_empty() {
        return Ok(json!({}));
    }
    let value: Value =
        serde_json::from_str(&raw).map_err(|e| format!("--args is not JSON: {e}"))?;
    if !value.is_object() {
        return Err("--args must be a JSON object".into());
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
    /// Print the tool's description and arguments (types, required, allowed
    /// values) from its MCP input schema instead of calling it
    #[arg(long, requires = "name", conflicts_with_all = ["args", "args_stdin", "list"])]
    pub schema: bool,
    /// Chat session (default: AX_SESSION or the current CLI session)
    #[arg(long)]
    pub session: Option<String>,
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
            schema: c.schema,
            session: c.session,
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
    fn short_names_resolve_to_the_mcp_tool() {
        assert_eq!(tool_name("durable"), "ax_durable");
        assert_eq!(tool_name("project-memory"), "ax_project_memory");
        assert_eq!(tool_name("ax_explore"), "ax_explore");
    }

    #[test]
    fn schema_lists_every_argument_with_type_required_and_enum() {
        let tool = json!({
            "name": "ax_durable",
            "description": "Store durable state.",
            "inputSchema": {
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": {"type": "string", "enum": ["put", "get"], "description": "What to do"},
                    "files": {"anyOf": [{"type": "array", "items": {"type": "string"}}, {"type": "string"}]},
                    "limit": {"type": "integer", "default": 10}
                }
            }
        });
        let text = render_schema(&tool);
        assert!(
            text.starts_with("ax_durable\n\nStore durable state.\n"),
            "{text}"
        );
        assert!(
            text.contains(
                "  action (string, required)\n      one of: put, get\n      What to do\n"
            ),
            "{text}"
        );
        assert!(
            text.contains("  files (array of string|string)\n"),
            "{text}"
        );
        assert!(
            text.contains("  limit (integer)\n      default: 10\n"),
            "{text}"
        );
        assert!(
            text.contains("Call: ax tool ax_durable --args '{\"action\": ...}'"),
            "{text}"
        );
    }

    #[test]
    fn a_tool_left_out_of_the_default_list_still_has_its_schema() {
        let tool = unlisted_tool("ax_track").expect("ax_track is in the registry");
        assert!(render_schema(&tool).contains("ax_track"));
        assert!(unlisted_tool("ax_no_such_tool").is_none());
    }

    #[test]
    fn schema_without_arguments_says_so() {
        let text = render_schema(&json!({"name": "ax_status", "inputSchema": {"type": "object"}}));
        assert!(text.contains("Arguments: none"), "{text}");
        assert!(text.contains("--args '{}'"), "{text}");
    }

    #[test]
    fn arguments_must_be_a_json_object() {
        let mut a = ToolArgs {
            name: Some("ax_status".into()),
            args: Some("[1]".into()),
            args_stdin: false,
            list: false,
            schema: false,
            session: None,
            path: None,
            json: false,
        };
        assert!(read_arguments(&a).is_err());
        a.args = Some("{\"query\":\"x\"}".into());
        assert_eq!(read_arguments(&a).unwrap()["query"], "x");
        a.args = None;
        assert_eq!(read_arguments(&a).unwrap(), json!({}));
    }
}

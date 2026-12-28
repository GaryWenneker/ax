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
    pub all: bool,
    pub schema: bool,
    pub session: Option<String>,
    pub path: Option<String>,
    pub json: bool,
}

/// `ax_explore`, `explore` and `explore-x` all name `ax_explore`/`ax_explore_x`.
fn tool_name(name: &str) -> String {
    ax_mcp::any_tool::canonical_name(name)
}

pub async fn run(args: ToolArgs) -> Result<(), String> {
    let root = resolve_project_root(args.path.clone());
    // The pipeline records on background tasks; this process waits for them.
    ax_usage::track_background_writes();

    let Some(name) = args.name.clone().filter(|_| !args.list) else {
        let mut engine = crate::commands::cli_engine::engine_for(&root, None);
        return list(&mut engine, args.all, args.json).await;
    };
    let name = tool_name(&name);
    if args.schema {
        return schema(&name, args.json);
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

/// One line of a tool list: the name and the start of what it does.
fn list_line(name: &str, description: &str) -> String {
    let first = description.lines().next().unwrap_or("");
    let short: String = first.chars().take(100).collect();
    format!("  {name:<28} {short}")
}

/// The tools `tools/list` shows for this project, with their descriptions. With
/// `all`, also the tools `AX_MCP_TOOLS` keeps out of that list: they are called
/// the same way.
async fn list(engine: &mut ax_mcp::McpEngine, all: bool, json_out: bool) -> Result<(), String> {
    let tools = ax_mcp::server::handle_request(engine, "tools/list", json!({}))
        .await
        .result?;
    let entries = tools
        .get("tools")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let listed: Vec<String> = entries
        .iter()
        .filter_map(|tool| tool.get("name").and_then(Value::as_str))
        .map(str::to_owned)
        .collect();
    let unlisted = ax_mcp::any_tool::not_listed(&listed);
    if json_out {
        let shown = if all {
            // Every definition in full, whatever the catalog lists or shortens.
            let mut every: Vec<Value> = listed
                .iter()
                .chain(unlisted.iter().map(|(name, _)| name))
                .filter_map(|name| ax_mcp::any_tool::full_definition(name))
                .collect();
            every.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
            json!({ "tools": every })
        } else {
            tools
        };
        println!(
            "{}",
            serde_json::to_string_pretty(&shown).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    println!(
        "{} MCP tools, callable as `ax tool <name> --args '<json>'`:\n",
        entries.len()
    );
    for tool in &entries {
        let name = tool.get("name").and_then(Value::as_str).unwrap_or("?");
        let description = tool
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("");
        println!("{}", list_line(name, description));
    }
    if unlisted.is_empty() {
        return Ok(());
    }
    if all {
        println!(
            "\n{} more are not in tools/list (AX_MCP_TOOLS) and are called the same way:\n",
            unlisted.len()
        );
        for (name, summary) in &unlisted {
            println!("{}", list_line(name, summary));
        }
    } else {
        println!(
            "\n{} more are not in tools/list and are called the same way: ax tool --list --all",
            unlisted.len()
        );
    }
    Ok(())
}

/// `ax tool <name> --schema`: the tool's description and every argument, from
/// its full definition. `AX_MCP_TOOLS` decides what `tools/list` shows, never
/// what a tool takes; `ax_tool` with `schema: true` returns the same text.
fn schema(name: &str, json_out: bool) -> Result<(), String> {
    let tool = ax_mcp::any_tool::full_definition(name)
        .ok_or_else(|| format!("no MCP tool named {name}; `ax tool --list --all` shows them"))?;
    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&tool).map_err(|e| e.to_string())?
        );
    } else {
        print!(
            "{}",
            ax_mcp::any_tool::render_schema(&tool, ax_mcp::any_tool::CallForm::Cli)
        );
    }
    Ok(())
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
    /// List the MCP tools this project's `tools/list` shows
    #[arg(long)]
    pub list: bool,
    /// With --list: also the tools `AX_MCP_TOOLS` keeps out of that list
    #[arg(long, requires = "list")]
    pub all: bool,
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
            all: c.all,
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
    fn a_list_line_is_the_name_and_the_first_hundred_characters() {
        assert_eq!(
            list_line("ax_cost", "estimated model cost\nsecond line"),
            "  ax_cost                      estimated model cost"
        );
        let long = "x".repeat(140);
        assert_eq!(list_line("ax_a", &long).trim_start().len(), 4 + 25 + 100);
    }

    #[test]
    fn a_tool_left_out_of_the_default_list_still_has_its_schema() {
        assert!(schema("ax_track", false).is_ok());
        assert!(schema("ax_cost", true).is_ok());
        let missing = schema("ax_no_such_tool", false).unwrap_err();
        assert!(
            missing.contains("no MCP tool named ax_no_such_tool"),
            "{missing}"
        );
    }

    #[test]
    fn arguments_must_be_a_json_object() {
        let mut a = ToolArgs {
            name: Some("ax_status".into()),
            args: Some("[1]".into()),
            args_stdin: false,
            list: false,
            all: false,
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

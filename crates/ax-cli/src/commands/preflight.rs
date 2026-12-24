//! `ax preflight` — shared context engine (same as `ax_preflight` MCP tool).

use std::io::Read;
use std::path::Path;

use serde_json::{json, Value};

use crate::commands::resolve_project_root;

pub struct PreflightArgs {
    pub path: Option<String>,
    pub prompt: Option<String>,
    pub prompt_stdin: bool,
    pub files: Vec<String>,
    pub session: Option<String>,
    pub context_mode: Option<String>,
    pub known_context: Option<String>,
    pub branch: Option<String>,
    pub context_reset: bool,
    pub json: bool,
    /// Follow-up of an <ax_model_pending> reply.
    pub model_job: Option<String>,
    pub skip: bool,
    pub model_wait_ms: Option<u64>,
    /// The `<ax_ctx>` marker of this agent context (see `--ctx`).
    pub ctx: Option<String>,
    /// Blocks of the last preflight the agent used.
    pub used: Option<String>,
}

pub async fn run(args: PreflightArgs) -> Result<(), String> {
    let root = resolve_project_root(args.path.clone());
    // F-033: outside every project, the global and personal policy and the
    // default project's memories, marked as having no project.
    if args.model_job.is_none() && crate::commands::find_project_root(&root).is_none() {
        let prompt = if args.prompt_stdin {
            read_stdin()?
        } else {
            args.prompt.clone().unwrap_or_default()
        };
        let result = ax_mcp::projectless::preflight(&json!({ "prompt": prompt })).await?;
        return print_result(&result, args.json);
    }
    // A follow-up for the answer model's step belongs to the turn its preflight opened:
    // no new turn, no new title.
    if let Some(job) = &args.model_job {
        let mut params = json!({
            "modelJob": job,
            "choice": if args.skip { "skip" } else { "wait" },
        });
        if let Some(ms) = args.model_wait_ms {
            params["modelWaitMs"] = json!(ms);
        }
        if let Some(session) = &args.session {
            params["session"] = json!(session);
        }
        if let Some(ctx) = &args.ctx {
            params["ctx"] = json!(ctx);
        }
        let result = invoke_shared_tool(&root, "ax_preflight", params).await?;
        return print_result(&result, args.json);
    }
    let prompt = if args.prompt_stdin {
        read_stdin()?
    } else {
        args.prompt.unwrap_or_default()
    };
    // Bind this call to a registered chat, as the MCP server does for its
    // connection: `--session`, `AX_SESSION`, the hook's turn, the project's
    // current CLI session, or a new one. The id is printed in `<ax_chat>`.
    let mut binding = ax_usage::cli_session::resolve(&root, args.session.as_deref()).await;
    // A preflight whose prompt is not the prompt of the hook's open turn comes
    // from another agent in that chat (a subagent): it gets a chat of its own,
    // linked to the parent, instead of the parent's chat and what it received.
    if let Some(forked) = ax_usage::cli_session::fork_for_other_caller(
        &root,
        &binding,
        args.session.as_deref(),
        &prompt,
    )
    .await
    {
        binding = forked;
    }
    // The first prompt titles the session; a session that has a title keeps it.
    {
        if let Some(title) = ax_usage::provisional_title(&prompt) {
            let _ = ax_usage::register_session(
                &root,
                ax_usage::RegisterSession {
                    session_id: binding.session_id.clone(),
                    source: "cli".into(),
                    title: Some(title),
                    ..ax_usage::RegisterSession::default()
                },
            )
            .await;
        }
    }
    // `ax preflight` runs once per turn, so in CLI mode it is the turn boundary:
    // it finishes the previous turn (writing its memory) and opens this one. A turn
    // an IDE hook opened is the hook's to close.
    if binding.origin != "hook-turn"
        && !prompt.trim().is_empty()
        && crate::commands::turn_cmd::auto_turn_enabled()
    {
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
    let mut params = json!({
        "prompt": prompt,
        "files": args.files,
        "context_reset": args.context_reset,
        "session": binding.session_id,
    });
    if let Some(mode) = &args.context_mode {
        params["contextMode"] = json!(mode);
    }
    if let Some(branch) = &args.branch {
        params["branch"] = json!(branch);
    }
    if let Some(known) = &args.known_context {
        params["known_context"] = json!(known);
    }
    if let Some(ms) = args.model_wait_ms {
        params["modelWaitMs"] = json!(ms);
    }
    if let Some(ctx) = &args.ctx {
        params["ctx"] = json!(ctx);
    }
    if let Some(used) = &args.used {
        params["used"] = json!(used);
    }

    // The call log, activity and session event are written once for every CLI
    // command in main (`record_cli_command` + `flush_cli_call`).
    let result = invoke_shared_tool(&root, "ax_preflight", params).await?;
    print_result(&result, args.json)
}

/// `ax preflight --eval <fixtures>`: run the regression set against this
/// project and fail when a case fails.
pub async fn run_eval(path: Option<String>, fixtures: &str, json_out: bool) -> Result<(), String> {
    let root = resolve_project_root(path);
    let raw = std::fs::read_to_string(fixtures).map_err(|e| format!("{fixtures}: {e}"))?;
    let set: ax_mcp::preflight_eval::EvalSet =
        serde_json::from_str(&raw).map_err(|e| format!("{fixtures}: {e}"))?;
    let results = ax_mcp::preflight_eval::run(&root, &set).await?;
    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&ax_mcp::preflight_eval::results_json(&results))
                .map_err(|e| e.to_string())?
        );
    } else {
        print!("{}", ax_mcp::preflight_eval::report(&results));
    }
    let failed = results.iter().filter(|r| !r.ok()).count();
    if failed > 0 {
        return Err(format!("{failed} preflight eval case(s) failed"));
    }
    Ok(())
}

fn print_result(result: &Value, json: bool) -> Result<(), String> {
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(result).map_err(|e| e.to_string())?
        );
    } else {
        println!("{}", ax_mcp::format_tool_result(result));
    }
    Ok(())
}

fn read_stdin() -> Result<String, String> {
    let mut buf = String::new();
    std::io::stdin()
        .read_to_string(&mut buf)
        .map_err(|e| e.to_string())?;
    Ok(buf)
}

/// In-process shared tool runtime (no MCP stdio transport).
///
/// Emits CLI-branded inbound/outbound lines so Logging shows the same
/// directions as MCP without faking the `[ax-mcp]` brand.
pub async fn invoke_shared_tool(root: &Path, name: &str, args: Value) -> Result<Value, String> {
    let args = with_cli_session(name, args);
    // Main's `flush_cli_call` stores the prompt (stdin for `ax turn begin`) and
    // the follow-up link with the command's call-log row.
    ax_usage::stash_cli_call_links(name, &args);
    let trace = ax_usage::ToolTrace::begin(Some(root), name, &args);
    let called = {
        // Cleared before the caller prints the result.
        let _spinner = crate::ui::SpinnerGuard::new(tool_activity(name), false);
        let session = ax_usage::session_from_args(&args);
        let mut engine = crate::commands::cli_engine::engine_for(root, session.as_deref());
        let called = ax_mcp::call_tool(&mut engine, name, args).await;
        crate::commands::cli_engine::save(&engine, root, session.as_deref());
        called
    };
    match called {
        Ok(result) => {
            let preview = result
                .get("text")
                .and_then(|v| v.as_str())
                .or_else(|| result.get("inject").and_then(|v| v.as_str()))
                .map(str::to_string)
                .unwrap_or_else(|| ax_mcp::format_tool_result(&result));
            trace.finish_ok(&preview);
            // Main's `flush_cli_call` logs this reply under the command's session.
            ax_usage::stash_cli_result(name, &result, &preview);
            Ok(result)
        }
        Err(e) => {
            trace.finish_err(&e);
            Err(e)
        }
    }
}

/// Tools that keep per-chat state get the CLI session when the caller named none,
/// so a CLI call lands in the same chat as the rest of the command.
fn with_cli_session(name: &str, mut args: Value) -> Value {
    if name == "ax_preflight" {
        // This process has no warm answer model; preflight knows to use a worker.
        if let Some(map) = args.as_object_mut() {
            map.insert(ax_mcp::preflight_model::CLI_ARG.into(), json!(true));
        }
    }
    if !matches!(name, "ax_preflight" | "ax_session" | "ax_durable") {
        return args;
    }
    if args.get("session").is_some() {
        return args;
    }
    if let (Some(session), Some(map)) = (ax_usage::process_session(), args.as_object_mut()) {
        map.insert("session".into(), json!(session));
    }
    args
}

/// What the spinner says ax is doing while `name` runs.
fn tool_activity(name: &str) -> &'static str {
    match name {
        "ax_preflight" => "loading rules, skills and context",
        "ax_session" => "updating the session",
        "ax_durable" => "updating the transcript",
        "ax_remember" => "saving the memory",
        "ax_recall" => "recalling memories",
        _ => "working",
    }
}

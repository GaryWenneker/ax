//! `ax admin log|governance` (AX-SPEC-INTELLIGENCE-001 P13.G, plan
//! decisions 5 and 6): the same read-only answers as the remote `ax_admin`
//! tool (`ax_mcp::admin_tool`), read on the machine that holds the project.
//! The local stdio MCP server does not serve `ax_admin`
//! (`ADMIN_LOCAL_MCP_EXCEPTION`); this command is its local mapping.
//!
//! - `log`: the AX administrative actions recorded for one project in the
//!   machine's global database (settings changes by key, seeding writes,
//!   learned-memory admin actions, refusals), newest first. Not the call
//!   log (`ax logs`/`ax_logs`) and not the orchestration audit.
//! - `governance`: the project's governance state file when `ax.json` sets
//!   `governance.stateFile`, else `disabled`; Pink Gate is always PAUSED.

use ax_mcp::admin_tool;
use ax_mcp::tools::ErrorCode;
use serde_json::{json, Value};

use crate::commands::resolve_project_root;

/// `ax admin log`: `project` is the remote project id the rows carry; by
/// default the id `ax mcp remote init` gives this folder.
pub async fn run_log(
    project: Option<String>,
    subject_type: Option<String>,
    event: Option<String>,
    before: Option<i64>,
    limit: Option<u32>,
    json_out: bool,
) -> Result<(), String> {
    let root = resolve_project_root(None);
    let project = match project {
        Some(id) => id,
        None => ax_mcp::remote::setup::project_id_from_folder(&root).ok_or_else(|| {
            coded("invalid: this folder has no project id; pass --project".into())
        })?,
    };
    let args = json!({
        "action": "log",
        "subjectType": subject_type,
        "event": event,
        "before": before,
        "limit": limit,
    });
    let out = admin_tool::admin_tool(&root, &project, &args)
        .await
        .map_err(coded)?;
    if json_out {
        return print_json(&out);
    }
    print_log(&out);
    Ok(())
}

/// `ax admin governance`.
pub async fn run_governance(json_out: bool) -> Result<(), String> {
    let root = resolve_project_root(None);
    // The project id is not read by `governance`.
    let out = admin_tool::admin_tool(&root, "", &json!({ "action": "governance" }))
        .await
        .map_err(coded)?;
    if json_out {
        return print_json(&out);
    }
    print_governance(&out);
    Ok(())
}

/// An `ax_admin` error (`<code>: <message>`) with its exit status.
fn coded(message: String) -> String {
    match message
        .split_once(": ")
        .and_then(|(code, _)| ErrorCode::parse(code))
    {
        Some(code) => crate::coded_error(code, message),
        None => message,
    }
}

fn print_json(out: &Value) -> Result<(), String> {
    println!(
        "{}",
        serde_json::to_string_pretty(out).map_err(|e| e.to_string())?
    );
    Ok(())
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or("")
}

fn print_log(out: &Value) {
    println!("{}", text(&out["text"]));
    for row in out["rows"].as_array().into_iter().flatten() {
        let mut details: Vec<String> = row["details"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(key, _)| !matches!(key.as_str(), "project" | "via"))
            .map(|(key, value)| match value {
                Value::String(s) => format!("{key}={s}"),
                other => format!("{key}={other}"),
            })
            .collect();
        details.sort();
        println!(
            "{:>8}  {}  {}  {}",
            row["id"],
            text(&row["at"]),
            text(&row["event"]),
            details.join(" ")
        );
    }
    if let Some(next) = out["next"].as_i64() {
        println!("More: ax admin log --before {next}");
    }
}

fn print_governance(out: &Value) {
    println!("{}", text(&out["text"]));
    for phase in out["phases"].as_array().into_iter().flatten() {
        println!(
            "{}  {}  {}",
            text(&phase["id"]),
            text(&phase["status"]),
            text(&phase["title"])
        );
    }
    let gate = &out["pinkGate"];
    println!(
        "Pink Gate: {} (threshold {}, scoring {}, automatic activation {})",
        text(&gate["status"]),
        gate["threshold"],
        gate["scoringEnabled"],
        gate["automaticActivation"]
    );
    for warning in out["warnings"].as_array().into_iter().flatten() {
        println!("warning: {}", text(warning));
    }
}

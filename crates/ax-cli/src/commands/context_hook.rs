//! Hidden `ax context-hook` — Claude Code `PreCompact` / `SessionStart` hook
//! (and Cursor `preCompact` / `sessionStart`).
//!
//! When an agent's context window is compacted, cleared or resumed it no
//! longer holds the rule and skill bodies preflight sent it. The hook records
//! the time (`.ax/ctx-resets.json`); the next preflight that passes an older
//! `<ax_ctx>` marker gets the bodies again instead of references. Prints
//! nothing and never fails the agent.

use std::io::{self, IsTerminal, Read};
use std::path::PathBuf;

use crate::commands::find_project_root;

pub async fn run() -> Result<(), String> {
    if io::stdin().is_terminal() {
        return Ok(());
    }
    let mut raw = String::new();
    if io::stdin().read_to_string(&mut raw).is_err() {
        return Ok(());
    }
    let input: serde_json::Value = serde_json::from_str(&raw).unwrap_or(serde_json::Value::Null);
    let event = input
        .get("hook_event_name")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let source = input
        .get("source")
        .or_else(|| input.get("trigger"))
        .and_then(|v| v.as_str());
    if !ax_usage::context_reset::is_reset_event(event, source) {
        return Ok(());
    }
    let cwd = input
        .get("cwd")
        .and_then(|v| v.as_str())
        .map(PathBuf::from)
        .or_else(|| {
            input
                .get("workspace_roots")
                .and_then(|v| v.get(0))
                .and_then(|v| v.as_str())
                .map(PathBuf::from)
        })
        .or_else(|| std::env::current_dir().ok());
    let Some(cwd) = cwd else {
        return Ok(());
    };
    let root = find_project_root(&cwd).unwrap_or(cwd);
    let reason = match source {
        Some(source) => format!("{event}:{source}"),
        None => event.to_string(),
    };
    let _ = ax_usage::context_reset::record_reset(&root, &reason);
    Ok(())
}

//! Hidden `ax context-hook`: the hook of an agent's `PreCompact` and
//! `SessionStart` events (Claude Code), `preCompact` (Cursor, Copilot CLI).
//!
//! When an agent's context window is compacted, cleared or resumed it no
//! longer holds the rule and skill bodies preflight sent it. The hook records
//! the time (`.ax/ctx-resets.json`); the next preflight that passes an older
//! `<ax_ctx>` marker gets the bodies again instead of references.
//!
//! A compaction also takes the task out of the chat. For that event the hook
//! notes which chat it was, its branch, the commit `HEAD` names and the turn
//! it was in (`.ax/ctx-captures.json`); the chat's next prompt gets an
//! `<ax_recovery>` block built from the turns ax kept of it. Claude Code adds
//! what its `SessionStart` hook prints to the chat, so there the block is
//! printed at once: after an automatic compaction the agent goes on with the
//! same turn, and no prompt comes that could carry it. On every other event
//! the hook prints nothing, and it never fails the agent.

use std::io::{self, IsTerminal, Read};
use std::path::PathBuf;

use crate::commands::find_project_root;

/// `named` is the event when the agent's payload does not say it: Copilot
/// CLI sends none, so its hook is installed as `ax context-hook preCompact`.
pub async fn run(named: Option<String>) -> Result<(), String> {
    if io::stdin().is_terminal() {
        return Ok(());
    }
    let mut raw = String::new();
    if io::stdin().read_to_string(&mut raw).is_err() {
        return Ok(());
    }
    let input: serde_json::Value = serde_json::from_str(&raw).unwrap_or(serde_json::Value::Null);
    let Some(event) = event_of(&input, named.as_deref()) else {
        return Ok(());
    };
    if !ax_usage::context_reset::is_reset_event(&event.name, event.source.as_deref()) {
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
    let root = find_project_root(&cwd).unwrap_or_else(|| cwd.clone());
    let reason = event.reason();
    let _ = ax_usage::context_reset::record_reset(&root, &reason);
    if ax_usage::context_reset::is_compaction_event(&event.name, event.source.as_deref()) {
        if let Some(session) = session_of(&input) {
            let capture = ax_usage::context_reset::capture_now(&root, &cwd, &session, &reason);
            let _ = ax_usage::context_reset::record_capture(&root, capture);
            if event.starts_the_chat_again() {
                // Claiming the block here keeps the next prompt from getting it again.
                if let Some(block) = ax_mcp::recovery::block(&root, &session, "", false).await {
                    println!("{block}");
                }
            }
        }
    }
    Ok(())
}

/// A hook event and what set it off (`auto`, `manual`, `compact`, `clear`).
#[derive(Debug, PartialEq, Eq)]
struct Event {
    name: String,
    source: Option<String>,
}

impl Event {
    /// `SessionStart`: the one event whose output the agent adds to the chat.
    /// `PreCompact` runs before the compaction, so what it printed would be
    /// compacted away with the rest.
    fn starts_the_chat_again(&self) -> bool {
        self.name.eq_ignore_ascii_case("SessionStart")
    }

    fn reason(&self) -> String {
        match &self.source {
            Some(source) => format!("{}:{source}", self.name),
            None => self.name.clone(),
        }
    }
}

fn event_of(input: &serde_json::Value, named: Option<&str>) -> Option<Event> {
    let text = |key: &str| {
        input
            .get(key)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let name = text("hook_event_name").or_else(|| named.map(str::to_string))?;
    Some(Event {
        name,
        source: text("source").or_else(|| text("trigger")),
    })
}

/// The chat a payload names, under the id `ax turn-hook` keeps its turns by.
fn session_of(input: &serde_json::Value) -> Option<String> {
    let id = crate::commands::turn_hook::parse_input(input)?.conversation;
    ax_usage::session_from_args(&serde_json::json!({ "session": id }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_event_is_read_from_the_payload_or_from_the_command() {
        let claude =
            json!({"hook_event_name": "PreCompact", "trigger": "auto", "session_id": "s1"});
        let event = event_of(&claude, None).unwrap();
        assert_eq!(event.reason(), "PreCompact:auto");
        let started = json!({"hook_event_name": "SessionStart", "source": "compact"});
        assert_eq!(
            event_of(&started, None).unwrap().reason(),
            "SessionStart:compact"
        );
        // Copilot CLI names no event in its payload.
        let copilot = json!({"sessionId": "c1", "cwd": "/w", "trigger": "manual"});
        assert_eq!(event_of(&copilot, None), None);
        assert_eq!(
            event_of(&copilot, Some("preCompact")).unwrap().reason(),
            "preCompact:manual"
        );
        // What the payload says wins over what the command was installed as.
        assert_eq!(
            event_of(&claude, Some("preCompact")).unwrap().name,
            "PreCompact"
        );
    }

    #[test]
    fn the_chat_is_named_as_the_turn_hook_names_it() {
        assert_eq!(
            session_of(&json!({"session_id": "s1"})).as_deref(),
            Some("s1")
        );
        assert_eq!(
            session_of(&json!({"sessionId": "c1"})).as_deref(),
            Some("c1")
        );
        let cursor = json!({"conversation_id": "conv-1", "session_id": "s1"});
        assert_eq!(session_of(&cursor).as_deref(), Some("conv-1"));
        assert_eq!(session_of(&json!({"cwd": "/w"})), None);
        assert_eq!(session_of(&json!({"session_id": "not an id"})), None);
    }
}

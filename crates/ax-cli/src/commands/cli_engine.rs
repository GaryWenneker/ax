//! An in-process MCP engine for a CLI call that answers like the same MCP connection.
//!
//! An MCP server keeps per-connection state between calls: which rule and skill
//! bodies the agent already received (preflight sends each once), the graph reuse
//! namespace (`[ax cache hit]` for a repeated graph call in one chat) and the
//! preflight turns since the last session write. A CLI call is a new process, so
//! that state is saved per chat in `.ax/cli-state/<session>.json` after a call and
//! restored before the next.

use std::path::{Path, PathBuf};

/// Client name the engine reports for CLI calls.
pub(crate) const CLI_CLIENT: &str = "ax-cli";

fn state_path(root: &Path, session: &str) -> Option<PathBuf> {
    ax_usage::checked_session_id(session).ok()?;
    let usable = session
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
        && !session.chars().all(|c| c == '.');
    usable.then(|| {
        root.join(".ax")
            .join("cli-state")
            .join(format!("{session}.json"))
    })
}

/// A `cli` engine for `root`, with `session`'s saved connection state.
pub(crate) fn engine_for(root: &Path, session: Option<&str>) -> ax_mcp::McpEngine {
    let mut engine = ax_mcp::McpEngine::with_project_root(root.to_path_buf());
    engine.set_transport("cli");
    let restored = session
        .and_then(|s| state_path(root, s).map(|p| (s, p)))
        .and_then(|(s, p)| Some((s, std::fs::read(p).ok()?)))
        .and_then(|(s, raw)| Some((s, serde_json::from_slice::<serde_json::Value>(&raw).ok()?)));
    if let Some((session, state)) = restored {
        engine.import_chat_state(session, &state);
    }
    if engine.policy_sessions().client_name().is_empty() {
        engine.policy_sessions().set_client_name(CLI_CLIENT);
    }
    engine
}

/// Save the engine's connection state for `session` (best effort).
pub(crate) fn save(engine: &ax_mcp::McpEngine, root: &Path, session: Option<&str>) {
    let Some((session, path)) = session.and_then(|s| state_path(root, s).map(|p| (s, p))) else {
        return;
    };
    if !root.join(".ax").is_dir() {
        return;
    }
    let Ok(body) = serde_json::to_vec_pretty(&engine.export_chat_state(session)) else {
        return;
    };
    let _ = ax_utils::update_locked(&path, |_| Ok(Some(body)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_files_stay_inside_the_project() {
        let root = Path::new("/p");
        assert!(state_path(root, "axs_1").is_some());
        assert!(state_path(root, "../x").is_none());
        assert!(state_path(root, "..").is_none());
        assert!(state_path(root, "a/b").is_none());
    }

    #[test]
    fn delivered_bodies_and_turns_survive_a_new_process() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        let mut first = engine_for(dir.path(), Some("chat-1"));
        first.policy_sessions().observe_context(None, false);
        first.policy_sessions().view(
            Some("chat-1"),
            std::time::Instant::now(),
            std::time::Duration::from_secs(60),
        );
        first
            .policy_sessions()
            .record([("rule:x".to_string(), 3u64)]);
        first.turns().on_preflight("chat-1");
        first.turns().on_preflight("chat-1");
        let namespace = first.policy_sessions().context_namespace();
        save(&first, dir.path(), Some("chat-1"));

        let mut second = engine_for(dir.path(), Some("chat-1"));
        assert_eq!(second.policy_sessions().context_namespace(), namespace);
        assert_eq!(second.turns().on_preflight("chat-1"), 3);
        let view = second.policy_sessions().view(
            Some("chat-1"),
            std::time::Instant::now(),
            std::time::Duration::from_secs(60),
        );
        assert_eq!(view.delivered.get("rule:x"), Some(&3));
        assert_eq!(view.client_name, CLI_CLIENT);
    }
}

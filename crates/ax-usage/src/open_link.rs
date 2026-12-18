//! A link that opens a chat in the IDE it ran in (F-038).
//!
//! ax shows chat and session ids as a badge. Where the vendor has a link scheme
//! that opens one chat, the badge links to it; for every other vendor the badge
//! stays plain text, never a link that might be broken.
//!
//! Known schemes:
//!
//! - GitHub Copilot chats of the VS Code Agents window: the chat runs in its own
//!   scratch folder `~/.copilot/chats/<chat id>`, and VS Code opens it with
//!   `vscode://agents/agent-host-session/ahp-session/<chat id>` (from the
//!   chat's own `openLink`, `agent-host-session://` under the `vscode` scheme).
//!   The link names the chat folder, not the `session-state` id ax keeps as the
//!   session's chat id, so it is read from the folder the chat ran in.
//!
//! Claude Code, Cursor, Codex, Gemini and the VS Code Copilot Chat panel have
//! no documented link that opens one chat; their sessions get no link.

use std::collections::HashMap;
use std::path::Path;

use serde::Serialize;
use sqlx::Row;

/// A link that opens a chat in its IDE.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenLink {
    /// The URL; its scheme is one of [`LINK_SCHEMES`].
    pub url: String,
    /// The IDE it opens, for the badge's tooltip ("VS Code").
    pub ide: &'static str,
}

/// The schemes an open link may use. Anything else is never shown as a link.
pub const LINK_SCHEMES: &[&str] = &["vscode", "vscode-insiders"];

/// The chat folder id of a Copilot Agents chat: the folder right under
/// `.copilot/chats` in `dir` (either slash).
fn copilot_agents_chat(dir: &str) -> Option<String> {
    let parts: Vec<&str> = dir.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    let at = parts.windows(2).position(|w| {
        w[0].eq_ignore_ascii_case(".copilot") && w[1].eq_ignore_ascii_case("chats")
    })?;
    let id = parts.get(at + 2)?;
    let id = id.trim();
    let valid = !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    valid.then(|| id.to_string())
}

/// The link that opens a chat, from what ax keeps about it: the agent
/// (`copilot`, `claude`, …) and the folder the chat ran in. `None` when the
/// vendor has no known scheme.
pub fn ide_open_link(agent: Option<&str>, source_dir: Option<&str>) -> Option<OpenLink> {
    let agent = agent
        .map(|a| a.trim().to_ascii_lowercase())
        .unwrap_or_default();
    // A Copilot Agents chat runs in `~/.copilot/chats/<id>`; that folder alone names it, so
    // a session whose agent was not recorded is still linked.
    if agent.is_empty() || agent == "copilot" {
        if let Some(chat) = source_dir.and_then(copilot_agents_chat) {
            return Some(OpenLink {
                url: format!("vscode://agents/agent-host-session/ahp-session/{chat}"),
                ide: "VS Code",
            });
        }
    }
    None
}

/// The folder each session's chat ran in, from its recorded turns (the first
/// turn that kept one), for the sessions of `root` named in `session_ids`.
pub async fn session_source_dirs(root: &Path, session_ids: &[String]) -> HashMap<String, String> {
    let mut out = HashMap::new();
    if session_ids.is_empty() {
        return out;
    }
    let Ok(pool) = crate::project_store::open_project_pool(root).await else {
        return out;
    };
    let Ok(rows) = sqlx::query(
        "SELECT session_id, source_dir FROM ax_session_turn
         WHERE project_id = ?1 AND source_dir IS NOT NULL AND source_dir <> ''
           AND session_id IN (SELECT value FROM json_each(?2))
         ORDER BY session_id, seq, started_at_ms",
    )
    .bind(crate::context_cache::project_scope(root))
    .bind(serde_json::to_string(session_ids).unwrap_or_else(|_| "[]".into()))
    .fetch_all(&pool)
    .await
    else {
        return out;
    };
    for row in rows {
        if let (Ok(session), Ok(dir)) = (
            row.try_get::<String, _>("session_id"),
            row.try_get::<String, _>("source_dir"),
        ) {
            out.entry(session).or_insert(dir);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copilot_agents_chats_open_in_vs_code() {
        let link = ide_open_link(
            Some("copilot"),
            Some("/Users/me/.copilot/chats/99cef30c-5343-41db-8da1-b7ab29824075"),
        )
        .expect("an Agents chat has a link");
        assert_eq!(
            link.url,
            "vscode://agents/agent-host-session/ahp-session/99cef30c-5343-41db-8da1-b7ab29824075"
        );
        assert_eq!(link.ide, "VS Code");
        // Windows paths, a subfolder of the chat folder, and no agent recorded.
        let windows = ide_open_link(None, Some(r"C:\Users\me\.copilot\chats\abc-123\work"))
            .expect("the folder alone names the chat");
        assert!(windows.url.ends_with("/ahp-session/abc-123"));
        assert!(LINK_SCHEMES
            .iter()
            .any(|s| windows.url.starts_with(&format!("{s}://"))));
    }

    #[test]
    fn unknown_vendors_and_folders_get_no_link() {
        assert_eq!(
            ide_open_link(Some("copilot"), Some("/Users/me/dev/project")),
            None
        );
        assert_eq!(
            ide_open_link(Some("claude"), Some("/Users/me/.copilot/chats/abc")),
            None
        );
        assert_eq!(ide_open_link(Some("cursor"), None), None);
        assert_eq!(
            ide_open_link(Some("copilot"), Some("/Users/me/.copilot/chats")),
            None
        );
        // Nothing that could break out of the URL path.
        assert_eq!(
            ide_open_link(Some("copilot"), Some("/h/.copilot/chats/a?b=c")),
            None
        );
        assert_eq!(
            ide_open_link(Some("copilot"), Some("/h/.copilot/chats/a b")),
            None
        );
    }
}

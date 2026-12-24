//! Claude Code: `~/.claude/projects/<folder>/<session>.jsonl`. Side chains
//! (subagents), meta lines, tool calls and results, and requests that are only a
//! client wrapper are left out. Turns keep the transcript's `sessionId`, so they
//! meet the turns the Claude Code hooks logged.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{content_text, file_stamp, rfc3339_ms, safety, ChatTurn, SessionRef, SourceHome};

/// One request and the answer to it, as the transcript has them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedTurn {
    pub id: String,
    pub at_ms: i64,
    pub end_ms: i64,
    pub prompt: String,
    pub answer: String,
    /// The branch the request's line names (`gitBranch`); `None` when it
    /// names none or a detached `HEAD`.
    pub branch: Option<String>,
}

/// One session of a transcript file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedSession {
    pub session: String,
    pub cwd: Option<String>,
    pub turns: Vec<ImportedTurn>,
}

/// The sessions in one Claude Code transcript (JSON lines).
pub fn parse_claude_transcript(text: &str) -> Vec<ImportedSession> {
    let mut sessions: Vec<ImportedSession> = Vec::new();
    for raw in text.lines() {
        let Ok(line) = serde_json::from_str::<Value>(raw) else {
            continue;
        };
        let kind = line.get("type").and_then(Value::as_str).unwrap_or("");
        if !matches!(kind, "user" | "assistant")
            || line.get("isSidechain").and_then(Value::as_bool) == Some(true)
            || line.get("isMeta").and_then(Value::as_bool) == Some(true)
        {
            continue;
        }
        let (Some(session), Some(at_ms)) = (
            line.get("sessionId").and_then(Value::as_str),
            line.get("timestamp")
                .and_then(Value::as_str)
                .and_then(rfc3339_ms),
        ) else {
            continue;
        };
        let Some(text) = line
            .get("message")
            .and_then(|m| m.get("content"))
            .and_then(claude_text)
            .filter(|t| !t.trim().is_empty())
        else {
            continue;
        };
        let index = match sessions.iter().position(|s| s.session == session) {
            Some(index) => index,
            None => {
                sessions.push(ImportedSession {
                    session: session.to_string(),
                    cwd: None,
                    turns: Vec::new(),
                });
                sessions.len() - 1
            }
        };
        let entry = &mut sessions[index];
        if entry.cwd.is_none() {
            entry.cwd = line.get("cwd").and_then(Value::as_str).map(str::to_string);
        }
        if kind == "user" {
            if crate::session_registry::spoken_text(&text)
                .trim()
                .is_empty()
            {
                continue;
            }
            let id = line
                .get("uuid")
                .and_then(Value::as_str)
                .map_or_else(|| format!("import-{at_ms}"), |u| format!("import-{u}"));
            let branch = line
                .get("gitBranch")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|b| !b.is_empty() && *b != "HEAD")
                .map(str::to_string);
            entry.turns.push(ImportedTurn {
                id,
                at_ms,
                end_ms: at_ms,
                prompt: text,
                answer: String::new(),
                branch,
            });
        } else if let Some(turn) = entry.turns.last_mut() {
            if !turn.answer.is_empty() {
                turn.answer.push_str("\n\n");
            }
            turn.answer.push_str(&text);
            turn.end_ms = turn.end_ms.max(at_ms);
        }
    }
    sessions.retain(|s| !s.turns.is_empty());
    sessions
}

/// Only `text` parts: tool calls and tool results are not conversation text.
fn claude_text(content: &Value) -> Option<String> {
    match content {
        Value::Array(items) => {
            let parts: Vec<&str> = items
                .iter()
                .filter(|item| item.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|item| item.get("text").and_then(Value::as_str))
                .collect();
            (!parts.is_empty()).then(|| parts.join("\n"))
        }
        other => content_text(other),
    }
}

/// Session transcript files under `dir` (`<dir>/<folder>/<session>.jsonl`),
/// changed at or after `since_ms`. Subagent transcripts live one folder deeper
/// and are not read.
pub fn transcript_files(dir: &Path, since_ms: Option<i64>) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let Ok(projects) = std::fs::read_dir(dir) else {
        return files;
    };
    for project in projects.flatten() {
        let Ok(entries) = std::fs::read_dir(project.path()) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("jsonl") || !path.is_file() {
                continue;
            }
            let changed = file_stamp(&path).map_or(i64::MAX, |(m, _)| m);
            if since_ms.is_none_or(|since| changed >= since) {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

pub fn scan(home: &SourceHome, since_ms: Option<i64>) -> Vec<SessionRef> {
    transcript_files(&home.claude_projects, since_ms)
        .into_iter()
        .filter_map(|path| {
            let (mtime_ms, size) = file_stamp(&path)?;
            let id = path.file_stem()?.to_str()?.to_string();
            Some(SessionRef {
                external_id: id,
                path,
                mtime_ms,
                size,
                updated_ms: Some(mtime_ms),
                ..SessionRef::default()
            })
        })
        .collect()
}

pub fn read(session: &SessionRef) -> Result<super::SessionData, String> {
    let text = safety::read_text(&session.path)?;
    Ok(super::SessionData {
        turns: turns_of(&text),
        cwd: cwd_of(&text),
        title: None,
    })
}

/// Every turn of a transcript, with the session each belongs to.
pub fn turns_of(text: &str) -> Vec<ChatTurn> {
    let mut out = Vec::new();
    for session in parse_claude_transcript(text) {
        for turn in session.turns {
            out.push(ChatTurn {
                turn_key: turn.id,
                session: Some(session.session.clone()),
                at_ms: turn.at_ms,
                end_ms: turn.end_ms,
                prompt: turn.prompt,
                answer: turn.answer,
                branch: turn.branch,
            });
        }
    }
    out.sort_by_key(|t| t.at_ms);
    out
}

/// The folder the transcript's chat ran in.
pub fn cwd_of(text: &str) -> Option<String> {
    parse_claude_transcript(text)
        .into_iter()
        .find_map(|s| s.cwd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_names_the_branch_its_request_was_sent_on() {
        let line = |kind: &str, at: &str, branch: &str, text: &str| {
            serde_json::json!({
                "type": kind,
                "sessionId": "s-1",
                "timestamp": at,
                "uuid": at,
                "cwd": "/p/app",
                "gitBranch": branch,
                "message": { "content": text },
            })
            .to_string()
        };
        let text = [
            line(
                "user",
                "2026-01-02T10:00:00Z",
                "feat/ledger",
                "Round the total",
            ),
            line(
                "assistant",
                "2026-01-02T10:01:00Z",
                "feat/ledger",
                "Rounded.",
            ),
            line("user", "2026-01-02T10:02:00Z", "HEAD", "And now?"),
            line("assistant", "2026-01-02T10:03:00Z", "HEAD", "Nothing left."),
        ]
        .join("\n");
        let turns = turns_of(&text);
        assert_eq!(
            turns
                .iter()
                .map(|t| t.branch.as_deref())
                .collect::<Vec<_>>(),
            [Some("feat/ledger"), None],
            "a detached HEAD names no line of work"
        );
    }
}

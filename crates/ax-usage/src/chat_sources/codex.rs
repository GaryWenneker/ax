//! Codex: `~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl` (or `.jsonl.zst`), and
//! `~/.codex/archived_sessions/`. A rollout's first line is `session_meta`
//! (id, cwd); each request starts with `event_msg` `task_started` (its
//! `turn_id`), then `user_message`, then the `agent_message` answers. Tool calls,
//! reasoning, token counts and settings are left out. Subagent rollouts too, and
//! the turns Codex copied from another tool (`external-import-turn-N`).
//! The thread titles come from `~/.codex/state_5.sqlite` (read-only, optional).

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{file_stamp, rfc3339_ms, safety, spoken_prompt, ChatTurn, SessionRef, SourceHome};

pub fn roots(home: &SourceHome) -> Vec<PathBuf> {
    let codex = codex_home(home);
    vec![codex.join("sessions"), codex.join("archived_sessions")]
}

fn codex_home(home: &SourceHome) -> PathBuf {
    home.home.join(".codex")
}

fn is_rollout(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    name.starts_with("rollout-") && (name.ends_with(".jsonl") || name.ends_with(".jsonl.zst"))
}

/// The session id, folder and whether a subagent ran it, from `session_meta`.
fn meta_of(line: &str) -> Option<(String, Option<String>, bool)> {
    let line: Value = serde_json::from_str(line).ok()?;
    if line.get("type").and_then(Value::as_str) != Some("session_meta") {
        return None;
    }
    let payload = line.get("payload")?;
    let id = payload.get("id").and_then(Value::as_str)?.to_string();
    let cwd = payload
        .get("cwd")
        .and_then(Value::as_str)
        .map(str::to_string);
    // `source` is a word ("cli", "vscode", "exec") or, for a subagent, an object.
    let subagent = payload
        .get("source")
        .is_some_and(|s| s.is_object() && s.to_string().contains("subagent"));
    Some((id, cwd, subagent))
}

pub async fn scan(home: &SourceHome, since_ms: Option<i64>) -> Vec<SessionRef> {
    let titles = thread_titles(&codex_home(home).join("state_5.sqlite")).await;
    let mut out = Vec::new();
    for root in roots(home) {
        for entry in walkdir::WalkDir::new(&root)
            .max_depth(4)
            .into_iter()
            .flatten()
        {
            let path = entry.path();
            if !entry.file_type().is_file() || !is_rollout(path) {
                continue;
            }
            let Some((mtime_ms, size)) = file_stamp(path) else {
                continue;
            };
            if since_ms.is_some_and(|since| mtime_ms < since) {
                continue;
            }
            let Some((id, cwd, subagent)) = safety::first_line(path).as_deref().and_then(meta_of)
            else {
                continue;
            };
            if subagent {
                continue;
            }
            out.push(SessionRef {
                title: titles
                    .iter()
                    .find(|(t, _)| *t == id)
                    .map(|(_, n)| n.clone()),
                external_id: id,
                path: path.to_path_buf(),
                mtime_ms,
                size,
                cwd,
                updated_ms: Some(mtime_ms),
                ..SessionRef::default()
            });
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// `(thread id, title)` of every thread, read from a private copy of the index.
async fn thread_titles(db: &Path) -> Vec<(String, String)> {
    if !db.is_file() {
        return Vec::new();
    }
    let Ok(opened) = safety::open_sqlite(db, true).await else {
        return Vec::new();
    };
    sqlx::query_as::<_, (String, String)>(
        "SELECT id, COALESCE(NULLIF(name, ''), title) FROM threads WHERE title != '' OR name != ''",
    )
    .fetch_all(&opened.pool)
    .await
    .unwrap_or_default()
}

pub fn read(session: &SessionRef) -> Result<Vec<ChatTurn>, String> {
    Ok(parse_rollout(&safety::read_text(&session.path)?))
}

/// The requests and answers of one rollout.
pub fn parse_rollout(text: &str) -> Vec<ChatTurn> {
    let mut turns: Vec<ChatTurn> = Vec::new();
    let mut task: Option<String> = None;
    // Codex's own import of another tool's chats (`external-import-turn-N`) is a
    // copy of those chats, not a Codex conversation; ax reads the originals.
    let mut copied = false;
    let mut has_events = false;
    let lines: Vec<Value> = text
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .collect();
    for (index, line) in lines.iter().enumerate() {
        let at = line
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(rfc3339_ms)
            .unwrap_or(0);
        if line.get("type").and_then(Value::as_str) != Some("event_msg") {
            continue;
        }
        let Some(payload) = line.get("payload") else {
            continue;
        };
        match payload.get("type").and_then(Value::as_str) {
            Some("task_started") => {
                task = payload
                    .get("turn_id")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                copied = task
                    .as_deref()
                    .is_some_and(|t| t.starts_with("external-import"));
            }
            Some("user_message") => {
                has_events = true;
                if copied {
                    continue;
                }
                let raw = payload.get("message").and_then(Value::as_str).unwrap_or("");
                let prompt = spoken_prompt(raw);
                if prompt.is_empty() {
                    continue;
                }
                // One key per request: the task's turn id, once.
                let key = match task.take() {
                    Some(id) if !turns.iter().any(|t| t.turn_key == id) => id,
                    _ => format!("L{index}"),
                };
                turns.push(ChatTurn {
                    turn_key: key,
                    session: None,
                    at_ms: at,
                    end_ms: at,
                    prompt,
                    answer: String::new(),
                    branch: None,
                });
            }
            Some("agent_message") => {
                if copied {
                    continue;
                }
                let Some(turn) = turns.last_mut() else {
                    continue;
                };
                let text = payload.get("message").and_then(Value::as_str).unwrap_or("");
                if text.trim().is_empty() {
                    continue;
                }
                if !turn.answer.is_empty() {
                    turn.answer.push_str("\n\n");
                }
                turn.answer.push_str(text.trim());
                turn.end_ms = turn.end_ms.max(at);
            }
            _ => {}
        }
    }
    if has_events {
        return turns;
    }
    // Older rollouts have no event lines: the user and assistant messages.
    for (index, line) in lines.iter().enumerate() {
        let item = match line.get("type").and_then(Value::as_str) {
            Some("response_item") => line.get("payload"),
            // The oldest rollouts put the item on the line itself.
            Some("message") => Some(line),
            _ => None,
        };
        let Some(item) = item.filter(|i| i.get("type").and_then(Value::as_str) == Some("message"))
        else {
            continue;
        };
        let at = line
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(rfc3339_ms)
            .unwrap_or(0);
        let text = item
            .get("content")
            .and_then(super::content_text)
            .unwrap_or_default();
        match item.get("role").and_then(Value::as_str) {
            Some("user") => {
                let prompt = spoken_prompt(&text);
                if prompt.is_empty()
                    || prompt.starts_with("# AGENTS.md")
                    || text.trim_start().starts_with("<environment_context>")
                    || text.trim_start().starts_with("<user_instructions>")
                {
                    continue;
                }
                turns.push(ChatTurn {
                    turn_key: format!("L{index}"),
                    session: None,
                    at_ms: at,
                    end_ms: at,
                    prompt,
                    answer: String::new(),
                    branch: None,
                });
            }
            Some("assistant") => {
                if let Some(turn) = turns.last_mut() {
                    if text.trim().is_empty() {
                        continue;
                    }
                    if !turn.answer.is_empty() {
                        turn.answer.push_str("\n\n");
                    }
                    turn.answer.push_str(text.trim());
                    turn.end_ms = turn.end_ms.max(at);
                }
            }
            _ => {}
        }
    }
    turns
}

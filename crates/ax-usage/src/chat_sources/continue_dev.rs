//! Continue: `~/.continue/sessions/<id>.json`, one document per chat, written
//! by the IDE extensions and by the `cn` CLI. `sessions/sessions.json` lists
//! the chats with the day each began (`dateCreated`).
//!
//! A document holds `sessionId`, `title`, `workspaceDirectory` (a `file://`
//! address from an IDE, a path from the CLI) and `history`: one item per
//! message, with `message.role` and `message.content` (text, or parts with a
//! `text`). Only `user` and `assistant` text is imported. Tool calls
//! (`toolCallStates`), context items, system text and the summary a compaction
//! leaves (`conversationSummary`) are left out.
//!
//! Continue keeps no time per message: the chat begins at `dateCreated` (or
//! when the file was made) and its messages are spread a second apart, never
//! past the file's last change.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{
    file_birth_ms, file_stamp, folder_of, safety, short_hash, stamp_ms, SessionData, SessionRef,
    SourceHome, Turns,
};

/// Titles Continue gives a chat nobody named.
const NO_TITLE: &[&str] = &["new session", "untitled session"];

pub fn root(home: &SourceHome) -> PathBuf {
    home.home.join(".continue").join("sessions")
}

/// What `sessions.json` says about one chat.
#[derive(Debug, Clone, Default)]
struct Listed {
    title: Option<String>,
    created_ms: Option<i64>,
    cwd: Option<String>,
}

fn title_of(value: &Value) -> Option<String> {
    let title = value.as_str()?.lines().next()?.trim();
    (!title.is_empty() && !NO_TITLE.contains(&title.to_ascii_lowercase().as_str()))
        .then(|| title.to_string())
}

fn listed(dir: &Path, id: &str) -> Listed {
    let Ok(text) = safety::read_text(&dir.join("sessions.json")) else {
        return Listed::default();
    };
    let Ok(Value::Array(list)) = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}'))
    else {
        return Listed::default();
    };
    list.iter()
        .find(|entry| entry.get("sessionId").and_then(Value::as_str) == Some(id))
        .map(|entry| Listed {
            title: entry.get("title").and_then(title_of),
            created_ms: match entry.get("dateCreated") {
                Some(Value::String(s)) => stamp_ms(s),
                Some(Value::Number(n)) => n.as_f64().and_then(super::epoch_ms),
                _ => None,
            },
            cwd: entry
                .get("workspaceDirectory")
                .and_then(Value::as_str)
                .and_then(folder_of),
        })
        .unwrap_or_default()
}

pub fn scan(home: &SourceHome, since_ms: Option<i64>) -> Vec<SessionRef> {
    let dir = root(home);
    let mut out = Vec::new();
    let Ok(files) = std::fs::read_dir(&dir) else {
        return out;
    };
    for file in files.flatten() {
        let path = file.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if !path.is_file()
            || !name.to_ascii_lowercase().ends_with(".json")
            || name.eq_ignore_ascii_case("sessions.json")
        {
            continue;
        }
        let Some((mtime_ms, size)) = file_stamp(&path) else {
            continue;
        };
        if since_ms.is_some_and(|since| mtime_ms < since) {
            continue;
        }
        let id = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(name)
            .to_string();
        out.push(SessionRef {
            external_id: id,
            path,
            mtime_ms,
            size,
            updated_ms: Some(mtime_ms),
            ..SessionRef::default()
        });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

pub fn read(session: &SessionRef) -> Result<SessionData, String> {
    let text = safety::read_text(&session.path)?;
    let dir = session.path.parent().unwrap_or(Path::new(""));
    let listed = listed(dir, &session.external_id);
    let start = listed
        .created_ms
        .unwrap_or_else(|| file_birth_ms(&session.path));
    let mut data = parse_session(&text, start, session.mtime_ms);
    data.title = data.title.or(listed.title);
    data.cwd = data.cwd.or(listed.cwd);
    Ok(data)
}

/// Visible text of a message's content: a string, or the `text` of its parts.
fn text_of(content: &Value) -> String {
    match content {
        Value::String(text) => text.trim().to_string(),
        Value::Array(parts) => parts
            .iter()
            .filter(|p| {
                p.get("type")
                    .and_then(Value::as_str)
                    .is_none_or(|t| t == "text")
            })
            .filter_map(|p| p.get("text").and_then(Value::as_str))
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// The chat a document holds. `start_ms` is when it began and `last_ms` when
/// its file last changed.
pub fn parse_session(text: &str, start_ms: i64, last_ms: i64) -> SessionData {
    let Ok(doc) = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) else {
        return SessionData::default();
    };
    let empty = Vec::new();
    let history = doc
        .get("history")
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    // A second per message, or less when that would pass the file's last change.
    let steps = history.len().saturating_sub(1).max(1) as i64;
    let (start, step) = if last_ms <= 0 || start_ms + steps * 1000 <= last_ms {
        (start_ms, 1000)
    } else if last_ms > start_ms {
        (start_ms, ((last_ms - start_ms) / steps).max(1))
    } else {
        (last_ms - steps, 1)
    };
    let mut turns = Turns::default();
    for (index, item) in history.iter().enumerate() {
        if item
            .get("conversationSummary")
            .is_some_and(|s| !s.is_null())
        {
            continue;
        }
        let Some(message) = item.get("message") else {
            continue;
        };
        let at = start + index as i64 * step;
        let text = text_of(message.get("content").unwrap_or(&Value::Null));
        match message.get("role").and_then(Value::as_str) {
            Some("user") => {
                turns.request(format!("h{index}-{}", short_hash(&text)), at, &text);
            }
            Some("assistant") => turns.answer(at, &text),
            _ => {}
        }
    }
    SessionData {
        turns: turns.finish(),
        cwd: doc
            .get("workspaceDirectory")
            .and_then(Value::as_str)
            .and_then(folder_of),
        title: doc.get("title").and_then(title_of),
    }
}

//! VS Code Copilot Chat: `<app data>/Code/User/workspaceStorage/<hash>/chatSessions/*.jsonl`
//! and `globalStorage/emptyWindowChatSessions/*.jsonl` (also `Code - Insiders`).
//!
//! A session file is a mutation log: line 0 (`kind: 0`) is a snapshot
//! (`sessionId`, `creationDate`, `customTitle`, `requests[]`); later lines set
//! (`kind: 1`), append to (`kind: 2`, optional cut at `i`) or delete (`kind: 3`)
//! the value at the path `k`. The log is replayed, then each request becomes a
//! turn: `message.text` and the markdown parts of `response` (thinking, tool
//! calls and progress parts are left out). The key is the `requestId`. The
//! folder comes from the workspace's `workspace.json`.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{file_stamp, safety, spoken_prompt, ChatTurn, SessionRef, SourceHome};

fn user_dirs(home: &SourceHome) -> Vec<PathBuf> {
    ["Code", "Code - Insiders"]
        .iter()
        .map(|app| home.app_data.join(app).join("User"))
        .collect()
}

pub fn roots(home: &SourceHome) -> Vec<PathBuf> {
    user_dirs(home)
        .into_iter()
        .flat_map(|user| {
            [
                user.join("workspaceStorage"),
                user.join("globalStorage").join("emptyWindowChatSessions"),
            ]
        })
        .collect()
}

/// The folder a workspace storage belongs to (`workspace.json` `folder`).
fn workspace_folder(storage: &Path) -> Option<String> {
    let text = safety::read_text(&storage.join("workspace.json")).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let uri = value.get("folder").and_then(Value::as_str)?;
    let path = uri.strip_prefix("file://")?;
    Some(percent_decode(path))
}

pub(crate) fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(b) = u8::from_str_radix(&text[i + 1..i + 3], 16) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn push_files(out: &mut Vec<SessionRef>, dir: &Path, cwd: Option<String>, since_ms: Option<i64>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("jsonl" | "json")
        ) {
            continue;
        }
        let Some((mtime_ms, size)) = file_stamp(&path) else {
            continue;
        };
        if since_ms.is_some_and(|since| mtime_ms < since) {
            continue;
        }
        let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        out.push(SessionRef {
            external_id: id.to_string(),
            path: path.clone(),
            mtime_ms,
            size,
            cwd: cwd.clone(),
            updated_ms: Some(mtime_ms),
            ..SessionRef::default()
        });
    }
}

pub fn scan(home: &SourceHome, since_ms: Option<i64>) -> Vec<SessionRef> {
    let mut out = Vec::new();
    for user in user_dirs(home) {
        if let Ok(storages) = std::fs::read_dir(user.join("workspaceStorage")) {
            for storage in storages.flatten() {
                let sessions = storage.path().join("chatSessions");
                if sessions.is_dir() {
                    push_files(
                        &mut out,
                        &sessions,
                        workspace_folder(&storage.path()),
                        since_ms,
                    );
                }
            }
        }
        push_files(
            &mut out,
            &user.join("globalStorage").join("emptyWindowChatSessions"),
            None,
            since_ms,
        );
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

pub fn read(session: &SessionRef) -> Result<super::SessionData, String> {
    let text = safety::read_text(&session.path)?;
    let state = replay(&text);
    Ok(super::SessionData {
        turns: turns_of(&state),
        cwd: None,
        title: title_of(&state),
    })
}

/// The session a mutation log describes. A whole-file JSON (an older layout)
/// is the session itself.
pub fn replay(text: &str) -> Value {
    if let Ok(whole) = serde_json::from_str::<Value>(text) {
        if whole.get("requests").is_some() {
            return whole;
        }
    }
    let mut state = Value::Null;
    for raw in text.lines() {
        let Ok(op) = serde_json::from_str::<Value>(raw) else {
            continue;
        };
        let kind = op.get("kind").and_then(Value::as_i64).unwrap_or(-1);
        let value = op.get("v").cloned().unwrap_or(Value::Null);
        if kind == 0 {
            state = value;
            continue;
        }
        let path: Vec<Value> = op
            .get("k")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let Some((last, parents)) = path.split_last() else {
            continue;
        };
        let Some(parent) = walk(&mut state, parents) else {
            continue;
        };
        match kind {
            1 => set(parent, last, value),
            2 => {
                let Some(target) = child(parent, last) else {
                    continue;
                };
                if target.is_null() {
                    *target = Value::Array(Vec::new());
                }
                if let Some(items) = target.as_array_mut() {
                    if let Some(cut) = op.get("i").and_then(Value::as_u64) {
                        items.truncate(cut as usize);
                    }
                    match value {
                        Value::Array(more) => items.extend(more),
                        Value::Null => {}
                        other => items.push(other),
                    }
                }
            }
            3 => match (parent, last) {
                (Value::Object(map), Value::String(key)) => {
                    map.remove(key);
                }
                (Value::Array(items), Value::Number(n)) => {
                    if let Some(at) = n.as_u64().filter(|&at| (at as usize) < items.len()) {
                        items.remove(at as usize);
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
    state
}

fn walk<'a>(state: &'a mut Value, path: &[Value]) -> Option<&'a mut Value> {
    let mut cur = state;
    for step in path {
        cur = child(cur, step)?;
    }
    Some(cur)
}

fn child<'a>(value: &'a mut Value, step: &Value) -> Option<&'a mut Value> {
    match (value, step) {
        (Value::Object(map), Value::String(key)) => {
            Some(map.entry(key.clone()).or_insert(Value::Null))
        }
        (Value::Array(items), Value::Number(n)) => items.get_mut(n.as_u64()? as usize),
        _ => None,
    }
}

fn set(parent: &mut Value, last: &Value, value: Value) {
    match (parent, last) {
        (Value::Object(map), Value::String(key)) => {
            map.insert(key.clone(), value);
        }
        (Value::Array(items), Value::Number(n)) => {
            if let Some(at) = n.as_u64().map(|n| n as usize) {
                if at < items.len() {
                    items[at] = value;
                } else if at == items.len() {
                    items.push(value);
                }
            }
        }
        _ => {}
    }
}

/// The text of a response: its markdown parts only.
fn response_text(response: &Value) -> String {
    let parts = response.as_array().cloned().unwrap_or_default();
    let mut out = String::new();
    for part in parts {
        let kind = part.get("kind").and_then(Value::as_str);
        if !matches!(kind, None | Some("markdownContent")) {
            continue;
        }
        let text = part
            .get("value")
            .and_then(Value::as_str)
            .or_else(|| {
                part.get("content")
                    .and_then(|c| c.get("value"))
                    .and_then(Value::as_str)
            })
            .unwrap_or("");
        out.push_str(text);
    }
    out.trim().to_string()
}

/// The turns of a replayed session.
pub fn turns_of(state: &Value) -> Vec<ChatTurn> {
    let created = state
        .get("creationDate")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let mut last_ms = created;
    let mut out = Vec::new();
    let requests = state
        .get("requests")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for (index, request) in requests.iter().enumerate() {
        if request.get("hiddenFromTranscript").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let raw = request
            .get("message")
            .and_then(|m| m.get("text"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let prompt = spoken_prompt(raw);
        if prompt.is_empty() {
            continue;
        }
        let at = request
            .get("timestamp")
            .and_then(Value::as_i64)
            .unwrap_or(last_ms + 1);
        last_ms = at;
        let end = request
            .get("responseTimestamp")
            .and_then(Value::as_i64)
            .unwrap_or(at)
            .max(at);
        let key = request
            .get("requestId")
            .and_then(Value::as_str)
            .map_or_else(|| format!("r{index}"), str::to_string);
        out.push(ChatTurn {
            turn_key: key,
            session: None,
            at_ms: at,
            end_ms: end,
            prompt,
            answer: response_text(request.get("response").unwrap_or(&Value::Null)),
            branch: None,
        });
    }
    out
}

/// The title the person gave the chat.
pub fn title_of(state: &Value) -> Option<String> {
    state
        .get("customTitle")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
}

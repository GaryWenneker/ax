//! Gemini CLI: `~/.gemini/tmp/<project>/chats/session-*.jsonl` (older
//! versions: one `session-*.json` object). Subagent chats sit in a folder
//! below `chats/` and are not read.
//!
//! JSON Lines layout: the first line is the session (`sessionId`,
//! `projectHash`, `startTime`, `directories`, `kind`), then one message per
//! line (`id`, `timestamp`, `type` user | gemini | info | error | warning,
//! `content` a string or parts). `$set` lines update the session, `$rewindTo`
//! drops the messages after the named one, `$patch` lines change or remove
//! messages. Only `user` and `gemini` text is imported; thoughts, tool calls
//! and tool results are left out. The key is the user message id.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{
    file_stamp, rfc3339_ms, safety, spoken_prompt, ChatTurn, SessionData, SessionRef, SourceHome,
};

pub fn root(home: &SourceHome) -> PathBuf {
    home.home.join(".gemini").join("tmp")
}

pub fn scan(home: &SourceHome, since_ms: Option<i64>) -> Vec<SessionRef> {
    let mut out = Vec::new();
    let Ok(projects) = std::fs::read_dir(root(home)) else {
        return out;
    };
    for project in projects.flatten() {
        let chats = project.path().join("chats");
        let Ok(files) = std::fs::read_dir(&chats) else {
            continue;
        };
        let cwd = project_root(&project.path());
        for file in files.flatten() {
            let path = file.path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !path.is_file()
                || !name.starts_with("session-")
                || !(name.ends_with(".jsonl") || name.ends_with(".json"))
            {
                continue;
            }
            let Some((mtime_ms, size)) = file_stamp(&path) else {
                continue;
            };
            if since_ms.is_some_and(|since| mtime_ms < since) {
                continue;
            }
            // The session id is in the file; the file name is unique too.
            let id = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(name)
                .to_string();
            out.push(SessionRef {
                external_id: id,
                path: path.clone(),
                mtime_ms,
                size,
                cwd: cwd.clone(),
                updated_ms: Some(mtime_ms),
                ..SessionRef::default()
            });
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// The folder a project's temp dir belongs to, when Gemini wrote it down.
fn project_root(dir: &Path) -> Option<String> {
    let text = safety::read_text(&dir.join(".project_root")).ok()?;
    let text = text.trim();
    Path::new(text).is_absolute().then(|| text.to_string())
}

pub fn read(session: &SessionRef) -> Result<SessionData, String> {
    let text = safety::read_text(&session.path)?;
    Ok(parse_session(&text))
}

/// The session a file holds, with rewinds and patches applied.
pub fn parse_session(text: &str) -> SessionData {
    let mut meta = Value::Null;
    let mut messages: Vec<Value> = Vec::new();
    if let Ok(whole) = serde_json::from_str::<Value>(text) {
        if let Some(list) = whole.get("messages").and_then(Value::as_array) {
            messages = list.clone();
            meta = whole;
            return finish(&meta, &messages);
        }
    }
    for (index, raw) in text.lines().enumerate() {
        let Ok(line) = serde_json::from_str::<Value>(raw) else {
            continue;
        };
        if let Some(set) = line.get("$set") {
            if let (Value::Object(m), Value::Object(s)) = (&mut meta, set) {
                for (k, v) in s {
                    if k != "messages" {
                        m.insert(k.clone(), v.clone());
                    }
                }
            }
            continue;
        }
        if let Some(target) = line.get("$rewindTo").and_then(Value::as_str) {
            if let Some(at) = messages.iter().position(|m| id_of(m) == Some(target)) {
                messages.truncate(at);
            }
            continue;
        }
        if let Some(patch) = line.get("$patch") {
            apply_patch(&mut messages, patch);
            continue;
        }
        if index == 0 && line.get("sessionId").is_some() && line.get("type").is_none() {
            meta = line;
            continue;
        }
        if line.get("type").is_some() {
            messages.push(line);
        }
    }
    finish(&meta, &messages)
}

fn id_of(message: &Value) -> Option<&str> {
    message.get("id").and_then(Value::as_str)
}

fn apply_patch(messages: &mut Vec<Value>, patch: &Value) {
    if let Some(remove) = patch.get("removeIds").and_then(Value::as_array) {
        let remove: Vec<&str> = remove.iter().filter_map(Value::as_str).collect();
        messages.retain(|m| !id_of(m).is_some_and(|id| remove.contains(&id)));
    }
    let mut updates: Vec<&Value> = Vec::new();
    if patch.get("id").is_some() {
        updates.push(patch);
    }
    if let Some(more) = patch.get("updates").and_then(Value::as_array) {
        updates.extend(more.iter());
    }
    for update in updates {
        let Some(id) = id_of(update) else { continue };
        if let Some(message) = messages.iter_mut().find(|m| id_of(m) == Some(id)) {
            if let Some(content) = update.get("content") {
                message["content"] = content.clone();
            }
        }
    }
}

/// Visible text of a Gemini content value: plain text parts, no thoughts.
fn text_of(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .map(text_of)
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Object(part) => {
            if part.get("thought").and_then(Value::as_bool) == Some(true) {
                return String::new();
            }
            part.get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        }
        _ => String::new(),
    }
}

fn finish(meta: &Value, messages: &[Value]) -> SessionData {
    if meta.get("kind").and_then(Value::as_str) == Some("subagent") {
        return SessionData::default();
    }
    let mut turns: Vec<ChatTurn> = Vec::new();
    let mut last_ms = meta
        .get("startTime")
        .and_then(Value::as_str)
        .and_then(rfc3339_ms)
        .unwrap_or(0);
    for (index, message) in messages.iter().enumerate() {
        let at = message
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(rfc3339_ms)
            .unwrap_or(last_ms + 1);
        last_ms = at;
        let text = text_of(message.get("content").unwrap_or(&Value::Null));
        match message.get("type").and_then(Value::as_str) {
            Some("user") => {
                let prompt = spoken_prompt(&text);
                if prompt.is_empty() {
                    continue;
                }
                turns.push(ChatTurn {
                    turn_key: id_of(message).map_or_else(|| format!("m{index}"), str::to_string),
                    session: None,
                    at_ms: at,
                    end_ms: at,
                    prompt,
                    answer: String::new(),
                    branch: None,
                });
            }
            Some("gemini") => {
                let text = text.trim();
                if let (Some(turn), false) = (turns.last_mut(), text.is_empty()) {
                    if !turn.answer.is_empty() {
                        turn.answer.push_str("\n\n");
                    }
                    turn.answer.push_str(text);
                    turn.end_ms = turn.end_ms.max(at);
                }
            }
            _ => {}
        }
    }
    let cwd = meta
        .get("directories")
        .and_then(Value::as_array)
        .and_then(|d| d.first())
        .and_then(Value::as_str)
        .filter(|d| Path::new(d).is_absolute())
        .map(str::to_string);
    SessionData {
        turns,
        cwd,
        title: meta
            .get("summary")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
    }
}

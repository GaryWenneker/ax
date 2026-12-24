//! Cursor CLI (and the Cursor agent): `~/.cursor/projects/<folder>/agent-transcripts/<id>/<id>.jsonl`.
//! Lines are `{role, message.content}` without ids; a turn's key is its line
//! index and a hash of the request. The time is the `<timestamp>` block Cursor
//! puts in front of a request, else the file's own time. Tool calls, status
//! lines and the `subagents/` and `compaction/` folders are left out. The chat's
//! folder is the project folder name read back as a path (`Users-me-src-app` is
//! `/Users/me/src/app`) when that path exists. `~/.cursor/chats/*/store.db`
//! (opaque blobs) is not read.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{
    content_text, file_birth_ms, file_stamp, safety, short_hash, spoken_prompt, wrapper_time_ms,
    ChatTurn, SessionRef, SourceHome,
};

pub fn root(home: &SourceHome) -> PathBuf {
    home.home.join(".cursor").join("projects")
}

pub fn scan(home: &SourceHome, since_ms: Option<i64>) -> Vec<SessionRef> {
    let mut out = Vec::new();
    let Ok(projects) = std::fs::read_dir(root(home)) else {
        return out;
    };
    for project in projects.flatten() {
        let transcripts = project.path().join("agent-transcripts");
        let Ok(chats) = std::fs::read_dir(&transcripts) else {
            continue;
        };
        let folder = project.file_name().to_str().and_then(folder_of);
        for chat in chats.flatten() {
            let id = chat.file_name().to_string_lossy().into_owned();
            // `<id>/<id>.jsonl`, or an older `<id>.jsonl` next to the folders.
            let path = if chat.path().is_dir() {
                chat.path().join(format!("{id}.jsonl"))
            } else if let Some(stem) = id.strip_suffix(".jsonl") {
                let path = chat.path();
                if !path.is_file() {
                    continue;
                }
                push_session(&mut out, &folder, stem, path, since_ms);
                continue;
            } else {
                continue;
            };
            if path.is_file() {
                push_session(&mut out, &folder, &id, path, since_ms);
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

fn push_session(
    out: &mut Vec<SessionRef>,
    folder: &Option<String>,
    id: &str,
    path: PathBuf,
    since_ms: Option<i64>,
) {
    let Some((mtime_ms, size)) = file_stamp(&path) else {
        return;
    };
    if since_ms.is_some_and(|since| mtime_ms < since) {
        return;
    }
    out.push(SessionRef {
        external_id: id.to_string(),
        path,
        mtime_ms,
        size,
        cwd: folder.clone(),
        updated_ms: Some(mtime_ms),
        ..SessionRef::default()
    });
}

/// The path a Cursor project folder name stands for: `-` was `/` (or a `-`,
/// `.`, `_` or space in a name); the first spelling that exists wins.
pub fn folder_of(name: &str) -> Option<String> {
    // `--` is a `/` before a hidden name (`/.config` is `--config`).
    let mut parts: Vec<String> = Vec::new();
    let mut dot = false;
    for part in name.split('-') {
        if part.is_empty() {
            dot = !parts.is_empty();
            continue;
        }
        parts.push(if dot {
            format!(".{part}")
        } else {
            part.to_string()
        });
        dot = false;
    }
    if parts.is_empty() || parts[0].chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    let mut budget = 2_000;
    resolve(Path::new("/"), &parts, &mut budget).map(|p| p.display().to_string())
}

fn resolve(base: &Path, parts: &[&str], budget: &mut usize) -> Option<PathBuf> {
    if parts.is_empty() {
        return Some(base.to_path_buf());
    }
    // Longest names first: `ax-wt` before `ax` then `wt`.
    for take in (1..=parts.len()).rev() {
        for joiner in ["-", ".", "_", " "] {
            if take == 1 && joiner != "-" {
                continue;
            }
            if *budget == 0 {
                return None;
            }
            *budget -= 1;
            let name = parts[..take].join(joiner);
            let next = base.join(&name);
            if next.is_dir() {
                if let Some(found) = resolve(&next, &parts[take..], budget) {
                    return Some(found);
                }
            }
        }
    }
    None
}

pub fn read(session: &SessionRef) -> Result<Vec<ChatTurn>, String> {
    let text = safety::read_text(&session.path)?;
    Ok(parse_transcript(&text, file_birth_ms(&session.path)))
}

/// The requests and answers of one transcript. `fallback_ms` dates a request
/// that carries no `<timestamp>`.
pub fn parse_transcript(text: &str, fallback_ms: i64) -> Vec<ChatTurn> {
    let mut turns: Vec<ChatTurn> = Vec::new();
    let mut last_ms = fallback_ms;
    for (index, raw) in text.lines().enumerate() {
        let Ok(line) = serde_json::from_str::<Value>(raw) else {
            continue;
        };
        let role = line.get("role").and_then(Value::as_str);
        let content = line.get("message").and_then(|m| m.get("content"));
        let Some(text) = content.and_then(content_text) else {
            continue;
        };
        match role {
            Some("user") => {
                let prompt = spoken_prompt(&text);
                if prompt.is_empty() {
                    continue;
                }
                let at = wrapper_time_ms(&text).unwrap_or(last_ms + 1);
                last_ms = at;
                turns.push(ChatTurn {
                    turn_key: format!("L{index}-{}", short_hash(&prompt)),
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
                }
            }
            _ => {}
        }
    }
    turns
}

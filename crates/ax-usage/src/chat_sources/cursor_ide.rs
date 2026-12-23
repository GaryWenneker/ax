//! Cursor IDE: `<app data>/Cursor/User/globalStorage/state.vscdb` (many GB).
//!
//! `composerHeaders` lists the chats (composerId, lastUpdatedAt, isSubagent and
//! a JSON `value` with the name and `workspaceIdentifier.uri.fsPath`).
//! `cursorDiskKV` holds `composerData:<id>` (the ordered bubble list,
//! `fullConversationHeadersOnly`) and `bubbleId:<id>:<bubble>` (type 1 = the
//! person, 2 = the agent; `text`, `createdAt`). Only those keys are read, a
//! page at a time and by key range, never the whole file; subagent chats are
//! left out. The database is opened immutable, so changes still in its
//! write-ahead log are read on a later run. `ItemTable` (sign-in tokens) is
//! never queried.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{rfc3339_ms, safety, spoken_prompt, ChatTurn, SessionData, SessionRef, SourceHome};

/// Bubbles read per query.
const PAGE: i64 = 64;

pub fn db_path(home: &SourceHome) -> PathBuf {
    home.app_data
        .join("Cursor")
        .join("User")
        .join("globalStorage")
        .join("state.vscdb")
}

const HEADERS_SQL: &str =
    "SELECT composerId, COALESCE(lastUpdatedAt, createdAt, 0), COALESCE(value, '')
 FROM composerHeaders WHERE COALESCE(isSubagent, 0) = 0 ORDER BY composerId";
const COMPOSER_SQL: &str = "SELECT value FROM cursorDiskKV WHERE key = ?";
const BUBBLES_SQL: &str =
    "SELECT key, value FROM cursorDiskKV WHERE key > ? AND key < ? ORDER BY key LIMIT ?";

pub async fn scan(home: &SourceHome, since_ms: Option<i64>) -> Result<Vec<SessionRef>, String> {
    let path = db_path(home);
    if !path.is_file() {
        return Ok(Vec::new());
    }
    safety::check_sql(HEADERS_SQL)?;
    let db = safety::open_sqlite(&path, false).await?;
    let rows: Vec<(String, i64, String)> = sqlx::query_as(HEADERS_SQL)
        .fetch_all(&db.pool)
        .await
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let mut out = Vec::new();
    for (id, updated, value) in rows {
        if since_ms.is_some_and(|since| updated < since) {
            continue;
        }
        let header: Value = serde_json::from_str(&value).unwrap_or(Value::Null);
        let cwd = header
            .pointer("/workspaceIdentifier/uri/fsPath")
            .and_then(Value::as_str)
            .map(str::to_string);
        let title = header
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string);
        out.push(SessionRef {
            external_id: id,
            path: path.clone(),
            mtime_ms: updated,
            size: 0,
            cwd,
            updated_ms: Some(updated),
            title,
            ..SessionRef::default()
        });
    }
    Ok(out)
}

pub async fn read(session: &SessionRef) -> Result<SessionData, String> {
    safety::check_sql(COMPOSER_SQL)?;
    safety::check_sql(BUBBLES_SQL)?;
    let db = safety::open_sqlite(&session.path, false).await?;
    let id = &session.external_id;
    let composer: Option<String> = sqlx::query_scalar(COMPOSER_SQL)
        .bind(format!("composerData:{id}"))
        .fetch_optional(&db.pool)
        .await
        .map_err(|e| e.to_string())?;
    let Some(composer) = composer else {
        return Ok(SessionData::default());
    };
    let composer: Value = serde_json::from_str(&composer).map_err(|e| e.to_string())?;
    let order: Vec<(String, i64)> = composer
        .get("fullConversationHeadersOnly")
        .and_then(Value::as_array)
        .map(|headers| {
            headers
                .iter()
                .filter_map(|h| {
                    Some((
                        h.get("bubbleId")?.as_str()?.to_string(),
                        h.get("type")?.as_i64()?,
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    if order.is_empty() {
        return Ok(SessionData::default());
    }
    // Every bubble of the chat, a page at a time by key range.
    let prefix = format!("bubbleId:{id}:");
    let end = format!("bubbleId:{id};");
    let mut after = prefix.clone();
    let mut bubbles: HashMap<String, Bubble> = HashMap::new();
    loop {
        let page: Vec<(String, String)> = sqlx::query_as(BUBBLES_SQL)
            .bind(&after)
            .bind(&end)
            .bind(PAGE)
            .fetch_all(&db.pool)
            .await
            .map_err(|e| e.to_string())?;
        let Some((last, _)) = page.last() else {
            break;
        };
        after = last.clone();
        let full = page.len() as i64 == PAGE;
        for (key, raw) in page {
            if let Some(bubble_id) = key.strip_prefix(&prefix) {
                if let Some(bubble) = parse_bubble(&raw) {
                    bubbles.insert(bubble_id.to_string(), bubble);
                }
            }
        }
        if !full {
            break;
        }
    }
    let created = composer
        .get("createdAt")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let (turns, cwd) = turns_of(&order, &bubbles, created);
    Ok(SessionData {
        turns,
        cwd,
        title: composer
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string),
    })
}

/// What a bubble holds that the import uses.
#[derive(Debug, Clone, Default)]
pub struct Bubble {
    pub kind: i64,
    pub text: String,
    pub at_ms: Option<i64>,
    pub folder: Option<String>,
}

pub fn parse_bubble(raw: &str) -> Option<Bubble> {
    let value: Value = serde_json::from_str(raw).ok()?;
    let at_ms = match value.get("createdAt") {
        Some(Value::String(s)) => rfc3339_ms(s),
        Some(Value::Number(n)) => n.as_i64(),
        _ => None,
    };
    let folder = value
        .get("workspaceUris")
        .and_then(Value::as_array)
        .and_then(|uris| uris.first())
        .and_then(Value::as_str)
        .and_then(|uri| uri.strip_prefix("file://"))
        .map(str::to_string);
    Some(Bubble {
        kind: value.get("type").and_then(Value::as_i64).unwrap_or(0),
        text: value
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        at_ms,
        folder,
    })
}

/// The turns of a chat: its bubbles in the composer's order.
pub fn turns_of(
    order: &[(String, i64)],
    bubbles: &HashMap<String, Bubble>,
    created_ms: i64,
) -> (Vec<ChatTurn>, Option<String>) {
    let mut turns: Vec<ChatTurn> = Vec::new();
    let mut folder = None;
    let mut last_ms = created_ms;
    for (id, kind) in order {
        let Some(bubble) = bubbles.get(id) else {
            continue;
        };
        let at = bubble.at_ms.unwrap_or(last_ms + 1);
        last_ms = at;
        if folder.is_none() {
            folder = bubble.folder.clone().filter(|f| Path::new(f).is_absolute());
        }
        match kind {
            1 => {
                let prompt = spoken_prompt(&bubble.text);
                if prompt.is_empty() {
                    continue;
                }
                turns.push(ChatTurn {
                    turn_key: id.clone(),
                    session: None,
                    at_ms: at,
                    end_ms: at,
                    prompt,
                    answer: String::new(),
                    branch: None,
                });
            }
            2 => {
                let text = bubble.text.trim();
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
    (turns, folder)
}

//! GitHub Copilot CLI, in two layouts:
//!
//! - standalone: `~/.copilot/session-state/<uuid>/events.jsonl` (older:
//!   `~/.copilot/session-state/<uuid>.jsonl`). Events: `session.start` (with
//!   `context.cwd`), `user.message`, `assistant.message`; tool events are left out.
//! - the VS Code integration's store
//!   `<app data>/Code/User/globalStorage/github.copilot-chat/session-store.db`:
//!   tables `sessions` (id, cwd, summary, …) and `turns` (session_id, turn_index,
//!   user_message, assistant_response, timestamp). Read from a private copy,
//!   because the rows live in its write-ahead log.
//!
//! The turn key is the event id (standalone) or `t<turn_index>` (store).

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{
    content_text, file_birth_ms, file_stamp, rfc3339_ms, safety, spoken_prompt, ChatTurn,
    SessionRef, SourceHome,
};

pub fn session_state_dir(home: &SourceHome) -> PathBuf {
    home.home.join(".copilot").join("session-state")
}

pub fn store_db(home: &SourceHome) -> PathBuf {
    home.app_data
        .join("Code")
        .join("User")
        .join("globalStorage")
        .join("github.copilot-chat")
        .join("session-store.db")
}

pub fn roots(home: &SourceHome) -> Vec<PathBuf> {
    vec![session_state_dir(home), store_db(home)]
}

pub async fn scan(home: &SourceHome, since_ms: Option<i64>) -> Result<Vec<SessionRef>, String> {
    let mut out = scan_files(&session_state_dir(home), since_ms);
    let db = store_db(home);
    if db.is_file() {
        let known: Vec<String> = out.iter().map(|s| s.external_id.clone()).collect();
        for session in scan_store(&db, since_ms).await? {
            // A session both layouts hold is read from its events.
            if !known.contains(&session.external_id) {
                out.push(session);
            }
        }
    }
    Ok(out)
}

fn scan_files(dir: &Path, since_ms: Option<i64>) -> Vec<SessionRef> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let (id, path) = if entry.path().is_dir() {
            (name.clone(), entry.path().join("events.jsonl"))
        } else if let Some(stem) = name.strip_suffix(".jsonl") {
            (stem.to_string(), entry.path())
        } else {
            continue;
        };
        let Some((mtime_ms, size)) = file_stamp(&path) else {
            continue;
        };
        if since_ms.is_some_and(|since| mtime_ms < since) {
            continue;
        }
        let cwd = safety::first_line(&path).and_then(|l| cwd_of_line(&l));
        out.push(SessionRef {
            external_id: id,
            path,
            mtime_ms,
            size,
            cwd,
            updated_ms: Some(mtime_ms),
            ..SessionRef::default()
        });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

fn cwd_of_line(line: &str) -> Option<String> {
    let line: Value = serde_json::from_str(line).ok()?;
    let data = line.get("data").unwrap_or(&line);
    data.get("context")
        .and_then(|c| c.get("cwd"))
        .or_else(|| data.get("cwd"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

pub fn read(session: &SessionRef) -> Result<Vec<ChatTurn>, String> {
    let text = safety::read_text(&session.path)?;
    Ok(parse_events(&text, file_birth_ms(&session.path)))
}

/// The requests and answers of one events file.
pub fn parse_events(text: &str, fallback_ms: i64) -> Vec<ChatTurn> {
    let mut turns: Vec<ChatTurn> = Vec::new();
    let mut last_ms = fallback_ms;
    for (index, raw) in text.lines().enumerate() {
        let Ok(line) = serde_json::from_str::<Value>(raw) else {
            continue;
        };
        let kind = line
            .get("type")
            .or_else(|| line.get("role"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let data = line.get("data").unwrap_or(&line);
        let at = line
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(rfc3339_ms)
            .unwrap_or(last_ms + 1);
        last_ms = at;
        let text = data
            .get("content")
            .and_then(content_text)
            .unwrap_or_default();
        match kind {
            "user.message" | "user" => {
                let prompt = spoken_prompt(&text);
                if prompt.is_empty() {
                    continue;
                }
                let key = line
                    .get("id")
                    .and_then(Value::as_str)
                    .map_or_else(|| format!("L{index}"), str::to_string);
                turns.push(ChatTurn {
                    turn_key: key,
                    session: None,
                    at_ms: at,
                    end_ms: at,
                    prompt,
                    answer: String::new(),
                });
            }
            "assistant.message" | "assistant" => {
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

const SESSIONS_SQL: &str = "SELECT s.id, s.cwd, s.summary, s.updated_at,
        (SELECT COUNT(*) FROM turns t WHERE t.session_id = s.id)
 FROM sessions s ORDER BY s.created_at";
const TURNS_SQL: &str = "SELECT turn_index, user_message, assistant_response, timestamp
 FROM turns WHERE session_id = ? ORDER BY turn_index";

/// `(id, cwd, summary, updated_at, turn_count)` of one session row.
type SessionRow = (String, Option<String>, Option<String>, Option<String>, i64);
/// `(turn_index, user_message, assistant_response, timestamp)` of one turn row.
type TurnRow = (i64, Option<String>, Option<String>, Option<String>);

async fn scan_store(db: &Path, since_ms: Option<i64>) -> Result<Vec<SessionRef>, String> {
    safety::check_sql(SESSIONS_SQL)?;
    safety::check_sql(TURNS_SQL)?;
    let opened = safety::open_sqlite(db, true).await?;
    let rows: Vec<SessionRow> = sqlx::query_as(SESSIONS_SQL)
        .fetch_all(&opened.pool)
        .await
        .map_err(|e| format!("{}: {e}", db.display()))?;
    let mut out = Vec::new();
    for (id, cwd, summary, updated, count) in rows {
        let updated_ms = updated.as_deref().and_then(rfc3339_ms).unwrap_or(0);
        if since_ms.is_some_and(|since| updated_ms < since) || count == 0 {
            continue;
        }
        let turns: Vec<TurnRow> = sqlx::query_as(TURNS_SQL)
            .bind(&id)
            .fetch_all(&opened.pool)
            .await
            .map_err(|e| e.to_string())?;
        let mut last_ms = updated_ms;
        let turns: Vec<ChatTurn> = turns
            .into_iter()
            .filter_map(|(index, user, answer, at)| {
                let at = at.as_deref().and_then(rfc3339_ms).unwrap_or(last_ms);
                last_ms = at;
                let prompt = spoken_prompt(user.as_deref().unwrap_or(""));
                (!prompt.is_empty()).then(|| ChatTurn {
                    turn_key: format!("t{index}"),
                    session: None,
                    at_ms: at,
                    end_ms: at,
                    prompt,
                    answer: answer.unwrap_or_default().trim().to_string(),
                })
            })
            .collect();
        out.push(SessionRef {
            external_id: id,
            path: db.to_path_buf(),
            mtime_ms: updated_ms,
            size: 0,
            count_hint: Some(turns.len() as i64),
            cwd: cwd.filter(|c| !c.trim().is_empty()),
            updated_ms: Some(updated_ms),
            title: summary.filter(|s| !s.trim().is_empty()),
            preloaded: Some(turns),
        });
    }
    Ok(out)
}

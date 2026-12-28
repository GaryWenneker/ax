//! Zed: the agent threads in `<data>/threads/threads.db`, where `<data>` is
//! `~/Library/Application Support/Zed` on macOS, `%LOCALAPPDATA%\Zed` on
//! Windows and `~/.local/share/zed` (or `$XDG_DATA_HOME/zed`) on Linux.
//!
//! The table `threads` has one row per thread: `id`, `summary` (the title),
//! `updated_at`, `data_type` (`zstd` or `json`) and `data`, the thread as one
//! JSON document. A newer Zed adds `created_at`, `folder_paths` (the folders
//! the thread ran in) and `parent_id` (set on the thread of a subagent, which
//! is left out).
//!
//! A document holds `messages`. Today a message is `{"User": {id, content}}`
//! or `{"Agent": {content, tool_results}}` and a content block is `{"Text":
//! "…"}`, `{"Mention": …}`, `{"Image": …}`, `{"Thinking": …}` or `{"ToolUse":
//! …}`. An older thread has `{id, role, segments}` with `{"type": "text",
//! "text": "…"}` segments; one store can hold both. Only `Text` blocks and
//! `text` segments of the person and the agent are imported. Mentions, images,
//! thinking, tool calls, tool results, `"Resume"` markers and compaction
//! summaries are left out.
//!
//! A thread keeps no time per message: its messages are a millisecond apart
//! from when it was made, and the last answer ends at `updated_at`. The
//! database is opened read-only and immutable; what still waits in its
//! write-ahead log is read on a later run.

use std::io::Read as _;
use std::path::PathBuf;

use serde_json::Value;

use super::{folder_of, rfc3339_ms, safety, SessionData, SessionRef, SourceHome, Turns};

/// Most bytes one thread may unpack to.
const MAX_THREAD_BYTES: u64 = 128 * 1024 * 1024;

pub fn roots(home: &SourceHome) -> Vec<PathBuf> {
    let name = if cfg!(target_os = "macos") || cfg!(windows) {
        "Zed"
    } else {
        "zed"
    };
    vec![home
        .local_data
        .join(name)
        .join("threads")
        .join("threads.db")]
}

const COLUMNS_SQL: &str = "SELECT name FROM pragma_table_info('threads')";

async fn columns(pool: &sqlx::SqlitePool) -> Vec<String> {
    sqlx::query_scalar::<_, String>(COLUMNS_SQL)
        .fetch_all(pool)
        .await
        .unwrap_or_default()
}

/// A time Zed wrote: `2026-12-01T10:00:00+00:00`, or without the `T`.
fn time_ms(stamp: &str) -> Option<i64> {
    let stamp = stamp.trim();
    rfc3339_ms(stamp).or_else(|| {
        chrono::NaiveDateTime::parse_from_str(stamp, "%Y-%m-%d %H:%M:%S")
            .ok()
            .map(|t| t.and_utc().timestamp_millis())
    })
}

/// The first folder of `folder_paths`: paths on lines, or a JSON list.
fn first_folder(paths: &str) -> Option<String> {
    let paths = paths.trim();
    if paths.starts_with('[') {
        let list: Vec<String> = serde_json::from_str(paths).ok()?;
        return list.iter().find_map(|p| folder_of(p));
    }
    paths.lines().find_map(folder_of)
}

pub async fn scan(home: &SourceHome, since_ms: Option<i64>) -> Result<Vec<SessionRef>, String> {
    let mut out = Vec::new();
    for path in roots(home) {
        if std::fs::metadata(&path).map_or(0, |m| m.len()) == 0 {
            continue;
        }
        let db = safety::open_sqlite(&path, false).await?;
        let columns = columns(&db.pool).await;
        if columns.is_empty() {
            continue;
        }
        let has = |name: &str| columns.iter().any(|c| c == name);
        let folders = if has("folder_paths") {
            "COALESCE(folder_paths, '')"
        } else {
            "''"
        };
        let no_subagents = if has("parent_id") {
            "WHERE parent_id IS NULL OR parent_id = ''"
        } else {
            ""
        };
        let sql = format!(
            "SELECT CAST(id AS TEXT), COALESCE(CAST(summary AS TEXT), ''), \
             COALESCE(CAST(updated_at AS TEXT), ''), LENGTH(data), {folders} \
             FROM threads {no_subagents} ORDER BY id"
        );
        safety::check_sql(&sql)?;
        let rows: Vec<(String, String, String, i64, String)> =
            sqlx::query_as(sqlx::AssertSqlSafe(sql))
                .fetch_all(&db.pool)
                .await
                .map_err(|e| format!("{}: {e}", path.display()))?;
        for (id, summary, updated, size, folders) in rows {
            let updated = time_ms(&updated).unwrap_or(0);
            if id.is_empty() || since_ms.is_some_and(|since| updated < since) {
                continue;
            }
            let title = summary.lines().next().map(str::trim).unwrap_or("");
            out.push(SessionRef {
                external_id: id,
                path: path.clone(),
                mtime_ms: updated,
                size,
                cwd: first_folder(&folders),
                updated_ms: Some(updated),
                title: (!title.is_empty()).then(|| title.to_string()),
                ..SessionRef::default()
            });
        }
    }
    Ok(out)
}

pub async fn read(session: &SessionRef) -> Result<SessionData, String> {
    let db = safety::open_sqlite(&session.path, false).await?;
    let created = if columns(&db.pool).await.iter().any(|c| c == "created_at") {
        "COALESCE(CAST(created_at AS TEXT), '')"
    } else {
        "''"
    };
    let sql = format!(
        "SELECT COALESCE(CAST(data_type AS TEXT), ''), data, {created} FROM threads WHERE id = ?"
    );
    safety::check_sql(&sql)?;
    let row: Option<(String, Vec<u8>, String)> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(&session.external_id)
        .fetch_optional(&db.pool)
        .await
        .map_err(|e| e.to_string())?;
    let Some((data_type, data, created)) = row else {
        return Ok(SessionData::default());
    };
    let text = unpack(&data_type, &data)?;
    let updated = session.mtime_ms;
    let start = time_ms(&created).filter(|t| *t > 0).unwrap_or(updated);
    Ok(parse_thread(&text, start, updated))
}

/// The thread document of a row.
pub fn unpack(data_type: &str, data: &[u8]) -> Result<String, String> {
    let bytes = match data_type {
        "zstd" => {
            let mut out = Vec::new();
            zstd::stream::read::Decoder::new(data)
                .map_err(|e| e.to_string())?
                .take(MAX_THREAD_BYTES)
                .read_to_end(&mut out)
                .map_err(|e| e.to_string())?;
            out
        }
        "json" | "" => data.to_vec(),
        other => return Err(format!("a Zed thread stored as {other:?} is not read")),
    };
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The text of the `Text` blocks of a message.
fn spoken(content: Option<&Value>) -> String {
    content
        .and_then(Value::as_array)
        .map(|blocks| {
            blocks
                .iter()
                .filter_map(|b| b.get("Text").and_then(Value::as_str))
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

/// The text of the `text` segments of an older message.
fn spoken_segments(segments: Option<&Value>) -> String {
    segments
        .and_then(Value::as_array)
        .map(|segments| {
            segments
                .iter()
                .filter(|s| s.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|s| s.get("text").and_then(Value::as_str))
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

/// The chat a thread document holds. `start_ms` is when the thread was made
/// and `updated_ms` when it last changed.
pub fn parse_thread(text: &str, start_ms: i64, updated_ms: i64) -> SessionData {
    let Ok(doc) = serde_json::from_str::<Value>(text) else {
        return SessionData::default();
    };
    let empty = Vec::new();
    let messages = doc
        .get("messages")
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    let mut turns = Turns::default();
    for (index, message) in messages.iter().enumerate() {
        let at = start_ms + index as i64;
        if let Some(user) = message.get("User") {
            let key = user
                .get("id")
                .and_then(Value::as_str)
                .map_or_else(|| format!("m{index}"), str::to_string);
            turns.request(key, at, &spoken(user.get("content")));
        } else if let Some(agent) = message.get("Agent") {
            turns.answer(at, &spoken(agent.get("content")));
        } else if let Some(role) = message.get("role").and_then(Value::as_str) {
            let text = spoken_segments(message.get("segments"));
            match role {
                "user" => {
                    let key = match message.get("id") {
                        Some(Value::Number(n)) => format!("m{n}"),
                        Some(Value::String(s)) => s.clone(),
                        _ => format!("m{index}"),
                    };
                    turns.request(key, at, &text);
                }
                "assistant" => turns.answer(at, &text),
                _ => {}
            }
        }
    }
    let mut turns = turns.finish();
    if let Some(last) = turns.last_mut() {
        if !last.answer.is_empty() {
            last.end_ms = last.end_ms.max(updated_ms);
        }
    }
    let cwd = doc
        .pointer("/initial_project_snapshot/worktree_snapshots")
        .and_then(Value::as_array)
        .and_then(|trees| {
            trees
                .iter()
                .filter_map(|t| t.get("worktree_path").and_then(Value::as_str))
                .find_map(folder_of)
        });
    let title = ["title", "summary"]
        .iter()
        .filter_map(|k| doc.get(*k).and_then(Value::as_str))
        .filter_map(|t| t.lines().next())
        .map(str::trim)
        .find(|t| !t.is_empty())
        .map(str::to_string);
    SessionData { turns, cwd, title }
}

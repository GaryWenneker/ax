//! Kiro keeps its chats in three places.
//!
//! The CLI: `~/.kiro/sessions/cli/<id>.jsonl`, with `<id>.json` beside it
//! (`cwd`, and `parent_session_id` on the chat of a subagent, which is left
//! out). A line is `{kind, data}`: `Prompt` is a request and `AssistantMessage`
//! what the agent said; the words are the `text` parts of `data.content`. An
//! answer is written in pieces that share one `data.message_id` and are joined
//! as they are. `data.meta.timestamp` is in seconds and often only on the
//! request.
//!
//! The IDE and `kiro-cli --v3`: `~/.kiro/sessions/<workspace>/sess_<id>/messages.jsonl`,
//! with `session.json` beside it (`title`, `workspacePaths`). A line is
//! `{id, timestamp, payload}`; `payload.type` `user` is a request and
//! `assistant` an answer, unless its `operationType` is `Reasoning`. Older
//! lines are `{timestamp, role, content}`.
//!
//! A chat without a window (`kiro-cli chat --no-interactive`):
//! `kiro-cli/data.sqlite3`, table `conversations_v2`, one row per chat with
//! the folder as `key` and the chat as JSON in `value`. Only `history` is
//! taken out of it: per turn `user.content.Prompt.prompt` and the `content`
//! of `assistant.Response` or `assistant.ToolUse`.
//!
//! Left out everywhere: tool calls and tool results, reasoning, the system
//! prompt (`session_start`), approvals and bookkeeping lines. The database is
//! opened read-only and immutable.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{
    epoch_ms, file_stamp, folder_of, rfc3339_ms, safety, short_hash, SessionData, SessionRef,
    SourceHome, Turns,
};

fn sessions_dir(home: &SourceHome) -> PathBuf {
    home.home.join(".kiro").join("sessions")
}

fn db_path(home: &SourceHome) -> PathBuf {
    home.local_data.join("kiro-cli").join("data.sqlite3")
}

pub fn roots(home: &SourceHome) -> Vec<PathBuf> {
    vec![sessions_dir(home), db_path(home)]
}

fn json_file(path: &Path) -> Option<Value> {
    let text = safety::read_text(path).ok()?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

fn text_field(value: &Value, name: &str) -> Option<String> {
    let text = value.get(name)?.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_string())
}

const ROWS_SQL: &str = "SELECT CAST(conversation_id AS TEXT), CAST(key AS TEXT), \
     COALESCE(updated_at, created_at, 0), LENGTH(value) FROM conversations_v2 \
     ORDER BY conversation_id, key";
const HISTORY_SQL: &str =
    "SELECT CASE WHEN json_valid(value) THEN json_extract(value, '$.history') END, \
     COALESCE(created_at, 0) FROM conversations_v2 WHERE conversation_id = ?1 \
     ORDER BY updated_at DESC LIMIT 1";

pub async fn scan(home: &SourceHome, since_ms: Option<i64>) -> Vec<SessionRef> {
    let mut out = Vec::new();
    let mut push = |session: SessionRef| {
        if since_ms.is_none_or(|since| session.mtime_ms >= since) {
            out.push(session);
        }
    };
    let dir = sessions_dir(home);
    // The CLI's chats.
    for file in std::fs::read_dir(dir.join("cli"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let path = file.path();
        let is_chat = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("jsonl"));
        let (Some(id), Some((mtime_ms, size))) = (
            path.file_stem()
                .and_then(|s| s.to_str())
                .map(str::to_string),
            file_stamp(&path),
        ) else {
            continue;
        };
        if !is_chat || !path.is_file() {
            continue;
        }
        let header = json_file(&path.with_extension("json")).unwrap_or(Value::Null);
        // A subagent's chat names the chat that started it.
        if text_field(&header, "parent_session_id").is_some_and(|parent| parent != id) {
            continue;
        }
        push(SessionRef {
            external_id: id,
            cwd: text_field(&header, "cwd").and_then(|c| folder_of(&c)),
            path,
            mtime_ms,
            size,
            updated_ms: Some(mtime_ms),
            ..SessionRef::default()
        });
    }
    // The IDE's chats: one folder `sess_…` per chat, in a folder per workspace.
    for workspace in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        for chat in std::fs::read_dir(workspace.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            let path = chat.path().join("messages.jsonl");
            let (Some(name), Some((mtime_ms, size))) = (
                chat.file_name().to_str().map(str::to_string),
                file_stamp(&path),
            ) else {
                continue;
            };
            if !name.starts_with("sess_") {
                continue;
            }
            let meta = json_file(&chat.path().join("session.json")).unwrap_or(Value::Null);
            push(SessionRef {
                external_id: text_field(&meta, "id").unwrap_or(name),
                cwd: meta
                    .get("workspacePaths")
                    .and_then(Value::as_array)
                    .and_then(|paths| paths.iter().filter_map(Value::as_str).find_map(folder_of)),
                title: text_field(&meta, "title"),
                path,
                mtime_ms,
                size,
                updated_ms: Some(mtime_ms),
                ..SessionRef::default()
            });
        }
    }
    // The chats without a window. The table is only there once one was kept.
    let db = db_path(home);
    if std::fs::metadata(&db).map_or(0, |m| m.len()) > 0 && safety::check_sql(ROWS_SQL).is_ok() {
        if let Ok(opened) = safety::open_sqlite(&db, false).await {
            let rows: Vec<(String, String, i64, i64)> = sqlx::query_as(ROWS_SQL)
                .fetch_all(&opened.pool)
                .await
                .unwrap_or_default();
            let mut last = String::new();
            for (id, key, updated, size) in rows {
                if id.is_empty() || id == last {
                    continue;
                }
                last.clone_from(&id);
                let updated = epoch_ms(updated as f64).unwrap_or(0);
                push(SessionRef {
                    external_id: id,
                    path: db.clone(),
                    mtime_ms: updated,
                    size,
                    cwd: folder_of(&key),
                    updated_ms: Some(updated),
                    ..SessionRef::default()
                });
            }
        }
    }
    out.sort_by(|a, b| (&a.path, &a.external_id).cmp(&(&b.path, &b.external_id)));
    out
}

pub async fn read(session: &SessionRef) -> Result<SessionData, String> {
    let name = session
        .path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    if name.ends_with(".sqlite3") {
        safety::check_sql(HISTORY_SQL)?;
        let db = safety::open_sqlite(&session.path, false).await?;
        let row: Option<(Option<String>, i64)> = sqlx::query_as(HISTORY_SQL)
            .bind(&session.external_id)
            .fetch_optional(&db.pool)
            .await
            .map_err(|e| e.to_string())?;
        let Some((Some(history), created)) = row else {
            return Ok(SessionData::default());
        };
        return Ok(parse_history(&history, epoch_ms(created as f64).unwrap_or(0)).into());
    }
    let text = safety::read_text(&session.path)?;
    if name == "messages.jsonl" {
        Ok(parse_messages(&text).into())
    } else {
        Ok(parse_cli(&text).into())
    }
}

fn lines(text: &str) -> impl Iterator<Item = (usize, Value)> + '_ {
    text.lines().enumerate().filter_map(|(index, raw)| {
        let line = serde_json::from_str::<Value>(raw.trim().trim_start_matches('\u{feff}')).ok()?;
        line.is_object().then_some((index, line))
    })
}

/// The `text` parts of a CLI message, joined.
fn cli_text(data: &Value) -> String {
    data.get("content")
        .and_then(Value::as_array)
        .map(|parts| {
            parts
                .iter()
                .filter(|p| {
                    p.get("kind")
                        .and_then(Value::as_str)
                        .is_none_or(|k| k == "text")
                })
                .filter_map(|p| p.get("data").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

/// The turns of a CLI chat (`cli/<id>.jsonl`).
pub fn parse_cli(text: &str) -> Vec<super::ChatTurn> {
    let mut turns = Turns::default();
    let mut last_ms = 0;
    // The answer being written: its message id and the pieces so far.
    let mut piece: Option<(String, String)> = None;
    for (index, line) in lines(text) {
        let Some(data) = line.get("data") else {
            continue;
        };
        if let Some(at) = data
            .pointer("/meta/timestamp")
            .and_then(Value::as_f64)
            .and_then(epoch_ms)
        {
            last_ms = at;
        }
        let id = data.get("message_id").and_then(Value::as_str).unwrap_or("");
        let said = cli_text(data);
        match line.get("kind").and_then(Value::as_str) {
            Some("Prompt") => {
                if let Some((_, answer)) = piece.take() {
                    turns.answer(last_ms, &answer);
                }
                let key = if id.is_empty() {
                    format!("L{index}-{}", short_hash(&said))
                } else {
                    id.to_string()
                };
                turns.request(key, last_ms, &said);
            }
            Some("AssistantMessage") if !said.is_empty() => match &mut piece {
                Some((open, answer)) if !id.is_empty() && open == id => answer.push_str(&said),
                _ => {
                    if let Some((_, answer)) = piece.replace((id.to_string(), said)) {
                        turns.answer(last_ms, &answer);
                    }
                }
            },
            _ => {}
        }
    }
    if let Some((_, answer)) = piece {
        turns.answer(last_ms, &answer);
    }
    turns.finish()
}

/// The words of an IDE message: text, or the text blocks of a list.
fn ide_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(text)) => text.trim().to_string(),
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter(|b| {
                b.get("type")
                    .and_then(Value::as_str)
                    .is_none_or(|t| t == "text")
            })
            .filter_map(|b| {
                b.get("text")
                    .or_else(|| b.get("content"))
                    .and_then(Value::as_str)
            })
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// The turns of an IDE chat (`sess_…/messages.jsonl`).
pub fn parse_messages(text: &str) -> Vec<super::ChatTurn> {
    let mut turns = Turns::default();
    let mut last_ms = 0;
    for (index, line) in lines(text) {
        let at = line
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(rfc3339_ms)
            .unwrap_or(last_ms + 1);
        last_ms = at;
        // Today's lines keep the message in `payload`; older ones are the message.
        let message = line.get("payload").unwrap_or(&line);
        let kind = message
            .get("type")
            .or_else(|| message.get("role"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let said = ide_text(message.get("content"));
        match kind {
            "user" | "human" | "prompt" => {
                let key = line
                    .get("id")
                    .and_then(Value::as_str)
                    .map_or_else(|| format!("L{index}-{}", short_hash(&said)), str::to_string);
                turns.request(key, at, &said);
            }
            "assistant" | "bot" | "response"
                if message.get("operationType").and_then(Value::as_str) != Some("Reasoning") =>
            {
                turns.answer(at, &said);
            }
            _ => {}
        }
    }
    turns.finish()
}

/// The turns of a chat without a window: the `history` of its row.
pub fn parse_history(history: &str, created_ms: i64) -> Vec<super::ChatTurn> {
    let Ok(Value::Array(history)) = serde_json::from_str::<Value>(history) else {
        return Vec::new();
    };
    let mut turns = Turns::default();
    let mut last_ms = created_ms;
    for (index, turn) in history.iter().enumerate() {
        let at = turn
            .pointer("/user/timestamp")
            .and_then(Value::as_str)
            .and_then(rfc3339_ms)
            .unwrap_or(last_ms + 1);
        last_ms = at;
        // `Prompt` (and a cancelled tool call) carries what the person wrote.
        let prompt = turn
            .pointer("/user/content")
            .and_then(Value::as_object)
            .and_then(|variant| variant.values().find_map(|v| v.get("prompt")?.as_str()));
        if let Some(prompt) = prompt {
            turns.request(format!("t{index}-{}", short_hash(prompt)), at, prompt);
        }
        let said = turn
            .get("assistant")
            .and_then(Value::as_object)
            .and_then(|variant| variant.values().find_map(|v| v.get("content")?.as_str()));
        if let Some(said) = said {
            turns.answer(at, said);
        }
    }
    turns.finish()
}

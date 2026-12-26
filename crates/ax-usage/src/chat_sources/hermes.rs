//! Hermes Agent: `~/.hermes/state.db`, and one `state.db` per profile in
//! `~/.hermes/profiles/<profile>/`.
//!
//! `messages` has one row per message: `id`, `session_id`, `role`, `content`
//! and `timestamp` (seconds). `sessions` (when it is there) has the `cwd`,
//! the `source` that started the chat (`cli`, `telegram`, `cron`, …), the
//! `parent_session_id`, `model_config` (JSON) and in some versions a `title`.
//!
//! Only `user` and `assistant` text is imported. Left out: `tool` rows and the
//! tool calls of an answer, images, a turn the person rewound (`active = 0`),
//! the summary a compaction writes, the chats of subagents and the runs of a
//! schedule (`source = 'cron'`), whose prompt nobody typed. A compaction keeps
//! the old rows (`compacted = 1`) and writes the part it keeps again as new
//! rows; those copies are read once. A store is opened read-only and
//! immutable; what still waits in a write-ahead log is read on a later run.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use serde_json::Value;
use sqlx::SqlitePool;

use super::{epoch_ms, folder_of, safety, SessionData, SessionRef, SourceHome, Turns};

/// How content that is more than text starts.
const PARTS_PREFIX: &str = "\u{0}json:";
/// How the summary of a compaction starts, and where it ends when a request
/// follows it in the same message.
const SUMMARY_STARTS: &[&str] = &["[CONTEXT COMPACTION", "[CONTEXT SUMMARY]:"];
const SUMMARY_END: &str = "--- END OF CONTEXT SUMMARY";

fn home_dir(home: &SourceHome) -> PathBuf {
    home.home.join(".hermes")
}

/// Every Hermes store on this machine; the main one is named even when it is
/// not there, so the import can say where it looked.
pub fn roots(home: &SourceHome) -> Vec<PathBuf> {
    let base = home_dir(home);
    let mut out = vec![base.join("state.db")];
    if let Ok(profiles) = std::fs::read_dir(base.join("profiles")) {
        let mut found: Vec<PathBuf> = profiles
            .flatten()
            .map(|p| p.path().join("state.db"))
            .filter(|p| p.is_file())
            .collect();
        found.sort();
        out.extend(found);
    }
    out
}

async fn columns(pool: &SqlitePool, table: &str) -> HashSet<String> {
    let sql = format!("SELECT name FROM pragma_table_info('{table}')");
    sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(sql))
        .fetch_all(pool)
        .await
        .unwrap_or_default()
        .into_iter()
        .collect()
}

/// The rows of `messages` that are still part of the chat.
fn live(columns: &HashSet<String>) -> &'static str {
    match (columns.contains("active"), columns.contains("compacted")) {
        (true, true) => "AND (active = 1 OR compacted = 1)",
        (true, false) => "AND active = 1",
        _ => "",
    }
}

/// What `sessions` says about one chat.
#[derive(Debug, Clone, Default)]
struct Meta {
    cwd: Option<String>,
    title: Option<String>,
    parent: Option<String>,
    left_out: bool,
}

async fn metas(pool: &SqlitePool) -> HashMap<String, Meta> {
    let columns = columns(pool, "sessions").await;
    if !columns.contains("id") {
        return HashMap::new();
    }
    let text = |name: &str| {
        if columns.contains(name) {
            format!("COALESCE(CAST({name} AS TEXT), '')")
        } else {
            "''".to_string()
        }
    };
    let sql = format!(
        "SELECT CAST(id AS TEXT), {}, {}, {}, {}, {} FROM sessions",
        text("cwd"),
        text("source"),
        text("parent_session_id"),
        text("model_config"),
        text("title"),
    );
    if safety::check_sql(&sql).is_err() {
        return HashMap::new();
    }
    let rows: Vec<(String, String, String, String, String, String)> =
        sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .fetch_all(pool)
            .await
            .unwrap_or_default();
    rows.into_iter()
        .map(|(id, cwd, source, parent, config, title)| {
            let config: Value = serde_json::from_str(&config).unwrap_or(Value::Null);
            let delegated = config
                .get("_delegate_from")
                .and_then(Value::as_str)
                .is_some_and(|from| !from.is_empty());
            let subagent = delegated || (source == "subagent" && !parent.is_empty());
            let title = title.lines().next().map(str::trim).unwrap_or("");
            let meta = Meta {
                cwd: folder_of(&cwd),
                title: (!title.is_empty()).then(|| title.to_string()),
                parent: (!parent.is_empty() && parent != id).then_some(parent),
                left_out: subagent || source == "cron",
            };
            (id, meta)
        })
        .collect()
}

/// The folder of a chat, or of the chat it was branched from.
fn folder(metas: &HashMap<String, Meta>, id: &str) -> Option<String> {
    let mut at = metas.get(id)?;
    for _ in 0..8 {
        if at.cwd.is_some() {
            return at.cwd.clone();
        }
        at = metas.get(at.parent.as_deref()?)?;
    }
    None
}

pub async fn scan(home: &SourceHome, since_ms: Option<i64>) -> Result<Vec<SessionRef>, String> {
    let mut out: Vec<SessionRef> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for path in roots(home) {
        if std::fs::metadata(&path).map_or(0, |m| m.len()) == 0 {
            continue;
        }
        let db = safety::open_sqlite(&path, false).await?;
        let columns = columns(&db.pool, "messages").await;
        if !["session_id", "role", "content", "timestamp"]
            .iter()
            .all(|c| columns.contains(*c))
        {
            continue;
        }
        let metas = metas(&db.pool).await;
        let sql = format!(
            "SELECT CAST(session_id AS TEXT), COUNT(*), COALESCE(MAX(CAST(timestamp AS REAL)), 0) \
             FROM messages WHERE role IN ('user', 'assistant') {} \
             GROUP BY session_id ORDER BY session_id",
            live(&columns)
        );
        safety::check_sql(&sql)?;
        let rows: Vec<(String, i64, f64)> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .fetch_all(&db.pool)
            .await
            .map_err(|e| format!("{}: {e}", path.display()))?;
        for (id, count, last) in rows {
            let meta = metas.get(&id).cloned().unwrap_or_default();
            if id.is_empty() || meta.left_out || !seen.insert(id.clone()) {
                continue;
            }
            let updated = epoch_ms(last).unwrap_or(0);
            if since_ms.is_some_and(|since| updated < since) {
                continue;
            }
            out.push(SessionRef {
                cwd: folder(&metas, &id),
                external_id: id,
                path: path.clone(),
                mtime_ms: updated,
                size: count,
                updated_ms: Some(updated),
                title: meta.title,
                ..SessionRef::default()
            });
        }
    }
    Ok(out)
}

/// One row of `messages`.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: i64,
    pub role: String,
    pub content: String,
    /// Seconds since 1970.
    pub timestamp: f64,
    /// A row a compaction put away: `active = 0` and `compacted = 1`.
    pub archived: bool,
}

pub async fn read(session: &SessionRef) -> Result<SessionData, String> {
    let db = safety::open_sqlite(&session.path, false).await?;
    let columns = columns(&db.pool, "messages").await;
    let archived = if columns.contains("active") && columns.contains("compacted") {
        "CASE WHEN active = 0 AND compacted = 1 THEN 1 ELSE 0 END"
    } else {
        "0"
    };
    let sql = format!(
        "SELECT id, CAST(role AS TEXT), CAST(content AS TEXT), \
         COALESCE(CAST(timestamp AS REAL), 0), {archived} FROM messages \
         WHERE session_id = ?1 AND role IN ('user', 'assistant') \
         AND content IS NOT NULL AND content <> '' {} ORDER BY id",
        live(&columns)
    );
    safety::check_sql(&sql)?;
    let rows: Vec<(i64, String, String, f64, i64)> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(&session.external_id)
        .fetch_all(&db.pool)
        .await
        .map_err(|e| e.to_string())?;
    let rows: Vec<Row> = rows
        .into_iter()
        .map(|(id, role, content, timestamp, archived)| Row {
            id,
            role,
            content,
            timestamp,
            archived: archived != 0,
        })
        .collect();
    Ok(turns_of(&rows).into())
}

/// The words of a message: its text, or the text parts of content that also
/// holds images.
fn text_of(content: &str) -> String {
    let Some(parts) = content.strip_prefix(PARTS_PREFIX) else {
        return content.trim().to_string();
    };
    let part_text = |part: &Value| match part {
        Value::String(text) => Some(text.trim().to_string()),
        Value::Object(_)
            if part
                .get("type")
                .and_then(Value::as_str)
                .is_none_or(|t| t == "text") =>
        {
            part.get("text")
                .and_then(Value::as_str)
                .map(|t| t.trim().to_string())
        }
        _ => None,
    };
    match serde_json::from_str::<Value>(parts) {
        Ok(Value::Array(parts)) => parts
            .iter()
            .filter_map(part_text)
            .filter(|t| !t.is_empty() && !t.starts_with("[Attached image"))
            .collect::<Vec<_>>()
            .join("\n"),
        Ok(part) => part_text(&part).unwrap_or_default(),
        Err(_) => String::new(),
    }
}

/// What is left of a message once the summary of a compaction is taken out.
fn without_summary(text: &str) -> &str {
    if !SUMMARY_STARTS.iter().any(|s| text.starts_with(s)) {
        return text;
    }
    match text.find(SUMMARY_END) {
        Some(at) => text[at..].split_once('\n').map_or("", |(_, rest)| rest),
        None => "",
    }
}

/// The turns of a chat's rows, in the order Hermes wrote them.
pub fn turns_of(rows: &[Row]) -> Vec<super::ChatTurn> {
    // What a compaction put away, so the copy it wrote back is read once.
    let mut put_away: HashMap<(&str, String), usize> = HashMap::new();
    for row in rows.iter().filter(|r| r.archived) {
        *put_away
            .entry((row.role.as_str(), text_of(&row.content)))
            .or_default() += 1;
    }
    let mut turns = Turns::default();
    for row in rows {
        let text = text_of(&row.content);
        if !row.archived {
            if let Some(left) = put_away.get_mut(&(row.role.as_str(), text.clone())) {
                if *left > 0 {
                    *left -= 1;
                    continue;
                }
            }
        }
        let text = without_summary(&text).trim();
        if text.is_empty() {
            continue;
        }
        let at = epoch_ms(row.timestamp).unwrap_or(0);
        match row.role.as_str() {
            "user" => turns.request(format!("m{}", row.id), at, text),
            "assistant" => turns.answer(at, text),
            _ => {}
        }
    }
    turns.finish()
}

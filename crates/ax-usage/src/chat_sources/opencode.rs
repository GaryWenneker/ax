//! opencode: one database, `~/.local/share/opencode/opencode.db` on every
//! system (`$XDG_DATA_HOME/opencode/opencode.db` when that is set).
//!
//! opencode 1 keeps a chat in three tables. `session` has the id, `title`,
//! `directory`, `parent_id` and the times; `message.data` is JSON with the
//! `role`; `part.data` is JSON with a `type`, and a `text` part holds the
//! words.
//!
//! opencode 2 keeps it in `session_v2` and `session_message`. A message has a
//! `type`: for `user` the words are `data.text`, for `assistant` they are the
//! `text` parts of `data.content`, or since 2.4 the `text` rows of
//! `session_part`. A store that was upgraded has both sets of tables; a chat
//! is read from the newer set when it has messages there.
//!
//! Only what the person and the agent said is imported. Left out: tool and
//! reasoning parts, text opencode wrote itself under the person's name
//! (`synthetic`, `ignored`), the summary a compaction leaves, the message
//! types of opencode itself (`system`, `shell`, `skill`, …), and the chats of
//! subagents (a session with a `parent_id`). The database can be many GB: it
//! is opened read-only and immutable, never copied, and each query takes the
//! text out in SQL, so tool output is never loaded. What still waits in its
//! write-ahead log is read on a later run.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use sqlx::SqlitePool;

use super::{epoch_ms, folder_of, safety, SessionData, SessionRef, SourceHome, Turns};

pub fn roots(home: &SourceHome) -> Vec<PathBuf> {
    let mut out = vec![home.xdg_data.join("opencode").join("opencode.db")];
    // Started from a desktop without the shell's `XDG_DATA_HOME`, opencode
    // writes to the default folder.
    let default = home
        .home
        .join(".local")
        .join("share")
        .join("opencode")
        .join("opencode.db");
    if !out.contains(&default) {
        out.push(default);
    }
    out
}

/// `column` of a JSON document, or nothing when the row is not JSON.
fn json(column: &str, path: &str) -> String {
    format!("CASE WHEN json_valid({column}) THEN json_extract({column}, '{path}') END")
}

async fn names(pool: &SqlitePool, sql: &'static str) -> HashSet<String> {
    sqlx::query_scalar::<_, String>(sql)
        .fetch_all(pool)
        .await
        .unwrap_or_default()
        .into_iter()
        .collect()
}

async fn tables(pool: &SqlitePool) -> HashSet<String> {
    names(pool, "SELECT name FROM sqlite_master WHERE type = 'table'").await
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

/// A title someone gave: opencode names a new chat `New session - <time>`.
fn title_of(title: &str) -> Option<String> {
    let title = title.lines().next()?.trim();
    (!title.is_empty() && !title.to_ascii_lowercase().starts_with("new session"))
        .then(|| title.to_string())
}

pub async fn scan(home: &SourceHome, since_ms: Option<i64>) -> Result<Vec<SessionRef>, String> {
    let mut out: Vec<SessionRef> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for path in roots(home) {
        if std::fs::metadata(&path).map_or(0, |m| m.len()) == 0 {
            continue;
        }
        let db = safety::open_sqlite(&path, false).await?;
        let tables = tables(&db.pool).await;
        // The newer table first: an upgraded store has a chat in both.
        for table in ["session_v2", "session"] {
            if !tables.contains(table) {
                continue;
            }
            let columns = columns(&db.pool, table).await;
            let text = |name: &str| {
                if columns.contains(name) {
                    format!("COALESCE(CAST({name} AS TEXT), '')")
                } else {
                    "''".to_string()
                }
            };
            let number = |name: &str| {
                if columns.contains(name) {
                    format!("COALESCE(CAST({name} AS REAL), 0)")
                } else {
                    "0".to_string()
                }
            };
            let sql = format!(
                "SELECT CAST(id AS TEXT), {}, {}, {}, {}, {} FROM {table} ORDER BY id",
                text("directory"),
                text("title"),
                text("parent_id"),
                number("time_created"),
                number("time_updated"),
            );
            safety::check_sql(&sql)?;
            let rows: Vec<(String, String, String, String, f64, f64)> =
                sqlx::query_as(sqlx::AssertSqlSafe(sql))
                    .fetch_all(&db.pool)
                    .await
                    .map_err(|e| format!("{}: {e}", path.display()))?;
            for (id, directory, title, parent, created, updated) in rows {
                if id.is_empty() || !seen.insert(id.clone()) {
                    continue;
                }
                // A subagent's chat names the session that started it.
                if !parent.is_empty() && parent != id {
                    continue;
                }
                let updated = epoch_ms(updated).or_else(|| epoch_ms(created)).unwrap_or(0);
                if since_ms.is_some_and(|since| updated < since) {
                    continue;
                }
                out.push(SessionRef {
                    external_id: id,
                    path: path.clone(),
                    mtime_ms: updated,
                    size: 0,
                    cwd: folder_of(&directory),
                    updated_ms: Some(updated),
                    title: title_of(&title),
                    ..SessionRef::default()
                });
            }
        }
    }
    Ok(out)
}

pub async fn read(session: &SessionRef) -> Result<SessionData, String> {
    let db = safety::open_sqlite(&session.path, false).await?;
    let tables = tables(&db.pool).await;
    let id = &session.external_id;
    if tables.contains("session_message") {
        let turns = read_v2(&db.pool, &tables, id).await?;
        if !turns.is_empty() {
            return Ok(turns.into());
        }
    }
    if tables.contains("message") && tables.contains("part") {
        return Ok(read_v1(&db.pool, id).await?.into());
    }
    Ok(SessionData::default())
}

/// opencode 1: the `text` parts of each message, in the order of the parts.
async fn read_v1(pool: &SqlitePool, id: &str) -> Result<Vec<super::ChatTurn>, String> {
    // A part names its session too in every store but the oldest; opencode
    // keeps an index on that, which finds a chat's parts without a pass over
    // the whole table.
    let of_session = if columns(pool, "part").await.contains("session_id") {
        "AND p.session_id = ?1"
    } else {
        ""
    };
    let sql = format!(
        "SELECT CAST(m.id AS TEXT), COALESCE({role}, ''), \
         COALESCE(CAST(COALESCE({made}, m.time_created) AS REAL), 0), \
         CASE WHEN json_valid(m.data) AND json_type(m.data, '$.summary') = 'true' THEN 1 ELSE 0 END, \
         COALESCE({agent}, {mode}, ''), COALESCE({text}, ''), \
         COALESCE(CAST({synthetic} AS INTEGER), 0), COALESCE(CAST({ignored} AS INTEGER), 0) \
         FROM message m JOIN part p ON p.message_id = m.id \
         WHERE m.session_id = ?1 {of_session} AND {kind} = 'text' \
         ORDER BY m.time_created, m.id, p.id",
        role = json("m.data", "$.role"),
        made = json("m.data", "$.time.created"),
        agent = json("m.data", "$.agent"),
        mode = json("m.data", "$.mode"),
        text = json("p.data", "$.text"),
        synthetic = json("p.data", "$.synthetic"),
        ignored = json("p.data", "$.ignored"),
        kind = json("p.data", "$.type"),
    );
    safety::check_sql(&sql)?;
    type Row = (String, String, f64, i64, String, String, i64, i64);
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())?;
    // The text of one message: its parts joined.
    let mut messages: Vec<(String, String, i64, String)> = Vec::new();
    for (message, role, made, summary, agent, text, synthetic, ignored) in rows {
        if summary != 0 || agent == "compaction" || synthetic != 0 || ignored != 0 {
            continue;
        }
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        match messages.last_mut() {
            Some(last) if last.0 == message => {
                last.3.push_str("\n\n");
                last.3.push_str(text);
            }
            _ => messages.push((message, role, epoch_ms(made).unwrap_or(0), text.to_string())),
        }
    }
    let mut turns = Turns::default();
    for (message, role, at, text) in messages {
        match role.as_str() {
            "user" => turns.request(message, at, &text),
            "assistant" => turns.answer(at, &text),
            _ => {}
        }
    }
    Ok(turns.finish())
}

/// opencode 2: `user` and `assistant` messages in the order they were made.
async fn read_v2(
    pool: &SqlitePool,
    tables: &HashSet<String>,
    id: &str,
) -> Result<Vec<super::ChatTurn>, String> {
    let order = if columns(pool, "session_message").await.contains("seq") {
        "time_created, seq, id"
    } else {
        "time_created, id"
    };
    let sql = format!(
        "SELECT CAST(id AS TEXT), CAST(type AS TEXT), \
         COALESCE(CAST(COALESCE({made}, time_created) AS REAL), 0), COALESCE({text}, '') \
         FROM session_message WHERE session_id = ?1 AND type IN ('user', 'assistant') \
         ORDER BY {order}",
        made = json("data", "$.time.created"),
        text = json("data", "$.text"),
    );
    safety::check_sql(&sql)?;
    let messages: Vec<(String, String, f64, String)> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())?;
    if messages.is_empty() {
        return Ok(Vec::new());
    }
    // What the agent said, per message: the parts kept in the message itself…
    let inline_sql = "SELECT CAST(sm.id AS TEXT), COALESCE(json_extract(j.value, '$.text'), '') \
         FROM session_message sm, \
         json_each(CASE WHEN json_valid(sm.data) AND json_type(sm.data, '$.content') = 'array' \
         THEN json_extract(sm.data, '$.content') ELSE '[]' END) j \
         WHERE sm.session_id = ?1 AND sm.type = 'assistant' \
         AND j.type = 'object' AND json_extract(j.value, '$.type') = 'text' \
         ORDER BY sm.id, j.key";
    safety::check_sql(inline_sql)?;
    let mut said: HashMap<String, Vec<String>> = HashMap::new();
    let inline: Vec<(String, String)> = sqlx::query_as(inline_sql)
        .bind(id)
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())?;
    for (message, text) in inline {
        said.entry(message).or_default().push(text);
    }
    // …or, since 2.4, in rows of their own.
    if tables.contains("session_part") {
        let order = if columns(pool, "session_part").await.contains("ordinal") {
            "sp.message_id, sp.ordinal"
        } else {
            "sp.message_id, sp.rowid"
        };
        let sql = format!(
            "SELECT CAST(sp.message_id AS TEXT), COALESCE({text}, '') FROM session_part sp \
             WHERE sp.message_id IN (SELECT id FROM session_message \
             WHERE session_id = ?1 AND type = 'assistant') AND {kind} = 'text' ORDER BY {order}",
            text = json("sp.data", "$.text"),
            kind = json("sp.data", "$.type"),
        );
        safety::check_sql(&sql)?;
        let rows: Vec<(String, String)> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(id)
            .fetch_all(pool)
            .await
            .map_err(|e| e.to_string())?;
        let mut parts: HashMap<String, Vec<String>> = HashMap::new();
        for (message, text) in rows {
            parts.entry(message).or_default().push(text);
        }
        said.extend(parts);
    }
    let mut turns = Turns::default();
    for (message, kind, made, text) in messages {
        let at = epoch_ms(made).unwrap_or(0);
        if kind == "user" {
            turns.request(message, at, &text);
        } else if let Some(texts) = said.get(&message) {
            let texts: Vec<&str> = texts
                .iter()
                .map(|t| t.trim())
                .filter(|t| !t.is_empty())
                .collect();
            turns.answer(at, &texts.join("\n\n"));
        }
    }
    Ok(turns.finish())
}

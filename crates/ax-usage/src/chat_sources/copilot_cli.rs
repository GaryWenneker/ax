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
    // A standalone session has no title of its own; a chat of the VS Code Agents window keeps one.
    for session in out.iter_mut().filter(|s| s.title.is_none()) {
        session.title = session_title(home, session).await;
    }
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

/// Where VS Code keeps the chats of its Agents window: `<app data>/Code/agentSessionData/<chat id>/session.db`.
pub fn agent_session_data(home: &SourceHome) -> Vec<PathBuf> {
    ["Code", "Code - Insiders"]
        .iter()
        .map(|app| home.app_data.join(app).join("agentSessionData"))
        .collect()
}

/// The chat id of a chat that ran in the Agents window's scratch folder
/// `~/.copilot/chats/<chat id>` (its `cwd`).
pub fn agents_chat_id(cwd: &str) -> Option<String> {
    let parts: Vec<&str> = cwd.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    let at = parts.windows(2).position(|w| {
        w[0].eq_ignore_ascii_case(".copilot") && w[1].eq_ignore_ascii_case("chats")
    })?;
    let id = parts.get(at + 2)?.trim();
    (!id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
    .then(|| id.to_string())
}

/// The title of a standalone session that has none (F-039): the `summary` its
/// `workspace.yaml` keeps, else the title the Agents window keeps for the chat
/// in `agentSessionData/<chat id>/session.db`. `None` when neither has one;
/// the import then names the chat after its first request.
async fn session_title(home: &SourceHome, session: &SessionRef) -> Option<String> {
    if let Some(dir) = session.path.parent() {
        if session.path.file_name().and_then(|n| n.to_str()) == Some("events.jsonl") {
            if let Some(summary) = workspace_summary(&dir.join("workspace.yaml")) {
                return Some(summary);
            }
        }
    }
    let chat = session.cwd.as_deref().and_then(agents_chat_id)?;
    for root in agent_session_data(home) {
        let db = root.join(&chat).join("session.db");
        if db.is_file() {
            if let Some(title) = agents_chat_title(&db).await {
                return Some(title);
            }
        }
    }
    None
}

/// `summary:` of a Copilot CLI `workspace.yaml` (one line, quotes taken off).
pub fn workspace_summary(path: &Path) -> Option<String> {
    let text = safety::read_text(path).ok()?;
    text.lines().find_map(|line| {
        let value = line.strip_prefix("summary:")?.trim();
        let value = value.trim_matches(|c| c == '"' || c == '\'').trim();
        (!value.is_empty() && value != "|" && value != ">").then(|| value.to_string())
    })
}

/// Keys of the Agents window's session metadata that hold a chat's title.
const TITLE_KEYS: &[&str] = &["customTitle", "title", "label", "summary"];

/// The title a VS Code Agents chat keeps in its `session.db` (`session_metadata`,
/// read whole and searched for a title key; the layout is VS Code's own and may
/// change, so anything unexpected gives `None`, never an error).
pub async fn agents_chat_title(db: &Path) -> Option<String> {
    const SQL: &str = "SELECT * FROM session_metadata";
    safety::check_sql(SQL).ok()?;
    let opened = safety::open_sqlite(db, true).await.ok()?;
    let rows = sqlx::query(SQL).fetch_all(&opened.pool).await.ok()?;
    use sqlx::{Column as _, Row as _};
    let mut pairs: Vec<(String, String)> = Vec::new();
    for row in &rows {
        let columns: Vec<String> = row.columns().iter().map(|c| c.name().to_string()).collect();
        let text = |i: usize| row.try_get::<String, _>(i).ok();
        // A key/value table: one row per key.
        let key_at = columns.iter().position(|c| c.eq_ignore_ascii_case("key"));
        let value_at = columns.iter().position(|c| c.eq_ignore_ascii_case("value"));
        if let (Some(k), Some(v)) = (key_at, value_at) {
            if let (Some(key), Some(value)) = (text(k), text(v)) {
                pairs.push((key, value));
            }
            continue;
        }
        // Else one column per key.
        for (i, name) in columns.iter().enumerate() {
            if let Some(value) = text(i) {
                pairs.push((name.clone(), value));
            }
        }
    }
    for want in TITLE_KEYS {
        for (key, value) in &pairs {
            if key.eq_ignore_ascii_case(want) {
                if let Some(title) = clean_title(value) {
                    return Some(title);
                }
            }
        }
    }
    // A value can be JSON that holds the title (`{"title": …}`).
    for (_, value) in &pairs {
        let Ok(json) = serde_json::from_str::<Value>(value) else {
            continue;
        };
        for want in TITLE_KEYS {
            if let Some(title) = json
                .get(*want)
                .and_then(Value::as_str)
                .and_then(clean_title)
            {
                return Some(title);
            }
        }
    }
    None
}

fn clean_title(text: &str) -> Option<String> {
    let line = text.lines().next()?.trim().trim_matches('"').trim();
    (!line.is_empty() && line.len() <= 300 && !line.starts_with('{')).then(|| line.to_string())
}

pub(crate) fn cwd_of_line(line: &str) -> Option<String> {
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
                    branch: None,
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
                    branch: None,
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

#[cfg(test)]
mod title_tests {
    use super::*;

    fn events(cwd: &str) -> String {
        format!(
            "{}\n{}\n",
            serde_json::json!({"type": "session.start", "timestamp": "2026-12-10T10:00:00Z", "data": {"context": {"cwd": cwd}}}),
            serde_json::json!({"type": "user.message", "id": "e1", "timestamp": "2026-12-10T10:00:05Z", "data": {"content": "Fix the parser"}}),
        )
    }

    #[tokio::test]
    async fn workspaceless_agents_chats_get_their_title() {
        let tmp = tempfile::tempdir().unwrap();
        let home = SourceHome::at(tmp.path());
        let chats = tmp.path().join(".copilot/chats/99cef30c");
        std::fs::create_dir_all(&chats).unwrap();
        // An Agents chat: its title is in agentSessionData/<chat id>/session.db.
        let agents = session_state_dir(&home).join("9f1ad9ec");
        std::fs::create_dir_all(&agents).unwrap();
        std::fs::write(
            agents.join("events.jsonl"),
            events(&chats.display().to_string()),
        )
        .unwrap();
        let db_dir = home.app_data.join("Code/agentSessionData/99cef30c");
        std::fs::create_dir_all(&db_dir).unwrap();
        let db = db_dir.join("session.db");
        {
            use sqlx::ConnectOptions as _;
            let mut conn = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(&db)
                .create_if_missing(true)
                .connect()
                .await
                .unwrap();
            sqlx::query("CREATE TABLE session_metadata (key TEXT PRIMARY KEY, value TEXT)")
                .execute(&mut conn)
                .await
                .unwrap();
            sqlx::query("INSERT INTO session_metadata VALUES ('defaultChatProviderData', '{\"sdkSessionId\":\"9f1ad9ec\"}'), ('title', 'Release notes for 2026.13')")
                .execute(&mut conn)
                .await
                .unwrap();
        }
        // A standalone CLI session with a workspace.yaml summary.
        let cli = session_state_dir(&home).join("cli-1");
        std::fs::create_dir_all(&cli).unwrap();
        std::fs::write(cli.join("events.jsonl"), events("/w/app")).unwrap();
        std::fs::write(
            cli.join("workspace.yaml"),
            "id: cli-1\ncwd: /w/app\nsummary: \"Rename the helper\"\n",
        )
        .unwrap();
        // A session with neither keeps no title (the import uses its first request).
        let plain = session_state_dir(&home).join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        std::fs::write(plain.join("events.jsonl"), events("/w/other")).unwrap();

        let found = scan(&home, None).await.unwrap();
        let title = |id: &str| {
            found
                .iter()
                .find(|s| s.external_id == id)
                .and_then(|s| s.title.clone())
        };
        assert_eq!(
            title("9f1ad9ec").as_deref(),
            Some("Release notes for 2026.13")
        );
        assert_eq!(title("cli-1").as_deref(), Some("Rename the helper"));
        assert_eq!(title("plain"), None);
        assert_eq!(
            agents_chat_id(r"C:\Users\me\.copilot\chats\abc-1"),
            Some("abc-1".into())
        );
        assert_eq!(agents_chat_id("/w/app"), None);
    }
}

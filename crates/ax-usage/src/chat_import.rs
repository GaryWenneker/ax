//! Import agent transcripts written before ax kept every chat: each Claude Code
//! session file under `~/.claude/projects/` becomes a registered session with its
//! turns (request, answer, time and source folder) and its conversation, in the
//! project its folder belongs to. Importing again adds only what is new.

use std::path::{Path, PathBuf};

use serde_json::Value;
use sqlx::SqlitePool;

use crate::session_registry::{record_turn_end_with, record_turn_start_with, TurnStart};

/// Most bytes of one conversation entry (the store's own limit).
const ENTRY_BYTES: usize = 8_000;
/// A live hook turn with the same request this close in time is the same turn.
const SAME_TURN_MS: i64 = 10 * 60 * 1000;

/// What an import did.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub files: usize,
    pub sessions: usize,
    pub turns: usize,
    /// Turns that were already kept (an earlier import, or the live hooks).
    pub known: usize,
}

/// Where a folder's chats are kept: the project root, and the folder itself
/// when it is not that root.
pub type PlaceOf<'a> = &'a (dyn Fn(&Path) -> (PathBuf, Option<String>) + Send + Sync);

/// One request and the answer to it, as the transcript has them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedTurn {
    pub id: String,
    pub at_ms: i64,
    pub end_ms: i64,
    pub prompt: String,
    pub answer: String,
}

/// One session of a transcript file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedSession {
    pub session: String,
    pub cwd: Option<String>,
    pub turns: Vec<ImportedTurn>,
}

fn text_of(content: &Value) -> Option<String> {
    match content {
        Value::String(text) => Some(text.clone()),
        Value::Array(items) => {
            let parts: Vec<&str> = items
                .iter()
                .filter(|item| item.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|item| item.get("text").and_then(Value::as_str))
                .collect();
            (!parts.is_empty()).then(|| parts.join("\n"))
        }
        _ => None,
    }
}

fn time_of(line: &Value) -> Option<i64> {
    let stamp = line.get("timestamp")?.as_str()?;
    chrono::DateTime::parse_from_rfc3339(stamp)
        .ok()
        .map(|t| t.timestamp_millis())
}

/// The sessions in one Claude Code transcript (JSON lines). Side chains, meta
/// lines, tool results and requests that are only a client wrapper are left out.
pub fn parse_claude_transcript(text: &str) -> Vec<ImportedSession> {
    let mut sessions: Vec<ImportedSession> = Vec::new();
    for raw in text.lines() {
        let Ok(line) = serde_json::from_str::<Value>(raw) else {
            continue;
        };
        let kind = line.get("type").and_then(Value::as_str).unwrap_or("");
        if !matches!(kind, "user" | "assistant")
            || line.get("isSidechain").and_then(Value::as_bool) == Some(true)
            || line.get("isMeta").and_then(Value::as_bool) == Some(true)
        {
            continue;
        }
        let (Some(session), Some(at_ms)) = (
            line.get("sessionId").and_then(Value::as_str),
            time_of(&line),
        ) else {
            continue;
        };
        let Some(text) = line
            .get("message")
            .and_then(|m| m.get("content"))
            .and_then(text_of)
            .filter(|t| !t.trim().is_empty())
        else {
            continue;
        };
        let index = match sessions.iter().position(|s| s.session == session) {
            Some(index) => index,
            None => {
                sessions.push(ImportedSession {
                    session: session.to_string(),
                    cwd: None,
                    turns: Vec::new(),
                });
                sessions.len() - 1
            }
        };
        let entry = &mut sessions[index];
        if entry.cwd.is_none() {
            entry.cwd = line.get("cwd").and_then(Value::as_str).map(str::to_string);
        }
        if kind == "user" {
            if crate::session_registry::spoken_text(&text)
                .trim()
                .is_empty()
            {
                continue;
            }
            let id = line
                .get("uuid")
                .and_then(Value::as_str)
                .map_or_else(|| format!("import-{at_ms}"), |u| format!("import-{u}"));
            entry.turns.push(ImportedTurn {
                id,
                at_ms,
                end_ms: at_ms,
                prompt: text,
                answer: String::new(),
            });
        } else if let Some(turn) = entry.turns.last_mut() {
            if !turn.answer.is_empty() {
                turn.answer.push_str("\n\n");
            }
            turn.answer.push_str(&text);
            turn.end_ms = turn.end_ms.max(at_ms);
        }
    }
    sessions.retain(|s| !s.turns.is_empty());
    sessions
}

/// Session transcript files under `dir` (`<dir>/<project>/<session>.jsonl`),
/// changed at or after `since_ms`.
fn transcript_files(dir: &Path, since_ms: Option<i64>) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let Ok(projects) = std::fs::read_dir(dir) else {
        return files;
    };
    for project in projects.flatten() {
        let Ok(entries) = std::fs::read_dir(project.path()) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }
            let changed = entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(i64::MAX, |d| d.as_millis() as i64);
            if since_ms.is_none_or(|since| changed >= since) {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

async fn turn_is_known(
    pool: &SqlitePool,
    project: &str,
    session: &str,
    turn: &ImportedTurn,
) -> bool {
    let summary = crate::session_registry::summary_line(&turn.prompt);
    sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM ax_session_turn
         WHERE project_id = ?1 AND session_id = ?2
           AND (turn_id = ?3 OR (prompt_summary = ?4 AND ABS(started_at_ms - ?5) < ?6))",
    )
    .bind(project)
    .bind(session)
    .bind(&turn.id)
    .bind(summary)
    .bind(turn.at_ms)
    .bind(SAME_TURN_MS)
    .fetch_one(pool)
    .await
    .unwrap_or(0)
        > 0
}

async fn append_text(
    pool: &SqlitePool,
    conversation: &str,
    kind: &str,
    text: &str,
    at_ms: i64,
) -> Result<(), String> {
    let text = crate::redact::redact_text(text);
    let mut rest = text.as_str();
    while !rest.is_empty() {
        let mut cut = rest.len().min(ENTRY_BYTES);
        while !rest.is_char_boundary(cut) {
            cut -= 1;
        }
        let (part, tail) = rest.split_at(cut);
        rest = tail;
        if !part.trim().is_empty() {
            crate::durable::append_entry_at(pool, conversation, kind, part, at_ms).await?;
        }
    }
    Ok(())
}

/// Import one parsed session into `pool`.
///
/// With no `pool`, the session goes to the store of the project it belongs to
/// (its own `.ax/history.db`, or the home store for a folder that is not a project).
pub async fn import_session(
    pool: Option<&SqlitePool>,
    session: &ImportedSession,
    place_of: PlaceOf<'_>,
    since_ms: Option<i64>,
    report: &mut ImportReport,
) -> Result<(), String> {
    let folder = session
        .cwd
        .as_deref()
        .map(PathBuf::from)
        .unwrap_or_default();
    let (root, source_dir) = place_of(&folder);
    let opened;
    let pool = match pool {
        Some(pool) => pool,
        None => {
            opened = crate::project_store::open_project_pool(&root)
                .await
                .map_err(|e| e.to_string())?;
            &opened
        }
    };
    let project = crate::context_cache::project_scope(&root);
    let mut added = false;
    for turn in &session.turns {
        if since_ms.is_some_and(|since| turn.at_ms < since) {
            continue;
        }
        if turn_is_known(pool, &project, &session.session, turn).await {
            report.known += 1;
            continue;
        }
        record_turn_start_with(
            pool,
            &project,
            TurnStart {
                session_id: session.session.clone(),
                turn_id: turn.id.clone(),
                prompt: turn.prompt.clone(),
                agent: Some("claude".into()),
                agent_turn_id: None,
                source: "import".into(),
                started_at_ms: turn.at_ms,
                origin: Some("recovered".into()),
                source_dir: source_dir.clone(),
            },
        )
        .await?;
        record_turn_end_with(
            pool,
            &project,
            &session.session,
            &turn.id,
            "finished",
            None,
            turn.end_ms,
        )
        .await?;
        let conversation =
            crate::durable::project_conversation(pool, &root, &session.session).await?;
        append_text(pool, &conversation, "user", &turn.prompt, turn.at_ms).await?;
        if !turn.answer.trim().is_empty() {
            append_text(pool, &conversation, "assistant", &turn.answer, turn.end_ms).await?;
        }
        report.turns += 1;
        added = true;
    }
    if added {
        report.sessions += 1;
    }
    Ok(())
}

/// Import every Claude Code transcript under `dir` changed since `since_ms`.
pub async fn import_claude_transcripts(
    dir: &Path,
    since_ms: Option<i64>,
    place_of: PlaceOf<'_>,
) -> Result<ImportReport, String> {
    import_claude_transcripts_with(None, dir, since_ms, place_of).await
}

pub(crate) async fn import_claude_transcripts_with(
    pool: Option<&SqlitePool>,
    dir: &Path,
    since_ms: Option<i64>,
    place_of: PlaceOf<'_>,
) -> Result<ImportReport, String> {
    let mut report = ImportReport::default();
    for file in transcript_files(dir, since_ms) {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        report.files += 1;
        for session in parse_claude_transcript(&text) {
            import_session(pool, &session, place_of, since_ms, &mut report).await?;
        }
    }
    Ok(report)
}

/// Days of transcripts an automatic import reads the first time.
const FIRST_AUTO_DAYS: i64 = 30;
/// An automatic import runs at most this often.
const AUTO_EVERY_MS: i64 = 5 * 60 * 1000;

fn marker_path() -> PathBuf {
    crate::store::usage_db_path()
        .parent()
        .map_or_else(|| PathBuf::from(".ax"), Path::to_path_buf)
        .join("chat-import.json")
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Import the Claude Code chats written since the last import (the last 30
/// days the first time), at most every five minutes. History and preflight
/// call it, so chats the hooks missed are found too. `None` when it did not run.
pub async fn import_new_claude_chats(place_of: PlaceOf<'_>) -> Option<ImportReport> {
    let dir = claude_transcripts_dir()?;
    if !dir.is_dir() {
        return None;
    }
    let marker = marker_path();
    let last = std::fs::read_to_string(&marker)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.get("lastMs").and_then(Value::as_i64));
    let now = now_ms();
    if last.is_some_and(|last| now - last < AUTO_EVERY_MS) {
        return None;
    }
    // A file changed shortly before the last run may have grown since.
    let since = last.map_or(now - FIRST_AUTO_DAYS * 24 * 3600 * 1000, |last| {
        last - AUTO_EVERY_MS
    });
    let report = import_claude_transcripts(&dir, Some(since), place_of)
        .await
        .ok()?;
    let _ = std::fs::write(&marker, serde_json::json!({ "lastMs": now }).to_string());
    Some(report)
}

/// Record that a full import ran now.
pub fn mark_imported() {
    let _ = std::fs::write(
        marker_path(),
        serde_json::json!({ "lastMs": now_ms() }).to_string(),
    );
}

/// `~/.claude/projects`, where Claude Code keeps its session transcripts.
pub fn claude_transcripts_dir() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("CLAUDE_CONFIG_DIR") {
        if !dir.is_empty() {
            return Some(PathBuf::from(dir).join("projects"));
        }
    }
    ax_utils::paths::home_dir().map(|home| home.join(".claude").join("projects"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINES: &str = r#"{"type":"user","sessionId":"s-1","cwd":"/work/app","uuid":"u1","timestamp":"2026-12-10T21:00:00Z","message":{"role":"user","content":"Put the ax and AX Admin versions in the footer"}}
{"type":"assistant","sessionId":"s-1","timestamp":"2026-12-10T21:00:05Z","message":{"content":[{"type":"tool_use","name":"Read"}]}}
{"type":"user","sessionId":"s-1","timestamp":"2026-12-10T21:00:06Z","message":{"content":[{"type":"tool_result","content":"x"}]}}
{"type":"assistant","sessionId":"s-1","timestamp":"2026-12-10T21:09:00Z","message":{"content":[{"type":"text","text":"The footer now shows both versions."}]}}
{"type":"user","sessionId":"s-1","isMeta":true,"timestamp":"2026-12-10T21:10:00Z","message":{"content":"<local-command-caveat>x</local-command-caveat>"}}
{"type":"user","sessionId":"s-1","isSidechain":true,"timestamp":"2026-12-10T21:11:00Z","message":{"content":"side"}}
"#;

    #[test]
    fn a_transcript_becomes_requests_with_their_answers() {
        let sessions = parse_claude_transcript(LINES);
        assert_eq!(sessions.len(), 1);
        let session = &sessions[0];
        assert_eq!(session.cwd.as_deref(), Some("/work/app"));
        assert_eq!(session.turns.len(), 1);
        let turn = &session.turns[0];
        assert_eq!(turn.id, "import-u1");
        assert_eq!(turn.answer, "The footer now shows both versions.");
        assert!(turn.end_ms > turn.at_ms);
    }

    #[tokio::test]
    async fn an_import_registers_turns_once_with_their_folder() {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::store::open_pool_at(&dir.path().join("usage.db"))
            .await
            .unwrap();
        let projects = dir.path().join("projects/-work-app");
        std::fs::create_dir_all(&projects).unwrap();
        std::fs::write(projects.join("s-1.jsonl"), LINES).unwrap();
        let root = dir.path().join("repo");
        std::fs::create_dir_all(&root).unwrap();
        let place = |_: &Path| (root.clone(), Some("/work/app".to_string()));
        let first =
            import_claude_transcripts_with(Some(&pool), &dir.path().join("projects"), None, &place)
                .await
                .unwrap();
        assert_eq!((first.sessions, first.turns, first.known), (1, 1, 0));
        let again =
            import_claude_transcripts_with(Some(&pool), &dir.path().join("projects"), None, &place)
                .await
                .unwrap();
        assert_eq!((again.turns, again.known), (0, 1));
        let project = crate::context_cache::project_scope(&root);
        let (source, started): (Option<String>, i64) = sqlx::query_as(
            "SELECT source_dir, started_at_ms FROM ax_session_turn WHERE project_id = ? AND session_id = 's-1'",
        )
        .bind(&project)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(source.as_deref(), Some("/work/app"));
        assert_eq!(started, 1_796_936_400_000);
        let hits = crate::durable::search_conversations_in(
            &pool,
            Some(&project),
            &crate::durable::ConversationSearch {
                query: "footer".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(hits.len(), 2, "{hits:?}");
    }
}

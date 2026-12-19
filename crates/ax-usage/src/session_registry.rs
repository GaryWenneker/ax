//! The session registry: the authoritative record of every ax session and its turns.
//!
//! Before the registry, a session was pieced together from stores with their own
//! lifetimes (working notes, the MCP session index, the activity log), so a session
//! without notes or turns was invisible and ending a session erased it. The registry
//! is written when a session is created and when a turn begins or ends, and retention
//! never prunes it.
//!
//! Tables (usage database, see `store.rs`): `ax_session` (one row per project and
//! session) and `ax_session_turn` (one row per turn). Every row carries the project
//! scope and every query filters on it, so one project never sees another's sessions.
//!
//! Stored status is `active` or `completed`. `interrupted` and `abandoned` are derived
//! when a session is read, so detecting them needs no background job and never writes.

use std::path::Path;

use serde::Serialize;
use sqlx::{Row, SqlitePool};

use crate::context_cache::project_scope;
use crate::store::open_pool;

/// An open turn older than this makes an active session `interrupted`.
pub const INTERRUPTED_AFTER_MS: i64 = 6 * 60 * 60 * 1000;
/// An active session without activity for this long (and no open turn) is `abandoned`.
pub const ABANDONED_AFTER_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// Longest provisional title taken from a first prompt.
const TITLE_MAX_CHARS: usize = 80;
/// Longest prompt summary stored on a turn row.
const SUMMARY_MAX_CHARS: usize = 160;

pub(crate) fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Lifecycle state of a session as callers see it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionStatus {
    Active,
    Completed,
    Interrupted,
    Abandoned,
}

impl SessionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Completed => "completed",
            Self::Interrupted => "interrupted",
            Self::Abandoned => "abandoned",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "active" => Ok(Self::Active),
            "completed" | "ended" => Ok(Self::Completed),
            "interrupted" => Ok(Self::Interrupted),
            "abandoned" => Ok(Self::Abandoned),
            other => Err(format!(
                "unknown session status {other}: use active, completed, interrupted or abandoned"
            )),
        }
    }
}

/// The status a reader sees: a stored `completed` stays completed; an `active`
/// session with a turn open for longer than [`INTERRUPTED_AFTER_MS`] is
/// `interrupted`; one without any activity for [`ABANDONED_AFTER_MS`] is `abandoned`.
pub fn derive_status(
    stored: &str,
    oldest_open_turn_ms: Option<i64>,
    last_activity_ms: i64,
    now: i64,
) -> SessionStatus {
    if stored == "completed" {
        return SessionStatus::Completed;
    }
    if let Some(started) = oldest_open_turn_ms {
        if now - started > INTERRUPTED_AFTER_MS {
            return SessionStatus::Interrupted;
        }
        return SessionStatus::Active;
    }
    if now - last_activity_ms > ABANDONED_AFTER_MS {
        return SessionStatus::Abandoned;
    }
    SessionStatus::Active
}

/// A registered session with its turn totals.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SessionRecord {
    pub session_id: String,
    pub project_id: String,
    /// What a reader sees (derived).
    pub status: SessionStatus,
    /// What is stored: `active` or `completed`.
    pub stored_status: String,
    /// Where the session was first registered: `cli`, `mcp`, `api`, `hook` or `recovered`.
    pub source: String,
    pub agent: Option<String>,
    /// The chat id of the agent that owns this session (its own id, not ax's).
    pub external_chat_id: Option<String>,
    /// Given title, or the start of the first prompt.
    pub title: Option<String>,
    pub spec_id: Option<String>,
    pub plan_id: Option<String>,
    pub parent_session_id: Option<String>,
    /// `registered` when ax wrote the row as it happened, `recovered` when repair did.
    pub origin: String,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub completed_at_ms: Option<i64>,
    /// Turn rows, counted, never estimated.
    pub turn_count: i64,
    pub open_turns: i64,
    pub failed_turns: i64,
    pub last_turn_at_ms: Option<i64>,
}

impl SessionRecord {
    /// Newest moment anything happened in the session.
    pub fn last_activity_ms(&self) -> i64 {
        self.updated_at_ms.max(self.last_turn_at_ms.unwrap_or(0))
    }
}

/// One turn of a session.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TurnRecord {
    pub session_id: String,
    pub turn_id: String,
    /// 1 for the first turn of the session.
    pub seq: i64,
    /// `open`, `finished` or `failed`.
    pub state: String,
    pub prompt_summary: String,
    pub agent_turn_id: Option<String>,
    pub memory_id: Option<String>,
    pub source: String,
    pub origin: String,
    pub started_at_ms: i64,
    pub ended_at_ms: Option<i64>,
}

/// What registering a session records. Missing fields keep what is stored.
#[derive(Debug, Clone, Default)]
pub struct RegisterSession {
    pub session_id: String,
    pub source: String,
    pub agent: Option<String>,
    pub external_chat_id: Option<String>,
    pub title: Option<String>,
    pub parent_session_id: Option<String>,
    /// A completed session becomes active again (new work arrived in it).
    pub reactivate: bool,
    /// When the session began; defaults to now. Recovery passes the original time.
    pub at_ms: Option<i64>,
    /// `registered` (default) or `recovered`.
    pub origin: Option<String>,
}

/// Filter for [`list_sessions`]. Every field is optional.
#[derive(Debug, Clone, Default)]
pub struct SessionFilter {
    pub status: Option<SessionStatus>,
    pub agent: Option<String>,
    pub source: Option<String>,
    pub spec_id: Option<String>,
    pub plan_id: Option<String>,
    /// Sessions with activity at or after this time (Unix ms).
    pub since_ms: Option<i64>,
    /// Sessions created at or before this time (Unix ms).
    pub until_ms: Option<i64>,
}

/// A session id usable as a registry key: non-empty, short, no control characters
/// and no path separators (the same id names a folder under `.ax/cli-turns`).
pub fn checked_session_id(raw: &str) -> Result<&str, String> {
    let id = raw.trim();
    if id.is_empty() {
        return Err("session id is empty".into());
    }
    if id.len() > 200
        || id.chars().any(|c| c.is_control() || c == '/' || c == '\\')
        || id == "."
        || id == ".."
    {
        return Err(format!("not a usable session id: {raw}"));
    }
    Ok(id)
}

/// A request as the turn registry keeps it.
pub(crate) fn summary_line(prompt: &str) -> String {
    clean_summary(prompt)
}

/// A request's readable line: its human text without envelopes, cut at a word;
/// a message with no words of its own is named by its envelope ("Task update").
pub fn clean_summary(prompt: &str) -> String {
    let redacted = crate::redact::redact_text(prompt);
    crate::envelope::clean_title(&redacted, SUMMARY_MAX_CHARS).unwrap_or_else(|| {
        crate::envelope::unwrap(&redacted)
            .kind
            .map(|k| format!("{} message", k.label()))
            .unwrap_or_default()
    })
}

fn clip_line(text: &str, max: usize) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let collapsed: String = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= max {
        collapsed
    } else {
        let mut out: String = collapsed.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

/// A provisional session title from a prompt: its first non-empty line, redacted and clipped.
pub fn provisional_title(prompt: &str) -> Option<String> {
    // A request a project or coordinator wrapped is titled by what the person asked;
    // a message with no words of its own (a notification, a bare link) is no title.
    crate::envelope::clean_title(&crate::redact::redact_text(prompt), TITLE_MAX_CHARS)
}

/// Tags whose content is what the person typed: kept, the tags dropped.
const SPOKEN_TAGS: &[&str] = &["command-args", "user-prompt", "user_query", "user-message"];

/// What the person wrote, without what a client wraps around it: blocks such as
/// `<skill-context>`, `<system-reminder>`, `<command-message>` or `<ide_selection>`
/// (any tag with a `-` or `_` in its name) are left out, and a line that only
/// names a slash command is skipped. Ordinary HTML-like text stays.
pub fn spoken_text(prompt: &str) -> String {
    let mut out = String::with_capacity(prompt.len());
    let mut rest = prompt;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let name: String = after
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        let wrapper = !name.is_empty() && name.contains(['-', '_']);
        let Some(open_end) = after.find('>').filter(|_| wrapper) else {
            out.push('<');
            rest = after;
            continue;
        };
        let body_start = start + 1 + open_end + 1;
        let close = format!("</{name}>");
        let (inner, next) = match rest[body_start..].find(&close) {
            Some(at) => (
                &rest[body_start..body_start + at],
                body_start + at + close.len(),
            ),
            // An unclosed wrapper runs to the end of the prompt.
            None => (&rest[body_start..], rest.len()),
        };
        if SPOKEN_TAGS.contains(&name.as_str()) {
            out.push_str(inner);
        }
        out.push('\n');
        rest = &rest[next..];
    }
    out.push_str(rest);
    let kept: Vec<&str> = out
        .lines()
        .map(str::trim)
        .filter(|line| {
            !line.is_empty()
                && !(line.starts_with('/') && !line.contains(' ') && line.len() < 40)
                && !line.starts_with("Caveat:")
        })
        .collect();
    if kept.is_empty() {
        String::new()
    } else {
        kept.join("\n")
    }
}

fn non_empty(value: Option<String>) -> Option<String> {
    value
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

// ---------------------------------------------------------------- writes

/// Register a session (or touch a registered one). Idempotent: the first source,
/// agent, chat id, title and parent are kept; `created_at` keeps the earliest time
/// and `updated_at` the latest.
pub async fn register_session(
    root: &Path,
    input: RegisterSession,
) -> Result<SessionRecord, String> {
    let pool = crate::project_store::open_project_pool(root)
        .await
        .map_err(|e| e.to_string())?;
    // Recording is off: a session that exists is read, not touched or reopened.
    if crate::recording::no_record() {
        if let Some(found) =
            get_session_with(&pool, &project_scope(root), input.session_id.trim()).await?
        {
            return Ok(found);
        }
    }
    register_session_with(&pool, &project_scope(root), input).await
}

pub(crate) async fn register_session_with(
    pool: &SqlitePool,
    project: &str,
    input: RegisterSession,
) -> Result<SessionRecord, String> {
    let id = checked_session_id(&input.session_id)?.to_string();
    if is_deleted_with(pool, project, &id).await? {
        return Err(deleted_message(&id));
    }
    let at = input.at_ms.unwrap_or_else(now_ms);
    let touched = now_ms().max(at);
    let source = non_empty(Some(input.source)).unwrap_or_else(|| "cli".into());
    let origin = non_empty(input.origin).unwrap_or_else(|| "registered".into());
    let title = non_empty(input.title).map(|t| clip_line(&t, TITLE_MAX_CHARS));
    sqlx::query(
        "INSERT INTO ax_session (project_id, session_id, status, source, agent, external_chat_id,
                                 title, parent_session_id, origin, created_at_ms, updated_at_ms)
         VALUES (?1, ?2, 'active', ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT(project_id, session_id) DO UPDATE SET
           agent = COALESCE(ax_session.agent, excluded.agent),
           external_chat_id = COALESCE(ax_session.external_chat_id, excluded.external_chat_id),
           title = COALESCE(ax_session.title, excluded.title),
           parent_session_id = COALESCE(ax_session.parent_session_id, excluded.parent_session_id),
           created_at_ms = MIN(ax_session.created_at_ms, excluded.created_at_ms),
           updated_at_ms = MAX(ax_session.updated_at_ms, excluded.updated_at_ms)",
    )
    .bind(project)
    .bind(&id)
    .bind(&source)
    .bind(non_empty(input.agent))
    .bind(non_empty(input.external_chat_id))
    .bind(title)
    .bind(non_empty(input.parent_session_id))
    .bind(&origin)
    .bind(at)
    .bind(if origin == "recovered" { at } else { touched })
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    if input.reactivate {
        sqlx::query(
            "UPDATE ax_session SET status = 'active', completed_at_ms = NULL
             WHERE project_id = ?1 AND session_id = ?2 AND status <> 'active'",
        )
        .bind(project)
        .bind(&id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    }
    get_session_with(pool, project, &id)
        .await?
        .ok_or_else(|| format!("session {id} was not registered"))
}

/// Mark a session completed. Notes, turns and memories stay. Returns the session and
/// whether this call changed it (ending an ended session changes nothing).
pub async fn end_session(root: &Path, session_id: &str) -> Result<(SessionRecord, bool), String> {
    let pool = crate::project_store::open_project_pool(root)
        .await
        .map_err(|e| e.to_string())?;
    end_session_with(&pool, &project_scope(root), session_id).await
}

pub(crate) async fn end_session_with(
    pool: &SqlitePool,
    project: &str,
    session_id: &str,
) -> Result<(SessionRecord, bool), String> {
    let id = checked_session_id(session_id)?;
    // A session ended before it was ever registered is registered now, then ended.
    register_session_with(
        pool,
        project,
        RegisterSession {
            session_id: id.into(),
            source: "cli".into(),
            ..RegisterSession::default()
        },
    )
    .await?;
    let now = now_ms();
    let changed = sqlx::query(
        "UPDATE ax_session SET status = 'completed', completed_at_ms = ?3, updated_at_ms = MAX(updated_at_ms, ?3)
         WHERE project_id = ?1 AND session_id = ?2 AND status <> 'completed'",
    )
    .bind(project)
    .bind(id)
    .bind(now)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?
    .rows_affected()
        > 0;
    let record = get_session_with(pool, project, id)
        .await?
        .ok_or_else(|| format!("session {id} was not registered"))?;
    Ok((record, changed))
}

/// Make a completed (or interrupted) session active again. Idempotent.
/// The recorded turn a session is resumed at, as JSON: `turnId`, `seq`, `state`,
/// `memoryId`, whether it is the session's last turn, and the turn count. An
/// error when the session has no such turn, so a resume never starts from a
/// checkpoint that was not recorded. Nothing is written.
pub async fn checkpoint(
    root: &Path,
    session_id: &str,
    turn_id: &str,
) -> Result<serde_json::Value, String> {
    let turns = session_turn_records(root, session_id).await?;
    let Some(at) = turns.iter().position(|turn| turn.turn_id == turn_id) else {
        return Err(format!(
            "turn {turn_id} is not a recorded turn of session {session_id}"
        ));
    };
    let turn = &turns[at];
    Ok(serde_json::json!({
        "turnId": turn.turn_id,
        "seq": turn.seq,
        "state": turn.state,
        "memoryId": turn.memory_id,
        "last": at + 1 == turns.len(),
        "turnCount": turns.len(),
    }))
}

pub async fn resume_session(
    root: &Path,
    session_id: &str,
) -> Result<(SessionRecord, bool), String> {
    let pool = crate::project_store::open_project_pool(root)
        .await
        .map_err(|e| e.to_string())?;
    resume_session_with(&pool, &project_scope(root), session_id).await
}

pub(crate) async fn resume_session_with(
    pool: &SqlitePool,
    project: &str,
    session_id: &str,
) -> Result<(SessionRecord, bool), String> {
    let id = checked_session_id(session_id)?;
    let before = get_session_with(pool, project, id).await?;
    let was_active = before
        .as_ref()
        .is_some_and(|s| s.status == SessionStatus::Active);
    register_session_with(
        pool,
        project,
        RegisterSession {
            session_id: id.into(),
            source: "cli".into(),
            reactivate: true,
            ..RegisterSession::default()
        },
    )
    .await?;
    let record = get_session_with(pool, project, id)
        .await?
        .ok_or_else(|| format!("session {id} was not registered"))?;
    Ok((record, !was_active))
}

/// Link a session to a spec and/or plan (the newest link wins).
pub async fn link_session_spec(
    root: &Path,
    session_id: &str,
    spec_id: Option<&str>,
    plan_id: Option<&str>,
) -> Result<(), String> {
    let pool = crate::project_store::open_project_pool(root)
        .await
        .map_err(|e| e.to_string())?;
    let project = project_scope(root);
    let id = checked_session_id(session_id)?;
    register_session_with(
        &pool,
        &project,
        RegisterSession {
            session_id: id.into(),
            source: "cli".into(),
            ..RegisterSession::default()
        },
    )
    .await?;
    sqlx::query(
        "UPDATE ax_session SET spec_id = COALESCE(?3, spec_id), plan_id = COALESCE(?4, plan_id),
                               updated_at_ms = MAX(updated_at_ms, ?5)
         WHERE project_id = ?1 AND session_id = ?2",
    )
    .bind(&project)
    .bind(id)
    .bind(spec_id.filter(|s| !s.trim().is_empty()))
    .bind(plan_id.filter(|s| !s.trim().is_empty()))
    .bind(now_ms())
    .execute(&pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// What recording a turn start needs.
#[derive(Debug, Clone, Default)]
pub struct TurnStart {
    pub session_id: String,
    pub turn_id: String,
    pub prompt: String,
    pub agent: Option<String>,
    pub agent_turn_id: Option<String>,
    pub source: String,
    pub started_at_ms: i64,
    /// `registered` (default) or `recovered`.
    pub origin: Option<String>,
    /// The folder the agent ran in (a worktree, a subfolder, or a folder that is
    /// no project at all), when it differs from the project.
    pub source_dir: Option<String>,
}

/// Record that a turn began: registers the session (a completed session becomes
/// active again), gives it a title from the first prompt, and adds the turn with the
/// next sequence number. A retry with the same turn id adds nothing.
pub async fn record_turn_start(root: &Path, start: TurnStart) -> Result<TurnRecord, String> {
    let pool = crate::project_store::open_project_pool(root)
        .await
        .map_err(|e| e.to_string())?;
    record_turn_start_with(&pool, &project_scope(root), start).await
}

pub(crate) async fn record_turn_start_with(
    pool: &SqlitePool,
    project: &str,
    start: TurnStart,
) -> Result<TurnRecord, String> {
    let session = checked_session_id(&start.session_id)?.to_string();
    let turn = checked_session_id(&start.turn_id)?.to_string();
    let origin = non_empty(start.origin).unwrap_or_else(|| "registered".into());
    let recovered = origin == "recovered";
    register_session_with(
        pool,
        project,
        RegisterSession {
            session_id: session.clone(),
            source: start.source.clone(),
            agent: start.agent.clone(),
            title: provisional_title(&start.prompt),
            // Recovery never changes the lifecycle of a session.
            reactivate: !recovered,
            at_ms: Some(start.started_at_ms),
            origin: Some(origin.clone()),
            ..RegisterSession::default()
        },
    )
    .await?;
    // The sequence number is read and written inside one IMMEDIATE transaction, which
    // takes SQLite's write lock first: two turns beginning at once get different
    // numbers, and neither fails on a stale WAL snapshot.
    let mut conn = pool.acquire().await.map_err(|e| e.to_string())?;
    sqlx::query("BEGIN IMMEDIATE")
        .execute(&mut *conn)
        .await
        .map_err(|e| e.to_string())?;
    let inserted = sqlx::query(
        "INSERT OR IGNORE INTO ax_session_turn
           (project_id, session_id, turn_id, seq, state, prompt_summary, agent_turn_id,
            source, origin, started_at_ms, updated_at_ms, source_dir)
         SELECT ?1, ?2, ?3, COALESCE(MAX(seq), 0) + 1, 'open', ?4, ?5, ?6, ?7, ?8, ?9, ?10
         FROM ax_session_turn WHERE project_id = ?1 AND session_id = ?2",
    )
    .bind(project)
    .bind(&session)
    .bind(&turn)
    .bind(clean_summary(&start.prompt))
    .bind(non_empty(start.agent_turn_id))
    .bind(non_empty(Some(start.source)).unwrap_or_else(|| "cli".into()))
    .bind(&origin)
    .bind(start.started_at_ms)
    .bind(if recovered {
        start.started_at_ms
    } else {
        now_ms()
    })
    .bind(non_empty(start.source_dir))
    .execute(&mut *conn)
    .await;
    let finish = if inserted.is_ok() {
        "COMMIT"
    } else {
        "ROLLBACK"
    };
    let closed = sqlx::query(finish).execute(&mut *conn).await;
    inserted.map_err(|e| e.to_string())?;
    closed.map_err(|e| e.to_string())?;
    drop(conn);
    turn_with(pool, project, &session, &turn)
        .await?
        .ok_or_else(|| format!("turn {turn} was not recorded"))
}

/// Record that a turn finished or failed, with its memory id. Idempotent; a finished
/// turn is not turned back into a failed one, and the session's `updated_at` moves.
pub async fn record_turn_end(
    root: &Path,
    session_id: &str,
    turn_id: &str,
    state: &str,
    memory_id: Option<&str>,
    ended_at_ms: i64,
) -> Result<Option<TurnRecord>, String> {
    let pool = crate::project_store::open_project_pool(root)
        .await
        .map_err(|e| e.to_string())?;
    record_turn_end_with(
        &pool,
        &project_scope(root),
        session_id,
        turn_id,
        state,
        memory_id,
        ended_at_ms,
    )
    .await
}

pub(crate) async fn record_turn_end_with(
    pool: &SqlitePool,
    project: &str,
    session_id: &str,
    turn_id: &str,
    state: &str,
    memory_id: Option<&str>,
    ended_at_ms: i64,
) -> Result<Option<TurnRecord>, String> {
    let session = checked_session_id(session_id)?;
    let turn = checked_session_id(turn_id)?;
    if !matches!(state, "finished" | "failed") {
        return Err(format!(
            "turn end state must be finished or failed, not {state}"
        ));
    }
    sqlx::query(
        "UPDATE ax_session_turn
         SET state = CASE WHEN state = 'finished' THEN 'finished' ELSE ?4 END,
             memory_id = COALESCE(memory_id, ?5),
             ended_at_ms = COALESCE(ended_at_ms, ?6),
             updated_at_ms = MAX(updated_at_ms, ?6)
         WHERE project_id = ?1 AND session_id = ?2 AND turn_id = ?3",
    )
    .bind(project)
    .bind(session)
    .bind(turn)
    .bind(state)
    .bind(memory_id.filter(|m| !m.is_empty()))
    .bind(ended_at_ms)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    sqlx::query(
        "UPDATE ax_session SET updated_at_ms = MAX(updated_at_ms, ?3)
         WHERE project_id = ?1 AND session_id = ?2",
    )
    .bind(project)
    .bind(session)
    .bind(ended_at_ms)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    turn_with(pool, project, session, turn).await
}

// ---------------------------------------------------------------- reads

const SESSION_SELECT: &str = "SELECT s.project_id, s.session_id, s.status, s.source, s.agent,
       s.external_chat_id, s.title, s.spec_id, s.plan_id, s.parent_session_id, s.origin,
       s.created_at_ms, s.updated_at_ms, s.completed_at_ms,
       (SELECT COUNT(*) FROM ax_session_turn t WHERE t.project_id = s.project_id AND t.session_id = s.session_id) AS turn_count,
       (SELECT COUNT(*) FROM ax_session_turn t WHERE t.project_id = s.project_id AND t.session_id = s.session_id AND t.state = 'open') AS open_turns,
       (SELECT COUNT(*) FROM ax_session_turn t WHERE t.project_id = s.project_id AND t.session_id = s.session_id AND t.state = 'failed') AS failed_turns,
       (SELECT MIN(t.started_at_ms) FROM ax_session_turn t WHERE t.project_id = s.project_id AND t.session_id = s.session_id AND t.state = 'open') AS oldest_open,
       (SELECT MAX(MAX(t.started_at_ms, COALESCE(t.ended_at_ms, 0))) FROM ax_session_turn t WHERE t.project_id = s.project_id AND t.session_id = s.session_id) AS last_turn
     FROM ax_session s";

fn session_from_row(row: &sqlx::sqlite::SqliteRow, now: i64) -> Result<SessionRecord, String> {
    let get_err = |e: sqlx::Error| e.to_string();
    let stored: String = row.try_get("status").map_err(get_err)?;
    let updated: i64 = row.try_get("updated_at_ms").map_err(get_err)?;
    let oldest_open: Option<i64> = row.try_get("oldest_open").map_err(get_err)?;
    let last_turn: Option<i64> = row.try_get("last_turn").map_err(get_err)?;
    let last_activity = updated.max(last_turn.unwrap_or(0));
    Ok(SessionRecord {
        project_id: row.try_get("project_id").map_err(get_err)?,
        session_id: row.try_get("session_id").map_err(get_err)?,
        status: derive_status(&stored, oldest_open, last_activity, now),
        stored_status: stored,
        source: row.try_get("source").map_err(get_err)?,
        agent: row.try_get("agent").map_err(get_err)?,
        external_chat_id: row.try_get("external_chat_id").map_err(get_err)?,
        title: row.try_get("title").map_err(get_err)?,
        spec_id: row.try_get("spec_id").map_err(get_err)?,
        plan_id: row.try_get("plan_id").map_err(get_err)?,
        parent_session_id: row.try_get("parent_session_id").map_err(get_err)?,
        origin: row.try_get("origin").map_err(get_err)?,
        created_at_ms: row.try_get("created_at_ms").map_err(get_err)?,
        updated_at_ms: updated,
        completed_at_ms: row.try_get("completed_at_ms").map_err(get_err)?,
        turn_count: row.try_get("turn_count").map_err(get_err)?,
        open_turns: row.try_get("open_turns").map_err(get_err)?,
        failed_turns: row.try_get("failed_turns").map_err(get_err)?,
        last_turn_at_ms: last_turn.filter(|t| *t > 0),
    })
}

/// One registered session of this project.
pub async fn get_session(root: &Path, session_id: &str) -> Result<Option<SessionRecord>, String> {
    let pool = crate::project_store::open_project_pool(root)
        .await
        .map_err(|e| e.to_string())?;
    get_session_with(&pool, &project_scope(root), session_id).await
}

pub(crate) async fn get_session_with(
    pool: &SqlitePool,
    project: &str,
    session_id: &str,
) -> Result<Option<SessionRecord>, String> {
    let id = checked_session_id(session_id)?;
    let sql = format!("{SESSION_SELECT} WHERE s.project_id = ?1 AND s.session_id = ?2");
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(project)
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;
    row.map(|r| session_from_row(&r, now_ms())).transpose()
}

/// Registered sessions of this project that match `filter`, newest activity first.
/// Returns every match; callers page the result.
pub async fn list_sessions(
    root: &Path,
    filter: &SessionFilter,
) -> Result<Vec<SessionRecord>, String> {
    let pool = crate::project_store::open_project_pool(root)
        .await
        .map_err(|e| e.to_string())?;
    list_sessions_with(&pool, &project_scope(root), filter).await
}

pub(crate) async fn list_sessions_with(
    pool: &SqlitePool,
    project: &str,
    filter: &SessionFilter,
) -> Result<Vec<SessionRecord>, String> {
    let sql = format!("{SESSION_SELECT} WHERE s.project_id = ?1");
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(project)
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())?;
    let now = now_ms();
    let mut out = Vec::with_capacity(rows.len());
    for row in &rows {
        let record = session_from_row(row, now)?;
        if matches_filter(&record, filter) {
            out.push(record);
        }
    }
    out.sort_by(|a, b| {
        b.last_activity_ms()
            .cmp(&a.last_activity_ms())
            .then_with(|| b.session_id.cmp(&a.session_id))
    });
    Ok(out)
}

fn eq_ci(a: &Option<String>, b: &str) -> bool {
    a.as_deref()
        .is_some_and(|v| v.eq_ignore_ascii_case(b.trim()))
}

/// Whether a session passes `filter`. Public so callers that merge other sources
/// filter them the same way.
pub fn matches_filter(record: &SessionRecord, filter: &SessionFilter) -> bool {
    if filter.status.is_some_and(|s| s != record.status) {
        return false;
    }
    if let Some(agent) = &filter.agent {
        if !eq_ci(&record.agent, agent) {
            return false;
        }
    }
    if let Some(source) = &filter.source {
        if !record.source.eq_ignore_ascii_case(source.trim()) {
            return false;
        }
    }
    if let Some(spec) = &filter.spec_id {
        if !eq_ci(&record.spec_id, spec) {
            return false;
        }
    }
    if let Some(plan) = &filter.plan_id {
        if !eq_ci(&record.plan_id, plan) {
            return false;
        }
    }
    if filter
        .since_ms
        .is_some_and(|since| record.last_activity_ms() < since)
    {
        return false;
    }
    if filter
        .until_ms
        .is_some_and(|until| record.created_at_ms > until)
    {
        return false;
    }
    true
}

fn turn_from_row(row: &sqlx::sqlite::SqliteRow) -> Result<TurnRecord, String> {
    let get_err = |e: sqlx::Error| e.to_string();
    Ok(TurnRecord {
        session_id: row.try_get("session_id").map_err(get_err)?,
        turn_id: row.try_get("turn_id").map_err(get_err)?,
        seq: row.try_get("seq").map_err(get_err)?,
        state: row.try_get("state").map_err(get_err)?,
        prompt_summary: row.try_get("prompt_summary").map_err(get_err)?,
        agent_turn_id: row.try_get("agent_turn_id").map_err(get_err)?,
        memory_id: row.try_get("memory_id").map_err(get_err)?,
        source: row.try_get("source").map_err(get_err)?,
        origin: row.try_get("origin").map_err(get_err)?,
        started_at_ms: row.try_get("started_at_ms").map_err(get_err)?,
        ended_at_ms: row.try_get("ended_at_ms").map_err(get_err)?,
    })
}

const TURN_SELECT: &str = "SELECT session_id, turn_id, seq, state, prompt_summary, agent_turn_id,
       memory_id, source, origin, started_at_ms, ended_at_ms FROM ax_session_turn";

pub(crate) async fn turn_with(
    pool: &SqlitePool,
    project: &str,
    session_id: &str,
    turn_id: &str,
) -> Result<Option<TurnRecord>, String> {
    let sql = format!("{TURN_SELECT} WHERE project_id = ?1 AND session_id = ?2 AND turn_id = ?3");
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(project)
        .bind(session_id)
        .bind(turn_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
        .map(|r| turn_from_row(&r))
        .transpose()
}

/// Turns of a session, in order (first turn first).
pub async fn session_turn_records(
    root: &Path,
    session_id: &str,
) -> Result<Vec<TurnRecord>, String> {
    let pool = crate::project_store::open_project_pool(root)
        .await
        .map_err(|e| e.to_string())?;
    session_turns_with(&pool, &project_scope(root), session_id).await
}

pub(crate) async fn session_turns_with(
    pool: &SqlitePool,
    project: &str,
    session_id: &str,
) -> Result<Vec<TurnRecord>, String> {
    let id = checked_session_id(session_id)?;
    let sql = format!(
        "{TURN_SELECT} WHERE project_id = ?1 AND session_id = ?2 ORDER BY seq, started_at_ms, turn_id"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(project)
        .bind(id)
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())?;
    rows.iter().map(turn_from_row).collect()
}

/// Gives each recalled match without a `sessionId` the session and turn the
/// registry records for its memory. A memory written before sessions were
/// stored on the memory itself, or in a session registered later by repair,
/// is found this way. A match that already names its session is left alone.
pub async fn fill_origins(root: &Path, matches: &mut [serde_json::Value]) {
    let missing: Vec<String> = matches
        .iter()
        .filter(|m| m.get("sessionId").is_none())
        .filter_map(|m| m.get("id").and_then(|id| id.as_str()).map(str::to_owned))
        .collect();
    if missing.is_empty() {
        return;
    }
    let Ok(pool) = crate::project_store::open_project_pool(root).await else {
        return;
    };
    let Ok(rows) = sqlx::query(
        "SELECT memory_id, session_id, turn_id FROM ax_session_turn
         WHERE project_id = ?1 AND memory_id IN (SELECT value FROM json_each(?2))
         ORDER BY started_at_ms DESC",
    )
    .bind(project_scope(root))
    .bind(serde_json::to_string(&missing).unwrap_or_else(|_| "[]".into()))
    .fetch_all(&pool)
    .await
    else {
        return;
    };
    for row in rows {
        let (Ok(memory), Ok(session), Ok(turn)) = (
            row.try_get::<String, _>("memory_id"),
            row.try_get::<String, _>("session_id"),
            row.try_get::<String, _>("turn_id"),
        ) else {
            continue;
        };
        for entry in matches.iter_mut() {
            let Some(map) = entry.as_object_mut() else {
                continue;
            };
            if map.get("id").and_then(|id| id.as_str()) == Some(memory.as_str()) {
                map.insert("sessionId".into(), serde_json::json!(session));
                map.entry("turnId").or_insert(serde_json::json!(turn));
            }
        }
    }
}

/// The first real ask of each session, from its recorded turns: the first turn whose
/// stored prompt holds words of its own once envelopes are taken off, and whether
/// that is the session's very first turn. A session whose turns kept only an
/// envelope's first line (`<relay …>`) gets none here.
pub async fn first_asks(
    root: &Path,
    session_ids: &[String],
) -> Result<std::collections::HashMap<String, (bool, String)>, String> {
    let mut out = std::collections::HashMap::new();
    if session_ids.is_empty() {
        return Ok(out);
    }
    let pool = open_pool().await.map_err(|e| e.to_string())?;
    let rows = sqlx::query(
        "SELECT session_id, prompt_summary FROM ax_session_turn
         WHERE project_id = ?1 AND session_id IN (SELECT value FROM json_each(?2))
         ORDER BY session_id, seq, started_at_ms, turn_id",
    )
    .bind(project_scope(root))
    .bind(serde_json::to_string(session_ids).unwrap_or_else(|_| "[]".into()))
    .fetch_all(&pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut seen = std::collections::HashSet::new();
    for row in rows {
        let (Ok(session), Ok(prompt)) = (
            row.try_get::<String, _>("session_id"),
            row.try_get::<String, _>("prompt_summary"),
        ) else {
            continue;
        };
        let first = seen.insert(session.clone());
        if out.contains_key(&session) {
            continue;
        }
        if let Some(title) = crate::envelope::clean_title(&prompt, TITLE_MAX_CHARS) {
            out.insert(session, (first, title));
        }
    }
    Ok(out)
}

/// JSON shape shared by CLI `--json`, MCP `structuredContent` and ax-admin.
pub fn session_json(record: &SessionRecord) -> serde_json::Value {
    serde_json::to_value(record).unwrap_or(serde_json::Value::Null)
}

/// When this project's last turn started (any source), if it has one.
pub async fn last_turn_started(root: &Path) -> Option<i64> {
    let pool = crate::project_store::open_project_pool(root).await.ok()?;
    let project = project_scope(root);
    sqlx::query_scalar::<_, Option<i64>>(
        "SELECT MAX(started_at_ms) FROM ax_session_turn WHERE project_id = ? AND source != 'import'",
    )
    .bind(project)
    .fetch_one(&pool)
    .await
    .ok()
    .flatten()
}

/// Removes a session and its turns from this project's registry. The call
/// log and memories it wrote stay, and the session is marked as deleted
/// (`ax_session_deleted`) so those leftovers no longer list it: registering,
/// importing, listing and `ax sessions doctor` skip the id until `ax sessions
/// undelete`. Returns whether a registered session was removed; an id that only
/// lives in older stores is still marked, so it drops out of the list too.
pub async fn delete_session(root: &Path, session_id: &str) -> Result<bool, String> {
    remove_session(root, session_id, true).await
}

/// Remove a session's registry row and turns without a tombstone, so the same
/// id may be registered again (a test session whose id is reused).
pub async fn remove_session_rows(root: &Path, session_id: &str) -> Result<bool, String> {
    remove_session(root, session_id, false).await
}

async fn remove_session(root: &Path, session_id: &str, tombstone: bool) -> Result<bool, String> {
    let id = checked_session_id(session_id)?;
    let pool = crate::project_store::open_project_pool(root)
        .await
        .map_err(|e| e.to_string())?;
    let project = project_scope(root);
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM ax_session_turn WHERE project_id = ? AND session_id = ?")
        .bind(&project)
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    let removed = sqlx::query("DELETE FROM ax_session WHERE project_id = ? AND session_id = ?")
        .bind(&project)
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?
        .rows_affected();
    if tombstone {
        sqlx::query(
            "INSERT INTO ax_session_deleted (project_id, session_id, deleted_at_ms) VALUES (?1, ?2, ?3)
             ON CONFLICT(project_id, session_id) DO UPDATE SET deleted_at_ms = excluded.deleted_at_ms",
        )
        .bind(&project)
        .bind(id)
        .bind(now_ms())
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    }
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(removed > 0)
}

/// Remove the tombstone of a deleted session, so it can be registered,
/// imported and repaired again. Turns removed by the delete do not come back by
/// themselves; `ax sessions repair` recovers what older stores still hold.
/// Returns whether the session was deleted.
pub async fn undelete_session(root: &Path, session_id: &str) -> Result<bool, String> {
    let id = checked_session_id(session_id)?;
    let pool = crate::project_store::open_project_pool(root)
        .await
        .map_err(|e| e.to_string())?;
    let removed =
        sqlx::query("DELETE FROM ax_session_deleted WHERE project_id = ?1 AND session_id = ?2")
            .bind(project_scope(root))
            .bind(id)
            .execute(&pool)
            .await
            .map_err(|e| e.to_string())?
            .rows_affected();
    Ok(removed > 0)
}

/// Whether `session_id` was deleted on purpose in this project.
pub async fn is_session_deleted(root: &Path, session_id: &str) -> Result<bool, String> {
    let pool = crate::project_store::open_project_pool(root)
        .await
        .map_err(|e| e.to_string())?;
    is_deleted_with(&pool, &project_scope(root), session_id).await
}

/// The sessions removed with `ax sessions delete` and not registered since.
/// What the call log, the activity log or memories still hold of them does not
/// make them sessions again.
pub async fn deleted_sessions(root: &Path) -> std::collections::HashSet<String> {
    let Ok(pool) = crate::project_store::open_project_pool(root).await else {
        return Default::default();
    };
    sqlx::query_scalar::<_, String>(
        "SELECT session_id FROM ax_session_deleted WHERE project_id = ?1",
    )
    .bind(project_scope(root))
    .fetch_all(&pool)
    .await
    .unwrap_or_default()
    .into_iter()
    .collect()
}

pub(crate) async fn is_deleted_with(
    pool: &SqlitePool,
    project: &str,
    session_id: &str,
) -> Result<bool, String> {
    let found: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM ax_session_deleted WHERE project_id = ?1 AND session_id = ?2",
    )
    .bind(project)
    .bind(session_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(found.is_some())
}

pub(crate) fn deleted_message(id: &str) -> String {
    format!("session {id} was deleted; ax sessions undelete {id} restores it")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::UsageDbEnv;

    async fn pool() -> (UsageDbEnv, SqlitePool) {
        let env = UsageDbEnv::new().await;
        let pool = open_pool().await.unwrap();
        (env, pool)
    }

    fn reg(id: &str) -> RegisterSession {
        RegisterSession {
            session_id: id.into(),
            source: "cli".into(),
            ..RegisterSession::default()
        }
    }

    fn start(session: &str, turn: &str, prompt: &str, at: i64) -> TurnStart {
        TurnStart {
            source_dir: None,
            session_id: session.into(),
            turn_id: turn.into(),
            prompt: prompt.into(),
            source: "cli".into(),
            started_at_ms: at,
            ..TurnStart::default()
        }
    }

    #[tokio::test]
    async fn a_session_without_objective_or_turns_is_listed_and_found() {
        let (_env, pool) = pool().await;
        let record = register_session_with(&pool, "/p", reg("axs_1"))
            .await
            .unwrap();
        assert_eq!(record.status, SessionStatus::Active);
        assert_eq!(record.turn_count, 0);
        assert!(record.title.is_none());
        let listed = list_sessions_with(&pool, "/p", &SessionFilter::default())
            .await
            .unwrap();
        assert_eq!(listed.len(), 1);
        assert!(get_session_with(&pool, "/p", "axs_1")
            .await
            .unwrap()
            .is_some());
    }

    #[tokio::test]
    async fn registering_twice_keeps_one_row_and_the_first_source() {
        let (_env, pool) = pool().await;
        register_session_with(&pool, "/p", reg("axs_1"))
            .await
            .unwrap();
        let mut again = reg("axs_1");
        again.source = "mcp".into();
        again.agent = Some("claude".into());
        let record = register_session_with(&pool, "/p", again).await.unwrap();
        assert_eq!(record.source, "cli");
        assert_eq!(record.agent.as_deref(), Some("claude"));
        let listed = list_sessions_with(&pool, "/p", &SessionFilter::default())
            .await
            .unwrap();
        assert_eq!(listed.len(), 1);
    }

    #[tokio::test]
    async fn ending_keeps_the_session_and_its_turns_and_is_idempotent() {
        let (_env, pool) = pool().await;
        register_session_with(&pool, "/p", reg("axs_1"))
            .await
            .unwrap();
        record_turn_start_with(&pool, "/p", start("axs_1", "t1", "fix the bug", now_ms()))
            .await
            .unwrap();
        record_turn_end_with(
            &pool,
            "/p",
            "axs_1",
            "t1",
            "finished",
            Some("turn-1"),
            now_ms(),
        )
        .await
        .unwrap();
        let (ended, changed) = end_session_with(&pool, "/p", "axs_1").await.unwrap();
        assert!(changed);
        assert_eq!(ended.status, SessionStatus::Completed);
        assert!(ended.completed_at_ms.is_some());
        assert_eq!(ended.turn_count, 1);
        let (_, again) = end_session_with(&pool, "/p", "axs_1").await.unwrap();
        assert!(!again, "ending twice changes nothing");
        let turns = session_turns_with(&pool, "/p", "axs_1").await.unwrap();
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0].memory_id.as_deref(), Some("turn-1"));
        let completed = list_sessions_with(
            &pool,
            "/p",
            &SessionFilter {
                status: Some(SessionStatus::Completed),
                ..SessionFilter::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(completed.len(), 1);
    }

    #[tokio::test]
    async fn a_new_turn_reactivates_and_resume_is_idempotent() {
        let (_env, pool) = pool().await;
        register_session_with(&pool, "/p", reg("axs_1"))
            .await
            .unwrap();
        end_session_with(&pool, "/p", "axs_1").await.unwrap();
        let (resumed, changed) = resume_session_with(&pool, "/p", "axs_1").await.unwrap();
        assert!(changed);
        assert_eq!(resumed.status, SessionStatus::Active);
        let (_, again) = resume_session_with(&pool, "/p", "axs_1").await.unwrap();
        assert!(!again);
        end_session_with(&pool, "/p", "axs_1").await.unwrap();
        record_turn_start_with(&pool, "/p", start("axs_1", "t1", "more", now_ms()))
            .await
            .unwrap();
        let record = get_session_with(&pool, "/p", "axs_1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(record.status, SessionStatus::Active);
    }

    #[tokio::test]
    async fn turns_get_sequence_numbers_and_retries_do_not_duplicate() {
        let (_env, pool) = pool().await;
        let now = now_ms();
        record_turn_start_with(&pool, "/p", start("axs_1", "t1", "first prompt\nmore", now))
            .await
            .unwrap();
        // Retry of the same begin.
        record_turn_start_with(&pool, "/p", start("axs_1", "t1", "first prompt", now))
            .await
            .unwrap();
        let second = record_turn_start_with(&pool, "/p", start("axs_1", "t2", "second", now + 1))
            .await
            .unwrap();
        assert_eq!(second.seq, 2);
        let record = get_session_with(&pool, "/p", "axs_1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(record.turn_count, 2);
        assert_eq!(record.open_turns, 2);
        assert_eq!(record.title.as_deref(), Some("first prompt"));
        // A finished turn is not turned into a failed one by a late fail.
        record_turn_end_with(&pool, "/p", "axs_1", "t1", "finished", Some("m1"), now + 2)
            .await
            .unwrap();
        record_turn_end_with(&pool, "/p", "axs_1", "t1", "failed", None, now + 3)
            .await
            .unwrap();
        let turns = session_turns_with(&pool, "/p", "axs_1").await.unwrap();
        assert_eq!(turns[0].state, "finished");
        assert_eq!(turns[0].memory_id.as_deref(), Some("m1"));
    }

    #[tokio::test]
    async fn concurrent_turn_begins_get_distinct_sequence_numbers() {
        let (_env, pool) = pool().await;
        let now = now_ms();
        let mut tasks = Vec::new();
        for i in 0..8 {
            let pool = pool.clone();
            tasks.push(tokio::spawn(async move {
                record_turn_start_with(&pool, "/p", start("axs_c", &format!("t{i}"), "go", now))
                    .await
                    .unwrap()
                    .seq
            }));
        }
        let mut seqs = Vec::new();
        for task in tasks {
            seqs.push(task.await.unwrap());
        }
        seqs.sort_unstable();
        assert_eq!(seqs, (1..=8).collect::<Vec<i64>>());
    }

    #[tokio::test]
    async fn projects_do_not_see_each_others_sessions() {
        let (_env, pool) = pool().await;
        register_session_with(&pool, "/a", reg("axs_1"))
            .await
            .unwrap();
        register_session_with(&pool, "/b", reg("axs_2"))
            .await
            .unwrap();
        let a = list_sessions_with(&pool, "/a", &SessionFilter::default())
            .await
            .unwrap();
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].session_id, "axs_1");
        assert!(get_session_with(&pool, "/a", "axs_2")
            .await
            .unwrap()
            .is_none());
        // The same id in two projects is two sessions.
        register_session_with(&pool, "/b", reg("axs_1"))
            .await
            .unwrap();
        end_session_with(&pool, "/b", "axs_1").await.unwrap();
        let a1 = get_session_with(&pool, "/a", "axs_1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(a1.status, SessionStatus::Active);
    }

    #[test]
    fn interrupted_and_abandoned_are_derived() {
        let now = 100 * ABANDONED_AFTER_MS;
        assert_eq!(
            derive_status("active", None, now, now),
            SessionStatus::Active
        );
        assert_eq!(
            derive_status("active", Some(now - INTERRUPTED_AFTER_MS - 1), now, now),
            SessionStatus::Interrupted
        );
        assert_eq!(
            derive_status("active", Some(now - 1000), now, now),
            SessionStatus::Active
        );
        assert_eq!(
            derive_status("active", None, now - ABANDONED_AFTER_MS - 1, now),
            SessionStatus::Abandoned
        );
        assert_eq!(
            derive_status("completed", Some(0), 0, now),
            SessionStatus::Completed
        );
    }

    #[tokio::test]
    async fn filters_by_agent_source_spec_and_time() {
        let (_env, pool) = pool().await;
        let mut a = reg("axs_a");
        a.agent = Some("claude".into());
        a.at_ms = Some(1_000);
        register_session_with(&pool, "/p", a).await.unwrap();
        let mut b = reg("axs_b");
        b.source = "mcp".into();
        register_session_with(&pool, "/p", b).await.unwrap();
        let by_agent = list_sessions_with(
            &pool,
            "/p",
            &SessionFilter {
                agent: Some("CLAUDE".into()),
                ..SessionFilter::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(by_agent.len(), 1);
        let by_source = list_sessions_with(
            &pool,
            "/p",
            &SessionFilter {
                source: Some("mcp".into()),
                ..SessionFilter::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(by_source[0].session_id, "axs_b");
        let early = list_sessions_with(
            &pool,
            "/p",
            &SessionFilter {
                until_ms: Some(2_000),
                ..SessionFilter::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(early.len(), 1);
        assert_eq!(early[0].session_id, "axs_a");
    }

    #[test]
    fn titles_and_ids_are_checked() {
        assert_eq!(
            provisional_title("\n\n  Fix   the login page\nsecond").as_deref(),
            Some("Fix the login page")
        );
        assert!(provisional_title("   \n").is_none());
        assert_eq!(
            provisional_title("<skill-context name=\"deploy\">\nlong skill text\n</skill-context>\nShip the new release notes").as_deref(),
            Some("Ship the new release notes")
        );
        assert_eq!(
            provisional_title("<command-message>review is running</command-message>\n<command-name>/review</command-name>\n<command-args>the payment module</command-args>").as_deref(),
            Some("the payment module")
        );
        assert_eq!(
            provisional_title("<system-reminder>x</system-reminder>Why does <div> wrap?")
                .as_deref(),
            Some("Why does <div> wrap?")
        );
        assert!(provisional_title("<skill-context>only context</skill-context>").is_none());
        assert!(checked_session_id("../x").is_err());
        assert!(checked_session_id("a/b").is_err());
        assert!(checked_session_id("").is_err());
        assert!(checked_session_id("axs_ok").is_ok());
    }
}

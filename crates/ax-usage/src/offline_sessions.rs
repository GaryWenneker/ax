//! Offline sessions in the session register.
//!
//! An agent that cannot reach ax writes its session and its turns as offline
//! events. The importer keeps them in the project database (`agent_sessions`,
//! `agent_turns`) and, when a turn ended, in the turns file. The session lists
//! (`ax sessions`, `ax_sessions`, the admin) read the session register, so such
//! a chat was listed as an unregistered session with no turns.
//!
//! Here an imported session becomes a session of the register like the ones a
//! hook or a chat import wrote. Its source is `offline`. Its origin is
//! `recovered`: the rows are written after the fact and keep the times of the
//! events, not the time of the import. Its turns carry what was asked, their
//! state and when they began and ended.
//!
//! Three moments. The importer registers each session or turn event it accepts
//! ([`register_event`]). Before an import, once per project, the sync registers
//! what an earlier build imported and keeps the turns that build did not keep
//! in the turns file ([`catch_up`]). After a run that accepted events it
//! registers what the importer could not ([`register_imported`]), so a step
//! lost to a locked store is written at the next import.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use ax_offline::{Spool, SpoolDir, Validated};
use serde_json::Value;
use sqlx::{Row, SqlitePool};

use crate::context_cache::project_scope;
use crate::session_registry::{
    now_ms, record_turn_end_with, record_turn_start_with, register_session_with, RegisterSession,
    TurnStart,
};

/// Source of a session and of a turn that came in as offline events.
pub const OFFLINE_SOURCE: &str = "offline";
/// Origin of the rows: written after the fact, with the times of the events.
const ORIGIN: &str = "recovered";
/// The file in the spool folder that says the catch-up ran, with what it did.
/// A file, and not a row of the usage store: every sync asks, also the one of
/// the prompt hook, and asking a file costs nothing.
pub const CATCH_UP_FILE: &str = "sessions-registered.json";
/// The event types that tell the register something, as SQL writes them.
macro_rules! register_types {
    () => {
        "'session.started', 'session.updated', 'session.completed', \
         'turn.started', 'turn.completed', 'turn.failed'"
    };
}

/// What an event does to the register.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StepKind {
    /// The session exists.
    Session,
    /// A turn began.
    TurnStart,
    /// A turn ended, `finished` or `failed`.
    TurnEnd(&'static str),
}

impl StepKind {
    fn of(event_type: &str) -> Option<Self> {
        match event_type {
            "session.started" | "session.updated" | "session.completed" => Some(Self::Session),
            "turn.started" => Some(Self::TurnStart),
            "turn.completed" => Some(Self::TurnEnd("finished")),
            "turn.failed" => Some(Self::TurnEnd("failed")),
            _ => None,
        }
    }
}

/// One session or turn event, as the register is told of it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Step {
    /// The session's id in ax.
    pub session: String,
    /// The turn's id in ax; `None` for a session event.
    pub turn: Option<String>,
    pub kind: StepKind,
    /// When the event happened (Unix ms).
    pub at_ms: i64,
    pub agent: Option<String>,
    /// The id the agent itself gave the chat.
    pub chat: Option<String>,
    /// What was asked in the turn; empty when the event did not say.
    pub prompt: String,
    /// The id the agent itself gave the turn.
    pub agent_turn: Option<String>,
    /// The memory the import made of the event, if any.
    pub memory: Option<String>,
}

fn non_empty(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

fn text(payload: &Value, key: &str) -> Option<String> {
    non_empty(payload.get(key).and_then(Value::as_str))
}

/// An RFC 3339 time as Unix ms.
fn event_ms(created_at: Option<&str>) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(created_at?.trim())
        .ok()
        .map(|t| t.timestamp_millis())
}

/// The id an agent gave of its own, when it is not the id ax uses.
fn own_id(given: Option<&str>, canonical: Option<&str>) -> Option<String> {
    non_empty(given).filter(|id| Some(id.as_str()) != canonical)
}

/// What an accepted event tells the register: `None` for an event that is no
/// session or turn event, or that names no session.
pub(crate) fn step_of_event(event: &Validated, ids: &BTreeMap<String, String>) -> Option<Step> {
    let kind = StepKind::of(event.event_type.as_str())?;
    let session = ids.get("session_id")?.clone();
    let turn = ids.get("turn_id").cloned();
    if kind != StepKind::Session && turn.is_none() {
        return None;
    }
    let e = &event.event;
    Some(Step {
        chat: non_empty(e.agent_chat_id.as_deref())
            .or_else(|| own_id(e.session_id.as_deref(), Some(session.as_str()))),
        agent_turn: own_id(e.turn_id.as_deref(), turn.as_deref()),
        session,
        turn,
        kind,
        at_ms: event_ms(e.created_at.as_deref()).unwrap_or_else(now_ms),
        agent: non_empty(Some(e.source.agent.as_str())),
        prompt: text(&e.payload, "prompt").unwrap_or_default(),
        memory: ids.get("memory_id").cloned(),
    })
}

/// Write one step into the register. Every write is an upsert that keeps what
/// is there: registering a step twice changes nothing.
pub(crate) async fn register_step(
    usage: &SqlitePool,
    project: &str,
    step: &Step,
) -> Result<(), String> {
    register_session_with(
        usage,
        project,
        RegisterSession {
            session_id: step.session.clone(),
            source: OFFLINE_SOURCE.into(),
            agent: step.agent.clone(),
            external_chat_id: step.chat.clone(),
            at_ms: Some(step.at_ms),
            origin: Some(ORIGIN.into()),
            ..RegisterSession::default()
        },
    )
    .await?;
    let Some(turn) = step.turn.as_deref() else {
        return Ok(());
    };
    if step.kind == StepKind::Session {
        return Ok(());
    }
    // A turn that ended without a start event began, as far as ax knows, when
    // it ended; a turn that has its row keeps it.
    record_turn_start_with(
        usage,
        project,
        TurnStart {
            session_id: step.session.clone(),
            turn_id: turn.to_string(),
            prompt: step.prompt.clone(),
            agent: step.agent.clone(),
            agent_turn_id: step.agent_turn.clone(),
            source: OFFLINE_SOURCE.into(),
            started_at_ms: step.at_ms,
            origin: Some(ORIGIN.into()),
            source_dir: None,
        },
    )
    .await?;
    if let StepKind::TurnEnd(state) = step.kind {
        record_turn_end_with(
            usage,
            project,
            &step.session,
            turn,
            state,
            step.memory.as_deref(),
            step.at_ms,
        )
        .await?;
    }
    Ok(())
}

/// What was asked in a turn, as the project database keeps it.
async fn prompt_of(pool: &SqlitePool, turn: &str) -> String {
    sqlx::query_scalar::<_, String>("SELECT prompt FROM agent_turns WHERE id = ?1")
        .bind(turn)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .unwrap_or_default()
}

/// Register one accepted event. `pool` is the project database. Best effort:
/// the event is imported whether or not the register could be written, and
/// the next import that accepts something tries again ([`register_imported`]).
pub(crate) async fn register_event(
    root: &Path,
    pool: &SqlitePool,
    event: &Validated,
    ids: &BTreeMap<String, String>,
) {
    let Some(mut step) = step_of_event(event, ids) else {
        return;
    };
    // The event that ends a turn seldom repeats what was asked: the turn has
    // it from the event that began it, which may have come in long before.
    if step.prompt.is_empty() {
        if let Some(turn) = step.turn.as_deref() {
            step.prompt = prompt_of(pool, turn).await;
        }
    }
    let usage = match crate::project_store::open_project_pool(root).await {
        Ok(usage) => usage,
        Err(e) => {
            tracing::debug!(target: "ax::offline", "session register not opened: {e}");
            return;
        }
    };
    if let Err(e) = register_step(&usage, &project_scope(root), &step).await {
        tracing::debug!(target: "ax::offline", "session {} not registered: {e}", step.session);
    }
}

/// The event file ax kept of an imported event, when it is still there.
fn kept_event(root: &Path, event_id: &str) -> Option<Value> {
    let path = Spool::root_for(root)
        .join(SpoolDir::Synced.name())
        .join(format!("{event_id}.json"));
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// The id an agent gave, for the id ax mapped it to.
async fn offline_id(pool: &SqlitePool, kind: &str, canonical: &str) -> Option<String> {
    sqlx::query_scalar::<_, String>(
        "SELECT offline_id FROM offline_id_map WHERE kind = ?1 AND canonical_id = ?2 LIMIT 1",
    )
    .bind(kind)
    .bind(canonical)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
}

/// Register what the importer applied and the register does not hold: the
/// sessions and turns an earlier build imported, and any step a run could not
/// register. `pool` is the project database. Returns how many steps it wrote.
///
/// The times are those of the events when ax still has their files
/// (`.ax/offline/synced`), else the times of the import.
pub async fn register_imported(root: &Path, pool: &SqlitePool) -> Result<usize, String> {
    let rows = match sqlx::query(concat!(
        "SELECT event_id, event_type, canonical_ids, applied_at FROM offline_applied
         WHERE event_type IN (",
        register_types!(),
        ") ORDER BY stream_id, sequence"
    ))
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(e) if e.to_string().contains("no such table") => return Ok(0),
        Err(e) => return Err(e.to_string()),
    };
    if rows.is_empty() {
        return Ok(0);
    }
    let usage = crate::project_store::open_project_pool(root)
        .await
        .map_err(|e| e.to_string())?;
    let project = project_scope(root);
    let registered: HashSet<String> =
        sqlx::query_scalar("SELECT session_id FROM ax_session WHERE project_id = ?1")
            .bind(&project)
            .fetch_all(&usage)
            .await
            .map_err(|e| e.to_string())?
            .into_iter()
            .collect();
    // The turns the register holds, read per session when a session comes up.
    let mut turns: HashMap<String, HashMap<String, String>> = HashMap::new();
    // A session the person deleted stays deleted.
    let deleted = crate::session_registry::deleted_sessions(root).await;

    let mut seen = registered;
    let mut written = 0;
    for row in &rows {
        let event_id: String = row.try_get("event_id").map_err(|e| e.to_string())?;
        let event_type: String = row.try_get("event_type").map_err(|e| e.to_string())?;
        let canonical: String = row.try_get("canonical_ids").map_err(|e| e.to_string())?;
        let applied_at: i64 = row.try_get("applied_at").map_err(|e| e.to_string())?;
        let Some(kind) = StepKind::of(&event_type) else {
            continue;
        };
        let ids: BTreeMap<String, String> = serde_json::from_str(&canonical).unwrap_or_default();
        let Some(session) = ids.get("session_id").cloned() else {
            continue;
        };
        if deleted.contains(&session) {
            continue;
        }
        let turn = ids.get("turn_id").cloned();
        if !turns.contains_key(&session) {
            let mut of_session = HashMap::new();
            for row in sqlx::query(
                "SELECT turn_id, state FROM ax_session_turn WHERE project_id = ?1 AND session_id = ?2",
            )
            .bind(&project)
            .bind(&session)
            .fetch_all(&usage)
            .await
            .map_err(|e| e.to_string())?
            {
                let turn: String = row.try_get("turn_id").map_err(|e| e.to_string())?;
                let state: String = row.try_get("state").map_err(|e| e.to_string())?;
                of_session.insert(turn, state);
            }
            turns.insert(session.clone(), of_session);
        }
        let held = turn
            .as_ref()
            .and_then(|t| turns.get(&session).and_then(|of| of.get(t)));
        let missing = match kind {
            StepKind::Session => !seen.contains(&session),
            StepKind::TurnStart => turn.is_some() && held.is_none(),
            StepKind::TurnEnd(_) => turn.is_some() && held.is_none_or(|state| state == "open"),
        };
        if !missing {
            continue;
        }
        let kept = kept_event(root, &event_id);
        let field = |key: &str| {
            kept.as_ref()
                .and_then(|e| e.get(key))
                .and_then(Value::as_str)
                .map(str::to_string)
        };
        let prompt = match turn.as_deref() {
            Some(turn) => prompt_of(pool, turn).await,
            None => String::new(),
        };
        let step = Step {
            chat: match non_empty(field("agent_chat_id").as_deref()) {
                Some(chat) => Some(chat),
                None => offline_id(pool, "session", &session).await,
            },
            agent_turn: match turn.as_deref() {
                Some(turn) => offline_id(pool, "turn", turn).await,
                None => None,
            },
            at_ms: event_ms(field("created_at").as_deref()).unwrap_or(applied_at),
            agent: non_empty(
                kept.as_ref()
                    .and_then(|e| e.pointer("/source/agent"))
                    .and_then(Value::as_str),
            ),
            prompt,
            memory: ids.get("memory_id").cloned(),
            session: session.clone(),
            turn: turn.clone(),
            kind,
        };
        match register_step(&usage, &project, &step).await {
            Ok(()) => {
                written += 1;
                seen.insert(session.clone());
                if let Some(turn) = turn {
                    let state = match kind {
                        StepKind::TurnEnd(state) => state,
                        _ => "open",
                    };
                    turns
                        .entry(session)
                        .or_default()
                        .insert(turn, state.to_string());
                }
            }
            Err(e) => {
                tracing::debug!(target: "ax::offline", "session {session} not registered: {e}");
            }
        }
    }
    Ok(written)
}

/// Keep, in the turns file, the turns that ended in an event an earlier build
/// imported: that build wrote them to the project database only, so a new chat
/// was told nothing of them. Only a turn whose event file ax still has is
/// kept, since the file says when it ended and on which branch. `pool` is the
/// project database. Returns how many turns it kept.
pub async fn keep_imported_turns(root: &Path, pool: &SqlitePool) -> Result<usize, String> {
    let rows = match sqlx::query(
        "SELECT event_id, canonical_ids FROM offline_applied
         WHERE event_type IN ('turn.completed', 'turn.failed') ORDER BY stream_id, sequence",
    )
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(e) if e.to_string().contains("no such table") => return Ok(0),
        Err(e) => return Err(e.to_string()),
    };
    if rows.is_empty() {
        return Ok(0);
    }
    let mut kept: HashSet<String> = ax_memory::intel::all_turns(root)
        .into_iter()
        .map(|turn| turn.turn_id)
        .collect();
    let deleted = crate::session_registry::deleted_sessions(root).await;
    let mut written = 0;
    for row in &rows {
        let event_id: String = row.try_get("event_id").map_err(|e| e.to_string())?;
        let canonical: String = row.try_get("canonical_ids").map_err(|e| e.to_string())?;
        let ids: BTreeMap<String, String> = serde_json::from_str(&canonical).unwrap_or_default();
        let (Some(session), Some(turn)) = (ids.get("session_id"), ids.get("turn_id")) else {
            continue;
        };
        if kept.contains(turn) || deleted.contains(session) {
            continue;
        }
        let Some(event) = kept_event(root, &event_id)
            .and_then(|value| serde_json::from_value::<ax_offline::Event>(value).ok())
        else {
            continue;
        };
        if ax_memory::offline::keep_imported_turn(pool, root, &event, turn, session).await {
            kept.insert(turn.clone());
            written += 1;
        }
    }
    Ok(written)
}

/// Before an import, once per project: register the sessions and turns an
/// earlier build imported, and keep their finished turns. It runs before the
/// import so that those turns get their numbers before the ones that come in
/// now. What it did is written to [`CATCH_UP_FILE`] in the spool folder; a
/// project that has the file is not looked at again. `pool` is the project
/// database. Returns the steps it registered and the turns it kept.
pub(crate) async fn catch_up(root: &Path, pool: &SqlitePool) -> Result<(usize, usize), String> {
    let spool = Spool::root_for(root);
    let marker = spool.join(CATCH_UP_FILE);
    if marker.exists() {
        return Ok((0, 0));
    }
    let steps = register_imported(root, pool).await?;
    let kept = match keep_imported_turns(root, pool).await {
        Ok(kept) => kept,
        Err(e) => {
            tracing::debug!(target: "ax::offline", "imported turns not kept: {e}");
            0
        }
    };
    // A project without a spool folder has nowhere to note it: the next sync
    // asks the project database again, which is one query.
    if spool.is_dir() {
        let body = serde_json::json!({
            "protocol": "ax.offline.sessions-registered",
            "schema_version": 1,
            "registered_at": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            "steps": steps,
            "turns_kept": kept,
        });
        let staged = spool.join(format!("{CATCH_UP_FILE}.tmp-{}", std::process::id()));
        let written = std::fs::write(&staged, format!("{body:#}\n"))
            .and_then(|()| std::fs::rename(&staged, &marker));
        if let Err(e) = written {
            let _ = std::fs::remove_file(&staged);
            tracing::debug!(target: "ax::offline", "{} not written: {e}", marker.display());
        }
    }
    Ok((steps, kept))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_event_type_is_a_step_of_the_register_or_none() {
        assert_eq!(StepKind::of("session.started"), Some(StepKind::Session));
        assert_eq!(StepKind::of("turn.started"), Some(StepKind::TurnStart));
        assert_eq!(
            StepKind::of("turn.completed"),
            Some(StepKind::TurnEnd("finished"))
        );
        assert_eq!(
            StepKind::of("turn.failed"),
            Some(StepKind::TurnEnd("failed"))
        );
        assert_eq!(StepKind::of("decision.recorded"), None);
        // Every type the catch-up asks the database for is one of them.
        for name in register_types!().split(',') {
            let name = name.trim().trim_matches('\'');
            assert!(StepKind::of(name).is_some(), "{name}");
        }
    }

    #[test]
    fn an_id_of_the_agents_own_is_kept_only_when_ax_gave_another() {
        assert_eq!(
            own_id(Some("offline:chat-1"), Some("axs_0123456789abcdef")),
            Some("offline:chat-1".to_string())
        );
        assert_eq!(own_id(Some("axs_0123"), Some("axs_0123")), None);
        assert_eq!(own_id(Some("  "), Some("axs_0123")), None);
        assert_eq!(own_id(None, Some("axs_0123")), None);
    }

    #[test]
    fn a_time_of_an_event_is_read_as_unix_ms() {
        assert_eq!(event_ms(Some("1970-01-01T00:00:01Z")), Some(1_000));
        assert_eq!(event_ms(Some("1970-01-01T01:00:00+01:00")), Some(0));
        assert_eq!(event_ms(Some("yesterday")), None);
        assert_eq!(event_ms(None), None);
    }
}

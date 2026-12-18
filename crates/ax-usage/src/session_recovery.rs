//! `ax sessions doctor` and `ax sessions repair`: find sessions and turns that exist in
//! older stores but not in the session registry, and register them.
//!
//! Sources, read only: CLI turn snapshots (`.ax/cli-turns`), working notes, the activity
//! log, the MCP session index, durable scopes, and memories that name a session.
//!
//! Rules:
//! - Doctor never writes. Repair with `dry_run` returns the same plan without writing.
//! - Repair copies this project's registry rows to a backup database first, keeps every
//!   original id and timestamp, marks what it writes `origin = recovered`, and records
//!   the run in `ax_session_migration`.
//! - Running repair again finds nothing left to do: every action is an idempotent upsert.
//! - A record that contradicts itself (a snapshot in the wrong session folder or of
//!   another project, a finished turn whose memory is gone) is reported, never guessed.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Serialize;
use sqlx::{Row, SqlitePool};

use crate::context_cache::project_scope;
use crate::session_registry::{
    checked_session_id, get_session_with, now_ms, record_turn_end_with, record_turn_start_with,
    register_session_with, session_turns_with, RegisterSession, TurnStart, INTERRUPTED_AFTER_MS,
};
#[cfg(test)]
use crate::store::open_pool;
use crate::store::usage_db_path;
use crate::turn_lifecycle::{TurnSnapshot, TurnState};

/// Version of the repair procedure, stored with each run.
pub const REPAIR_VERSION: i64 = 1;

/// Most sessions read from any one legacy source.
const SCAN_MAX: usize = 100_000;

/// A change repair would make.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum RecoveryAction {
    #[serde(rename_all = "camelCase")]
    RegisterSession {
        session_id: String,
        /// Earliest evidence of the session (Unix ms).
        created_at_ms: i64,
        agent: Option<String>,
        title: Option<String>,
        /// Where the session was found.
        found_in: Vec<String>,
    },
    #[serde(rename_all = "camelCase")]
    AddTurn {
        session_id: String,
        turn_id: String,
        state: String,
        prompt: String,
        memory_id: Option<String>,
        started_at_ms: i64,
        ended_at_ms: Option<i64>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateTurn {
        session_id: String,
        turn_id: String,
        state: String,
        memory_id: Option<String>,
        ended_at_ms: i64,
    },
    /// A CLI turn left open for more than 6 hours is marked failed, in its
    /// snapshot and in the registry. Only with `--close-stale`.
    #[serde(rename_all = "camelCase")]
    FailStaleTurn { session_id: String, turn_id: String },
    /// A finished turn names a memory that is gone from the vault: the
    /// reference is cleared in its snapshot and in the registry; the turn
    /// stays. Only with `--drop-dangling`.
    #[serde(rename_all = "camelCase")]
    DropDanglingMemory { session_id: String, turn_id: String },
    /// An imported session (`cpl_<id>`, `cx_<id>`, …) of a chat a hook already
    /// registered: its turns and transcript move into that session, repeats are dropped.
    #[serde(rename_all = "camelCase")]
    MergeSession {
        session_id: String,
        into: String,
        chat_id: String,
    },
}

/// One thing doctor found.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryFinding {
    /// Short slug: `unregistered-session`, `unregistered-turn`, `turn-state-mismatch`,
    /// `turn-memory-unlinked`, `turn-memory-missing`, `snapshot-conflict`,
    /// `snapshot-unreadable`, `turn-without-snapshot`, `interrupted-turn`,
    /// `duplicate-chat-session`.
    pub kind: String,
    /// `info`, `warning` or `conflict`. Conflicts are never repaired automatically.
    pub severity: String,
    pub session_id: String,
    pub turn_id: Option<String>,
    pub detail: String,
    /// What repair does about it; `None` when nothing is done automatically.
    pub action: Option<RecoveryAction>,
}

/// Result of doctor or repair.
#[derive(Debug, Clone, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryReport {
    pub project_id: String,
    pub dry_run: bool,
    pub registered_sessions: usize,
    pub registered_turns: usize,
    pub snapshots_scanned: usize,
    pub findings: Vec<RecoveryFinding>,
    /// Actions planned (doctor, dry run) or applied (repair).
    pub actions: usize,
    pub applied: usize,
    pub backup_path: Option<String>,
    pub run_id: Option<String>,
    /// Findings a second doctor run still reports after repair (conflicts, warnings).
    pub remaining: Option<usize>,
}

impl RecoveryReport {
    fn planned(&self) -> Vec<RecoveryAction> {
        self.findings
            .iter()
            .filter_map(|f| f.action.clone())
            .collect()
    }
}

fn finding(
    kind: &str,
    severity: &str,
    session_id: &str,
    turn_id: Option<&str>,
    detail: String,
    action: Option<RecoveryAction>,
) -> RecoveryFinding {
    RecoveryFinding {
        kind: kind.into(),
        severity: severity.into(),
        session_id: session_id.into(),
        turn_id: turn_id.map(str::to_owned),
        detail,
        action,
    }
}

/// Seconds or milliseconds to milliseconds (older rows store seconds).
fn to_ms(t: i64) -> i64 {
    if t > 0 && t < 100_000_000_000 {
        t * 1000
    } else {
        t
    }
}

/// Evidence that a session existed, gathered across sources.
#[derive(Default)]
struct Evidence {
    first_ms: Option<i64>,
    agent: Option<String>,
    sources: BTreeSet<String>,
}

impl Evidence {
    fn note(&mut self, source: &str, at_ms: i64, agent: Option<String>) {
        self.sources.insert(source.into());
        if at_ms > 0 {
            self.first_ms = Some(self.first_ms.map_or(at_ms, |f| f.min(at_ms)));
        }
        if self.agent.is_none() {
            self.agent = agent.filter(|a| !a.trim().is_empty());
        }
    }
}

struct SnapshotScan {
    /// session folder → readable snapshots with their file mtime (Unix ms).
    turns: BTreeMap<String, Vec<(TurnSnapshot, i64)>>,
    findings: Vec<RecoveryFinding>,
    scanned: usize,
}

fn mtime_ms(path: &Path) -> i64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as i64)
}

fn scan_snapshots(root: &Path, project: &str) -> SnapshotScan {
    let mut scan = SnapshotScan {
        turns: BTreeMap::new(),
        findings: Vec::new(),
        scanned: 0,
    };
    let dir = root.join(".ax").join("cli-turns");
    let Ok(sessions) = std::fs::read_dir(&dir) else {
        return scan;
    };
    let alt_project = root.display().to_string();
    for session_entry in sessions.flatten() {
        let session_path = session_entry.path();
        if !session_path.is_dir() {
            continue;
        }
        let folder = session_entry.file_name().to_string_lossy().into_owned();
        if checked_session_id(&folder).is_err() {
            continue;
        }
        let Ok(files) = std::fs::read_dir(&session_path) else {
            continue;
        };
        for file in files.flatten() {
            let path = file.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            scan.scanned += 1;
            let parsed = std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|raw| {
                    serde_json::from_str::<TurnSnapshot>(&raw).map_err(|e| e.to_string())
                });
            let snap = match parsed {
                Ok(snap) => snap,
                Err(error) => {
                    scan.findings.push(finding(
                        "snapshot-unreadable",
                        "conflict",
                        &folder,
                        None,
                        format!("{}: {error}", path.display()),
                        None,
                    ));
                    continue;
                }
            };
            let expected = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            if snap.session_id != folder || snap.turn_id != expected {
                scan.findings.push(finding(
                    "snapshot-conflict",
                    "conflict",
                    &folder,
                    Some(&snap.turn_id),
                    format!(
                        "{} names session {} turn {}, but it is stored as session {folder} turn {expected}",
                        path.display(),
                        snap.session_id,
                        snap.turn_id
                    ),
                    None,
                ));
                continue;
            }
            if snap.project_id != project && snap.project_id != alt_project {
                scan.findings.push(finding(
                    "snapshot-conflict",
                    "conflict",
                    &folder,
                    Some(&snap.turn_id),
                    format!(
                        "{} belongs to project {}, not {project}",
                        path.display(),
                        snap.project_id
                    ),
                    None,
                ));
                continue;
            }
            let mtime = mtime_ms(&path);
            scan.turns
                .entry(folder.clone())
                .or_default()
                .push((snap, mtime));
        }
    }
    for turns in scan.turns.values_mut() {
        turns.sort_by(|a, b| {
            a.0.started_at_ms
                .cmp(&b.0.started_at_ms)
                .then_with(|| a.0.turn_id.cmp(&b.0.turn_id))
        });
    }
    scan
}

/// Sessions of this project in the legacy usage stores.
async fn legacy_evidence(
    usage: &SqlitePool,
    root: &Path,
    project: &str,
    evidence: &mut BTreeMap<String, Evidence>,
) -> Result<(), String> {
    let mut add = |id: &str, source: &str, at: i64, agent: Option<String>| {
        if checked_session_id(id).is_ok() {
            evidence
                .entry(id.trim().to_string())
                .or_default()
                .note(source, at, agent);
        }
    };
    let (notes, _) = crate::working_context::list_project_with(usage, root, SCAN_MAX, 0).await?;
    for row in notes {
        add(&row.chat, "notes", to_ms(row.updated_at), None);
    }
    // Activity of the session itself; `command.*` rows are commands that only named it.
    let rows = sqlx::query(
        "SELECT session_id, MIN(timestamp_ms) AS first, MAX(agent) AS agent
         FROM ax_activity_event
         WHERE project_id = ?1 AND session_id IS NOT NULL AND session_id <> ''
           AND operation NOT LIKE 'command.%'
         GROUP BY session_id",
    )
    .bind(project)
    .fetch_all(usage)
    .await
    .map_err(|e| e.to_string())?;
    for row in &rows {
        let id: String = row.try_get("session_id").map_err(|e| e.to_string())?;
        let first: i64 = row.try_get("first").map_err(|e| e.to_string())?;
        let agent: Option<String> = row.try_get("agent").map_err(|e| e.to_string())?;
        add(&id, "activity", first, agent);
    }
    // The session event index stays in the home store.
    let home = match crate::project_store::active_store_path(root) {
        Some(_) => Some(crate::store::open_pool().await.map_err(|e| e.to_string())?),
        None => None,
    };
    let index = home.as_ref().unwrap_or(usage);
    for active in crate::context_cache::project_session_activity_with(index, root, SCAN_MAX).await?
    {
        add(&active.session_id, "mcp-index", active.last_at_ms, None);
    }
    let scopes: Vec<String> = sqlx::query_scalar(
        "SELECT session FROM ax_durable_scope WHERE project = ?1 OR project = ?2",
    )
    .bind(project)
    .bind(root.display().to_string())
    .fetch_all(usage)
    .await
    .map_err(|e| e.to_string())?;
    for id in scopes {
        // Durable scopes carry no time; the other sources date the session.
        add(&id, "durable", 0, None);
    }
    Ok(())
}

/// Sessions named by memories in the project database (absent table → none).
async fn memory_evidence(
    project_db: Option<&SqlitePool>,
    evidence: &mut BTreeMap<String, Evidence>,
) -> Result<BTreeSet<String>, String> {
    let mut ids = BTreeSet::new();
    let Some(pool) = project_db else {
        return Ok(ids);
    };
    let rows = match sqlx::query(
        "SELECT session_id, MIN(created_at) AS first FROM memories
         WHERE session_id IS NOT NULL AND session_id <> '' GROUP BY session_id",
    )
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(error) if error.to_string().contains("no such") => return Ok(ids),
        Err(error) => return Err(error.to_string()),
    };
    for row in &rows {
        let id: String = row.try_get("session_id").map_err(|e| e.to_string())?;
        let first: i64 = row.try_get("first").map_err(|e| e.to_string())?;
        if checked_session_id(&id).is_ok() {
            evidence
                .entry(id.trim().to_string())
                .or_default()
                .note("memories", to_ms(first), None);
            ids.insert(id);
        }
    }
    let memory_ids: Vec<String> = sqlx::query_scalar("SELECT id FROM memories WHERE kind = 'turn'")
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(memory_ids.into_iter().collect())
}

/// Read-only scan. `project_db` is the project's `ax.db` (for memories); without it,
/// memory checks are skipped.
pub async fn session_doctor(
    root: &Path,
    project_db: Option<&SqlitePool>,
) -> Result<RecoveryReport, String> {
    let usage = crate::project_store::open_project_pool(root)
        .await
        .map_err(|e| e.to_string())?;
    doctor_with(&usage, root, project_db).await
}

pub(crate) async fn doctor_with(
    usage: &SqlitePool,
    root: &Path,
    project_db: Option<&SqlitePool>,
) -> Result<RecoveryReport, String> {
    let project = project_scope(root);
    let mut report = RecoveryReport {
        project_id: project.clone(),
        dry_run: true,
        ..RecoveryReport::default()
    };
    let registered: BTreeSet<String> =
        sqlx::query_scalar("SELECT session_id FROM ax_session WHERE project_id = ?1")
            .bind(&project)
            .fetch_all(usage)
            .await
            .map_err(|e| e.to_string())?
            .into_iter()
            .collect();
    report.registered_sessions = registered.len();
    report.registered_turns =
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM ax_session_turn WHERE project_id = ?1")
            .bind(&project)
            .fetch_one(usage)
            .await
            .map_err(|e| e.to_string())? as usize;

    let scan = scan_snapshots(root, &project);
    report.snapshots_scanned = scan.scanned;
    report.findings.extend(scan.findings);

    let mut evidence: BTreeMap<String, Evidence> = BTreeMap::new();
    for (session, turns) in &scan.turns {
        let e = evidence.entry(session.clone()).or_default();
        for (snap, _) in turns {
            e.note("cli-turns", snap.started_at_ms, None);
        }
    }
    legacy_evidence(usage, root, &project, &mut evidence).await?;
    let turn_memories = memory_evidence(project_db, &mut evidence).await?;

    // Sessions. One removed with `ax sessions delete` is not found again.
    let deleted: BTreeSet<String> =
        sqlx::query_scalar("SELECT session_id FROM ax_session_deleted WHERE project_id = ?1")
            .bind(&project)
            .fetch_all(usage)
            .await
            .unwrap_or_default()
            .into_iter()
            .collect();
    for (id, ev) in &evidence {
        if registered.contains(id) || deleted.contains(id) {
            continue;
        }
        let title = scan
            .turns
            .get(id)
            .and_then(|t| t.first())
            .and_then(|(snap, _)| crate::session_registry::provisional_title(&snap.prompt));
        let created = ev.first_ms.unwrap_or_else(now_ms);
        let sources: Vec<String> = ev.sources.iter().cloned().collect();
        report.findings.push(finding(
            "unregistered-session",
            "warning",
            id,
            None,
            format!(
                "found in {} but not in the session registry",
                sources.join(", ")
            ),
            Some(RecoveryAction::RegisterSession {
                session_id: id.clone(),
                created_at_ms: created,
                agent: ev.agent.clone(),
                title,
                found_in: sources,
            }),
        ));
    }

    // Turns, with the snapshot as the source of truth.
    let now = now_ms();
    for (session, snaps) in &scan.turns {
        // The turn snapshots of a deleted session stay on disk; they do not bring it back.
        if deleted.contains(session) {
            continue;
        }
        let rows = session_turns_with(usage, &project, session).await?;
        let by_id: BTreeMap<&str, &crate::session_registry::TurnRecord> =
            rows.iter().map(|r| (r.turn_id.as_str(), r)).collect();
        for (snap, mtime) in snaps {
            let state = match snap.state {
                TurnState::Open => "open",
                TurnState::Finished => "finished",
                TurnState::Failed => "failed",
            };
            if snap.state == TurnState::Finished {
                if let (Some(memory), Some(_)) = (&snap.memory_id, project_db) {
                    if !turn_memories.contains(memory) {
                        report.findings.push(finding(
                            "turn-memory-missing",
                            "conflict",
                            session,
                            Some(&snap.turn_id),
                            format!(
                                "the turn finished with memory {memory}, which is not in the vault"
                            ),
                            None,
                        ));
                    }
                }
            }
            if snap.state == TurnState::Open && now - snap.started_at_ms > INTERRUPTED_AFTER_MS {
                report.findings.push(finding(
                    "interrupted-turn",
                    "info",
                    session,
                    Some(&snap.turn_id),
                    "open for more than 6 hours; finish or fail it with ax turn finish|fail".into(),
                    None,
                ));
            }
            let ended = (snap.state != TurnState::Open).then_some(*mtime);
            match by_id.get(snap.turn_id.as_str()) {
                None => report.findings.push(finding(
                    "unregistered-turn",
                    "warning",
                    session,
                    Some(&snap.turn_id),
                    format!("{state} turn on disk but not in the session registry"),
                    Some(RecoveryAction::AddTurn {
                        session_id: session.clone(),
                        turn_id: snap.turn_id.clone(),
                        state: state.into(),
                        prompt: snap.prompt.clone(),
                        memory_id: snap.memory_id.clone(),
                        started_at_ms: snap.started_at_ms,
                        ended_at_ms: ended,
                    }),
                )),
                Some(row) => {
                    let state_differs = row.state == "open" && state != "open";
                    let memory_unlinked = row.memory_id.is_none() && snap.memory_id.is_some();
                    if state_differs || memory_unlinked {
                        let kind = if state_differs {
                            "turn-state-mismatch"
                        } else {
                            "turn-memory-unlinked"
                        };
                        report.findings.push(finding(
                            kind,
                            "warning",
                            session,
                            Some(&snap.turn_id),
                            format!(
                                "registry says {} (memory {}), snapshot says {state} (memory {})",
                                row.state,
                                row.memory_id.as_deref().unwrap_or("none"),
                                snap.memory_id.as_deref().unwrap_or("none")
                            ),
                            (state != "open").then(|| RecoveryAction::UpdateTurn {
                                session_id: session.clone(),
                                turn_id: snap.turn_id.clone(),
                                state: state.into(),
                                memory_id: snap.memory_id.clone(),
                                ended_at_ms: ended.unwrap_or(*mtime),
                            }),
                        ));
                    }
                }
            }
        }
    }

    // CLI turn rows whose snapshot is gone.
    let rows = sqlx::query(
        "SELECT session_id, turn_id FROM ax_session_turn
         WHERE project_id = ?1 AND source = 'cli' ORDER BY session_id, seq",
    )
    .bind(&project)
    .fetch_all(usage)
    .await
    .map_err(|e| e.to_string())?;
    for row in &rows {
        let session: String = row.try_get("session_id").map_err(|e| e.to_string())?;
        let turn: String = row.try_get("turn_id").map_err(|e| e.to_string())?;
        let on_disk = scan
            .turns
            .get(&session)
            .is_some_and(|t| t.iter().any(|(s, _)| s.turn_id == turn));
        if !on_disk {
            report.findings.push(finding(
                "turn-without-snapshot",
                "warning",
                &session,
                Some(&turn),
                "the registry has this CLI turn, but .ax/cli-turns has no snapshot of it".into(),
                None,
            ));
        }
    }

    for (session, into, chat) in duplicate_chat_sessions(usage, &project).await? {
        report.findings.push(finding(
            "duplicate-chat-session",
            "warning",
            &session,
            None,
            format!("chat {chat} is also session {into}; the import kept a second copy"),
            Some(RecoveryAction::MergeSession {
                session_id: session.clone(),
                into,
                chat_id: chat,
            }),
        ));
    }

    // A session deleted on purpose stays deleted: its activity, snapshots and
    // turn memories are not evidence of a turn to repair either.
    report.findings.retain(|f| !deleted.contains(&f.session_id));

    report.actions = report
        .findings
        .iter()
        .filter(|f| f.action.is_some())
        .count();
    Ok(report)
}

/// Session id prefixes of imported chats (`Vendor::session_prefix`, Claude excepted).
const IMPORT_PREFIXES: [&str; 6] = ["curide_", "cur_", "cx_", "cpl_", "vsc_", "gem_"];

/// Imported sessions whose chat already has another session in the project:
/// (imported session, the session it belongs to, chat id). The other session is the
/// oldest top-level one that is not itself an import.
async fn duplicate_chat_sessions(
    usage: &SqlitePool,
    project: &str,
) -> Result<Vec<(String, String, String)>, String> {
    let imported: Vec<String> = sqlx::query_scalar(
        "SELECT session_id FROM ax_session
         WHERE project_id = ?1 AND source LIKE 'import:%' ORDER BY session_id",
    )
    .bind(project)
    .fetch_all(usage)
    .await
    .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for session in imported {
        let Some(chat) = IMPORT_PREFIXES
            .iter()
            .find_map(|p| session.strip_prefix(p))
            .filter(|c| !c.is_empty())
        else {
            continue;
        };
        let into: Option<String> = sqlx::query_scalar(
            "SELECT session_id FROM ax_session
             WHERE project_id = ?1 AND session_id <> ?2
               AND (session_id = ?3 OR external_chat_id = ?3)
               AND source NOT LIKE 'import:%' AND parent_session_id IS NULL
             ORDER BY created_at_ms ASC, session_id ASC LIMIT 1",
        )
        .bind(project)
        .bind(&session)
        .bind(chat)
        .fetch_optional(usage)
        .await
        .map_err(|e| e.to_string())?;
        if let Some(into) = into {
            out.push((session.clone(), into, chat.to_string()));
        }
    }
    Ok(out)
}

/// Move one session's turns and transcript into another and remove it. A turn the
/// target already has (same id, or the same request within the same-turn window)
/// is dropped. Returns the turns moved.
async fn merge_session(
    usage: &SqlitePool,
    project: &str,
    from: &str,
    into: &str,
    chat: &str,
) -> Result<usize, String> {
    let window = crate::chat_sources::SAME_TURN_MS;
    let mut tx = usage.begin().await.map_err(|e| e.to_string())?;
    let turns = sqlx::query(
        "SELECT turn_id, prompt_summary, started_at_ms FROM ax_session_turn
         WHERE project_id = ?1 AND session_id = ?2 ORDER BY started_at_ms, seq",
    )
    .bind(project)
    .bind(from)
    .fetch_all(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    let mut moved = 0;
    for row in turns {
        let turn: String = row.try_get("turn_id").map_err(|e| e.to_string())?;
        let summary: String = row.try_get("prompt_summary").map_err(|e| e.to_string())?;
        let started: i64 = row.try_get("started_at_ms").map_err(|e| e.to_string())?;
        let known: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM ax_session_turn
             WHERE project_id = ?1 AND session_id = ?2
               AND (turn_id = ?3 OR (prompt_summary = ?4 AND ABS(started_at_ms - ?5) < ?6))",
        )
        .bind(project)
        .bind(into)
        .bind(&turn)
        .bind(&summary)
        .bind(started)
        .bind(window)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
        if known > 0 {
            sqlx::query(
                "DELETE FROM ax_session_turn WHERE project_id = ?1 AND session_id = ?2 AND turn_id = ?3",
            )
            .bind(project)
            .bind(from)
            .bind(&turn)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
            continue;
        }
        sqlx::query(
            "UPDATE ax_session_turn SET session_id = ?2,
               seq = (SELECT COALESCE(MAX(seq), 0) + 1 FROM ax_session_turn
                      WHERE project_id = ?1 AND session_id = ?2)
             WHERE project_id = ?1 AND session_id = ?3 AND turn_id = ?4",
        )
        .bind(project)
        .bind(into)
        .bind(from)
        .bind(&turn)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
        moved += 1;
    }
    // The imported transcript joins the session's conversation, or becomes it.
    let conversation = |session: &str| {
        sqlx::query_scalar::<_, String>(
            "SELECT conversation FROM ax_durable_scope WHERE project = ?1 AND session = ?2",
        )
        .bind(project.to_string())
        .bind(session.to_string())
    };
    let from_conv = conversation(from)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    let into_conv = conversation(into)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    if let Some(from_conv) = from_conv {
        match into_conv {
            Some(into_conv) => {
                sqlx::query(
                    "UPDATE ax_durable_entry SET conversation_id = ?1 WHERE conversation_id = ?2",
                )
                .bind(&into_conv)
                .bind(&from_conv)
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
                sqlx::query("DELETE FROM ax_durable_scope WHERE project = ?1 AND session = ?2")
                    .bind(project)
                    .bind(from)
                    .execute(&mut *tx)
                    .await
                    .map_err(|e| e.to_string())?;
            }
            None => {
                sqlx::query(
                    "UPDATE ax_durable_scope SET session = ?3 WHERE project = ?1 AND session = ?2",
                )
                .bind(project)
                .bind(from)
                .bind(into)
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
            }
        }
    }
    sqlx::query(
        "UPDATE ax_session SET
           title = COALESCE(title, (SELECT title FROM ax_session WHERE project_id = ?1 AND session_id = ?3)),
           external_chat_id = COALESCE(external_chat_id, ?4),
           created_at_ms = MIN(created_at_ms, (SELECT created_at_ms FROM ax_session WHERE project_id = ?1 AND session_id = ?3)),
           updated_at_ms = MAX(updated_at_ms, (SELECT updated_at_ms FROM ax_session WHERE project_id = ?1 AND session_id = ?3))
         WHERE project_id = ?1 AND session_id = ?2",
    )
    .bind(project)
    .bind(into)
    .bind(from)
    .bind(chat)
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM ax_session WHERE project_id = ?1 AND session_id = ?2")
        .bind(project)
        .bind(from)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(moved)
}

/// Where a recovered session began, judged from where it was found: CLI turn snapshots
/// mean the CLI, MCP call index or notes mean an MCP chat. `origin` says it was recovered.
fn recovered_source(found_in: &[String]) -> &'static str {
    let has = |name: &str| found_in.iter().any(|f| f == name);
    if has("cli-turns") {
        "cli"
    } else if has("mcp-index") || has("notes") {
        "mcp"
    } else {
        "recovered"
    }
}

/// `<project>/.ax/backups` for a project, the home store's `backups` folder otherwise.
fn backup_dir(root: &Path) -> PathBuf {
    if crate::project_store::active_store_path(root).is_some() {
        return crate::project_store::backups_dir(root);
    }
    usage_db_path()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("backups")
}

fn short_hash(text: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(text.as_bytes());
    digest.iter().take(4).map(|b| format!("{b:02x}")).collect()
}

/// Copy this project's registry rows to a new database file before repair writes.
async fn backup_registry(
    usage: &SqlitePool,
    root: &Path,
    project: &str,
    run_id: &str,
) -> Result<PathBuf, String> {
    let dir = backup_dir(root);
    std::fs::create_dir_all(&dir).map_err(|e| format!("backup folder {}: {e}", dir.display()))?;
    let path = dir.join(format!("sessions-{}-{run_id}.db", short_hash(project)));
    if path.exists() {
        return Err(format!("backup {} already exists", path.display()));
    }
    let mut conn = usage.acquire().await.map_err(|e| e.to_string())?;
    sqlx::query("ATTACH DATABASE ?1 AS ax_backup")
        .bind(path.to_string_lossy().into_owned())
        .execute(&mut *conn)
        .await
        .map_err(|e| e.to_string())?;
    let copied = async {
        for table in ["ax_session", "ax_session_turn"] {
            // Fixed table names from the list above; the project is bound.
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "CREATE TABLE ax_backup.{table} AS SELECT * FROM main.{table} WHERE project_id = ?1"
            )))
            .bind(project)
            .execute(&mut *conn)
            .await
            .map_err(|e| e.to_string())?;
        }
        Ok::<(), String>(())
    }
    .await;
    let detached = sqlx::query("DETACH DATABASE ax_backup")
        .execute(&mut *conn)
        .await
        .map_err(|e| e.to_string());
    copied?;
    detached?;
    Ok(path)
}

/// What `ax sessions repair` may do beyond registering what is missing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RepairOptions {
    /// Only report what would change.
    pub dry_run: bool,
    /// Fail CLI turns left open for more than 6 hours (`interrupted-turn`).
    pub close_stale: bool,
    /// Clear a finished turn's reference to a memory that is gone from the
    /// vault (`turn-memory-missing`).
    pub drop_dangling: bool,
}

/// Apply what doctor plans. With `dry_run`, only report. Returns the report of the
/// run, with `remaining` set to what a fresh doctor still reports afterwards.
pub async fn session_repair(
    root: &Path,
    project_db: Option<&SqlitePool>,
    dry_run: bool,
) -> Result<RecoveryReport, String> {
    session_repair_with_options(
        root,
        project_db,
        RepairOptions {
            dry_run,
            ..RepairOptions::default()
        },
    )
    .await
}

/// [`session_repair`] with the opt-in clean-ups of [`RepairOptions`].
pub async fn session_repair_with_options(
    root: &Path,
    project_db: Option<&SqlitePool>,
    options: RepairOptions,
) -> Result<RecoveryReport, String> {
    let usage = crate::project_store::open_project_pool(root)
        .await
        .map_err(|e| e.to_string())?;
    repair_with_options(&usage, root, project_db, options).await
}

#[cfg(test)]
pub(crate) async fn repair_with(
    usage: &SqlitePool,
    root: &Path,
    project_db: Option<&SqlitePool>,
    dry_run: bool,
) -> Result<RecoveryReport, String> {
    repair_with_options(
        usage,
        root,
        project_db,
        RepairOptions {
            dry_run,
            ..RepairOptions::default()
        },
    )
    .await
}

/// Gives the findings the opt-in actions `options` asks for.
fn plan_cleanups(report: &mut RecoveryReport, options: RepairOptions) {
    for f in &mut report.findings {
        let Some(turn) = f.turn_id.clone() else {
            continue;
        };
        if f.action.is_some() {
            continue;
        }
        f.action = match f.kind.as_str() {
            "interrupted-turn" if options.close_stale => Some(RecoveryAction::FailStaleTurn {
                session_id: f.session_id.clone(),
                turn_id: turn,
            }),
            "turn-memory-missing" if options.drop_dangling => {
                Some(RecoveryAction::DropDanglingMemory {
                    session_id: f.session_id.clone(),
                    turn_id: turn,
                })
            }
            _ => None,
        };
    }
    report.actions = report
        .findings
        .iter()
        .filter(|f| f.action.is_some())
        .count();
}

pub(crate) async fn repair_with_options(
    usage: &SqlitePool,
    root: &Path,
    project_db: Option<&SqlitePool>,
    options: RepairOptions,
) -> Result<RecoveryReport, String> {
    let dry_run = options.dry_run;
    let mut report = doctor_with(usage, root, project_db).await?;
    plan_cleanups(&mut report, options);
    report.dry_run = dry_run;
    let actions = report.planned();
    if dry_run || actions.is_empty() {
        report.remaining = Some(report.findings.len());
        return Ok(report);
    }
    let project = report.project_id.clone();
    let started = now_ms();
    let run_id = format!("{started}-{}", short_hash(&format!("{project}{started}")));
    report.backup_path = Some(
        backup_registry(usage, root, &project, &run_id)
            .await?
            .display()
            .to_string(),
    );
    report.run_id = Some(run_id.clone());

    let mut applied = 0;
    // Sessions first, so turns attach to registered sessions with their original dates.
    for action in &actions {
        if let RecoveryAction::RegisterSession {
            session_id,
            created_at_ms,
            agent,
            title,
            found_in,
        } = action
        {
            register_session_with(
                usage,
                &project,
                RegisterSession {
                    session_id: session_id.clone(),
                    source: recovered_source(found_in).into(),
                    agent: agent.clone(),
                    title: title.clone(),
                    at_ms: Some(*created_at_ms),
                    origin: Some("recovered".into()),
                    ..RegisterSession::default()
                },
            )
            .await?;
            applied += 1;
        }
    }
    // Turns in the order they started, so sequence numbers follow time.
    let mut turns: Vec<&RecoveryAction> = actions
        .iter()
        .filter(|a| matches!(a, RecoveryAction::AddTurn { .. }))
        .collect();
    turns.sort_by_key(|a| match a {
        RecoveryAction::AddTurn { started_at_ms, .. } => *started_at_ms,
        _ => 0,
    });
    for action in turns {
        if let RecoveryAction::AddTurn {
            session_id,
            turn_id,
            state,
            prompt,
            memory_id,
            started_at_ms,
            ended_at_ms,
        } = action
        {
            record_turn_start_with(
                usage,
                &project,
                TurnStart {
                    source_dir: None,
                    session_id: session_id.clone(),
                    turn_id: turn_id.clone(),
                    prompt: prompt.clone(),
                    source: "cli".into(),
                    started_at_ms: *started_at_ms,
                    origin: Some("recovered".into()),
                    ..TurnStart::default()
                },
            )
            .await?;
            if state != "open" {
                record_turn_end_with(
                    usage,
                    &project,
                    session_id,
                    turn_id,
                    state,
                    memory_id.as_deref(),
                    ended_at_ms.unwrap_or(*started_at_ms),
                )
                .await?;
            }
            applied += 1;
        }
    }
    for action in &actions {
        if let RecoveryAction::UpdateTurn {
            session_id,
            turn_id,
            state,
            memory_id,
            ended_at_ms,
        } = action
        {
            record_turn_end_with(
                usage,
                &project,
                session_id,
                turn_id,
                state,
                memory_id.as_deref(),
                *ended_at_ms,
            )
            .await?;
            applied += 1;
        }
    }
    // Opt-in clean-ups, after the turns above exist in the registry.
    for action in &actions {
        match action {
            RecoveryAction::FailStaleTurn {
                session_id,
                turn_id,
            } => {
                crate::turn_lifecycle::turn_fail(
                    root,
                    session_id,
                    turn_id,
                    "closed by ax sessions repair --close-stale: open for more than 6 hours",
                )
                .await?;
                // turn_fail updates the registry too; this covers a registry it could not open.
                record_turn_end_with(
                    usage,
                    &project,
                    session_id,
                    turn_id,
                    "failed",
                    None,
                    now_ms(),
                )
                .await?;
                applied += 1;
            }
            RecoveryAction::DropDanglingMemory {
                session_id,
                turn_id,
            } => {
                let old = crate::turn_lifecycle::clear_snapshot_memory(root, session_id, turn_id)?;
                if let Some(old) = old {
                    sqlx::query(
                        "UPDATE ax_session_turn SET memory_id = NULL
                         WHERE project_id = ?1 AND session_id = ?2 AND turn_id = ?3 AND memory_id = ?4",
                    )
                    .bind(&project)
                    .bind(session_id)
                    .bind(turn_id)
                    .bind(&old)
                    .execute(usage)
                    .await
                    .map_err(|e| e.to_string())?;
                }
                applied += 1;
            }
            _ => {}
        }
    }
    // Merges last: the turns repair added above may belong to a merged session.
    for action in &actions {
        if let RecoveryAction::MergeSession {
            session_id,
            into,
            chat_id,
        } = action
        {
            merge_session(usage, &project, session_id, into, chat_id).await?;
            applied += 1;
        }
    }
    report.applied = applied;

    let report_json = serde_json::to_string(&report).map_err(|e| e.to_string())?;
    sqlx::query(
        "INSERT INTO ax_session_migration
           (project_id, run_id, version, started_at_ms, finished_at_ms, backup_path, report_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )
    .bind(&project)
    .bind(&run_id)
    .bind(REPAIR_VERSION)
    .bind(started)
    .bind(now_ms())
    .bind(&report.backup_path)
    .bind(report_json)
    .execute(usage)
    .await
    .map_err(|e| e.to_string())?;

    let after = doctor_with(usage, root, project_db).await?;
    report.remaining = Some(after.findings.len());
    // Sanity: every session repair registered can be read back.
    for action in &actions {
        if let RecoveryAction::RegisterSession { session_id, .. } = action {
            if get_session_with(usage, &project, session_id)
                .await?
                .is_none()
            {
                return Err(format!(
                    "repair registered {session_id} but cannot read it back"
                ));
            }
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    #[test]
    fn recovered_source_follows_the_evidence() {
        let v = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            super::recovered_source(&v(&["activity", "cli-turns"])),
            "cli"
        );
        assert_eq!(super::recovered_source(&v(&["notes"])), "mcp");
        assert_eq!(super::recovered_source(&v(&["durable"])), "recovered");
    }

    use super::*;
    use crate::store::UsageDbEnv;

    fn write_snapshot(
        root: &Path,
        session: &str,
        turn: &str,
        state: &str,
        started: i64,
        memory: Option<&str>,
    ) {
        let dir = root.join(".ax").join("cli-turns").join(session);
        std::fs::create_dir_all(&dir).unwrap();
        let snap = serde_json::json!({
            "turn_id": turn,
            "session_id": session,
            "project_id": project_scope(root),
            "prompt": format!("prompt of {turn}"),
            "state": state,
            "started_at_ms": started,
            "head": null,
            "events": [],
            "decisions": [],
            "files": [],
            "symbols": [],
            "outcome": null,
            "memory_id": memory,
            "finish_receipt": null
        });
        std::fs::write(dir.join(format!("{turn}.json")), snap.to_string()).unwrap();
    }

    #[tokio::test]
    async fn a_deleted_session_is_not_found_again_from_what_it_left_behind() {
        let _env = UsageDbEnv::new().await;
        let usage = open_pool().await.unwrap();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write_snapshot(root, "axs_gone", "trn_1", "finished", 1_000, None);
        write_snapshot(root, "axs_kept", "trn_1", "finished", 2_000, None);
        sqlx::query(
            "INSERT INTO ax_session_deleted (project_id, session_id, deleted_at_ms) VALUES (?1, 'axs_gone', 5000)",
        )
        .bind(crate::project_scope(root))
        .execute(&usage)
        .await
        .unwrap();
        let doctor = doctor_with(&usage, root, None).await.unwrap();
        let unregistered: Vec<&str> = doctor
            .findings
            .iter()
            .filter(|f| f.kind == "unregistered-session")
            .map(|f| f.session_id.as_str())
            .collect();
        assert_eq!(unregistered, vec!["axs_kept"]);
        assert!(doctor.findings.iter().all(|f| f.session_id != "axs_gone"));
    }

    #[tokio::test]
    async fn repair_recovers_historical_sessions_once_and_keeps_their_times() {
        let _env = UsageDbEnv::new().await;
        let usage = open_pool().await.unwrap();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write_snapshot(root, "axs_old", "trn_1", "finished", 1_000, Some("turn-a"));
        write_snapshot(root, "axs_old", "trn_2", "failed", 2_000, None);
        write_snapshot(root, "axs_old", "trn_3", "open", 3_000, None);
        // A snapshot stored under the wrong session is reported, never imported.
        write_snapshot(root, "axs_other", "trn_x", "finished", 4_000, None);
        let wrong = root.join(".ax/cli-turns/axs_other/trn_x.json");
        let text = std::fs::read_to_string(&wrong)
            .unwrap()
            .replace("\"axs_other\"", "\"axs_elsewhere\"");
        std::fs::write(&wrong, text).unwrap();

        let doctor = doctor_with(&usage, root, None).await.unwrap();
        assert_eq!(doctor.snapshots_scanned, 4);
        assert!(doctor
            .findings
            .iter()
            .any(|f| f.kind == "snapshot-conflict"));
        assert!(doctor
            .findings
            .iter()
            .any(|f| f.kind == "unregistered-session" && f.session_id == "axs_old"));
        assert_eq!(
            doctor
                .findings
                .iter()
                .filter(|f| f.kind == "unregistered-turn")
                .count(),
            3
        );

        let dry = repair_with(&usage, root, None, true).await.unwrap();
        assert_eq!(dry.applied, 0);
        assert!(get_session_with(&usage, &project_scope(root), "axs_old")
            .await
            .unwrap()
            .is_none());

        let first = repair_with(&usage, root, None, false).await.unwrap();
        assert!(first.applied >= 4, "{first:?}");
        assert!(first
            .backup_path
            .as_deref()
            .is_some_and(|p| Path::new(p).is_file()));
        let session = get_session_with(&usage, &project_scope(root), "axs_old")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(session.created_at_ms, 1_000, "original time kept");
        assert_eq!(session.origin, "recovered");
        assert_eq!(session.turn_count, 3);
        let turns = session_turns_with(&usage, &project_scope(root), "axs_old")
            .await
            .unwrap();
        assert_eq!(
            turns
                .iter()
                .map(|t| (t.turn_id.as_str(), t.seq, t.state.as_str()))
                .collect::<Vec<_>>(),
            [
                ("trn_1", 1, "finished"),
                ("trn_2", 2, "failed"),
                ("trn_3", 3, "open")
            ]
        );
        assert_eq!(turns[0].memory_id.as_deref(), Some("turn-a"));

        let second = repair_with(&usage, root, None, false).await.unwrap();
        assert_eq!(second.applied, 0, "a second repair changes nothing");
        assert!(second.backup_path.is_none());
        let again = session_turns_with(&usage, &project_scope(root), "axs_old")
            .await
            .unwrap();
        assert_eq!(again.len(), 3, "no duplicates");
        // Only the conflict is left.
        assert!(second.findings.iter().all(|f| f.action.is_none()));
    }

    async fn vault_with(ids: &[&str]) -> SqlitePool {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::query(
            "CREATE TABLE memories (id TEXT PRIMARY KEY, kind TEXT, session_id TEXT, created_at INTEGER)",
        )
        .execute(&pool)
        .await
        .unwrap();
        for id in ids {
            sqlx::query("INSERT INTO memories VALUES (?1, 'turn', '', 1)")
                .bind(*id)
                .execute(&pool)
                .await
                .unwrap();
        }
        pool
    }

    #[tokio::test]
    async fn close_stale_and_drop_dangling_clean_up_only_when_asked() {
        let _env = UsageDbEnv::new().await;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let project = project_scope(root);
        let long_ago = now_ms() - INTERRUPTED_AFTER_MS - 60_000;
        write_snapshot(root, "axs_s", "trn_open", "open", long_ago, None);
        write_snapshot(
            root,
            "axs_s",
            "trn_done",
            "finished",
            long_ago,
            Some("gone"),
        );
        write_snapshot(
            root,
            "axs_s",
            "trn_kept",
            "finished",
            long_ago,
            Some("kept"),
        );
        // The store `ax turn fail` writes to, as in production.
        let usage = crate::project_store::open_project_pool(root).await.unwrap();
        let vault = vault_with(&["kept"]).await;

        // Plain repair registers the session and turns, and leaves both findings.
        let plain = repair_with(&usage, root, Some(&vault), false)
            .await
            .unwrap();
        let kinds = |r: &RecoveryReport| {
            let mut k: Vec<String> = r.findings.iter().map(|f| f.kind.clone()).collect();
            k.sort();
            k
        };
        assert!(kinds(&plain).contains(&"interrupted-turn".to_string()));
        assert!(kinds(&plain).contains(&"turn-memory-missing".to_string()));
        let after_plain = doctor_with(&usage, root, Some(&vault)).await.unwrap();
        assert_eq!(after_plain.findings.len(), 2, "{after_plain:?}");

        // A dry run plans both clean-ups and writes nothing.
        let options = RepairOptions {
            dry_run: true,
            close_stale: true,
            drop_dangling: true,
        };
        let dry = repair_with_options(&usage, root, Some(&vault), options)
            .await
            .unwrap();
        assert_eq!(dry.actions, 2);
        assert_eq!(dry.applied, 0);
        assert!(dry.planned().iter().any(
            |a| matches!(a, RecoveryAction::FailStaleTurn { turn_id, .. } if turn_id == "trn_open")
        ));
        assert!(dry.planned().iter().any(|a| matches!(a, RecoveryAction::DropDanglingMemory { turn_id, .. } if turn_id == "trn_done")));
        let turns = session_turns_with(&usage, &project, "axs_s").await.unwrap();
        assert!(turns
            .iter()
            .any(|t| t.turn_id == "trn_open" && t.state == "open"));

        let applied = repair_with_options(
            &usage,
            root,
            Some(&vault),
            RepairOptions {
                dry_run: false,
                ..options
            },
        )
        .await
        .unwrap();
        assert_eq!(applied.applied, 2, "{applied:?}");
        let left = doctor_with(&usage, root, Some(&vault)).await.unwrap();
        assert_eq!(applied.remaining, Some(0), "{left:?}");
        let turns = session_turns_with(&usage, &project, "axs_s").await.unwrap();
        let by = |id: &str| turns.iter().find(|t| t.turn_id == id).unwrap();
        assert_eq!(by("trn_open").state, "failed");
        assert_eq!(by("trn_done").state, "finished");
        assert_eq!(by("trn_done").memory_id, None, "dangling reference cleared");
        assert_eq!(by("trn_kept").memory_id.as_deref(), Some("kept"));
        let snap: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(root.join(".ax/cli-turns/axs_s/trn_done.json")).unwrap(),
        )
        .unwrap();
        assert!(snap["memory_id"].is_null());
        // Nothing left; a second run changes nothing.
        let again = repair_with_options(
            &usage,
            root,
            Some(&vault),
            RepairOptions {
                dry_run: false,
                ..options
            },
        )
        .await
        .unwrap();
        assert_eq!(again.applied, 0);
    }

    #[tokio::test]
    async fn a_deleted_session_stays_deleted() {
        let _env = UsageDbEnv::new().await;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let project = project_scope(root);
        write_snapshot(root, "axs_probe", "trn_1", "finished", 1_000, None);
        let usage = crate::project_store::open_project_pool(root).await.unwrap();
        repair_with(&usage, root, None, false).await.unwrap();
        assert!(get_session_with(&usage, &project, "axs_probe")
            .await
            .unwrap()
            .is_some());

        assert!(crate::session_registry::delete_session(root, "axs_probe")
            .await
            .unwrap());
        // Doctor and repair no longer bring it back from its snapshot.
        let doctor = doctor_with(&usage, root, None).await.unwrap();
        assert!(
            doctor.findings.iter().all(|f| f.session_id != "axs_probe"),
            "{doctor:?}"
        );
        repair_with(&usage, root, None, false).await.unwrap();
        assert!(get_session_with(&usage, &project, "axs_probe")
            .await
            .unwrap()
            .is_none());
        // The next call of the chat does not register it again.
        let err = register_session_with(
            &usage,
            &project,
            RegisterSession {
                session_id: "axs_probe".into(),
                source: "mcp".into(),
                ..RegisterSession::default()
            },
        )
        .await
        .unwrap_err();
        assert!(err.contains("was deleted"), "{err}");
        assert!(
            crate::session_registry::is_session_deleted(root, "axs_probe")
                .await
                .unwrap()
        );

        // Undelete: repair recovers it again.
        assert!(crate::session_registry::undelete_session(root, "axs_probe")
            .await
            .unwrap());
        assert!(
            !crate::session_registry::undelete_session(root, "axs_probe")
                .await
                .unwrap()
        );
        repair_with(&usage, root, None, false).await.unwrap();
        assert!(get_session_with(&usage, &project, "axs_probe")
            .await
            .unwrap()
            .is_some());
    }

    #[tokio::test]
    async fn a_lost_registry_update_is_reconciled_from_the_snapshot() {
        let _env = UsageDbEnv::new().await;
        let usage = open_pool().await.unwrap();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let project = project_scope(root);
        // Begin reached the registry; the crash came before finish did.
        record_turn_start_with(
            &usage,
            &project,
            TurnStart {
                source_dir: None,
                session_id: "axs_c".into(),
                turn_id: "trn_1".into(),
                prompt: "work".into(),
                source: "cli".into(),
                started_at_ms: 5_000,
                ..TurnStart::default()
            },
        )
        .await
        .unwrap();
        write_snapshot(root, "axs_c", "trn_1", "finished", 5_000, Some("turn-z"));
        let doctor = doctor_with(&usage, root, None).await.unwrap();
        assert!(doctor
            .findings
            .iter()
            .any(|f| f.kind == "turn-state-mismatch"));
        repair_with(&usage, root, None, false).await.unwrap();
        let turns = session_turns_with(&usage, &project, "axs_c").await.unwrap();
        assert_eq!(turns[0].state, "finished");
        assert_eq!(turns[0].memory_id.as_deref(), Some("turn-z"));
        let clean = doctor_with(&usage, root, None).await.unwrap();
        assert_eq!(clean.actions, 0);
    }

    #[tokio::test]
    async fn repair_merges_an_imported_copy_of_a_hooked_chat() {
        let _env = UsageDbEnv::new().await;
        let usage = open_pool().await.unwrap();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let project = project_scope(root);
        let turn = |session: &str, id: &str, prompt: &str, at: i64| TurnStart {
            session_id: session.into(),
            turn_id: id.into(),
            prompt: prompt.into(),
            source: "cli".into(),
            started_at_ms: at,
            ..TurnStart::default()
        };
        // The hook's session of chat c-1, with one request.
        register_session_with(
            &usage,
            &project,
            RegisterSession {
                session_id: "copilot-c-1".into(),
                source: "cli".into(),
                external_chat_id: Some("c-1".into()),
                at_ms: Some(10_000),
                ..RegisterSession::default()
            },
        )
        .await
        .unwrap();
        record_turn_start_with(
            &usage,
            &project,
            turn("copilot-c-1", "hook-1", "Fix the footer", 10_000),
        )
        .await
        .unwrap();
        // The import's copy: the same request, and one the hook never saw.
        register_session_with(
            &usage,
            &project,
            RegisterSession {
                session_id: "cpl_c-1".into(),
                source: "import:copilot-cli".into(),
                title: Some("Footer work".into()),
                at_ms: Some(9_000),
                origin: Some("recovered".into()),
                ..RegisterSession::default()
            },
        )
        .await
        .unwrap();
        record_turn_start_with(
            &usage,
            &project,
            turn("cpl_c-1", "cpl_e1", "Fix the footer", 10_500),
        )
        .await
        .unwrap();
        record_turn_start_with(
            &usage,
            &project,
            turn("cpl_c-1", "cpl_e2", "Now the header", 20_000),
        )
        .await
        .unwrap();
        let conversation = crate::durable::project_conversation(&usage, root, "cpl_c-1")
            .await
            .unwrap();
        crate::durable::append_entry_at(&usage, &conversation, "user", "Now the header", 20_000)
            .await
            .unwrap();

        let doctor = doctor_with(&usage, root, None).await.unwrap();
        let found: Vec<_> = doctor
            .findings
            .iter()
            .filter(|f| f.kind == "duplicate-chat-session")
            .collect();
        assert_eq!(found.len(), 1, "{:?}", doctor.findings);
        assert_eq!(found[0].session_id, "cpl_c-1");

        repair_with(&usage, root, None, false).await.unwrap();
        let count = |sql: &'static str| {
            let usage = usage.clone();
            async move {
                sqlx::query_scalar::<_, i64>(sql)
                    .fetch_one(&usage)
                    .await
                    .unwrap()
            }
        };
        assert_eq!(
            count("SELECT COUNT(*) FROM ax_session WHERE session_id = 'cpl_c-1'").await,
            0
        );
        assert_eq!(
            count("SELECT COUNT(*) FROM ax_session_turn WHERE session_id = 'copilot-c-1'").await,
            2
        );
        let title: Option<String> =
            sqlx::query_scalar("SELECT title FROM ax_session WHERE session_id = 'copilot-c-1'")
                .fetch_one(&usage)
                .await
                .unwrap();
        // The hook's session keeps its own title (its first request).
        assert_eq!(title.as_deref(), Some("Fix the footer"));
        assert_eq!(
            count("SELECT COUNT(*) FROM ax_durable_scope WHERE session = 'copilot-c-1'").await,
            1
        );
        // A second doctor finds nothing left to merge.
        let again = doctor_with(&usage, root, None).await.unwrap();
        assert!(!again
            .findings
            .iter()
            .any(|f| f.kind == "duplicate-chat-session"));
    }
}

//! Import of offline spool events (`.ax/offline`) into the memory vault.
//!
//! [`DbImporter`] implements [`ax_offline::Importer`] over this database. Each
//! application writes its `offline_applied` row in the same transaction as
//! the memory change, so a crash never leaves a memory without its record
//! (or the reverse), and a second delivery of the same event is recognised.
//!
//! Applied here: `memory.created`, `decision.recorded`, `lesson.learned`,
//! `test.result`, `error.recorded` (new memories whose id is the event id)
//! and `memory.updated` (with an optional revision check). `memory.deleted`
//! is destructive and always becomes a conflict for an authorized
//! resolution. Session, turn, spec, plan and context events wait in
//! `pending/` with reason `importer_unavailable` until Phase E applies them.
//!
//! [`sync_offline`] is the bounded entry point for triggers (startup,
//! preflight, recovery of a transport, session boundaries).

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use ax_offline::{
    AppliedRecord, Decision, EventType, ImportError, Importer, Limits, RunOptions, RunReport,
    Spool, SpoolDir, Validated,
};
use serde_json::Value;
use sqlx::SqlitePool;

use ax_utils::errors::AxError;

use crate::store::{now_ms_pub, retry_locked, write_derived_columns};
use crate::types::MemoryRow;

/// `source` of memories created from offline events. Trusted like `ax
/// remember`: the spool is inside the project's ignored `.ax` folder and is
/// written by the project's own agents.
pub const OFFLINE_SOURCE: &str = "offline";

/// Key in `project_metadata` holding this database's offline project id.
const PROJECT_ID_KEY: &str = "offline_project_id";

/// Kinds an offline `memory.created` may ask for. Recall-only and
/// system-written kinds (turn, doc, git, policy) are not accepted from files.
const WRITABLE_KINDS: &[&str] = &[
    "decision",
    "bug_fix",
    "architecture",
    "convention",
    "note",
    "lesson",
];

/// The project id offline events must carry for this database, created once.
pub async fn project_identity(pool: &SqlitePool) -> Result<String, AxError> {
    let fresh = uuid::Uuid::new_v4().to_string();
    sqlx::query(
        "INSERT OR IGNORE INTO project_metadata (key, value, updated_at) VALUES (?, ?, ?)",
    )
    .bind(PROJECT_ID_KEY)
    .bind(&fresh)
    .bind(now_ms_pub())
    .execute(pool)
    .await
    .map_err(|e| crate::store::db_err_pub(pool, e))?;
    sqlx::query_scalar("SELECT value FROM project_metadata WHERE key = ?")
        .bind(PROJECT_ID_KEY)
        .fetch_one(pool)
        .await
        .map_err(|e| crate::store::db_err_pub(pool, e))
}

/// Applies offline events to the memory vault of one database.
pub struct DbImporter<'a> {
    pool: &'a SqlitePool,
}

impl<'a> DbImporter<'a> {
    pub fn new(pool: &'a SqlitePool) -> Self {
        Self { pool }
    }
}

fn store_error(e: impl std::fmt::Display) -> ImportError {
    ImportError::new(e.to_string())
}

fn text(payload: &Value, key: &str) -> Option<String> {
    payload
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn list(payload: &Value, key: &str) -> Vec<String> {
    payload
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// A new memory built from one event, before it is written.
struct NewMemory {
    row: MemoryRow,
    triggers: Vec<String>,
}

fn new_memory(event: &Validated) -> Option<NewMemory> {
    let payload = &event.event.payload;
    let mut tags = list(payload, "tags");
    let (kind, title, body) = match event.event_type {
        EventType::MemoryCreated => {
            let kind = text(payload, "kind")
                .filter(|k| WRITABLE_KINDS.contains(&k.as_str()))
                .unwrap_or_else(|| "note".into());
            (kind, text(payload, "title"), text(payload, "body")?)
        }
        EventType::DecisionRecorded => {
            ("decision".into(), text(payload, "title"), text(payload, "body")?)
        }
        EventType::LessonLearned => ("lesson".into(), text(payload, "title"), text(payload, "body")?),
        EventType::TestResult => {
            let command = text(payload, "command")?;
            let status = text(payload, "status")?;
            tags.push("test-result".into());
            let mut body = format!("`{command}`: {status}");
            if let Some(summary) = text(payload, "summary") {
                body.push_str("\n\n");
                body.push_str(&summary);
            }
            ("note".into(), Some(format!("Test {status}: {command}")), body)
        }
        EventType::ErrorRecorded => {
            tags.push("error".into());
            ("note".into(), None, text(payload, "message")?)
        }
        _ => return None,
    };
    tags.push("offline".into());
    tags.sort();
    tags.dedup();
    let title = title.unwrap_or_else(|| body.lines().next().unwrap_or("").chars().take(120).collect());
    let now = now_ms_pub();
    Some(NewMemory {
        row: MemoryRow {
            id: event.event.event_id.clone(),
            tier: crate::brain::tier_for_kind(&kind).into(),
            kind,
            title,
            body,
            tags,
            files: list(payload, "files"),
            confidence: 1.0,
            source: OFFLINE_SOURCE.into(),
            enabled: true,
            created_at: now,
            updated_at: now,
        },
        triggers: list(payload, "triggers"),
    })
}

/// `expected_updated_at` as milliseconds: a decimal number or an RFC 3339
/// time.
fn parse_revision(value: &str) -> Option<i64> {
    value.parse::<i64>().ok().or_else(|| {
        chrono::DateTime::parse_from_rfc3339(value)
            .ok()
            .map(|t| t.timestamp_millis())
    })
}

enum TxOutcome {
    Applied,
    /// An `offline_applied` row exists for this event id, with this hash.
    Recorded(String, String),
    Conflict(&'static str),
}

async fn recorded(
    conn: &mut sqlx::SqliteConnection,
    event_id: &str,
) -> Result<Option<(String, String)>, sqlx::Error> {
    sqlx::query_as("SELECT content_hash, canonical_ids FROM offline_applied WHERE event_id = ?")
        .bind(event_id)
        .fetch_optional(conn)
        .await
}

async fn record_applied(
    conn: &mut sqlx::SqliteConnection,
    event: &Validated,
    canonical: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO offline_applied (event_id, content_hash, event_type, project_id, stream_id, sequence, canonical_ids, applied_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&event.event.event_id)
    .bind(&event.content_hash)
    .bind(&event.event.event_type)
    .bind(&event.event.project_id)
    .bind(&event.event.stream_id)
    .bind(i64::try_from(event.event.sequence).unwrap_or(i64::MAX))
    .bind(canonical)
    .bind(now_ms_pub())
    .execute(conn)
    .await?;
    Ok(())
}

async fn insert_tx(
    pool: &SqlitePool,
    event: &Validated,
    row: &MemoryRow,
    embedding: &[u8],
    canonical: &str,
) -> Result<TxOutcome, sqlx::Error> {
    // IMMEDIATE takes the write lock first, so a concurrent worker waits
    // instead of failing when its read snapshot turns out stale.
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    if let Some((hash, ids)) = recorded(&mut tx, &event.event.event_id).await? {
        return Ok(TxOutcome::Recorded(hash, ids));
    }
    let taken: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM memories WHERE id = ?1 UNION ALL SELECT 1 FROM memory_tombstones WHERE memory_id = ?1 LIMIT 1",
    )
    .bind(&row.id)
    .fetch_optional(&mut *tx)
    .await?;
    if taken.is_some() {
        return Ok(TxOutcome::Conflict("memory_id_taken"));
    }
    let tags = serde_json::to_string(&row.tags).unwrap_or_else(|_| "[]".into());
    let files = serde_json::to_string(&row.files).unwrap_or_else(|_| "[]".into());
    sqlx::query(
        r#"INSERT INTO memories (id, kind, title, body, tags, files, confidence, source, created_at, updated_at, embedding, enabled, status, session_id, turn_id)
           VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 1, ?, ?, ?)"#,
    )
    .bind(&row.id)
    .bind(&row.kind)
    .bind(&row.title)
    .bind(&row.body)
    .bind(&tags)
    .bind(&files)
    .bind(row.confidence)
    .bind(&row.source)
    .bind(row.created_at)
    .bind(row.updated_at)
    .bind(embedding)
    .bind(crate::store::content_status(row))
    .bind(event.event.session_id.as_deref().unwrap_or(""))
    .bind(event.event.turn_id.as_deref().unwrap_or(""))
    .execute(&mut *tx)
    .await?;
    write_derived_columns(&mut *tx, row).await?;
    record_applied(&mut tx, event, canonical).await?;
    tx.commit().await?;
    Ok(TxOutcome::Applied)
}

async fn update_tx(
    pool: &SqlitePool,
    event: &Validated,
    memory_id: &str,
    expected: Option<i64>,
    title: Option<&str>,
    body: Option<&str>,
    canonical: &str,
) -> Result<TxOutcome, sqlx::Error> {
    // IMMEDIATE takes the write lock first, so a concurrent worker waits
    // instead of failing when its read snapshot turns out stale.
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    if let Some((hash, ids)) = recorded(&mut tx, &event.event.event_id).await? {
        return Ok(TxOutcome::Recorded(hash, ids));
    }
    let existing = sqlx::query_as::<_, (String, String, String, String, String, i64)>(
        "SELECT kind, title, body, tags, files, updated_at FROM memories WHERE id = ?",
    )
    .bind(memory_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((kind, old_title, old_body, tags, files, updated_at)) = existing else {
        return Ok(TxOutcome::Conflict("memory_not_found"));
    };
    if expected.is_some_and(|e| e != updated_at) {
        return Ok(TxOutcome::Conflict("stale_revision"));
    }
    let row = MemoryRow {
        id: memory_id.to_string(),
        tier: crate::brain::tier_for_kind(&kind).into(),
        kind,
        title: title.map_or(old_title, str::to_string),
        body: body.map_or(old_body, str::to_string),
        tags: serde_json::from_str(&tags).unwrap_or_default(),
        files: serde_json::from_str(&files).unwrap_or_default(),
        confidence: 1.0,
        source: OFFLINE_SOURCE.into(),
        enabled: true,
        created_at: 0,
        updated_at: now_ms_pub().max(updated_at + 1),
    };
    let (vector, model) = crate::embed::embed_labeled(&format!(
        "{} {} {}",
        row.title,
        row.body,
        row.tags.join(" ")
    ));
    sqlx::query(
        "UPDATE memories SET title = ?, body = ?, confidence = 1.0, updated_at = ?, embedding = ?, embedding_model = ? WHERE id = ?",
    )
    .bind(&row.title)
    .bind(&row.body)
    .bind(row.updated_at)
    .bind(crate::embed::embedding_to_blob(&vector))
    .bind(model)
    .bind(memory_id)
    .execute(&mut *tx)
    .await?;
    // Keeps the memory's own source: an offline edit does not change who
    // wrote it. Derived columns follow the new text.
    let source: String = sqlx::query_scalar("SELECT source FROM memories WHERE id = ?")
        .bind(memory_id)
        .fetch_one(&mut *tx)
        .await?;
    write_derived_columns(&mut *tx, &MemoryRow { source, ..row }).await?;
    record_applied(&mut tx, event, canonical).await?;
    tx.commit().await?;
    Ok(TxOutcome::Applied)
}

fn decide(
    outcome: TxOutcome,
    event: &Validated,
    ids: BTreeMap<String, String>,
) -> Decision {
    match outcome {
        TxOutcome::Applied => Decision::Accepted { canonical_ids: ids },
        TxOutcome::Recorded(hash, recorded)
            if hash == event.content_hash || hash == ax_offline::ONLINE_CONTENT_HASH =>
        {
            Decision::AlreadyImported {
                canonical_ids: serde_json::from_str(&recorded).unwrap_or_default(),
            }
        }
        TxOutcome::Recorded(..) => Decision::Conflict {
            reason: "event_id_reused".into(),
        },
        TxOutcome::Conflict(reason) => Decision::Conflict {
            reason: reason.into(),
        },
    }
}

impl Importer for DbImporter<'_> {
    async fn applied(&mut self, event_id: &str) -> Result<Option<AppliedRecord>, ImportError> {
        let row: Option<(String, String)> = retry_locked(|| {
            sqlx::query_as(
                "SELECT content_hash, canonical_ids FROM offline_applied WHERE event_id = ?",
            )
            .bind(event_id)
            .fetch_optional(self.pool)
        })
        .await
        .map_err(store_error)?;
        Ok(row.map(|(content_hash, ids)| AppliedRecord {
            content_hash,
            canonical_ids: serde_json::from_str(&ids).unwrap_or_default(),
        }))
    }

    async fn apply(&mut self, event: &Validated) -> Result<Decision, ImportError> {
        let pool = self.pool;
        match event.event_type {
            EventType::MemoryDeleted => Ok(Decision::Conflict {
                reason: "destructive_change_needs_review".into(),
            }),
            EventType::MemoryUpdated => {
                let payload = &event.event.payload;
                let Some(memory_id) = text(payload, "memory_id") else {
                    return Ok(Decision::Conflict {
                        reason: "memory_not_found".into(),
                    });
                };
                let expected = text(payload, "expected_updated_at");
                let expected_ms = match expected.as_deref().map(parse_revision) {
                    Some(None) => {
                        return Ok(Decision::Conflict {
                            reason: "unreadable_revision".into(),
                        })
                    }
                    Some(Some(ms)) => Some(ms),
                    None => None,
                };
                let title = text(payload, "title");
                let body = text(payload, "body");
                let ids = BTreeMap::from([("memory_id".to_string(), memory_id.clone())]);
                let canonical = serde_json::to_string(&ids).unwrap_or_else(|_| "{}".into());
                let outcome = retry_locked(|| {
                    update_tx(
                        pool,
                        event,
                        &memory_id,
                        expected_ms,
                        title.as_deref(),
                        body.as_deref(),
                        &canonical,
                    )
                })
                .await
                .map_err(store_error)?;
                let applied = matches!(outcome, TxOutcome::Applied);
                if applied {
                    if let Ok(Some(row)) = crate::store::get(pool, &memory_id).await {
                        let _ = crate::brain::register_cues(pool, &row, &[]).await;
                    }
                }
                Ok(decide(outcome, event, ids))
            }
            _ => {
                let Some(new) = new_memory(event) else {
                    return Ok(Decision::Deferred {
                        reason: "importer_unavailable".into(),
                    });
                };
                let (vector, model) = crate::embed::embed_labeled(&format!(
                    "{} {} {}",
                    new.row.title,
                    new.row.body,
                    new.row.tags.join(" ")
                ));
                let embedding = crate::embed::embedding_to_blob(&vector);
                let ids = BTreeMap::from([("memory_id".to_string(), new.row.id.clone())]);
                let canonical = serde_json::to_string(&ids).unwrap_or_else(|_| "{}".into());
                let outcome =
                    retry_locked(|| insert_tx(pool, event, &new.row, &embedding, &canonical))
                        .await
                        .map_err(store_error)?;
                if matches!(outcome, TxOutcome::Applied) {
                    // Enrichment after the commit. A failure here leaves a
                    // stored memory without cues or anchors; it is not a
                    // reason to apply the event again.
                    let _ = crate::brain::stamp_memory(pool, &new.row.id, &new.row.kind, model).await;
                    let _ = crate::brain::register_cues(pool, &new.row, &new.triggers).await;
                    let _ = crate::anchors::auto_attach_memory(pool, &new.row.id).await;
                }
                Ok(decide(outcome, event, ids))
            }
        }
    }
}

/// `ax remember` / `ax_remember` with an operation id (the event id an
/// agent also uses for its offline copy). The memory id is the operation
/// id. A repeat of the same operation returns the stored memory and
/// `replayed = true` instead of a second memory, and a spooled copy of it is
/// later recognised as `already_imported`.
///
/// Not one transaction: a crash between the memory and its
/// `offline_applied` row leaves a memory without the row; a spooled copy of
/// it then becomes a `memory_id_taken` conflict, never a duplicate.
pub async fn remember_operation(
    pool: &SqlitePool,
    operation_id: &str,
    input: crate::RememberInput,
    triggers: &[String],
) -> Result<(MemoryRow, bool), AxError> {
    if !ax_offline::ids::is_valid_event_id(operation_id) {
        return Err(AxError::Other(format!(
            "invalid operation id {operation_id:?}: use letters, digits, '.', '_' or '-', at most 128"
        )));
    }
    if let Some(existing) = crate::store::get(pool, operation_id).await? {
        return Ok((existing, true));
    }
    let row = crate::store::remember_with_id(pool, operation_id.to_string(), input).await?;
    crate::brain::register_cues(pool, &row, triggers).await?;
    let project = project_identity(pool).await?;
    let ids = serde_json::json!({ "memory_id": row.id }).to_string();
    retry_locked(|| {
        sqlx::query(
            "INSERT OR IGNORE INTO offline_applied (event_id, content_hash, event_type, project_id, canonical_ids, applied_at)
             VALUES (?, ?, 'memory.created', ?, ?, ?)",
        )
        .bind(operation_id)
        .bind(ax_offline::ONLINE_CONTENT_HASH)
        .bind(&project)
        .bind(&ids)
        .bind(now_ms_pub())
        .execute(pool)
    })
    .await
    .map_err(|e| crate::store::db_err_pub(pool, e))?;
    Ok((row, false))
}

/// Limits for one automatic sync, so preflight and startup stay fast.
#[derive(Debug, Clone, Copy)]
pub struct SyncBudget {
    pub max_events: usize,
    pub max_duration: Duration,
}

impl SyncBudget {
    /// For preflight: a handful of events, a fraction of a second.
    pub const PREFLIGHT: Self = Self {
        max_events: 25,
        max_duration: Duration::from_millis(250),
    };
    /// For startup and explicit sync: the whole spool, bounded in time.
    pub const FULL: Self = Self {
        max_events: usize::MAX,
        max_duration: Duration::from_secs(60),
    };
}

/// What one automatic sync did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncOutcome {
    /// The project has no `.ax/offline` folder.
    NoSpool,
    /// Nothing was pending or processing.
    Idle,
    /// The manifest names another project than this database; nothing was
    /// imported.
    ProjectMismatch { manifest: String, database: String },
    Ran(RunReport),
}

fn spool_has_work(spool: &Spool) -> bool {
    spool.has_pending()
        || std::fs::read_dir(spool.dir(SpoolDir::Processing))
            .map(|mut it| it.next().is_some())
            .unwrap_or(false)
}

/// Import pending offline events of the project at `project_root` into the
/// database behind `pool`, within `budget`. Never creates the spool; fills
/// the manifest's project id when it is missing.
pub async fn sync_offline(
    project_root: &Path,
    pool: &SqlitePool,
    worker: &str,
    budget: SyncBudget,
) -> Result<SyncOutcome, AxError> {
    if !Spool::root_for(project_root).is_dir() {
        return Ok(SyncOutcome::NoSpool);
    }
    let spool = Spool::open(project_root, Limits::default())
        .map_err(|e| AxError::Other(format!("offline spool: {e}")))?;
    if !spool_has_work(&spool) {
        return Ok(SyncOutcome::Idle);
    }
    let database = project_identity(pool).await?;
    let manifest = spool
        .manifest()
        .map_err(|e| AxError::Other(format!("offline spool: {e}")))?
        .and_then(|m| m.project_id);
    match manifest {
        None => spool
            .set_project_id(&database)
            .map_err(|e| AxError::Other(format!("offline spool: {e}")))?,
        Some(manifest) if manifest != database => {
            return Ok(SyncOutcome::ProjectMismatch { manifest, database });
        }
        Some(_) => {}
    }
    let options = RunOptions {
        worker: worker.to_string(),
        max_events: budget.max_events,
        deadline: Instant::now().checked_add(budget.max_duration),
    };
    let mut importer = DbImporter::new(pool);
    let report = ax_offline::run(&spool, &mut importer, &options)
        .await
        .map_err(|e| AxError::Other(format!("offline spool: {e}")))?;
    Ok(SyncOutcome::Ran(report))
}

//! Import of offline spool events (`.ax/offline`) into the memory vault.
//!
//! [`DbImporter`] implements [`ax_offline::Importer`] over this database. Each
//! application writes its `offline_applied` row in the same transaction as
//! the memory change, so a crash never leaves a memory without its record
//! (or the reverse), and a second delivery of the same event is recognised.
//!
//! Applied here, each in one transaction with its `offline_applied` row:
//! - `memory.created`, `decision.recorded`, `lesson.learned`, `test.result`,
//!   `error.recorded`, `plan.step.*`, `plan.completed`, `context.checkpoint`:
//!   a new memory whose id is the event id;
//! - `memory.updated` (with an optional revision check);
//! - `session.*` and `turn.*`: rows in `agent_sessions` / `agent_turns`, so
//!   offline sessions show in session listings and replay; an objective or
//!   summary also becomes a memory.
//!
//! `memory.deleted` is destructive and always becomes a conflict for an
//! authorized resolution. Spec, plan and working-context events are applied
//! by `ax_usage::offline`, which wraps this importer; here they wait with
//! reason `importer_unavailable`.
//!
//! Provisional ids (`offline:` prefix) for sessions, turns, specs and plans
//! are mapped to canonical ids once (`offline_id_map`); later events that
//! name the same provisional id resolve to the same canonical id.
//!
//! Times: a memory, session or turn keeps the event's `created_at` (the
//! moment the agent captured it, clamped to this machine's clock and to at
//! most [`ax_offline::validate::MAX_CAPTURE_AGE_MS`] before the import), or
//! the import time when the event has none. The import time itself is
//! `offline_applied.applied_at` of the event.
//!
//! Permissions are those in force at import ([`Importer::permitted`]), not
//! those of the moment of capture: a memory that names files outside the
//! project is refused as `ax_remember` refuses it (`foreign_memory_path`),
//! and the event waits in `conflicts/` with receipt `unauthorized`. An
//! event a remote client uploaded is also checked against that client's
//! grants ([`record_submitter`], [`ax_offline::Submitter`]): it is applied
//! only when the client could have made the same write online.
//!
//! Nothing is imported while the `transports` configuration forbids the
//! offline transport ([`SyncOutcome::Disabled`]); the events stay pending.
//!
//! [`sync_offline`] is the bounded entry point for triggers (startup,
//! preflight, recovery of a transport, session boundaries).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ax_offline::{
    AppliedRecord, Decision, EventType, ImportError, Importer, RunOptions, RunReport, Spool,
    SpoolDir, Validated,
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
    sqlx::query("INSERT OR IGNORE INTO project_metadata (key, value, updated_at) VALUES (?, ?, ?)")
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

/// `project_metadata` key prefix of a person's authorization to apply one
/// destructive offline event; the value is the event's content hash.
const AUTHORIZED_PREFIX: &str = "offline_authorized:";

/// Record that a person authorized applying the destructive event
/// `event_id` with exactly `content_hash`. Other bytes under the same id stay
/// unauthorized.
pub async fn authorize_destructive(
    pool: &SqlitePool,
    event_id: &str,
    content_hash: &str,
) -> Result<(), AxError> {
    let key = format!("{AUTHORIZED_PREFIX}{event_id}");
    retry_locked(|| {
        sqlx::query(
            "INSERT INTO project_metadata (key, value, updated_at) VALUES (?, ?, ?)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        )
        .bind(&key)
        .bind(content_hash)
        .bind(now_ms_pub())
        .execute(pool)
    })
    .await
    .map_err(|e| crate::store::db_err_pub(pool, e))?;
    Ok(())
}

async fn is_authorized(
    pool: &SqlitePool,
    event_id: &str,
    content_hash: &str,
) -> Result<bool, sqlx::Error> {
    let key = format!("{AUTHORIZED_PREFIX}{event_id}");
    let value: Option<String> = retry_locked(|| {
        sqlx::query_scalar("SELECT value FROM project_metadata WHERE key = ?")
            .bind(&key)
            .fetch_optional(pool)
    })
    .await?;
    Ok(value.as_deref() == Some(content_hash))
}

/// `project_metadata` key prefix of the authority a remote client uploaded
/// one event under (T12, OD-14); the value is the JSON of a
/// [`SubmitterRecord`] (rows written before P05 hold a bare
/// [`ax_offline::Submitter`]). An event without such a row comes from the
/// project's own spool ([`ax_offline::Submitter::Local`]).
const SUBMITTER_PREFIX: &str = "offline_submitter:";
/// The first key after every `offline_submitter:` key (`;` follows `:`).
const SUBMITTER_PREFIX_END: &str = "offline_submitter;";

/// The authority one remote upload of an event carried, as stored.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SubmitterRecord {
    pub submitter: ax_offline::Submitter,
    /// blake3 of the uploaded bytes. The record applies only to an event
    /// with exactly these bytes, so an upload under a reused id never
    /// changes the authority of another event with that id (P04-C01-F01).
    /// `None`: every event with this id (rows of [`record_submitter`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_hash: Option<String>,
    /// Who uploaded it, as the remote server names the caller (for example
    /// `client:<client id>`). At import, a registered [`PrincipalCheck`]
    /// says whether that principal was revoked since (P04-C01-F02).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub principal: Option<String>,
}

/// Whether the principal that uploaded an event still holds its access.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrincipalStatus {
    /// Not revoked (or not tracked by the check): the stored grants apply.
    Active,
    /// Revoked since the upload: the event is denied (`submitter_revoked`).
    Revoked,
    /// The check could not decide (its store is unreachable): the event is
    /// denied (`submitter_unverifiable`); a person can retry it later.
    Unavailable,
}

/// Re-checks, at import, the principal an event was uploaded by (P04-C01-F02).
/// The remote server knows its tokens and clients; this crate does not, so
/// the server registers a check with [`set_principal_check`].
pub type PrincipalCheck = std::sync::Arc<
    dyn Fn(String) -> futures_util::future::BoxFuture<'static, PrincipalStatus> + Send + Sync,
>;

fn principal_check_slot() -> &'static std::sync::RwLock<Option<PrincipalCheck>> {
    static SLOT: std::sync::OnceLock<std::sync::RwLock<Option<PrincipalCheck>>> =
        std::sync::OnceLock::new();
    SLOT.get_or_init(Default::default)
}

/// Register (or with `None` remove) the check of uploading principals for
/// every import in this process. What is checked at import:
/// - always: the grants stored at upload, against the event type
///   ([`ax_offline::Submitter::denial`]);
/// - when the upload recorded its principal: the principal's current
///   status, so a token or client revoked between upload and import is
///   denied.
///
/// Without a registered check, an event whose upload recorded a principal
/// is denied as `submitter_unverifiable` and set aside in `conflicts/`
/// (P05-R06-F02): nothing in the process can say the uploader still holds
/// its access. The remote server registers its own check; local importers
/// (`ax offline sync`, the stdio MCP server) register one that reads the
/// same stores ([`set_principal_check_if_absent`]).
pub fn set_principal_check(check: Option<PrincipalCheck>) {
    *principal_check_slot()
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = check;
}

/// Register `check` only when no check is registered yet, so a local
/// importer never replaces the check of a remote server running in the same
/// process. Returns whether `check` was registered.
pub fn set_principal_check_if_absent(check: PrincipalCheck) -> bool {
    let mut slot = principal_check_slot()
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if slot.is_some() {
        return false;
    }
    *slot = Some(check);
    true
}

fn principal_check() -> Option<PrincipalCheck> {
    principal_check_slot()
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

/// Record that `event_id` was submitted under `submitter`, for every event
/// with this id. Prefer [`record_submitter_for`], which binds the record to
/// the uploaded bytes and the uploading principal. A local submitter writes
/// no row; an existing record is never replaced.
pub async fn record_submitter(
    pool: &SqlitePool,
    event_id: &str,
    submitter: &ax_offline::Submitter,
) -> Result<(), AxError> {
    let record = SubmitterRecord {
        submitter: submitter.clone(),
        content_hash: None,
        principal: None,
    };
    record_submitter_for(pool, event_id, &record).await?;
    Ok(())
}

/// What [`record_submitter_for`] found for an event id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmitterClaim {
    /// This record is now stored (or the submitter is local and needs none).
    Recorded,
    /// A record for the same bytes (or for any bytes) was stored before; it
    /// stays as it was.
    Existing,
    /// A record bound to other bytes, or one that cannot be read, was stored
    /// before; it stays as it was. The caller must not publish these bytes
    /// under this id: their import would be denied (`submitter_mismatch`).
    Conflicting,
}

/// Record the authority of one remote upload of `event_id`, before the
/// event is published into the spool. Whichever import later meets the
/// event (the upload itself, preflight, a manual sync) checks it against
/// this record, so a remote event that waits never gains the local
/// authority.
///
/// The record is inserted only when none exists for `event_id`; an existing
/// record is never overwritten (P05-R06-F01). Of two uploads of one id that
/// race each other, the first record stays; the second learns so
/// ([`SubmitterClaim::Conflicting`] for other bytes) and must not publish.
/// Should its bytes reach the spool anyway, the import denies them as
/// `submitter_mismatch`. The caller writes it only for an id the spool does
/// not hold yet (`ax_usage::offline::import_submitted_from`), so an upload
/// never changes the authority of an event already published. A local
/// submitter writes no row.
pub async fn record_submitter_for(
    pool: &SqlitePool,
    event_id: &str,
    record: &SubmitterRecord,
) -> Result<SubmitterClaim, AxError> {
    if !record.submitter.is_remote() {
        return Ok(SubmitterClaim::Recorded);
    }
    let key = format!("{SUBMITTER_PREFIX}{event_id}");
    let value = serde_json::to_string(record).map_err(|e| AxError::Other(e.to_string()))?;
    let inserted = retry_locked(|| {
        sqlx::query(
            "INSERT INTO project_metadata (key, value, updated_at) VALUES (?, ?, ?)
             ON CONFLICT(key) DO NOTHING",
        )
        .bind(&key)
        .bind(&value)
        .bind(now_ms_pub())
        .execute(pool)
    })
    .await
    .map_err(|e| crate::store::db_err_pub(pool, e))?;
    if inserted.rows_affected() > 0 {
        return Ok(SubmitterClaim::Recorded);
    }
    let stored: Option<String> = retry_locked(|| {
        sqlx::query_scalar("SELECT value FROM project_metadata WHERE key = ?")
            .bind(&key)
            .fetch_optional(pool)
    })
    .await
    .map_err(|e| crate::store::db_err_pub(pool, e))?;
    // Removed between the insert and this read (a prune): nothing was
    // written for these bytes. Refuse; the client can send them again.
    let Some(text) = stored else {
        return Ok(SubmitterClaim::Conflicting);
    };
    Ok(match parse_submitter(&text) {
        Ok(existing) => match existing.content_hash {
            Some(hash) if Some(&hash) != record.content_hash.as_ref() => {
                SubmitterClaim::Conflicting
            }
            _ => SubmitterClaim::Existing,
        },
        Err(()) => SubmitterClaim::Conflicting,
    })
}

/// The stored record of `event_id`, if any; `Err` when it cannot be read.
fn parse_submitter(text: &str) -> Result<SubmitterRecord, ()> {
    if let Ok(record) = serde_json::from_str::<SubmitterRecord>(text) {
        return Ok(record);
    }
    // A row written before P05: the bare submitter, for any bytes.
    serde_json::from_str::<ax_offline::Submitter>(text)
        .map(|submitter| SubmitterRecord {
            submitter,
            content_hash: None,
            principal: None,
        })
        .map_err(|_| ())
}

/// Why the recorded submitter of `event` may not apply it, or `None`. Only
/// an event with no record at all is the project's own (local authority).
/// Everything else fails closed:
/// - a record that cannot be read: `submitter_unreadable`;
/// - a record bound to other bytes (two uploads of one id raced, or a local
///   event reused the id of an upload): `submitter_mismatch` (P05-R06-F01);
/// - a recorded principal that is revoked (`submitter_revoked`), that cannot
///   be checked, or that nothing in this process checks
///   (`submitter_unverifiable`, P05-R06-F02).
async fn submitter_denial(
    pool: &SqlitePool,
    event: &Validated,
) -> Result<Option<String>, sqlx::Error> {
    let key = format!("{SUBMITTER_PREFIX}{}", event.event.event_id);
    let value: Option<String> = retry_locked(|| {
        sqlx::query_scalar("SELECT value FROM project_metadata WHERE key = ?")
            .bind(&key)
            .fetch_optional(pool)
    })
    .await?;
    let Some(text) = value else {
        return Ok(None);
    };
    let Ok(record) = parse_submitter(&text) else {
        return Ok(Some("submitter_unreadable".into()));
    };
    if record
        .content_hash
        .as_deref()
        .is_some_and(|hash| hash != event.content_hash)
    {
        return Ok(Some("submitter_mismatch".into()));
    }
    if let Some(principal) = record.principal.clone() {
        let Some(check) = principal_check() else {
            return Ok(Some("submitter_unverifiable".into()));
        };
        match check(principal).await {
            PrincipalStatus::Active => {}
            PrincipalStatus::Revoked => return Ok(Some("submitter_revoked".into())),
            PrincipalStatus::Unavailable => return Ok(Some("submitter_unverifiable".into())),
        }
    }
    Ok(record.submitter.denial(event.event_type))
}

/// How long a submitter record is kept at least, so a prune never races
/// the upload that wrote it just before publishing its event.
pub const SUBMITTER_MIN_AGE: Duration = Duration::from_secs(600);

/// Delete the submitter records that no import needs any more
/// (P04-C01-F05): those of events already applied (an applied id is only
/// ever recognised as `already_imported`, never checked again), and those
/// whose event is no longer in the spool (pruned or removed). Records of
/// events that still wait, or were set aside in `conflicts/` or dismissed
/// to `rejected/`, are kept: a person may retry those, and the retry must
/// still be checked against the uploader. Records younger than `min_age`
/// are kept. Returns how many were deleted.
pub async fn prune_submitters(
    pool: &SqlitePool,
    spool: &Spool,
    min_age: Duration,
) -> Result<usize, AxError> {
    let rows: Vec<(String, i64)> = retry_locked(|| {
        sqlx::query_as("SELECT key, updated_at FROM project_metadata WHERE key >= ? AND key < ?")
            .bind(SUBMITTER_PREFIX)
            .bind(SUBMITTER_PREFIX_END)
            .fetch_all(pool)
    })
    .await
    .map_err(|e| crate::store::db_err_pub(pool, e))?;
    let cutoff =
        now_ms_pub().saturating_sub(i64::try_from(min_age.as_millis()).unwrap_or(i64::MAX));
    let mut removed = 0;
    for (key, updated_at) in rows {
        if updated_at > cutoff {
            continue;
        }
        let Some(event_id) = key.strip_prefix(SUBMITTER_PREFIX) else {
            continue;
        };
        let applied: Option<i64> = retry_locked(|| {
            sqlx::query_scalar("SELECT 1 FROM offline_applied WHERE event_id = ?")
                .bind(event_id)
                .fetch_optional(pool)
        })
        .await
        .map_err(|e| crate::store::db_err_pub(pool, e))?;
        let waiting = [
            SpoolDir::Pending,
            SpoolDir::Processing,
            SpoolDir::Conflicts,
            SpoolDir::Rejected,
        ]
        .into_iter()
        .any(|dir| {
            // Anything but a clean absence keeps the record.
            !matches!(
                std::fs::symlink_metadata(spool.dir(dir).join(format!("{event_id}.json"))),
                Err(ref e) if e.kind() == std::io::ErrorKind::NotFound
            )
        });
        if applied.is_none() && waiting {
            continue;
        }
        let deleted = retry_locked(|| {
            sqlx::query("DELETE FROM project_metadata WHERE key = ? AND updated_at = ?")
                .bind(&key)
                .bind(updated_at)
                .execute(pool)
        })
        .await
        .map_err(|e| crate::store::db_err_pub(pool, e))?;
        removed += usize::try_from(deleted.rows_affected()).unwrap_or(0);
    }
    Ok(removed)
}

/// Applies offline events to the memory vault of one database.
pub struct DbImporter<'a> {
    pool: &'a SqlitePool,
    /// Stored as `agent_sessions.project_id`, like the turn hooks do.
    project_root: Option<PathBuf>,
}

impl<'a> DbImporter<'a> {
    pub fn new(pool: &'a SqlitePool) -> Self {
        Self {
            pool,
            project_root: None,
        }
    }

    pub fn with_root(mut self, root: &Path) -> Self {
        self.project_root = Some(root.to_path_buf());
        self
    }

    fn session_project(&self, event: &Validated) -> String {
        self.project_root
            .as_ref()
            .map(|root| root.display().to_string())
            .unwrap_or_else(|| event.event.project_id.clone())
    }
}

/// The kind of id a provisional id stands for; it shapes the canonical id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdKind {
    Session,
    Turn,
    Spec,
    Plan,
}

impl IdKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::Turn => "turn",
            Self::Spec => "spec",
            Self::Plan => "plan",
        }
    }

    fn canonical_for(self, provisional: &str) -> String {
        let hex = uuid::Uuid::new_v4().simple().to_string();
        match self {
            Self::Session => format!("axs_{}", &hex[..16]),
            Self::Turn => format!("turn_{}", &hex[..16]),
            Self::Spec | Self::Plan => {
                let slug: String = provisional
                    .trim_start_matches(ax_offline::ids::PROVISIONAL_PREFIX)
                    .chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() {
                            c.to_ascii_lowercase()
                        } else {
                            '-'
                        }
                    })
                    .collect::<String>()
                    .split('-')
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join("-");
                let slug: String = slug.chars().take(60).collect();
                if slug.is_empty() {
                    format!("{}-{}", self.as_str(), &hex[..8])
                } else {
                    format!("{slug}-{}", &hex[..8])
                }
            }
        }
    }
}

/// The canonical id for `id`: unchanged when it is not provisional, else the
/// mapped id, created on first use.
async fn resolve_in(
    conn: &mut sqlx::SqliteConnection,
    kind: IdKind,
    id: &str,
    event_id: &str,
) -> Result<String, sqlx::Error> {
    if !ax_offline::ids::is_provisional(id) {
        return Ok(id.to_string());
    }
    let fresh = kind.canonical_for(id);
    sqlx::query(
        "INSERT OR IGNORE INTO offline_id_map (offline_id, kind, canonical_id, event_id, mapped_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(kind.as_str())
    .bind(&fresh)
    .bind(event_id)
    .bind(now_ms_pub())
    .execute(&mut *conn)
    .await?;
    sqlx::query_scalar("SELECT canonical_id FROM offline_id_map WHERE offline_id = ?")
        .bind(id)
        .fetch_one(&mut *conn)
        .await
}

/// [`resolve_in`] on its own connection, for importers outside this crate.
pub async fn resolve_offline_id(
    pool: &SqlitePool,
    kind: IdKind,
    id: &str,
    event_id: &str,
) -> Result<String, AxError> {
    retry_locked(|| async move {
        let mut conn = pool.acquire().await?;
        resolve_in(&mut conn, kind, id, event_id).await
    })
    .await
    .map_err(|e| crate::store::db_err_pub(pool, e))
}

/// Record that `event` was applied, for importers whose domain operation
/// runs its own transaction (specs, plans, working context). Returns false
/// when a row for this event id already existed.
pub async fn record_applied_pool(
    pool: &SqlitePool,
    event: &Validated,
    canonical_ids: &BTreeMap<String, String>,
) -> Result<bool, AxError> {
    let ids = serde_json::to_string(canonical_ids).unwrap_or_else(|_| "{}".into());
    let result = retry_locked(|| {
        sqlx::query(
            "INSERT OR IGNORE INTO offline_applied (event_id, content_hash, event_type, project_id, stream_id, sequence, canonical_ids, applied_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&event.event.event_id)
        .bind(&event.content_hash)
        .bind(&event.event.event_type)
        .bind(&event.event.project_id)
        .bind(&event.event.stream_id)
        .bind(i64::try_from(event.event.sequence).unwrap_or(i64::MAX))
        .bind(&ids)
        .bind(now_ms_pub())
        .execute(pool)
    })
    .await
    .map_err(|e| crate::store::db_err_pub(pool, e))?;
    Ok(result.rows_affected() == 1)
}

fn store_error(e: impl std::fmt::Display) -> ImportError {
    ImportError::new(e.to_string())
}

/// When the event happened, in Unix milliseconds: its `created_at` (never
/// later than now, never earlier than the capture window before now), else
/// now.
fn event_time(event: &Validated) -> i64 {
    let now = now_ms_pub();
    ax_offline::validate::capture_time_ms(&event.event, now).unwrap_or(now)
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
        EventType::DecisionRecorded => (
            "decision".into(),
            text(payload, "title"),
            text(payload, "body")?,
        ),
        EventType::LessonLearned => (
            "lesson".into(),
            text(payload, "title"),
            text(payload, "body")?,
        ),
        EventType::TestResult => {
            let command = text(payload, "command")?;
            let status = text(payload, "status")?;
            tags.push("test-result".into());
            let mut body = format!("`{command}`: {status}");
            if let Some(summary) = text(payload, "summary") {
                body.push_str("\n\n");
                body.push_str(&summary);
            }
            (
                "note".into(),
                Some(format!("Test {status}: {command}")),
                body,
            )
        }
        EventType::ErrorRecorded => {
            tags.push("error".into());
            ("note".into(), None, text(payload, "message")?)
        }
        EventType::PlanStepStarted
        | EventType::PlanStepCompleted
        | EventType::PlanStepFailed
        | EventType::PlanStepBlocked => {
            let refs = event.event.references.as_ref()?;
            let plan = refs.plan_id.clone()?;
            let step = refs.step_id.clone()?;
            let status = event
                .event
                .event_type
                .rsplit('.')
                .next()
                .unwrap_or("updated")
                .to_string();
            tags.push("plan-progress".into());
            tags.push(format!("plan:{plan}"));
            tags.push(format!("step:{step}"));
            let mut body = format!("Step {step} of plan {plan}: {status}.");
            if let Some(note) = text(payload, "note") {
                body.push_str("\n\n");
                body.push_str(&note);
            }
            let evidence = list(payload, "evidence");
            if !evidence.is_empty() {
                body.push_str("\n\nEvidence:\n");
                for item in evidence {
                    body.push_str(&format!("- {item}\n"));
                }
            }
            (
                "note".into(),
                Some(format!("Plan {plan} step {step} {status}")),
                body,
            )
        }
        EventType::PlanCompleted => {
            let plan = event.event.references.as_ref()?.plan_id.clone()?;
            tags.push("plan-progress".into());
            tags.push(format!("plan:{plan}"));
            let mut body = format!("Plan {plan} completed.");
            if let Some(note) = text(payload, "note") {
                body.push_str("\n\n");
                body.push_str(&note);
            }
            ("note".into(), Some(format!("Plan {plan} completed")), body)
        }
        EventType::ContextCheckpoint => {
            tags.push("checkpoint".into());
            ("note".into(), None, text(payload, "summary")?)
        }
        EventType::SessionStarted | EventType::SessionUpdated | EventType::SessionCompleted => {
            // The objective or summary of a session, kept as a memory.
            let (tag, text_value) = match text(payload, "summary") {
                Some(summary) => ("session-summary", summary),
                None => ("session-objective", text(payload, "objective")?),
            };
            tags.push(tag.into());
            ("note".into(), None, text_value)
        }
        _ => return None,
    };
    tags.push("offline".into());
    tags.sort();
    tags.dedup();
    let title = title.unwrap_or_else(|| {
        body.lines()
            .next()
            .unwrap_or("")
            .chars()
            .take(120)
            .collect()
    });
    // The capture time, not the import time (P04 decision 4).
    let at = event_time(event);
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
            created_at: at,
            updated_at: at,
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

/// Canonical session and turn ids of an event (provisional ids mapped).
async fn event_ids(
    conn: &mut sqlx::SqliteConnection,
    event: &Validated,
) -> Result<(Option<String>, Option<String>), sqlx::Error> {
    let id = &event.event.event_id;
    let session = match event.event.session_id.as_deref() {
        Some(s) => Some(resolve_in(conn, IdKind::Session, s, id).await?),
        None => None,
    };
    let turn = match event.event.turn_id.as_deref() {
        Some(t) => Some(resolve_in(conn, IdKind::Turn, t, id).await?),
        None => None,
    };
    Ok((session, turn))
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
    let (session, turn) = event_ids(&mut tx, event).await?;
    if !insert_memory_in(&mut tx, row, embedding, session.as_deref(), turn.as_deref()).await? {
        return Ok(TxOutcome::Conflict("memory_id_taken"));
    }
    record_applied(&mut tx, event, canonical).await?;
    tx.commit().await?;
    Ok(TxOutcome::Applied)
}

/// Insert one memory inside an open transaction. False when the id is
/// taken (an existing or purged memory); nothing is written then.
async fn insert_memory_in(
    tx: &mut sqlx::SqliteConnection,
    row: &MemoryRow,
    embedding: &[u8],
    session: Option<&str>,
    turn: Option<&str>,
) -> Result<bool, sqlx::Error> {
    let taken: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM memories WHERE id = ?1 UNION ALL SELECT 1 FROM memory_tombstones WHERE memory_id = ?1 LIMIT 1",
    )
    .bind(&row.id)
    .fetch_optional(&mut *tx)
    .await?;
    if taken.is_some() {
        return Ok(false);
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
    .bind(session.unwrap_or(""))
    .bind(turn.unwrap_or(""))
    .execute(&mut *tx)
    .await?;
    write_derived_columns(&mut *tx, row).await?;
    Ok(true)
}

/// `session.*` and `turn.*`: the session (and turn) rows, plus an optional
/// memory for an objective or summary, with the applied row, in one
/// transaction.
async fn activity_tx(
    pool: &SqlitePool,
    event: &Validated,
    project: &str,
    memory: Option<(&MemoryRow, &[u8])>,
) -> Result<(TxOutcome, BTreeMap<String, String>), sqlx::Error> {
    let mut ids = BTreeMap::new();
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    if let Some((hash, recorded_ids)) = recorded(&mut tx, &event.event.event_id).await? {
        return Ok((TxOutcome::Recorded(hash, recorded_ids), ids));
    }
    let (session, turn) = event_ids(&mut tx, event).await?;
    let Some(session) = session else {
        return Ok((TxOutcome::Conflict("missing_session_id"), ids));
    };
    // When the agent did this, not when ax imported it. An event that
    // arrives late can only move `created_at` earlier and `updated_at` later.
    let at = event_time(event);
    sqlx::query(
        "INSERT INTO agent_sessions (id, project_id, created_at, updated_at, cache_namespace)
         VALUES (?, ?, ?, ?, '')
         ON CONFLICT(id) DO UPDATE SET created_at = MIN(created_at, excluded.created_at),
                                       updated_at = MAX(updated_at, excluded.updated_at)",
    )
    .bind(&session)
    .bind(project)
    .bind(at)
    .bind(at)
    .execute(&mut *tx)
    .await?;
    ids.insert("session_id".to_string(), session.clone());
    let payload = &event.event.payload;
    match event.event_type {
        EventType::TurnStarted | EventType::TurnCompleted | EventType::TurnFailed => {
            let Some(turn) = turn else {
                return Ok((TxOutcome::Conflict("missing_turn_id"), ids));
            };
            let owner: Option<String> =
                sqlx::query_scalar("SELECT session_id FROM agent_turns WHERE id = ?")
                    .bind(&turn)
                    .fetch_optional(&mut *tx)
                    .await?;
            match owner {
                Some(owner) if owner != session => {
                    return Ok((TxOutcome::Conflict("turn_belongs_to_another_session"), ids));
                }
                Some(_) => {}
                None => {
                    let prompt: String = text(payload, "prompt")
                        .unwrap_or_default()
                        .chars()
                        .take(8_000)
                        .collect();
                    sqlx::query(
                        "INSERT INTO agent_turns (id, session_id, sequence, started_at, prompt, files, commits)
                         VALUES (?, ?, (SELECT COALESCE(MAX(sequence), 0) + 1 FROM agent_turns WHERE session_id = ?), ?, ?, '[]', '[]')",
                    )
                    .bind(&turn)
                    .bind(&session)
                    .bind(&session)
                    .bind(at)
                    .bind(prompt)
                    .execute(&mut *tx)
                    .await?;
                }
            }
            if event.event_type != EventType::TurnStarted {
                let outcome = if event.event_type == EventType::TurnFailed {
                    Some(format!(
                        "failed: {}",
                        text(payload, "error").unwrap_or_else(|| "no reason given".into())
                    ))
                } else {
                    text(payload, "outcome")
                };
                let files = list(payload, "files");
                sqlx::query(
                    "UPDATE agent_turns SET ended_at = ?, outcome = COALESCE(?, outcome),
                     files = CASE WHEN ? = '[]' THEN files ELSE ? END WHERE id = ?",
                )
                .bind(at)
                .bind(outcome.map(|o| o.chars().take(20_000).collect::<String>()))
                .bind(serde_json::to_string(&files).unwrap_or_else(|_| "[]".into()))
                .bind(serde_json::to_string(&files).unwrap_or_else(|_| "[]".into()))
                .bind(&turn)
                .execute(&mut *tx)
                .await?;
            }
            ids.insert("turn_id".to_string(), turn);
        }
        _ => {}
    }
    if let Some((row, embedding)) = memory {
        let turn = ids.get("turn_id").cloned();
        if insert_memory_in(&mut tx, row, embedding, Some(&session), turn.as_deref()).await? {
            ids.insert("memory_id".to_string(), row.id.clone());
        }
    }
    let canonical = serde_json::to_string(&ids).unwrap_or_else(|_| "{}".into());
    record_applied(&mut tx, event, &canonical).await?;
    tx.commit().await?;
    Ok((TxOutcome::Applied, ids))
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
        // The edit's capture time, kept after the stored revision so the
        // revision check of a later edit still sees a newer value.
        updated_at: event_time(event).max(updated_at + 1),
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

fn decide(outcome: TxOutcome, event: &Validated, ids: BTreeMap<String, String>) -> Decision {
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

/// Why the permissions in force now deny `event`, or `None` when they allow
/// it. The same checks the online writes make (`ax_remember` refuses a
/// memory that names files outside the project). Without a project root
/// there is nothing to check paths against, and nothing is denied.
pub fn denied_now(project_root: Option<&Path>, event: &Validated) -> Option<String> {
    let writes_memory_files = matches!(
        event.event_type,
        EventType::MemoryCreated
            | EventType::DecisionRecorded
            | EventType::LessonLearned
            | EventType::MemoryUpdated
    );
    if !writes_memory_files {
        return None;
    }
    let root = project_root?;
    let files = list(&event.event.payload, "files");
    if crate::scope::scope_paths(root, &files).is_empty() {
        None
    } else {
        Some("foreign_memory_path".into())
    }
}

impl Importer for DbImporter<'_> {
    /// The authority the event was submitted under (a remote upload may
    /// apply only what its grants could write online), then the checks of
    /// the online writes.
    async fn permitted(&mut self, event: &Validated) -> Result<Option<String>, ImportError> {
        if let Some(reason) = submitter_denial(self.pool, event)
            .await
            .map_err(store_error)?
        {
            return Ok(Some(reason));
        }
        Ok(denied_now(self.project_root.as_deref(), event))
    }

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
            EventType::MemoryDeleted => {
                // Applied only after a person authorized exactly these bytes
                // (`ax offline resolve <id> --apply --yes`).
                if !is_authorized(pool, &event.event.event_id, &event.content_hash)
                    .await
                    .map_err(store_error)?
                {
                    return Ok(Decision::Conflict {
                        reason: "destructive_change_needs_review".into(),
                    });
                }
                let Some(memory_id) = text(&event.event.payload, "memory_id") else {
                    return Ok(Decision::Conflict {
                        reason: "memory_not_found".into(),
                    });
                };
                let existed = crate::store::delete(pool, &memory_id)
                    .await
                    .map_err(store_error)?;
                let mut ids = BTreeMap::from([("memory_id".to_string(), memory_id)]);
                if !existed {
                    ids.insert("note".into(), "already_absent".into());
                }
                record_applied_pool(pool, event, &ids)
                    .await
                    .map_err(store_error)?;
                Ok(Decision::Accepted { canonical_ids: ids })
            }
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
            EventType::SessionStarted
            | EventType::SessionUpdated
            | EventType::SessionCompleted
            | EventType::TurnStarted
            | EventType::TurnCompleted
            | EventType::TurnFailed => {
                let project = self.session_project(event);
                let memory = new_memory(event).map(|new| {
                    let (vector, model) =
                        crate::embed::embed_labeled(&format!("{} {}", new.row.title, new.row.body));
                    (new, crate::embed::embedding_to_blob(&vector), model)
                });
                let (outcome, ids) = retry_locked(|| {
                    activity_tx(
                        pool,
                        event,
                        &project,
                        memory
                            .as_ref()
                            .map(|(new, blob, _)| (&new.row, blob.as_slice())),
                    )
                })
                .await
                .map_err(store_error)?;
                if let (TxOutcome::Applied, Some((new, _, model))) = (&outcome, &memory) {
                    if ids.contains_key("memory_id") {
                        let _ = crate::brain::stamp_memory(pool, &new.row.id, &new.row.kind, model)
                            .await;
                        let _ = crate::brain::register_cues(pool, &new.row, &[]).await;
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
                    let _ =
                        crate::brain::stamp_memory(pool, &new.row.id, &new.row.kind, model).await;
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
/// The memory and its `offline_applied` row are written in one
/// transaction, so a crash leaves both or neither. Enrichment (the current
/// turn, embedding model, cues and anchors) follows the commit, as in the
/// offline importer; a failure there leaves the stored memory, and a retry
/// of the same operation returns it with `replayed = true`.
///
/// Parity with `ax remember` without an operation id (P04-R05-F09):
/// - `session_id` and `turn_id` are stored as `''` until the current turn
///   stamps them, exactly as `remember_with_id` leaves them: both columns
///   are `NOT NULL DEFAULT ''` (migration 36), so NULL cannot be stored and
///   `''` is what every query treats as "no session".
/// - An operation id whose memory was deleted or purged since is refused
///   with an error and writes nothing: a committed operation is never
///   applied twice, and a deleted memory is never brought back under its
///   old id. The operation's `offline_applied` row stays, so its status
///   keeps saying `committed`. The same holds for an id a purge
///   tombstoned. Use a new operation id. `ax remember` without an
///   operation id draws a fresh id, so it never meets either case.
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
    // Committed before, and its memory deleted since: never applied twice.
    let committed: Option<String> = retry_locked(|| {
        sqlx::query_scalar("SELECT event_type FROM offline_applied WHERE event_id = ?")
            .bind(operation_id)
            .fetch_optional(pool)
    })
    .await
    .map_err(|e| crate::store::db_err_pub(pool, e))?;
    if let Some(event_type) = committed {
        return Err(AxError::Other(format!(
            "operation id {operation_id:?} was already committed ({event_type}) and its memory has been deleted since; use a new operation id"
        )));
    }
    let row = operation_row(operation_id, input);
    let (vector, model) = crate::embed::embed_labeled(&format!(
        "{} {} {}",
        row.title,
        row.body,
        row.tags.join(" ")
    ));
    let embedding = crate::embed::embedding_to_blob(&vector);
    let project = project_identity(pool).await?;
    let ids = serde_json::json!({ "memory_id": row.id }).to_string();
    let inserted = retry_locked(|| remember_operation_tx(pool, &row, &embedding, &project, &ids))
        .await
        .map_err(|e| crate::store::db_err_pub(pool, e))?;
    if !inserted {
        // Another writer stored this operation first, or a deleted memory
        // holds the id.
        return match crate::store::get(pool, operation_id).await? {
            Some(existing) => Ok((existing, true)),
            None => Err(AxError::Other(format!(
                "operation id {operation_id:?} belongs to a deleted memory; use a new operation id"
            ))),
        };
    }
    crate::store::stamp_current_turn(pool, &row.id).await?;
    crate::brain::stamp_memory(pool, &row.id, &row.kind, model).await?;
    crate::brain::register_cues(pool, &row, triggers).await?;
    let _ = crate::anchors::auto_attach_memory(pool, &row.id).await;
    Ok((row, false))
}

/// The memory `remember_operation` stores: what `ax remember` stores for
/// `input`, with the operation id as its id.
fn operation_row(operation_id: &str, input: crate::RememberInput) -> MemoryRow {
    let now = now_ms_pub();
    let title = if input.title.trim().is_empty() {
        // First line of the body doubles as the title.
        input
            .body
            .lines()
            .next()
            .unwrap_or("")
            .chars()
            .take(120)
            .collect()
    } else {
        input.title.trim().to_string()
    };
    let kind = input.kind.unwrap_or_else(|| "note".into());
    MemoryRow {
        id: operation_id.to_string(),
        tier: crate::brain::tier_for_kind(&kind).into(),
        kind,
        title,
        body: input.body,
        tags: input.tags,
        files: input.files,
        confidence: 1.0,
        source: input.source.unwrap_or_else(|| "manual".into()),
        enabled: true,
        created_at: now,
        updated_at: now,
    }
}

/// The memory and its `offline_applied` row in one transaction. False when
/// the id is taken (nothing is written then).
async fn remember_operation_tx(
    pool: &SqlitePool,
    row: &MemoryRow,
    embedding: &[u8],
    project: &str,
    canonical: &str,
) -> Result<bool, sqlx::Error> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    if !insert_memory_in(&mut tx, row, embedding, None, None).await? {
        return Ok(false);
    }
    sqlx::query(
        "INSERT OR IGNORE INTO offline_applied (event_id, content_hash, event_type, project_id, canonical_ids, applied_at)
         VALUES (?, ?, 'memory.created', ?, ?, ?)",
    )
    .bind(&row.id)
    .bind(ax_offline::ONLINE_CONTENT_HASH)
    .bind(project)
    .bind(canonical)
    .bind(now_ms_pub())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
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
    /// The preflight budget `ax.json` configures.
    pub fn preflight(config: &ax_offline::OfflineConfig) -> Self {
        Self {
            max_events: config.preflight_max_events,
            max_duration: Duration::from_millis(config.preflight_budget_ms),
        }
    }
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
    ProjectMismatch {
        manifest: String,
        database: String,
    },
    /// `"offline": {"enabled": false}` in `ax.json` or `~/.ax/config.json`,
    /// or the `"transports"` configuration forbids the offline transport
    /// (OD-15; [`ax_offline::config::offline_refusal`] gives the reason).
    /// Nothing was imported and every spooled event stays pending.
    Disabled,
    Ran(RunReport),
}

fn spool_has_work(spool: &Spool) -> bool {
    spool.has_pending()
        || std::fs::read_dir(spool.dir(SpoolDir::Processing))
            .map(|mut it| it.next().is_some())
            .unwrap_or(false)
}

/// Import pending offline events of the project at `project_root` into the
/// database behind `pool`, within `budget`, with the memory importer. Never
/// creates the spool; fills the manifest's project id when it is missing.
/// `ax_usage::offline::sync` adds specs, plans and working context.
pub async fn sync_offline(
    project_root: &Path,
    pool: &SqlitePool,
    worker: &str,
    budget: SyncBudget,
) -> Result<SyncOutcome, AxError> {
    let mut importer = DbImporter::new(pool).with_root(project_root);
    sync_offline_with(project_root, pool, worker, budget, &mut importer).await
}

/// [`sync_offline`] with another importer (one that wraps [`DbImporter`]).
pub async fn sync_offline_with<I: Importer>(
    project_root: &Path,
    pool: &SqlitePool,
    worker: &str,
    budget: SyncBudget,
    importer: &mut I,
) -> Result<SyncOutcome, AxError> {
    if !Spool::root_for(project_root).is_dir() {
        return Ok(SyncOutcome::NoSpool);
    }
    let config = ax_offline::config::load(project_root).config;
    // A forbidden offline transport is never imported: the events stay in
    // `pending/`, untouched, until the configuration permits it again.
    if !config.enabled || ax_offline::config::offline_refusal(project_root).is_some() {
        return Ok(SyncOutcome::Disabled);
    }
    let spool = Spool::open(project_root, config.limits())
        .map_err(|e| AxError::Other(format!("offline spool: {e}")))?;
    if !spool_has_work(&spool) {
        return Ok(SyncOutcome::Idle);
    }
    // A file-only agent may have created nothing but `pending/`: add the
    // missing folders, guide and manifest before importing. Existing files
    // are kept; only reached when there is work, so an idle check stays cheap.
    let (spool, _) = Spool::init(project_root, None, config.limits())
        .map_err(|e| AxError::Other(format!("offline spool: {e}")))?;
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
    let report = ax_offline::run(&spool, importer, &options)
        .await
        .map_err(|e| AxError::Other(format!("offline spool: {e}")))?;
    Ok(SyncOutcome::Ran(report))
}

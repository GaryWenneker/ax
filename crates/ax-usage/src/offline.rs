//! Offline continuity (resilient memory, Phase E): the full importer, the
//! automatic sync, and the context snapshot agents read when ax is
//! unreachable.
//!
//! [`FullImporter`] wraps `ax_memory::offline::DbImporter` (memories,
//! sessions, turns, progress, checkpoints) and adds the event types whose
//! domain lives here: `spec.created`, `spec.updated`, `plan.created`,
//! `plan.updated` (the spec registry) and `context.updated` (the working
//! context). Those domain operations run their own transactions, so the
//! `offline_applied` row is written right after them; a crash in between is
//! recognised on replay by comparing the stored revision with the event
//! (same body: already imported).
//!
//! [`sync`] is what preflight calls: it creates the spool when the project
//! has an `.ax` folder, imports within a budget, and refreshes the snapshot
//! at most every [`SNAPSHOT_INTERVAL`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use ax_memory::offline::{
    project_identity, record_applied_pool, resolve_offline_id, sync_offline_with, DbImporter,
    IdKind, SyncBudget, SyncOutcome,
};
use ax_offline::{
    AppliedRecord, Decision, EventType, ImportError, Importer, Limits, Snapshot, Spool, SpoolDir,
    Trigger, Validated,
};
use serde_json::{json, Value};
use sqlx::SqlitePool;

/// Snapshot file agents read: `.ax/offline/context/latest.json`.
pub const SNAPSHOT_FILE: &str = "latest.json";
/// How often [`sync`] rewrites the snapshot.
pub const SNAPSHOT_INTERVAL: Duration = Duration::from_secs(300);
/// After this, an agent must treat the snapshot as stale (`valid_until`).
pub const SNAPSHOT_VALIDITY: Duration = Duration::from_secs(24 * 3600);
/// Spec project id when the registry is empty; the CLI and MCP default too.
const DEFAULT_SPEC_PROJECT: &str = "local";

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

fn conflict(reason: &str) -> Decision {
    Decision::Conflict {
        reason: reason.into(),
    }
}

/// Imports every event type ax knows.
pub struct FullImporter<'a> {
    pool: &'a SqlitePool,
    root: PathBuf,
    inner: DbImporter<'a>,
}

impl<'a> FullImporter<'a> {
    pub fn new(pool: &'a SqlitePool, root: &Path) -> Self {
        Self {
            pool,
            root: root.to_path_buf(),
            inner: DbImporter::new(pool).with_root(root),
        }
    }

    async fn record(
        &self,
        event: &Validated,
        ids: BTreeMap<String, String>,
    ) -> Result<Decision, ImportError> {
        record_applied_pool(self.pool, event, &ids)
            .await
            .map_err(store_error)?;
        Ok(Decision::Accepted { canonical_ids: ids })
    }

    async fn resolve(
        &self,
        kind: IdKind,
        id: &str,
        event: &Validated,
    ) -> Result<String, ImportError> {
        resolve_offline_id(self.pool, kind, id, &event.event.event_id)
            .await
            .map_err(store_error)
    }

    /// Session and turn ids for registry rows; empty when the event has none.
    async fn session_and_turn(&self, event: &Validated) -> Result<(String, String), ImportError> {
        let session = match event.event.session_id.as_deref() {
            Some(s) => self.resolve(IdKind::Session, s, event).await?,
            None => String::new(),
        };
        let turn = match event.event.turn_id.as_deref() {
            Some(t) => self.resolve(IdKind::Turn, t, event).await?,
            None => String::new(),
        };
        Ok((session, turn))
    }

    async fn spec_project(&self, spec_id: Option<&str>) -> Result<String, ImportError> {
        crate::spec_hierarchy::ensure_hierarchy_schema(self.pool)
            .await
            .map_err(store_error)?;
        let project: Option<String> = match spec_id {
            Some(id) => sqlx::query_scalar("SELECT project_id FROM specs WHERE id = ?")
                .bind(id)
                .fetch_optional(self.pool)
                .await
                .map_err(store_error)?,
            None => {
                sqlx::query_scalar("SELECT project_id FROM specs ORDER BY created_at DESC LIMIT 1")
                    .fetch_optional(self.pool)
                    .await
                    .map_err(store_error)?
            }
        };
        Ok(project.unwrap_or_else(|| DEFAULT_SPEC_PROJECT.into()))
    }

    /// Latest body of a spec or plan, to recognise a replay.
    async fn latest_body(
        &self,
        table: &str,
        key: &str,
        id: &str,
    ) -> Result<Option<String>, ImportError> {
        let sql =
            format!("SELECT body FROM {table} WHERE {key} = ?1 ORDER BY version DESC LIMIT 1");
        sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .bind(id)
            .fetch_optional(self.pool)
            .await
            .map_err(store_error)
    }

    async fn spec_created(&self, event: &Validated) -> Result<Decision, ImportError> {
        let payload = &event.event.payload;
        let (Some(title), Some(body)) = (text(payload, "title"), text(payload, "body")) else {
            return Ok(conflict("missing_title_or_body"));
        };
        let wanted = event
            .event
            .references
            .as_ref()
            .and_then(|r| r.spec_id.clone())
            .unwrap_or_else(|| format!("offline:{title}"));
        let spec_id = self.resolve(IdKind::Spec, &wanted, event).await?;
        let (session, turn) = self.session_and_turn(event).await?;
        let project = self.spec_project(None).await?;
        let ids = BTreeMap::from([("spec_id".to_string(), spec_id.clone())]);
        match self
            .latest_body("spec_revisions", "spec_id", &spec_id)
            .await?
        {
            Some(existing) if existing.trim() == body.trim() => {
                return self.record(event, ids).await
            }
            Some(_) => return Ok(conflict("spec_exists")),
            None => {}
        }
        crate::spec_hierarchy::import_spec_without_plan(
            self.pool,
            crate::spec_hierarchy::NewSpecWithoutPlan {
                project_id: project,
                spec_id: spec_id.clone(),
                spec_title: title,
                spec_body: body,
                session_id: session,
                turn_id: turn,
            },
        )
        .await
        .map_err(store_error)?;
        self.record(event, ids).await
    }

    async fn plan_created(&self, event: &Validated) -> Result<Decision, ImportError> {
        let payload = &event.event.payload;
        let (Some(title), Some(body)) = (text(payload, "title"), text(payload, "body")) else {
            return Ok(conflict("missing_title_or_body"));
        };
        let refs = event.event.references.clone().unwrap_or_default();
        let Some(spec_ref) = refs.spec_id else {
            return Ok(conflict("missing_spec_id"));
        };
        let spec_id = self.resolve(IdKind::Spec, &spec_ref, event).await?;
        let wanted = refs.plan_id.unwrap_or_else(|| format!("offline:{title}"));
        let plan_id = self.resolve(IdKind::Plan, &wanted, event).await?;
        let (session, turn) = self.session_and_turn(event).await?;
        let project = self.spec_project(Some(&spec_id)).await?;
        let ids = BTreeMap::from([
            ("spec_id".to_string(), spec_id.clone()),
            ("plan_id".to_string(), plan_id.clone()),
        ]);
        match self
            .latest_body("plan_revisions", "plan_id", &plan_id)
            .await?
        {
            Some(existing) if existing.trim() == body.trim() => {
                return self.record(event, ids).await
            }
            Some(_) => return Ok(conflict("plan_exists")),
            None => {}
        }
        match crate::spec_hierarchy::create_alternative_plan(
            self.pool,
            crate::spec_hierarchy::NewAlternativePlan {
                project_id: project,
                spec_id,
                plan_id,
                plan_title: title,
                plan_body: body,
                session_id: session,
                turn_id: turn,
                agent_id: Some(event.event.source.agent.clone()),
            },
        )
        .await
        {
            Ok(_) => self.record(event, ids).await,
            // The spec may still be on its way in another event.
            Err(e) if e == "missing spec" => Ok(Decision::Deferred {
                reason: "dependency_pending: spec".into(),
            }),
            Err(e) => Ok(conflict(&format!("plan_rejected: {e}"))),
        }
    }

    async fn revised(&self, event: &Validated, spec: bool) -> Result<Decision, ImportError> {
        let payload = &event.event.payload;
        let Some(body) = text(payload, "body") else {
            return Ok(conflict("missing_body"));
        };
        let Some(based_on) = payload.get("based_on_revision").and_then(Value::as_i64) else {
            return Ok(conflict("missing_based_on_revision"));
        };
        let refs = event.event.references.clone().unwrap_or_default();
        let (kind, wanted, table, key) = if spec {
            (IdKind::Spec, refs.spec_id, "spec_revisions", "spec_id")
        } else {
            (IdKind::Plan, refs.plan_id, "plan_revisions", "plan_id")
        };
        let Some(wanted) = wanted else {
            return Ok(conflict(if spec {
                "missing_spec_id"
            } else {
                "missing_plan_id"
            }));
        };
        let id = self.resolve(kind, &wanted, event).await?;
        let (session, turn) = self.session_and_turn(event).await?;
        let ids = BTreeMap::from([(key.to_string(), id.clone())]);
        let result = if spec {
            crate::spec_hierarchy::revise_spec(
                self.pool,
                crate::spec_hierarchy::SpecEdit {
                    spec_id: id.clone(),
                    based_on,
                    body: body.clone(),
                    session_id: session,
                    turn_id: turn,
                },
            )
            .await
        } else {
            crate::spec_hierarchy::revise_plan(
                self.pool,
                crate::spec_hierarchy::PlanEdit {
                    plan_id: id.clone(),
                    based_on,
                    body: body.clone(),
                    session_id: session,
                    turn_id: turn,
                    agent_id: Some(event.event.source.agent.clone()),
                },
            )
            .await
        };
        match result {
            Ok(version) => {
                let mut ids = ids;
                ids.insert("version".into(), version.to_string());
                self.record(event, ids).await
            }
            // A replay after a crash finds its own revision on top.
            Err(_)
                if self
                    .latest_body(table, key, &id)
                    .await?
                    .is_some_and(|b| b.trim() == body.trim()) =>
            {
                self.record(event, ids).await
            }
            Err(e) if e == crate::spec_hierarchy::CONFLICT => Ok(conflict("stale_revision")),
            Err(e) if e.starts_with("missing") => Ok(Decision::Deferred {
                reason: format!("dependency_pending: {e}"),
            }),
            Err(e) => Ok(conflict(&format!("revision_rejected: {e}"))),
        }
    }

    async fn context_updated(&self, event: &Validated) -> Result<Decision, ImportError> {
        let Some(session) = event.event.session_id.as_deref() else {
            return Ok(conflict("missing_session_id"));
        };
        let session = self.resolve(IdKind::Session, session, event).await?;
        let index = match crate::IndexView::of_project(self.pool).await {
            Ok(index) => index,
            Err(_) => {
                return Ok(Decision::Deferred {
                    reason: "index_unavailable".into(),
                })
            }
        };
        let payload = &event.event.payload;
        let mut request = json!({ "action": "add" });
        for key in [
            "facts",
            "decisions",
            "files",
            "symbols",
            "open_questions",
            "objective",
        ] {
            if let Some(value) = payload.get(key) {
                request[key] = value.clone();
            }
        }
        match crate::working_context_apply(&self.root, &session, &request, index.fingerprint())
            .await
        {
            Ok(_) => {
                self.record(event, BTreeMap::from([("session_id".to_string(), session)]))
                    .await
            }
            Err(e) if e.contains("is off") => Ok(Decision::Deferred {
                reason: "working_context_disabled".into(),
            }),
            Err(e) if e.contains("index unavailable") => Ok(Decision::Deferred {
                reason: "index_unavailable".into(),
            }),
            Err(e) => Ok(conflict(&format!("context_rejected: {e}"))),
        }
    }
}

impl FullImporter<'_> {
    /// Keep the agent's own chat id the way the online tools keep it: on the
    /// session in the session registry (`register_session`, its
    /// `external_chat_id`), with the event's capture time. Visibility only,
    /// as online: a failure is logged and never undoes the import.
    async fn register_agent_chat(&self, event: &Validated) {
        let (Some(session), Some(chat)) = (
            event.event.session_id.as_deref(),
            event.event.agent_chat_id.as_deref(),
        ) else {
            return;
        };
        let session = match self.resolve(IdKind::Session, session, event).await {
            Ok(id) => id,
            Err(e) => {
                tracing::warn!(target: "ax::offline", "agent chat id not kept: {e}");
                return;
            }
        };
        let now = crate::session_registry::now_ms();
        let input = crate::RegisterSession {
            session_id: session.clone(),
            source: "offline".into(),
            agent: Some(event.event.source.agent.clone()),
            external_chat_id: Some(chat.to_string()),
            at_ms: Some(ax_offline::validate::capture_time_ms(&event.event, now).unwrap_or(now)),
            ..crate::RegisterSession::default()
        };
        if let Err(e) = crate::register_session(&self.root, input).await {
            tracing::warn!(target: "ax::offline", "session registry: {session} not registered ({e})");
        }
    }
}

impl Importer for FullImporter<'_> {
    async fn applied(&mut self, event_id: &str) -> Result<Option<AppliedRecord>, ImportError> {
        self.inner.applied(event_id).await
    }

    async fn permitted(&mut self, event: &Validated) -> Result<Option<String>, ImportError> {
        self.inner.permitted(event).await
    }

    async fn apply(&mut self, event: &Validated) -> Result<Decision, ImportError> {
        let decision = match event.event_type {
            EventType::SpecCreated => self.spec_created(event).await,
            EventType::SpecUpdated => self.revised(event, true).await,
            EventType::PlanCreated => self.plan_created(event).await,
            EventType::PlanUpdated => self.revised(event, false).await,
            EventType::ContextUpdated => self.context_updated(event).await,
            _ => self.inner.apply(event).await,
        }?;
        if matches!(decision, Decision::Accepted { .. }) {
            self.register_agent_chat(event).await;
        }
        Ok(decision)
    }
}

/// What one automatic sync did, including the snapshot refresh.
#[derive(Debug)]
pub struct SyncResult {
    pub outcome: SyncOutcome,
    /// The snapshot written in this sync, if it was due.
    pub snapshot: Option<PathBuf>,
    pub snapshot_error: Option<String>,
    /// Why nothing was imported although offline import is enabled: the
    /// `transports` configuration forbids the offline transport (OD-15).
    /// The outcome is then [`SyncOutcome::Disabled`] and the spooled events
    /// stay pending.
    pub refusal: Option<String>,
}

/// Preflight's sync: create the spool if the project has `.ax`, import
/// within `budget`, refresh the snapshot when it is older than
/// [`SNAPSHOT_INTERVAL`].
pub async fn sync(root: &Path, pool: &SqlitePool, worker: &str, budget: SyncBudget) -> SyncResult {
    let started = std::time::Instant::now();
    let (result, engine_error) = sync_inner(root, pool, worker, budget).await;
    record_run(root, worker, &result, engine_error, started.elapsed());
    result
}

/// Keep the metrics of a run that reached a spool and log what is worth a
/// line: a failure the first time, when it changes and at 2, 4, 8, …
/// repeats, and the recovery after failures (Phase G).
fn record_run(
    root: &Path,
    trigger: &str,
    result: &SyncResult,
    engine_error: Option<String>,
    took: Duration,
) {
    use ax_offline::metrics::{LogLine, RunCounts, SyncRun};
    let (outcome, error, counts) = match (&result.outcome, engine_error) {
        (SyncOutcome::Disabled | SyncOutcome::NoSpool, _) => return,
        (_, Some(e)) => ("error".to_string(), Some(e), None),
        (SyncOutcome::Idle, None) => ("idle".to_string(), None, None),
        (SyncOutcome::ProjectMismatch { manifest, database }, None) => (
            "project_mismatch".to_string(),
            Some(format!(
                "the spool belongs to project {manifest}, the database is {database}"
            )),
            None,
        ),
        (SyncOutcome::Ran(r), None) => {
            let counts = RunCounts {
                accepted: r.accepted,
                already_imported: r.already_imported,
                deferred: r.deferred,
                conflicts: r.conflicts,
                rejected: r.rejected,
            };
            let outcome = if r.store_error.is_some() {
                "store_unavailable"
            } else if r.budget_exhausted {
                "partial"
            } else {
                "done"
            };
            (outcome.to_string(), r.store_error.clone(), Some(counts))
        }
    };
    let Ok(spool) = Spool::open(root, Limits::default()) else {
        return;
    };
    // An idle check is preflight's common case; writing the state file each
    // time would put an fsync on every turn (Phase H, PERF-001). It is
    // recorded only when it ends a failure streak, so the recovery is logged.
    if outcome == "idle"
        && error.is_none()
        && ax_offline::metrics::load(&spool).consecutive_failures == 0
    {
        return;
    }
    let run = SyncRun {
        trigger: trigger.to_string(),
        outcome,
        duration_ms: took.as_millis().min(u128::from(u64::MAX)) as u64,
        error,
        counts,
    };
    match ax_offline::metrics::record(&spool, &run, SystemTime::now()) {
        Ok(LogLine::Failure {
            error,
            consecutive,
            repeats,
        }) => tracing::warn!(
            target: "ax::offline",
            trigger, consecutive, held_back = repeats,
            "offline import failed: {error}"
        ),
        Ok(LogLine::Recovered { failures }) => tracing::info!(
            target: "ax::offline",
            trigger, failures,
            "offline import works again"
        ),
        Ok(LogLine::Quiet) => {}
        Err(e) => tracing::debug!(target: "ax::offline", "sync metrics not written: {e}"),
    }
}

async fn sync_inner(
    root: &Path,
    pool: &SqlitePool,
    worker: &str,
    budget: SyncBudget,
) -> (SyncResult, Option<String>) {
    let config = ax_offline::config::load(root).config;
    if !config.enabled {
        let result = SyncResult {
            outcome: SyncOutcome::Disabled,
            snapshot: None,
            snapshot_error: None,
            refusal: None,
        };
        return (result, None);
    }
    // A forbidden offline transport: no spool is created, nothing is
    // imported (the events stay pending) and no snapshot is written for
    // offline agents (OD-15).
    if let Some(refusal) = ax_offline::config::offline_refusal(root) {
        let result = SyncResult {
            outcome: SyncOutcome::Disabled,
            snapshot: None,
            snapshot_error: None,
            refusal: Some(refusal),
        };
        return (result, None);
    }
    let mut snapshot_error = None;
    if root.join(".ax").is_dir() && !Spool::root_for(root).is_dir() {
        match project_identity(pool).await {
            Ok(project) => {
                if let Err(e) = Spool::init(root, Some(&project), config.limits()) {
                    snapshot_error = Some(format!("spool: {e}"));
                }
            }
            Err(e) => snapshot_error = Some(e.to_string()),
        }
    }
    let mut importer = FullImporter::new(pool, root);
    let outcome = match sync_offline_with(root, pool, worker, budget, &mut importer).await {
        Ok(outcome) => outcome,
        Err(e) => {
            let result = SyncResult {
                outcome: SyncOutcome::Idle,
                snapshot: None,
                snapshot_error: Some(e.to_string()),
                refusal: None,
            };
            return (result, Some(e.to_string()));
        }
    };
    let mut snapshot = None;
    let due = config.export_context_snapshots && snapshot_due(root);
    if due {
        // An idle spool is never re-initialised, so its guide is refreshed
        // here too, at most once per snapshot interval (P04-R05-F05). A
        // guide a person edited is kept.
        if let Ok(spool) = Spool::open(root, config.limits()) {
            let _ = spool.refresh_protocol();
        }
    }
    if due
        && !matches!(
            outcome,
            SyncOutcome::ProjectMismatch { .. } | SyncOutcome::Disabled
        )
    {
        match export_snapshot(root, pool).await {
            Ok(path) => snapshot = Some(path),
            Err(e) => snapshot_error = Some(e),
        }
    }
    let result = SyncResult {
        outcome,
        snapshot,
        snapshot_error,
        refusal: None,
    };
    (result, None)
}

/// A sync started by `trigger`, as `ax.json` allows it: `None` when the
/// configuration switches this trigger off. Preflight uses the configured
/// preflight budget; every other trigger imports the whole spool (bounded in
/// time) and then prunes acknowledged events past retention, or right away
/// when `archive_synced_events` is false.
pub async fn sync_for(root: &Path, pool: &SqlitePool, trigger: Trigger) -> Option<SyncResult> {
    let config = ax_offline::config::load(root).config;
    if !config.trigger_allowed(trigger) {
        return None;
    }
    let budget = match trigger {
        Trigger::Preflight => SyncBudget::preflight(&config),
        _ => SyncBudget::FULL,
    };
    let result = sync(root, pool, trigger.as_str(), budget).await;
    if trigger != Trigger::Preflight && result.refusal.is_none() {
        if let Ok(spool) = Spool::open(root, config.limits()) {
            let retention = if config.archive_synced_events {
                config.limits().retention
            } else {
                Duration::ZERO
            };
            let _ = spool.prune_with(SystemTime::now(), retention, false);
            prune_submitter_records(pool, &spool).await;
        }
    }
    Some(result)
}

/// Authorize a destructive event waiting in `conflicts/` (today only
/// `memory.deleted`) and queue it again; the next import applies it. Only
/// for a person's explicit decision: the CLI asks for `--yes`, the MCP tool
/// refuses it.
pub async fn authorize_destructive(
    root: &Path,
    pool: &SqlitePool,
    event_id: &str,
    actor: &str,
    note: Option<&str>,
) -> Result<ax_offline::ops::Resolved, String> {
    let config = ax_offline::config::load(root).config;
    let spool = Spool::open(root, config.limits()).map_err(|e| e.to_string())?;
    let found = ax_offline::ops::inspect(&spool, event_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("no event {event_id}"))?;
    if found.folder != SpoolDir::Conflicts.name() {
        return Err(format!(
            "event {event_id} is in {}/, not in conflicts/",
            found.folder
        ));
    }
    let event_type = found
        .envelope
        .as_ref()
        .and_then(|e| e.get("event_type"))
        .and_then(Value::as_str)
        .and_then(EventType::parse);
    if !event_type.is_some_and(EventType::is_destructive) {
        return Err(format!(
            "event {event_id} is not destructive; use resolve retry or dismiss"
        ));
    }
    ax_memory::offline::authorize_destructive(pool, event_id, &found.content_hash)
        .await
        .map_err(|e| e.to_string())?;
    let previous = spool
        .relocate(event_id, SpoolDir::Conflicts, SpoolDir::Pending, None)
        .map_err(|e| e.to_string())?;
    spool
        .append_audit(&json!({
            "event_id": event_id,
            "action": "apply",
            "from": "conflicts",
            "to": "pending",
            "previous_reason": previous,
            "content_hash": found.content_hash,
            "actor": actor,
            "note": note,
            "at": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        }))
        .map_err(|e| e.to_string())?;
    Ok(ax_offline::ops::Resolved {
        event_id: event_id.to_string(),
        from: SpoolDir::Conflicts.name(),
        to: SpoolDir::Pending.name(),
        previous_reason: previous,
    })
}

/// Most events one remote import call accepts.
pub const MAX_SUBMITTED_EVENTS: usize = 100;

/// Server side of a remote upload (SPEC.md section 5.3): the client sent
/// `(event_id, event JSON)` pairs because this server cannot read its files.
/// Each is published into this project's spool as untrusted input, the
/// spool is imported, and the receipt of every submitted event is returned.
/// An event decided before (a resend after a lost answer) gets its stored
/// receipt back without being imported twice.
///
/// The events are imported under `submitter`, the authority of whoever sent
/// them: a remote caller's grants ([`ax_offline::Submitter::Remote`]) may
/// apply only the event types whose online write those grants allow; the
/// others get the receipt `unauthorized` (T12, OD-14).
pub async fn import_submitted(
    root: &Path,
    pool: &SqlitePool,
    events: &[(String, String)],
    submitter: &ax_offline::Submitter,
) -> Result<Vec<ax_offline::Receipt>, String> {
    import_submitted_from(root, pool, events, None, submitter).await
}

/// [`import_submitted`] plus what the uploading client says about its own
/// spool; kept as that client's last known state (SPEC.md section 5.5).
///
/// Refused as a whole, before anything is written, when offline import is
/// disabled or the `transports` configuration forbids the offline
/// transport (OD-15); the client keeps its events.
pub async fn import_submitted_from(
    root: &Path,
    pool: &SqlitePool,
    events: &[(String, String)],
    client: Option<ax_offline::clients::ClientReport>,
    submitter: &ax_offline::Submitter,
) -> Result<Vec<ax_offline::Receipt>, String> {
    import_submitted_as(root, pool, events, client, submitter, None).await
}

/// [`import_submitted_from`] that also names the uploading `principal` (as
/// the remote server names its caller, for example `client:<client id>`).
/// It is stored with each event's submitter record, so an import after a
/// revocation denies the event ([`ax_memory::offline::set_principal_check`],
/// P04-C01-F02). An import in a process where no check is registered denies
/// it as `submitter_unverifiable` (P05-R06-F02).
///
/// The submitter record is written only for an id the spool does not hold
/// yet, and it is bound to the uploaded bytes (P04-C01-F01): an upload
/// under the id of an event already published (pending, waiting, set aside
/// or synced) never changes that event's authority, whether the upload is
/// refused as `event_id_reused` or carries the same bytes.
///
/// The record is inserted only when none exists, and an upload publishes
/// its bytes only when the stored record is bound to them (P05-R06-F01).
/// Of two uploads that race with one new id and different bytes, the one
/// whose record went in first may publish; the other is refused as
/// `event_id_reused` before it publishes anything. Bytes that reach the
/// spool under a record for other bytes anyway are denied at import as
/// `submitter_mismatch`, never applied with the local authority.
pub async fn import_submitted_as(
    root: &Path,
    pool: &SqlitePool,
    events: &[(String, String)],
    client: Option<ax_offline::clients::ClientReport>,
    submitter: &ax_offline::Submitter,
    principal: Option<&str>,
) -> Result<Vec<ax_offline::Receipt>, String> {
    use ax_offline::{PublishOutcome, Receipt, ReceiptStatus, SpoolError};
    if events.len() > MAX_SUBMITTED_EVENTS {
        return Err(format!("at most {MAX_SUBMITTED_EVENTS} events per call"));
    }
    let config = ax_offline::config::load(root).config;
    if !config.enabled {
        return Err("offline import is disabled for this project".into());
    }
    if let Some(refusal) = ax_offline::config::offline_refusal(root) {
        return Err(refusal);
    }
    let project = project_identity(pool).await.map_err(|e| e.to_string())?;
    let (spool, _) =
        Spool::init(root, Some(&project), config.limits()).map_err(|e| e.to_string())?;
    if let Some(report) = client {
        // Visibility only: a failure to keep it never blocks the upload.
        if let Err(e) = ax_offline::clients::record(&spool, report, SystemTime::now()) {
            tracing::debug!(target: "ax::offline", "client report not kept: {e}");
        }
    }
    let mut receipts: BTreeMap<String, Receipt> = BTreeMap::new();
    let mut queued = Vec::new();
    for (event_id, body) in events {
        let hash = ax_offline::validate::content_hash(body.as_bytes());
        if let Ok(Some(previous)) = spool.receipt(event_id) {
            if previous.content_hash == hash && previous.status != ReceiptStatus::Deferred {
                receipts.insert(event_id.clone(), previous);
                continue;
            }
        }
        let refuse = |status: ReceiptStatus, reason: &str| {
            let mut r = Receipt::new(event_id, &project, status, &hash);
            r.reason = Some(reason.into());
            r
        };
        // The authority goes in before the event, so every import that
        // meets it (this one, or a later preflight sync if it has to wait)
        // checks it against the submitter, never as a local event. Only for
        // an id the spool does not hold: an event already published keeps
        // the authority it was published under.
        if ax_offline::ids::is_valid_event_id(event_id) && !held_by_spool(&spool, event_id) {
            let record = ax_memory::offline::SubmitterRecord {
                submitter: submitter.clone(),
                content_hash: Some(hash.clone()),
                principal: principal.map(str::to_string),
            };
            let claim = ax_memory::offline::record_submitter_for(pool, event_id, &record)
                .await
                .map_err(|e| e.to_string())?;
            if claim == ax_memory::offline::SubmitterClaim::Conflicting {
                // Another upload under this id holds the record with other
                // bytes: these bytes are never published under it.
                receipts.insert(
                    event_id.clone(),
                    refuse(ReceiptStatus::Conflict, "event_id_reused"),
                );
                continue;
            }
        }
        match spool.publish_bytes(event_id, body.as_bytes()) {
            Ok(PublishOutcome::Published | PublishOutcome::AlreadyPublished) => {
                queued.push(event_id.clone())
            }
            Err(SpoolError::InvalidEventId) => {
                receipts.insert(
                    event_id.clone(),
                    refuse(ReceiptStatus::Rejected, "invalid_envelope"),
                );
            }
            Err(SpoolError::TooLarge { .. }) => {
                receipts.insert(
                    event_id.clone(),
                    refuse(ReceiptStatus::Rejected, "too_large"),
                );
            }
            Err(SpoolError::Collision { .. }) => {
                receipts.insert(
                    event_id.clone(),
                    refuse(ReceiptStatus::Conflict, "event_id_reused"),
                );
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    if !queued.is_empty() {
        let mut importer = FullImporter::new(pool, root);
        sync_offline_with(root, pool, "remote-import", SyncBudget::FULL, &mut importer)
            .await
            .map_err(|e| e.to_string())?;
        prune_submitter_records(pool, &spool).await;
    }
    for event_id in queued {
        let hash = events
            .iter()
            .find(|(id, _)| *id == event_id)
            .map(|(_, b)| ax_offline::validate::content_hash(b.as_bytes()))
            .unwrap_or_default();
        let receipt = match spool.receipt(&event_id) {
            Ok(Some(r)) if r.content_hash == hash => r,
            _ => {
                let mut r = Receipt::new(&event_id, &project, ReceiptStatus::Deferred, &hash);
                r.reason = Some("queued".into());
                r
            }
        };
        receipts.insert(event_id, receipt);
    }
    Ok(events
        .iter()
        .filter_map(|(id, _)| receipts.get(id).cloned())
        .collect())
}

/// Whether the spool holds an event file under `event_id` in any lifecycle
/// folder. Anything but a clean absence counts as held.
fn held_by_spool(spool: &Spool, event_id: &str) -> bool {
    [
        SpoolDir::Pending,
        SpoolDir::Processing,
        SpoolDir::Synced,
        SpoolDir::Conflicts,
        SpoolDir::Rejected,
    ]
    .into_iter()
    .any(|dir| {
        !matches!(
            std::fs::symlink_metadata(spool.dir(dir).join(format!("{event_id}.json"))),
            Err(ref e) if e.kind() == std::io::ErrorKind::NotFound
        )
    })
}

/// Drop the submitter records no import needs any more (applied events,
/// events gone from the spool; P04-C01-F05). A failure only leaves rows for
/// the next run.
async fn prune_submitter_records(pool: &SqlitePool, spool: &Spool) {
    if let Err(e) =
        ax_memory::offline::prune_submitters(pool, spool, ax_memory::offline::SUBMITTER_MIN_AGE)
            .await
    {
        tracing::debug!(target: "ax::offline", "submitter records not pruned: {e}");
    }
}

/// A sync result as JSON for `ax offline sync`, `ax_offline sync` and the
/// `offline` field of preflight.
pub fn result_json(result: &SyncResult) -> Value {
    let import = match &result.outcome {
        SyncOutcome::NoSpool => json!({"status": "no_spool"}),
        SyncOutcome::Idle => json!({"status": "idle"}),
        SyncOutcome::Disabled => match &result.refusal {
            // BLOCKED by configuration: the events stay pending.
            Some(reason) => json!({"status": "forbidden", "reason": reason}),
            None => json!({"status": "disabled"}),
        },
        SyncOutcome::ProjectMismatch { manifest, database } => {
            json!({"status": "project_mismatch", "manifest": manifest, "database": database})
        }
        SyncOutcome::Ran(r) => json!({
            "status": if r.store_error.is_some() { "store_unavailable" } else if r.budget_exhausted { "partial" } else { "done" },
            "accepted": r.accepted,
            "alreadyImported": r.already_imported,
            "deferred": r.deferred,
            "conflicts": r.conflicts,
            "unauthorized": r.unauthorized,
            "rejected": r.rejected,
        }),
    };
    json!({
        "import": import,
        "snapshot": result.snapshot.as_ref().map(|p| p.display().to_string()),
        "snapshotError": result.snapshot_error,
    })
}

/// Status of the spool for `ax offline status` and `ax_offline status`.
pub async fn status_json(root: &Path, pool: Option<&SqlitePool>) -> Value {
    let loaded = ax_offline::config::load(root);
    // Set when the transports configuration forbids the offline transport:
    // nothing is published or imported, and pending events wait (OD-15).
    let refusal = ax_offline::config::offline_refusal(root);
    // What was noticed reading the transports settings (a broken file, a
    // project that tried to permit what the machine forbids): the reason a
    // refusal may stand, such as a broken project file that forbids every
    // transport except the CLI until it is fixed (OD-18).
    let transport_warnings = ax_offline::config::load_transports(root).warnings;
    let database = match pool {
        Some(pool) => project_identity(pool).await.ok(),
        None => None,
    };
    let spool = match Spool::open(root, loaded.config.limits()) {
        Ok(spool) => spool,
        Err(e) => {
            return json!({
                "spool": Value::Null,
                "error": e.to_string(),
                "enabled": loaded.config.enabled,
                "transportRefusal": refusal,
                "transportWarnings": transport_warnings,
                "databaseProject": database,
                "configWarnings": loaded.warnings,
            })
        }
    };
    let now = SystemTime::now();
    let status = spool.status(now).map_err(|e| e.to_string());
    let view = ax_offline::reconstruct(&spool, now).ok();
    json!({
        "spool": spool.root().display().to_string(),
        "enabled": loaded.config.enabled,
        "transportRefusal": refusal,
        "transportWarnings": transport_warnings,
        "databaseProject": database,
        "status": status.as_ref().ok(),
        "statusError": status.as_ref().err(),
        "lifecycle": status.as_ref().ok().map(lifecycle_json),
        "snapshot": view.as_ref().map(|v| json!({
            "present": v.snapshot.is_some(),
            "stale": v.stale,
            "validUntil": v.snapshot.as_ref().and_then(|s| s.data.get("valid_until").cloned()),
        })),
        "configWarnings": loaded.warnings,
        "sync": ax_offline::metrics::load(&spool),
        "snapshotAgeSeconds": snapshot_age_seconds(root),
        "triggers": {
            "autoSync": loaded.config.auto_sync,
            "startup": loaded.config.trigger_allowed(Trigger::Startup),
            "preflight": loaded.config.trigger_allowed(Trigger::Preflight),
            "reconnect": loaded.config.trigger_allowed(Trigger::Reconnect),
            "periodicSeconds": if loaded.config.trigger_allowed(Trigger::Periodic) { loaded.config.sync_interval_seconds } else { 0 },
        },
    })
}

/// Where the spool's events stand, each event in exactly one count:
/// `pending` is spooled and not applied (waiting, incomplete or being
/// imported right now), `committed` is applied to ax (receipt `accepted` or
/// `already_imported`, archived in `synced/` or already pruned from it),
/// `unauthorized` was denied by the permissions in force at import,
/// `conflicts` waits for a person for another reason, and `rejected` is
/// invalid. `unauthorized` and
/// `conflicts` both wait in `conflicts/` and are never applied without a
/// person's decision.
fn lifecycle_json(s: &ax_offline::SpoolStatus) -> Value {
    json!({
        "pending": s.pending + s.pending_incomplete + s.processing,
        "committed": s.committed,
        "unauthorized": s.unauthorized,
        "conflicts": s.conflicts.saturating_sub(s.unauthorized),
        "rejected": s.rejected,
    })
}

/// Seconds since the context snapshot was written; `None` without one.
fn snapshot_age_seconds(root: &Path) -> Option<u64> {
    let modified = std::fs::metadata(snapshot_path(root))
        .and_then(|m| m.modified())
        .ok()?;
    Some(
        SystemTime::now()
            .duration_since(modified)
            .unwrap_or_default()
            .as_secs(),
    )
}

/// `ax_offline settings`: the settings in force, what the project file
/// sets, and which keys the user file sets (names only).
pub fn settings_json(root: &Path) -> Value {
    let loaded = ax_offline::config::load(root);
    json!({
        "effective": loaded.config,
        "project": ax_offline::config::project_section(root),
        "projectFile": ax_offline::config::project_config_path(root).display().to_string(),
        "userKeys": ax_offline::config::user_keys(),
        "warnings": loaded.warnings,
    })
}

fn snapshot_path(root: &Path) -> PathBuf {
    Spool::root_for(root)
        .join(SpoolDir::Context.name())
        .join(SNAPSHOT_FILE)
}

fn snapshot_due(root: &Path) -> bool {
    if !Spool::root_for(root).is_dir() {
        return false;
    }
    std::fs::metadata(snapshot_path(root))
        .and_then(|m| m.modified())
        .map(|t| {
            SystemTime::now()
                .duration_since(t)
                .map_or(true, |age| age >= SNAPSHOT_INTERVAL)
        })
        .unwrap_or(true)
}

fn rfc3339(t: SystemTime) -> String {
    chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// Write `.ax/offline/context/latest.json`: what an agent needs to keep
/// working without ax. Never the database itself: titles, statuses,
/// objectives and recent decisions, no turn prompts, no rule bodies.
pub async fn export_snapshot(root: &Path, pool: &SqlitePool) -> Result<PathBuf, String> {
    let spool = Spool::open(root, Limits::default()).map_err(|e| e.to_string())?;
    let project = project_identity(pool).await.map_err(|e| e.to_string())?;
    let mut limitations = vec![
        "turn prompts and outcomes are not included".to_string(),
        "rule and skill bodies are not included; read .agents/ for them".to_string(),
        "authorization is not cached: a refused action stays refused offline".to_string(),
    ];

    let sessions: Vec<(String, i64)> = sqlx::query_as(
        "SELECT id, updated_at FROM agent_sessions ORDER BY updated_at DESC LIMIT 5",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_else(|e| {
        limitations.push(format!("sessions unavailable: {e}"));
        Vec::new()
    });
    let mut session_items = Vec::new();
    for (id, updated_at) in sessions {
        let turns: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM agent_turns WHERE session_id = ?")
                .bind(&id)
                .fetch_one(pool)
                .await
                .unwrap_or(0);
        session_items
            .push(json!({ "session_id": id, "updated_at_ms": updated_at, "turns": turns }));
    }
    let contexts = match crate::list_project_working_contexts(root, 5, 0).await {
        Ok((list, _total)) => list
            .into_iter()
            .take(5)
            .map(|c| {
                json!({
                    "session_id": c.chat,
                    "objective": c.context.objective,
                    "decisions": c.context.decisions,
                    "open_questions": c.context.open_questions,
                    "files": c.context.files,
                })
            })
            .collect::<Vec<_>>(),
        Err(e) => {
            limitations.push(format!("working context unavailable: {e}"));
            Vec::new()
        }
    };
    let specs = match crate::list_specs(pool).await {
        Ok(list) => list
            .into_iter()
            .take(20)
            .map(|s| {
                json!({
                    "spec_id": s.id,
                    "title": s.title,
                    "latest_status": s.latest_status,
                    "approved_version": s.approved_version,
                    "revisions": s.revision_count,
                })
            })
            .collect::<Vec<_>>(),
        Err(e) => {
            limitations.push(format!("specs unavailable: {e}"));
            Vec::new()
        }
    };
    let decisions: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT id, title, updated_at FROM memories
         WHERE kind IN ('decision', 'convention', 'lesson') AND enabled = 1 AND status = 'active'
         ORDER BY updated_at DESC LIMIT 20",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_else(|e| {
        limitations.push(format!("decisions unavailable: {e}"));
        Vec::new()
    });
    let rules: Vec<(String, String)> = sqlx::query_as(
        "SELECT name, level FROM policy_rules WHERE status = 'approved' OR status = 'active' ORDER BY name",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_else(|_| Vec::new());
    let pending = spool.status(SystemTime::now()).ok();

    let now = SystemTime::now();
    let partial = limitations.iter().any(|l| l.contains("unavailable"));
    let mut snapshot = Snapshot::new(
        "context",
        project.clone(),
        "local",
        json!({
            "valid_until": rfc3339(now + SNAPSHOT_VALIDITY),
            "project": { "project_id": project },
            "sessions": session_items,
            "working_context": contexts,
            "specs": specs,
            "recent_decisions": decisions
                .into_iter()
                .map(|(id, title, at)| json!({ "memory_id": id, "title": title, "updated_at_ms": at }))
                .collect::<Vec<_>>(),
            "rules": rules
                .into_iter()
                .map(|(name, level)| json!({ "name": name, "level": level }))
                .collect::<Vec<_>>(),
            "spool": pending.map(|s| serde_json::to_value(s).unwrap_or(Value::Null)),
        }),
    );
    // A value that reads as a credential (a memory title, a note) is withheld;
    // the rest of the snapshot is still written.
    let withheld = ax_offline::validate::withhold_credentials_in_snapshot(&mut snapshot.data);
    if withheld > 0 {
        limitations.push(format!(
            "{withheld} value(s) withheld: they read as a credential"
        ));
    }
    snapshot.completeness = if partial || withheld > 0 {
        "partial"
    } else {
        "complete"
    }
    .into();
    snapshot.classification = "internal".into();
    snapshot.limitations = limitations;
    let bytes = serde_json::to_vec_pretty(&snapshot).map_err(|e| e.to_string())?;
    if let Some(field) = ax_offline::validate::find_credential_in_snapshot(
        &serde_json::to_value(&snapshot).unwrap_or(Value::Null),
    ) {
        return Err(format!("snapshot not written: {field}"));
    }
    let path = snapshot_path(root);
    spool
        .write_atomic(&path, &bytes)
        .map_err(|e| e.to_string())?;
    Ok(path)
}

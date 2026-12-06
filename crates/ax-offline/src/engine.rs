//! The recovery engine: moves spool events into ax through an [`Importer`].
//!
//! The engine owns the file side (claims, validation, ordering, receipts,
//! lifecycle folders). The importer owns the database side and must make each
//! application idempotent: it records the event id and content hash in the
//! same transaction as the change (`offline_applied`). Delivery is
//! at-least-once; a crash at any point leaves an event that is either still
//! pending, or applied and recognised as `already_imported` when it comes
//! back.
//!
//! Order: events in one batch are processed by `(stream_id, sequence)`. An
//! event whose `depends_on` names an event that is not applied waits: it is
//! postponed while the dependency is in the same batch, and deferred
//! otherwise. Nothing is rejected for a missing dependency.

use std::collections::{BTreeMap, HashSet};
use std::time::{Instant, SystemTime};

use serde_json::Value;

use crate::model::{Receipt, ReceiptStatus};
use crate::spool::{ClaimedEvent, Spool, SpoolDir, SpoolError};
use crate::validate::{validate_event, Validated};

/// `content_hash` of an `offline_applied` row written by an online `ax
/// remember` / `ax_remember` that carried this operation id. A spooled copy
/// of the same operation (written after an ambiguous answer) is then
/// `already_imported`, whatever its bytes.
pub const ONLINE_CONTENT_HASH: &str = "online";

/// What the database already holds for one event id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedRecord {
    pub content_hash: String,
    pub canonical_ids: BTreeMap<String, String>,
}

/// The importer's decision for one valid event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Applied now. `canonical_ids` names what was created or changed.
    Accepted {
        canonical_ids: BTreeMap<String, String>,
    },
    /// The same event was applied before (lost acknowledgement, replay).
    AlreadyImported {
        canonical_ids: BTreeMap<String, String>,
    },
    /// Not applied, kept in `conflicts/` for an authorized resolution.
    /// `reason` is a short code such as `event_id_reused` or `stale_revision`.
    Conflict { reason: String },
    /// Not applied now, tried again later (for example
    /// `importer_unavailable` for a type this ax cannot apply yet).
    Deferred { reason: String },
    /// Not applied: the permissions in force at import deny this write
    /// (decision 5 of the P04 plan: current permissions apply at import, not
    /// at capture). Kept in `conflicts/` with receipt `unauthorized` for a
    /// person to review; never retried automatically. `reason` is a short
    /// code such as `foreign_memory_path`.
    Unauthorized { reason: String },
}

/// The store failed (locked, full, unreachable). The event is deferred and
/// the run stops; it is never counted as a decision about the event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportError {
    pub detail: String,
}

impl ImportError {
    pub fn new(detail: impl Into<String>) -> Self {
        Self {
            detail: detail.into(),
        }
    }
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.detail)
    }
}

/// The database side of recovery. Implemented over the ax database
/// (`ax_memory::offline`); tests use an in-memory fake.
#[allow(async_fn_in_trait)]
pub trait Importer {
    /// The record for `event_id`, if that event was applied.
    async fn applied(&mut self, event_id: &str) -> Result<Option<AppliedRecord>, ImportError>;
    /// Apply one valid event. Must be idempotent: a second call with the same
    /// event returns `AlreadyImported`, and the same id with another
    /// `content_hash` returns `Conflict { reason: "event_id_reused" }`.
    async fn apply(&mut self, event: &Validated) -> Result<Decision, ImportError>;
    /// Whether the permissions in force now allow this write: `Some(reason)`
    /// denies it, and the engine records [`Decision::Unauthorized`] without
    /// calling [`Importer::apply`]. Asked only for an event that is not
    /// applied yet, so a replay of an applied event stays `already_imported`
    /// whatever changed since. The default allows everything.
    async fn permitted(&mut self, event: &Validated) -> Result<Option<String>, ImportError> {
        let _ = event;
        Ok(None)
    }
}

/// Bounds for one run, so a trigger in preflight stays cheap.
#[derive(Debug, Clone)]
pub struct RunOptions {
    /// Claim owner written into `processing/<id>.claim.json`.
    pub worker: String,
    /// Stop after this many events were decided (deferrals included).
    pub max_events: usize,
    /// Stop when this instant has passed; checked before each event.
    pub deadline: Option<Instant>,
}

impl RunOptions {
    pub fn new(worker: impl Into<String>) -> Self {
        Self {
            worker: worker.into(),
            max_events: usize::MAX,
            deadline: None,
        }
    }
}

/// Counts for one run. Every event the run touched is in exactly one count.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunReport {
    pub accepted: usize,
    pub already_imported: usize,
    pub deferred: usize,
    pub conflicts: usize,
    pub rejected: usize,
    /// Denied by the permissions in force at import; kept in `conflicts/`
    /// with receipt `unauthorized` (not counted in `conflicts`).
    pub unauthorized: usize,
    /// Claims of crashed workers returned to `pending/` at the start.
    pub released_claims: usize,
    /// Events another worker claimed first; not touched.
    pub skipped: usize,
    /// True when the budget ran out before the batch was done.
    pub budget_exhausted: bool,
    /// Why the run stopped early because the store failed.
    pub store_error: Option<String>,
}

impl RunReport {
    pub fn decided(&self) -> usize {
        self.accepted
            + self.already_imported
            + self.deferred
            + self.conflicts
            + self.rejected
            + self.unauthorized
    }
}

/// Fields read before a claim, only to order the batch and check
/// dependencies. The authoritative read is the validation after the claim.
#[derive(Debug, Clone)]
struct Planned {
    event_id: String,
    stream_id: String,
    sequence: u64,
    depends_on: Vec<String>,
}

fn plan(spool: &Spool, event_id: &str) -> Planned {
    let path = spool
        .dir(SpoolDir::Pending)
        .join(format!("{event_id}.json"));
    let value: Value = std::fs::read(&path)
        .ok()
        .filter(|b| b.len() as u64 <= spool.limits().max_event_size_bytes)
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null);
    let text = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    Planned {
        event_id: event_id.to_string(),
        stream_id: text("stream_id"),
        sequence: value.get("sequence").and_then(Value::as_u64).unwrap_or(0),
        depends_on: value
            .get("depends_on")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
    }
}

enum Readiness {
    Ready,
    /// A dependency is in this batch and not decided yet.
    Postpone,
    /// A dependency is neither applied nor in this batch.
    Wait(String),
}

/// Process the pending events of `spool` once, within the budget of
/// `options`. Spool I/O failures are returned; store failures stop the run
/// and are reported in [`RunReport::store_error`].
pub async fn run<I: Importer>(
    spool: &Spool,
    importer: &mut I,
    options: &RunOptions,
) -> Result<RunReport, SpoolError> {
    let mut report = RunReport {
        released_claims: spool.release_stale_claims(SystemTime::now())?,
        ..RunReport::default()
    };
    let manifest_project = spool.manifest()?.and_then(|m| m.project_id);
    let mut todo: Vec<Planned> = spool
        .discover(SystemTime::now())?
        .into_iter()
        .map(|d| plan(spool, &d.event_id))
        .collect();
    todo.sort_by(|a, b| {
        (a.stream_id.as_str(), a.sequence, a.event_id.as_str()).cmp(&(
            b.stream_id.as_str(),
            b.sequence,
            b.event_id.as_str(),
        ))
    });
    let mut open: HashSet<String> = todo.iter().map(|p| p.event_id.clone()).collect();
    let mut applied_now: HashSet<String> = HashSet::new();

    while !todo.is_empty() {
        let mut postponed = Vec::new();
        let mut progressed = false;
        for item in std::mem::take(&mut todo) {
            if out_of_budget(&report, options) {
                report.budget_exhausted = true;
                return Ok(report);
            }
            let readiness = match readiness(&item, importer, &applied_now, &open).await {
                Ok(r) => r,
                Err(e) => {
                    report.store_error = Some(e.detail);
                    return Ok(report);
                }
            };
            if matches!(readiness, Readiness::Postpone) {
                postponed.push(item);
                continue;
            }
            progressed = true;
            open.remove(&item.event_id);
            let Some(claimed) = spool.claim(&item.event_id, &options.worker)? else {
                report.skipped += 1;
                continue;
            };
            if let Readiness::Wait(dependency) = readiness {
                let receipt =
                    receipt_for(&claimed, deferred_project(spool), ReceiptStatus::Deferred)
                        .with_reason(format!("dependency_pending: {dependency}"));
                spool.defer(claimed, &receipt)?;
                report.deferred += 1;
                continue;
            }
            let ok = process(
                spool,
                importer,
                claimed,
                manifest_project.as_deref(),
                &mut report,
            )
            .await?;
            match ok {
                Some(true) => {
                    applied_now.insert(item.event_id.clone());
                }
                Some(false) => {}
                None => return Ok(report), // store error recorded
            }
        }
        if !progressed {
            // Only cycles are left (each waits for another in the batch).
            // Defer them all; nothing is rejected.
            for item in postponed {
                if let Some(claimed) = spool.claim(&item.event_id, &options.worker)? {
                    let receipt =
                        receipt_for(&claimed, deferred_project(spool), ReceiptStatus::Deferred)
                            .with_reason("dependency_cycle");
                    spool.defer(claimed, &receipt)?;
                    report.deferred += 1;
                } else {
                    report.skipped += 1;
                }
            }
            break;
        }
        todo = postponed;
    }
    Ok(report)
}

fn out_of_budget(report: &RunReport, options: &RunOptions) -> bool {
    report.decided() >= options.max_events || options.deadline.is_some_and(|d| Instant::now() >= d)
}

async fn readiness<I: Importer>(
    item: &Planned,
    importer: &mut I,
    applied_now: &HashSet<String>,
    open: &HashSet<String>,
) -> Result<Readiness, ImportError> {
    for dependency in &item.depends_on {
        if applied_now.contains(dependency) {
            continue;
        }
        if open.contains(dependency) {
            return Ok(Readiness::Postpone);
        }
        if importer.applied(dependency).await?.is_none() {
            return Ok(Readiness::Wait(dependency.clone()));
        }
    }
    Ok(Readiness::Ready)
}

/// The project id a receipt carries when the event itself was not read.
fn deferred_project(spool: &Spool) -> String {
    spool
        .manifest()
        .ok()
        .flatten()
        .and_then(|m| m.project_id)
        .unwrap_or_default()
}

fn receipt_for(claimed: &ClaimedEvent, project_id: String, status: ReceiptStatus) -> Receipt {
    Receipt::new(
        claimed.event_id.clone(),
        project_id,
        status,
        crate::validate::content_hash(&claimed.bytes),
    )
}

trait WithReason {
    fn with_reason(self, reason: impl Into<String>) -> Self;
    fn with_ids(self, ids: BTreeMap<String, String>) -> Self;
}

impl WithReason for Receipt {
    fn with_reason(mut self, reason: impl Into<String>) -> Self {
        self.reason = Some(reason.into());
        self
    }
    fn with_ids(mut self, ids: BTreeMap<String, String>) -> Self {
        self.canonical_ids = ids;
        self
    }
}

/// Decide one claimed event. `Some(true)`: applied (now or before).
/// `Some(false)`: decided otherwise. `None`: the store failed and the run
/// must stop.
async fn process<I: Importer>(
    spool: &Spool,
    importer: &mut I,
    claimed: ClaimedEvent,
    manifest_project: Option<&str>,
    report: &mut RunReport,
) -> Result<Option<bool>, SpoolError> {
    let attempts = spool
        .receipt(&claimed.event_id)?
        .map_or(1, |previous| previous.attempts.saturating_add(1));
    let validated = match validate_event(
        &claimed.bytes,
        &claimed.event_id,
        manifest_project,
        spool.limits(),
    ) {
        Ok(v) => v,
        Err(rejection) => {
            let mut receipt = receipt_for(
                &claimed,
                manifest_project.unwrap_or_default().to_string(),
                rejection.code.receipt_status(),
            )
            .with_reason(rejection.to_string());
            if rejection.code.is_permanent() {
                receipt.attempts = attempts;
                let detail = rejection.detail.clone();
                spool.complete(
                    claimed,
                    &receipt,
                    SpoolDir::Rejected,
                    Some((rejection.code, &detail)),
                )?;
                report.rejected += 1;
            } else {
                spool.defer(claimed, &receipt)?;
                report.deferred += 1;
            }
            return Ok(Some(false));
        }
    };
    let project = validated.event.project_id.clone();

    // Engine-level replay check, independent of the importer: a lost
    // acknowledgement brings an applied event back to pending.
    let decision = match importer.applied(&claimed.event_id).await {
        Ok(Some(record))
            if record.content_hash == validated.content_hash
                || record.content_hash == ONLINE_CONTENT_HASH =>
        {
            Ok(Decision::AlreadyImported {
                canonical_ids: record.canonical_ids,
            })
        }
        Ok(Some(_)) => Ok(Decision::Conflict {
            reason: "event_id_reused".into(),
        }),
        // Current permissions decide, not those of the moment of capture.
        Ok(None) => match importer.permitted(&validated).await {
            Ok(Some(reason)) => Ok(Decision::Unauthorized { reason }),
            Ok(None) => importer.apply(&validated).await,
            Err(e) => Err(e),
        },
        Err(e) => Err(e),
    };
    let decision = match decision {
        Ok(d) => d,
        Err(e) => {
            let receipt = receipt_for(&claimed, project, ReceiptStatus::Deferred)
                .with_reason(format!("store_unavailable: {}", e.detail));
            spool.defer(claimed, &receipt)?;
            report.deferred += 1;
            report.store_error = Some(e.detail);
            return Ok(None);
        }
    };
    let mut outcome = Some(false);
    let (receipt, destination) = match decision {
        Decision::Accepted { canonical_ids } => {
            report.accepted += 1;
            outcome = Some(true);
            (
                receipt_for(&claimed, project, ReceiptStatus::Accepted).with_ids(canonical_ids),
                Some(SpoolDir::Synced),
            )
        }
        Decision::AlreadyImported { canonical_ids } => {
            report.already_imported += 1;
            outcome = Some(true);
            (
                receipt_for(&claimed, project, ReceiptStatus::AlreadyImported)
                    .with_ids(canonical_ids),
                Some(SpoolDir::Synced),
            )
        }
        Decision::Conflict { reason } => {
            report.conflicts += 1;
            (
                receipt_for(&claimed, project, ReceiptStatus::Conflict).with_reason(reason),
                Some(SpoolDir::Conflicts),
            )
        }
        Decision::Deferred { reason } => {
            report.deferred += 1;
            (
                receipt_for(&claimed, project, ReceiptStatus::Deferred).with_reason(reason),
                None,
            )
        }
        // Pending review, like a conflict: visible in `conflicts/`, never
        // deleted and never picked up again until a person retries it.
        Decision::Unauthorized { reason } => {
            report.unauthorized += 1;
            (
                receipt_for(&claimed, project, ReceiptStatus::Unauthorized).with_reason(reason),
                Some(SpoolDir::Conflicts),
            )
        }
    };
    match destination {
        Some(dir) => {
            let mut receipt = receipt;
            receipt.attempts = attempts;
            spool.complete(claimed, &receipt, dir, None)?;
        }
        None => spool.defer(claimed, &receipt)?,
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Event, EventType};
    use crate::Limits;
    use serde_json::json;
    use std::collections::HashMap;
    use std::future::Future;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    /// The fake importer never awaits anything, so one poll finishes it.
    fn block_on<F: Future>(future: F) -> F::Output {
        let mut future = pin!(future);
        let mut cx = Context::from_waker(Waker::noop());
        match future.as_mut().poll(&mut cx) {
            Poll::Ready(value) => value,
            Poll::Pending => panic!("the fake importer does not wait"),
        }
    }

    /// An in-memory database with the same idempotency contract as ax.
    #[derive(Default)]
    struct Fake {
        applied: HashMap<String, AppliedRecord>,
        order: Vec<String>,
        fail_after: Option<usize>,
        defer_types: Vec<EventType>,
        /// Types the current permissions deny.
        deny_types: Vec<EventType>,
    }

    impl Importer for Fake {
        async fn permitted(&mut self, event: &Validated) -> Result<Option<String>, ImportError> {
            Ok(self
                .deny_types
                .contains(&event.event_type)
                .then(|| "denied_by_test".to_string()))
        }
        async fn applied(&mut self, event_id: &str) -> Result<Option<AppliedRecord>, ImportError> {
            Ok(self.applied.get(event_id).cloned())
        }
        async fn apply(&mut self, event: &Validated) -> Result<Decision, ImportError> {
            if self.fail_after.is_some_and(|n| self.order.len() >= n) {
                return Err(ImportError::new("database is locked"));
            }
            if self.defer_types.contains(&event.event_type) {
                return Ok(Decision::Deferred {
                    reason: "importer_unavailable".into(),
                });
            }
            let id = &event.event.event_id;
            if let Some(record) = self.applied.get(id) {
                return Ok(if record.content_hash == event.content_hash {
                    Decision::AlreadyImported {
                        canonical_ids: record.canonical_ids.clone(),
                    }
                } else {
                    Decision::Conflict {
                        reason: "event_id_reused".into(),
                    }
                });
            }
            let ids = BTreeMap::from([("memory_id".to_string(), id.clone())]);
            self.applied.insert(
                id.clone(),
                AppliedRecord {
                    content_hash: event.content_hash.clone(),
                    canonical_ids: ids.clone(),
                },
            );
            self.order.push(id.clone());
            Ok(Decision::Accepted { canonical_ids: ids })
        }
    }

    fn spool() -> (tempfile::TempDir, Spool) {
        let dir = tempfile::tempdir().unwrap();
        let (spool, _) = Spool::init(dir.path(), Some("proj"), Limits::default()).unwrap();
        (dir, spool)
    }

    fn event(stream: &str, sequence: u64, depends_on: Vec<String>) -> Event {
        let mut e = Event::new(
            EventType::DecisionRecorded,
            "proj",
            stream,
            sequence,
            "test-agent",
            json!({"body": format!("decision {stream} {sequence}")}),
        );
        e.depends_on = depends_on;
        e
    }

    fn publish(spool: &Spool, e: &Event) {
        spool.publish(e).unwrap();
    }

    fn count(spool: &Spool, dir: SpoolDir) -> usize {
        std::fs::read_dir(spool.dir(dir))
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                name.ends_with(".json")
                    && !name.ends_with(".ready.json")
                    && !name.ends_with(".claim.json")
                    && !name.ends_with(".reason.json")
            })
            .count()
    }

    #[test]
    fn valid_events_are_applied_once_with_receipts() {
        let (_d, spool) = spool();
        let a = event("offline:s1", 0, vec![]);
        publish(&spool, &a);
        let mut db = Fake::default();
        let report = block_on(run(&spool, &mut db, &RunOptions::new("w"))).unwrap();
        assert_eq!(report.accepted, 1);
        assert_eq!(count(&spool, SpoolDir::Synced), 1);
        let receipt = spool.receipt(&a.event_id).unwrap().unwrap();
        assert_eq!(receipt.status, ReceiptStatus::Accepted);
        assert_eq!(receipt.canonical_ids["memory_id"], a.event_id);
        // A second run finds nothing to do.
        let again = block_on(run(&spool, &mut db, &RunOptions::new("w"))).unwrap();
        assert_eq!(again.decided(), 0);
        assert_eq!(db.order.len(), 1);
    }

    #[test]
    fn a_denied_event_is_kept_for_review_and_not_retried() {
        let (_d, spool) = spool();
        let a = event("offline:s1", 0, vec![]);
        publish(&spool, &a);
        let mut db = Fake {
            deny_types: vec![EventType::DecisionRecorded],
            ..Fake::default()
        };
        let report = block_on(run(&spool, &mut db, &RunOptions::new("w"))).unwrap();
        assert_eq!((report.unauthorized, report.conflicts), (1, 0));
        assert!(db.order.is_empty(), "a denied event is never applied");
        let receipt = spool.receipt(&a.event_id).unwrap().unwrap();
        assert_eq!(receipt.status, ReceiptStatus::Unauthorized);
        assert_eq!(receipt.reason.as_deref(), Some("denied_by_test"));
        assert!(!receipt.status.permits_cleanup());
        assert_eq!(count(&spool, SpoolDir::Conflicts), 1);
        let status = spool.status(SystemTime::now()).unwrap();
        assert_eq!(
            (
                status.pending,
                status.conflicts,
                status.unauthorized,
                status.committed
            ),
            (0, 1, 1, 0)
        );
        // Not picked up again: no loop.
        let again = block_on(run(&spool, &mut db, &RunOptions::new("w"))).unwrap();
        assert_eq!(again.decided(), 0);
        assert_eq!(count(&spool, SpoolDir::Conflicts), 1);
    }

    #[test]
    fn an_applied_event_replays_as_already_imported_even_when_now_denied() {
        let (_d, spool) = spool();
        let a = event("offline:s1", 0, vec![]);
        publish(&spool, &a);
        let mut db = Fake::default();
        block_on(run(&spool, &mut db, &RunOptions::new("w"))).unwrap();
        std::fs::rename(
            spool
                .dir(SpoolDir::Synced)
                .join(format!("{}.json", a.event_id)),
            spool
                .dir(SpoolDir::Pending)
                .join(format!("{}.json", a.event_id)),
        )
        .unwrap();
        db.deny_types = vec![EventType::DecisionRecorded];
        let report = block_on(run(&spool, &mut db, &RunOptions::new("w"))).unwrap();
        assert_eq!((report.already_imported, report.unauthorized), (1, 0));
        assert_eq!(db.order.len(), 1);
    }

    #[test]
    fn a_lost_acknowledgement_is_recognised_as_already_imported() {
        let (_d, spool) = spool();
        let a = event("offline:s1", 0, vec![]);
        publish(&spool, &a);
        let mut db = Fake::default();
        block_on(run(&spool, &mut db, &RunOptions::new("w"))).unwrap();
        // The receipt and the move were lost: the event is pending again.
        std::fs::rename(
            spool
                .dir(SpoolDir::Synced)
                .join(format!("{}.json", a.event_id)),
            spool
                .dir(SpoolDir::Pending)
                .join(format!("{}.json", a.event_id)),
        )
        .unwrap();
        std::fs::remove_file(
            spool
                .dir(SpoolDir::Receipts)
                .join(format!("{}.json", a.event_id)),
        )
        .unwrap();
        let report = block_on(run(&spool, &mut db, &RunOptions::new("w"))).unwrap();
        assert_eq!(report.already_imported, 1);
        assert_eq!(db.order.len(), 1, "applied exactly once");
        let receipt = spool.receipt(&a.event_id).unwrap().unwrap();
        assert_eq!(receipt.status, ReceiptStatus::AlreadyImported);
        assert!(receipt.duplicate);
    }

    #[test]
    fn an_operation_written_online_is_already_imported() {
        let (_d, spool) = spool();
        let a = event("offline:s1", 0, vec![]);
        let mut db = Fake::default();
        db.applied.insert(
            a.event_id.clone(),
            AppliedRecord {
                content_hash: ONLINE_CONTENT_HASH.into(),
                canonical_ids: BTreeMap::from([("memory_id".into(), a.event_id.clone())]),
            },
        );
        publish(&spool, &a);
        let report = block_on(run(&spool, &mut db, &RunOptions::new("w"))).unwrap();
        assert_eq!(report.already_imported, 1);
        assert!(db.order.is_empty());
    }

    #[test]
    fn a_reused_event_id_with_other_content_is_a_conflict() {
        let (_d, spool) = spool();
        let a = event("offline:s1", 0, vec![]);
        let mut db = Fake::default();
        db.applied.insert(
            a.event_id.clone(),
            AppliedRecord {
                content_hash: "something else".into(),
                canonical_ids: BTreeMap::new(),
            },
        );
        publish(&spool, &a);
        let report = block_on(run(&spool, &mut db, &RunOptions::new("w"))).unwrap();
        assert_eq!(report.conflicts, 1);
        assert_eq!(count(&spool, SpoolDir::Conflicts), 1);
        let receipt = spool.receipt(&a.event_id).unwrap().unwrap();
        assert_eq!(receipt.reason.as_deref(), Some("event_id_reused"));
    }

    #[test]
    fn streams_apply_in_sequence_and_dependencies_first() {
        let (_d, spool) = spool();
        let first = event("offline:s1", 0, vec![]);
        let second = event("offline:s1", 1, vec![]);
        // Another stream depends on the second event of s1.
        let other = event("offline:a0", 0, vec![second.event_id.clone()]);
        for e in [&other, &second, &first] {
            publish(&spool, e);
        }
        let mut db = Fake::default();
        let report = block_on(run(&spool, &mut db, &RunOptions::new("w"))).unwrap();
        assert_eq!(report.accepted, 3);
        assert_eq!(
            db.order,
            vec![
                first.event_id.clone(),
                second.event_id.clone(),
                other.event_id.clone()
            ]
        );
    }

    #[test]
    fn a_missing_dependency_waits_and_is_never_rejected() {
        let (_d, spool) = spool();
        let a = event("offline:s1", 0, vec!["not-here-yet".into()]);
        publish(&spool, &a);
        let mut db = Fake::default();
        let report = block_on(run(&spool, &mut db, &RunOptions::new("w"))).unwrap();
        assert_eq!(report.deferred, 1);
        assert_eq!(count(&spool, SpoolDir::Pending), 1);
        let receipt = spool.receipt(&a.event_id).unwrap().unwrap();
        assert_eq!(receipt.status, ReceiptStatus::Deferred);
        assert!(receipt.reason.unwrap().starts_with("dependency_pending"));
        // Once the dependency is applied, the event goes through.
        db.applied.insert(
            "not-here-yet".into(),
            AppliedRecord {
                content_hash: "h".into(),
                canonical_ids: BTreeMap::new(),
            },
        );
        let report = block_on(run(&spool, &mut db, &RunOptions::new("w"))).unwrap();
        assert_eq!(report.accepted, 1);
        let receipt = spool.receipt(&a.event_id).unwrap().unwrap();
        assert_eq!(receipt.attempts, 2);
    }

    #[test]
    fn a_dependency_cycle_is_deferred_not_lost() {
        let (_d, spool) = spool();
        let mut a = event("offline:s1", 0, vec![]);
        let b = event("offline:s2", 0, vec![a.event_id.clone()]);
        a.depends_on = vec![b.event_id.clone()];
        publish(&spool, &a);
        publish(&spool, &b);
        let mut db = Fake::default();
        let report = block_on(run(&spool, &mut db, &RunOptions::new("w"))).unwrap();
        assert_eq!(report.deferred, 2);
        assert_eq!(count(&spool, SpoolDir::Pending), 2);
    }

    #[test]
    fn invalid_events_are_quarantined_with_a_reason() {
        let (_d, spool) = spool();
        let id = "11111111-2222-4333-8444-555555555555";
        let bytes = json!({
            "protocol": "ax.offline", "schema_version": 1, "event_id": id,
            "event_type": "decision.recorded", "project_id": "other-project",
            "stream_id": "offline:s", "sequence": 0, "source": {"agent": "a"},
            "payload": {"body": "x"}
        });
        spool
            .publish_bytes(id, serde_json::to_vec(&bytes).unwrap().as_slice())
            .unwrap();
        let mut db = Fake::default();
        let report = block_on(run(&spool, &mut db, &RunOptions::new("w"))).unwrap();
        assert_eq!(report.rejected, 1);
        assert_eq!(count(&spool, SpoolDir::Rejected), 1);
        assert_eq!(
            spool.receipt(id).unwrap().unwrap().status,
            ReceiptStatus::InvalidProject
        );
        assert!(db.order.is_empty());
    }

    #[test]
    fn a_store_failure_defers_and_stops_the_run() {
        let (_d, spool) = spool();
        for n in 0..3 {
            publish(&spool, &event("offline:s1", n, vec![]));
        }
        let mut db = Fake {
            fail_after: Some(1),
            ..Fake::default()
        };
        let report = block_on(run(&spool, &mut db, &RunOptions::new("w"))).unwrap();
        assert_eq!(report.accepted, 1);
        assert_eq!(report.deferred, 1);
        assert!(report.store_error.is_some());
        assert_eq!(count(&spool, SpoolDir::Pending), 2, "nothing lost");
        db.fail_after = None;
        let report = block_on(run(&spool, &mut db, &RunOptions::new("w"))).unwrap();
        assert_eq!(report.accepted, 2);
    }

    #[test]
    fn the_budget_bounds_a_run() {
        let (_d, spool) = spool();
        for n in 0..5 {
            publish(&spool, &event("offline:s1", n, vec![]));
        }
        let mut db = Fake::default();
        let options = RunOptions {
            max_events: 2,
            ..RunOptions::new("w")
        };
        let report = block_on(run(&spool, &mut db, &options)).unwrap();
        assert_eq!(report.accepted, 2);
        assert!(report.budget_exhausted);
        let past = RunOptions {
            deadline: Some(Instant::now()),
            ..RunOptions::new("w")
        };
        let report = block_on(run(&spool, &mut db, &past)).unwrap();
        assert_eq!(report.decided(), 0);
        assert!(report.budget_exhausted);
        assert_eq!(count(&spool, SpoolDir::Pending), 3);
    }

    #[test]
    fn types_the_importer_cannot_apply_yet_wait() {
        let (_d, spool) = spool();
        let mut e = event("offline:s1", 0, vec![]);
        e.event_type = "session.started".into();
        e.payload = json!({});
        publish(&spool, &e);
        let mut db = Fake {
            defer_types: vec![EventType::SessionStarted],
            ..Fake::default()
        };
        let report = block_on(run(&spool, &mut db, &RunOptions::new("w"))).unwrap();
        assert_eq!(report.deferred, 1);
        assert_eq!(count(&spool, SpoolDir::Pending), 1);
    }

    #[test]
    fn a_crashed_worker_claim_is_released_and_finished() {
        let (_d, spool) = spool();
        let a = event("offline:s1", 0, vec![]);
        publish(&spool, &a);
        let crashed = spool.claim(&a.event_id, "crashed").unwrap().unwrap();
        drop(crashed);
        // Age the claim past the timeout.
        let limits = Limits {
            claim_timeout: std::time::Duration::ZERO,
            ..Limits::default()
        };
        let spool = Spool::open(spool.root().parent().unwrap().parent().unwrap(), limits).unwrap();
        let mut db = Fake::default();
        let report = block_on(run(&spool, &mut db, &RunOptions::new("w"))).unwrap();
        assert_eq!(report.released_claims, 1);
        assert_eq!(report.accepted, 1);
    }
}

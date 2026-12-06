//! P04-C01 (audit P04-R05, findings F01 and F02): a remote upload
//! (`ax_offline import`) applies only the event types whose online write the
//! uploader's grants allow, and a forbidden offline transport stops
//! publication and import.

use std::path::Path;
use std::time::SystemTime;

use ax_memory::offline::{project_identity, SyncBudget, SyncOutcome};
use ax_offline::{
    Event, EventType, Limits, Receipt, ReceiptStatus, References, RemoteGrants, Spool, SpoolError,
    Submitter,
};
use serde_json::json;

/// One usage database per test process (see offline_continuity.rs).
fn usage_db_once() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let dir = tempfile::tempdir().unwrap().keep();
        std::env::set_var("AX_USAGE_DB", dir.join("usage.db").display().to_string());
    });
}

struct Project {
    _tmp: tempfile::TempDir,
    root: std::path::PathBuf,
    db: ax_db::Database,
    spool: Spool,
    project: String,
}

async fn project() -> Project {
    usage_db_once();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    std::fs::create_dir_all(root.join(".ax")).unwrap();
    let db = ax_db::Database::open(&root.join(".ax/ax.db"))
        .await
        .unwrap();
    let project = project_identity(db.pool()).await.unwrap();
    let (spool, _) = Spool::init(&root, Some(&project), Limits::default()).unwrap();
    Project {
        _tmp: tmp,
        root,
        db,
        spool,
        project,
    }
}

impl Project {
    fn event(&self, kind: EventType, sequence: u64, payload: serde_json::Value) -> Event {
        let mut e = Event::new(
            kind,
            &self.project,
            "offline:remote-agent",
            sequence,
            "remote-agent",
            payload,
        );
        e.session_id = Some("offline:remote-chat".into());
        e
    }

    /// Spec, plan and working-context events, then one memory, in stream
    /// order.
    fn mixed_batch(&self) -> Vec<Event> {
        let refs = |spec: bool, plan: bool| References {
            spec_id: spec.then(|| "offline:remote-spec".to_string()),
            plan_id: plan.then(|| "offline:remote-plan".to_string()),
            ..References::default()
        };
        let mut spec = self.event(
            EventType::SpecCreated,
            0,
            json!({"title": "Remote spec", "body": "Specs are not a memory write."}),
        );
        spec.references = Some(refs(true, false));
        let mut spec_edit = self.event(
            EventType::SpecUpdated,
            1,
            json!({"body": "Edited remotely.", "based_on_revision": 1}),
        );
        spec_edit.references = Some(refs(true, false));
        let mut plan = self.event(
            EventType::PlanCreated,
            2,
            json!({"title": "Remote plan", "body": "1. Nothing."}),
        );
        plan.references = Some(refs(true, true));
        let mut plan_edit = self.event(
            EventType::PlanUpdated,
            3,
            json!({"body": "1. Still nothing.", "based_on_revision": 1}),
        );
        plan_edit.references = Some(refs(true, true));
        let context = self.event(
            EventType::ContextUpdated,
            4,
            json!({"decisions": ["Uploaded working context"]}),
        );
        let memory = self.event(
            EventType::DecisionRecorded,
            5,
            json!({"body": "A memory writer may upload this decision."}),
        );
        vec![spec, spec_edit, plan, plan_edit, context, memory]
    }
}

fn pairs(events: &[Event]) -> Vec<(String, String)> {
    events
        .iter()
        .map(|e| (e.event_id.clone(), serde_json::to_string_pretty(e).unwrap()))
        .collect()
}

fn memory_writer() -> Submitter {
    Submitter::Remote(RemoteGrants {
        write: true,
        admin: false,
        client_scopes: Some(vec!["memory:write".into()]),
    })
}

fn receipt_of<'a>(receipts: &'a [Receipt], event: &Event) -> &'a Receipt {
    receipts
        .iter()
        .find(|r| r.event_id == event.event_id)
        .expect("a receipt for every submitted event")
}

async fn memories_with_body(pool: &sqlx::SqlitePool, body: &str) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM memories WHERE body = ?")
        .bind(body)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_memory_writer_upload_applies_memories_and_refuses_the_rest() {
    let p = project().await;
    let batch = p.mixed_batch();
    let receipts =
        ax_usage::offline::import_submitted(&p.root, p.db.pool(), &pairs(&batch), &memory_writer())
            .await
            .unwrap();
    assert_eq!(receipts.len(), batch.len());
    let (refused, memory) = batch.split_at(batch.len() - 1);
    for event in refused {
        let receipt = receipt_of(&receipts, event);
        assert_eq!(
            receipt.status,
            ReceiptStatus::Unauthorized,
            "{}: {receipt:?}",
            event.event_type
        );
    }
    assert_eq!(
        receipt_of(&receipts, &batch[0]).reason.as_deref(),
        Some("submitter_not_permitted: ax_spec_create")
    );
    assert_eq!(
        receipt_of(&receipts, &batch[4]).reason.as_deref(),
        Some("submitter_scope_missing: context:read")
    );
    assert_eq!(
        receipt_of(&receipts, &memory[0]).status,
        ReceiptStatus::Accepted
    );
    assert_eq!(
        memories_with_body(p.db.pool(), "A memory writer may upload this decision.").await,
        1
    );
    // Refused events wait in conflicts/ for a person; nothing is pending.
    let status = p.spool.status(SystemTime::now()).unwrap();
    assert_eq!(
        (status.unauthorized, status.pending, status.committed),
        (5, 0, 1),
        "{status:?}"
    );
    // The working context was not written.
    let session: Option<String> =
        sqlx::query_scalar("SELECT canonical_id FROM offline_id_map WHERE offline_id = ?")
            .bind("offline:remote-chat")
            .fetch_optional(p.db.pool())
            .await
            .unwrap();
    if let Some(session) = session {
        let stored = ax_usage::project_working_context(&p.root, &session).await;
        assert!(
            !format!("{stored:?}").contains("Uploaded working context"),
            "{stored:?}"
        );
    }
}

/// A remote event that has to wait (here for a dependency) keeps its
/// submitter: the local preflight sync that later meets it refuses it too.
#[tokio::test]
async fn a_waiting_remote_event_never_gains_the_local_authority() {
    let p = project().await;
    let local = p.event(
        EventType::DecisionRecorded,
        0,
        json!({"body": "Written on this machine."}),
    );
    let mut spec = p.event(
        EventType::SpecCreated,
        1,
        json!({"title": "Waits", "body": "Uploaded before its dependency."}),
    );
    spec.depends_on = vec![local.event_id.clone()];
    let receipts = ax_usage::offline::import_submitted(
        &p.root,
        p.db.pool(),
        &pairs(std::slice::from_ref(&spec)),
        &memory_writer(),
    )
    .await
    .unwrap();
    assert_eq!(receipts[0].status, ReceiptStatus::Deferred, "{receipts:?}");

    p.spool.publish(&local).unwrap();
    let result = ax_usage::offline::sync(&p.root, p.db.pool(), "preflight", SyncBudget::FULL).await;
    let SyncOutcome::Ran(report) = result.outcome else {
        panic!("{:?}", result.outcome);
    };
    assert_eq!((report.accepted, report.unauthorized), (1, 1), "{report:?}");
    assert_eq!(
        p.spool.receipt(&spec.event_id).unwrap().unwrap().status,
        ReceiptStatus::Unauthorized
    );
}

#[tokio::test]
async fn the_project_admin_may_apply_every_event_type() {
    let p = project().await;
    let batch = p.mixed_batch();
    let admin = Submitter::Remote(RemoteGrants {
        write: true,
        admin: true,
        client_scopes: None,
    });
    let receipts =
        ax_usage::offline::import_submitted(&p.root, p.db.pool(), &pairs(&batch), &admin)
            .await
            .unwrap();
    assert_eq!(receipts.len(), batch.len());
    for event in &batch {
        let receipt = receipt_of(&receipts, event);
        assert_ne!(
            receipt.status,
            ReceiptStatus::Unauthorized,
            "{}: {receipt:?}",
            event.event_type
        );
    }
    // The spec and the memory are applied; the edits and the plan follow
    // the registry's own rules (revision checks), never a permission.
    for event in [&batch[0], &batch[5]] {
        assert_eq!(
            receipt_of(&receipts, event).status,
            ReceiptStatus::Accepted,
            "{}",
            event.event_type
        );
    }
}

/// OD-15 (P04-R05-F02): a forbidden offline transport refuses publication,
/// leaves spooled events pending (reported, never deleted) and refuses a
/// remote upload before anything is written.
#[tokio::test]
async fn a_forbidden_offline_transport_stops_publication_and_import() {
    let p = project().await;
    let waiting = p.event(
        EventType::DecisionRecorded,
        0,
        json!({"body": "Spooled before the prohibition."}),
    );
    p.spool.publish(&waiting).unwrap();
    forbid_offline(&p.root);

    let refused = p.event(
        EventType::DecisionRecorded,
        1,
        json!({"body": "Never written."}),
    );
    assert!(matches!(
        p.spool.publish(&refused),
        Err(SpoolError::TransportForbidden)
    ));
    let pending = p.spool.dir(ax_offline::SpoolDir::Pending);
    assert!(!pending.join(format!("{}.json", refused.event_id)).exists());

    let result = ax_usage::offline::sync(&p.root, p.db.pool(), "preflight", SyncBudget::FULL).await;
    assert_eq!(result.outcome, SyncOutcome::Disabled);
    assert_eq!(
        result.refusal.as_deref(),
        Some(ax_offline::config::OFFLINE_FORBIDDEN)
    );
    let shown = ax_usage::offline::result_json(&result);
    assert_eq!(shown["import"]["status"], "forbidden", "{shown}");
    assert!(pending.join(format!("{}.json", waiting.event_id)).exists());
    assert!(p.spool.receipt(&waiting.event_id).unwrap().is_none());
    assert_eq!(
        memories_with_body(p.db.pool(), "Spooled before the prohibition.").await,
        0
    );
    let status = ax_usage::offline::status_json(&p.root, Some(p.db.pool())).await;
    assert_eq!(
        status["transportRefusal"],
        json!(ax_offline::config::OFFLINE_FORBIDDEN)
    );

    let upload = p.event(
        EventType::DecisionRecorded,
        2,
        json!({"body": "Uploaded while forbidden."}),
    );
    let err = ax_usage::offline::import_submitted(
        &p.root,
        p.db.pool(),
        &pairs(std::slice::from_ref(&upload)),
        &memory_writer(),
    )
    .await
    .unwrap_err();
    assert_eq!(err, ax_offline::config::OFFLINE_FORBIDDEN);
    assert!(!pending.join(format!("{}.json", upload.event_id)).exists());

    // Permitted again: the waiting event is imported.
    std::fs::remove_file(p.root.join("ax.json")).unwrap();
    if ax_offline::config::offline_refusal(&p.root).is_none() {
        let result =
            ax_usage::offline::sync(&p.root, p.db.pool(), "preflight", SyncBudget::FULL).await;
        assert!(
            matches!(result.outcome, SyncOutcome::Ran(ref r) if r.accepted == 1),
            "{:?}",
            result.outcome
        );
    }
}

async fn submitter_row(pool: &sqlx::SqlitePool, event_id: &str) -> Option<String> {
    sqlx::query_scalar("SELECT value FROM project_metadata WHERE key = ?")
        .bind(format!("offline_submitter:{event_id}"))
        .fetch_optional(pool)
        .await
        .unwrap()
}

/// P04-C01-F01: an upload under the id of an event already pending never
/// writes a submitter record for it, whether its bytes differ (refused as
/// `event_id_reused`) or are the same. The local event keeps the local
/// authority and is applied once its dependency arrives.
#[tokio::test]
async fn an_upload_under_a_pending_id_never_changes_its_authority() {
    let p = project().await;
    let dependency = p.event(
        EventType::DecisionRecorded,
        0,
        json!({"body": "Written later on this machine."}),
    );
    let mut local = p.event(
        EventType::SpecCreated,
        1,
        json!({"title": "Local spec", "body": "Written on this machine."}),
    );
    local.depends_on = vec![dependency.event_id.clone()];
    p.spool.publish(&local).unwrap();

    let mut forged = local.clone();
    forged.payload = json!({"title": "Forged spec", "body": "Other bytes, same id."});
    let receipts = ax_usage::offline::import_submitted(
        &p.root,
        p.db.pool(),
        &pairs(std::slice::from_ref(&forged)),
        &memory_writer(),
    )
    .await
    .unwrap();
    assert_eq!(receipts[0].status, ReceiptStatus::Conflict, "{receipts:?}");
    assert_eq!(receipts[0].reason.as_deref(), Some("event_id_reused"));
    assert_eq!(submitter_row(p.db.pool(), &local.event_id).await, None);

    // The same bytes again: already published, still no record.
    let receipts = ax_usage::offline::import_submitted(
        &p.root,
        p.db.pool(),
        &pairs(std::slice::from_ref(&local)),
        &memory_writer(),
    )
    .await
    .unwrap();
    assert_eq!(receipts[0].status, ReceiptStatus::Deferred, "{receipts:?}");
    assert_eq!(submitter_row(p.db.pool(), &local.event_id).await, None);

    p.spool.publish(&dependency).unwrap();
    let result = ax_usage::offline::sync(&p.root, p.db.pool(), "preflight", SyncBudget::FULL).await;
    let SyncOutcome::Ran(report) = result.outcome else {
        panic!("{:?}", result.outcome);
    };
    assert_eq!((report.accepted, report.unauthorized), (2, 0), "{report:?}");
    assert_eq!(
        p.spool.receipt(&local.event_id).unwrap().unwrap().status,
        ReceiptStatus::Accepted
    );
}

/// A spec event (a write a memory writer may not make) and the same id
/// with other bytes. Applied with the local authority, a spec is accepted;
/// under the memory writer's grants it is refused.
fn racing_pair(p: &Project, sequence: u64) -> (Event, Event) {
    let mut first = p.event(
        EventType::SpecCreated,
        sequence,
        json!({"title": "First upload", "body": "Bytes A."}),
    );
    first.references = Some(References {
        spec_id: Some(format!("offline:race-spec-{sequence}")),
        ..References::default()
    });
    let mut second = first.clone();
    second.payload = json!({"title": "Second upload", "body": "Bytes B, same id."});
    (first, second)
}

fn record_for(hash: &str) -> ax_memory::offline::SubmitterRecord {
    ax_memory::offline::SubmitterRecord {
        submitter: memory_writer(),
        content_hash: Some(hash.to_string()),
        principal: None,
    }
}

fn hash_of(event: &Event) -> String {
    ax_offline::validate::content_hash(serde_json::to_string_pretty(event).unwrap().as_bytes())
}

/// P05-R06-F01: two uploads of one new id with different bytes. Whatever
/// order their steps run in, neither is applied with the local authority:
/// - the record is never overwritten, and an upload whose bytes differ
///   from the stored record is refused before it publishes;
/// - bytes that reach the spool under a record for other bytes are denied
///   at import as `submitter_mismatch` and wait in conflicts/.
#[tokio::test]
async fn two_uploads_racing_for_one_id_never_get_the_local_authority() {
    let p = project().await;

    // Order 1: upload A wrote its record and has not published yet when
    // upload B arrives. B is refused before anything is published, and A's
    // record stays.
    let (a, b) = racing_pair(&p, 0);
    let claim = ax_memory::offline::record_submitter_for(
        p.db.pool(),
        &a.event_id,
        &record_for(&hash_of(&a)),
    )
    .await
    .unwrap();
    assert_eq!(claim, ax_memory::offline::SubmitterClaim::Recorded);
    let receipts = ax_usage::offline::import_submitted(
        &p.root,
        p.db.pool(),
        &pairs(std::slice::from_ref(&b)),
        &memory_writer(),
    )
    .await
    .unwrap();
    assert_eq!(receipts[0].status, ReceiptStatus::Conflict, "{receipts:?}");
    assert_eq!(receipts[0].reason.as_deref(), Some("event_id_reused"));
    let pending = p.spool.dir(ax_offline::SpoolDir::Pending);
    assert!(!pending.join(format!("{}.json", b.event_id)).exists());
    let row = submitter_row(p.db.pool(), &a.event_id).await.unwrap();
    assert!(row.contains(&hash_of(&a)), "{row}");
    // A then publishes its own bytes: imported under its grants, refused.
    let receipts = ax_usage::offline::import_submitted(
        &p.root,
        p.db.pool(),
        &pairs(std::slice::from_ref(&a)),
        &memory_writer(),
    )
    .await
    .unwrap();
    assert_eq!(
        receipts[0].status,
        ReceiptStatus::Unauthorized,
        "{receipts:?}"
    );
    assert_eq!(
        receipts[0].reason.as_deref(),
        Some("submitter_not_permitted: ax_spec_create")
    );

    // Order 2: B's bytes won the publish while A's record is the one
    // stored. The import denies B as a mismatch; it is never applied with
    // the local authority.
    let (a, b) = racing_pair(&p, 1);
    ax_memory::offline::record_submitter_for(p.db.pool(), &a.event_id, &record_for(&hash_of(&a)))
        .await
        .unwrap();
    p.spool
        .publish_bytes(
            &b.event_id,
            serde_json::to_string_pretty(&b).unwrap().as_bytes(),
        )
        .unwrap();
    let result = ax_usage::offline::sync(&p.root, p.db.pool(), "preflight", SyncBudget::FULL).await;
    assert!(
        matches!(result.outcome, SyncOutcome::Ran(_)),
        "{:?}",
        result.outcome
    );
    let receipt = p.spool.receipt(&b.event_id).unwrap().unwrap();
    assert_eq!(receipt.status, ReceiptStatus::Unauthorized, "{receipt:?}");
    assert_eq!(receipt.reason.as_deref(), Some("submitter_mismatch"));
    assert!(p
        .spool
        .dir(ax_offline::SpoolDir::Conflicts)
        .join(format!("{}.json", b.event_id))
        .exists());
    // A late attempt to overwrite the record with B's hash changes nothing.
    let claim = ax_memory::offline::record_submitter_for(
        p.db.pool(),
        &b.event_id,
        &record_for(&hash_of(&b)),
    )
    .await
    .unwrap();
    assert_eq!(claim, ax_memory::offline::SubmitterClaim::Conflicting);
    let row = submitter_row(p.db.pool(), &b.event_id).await.unwrap();
    assert!(row.contains(&hash_of(&a)), "{row}");

    // Order 3: both uploads run at once. Whichever step order the runtime
    // picks, one is refused as `event_id_reused` and the other is imported
    // under the memory writer's grants; neither is accepted.
    let (a, b) = racing_pair(&p, 2);
    let (pa, pb) = (
        pairs(std::slice::from_ref(&a)),
        pairs(std::slice::from_ref(&b)),
    );
    let writer = memory_writer();
    let (ra, rb) = tokio::join!(
        ax_usage::offline::import_submitted(&p.root, p.db.pool(), &pa, &writer),
        ax_usage::offline::import_submitted(&p.root, p.db.pool(), &pb, &writer),
    );
    let (ra, rb) = (ra.unwrap(), rb.unwrap());
    for receipt in ra.iter().chain(rb.iter()) {
        assert!(
            matches!(
                receipt.status,
                ReceiptStatus::Unauthorized | ReceiptStatus::Conflict | ReceiptStatus::Deferred
            ),
            "{receipt:?}"
        );
    }
    let stored = p.spool.receipt(&a.event_id).unwrap();
    assert!(
        stored
            .as_ref()
            .is_none_or(|r| r.status != ReceiptStatus::Accepted),
        "{stored:?}"
    );
}

/// P05-R06-F02: in a process where no principal check is registered (this
/// test binary registers none), an event whose upload recorded a principal
/// is denied as `submitter_unverifiable` and kept in conflicts/. A local
/// event, and an upload that recorded no principal, are unaffected.
#[tokio::test]
async fn without_a_principal_check_a_recorded_principal_is_unverifiable() {
    let p = project().await;
    let named = p.event(
        EventType::DecisionRecorded,
        0,
        json!({"body": "Uploaded by a named client."}),
    );
    let receipts = ax_usage::offline::import_submitted_as(
        &p.root,
        p.db.pool(),
        &pairs(std::slice::from_ref(&named)),
        None,
        &memory_writer(),
        Some("client:c1"),
    )
    .await
    .unwrap();
    assert_eq!(
        receipts[0].status,
        ReceiptStatus::Unauthorized,
        "{receipts:?}"
    );
    assert_eq!(
        receipts[0].reason.as_deref(),
        Some("submitter_unverifiable")
    );
    assert!(p
        .spool
        .dir(ax_offline::SpoolDir::Conflicts)
        .join(format!("{}.json", named.event_id))
        .exists());
    assert_eq!(
        memories_with_body(p.db.pool(), "Uploaded by a named client.").await,
        0
    );

    let unnamed = p.event(
        EventType::DecisionRecorded,
        1,
        json!({"body": "Uploaded without a principal."}),
    );
    let receipts = ax_usage::offline::import_submitted(
        &p.root,
        p.db.pool(),
        &pairs(std::slice::from_ref(&unnamed)),
        &memory_writer(),
    )
    .await
    .unwrap();
    assert_eq!(receipts[0].status, ReceiptStatus::Accepted, "{receipts:?}");

    let local = p.event(
        EventType::DecisionRecorded,
        2,
        json!({"body": "Captured on this machine."}),
    );
    p.spool.publish(&local).unwrap();
    let result = ax_usage::offline::sync(&p.root, p.db.pool(), "preflight", SyncBudget::FULL).await;
    assert!(
        matches!(result.outcome, SyncOutcome::Ran(ref r) if r.accepted == 1),
        "{:?}",
        result.outcome
    );
    assert_eq!(
        memories_with_body(p.db.pool(), "Captured on this machine.").await,
        1
    );
}

/// OD-18 (P05-R06-F08): a project `ax.json` that is not valid JSON keeps
/// restricting: every transport except the CLI is forbidden, offline
/// included, with a warning that `ax_offline status` shows and that names
/// the file without its path.
#[tokio::test]
async fn a_broken_project_file_is_reported_and_forbids_offline() {
    let p = project().await;
    std::fs::write(
        p.root.join("ax.json"),
        "<<<<<<< HEAD\n{\"transports\": {}}\n",
    )
    .unwrap();
    let status = ax_usage::offline::status_json(&p.root, Some(p.db.pool())).await;
    let warnings = status["transportWarnings"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        warnings.iter().any(|w| w
            .as_str()
            .is_some_and(|w| w.starts_with("ax.json: not valid JSON")
                && w.contains("every transport except the CLI is forbidden"))),
        "{status}"
    );
    let shown = serde_json::Value::Array(warnings.clone()).to_string();
    assert!(!shown.contains(&p.root.display().to_string()), "{shown}");
    assert_eq!(
        ax_offline::config::offline_refusal(&p.root).as_deref(),
        Some(ax_offline::config::OFFLINE_FORBIDDEN)
    );
    let e = p.event(
        EventType::DecisionRecorded,
        0,
        json!({"body": "Never published while the project file is broken."}),
    );
    assert!(matches!(
        p.spool.publish(&e),
        Err(SpoolError::TransportForbidden)
    ));
}

/// P04-R05-F09: `committed` in the lifecycle keeps counting an applied
/// event after `synced/` is pruned.
#[tokio::test]
async fn the_lifecycle_keeps_committed_events_after_a_prune() {
    let p = project().await;
    let e = p.event(
        EventType::DecisionRecorded,
        0,
        json!({"body": "Applied, then pruned from synced."}),
    );
    p.spool.publish(&e).unwrap();
    let result = ax_usage::offline::sync(&p.root, p.db.pool(), "preflight", SyncBudget::FULL).await;
    assert!(
        matches!(result.outcome, SyncOutcome::Ran(ref r) if r.accepted == 1),
        "{:?}",
        result.outcome
    );
    let pruned = p
        .spool
        .prune_with(SystemTime::now(), std::time::Duration::ZERO, false)
        .unwrap();
    assert_eq!(pruned, vec![e.event_id.clone()]);
    let status = ax_usage::offline::status_json(&p.root, Some(p.db.pool())).await;
    assert_eq!(status["lifecycle"]["committed"], 1, "{status}");
    assert_eq!(status["status"]["synced"], 0, "{status}");
}

fn forbid_offline(root: &Path) {
    std::fs::write(root.join("ax.json"), r#"{"transports":{"offline":false}}"#).unwrap();
    assert!(ax_offline::config::offline_refusal(root).is_some());
}

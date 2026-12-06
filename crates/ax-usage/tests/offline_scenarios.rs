//! P04.H scenarios that need the import side (spec AX-SPEC-INTELLIGENCE-001,
//! plan P04 round R04): an event the writer spooled survives a restart and is
//! applied once; the same operation reaching ax twice (spool replay, remote
//! resend, online write plus its spooled copy) is applied once.
//!
//! Transports are fakes (closures); the database and spool are real, in a
//! temporary directory. The resolver and chain scenarios without a database
//! are in `ax-offline/tests/transport_scenarios.rs`.

use std::path::Path;
use std::time::SystemTime;

use ax_memory::offline::{project_identity, SyncBudget, SyncOutcome};
use ax_offline::{
    Availability, Event, EventType, Failure, Identity, Limits, Mode, Permissions, ReceiptStatus,
    RunReport, Spool, Transport, Writer,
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
    Spool::init(&root, Some(&project), Limits::default()).unwrap();
    Project {
        _tmp: tmp,
        root,
        db,
        project,
    }
}

/// A writer on the project's spool, as an agent integration opens it.
fn writer(root: &Path) -> Writer {
    let mut identity = Identity::new("claude");
    identity.turn_id = Some("turn-1".into());
    Writer::open(root, identity, Limits::default()).unwrap()
}

fn decision(w: &mut Writer, body: &str) -> Event {
    w.prepare(EventType::DecisionRecorded, json!({ "body": body }), vec![])
}

/// MCP and the CLI unavailable: the writer spools the event.
fn spool_offline(w: &Writer, event: &Event) {
    let outcome = w.persist(
        event,
        Permissions::default(),
        &mut Availability::default(),
        |_| Err(Failure::Unavailable("down".into())),
        |_| Err(Failure::MissingExecutable),
    );
    assert_eq!(outcome.mode, Mode::Offline);
    assert_eq!(outcome.acknowledged_by, Some(Transport::Spool));
}

async fn sync(root: &Path, pool: &sqlx::SqlitePool) -> RunReport {
    let result = ax_usage::offline::sync(root, pool, "test", SyncBudget::FULL).await;
    match result.outcome {
        SyncOutcome::Ran(report) => report,
        other => panic!("{other:?}"),
    }
}

/// A sync that applies nothing new: idle, or a run that only recognises.
async fn sync_applies_nothing(root: &Path, pool: &sqlx::SqlitePool) {
    let result = ax_usage::offline::sync(root, pool, "again", SyncBudget::FULL).await;
    match result.outcome {
        SyncOutcome::Idle => {}
        SyncOutcome::Ran(report) => assert_eq!(report.accepted, 0, "{report:?}"),
        other => panic!("{other:?}"),
    }
}

async fn memories_with_body(pool: &sqlx::SqlitePool, body: &str) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM memories WHERE body = ?")
        .bind(body)
        .fetch_one(pool)
        .await
        .unwrap()
}

// ---------------------------------------------------------------------------
// 5. Restart
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_pending_event_survives_a_restart_and_is_applied_once() {
    let p = project().await;
    let body = "Spooled before the restart.";
    let event_id = {
        let mut w = writer(&p.root);
        let event = decision(&mut w, body);
        spool_offline(&w, &event);
        event.event_id
    };
    let db_path = p.root.join(".ax/ax.db");
    p.db.pool().close().await;

    // A new process: database, spool and engine are opened afresh.
    let db = ax_db::Database::open(&db_path).await.unwrap();
    assert_eq!(project_identity(db.pool()).await.unwrap(), p.project);
    let spool = Spool::open(&p.root, Limits::default()).unwrap();
    let status = spool.status(SystemTime::now()).unwrap();
    assert_eq!((status.pending, status.committed), (1, 0), "{status:?}");

    let report = sync(&p.root, db.pool()).await;
    assert_eq!(report.accepted, 1, "{report:?}");
    assert_eq!(memories_with_body(db.pool(), body).await, 1);

    // Another restart: nothing is applied twice.
    let spool = Spool::open(&p.root, Limits::default()).unwrap();
    sync_applies_nothing(&p.root, db.pool()).await;
    assert_eq!(memories_with_body(db.pool(), body).await, 1);
    assert_eq!(
        spool.receipt(&event_id).unwrap().unwrap().status,
        ReceiptStatus::Accepted
    );
    let status = spool.status(SystemTime::now()).unwrap();
    assert_eq!((status.pending, status.committed), (0, 1), "{status:?}");
}

// ---------------------------------------------------------------------------
// 6. Duplicate
// ---------------------------------------------------------------------------

#[tokio::test]
async fn the_same_event_id_spooled_twice_is_applied_once() {
    let p = project().await;
    let body = "Published, imported, then published again.";
    let mut w = writer(&p.root);
    let event = decision(&mut w, body);
    spool_offline(&w, &event);
    assert_eq!(sync(&p.root, p.db.pool()).await.accepted, 1);

    // The agent writes the same event again (a retry after a crash): the
    // same bytes under the same id land in pending/ once more.
    spool_offline(&w, &event);
    let report = sync(&p.root, p.db.pool()).await;
    assert_eq!(
        (report.accepted, report.already_imported),
        (0, 1),
        "{report:?}"
    );
    assert_eq!(memories_with_body(p.db.pool(), body).await, 1);
}

#[tokio::test]
async fn the_same_event_id_imported_remotely_twice_is_applied_once() {
    let p = project().await;
    let body = "Uploaded twice.";
    let mut w = writer(&p.root);
    let event = decision(&mut w, body);
    let text = serde_json::to_string_pretty(&event).unwrap();
    let batch = vec![(event.event_id.clone(), text)];

    let first = ax_usage::offline::import_submitted(
        &p.root,
        p.db.pool(),
        &batch,
        &ax_offline::Submitter::Local,
    )
    .await
    .unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].status, ReceiptStatus::Accepted, "{first:?}");
    let again = ax_usage::offline::import_submitted(
        &p.root,
        p.db.pool(),
        &batch,
        &ax_offline::Submitter::Local,
    )
    .await
    .unwrap();
    assert_eq!(again.len(), 1);
    assert!(
        matches!(
            again[0].status,
            ReceiptStatus::Accepted | ReceiptStatus::AlreadyImported
        ),
        "{again:?}"
    );
    assert_eq!(memories_with_body(p.db.pool(), body).await, 1);
}

// ---------------------------------------------------------------------------
// 6 and 7. An online write whose answer was lost, then its spooled copy
// ---------------------------------------------------------------------------

#[tokio::test]
async fn an_online_write_and_its_spooled_copy_are_applied_once() {
    let p = project().await;
    let body = "Written online; the answer was lost.";
    let mut w = writer(&p.root);
    let event = decision(&mut w, body);

    // MCP wrote it under the operation id (the event id), but the answer
    // never arrived.
    let (row, replayed) = ax_memory::offline::remember_operation(
        p.db.pool(),
        &event.event_id,
        ax_memory::RememberInput {
            title: "".into(),
            body: body.into(),
            kind: Some("decision".into()),
            tags: vec![],
            files: vec![],
            source: Some("mcp".into()),
        },
        &[],
    )
    .await
    .unwrap();
    assert!(!replayed);
    assert_eq!(row.id, event.event_id);

    // The writer saw `timeout_uncertain`: it does not try the CLI, it keeps
    // the operation under the same id in the spool for reconciliation.
    let mut cli_called = false;
    let outcome = w.persist(
        &event,
        Permissions::default(),
        &mut Availability::default(),
        |_| Err(Failure::Ambiguous("no answer after send".into())),
        |_| {
            cli_called = true;
            Ok(())
        },
    );
    assert!(!cli_called, "an uncertain write was repeated over the CLI");
    assert!(outcome.reconcile);
    assert_eq!(outcome.acknowledged_by, Some(Transport::Spool));

    // The import recognises the operation: one memory, not two.
    let report = sync(&p.root, p.db.pool()).await;
    assert_eq!(
        (report.accepted, report.already_imported),
        (0, 1),
        "{report:?}"
    );
    assert_eq!(memories_with_body(p.db.pool(), body).await, 1);
    let spool = Spool::open(&p.root, Limits::default()).unwrap();
    assert_eq!(
        spool.receipt(&event.event_id).unwrap().unwrap().status,
        ReceiptStatus::AlreadyImported
    );
}

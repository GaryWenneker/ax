//! Phase F: configuration, manual resolution, triggers and the remote upload
//! of offline events, through the same engine the CLI and MCP tool use.

use std::time::SystemTime;

use ax_memory::offline::{project_identity, SyncOutcome};
use ax_offline::ops::{self, Resolution};
use ax_offline::{Event, EventType, Limits, ReceiptStatus, Spool, Trigger};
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

async fn project(ax_json: Option<&str>) -> Project {
    usage_db_once();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    std::fs::create_dir_all(root.join(".ax")).unwrap();
    if let Some(text) = ax_json {
        std::fs::write(root.join("ax.json"), text).unwrap();
    }
    let db = ax_db::Database::open(&root.join(".ax/ax.db"))
        .await
        .unwrap();
    let project = project_identity(db.pool()).await.unwrap();
    Project {
        _tmp: tmp,
        root,
        db,
        project,
    }
}

impl Project {
    fn spool(&self) -> Spool {
        Spool::init(&self.root, Some(&self.project), Limits::default())
            .unwrap()
            .0
    }

    fn event(&self, kind: EventType, sequence: u64, payload: serde_json::Value) -> Event {
        Event::new(
            kind,
            &self.project,
            "offline:agent-1",
            sequence,
            "agent",
            payload,
        )
    }
}

async fn remember(p: &Project, title: &str) -> String {
    ax_memory::remember(
        p.db.pool(),
        ax_memory::RememberInput {
            title: title.into(),
            body: "body".into(),
            kind: Some("decision".into()),
            tags: vec![],
            files: vec![],
            source: Some("manual".into()),
        },
    )
    .await
    .unwrap()
    .id
}

#[tokio::test]
async fn a_disabled_project_imports_nothing_and_creates_no_spool() {
    let p = project(Some(r#"{"offline":{"enabled":false}}"#)).await;
    let result = ax_usage::offline::sync(
        &p.root,
        p.db.pool(),
        "t",
        ax_memory::offline::SyncBudget::FULL,
    )
    .await;
    assert_eq!(result.outcome, SyncOutcome::Disabled);
    assert!(!Spool::root_for(&p.root).exists());
    assert!(
        ax_usage::offline::sync_for(&p.root, p.db.pool(), Trigger::Manual)
            .await
            .is_none()
    );
}

#[tokio::test]
async fn auto_sync_off_leaves_events_for_a_manual_sync() {
    let p = project(Some(r#"{"offline":{"auto_sync":false}}"#)).await;
    let spool = p.spool();
    spool
        .publish(&p.event(EventType::DecisionRecorded, 0, json!({"body": "b"})))
        .unwrap();
    assert!(
        ax_usage::offline::sync_for(&p.root, p.db.pool(), Trigger::Preflight)
            .await
            .is_none()
    );
    assert!(
        ax_usage::offline::sync_for(&p.root, p.db.pool(), Trigger::Periodic)
            .await
            .is_none()
    );
    assert_eq!(spool.status(SystemTime::now()).unwrap().pending, 1);
    let result = ax_usage::offline::sync_for(&p.root, p.db.pool(), Trigger::Manual)
        .await
        .unwrap();
    assert!(
        matches!(result.outcome, SyncOutcome::Ran(ref r) if r.accepted == 1),
        "{:?}",
        result.outcome
    );
}

#[tokio::test]
async fn without_archiving_an_explicit_sync_prunes_what_it_imported() {
    let p = project(Some(r#"{"offline":{"archive_synced_events":false}}"#)).await;
    let spool = p.spool();
    let e = p.event(EventType::DecisionRecorded, 0, json!({"body": "b"}));
    spool.publish(&e).unwrap();
    ax_usage::offline::sync_for(&p.root, p.db.pool(), Trigger::Manual)
        .await
        .unwrap();
    let s = spool.status(SystemTime::now()).unwrap();
    assert_eq!((s.pending, s.synced), (0, 0));
    // The receipt stays: the event is known to be imported.
    assert_eq!(
        spool.receipt(&e.event_id).unwrap().unwrap().status,
        ReceiptStatus::Accepted
    );
}

#[tokio::test]
async fn a_delete_waits_until_a_person_authorizes_exactly_that_event() {
    let p = project(None).await;
    let spool = p.spool();
    let memory = remember(&p, "Old decision").await;
    let delete = p.event(EventType::MemoryDeleted, 0, json!({"memory_id": memory}));
    spool.publish(&delete).unwrap();
    ax_usage::offline::sync_for(&p.root, p.db.pool(), Trigger::Manual)
        .await
        .unwrap();
    assert_eq!(spool.status(SystemTime::now()).unwrap().conflicts, 1);
    assert!(ax_memory::get(p.db.pool(), &memory)
        .await
        .unwrap()
        .is_some());

    // A person authorizes this event's exact bytes; the next sync applies it.
    let resolved = ax_usage::offline::authorize_destructive(
        &p.root,
        p.db.pool(),
        &delete.event_id,
        "test",
        Some("cleanup"),
    )
    .await
    .unwrap();
    assert_eq!((resolved.from, resolved.to), ("conflicts", "pending"));
    ax_usage::offline::sync_for(&p.root, p.db.pool(), Trigger::Manual)
        .await
        .unwrap();
    assert!(ax_memory::get(p.db.pool(), &memory)
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        spool.receipt(&delete.event_id).unwrap().unwrap().status,
        ReceiptStatus::Accepted
    );
    let trail = ops::audit_trail(&spool, 10);
    assert_eq!(trail.last().unwrap()["action"], "apply");
}

#[tokio::test]
async fn only_destructive_conflicts_can_be_applied() {
    let p = project(None).await;
    let spool = p.spool();
    let update = p.event(
        EventType::MemoryUpdated,
        0,
        json!({"memory_id": "nope", "body": "x"}),
    );
    spool.publish(&update).unwrap();
    ax_usage::offline::sync_for(&p.root, p.db.pool(), Trigger::Manual)
        .await
        .unwrap();
    assert_eq!(spool.status(SystemTime::now()).unwrap().conflicts, 1);
    let err = ax_usage::offline::authorize_destructive(
        &p.root,
        p.db.pool(),
        &update.event_id,
        "test",
        None,
    )
    .await
    .unwrap_err();
    assert!(err.contains("not destructive"), "{err}");
    // Dismissing keeps the file and records why.
    let r = ops::resolve(
        &spool,
        &update.event_id,
        Resolution::Dismiss,
        "test",
        Some("memory is gone"),
    )
    .unwrap();
    assert_eq!(r.to, "rejected");
    assert!(ops::inspect(&spool, &update.event_id).unwrap().is_some());
}

/// A client spool uploads to a "remote" project through the same calls the
/// `ax_offline import` tool makes; the answer of the first call is lost.
#[tokio::test]
async fn a_client_uploads_to_a_remote_project_and_a_lost_answer_is_safe() {
    let server = project(None).await;
    let client_dir = tempfile::tempdir().unwrap();
    let (client, _) = Spool::init(client_dir.path(), None, Limits::default()).unwrap();
    // The client learns the server's project id first (ax_offline status).
    client.set_project_id(&server.project).unwrap();
    let mut ids = Vec::new();
    for n in 0..3 {
        let e = server.event(
            EventType::DecisionRecorded,
            n,
            json!({"body": format!("remote {n}")}),
        );
        ids.push(e.event_id.clone());
        client.publish(&e).unwrap();
    }

    // First call: the server imports, the answer never arrives.
    let pool = server.db.pool().clone();
    let root = server.root.clone();
    let report = ops::upload(&client, "client", usize::MAX, |batch| {
        let (pool, root) = (pool.clone(), root.clone());
        async move {
            ax_usage::offline::import_submitted(&root, &pool, &batch).await?;
            Err("connection reset".to_string())
        }
    })
    .await
    .unwrap();
    assert_eq!(report.failed.as_deref(), Some("connection reset"));
    assert_eq!(client.status(SystemTime::now()).unwrap().pending, 3);

    // Resend: the server returns the stored receipts; nothing is doubled.
    let report = ops::upload(&client, "client", usize::MAX, |batch| {
        let (pool, root) = (pool.clone(), root.clone());
        async move { ax_usage::offline::import_submitted(&root, &pool, &batch).await }
    })
    .await
    .unwrap();
    assert_eq!(report.accepted + report.already_imported, 3, "{report:?}");
    assert_eq!(client.status(SystemTime::now()).unwrap().synced, 3);
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM memories WHERE source = 'offline'")
        .fetch_one(server.db.pool())
        .await
        .unwrap();
    assert_eq!(count, 3);
}

#[tokio::test]
async fn the_server_refuses_events_of_another_project_and_oversized_batches() {
    let server = project(None).await;
    let foreign = Event::new(
        EventType::DecisionRecorded,
        "someone-else",
        "offline:x",
        0,
        "a",
        json!({"body": "b"}),
    );
    let body = serde_json::to_string(&foreign).unwrap();
    let receipts = ax_usage::offline::import_submitted(
        &server.root,
        server.db.pool(),
        &[(foreign.event_id.clone(), body)],
    )
    .await
    .unwrap();
    assert_eq!(receipts.len(), 1);
    assert_eq!(receipts[0].status, ReceiptStatus::InvalidProject);
    assert_eq!(
        Spool::open(&server.root, Limits::default())
            .unwrap()
            .status(SystemTime::now())
            .unwrap()
            .rejected,
        1
    );
    let too_many: Vec<(String, String)> = (0..101)
        .map(|n| (format!("e{n}"), "{}".to_string()))
        .collect();
    assert!(
        ax_usage::offline::import_submitted(&server.root, server.db.pool(), &too_many)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn status_reports_counts_project_and_config_warnings() {
    let p = project(Some(r#"{"offline":{"max_storage_mb":0,"bogus":true}}"#)).await;
    p.spool();
    let status = ax_usage::offline::status_json(&p.root, Some(p.db.pool())).await;
    assert_eq!(status["databaseProject"], p.project);
    assert_eq!(status["status"]["pending"], 0);
    assert_eq!(
        status["configWarnings"].as_array().unwrap().len(),
        2,
        "{status}"
    );
    let doctor = ops::doctor(&p.spool(), Some(&p.project), SystemTime::now());
    assert!(doctor.iter().all(|f| f.level != "error"), "{doctor:?}");
}

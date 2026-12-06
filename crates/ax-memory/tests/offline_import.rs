//! Phase D: offline spool events imported into a real ax database.

use std::path::Path;

use ax_memory::offline::{project_identity, sync_offline, DbImporter, SyncBudget, SyncOutcome};
use ax_offline::{
    validate_event, Event, EventType, Importer, Limits, ReceiptStatus, RunReport, Spool, SpoolDir,
};
use serde_json::json;

async fn open() -> (tempfile::TempDir, ax_db::Database, Spool, String) {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join(".ax")).unwrap();
    let db = ax_db::Database::open(&tmp.path().join(".ax/ax.db"))
        .await
        .unwrap();
    let project = project_identity(db.pool()).await.unwrap();
    let (spool, _) = Spool::init(tmp.path(), Some(&project), Limits::default()).unwrap();
    (tmp, db, spool, project)
}

fn event(project: &str, kind: EventType, sequence: u64, payload: serde_json::Value) -> Event {
    Event::new(
        kind,
        project,
        "offline:agent-1",
        sequence,
        "test-agent",
        payload,
    )
}

async fn sync(root: &Path, db: &ax_db::Database) -> RunReport {
    match sync_offline(root, db.pool(), "test", SyncBudget::FULL)
        .await
        .unwrap()
    {
        SyncOutcome::Ran(report) => report,
        other => panic!("expected a run, got {other:?}"),
    }
}

fn files_in(spool: &Spool, dir: SpoolDir) -> usize {
    std::fs::read_dir(spool.dir(dir))
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            n.ends_with(".json")
                && ![".ready.json", ".claim.json", ".reason.json"]
                    .iter()
                    .any(|s| n.ends_with(s))
        })
        .count()
}

async fn applied_rows(db: &ax_db::Database) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM offline_applied")
        .fetch_one(db.pool())
        .await
        .unwrap()
}

#[tokio::test]
async fn a_decision_becomes_a_memory_with_its_receipt() {
    let (tmp, db, spool, project) = open().await;
    let mut e = event(
        &project,
        EventType::DecisionRecorded,
        0,
        json!({"body": "Keep the spool inside .ax.", "tags": ["spool"], "triggers": ["offline-spool-location"]}),
    );
    e.session_id = Some("axs_1".into());
    e.turn_id = Some("turn-1".into());
    spool.publish(&e).unwrap();

    let report = sync(tmp.path(), &db).await;
    assert_eq!(report.accepted, 1);
    let memory = ax_memory::get(db.pool(), &e.event_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(memory.kind, "decision");
    assert_eq!(memory.source, "offline");
    assert!(memory.tags.contains(&"offline".to_string()));
    let (session, turn): (String, String) =
        sqlx::query_as("SELECT session_id, turn_id FROM memories WHERE id = ?")
            .bind(&e.event_id)
            .fetch_one(db.pool())
            .await
            .unwrap();
    assert_eq!((session.as_str(), turn.as_str()), ("axs_1", "turn-1"));
    let receipt = spool.receipt(&e.event_id).unwrap().unwrap();
    assert_eq!(receipt.status, ReceiptStatus::Accepted);
    assert_eq!(receipt.canonical_ids["memory_id"], e.event_id);
    assert_eq!(files_in(&spool, SpoolDir::Synced), 1);
    assert_eq!(applied_rows(&db).await, 1);
}

#[tokio::test]
async fn duplicate_delivery_and_a_lost_receipt_apply_once() {
    let (tmp, db, spool, project) = open().await;
    let e = event(
        &project,
        EventType::LessonLearned,
        0,
        json!({"body": "Sync after edits."}),
    );
    spool.publish(&e).unwrap();
    sync(tmp.path(), &db).await;
    // The acknowledgement is lost: event back in pending, no receipt.
    std::fs::rename(
        spool
            .dir(SpoolDir::Synced)
            .join(format!("{}.json", e.event_id)),
        spool
            .dir(SpoolDir::Pending)
            .join(format!("{}.json", e.event_id)),
    )
    .unwrap();
    std::fs::remove_file(
        spool
            .dir(SpoolDir::Receipts)
            .join(format!("{}.json", e.event_id)),
    )
    .unwrap();
    let report = sync(tmp.path(), &db).await;
    assert_eq!(report.already_imported, 1);
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM memories WHERE source = 'offline'")
        .fetch_one(db.pool())
        .await
        .unwrap();
    assert_eq!(count, 1);
    assert_eq!(applied_rows(&db).await, 1);
}

#[tokio::test]
async fn a_crash_after_commit_before_the_receipt_is_recognised() {
    let (tmp, db, spool, project) = open().await;
    let e = event(
        &project,
        EventType::MemoryCreated,
        0,
        json!({"body": "Applied, then crashed."}),
    );
    spool.publish(&e).unwrap();
    // The importer commits, then the process dies before any file moves.
    let bytes = std::fs::read(
        spool
            .dir(SpoolDir::Pending)
            .join(format!("{}.json", e.event_id)),
    )
    .unwrap();
    let valid = validate_event(&bytes, &e.event_id, Some(&project), &Limits::default()).unwrap();
    let mut importer = DbImporter::new(db.pool());
    importer.apply(&valid).await.unwrap();

    let report = sync(tmp.path(), &db).await;
    assert_eq!(report.already_imported, 1);
    assert_eq!(report.accepted, 0);
    assert_eq!(applied_rows(&db).await, 1);
}

#[tokio::test]
async fn a_reused_event_id_is_a_conflict_and_changes_nothing() {
    let (tmp, db, spool, project) = open().await;
    let e = event(
        &project,
        EventType::DecisionRecorded,
        0,
        json!({"body": "First text."}),
    );
    spool.publish(&e).unwrap();
    sync(tmp.path(), &db).await;
    // A second writer reuses the id with other content.
    let mut other = e.clone();
    other.payload = json!({"body": "Different text."});
    spool.publish(&other).unwrap();
    let report = sync(tmp.path(), &db).await;
    assert_eq!(report.conflicts, 1);
    let memory = ax_memory::get(db.pool(), &e.event_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(memory.body, "First text.");
    assert_eq!(
        spool
            .receipt(&e.event_id)
            .unwrap()
            .unwrap()
            .reason
            .as_deref(),
        Some("event_id_reused")
    );
    assert_eq!(files_in(&spool, SpoolDir::Conflicts), 1);
}

#[tokio::test]
async fn an_update_checks_the_revision_and_a_delete_waits_for_review() {
    let (tmp, db, spool, project) = open().await;
    let created = event(
        &project,
        EventType::MemoryCreated,
        0,
        json!({"body": "v1", "kind": "convention"}),
    );
    spool.publish(&created).unwrap();
    sync(tmp.path(), &db).await;
    let memory = ax_memory::get(db.pool(), &created.event_id)
        .await
        .unwrap()
        .unwrap();

    let stale = event(
        &project,
        EventType::MemoryUpdated,
        1,
        json!({"memory_id": created.event_id, "body": "stale edit", "expected_updated_at": (memory.updated_at - 1).to_string()}),
    );
    let fresh = event(
        &project,
        EventType::MemoryUpdated,
        2,
        json!({"memory_id": created.event_id, "body": "v2", "expected_updated_at": memory.updated_at.to_string()}),
    );
    let delete = event(
        &project,
        EventType::MemoryDeleted,
        3,
        json!({"memory_id": created.event_id}),
    );
    for e in [&stale, &fresh, &delete] {
        spool.publish(e).unwrap();
    }
    let report = sync(tmp.path(), &db).await;
    assert_eq!(report.accepted, 1, "{report:?}");
    assert_eq!(report.conflicts, 2, "{report:?}");
    let memory = ax_memory::get(db.pool(), &created.event_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(memory.body, "v2");
    assert_eq!(memory.kind, "convention");
    assert_eq!(
        spool
            .receipt(&stale.event_id)
            .unwrap()
            .unwrap()
            .reason
            .as_deref(),
        Some("stale_revision")
    );
    assert_eq!(
        spool
            .receipt(&delete.event_id)
            .unwrap()
            .unwrap()
            .reason
            .as_deref(),
        Some("destructive_change_needs_review")
    );
}

#[tokio::test]
async fn test_results_and_errors_become_tagged_notes() {
    let (tmp, db, spool, project) = open().await;
    let test = event(
        &project,
        EventType::TestResult,
        0,
        json!({"command": "cargo test -p ax-offline", "status": "passed", "summary": "57 passed"}),
    );
    let error = event(
        &project,
        EventType::ErrorRecorded,
        1,
        json!({"message": "ax MCP unreachable"}),
    );
    spool.publish(&test).unwrap();
    spool.publish(&error).unwrap();
    assert_eq!(sync(tmp.path(), &db).await.accepted, 2);
    let t = ax_memory::get(db.pool(), &test.event_id)
        .await
        .unwrap()
        .unwrap();
    assert!(t.tags.contains(&"test-result".to_string()));
    assert!(t.body.contains("passed"));
    let e = ax_memory::get(db.pool(), &error.event_id)
        .await
        .unwrap()
        .unwrap();
    assert!(e.tags.contains(&"error".to_string()));
}

#[tokio::test]
async fn spec_events_wait_for_the_registry_importer() {
    // The memory importer alone does not apply specs; ax_usage::offline does.
    let (tmp, db, spool, project) = open().await;
    let e = event(
        &project,
        EventType::SpecCreated,
        0,
        json!({"title": "T", "body": "B"}),
    );
    spool.publish(&e).unwrap();
    let report = sync(tmp.path(), &db).await;
    assert_eq!(report.deferred, 1);
    assert_eq!(files_in(&spool, SpoolDir::Pending), 1);
    assert_eq!(
        spool
            .receipt(&e.event_id)
            .unwrap()
            .unwrap()
            .reason
            .as_deref(),
        Some("importer_unavailable")
    );
}

#[tokio::test]
async fn a_spool_of_another_project_is_not_imported() {
    let (tmp, db, spool, _project) = open().await;
    // The manifest was written by another database.
    std::fs::remove_file(spool.root().join("manifest.json")).unwrap();
    let (spool, _) = Spool::init(tmp.path(), Some("another-project"), Limits::default()).unwrap();
    let e = event(
        "another-project",
        EventType::DecisionRecorded,
        0,
        json!({"body": "x"}),
    );
    spool.publish(&e).unwrap();
    let outcome = sync_offline(tmp.path(), db.pool(), "test", SyncBudget::FULL)
        .await
        .unwrap();
    assert!(
        matches!(outcome, SyncOutcome::ProjectMismatch { .. }),
        "{outcome:?}"
    );
    assert_eq!(files_in(&spool, SpoolDir::Pending), 1);
}

#[tokio::test]
async fn a_spool_without_a_project_id_receives_the_database_id() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join(".ax")).unwrap();
    let db = ax_db::Database::open(&tmp.path().join(".ax/ax.db"))
        .await
        .unwrap();
    let (spool, _) = Spool::init(tmp.path(), None, Limits::default()).unwrap();
    // A file-only agent saw no project id.
    let e = event(
        ax_offline::UNRESOLVED_PROJECT,
        EventType::DecisionRecorded,
        0,
        json!({"body": "x"}),
    );
    spool.publish(&e).unwrap();
    let report = sync(tmp.path(), &db).await;
    assert_eq!(report.deferred, 1, "an unresolved project waits");
    let project = project_identity(db.pool()).await.unwrap();
    assert_eq!(
        spool.manifest().unwrap().unwrap().project_id.as_deref(),
        Some(project.as_str())
    );
}

#[tokio::test]
async fn nothing_to_do_is_cheap_and_creates_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join(".ax")).unwrap();
    let db = ax_db::Database::open(&tmp.path().join(".ax/ax.db"))
        .await
        .unwrap();
    let outcome = sync_offline(tmp.path(), db.pool(), "test", SyncBudget::PREFLIGHT)
        .await
        .unwrap();
    assert_eq!(outcome, SyncOutcome::NoSpool);
    assert!(!tmp.path().join(".ax/offline").exists());
    Spool::init(tmp.path(), None, Limits::default()).unwrap();
    let outcome = sync_offline(tmp.path(), db.pool(), "test", SyncBudget::PREFLIGHT)
        .await
        .unwrap();
    assert_eq!(outcome, SyncOutcome::Idle);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_workers_apply_each_event_once() {
    let (tmp, db, spool, project) = open().await;
    for n in 0..40 {
        let e = event(
            &project,
            EventType::DecisionRecorded,
            n,
            json!({"body": format!("decision {n}")}),
        );
        spool.publish(&e).unwrap();
    }
    let root = tmp.path().to_path_buf();
    let mut tasks = Vec::new();
    for w in 0..4 {
        let pool = db.pool().clone();
        let root = root.clone();
        tasks.push(tokio::spawn(async move {
            sync_offline(&root, &pool, &format!("worker-{w}"), SyncBudget::FULL)
                .await
                .unwrap()
        }));
    }
    let mut accepted = 0;
    for task in tasks {
        if let SyncOutcome::Ran(report) = task.await.unwrap() {
            accepted += report.accepted;
            assert!(report.store_error.is_none(), "{report:?}");
        }
    }
    assert_eq!(accepted, 40);
    assert_eq!(applied_rows(&db).await, 40);
    assert_eq!(files_in(&spool, SpoolDir::Synced), 40);
    assert_eq!(files_in(&spool, SpoolDir::Pending), 0);
}

#[tokio::test]
async fn an_operation_id_makes_remember_idempotent_across_transports() {
    let (tmp, db, spool, project) = open().await;
    let input = || ax_memory::RememberInput {
        title: "".into(),
        body: "Written online, then spooled after an ambiguous answer.".into(),
        kind: Some("decision".into()),
        tags: vec![],
        files: vec![],
        source: Some("mcp".into()),
    };
    let op = "6f1d2c3b-4a59-4e6d-8c7b-0a1b2c3d4e5f";
    let (first, replayed) = ax_memory::offline::remember_operation(db.pool(), op, input(), &[])
        .await
        .unwrap();
    assert!(!replayed);
    assert_eq!(first.id, op);
    let (again, replayed) = ax_memory::offline::remember_operation(db.pool(), op, input(), &[])
        .await
        .unwrap();
    assert!(replayed);
    assert_eq!(again.id, op);
    // The agent also wrote the operation to the spool under the same id.
    let mut e = event(
        &project,
        EventType::DecisionRecorded,
        0,
        json!({"body": "Written online, then spooled after an ambiguous answer."}),
    );
    e.event_id = op.into();
    spool.publish(&e).unwrap();
    let report = sync(tmp.path(), &db).await;
    assert_eq!(report.already_imported, 1, "{report:?}");
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM memories WHERE body LIKE 'Written online%'")
            .fetch_one(db.pool())
            .await
            .unwrap();
    assert_eq!(count, 1);
    assert!(
        ax_memory::offline::remember_operation(db.pool(), "../bad", input(), &[])
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_spool_an_agent_started_with_only_pending_is_completed_and_imported() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join(".ax/offline/pending")).unwrap();
    let db = ax_db::Database::open(&tmp.path().join(".ax/ax.db"))
        .await
        .unwrap();
    let project = project_identity(db.pool()).await.unwrap();
    // A file-only agent that knew the project id wrote an event and its marker.
    let e = event(
        &project,
        EventType::DecisionRecorded,
        0,
        json!({"body": "only pending/ existed"}),
    );
    let pending = tmp.path().join(".ax/offline/pending");
    std::fs::write(
        pending.join(format!("{}.json", e.event_id)),
        serde_json::to_vec(&e).unwrap(),
    )
    .unwrap();
    std::fs::write(
        pending.join(format!("{}.ready.json", e.event_id)),
        json!({"protocol": "ax.offline.ready", "schema_version": 1, "event_id": e.event_id})
            .to_string(),
    )
    .unwrap();
    let report = sync(tmp.path(), &db).await;
    assert_eq!(report.accepted, 1, "{report:?}");
    let spool = Spool::open(tmp.path(), Limits::default()).unwrap();
    assert!(spool
        .dir(SpoolDir::Receipts)
        .join(format!("{}.json", e.event_id))
        .exists());
    assert_eq!(
        spool.manifest().unwrap().unwrap().project_id.as_deref(),
        Some(project.as_str())
    );
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

// P04 decision 4: the capture time survives the import; the import time is
// kept apart, in `offline_applied.applied_at`.
#[tokio::test]
async fn memories_sessions_and_turns_keep_the_time_the_agent_captured_them() {
    let (tmp, db, spool, project) = open().await;
    // Days before the import, inside the capture window (P04-R05-F07).
    let start = chrono::Utc::now() - chrono::Duration::days(16);
    let captured = &start.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let ended =
        &(start + chrono::Duration::minutes(5)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let at = ax_offline::validate::parse_created_at(captured).unwrap();
    let end_at = ax_offline::validate::parse_created_at(ended).unwrap();

    let mut decision = event(
        &project,
        EventType::DecisionRecorded,
        0,
        json!({"body": "Captured offline weeks ago."}),
    );
    decision.created_at = Some(captured.into());
    let mut started = event(
        &project,
        EventType::SessionStarted,
        1,
        json!({"objective": "Ship the offline import."}),
    );
    started.created_at = Some(captured.into());
    started.session_id = Some("offline:chat-1".into());
    let mut turn = event(
        &project,
        EventType::TurnCompleted,
        2,
        json!({"outcome": "done"}),
    );
    turn.created_at = Some(ended.into());
    turn.session_id = Some("offline:chat-1".into());
    turn.turn_id = Some("offline:turn-1".into());
    for e in [&decision, &started, &turn] {
        spool.publish(e).unwrap();
    }
    let before = now_ms();
    let report = sync(tmp.path(), &db).await;
    assert_eq!(report.accepted, 3, "{report:?}");

    let memory = ax_memory::get(db.pool(), &decision.event_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((memory.created_at, memory.updated_at), (at, at));

    let ids = spool
        .receipt(&turn.event_id)
        .unwrap()
        .unwrap()
        .canonical_ids;
    let (created, updated): (i64, i64) =
        sqlx::query_as("SELECT created_at, updated_at FROM agent_sessions WHERE id = ?")
            .bind(&ids["session_id"])
            .fetch_one(db.pool())
            .await
            .unwrap();
    assert_eq!((created, updated), (at, end_at));
    let (started_at, ended_at): (Option<i64>, Option<i64>) =
        sqlx::query_as("SELECT started_at, ended_at FROM agent_turns WHERE id = ?")
            .bind(&ids["turn_id"])
            .fetch_one(db.pool())
            .await
            .unwrap();
    assert_eq!((started_at, ended_at), (Some(end_at), Some(end_at)));

    let applied_at: i64 =
        sqlx::query_scalar("SELECT applied_at FROM offline_applied WHERE event_id = ?")
            .bind(&decision.event_id)
            .fetch_one(db.pool())
            .await
            .unwrap();
    assert!(applied_at >= before, "{applied_at} < {before}");
}

#[tokio::test]
async fn an_event_without_a_time_gets_the_import_time() {
    let (tmp, db, spool, project) = open().await;
    let mut e = event(&project, EventType::LessonLearned, 0, json!({"body": "b"}));
    e.created_at = None;
    spool.publish(&e).unwrap();
    let before = now_ms();
    sync(tmp.path(), &db).await;
    let memory = ax_memory::get(db.pool(), &e.event_id)
        .await
        .unwrap()
        .unwrap();
    assert!(memory.created_at >= before);
}

// P04 decision 5: the permissions in force at import decide. A memory that
// names a file outside the project is refused as `ax_remember` refuses it.
#[tokio::test]
async fn a_denied_memory_is_unauthorized_kept_for_review_and_not_retried() {
    let (tmp, db, spool, project) = open().await;
    let foreign = event(
        &project,
        EventType::DecisionRecorded,
        0,
        json!({"body": "Change the hosts file.", "files": ["/etc/hosts"]}),
    );
    let inside = event(
        &project,
        EventType::DecisionRecorded,
        1,
        json!({"body": "Change the config provider.", "files": ["src/config.rs"]}),
    );
    spool.publish(&foreign).unwrap();
    spool.publish(&inside).unwrap();

    let report = sync(tmp.path(), &db).await;
    assert_eq!(
        (report.accepted, report.unauthorized, report.conflicts),
        (1, 1, 0),
        "{report:?}"
    );
    assert!(ax_memory::get(db.pool(), &foreign.event_id)
        .await
        .unwrap()
        .is_none());
    assert!(ax_memory::get(db.pool(), &inside.event_id)
        .await
        .unwrap()
        .is_some());
    let receipt = spool.receipt(&foreign.event_id).unwrap().unwrap();
    assert_eq!(receipt.status, ReceiptStatus::Unauthorized);
    assert_eq!(receipt.reason.as_deref(), Some("foreign_memory_path"));
    assert_eq!(files_in(&spool, SpoolDir::Conflicts), 1);
    assert_eq!(files_in(&spool, SpoolDir::Pending), 0);
    assert_eq!(applied_rows(&db).await, 1);
    let status = spool.status(std::time::SystemTime::now()).unwrap();
    assert_eq!(
        (status.unauthorized, status.conflicts, status.committed),
        (1, 1, 1)
    );

    // The next sync does not pick it up again.
    let outcome = sync_offline(tmp.path(), db.pool(), "test", SyncBudget::FULL)
        .await
        .unwrap();
    assert_eq!(outcome, SyncOutcome::Idle);
    assert_eq!(files_in(&spool, SpoolDir::Conflicts), 1);
}

/// P04-R05-F01 (T12, OD-14): an event a remote client uploaded is checked
/// against that client's grants by every import that meets it, the local
/// preflight sync included. A `memory:write` client applies memories, never
/// specs; an event of the local spool keeps today's checks.
#[tokio::test]
async fn a_remote_submitter_applies_only_what_its_grants_write_online() {
    let (tmp, db, spool, project) = open().await;
    let writer = ax_offline::Submitter::Remote(ax_offline::RemoteGrants {
        write: true,
        admin: false,
        client_scopes: Some(vec!["memory:write".into()]),
    });
    let memory = event(
        &project,
        EventType::DecisionRecorded,
        0,
        json!({"body": "Uploaded by a memory writer."}),
    );
    let spec = event(
        &project,
        EventType::SpecCreated,
        1,
        json!({"title": "Uploaded spec", "body": "Not for a memory writer."}),
    );
    let local_spec = event(
        &project,
        EventType::SpecCreated,
        2,
        json!({"title": "Local spec", "body": "Written on this machine."}),
    );
    for e in [&memory, &spec] {
        ax_memory::offline::record_submitter(db.pool(), &e.event_id, &writer)
            .await
            .unwrap();
    }
    // A local submitter records nothing.
    ax_memory::offline::record_submitter(
        db.pool(),
        &local_spec.event_id,
        &ax_offline::Submitter::Local,
    )
    .await
    .unwrap();
    for e in [&memory, &spec, &local_spec] {
        spool.publish(e).unwrap();
    }

    let report = sync(tmp.path(), &db).await;
    // The local spec waits for `ax_usage` (importer_unavailable) as before.
    assert_eq!(
        (report.accepted, report.unauthorized, report.deferred),
        (1, 1, 1),
        "{report:?}"
    );
    assert!(ax_memory::get(db.pool(), &memory.event_id)
        .await
        .unwrap()
        .is_some());
    let receipt = spool.receipt(&spec.event_id).unwrap().unwrap();
    assert_eq!(receipt.status, ReceiptStatus::Unauthorized);
    assert_eq!(
        receipt.reason.as_deref(),
        Some("submitter_not_permitted: ax_spec_create")
    );
    assert_eq!(
        spool.receipt(&local_spec.event_id).unwrap().unwrap().status,
        ReceiptStatus::Deferred
    );

    // A remote event that names a foreign path is still refused by the
    // online check as well.
    let foreign = event(
        &project,
        EventType::DecisionRecorded,
        3,
        json!({"body": "Change the hosts file.", "files": ["/etc/hosts"]}),
    );
    ax_memory::offline::record_submitter(db.pool(), &foreign.event_id, &writer)
        .await
        .unwrap();
    let mut importer = DbImporter::new(db.pool()).with_root(tmp.path());
    let bytes = serde_json::to_vec(&foreign).unwrap();
    let validated = validate_event(
        &bytes,
        &foreign.event_id,
        Some(&project),
        &Limits::default(),
    )
    .unwrap();
    assert_eq!(
        importer.permitted(&validated).await.unwrap().as_deref(),
        Some("foreign_memory_path")
    );
    // An unreadable record denies.
    sqlx::query("UPDATE project_metadata SET value = 'nonsense' WHERE key = ?")
        .bind(format!("offline_submitter:{}", foreign.event_id))
        .execute(db.pool())
        .await
        .unwrap();
    assert_eq!(
        importer.permitted(&validated).await.unwrap().as_deref(),
        Some("submitter_unreadable")
    );
}

/// OD-15 (P04-R05-F02): while the `transports` configuration forbids the
/// offline transport, import leaves every spooled event pending.
#[tokio::test]
async fn a_forbidden_offline_transport_leaves_events_pending() {
    let (tmp, db, spool, project) = open().await;
    let e = event(
        &project,
        EventType::DecisionRecorded,
        0,
        json!({"body": "Imported once the transport is permitted again."}),
    );
    spool.publish(&e).unwrap();
    std::fs::write(
        tmp.path().join("ax.json"),
        r#"{"transports":{"offline":false}}"#,
    )
    .unwrap();
    let outcome = sync_offline(tmp.path(), db.pool(), "test", SyncBudget::FULL)
        .await
        .unwrap();
    assert_eq!(outcome, SyncOutcome::Disabled);
    assert_eq!(files_in(&spool, SpoolDir::Pending), 1);
    assert!(spool.receipt(&e.event_id).unwrap().is_none());
    assert_eq!(applied_rows(&db).await, 0);

    std::fs::remove_file(tmp.path().join("ax.json")).unwrap();
    if ax_offline::config::offline_refusal(tmp.path()).is_none() {
        let report = sync(tmp.path(), &db).await;
        assert_eq!(report.accepted, 1, "{report:?}");
    }
}

#[tokio::test]
async fn an_operation_writes_its_memory_and_record_together() {
    let (_tmp, db, _spool, _project) = open().await;
    let op = "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d";
    let (row, replayed) = ax_memory::offline::remember_operation(
        db.pool(),
        op,
        ax_memory::RememberInput {
            title: "".into(),
            body: "One transaction.\nSecond line.".into(),
            kind: None,
            tags: vec!["t".into()],
            files: vec![],
            source: Some("cli".into()),
        },
        &["atomic-operation-record".to_string()],
    )
    .await
    .unwrap();
    assert!(!replayed);
    assert_eq!(row.title, "One transaction.");
    assert_eq!(row.kind, "note");
    let stored = ax_memory::get(db.pool(), op).await.unwrap().unwrap();
    assert_eq!(stored.source, "cli");
    let (hash, kind): (String, String) =
        sqlx::query_as("SELECT content_hash, event_type FROM offline_applied WHERE event_id = ?")
            .bind(op)
            .fetch_one(db.pool())
            .await
            .unwrap();
    assert_eq!(hash, ax_offline::ONLINE_CONTENT_HASH);
    assert_eq!(kind, "memory.created");
    let cue: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM memory_cues WHERE memory_id = ? AND source = 'trigger'",
    )
    .bind(op)
    .fetch_one(db.pool())
    .await
    .unwrap();
    assert_eq!(cue, 1);
}

fn note(body: &str) -> ax_memory::RememberInput {
    ax_memory::RememberInput {
        title: "".into(),
        body: body.into(),
        kind: None,
        tags: vec![],
        files: vec![],
        source: Some("mcp".into()),
    }
}

/// P04-R05-F09: an operation stores session and turn as `ax remember`
/// does: `''` (the columns are `NOT NULL DEFAULT ''`), never NULL.
#[tokio::test]
async fn an_operation_stores_session_and_turn_as_the_online_path_does() {
    let (_tmp, db, _spool, _project) = open().await;
    let (op, _) =
        ax_memory::offline::remember_operation(db.pool(), "op-parity-1", note("Operation."), &[])
            .await
            .unwrap();
    let plain = ax_memory::remember(db.pool(), note("Plain."))
        .await
        .unwrap();
    for id in [&op.id, &plain.id] {
        let (session, turn): (Option<String>, Option<String>) =
            sqlx::query_as("SELECT session_id, turn_id FROM memories WHERE id = ?")
                .bind(id)
                .fetch_one(db.pool())
                .await
                .unwrap();
        assert_eq!(
            (session.as_deref(), turn.as_deref()),
            (Some(""), Some("")),
            "{id}"
        );
    }
}

/// P04-R05-F09: a committed operation whose memory was deleted or purged
/// is never applied again, and an id a purge tombstoned is refused; the
/// ledger row stays, so the operation still counts as committed.
#[tokio::test]
async fn a_committed_operation_whose_memory_is_gone_is_not_applied_again() {
    let (_tmp, db, _spool, _project) = open().await;
    let pool = db.pool();
    for (op, purge) in [("op-deleted-1", false), ("op-purged-1", true)] {
        ax_memory::offline::remember_operation(pool, op, note("Then removed."), &[])
            .await
            .unwrap();
        if purge {
            assert!(ax_memory::purge_memory(pool, op).await.unwrap());
        } else {
            assert!(ax_memory::store::delete(pool, op).await.unwrap());
        }
        let err = ax_memory::offline::remember_operation(pool, op, note("Again."), &[])
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("already committed"), "{op}: {err}");
        assert!(ax_memory::get(pool, op).await.unwrap().is_none(), "{op}");
        let ledger: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM offline_applied WHERE event_id = ?")
                .bind(op)
                .fetch_one(pool)
                .await
                .unwrap();
        assert_eq!(ledger, 1, "{op}");
    }
    // A tombstone without an operation (a purged memory that had this id).
    sqlx::query("INSERT INTO memory_tombstones (memory_id, purged_at) VALUES (?, 1)")
        .bind("op-tombstoned-1")
        .execute(pool)
        .await
        .unwrap();
    let err = ax_memory::offline::remember_operation(pool, "op-tombstoned-1", note("No."), &[])
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("deleted memory"), "{err}");
    assert!(ax_memory::get(pool, "op-tombstoned-1")
        .await
        .unwrap()
        .is_none());
}

fn memory_writer() -> ax_offline::Submitter {
    ax_offline::Submitter::Remote(ax_offline::RemoteGrants {
        write: true,
        admin: false,
        client_scopes: Some(vec!["memory:write".into()]),
    })
}

fn checked_event(project: &str, e: &Event) -> ax_offline::Validated {
    let bytes = serde_json::to_vec(e).unwrap();
    validate_event(&bytes, &e.event_id, Some(project), &Limits::default()).unwrap()
}

/// P04-C01-F01, P05-R06-F01: a submitter record binds the authority to the
/// bytes that were uploaded. An event whose bytes differ from its record
/// never falls back to the local authority: it is denied as
/// `submitter_mismatch`. A record is never overwritten, so a second upload
/// under the same id cannot change the authority the first one stored.
#[tokio::test]
async fn a_submitter_record_applies_only_to_the_bytes_it_was_uploaded_with() {
    use ax_memory::offline::SubmitterClaim;
    let (tmp, db, _spool, project) = open().await;
    let spec = event(
        &project,
        EventType::SpecCreated,
        0,
        json!({"title": "Local spec", "body": "Written on this machine."}),
    );
    let checked = checked_event(&project, &spec);
    let mut importer = DbImporter::new(db.pool()).with_root(tmp.path());
    let record = |hash: &str| ax_memory::offline::SubmitterRecord {
        submitter: memory_writer(),
        content_hash: Some(hash.to_string()),
        principal: None,
    };
    assert_eq!(
        ax_memory::offline::record_submitter_for(db.pool(), &spec.event_id, &record("other-bytes"))
            .await
            .unwrap(),
        SubmitterClaim::Recorded
    );
    assert_eq!(
        importer.permitted(&checked).await.unwrap().as_deref(),
        Some("submitter_mismatch")
    );
    // A second record for the event's own bytes is refused and changes
    // nothing: the first record stays, and the event stays denied.
    assert_eq!(
        ax_memory::offline::record_submitter_for(
            db.pool(),
            &spec.event_id,
            &record(&checked.content_hash),
        )
        .await
        .unwrap(),
        SubmitterClaim::Conflicting
    );
    assert_eq!(
        importer.permitted(&checked).await.unwrap().as_deref(),
        Some("submitter_mismatch")
    );
    // The same record again is recognised as already there.
    assert_eq!(
        ax_memory::offline::record_submitter_for(db.pool(), &spec.event_id, &record("other-bytes"))
            .await
            .unwrap(),
        SubmitterClaim::Existing
    );

    // A record bound to the event's bytes applies its grants.
    let other = event(
        &project,
        EventType::SpecCreated,
        1,
        json!({"title": "Uploaded spec", "body": "Sent by a remote client."}),
    );
    let other_checked = checked_event(&project, &other);
    ax_memory::offline::record_submitter_for(
        db.pool(),
        &other.event_id,
        &record(&other_checked.content_hash),
    )
    .await
    .unwrap();
    assert_eq!(
        importer.permitted(&other_checked).await.unwrap().as_deref(),
        Some("submitter_not_permitted: ax_spec_create")
    );

    // A record that cannot be read denies too.
    let unreadable = event(
        &project,
        EventType::DecisionRecorded,
        2,
        json!({"body": "Its record is damaged."}),
    );
    sqlx::query("INSERT INTO project_metadata (key, value, updated_at) VALUES (?, ?, 1)")
        .bind(format!("offline_submitter:{}", unreadable.event_id))
        .bind("{not json")
        .execute(db.pool())
        .await
        .unwrap();
    let unreadable_checked = checked_event(&project, &unreadable);
    assert_eq!(
        importer
            .permitted(&unreadable_checked)
            .await
            .unwrap()
            .as_deref(),
        Some("submitter_unreadable")
    );
    assert_eq!(
        ax_memory::offline::record_submitter_for(
            db.pool(),
            &unreadable.event_id,
            &record(&unreadable_checked.content_hash),
        )
        .await
        .unwrap(),
        SubmitterClaim::Conflicting
    );

    // Only an event with no record at all is the project's own.
    let local = event(
        &project,
        EventType::DecisionRecorded,
        3,
        json!({"body": "Captured on this machine."}),
    );
    assert_eq!(
        importer
            .permitted(&checked_event(&project, &local))
            .await
            .unwrap(),
        None
    );
}

/// P04-C01-F02: with a registered check, the principal an event was
/// uploaded by is checked again at import; a revoked one is denied, an
/// undecidable one fails closed, and without a check every recorded
/// principal fails closed as well (P05-R06-F02).
#[tokio::test]
async fn the_uploading_principal_is_checked_again_at_import() {
    use ax_memory::offline::{PrincipalStatus, SubmitterRecord};
    let (tmp, db, _spool, project) = open().await;
    let mut importer = DbImporter::new(db.pool()).with_root(tmp.path());
    let mut uploaded = Vec::new();
    for (sequence, principal) in [
        (0, "client:active"),
        (1, "client:revoked"),
        (2, "client:unreachable"),
    ] {
        let e = event(
            &project,
            EventType::DecisionRecorded,
            sequence,
            json!({"body": format!("Uploaded by {principal}.")}),
        );
        let checked = checked_event(&project, &e);
        ax_memory::offline::record_submitter_for(
            db.pool(),
            &e.event_id,
            &SubmitterRecord {
                submitter: memory_writer(),
                content_hash: Some(checked.content_hash.clone()),
                principal: Some(principal.to_string()),
            },
        )
        .await
        .unwrap();
        uploaded.push(checked);
    }
    let check: ax_memory::offline::PrincipalCheck = std::sync::Arc::new(|principal: String| {
        Box::pin(async move {
            match principal.as_str() {
                "client:revoked" => PrincipalStatus::Revoked,
                "client:unreachable" => PrincipalStatus::Unavailable,
                _ => PrincipalStatus::Active,
            }
        }) as std::pin::Pin<Box<dyn std::future::Future<Output = PrincipalStatus> + Send>>
    });
    ax_memory::offline::set_principal_check(Some(check));
    let mut denials = Vec::new();
    for checked in &uploaded {
        denials.push(importer.permitted(checked).await.unwrap());
    }
    ax_memory::offline::set_principal_check(None);
    assert_eq!(
        denials,
        vec![
            None,
            Some("submitter_revoked".to_string()),
            Some("submitter_unverifiable".to_string()),
        ]
    );
    // P05-R06-F02: without a check, nothing can say the uploader still
    // holds its access, so every event with a recorded principal fails
    // closed.
    for checked in &uploaded {
        assert_eq!(
            importer.permitted(checked).await.unwrap().as_deref(),
            Some("submitter_unverifiable")
        );
    }
}

async fn submitter_keys(pool: &sqlx::SqlitePool) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT key FROM project_metadata
         WHERE key >= 'offline_submitter:' AND key < 'offline_submitter;' ORDER BY key",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

/// P04-C01-F05: submitter records are pruned once no import needs them:
/// applied events and events gone from the spool. Records of events set
/// aside (a person may retry them) and fresh records stay.
#[tokio::test]
async fn submitter_records_are_pruned_once_no_import_needs_them() {
    let (tmp, db, spool, project) = open().await;
    let pool = db.pool();
    let applied = event(
        &project,
        EventType::DecisionRecorded,
        0,
        json!({"body": "Uploaded and applied."}),
    );
    let refused = event(
        &project,
        EventType::SpecCreated,
        1,
        json!({"title": "Uploaded spec", "body": "Not for a memory writer."}),
    );
    for e in [&applied, &refused] {
        ax_memory::offline::record_submitter(pool, &e.event_id, &memory_writer())
            .await
            .unwrap();
        spool.publish(e).unwrap();
    }
    ax_memory::offline::record_submitter(pool, "gone-from-the-spool", &memory_writer())
        .await
        .unwrap();
    let report = sync(tmp.path(), &db).await;
    assert_eq!((report.accepted, report.unauthorized), (1, 1), "{report:?}");
    assert_eq!(submitter_keys(pool).await.len(), 3);
    // Fresh records are never pruned: an upload may be about to publish.
    assert_eq!(
        ax_memory::offline::prune_submitters(pool, &spool, ax_memory::offline::SUBMITTER_MIN_AGE)
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        ax_memory::offline::prune_submitters(pool, &spool, std::time::Duration::ZERO)
            .await
            .unwrap(),
        2
    );
    assert_eq!(
        submitter_keys(pool).await,
        vec![format!("offline_submitter:{}", refused.event_id)]
    );
}

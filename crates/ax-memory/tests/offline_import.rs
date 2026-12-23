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

/// An agent without ax (a cloud session) writes its turn as events. A new chat
/// in the project gets that turn where work was left, like a turn of an IDE.
#[tokio::test]
async fn a_turn_that_ended_offline_is_where_work_was_left() {
    let (tmp, db, spool, project) = open().await;
    let mut started = event(
        &project,
        EventType::TurnStarted,
        0,
        json!({"prompt": "Give a new chat enough to go on"}),
    );
    let mut done = event(
        &project,
        EventType::TurnCompleted,
        1,
        json!({
            "outcome": "The block names where a session stopped. Not installed yet.",
            "files": ["crates/ax-memory/src/intel.rs"]
        }),
    );
    for e in [&mut started, &mut done] {
        e.session_id = Some("offline:cloud-1".into());
        e.turn_id = Some("offline:turn-1".into());
        spool.publish(e).unwrap();
    }
    let report = sync(tmp.path(), &db).await;
    assert_eq!(report.accepted, 2, "{report:?}");

    let turns = ax_memory::intel::all_turns(tmp.path());
    assert_eq!(turns.len(), 1, "kept once, at its end: {turns:?}");
    let kept = &turns[0];
    assert_eq!(kept.source, "offline");
    assert_eq!(kept.request, "Give a new chat enough to go on");
    assert_eq!(kept.files, ["crates/ax-memory/src/intel.rs"]);
    assert_eq!(
        kept.branch, "",
        "the event names no branch, and the one checked out here is not the agent's"
    );

    let resume = ax_memory::intel::resume(
        tmp.path(),
        "main",
        &[],
        "axs-new-chat",
        3,
        ax_memory::intel::now_ms(),
        &ax_memory::intel::prompt_as_is,
    )
    .unwrap();
    let text = ax_memory::intel::format_resume(&resume, ax_memory::intel::RESUME_BUDGET_CHARS);
    // ax gives an id that starts with `offline:` one of its own.
    assert!(
        text.contains("session \"test-agent (kept from offline events)\"")
            && text.contains("): The block names where a session stopped. Not installed yet.\n  The person asked last: \"Give a new chat enough to go on\"\n  Changed 1 file(s): crates/ax-memory/src/intel.rs"),
        "{text}"
    );
}

/// An agent without ax names the branch it worked on, so its turn counts for
/// that feature.
#[tokio::test]
async fn an_offline_turn_keeps_the_branch_it_names() {
    let (tmp, db, spool, project) = open().await;
    let mut done = event(
        &project,
        EventType::TurnCompleted,
        0,
        json!({"prompt": "Round the total", "outcome": "Rounded.", "branch": "feat/ledger"}),
    );
    done.session_id = Some("offline:cloud-2".into());
    done.turn_id = Some("offline:turn-9".into());
    spool.publish(&done).unwrap();
    let report = sync(tmp.path(), &db).await;
    assert_eq!(report.accepted, 1, "{report:?}");
    let turns = ax_memory::intel::all_turns(tmp.path());
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].branch, "feat/ledger");

    // Its commits, and the spec, plan and step it refers to, are kept with it.
    let mut labelled = event(
        &project,
        EventType::TurnCompleted,
        1,
        json!({
            "prompt": "Now refunds",
            "outcome": "Refunds round down.",
            "branch": "feat/ledger",
            "commits": ["abc1234 Round refunds down"],
        }),
    );
    labelled.session_id = Some("offline:cloud-2".into());
    labelled.turn_id = Some("offline:turn-11".into());
    // The id of a spec folder of the project is that folder.
    std::fs::create_dir_all(tmp.path().join("specs/2026-01-02-ledger")).unwrap();
    labelled.references = Some(ax_offline::model::References {
        spec_id: Some("2026-01-02-ledger".into()),
        plan_id: None,
        step_id: Some("phase-2".into()),
        work_item_id: None,
    });
    spool.publish(&labelled).unwrap();
    assert_eq!(sync(tmp.path(), &db).await.accepted, 1);
    let turns = ax_memory::intel::all_turns(tmp.path());
    let kept = turns.iter().find(|t| t.request == "Now refunds").unwrap();
    assert_eq!(
        (
            kept.spec.as_str(),
            kept.step.as_str(),
            kept.bound_by.as_str()
        ),
        ("specs/2026-01-02-ledger", "phase 2", "named")
    );
    assert_eq!(kept.commits.len(), 1);
    assert_eq!(kept.commits[0].subject, "Round refunds down");
    // Both turns are the feature's: its record follows the events.
    let feature = ax_memory::intel::handoff::find_handoff(tmp.path(), "feat/ledger").unwrap();
    assert_eq!((feature.turns, feature.commit_count), (2, 1));
    assert_eq!(feature.spec, "specs/2026-01-02-ledger");

    // A branch that is no text is no event.
    let mut wrong = event(
        &project,
        EventType::TurnCompleted,
        2,
        json!({"outcome": "x", "branch": 7}),
    );
    wrong.session_id = Some("offline:cloud-2".into());
    wrong.turn_id = Some("offline:turn-10".into());
    assert!(spool.publish(&wrong).is_err() || sync(tmp.path(), &db).await.accepted == 0);
}

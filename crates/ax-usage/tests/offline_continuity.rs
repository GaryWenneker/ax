//! Phase E: offline sessions, turns, specs, plans and working context are
//! imported into ax, provisional ids are reconciled, and the context
//! snapshot lets an agent continue offline.

use std::path::Path;
use std::time::SystemTime;

use ax_memory::offline::{project_identity, SyncBudget, SyncOutcome};
use ax_offline::{reconstruct, Event, EventType, Limits, References, RunReport, Spool};
use serde_json::json;

/// One usage database for the whole test process: `AX_USAGE_DB` is process
/// wide, so it must not point into a folder one test deletes while another
/// still writes. Working contexts are keyed by project root, so tests stay
/// apart.
fn usage_db_once(_dir: &Path) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let dir = tempfile::tempdir().unwrap().keep();
        std::env::set_var("AX_USAGE_DB", dir.join("usage.db").display().to_string());
    });
}

struct Fixture {
    _tmp: tempfile::TempDir,
    _usage: tempfile::TempDir,
    root: std::path::PathBuf,
    db: ax_db::Database,
    spool: Spool,
    project: String,
}

async fn fixture() -> Fixture {
    let usage = tempfile::tempdir().unwrap();
    usage_db_once(usage.path());
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    std::fs::create_dir_all(root.join(".ax")).unwrap();
    let db = ax_db::Database::open(&root.join(".ax/ax.db"))
        .await
        .unwrap();
    let project = project_identity(db.pool()).await.unwrap();
    let (spool, _) = Spool::init(&root, Some(&project), Limits::default()).unwrap();
    Fixture {
        _tmp: tmp,
        _usage: usage,
        root,
        db,
        spool,
        project,
    }
}

impl Fixture {
    fn event(&self, kind: EventType, sequence: u64, payload: serde_json::Value) -> Event {
        let mut e = Event::new(
            kind,
            &self.project,
            "offline:agent-1",
            sequence,
            "agent",
            payload,
        );
        e.session_id = Some("offline:chat-1".into());
        e
    }

    async fn sync(&self) -> RunReport {
        let result =
            ax_usage::offline::sync(&self.root, self.db.pool(), "test", SyncBudget::FULL).await;
        match result.outcome {
            SyncOutcome::Ran(report) => report,
            other => panic!(
                "expected a run, got {other:?} ({:?})",
                result.snapshot_error
            ),
        }
    }

    async fn canonical(&self, offline_id: &str) -> String {
        sqlx::query_scalar("SELECT canonical_id FROM offline_id_map WHERE offline_id = ?")
            .bind(offline_id)
            .fetch_one(self.db.pool())
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn an_offline_session_with_turns_becomes_one_canonical_session() {
    let f = fixture().await;
    let started = f.event(EventType::SessionStarted, 0, json!({}));
    let mut turn = f.event(
        EventType::TurnStarted,
        1,
        json!({"prompt": "fix the login"}),
    );
    turn.turn_id = Some("offline:turn-1".into());
    let mut done = f.event(
        EventType::TurnCompleted,
        2,
        json!({"outcome": "fixed", "files": ["src/login.rs"]}),
    );
    done.turn_id = Some("offline:turn-1".into());
    let decision = f.event(
        EventType::DecisionRecorded,
        3,
        json!({"body": "Keep sessions in cookies."}),
    );
    let summary = f.event(
        EventType::SessionCompleted,
        4,
        json!({"summary": "Login fixed offline."}),
    );
    for e in [&started, &turn, &done, &decision, &summary] {
        f.spool.publish(e).unwrap();
    }
    let report = f.sync().await;
    assert_eq!(report.accepted, 5, "{report:?}");

    let session = f.canonical("offline:chat-1").await;
    assert!(session.starts_with("axs_"), "{session}");
    let (project_id,): (String,) =
        sqlx::query_as("SELECT project_id FROM agent_sessions WHERE id = ?")
            .bind(&session)
            .fetch_one(f.db.pool())
            .await
            .unwrap();
    assert_eq!(project_id, f.root.display().to_string());
    let turn_id = f.canonical("offline:turn-1").await;
    let (owner, prompt, outcome, files): (String, String, Option<String>, String) =
        sqlx::query_as("SELECT session_id, prompt, outcome, files FROM agent_turns WHERE id = ?")
            .bind(&turn_id)
            .fetch_one(f.db.pool())
            .await
            .unwrap();
    assert_eq!(owner, session);
    assert_eq!(prompt, "fix the login");
    assert_eq!(outcome.as_deref(), Some("fixed"));
    assert!(files.contains("src/login.rs"));
    // The decision and the summary are memories of the canonical session.
    let sessions: Vec<String> =
        sqlx::query_scalar("SELECT session_id FROM memories WHERE id IN (?, ?)")
            .bind(&decision.event_id)
            .bind(&summary.event_id)
            .fetch_all(f.db.pool())
            .await
            .unwrap();
    assert_eq!(sessions, vec![session.clone(), session.clone()]);
}

#[tokio::test]
async fn a_session_without_an_objective_is_kept() {
    let f = fixture().await;
    f.spool
        .publish(&f.event(EventType::SessionStarted, 0, json!({})))
        .unwrap();
    assert_eq!(f.sync().await.accepted, 1);
    let session = f.canonical("offline:chat-1").await;
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM agent_sessions WHERE id = ?")
        .bind(&session)
        .fetch_one(f.db.pool())
        .await
        .unwrap();
    assert_eq!(count, 1);
}

#[tokio::test]
async fn offline_specs_and_plans_enter_the_registry_with_revision_checks() {
    let f = fixture().await;
    let mut spec = f.event(
        EventType::SpecCreated,
        0,
        json!({"title": "Offline login", "body": "Users stay signed in offline."}),
    );
    spec.references = Some(References {
        spec_id: Some("offline:login-spec".into()),
        ..References::default()
    });
    let mut plan = f.event(
        EventType::PlanCreated,
        1,
        json!({"title": "Plan A", "body": "1. Cache the token."}),
    );
    plan.references = Some(References {
        spec_id: Some("offline:login-spec".into()),
        plan_id: Some("offline:login-plan".into()),
        ..References::default()
    });
    plan.depends_on = vec![spec.event_id.clone()];
    let mut good = f.event(
        EventType::PlanUpdated,
        2,
        json!({"body": "1. Cache the token.\n2. Refresh it.", "based_on_revision": 1}),
    );
    good.references = plan.references.clone();
    let mut stale = f.event(
        EventType::PlanUpdated,
        3,
        json!({"body": "1. Something else.", "based_on_revision": 1}),
    );
    stale.references = plan.references.clone();
    for e in [&plan, &spec, &good, &stale] {
        f.spool.publish(e).unwrap();
    }
    let report = f.sync().await;
    assert_eq!(report.accepted, 3, "{report:?}");
    assert_eq!(report.conflicts, 1, "{report:?}");
    assert_eq!(
        f.spool
            .receipt(&stale.event_id)
            .unwrap()
            .unwrap()
            .reason
            .as_deref(),
        Some("stale_revision")
    );
    let spec_id = f.canonical("offline:login-spec").await;
    assert!(spec_id.starts_with("login-spec-"), "{spec_id}");
    let plan_id = f.canonical("offline:login-plan").await;
    let body: String = sqlx::query_scalar(
        "SELECT body FROM plan_revisions WHERE plan_id = ? ORDER BY version DESC LIMIT 1",
    )
    .bind(&plan_id)
    .fetch_one(f.db.pool())
    .await
    .unwrap();
    assert!(body.contains("Refresh it"));
    let specs = ax_usage::list_specs(f.db.pool()).await.unwrap();
    assert!(specs.iter().any(|s| s.id == spec_id));
}

#[tokio::test]
async fn progress_and_checkpoints_become_tagged_memories() {
    let f = fixture().await;
    let mut step = f.event(
        EventType::PlanStepCompleted,
        0,
        json!({"note": "tests pass", "evidence": ["cargo test -p ax-offline"]}),
    );
    step.references = Some(References {
        plan_id: Some("ax-plan-resilient-memory-e".into()),
        step_id: Some("E.4".into()),
        ..References::default()
    });
    let checkpoint = f.event(
        EventType::ContextCheckpoint,
        1,
        json!({"summary": "Half way through E."}),
    );
    f.spool.publish(&step).unwrap();
    f.spool.publish(&checkpoint).unwrap();
    assert_eq!(f.sync().await.accepted, 2);
    let memory = ax_memory::get(f.db.pool(), &step.event_id)
        .await
        .unwrap()
        .unwrap();
    assert!(memory.tags.contains(&"plan-progress".to_string()));
    assert!(memory.tags.contains(&"step:E.4".to_string()));
    assert!(memory.body.contains("completed"));
    let memory = ax_memory::get(f.db.pool(), &checkpoint.event_id)
        .await
        .unwrap()
        .unwrap();
    assert!(memory.tags.contains(&"checkpoint".to_string()));
}

#[tokio::test]
async fn working_context_updates_reach_the_canonical_session() {
    let f = fixture().await;
    let e = f.event(
        EventType::ContextUpdated,
        0,
        json!({"decisions": ["Cache the token for 24 hours"], "open_questions": ["Is Safari OK?"]}),
    );
    f.spool.publish(&e).unwrap();
    let report = f.sync().await;
    assert_eq!(report.accepted, 1, "{report:?}");
    let session = f.canonical("offline:chat-1").await;
    let stored = ax_usage::project_working_context(&f.root, &session)
        .await
        .unwrap()
        .expect("notes for the canonical session");
    assert!(stored
        .context
        .decisions
        .iter()
        .any(|d| d.contains("24 hours")));
}

#[tokio::test]
async fn sync_creates_the_spool_and_a_snapshot_an_offline_agent_can_read() {
    let usage = tempfile::tempdir().unwrap();
    usage_db_once(usage.path());
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join(".ax")).unwrap();
    let db = ax_db::Database::open(&tmp.path().join(".ax/ax.db"))
        .await
        .unwrap();
    ax_memory::remember(
        db.pool(),
        ax_memory::RememberInput {
            title: "Use the offline spool".into(),
            body: "Agents write events when ax is down.".into(),
            kind: Some("decision".into()),
            tags: vec![],
            files: vec![],
            source: Some("manual".into()),
        },
    )
    .await
    .unwrap();
    let result =
        ax_usage::offline::sync(tmp.path(), db.pool(), "test", SyncBudget::PREFLIGHT).await;
    assert_eq!(result.outcome, SyncOutcome::Idle);
    assert!(result.snapshot.is_some(), "{:?}", result.snapshot_error);

    let spool = Spool::open(tmp.path(), Limits::default()).unwrap();
    assert_eq!(
        spool.manifest().unwrap().unwrap().project_id,
        Some(project_identity(db.pool()).await.unwrap())
    );
    let view = reconstruct(&spool, SystemTime::now()).unwrap();
    assert!(!view.stale);
    let snapshot = view.snapshot.unwrap();
    assert_eq!(snapshot.kind, "context");
    let decisions = snapshot.data["recent_decisions"].as_array().unwrap();
    assert!(decisions
        .iter()
        .any(|d| d["title"] == "Use the offline spool"));
    // Not rewritten on the next preflight within the interval.
    let again = ax_usage::offline::sync(tmp.path(), db.pool(), "test", SyncBudget::PREFLIGHT).await;
    assert!(again.snapshot.is_none());
}

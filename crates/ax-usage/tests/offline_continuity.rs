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

// ---------------------------------------------------------------- the session register

/// Unix ms of an RFC 3339 time.
fn ms(time: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(time)
        .unwrap()
        .timestamp_millis()
}

impl Fixture {
    /// An event of turn `turn` that happened at `time`.
    fn turn_event(
        &self,
        kind: EventType,
        sequence: u64,
        turn: &str,
        time: &str,
        payload: serde_json::Value,
    ) -> Event {
        let mut e = self.event(kind, sequence, payload);
        e.turn_id = Some(turn.into());
        e.created_at = Some(time.into());
        e
    }

    /// A chat of two turns, the second one failed, as an agent without ax writes it.
    fn chat_of_two_turns(&self) -> Vec<Event> {
        let mut started = self.event(EventType::SessionStarted, 0, json!({}));
        started.created_at = Some("2026-03-02T09:00:00Z".into());
        vec![
            started,
            self.turn_event(
                EventType::TurnStarted,
                1,
                "offline:turn-1",
                "2026-03-02T09:01:00Z",
                json!({"prompt": "Round the totals of the ledger to cents"}),
            ),
            self.turn_event(
                EventType::TurnCompleted,
                2,
                "offline:turn-1",
                "2026-03-02T09:20:00Z",
                json!({"outcome": "Totals are rounded half up.", "files": ["src/ledger.rs"]}),
            ),
            self.turn_event(
                EventType::TurnStarted,
                3,
                "offline:turn-2",
                "2026-03-02T09:30:00Z",
                json!({"prompt": "Add a test for the rounding"}),
            ),
            self.turn_event(
                EventType::TurnFailed,
                4,
                "offline:turn-2",
                "2026-03-02T09:45:00Z",
                json!({"error": "the test runner was not installed"}),
            ),
        ]
    }

    async fn import(&self, events: &[Event]) -> RunReport {
        for e in events {
            self.spool.publish(e).unwrap();
        }
        self.sync().await
    }
}

#[tokio::test]
async fn an_imported_chat_is_a_session_of_the_register_with_its_turns() {
    let f = fixture().await;
    let report = f.import(&f.chat_of_two_turns()).await;
    assert_eq!(report.accepted, 5, "{report:?}");

    let id = f.canonical("offline:chat-1").await;
    let session = ax_usage::get_session(&f.root, &id)
        .await
        .unwrap()
        .expect("the chat is in the session register");
    assert_eq!(session.source, "offline");
    // Written after the fact: the times are those of the events, not of the import.
    assert_eq!(session.origin, "recovered");
    assert_eq!(session.created_at_ms, ms("2026-03-02T09:00:00Z"));
    assert_eq!(session.last_activity_ms(), ms("2026-03-02T09:45:00Z"));
    assert_eq!(session.agent.as_deref(), Some("agent"));
    // The id the agent itself gave the chat.
    assert_eq!(session.external_chat_id.as_deref(), Some("offline:chat-1"));
    // Named as any chat is: by what was asked first.
    assert_eq!(
        session.title.as_deref(),
        Some("Round the totals of the ledger to cents")
    );
    assert_eq!(
        (session.turn_count, session.open_turns, session.failed_turns),
        (2, 0, 1)
    );

    let turns = ax_usage::session_turn_records(&f.root, &id).await.unwrap();
    assert_eq!(turns.len(), 2);
    let first = &turns[0];
    assert_eq!(first.turn_id, f.canonical("offline:turn-1").await);
    assert_eq!((first.seq, first.state.as_str()), (1, "finished"));
    assert_eq!(
        first.prompt_summary,
        "Round the totals of the ledger to cents"
    );
    assert_eq!(first.started_at_ms, ms("2026-03-02T09:01:00Z"));
    assert_eq!(first.ended_at_ms, Some(ms("2026-03-02T09:20:00Z")));
    assert_eq!(first.source, "offline");
    assert_eq!(first.agent_turn_id.as_deref(), Some("offline:turn-1"));
    let second = &turns[1];
    assert_eq!((second.seq, second.state.as_str()), (2, "failed"));
    assert_eq!(second.started_at_ms, ms("2026-03-02T09:30:00Z"));
    assert_eq!(second.ended_at_ms, Some(ms("2026-03-02T09:45:00Z")));

    // It is in the list a person or an agent asks for.
    let listed = ax_usage::list_sessions(
        &f.root,
        &ax_usage::SessionFilter {
            source: Some("offline".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(
        listed
            .iter()
            .map(|s| s.session_id.as_str())
            .collect::<Vec<_>>(),
        [id.as_str()]
    );
}

#[tokio::test]
async fn a_chat_imported_before_is_registered_with_the_times_of_its_events() {
    let f = fixture().await;
    f.import(&f.chat_of_two_turns()).await;
    let id = f.canonical("offline:chat-1").await;
    // As an earlier build left it: imported, and not in the register.
    assert!(ax_usage::remove_session_rows(&f.root, &id).await.unwrap());
    assert!(ax_usage::get_session(&f.root, &id).await.unwrap().is_none());

    let written = ax_usage::offline_sessions::register_imported(&f.root, f.db.pool())
        .await
        .unwrap();
    assert_eq!(written, 5);
    let session = ax_usage::get_session(&f.root, &id)
        .await
        .unwrap()
        .expect("registered by the catch-up");
    assert_eq!(session.source, "offline");
    assert_eq!(session.agent.as_deref(), Some("agent"));
    assert_eq!(session.external_chat_id.as_deref(), Some("offline:chat-1"));
    assert_eq!(session.created_at_ms, ms("2026-03-02T09:00:00Z"));
    assert_eq!(session.last_activity_ms(), ms("2026-03-02T09:45:00Z"));
    let turns = ax_usage::session_turn_records(&f.root, &id).await.unwrap();
    assert_eq!(
        turns
            .iter()
            .map(|t| (t.seq, t.state.as_str(), t.prompt_summary.as_str()))
            .collect::<Vec<_>>(),
        [
            (1, "finished", "Round the totals of the ledger to cents"),
            (2, "failed", "Add a test for the rounding"),
        ]
    );
    assert_eq!(turns[0].started_at_ms, ms("2026-03-02T09:01:00Z"));
    assert_eq!(turns[0].ended_at_ms, Some(ms("2026-03-02T09:20:00Z")));
    assert_eq!(turns[0].agent_turn_id.as_deref(), Some("offline:turn-1"));

    // Nothing is left to do, and doing it again changes nothing.
    assert_eq!(
        ax_usage::offline_sessions::register_imported(&f.root, f.db.pool())
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        ax_usage::session_turn_records(&f.root, &id)
            .await
            .unwrap()
            .len(),
        2
    );
}

#[tokio::test]
async fn a_chat_whose_event_files_are_gone_is_registered_with_the_times_of_the_import() {
    let f = fixture().await;
    let before = ms(&chrono::Utc::now().to_rfc3339()) - 1;
    f.import(&f.chat_of_two_turns()).await;
    let id = f.canonical("offline:chat-1").await;
    ax_usage::remove_session_rows(&f.root, &id).await.unwrap();
    let synced = f.spool.dir(ax_offline::SpoolDir::Synced);
    for entry in std::fs::read_dir(&synced).unwrap() {
        std::fs::remove_file(entry.unwrap().path()).unwrap();
    }

    let written = ax_usage::offline_sessions::register_imported(&f.root, f.db.pool())
        .await
        .unwrap();
    assert_eq!(written, 5);
    let session = ax_usage::get_session(&f.root, &id).await.unwrap().unwrap();
    // No event file says when it happened: the time ax imported it is what is known.
    assert!(session.created_at_ms >= before, "{}", session.created_at_ms);
    // Who it was is no longer known; which chat it was is, from the id map.
    assert_eq!(session.agent, None);
    assert_eq!(session.external_chat_id.as_deref(), Some("offline:chat-1"));
    let turns = ax_usage::session_turn_records(&f.root, &id).await.unwrap();
    assert_eq!(
        turns
            .iter()
            .map(|t| (t.state.as_str(), t.prompt_summary.as_str()))
            .collect::<Vec<_>>(),
        [
            ("finished", "Round the totals of the ledger to cents"),
            ("failed", "Add a test for the rounding"),
        ]
    );
}

#[tokio::test]
async fn the_next_import_registers_what_an_earlier_one_left_out() {
    let f = fixture().await;
    f.import(&f.chat_of_two_turns()).await;
    let id = f.canonical("offline:chat-1").await;
    ax_usage::remove_session_rows(&f.root, &id).await.unwrap();

    // A sync with nothing to import does not look again: the catch-up ran once.
    let idle = ax_usage::offline::sync(&f.root, f.db.pool(), "test", SyncBudget::FULL).await;
    assert_eq!(idle.outcome, SyncOutcome::Idle);
    assert!(ax_usage::get_session(&f.root, &id).await.unwrap().is_none());

    // A run that imports something does.
    let mut more = f.event(
        EventType::DecisionRecorded,
        5,
        json!({"body": "Amounts are stored in cents."}),
    );
    more.created_at = Some("2026-03-02T09:50:00Z".into());
    assert_eq!(f.import(&[more]).await.accepted, 1);
    let session = ax_usage::get_session(&f.root, &id)
        .await
        .unwrap()
        .expect("registered again");
    assert_eq!(session.turn_count, 2);
    assert_eq!(session.created_at_ms, ms("2026-03-02T09:00:00Z"));
}

#[tokio::test]
async fn a_chat_the_person_deleted_is_not_registered_again() {
    let f = fixture().await;
    f.import(&f.chat_of_two_turns()).await;
    let id = f.canonical("offline:chat-1").await;
    assert!(ax_usage::delete_session(&f.root, &id).await.unwrap());

    assert_eq!(
        ax_usage::offline_sessions::register_imported(&f.root, f.db.pool())
            .await
            .unwrap(),
        0
    );
    assert!(ax_usage::get_session(&f.root, &id).await.unwrap().is_none());
    // Nor by a later turn of the same chat.
    let late = f.turn_event(
        EventType::TurnStarted,
        5,
        "offline:turn-3",
        "2026-03-02T10:00:00Z",
        json!({"prompt": "Round the tax as well"}),
    );
    assert_eq!(f.import(&[late]).await.accepted, 1);
    assert!(ax_usage::get_session(&f.root, &id).await.unwrap().is_none());
}

#[tokio::test]
async fn a_turn_that_only_ended_is_registered_with_what_it_says() {
    let f = fixture().await;
    let done = f.turn_event(
        EventType::TurnCompleted,
        0,
        "offline:turn-1",
        "2026-03-02T11:15:00Z",
        json!({"prompt": "Export the ledger to CSV", "outcome": "The export writes one row per entry."}),
    );
    assert_eq!(f.import(&[done]).await.accepted, 1);

    let id = f.canonical("offline:chat-1").await;
    let session = ax_usage::get_session(&f.root, &id).await.unwrap().unwrap();
    assert_eq!(session.title.as_deref(), Some("Export the ledger to CSV"));
    let turns = ax_usage::session_turn_records(&f.root, &id).await.unwrap();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].state, "finished");
    assert_eq!(turns[0].prompt_summary, "Export the ledger to CSV");
    // When it began is not known: it is the time it ended.
    assert_eq!(turns[0].started_at_ms, ms("2026-03-02T11:15:00Z"));
    assert_eq!(turns[0].ended_at_ms, Some(ms("2026-03-02T11:15:00Z")));
}

#[tokio::test]
async fn an_offline_turn_of_a_registered_chat_joins_that_chat() {
    let f = fixture().await;
    // A chat a hook registered, that then lost ax for one turn.
    ax_usage::register_session(
        &f.root,
        ax_usage::RegisterSession {
            session_id: "chat-of-the-hook".into(),
            source: "hook".into(),
            agent: Some("claude".into()),
            title: Some("Ledger work".into()),
            at_ms: Some(ms("2026-03-02T08:00:00Z")),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let mut started = f.turn_event(
        EventType::TurnStarted,
        0,
        "offline:turn-9",
        "2026-03-02T12:00:00Z",
        json!({"prompt": "Round the tax as well"}),
    );
    started.session_id = Some("chat-of-the-hook".into());
    assert_eq!(f.import(&[started]).await.accepted, 1);

    let session = ax_usage::get_session(&f.root, "chat-of-the-hook")
        .await
        .unwrap()
        .unwrap();
    // What the chat was registered as stays.
    assert_eq!(
        (session.source.as_str(), session.origin.as_str()),
        ("hook", "registered")
    );
    assert_eq!(session.title.as_deref(), Some("Ledger work"));
    assert_eq!(session.external_chat_id, None);
    let turns = ax_usage::session_turn_records(&f.root, "chat-of-the-hook")
        .await
        .unwrap();
    assert_eq!(turns.len(), 1);
    assert_eq!(
        (turns[0].source.as_str(), turns[0].state.as_str()),
        ("offline", "open")
    );
    assert_eq!(turns[0].prompt_summary, "Round the tax as well");
}

#[tokio::test]
async fn a_chat_uploaded_to_this_ax_is_registered_as_it_is_imported() {
    let f = fixture().await;
    // What a remote client sends: the events as text, not files this ax can read.
    let batch: Vec<(String, String)> = f
        .chat_of_two_turns()
        .iter()
        .map(|e| (e.event_id.clone(), serde_json::to_string(e).unwrap()))
        .collect();
    let receipts = ax_usage::offline::import_submitted(&f.root, f.db.pool(), &batch)
        .await
        .unwrap();
    assert_eq!(receipts.len(), 5);

    let id = f.canonical("offline:chat-1").await;
    let session = ax_usage::get_session(&f.root, &id)
        .await
        .unwrap()
        .expect("the uploaded chat is in the session register");
    assert_eq!(session.source, "offline");
    assert_eq!(session.created_at_ms, ms("2026-03-02T09:00:00Z"));
    assert_eq!(
        (session.turn_count, session.open_turns, session.failed_turns),
        (2, 0, 1)
    );
}

#[tokio::test]
async fn the_turns_of_a_chat_imported_before_are_kept_for_a_new_chat() {
    let f = fixture().await;
    f.import(&f.chat_of_two_turns()).await;
    let session = f.canonical("offline:chat-1").await;
    // As a build that did not keep offline turns left it: nothing in the turns file.
    std::fs::remove_file(ax_memory::intel::intel_dir(&f.root).join("turns.jsonl")).unwrap();
    assert!(ax_memory::intel::all_turns(&f.root).is_empty());

    let kept = ax_usage::offline_sessions::keep_imported_turns(&f.root, f.db.pool())
        .await
        .unwrap();
    assert_eq!(kept, 2);
    let turns = ax_memory::intel::all_turns(&f.root);
    let first = turns
        .iter()
        .find(|t| t.request == "Round the totals of the ledger to cents")
        .expect("the finished turn is kept");
    assert_eq!(first.session_id, session);
    assert_eq!(first.outcome, "Totals are rounded half up.");
    assert_eq!(first.files, ["src/ledger.rs"]);
    // When it ended, as the event says; not when it was kept.
    assert_eq!(first.at_ms, ms("2026-03-02T09:20:00Z"));
    assert!(turns.iter().any(
        |t| t.request == "Add a test for the rounding" && t.at_ms == ms("2026-03-02T09:45:00Z")
    ));

    // A turn the file holds is not kept again.
    assert_eq!(
        ax_usage::offline_sessions::keep_imported_turns(&f.root, f.db.pool())
            .await
            .unwrap(),
        0
    );
    assert_eq!(ax_memory::intel::all_turns(&f.root).len(), 2);
}

#[tokio::test]
async fn a_chat_an_earlier_build_imported_part_of_keeps_the_order_of_its_turns() {
    let f = fixture().await;
    let events = f.chat_of_two_turns();
    // As an earlier build imported the start of the chat: into the project
    // database only. Nothing in the register, no turn kept.
    for e in &events[..4] {
        f.spool.publish(e).unwrap();
    }
    let mut earlier = ax_memory::offline::DbImporter::new(f.db.pool());
    ax_memory::offline::sync_offline_with(
        &f.root,
        f.db.pool(),
        "earlier-build",
        SyncBudget::FULL,
        &mut earlier,
    )
    .await
    .unwrap();
    let id = f.canonical("offline:chat-1").await;
    assert!(ax_usage::get_session(&f.root, &id).await.unwrap().is_none());
    assert!(ax_memory::intel::all_turns(&f.root).is_empty());

    // The build of now imports the rest: the end of the second turn.
    assert_eq!(f.import(&events[4..]).await.accepted, 1);

    let session = ax_usage::get_session(&f.root, &id)
        .await
        .unwrap()
        .expect("registered");
    // Named by what was asked first, not by the turn that came in last.
    assert_eq!(
        session.title.as_deref(),
        Some("Round the totals of the ledger to cents")
    );
    assert_eq!(session.created_at_ms, ms("2026-03-02T09:00:00Z"));
    let turns = ax_usage::session_turn_records(&f.root, &id).await.unwrap();
    assert_eq!(
        turns
            .iter()
            .map(|t| (t.seq, t.state.as_str(), t.prompt_summary.as_str()))
            .collect::<Vec<_>>(),
        [
            (1, "finished", "Round the totals of the ledger to cents"),
            // What was asked came in with the earlier build; the end came in now.
            (2, "failed", "Add a test for the rounding"),
        ]
    );
    assert_eq!(turns[1].started_at_ms, ms("2026-03-02T09:30:00Z"));
    assert_eq!(turns[1].ended_at_ms, Some(ms("2026-03-02T09:45:00Z")));

    // Both turns are kept for a new chat: the first from its event file, the
    // second as it was imported.
    let mut kept: Vec<(i64, String)> = ax_memory::intel::all_turns(&f.root)
        .into_iter()
        .map(|t| (t.at_ms, t.request))
        .collect();
    kept.sort();
    assert_eq!(
        kept,
        [
            (
                ms("2026-03-02T09:20:00Z"),
                "Round the totals of the ledger to cents".to_string()
            ),
            (
                ms("2026-03-02T09:45:00Z"),
                "Add a test for the rounding".to_string()
            ),
        ]
    );
}

#[tokio::test]
async fn the_end_of_a_turn_is_registered_with_what_its_start_asked() {
    let f = fixture().await;
    // The catch-up for earlier builds has run in this project.
    let idle = ax_usage::offline::sync(&f.root, f.db.pool(), "test", SyncBudget::FULL).await;
    assert_eq!(idle.outcome, SyncOutcome::Idle);
    // The start of a turn that came in without reaching the register.
    let events = f.chat_of_two_turns();
    for e in &events[..2] {
        f.spool.publish(e).unwrap();
    }
    let mut unregistered = ax_memory::offline::DbImporter::new(f.db.pool());
    ax_memory::offline::sync_offline_with(
        &f.root,
        f.db.pool(),
        "store-was-locked",
        SyncBudget::FULL,
        &mut unregistered,
    )
    .await
    .unwrap();
    let id = f.canonical("offline:chat-1").await;
    assert!(ax_usage::get_session(&f.root, &id).await.unwrap().is_none());

    // Its end says how it ended, not what was asked.
    assert_eq!(f.import(&events[2..3]).await.accepted, 1);
    let session = ax_usage::get_session(&f.root, &id).await.unwrap().unwrap();
    assert_eq!(
        session.title.as_deref(),
        Some("Round the totals of the ledger to cents")
    );
    let turns = ax_usage::session_turn_records(&f.root, &id).await.unwrap();
    assert_eq!(turns.len(), 1);
    assert_eq!(
        (turns[0].state.as_str(), turns[0].prompt_summary.as_str()),
        ("finished", "Round the totals of the ledger to cents")
    );
}

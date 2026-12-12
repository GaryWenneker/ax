//! SPEC-11 slice 11-D: the runs page reads (U6, scenario 10) and the audit
//! additions (U7, scenario 11). Server-side filters on state, trigger, agent,
//! vendor, date range and text with a cursor page; the detail fields of a
//! run; `logs(after_seq, limit)`; a person's run start, a requeue and every
//! budget refusal written to the audit trail.

use ax_orchestrator::exec::{self, Enforced, ExecOptions, ShellRuntime};
use ax_orchestrator::runs::{self, NewRun, PeriodLimits, RunFilter, RunState};
use ax_orchestrator::settings::MachineSettings;
use ax_orchestrator::{AgentDefinition, ModuleStatus, Registry, Scope};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::time::Duration;

struct Fixture {
    dir: tempfile::TempDir,
    pool: SqlitePool,
    registry: Registry,
    machine: MachineSettings,
}

async fn fixture(agent: serde_json::Value) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let open = |name: &str| {
        SqlitePoolOptions::new().connect_with(
            SqliteConnectOptions::new()
                .filename(dir.path().join(name))
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal),
        )
    };
    let global = open("global.db").await.unwrap();
    let pool = open("ax.db").await.unwrap();
    let module = ModuleStatus::on();
    let machine = module.machine.clone();
    let registry = Registry::new(global, Some(pool.clone()))
        .with_module(std::sync::Arc::new(module))
        .with_runtime("mock");
    let definition: AgentDefinition = serde_json::from_value(agent).unwrap();
    let id = definition.id.clone();
    registry
        .create(Scope::Project, definition, "tester")
        .await
        .unwrap();
    registry.set_enabled(&id, true).await.unwrap();
    ax_orchestrator::ensure_schema(&pool).await.unwrap();
    Fixture {
        dir,
        pool,
        registry,
        machine,
    }
}

fn agent(extra: serde_json::Value) -> serde_json::Value {
    let mut agent = json!({ "id": "worker", "name": "Worker", "vendor": "mock",
        "permissions": { "filesystem": "write", "network": "any", "gitCommit": true,
                         "gitPush": true, "deploy": true },
        "grants": { "git": "unenforced-accepted", "deploy": "unenforced-accepted" } });
    for (key, value) in extra.as_object().unwrap() {
        agent[key] = value.clone();
    }
    agent
}

fn manual(actor: &str) -> NewRun {
    NewRun {
        agent_id: "worker".into(),
        prompt: "do it".into(),
        trigger_kind: "manual".into(),
        trigger_ref: Some(actor.into()),
        ..NewRun::default()
    }
}

/// One stored run, as an older run or another process left it.
struct Stored<'a> {
    id: &'a str,
    agent: &'a str,
    state: &'a str,
    trigger: &'a str,
    vendor: &'a str,
    created_at: i64,
    error: Option<&'a str>,
}

impl Default for Stored<'_> {
    fn default() -> Self {
        Stored {
            id: "",
            agent: "worker",
            state: "completed",
            trigger: "manual",
            vendor: "mock",
            created_at: 0,
            error: None,
        }
    }
}

async fn store(pool: &SqlitePool, run: Stored<'_>) {
    sqlx::query(
        "INSERT INTO orch_runs (id, agent_id, agent_version, vendor, model, state, trigger_kind,
                                trigger_ref, error, created_at)
         VALUES (?1, ?2, 3, ?3, 'model-x', ?4, ?5, 'ref-1', ?6, ?7)",
    )
    .bind(run.id)
    .bind(run.agent)
    .bind(run.vendor)
    .bind(run.state)
    .bind(run.trigger)
    .bind(run.error)
    .bind(run.created_at)
    .execute(pool)
    .await
    .unwrap();
}

async fn event(pool: &SqlitePool, run: &str, seq: i64, to: &str, message: &str) {
    sqlx::query(
        "INSERT INTO orch_run_events (run_id, seq, at, from_state, to_state, message)
         VALUES (?1, ?2, ?2, NULL, ?3, ?4)",
    )
    .bind(run)
    .bind(seq)
    .bind(to)
    .bind(message)
    .execute(pool)
    .await
    .unwrap();
}

const DAY: i64 = 24 * 60 * 60 * 1000;

fn ids(page: &runs::RunPage) -> Vec<String> {
    page.runs.iter().map(|run| run.id.clone()).collect()
}

/// Scenario 10 (Q11-13): a server filter by state and date finds a run
/// outside the newest 100, which a client filter over the newest 100 never
/// could.
#[tokio::test]
async fn a_state_and_date_filter_finds_a_run_outside_the_newest_hundred() {
    let f = fixture(agent(json!({}))).await;
    let now = runs::now_ms();
    for n in 0..120 {
        store(
            &f.pool,
            Stored {
                id: &format!("new-{n:03}"),
                created_at: now - n,
                ..Stored::default()
            },
        )
        .await;
    }
    store(
        &f.pool,
        Stored {
            id: "old-failed",
            state: "failed",
            created_at: now - 40 * DAY,
            error: Some("the runtime exited with 1"),
            ..Stored::default()
        },
    )
    .await;
    let newest = runs::list_runs_page(&f.pool, &RunFilter::default(), 100)
        .await
        .unwrap();
    assert_eq!(newest.runs.len(), 100);
    assert!(!ids(&newest).contains(&"old-failed".to_string()));
    assert!(newest.next_cursor.is_some(), "more runs are stored");
    let filter = RunFilter {
        state: Some("failed".into()),
        from: Some(now - 41 * DAY),
        to: Some(now - 39 * DAY),
        ..RunFilter::default()
    };
    let found = runs::list_runs_page(&f.pool, &filter, 100).await.unwrap();
    assert_eq!(ids(&found), ["old-failed"]);
    assert_eq!(found.next_cursor, None);
    // The date range alone; its end is exclusive.
    let range = RunFilter {
        from: Some(now - 41 * DAY),
        to: Some(now - 40 * DAY),
        ..RunFilter::default()
    };
    assert!(runs::list_runs_page(&f.pool, &range, 100)
        .await
        .unwrap()
        .runs
        .is_empty());
}

/// Each filter keeps only the runs it names; the text is found in the id, the
/// agent and the reason, whatever its case; an unknown state is refused, not
/// read as no filter.
#[tokio::test]
async fn each_filter_keeps_only_the_runs_it_names() {
    let f = fixture(agent(json!({}))).await;
    for (id, agent, state, trigger, vendor, error) in [
        ("r-1", "writer", "completed", "manual", "claude", None),
        (
            "r-2",
            "writer",
            "failed",
            "schedule",
            "claude",
            Some("Disk FULL"),
        ),
        ("r-3", "reviewer", "failed", "event", "codex", None),
        ("r-4", "reviewer", "queued", "replay", "claude", None),
    ] {
        store(
            &f.pool,
            Stored {
                id,
                agent,
                state,
                trigger,
                vendor,
                error,
                created_at: 1_000,
            },
        )
        .await;
    }
    let found = |filter: RunFilter| {
        let pool = f.pool.clone();
        async move {
            let mut ids = ids(&runs::list_runs_page(&pool, &filter, 50).await.unwrap());
            ids.sort();
            ids
        }
    };
    let by = |set: fn(&mut RunFilter)| {
        let mut filter = RunFilter::default();
        set(&mut filter);
        filter
    };
    assert_eq!(
        found(by(|f| f.state = Some("failed".into()))).await,
        ["r-2", "r-3"]
    );
    assert_eq!(
        found(by(|f| f.trigger = Some("replay".into()))).await,
        ["r-4"]
    );
    assert_eq!(
        found(by(|f| f.vendor = Some("codex".into()))).await,
        ["r-3"]
    );
    assert_eq!(
        found(by(|f| f.agent = Some("writer".into()))).await,
        ["r-1", "r-2"]
    );
    assert_eq!(
        found(by(|f| f.text = Some("disk full".into()))).await,
        ["r-2"]
    );
    assert_eq!(
        found(by(|f| f.text = Some("VIEW".into()))).await,
        ["r-3", "r-4"]
    );
    assert_eq!(found(by(|f| f.text = Some("r-1".into()))).await, ["r-1"]);
    // Wildcards are text, not patterns.
    assert!(found(by(|f| f.text = Some("%".into()))).await.is_empty());
    assert_eq!(
        found(by(|f| {
            f.state = Some("failed".into());
            f.agent = Some("reviewer".into());
        }))
        .await,
        ["r-3"]
    );
    let refused = runs::list_runs_page(
        &f.pool,
        &RunFilter {
            state: Some("sleeping".into()),
            ..RunFilter::default()
        },
        50,
    )
    .await
    .unwrap_err();
    assert!(refused.to_string().contains("sleeping"), "{refused}");
}

/// The cursor pages through every run once, newest first, also across runs
/// created in the same millisecond; the last page has no cursor; a cursor
/// that was not given by a page is refused.
#[tokio::test]
async fn the_cursor_pages_through_every_run_once_in_order() {
    let f = fixture(agent(json!({}))).await;
    for n in 0..25 {
        store(
            &f.pool,
            Stored {
                id: &format!("c-{n:02}"),
                // Groups of three share a millisecond.
                created_at: 10_000 - (n / 3),
                state: if n % 2 == 0 { "completed" } else { "failed" },
                ..Stored::default()
            },
        )
        .await;
    }
    let all: Vec<String> = runs::list_runs(&f.pool, None, None, 500)
        .await
        .unwrap()
        .into_iter()
        .map(|run| run.id)
        .collect();
    let mut paged = Vec::new();
    let mut filter = RunFilter::default();
    let mut pages = 0;
    loop {
        let page = runs::list_runs_page(&f.pool, &filter, 10).await.unwrap();
        pages += 1;
        assert!(page.runs.len() <= 10);
        paged.extend(ids(&page));
        match page.next_cursor {
            Some(cursor) => filter.cursor = Some(cursor),
            None => break,
        }
    }
    assert_eq!(pages, 3);
    assert_eq!(paged, all);
    // With a filter, the cursor keeps it.
    let mut filter = RunFilter {
        state: Some("failed".into()),
        ..RunFilter::default()
    };
    let mut failed: Vec<String> = Vec::new();
    loop {
        let page = runs::list_runs_page(&f.pool, &filter, 5).await.unwrap();
        assert!(page.runs.iter().all(|run| run.state == RunState::Failed));
        failed.extend(ids(&page));
        match page.next_cursor {
            Some(cursor) => filter.cursor = Some(cursor),
            None => break,
        }
    }
    let expected: Vec<String> = all
        .iter()
        .filter(|id| id[2..].parse::<i64>().unwrap() % 2 == 1)
        .cloned()
        .collect();
    assert_eq!(failed, expected);
    for bad in ["", "abc", "12", "x:y"] {
        let refused = runs::list_runs_page(
            &f.pool,
            &RunFilter {
                cursor: Some(bad.into()),
                ..RunFilter::default()
            },
            5,
        )
        .await
        .unwrap_err();
        assert!(refused.to_string().contains("cursor"), "{bad}: {refused}");
    }
}

/// U6: the detail names what keeps a run from going on, from its own state
/// changes, and its snapshot; a run that ran normally has no blocking reason.
#[tokio::test]
async fn the_detail_names_the_blocking_reason_and_the_snapshot() {
    let f = fixture(agent(json!({}))).await;
    for (id, state) in [
        ("blocked", "cancelled"),
        ("waiting", "waiting_for_approval"),
        ("over", "budget_exceeded"),
        ("done", "completed"),
    ] {
        store(
            &f.pool,
            Stored {
                id,
                state,
                created_at: 5,
                ..Stored::default()
            },
        )
        .await;
        event(&f.pool, id, 1, "pending", "trigger: manual").await;
    }
    event(
        &f.pool,
        "blocked",
        2,
        "cancelled",
        "blocked: the runtime cannot enforce network",
    )
    .await;
    event(
        &f.pool,
        "waiting",
        2,
        "waiting_for_approval",
        "the agent requires approval",
    )
    .await;
    event(
        &f.pool,
        "over",
        2,
        "budget_exceeded",
        "project limit: day cost $5 used + $2 reserve passes $6",
    )
    .await;
    event(&f.pool, "done", 2, "completed", "completed").await;
    sqlx::query("UPDATE orch_runs SET snapshot_hash = 'hash-1' WHERE id = 'done'")
        .execute(&f.pool)
        .await
        .unwrap();
    let detail = |id: &'static str| {
        let pool = f.pool.clone();
        async move { runs::run_detail(&pool, id).await.unwrap() }
    };
    assert_eq!(
        detail("blocked").await.blocking_reason.as_deref(),
        Some("blocked: the runtime cannot enforce network")
    );
    assert_eq!(
        detail("waiting").await.blocking_reason.as_deref(),
        Some("the agent requires approval")
    );
    assert!(detail("over")
        .await
        .blocking_reason
        .unwrap()
        .contains("passes $6"));
    let done = detail("done").await;
    assert_eq!(done.blocking_reason, None);
    let snapshot = done.snapshot.expect("a snapshot");
    assert_eq!(snapshot.hash, "hash-1");
    assert_eq!(done.run.agent_version, Some(3));
    assert_eq!(done.run.model.as_deref(), Some("model-x"));
    assert_eq!(done.run.trigger_ref.as_deref(), Some("ref-1"));
    assert_eq!(done.events.len(), 2);
    assert!(detail("blocked").await.snapshot.is_none());
    let json = serde_json::to_value(detail("blocked").await).unwrap();
    assert!(json.get("blockingReason").is_some(), "{json}");
    assert!(runs::run_detail(&f.pool, "missing").await.is_err());
}

/// AOO-11-19: `logs(after_seq, limit)` returns at most `limit` lines after
/// the sequence number and says whether more follow.
#[tokio::test]
async fn logs_after_a_sequence_number_are_paged_by_a_limit() {
    let f = fixture(agent(json!({}))).await;
    store(
        &f.pool,
        Stored {
            id: "talky",
            created_at: 5,
            ..Stored::default()
        },
    )
    .await;
    for seq in 1..=7 {
        sqlx::query(
            "INSERT INTO orch_run_logs (run_id, seq, at, stream, text) VALUES ('talky', ?1, ?1, 'stdout', ?2)",
        )
        .bind(seq)
        .bind(format!("line {seq}"))
        .execute(&f.pool)
        .await
        .unwrap();
    }
    let page = runs::logs_page(&f.pool, "talky", 0, 3).await.unwrap();
    assert_eq!(
        page.lines.iter().map(|line| line.seq).collect::<Vec<_>>(),
        [1, 2, 3]
    );
    assert!(page.more);
    let page = runs::logs_page(&f.pool, "talky", 3, 3).await.unwrap();
    assert_eq!(
        page.lines.iter().map(|line| line.seq).collect::<Vec<_>>(),
        [4, 5, 6]
    );
    assert!(page.more);
    let page = runs::logs_page(&f.pool, "talky", 6, 3).await.unwrap();
    assert_eq!(
        page.lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>(),
        ["line 7"]
    );
    assert!(!page.more);
    assert!(runs::logs_page(&f.pool, "talky", 7, 3)
        .await
        .unwrap()
        .lines
        .is_empty());
    assert!(runs::logs_page(&f.pool, "talky", 0, 0).await.is_err());
}

fn options(f: &Fixture) -> ExecOptions {
    ExecOptions {
        poll: Duration::from_millis(50),
        ..ExecOptions::local(f.dir.path(), true)
    }
}

async fn work(f: &Fixture, script: &str) -> runs::Run {
    let runtime = ShellRuntime {
        vendor: "mock".into(),
        script: script.into(),
        enforced: Enforced::all(),
    };
    exec::work_once(&f.registry, &options(f), Some(&runtime))
        .await
        .unwrap()
        .expect("a queued run")
}

async fn set(f: &Fixture, limits: serde_json::Value) {
    let limits: PeriodLimits = serde_json::from_value(limits).unwrap();
    runs::set_period_limits(&f.pool, limits, "tester")
        .await
        .unwrap();
}

async fn trail(f: &Fixture, subject: &str) -> Vec<(String, String, String)> {
    runs::audit_trail(&f.pool, 200)
        .await
        .unwrap()
        .into_iter()
        .rev()
        .filter(|entry| entry.subject == subject)
        .map(|entry| (entry.actor, entry.action, entry.detail))
        .collect()
}

fn actions(trail: &[(String, String, String)]) -> Vec<&str> {
    trail.iter().map(|(_, action, _)| action.as_str()).collect()
}

/// U7, scenario 11: a person's run start is an audit row with that person as
/// the actor; a run another trigger starts is not.
#[tokio::test]
async fn a_persons_run_start_is_audited_and_a_scheduled_start_is_not() {
    let f = fixture(agent(json!({}))).await;
    let run = runs::create_run(&f.registry, manual("ann")).await.unwrap();
    assert_eq!(run.state, RunState::Queued);
    let rows = trail(&f, &run.id).await;
    assert_eq!(
        rows,
        [(
            "ann".to_string(),
            "run.start".to_string(),
            "queued".to_string()
        )]
    );
    let scheduled = runs::create_run(
        &f.registry,
        NewRun {
            trigger_kind: "schedule".into(),
            trigger_ref: Some("nightly".into()),
            ..manual("nobody")
        },
    )
    .await
    .unwrap();
    assert!(trail(&f, &scheduled.id).await.is_empty());
    // A schedule a person fires is manual too: `schedule.trigger` audits it.
    let fired = runs::create_run(
        &f.registry,
        NewRun {
            schedule_id: Some("nightly".into()),
            trigger_ref: Some("nightly@5".into()),
            ..manual("nobody")
        },
    )
    .await
    .unwrap();
    assert!(trail(&f, &fired.id).await.is_empty());
}

/// U7: every budget refusal is an audit row `run.budget_refused` with its
/// reason: a start over a limit (by the person who started it, or by the
/// system for another trigger), a person's retry and an approval over it.
#[tokio::test]
async fn every_budget_refusal_is_audited_with_its_reason() {
    let f = fixture(agent(json!({ "budget": { "maxCostUsd": 4 } }))).await;
    set(&f, json!({ "maxCostPerDayUsd": 6 })).await;
    let first = runs::create_run(&f.registry, manual("ann")).await.unwrap();
    assert_eq!(first.state, RunState::Queued);
    let over = runs::create_run(&f.registry, manual("ann")).await.unwrap();
    assert_eq!(over.state, RunState::BudgetExceeded);
    let rows = trail(&f, &over.id).await;
    assert_eq!(
        actions(&rows),
        ["run.start", "run.budget_refused"],
        "{rows:?}"
    );
    assert_eq!(rows[1].0, "ann");
    assert_eq!(rows[0].2, "budget_exceeded");
    assert!(rows[1].2.contains("passes $6.00"), "{rows:?}");
    let scheduled = runs::create_run(
        &f.registry,
        NewRun {
            trigger_kind: "schedule".into(),
            ..manual("ann")
        },
    )
    .await
    .unwrap();
    assert_eq!(scheduled.state, RunState::BudgetExceeded);
    let rows = trail(&f, &scheduled.id).await;
    assert_eq!(actions(&rows), ["run.budget_refused"], "{rows:?}");
    assert_eq!(rows[0].0, "system");

    // A person's retry over the limit.
    let f = fixture(agent(json!({ "budget": { "maxCostUsd": 4 } }))).await;
    set(&f, json!({ "maxCostPerDayUsd": 7 })).await;
    let run = runs::create_run(&f.registry, manual("ann")).await.unwrap();
    assert_eq!(
        work(&f, "cat > /dev/null; exit 1").await.state,
        RunState::Failed
    );
    let retried = runs::retry_run(&f.registry, &run.id, "bob").await.unwrap();
    assert_eq!(retried.state, RunState::BudgetExceeded);
    let rows = trail(&f, &run.id).await;
    assert!(
        rows.iter().any(|(actor, action, detail)| actor == "bob"
            && action == "run.budget_refused"
            && detail.contains("passes $7.00")),
        "{rows:?}"
    );

    // An approval over the limit.
    let f = fixture(agent(json!({
        "budget": { "maxCostUsd": 4 },
        "executionPolicy": { "requiresApproval": true }
    })))
    .await;
    set(&f, json!({ "maxCostPerDayUsd": 6 })).await;
    let a = runs::create_run(&f.registry, manual("ann")).await.unwrap();
    let b = runs::create_run(&f.registry, manual("ann")).await.unwrap();
    runs::approve(&f.pool, &a.id, "carol", &f.machine)
        .await
        .unwrap();
    let refused = runs::approve(&f.pool, &b.id, "carol", &f.machine)
        .await
        .unwrap();
    assert_eq!(refused.state, RunState::BudgetExceeded);
    let rows = trail(&f, &b.id).await;
    assert!(
        rows.iter()
            .any(|(actor, action, _)| actor == "carol" && action == "run.budget_refused"),
        "{rows:?}"
    );
}

/// U7: the automatic requeue after a failed attempt is an audit row by the
/// system, and an automatic retry the budget refuses is a budget refusal.
#[tokio::test]
async fn an_automatic_requeue_and_its_budget_refusal_are_audited() {
    let f = fixture(agent(json!({
        "budget": { "maxCostUsd": 2 },
        "executionPolicy": { "maxRetries": 3 }
    })))
    .await;
    set(&f, json!({ "maxCostPerDayUsd": 5 })).await;
    let run = runs::create_run(&f.registry, manual("ann")).await.unwrap();
    let done = work(&f, "cat > /dev/null; exit 1").await;
    assert_eq!(done.state, RunState::Queued, "{done:?}");
    let rows = trail(&f, &run.id).await;
    assert!(
        rows.iter()
            .any(|(actor, action, _)| actor == "system" && action == "run.requeue"),
        "{rows:?}"
    );
    // The second attempt fails too (its backoff skipped); a third would
    // pass $5.
    sqlx::query("UPDATE orch_runs SET not_before = 0 WHERE id = ?1")
        .bind(&run.id)
        .execute(&f.pool)
        .await
        .unwrap();
    let done = work(&f, "cat > /dev/null; exit 1").await;
    assert_eq!(done.state, RunState::BudgetExceeded, "{done:?}");
    let rows = trail(&f, &run.id).await;
    assert_eq!(
        rows.iter()
            .filter(|(_, action, _)| action == "run.requeue")
            .count(),
        1,
        "{rows:?}"
    );
    assert!(
        rows.iter().any(|(actor, action, detail)| actor == "system"
            && action == "run.budget_refused"
            && detail.contains("passes $5.00")),
        "{rows:?}"
    );
}

/// U1, U7: an approval the budget refuses outright (a money limit is set and
/// nothing bounds the run's cost) leaves the run waiting and is an audit row
/// `run.approve_refused` by the person, with the reason that names what to
/// set. No ledger row is reserved and no other row is written for it.
#[tokio::test]
async fn a_refused_approval_is_audited_as_approve_refused() {
    let f = fixture(agent(json!({
        "executionPolicy": { "requiresApproval": true }
    })))
    .await;
    set(&f, json!({ "maxCostPerDayUsd": 6 })).await;
    let run = runs::create_run(&f.registry, manual("ann")).await.unwrap();
    assert_eq!(run.state, RunState::WaitingForApproval, "{run:?}");
    let error = runs::approve(&f.pool, &run.id, "carol", &f.machine)
        .await
        .expect_err("nothing bounds the run's cost under a money limit");
    assert!(
        matches!(error, ax_orchestrator::Error::Refused(_)),
        "{error:?}"
    );
    let stored = runs::get_run(&f.pool, &run.id).await.unwrap();
    assert_eq!(stored.state, RunState::WaitingForApproval);
    let rows = trail(&f, &run.id).await;
    let refused: Vec<_> = rows
        .iter()
        .filter(|(_, action, _)| action == "run.approve_refused")
        .collect();
    assert_eq!(refused.len(), 1, "{rows:?}");
    let (actor, _, detail) = refused[0];
    assert_eq!(actor, "carol");
    assert!(
        detail.starts_with(&format!("approval of run {} refused: ", run.id)),
        "{detail}"
    );
    // The audit row holds the refusal the person was given.
    assert_eq!(detail, &error.to_string());
    assert!(
        detail.contains("maxCostUsd") || detail.contains("perRunDefaultUsd"),
        "{detail}"
    );
    assert!(
        !actions(&rows).contains(&"run.approve") && !actions(&rows).contains(&"run.budget_refused"),
        "{rows:?}"
    );
    let reserved: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM orch_budget_ledger WHERE run_id = ?1")
            .bind(&run.id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(reserved, 0);
}

/// Virtual lists (Gary 2026-12-12): a window at any offset, with the total of every run that
/// matches, so ax-admin draws one scrollbar over all runs and reads only the window in view.
#[tokio::test]
async fn an_offset_reads_any_window_and_counts_every_matching_run() {
    let f = fixture(agent(json!({}))).await;
    let now = runs::now_ms();
    for n in 0..250 {
        store(
            &f.pool,
            Stored {
                id: &format!("run-{n:03}"),
                state: if n % 5 == 0 { "failed" } else { "completed" },
                created_at: now - n * 1_000,
                ..Stored::default()
            },
        )
        .await;
    }
    // Without an offset nothing is counted: the page stays as cheap as before.
    let first = runs::list_runs_page(&f.pool, &RunFilter::default(), 100)
        .await
        .unwrap();
    assert_eq!(first.total, None);
    let window = |offset: i64, state: Option<&str>| RunFilter {
        offset: Some(offset),
        state: state.map(str::to_string),
        ..RunFilter::default()
    };
    let head = runs::list_runs_page(&f.pool, &window(0, None), 100)
        .await
        .unwrap();
    assert_eq!(head.total, Some(250));
    assert_eq!(ids(&head), ids(&first));
    // The last window: the 50 oldest runs, newest first.
    let last = runs::list_runs_page(&f.pool, &window(200, None), 100)
        .await
        .unwrap();
    assert_eq!(last.total, Some(250));
    assert_eq!(last.runs.len(), 50);
    assert_eq!(last.runs.first().unwrap().id, "run-200");
    assert_eq!(last.runs.last().unwrap().id, "run-249");
    // A filter counts only what it keeps, in the window and in the total.
    let failed = runs::list_runs_page(&f.pool, &window(40, Some("failed")), 100)
        .await
        .unwrap();
    assert_eq!(failed.total, Some(50));
    assert_eq!(failed.runs.len(), 10);
    assert!(failed.runs.iter().all(|run| run.state == RunState::Failed));
    assert_eq!(
        runs::count_runs(&f.pool, &window(0, Some("failed")))
            .await
            .unwrap(),
        50
    );
}

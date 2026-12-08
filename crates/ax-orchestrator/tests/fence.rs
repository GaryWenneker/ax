//! SPEC-05 slice 05-B: fenced worker writes, cancel wins, stranded runs,
//! `not_before`, the `paused` state and logs in batches (scenarios 2–6, 11, 14).

use ax_orchestrator::exec::{self, Enforced, ExecOptions, ShellRuntime};
use ax_orchestrator::runs::{self, Fence, NewRun, Outcome, RunState};
use ax_orchestrator::{AgentDefinition, Error, Registry, Scope};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use std::time::Duration;

struct Fixture {
    dir: tempfile::TempDir,
    pool: sqlx::SqlitePool,
    registry: Registry,
}

async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let open = |name: &str| {
        SqlitePoolOptions::new().connect_with(
            SqliteConnectOptions::new()
                .filename(dir.path().join(name))
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal),
        )
    };
    let pool = open("ax.db").await.unwrap();
    let registry = Registry::new(open("global.db").await.unwrap(), Some(pool.clone()))
        .with_module(std::sync::Arc::new(ax_orchestrator::ModuleStatus::on()))
        .with_runtime("mock");
    let definition: AgentDefinition = serde_json::from_value(json!({
        "id": "worker", "name": "worker", "vendor": "mock",
        "permissions": { "filesystem": "write", "network": "any" } }))
    .unwrap();
    registry
        .create(Scope::Project, definition, "gary")
        .await
        .unwrap();
    registry.set_enabled("worker", true).await.unwrap();
    Fixture {
        dir,
        pool,
        registry,
    }
}

async fn queue(f: &Fixture) -> runs::Run {
    runs::create_run(
        &f.registry,
        NewRun {
            agent_id: "worker".into(),
            prompt: "task".into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await
    .unwrap()
}

async fn log_count(f: &Fixture, id: &str) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM orch_run_logs WHERE run_id = ?")
        .bind(id)
        .fetch_one(&f.pool)
        .await
        .unwrap()
}

/// Scenario 2: a worker whose claim was replaced writes nothing.
#[tokio::test]
async fn a_stale_worker_writes_nothing() {
    let f = fixture().await;
    let run = queue(&f).await;
    let first = runs::claim(&f.pool, &run.id, "worker-a", 1).await.unwrap();
    let stale = Fence::of(&first).unwrap();
    tokio::time::sleep(Duration::from_millis(20)).await;
    // The lease ran out: recovery takes the run, a person queues it again,
    // and worker B claims it with a higher token.
    assert_eq!(runs::recover_expired(&f.pool).await.unwrap().len(), 1);
    runs::retry(&f.pool, &run.id, "again", 0, &Default::default())
        .await
        .unwrap();
    let second = runs::claim(&f.pool, &run.id, "worker-b", 60_000)
        .await
        .unwrap();
    assert!(second.fencing > stale.token);
    let before = runs::get_run(&f.pool, &run.id).await.unwrap();

    let refused = |result: Result<(), Error>, what: &str| {
        assert!(
            matches!(result, Err(Error::StaleWorker(_))),
            "{what}: {result:?}"
        )
    };
    refused(
        runs::transition_fenced(&f.pool, &stale, RunState::Running, "started")
            .await
            .map(|_| ()),
        "transition",
    );
    refused(
        runs::store_snapshot(&f.pool, &stale, &serde_json::json!({}), "/tmp")
            .await
            .map(|_| ()),
        "snapshot",
    );
    refused(
        runs::append_logs(&f.pool, &stale, &[("stdout".into(), "line".into())]).await,
        "log",
    );
    refused(
        runs::finish(
            &f.pool,
            &stale,
            Outcome {
                state: RunState::Completed,
                message: "completed".into(),
                exit_code: Some(0),
                output: Some("stale output".into()),
                cost_usd: None,
                turns: None,
                vendor_session: None,
            },
        )
        .await
        .map(|_| ()),
        "finish",
    );
    refused(
        runs::retry_fenced(&f.pool, &stale, "stale retry", 0, &Default::default())
            .await
            .map(|_| ()),
        "retry",
    );
    refused(
        runs::record_group(&f.pool, &stale, 4242).await,
        "process group",
    );
    let after = runs::get_run(&f.pool, &run.id).await.unwrap();
    assert_eq!(before, after, "the row changed");
    assert_eq!(log_count(&f, &run.id).await, 0);
    let group: Option<String> = sqlx::query_scalar("SELECT value FROM orch_flags WHERE key = ?")
        .bind(format!("pgroup:{}", run.id))
        .fetch_optional(&f.pool)
        .await
        .unwrap();
    assert_eq!(group, None);
    // Worker B's own writes go through.
    let current = Fence::of(&second).unwrap();
    runs::transition_fenced(&f.pool, &current, RunState::Running, "started")
        .await
        .unwrap();
    runs::append_logs(&f.pool, &current, &[("stdout".into(), "fresh".into())])
        .await
        .unwrap();
}

/// A person who takes a run away from its worker raises the token, so the
/// worker cannot write to the ended run.
#[tokio::test]
async fn a_person_who_ends_a_claimed_run_fences_its_worker_out() {
    let f = fixture().await;
    let run = queue(&f).await;
    let claimed = runs::claim(&f.pool, &run.id, "worker-a", 60_000)
        .await
        .unwrap();
    let fence = Fence::of(&claimed).unwrap();
    runs::cancel(&f.pool, &run.id, "gary").await.unwrap();
    let result = runs::store_snapshot(&f.pool, &fence, &serde_json::json!({}), "/tmp").await;
    assert!(matches!(result, Err(Error::StaleWorker(_))), "{result:?}");
}

/// Scenario 3: a failure between the statements leaves no half-done run.
#[tokio::test]
async fn a_failure_inside_create_retry_or_recovery_leaves_nothing_half_done() {
    let f = fixture().await;
    // create_run: the second statement (the move out of `pending`) fails.
    queue(&f).await;
    sqlx::query(
        "CREATE TRIGGER fail_queue BEFORE INSERT ON orch_run_events
         WHEN NEW.to_state = 'queued' BEGIN SELECT RAISE(ABORT, 'injected'); END",
    )
    .execute(&f.pool)
    .await
    .unwrap();
    let failed = runs::create_run(
        &f.registry,
        NewRun {
            agent_id: "worker".into(),
            prompt: "second".into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await;
    assert!(failed.is_err());
    let pending: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM orch_runs WHERE state IN ('pending', 'retrying')")
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(pending, 0);
    let runs_made: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM orch_runs")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(runs_made, 1);
    sqlx::query("DROP TRIGGER fail_queue")
        .execute(&f.pool)
        .await
        .unwrap();

    // retry: the second event (retrying -> queued) fails.
    let run = queue(&f).await;
    let claimed = runs::claim(&f.pool, &run.id, "w", 60_000).await.unwrap();
    let fence = Fence::of(&claimed).unwrap();
    runs::transition_fenced(&f.pool, &fence, RunState::Failed, "broke")
        .await
        .unwrap();
    sqlx::query(
        "CREATE TRIGGER fail_retry BEFORE INSERT ON orch_run_events
         WHEN NEW.to_state = 'queued' BEGIN SELECT RAISE(ABORT, 'injected'); END",
    )
    .execute(&f.pool)
    .await
    .unwrap();
    assert!(
        runs::retry(&f.pool, &run.id, "again", 0, &Default::default())
            .await
            .is_err()
    );
    assert_eq!(
        runs::get_run(&f.pool, &run.id).await.unwrap().state,
        RunState::Failed
    );
    sqlx::query("DROP TRIGGER fail_retry")
        .execute(&f.pool)
        .await
        .unwrap();

    // recover_expired: its event fails; the run keeps its state and lease.
    let run = queue(&f).await;
    runs::claim(&f.pool, &run.id, "w", 1).await.unwrap();
    tokio::time::sleep(Duration::from_millis(20)).await;
    sqlx::query(
        "CREATE TRIGGER fail_recover BEFORE INSERT ON orch_run_events
         WHEN NEW.to_state = 'interrupted' BEGIN SELECT RAISE(ABORT, 'injected'); END",
    )
    .execute(&f.pool)
    .await
    .unwrap();
    assert!(runs::recover_expired(&f.pool).await.is_err());
    let kept = runs::get_run(&f.pool, &run.id).await.unwrap();
    assert_eq!(kept.state, RunState::Preparing);
    assert_eq!(kept.lease_owner.as_deref(), Some("w"));
}

/// Scenario 4: a heartbeat that renews the lease before recovery's update
/// keeps the run with its worker.
#[tokio::test]
async fn a_renewed_lease_is_not_taken() {
    let f = fixture().await;
    let run = queue(&f).await;
    let claimed = runs::claim(&f.pool, &run.id, "w", 1).await.unwrap();
    tokio::time::sleep(Duration::from_millis(20)).await;
    // The lease has run out when recovery reads the runs; the worker renews
    // it after that read and before recovery's update.
    let pool = f.pool.clone();
    let fencing = claimed.fencing;
    let recovered = runs::recover_expired_pausing(&f.pool, |id| {
        let pool = pool.clone();
        async move {
            runs::heartbeat(&pool, &id, "w", fencing, 60_000)
                .await
                .unwrap();
        }
    })
    .await
    .unwrap();
    assert!(recovered.is_empty(), "{recovered:?}");
    let kept = runs::get_run(&f.pool, &run.id).await.unwrap();
    assert_eq!(kept.state, RunState::Preparing);
    assert_eq!(kept.fencing, claimed.fencing);
}

/// Make a queued run look like a `pending` run an older build left behind.
async fn strand(f: &Fixture, id: &str) {
    sqlx::query("UPDATE orch_runs SET state = 'pending' WHERE id = ?")
        .bind(id)
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE orch_run_events SET at = at - 120000 WHERE run_id = ?")
        .bind(id)
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE orch_runs SET created_at = created_at - 120000 WHERE id = ?")
        .bind(id)
        .execute(&f.pool)
        .await
        .unwrap();
}

/// Scenario 5 (Q5-1): a stranded `pending` run goes through its gates again.
#[tokio::test]
async fn a_stranded_pending_run_is_gated_again() {
    let f = fixture().await;
    let passes = queue(&f).await;
    strand(&f, &passes.id).await;
    let recovered = runs::recover_stranded(&f.registry).await.unwrap();
    assert_eq!(recovered, vec![passes.id.clone()]);
    assert_eq!(
        runs::get_run(&f.pool, &passes.id).await.unwrap().state,
        RunState::Queued
    );

    let blocked = queue(&f).await;
    strand(&f, &blocked.id).await;
    runs::set_kill_switch(&f.pool, true, "gary").await.unwrap();
    runs::recover_stranded(&f.registry).await.unwrap();
    let run = runs::get_run(&f.pool, &blocked.id).await.unwrap();
    assert_eq!(run.state, RunState::Cancelled);
    let last = runs::events(&f.pool, &blocked.id).await.unwrap();
    assert_eq!(
        last.last().unwrap().message,
        "blocked: the kill switch is on"
    );

    // A run whose vendor lost its runtime is blocked too, naming it.
    runs::set_kill_switch(&f.pool, false, "gary").await.unwrap();
    let orphan = queue(&f).await;
    strand(&f, &orphan.id).await;
    let global = SqlitePoolOptions::new()
        .connect_with(SqliteConnectOptions::new().filename(f.dir.path().join("global.db")))
        .await
        .unwrap();
    let without_runtime = Registry::new(global, Some(f.pool.clone()))
        .with_module(std::sync::Arc::new(ax_orchestrator::ModuleStatus::on()));
    runs::recover_stranded(&without_runtime).await.unwrap();
    let run = runs::get_run(&f.pool, &orphan.id).await.unwrap();
    assert_eq!(run.state, RunState::Cancelled, "{run:?}");
    let last = runs::events(&f.pool, &orphan.id).await.unwrap();
    assert_eq!(
        last.last().unwrap().message,
        "blocked: no runtime for vendor 'mock'"
    );
}

/// Scenario 6: the process ends after a person cancelled: the run is
/// cancelled, its output is kept, and nothing fails.
#[tokio::test]
async fn cancel_wins_when_it_came_first() {
    let f = fixture().await;
    let run = queue(&f).await;
    let claimed = runs::claim(&f.pool, &run.id, "w", 60_000).await.unwrap();
    let fence = Fence::of(&claimed).unwrap();
    runs::transition_fenced(&f.pool, &fence, RunState::Running, "started")
        .await
        .unwrap();
    runs::cancel(&f.pool, &run.id, "gary").await.unwrap();
    // The process had already exited normally.
    let done = runs::finish(
        &f.pool,
        &fence,
        Outcome {
            state: RunState::Completed,
            message: "completed".into(),
            exit_code: Some(0),
            output: Some("all done".into()),
            cost_usd: None,
            turns: None,
            vendor_session: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(done.state, RunState::Cancelled);
    assert_eq!(done.output.as_deref(), Some("all done"));
    assert_eq!(done.exit_code, Some(0));
}

/// Scenario 14: `claim_within` waits for `not_before` too.
#[tokio::test]
async fn a_run_is_not_claimed_before_its_time() {
    let f = fixture().await;
    let run = queue(&f).await;
    sqlx::query("UPDATE orch_runs SET not_before = ? WHERE id = ?")
        .bind(runs::now_ms() + 3_600_000)
        .bind(&run.id)
        .execute(&f.pool)
        .await
        .unwrap();
    let early = runs::claim(&f.pool, &run.id, "w", 60_000).await;
    assert!(early.is_err(), "{early:?}");
    assert_eq!(
        runs::get_run(&f.pool, &run.id).await.unwrap().state,
        RunState::Queued
    );
}

/// Scenario 14: `paused` is no longer a run state; a stored one is moved to
/// `interrupted` by schema step 3, with an event that says why.
#[tokio::test]
async fn a_stored_paused_run_is_interrupted_by_the_schema_step() {
    let f = fixture().await;
    assert!(RunState::parse("paused").is_err());
    let run = queue(&f).await;
    sqlx::query("UPDATE orch_runs SET state = 'paused' WHERE id = ?")
        .bind(&run.id)
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM orch_schema_version WHERE step >= 3")
        .execute(&f.pool)
        .await
        .unwrap();
    ax_orchestrator::recheck_schema(&f.pool).await.unwrap();
    let moved = runs::get_run(&f.pool, &run.id).await.unwrap();
    assert_eq!(moved.state, RunState::Interrupted);
    let events = runs::events(&f.pool, &run.id).await.unwrap();
    assert!(events
        .last()
        .unwrap()
        .message
        .contains("paused is no longer a run state"));
}

fn options(f: &Fixture) -> ExecOptions {
    ExecOptions {
        poll: Duration::from_millis(50),
        ..ExecOptions::local(f.dir.path(), true)
    }
}

/// Scenario 11: two streams of 10,000 lines give 20,000 rows with one
/// unbroken sequence.
#[tokio::test]
async fn logs_are_stored_whole_in_batches() {
    let f = fixture().await;
    queue(&f).await;
    let runtime = ShellRuntime {
        vendor: "mock".into(),
        script: "seq 1 10000 & seq 1 10000 >&2; wait".into(),
        enforced: Enforced::all(),
    };
    let done = exec::work_once(&f.registry, &options(&f), Some(&runtime))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(done.state, RunState::Completed, "{done:?}");
    let seqs: Vec<i64> =
        sqlx::query_scalar("SELECT seq FROM orch_run_logs WHERE run_id = ? ORDER BY seq")
            .bind(&done.id)
            .fetch_all(&f.pool)
            .await
            .unwrap();
    assert_eq!(seqs.len(), 20_000);
    assert!(seqs.iter().enumerate().all(|(i, seq)| *seq == i as i64 + 1));
}

/// SPEC.md performance target "Log writes": batched, at most 1 transaction
/// per 250 ms per run, and no lost lines. A run that prints 10,000 lines in
/// bursts over about a second: every batch shares one `at`, so the stored
/// times are the transactions.
#[tokio::test]
async fn log_writes_are_at_most_one_transaction_per_250_ms() {
    let f = fixture().await;
    queue(&f).await;
    let runtime = ShellRuntime {
        vendor: "mock".into(),
        script: "for i in 1 2 3 4 5 6 7 8 9 10; do seq 1 1000; sleep 0.1; done".into(),
        enforced: Enforced::all(),
    };
    let done = exec::work_once(&f.registry, &options(&f), Some(&runtime))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(done.state, RunState::Completed, "{done:?}");
    let seqs: Vec<i64> =
        sqlx::query_scalar("SELECT seq FROM orch_run_logs WHERE run_id = ? ORDER BY seq")
            .bind(&done.id)
            .fetch_all(&f.pool)
            .await
            .unwrap();
    assert_eq!(seqs.len(), 10_000);
    assert!(seqs.iter().enumerate().all(|(i, seq)| *seq == i as i64 + 1));
    let stored: Vec<i64> =
        sqlx::query_scalar("SELECT DISTINCT at FROM orch_run_logs WHERE run_id = ? ORDER BY at")
            .bind(&done.id)
            .fetch_all(&f.pool)
            .await
            .unwrap();
    let gaps: Vec<i64> = stored.windows(2).map(|w| w[1] - w[0]).collect();
    eprintln!("{} transactions, gaps in ms: {gaps:?}", stored.len());
    // `at` is read inside the transaction, a few ms after it began.
    assert!(
        gaps.iter().all(|gap| *gap >= 240),
        "{} transactions, gaps in ms: {gaps:?}",
        stored.len()
    );
}

/// Scenario 11: a log store that fails ends the run instead of losing lines.
#[tokio::test]
async fn a_log_store_that_fails_fails_the_run() {
    let f = fixture().await;
    queue(&f).await;
    sqlx::query(
        "CREATE TRIGGER fail_logs BEFORE INSERT ON orch_run_logs
         BEGIN SELECT RAISE(ABORT, 'disk full'); END",
    )
    .execute(&f.pool)
    .await
    .unwrap();
    let runtime = ShellRuntime {
        vendor: "mock".into(),
        script: "echo one line".into(),
        enforced: Enforced::all(),
    };
    let done = exec::work_once(&f.registry, &options(&f), Some(&runtime))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(done.state, RunState::Failed, "{done:?}");
    assert!(
        done.error
            .as_deref()
            .unwrap_or_default()
            .starts_with("log store failed"),
        "{done:?}"
    );
}

//! Runs, execution with a stand-in runtime, and schedules.

use ax_orchestrator::exec::{self, Enforced, ExecOptions, ShellRuntime};
use ax_orchestrator::runs::{self, NewRun, RunState};
use ax_orchestrator::schedule::{self, Missed, Overlap, Schedule, Trigger};
use ax_orchestrator::{AgentDefinition, Error, Registry, Scope};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::time::Duration;

struct Fixture {
    dir: tempfile::TempDir,
    pool: SqlitePool,
    registry: Registry,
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
    let registry = Registry::new(global, Some(pool.clone()))
        .with_module(std::sync::Arc::new(ax_orchestrator::ModuleStatus::on()))
        .with_runtime("mock");
    let definition: AgentDefinition = serde_json::from_value(agent).unwrap();
    let id = definition.id.clone();
    registry
        .create(Scope::Project, definition, "gary")
        .await
        .unwrap();
    registry.set_enabled(&id, true).await.unwrap();
    Fixture {
        dir,
        pool,
        registry,
    }
}

fn open_agent() -> serde_json::Value {
    json!({ "id": "worker", "name": "Worker", "vendor": "mock",
            "permissions": { "filesystem": "write", "network": "any", "gitCommit": true,
                             "gitPush": true, "deploy": true }, "grants": { "git": "unenforced-accepted", "deploy": "unenforced-accepted" } })
}

fn manual(agent: &str) -> NewRun {
    NewRun {
        agent_id: agent.into(),
        prompt: "do it".into(),
        trigger_kind: "manual".into(),
        ..NewRun::default()
    }
}

fn shell(script: &str, enforced: Enforced) -> ShellRuntime {
    ShellRuntime {
        vendor: "mock".into(),
        script: script.into(),
        enforced,
    }
}

fn options(f: &Fixture) -> ExecOptions {
    ExecOptions {
        poll: Duration::from_millis(50),
        ..ExecOptions::local(f.dir.path(), true)
    }
}

#[test]
fn every_state_moves_only_along_the_allowed_edges() {
    use RunState::*;
    assert_eq!(
        Pending.next(),
        [
            Queued,
            WaitingForApproval,
            Skipped,
            Cancelled,
            BudgetExceeded
        ]
    );
    for state in [
        Completed,
        Cancelled,
        BudgetExceeded,
        Skipped,
        UnknownOutcome,
    ] {
        assert!(state.next().is_empty() && state.is_finished());
    }
    assert!(!Running.next().contains(&Queued));
    assert!(Failed.next() == [Retrying] && TimedOut.next() == [Retrying]);
    assert_eq!(RunState::parse("timed_out").unwrap(), TimedOut);
    assert!(RunState::parse("nope").is_err());
}

#[tokio::test]
async fn a_run_goes_from_queued_to_completed_with_its_log_and_snapshot() {
    let f = fixture(open_agent()).await;
    let run = runs::create_run(&f.registry, manual("worker"))
        .await
        .unwrap();
    assert_eq!(run.state, RunState::Queued);
    assert_eq!(run.cost_usd, None);
    let runtime = shell(
        "echo \"hello $AX_AGENT_ID: $(cat)\"; echo warn 1>&2",
        Enforced::default(),
    );
    let done = exec::work_once(&f.registry, &options(&f), Some(&runtime))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(done.state, RunState::Completed);
    assert_eq!(done.exit_code, Some(0));
    assert_eq!(done.output.as_deref(), Some("hello worker: do it\n"));
    assert_eq!(done.cost_kind, "unknown");
    assert!(done.snapshot_hash.is_some() && done.ended_at.is_some());
    let states: Vec<String> = runs::events(&f.pool, &run.id)
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.to)
        .collect();
    assert_eq!(
        states,
        ["pending", "queued", "preparing", "running", "completed"]
    );
    let lines = runs::logs(&f.pool, &run.id, 0).await.unwrap();
    assert!(lines
        .iter()
        .any(|l| l.stream == "stdout" && l.text == "hello worker: do it"));
    assert!(lines
        .iter()
        .any(|l| l.stream == "stderr" && l.text == "warn"));
    assert!(exec::work_once(&f.registry, &options(&f), Some(&runtime))
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn nothing_runs_while_orchestration_is_off_or_the_kill_switch_is_on() {
    let f = fixture(open_agent()).await;
    runs::create_run(&f.registry, manual("worker"))
        .await
        .unwrap();
    let runtime = shell("echo ran", Enforced::default());
    let off = ExecOptions {
        enabled: false,
        ..options(&f)
    };
    assert!(exec::work_once(&f.registry, &off, Some(&runtime))
        .await
        .unwrap()
        .is_none());
    runs::set_kill_switch(&f.pool, true, "gary").await.unwrap();
    assert!(exec::work_once(&f.registry, &options(&f), Some(&runtime))
        .await
        .unwrap()
        .is_none());
    assert!(matches!(
        runs::create_run(&f.registry, manual("worker")).await,
        Err(Error::Disabled(_))
    ));
    runs::set_kill_switch(&f.pool, false, "gary").await.unwrap();
    let done = exec::work_once(&f.registry, &options(&f), Some(&runtime))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(done.state, RunState::Completed);
}

#[tokio::test]
async fn a_restriction_the_runtime_cannot_enforce_blocks_the_run() {
    let f = fixture(json!({ "id": "worker", "name": "Worker", "vendor": "mock" })).await;
    runs::create_run(&f.registry, manual("worker"))
        .await
        .unwrap();
    let weak = shell("echo ran", Enforced::default());
    let blocked = exec::work_once(&f.registry, &options(&f), Some(&weak))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(blocked.state, RunState::Failed);
    let error = blocked.error.unwrap();
    assert!(
        error.contains("network") && error.contains("filesystem") && error.contains("deployment"),
        "{error}"
    );
    assert_eq!(blocked.output, None, "nothing was started");
    // A runtime that enforces everything may run the same agent.
    runs::create_run(&f.registry, manual("worker"))
        .await
        .unwrap();
    let strong = shell("echo ran", Enforced::all());
    let done = exec::work_once(&f.registry, &options(&f), Some(&strong))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(done.state, RunState::Completed);
    // A person may accept the gap for one manual run; it is written in the snapshot.
    runs::create_run(
        &f.registry,
        NewRun {
            accept_unenforced: true,
            ..manual("worker")
        },
    )
    .await
    .unwrap();
    let done = exec::work_once(&f.registry, &options(&f), Some(&weak))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(done.state, RunState::Completed);
    let snapshot: String = sqlx::query_scalar("SELECT snapshot FROM orch_runs WHERE id = ?1")
        .bind(&done.id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert!(
        snapshot.contains("unenforcedAccepted") && snapshot.contains("the network restriction")
    );
}

#[tokio::test]
async fn a_run_past_its_timeout_is_stopped_and_retried_within_its_limit() {
    let mut agent = open_agent();
    agent["executionPolicy"] = json!({ "timeoutSecs": 1, "maxRetries": 1 });
    let f = fixture(agent).await;
    let run = runs::create_run(&f.registry, manual("worker"))
        .await
        .unwrap();
    let runtime = shell("sleep 30", Enforced::default());
    let started = std::time::Instant::now();
    let after = exec::work_once(&f.registry, &options(&f), Some(&runtime))
        .await
        .unwrap()
        .unwrap();
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(after.state, RunState::Queued, "one retry is allowed");
    assert_eq!(after.attempt, 2);
    let states: Vec<String> = runs::events(&f.pool, &run.id)
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.to)
        .collect();
    assert!(states.contains(&"timed_out".to_string()) && states.contains(&"retrying".to_string()));
    // The retry waits for its backoff, so it is not claimable yet.
    assert!(runs::claim_next(&f.pool, "w", 1000)
        .await
        .unwrap()
        .is_none());
    sqlx::query("UPDATE orch_runs SET not_before = 0")
        .execute(&f.pool)
        .await
        .unwrap();
    let last = exec::work_once(&f.registry, &options(&f), Some(&runtime))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(last.state, RunState::TimedOut, "no retry is left");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_running_run_can_be_cancelled() {
    let f = fixture(open_agent()).await;
    let run = runs::create_run(&f.registry, manual("worker"))
        .await
        .unwrap();
    let (registry, opts) = (f.registry.clone(), options(&f));
    let worker = tokio::spawn(async move {
        let runtime = shell("sleep 30", Enforced::default());
        exec::work_once(&registry, &opts, Some(&runtime)).await
    });
    for _ in 0..100 {
        if runs::get_run(&f.pool, &run.id).await.unwrap().state == RunState::Running {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(
        runs::cancel(&f.pool, &run.id, "gary").await.unwrap().state,
        RunState::Cancelling
    );
    let done = worker.await.unwrap().unwrap().unwrap();
    assert_eq!(done.state, RunState::Cancelled);
}

#[tokio::test]
async fn an_agent_that_requires_approval_waits_for_a_person() {
    let mut agent = open_agent();
    agent["executionPolicy"] = json!({ "requiresApproval": true });
    let f = fixture(agent).await;
    let run = runs::create_run(&f.registry, manual("worker"))
        .await
        .unwrap();
    assert_eq!(run.state, RunState::WaitingForApproval);
    assert!(runs::claim_next(&f.pool, "w", 1000)
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        runs::approve(&f.pool, &run.id, "gary", &Default::default())
            .await
            .unwrap()
            .state,
        RunState::Queued
    );
    assert!(matches!(
        runs::approve(&f.pool, &run.id, "gary", &Default::default()).await,
        Err(Error::InvalidTransition { .. })
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_claim_wins_and_a_stale_worker_cannot_write() {
    let f = fixture(open_agent()).await;
    let run = runs::create_run(&f.registry, manual("worker"))
        .await
        .unwrap();
    let mut claims = Vec::new();
    for n in 0..8 {
        let pool = f.pool.clone();
        claims.push(tokio::spawn(async move {
            runs::claim_next(&pool, &format!("w{n}"), 1).await
        }));
    }
    let mut winners = Vec::new();
    for claim in claims {
        if let Some(run) = claim.await.unwrap().unwrap() {
            winners.push(run);
        }
    }
    assert_eq!(winners.len(), 1);
    let claimed = &winners[0];
    assert_eq!(claimed.fencing, 1);
    tokio::time::sleep(Duration::from_millis(20)).await;
    // The lease of 1 ms ran out before the worker started anything.
    let recovered = runs::recover_expired(&f.pool).await.unwrap();
    assert_eq!(recovered[0].state, RunState::Interrupted);
    let owner = claimed.lease_owner.clone().unwrap();
    assert!(matches!(
        runs::heartbeat(&f.pool, &run.id, &owner, claimed.fencing, 1000).await,
        Err(Error::StaleWorker(_))
    ));
    assert!(matches!(
        runs::transition_fenced(
            &f.pool,
            &runs::Fence::of(claimed).unwrap(),
            RunState::Retrying,
            "late"
        )
        .await,
        Err(Error::StaleWorker(_))
    ));
    assert_eq!(
        runs::retry(&f.pool, &run.id, "again", 0, &Default::default())
            .await
            .unwrap()
            .attempt,
        2
    );
}

fn every_minute(id: &str) -> Schedule {
    serde_json::from_value(json!({ "id": id, "agent": "worker",
        "trigger": { "kind": "cron", "expression": "* * * * *" } }))
    .unwrap()
}

#[tokio::test]
async fn a_schedule_fires_once_per_fire_time_and_skips_while_a_run_is_going() {
    let f = fixture(open_agent()).await;
    let saved = schedule::save(&f.registry, every_minute("tick"), "gary")
        .await
        .unwrap();
    assert!(
        !saved.enabled && saved.next_run_at.is_none(),
        "a new schedule is paused"
    );
    let now = runs::now_ms();
    assert!(schedule::tick(&f.registry, now + 120_000)
        .await
        .unwrap()
        .is_empty());
    let resumed = schedule::set_enabled(&f.registry, "tick", true, "gary")
        .await
        .unwrap();
    let due = resumed.next_run_at.unwrap();
    assert!(due > now && due - now <= 60_000);
    let first = schedule::tick(&f.registry, due).await.unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].state, RunState::Queued);
    assert_eq!(first[0].schedule_id.as_deref(), Some("tick"));
    assert!(
        schedule::tick(&f.registry, due).await.unwrap().is_empty(),
        "the same instant fires once"
    );
    // The next minute: the first run is still queued, so the overlap policy skips.
    let second = schedule::tick(&f.registry, due + 60_000).await.unwrap();
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].state, RunState::Skipped);
    let next = schedule::get(&f.pool, "tick")
        .await
        .unwrap()
        .next_run_at
        .unwrap();
    assert_eq!(next, due + 120_000);
    let paused = schedule::set_enabled(&f.registry, "tick", false, "gary")
        .await
        .unwrap();
    assert!(paused.next_run_at.is_none());
    let manual = schedule::trigger_now(&f.registry, "tick", "gary")
        .await
        .unwrap();
    assert_eq!(manual.trigger_kind, "manual");
}

#[tokio::test]
async fn missed_fire_times_follow_the_policy_and_catch_up_is_bounded() {
    for (missed, expected) in [
        (Missed::Skip, 0),
        (Missed::Reschedule, 0),
        (Missed::RunOnce, 1),
        (Missed::CatchUp, 3),
    ] {
        let f = fixture(open_agent()).await;
        let mut schedule = every_minute("tick");
        schedule.missed = missed;
        schedule.overlap = Overlap::Queue;
        schedule::save(&f.registry, schedule, "gary").await.unwrap();
        let due = schedule::set_enabled(&f.registry, "tick", true, "gary")
            .await
            .unwrap()
            .next_run_at
            .unwrap();
        // The scheduler was down for a day.
        let later = due + 24 * 3600 * 1000;
        let created = schedule::tick(&f.registry, later).await.unwrap();
        assert_eq!(created.len(), expected, "{missed:?}");
        let next = schedule::get(&f.pool, "tick")
            .await
            .unwrap()
            .next_run_at
            .unwrap();
        assert!(next > later && next <= later + 60_000, "{missed:?}");
    }
}

/// SPEC-09 U7 (G21): the catch-up fire times of one tick are queued behind
/// each other, so with overlap `skip` (or `replace`) a later catch-up time
/// is neither skipped nor cancelled by the run an earlier one just created.
#[tokio::test]
async fn catch_up_fires_are_not_skipped_or_cancelled_by_their_own_siblings() {
    for overlap in [Overlap::Skip, Overlap::Replace, Overlap::Parallel] {
        let f = fixture(open_agent()).await;
        let mut schedule = every_minute("tick");
        schedule.missed = Missed::CatchUp;
        schedule.catch_up_limit = 3;
        schedule.overlap = overlap;
        schedule::save(&f.registry, schedule, "gary").await.unwrap();
        let due = schedule::set_enabled(&f.registry, "tick", true, "gary")
            .await
            .unwrap()
            .next_run_at
            .unwrap();
        let created = schedule::tick(&f.registry, due + 24 * 3600 * 1000)
            .await
            .unwrap();
        let states: Vec<RunState> = {
            let mut states = Vec::new();
            for run in &created {
                states.push(runs::get_run(&f.pool, &run.id).await.unwrap().state);
            }
            states
        };
        assert_eq!(created.len(), 3, "{overlap:?}");
        assert!(
            states.iter().all(|state| *state == RunState::Queued),
            "{overlap:?}: {states:?}"
        );
        let mut refs: Vec<_> = created.iter().map(|run| run.trigger_ref.clone()).collect();
        refs.dedup();
        assert_eq!(refs.len(), 3, "one run per fire time: {refs:?}");
        let fire = schedule::get(&f.pool, "tick")
            .await
            .unwrap()
            .last_fire
            .unwrap();
        assert_eq!(fire.outcome, "started", "{overlap:?}: {fire:?}");
        // The next tick is not a catch-up: the overlap policy holds again.
        let next = schedule::get(&f.pool, "tick")
            .await
            .unwrap()
            .next_run_at
            .unwrap();
        let after = schedule::tick(&f.registry, next).await.unwrap();
        if overlap == Overlap::Skip {
            assert_eq!(after.len(), 1);
            assert_eq!(after[0].state, RunState::Skipped, "{after:?}");
        }
    }
}

#[tokio::test]
async fn schedules_are_validated_and_versioned() {
    let f = fixture(open_agent()).await;
    let mut bad = every_minute("tick");
    bad.trigger = Trigger::Cron {
        expression: "61 * * * *".into(),
    };
    assert!(schedule::save(&f.registry, bad, "gary").await.is_err());
    let mut bad = every_minute("tick");
    bad.timezone = "Mars/Olympus".into();
    assert!(schedule::save(&f.registry, bad, "gary").await.is_err());
    let mut bad = every_minute("tick");
    bad.agent = "ghost".into();
    assert!(matches!(
        schedule::save(&f.registry, bad, "gary").await,
        Err(Error::NotFound { .. })
    ));
    assert_eq!(
        schedule::save(&f.registry, every_minute("tick"), "gary")
            .await
            .unwrap()
            .version,
        1
    );
    assert_eq!(
        schedule::save(&f.registry, every_minute("tick"), "gary")
            .await
            .unwrap()
            .version,
        1
    );
    let mut changed = every_minute("tick");
    changed.timezone = "Europe/Amsterdam".into();
    assert_eq!(
        schedule::save(&f.registry, changed.clone(), "gary")
            .await
            .unwrap()
            .version,
        2
    );
    assert_eq!(schedule::next_times(&changed, 0, 10).unwrap().len(), 10);
    let once: Schedule = serde_json::from_value(json!({ "id": "once", "agent": "worker",
        "trigger": { "kind": "once", "at": 5000 } }))
    .unwrap();
    assert_eq!(schedule::next_times(&once, 0, 10).unwrap(), [5000]);
    let interval: Schedule = serde_json::from_value(json!({ "id": "i", "agent": "worker",
        "trigger": { "kind": "interval", "everySecs": 1800 }, "endAt": 4_000_000 }))
    .unwrap();
    assert_eq!(
        schedule::next_times(&interval, 0, 10).unwrap(),
        [1_800_000, 3_600_000]
    );
    schedule::delete(&f.registry, "tick", "gary").await.unwrap();
    assert!(schedule::list(&f.pool).await.unwrap().is_empty());
}

#[tokio::test]
async fn period_limits_reserve_before_a_run_starts() {
    let mut agent = open_agent();
    agent["budget"] = json!({ "maxCostUsd": 4 });
    let f = fixture(agent).await;
    let limits = runs::PeriodLimits {
        max_cost_per_day_usd: Some(10.0),
        ..Default::default()
    };
    runs::set_period_limits(&f.pool, limits, "gary")
        .await
        .unwrap();
    assert_eq!(runs::period_limits(&f.pool).await.unwrap().limits, limits);
    // 4 + 4 fits in 10; the third reservation would make 12.
    for _ in 0..2 {
        let run = runs::create_run(&f.registry, manual("worker"))
            .await
            .unwrap();
        assert_eq!(run.state, RunState::Queued);
    }
    let third = runs::create_run(&f.registry, manual("worker"))
        .await
        .unwrap();
    assert_eq!(third.state, RunState::BudgetExceeded);
    let events = runs::events(&f.pool, &third.id).await.unwrap();
    assert!(events.last().unwrap().message.contains("limit of $10.00"));
    // A count limit binds too.
    let count = runs::PeriodLimits {
        max_runs_per_day: Some(2),
        ..Default::default()
    };
    runs::set_period_limits(&f.pool, count, "gary")
        .await
        .unwrap();
    let fourth = runs::create_run(&f.registry, manual("worker"))
        .await
        .unwrap();
    assert_eq!(fourth.state, RunState::BudgetExceeded);
    let zero = runs::PeriodLimits {
        max_runs_per_day: Some(0),
        ..Default::default()
    };
    assert!(runs::set_period_limits(&f.pool, zero, "gary")
        .await
        .is_err());
}

#[tokio::test]
async fn an_agent_whose_cost_cannot_be_bounded_waits_for_approval_under_a_cost_limit() {
    let f = fixture(open_agent()).await;
    let limits = runs::PeriodLimits {
        max_cost_per_30_days_usd: Some(100.0),
        ..Default::default()
    };
    runs::set_period_limits(&f.pool, limits, "gary")
        .await
        .unwrap();
    let run = runs::create_run(&f.registry, manual("worker"))
        .await
        .unwrap();
    assert_eq!(run.state, RunState::WaitingForApproval);
    // SPEC-11 U1: an approval reserves, so with nothing to reserve it is
    // refused (tests/budget_ledger.rs has the rest).
    assert!(matches!(
        runs::approve(&f.pool, &run.id, "gary", &Default::default()).await,
        Err(Error::Refused(_))
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_runs_cannot_together_pass_a_limit() {
    let mut agent = open_agent();
    agent["budget"] = json!({ "maxCostUsd": 4 });
    let f = fixture(agent).await;
    let limits = runs::PeriodLimits {
        max_cost_per_day_usd: Some(10.0),
        ..Default::default()
    };
    runs::set_period_limits(&f.pool, limits, "gary")
        .await
        .unwrap();
    let mut tasks = Vec::new();
    for _ in 0..8 {
        let registry = f.registry.clone();
        tasks.push(tokio::spawn(async move {
            runs::create_run(&registry, manual("worker")).await
        }));
    }
    let mut queued = 0;
    for task in tasks {
        if task.await.unwrap().unwrap().state == RunState::Queued {
            queued += 1;
        }
    }
    assert_eq!(queued, 2);
}

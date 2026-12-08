//! SPEC-11 slice 11-A: the reservation on approval, the budget ledger, the
//! re-check on retry and requeue, fail-closed limits, and the labels of what
//! a limit can promise (U1, U2, U4; scenarios 1-4 and 6-8).

use ax_orchestrator::exec::{self, Enforced, ExecOptions, ShellRuntime};
use ax_orchestrator::runs::{self, NewRun, PeriodLimits, RunState};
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

async fn fixture_with(agent: serde_json::Value, module: ModuleStatus) -> Fixture {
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
    Fixture {
        dir,
        pool,
        registry,
        machine,
    }
}

async fn fixture(agent: serde_json::Value) -> Fixture {
    fixture_with(agent, ModuleStatus::on()).await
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

fn manual() -> NewRun {
    NewRun {
        agent_id: "worker".into(),
        prompt: "do it".into(),
        trigger_kind: "manual".into(),
        ..NewRun::default()
    }
}

/// A runtime that reports its cost as Claude Code does: one JSON line with
/// `total_cost_usd`. Without it in the output the cost is unknown.
struct Costing(ShellRuntime);

impl exec::VendorAdapter for Costing {
    fn id(&self) -> &str {
        self.0.id()
    }
    fn enforced(&self) -> Enforced {
        self.0.enforced()
    }
    fn execute(
        &self,
        agent: &ax_orchestrator::ResolvedAgent,
        prompt: &str,
    ) -> ax_orchestrator::Result<exec::CommandSpec> {
        self.0.execute(agent, prompt)
    }
    fn usage(&self, stdout: &str) -> ax_orchestrator::Result<ax_orchestrator::vendor::Usage> {
        let cost_usd = serde_json::from_str::<serde_json::Value>(stdout.trim())
            .ok()
            .and_then(|value| value.get("total_cost_usd")?.as_f64());
        Ok(ax_orchestrator::vendor::Usage {
            cost_usd,
            turns: None,
        })
    }
}

fn runtime(script: &str) -> Costing {
    Costing(ShellRuntime {
        vendor: "mock".into(),
        script: script.into(),
        enforced: Enforced::all(),
    })
}

fn options(f: &Fixture) -> ExecOptions {
    ExecOptions {
        poll: Duration::from_millis(50),
        ..ExecOptions::local(f.dir.path(), true)
    }
}

async fn work(f: &Fixture, script: &str) -> runs::Run {
    exec::work_once(&f.registry, &options(f), Some(&runtime(script)))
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

/// The use of the limit stored under the 11-A `key` in the budget report.
/// Since 11-B the limits of before are project limits: a day stays a day,
/// 30 days are a calendar month (SPEC-11 Q11-5).
async fn usage(f: &Fixture, key: &str) -> serde_json::Value {
    let report = runs::budget_report(&f.pool, &f.machine).await.unwrap();
    let report = serde_json::to_value(&report).unwrap();
    let (period, key) = match key {
        "maxRunsPerDay" => (Some("day"), "maxRuns"),
        "maxCostPerDayUsd" => (Some("day"), "maxCostUsd"),
        "maxCostPer30DaysUsd" => (Some("month"), "maxCostUsd"),
        other => (None, other),
    };
    report["usage"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["key"] == key && period.is_none_or(|period| entry["period"] == period))
        .cloned()
        .unwrap_or_else(|| panic!("no usage for {key}: {report}"))
}

/// Scenario 1 (AOO-11-01): an agent with no cost bound, approved under a
/// money limit with `perRunDefaultUsd` 2, finishes with unknown cost: `used`
/// is 2, not 0.
#[tokio::test]
async fn s1_an_approved_run_reserves_the_per_run_default_and_counts_it_when_its_cost_is_unknown() {
    let f = fixture(agent(
        json!({ "executionPolicy": { "requiresApproval": true } }),
    ))
    .await;
    set(&f, json!({ "maxCostPerDayUsd": 10, "perRunDefaultUsd": 2 })).await;
    let run = runs::create_run(&f.registry, manual()).await.unwrap();
    assert_eq!(run.state, RunState::WaitingForApproval);
    let approved = runs::approve(&f.pool, &run.id, "tester", &f.machine)
        .await
        .unwrap();
    assert_eq!(approved.state, RunState::Queued);
    let done = work(&f, "cat > /dev/null; echo done").await;
    assert_eq!(done.state, RunState::Completed, "{done:?}");
    assert_eq!(done.cost_usd, None);
    let day = usage(&f, "maxCostPerDayUsd").await;
    assert_eq!(day["used"], json!(2.0), "{day}");
    assert_eq!(day["remaining"], json!(8.0), "{day}");
    let ledger = runs::ledger(&f.pool, &run.id).await.unwrap();
    assert_eq!(ledger.len(), 1, "{ledger:?}");
    assert_eq!(ledger[0].reserved_usd, Some(2.0));
    assert_eq!(ledger[0].reported_usd, None);
    assert_eq!(ledger[0].kind, "unknown");
}

/// Scenario 1, the refusal: with a money limit and nothing that bounds the
/// run (no agent cap, no `perRunDefaultUsd`, no machine default), the run
/// waits as before, and approving it is refused with what to set. Once the
/// limit has a per-run default, the approval reserves it.
#[tokio::test]
async fn s1_approval_is_refused_with_the_reason_when_nothing_bounds_the_run() {
    let f = fixture(agent(json!({}))).await;
    set(&f, json!({ "maxCostPer30DaysUsd": 100 })).await;
    let run = runs::create_run(&f.registry, manual()).await.unwrap();
    assert_eq!(run.state, RunState::WaitingForApproval);
    let refused = runs::approve(&f.pool, &run.id, "tester", &f.machine)
        .await
        .unwrap_err();
    let text = refused.to_string();
    for named in ["budget.maxCostUsd", "perRunDefaultUsd", "defaultMaxCostUsd"] {
        assert!(text.contains(named), "{text}");
    }
    assert_eq!(
        runs::get_run(&f.pool, &run.id).await.unwrap().state,
        RunState::WaitingForApproval
    );
    assert!(runs::ledger(&f.pool, &run.id).await.unwrap().is_empty());
    set(
        &f,
        json!({ "maxCostPer30DaysUsd": 100, "perRunDefaultUsd": 3 }),
    )
    .await;
    let approved = runs::approve(&f.pool, &run.id, "tester", &f.machine)
        .await
        .unwrap();
    assert_eq!(approved.state, RunState::Queued);
    let ledger = runs::ledger(&f.pool, &run.id).await.unwrap();
    assert_eq!(ledger[0].reserved_usd, Some(3.0), "{ledger:?}");
}

/// The limit's own `perRunDefaultUsd` wins over the machine's
/// `defaultMaxCostUsd`, and the agent's cap wins over both (Q11-4).
#[tokio::test]
async fn s1_the_per_run_default_of_the_limit_wins_over_the_machine_default() {
    let mut module = ModuleStatus::on();
    module.machine.default_max_cost_usd = Some(5.0);
    let f = fixture_with(agent(json!({})), module).await;
    set(
        &f,
        json!({ "maxCostPerDayUsd": 100, "perRunDefaultUsd": 2 }),
    )
    .await;
    let run = runs::create_run(&f.registry, manual()).await.unwrap();
    assert_eq!(run.state, RunState::Queued);
    let ledger = runs::ledger(&f.pool, &run.id).await.unwrap();
    assert_eq!(ledger[0].reserved_usd, Some(2.0), "{ledger:?}");
    let capped = fixture_with(
        agent(json!({ "budget": { "maxCostUsd": 4 } })),
        ModuleStatus::on(),
    )
    .await;
    set(
        &capped,
        json!({ "maxCostPerDayUsd": 100, "perRunDefaultUsd": 2 }),
    )
    .await;
    let run = runs::create_run(&capped.registry, manual()).await.unwrap();
    let ledger = runs::ledger(&capped.pool, &run.id).await.unwrap();
    assert_eq!(ledger[0].reserved_usd, Some(4.0), "{ledger:?}");
}

/// The approval re-checks the budget in its transaction: a run that waited
/// while the period's budget was used up is not queued past the limit.
#[tokio::test]
async fn s1_an_approval_that_would_pass_the_limit_becomes_budget_exceeded() {
    let f = fixture(agent(json!({
        "budget": { "maxCostUsd": 4 },
        "executionPolicy": { "requiresApproval": true }
    })))
    .await;
    set(&f, json!({ "maxCostPerDayUsd": 6 })).await;
    let first = runs::create_run(&f.registry, manual()).await.unwrap();
    let second = runs::create_run(&f.registry, manual()).await.unwrap();
    assert_eq!(second.state, RunState::WaitingForApproval);
    runs::approve(&f.pool, &first.id, "tester", &f.machine)
        .await
        .unwrap();
    let over = runs::approve(&f.pool, &second.id, "tester", &f.machine)
        .await
        .unwrap();
    assert_eq!(over.state, RunState::BudgetExceeded, "{over:?}");
    let events = runs::events(&f.pool, &second.id).await.unwrap();
    assert!(
        events.last().unwrap().message.contains("passes $6.00"),
        "{events:?}"
    );
    assert!(runs::ledger(&f.pool, &second.id).await.unwrap().is_empty());
}

/// Scenario 2 (AOO-11-02): three attempts reporting $1 each give `used = 3`
/// and three ledger rows; no attempt overwrites another.
#[tokio::test]
async fn s2_three_attempts_at_one_dollar_are_three_ledger_rows() {
    let f = fixture(agent(json!({ "budget": { "maxCostUsd": 5 } }))).await;
    set(&f, json!({ "maxCostPerDayUsd": 100 })).await;
    let run = runs::create_run(&f.registry, manual()).await.unwrap();
    let failing = "cat > /dev/null; echo '{\"total_cost_usd\": 1}'; exit 1";
    for attempt in 1..=3 {
        let done = work(&f, failing).await;
        assert_eq!(done.state, RunState::Failed, "{done:?}");
        assert_eq!(done.attempt, attempt);
        assert_eq!(done.cost_usd, Some(1.0));
        if attempt < 3 {
            runs::retry(&f.pool, &run.id, "again", 0, &f.machine)
                .await
                .unwrap();
        }
    }
    let ledger = runs::ledger(&f.pool, &run.id).await.unwrap();
    assert_eq!(
        ledger.iter().map(|row| row.attempt).collect::<Vec<_>>(),
        [1, 2, 3],
        "{ledger:?}"
    );
    assert!(ledger
        .iter()
        .all(|row| row.reported_usd == Some(1.0) && row.kind == "reported"));
    assert!(ledger.iter().all(|row| row.reserved_usd == Some(5.0)));
    let day = usage(&f, "maxCostPerDayUsd").await;
    assert_eq!(day["used"], json!(3.0), "{day}");
}

/// Scenario 3 (AOO-11-03): a retry that would pass the limit becomes
/// `budget_exceeded` and starts nothing, on the worker's own retry and on a
/// person's; the person's retry is audited.
#[tokio::test]
async fn s3_a_retry_that_would_pass_the_limit_becomes_budget_exceeded() {
    // The worker's retry: one attempt used 4 of 7; another would need 4 more.
    let f = fixture(agent(json!({
        "budget": { "maxCostUsd": 4 },
        "executionPolicy": { "maxRetries": 2 }
    })))
    .await;
    set(&f, json!({ "maxCostPerDayUsd": 7 })).await;
    let run = runs::create_run(&f.registry, manual()).await.unwrap();
    let done = work(&f, "cat > /dev/null; exit 1").await;
    assert_eq!(done.state, RunState::BudgetExceeded, "{done:?}");
    assert_eq!(done.attempt, 1, "no new attempt: {done:?}");
    let events = runs::events(&f.pool, &run.id).await.unwrap();
    assert!(
        events.last().unwrap().message.contains("passes $7.00"),
        "{events:?}"
    );
    assert_eq!(runs::ledger(&f.pool, &run.id).await.unwrap().len(), 1);
    assert!(runs::claim_next(&f.pool, "w", 1000)
        .await
        .unwrap()
        .is_none());

    // A person's retry.
    let f = fixture(agent(json!({ "budget": { "maxCostUsd": 4 } }))).await;
    set(&f, json!({ "maxCostPerDayUsd": 7 })).await;
    let run = runs::create_run(&f.registry, manual()).await.unwrap();
    let done = work(&f, "cat > /dev/null; exit 1").await;
    assert_eq!(done.state, RunState::Failed);
    let retried = runs::retry_run(&f.registry, &run.id, "tester")
        .await
        .unwrap();
    assert_eq!(retried.state, RunState::BudgetExceeded, "{retried:?}");
    assert_eq!(retried.attempt, 1);
    assert_eq!(runs::ledger(&f.pool, &run.id).await.unwrap().len(), 1);
    let trail = runs::audit_trail(&f.pool, 20).await.unwrap();
    assert!(
        trail
            .iter()
            .any(|entry| entry.action == "run.retry" && entry.subject == run.id),
        "{trail:?}"
    );
}

/// A retry that fits reserves a new ledger row for its attempt.
#[tokio::test]
async fn s3_a_retry_that_fits_reserves_its_attempt() {
    let f = fixture(agent(json!({ "budget": { "maxCostUsd": 2 } }))).await;
    set(&f, json!({ "maxCostPerDayUsd": 10 })).await;
    let run = runs::create_run(&f.registry, manual()).await.unwrap();
    work(&f, "cat > /dev/null; exit 1").await;
    let retried = runs::retry_run(&f.registry, &run.id, "tester")
        .await
        .unwrap();
    assert_eq!(retried.state, RunState::Queued);
    assert_eq!(retried.attempt, 2);
    let ledger = runs::ledger(&f.pool, &run.id).await.unwrap();
    assert_eq!(ledger.len(), 2, "{ledger:?}");
    assert_eq!(ledger[1].attempt, 2);
    assert_eq!(ledger[1].kind, "reserved");
    assert_eq!(ledger[1].reserved_usd, Some(2.0));
    // The run shows its latest attempt's values.
    assert_eq!(retried.cost_usd, None);
}

/// Scenario 4 (AOO-11-04): limits that cannot be parsed fail closed. The
/// next run waits for approval with the parse error, approving is refused
/// while they stay unreadable, the stored value and the error are shown, and
/// a clear or a new set still works.
#[tokio::test]
async fn s4_a_garbled_limit_fails_closed() {
    let f = fixture(agent(json!({ "budget": { "maxCostUsd": 1 } }))).await;
    // Stored by hand, as an old build or a person editing the file might.
    // Opens the tables first.
    runs::flag(&f.pool, "period_limits").await.unwrap();
    sqlx::query(
        "INSERT OR REPLACE INTO orch_flags (key, value, updated_at)
         VALUES ('period_limits', '{\"maxRunsPerDay\": \"ten\"', 1)",
    )
    .execute(&f.pool)
    .await
    .unwrap();
    let run = runs::create_run(&f.registry, manual()).await.unwrap();
    assert_eq!(run.state, RunState::WaitingForApproval, "{run:?}");
    let events = runs::events(&f.pool, &run.id).await.unwrap();
    let reason = &events.last().unwrap().message;
    assert!(reason.contains("cannot be read"), "{reason}");
    let refused = runs::approve(&f.pool, &run.id, "tester", &f.machine)
        .await
        .unwrap_err();
    assert!(refused.to_string().contains("cannot be read"), "{refused}");
    let stored = runs::period_limits(&f.pool).await.unwrap();
    assert_eq!(stored.raw.as_deref(), Some("{\"maxRunsPerDay\": \"ten\""));
    assert!(stored.error.is_some(), "{stored:?}");
    let report = runs::budget_report(&f.pool, &f.machine).await.unwrap();
    let report = serde_json::to_value(&report).unwrap();
    assert_eq!(
        report["raw"],
        json!("{\"maxRunsPerDay\": \"ten\""),
        "{report}"
    );
    assert!(report["error"].is_string(), "{report}");
    assert_eq!(report["source"], "unreadable", "{report}");
    // A clear works, and the waiting run can be approved again.
    runs::set_period_limits(&f.pool, PeriodLimits::default(), "tester")
        .await
        .unwrap();
    let stored = runs::period_limits(&f.pool).await.unwrap();
    assert_eq!(stored.error, None);
    let approved = runs::approve(&f.pool, &run.id, "tester", &f.machine)
        .await
        .unwrap();
    assert_eq!(approved.state, RunState::Queued);
}

/// Scenario 6 (AOO-11-06): the per-run cost cap is checked after the run, so
/// it is listed as `cost cap (post-hoc)`.
#[tokio::test]
async fn s6_the_cost_cap_is_listed_as_post_hoc() {
    let f = fixture(agent(json!({ "budget": { "maxCostUsd": 3 } }))).await;
    let resolved = f.registry.resolve("worker", None).await.unwrap();
    let listed = exec::unenforced(&resolved, Enforced::all());
    assert_eq!(listed, [exec::POST_HOC_COST_CAP], "{listed:?}");
    assert_eq!(exec::POST_HOC_COST_CAP, "cost cap (post-hoc)");
    // It is no grant: a run is not refused for it.
    assert!(exec::unenforced_controls(&resolved, Enforced::all()).is_empty());
    let open = fixture(agent(json!({}))).await;
    let resolved = open.registry.resolve("worker", None).await.unwrap();
    assert!(exec::unenforced(&resolved, Enforced::all()).is_empty());
}

/// Scenario 7 (AOO-11-07): an agent with two runs of unknown cost shows
/// `unknown (2 runs)`, never `$0.00`.
#[tokio::test]
async fn s7_unknown_cost_per_agent_is_counted_never_zero() {
    let f = fixture(agent(json!({}))).await;
    for _ in 0..2 {
        runs::create_run(&f.registry, manual()).await.unwrap();
        let done = work(&f, "cat > /dev/null; echo done").await;
        assert_eq!(done.cost_usd, None);
    }
    let agents = runs::agent_costs(&f.pool).await.unwrap();
    let worker = agents.iter().find(|row| row.id == "worker").unwrap();
    assert_eq!(worker.runs_with_unknown_cost, 2, "{agents:?}");
    assert_eq!(worker.known_cost_usd, 0.0);
    assert_eq!(worker.cost, "unknown (2 runs)");
    assert_eq!(runs::cost_text(1.5, 2), "$1.50 + 2 unknown");
    assert_eq!(runs::cost_text(1.5, 0), "$1.50");
    let report = runs::budget_report(&f.pool, &f.machine).await.unwrap();
    let report = serde_json::to_value(&report).unwrap();
    assert_eq!(report["agents"][0]["cost"], "unknown (2 runs)", "{report}");
    assert_eq!(report["agents"][0]["runsWithUnknownCost"], 2, "{report}");
}

/// Scenario 8 (AOO-11-08): each limit has a `kind`, `used` and `remaining`.
/// Runs per day and money limits checked with a reservation are `hard`; the
/// per-run cost cap, checked against the reported cost after the run, is an
/// `estimate`.
#[tokio::test]
async fn s8_each_limit_has_kind_used_and_remaining() {
    let f = fixture(agent(json!({ "budget": { "maxCostUsd": 2 } }))).await;
    set(
        &f,
        json!({ "maxRunsPerDay": 5, "maxCostPerDayUsd": 10, "maxCostPer30DaysUsd": 50 }),
    )
    .await;
    runs::create_run(&f.registry, manual()).await.unwrap();
    work(&f, "cat > /dev/null; echo '{\"total_cost_usd\": 1.25}'").await;
    let runs_day = usage(&f, "maxRunsPerDay").await;
    assert_eq!(runs_day["kind"], "hard");
    assert_eq!(runs_day["used"], json!(1.0), "{runs_day}");
    assert_eq!(runs_day["remaining"], json!(4.0));
    assert_eq!(runs_day["limit"], json!(5.0));
    let day = usage(&f, "maxCostPerDayUsd").await;
    assert_eq!(day["kind"], "hard");
    assert_eq!(day["used"], json!(1.25), "{day}");
    assert_eq!(day["remaining"], json!(8.75));
    let month = usage(&f, "maxCostPer30DaysUsd").await;
    assert_eq!(month["kind"], "hard");
    assert_eq!(month["used"], json!(1.25));
    let cap = usage(&f, "budget.maxCostUsd").await;
    assert_eq!(cap["kind"], "estimate", "{cap}");
    let report = runs::budget_report(&f.pool, &f.machine).await.unwrap();
    let report = serde_json::to_value(&report).unwrap();
    assert_eq!(report["source"], "settings");
    assert_eq!(report["limits"][0]["scope"], "project", "{report}");
    assert_eq!(report["limits"][0]["maxRuns"], 5, "{report}");
    // Nothing stored: no limit binds, and the report says so.
    let empty = fixture(agent(json!({}))).await;
    let report = runs::budget_report(&empty.pool, &empty.machine)
        .await
        .unwrap();
    let report = serde_json::to_value(&report).unwrap();
    assert_eq!(report["source"], "none", "{report}");
    assert_eq!(
        report["usage"].as_array().unwrap().len(),
        1,
        "only the per-run cap: {report}"
    );
}

/// The machine's monthly limit of before 11-B binds as an installation
/// limit per calendar month until it is migrated; the limit names it as its
/// source.
#[tokio::test]
async fn s8_the_machine_monthly_limit_is_reported_as_its_source() {
    let mut module = ModuleStatus::on();
    module.machine.monthly_limit_usd = Some(20.0);
    let f = fixture_with(agent(json!({ "budget": { "maxCostUsd": 3 } })), module).await;
    runs::create_run(&f.registry, manual()).await.unwrap();
    let report = runs::budget_report(&f.pool, &f.machine).await.unwrap();
    let report = serde_json::to_value(&report).unwrap();
    assert_eq!(report["source"], "settings", "{report}");
    assert_eq!(report["limits"][0]["scope"], "installation", "{report}");
    assert_eq!(
        report["limits"][0]["source"], "orchestration.monthlyLimitUsd",
        "{report}"
    );
    let month = usage(&f, "maxCostPer30DaysUsd").await;
    assert_eq!(month["used"], json!(3.0), "{month}");
    assert_eq!(month["remaining"], json!(17.0));
}

/// Fix batch RD-4 (12-D observation 1): a run that ended while its ledger
/// row still says `reserved` (an older binary ended it, or it was cancelled
/// before it started) is counted by what its run row says: the cost the
/// runtime reported, or, with none, as unknown at its reservation (never
/// $0.00, U1). Its row no longer reads as a reservation of a run that goes
/// on.
#[tokio::test]
async fn rd4_an_ended_run_with_a_reserved_ledger_row_is_settled_from_its_run() {
    let f = fixture(agent(json!({}))).await;
    set(&f, json!({ "maxCostPerDayUsd": 10, "perRunDefaultUsd": 2 })).await;
    // Queued by this build: its attempt reserved 2.
    let old = runs::create_run(&f.registry, manual()).await.unwrap();
    assert_eq!(old.state, RunState::Queued);
    // An older binary, which knows no ledger, ran it to its end and stored
    // the reported cost on the run only.
    sqlx::query(
        "UPDATE orch_runs SET state = 'completed', started_at = created_at + 1,
             ended_at = created_at + 2, cost_usd = 0.5, cost_kind = 'reported'
         WHERE id = ?1",
    )
    .bind(&old.id)
    .execute(&f.pool)
    .await
    .unwrap();
    // This build cancels another run before it started.
    let cancelled = runs::create_run(&f.registry, manual()).await.unwrap();
    let cancelled = runs::cancel(&f.pool, &cancelled.id, "tester")
        .await
        .unwrap();
    assert_eq!(cancelled.state, RunState::Cancelled);

    let ledger = runs::ledger(&f.pool, &old.id).await.unwrap();
    assert_eq!(ledger.len(), 1, "{ledger:?}");
    assert_eq!(ledger[0].kind, "reported", "{ledger:?}");
    assert_eq!(ledger[0].reported_usd, Some(0.5), "{ledger:?}");
    assert_eq!(ledger[0].reserved_usd, Some(2.0), "{ledger:?}");
    let ledger = runs::ledger(&f.pool, &cancelled.id).await.unwrap();
    assert_eq!(ledger[0].kind, "unknown", "{ledger:?}");
    assert_eq!(ledger[0].reported_usd, None, "{ledger:?}");

    // Used: the reported 0.5 of the first run, and the cancelled run's
    // reservation as unknown cost (2), not the first run's reservation.
    let day = usage(&f, "maxCostPerDayUsd").await;
    assert_eq!(day["used"], json!(2.5), "{day}");
    assert_eq!(day["reservedUsd"], json!(2.0), "{day}");
}

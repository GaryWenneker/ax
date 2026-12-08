//! SPEC-11 slice 11-B (U3, Q11-2, Q11-4, Q11-5; scenario 5): limits per
//! scope and period in the budget settings. Every limit that applies to a
//! run binds it; the narrowest refusing limit is named; periods are calendar
//! periods in UTC; the limits of before 11-B are migrated once; limits that
//! cannot be read fail closed.
//!
//! The module and the limits are read from real settings files (a temporary
//! `~/.ax/config.json` and project `ax.json`), as `ax` reads them.

use ax_orchestrator::runs::{
    self, LimitPeriod, LimitScope, NewRun, OrchestrationLimit, PeriodLimits, RunState,
};
use ax_orchestrator::settings::{ConfigFiles, ModuleSource};
use ax_orchestrator::{AgentDefinition, Registry, Scope};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;

struct Fixture {
    dir: tempfile::TempDir,
    pool: SqlitePool,
    registry: Registry,
    files: ConfigFiles,
}

impl Fixture {
    fn machine_file(&self) -> std::path::PathBuf {
        self.files.machine.clone().unwrap()
    }
    fn project_file(&self) -> std::path::PathBuf {
        self.dir.path().join("project").join("ax.json")
    }
    fn machine(&self) -> ax_orchestrator::settings::MachineSettings {
        self.files.status().machine
    }
}

async fn fixture_with_machine(machine: serde_json::Value) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let root = dir.path().join("project");
    std::fs::create_dir_all(home.join(".ax")).unwrap();
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(home.join(".ax").join("config.json"), machine.to_string()).unwrap();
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
    let files = ConfigFiles::new(Some(&home), Some(&root));
    let registry = Registry::new(global, Some(pool.clone()))
        .with_module(files.clone().shared())
        .with_runtime("mock")
        .with_runtime("mock2");
    for (id, vendor, cost) in [
        ("worker", "mock", Some(3.0)),
        ("other", "mock", Some(3.0)),
        ("elsewhere", "mock2", Some(3.0)),
        ("unbounded", "mock", None),
    ] {
        let mut body = json!({ "id": id, "name": id, "vendor": vendor });
        if let Some(cost) = cost {
            body["budget"] = json!({ "maxCostUsd": cost });
        }
        let definition: AgentDefinition = serde_json::from_value(body).unwrap();
        registry
            .create(Scope::Project, definition, "tester")
            .await
            .unwrap();
        registry.set_enabled(id, true).await.unwrap();
    }
    Fixture {
        dir,
        pool,
        registry,
        files,
    }
}

async fn fixture() -> Fixture {
    fixture_with_machine(json!({ "orchestration": { "enabled": true } })).await
}

fn limit(value: serde_json::Value) -> OrchestrationLimit {
    serde_json::from_value(value).unwrap()
}

async fn set(f: &Fixture, value: serde_json::Value) {
    runs::set_limit(&f.pool, &f.files, &limit(value), "tester")
        .await
        .unwrap();
}

fn run_of(agent: &str) -> NewRun {
    NewRun {
        agent_id: agent.into(),
        prompt: "do it".into(),
        trigger_kind: "manual".into(),
        ..NewRun::default()
    }
}

async fn start(f: &Fixture, new: NewRun) -> runs::Run {
    runs::create_run(&f.registry, new).await.unwrap()
}

/// The reason the run's last move gave.
async fn reason(f: &Fixture, run: &runs::Run) -> String {
    let events = runs::events(&f.pool, &run.id).await.unwrap();
    events.last().unwrap().message.clone()
}

async fn report(f: &Fixture) -> serde_json::Value {
    let report = runs::budget_report(&f.pool, &f.machine()).await.unwrap();
    serde_json::to_value(&report).unwrap()
}

/// The use of the limit of `scope` and `period` with this `key`.
fn usage(report: &serde_json::Value, scope: &str, period: &str, key: &str) -> serde_json::Value {
    report["usage"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["scope"] == scope && entry["period"] == period && entry["key"] == key)
        .cloned()
        .unwrap_or_else(|| panic!("no {scope}/{period}/{key} in {report}"))
}

/// Scenario 5 (AOO-11-05): an agent-scope weekly limit binds that agent's
/// run and not another agent's run; the report (`ax budget`, `ax run
/// budget`, MCP `limits`) lists it with its use.
#[tokio::test]
async fn s5_an_agent_weekly_limit_binds_that_agents_run_and_not_another_agents() {
    let f = fixture().await;
    set(
        &f,
        json!({ "scope": "agent", "target": "worker", "period": "week", "maxCostUsd": 5 }),
    )
    .await;
    // The limit is in the project's ax.json.
    let stored: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(f.project_file()).unwrap()).unwrap();
    assert_eq!(
        stored["budget"]["orchestrationLimits"][0]["target"],
        "worker"
    );
    assert_eq!(start(&f, run_of("worker")).await.state, RunState::Queued);
    let over = start(&f, run_of("worker")).await;
    assert_eq!(over.state, RunState::BudgetExceeded);
    assert_eq!(
        reason(&f, &over).await,
        "agent worker: weekly cost $3.00 used + $3.00 reserve passes $5.00"
    );
    // Another agent is not bound by it.
    assert_eq!(start(&f, run_of("other")).await.state, RunState::Queued);
    let report = report(&f).await;
    let week = usage(&report, "agent", "week", "maxCostUsd");
    assert_eq!(week["target"], "worker", "{week}");
    assert_eq!(week["used"], json!(3.0), "{week}");
    assert_eq!(week["remaining"], json!(2.0), "{week}");
    assert_eq!(week["kind"], "hard");
    assert_eq!(report["source"], "settings");
    assert_eq!(report["limits"][0]["source"], "ax.json", "{report}");
}

/// A schedule-scope limit binds the runs of that schedule only.
#[tokio::test]
async fn a_schedule_limit_binds_the_runs_of_that_schedule() {
    let f = fixture().await;
    set(
        &f,
        json!({ "scope": "schedule", "target": "nightly", "period": "day", "maxRuns": 1 }),
    )
    .await;
    let of = |schedule: &str| NewRun {
        schedule_id: Some(schedule.into()),
        trigger_kind: "schedule".into(),
        ..run_of("worker")
    };
    assert_eq!(start(&f, of("nightly")).await.state, RunState::Queued);
    let over = start(&f, of("nightly")).await;
    assert_eq!(over.state, RunState::BudgetExceeded);
    assert_eq!(
        reason(&f, &over).await,
        "schedule nightly: daily runs: 1 started, the limit is 1"
    );
    assert_eq!(start(&f, of("hourly")).await.state, RunState::Queued);
    assert_eq!(start(&f, run_of("worker")).await.state, RunState::Queued);
}

/// A workflow-scope limit binds the runs of every run of that workflow.
#[tokio::test]
async fn a_workflow_limit_binds_the_runs_of_that_workflow() {
    let f = fixture().await;
    for (id, workflow) in [("wr1", "release"), ("wr2", "release"), ("wr3", "nightly")] {
        sqlx::query(
            "INSERT INTO orch_workflow_runs (id, workflow_id, workflow_version, body, state, created_at)
             VALUES (?1, ?2, 1, '{}', 'running', 0)",
        )
        .bind(id)
        .bind(workflow)
        .execute(&f.pool)
        .await
        .unwrap();
    }
    set(
        &f,
        json!({ "scope": "workflow", "target": "release", "period": "month", "maxCostUsd": 4 }),
    )
    .await;
    let of = |workflow_run: &str| NewRun {
        workflow_run_id: Some(workflow_run.into()),
        trigger_kind: "workflow".into(),
        ..run_of("worker")
    };
    assert_eq!(start(&f, of("wr1")).await.state, RunState::Queued);
    // Another run of the same workflow counts against it.
    let over = start(&f, of("wr2")).await;
    assert_eq!(over.state, RunState::BudgetExceeded);
    assert_eq!(
        reason(&f, &over).await,
        "workflow release: monthly cost $3.00 used + $3.00 reserve passes $4.00"
    );
    assert_eq!(start(&f, of("wr3")).await.state, RunState::Queued);
    assert_eq!(start(&f, run_of("worker")).await.state, RunState::Queued);
}

/// A vendor-scope limit binds the runs of agents on that vendor only.
#[tokio::test]
async fn a_vendor_limit_binds_the_runs_on_that_vendor() {
    let f = fixture().await;
    set(
        &f,
        json!({ "scope": "vendor", "target": "mock2", "period": "week", "maxRuns": 1 }),
    )
    .await;
    assert_eq!(start(&f, run_of("elsewhere")).await.state, RunState::Queued);
    let over = start(&f, run_of("elsewhere")).await;
    assert_eq!(over.state, RunState::BudgetExceeded);
    assert_eq!(
        reason(&f, &over).await,
        "vendor mock2: weekly runs: 1 started, the limit is 1"
    );
    assert_eq!(start(&f, run_of("worker")).await.state, RunState::Queued);
}

/// An installation limit is machine-wide: stored in `~/.ax/config.json`,
/// it binds every run.
#[tokio::test]
async fn an_installation_limit_binds_every_run_and_lives_in_the_machine_config() {
    let f = fixture().await;
    set(
        &f,
        json!({ "scope": "installation", "period": "day", "maxRuns": 2 }),
    )
    .await;
    let machine: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(f.machine_file()).unwrap()).unwrap();
    assert_eq!(
        machine["budget"]["orchestrationLimits"][0]["scope"],
        "installation"
    );
    assert_eq!(machine["orchestration"]["enabled"], true, "kept: {machine}");
    assert!(!f.project_file().exists(), "nothing in ax.json");
    assert_eq!(start(&f, run_of("worker")).await.state, RunState::Queued);
    assert_eq!(start(&f, run_of("elsewhere")).await.state, RunState::Queued);
    let over = start(&f, run_of("other")).await;
    assert_eq!(over.state, RunState::BudgetExceeded);
    assert_eq!(
        reason(&f, &over).await,
        "installation: daily runs: 2 started, the limit is 2"
    );
    let report = report(&f).await;
    assert_eq!(report["limits"][0]["source"], "config.json", "{report}");
}

/// Every limit that applies binds; when several refuse, the narrowest is
/// named.
#[tokio::test]
async fn every_applying_limit_binds_and_the_narrowest_refusal_is_named() {
    let f = fixture().await;
    set(
        &f,
        json!({ "scope": "project", "period": "day", "maxRuns": 1 }),
    )
    .await;
    set(
        &f,
        json!({ "scope": "agent", "target": "worker", "period": "week", "maxRuns": 1 }),
    )
    .await;
    assert_eq!(start(&f, run_of("worker")).await.state, RunState::Queued);
    let over = start(&f, run_of("worker")).await;
    assert_eq!(
        reason(&f, &over).await,
        "agent worker: weekly runs: 1 started, the limit is 1"
    );
    // The project limit binds another agent's run too.
    let other = start(&f, run_of("other")).await;
    assert_eq!(other.state, RunState::BudgetExceeded);
    assert_eq!(
        reason(&f, &other).await,
        "project: daily runs: 1 started, the limit is 1"
    );
}

/// Q11-4: a run of an agent without a cost bound reserves the
/// `perRunDefaultUsd` of the narrowest applying limit that sets one.
#[tokio::test]
async fn the_most_specific_per_run_default_is_reserved() {
    let f = fixture_with_machine(
        json!({ "orchestration": { "enabled": true, "defaultMaxCostUsd": 9 } }),
    )
    .await;
    set(
        &f,
        json!({ "scope": "project", "period": "day", "maxCostUsd": 100, "perRunDefaultUsd": 5 }),
    )
    .await;
    let project = start(&f, run_of("unbounded")).await;
    assert_eq!(project.state, RunState::Queued);
    assert_eq!(reserved(&f, &project).await, Some(5.0));
    set(
        &f,
        json!({ "scope": "agent", "target": "unbounded", "period": "week",
                "perRunDefaultUsd": 2 }),
    )
    .await;
    let agent = start(&f, run_of("unbounded")).await;
    assert_eq!(reserved(&f, &agent).await, Some(2.0));
    let target = runs::BudgetTarget {
        agent_id: "unbounded".into(),
        ..runs::BudgetTarget::default()
    };
    let (usd, from) = runs::per_run_default(&f.pool, &f.machine(), &target)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(usd, 2.0);
    assert_eq!(from, "agent unbounded (week)");
}

async fn reserved(f: &Fixture, run: &runs::Run) -> Option<f64> {
    runs::ledger(&f.pool, &run.id).await.unwrap()[0].reserved_usd
}

/// Moves the stored rows of `run` to just before `at`.
async fn age(f: &Fixture, run: &runs::Run, at: i64) {
    sqlx::query("UPDATE orch_runs SET created_at = ?1 WHERE id = ?2")
        .bind(at - 1)
        .bind(&run.id)
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE orch_budget_ledger SET at = ?1 WHERE run_id = ?2")
        .bind(at - 1)
        .bind(&run.id)
        .execute(&f.pool)
        .await
        .unwrap();
}

/// Spend and runs count in the calendar period that holds now, in UTC: what
/// was stored a millisecond before the period started does not count.
#[tokio::test]
async fn spend_before_the_period_start_does_not_count() {
    for period in ["day", "week", "month"] {
        let f = fixture().await;
        set(
            &f,
            json!({ "scope": "agent", "target": "worker", "period": period,
                    "maxCostUsd": 5, "maxRuns": 1 }),
        )
        .await;
        let first = start(&f, run_of("worker")).await;
        assert_eq!(first.state, RunState::Queued);
        assert_eq!(
            start(&f, run_of("worker")).await.state,
            RunState::BudgetExceeded,
            "{period}"
        );
        let parsed = LimitPeriod::parse(period).unwrap();
        let (period_start, _) = parsed.window(runs::now_ms());
        age(&f, &first, period_start).await;
        let report = report(&f).await;
        let cost = usage(&report, "agent", period, "maxCostUsd");
        assert_eq!(cost["used"], json!(0.0), "{period}: {cost}");
        assert_eq!(cost["periodStart"], json!(period_start), "{period}");
        assert_eq!(
            start(&f, run_of("worker")).await.state,
            RunState::Queued,
            "{period}"
        );
    }
}

/// Approval checks the scoped limits again, in its transaction, and names
/// the limit that refuses.
#[tokio::test]
async fn approval_rechecks_the_scoped_limits() {
    let f = fixture().await;
    set(
        &f,
        json!({ "scope": "agent", "target": "unbounded", "period": "day", "maxCostUsd": 3,
                "perRunDefaultUsd": 2 }),
    )
    .await;
    assert_eq!(start(&f, run_of("unbounded")).await.state, RunState::Queued);
    // Over the limit at once.
    let over = start(&f, run_of("unbounded")).await;
    assert_eq!(over.state, RunState::BudgetExceeded);
    // A run that waits for approval is checked when approved.
    let definition: AgentDefinition = serde_json::from_value(json!({
        "id": "careful", "name": "careful", "vendor": "mock",
        "executionPolicy": { "requiresApproval": true } }))
    .unwrap();
    f.registry
        .create(Scope::Project, definition, "tester")
        .await
        .unwrap();
    f.registry.set_enabled("careful", true).await.unwrap();
    set(
        &f,
        json!({ "scope": "agent", "target": "careful", "period": "day", "maxCostUsd": 1.5,
                "perRunDefaultUsd": 1 }),
    )
    .await;
    // A waiting run reserves nothing yet (11-A D2): both fit when stored.
    let first = start(&f, run_of("careful")).await;
    let second = start(&f, run_of("careful")).await;
    assert_eq!(first.state, RunState::WaitingForApproval);
    assert_eq!(second.state, RunState::WaitingForApproval);
    runs::approve(&f.pool, &first.id, "tester", &f.machine())
        .await
        .unwrap();
    let refused = runs::approve(&f.pool, &second.id, "tester", &f.machine())
        .await
        .unwrap();
    assert_eq!(refused.state, RunState::BudgetExceeded);
    assert_eq!(
        reason(&f, &refused).await,
        "agent careful: daily cost $1.00 used + $1.00 reserve passes $1.50"
    );
}

/// U2: scoped limits that cannot be read fail closed; the report shows the
/// file, the raw value and the error; clearing the scope works.
#[tokio::test]
async fn scoped_limits_that_cannot_be_read_fail_closed_and_can_be_cleared() {
    let f = fixture().await;
    std::fs::write(
        f.project_file(),
        json!({ "budget": { "orchestrationLimits": [
            { "scope": "agent", "target": "worker", "period": "week", "maxCostUsd": "lots" }
        ]}})
        .to_string(),
    )
    .unwrap();
    let run = start(&f, run_of("worker")).await;
    assert_eq!(run.state, RunState::WaitingForApproval);
    assert!(
        reason(&f, &run).await.contains("cannot be read"),
        "{}",
        reason(&f, &run).await
    );
    let refused = runs::approve(&f.pool, &run.id, "tester", &f.machine()).await;
    assert!(refused.is_err(), "{refused:?}");
    let report = report(&f).await;
    assert_eq!(report["source"], "unreadable", "{report}");
    assert_eq!(report["errors"][0]["file"], "ax.json");
    assert!(report["raw"].as_str().unwrap().contains("lots"), "{report}");
    // An installation entry in the project file is refused the same way.
    runs::clear_limits(&f.pool, &f.files, LimitScope::Agent, "tester")
        .await
        .unwrap();
    assert_eq!(report_source(&f).await, "none");
    runs::approve(&f.pool, &run.id, "tester", &f.machine())
        .await
        .unwrap();
    std::fs::write(
        f.machine_file(),
        json!({ "orchestration": { "enabled": true }, "budget": { "orchestrationLimits": 7 }})
            .to_string(),
    )
    .unwrap();
    assert_eq!(
        start(&f, run_of("worker")).await.state,
        RunState::WaitingForApproval
    );
}

async fn report_source(f: &Fixture) -> String {
    report(f).await["source"].as_str().unwrap().to_string()
}

/// Q11-5: the period limits of before 11-B and the machine's monthly limit
/// move once into the budget settings: the day stays a day, 30 days become
/// a calendar month. They bind before the move as after it. Running it
/// again changes nothing; the old project key is left readable.
#[tokio::test]
async fn the_limits_of_before_11b_migrate_once_into_the_budget_settings() {
    let f = fixture_with_machine(
        json!({ "orchestration": { "enabled": true, "monthlyLimitUsd": 50 } }),
    )
    .await;
    runs::set_period_limits(
        &f.pool,
        PeriodLimits {
            max_runs_per_day: Some(1),
            max_cost_per_day_usd: Some(10.0),
            max_cost_per_30_days_usd: Some(40.0),
            per_run_default_usd: Some(2.0),
        },
        "tester",
    )
    .await
    .unwrap();
    // Before the move the old limits bind.
    assert_eq!(start(&f, run_of("worker")).await.state, RunState::Queued);
    let before = start(&f, run_of("worker")).await;
    assert_eq!(
        reason(&f, &before).await,
        "project: daily runs: 1 started, the limit is 1"
    );
    let report_before = report(&f).await;
    let sources: Vec<&str> = report_before["limits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|limit| limit["source"].as_str().unwrap())
        .collect();
    assert_eq!(
        sources,
        [
            "orch_flags.period_limits",
            "orch_flags.period_limits",
            "orchestration.monthlyLimitUsd"
        ]
    );
    let moved = runs::migrate_period_limits(&f.pool, &f.files)
        .await
        .unwrap();
    assert_eq!(moved.machine_monthly_usd, Some(50.0));
    assert_eq!(
        moved.project,
        vec![
            limit(json!({ "scope": "project", "period": "day", "maxRuns": 1,
                          "maxCostUsd": 10, "perRunDefaultUsd": 2 })),
            limit(
                json!({ "scope": "project", "period": "month", "maxCostUsd": 40,
                          "perRunDefaultUsd": 2 })
            ),
        ]
    );
    let machine: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(f.machine_file()).unwrap()).unwrap();
    assert!(
        machine["orchestration"].get("monthlyLimitUsd").is_none(),
        "{machine}"
    );
    assert_eq!(
        machine["budget"]["orchestrationLimits"],
        json!([{ "scope": "installation", "period": "month", "maxCostUsd": 50.0 }])
    );
    // After the move the same limits bind, from the settings.
    let after = start(&f, run_of("worker")).await;
    assert_eq!(
        reason(&f, &after).await,
        "project: daily runs: 1 started, the limit is 1"
    );
    let report_after = report(&f).await;
    let sources: Vec<&str> = report_after["limits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|limit| limit["source"].as_str().unwrap())
        .collect();
    assert_eq!(sources, ["ax.json", "ax.json", "config.json"]);
    // Idempotent.
    let project_text = std::fs::read_to_string(f.project_file()).unwrap();
    let machine_text = std::fs::read_to_string(f.machine_file()).unwrap();
    let again = runs::migrate_period_limits(&f.pool, &f.files)
        .await
        .unwrap();
    assert_eq!(again, runs::LimitsMigration::default());
    assert_eq!(
        std::fs::read_to_string(f.project_file()).unwrap(),
        project_text
    );
    assert_eq!(
        std::fs::read_to_string(f.machine_file()).unwrap(),
        machine_text
    );
    // The old key is left as it was, readable for an older ax.
    let old = runs::period_limits(&f.pool).await.unwrap();
    assert_eq!(old.limits.max_runs_per_day, Some(1));
    let audit = runs::audit_trail(&f.pool, 50).await.unwrap();
    assert_eq!(
        audit
            .iter()
            .filter(|entry| entry.action == "budget.migrate")
            .count(),
        1
    );
}

/// Old limits that cannot be parsed are not moved: they keep failing closed
/// until the project scope is cleared.
#[tokio::test]
async fn unparsable_old_limits_are_not_moved_and_clear_ends_them() {
    let f = fixture().await;
    sqlx::query(
        "INSERT INTO orch_flags (key, value, updated_at) VALUES ('period_limits', 'not json', 1)",
    )
    .execute(&f.pool)
    .await
    .unwrap();
    let moved = runs::migrate_period_limits(&f.pool, &f.files)
        .await
        .unwrap();
    assert!(moved.unreadable.is_some(), "{moved:?}");
    assert_eq!(
        start(&f, run_of("worker")).await.state,
        RunState::WaitingForApproval
    );
    runs::clear_limits(&f.pool, &f.files, LimitScope::Project, "tester")
        .await
        .unwrap();
    assert_eq!(start(&f, run_of("worker")).await.state, RunState::Queued);
}

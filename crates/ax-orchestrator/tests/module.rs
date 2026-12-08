//! The optional module (phase 02 of agent-orchestration-overhaul, SPEC-02):
//! its settings, the gate on every path that can start work, and the
//! transitions when it is switched off and on again.

use ax_orchestrator::exec::{self, Enforced, ExecOptions, ShellRuntime};
use ax_orchestrator::runs::{self, NewRun, PeriodLimits, RunState};
use ax_orchestrator::schedule::{self, Schedule};
use ax_orchestrator::settings::{status_from, transition};
use ax_orchestrator::workflow::{self, Workflow};
use ax_orchestrator::{
    events, Access, AgentDefinition, ConfigFiles, Error, ModuleSource, ModuleStatus, ModuleWatch,
    Registry, Scope, Transition,
};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const ON: &str = r#"{"orchestration":{"enabled":true}}"#;

// ---------------------------------------------------------------------------
// Settings: defaults, precedence, bad values (S1-S4)
// ---------------------------------------------------------------------------

#[test]
fn s1_without_any_setting_the_module_is_off_with_the_documented_defaults() {
    for (machine, project) in [
        (None, None),
        (Some("{}"), None),
        (Some(r#"{"agents":{}}"#), Some("{}")),
        (Some(r#"{"orchestration":{}}"#), None),
        (Some(r#"{"orchestration":null}"#), None),
    ] {
        let status = status_from(machine, project);
        assert!(!status.enabled, "{machine:?} {project:?}");
        assert_eq!(
            status.reason.as_deref(),
            Some("agent orchestration is off on this machine")
        );
        assert!(status.notes.is_empty());
        let m = &status.machine;
        assert!(
            m.auto_start,
            "the service starts by itself once the module is on (SPEC-03 S2)"
        );
        assert_eq!(m.max_concurrency, 1);
        assert_eq!(m.default_runtime, None);
        assert_eq!(m.default_timeout_secs, 900);
        assert_eq!(m.default_max_turns, None);
        assert_eq!(m.default_max_cost_usd, None);
        assert_eq!(m.monthly_limit_usd, None);
        assert_eq!(status.max_concurrency, 1);
    }
}

#[test]
fn s2_the_machine_decides_and_a_project_can_only_restrict() {
    let off = r#"{"orchestration":{"enabled":false}}"#;
    // A project cannot switch on what the machine has off.
    assert!(!status_from(Some(off), Some(ON)).enabled);
    assert!(!status_from(None, Some(ON)).enabled);
    // The machine on, the project silent or saying yes: on.
    assert!(status_from(Some(ON), None).enabled);
    assert!(status_from(Some(ON), Some(ON)).enabled);
    // The project says no: off, with the project named.
    let status = status_from(Some(ON), Some(off));
    assert!(!status.enabled);
    assert_eq!(
        status.reason.as_deref(),
        Some("agent orchestration is off for this project")
    );
    // Concurrency: the project lowers, never raises.
    let machine = r#"{"orchestration":{"enabled":true,"maxConcurrency":4}}"#;
    let lower = r#"{"orchestration":{"maxConcurrency":2}}"#;
    let higher = r#"{"orchestration":{"maxConcurrency":16}}"#;
    assert_eq!(status_from(Some(machine), None).max_concurrency, 4);
    assert_eq!(status_from(Some(machine), Some(lower)).max_concurrency, 2);
    assert_eq!(status_from(Some(machine), Some(higher)).max_concurrency, 4);
}

#[test]
fn s3_every_machine_setting_is_read() {
    let text = json!({ "orchestration": {
        "enabled": true, "enabledAt": 1_700_000_000_000_i64, "autoStart": false,
        "maxConcurrency": 3, "defaultRuntime": "claude", "defaultTimeoutSecs": 120,
        "defaultMaxTurns": 25, "defaultMaxCostUsd": 1.5, "monthlyLimitUsd": 200.0,
        "somethingElse": "kept by the writer, ignored here"
    }})
    .to_string();
    let status = status_from(Some(&text), None);
    assert!(
        status.enabled && status.notes.is_empty(),
        "{:?}",
        status.notes
    );
    let m = status.machine;
    assert_eq!(m.enabled_at, Some(1_700_000_000_000));
    assert!(!m.auto_start);
    assert_eq!(m.max_concurrency, 3);
    assert_eq!(m.default_runtime.as_deref(), Some("claude"));
    assert_eq!(m.default_timeout_secs, 120);
    assert_eq!(m.default_max_turns, Some(25));
    assert_eq!(m.default_max_cost_usd, Some(1.5));
    assert_eq!(m.monthly_limit_usd, Some(200.0));
}

#[test]
fn s4_a_bad_value_is_named_and_never_widens_anything() {
    // A bad master switch is off.
    let status = status_from(Some(r#"{"orchestration":{"enabled":"yes"}}"#), None);
    assert!(!status.enabled);
    assert!(status.notes[0].contains("orchestration.enabled"));
    // Broken files: off.
    assert!(!status_from(Some("{not json"), None).enabled);
    assert!(!status_from(Some(ON), Some("[1")).enabled);
    assert!(!status_from(Some(r#"{"orchestration":7}"#), None).enabled);
    // Bad optional values fall back to the default, each named.
    let text = json!({ "orchestration": {
        "enabled": true, "maxConcurrency": 0, "defaultRuntime": "cursor",
        "defaultTimeoutSecs": 5, "defaultMaxTurns": -1, "defaultMaxCostUsd": "lots",
        "monthlyLimitUsd": 0, "autoStart": "yes"
    }})
    .to_string();
    let status = status_from(Some(&text), None);
    assert!(status.enabled);
    assert_eq!(status.notes.len(), 7, "{:?}", status.notes);
    assert_eq!(status.machine.max_concurrency, 1);
    assert_eq!(status.machine.default_runtime, None);
    assert_eq!(status.machine.default_timeout_secs, 900);
    assert!(status.machine.auto_start, "a bad value keeps the default");
    // An unreadable project limit restricts most: one at a time.
    let machine = r#"{"orchestration":{"enabled":true,"maxConcurrency":8}}"#;
    let status = status_from(
        Some(machine),
        Some(r#"{"orchestration":{"maxConcurrency":"x"}}"#),
    );
    assert_eq!(status.max_concurrency, 1);
    // A project switch that is not a boolean is off.
    assert!(!status_from(Some(ON), Some(r#"{"orchestration":{"enabled":1}}"#)).enabled);
}

#[test]
fn s5_off_allows_reading_and_stopping_only() {
    let off = ModuleStatus::off("test");
    assert!(off.require(Access::Read).is_ok());
    assert!(off.require(Access::Shutdown).is_ok());
    assert!(matches!(
        off.require(Access::Author),
        Err(Error::Disabled(_))
    ));
    let refused = off.require(Access::Execute).unwrap_err().to_string();
    assert!(refused.contains("Settings > Optional modules"), "{refused}");
    let on = ModuleStatus::on();
    for access in [
        Access::Read,
        Access::Shutdown,
        Access::Author,
        Access::Execute,
    ] {
        assert!(on.require(access).is_ok());
    }
}

#[test]
fn s6_transitions_and_the_watch_report_each_change_once() {
    let off = ModuleStatus::off("x");
    let on = ModuleStatus::on();
    assert_eq!(transition(&off, &on), Transition::Enabled);
    assert!(matches!(transition(&on, &off), Transition::Disabled(_)));
    assert_eq!(transition(&on, &on), Transition::None);
    assert_eq!(transition(&off, &off), Transition::None);
    let mut more = ModuleStatus::on();
    more.machine.max_concurrency = 3;
    more.max_concurrency = 3;
    assert_eq!(transition(&on, &more), Transition::Reconfigured);

    let dir = tempfile::tempdir().unwrap();
    let files = ConfigFiles::new(Some(dir.path()), None);
    let mut watch = ModuleWatch::new(Arc::new(files));
    assert!(!watch.current().enabled);
    assert_eq!(watch.observe(), Transition::None);
    write_machine(dir.path(), ON);
    assert_eq!(watch.observe(), Transition::Enabled);
    assert_eq!(watch.observe(), Transition::None);
    write_machine(dir.path(), r#"{"orchestration":{"enabled":false}}"#);
    assert!(matches!(watch.observe(), Transition::Disabled(_)));
}

#[test]
fn s7_config_files_are_read_again_for_every_check() {
    let home = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let files = ConfigFiles::new(Some(home.path()), Some(project.path()));
    assert!(!files.status().enabled);
    write_machine(home.path(), ON);
    assert!(files.status().enabled);
    std::fs::write(
        project.path().join("ax.json"),
        r#"{"orchestration":{"enabled":false}}"#,
    )
    .unwrap();
    assert!(!files.status().enabled);
}

// ---------------------------------------------------------------------------
// The gate on every execution path (S8-S12)
// ---------------------------------------------------------------------------

/// A module switch a test flips.
#[derive(Debug, Clone)]
struct Switch(Arc<std::sync::Mutex<ModuleStatus>>);

impl Switch {
    fn new(on: bool) -> Self {
        Self(Arc::new(std::sync::Mutex::new(if on {
            ModuleStatus::on()
        } else {
            ModuleStatus::off("turned off by the test")
        })))
    }
    fn set(&self, status: ModuleStatus) {
        *self.0.lock().unwrap() = status;
    }
}

impl ModuleSource for Switch {
    fn status(&self) -> ModuleStatus {
        self.0.lock().unwrap().clone()
    }
}

struct Fixture {
    dir: tempfile::TempDir,
    pool: SqlitePool,
    registry: Registry,
    switch: Switch,
}

async fn open(path: PathBuf) -> SqlitePool {
    SqlitePoolOptions::new()
        .connect_with(
            SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal),
        )
        .await
        .unwrap()
}

/// A project with an enabled agent `worker` (vendor `mock`, every permission),
/// a cron schedule for it and a one-node workflow, all made while the module is on.
async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(dir.path().join("ax.db")).await;
    let switch = Switch::new(true);
    let registry = Registry::new(open(dir.path().join("global.db")).await, Some(pool.clone()))
        .with_module(Arc::new(switch.clone()))
        .with_runtime("mock");
    let definition: AgentDefinition = serde_json::from_value(json!({
        "id": "worker", "name": "Worker", "vendor": "mock",
        "permissions": { "filesystem": "write", "network": "any", "gitCommit": true,
                         "gitPush": true, "deploy": true }, "grants": { "git": "unenforced-accepted", "deploy": "unenforced-accepted" } }))
    .unwrap();
    registry
        .create(Scope::Project, definition, "gary")
        .await
        .unwrap();
    registry.set_enabled("worker", true).await.unwrap();
    let every: Schedule = serde_json::from_value(json!({ "id": "nightly", "agent": "worker",
        "trigger": { "kind": "cron", "expression": "* * * * *" } }))
    .unwrap();
    schedule::save(&registry, every, "gary").await.unwrap();
    schedule::set_enabled(&registry, "nightly", true, "gary")
        .await
        .unwrap();
    let flow: Workflow = serde_json::from_value(json!({ "id": "flow", "name": "Flow",
        "nodes": [{ "id": "only", "kind": "agent", "prompt": "go", "agent": "worker" }] }))
    .unwrap();
    workflow::save(&registry, flow, "gary").await.unwrap();
    Fixture {
        dir,
        pool,
        registry,
        switch,
    }
}

fn manual() -> NewRun {
    NewRun {
        agent_id: "worker".into(),
        prompt: "do it".into(),
        trigger_kind: "manual".into(),
        ..NewRun::default()
    }
}

fn options(f: &Fixture) -> ExecOptions {
    ExecOptions {
        poll: Duration::from_millis(50),
        ..ExecOptions::local(f.dir.path(), true)
    }
}

fn shell(script: &str) -> ShellRuntime {
    ShellRuntime {
        vendor: "mock".into(),
        script: script.into(),
        enforced: Enforced::default(),
    }
}

async fn run_count(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM orch_runs")
        .fetch_one(pool)
        .await
        .unwrap()
}

fn disabled<T: std::fmt::Debug>(result: ax_orchestrator::Result<T>) -> bool {
    matches!(result, Err(Error::Disabled(_)))
}

#[tokio::test]
async fn s8_off_every_path_that_starts_work_is_refused_and_queues_nothing() {
    let f = fixture().await;
    f.switch.set(ModuleStatus::off("turned off by the test"));
    assert!(disabled(runs::create_run(&f.registry, manual()).await));
    assert!(disabled(
        schedule::trigger_now(&f.registry, "nightly", "gary").await
    ));
    assert!(disabled(schedule::fire_startup(&f.registry).await));
    assert!(disabled(
        schedule::tick(&f.registry, runs::now_ms() + 3_600_000).await
    ));
    events::emit(
        &f.pool,
        events::NewEvent {
            r#type: "spec.updated".into(),
            source: "test".into(),
            payload: json!({}),
            dedupe_key: None,
            causation_run: None,
        },
    )
    .await
    .unwrap();
    assert!(disabled(events::process(&f.registry).await));
    assert!(disabled(
        workflow::start(&f.registry, "flow", "", "gary").await
    ));
    assert!(disabled(workflow::advance_all(&f.registry).await));
    assert!(disabled(
        workflow::approve_node(&f.registry, "none", "only", "gary").await
    ));
    assert!(disabled(
        runs::replay(&f.registry, "none", "original", None, "gary").await
    ));
    assert!(disabled(
        exec::work_once(&f.registry, &options(&f), Some(&shell("echo ran"))).await
    ));
    assert_eq!(run_count(&f.pool).await, 0, "nothing was queued");
}

#[tokio::test]
async fn s9_a_registry_without_a_module_setting_is_off_and_creates_no_table() {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(dir.path().join("ax.db")).await;
    let registry = Registry::new(open(dir.path().join("global.db")).await, Some(pool.clone()));
    assert!(!registry.module().enabled);
    assert!(disabled(runs::create_run(&registry, manual()).await));
    assert!(disabled(schedule::tick(&registry, runs::now_ms()).await));
    assert!(disabled(events::process(&registry).await));
    let tables: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name LIKE 'orch_%'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(tables, 0, "an off module touches no orchestration table");
    assert!(!ax_orchestrator::has_tables(&pool).await.unwrap());
    // Stopping on an empty store writes nothing either.
    let report = runs::stop_for_disable(&pool, "off").await.unwrap();
    assert!(report.cancelled.is_empty() && report.stopping.is_empty());
}

#[tokio::test]
async fn s10_a_queued_run_is_not_claimed_once_the_module_is_off() {
    let f = fixture().await;
    let run = runs::create_run(&f.registry, manual()).await.unwrap();
    assert_eq!(run.state, RunState::Queued);
    f.switch.set(ModuleStatus::off("turned off by the test"));
    assert!(disabled(
        exec::work_once(&f.registry, &options(&f), Some(&shell("echo ran"))).await
    ));
    // A claim made before the switch is not executed either.
    f.switch.set(ModuleStatus::on());
    let claimed = runs::claim(&f.pool, &run.id, "w", 30_000).await.unwrap();
    f.switch.set(ModuleStatus::off("turned off by the test"));
    let done = exec::execute(&f.registry, claimed, &shell("echo ran"), &options(&f))
        .await
        .unwrap();
    assert_eq!(done.state, RunState::Failed);
    assert!(done.error.as_deref().unwrap_or("").contains("blocked"));
    assert!(done.output.is_none(), "the runtime never started");
}

#[tokio::test]
async fn s11_turning_the_module_off_stops_a_running_run_and_queues_no_retry() {
    let f = fixture().await;
    // An agent that would retry after a failure.
    add_agent(&f, json!({ "maxRetries": 3 })).await;
    let run = runs::create_run(
        &f.registry,
        NewRun {
            agent_id: "extra".into(),
            ..manual()
        },
    )
    .await
    .unwrap();
    let (registry, opts) = (f.registry.clone(), options(&f));
    let worker =
        tokio::spawn(
            async move { exec::work_once(&registry, &opts, Some(&shell("sleep 30"))).await },
        );
    wait_for(&f.pool, &run.id, RunState::Running).await;
    let started = std::time::Instant::now();
    f.switch.set(ModuleStatus::off("turned off by the test"));
    let done = worker.await.unwrap().unwrap().unwrap();
    assert_eq!(done.state, RunState::Cancelled);
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "stopped within a few seconds"
    );
    let history: Vec<String> = runs::events(&f.pool, &run.id)
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.to)
        .collect();
    assert!(
        history.ends_with(&["cancelling".into(), "cancelled".into()]),
        "{history:?}"
    );
    assert_eq!(run_count(&f.pool).await, 1, "no retry and nothing deleted");
}

#[tokio::test]
async fn s12_stop_for_disable_cancels_waiting_runs_and_asks_running_ones_to_stop() {
    let f = fixture().await;
    let queued = runs::create_run(&f.registry, manual()).await.unwrap();
    add_agent(&f, json!({ "requiresApproval": true })).await;
    let waiting = runs::create_run(
        &f.registry,
        NewRun {
            agent_id: "extra".into(),
            ..manual()
        },
    )
    .await
    .unwrap();
    assert_eq!(waiting.state, RunState::WaitingForApproval);
    let running = runs::claim(&f.pool, &queued.id, "w", 30_000).await.unwrap();
    runs::transition_fenced(
        &f.pool,
        &runs::Fence::of(&running).unwrap(),
        RunState::Running,
        "started",
    )
    .await
    .unwrap();
    let before = run_count(&f.pool).await;
    let report = runs::stop_for_disable(&f.pool, "turned off").await.unwrap();
    assert_eq!(report.cancelled, vec![waiting.id.clone()]);
    assert_eq!(report.stopping, vec![queued.id.clone()]);
    assert_eq!(
        runs::get_run(&f.pool, &queued.id).await.unwrap().state,
        RunState::Cancelling
    );
    assert_eq!(
        runs::get_run(&f.pool, &waiting.id).await.unwrap().state,
        RunState::Cancelled
    );
    assert_eq!(run_count(&f.pool).await, before, "every run row stays");
    let audited: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM orch_audit WHERE action = 'module.disabled'")
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(audited, 1);
}

// ---------------------------------------------------------------------------
// Settings that change how runs start (S13-S16)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn s13_a_run_queued_before_the_module_was_last_turned_on_is_not_started() {
    let f = fixture().await;
    let old = runs::create_run(&f.registry, manual()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(5)).await;
    let mut on = ModuleStatus::on();
    on.machine.enabled_at = Some(runs::now_ms());
    on.enabled_at = on.machine.enabled_at;
    f.switch.set(on);
    assert!(
        exec::work_once(&f.registry, &options(&f), Some(&shell("echo ran")))
            .await
            .unwrap()
            .is_none()
    );
    let old = runs::get_run(&f.pool, &old.id).await.unwrap();
    assert_eq!(old.state, RunState::Cancelled);
    // A run queued after that starts normally.
    runs::create_run(&f.registry, manual()).await.unwrap();
    let done = exec::work_once(&f.registry, &options(&f), Some(&shell("echo ran")))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(done.state, RunState::Completed);
}

#[tokio::test]
async fn s14_the_maximum_concurrency_counts_every_active_run() {
    let f = fixture().await;
    let first = runs::create_run(&f.registry, manual()).await.unwrap();
    runs::create_run(&f.registry, manual()).await.unwrap();
    runs::claim(&f.pool, &first.id, "elsewhere", 60_000)
        .await
        .unwrap();
    // One active run and a maximum of one: nothing more is claimed.
    assert!(
        exec::work_once(&f.registry, &options(&f), Some(&shell("echo ran")))
            .await
            .unwrap()
            .is_none()
    );
    let mut two = ModuleStatus::on();
    two.machine.max_concurrency = 2;
    two.max_concurrency = 2;
    f.switch.set(two);
    let done = exec::work_once(&f.registry, &options(&f), Some(&shell("echo ran")))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(done.state, RunState::Completed);
}

#[tokio::test]
async fn s15_the_default_runtime_applies_to_an_agent_without_a_vendor() {
    let f = fixture().await;
    let definition: AgentDefinition =
        serde_json::from_value(json!({ "id": "plain", "name": "Plain" })).unwrap();
    f.registry
        .create(Scope::Project, definition, "gary")
        .await
        .unwrap();
    f.registry.set_enabled("plain", true).await.unwrap();
    let new = || NewRun {
        agent_id: "plain".into(),
        trigger_kind: "manual".into(),
        ..NewRun::default()
    };
    // SPEC-05 X5: with no vendor and no default, no runtime can take it.
    let refused = runs::create_run(&f.registry, new()).await.unwrap_err();
    assert!(
        matches!(refused, ax_orchestrator::Error::NoRuntime(_)),
        "{refused}"
    );
    let mut with_default = ModuleStatus::on();
    with_default.machine.default_runtime = Some("claude".into());
    f.switch.set(with_default);
    let run = runs::create_run(&f.registry, new()).await.unwrap();
    assert_eq!(run.vendor.as_deref(), Some("claude"));
    // An agent's own vendor wins over the default.
    let own = runs::create_run(&f.registry, manual()).await.unwrap();
    assert_eq!(own.vendor.as_deref(), Some("mock"));
}

#[tokio::test]
async fn s16_budget_defaults_bound_runs_of_agents_that_set_none() {
    let f = fixture().await;
    // A machine 30-day limit with no per-run default: the cost cannot be bounded.
    let mut limit_only = ModuleStatus::on();
    limit_only.machine.monthly_limit_usd = Some(10.0);
    f.switch.set(limit_only.clone());
    let run = runs::create_run(&f.registry, manual()).await.unwrap();
    assert_eq!(run.state, RunState::WaitingForApproval);
    // With a per-run default the run reserves it and is queued.
    let mut both = limit_only.clone();
    both.machine.default_max_cost_usd = Some(4.0);
    f.switch.set(both);
    let run = runs::create_run(&f.registry, manual()).await.unwrap();
    assert_eq!(run.state, RunState::Queued);
    let reserved: Option<f64> =
        sqlx::query_scalar("SELECT reserved_usd FROM orch_runs WHERE id = ?1")
            .bind(&run.id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(reserved, Some(4.0));
    // 4 + 4 = 8 fits under 10; the third reservation passes the limit.
    assert_eq!(
        runs::create_run(&f.registry, manual()).await.unwrap().state,
        RunState::Queued
    );
    assert_eq!(
        runs::create_run(&f.registry, manual()).await.unwrap().state,
        RunState::BudgetExceeded
    );
    // Since 11-B every limit that applies binds (SPEC-11 U3): a project's own
    // limits no longer replace the machine's monthly limit, which binds as an
    // installation limit.
    runs::set_period_limits(
        &f.pool,
        PeriodLimits {
            max_cost_per_30_days_usd: Some(1_000.0),
            ..PeriodLimits::default()
        },
        "gary",
    )
    .await
    .unwrap();
    let over = runs::create_run(&f.registry, manual()).await.unwrap();
    assert_eq!(over.state, RunState::BudgetExceeded);
    let events = runs::events(&f.pool, &over.id).await.unwrap();
    assert!(
        events
            .last()
            .unwrap()
            .message
            .starts_with("installation: monthly cost"),
        "{events:?}"
    );
}

#[tokio::test]
async fn s17_the_default_turn_limit_reaches_the_runtime_of_an_agent_without_one() {
    let f = fixture().await;
    let mut turns = ModuleStatus::on();
    turns.machine.default_max_turns = Some(7);
    f.switch.set(turns);
    runs::create_run(&f.registry, manual()).await.unwrap();
    let done = exec::work_once(&f.registry, &options(&f), Some(&shell("echo ran")))
        .await
        .unwrap()
        .unwrap();
    let snapshot: String = sqlx::query_scalar("SELECT snapshot FROM orch_runs WHERE id = ?1")
        .bind(&done.id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    let snapshot: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    assert_eq!(
        snapshot.pointer("/agent/budget/maxTurns"),
        Some(&json!(7)),
        "{snapshot}"
    );
}

/// A second enabled agent `extra` with every permission and this execution policy.
async fn add_agent(f: &Fixture, policy: serde_json::Value) {
    let definition: AgentDefinition = serde_json::from_value(json!({
        "id": "extra", "name": "Extra", "vendor": "mock", "executionPolicy": policy,
        "permissions": { "filesystem": "write", "network": "any", "gitCommit": true,
                         "gitPush": true, "deploy": true }, "grants": { "git": "unenforced-accepted", "deploy": "unenforced-accepted" } }))
    .unwrap();
    f.registry
        .create(Scope::Project, definition, "gary")
        .await
        .unwrap();
    f.registry.set_enabled("extra", true).await.unwrap();
}

// ---------------------------------------------------------------------------
// Review round 1 (EVIDENCE-02): r1, r3-r6 fail on 02b1e899 (r3 and r4 by
// needing new APIs); r2 adds the missing test of an existing guard
// ---------------------------------------------------------------------------

#[tokio::test]
async fn r1_a_run_already_cancelling_when_the_module_poll_sees_off_ends_cancelled() {
    let f = fixture().await;
    let run = runs::create_run(&f.registry, manual()).await.unwrap();
    // A poll of 2 s makes every poll a module poll, ahead of the state check.
    let opts = ExecOptions {
        poll: Duration::from_millis(2000),
        ..options(&f)
    };
    let registry = f.registry.clone();
    let worker =
        tokio::spawn(
            async move { exec::work_once(&registry, &opts, Some(&shell("sleep 30"))).await },
        );
    wait_for(&f.pool, &run.id, RunState::Running).await;
    f.switch.set(ModuleStatus::off("turned off by the test"));
    // A host saw the switch first.
    runs::stop_for_disable(&f.pool, "turned off").await.unwrap();
    let done = worker.await.unwrap().expect("no error").unwrap();
    assert_eq!(done.state, RunState::Cancelled);
}

#[tokio::test]
async fn r2_a_run_that_fails_while_the_module_is_off_is_not_retried() {
    let f = fixture().await;
    add_agent(&f, json!({ "maxRetries": 3 })).await;
    let run = runs::create_run(
        &f.registry,
        NewRun {
            agent_id: "extra".into(),
            ..manual()
        },
    )
    .await
    .unwrap();
    let (registry, opts) = (f.registry.clone(), options(&f));
    let worker = tokio::spawn(async move {
        exec::work_once(&registry, &opts, Some(&shell("sleep 0.6; exit 1"))).await
    });
    wait_for(&f.pool, &run.id, RunState::Running).await;
    f.switch.set(ModuleStatus::off("turned off by the test"));
    let done = worker.await.unwrap().unwrap().unwrap();
    assert_eq!(
        done.state,
        RunState::Failed,
        "it ended on its own before the module poll"
    );
    assert_eq!(
        runs::get_run(&f.pool, &run.id).await.unwrap().state,
        RunState::Failed
    );
}

#[tokio::test]
async fn r3_a_run_a_person_retries_after_switching_on_is_started() {
    let f = fixture().await;
    runs::create_run(&f.registry, manual()).await.unwrap();
    let failed = exec::work_once(&f.registry, &options(&f), Some(&shell("exit 1")))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(failed.state, RunState::Failed);
    tokio::time::sleep(Duration::from_millis(5)).await;
    let mut on = ModuleStatus::on();
    on.enabled_at = Some(runs::now_ms());
    f.switch.set(on);
    tokio::time::sleep(Duration::from_millis(5)).await;
    runs::retry_run(&f.registry, &failed.id, "gary")
        .await
        .unwrap();
    let done = exec::work_once(&f.registry, &options(&f), Some(&shell("echo ran")))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(done.id, failed.id);
    assert_eq!(done.state, RunState::Completed);
}

#[tokio::test]
async fn r4_two_claims_at_once_never_pass_the_project_maximum() {
    let f = fixture().await;
    for _ in 0..4 {
        runs::create_run(&f.registry, manual()).await.unwrap();
    }
    let claims = (0..4).map(|n| {
        let pool = f.pool.clone();
        tokio::spawn(async move {
            runs::claim_next_within(&pool, &format!("w{n}"), 60_000, Some(1))
                .await
                .unwrap()
        })
    });
    let mut won = 0;
    for claim in claims {
        if claim.await.unwrap().is_some() {
            won += 1;
        }
    }
    assert_eq!(won, 1);
    assert_eq!(runs::active_count(&f.pool).await.unwrap(), 1);
    // A specific claim at the limit says so and leaves the run queued.
    let queued: String =
        sqlx::query_scalar("SELECT id FROM orch_runs WHERE state = 'queued' LIMIT 1")
            .fetch_one(&f.pool)
            .await
            .unwrap();
    let refused = runs::claim_within(&f.pool, &queued, "w", 60_000, Some(1)).await;
    assert!(matches!(refused, Err(Error::AtCapacity(_))), "{refused:?}");
}

#[tokio::test]
async fn r5_cleared_project_limits_fall_back_to_the_machine_default() {
    let f = fixture().await;
    let mut limit = ModuleStatus::on();
    limit.machine.monthly_limit_usd = Some(10.0);
    f.switch.set(limit);
    runs::set_period_limits(&f.pool, PeriodLimits::default(), "gary")
        .await
        .unwrap();
    let run = runs::create_run(&f.registry, manual()).await.unwrap();
    assert_eq!(
        run.state,
        RunState::WaitingForApproval,
        "the machine limit binds"
    );
}

#[tokio::test]
async fn r6_a_workflow_waits_instead_of_failing_when_the_module_goes_off() {
    let f = fixture().await;
    let flow: Workflow = serde_json::from_value(json!({ "id": "two", "name": "Two", "nodes": [
        { "id": "a", "kind": "agent", "prompt": "go", "agent": "worker" },
        { "id": "b", "kind": "agent", "prompt": "go", "agent": "worker", "needs": ["a"] }
    ]}))
    .unwrap();
    workflow::save(&f.registry, flow, "gary").await.unwrap();
    let started = workflow::start(&f.registry, "two", "", "gary")
        .await
        .unwrap();
    exec::work_once(&f.registry, &options(&f), Some(&shell("echo ran")))
        .await
        .unwrap()
        .unwrap();
    f.switch.set(ModuleStatus::off("turned off by the test"));
    let now = workflow::advance(&f.registry, &started.id).await.unwrap();
    assert_eq!(now.state, "running", "{now:?}");
    let b = now.nodes.iter().find(|n| n.node == "b").unwrap();
    assert_eq!(b.state, "pending");
    // Back on, it moves on.
    f.switch.set(ModuleStatus::on());
    let next = workflow::advance(&f.registry, &started.id).await.unwrap();
    assert_eq!(
        next.nodes.iter().find(|n| n.node == "b").unwrap().state,
        "running"
    );
}

async fn wait_for(pool: &SqlitePool, id: &str, state: RunState) {
    for _ in 0..200 {
        if runs::get_run(pool, id).await.unwrap().state == state {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("run {id} never reached {state:?}");
}

fn write_machine(home: &Path, text: &str) {
    std::fs::create_dir_all(home.join(".ax")).unwrap();
    std::fs::write(home.join(".ax").join("config.json"), text).unwrap();
}

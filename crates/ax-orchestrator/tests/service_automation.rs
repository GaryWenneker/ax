//! SPEC-09 slice 09-E, through the orchestration service as a host runs it
//! (the [`Supervisor`] with its components, not `tick` or `process` called
//! by the test), with the module read from the config file:
//!
//! - scenario 10 (U7): a scheduled run blocked by the period limit, by
//!   approval or by a disabled agent states its reason as the schedule's
//!   `lastFire`;
//! - scenario 11 (U8, AOO-09-06): with the service leading, a due schedule
//!   and a waiting event, switching the module off in the config creates no
//!   run within one component tick (2 s); switching it on again does not
//!   replay an event older than `maxAgeSecs` and emits no source event for a
//!   change made while it was off.

use ax_orchestrator::events::{self, NewEvent};
use ax_orchestrator::runs::{self, PeriodLimits, RunState};
use ax_orchestrator::schedule::{self, LastFire, Schedule};
use ax_orchestrator::service::{ServiceOptions, ServiceState, Supervisor};
use ax_orchestrator::settings::ConfigFiles;
use ax_orchestrator::{AgentDefinition, Registry, Scope};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ax_orchestrator::exec::{Enforced, ShellRuntime};

struct Fixture {
    dir: tempfile::TempDir,
    /// The ax home whose `.ax/config.json` switches the module.
    home: tempfile::TempDir,
    pool: SqlitePool,
    global: SqlitePool,
}

async fn open(path: PathBuf) -> SqlitePool {
    SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal)
                .busy_timeout(Duration::from_secs(10)),
        )
        .await
        .unwrap()
}

impl Fixture {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".ax")).unwrap();
        let pool = open(dir.path().join("ax.db")).await;
        let global = open(dir.path().join("global.db")).await;
        let f = Self {
            dir,
            home,
            pool,
            global,
        };
        f.config(true, 1_000);
        f
    }

    /// Write the machine config: the module on or off, switched on last at
    /// `enabled_at`, as `ax settings set orchestration.enabled=...` leaves it.
    fn config(&self, enabled: bool, enabled_at: i64) {
        let body = json!({ "orchestration": {
            "enabled": enabled, "enabledAt": enabled_at, "maxConcurrency": 2 } });
        std::fs::write(
            self.home.path().join(".ax").join("config.json"),
            body.to_string(),
        )
        .unwrap();
    }

    /// A registry as a host opens it: the module is read from the config
    /// files for every check.
    fn registry(&self) -> Registry {
        Registry::new(self.global.clone(), Some(self.pool.clone()))
            .with_module(ConfigFiles::new(Some(self.home.path()), Some(self.dir.path())).shared())
            .with_runtime("mock")
    }

    fn options(&self) -> ServiceOptions {
        let mut options = ServiceOptions::new(self.dir.path().to_path_buf(), "test");
        options.tick = Duration::from_millis(100);
        options.component_every = Duration::from_millis(100);
        options.lease = Duration::from_millis(1500);
        options.shutdown_grace = Duration::from_millis(500);
        options.max_backoff = Duration::from_millis(400);
        options.runtime = Some(Arc::new(ShellRuntime {
            vendor: "mock".into(),
            script: "echo ran".into(),
            enforced: Enforced::default(),
        }));
        options.exec.poll = Duration::from_millis(50);
        options.exec.lease = Duration::from_millis(900);
        options.exec.kill_grace = Duration::from_millis(300);
        options.exec.worktrees = false;
        options
    }

    /// An agent; `extra` adds fields to its definition.
    async fn agent(&self, id: &str, enabled: bool, extra: serde_json::Value) {
        let mut body = json!({
            "id": id, "name": id, "vendor": "mock",
            "permissions": { "filesystem": "write", "network": "any" } });
        for (key, value) in extra.as_object().cloned().unwrap_or_default() {
            body[key] = value;
        }
        let definition: AgentDefinition = serde_json::from_value(body).unwrap();
        let registry = self.registry();
        registry
            .create(Scope::Project, definition, "gary")
            .await
            .unwrap();
        if enabled {
            registry.set_enabled(id, true).await.unwrap();
        }
    }

    /// Save and resume a schedule.
    async fn schedule(&self, body: serde_json::Value) {
        let schedule: Schedule = serde_json::from_value(body).unwrap();
        let id = schedule.id.clone();
        let registry = self.registry();
        schedule::save(&registry, schedule, "gary").await.unwrap();
        schedule::set_enabled(&registry, &id, true, "gary")
            .await
            .unwrap();
    }

    /// A schedule of `agent` that is due 300 ms from now.
    async fn due_soon(&self, id: &str, agent: &str) {
        self.schedule(json!({ "id": id, "agent": agent,
            "trigger": { "kind": "once", "at": runs::now_ms() + 300 } }))
            .await;
    }

    async fn count(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_string()))
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    async fn last_fire(&self, id: &str) -> Option<LastFire> {
        schedule::get(&self.pool, id).await.unwrap().last_fire
    }
}

async fn until<F: Fn() -> Fut, Fut: std::future::Future<Output = bool>>(what: &str, f: F) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if f().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("timed out waiting for {what}");
}

/// Start the service and wait for the schedule's first fire attempt.
async fn fired(f: &Fixture, id: &str) -> LastFire {
    let supervisor = Supervisor::start(f.registry(), f.options());
    until("the schedule's last fire", || async {
        f.last_fire(id).await.is_some()
    })
    .await;
    supervisor.stop().await;
    f.last_fire(id).await.unwrap()
}

// ---------------------------------------------------------------------------
// Scenario 10 (U7)

#[tokio::test]
async fn s10_a_scheduled_run_over_the_period_limit_states_the_limit_on_the_schedule() {
    let f = Fixture::new().await;
    f.agent("worker", true, json!({})).await;
    runs::set_period_limits(
        &f.pool,
        PeriodLimits {
            max_runs_per_day: Some(1),
            ..PeriodLimits::default()
        },
        "gary",
    )
    .await
    .unwrap();
    // Today's one run is used up already.
    sqlx::query(
        "INSERT INTO orch_runs (id, agent_id, state, trigger_kind, created_at)
         VALUES ('earlier', 'worker', 'completed', 'manual', ?1)",
    )
    .bind(runs::now_ms())
    .execute(&f.pool)
    .await
    .unwrap();
    f.due_soon("nightly", "worker").await;
    let fire = fired(&f, "nightly").await;
    assert_eq!(fire.outcome, "refused", "{fire:?}");
    assert!(
        fire.reason.contains("over budget") && fire.reason.contains("the limit is 1"),
        "{fire:?}"
    );
    let run = fire.run_id.expect("the over-budget run is named");
    assert_eq!(
        runs::get_run(&f.pool, &run).await.unwrap().state,
        RunState::BudgetExceeded
    );
}

#[tokio::test]
async fn s10_a_scheduled_run_that_needs_approval_says_so_on_the_schedule() {
    let f = Fixture::new().await;
    f.agent(
        "careful",
        true,
        json!({ "executionPolicy": { "requiresApproval": true } }),
    )
    .await;
    f.due_soon("nightly", "careful").await;
    let fire = fired(&f, "nightly").await;
    // The run exists and waits for a person: the fire started it, and the
    // reason says what it waits for.
    assert_eq!(fire.outcome, "started", "{fire:?}");
    assert!(
        fire.reason.contains("waiting_for_approval")
            && fire.reason.contains("the agent requires approval"),
        "{fire:?}"
    );
    let run = fire.run_id.expect("the waiting run is named");
    assert_eq!(
        runs::get_run(&f.pool, &run).await.unwrap().state,
        RunState::WaitingForApproval
    );
}

#[tokio::test]
async fn s10_a_scheduled_run_of_a_disabled_agent_is_refused_with_the_agent_named() {
    let f = Fixture::new().await;
    f.agent("sleeper", false, json!({})).await;
    f.due_soon("nightly", "sleeper").await;
    let fire = fired(&f, "nightly").await;
    assert_eq!(fire.outcome, "refused", "{fire:?}");
    assert!(
        fire.reason.contains("agent sleeper is disabled"),
        "{fire:?}"
    );
    assert_eq!(fire.run_id, None);
    assert_eq!(f.count("SELECT COUNT(*) FROM orch_runs").await, 0);
}

// ---------------------------------------------------------------------------
// Scenario 11 (U8)

fn ping() -> NewEvent {
    NewEvent {
        r#type: "custom.ping".into(),
        source: "watcher".into(),
        payload: json!({}),
        dedupe_key: None,
        causation_run: None,
    }
}

async fn flag(pool: &SqlitePool, key: &str) -> Option<String> {
    runs::flag(pool, key).await.unwrap()
}

#[tokio::test]
async fn s11_switching_off_in_the_config_stops_due_work_and_on_again_replays_nothing_old() {
    let f = Fixture::new().await;
    f.agent("worker", true, json!({})).await;
    // A watched source: memory writes become `memory.changed` events.
    sqlx::query(
        "CREATE TABLE memories (id TEXT PRIMARY KEY, kind TEXT, title TEXT, updated_at INTEGER)",
    )
    .execute(&f.pool)
    .await
    .unwrap();
    f.schedule(json!({ "id": "due", "agent": "worker",
        "trigger": { "kind": "once", "at": runs::now_ms() + 3_600_000 } }))
        .await;
    f.schedule(
        json!({ "id": "listen", "agent": "worker", "overlap": "parallel",
        "maxConcurrent": 10,
        "trigger": { "kind": "event", "eventType": "custom.ping", "maxAgeSecs": 60 } }),
    )
    .await;
    let supervisor = Supervisor::start(f.registry(), f.options());
    until("the service leads", || async {
        matches!(supervisor.health().service, ServiceState::Running { .. })
    })
    .await;
    // The live service turns an event into a run, and has looked at the
    // sources once (their positions are set).
    events::emit(&f.pool, ping()).await.unwrap();
    until("the event's run", || async {
        f.count("SELECT COUNT(*) FROM orch_runs WHERE schedule_id = 'listen'")
            .await
            == 1
    })
    .await;
    until("the memory position", || async {
        flag(&f.pool, "source.memory").await.is_some()
    })
    .await;
    let before = f.count("SELECT COUNT(*) FROM orch_runs").await;

    // Off in the config. Right after, before the supervisor's own tick: the
    // schedule is due, an event waits, and a watched source changes.
    f.config(false, 1_000);
    sqlx::query("UPDATE orch_schedules SET next_run_at = ?1 WHERE id = 'due'")
        .bind(runs::now_ms() - 1)
        .execute(&f.pool)
        .await
        .unwrap();
    let waiting = events::emit(&f.pool, ping()).await.unwrap();
    sqlx::query("INSERT INTO memories VALUES ('while-off', 'note', 'written while off', ?1)")
        .bind(runs::now_ms())
        .execute(&f.pool)
        .await
        .unwrap();
    // One component tick of the default service (2 s): no run, the event
    // stays unhandled, and the service stops.
    let window = Instant::now() + Duration::from_secs(2);
    while Instant::now() < window {
        assert_eq!(
            f.count("SELECT COUNT(*) FROM orch_runs").await,
            before,
            "a run was created while the module is off"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(
        matches!(supervisor.health().service, ServiceState::Stopped { .. }),
        "{:?}",
        supervisor.health().service
    );
    assert_eq!(
        f.count(&format!(
            "SELECT COUNT(*) FROM orch_events WHERE id = '{}' AND processed_at IS NULL",
            waiting.id
        ))
        .await,
        1,
        "the waiting event is not handled while off"
    );

    // The event waited longer than maxAgeSecs; the module is switched on again.
    sqlx::query("UPDATE orch_events SET at = ?1 WHERE id = ?2")
        .bind(runs::now_ms() - 61_000)
        .bind(&waiting.id)
        .execute(&f.pool)
        .await
        .unwrap();
    let on_again = runs::now_ms();
    f.config(true, on_again);
    until("the expired outcome", || async {
        events::outcomes(&f.pool, &waiting.id)
            .await
            .unwrap()
            .iter()
            .any(|outcome| outcome.schedule_id == "listen")
    })
    .await;
    let outcome = events::outcomes(&f.pool, &waiting.id)
        .await
        .unwrap()
        .into_iter()
        .find(|outcome| outcome.schedule_id == "listen")
        .unwrap();
    assert_eq!(outcome.outcome, "expired", "{outcome:?}");
    assert_eq!(outcome.run_id, None);
    assert_eq!(
        f.count("SELECT COUNT(*) FROM orch_runs WHERE schedule_id = 'listen'")
            .await,
        1,
        "the expired event started nothing"
    );
    // The sources moved to now when the service saw the switch-on: the
    // memory written while off is no event. One written now is.
    until("the source positions moved to now", || async {
        flag(&f.pool, "source.enabled_at").await == Some(on_again.to_string())
            && flag(&f.pool, "source.memory").await.is_some()
    })
    .await;
    sqlx::query("INSERT INTO memories VALUES ('after-on', 'note', 'written after', ?1)")
        .bind(runs::now_ms() + 1)
        .execute(&f.pool)
        .await
        .unwrap();
    until("the event of the memory written after", || async {
        f.count(
            "SELECT COUNT(*) FROM orch_events WHERE type = 'memory.changed'
             AND payload LIKE '%after-on%'",
        )
        .await
            == 1
    })
    .await;
    assert_eq!(
        f.count(
            "SELECT COUNT(*) FROM orch_events WHERE type = 'memory.changed'
             AND payload LIKE '%while-off%'"
        )
        .await,
        0,
        "a change made while off emits no event"
    );
    supervisor.stop().await;
}

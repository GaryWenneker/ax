//! SPEC-11 slice 11-B end to end (U3, U7; the after-phase fix batch): a
//! scheduled run and a workflow node's run refused by a scoped limit,
//! through the orchestration service as a host runs it (the [`Supervisor`]
//! with its scheduler, workflow engine and workers, not `create_run` called
//! by the test), with the module and the limits read from the settings
//! files. Each refusal is the fire's or the node's outcome with the limit
//! named, an audit row `run.budget_refused` by the system with the same
//! reason, and nothing ran: no process, no start time, no ledger row. A
//! schedule or workflow the limit does not name runs in the same service, so
//! the runtime would have run the refused one.

use ax_orchestrator::exec::{Enforced, ShellRuntime};
use ax_orchestrator::runs::{self, OrchestrationLimit, RunState};
use ax_orchestrator::schedule::{self, LastFire, Schedule};
use ax_orchestrator::service::{ServiceOptions, Supervisor};
use ax_orchestrator::settings::ConfigFiles;
use ax_orchestrator::workflow::{self, Workflow};
use ax_orchestrator::{AgentDefinition, Registry, Scope};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Fixture {
    dir: tempfile::TempDir,
    /// The ax home whose `.ax/config.json` switches the module on.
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
        std::fs::write(
            home.path().join(".ax").join("config.json"),
            json!({ "orchestration": {
                "enabled": true, "enabledAt": 1_000, "maxConcurrency": 2 } })
            .to_string(),
        )
        .unwrap();
        let pool = open(dir.path().join("ax.db")).await;
        let global = open(dir.path().join("global.db")).await;
        let f = Self {
            dir,
            home,
            pool,
            global,
        };
        // One agent that a run and a workflow save accept on any runtime.
        let definition: AgentDefinition = serde_json::from_value(json!({
            "id": "worker", "name": "worker", "vendor": "mock",
            "permissions": { "filesystem": "write", "network": "any", "gitCommit": true,
                             "gitPush": true, "deploy": true },
            "grants": { "git": "unenforced-accepted", "deploy": "unenforced-accepted" } }))
        .unwrap();
        let registry = f.registry();
        registry
            .create(Scope::Project, definition, "tester")
            .await
            .unwrap();
        registry.set_enabled("worker", true).await.unwrap();
        f
    }

    fn files(&self) -> ConfigFiles {
        ConfigFiles::new(Some(self.home.path()), Some(self.dir.path()))
    }

    /// A registry as a host opens it: the module and the limits are read
    /// from the config files.
    fn registry(&self) -> Registry {
        Registry::new(self.global.clone(), Some(self.pool.clone()))
            .with_module(self.files().shared())
            .with_runtime("mock")
    }

    /// The file every run that starts appends its prompt to.
    fn marker(&self) -> PathBuf {
        self.dir.path().join("ran.txt")
    }

    fn ran(&self) -> String {
        std::fs::read_to_string(self.marker()).unwrap_or_default()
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
            script: format!("cat >> '{}'; echo ran", self.marker().display()),
            enforced: Enforced::all(),
        }));
        options.exec.poll = Duration::from_millis(50);
        options.exec.lease = Duration::from_millis(900);
        options.exec.kill_grace = Duration::from_millis(300);
        options.exec.worktrees = false;
        options
    }

    async fn limit(&self, value: serde_json::Value) {
        let limit: OrchestrationLimit = serde_json::from_value(value).unwrap();
        runs::set_limit(&self.pool, &self.files(), &limit, "tester")
            .await
            .unwrap();
    }

    /// Save and resume a schedule that is due 300 ms from now.
    async fn due_soon(&self, body: serde_json::Value) {
        let mut body = body;
        body["trigger"] = json!({ "kind": "once", "at": runs::now_ms() + 300 });
        let schedule: Schedule = serde_json::from_value(body).unwrap();
        let id = schedule.id.clone();
        let registry = self.registry();
        schedule::save(&registry, schedule, "tester").await.unwrap();
        schedule::set_enabled(&registry, &id, true, "tester")
            .await
            .unwrap();
    }

    async fn workflow(&self, id: &str, prompt: &str) {
        let flow: Workflow = serde_json::from_value(json!({
            "id": id, "name": id,
            "nodes": [{ "id": "work", "kind": "agent", "prompt": prompt, "agent": "worker" }] }))
        .unwrap();
        workflow::save(&self.registry(), flow, "tester")
            .await
            .unwrap();
    }

    async fn last_fire(&self, id: &str) -> Option<LastFire> {
        schedule::get(&self.pool, id).await.unwrap().last_fire
    }

    /// The audit rows about `subject`: actor, action and detail, oldest first.
    async fn audit(&self, subject: &str) -> Vec<(String, String, String)> {
        runs::audit_trail(&self.pool, 500)
            .await
            .unwrap()
            .into_iter()
            .rev()
            .filter(|entry| entry.subject == subject)
            .map(|entry| (entry.actor, entry.action, entry.detail))
            .collect()
    }

    async fn ledger_rows(&self, run: &str) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM orch_budget_ledger WHERE run_id = ?1")
            .bind(run)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    async fn log_lines(&self, run: &str) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM orch_run_logs WHERE run_id = ?1")
            .bind(run)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}

async fn until<F: Fn() -> Fut, Fut: std::future::Future<Output = bool>>(what: &str, f: F) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        if f().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("timed out waiting for {what}");
}

/// The run was refused before it started: `budget_exceeded`, never started,
/// no ledger row, no output, and its prompt never reached the runtime.
async fn nothing_ran(f: &Fixture, run: &str, prompt: &str) -> runs::Run {
    let stored = runs::get_run(&f.pool, run).await.unwrap();
    assert_eq!(stored.state, RunState::BudgetExceeded, "{stored:?}");
    assert_eq!(stored.started_at, None, "{stored:?}");
    assert_eq!(
        f.ledger_rows(run).await,
        0,
        "a refused run reserves nothing"
    );
    assert_eq!(f.log_lines(run).await, 0, "a refused run has no output");
    assert!(
        !f.ran().contains(prompt),
        "the refused run ran: {}",
        f.ran()
    );
    stored
}

/// The refusal is one audit row `run.budget_refused` by the system, with
/// the limit's sentence as its detail.
async fn refusal_audited(f: &Fixture, run: &str, reason: &str) {
    let rows = f.audit(run).await;
    let refused: Vec<_> = rows
        .iter()
        .filter(|(_, action, _)| action == "run.budget_refused")
        .collect();
    assert_eq!(refused.len(), 1, "{rows:?}");
    assert_eq!(refused[0].0, "system", "{rows:?}");
    assert_eq!(refused[0].2, reason, "{rows:?}");
    // A scheduled or workflow start is not a person's start.
    assert!(
        !rows.iter().any(|(_, action, _)| action == "run.start"),
        "{rows:?}"
    );
}

/// A schedule-scope daily run limit that is used up: the service's
/// scheduler fires the schedule, the run is stored `budget_exceeded`, the
/// schedule's last fire is `refused` with the limit named, the refusal is
/// audited and the agent never runs. Another schedule of the same agent
/// runs in the same service.
#[tokio::test]
async fn a_scheduled_run_refused_by_a_schedule_limit_through_the_service() {
    let f = Fixture::new().await;
    f.limit(json!({ "scope": "schedule", "target": "nightly", "period": "day", "maxRuns": 1 }))
        .await;
    // Today's one run of the schedule is used up already.
    sqlx::query(
        "INSERT INTO orch_runs (id, agent_id, state, trigger_kind, schedule_id, created_at)
         VALUES ('earlier', 'worker', 'completed', 'schedule', 'nightly', ?1)",
    )
    .bind(runs::now_ms())
    .execute(&f.pool)
    .await
    .unwrap();
    f.due_soon(json!({ "id": "nightly", "agent": "worker", "prompt": "refused-nightly" }))
        .await;
    f.due_soon(json!({ "id": "hourly", "agent": "worker", "prompt": "control-hourly" }))
        .await;

    let supervisor = Supervisor::start(f.registry(), f.options());
    until("both fires and the control run's end", || async {
        f.last_fire("nightly").await.is_some()
            && f.last_fire("hourly").await.is_some()
            && f.ran().contains("control-hourly")
    })
    .await;
    supervisor.stop().await;

    let reason = "schedule nightly: daily runs: 1 started, the limit is 1";
    let fire = f.last_fire("nightly").await.unwrap();
    assert_eq!(fire.outcome, "refused", "{fire:?}");
    let run = fire.run_id.clone().expect("the refused run is named");
    assert_eq!(
        fire.reason,
        format!("over budget: {reason}; run {run} is budget_exceeded"),
        "{fire:?}"
    );
    assert!(
        fire.not_firing
            .as_deref()
            .is_some_and(|sentence| sentence.starts_with("Not firing: over budget: ")),
        "{fire:?}"
    );
    let stored = nothing_ran(&f, &run, "refused-nightly").await;
    assert_eq!(stored.schedule_id.as_deref(), Some("nightly"));
    refusal_audited(&f, &run, reason).await;
    // The control schedule's run started and ended in the same service.
    let control = f.last_fire("hourly").await.unwrap();
    assert_eq!(control.outcome, "started", "{control:?}");
    let control = runs::get_run(&f.pool, &control.run_id.unwrap())
        .await
        .unwrap();
    assert!(control.started_at.is_some(), "{control:?}");
}

/// A workflow-scope daily run limit that is used up: a schedule starts the
/// workflow through the service, the workflow engine's node run is stored
/// `budget_exceeded`, the node is blocked over budget with the limit named,
/// the refusal is audited and the agent never runs. Another workflow runs
/// its node in the same service.
#[tokio::test]
async fn a_workflow_run_refused_by_a_workflow_limit_through_the_service() {
    let f = Fixture::new().await;
    f.workflow("flow", "refused-flow").await;
    f.workflow("other", "control-other").await;
    f.limit(json!({ "scope": "workflow", "target": "flow", "period": "day", "maxRuns": 1 }))
        .await;
    // Today's one run of the workflow is used up already, by an earlier
    // workflow run of it.
    let now = runs::now_ms();
    sqlx::query(
        "INSERT INTO orch_workflow_runs (id, workflow_id, workflow_version, body, state, created_at)
         VALUES ('earlier-flow', 'flow', 1, '{}', 'completed', ?1)",
    )
    .bind(now)
    .execute(&f.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO orch_runs (id, agent_id, state, trigger_kind, workflow_run_id, created_at)
         VALUES ('earlier', 'worker', 'completed', 'workflow', 'earlier-flow', ?1)",
    )
    .bind(now)
    .execute(&f.pool)
    .await
    .unwrap();
    f.due_soon(json!({ "id": "flow-nightly", "workflow": "flow" }))
        .await;
    f.due_soon(json!({ "id": "other-nightly", "workflow": "other" }))
        .await;

    let supervisor = Supervisor::start(f.registry(), f.options());
    let started = |id: &'static str| {
        let f = &f;
        async move {
            f.last_fire(id)
                .await
                .and_then(|fire| fire.run_id)
                .map(|run| (run, id))
        }
    };
    until("the blocked node and the control node's run", || async {
        let Some((flow, _)) = started("flow-nightly").await else {
            return false;
        };
        let blocked = workflow::status(&f.pool, &flow)
            .await
            .map(|run| {
                run.nodes
                    .iter()
                    .any(|node| node.node == "work" && node.state == "blocked")
            })
            .unwrap_or(false);
        blocked && f.ran().contains("control-other")
    })
    .await;
    supervisor.stop().await;

    let fire = f.last_fire("flow-nightly").await.unwrap();
    assert_eq!(fire.outcome, "started", "{fire:?}");
    let flow_run = fire.run_id.unwrap();
    let status = workflow::status(&f.pool, &flow_run).await.unwrap();
    let node = status
        .nodes
        .iter()
        .find(|node| node.node == "work")
        .unwrap();
    let reason = "workflow flow: daily runs: 1 started, the limit is 1";
    assert!(
        node.message.contains("over budget") && node.message.contains(reason),
        "{node:?}"
    );
    // The engine stored the node's run once, refused.
    let refused: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM orch_runs WHERE workflow_run_id = ?1 AND node_id = 'work'",
    )
    .bind(&flow_run)
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(refused.len(), 1, "{refused:?}");
    let stored = nothing_ran(&f, &refused[0], "refused-flow").await;
    assert_eq!(stored.trigger_kind, "workflow");
    refusal_audited(&f, &refused[0], reason).await;
    // The other workflow's node ran in the same service.
    assert!(f.ran().contains("control-other"), "{}", f.ran());
}

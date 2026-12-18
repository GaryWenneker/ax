//! SPEC-10 slice 10-B, part 2: node options reach the run (U2); node
//! states `queued`, `approval-required` and `blocked {reason}` (U5, Q10-4);
//! retries and attempts, a person's retry and its races (U6, scenarios 7
//! and 8); and a node cut off by a restart (G12, U6, the engine part of
//! scenario 9).

use ax_orchestrator::exec::{self, Enforced, ExecOptions, ShellRuntime};
use ax_orchestrator::runs::{self, NewRun, RunState};
use ax_orchestrator::workflow::{self, Workflow, WorkflowRun};
use ax_orchestrator::{AgentDefinition, ModuleStatus, Registry, Scope};
use serde_json::{json, Value};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::sync::Arc;
use std::time::Duration;

struct Fixture {
    dir: tempfile::TempDir,
    pool: SqlitePool,
    registry: Registry,
}

async fn open(path: std::path::PathBuf) -> SqlitePool {
    SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal)
                .busy_timeout(Duration::from_secs(20)),
        )
        .await
        .unwrap()
}

/// A registry on the files in `dir`: a second one on the same files is
/// another process as far as the database can tell. `runtimes` are the
/// vendors this process can run.
async fn registry_on(dir: &std::path::Path, runtimes: &[&str]) -> (SqlitePool, Registry) {
    let pool = open(dir.join("ax.db")).await;
    let mut registry = Registry::new(open(dir.join("global.db")).await, Some(pool.clone()))
        .with_module(Arc::new(ModuleStatus::on()));
    for runtime in runtimes {
        registry = registry.with_runtime(runtime);
    }
    (pool, registry)
}

async fn add_agent(registry: &Registry, body: Value) {
    let mut body = body;
    body["permissions"] = json!({ "filesystem": "write", "network": "any", "gitCommit": true,
                                  "gitPush": true, "deploy": true });
    body["grants"] = json!({ "git": "unenforced-accepted", "deploy": "unenforced-accepted" });
    let id = body["id"].as_str().unwrap().to_string();
    let definition: AgentDefinition = serde_json::from_value(body).unwrap();
    registry
        .create(Scope::Project, definition, "gary")
        .await
        .unwrap();
    registry.set_enabled(&id, true).await.unwrap();
}

async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let (pool, registry) = registry_on(dir.path(), &["mock"]).await;
    add_agent(
        &registry,
        json!({ "id": "worker", "name": "worker", "vendor": "mock" }),
    )
    .await;
    add_agent(
        &registry,
        json!({ "id": "flaky", "name": "flaky", "vendor": "mock",
                "executionPolicy": { "maxRetries": 2 } }),
    )
    .await;
    add_agent(
        &registry,
        json!({ "id": "careful", "name": "careful", "vendor": "mock",
                "executionPolicy": { "requiresApproval": true } }),
    )
    .await;
    add_agent(
        &registry,
        json!({ "id": "tuned", "name": "tuned", "vendor": "mock", "model": "m1",
                "fallbacks": [{ "vendor": "mock", "model": "m3" }],
                "budget": { "maxCostUsd": 1.0 },
                "executionPolicy": { "timeoutSecs": 600, "maxRetries": 2 } }),
    )
    .await;
    // A vendor this process has no runtime for.
    add_agent(
        &registry,
        json!({ "id": "remote", "name": "remote", "vendor": "nowhere" }),
    )
    .await;
    Fixture {
        dir,
        pool,
        registry,
    }
}

async fn save(f: &Fixture, id: &str, nodes: Value) {
    save_with(&f.registry, id, nodes).await;
}

/// Save with `registry`: a process that has the runtimes the nodes need,
/// as a save checks (SPEC-10 U4); another process may lack them.
async fn save_with(registry: &Registry, id: &str, nodes: Value) {
    let flow: Workflow =
        serde_json::from_value(json!({ "id": id, "name": id, "nodes": nodes })).unwrap();
    workflow::save(registry, flow, "gary").await.unwrap();
}

fn node<'a>(run: &'a WorkflowRun, id: &str) -> &'a workflow::NodeStatus {
    run.nodes.iter().find(|n| n.node == id).unwrap()
}

fn state<'a>(run: &'a WorkflowRun, id: &str) -> &'a str {
    &node(run, id).state
}

/// The node state a person sees (U5), as every interface serves it.
fn live(run: &WorkflowRun, id: &str) -> String {
    let value = serde_json::to_value(run).unwrap();
    value["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["node"] == id)
        .map(|n| n["liveState"].as_str().unwrap_or("<none>").to_string())
        .unwrap()
}

fn run_of(run: &WorkflowRun, id: &str) -> String {
    node(run, id).run_id.clone().unwrap()
}

/// Run queued agent runs until none is left. The script reads the prompt
/// on standard input and sees the model in `$AX_MODEL`.
async fn drain(f: &Fixture, script: &str) {
    let runtime = ShellRuntime {
        vendor: "mock".into(),
        script: script.into(),
        enforced: Enforced::default(),
    };
    let options = ExecOptions {
        poll: Duration::from_millis(50),
        ..ExecOptions::local(f.dir.path(), true)
    };
    while exec::work_once(&f.registry, &options, Some(&runtime))
        .await
        .unwrap()
        .is_some()
    {}
}

async fn runs_of_node(pool: &SqlitePool, workflow_run: &str, node: &str) -> Vec<(String, String)> {
    sqlx::query_as(
        "SELECT idempotency_key, state FROM orch_runs
         WHERE workflow_run_id = ?1 AND node_id = ?2 ORDER BY rowid",
    )
    .bind(workflow_run)
    .bind(node)
    .fetch_all(pool)
    .await
    .unwrap()
}

async fn audits(pool: &SqlitePool, action: &str) -> Vec<(String, String)> {
    sqlx::query_as("SELECT subject, detail FROM orch_audit WHERE action = ?1 ORDER BY id")
        .bind(action)
        .fetch_all(pool)
        .await
        .unwrap()
}

// ------------------------------------------------- node options (U2, item 1)

/// A node's model, timeout and cost limit are the run's: the run stores
/// the model and reserves the node's cost limit, the runtime is given the
/// model, and the run stops at the node's timeout.
#[tokio::test]
async fn node_options_are_applied_to_the_run_and_its_runtime() {
    let f = fixture().await;
    save(
        &f,
        "tuned",
        json!([
            { "id": "fast", "kind": "agent", "agent": "tuned", "prompt": "FAST",
              "model": "m3", "maxCostUsd": 0.25 },
            // `retries: 0`: the node makes no new attempt, and the agent's
            // own executor retries are not used either.
            { "id": "slow", "kind": "agent", "agent": "tuned", "prompt": "SLOW",
              "timeoutSecs": 1, "retries": 0 },
            // A join, so no node stands alone (SPEC-10 U4).
            { "id": "end", "kind": "approval", "needs": ["fast", "slow"] }
        ]),
    )
    .await;
    let run = workflow::start(&f.registry, "tuned", "", "gary")
        .await
        .unwrap();
    let fast = run_of(&run, "fast");
    let slow = run_of(&run, "slow");
    let (model, reserved): (Option<String>, Option<f64>) =
        sqlx::query_as("SELECT model, reserved_usd FROM orch_runs WHERE id = ?1")
            .bind(&fast)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(
        model.as_deref(),
        Some("m3"),
        "the node's model is the run's"
    );
    assert_eq!(reserved, Some(0.25), "the node's cost limit is reserved");
    drain(
        &f,
        "p=$(cat); echo \"model=$AX_MODEL\"; case \"$p\" in *SLOW*) sleep 5;; esac",
    )
    .await;
    let fast = runs::get_run(&f.pool, &fast).await.unwrap();
    assert_eq!(fast.state, RunState::Completed);
    assert!(
        fast.output
            .as_deref()
            .unwrap_or_default()
            .contains("model=m3"),
        "the runtime was not given the node's model: {:?}",
        fast.output
    );
    let slow = runs::get_run(&f.pool, &slow).await.unwrap();
    assert_eq!(slow.state, RunState::TimedOut, "{:?}", slow.error);
    assert!(
        slow.error
            .as_deref()
            .unwrap_or_default()
            .contains("1 seconds"),
        "{:?}",
        slow.error
    );
}

// --------------------------------------------------- node states (U5, item 2)

/// `queued` and `approval-required` are read from the node's run; an
/// approval node that waits is `approval-required` too.
#[tokio::test]
async fn queued_and_approval_required_are_read_from_the_run() {
    let f = fixture().await;
    save(
        &f,
        "states",
        json!([
            { "id": "ask", "kind": "approval" },
            { "id": "work", "kind": "agent", "prompt": "go", "agent": "worker" },
            { "id": "gated", "kind": "agent", "prompt": "go", "agent": "careful" },
            { "id": "pause", "kind": "wait", "secs": 60 },
            { "id": "later", "kind": "wait", "secs": 1, "needs": ["ask"] },
            // A join, so no node stands alone (SPEC-10 U4).
            { "id": "end", "kind": "approval", "needs": ["work", "gated", "pause", "later"] }
        ]),
    )
    .await;
    let run = workflow::start(&f.registry, "states", "", "gary")
        .await
        .unwrap();
    assert_eq!(live(&run, "ask"), "approval-required");
    assert_eq!(live(&run, "work"), "queued");
    assert_eq!(live(&run, "gated"), "approval-required");
    assert_eq!(live(&run, "pause"), "running");
    assert_eq!(live(&run, "later"), "pending");
    // The stored state is the engine's own, as 10-A left it.
    assert_eq!(state(&run, "work"), "running");
    assert_eq!(state(&run, "ask"), "waiting_for_approval");
    // Once the run is claimed it is running.
    let claimed = runs::claim(&f.pool, &run_of(&run, "work"), "w1", 60_000)
        .await
        .unwrap();
    assert_eq!(claimed.state, RunState::Preparing);
    let run = workflow::status(&f.pool, &run.id).await.unwrap();
    assert_eq!(live(&run, "work"), "running");
}

/// The kill switch is a retryable refusal: the node is `blocked` with the
/// reason, tried again on each advance, and goes on once the switch is off.
#[tokio::test]
async fn the_kill_switch_blocks_a_node_until_it_is_off() {
    let f = fixture().await;
    save(
        &f,
        "gate",
        json!([
            { "id": "ask", "kind": "approval" },
            { "id": "work", "kind": "agent", "prompt": "go", "agent": "worker", "needs": ["ask"] }
        ]),
    )
    .await;
    let run = workflow::start(&f.registry, "gate", "", "gary")
        .await
        .unwrap();
    runs::set_kill_switch(&f.pool, true, "gary").await.unwrap();
    let run = workflow::approve_node(&f.registry, &run.id, "ask", "gary")
        .await
        .unwrap();
    assert_eq!(state(&run, "work"), "blocked");
    assert_eq!(live(&run, "work"), "blocked");
    assert!(
        node(&run, "work").message.contains("kill switch"),
        "{}",
        node(&run, "work").message
    );
    assert_eq!(
        run.state, "running",
        "a blocked node does not fail its workflow"
    );
    let run = workflow::advance(&f.registry, &run.id).await.unwrap();
    assert_eq!(state(&run, "work"), "blocked", "still on: still blocked");
    runs::set_kill_switch(&f.pool, false, "gary").await.unwrap();
    let run = workflow::advance(&f.registry, &run.id).await.unwrap();
    assert_eq!(state(&run, "work"), "running");
    assert_eq!(live(&run, "work"), "queued");
    assert_eq!(runs_of_node(&f.pool, &run.id, "work").await.len(), 1);
}

/// No runtime for the agent's vendor is retryable: the node is blocked
/// until a process that has the runtime advances it.
#[tokio::test]
async fn no_runtime_blocks_a_node_until_a_process_with_it_advances() {
    let f = fixture().await;
    let (_, able) = registry_on(f.dir.path(), &["mock", "nowhere"]).await;
    save_with(
        &able,
        "far",
        json!([{ "id": "work", "kind": "agent", "prompt": "go", "agent": "remote" }]),
    )
    .await;
    let run = workflow::start(&f.registry, "far", "", "gary")
        .await
        .unwrap();
    assert_eq!(state(&run, "work"), "blocked");
    assert!(
        node(&run, "work").message.contains("no runtime"),
        "{}",
        node(&run, "work").message
    );
    assert!(runs_of_node(&f.pool, &run.id, "work").await.is_empty());
    let run = workflow::advance(&able, &run.id).await.unwrap();
    assert_eq!(state(&run, "work"), "running");
}

/// A used-up period budget is retryable: the refused run is stored once
/// (`budget_exceeded`), the node is blocked with the limit, further ticks
/// store no run, and once the limit allows it a new attempt runs.
#[tokio::test]
async fn a_used_up_period_budget_blocks_a_node_without_storing_a_run_each_tick() {
    let f = fixture().await;
    save(
        &f,
        "spend",
        json!([{ "id": "work", "kind": "agent", "prompt": "go", "agent": "worker" }]),
    )
    .await;
    let limits = serde_json::from_value(json!({ "maxRunsPerDay": 1 })).unwrap();
    runs::set_period_limits(&f.pool, limits, "gary")
        .await
        .unwrap();
    runs::create_run(
        &f.registry,
        NewRun {
            agent_id: "worker".into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await
    .unwrap();
    let run = workflow::start(&f.registry, "spend", "", "gary")
        .await
        .unwrap();
    assert_eq!(state(&run, "work"), "blocked", "{:?}", node(&run, "work"));
    assert!(
        node(&run, "work").message.contains("over budget"),
        "{}",
        node(&run, "work").message
    );
    for _ in 0..3 {
        workflow::advance(&f.registry, &run.id).await.unwrap();
    }
    let stored = runs_of_node(&f.pool, &run.id, "work").await;
    assert_eq!(stored.len(), 1, "a run per tick: {stored:?}");
    assert_eq!(stored[0].1, "budget_exceeded");
    let limits = serde_json::from_value(json!({ "maxRunsPerDay": 5 })).unwrap();
    runs::set_period_limits(&f.pool, limits, "gary")
        .await
        .unwrap();
    let run = workflow::advance(&f.registry, &run.id).await.unwrap();
    assert_eq!(state(&run, "work"), "running");
    let stored = runs_of_node(&f.pool, &run.id, "work").await;
    assert_eq!(stored.len(), 2);
    assert_eq!(stored[1].0, format!("workflow:{}:work:2", run.id));
    assert_eq!(stored[1].1, "queued");
}

/// A hard refusal fails the node with the reason; a cancel ends a blocked
/// node.
#[tokio::test]
async fn a_hard_refusal_fails_the_node_and_a_cancel_ends_a_blocked_one() {
    let f = fixture().await;
    save(
        &f,
        "off",
        json!([{ "id": "work", "kind": "agent", "prompt": "go", "agent": "worker" }]),
    )
    .await;
    f.registry.set_enabled("worker", false).await.unwrap();
    let run = workflow::start(&f.registry, "off", "", "gary")
        .await
        .unwrap();
    assert_eq!(state(&run, "work"), "failed");
    assert!(
        node(&run, "work").message.contains("disabled"),
        "{}",
        node(&run, "work").message
    );
    assert_eq!(run.state, "failed");

    let (_, able) = registry_on(f.dir.path(), &["mock", "nowhere"]).await;
    save_with(
        &able,
        "far",
        json!([{ "id": "work", "kind": "agent", "prompt": "go", "agent": "remote" }]),
    )
    .await;
    let run = workflow::start(&f.registry, "far", "", "gary")
        .await
        .unwrap();
    assert_eq!(state(&run, "work"), "blocked");
    let run = workflow::cancel(&f.registry, &run.id, "gary")
        .await
        .unwrap();
    assert_eq!(state(&run, "work"), "cancelled");
    assert_eq!(run.state, "cancelled");
}

// ----------------------------------------------- retries and attempts (U6)

/// Scenario 7: a node with `retries: 1` retries itself once with a new
/// attempt and then fails. The first attempt keeps the old key; the agent's
/// own executor retries are not added on top.
#[tokio::test]
async fn a_node_with_retries_retries_itself_and_then_fails() {
    let f = fixture().await;
    save(
        &f,
        "again",
        json!([
            { "id": "try", "kind": "agent", "prompt": "go", "agent": "flaky", "retries": 1 },
            { "id": "after", "kind": "agent", "prompt": "go", "agent": "worker", "needs": ["try"] }
        ]),
    )
    .await;
    let run = workflow::start(&f.registry, "again", "", "gary")
        .await
        .unwrap();
    drain(&f, "exit 3").await;
    let run = workflow::advance(&f.registry, &run.id).await.unwrap();
    assert_eq!(state(&run, "try"), "running", "{:?}", node(&run, "try"));
    assert_eq!(node(&run, "try").attempt, 2);
    drain(&f, "exit 3").await;
    let run = workflow::advance(&f.registry, &run.id).await.unwrap();
    assert_eq!(state(&run, "try"), "failed");
    assert_eq!(state(&run, "after"), "skipped");
    assert_eq!(run.state, "failed");
    let stored = runs_of_node(&f.pool, &run.id, "try").await;
    assert_eq!(
        stored,
        vec![
            (format!("workflow:{}:try", run.id), "failed".to_string()),
            (format!("workflow:{}:try:2", run.id), "failed".to_string()),
        ],
        "one run per attempt, the first with the old key"
    );
}

/// A node retries after `timed_out` too, and a retry that succeeds
/// completes the node and its dependants run.
#[tokio::test]
async fn a_retry_that_succeeds_completes_the_node() {
    let f = fixture().await;
    save(
        &f,
        "again",
        json!([
            { "id": "try", "kind": "agent", "prompt": "go", "agent": "flaky", "retries": 2, "timeoutSecs": 1 },
            { "id": "after", "kind": "agent", "prompt": "go", "agent": "worker", "needs": ["try"] }
        ]),
    )
    .await;
    let run = workflow::start(&f.registry, "again", "", "gary")
        .await
        .unwrap();
    drain(&f, "sleep 5").await;
    let run = workflow::advance(&f.registry, &run.id).await.unwrap();
    assert_eq!(state(&run, "try"), "running");
    drain(&f, "echo ok").await;
    let run = workflow::advance(&f.registry, &run.id).await.unwrap();
    assert_eq!(state(&run, "try"), "completed");
    assert_eq!(state(&run, "after"), "running");
}

/// Scenario 7: a person retries a failed node. The workflow run reopens,
/// the skipped dependants are pending again and run, and it is audited.
#[tokio::test]
async fn a_person_retries_a_failed_node_and_its_skipped_dependants_run() {
    let f = fixture().await;
    save(
        &f,
        "fix",
        json!([
            { "id": "build", "kind": "agent", "prompt": "go", "agent": "worker" },
            { "id": "test", "kind": "agent", "prompt": "go", "agent": "worker", "needs": ["build"] },
            { "id": "ship", "kind": "approval", "needs": ["test"] }
        ]),
    )
    .await;
    let run = workflow::start(&f.registry, "fix", "", "gary")
        .await
        .unwrap();
    drain(&f, "exit 3").await;
    let run = workflow::advance(&f.registry, &run.id).await.unwrap();
    assert_eq!(run.state, "failed");
    assert_eq!(state(&run, "test"), "skipped");

    // Only a failed, blocked or cancelled node can be retried.
    let refused = workflow::retry_node(&f.registry, &run.id, "test", "gary").await;
    assert!(refused.is_err(), "a skipped node was retried");

    let run = workflow::retry_node(&f.registry, &run.id, "build", "gary")
        .await
        .unwrap();
    assert_eq!(run.state, "running", "the workflow run reopens");
    assert_eq!(state(&run, "build"), "running");
    assert_eq!(node(&run, "build").attempt, 2);
    assert_eq!(state(&run, "test"), "pending");
    assert_eq!(state(&run, "ship"), "pending");
    assert_eq!(run.ended_at, None);
    assert_eq!(
        audits(&f.pool, "workflow.retry").await,
        vec![(run.id.clone(), "build".to_string())]
    );
    let again = workflow::retry_node(&f.registry, &run.id, "build", "gary").await;
    assert!(again.is_err(), "a running node was retried");

    drain(&f, "echo ok").await;
    let run = workflow::advance(&f.registry, &run.id).await.unwrap();
    assert_eq!(state(&run, "build"), "completed");
    assert_eq!(state(&run, "test"), "running");
    drain(&f, "echo ok").await;
    let run = workflow::advance(&f.registry, &run.id).await.unwrap();
    assert_eq!(live(&run, "ship"), "approval-required");
}

/// A person's retry of a blocked node makes a new attempt at once, and a
/// retry of a cancelled node reopens a cancelled workflow run.
#[tokio::test]
async fn a_person_retries_a_blocked_or_cancelled_node() {
    let f = fixture().await;
    save(
        &f,
        "gate",
        json!([
            { "id": "ask", "kind": "approval" },
            { "id": "work", "kind": "agent", "prompt": "go", "agent": "worker", "needs": ["ask"] }
        ]),
    )
    .await;
    let run = workflow::start(&f.registry, "gate", "", "gary")
        .await
        .unwrap();
    runs::set_kill_switch(&f.pool, true, "gary").await.unwrap();
    let run = workflow::approve_node(&f.registry, &run.id, "ask", "gary")
        .await
        .unwrap();
    assert_eq!(state(&run, "work"), "blocked");
    runs::set_kill_switch(&f.pool, false, "gary").await.unwrap();
    let run = workflow::retry_node(&f.registry, &run.id, "work", "gary")
        .await
        .unwrap();
    assert_eq!(state(&run, "work"), "running");

    let cancelled = workflow::cancel(&f.registry, &run.id, "gary")
        .await
        .unwrap();
    assert_eq!(cancelled.state, "cancelled");
    assert_eq!(state(&cancelled, "work"), "cancelled");
    let run = workflow::retry_node(&f.registry, &run.id, "work", "gary")
        .await
        .unwrap();
    assert_eq!(run.state, "running");
    assert_eq!(state(&run, "work"), "running");
    let stored = runs_of_node(&f.pool, &run.id, "work").await;
    assert_eq!(stored.len(), 2, "{stored:?}");
    assert_eq!(stored[0].1, "cancelled");
    assert_eq!(stored[1].1, "queued");
}

/// `runRetry` on the run of a workflow node is refused and points to the
/// workflow retry: requeueing the run behind the node's back would leave
/// the node failed while its run goes on (the 10-A report).
#[tokio::test]
async fn a_run_retry_of_a_node_run_is_refused_and_points_to_the_workflow_retry() {
    let f = fixture().await;
    save(
        &f,
        "one",
        json!([{ "id": "work", "kind": "agent", "prompt": "go", "agent": "worker" }]),
    )
    .await;
    let run = workflow::start(&f.registry, "one", "", "gary")
        .await
        .unwrap();
    drain(&f, "exit 3").await;
    let run = workflow::advance(&f.registry, &run.id).await.unwrap();
    assert_eq!(state(&run, "work"), "failed");
    let id = run_of(&run, "work");
    let error = runs::retry_run(&f.registry, &id, "gary")
        .await
        .expect_err("a node's run was requeued behind the node");
    let text = error.to_string();
    assert!(text.contains("workflow"), "{text}");
    assert!(text.contains("retry"), "{text}");
    assert_eq!(
        runs::get_run(&f.pool, &id).await.unwrap().state,
        RunState::Failed
    );
    // A run outside a workflow is retried as before.
    let plain = runs::create_run(
        &f.registry,
        NewRun {
            agent_id: "worker".into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await
    .unwrap();
    drain(&f, "exit 3").await;
    let retried = runs::retry_run(&f.registry, &plain.id, "gary")
        .await
        .unwrap();
    assert_eq!(retried.state, RunState::Queued);
}

/// Scenario 8 for retries: a person's retry on one pool races a cancel, a
/// second retry and advances on another, many times. Each attempt has at
/// most one run, each new run was asked for by a retry, and no run can
/// start in a cancelled workflow run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_retry_racing_a_cancel_and_advances_on_two_pools_starts_at_most_one_run() {
    let f = fixture().await;
    save(
        &f,
        "race",
        json!([
            { "id": "a", "kind": "agent", "prompt": "go", "agent": "worker" },
            { "id": "b", "kind": "agent", "prompt": "go", "agent": "worker", "needs": ["a"] }
        ]),
    )
    .await;
    let (_, second) = registry_on(f.dir.path(), &["mock"]).await;
    let mut reopened = 0;
    for round in 0..40u32 {
        let run = workflow::start(&f.registry, "race", "", "gary")
            .await
            .unwrap();
        let id = run.id.clone();
        // The run of `a` fails (as a worker stores it), so the retry starts
        // from a failed node in a failed workflow run.
        sqlx::query("UPDATE orch_runs SET state = 'failed', ended_at = 1 WHERE id = ?1")
            .bind(run_of(&run, "a"))
            .execute(&f.pool)
            .await
            .unwrap();
        let run = workflow::advance(&f.registry, &id).await.unwrap();
        assert_eq!(run.state, "failed", "round {round}");
        let retrier = {
            let registry = f.registry.clone();
            let id = id.clone();
            tokio::spawn(async move {
                let _ = workflow::retry_node(&registry, &id, "a", "gary").await;
                for _ in 0..2 {
                    workflow::advance(&registry, &id).await.unwrap();
                }
            })
        };
        let other = {
            let registry = second.clone();
            let id = id.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(u64::from(round % 8) * 2)).await;
                let _ = workflow::retry_node(&registry, &id, "a", "gary").await;
                workflow::advance(&registry, &id).await.unwrap();
            })
        };
        let canceller = {
            let registry = second.clone();
            let id = id.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(u64::from(round % 10) * 3)).await;
                // A cancel that lands while the run is still (or again) failed is
                // refused by design: an ended run keeps its outcome.
                match workflow::cancel(&registry, &id, "gary").await {
                    Ok(_) => {}
                    Err(ax_orchestrator::Error::InvalidTransition { from, to })
                        if from == "failed" && to == "cancelled" => {}
                    Err(e) => panic!("round {round}: cancel failed: {e:?}"),
                }
            })
        };
        let (a, b, c) = tokio::join!(retrier, other, canceller);
        a.unwrap();
        b.unwrap();
        c.unwrap();
        workflow::advance(&f.registry, &id).await.unwrap();
        workflow::advance(&second, &id).await.unwrap();

        let run = workflow::status(&f.pool, &id).await.unwrap();
        let stored = runs_of_node(&f.pool, &id, "a").await;
        let retries: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM orch_audit WHERE action = 'workflow.retry' AND subject = ?1",
        )
        .bind(&id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
        // The first run plus at most one run per retry.
        assert!(
            stored.len() as i64 <= 1 + retries,
            "round {round}: {stored:?} for {retries} retries"
        );
        let live_runs: Vec<&(String, String)> = stored
            .iter()
            .filter(|(_, state)| !matches!(state.as_str(), "cancelled" | "failed"))
            .collect();
        if run.state == "cancelled" {
            assert!(
                live_runs.is_empty(),
                "round {round}: a run can start in a cancelled workflow run: {stored:?}"
            );
            for node in &run.nodes {
                assert!(
                    matches!(node.state.as_str(), "cancelled" | "failed" | "skipped"),
                    "round {round}: node {} is {}",
                    node.node,
                    node.state
                );
            }
        } else {
            reopened += 1;
            assert_eq!(run.state, "running", "round {round}");
            assert_eq!(state(&run, "a"), "running", "round {round}");
            assert_eq!(live_runs.len(), 1, "round {round}: {stored:?}");
            assert_eq!(
                node(&run, "a").attempt,
                stored.len() as i64,
                "round {round}: {stored:?}"
            );
        }
        workflow::cancel(&f.registry, &id, "gary").await.unwrap();
    }
    assert!(
        (1..40).contains(&reopened),
        "both orders happened: reopened {reopened} of 40"
    );
}

// -------------------------------------------------- restart (G12, item 4)

/// The engine part of scenario 9: the worker's lease runs out while two
/// nodes are mid-run (one `preparing`, one `running`) and a third waits for
/// approval. Lease recovery ends their runs `interrupted` and
/// `unknown_outcome`; the node with retries starts a new attempt, the one
/// without fails with a clear reason, and the approval still waits.
#[tokio::test]
async fn a_node_cut_off_by_a_restart_retries_or_fails_with_the_reason() {
    let f = fixture().await;
    save(
        &f,
        "restart",
        json!([
            { "id": "mid", "kind": "agent", "prompt": "go", "agent": "flaky", "retries": 1 },
            { "id": "plain", "kind": "agent", "prompt": "go", "agent": "worker" },
            { "id": "ask", "kind": "approval" },
            // A join, so no node stands alone (SPEC-10 U4).
            { "id": "end", "kind": "approval", "needs": ["mid", "plain", "ask"] }
        ]),
    )
    .await;
    let run = workflow::start(&f.registry, "restart", "", "gary")
        .await
        .unwrap();
    let mid = runs::claim(&f.pool, &run_of(&run, "mid"), "w1", 1)
        .await
        .unwrap();
    let plain = runs::claim(&f.pool, &run_of(&run, "plain"), "w1", 1)
        .await
        .unwrap();
    let fence = runs::Fence::of(&plain).unwrap();
    runs::transition_fenced(&f.pool, &fence, RunState::Running, "started")
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(20)).await;
    let recovered = runs::recover_expired(&f.pool).await.unwrap();
    assert_eq!(recovered.len(), 2);
    assert_eq!(
        runs::get_run(&f.pool, &mid.id).await.unwrap().state,
        RunState::Interrupted
    );
    assert_eq!(
        runs::get_run(&f.pool, &plain.id).await.unwrap().state,
        RunState::UnknownOutcome
    );

    let run = workflow::advance(&f.registry, &run.id).await.unwrap();
    assert_eq!(state(&run, "mid"), "running", "{:?}", node(&run, "mid"));
    assert_eq!(node(&run, "mid").attempt, 2);
    assert_ne!(run_of(&run, "mid"), mid.id, "a new attempt has a new run");
    assert_eq!(state(&run, "plain"), "failed");
    let message = &node(&run, "plain").message;
    assert!(message.contains("interrupted by a restart"), "{message}");
    assert!(message.contains("unknown_outcome"), "{message}");
    assert_eq!(live(&run, "ask"), "approval-required");
    assert_eq!(run.state, "running");
}

/// An agent node whose run waits for run approval is `approval-required`
/// (U5), so the node's Approve and Reject answer it too: Approve approves
/// its run, Reject cancels that run and fails the node with the reason, as
/// an approval node's reject does. Both are audited on the workflow run.
#[tokio::test]
async fn a_node_whose_run_waits_for_approval_is_approved_or_rejected_by_the_node() {
    let f = fixture().await;
    save(
        &f,
        "asks",
        json!([
            { "id": "yes", "kind": "agent", "prompt": "go", "agent": "careful" },
            { "id": "no", "kind": "agent", "prompt": "go", "agent": "careful" },
            { "id": "after", "kind": "agent", "prompt": "go", "agent": "worker", "needs": ["no"] },
            // A join, so no node stands alone (SPEC-10 U4).
            { "id": "end", "kind": "approval", "needs": ["yes", "after"] }
        ]),
    )
    .await;
    let run = workflow::start(&f.registry, "asks", "", "gary")
        .await
        .unwrap();
    assert_eq!(live(&run, "yes"), "approval-required");
    assert_eq!(live(&run, "no"), "approval-required");

    let run = workflow::approve_node(&f.registry, &run.id, "yes", "gary")
        .await
        .unwrap();
    assert_eq!(live(&run, "yes"), "queued", "its run is approved");
    let approved = runs::get_run(&f.pool, &run_of(&run, "yes")).await.unwrap();
    assert_eq!(approved.state, RunState::Queued);
    let again = workflow::approve_node(&f.registry, &run.id, "yes", "gary").await;
    assert!(
        again.is_err(),
        "a run that no longer waits is not approved twice"
    );

    let rejected_run = run_of(&run, "no");
    let run = workflow::reject_node(&f.registry, &run.id, "no", "gary", "not this week")
        .await
        .unwrap();
    assert_eq!(state(&run, "no"), "failed");
    let message = &node(&run, "no").message;
    assert!(
        message.contains("rejected by gary") && message.contains("not this week"),
        "{message}"
    );
    assert_eq!(state(&run, "after"), "skipped");
    let cancelled = runs::get_run(&f.pool, &rejected_run).await.unwrap();
    assert_eq!(cancelled.state, RunState::Cancelled, "its run never starts");
    let twice = workflow::reject_node(&f.registry, &run.id, "no", "gary", "again").await;
    assert!(twice.is_err(), "a failed node is not rejected again");

    // The executor finishes the approved run; the rejected node stays failed.
    drain(&f, "echo done").await;
    let run = workflow::advance(&f.registry, &run.id).await.unwrap();
    assert_eq!(state(&run, "yes"), "completed");
    assert_eq!(state(&run, "no"), "failed");
    assert_eq!(audits(&f.pool, "workflow.approve").await.len(), 1);
    let rejects = audits(&f.pool, "workflow.reject").await;
    assert_eq!(rejects.len(), 1, "{rejects:?}");
    assert!(rejects[0].1.contains("not this week"), "{rejects:?}");
}

// ------------------------------------------- review round 1 (U6, scenario 8)

/// End the run `run` as a worker stores it, with state `state`.
async fn end_run(pool: &SqlitePool, run: &str, state: &str) {
    sqlx::query("UPDATE orch_runs SET state = ?1, ended_at = 1 WHERE id = ?2")
        .bind(state)
        .bind(run)
        .execute(pool)
        .await
        .unwrap();
}

/// An hour from now: every wait of these workflows has ended.
fn later() -> i64 {
    runs::now_ms() + 3_600_000
}

/// Scenario 8: a person's retry of a finished need is not undone by an
/// advance that read the node states just before it. The advance read `a`
/// failed and `d` completed; the retry commits; the step that would skip
/// `b` because "a is failed" changes nothing, and `b` runs once `a`
/// completes.
#[tokio::test]
async fn a_retry_is_not_undone_by_an_advance_that_read_the_needs_before_it() {
    let f = fixture().await;
    save(
        &f,
        "join",
        json!([
            { "id": "a", "kind": "agent", "agent": "worker", "prompt": "a" },
            { "id": "d", "kind": "wait", "secs": 60 },
            { "id": "b", "kind": "agent", "agent": "worker", "prompt": "b", "needs": ["a", "d"] }
        ]),
    )
    .await;
    let (_, second) = registry_on(f.dir.path(), &["mock"]).await;
    let run = workflow::start(&f.registry, "join", "", "gary")
        .await
        .unwrap();
    let id = run.id.clone();
    end_run(&f.pool, &run_of(&run, "a"), "failed").await;
    // Pass 0 ends `a` (failed) and `d`; pass 1 reads them finished and `b`
    // pending, and the retry commits right then.
    let run = workflow::advance_pausing(&f.registry, &id, later(), |pass| {
        let (second, id) = (second.clone(), id.clone());
        async move {
            if pass == 1 {
                workflow::retry_node(&second, &id, "a", "gary")
                    .await
                    .unwrap();
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(state(&run, "a"), "running", "{:?}", node(&run, "a"));
    assert_eq!(
        state(&run, "b"),
        "pending",
        "the retry was undone: {:?}",
        node(&run, "b")
    );
    assert_eq!(run.state, "running");
    end_run(&f.pool, &run_of(&run, "a"), "completed").await;
    let run = workflow::advance_at(&f.registry, &id, later())
        .await
        .unwrap();
    assert_eq!(state(&run, "a"), "completed");
    assert_eq!(state(&run, "b"), "running");
    end_run(&f.pool, &run_of(&run, "b"), "completed").await;
    let run = workflow::advance_at(&f.registry, &id, later())
        .await
        .unwrap();
    assert_eq!(run.state, "completed");
    assert_eq!(state(&run, "b"), "completed");
}

/// The guard variant: `b` runs only when `a` failed. An advance read `a`
/// failed just before a person retried it: `b` does not start on that
/// read, and is skipped once `a` completes.
#[tokio::test]
async fn a_guard_read_before_a_retry_starts_nothing() {
    let f = fixture().await;
    save(
        &f,
        "fallback",
        json!([
            { "id": "a", "kind": "agent", "agent": "worker", "prompt": "a" },
            { "id": "b", "kind": "agent", "agent": "worker", "prompt": "b", "needs": ["a"],
              "when": { "node": "a", "is": "failed" } }
        ]),
    )
    .await;
    let (_, second) = registry_on(f.dir.path(), &["mock"]).await;
    let run = workflow::start(&f.registry, "fallback", "", "gary")
        .await
        .unwrap();
    let id = run.id.clone();
    end_run(&f.pool, &run_of(&run, "a"), "failed").await;
    let run = workflow::advance_pausing(&f.registry, &id, later(), |pass| {
        let (second, id) = (second.clone(), id.clone());
        async move {
            if pass == 1 {
                workflow::retry_node(&second, &id, "a", "gary")
                    .await
                    .unwrap();
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(state(&run, "a"), "running");
    assert_eq!(
        state(&run, "b"),
        "pending",
        "b started on a stale read: {:?}",
        node(&run, "b")
    );
    assert!(runs_of_node(&f.pool, &id, "b").await.is_empty());
    end_run(&f.pool, &run_of(&run, "a"), "completed").await;
    let run = workflow::advance(&f.registry, &id).await.unwrap();
    assert_eq!(state(&run, "b"), "skipped");
    assert_eq!(run.state, "completed");
    assert!(runs_of_node(&f.pool, &id, "b").await.is_empty());
}

/// An advance that read a node on attempt 1 does not attach the finished
/// run of attempt 1 to the node once it is on attempt 2: the stale key
/// names the old run, and attaching it would end attempt 2 unrun.
#[tokio::test]
async fn a_stale_key_does_not_attach_an_old_run_to_a_newer_attempt() {
    let f = fixture().await;
    save(
        &f,
        "again",
        json!([
            { "id": "ask", "kind": "approval" },
            { "id": "try", "kind": "agent", "agent": "worker", "prompt": "try",
              "retries": 1, "needs": ["ask"] }
        ]),
    )
    .await;
    let (_, second) = registry_on(f.dir.path(), &["mock"]).await;
    let run = workflow::start(&f.registry, "again", "", "gary")
        .await
        .unwrap();
    let id = run.id.clone();
    // The kill switch blocks `try` on attempt 1, before it has a run.
    runs::set_kill_switch(&f.pool, true, "gary").await.unwrap();
    let run = workflow::approve_node(&f.registry, &id, "ask", "gary")
        .await
        .unwrap();
    assert_eq!(state(&run, "try"), "blocked");
    assert_eq!(node(&run, "try").attempt, 1);
    runs::set_kill_switch(&f.pool, false, "gary").await.unwrap();
    let pool = f.pool.clone();
    let run = workflow::advance_pausing(&f.registry, &id, runs::now_ms(), |pass| {
        let (second, id, pool) = (second.clone(), id.clone(), pool.clone());
        async move {
            if pass != 0 {
                return;
            }
            // Another process starts attempt 1, its run fails, and the
            // node moves to attempt 2, which the kill switch blocks.
            let run = workflow::advance(&second, &id).await.unwrap();
            assert_eq!(state(&run, "try"), "running");
            end_run(&pool, &run_of(&run, "try"), "failed").await;
            runs::set_kill_switch(&pool, true, "gary").await.unwrap();
            let run = workflow::advance(&second, &id).await.unwrap();
            assert_eq!(state(&run, "try"), "blocked", "{:?}", node(&run, "try"));
            assert_eq!(node(&run, "try").attempt, 2);
            runs::set_kill_switch(&pool, false, "gary").await.unwrap();
        }
    })
    .await
    .unwrap();
    let first = format!("workflow:{id}:try");
    assert_ne!(
        node(&run, "try").state,
        "failed",
        "attempt 2 ended on the run of attempt 1: {:?}",
        node(&run, "try")
    );
    let stored = runs_of_node(&f.pool, &id, "try").await;
    assert_eq!(stored[0], (first.clone(), "failed".to_string()));
    // Attempt 2 runs under its own key.
    let run = workflow::advance(&f.registry, &id).await.unwrap();
    assert_eq!(state(&run, "try"), "running");
    assert_eq!(node(&run, "try").attempt, 2);
    let stored = runs_of_node(&f.pool, &id, "try").await;
    assert_eq!(
        stored,
        vec![
            (first, "failed".to_string()),
            (format!("workflow:{id}:try:2"), "queued".to_string()),
        ]
    );
}

/// "Nothing runs twice": a person's retry of a cancelled node is refused
/// while the run of its previous attempt is still stopping, and allowed
/// once that run ended.
#[tokio::test]
async fn a_retry_waits_until_the_previous_run_stopped() {
    let f = fixture().await;
    save(
        &f,
        "stop",
        json!([
            { "id": "ask", "kind": "approval" },
            { "id": "work", "kind": "agent", "agent": "worker", "prompt": "work",
              "needs": ["ask"] }
        ]),
    )
    .await;
    let run = workflow::start(&f.registry, "stop", "", "gary")
        .await
        .unwrap();
    let run = workflow::approve_node(&f.registry, &run.id, "ask", "gary")
        .await
        .unwrap();
    let first = run_of(&run, "work");
    let claimed = runs::claim(&f.pool, &first, "w1", 60_000).await.unwrap();
    let fence = runs::Fence::of(&claimed).unwrap();
    runs::transition_fenced(&f.pool, &fence, RunState::Running, "started")
        .await
        .unwrap();
    let cancelled = workflow::cancel(&f.registry, &run.id, "gary")
        .await
        .unwrap();
    assert_eq!(state(&cancelled, "work"), "cancelled");
    assert_eq!(run_state_of(&f.pool, &first).await, "cancelling");

    let refused = workflow::retry_node(&f.registry, &run.id, "work", "gary").await;
    let message = refused.expect_err("a second run could start").to_string();
    assert!(
        message.contains(&format!("run {first} is still stopping")),
        "{message}"
    );
    assert_eq!(runs_of_node(&f.pool, &run.id, "work").await.len(), 1);
    let still = workflow::status(&f.pool, &run.id).await.unwrap();
    assert_eq!(still.state, "cancelled");
    assert_eq!(state(&still, "work"), "cancelled");

    runs::transition_fenced(&f.pool, &fence, RunState::Cancelled, "stopped")
        .await
        .unwrap();
    let run = workflow::retry_node(&f.registry, &run.id, "work", "gary")
        .await
        .unwrap();
    assert_eq!(state(&run, "work"), "running");
    assert_eq!(runs_of_node(&f.pool, &run.id, "work").await.len(), 2);
}

/// Review round 5, S1: a second cancel of the workflow run leaves the run
/// that is still stopping as it is. It does not finish it, raise its fence
/// or clear its lease, so a retry of the node stays refused until the
/// worker reported the run stopped.
#[tokio::test]
async fn a_second_cancel_leaves_a_stopping_run_stopping() {
    let f = fixture().await;
    save(
        &f,
        "stop2",
        json!([
            { "id": "ask", "kind": "approval" },
            { "id": "work", "kind": "agent", "agent": "worker", "prompt": "work",
              "needs": ["ask"] }
        ]),
    )
    .await;
    let run = workflow::start(&f.registry, "stop2", "", "gary")
        .await
        .unwrap();
    let run = workflow::approve_node(&f.registry, &run.id, "ask", "gary")
        .await
        .unwrap();
    let first = run_of(&run, "work");
    let claimed = runs::claim(&f.pool, &first, "w1", 60_000).await.unwrap();
    let fence = runs::Fence::of(&claimed).unwrap();
    runs::transition_fenced(&f.pool, &fence, RunState::Running, "started")
        .await
        .unwrap();
    workflow::cancel(&f.registry, &run.id, "gary")
        .await
        .unwrap();
    assert_eq!(run_state_of(&f.pool, &first).await, "cancelling");
    let again = workflow::cancel(&f.registry, &run.id, "gary")
        .await
        .unwrap();
    assert_eq!(again.state, "cancelled");
    assert_eq!(run_state_of(&f.pool, &first).await, "cancelling");
    assert_eq!(audits(&f.pool, "run.cancel").await.len(), 1);

    let refused = workflow::retry_node(&f.registry, &run.id, "work", "gary").await;
    let message = refused.expect_err("a second run could start").to_string();
    assert!(
        message.contains(&format!("run {first} is still stopping")),
        "{message}"
    );
    assert_eq!(runs_of_node(&f.pool, &run.id, "work").await.len(), 1);
    // The worker still holds the run: its fence was not raised.
    runs::transition_fenced(&f.pool, &fence, RunState::Cancelled, "stopped")
        .await
        .unwrap();
    let run = workflow::retry_node(&f.registry, &run.id, "work", "gary")
        .await
        .unwrap();
    assert_eq!(state(&run, "work"), "running");
}

/// Review round 5, S1: a person's cancel of a run that is already
/// cancelling (runCancel) leaves it cancelling. The worker finishes it; a
/// lost worker's lease expires into `unknown_outcome`. A forced
/// `cancelled` would let a retry start while the old process still runs.
#[tokio::test]
async fn a_cancel_of_a_cancelling_run_leaves_it_to_its_worker() {
    let f = fixture().await;
    save(
        &f,
        "stop3",
        json!([
            { "id": "ask", "kind": "approval" },
            { "id": "work", "kind": "agent", "agent": "worker", "prompt": "work",
              "needs": ["ask"] }
        ]),
    )
    .await;
    let run = workflow::start(&f.registry, "stop3", "", "gary")
        .await
        .unwrap();
    let run = workflow::approve_node(&f.registry, &run.id, "ask", "gary")
        .await
        .unwrap();
    let first = run_of(&run, "work");
    let claimed = runs::claim(&f.pool, &first, "w1", 60_000).await.unwrap();
    let fence = runs::Fence::of(&claimed).unwrap();
    runs::transition_fenced(&f.pool, &fence, RunState::Running, "started")
        .await
        .unwrap();
    workflow::cancel(&f.registry, &run.id, "gary")
        .await
        .unwrap();
    let again = runs::cancel(&f.pool, &first, "gary").await.unwrap();
    assert_eq!(again.state, RunState::Cancelling);
    assert!(workflow::retry_node(&f.registry, &run.id, "work", "gary")
        .await
        .is_err());
    runs::transition_fenced(&f.pool, &fence, RunState::Cancelled, "stopped")
        .await
        .unwrap();
}

/// Review round 2, S1: "nothing runs twice" holds for the dependants a
/// retry reopens too. `b` runs because `a` failed; a cancel asks `b`'s run
/// to stop; a retry of `a` is refused while that run is still stopping, so
/// a second failure of `a` cannot start `b` again beside it. Nothing moves
/// on the refusal, and the retry goes through once the run ended.
#[tokio::test]
async fn a_retry_waits_until_a_dependants_run_stopped() {
    let f = fixture().await;
    save(
        &f,
        "fallback",
        json!([
            { "id": "a", "kind": "agent", "agent": "worker", "prompt": "a" },
            { "id": "b", "kind": "agent", "agent": "worker", "prompt": "b", "needs": ["a"],
              "when": { "node": "a", "is": "failed" } }
        ]),
    )
    .await;
    let run = workflow::start(&f.registry, "fallback", "", "gary")
        .await
        .unwrap();
    let id = run.id.clone();
    end_run(&f.pool, &run_of(&run, "a"), "failed").await;
    let run = workflow::advance(&f.registry, &id).await.unwrap();
    assert_eq!(state(&run, "a"), "failed");
    assert_eq!(state(&run, "b"), "running");
    let b_run = run_of(&run, "b");
    let claimed = runs::claim(&f.pool, &b_run, "w1", 60_000).await.unwrap();
    let fence = runs::Fence::of(&claimed).unwrap();
    runs::transition_fenced(&f.pool, &fence, RunState::Running, "started")
        .await
        .unwrap();
    let cancelled = workflow::cancel(&f.registry, &id, "gary").await.unwrap();
    assert_eq!(state(&cancelled, "b"), "cancelled");
    assert_eq!(run_state_of(&f.pool, &b_run).await, "cancelling");

    let refused = workflow::retry_node(&f.registry, &id, "a", "gary").await;
    let message = refused
        .expect_err("a retry reopened b beside its stopping run")
        .to_string();
    assert!(
        message.contains(&format!(
            "node b: the previous attempt's run {b_run} is still stopping"
        )),
        "{message}"
    );
    let still = workflow::status(&f.pool, &id).await.unwrap();
    assert_eq!(still.state, "cancelled");
    assert_eq!(state(&still, "a"), "failed");
    assert_eq!(state(&still, "b"), "cancelled");
    assert_eq!(node(&still, "b").attempt, 1);
    assert_eq!(runs_of_node(&f.pool, &id, "a").await.len(), 1);
    assert_eq!(runs_of_node(&f.pool, &id, "b").await.len(), 1);
    assert!(audits(&f.pool, "workflow.retry").await.is_empty());

    runs::transition_fenced(&f.pool, &fence, RunState::Cancelled, "stopped")
        .await
        .unwrap();
    let run = workflow::retry_node(&f.registry, &id, "a", "gary")
        .await
        .unwrap();
    assert_eq!(state(&run, "a"), "running");
    assert_eq!(state(&run, "b"), "pending");
    // `a` fails again: `b` runs once more, as the only live run of `b`.
    end_run(&f.pool, &run_of(&run, "a"), "failed").await;
    let run = workflow::advance(&f.registry, &id).await.unwrap();
    assert_eq!(state(&run, "b"), "running");
    let stored = runs_of_node(&f.pool, &id, "b").await;
    let live_runs: Vec<_> = stored
        .iter()
        .filter(|(_, state)| !matches!(state.as_str(), "cancelled" | "failed" | "completed"))
        .collect();
    assert_eq!(live_runs.len(), 1, "{stored:?}");
}

async fn run_state_of(pool: &SqlitePool, id: &str) -> String {
    sqlx::query_scalar("SELECT state FROM orch_runs WHERE id = ?1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// `workflowReject`'s reason is at most 2000 characters, on an approval
/// node and on an agent node whose run waits for approval; a longer one is
/// refused with the limit, and nothing moves.
#[tokio::test]
async fn a_reject_reason_longer_than_2000_characters_is_refused() {
    let f = fixture().await;
    save(
        &f,
        "asks",
        json!([
            { "id": "ask", "kind": "approval" },
            { "id": "careful", "kind": "agent", "agent": "careful", "prompt": "go" },
            { "id": "end", "kind": "approval", "needs": ["ask", "careful"] }
        ]),
    )
    .await;
    let run = workflow::start(&f.registry, "asks", "", "gary")
        .await
        .unwrap();
    let long = "x".repeat(2001);
    for node_id in ["ask", "careful"] {
        let refused = workflow::reject_node(&f.registry, &run.id, node_id, "gary", &long).await;
        let message = refused.expect_err("a long reason was stored").to_string();
        assert!(message.contains("2000 characters"), "{message}");
    }
    let still = workflow::status(&f.pool, &run.id).await.unwrap();
    assert_eq!(state(&still, "ask"), "waiting_for_approval");
    assert_eq!(live(&still, "careful"), "approval-required");
    assert!(audits(&f.pool, "workflow.reject").await.is_empty());
    // 2000 characters (not bytes) is the limit itself.
    let most = "é".repeat(2000);
    for node_id in ["ask", "careful"] {
        let run = workflow::reject_node(&f.registry, &run.id, node_id, "gary", &most)
            .await
            .unwrap();
        assert_eq!(state(&run, node_id), "failed");
    }
}

// ------------------------------------------- review round 3 (U6, scenario 8)

/// Scenario 8, the node's own run: an advance read `work` running on run R1
/// of attempt 1; before it steps, a person cancels the workflow run and
/// retries `work`, whose retry starts R2 (attempt 2). The step the advance
/// decided on R1 ("run is failed") changes nothing: attempt 2 stays running
/// on R2 and the workflow run goes on.
#[tokio::test]
async fn an_advance_that_read_the_old_run_does_not_end_the_retried_attempt() {
    let f = fixture().await;
    save(
        &f,
        "own",
        json!([{ "id": "work", "kind": "agent", "agent": "worker", "prompt": "work" }]),
    )
    .await;
    let (_, second) = registry_on(f.dir.path(), &["mock"]).await;
    let run = workflow::start(&f.registry, "own", "", "gary")
        .await
        .unwrap();
    let id = run.id.clone();
    let first = run_of(&run, "work");
    end_run(&f.pool, &first, "failed").await;
    let run = workflow::advance_pausing(&f.registry, &id, later(), |pass| {
        let (second, id) = (second.clone(), id.clone());
        async move {
            if pass == 0 {
                workflow::cancel(&second, &id, "gary").await.unwrap();
                let run = workflow::retry_node(&second, &id, "work", "gary")
                    .await
                    .unwrap();
                assert_eq!(state(&run, "work"), "running");
                assert_eq!(node(&run, "work").attempt, 2);
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(
        state(&run, "work"),
        "running",
        "attempt 2 ended on the run of attempt 1: {:?}",
        node(&run, "work")
    );
    assert_eq!(node(&run, "work").attempt, 2);
    assert_ne!(run_of(&run, "work"), first);
    assert_eq!(
        run.state, "running",
        "the workflow run closed under a live run"
    );
    let stored = runs_of_node(&f.pool, &id, "work").await;
    assert_eq!(
        stored,
        vec![
            (format!("workflow:{id}:work"), "failed".to_string()),
            (format!("workflow:{id}:work:2"), "queued".to_string()),
        ]
    );
    // Attempt 2 ends as its own run does.
    end_run(&f.pool, &run_of(&run, "work"), "completed").await;
    let run = workflow::advance(&f.registry, &id).await.unwrap();
    assert_eq!(state(&run, "work"), "completed");
    assert_eq!(run.state, "completed");
}

/// The reject variant: an advance read the approval-waiting agent node on
/// R1; a person rejects it (R1 cancelled, the node failed) and retries it,
/// whose run R2 waits for approval. The stale "run is cancelled" step
/// changes nothing, so R2 is not orphaned in a cancelled workflow run.
#[tokio::test]
async fn an_advance_that_read_a_rejected_run_does_not_cancel_the_retried_attempt() {
    let f = fixture().await;
    save(
        &f,
        "gated",
        json!([{ "id": "work", "kind": "agent", "agent": "careful", "prompt": "work" }]),
    )
    .await;
    let (_, second) = registry_on(f.dir.path(), &["mock"]).await;
    let run = workflow::start(&f.registry, "gated", "", "gary")
        .await
        .unwrap();
    let id = run.id.clone();
    assert_eq!(live(&run, "work"), "approval-required");
    let run = workflow::advance_pausing(&f.registry, &id, later(), |pass| {
        let (second, id) = (second.clone(), id.clone());
        async move {
            if pass == 0 {
                workflow::reject_node(&second, &id, "work", "gary", "not now")
                    .await
                    .unwrap();
                let run = workflow::retry_node(&second, &id, "work", "gary")
                    .await
                    .unwrap();
                assert_eq!(state(&run, "work"), "running");
                assert_eq!(node(&run, "work").attempt, 2);
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(
        state(&run, "work"),
        "running",
        "attempt 2 ended on the run of attempt 1: {:?}",
        node(&run, "work")
    );
    assert_eq!(run.state, "running");
    assert_eq!(live(&run, "work"), "approval-required");
    let stored = runs_of_node(&f.pool, &id, "work").await;
    assert_eq!(
        stored,
        vec![
            (format!("workflow:{id}:work"), "cancelled".to_string()),
            (
                format!("workflow:{id}:work:2"),
                "waiting_for_approval".to_string()
            ),
        ]
    );
}

/// The retries variant: `work` has a retry of its own. A stale read of the
/// failed R1 does not spend that retry on attempt 2 (which would make a
/// pending attempt 3 and start a second live run for one node).
#[tokio::test]
async fn an_advance_that_read_the_old_run_starts_no_second_live_run() {
    let f = fixture().await;
    save(
        &f,
        "twice",
        json!([{ "id": "work", "kind": "agent", "agent": "worker", "prompt": "work",
                 "retries": 1 }]),
    )
    .await;
    let (_, second) = registry_on(f.dir.path(), &["mock"]).await;
    let run = workflow::start(&f.registry, "twice", "", "gary")
        .await
        .unwrap();
    let id = run.id.clone();
    end_run(&f.pool, &run_of(&run, "work"), "failed").await;
    let run = workflow::advance_pausing(&f.registry, &id, later(), |pass| {
        let (second, id) = (second.clone(), id.clone());
        async move {
            if pass == 0 {
                workflow::cancel(&second, &id, "gary").await.unwrap();
                workflow::retry_node(&second, &id, "work", "gary")
                    .await
                    .unwrap();
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(state(&run, "work"), "running", "{:?}", node(&run, "work"));
    assert_eq!(node(&run, "work").attempt, 2, "{:?}", node(&run, "work"));
    assert_eq!(node(&run, "work").retries_used, 0);
    let live_runs: Vec<_> = runs_of_node(&f.pool, &id, "work")
        .await
        .into_iter()
        .filter(|(_, state)| state != "failed" && state != "cancelled")
        .collect();
    assert_eq!(
        live_runs,
        vec![(format!("workflow:{id}:work:2"), "queued".to_string())],
        "two live runs for one node"
    );
}

/// Review round 6, S1: a person cancels a node's agent run (runCancel) and
/// the worker is lost before it records `cancelled`. The lease expires into
/// `unknown_outcome`, but the person's cancel still holds: the node ends
/// `cancelled`, with or without retries left, no new attempt starts, and
/// the workflow run ends as with any other cancelled node.
#[tokio::test]
async fn a_cancelled_run_whose_worker_is_lost_ends_the_node_cancelled() {
    for (flow, retries) in [("lost1", Some(1)), ("lost0", None)] {
        let f = fixture().await;
        let mut work = json!({ "id": "work", "kind": "agent", "agent": "worker",
                               "prompt": "work", "needs": ["ask"] });
        if let Some(retries) = retries {
            work["retries"] = json!(retries);
        }
        save(&f, flow, json!([{ "id": "ask", "kind": "approval" }, work])).await;
        let run = workflow::start(&f.registry, flow, "", "gary")
            .await
            .unwrap();
        let run = workflow::approve_node(&f.registry, &run.id, "ask", "gary")
            .await
            .unwrap();
        let first = run_of(&run, "work");
        let claimed = runs::claim(&f.pool, &first, "w1", 60_000).await.unwrap();
        let fence = runs::Fence::of(&claimed).unwrap();
        runs::transition_fenced(&f.pool, &fence, RunState::Running, "started")
            .await
            .unwrap();
        let cancelling = runs::cancel(&f.pool, &first, "gary").await.unwrap();
        assert_eq!(cancelling.state, RunState::Cancelling);
        sqlx::query("UPDATE orch_runs SET lease_expires_at = 1 WHERE id = ?1")
            .bind(&first)
            .execute(&f.pool)
            .await
            .unwrap();
        let recovered = runs::recover_expired(&f.pool).await.unwrap();
        assert_eq!(recovered.len(), 1);
        assert_eq!(recovered[0].state, RunState::UnknownOutcome);

        let run = workflow::advance(&f.registry, &run.id).await.unwrap();
        let work = node(&run, "work");
        assert_eq!(work.state, "cancelled", "{flow}: {work:?}");
        assert_eq!(work.attempt, 1, "{flow}: {work:?}");
        assert!(
            !work.message.contains("interrupted by a restart"),
            "{flow}: {}",
            work.message
        );
        assert_eq!(
            runs_of_node(&f.pool, &run.id, "work").await.len(),
            1,
            "{flow}: no new run starts"
        );
        assert_eq!(run.state, "cancelled", "{flow}");
        // A second advance changes nothing.
        let again = workflow::advance(&f.registry, &run.id).await.unwrap();
        assert_eq!(state(&again, "work"), "cancelled");
        assert_eq!(runs_of_node(&f.pool, &run.id, "work").await.len(), 1);
    }
}

/// A run cut off by a restart while running is not a person's cancel: only
/// a `cancelling` run's lease expiry keeps the cancel. Here the node with
/// retries left still makes a new attempt.
#[tokio::test]
async fn a_running_run_whose_worker_is_lost_still_retries() {
    let f = fixture().await;
    save(
        &f,
        "lost2",
        json!([
            { "id": "ask", "kind": "approval" },
            { "id": "work", "kind": "agent", "agent": "worker", "prompt": "work",
              "needs": ["ask"], "retries": 1 }
        ]),
    )
    .await;
    let run = workflow::start(&f.registry, "lost2", "", "gary")
        .await
        .unwrap();
    let run = workflow::approve_node(&f.registry, &run.id, "ask", "gary")
        .await
        .unwrap();
    let first = run_of(&run, "work");
    let claimed = runs::claim(&f.pool, &first, "w1", 60_000).await.unwrap();
    let fence = runs::Fence::of(&claimed).unwrap();
    runs::transition_fenced(&f.pool, &fence, RunState::Running, "started")
        .await
        .unwrap();
    sqlx::query("UPDATE orch_runs SET lease_expires_at = 1 WHERE id = ?1")
        .bind(&first)
        .execute(&f.pool)
        .await
        .unwrap();
    runs::recover_expired(&f.pool).await.unwrap();
    let run = workflow::advance(&f.registry, &run.id).await.unwrap();
    assert_eq!(node(&run, "work").attempt, 2, "{:?}", node(&run, "work"));
    assert_ne!(run_of(&run, "work"), first);
}

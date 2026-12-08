//! SPEC-10 slice 10-A: engine safety. A missing node row is an error, not a
//! panic (G13); `advance_all` moves every run on when one fails (G13); a
//! cancelled agent run ends its workflow `cancelled` (G11, scenario 6); a
//! failure the executor retries is never read as `failed` (G13, U6); and
//! advancers and a cancel that race on two pools start no run in a cancelled
//! workflow run and no run twice (U6, scenario 8).

use ax_orchestrator::exec::{self, Enforced, ExecOptions, ShellRuntime};
use ax_orchestrator::runs::{self, NewRun};
use ax_orchestrator::workflow::{self, Workflow, WorkflowRun};
use ax_orchestrator::{AgentDefinition, ModuleStatus, Registry, Scope};
use serde_json::json;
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
/// another process as far as the database can tell.
async fn registry_on(dir: &std::path::Path) -> (SqlitePool, Registry) {
    let pool = open(dir.join("ax.db")).await;
    let registry = Registry::new(open(dir.join("global.db")).await, Some(pool.clone()))
        .with_module(Arc::new(ModuleStatus::on()))
        .with_runtime("mock");
    (pool, registry)
}

async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let (pool, registry) = registry_on(dir.path()).await;
    for (id, retries) in [("worker", 0), ("flaky", 1)] {
        let definition: AgentDefinition = serde_json::from_value(json!({
            "id": id, "name": id, "vendor": "mock",
            "permissions": { "filesystem": "write", "network": "any", "gitCommit": true,
                             "gitPush": true, "deploy": true },
            "grants": { "git": "unenforced-accepted", "deploy": "unenforced-accepted" },
            "executionPolicy": { "maxRetries": retries } }))
        .unwrap();
        registry
            .create(Scope::Project, definition, "gary")
            .await
            .unwrap();
        registry.set_enabled(id, true).await.unwrap();
    }
    Fixture {
        dir,
        pool,
        registry,
    }
}

async fn save(f: &Fixture, id: &str, nodes: serde_json::Value) {
    let flow: Workflow =
        serde_json::from_value(json!({ "id": id, "name": id, "nodes": nodes })).unwrap();
    workflow::save(&f.registry, flow, "gary").await.unwrap();
}

fn state<'a>(run: &'a WorkflowRun, node: &str) -> &'a str {
    &run.nodes.iter().find(|n| n.node == node).unwrap().state
}

fn run_of(run: &WorkflowRun, node: &str) -> String {
    run.nodes
        .iter()
        .find(|n| n.node == node)
        .unwrap()
        .run_id
        .clone()
        .unwrap()
}

async fn run_state(pool: &SqlitePool, id: &str) -> String {
    sqlx::query_scalar("SELECT state FROM orch_runs WHERE id = ?1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// G13: a node row that is gone (a damaged or hand-edited database) is an
/// error the caller can report, never a panic of the service.
#[tokio::test]
async fn a_missing_node_row_is_an_error_not_a_panic() {
    let f = fixture().await;
    save(
        &f,
        "pair",
        json!([
            { "id": "ask", "kind": "approval" },
            { "id": "after", "kind": "wait", "secs": 1, "needs": ["ask"] }
        ]),
    )
    .await;
    let run = workflow::start(&f.registry, "pair", "", "gary")
        .await
        .unwrap();
    sqlx::query("DELETE FROM orch_workflow_nodes WHERE workflow_run_id = ?1 AND node_id = 'ask'")
        .bind(&run.id)
        .execute(&f.pool)
        .await
        .unwrap();
    let advanced = workflow::advance(&f.registry, &run.id).await;
    let error = advanced.expect_err("a missing node row must be an error");
    assert!(error.to_string().contains("ask"), "{error}");
}

/// G13: one workflow run that cannot be advanced does not stop the others;
/// its error is audited once, not on every tick.
#[tokio::test]
async fn advance_all_moves_every_run_on_when_one_fails() {
    let f = fixture().await;
    save(
        &f,
        "pause",
        json!([{ "id": "hold", "kind": "wait", "secs": 3600 }]),
    )
    .await;
    let broken = workflow::start(&f.registry, "pause", "", "gary")
        .await
        .unwrap();
    let good = workflow::start(&f.registry, "pause", "", "gary")
        .await
        .unwrap();
    assert_eq!(state(&good, "hold"), "running");
    // The good run's wait is over; the broken run's body no longer parses.
    sqlx::query("UPDATE orch_workflow_nodes SET ready_at = 0 WHERE workflow_run_id = ?1")
        .bind(&good.id)
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE orch_workflow_runs SET body = '{' WHERE id = ?1")
        .bind(&broken.id)
        .execute(&f.pool)
        .await
        .unwrap();
    for _ in 0..2 {
        let advanced = workflow::advance_all(&f.registry).await;
        assert!(advanced.is_ok(), "one bad run stops the tick: {advanced:?}");
    }
    let good = workflow::status(&f.pool, &good.id).await.unwrap();
    assert_eq!(good.state, "completed");
    let audited: Vec<(String, String)> = sqlx::query_as(
        "SELECT subject, detail FROM orch_audit WHERE action = 'workflow.advance_failed'",
    )
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(audited.len(), 1, "audited once: {audited:?}");
    assert_eq!(audited[0].0, broken.id);
}

/// G11, scenario 6: a cancelled agent run cancels its node, and the workflow
/// run ends `cancelled`, not `completed`.
#[tokio::test]
async fn a_cancelled_agent_run_ends_the_workflow_cancelled() {
    let f = fixture().await;
    save(
        &f,
        "ship",
        json!([
            { "id": "build", "kind": "agent", "prompt": "go", "agent": "worker" },
            { "id": "gate", "kind": "approval", "needs": ["build"] }
        ]),
    )
    .await;
    let run = workflow::start(&f.registry, "ship", "", "gary")
        .await
        .unwrap();
    runs::cancel(&f.pool, &run_of(&run, "build"), "gary")
        .await
        .unwrap();
    let run = workflow::advance(&f.registry, &run.id).await.unwrap();
    assert_eq!(state(&run, "build"), "cancelled");
    assert_eq!(state(&run, "gate"), "skipped");
    assert_eq!(run.state, "cancelled");
}

/// G13, U6: the executor stores a failed attempt and its requeue together.
/// A crash (here: a refused write) between the two leaves the run as it was,
/// so a workflow tick never reads `failed` for a run that is retried, and
/// the node is not failed.
#[tokio::test]
async fn a_failure_the_executor_retries_is_never_read_as_failed() {
    let f = fixture().await;
    save(
        &f,
        "retry",
        json!([{ "id": "try", "kind": "agent", "prompt": "go", "agent": "flaky" }]),
    )
    .await;
    let runtime = ShellRuntime {
        vendor: "mock".into(),
        script: "exit 3".into(),
        enforced: Enforced::default(),
    };
    let options = ExecOptions {
        poll: Duration::from_millis(50),
        ..ExecOptions::local(f.dir.path(), true)
    };

    // Without a crash: the failed attempt is queued again; the node runs on.
    let run = workflow::start(&f.registry, "retry", "", "gary")
        .await
        .unwrap();
    let id = run_of(&run, "try");
    let _ = exec::work_once(&f.registry, &options, Some(&runtime)).await;
    assert_eq!(run_state(&f.pool, &id).await, "queued");
    let run = workflow::advance(&f.registry, &run.id).await.unwrap();
    assert_eq!(state(&run, "try"), "running");
    workflow::cancel(&f.registry, &run.id, "gary")
        .await
        .unwrap();

    // A crash after the failure and before the requeue.
    sqlx::query(
        "CREATE TRIGGER crash_before_retry BEFORE INSERT ON orch_run_events
         WHEN NEW.to_state = 'retrying'
         BEGIN SELECT RAISE(ABORT, 'crash between the failure and its retry'); END",
    )
    .execute(&f.pool)
    .await
    .unwrap();
    let run = workflow::start(&f.registry, "retry", "", "gary")
        .await
        .unwrap();
    let id = run_of(&run, "try");
    let _ = exec::work_once(&f.registry, &options, Some(&runtime)).await;
    let run = workflow::advance(&f.registry, &run.id).await.unwrap();
    assert_ne!(
        run_state(&f.pool, &id).await,
        "failed",
        "a run that is retried was stored as failed"
    );
    assert_eq!(state(&run, "try"), "running", "the tick failed the node");
    assert_eq!(run.state, "running");
}

/// U6: a run for a node of a workflow run that was cancelled meanwhile is
/// refused inside the transaction that would store it. This is the step an
/// advancer takes after it read the node as pending and a cancel committed.
#[tokio::test]
async fn a_run_for_a_node_of_a_cancelled_workflow_run_is_refused() {
    let f = fixture().await;
    save(
        &f,
        "ship",
        json!([
            { "id": "ask", "kind": "approval" },
            { "id": "build", "kind": "agent", "prompt": "go", "agent": "worker", "needs": ["ask"] }
        ]),
    )
    .await;
    let run = workflow::start(&f.registry, "ship", "", "gary")
        .await
        .unwrap();
    workflow::cancel(&f.registry, &run.id, "gary")
        .await
        .unwrap();
    let late = runs::create_run(
        &f.registry,
        NewRun {
            agent_id: "worker".into(),
            trigger_kind: "workflow".into(),
            workflow_run_id: Some(run.id.clone()),
            node_id: Some("build".into()),
            idempotency_key: Some(format!("workflow:{}:build", run.id)),
            ..NewRun::default()
        },
    )
    .await;
    assert!(late.is_err(), "a run was stored: {late:?}");
    let stored: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM orch_runs WHERE workflow_run_id = ?1")
            .bind(&run.id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(stored, 0);
    let run = workflow::status(&f.pool, &run.id).await.unwrap();
    assert_eq!(state(&run, "build"), "cancelled");
}

/// Scenario 8: two advancers on two pools (as a service tick and an MCP or
/// CLI approve in another process) and a cancel race, many times. No agent
/// run is left that could start in a cancelled workflow run, and no node has
/// more than one run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn advancers_and_a_cancel_on_two_pools_start_nothing_in_a_cancelled_workflow() {
    let f = fixture().await;
    save(
        &f,
        "fan",
        json!([
            { "id": "gate", "kind": "approval" },
            { "id": "a", "kind": "agent", "prompt": "go", "agent": "worker", "needs": ["gate"] },
            { "id": "b", "kind": "agent", "prompt": "go", "agent": "worker", "needs": ["gate"] },
            { "id": "c", "kind": "agent", "prompt": "go", "agent": "worker", "needs": ["gate"] },
            { "id": "d", "kind": "agent", "prompt": "go", "agent": "worker", "needs": ["gate"] },
            { "id": "e", "kind": "agent", "prompt": "go", "agent": "worker", "needs": ["a", "b"] }
        ]),
    )
    .await;
    let (_, second) = registry_on(f.dir.path()).await;
    let mut with_runs = 0;
    for round in 0..60u32 {
        let run = workflow::start(&f.registry, "fan", "", "gary")
            .await
            .unwrap();
        let id = run.id.clone();
        let approver = {
            let registry = f.registry.clone();
            let id = id.clone();
            tokio::spawn(async move {
                let _ = workflow::approve_node(&registry, &id, "gate", "gary").await;
                for _ in 0..3 {
                    workflow::advance(&registry, &id).await.unwrap();
                }
            })
        };
        let ticker = {
            let registry = second.clone();
            let id = id.clone();
            tokio::spawn(async move {
                for _ in 0..4 {
                    workflow::advance(&registry, &id).await.unwrap();
                    tokio::task::yield_now().await;
                }
            })
        };
        let canceller = {
            let registry = second.clone();
            let id = id.clone();
            tokio::spawn(async move {
                // From before the approve to after the runs are stored.
                tokio::time::sleep(Duration::from_millis(u64::from(round % 12) * 3)).await;
                workflow::cancel(&registry, &id, "gary").await.unwrap();
            })
        };
        let (a, b, c) = tokio::join!(approver, ticker, canceller);
        a.unwrap();
        b.unwrap();
        c.unwrap();
        // Late advancers find nothing to do.
        workflow::advance(&f.registry, &id).await.unwrap();
        workflow::advance(&second, &id).await.unwrap();

        let run = workflow::status(&f.pool, &id).await.unwrap();
        assert_eq!(run.state, "cancelled", "round {round}");
        for node in &run.nodes {
            assert!(
                matches!(node.state.as_str(), "cancelled" | "completed" | "skipped"),
                "round {round}: node {} is {} in a cancelled workflow run",
                node.node,
                node.state
            );
        }
        let stored: Vec<(String, String, String)> =
            sqlx::query_as("SELECT id, node_id, state FROM orch_runs WHERE workflow_run_id = ?1")
                .bind(&id)
                .fetch_all(&f.pool)
                .await
                .unwrap();
        for (run_id, node, state) in &stored {
            assert_eq!(
                state, "cancelled",
                "round {round}: run {run_id} of node {node} could still start"
            );
        }
        let mut nodes: Vec<&str> = stored.iter().map(|(_, node, _)| node.as_str()).collect();
        nodes.sort();
        let all = nodes.len();
        nodes.dedup();
        assert_eq!(all, nodes.len(), "round {round}: a node has two runs");
        with_runs += usize::from(all > 0);
    }
    // Both orders happened: runs stored before the cancel (and cancelled by
    // it) and a cancel before any run.
    assert!(
        (1..60).contains(&with_runs),
        "rounds with runs: {with_runs}"
    );
}

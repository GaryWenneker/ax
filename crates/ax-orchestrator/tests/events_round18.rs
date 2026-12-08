//! Review 09-18: a `replace` run that waits for approval replaces nothing until it is approved.
use ax_orchestrator::runs::{self, Fence, RunState};
use ax_orchestrator::schedule::{self, Schedule};
use ax_orchestrator::{AgentDefinition, ModuleStatus, Registry, Scope};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use std::sync::Arc;

async fn open(path: std::path::PathBuf) -> sqlx::SqlitePool {
    SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal),
        )
        .await
        .unwrap()
}

async fn setup() -> (tempfile::TempDir, sqlx::SqlitePool, Registry, runs::Run) {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(dir.path().join("ax.db")).await;
    let registry = Registry::new(open(dir.path().join("global.db")).await, Some(pool.clone()))
        .with_module(Arc::new(ModuleStatus::on()))
        .with_runtime("mock");
    let definition: AgentDefinition = serde_json::from_value(json!({
        "id": "site", "name": "site", "vendor": "mock",
        "executionPolicy": { "requiresApproval": true },
        "permissions": { "filesystem": "write", "network": "any" } }))
    .unwrap();
    registry
        .create(Scope::Project, definition, "gary")
        .await
        .unwrap();
    registry.set_enabled("site", true).await.unwrap();
    let s: Schedule = serde_json::from_value(json!({
        "id": "man", "agent": "site", "prompt": "go", "overlap": "replace",
        "trigger": { "kind": "manual" } }))
    .unwrap();
    schedule::save(&registry, s, "gary").await.unwrap();
    let r1 = schedule::trigger_with_request(&registry, "man", "gary", Some("a"))
        .await
        .unwrap();
    println!("r1 created: {}", r1.state.as_str());
    let r1 = runs::approve_run(&registry, &r1.id, "gary").await.unwrap();
    println!("r1 approved: {}", r1.state.as_str());
    let claimed = runs::claim(&pool, &r1.id, "w1", 60_000).await.unwrap();
    let fence = Fence::of(&claimed).unwrap();
    runs::transition_fenced(&pool, &fence, RunState::Running, "started")
        .await
        .unwrap();
    (dir, pool, registry, r1)
}

/// A run waiting for approval will not run yet, so the running run stays.
#[tokio::test]
async fn a_run_waiting_for_approval_does_not_replace_the_running_run() {
    let (_dir, pool, registry, r1) = setup().await;
    let r2 = schedule::trigger_with_request(&registry, "man", "gary", Some("b"))
        .await
        .unwrap();
    assert_eq!(r2.state, RunState::WaitingForApproval);
    let r1_now = runs::get_run(&pool, &r1.id).await.unwrap();
    assert_eq!(
        r1_now.state,
        RunState::Running,
        "replace stopped a running run for a run nobody approved"
    );
    // Declined: the schedule still has its running run.
    runs::cancel(&pool, &r2.id, "gary").await.unwrap();
    assert_eq!(
        runs::get_run(&pool, &r1.id).await.unwrap().state,
        RunState::Running
    );
}

/// Once approved the new run will run, so it replaces the running one then.
#[tokio::test]
async fn approving_the_waiting_run_replaces_the_running_run() {
    let (_dir, pool, registry, r1) = setup().await;
    let r2 = schedule::trigger_with_request(&registry, "man", "gary", Some("b"))
        .await
        .unwrap();
    let r2 = runs::approve_run(&registry, &r2.id, "gary").await.unwrap();
    assert_eq!(r2.state, RunState::Queued);
    assert_eq!(
        runs::get_run(&pool, &r1.id).await.unwrap().state,
        RunState::Cancelling
    );
}

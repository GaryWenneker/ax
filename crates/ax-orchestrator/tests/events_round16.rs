//! Review 09-16: replace cancels a claimed (preparing) run; every approval is an event.
use ax_orchestrator::runs;
use ax_orchestrator::schedule::{self, Schedule};
use ax_orchestrator::sources;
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

async fn fixture() -> (tempfile::TempDir, sqlx::SqlitePool, Registry) {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(dir.path().join("ax.db")).await;
    let registry = Registry::new(open(dir.path().join("global.db")).await, Some(pool.clone()))
        .with_module(Arc::new(ModuleStatus::on()))
        .with_runtime("mock");
    let definition: AgentDefinition = serde_json::from_value(json!({
        "id": "site", "name": "site", "vendor": "mock",
        "permissions": { "filesystem": "write", "network": "any" } }))
    .unwrap();
    registry
        .create(Scope::Project, definition, "gary")
        .await
        .unwrap();
    registry.set_enabled("site", true).await.unwrap();
    (dir, pool, registry)
}

/// overlap replace: a run that a worker has claimed (preparing: context,
/// worktree) is cancelled by a new fire, as a queued or running one is.
#[tokio::test]
async fn replace_cancels_a_preparing_run() {
    let (_dir, pool, registry) = fixture().await;
    let s: Schedule = serde_json::from_value(json!({
        "id": "man", "agent": "site", "prompt": "go", "overlap": "replace",
        "trigger": { "kind": "manual" } }))
    .unwrap();
    schedule::save(&registry, s, "gary").await.unwrap();
    let r1 = schedule::trigger_with_request(&registry, "man", "gary", Some("a"))
        .await
        .unwrap();
    println!("r1 after create: {}", r1.state.as_str());
    let claimed = runs::claim(&pool, &r1.id, "w1", 60_000).await.unwrap();
    println!("r1 claimed: {}", claimed.state.as_str());
    let r2 = schedule::trigger_with_request(&registry, "man", "gary", Some("b"))
        .await
        .unwrap();
    let r1_now = runs::get_run(&pool, &r1.id).await.unwrap();
    let r2_now = runs::get_run(&pool, &r2.id).await.unwrap();
    println!(
        "after replace fire: r1 {} r2 {}",
        r1_now.state.as_str(),
        r2_now.state.as_str()
    );
    assert_eq!(
        r1_now.state.as_str(),
        "cancelled",
        "replace must cancel the preparing run"
    );
}

/// Approving a spec version that was approved before (v3, then v4, then v3
/// again) is a change, so each approval is its own spec.approved event.
#[tokio::test]
async fn approving_an_earlier_version_again_is_an_event() {
    let (dir, pool, _registry) = fixture().await;
    sqlx::query("CREATE TABLE approval_events (artifact_kind TEXT, artifact_id TEXT, version INTEGER, action TEXT)")
        .execute(&pool).await.unwrap();
    assert!(sources::poll(&pool, dir.path()).await.unwrap().is_empty());
    let mut count = Vec::new();
    for version in [3, 4, 3] {
        sqlx::query("INSERT INTO approval_events VALUES ('spec', 'billing', ?1, 'approved')")
            .bind(version)
            .execute(&pool)
            .await
            .unwrap();
        let emitted = sources::poll(&pool, dir.path()).await.unwrap();
        let ids: Vec<String> = emitted.iter().map(|e| e.id.clone()).collect();
        count.push(ids);
    }
    println!("{count:?}");
    let all = ax_orchestrator::events::list(&pool, 50).await.unwrap();
    let approved: Vec<_> = all.iter().filter(|e| e.r#type == "spec.approved").collect();
    println!("spec.approved events stored: {}", approved.len());
    assert_eq!(approved.len(), 3, "each approval is an event");
}

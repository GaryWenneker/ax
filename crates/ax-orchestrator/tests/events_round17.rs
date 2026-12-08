//! Review 09-17: replace cancels a run that a worker starts while the cancel is under way.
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn replace_cancels_a_run_that_starts_while_it_is_cancelled() {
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
    let s: Schedule = serde_json::from_value(json!({
        "id": "man", "agent": "site", "prompt": "go", "overlap": "replace",
        "trigger": { "kind": "manual" } }))
    .unwrap();
    schedule::save(&registry, s, "gary").await.unwrap();
    let registry = Arc::new(registry);
    let mut hits = 0;
    let mut won = 0;
    let mut lost = 0;
    let mut prev = schedule::trigger_with_request(&registry, "man", "gary", Some("r0"))
        .await
        .unwrap();
    for i in 1..400 {
        // Finish any still-active earlier runs so each round starts clean.
        let claimed = match runs::claim(&pool, &prev.id, "w1", 60_000).await {
            Ok(r) => r,
            Err(_) => {
                prev = schedule::trigger_with_request(
                    &registry,
                    "man",
                    "gary",
                    Some(&format!("x{i}")),
                )
                .await
                .unwrap();
                continue;
            }
        };
        let fence = Fence::of(&claimed).unwrap();
        let p2 = pool.clone();
        let worker = tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_micros(
                ((i * 37) % 400) as u64 * 25,
            ))
            .await;
            runs::transition_fenced(&p2, &fence, RunState::Running, "started").await
        });
        let reg = registry.clone();
        let fire = tokio::spawn(async move {
            schedule::trigger_with_request(&reg, "man", "gary", Some(&format!("r{i}")))
                .await
                .unwrap()
        });
        let started = worker.await.unwrap();
        if started.is_ok() {
            won += 1
        } else {
            lost += 1
        }
        let next = fire.await.unwrap();
        let old = runs::get_run(&pool, &prev.id).await.unwrap();
        if started.is_ok() && old.state == RunState::Running {
            hits += 1;
            let ev: Vec<String> = runs::events(&pool, &old.id)
                .await
                .unwrap()
                .iter()
                .map(|e| e.message.clone())
                .collect();
            println!(
                "round {i}: old run still running; new run {} is {}; old run events {:?}",
                next.id,
                next.state.as_str(),
                ev
            );
            let _ = runs::transition_by_person(&pool, &old.id, RunState::Cancelling, "t").await;
        }
        prev = next;
    }
    println!("hits: {hits} won {won} lost {lost}");
    assert_eq!(hits, 0, "replace left an older run running");
}

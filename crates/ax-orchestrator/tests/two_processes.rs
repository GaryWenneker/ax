//! SPEC-09 scenario 12 (U9, G23) with two real operating-system processes.
//!
//! The service lease lets only one process schedule a project, and there is
//! no flag to bypass it (`ax schedule serve --once` refuses to run next to a
//! lease holder). The duplicates this test is about are what happens when
//! that lease is bypassed anyway: two processes that each run the scheduler
//! and the events engine against the same database file.
//!
//! Design: this test binary re-runs itself (`std::env::current_exe()`) twice
//! as children, each running only `worker_ticks_and_processes_the_shared_database`
//! with the database folder in an environment variable. Each child opens
//! its own pools and registry (nothing is shared in memory), waits for a
//! start file so both begin together, delivers one keyed event 25 times,
//! and ticks three fire times of an every-minute schedule and the events
//! engine. Without that variable the worker test returns at once, so a plain
//! `cargo test` runs it as a no-op. The parent then counts: exactly one run
//! per fire time and per event, and one event and one run for the keyed
//! delivery made 50 times.

use ax_orchestrator::events::{self, NewEvent};
use ax_orchestrator::runs::{self, Run};
use ax_orchestrator::schedule::{self, Schedule};
use ax_orchestrator::{AgentDefinition, ModuleStatus, Registry, Scope};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The project folder a child works on; unset outside a child.
const DIR_VAR: &str = "AX_ORCH_TWO_PROCESS_DIR";
/// The first fire time of the every-minute schedule.
const DUE_VAR: &str = "AX_ORCH_TWO_PROCESS_DUE";
const WORKER: &str = "worker_ticks_and_processes_the_shared_database";

async fn open(path: std::path::PathBuf) -> SqlitePool {
    SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal)
                .busy_timeout(Duration::from_secs(30)),
        )
        .await
        .unwrap()
}

async fn registry_on(dir: &Path) -> (SqlitePool, Registry) {
    let pool = open(dir.join("ax.db")).await;
    let registry = Registry::new(open(dir.join("global.db")).await, Some(pool.clone()))
        .with_module(Arc::new(ModuleStatus::on()))
        .with_runtime("mock");
    (pool, registry)
}

fn custom(kind: &str, payload: serde_json::Value, key: Option<&str>) -> NewEvent {
    NewEvent {
        r#type: kind.into(),
        source: "watcher".into(),
        payload,
        dedupe_key: key.map(str::to_string),
        causation_run: None,
    }
}

/// Not a test on its own: the body of one child process (see the module
/// documentation). Returns at once when it is not run as a child.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn worker_ticks_and_processes_the_shared_database() {
    let (Some(dir), Some(due)) = (std::env::var_os(DIR_VAR), std::env::var_os(DUE_VAR)) else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let due: i64 = due.to_str().unwrap().parse().unwrap();
    let (pool, registry) = registry_on(&dir).await;
    let deadline = Instant::now() + Duration::from_secs(60);
    while !dir.join("go").exists() {
        assert!(Instant::now() < deadline, "no start signal");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    for n in 0..25 {
        events::emit(
            &pool,
            custom("custom.delivery", json!({ "n": n }), Some("delivery-7")),
        )
        .await
        .unwrap();
    }
    for minute in 0..3 {
        schedule::tick(&registry, due + minute * 60_000)
            .await
            .unwrap();
        events::process(&registry).await.unwrap();
    }
    // Until nothing is left: the other process may still be handing over.
    events::process(&registry).await.unwrap();
}

async fn runs_of(pool: &SqlitePool, schedule: &str) -> Vec<Run> {
    runs::list_runs(pool, None, Some(schedule), 10_000)
        .await
        .unwrap()
}

async fn save(registry: &Registry, body: serde_json::Value) -> schedule::ScheduleRecord {
    let schedule: Schedule = serde_json::from_value(body).unwrap();
    let id = schedule.id.clone();
    schedule::save(registry, schedule, "gary").await.unwrap();
    schedule::set_enabled(registry, &id, true, "gary")
        .await
        .unwrap()
}

#[tokio::test]
async fn two_processes_that_bypass_the_lease_start_one_run_per_fire_time_and_event() {
    if std::env::var_os(DIR_VAR).is_some() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (pool, registry) = registry_on(dir.path()).await;
    for id in ["site", "docs"] {
        let definition: AgentDefinition = serde_json::from_value(json!({
            "id": id, "name": id, "vendor": "mock",
            "permissions": { "filesystem": "write", "network": "any" } }))
        .unwrap();
        registry
            .create(Scope::Project, definition, "gary")
            .await
            .unwrap();
        registry.set_enabled(id, true).await.unwrap();
    }
    save(
        &registry,
        json!({ "id": "both", "agent": "site", "overlap": "parallel", "maxConcurrent": 100,
            "maxRunsPerHour": 3600,
            "trigger": { "kind": "event", "eventType": "custom.ping" } }),
    )
    .await;
    save(
        &registry,
        json!({ "id": "once", "agent": "site", "overlap": "parallel", "maxConcurrent": 100,
            "trigger": { "kind": "event", "eventType": "custom.delivery" } }),
    )
    .await;
    let due = save(
        &registry,
        json!({ "id": "every", "agent": "docs", "overlap": "parallel", "maxConcurrent": 100,
            "trigger": { "kind": "cron", "expression": "* * * * *" } }),
    )
    .await
    .next_run_at
    .unwrap();
    let mut pings = Vec::new();
    for n in 0..40 {
        pings.push(
            events::emit(&pool, custom("custom.ping", json!({ "n": n }), None))
                .await
                .unwrap()
                .id,
        );
    }

    let exe = std::env::current_exe().unwrap();
    let mut children: Vec<std::process::Child> = (0..2)
        .map(|_| {
            std::process::Command::new(&exe)
                .args([WORKER, "--exact", "--nocapture", "--test-threads=1"])
                .env(DIR_VAR, dir.path())
                .env(DUE_VAR, due.to_string())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    let pids: Vec<u32> = children.iter().map(std::process::Child::id).collect();
    assert_ne!(pids[0], pids[1]);
    assert_ne!(pids[0], std::process::id());
    std::fs::write(dir.path().join("go"), "").unwrap();
    for child in children.drain(..) {
        let out = child.wait_with_output().unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.status.success(), "a child failed: {text}");
        // The child really ran the worker (and not zero tests).
        assert!(text.contains("1 passed"), "{text}");
    }

    let timed = runs_of(&pool, "every").await;
    let mut refs: Vec<_> = timed.iter().map(|run| run.trigger_ref.clone()).collect();
    refs.sort();
    refs.dedup();
    assert_eq!(timed.len(), 3, "one run per fire time: {refs:?}");
    assert_eq!(refs.len(), 3);
    assert_eq!(runs_of(&pool, "both").await.len(), 40, "one run per event");
    for id in &pings {
        let outcomes = events::outcomes(&pool, id).await.unwrap();
        assert_eq!(outcomes.len(), 1, "{outcomes:?}");
        assert_eq!(outcomes[0].outcome, "started");
    }
    let delivered: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM orch_events WHERE type = 'custom.delivery'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(delivered, 1, "one event for 50 deliveries of one key");
    assert_eq!(runs_of(&pool, "once").await.len(), 1, "one run");
}

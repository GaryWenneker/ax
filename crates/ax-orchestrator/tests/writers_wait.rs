//! After-phase fix batch 11, part 2: a worker's write transaction waits for
//! another writer, as the pool's busy timeout says, instead of failing at once
//! with "database is locked" (EVIDENCE-11 part C found `workflow::delete`
//! failing this way). A transaction that reads first and then writes cannot
//! wait: SQLite refuses its upgrade at once. Each test holds the write lock on
//! a second connection for 500 ms while the write under test runs.

use ax_orchestrator::runs::{self, Fence, NewRun};
use ax_orchestrator::{AgentDefinition, Registry, Scope};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::Connection;
use std::time::Duration;

struct Fixture {
    dir: tempfile::TempDir,
    pool: sqlx::SqlitePool,
    registry: Registry,
}

async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let open = |name: &str| {
        SqlitePoolOptions::new().connect_with(
            SqliteConnectOptions::new()
                .filename(dir.path().join(name))
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal)
                .busy_timeout(Duration::from_secs(10)),
        )
    };
    let pool = open("ax.db").await.unwrap();
    let registry = Registry::new(open("global.db").await.unwrap(), Some(pool.clone()))
        .with_module(std::sync::Arc::new(ax_orchestrator::ModuleStatus::on()))
        .with_runtime("mock");
    let definition: AgentDefinition = serde_json::from_value(json!({
        "id": "worker", "name": "worker", "vendor": "mock",
        "permissions": { "filesystem": "write", "network": "any" } }))
    .unwrap();
    registry
        .create(Scope::Project, definition, "gary")
        .await
        .unwrap();
    registry.set_enabled("worker", true).await.unwrap();
    Fixture {
        dir,
        pool,
        registry,
    }
}

async fn queue(f: &Fixture) -> runs::Run {
    runs::create_run(
        &f.registry,
        NewRun {
            agent_id: "worker".into(),
            prompt: "task".into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await
    .unwrap()
}

/// Another connection takes the write lock now and gives it back after 500 ms.
async fn hold_write_lock(f: &Fixture) -> tokio::task::JoinHandle<()> {
    let mut other = sqlx::SqliteConnection::connect_with(
        &SqliteConnectOptions::new()
            .filename(f.dir.path().join("ax.db"))
            .journal_mode(SqliteJournalMode::Wal),
    )
    .await
    .unwrap();
    sqlx::query("BEGIN IMMEDIATE")
        .execute(&mut other)
        .await
        .unwrap();
    // A row written under the lock, so the store changes while the write
    // under test waits (a stale snapshot would then be refused, too).
    sqlx::query("CREATE TABLE IF NOT EXISTS measure_other (x INTEGER)")
        .execute(&mut other)
        .await
        .unwrap();
    sqlx::query("INSERT INTO measure_other (x) VALUES (1)")
        .execute(&mut other)
        .await
        .unwrap();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        sqlx::query("COMMIT").execute(&mut other).await.unwrap();
    })
}

#[tokio::test]
async fn a_log_batch_waits_for_another_writer_and_keeps_every_line() {
    let f = fixture().await;
    let run = queue(&f).await;
    let claimed = runs::claim(&f.pool, &run.id, "worker-a", 60_000)
        .await
        .unwrap();
    let fence = Fence::of(&claimed).unwrap();
    runs::append_logs(&f.pool, &fence, &[("stdout".into(), "first".into())])
        .await
        .unwrap();
    let holder = hold_write_lock(&f).await;
    let lines: Vec<(String, String)> = (0..3)
        .map(|n| ("stdout".to_string(), format!("line {n}")))
        .collect();
    let appended = runs::append_logs(&f.pool, &fence, &lines).await;
    holder.await.unwrap();
    appended.unwrap();
    let stored = runs::logs(&f.pool, &run.id, 0).await.unwrap();
    let texts: Vec<&str> = stored.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(texts, ["first", "line 0", "line 1", "line 2"]);
    let seqs: Vec<i64> = stored.iter().map(|line| line.seq).collect();
    assert_eq!(seqs, [1, 2, 3, 4]);
}

#[tokio::test]
async fn a_claim_waits_for_another_writer() {
    let f = fixture().await;
    let run = queue(&f).await;
    let holder = hold_write_lock(&f).await;
    let claimed = runs::claim_next_within(&f.pool, "worker-a", 60_000, Some(2)).await;
    holder.await.unwrap();
    let claimed = claimed.unwrap().expect("the queued run is claimed");
    assert_eq!(claimed.id, run.id);
}

#[tokio::test]
async fn a_claim_of_one_run_waits_for_another_writer() {
    let f = fixture().await;
    let run = queue(&f).await;
    let holder = hold_write_lock(&f).await;
    let claimed = runs::claim_within(&f.pool, &run.id, "worker-a", 60_000, Some(2)).await;
    holder.await.unwrap();
    assert_eq!(claimed.unwrap().id, run.id);
}

#[tokio::test]
async fn a_worker_note_waits_for_another_writer() {
    let f = fixture().await;
    let run = queue(&f).await;
    let claimed = runs::claim(&f.pool, &run.id, "worker-a", 60_000)
        .await
        .unwrap();
    let fence = Fence::of(&claimed).unwrap();
    let holder = hold_write_lock(&f).await;
    let noted = runs::note_fenced(&f.pool, &fence, "context could not be built").await;
    holder.await.unwrap();
    noted.unwrap();
    let events = runs::events(&f.pool, &run.id).await.unwrap();
    assert!(events
        .iter()
        .any(|event| event.message == "context could not be built"));
}

#[tokio::test]
async fn a_heartbeat_waits_for_another_writer() {
    let f = fixture().await;
    let run = queue(&f).await;
    let claimed = runs::claim(&f.pool, &run.id, "worker-a", 60_000)
        .await
        .unwrap();
    let fence = Fence::of(&claimed).unwrap();
    let holder = hold_write_lock(&f).await;
    let beat = runs::heartbeat(&f.pool, &fence.run_id, &fence.owner, fence.token, 60_000).await;
    holder.await.unwrap();
    beat.unwrap();
}

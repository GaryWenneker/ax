//! SPEC-04 R14: the orchestrator schema is versioned and repairs older stores.

use ax_orchestrator::{ensure_schema, has_tables, schema_version, SCHEMA_VERSION};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::path::Path;

/// The schema the first released build (2026.3.0) wrote.
const FIRST_RELEASE: &str = include_str!("fixtures/orch_schema_2026_3_0.sql");

async fn open(path: &Path, read_only: bool) -> SqlitePool {
    SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(!read_only)
                .read_only(read_only),
        )
        .await
        .unwrap()
}

async fn script(pool: &SqlitePool, text: &str) {
    for statement in text.split(';').filter(|s| !s.trim().is_empty()) {
        sqlx::query(sqlx::AssertSqlSafe(statement.to_string()))
            .execute(pool)
            .await
            .unwrap();
    }
}

async fn columns(pool: &SqlitePool, table: &str) -> Vec<String> {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT name FROM pragma_table_info('{table}')"
    )))
    .fetch_all(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn s1_a_new_store_gets_every_step() {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(&dir.path().join("a.db"), false).await;
    assert!(!has_tables(&pool).await.unwrap());
    assert_eq!(
        schema_version(&pool).await.unwrap(),
        0,
        "reading creates nothing"
    );
    assert!(!has_tables(&pool).await.unwrap());
    ensure_schema(&pool).await.unwrap();
    assert_eq!(schema_version(&pool).await.unwrap(), SCHEMA_VERSION);
    ensure_schema(&pool).await.unwrap();
    let steps: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM orch_schema_version")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(steps, SCHEMA_VERSION, "each step is recorded once");
}

#[tokio::test]
async fn s2_the_first_release_schema_is_brought_forward_and_keeps_its_rows() {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(&dir.path().join("a.db"), false).await;
    script(&pool, FIRST_RELEASE).await;
    sqlx::query(
        "INSERT INTO orch_runs (id, agent_id, state, trigger_kind, created_at)
         VALUES ('r1', 'a', 'succeeded', 'manual', 1)",
    )
    .execute(&pool)
    .await
    .unwrap();
    ensure_schema(&pool).await.unwrap();
    assert_eq!(schema_version(&pool).await.unwrap(), SCHEMA_VERSION);
    assert!(!columns(&pool, "orch_service_lease").await.is_empty());
    let state: String = sqlx::query_scalar("SELECT state FROM orch_runs WHERE id = 'r1'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(state, "succeeded");
}

#[tokio::test]
async fn s3_a_store_with_missing_columns_is_repaired() {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(&dir.path().join("a.db"), false).await;
    script(&pool, FIRST_RELEASE).await;
    // A store written while the run table was narrower: every table is there,
    // so a check by table name alone would call it complete.
    script(
        &pool,
        "DROP TABLE orch_runs;
         CREATE TABLE orch_runs (
             id TEXT PRIMARY KEY, agent_id TEXT NOT NULL, agent_version INTEGER,
             state TEXT NOT NULL, prompt TEXT NOT NULL DEFAULT '',
             trigger_kind TEXT NOT NULL, created_at INTEGER NOT NULL,
             started_at INTEGER, ended_at INTEGER);
         INSERT INTO orch_runs (id, agent_id, state, trigger_kind, created_at)
             VALUES ('old', 'a', 'failed', 'manual', 1);
         CREATE TABLE orch_service_lease (key TEXT PRIMARY KEY, owner TEXT NOT NULL,
             host TEXT NOT NULL, fencing INTEGER NOT NULL, expires_at INTEGER NOT NULL,
             started_at INTEGER NOT NULL, heartbeat_at INTEGER NOT NULL)",
    )
    .await;
    ensure_schema(&pool).await.unwrap();
    let have = columns(&pool, "orch_runs").await;
    for wanted in [
        "replay_of",
        "replay_mode",
        "event_depth",
        "cost_kind",
        "fencing",
        "idempotency_key",
    ] {
        assert!(have.iter().any(|c| c == wanted), "{wanted} added: {have:?}");
    }
    assert!(columns(&pool, "orch_service_lease")
        .await
        .iter()
        .any(|c| c == "health"));
    let (kind, depth): (String, i64) =
        sqlx::query_as("SELECT cost_kind, event_depth FROM orch_runs WHERE id = 'old'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        (kind.as_str(), depth),
        ("unknown", 0),
        "defaults fill old rows"
    );
    // The unique key still holds on the repaired column.
    script(
        &pool,
        "UPDATE orch_runs SET idempotency_key = 'k' WHERE id = 'old'",
    )
    .await;
    let duplicate = sqlx::query(
        "INSERT INTO orch_runs (id, agent_id, state, trigger_kind, created_at, idempotency_key)
         VALUES ('new', 'a', 'queued', 'manual', 2, 'k')",
    )
    .execute(&pool)
    .await;
    assert!(duplicate.is_err(), "idempotency_key stays unique");
}

#[tokio::test]
async fn s4_a_current_store_opens_read_only() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.db");
    let pool = open(&path, false).await;
    ensure_schema(&pool).await.unwrap();
    pool.close().await;
    let read = open(&path, true).await;
    ensure_schema(&read).await.unwrap();
    assert_eq!(schema_version(&read).await.unwrap(), SCHEMA_VERSION);
}

#[tokio::test]
async fn s5_a_column_that_cannot_be_added_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(&dir.path().join("a.db"), false).await;
    script(&pool, FIRST_RELEASE).await;
    script(
        &pool,
        "DROP TABLE orch_audit; CREATE TABLE orch_audit (id INTEGER PRIMARY KEY)",
    )
    .await;
    let err = ensure_schema(&pool).await.unwrap_err().to_string();
    assert!(err.contains("orch_audit"), "{err}");
    assert_eq!(
        schema_version(&pool).await.unwrap(),
        0,
        "nothing half applied"
    );
    assert!(
        columns(&pool, "orch_service_lease").await.is_empty(),
        "rolled back"
    );
}

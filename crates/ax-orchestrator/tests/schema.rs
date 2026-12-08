//! SPEC-04 R14: the orchestrator schema is versioned and repairs older stores.

use ax_orchestrator::{ensure_schema, has_tables, recheck_schema, schema_version, SCHEMA_VERSION};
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

/// AOO-04-02 acceptance: after the repair a run is created through the API
/// and the old rows are all still there.
#[tokio::test]
async fn s6_after_the_repair_create_run_works_and_rows_are_kept() {
    use ax_orchestrator::runs::{self, NewRun};
    use ax_orchestrator::{AgentDefinition, Registry, Scope};
    let dir = tempfile::tempdir().unwrap();
    let pool = open(&dir.path().join("ax.db"), false).await;
    script(&pool, FIRST_RELEASE).await;
    script(
        &pool,
        "DROP TABLE orch_runs;
         CREATE TABLE orch_runs (
             id TEXT PRIMARY KEY, agent_id TEXT NOT NULL, agent_version INTEGER,
             state TEXT NOT NULL, prompt TEXT NOT NULL DEFAULT '',
             trigger_kind TEXT NOT NULL, created_at INTEGER NOT NULL,
             started_at INTEGER, ended_at INTEGER);
         INSERT INTO orch_runs (id, agent_id, state, trigger_kind, created_at)
             VALUES ('old-1', 'worker', 'succeeded', 'manual', 1);
         INSERT INTO orch_runs (id, agent_id, state, trigger_kind, created_at)
             VALUES ('old-2', 'worker', 'failed', 'manual', 2);
         CREATE TABLE orch_service_lease (key TEXT PRIMARY KEY, owner TEXT NOT NULL,
             host TEXT NOT NULL, fencing INTEGER NOT NULL, expires_at INTEGER NOT NULL,
             started_at INTEGER NOT NULL, heartbeat_at INTEGER NOT NULL,
             health TEXT NOT NULL DEFAULT '{}')",
    )
    .await;
    let count = |pool: SqlitePool| async move {
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM orch_runs")
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    assert_eq!(count(pool.clone()).await, 2);
    let global = open(&dir.path().join("global.db"), false).await;
    let registry = Registry::new(global, Some(pool.clone()))
        .with_module(std::sync::Arc::new(ax_orchestrator::ModuleStatus::on()))
        .with_runtime("mock");
    let agent: AgentDefinition = serde_json::from_value(
        serde_json::json!({"id": "worker", "name": "Worker", "vendor": "mock"}),
    )
    .unwrap();
    registry
        .create(Scope::Project, agent, "gary")
        .await
        .unwrap();
    registry.set_enabled("worker", true).await.unwrap();
    let run = runs::create_run(
        &registry,
        NewRun {
            agent_id: "worker".into(),
            prompt: "go".into(),
            trigger_kind: "manual".into(),
            idempotency_key: Some("once".into()),
            ..NewRun::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(count(pool.clone()).await, 3, "two old rows and the new run");
    let replay_of: Option<String> =
        sqlx::query_scalar("SELECT replay_of FROM orch_runs WHERE id = ?1")
            .bind(&run.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(replay_of, None);
}

/// SPEC-06 V5: step 6 adds the run's turns and vendor session to a store
/// that recorded step 5.
#[tokio::test]
async fn s7_step_six_adds_turns_and_the_vendor_session() {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(&dir.path().join("a.db"), false).await;
    ensure_schema(&pool).await.unwrap();
    // A store as step 5 left it.
    script(
        &pool,
        "INSERT INTO orch_runs (id, agent_id, state, trigger_kind, created_at)
             VALUES ('old', 'a', 'completed', 'manual', 1);
         ALTER TABLE orch_runs DROP COLUMN turns;
         ALTER TABLE orch_runs DROP COLUMN vendor_session;
         DELETE FROM orch_schema_version WHERE step >= 6",
    )
    .await;
    assert_eq!(schema_version(&pool).await.unwrap(), 5);
    recheck_schema(&pool).await.unwrap();
    assert_eq!(schema_version(&pool).await.unwrap(), SCHEMA_VERSION);
    let have = columns(&pool, "orch_runs").await;
    for wanted in ["turns", "vendor_session"] {
        assert!(have.iter().any(|c| c == wanted), "{wanted} added: {have:?}");
    }
    let (turns, session): (Option<i64>, Option<String>) =
        sqlx::query_as("SELECT turns, vendor_session FROM orch_runs WHERE id = 'old'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((turns, session), (None, None), "an old run's are unknown");
}

/// Review 09 round 2: step 9 moves the dedupe keys of outside events stored
/// before they had their own namespace to `external:<key>`. Every one is the
/// caller's raw key, also one that starts with `external:` (review 09 round
/// 9), so `deploy-7` and `external:deploy-7` of two callers both move and
/// both keep their key. A raw key whose moved form an event of ax holds is
/// dropped.
#[tokio::test]
async fn s8_step_nine_moves_outside_dedupe_keys_to_their_namespace() {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(&dir.path().join("a.db"), false).await;
    ensure_schema(&pool).await.unwrap();
    // A store as step 8 left it.
    script(
        &pool,
        "INSERT INTO orch_events (id, type, source, at, correlation_id, dedupe_key, external)
             VALUES ('old', 'custom.x', 'ci', 1, 'old', 'spec.updated:S:2', 1);
         INSERT INTO orch_events (id, type, source, at, correlation_id, dedupe_key, external)
             VALUES ('twice-old', 'custom.x', 'ci', 2, 'twice-old', 'deploy-7', 1);
         INSERT INTO orch_events (id, type, source, at, correlation_id, dedupe_key, external)
             VALUES ('twice-new', 'custom.x', 'ci', 3, 'twice-new', 'external:deploy-7', 1);
         INSERT INTO orch_events (id, type, source, at, correlation_id, dedupe_key, external)
             VALUES ('mine', 'git.commit', 'ax', 4, 'mine', 'git.commit:abc', 0);
         INSERT INTO orch_events (id, type, source, at, correlation_id, external)
             VALUES ('unkeyed', 'custom.x', 'ci', 5, 'unkeyed', 1);
         INSERT INTO orch_events (id, type, source, at, correlation_id, dedupe_key, external)
             VALUES ('upper', 'custom.x', 'ci', 6, 'upper', 'EXTERNAL:deploy-9', 1);
         INSERT INTO orch_events (id, type, source, at, correlation_id, dedupe_key, external)
             VALUES ('ax-held', 'custom.x', 'ax', 7, 'ax-held', 'external:clash', 0);
         INSERT INTO orch_events (id, type, source, at, correlation_id, dedupe_key, external)
             VALUES ('clash', 'custom.x', 'ci', 8, 'clash', 'clash', 1);
         DELETE FROM orch_schema_version WHERE step >= 9",
    )
    .await;
    assert_eq!(schema_version(&pool).await.unwrap(), 8);
    recheck_schema(&pool).await.unwrap();
    assert_eq!(schema_version(&pool).await.unwrap(), SCHEMA_VERSION);
    let keys: Vec<(String, Option<String>)> =
        sqlx::query_as("SELECT id, dedupe_key FROM orch_events ORDER BY at")
            .fetch_all(&pool)
            .await
            .unwrap();
    let key = |id: &str| {
        keys.iter()
            .find(|(row, _)| row == id)
            .and_then(|(_, key)| key.clone())
    };
    assert_eq!(
        key("old").as_deref(),
        Some("external:spec.updated:S:2"),
        "{keys:?}"
    );
    assert_eq!(
        key("twice-old").as_deref(),
        Some("external:deploy-7"),
        "{keys:?}"
    );
    assert_eq!(
        key("twice-new").as_deref(),
        Some("external:external:deploy-7"),
        "{keys:?}"
    );
    assert_eq!(key("ax-held").as_deref(), Some("external:clash"));
    assert_eq!(key("clash"), None, "{keys:?}");
    assert_eq!(
        key("mine").as_deref(),
        Some("git.commit:abc"),
        "ax's own stay"
    );
    assert_eq!(key("unkeyed"), None);
    // The prefix test is case-sensitive (review 09 round 3): a caller's key
    // that starts with `EXTERNAL:` is a raw key like any other.
    assert_eq!(
        key("upper").as_deref(),
        Some("external:EXTERNAL:deploy-9"),
        "{keys:?}"
    );
    // A redelivery is the stored event; ax's own key is free again.
    use ax_orchestrator::events::{self, NewEvent};
    let event = |r#type: &str, source: &str| NewEvent {
        r#type: r#type.into(),
        source: source.into(),
        payload: serde_json::json!({}),
        dedupe_key: Some("spec.updated:S:2".into()),
        causation_run: None,
    };
    let again = events::emit_external(&pool, event("custom.x", "ci"))
        .await
        .unwrap();
    assert_eq!(again.id, "old");
    let real = events::emit(&pool, event("spec.updated", "ax"))
        .await
        .unwrap();
    assert_ne!(real.id, "old");
}

/// SPEC-09 U9 (review 09 round 3): step 10 adds the claim lease of an event
/// (`orch_events.claimed_at`) to a store that recorded step 9. Old events
/// have no claim: a handled one stays handled, a waiting one is taken by the
/// next pass.
#[tokio::test]
async fn s9_step_ten_adds_the_claim_lease_of_an_event() {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(&dir.path().join("a.db"), false).await;
    ensure_schema(&pool).await.unwrap();
    // A store as step 9 left it.
    script(
        &pool,
        "ALTER TABLE orch_events DROP COLUMN claimed_at;
         INSERT INTO orch_events (id, type, source, at, correlation_id, processed_at)
             VALUES ('handled', 'custom.x', 'ci', 1, 'handled', 2);
         INSERT INTO orch_events (id, type, source, at, correlation_id)
             VALUES ('waiting', 'custom.x', 'ci', 3, 'waiting');
         DELETE FROM orch_schema_version WHERE step >= 10",
    )
    .await;
    assert_eq!(schema_version(&pool).await.unwrap(), 9);
    recheck_schema(&pool).await.unwrap();
    assert_eq!(schema_version(&pool).await.unwrap(), SCHEMA_VERSION);
    const { assert!(SCHEMA_VERSION >= 10) };
    let have = columns(&pool, "orch_events").await;
    assert!(have.iter().any(|c| c == "claimed_at"), "{have:?}");
    let rows: Vec<(String, Option<i64>, Option<i64>)> =
        sqlx::query_as("SELECT id, processed_at, claimed_at FROM orch_events ORDER BY at")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        rows,
        vec![
            ("handled".to_string(), Some(2), None),
            ("waiting".to_string(), None, None)
        ]
    );
}

/// SPEC-10 U3: step 12 adds a workflow run's declared input values and a
/// node's structured output (and why a result did not match its schema) to
/// a store that recorded step 11. Old runs have no inputs (`{}`) and old
/// nodes no output; their rows are kept.
#[tokio::test]
async fn s10_step_twelve_adds_workflow_inputs_and_node_outputs() {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(&dir.path().join("a.db"), false).await;
    ensure_schema(&pool).await.unwrap();
    // A store as step 11 left it.
    script(
        &pool,
        "ALTER TABLE orch_workflow_runs DROP COLUMN inputs;
         ALTER TABLE orch_workflow_nodes DROP COLUMN output;
         ALTER TABLE orch_workflow_nodes DROP COLUMN output_error;
         INSERT INTO orch_workflow_runs (id, workflow_id, workflow_version, body, state, input, created_at)
             VALUES ('w1', 'ship', 1, '{}', 'running', 'the spec', 1);
         INSERT INTO orch_workflow_nodes (workflow_run_id, node_id, state, message)
             VALUES ('w1', 'plan', 'completed', 'run is completed');
         DELETE FROM orch_schema_version WHERE step >= 12",
    )
    .await;
    assert_eq!(schema_version(&pool).await.unwrap(), 11);
    recheck_schema(&pool).await.unwrap();
    assert_eq!(schema_version(&pool).await.unwrap(), SCHEMA_VERSION);
    const { assert!(SCHEMA_VERSION >= 12) };
    let runs = columns(&pool, "orch_workflow_runs").await;
    assert!(runs.iter().any(|c| c == "inputs"), "{runs:?}");
    let nodes = columns(&pool, "orch_workflow_nodes").await;
    for column in ["output", "output_error"] {
        assert!(nodes.iter().any(|c| c == column), "{nodes:?}");
    }
    let run: (String, String) =
        sqlx::query_as("SELECT input, inputs FROM orch_workflow_runs WHERE id = 'w1'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(run, ("the spec".to_string(), "{}".to_string()));
    let node: (String, Option<String>, Option<String>) = sqlx::query_as(
        "SELECT message, output, output_error FROM orch_workflow_nodes WHERE workflow_run_id = 'w1'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(node, ("run is completed".to_string(), None, None));
}

/// SPEC-10 U2, U6: step 13 adds a run's node limits, a node's attempt and
/// used retries, and what started a workflow run (schedule, trigger, fire
/// key with its unique index, event depth) to a store that recorded step
/// 12. Old nodes are attempt 1 with no retry used, so a stored run keeps its
/// key; old workflow runs were started by hand.
#[tokio::test]
async fn s11_step_thirteen_adds_node_limits_attempts_and_workflow_targets() {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(&dir.path().join("a.db"), false).await;
    ensure_schema(&pool).await.unwrap();
    // A store as step 12 left it. A unique column cannot be dropped, so the
    // workflow run table is made again as step 12 had it.
    script(
        &pool,
        "ALTER TABLE orch_runs DROP COLUMN limits;
         ALTER TABLE orch_workflow_nodes DROP COLUMN attempt;
         ALTER TABLE orch_workflow_nodes DROP COLUMN retries_used;
         DROP TABLE orch_workflow_runs;
         CREATE TABLE orch_workflow_runs (
             id TEXT PRIMARY KEY, workflow_id TEXT NOT NULL, workflow_version INTEGER NOT NULL,
             body TEXT NOT NULL, state TEXT NOT NULL, input TEXT NOT NULL DEFAULT '',
             inputs TEXT NOT NULL DEFAULT '{}', created_at INTEGER NOT NULL, ended_at INTEGER);
         INSERT INTO orch_workflow_runs (id, workflow_id, workflow_version, body, state, created_at)
             VALUES ('w1', 'ship', 1, '{}', 'running', 1);
         INSERT INTO orch_workflow_nodes (workflow_run_id, node_id, state, run_id)
             VALUES ('w1', 'plan', 'running', 'r1');
         DELETE FROM orch_schema_version WHERE step >= 13",
    )
    .await;
    assert_eq!(schema_version(&pool).await.unwrap(), 12);
    recheck_schema(&pool).await.unwrap();
    assert_eq!(schema_version(&pool).await.unwrap(), SCHEMA_VERSION);
    const { assert!(SCHEMA_VERSION >= 13) };
    assert!(columns(&pool, "orch_runs")
        .await
        .iter()
        .any(|c| c == "limits"));
    let node: (i64, i64) = sqlx::query_as(
        "SELECT attempt, retries_used FROM orch_workflow_nodes WHERE workflow_run_id = 'w1'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(node, (1, 0));
    let run: (Option<String>, String, Option<String>, Option<String>, i64) = sqlx::query_as(
        "SELECT schedule_id, trigger_kind, trigger_ref, idempotency_key, event_depth
         FROM orch_workflow_runs WHERE id = 'w1'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(run, (None, "manual".to_string(), None, None, 0));
    // The fire key is unique: a second workflow run with it is refused.
    let insert = "INSERT INTO orch_workflow_runs
        (id, workflow_id, workflow_version, body, state, idempotency_key, created_at)
        VALUES (?1, 'ship', 1, '{}', 'running', 'schedule:s:1', 2)";
    sqlx::query(insert).bind("w2").execute(&pool).await.unwrap();
    let second = sqlx::query(insert).bind("w3").execute(&pool).await;
    assert!(second.is_err(), "two workflow runs share a fire key");
}

/// SPEC-10 U6, scenario 8 (review round 1): step 14 adds a workflow run's
/// retry epoch to a store that recorded step 13. Old workflow runs are on
/// epoch 0.
#[tokio::test]
async fn s12_step_fourteen_adds_the_retry_epoch_of_a_workflow_run() {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(&dir.path().join("a.db"), false).await;
    ensure_schema(&pool).await.unwrap();
    script(
        &pool,
        "ALTER TABLE orch_workflow_runs DROP COLUMN epoch;
         INSERT INTO orch_workflow_runs (id, workflow_id, workflow_version, body, state, created_at)
             VALUES ('w1', 'ship', 1, '{}', 'running', 1);
         DELETE FROM orch_schema_version WHERE step >= 14",
    )
    .await;
    assert_eq!(schema_version(&pool).await.unwrap(), 13);
    recheck_schema(&pool).await.unwrap();
    assert_eq!(schema_version(&pool).await.unwrap(), SCHEMA_VERSION);
    const { assert!(SCHEMA_VERSION >= 14) };
    let epoch: i64 = sqlx::query_scalar("SELECT epoch FROM orch_workflow_runs WHERE id = 'w1'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(epoch, 0);
}

/// Review round 8 F1: step 15 adds the index that reads a schedule's
/// workflow runs by schedule id, newest first, to a store that recorded
/// step 14. The rows stay.
#[tokio::test]
async fn s13_step_fifteen_indexes_the_workflow_runs_of_a_schedule() {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(&dir.path().join("a.db"), false).await;
    ensure_schema(&pool).await.unwrap();
    script(
        &pool,
        "DROP INDEX IF EXISTS orch_workflow_runs_schedule;
         INSERT INTO orch_workflow_runs (id, workflow_id, workflow_version, body, state, schedule_id, created_at)
             VALUES ('w1', 'ship', 1, '{}', 'running', 'nightly', 1);
         DELETE FROM orch_schema_version WHERE step >= 15",
    )
    .await;
    assert_eq!(schema_version(&pool).await.unwrap(), 14);
    recheck_schema(&pool).await.unwrap();
    assert_eq!(schema_version(&pool).await.unwrap(), SCHEMA_VERSION);
    const { assert!(SCHEMA_VERSION >= 15) };
    let index: Option<String> = sqlx::query_scalar(
        "SELECT sql FROM sqlite_master WHERE type = 'index' AND name = 'orch_workflow_runs_schedule'",
    )
    .fetch_optional(&pool)
    .await
    .unwrap();
    let index = index.expect("the schedule index of the workflow runs");
    assert!(index.contains("schedule_id"), "{index}");
    let kept: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM orch_workflow_runs")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(kept, 1);
    // A new store has it too.
    let fresh = open(&dir.path().join("b.db"), false).await;
    ensure_schema(&fresh).await.unwrap();
    let named: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'orch_workflow_runs_schedule'",
    )
    .fetch_one(&fresh)
    .await
    .unwrap();
    assert_eq!(named, 1);
}

/// SPEC-11 U1: step 16 adds the budget ledger and writes one row per run
/// that was queued, from the 2026.3.0 schema: its attempt, what it
/// reserved and what was reported. A run waiting for approval, a skipped
/// one and one refused before a reservation get none; spend read from the
/// ledger is what the runs held before the step.
#[tokio::test]
async fn s14_step_sixteen_moves_each_run_into_the_budget_ledger() {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(&dir.path().join("a.db"), false).await;
    script(&pool, FIRST_RELEASE).await;
    script(
        &pool,
        "INSERT INTO orch_runs (id, agent_id, state, trigger_kind, attempt, reserved_usd, cost_usd,
                                cost_kind, created_at, started_at)
             VALUES ('done', 'a', 'completed', 'manual', 2, 4.0, 1.5, 'reported', 10, 11);
         INSERT INTO orch_runs (id, agent_id, state, trigger_kind, reserved_usd, created_at, started_at)
             VALUES ('lost', 'a', 'failed', 'manual', 3.0, 20, 21);
         INSERT INTO orch_runs (id, agent_id, state, trigger_kind, reserved_usd, created_at)
             VALUES ('next', 'a', 'queued', 'manual', 2.0, 30);
         INSERT INTO orch_runs (id, agent_id, state, trigger_kind, reserved_usd, created_at)
             VALUES ('wait', 'a', 'waiting_for_approval', 'manual', 2.0, 40);
         INSERT INTO orch_runs (id, agent_id, state, trigger_kind, created_at)
             VALUES ('over', 'a', 'budget_exceeded', 'manual', 50);
         INSERT INTO orch_runs (id, agent_id, state, trigger_kind, created_at)
             VALUES ('skip', 'a', 'skipped', 'manual', 60)",
    )
    .await;
    ensure_schema(&pool).await.unwrap();
    assert_eq!(schema_version(&pool).await.unwrap(), SCHEMA_VERSION);
    const { assert!(SCHEMA_VERSION >= 16) };
    type Row = (String, i64, Option<f64>, Option<f64>, String, i64);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT run_id, attempt, reserved_usd, reported_usd, kind, at FROM orch_budget_ledger
         ORDER BY run_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        rows,
        [
            (
                "done".into(),
                2,
                Some(4.0),
                Some(1.5),
                "reported".into(),
                10
            ),
            ("lost".into(), 1, Some(3.0), None, "unknown".into(), 20),
            ("next".into(), 1, Some(2.0), None, "reserved".into(), 30),
        ]
    );
    // The run's own bound, which an approval or a retry reserves.
    let bound: Option<f64> =
        sqlx::query_scalar("SELECT cost_bound_usd FROM orch_runs WHERE id = 'wait'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(bound, Some(2.0));
    // Run once more, nothing is added.
    ensure_schema(&pool).await.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM orch_budget_ledger")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 3);
}

/// The indexes of the hot reads (SPEC-11 U8), by name.
const HOT_INDEXES: [&str; 10] = [
    "orch_runs_created",
    "orch_runs_agent",
    "orch_runs_schedule",
    "orch_runs_workflow_run",
    "orch_runs_ended",
    "orch_events_pending",
    "orch_events_at",
    "orch_events_type",
    "orch_workflow_runs_workflow",
    "orch_workflow_runs_created",
];

async fn indexes(pool: &SqlitePool) -> Vec<String> {
    sqlx::query_scalar("SELECT name FROM sqlite_master WHERE type = 'index' ORDER BY name")
        .fetch_all(pool)
        .await
        .unwrap()
}

/// SPEC-11 U8: step 17 adds the indexes of the hot reads, to a store of the
/// 2026.3.0 schema and to one that recorded step 16; the rows stay. A new
/// store has them too.
#[tokio::test]
async fn s15_step_seventeen_indexes_the_hot_reads() {
    let dir = tempfile::tempdir().unwrap();
    // From the first release.
    let first = open(&dir.path().join("first.db"), false).await;
    script(&first, FIRST_RELEASE).await;
    script(
        &first,
        "INSERT INTO orch_runs (id, agent_id, state, trigger_kind, created_at)
             VALUES ('r1', 'a', 'completed', 'manual', 1)",
    )
    .await;
    ensure_schema(&first).await.unwrap();
    const { assert!(SCHEMA_VERSION >= 17) };
    assert_eq!(schema_version(&first).await.unwrap(), SCHEMA_VERSION);
    let have = indexes(&first).await;
    for wanted in HOT_INDEXES {
        assert!(have.iter().any(|name| name == wanted), "{wanted}: {have:?}");
    }
    let kept: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM orch_runs")
        .fetch_one(&first)
        .await
        .unwrap();
    assert_eq!(kept, 1);
    // From a store as step 16 left it.
    let older = open(&dir.path().join("older.db"), false).await;
    ensure_schema(&older).await.unwrap();
    let mut drop = String::new();
    for name in HOT_INDEXES {
        drop.push_str(&format!("DROP INDEX IF EXISTS {name};"));
    }
    drop.push_str(
        "INSERT INTO orch_runs (id, agent_id, state, trigger_kind, created_at)
             VALUES ('r2', 'a', 'queued', 'manual', 2);
         DELETE FROM orch_schema_version WHERE step >= 17",
    );
    script(&older, &drop).await;
    assert_eq!(schema_version(&older).await.unwrap(), 16);
    recheck_schema(&older).await.unwrap();
    assert_eq!(schema_version(&older).await.unwrap(), SCHEMA_VERSION);
    let have = indexes(&older).await;
    for wanted in HOT_INDEXES {
        assert!(have.iter().any(|name| name == wanted), "{wanted}: {have:?}");
    }
    // A new store.
    let fresh = open(&dir.path().join("fresh.db"), false).await;
    ensure_schema(&fresh).await.unwrap();
    let have = indexes(&fresh).await;
    for wanted in HOT_INDEXES {
        assert!(have.iter().any(|name| name == wanted), "{wanted}: {have:?}");
    }
}

/// SPEC-11 U8: the schema is checked once per pool, not on every call. A
/// pool that checked does not read the version again (here the recorded
/// steps are removed behind its back and it does not notice); a new pool on
/// the same file checks and brings it forward; `recheck_schema` checks again.
#[tokio::test]
async fn s16_the_schema_is_checked_once_per_pool() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.db");
    let pool = open(&path, false).await;
    ensure_schema(&pool).await.unwrap();
    // Another connection removes the record of every step.
    let other = open(&path, false).await;
    script(&other, "DELETE FROM orch_schema_version").await;
    other.close().await;
    // The checked pool does not look again: nothing is recorded anew.
    ensure_schema(&pool).await.unwrap();
    assert_eq!(schema_version(&pool).await.unwrap(), 0, "not checked again");
    // A clone is the same pool.
    ensure_schema(&pool.clone()).await.unwrap();
    assert_eq!(schema_version(&pool).await.unwrap(), 0);
    // A new pool checks once.
    let next = open(&path, false).await;
    ensure_schema(&next).await.unwrap();
    assert_eq!(schema_version(&next).await.unwrap(), SCHEMA_VERSION);
    // `recheck_schema` forgets the check of this pool and checks again.
    script(&next, "DELETE FROM orch_schema_version WHERE step >= 17").await;
    recheck_schema(&next).await.unwrap();
    assert_eq!(schema_version(&next).await.unwrap(), SCHEMA_VERSION);
    // A check that failed is not remembered: the next call checks again.
    let broken = open(&dir.path().join("b.db"), false).await;
    script(&broken, FIRST_RELEASE).await;
    script(
        &broken,
        "DROP TABLE orch_audit; CREATE TABLE orch_audit (id INTEGER PRIMARY KEY)",
    )
    .await;
    assert!(ensure_schema(&broken).await.is_err());
    assert!(ensure_schema(&broken).await.is_err(), "checked again");
}

/// Review 12 RD-1 (AOO-02-04): the view a read takes while the module is
/// off. A store without orchestration tables reads as truly empty, a
/// 2026.3.0 store reads its rows with the newer columns at their defaults,
/// a current store is read in place, and none of them is changed.
#[tokio::test]
async fn rd1_a_stored_view_reads_what_is_stored_and_changes_nothing() {
    use ax_orchestrator::{runs, schedule, stored_view};
    let dir = tempfile::tempdir().unwrap();
    let shape = |pool: SqlitePool| async move {
        let rows: Vec<String> = sqlx::query_scalar(
            "SELECT m.name || '.' || c.name FROM sqlite_master AS m, pragma_table_info(m.name) AS c
             WHERE m.type = 'table' ORDER BY m.name, c.cid",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        rows
    };

    // No orchestration table: an empty answer, and nothing created.
    let bare_path = dir.path().join("bare.db");
    let bare = open(&bare_path, false).await;
    sqlx::query("CREATE TABLE other (id TEXT)")
        .execute(&bare)
        .await
        .unwrap();
    let before = shape(bare.clone()).await;
    let view = stored_view(&bare).await.unwrap();
    assert!(!has_tables(&view).await.unwrap(), "nothing is stored");
    assert!(runs::list_runs(&view, None, None, 10)
        .await
        .unwrap()
        .is_empty());
    assert!(schedule::list(&view).await.unwrap().is_empty());
    // The store's other tables are read through the view.
    sqlx::query("SELECT COUNT(*) FROM other")
        .fetch_one(&view)
        .await
        .unwrap();
    view.close().await;
    assert_eq!(shape(bare.clone()).await, before, "nothing created");

    // A 2026.3.0 store: its runs, with the newer columns at their defaults.
    let old_path = dir.path().join("old.db");
    let old = open(&old_path, false).await;
    script(&old, FIRST_RELEASE).await;
    sqlx::query(
        "INSERT INTO orch_runs (id, agent_id, agent_version, vendor, state, trigger_kind,
             reserved_usd, created_at)
         VALUES ('r-old', 'reviewer', 1, 'mock', 'queued', 'manual', 1.0, 10)",
    )
    .execute(&old)
    .await
    .unwrap();
    let before = shape(old.clone()).await;
    let view = stored_view(&old).await.unwrap();
    assert!(has_tables(&view).await.unwrap());
    let listed = runs::list_runs(&view, None, None, 10).await.unwrap();
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0].id, "r-old");
    // A change through the view fails; it is never kept in the copy alone.
    assert!(sqlx::query("DELETE FROM orch_runs")
        .execute(&view)
        .await
        .is_err());
    view.close().await;
    assert_eq!(shape(old.clone()).await, before, "nothing changed");
    assert_eq!(schema_version(&old).await.unwrap(), 0);

    // A current store is read in place.
    ensure_schema(&old).await.unwrap();
    let view = stored_view(&old).await.unwrap();
    assert_eq!(
        runs::list_runs(&view, None, None, 10).await.unwrap().len(),
        1
    );
    assert_eq!(schema_version(&view).await.unwrap(), SCHEMA_VERSION);
}

//! SPEC-11 Q11-12 (scenario 12, second half): retention is on by default.
//! Logs, snapshots and output of runs that ended more than 90 days ago are
//! removed; run rows and their events after 365 days; the audit is never
//! pruned automatically.

use ax_orchestrator::ensure_schema;
use ax_orchestrator::runs::{self, DAY_MS};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;

async fn store() -> (tempfile::TempDir, SqlitePool) {
    let dir = tempfile::tempdir().unwrap();
    let pool = SqlitePoolOptions::new()
        .connect_with(
            SqliteConnectOptions::new()
                .filename(dir.path().join("ax.db"))
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal),
        )
        .await
        .unwrap();
    ensure_schema(&pool).await.unwrap();
    (dir, pool)
}

async fn sql(pool: &SqlitePool, statement: &str) {
    for part in statement.split(';').filter(|s| !s.trim().is_empty()) {
        sqlx::query(sqlx::AssertSqlSafe(part.to_string()))
            .execute(pool)
            .await
            .unwrap_or_else(|error| panic!("{part}: {error}"));
    }
}

async fn count(pool: &SqlitePool, query: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(query.to_string()))
        .fetch_one(pool)
        .await
        .unwrap()
}

/// A finished run that ended `days` ago, with a log line, an event, a
/// snapshot, output and a ledger row.
async fn finished(pool: &SqlitePool, id: &str, days: i64) {
    let ended = runs::now_ms() - days * DAY_MS;
    sqlx::query(
        "INSERT INTO orch_runs (id, agent_id, state, trigger_kind, snapshot, snapshot_hash, output,
                                created_at, started_at, ended_at)
         VALUES (?1, 'worker', 'completed', 'manual', 'ctx', 'hash', 'out', ?2, ?2, ?2)",
    )
    .bind(id)
    .bind(ended)
    .execute(pool)
    .await
    .unwrap();
    for statement in [
        "INSERT INTO orch_run_logs (run_id, seq, at, stream, text) VALUES (?1, 1, ?2, 'stdout', 'hi')",
        "INSERT INTO orch_run_events (run_id, seq, at, from_state, to_state, message)
             VALUES (?1, 1, ?2, 'running', 'completed', 'done')",
        "INSERT INTO orch_budget_ledger (run_id, attempt, reserved_usd, reported_usd, kind, at)
             VALUES (?1, 1, 1.0, 0.5, 'reported', ?2)",
    ] {
        sqlx::query(statement)
            .bind(id)
            .bind(ended)
            .execute(pool)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn the_defaults_are_90_days_for_logs_and_365_for_runs() {
    let (_dir, pool) = store().await;
    let retention = runs::retention(&pool).await.unwrap();
    assert_eq!(retention.log_days, Some(90));
    assert_eq!(retention.run_days, Some(365));
    assert!(!retention.log_days_set && !retention.run_days_set);
    assert_eq!(runs::DEFAULT_LOG_RETENTION_DAYS, 90);
    assert_eq!(runs::DEFAULT_RUN_RETENTION_DAYS, 365);
    // Each can be changed and turned off; the audit says who did it.
    runs::set_retention_days(&pool, Some(30), "tester")
        .await
        .unwrap();
    runs::set_run_retention_days(&pool, None, "tester")
        .await
        .unwrap();
    let retention = runs::retention(&pool).await.unwrap();
    assert_eq!(retention.log_days, Some(30));
    assert_eq!(retention.run_days, None, "off");
    assert!(retention.log_days_set && retention.run_days_set);
    assert!(runs::set_run_retention_days(&pool, Some(0), "tester")
        .await
        .is_err());
    runs::set_run_retention_days(&pool, Some(400), "tester")
        .await
        .unwrap();
    assert_eq!(runs::retention(&pool).await.unwrap().run_days, Some(400));
    let audited = count(
        &pool,
        "SELECT COUNT(*) FROM orch_audit WHERE action IN ('retention.set', 'retention.runs.set')",
    )
    .await;
    assert_eq!(audited, 3);
}

/// Scenario 12: logs older than the default are pruned, a run row older
/// than 365 days and its events are pruned, a newer run keeps everything,
/// an active run is never pruned, and the audit stays.
#[tokio::test]
async fn the_default_retention_prunes_old_logs_and_old_runs_and_keeps_the_audit() {
    let (_dir, pool) = store().await;
    finished(&pool, "recent", 10).await;
    finished(&pool, "quarter", 100).await;
    finished(&pool, "ancient", 400).await;
    // Still queued after 400 days: not finished, so it stays whole.
    sqlx::query(
        "INSERT INTO orch_runs (id, agent_id, state, trigger_kind, created_at)
         VALUES ('waiting', 'worker', 'queued', 'manual', ?1)",
    )
    .bind(runs::now_ms() - 400 * DAY_MS)
    .execute(&pool)
    .await
    .unwrap();
    // An old audit entry.
    sqlx::query(
        "INSERT INTO orch_audit (at, actor, action, subject, detail)
         VALUES (?1, 'tester', 'agent.save', 'worker', '')",
    )
    .bind(runs::now_ms() - 1000 * DAY_MS)
    .execute(&pool)
    .await
    .unwrap();
    let audit_before = count(&pool, "SELECT COUNT(*) FROM orch_audit").await;

    let pruned = runs::prune_if_due(&pool)
        .await
        .unwrap()
        .expect("on by default");
    assert_eq!(pruned.runs, 1, "{pruned:?}");
    assert_eq!(pruned.run_events, 1, "{pruned:?}");

    // 10 days: everything kept.
    let logs = |id: &str| format!("SELECT COUNT(*) FROM orch_run_logs WHERE run_id = '{id}'");
    let events = |id: &str| format!("SELECT COUNT(*) FROM orch_run_events WHERE run_id = '{id}'");
    assert_eq!(count(&pool, &logs("recent")).await, 1);
    let snapshot: Option<String> =
        sqlx::query_scalar("SELECT snapshot FROM orch_runs WHERE id = 'recent'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(snapshot.as_deref(), Some("ctx"));
    // 100 days: logs, snapshot and output gone; the row and its events stay.
    assert_eq!(count(&pool, &logs("quarter")).await, 0);
    let (snapshot, output): (Option<String>, Option<String>) =
        sqlx::query_as("SELECT snapshot, output FROM orch_runs WHERE id = 'quarter'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((snapshot, output), (None, None));
    assert_eq!(count(&pool, &events("quarter")).await, 1);
    // 400 days: the row, its events and its ledger row are gone.
    assert_eq!(
        count(&pool, "SELECT COUNT(*) FROM orch_runs WHERE id = 'ancient'").await,
        0
    );
    assert_eq!(count(&pool, &events("ancient")).await, 0);
    assert_eq!(
        count(
            &pool,
            "SELECT COUNT(*) FROM orch_budget_ledger WHERE run_id = 'ancient'"
        )
        .await,
        0
    );
    // A run that has not ended is never pruned.
    assert_eq!(
        count(&pool, "SELECT COUNT(*) FROM orch_runs WHERE id = 'waiting'").await,
        1
    );
    // The audit is never pruned automatically.
    assert_eq!(
        count(&pool, "SELECT COUNT(*) FROM orch_audit").await,
        audit_before
    );
}

/// Turned off, run rows stay however old; the log retention still applies.
#[tokio::test]
async fn run_retention_turned_off_keeps_old_runs() {
    let (_dir, pool) = store().await;
    runs::set_run_retention_days(&pool, None, "tester")
        .await
        .unwrap();
    finished(&pool, "ancient", 400).await;
    let pruned = runs::prune_if_due(&pool).await.unwrap().unwrap();
    assert_eq!(pruned.runs, 0);
    assert_eq!(
        count(&pool, "SELECT COUNT(*) FROM orch_runs WHERE id = 'ancient'").await,
        1
    );
    assert_eq!(
        count(
            &pool,
            "SELECT COUNT(*) FROM orch_run_logs WHERE run_id = 'ancient'"
        )
        .await,
        0,
        "the logs still go after 90 days"
    );
}

/// A run of a workflow run that has not ended stays with it; once both are
/// past the retention, the workflow run and its nodes go too.
#[tokio::test]
async fn a_workflow_runs_agent_runs_go_with_it() {
    let (_dir, pool) = store().await;
    let old = runs::now_ms() - 400 * DAY_MS;
    sqlx::query(
        "INSERT INTO orch_workflow_runs (id, workflow_id, workflow_version, body, state, created_at, ended_at)
         VALUES ('wr-open', 'w', 1, '{}', 'running', ?1, NULL),
                ('wr-done', 'w', 1, '{}', 'completed', ?1, ?1)",
    )
    .bind(old)
    .execute(&pool)
    .await
    .unwrap();
    sql(
        &pool,
        "INSERT INTO orch_workflow_nodes (workflow_run_id, node_id, state, run_id)
             VALUES ('wr-done', 'a', 'completed', 'in-done');
         INSERT INTO orch_workflow_nodes (workflow_run_id, node_id, state, run_id)
             VALUES ('wr-open', 'a', 'completed', 'in-open')",
    )
    .await;
    for (id, workflow_run) in [("in-done", "wr-done"), ("in-open", "wr-open")] {
        sqlx::query(
            "INSERT INTO orch_runs (id, agent_id, state, trigger_kind, workflow_run_id, node_id,
                                    created_at, ended_at)
             VALUES (?1, 'worker', 'completed', 'workflow', ?2, 'a', ?3, ?3)",
        )
        .bind(id)
        .bind(workflow_run)
        .bind(old)
        .execute(&pool)
        .await
        .unwrap();
    }
    let pruned = runs::prune_if_due(&pool).await.unwrap().unwrap();
    assert_eq!(pruned.runs, 1, "{pruned:?}");
    let left: Vec<String> = sqlx::query_scalar("SELECT id FROM orch_runs ORDER BY id")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(left, ["in-open"]);
    let workflow_runs: Vec<String> =
        sqlx::query_scalar("SELECT id FROM orch_workflow_runs ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(workflow_runs, ["wr-open"]);
    assert_eq!(
        count(
            &pool,
            "SELECT COUNT(*) FROM orch_workflow_nodes WHERE workflow_run_id = 'wr-done'"
        )
        .await,
        0
    );
}

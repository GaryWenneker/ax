//! The job store schema (plan decision 5). Versioned with its own version
//! table (`job_schema_versions`), in its own database file
//! (`jobs/jobs.db`): neither the project `ax.db` nor the knowledge or
//! reflections stores are touched. Each version is applied in one `BEGIN
//! IMMEDIATE` transaction, so a failure leaves the database exactly as it
//! was before that version, and a second process migrating at the same
//! moment waits, then finds the version applied.
//!
//! Version 1:
//! - `manifest`: key/value facts about the store (project key, creation
//!   time, schema version).
//! - `jobs`: one row per job id. CHECKs keep the state in the known set, a
//!   failed job with a reason, a succeeded job with an adapter id, and a
//!   pid only on an active job. A partial unique index allows at most one
//!   `running` or `cancelling` job per store (with the run lock file, one
//!   running job per project).
//! - `job_events`: every transition, pid, progress, checkpoint, metric and
//!   cost record. Triggers keep it append-only (as the P06 `events`
//!   table).

use sqlx::{Row, SqlitePool};

use crate::error::{Result, TrainingError};

/// One schema version.
pub struct SchemaVersion {
    pub version: u32,
    pub up: &'static [&'static str],
}

const VERSION_TABLE: &str = "CREATE TABLE IF NOT EXISTS job_schema_versions (
    version INTEGER PRIMARY KEY,
    applied_at_ms INTEGER NOT NULL
)";

/// Every version, oldest first.
pub const VERSIONS: &[SchemaVersion] = &[SchemaVersion {
    version: 1,
    up: &[
        "CREATE TABLE manifest (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        )",
        // `seed` is a decimal string: a u64 does not fit an SQLite integer.
        // `hyperparameters` is the canonical JSON text.
        "CREATE TABLE jobs (
            job_id TEXT PRIMARY KEY,
            project_key TEXT NOT NULL,
            dataset_version TEXT NOT NULL,
            dataset_manifest_hash TEXT NOT NULL,
            base_model_id TEXT NOT NULL,
            base_model_revision TEXT NOT NULL,
            method TEXT NOT NULL,
            hyperparameters TEXT NOT NULL,
            seed TEXT NOT NULL,
            state TEXT NOT NULL CHECK (state IN
                ('queued', 'running', 'cancelling', 'cancelled', 'failed', 'succeeded')),
            attempt INTEGER NOT NULL DEFAULT 1 CHECK (attempt >= 1),
            pid INTEGER,
            created_at_ms INTEGER NOT NULL,
            updated_at_ms INTEGER NOT NULL,
            started_at_ms INTEGER,
            finished_at_ms INTEGER,
            last_checkpoint TEXT,
            last_checkpoint_step INTEGER,
            progress_step INTEGER,
            progress_total INTEGER,
            metrics_json TEXT NOT NULL DEFAULT '{}',
            failure_reason TEXT,
            error TEXT,
            adapter_id TEXT,
            cpu_seconds REAL NOT NULL DEFAULT 0,
            wall_seconds REAL NOT NULL DEFAULT 0,
            CHECK (state != 'failed' OR failure_reason IS NOT NULL),
            CHECK (state != 'succeeded' OR adapter_id IS NOT NULL),
            CHECK (pid IS NULL OR state IN ('running', 'cancelling'))
        )",
        "CREATE INDEX idx_jobs_state ON jobs (state, created_at_ms)",
        // At most one active job per store. Every row of a store has the
        // same project key (the manifest check), so this is one per
        // project.
        "CREATE UNIQUE INDEX idx_jobs_one_active ON jobs (project_key)
            WHERE state IN ('running', 'cancelling')",
        "CREATE TABLE job_events (
            seq INTEGER PRIMARY KEY AUTOINCREMENT,
            job_id TEXT NOT NULL,
            attempt INTEGER NOT NULL,
            kind TEXT NOT NULL,
            from_state TEXT,
            to_state TEXT,
            detail_json TEXT NOT NULL DEFAULT '{}',
            at_ms INTEGER NOT NULL
        )",
        "CREATE INDEX idx_job_events_job ON job_events (job_id, seq)",
        "CREATE TRIGGER job_events_no_update BEFORE UPDATE ON job_events
         BEGIN SELECT RAISE(ABORT, 'job events are append-only'); END",
        "CREATE TRIGGER job_events_no_delete BEFORE DELETE ON job_events
         BEGIN SELECT RAISE(ABORT, 'job events are append-only'); END",
    ],
}];

/// The newest schema version this build writes.
pub fn current() -> u32 {
    VERSIONS.iter().map(|step| step.version).max().unwrap_or(0)
}

async fn version_table_exists(pool: &SqlitePool) -> Result<bool> {
    let row = sqlx::query(
        "SELECT COUNT(*) AS n FROM sqlite_master WHERE type = 'table' AND name = 'job_schema_versions'",
    )
    .fetch_one(pool)
    .await?;
    Ok(row.get::<i64, _>("n") > 0)
}

/// The schema version of this database; 0 when it was never migrated.
pub async fn version(pool: &SqlitePool) -> Result<u32> {
    if !version_table_exists(pool).await? {
        return Ok(0);
    }
    let row = sqlx::query("SELECT COALESCE(MAX(version), 0) AS v FROM job_schema_versions")
        .fetch_one(pool)
        .await?;
    u32::try_from(row.get::<i64, _>("v"))
        .map_err(|_| TrainingError::Storage("negative schema version".into()))
}

/// Bring the database to [`current`]. Refuses a database newer than this
/// build (it would misread it).
pub async fn migrate(pool: &SqlitePool) -> Result<u32> {
    migrate_inner(pool, None).await
}

/// Test hook: fail before the up statement with index `statement` of
/// `version`.
#[doc(hidden)]
pub async fn migrate_failing_at_version(
    pool: &SqlitePool,
    version: u32,
    statement: usize,
) -> Result<u32> {
    migrate_inner(pool, Some((version, statement))).await
}

async fn migrate_inner(pool: &SqlitePool, fail_at: Option<(u32, usize)>) -> Result<u32> {
    let mut at = version(pool).await?;
    if at > current() {
        return Err(TrainingError::Invalid(format!(
            "job store schema {at} is newer than this build reads ({})",
            current()
        )));
    }
    for step in VERSIONS {
        if step.version <= at {
            continue;
        }
        let mut tx = ax_db::with_busy_retry(|| pool.begin_with("BEGIN IMMEDIATE")).await?;
        sqlx::query(VERSION_TABLE).execute(&mut *tx).await?;
        let applied =
            sqlx::query("SELECT COUNT(*) AS n FROM job_schema_versions WHERE version = ?")
                .bind(i64::from(step.version))
                .fetch_one(&mut *tx)
                .await?;
        if applied.get::<i64, _>("n") > 0 {
            tx.commit().await?;
            at = step.version;
            continue;
        }
        for (index, statement) in step.up.iter().enumerate() {
            if fail_at == Some((step.version, index)) {
                // Dropping `tx` rolls the whole version back.
                return Err(TrainingError::Storage("injected failure".into()));
            }
            sqlx::query(*statement).execute(&mut *tx).await?;
        }
        sqlx::query("INSERT INTO job_schema_versions (version, applied_at_ms) VALUES (?, ?)")
            .bind(i64::from(step.version))
            .bind(ax_knowledge::model::now_ms())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        at = step.version;
    }
    Ok(at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::SqlitePoolOptions;

    async fn pool(dir: &tempfile::TempDir) -> SqlitePool {
        SqlitePoolOptions::new()
            .max_connections(2)
            .connect_with(ax_db::connect_options(&dir.path().join("jobs.db"), true))
            .await
            .expect("open")
    }

    async fn table_names(pool: &SqlitePool) -> Vec<String> {
        sqlx::query_scalar(
            "SELECT name FROM sqlite_master WHERE type IN ('table', 'index', 'trigger') \
             AND name NOT LIKE 'sqlite_%' ORDER BY name",
        )
        .fetch_all(pool)
        .await
        .expect("names")
    }

    #[tokio::test]
    async fn migrates_to_current_and_is_idempotent() {
        let dir = tempfile::tempdir().expect("tempdir");
        let pool = pool(&dir).await;
        assert_eq!(version(&pool).await.expect("version"), 0);
        assert_eq!(migrate(&pool).await.expect("migrate"), current());
        assert_eq!(migrate(&pool).await.expect("again"), current());
        let names = table_names(&pool).await;
        for table in ["manifest", "jobs", "job_events", "job_schema_versions"] {
            assert!(names.iter().any(|name| name == table), "missing {table}");
        }
    }

    #[tokio::test]
    async fn a_failed_migration_leaves_no_partial_schema() {
        for fail_at in 0..VERSIONS[0].up.len() {
            let dir = tempfile::tempdir().expect("tempdir");
            let pool = pool(&dir).await;
            let error = migrate_failing_at_version(&pool, 1, fail_at)
                .await
                .expect_err("injected failure");
            assert_eq!(error.code(), "storage");
            assert!(
                table_names(&pool).await.is_empty(),
                "statement {fail_at} left a partial schema"
            );
            assert_eq!(migrate(&pool).await.expect("migrate"), current());
        }
    }

    #[tokio::test]
    async fn refuses_a_newer_schema() {
        let dir = tempfile::tempdir().expect("tempdir");
        let pool = pool(&dir).await;
        migrate(&pool).await.expect("migrate");
        sqlx::query("INSERT INTO job_schema_versions (version, applied_at_ms) VALUES (99, 0)")
            .execute(&pool)
            .await
            .expect("insert");
        assert_eq!(migrate(&pool).await.expect_err("newer").code(), "invalid");
    }

    const INSERT: &str = "INSERT INTO jobs (job_id, project_key, dataset_version,
        dataset_manifest_hash, base_model_id, base_model_revision, method, hyperparameters,
        seed, state, failure_reason, adapter_id, pid, created_at_ms, updated_at_ms)
        VALUES (?, 'p', 'ds', 'h', 'm', 'r', 'lora', '{}', '1', ?, ?, ?, ?, 0, 0)";

    #[tokio::test]
    async fn constraints_hold() {
        let dir = tempfile::tempdir().expect("tempdir");
        let pool = pool(&dir).await;
        migrate(&pool).await.expect("migrate");
        let insert = |id: &'static str,
                      state: &'static str,
                      reason: Option<&'static str>,
                      adapter: Option<&'static str>,
                      pid: Option<i64>| {
            sqlx::query(INSERT)
                .bind(id)
                .bind(state)
                .bind(reason)
                .bind(adapter)
                .bind(pid)
                .execute(&pool)
        };
        assert!(insert("a", "archived", None, None, None).await.is_err());
        assert!(insert("b", "failed", None, None, None).await.is_err());
        assert!(insert("c", "succeeded", None, None, None).await.is_err());
        assert!(insert("d", "queued", None, None, Some(1)).await.is_err());
        insert("e", "running", None, None, Some(1))
            .await
            .expect("running");
        assert!(insert("f", "cancelling", None, None, None).await.is_err());
        insert("g", "failed", Some("interrupted"), None, None)
            .await
            .expect("failed");

        sqlx::query(
            "INSERT INTO job_events (job_id, attempt, kind, at_ms) VALUES ('e', 1, 'created', 0)",
        )
        .execute(&pool)
        .await
        .expect("event");
        assert!(sqlx::query("UPDATE job_events SET kind = 'x'")
            .execute(&pool)
            .await
            .is_err());
        assert!(sqlx::query("DELETE FROM job_events")
            .execute(&pool)
            .await
            .is_err());
    }
}

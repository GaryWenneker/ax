//! The reflections store schema (P07 decision 7). Versioned with its own
//! version table (`reflection_schema_versions`), in its own database file
//! (`reflections/reflections.db`): neither the project `ax.db` nor the
//! knowledge store is touched. Each version is applied in one `BEGIN
//! IMMEDIATE` transaction, so a failure leaves the database exactly as it
//! was before that version, and a second process migrating at the same
//! moment waits, then finds the version applied.
//!
//! Version 1:
//! - `manifest`: key/value facts about the store (project key, creation
//!   time, schema version).
//! - `reflections`: one row per reflection. A CHECK keeps an invalidated
//!   row free of question and answer text, and a valid row with both.
//! - `reflection_evidence`: the evidence ids and the content hash each had
//!   at generation, indexed by knowledge id for invalidation.
//! - `dataset_state`: every finished dataset, `built` or `revoked` with a
//!   reason and time; `dataset_items` lists its reflections by partition.
//! - `builds`: the build log with the last knowledge event seq each build
//!   consumed; at most one `running` row.
//! - `store_state`: key/value state, holding the knowledge events cursor.

use sqlx::{Row, SqlitePool};

use crate::error::{KnowledgeError, Result};
use crate::model::now_ms;

/// One schema version.
pub struct SchemaVersion {
    pub version: u32,
    pub up: &'static [&'static str],
}

const VERSION_TABLE: &str = "CREATE TABLE IF NOT EXISTS reflection_schema_versions (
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
        // Lists are JSON arrays. Evidence lives in `reflection_evidence`.
        // `seed` is a decimal string: a u64 does not fit an SQLite integer.
        "CREATE TABLE reflections (
            reflection_id TEXT PRIMARY KEY,
            schema_version INTEGER NOT NULL,
            project_id TEXT NOT NULL,
            category TEXT NOT NULL,
            answer_kind TEXT NOT NULL,
            question TEXT,
            answer TEXT,
            source_revisions TEXT NOT NULL DEFAULT '[]',
            verification_status TEXT NOT NULL,
            dataset_version TEXT,
            generator_revision TEXT NOT NULL,
            seed TEXT NOT NULL,
            group_id TEXT,
            classification TEXT NOT NULL,
            access_project TEXT NOT NULL,
            access_owner TEXT,
            status TEXT NOT NULL CHECK (status IN ('valid', 'rejected', 'invalidated')),
            status_reason TEXT,
            created_at_ms INTEGER NOT NULL,
            updated_at_ms INTEGER NOT NULL,
            content_hash TEXT NOT NULL,
            CHECK (status != 'invalidated' OR (question IS NULL AND answer IS NULL)),
            CHECK (status != 'valid' OR (question IS NOT NULL AND answer IS NOT NULL))
        )",
        "CREATE INDEX idx_reflections_status ON reflections (status, category, reflection_id)",
        "CREATE TABLE reflection_evidence (
            reflection_id TEXT NOT NULL REFERENCES reflections (reflection_id) ON DELETE CASCADE,
            knowledge_id TEXT NOT NULL,
            content_hash TEXT NOT NULL,
            PRIMARY KEY (reflection_id, knowledge_id)
        )",
        "CREATE INDEX idx_reflection_evidence_knowledge ON reflection_evidence (knowledge_id)",
        "CREATE TABLE dataset_state (
            dataset_version TEXT PRIMARY KEY,
            state TEXT NOT NULL CHECK (state IN ('built', 'revoked')),
            item_count INTEGER NOT NULL,
            created_at_ms INTEGER NOT NULL,
            revoked_reason TEXT,
            revoked_at_ms INTEGER,
            CHECK ((state = 'built' AND revoked_reason IS NULL AND revoked_at_ms IS NULL)
                OR (state = 'revoked' AND revoked_reason IS NOT NULL AND revoked_at_ms IS NOT NULL))
        )",
        "CREATE TABLE dataset_items (
            dataset_version TEXT NOT NULL REFERENCES dataset_state (dataset_version) ON DELETE CASCADE,
            reflection_id TEXT NOT NULL,
            partition_name TEXT NOT NULL,
            PRIMARY KEY (dataset_version, reflection_id)
        )",
        "CREATE INDEX idx_dataset_items_reflection ON dataset_items (reflection_id)",
        "CREATE TABLE builds (
            build_id TEXT PRIMARY KEY,
            state TEXT NOT NULL CHECK (state IN ('running', 'finished', 'failed')),
            dry_run INTEGER NOT NULL DEFAULT 0,
            seed TEXT,
            knowledge_event_seq INTEGER,
            dataset_version TEXT,
            summary_json TEXT,
            holder_pid INTEGER NOT NULL,
            started_at_ms INTEGER NOT NULL,
            finished_at_ms INTEGER
        )",
        // At most one unfinished build per store.
        "CREATE UNIQUE INDEX idx_builds_one_running ON builds (state) WHERE state = 'running'",
        "CREATE TABLE store_state (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL,
            updated_at_ms INTEGER NOT NULL
        )",
    ],
}];

/// The newest schema version this build writes.
pub fn current() -> u32 {
    VERSIONS.iter().map(|step| step.version).max().unwrap_or(0)
}

async fn version_table_exists(pool: &SqlitePool) -> Result<bool> {
    let row = sqlx::query(
        "SELECT COUNT(*) AS n FROM sqlite_master WHERE type = 'table' AND name = 'reflection_schema_versions'",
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
    let row = sqlx::query("SELECT COALESCE(MAX(version), 0) AS v FROM reflection_schema_versions")
        .fetch_one(pool)
        .await?;
    u32::try_from(row.get::<i64, _>("v"))
        .map_err(|_| KnowledgeError::Storage("negative schema version".into()))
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
        return Err(KnowledgeError::Invalid(format!(
            "reflections store schema {at} is newer than this build reads ({})",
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
            sqlx::query("SELECT COUNT(*) AS n FROM reflection_schema_versions WHERE version = ?")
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
                return Err(KnowledgeError::Storage("injected failure".into()));
            }
            sqlx::query(*statement).execute(&mut *tx).await?;
        }
        sqlx::query(
            "INSERT INTO reflection_schema_versions (version, applied_at_ms) VALUES (?, ?)",
        )
        .bind(i64::from(step.version))
        .bind(now_ms())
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
            .connect_with(ax_db::connect_options(&dir.path().join("r.db"), true))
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
        assert_eq!(current(), 1);
        assert_eq!(migrate(&pool).await.expect("migrate"), current());
        assert_eq!(migrate(&pool).await.expect("again"), current());
        assert_eq!(version(&pool).await.expect("version"), current());
        let names = table_names(&pool).await;
        for table in [
            "manifest",
            "reflections",
            "reflection_evidence",
            "dataset_state",
            "dataset_items",
            "builds",
            "store_state",
            "reflection_schema_versions",
        ] {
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
            assert_eq!(version(&pool).await.expect("version"), 0);
            assert_eq!(migrate(&pool).await.expect("migrate"), current());
        }
    }

    #[tokio::test]
    async fn refuses_a_newer_schema() {
        let dir = tempfile::tempdir().expect("tempdir");
        let pool = pool(&dir).await;
        migrate(&pool).await.expect("migrate");
        sqlx::query(
            "INSERT INTO reflection_schema_versions (version, applied_at_ms) VALUES (99, 0)",
        )
        .execute(&pool)
        .await
        .expect("insert");
        assert_eq!(migrate(&pool).await.expect_err("newer").code(), "invalid");
    }

    const INSERT: &str = "INSERT INTO reflections (
        reflection_id, schema_version, project_id, category, answer_kind, question, answer,
        verification_status, generator_revision, seed, classification, access_project,
        status, created_at_ms, updated_at_ms, content_hash)
        VALUES (?, 1, 'p', 'factual', 'answer', ?, ?, 'verified', 'r', '1', 'internal', 'p',
        ?, 0, 0, 'blake3:x')";

    #[tokio::test]
    async fn an_invalidated_row_cannot_keep_text() {
        let dir = tempfile::tempdir().expect("tempdir");
        let pool = pool(&dir).await;
        migrate(&pool).await.expect("migrate");
        for (question, answer) in [(Some("q"), None), (None, Some("a")), (Some("q"), Some("a"))] {
            assert!(
                sqlx::query(INSERT)
                    .bind("ref_1")
                    .bind(question)
                    .bind(answer)
                    .bind("invalidated")
                    .execute(&pool)
                    .await
                    .is_err(),
                "{question:?} {answer:?}"
            );
        }
        sqlx::query(INSERT)
            .bind("ref_1")
            .bind(None::<&str>)
            .bind(None::<&str>)
            .bind("invalidated")
            .execute(&pool)
            .await
            .expect("an invalidated row without text");
        // An update that adds text back is refused as well.
        assert!(
            sqlx::query("UPDATE reflections SET question = 'q' WHERE reflection_id = 'ref_1'")
                .execute(&pool)
                .await
                .is_err()
        );
        // A valid row needs both texts; an unknown status is refused.
        assert!(sqlx::query(INSERT)
            .bind("ref_2")
            .bind(Some("q"))
            .bind(None::<&str>)
            .bind("valid")
            .execute(&pool)
            .await
            .is_err());
        assert!(sqlx::query(INSERT)
            .bind("ref_3")
            .bind(Some("q"))
            .bind(Some("a"))
            .bind("archived")
            .execute(&pool)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn a_revoked_dataset_needs_a_reason_and_time() {
        let dir = tempfile::tempdir().expect("tempdir");
        let pool = pool(&dir).await;
        migrate(&pool).await.expect("migrate");
        assert!(sqlx::query(
            "INSERT INTO dataset_state (dataset_version, state, item_count, created_at_ms)
             VALUES ('ds_a', 'revoked', 1, 0)"
        )
        .execute(&pool)
        .await
        .is_err());
        sqlx::query(
            "INSERT INTO dataset_state (dataset_version, state, item_count, created_at_ms)
             VALUES ('ds_a', 'built', 1, 0)",
        )
        .execute(&pool)
        .await
        .expect("built");
        assert!(sqlx::query(
            "INSERT INTO builds (build_id, state, holder_pid, started_at_ms) VALUES ('b1', 'running', 1, 0)"
        )
        .execute(&pool)
        .await
        .is_ok());
        assert!(sqlx::query(
            "INSERT INTO builds (build_id, state, holder_pid, started_at_ms) VALUES ('b2', 'running', 1, 0)"
        )
        .execute(&pool)
        .await
        .is_err());
    }
}

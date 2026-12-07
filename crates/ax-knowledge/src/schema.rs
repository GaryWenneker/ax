//! The knowledge store schema (decision 2). Versioned with its own version
//! table, in its own database file: the project `ax.db` and its schema
//! fingerprint are untouched. Each version is applied in one `BEGIN
//! IMMEDIATE` transaction, so a failure leaves the database exactly as it
//! was before that version (no partial schema), and a second process
//! migrating at the same moment waits, then finds the version applied.
//!
//! Version 2 (P06-C01) adds:
//! - `source_seen`: the revision of every source row the engine handled,
//!   derived or not, so reconciliation sees a row behind the extraction
//!   cursor that never made a record (an offline import with an old capture
//!   time, a re-enabled memory, a replicated row);
//! - `supersession_links`: each source's own `supersedes` list, so
//!   supersession is applied from the links whatever order the sources are
//!   read in, and is undone when the superseding source goes;
//! - `retention_gate` and a guarded `events_no_delete` trigger: events stay
//!   append-only, except inside the retention purge, which opens the gate,
//!   deletes the events of purged records that are past retention and
//!   closes the gate in one transaction
//!   ([`crate::store::KnowledgeStore::purge_expired`]).

use sqlx::{Row, SqlitePool};

use crate::error::{KnowledgeError, Result};
use crate::model::now_ms;

/// One schema version.
pub struct SchemaVersion {
    pub version: u32,
    pub up: &'static [&'static str],
}

const VERSION_TABLE: &str = "CREATE TABLE IF NOT EXISTS knowledge_schema_versions (
    version INTEGER PRIMARY KEY,
    applied_at_ms INTEGER NOT NULL
)";

/// Every version, oldest first.
pub const VERSIONS: &[SchemaVersion] = &[
    SchemaVersion {
        version: 1,
        up: &[
            // Key/value facts about this store: project key, key source, local
            // path alias (an alias only, ADR-008), creation time.
            "CREATE TABLE manifest (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        )",
            // Derived records. `statement` is NULL when invalidated or
            // quarantined. Lists are JSON arrays. Source ids and revisions live
            // in `lineage`.
            "CREATE TABLE records (
            knowledge_id TEXT PRIMARY KEY,
            project_id TEXT NOT NULL,
            knowledge_type TEXT NOT NULL,
            statement TEXT,
            verification_status TEXT NOT NULL,
            training_eligible INTEGER NOT NULL DEFAULT 0,
            security_classification TEXT NOT NULL,
            status TEXT NOT NULL,
            status_reason TEXT,
            quality_flags TEXT NOT NULL DEFAULT '[]',
            supersedes TEXT NOT NULL DEFAULT '[]',
            access_project TEXT NOT NULL,
            access_owner TEXT,
            created_at_ms INTEGER NOT NULL,
            valid_from_ms INTEGER NOT NULL,
            valid_until_ms INTEGER,
            updated_at_ms INTEGER NOT NULL,
            content_hash TEXT NOT NULL,
            CHECK (statement IS NULL OR status NOT IN ('invalidated', 'quarantined'))
        )",
            "CREATE INDEX idx_records_status ON records (status, updated_at_ms)",
            "CREATE TABLE lineage (
            knowledge_id TEXT NOT NULL REFERENCES records (knowledge_id) ON DELETE CASCADE,
            source_kind TEXT NOT NULL,
            source_id TEXT NOT NULL,
            source_revision TEXT NOT NULL,
            observed_at_ms INTEGER NOT NULL,
            PRIMARY KEY (knowledge_id, source_kind, source_id)
        )",
            "CREATE INDEX idx_lineage_source ON lineage (source_kind, source_id)",
            "CREATE TABLE conflicts (
            conflict_id TEXT PRIMARY KEY,
            knowledge_a TEXT NOT NULL,
            knowledge_b TEXT NOT NULL,
            reason TEXT NOT NULL,
            state TEXT NOT NULL,
            created_at_ms INTEGER NOT NULL,
            resolved_at_ms INTEGER,
            resolution TEXT,
            CHECK (knowledge_a < knowledge_b)
        )",
            "CREATE INDEX idx_conflicts_a ON conflicts (knowledge_a, state)",
            "CREATE INDEX idx_conflicts_b ON conflicts (knowledge_b, state)",
            "CREATE TABLE near_duplicates (
            knowledge_a TEXT NOT NULL,
            knowledge_b TEXT NOT NULL,
            similarity REAL NOT NULL,
            created_at_ms INTEGER NOT NULL,
            PRIMARY KEY (knowledge_a, knowledge_b),
            CHECK (knowledge_a < knowledge_b)
        )",
            "CREATE INDEX idx_near_duplicates_b ON near_duplicates (knowledge_b)",
            // Append-only: UPDATE and DELETE are refused by triggers.
            "CREATE TABLE events (
            seq INTEGER PRIMARY KEY AUTOINCREMENT,
            knowledge_id TEXT NOT NULL,
            kind TEXT NOT NULL,
            detail TEXT,
            run_id TEXT,
            at_ms INTEGER NOT NULL
        )",
            "CREATE INDEX idx_events_knowledge ON events (knowledge_id, seq)",
            "CREATE TRIGGER events_no_update BEFORE UPDATE ON events
         BEGIN SELECT RAISE(ABORT, 'knowledge events are append-only'); END",
            "CREATE TRIGGER events_no_delete BEFORE DELETE ON events
         BEGIN SELECT RAISE(ABORT, 'knowledge events are append-only'); END",
            "CREATE TABLE cursors (
            source_kind TEXT PRIMARY KEY,
            cursor_json TEXT NOT NULL,
            updated_at_ms INTEGER NOT NULL
        )",
            "CREATE TABLE runs (
            run_id TEXT PRIMARY KEY,
            state TEXT NOT NULL,
            dry_run INTEGER NOT NULL DEFAULT 0,
            checkpoint_json TEXT,
            summary_json TEXT,
            holder_pid INTEGER NOT NULL,
            started_at_ms INTEGER NOT NULL,
            checkpoint_at_ms INTEGER,
            finished_at_ms INTEGER
        )",
            // At most one unfinished run per store.
            "CREATE UNIQUE INDEX idx_runs_one_running ON runs (state) WHERE state = 'running'",
        ],
    },
    SchemaVersion {
        version: 2,
        up: &[
            // Every source row the engine handled, at the revision it handled,
            // whether or not it made a record.
            "CREATE TABLE source_seen (
            source_kind TEXT NOT NULL,
            source_id TEXT NOT NULL,
            source_revision TEXT NOT NULL,
            seen_at_ms INTEGER NOT NULL,
            PRIMARY KEY (source_kind, source_id)
        )",
            // Each source's own `supersedes` list (ids of the same kind).
            "CREATE TABLE supersession_links (
            source_kind TEXT NOT NULL,
            from_id TEXT NOT NULL,
            to_id TEXT NOT NULL,
            PRIMARY KEY (source_kind, from_id, to_id)
        )",
            "CREATE INDEX idx_supersession_links_to ON supersession_links (source_kind, to_id)",
            // Holds one row only while the retention purge deletes old events.
            "CREATE TABLE retention_gate (
            held INTEGER PRIMARY KEY CHECK (held = 1)
        )",
            "DROP TRIGGER events_no_delete",
            "CREATE TRIGGER events_no_delete BEFORE DELETE ON events
         WHEN NOT EXISTS (SELECT 1 FROM retention_gate)
         BEGIN SELECT RAISE(ABORT, 'knowledge events are append-only'); END",
        ],
    },
];

/// The newest schema version this build writes.
pub fn current() -> u32 {
    VERSIONS.iter().map(|step| step.version).max().unwrap_or(0)
}

async fn version_table_exists(pool: &SqlitePool) -> Result<bool> {
    let row = sqlx::query(
        "SELECT COUNT(*) AS n FROM sqlite_master WHERE type = 'table' AND name = 'knowledge_schema_versions'",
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
    let row = sqlx::query("SELECT COALESCE(MAX(version), 0) AS v FROM knowledge_schema_versions")
        .fetch_one(pool)
        .await?;
    u32::try_from(row.get::<i64, _>("v"))
        .map_err(|_| KnowledgeError::Storage("negative schema version".into()))
}

/// Bring the database to [`current`]. Refuses a database newer than this
/// build (it would misread it).
pub async fn migrate(pool: &SqlitePool) -> Result<u32> {
    migrate_inner(pool, current(), None).await
}

/// Test hook: fail before the up statement with this index of version 1.
#[doc(hidden)]
pub async fn migrate_failing_at(pool: &SqlitePool, statement: usize) -> Result<u32> {
    migrate_inner(pool, current(), Some((1, statement))).await
}

/// Test hook: fail before the up statement with index `statement` of
/// `version`.
#[doc(hidden)]
pub async fn migrate_failing_at_version(
    pool: &SqlitePool,
    version: u32,
    statement: usize,
) -> Result<u32> {
    migrate_inner(pool, current(), Some((version, statement))).await
}

/// Test hook: bring the database to `target` only (an older store).
#[doc(hidden)]
pub async fn migrate_to(pool: &SqlitePool, target: u32) -> Result<u32> {
    migrate_inner(pool, target.min(current()), None).await
}

async fn migrate_inner(
    pool: &SqlitePool,
    target: u32,
    fail_at: Option<(u32, usize)>,
) -> Result<u32> {
    let mut at = version(pool).await?;
    if at > current() {
        return Err(KnowledgeError::Invalid(format!(
            "knowledge store schema {at} is newer than this build reads ({})",
            current()
        )));
    }
    for step in VERSIONS {
        if step.version <= at || step.version > target {
            continue;
        }
        let mut tx = ax_db::with_busy_retry(|| pool.begin_with("BEGIN IMMEDIATE")).await?;
        sqlx::query(VERSION_TABLE).execute(&mut *tx).await?;
        let applied =
            sqlx::query("SELECT COUNT(*) AS n FROM knowledge_schema_versions WHERE version = ?")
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
        sqlx::query("INSERT INTO knowledge_schema_versions (version, applied_at_ms) VALUES (?, ?)")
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
            .connect_with(ax_db::connect_options(&dir.path().join("k.db"), true))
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
        for table in [
            "manifest",
            "records",
            "lineage",
            "conflicts",
            "near_duplicates",
            "events",
            "cursors",
            "runs",
            "source_seen",
            "supersession_links",
            "retention_gate",
            "knowledge_schema_versions",
        ] {
            assert!(names.iter().any(|name| name == table), "missing {table}");
        }
    }

    #[tokio::test]
    async fn a_failed_migration_leaves_no_partial_schema() {
        for fail_at in 0..VERSIONS[0].up.len() {
            let dir = tempfile::tempdir().expect("tempdir");
            let pool = pool(&dir).await;
            let error = migrate_failing_at(&pool, fail_at)
                .await
                .expect_err("injected failure");
            assert_eq!(error.code(), "storage");
            assert!(
                table_names(&pool).await.is_empty(),
                "statement {fail_at} left a partial schema"
            );
            assert_eq!(version(&pool).await.expect("version"), 0);
            // The same database migrates cleanly afterwards.
            assert_eq!(migrate(&pool).await.expect("migrate"), current());
        }
    }

    #[tokio::test]
    async fn events_are_append_only() {
        let dir = tempfile::tempdir().expect("tempdir");
        let pool = pool(&dir).await;
        migrate(&pool).await.expect("migrate");
        sqlx::query(
            "INSERT INTO events (knowledge_id, kind, at_ms) VALUES ('knw_a', 'created', 1)",
        )
        .execute(&pool)
        .await
        .expect("insert");
        assert!(sqlx::query("UPDATE events SET kind = 'updated'")
            .execute(&pool)
            .await
            .is_err());
        assert!(sqlx::query("DELETE FROM events")
            .execute(&pool)
            .await
            .is_err());
        // Only the retention purge's gate lets a delete through, inside one
        // transaction.
        let mut tx = pool.begin().await.expect("begin");
        sqlx::query("INSERT INTO retention_gate (held) VALUES (1)")
            .execute(&mut *tx)
            .await
            .expect("open the gate");
        sqlx::query("DELETE FROM events")
            .execute(&mut *tx)
            .await
            .expect("delete through the gate");
        sqlx::query("DELETE FROM retention_gate")
            .execute(&mut *tx)
            .await
            .expect("close the gate");
        tx.commit().await.expect("commit");
        // With the gate closed, deletes are refused again.
        sqlx::query(
            "INSERT INTO events (knowledge_id, kind, at_ms) VALUES ('knw_b', 'created', 2)",
        )
        .execute(&pool)
        .await
        .expect("insert");
        assert!(sqlx::query("DELETE FROM events")
            .execute(&pool)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn a_failed_version_two_keeps_version_one_intact() {
        let steps = VERSIONS
            .iter()
            .find(|step| step.version == 2)
            .map_or(0, |step| step.up.len());
        assert!(steps > 0);
        for fail_at in 0..steps {
            let dir = tempfile::tempdir().expect("tempdir");
            let pool = pool(&dir).await;
            assert_eq!(migrate_to(&pool, 1).await.expect("version 1"), 1);
            let before = table_names(&pool).await;
            let error = migrate_failing_at_version(&pool, 2, fail_at)
                .await
                .expect_err("injected failure");
            assert_eq!(error.code(), "storage");
            assert_eq!(version(&pool).await.expect("version"), 1);
            assert_eq!(table_names(&pool).await, before, "statement {fail_at}");
            assert_eq!(migrate(&pool).await.expect("migrate"), current());
        }
    }

    #[tokio::test]
    async fn refuses_a_newer_schema() {
        let dir = tempfile::tempdir().expect("tempdir");
        let pool = pool(&dir).await;
        migrate(&pool).await.expect("migrate");
        sqlx::query(
            "INSERT INTO knowledge_schema_versions (version, applied_at_ms) VALUES (99, 0)",
        )
        .execute(&pool)
        .await
        .expect("insert");
        assert_eq!(migrate(&pool).await.expect_err("newer").code(), "invalid");
    }
}

//! SQLite storage layer for ax.

pub mod builds;
pub mod graph_history;
pub mod hook_turns;
pub mod index_state;
pub mod integrity;
pub mod migrations;
pub mod queries;
pub mod replication;
pub mod schema;
pub mod sync_strategy;
pub mod vec_ext;

use std::path::Path;
use std::time::Duration;

use sqlx::sqlite::{
    SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions, SqliteSynchronous,
};
use sqlx::ConnectOptions;

use ax_utils::errors::{AxError, DatabaseError};

pub const DB_FILENAME: &str = "ax.db";

/// Wait for concurrent ax processes (sync, web API, MCP) before failing with SQLITE_BUSY.
/// Override with `AX_DB_BUSY_TIMEOUT_SECS` (integer seconds, clamped 5..=600).
pub fn busy_timeout() -> Duration {
    let secs = std::env::var("AX_DB_BUSY_TIMEOUT_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(180)
        .clamp(5, 600);
    Duration::from_secs(secs)
}

/// Per-file cap for the source store (`file_contents`, schema v17).
///
/// Files above the cap store no text. A graph read then reports an explicit
/// "source not stored" marker instead of falling back to a disk read — a silent
/// fallback would make the graph-only guarantee unverifiable.
/// Override with `AX_SOURCE_STORE_MAX_BYTES` (bytes, clamped 64 KiB..=64 MiB).
pub fn source_store_cap_bytes() -> usize {
    const DEFAULT: usize = 1024 * 1024;
    const MIN: usize = 64 * 1024;
    const MAX: usize = 64 * 1024 * 1024;
    std::env::var("AX_SOURCE_STORE_MAX_BYTES")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .unwrap_or(DEFAULT)
        .clamp(MIN, MAX)
}

/// Shared `ax.db` connect options — WAL + busy timeout for multi-process IDE/CLI use.
pub fn connect_options(path: &Path, create_if_missing: bool) -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(create_if_missing)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .busy_timeout(busy_timeout())
        .disable_statement_logging()
}

/// True when SQLite reports SQLITE_BUSY / database is locked (code 5).
pub fn is_sqlite_busy(err: &sqlx::Error) -> bool {
    let msg = err.to_string();
    // Code 17 (SQLITE_SCHEMA / "vtable constructor failed") is the one-shot
    // error SQLite returns after an FTS rebuild. The next statement on that
    // connection sees the new schema, so it is retried like a lock.
    msg.contains("database is locked")
        || msg.contains("(code: 5)")
        || msg.contains("SQLITE_BUSY")
        || msg.contains("(code: 17)")
        || msg.contains("vtable constructor failed")
}

/// Retry an async SQLite operation while the database is busy.
///
/// Every attempt can itself wait up to [`busy_timeout`] inside SQLite, so the
/// retries stop once that much time has passed in total. Twelve full waits
/// used to add up to about 36 minutes, which looked like a hang.
pub async fn with_busy_retry<F, Fut, T>(op: F) -> Result<T, sqlx::Error>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, sqlx::Error>>,
{
    with_busy_retry_for(busy_timeout(), op).await
}

/// [`with_busy_retry`] with an explicit total time budget.
pub async fn with_busy_retry_for<F, Fut, T>(budget: Duration, mut op: F) -> Result<T, sqlx::Error>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, sqlx::Error>>,
{
    const MAX_ATTEMPTS: u32 = 12;
    let started = std::time::Instant::now();
    for attempt in 0..MAX_ATTEMPTS {
        match op().await {
            Ok(v) => return Ok(v),
            Err(e)
                if is_sqlite_busy(&e)
                    && attempt + 1 < MAX_ATTEMPTS
                    && started.elapsed() < budget =>
            {
                // Counted for the health model (SPEC-11 U5); a schema
                // retry (code 17) is not a busy error and is not counted.
                ax_utils::sqlite_busy::note(&e.to_string());
                let backoff = Duration::from_millis(40 * (attempt as u64 + 1).min(25));
                tokio::time::sleep(backoff).await;
            }
            Err(e) => return Err(e),
        }
    }
    unreachable!("loop exits via return")
}

/// Fingerprint of `schema.sql` and the migration list, stored in
/// `PRAGMA user_version` once both have run. FNV-1a, so it is stable across
/// builds; a change to either gives a new value and the DDL runs again.
fn schema_fingerprint() -> i32 {
    let mut hash: u32 = 0x811c_9dc5;
    let mut feed = |bytes: &[u8]| {
        for byte in bytes.iter().copied().chain(std::iter::once(0)) {
            hash ^= u32::from(byte);
            hash = hash.wrapping_mul(0x0100_0193);
        }
    };
    feed(include_str!("schema.sql").as_bytes());
    migrations::feed_fingerprint(&mut feed);
    // Keep it positive and non-zero: 0 is a database that was never stamped.
    ((hash & 0x7fff_ffff) | 1) as i32
}

/// `journal_size_limit` for `ax.db`: the WAL file is cut back to this size
/// after a checkpoint resets it.
pub const WAL_SIZE_LIMIT_BYTES: i64 = 64 * 1024 * 1024;

/// Checkpoint the WAL and truncate it to zero bytes, without waiting.
///
/// Runs with `busy_timeout = 0` on its own connection: when readers or a
/// writer are active, SQLite falls back to a PASSIVE checkpoint instead of
/// waiting for them, so MCP readers are never stalled. A plain TRUNCATE would
/// wait up to the full busy timeout.
///
/// The connection is detached from the pool and closed afterwards, so a
/// cancelled or failed call can never hand a connection with a zero busy
/// timeout back to the pool (`after_connect` does not run again on reuse).
pub async fn checkpoint_truncate_nowait(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    use sqlx::Connection;
    let mut conn = pool.acquire().await?.detach();
    sqlx::query("PRAGMA busy_timeout = 0")
        .execute(&mut conn)
        .await?;
    let checkpoint = sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(&mut conn)
        .await;
    let _ = conn.close().await;
    match checkpoint {
        // Busy only means the checkpoint stopped early (PASSIVE result).
        Ok(_) => Ok(()),
        Err(e) if is_sqlite_busy(&e) => Ok(()),
        Err(e) => Err(e),
    }
}

/// Database connection pool with ax schema.
pub struct Database {
    pool: SqlitePool,
    path: std::path::PathBuf,
    opened_inode: Option<String>,
}

/// A pool on `path` with the busy timeout and WAL settings on every
/// connection.
async fn connect_pool(
    path: &Path,
    options: &sqlx::sqlite::SqliteConnectOptions,
    max_connections: u32,
) -> Result<SqlitePool, AxError> {
    let timeout = busy_timeout();
    let timeout_ms = timeout.as_millis() as i64;

    let pool = with_busy_retry(|| {
        let opts = options.clone();
        async move {
            SqlitePoolOptions::new()
                .max_connections(max_connections)
                .acquire_timeout(timeout)
                .after_connect(move |conn, _meta| {
                    Box::pin(async move {
                        // Belt-and-suspenders: connect options set busy_timeout, but
                        // re-apply on every pooled connection (Windows / sqlx quirks).
                        // Safe: integer milliseconds computed above.
                        sqlx::query(sqlx::AssertSqlSafe(format!(
                            "PRAGMA busy_timeout = {timeout_ms}"
                        )))
                        .execute(&mut *conn)
                        .await?;
                        sqlx::query("PRAGMA wal_autocheckpoint = 1000")
                            .execute(&mut *conn)
                            .await?;
                        // Shrink the -wal file back to this size after a
                        // checkpoint; a full index otherwise leaves a WAL
                        // larger than the database itself.
                        // Safe: integer constant.
                        sqlx::query(sqlx::AssertSqlSafe(format!(
                            "PRAGMA journal_size_limit = {WAL_SIZE_LIMIT_BYTES}"
                        )))
                        .execute(&mut *conn)
                        .await?;
                        Ok(())
                    })
                })
                .connect_with(opts)
                .await
        }
    })
    .await
    .map_err(|e| {
        let message = e.to_string();
        let _ = crate::integrity::note_sql_incident(path, &message);
        AxError::Database(DatabaseError::new(message))
    })?;

    Ok(pool)
}

impl Database {
    pub async fn open(path: &Path) -> Result<Self, AxError> {
        crate::vec_ext::install_sqlite_vec();

        let options = connect_options(path, true);
        // The schema is checked and built on a connection of its own, closed
        // before the shared pool opens: no pooled connection then predates the
        // tables (one that did could keep reading a snapshot without them and
        // fail with "no such table").
        let init = Self {
            pool: connect_pool(path, &options, 1).await?,
            path: path.to_path_buf(),
            opened_inode: None,
        };
        let ready = init.initialize().await;
        init.pool.close().await;
        ready?;

        let pool = connect_pool(path, &options, 3).await?;
        Ok(Self {
            pool,
            path: path.to_path_buf(),
            opened_inode: stat_inode(path),
        })
    }

    async fn initialize(&self) -> Result<(), AxError> {
        // An up-to-date database needs no DDL. Skipping it keeps `open` to two
        // reads, so a command that only reads (`ax status`, `ax query`) does
        // not queue behind a running sync for the whole busy timeout.
        let fingerprint = schema_fingerprint();
        if self.schema_is_current(fingerprint).await {
            return Ok(());
        }
        schema::apply_initial_schema(&self.pool).await?;
        let current = migrations::get_current_version(&self.pool).await?;
        migrations::run_migrations(&self.pool, current).await?;
        // Safe: `fingerprint` is an `i32` hash.
        with_busy_retry(|| async {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "PRAGMA user_version = {fingerprint}"
            )))
            .execute(&self.pool)
            .await
        })
        .await
        .map_err(|e| AxError::Database(DatabaseError::new(format!("schema stamp: {e}"))))?;
        Ok(())
    }

    /// True when this build's schema and every migration already ran on this
    /// file. Reads only. Any error counts as "not current", and the normal
    /// path then runs and reports it.
    async fn schema_is_current(&self, fingerprint: i32) -> bool {
        let stamped: Result<(i32,), _> = sqlx::query_as("PRAGMA user_version")
            .fetch_one(&self.pool)
            .await;
        if !matches!(stamped, Ok((v,)) if v == fingerprint) {
            return false;
        }
        matches!(
            migrations::get_current_version(&self.pool).await,
            Ok(v) if v == migrations::CURRENT_SCHEMA_VERSION
        )
    }

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// CG: `isReplacedOnDisk` — POSIX inode changed at same path (#925).
    pub fn is_replaced_on_disk(&self) -> bool {
        if self.opened_inode.is_none() {
            return false;
        }
        let current = stat_inode(&self.path);
        current.is_some() && current != self.opened_inode
    }

    /// Maintenance for a scoped (incremental) run: `PRAGMA optimize` only
    /// re-analyzes tables whose statistics drifted, instead of a full
    /// `ANALYZE` of the whole database, then checkpoints the WAL.
    pub async fn run_light_maintenance(&self) -> Result<(), AxError> {
        with_busy_retry(|| async {
            sqlx::query("PRAGMA optimize").execute(&self.pool).await?;
            checkpoint_truncate_nowait(&self.pool).await
        })
        .await
        .map_err(|e| AxError::Database(DatabaseError::new(e.to_string())))
    }

    /// Full maintenance for a project-wide run: `ANALYZE` plus a WAL checkpoint.
    pub async fn run_maintenance(&self) -> Result<(), AxError> {
        with_busy_retry(|| async {
            sqlx::query("ANALYZE").execute(&self.pool).await?;
            checkpoint_truncate_nowait(&self.pool).await
        })
        .await
        .map_err(|e| AxError::Database(DatabaseError::new(e.to_string())))
    }

    pub async fn get_journal_mode(&self) -> Result<String, AxError> {
        let row: (String,) = with_busy_retry(|| async {
            sqlx::query_as("PRAGMA journal_mode")
                .fetch_one(&self.pool)
                .await
        })
        .await
        .map_err(|e| AxError::Database(DatabaseError::new(e.to_string())))?;
        Ok(row.0)
    }

    pub async fn close(&self) {
        self.pool.close().await;
    }
}

fn stat_inode(path: &Path) -> Option<String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(path)
            .ok()
            .map(|m| format!("{}:{}", m.dev(), m.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reopen_does_not_wait_for_a_running_writer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(DB_FILENAME);
        let first = Database::open(&path).await.unwrap();

        // A sync in another process: a write transaction that stays open.
        let mut writer = first.pool().acquire().await.unwrap();
        sqlx::query("BEGIN IMMEDIATE")
            .execute(&mut *writer)
            .await
            .unwrap();

        let started = std::time::Instant::now();
        let second = Database::open(&path).await.unwrap();
        let version = migrations::get_current_version(second.pool())
            .await
            .unwrap();
        assert_eq!(version, migrations::CURRENT_SCHEMA_VERSION);
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "open waited {:?} behind the writer",
            started.elapsed()
        );

        sqlx::query("ROLLBACK").execute(&mut *writer).await.unwrap();
    }

    #[tokio::test]
    async fn rewound_schema_version_runs_migrations_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(DB_FILENAME);
        let db = Database::open(&path).await.unwrap();
        sqlx::query("DELETE FROM schema_versions WHERE version = ?")
            .bind(migrations::CURRENT_SCHEMA_VERSION)
            .execute(db.pool())
            .await
            .unwrap();
        drop(db);

        let db = Database::open(&path).await.unwrap();
        let version = migrations::get_current_version(db.pool()).await.unwrap();
        assert_eq!(version, migrations::CURRENT_SCHEMA_VERSION);
    }

    #[tokio::test]
    async fn busy_retry_stops_at_its_time_budget() {
        let started = std::time::Instant::now();
        let mut calls = 0u32;
        let res: Result<(), sqlx::Error> = with_busy_retry_for(Duration::from_millis(100), || {
            calls += 1;
            async {
                tokio::time::sleep(Duration::from_millis(60)).await;
                Err(sqlx::Error::Protocol("database is locked".into()))
            }
        })
        .await;
        assert!(res.is_err());
        assert!(calls < 12, "kept retrying past the budget: {calls} calls");
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn busy_timeout_default_is_generous() {
        // Ensure unset env yields the hardened default (not the old 30s).
        std::env::remove_var("AX_DB_BUSY_TIMEOUT_SECS");
        assert_eq!(busy_timeout(), Duration::from_secs(180));
    }

    #[test]
    fn is_sqlite_busy_detects_code_5() {
        let err = sqlx::Error::Protocol(
            "error returned from database: (code: 5) database is locked".into(),
        );
        assert!(is_sqlite_busy(&err));
    }
}

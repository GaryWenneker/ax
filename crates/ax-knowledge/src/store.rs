//! The knowledge store (decision 2, §6.3): one SQLite file per project at
//! `<home>/.ax/learned-memory/<project dir>/knowledge/knowledge.db`, where
//! `<home>` is `ax_utils::paths::home_dir()` (the same root as
//! `~/.ax/intelligence.db` and `~/.ax/global.db`). Not replicated, not under
//! git, not in the project `ax.db`.
//!
//! - Directories are created 0700 and the database file is 0600 on Unix.
//!   The database file and the lock file are created 0600 before SQLite or
//!   the lock opens them, so the `-wal` and `-shm` files SQLite derives
//!   from the database file are 0600 too; an existing store's files are
//!   set to 0600 on open (P14 decision 8).
//! - Every connection runs with `PRAGMA secure_delete = ON`, so deleted
//!   content is overwritten with zeros instead of lingering in free pages.
//!   [`KnowledgeStore::vacuum`] then rewrites the file and truncates the
//!   write-ahead log, so the old page images there go too (P14 decision 8).
//! - Writes go through a [`Batch`]: one `BEGIN IMMEDIATE` transaction that
//!   commits all or nothing. Dropping a batch without [`Batch::commit`]
//!   rolls it back, which is also how a dry run discards its work.
//! - Every state change appends to the `events` table, which triggers keep
//!   append-only. The one exception is the retention purge
//!   ([`KnowledgeStore::purge_expired`]): in its own transaction it opens a
//!   gate, deletes the events past retention of records that no longer
//!   exist, and closes the gate again.
//! - The store keeps a few invariants whatever the engine asks: a record
//!   that is invalidated or quarantined has no statement; a record is
//!   training-eligible only while active, current (no `valid_until`: a
//!   superseded record is history), verified, not instruction-like, at most
//!   `Internal` and readable by the whole project; source ids and revisions
//!   come from the lineage table only.
//! - **Limits.** `max_records` counts the records that are not invalidated;
//!   `max_database_bytes` counts the pages in use (free pages left by a
//!   purge are reused and not counted). Invalidated records are deleted
//!   once they are older than the retention window, by
//!   [`KnowledgeStore::purge_expired`], which every non-dry run calls at its
//!   start and at its end, so a store that hit a limit recovers as soon as
//!   retention frees space.
//! - A run holds an exclusive file lock (`ax.lock` in the knowledge
//!   directory, `ax_utils::file_lock::FileLock`) for its whole life, so one
//!   project has at most one run at a time across processes. A run row left
//!   `running` by a crashed process is resumed from its checkpoint by the
//!   next run.
//!
//! **Opening.** [`KnowledgeStore::open_at`] creates, migrates and writes the
//! manifest: for `consolidate` and `resolve`. The read actions use
//! [`KnowledgeStore::open_read_only_at`]: a read-only connection that never
//! migrates and never writes the manifest, so it takes no write lock, and
//! refuses a store whose schema is older than this build ("run
//! consolidate"). A dry run on an existing store uses
//! [`KnowledgeStore::open_unchanged_at`]: read-write (its batch is rolled
//! back), but nothing is created, migrated or written on open.
//!
//! **Errors** that may reach a remote caller carry no local path: the lock
//! error says only that another consolidation is running, and file errors
//! drop their path. The full text goes to the local debug log.
//!
//! Reads come in two kinds. `*_unchecked` reads are for the engine and do no
//! access check. Surfaces must use the checked reads ([`KnowledgeStore::read`],
//! [`KnowledgeStore::list`], [`KnowledgeStore::list_page`],
//! [`KnowledgeStore::lineage`], [`KnowledgeStore::conflicts`],
//! [`KnowledgeStore::summary`]), which take a [`KnowledgeCaller`] (T1).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ax_memory::provider::CallerScope;
use ax_utils::file_lock::FileLock;
use serde::{Deserialize, Serialize};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions, SqliteRow};
use sqlx::{ConnectOptions, Row, Sqlite, SqliteConnection, SqlitePool, Transaction};

use crate::canonical::{canonical_record, conflict_id, content_hash};
use crate::config::StoreLimits;
use crate::error::{KnowledgeError, Result};
use crate::model::{
    AccessScope, Classification, Conflict, ConflictState, InvalidationReason, KnowledgeEvent,
    KnowledgeEventKind, KnowledgeRecord, KnowledgeStatus, KnowledgeType, LineageEntry,
    NearDuplicate, QualityFlag, QuarantineReason, RunState, SourceKind, SourceRef,
    VerificationStatus, KNOWLEDGE_SCHEMA_VERSION,
};
use crate::project::{KeySource, ProjectKey};
use crate::schema;
use crate::sources::Cursor;

/// File name of the database inside the knowledge directory.
pub const DB_FILE: &str = "knowledge.db";
/// The `busy` text: another run holds the project lock. The lock is
/// released when that process ends, so waiting is the remedy.
pub const BUSY_TEXT: &str =
    "another consolidation of this project is running; try again when it finishes";
/// The resolution the engine records when it closes a conflict because a
/// side was invalidated.
pub const RESOLUTION_SIDE_INVALIDATED: &str = "side invalidated";
/// The resolution the engine records when it closes a conflict because a
/// side was superseded.
pub const RESOLUTION_SIDE_SUPERSEDED: &str = "side superseded";
/// How many finished run rows the retention purge keeps (newest first).
pub const KEPT_RUNS: i64 = 100;

/// Whether `resolution` is one the engine recorded (not a person).
pub fn is_automatic_resolution(resolution: Option<&str>) -> bool {
    matches!(
        resolution,
        Some(RESOLUTION_SIDE_INVALIDATED) | Some(RESOLUTION_SIDE_SUPERSEDED)
    )
}
/// Directory under `<home>/.ax` that holds every project's learned memory.
pub const LEARNED_MEMORY_DIR: &str = "learned-memory";

/// `<home>/.ax/learned-memory`.
pub fn learned_memory_root() -> Result<PathBuf> {
    ax_utils::paths::home_dir()
        .map(|home| home.join(".ax").join(LEARNED_MEMORY_DIR))
        .ok_or_else(|| KnowledgeError::Io("no home directory".into()))
}

/// `<home>/.ax/learned-memory/<project dir>/knowledge`.
pub fn default_knowledge_dir(project: &ProjectKey) -> Result<PathBuf> {
    Ok(learned_memory_root()?
        .join(project.directory_name())
        .join("knowledge"))
}

#[cfg(unix)]
fn make_private_dir(path: &Path) -> Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    if !path.is_dir() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)?;
    }
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    Ok(())
}

#[cfg(not(unix))]
fn make_private_dir(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path)?;
    Ok(())
}

/// Create `path` as an empty 0600 file if it is missing, and set an
/// existing one to 0600 (Unix). Used for a store's database file before
/// SQLite opens it (SQLite gives the `-wal` and `-shm` files the database
/// file's mode) and for its lock file before the lock opens it. An empty
/// file is a valid new SQLite database.
#[cfg(unix)]
pub(crate) fn make_private_file(path: &Path) -> Result<()> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    if !path.exists() {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
        {
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    }
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(())
}

/// Windows relies on the user profile's ACL; nothing to do.
#[cfg(not(unix))]
pub(crate) fn make_private_file(_path: &Path) -> Result<()> {
    Ok(())
}

/// Set the `-wal` and `-shm` files of the database at `db_path` to 0600
/// when they exist (Unix): a store created before P14 may have left them
/// with the default mode.
#[cfg(unix)]
pub(crate) fn make_private_sidecars(db_path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    for suffix in ["-wal", "-shm"] {
        let mut name = db_path.as_os_str().to_os_string();
        name.push(suffix);
        let path = PathBuf::from(name);
        if path.is_file() {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        }
    }
    Ok(())
}

#[cfg(not(unix))]
pub(crate) fn make_private_sidecars(_db_path: &Path) -> Result<()> {
    Ok(())
}

/// `options` with `PRAGMA secure_delete = ON`, which sqlx runs on every
/// connection it opens: deleted rows are overwritten with zeros, not left
/// in free pages (P14 decision 8). Every learned-memory store connects
/// through this, read-only connections included.
pub(crate) fn with_secure_delete(options: SqliteConnectOptions) -> SqliteConnectOptions {
    options.pragma("secure_delete", "ON")
}

/// What a store's `vacuum` did. Sizes only.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VacuumReport {
    /// The database file's size (pages times page size) before.
    pub bytes_before: u64,
    /// The database file's size after.
    pub bytes_after: u64,
    /// Whether the write-ahead log was checkpointed and truncated to zero
    /// bytes. False when a reader held it: its old frames are then
    /// overwritten by a later checkpoint, not now.
    pub wal_truncated: bool,
}

/// `VACUUM` the database of `pool`, then checkpoint and truncate its
/// write-ahead log. `VACUUM` rebuilds the file, so no free page keeps
/// deleted content; the `TRUNCATE` checkpoint copies the rebuilt pages into
/// the file and empties the log, which still held the page images from
/// before the delete. Must not run inside a transaction or on a read-only
/// pool (`storage`).
pub(crate) async fn vacuum_pool(pool: &SqlitePool) -> Result<VacuumReport> {
    let bytes_before = file_bytes(pool).await?;
    ax_db::with_busy_retry(|| sqlx::query("VACUUM").execute(pool)).await?;
    // Columns: busy, frames in the log, frames checkpointed. A `TRUNCATE`
    // checkpoint that is not busy has emptied the log.
    let (busy, _log, _checkpointed): (i64, i64, i64) = ax_db::with_busy_retry(|| {
        sqlx::query_as("PRAGMA wal_checkpoint(TRUNCATE)").fetch_one(pool)
    })
    .await?;
    Ok(VacuumReport {
        bytes_before,
        bytes_after: file_bytes(pool).await?,
        wal_truncated: busy == 0,
    })
}

/// Pages times page size: the database file's size, free pages included.
async fn file_bytes(pool: &SqlitePool) -> Result<u64> {
    let pages: i64 = sqlx::query_scalar("PRAGMA page_count")
        .fetch_one(pool)
        .await?;
    let page_size: i64 = sqlx::query_scalar("PRAGMA page_size")
        .fetch_one(pool)
        .await?;
    Ok(u64::try_from(pages.saturating_mul(page_size)).unwrap_or(0))
}

/// Who is reading: the memory caller scope of `ax_memory::provider` plus
/// the principal, for owner-only records.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KnowledgeCaller {
    pub scope: CallerScope,
    /// The authenticated principal (local user or remote subject), if any.
    pub principal: Option<String>,
}

/// The store's manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub project_key: String,
    pub key_source: KeySource,
    /// The local checkout path, an alias only (ADR-008).
    pub local_path_alias: Option<String>,
    pub schema_version: u32,
    pub created_at_ms: i64,
}

/// What [`Batch::upsert`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpsertOutcome {
    Inserted,
    Updated,
    /// The record and its lineage were already exactly so; nothing written.
    Unchanged,
}

/// Where an interrupted run resumes. The engine owns the meaning of
/// `phase` and `extra`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkpoint {
    pub phase: String,
    pub source_kind: Option<SourceKind>,
    pub cursor: Option<Cursor>,
    pub batches_committed: u64,
    #[serde(default)]
    pub extra: serde_json::Value,
}

/// A run in progress. Holds the project lock until
/// [`KnowledgeStore::finish_run`] or drop.
pub struct RunHandle {
    pub run_id: String,
    /// A dry run has no `runs` row and writes nothing.
    pub dry_run: bool,
    /// True when this run took over a run a crashed process left `running`.
    pub resumed: bool,
    /// The checkpoint of the resumed run, if it wrote one.
    pub checkpoint: Option<Checkpoint>,
    pub started_at_ms: i64,
    lock: FileLock,
}

impl std::fmt::Debug for RunHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunHandle")
            .field("run_id", &self.run_id)
            .field("dry_run", &self.dry_run)
            .field("resumed", &self.resumed)
            .field("checkpoint", &self.checkpoint)
            .field("started_at_ms", &self.started_at_ms)
            .field("holds_lock", &self.lock.is_held())
            .finish()
    }
}

impl RunHandle {
    /// Whether this handle still holds the project lock.
    pub fn holds_lock(&self) -> bool {
        self.lock.is_held()
    }
}

/// One row of the `runs` table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunInfo {
    pub run_id: String,
    pub state: RunState,
    pub dry_run: bool,
    pub checkpoint: Option<Checkpoint>,
    pub summary: Option<serde_json::Value>,
    pub started_at_ms: i64,
    pub checkpoint_at_ms: Option<i64>,
    pub finished_at_ms: Option<i64>,
}

/// Which records an engine read or a listing returns.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecordFilter {
    pub status: Option<KnowledgeStatus>,
    pub knowledge_type: Option<KnowledgeType>,
    /// Only ids greater than this (paging in id order).
    pub after: Option<String>,
    /// At most this many; 0 means 100.
    pub limit: u32,
}

/// One page of [`KnowledgeStore::list_page`]: the records the caller may
/// read, in id order, with the count of the records it skipped.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RecordPage {
    pub records: Vec<KnowledgeRecord>,
    /// The `after` of the next page; `None` when the store has no more
    /// records matching the filter.
    pub next: Option<String>,
    /// Records matching the filter that the caller may not read, among the
    /// ones this page passed over. Counted, never returned.
    pub hidden: u64,
}

/// Records read per query while [`KnowledgeStore::list_page`] fills a page.
const LIST_SCAN_PAGE: u32 = 200;

/// Counts for `status`. No statement text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoreSummary {
    pub project_key: String,
    pub schema_version: u32,
    pub records_by_status: BTreeMap<String, u64>,
    /// Records that are training-eligible now (the store invariant in
    /// `finalise`). A count; additive (P13 decision 4).
    #[serde(default)]
    pub training_eligible: u64,
    pub open_conflicts: u64,
    pub near_duplicates: u64,
    pub last_event_seq: i64,
    pub last_run: Option<RunInfo>,
}

/// What [`KnowledgeStore::read_snapshot_unchecked`] returns: one point in
/// time of the whole store. Contains statement text; never leaves the
/// engine.
#[derive(Debug, Clone, Default)]
pub struct KnowledgeSnapshot {
    pub schema_version: u32,
    /// Every record, in id order.
    pub records: Vec<KnowledgeRecord>,
    pub conflicts: Vec<Conflict>,
    pub near_duplicates: Vec<NearDuplicate>,
    /// `(old, new)`, as [`Batch::supersession_pairs`].
    pub supersession_pairs: Vec<(String, String)>,
    /// The events after the seq asked for, oldest first.
    pub events: Vec<KnowledgeEvent>,
    /// The highest event seq the store ever assigned (its `AUTOINCREMENT`
    /// high-water mark), whether or not that event is still retained; 0
    /// when there was none. Never decreases.
    pub last_event_seq: i64,
    /// The lowest event seq still retained, if any.
    pub oldest_event_seq: Option<i64>,
}

/// One project's knowledge store.
#[derive(Debug, Clone)]
pub struct KnowledgeStore {
    pool: SqlitePool,
    dir: PathBuf,
    project: ProjectKey,
    limits: StoreLimits,
}

impl KnowledgeStore {
    /// Open (and create) the store of `project` at its default location.
    pub async fn open(project: &ProjectKey, limits: StoreLimits) -> Result<Self> {
        let root = learned_memory_root()?;
        if let Some(ax_dir) = root.parent() {
            std::fs::create_dir_all(ax_dir)?;
        }
        let project_dir = root.join(project.directory_name());
        make_private_dir(&root)?;
        make_private_dir(&project_dir)?;
        Self::open_at(&project_dir.join("knowledge"), project, limits).await
    }

    /// The store of `project` at its default location, if one exists.
    /// Creates nothing, but migrates an existing store (write actions).
    pub async fn open_existing(project: &ProjectKey, limits: StoreLimits) -> Result<Option<Self>> {
        let dir = default_knowledge_dir(project)?;
        Self::open_existing_at(&dir, project, limits).await
    }

    /// [`KnowledgeStore::open_existing`] in `dir`.
    pub async fn open_existing_at(
        dir: &Path,
        project: &ProjectKey,
        limits: StoreLimits,
    ) -> Result<Option<Self>> {
        if !dir.join(DB_FILE).is_file() {
            return Ok(None);
        }
        Self::open_at(dir, project, limits).await.map(Some)
    }

    /// Open (and create) the store in `dir`, migrate it and check that it
    /// belongs to `project`.
    pub async fn open_at(dir: &Path, project: &ProjectKey, limits: StoreLimits) -> Result<Self> {
        make_private_dir(dir)?;
        let path = dir.join(DB_FILE);
        make_private_file(&path)?;
        let options = with_secure_delete(ax_db::connect_options(&path, true));
        let pool = ax_db::with_busy_retry(|| {
            SqlitePoolOptions::new()
                .max_connections(4)
                .connect_with(options.clone())
        })
        .await?;
        make_private_sidecars(&path)?;
        schema::migrate(&pool).await?;
        let store = Self {
            pool,
            dir: dir.to_path_buf(),
            project: project.clone(),
            limits,
        };
        store.write_manifest().await?;
        Ok(store)
    }

    /// The store in `dir` for reading only, if it exists: a read-only
    /// connection, no migration, no manifest write, so it never takes a
    /// write lock and never waits for a run. `invalid` when the store
    /// belongs to another project, or its schema is older than this build
    /// (run `consolidate` to upgrade it) or newer.
    pub async fn open_read_only_at(
        dir: &Path,
        project: &ProjectKey,
        limits: StoreLimits,
    ) -> Result<Option<Self>> {
        match Self::open_checked(dir, project, limits, true).await? {
            Opened::Missing => Ok(None),
            Opened::Outdated(found) => Err(outdated(found)),
            Opened::Store(store) => Ok(Some(store)),
        }
    }

    /// [`KnowledgeStore::open_read_only_at`], but a store with an older
    /// schema is `Some(Err(found version))` instead of an error (for
    /// `status`, which reports it).
    pub async fn open_read_only_or_outdated_at(
        dir: &Path,
        project: &ProjectKey,
        limits: StoreLimits,
    ) -> Result<Option<std::result::Result<Self, u32>>> {
        Ok(
            match Self::open_checked(dir, project, limits, true).await? {
                Opened::Missing => None,
                Opened::Outdated(found) => Some(Err(found)),
                Opened::Store(store) => Some(Ok(store)),
            },
        )
    }

    /// The existing store in `dir`, read-write but opened without creating,
    /// migrating or writing anything: for a dry run, whose single batch is
    /// rolled back. `None` when no store exists; `invalid` as
    /// [`KnowledgeStore::open_read_only_at`].
    pub async fn open_unchanged_at(
        dir: &Path,
        project: &ProjectKey,
        limits: StoreLimits,
    ) -> Result<Option<Self>> {
        match Self::open_checked(dir, project, limits, false).await? {
            Opened::Missing => Ok(None),
            Opened::Outdated(found) => Err(outdated(found)),
            Opened::Store(store) => Ok(Some(store)),
        }
    }

    async fn open_checked(
        dir: &Path,
        project: &ProjectKey,
        limits: StoreLimits,
        read_only: bool,
    ) -> Result<Opened> {
        let path = dir.join(DB_FILE);
        if !path.is_file() {
            return Ok(Opened::Missing);
        }
        let options = with_secure_delete(
            SqliteConnectOptions::new()
                .filename(&path)
                .create_if_missing(false)
                .read_only(read_only)
                .busy_timeout(ax_db::busy_timeout())
                .disable_statement_logging(),
        );
        let pool = ax_db::with_busy_retry(|| {
            SqlitePoolOptions::new()
                .max_connections(4)
                .connect_with(options.clone())
        })
        .await?;
        let store = Self {
            pool,
            dir: dir.to_path_buf(),
            project: project.clone(),
            limits,
        };
        match store.check_opened().await {
            Ok(None) => Ok(Opened::Store(store)),
            Ok(Some(found)) => {
                store.close().await;
                Ok(Opened::Outdated(found))
            }
            Err(error) => {
                store.close().await;
                Err(error)
            }
        }
    }

    /// `Some(version)` when the schema is older than this build; an error
    /// when it is newer or the store belongs to another project.
    async fn check_opened(&self) -> Result<Option<u32>> {
        let found = schema::version(&self.pool).await?;
        if found > schema::current() {
            return Err(KnowledgeError::Invalid(format!(
                "knowledge store schema {found} is newer than this build reads ({})",
                schema::current()
            )));
        }
        if found < schema::current() {
            return Ok(Some(found));
        }
        let key: Option<String> =
            sqlx::query_scalar("SELECT value FROM manifest WHERE key = 'project_key'")
                .fetch_optional(&self.pool)
                .await?;
        if key.as_deref() != Some(self.project.key.as_str()) {
            return Err(KnowledgeError::Invalid(
                "this knowledge store belongs to another project".into(),
            ));
        }
        Ok(None)
    }

    async fn write_manifest(&self) -> Result<()> {
        let mut tx = self.begin().await?;
        let existing: Option<String> =
            sqlx::query_scalar("SELECT value FROM manifest WHERE key = 'project_key'")
                .fetch_optional(&mut *tx)
                .await?;
        if let Some(existing) = existing {
            if existing != self.project.key {
                return Err(KnowledgeError::Invalid(
                    "this knowledge store belongs to another project".into(),
                ));
            }
        }
        let now = crate::model::now_ms();
        let fixed = [
            ("project_key", self.project.key.clone()),
            ("key_source", self.project.source.as_str().to_string()),
            ("created_at_ms", now.to_string()),
        ];
        for (key, value) in fixed {
            sqlx::query("INSERT OR IGNORE INTO manifest (key, value) VALUES (?, ?)")
                .bind(key)
                .bind(value)
                .execute(&mut *tx)
                .await?;
        }
        let mut current = vec![("schema_version", schema::current().to_string())];
        if let Some(alias) = &self.project.local_alias {
            current.push(("local_path_alias", alias.clone()));
        }
        for (key, value) in current {
            sqlx::query(
                "INSERT INTO manifest (key, value) VALUES (?, ?)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            )
            .bind(key)
            .bind(value)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    async fn begin(&self) -> Result<Transaction<'static, Sqlite>> {
        Ok(ax_db::with_busy_retry(|| self.pool.begin_with("BEGIN IMMEDIATE")).await?)
    }

    pub fn project(&self) -> &ProjectKey {
        &self.project
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn db_path(&self) -> PathBuf {
        self.dir.join(DB_FILE)
    }

    pub fn limits(&self) -> StoreLimits {
        self.limits
    }

    /// The pool, for tests and diagnostics. Writes must go through
    /// [`Batch`].
    #[doc(hidden)]
    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    /// Close the pool.
    pub async fn close(&self) {
        self.pool.close().await;
    }

    pub async fn manifest(&self) -> Result<Manifest> {
        let rows = sqlx::query("SELECT key, value FROM manifest")
            .fetch_all(&self.pool)
            .await?;
        let mut values = BTreeMap::new();
        for row in rows {
            values.insert(
                row.try_get::<String, _>("key")?,
                row.try_get::<String, _>("value")?,
            );
        }
        let corrupt = |what: &str| KnowledgeError::Storage(format!("manifest has no valid {what}"));
        Ok(Manifest {
            project_key: values
                .get("project_key")
                .cloned()
                .ok_or_else(|| corrupt("project_key"))?,
            key_source: values
                .get("key_source")
                .and_then(|value| KeySource::parse(value))
                .ok_or_else(|| corrupt("key_source"))?,
            local_path_alias: values.get("local_path_alias").cloned(),
            schema_version: values
                .get("schema_version")
                .and_then(|value| value.parse().ok())
                .ok_or_else(|| corrupt("schema_version"))?,
            created_at_ms: values
                .get("created_at_ms")
                .and_then(|value| value.parse().ok())
                .ok_or_else(|| corrupt("created_at_ms"))?,
        })
    }

    /// Start a write transaction. Refused with `quota` when the database
    /// file has reached `max_database_bytes`. `run_id` is stamped on every
    /// event the batch appends.
    pub async fn batch(&self, run_id: Option<&str>) -> Result<Batch> {
        let bytes = self.used_bytes().await?;
        if bytes >= self.limits.max_database_bytes {
            return Err(KnowledgeError::Quota(format!(
                "knowledge store is {bytes} bytes; the limit is {}",
                self.limits.max_database_bytes
            )));
        }
        self.batch_unlimited(run_id).await
    }

    /// The bytes of the pages in use: free pages (left by a purge, reused
    /// by later writes) are not counted.
    pub async fn used_bytes(&self) -> Result<u64> {
        let pages: i64 = sqlx::query_scalar("PRAGMA page_count")
            .fetch_one(&self.pool)
            .await?;
        let free: i64 = sqlx::query_scalar("PRAGMA freelist_count")
            .fetch_one(&self.pool)
            .await?;
        let page_size: i64 = sqlx::query_scalar("PRAGMA page_size")
            .fetch_one(&self.pool)
            .await?;
        Ok(u64::try_from(pages.saturating_sub(free).saturating_mul(page_size)).unwrap_or(0))
    }

    /// A batch without the size check: for the retention purge, which must
    /// run on a store that reached its size limit.
    async fn batch_unlimited(&self, run_id: Option<&str>) -> Result<Batch> {
        Ok(Batch {
            tx: self.begin().await?,
            project: self.project.key.clone(),
            limits: self.limits,
            run_id: run_id.map(str::to_string),
        })
    }

    // ---- single-operation writes (each its own batch) ----

    /// [`Batch::upsert`] in its own transaction.
    pub async fn upsert(
        &self,
        record: &KnowledgeRecord,
        lineage: &[LineageEntry],
    ) -> Result<UpsertOutcome> {
        let mut batch = self.batch(None).await?;
        let outcome = batch.upsert(record, lineage).await?;
        batch.commit().await?;
        Ok(outcome)
    }

    /// [`Batch::mark_invalidated`] in its own transaction.
    pub async fn mark_invalidated(
        &self,
        knowledge_id: &str,
        reason: InvalidationReason,
        at_ms: i64,
    ) -> Result<bool> {
        let mut batch = self.batch(None).await?;
        let changed = batch.mark_invalidated(knowledge_id, reason, at_ms).await?;
        batch.commit().await?;
        Ok(changed)
    }

    /// [`Batch::quarantine`] in its own transaction.
    pub async fn quarantine(
        &self,
        knowledge_id: &str,
        reason: QuarantineReason,
        at_ms: i64,
    ) -> Result<bool> {
        let mut batch = self.batch(None).await?;
        let changed = batch.quarantine(knowledge_id, reason, at_ms).await?;
        batch.commit().await?;
        Ok(changed)
    }

    /// The retention purge (§6.3). In one transaction:
    ///
    /// - delete the invalidated records whose last change is older than the
    ///   retention window, with their lineage, near-duplicate links and
    ///   conflicts, and append a `purged` event for each;
    /// - delete the events older than the window whose record no longer
    ///   exists, through the events table's retention gate (opened for that
    ///   one statement and closed again before the commit);
    /// - delete the finished run rows beyond the newest [`KEPT_RUNS`] (each
    ///   holds a summary; `status` reads only the last one). A running row
    ///   is never deleted.
    ///
    /// Quarantined records are kept while their source exists (when it goes
    /// they are invalidated, then purged). Not subject to the size limit, so
    /// a store that reached it can recover. Returns how many records were
    /// purged.
    pub async fn purge_expired(&self, now_ms: i64) -> Result<u64> {
        let cutoff = now_ms.saturating_sub(self.limits.retention_ms());
        let mut batch = self.batch_unlimited(None).await?;
        let ids: Vec<String> = sqlx::query_scalar(
            "SELECT knowledge_id FROM records
             WHERE status = 'invalidated' AND updated_at_ms < ?
             ORDER BY knowledge_id",
        )
        .bind(cutoff)
        .fetch_all(&mut *batch.tx)
        .await?;
        for id in &ids {
            for sql in [
                "DELETE FROM near_duplicates WHERE knowledge_a = ?1 OR knowledge_b = ?1",
                "DELETE FROM conflicts WHERE knowledge_a = ?1 OR knowledge_b = ?1",
                "DELETE FROM lineage WHERE knowledge_id = ?1",
                "DELETE FROM records WHERE knowledge_id = ?1",
            ] {
                sqlx::query(sql).bind(id).execute(&mut *batch.tx).await?;
            }
            batch
                .append_event(id, KnowledgeEventKind::Purged, None, now_ms)
                .await?;
        }
        let expired: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM events
             WHERE at_ms < ?1
               AND NOT EXISTS (SELECT 1 FROM records r WHERE r.knowledge_id = events.knowledge_id)",
        )
        .bind(cutoff)
        .fetch_one(&mut *batch.tx)
        .await?;
        if expired > 0 {
            sqlx::query("INSERT INTO retention_gate (held) VALUES (1)")
                .execute(&mut *batch.tx)
                .await?;
            sqlx::query(
                "DELETE FROM events
                 WHERE at_ms < ?1
                   AND NOT EXISTS (SELECT 1 FROM records r WHERE r.knowledge_id = events.knowledge_id)",
            )
            .bind(cutoff)
            .execute(&mut *batch.tx)
            .await?;
            sqlx::query("DELETE FROM retention_gate")
                .execute(&mut *batch.tx)
                .await?;
        }
        sqlx::query(
            "DELETE FROM runs
             WHERE state != 'running'
               AND run_id NOT IN (SELECT run_id FROM runs
                                   WHERE state != 'running'
                                   ORDER BY started_at_ms DESC, run_id DESC
                                   LIMIT ?1)",
        )
        .bind(KEPT_RUNS)
        .execute(&mut *batch.tx)
        .await?;
        batch.commit().await?;
        Ok(ids.len() as u64)
    }

    /// Rewrite the database file so that no deleted content survives in it
    /// or in its write-ahead log: `VACUUM`, then a `TRUNCATE` checkpoint
    /// (P14 decision 8; the last step of `sweep`). Run it after
    /// [`KnowledgeStore::purge_expired`], while holding the project lock
    /// ([`KnowledgeStore::begin_run`]), never in a dry run. Not subject to
    /// the size limit. `storage` on a store opened read-only.
    pub async fn vacuum(&self) -> Result<VacuumReport> {
        vacuum_pool(&self.pool).await
    }

    // ---- engine reads (no access check) ----

    /// A record by id. No access check: engine use only.
    pub async fn record_unchecked(&self, knowledge_id: &str) -> Result<Option<KnowledgeRecord>> {
        let mut conn = self.pool.acquire().await?;
        load_record(&mut conn, knowledge_id).await
    }

    /// Records matching `filter`, in id order. No access check.
    pub async fn records_unchecked(&self, filter: &RecordFilter) -> Result<Vec<KnowledgeRecord>> {
        let mut conn = self.pool.acquire().await?;
        load_records(&mut conn, filter).await
    }

    /// The lineage of one record. No access check.
    pub async fn lineage_unchecked(&self, knowledge_id: &str) -> Result<Vec<LineageEntry>> {
        let mut conn = self.pool.acquire().await?;
        load_lineage(&mut conn, knowledge_id).await
    }

    /// Every lineage row whose source is of `kind`, in source id order: what
    /// the engine compares with `Source::revisions`. No access check.
    pub async fn lineage_by_kind(&self, kind: SourceKind) -> Result<Vec<LineageEntry>> {
        let rows = sqlx::query(
            "SELECT knowledge_id, source_kind, source_id, source_revision, observed_at_ms
             FROM lineage WHERE source_kind = ? ORDER BY source_id, knowledge_id",
        )
        .bind(kind.as_str())
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(lineage_from_row).collect()
    }

    /// Ids of the records derived from `source`. No access check.
    pub async fn records_for_source(&self, source: &SourceRef) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar(
            "SELECT knowledge_id FROM lineage WHERE source_kind = ? AND source_id = ?
             ORDER BY knowledge_id",
        )
        .bind(source.kind.as_str())
        .bind(&source.id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// The ids of the records derived from `source` that are not
    /// invalidated, sorted: the record step of `affected` (P14 decision 4).
    /// Ids only, never text. Unlike [`KnowledgeStore::records_for_source`]
    /// an invalidated record is left out: it holds no statement and depends
    /// on nothing any more, so once a `sweep` has invalidated them the
    /// answer is empty. Owner-only records are included (their ids, not
    /// their text), so the surface must require the admin grant first. No
    /// access check.
    pub async fn records_by_source(&self, source: &SourceRef) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar(
            "SELECT DISTINCT l.knowledge_id FROM lineage l
               JOIN records r ON r.knowledge_id = l.knowledge_id
              WHERE l.source_kind = ? AND l.source_id = ? AND r.status != 'invalidated'
              ORDER BY l.knowledge_id",
        )
        .bind(source.kind.as_str())
        .bind(&source.id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Conflicts, optionally of one state. No access check.
    pub async fn conflicts_unchecked(&self, state: Option<ConflictState>) -> Result<Vec<Conflict>> {
        let rows = sqlx::query(
            "SELECT * FROM conflicts WHERE (?1 IS NULL OR state = ?1) ORDER BY conflict_id",
        )
        .bind(state.map(ConflictState::as_str))
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(conflict_from_row).collect()
    }

    /// Near-duplicate links of one record. No access check.
    pub async fn near_duplicates_unchecked(
        &self,
        knowledge_id: &str,
    ) -> Result<Vec<NearDuplicate>> {
        let rows = sqlx::query(
            "SELECT * FROM near_duplicates WHERE knowledge_a = ?1 OR knowledge_b = ?1
             ORDER BY knowledge_a, knowledge_b",
        )
        .bind(knowledge_id)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(near_duplicate_from_row).collect()
    }

    /// The stored cursor of a source kind.
    pub async fn cursor(&self, kind: SourceKind) -> Result<Option<Cursor>> {
        let text: Option<String> =
            sqlx::query_scalar("SELECT cursor_json FROM cursors WHERE source_kind = ?")
                .bind(kind.as_str())
                .fetch_optional(&self.pool)
                .await?;
        Ok(match text {
            Some(text) => Some(serde_json::from_str(&text)?),
            None => None,
        })
    }

    /// Every source id of `kind` the engine handled, with the revision it
    /// handled. No access check.
    pub async fn seen_by_kind(&self, kind: SourceKind) -> Result<BTreeMap<String, String>> {
        let rows =
            sqlx::query("SELECT source_id, source_revision FROM source_seen WHERE source_kind = ?")
                .bind(kind.as_str())
                .fetch_all(&self.pool)
                .await?;
        rows.iter()
            .map(|row| -> Result<(String, String)> {
                Ok((row.try_get("source_id")?, row.try_get("source_revision")?))
            })
            .collect()
    }

    /// Events after `after_seq`, oldest first, at most `limit` (0 means
    /// 1000). Ids, kinds and reasons only, never statement text; P07 reads
    /// this to invalidate its own derived records.
    pub async fn events_since(&self, after_seq: i64, limit: u32) -> Result<Vec<KnowledgeEvent>> {
        let limit = if limit == 0 { 1000 } else { limit };
        let rows = sqlx::query("SELECT * FROM events WHERE seq > ? ORDER BY seq LIMIT ?")
            .bind(after_seq)
            .bind(i64::from(limit))
            .fetch_all(&self.pool)
            .await?;
        rows.iter().map(event_from_row).collect()
    }

    /// Everything a dataset build reads, from one point in time (P07
    /// decision 8): every record with its lineage, every conflict, every
    /// near-duplicate link, the supersession pairs, the schema version, the
    /// events after `after_seq`, the event seq high-water mark (never
    /// decreases, even when retention deleted the newest events) and the
    /// lowest retained event seq. Read in one deferred (read-only)
    /// transaction, so every part comes from the same snapshot; it takes no
    /// write lock, runs no quota check and is rolled back. Each table is
    /// read with one query (no per-record reads). No access check: engine
    /// use only.
    pub async fn read_snapshot_unchecked(&self, after_seq: i64) -> Result<KnowledgeSnapshot> {
        let tx = ax_db::with_busy_retry(|| self.pool.begin_with("BEGIN DEFERRED")).await?;
        let mut batch = Batch {
            tx,
            project: self.project.key.clone(),
            limits: self.limits,
            run_id: None,
        };
        let schema_version: Option<String> =
            sqlx::query_scalar("SELECT value FROM manifest WHERE key = 'schema_version'")
                .fetch_optional(&mut *batch.tx)
                .await?;
        let schema_version: u32 = schema_version
            .and_then(|value| value.parse().ok())
            .ok_or_else(|| {
                KnowledgeError::Storage("manifest has no valid schema_version".into())
            })?;
        let mut lineage: BTreeMap<String, Vec<LineageEntry>> = BTreeMap::new();
        let rows = sqlx::query(
            "SELECT knowledge_id, source_kind, source_id, source_revision, observed_at_ms
             FROM lineage ORDER BY knowledge_id, source_kind, source_id",
        )
        .fetch_all(&mut *batch.tx)
        .await?;
        for row in &rows {
            let entry = lineage_from_row(row)?;
            lineage
                .entry(entry.knowledge_id.clone())
                .or_default()
                .push(entry);
        }
        let rows = sqlx::query("SELECT * FROM records ORDER BY knowledge_id")
            .fetch_all(&mut *batch.tx)
            .await?;
        let mut records = Vec::with_capacity(rows.len());
        for row in &rows {
            let id: String = row.try_get("knowledge_id")?;
            let entries = lineage.get(&id).map(Vec::as_slice).unwrap_or(&[]);
            records.push(record_from_row(row, entries)?);
        }
        let rows = sqlx::query("SELECT * FROM conflicts ORDER BY conflict_id")
            .fetch_all(&mut *batch.tx)
            .await?;
        let conflicts = rows
            .iter()
            .map(conflict_from_row)
            .collect::<Result<Vec<_>>>()?;
        let rows = sqlx::query("SELECT * FROM near_duplicates ORDER BY knowledge_a, knowledge_b")
            .fetch_all(&mut *batch.tx)
            .await?;
        let near_duplicates = rows
            .iter()
            .map(near_duplicate_from_row)
            .collect::<Result<Vec<_>>>()?;
        let supersession_pairs = batch.supersession_pairs().await?;
        let rows = sqlx::query("SELECT * FROM events WHERE seq > ? ORDER BY seq")
            .bind(after_seq)
            .fetch_all(&mut *batch.tx)
            .await?;
        let events = rows
            .iter()
            .map(event_from_row)
            .collect::<Result<Vec<_>>>()?;
        // The high-water mark comes from `sqlite_sequence` (the events
        // table is `AUTOINCREMENT`), not from `MAX(seq)` of the retained
        // rows: the retention purge may delete the newest events, and the
        // mark must never fall back (P07-C01-F01). `MAX(seq)` covers a store
        // whose `sqlite_sequence` row is missing.
        let (last, oldest): (Option<i64>, Option<i64>) = sqlx::query_as(
            "SELECT MAX(
                        COALESCE((SELECT seq FROM sqlite_sequence WHERE name = 'events'), 0),
                        COALESCE(MAX(seq), 0)
                    ),
                    MIN(seq)
             FROM events",
        )
        .fetch_one(&mut *batch.tx)
        .await?;
        batch.rollback().await?;
        Ok(KnowledgeSnapshot {
            schema_version,
            records,
            conflicts,
            near_duplicates,
            supersession_pairs,
            events,
            last_event_seq: last.unwrap_or(0),
            oldest_event_seq: oldest,
        })
    }

    // ---- checked reads (surfaces) ----

    fn check_project(&self, caller: &KnowledgeCaller) -> Result<()> {
        if !caller.scope.may_read_memory {
            return Err(KnowledgeError::Unauthorised(
                "caller may not read memory".into(),
            ));
        }
        if !caller.scope.project_ids.contains(&self.project.key) {
            return Err(KnowledgeError::Unauthorised(
                "project is outside the caller's scope".into(),
            ));
        }
        Ok(())
    }

    fn visible(&self, caller: &KnowledgeCaller, record: &KnowledgeRecord) -> bool {
        record.access.project == self.project.key
            && record.project_id == self.project.key
            && record.access.owner_permits(caller.principal.as_deref())
    }

    /// A record the caller may read. `unauthorised` when the project is
    /// outside the caller's scope; `None` when the record does not exist or
    /// is owner-only for someone else (its existence is not disclosed).
    pub async fn read(
        &self,
        caller: &KnowledgeCaller,
        knowledge_id: &str,
    ) -> Result<Option<KnowledgeRecord>> {
        self.check_project(caller)?;
        Ok(self
            .record_unchecked(knowledge_id)
            .await?
            .filter(|record| self.visible(caller, record)))
    }

    /// Records the caller may read, matching `filter`.
    pub async fn list(
        &self,
        caller: &KnowledgeCaller,
        filter: &RecordFilter,
    ) -> Result<Vec<KnowledgeRecord>> {
        self.check_project(caller)?;
        Ok(self
            .records_unchecked(filter)
            .await?
            .into_iter()
            .filter(|record| self.visible(caller, record))
            .collect())
    }

    /// One page of the records the caller may read, matching `filter`
    /// (`limit` 0 means 100). Unlike [`KnowledgeStore::list`] it reads on
    /// until it has `limit` readable records or the store ends, so a record
    /// the caller may not read never shortens a page; those are counted in
    /// [`RecordPage::hidden`] (P13 decision 4).
    pub async fn list_page(
        &self,
        caller: &KnowledgeCaller,
        filter: &RecordFilter,
    ) -> Result<RecordPage> {
        self.check_project(caller)?;
        let limit = if filter.limit == 0 { 100 } else { filter.limit };
        let want = limit as usize;
        let mut page = RecordPage::default();
        let mut after = filter.after.clone();
        loop {
            let scanned = self
                .records_unchecked(&RecordFilter {
                    status: filter.status,
                    knowledge_type: filter.knowledge_type,
                    after: after.clone(),
                    limit: LIST_SCAN_PAGE,
                })
                .await?;
            let full = scanned.len() >= LIST_SCAN_PAGE as usize;
            let mut rest = scanned.into_iter();
            for record in rest.by_ref() {
                after = Some(record.knowledge_id.clone());
                if !self.visible(caller, &record) {
                    page.hidden += 1;
                    continue;
                }
                page.records.push(record);
                if page.records.len() >= want {
                    break;
                }
            }
            if page.records.len() >= want {
                if full || !rest.as_slice().is_empty() {
                    page.next = after;
                }
                return Ok(page);
            }
            if !full {
                return Ok(page);
            }
        }
    }

    /// The lineage of a record the caller may read; `not_found` otherwise.
    pub async fn lineage(
        &self,
        caller: &KnowledgeCaller,
        knowledge_id: &str,
    ) -> Result<Vec<LineageEntry>> {
        if self.read(caller, knowledge_id).await?.is_none() {
            return Err(KnowledgeError::NotFound(format!(
                "no knowledge record {knowledge_id}"
            )));
        }
        self.lineage_unchecked(knowledge_id).await
    }

    /// Conflicts whose both sides the caller may read.
    pub async fn conflicts(
        &self,
        caller: &KnowledgeCaller,
        state: Option<ConflictState>,
    ) -> Result<Vec<Conflict>> {
        self.check_project(caller)?;
        let mut visible = Vec::new();
        for conflict in self.conflicts_unchecked(state).await? {
            let a = self.read(caller, &conflict.knowledge_a).await?;
            let b = self.read(caller, &conflict.knowledge_b).await?;
            if a.is_some() && b.is_some() {
                visible.push(conflict);
            }
        }
        Ok(visible)
    }

    /// Counts for `status`. Needs project scope; holds no text.
    pub async fn summary(&self, caller: &KnowledgeCaller) -> Result<StoreSummary> {
        self.check_project(caller)?;
        let rows = sqlx::query("SELECT status, COUNT(*) AS n FROM records GROUP BY status")
            .fetch_all(&self.pool)
            .await?;
        let mut records_by_status = BTreeMap::new();
        for status in KnowledgeStatus::ALL {
            records_by_status.insert(status.as_str().to_string(), 0);
        }
        for row in rows {
            let count = u64::try_from(row.try_get::<i64, _>("n")?).unwrap_or(0);
            records_by_status.insert(row.try_get::<String, _>("status")?, count);
        }
        let training_eligible: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM records WHERE training_eligible = 1")
                .fetch_one(&self.pool)
                .await?;
        let open_conflicts: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM conflicts WHERE state = 'open'")
                .fetch_one(&self.pool)
                .await?;
        let near_duplicates: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM near_duplicates")
            .fetch_one(&self.pool)
            .await?;
        let last_event_seq: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(seq), 0) FROM events")
            .fetch_one(&self.pool)
            .await?;
        Ok(StoreSummary {
            project_key: self.project.key.clone(),
            schema_version: schema::version(&self.pool).await?,
            records_by_status,
            training_eligible: u64::try_from(training_eligible).unwrap_or(0),
            open_conflicts: u64::try_from(open_conflicts).unwrap_or(0),
            near_duplicates: u64::try_from(near_duplicates).unwrap_or(0),
            last_event_seq,
            last_run: self.last_run().await?,
        })
    }

    // ---- runs ----

    /// Take the project lock and start a run. `busy` when another run holds
    /// the lock. A run row left `running` by a crashed process is taken over
    /// (`resumed`, with its checkpoint). A dry run takes the lock but has no
    /// row and resumes nothing.
    pub async fn begin_run(&self, dry_run: bool) -> Result<RunHandle> {
        let mut lock = FileLock::new(&self.dir);
        // Created 0600 here: the lock would create it with the default mode.
        make_private_file(lock.path())?;
        // A held lock is `busy` with [`BUSY_TEXT`]; the lock path and the
        // holder's PID go to the local debug log only (`KnowledgeError`'s
        // `From<AxError>`).
        lock.acquire_wait_async(Duration::ZERO).await?;
        let now = crate::model::now_ms();
        if dry_run {
            return Ok(RunHandle {
                run_id: new_run_id("dry", now),
                dry_run: true,
                resumed: false,
                checkpoint: None,
                started_at_ms: now,
                lock,
            });
        }
        let mut tx = self.begin().await?;
        let running = sqlx::query(
            "SELECT run_id, checkpoint_json, started_at_ms FROM runs WHERE state = 'running'",
        )
        .fetch_optional(&mut *tx)
        .await?;
        let handle = match running {
            Some(row) => {
                let run_id: String = row.try_get("run_id")?;
                let checkpoint = match row.try_get::<Option<String>, _>("checkpoint_json")? {
                    Some(text) => Some(serde_json::from_str(&text)?),
                    None => None,
                };
                sqlx::query("UPDATE runs SET holder_pid = ? WHERE run_id = ?")
                    .bind(i64::from(std::process::id()))
                    .bind(&run_id)
                    .execute(&mut *tx)
                    .await?;
                RunHandle {
                    run_id,
                    dry_run: false,
                    resumed: true,
                    checkpoint,
                    started_at_ms: row.try_get("started_at_ms")?,
                    lock,
                }
            }
            None => {
                let run_id = new_run_id("run", now);
                sqlx::query(
                    "INSERT INTO runs (run_id, state, dry_run, holder_pid, started_at_ms)
                     VALUES (?, 'running', 0, ?, ?)",
                )
                .bind(&run_id)
                .bind(i64::from(std::process::id()))
                .bind(now)
                .execute(&mut *tx)
                .await?;
                RunHandle {
                    run_id,
                    dry_run: false,
                    resumed: false,
                    checkpoint: None,
                    started_at_ms: now,
                    lock,
                }
            }
        };
        tx.commit().await?;
        Ok(handle)
    }

    /// End a run as `Finished` or `Failed` with a summary (counts only),
    /// and release the project lock.
    pub async fn finish_run(
        &self,
        mut run: RunHandle,
        state: RunState,
        summary: &serde_json::Value,
    ) -> Result<()> {
        if state == RunState::Running {
            return Err(KnowledgeError::Invalid(
                "a run finishes as finished or failed".into(),
            ));
        }
        if !run.dry_run {
            let mut tx = self.begin().await?;
            let done = sqlx::query(
                "UPDATE runs SET state = ?, summary_json = ?, finished_at_ms = ?
                 WHERE run_id = ? AND state = 'running'",
            )
            .bind(state.as_str())
            .bind(serde_json::to_string(summary)?)
            .bind(crate::model::now_ms())
            .bind(&run.run_id)
            .execute(&mut *tx)
            .await?;
            if done.rows_affected() == 0 {
                return Err(KnowledgeError::NotFound(format!(
                    "no running run {}",
                    run.run_id
                )));
            }
            tx.commit().await?;
        }
        run.lock.release()?;
        Ok(())
    }

    /// The most recently started run.
    pub async fn last_run(&self) -> Result<Option<RunInfo>> {
        let row =
            sqlx::query("SELECT * FROM runs ORDER BY started_at_ms DESC, run_id DESC LIMIT 1")
                .fetch_optional(&self.pool)
                .await?;
        row.as_ref().map(run_from_row).transpose()
    }
}

/// What [`KnowledgeStore::open_checked`] found.
enum Opened {
    Missing,
    /// The schema version found, older than this build.
    Outdated(u32),
    Store(KnowledgeStore),
}

fn outdated(found: u32) -> KnowledgeError {
    KnowledgeError::Invalid(format!(
        "the knowledge store has schema {found}, older than this build ({}); run `ax learned-memory consolidate` to upgrade it",
        schema::current()
    ))
}

fn new_run_id(prefix: &str, now: i64) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.subsec_nanos())
        .unwrap_or(0);
    let seed = format!("{now}:{nanos}:{}", std::process::id());
    let hex = blake3::hash(seed.as_bytes()).to_hex();
    format!("{prefix}_{}", &hex.as_str()[..24])
}

/// One write transaction. Commit with [`Batch::commit`]; dropping it rolls
/// everything back.
pub struct Batch {
    tx: Transaction<'static, Sqlite>,
    project: String,
    limits: StoreLimits,
    run_id: Option<String>,
}

impl Batch {
    /// Commit every change of this batch at once.
    pub async fn commit(self) -> Result<()> {
        self.tx.commit().await?;
        Ok(())
    }

    /// Discard every change of this batch.
    pub async fn rollback(self) -> Result<()> {
        self.tx.rollback().await?;
        Ok(())
    }

    /// A record by id, as this transaction sees it. No access check.
    pub async fn record_unchecked(
        &mut self,
        knowledge_id: &str,
    ) -> Result<Option<KnowledgeRecord>> {
        load_record(&mut self.tx, knowledge_id).await
    }

    /// Insert or update a record and merge `lineage` into its lineage, in
    /// this transaction.
    ///
    /// - `record.source_ids` and `source_revisions` are ignored: they are
    ///   rebuilt from the merged lineage, which must not be empty and whose
    ///   entries must all name this record.
    /// - `created_at` of an existing record is kept.
    /// - Store invariants are applied (module docs), then the content hash
    ///   is computed. When it equals the stored one nothing is written
    ///   (`Unchanged`), which makes a repeated run idempotent.
    /// - A new record over `max_records` is refused with `quota`.
    /// - Appends a `created` or `updated` event.
    pub async fn upsert(
        &mut self,
        record: &KnowledgeRecord,
        lineage: &[LineageEntry],
    ) -> Result<UpsertOutcome> {
        if record.project_id != self.project || record.access.project != self.project {
            return Err(KnowledgeError::Invalid(
                "record belongs to another project".into(),
            ));
        }
        if !record
            .knowledge_id
            .starts_with(crate::canonical::KNOWLEDGE_ID_PREFIX)
        {
            return Err(KnowledgeError::Invalid(
                "knowledge id must start with knw_".into(),
            ));
        }
        if record.status.keeps_statement() && record.statement.is_none() {
            return Err(KnowledgeError::Invalid(format!(
                "a {} record needs a statement",
                record.status
            )));
        }
        for entry in lineage {
            if entry.knowledge_id != record.knowledge_id || entry.source_revision.is_empty() {
                return Err(KnowledgeError::Invalid(
                    "lineage entry does not belong to this record".into(),
                ));
            }
        }
        let existing = load_record(&mut self.tx, &record.knowledge_id).await?;
        let mut merged: BTreeMap<SourceRef, LineageEntry> = BTreeMap::new();
        for entry in load_lineage(&mut self.tx, &record.knowledge_id).await? {
            merged.insert(entry.source.clone(), entry);
        }
        for entry in lineage {
            let same = merged
                .get(&entry.source)
                .is_some_and(|old| old.source_revision == entry.source_revision);
            if !same {
                merged.insert(entry.source.clone(), entry.clone());
            }
        }
        if merged.is_empty() {
            return Err(KnowledgeError::Invalid(
                "a knowledge record needs at least one lineage source".into(),
            ));
        }
        let mut next = record.clone();
        next.source_ids = merged.keys().map(SourceRef::qualified).collect();
        next.source_revisions = merged
            .values()
            .map(|entry| entry.source_revision.clone())
            .collect();
        if let Some(existing) = &existing {
            next.created_at_ms = existing.created_at_ms;
        }
        // An open conflict is only ended by `resolve_conflict`, never by an
        // upsert that forgets it.
        if matches!(
            next.status,
            KnowledgeStatus::Active | KnowledgeStatus::Stale
        ) {
            let open: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM conflicts
                 WHERE state = 'open' AND (knowledge_a = ?1 OR knowledge_b = ?1)",
            )
            .bind(&record.knowledge_id)
            .fetch_one(&mut *self.tx)
            .await?;
            if open > 0 {
                next.status = KnowledgeStatus::Conflicted;
            }
        }
        let next = finalise(next);
        if existing
            .as_ref()
            .is_some_and(|existing| existing.content_hash == next.content_hash)
        {
            return Ok(UpsertOutcome::Unchanged);
        }
        let revives = existing
            .as_ref()
            .is_some_and(|existing| existing.status == KnowledgeStatus::Invalidated)
            && next.status != KnowledgeStatus::Invalidated;
        if existing.is_none() || revives {
            // Invalidated records do not count: they wait for the retention
            // purge and never block new knowledge.
            let count: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM records WHERE status != 'invalidated'")
                    .fetch_one(&mut *self.tx)
                    .await?;
            if u64::try_from(count).unwrap_or(0) >= self.limits.max_records {
                return Err(KnowledgeError::Quota(format!(
                    "knowledge store holds {count} records; the limit is {}",
                    self.limits.max_records
                )));
            }
        }
        let at = crate::model::now_ms();
        save_record(&mut self.tx, &next, at).await?;
        for entry in merged.values() {
            sqlx::query(
                "INSERT INTO lineage (knowledge_id, source_kind, source_id, source_revision, observed_at_ms)
                 VALUES (?, ?, ?, ?, ?)
                 ON CONFLICT(knowledge_id, source_kind, source_id) DO UPDATE SET
                    source_revision = excluded.source_revision,
                    observed_at_ms = excluded.observed_at_ms",
            )
            .bind(&entry.knowledge_id)
            .bind(entry.source.kind.as_str())
            .bind(&entry.source.id)
            .bind(&entry.source_revision)
            .bind(entry.observed_at_ms)
            .execute(&mut *self.tx)
            .await?;
        }
        let (outcome, kind) = match existing {
            None => (UpsertOutcome::Inserted, KnowledgeEventKind::Created),
            Some(_) => (UpsertOutcome::Updated, KnowledgeEventKind::Updated),
        };
        self.append_event(&next.knowledge_id, kind, None, at)
            .await?;
        Ok(outcome)
    }

    /// Drop one source from a record's lineage. Returns whether it was
    /// there. The record keeps its remaining sources; when none remain the
    /// engine invalidates it. Appends an `updated` event.
    pub async fn remove_lineage(&mut self, knowledge_id: &str, source: &SourceRef) -> Result<bool> {
        let removed = sqlx::query(
            "DELETE FROM lineage WHERE knowledge_id = ? AND source_kind = ? AND source_id = ?",
        )
        .bind(knowledge_id)
        .bind(source.kind.as_str())
        .bind(&source.id)
        .execute(&mut *self.tx)
        .await?
        .rows_affected()
            > 0;
        if removed {
            let record = self.require(knowledge_id).await?;
            let at = crate::model::now_ms();
            self.rewrite(record, at).await?;
            let detail = format!("lineage removed: {}", source.qualified());
            self.append_event(
                knowledge_id,
                KnowledgeEventKind::Updated,
                Some(detail.as_str()),
                at,
            )
            .await?;
        }
        Ok(removed)
    }

    /// Invalidate a record: drop its statement, keep id, reason and time,
    /// end its validity at `at_ms`. `false` when it already was.
    pub async fn mark_invalidated(
        &mut self,
        knowledge_id: &str,
        reason: InvalidationReason,
        at_ms: i64,
    ) -> Result<bool> {
        let mut record = self.require(knowledge_id).await?;
        if record.status == KnowledgeStatus::Invalidated {
            return Ok(false);
        }
        record.status = KnowledgeStatus::Invalidated;
        record.status_reason = Some(reason.as_str().to_string());
        record.statement = None;
        if record.valid_until_ms.is_none() {
            record.valid_until_ms = Some(at_ms);
        }
        self.rewrite(record, at_ms).await?;
        self.append_event(
            knowledge_id,
            KnowledgeEventKind::Invalidated,
            Some(reason.as_str()),
            at_ms,
        )
        .await?;
        Ok(true)
    }

    /// Quarantine a record: drop its statement, keep id, sources and
    /// reason. `false` when it already was.
    pub async fn quarantine(
        &mut self,
        knowledge_id: &str,
        reason: QuarantineReason,
        at_ms: i64,
    ) -> Result<bool> {
        let mut record = self.require(knowledge_id).await?;
        if record.status == KnowledgeStatus::Quarantined {
            return Ok(false);
        }
        record.status = KnowledgeStatus::Quarantined;
        record.status_reason = Some(reason.as_str().to_string());
        record.statement = None;
        self.rewrite(record, at_ms).await?;
        self.append_event(
            knowledge_id,
            KnowledgeEventKind::Quarantined,
            Some(reason.as_str()),
            at_ms,
        )
        .await?;
        Ok(true)
    }

    /// Mark an active record stale (an anchor is stale or orphaned), or
    /// clear that. Only `active` ↔ `stale` moves; returns whether it moved.
    pub async fn set_stale(&mut self, knowledge_id: &str, stale: bool, at_ms: i64) -> Result<bool> {
        let mut record = self.require(knowledge_id).await?;
        let (from, to, kind) = if stale {
            (
                KnowledgeStatus::Active,
                KnowledgeStatus::Stale,
                KnowledgeEventKind::MarkedStale,
            )
        } else {
            (
                KnowledgeStatus::Stale,
                KnowledgeStatus::Active,
                KnowledgeEventKind::StaleCleared,
            )
        };
        if record.status != from {
            return Ok(false);
        }
        record.status = to;
        self.rewrite(record, at_ms).await?;
        self.append_event(knowledge_id, kind, None, at_ms).await?;
        Ok(true)
    }

    /// Record that `new_id` supersedes `old_id`: the old record's validity
    /// ends at `at_ms` (unless it already ended) and the new one lists the
    /// old id. Returns whether anything changed.
    pub async fn set_superseded(&mut self, old_id: &str, new_id: &str, at_ms: i64) -> Result<bool> {
        if old_id == new_id {
            return Err(KnowledgeError::Invalid(
                "a record cannot supersede itself".into(),
            ));
        }
        let mut old = self.require(old_id).await?;
        let mut new = self.require(new_id).await?;
        let mut changed = false;
        if old.valid_until_ms.is_none() {
            old.valid_until_ms = Some(at_ms);
            self.rewrite(old, at_ms).await?;
            changed = true;
        }
        if !new.supersedes.iter().any(|id| id == old_id) {
            new.supersedes.push(old_id.to_string());
            self.rewrite(new, at_ms).await?;
            changed = true;
        }
        if changed {
            let detail = format!("superseded by {new_id}");
            self.append_event(
                old_id,
                KnowledgeEventKind::Superseded,
                Some(detail.as_str()),
                at_ms,
            )
            .await?;
        }
        Ok(changed)
    }

    /// Open a conflict between two records (never merged). Both sides that
    /// are active or stale become `conflicted` and lose training
    /// eligibility. Opening an open conflict again changes nothing; a
    /// resolved one is reopened.
    pub async fn open_conflict(
        &mut self,
        a: &str,
        b: &str,
        reason: &str,
        at_ms: i64,
    ) -> Result<Conflict> {
        if a == b {
            return Err(KnowledgeError::Invalid(
                "a record cannot conflict with itself".into(),
            ));
        }
        let (low, high) = if a < b { (a, b) } else { (b, a) };
        let id = conflict_id(low, high);
        let first = self.require(low).await?;
        let second = self.require(high).await?;
        let existing = self.conflict(&id).await?;
        if existing
            .as_ref()
            .is_some_and(|conflict| conflict.state == ConflictState::Open)
        {
            return self.require_conflict(&id).await;
        }
        sqlx::query(
            "INSERT INTO conflicts (conflict_id, knowledge_a, knowledge_b, reason, state, created_at_ms)
             VALUES (?, ?, ?, ?, 'open', ?)
             ON CONFLICT(conflict_id) DO UPDATE SET
                state = 'open', reason = excluded.reason,
                resolved_at_ms = NULL, resolution = NULL",
        )
        .bind(&id)
        .bind(low)
        .bind(high)
        .bind(reason)
        .bind(at_ms)
        .execute(&mut *self.tx)
        .await?;
        for mut record in [first, second] {
            let side = record.knowledge_id.clone();
            if matches!(
                record.status,
                KnowledgeStatus::Active | KnowledgeStatus::Stale
            ) {
                record.status = KnowledgeStatus::Conflicted;
                self.rewrite(record, at_ms).await?;
            }
            self.append_event(
                &side,
                KnowledgeEventKind::Conflicted,
                Some(id.as_str()),
                at_ms,
            )
            .await?;
        }
        self.require_conflict(&id).await
    }

    /// Resolve a conflict. A side left with no open conflict goes back from
    /// `conflicted` to `active`; the engine recomputes its eligibility on
    /// the next run.
    pub async fn resolve_conflict(
        &mut self,
        conflict_id: &str,
        resolution: &str,
        at_ms: i64,
    ) -> Result<Conflict> {
        let conflict = self.require_conflict(conflict_id).await?;
        if conflict.state == ConflictState::Resolved {
            return Ok(conflict);
        }
        sqlx::query(
            "UPDATE conflicts SET state = 'resolved', resolved_at_ms = ?, resolution = ?
             WHERE conflict_id = ?",
        )
        .bind(at_ms)
        .bind(resolution)
        .bind(conflict_id)
        .execute(&mut *self.tx)
        .await?;
        for side in [&conflict.knowledge_a, &conflict.knowledge_b] {
            let open: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM conflicts
                 WHERE state = 'open' AND (knowledge_a = ?1 OR knowledge_b = ?1)",
            )
            .bind(side)
            .fetch_one(&mut *self.tx)
            .await?;
            if let Some(mut record) = load_record(&mut self.tx, side).await? {
                if open == 0 && record.status == KnowledgeStatus::Conflicted {
                    record.status = KnowledgeStatus::Active;
                    self.rewrite(record, at_ms).await?;
                }
            }
            self.append_event(
                side,
                KnowledgeEventKind::ConflictResolved,
                Some(conflict_id),
                at_ms,
            )
            .await?;
        }
        self.require_conflict(conflict_id).await
    }

    /// Link two records as near-duplicates (never merged). Returns whether
    /// the link is new.
    pub async fn link_near_duplicate(
        &mut self,
        a: &str,
        b: &str,
        similarity: f64,
        at_ms: i64,
    ) -> Result<bool> {
        if a == b || !(0.0..=1.0).contains(&similarity) {
            return Err(KnowledgeError::Invalid(
                "near-duplicates need two records and a similarity in 0..=1".into(),
            ));
        }
        let (low, high) = if a < b { (a, b) } else { (b, a) };
        self.require(low).await?;
        self.require(high).await?;
        let inserted = sqlx::query(
            "INSERT OR IGNORE INTO near_duplicates (knowledge_a, knowledge_b, similarity, created_at_ms)
             VALUES (?, ?, ?, ?)",
        )
        .bind(low)
        .bind(high)
        .bind(similarity)
        .bind(at_ms)
        .execute(&mut *self.tx)
        .await?
        .rows_affected()
            > 0;
        if inserted {
            for (side, other) in [(low, high), (high, low)] {
                self.append_event(
                    side,
                    KnowledgeEventKind::NearDuplicateLinked,
                    Some(other),
                    at_ms,
                )
                .await?;
            }
        }
        Ok(inserted)
    }

    /// Append an event. `detail` must never hold statement text.
    pub async fn append_event(
        &mut self,
        knowledge_id: &str,
        kind: KnowledgeEventKind,
        detail: Option<&str>,
        at_ms: i64,
    ) -> Result<i64> {
        let done = sqlx::query(
            "INSERT INTO events (knowledge_id, kind, detail, run_id, at_ms) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(knowledge_id)
        .bind(kind.as_str())
        .bind(detail)
        .bind(self.run_id.as_deref())
        .bind(at_ms)
        .execute(&mut *self.tx)
        .await?;
        Ok(done.last_insert_rowid())
    }

    /// Store the cursor of a source kind in this transaction.
    pub async fn set_cursor(
        &mut self,
        kind: SourceKind,
        cursor: &Cursor,
        at_ms: i64,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO cursors (source_kind, cursor_json, updated_at_ms) VALUES (?, ?, ?)
             ON CONFLICT(source_kind) DO UPDATE SET
                cursor_json = excluded.cursor_json, updated_at_ms = excluded.updated_at_ms",
        )
        .bind(kind.as_str())
        .bind(serde_json::to_string(cursor)?)
        .bind(at_ms)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// Forget the cursor of a source kind (the next run reads from the
    /// start).
    pub async fn clear_cursor(&mut self, kind: SourceKind) -> Result<()> {
        sqlx::query("DELETE FROM cursors WHERE source_kind = ?")
            .bind(kind.as_str())
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    /// Record that the engine handled source `id` of `kind` at `revision`
    /// (whether or not it made a record).
    pub async fn mark_seen(
        &mut self,
        kind: SourceKind,
        id: &str,
        revision: &str,
        at_ms: i64,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO source_seen (source_kind, source_id, source_revision, seen_at_ms)
             VALUES (?, ?, ?, ?)
             ON CONFLICT(source_kind, source_id) DO UPDATE SET
                source_revision = excluded.source_revision, seen_at_ms = excluded.seen_at_ms",
        )
        .bind(kind.as_str())
        .bind(id)
        .bind(revision)
        .bind(at_ms)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// Forget a source that is no longer listed: its seen revision and its
    /// supersession links.
    pub async fn forget_source(&mut self, kind: SourceKind, id: &str) -> Result<()> {
        sqlx::query("DELETE FROM source_seen WHERE source_kind = ? AND source_id = ?")
            .bind(kind.as_str())
            .bind(id)
            .execute(&mut *self.tx)
            .await?;
        self.set_supersession_links(kind, id, &[]).await
    }

    /// Replace the supersession links of source `from_id` (of `kind`) with
    /// `to_ids` (ids of the same kind).
    pub async fn set_supersession_links(
        &mut self,
        kind: SourceKind,
        from_id: &str,
        to_ids: &[String],
    ) -> Result<()> {
        sqlx::query("DELETE FROM supersession_links WHERE source_kind = ? AND from_id = ?")
            .bind(kind.as_str())
            .bind(from_id)
            .execute(&mut *self.tx)
            .await?;
        for to_id in to_ids.iter().filter(|to_id| to_id.as_str() != from_id) {
            sqlx::query(
                "INSERT OR IGNORE INTO supersession_links (source_kind, from_id, to_id)
                 VALUES (?, ?, ?)",
            )
            .bind(kind.as_str())
            .bind(from_id)
            .bind(to_id)
            .execute(&mut *self.tx)
            .await?;
        }
        Ok(())
    }

    /// Every `(old, new)` pair of records where a source of `new` lists a
    /// source of `old` in its supersession links, `old` is not invalidated,
    /// and `new` is verified and active (not stale, invalidated, quarantined
    /// or conflicted). The one exception is a `new` whose only open
    /// conflicts are with `old` itself: the link is the decision that settles
    /// that dispute. An unverified or otherwise disputed record never ends
    /// another record's validity (T3). In `(old, new)` order.
    pub async fn supersession_pairs(&mut self) -> Result<Vec<(String, String)>> {
        let rows = sqlx::query(
            "SELECT DISTINCT old_l.knowledge_id AS old_id, new_l.knowledge_id AS new_id
               FROM supersession_links s
               JOIN lineage new_l
                 ON new_l.source_kind = s.source_kind AND new_l.source_id = s.from_id
               JOIN lineage old_l
                 ON old_l.source_kind = s.source_kind AND old_l.source_id = s.to_id
               JOIN records new_r ON new_r.knowledge_id = new_l.knowledge_id
               JOIN records old_r ON old_r.knowledge_id = old_l.knowledge_id
              WHERE new_r.verification_status = 'verified'
                AND (new_r.status = 'active'
                     OR (new_r.status = 'conflicted'
                         AND NOT EXISTS (
                             SELECT 1 FROM conflicts c
                              WHERE c.state = 'open'
                                AND (c.knowledge_a = new_r.knowledge_id
                                     OR c.knowledge_b = new_r.knowledge_id)
                                AND c.knowledge_a != old_r.knowledge_id
                                AND c.knowledge_b != old_r.knowledge_id)))
                AND old_r.status != 'invalidated'
                AND old_l.knowledge_id != new_l.knowledge_id
              ORDER BY old_id, new_id",
        )
        .fetch_all(&mut *self.tx)
        .await?;
        rows.iter()
            .map(|row| -> Result<(String, String)> {
                Ok((row.try_get("old_id")?, row.try_get("new_id")?))
            })
            .collect()
    }

    /// Ids of the records that are superseded (`valid_until` set, not
    /// invalidated), in id order.
    pub async fn superseded_ids(&mut self) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar(
            "SELECT knowledge_id FROM records
             WHERE valid_until_ms IS NOT NULL AND status != 'invalidated'
             ORDER BY knowledge_id",
        )
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Ids of the records that list superseded records (not invalidated),
    /// in id order.
    pub async fn superseding_ids(&mut self) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar(
            "SELECT knowledge_id FROM records
             WHERE supersedes != '[]' AND status != 'invalidated'
             ORDER BY knowledge_id",
        )
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Reopen the validity of a superseded record whose superseding source
    /// went. Its training eligibility stays off until the engine recomputes
    /// it from its sources. Returns whether anything changed.
    pub async fn clear_superseded(&mut self, knowledge_id: &str, at_ms: i64) -> Result<bool> {
        let mut record = self.require(knowledge_id).await?;
        if record.valid_until_ms.is_none() || record.status == KnowledgeStatus::Invalidated {
            return Ok(false);
        }
        record.valid_until_ms = None;
        self.rewrite(record, at_ms).await?;
        self.append_event(
            knowledge_id,
            KnowledgeEventKind::SupersessionCleared,
            None,
            at_ms,
        )
        .await?;
        Ok(true)
    }

    /// Replace the `supersedes` list of a record. Returns whether it
    /// changed.
    pub async fn set_supersedes(
        &mut self,
        knowledge_id: &str,
        supersedes: Vec<String>,
        at_ms: i64,
    ) -> Result<bool> {
        let mut record = self.require(knowledge_id).await?;
        let mut wanted = supersedes;
        wanted.sort();
        wanted.dedup();
        let mut held = record.supersedes.clone();
        held.sort();
        held.dedup();
        if held == wanted {
            return Ok(false);
        }
        record.supersedes = wanted;
        self.rewrite(record, at_ms).await?;
        self.append_event(
            knowledge_id,
            KnowledgeEventKind::Updated,
            Some("supersedes changed"),
            at_ms,
        )
        .await?;
        Ok(true)
    }

    /// The open conflicts, as this transaction sees them.
    pub async fn open_conflicts(&mut self) -> Result<Vec<Conflict>> {
        let rows = sqlx::query("SELECT * FROM conflicts WHERE state = 'open' ORDER BY conflict_id")
            .fetch_all(&mut *self.tx)
            .await?;
        rows.iter().map(conflict_from_row).collect()
    }

    /// Save the run's checkpoint in this transaction, so it commits together
    /// with the batch's records. A no-op for a dry run.
    pub async fn checkpoint(
        &mut self,
        run: &RunHandle,
        checkpoint: &Checkpoint,
        at_ms: i64,
    ) -> Result<()> {
        if run.dry_run {
            return Ok(());
        }
        let done = sqlx::query(
            "UPDATE runs SET checkpoint_json = ?, checkpoint_at_ms = ?
             WHERE run_id = ? AND state = 'running'",
        )
        .bind(serde_json::to_string(checkpoint)?)
        .bind(at_ms)
        .bind(&run.run_id)
        .execute(&mut *self.tx)
        .await?;
        if done.rows_affected() == 0 {
            return Err(KnowledgeError::NotFound(format!(
                "no running run {}",
                run.run_id
            )));
        }
        Ok(())
    }

    async fn require(&mut self, knowledge_id: &str) -> Result<KnowledgeRecord> {
        load_record(&mut self.tx, knowledge_id)
            .await?
            .ok_or_else(|| KnowledgeError::NotFound(format!("no knowledge record {knowledge_id}")))
    }

    async fn conflict(&mut self, conflict_id: &str) -> Result<Option<Conflict>> {
        let row = sqlx::query("SELECT * FROM conflicts WHERE conflict_id = ?")
            .bind(conflict_id)
            .fetch_optional(&mut *self.tx)
            .await?;
        row.as_ref().map(conflict_from_row).transpose()
    }

    async fn require_conflict(&mut self, conflict_id: &str) -> Result<Conflict> {
        self.conflict(conflict_id)
            .await?
            .ok_or_else(|| KnowledgeError::NotFound(format!("no conflict {conflict_id}")))
    }

    /// Re-save a changed record: lineage re-read, invariants applied, hash
    /// recomputed.
    async fn rewrite(&mut self, mut record: KnowledgeRecord, at_ms: i64) -> Result<()> {
        let lineage = load_lineage(&mut self.tx, &record.knowledge_id).await?;
        let mut pairs: Vec<(String, String)> = lineage
            .iter()
            .map(|entry| (entry.source.qualified(), entry.source_revision.clone()))
            .collect();
        pairs.sort();
        record.source_ids = pairs.iter().map(|(id, _)| id.clone()).collect();
        record.source_revisions = pairs.into_iter().map(|(_, revision)| revision).collect();
        let record = finalise(record);
        save_record(&mut self.tx, &record, at_ms).await
    }
}

/// Apply the store invariants, sort the lists and compute the hash.
fn finalise(record: KnowledgeRecord) -> KnowledgeRecord {
    let mut record = canonical_record(&record);
    record.schema_version = KNOWLEDGE_SCHEMA_VERSION;
    if !record.status.keeps_statement() {
        record.statement = None;
    }
    if record.status == KnowledgeStatus::Active || record.status == KnowledgeStatus::Stale {
        record.status_reason = None;
    }
    record.training_eligible = record.training_eligible
        && record.status == KnowledgeStatus::Active
        && record.valid_until_ms.is_none()
        && record.verification_status == VerificationStatus::Verified
        && !record.quality_flags.contains(&QualityFlag::InstructionLike)
        && record.security_classification <= Classification::Internal
        && record.access.owner_only.is_none();
    record.content_hash = content_hash(&record);
    record
}

async fn save_record(
    conn: &mut SqliteConnection,
    record: &KnowledgeRecord,
    at_ms: i64,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO records (
            knowledge_id, project_id, knowledge_type, statement, verification_status,
            training_eligible, security_classification, status, status_reason, quality_flags,
            supersedes, access_project, access_owner, created_at_ms, valid_from_ms,
            valid_until_ms, updated_at_ms, content_hash
         ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(knowledge_id) DO UPDATE SET
            project_id = excluded.project_id,
            knowledge_type = excluded.knowledge_type,
            statement = excluded.statement,
            verification_status = excluded.verification_status,
            training_eligible = excluded.training_eligible,
            security_classification = excluded.security_classification,
            status = excluded.status,
            status_reason = excluded.status_reason,
            quality_flags = excluded.quality_flags,
            supersedes = excluded.supersedes,
            access_project = excluded.access_project,
            access_owner = excluded.access_owner,
            created_at_ms = excluded.created_at_ms,
            valid_from_ms = excluded.valid_from_ms,
            valid_until_ms = excluded.valid_until_ms,
            updated_at_ms = excluded.updated_at_ms,
            content_hash = excluded.content_hash",
    )
    .bind(&record.knowledge_id)
    .bind(&record.project_id)
    .bind(record.knowledge_type.as_str())
    .bind(record.statement.as_deref())
    .bind(record.verification_status.as_str())
    .bind(i64::from(record.training_eligible))
    .bind(record.security_classification.as_str())
    .bind(record.status.as_str())
    .bind(record.status_reason.as_deref())
    .bind(serde_json::to_string(&record.quality_flags)?)
    .bind(serde_json::to_string(&record.supersedes)?)
    .bind(&record.access.project)
    .bind(record.access.owner_only.as_deref())
    .bind(record.created_at_ms)
    .bind(record.valid_from_ms)
    .bind(record.valid_until_ms)
    .bind(at_ms)
    .bind(&record.content_hash)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

fn corrupt(what: &str, value: &str) -> KnowledgeError {
    KnowledgeError::Storage(format!(
        "stored {what} {value:?} is not known to this build"
    ))
}

fn record_from_row(row: &SqliteRow, lineage: &[LineageEntry]) -> Result<KnowledgeRecord> {
    let text = |column: &str| row.try_get::<String, _>(column);
    let knowledge_type = text("knowledge_type")?;
    let verification = text("verification_status")?;
    let classification = text("security_classification")?;
    let status = text("status")?;
    let mut pairs: Vec<(String, String)> = lineage
        .iter()
        .map(|entry| (entry.source.qualified(), entry.source_revision.clone()))
        .collect();
    pairs.sort();
    Ok(KnowledgeRecord {
        schema_version: KNOWLEDGE_SCHEMA_VERSION,
        knowledge_id: text("knowledge_id")?,
        project_id: text("project_id")?,
        knowledge_type: KnowledgeType::parse(&knowledge_type)
            .ok_or_else(|| corrupt("knowledge type", &knowledge_type))?,
        statement: row.try_get("statement")?,
        source_ids: pairs.iter().map(|(id, _)| id.clone()).collect(),
        source_revisions: pairs.into_iter().map(|(_, revision)| revision).collect(),
        verification_status: VerificationStatus::parse(&verification)
            .ok_or_else(|| corrupt("verification status", &verification))?,
        training_eligible: row.try_get::<i64, _>("training_eligible")? != 0,
        security_classification: Classification::parse(&classification)
            .ok_or_else(|| corrupt("classification", &classification))?,
        created_at_ms: row.try_get("created_at_ms")?,
        valid_from_ms: row.try_get("valid_from_ms")?,
        valid_until_ms: row.try_get("valid_until_ms")?,
        supersedes: serde_json::from_str(&text("supersedes")?)?,
        content_hash: text("content_hash")?,
        status: KnowledgeStatus::parse(&status).ok_or_else(|| corrupt("status", &status))?,
        status_reason: row.try_get("status_reason")?,
        quality_flags: serde_json::from_str(&text("quality_flags")?)?,
        access: AccessScope {
            project: text("access_project")?,
            owner_only: row.try_get("access_owner")?,
        },
    })
}

fn lineage_from_row(row: &SqliteRow) -> Result<LineageEntry> {
    let kind: String = row.try_get("source_kind")?;
    Ok(LineageEntry {
        knowledge_id: row.try_get("knowledge_id")?,
        source: SourceRef::new(
            SourceKind::parse(&kind).ok_or_else(|| corrupt("source kind", &kind))?,
            row.try_get::<String, _>("source_id")?,
        ),
        source_revision: row.try_get("source_revision")?,
        observed_at_ms: row.try_get("observed_at_ms")?,
    })
}

fn conflict_from_row(row: &SqliteRow) -> Result<Conflict> {
    let state: String = row.try_get("state")?;
    Ok(Conflict {
        conflict_id: row.try_get("conflict_id")?,
        knowledge_a: row.try_get("knowledge_a")?,
        knowledge_b: row.try_get("knowledge_b")?,
        reason: row.try_get("reason")?,
        state: ConflictState::parse(&state).ok_or_else(|| corrupt("conflict state", &state))?,
        created_at_ms: row.try_get("created_at_ms")?,
        resolved_at_ms: row.try_get("resolved_at_ms")?,
        resolution: row.try_get("resolution")?,
    })
}

fn near_duplicate_from_row(row: &SqliteRow) -> Result<NearDuplicate> {
    Ok(NearDuplicate {
        knowledge_a: row.try_get("knowledge_a")?,
        knowledge_b: row.try_get("knowledge_b")?,
        similarity: row.try_get("similarity")?,
        created_at_ms: row.try_get("created_at_ms")?,
    })
}

fn event_from_row(row: &SqliteRow) -> Result<KnowledgeEvent> {
    let kind: String = row.try_get("kind")?;
    Ok(KnowledgeEvent {
        seq: row.try_get("seq")?,
        knowledge_id: row.try_get("knowledge_id")?,
        kind: KnowledgeEventKind::parse(&kind).ok_or_else(|| corrupt("event kind", &kind))?,
        detail: row.try_get("detail")?,
        run_id: row.try_get("run_id")?,
        at_ms: row.try_get("at_ms")?,
    })
}

fn run_from_row(row: &SqliteRow) -> Result<RunInfo> {
    let state: String = row.try_get("state")?;
    let checkpoint = match row.try_get::<Option<String>, _>("checkpoint_json")? {
        Some(text) => Some(serde_json::from_str(&text)?),
        None => None,
    };
    let summary = match row.try_get::<Option<String>, _>("summary_json")? {
        Some(text) => Some(serde_json::from_str(&text)?),
        None => None,
    };
    Ok(RunInfo {
        run_id: row.try_get("run_id")?,
        state: RunState::parse(&state).ok_or_else(|| corrupt("run state", &state))?,
        dry_run: row.try_get::<i64, _>("dry_run")? != 0,
        checkpoint,
        summary,
        started_at_ms: row.try_get("started_at_ms")?,
        checkpoint_at_ms: row.try_get("checkpoint_at_ms")?,
        finished_at_ms: row.try_get("finished_at_ms")?,
    })
}

async fn load_lineage(
    conn: &mut SqliteConnection,
    knowledge_id: &str,
) -> Result<Vec<LineageEntry>> {
    let rows = sqlx::query(
        "SELECT knowledge_id, source_kind, source_id, source_revision, observed_at_ms
         FROM lineage WHERE knowledge_id = ? ORDER BY source_kind, source_id",
    )
    .bind(knowledge_id)
    .fetch_all(&mut *conn)
    .await?;
    rows.iter().map(lineage_from_row).collect()
}

async fn load_record(
    conn: &mut SqliteConnection,
    knowledge_id: &str,
) -> Result<Option<KnowledgeRecord>> {
    let row = sqlx::query("SELECT * FROM records WHERE knowledge_id = ?")
        .bind(knowledge_id)
        .fetch_optional(&mut *conn)
        .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let lineage = load_lineage(conn, knowledge_id).await?;
    record_from_row(&row, &lineage).map(Some)
}

async fn load_records(
    conn: &mut SqliteConnection,
    filter: &RecordFilter,
) -> Result<Vec<KnowledgeRecord>> {
    let limit = if filter.limit == 0 { 100 } else { filter.limit };
    let rows = sqlx::query(
        "SELECT * FROM records
         WHERE (?1 IS NULL OR status = ?1)
           AND (?2 IS NULL OR knowledge_type = ?2)
           AND (?3 IS NULL OR knowledge_id > ?3)
         ORDER BY knowledge_id LIMIT ?4",
    )
    .bind(filter.status.map(KnowledgeStatus::as_str))
    .bind(filter.knowledge_type.map(KnowledgeType::as_str))
    .bind(filter.after.as_deref())
    .bind(i64::from(limit))
    .fetch_all(&mut *conn)
    .await?;
    let mut records = Vec::with_capacity(rows.len());
    for row in &rows {
        let id: String = row.try_get("knowledge_id")?;
        let lineage = load_lineage(conn, &id).await?;
        records.push(record_from_row(row, &lineage)?);
    }
    Ok(records)
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;

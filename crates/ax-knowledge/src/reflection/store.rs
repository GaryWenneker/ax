//! The reflections store (P07 decision 7, §6.3): one SQLite file per
//! project at `<home>/.ax/learned-memory/<project dir>/reflections/
//! reflections.db`, beside the knowledge store
//! (`crate::store::default_knowledge_dir`) and the finished datasets
//! (`<project dir>/datasets/`, [`default_datasets_dir`]). Not replicated,
//! not under git, not in the project `ax.db`.
//!
//! - Directories are created 0700 and the database file is 0600 on Unix,
//!   created so before SQLite opens it, so its `-wal` and `-shm` files are
//!   0600 too; the build lock file is created 0600 (P14 decision 8).
//! - Every connection runs with `PRAGMA secure_delete = ON`, and
//!   [`ReflectionStore::vacuum`] rewrites the file and truncates the
//!   write-ahead log, so dropped question and answer text does not survive
//!   on disk (P14 decision 8).
//! - Writes go through a [`ReflectionBatch`]: one `BEGIN IMMEDIATE`
//!   transaction that commits all or nothing; dropping it rolls back.
//! - The store keeps its invariants whatever the caller asks: every
//!   reflection passes [`Reflection::check`] and belongs to this project;
//!   an invalidated reflection keeps no text (also a CHECK constraint); a
//!   dataset may only list valid reflections; a revoked dataset has a
//!   reason and a time.
//! - A build holds an exclusive file lock (`ax.lock` in the reflections
//!   directory) for its whole life, so a project has at most one dataset
//!   build at a time across processes. The lock is separate from the
//!   consolidation lock in the knowledge directory. A build row left
//!   `running` by a crashed process is closed as `failed` by the next
//!   build; builds are idempotent, so nothing is resumed.
//!
//! Every read here is unchecked (no caller scope): the surfaces (P07-R04)
//! apply the project grant and owner-only filtering before returning text
//! (T1).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use ax_utils::errors::AxError;
use ax_utils::file_lock::FileLock;
use serde::{Deserialize, Serialize};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions, SqliteRow};
use sqlx::{ConnectOptions, Row, Sqlite, SqliteConnection, SqlitePool, Transaction};

use super::model::{
    AnswerKind, DatasetState, Partition, Reflection, ReflectionCategory,
    ReflectionInvalidationReason, ReflectionStatus, RevocationReason,
};
use super::schema;
use crate::error::{KnowledgeError, Result};
use crate::model::{now_ms, AccessScope, Classification, RunState, VerificationStatus};
use crate::project::ProjectKey;
use crate::store::{
    learned_memory_root, make_private_file, make_private_sidecars, vacuum_pool, with_secure_delete,
    UpsertOutcome, VacuumReport,
};

/// File name of the database inside the reflections directory.
pub const DB_FILE: &str = "reflections.db";
/// Directory of the reflections store under the project directory.
pub const REFLECTIONS_DIR: &str = "reflections";
/// Directory of the finished datasets under the project directory.
pub const DATASETS_DIR: &str = "datasets";
/// The `busy` text: another build holds the project's build lock.
pub const BUILD_BUSY_TEXT: &str =
    "another dataset build of this project is running; try again when it finishes";
/// The `store_state` key of the knowledge events cursor.
pub const EVENTS_CURSOR_KEY: &str = "knowledge_event_seq";

/// `<home>/.ax/learned-memory/<project dir>`.
pub fn default_project_dir(project: &ProjectKey) -> Result<PathBuf> {
    Ok(learned_memory_root()?.join(project.directory_name()))
}

/// `<home>/.ax/learned-memory/<project dir>/reflections`.
pub fn default_reflections_dir(project: &ProjectKey) -> Result<PathBuf> {
    Ok(default_project_dir(project)?.join(REFLECTIONS_DIR))
}

/// `<home>/.ax/learned-memory/<project dir>/datasets`.
pub fn default_datasets_dir(project: &ProjectKey) -> Result<PathBuf> {
    Ok(default_project_dir(project)?.join(DATASETS_DIR))
}

/// Create `path` (and its parents) and make it 0700 on Unix.
#[cfg(unix)]
pub(crate) fn make_private_dir(path: &Path) -> Result<()> {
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

/// Create `path` (and its parents).
#[cfg(not(unix))]
pub(crate) fn make_private_dir(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path)?;
    Ok(())
}

/// Which reflections a listing returns.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReflectionFilter {
    pub status: Option<ReflectionStatus>,
    pub category: Option<ReflectionCategory>,
    /// Only ids greater than this (paging in id order).
    pub after: Option<String>,
    /// At most this many; 0 means 100.
    pub limit: u32,
}

/// One row of `dataset_state`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatasetStateRow {
    pub dataset_version: String,
    pub state: DatasetState,
    pub item_count: u64,
    pub created_at_ms: i64,
    pub revoked_reason: Option<RevocationReason>,
    pub revoked_at_ms: Option<i64>,
}

/// A build in progress. Holds the project's build lock until
/// [`ReflectionStore::finish_build`] or drop.
pub struct BuildHandle {
    pub build_id: String,
    /// A dry run has no `builds` row and must commit nothing.
    pub dry_run: bool,
    pub seed: u64,
    pub started_at_ms: i64,
    /// Builds a crashed process left `running`, now closed as `failed`.
    pub interrupted_builds: Vec<String>,
    lock: FileLock,
}

impl std::fmt::Debug for BuildHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BuildHandle")
            .field("build_id", &self.build_id)
            .field("dry_run", &self.dry_run)
            .field("seed", &self.seed)
            .field("started_at_ms", &self.started_at_ms)
            .field("interrupted_builds", &self.interrupted_builds)
            .field("holds_lock", &self.lock.is_held())
            .finish()
    }
}

impl BuildHandle {
    /// Whether this handle still holds the build lock.
    pub fn holds_lock(&self) -> bool {
        self.lock.is_held()
    }
}

/// One row of the `builds` table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BuildInfo {
    pub build_id: String,
    pub state: RunState,
    pub dry_run: bool,
    pub seed: Option<u64>,
    pub knowledge_event_seq: Option<i64>,
    pub dataset_version: Option<String>,
    pub summary: Option<serde_json::Value>,
    pub started_at_ms: i64,
    pub finished_at_ms: Option<i64>,
}

/// One project's reflections store.
#[derive(Debug, Clone)]
pub struct ReflectionStore {
    pool: SqlitePool,
    dir: PathBuf,
    project: ProjectKey,
}

impl ReflectionStore {
    /// Open (and create) the store of `project` at its default location.
    pub async fn open(project: &ProjectKey) -> Result<Self> {
        let root = learned_memory_root()?;
        if let Some(ax_dir) = root.parent() {
            std::fs::create_dir_all(ax_dir)?;
        }
        let project_dir = root.join(project.directory_name());
        make_private_dir(&root)?;
        make_private_dir(&project_dir)?;
        Self::open_at(&project_dir.join(REFLECTIONS_DIR), project).await
    }

    /// Open (and create) the store in `dir`, migrate it and check that it
    /// belongs to `project`.
    pub async fn open_at(dir: &Path, project: &ProjectKey) -> Result<Self> {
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
        let store = Self {
            pool,
            dir: dir.to_path_buf(),
            project: project.clone(),
        };
        if let Err(error) = store.prepare().await {
            store.close().await;
            return Err(error);
        }
        Ok(store)
    }

    async fn prepare(&self) -> Result<()> {
        schema::migrate(&self.pool).await?;
        self.write_manifest().await
    }

    /// The store in `dir`, if one exists. Creates nothing, but migrates an
    /// existing store.
    pub async fn open_existing_at(dir: &Path, project: &ProjectKey) -> Result<Option<Self>> {
        if !dir.join(DB_FILE).is_file() {
            return Ok(None);
        }
        Self::open_at(dir, project).await.map(Some)
    }

    /// The store in `dir` for reading only, if it exists: a read-only
    /// connection, no migration, no manifest write. `invalid` when the
    /// store belongs to another project or its schema differs from this
    /// build's.
    pub async fn open_read_only_at(dir: &Path, project: &ProjectKey) -> Result<Option<Self>> {
        let path = dir.join(DB_FILE);
        if !path.is_file() {
            return Ok(None);
        }
        let options = with_secure_delete(
            SqliteConnectOptions::new()
                .filename(&path)
                .create_if_missing(false)
                .read_only(true)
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
        };
        match store.check_opened().await {
            Ok(()) => Ok(Some(store)),
            Err(error) => {
                store.close().await;
                Err(error)
            }
        }
    }

    async fn check_opened(&self) -> Result<()> {
        let found = schema::version(&self.pool).await?;
        if found != schema::current() {
            return Err(KnowledgeError::Invalid(format!(
                "the reflections store has schema {found}; this build reads {}; run a dataset build to upgrade it",
                schema::current()
            )));
        }
        let key: Option<String> =
            sqlx::query_scalar("SELECT value FROM manifest WHERE key = 'project_key'")
                .fetch_optional(&self.pool)
                .await?;
        if key.as_deref() != Some(self.project.key.as_str()) {
            return Err(KnowledgeError::Invalid(
                "this reflections store belongs to another project".into(),
            ));
        }
        Ok(())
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
                    "this reflections store belongs to another project".into(),
                ));
            }
        }
        let fixed = [
            ("project_key", self.project.key.clone()),
            ("created_at_ms", now_ms().to_string()),
        ];
        for (key, value) in fixed {
            sqlx::query("INSERT OR IGNORE INTO manifest (key, value) VALUES (?, ?)")
                .bind(key)
                .bind(value)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query(
            "INSERT INTO manifest (key, value) VALUES ('schema_version', ?)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind(schema::current().to_string())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    async fn begin(&self) -> Result<Transaction<'static, Sqlite>> {
        Ok(ax_db::with_busy_retry(|| self.pool.begin_with("BEGIN IMMEDIATE")).await?)
    }

    pub fn project(&self) -> &ProjectKey {
        &self.project
    }

    /// The reflections directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn db_path(&self) -> PathBuf {
        self.dir.join(DB_FILE)
    }

    /// The datasets directory beside the reflections directory.
    pub fn datasets_dir(&self) -> PathBuf {
        match self.dir.parent() {
            Some(parent) => parent.join(DATASETS_DIR),
            None => self.dir.join(DATASETS_DIR),
        }
    }

    /// The pool, for tests and diagnostics. Writes must go through
    /// [`ReflectionBatch`].
    #[doc(hidden)]
    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    /// Close the pool.
    pub async fn close(&self) {
        self.pool.close().await;
    }

    /// The schema version of the open database.
    pub async fn schema_version(&self) -> Result<u32> {
        schema::version(&self.pool).await
    }

    /// Start a write transaction.
    pub async fn batch(&self) -> Result<ReflectionBatch> {
        Ok(ReflectionBatch {
            tx: self.begin().await?,
            project: self.project.key.clone(),
        })
    }

    // ---- reads (unchecked; surfaces filter by caller) ----

    /// A reflection by id.
    pub async fn get(&self, reflection_id: &str) -> Result<Option<Reflection>> {
        let mut conn = self.pool.acquire().await?;
        load_reflection(&mut conn, reflection_id).await
    }

    /// Reflections matching `filter`, in id order.
    pub async fn list(&self, filter: &ReflectionFilter) -> Result<Vec<Reflection>> {
        let limit = if filter.limit == 0 { 100 } else { filter.limit };
        let mut conn = self.pool.acquire().await?;
        let rows = sqlx::query(
            "SELECT * FROM reflections
              WHERE (?1 IS NULL OR status = ?1)
                AND (?2 IS NULL OR category = ?2)
                AND (?3 IS NULL OR reflection_id > ?3)
              ORDER BY reflection_id LIMIT ?4",
        )
        .bind(filter.status.map(ReflectionStatus::as_str))
        .bind(filter.category.map(ReflectionCategory::as_str))
        .bind(filter.after.as_deref())
        .bind(i64::from(limit))
        .fetch_all(&mut *conn)
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            let id: String = row.try_get("reflection_id")?;
            let evidence = load_evidence(&mut conn, &id).await?;
            out.push(reflection_from_row(row, evidence)?);
        }
        Ok(out)
    }

    /// Counts by status and category: `{status: {category: n}}`, with every
    /// status present. No text.
    pub async fn counts(&self) -> Result<BTreeMap<String, BTreeMap<String, u64>>> {
        let rows = sqlx::query(
            "SELECT status, category, COUNT(*) AS n FROM reflections GROUP BY status, category",
        )
        .fetch_all(&self.pool)
        .await?;
        let mut counts: BTreeMap<String, BTreeMap<String, u64>> = ReflectionStatus::ALL
            .iter()
            .map(|status| (status.as_str().to_string(), BTreeMap::new()))
            .collect();
        for row in rows {
            let n = u64::try_from(row.try_get::<i64, _>("n")?).unwrap_or(0);
            counts
                .entry(row.try_get::<String, _>("status")?)
                .or_default()
                .insert(row.try_get::<String, _>("category")?, n);
        }
        Ok(counts)
    }

    /// Ids of the reflections that are not invalidated and cite any of
    /// `knowledge_ids`, sorted and deduplicated.
    pub async fn reflections_citing(&self, knowledge_ids: &[String]) -> Result<Vec<String>> {
        let mut out = std::collections::BTreeSet::new();
        for knowledge_id in knowledge_ids {
            let ids: Vec<String> = sqlx::query_scalar(
                "SELECT e.reflection_id FROM reflection_evidence e
                   JOIN reflections r ON r.reflection_id = e.reflection_id
                  WHERE e.knowledge_id = ? AND r.status != 'invalidated'",
            )
            .bind(knowledge_id)
            .fetch_all(&self.pool)
            .await?;
            out.extend(ids);
        }
        Ok(out.into_iter().collect())
    }

    /// The last knowledge event seq consumed; 0 before the first build.
    pub async fn events_cursor(&self) -> Result<i64> {
        let mut conn = self.pool.acquire().await?;
        read_events_cursor(&mut conn).await
    }

    /// The state of one dataset.
    pub async fn dataset_state(&self, dataset_version: &str) -> Result<Option<DatasetStateRow>> {
        let row = sqlx::query("SELECT * FROM dataset_state WHERE dataset_version = ?")
            .bind(dataset_version)
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(dataset_state_from_row).transpose()
    }

    /// Every dataset, optionally of one state, newest first.
    pub async fn datasets(&self, state: Option<DatasetState>) -> Result<Vec<DatasetStateRow>> {
        let rows = sqlx::query(
            "SELECT * FROM dataset_state WHERE (?1 IS NULL OR state = ?1)
              ORDER BY created_at_ms DESC, dataset_version",
        )
        .bind(state.map(DatasetState::as_str))
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(dataset_state_from_row).collect()
    }

    /// The reflections of one dataset with their partitions, in id order.
    pub async fn dataset_items(&self, dataset_version: &str) -> Result<Vec<(String, Partition)>> {
        let rows = sqlx::query(
            "SELECT reflection_id, partition_name FROM dataset_items
              WHERE dataset_version = ? ORDER BY reflection_id",
        )
        .bind(dataset_version)
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|row| -> Result<(String, Partition)> {
                let name: String = row.try_get("partition_name")?;
                let partition =
                    Partition::parse(&name).ok_or_else(|| corrupt("partition", &name))?;
                Ok((row.try_get("reflection_id")?, partition))
            })
            .collect()
    }

    /// Versions of the `built` datasets that hold any of `reflection_ids`,
    /// sorted and deduplicated.
    pub async fn datasets_containing(&self, reflection_ids: &[String]) -> Result<Vec<String>> {
        let mut conn = self.pool.acquire().await?;
        datasets_containing(&mut conn, reflection_ids).await
    }

    /// Versions of the `built` datasets that list any of `reflection_ids`,
    /// whatever the reflections' status, sorted and deduplicated: the
    /// dataset step of `affected` (P14 decision 4), fed with
    /// [`ReflectionStore::reflections_citing`]. Ids only. One query
    /// whatever the number of ids. A revoked dataset is left out: its
    /// items files are deleted and nothing may train on it, so once a
    /// `sweep` has revoked it the answer is empty.
    pub async fn datasets_holding(&self, reflection_ids: &[String]) -> Result<Vec<String>> {
        if reflection_ids.is_empty() {
            return Ok(Vec::new());
        }
        let ids = serde_json::to_string(reflection_ids)?;
        Ok(sqlx::query_scalar(
            "SELECT DISTINCT i.dataset_version FROM dataset_items i
               JOIN dataset_state s ON s.dataset_version = i.dataset_version
              WHERE s.state = 'built'
                AND i.reflection_id IN (SELECT value FROM json_each(?1))
              ORDER BY i.dataset_version",
        )
        .bind(ids)
        .fetch_all(&self.pool)
        .await?)
    }

    /// The ids of the reflections in `status`. Ids only: one query, no row
    /// or evidence reads (P07-R06-F12).
    pub async fn ids_with_status(&self, status: ReflectionStatus) -> Result<BTreeSet<String>> {
        let mut conn = self.pool.acquire().await?;
        ids_with_status(&mut conn, status).await
    }

    /// The ids of the reflections a `built` dataset lists. One query.
    pub async fn ids_in_built_datasets(&self) -> Result<BTreeSet<String>> {
        let mut conn = self.pool.acquire().await?;
        ids_in_built_datasets(&mut conn).await
    }

    /// Every reflection that is not invalidated, **without** its question
    /// and answer, with its evidence: what reconciliation judges
    /// (`crate::dataset::regenerate`). Two queries in all, so the cost is
    /// linear in the rows and their evidence (P07-R06-F01). Rows come in id
    /// order; a `valid` row here has no text and fails
    /// [`Reflection::check`], so it must never be stored back.
    pub async fn reconciliation_rows(&self) -> Result<Vec<Reflection>> {
        let mut conn = self.pool.acquire().await?;
        let evidence_rows = sqlx::query(
            "SELECT e.reflection_id, e.knowledge_id, e.content_hash
               FROM reflection_evidence e
               JOIN reflections r ON r.reflection_id = e.reflection_id
              WHERE r.status != 'invalidated'
              ORDER BY e.reflection_id, e.knowledge_id",
        )
        .fetch_all(&mut *conn)
        .await?;
        let mut evidence: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
        for row in &evidence_rows {
            evidence
                .entry(row.try_get("reflection_id")?)
                .or_default()
                .push((row.try_get("knowledge_id")?, row.try_get("content_hash")?));
        }
        let rows = sqlx::query(
            "SELECT reflection_id, schema_version, project_id, category, answer_kind,
                    NULL AS question, NULL AS answer, source_revisions, verification_status,
                    dataset_version, generator_revision, seed, group_id, classification,
                    access_project, access_owner, status, status_reason, created_at_ms,
                    content_hash
               FROM reflections WHERE status != 'invalidated' ORDER BY reflection_id",
        )
        .fetch_all(&mut *conn)
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            let id: String = row.try_get("reflection_id")?;
            let cited = evidence.remove(&id).unwrap_or_default();
            out.push(reflection_from_row(row, cited)?);
        }
        Ok(out)
    }

    /// Every item of every `built` dataset as `(dataset_version,
    /// reflection_id, stored status)`, the status `None` when the row is
    /// gone. One query, in dataset and id order.
    pub async fn built_dataset_items(
        &self,
    ) -> Result<Vec<(String, String, Option<ReflectionStatus>)>> {
        let rows = sqlx::query(
            "SELECT i.dataset_version, i.reflection_id, r.status
               FROM dataset_items i
               JOIN dataset_state s ON s.dataset_version = i.dataset_version
               LEFT JOIN reflections r ON r.reflection_id = i.reflection_id
              WHERE s.state = 'built'
              ORDER BY i.dataset_version, i.reflection_id",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(
                |row| -> Result<(String, String, Option<ReflectionStatus>)> {
                    let status: Option<String> = row.try_get("status")?;
                    let status = match status {
                        None => None,
                        Some(text) => Some(
                            ReflectionStatus::parse(&text)
                                .ok_or_else(|| corrupt("status", &text))?,
                        ),
                    };
                    Ok((
                        row.try_get("dataset_version")?,
                        row.try_get("reflection_id")?,
                        status,
                    ))
                },
            )
            .collect()
    }

    // ---- single-operation writes (each its own batch) ----

    /// [`ReflectionBatch::upsert`] in its own transaction.
    pub async fn upsert(&self, reflection: &Reflection) -> Result<UpsertOutcome> {
        let mut batch = self.batch().await?;
        let outcome = batch.upsert(reflection).await?;
        batch.commit().await?;
        Ok(outcome)
    }

    /// [`ReflectionBatch::invalidate`] in its own transaction.
    pub async fn invalidate(
        &self,
        reflection_ids: &[String],
        reason: ReflectionInvalidationReason,
    ) -> Result<u64> {
        let mut batch = self.batch().await?;
        let changed = batch.invalidate(reflection_ids, reason, now_ms()).await?;
        batch.commit().await?;
        Ok(changed)
    }

    /// [`ReflectionBatch::set_events_cursor`] in its own transaction.
    pub async fn set_events_cursor(&self, seq: i64) -> Result<()> {
        let mut batch = self.batch().await?;
        batch.set_events_cursor(seq).await?;
        batch.commit().await
    }

    /// [`ReflectionBatch::record_dataset`] in its own transaction.
    pub async fn record_dataset(
        &self,
        dataset_version: &str,
        items: &[(String, Partition)],
    ) -> Result<()> {
        let mut batch = self.batch().await?;
        batch
            .record_dataset(dataset_version, items, now_ms())
            .await?;
        batch.commit().await
    }

    /// [`ReflectionBatch::revoke_dataset`] in its own transaction.
    pub async fn revoke_dataset(
        &self,
        dataset_version: &str,
        reason: RevocationReason,
    ) -> Result<bool> {
        let mut batch = self.batch().await?;
        let changed = batch
            .revoke_dataset(dataset_version, reason, now_ms())
            .await?;
        batch.commit().await?;
        Ok(changed)
    }

    /// Rewrite the database file so that no dropped question or answer
    /// text survives in it or in its write-ahead log: `VACUUM`, then a
    /// `TRUNCATE` checkpoint (P14 decision 8; the last step of `sweep`,
    /// after the knowledge store's). Run it while holding the knowledge
    /// run lock, never in a dry run. `storage` on a store opened read-only.
    pub async fn vacuum(&self) -> Result<VacuumReport> {
        vacuum_pool(&self.pool).await
    }

    // ---- builds ----

    /// Take the project's build lock and start a build. `busy` when another
    /// build holds the lock. Builds a crashed process left `running` are
    /// closed as `failed` first (builds are idempotent and never resumed).
    /// A dry run writes no row. It takes the lock only when the lock file
    /// already exists (a store a real build has used): a dry run never
    /// creates a file (P07-R06-F17). Without the file no real build has run
    /// or is running past its first step, and a dry run writes nothing, so
    /// it needs no exclusion; its handle then reports
    /// [`BuildHandle::holds_lock`] false.
    pub async fn begin_build(&self, dry_run: bool, seed: u64) -> Result<BuildHandle> {
        let mut lock = FileLock::new(&self.dir);
        if dry_run && !lock.path().is_file() {
            let now = now_ms();
            return Ok(BuildHandle {
                build_id: new_build_id("dry", now),
                dry_run: true,
                seed,
                started_at_ms: now,
                interrupted_builds: Vec::new(),
                lock,
            });
        }
        // Created 0600 here (only a real build reaches this with no file):
        // the lock would create it with the default mode.
        make_private_file(lock.path())?;
        lock.acquire_wait_async(Duration::ZERO)
            .await
            .map_err(|error| {
                if matches!(error, AxError::LockUnavailable(_)) {
                    // The lock path and holder go to the local debug log
                    // only; the caller sees the generic `busy` text.
                    ax_utils::logger::log_debug(&format!("learned memory: {error}"));
                    KnowledgeError::Busy(BUILD_BUSY_TEXT.to_string())
                } else {
                    KnowledgeError::from(error)
                }
            })?;
        let now = now_ms();
        let build_id = new_build_id(if dry_run { "dry" } else { "build" }, now);
        if dry_run {
            return Ok(BuildHandle {
                build_id,
                dry_run: true,
                seed,
                started_at_ms: now,
                interrupted_builds: Vec::new(),
                lock,
            });
        }
        let mut tx = self.begin().await?;
        let interrupted: Vec<String> =
            sqlx::query_scalar("SELECT build_id FROM builds WHERE state = 'running'")
                .fetch_all(&mut *tx)
                .await?;
        sqlx::query(
            "UPDATE builds SET state = 'failed', finished_at_ms = ?,
                    summary_json = COALESCE(summary_json, '{\"reason\":\"interrupted\"}')
              WHERE state = 'running'",
        )
        .bind(now)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO builds (build_id, state, dry_run, seed, holder_pid, started_at_ms)
             VALUES (?, 'running', 0, ?, ?, ?)",
        )
        .bind(&build_id)
        .bind(seed.to_string())
        .bind(i64::from(std::process::id()))
        .bind(now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(BuildHandle {
            build_id,
            dry_run: false,
            seed,
            started_at_ms: now,
            interrupted_builds: interrupted,
            lock,
        })
    }

    /// End a build as `Finished` or `Failed`, recording the last knowledge
    /// event seq it consumed, the dataset it wrote (if any) and a summary
    /// (counts only, no text), and release the build lock.
    pub async fn finish_build(
        &self,
        mut build: BuildHandle,
        state: RunState,
        knowledge_event_seq: Option<i64>,
        dataset_version: Option<&str>,
        summary: &serde_json::Value,
    ) -> Result<()> {
        if state == RunState::Running {
            return Err(KnowledgeError::Invalid(
                "a build finishes as finished or failed".into(),
            ));
        }
        if !build.dry_run {
            let mut tx = self.begin().await?;
            let done = sqlx::query(
                "UPDATE builds SET state = ?, knowledge_event_seq = ?, dataset_version = ?,
                        summary_json = ?, finished_at_ms = ?
                  WHERE build_id = ? AND state = 'running'",
            )
            .bind(state.as_str())
            .bind(knowledge_event_seq)
            .bind(dataset_version)
            .bind(serde_json::to_string(summary)?)
            .bind(now_ms())
            .bind(&build.build_id)
            .execute(&mut *tx)
            .await?;
            if done.rows_affected() == 0 {
                return Err(KnowledgeError::NotFound(format!(
                    "no running build {}",
                    build.build_id
                )));
            }
            tx.commit().await?;
        }
        build.lock.release()?;
        Ok(())
    }

    /// The most recently started build.
    pub async fn last_build(&self) -> Result<Option<BuildInfo>> {
        let row =
            sqlx::query("SELECT * FROM builds ORDER BY started_at_ms DESC, build_id DESC LIMIT 1")
                .fetch_optional(&self.pool)
                .await?;
        row.as_ref().map(build_from_row).transpose()
    }
}

fn new_build_id(prefix: &str, now: i64) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.subsec_nanos())
        .unwrap_or(0);
    let seed = format!("{now}:{nanos}:{}", std::process::id());
    let hex = blake3::hash(seed.as_bytes()).to_hex();
    format!("{prefix}_{}", &hex.as_str()[..24])
}

/// One write transaction. Commit with [`ReflectionBatch::commit`]; dropping
/// it rolls everything back.
pub struct ReflectionBatch {
    tx: Transaction<'static, Sqlite>,
    project: String,
}

impl ReflectionBatch {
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

    /// A reflection by id, inside this transaction.
    pub async fn get(&mut self, reflection_id: &str) -> Result<Option<Reflection>> {
        load_reflection(&mut self.tx, reflection_id).await
    }

    /// Insert or update a reflection, in canonical form with its content
    /// hash recomputed. Refused (`invalid`) when it fails
    /// [`Reflection::check`] after canonicalisation or belongs to another
    /// project. An existing row keeps its first `created_at` and, when the
    /// new record has none, its `dataset_version`.
    pub async fn upsert(&mut self, reflection: &Reflection) -> Result<UpsertOutcome> {
        let mut record = reflection.finalised();
        if record.project_id != self.project {
            return Err(KnowledgeError::Invalid(format!(
                "reflection {} belongs to another project",
                record.reflection_id
            )));
        }
        record.check()?;
        let existing = load_reflection(&mut self.tx, &record.reflection_id).await?;
        let outcome = match &existing {
            None => UpsertOutcome::Inserted,
            Some(old) => {
                record.created_at_ms = old.created_at_ms;
                if record.dataset_version.is_none() {
                    record.dataset_version = old.dataset_version.clone();
                }
                if *old == record {
                    return Ok(UpsertOutcome::Unchanged);
                }
                UpsertOutcome::Updated
            }
        };
        save_reflection(&mut self.tx, &record, now_ms()).await?;
        Ok(outcome)
    }

    /// Invalidate every listed reflection that exists and is not yet
    /// invalidated: question and answer are dropped, the reason and time
    /// recorded. Returns how many changed.
    pub async fn invalidate(
        &mut self,
        reflection_ids: &[String],
        reason: ReflectionInvalidationReason,
        at_ms: i64,
    ) -> Result<u64> {
        let mut changed = 0;
        for id in reflection_ids {
            let Some(mut record) = load_reflection(&mut self.tx, id).await? else {
                continue;
            };
            if record.status == ReflectionStatus::Invalidated {
                continue;
            }
            record.invalidate(reason);
            save_reflection(&mut self.tx, &record, at_ms).await?;
            changed += 1;
        }
        Ok(changed)
    }

    /// The last knowledge event seq consumed.
    pub async fn events_cursor(&mut self) -> Result<i64> {
        read_events_cursor(&mut self.tx).await
    }

    /// Set the knowledge events cursor. Negative values are refused.
    pub async fn set_events_cursor(&mut self, seq: i64) -> Result<()> {
        if seq < 0 {
            return Err(KnowledgeError::Invalid(
                "the events cursor is never negative".into(),
            ));
        }
        sqlx::query(
            "INSERT INTO store_state (key, value, updated_at_ms) VALUES (?, ?, ?)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value,
                                            updated_at_ms = excluded.updated_at_ms",
        )
        .bind(EVENTS_CURSOR_KEY)
        .bind(seq.to_string())
        .bind(now_ms())
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// Record a finished dataset as `built` with its items, and set
    /// `dataset_version` on each of its reflections. Refused (`invalid`)
    /// when the dataset is already recorded, has no items, lists a
    /// reflection twice, or lists one that is missing or not valid.
    pub async fn record_dataset(
        &mut self,
        dataset_version: &str,
        items: &[(String, Partition)],
        at_ms: i64,
    ) -> Result<()> {
        if items.is_empty() {
            return Err(KnowledgeError::Invalid("a dataset needs items".into()));
        }
        let exists: Option<String> = sqlx::query_scalar(
            "SELECT dataset_version FROM dataset_state WHERE dataset_version = ?",
        )
        .bind(dataset_version)
        .fetch_optional(&mut *self.tx)
        .await?;
        if exists.is_some() {
            return Err(KnowledgeError::Invalid(format!(
                "dataset {dataset_version} is already recorded"
            )));
        }
        sqlx::query(
            "INSERT INTO dataset_state (dataset_version, state, item_count, created_at_ms)
             VALUES (?, 'built', ?, ?)",
        )
        .bind(dataset_version)
        .bind(i64::try_from(items.len()).unwrap_or(i64::MAX))
        .bind(at_ms)
        .execute(&mut *self.tx)
        .await?;
        for (reflection_id, partition) in items {
            let status: Option<String> =
                sqlx::query_scalar("SELECT status FROM reflections WHERE reflection_id = ?")
                    .bind(reflection_id)
                    .fetch_optional(&mut *self.tx)
                    .await?;
            if status.as_deref() != Some(ReflectionStatus::Valid.as_str()) {
                return Err(KnowledgeError::Invalid(format!(
                    "reflection {reflection_id} is not a valid stored reflection"
                )));
            }
            let inserted = sqlx::query(
                "INSERT OR IGNORE INTO dataset_items (dataset_version, reflection_id, partition_name)
                 VALUES (?, ?, ?)",
            )
            .bind(dataset_version)
            .bind(reflection_id)
            .bind(partition.as_str())
            .execute(&mut *self.tx)
            .await?;
            if inserted.rows_affected() == 0 {
                return Err(KnowledgeError::Invalid(format!(
                    "reflection {reflection_id} is listed twice"
                )));
            }
            sqlx::query(
                "UPDATE reflections SET dataset_version = ?, updated_at_ms = ?
                  WHERE reflection_id = ?",
            )
            .bind(dataset_version)
            .bind(at_ms)
            .bind(reflection_id)
            .execute(&mut *self.tx)
            .await?;
        }
        Ok(())
    }

    /// Mark a `built` dataset `revoked`. `false` when it was already
    /// revoked; `not_found` when it is not recorded. Deleting its items
    /// files is `crate::dataset::manifest::delete_items`.
    pub async fn revoke_dataset(
        &mut self,
        dataset_version: &str,
        reason: RevocationReason,
        at_ms: i64,
    ) -> Result<bool> {
        let done = sqlx::query(
            "UPDATE dataset_state SET state = 'revoked', revoked_reason = ?, revoked_at_ms = ?
              WHERE dataset_version = ? AND state = 'built'",
        )
        .bind(reason.as_str())
        .bind(at_ms)
        .bind(dataset_version)
        .execute(&mut *self.tx)
        .await?;
        if done.rows_affected() > 0 {
            return Ok(true);
        }
        let exists: Option<String> = sqlx::query_scalar(
            "SELECT dataset_version FROM dataset_state WHERE dataset_version = ?",
        )
        .bind(dataset_version)
        .fetch_optional(&mut *self.tx)
        .await?;
        match exists {
            Some(_) => Ok(false),
            None => Err(KnowledgeError::NotFound(format!(
                "no dataset {dataset_version}"
            ))),
        }
    }

    /// Versions of the `built` datasets that hold any of `reflection_ids`.
    pub async fn datasets_containing(&mut self, reflection_ids: &[String]) -> Result<Vec<String>> {
        datasets_containing(&mut self.tx, reflection_ids).await
    }

    /// [`ReflectionStore::ids_with_status`] inside this transaction.
    pub async fn ids_with_status(&mut self, status: ReflectionStatus) -> Result<BTreeSet<String>> {
        ids_with_status(&mut self.tx, status).await
    }

    /// [`ReflectionStore::ids_in_built_datasets`] inside this transaction.
    pub async fn ids_in_built_datasets(&mut self) -> Result<BTreeSet<String>> {
        ids_in_built_datasets(&mut self.tx).await
    }

    /// Retention of reflection rows (§6.3, P07-R06-F12): delete every
    /// `invalidated` or `rejected` reflection last changed before
    /// `cutoff_ms`, with its evidence, unless a `built` dataset lists it.
    /// Valid rows are never deleted here. Returns how many rows went.
    pub async fn purge_expired(&mut self, cutoff_ms: i64) -> Result<u64> {
        sqlx::query(
            "DELETE FROM reflection_evidence WHERE reflection_id IN (
                 SELECT reflection_id FROM reflections
                  WHERE status IN ('invalidated', 'rejected') AND updated_at_ms < ?1
                    AND reflection_id NOT IN (
                        SELECT i.reflection_id FROM dataset_items i
                          JOIN dataset_state s ON s.dataset_version = i.dataset_version
                         WHERE s.state = 'built'))",
        )
        .bind(cutoff_ms)
        .execute(&mut *self.tx)
        .await?;
        let done = sqlx::query(
            "DELETE FROM reflections
              WHERE status IN ('invalidated', 'rejected') AND updated_at_ms < ?1
                AND reflection_id NOT IN (
                    SELECT i.reflection_id FROM dataset_items i
                      JOIN dataset_state s ON s.dataset_version = i.dataset_version
                     WHERE s.state = 'built')",
        )
        .bind(cutoff_ms)
        .execute(&mut *self.tx)
        .await?;
        Ok(done.rows_affected())
    }
}

async fn ids_with_status(
    conn: &mut SqliteConnection,
    status: ReflectionStatus,
) -> Result<BTreeSet<String>> {
    let ids: Vec<String> =
        sqlx::query_scalar("SELECT reflection_id FROM reflections WHERE status = ?")
            .bind(status.as_str())
            .fetch_all(&mut *conn)
            .await?;
    Ok(ids.into_iter().collect())
}

async fn ids_in_built_datasets(conn: &mut SqliteConnection) -> Result<BTreeSet<String>> {
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT i.reflection_id FROM dataset_items i
           JOIN dataset_state s ON s.dataset_version = i.dataset_version
          WHERE s.state = 'built'",
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(ids.into_iter().collect())
}

fn corrupt(what: &str, value: &str) -> KnowledgeError {
    KnowledgeError::Storage(format!("corrupt stored {what}: {value}"))
}

async fn read_events_cursor(conn: &mut SqliteConnection) -> Result<i64> {
    let value: Option<String> = sqlx::query_scalar("SELECT value FROM store_state WHERE key = ?")
        .bind(EVENTS_CURSOR_KEY)
        .fetch_optional(&mut *conn)
        .await?;
    match value {
        None => Ok(0),
        Some(text) => text.parse().map_err(|_| corrupt("events cursor", &text)),
    }
}

async fn datasets_containing(
    conn: &mut SqliteConnection,
    reflection_ids: &[String],
) -> Result<Vec<String>> {
    let mut out = std::collections::BTreeSet::new();
    for id in reflection_ids {
        let versions: Vec<String> = sqlx::query_scalar(
            "SELECT i.dataset_version FROM dataset_items i
               JOIN dataset_state s ON s.dataset_version = i.dataset_version
              WHERE i.reflection_id = ? AND s.state = 'built'",
        )
        .bind(id)
        .fetch_all(&mut *conn)
        .await?;
        out.extend(versions);
    }
    Ok(out.into_iter().collect())
}

async fn save_reflection(
    conn: &mut SqliteConnection,
    record: &Reflection,
    updated_at_ms: i64,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO reflections (
            reflection_id, schema_version, project_id, category, answer_kind, question, answer,
            source_revisions, verification_status, dataset_version, generator_revision, seed,
            group_id, classification, access_project, access_owner, status, status_reason,
            created_at_ms, updated_at_ms, content_hash)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                 ?18, ?19, ?20, ?21)
         ON CONFLICT(reflection_id) DO UPDATE SET
            schema_version = excluded.schema_version,
            project_id = excluded.project_id,
            category = excluded.category,
            answer_kind = excluded.answer_kind,
            question = excluded.question,
            answer = excluded.answer,
            source_revisions = excluded.source_revisions,
            verification_status = excluded.verification_status,
            dataset_version = excluded.dataset_version,
            generator_revision = excluded.generator_revision,
            seed = excluded.seed,
            group_id = excluded.group_id,
            classification = excluded.classification,
            access_project = excluded.access_project,
            access_owner = excluded.access_owner,
            status = excluded.status,
            status_reason = excluded.status_reason,
            created_at_ms = excluded.created_at_ms,
            updated_at_ms = excluded.updated_at_ms,
            content_hash = excluded.content_hash",
    )
    .bind(&record.reflection_id)
    .bind(i64::from(record.schema_version))
    .bind(&record.project_id)
    .bind(record.category.as_str())
    .bind(record.answer_kind.as_str())
    .bind(record.question.as_deref())
    .bind(record.answer.as_deref())
    .bind(serde_json::to_string(&record.source_revisions)?)
    .bind(record.verification_status.as_str())
    .bind(record.dataset_version.as_deref())
    .bind(&record.generator_revision)
    .bind(record.seed.to_string())
    .bind(record.group_id.as_deref())
    .bind(record.classification.as_str())
    .bind(&record.access.project)
    .bind(record.access.owner_only.as_deref())
    .bind(record.status.as_str())
    .bind(record.status_reason.as_deref())
    .bind(record.created_at_ms)
    .bind(updated_at_ms)
    .bind(&record.content_hash)
    .execute(&mut *conn)
    .await?;
    sqlx::query("DELETE FROM reflection_evidence WHERE reflection_id = ?")
        .bind(&record.reflection_id)
        .execute(&mut *conn)
        .await?;
    for (knowledge_id, hash) in record
        .evidence_ids
        .iter()
        .zip(record.evidence_content_hashes.iter())
    {
        sqlx::query(
            "INSERT INTO reflection_evidence (reflection_id, knowledge_id, content_hash)
             VALUES (?, ?, ?)",
        )
        .bind(&record.reflection_id)
        .bind(knowledge_id)
        .bind(hash)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

async fn load_evidence(
    conn: &mut SqliteConnection,
    reflection_id: &str,
) -> Result<Vec<(String, String)>> {
    let rows = sqlx::query(
        "SELECT knowledge_id, content_hash FROM reflection_evidence
          WHERE reflection_id = ? ORDER BY knowledge_id",
    )
    .bind(reflection_id)
    .fetch_all(&mut *conn)
    .await?;
    rows.iter()
        .map(|row| -> Result<(String, String)> {
            Ok((row.try_get("knowledge_id")?, row.try_get("content_hash")?))
        })
        .collect()
}

async fn load_reflection(
    conn: &mut SqliteConnection,
    reflection_id: &str,
) -> Result<Option<Reflection>> {
    let row = sqlx::query("SELECT * FROM reflections WHERE reflection_id = ?")
        .bind(reflection_id)
        .fetch_optional(&mut *conn)
        .await?;
    match row {
        None => Ok(None),
        Some(row) => {
            let evidence = load_evidence(conn, reflection_id).await?;
            reflection_from_row(&row, evidence).map(Some)
        }
    }
}

fn reflection_from_row(row: &SqliteRow, evidence: Vec<(String, String)>) -> Result<Reflection> {
    let text = |name: &str| -> Result<String> { Ok(row.try_get::<String, _>(name)?) };
    let category = text("category")?;
    let answer_kind = text("answer_kind")?;
    let verification = text("verification_status")?;
    let classification = text("classification")?;
    let status = text("status")?;
    let seed = text("seed")?;
    let source_revisions = text("source_revisions")?;
    let schema_version = u32::try_from(row.try_get::<i64, _>("schema_version")?)
        .map_err(|_| corrupt("schema version", "negative"))?;
    let (evidence_ids, evidence_content_hashes): (Vec<String>, Vec<String>) =
        evidence.into_iter().unzip();
    Ok(Reflection {
        schema_version,
        reflection_id: text("reflection_id")?,
        project_id: text("project_id")?,
        category: ReflectionCategory::parse(&category)
            .ok_or_else(|| corrupt("category", &category))?,
        answer_kind: AnswerKind::parse(&answer_kind)
            .ok_or_else(|| corrupt("answer kind", &answer_kind))?,
        question: row.try_get("question")?,
        answer: row.try_get("answer")?,
        evidence_ids,
        evidence_content_hashes,
        source_revisions: serde_json::from_str(&source_revisions)?,
        verification_status: VerificationStatus::parse(&verification)
            .ok_or_else(|| corrupt("verification status", &verification))?,
        dataset_version: row.try_get("dataset_version")?,
        generator_revision: text("generator_revision")?,
        seed: seed.parse().map_err(|_| corrupt("seed", &seed))?,
        group_id: row.try_get("group_id")?,
        classification: Classification::parse(&classification)
            .ok_or_else(|| corrupt("classification", &classification))?,
        access: AccessScope {
            project: text("access_project")?,
            owner_only: row.try_get("access_owner")?,
        },
        status: ReflectionStatus::parse(&status).ok_or_else(|| corrupt("status", &status))?,
        status_reason: row.try_get("status_reason")?,
        created_at_ms: row.try_get("created_at_ms")?,
        content_hash: text("content_hash")?,
    })
}

fn dataset_state_from_row(row: &SqliteRow) -> Result<DatasetStateRow> {
    let state: String = row.try_get("state")?;
    let reason: Option<String> = row.try_get("revoked_reason")?;
    Ok(DatasetStateRow {
        dataset_version: row.try_get("dataset_version")?,
        state: DatasetState::parse(&state).ok_or_else(|| corrupt("dataset state", &state))?,
        item_count: u64::try_from(row.try_get::<i64, _>("item_count")?).unwrap_or(0),
        created_at_ms: row.try_get("created_at_ms")?,
        revoked_reason: match reason {
            None => None,
            Some(text) => Some(
                RevocationReason::parse(&text).ok_or_else(|| corrupt("revoked reason", &text))?,
            ),
        },
        revoked_at_ms: row.try_get("revoked_at_ms")?,
    })
}

fn build_from_row(row: &SqliteRow) -> Result<BuildInfo> {
    let state: String = row.try_get("state")?;
    let seed: Option<String> = row.try_get("seed")?;
    let summary: Option<String> = row.try_get("summary_json")?;
    Ok(BuildInfo {
        build_id: row.try_get("build_id")?,
        state: RunState::parse(&state).ok_or_else(|| corrupt("build state", &state))?,
        dry_run: row.try_get::<i64, _>("dry_run")? != 0,
        seed: match seed {
            None => None,
            Some(text) => Some(text.parse().map_err(|_| corrupt("seed", &text))?),
        },
        knowledge_event_seq: row.try_get("knowledge_event_seq")?,
        dataset_version: row.try_get("dataset_version")?,
        summary: match summary {
            None => None,
            Some(text) => Some(serde_json::from_str(&text)?),
        },
        started_at_ms: row.try_get("started_at_ms")?,
        finished_at_ms: row.try_get("finished_at_ms")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::KeySource;
    use crate::reflection::model::tests::{sample, KEY};

    fn project() -> ProjectKey {
        ProjectKey::new(KEY, KeySource::Replication, None).expect("key")
    }

    async fn open(dir: &tempfile::TempDir) -> ReflectionStore {
        ReflectionStore::open_at(&dir.path().join(REFLECTIONS_DIR), &project())
            .await
            .expect("open")
    }

    #[tokio::test]
    async fn upsert_round_trips_and_is_idempotent() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = open(&dir).await;
        assert_eq!(
            store.schema_version().await.expect("version"),
            schema::current()
        );
        let reflection = sample("How do they relate?");
        assert_eq!(
            store.upsert(&reflection).await.expect("insert"),
            UpsertOutcome::Inserted
        );
        assert_eq!(
            store.upsert(&reflection).await.expect("again"),
            UpsertOutcome::Unchanged
        );
        let back = store
            .get(&reflection.reflection_id)
            .await
            .expect("get")
            .expect("present");
        assert_eq!(back, reflection);
        assert!(back.check().is_ok());

        let mut edited = reflection.clone();
        edited.group_id = Some("grp_1".into());
        edited.created_at_ms += 10;
        assert_eq!(
            store.upsert(&edited).await.expect("update"),
            UpsertOutcome::Updated
        );
        let back = store
            .get(&reflection.reflection_id)
            .await
            .expect("get")
            .expect("present");
        assert_eq!(back.created_at_ms, reflection.created_at_ms);
        assert_eq!(back.group_id.as_deref(), Some("grp_1"));
    }

    #[tokio::test]
    async fn refuses_foreign_and_broken_records() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = open(&dir).await;
        let mut foreign = sample("q?");
        foreign.project_id = "other".into();
        foreign.access.project = "other".into();
        assert_eq!(
            store.upsert(&foreign).await.expect_err("foreign").code(),
            "invalid"
        );
        let mut invalidated_with_text = sample("q?");
        invalidated_with_text.status = ReflectionStatus::Invalidated;
        assert_eq!(
            store
                .upsert(&invalidated_with_text)
                .await
                .expect_err("text")
                .code(),
            "invalid"
        );
        let other = ProjectKey::new("someone-else", KeySource::Replication, None).expect("key");
        let error = ReflectionStore::open_at(&dir.path().join(REFLECTIONS_DIR), &other)
            .await
            .expect_err("another project");
        assert_eq!(error.code(), "invalid");
        let error = ReflectionStore::open_read_only_at(&dir.path().join(REFLECTIONS_DIR), &other)
            .await
            .expect_err("another project");
        assert_eq!(error.code(), "invalid");
    }

    #[tokio::test]
    async fn invalidation_drops_text_and_lists_by_status_and_category() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = open(&dir).await;
        let one = sample("first?");
        let two = sample("second?");
        store.upsert(&one).await.expect("one");
        store.upsert(&two).await.expect("two");
        assert_eq!(
            store
                .reflections_citing(&["knw_a".to_string()])
                .await
                .expect("citing")
                .len(),
            2
        );
        let changed = store
            .invalidate(
                &[one.reflection_id.clone(), "ref_missing".into()],
                ReflectionInvalidationReason::EvidenceInvalidated,
            )
            .await
            .expect("invalidate");
        assert_eq!(changed, 1);
        assert_eq!(
            store
                .invalidate(
                    std::slice::from_ref(&one.reflection_id),
                    ReflectionInvalidationReason::EvidenceInvalidated
                )
                .await
                .expect("again"),
            0
        );
        let gone = store
            .get(&one.reflection_id)
            .await
            .expect("get")
            .expect("kept");
        assert_eq!(gone.status, ReflectionStatus::Invalidated);
        assert_eq!(gone.question, None);
        assert_eq!(gone.answer, None);
        assert_eq!(gone.evidence_ids, one.evidence_ids);
        // No text is left in the row.
        let row: (Option<String>, Option<String>) =
            sqlx::query_as("SELECT question, answer FROM reflections WHERE reflection_id = ?")
                .bind(&one.reflection_id)
                .fetch_one(store.pool())
                .await
                .expect("row");
        assert_eq!(row, (None, None));

        let valid = store
            .list(&ReflectionFilter {
                status: Some(ReflectionStatus::Valid),
                ..ReflectionFilter::default()
            })
            .await
            .expect("valid");
        assert_eq!(valid.len(), 1);
        assert_eq!(valid[0].reflection_id, two.reflection_id);
        let multi_hop = store
            .list(&ReflectionFilter {
                category: Some(ReflectionCategory::MultiHop),
                ..ReflectionFilter::default()
            })
            .await
            .expect("category");
        assert_eq!(multi_hop.len(), 2);
        assert!(store
            .list(&ReflectionFilter {
                category: Some(ReflectionCategory::Factual),
                ..ReflectionFilter::default()
            })
            .await
            .expect("none")
            .is_empty());
        let counts = store.counts().await.expect("counts");
        assert_eq!(counts["invalidated"]["multi_hop"], 1);
        assert_eq!(counts["valid"]["multi_hop"], 1);
        assert!(counts["rejected"].is_empty());
        assert_eq!(
            store
                .reflections_citing(&["knw_a".to_string()])
                .await
                .expect("citing")
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn events_cursor_and_dataset_state() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = open(&dir).await;
        assert_eq!(store.events_cursor().await.expect("cursor"), 0);
        store.set_events_cursor(42).await.expect("set");
        assert_eq!(store.events_cursor().await.expect("cursor"), 42);
        assert!(store.set_events_cursor(-1).await.is_err());

        let one = sample("first?");
        store.upsert(&one).await.expect("one");
        let items = vec![(one.reflection_id.clone(), Partition::Train)];
        assert_eq!(
            store
                .record_dataset("ds_x", &[("ref_missing".into(), Partition::Test)])
                .await
                .expect_err("missing")
                .code(),
            "invalid"
        );
        assert!(store.dataset_state("ds_x").await.expect("state").is_none());
        store.record_dataset("ds_x", &items).await.expect("record");
        assert_eq!(
            store
                .record_dataset("ds_x", &items)
                .await
                .expect_err("twice")
                .code(),
            "invalid"
        );
        let state = store
            .dataset_state("ds_x")
            .await
            .expect("state")
            .expect("present");
        assert_eq!(state.state, DatasetState::Built);
        assert_eq!(state.item_count, 1);
        assert_eq!(store.dataset_items("ds_x").await.expect("items"), items);
        assert_eq!(
            store
                .get(&one.reflection_id)
                .await
                .expect("get")
                .expect("present")
                .dataset_version
                .as_deref(),
            Some("ds_x")
        );
        assert_eq!(
            store
                .datasets_containing(std::slice::from_ref(&one.reflection_id))
                .await
                .expect("containing"),
            vec!["ds_x".to_string()]
        );
        assert!(store
            .revoke_dataset("ds_x", RevocationReason::ReflectionInvalidated)
            .await
            .expect("revoke"));
        assert!(!store
            .revoke_dataset("ds_x", RevocationReason::ReflectionInvalidated)
            .await
            .expect("again"));
        assert_eq!(
            store
                .revoke_dataset("ds_none", RevocationReason::OwnerRequest)
                .await
                .expect_err("missing")
                .code(),
            "not_found"
        );
        let state = store
            .dataset_state("ds_x")
            .await
            .expect("state")
            .expect("present");
        assert_eq!(state.state, DatasetState::Revoked);
        assert_eq!(
            state.revoked_reason,
            Some(RevocationReason::ReflectionInvalidated)
        );
        assert!(state.revoked_at_ms.is_some());
        assert!(store
            .datasets_containing(std::slice::from_ref(&one.reflection_id))
            .await
            .expect("containing")
            .is_empty());
        assert_eq!(
            store
                .datasets(Some(DatasetState::Revoked))
                .await
                .expect("list")
                .len(),
            1
        );
        // A dataset may not list an invalidated reflection.
        store
            .invalidate(
                std::slice::from_ref(&one.reflection_id),
                ReflectionInvalidationReason::EvidencePurged,
            )
            .await
            .expect("invalidate");
        assert!(store.record_dataset("ds_y", &items).await.is_err());
    }

    #[tokio::test]
    async fn one_build_at_a_time() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = open(&dir).await;
        let build = store.begin_build(false, u64::MAX).await.expect("begin");
        assert!(build.holds_lock());
        assert_eq!(
            store.begin_build(false, 1).await.expect_err("busy").code(),
            "busy"
        );
        assert_eq!(
            store.begin_build(true, 1).await.expect_err("busy").code(),
            "busy"
        );
        store
            .finish_build(
                build,
                RunState::Finished,
                Some(17),
                Some("ds_x"),
                &serde_json::json!({ "items": 1 }),
            )
            .await
            .expect("finish");
        let last = store.last_build().await.expect("last").expect("present");
        assert_eq!(last.state, RunState::Finished);
        assert_eq!(last.seed, Some(u64::MAX));
        assert_eq!(last.knowledge_event_seq, Some(17));
        assert_eq!(last.dataset_version.as_deref(), Some("ds_x"));

        // A build left running by a crashed process is closed as failed.
        sqlx::query(
            "INSERT INTO builds (build_id, state, holder_pid, started_at_ms)
             VALUES ('build_crashed', 'running', 1, 0)",
        )
        .execute(store.pool())
        .await
        .expect("crashed row");
        let build = store.begin_build(false, 2).await.expect("begin");
        assert_eq!(build.interrupted_builds, vec!["build_crashed".to_string()]);
        store
            .finish_build(build, RunState::Failed, None, None, &serde_json::json!({}))
            .await
            .expect("finish");
        let dry = store.begin_build(true, 3).await.expect("dry");
        assert!(dry.dry_run);
        store
            .finish_build(dry, RunState::Finished, None, None, &serde_json::json!({}))
            .await
            .expect("finish dry");
    }

    #[tokio::test]
    async fn read_only_open_needs_an_existing_current_store() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(REFLECTIONS_DIR);
        assert!(ReflectionStore::open_read_only_at(&path, &project())
            .await
            .expect("missing")
            .is_none());
        let store = open(&dir).await;
        store.upsert(&sample("q?")).await.expect("insert");
        store.close().await;
        let read = ReflectionStore::open_read_only_at(&path, &project())
            .await
            .expect("open")
            .expect("present");
        assert_eq!(
            read.list(&ReflectionFilter::default())
                .await
                .expect("list")
                .len(),
            1
        );
        assert_eq!(read.datasets_dir(), dir.path().join(DATASETS_DIR));
    }

    /// A valid reflection citing `knw_c` and `knw_d` only.
    fn citing_c_and_d(question: &str) -> Reflection {
        use crate::reflection::model::tests::evidence;
        use crate::reflection::model::CandidateParts;
        let c = evidence("knw_c", "blake3:cc");
        let d = evidence("knw_d", "blake3:dd");
        let records = [&c, &d];
        Reflection::candidate(CandidateParts {
            project_key: KEY,
            category: ReflectionCategory::MultiHop,
            answer_kind: AnswerKind::Answer,
            question,
            answer: "They are kept apart",
            evidence: &records,
            generator_revision: "templates/v1+blake3:00",
            seed: u64::MAX,
            created_at_ms: 1_700_000_000_000,
        })
    }

    fn sorted(mut ids: Vec<String>) -> Vec<String> {
        ids.sort();
        ids
    }

    #[tokio::test]
    async fn reflections_citing_and_datasets_holding_follow_lineage() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = open(&dir).await;
        let one = sample("first?");
        let two = sample("second?");
        let three = citing_c_and_d("third?");
        for reflection in [&one, &two, &three] {
            assert!(reflection.check().is_ok());
            store.upsert(reflection).await.expect("upsert");
        }
        let a = vec!["knw_a".to_string()];
        let c = vec!["knw_c".to_string()];

        // Records to reflections: ids only, sorted, deduplicated.
        let citing_a = store.reflections_citing(&a).await.expect("citing a");
        assert_eq!(
            citing_a,
            sorted(vec![one.reflection_id.clone(), two.reflection_id.clone()])
        );
        assert_eq!(
            store.reflections_citing(&c).await.expect("citing c"),
            vec![three.reflection_id.clone()]
        );
        assert_eq!(
            store
                .reflections_citing(&[
                    "knw_a".to_string(),
                    "knw_b".to_string(),
                    "knw_c".to_string()
                ])
                .await
                .expect("citing all"),
            sorted(vec![
                one.reflection_id.clone(),
                two.reflection_id.clone(),
                three.reflection_id.clone()
            ])
        );
        assert!(store
            .reflections_citing(&["knw_none".to_string()])
            .await
            .expect("citing none")
            .is_empty());

        // Reflections to built datasets.
        store
            .record_dataset(
                "ds_1",
                &[
                    (one.reflection_id.clone(), Partition::Train),
                    (three.reflection_id.clone(), Partition::Test),
                ],
            )
            .await
            .expect("ds_1");
        store
            .record_dataset("ds_2", &[(two.reflection_id.clone(), Partition::Train)])
            .await
            .expect("ds_2");
        assert_eq!(
            store.datasets_holding(&citing_a).await.expect("holding a"),
            vec!["ds_1".to_string(), "ds_2".to_string()]
        );
        assert_eq!(
            store
                .datasets_holding(&store.reflections_citing(&c).await.expect("citing c"))
                .await
                .expect("holding c"),
            vec!["ds_1".to_string()]
        );
        assert!(store
            .datasets_holding(&[])
            .await
            .expect("no ids")
            .is_empty());
        assert!(store
            .datasets_holding(&["ref_missing".to_string()])
            .await
            .expect("unknown id")
            .is_empty());
        // The same versions as the engine's reader.
        assert_eq!(
            store.datasets_holding(&citing_a).await.expect("holding"),
            store
                .datasets_containing(&citing_a)
                .await
                .expect("containing")
        );

        // An invalidated reflection no longer cites, but the built dataset
        // listing it still holds it until it is revoked.
        store
            .invalidate(
                std::slice::from_ref(&one.reflection_id),
                ReflectionInvalidationReason::EvidenceInvalidated,
            )
            .await
            .expect("invalidate");
        assert_eq!(
            store.reflections_citing(&a).await.expect("citing a"),
            vec![two.reflection_id.clone()]
        );
        assert_eq!(
            store
                .datasets_holding(std::slice::from_ref(&one.reflection_id))
                .await
                .expect("holding one"),
            vec!["ds_1".to_string()]
        );
        assert!(store
            .revoke_dataset("ds_1", RevocationReason::ReflectionInvalidated)
            .await
            .expect("revoke"));
        assert!(store
            .datasets_holding(&[one.reflection_id.clone(), three.reflection_id.clone()])
            .await
            .expect("after revoke")
            .is_empty());
        assert_eq!(
            store.datasets_holding(&citing_a).await.expect("holding a"),
            vec!["ds_2".to_string()]
        );
    }

    #[tokio::test]
    async fn vacuum_drops_invalidated_text_from_the_file() {
        const MARKER: &str = "P14-R03 reflection marker 51ac0e question?";
        let dir = tempfile::tempdir().expect("tempdir");
        let store = open(&dir).await;
        let reflection = sample(MARKER);
        store.upsert(&reflection).await.expect("upsert");
        let db = store.db_path();
        let mut wal = db.as_os_str().to_os_string();
        wal.push("-wal");
        let wal = PathBuf::from(wal);
        let holds = |path: &Path| {
            std::fs::read(path)
                .map(|bytes| {
                    bytes
                        .windows(MARKER.len())
                        .any(|window| window == MARKER.as_bytes())
                })
                .unwrap_or(false)
        };
        assert!(holds(&db) || holds(&wal), "the question was written");

        store
            .invalidate(
                std::slice::from_ref(&reflection.reflection_id),
                ReflectionInvalidationReason::EvidencePurged,
            )
            .await
            .expect("invalidate");
        let report = store.vacuum().await.expect("vacuum");
        assert!(report.wal_truncated, "{report:?}");
        assert!(!holds(&db), "database file");
        assert!(!holds(&wal), "write-ahead log");
        // The row stays, without text.
        let kept = store
            .get(&reflection.reflection_id)
            .await
            .expect("get")
            .expect("kept");
        assert_eq!(kept.question, None);
        store.close().await;
        assert!(!holds(&db), "after close");
    }
}

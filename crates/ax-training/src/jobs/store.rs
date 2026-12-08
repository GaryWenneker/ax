//! The job store (plan decision 5): one SQLite file per project at
//! `<home>/.ax/learned-memory/<project dir>/jobs/jobs.db`, beside the
//! knowledge and reflections stores and the datasets
//! (`ax_knowledge::reflection::store::default_project_dir`). Not
//! replicated, not under git, not in the project `ax.db`.
//!
//! - Directories are created 0700 and the database file is 0600 on Unix.
//!   The file is created 0600 before SQLite opens it, so SQLite gives its
//!   `-wal` and `-shm` files the same mode; an existing file and its
//!   `-wal`/`-shm` are set to 0600 on open (P14-R05, as the knowledge
//!   stores in P14-R03). The run and machine lock files (`ax.lock`) are
//!   created 0600 too.
//! - **`secure_delete`** (P14-R05, finding F06): every writing connection
//!   sets `PRAGMA secure_delete = ON`, so SQLite overwrites the content of
//!   deleted rows with zeros instead of leaving it in free pages. It does
//!   not scrub copies already in the WAL or in backups.
//! - Every write is one `BEGIN IMMEDIATE` transaction that changes the job
//!   row and appends to `job_events` together; the events table is
//!   append-only (triggers).
//! - [`JobStore::transition`] enforces [`crate::jobs::model::transition`]
//!   and the row invariants (a failed job has a reason, a succeeded job an
//!   adapter id, a pid only while active). A job only becomes `running`
//!   when no other job of the store is active (`busy` otherwise; a partial
//!   unique index backs this up).
//! - **One running job per project.** The runner holds [`RunLock`]
//!   (`ax.lock` in the jobs directory, `ax_utils::file_lock::FileLock`) for
//!   a job's whole life, so two processes never run jobs of one project at
//!   once. The lock is separate from the consolidation and dataset build
//!   locks.
//! - **One running job per machine** (`maxParallelJobs = 1`, P08-R06-F02).
//!   The runner also holds [`MachineLock`] (`<learned-memory>/.training/
//!   ax.lock`, the same file lock) for the job's life, so a second
//!   project's job is refused `busy` while one runs anywhere on the
//!   machine. The machine directory is the store's grandparent when the
//!   store sits at `<learned-memory>/<project>/jobs` (always, outside
//!   tests); for a store elsewhere the lock lives in the store's own
//!   directory.
//! - **Duplicates.** [`JobStore::create`] refuses a job id that is queued,
//!   running, cancelling or succeeded. A failed or cancelled job with the
//!   same id is queued again as a new attempt; its last checkpoint is kept
//!   so the runner can resume.
//! - **Recovery.** [`JobStore::recover_interrupted`] closes active jobs
//!   whose process is gone: `running` becomes `failed (interrupted)`,
//!   `cancelling` becomes `cancelled`. Call it while holding [`RunLock`].
//! - Progress updates the row only (no event per step); checkpoints,
//!   metrics, pids and costs append an event.
//!
//! Error texts carry no local path: the lock error is the generic `busy`
//! text.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use ax_knowledge::model::now_ms;
use ax_knowledge::ProjectKey;
use ax_utils::file_lock::FileLock;
use serde_json::{json, Value};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions, SqliteRow};
use sqlx::{ConnectOptions, Row, Sqlite, SqliteConnection, SqlitePool, Transaction};

use super::model::{
    is_job_id, transition, FailureReason, JobEvent, JobEventKind, JobRecord, JobSpec, JobState,
};
use super::schema;
use crate::error::{Result, TrainingError};
use crate::protocol::{is_contained_relative, Hyperparameters, TrainingMethod};

/// Directory of the job store under the project directory.
pub const JOBS_DIR: &str = "jobs";
/// File name of the database inside the jobs directory.
pub const DB_FILE: &str = "jobs.db";
/// Checkpoints of a job: `jobs/<id>/checkpoints/`.
pub const CHECKPOINTS_DIR: &str = "checkpoints";
/// Output of a job: `jobs/<id>/output/`.
pub const OUTPUT_DIR: &str = "output";
/// Longest stored error text (bytes).
pub const MAX_ERROR_BYTES: usize = 4096;
/// The error text recovery records.
pub const INTERRUPTED_TEXT: &str = "the trainer process is gone (interrupted)";
/// The directory of the machine-wide training lock, under the
/// learned-memory root. A project key never starts with a dot, so no
/// project directory has this name.
pub const MACHINE_LOCK_DIR: &str = ".training";
/// The name of the learned-memory root directory.
pub const LEARNED_MEMORY_DIR_NAME: &str = ax_knowledge::store::LEARNED_MEMORY_DIR;
/// The `busy` text when another project's job holds the machine lock.
pub const MACHINE_BUSY_TEXT: &str =
    "another training job is running on this machine (maxParallelJobs is 1); try again when it ends";

/// `<home>/.ax/learned-memory/<project dir>/jobs`.
pub fn default_jobs_dir(project: &ProjectKey) -> Result<PathBuf> {
    Ok(ax_knowledge::reflection::store::default_project_dir(project)?.join(JOBS_DIR))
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

/// Create `path` 0600 when it does not exist, and set it to 0600 (Unix).
/// Creating it first makes SQLite give the `-wal` and `-shm` files the
/// same mode.
#[cfg(unix)]
fn make_private_file(path: &Path) -> Result<()> {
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

/// Set the `-wal` and `-shm` files of the database at `db_path` to 0600
/// when they exist (Unix): a store created before P14 may have left them
/// with the default mode.
#[cfg(unix)]
fn make_private_sidecars(db_path: &Path) -> Result<()> {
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
fn make_private_sidecars(_db_path: &Path) -> Result<()> {
    Ok(())
}

/// The lock file `FileLock::new(dir)` uses.
const LOCK_FILE: &str = "ax.lock";

#[cfg(not(unix))]
fn make_private_file(_path: &Path) -> Result<()> {
    Ok(())
}

/// The options of a writing connection: the workspace defaults plus
/// `PRAGMA secure_delete = ON` (F06).
fn writer_options(path: &Path) -> SqliteConnectOptions {
    ax_db::connect_options(path, true).pragma("secure_delete", "ON")
}

fn corrupt(column: &str) -> TrainingError {
    TrainingError::Storage(format!("corrupt stored value in jobs.{column}"))
}

fn to_i64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn truncate(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

/// Which jobs a listing returns.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JobFilter {
    pub state: Option<JobState>,
    /// At most this many; 0 means 100.
    pub limit: u32,
}

/// What a transition records besides the state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TransitionDetail {
    /// Required for `failed`.
    pub failure_reason: Option<FailureReason>,
    /// For `failed` and `cancelled`; truncated to [`MAX_ERROR_BYTES`].
    pub error: Option<String>,
    /// Required for `succeeded`.
    pub adapter_id: Option<String>,
}

/// The project's run lock. Held for a job's whole life; released on drop.
pub struct RunLock {
    lock: FileLock,
}

impl std::fmt::Debug for RunLock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunLock")
            .field("held", &self.lock.is_held())
            .finish()
    }
}

impl RunLock {
    /// Whether the lock is still held.
    pub fn is_held(&self) -> bool {
        self.lock.is_held()
    }

    /// Release the lock now.
    pub fn release(mut self) -> Result<()> {
        self.lock.release()?;
        Ok(())
    }
}

/// The machine-wide training lock. Held for a job's whole life, with the
/// project's [`RunLock`]; released on drop.
pub struct MachineLock {
    lock: FileLock,
}

impl std::fmt::Debug for MachineLock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MachineLock")
            .field("held", &self.lock.is_held())
            .finish()
    }
}

impl MachineLock {
    /// Whether the lock is still held.
    pub fn is_held(&self) -> bool {
        self.lock.is_held()
    }
}

/// One project's job store.
#[derive(Debug, Clone)]
pub struct JobStore {
    pool: SqlitePool,
    dir: PathBuf,
    project: ProjectKey,
}

impl JobStore {
    /// Open (and create) the store of `project` at its default location.
    pub async fn open(project: &ProjectKey) -> Result<Self> {
        let root = ax_knowledge::store::learned_memory_root()?;
        if let Some(ax_dir) = root.parent() {
            std::fs::create_dir_all(ax_dir)?;
        }
        let project_dir = root.join(project.directory_name());
        make_private_dir(&root)?;
        make_private_dir(&project_dir)?;
        Self::open_at(&project_dir.join(JOBS_DIR), project).await
    }

    /// Open (and create) the store in `dir`, migrate it and check that it
    /// belongs to `project`.
    pub async fn open_at(dir: &Path, project: &ProjectKey) -> Result<Self> {
        make_private_dir(dir)?;
        let path = dir.join(DB_FILE);
        make_private_file(&path)?;
        make_private_sidecars(&path)?;
        let pool = ax_db::with_busy_retry(|| {
            SqlitePoolOptions::new()
                .max_connections(4)
                .connect_with(writer_options(&path))
        })
        .await?;
        make_private_file(&path)?;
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

    /// The store in `dir` for reading only, if it exists: a read-only
    /// connection, no migration, no manifest write. `invalid` when the
    /// store belongs to another project or its schema differs from this
    /// build's.
    pub async fn open_read_only_at(dir: &Path, project: &ProjectKey) -> Result<Option<Self>> {
        let path = dir.join(DB_FILE);
        if !path.is_file() {
            return Ok(None);
        }
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(false)
            .read_only(true)
            .busy_timeout(ax_db::busy_timeout())
            .disable_statement_logging();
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
            return Err(TrainingError::Invalid(format!(
                "the job store has schema {found}; this build reads {}",
                schema::current()
            )));
        }
        let key: Option<String> =
            sqlx::query_scalar("SELECT value FROM manifest WHERE key = 'project_key'")
                .fetch_optional(&self.pool)
                .await?;
        if key.as_deref() != Some(self.project.key.as_str()) {
            return Err(TrainingError::Invalid(
                "this job store belongs to another project".into(),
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
                return Err(TrainingError::Invalid(
                    "this job store belongs to another project".into(),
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

    /// The jobs directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn db_path(&self) -> PathBuf {
        self.dir.join(DB_FILE)
    }

    /// The pool, for tests and diagnostics. Writes must go through the
    /// store's methods.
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

    /// `jobs/<id>`. `invalid` when `job_id` is not a job id.
    pub fn job_dir(&self, job_id: &str) -> Result<PathBuf> {
        if !is_job_id(job_id) {
            return Err(TrainingError::Invalid("not a job id".into()));
        }
        Ok(self.dir.join(job_id))
    }

    /// `jobs/<id>/checkpoints`.
    pub fn checkpoint_dir(&self, job_id: &str) -> Result<PathBuf> {
        Ok(self.job_dir(job_id)?.join(CHECKPOINTS_DIR))
    }

    /// `jobs/<id>/output`.
    pub fn output_dir(&self, job_id: &str) -> Result<PathBuf> {
        Ok(self.job_dir(job_id)?.join(OUTPUT_DIR))
    }

    /// Take the project's run lock without waiting. `busy` when another
    /// process holds it.
    pub async fn lock_run(&self) -> Result<RunLock> {
        make_private_file(&self.dir.join(LOCK_FILE))?;
        let mut lock = FileLock::new(&self.dir);
        lock.acquire_wait_async(Duration::ZERO).await?;
        Ok(RunLock { lock })
    }

    /// The directory of the machine-wide training lock: `<learned-memory>/
    /// .training` when the store sits at `<learned-memory>/<project>/jobs`,
    /// else `<store dir>/.training` (a store outside the standard layout).
    pub fn machine_lock_dir(&self) -> PathBuf {
        let standard = (self.dir.file_name().and_then(|name| name.to_str()) == Some(JOBS_DIR))
            .then(|| self.dir.parent().and_then(Path::parent))
            .flatten()
            .filter(|root| {
                root.file_name().and_then(|name| name.to_str()) == Some(LEARNED_MEMORY_DIR_NAME)
            });
        match standard {
            Some(root) => root.join(MACHINE_LOCK_DIR),
            None => self.dir.join(MACHINE_LOCK_DIR),
        }
    }

    /// Take the machine-wide training lock without waiting. `busy`
    /// ([`MACHINE_BUSY_TEXT`]) when any runner on this machine holds it.
    pub async fn lock_machine(&self) -> Result<MachineLock> {
        let dir = self.machine_lock_dir();
        make_private_dir(&dir)?;
        make_private_file(&dir.join(LOCK_FILE))?;
        let mut lock = FileLock::new(&dir);
        match lock.acquire_wait_async(Duration::ZERO).await {
            Ok(()) => Ok(MachineLock { lock }),
            Err(ax_utils::errors::AxError::LockUnavailable(_)) => {
                Err(TrainingError::Busy(MACHINE_BUSY_TEXT.to_string()))
            }
            Err(error) => Err(error.into()),
        }
    }

    // ---- writes ----

    /// Create the job of `spec` as `queued`, or queue a failed or cancelled
    /// job with the same id again as a new attempt. Refused (`invalid`)
    /// when the spec is malformed or of another project, or when a job
    /// with the same id is queued, active or succeeded (a duplicate).
    pub async fn create(&self, spec: &JobSpec) -> Result<JobRecord> {
        spec.validate()?;
        if spec.project_key != self.project.key {
            return Err(TrainingError::Invalid(
                "the job belongs to another project".into(),
            ));
        }
        let job_id = spec.job_id();
        let now = now_ms();
        let mut tx = self.begin().await?;
        match load_job(&mut tx, &job_id).await? {
            None => {
                sqlx::query(
                    "INSERT INTO jobs (job_id, project_key, dataset_version, dataset_manifest_hash,
                        base_model_id, base_model_revision, method, hyperparameters, seed, state,
                        attempt, created_at_ms, updated_at_ms)
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 'queued', 1, ?, ?)",
                )
                .bind(&job_id)
                .bind(&spec.project_key)
                .bind(&spec.dataset_version)
                .bind(&spec.dataset_manifest_hash)
                .bind(&spec.base_model_id)
                .bind(&spec.base_model_revision)
                .bind(spec.method.as_str())
                .bind(spec.hyperparameters.canonical_json())
                .bind(spec.seed.to_string())
                .bind(now)
                .bind(now)
                .execute(&mut *tx)
                .await?;
                append_event(
                    &mut tx,
                    &job_id,
                    1,
                    JobEventKind::Created,
                    None,
                    Some(JobState::Queued),
                    json!({
                        "dataset_version": spec.dataset_version,
                        "base_model_id": spec.base_model_id,
                        "method": spec.method.as_str(),
                    }),
                    now,
                )
                .await?;
            }
            Some(existing) => {
                if !matches!(existing.state, JobState::Failed | JobState::Cancelled) {
                    return Err(TrainingError::Invalid(format!(
                        "duplicate job: {job_id} is already {}",
                        existing.state
                    )));
                }
                if existing.dataset_manifest_hash != spec.dataset_manifest_hash
                    || existing.base_model_id != spec.base_model_id
                {
                    return Err(TrainingError::Invalid(format!(
                        "job {job_id} exists with another dataset manifest or base model id"
                    )));
                }
                apply_transition(
                    &mut tx,
                    existing,
                    JobState::Queued,
                    &TransitionDetail::default(),
                    now,
                )
                .await?;
            }
        }
        let record = load_job(&mut tx, &job_id)
            .await?
            .ok_or_else(|| TrainingError::Storage("the job vanished".into()))?;
        tx.commit().await?;
        Ok(record)
    }

    /// Move `job_id` to `to`, recording `detail`, and append the event.
    /// `not_found` for an unknown job; `invalid` for a transition the table
    /// does not allow or missing detail; `busy` when `to` is `running`
    /// while another job is active.
    pub async fn transition(
        &self,
        job_id: &str,
        to: JobState,
        detail: TransitionDetail,
    ) -> Result<JobRecord> {
        let now = now_ms();
        let mut tx = self.begin().await?;
        let record = require_job(&mut tx, job_id).await?;
        apply_transition(&mut tx, record, to, &detail, now).await?;
        let record = require_job(&mut tx, job_id).await?;
        tx.commit().await?;
        Ok(record)
    }

    /// Record the trainer's pid (`Some`) or clear it (`None`). Only while
    /// the job is active.
    pub async fn set_pid(&self, job_id: &str, pid: Option<u32>) -> Result<()> {
        let now = now_ms();
        let mut tx = self.begin().await?;
        let record = require_job(&mut tx, job_id).await?;
        if pid.is_some() && !record.state.is_active() {
            return Err(TrainingError::Invalid(format!(
                "a pid may only be set on an active job, not a {} one",
                record.state
            )));
        }
        sqlx::query("UPDATE jobs SET pid = ?, updated_at_ms = ? WHERE job_id = ?")
            .bind(pid.map(i64::from))
            .bind(now)
            .bind(job_id)
            .execute(&mut *tx)
            .await?;
        append_event(
            &mut tx,
            job_id,
            record.attempt,
            JobEventKind::Pid,
            None,
            None,
            json!({ "pid": pid }),
            now,
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    async fn require_active(
        tx: &mut Transaction<'static, Sqlite>,
        job_id: &str,
    ) -> Result<JobRecord> {
        let record = require_job(tx, job_id).await?;
        if !record.state.is_active() {
            return Err(TrainingError::Invalid(format!(
                "job {job_id} is {}, not active",
                record.state
            )));
        }
        Ok(record)
    }

    /// Record progress (row only, no event). Only while active.
    pub async fn record_progress(&self, job_id: &str, step: u64, total: Option<u64>) -> Result<()> {
        let mut tx = self.begin().await?;
        Self::require_active(&mut tx, job_id).await?;
        sqlx::query(
            "UPDATE jobs SET progress_step = ?, progress_total = ?, updated_at_ms = ? WHERE job_id = ?",
        )
        .bind(to_i64(step))
        .bind(total.map(to_i64))
        .bind(now_ms())
        .bind(job_id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Record a checkpoint the trainer reported, `path` relative to the
    /// job's checkpoint directory (never absolute, never `..`). Only while
    /// active.
    pub async fn record_checkpoint(&self, job_id: &str, step: u64, path: &str) -> Result<()> {
        if !is_contained_relative(path) {
            return Err(TrainingError::Invalid(
                "a checkpoint path must be relative to the checkpoint directory".into(),
            ));
        }
        let now = now_ms();
        let mut tx = self.begin().await?;
        let record = Self::require_active(&mut tx, job_id).await?;
        sqlx::query(
            "UPDATE jobs SET last_checkpoint = ?, last_checkpoint_step = ?, updated_at_ms = ? WHERE job_id = ?",
        )
        .bind(path)
        .bind(to_i64(step))
        .bind(now)
        .bind(job_id)
        .execute(&mut *tx)
        .await?;
        append_event(
            &mut tx,
            job_id,
            record.attempt,
            JobEventKind::Checkpoint,
            None,
            None,
            json!({ "step": step, "path": path }),
            now,
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Record a metric (the row keeps the latest value per name). Only
    /// while active; the value must be finite.
    pub async fn record_metric(
        &self,
        job_id: &str,
        name: &str,
        value: f64,
        step: Option<u64>,
    ) -> Result<()> {
        if name.is_empty() || name.len() > crate::protocol::MAX_NAME_BYTES || !value.is_finite() {
            return Err(TrainingError::Invalid(
                "a metric needs a short name and a finite value".into(),
            ));
        }
        let now = now_ms();
        let mut tx = self.begin().await?;
        let mut record = Self::require_active(&mut tx, job_id).await?;
        record.metrics.insert(name.to_string(), value);
        sqlx::query("UPDATE jobs SET metrics_json = ?, updated_at_ms = ? WHERE job_id = ?")
            .bind(serde_json::to_string(&record.metrics)?)
            .bind(now)
            .bind(job_id)
            .execute(&mut *tx)
            .await?;
        append_event(
            &mut tx,
            job_id,
            record.attempt,
            JobEventKind::Metric,
            None,
            None,
            json!({ "name": name, "value": value, "step": step }),
            now,
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Add CPU and wall seconds to the job's local cost (any state).
    pub async fn record_cost(
        &self,
        job_id: &str,
        cpu_seconds: f64,
        wall_seconds: f64,
    ) -> Result<()> {
        if !(cpu_seconds.is_finite() && cpu_seconds >= 0.0)
            || !(wall_seconds.is_finite() && wall_seconds >= 0.0)
        {
            return Err(TrainingError::Invalid(
                "costs must be finite and not negative".into(),
            ));
        }
        let now = now_ms();
        let mut tx = self.begin().await?;
        let record = require_job(&mut tx, job_id).await?;
        sqlx::query(
            "UPDATE jobs SET cpu_seconds = cpu_seconds + ?, wall_seconds = wall_seconds + ?,
                updated_at_ms = ? WHERE job_id = ?",
        )
        .bind(cpu_seconds)
        .bind(wall_seconds)
        .bind(now)
        .bind(job_id)
        .execute(&mut *tx)
        .await?;
        append_event(
            &mut tx,
            job_id,
            record.attempt,
            JobEventKind::Cost,
            None,
            None,
            json!({ "cpu_seconds": cpu_seconds, "wall_seconds": wall_seconds }),
            now,
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Close every active job whose process is gone (`is_alive` false, or
    /// no pid recorded): `running` becomes `failed` with reason
    /// `interrupted`, `cancelling` becomes `cancelled`. Returns their ids.
    /// Call while holding [`RunLock`], so no live runner of this project is
    /// between starting a job and recording its pid.
    pub async fn recover_interrupted(&self, is_alive: impl Fn(u32) -> bool) -> Result<Vec<String>> {
        let mut recovered = Vec::new();
        for job in self.active_jobs().await? {
            if job.pid.is_some_and(&is_alive) {
                continue;
            }
            let now = now_ms();
            let mut tx = self.begin().await?;
            let current = require_job(&mut tx, &job.job_id).await?;
            // Re-check inside the transaction: the row may have moved on.
            if !current.state.is_active() || current.pid != job.pid {
                continue;
            }
            let (to, detail) = match current.state {
                JobState::Cancelling => (
                    JobState::Cancelled,
                    TransitionDetail {
                        error: Some(INTERRUPTED_TEXT.into()),
                        ..TransitionDetail::default()
                    },
                ),
                _ => (
                    JobState::Failed,
                    TransitionDetail {
                        failure_reason: Some(FailureReason::Interrupted),
                        error: Some(INTERRUPTED_TEXT.into()),
                        adapter_id: None,
                    },
                ),
            };
            let attempt = current.attempt;
            let from = current.state;
            apply_transition(&mut tx, current, to, &detail, now).await?;
            append_event(
                &mut tx,
                &job.job_id,
                attempt,
                JobEventKind::Recovered,
                Some(from),
                Some(to),
                json!({ "pid": job.pid }),
                now,
            )
            .await?;
            tx.commit().await?;
            recovered.push(job.job_id);
        }
        Ok(recovered)
    }

    // ---- reads ----

    /// A job by id.
    pub async fn get(&self, job_id: &str) -> Result<Option<JobRecord>> {
        let mut conn = self.pool.acquire().await?;
        load_job(&mut conn, job_id).await
    }

    /// A job by id; `not_found` when there is none.
    pub async fn require(&self, job_id: &str) -> Result<JobRecord> {
        let mut conn = self.pool.acquire().await?;
        require_job(&mut conn, job_id).await
    }

    /// Jobs matching `filter`, newest first.
    pub async fn list(&self, filter: &JobFilter) -> Result<Vec<JobRecord>> {
        let limit = if filter.limit == 0 { 100 } else { filter.limit };
        let rows = sqlx::query(
            "SELECT * FROM jobs WHERE (?1 IS NULL OR state = ?1)
              ORDER BY created_at_ms DESC, job_id LIMIT ?2",
        )
        .bind(filter.state.map(JobState::as_str))
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(job_from_row).collect()
    }

    /// Jobs matching `filter` whose dataset is one of `dataset_versions`,
    /// newest first. The dataset filter runs before the limit, so a page
    /// is not cut short by jobs the caller may not see (P08-C01-N05).
    pub async fn list_for_datasets(
        &self,
        filter: &JobFilter,
        dataset_versions: &BTreeSet<String>,
    ) -> Result<Vec<JobRecord>> {
        if dataset_versions.is_empty() {
            return Ok(Vec::new());
        }
        let limit = if filter.limit == 0 { 100 } else { filter.limit };
        let rows = sqlx::query(
            "SELECT * FROM jobs WHERE (?1 IS NULL OR state = ?1)
                AND dataset_version IN (SELECT value FROM json_each(?2))
              ORDER BY created_at_ms DESC, job_id LIMIT ?3",
        )
        .bind(filter.state.map(JobState::as_str))
        .bind(serde_json::to_string(dataset_versions)?)
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(job_from_row).collect()
    }

    /// Every `running` or `cancelling` job (at most one in a healthy
    /// store).
    pub async fn active_jobs(&self) -> Result<Vec<JobRecord>> {
        let rows = sqlx::query(
            "SELECT * FROM jobs WHERE state IN ('running', 'cancelling') ORDER BY job_id",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(job_from_row).collect()
    }

    /// Every `failed`, `cancelled` or `succeeded` job, oldest first.
    pub async fn terminal_jobs(&self) -> Result<Vec<JobRecord>> {
        let rows = sqlx::query(
            "SELECT * FROM jobs WHERE state IN ('failed', 'cancelled', 'succeeded')
              ORDER BY created_at_ms, job_id",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(job_from_row).collect()
    }

    /// The events of `job_id`, oldest first.
    pub async fn events(&self, job_id: &str) -> Result<Vec<JobEvent>> {
        let rows = sqlx::query("SELECT * FROM job_events WHERE job_id = ? ORDER BY seq")
            .bind(job_id)
            .fetch_all(&self.pool)
            .await?;
        rows.iter().map(event_from_row).collect()
    }
}

async fn load_job(conn: &mut SqliteConnection, job_id: &str) -> Result<Option<JobRecord>> {
    let row = sqlx::query("SELECT * FROM jobs WHERE job_id = ?")
        .bind(job_id)
        .fetch_optional(&mut *conn)
        .await?;
    row.as_ref().map(job_from_row).transpose()
}

async fn require_job(conn: &mut SqliteConnection, job_id: &str) -> Result<JobRecord> {
    load_job(conn, job_id)
        .await?
        .ok_or_else(|| TrainingError::NotFound(format!("no job {job_id}")))
}

/// Check and apply `record.state → to` with `detail` inside `tx`, and
/// append the transition event.
async fn apply_transition(
    tx: &mut Transaction<'static, Sqlite>,
    mut record: JobRecord,
    to: JobState,
    detail: &TransitionDetail,
    now: i64,
) -> Result<()> {
    let from = record.state;
    transition(from, to)?;
    if to == JobState::Failed && detail.failure_reason.is_none() {
        return Err(TrainingError::Invalid(
            "a failed job needs a failure reason".into(),
        ));
    }
    if to == JobState::Succeeded
        && !detail
            .adapter_id
            .as_deref()
            .is_some_and(crate::package::is_adapter_id)
    {
        return Err(TrainingError::Invalid(
            "a succeeded job needs an adapter id".into(),
        ));
    }
    if to == JobState::Running {
        let other: Option<String> = sqlx::query_scalar(
            "SELECT job_id FROM jobs WHERE state IN ('running', 'cancelling') AND job_id != ? LIMIT 1",
        )
        .bind(&record.job_id)
        .fetch_optional(&mut **tx)
        .await?;
        if other.is_some() {
            return Err(TrainingError::Busy(
                crate::error::TRAINING_BUSY_TEXT.to_string(),
            ));
        }
    }
    let error = detail
        .error
        .as_deref()
        .map(|text| truncate(text, MAX_ERROR_BYTES));
    match to {
        JobState::Queued => {
            record.attempt = record.attempt.saturating_add(1);
            record.pid = None;
            record.started_at_ms = None;
            record.finished_at_ms = None;
            record.progress_step = None;
            record.progress_total = None;
            record.failure_reason = None;
            record.error = None;
            record.adapter_id = None;
        }
        JobState::Running => {
            record.started_at_ms = Some(now);
            record.finished_at_ms = None;
        }
        JobState::Cancelling => {}
        JobState::Cancelled | JobState::Failed | JobState::Succeeded => {
            record.pid = None;
            record.finished_at_ms = Some(now);
            record.failure_reason = if to == JobState::Failed {
                detail.failure_reason
            } else {
                None
            };
            record.error = if to == JobState::Succeeded {
                None
            } else {
                error.clone()
            };
            record.adapter_id = if to == JobState::Succeeded {
                detail.adapter_id.clone()
            } else {
                None
            };
        }
    }
    record.state = to;
    let result = sqlx::query(
        "UPDATE jobs SET state = ?, attempt = ?, pid = ?, updated_at_ms = ?, started_at_ms = ?,
            finished_at_ms = ?, progress_step = ?, progress_total = ?, failure_reason = ?,
            error = ?, adapter_id = ?
         WHERE job_id = ? AND state = ?",
    )
    .bind(to.as_str())
    .bind(i64::from(record.attempt))
    .bind(record.pid.map(i64::from))
    .bind(now)
    .bind(record.started_at_ms)
    .bind(record.finished_at_ms)
    .bind(record.progress_step.map(to_i64))
    .bind(record.progress_total.map(to_i64))
    .bind(record.failure_reason.map(FailureReason::as_str))
    .bind(record.error.as_deref())
    .bind(record.adapter_id.as_deref())
    .bind(&record.job_id)
    .bind(from.as_str())
    .execute(&mut **tx)
    .await?;
    if result.rows_affected() != 1 {
        return Err(TrainingError::Busy(format!(
            "job {} changed while it was being updated; try again",
            record.job_id
        )));
    }
    append_event(
        tx,
        &record.job_id,
        record.attempt,
        JobEventKind::Transition,
        Some(from),
        Some(to),
        json!({
            "failure_reason": record.failure_reason.map(FailureReason::as_str),
            "error": error,
            "adapter_id": record.adapter_id,
        }),
        now,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn append_event(
    conn: &mut SqliteConnection,
    job_id: &str,
    attempt: u32,
    kind: JobEventKind,
    from: Option<JobState>,
    to: Option<JobState>,
    detail: Value,
    at_ms: i64,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO job_events (job_id, attempt, kind, from_state, to_state, detail_json, at_ms)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(job_id)
    .bind(i64::from(attempt))
    .bind(kind.as_str())
    .bind(from.map(JobState::as_str))
    .bind(to.map(JobState::as_str))
    .bind(serde_json::to_string(&detail)?)
    .bind(at_ms)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

fn opt_u64(row: &SqliteRow, column: &str) -> Result<Option<u64>> {
    let value: Option<i64> = row.try_get(column)?;
    value
        .map(|n| u64::try_from(n).map_err(|_| corrupt(column)))
        .transpose()
}

fn job_from_row(row: &SqliteRow) -> Result<JobRecord> {
    let text = |column: &str| -> Result<String> { Ok(row.try_get::<String, _>(column)?) };
    let method = TrainingMethod::parse(&text("method")?).ok_or_else(|| corrupt("method"))?;
    let state = JobState::parse(&text("state")?).ok_or_else(|| corrupt("state"))?;
    let hyperparameters = Hyperparameters::from_json(&text("hyperparameters")?)
        .map_err(|_| corrupt("hyperparameters"))?;
    let seed = text("seed")?.parse::<u64>().map_err(|_| corrupt("seed"))?;
    let attempt =
        u32::try_from(row.try_get::<i64, _>("attempt")?).map_err(|_| corrupt("attempt"))?;
    let pid = row
        .try_get::<Option<i64>, _>("pid")?
        .map(|n| u32::try_from(n).map_err(|_| corrupt("pid")))
        .transpose()?;
    let failure_reason = row
        .try_get::<Option<String>, _>("failure_reason")?
        .map(|text| FailureReason::parse(&text).ok_or_else(|| corrupt("failure_reason")))
        .transpose()?;
    let metrics: BTreeMap<String, f64> =
        serde_json::from_str(&text("metrics_json")?).map_err(|_| corrupt("metrics_json"))?;
    Ok(JobRecord {
        job_id: text("job_id")?,
        project_key: text("project_key")?,
        dataset_version: text("dataset_version")?,
        dataset_manifest_hash: text("dataset_manifest_hash")?,
        base_model_id: text("base_model_id")?,
        base_model_revision: text("base_model_revision")?,
        method,
        hyperparameters,
        seed,
        state,
        attempt,
        pid,
        created_at_ms: row.try_get("created_at_ms")?,
        updated_at_ms: row.try_get("updated_at_ms")?,
        started_at_ms: row.try_get("started_at_ms")?,
        finished_at_ms: row.try_get("finished_at_ms")?,
        last_checkpoint: row.try_get("last_checkpoint")?,
        last_checkpoint_step: opt_u64(row, "last_checkpoint_step")?,
        progress_step: opt_u64(row, "progress_step")?,
        progress_total: opt_u64(row, "progress_total")?,
        metrics,
        failure_reason,
        error: row.try_get("error")?,
        adapter_id: row.try_get("adapter_id")?,
        cpu_seconds: row.try_get("cpu_seconds")?,
        wall_seconds: row.try_get("wall_seconds")?,
    })
}

fn event_from_row(row: &SqliteRow) -> Result<JobEvent> {
    let kind_text: String = row.try_get("kind")?;
    let kind = JobEventKind::parse(&kind_text).ok_or_else(|| corrupt("job_events.kind"))?;
    let state = |column: &str| -> Result<Option<JobState>> {
        row.try_get::<Option<String>, _>(column)?
            .map(|text| JobState::parse(&text).ok_or_else(|| corrupt(column)))
            .transpose()
    };
    let detail_text: String = row.try_get("detail_json")?;
    let attempt = u32::try_from(row.try_get::<i64, _>("attempt")?)
        .map_err(|_| corrupt("job_events.attempt"))?;
    Ok(JobEvent {
        seq: row.try_get("seq")?,
        job_id: row.try_get("job_id")?,
        attempt,
        kind,
        from_state: state("from_state")?,
        to_state: state("to_state")?,
        detail: serde_json::from_str(&detail_text)
            .map_err(|_| corrupt("job_events.detail_json"))?,
        at_ms: row.try_get("at_ms")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::model::tests::spec;
    use ax_knowledge::KeySource;

    fn key(name: &str) -> ProjectKey {
        ProjectKey::new(name, KeySource::Replication, None).expect("key")
    }

    async fn store(dir: &tempfile::TempDir) -> JobStore {
        JobStore::open_at(&dir.path().join("jobs"), &key("proj-1"))
            .await
            .expect("open")
    }

    fn adapter_id() -> String {
        format!("adp_{}", "e".repeat(32))
    }

    /// P14-R05 (F06): every pooled writing connection zeroes deleted
    /// content.
    #[tokio::test]
    async fn jobs_store_uses_secure_delete() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store(&dir).await;
        let mut connections = Vec::new();
        for _ in 0..2 {
            connections.push(store.pool().acquire().await.expect("connection"));
        }
        for connection in &mut connections {
            let on: i64 = sqlx::query_scalar("PRAGMA secure_delete")
                .fetch_one(&mut **connection)
                .await
                .expect("pragma");
            assert_eq!(on, 1);
        }
        drop(connections);
        store.close().await;
    }

    /// P14-R05: `jobs.db`, its `-wal` and `-shm` files and the lock files
    /// are 0600, also when a store from before P14 left them wider.
    #[cfg(unix)]
    #[tokio::test]
    async fn jobs_db_and_its_sidecars_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| {
            std::fs::metadata(path)
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
                .permissions()
                .mode()
                & 0o777
        };
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store(&dir).await;
        store.create(&spec()).await.expect("a write");
        let db = store.db_path();
        let sidecar = |suffix: &str| {
            let mut name = db.as_os_str().to_os_string();
            name.push(suffix);
            PathBuf::from(name)
        };
        assert_eq!(mode(&db), 0o600);
        for suffix in ["-wal", "-shm"] {
            let path = sidecar(suffix);
            if path.exists() {
                assert_eq!(mode(&path), 0o600, "{suffix}");
            }
        }
        let run = store.lock_run().await.expect("run lock");
        assert_eq!(mode(&store.dir().join(LOCK_FILE)), 0o600);
        run.release().expect("release");
        let machine = store.lock_machine().await.expect("machine lock");
        assert_eq!(mode(&store.machine_lock_dir().join(LOCK_FILE)), 0o600);
        drop(machine);
        store.close().await;

        // Wider modes left by an older build are tightened on open.
        for path in [db.clone(), sidecar("-wal"), sidecar("-shm")] {
            if path.exists() {
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644))
                    .expect("widen");
            }
        }
        let again = super::JobStore::open_at(store.dir(), store.project())
            .await
            .expect("reopen");
        assert_eq!(mode(&db), 0o600);
        for suffix in ["-wal", "-shm"] {
            let path = sidecar(suffix);
            if path.exists() {
                assert_eq!(mode(&path), 0o600, "{suffix} after reopen");
            }
        }
        again.close().await;
    }

    #[tokio::test]
    async fn a_job_runs_to_success_with_events() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store(&dir).await;
        let job = store.create(&spec()).await.expect("create");
        assert_eq!(job.state, JobState::Queued);
        assert_eq!(job.attempt, 1);
        assert_eq!(job.job_id, spec().job_id());
        assert_eq!(job.spec(), spec());

        store
            .transition(&job.job_id, JobState::Running, TransitionDetail::default())
            .await
            .expect("run");
        store.set_pid(&job.job_id, Some(4242)).await.expect("pid");
        store
            .record_progress(&job.job_id, 3, Some(10))
            .await
            .expect("progress");
        store
            .record_checkpoint(&job.job_id, 3, "step-3")
            .await
            .expect("checkpoint");
        assert!(store
            .record_checkpoint(&job.job_id, 3, "../x")
            .await
            .is_err());
        store
            .record_metric(&job.job_id, "loss", 0.5, Some(3))
            .await
            .expect("metric");
        assert!(store
            .record_metric(&job.job_id, "loss", f64::NAN, None)
            .await
            .is_err());
        store
            .record_cost(&job.job_id, 1.5, 2.0)
            .await
            .expect("cost");

        // Success needs an adapter id.
        assert_eq!(
            store
                .transition(
                    &job.job_id,
                    JobState::Succeeded,
                    TransitionDetail::default()
                )
                .await
                .expect_err("no adapter")
                .code(),
            "invalid"
        );
        let done = store
            .transition(
                &job.job_id,
                JobState::Succeeded,
                TransitionDetail {
                    adapter_id: Some(adapter_id()),
                    ..TransitionDetail::default()
                },
            )
            .await
            .expect("succeed");
        assert_eq!(done.state, JobState::Succeeded);
        assert_eq!(done.pid, None);
        assert_eq!(done.last_checkpoint.as_deref(), Some("step-3"));
        assert_eq!(done.last_checkpoint_step, Some(3));
        assert_eq!(done.progress_step, Some(3));
        assert_eq!(done.metrics.get("loss"), Some(&0.5));
        assert_eq!(done.cpu_seconds, 1.5);
        assert!(done.finished_at_ms.is_some());

        let kinds: Vec<JobEventKind> = store
            .events(&job.job_id)
            .await
            .expect("events")
            .into_iter()
            .map(|event| event.kind)
            .collect();
        assert_eq!(
            kinds,
            vec![
                JobEventKind::Created,
                JobEventKind::Transition,
                JobEventKind::Pid,
                JobEventKind::Checkpoint,
                JobEventKind::Metric,
                JobEventKind::Cost,
                JobEventKind::Transition,
            ]
        );
        // Final: no further transition, no duplicate.
        assert!(store
            .transition(&job.job_id, JobState::Queued, TransitionDetail::default())
            .await
            .is_err());
        assert_eq!(
            store.create(&spec()).await.expect_err("dup").code(),
            "invalid"
        );
    }

    #[tokio::test]
    async fn duplicates_are_refused_and_failures_requeue() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store(&dir).await;
        let job = store.create(&spec()).await.expect("create");
        assert_eq!(
            store.create(&spec()).await.expect_err("queued dup").code(),
            "invalid"
        );
        store
            .transition(&job.job_id, JobState::Running, TransitionDetail::default())
            .await
            .expect("run");
        store
            .record_checkpoint(&job.job_id, 5, "step-5")
            .await
            .expect("checkpoint");
        assert!(store.create(&spec()).await.is_err());
        // A failure needs a reason.
        assert!(store
            .transition(&job.job_id, JobState::Failed, TransitionDetail::default())
            .await
            .is_err());
        store
            .transition(
                &job.job_id,
                JobState::Failed,
                TransitionDetail {
                    failure_reason: Some(FailureReason::WallTime),
                    error: Some("x".repeat(MAX_ERROR_BYTES + 10)),
                    adapter_id: None,
                },
            )
            .await
            .expect("fail");
        let failed = store.require(&job.job_id).await.expect("get");
        assert_eq!(failed.failure_reason, Some(FailureReason::WallTime));
        assert_eq!(failed.error.as_deref().map(str::len), Some(MAX_ERROR_BYTES));

        let again = store.create(&spec()).await.expect("requeue");
        assert_eq!(again.state, JobState::Queued);
        assert_eq!(again.attempt, 2);
        assert_eq!(again.failure_reason, None);
        assert_eq!(again.last_checkpoint.as_deref(), Some("step-5"));

        // Another project's spec is refused.
        let mut other = spec();
        other.project_key = "proj-2".into();
        assert!(store.create(&other).await.is_err());
    }

    #[tokio::test]
    async fn one_active_job_and_one_lock() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store(&dir).await;
        let first = store.create(&spec()).await.expect("first");
        let mut other = spec();
        other.seed = 7;
        let second = store.create(&other).await.expect("second");
        store
            .transition(
                &first.job_id,
                JobState::Running,
                TransitionDetail::default(),
            )
            .await
            .expect("run");
        assert_eq!(
            store
                .transition(
                    &second.job_id,
                    JobState::Running,
                    TransitionDetail::default()
                )
                .await
                .expect_err("busy")
                .code(),
            "busy"
        );
        assert_eq!(store.active_jobs().await.expect("active").len(), 1);

        // `flock` excludes a second open file in the same process on Unix
        // only (as in `ax_utils::file_lock`'s own tests).
        #[cfg(unix)]
        {
            let lock = store.lock_run().await.expect("lock");
            assert!(lock.is_held());
            let again = JobStore::open_at(store.dir(), &key("proj-1"))
                .await
                .expect("reopen");
            let error = again.lock_run().await.expect_err("held");
            assert_eq!(error.code(), "busy");
            assert!(!error
                .to_string()
                .contains(&dir.path().to_string_lossy().to_string()));
            lock.release().expect("release");
            assert!(again.lock_run().await.is_ok());
        }
    }

    #[tokio::test]
    async fn recovery_closes_jobs_whose_process_is_gone() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store(&dir).await;
        let job = store.create(&spec()).await.expect("create");
        store
            .transition(&job.job_id, JobState::Running, TransitionDetail::default())
            .await
            .expect("run");
        store.set_pid(&job.job_id, Some(100)).await.expect("pid");

        // Alive: untouched.
        let none = store.recover_interrupted(|_| true).await.expect("recover");
        assert!(none.is_empty());
        assert_eq!(
            store.require(&job.job_id).await.expect("get").state,
            JobState::Running
        );

        // Gone: failed (interrupted).
        let recovered = store
            .recover_interrupted(|pid| pid != 100)
            .await
            .expect("recover");
        assert_eq!(recovered, vec![job.job_id.clone()]);
        let failed = store.require(&job.job_id).await.expect("get");
        assert_eq!(failed.state, JobState::Failed);
        assert_eq!(failed.failure_reason, Some(FailureReason::Interrupted));
        assert_eq!(failed.pid, None);
        let events = store.events(&job.job_id).await.expect("events");
        assert_eq!(
            events.last().map(|event| event.kind),
            Some(JobEventKind::Recovered)
        );

        // A cancelling job whose process is gone is cancelled.
        let again = store.create(&spec()).await.expect("requeue");
        store
            .transition(
                &again.job_id,
                JobState::Running,
                TransitionDetail::default(),
            )
            .await
            .expect("run");
        store
            .transition(
                &again.job_id,
                JobState::Cancelling,
                TransitionDetail::default(),
            )
            .await
            .expect("cancelling");
        let recovered = store.recover_interrupted(|_| false).await.expect("recover");
        assert_eq!(recovered.len(), 1);
        assert_eq!(
            store.require(&again.job_id).await.expect("get").state,
            JobState::Cancelled
        );
    }

    #[tokio::test]
    async fn stores_are_bound_to_their_project() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store(&dir).await;
        store.close().await;
        let path = dir.path().join("jobs");
        assert_eq!(
            JobStore::open_at(&path, &key("proj-2"))
                .await
                .expect_err("other")
                .code(),
            "invalid"
        );
        assert!(JobStore::open_read_only_at(&path, &key("proj-1"))
            .await
            .expect("read")
            .is_some());
        assert!(
            JobStore::open_read_only_at(&dir.path().join("none"), &key("proj-1"))
                .await
                .expect("none")
                .is_none()
        );
        assert!(store.job_dir("../x").is_err());
        assert!(store
            .checkpoint_dir(&spec().job_id())
            .expect("dir")
            .ends_with(CHECKPOINTS_DIR));
        assert_eq!(store.get("job_missing").await.ok().flatten(), None);
    }

    /// P08-C01-N05: the dataset filter runs before the limit.
    #[tokio::test]
    async fn listing_filters_datasets_before_the_limit() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store(&dir).await;
        let visible = store.create(&spec()).await.expect("visible");
        let hidden_version = format!("ds_{}", "d".repeat(32));
        for seed in 1..=3 {
            let mut hidden = spec();
            hidden.dataset_version = hidden_version.clone();
            hidden.seed = seed;
            store.create(&hidden).await.expect("hidden");
        }
        let filter = JobFilter {
            state: None,
            limit: 2,
        };
        let versions: BTreeSet<String> = [visible.dataset_version.clone()].into();
        let listed = store
            .list_for_datasets(&filter, &versions)
            .await
            .expect("list");
        let ids: Vec<&str> = listed.iter().map(|job| job.job_id.as_str()).collect();
        assert_eq!(ids, [visible.job_id.as_str()]);
        assert!(store
            .list_for_datasets(&filter, &BTreeSet::new())
            .await
            .expect("empty")
            .is_empty());
        store.close().await;
    }
}

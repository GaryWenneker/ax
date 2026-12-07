//! The registry's tables. Created on first use in whichever pool is given,
//! in numbered steps recorded in `orch_schema_version`.

use crate::error::{Error, Result};
use sqlx::SqlitePool;

const TABLES: [&str; 26] = [
    "orch_agents",
    "orch_agent_revisions",
    "orch_agent_overrides",
    "orch_references",
    "orch_tombstones",
    "orch_vendor_files",
    "orch_runs",
    "orch_run_events",
    "orch_run_logs",
    "orch_schedules",
    "orch_schedule_revisions",
    "orch_flags",
    "orch_audit",
    "orch_workflows",
    "orch_workflow_revisions",
    "orch_workflow_runs",
    "orch_workflow_nodes",
    "orch_events",
    "orch_service_lease",
    "orch_run_tokens",
    "orch_context_manifests",
    "orch_event_outcomes",
    "orch_event_pending",
    "orch_write_marks",
    "orch_event_bursts",
    "orch_budget_ledger",
];

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS orch_agents (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    parent TEXT,
    current_version INTEGER NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 0,
    archived_at INTEGER,
    cloned_from TEXT,
    review_state TEXT NOT NULL DEFAULT 'accepted',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS orch_agent_revisions (
    agent_id TEXT NOT NULL,
    version INTEGER NOT NULL,
    body TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    based_on INTEGER,
    source TEXT NOT NULL,
    actor TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (agent_id, version)
);
CREATE TABLE IF NOT EXISTS orch_agent_overrides (
    agent_id TEXT NOT NULL,
    version INTEGER NOT NULL,
    body TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    actor TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (agent_id, version)
);
CREATE TABLE IF NOT EXISTS orch_references (
    owner_kind TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    ref_kind TEXT NOT NULL,
    ref_id TEXT NOT NULL,
    PRIMARY KEY (owner_kind, owner_id, ref_kind, ref_id)
);
CREATE TABLE IF NOT EXISTS orch_tombstones (
    kind TEXT NOT NULL,
    id TEXT NOT NULL,
    deleted_at INTEGER NOT NULL,
    PRIMARY KEY (kind, id)
);
CREATE TABLE IF NOT EXISTS orch_vendor_files (
    vendor TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    path TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    agent_version INTEGER NOT NULL,
    written_at INTEGER NOT NULL,
    PRIMARY KEY (vendor, agent_id)
);
CREATE TABLE IF NOT EXISTS orch_runs (
    id TEXT PRIMARY KEY,
    agent_id TEXT NOT NULL,
    agent_version INTEGER,
    vendor TEXT,
    model TEXT,
    state TEXT NOT NULL,
    prompt TEXT NOT NULL DEFAULT '',
    trigger_kind TEXT NOT NULL,
    trigger_ref TEXT,
    schedule_id TEXT,
    workflow_run_id TEXT,
    node_id TEXT,
    idempotency_key TEXT UNIQUE,
    correlation_id TEXT,
    accept_unenforced INTEGER NOT NULL DEFAULT 0,
    event_depth INTEGER NOT NULL DEFAULT 0,
    replay_of TEXT,
    replay_mode TEXT,
    attempt INTEGER NOT NULL DEFAULT 1,
    priority INTEGER NOT NULL DEFAULT 0,
    concurrency_limit INTEGER NOT NULL DEFAULT 1000000,
    not_before INTEGER NOT NULL DEFAULT 0,
    lease_owner TEXT,
    lease_expires_at INTEGER,
    fencing INTEGER NOT NULL DEFAULT 0,
    snapshot TEXT,
    snapshot_hash TEXT,
    manifest_id TEXT,
    workdir TEXT,
    exit_code INTEGER,
    error TEXT,
    output TEXT,
    cost_usd REAL,
    reserved_usd REAL,
    cost_kind TEXT NOT NULL DEFAULT 'unknown',
    cost_bound_usd REAL,
    turns INTEGER,
    vendor_session TEXT,
    limits TEXT,
    created_at INTEGER NOT NULL,
    started_at INTEGER,
    ended_at INTEGER
);
CREATE INDEX IF NOT EXISTS orch_runs_state ON orch_runs (state, priority, created_at);
CREATE TABLE IF NOT EXISTS orch_run_events (
    run_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    at INTEGER NOT NULL,
    from_state TEXT,
    to_state TEXT NOT NULL,
    message TEXT NOT NULL,
    PRIMARY KEY (run_id, seq)
);
CREATE TABLE IF NOT EXISTS orch_run_logs (
    run_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    at INTEGER NOT NULL,
    stream TEXT NOT NULL,
    text TEXT NOT NULL,
    PRIMARY KEY (run_id, seq)
);
CREATE TABLE IF NOT EXISTS orch_schedules (
    id TEXT PRIMARY KEY,
    body TEXT NOT NULL,
    version INTEGER NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 0,
    next_run_at INTEGER,
    last_run_at INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    last_fire_at INTEGER,
    last_fire_outcome TEXT,
    last_fire_reason TEXT,
    last_fire_run TEXT
);
CREATE TABLE IF NOT EXISTS orch_schedule_revisions (
    schedule_id TEXT NOT NULL,
    version INTEGER NOT NULL,
    body TEXT NOT NULL,
    actor TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (schedule_id, version)
);
CREATE TABLE IF NOT EXISTS orch_context_manifests (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL,
    hash TEXT NOT NULL,
    body TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS orch_run_tokens (
    run_id TEXT PRIMARY KEY,
    hash TEXT NOT NULL UNIQUE,
    issued_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS orch_flags (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS orch_audit (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at INTEGER NOT NULL,
    actor TEXT NOT NULL,
    action TEXT NOT NULL,
    subject TEXT NOT NULL,
    detail TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS orch_workflows (
    id TEXT PRIMARY KEY,
    body TEXT NOT NULL,
    version INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS orch_workflow_revisions (
    workflow_id TEXT NOT NULL,
    version INTEGER NOT NULL,
    body TEXT NOT NULL,
    actor TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (workflow_id, version)
);
CREATE TABLE IF NOT EXISTS orch_workflow_runs (
    id TEXT PRIMARY KEY,
    workflow_id TEXT NOT NULL,
    workflow_version INTEGER NOT NULL,
    body TEXT NOT NULL,
    state TEXT NOT NULL,
    input TEXT NOT NULL DEFAULT '',
    inputs TEXT NOT NULL DEFAULT '{}',
    schedule_id TEXT,
    trigger_kind TEXT NOT NULL DEFAULT 'manual',
    trigger_ref TEXT,
    idempotency_key TEXT UNIQUE,
    event_depth INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    ended_at INTEGER,
    epoch INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS orch_workflow_runs_schedule
    ON orch_workflow_runs (schedule_id, created_at);
CREATE TABLE IF NOT EXISTS orch_workflow_nodes (
    workflow_run_id TEXT NOT NULL,
    node_id TEXT NOT NULL,
    state TEXT NOT NULL,
    run_id TEXT,
    iteration INTEGER NOT NULL DEFAULT 0,
    ready_at INTEGER,
    message TEXT NOT NULL DEFAULT '',
    output TEXT,
    output_error TEXT,
    attempt INTEGER NOT NULL DEFAULT 1,
    retries_used INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (workflow_run_id, node_id)
);
CREATE TABLE IF NOT EXISTS orch_service_lease (
    key TEXT PRIMARY KEY,
    owner TEXT NOT NULL,
    host TEXT NOT NULL,
    fencing INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    started_at INTEGER NOT NULL,
    heartbeat_at INTEGER NOT NULL,
    health TEXT NOT NULL DEFAULT '{}'
);
CREATE TABLE IF NOT EXISTS orch_events (
    id TEXT PRIMARY KEY,
    envelope_version INTEGER NOT NULL DEFAULT 1,
    type TEXT NOT NULL,
    source TEXT NOT NULL,
    at INTEGER NOT NULL,
    correlation_id TEXT NOT NULL,
    causation_run TEXT,
    origin_agent TEXT,
    depth INTEGER NOT NULL DEFAULT 0,
    dedupe_key TEXT UNIQUE,
    payload TEXT NOT NULL DEFAULT '{}',
    processed_at INTEGER,
    external INTEGER NOT NULL DEFAULT 0,
    claimed_at INTEGER
);
CREATE TABLE IF NOT EXISTS orch_event_outcomes (
    event_id TEXT NOT NULL,
    schedule_id TEXT NOT NULL,
    run_id TEXT,
    outcome TEXT NOT NULL,
    reason TEXT NOT NULL DEFAULT '',
    at INTEGER NOT NULL,
    PRIMARY KEY (event_id, schedule_id)
);
CREATE TABLE IF NOT EXISTS orch_event_pending (
    schedule_id TEXT PRIMARY KEY,
    event_id TEXT NOT NULL,
    first_at INTEGER NOT NULL,
    last_at INTEGER NOT NULL,
    deadline INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS orch_write_marks (
    source TEXT NOT NULL,
    position TEXT NOT NULL,
    run_id TEXT NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (source, position)
);
CREATE TABLE IF NOT EXISTS orch_event_bursts (
    schedule_id TEXT NOT NULL,
    event_id TEXT NOT NULL,
    first_at INTEGER NOT NULL,
    deadline INTEGER NOT NULL,
    fired_at INTEGER NOT NULL,
    PRIMARY KEY (schedule_id, event_id)
);
CREATE TABLE IF NOT EXISTS orch_budget_ledger (
    run_id TEXT NOT NULL,
    attempt INTEGER NOT NULL,
    reserved_usd REAL,
    reported_usd REAL,
    kind TEXT NOT NULL DEFAULT 'reserved',
    at INTEGER NOT NULL,
    PRIMARY KEY (run_id, attempt)
);
CREATE INDEX IF NOT EXISTS orch_budget_ledger_at ON orch_budget_ledger (at);
CREATE INDEX IF NOT EXISTS orch_runs_created ON orch_runs (created_at DESC, id);
CREATE INDEX IF NOT EXISTS orch_runs_agent ON orch_runs (agent_id, created_at DESC, id);
CREATE INDEX IF NOT EXISTS orch_runs_schedule ON orch_runs (schedule_id, created_at DESC, id);
CREATE INDEX IF NOT EXISTS orch_runs_workflow_run ON orch_runs (workflow_run_id, created_at, id);
CREATE INDEX IF NOT EXISTS orch_runs_ended ON orch_runs (ended_at);
CREATE INDEX IF NOT EXISTS orch_events_pending ON orch_events (processed_at, at);
CREATE INDEX IF NOT EXISTS orch_events_at ON orch_events (at);
CREATE INDEX IF NOT EXISTS orch_events_type ON orch_events (type, at);
CREATE INDEX IF NOT EXISTS orch_workflow_runs_workflow ON orch_workflow_runs (workflow_id, created_at);
CREATE INDEX IF NOT EXISTS orch_workflow_runs_created ON orch_workflow_runs (created_at)";

/// The number of schema steps this build knows (SPEC-04 R14).
///
/// - Step 1 creates the tables that are missing.
/// - Step 2 adds the columns an older store lacks, then the indexes.
/// - Step 3 moves runs in the removed state `paused` to `interrupted`, with
///   an event that says why (SPEC-05 X11). Nothing ever set that state.
/// - Step 4 adds the run tokens (SPEC-05 X12).
/// - Step 5 adds the sealed context manifests (SPEC-05 X20).
/// - Step 6 adds a run's `turns` and `vendor_session`, from its normalized
///   output (SPEC-06 V5). Old runs keep them unknown.
/// - Step 7 adds a schedule's last fire attempt (`last_fire_*`) and the
///   per-event outcomes `orch_event_outcomes` (SPEC-09 C7). Old schedules
///   have no last fire until they fire again.
/// - Step 8 adds the debounce of event triggers (`orch_event_pending`, one
///   waiting fire per schedule), whether an event came from outside
///   (`orch_events.external`), and the writes a run made
///   (`orch_write_marks`, SPEC-09 C3, U6, C5). Old events count as ax's own.
/// - Step 9 moves the dedupe keys of outside events stored before outside
///   keys had their own namespace to `external:<key>` (review 09 M3), so a
///   redelivery finds its event and the old key no longer blocks an event of
///   ax. Every outside key stored before this step is the caller's raw key,
///   so each one moves, also one that already starts with `external:` or
///   `EXTERNAL:` (review 09 round 9). An old key whose moved form an event of
///   ax already holds is dropped: that event keeps its key.
/// - Step 10 adds the claim lease of an event (`orch_events.claimed_at`,
///   SPEC-09 U9): a pass that takes an event sets it, and `processed_at` is
///   set only once the event is handled, so an event whose pass died is
///   taken again when the lease ends. Old events have no claim.
/// - Step 11 adds the debounced bursts that fired (`orch_event_bursts`, review
///   09 round 9): an event recorded within a burst that fired without it,
///   because it became visible only after the fire, starts no second run.
///   Bursts that fired before have no record.
/// - Step 12 adds a workflow run's declared input values
///   (`orch_workflow_runs.inputs`, `{}` for old runs) and a node's
///   structured output (`orch_workflow_nodes.output`, the validated object)
///   with why a result did not match its schema (`output_error`, SPEC-10
///   U3). Old nodes have no output.
/// - Step 13 adds a run's narrowed node limits (`orch_runs.limits`: model,
///   timeout, cost limit and executor retries of a workflow node, SPEC-10
///   U2), a node's attempt and the retries it used
///   (`orch_workflow_nodes.attempt`, 1, and `retries_used`, 0, for old
///   nodes, so a stored run keeps its key `workflow:{run}:{node}`), and what
///   started a workflow run (`orch_workflow_runs.schedule_id`,
///   `trigger_kind`, `manual` for old runs, `trigger_ref`, the fire key
///   `idempotency_key` with its unique index, and `event_depth`, SPEC-10
///   U2, U6).
/// - Step 14 adds a workflow run's retry epoch (`orch_workflow_runs.epoch`,
///   0 for old runs, SPEC-10 U6, scenario 8): a person's retry raises it, so
///   a step an advance decided on node states read before the retry changes
///   nothing.
/// - Step 15 adds the index `orch_workflow_runs_schedule` on
///   `(schedule_id, created_at)` (review round 8 F1): a schedule's history
///   reads the workflow runs it started by its id, newest first.
/// - Step 16 adds the budget ledger `orch_budget_ledger` (SPEC-11 U1): one
///   row per attempt of a run, with what it reserved and what the runtime
///   reported, never overwritten by a later attempt; and a run's own cost
///   bound `orch_runs.cost_bound_usd` (its agent's `budget.maxCostUsd` as
///   the run resolved it), which an approval or a retry reserves. Each
///   existing run that was queued gets one row for its current attempt from
///   `reserved_usd`, `cost_usd` and `attempt`, dated at its creation; a run
///   that waits for approval gets none (its approval reserves). An old
///   run's cost bound is its `reserved_usd`.
/// - Step 17 adds the indexes of the hot reads (SPEC-11 U8): runs newest
///   first (`orch_runs_created`), per agent (`orch_runs_agent`), per
///   schedule (`orch_runs_schedule`), per workflow run
///   (`orch_runs_workflow_run`) and by end time for retention
///   (`orch_runs_ended`); events waiting to be handled
///   (`orch_events_pending`), newest first (`orch_events_at`) and per type
///   (`orch_events_type`); workflow runs newest first
///   (`orch_workflow_runs_created`) and per workflow
///   (`orch_workflow_runs_workflow`). No row changes.
pub const SCHEMA_VERSION: i64 = 17;

/// The columns of `orch_runs`, `orch_events`, `orch_schedules` and
/// `orch_workflow_runs` by name,
/// in the order of [`SCHEMA`], for the reads that take every column. A
/// `SELECT *` is not used on them (review 12 RD-1): a connection that read
/// the schema before another connection of the pool added columns prepares
/// `*` with the old columns, SQLite prepares it again with the new ones when
/// it runs, and sqlx then reads past the end of the old list (a panic in its
/// worker, seen as an empty answer). Named columns are the same in both.
/// A test holds each list to the table in [`SCHEMA`].
macro_rules! run_columns {
    () => {
        "id, agent_id, agent_version, vendor, model, state, prompt, trigger_kind, trigger_ref, \
         schedule_id, workflow_run_id, node_id, idempotency_key, correlation_id, \
         accept_unenforced, event_depth, replay_of, replay_mode, attempt, priority, \
         concurrency_limit, not_before, lease_owner, lease_expires_at, fencing, snapshot, \
         snapshot_hash, manifest_id, workdir, exit_code, error, output, cost_usd, reserved_usd, \
         cost_kind, cost_bound_usd, turns, vendor_session, limits, created_at, started_at, \
         ended_at"
    };
}
pub(crate) use run_columns;

/// See [`run_columns`].
macro_rules! event_columns {
    () => {
        "id, envelope_version, type, source, at, correlation_id, causation_run, origin_agent, \
         depth, dedupe_key, payload, processed_at, external, claimed_at"
    };
}
pub(crate) use event_columns;

/// See [`run_columns`].
macro_rules! schedule_columns {
    () => {
        "id, body, version, enabled, next_run_at, last_run_at, created_at, updated_at, \
         last_fire_at, last_fire_outcome, last_fire_reason, last_fire_run"
    };
}
pub(crate) use schedule_columns;

/// See [`run_columns`].
macro_rules! workflow_run_columns {
    () => {
        "id, workflow_id, workflow_version, body, state, input, inputs, schedule_id, \
         trigger_kind, trigger_ref, idempotency_key, event_depth, created_at, ended_at, epoch"
    };
}
pub(crate) use workflow_run_columns;

/// The pools whose schema was checked in this process, by the identity of
/// their connect options (one allocation per pool, shared by its clones).
/// A `Weak` keeps that allocation, so its address is not given to another
/// pool while the entry exists; entries of dropped pools are removed when a
/// new one is added.
///
/// Why once per pool is enough (SPEC-11 U8): the recorded steps only grow.
/// Every build applies the steps it knows and never removes one, and a
/// newer build's steps are additive (SPEC-04 R14), so a store this pool
/// found at [`SCHEMA_VERSION`] or later stays usable by this build while
/// other processes upgrade it further. The steps are recorded only by a
/// transaction that holds the write lock, so a check that saw them all saw
/// committed tables. What this does not notice is a store replaced or
/// edited by hand under a running pool (a restored backup, a test removing
/// steps): [`recheck_schema`] checks such a pool again, and a new pool
/// (every MCP call and CLI command opens one) checks by itself.
static CHECKED: std::sync::Mutex<Vec<std::sync::Weak<sqlx::sqlite::SqliteConnectOptions>>> =
    std::sync::Mutex::new(Vec::new());

fn checked(pool: &SqlitePool) -> bool {
    let options = pool.connect_options();
    let mine = std::sync::Arc::as_ptr(&options);
    CHECKED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .iter()
        .any(|seen| std::ptr::eq(seen.as_ptr(), mine))
}

fn remember(pool: &SqlitePool) {
    let options = pool.connect_options();
    let mut seen = CHECKED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    seen.retain(|entry| entry.strong_count() > 0);
    let mine = std::sync::Arc::as_ptr(&options);
    if !seen.iter().any(|entry| std::ptr::eq(entry.as_ptr(), mine)) {
        seen.push(std::sync::Arc::downgrade(&options));
    }
}

fn forget(pool: &SqlitePool) {
    let options = pool.connect_options();
    let mine = std::sync::Arc::as_ptr(&options);
    CHECKED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .retain(|entry| entry.strong_count() > 0 && !std::ptr::eq(entry.as_ptr(), mine));
}

/// Begin a transaction that writes. `BEGIN IMMEDIATE` takes the write lock
/// first, so the transaction waits for another writer as the pool's busy
/// timeout says. A deferred transaction that reads before it writes cannot
/// wait: SQLite refuses its upgrade at once with SQLITE_BUSY (EVIDENCE-11
/// part C). Every write transaction of the orchestrator begins here, so a
/// read added before the first write later cannot bring that failure back.
pub(crate) async fn begin_write(
    pool: &SqlitePool,
) -> sqlx::Result<sqlx::Transaction<'static, sqlx::Sqlite>> {
    pool.begin_with("BEGIN IMMEDIATE").await
}

/// The last schema step this store recorded; `0` when it has none. Creates
/// nothing, so it works on a read-only pool and on a module that is off.
pub async fn schema_version(pool: &SqlitePool) -> Result<i64> {
    let found: Option<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'orch_schema_version'",
    )
    .fetch_optional(pool)
    .await?;
    if found.is_none() {
        return Ok(0);
    }
    let step: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(step), 0) FROM orch_schema_version")
        .fetch_one(pool)
        .await?;
    Ok(step)
}

/// Bring the store to [`SCHEMA_VERSION`]. A current store is only read, so a
/// read-only pool works once the steps are recorded. The steps run in one
/// transaction: a store that cannot be repaired is left as it was, and the
/// error names the table and the column.
///
/// A pool is checked once (SPEC-11 U8): after a check that succeeded, later
/// calls with the same pool or a clone of it read nothing. See [`CHECKED`]
/// for why that stays correct while other processes upgrade the store.
pub async fn ensure_schema(pool: &SqlitePool) -> Result<()> {
    if checked(pool) {
        return Ok(());
    }
    check(pool).await?;
    remember(pool);
    Ok(())
}

/// The pools whose schema must not change: the interfaces hold the pools
/// they open while the module is off (review 12 RD-1). Kept as [`CHECKED`]
/// keeps its pools.
static HELD: std::sync::Mutex<Vec<std::sync::Weak<sqlx::sqlite::SqliteConnectOptions>>> =
    std::sync::Mutex::new(Vec::new());

/// The pools [`stored_view`] made: a private copy of a store an older ax
/// wrote, with the attached store under the name `stored`.
static VIEWS: std::sync::Mutex<Vec<std::sync::Weak<sqlx::sqlite::SqliteConnectOptions>>> =
    std::sync::Mutex::new(Vec::new());

type PoolSet = std::sync::Mutex<Vec<std::sync::Weak<sqlx::sqlite::SqliteConnectOptions>>>;

fn in_set(set: &PoolSet, pool: &SqlitePool) -> bool {
    let options = pool.connect_options();
    let mine = std::sync::Arc::as_ptr(&options);
    set.lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .iter()
        .any(|seen| std::ptr::eq(seen.as_ptr(), mine))
}

fn add_to_set(set: &PoolSet, pool: &SqlitePool) {
    let options = pool.connect_options();
    let mut seen = set.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    seen.retain(|entry| entry.strong_count() > 0);
    let mine = std::sync::Arc::as_ptr(&options);
    if !seen.iter().any(|entry| std::ptr::eq(entry.as_ptr(), mine)) {
        seen.push(std::sync::Arc::downgrade(&options));
    }
}

fn held(pool: &SqlitePool) -> bool {
    in_set(&HELD, pool)
}

/// Hold this pool's schema: [`ensure_schema`] on it (and on its clones)
/// never creates or changes a table, never records a step and never moves a
/// row. A held pool on a store behind this build fails its reads with
/// [`Error::Disabled`] instead of upgrading it. The interfaces do not hold
/// such a store: they read it through [`stored_view`].
pub fn hold_schema(pool: &SqlitePool) {
    add_to_set(&HELD, pool);
}

/// The pool a read takes stored data through while the module is off
/// (AOO-02-04, review 12 RD-1): nothing in the store is created, changed or
/// upgraded, and what is stored is read.
///
/// - A store at [`SCHEMA_VERSION`] or later: the pool itself, held.
/// - Any other store (an older ax wrote it, or it holds no orchestration
///   table): a private in-memory copy of its `orch_*` tables, brought to
///   [`SCHEMA_VERSION`] by the same steps the module would run, so a column
///   or table a newer build added reads as its default or as empty. The
///   store is attached read-only behind the copy as `stored`, so the other
///   tables a read joins (policy agents, specs, memories) are read from it.
///   The copy refuses every write (`query_only`), so a change made through
///   it fails and is never lost silently.
///
/// A store that cannot be read is an error, never an empty answer.
pub async fn stored_view(pool: &SqlitePool) -> Result<SqlitePool> {
    if schema_version(pool).await? >= SCHEMA_VERSION {
        hold_schema(pool);
        return Ok(pool.clone());
    }
    let options = pool.connect_options();
    let file = options.get_filename();
    if file.as_os_str().is_empty() || file.to_string_lossy().contains(":memory:") {
        // Nothing to attach: hold it, so a read says why it cannot be read.
        hold_schema(pool);
        return Ok(pool.clone());
    }
    let file = file.to_path_buf();
    let copy_options = sqlx::sqlite::SqliteConnectOptions::new()
        .in_memory(true)
        .foreign_keys(false);
    // One connection that never closes: the copy lives in it.
    let view = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .min_connections(1)
        .idle_timeout(None)
        .max_lifetime(None)
        .connect_with(copy_options)
        .await?;
    {
        let mut connection = view.acquire().await?;
        // Read-only, and never created: `mode=ro` also keeps the file from
        // taking the in-memory flag of this connection.
        sqlx::query("ATTACH DATABASE ?1 AS stored")
            .bind(read_only_uri(&file))
            .execute(&mut *connection)
            .await?;
        let tables: Vec<(String, String)> = sqlx::query_as(
            "SELECT name, sql FROM stored.sqlite_master
             WHERE type = 'table' AND name LIKE 'orch\\_%' ESCAPE '\\' AND sql IS NOT NULL
             ORDER BY rowid",
        )
        .fetch_all(&mut *connection)
        .await?;
        for (name, sql) in &tables {
            sqlx::query(sqlx::AssertSqlSafe(sql.clone()))
                .execute(&mut *connection)
                .await?;
            let quoted = name.replace('"', "\"\"");
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "INSERT INTO main.\"{quoted}\" SELECT * FROM stored.\"{quoted}\""
            )))
            .execute(&mut *connection)
            .await?;
        }
        let rest: Vec<String> = sqlx::query_scalar(
            "SELECT sql FROM stored.sqlite_master
             WHERE type IN ('index', 'trigger') AND tbl_name LIKE 'orch\\_%' ESCAPE '\\'
               AND sql IS NOT NULL
             ORDER BY type = 'trigger', rowid",
        )
        .fetch_all(&mut *connection)
        .await?;
        for sql in rest {
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .execute(&mut *connection)
                .await?;
        }
    }
    check(&view).await?;
    remember(&view);
    sqlx::query("PRAGMA query_only = 1").execute(&view).await?;
    add_to_set(&VIEWS, &view);
    Ok(view)
}

/// `file` as a read-only SQLite URI.
fn read_only_uri(file: &std::path::Path) -> String {
    let mut path = file.to_string_lossy().replace('\\', "/");
    if !path.starts_with('/') {
        path.insert(0, '/');
    }
    let mut uri = String::from("file://");
    for c in path.chars() {
        match c {
            '%' => uri.push_str("%25"),
            '?' => uri.push_str("%3F"),
            '#' => uri.push_str("%23"),
            ' ' => uri.push_str("%20"),
            c => uri.push(c),
        }
    }
    uri.push_str("?mode=ro");
    uri
}

/// Why a held pool's store is not read: no orchestration data, or data an
/// older ax stored. The interfaces read such a store through
/// [`stored_view`]; this is said only by a pool held by hand.
fn behind(found: i64, stored: bool) -> Error {
    let what = match (stored, found) {
        (false, _) => "no orchestration data is stored here".to_string(),
        (true, 0) => {
            "the orchestration data here was stored by an older ax (no schema step recorded)"
                .to_string()
        }
        (true, step) => {
            format!("the orchestration data here was stored by an older ax (schema step {step})")
        }
    };
    Error::Disabled(format!(
        "{what}, and this build reads schema step {SCHEMA_VERSION}. Nothing is created or \
         upgraded while the module is off; turn it on to upgrade the store: \
         `ax settings set orchestration.enabled=true`"
    ))
}

/// Forget that this pool checked the schema, and check it again: for a pool
/// whose store was replaced or edited by hand while it was open.
pub async fn recheck_schema(pool: &SqlitePool) -> Result<()> {
    forget(pool);
    ensure_schema(pool).await
}

async fn check(pool: &SqlitePool) -> Result<()> {
    let found = schema_version(pool).await?;
    if found >= SCHEMA_VERSION {
        return Ok(());
    }
    if held(pool) {
        return Err(behind(found, has_tables(pool).await?));
    }
    let reference = reference_columns().await?;
    // BEGIN IMMEDIATE takes the write lock first, so two processes that start
    // together run the steps one after the other.
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS orch_schema_version (
            step INTEGER PRIMARY KEY,
            applied_at INTEGER NOT NULL
        )",
    )
    .execute(&mut *tx)
    .await?;
    let done: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(step), 0) FROM orch_schema_version")
        .fetch_one(&mut *tx)
        .await?;
    let now = crate::runs::now_ms();
    if done < 1 {
        for statement in statements().filter(|s| s.starts_with("CREATE TABLE")) {
            sqlx::query(sqlx::AssertSqlSafe(statement.to_string()))
                .execute(&mut *tx)
                .await?;
        }
        record(&mut tx, 1, now).await?;
    }
    if done < 2 {
        repair(&mut tx, &reference).await?;
        for statement in statements().filter(|s| !s.starts_with("CREATE TABLE")) {
            sqlx::query(sqlx::AssertSqlSafe(statement.to_string()))
                .execute(&mut *tx)
                .await?;
        }
        record(&mut tx, 2, now).await?;
    }
    if done < 3 {
        let paused: Vec<String> =
            sqlx::query_scalar("SELECT id FROM orch_runs WHERE state = 'paused'")
                .fetch_all(&mut *tx)
                .await?;
        for id in paused {
            sqlx::query(
                "UPDATE orch_runs SET state = 'interrupted', ended_at = ?1, lease_owner = NULL,
                    lease_expires_at = NULL, fencing = fencing + 1 WHERE id = ?2",
            )
            .bind(now)
            .bind(&id)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO orch_run_events (run_id, seq, at, from_state, to_state, message)
                 VALUES (?1, (SELECT COALESCE(MAX(seq), 0) + 1 FROM orch_run_events WHERE run_id = ?1),
                         ?2, 'paused', 'interrupted',
                         'paused is no longer a run state; the run was interrupted')",
            )
            .bind(&id)
            .bind(now)
            .execute(&mut *tx)
            .await?;
        }
        record(&mut tx, 3, now).await?;
    }
    if done < 4 {
        // The run tokens (SPEC-05 X12). Every CREATE is idempotent, so a store
        // made by step 1 of this version already has the table.
        for statement in statements().filter(|s| s.starts_with("CREATE TABLE")) {
            sqlx::query(sqlx::AssertSqlSafe(statement.to_string()))
                .execute(&mut *tx)
                .await?;
        }
        record(&mut tx, 4, now).await?;
    }
    if done < 5 {
        // The sealed context manifests (SPEC-05 X20) and the run's link to
        // its manifest. Old runs keep their `snapshot`.
        for statement in statements().filter(|s| s.starts_with("CREATE TABLE")) {
            sqlx::query(sqlx::AssertSqlSafe(statement.to_string()))
                .execute(&mut *tx)
                .await?;
        }
        repair(&mut tx, &reference).await?;
        record(&mut tx, 5, now).await?;
    }
    if done < 6 {
        // The run's turns and vendor session (SPEC-06 V5). A store made by
        // step 1 of this version already has them.
        repair(&mut tx, &reference).await?;
        record(&mut tx, 6, now).await?;
    }
    if done < 7 {
        // The last fire of a schedule and the event outcomes (SPEC-09 C7).
        for statement in statements().filter(|s| s.starts_with("CREATE TABLE")) {
            sqlx::query(sqlx::AssertSqlSafe(statement.to_string()))
                .execute(&mut *tx)
                .await?;
        }
        repair(&mut tx, &reference).await?;
        record(&mut tx, 7, now).await?;
    }
    if done < 8 {
        // Debounce, external events and run writes (SPEC-09 C3, U6, C5).
        for statement in statements().filter(|s| s.starts_with("CREATE TABLE")) {
            sqlx::query(sqlx::AssertSqlSafe(statement.to_string()))
                .execute(&mut *tx)
                .await?;
        }
        repair(&mut tx, &reference).await?;
        record(&mut tx, 8, now).await?;
    }
    if done < 9 {
        // Outside dedupe keys into their namespace (review 09 M3). Every
        // outside key stored before this step is the caller's raw key, also
        // one that starts with `external:` (review 09 round 9): each moves.
        // One whose moved form an event of ax already holds is dropped.
        sqlx::query(
            "UPDATE orch_events SET dedupe_key = NULL
             WHERE external = 1 AND dedupe_key IS NOT NULL
             AND EXISTS (SELECT 1 FROM orch_events AS mine
                         WHERE mine.external = 0
                           AND mine.dedupe_key = 'external:' || orch_events.dedupe_key)",
        )
        .execute(&mut *tx)
        .await?;
        // Two moves, so `k` and `external:k` of two callers do not meet
        // half way through: SQLite checks the unique key per row. The first
        // marks each moved key with a leading U+0001, which no stored key
        // starts with; the second takes the mark off.
        sqlx::query(
            "UPDATE orch_events SET dedupe_key = char(1) || 'external:' || dedupe_key
             WHERE external = 1 AND dedupe_key IS NOT NULL",
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE orch_events SET dedupe_key = substr(dedupe_key, 2)
             WHERE external = 1 AND substr(dedupe_key, 1, 1) = char(1)",
        )
        .execute(&mut *tx)
        .await?;
        record(&mut tx, 9, now).await?;
    }
    if done < 10 {
        // The claim lease of an event (SPEC-09 U9). A store made by step 1
        // of this version already has it.
        repair(&mut tx, &reference).await?;
        record(&mut tx, 10, now).await?;
    }
    if done < 11 {
        // The debounced bursts that fired (review 09 round 9). A store made
        // by step 1 of this version already has the table.
        for statement in statements().filter(|s| s.starts_with("CREATE TABLE")) {
            sqlx::query(sqlx::AssertSqlSafe(statement.to_string()))
                .execute(&mut *tx)
                .await?;
        }
        record(&mut tx, 11, now).await?;
    }
    if done < 12 {
        // Workflow inputs and structured outputs (SPEC-10 U3). A store made
        // by step 1 of this version already has them.
        repair(&mut tx, &reference).await?;
        record(&mut tx, 12, now).await?;
    }
    if done < 13 {
        // Node limits, attempts and workflow targets (SPEC-10 U2, U6). A
        // store made by step 1 of this version already has them; the
        // repair gives an added unique column its unique index.
        repair(&mut tx, &reference).await?;
        record(&mut tx, 13, now).await?;
    }
    if done < 14 {
        // The retry epoch of a workflow run (SPEC-10 U6).
        repair(&mut tx, &reference).await?;
        record(&mut tx, 14, now).await?;
    }
    if done < 15 {
        // The schedule index of the workflow runs (review round 8 F1). A
        // store made by step 2 of this version already has it.
        sqlx::query(
            "CREATE INDEX IF NOT EXISTS orch_workflow_runs_schedule
             ON orch_workflow_runs (schedule_id, created_at)",
        )
        .execute(&mut *tx)
        .await?;
        record(&mut tx, 15, now).await?;
    }
    if done < 16 {
        // The budget ledger (SPEC-11 U1). A store made by step 1 of this
        // version already has the table and the column, and no runs.
        for statement in statements().filter(|s| s.starts_with("CREATE TABLE")) {
            sqlx::query(sqlx::AssertSqlSafe(statement.to_string()))
                .execute(&mut *tx)
                .await?;
        }
        repair(&mut tx, &reference).await?;
        sqlx::query("CREATE INDEX IF NOT EXISTS orch_budget_ledger_at ON orch_budget_ledger (at)")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE orch_runs SET cost_bound_usd = reserved_usd WHERE cost_bound_usd IS NULL",
        )
        .execute(&mut *tx)
        .await?;
        // One row per run that was queued: the ones refused or skipped
        // before a reservation, and the ones waiting for approval, have none.
        sqlx::query(
            "INSERT OR IGNORE INTO orch_budget_ledger
                 (run_id, attempt, reserved_usd, reported_usd, kind, at)
             SELECT id, attempt, reserved_usd, cost_usd,
                    CASE WHEN cost_usd IS NOT NULL THEN 'reported'
                         WHEN state IN ('queued', 'preparing', 'running', 'cancelling', 'retrying')
                         THEN 'reserved'
                         ELSE 'unknown' END,
                    created_at
             FROM orch_runs
             WHERE state NOT IN ('pending', 'waiting_for_approval', 'skipped')
               AND (reserved_usd IS NOT NULL OR cost_usd IS NOT NULL OR started_at IS NOT NULL
                    OR state IN ('queued', 'preparing', 'running', 'cancelling', 'retrying'))",
        )
        .execute(&mut *tx)
        .await?;
        record(&mut tx, 16, now).await?;
    }
    if done < 17 {
        // The indexes of the hot reads (SPEC-11 U8). A store made by step 2
        // of this version already has them; the repair first gives an old
        // table the columns they cover.
        repair(&mut tx, &reference).await?;
        for statement in statements().filter(|s| s.starts_with("CREATE INDEX")) {
            sqlx::query(sqlx::AssertSqlSafe(statement.to_string()))
                .execute(&mut *tx)
                .await?;
        }
        record(&mut tx, 17, now).await?;
    }
    tx.commit().await?;
    Ok(())
}

fn statements() -> impl Iterator<Item = &'static str> {
    SCHEMA.split(';').map(str::trim).filter(|s| !s.is_empty())
}

async fn record(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>, step: i64, now: i64) -> Result<()> {
    sqlx::query("INSERT OR IGNORE INTO orch_schema_version (step, applied_at) VALUES (?, ?)")
        .bind(step)
        .bind(now)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// One column as the current schema declares it.
struct Column {
    table: &'static str,
    name: String,
    kind: String,
    not_null: bool,
    default: Option<String>,
    primary: bool,
    unique: bool,
}

/// The columns of the current schema, read from a private in-memory copy.
async fn reference_columns() -> Result<Vec<Column>> {
    use sqlx::Connection;
    let mut memory = sqlx::SqliteConnection::connect("sqlite::memory:").await?;
    for statement in statements() {
        sqlx::query(sqlx::AssertSqlSafe(statement.to_string()))
            .execute(&mut memory)
            .await?;
    }
    let mut columns = Vec::new();
    for table in TABLES {
        let unique: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT info.name FROM pragma_index_list('{table}') AS list
             JOIN pragma_index_info(list.name) AS info
             WHERE list.\"unique\" = 1 AND list.origin = 'u'"
        )))
        .fetch_all(&mut memory)
        .await?;
        let rows: Vec<(String, String, i64, Option<String>, i64)> =
            sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "SELECT name, type, \"notnull\", dflt_value, pk FROM pragma_table_info('{table}')"
            )))
            .fetch_all(&mut memory)
            .await?;
        for (name, kind, not_null, default, pk) in rows {
            columns.push(Column {
                table,
                unique: unique.contains(&name),
                name,
                kind,
                not_null: not_null != 0,
                default,
                primary: pk != 0,
            });
        }
    }
    memory.close().await?;
    Ok(columns)
}

/// Add every column the store lacks. SQLite adds a column only without a
/// primary or unique key and, when it is NOT NULL, only with a default; a
/// unique column gets a unique index instead. Anything else is refused.
async fn repair(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>, reference: &[Column]) -> Result<()> {
    for table in TABLES {
        let present: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT name FROM pragma_table_info('{table}')"
        )))
        .fetch_all(&mut **tx)
        .await?;
        // A table a later step creates is not there yet; that step adds it whole.
        if present.is_empty() {
            continue;
        }
        for column in reference.iter().filter(|c| c.table == table) {
            if present.contains(&column.name) {
                continue;
            }
            if column.primary || (column.not_null && column.default.is_none()) {
                return Err(crate::Error::Storage(format!(
                    "the orchestration store cannot be repaired: table {table} lacks column {}, \
                     which cannot be added to existing rows; move the database aside to start \
                     a new store",
                    column.name
                )));
            }
            let mut sql = format!(
                "ALTER TABLE {table} ADD COLUMN {} {}",
                column.name, column.kind
            );
            if column.not_null {
                sql.push_str(" NOT NULL");
            }
            if let Some(default) = &column.default {
                sql.push_str(" DEFAULT ");
                sql.push_str(default);
            }
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .execute(&mut **tx)
                .await?;
            if column.unique {
                sqlx::query(sqlx::AssertSqlSafe(format!(
                    "CREATE UNIQUE INDEX IF NOT EXISTS {table}_{0}_unique ON {table} ({0})",
                    column.name
                )))
                .execute(&mut **tx)
                .await?;
            }
        }
    }
    Ok(())
}

/// Whether this store holds orchestration data (the run table), without
/// creating anything. An off module uses it to answer reads with "nothing
/// stored" instead of creating tables.
pub async fn has_tables(pool: &SqlitePool) -> Result<bool> {
    // A stored view has every table; whether data is stored is the store's.
    let query = if in_set(&VIEWS, pool) {
        "SELECT name FROM stored.sqlite_master WHERE type = 'table' AND name = 'orch_runs'"
    } else {
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'orch_runs'"
    };
    let found: Option<String> = sqlx::query_scalar(query).fetch_optional(pool).await?;
    Ok(found.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The named column lists are the tables of [`SCHEMA`], in order.
    #[tokio::test]
    async fn the_named_column_lists_are_the_tables_of_the_schema() {
        use sqlx::Connection;
        let mut memory = sqlx::SqliteConnection::connect("sqlite::memory:")
            .await
            .unwrap();
        for statement in statements() {
            sqlx::query(sqlx::AssertSqlSafe(statement.to_string()))
                .execute(&mut memory)
                .await
                .unwrap();
        }
        for (table, listed) in [
            ("orch_runs", run_columns!()),
            ("orch_events", event_columns!()),
            ("orch_schedules", schedule_columns!()),
            ("orch_workflow_runs", workflow_run_columns!()),
        ] {
            let columns: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT name FROM pragma_table_info('{table}') ORDER BY cid"
            )))
            .fetch_all(&mut memory)
            .await
            .unwrap();
            let listed: Vec<String> = listed.split(',').map(|c| c.trim().to_string()).collect();
            assert_eq!(listed, columns, "{table}");
        }
    }
}

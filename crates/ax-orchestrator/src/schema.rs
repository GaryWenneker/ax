//! The registry's tables. Created on first use in whichever pool is given.

use crate::error::Result;
use sqlx::SqlitePool;

const TABLES: [&str; 19] = [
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
    workdir TEXT,
    exit_code INTEGER,
    error TEXT,
    output TEXT,
    cost_usd REAL,
    reserved_usd REAL,
    cost_kind TEXT NOT NULL DEFAULT 'unknown',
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
    updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS orch_schedule_revisions (
    schedule_id TEXT NOT NULL,
    version INTEGER NOT NULL,
    body TEXT NOT NULL,
    actor TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (schedule_id, version)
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
    created_at INTEGER NOT NULL,
    ended_at INTEGER
);
CREATE TABLE IF NOT EXISTS orch_workflow_nodes (
    workflow_run_id TEXT NOT NULL,
    node_id TEXT NOT NULL,
    state TEXT NOT NULL,
    run_id TEXT,
    iteration INTEGER NOT NULL DEFAULT 0,
    ready_at INTEGER,
    message TEXT NOT NULL DEFAULT '',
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
    processed_at INTEGER
)";

/// Create the tables that are missing. A complete schema is only read, so a
/// read-only pool works once the tables exist.
pub async fn ensure_schema(pool: &SqlitePool) -> Result<()> {
    let present: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name LIKE 'orch_%'",
    )
    .fetch_all(pool)
    .await?;
    if TABLES
        .iter()
        .all(|table| present.iter().any(|name| name == table))
    {
        return Ok(());
    }
    for statement in SCHEMA.split(';') {
        sqlx::query(statement).execute(pool).await?;
    }
    Ok(())
}

/// Whether this store holds orchestration data (the run table), without
/// creating anything. An off module uses it to answer reads with "nothing
/// stored" instead of creating tables.
pub async fn has_tables(pool: &SqlitePool) -> Result<bool> {
    let found: Option<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'orch_runs'",
    )
    .fetch_optional(pool)
    .await?;
    Ok(found.is_some())
}

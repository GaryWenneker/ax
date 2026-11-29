//! The registry's tables. Created on first use in whichever pool is given.

use crate::error::Result;
use sqlx::SqlitePool;

const TABLES: [&str; 5] = [
    "orch_agents",
    "orch_agent_revisions",
    "orch_agent_overrides",
    "orch_references",
    "orch_tombstones",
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

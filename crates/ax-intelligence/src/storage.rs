//! The crate's own schema. No existing table is altered. Each version has an
//! up script and a down script, and each direction runs in one transaction.
//!
//! Project data lives in the project's `ax.db`; user-wide data in
//! `~/.ax/intelligence.db` (spec decision D4). Neither is replicated.

use std::path::Path;

use sqlx::sqlite::SqlitePoolOptions;
use sqlx::{Row, SqlitePool};

use crate::error::IntelligenceError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Project,
    User,
}

impl Scope {
    pub fn name(self) -> &'static str {
        match self {
            Scope::Project => "project",
            Scope::User => "user",
        }
    }
}

pub struct SchemaVersion {
    pub version: u32,
    pub scope: Scope,
    pub up: &'static [&'static str],
    pub down: &'static [&'static str],
}

/// The newest schema version of a scope.
pub fn current(scope: Scope) -> u32 {
    VERSIONS
        .iter()
        .filter(|step| step.scope == scope)
        .map(|step| step.version)
        .max()
        .unwrap_or(0)
}

const VERSION_TABLE: &str = "CREATE TABLE IF NOT EXISTS intelligence_schema_versions (
    scope TEXT NOT NULL,
    version INTEGER NOT NULL,
    applied_at_ms INTEGER NOT NULL,
    PRIMARY KEY (scope, version)
)";

pub const VERSIONS: &[SchemaVersion] = &[
    SchemaVersion {
        version: 1,
        scope: Scope::Project,
        up: &[
            "CREATE TABLE intelligence_results (
                identity TEXT PRIMARY KEY,
                project_id TEXT NOT NULL,
                task_type TEXT NOT NULL,
                response_json TEXT NOT NULL DEFAULT '',
                negative_code TEXT,
                provenance TEXT NOT NULL DEFAULT '{}',
                bytes INTEGER NOT NULL,
                hit_count INTEGER NOT NULL DEFAULT 0,
                created_at_ms INTEGER NOT NULL,
                expires_at_ms INTEGER NOT NULL
            )",
            "CREATE INDEX idx_intelligence_results_expires ON intelligence_results (expires_at_ms)",
            "CREATE INDEX idx_intelligence_results_project ON intelligence_results (project_id, created_at_ms)",
            "CREATE TABLE intelligence_cache_counters (
                project_id TEXT PRIMARY KEY,
                hits INTEGER NOT NULL DEFAULT 0,
                misses INTEGER NOT NULL DEFAULT 0
            )",
            "CREATE TABLE intelligence_requests (
                request_id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL,
                task_type TEXT NOT NULL,
                principal TEXT NOT NULL DEFAULT '',
                session_id TEXT,
                turn_id TEXT,
                status TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL
            )",
            "CREATE TABLE intelligence_audit (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                request_id TEXT NOT NULL,
                project_id TEXT NOT NULL,
                event_json TEXT NOT NULL,
                at_ms INTEGER NOT NULL
            )",
            "CREATE INDEX idx_intelligence_audit_project ON intelligence_audit (project_id, at_ms)",
            "CREATE TABLE intelligence_proposals (
                proposal_id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL,
                status TEXT NOT NULL,
                proposal_json TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL,
                decided_at_ms INTEGER,
                decided_by TEXT
            )",
            "CREATE TABLE intelligence_jobs (
                job_id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL,
                capability TEXT NOT NULL,
                state TEXT NOT NULL,
                idempotency_key TEXT NOT NULL UNIQUE,
                attempt INTEGER NOT NULL DEFAULT 0,
                owner TEXT NOT NULL DEFAULT '',
                fencing INTEGER NOT NULL DEFAULT 0,
                lease_until_ms INTEGER NOT NULL DEFAULT 0,
                job_json TEXT NOT NULL DEFAULT '{}',
                created_at_ms INTEGER NOT NULL,
                finished_at_ms INTEGER
            )",
            "CREATE TABLE intelligence_schedules (
                schedule_id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL,
                capability TEXT NOT NULL,
                enabled INTEGER NOT NULL DEFAULT 0,
                schedule_json TEXT NOT NULL,
                next_run_ms INTEGER,
                last_run_ms INTEGER
            )",
            "CREATE TABLE intelligence_evaluations (
                evaluation_id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL,
                capability TEXT NOT NULL,
                result_json TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL
            )",
            "CREATE TABLE intelligence_feedback (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                request_id TEXT NOT NULL,
                project_id TEXT NOT NULL,
                feedback_json TEXT NOT NULL,
                at_ms INTEGER NOT NULL
            )",
            "CREATE TABLE intelligence_profiles (
                profile_id TEXT NOT NULL,
                version INTEGER NOT NULL,
                project_id TEXT NOT NULL,
                active INTEGER NOT NULL DEFAULT 0,
                profile_json TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL,
                PRIMARY KEY (profile_id, version)
            )",
        ],
        down: &[
            "DROP TABLE IF EXISTS intelligence_profiles",
            "DROP TABLE IF EXISTS intelligence_feedback",
            "DROP TABLE IF EXISTS intelligence_evaluations",
            "DROP TABLE IF EXISTS intelligence_schedules",
            "DROP TABLE IF EXISTS intelligence_jobs",
            "DROP TABLE IF EXISTS intelligence_proposals",
            "DROP TABLE IF EXISTS intelligence_audit",
            "DROP TABLE IF EXISTS intelligence_requests",
            "DROP TABLE IF EXISTS intelligence_cache_counters",
            "DROP TABLE IF EXISTS intelligence_results",
        ],
    },
    SchemaVersion {
        version: 1,
        scope: Scope::User,
        up: &[
            "CREATE TABLE intelligence_providers (
                provider_id TEXT PRIMARY KEY,
                health_json TEXT NOT NULL DEFAULT '{}',
                breaker_open_until_ms INTEGER NOT NULL DEFAULT 0,
                consecutive_failures INTEGER NOT NULL DEFAULT 0,
                updated_at_ms INTEGER NOT NULL
            )",
            "CREATE TABLE intelligence_models (
                provider_id TEXT NOT NULL,
                model_id TEXT NOT NULL,
                descriptor_json TEXT NOT NULL,
                discovered_at_ms INTEGER NOT NULL,
                PRIMARY KEY (provider_id, model_id)
            )",
            "CREATE TABLE intelligence_policies (
                policy_version TEXT PRIMARY KEY,
                policy_json TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL
            )",
            "CREATE TABLE intelligence_usage (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                request_id TEXT NOT NULL UNIQUE,
                project_id TEXT NOT NULL,
                capability TEXT NOT NULL,
                provider_id TEXT NOT NULL,
                model_id TEXT NOT NULL,
                input_tokens INTEGER NOT NULL DEFAULT 0,
                output_tokens INTEGER NOT NULL DEFAULT 0,
                reasoning_tokens INTEGER NOT NULL DEFAULT 0,
                reserved_micros INTEGER NOT NULL,
                actual_micros INTEGER,
                currency TEXT NOT NULL,
                state TEXT NOT NULL,
                pricing_version TEXT NOT NULL DEFAULT '',
                day TEXT NOT NULL,
                month TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL,
                settled_at_ms INTEGER
            )",
            "CREATE INDEX idx_intelligence_usage_month ON intelligence_usage (month, project_id)",
            "CREATE INDEX idx_intelligence_usage_day ON intelligence_usage (day)",
            "CREATE TABLE intelligence_budgets (
                scope TEXT NOT NULL,
                scope_id TEXT NOT NULL,
                period TEXT NOT NULL,
                limit_micros INTEGER NOT NULL,
                currency TEXT NOT NULL,
                hard INTEGER NOT NULL DEFAULT 1,
                PRIMARY KEY (scope, scope_id, period)
            )",
        ],
        down: &[
            "DROP TABLE IF EXISTS intelligence_budgets",
            "DROP TABLE IF EXISTS intelligence_usage",
            "DROP TABLE IF EXISTS intelligence_policies",
            "DROP TABLE IF EXISTS intelligence_models",
            "DROP TABLE IF EXISTS intelligence_providers",
        ],
    },
    SchemaVersion {
        version: 2,
        scope: Scope::User,
        up: &[
            "CREATE TABLE intelligence_shared (
                collection TEXT NOT NULL,
                item_kind TEXT NOT NULL,
                item_id TEXT NOT NULL,
                owner_project TEXT NOT NULL,
                item_json TEXT NOT NULL,
                shared_by TEXT NOT NULL,
                shared_at_ms INTEGER NOT NULL,
                PRIMARY KEY (collection, item_kind, item_id)
            )",
            "CREATE TABLE intelligence_shared_members (
                collection TEXT NOT NULL,
                project_id TEXT NOT NULL,
                granted_by TEXT NOT NULL,
                granted_at_ms INTEGER NOT NULL,
                PRIMARY KEY (collection, project_id)
            )",
        ],
        down: &[
            "DROP TABLE IF EXISTS intelligence_shared_members",
            "DROP TABLE IF EXISTS intelligence_shared",
        ],
    },
];

fn storage(error: sqlx::Error) -> IntelligenceError {
    IntelligenceError::Storage(error.to_string())
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

async fn version_table_exists(pool: &SqlitePool) -> Result<bool, IntelligenceError> {
    let row = sqlx::query(
        "SELECT COUNT(*) AS n FROM sqlite_master WHERE type = 'table' AND name = 'intelligence_schema_versions'",
    )
    .fetch_one(pool)
    .await
    .map_err(storage)?;
    Ok(row.get::<i64, _>("n") > 0)
}

/// The schema version of `scope` in this database. 0 when intelligence has
/// never been used here. Reads only.
pub async fn version(pool: &SqlitePool, scope: Scope) -> Result<u32, IntelligenceError> {
    if !version_table_exists(pool).await? {
        return Ok(0);
    }
    let row = sqlx::query(
        "SELECT COALESCE(MAX(version), 0) AS v FROM intelligence_schema_versions WHERE scope = ?",
    )
    .bind(scope.name())
    .fetch_one(pool)
    .await
    .map_err(storage)?;
    Ok(row.get::<i64, _>("v") as u32)
}

/// Bring `scope` to its newest version. Each version is one transaction: a failure
/// leaves the database as it was before that version.
pub async fn migrate(pool: &SqlitePool, scope: Scope) -> Result<u32, IntelligenceError> {
    migrate_inner(pool, scope, None).await
}

/// Test hook: fail before the up statement with this index of version 1.
#[doc(hidden)]
pub async fn migrate_failing_at(
    pool: &SqlitePool,
    scope: Scope,
    statement: usize,
) -> Result<u32, IntelligenceError> {
    migrate_inner(pool, scope, Some(statement)).await
}

async fn migrate_inner(
    pool: &SqlitePool,
    scope: Scope,
    fail_at: Option<usize>,
) -> Result<u32, IntelligenceError> {
    let mut at = version(pool, scope).await?;
    for step in VERSIONS.iter().filter(|step| step.scope == scope) {
        if step.version <= at {
            continue;
        }
        // Immediate: a second process migrating at the same moment waits
        // here, then finds the version applied and skips it.
        let mut tx = ax_db::with_busy_retry(|| pool.begin_with("BEGIN IMMEDIATE"))
            .await
            .map_err(storage)?;
        sqlx::query(VERSION_TABLE)
            .execute(&mut *tx)
            .await
            .map_err(storage)?;
        let applied = sqlx::query(
            "SELECT COUNT(*) AS n FROM intelligence_schema_versions WHERE scope = ? AND version = ?",
        )
        .bind(scope.name())
        .bind(i64::from(step.version))
        .fetch_one(&mut *tx)
        .await
        .map_err(storage)?;
        if applied.get::<i64, _>("n") > 0 {
            tx.commit().await.map_err(storage)?;
            at = step.version;
            continue;
        }
        for (index, statement) in step.up.iter().enumerate() {
            if fail_at == Some(index) {
                return Err(IntelligenceError::Storage("injected failure".into()));
            }
            sqlx::query(*statement)
                .execute(&mut *tx)
                .await
                .map_err(storage)?;
        }
        sqlx::query("INSERT INTO intelligence_schema_versions (scope, version, applied_at_ms) VALUES (?, ?, ?)")
            .bind(scope.name())
            .bind(i64::from(step.version))
            .bind(now_ms())
            .execute(&mut *tx)
            .await
            .map_err(storage)?;
        tx.commit().await.map_err(storage)?;
        at = step.version;
    }
    Ok(at)
}

/// Run down scripts until `scope` is at version `to`. At 0 the scope's tables
/// are gone, and the version table too once no scope uses it.
pub async fn rollback(pool: &SqlitePool, scope: Scope, to: u32) -> Result<u32, IntelligenceError> {
    let mut at = version(pool, scope).await?;
    if to > at {
        return Err(IntelligenceError::Storage(format!(
            "cannot roll back to version {to}: the schema is at version {at}"
        )));
    }
    for step in VERSIONS.iter().rev().filter(|step| step.scope == scope) {
        if step.version > at || step.version <= to {
            continue;
        }
        let mut tx = pool.begin().await.map_err(storage)?;
        for statement in step.down {
            sqlx::query(*statement)
                .execute(&mut *tx)
                .await
                .map_err(storage)?;
        }
        sqlx::query("DELETE FROM intelligence_schema_versions WHERE scope = ? AND version = ?")
            .bind(scope.name())
            .bind(i64::from(step.version))
            .execute(&mut *tx)
            .await
            .map_err(storage)?;
        let left = sqlx::query("SELECT COUNT(*) AS n FROM intelligence_schema_versions")
            .fetch_one(&mut *tx)
            .await
            .map_err(storage)?;
        if left.get::<i64, _>("n") == 0 {
            sqlx::query("DROP TABLE intelligence_schema_versions")
                .execute(&mut *tx)
                .await
                .map_err(storage)?;
        }
        tx.commit().await.map_err(storage)?;
        at = step.version - 1;
    }
    Ok(at)
}

/// Open (and create) the user-wide database. The caller migrates it.
pub async fn open_user(path: &Path) -> Result<SqlitePool, IntelligenceError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| IntelligenceError::Storage(error.to_string()))?;
    }
    // Creating the file and switching it to WAL takes a lock; another
    // process opening the same new file at that moment is told to wait.
    ax_db::with_busy_retry(|| {
        SqlitePoolOptions::new()
            .max_connections(3)
            .connect_with(ax_db::connect_options(path, true))
    })
    .await
    .map_err(storage)
}

//! SQLite persistence for MCP context savings metrics.

use std::path::PathBuf;

use sqlx::sqlite::{
    SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions, SqliteSynchronous,
};
use sqlx::ConnectOptions;

use ax_utils::errors::{AxError, DatabaseError};

pub const USAGE_DB_FILENAME: &str = "usage.db";

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS mcp_call_log (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  tool TEXT NOT NULL,
  project TEXT,
  response_chars INTEGER NOT NULL,
  response_tokens_est INTEGER NOT NULL,
  counterfactual_files INTEGER,
  counterfactual_tokens_est INTEGER,
  tokens_saved_est INTEGER,
  duration_ms INTEGER,
  ok INTEGER NOT NULL,
  savings_eligible INTEGER NOT NULL DEFAULT 0,
  counterfactual_exact_files INTEGER,
  created_at INTEGER NOT NULL,
  replica_origin TEXT,
  transport TEXT NOT NULL DEFAULT 'mcp'
);
CREATE INDEX IF NOT EXISTS idx_mcp_call_log_created_at ON mcp_call_log(created_at);
CREATE INDEX IF NOT EXISTS idx_mcp_call_log_tool ON mcp_call_log(tool);

CREATE TABLE IF NOT EXISTS mcp_session_index (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  session_id TEXT,
  tool TEXT NOT NULL,
  summary TEXT NOT NULL,
  original_tokens INTEGER NOT NULL,
  cache_id TEXT,
  created_at INTEGER NOT NULL,
  project TEXT
);
CREATE INDEX IF NOT EXISTS idx_mcp_session_index_created ON mcp_session_index(created_at);
CREATE INDEX IF NOT EXISTS idx_mcp_session_index_session ON mcp_session_index(session_id, created_at);

CREATE TABLE IF NOT EXISTS mcp_context_cache (
  id TEXT PRIMARY KEY,
  tool TEXT NOT NULL,
  body TEXT NOT NULL,
  original_tokens INTEGER NOT NULL,
  created_at INTEGER NOT NULL,
  expires_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS mcp_reuse_cache (
  reuse_key TEXT PRIMARY KEY,
  conversation TEXT NOT NULL,
  tool TEXT NOT NULL,
  args_summary TEXT NOT NULL,
  cache_id TEXT NOT NULL,
  body_bytes INTEGER NOT NULL,
  original_tokens INTEGER NOT NULL,
  files_json TEXT NOT NULL,
  index_fingerprint TEXT NOT NULL DEFAULT '',
  turn INTEGER NOT NULL,
  hits INTEGER NOT NULL DEFAULT 0,
  tokens_avoided INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_mcp_reuse_cache_conv ON mcp_reuse_cache(conversation, created_at);

CREATE TABLE IF NOT EXISTS mcp_working_context (
  scope TEXT PRIMARY KEY,
  objective TEXT NOT NULL DEFAULT '',
  facts TEXT NOT NULL DEFAULT '[]',
  files TEXT NOT NULL DEFAULT '[]',
  symbols TEXT NOT NULL DEFAULT '[]',
  decisions TEXT NOT NULL DEFAULT '[]',
  open_questions TEXT NOT NULL DEFAULT '[]',
  content_hash TEXT NOT NULL,
  index_fingerprint TEXT NOT NULL DEFAULT '',
  updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS ax_durable_scope (
  project TEXT NOT NULL,
  session TEXT NOT NULL,
  conversation TEXT NOT NULL,
  PRIMARY KEY (project, session)
);
CREATE INDEX IF NOT EXISTS idx_ax_durable_scope_conv ON ax_durable_scope(conversation, project, session);

CREATE TABLE IF NOT EXISTS ax_durable_conversation (
  id TEXT PRIMARY KEY,
  parent_id TEXT,
  fork_entry INTEGER,
  created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS ax_durable_entry (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  conversation_id TEXT NOT NULL,
  kind TEXT NOT NULL,
  body TEXT NOT NULL,
  head INTEGER,
  created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_ax_durable_entry_conv ON ax_durable_entry(conversation_id, id);

CREATE TABLE IF NOT EXISTS ax_durable_document (
  conversation_id TEXT NOT NULL,
  kind TEXT NOT NULL,
  body TEXT NOT NULL,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (conversation_id, kind)
);

CREATE TABLE IF NOT EXISTS ax_durable_task (
  id TEXT PRIMARY KEY,
  conversation_id TEXT NOT NULL,
  kind TEXT NOT NULL,
  status TEXT NOT NULL,
  phase TEXT NOT NULL,
  checkpoint TEXT NOT NULL,
  result TEXT,
  updated_at INTEGER NOT NULL
);

-- Work tracker entities (pull requests, work items): each owns one durable
-- conversation that holds its snapshot document and its events.
CREATE TABLE IF NOT EXISTS ax_durable_entity (
  project TEXT NOT NULL,
  key TEXT NOT NULL,
  kind TEXT NOT NULL,
  conversation TEXT NOT NULL,
  fetched_ms INTEGER NOT NULL DEFAULT 0,
  source_updated TEXT,
  updated_ms INTEGER NOT NULL,
  events INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (project, key)
);
CREATE INDEX IF NOT EXISTS idx_ax_durable_entity_kind ON ax_durable_entity(project, kind, fetched_ms);
CREATE INDEX IF NOT EXISTS idx_ax_durable_entity_conv ON ax_durable_entity(conversation);

CREATE TABLE IF NOT EXISTS ax_durable_hook (
  conversation_id TEXT NOT NULL,
  event TEXT NOT NULL,
  name TEXT NOT NULL,
  PRIMARY KEY (conversation_id, event, name)
);

CREATE TABLE IF NOT EXISTS agent_session_log (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  agent TEXT NOT NULL,
  session_id TEXT NOT NULL,
  read_calls INTEGER NOT NULL DEFAULT 0,
  grep_calls INTEGER NOT NULL DEFAULT 0,
  ax_calls INTEGER NOT NULL DEFAULT 0,
  session_input_tokens INTEGER,
  session_output_tokens INTEGER,
  cache_read_tokens INTEGER,
  cache_write_tokens INTEGER,
  model TEXT,
  source_mtime INTEGER NOT NULL,
  started_at INTEGER,
  ended_at INTEGER,
  UNIQUE(agent, session_id)
);

CREATE TABLE IF NOT EXISTS agent_usage_event (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  agent TEXT NOT NULL,
  session_id TEXT NOT NULL,
  turn_id TEXT NOT NULL DEFAULT '',
  project TEXT,
  provider TEXT,
  model TEXT,
  input_tokens INTEGER,
  output_tokens INTEGER,
  cache_read_tokens INTEGER,
  cache_write_tokens INTEGER,
  confidence TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  replica_origin TEXT,
  UNIQUE(agent, session_id, turn_id)
);
CREATE INDEX IF NOT EXISTS idx_agent_usage_event_created ON agent_usage_event(created_at);

CREATE TABLE IF NOT EXISTS ax_activity_event (
  event_id TEXT PRIMARY KEY,
  idempotency_key TEXT NOT NULL,
  schema_version INTEGER NOT NULL DEFAULT 1,
  timestamp_ms INTEGER NOT NULL,
  source TEXT NOT NULL,
  agent TEXT,
  project_id TEXT NOT NULL,
  session_id TEXT,
  turn_id TEXT,
  parent_event_id TEXT,
  operation TEXT NOT NULL,
  status TEXT NOT NULL,
  duration_ms INTEGER,
  summary TEXT NOT NULL,
  files_json TEXT NOT NULL DEFAULT '[]',
  symbols_json TEXT NOT NULL DEFAULT '[]',
  commit_ids_json TEXT NOT NULL DEFAULT '[]',
  token_input INTEGER,
  token_output INTEGER,
  token_provenance TEXT NOT NULL DEFAULT 'unknown',
  error TEXT,
  UNIQUE(project_id, idempotency_key)
);
CREATE INDEX IF NOT EXISTS idx_ax_activity_project_ts
  ON ax_activity_event(project_id, timestamp_ms DESC);
CREATE INDEX IF NOT EXISTS idx_ax_activity_session
  ON ax_activity_event(session_id, timestamp_ms DESC);
CREATE INDEX IF NOT EXISTS idx_ax_activity_source
  ON ax_activity_event(source, timestamp_ms DESC);

-- The session registry (session_registry.rs). Retention never prunes these tables.
CREATE TABLE IF NOT EXISTS ax_session (
  project_id TEXT NOT NULL,
  session_id TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'active',
  source TEXT NOT NULL DEFAULT 'cli',
  agent TEXT,
  external_chat_id TEXT,
  title TEXT,
  spec_id TEXT,
  plan_id TEXT,
  parent_session_id TEXT,
  origin TEXT NOT NULL DEFAULT 'registered',
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL,
  completed_at_ms INTEGER,
  PRIMARY KEY (project_id, session_id)
);
CREATE INDEX IF NOT EXISTS idx_ax_session_updated
  ON ax_session(project_id, updated_at_ms DESC);
-- Call log rows name a session without its project, so the Usage summary looks up
-- each call's agent and title by session_id alone.
CREATE INDEX IF NOT EXISTS idx_ax_session_session
  ON ax_session(session_id);
CREATE TABLE IF NOT EXISTS rule_violation (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  project TEXT NOT NULL,
  rule TEXT NOT NULL,
  agent TEXT NOT NULL DEFAULT '',
  session_id TEXT NOT NULL DEFAULT '',
  turn_id TEXT NOT NULL DEFAULT '',
  hits INTEGER NOT NULL DEFAULT 0,
  violations INTEGER NOT NULL,
  sample TEXT NOT NULL DEFAULT '',
  created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_rule_violation_project ON rule_violation(project, rule, created_at);

-- Sessions deleted on purpose (`ax sessions delete`). Registering, importing,
-- listing and doctor skip these ids, so activity, turn memories or the next call
-- of the chat cannot bring the session back. `ax sessions undelete` removes the row.
CREATE TABLE IF NOT EXISTS ax_session_deleted (
  project_id TEXT NOT NULL,
  session_id TEXT NOT NULL,
  deleted_at_ms INTEGER NOT NULL,
  PRIMARY KEY (project_id, session_id)
);

CREATE TABLE IF NOT EXISTS ax_session_turn (
  project_id TEXT NOT NULL,
  session_id TEXT NOT NULL,
  turn_id TEXT NOT NULL,
  seq INTEGER NOT NULL,
  state TEXT NOT NULL,
  prompt_summary TEXT NOT NULL DEFAULT '',
  agent_turn_id TEXT,
  memory_id TEXT,
  source TEXT NOT NULL DEFAULT 'cli',
  origin TEXT NOT NULL DEFAULT 'registered',
  started_at_ms INTEGER NOT NULL,
  ended_at_ms INTEGER,
  updated_at_ms INTEGER NOT NULL,
  PRIMARY KEY (project_id, session_id, turn_id)
);
CREATE INDEX IF NOT EXISTS idx_ax_session_turn_seq
  ON ax_session_turn(project_id, session_id, seq);

-- Plan limits as Claude Code reports them to `ax statusline`: one row per
-- window (`seven_day`, `five_hour`, ...) per snapshot.
CREATE TABLE IF NOT EXISTS claude_plan_limit (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  captured_at_ms INTEGER NOT NULL,
  window TEXT NOT NULL,
  used_percentage REAL NOT NULL,
  resets_at_ms INTEGER,
  session_id TEXT,
  model_id TEXT,
  model_name TEXT,
  claude_version TEXT,
  context_percentage REAL
);
CREATE INDEX IF NOT EXISTS idx_claude_plan_limit_window ON claude_plan_limit(window, captured_at_ms);

-- Plan quotas of other coding-agent vendors (GitHub Copilot, ...), as the
-- vendor reports them: one row per quota per snapshot.
CREATE TABLE IF NOT EXISTS vendor_quota (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  captured_at_ms INTEGER NOT NULL,
  vendor TEXT NOT NULL,
  plan TEXT,
  quota TEXT NOT NULL,
  used_percentage REAL,
  entitlement REAL,
  remaining REAL,
  unlimited INTEGER NOT NULL DEFAULT 0,
  resets_at_ms INTEGER
);
CREATE INDEX IF NOT EXISTS idx_vendor_quota ON vendor_quota(vendor, quota, captured_at_ms);

-- One row per `ax sessions repair` run that changed something.
CREATE TABLE IF NOT EXISTS ax_session_migration (
  project_id TEXT NOT NULL,
  run_id TEXT NOT NULL,
  version INTEGER NOT NULL,
  started_at_ms INTEGER NOT NULL,
  finished_at_ms INTEGER NOT NULL,
  backup_path TEXT,
  report_json TEXT NOT NULL,
  PRIMARY KEY (project_id, run_id)
);

-- In a project's `.ax/history.db`: when its rows were copied out of the home
-- store, and when the home copies were removed (project_store.rs).
CREATE TABLE IF NOT EXISTS ax_history_migration (
  id TEXT PRIMARY KEY,
  source_path TEXT NOT NULL,
  copied_at_ms INTEGER NOT NULL,
  copied_rows INTEGER NOT NULL DEFAULT 0,
  cleaned_at_ms INTEGER
);

-- In the home store: claude.ai conversations about ax that name no project,
-- until someone assigns them to one (claude_ai_import.rs).
CREATE TABLE IF NOT EXISTS ax_import_unassigned (
  conversation_uuid TEXT PRIMARY KEY,
  source TEXT NOT NULL,
  title TEXT NOT NULL DEFAULT '',
  created_at_ms INTEGER,
  turns INTEGER NOT NULL DEFAULT 0,
  body_json TEXT NOT NULL,
  imported_at_ms INTEGER NOT NULL
);

-- In the home store: one row per vendor chat session the chat import read
-- (chat_sources/ledger.rs), so a second run adds only new chats and turns.
CREATE TABLE IF NOT EXISTS ax_chat_import_ledger (
  source TEXT NOT NULL,
  external_session_id TEXT NOT NULL,
  source_path TEXT NOT NULL DEFAULT '',
  project_id TEXT,
  last_turn_key TEXT,
  last_turn_at_ms INTEGER,
  turn_count INTEGER NOT NULL DEFAULT 0,
  content_hash TEXT,
  file_mtime INTEGER,
  file_size INTEGER,
  imported_at_ms INTEGER NOT NULL,
  PRIMARY KEY (source, external_session_id)
);
-- One-time steps of the savings import that already ran (savings.rs), such as
-- reading Copilot sessions again once their tool calls are counted.
CREATE TABLE IF NOT EXISTS savings_import_marker (
  name TEXT PRIMARY KEY,
  done_at_ms INTEGER NOT NULL
);
-- When each vendor's chats were last imported. The row `*auto` throttles automatic runs.
CREATE TABLE IF NOT EXISTS ax_chat_import_run (
  vendor TEXT PRIMARY KEY,
  last_run_ms INTEGER NOT NULL
);

-- In the home store: projects whose history lives in their own `.ax/history.db`,
-- so features that span projects can find them.
CREATE TABLE IF NOT EXISTS ax_project_store (
  root TEXT PRIMARY KEY,
  history_path TEXT NOT NULL,
  first_opened_ms INTEGER NOT NULL,
  last_opened_ms INTEGER NOT NULL
);

-- File-token cache counters of every ax process, added up. Each process
-- keeps its cache in memory, so without this a server that never counts tokens
-- itself (the one AX Admin asks) always reported 0 hits and 0 misses.
CREATE TABLE IF NOT EXISTS file_token_cache_counters (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  hits INTEGER NOT NULL DEFAULT 0,
  misses INTEGER NOT NULL DEFAULT 0,
  evictions INTEGER NOT NULL DEFAULT 0,
  updated_at INTEGER NOT NULL
);

-- The score of a settled preflight call (preflight_quality.rs): its turn is
-- over and its transcript written, so the score no longer changes. The trend
-- reads these instead of scoring thousands of calls again on every load.
-- `version` is the scoring's version: rows of another version are scored again.
CREATE TABLE IF NOT EXISTS preflight_quality_score (
  call_id INTEGER PRIMARY KEY,
  project TEXT NOT NULL,
  at INTEGER NOT NULL,
  version INTEGER NOT NULL,
  row_json TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_preflight_quality_score ON preflight_quality_score(project, at);
";

const MIGRATION_DROP_TOKEN_USAGE: &str = "DROP TABLE IF EXISTS token_usage";

/// Additive columns for older databases. A "duplicate column name" failure is
/// expected and ignored; any other failure is an error.
const MIGRATION_ADD_COLUMNS: &[&str] = &[
    "ALTER TABLE preflight_quality_score ADD COLUMN items_json TEXT",
    "ALTER TABLE mcp_context_cache ADD COLUMN project TEXT",
    "ALTER TABLE mcp_call_log ADD COLUMN counterfactual_exact_files INTEGER",
    "ALTER TABLE agent_session_log ADD COLUMN session_output_tokens INTEGER",
    "ALTER TABLE agent_session_log ADD COLUMN model TEXT",
    "ALTER TABLE mcp_call_log ADD COLUMN response_preview TEXT",
    "ALTER TABLE mcp_call_log ADD COLUMN counterfactual_preview TEXT",
    "ALTER TABLE mcp_reuse_cache ADD COLUMN index_fingerprint TEXT NOT NULL DEFAULT ''",
    "ALTER TABLE agent_session_log ADD COLUMN cache_read_tokens INTEGER",
    "ALTER TABLE agent_session_log ADD COLUMN cache_write_tokens INTEGER",
    "ALTER TABLE model_price_daily ADD COLUMN cache_write_per_mtok REAL",
    "ALTER TABLE mcp_call_log ADD COLUMN replica_origin TEXT",
    "ALTER TABLE agent_usage_event ADD COLUMN replica_origin TEXT",
    "ALTER TABLE mcp_call_log ADD COLUMN transport TEXT NOT NULL DEFAULT 'mcp'",
    // Which project a session event belongs to, so a project lists its sessions by activity.
    "ALTER TABLE mcp_session_index ADD COLUMN project TEXT",
    "CREATE INDEX IF NOT EXISTS idx_mcp_session_index_project ON mcp_session_index(project, session_id)",
    // Linking older session events to a project looks up calls by tool and time.
    "CREATE INDEX IF NOT EXISTS idx_mcp_call_log_tool_time ON mcp_call_log(tool, created_at)",
    // The chat a call belongs to, so the call log and a session link to each other.
    "ALTER TABLE mcp_call_log ADD COLUMN session_id TEXT",
    "CREATE INDEX IF NOT EXISTS idx_mcp_call_log_session ON mcp_call_log(session_id, id)",
    // A call ax-admin or another ax part made: its answer never reached an agent's context.
    "ALTER TABLE mcp_call_log ADD COLUMN internal INTEGER NOT NULL DEFAULT 0",
    // What the caller sent with the call (arguments or command line), redacted and cut.
    "ALTER TABLE mcp_call_log ADD COLUMN request_preview TEXT",
    // The user prompt a call carries (preflight `prompt`, answer `question`, turn begin).
    "ALTER TABLE mcp_call_log ADD COLUMN prompt TEXT",
    // The earlier call a follow-up continues (a model-job preflight, an expand).
    "ALTER TABLE mcp_call_log ADD COLUMN origin_call_id INTEGER",
    "CREATE INDEX IF NOT EXISTS idx_mcp_call_log_origin ON mcp_call_log(origin_call_id)",
    // Share (0..1) of a preflight reply with no relation to the prompt.
    "ALTER TABLE mcp_call_log ADD COLUMN noise_ratio REAL",
    "ALTER TABLE ax_session_turn ADD COLUMN source_dir TEXT",
    // The call log is read a window at a time (offset and limit) and counted per project.
    "CREATE INDEX IF NOT EXISTS idx_mcp_call_log_project_id ON mcp_call_log(project, id)",
    // What a preflight reply injected, item by item: the Preflight quality page scores it.
    "ALTER TABLE mcp_call_log ADD COLUMN inject_items TEXT",
];

const PRICING_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS pricing_sync_meta (
  source TEXT PRIMARY KEY,
  last_attempt_at INTEGER,
  last_success_at INTEGER,
  last_success_date TEXT,
  status TEXT,
  error TEXT,
  models_count INTEGER
);

CREATE TABLE IF NOT EXISTS model_price_daily (
  date TEXT NOT NULL,
  source TEXT NOT NULL,
  model_id TEXT NOT NULL,
  display_name TEXT,
  provider TEXT,
  input_per_mtok REAL NOT NULL,
  output_per_mtok REAL NOT NULL,
  cache_read_per_mtok REAL,
  cache_write_per_mtok REAL,
  blended_3_to_1 REAL,
  context_length INTEGER,
  raw_json TEXT,
  PRIMARY KEY (date, source, model_id)
);
CREATE INDEX IF NOT EXISTS idx_model_price_daily_model ON model_price_daily(model_id, date);

CREATE TABLE IF NOT EXISTS model_benchmark_daily (
  date TEXT NOT NULL,
  source TEXT NOT NULL,
  model_id TEXT NOT NULL,
  display_name TEXT,
  intelligence REAL,
  coding REAL,
  agentic REAL,
  median_output_tps REAL,
  median_ttft_seconds REAL,
  PRIMARY KEY (date, source, model_id)
);

CREATE TABLE IF NOT EXISTS coding_agent_daily (
  date TEXT NOT NULL,
  agent TEXT NOT NULL,
  model TEXT,
  index_score REAL,
  cost_per_task REAL,
  time_per_task REAL,
  tokens_per_task REAL,
  raw_json TEXT,
  PRIMARY KEY (date, agent, model)
);
";

pub fn usage_db_path() -> PathBuf {
    if let Ok(path) = std::env::var("AX_USAGE_DB") {
        if !path.is_empty() {
            return PathBuf::from(path);
        }
    }
    ax_utils::paths::home_dir()
        .map(|h| h.join(".ax").join(USAGE_DB_FILENAME))
        .unwrap_or_else(|| PathBuf::from(".ax").join(USAGE_DB_FILENAME))
}

/// Fingerprint of the schema and migrations below, stored in
/// `PRAGMA user_version` once they have run. FNV-1a, so it is stable across
/// builds; any change to the DDL changes it and the schema runs again.
/// A trigram full-text index over chat entries: a search by words, or by part
/// of a word (a Dutch compound's stem), reads the index instead of every entry.
/// Triggers keep it in step; each statement runs on its own.
const CHAT_SEARCH_SCHEMA: &[&str] = &[
    "CREATE VIRTUAL TABLE IF NOT EXISTS ax_durable_entry_fts USING fts5(body, content='ax_durable_entry', content_rowid='id', tokenize='trigram')",
    "CREATE TRIGGER IF NOT EXISTS ax_durable_entry_fts_ai AFTER INSERT ON ax_durable_entry BEGIN INSERT INTO ax_durable_entry_fts(rowid, body) VALUES (new.id, new.body); END",
    "CREATE TRIGGER IF NOT EXISTS ax_durable_entry_fts_ad AFTER DELETE ON ax_durable_entry BEGIN INSERT INTO ax_durable_entry_fts(ax_durable_entry_fts, rowid, body) VALUES ('delete', old.id, old.body); END",
    "CREATE TRIGGER IF NOT EXISTS ax_durable_entry_fts_au AFTER UPDATE OF body ON ax_durable_entry BEGIN INSERT INTO ax_durable_entry_fts(ax_durable_entry_fts, rowid, body) VALUES ('delete', old.id, old.body); INSERT INTO ax_durable_entry_fts(rowid, body) VALUES (new.id, new.body); END",
    "CREATE INDEX IF NOT EXISTS idx_ax_session_turn_started ON ax_session_turn(started_at_ms)",
];

fn schema_fingerprint() -> i32 {
    let mut hash: u32 = 0x811c_9dc5;
    let parts = [
        SCHEMA,
        PRICING_SCHEMA,
        crate::history_use::HISTORY_USE_SCHEMA,
        MIGRATION_DROP_TOKEN_USAGE,
    ]
    .into_iter()
    .chain(MIGRATION_ADD_COLUMNS.iter().copied())
    .chain(CHAT_SEARCH_SCHEMA.iter().copied())
    .chain(crate::project_key::MIGRATION_PROJECT_KEYS.iter().copied())
    .chain(crate::bridge::store::SCHEMA.iter().copied());
    for part in parts {
        for byte in part.bytes().chain(std::iter::once(0)) {
            hash ^= u32::from(byte);
            hash = hash.wrapping_mul(0x0100_0193);
        }
    }
    // Keep it positive and non-zero: 0 is a fresh database.
    ((hash & 0x7fff_ffff) | 1) as i32
}

/// Identity of the database file a cached pool was opened on, so a file that
/// was deleted or replaced at the same path gets a new pool.
#[derive(Clone, Copy, PartialEq, Eq)]
struct FileId {
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
}

fn file_id(path: &std::path::Path) -> Option<FileId> {
    let meta = std::fs::metadata(path).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(FileId {
            dev: meta.dev(),
            ino: meta.ino(),
        })
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        Some(FileId {})
    }
}

type PoolCache = std::collections::HashMap<PathBuf, (SqlitePool, FileId)>;

fn pool_cache() -> &'static tokio::sync::Mutex<PoolCache> {
    static CACHE: std::sync::OnceLock<tokio::sync::Mutex<PoolCache>> = std::sync::OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// The shared pool for the usage database at [`usage_db_path`]. One pool is
/// kept per path for the life of the process, so callers get a clone instead of
/// opening new connections each time. A closed pool, or a file that was removed
/// or replaced, is opened again.
pub async fn open_pool() -> Result<SqlitePool, AxError> {
    cached_pool(usage_db_path()).await
}

/// The shared pool for the database at `path`, opened (and its schema run) once
/// per process. See [`open_pool`].
pub(crate) async fn cached_pool(path: PathBuf) -> Result<SqlitePool, AxError> {
    let mut cache = pool_cache().lock().await;
    if let Some((pool, id)) = cache.get(&path) {
        if !pool.is_closed() && file_id(&path) == Some(*id) {
            return Ok(pool.clone());
        }
        let (stale, _) = cache.remove(&path).expect("cached pool");
        // Close in the background: `close` waits for every checked-out
        // connection, and waiting here would hold the cache lock for every
        // other caller (or deadlock a caller that holds one of them).
        tokio::spawn(async move { stale.close().await });
    }
    let pool = open_pool_at(&path).await?;
    if let Some(id) = file_id(&path) {
        cache.insert(path, (pool.clone(), id));
    }
    Ok(pool)
}

/// How long a statement waits for another writer, and a caller waits for a
/// free connection, before failing. The usage database serves interactive
/// tool calls, so a contended file fails fast instead of stalling a call.
/// `AX_USAGE_DB_BUSY_TIMEOUT_SECS` overrides it (whole seconds, 1 to 600).
fn usage_db_wait() -> std::time::Duration {
    let secs = std::env::var("AX_USAGE_DB_BUSY_TIMEOUT_SECS")
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .map_or(10, |secs| secs.clamp(1, 600));
    std::time::Duration::from_secs(secs)
}

pub(crate) async fn open_pool_at(path: &std::path::Path) -> Result<SqlitePool, AxError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| AxError::Database(DatabaseError::new(e.to_string())))?;
    }

    let wait = usage_db_wait();
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .busy_timeout(wait)
        .disable_statement_logging();

    let pool = SqlitePoolOptions::new()
        .max_connections(3)
        .acquire_timeout(wait)
        .after_connect(move |conn, _meta| {
            Box::pin(async move {
                // Safe: integer milliseconds.
                sqlx::query(sqlx::AssertSqlSafe(format!(
                    "PRAGMA busy_timeout = {}",
                    wait.as_millis()
                )))
                .execute(&mut *conn)
                .await?;
                Ok(())
            })
        })
        .connect_with(options)
        .await
        .map_err(|e| AxError::Database(DatabaseError::new(e.to_string())))?;

    // The schema has already run on this file: skip the DDL so every open
    // is one read instead of dozens of statements.
    let fingerprint = schema_fingerprint();
    let current: (i32,) = sqlx::query_as("PRAGMA user_version")
        .fetch_one(&pool)
        .await
        .map_err(|e| AxError::Database(DatabaseError::new(format!("usage schema: {e}"))))?;
    if current.0 == fingerprint {
        return Ok(pool);
    }

    sqlx::query(MIGRATION_DROP_TOKEN_USAGE)
        .execute(&pool)
        .await
        .map_err(|e| AxError::Database(DatabaseError::new(format!("usage migration: {e}"))))?;

    for stmt in SCHEMA.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        sqlx::query(stmt)
            .execute(&pool)
            .await
            .map_err(|e| AxError::Database(DatabaseError::new(format!("usage schema: {e}"))))?;
    }

    for stmt in PRICING_SCHEMA
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        sqlx::query(stmt)
            .execute(&pool)
            .await
            .map_err(|e| AxError::Database(DatabaseError::new(format!("pricing schema: {e}"))))?;
    }

    for stmt in crate::history_use::HISTORY_USE_SCHEMA
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        sqlx::query(stmt).execute(&pool).await.map_err(|e| {
            AxError::Database(DatabaseError::new(format!("history use schema: {e}")))
        })?;
    }

    for stmt in MIGRATION_ADD_COLUMNS {
        // "duplicate column name" is expected on already-migrated databases. Any
        // other failure (busy, read-only, disk full) leaves the column missing, so
        // it is returned and the schema version stays unstamped for a retry.
        if let Err(error) = sqlx::query(*stmt).execute(&pool).await {
            if !error.to_string().contains("duplicate column name") {
                return Err(AxError::Database(DatabaseError::new(format!(
                    "usage migration `{stmt}`: {error}"
                ))));
            }
        }
    }

    let had_index: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE name = 'ax_durable_entry_fts'",
    )
    .fetch_one(&pool)
    .await
    .unwrap_or(0);
    for stmt in CHAT_SEARCH_SCHEMA {
        sqlx::query(*stmt)
            .execute(&pool)
            .await
            .map_err(|e| AxError::Database(DatabaseError::new(format!("chat index: {e}"))))?;
    }
    if had_index == 0 {
        // Index the entries written before the index existed.
        sqlx::query("INSERT INTO ax_durable_entry_fts(ax_durable_entry_fts) VALUES ('rebuild')")
            .execute(&pool)
            .await
            .map_err(|e| AxError::Database(DatabaseError::new(format!("chat index: {e}"))))?;
    }

    // ax.bridge v2: messages and receipts between agents, append-only.
    for stmt in crate::bridge::store::SCHEMA {
        sqlx::query(*stmt)
            .execute(&pool)
            .await
            .map_err(|e| AxError::Database(DatabaseError::new(format!("bridge schema: {e}"))))?;
    }

    // One project key per project: rows written with a plain Windows path
    // (`C:\x`) join the verbatim form `project_scope` uses. Idempotent.
    for stmt in crate::project_key::MIGRATION_PROJECT_KEYS {
        sqlx::query(*stmt)
            .execute(&pool)
            .await
            .map_err(|e| AxError::Database(DatabaseError::new(format!("project keys: {e}"))))?;
    }

    // Safe: `fingerprint` is an `i32` hash.
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "PRAGMA user_version = {fingerprint}"
    )))
    .execute(&pool)
    .await
    .map_err(|e| AxError::Database(DatabaseError::new(format!("usage schema: {e}"))))?;

    Ok(pool)
}

/// Tests that point `AX_USAGE_DB` at a temp file must hold this for the whole test.
/// The variable is process-global, so separate per-module locks still race.
#[cfg(test)]
pub(crate) static USAGE_ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Points `AX_USAGE_DB` at a database for one test, under [`USAGE_ENV_LOCK`].
///
/// Dropping it, also when the test panics, puts back the variable's previous
/// value and removes the temporary folder, so one failed assertion cannot
/// leave later tests pointed at a removed database.
#[cfg(test)]
pub(crate) struct UsageDbEnv {
    db: std::path::PathBuf,
    previous: Option<std::ffi::OsString>,
    _dir: Option<tempfile::TempDir>,
    _lock: tokio::sync::MutexGuard<'static, ()>,
}

#[cfg(test)]
impl UsageDbEnv {
    /// A fresh database in a new temporary folder.
    pub(crate) async fn new() -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let db = dir.path().join("usage.db");
        Self::set(db, Some(dir)).await
    }

    /// `AX_USAGE_DB` set to `db` as given; the caller owns that path.
    pub(crate) async fn at(db: std::path::PathBuf) -> Self {
        Self::set(db, None).await
    }

    async fn set(db: std::path::PathBuf, dir: Option<tempfile::TempDir>) -> Self {
        let lock = USAGE_ENV_LOCK.lock().await;
        let previous = std::env::var_os("AX_USAGE_DB");
        std::env::set_var("AX_USAGE_DB", &db);
        Self {
            db,
            previous,
            _dir: dir,
            _lock: lock,
        }
    }

    pub(crate) fn db(&self) -> &std::path::Path {
        &self.db
    }
}

#[cfg(test)]
impl Drop for UsageDbEnv {
    fn drop(&mut self) {
        match self.previous.take() {
            Some(value) => std::env::set_var("AX_USAGE_DB", value),
            None => std::env::remove_var("AX_USAGE_DB"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn usage_db_env_restores_the_variable_when_a_test_panics() {
        let before = {
            let _probe = USAGE_ENV_LOCK.lock().await;
            std::env::var_os("AX_USAGE_DB")
        };
        let failed = tokio::spawn(async {
            let env = UsageDbEnv::new().await;
            assert_eq!(
                std::env::var_os("AX_USAGE_DB").as_deref(),
                Some(env.db().as_os_str())
            );
            panic!("simulated failing assertion");
        })
        .await;
        assert!(failed.is_err());
        let _probe = USAGE_ENV_LOCK.lock().await;
        assert_eq!(std::env::var_os("AX_USAGE_DB"), before);
    }

    async fn index_exists(pool: &SqlitePool, name: &str) -> bool {
        let row: Option<(String,)> =
            sqlx::query_as("SELECT name FROM sqlite_master WHERE type = 'index' AND name = ?")
                .bind(name)
                .fetch_optional(pool)
                .await
                .unwrap();
        row.is_some()
    }

    #[tokio::test]
    async fn an_older_call_log_gains_the_prompt_origin_and_noise_columns() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("usage.db");
        {
            let options = SqliteConnectOptions::new()
                .filename(&path)
                .create_if_missing(true);
            let old = SqlitePool::connect_with(options).await.unwrap();
            sqlx::query(
                "CREATE TABLE mcp_call_log (id INTEGER PRIMARY KEY AUTOINCREMENT, tool TEXT NOT NULL,
                 project TEXT, response_chars INTEGER NOT NULL, response_tokens_est INTEGER NOT NULL,
                 ok INTEGER NOT NULL, created_at INTEGER NOT NULL)",
            )
            .execute(&old)
            .await
            .unwrap();
            sqlx::query("INSERT INTO mcp_call_log(tool,response_chars,response_tokens_est,ok,created_at) VALUES ('ax_preflight',1,1,1,1)")
                .execute(&old)
                .await
                .unwrap();
            old.close().await;
        }
        let pool = open_pool_at(&path).await.unwrap();
        let columns: Vec<(String,)> =
            sqlx::query_as("SELECT name FROM pragma_table_info('mcp_call_log')")
                .fetch_all(&pool)
                .await
                .unwrap();
        let names: Vec<&str> = columns.iter().map(|c| c.0.as_str()).collect();
        for column in ["prompt", "origin_call_id", "noise_ratio", "request_preview"] {
            assert!(names.contains(&column), "{column} missing in {names:?}");
        }
        assert!(index_exists(&pool, "idx_mcp_call_log_origin").await);
        // The old row stays, with the new columns empty.
        let row: (Option<String>, Option<i64>, Option<f64>) =
            sqlx::query_as("SELECT prompt, origin_call_id, noise_ratio FROM mcp_call_log")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(row, (None, None, None));
        pool.close().await;
    }

    #[tokio::test]
    async fn a_database_at_the_current_schema_is_opened_without_rerunning_the_schema() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("usage.db");
        let pool = open_pool_at(&path).await.unwrap();
        assert!(index_exists(&pool, "idx_mcp_call_log_tool").await);
        // A marker the schema would recreate: if the second open reran the
        // DDL, the index would be back.
        sqlx::query("DROP INDEX idx_mcp_call_log_tool")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
        let pool = open_pool_at(&path).await.unwrap();
        assert!(!index_exists(&pool, "idx_mcp_call_log_tool").await);
        pool.close().await;
    }

    #[tokio::test]
    async fn a_busy_database_fails_within_seconds_instead_of_minutes() {
        let dir = tempfile::tempdir().unwrap();
        let pool = open_pool_at(&dir.path().join("usage.db")).await.unwrap();
        let busy: (i64,) = sqlx::query_as("PRAGMA busy_timeout")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(busy.0 > 0 && busy.0 <= 10_000, "busy_timeout {} ms", busy.0);
        assert!(pool.options().get_acquire_timeout() <= std::time::Duration::from_secs(10));
        pool.close().await;
    }

    #[tokio::test]
    async fn open_pool_hands_out_one_shared_pool_per_path() {
        let _guard = USAGE_ENV_LOCK.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("usage.db");
        std::env::set_var("AX_USAGE_DB", &path);
        let first = open_pool().await.unwrap();
        let second = open_pool().await.unwrap();
        // Closing one handle closes the other only when they are the same pool.
        first.close().await;
        let shared = second.is_closed();
        // A closed pool is replaced by a working one.
        let third = open_pool().await.unwrap();
        let works = sqlx::query("SELECT 1").execute(&third).await.is_ok();
        std::env::remove_var("AX_USAGE_DB");
        assert!(shared, "each open_pool call built its own pool");
        assert!(works);
    }

    #[tokio::test]
    async fn open_pool_reopens_a_removed_database_file() {
        let _guard = USAGE_ENV_LOCK.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("usage.db");
        std::env::set_var("AX_USAGE_DB", &path);
        let first = open_pool().await.unwrap();
        sqlx::query("INSERT INTO mcp_call_log(tool,response_chars,response_tokens_est,ok,created_at) VALUES ('old',1,1,1,1)")
            .execute(&first)
            .await
            .unwrap();
        // On Unix the file is removed while the cached pool still has it open,
        // which is the case the file identity check catches. Windows cannot
        // delete a file that has an open handle, so there the pool is closed
        // first; the file is still removed and a fresh one must come back.
        #[cfg(unix)]
        drop(first);
        #[cfg(not(unix))]
        first.close().await;
        // After `close` the SQLite worker thread can hold the file a moment
        // longer, and Windows refuses to remove an open file: retry briefly.
        for _ in 0..100 {
            for suffix in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
            }
            if !path.exists() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert!(!path.exists(), "the database file was not removed");
        let second = open_pool().await.unwrap();
        let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mcp_call_log")
            .fetch_one(&second)
            .await
            .unwrap();
        std::env::remove_var("AX_USAGE_DB");
        assert_eq!(rows, 0);
        assert!(path.exists());
    }

    #[tokio::test]
    async fn open_pool_does_not_wait_for_a_stale_pool_to_drain() {
        let _guard = USAGE_ENV_LOCK.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("usage.db");
        std::env::set_var("AX_USAGE_DB", &path);
        let first = open_pool().await.unwrap();
        // Callers still hold connections from the old pool.
        let held = first.acquire().await.unwrap();
        let held2 = first.acquire().await.unwrap();
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
        let reopened = tokio::time::timeout(std::time::Duration::from_secs(5), open_pool()).await;
        drop(held);
        drop(held2);
        std::env::remove_var("AX_USAGE_DB");
        let second = reopened
            .expect("open_pool waited for the old pool to drain")
            .unwrap();
        assert!(sqlx::query("SELECT 1").execute(&second).await.is_ok());
    }

    #[test]
    fn a_shared_pool_keeps_working_in_a_later_runtime() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("usage.db");
        let run = |path: PathBuf| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(async move {
                    let _guard = USAGE_ENV_LOCK.lock().await;
                    std::env::set_var("AX_USAGE_DB", &path);
                    let pool = open_pool().await.unwrap();
                    sqlx::query("INSERT INTO mcp_call_log(tool,response_chars,response_tokens_est,ok,created_at) VALUES ('t',1,1,1,1)")
                        .execute(&pool)
                        .await
                        .unwrap();
                    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mcp_call_log")
                        .fetch_one(&pool)
                        .await
                        .unwrap();
                    std::env::remove_var("AX_USAGE_DB");
                    n
                })
        };
        assert_eq!(run(path.clone()), 1);
        assert_eq!(run(path), 2);
    }

    #[tokio::test]
    async fn verbatim_project_keys_are_migrated_once_and_idempotently() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("usage.db");
        let pool = open_pool_at(&path).await.unwrap();
        for project in [
            r"\\?\C:\dev\site",
            r"C:\dev\site",
            r"\\?\UNC\srv\share\x",
            r"\\srv\share\x",
            "/u/x",
        ] {
            sqlx::query("INSERT INTO mcp_call_log(tool,project,response_chars,response_tokens_est,ok,created_at) VALUES ('t',?,1,1,1,1)")
                .bind(project)
                .execute(&pool)
                .await
                .unwrap();
        }
        // An older database: the next open runs the migration.
        sqlx::query("PRAGMA user_version = 1")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
        let read = |pool: SqlitePool| async move {
            sqlx::query_scalar::<_, String>("SELECT project FROM mcp_call_log ORDER BY id")
                .fetch_all(&pool)
                .await
                .unwrap()
        };
        let want = vec![
            r"\\?\C:\dev\site".to_string(),
            r"\\?\C:\dev\site".to_string(),
            r"\\?\UNC\srv\share\x".to_string(),
            r"\\?\UNC\srv\share\x".to_string(),
            "/u/x".to_string(),
        ];
        let pool = open_pool_at(&path).await.unwrap();
        assert_eq!(read(pool.clone()).await, want);
        sqlx::query("PRAGMA user_version = 1")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
        let pool = open_pool_at(&path).await.unwrap();
        assert_eq!(read(pool).await, want, "a second run changes nothing");
    }

    #[tokio::test]
    async fn a_database_at_an_older_schema_is_migrated() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("usage.db");
        let pool = open_pool_at(&path).await.unwrap();
        sqlx::query("DROP INDEX idx_mcp_call_log_tool")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("PRAGMA user_version = 1")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
        let pool = open_pool_at(&path).await.unwrap();
        assert!(index_exists(&pool, "idx_mcp_call_log_tool").await);
        pool.close().await;
    }

    #[tokio::test]
    async fn a_failed_additive_migration_is_an_error_and_is_retried() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("usage.db");
        // A name the schema expects as a table, held by a view: `CREATE TABLE IF
        // NOT EXISTS` passes, but adding a column fails with an error that is not
        // "duplicate column name".
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect(&format!("sqlite://{}?mode=rwc", path.display()))
            .await
            .unwrap();
        sqlx::query("CREATE VIEW agent_session_log AS SELECT 1 AS id")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;

        let opened = open_pool_at(&path).await;
        assert!(opened.is_err(), "a failed ALTER TABLE was ignored");

        // The schema version is not stamped, so a later open tries again.
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect(&format!("sqlite://{}", path.display()))
            .await
            .unwrap();
        let version: (i32,) = sqlx::query_as("PRAGMA user_version")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_ne!(version.0, schema_fingerprint());
        pool.close().await;
    }

    #[tokio::test]
    async fn reopening_a_migrated_database_ignores_existing_columns() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("usage.db");
        let pool = open_pool_at(&path).await.unwrap();
        sqlx::query("PRAGMA user_version = 1")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
        // Every additive column already exists: the rerun must still succeed.
        let pool = open_pool_at(&path).await.unwrap();
        pool.close().await;
    }
}

#[cfg(test)]
mod schema_split_tests {
    use super::*;

    /// The schema runner splits on `;`. A `;` inside a `--` comment cuts a
    /// statement in two and every usage database open fails.
    #[test]
    fn no_schema_comment_holds_a_semicolon() {
        for schema in [SCHEMA, PRICING_SCHEMA] {
            for line in schema.lines() {
                if let Some(comment) = line.trim_start().strip_prefix("--") {
                    assert!(!comment.contains(';'), "`;` in schema comment: {line}");
                }
            }
        }
    }

    #[tokio::test]
    async fn a_fresh_usage_database_opens() {
        let dir = tempfile::tempdir().unwrap();
        let pool = open_pool_at(&dir.path().join("usage.db")).await.unwrap();
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM file_token_cache_counters")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(n, 0);
    }
}

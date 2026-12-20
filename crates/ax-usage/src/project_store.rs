//! Per-project history: `<project>/.ax/history.db`.
//!
//! Chats, sessions, turns, working notes, durable conversations, the context
//! cache, the reuse cache, activity and history use belong to one project and
//! one person, so they live in the project's git-ignored `.ax/` folder. The home
//! store (`~/.ax/usage.db`) keeps what is machine-wide (pricing, benchmarks,
//! agent usage, the tool call log, the session event index) and the history of
//! folders that are not ax projects.
//!
//! The first time a project's store is opened, that project's rows are copied
//! out of the home store in one transaction, a marker is written, and only after
//! that commit are the copies removed from home. A crash in between leaves the
//! marker without a cleanup time, and the next open finishes the job.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use ax_utils::errors::{AxError, DatabaseError};
use sqlx::{Connection, SqlitePool};

use crate::store::{cached_pool, open_pool, usage_db_path};

/// File name of a project's history store inside its `.ax/` folder.
pub const HISTORY_DB_FILENAME: &str = "history.db";

/// Marker id of the copy out of the home store.
const MIGRATION_ID: &str = "home-usage-v1";

fn db_err(context: &str, e: impl std::fmt::Display) -> AxError {
    AxError::Database(DatabaseError::new(format!("{context}: {e}")))
}

fn strip_verbatim(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) => PathBuf::from(rest),
        None => path.to_path_buf(),
    }
}

/// The folder of the home store (`~/.ax`, or the folder `AX_USAGE_DB` names).
fn home_store_dir() -> Option<PathBuf> {
    let db = usage_db_path();
    let dir = db.parent()?.to_path_buf();
    Some(dir.canonicalize().unwrap_or(dir))
}

/// The `.ax` folder of `root` when `root` is an ax project: the folder exists
/// (the same test the verbose log uses: ax never creates `.ax` in a folder that
/// is not a project) and it is not the home store's own folder.
pub fn project_ax_dir(root: &Path) -> Option<PathBuf> {
    let ax = strip_verbatim(root).join(".ax");
    if !ax.is_dir() {
        return None;
    }
    let canonical = ax.canonicalize().unwrap_or_else(|_| ax.clone());
    if home_store_dir().is_some_and(|home| home == canonical) {
        return None;
    }
    if let Some(home) = ax_utils::paths::home_dir() {
        let home_ax = home.join(".ax");
        if home_ax.canonicalize().unwrap_or(home_ax) == canonical {
            return None;
        }
    }
    Some(ax)
}

/// `<root>/.ax/history.db` when `root` is an ax project, else `None` (its
/// history stays in the home store).
pub fn history_db_path(root: &Path) -> Option<PathBuf> {
    project_ax_dir(root).map(|ax| ax.join(HISTORY_DB_FILENAME))
}

/// `<root>/.ax/history.db` when that store is in use for `root`: an ax project
/// with the per-project store on ([`project_store_enabled`]). `None` when the
/// project's history is in the home store.
pub fn active_store_path(root: &Path) -> Option<PathBuf> {
    if !project_store_enabled() {
        return None;
    }
    history_db_path(root)
}

/// Where backups of this project's history go: `<root>/.ax/backups`, or
/// `~/.ax/backups` for a folder that is not a project.
pub fn backups_dir(root: &Path) -> PathBuf {
    match active_store_path(root).and_then(|_| project_ax_dir(root)) {
        Some(ax) => ax.join("backups"),
        None => usage_db_path()
            .parent()
            .map(|p| p.join("backups"))
            .unwrap_or_else(|| PathBuf::from(".ax").join("backups")),
    }
}

/// The spellings a project's path was stored under: the canonical path (what
/// [`crate::project_scope`] writes), the path as given, and on macOS both sides
/// of the `/private` symlink.
pub(crate) fn path_variants(root: &Path) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |s: String| {
        let s = s.trim_end_matches('/').to_string();
        if !s.is_empty() && !out.contains(&s) {
            out.push(s);
        }
    };
    let given = strip_verbatim(root);
    let canonical = given.canonicalize().unwrap_or_else(|_| given.clone());
    for p in [&canonical, &given] {
        let text = p.to_string_lossy().into_owned();
        if let Some(rest) = text.strip_prefix("/private/") {
            push(format!("/{rest}"));
        } else if text.starts_with("/var/") || text.starts_with("/tmp/") {
            push(format!("/private{text}"));
        }
        push(text);
    }
    out
}

fn migrated() -> &'static tokio::sync::Mutex<HashSet<PathBuf>> {
    static DONE: std::sync::OnceLock<tokio::sync::Mutex<HashSet<PathBuf>>> =
        std::sync::OnceLock::new();
    DONE.get_or_init(Default::default)
}

/// Whether a project's history is kept in its own `.ax/history.db`.
///
/// Off by default: the home store (`~/.ax/usage.db`) holds every project's
/// sessions, turns and chats, and moving them is a migration that waits for
/// the owner's go-ahead. Until then every read and write uses the home store,
/// so nothing stored before disappears from Sessions, History, the Overview or
/// the usage figures. `AX_PROJECT_HISTORY_STORE=1` turns the per-project store
/// on (its own tests run with it on).
pub fn project_store_enabled() -> bool {
    if cfg!(test) {
        return !matches!(
            std::env::var("AX_PROJECT_HISTORY_STORE").as_deref(),
            Ok("0")
        );
    }
    std::env::var("AX_PROJECT_HISTORY_STORE").is_ok_and(|v| v == "1")
}

fn folded() -> &'static tokio::sync::Mutex<HashSet<PathBuf>> {
    static DONE: std::sync::OnceLock<tokio::sync::Mutex<HashSet<PathBuf>>> =
        std::sync::OnceLock::new();
    DONE.get_or_init(Default::default)
}

/// The history pool for `root`: the home store, unless the per-project store
/// is on ([`project_store_enabled`]); then the project's own `.ax/history.db`
/// when `root` is an ax project. One pool per file per process.
///
/// With the home store, rows an earlier build already wrote into the project's
/// `.ax/history.db` are copied into the home store once per process (never
/// twice, nothing removed on either side), so they stay readable.
pub async fn open_project_pool(root: &Path) -> Result<SqlitePool, AxError> {
    if !project_store_enabled() {
        let home = open_pool().await?;
        if let Some(path) = history_db_path(root).filter(|p| p.is_file()) {
            let mut done = folded().lock().await;
            if !done.contains(&path) {
                match fold_into_home(&home, root, &path).await {
                    Ok(rows) => {
                        if rows > 0 {
                            tracing::info!(
                                "ax: {rows} history row(s) of {} kept readable in the home store",
                                path.display()
                            );
                        }
                        done.insert(path);
                    }
                    Err(e) => tracing::warn!("ax: reading {}: {e}", path.display()),
                }
            }
        }
        return Ok(home);
    }
    let Some(path) = history_db_path(root) else {
        return open_pool().await;
    };
    let pool = cached_pool(path.clone()).await?;
    let mut done = migrated().lock().await;
    if !done.contains(&path) {
        // A failed move is retried on the next open; the project store works
        // meanwhile, and nothing was removed from home.
        match migrate_from_home(&pool, root, &path).await {
            Ok(()) => {
                done.insert(path);
            }
            Err(e) => tracing::warn!("ax: moving history into {}: {e}", path.display()),
        }
    }
    Ok(pool)
}

/// [`open_project_pool`] when a project is known, else the home store.
pub async fn open_history_pool(root: Option<&Path>) -> Result<SqlitePool, AxError> {
    match root {
        Some(root) => open_project_pool(root).await,
        None => open_pool().await,
    }
}

/// A table that moves, the rows of one project in it (`{s}` is the schema the
/// rows are read from, `?1` a JSON array of the project's path spellings), and
/// its key columns.
struct Moved {
    table: &'static str,
    filter: &'static str,
    key: &'static [&'static str],
}

const CONVERSATIONS: &str =
    "(conversation_id IN (SELECT conversation FROM {s}.ax_durable_scope WHERE project IN (SELECT value FROM json_each(?1)))
      OR conversation_id IN (SELECT conversation FROM {s}.ax_durable_entity WHERE project IN (SELECT value FROM json_each(?1))))";

/// Stands in for `ax_durable_entity` of a store that predates it: no rows.
const NO_ENTITIES: &str = "(SELECT NULL AS conversation, NULL AS project WHERE 0)";

/// In copy order; removal runs in reverse, so the durable scope that names a
/// project's conversations goes last.
const MOVED: &[Moved] = &[
    // Work tracker entities name their conversations, like the durable scope.
    Moved {
        table: "ax_durable_entity",
        filter: "project IN (SELECT value FROM json_each(?1))",
        key: &["project", "key"],
    },
    Moved {
        table: "ax_durable_scope",
        filter: "project IN (SELECT value FROM json_each(?1))",
        key: &["project", "session"],
    },
    Moved {
        table: "ax_durable_conversation",
        filter: "(id IN (SELECT conversation FROM {s}.ax_durable_scope WHERE project IN (SELECT value FROM json_each(?1)))
                  OR id IN (SELECT conversation FROM {s}.ax_durable_entity WHERE project IN (SELECT value FROM json_each(?1))))",
        key: &["id"],
    },
    Moved {
        table: "ax_durable_entry",
        filter: CONVERSATIONS,
        key: &["id"],
    },
    Moved {
        table: "ax_durable_document",
        filter: CONVERSATIONS,
        key: &["conversation_id", "kind"],
    },
    Moved {
        table: "ax_durable_task",
        filter: CONVERSATIONS,
        key: &["id"],
    },
    Moved {
        table: "ax_durable_hook",
        filter: CONVERSATIONS,
        key: &["conversation_id", "event", "name"],
    },
    Moved {
        table: "ax_session",
        filter: "project_id IN (SELECT value FROM json_each(?1))",
        key: &["project_id", "session_id"],
    },
    Moved {
        table: "ax_session_turn",
        filter: "project_id IN (SELECT value FROM json_each(?1))",
        key: &["project_id", "session_id", "turn_id"],
    },
    Moved {
        table: "ax_session_deleted",
        filter: "project_id IN (SELECT value FROM json_each(?1))",
        key: &["project_id", "session_id"],
    },
    Moved {
        table: "ax_session_migration",
        filter: "project_id IN (SELECT value FROM json_each(?1))",
        key: &["project_id", "run_id"],
    },
    Moved {
        table: "ax_activity_event",
        filter: "project_id IN (SELECT value FROM json_each(?1))",
        key: &["event_id"],
    },
    Moved {
        table: "ax_history_use",
        filter: "project_id IN (SELECT value FROM json_each(?1))",
        key: &["project_id", "kind", "item_id"],
    },
    Moved {
        table: "mcp_working_context",
        filter: "instr(scope, char(31)) > 0 AND substr(scope, instr(scope, char(31)) + 1) IN (SELECT value FROM json_each(?1))",
        key: &["scope"],
    },
    Moved {
        table: "mcp_context_cache",
        filter: "project IN (SELECT value FROM json_each(?1))",
        key: &["id"],
    },
];

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

async fn columns(
    conn: &mut sqlx::SqliteConnection,
    schema: &str,
    table: &str,
) -> Result<Vec<String>, AxError> {
    // Safe: schema and table come from the constants above.
    let rows: Vec<(i64, String, String, i64, Option<String>, i64)> = sqlx::query_as(
        sqlx::AssertSqlSafe(format!("PRAGMA {schema}.table_info({table})")),
    )
    .fetch_all(&mut *conn)
    .await
    .map_err(|e| db_err("history columns", e))?;
    Ok(rows.into_iter().map(|r| r.1).collect())
}

fn sql_path(path: &Path) -> String {
    path.to_string_lossy().replace('\'', "''")
}

async fn migrate_from_home(project: &SqlitePool, root: &Path, path: &Path) -> Result<(), AxError> {
    let marker: Option<(Option<i64>,)> =
        sqlx::query_as("SELECT cleaned_at_ms FROM ax_history_migration WHERE id = ?")
            .bind(MIGRATION_ID)
            .fetch_optional(project)
            .await
            .map_err(|e| db_err("history marker", e))?;
    let home_path = usage_db_path();
    let variants = serde_json::to_string(&path_variants(root)).unwrap_or_else(|_| "[]".into());
    if !matches!(marker, Some((Some(_),))) && home_path.is_file() {
        // The home schema must be current before its tables are read.
        let home = open_pool().await?;
        copy_rows(project, &home_path, &variants).await?;
        remove_copied(&home, path, &variants).await?;
        sqlx::query("UPDATE ax_history_migration SET cleaned_at_ms = ? WHERE id = ?")
            .bind(now_ms())
            .bind(MIGRATION_ID)
            .execute(project)
            .await
            .map_err(|e| db_err("history marker", e))?;
    } else if marker.is_none() {
        let at = now_ms();
        sqlx::query(
            "INSERT OR IGNORE INTO ax_history_migration (id, source_path, copied_at_ms, copied_rows, cleaned_at_ms)
             VALUES (?, ?, ?, 0, ?)",
        )
        .bind(MIGRATION_ID)
        .bind(home_path.to_string_lossy().into_owned())
        .bind(at)
        .bind(at)
        .execute(project)
        .await
        .map_err(|e| db_err("history marker", e))?;
    }
    register_project_store(root, path).await;
    Ok(())
}

/// Copies the rows a project's own store holds into the home store
/// (`INSERT OR IGNORE`: a row the home store has is left as it is). Neither
/// file loses a row. Returns the number of rows added.
async fn fold_into_home(
    home: &SqlitePool,
    root: &Path,
    project_path: &Path,
) -> Result<u64, AxError> {
    let variants = serde_json::to_string(&path_variants(root)).unwrap_or_else(|_| "[]".into());
    let mut conn = home
        .acquire()
        .await
        .map_err(|e| db_err("history read", e))?;
    // Safe: a file path with quotes doubled.
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "ATTACH DATABASE '{}' AS proj",
        sql_path(project_path)
    )))
    .execute(&mut *conn)
    .await
    .map_err(|e| db_err("history attach", e))?;
    let result = async {
        let mut tx = conn.begin().await.map_err(|e| db_err("history read", e))?;
        let mut rows: u64 = 0;
        let entity_table = !columns(&mut tx, "proj", "ax_durable_entity")
            .await?
            .is_empty();
        for moved in MOVED {
            // A cache is not history: the home store drops its old rows, and
            // copying them back made every command, `ax version` too, write
            // the same few rows again and report them.
            if moved.table == "mcp_context_cache" {
                continue;
            }
            let proj_cols = columns(&mut tx, "proj", moved.table).await?;
            if proj_cols.is_empty() {
                continue;
            }
            let main_cols = columns(&mut tx, "main", moved.table).await?;
            let cols: Vec<&String> = main_cols.iter().filter(|c| proj_cols.contains(c)).collect();
            if cols.is_empty() {
                continue;
            }
            let list = cols
                .iter()
                .map(|c| format!("\"{c}\""))
                .collect::<Vec<_>>()
                .join(", ");
            // A store written before the work tracker has no entity table.
            let filter = if entity_table {
                moved.filter.replace("{s}", "proj")
            } else {
                moved
                    .filter
                    .replace("{s}.ax_durable_entity", NO_ENTITIES)
                    .replace("{s}", "proj")
            };
            // Safe: names come from the schema, values are bound.
            let sql = format!(
                "INSERT OR IGNORE INTO main.{t} ({list}) SELECT {list} FROM proj.{t} WHERE {filter}",
                t = moved.table
            );
            rows += sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(&variants)
                .execute(&mut *tx)
                .await
                .map_err(|e| db_err(&format!("history read {}", moved.table), e))?
                .rows_affected();
        }
        tx.commit().await.map_err(|e| db_err("history read", e))?;
        Ok(rows)
    }
    .await;
    let _ = sqlx::query("DETACH DATABASE proj")
        .execute(&mut *conn)
        .await;
    result
}

/// Step one: copy the project's rows into its store, with the marker, in one
/// transaction. Running it again copies nothing twice.
async fn copy_rows(project: &SqlitePool, home_path: &Path, variants: &str) -> Result<(), AxError> {
    let mut conn = project
        .acquire()
        .await
        .map_err(|e| db_err("history copy", e))?;
    // Safe: a file path with quotes doubled.
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "ATTACH DATABASE '{}' AS home",
        sql_path(home_path)
    )))
    .execute(&mut *conn)
    .await
    .map_err(|e| db_err("history attach", e))?;
    let result = async {
        let mut tx = conn.begin().await.map_err(|e| db_err("history copy", e))?;
        let mut rows: u64 = 0;
        for moved in MOVED {
            let home_cols = columns(&mut tx, "home", moved.table).await?;
            if home_cols.is_empty() {
                continue;
            }
            let main_cols = columns(&mut tx, "main", moved.table).await?;
            let cols: Vec<&String> = main_cols.iter().filter(|c| home_cols.contains(c)).collect();
            let list = cols
                .iter()
                .map(|c| format!("\"{c}\""))
                .collect::<Vec<_>>()
                .join(", ");
            let filter = moved.filter.replace("{s}", "home");
            // Safe: names come from the schema, values are bound.
            let sql = format!(
                "INSERT OR IGNORE INTO main.{t} ({list}) SELECT {list} FROM home.{t} WHERE {filter}",
                t = moved.table
            );
            rows += sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(variants)
                .execute(&mut *tx)
                .await
                .map_err(|e| db_err(&format!("history copy {}", moved.table), e))?
                .rows_affected();
        }
        sqlx::query(
            "INSERT INTO ax_history_migration (id, source_path, copied_at_ms, copied_rows)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET copied_rows = copied_rows + excluded.copied_rows",
        )
        .bind(MIGRATION_ID)
        .bind(home_path.to_string_lossy().into_owned())
        .bind(now_ms())
        .bind(i64::try_from(rows).unwrap_or(i64::MAX))
        .execute(&mut *tx)
        .await
        .map_err(|e| db_err("history marker", e))?;
        if crash_after_copy() {
            tx.commit().await.map_err(|e| db_err("history copy", e))?;
            return Err(db_err("history copy", "simulated crash after copy"));
        }
        tx.commit().await.map_err(|e| db_err("history copy", e))
    }
    .await;
    let _ = sqlx::query("DETACH DATABASE home")
        .execute(&mut *conn)
        .await;
    result
}

/// Step two, after the copy committed: remove from the home store the rows the
/// project store now holds (a row written to home since the copy stays there).
async fn remove_copied(
    home: &SqlitePool,
    project_path: &Path,
    variants: &str,
) -> Result<(), AxError> {
    let mut conn = home
        .acquire()
        .await
        .map_err(|e| db_err("history cleanup", e))?;
    // Safe: a file path with quotes doubled.
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "ATTACH DATABASE '{}' AS proj",
        sql_path(project_path)
    )))
    .execute(&mut *conn)
    .await
    .map_err(|e| db_err("history attach", e))?;
    let result = async {
        let mut tx = conn.begin().await.map_err(|e| db_err("history cleanup", e))?;
        for moved in MOVED.iter().rev() {
            let filter = moved.filter.replace("{s}", "main");
            let same = moved
                .key
                .iter()
                .map(|k| format!("p.\"{k}\" = main.{t}.\"{k}\"", t = moved.table))
                .collect::<Vec<_>>()
                .join(" AND ");
            // Safe: names come from the constants, values are bound.
            let sql = format!(
                "DELETE FROM main.{t} WHERE {filter} AND EXISTS (SELECT 1 FROM proj.{t} p WHERE {same})",
                t = moved.table
            );
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(variants)
                .execute(&mut *tx)
                .await
                .map_err(|e| db_err(&format!("history cleanup {}", moved.table), e))?;
        }
        tx.commit().await.map_err(|e| db_err("history cleanup", e))
    }
    .await;
    let _ = sqlx::query("DETACH DATABASE proj")
        .execute(&mut *conn)
        .await;
    result
}

#[cfg(test)]
static CRASH_AFTER_COPY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn crash_after_copy() -> bool {
    #[cfg(test)]
    {
        CRASH_AFTER_COPY.swap(false, std::sync::atomic::Ordering::SeqCst)
    }
    #[cfg(not(test))]
    {
        false
    }
}

/// Records in the home store that `root` keeps its history in its own store.
async fn register_project_store(root: &Path, path: &Path) {
    let Ok(home) = open_pool().await else { return };
    let now = now_ms();
    let _ = sqlx::query(
        "INSERT INTO ax_project_store (root, history_path, first_opened_ms, last_opened_ms)
         VALUES (?1, ?2, ?3, ?3)
         ON CONFLICT(root) DO UPDATE SET history_path = excluded.history_path, last_opened_ms = excluded.last_opened_ms",
    )
    .bind(crate::context_cache::project_scope(root))
    .bind(path.to_string_lossy().into_owned())
    .bind(now)
    .execute(&home)
    .await;
}

/// Project roots this machine knows: those registered with their own history
/// store, and those the home store still has rows for. Only roots that are ax
/// projects today are returned, sorted.
pub async fn known_project_roots() -> Vec<PathBuf> {
    let Ok(home) = open_pool().await else {
        return Vec::new();
    };
    let names: Vec<String> = sqlx::query_scalar(
        "SELECT root FROM ax_project_store
         UNION SELECT project FROM ax_durable_scope WHERE project != ''
         UNION SELECT project_id FROM ax_session
         UNION SELECT project FROM mcp_call_log WHERE project IS NOT NULL AND project != ''",
    )
    .fetch_all(&home)
    .await
    .unwrap_or_default();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for name in names {
        let root = PathBuf::from(&name);
        if !root.is_absolute() || history_db_path(&root).is_none() {
            continue;
        }
        let key = crate::context_cache::project_scope(&root);
        if seen.insert(key.clone()) {
            out.push(PathBuf::from(key));
        }
    }
    out.sort();
    out
}

/// Every history store to read when a feature spans projects: the home store
/// first, then the store of each known project that already has one (none is
/// created here). Each comes with its project root (`None` for home).
pub async fn all_history_pools() -> Vec<(Option<PathBuf>, SqlitePool)> {
    let mut out = Vec::new();
    if let Ok(home) = open_pool().await {
        out.push((None, home));
    }
    if !project_store_enabled() {
        // Every project's history is in the home store; fold what an earlier
        // build wrote into a project's own store into it first.
        for root in known_project_roots().await {
            if history_db_path(&root).is_some_and(|p| p.is_file()) {
                let _ = open_project_pool(&root).await;
            }
        }
        return out;
    }
    for root in known_project_roots().await {
        if !history_db_path(&root).is_some_and(|p| p.is_file()) {
            continue;
        }
        if let Ok(pool) = open_project_pool(&root).await {
            out.push((Some(root), pool));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::UsageDbEnv;

    fn project(dir: &Path, name: &str) -> PathBuf {
        let root = dir.join(name);
        std::fs::create_dir_all(root.join(".ax")).unwrap();
        root.canonicalize().unwrap()
    }

    async fn seed_home(home: &SqlitePool, root: &Path, other: &Path) {
        for (p, tag) in [(root, "mine"), (other, "theirs")] {
            let scope = crate::context_cache::project_scope(p);
            sqlx::query("INSERT INTO ax_session (project_id, session_id, created_at_ms, updated_at_ms) VALUES (?, ?, 1, 1)")
                .bind(&scope).bind(format!("axs_{tag}")).execute(home).await.unwrap();
            sqlx::query(
                "INSERT INTO ax_durable_scope (project, session, conversation) VALUES (?, ?, ?)",
            )
            .bind(&scope)
            .bind(format!("axs_{tag}"))
            .bind(format!("conv_{tag}"))
            .execute(home)
            .await
            .unwrap();
            sqlx::query("INSERT INTO ax_durable_conversation (id, created_at) VALUES (?, 1)")
                .bind(format!("conv_{tag}"))
                .execute(home)
                .await
                .unwrap();
            sqlx::query("INSERT INTO ax_durable_entry (conversation_id, kind, body, created_at) VALUES (?, 'user', ?, 1)")
                .bind(format!("conv_{tag}")).bind(format!("hello from {tag}")).execute(home).await.unwrap();
            sqlx::query("INSERT INTO mcp_working_context (scope, content_hash, updated_at) VALUES (?, 'h', 1)")
                .bind(format!("axs_{tag}\u{1f}{}", p.display())).execute(home).await.unwrap();
            sqlx::query("INSERT INTO ax_activity_event (event_id, idempotency_key, timestamp_ms, source, project_id, operation, status, summary) VALUES (?, ?, 1, 'cli', ?, 'op', 'ok', 's')")
                .bind(format!("ev_{tag}")).bind(format!("k_{tag}")).bind(&scope).execute(home).await.unwrap();
        }
        // Not attributable to any project: stays at home.
        sqlx::query("INSERT INTO mcp_context_cache (id, tool, body, original_tokens, created_at, expires_at) VALUES ('cc_legacy', 't', 'b', 1, 1, 9999999999)")
            .execute(home).await.unwrap();
    }

    async fn count(pool: &SqlitePool, sql: &str) -> i64 {
        sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_string()))
            .fetch_one(pool)
            .await
            .unwrap()
    }

    async fn forget_process_state(path: &Path) {
        migrated().lock().await.remove(path);
    }

    #[tokio::test]
    async fn a_projects_rows_move_out_of_the_home_store_once() {
        let env = UsageDbEnv::new().await;
        let dir = tempfile::tempdir().unwrap();
        let root = project(dir.path(), "mine");
        let other = project(dir.path(), "theirs");
        let home = open_pool().await.unwrap();
        seed_home(&home, &root, &other).await;

        let pool = open_project_pool(&root).await.unwrap();
        let path = root.join(".ax").join(HISTORY_DB_FILENAME);
        assert!(path.is_file());
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM ax_session").await, 1);
        assert_eq!(
            count(&pool, "SELECT COUNT(*) FROM ax_durable_entry").await,
            1
        );
        assert_eq!(
            count(&pool, "SELECT COUNT(*) FROM mcp_working_context").await,
            1
        );
        assert_eq!(
            count(&pool, "SELECT COUNT(*) FROM ax_activity_event").await,
            1
        );
        // The chat search index holds the copied entry.
        assert_eq!(
            count(
                &pool,
                "SELECT COUNT(*) FROM ax_durable_entry_fts WHERE ax_durable_entry_fts MATCH 'mine'"
            )
            .await,
            1
        );
        // Home kept the other project and the unattributed row only.
        assert_eq!(count(&home, "SELECT COUNT(*) FROM ax_session").await, 1);
        assert_eq!(
            count(&home, "SELECT COUNT(*) FROM ax_durable_entry").await,
            1
        );
        assert_eq!(
            count(
                &home,
                "SELECT COUNT(*) FROM ax_durable_entry WHERE body LIKE '%theirs%'"
            )
            .await,
            1
        );
        assert_eq!(
            count(&home, "SELECT COUNT(*) FROM mcp_working_context").await,
            1
        );
        assert_eq!(
            count(&home, "SELECT COUNT(*) FROM mcp_context_cache").await,
            1
        );
        let cleaned: Option<i64> =
            sqlx::query_scalar("SELECT cleaned_at_ms FROM ax_history_migration")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(cleaned.is_some());

        // A second run (a new process) copies nothing twice.
        forget_process_state(&path).await;
        let again = open_project_pool(&root).await.unwrap();
        assert_eq!(count(&again, "SELECT COUNT(*) FROM ax_session").await, 1);
        assert_eq!(
            count(&again, "SELECT COUNT(*) FROM ax_durable_entry").await,
            1
        );
        assert_eq!(count(&home, "SELECT COUNT(*) FROM ax_session").await, 1);

        // The project is listed for features that span projects.
        assert!(known_project_roots().await.contains(&root));
        drop(env);
    }

    #[tokio::test]
    async fn a_crash_between_copy_and_cleanup_is_finished_on_the_next_open() {
        let _env = UsageDbEnv::new().await;
        let dir = tempfile::tempdir().unwrap();
        let root = project(dir.path(), "mine");
        let other = project(dir.path(), "theirs");
        let home = open_pool().await.unwrap();
        seed_home(&home, &root, &other).await;

        CRASH_AFTER_COPY.store(true, std::sync::atomic::Ordering::SeqCst);
        let pool = open_project_pool(&root).await.unwrap();
        // Copied and committed, home not cleaned yet.
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM ax_session").await, 1);
        assert_eq!(count(&home, "SELECT COUNT(*) FROM ax_session").await, 2);
        assert_eq!(
            count(
                &pool,
                "SELECT COUNT(*) FROM ax_history_migration WHERE cleaned_at_ms IS NULL"
            )
            .await,
            1
        );

        let pool = open_project_pool(&root).await.unwrap();
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM ax_session").await, 1);
        assert_eq!(
            count(&pool, "SELECT COUNT(*) FROM ax_durable_entry").await,
            1
        );
        assert_eq!(count(&home, "SELECT COUNT(*) FROM ax_session").await, 1);
        assert_eq!(
            count(&home, "SELECT COUNT(*) FROM ax_durable_entry").await,
            1
        );
        assert_eq!(
            count(
                &pool,
                "SELECT COUNT(*) FROM ax_history_migration WHERE cleaned_at_ms IS NOT NULL"
            )
            .await,
            1
        );
    }

    #[tokio::test]
    async fn a_folder_without_ax_keeps_using_the_home_store_and_gets_no_ax_folder() {
        let env = UsageDbEnv::new().await;
        let dir = tempfile::tempdir().unwrap();
        let plain = dir.path().join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        assert!(history_db_path(&plain).is_none());
        let pool = open_project_pool(&plain).await.unwrap();
        sqlx::query("INSERT INTO ax_session (project_id, session_id, created_at_ms, updated_at_ms) VALUES ('p', 'axs_x', 1, 1)")
            .execute(&pool).await.unwrap();
        let home = open_pool().await.unwrap();
        assert_eq!(count(&home, "SELECT COUNT(*) FROM ax_session").await, 1);
        assert!(!plain.join(".ax").exists());
        // The home store's own folder is never a project store.
        let home_root = env.db().parent().unwrap().parent().unwrap();
        std::fs::create_dir_all(home_root.join(".ax")).unwrap();
        std::env::set_var("AX_USAGE_DB", home_root.join(".ax").join("usage.db"));
        assert!(history_db_path(home_root).is_none());
        std::env::set_var("AX_USAGE_DB", env.db());
    }

    #[tokio::test]
    async fn chats_of_a_project_and_a_plain_folder_are_both_found_across_projects() {
        let _env = UsageDbEnv::new().await;
        let dir = tempfile::tempdir().unwrap();
        let root = project(dir.path(), "mine");
        let plain = dir.path().join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        let append =
            |body: &str| serde_json::json!({"action": "append", "kind": "user", "body": body});
        crate::durable::durable_project_apply(&root, "axs_a", &append("walnut in the project"))
            .await
            .unwrap();
        crate::durable::durable_project_apply(&plain, "axs_b", &append("walnut in a plain folder"))
            .await
            .unwrap();
        // The project's chat is in its own store, the folder's at home.
        let pool = open_project_pool(&root).await.unwrap();
        assert_eq!(
            count(&pool, "SELECT COUNT(*) FROM ax_durable_entry").await,
            1
        );
        let home = open_pool().await.unwrap();
        assert_eq!(
            count(&home, "SELECT COUNT(*) FROM ax_durable_entry").await,
            1
        );
        assert!(!plain.join(".ax").exists());

        let one = crate::durable::ConversationSearch {
            query: "walnut".into(),
            limit: 10,
            ..Default::default()
        };
        let mine = crate::durable::search_conversations(&root, &one)
            .await
            .unwrap();
        assert_eq!(mine.len(), 1);
        let every = crate::durable::ConversationSearch {
            all_projects: true,
            ..one
        };
        let all = crate::durable::search_conversations(&root, &every)
            .await
            .unwrap();
        assert_eq!(all.len(), 2, "{all:?}");

        // Session registry and the work overview read the project's store too.
        crate::session_registry::register_session(
            &root,
            crate::session_registry::RegisterSession {
                session_id: "axs_a".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let listed = crate::session_registry::list_sessions(&root, &Default::default())
            .await
            .unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(count(&home, "SELECT COUNT(*) FROM ax_session").await, 0);
    }

    #[test]
    fn path_variants_cover_both_sides_of_the_private_symlink() {
        let v = path_variants(Path::new("/var/folders/x/proj"));
        assert!(v.contains(&"/var/folders/x/proj".to_string()));
        assert!(v.contains(&"/private/var/folders/x/proj".to_string()));
    }
}

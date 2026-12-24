//! Opt-in retention for history ax otherwise keeps forever.
//!
//! By default nothing here deletes anything: activity events, durable
//! conversation entries and the dated MCP verbose log files are all kept.
//! A project turns retention on per kind in `.ax/ship.toml`:
//!
//! ```toml
//! [retention]
//! activity_days = 180           # ax_activity_event rows older than 180 days
//! activity_max_bytes = 50000000 # newest rows kept up to ~50 MB of text
//! durable_days = 365            # ax_durable_entry rows of this project
//! durable_max_bytes = 0         # 0 or missing = no limit
//! verbose_log_days = 30         # .ax/mcp-verbose-YYYY-MM-DD.log files
//! verbose_log_max_bytes = 0
//! call_log_days = 180           # mcp_call_log rows (default 180; 0 = keep all)
//! call_log_preview_days = 30    # their request and answer text (default 30; 0 = keep)
//! ```
//!
//! The MCP call log is the one kind with a default limit: it is written on
//! every tool call and was the largest table of `usage.db`. Its numbers stay
//! for `call_log_days`; the request and answer previews, most of its bytes,
//! are blanked after `call_log_preview_days`.
//!
//! A missing, zero or unreadable value means "keep everything" for that key;
//! the other keys still apply. Cleanup runs where the existing cache TTL
//! cleanup runs: when a row of that kind is written (activity, durable) and
//! when the verbose log rotates to a new day.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::NaiveDate;
use sqlx::SqlitePool;

const DAY_SECS: i64 = 24 * 60 * 60;
/// Database cleanup runs at most this often per project and kind, over all
/// ax processes, so a busy tool loop does not sum a project's rows on every
/// call. A prompt hook and a CLI call are a process each: counted per process
/// only, each of them cleaned up, 23 ms of a 45 ms hook (2026-12-24).
const DB_PRUNE_INTERVAL_SECS: i64 = 5 * 60;

/// A retention limit for one kind of history. `None` means no limit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RetentionLimit {
    /// Delete entries older than this many days.
    pub days: Option<u32>,
    /// Keep the newest entries up to this many bytes; delete older ones.
    pub max_bytes: Option<u64>,
}

impl RetentionLimit {
    pub fn is_unlimited(&self) -> bool {
        self.days.is_none() && self.max_bytes.is_none()
    }

    fn new(days: Option<u32>, max_bytes: Option<u64>) -> Self {
        Self {
            days: days.filter(|d| *d > 0),
            max_bytes: max_bytes.filter(|b| *b > 0),
        }
    }
}

/// The `[retention]` section of a project's `.ax/ship.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetentionSettings {
    pub activity: RetentionLimit,
    pub durable: RetentionLimit,
    pub verbose_log: RetentionLimit,
    /// Days a call log row is kept; `None` keeps them all.
    pub call_log_days: Option<u32>,
    /// Days a call log row keeps its request and answer text; `None` keeps it.
    pub call_log_preview_days: Option<u32>,
}

/// Defaults of the call log limits, used when ship.toml does not name them.
pub const CALL_LOG_DAYS: u32 = 180;
pub const CALL_LOG_PREVIEW_DAYS: u32 = 30;

impl Default for RetentionSettings {
    fn default() -> Self {
        Self {
            activity: RetentionLimit::default(),
            durable: RetentionLimit::default(),
            verbose_log: RetentionLimit::default(),
            call_log_days: Some(CALL_LOG_DAYS),
            call_log_preview_days: Some(CALL_LOG_PREVIEW_DAYS),
        }
    }
}

/// Parse the `[retention]` section from ship.toml text. Each key is read on
/// its own: a key whose value is not a non-negative whole number in range is
/// ignored with a warning and means no limit for that key only. Text that is
/// not TOML gives the default (keep everything), so a typo never deletes data.
pub fn parse_retention_settings(text: &str) -> RetentionSettings {
    let file = match text.parse::<toml::Table>() {
        Ok(file) => file,
        Err(err) => {
            tracing::warn!("ship.toml [retention] ignored, keeping all history: {err}");
            return RetentionSettings::default();
        }
    };
    let Some(section) = file.get("retention").and_then(toml::Value::as_table) else {
        return RetentionSettings::default();
    };
    let key = |name: &str| -> Option<i64> {
        let value = section.get(name)?;
        match value.as_integer().filter(|n| *n >= 0) {
            Some(n) => Some(n),
            None => {
                tracing::warn!("ship.toml [retention] {name} = {value} ignored: not a whole number of 0 or more");
                None
            }
        }
    };
    let days = |name: &str| key(name).and_then(|n| u32::try_from(n).ok());
    let bytes = |name: &str| key(name).and_then(|n| u64::try_from(n).ok());
    RetentionSettings {
        activity: RetentionLimit::new(days("activity_days"), bytes("activity_max_bytes")),
        durable: RetentionLimit::new(days("durable_days"), bytes("durable_max_bytes")),
        verbose_log: RetentionLimit::new(days("verbose_log_days"), bytes("verbose_log_max_bytes")),
        // A missing key takes the default; 0 keeps everything.
        call_log_days: days("call_log_days")
            .or(section
                .get("call_log_days")
                .map(|_| 0)
                .or(Some(CALL_LOG_DAYS)))
            .filter(|d| *d > 0),
        call_log_preview_days: days("call_log_preview_days")
            .or(section
                .get("call_log_preview_days")
                .map(|_| 0)
                .or(Some(CALL_LOG_PREVIEW_DAYS)))
            .filter(|d| *d > 0),
    }
}

/// Apply the call log limits of `project` (its root path, as the call log
/// stores it). Runs at most every few minutes per project in one process.
pub(crate) async fn maybe_prune_call_log(pool: &SqlitePool, project: &str) {
    let now_ms = chrono::Utc::now().timestamp_millis();
    if !db_prune_due("call_log", project, now_ms / 1000) {
        return;
    }
    let settings = read_retention_settings(Path::new(project));
    if let Err(err) = prune_call_log(pool, project, settings, now_ms).await {
        tracing::warn!("call log retention failed: {err}");
    }
}

/// Delete this project's call log rows older than `call_log_days` and blank
/// the text of rows older than `call_log_preview_days`. Returns rows touched.
pub(crate) async fn prune_call_log(
    pool: &SqlitePool,
    project: &str,
    settings: RetentionSettings,
    now_ms: i64,
) -> Result<u64, String> {
    let key = crate::project_key::project_key(project);
    let mut touched = 0;
    if let Some(days) = settings.call_log_days {
        touched += sqlx::query("DELETE FROM mcp_call_log WHERE project = ? AND created_at < ?")
            .bind(&key)
            .bind(now_ms - i64::from(days) * DAY_SECS * 1000)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?
            .rows_affected();
    }
    if let Some(days) = settings.call_log_preview_days {
        touched += sqlx::query(
            "UPDATE mcp_call_log
             SET response_preview = NULL, counterfactual_preview = NULL, request_preview = NULL
             WHERE project = ? AND created_at < ?
               AND (response_preview IS NOT NULL OR counterfactual_preview IS NOT NULL
                    OR request_preview IS NOT NULL)",
        )
        .bind(&key)
        .bind(now_ms - i64::from(days) * DAY_SECS * 1000)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?
        .rows_affected();
    }
    Ok(touched)
}

/// Retention settings for `project_root`; the default when ship.toml is missing.
pub fn read_retention_settings(project_root: &Path) -> RetentionSettings {
    match std::fs::read_to_string(project_root.join(".ax").join("ship.toml")) {
        Ok(text) => parse_retention_settings(&text),
        Err(_) => RetentionSettings::default(),
    }
}

/// True when a database prune for (`kind`, `project`) has not run within
/// [`DB_PRUNE_INTERVAL_SECS`], in this process or another; records `now_secs`
/// as the last run.
fn db_prune_due(kind: &str, project: &str, now_secs: i64) -> bool {
    static LAST: Mutex<Option<HashMap<(String, String), i64>>> = Mutex::new(None);
    let Ok(mut guard) = LAST.lock() else {
        return false;
    };
    let map = guard.get_or_insert_with(HashMap::new);
    let key = (kind.to_string(), project.to_string());
    if map
        .get(&key)
        .is_some_and(|last| now_secs - last < DB_PRUNE_INTERVAL_SECS)
    {
        return false;
    }
    // Unit tests share one process and no folder.
    if !cfg!(test) {
        let usage_db = crate::store::usage_db_path();
        if let Some(last) = usage_db
            .parent()
            .and_then(|dir| claim_prune(dir, kind, project, now_secs))
        {
            map.insert(key, last);
            return false;
        }
    }
    map.insert(key, now_secs);
    true
}

/// Where the time of the last prune of (`kind`, `project`) is kept for the
/// other ax processes: a file of its own beside the usage database.
fn prune_stamp(dir: &Path, kind: &str, project: &str) -> PathBuf {
    // FNV-1a: the same name for a project in every build.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in project.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    dir.join("retention").join(format!("{kind}-{hash:016x}"))
}

/// When another process pruned (`kind`, `project`) within
/// [`DB_PRUNE_INTERVAL_SECS`] before `now_secs`: that time, and nothing is
/// written. Else `None`, and `now_secs` is written as the last run. A stamp
/// that cannot be read or written makes the prune due, as it was without one.
fn claim_prune(dir: &Path, kind: &str, project: &str, now_secs: i64) -> Option<i64> {
    let path = prune_stamp(dir, kind, project);
    let last = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| text.trim().parse::<i64>().ok());
    if let Some(last) = last.filter(|last| (0..DB_PRUNE_INTERVAL_SECS).contains(&(now_secs - last)))
    {
        return Some(last);
    }
    if let Some(folder) = path.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let _ = std::fs::write(&path, now_secs.to_string());
    None
}

/// Size of one activity row's text columns, in bytes.
const ACTIVITY_ROW_BYTES: &str = "length(CAST(summary AS BLOB)) + length(CAST(operation AS BLOB))
     + length(CAST(files_json AS BLOB)) + length(CAST(symbols_json AS BLOB))
     + length(CAST(commit_ids_json AS BLOB)) + COALESCE(length(CAST(error AS BLOB)), 0)";

/// Delete this project's activity events past `limit`. Returns rows deleted.
///
/// The newest event, and the event `keep` (the one just written), are never
/// deleted, even when one alone is over the byte cap: a write must not remove
/// what it just stored.
pub(crate) async fn prune_activity(
    pool: &SqlitePool,
    project_id: &str,
    limit: RetentionLimit,
    now_ms: i64,
    keep: Option<&str>,
) -> Result<u64, String> {
    // An empty string never matches a minted event id.
    let keep = keep.unwrap_or("");
    let mut deleted = 0;
    if let Some(days) = limit.days {
        deleted += sqlx::query(
            "DELETE FROM ax_activity_event
             WHERE project_id = ? AND timestamp_ms < ? AND event_id <> ?",
        )
        .bind(project_id)
        .bind(now_ms - i64::from(days) * DAY_SECS * 1000)
        .bind(keep)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?
        .rows_affected();
    }
    if let Some(max_bytes) = limit.max_bytes {
        let sql = format!(
            "DELETE FROM ax_activity_event WHERE event_id IN (
               SELECT event_id FROM (
                 SELECT event_id,
                   SUM({ACTIVITY_ROW_BYTES}) OVER newest AS running,
                   ROW_NUMBER() OVER newest AS position
                 FROM ax_activity_event WHERE project_id = ?
                 WINDOW newest AS (
                   ORDER BY timestamp_ms DESC, event_id DESC ROWS UNBOUNDED PRECEDING
                 )
               ) WHERE running > ? AND position > 1 AND event_id <> ?
             )"
        );
        deleted += sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(project_id)
            .bind(i64::try_from(max_bytes).unwrap_or(i64::MAX))
            .bind(keep)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?
            .rows_affected();
    }
    Ok(deleted)
}

/// Delete durable conversation entries of this project's conversations past
/// `limit`. Legacy conversations without a project scope are never touched.
///
/// The newest entry is never deleted by the byte cap, even when it alone is
/// over the cap. `keep` names what the write just stored: every entry of that
/// conversation with an id above the given watermark (the written entry plus
/// any hook entries it fired). Neither cap deletes those, so the id a write
/// returns stays valid.
pub(crate) async fn prune_durable(
    pool: &SqlitePool,
    project: &str,
    limit: RetentionLimit,
    now_secs: i64,
    keep: Option<DurableKeep<'_>>,
) -> Result<u64, String> {
    // SCOPED and ACTIVITY_ROW_BYTES are literal SQL fragments; every value is bound,
    // so the queries below are wrapped in AssertSqlSafe.
    const SCOPED: &str =
        "conversation_id IN (SELECT conversation FROM ax_durable_scope WHERE project = ?)";
    // An empty conversation id never matches a real conversation.
    let (keep_conversation, keep_after) =
        keep.map_or(("", i64::MAX), |k| (k.conversation, k.after_id));
    let mut deleted = 0;
    if let Some(days) = limit.days {
        deleted += sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM ax_durable_entry WHERE {SCOPED} AND created_at < ?
               AND NOT (conversation_id = ? AND id > ?)"
        )))
        .bind(project)
        .bind(now_secs - i64::from(days) * DAY_SECS)
        .bind(keep_conversation)
        .bind(keep_after)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?
        .rows_affected();
    }
    if let Some(max_bytes) = limit.max_bytes {
        deleted += sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM ax_durable_entry WHERE id IN (
               SELECT id FROM (
                 SELECT id, conversation_id,
                   SUM(length(CAST(body AS BLOB))) OVER newest AS running,
                   ROW_NUMBER() OVER newest AS position
                 FROM ax_durable_entry WHERE {SCOPED}
                 WINDOW newest AS (ORDER BY id DESC ROWS UNBOUNDED PRECEDING)
               ) WHERE running > ? AND position > 1
                   AND NOT (conversation_id = ? AND id > ?)
             )"
        )))
        .bind(project)
        .bind(i64::try_from(max_bytes).unwrap_or(i64::MAX))
        .bind(keep_conversation)
        .bind(keep_after)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?
        .rows_affected();
    }
    Ok(deleted)
}

/// Apply the project's activity retention, at most once per interval.
/// `keep` is the event that was just written; it is never deleted.
pub(crate) async fn maybe_prune_activity(
    pool: &SqlitePool,
    root: &Path,
    project_id: &str,
    keep: &str,
) {
    let now_ms = chrono::Utc::now().timestamp_millis();
    if !db_prune_due("activity", project_id, now_ms / 1000) {
        return;
    }
    let limit = read_retention_settings(root).activity;
    if limit.is_unlimited() {
        return;
    }
    if let Err(err) = prune_activity(pool, project_id, limit, now_ms, Some(keep)).await {
        tracing::warn!("activity retention failed: {err}");
    }
}

/// What a durable write just stored: the entries of `conversation` with an
/// id above `after_id`. Retention never deletes them.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DurableKeep<'a> {
    pub conversation: &'a str,
    pub after_id: i64,
}

/// Apply the project's durable-entry retention, at most once per interval.
/// `keep` is what the write just stored; it is never deleted.
pub(crate) async fn maybe_prune_durable(pool: &SqlitePool, root: &Path, keep: DurableKeep<'_>) {
    let project = crate::context_cache::project_scope(root);
    let now_secs = chrono::Utc::now().timestamp();
    if !db_prune_due("durable", &project, now_secs) {
        return;
    }
    let limit = read_retention_settings(root).durable;
    if limit.is_unlimited() {
        return;
    }
    if let Err(err) = prune_durable(pool, &project, limit, now_secs, Some(keep)).await {
        tracing::warn!("durable retention failed: {err}");
    }
}

/// Delete dated verbose log files past `limit`. The file for `today` is never
/// deleted, and legacy undated files are left alone. Returns files deleted.
///
/// A file dated D is older than N days when D < today − N. For the byte cap
/// the newest files are kept until their total size passes the cap.
pub fn prune_verbose_logs(project_root: &Path, limit: RetentionLimit, today: NaiveDate) -> u64 {
    if limit.is_unlimited() {
        return 0;
    }
    let mut files: Vec<(NaiveDate, std::path::PathBuf)> =
        crate::mcp_verbose_log::list_dated_log_files(project_root)
            .into_iter()
            .filter(|(_, path)| {
                path.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(crate::mcp_verbose_log::DATED_LOG_PREFIX))
            })
            .collect();
    // Newest first, so the byte cap keeps the most recent history.
    files.sort_by(|a, b| b.cmp(a));
    let cutoff = limit
        .days
        .and_then(|d| today.checked_sub_days(chrono::Days::new(u64::from(d))));
    let mut kept_bytes = 0u64;
    let mut deleted = 0;
    for (day, path) in files {
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if day >= today {
            kept_bytes = kept_bytes.saturating_add(size);
            continue;
        }
        let too_old = cutoff.is_some_and(|c| day < c);
        let over_cap = limit
            .max_bytes
            .is_some_and(|cap| kept_bytes.saturating_add(size) > cap);
        if too_old || over_cap {
            if std::fs::remove_file(&path).is_ok() {
                deleted += 1;
            }
        } else {
            kept_bytes = kept_bytes.saturating_add(size);
        }
    }
    deleted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_keeps_everything() {
        assert_eq!(parse_retention_settings(""), RetentionSettings::default());
        assert!(RetentionSettings::default().activity.is_unlimited());
        assert!(RetentionSettings::default().durable.is_unlimited());
        assert!(RetentionSettings::default().verbose_log.is_unlimited());
    }

    #[test]
    fn parses_each_kind_and_treats_zero_as_unset() {
        let s = parse_retention_settings(
            "[ui]\ntimezone = \"UTC\"\n[retention]\nactivity_days = 90\nactivity_max_bytes = 0\n\
             durable_max_bytes = 1000\nverbose_log_days = 30\nverbose_log_max_bytes = 5000\n",
        );
        assert_eq!(s.activity, RetentionLimit::new(Some(90), None));
        assert_eq!(s.durable, RetentionLimit::new(None, Some(1000)));
        assert_eq!(s.verbose_log, RetentionLimit::new(Some(30), Some(5000)));
    }

    #[test]
    fn one_invalid_key_leaves_the_other_limits_in_place() {
        let s = parse_retention_settings(
            "[retention]\nactivity_days = \"soon\"\nactivity_max_bytes = 500\n\
             durable_days = -1\nverbose_log_days = 30\n",
        );
        assert_eq!(s.activity, RetentionLimit::new(None, Some(500)));
        assert!(s.durable.is_unlimited());
        assert_eq!(s.verbose_log, RetentionLimit::new(Some(30), None));
    }

    #[test]
    fn invalid_values_keep_everything() {
        let s = parse_retention_settings("[retention]\nactivity_days = \"soon\"\n");
        assert_eq!(s, RetentionSettings::default());
        let s = parse_retention_settings("[retention]\nactivity_days = -3\n");
        assert_eq!(s, RetentionSettings::default());
        let s = parse_retention_settings("not toml [[[");
        assert_eq!(s, RetentionSettings::default());
    }

    #[test]
    fn a_prune_another_process_ran_is_not_run_again() {
        let dir = tempfile::tempdir().unwrap();
        let (at, project) = (1_700_000_000, "/work/shop");
        // The first process prunes and leaves the time.
        assert_eq!(claim_prune(dir.path(), "call_log", project, at), None);
        // The next one, a hook a moment later, does not.
        assert_eq!(
            claim_prune(dir.path(), "call_log", project, at + 3),
            Some(at)
        );
        assert_eq!(
            claim_prune(
                dir.path(),
                "call_log",
                project,
                at + DB_PRUNE_INTERVAL_SECS - 1
            ),
            Some(at)
        );
        // Another kind and another project have their own time.
        assert_eq!(claim_prune(dir.path(), "durable", project, at + 3), None);
        assert_eq!(
            claim_prune(dir.path(), "call_log", "/work/other", at + 3),
            None
        );
        // After the interval it is due again, and the new time is kept.
        let later = at + DB_PRUNE_INTERVAL_SECS;
        assert_eq!(claim_prune(dir.path(), "call_log", project, later), None);
        assert_eq!(
            claim_prune(dir.path(), "call_log", project, later + 1),
            Some(later)
        );
    }

    #[test]
    fn a_prune_time_that_cannot_be_read_makes_the_prune_due() {
        let dir = tempfile::tempdir().unwrap();
        let (at, project) = (1_700_000_000, "/work/shop");
        let stamp = prune_stamp(dir.path(), "call_log", project);
        std::fs::create_dir_all(stamp.parent().unwrap()).unwrap();
        std::fs::write(&stamp, "not a time").unwrap();
        assert_eq!(claim_prune(dir.path(), "call_log", project, at), None);
        // A time after now (a clock set back) does not hold the prune off.
        std::fs::write(&stamp, (at + 1_000).to_string()).unwrap();
        assert_eq!(claim_prune(dir.path(), "call_log", project, at), None);
        assert_eq!(
            claim_prune(dir.path(), "call_log", project, at + 1),
            Some(at)
        );
    }

    #[test]
    fn db_prune_is_throttled_per_project_and_kind() {
        let project = format!("throttle-{}", std::process::id());
        assert!(db_prune_due("activity", &project, 1_000));
        assert!(!db_prune_due("activity", &project, 1_000 + 10));
        assert!(db_prune_due("durable", &project, 1_000 + 10));
        assert!(db_prune_due(
            "activity",
            &project,
            1_000 + DB_PRUNE_INTERVAL_SECS
        ));
    }

    async fn pool() -> (tempfile::TempDir, SqlitePool) {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::store::open_pool_at(&dir.path().join("usage.db"))
            .await
            .unwrap();
        (dir, pool)
    }

    async fn insert_activity(pool: &SqlitePool, project: &str, id: &str, ts: i64, summary: &str) {
        sqlx::query(
            "INSERT INTO ax_activity_event (event_id, idempotency_key, timestamp_ms, source,
               project_id, operation, status, summary)
             VALUES (?, ?, ?, 'cli', ?, 'op', 'success', ?)",
        )
        .bind(id)
        .bind(id)
        .bind(ts)
        .bind(project)
        .bind(summary)
        .execute(pool)
        .await
        .unwrap();
    }

    async fn activity_ids(pool: &SqlitePool) -> Vec<String> {
        sqlx::query_scalar("SELECT event_id FROM ax_activity_event ORDER BY event_id")
            .fetch_all(pool)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn activity_unlimited_deletes_nothing() {
        let (_dir, pool) = pool().await;
        insert_activity(&pool, "p", "a", 0, "ancient").await;
        let n = prune_activity(
            &pool,
            "p",
            RetentionLimit::default(),
            10 * DAY_SECS * 1000,
            None,
        )
        .await
        .unwrap();
        assert_eq!(n, 0);
        assert_eq!(activity_ids(&pool).await, ["a"]);
    }

    #[test]
    fn the_call_log_is_limited_by_default_and_zero_keeps_it() {
        let s = parse_retention_settings("");
        assert_eq!(s.call_log_days, Some(CALL_LOG_DAYS));
        assert_eq!(s.call_log_preview_days, Some(CALL_LOG_PREVIEW_DAYS));
        let s =
            parse_retention_settings("[retention]\ncall_log_days = 0\ncall_log_preview_days = 7\n");
        assert_eq!(s.call_log_days, None);
        assert_eq!(s.call_log_preview_days, Some(7));
        let s = parse_retention_settings("[retention]\ncall_log_days = \"soon\"\n");
        assert_eq!(
            s.call_log_days, None,
            "an unreadable value keeps everything"
        );
    }

    #[tokio::test]
    async fn the_call_log_drops_old_rows_and_old_text_of_this_project_only() {
        let (_dir, pool) = pool().await;
        let now = 400 * DAY_SECS * 1000;
        for (project, age_days) in [("p", 200), ("p", 40), ("p", 1), ("other", 200)] {
            sqlx::query(
                "INSERT INTO mcp_call_log (tool, project, response_chars, response_tokens_est, ok, created_at, response_preview, request_preview)
                 VALUES ('ax_explore', ?, 1, 1, 1, ?, 'answer', 'asked')",
            )
            .bind(project)
            .bind(now - age_days * DAY_SECS * 1000)
            .execute(&pool)
            .await
            .unwrap();
        }
        let n = prune_call_log(&pool, "p", parse_retention_settings(""), now)
            .await
            .unwrap();
        assert_eq!(n, 2, "one row deleted, one row blanked");
        let rows: Vec<(String, i64, Option<String>)> = sqlx::query_as(
            "SELECT project, created_at, response_preview FROM mcp_call_log ORDER BY project, created_at",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].0, "other");
        assert_eq!(rows[1].2, None, "40 days old: numbers kept, text gone");
        assert_eq!(rows[2].2.as_deref(), Some("answer"));
    }

    #[tokio::test]
    async fn activity_days_deletes_only_old_rows_of_this_project() {
        let (_dir, pool) = pool().await;
        let now = 100 * DAY_SECS * 1000;
        insert_activity(&pool, "p", "old", now - 31 * DAY_SECS * 1000, "x").await;
        insert_activity(&pool, "p", "new", now - 29 * DAY_SECS * 1000, "x").await;
        insert_activity(&pool, "other", "other-old", now - 31 * DAY_SECS * 1000, "x").await;
        let n = prune_activity(&pool, "p", RetentionLimit::new(Some(30), None), now, None)
            .await
            .unwrap();
        assert_eq!(n, 1);
        assert_eq!(activity_ids(&pool).await, ["new", "other-old"]);
    }

    #[tokio::test]
    async fn activity_byte_cap_keeps_the_newest_rows() {
        let (_dir, pool) = pool().await;
        // Each row: summary 100 bytes + "op" 2 + "[]" x3 6 = 108 bytes.
        let body = "s".repeat(100);
        for (i, id) in ["e1", "e2", "e3", "e4"].iter().enumerate() {
            insert_activity(&pool, "p", id, i as i64 * 1000, &body).await;
        }
        let n = prune_activity(
            &pool,
            "p",
            RetentionLimit::new(None, Some(250)),
            10_000,
            None,
        )
        .await
        .unwrap();
        assert_eq!(n, 2);
        assert_eq!(activity_ids(&pool).await, ["e3", "e4"]);
    }

    async fn insert_entry(pool: &SqlitePool, conversation: &str, body: &str, created_at: i64) {
        sqlx::query(
            "INSERT INTO ax_durable_entry (conversation_id, kind, body, created_at)
             VALUES (?, 'tool', ?, ?)",
        )
        .bind(conversation)
        .bind(body)
        .bind(created_at)
        .execute(pool)
        .await
        .unwrap();
    }

    async fn scope(pool: &SqlitePool, project: &str, conversation: &str) {
        sqlx::query(
            "INSERT INTO ax_durable_scope (project, session, conversation) VALUES (?, ?, ?)",
        )
        .bind(project)
        .bind(conversation)
        .bind(conversation)
        .execute(pool)
        .await
        .unwrap();
    }

    async fn entry_bodies(pool: &SqlitePool) -> Vec<String> {
        sqlx::query_scalar("SELECT body FROM ax_durable_entry ORDER BY id")
            .fetch_all(pool)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn durable_days_touches_only_this_projects_conversations() {
        let (_dir, pool) = pool().await;
        let now = 100 * DAY_SECS;
        scope(&pool, "p", "c1").await;
        scope(&pool, "other", "c2").await;
        insert_entry(&pool, "c1", "p-old", now - 10 * DAY_SECS).await;
        insert_entry(&pool, "c1", "p-new", now - DAY_SECS).await;
        insert_entry(&pool, "c2", "other-old", now - 10 * DAY_SECS).await;
        insert_entry(&pool, "legacy", "legacy-old", now - 10 * DAY_SECS).await;
        let n = prune_durable(&pool, "p", RetentionLimit::new(Some(7), None), now, None)
            .await
            .unwrap();
        assert_eq!(n, 1);
        assert_eq!(
            entry_bodies(&pool).await,
            ["p-new", "other-old", "legacy-old"]
        );
    }

    #[tokio::test]
    async fn durable_byte_cap_keeps_the_newest_entries() {
        let (_dir, pool) = pool().await;
        scope(&pool, "p", "c1").await;
        for body in ["aaaa", "bbbb", "cccc"] {
            insert_entry(&pool, "c1", body, 1).await;
        }
        let n = prune_durable(&pool, "p", RetentionLimit::new(None, Some(8)), 2, None)
            .await
            .unwrap();
        assert_eq!(n, 1);
        assert_eq!(entry_bodies(&pool).await, ["bbbb", "cccc"]);
    }

    #[tokio::test]
    async fn durable_byte_cap_keeps_the_newest_entry_even_when_it_alone_is_over() {
        let (_dir, pool) = pool().await;
        scope(&pool, "p", "c1").await;
        insert_entry(&pool, "c1", "old", 1).await;
        insert_entry(&pool, "c1", &"n".repeat(50), 1).await;
        let n = prune_durable(&pool, "p", RetentionLimit::new(None, Some(8)), 2, None)
            .await
            .unwrap();
        assert_eq!(n, 1);
        assert_eq!(entry_bodies(&pool).await, ["n".repeat(50)]);
    }

    #[tokio::test]
    async fn durable_caps_never_delete_the_entries_a_write_stored() {
        let (_dir, pool) = pool().await;
        scope(&pool, "p", "c1").await;
        insert_entry(&pool, "c1", "old", 1).await;
        // The write stored a large entry (id 2) and then a hook entry (id 3).
        insert_entry(&pool, "c1", &"w".repeat(50), 1).await;
        insert_entry(&pool, "c1", "hook", 1).await;
        let keep = DurableKeep {
            conversation: "c1",
            after_id: 1,
        };
        let n = prune_durable(
            &pool,
            "p",
            RetentionLimit::new(Some(1), Some(8)),
            10 * DAY_SECS,
            Some(keep),
        )
        .await
        .unwrap();
        assert_eq!(n, 1);
        assert_eq!(entry_bodies(&pool).await, ["w".repeat(50), "hook".into()]);
    }

    #[tokio::test]
    async fn activity_byte_cap_keeps_the_newest_row_even_when_it_alone_is_over() {
        let (_dir, pool) = pool().await;
        insert_activity(&pool, "p", "old", 0, "x").await;
        insert_activity(&pool, "p", "big", 1000, &"s".repeat(500)).await;
        let n = prune_activity(&pool, "p", RetentionLimit::new(None, Some(50)), 2000, None)
            .await
            .unwrap();
        assert_eq!(n, 1);
        assert_eq!(activity_ids(&pool).await, ["big"]);
    }

    fn day(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn write_log(root: &Path, date: &str, bytes: usize) {
        std::fs::write(
            root.join(".ax").join(format!("mcp-verbose-{date}.log")),
            "x".repeat(bytes),
        )
        .unwrap();
    }

    fn log_days(root: &Path) -> Vec<String> {
        crate::mcp_verbose_log::list_dated_log_files(root)
            .into_iter()
            .map(|(d, _)| d.to_string())
            .collect()
    }

    #[test]
    fn verbose_logs_unlimited_deletes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join(".ax")).unwrap();
        write_log(tmp.path(), "2020-01-01", 10);
        assert_eq!(
            prune_verbose_logs(tmp.path(), RetentionLimit::default(), day("2026-01-01")),
            0
        );
        assert_eq!(log_days(tmp.path()), ["2020-01-01"]);
    }

    #[test]
    fn verbose_log_days_deletes_files_dated_before_today_minus_n() {
        let tmp = tempfile::tempdir().unwrap();
        let ax = tmp.path().join(".ax");
        std::fs::create_dir_all(&ax).unwrap();
        for d in ["2026-01-01", "2026-01-08", "2026-01-09", "2026-01-10"] {
            write_log(tmp.path(), d, 10);
        }
        let deleted = prune_verbose_logs(
            tmp.path(),
            RetentionLimit::new(Some(2), None),
            day("2026-01-10"),
        );
        // 2026-01-10 minus 2 days is 2026-01-08: only files before it go.
        assert_eq!(deleted, 1);
        assert_eq!(
            log_days(tmp.path()),
            ["2026-01-08", "2026-01-09", "2026-01-10"]
        );
    }

    #[test]
    fn verbose_log_byte_cap_keeps_newest_files_and_never_today() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join(".ax")).unwrap();
        write_log(tmp.path(), "2026-01-07", 100);
        write_log(tmp.path(), "2026-01-08", 100);
        write_log(tmp.path(), "2026-01-09", 100);
        // Today alone is over the cap; it is still kept.
        write_log(tmp.path(), "2026-01-10", 500);
        let deleted = prune_verbose_logs(
            tmp.path(),
            RetentionLimit::new(None, Some(300)),
            day("2026-01-10"),
        );
        assert_eq!(deleted, 3);
        assert_eq!(log_days(tmp.path()), ["2026-01-10"]);

        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join(".ax")).unwrap();
        write_log(tmp.path(), "2026-01-08", 100);
        write_log(tmp.path(), "2026-01-09", 100);
        write_log(tmp.path(), "2026-01-10", 100);
        let deleted = prune_verbose_logs(
            tmp.path(),
            RetentionLimit::new(None, Some(250)),
            day("2026-01-10"),
        );
        assert_eq!(deleted, 1);
        assert_eq!(log_days(tmp.path()), ["2026-01-09", "2026-01-10"]);
    }

    #[test]
    fn verbose_log_retention_covers_replicated_dated_files() {
        let tmp = tempfile::tempdir().unwrap();
        let remote = tmp.path().join(".ax/server/replicated-logs/node1");
        std::fs::create_dir_all(&remote).unwrap();
        std::fs::write(remote.join("mcp-verbose-2020-01-01.log"), "old").unwrap();
        std::fs::write(remote.join("mcp-verbose-2026-01-10.log"), "new").unwrap();
        let deleted = prune_verbose_logs(
            tmp.path(),
            RetentionLimit::new(Some(7), None),
            day("2026-01-10"),
        );
        assert_eq!(deleted, 1);
        assert_eq!(log_days(tmp.path()), ["2026-01-10"]);
    }
}

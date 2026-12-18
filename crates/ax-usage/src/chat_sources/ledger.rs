//! `ax_chat_import_ledger`: one row per imported vendor session, in the home
//! store. A session whose file stamp and turn count are unchanged is not read
//! again; a changed one resumes after `last_turn_key` when the turns up to it
//! still hash to `content_hash`, and is checked turn by turn otherwise.

use sqlx::SqlitePool;

#[derive(Debug, Clone, Default, PartialEq, Eq, sqlx::FromRow)]
pub(crate) struct Row {
    pub source: String,
    pub external_session_id: String,
    pub source_path: String,
    pub project_id: Option<String>,
    pub last_turn_key: Option<String>,
    pub last_turn_at_ms: Option<i64>,
    pub turn_count: i64,
    pub content_hash: Option<String>,
    pub file_mtime: Option<i64>,
    pub file_size: Option<i64>,
    pub imported_at_ms: i64,
}

pub(crate) async fn get(pool: &SqlitePool, source: &str, external_id: &str) -> Option<Row> {
    sqlx::query_as::<_, Row>(
        "SELECT source, external_session_id, source_path, project_id, last_turn_key,
                last_turn_at_ms, turn_count, content_hash, file_mtime, file_size, imported_at_ms
         FROM ax_chat_import_ledger WHERE source = ?1 AND external_session_id = ?2",
    )
    .bind(source)
    .bind(external_id)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
}

pub(crate) async fn put(pool: &SqlitePool, row: &Row) -> Result<(), String> {
    sqlx::query(
        "INSERT INTO ax_chat_import_ledger
           (source, external_session_id, source_path, project_id, last_turn_key, last_turn_at_ms,
            turn_count, content_hash, file_mtime, file_size, imported_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT(source, external_session_id) DO UPDATE SET
           source_path = excluded.source_path, project_id = excluded.project_id,
           last_turn_key = excluded.last_turn_key, last_turn_at_ms = excluded.last_turn_at_ms,
           turn_count = excluded.turn_count, content_hash = excluded.content_hash,
           file_mtime = excluded.file_mtime, file_size = excluded.file_size,
           imported_at_ms = excluded.imported_at_ms",
    )
    .bind(&row.source)
    .bind(&row.external_session_id)
    .bind(&row.source_path)
    .bind(&row.project_id)
    .bind(&row.last_turn_key)
    .bind(row.last_turn_at_ms)
    .bind(row.turn_count)
    .bind(&row.content_hash)
    .bind(row.file_mtime)
    .bind(row.file_size)
    .bind(row.imported_at_ms)
    .execute(pool)
    .await
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// When the vendor's chats were last imported.
pub(crate) async fn last_run(pool: &SqlitePool, vendor: &str) -> Option<i64> {
    sqlx::query_scalar("SELECT last_run_ms FROM ax_chat_import_run WHERE vendor = ?")
        .bind(vendor)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
}

pub(crate) async fn mark_run(pool: &SqlitePool, vendor: &str, at_ms: i64) {
    let _ = sqlx::query(
        "INSERT INTO ax_chat_import_run (vendor, last_run_ms) VALUES (?1, ?2)
         ON CONFLICT(vendor) DO UPDATE SET last_run_ms = excluded.last_run_ms",
    )
    .bind(vendor)
    .bind(at_ms)
    .execute(pool)
    .await;
}

const AUTO: &str = "*auto";

/// When the automatic import last ran; None when it never did (or a stopped
/// backfill released its slot).
pub(crate) async fn last_auto_run(pool: &SqlitePool) -> Option<i64> {
    last_run(pool, AUTO).await.filter(|ms| *ms > 0)
}

/// Take the automatic run when none ran in the last `every_ms`, in one
/// statement, so two ax processes never import at the same time.
pub(crate) async fn claim_auto_run(pool: &SqlitePool, now_ms: i64, every_ms: i64) -> bool {
    let _ = sqlx::query(
        "INSERT OR IGNORE INTO ax_chat_import_run (vendor, last_run_ms) VALUES (?1, 0)",
    )
    .bind(AUTO)
    .execute(pool)
    .await;
    sqlx::query(
        "UPDATE ax_chat_import_run SET last_run_ms = ?2 WHERE vendor = ?1 AND last_run_ms <= ?3",
    )
    .bind(AUTO)
    .bind(now_ms)
    .bind(now_ms - every_ms)
    .execute(pool)
    .await
    .is_ok_and(|done| done.rows_affected() == 1)
}

/// Let the next automatic run start at once (a backfill that stopped early).
pub(crate) async fn release_auto_run(pool: &SqlitePool) {
    let _ = sqlx::query("UPDATE ax_chat_import_run SET last_run_ms = 0 WHERE vendor = ?1")
        .bind(AUTO)
        .execute(pool)
        .await;
}

//! CRUD + FTS recall for the memory vault.

use sqlx::SqlitePool;

use ax_utils::errors::{AxError, DatabaseError};

use crate::types::{MemoryMatch, MemoryRow, RememberInput};

/// Confidence halves every 90 days unless the memory is updated.
const DECAY_HALF_LIFE_DAYS: f64 = 90.0;

pub(crate) fn db_err_at(path: Option<&std::path::Path>, e: impl std::fmt::Display) -> AxError {
    let message = e.to_string();
    if let Some(path) = path {
        // The SQL error is the result. Failing to write the incident file must not hide it.
        let _ = ax_db::integrity::note_sql_incident(path, &message);
    }
    AxError::Database(DatabaseError::new(message))
}

fn db_err(pool: &SqlitePool, e: impl std::fmt::Display) -> AxError {
    db_err_at(Some(pool.connect_options().get_filename()), e)
}

pub(crate) fn db_err_pub(pool: &SqlitePool, e: impl std::fmt::Display) -> AxError {
    db_err(pool, e)
}

pub(crate) fn now_ms_pub() -> i64 {
    now_ms()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Retry a locked database, and the one-shot SQLITE_SCHEMA error SQLite
/// returns after an FTS rebuild. The next statement on that connection works.
pub(crate) async fn retry_locked<T, F, Fut>(mut op: F) -> Result<T, sqlx::Error>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, sqlx::Error>>,
{
    const MAX_ATTEMPTS: u32 = 12;
    for attempt in 0..MAX_ATTEMPTS {
        match op().await {
            Ok(value) => return Ok(value),
            Err(err) if sqlite_retryable(&err) && attempt + 1 < MAX_ATTEMPTS => {
                let backoff = std::time::Duration::from_millis(40 * (attempt as u64 + 1).min(25));
                tokio::time::sleep(backoff).await;
            }
            Err(err) => return Err(err),
        }
    }
    unreachable!("loop exits via return")
}

fn sqlite_retryable(err: &sqlx::Error) -> bool {
    let msg = err.to_string();
    msg.contains("database is locked")
        || msg.contains("(code: 5)")
        || msg.contains("SQLITE_BUSY")
        || msg.contains("(code: 17)")
        || msg.contains("vtable constructor failed")
}

type MemoryDbRow = (
    String,
    String,
    String,
    String,
    String,
    String,
    f64,
    String,
    i64,
    i64,
    i64,
    String,
);

fn row_from_db(
    (
        id,
        kind,
        title,
        body,
        tags,
        files,
        confidence,
        source,
        created_at,
        updated_at,
        enabled,
        tier,
    ): MemoryDbRow,
) -> MemoryRow {
    MemoryRow {
        id,
        kind,
        title,
        body,
        tags: serde_json::from_str(&tags).unwrap_or_default(),
        files: serde_json::from_str(&files).unwrap_or_default(),
        confidence,
        source,
        enabled: enabled != 0,
        created_at,
        updated_at,
        tier,
    }
}

// A constant prefix: queries built from it append only literal clauses and `?`
// placeholders, so wrapping them in `AssertSqlSafe` is safe.
const MEMORY_SELECT: &str = r#"SELECT id, kind, title, body, tags, files, confidence, source, created_at, updated_at, enabled, COALESCE(tier, 't2')
           FROM memories"#;

/// `turn` and `file_change` memories created before `before`, enabled or not,
/// oldest first; at most 10,000 per call.
pub(crate) async fn expired_turn_rows(
    pool: &SqlitePool,
    before: i64,
) -> Result<Vec<MemoryRow>, AxError> {
    let rows = sqlx::query_as::<_, MemoryDbRow>(sqlx::AssertSqlSafe(format!(
        "{MEMORY_SELECT} WHERE kind IN (?, ?) AND created_at < ? AND COALESCE(tier, 't1') != 't3' ORDER BY created_at, id LIMIT 10000"
    )))
    .bind(crate::turns::TURN_KIND)
    .bind(crate::turns::FILE_CHANGE_KIND)
    .bind(before)
    .fetch_all(pool)
    .await
    .map_err(|e| db_err(pool, e))?;
    Ok(rows.into_iter().map(row_from_db).collect())
}

pub(crate) async fn turn_rows_by_id(
    pool: &SqlitePool,
    ids: &[String],
) -> Result<Vec<MemoryRow>, AxError> {
    let mut out = Vec::new();
    for id in ids {
        let row = sqlx::query_as::<_, MemoryDbRow>(sqlx::AssertSqlSafe(format!(
            "{MEMORY_SELECT} WHERE id = ? AND kind = ?"
        )))
        .bind(id)
        .bind(crate::turns::TURN_KIND)
        .fetch_optional(pool)
        .await
        .map_err(|e| db_err(pool, e))?;
        out.extend(row.map(row_from_db));
    }
    Ok(out)
}

/// Every `turn` memory, oldest first.
pub async fn turn_rows(pool: &SqlitePool) -> Result<Vec<MemoryRow>, AxError> {
    let rows = sqlx::query_as::<_, MemoryDbRow>(sqlx::AssertSqlSafe(format!(
        "{MEMORY_SELECT} WHERE kind = ? ORDER BY created_at, id"
    )))
    .bind(crate::turns::TURN_KIND)
    .fetch_all(pool)
    .await
    .map_err(|e| db_err(pool, e))?;
    Ok(rows.into_iter().map(row_from_db).collect())
}

/// `LIKE … ESCAPE '\'` pattern for paths ending in `/<suffix>`.
pub(crate) fn path_suffix_pattern(suffix: &str) -> String {
    let escaped = suffix
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%/{escaped}")
}

/// Enabled `turn` memories created at or after `since`, newest first, that have one of `ids`, or
/// changed a file in `files` or ending in `/<suffix>`. At most `limit` rows.
pub(crate) async fn matching_turn_rows(
    pool: &SqlitePool,
    since: Option<i64>,
    ids: &[String],
    files: &[String],
    suffix: Option<&str>,
    limit: usize,
) -> Result<Vec<MemoryRow>, AxError> {
    let as_json = |v: &[String]| serde_json::to_string(v).unwrap_or_else(|_| "[]".into());
    let suffix_like = suffix.map(path_suffix_pattern);
    let rows = sqlx::query_as::<_, MemoryDbRow>(sqlx::AssertSqlSafe(format!(
        "{MEMORY_SELECT} WHERE kind = ? AND enabled = 1 AND COALESCE(tier, 't1') != 't3' AND created_at >= ? \
         AND (id IN (SELECT value FROM json_each(?)) \
              OR EXISTS (SELECT 1 FROM json_each(memories.files) AS f \
                         WHERE f.value IN (SELECT value FROM json_each(?)) \
                            OR f.value LIKE ? ESCAPE '\\')) \
         ORDER BY created_at DESC, id LIMIT ?"
    )))
    .bind(crate::turns::TURN_KIND)
    .bind(since.unwrap_or(i64::MIN))
    .bind(as_json(ids))
    .bind(as_json(files))
    .bind(suffix_like)
    .bind(i64::try_from(limit).unwrap_or(i64::MAX))
    .fetch_all(pool)
    .await
    .map_err(|e| db_err(pool, e))?;
    Ok(rows.into_iter().map(row_from_db).collect())
}

/// Ids of the hot memories of any kind that hold `text` word for word in their
/// title or body, newest first.
pub(crate) async fn ids_holding(
    pool: &SqlitePool,
    text: &str,
    limit: usize,
) -> Result<Vec<String>, AxError> {
    sqlx::query_scalar(
        "SELECT id FROM memories
         WHERE enabled = 1 AND COALESCE(tier, 't1') != 't3'
           AND (instr(title, ?1) > 0 OR instr(body, ?1) > 0)
         ORDER BY created_at DESC, id LIMIT ?2",
    )
    .bind(text)
    .bind(i64::try_from(limit).unwrap_or(i64::MAX))
    .fetch_all(pool)
    .await
    .map_err(|e| db_err(pool, e))
}

/// Ids of the memories written in a period whose title or body holds every one of
/// `words` (case ignored), newest first: a period filter lists all of them, not
/// only those that ranked.
pub(crate) async fn ids_in_period_holding(
    pool: &SqlitePool,
    words: &[String],
    since: Option<i64>,
    until: Option<i64>,
    limit: usize,
) -> Result<Vec<String>, AxError> {
    let mut sql = String::from(
        "SELECT id FROM memories WHERE enabled = 1 AND created_at >= ? AND created_at <= ?",
    );
    for _ in words {
        sql.push_str(" AND instr(lower(title || ' ' || body), ?) > 0");
    }
    sql.push_str(" ORDER BY created_at DESC, id LIMIT ?");
    let mut query = sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(sql))
        .bind(since.unwrap_or(i64::MIN))
        .bind(until.unwrap_or(i64::MAX));
    for word in words {
        query = query.bind(word.to_lowercase());
    }
    query
        .bind(i64::try_from(limit).unwrap_or(i64::MAX))
        .fetch_all(pool)
        .await
        .map_err(|e| db_err(pool, e))
}

/// Ids of the hot memories whose title or body holds every one of `words` as a
/// whole word (case ignored), newest first. A number or id in a query is such a
/// word: `37` finds "Number 37" and not "Number 137".
pub(crate) async fn ids_holding_words(
    pool: &SqlitePool,
    words: &[String],
    limit: usize,
) -> Result<Vec<String>, AxError> {
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let mut sql = String::from(
        "SELECT id, title, body FROM memories WHERE enabled = 1 AND COALESCE(tier, 't1') != 't3'",
    );
    for _ in words {
        sql.push_str(" AND instr(lower(title || ' ' || body), ?) > 0");
    }
    sql.push_str(" ORDER BY created_at DESC, id LIMIT 500");
    let mut query = sqlx::query_as::<_, (String, String, String)>(sqlx::AssertSqlSafe(sql));
    for word in words {
        query = query.bind(word.to_lowercase());
    }
    let rows = query.fetch_all(pool).await.map_err(|e| db_err(pool, e))?;
    Ok(rows
        .into_iter()
        .filter(|(_, title, body)| {
            let text = format!("{title} {body}").to_lowercase();
            let held: std::collections::HashSet<&str> = text
                .split(|c: char| !c.is_alphanumeric())
                .filter(|part| !part.is_empty())
                .collect();
            words
                .iter()
                .all(|word| held.contains(word.to_lowercase().as_str()))
        })
        .map(|(id, _, _)| id)
        .take(limit)
        .collect())
}

/// Ids of the turn memories that hold `text` word for word in their title or
/// body, newest first.
pub(crate) async fn turn_ids_holding(
    pool: &SqlitePool,
    text: &str,
    limit: usize,
) -> Result<Vec<String>, AxError> {
    sqlx::query_scalar(
        "SELECT id FROM memories
         WHERE kind = ?2 AND enabled = 1 AND (instr(title, ?1) > 0 OR instr(body, ?1) > 0)
         ORDER BY created_at DESC, id LIMIT ?3",
    )
    .bind(text)
    .bind(crate::turns::TURN_KIND)
    .bind(i64::try_from(limit).unwrap_or(i64::MAX))
    .fetch_all(pool)
    .await
    .map_err(|e| db_err(pool, e))
}

/// How many enabled memories hold `text` in their title or body, matched exactly
/// (case and all); the archive tier counts too.
pub async fn count_holding(pool: &SqlitePool, text: &str) -> Result<i64, AxError> {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM memories
         WHERE enabled = 1 AND (instr(title, ?1) > 0 OR instr(body, ?1) > 0)",
    )
    .bind(text)
    .fetch_one(pool)
    .await
    .map_err(|e| db_err(pool, e))
}

/// The chat (`memories.session_id`) of each memory in `ids` that has one:
/// memory id → session id.
pub async fn session_ids_of(
    pool: &SqlitePool,
    ids: &[String],
) -> Result<std::collections::HashMap<String, String>, AxError> {
    let mut out = std::collections::HashMap::new();
    for chunk in ids.chunks(400) {
        let marks = vec!["?"; chunk.len()].join(",");
        let sql = format!(
            "SELECT id, session_id FROM memories
             WHERE id IN ({marks}) AND session_id IS NOT NULL AND session_id != ''"
        );
        let mut query = sqlx::query_as::<_, (String, String)>(sqlx::AssertSqlSafe(sql));
        for id in chunk {
            query = query.bind(id);
        }
        for (id, session) in query.fetch_all(pool).await.map_err(|e| db_err(pool, e))? {
            out.insert(id, session);
        }
    }
    Ok(out)
}

/// Enabled turn memories created after `after`, oldest first. At most `limit` rows.
pub(crate) async fn turns_after(
    pool: &SqlitePool,
    after: i64,
    limit: usize,
) -> Result<Vec<MemoryRow>, AxError> {
    let rows = sqlx::query_as::<_, MemoryDbRow>(sqlx::AssertSqlSafe(format!(
        "{MEMORY_SELECT} WHERE kind = ? AND enabled = 1 AND created_at > ? ORDER BY created_at, id LIMIT ?"
    )))
    .bind(crate::turns::TURN_KIND)
    .bind(after)
    .bind(i64::try_from(limit).unwrap_or(i64::MAX))
    .fetch_all(pool)
    .await
    .map_err(|e| db_err(pool, e))?;
    Ok(rows.into_iter().map(row_from_db).collect())
}

/// Newest enabled turn memories, with no prompt or file filter.
pub(crate) async fn recent_turn_rows(
    pool: &SqlitePool,
    limit: usize,
) -> Result<Vec<MemoryRow>, AxError> {
    let rows = sqlx::query_as::<_, MemoryDbRow>(sqlx::AssertSqlSafe(format!(
        "{MEMORY_SELECT} WHERE kind = ? AND enabled = 1 AND COALESCE(tier, 't1') != 't3' ORDER BY created_at DESC, id LIMIT ?"
    )))
    .bind(crate::turns::TURN_KIND)
    .bind(i64::try_from(limit).unwrap_or(i64::MAX))
    .fetch_all(pool)
    .await
    .map_err(|e| db_err(pool, e))?;
    Ok(rows.into_iter().map(row_from_db).collect())
}

/// The enabled turn whose body has `Request: <id>`, newest first.
pub(crate) async fn turn_by_request_id(
    pool: &SqlitePool,
    request_id: &str,
) -> Result<Option<MemoryRow>, AxError> {
    let id = request_id.trim();
    // A request id is one short token: a long question is not one, and SQLite
    // refuses a LIKE pattern over 50,000 bytes.
    if id.is_empty() || id.len() > 256 || id.contains(['%', '_', '\n', '\r']) {
        return Ok(None);
    }
    let rows = sqlx::query_as::<_, MemoryDbRow>(sqlx::AssertSqlSafe(format!(
        "{MEMORY_SELECT} WHERE kind = ? AND enabled = 1 AND body LIKE ? \
         ORDER BY created_at DESC LIMIT 20"
    )))
    .bind(crate::turns::TURN_KIND)
    .bind(format!("%\nRequest: {id}%"))
    .fetch_all(pool)
    .await
    .map_err(|e| db_err(pool, e))?;
    Ok(rows
        .into_iter()
        .map(row_from_db)
        .find(|row| crate::turns::request_id_from_body(&row.body) == Some(id)))
}

/// Time-decayed confidence: recently touched memories rank higher.
pub fn effective_confidence(confidence: f64, updated_at_ms: i64, now_ms: i64) -> f64 {
    let age_days = ((now_ms - updated_at_ms).max(0) as f64) / 86_400_000.0;
    confidence * 0.5_f64.powf(age_days / DECAY_HALF_LIFE_DAYS)
}

pub async fn remember(pool: &SqlitePool, input: RememberInput) -> Result<MemoryRow, AxError> {
    remember_with_id(pool, uuid::Uuid::new_v4().to_string(), input).await
}

pub const MEMORY_LINK_KINDS: &[&str] = &[
    "in_session",
    "follows",
    "produced",
    "changed",
    "touches",
    "committed_as",
    "derived_from",
    "supersedes",
    "source",
    "renamed",
    "corroborates",
];

/// Store a link of a known kind. Returns whether a new link row was written
/// (false when the same link already existed).
pub async fn link_memories(
    pool: &SqlitePool,
    from_id: &str,
    to_id: &str,
    kind: &str,
) -> Result<bool, AxError> {
    if !MEMORY_LINK_KINDS.contains(&kind) {
        return Err(AxError::Other(format!("unknown memory link kind: {kind}")));
    }
    let result =
        sqlx::query("INSERT OR IGNORE INTO memory_links (from_id, to_id, kind) VALUES (?, ?, ?)")
            .bind(from_id)
            .bind(to_id)
            .bind(kind)
            .execute(pool)
            .await
            .map_err(|e| db_err(pool, e))?;
    Ok(result.rows_affected() > 0)
}

pub(crate) async fn link_follows_in_session(pool: &SqlitePool, id: &str) -> Result<(), AxError> {
    let row: Option<(String, i64)> =
        sqlx::query_as("SELECT session_id, created_at FROM memories WHERE id = ?")
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(|e| db_err(pool, e))?;
    let Some((session, created_at)) = row else {
        return Ok(());
    };
    if session.trim().is_empty() {
        return Ok(());
    }
    let previous: Option<String> = sqlx::query_scalar(
        "SELECT id FROM memories
         WHERE session_id = ? AND id != ? AND created_at <= ?
         ORDER BY created_at DESC, id DESC
         LIMIT 1",
    )
    .bind(&session)
    .bind(id)
    .bind(created_at)
    .fetch_optional(pool)
    .await
    .map_err(|e| db_err(pool, e))?;
    let Some(previous) = previous else {
        return Ok(());
    };
    link_memories(pool, id, &previous, "follows").await?;
    Ok(())
}

pub(crate) async fn stamp_current_turn(pool: &SqlitePool, id: &str) -> Result<(), AxError> {
    let path: Option<String> =
        sqlx::query_scalar("SELECT file FROM pragma_database_list WHERE name = 'main'")
            .fetch_optional(pool)
            .await
            .map_err(|e| db_err(pool, e))?;
    let Some(path) = path.filter(|text| !text.is_empty()) else {
        return Ok(());
    };
    let Some(current) = std::path::Path::new(&path)
        .parent()
        .map(|dir| dir.join("turns").join("current.json"))
    else {
        return Ok(());
    };
    let Ok(text) = std::fs::read_to_string(current) else {
        return Ok(());
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Ok(());
    };
    let session = value
        .get("session_id")
        .and_then(|item| item.as_str())
        .unwrap_or("")
        .trim();
    let turn = value
        .get("turn_id")
        .and_then(|item| item.as_str())
        .unwrap_or("")
        .trim();
    if session.is_empty() || turn.is_empty() {
        return Ok(());
    }
    sqlx::query(
        "UPDATE memories SET session_id = ?, turn_id = ? WHERE id = ? AND session_id = '' AND turn_id = ''",
    )
    .bind(session)
    .bind(turn)
    .bind(id)
    .execute(pool)
    .await
    .map_err(|e| db_err(pool, e))?;
    Ok(())
}

/// Columns derived from a memory's content. `remember_with_id` and `update`
/// both write them, so an edited memory is searched, flagged and trusted by
/// what it says now.
struct DerivedColumns {
    origin: String,
    trust_level: &'static str,
    search_text: String,
    instruction_like: i64,
}

impl DerivedColumns {
    fn of(row: &MemoryRow) -> Self {
        let search_text = crate::search_text::normalize_search_text(&format!(
            "{} {} {} {}",
            row.title,
            row.body,
            row.tags.join(" "),
            row.files.join(" ")
        ));
        let instruction =
            crate::instruction_like::is_instruction_like(&format!("{} {}", row.title, row.body));
        Self {
            origin: crate::provenance::origin_for(&row.source),
            trust_level: crate::provenance::trust_level_for(&row.source, &row.kind),
            search_text,
            instruction_like: i64::from(instruction),
        }
    }
}

/// Write the columns derived from `row`'s content (search_text, origin,
/// trust_level, instruction_like). Every path that inserts a memory calls it,
/// so turn, file-change, git and graph rows are searched and trusted like
/// remembered ones.
pub(crate) async fn write_derived_columns<'e, E>(
    exec: E,
    row: &MemoryRow,
) -> Result<(), sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let derived = DerivedColumns::of(row);
    sqlx::query(
        "UPDATE memories SET origin = ?, trust_level = ?, search_text = ?, instruction_like = ? WHERE id = ?",
    )
    .bind(&derived.origin)
    .bind(derived.trust_level)
    .bind(&derived.search_text)
    .bind(derived.instruction_like)
    .bind(&row.id)
    .execute(exec)
    .await?;
    Ok(())
}

/// `foreign` when the memory points outside the project, else `active`.
pub(crate) fn content_status(row: &MemoryRow) -> &'static str {
    if crate::brain::memory_is_foreign(&row.source, &row.tags, &row.files) {
        "foreign"
    } else {
        "active"
    }
}

pub(crate) async fn remember_with_id(
    pool: &SqlitePool,
    id: String,
    input: RememberInput,
) -> Result<MemoryRow, AxError> {
    let now = now_ms();
    let title = if input.title.trim().is_empty() {
        // First line of the body doubles as the title.
        input
            .body
            .lines()
            .next()
            .unwrap_or("")
            .chars()
            .take(120)
            .collect()
    } else {
        input.title.trim().to_string()
    };
    let kind = input.kind.unwrap_or_else(|| "note".into());
    let tier = crate::brain::tier_for_kind(&kind);
    let row = MemoryRow {
        id,
        kind,
        title,
        body: input.body,
        tags: input.tags,
        files: input.files,
        confidence: 1.0,
        source: input.source.unwrap_or_else(|| "manual".into()),
        enabled: true,
        created_at: now,
        updated_at: now,
        tier: tier.into(),
    };
    let (vector, model) = crate::embed::embed_labeled(&format!(
        "{} {} {}",
        row.title,
        row.body,
        row.tags.join(" ")
    ));
    let embedding = crate::embed::embedding_to_blob(&vector);
    let tags = serde_json::to_string(&row.tags).unwrap_or_else(|_| "[]".into());
    let files = serde_json::to_string(&row.files).unwrap_or_else(|_| "[]".into());
    let status = content_status(&row);
    retry_locked(|| {
        sqlx::query(
            r#"INSERT INTO memories (id, kind, title, body, tags, files, confidence, source, created_at, updated_at, embedding, enabled, status)
               VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 1, ?)"#,
        )
        .bind(&row.id)
        .bind(&row.kind)
        .bind(&row.title)
        .bind(&row.body)
        .bind(&tags)
        .bind(&files)
        .bind(row.confidence)
        .bind(&row.source)
        .bind(row.created_at)
        .bind(row.updated_at)
        .bind(embedding.clone())
        .bind(status)
        .execute(pool)
    })
    .await
    .map_err(|e| db_err(pool, e))?;
    // The follow-up UPDATE touches memories_fts through its triggers, so it
    // can hit the same transient lock or code 17 as the INSERT above.
    retry_locked(|| write_derived_columns(pool, &row))
        .await
        .map_err(|e| db_err(pool, e))?;
    stamp_current_turn(pool, &row.id).await?;
    crate::brain::stamp_memory(pool, &row.id, &row.kind, model).await?;
    crate::brain::register_cues(pool, &row, &[]).await?;
    let _ = crate::anchors::auto_attach_memory(pool, &row.id).await;
    Ok(row)
}

/// Sanitize free text into an FTS5 OR-query of quoted tokens.
/// Returns `None` when there is nothing searchable.
pub fn fts_query_from_text(text: &str) -> Option<String> {
    fts_query_from_text_mode(text, false)
}

/// Archive queries prefer AND of the raw tokens so common-word OR posting lists
/// do not force a linear pass over a million-row FTS index.
fn fts_query_from_text_mode(text: &str, archive: bool) -> Option<String> {
    const STOP_WORDS: &[&str] = &[
        "the", "a", "an", "and", "or", "of", "in", "on", "to", "for", "with", "is", "are", "de",
        "het", "een", "en", "van", "voor", "met", "dat", "die", "je", "ik",
    ];
    let raw: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
        .map(str::trim)
        .filter(|t| t.len() >= 3)
        .filter(|t| !STOP_WORDS.contains(&t.to_ascii_lowercase().as_str()))
        .map(|t| t.to_ascii_lowercase())
        .collect();
    let mut tokens: Vec<String> = if archive {
        raw.into_iter()
            .map(|t| format!("\"{}\"", t.replace('"', "")))
            .collect()
    } else {
        raw.into_iter()
            .flat_map(|t| crate::lexicon::expand_token(&t))
            .map(|t| format!("\"{}\"", t.replace('"', "")))
            .collect()
    };
    tokens.sort();
    tokens.dedup();
    tokens.truncate(24);
    if !archive {
        // The stem of each kept word: `search_text` holds stems, and a query
        // word matches it only in the form the stemmer gives. With "painted"
        // alone a memory that says "painting" is no candidate. A compound
        // (`backup-only-token`) stays the phrase it is: its parts would each
        // match on their own.
        let stems: Vec<String> = tokens
            .iter()
            .map(|quoted| quoted.trim_matches('"'))
            .filter(|word| word.chars().all(char::is_alphanumeric))
            .flat_map(|word| {
                crate::search_text::normalize_search_text(word)
                    .split_whitespace()
                    .filter(|stem| stem.len() >= 3)
                    .map(|stem| format!("\"{}\"", stem.replace('"', "")))
                    .collect::<Vec<_>>()
            })
            .collect();
        tokens.extend(stems);
        tokens.sort();
        tokens.dedup();
    }
    if tokens.is_empty() {
        None
    } else if archive && tokens.len() >= 2 {
        Some(tokens.join(" AND "))
    } else {
        Some(tokens.join(" OR "))
    }
}

/// Hybrid recall: FTS5 (BM25) and vector similarity fused with Reciprocal
/// Rank Fusion, then weighted by confidence decay.
pub async fn recall(
    pool: &SqlitePool,
    query: &str,
    limit: usize,
) -> Result<Vec<MemoryMatch>, AxError> {
    recall_scoped(pool, query, limit, &[], false, true).await
}

pub async fn recall_filtered(
    pool: &SqlitePool,
    query: &str,
    limit: usize,
    filter: &crate::types::MemoryFilter,
) -> Result<Vec<MemoryMatch>, AxError> {
    let keyword = filter
        .keyword
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty());
    let combined;
    let effective = match keyword {
        Some(text) if query.trim().is_empty() => text,
        Some(text) => {
            combined = format!("{query} {text}");
            combined.as_str()
        }
        None => query,
    };
    let files = filter
        .file
        .as_ref()
        .map(|path| vec![path.clone()])
        .unwrap_or_default();
    let symbols = filter
        .symbol
        .as_ref()
        .map(|name| vec![name.clone()])
        .unwrap_or_default();
    let graph = if files.is_empty() { &symbols } else { &files };
    let overfetch = if filter_is_active(filter) {
        (limit * 8).max(40)
    } else {
        limit
    };
    let mut matches = recall_scoped(pool, effective, overfetch, graph, false, true).await?;
    retain_filtered(pool, &mut matches, filter).await?;
    matches.truncate(limit);
    Ok(matches)
}

fn filter_is_active(filter: &crate::types::MemoryFilter) -> bool {
    filter.session.is_some()
        || filter.turn.is_some()
        || filter.trigger.is_some()
        || filter.kind.is_some()
        || filter.since.is_some()
        || filter.until.is_some()
        || filter.file.is_some()
        || filter.symbol.is_some()
}

pub async fn apply_memory_filter(
    pool: &SqlitePool,
    matches: &mut Vec<MemoryMatch>,
    filter: &crate::types::MemoryFilter,
) -> Result<(), AxError> {
    retain_filtered(pool, matches, filter).await
}

async fn retain_filtered(
    pool: &SqlitePool,
    matches: &mut Vec<MemoryMatch>,
    filter: &crate::types::MemoryFilter,
) -> Result<(), AxError> {
    if matches.is_empty() || !filter_is_active(filter) {
        return Ok(());
    }
    let ids: Vec<String> = matches.iter().map(|item| item.memory.id.clone()).collect();
    let mut kept = std::collections::HashSet::new();
    for id in &ids {
        let row: Option<(String, String, String, String, String, i64)> = sqlx::query_as(
            "SELECT id, session_id, turn_id, kind, files, created_at FROM memories WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| db_err(pool, e))?;
        let Some((id, session, turn, kind, files_json, created_at)) = row else {
            continue;
        };
        if let Some(want) = filter
            .session
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if session != want {
                continue;
            }
        }
        if let Some(want) = filter
            .turn
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if turn != want {
                continue;
            }
        }
        if let Some(want) = filter
            .kind
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if kind != want {
                continue;
            }
        }
        if let Some(since) = filter.since {
            if created_at < since {
                continue;
            }
        }
        if let Some(until) = filter.until {
            if created_at > until {
                continue;
            }
        }
        if let Some(want) = filter
            .file
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let files: Vec<String> = serde_json::from_str(&files_json).unwrap_or_default();
            if !files.iter().any(|path| path == want || path.contains(want)) {
                continue;
            }
        }
        if let Some(want) = filter
            .symbol
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            // A symbol is named word for word in the title or the body.
            let hit: Option<i64> = sqlx::query_scalar(
                "SELECT 1 FROM memories WHERE id = ? AND (instr(title, ?2) > 0 OR instr(body, ?2) > 0)",
            )
            .bind(&id)
            .bind(want)
            .fetch_optional(pool)
            .await
            .map_err(|e| db_err(pool, e))?;
            if hit.is_none() {
                continue;
            }
        }
        if let Some(want) = filter
            .trigger
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let hit: Option<i64> = sqlx::query_scalar(
                "SELECT 1 FROM memory_cues WHERE memory_id = ? AND cue = ? AND source = 'trigger' LIMIT 1",
            )
            .bind(&id)
            .bind(want)
            .fetch_optional(pool)
            .await
            .map_err(|e| db_err(pool, e))?;
            if hit.is_none() {
                continue;
            }
        }
        kept.insert(id);
    }
    matches.retain(|item| kept.contains(&item.memory.id));
    Ok(())
}

/// Above this many hot memories recall expands the query with PMI terms.
const PMI_MIN_HOT: i64 = 64;

/// The number of active hot memories, counted up to `cap` (enough to compare
/// with a threshold). Counting all of them read every hot row: 40k rows and
/// 25 ms per recall at 428k memories, to answer "more than 64?".
async fn hot_memory_count(pool: &SqlitePool, cap: i64) -> Result<i64, AxError> {
    // `tier IN (...)` keeps idx_memories_tier usable; COALESCE(tier, …) != 't3' does not.
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM (
             SELECT 1 FROM memories
             WHERE enabled = 1
               AND tier IN ('t1', 't2')
               AND COALESCE(status, 'active') = 'active'
             LIMIT ?
         )",
    )
    .bind(cap)
    .fetch_one(pool)
    .await
    .map_err(|e| db_err(pool, e))
}

/// Keeps turns, graph diffs, file changes, docs and candidates out of
/// preflight's hot set.
const RECALL_ONLY_KIND_GATE: &str = concat!(
    "AND kind NOT IN ",
    crate::types::recall_only_kinds_sql!(),
    " AND title NOT LIKE 'Candidate:%'"
);

/// Turns only, for the turn history block.
const TURN_KIND_GATE: &str = "AND kind = 'turn' AND title NOT LIKE 'Candidate:%'";
/// [`TURN_KIND_GATE`] for a query that names the memories table `m`.
const TURN_KIND_GATE_M: &str = "AND m.kind = 'turn' AND m.title NOT LIKE 'Candidate:%'";

/// Which hot rows a recall ranks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum HotSet {
    /// What preflight may inject: no turns, change records, docs or candidates.
    Injectable,
    /// Explicit recall: every kind except candidates.
    All,
    /// Turns only (turn history).
    Turns,
}

impl HotSet {
    /// The gate for the hot rows, or `None` for [`HotSet::All`].
    fn narrow_gate(self) -> Option<&'static str> {
        match self {
            HotSet::Injectable => Some(RECALL_ONLY_KIND_GATE),
            HotSet::Turns => Some(TURN_KIND_GATE),
            HotSet::All => None,
        }
    }
}

/// `columns` of the enabled hot rows (t1, t2; active or foreign) that pass
/// `gate`, one subquery per tier so each uses `idx_memories_tier`. With
/// `tier IN ('t1', 't2')` SQLite scanned the whole table instead (0.25 s at
/// 428k rows, 0.03 s per tier).
fn hot_rows_sql(columns: &str, gate: &str) -> String {
    ["t1", "t2"]
        .iter()
        .map(|tier| {
            format!(
                "SELECT {columns} FROM memories
                 WHERE tier = '{tier}' AND enabled = 1
                   AND COALESCE(status, 'active') IN ('active', 'foreign')
                   {gate}"
            )
        })
        .collect::<Vec<_>>()
        .join(" UNION ALL ")
}

/// A query term found in more than this share of all memories is left out of
/// preflight's injectable search, once the store is big enough for that share to mean
/// "nearly everywhere" ([`COMMON_TERM_MIN_DOCS`]).
const COMMON_TERM_SHARE: f64 = 0.05;
/// Below this many matching memories a term is never dropped.
const COMMON_TERM_MIN_DOCS: i64 = 2000;

/// The terms of `terms` (each with how many memories contain it) that stay in
/// preflight's injectable search over a store of `total` memories, in their
/// original order. Very common terms carry almost no BM25 weight, but that
/// search looks each candidate up in FTS5 and pays for the whole posting list
/// of every term: on the 428k-memory store "changed" (133k memories, nearly
/// all change records) made a search 1.1 s instead of 0.3 s. When every term is
/// common, the rarest one stays so the search still has something to match.
fn informative_terms(terms: &[(String, i64)], total: i64) -> Vec<String> {
    let cutoff = ((total as f64 * COMMON_TERM_SHARE) as i64).max(COMMON_TERM_MIN_DOCS);
    let kept: Vec<String> = terms
        .iter()
        .filter(|(_, docs)| *docs <= cutoff)
        .map(|(term, _)| term.clone())
        .collect();
    if !kept.is_empty() {
        return kept;
    }
    terms
        .iter()
        .min_by_key(|(_, docs)| *docs)
        .map(|(term, _)| vec![term.clone()])
        .unwrap_or_default()
}

/// `fts_query` (quoted terms joined by OR) without its very common terms; see
/// [`informative_terms`]. Counting stops past the cutoff, so a common term
/// costs about a millisecond. Any error keeps the query as it was.
async fn drop_common_terms(pool: &SqlitePool, fts_query: &str) -> String {
    let terms: Vec<&str> = fts_query.split(" OR ").collect();
    if terms.len() < 2 {
        return fts_query.to_string();
    }
    let Ok(total) = sqlx::query_scalar::<_, Option<i64>>("SELECT MAX(rowid) FROM memories")
        .fetch_one(pool)
        .await
    else {
        return fts_query.to_string();
    };
    let total = total.unwrap_or(0);
    let cutoff = ((total as f64 * COMMON_TERM_SHARE) as i64).max(COMMON_TERM_MIN_DOCS);
    if total <= COMMON_TERM_MIN_DOCS {
        return fts_query.to_string();
    }
    let mut counted = Vec::with_capacity(terms.len());
    for term in terms {
        let Ok(docs) = retry_locked(|| {
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM (
                 SELECT 1 FROM memories_fts WHERE memories_fts MATCH ? LIMIT ?
             )",
            )
            .bind(term)
            .bind(cutoff + 1)
            .fetch_one(pool)
        })
        .await
        else {
            return fts_query.to_string();
        };
        counted.push((term.to_string(), docs));
    }
    informative_terms(&counted, total).join(" OR ")
}

async fn fts_ranking(
    pool: &SqlitePool,
    query: &str,
    overfetch: usize,
    archive: bool,
    set: HotSet,
) -> Result<Vec<String>, AxError> {
    let Some(fts_query) = fts_query_from_text_mode(query, archive) else {
        return Ok(Vec::new());
    };
    // Turns have an index of their own (`memories_turns_fts`), where a term
    // is only as common as it is among turns, so nothing is dropped there.
    let fts_query = if !archive && set == HotSet::Injectable {
        drop_common_terms(pool, &fts_query).await
    } else {
        fts_query
    };
    // Archive recall ranks only t3 rows. Hot recall constrains FTS5 to hot
    // rowids through a subquery, so MATCH skips archive postings, and the SQL
    // text stays the same whatever the hot set holds (one cached statement).
    // Hot recall includes `foreign` rows for explicit recall; preflight still
    // filters via `is_injectable` (active only). Candidates stay out. The kind
    // gate keeps turns, graph diffs and docs from spending preflight's LIMIT.
    let sql = if archive {
        r#"SELECT m.id
           FROM memories_fts
           JOIN memories m ON m.rowid = memories_fts.rowid
           WHERE memories_fts MATCH ? AND m.enabled = 1 AND m.tier = 't3'
           ORDER BY bm25(memories_fts, 0.0, 3.0, 1.0, 1.5, 2.0), m.id
           LIMIT ?"#
            .to_string()
    } else if set == HotSet::Turns {
        // Turn history: the turn-only index. Looking each hot turn up in
        // memories_fts paid for the posting lists of every memory (0.44 s
        // in SQLite, 1.3 s in preflight, at 428k memories); this is ~1 ms.
        // The join re-checks the kind, so a stale index row never surfaces.
        format!(
            r#"SELECT m.id
           FROM memories_turns_fts
           JOIN memories m ON m.rowid = memories_turns_fts.rowid
           WHERE memories_turns_fts MATCH ?
             AND m.tier IN ('t1', 't2') AND m.enabled = 1
             AND COALESCE(m.status, 'active') IN ('active', 'foreign')
             {TURN_KIND_GATE_M}
           ORDER BY bm25(memories_turns_fts, 0.0, 3.0, 1.0, 1.5, 2.0), m.id
           LIMIT ?"#
        )
    } else if let Some(gate) = set.narrow_gate() {
        // Preflight and turn history: start from the few hot rows they may
        // use and look each one up in FTS5. Starting from MATCH instead scores every
        // matching row first, archived graph diffs and file changes included:
        // with 428k memories a three-term query took 2.8 s that way, 0.12 s
        // this way, same rows in the same order.
        format!(
            r#"SELECT m.id
           FROM ({hot}) m
           CROSS JOIN memories_fts ON memories_fts.rowid = m.r
           WHERE memories_fts MATCH ?
           ORDER BY bm25(memories_fts, 0.0, 3.0, 1.0, 1.5, 2.0), m.id
           LIMIT ?"#,
            hot = hot_rows_sql("rowid AS r, id", gate)
        )
    } else {
        // Explicit recall over every hot kind. Its hot set is large (all
        // file changes), so it starts from MATCH and checks each matching row
        // in `memories`. A `memories_fts.rowid IN (hot rows)` filter here
        // looks the same and is not: SQLite hands the rowid to FTS5 as an
        // equality, and the MATCH then runs once per hot row (60 ms against
        // 0.85 ms on 590 memories, same rows in the same order).
        r#"SELECT m.id
           FROM memories_fts
           JOIN memories m ON m.rowid = memories_fts.rowid
           WHERE memories_fts MATCH ?
             AND m.enabled = 1
             AND m.tier IN ('t1', 't2')
             AND COALESCE(m.status, 'active') IN ('active', 'foreign')
             AND m.title NOT LIKE 'Candidate:%'
           ORDER BY bm25(memories_fts, 0.0, 3.0, 1.0, 1.5, 2.0), m.id
           LIMIT ?"#
            .to_string()
    };
    retry_locked(|| {
        sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(sql.clone()))
            .bind(&fts_query)
            .bind(overfetch as i64)
            .fetch_all(pool)
    })
    .await
    .map_err(|e| db_err(pool, e))
}

async fn vector_ranking(
    pool: &SqlitePool,
    query: &str,
    overfetch: usize,
    archive: bool,
    set: HotSet,
) -> Result<Vec<String>, AxError> {
    if archive {
        return crate::brain::knn(pool, query, overfetch).await;
    }
    let (query_embedding, _) = crate::embed::embed_labeled(query);
    // Match FTS: foreign rows stay searchable for explicit recall; preflight
    // still gates inject via `is_injectable` (active only).
    let kind_gate = set
        .narrow_gate()
        .unwrap_or("AND title NOT LIKE 'Candidate:%'");
    let sql = hot_rows_sql(
        "id, embedding",
        &format!("AND embedding IS NOT NULL {kind_gate}"),
    );
    let best = top_by_cosine(pool, &sql, &query_embedding, overfetch, |_, sim| {
        sim > crate::embed::MIN_VECTOR_SIMILARITY
    })
    .await?;
    Ok(best.into_iter().map(|(id, _)| id).collect())
}

/// Stream `(id, embedding)` rows from `sql` and keep the `keep` most similar to
/// `query_embedding` that `accept` lets through, best first (ties by id).
/// Rows are scored as they arrive, so memory stays bounded by `keep` rather
/// than by the number of rows.
async fn top_by_cosine(
    pool: &SqlitePool,
    sql: &str,
    query_embedding: &[f32],
    keep: usize,
    accept: impl Fn(&str, f32) -> bool,
) -> Result<Vec<(String, f32)>, AxError> {
    use futures_util::TryStreamExt;

    fn best_first(best: &mut Vec<(String, f32)>, keep: usize) {
        best.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        best.truncate(keep);
    }

    let flush_at = keep.saturating_mul(2).max(64);
    let mut best: Vec<(String, f32)> = Vec::new();
    // Safe: callers pass a literal or a query assembled from static fragments only.
    let mut rows = sqlx::query_as::<_, (String, Vec<u8>)>(sqlx::AssertSqlSafe(sql)).fetch(pool);
    while let Some((id, blob)) = rows.try_next().await.map_err(|e| db_err(pool, e))? {
        let Some(embedding) = crate::embed::blob_to_embedding(&blob) else {
            continue;
        };
        let sim = crate::embed::cosine(query_embedding, &embedding);
        if accept(&id, sim) {
            best.push((id, sim));
            if best.len() >= flush_at {
                best_first(&mut best, keep);
            }
        }
    }
    best_first(&mut best, keep);
    Ok(best)
}

/// Hot recall skips the archive and inactive rows. Archive recall uses FTS
/// plus sqlite-vec KNN. Keyword search and a parseable hot vector are not
/// hidden by the stored model name.
pub(crate) async fn recall_scoped(
    pool: &SqlitePool,
    query: &str,
    limit: usize,
    files: &[String],
    archive: bool,
    include_recall_only: bool,
) -> Result<Vec<MemoryMatch>, AxError> {
    let set = if include_recall_only {
        HotSet::All
    } else {
        HotSet::Injectable
    };
    recall_scoped_in(pool, query, limit, files, archive, set).await
}

/// Hot recall over turns only. The turn history block used to run explicit
/// recall over every hot kind and keep the turns: with 40k hot file-change
/// rows that took 30 s. Its full-text side reads `memories_turns_fts`.
pub(crate) async fn recall_turns(
    pool: &SqlitePool,
    query: &str,
    limit: usize,
) -> Result<Vec<MemoryMatch>, AxError> {
    recall_scoped_in(pool, query, limit, &[], false, HotSet::Turns).await
}

/// The stored stemmed text (`search_text`) of `ids`; a row that has none is
/// left out and stemmed by the ranking.
async fn stored_stems(
    pool: &SqlitePool,
    ids: &[String],
) -> std::collections::HashMap<String, String> {
    let ids = serde_json::to_string(ids).unwrap_or_else(|_| "[]".into());
    sqlx::query_as::<_, (String, String)>(
        "SELECT id, search_text FROM memories
         WHERE search_text IS NOT NULL AND id IN (SELECT value FROM json_each(?))",
    )
    .bind(ids)
    .fetch_all(pool)
    .await
    .map(|rows| rows.into_iter().collect())
    .unwrap_or_default()
}

/// How many full-text candidates the text ranking reads.
const TEXT_POOL: usize = 100;

/// The text the ranking reads for one query, in bytes over all candidates. A
/// synced document can be 256 KB, and a hundred of those would cost seconds;
/// under this budget a query costs tens of milliseconds at most. Candidates
/// that fit together are read whole, which is every question of LongMemEval-S
/// (at most 0.52 MB of sessions per question); otherwise each gets an equal
/// share.
const TEXT_BUDGET: usize = 1_000_000;

/// What a candidate is read up to when the budget is short, at least.
const MIN_TEXT_PER_CANDIDATE: usize = 4_000;

/// `text` up to `max` bytes, cut before the word that would cross it.
fn clip(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    match text[..end].rfind(char::is_whitespace) {
        Some(space) => &text[..space],
        None => &text[..end],
    }
}

/// What the text ranking made of the full-text candidates: their ids in the
/// new order, the ranking's verdict per id, and the rows it read.
type TextRanked = (
    Vec<String>,
    std::collections::HashMap<String, crate::text_rank::Ranked>,
    std::collections::HashMap<String, MemoryRow>,
);

/// Order the candidates the full-text index found with [`crate::text_rank`].
/// A candidate the ranking gives no score keeps its place behind the ones it
/// does, in the order the index gave, so no candidate is lost. The verdicts
/// include those candidates when they hold a word of the query.
async fn rank_text_candidates(
    pool: &SqlitePool,
    query: &str,
    candidates: Vec<String>,
) -> Result<TextRanked, AxError> {
    use std::collections::HashMap;

    if candidates.is_empty() {
        return Ok((candidates, HashMap::new(), HashMap::new()));
    }
    let rows = get_many(pool, &candidates).await?;
    let stems = stored_stems(pool, &candidates).await;
    // The title counts twice, as the full-text index weighs it up.
    let wholes: Vec<(&str, &MemoryRow, String)> = candidates
        .iter()
        .filter_map(|id| {
            rows.get(id).map(|memory| {
                let whole = format!(
                    "{0} {0} {1} {2} {3}",
                    memory.title,
                    memory.body,
                    memory.tags.join(" "),
                    memory.files.join(" ")
                );
                (id.as_str(), memory, whole)
            })
        })
        .collect();
    let total: usize = wholes.iter().map(|(_, _, whole)| whole.len()).sum();
    let cap = if total <= TEXT_BUDGET {
        usize::MAX
    } else {
        (TEXT_BUDGET / wholes.len().max(1)).max(MIN_TEXT_PER_CANDIDATE)
    };
    let texts: Vec<(&str, String, Option<String>)> = wholes
        .into_iter()
        .map(|(id, memory, mut whole)| {
            let full = whole.len().max(1);
            let kept = clip(&whole, cap).len();
            whole.truncate(kept);
            let stems = stems
                .get(id)
                .filter(|stems| !stems.is_empty())
                .map(|stems| {
                    // The same share of the stored stems as of the text.
                    let share = (stems.len() as u128 * kept as u128 / full as u128) as usize;
                    format!(
                        "{} {}",
                        crate::search_text::normalize_search_text(&memory.title),
                        clip(stems, share.max(1))
                    )
                });
            (id, whole, stems)
        })
        .collect();
    let ranked = crate::text_rank::rerank(
        texts
            .iter()
            .map(|(id, text, stems)| crate::text_rank::Candidate {
                id,
                text,
                stems: stems.as_deref(),
            }),
        query,
    );
    let mut order: Vec<String> = ranked
        .iter()
        .filter(|hit| hit.score > 0.0)
        .map(|hit| hit.id.clone())
        .collect();
    let hits: HashMap<String, crate::text_rank::Ranked> = ranked
        .into_iter()
        .map(|hit| (hit.id.clone(), hit))
        .collect();
    order.extend(
        candidates
            .iter()
            .filter(|id| hits.get(*id).is_none_or(|hit| hit.score <= 0.0))
            .cloned(),
    );
    Ok((order, hits, rows))
}

async fn recall_scoped_in(
    pool: &SqlitePool,
    query: &str,
    limit: usize,
    files: &[String],
    archive: bool,
    set: HotSet,
) -> Result<Vec<MemoryMatch>, AxError> {
    use std::collections::HashMap;

    let overfetch = (limit * 4).max(20);
    let profile = std::env::var_os("AX_MEMORY_PROFILE").is_some();
    let t0 = std::time::Instant::now();
    let expanded = if archive {
        query.to_string()
    } else {
        // PMI samples up to 2000 durable rows; skip it when the hot set is already tiny.
        let hot = hot_memory_count(pool, PMI_MIN_HOT + 1).await.unwrap_or(0);
        if hot <= PMI_MIN_HOT {
            query.to_string()
        } else {
            let pmi_extra = crate::pmi::expand_with_pmi(pool, query, 3)
                .await
                .unwrap_or_default();
            if pmi_extra.is_empty() {
                query.to_string()
            } else {
                format!("{query} {}", pmi_extra.join(" "))
            }
        }
    };
    let t_expand = t0.elapsed();
    // Archive: prefer FTS (bounded by LIMIT) and only run global KNN when FTS
    // finds nothing — full-corpus vec0 MATCH is linear in archive size.
    let t1 = std::time::Instant::now();
    let (fts_ranked, vector_ranked) = if archive {
        let fts = fts_ranking(pool, &expanded, overfetch, true, set).await?;
        let vec = if fts.is_empty() {
            vector_ranking(pool, query, overfetch, true, set).await?
        } else {
            Vec::new()
        };
        (fts, vec)
    } else if std::env::var_os("AX_MEMORY_BENCH_FTS_ONLY").is_some() {
        // Public-set evidence compare: FTS/BM25F only, no vector RRF dilution.
        let fts = fts_ranking(pool, &expanded, overfetch, false, set).await?;
        (fts, Vec::new())
    } else {
        tokio::try_join!(
            fts_ranking(pool, &expanded, overfetch.max(TEXT_POOL), false, set),
            vector_ranking(pool, query, overfetch, false, set),
        )?
    };
    // The full-text index finds the candidates; the text ranking orders them.
    let (fts_ranked, text_hits, prefetched) = if archive {
        (fts_ranked, HashMap::new(), HashMap::new())
    } else {
        let (mut order, hits, rows) = rank_text_candidates(pool, query, fts_ranked).await?;
        order.truncate(overfetch);
        (order, hits, rows)
    };
    let t_rank = t1.elapsed();
    if profile {
        eprintln!(
            "recall_scoped archive={archive} expand={t_expand:?} rank={t_rank:?} fts={} vec={}",
            fts_ranked.len(),
            vector_ranked.len()
        );
    }

    if fts_ranked.is_empty() && vector_ranked.is_empty() {
        return Ok(Vec::new());
    }

    let mut fused: HashMap<String, f64> = HashMap::new();
    for (rank, id) in fts_ranked.iter().enumerate() {
        fused.insert(
            id.clone(),
            crate::embed::WEIGHT_FTS * crate::embed::rrf_score(rank),
        );
    }
    // The vector leg is a hash of words and letter triples: it finds a typo
    // or a word form the text leg misses, and says nothing the text ranking
    // does not say better about a memory both found. So it adds the memories
    // the text leg did not find, and its weight puts the best of them below
    // the first 60 the text leg found. In the archive, where it only runs when
    // the text leg found nothing, it is the whole order.
    for (rank, id) in vector_ranked.iter().enumerate() {
        fused
            .entry(id.clone())
            .or_insert(crate::embed::WEIGHT_VECTOR * crate::embed::rrf_score(rank));
    }

    let ids: Vec<String> = fused.keys().cloned().collect();
    let symbol_hits = if files.is_empty() {
        std::collections::BTreeSet::new()
    } else {
        crate::brain::memory_ids_for_symbols(pool, files).await?
    };
    let now = now_ms();
    let ppr_boost: std::collections::HashMap<String, f64> = if archive {
        std::collections::HashMap::new()
    } else {
        let mut edges: Vec<(String, String)> = Vec::new();
        let mut seeds: Vec<String> = Vec::new();
        if !files.is_empty() {
            for path in files.iter().take(8) {
                if let Ok(ids) = sqlx::query_scalar::<_, String>(
                    "SELECT id FROM memories WHERE enabled = 1 AND files LIKE ? LIMIT 32",
                )
                .bind(format!("%{path}%"))
                .fetch_all(pool)
                .await
                {
                    seeds.extend(ids);
                }
            }
            seeds.sort();
            seeds.dedup();
            if let Ok(rows) = sqlx::query_as::<_, (String, String)>(
                "SELECT DISTINCT a.memory_id, b.memory_id
                 FROM memory_anchors a
                 JOIN memory_anchors b ON a.node_key = b.node_key AND a.memory_id < b.memory_id
                 LIMIT 2000",
            )
            .fetch_all(pool)
            .await
            {
                edges = rows;
            }
        }
        crate::pagerank::personalized_pagerank(&seeds, &edges, 0.85, 8)
    };
    let query_terms: Vec<String> = query_terms(query);
    let missing: Vec<String> = ids
        .iter()
        .filter(|id| !prefetched.contains_key(*id))
        .cloned()
        .collect();
    let mut rows = prefetched;
    rows.extend(get_many(pool, &missing).await?);
    let access_by_id = if archive {
        HashMap::new()
    } else {
        crate::access::access_times_many(pool, &ids)
            .await
            .unwrap_or_default()
    };
    let mut matches = Vec::with_capacity(ids.len());
    for id in &ids {
        if let Some(memory) = rows.remove(id) {
            // The archive exists for old memories, so age must not rank them down there.
            // Same-day memories share one decay bucket so insert-order milliseconds
            // cannot reshuffle otherwise-equal hybrid ranks.
            let same_day = now.saturating_sub(memory.updated_at) < 86_400_000;
            let decayed = if archive || same_day {
                memory.confidence
            } else {
                effective_confidence(memory.confidence, memory.updated_at, now)
            };
            let mut score = fused.get(id).copied().unwrap_or(0.0) * decayed.max(0.05) * 100.0;
            let file_hit = crate::brain::files_overlap(files, &memory.files);
            let symbol_hit = memory.tier == crate::brain::TIER_SEMANTIC && symbol_hits.contains(id);
            if file_hit || symbol_hit {
                score += crate::embed::WEIGHT_GRAPH * 100.0;
            }
            let act = if archive {
                0.0
            } else {
                let access = access_by_id.get(id).map(Vec::as_slice).unwrap_or(&[]);
                let act_raw = crate::act_r::base_level_activation(now, access, 0.5);
                if act_raw.is_finite() {
                    act_raw.max(0.0)
                } else {
                    0.0
                }
            };
            if act > 0.0 {
                score *= 1.0 + crate::fusion::W_ACT_R * act.min(1.0);
            }
            if let Some(pr) = ppr_boost.get(id) {
                if *pr > 0.0 {
                    score *= 1.0 + crate::fusion::W_GRAPH * pr.min(1.0);
                }
            }
            let why = if archive {
                None
            } else {
                let text = format!("{} {}", memory.title, memory.body).to_lowercase();
                let matched: Vec<String> = query_terms
                    .iter()
                    .filter(|t| text.contains(t.as_str()))
                    .cloned()
                    .collect();
                Some(crate::fusion::why_from_hits(
                    &matched, file_hit, symbol_hit, act,
                ))
            };
            matches.push(MemoryMatch { memory, score, why });
        }
    }
    // Coarse score buckets + id: tiny decay/float drift must not reshuffle ties.
    matches.sort_by(|a, b| {
        let sa = (a.score * 100.0).round() as i64;
        let sb = (b.score * 100.0).round() as i64;
        sb.cmp(&sa).then_with(|| a.memory.id.cmp(&b.memory.id))
    });
    later_turn_first(&mut matches);
    // Public-set evidence benches set AX_MEMORY_BENCH_RAW so ax's FTS/BM25F
    // ranking can be compared to plain BM25 without the inject abstention floor.
    if !archive && std::env::var_os("AX_MEMORY_BENCH_RAW").is_none() {
        drop_weak_matches(&mut matches, query, &text_hits);
    }
    matches.truncate(limit);
    Ok(matches)
}

/// Two turns that match a query about equally (scores within this share of each
/// other) are listed later one first.
const NEAR_TIE: f64 = 0.05;

/// Among ranked matches, turns that stand together and match about equally (each
/// within [`NEAR_TIE`] of the first of the group) are listed newest first: a later
/// statement on the same subject (a correction, the final decision) stands before
/// the ones it follows. Other kinds and clear score gaps keep their order.
pub fn later_turn_first(matches: &mut [MemoryMatch]) {
    let mut start = 0;
    while start < matches.len() {
        let top = matches[start].score;
        let mut end = start + 1;
        if matches[start].memory.kind == "turn" && top > 0.0 {
            while end < matches.len()
                && matches[end].memory.kind == "turn"
                && (top - matches[end].score).abs() <= NEAR_TIE * top
            {
                end += 1;
            }
            // Stable: turns of the same moment keep their ranked order.
            matches[start..end].sort_by_key(|a| std::cmp::Reverse(a.memory.created_at));
        }
        start = end;
    }
}

/// Keep only hits whose term coverage is close to the best hit. A looser floor
/// (0.6) let near-miss siblings pad top-3 and sink precision@3 on live vaults.
const MIN_RELATIVE_COVERAGE: f64 = 0.85;
/// Below this best-term coverage, hot recall abstains entirely (vector nearest
/// neighbors alone are not enough when the prompt barely overlaps the vault).
const MIN_ABSOLUTE_COVERAGE: f64 = 0.25;
/// Long prompts that only share a single content token with a memory are
/// treated as irrelevant for preflight inject (e.g. incidental `404`).
const MIN_ABSOLUTE_HITS_FOR_LONG_QUERY: usize = 2;
const LONG_QUERY_TERM_COUNT: usize = 4;

const COVERAGE_STOPWORDS: &[&str] = &[
    "the", "and", "for", "with", "that", "this", "from", "into", "using", "only", "how", "are",
    "was", "were", "been", "have", "has", "had", "will", "can", "may", "not", "but", "its", "you",
    "your", "our", "all", "any", "few",
    // Dutch function words: Gary asks in Dutch. "Waar haalt ax zijn embedding-modellen
    // vandaan?" counted "waar", "zijn" and "vandaan" as content, so a memory that held
    // only "modellen" fell under the coverage floor (2026-12-13 end-to-end run).
    "wat", "waar", "wanneer", "welke", "welk", "hoe", "wie", "waarom", "zijn", "heb", "hebt",
    "heeft", "hebben", "ben", "bent", "werd", "worden", "wordt", "het", "een", "van", "voor",
    "met", "over", "naar", "door", "uit", "bij", "aan", "die", "dat", "deze", "dit", "ook", "nog",
    "maar", "als", "dan", "wel", "niet", "geen", "mijn", "jouw", "jij", "jou", "hij", "zij", "wij",
    "ons", "onze", "mij", "mag", "kan", "kun", "kunt", "moet", "zou", "zal", "vandaan", "erover",
    "daar", "hier", "er",
];

fn query_terms(query: &str) -> Vec<String> {
    let mut terms: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.chars().count() >= 3)
        .map(str::to_lowercase)
        .collect();
    terms.sort();
    terms.dedup();
    terms
}

fn coverage_terms(query: &str) -> Vec<String> {
    let mut terms: Vec<String> = query_terms(query)
        .into_iter()
        .filter(|t| {
            if COVERAGE_STOPWORDS.contains(&t.as_str()) {
                return false;
            }
            // Pure numerics (`404`) match too many incidental status codes.
            if t.chars().all(|c| c.is_ascii_digit()) {
                return false;
            }
            true
        })
        .collect();
    terms.sort();
    terms.dedup();
    terms
}

/// "dropdowns" covers a memory that says "dropdown".
fn singular(term: &str) -> Option<&str> {
    term.strip_suffix('s').filter(|s| s.chars().count() >= 3)
}

/// Whether `memory` holds every content word of `query` (stop words and bare
/// numbers aside): an exact hit, as opposed to one that shares some words or
/// only the meaning. False for a query without content words.
pub fn holds_every_term(query: &str, memory: &MemoryRow) -> bool {
    let terms = coverage_terms(query);
    !terms.is_empty() && term_hit_count(&terms, memory) == terms.len()
}

fn term_hit_count(terms: &[String], memory: &MemoryRow) -> usize {
    term_hit_count_also(terms, memory, &|_| false)
}

/// As [`term_hit_count`]; `also` counts a term the text does not show.
fn term_hit_count_also(terms: &[String], memory: &MemoryRow, also: &dyn Fn(&str) -> bool) -> usize {
    let stem = std::env::var_os("AX_MEMORY_BENCH_IDENTIFIER_STEM").is_some();
    let boundary = !stem && std::env::var_os("AX_MEMORY_BENCH_IDENTIFIER_BOUNDARY").is_some();
    let affix =
        !stem && !boundary && std::env::var_os("AX_MEMORY_BENCH_IDENTIFIER_AFFIX").is_some();
    term_hits(terms, memory, stem, boundary, affix, also)
}

/// How many of `terms` the title or body of `memory` holds. `also` counts a
/// term the text does not show: one the text ranking found in another form.
fn term_hits(
    terms: &[String],
    memory: &MemoryRow,
    stem: bool,
    boundary: bool,
    affix: bool,
    also: &dyn Fn(&str) -> bool,
) -> usize {
    let raw = format!("{} {}", memory.title, memory.body);
    let text = raw.to_lowercase();
    let words: Vec<String> = if stem {
        text.split(|c: char| !c.is_alphanumeric())
            .filter(|word| word.chars().count() >= 3)
            .map(str::to_string)
            .collect()
    } else {
        Vec::new()
    };
    let raw_tokens: Vec<String> = if boundary || affix {
        raw.split(|c: char| {
            c.is_whitespace() || matches!(c, '/' | '\\' | '.' | ':' | ',' | ';' | '|' | '(' | ')')
        })
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .collect()
    } else {
        Vec::new()
    };
    terms
        .iter()
        .filter(|term| {
            text.contains(term.as_str())
                || also(term)
                || singular(term).is_some_and(|piece| text.contains(piece))
                || (stem && words.iter().any(|word| shares_identifier_stem(term, word)))
                || (boundary
                    && raw_tokens.iter().any(|token| {
                        (identifier_shaped(term) || identifier_shaped(token))
                            && shares_identifier_stem(term, token)
                    }))
                || (affix
                    && raw_tokens.iter().any(|token| {
                        (identifier_shaped(term) || identifier_shaped(token))
                            && shares_identifier_affix(term, token)
                    }))
        })
        .count()
}

/// Content-token overlap of a query against one memory. `hits` is how many
/// coverage terms occur in the title or body. `terms` is the query's coverage
/// term count after stopwords and pure numerics are removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContentOverlap {
    pub hits: usize,
    pub terms: usize,
}

pub fn content_overlap(query: &str, title: &str, body: &str) -> ContentOverlap {
    let terms = coverage_terms(query);
    let memory = MemoryRow {
        id: String::new(),
        kind: String::new(),
        title: title.to_string(),
        body: body.to_string(),
        tags: Vec::new(),
        files: Vec::new(),
        confidence: 0.0,
        source: String::new(),
        enabled: true,
        created_at: 0,
        updated_at: 0,
        tier: String::new(),
    };
    ContentOverlap {
        hits: term_hit_count(&terms, &memory),
        terms: terms.len(),
    }
}

fn normalized_identifier(token: &str) -> String {
    token
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn longest_common_substring_len(left: &str, right: &str) -> usize {
    let a = left.as_bytes();
    let b = right.as_bytes();
    if a.is_empty() || b.is_empty() {
        return 0;
    }
    let mut best = 0usize;
    let mut prev = vec![0usize; b.len() + 1];
    let mut curr = vec![0usize; b.len() + 1];
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            if a[i - 1] == b[j - 1] {
                curr[j] = prev[j - 1] + 1;
                if curr[j] > best {
                    best = curr[j];
                }
            } else {
                curr[j] = 0;
            }
        }
        std::mem::swap(&mut prev, &mut curr);
        curr.fill(0);
    }
    best
}

fn identifier_shaped(token: &str) -> bool {
    token.contains('_')
        || token.contains('-')
        || token.chars().skip(1).any(|c| c.is_ascii_uppercase())
}

/// Stem match only when the query token or the raw memory token has an
/// identifier boundary (`_`, `-`, or an internal capital). Plain words stay
/// on whole-token overlap. Not used by production recall.
pub fn identifier_boundary_hits(query: &str, title: &str, body: &str) -> usize {
    let terms = coverage_terms(query);
    let memory = MemoryRow {
        id: String::new(),
        kind: String::new(),
        title: title.to_string(),
        body: body.to_string(),
        tags: Vec::new(),
        files: Vec::new(),
        confidence: 0.0,
        source: String::new(),
        enabled: true,
        created_at: 0,
        updated_at: 0,
        tier: String::new(),
    };
    term_hits(&terms, &memory, false, true, false, &|_| false)
}

fn shares_identifier_affix(query_term: &str, memory_word: &str) -> bool {
    let left = normalized_identifier(query_term);
    let right = normalized_identifier(memory_word);
    if left.len() < 4 || right.len() < 4 {
        return false;
    }
    let prefix = left
        .bytes()
        .zip(right.bytes())
        .take_while(|(left_byte, right_byte)| left_byte == right_byte)
        .count();
    let suffix = left
        .bytes()
        .rev()
        .zip(right.bytes().rev())
        .take_while(|(left_byte, right_byte)| left_byte == right_byte)
        .count();
    let shared = prefix.max(suffix);
    let shorter = left.len().min(right.len());
    shared >= 4 && shared * 2 >= shorter
}

/// Shared prefix or suffix only, and only for an identifier-shaped token.
/// Production recall uses it only when `AX_MEMORY_BENCH_IDENTIFIER_AFFIX` is set.
pub fn identifier_affix_hits(query: &str, title: &str, body: &str) -> usize {
    let terms = coverage_terms(query);
    let memory = MemoryRow {
        id: String::new(),
        kind: String::new(),
        title: title.to_string(),
        body: body.to_string(),
        tags: Vec::new(),
        files: Vec::new(),
        confidence: 0.0,
        source: String::new(),
        enabled: true,
        created_at: 0,
        updated_at: 0,
        tier: String::new(),
    };
    term_hits(&terms, &memory, false, false, true, &|_| false)
}

fn shares_identifier_stem(query_term: &str, memory_word: &str) -> bool {
    let left = normalized_identifier(query_term);
    let right = normalized_identifier(memory_word);
    if left.len() < 4 || right.len() < 4 {
        return false;
    }
    let shared = longest_common_substring_len(&left, &right);
    let shorter = left.len().min(right.len());
    shared >= 4 && shared * 2 >= shorter
}

/// Experimental stem overlap. Production recall uses it only when
/// `AX_MEMORY_BENCH_IDENTIFIER_STEM` is set.
/// A shared piece must be at least 4 characters, one longer than the
/// tokenizer minimum of 3, and at least half the shorter identifier.
pub fn identifier_stem_hits(query: &str, title: &str, body: &str) -> usize {
    let terms = coverage_terms(query);
    let memory = MemoryRow {
        id: String::new(),
        kind: String::new(),
        title: title.to_string(),
        body: body.to_string(),
        tags: Vec::new(),
        files: Vec::new(),
        confidence: 0.0,
        source: String::new(),
        enabled: true,
        created_at: 0,
        updated_at: 0,
        tier: String::new(),
    };
    term_hits(&terms, &memory, true, false, false, &|_| false)
}

/// A hit the text ranking scores below this share of the best hit's score is
/// dropped. Chosen on the tune half of LongMemEval-S and LoCoMo as the value
/// that returns no more results than the coverage floor before it did
/// (`specs/2026-12-24-recall-ranking/EVIDENCE.md`).
const MIN_RELATIVE_TEXT_SCORE: f64 = 0.7;

/// Drop the hits that are weak next to the best one, and all of them when the
/// query barely overlaps the vault.
///
/// The gates that drop everything are those of [`drop_weak_term_matches`].
/// What is weak next to the best is read from the text ranking's score, which
/// knows a rare word from a common one: of two hits that each miss one word of
/// the query, the one that misses "the" stays and the one that misses the
/// subject goes. Counting covered words alone dropped both or neither. A hit
/// the text ranking did not score (only the vector leg found it) goes when
/// any hit has a score. Without a text ranking the coverage rule decides.
fn drop_weak_matches(
    matches: &mut Vec<MemoryMatch>,
    query: &str,
    text_hits: &std::collections::HashMap<String, crate::text_rank::Ranked>,
) {
    let relative = std::env::var_os("AX_MEMORY_BENCH_SKIP_RELATIVE_COVERAGE").is_none();
    let score = |hit: &MemoryMatch| text_hits.get(&hit.memory.id).map_or(0.0, |hit| hit.score);
    let best = matches.iter().map(score).fold(0.0, f64::max);
    if best <= 0.0 {
        drop_weak_term_matches_given(matches, query, relative, text_hits);
        return;
    }
    drop_weak_term_matches_given(matches, query, false, text_hits);
    if relative {
        matches.retain(|hit| score(hit) >= MIN_RELATIVE_TEXT_SCORE * best);
    }
}

/// Rank fusion scores rank 2 almost like rank 1, so a hit sharing one word with the query
/// survives next to a hit that matches all of them. Keep hits close to the best coverage.
/// Coverage is substring-based, so a typo like "reinstal" still covers "reinstall"; a best
/// coverage of zero (or below [`MIN_ABSOLUTE_COVERAGE`]) means nothing matches and the
/// vector leg only found noise — abstain.
#[cfg(test)]
fn drop_weak_term_matches(matches: &mut Vec<MemoryMatch>, query: &str) {
    let relative = std::env::var_os("AX_MEMORY_BENCH_SKIP_RELATIVE_COVERAGE").is_none();
    drop_weak_term_matches_with_relative(matches, query, relative);
}

#[cfg(test)]
fn drop_weak_term_matches_with_relative(
    matches: &mut Vec<MemoryMatch>,
    query: &str,
    relative: bool,
) {
    drop_weak_term_matches_given(matches, query, relative, &std::collections::HashMap::new());
}

/// As [`drop_weak_term_matches_with_relative`]. A word of the query also
/// counts as held when the text ranking found it in the memory in another
/// form ("paintings" in a memory that says "painted"), so a memory found by
/// its stem is not dropped as if nothing matched. A compound
/// (`backup-only-token`) counts only as it is written.
fn drop_weak_term_matches_given(
    matches: &mut Vec<MemoryMatch>,
    query: &str,
    relative: bool,
    text_hits: &std::collections::HashMap<String, crate::text_rank::Ranked>,
) {
    let terms = coverage_terms(query);
    if terms.is_empty() {
        matches.clear();
        return;
    }
    let stems_of: std::collections::HashMap<&str, Vec<String>> = if text_hits.is_empty() {
        std::collections::HashMap::new()
    } else {
        terms
            .iter()
            .filter(|term| term.chars().all(char::is_alphanumeric))
            .map(|term| {
                let stems = crate::search_text::normalize_search_text(term)
                    .split_whitespace()
                    .filter(|stem| stem.len() >= 3)
                    .map(str::to_string)
                    .collect();
                (term.as_str(), stems)
            })
            .collect()
    };
    let hits: Vec<usize> = matches
        .iter()
        .map(|m| match text_hits.get(&m.memory.id) {
            Some(hit) if !hit.held.is_empty() => term_hit_count_also(&terms, &m.memory, &|term| {
                stems_of
                    .get(term)
                    .is_some_and(|stems| stems.iter().any(|stem| hit.held.contains(stem)))
            }),
            _ => term_hit_count(&terms, &m.memory),
        })
        .collect();
    let coverage: Vec<f64> = hits
        .iter()
        .map(|h| *h as f64 / terms.len() as f64)
        .collect();
    let best = coverage.iter().copied().fold(0.0, f64::max);
    let best_hits = hits.iter().copied().max().unwrap_or(0);
    if best == 0.0 || best < MIN_ABSOLUTE_COVERAGE {
        matches.clear();
        return;
    }
    if terms.len() >= LONG_QUERY_TERM_COUNT && best_hits < MIN_ABSOLUTE_HITS_FOR_LONG_QUERY {
        matches.clear();
        return;
    }
    if !relative {
        return;
    }
    let mut index = 0;
    matches.retain(|_| {
        let keep = coverage[index] >= best * MIN_RELATIVE_COVERAGE;
        index += 1;
        keep
    });
}

/// Enabled memories carrying `tag` (ASCII case-insensitive), ordered by id.
/// No row cap: the shared export must see every tagged memory, however many
/// automatic rows the vault holds.
pub(crate) async fn enabled_with_tag(
    pool: &SqlitePool,
    tag: &str,
) -> Result<Vec<MemoryRow>, AxError> {
    let rows = sqlx::query_as::<_, MemoryDbRow>(sqlx::AssertSqlSafe(format!(
        "{MEMORY_SELECT} WHERE enabled = 1 AND EXISTS (
             SELECT 1 FROM json_each(CASE WHEN json_valid(memories.tags) THEN memories.tags ELSE '[]' END) t
             WHERE lower(t.value) = lower(?))
         ORDER BY id"
    )))
    .bind(tag)
    .fetch_all(pool)
    .await
    .map_err(|e| db_err(pool, e))?;
    Ok(rows.into_iter().map(row_from_db).collect())
}

pub async fn list(
    pool: &SqlitePool,
    limit: usize,
    offset: usize,
) -> Result<(Vec<MemoryRow>, i64), AxError> {
    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM memories")
        .fetch_one(pool)
        .await
        .map_err(|e| db_err(pool, e))?;
    let rows = sqlx::query_as::<_, MemoryDbRow>(sqlx::AssertSqlSafe(format!(
        "{MEMORY_SELECT} ORDER BY updated_at DESC, id DESC LIMIT ? OFFSET ?"
    )))
    .bind(limit as i64)
    .bind(offset as i64)
    .fetch_all(pool)
    .await
    .map_err(|e| db_err(pool, e))?;
    let memories = rows.into_iter().map(row_from_db).collect();
    Ok((memories, total))
}

/// One page of memories for a backup: newest first with `id` breaking ties,
/// strictly after `after` (the `updated_at` and `id` of the previous page's
/// last row) and, when `since` is set, updated after it. Keyset paging keeps
/// the page boundaries stable when rows share a timestamp or one is updated
/// while the backup runs.
pub(crate) async fn backup_page(
    conn: &mut sqlx::SqliteConnection,
    after: Option<(i64, &str)>,
    since: Option<i64>,
    limit: usize,
) -> Result<Vec<MemoryRow>, AxError> {
    let mut sql = format!("{MEMORY_SELECT} WHERE 1 = 1");
    if after.is_some() {
        sql.push_str(" AND (updated_at < ? OR (updated_at = ? AND id < ?))");
    }
    if since.is_some() {
        sql.push_str(" AND updated_at > ?");
    }
    sql.push_str(" ORDER BY updated_at DESC, id DESC LIMIT ?");
    let mut query = sqlx::query_as::<_, MemoryDbRow>(sqlx::AssertSqlSafe(sql));
    if let Some((updated_at, id)) = after {
        query = query.bind(updated_at).bind(updated_at).bind(id.to_string());
    }
    if let Some(since) = since {
        query = query.bind(since);
    }
    let rows = query
        .bind(limit as i64)
        .fetch_all(conn)
        .await
        .map_err(|e| db_err_at(None, e))?;
    Ok(rows.into_iter().map(row_from_db).collect())
}

/// Memories stored for one session, newest first.
pub async fn list_for_session(
    pool: &SqlitePool,
    session: &str,
    limit: usize,
    offset: usize,
) -> Result<(Vec<MemoryRow>, i64), AxError> {
    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM memories WHERE session_id = ?")
        .bind(session)
        .fetch_one(pool)
        .await
        .map_err(|e| db_err(pool, e))?;
    let rows = sqlx::query_as::<_, MemoryDbRow>(sqlx::AssertSqlSafe(format!(
        "{MEMORY_SELECT} WHERE session_id = ? ORDER BY updated_at DESC LIMIT ? OFFSET ?"
    )))
    .bind(session)
    .bind(limit as i64)
    .bind(offset as i64)
    .fetch_all(pool)
    .await
    .map_err(|e| db_err(pool, e))?;
    Ok((rows.into_iter().map(row_from_db).collect(), total))
}

/// Filters for [`list_filtered`]. Every field that is set must match.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemoryListFilter {
    /// Exact kind, for example `decision`.
    pub kind: Option<String>,
    /// Case-insensitive substring of the title, the body or the tags.
    pub text: Option<String>,
    /// Session id stored on the memory.
    pub session: Option<String>,
    /// Only enabled (`true`) or only disabled (`false`) memories.
    pub enabled: Option<bool>,
    /// Kept memories, automatic records, or both.
    pub scope: MemoryScope,
}

/// Which memories a list covers. "Automatic" kinds are
/// [`RECALL_ONLY_KINDS`](crate::types::RECALL_ONLY_KINDS): records ax writes by
/// itself. Every other kind was kept on purpose.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MemoryScope {
    /// Every memory.
    #[default]
    All,
    /// Only kinds that are not automatic.
    Kept,
    /// Only automatic kinds.
    Automatic,
}

impl MemoryScope {
    /// The scope named `kept`, `automatic` or `all`; `None` for anything else.
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "all" => Some(Self::All),
            "kept" => Some(Self::Kept),
            "automatic" => Some(Self::Automatic),
            _ => None,
        }
    }
}

/// `LIKE … ESCAPE '\'` pattern for a lower-cased substring.
fn contains_pattern(text: &str) -> String {
    let escaped = text
        .to_lowercase()
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{}%", bounded_like_text(&escaped))
}

/// SQLite refuses a LIKE pattern over 50,000 bytes. A longer escaped text is cut
/// at a character boundary, never in the middle of an escape, so a very long
/// query is answered (by its start) instead of failing with a database error.
pub(crate) fn bounded_like_text(escaped: &str) -> &str {
    const MAX_BYTES: usize = 40_000;
    if escaped.len() <= MAX_BYTES {
        return escaped;
    }
    let mut end = MAX_BYTES;
    while !escaped.is_char_boundary(end) {
        end -= 1;
    }
    let cut = &escaped[..end];
    // An odd run of trailing backslashes is half an escape: drop the last one.
    let trailing = cut.len() - cut.trim_end_matches('\\').len();
    if trailing % 2 == 1 {
        &cut[..cut.len() - 1]
    } else {
        cut
    }
}

/// The `WHERE` clause of `filter` and the values it binds, in order. `kind`
/// is left out when `with_kind` is false. Every clause is a fixed string with
/// `?` placeholders.
fn list_condition(filter: &MemoryListFilter, with_kind: bool) -> (String, Vec<String>) {
    let mut clauses: Vec<&str> = Vec::new();
    let mut binds: Vec<String> = Vec::new();
    if let Some(kind) = filter.kind.as_deref().filter(|_| with_kind) {
        clauses.push("kind = ?");
        binds.push(kind.to_string());
    }
    match filter.scope {
        MemoryScope::All => {}
        MemoryScope::Kept => clauses.push(concat!(
            "kind NOT IN ",
            crate::types::recall_only_kinds_sql!()
        )),
        MemoryScope::Automatic => {
            clauses.push(concat!("kind IN ", crate::types::recall_only_kinds_sql!()))
        }
    }
    if let Some(session) = filter.session.as_deref() {
        clauses.push("session_id = ?");
        binds.push(session.to_string());
    }
    match filter.enabled {
        Some(true) => clauses.push("enabled = 1"),
        Some(false) => clauses.push("enabled = 0"),
        None => {}
    }
    if let Some(text) = filter.text.as_deref().filter(|t| !t.is_empty()) {
        clauses.push(
            "(lower(title) LIKE ? ESCAPE '\\' OR lower(body) LIKE ? ESCAPE '\\' \
             OR lower(tags) LIKE ? ESCAPE '\\')",
        );
        let pattern = contains_pattern(text);
        binds.extend(std::iter::repeat_n(pattern, 3));
    }
    let condition = if clauses.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", clauses.join(" AND "))
    };
    (condition, binds)
}

/// How many memories of each kind match `filter`, sorted by kind. The `kind`
/// of the filter is ignored, so the counts still name the other kinds while one
/// is selected. A kind without matches is absent.
pub async fn kind_counts(
    pool: &SqlitePool,
    filter: &MemoryListFilter,
) -> Result<Vec<(String, i64)>, AxError> {
    let (condition, binds) = list_condition(filter, false);
    let sql = format!("SELECT kind, COUNT(*) FROM memories{condition} GROUP BY kind ORDER BY kind");
    let mut query = sqlx::query_as::<_, (String, i64)>(sqlx::AssertSqlSafe(sql));
    for value in &binds {
        query = query.bind(value);
    }
    query.fetch_all(pool).await.map_err(|e| db_err(pool, e))
}

/// Memories matching `filter`, newest first, with the number of matches.
pub async fn list_filtered(
    pool: &SqlitePool,
    filter: &MemoryListFilter,
    limit: usize,
    offset: usize,
) -> Result<(Vec<MemoryRow>, i64), AxError> {
    let (condition, binds) = list_condition(filter, true);
    let count_sql = format!("SELECT COUNT(*) FROM memories{condition}");
    let mut count = sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(count_sql));
    for value in &binds {
        count = count.bind(value);
    }
    let total = count.fetch_one(pool).await.map_err(|e| db_err(pool, e))?;
    let rows_sql =
        format!("{MEMORY_SELECT}{condition} ORDER BY updated_at DESC, id DESC LIMIT ? OFFSET ?");
    let mut rows = sqlx::query_as::<_, MemoryDbRow>(sqlx::AssertSqlSafe(rows_sql));
    for value in &binds {
        rows = rows.bind(value);
    }
    let rows = rows
        .bind(i64::try_from(limit).unwrap_or(i64::MAX))
        .bind(i64::try_from(offset).unwrap_or(i64::MAX))
        .fetch_all(pool)
        .await
        .map_err(|e| db_err(pool, e))?;
    Ok((rows.into_iter().map(row_from_db).collect(), total))
}

/// Every memory of `kind`, newest first, unranked and without a cap: a full
/// listing for a dedupe pass or an export, where a ranked recall would stop at
/// its limit. Paged so a large vault is never one query.
pub async fn all_of_kind(pool: &SqlitePool, kind: &str) -> Result<Vec<MemoryMatch>, AxError> {
    const PAGE: usize = 500;
    let filter = MemoryListFilter {
        kind: Some(kind.to_string()),
        ..MemoryListFilter::default()
    };
    let mut out = Vec::new();
    loop {
        let (rows, total) = list_filtered(pool, &filter, PAGE, out.len()).await?;
        let got = rows.len();
        out.extend(rows.into_iter().map(|memory| MemoryMatch {
            memory,
            score: 1.0,
            why: None,
        }));
        if got < PAGE || out.len() as i64 >= total {
            break;
        }
    }
    Ok(out)
}

/// Session id stored on each memory. Missing ids are omitted.
pub async fn session_ids(
    pool: &SqlitePool,
    ids: &[String],
) -> Result<std::collections::HashMap<String, String>, AxError> {
    let mut found = std::collections::HashMap::new();
    for chunk in ids.chunks(200) {
        if chunk.is_empty() {
            continue;
        }
        let marks = vec!["?"; chunk.len()].join(", ");
        let sql =
            format!("SELECT id, COALESCE(session_id, '') FROM memories WHERE id IN ({marks})");
        let mut query = sqlx::query_as::<_, (String, String)>(sqlx::AssertSqlSafe(sql));
        for id in chunk {
            query = query.bind(id);
        }
        let rows = query.fetch_all(pool).await.map_err(|e| db_err(pool, e))?;
        for (id, session) in rows {
            found.insert(id, session);
        }
    }
    Ok(found)
}

/// The session and turn each of `ids` was written in: `(session_id, turn_id)`,
/// either empty when the memory has none.
pub async fn origins(
    pool: &SqlitePool,
    ids: &[String],
) -> Result<std::collections::HashMap<String, (String, String)>, AxError> {
    let mut found = std::collections::HashMap::new();
    for chunk in ids.chunks(200) {
        if chunk.is_empty() {
            continue;
        }
        let marks = vec!["?"; chunk.len()].join(", ");
        let sql = format!(
            "SELECT id, COALESCE(session_id, ''), COALESCE(turn_id, '') FROM memories WHERE id IN ({marks})"
        );
        let mut query = sqlx::query_as::<_, (String, String, String)>(sqlx::AssertSqlSafe(sql));
        for id in chunk {
            query = query.bind(id);
        }
        let rows = query.fetch_all(pool).await.map_err(|e| db_err(pool, e))?;
        for (id, session, turn) in rows {
            found.insert(id, (session, turn));
        }
    }
    Ok(found)
}

/// The id of the memory a CLI turn writes: fixed by its session and its turn.
pub fn turn_memory_id(session: &str, turn: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(format!("{session}:{turn}").as_bytes());
    let hex: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!("turn-{hex}")
}

/// The enabled memories written in a session, in one of its turns, or in a
/// turn named alone, newest first. A turn memory stored before turns were
/// recorded on the row is found by its id and gets its turn recorded.
pub async fn memories_of(
    pool: &SqlitePool,
    session: Option<&str>,
    turn: Option<&str>,
    limit: usize,
) -> Result<Vec<MemoryRow>, AxError> {
    let session = session.map(str::trim).filter(|s| !s.is_empty());
    let turn = turn.map(str::trim).filter(|s| !s.is_empty());
    let limit = limit.clamp(1, 500) as i64;
    let rows = match (session, turn) {
        (None, None) => return Ok(Vec::new()),
        (Some(session), Some(turn)) => {
            let turn_memory = turn_memory_id(session, turn);
            sqlx::query(
                "UPDATE memories SET turn_id = ?1 WHERE id = ?2 AND session_id = ?3 AND COALESCE(turn_id, '') = ''",
            )
            .bind(turn)
            .bind(&turn_memory)
            .bind(session)
            .execute(pool)
            .await
            .map_err(|e| db_err(pool, e))?;
            sqlx::query_as::<_, MemoryDbRow>(sqlx::AssertSqlSafe(format!(
                "{MEMORY_SELECT} WHERE enabled = 1 AND session_id = ? AND (turn_id = ? OR id = ?) \
                 ORDER BY created_at DESC, id LIMIT ?"
            )))
            .bind(session)
            .bind(turn)
            .bind(turn_memory)
            .bind(limit)
            .fetch_all(pool)
            .await
        }
        (Some(session), None) => {
            sqlx::query_as::<_, MemoryDbRow>(sqlx::AssertSqlSafe(format!(
                "{MEMORY_SELECT} WHERE enabled = 1 AND session_id = ? \
                 ORDER BY created_at DESC, id LIMIT ?"
            )))
            .bind(session)
            .bind(limit)
            .fetch_all(pool)
            .await
        }
        (None, Some(turn)) => {
            sqlx::query_as::<_, MemoryDbRow>(sqlx::AssertSqlSafe(format!(
                "{MEMORY_SELECT} WHERE enabled = 1 AND turn_id = ? \
                 ORDER BY created_at DESC, id LIMIT ?"
            )))
            .bind(turn)
            .bind(limit)
            .fetch_all(pool)
            .await
        }
    }
    .map_err(|e| db_err(pool, e))?;
    Ok(rows.into_iter().map(row_from_db).collect())
}

/// The memories whose file list names `file` (a path, or a part of one), newest
/// first: `ax recall --file` without a query lists them.
pub async fn memories_with_file(
    pool: &SqlitePool,
    file: &str,
    limit: usize,
) -> Result<Vec<MemoryRow>, AxError> {
    let file = file.trim();
    if file.is_empty() {
        return Ok(Vec::new());
    }
    let limit = limit.clamp(1, 500) as i64;
    let rows = sqlx::query_as::<_, MemoryDbRow>(sqlx::AssertSqlSafe(format!(
        "{MEMORY_SELECT} WHERE enabled = 1 AND instr(files, ?) > 0 \
         ORDER BY created_at DESC, id LIMIT ?"
    )))
    .bind(file)
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(|e| db_err(pool, e))?;
    Ok(rows.into_iter().map(row_from_db).collect())
}

/// Lightweight title catalog for stable wiki-link disambiguation. Bodies, tags
/// and file lists are fetched by ID only for selected targets.
pub async fn link_catalog(pool: &SqlitePool) -> Result<Vec<MemoryRow>, AxError> {
    // Automatic change records (`file_change`, `graph_diff`) are never link
    // targets but can be nearly every row: at 428k memories loading them took
    // 3.2 s of each preflight. The three ranges skip exactly those two kinds
    // and let SQLite use idx_memories_kind, where `NOT IN` scans the table.
    let rows: Vec<(String, String, String, i64, i64, i64, String)> = sqlx::query_as(
        "SELECT id, kind, title, created_at, updated_at, enabled, COALESCE(tier, 't2') FROM memories
         WHERE kind < 'file_change'
            OR (kind > 'file_change' AND kind < 'graph_diff')
            OR kind > 'graph_diff'
         ORDER BY created_at, id"
    ).fetch_all(pool).await.map_err(|e| db_err(pool, e))?;
    Ok(rows
        .into_iter()
        .map(
            |(id, kind, title, created_at, updated_at, enabled, tier)| MemoryRow {
                id,
                kind,
                title,
                body: String::new(),
                tags: vec![],
                files: vec![],
                confidence: 1.0,
                source: String::new(),
                enabled: enabled != 0,
                created_at,
                updated_at,
                tier,
            },
        )
        .collect())
}

pub async fn get(pool: &SqlitePool, id: &str) -> Result<Option<MemoryRow>, AxError> {
    let row = sqlx::query_as::<_, MemoryDbRow>(sqlx::AssertSqlSafe(format!(
        "{MEMORY_SELECT} WHERE id = ?"
    )))
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(|e| db_err(pool, e))?;
    Ok(row.map(row_from_db))
}

/// Many memories by id in one query. Unknown ids are absent from the map.
pub(crate) async fn get_many(
    pool: &SqlitePool,
    ids: &[String],
) -> Result<std::collections::HashMap<String, MemoryRow>, AxError> {
    if ids.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    let ids = serde_json::to_string(ids).unwrap_or_else(|_| "[]".into());
    let rows = sqlx::query_as::<_, MemoryDbRow>(sqlx::AssertSqlSafe(format!(
        "{MEMORY_SELECT} WHERE id IN (SELECT value FROM json_each(?))"
    )))
    .bind(ids)
    .fetch_all(pool)
    .await
    .map_err(|e| db_err(pool, e))?;
    Ok(rows
        .into_iter()
        .map(row_from_db)
        .map(|row| (row.id.clone(), row))
        .collect())
}

pub async fn set_enabled(pool: &SqlitePool, id: &str, enabled: bool) -> Result<bool, AxError> {
    let result = sqlx::query("UPDATE memories SET enabled = ? WHERE id = ?")
        .bind(if enabled { 1 } else { 0 })
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| db_err(pool, e))?;
    Ok(result.rows_affected() > 0)
}

pub async fn update(pool: &SqlitePool, id: &str, input: RememberInput) -> Result<bool, AxError> {
    let Some(existing) = get(pool, id).await? else {
        return Ok(false);
    };
    let (vector, model) = crate::embed::embed_labeled(&format!(
        "{} {} {}",
        input.title,
        input.body,
        input.tags.join(" ")
    ));
    let embedding = crate::embed::embedding_to_blob(&vector);
    let kind = input
        .kind
        .filter(|kind| !kind.is_empty())
        .unwrap_or_else(|| existing.kind.clone());
    let row = MemoryRow {
        title: input.title.trim().to_string(),
        body: input.body,
        kind,
        tags: input.tags,
        files: input.files,
        confidence: 1.0,
        updated_at: now_ms(),
        ..existing.clone()
    };
    let derived = DerivedColumns::of(&row);
    let status = content_status(&row);
    let tags = serde_json::to_string(&row.tags).unwrap_or_else(|_| "[]".into());
    let files = serde_json::to_string(&row.files).unwrap_or_else(|_| "[]".into());
    let result = retry_locked(|| {
        sqlx::query(
            r#"UPDATE memories
               SET title = ?, body = ?, kind = ?, tags = ?, files = ?,
                   confidence = 1.0, updated_at = ?,
                   embedding = ?, embedding_model = ?,
                   origin = ?, trust_level = ?, search_text = ?, instruction_like = ?,
                   status = CASE WHEN status IN ('active', 'foreign') THEN ? ELSE status END
               WHERE id = ?"#,
        )
        .bind(&row.title)
        .bind(&row.body)
        .bind(&row.kind)
        .bind(&tags)
        .bind(&files)
        .bind(row.updated_at)
        .bind(embedding.clone())
        .bind(model)
        .bind(&derived.origin)
        .bind(derived.trust_level)
        .bind(&derived.search_text)
        .bind(derived.instruction_like)
        .bind(status)
        .bind(id)
        .execute(pool)
    })
    .await
    .map_err(|e| db_err(pool, e))?;
    if result.rows_affected() == 0 {
        return Ok(false);
    }
    drop_anchors_for_removed_files(pool, id, &existing.files, &row.files).await?;
    crate::brain::register_cues(pool, &row, &[]).await?;
    let _ = crate::anchors::auto_attach_memory(pool, id).await;
    if row.tier == crate::brain::TIER_ARCHIVE {
        crate::brain::index_archive_vector(pool, id).await?;
    }
    Ok(true)
}

/// Remove the anchors a memory holds on nodes of files it no longer lists.
async fn drop_anchors_for_removed_files(
    pool: &SqlitePool,
    id: &str,
    before: &[String],
    after: &[String],
) -> Result<(), AxError> {
    for file in before.iter().filter(|file| !after.contains(file)) {
        sqlx::query(
            "DELETE FROM memory_anchors WHERE memory_id = ?1 AND node_key IN (
                 SELECT id FROM nodes WHERE file_path = ?2
                 UNION SELECT node_key FROM graph_node_versions WHERE file_path = ?2)",
        )
        .bind(id)
        .bind(file)
        .execute(pool)
        .await
        .map_err(|e| db_err(pool, e))?;
    }
    Ok(())
}

/// Memories whose embedding is very close to `text` — used to flag possible
/// duplicates or contradictions when saving new knowledge.
pub async fn find_similar(
    pool: &SqlitePool,
    text: &str,
    exclude_id: Option<&str>,
    threshold: f32,
    limit: usize,
) -> Result<Vec<MemoryMatch>, AxError> {
    let (query_embedding, _) = crate::embed::embed_labeled(text);
    let scored = top_by_cosine(
        pool,
        "SELECT id, embedding FROM memories
         WHERE embedding IS NOT NULL AND enabled = 1
           AND COALESCE(tier, 't2') != 't3'",
        &query_embedding,
        limit,
        |id, sim| exclude_id != Some(id) && sim >= threshold,
    )
    .await?;

    let mut out = Vec::with_capacity(scored.len());
    for (id, sim) in scored {
        if let Some(memory) = get(pool, &id).await? {
            out.push(MemoryMatch {
                memory,
                score: sim as f64,
                why: None,
            });
        }
    }
    Ok(out)
}

/// Remove a memory and every row that points at it: cues, links, anchors,
/// access log and its archive vector. All in one transaction.
pub async fn delete(pool: &SqlitePool, id: &str) -> Result<bool, AxError> {
    retry_locked(|| delete_with_dependents(pool, id))
        .await
        .map_err(|e| db_err(pool, e))
}

async fn delete_with_dependents(pool: &SqlitePool, id: &str) -> Result<bool, sqlx::Error> {
    // Reads `memory_vec_map` before the first delete: BEGIN IMMEDIATE takes the
    // write lock up front and waits for another writer, where a deferred
    // transaction would fail its upgrade at once and lean on `retry_locked`.
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let vec_rowid: Option<i64> =
        match sqlx::query_scalar("SELECT rowid FROM memory_vec_map WHERE memory_id = ?")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await
        {
            Ok(row) => row,
            Err(error) if error.to_string().contains("no such table") => None,
            Err(error) => return Err(error),
        };
    if let Some(rowid) = vec_rowid {
        sqlx::query("DELETE FROM memory_vec WHERE rowid = ?")
            .bind(rowid)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM memory_vec_map WHERE memory_id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    for sql in [
        "DELETE FROM memory_cues WHERE memory_id = ?1",
        "DELETE FROM memory_links WHERE from_id = ?1 OR to_id = ?1",
        "DELETE FROM memory_anchors WHERE memory_id = ?1",
        "DELETE FROM memory_access WHERE memory_id = ?1",
    ] {
        sqlx::query(sql).bind(id).execute(&mut *tx).await?;
    }
    let result = sqlx::query("DELETE FROM memories WHERE id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(result.rows_affected() > 0)
}

/// Remove a memory and every index row that points at it, then tombstone the id
/// so import/restore/repair/sync cannot bring it back.
pub async fn purge_memory(pool: &SqlitePool, id: &str) -> Result<bool, AxError> {
    let id = id.trim();
    if id.is_empty() {
        return Ok(false);
    }
    if !delete(pool, id).await? {
        return Ok(false);
    }
    let now = now_ms();
    sqlx::query("INSERT OR IGNORE INTO memory_tombstones (memory_id, purged_at) VALUES (?, ?)")
        .bind(id)
        .bind(now)
        .execute(pool)
        .await
        .map_err(|e| db_err(pool, e))?;
    Ok(true)
}

/// Ids purged per transaction by [`purge_memories`].
pub const PURGE_BATCH: usize = 500;

/// [`purge_memory`] for many ids: the same rows go and the same tombstones are
/// written, one transaction per [`PURGE_BATCH`] ids. `memory_cues` has no index
/// on `memory_id`, so a per-id delete scans the whole cue table once per id; a
/// batch scans it once. Each batch takes the write lock up front
/// (`BEGIN IMMEDIATE`) and is retried while another ax process holds it, so it
/// runs next to a live MCP server or watcher. Returns how many memories were
/// removed. `on_batch(done, total)` runs after each committed batch.
pub async fn purge_memories(
    pool: &SqlitePool,
    ids: &[String],
    on_batch: &mut dyn FnMut(usize, usize),
) -> Result<usize, AxError> {
    let ids: Vec<&str> = ids
        .iter()
        .map(|id| id.trim())
        .filter(|id| !id.is_empty())
        .collect();
    let total = ids.len();
    let mut purged = 0usize;
    let mut done = 0usize;
    for chunk in ids.chunks(PURGE_BATCH) {
        let json = serde_json::to_string(chunk).map_err(|e| AxError::Other(e.to_string()))?;
        purged += ax_db::with_busy_retry(|| purge_batch(pool, &json))
            .await
            .map_err(|e| db_err(pool, e))?;
        done += chunk.len();
        on_batch(done, total);
    }
    Ok(purged)
}

/// One [`purge_memories`] batch; `ids_json` is a JSON array of ids.
async fn purge_batch(pool: &SqlitePool, ids_json: &str) -> Result<usize, sqlx::Error> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let existing: Vec<String> =
        sqlx::query_scalar("SELECT id FROM memories WHERE id IN (SELECT value FROM json_each(?))")
            .bind(ids_json)
            .fetch_all(&mut *tx)
            .await?;
    if existing.is_empty() {
        tx.commit().await?;
        return Ok(0);
    }
    let json = serde_json::to_string(&existing).unwrap_or_else(|_| "[]".into());
    // The vector tables are optional (no such table on some builds), as in purge_memory.
    let _ = sqlx::query(
        "DELETE FROM memory_vec WHERE rowid IN
         (SELECT rowid FROM memory_vec_map WHERE memory_id IN (SELECT value FROM json_each(?)))",
    )
    .bind(&json)
    .execute(&mut *tx)
    .await;
    let _ = sqlx::query(
        "DELETE FROM memory_vec_map WHERE memory_id IN (SELECT value FROM json_each(?))",
    )
    .bind(&json)
    .execute(&mut *tx)
    .await;
    for sql in [
        "DELETE FROM memory_cues WHERE memory_id IN (SELECT value FROM json_each(?1))",
        "DELETE FROM memory_links WHERE from_id IN (SELECT value FROM json_each(?1))
            OR to_id IN (SELECT value FROM json_each(?1))",
    ] {
        sqlx::query(sql).bind(&json).execute(&mut *tx).await?;
    }
    let deleted = sqlx::query("DELETE FROM memories WHERE id IN (SELECT value FROM json_each(?))")
        .bind(&json)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT OR IGNORE INTO memory_tombstones (memory_id, purged_at)
         SELECT value, ? FROM json_each(?)",
    )
    .bind(now_ms())
    .bind(&json)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(deleted.rows_affected() as usize)
}

/// Backfill empty `search_text` and rebuild `memories_fts` from the memories table.
pub async fn reindex_memory_fts(pool: &SqlitePool) -> Result<u64, AxError> {
    let rows: Vec<(String, String, String, String, String)> = sqlx::query_as(
        "SELECT id, title, body, tags, files FROM memories
         WHERE search_text IS NULL OR trim(search_text) = ''",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| db_err(pool, e))?;
    let mut updated = 0u64;
    for (id, title, body, tags_json, files_json) in rows {
        let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();
        let files: Vec<String> = serde_json::from_str(&files_json).unwrap_or_default();
        let search = crate::search_text::normalize_search_text(&format!(
            "{} {} {} {}",
            title,
            body,
            tags.join(" "),
            files.join(" ")
        ));
        let result = sqlx::query("UPDATE memories SET search_text = ? WHERE id = ?")
            .bind(&search)
            .bind(&id)
            .execute(pool)
            .await
            .map_err(|e| db_err(pool, e))?;
        updated += result.rows_affected();
    }
    sqlx::query("INSERT INTO memories_fts(memories_fts) VALUES('rebuild')")
        .execute(pool)
        .await
        .map_err(|e| db_err(pool, e))?;
    Ok(updated)
}

#[cfg(test)]
mod tests {
    #[test]
    fn very_common_terms_leave_the_hot_search() {
        let terms = vec![
            ("\"changed\"".to_string(), 133_000),
            ("\"preflight\"".to_string(), 3_146),
            ("\"memory\"".to_string(), 30_000),
        ];
        // 428k memories: the cutoff is 5% = 21,400.
        assert_eq!(
            super::informative_terms(&terms, 428_000),
            vec!["\"preflight\"".to_string()]
        );
        // A small store keeps every term (the floor is 2000 memories).
        let small = vec![("\"a1\"".to_string(), 1_500), ("\"b2\"".to_string(), 10)];
        assert_eq!(super::informative_terms(&small, 3_000).len(), 2);
        // All common: the rarest stays.
        let all = vec![("\"x\"".to_string(), 90_000), ("\"y\"".to_string(), 50_000)];
        assert_eq!(
            super::informative_terms(&all, 428_000),
            vec!["\"y\"".to_string()]
        );
    }

    use super::*;

    #[test]
    fn fts_query_drops_stop_words_and_short_tokens() {
        let q = fts_query_from_text("the fix of db in x").unwrap();
        assert!(q.contains("\"fix\""), "got {q}");
        // Lexicon expands fix → repair/herstel/oplossen for bilingual recall.
        assert!(
            q.contains("\"repair\"") || q.contains("\"herstel\""),
            "got {q}"
        );
        assert!(!q.contains("\"the\""), "got {q}");
        assert!(fts_query_from_text("a of in").is_none());
    }

    #[test]
    fn fts_query_adds_the_stem_of_a_word_and_keeps_a_compound_whole() {
        let q = fts_query_from_text("paintings backup-only-token").unwrap();
        assert!(q.contains("\"paintings\""), "got {q}");
        assert!(
            q.contains("\"paint\""),
            "a memory that says painted holds the stem, not the plural: {q}"
        );
        assert!(q.contains("\"backup-only-token\""), "got {q}");
        assert!(
            !q.contains("\"backup\"") && !q.contains("\"token\""),
            "the parts of a compound would each match on their own: {q}"
        );
        let archive = fts_query_from_text_mode("paintings researched", true).unwrap();
        assert_eq!(
            archive, "\"paintings\" AND \"researched\"",
            "the archive asks for every word as it was typed"
        );
    }

    #[test]
    fn clip_cuts_before_the_word_that_crosses_the_limit() {
        assert_eq!(clip("alpha beta", 64), "alpha beta");
        assert_eq!(clip("alpha beta gamma", 12), "alpha beta");
        assert_eq!(clip("één twee", 2), "é", "never inside a character");
        assert_eq!(clip("abcdef", 3), "abc", "one long word is cut");
    }

    fn text_hit(id: &str, score: f64) -> (String, crate::text_rank::Ranked) {
        (
            id.to_string(),
            crate::text_rank::Ranked {
                id: id.into(),
                score,
                held: Vec::new(),
            },
        )
    }

    fn titled(id: &str, title: &str) -> MemoryMatch {
        MemoryMatch {
            memory: MemoryRow {
                id: id.into(),
                kind: "note".into(),
                title: title.into(),
                body: String::new(),
                tags: vec![],
                files: vec![],
                confidence: 1.0,
                source: "test".into(),
                enabled: true,
                created_at: 1,
                updated_at: 1,
                tier: "t2".into(),
            },
            score: 1.0,
            why: None,
        }
    }

    #[test]
    fn a_hit_far_below_the_best_text_score_is_dropped_and_a_close_one_stays() {
        let query = "alpha beta gamma delta";
        let mut matches = vec![
            titled("best", "alpha beta gamma delta"),
            titled("close", "alpha beta gamma"),
            titled("far", "alpha"),
            titled("vector-only", "alpha beta"),
        ];
        let hits: std::collections::HashMap<_, _> = [
            text_hit("best", 10.0),
            text_hit("close", 7.5),
            text_hit("far", 3.0),
        ]
        .into_iter()
        .collect();
        drop_weak_matches(&mut matches, query, &hits);
        let kept: Vec<&str> = matches.iter().map(|hit| hit.memory.id.as_str()).collect();
        assert_eq!(
            kept,
            ["best", "close"],
            "0.7 of the best score is the floor; a hit without a text score goes"
        );
    }

    #[test]
    fn without_a_text_score_the_coverage_rule_decides() {
        let query = "alpha beta gamma delta";
        let mut matches = vec![
            titled("best", "alpha beta gamma delta"),
            titled("close", "alpha beta gamma"),
        ];
        drop_weak_matches(&mut matches, query, &std::collections::HashMap::new());
        let kept: Vec<&str> = matches.iter().map(|hit| hit.memory.id.as_str()).collect();
        assert_eq!(kept, ["best"], "3 of 4 words is under 0.85 of the best");
    }

    #[test]
    fn a_text_score_does_not_save_a_query_that_barely_overlaps_the_vault() {
        let mut matches = vec![titled("spotify", "callback 404")];
        let hits: std::collections::HashMap<_, _> =
            [text_hit("spotify", 4.0)].into_iter().collect();
        drop_weak_matches(
            &mut matches,
            "medieval lute tablature for imaginary symphony 404",
            &hits,
        );
        assert!(
            matches.is_empty(),
            "the gates that abstain stay as they were"
        );
    }

    #[test]
    fn decay_halves_after_half_life() {
        let now = 1_000_000_000_000_i64;
        let ninety_days_ago = now - (90 * 86_400_000);
        let decayed = effective_confidence(1.0, ninety_days_ago, now);
        assert!((decayed - 0.5).abs() < 0.01, "got {decayed}");
    }
    #[test]
    fn coverage_terms_drop_stopwords_and_pure_numerics() {
        let terms = coverage_terms("the medieval lute for symphony #404 using only tabs");
        assert!(!terms.iter().any(|t| t == "the"
            || t == "for"
            || t == "using"
            || t == "only"
            || t == "404"));
        assert!(terms.iter().any(|t| t == "medieval"));
        assert!(terms.iter().any(|t| t == "symphony"));
    }

    #[test]
    fn coverage_terms_drop_dutch_function_words() {
        let terms = coverage_terms("Waar haalt ax zijn embedding-modellen vandaan?");
        assert_eq!(terms, ["embedding", "haalt", "modellen"]);
        let terms = coverage_terms("Welke regel heb ik ingesteld voor screenshots?");
        assert_eq!(terms, ["ingesteld", "regel", "screenshots"]);
    }

    /// A decision corrected twice: the three turns match about equally, so the
    /// final one stands first, then the correction, then the first statement. A
    /// clearly better match and a memory of another kind keep their place.
    #[test]
    fn near_tied_turns_are_listed_newest_first() {
        fn hit(id: &str, kind: &str, score: f64, created_at: i64) -> MemoryMatch {
            MemoryMatch {
                memory: MemoryRow {
                    id: id.into(),
                    kind: kind.into(),
                    title: id.into(),
                    body: String::new(),
                    tags: vec![],
                    files: vec![],
                    confidence: 1.0,
                    source: "test".into(),
                    enabled: true,
                    created_at,
                    updated_at: created_at,
                    tier: "t2".into(),
                },
                score,
                why: None,
            }
        }
        let ids = |m: &[MemoryMatch]| m.iter().map(|x| x.memory.id.clone()).collect::<Vec<_>>();
        // The scores a real run gave for the three turns.
        let mut matches = vec![
            hit("correction", "turn", 1.303, 23),
            hit("first", "turn", 1.298, 3),
            hit("final", "turn", 1.27, 47),
        ];
        later_turn_first(&mut matches);
        assert_eq!(ids(&matches), ["final", "correction", "first"]);
        let mut matches = vec![
            hit("best", "turn", 2.0, 1),
            hit("old", "turn", 1.30, 2),
            hit("new", "turn", 1.29, 9),
            hit("note", "decision", 1.29, 20),
            hit("after", "turn", 1.29, 30),
            hit("weaker", "turn", 1.20, 40),
        ];
        later_turn_first(&mut matches);
        assert_eq!(
            ids(&matches),
            ["best", "new", "old", "note", "after", "weaker"],
            "a turn clearly below the group does not pass it"
        );
    }

    #[test]
    fn skipping_relative_coverage_keeps_a_partial_hit_and_still_abstains_on_digits() {
        fn row(id: &str, title: &str) -> MemoryRow {
            MemoryRow {
                id: id.into(),
                kind: "note".into(),
                title: title.into(),
                body: String::new(),
                tags: vec![],
                files: vec![],
                confidence: 1.0,
                source: "test".into(),
                enabled: true,
                created_at: 1,
                updated_at: 1,
                tier: "t2".into(),
            }
        }
        let mut matches = vec![
            MemoryMatch {
                memory: row("strong", "alpha beta gamma delta"),
                score: 1.0,
                why: None,
            },
            MemoryMatch {
                memory: row("weak", "alpha"),
                score: 0.4,
                why: None,
            },
        ];
        drop_weak_term_matches_with_relative(&mut matches, "alpha beta gamma delta", false);
        assert_eq!(matches.len(), 2);
        let mut digits = vec![MemoryMatch {
            memory: row("spotify", "callback 404"),
            score: 0.9,
            why: None,
        }];
        drop_weak_term_matches_with_relative(
            &mut digits,
            "medieval lute tablature for imaginary symphony 404",
            false,
        );
        assert!(digits.is_empty());
    }

    #[test]
    fn drop_weak_clears_single_token_overlap_on_long_prompts() {
        let memory = MemoryRow {
            id: "m1".into(),
            kind: "note".into(),
            title: "Spotify callback".into(),
            body: "smoke observed 404 on /callback".into(),
            tags: vec![],
            files: vec![],
            confidence: 1.0,
            source: "test".into(),
            enabled: true,
            created_at: 1,
            updated_at: 1,
            tier: "t2".into(),
        };
        let mut matches = vec![MemoryMatch {
            memory,
            score: 0.9,
            why: None,
        }];
        drop_weak_term_matches(
            &mut matches,
            "medieval lute tablature for imaginary symphony #404",
        );
        assert!(matches.is_empty());
    }

    #[test]
    fn content_overlap_separates_digits_one_token_and_two_tokens() {
        let digits = content_overlap(
            "medieval lute tablature for imaginary symphony 404",
            "callback 404",
            "",
        );
        assert_eq!(digits.hits, 0);
        assert!(digits.terms >= 4);

        let one = content_overlap(
            "bake a cake using only hexadecimal integers",
            "hexadecimal fingerprints",
            "",
        );
        assert_eq!(one.hits, 1);
        assert!(one.terms >= 4);

        let two = content_overlap(
            "quartz basalt granite marble schist gneiss slate chalk flint",
            "quartz basalt",
            "",
        );
        assert_eq!(two.hits, 2);
        assert_eq!(two.terms, 9);
        assert!((two.hits as f64) / (two.terms as f64) < 0.25);
    }

    #[test]
    fn identifier_stem_keeps_loadturn_and_rejects_lute_and_cake() {
        let rename = identifier_stem_hits(
            "loadturn",
            "Turn persistence function",
            "save_turn writes one turn row.",
        );
        assert!(
            rename >= 1,
            "loadturn should share a stem with save_turn, got {rename}"
        );
        let lute = identifier_stem_hits(
            "medieval lute tablature for imaginary symphony #404",
            "Blossom Spotify OAuth HTTPS callback",
            "Independent smoke observed 404 on /callback, so the user must pull latest main.",
        );
        assert_eq!(lute, 0, "lute/404 must not gain a stem hit");
        let cake = identifier_stem_hits(
            "bake a cake using only hexadecimal integers",
            "Music DNA deterministic replay contract",
            "Regression fixture locks hexadecimal fingerprints for arrangement analysis.",
        );
        assert_eq!(
            cake, 1,
            "one hexadecimal token must stay one hit, got {cake}"
        );
    }

    #[test]
    fn identifier_boundary_keeps_loadturn_and_skips_plain_words() {
        let rename = identifier_boundary_hits(
            "loadturn",
            "Turn persistence function",
            "save_turn writes one turn row.",
        );
        assert!(
            rename >= 1,
            "loadturn should match the save_turn token, got {rename}"
        );
        let lute = identifier_boundary_hits(
            "medieval lute tablature for imaginary symphony #404",
            "Blossom Spotify OAuth HTTPS callback",
            "Independent smoke observed 404 on /callback, so the user must pull latest main.",
        );
        assert_eq!(lute, 0, "lute/404 must not gain a boundary hit");
        let cake = identifier_boundary_hits(
            "bake a cake using only hexadecimal integers",
            "Music DNA deterministic replay contract",
            "Regression fixture locks hexadecimal fingerprints for arrangement analysis.",
        );
        assert_eq!(
            cake, 1,
            "one hexadecimal token must stay one hit, got {cake}"
        );
        let plain = identifier_boundary_hits(
            "pudding",
            "Finish full ship pipeline including git push",
            "",
        );
        assert_eq!(plain, 0, "plain words must not stem-match");
    }

    #[test]
    fn identifier_affix_keeps_loadturn_and_rejects_content_infix() {
        let rename = identifier_affix_hits(
            "loadturn",
            "Turn persistence function",
            "save_turn writes one turn row.",
        );
        assert!(
            rename >= 1,
            "loadturn should match the save_turn suffix, got {rename}"
        );
        let infix = identifier_affix_hits("content", "WebDAV vault guard ax-context", "");
        assert_eq!(infix, 0, "content must not match inside ax-context");
        let lute = identifier_affix_hits(
            "medieval lute tablature for imaginary symphony #404",
            "Blossom Spotify OAuth HTTPS callback",
            "Independent smoke observed 404 on /callback, so the user must pull latest main.",
        );
        assert_eq!(lute, 0, "lute/404 must not gain an affix hit");
        let cake = identifier_affix_hits(
            "bake a cake using only hexadecimal integers",
            "Music DNA deterministic replay contract",
            "Regression fixture locks hexadecimal fingerprints for arrangement analysis.",
        );
        assert_eq!(
            cake, 1,
            "one hexadecimal token must stay one hit, got {cake}"
        );
        let plain = identifier_affix_hits(
            "pudding",
            "Finish full ship pipeline including git push",
            "",
        );
        assert_eq!(plain, 0, "plain words must not affix-match");
    }

    #[test]
    fn identifier_affix_cross_matches_on_live_probe_titles() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../benchmarks/memory/live-probes.json");
        let text = std::fs::read_to_string(path).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        let probes = value["probes"].as_array().unwrap();
        let mut delivery = Vec::new();
        let mut abstain = Vec::new();
        for probe in probes {
            if probe["family"] == "abstention" {
                abstain.push(probe["query"].as_str().unwrap().to_string());
            } else if let (Some(id), Some(query), Some(title)) = (
                probe["id"].as_str(),
                probe["query"].as_str(),
                probe["title"].as_str(),
            ) {
                delivery.push((id.to_string(), query.to_string(), title.to_string()));
            }
        }
        let mut abstain_cross = Vec::new();
        let mut delivery_cross = Vec::new();
        for query in &abstain {
            for (id, _, title) in &delivery {
                let whole = content_overlap(query, title, "").hits;
                let affix = identifier_affix_hits(query, title, "");
                if affix > whole {
                    abstain_cross.push(format!("{query} -> {id}"));
                }
            }
        }
        for (id, query, own_title) in &delivery {
            let own_whole = content_overlap(query, own_title, "").hits;
            let own_affix = identifier_affix_hits(query, own_title, "");
            assert!(own_affix >= own_whole, "{id}");
            for (other_id, _, title) in &delivery {
                if other_id == id {
                    continue;
                }
                let whole = content_overlap(query, title, "").hits;
                let affix = identifier_affix_hits(query, title, "");
                if affix > whole {
                    delivery_cross.push(format!("{id} -> {other_id}"));
                }
            }
        }
        assert_eq!(abstain.len(), 10);
        assert_eq!(delivery.len(), 15);
        assert!(abstain_cross.is_empty());
        assert!(delivery_cross.is_empty());
    }

    #[test]
    fn identifier_boundary_cross_matches_on_live_probe_titles() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../benchmarks/memory/live-probes.json");
        let text = std::fs::read_to_string(path).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        let probes = value["probes"].as_array().unwrap();
        let mut delivery = Vec::new();
        let mut abstain = Vec::new();
        for probe in probes {
            if probe["family"] == "abstention" {
                abstain.push(probe["query"].as_str().unwrap().to_string());
            } else if let (Some(id), Some(query), Some(title)) = (
                probe["id"].as_str(),
                probe["query"].as_str(),
                probe["title"].as_str(),
            ) {
                delivery.push((id.to_string(), query.to_string(), title.to_string()));
            }
        }
        let mut abstain_cross = Vec::new();
        let mut delivery_cross = Vec::new();
        for query in &abstain {
            for (id, _, title) in &delivery {
                let whole = content_overlap(query, title, "").hits;
                let boundary = identifier_boundary_hits(query, title, "");
                if boundary > whole {
                    abstain_cross.push(format!("{query} -> {id}"));
                }
            }
        }
        for (id, query, own_title) in &delivery {
            let own_whole = content_overlap(query, own_title, "").hits;
            let own_boundary = identifier_boundary_hits(query, own_title, "");
            assert!(own_boundary >= own_whole, "{id}");
            for (other_id, _, title) in &delivery {
                if other_id == id {
                    continue;
                }
                let whole = content_overlap(query, title, "").hits;
                let boundary = identifier_boundary_hits(query, title, "");
                if boundary > whole {
                    delivery_cross.push(format!("{id} -> {other_id}"));
                }
            }
        }
        assert_eq!(abstain.len(), 10);
        assert_eq!(delivery.len(), 15);
        assert!(abstain_cross.is_empty());
        assert_eq!(
            delivery_cross,
            vec!["del-bug_fix-208ef9e0 -> del-architecture-c947ca38".to_string()]
        );
    }

    #[test]
    fn identifier_stem_cross_matches_on_live_probe_titles() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../benchmarks/memory/live-probes.json");
        let text = std::fs::read_to_string(path).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        let probes = value["probes"].as_array().unwrap();
        let mut delivery = Vec::new();
        let mut abstain = Vec::new();
        for probe in probes {
            if probe["family"] == "abstention" {
                abstain.push(probe["query"].as_str().unwrap().to_string());
            } else if let (Some(id), Some(query), Some(title)) = (
                probe["id"].as_str(),
                probe["query"].as_str(),
                probe["title"].as_str(),
            ) {
                delivery.push((id.to_string(), query.to_string(), title.to_string()));
            }
        }
        let mut abstain_cross = Vec::new();
        for query in &abstain {
            for (id, _, title) in &delivery {
                let whole = content_overlap(query, title, "").hits;
                let stem = identifier_stem_hits(query, title, "");
                if stem > whole {
                    abstain_cross.push(format!("{query} -> {id}"));
                }
            }
        }
        let mut delivery_cross = Vec::new();
        for (id, query, own_title) in &delivery {
            let own_whole = content_overlap(query, own_title, "").hits;
            let own_stem = identifier_stem_hits(query, own_title, "");
            assert!(own_stem >= own_whole, "{id}");
            for (other_id, _, title) in &delivery {
                if other_id == id {
                    continue;
                }
                let whole = content_overlap(query, title, "").hits;
                let stem = identifier_stem_hits(query, title, "");
                if stem > whole {
                    delivery_cross.push(format!("{id} -> {other_id}"));
                }
            }
        }
        assert_eq!(abstain.len(), 10);
        assert_eq!(delivery.len(), 15);
        assert_eq!(
            abstain_cross,
            vec![
                "xyzzy plum pudding quantum zucchini neon trombone -> del-decision-1dc0989a".to_string(),
                "completely invented API called ZorpulateX without any docs -> del-architecture-66b6c786".to_string(),
                "completely invented API called ZorpulateX without any docs -> del-bug_fix-208ef9e0".to_string(),
                "phone number of the queen of mars directory listing -> del-bug_fix-15b7fe94".to_string(),
            ]
        );
        assert_eq!(delivery_cross.len(), 12);
        assert!(
            identifier_stem_hits(
                "pudding",
                "Finish full ship pipeline including git push",
                "",
            ) >= 1
        );
    }
}

//! Ephemeral store for oversized MCP replies. Not the memory vault.

use sha2::{Digest, Sha256};
use sqlx::SqlitePool;

use crate::store::open_pool;
use crate::tokenizer::count_tokens;

const DEFAULT_THRESHOLD: i64 = 3_000;
const TTL_SECS: i64 = 7 * 24 * 60 * 60;
pub const EXPAND_DEFAULT_CHARS: usize = 8_000;
pub const EXPAND_MAX_CHARS: usize = 12_000;

const NEVER_STUB: &[&str] = &[
    "ax_preflight",
    "ax_guard",
    "ax_policy_capture",
    "ax_rules",
    "ax_skill",
    "ax_expand",
    "ax_stash",
    "ax_cache_status",
    // Management answers are data for a client page: a stub would drop the
    // structured list or the memory body it asked for.
    "ax_memory_manage",
    "ax_sessions",
    "ax_policy_manage",
    // Small admin reports read by ax-admin's pages; all are bounded by their
    // own limits, so a stub would only cost the page its structured data.
    "ax_logs",
    "ax_status",
    "ax_cost",
    "ax_tool_economics",
    "ax_budget",
    "ax_optimization_advice",
    // Receipts of an offline upload: the client must read every one of them.
    "ax_offline",
];

/// Graph answers replace file reads, so they stay inline up to a larger budget
/// and, past it, keep their head inline rather than becoming a bare stub.
const GRAPH_READ_TOOLS: &[&str] = &[
    "ax_explore",
    "ax_node",
    "ax_search",
    "ax_callers",
    "ax_callees",
    "ax_impact",
    "ax_path",
    "ax_cycles",
    "ax_api",
    "ax_context",
    "ax_affected",
    "ax_insights",
    "ax_report",
    // A history answer is the answer to a question about earlier work. As a bare
    // stub the agent read only "Work from 2026-11-30 – 2026-12-06: 49 requests",
    // asked history again with dates of its own and reported the wrong week.
    "ax_history",
];
const DEFAULT_GRAPH_INLINE_TOKENS: i64 = 12_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CacheOutcome {
    Passthrough,
    Stubbed {
        text: String,
        id: String,
        original_tokens: i64,
        sent_tokens: i64,
        removed_tokens: i64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpandPage {
    pub text: String,
    pub next_offset: Option<usize>,
    /// Characters of the cached reply in `text`; the rest of `text` is the footer.
    pub chars: usize,
    /// Characters in the whole cached reply.
    pub total: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StashReceipt {
    pub id: String,
    pub original_tokens: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogEntry {
    pub id: String,
    pub tool: String,
    pub summary: String,
    pub original_tokens: i64,
}

pub fn cache_enabled() -> bool {
    if std::env::var("AX_CONTEXT_CACHE")
        .ok()
        .is_some_and(|v| v.eq_ignore_ascii_case("off") || v == "0")
    {
        return false;
    }
    cache_threshold() > 0
}

pub fn cache_threshold() -> i64 {
    match std::env::var("AX_CONTEXT_CACHE_TOKENS") {
        Ok(raw) => raw.trim().parse::<i64>().unwrap_or(DEFAULT_THRESHOLD),
        Err(_) => DEFAULT_THRESHOLD,
    }
}

pub fn exempt_from_cache(tool: &str) -> bool {
    NEVER_STUB.contains(&tool)
}

pub fn cache_id(body: &str) -> String {
    let dig = Sha256::digest(body.as_bytes());
    let mut hex_id = String::with_capacity(16);
    for byte in dig.iter().take(8) {
        hex_id.push_str(&format!("{byte:02x}"));
    }
    format!("cc_{hex_id}")
}

pub fn one_line_summary(body: &str) -> String {
    let line = body.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let collapsed: String = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    for ch in collapsed.chars() {
        if out.chars().count() >= 160 {
            break;
        }
        out.push(ch);
    }
    out
}

fn render_stub(tool: &str, id: &str, original: i64, summary: &str) -> (String, i64, i64) {
    let mut sent = 1_i64;
    let mut text = String::new();
    for _ in 0..4 {
        text = format!(
            "[ax context cache] tool={tool} id={id}\noriginal_tokens={original} sent_tokens={sent} removed_tokens={removed}\nsummary: {summary}\nCall ax_expand with id \"{id}\". Optional offset and limit (characters) page the original.\n",
            removed = original.saturating_sub(sent),
        );
        let measured = count_tokens(&text) as i64;
        if measured == sent {
            return (text, sent, original.saturating_sub(sent));
        }
        sent = measured;
    }
    let removed = original.saturating_sub(sent);
    (text, sent, removed)
}

pub fn keeps_graph_head(tool: &str) -> bool {
    GRAPH_READ_TOOLS.contains(&tool)
}

pub fn graph_inline_budget() -> i64 {
    match std::env::var("AX_GRAPH_INLINE_TOKENS") {
        Ok(raw) => raw
            .trim()
            .parse::<i64>()
            .unwrap_or(DEFAULT_GRAPH_INLINE_TOKENS),
        Err(_) => DEFAULT_GRAPH_INLINE_TOKENS,
    }
}

pub fn threshold_for_with(tool: &str, base: i64, graph: i64) -> i64 {
    if keeps_graph_head(tool) {
        base.max(graph)
    } else {
        base
    }
}

fn head_footer(
    tool: &str,
    id: &str,
    original: i64,
    shown: usize,
    total: usize,
    offset: usize,
) -> String {
    format!(
        "\n[ax context cache] tool={tool} id={id} original_tokens={original} shown_lines={shown}/{total}\n\
         This graph answer is cut; the rest is stored. Continue with ax_expand id \"{id}\" offset {offset}, \
         or narrow the question (ax_node <symbol> returns one symbol's full source). \
         The graph already holds this source: do not Read or Grep the files to fill the gap.\n"
    )
}

/// Largest char prefix of `line` whose token count fits `budget`.
fn fit_prefix(line: &str, budget: i64) -> &str {
    let mut end = line.len();
    while end > 0 && count_tokens(&line[..end]) as i64 > budget {
        end = end * 4 / 5;
        while end > 0 && !line.is_char_boundary(end) {
            end -= 1;
        }
    }
    &line[..end]
}

/// Keep the top of a graph reply inline (whole lines, within `budget` tokens
/// including the footer) instead of replacing all of it with a bare stub.
fn render_head_stub(
    tool: &str,
    id: &str,
    body: &str,
    original: i64,
    budget: i64,
) -> (String, i64, i64) {
    let lines: Vec<&str> = body.split_inclusive('\n').collect();
    let total = lines.len();
    let footer_budget =
        count_tokens(&head_footer(tool, id, original, total, total, body.len())) as i64 + 8;
    let head_budget = (budget - footer_budget).max(1);

    let mut kept = 0usize;
    let mut used = 0i64;
    for line in &lines {
        let cost = count_tokens(line) as i64;
        if used + cost > head_budget {
            break;
        }
        used += cost;
        kept += 1;
    }

    let build = |kept: usize| -> String {
        let (head, offset) = if kept == 0 {
            let prefix = fit_prefix(lines.first().copied().unwrap_or(""), head_budget);
            (prefix.to_string(), prefix.chars().count())
        } else {
            let joined: String = lines[..kept].concat();
            let offset = joined.chars().count();
            (joined.trim_end_matches('\n').to_string(), offset)
        };
        format!(
            "{head}{}",
            head_footer(tool, id, original, kept, total, offset)
        )
    };

    let mut text = build(kept);
    while kept > 0 && count_tokens(&text) as i64 > budget {
        kept -= 1;
        text = build(kept);
    }
    let sent = count_tokens(&text) as i64;
    (text, sent, original.saturating_sub(sent))
}

/// Project-bound variant used by MCP. Unknown roots never create references.
pub async fn cache_project_reply(
    root: Option<&std::path::Path>,
    tool: &str,
    body: &str,
) -> CacheOutcome {
    let Some(root) = root else {
        return CacheOutcome::Passthrough;
    };
    cache_reply(root, tool, body).await
}

async fn cache_reply(root: &std::path::Path, tool: &str, body: &str) -> CacheOutcome {
    if !cache_enabled() || exempt_from_cache(tool) {
        return CacheOutcome::Passthrough;
    }
    let original = count_tokens(body) as i64;
    let threshold = threshold_for_with(tool, cache_threshold(), graph_inline_budget());
    if original < threshold {
        return CacheOutcome::Passthrough;
    }
    let id = project_cache_id(root, body);
    let (stub, sent, removed) = if keeps_graph_head(tool) {
        render_head_stub(tool, &id, body, original, threshold)
    } else {
        render_stub(tool, &id, original, &one_line_summary(body))
    };
    if sent >= original {
        return CacheOutcome::Passthrough;
    }
    match crate::project_store::open_project_pool(root).await {
        Ok(pool) => {
            if store_project_body(&pool, Some(root), &id, tool, body, original)
                .await
                .is_err()
            {
                return CacheOutcome::Passthrough;
            }
        }
        Err(_) => return CacheOutcome::Passthrough,
    }
    CacheOutcome::Stubbed {
        text: stub,
        id,
        original_tokens: original,
        sent_tokens: sent,
        removed_tokens: removed,
    }
}

pub async fn stash_project_text(
    root: &std::path::Path,
    label: Option<&str>,
    text: &str,
) -> Result<StashReceipt, String> {
    stash(root, label, text).await
}

async fn stash(
    root: &std::path::Path,
    label: Option<&str>,
    text: &str,
) -> Result<StashReceipt, String> {
    if !cache_enabled() {
        return Err("context cache is off".to_string());
    }
    if text.trim().is_empty() {
        return Err("text required".to_string());
    }
    let tool = label
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("stash");
    let tool: String = tool.chars().filter(|c| !c.is_control()).take(64).collect();
    let id = project_cache_id(root, text);
    let original_tokens = count_tokens(text) as i64;
    let pool = crate::project_store::open_project_pool(root)
        .await
        .map_err(|e| e.to_string())?;
    store_project_body(&pool, Some(root), &id, &tool, text, original_tokens).await?;
    Ok(StashReceipt {
        id,
        original_tokens,
    })
}

pub fn format_catalog(entries: &[CatalogEntry], max_tokens: i64) -> String {
    let mut lines = vec!["<ax_context_catalog>".to_string()];
    for entry in entries {
        lines.push(format!(
            "- {id} tool={tool} tokens={tokens} summary={summary}",
            id = entry.id,
            tool = entry.tool,
            tokens = entry.original_tokens,
            summary = entry.summary,
        ));
        let draft = lines.join("\n") + "\n</ax_context_catalog>";
        if count_tokens(&draft) as i64 > max_tokens {
            lines.pop();
            break;
        }
    }
    lines.push("</ax_context_catalog>".to_string());
    lines.join("\n")
}

/// One line for the current session: row count, tokens kept out of the prompt,
/// and tokens that stayed inline. No bodies.
pub fn format_session_ledger(rows: i64, stored_tokens: i64, inline_tokens: i64) -> String {
    format!(
        "<ax_session_ledger>rows={rows} stored_tokens={stored_tokens} inline_tokens={inline_tokens}</ax_session_ledger>"
    )
}

pub async fn session_ledger(session_id: Option<&str>) -> Result<Option<String>, String> {
    let Some(session_id) = session_id.filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if !cache_enabled() {
        return Ok(None);
    }
    let pool = open_pool().await.map_err(|e| e.to_string())?;
    let row: Option<(i64, i64, i64)> = sqlx::query_as(
        "SELECT COUNT(*),
                COALESCE(SUM(CASE WHEN cache_id IS NOT NULL THEN original_tokens ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN cache_id IS NULL THEN original_tokens ELSE 0 END), 0)
         FROM mcp_session_index
         WHERE session_id = ?",
    )
    .bind(session_id)
    .fetch_optional(&pool)
    .await
    .map_err(|e| e.to_string())?;
    let Some((rows, stored, inline)) = row else {
        return Ok(None);
    };
    if rows == 0 {
        return Ok(None);
    }
    Ok(Some(format_session_ledger(rows, stored, inline)))
}

/// Counts only. The SELECT lists no `body` column.
pub async fn context_cache_counts(
    pool: &SqlitePool,
    now: i64,
    session_id: Option<&str>,
) -> Result<ContextCacheCounts, String> {
    let row: (i64, i64, i64) = sqlx::query_as(
        "SELECT
            COALESCE(SUM(CASE WHEN expires_at >= ? THEN 1 ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN expires_at >= ? THEN original_tokens ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN expires_at < ? THEN 1 ELSE 0 END), 0)
         FROM mcp_context_cache",
    )
    .bind(now)
    .bind(now)
    .bind(now)
    .fetch_one(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut counts = ContextCacheCounts {
        live_rows: row.0,
        stored_tokens: row.1,
        expired_rows: row.2,
        session_rows: 0,
        session_stored_tokens: 0,
        session_inline_tokens: 0,
    };
    if let Some(session_id) = session_id.filter(|s| !s.is_empty()) {
        let session: (i64, i64, i64) = sqlx::query_as(
            "SELECT COUNT(*),
                    COALESCE(SUM(CASE WHEN cache_id IS NOT NULL THEN original_tokens ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN cache_id IS NULL THEN original_tokens ELSE 0 END), 0)
             FROM mcp_session_index
             WHERE session_id = ?",
        )
        .bind(session_id)
        .fetch_one(pool)
        .await
        .map_err(|e| e.to_string())?;
        counts.session_rows = session.0;
        counts.session_stored_tokens = session.1;
        counts.session_inline_tokens = session.2;
    }
    Ok(counts)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextCacheCounts {
    pub live_rows: i64,
    pub stored_tokens: i64,
    pub expired_rows: i64,
    pub session_rows: i64,
    pub session_stored_tokens: i64,
    pub session_inline_tokens: i64,
}

/// Canonical path is an existing project identity; never infer ownership from a body.
pub fn project_scope(root: &std::path::Path) -> String {
    root.canonicalize()
        .unwrap_or_else(|_| root.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

pub(crate) fn project_cache_id(root: &std::path::Path, body: &str) -> String {
    cache_id(&format!("{}\0{body}", project_scope(root)))
}

pub(crate) async fn load_project_body(
    pool: &SqlitePool,
    root: &std::path::Path,
    id: &str,
) -> Result<String, String> {
    let row: Option<(String,)> = sqlx::query_as(
        "SELECT body FROM mcp_context_cache WHERE id = ? AND project = ? AND expires_at >= ?",
    )
    .bind(id)
    .bind(project_scope(root))
    .bind(chrono::Utc::now().timestamp())
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    row.map(|r| r.0).ok_or_else(|| format!("No cached MCP reply for id {id} in this project (missing, expired, or legacy unscoped entry). Rerun the original tool."))
}

pub async fn expand_project_cached(
    root: &std::path::Path,
    id: &str,
    offset: usize,
    limit: Option<usize>,
) -> Result<ExpandPage, String> {
    let pool = crate::project_store::open_project_pool(root)
        .await
        .map_err(|e| e.to_string())?;
    let body = load_project_body(&pool, root, id).await?;
    if offset > body.chars().count() {
        return Err("offset is past the end of the cached reply".into());
    }
    Ok(page_body(&body, offset, limit))
}

pub fn page_body(body: &str, offset: usize, limit: Option<usize>) -> ExpandPage {
    let chars: Vec<char> = body.chars().collect();
    if offset > chars.len() {
        return ExpandPage {
            text: format!("offset {offset} is past the end ({})", chars.len()),
            next_offset: None,
            chars: 0,
            total: chars.len(),
        };
    }
    let limit = limit
        .unwrap_or(EXPAND_DEFAULT_CHARS)
        .clamp(1, EXPAND_MAX_CHARS);
    let end = offset.saturating_add(limit).min(chars.len());
    let text: String = chars[offset..end].iter().collect();
    let next_offset = if end < chars.len() { Some(end) } else { None };
    let mut out = text;
    if let Some(next) = next_offset {
        out.push_str(&format!(
            "\n\n[ax context cache] more remains; ax_expand id offset={next}"
        ));
    }
    ExpandPage {
        text: out,
        next_offset,
        chars: end - offset,
        total: chars.len(),
    }
}

#[cfg(test)]
pub(crate) async fn store_body(
    pool: &SqlitePool,
    id: &str,
    tool: &str,
    body: &str,
    original_tokens: i64,
) -> Result<(), String> {
    store_project_body(pool, None, id, tool, body, original_tokens).await
}

pub(crate) async fn store_project_body(
    pool: &SqlitePool,
    root: Option<&std::path::Path>,
    id: &str,
    tool: &str,
    body: &str,
    original_tokens: i64,
) -> Result<(), String> {
    let now = chrono::Utc::now().timestamp();
    let expires = now + TTL_SECS;
    sqlx::query("DELETE FROM mcp_context_cache WHERE expires_at < ?")
        .bind(now)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query(
        "INSERT INTO mcp_context_cache (id, tool, body, original_tokens, created_at, expires_at, project)
         VALUES (?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET
           tool = excluded.tool,
           body = excluded.body,
           original_tokens = excluded.original_tokens,
           created_at = excluded.created_at,
           expires_at = excluded.expires_at,
           project = excluded.project",
    )
    .bind(id)
    .bind(tool)
    .bind(body)
    .bind(original_tokens)
    .bind(now)
    .bind(expires)
    .bind(root.map(project_scope))
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Rows removed from one project's reply caches by [`clear_project_reply_caches`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReplyCachesCleared {
    /// Rows removed from `mcp_context_cache` (stubbed replies and stashed text).
    pub context_rows: u64,
    /// Rows removed from `mcp_reuse_cache` (per-conversation reuse entries).
    pub reuse_rows: u64,
}

/// Delete every reply this project's context and reuse caches hold. A memory
/// purge calls it: a cached reply may quote the purged memory, and both tables
/// are replicated, so a row left behind would be sent to peers again. Rows
/// imported from a replica of this project carry this project's scope and go
/// too. Other projects' rows and legacy rows without a project are untouched.
/// These are caches only: the next call recomputes its reply.
pub async fn clear_project_reply_caches(
    root: &std::path::Path,
) -> Result<ReplyCachesCleared, String> {
    let pool = open_pool().await.map_err(|e| e.to_string())?;
    clear_project_reply_caches_with(&pool, root).await
}

/// [`clear_project_reply_caches`] on a given pool, in one transaction.
pub(crate) async fn clear_project_reply_caches_with(
    pool: &SqlitePool,
    root: &std::path::Path,
) -> Result<ReplyCachesCleared, String> {
    let project = project_scope(root);
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    let reuse_rows = crate::reuse_cache::clear_project_reuse_rows(&mut *tx, &project).await?;
    let context_rows = sqlx::query("DELETE FROM mcp_context_cache WHERE project = ?1")
        .bind(&project)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?
        .rows_affected();
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(ReplyCachesCleared {
        context_rows,
        reuse_rows,
    })
}

/// Record one session event in the session index. The body is never stored
/// here: a reply that went inline has no cache id (its tokens count as
/// inline), and a stubbed reply passes the id it was already stored under.
pub async fn note_session_event(
    session_id: Option<&str>,
    tool: &str,
    body: &str,
    existing_cache_id: Option<&str>,
    project: Option<&std::path::Path>,
) -> Result<(), String> {
    if !cache_enabled() || body.trim().is_empty() {
        return Ok(());
    }
    let pool = open_pool().await.map_err(|e| e.to_string())?;
    index_session_event(&pool, session_id, tool, body, existing_cache_id, project).await
}

/// Insert one row into `mcp_session_index` and drop rows older than the cache
/// TTL, so the index does not grow without bound.
async fn index_session_event(
    pool: &SqlitePool,
    session_id: Option<&str>,
    tool: &str,
    body: &str,
    cache_id: Option<&str>,
    project: Option<&std::path::Path>,
) -> Result<(), String> {
    let original_tokens = count_tokens(body) as i64;
    let summary = one_line_summary(body);
    let now = chrono::Utc::now().timestamp();
    sqlx::query("DELETE FROM mcp_session_index WHERE created_at < ?")
        .bind(now - TTL_SECS)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query(
        "INSERT INTO mcp_session_index
         (session_id, tool, summary, original_tokens, cache_id, created_at, project)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(session_id.filter(|s| !s.is_empty()))
    .bind(tool)
    .bind(&summary)
    .bind(original_tokens)
    .bind(cache_id)
    .bind(now)
    .bind(project.map(project_scope))
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// A session's activity in one project, from the session event index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectSessionActivity {
    pub session_id: String,
    /// Unix milliseconds of the newest event.
    pub last_at_ms: i64,
    pub events: i64,
}

/// The `axs_` sessions with events in this project, newest activity first. Rows
/// written before events carried their project are matched through their cached
/// reply, which always records the project.
pub async fn project_session_activity(
    root: &std::path::Path,
    limit: usize,
) -> Result<Vec<ProjectSessionActivity>, String> {
    let pool = open_pool().await.map_err(|e| e.to_string())?;
    project_session_activity_with(&pool, root, limit).await
}

pub(crate) async fn project_session_activity_with(
    pool: &SqlitePool,
    root: &std::path::Path,
    limit: usize,
) -> Result<Vec<ProjectSessionActivity>, String> {
    let rows: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT i.session_id, MAX(i.created_at), COUNT(*)
         FROM mcp_session_index i
         LEFT JOIN mcp_context_cache c ON c.id = i.cache_id
         WHERE substr(i.session_id, 1, 4) = 'axs_'
           AND (
             i.project = ?1
             OR (i.project IS NULL AND c.project = ?1)
             -- Older events carry no project: the call log, which always did,
             -- recorded the same tool for this project within a few seconds.
             -- Only when no other project made the same call then: an ambiguous
             -- moment (two projects busy at once) proves nothing.
             OR (i.project IS NULL AND EXISTS (
               SELECT 1 FROM mcp_call_log l
               WHERE l.tool = i.tool AND l.project IN (?1, ?3)
                 AND l.created_at BETWEEN i.created_at * 1000 - 3000 AND i.created_at * 1000 + 3000
             ) AND NOT EXISTS (
               SELECT 1 FROM mcp_call_log l
               WHERE l.tool = i.tool AND l.project NOT IN (?1, ?3)
                 AND l.created_at BETWEEN i.created_at * 1000 - 3000 AND i.created_at * 1000 + 3000
             ))
           )
         GROUP BY i.session_id
         -- An agent session runs preflight or sends prompts; a connection that only
         -- calls tools (ax-admin, a script) is not one.
         HAVING SUM(i.tool IN ('ax_preflight', 'user_prompt')) > 0
         ORDER BY MAX(i.created_at) DESC
         LIMIT ?2",
    )
    .bind(project_scope(root))
    .bind(i64::try_from(limit).unwrap_or(i64::MAX))
    .bind(root.display().to_string())
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|(session_id, last, events)| ProjectSessionActivity {
            session_id,
            last_at_ms: last.saturating_mul(1000),
            events,
        })
        .collect())
}

pub fn spawn_note_session_event(
    session_id: Option<String>,
    tool: String,
    body: String,
    existing_cache_id: Option<String>,
    project: Option<std::path::PathBuf>,
) {
    crate::background::spawn_write(async move {
        let _ = note_session_event(
            session_id.as_deref(),
            &tool,
            &body,
            existing_cache_id.as_deref(),
            project.as_deref(),
        )
        .await;
    });
}

/// Pull tool-result strings out of a Cursor or Claude JSONL transcript.
pub fn tool_chunks_from_jsonl(jsonl: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in jsonl.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        collect_tool_chunks(&value, "tool_result", &mut out);
    }
    out
}

fn collect_tool_chunks(value: &serde_json::Value, tool: &str, out: &mut Vec<(String, String)>) {
    match value {
        serde_json::Value::Object(map) => {
            let next_tool = map
                .get("name")
                .and_then(|v| v.as_str())
                .or_else(|| map.get("tool_name").and_then(|v| v.as_str()))
                .unwrap_or(tool);
            let is_result = map
                .get("type")
                .and_then(|v| v.as_str())
                .is_some_and(|t| t == "tool_result" || t == "tool_use");
            if is_result {
                if let Some(text) = map.get("content").and_then(value_text) {
                    if text.len() > 200 {
                        out.push((next_tool.to_string(), text));
                    }
                }
                for (key, child) in map {
                    if key != "content" {
                        collect_tool_chunks(child, next_tool, out);
                    }
                }
                return;
            }
            for (key, child) in map {
                if key == "content" || key == "message" || key == "messages" {
                    collect_tool_chunks(child, next_tool, out);
                }
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                collect_tool_chunks(item, tool, out);
            }
        }
        _ => {}
    }
}

fn value_text(value: &serde_json::Value) -> Option<String> {
    if let Some(text) = value.as_str() {
        return Some(text.to_string());
    }
    let arr = value.as_array()?;
    let mut buf = String::new();
    for item in arr {
        if let Some(text) = item.get("text").and_then(|v| v.as_str()) {
            buf.push_str(text);
            buf.push('\n');
        } else if let Some(text) = item.as_str() {
            buf.push_str(text);
            buf.push('\n');
        }
    }
    if buf.is_empty() {
        None
    } else {
        Some(buf)
    }
}

#[cfg(test)]
pub(crate) async fn load_body(pool: &SqlitePool, id: &str) -> Result<String, String> {
    let now = chrono::Utc::now().timestamp();
    let row: Option<(String,)> =
        sqlx::query_as("SELECT body FROM mcp_context_cache WHERE id = ? AND expires_at >= ?")
            .bind(id)
            .bind(now)
            .fetch_optional(pool)
            .await
            .map_err(|e| e.to_string())?;
    row.map(|r| r.0)
        .ok_or_else(|| format!("No cached MCP reply for id {id}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn admin_reports_keep_their_structured_data_but_the_file_list_is_still_cached() {
        for tool in [
            "ax_logs",
            "ax_status",
            "ax_cost",
            "ax_tool_economics",
            "ax_budget",
            "ax_optimization_advice",
            "ax_policy_manage",
            "ax_memory_manage",
            "ax_sessions",
        ] {
            assert!(exempt_from_cache(tool), "{tool}");
        }
        // Unbounded answers stay cacheable for agents.
        assert!(!exempt_from_cache("ax_files"));
        assert!(!exempt_from_cache("ax_explore"));
    }

    fn big_body() -> String {
        "line one of the cached reply\n".repeat(4_000)
    }

    async fn temp_usage_db() -> (
        tempfile::TempDir,
        SqlitePool,
        tokio::sync::MutexGuard<'static, ()>,
    ) {
        let guard = crate::store::USAGE_ENV_LOCK.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("usage.db");
        std::env::set_var("AX_USAGE_DB", db.display().to_string());
        let pool = crate::store::open_pool_at(&db).await.unwrap();
        (dir, pool, guard)
    }

    #[tokio::test]
    async fn an_inline_reply_is_indexed_without_a_stored_copy() {
        let (_dir, pool, _guard) = temp_usage_db().await;
        let body = big_body();
        let tokens = count_tokens(&body) as i64;
        assert!(tokens >= cache_threshold());
        note_session_event(Some("sess-inline"), "ax_preflight", &body, None, None)
            .await
            .unwrap();
        let cached: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM mcp_context_cache")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(cached.0, 0, "an inline reply must not be stored again");
        let counts = context_cache_counts(&pool, 0, Some("sess-inline"))
            .await
            .unwrap();
        assert_eq!(counts.session_rows, 1);
        assert_eq!(counts.session_stored_tokens, 0);
        assert_eq!(counts.session_inline_tokens, tokens);
    }

    #[tokio::test]
    async fn a_stubbed_reply_keeps_its_cache_id_in_the_index() {
        let (_dir, pool, _guard) = temp_usage_db().await;
        note_session_event(
            Some("sess-stub"),
            "ax_explore",
            &big_body(),
            Some("cc_given"),
            None,
        )
        .await
        .unwrap();
        let row: (Option<String>,) =
            sqlx::query_as("SELECT cache_id FROM mcp_session_index WHERE session_id = 'sess-stub'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(row.0.as_deref(), Some("cc_given"));
    }

    #[tokio::test]
    async fn session_index_rows_past_the_cache_ttl_are_pruned() {
        let (_dir, pool, _guard) = temp_usage_db().await;
        let now = chrono::Utc::now().timestamp();
        sqlx::query(
            "INSERT INTO mcp_session_index (session_id, tool, summary, original_tokens, cache_id, created_at)
             VALUES ('old', 'ax_search', 'old', 5, NULL, ?), ('recent', 'ax_search', 'recent', 5, NULL, ?)",
        )
        .bind(now - TTL_SECS - 60)
        .bind(now - 60)
        .execute(&pool)
        .await
        .unwrap();
        note_session_event(Some("new"), "ax_search", "a small reply", None, None)
            .await
            .unwrap();
        let sessions: Vec<(String,)> =
            sqlx::query_as("SELECT session_id FROM mcp_session_index ORDER BY id")
                .fetch_all(&pool)
                .await
                .unwrap();
        let sessions: Vec<String> = sessions.into_iter().map(|r| r.0).collect();
        assert_eq!(sessions, vec!["recent".to_string(), "new".to_string()]);
    }

    #[tokio::test]
    async fn session_lookups_use_an_index() {
        let (_dir, pool, _guard) = temp_usage_db().await;
        let plan: Vec<(i64, i64, i64, String)> = sqlx::query_as(
            "EXPLAIN QUERY PLAN SELECT COUNT(*) FROM mcp_session_index WHERE session_id = 'x'",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        let detail: Vec<String> = plan.into_iter().map(|r| r.3).collect();
        assert!(
            detail
                .iter()
                .any(|d| d.contains("USING") && d.contains("INDEX")),
            "{detail:?}"
        );
    }

    #[test]
    fn tool_chunks_reads_tool_result_content() {
        let body = "y".repeat(250);
        let line = format!(
            r#"{{"message":{{"content":[{{"type":"tool_result","name":"Read","content":"{body}"}}]}}}}"#
        );
        let chunks = tool_chunks_from_jsonl(&line);
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].0, "Read");
        assert!(chunks[0].1.starts_with('y'));
    }

    #[test]
    fn exempt_tools_are_the_turn_contract() {
        assert!(exempt_from_cache("ax_preflight"));
        assert!(exempt_from_cache("ax_guard"));
        assert!(exempt_from_cache("ax_policy_capture"));
        assert!(exempt_from_cache("ax_expand"));
        assert!(
            exempt_from_cache("ax_cache_status"),
            "status must stay inline"
        );
        assert!(
            exempt_from_cache("ax_rules"),
            "policy delivery must never be stubbed"
        );
        assert!(
            exempt_from_cache("ax_skill"),
            "policy delivery must never be stubbed"
        );
        assert!(!exempt_from_cache("ax_explore"));
    }

    fn numbered_body(lines: usize) -> String {
        (1..=lines)
            .map(|i| format!("{i}\tlet value_{i} = compute_something(input_{i});\n"))
            .collect()
    }

    #[test]
    fn graph_reads_get_a_larger_inline_threshold() {
        assert_eq!(threshold_for_with("ax_explore", 3_000, 12_000), 12_000);
        assert_eq!(threshold_for_with("ax_node", 3_000, 12_000), 12_000);
        assert_eq!(threshold_for_with("ax_callers", 3_000, 12_000), 12_000);
        assert_eq!(threshold_for_with("ax_recall", 3_000, 12_000), 3_000);
        assert_eq!(threshold_for_with("ax_history", 3_000, 12_000), 12_000);
        assert_eq!(threshold_for_with("ax_explore", 20_000, 12_000), 20_000);
    }

    #[test]
    fn graph_head_stub_keeps_whole_lines_inline_within_budget() {
        let body = numbered_body(3_000);
        let original = count_tokens(&body) as i64;
        let (text, sent, removed) =
            render_head_stub("ax_explore", "cc_head", &body, original, 2_000);
        assert!(
            text.starts_with("1\tlet value_1"),
            "head must start at the top"
        );
        assert!(sent <= 2_000, "sent={sent} exceeds the inline budget");
        assert!(sent > 1_000, "sent={sent} wastes most of the inline budget");
        assert_eq!(count_tokens(&text) as i64, sent);
        assert_eq!(removed, original - sent);
        let (head, footer) = text
            .split_once("\n[ax context cache]")
            .expect("footer present");
        assert!(body.starts_with(head), "head is a verbatim prefix");
        assert!(
            body[head.len()..].starts_with('\n'),
            "head ends on a line boundary"
        );
        assert!(footer.contains("cc_head"));
        assert!(footer.contains("ax_expand"));
        assert!(footer.contains("ax_node"));
        assert!(footer.contains("do not Read or Grep"));
    }

    #[test]
    fn graph_head_offset_resumes_at_the_next_line() {
        let body = numbered_body(3_000);
        let original = count_tokens(&body) as i64;
        let (text, _, _) = render_head_stub("ax_explore", "cc_head", &body, original, 2_000);
        let head = text.split_once("\n[ax context cache]").unwrap().0;
        let offset = head.chars().count() + 1;
        assert!(text.contains(&format!("offset {offset}")), "{text}");
        let next = page_body(&body, offset, Some(200)).text;
        let shown = head.lines().count();
        assert!(next.starts_with(&format!("{}\t", shown + 1)), "{next}");
    }

    #[test]
    fn graph_head_cuts_a_single_huge_line() {
        let body = "x".repeat(200_000);
        let original = count_tokens(&body) as i64;
        let (text, sent, _) = render_head_stub("ax_report", "cc_long", &body, original, 1_000);
        assert!(sent <= 1_000, "sent={sent}");
        assert!(text.starts_with('x'));
        assert!(text.contains("cc_long"));
    }

    #[test]
    fn summary_is_first_line_capped_at_160() {
        let body = format!("  {}\nsecond", "x".repeat(200));
        let summary = one_line_summary(&body);
        assert_eq!(summary.chars().count(), 160);
        assert!(summary.chars().all(|c| c == 'x'));
    }

    #[test]
    fn page_reports_how_much_of_the_text_is_the_reply() {
        let body = "é".repeat(30);
        let first = page_body(&body, 0, Some(20));
        assert_eq!(
            (first.chars, first.total, first.next_offset),
            (20, 30, Some(20))
        );
        assert_eq!(
            first.text.chars().take(first.chars).collect::<String>(),
            "é".repeat(20)
        );
        assert!(first
            .text
            .chars()
            .skip(first.chars)
            .collect::<String>()
            .contains("more remains"));
        let last = page_body(&body, 20, Some(20));
        assert_eq!((last.chars, last.next_offset), (10, None));
        assert_eq!(last.text, "é".repeat(10));
    }

    #[test]
    fn page_respects_offset_and_clamps_limit() {
        let body: String = (0..100).map(|i| char::from(b'a' + (i % 26))).collect();
        let page = page_body(&body, 10, Some(5));
        assert!(page.text.starts_with("klmno"));
        assert_eq!(page.next_offset, Some(15));
        let wide = page_body(&body, 0, Some(100_000));
        assert!(wide.text.chars().count() <= EXPAND_MAX_CHARS + 80);
        assert!(page_body(&body, 500, None).text.contains("past the end"));
    }

    #[test]
    fn stub_is_smaller_and_names_expand() {
        let body = big_body();
        let original = count_tokens(&body) as i64;
        let (text, sent, removed) = render_stub("ax_explore", "cc_abc", original, "line one");
        assert!(text.contains("ax_expand"));
        assert!(text.contains("cc_abc"));
        assert!(sent < original);
        assert_eq!(removed, original - sent);
        assert_eq!(count_tokens(&text) as i64, sent);
    }

    #[tokio::test]
    async fn store_roundtrip_and_expiry() {
        let path: PathBuf =
            std::env::temp_dir().join(format!("ax-context-cache-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}?mode=rwc", path.display()))
            .await
            .unwrap();
        sqlx::query(
            "CREATE TABLE mcp_context_cache (
              id TEXT PRIMARY KEY,
              tool TEXT NOT NULL,
              body TEXT NOT NULL,
              original_tokens INTEGER NOT NULL,
              created_at INTEGER NOT NULL,
              expires_at INTEGER NOT NULL,
              project TEXT
            )",
        )
        .execute(&pool)
        .await
        .unwrap();
        store_body(&pool, "cc_test", "ax_explore", "hello cache", 3)
            .await
            .unwrap();
        let loaded = load_body(&pool, "cc_test").await.unwrap();
        assert_eq!(loaded, "hello cache");
        sqlx::query("UPDATE mcp_context_cache SET expires_at = 1 WHERE id = 'cc_test'")
            .execute(&pool)
            .await
            .unwrap();
        let err = load_body(&pool, "cc_test").await.unwrap_err();
        assert!(err.contains("No cached MCP reply"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn catalog_omits_bodies_and_respects_token_cap() {
        let entries = vec![
            CatalogEntry {
                id: "cc_a".into(),
                tool: "stash".into(),
                summary: "short".into(),
                original_tokens: 10,
            },
            CatalogEntry {
                id: "cc_b".into(),
                tool: "ax_explore".into(),
                summary: "x".repeat(400),
                original_tokens: 9_000,
            },
        ];
        let text = format_catalog(&entries, 80);
        assert!(text.contains("cc_a"));
        assert!(!text.contains(&"x".repeat(400)));
        assert!(text.contains("<ax_context_catalog>"));
    }

    #[test]
    fn ledger_line_has_counts_and_no_body() {
        let line = format_session_ledger(3, 9000, 40);
        assert!(line.contains("rows=3"));
        assert!(line.contains("stored_tokens=9000"));
        assert!(line.contains("inline_tokens=40"));
        assert!(line.starts_with("<ax_session_ledger>"));
    }

    #[tokio::test]
    async fn sessions_of_a_project_come_from_its_events_newest_first() {
        let path: PathBuf =
            std::env::temp_dir().join(format!("ax-session-activity-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}?mode=rwc", path.display()))
            .await
            .unwrap();
        for ddl in [
            "CREATE TABLE mcp_context_cache (id TEXT PRIMARY KEY, tool TEXT NOT NULL, body TEXT NOT NULL,
              original_tokens INTEGER NOT NULL, created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL, project TEXT)",
            "CREATE TABLE mcp_session_index (id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT, tool TEXT NOT NULL,
              summary TEXT NOT NULL, original_tokens INTEGER NOT NULL, cache_id TEXT, created_at INTEGER NOT NULL, project TEXT)",
            "CREATE TABLE mcp_call_log (id INTEGER PRIMARY KEY AUTOINCREMENT, tool TEXT NOT NULL, project TEXT, created_at INTEGER NOT NULL)",
        ] {
            sqlx::query(ddl).execute(&pool).await.unwrap();
        }
        let dir = tempfile::tempdir().unwrap();
        let here = project_scope(dir.path());
        let other = dir.path().join("other");
        std::fs::create_dir_all(&other).unwrap();
        let there = project_scope(&other);
        sqlx::query(
            "INSERT INTO mcp_context_cache VALUES ('cc_old', 'ax_node', 'b', 1, 1, 9999999999, ?)",
        )
        .bind(&here)
        .execute(&pool)
        .await
        .unwrap();
        for (session, tool, at, project, cache) in [
            ("axs_now", "ax_node", 300, Some(here.as_str()), None),
            ("axs_now", "ax_preflight", 200, Some(here.as_str()), None),
            ("axs_before", "ax_preflight", 100, None, Some("cc_old")), // older row, matched through its cache entry
            (
                "axs_elsewhere",
                "ax_preflight",
                400,
                Some(there.as_str()),
                None,
            ),
            ("axs_tool_only", "ax_logs", 450, Some(here.as_str()), None), // ax-admin: no preflight
            ("axs_logged", "ax_preflight", 50, None, None), // older row, matched through the call log
            ("axs_ambiguous", "ax_preflight", 70, None, None), // both projects called then: no proof
            (
                "not-a-session",
                "ax_preflight",
                500,
                Some(here.as_str()),
                None,
            ),
        ] {
            sqlx::query("INSERT INTO mcp_session_index (session_id, tool, summary, original_tokens, cache_id, created_at, project) VALUES (?, ?, 's', 1, ?, ?, ?)")
                .bind(session)
                .bind(tool)
                .bind(cache)
                .bind(at)
                .bind(project)
                .execute(&pool)
                .await
                .unwrap();
        }
        for (project, at) in [(&here, 51_000), (&here, 70_500), (&there, 71_000)] {
            sqlx::query("INSERT INTO mcp_call_log (tool, project, created_at) VALUES ('ax_preflight', ?, ?)")
                .bind(project)
                .bind(at)
                .execute(&pool)
                .await
                .unwrap();
        }
        let found = project_session_activity_with(&pool, dir.path(), 10)
            .await
            .unwrap();
        let ids: Vec<&str> = found.iter().map(|a| a.session_id.as_str()).collect();
        assert_eq!(ids, vec!["axs_now", "axs_before", "axs_logged"]);
        assert_eq!((found[0].last_at_ms, found[0].events), (300_000, 2));
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn counts_live_and_expired_without_selecting_bodies() {
        let path: PathBuf =
            std::env::temp_dir().join(format!("ax-context-cache-counts-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}?mode=rwc", path.display()))
            .await
            .unwrap();
        sqlx::query(
            "CREATE TABLE mcp_context_cache (
              id TEXT PRIMARY KEY,
              tool TEXT NOT NULL,
              body TEXT NOT NULL,
              original_tokens INTEGER NOT NULL,
              created_at INTEGER NOT NULL,
              expires_at INTEGER NOT NULL,
              project TEXT
            )",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "CREATE TABLE mcp_session_index (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              session_id TEXT,
              tool TEXT NOT NULL,
              summary TEXT NOT NULL,
              original_tokens INTEGER NOT NULL,
              cache_id TEXT,
              created_at INTEGER NOT NULL,
              project TEXT
            )",
        )
        .execute(&pool)
        .await
        .unwrap();
        let secret = "SECRET_BODY_SHOULD_NOT_LEAK";
        sqlx::query(
            "INSERT INTO mcp_context_cache (id, tool, body, original_tokens, created_at, expires_at)
             VALUES ('cc_live', 'ax_explore', ?1, 10, 1, 100),
                    ('cc_dead', 'ax_explore', ?1, 7, 1, 5)",
        )
        .bind(secret)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO mcp_session_index (session_id, tool, summary, original_tokens, cache_id, created_at)
             VALUES ('sess-1', 'ax_explore', 'one line', 10, 'cc_live', 1),
                    ('sess-1', 'ax_search', 'inline', 4, NULL, 1)",
        )
        .execute(&pool)
        .await
        .unwrap();
        let counts = context_cache_counts(&pool, 50, Some("sess-1"))
            .await
            .unwrap();
        assert_eq!(counts.live_rows, 1);
        assert_eq!(counts.stored_tokens, 10);
        assert_eq!(counts.expired_rows, 1);
        assert_eq!(counts.session_rows, 2);
        assert_eq!(counts.session_stored_tokens, 10);
        assert_eq!(counts.session_inline_tokens, 4);
        let rendered = format!("{counts:?}");
        assert!(!rendered.contains(secret));
        let _ = std::fs::remove_file(&path);
    }
    #[tokio::test]
    async fn ownership_migration_preserves_legacy_rows_and_is_idempotent() {
        let dir = std::env::temp_dir().join(format!("ax-scope-migration-{}", uuid_for_test()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("usage.db");
        let old = SqlitePool::connect(&format!("sqlite://{}?mode=rwc", path.display()))
            .await
            .unwrap();
        sqlx::query("CREATE TABLE mcp_context_cache (id TEXT PRIMARY KEY, tool TEXT NOT NULL, body TEXT NOT NULL, original_tokens INTEGER NOT NULL, created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL)").execute(&old).await.unwrap();
        sqlx::query(
            "INSERT INTO mcp_context_cache VALUES ('cc_legacy','ax_node','LEGACY',1,1,9999999999)",
        )
        .execute(&old)
        .await
        .unwrap();
        old.close().await;
        for _ in 0..2 {
            let pool = crate::store::open_pool_at(&path).await.unwrap();
            assert_eq!(load_body(&pool, "cc_legacy").await.unwrap(), "LEGACY");
            assert!(load_project_body(&pool, &dir, "cc_legacy").await.is_err());
            let a = dir.join("a");
            let b = dir.join("b");
            let id = project_cache_id(&a, "same body");
            assert_ne!(id, project_cache_id(&b, "same body"));
            assert_ne!(id, project_cache_id(&a, "changed body"));
            store_project_body(&pool, Some(&a), &id, "ax_node", "same body", 2)
                .await
                .unwrap();
            assert_eq!(
                load_project_body(&pool, &a, &id).await.unwrap(),
                "same body"
            );
            assert!(load_project_body(&pool, &b, &id).await.is_err());
            sqlx::query("UPDATE mcp_context_cache SET expires_at = 1 WHERE id = ?")
                .bind(&id)
                .execute(&pool)
                .await
                .unwrap();
            assert!(load_project_body(&pool, &a, &id).await.is_err());
            pool.close().await;
        }
    }

    fn uuid_for_test() -> String {
        format!(
            "{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        )
    }

    #[test]
    fn unicode_paging_preserves_every_character() {
        let body = "café 🐝 café 🐝";
        let mut offset = 0;
        let mut rebuilt = String::new();
        loop {
            let page = page_body(body, offset, Some(3));
            rebuilt.push_str(page.text.split("\n\n[ax context cache]").next().unwrap());
            match page.next_offset {
                Some(next) => offset = next,
                None => break,
            }
        }
        assert_eq!(rebuilt, body);
    }

    async fn reuse_row(pool: &SqlitePool, key: &str, conversation: &str, cache_id: &str) {
        sqlx::query(
            "INSERT INTO mcp_reuse_cache
             (reuse_key, conversation, tool, args_summary, cache_id, body_bytes,
              original_tokens, files_json, turn, created_at)
             VALUES (?, ?, 'ax_recall', '{}', ?, 1, 1, '[]', 0, 1)",
        )
        .bind(key)
        .bind(conversation)
        .bind(cache_id)
        .execute(pool)
        .await
        .unwrap();
    }

    async fn rows_quoting(pool: &SqlitePool, text: &str) -> (i64, i64) {
        let pattern = format!("%{text}%");
        let context: (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM mcp_context_cache WHERE body LIKE ?")
                .bind(&pattern)
                .fetch_one(pool)
                .await
                .unwrap();
        let reuse: (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM mcp_reuse_cache r
             JOIN mcp_context_cache c ON c.id = r.cache_id WHERE c.body LIKE ?",
        )
        .bind(&pattern)
        .fetch_one(pool)
        .await
        .unwrap();
        (context.0, reuse.0)
    }

    #[tokio::test]
    async fn purge_clears_project_reply_caches_only() {
        let (dir, pool, _guard) = temp_usage_db().await;
        let a = dir.path().join("a");
        let b = dir.path().join("b");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let (a_scope, b_scope) = (project_scope(&a), project_scope(&b));
        let secret = "purged memory: rotate the staging key on Fridays";
        let reply = format!("# Recall\n{secret}\n");

        // A's own reply, a reply copied in from a replica of A, B's reply and a
        // legacy row without a project, all quoting the memory.
        let a_id = project_cache_id(&a, &reply);
        store_project_body(&pool, Some(&a), &a_id, "ax_recall", &reply, 10)
            .await
            .unwrap();
        store_project_body(&pool, Some(&a), "cc_replica_0001", "ax_recall", &reply, 10)
            .await
            .unwrap();
        let b_id = project_cache_id(&b, &reply);
        store_project_body(&pool, Some(&b), &b_id, "ax_recall", &reply, 10)
            .await
            .unwrap();
        store_body(&pool, "cc_legacy_0001", "ax_recall", &reply, 10)
            .await
            .unwrap();
        reuse_row(&pool, "k-a", &format!("c1\u{1f}{a_scope}"), &a_id).await;
        reuse_row(
            &pool,
            "k-a-replica",
            &format!("replica_0001\u{1f}{a_scope}"),
            "cc_replica_0001",
        )
        .await;
        reuse_row(&pool, "k-b", &format!("c1\u{1f}{b_scope}"), &b_id).await;
        // A project whose path ends with A's path is another project.
        let nested = format!("c1\u{1f}/nested{a_scope}");
        reuse_row(&pool, "k-nested", &nested, &b_id).await;
        assert_eq!(rows_quoting(&pool, secret).await, (4, 4));

        let cleared = clear_project_reply_caches_with(&pool, &a).await.unwrap();
        assert_eq!(
            cleared,
            ReplyCachesCleared {
                context_rows: 2,
                reuse_rows: 2,
            }
        );
        assert!(load_project_body(&pool, &a, &a_id).await.is_err());
        assert!(load_project_body(&pool, &a, "cc_replica_0001")
            .await
            .is_err());
        let left: Vec<(String,)> =
            sqlx::query_as("SELECT conversation FROM mcp_reuse_cache ORDER BY reuse_key")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(left, vec![(format!("c1\u{1f}{b_scope}"),), (nested,)]);
        // What is left is B's and the legacy row, neither of which A can read.
        assert_eq!(rows_quoting(&pool, secret).await, (2, 2));
        assert_eq!(load_project_body(&pool, &b, &b_id).await.unwrap(), reply);
        assert_eq!(load_body(&pool, "cc_legacy_0001").await.unwrap(), reply);
        let mine: (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM mcp_context_cache WHERE project = ?")
                .bind(&a_scope)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(mine.0, 0);
    }
}

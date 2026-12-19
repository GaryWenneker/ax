//! Context-token savings estimation, MCP audit log, and agent session import.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::Datelike;
use serde::Serialize;
use serde_json::Value;
use walkdir::WalkDir;

use crate::cursor_state::{import_cursor_composer_state, normalize_cursor_model};
use crate::period::{resolve_period, UsagePeriod};
use crate::pricing::{
    input_cost_usd, price_for_model, price_for_model_with_source, pricing_info, reference_pricing,
    reference_pricing_with_source, refresh_price_cache_from_db, PricingInfo,
};
use crate::store::{open_pool, usage_db_path};
use crate::tokenizer::{
    count_file_line_range_tokens, count_file_tokens, count_tokens, tokenize_text,
    tokenizer_available, truncate_utf8, TokenizeResult,
};

/// Max bytes stored per preview column for token-chip drill-down.
pub const PREVIEW_MAX_BYTES: usize = 4096;

const GRAPH_TOOLS: &[&str] = &[
    "ax_explore",
    "ax_context",
    "ax_node",
    "ax_search",
    "ax_callers",
    "ax_callees",
    "ax_impact",
    "ax_affected",
];

/// JSON array keys whose string elements are project-relative file paths.
const FILE_PATH_ARRAY_KEYS: &[&str] = &[
    "relatedFiles",
    "related_files",
    "files",
    "affected",
    "pendingFiles",
    "pending_files",
    "test_files",
    "testFiles",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CounterfactualMode {
    /// Whole-file Read baseline (default — largest legitimate savings vs Cursor Read).
    Full,
    /// Symbol line span when start+end are known.
    Range,
    /// Per file: max(whole file, line span).
    Max,
}

fn counterfactual_mode() -> CounterfactualMode {
    match std::env::var("AX_SAVINGS_CF_MODE").ok().as_deref() {
        Some(s) if s.eq_ignore_ascii_case("range") => CounterfactualMode::Range,
        Some(s) if s.eq_ignore_ascii_case("max") => CounterfactualMode::Max,
        _ => CounterfactualMode::Full,
    }
}

fn counterfactual_mode_label() -> &'static str {
    match counterfactual_mode() {
        CounterfactualMode::Full => "full",
        CounterfactualMode::Range => "range",
        CounterfactualMode::Max => "max",
    }
}

pub fn is_savings_eligible_tool(tool: &str) -> bool {
    GRAPH_TOOLS.contains(&tool)
}

fn env_usize(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(default)
}

fn chars_per_token() -> usize {
    env_usize("AX_SAVINGS_CHARS_PER_TOKEN", 4).max(1)
}

fn tokens_per_line() -> i64 {
    env_usize("AX_SAVINGS_TOKENS_PER_LINE", 9).max(1) as i64
}

fn avg_file_tokens() -> i64 {
    env_usize("AX_SAVINGS_AVG_FILE_TOKENS", 3500).max(1) as i64
}

fn json_i64(v: &Value) -> Option<i64> {
    v.as_i64()
        .or_else(|| v.as_u64().and_then(|u| i64::try_from(u).ok()))
        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
}

fn file_path_from_obj(map: &serde_json::Map<String, Value>) -> Option<&str> {
    map.get("filePath")
        .or_else(|| map.get("file_path"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
}

fn start_line_from_obj(map: &serde_json::Map<String, Value>) -> Option<i64> {
    map.get("startLine")
        .or_else(|| map.get("start_line"))
        .and_then(json_i64)
}

fn end_line_from_obj(map: &serde_json::Map<String, Value>) -> Option<i64> {
    map.get("endLine")
        .or_else(|| map.get("end_line"))
        .and_then(json_i64)
}

#[derive(Debug, Clone, Default)]
struct FileSpan {
    min_start: i64,
    max_end: i64,
    has_start: bool,
    has_end: bool,
    /// Measured tokens from an inline `content` field (e.g. ax_context code blocks).
    content_fallback_tokens: i64,
}

impl FileSpan {
    fn merge(&mut self, start: Option<i64>, end: Option<i64>) {
        if let Some(s) = start.filter(|&n| n > 0) {
            self.min_start = if self.has_start {
                self.min_start.min(s)
            } else {
                s
            };
            self.has_start = true;
        }
        if let Some(e) = end.filter(|&n| n > 0) {
            self.max_end = self.max_end.max(e);
            self.has_end = true;
        }
    }

    fn has_line_span(&self) -> bool {
        self.has_start && self.has_end && self.max_end >= self.min_start
    }
}

fn merge_file_span(
    files: &mut HashMap<String, FileSpan>,
    path: &str,
    start: Option<i64>,
    end: Option<i64>,
) {
    files
        .entry(path.to_string())
        .and_modify(|span| span.merge(start, end))
        .or_insert_with(|| {
            let mut span = FileSpan::default();
            span.merge(start, end);
            span
        });
}

fn collect_file_refs(value: &Value, files: &mut HashMap<String, FileSpan>) {
    match value {
        Value::Object(map) => {
            if let Some(fp) = file_path_from_obj(map) {
                merge_file_span(files, fp, start_line_from_obj(map), end_line_from_obj(map));
                if let Some(content) = map.get("content").and_then(|v| v.as_str()) {
                    if !content.is_empty() {
                        let tokens = count_tokens(content) as i64;
                        files
                            .entry(fp.to_string())
                            .and_modify(|span| {
                                span.content_fallback_tokens =
                                    span.content_fallback_tokens.max(tokens);
                            })
                            .or_insert_with(|| FileSpan {
                                content_fallback_tokens: tokens,
                                ..FileSpan::default()
                            });
                    }
                }
            }
            for (key, v) in map {
                if FILE_PATH_ARRAY_KEYS.iter().any(|k| k == key) {
                    if let Value::Array(arr) = v {
                        for item in arr {
                            if let Some(path) = item.as_str().filter(|s| !s.is_empty()) {
                                merge_file_span(files, path, None, None);
                            } else {
                                collect_file_refs(item, files);
                            }
                        }
                        continue;
                    }
                }
                collect_file_refs(v, files);
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_file_refs(v, files);
            }
        }
        _ => {}
    }
}

fn heuristic_file_tokens(span: &FileSpan, tpl: i64, fallback: i64) -> i64 {
    if span.has_end {
        let lines = if span.has_line_span() {
            span.max_end - span.min_start + 1
        } else {
            span.max_end
        };
        lines.max(1) * tpl
    } else if span.content_fallback_tokens > 0 {
        span.content_fallback_tokens
    } else {
        fallback
    }
}

fn counterfactual_tokens_for_file(
    resolved: &Path,
    span: &FileSpan,
    tpl: i64,
    fallback: i64,
    mode: CounterfactualMode,
) -> (i64, bool) {
    let full = count_file_tokens(resolved);
    let range = if span.has_line_span() {
        count_file_line_range_tokens(resolved, span.min_start as u32, span.max_end as u32)
    } else {
        None
    };
    let heuristic = heuristic_file_tokens(span, tpl, fallback);
    let content = span.content_fallback_tokens;

    let pick = |prefer_range: bool| -> (i64, bool) {
        if prefer_range {
            if let Some(t) = range {
                return (t, true);
            }
        }
        if let Some(t) = full {
            return (t, true);
        }
        if content > 0 {
            return (content, true);
        }
        (heuristic, false)
    };

    match mode {
        CounterfactualMode::Full => pick(false),
        CounterfactualMode::Range => pick(true),
        CounterfactualMode::Max => {
            let mut best = heuristic;
            let mut exact = false;
            if let Some(t) = full {
                best = best.max(t);
                exact = true;
            }
            if let Some(t) = range {
                best = best.max(t);
                exact = true;
            }
            if content > 0 {
                best = best.max(content);
                exact = true;
            }
            (best, exact)
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SavingsEstimate {
    pub counterfactual_files: i64,
    /// Files whose counterfactual tokens were measured by tokenizing the
    /// actual file contents (as opposed to the line-count heuristic).
    pub counterfactual_exact_files: i64,
    pub counterfactual_tokens_est: i64,
    pub response_tokens_est: i64,
    pub tokens_saved_est: i64,
    pub savings_eligible: bool,
    /// Truncated MCP response text for token-chip visualization.
    pub response_preview: Option<String>,
    /// Truncated counterfactual file contents for token-chip visualization.
    pub counterfactual_preview: Option<String>,
}

fn read_span_preview(path: &Path, span: &FileSpan) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    if span.has_line_span() {
        let lines: Vec<&str> = text.lines().collect();
        let start_idx = (span.min_start.saturating_sub(1)) as usize;
        let end_idx = (span.max_end as usize).min(lines.len());
        if start_idx < end_idx {
            return Some(lines[start_idx..end_idx].join("\n"));
        }
    }
    Some(text.into_owned())
}

fn build_counterfactual_preview(
    files: &HashMap<String, FileSpan>,
    project_root: Option<&Path>,
) -> Option<String> {
    if files.is_empty() {
        return None;
    }
    let mut out = String::new();
    let mut paths: Vec<&String> = files.keys().collect();
    paths.sort();
    for file in paths {
        if out.len() >= PREVIEW_MAX_BYTES {
            break;
        }
        let Some(span) = files.get(file) else {
            continue;
        };
        let resolved = resolve_file_path(file, project_root);
        let Some(chunk) = read_span_preview(&resolved, span) else {
            continue;
        };
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        let remaining = PREVIEW_MAX_BYTES.saturating_sub(out.len());
        if remaining == 0 {
            break;
        }
        out.push_str(&truncate_utf8(&chunk, remaining));
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Resolve a file path from a graph response against the project root.
fn resolve_file_path(path: &str, project_root: Option<&Path>) -> PathBuf {
    let p = Path::new(path);
    if p.is_absolute() {
        return p.to_path_buf();
    }
    match project_root {
        Some(root) => root.join(p),
        None => p.to_path_buf(),
    }
}

/// Estimate context savings for one MCP call.
///
/// Response tokens are measured with the o200k BPE tokenizer. The
/// counterfactual (what Read/Grep without ax would have cost) uses whole-file
/// BPE when `AX_SAVINGS_CF_MODE=full` (default), symbol line spans when
/// `range`, or the per-file max when `max`. Unreadable files fall back to line
/// heuristics, inline `content` snippets, then avg file size.
pub fn estimate_savings(
    tool: &str,
    structured: &Value,
    response_text: &str,
    project_root: Option<&Path>,
) -> SavingsEstimate {
    estimate_savings_in_mode(
        tool,
        structured,
        response_text,
        project_root,
        counterfactual_mode(),
    )
}

/// `estimate_savings` with an explicit counterfactual mode instead of the
/// `AX_SAVINGS_CF_MODE` environment variable.
fn estimate_savings_in_mode(
    tool: &str,
    structured: &Value,
    response_text: &str,
    project_root: Option<&Path>,
    mode: CounterfactualMode,
) -> SavingsEstimate {
    let response_tokens_est = count_tokens(response_text) as i64;
    let savings_eligible = is_savings_eligible_tool(tool);
    let response_preview = if response_text.is_empty() {
        None
    } else {
        Some(truncate_utf8(response_text, PREVIEW_MAX_BYTES))
    };

    if !savings_eligible {
        return SavingsEstimate {
            response_tokens_est,
            savings_eligible: false,
            response_preview,
            ..Default::default()
        };
    }

    let mut files: HashMap<String, FileSpan> = HashMap::new();
    collect_file_refs(structured, &mut files);

    let tpl = tokens_per_line();
    let fallback = avg_file_tokens();
    let mut counterfactual_tokens_est: i64 = 0;
    let mut counterfactual_exact_files: i64 = 0;
    for (file, span) in &files {
        let resolved = resolve_file_path(file, project_root);
        let (tokens, exact) = counterfactual_tokens_for_file(&resolved, span, tpl, fallback, mode);
        counterfactual_tokens_est += tokens;
        if exact {
            counterfactual_exact_files += 1;
        }
    }

    let counterfactual_files = files.len() as i64;
    let tokens_saved_est = (counterfactual_tokens_est - response_tokens_est).max(0);
    let counterfactual_preview = build_counterfactual_preview(&files, project_root);

    SavingsEstimate {
        counterfactual_files,
        counterfactual_exact_files,
        counterfactual_tokens_est,
        response_tokens_est,
        tokens_saved_est,
        savings_eligible: true,
        response_preview,
        counterfactual_preview,
    }
}

#[derive(Debug, Clone)]
pub struct McpCallRecord {
    pub tool: String,
    pub project: Option<String>,
    pub response_chars: i64,
    pub response_tokens_est: i64,
    pub counterfactual_files: Option<i64>,
    pub counterfactual_exact_files: Option<i64>,
    pub counterfactual_tokens_est: Option<i64>,
    pub tokens_saved_est: Option<i64>,
    pub duration_ms: Option<i64>,
    pub ok: bool,
    pub savings_eligible: bool,
    pub response_preview: Option<String>,
    pub counterfactual_preview: Option<String>,
    /// `mcp` for MCP tool calls, `cli` for a command-line twin.
    pub transport: String,
    /// The chat this call belongs to, when the caller knows it. The call log
    /// and the Sessions page link to each other through it.
    pub session_id: Option<String>,
    /// True for a call an ax part made itself (ax-admin, a background job). Its
    /// answer did not reach an agent, so it is stored with zero sent tokens and
    /// stays out of every token, cost and context total.
    pub internal: bool,
    /// What the caller sent: the arguments or the command line. Stored redacted
    /// and cut to [`PREVIEW_MAX_BYTES`].
    pub request_preview: Option<String>,
    /// The user prompt the call carries (preflight `prompt`, answer `question`,
    /// turn begin). Stored redacted and cut like a preview.
    pub prompt: Option<String>,
    /// The earlier call this one continues. The insert links it to the most
    /// recent earlier call of the project whose reply carried it.
    pub follow_up: Option<crate::call_links::FollowUp>,
    /// Share (0..1) of a preflight reply with no relation to the prompt.
    pub noise_ratio: Option<f64>,
    /// What a preflight reply injected, item by item (kind, id, characters):
    /// the compact manifest [`crate::preflight_quality::manifest_json`] builds
    /// from the full reply. `None` for every other tool.
    pub inject_items: Option<String>,
}

/// Upkeep tools: their answer tells an agent only that the work ran, so the call
/// log keeps them but no token, cost or context total counts them.
pub const INTERNAL_TOOLS: &[&str] = &[
    "ax_sync",
    "ax_index",
    "ax_offline",
    "ax_policy_index",
    "ax_lsp",
    "ax_cache_status",
];

/// Whether a call of `tool` is internal by its name alone. The MCP server also
/// marks every call from ax-admin internal.
pub fn is_internal_tool(tool: &str) -> bool {
    INTERNAL_TOOLS.contains(&tool)
}

/// A preview as it is stored: secrets masked, then cut.
fn stored_preview(text: Option<&str>) -> Option<String> {
    let text = text.map(str::trim).filter(|t| !t.is_empty())?;
    Some(truncate_utf8(
        &ax_utils::redact::redact_text(text),
        PREVIEW_MAX_BYTES,
    ))
}

/// The arguments of a tool call as a request preview: secrets masked by key and
/// by shape, private `_` keys left out.
pub fn request_preview_of(args: &Value) -> Option<String> {
    let shown = match args {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(key, _)| !key.starts_with('_'))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
        ),
        other => other.clone(),
    };
    if shown.as_object().is_some_and(|map| map.is_empty()) || shown.is_null() {
        return None;
    }
    let text = serde_json::to_string_pretty(&ax_utils::redact::redact_json(&shown)).ok()?;
    stored_preview(Some(&text))
}

fn insert_is_retryable(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    lower.contains("database is locked")
        || lower.contains("database is busy")
        || lower.contains("sqlite_busy")
}

async fn record_mcp_call_once(record: &McpCallRecord) -> Result<(), String> {
    let pool = open_pool().await.map_err(|e| e.to_string())?;
    let now = chrono::Utc::now().timestamp_millis();
    // One key per project: a plain Windows root (`C:\x`) is stored in the
    // verbatim form (`\\?\C:\x`) that `project_scope` gives.
    let project = record
        .project
        .as_deref()
        .map(crate::project_key::project_key);
    let origin = match record.follow_up.as_ref() {
        Some(follow_up) => find_origin_call(&pool, project.as_deref(), follow_up, None).await,
        None => None,
    };
    sqlx::query(
        "INSERT INTO mcp_call_log
         (tool, project, response_chars, response_tokens_est, counterfactual_files,
          counterfactual_exact_files, counterfactual_tokens_est, tokens_saved_est,
          duration_ms, ok, savings_eligible, response_preview, counterfactual_preview,
          created_at, transport, session_id, internal, request_preview,
          prompt, origin_call_id, noise_ratio, inject_items)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&record.tool)
    .bind(&project)
    .bind(record.response_chars)
    // What was sent, also for an internal call (ax-admin's own, flagged
    // `internal`): totals leave internal rows out by that flag.
    .bind(record.response_tokens_est)
    .bind(record.counterfactual_files)
    .bind(record.counterfactual_exact_files)
    .bind(
        record
            .counterfactual_tokens_est
            .filter(|_| !record.internal),
    )
    .bind(record.tokens_saved_est.filter(|_| !record.internal))
    .bind(record.duration_ms)
    .bind(i64::from(record.ok))
    .bind(i64::from(record.savings_eligible && !record.internal))
    .bind(stored_preview(record.response_preview.as_deref()))
    .bind(stored_preview(record.counterfactual_preview.as_deref()))
    .bind(now)
    .bind(&record.transport)
    .bind(
        record
            .session_id
            .as_deref()
            .filter(|s| !s.trim().is_empty()),
    )
    .bind(i64::from(record.internal))
    .bind(stored_preview(record.request_preview.as_deref()))
    .bind(stored_preview(record.prompt.as_deref()))
    .bind(origin)
    .bind(
        record
            .noise_ratio
            .filter(|r| r.is_finite())
            .map(|r| r.clamp(0.0, 1.0)),
    )
    .bind(record.inject_items.as_deref())
    .execute(&pool)
    .await
    .map_err(|e| e.to_string())?;
    // The savings estimate of this call used the file-token cache.
    crate::tokenizer::flush_token_cache_counters(&pool).await;
    if let Some(project) = project.as_deref() {
        crate::retention::maybe_prune_call_log(&pool, project).await;
    }
    Ok(())
}

pub async fn record_mcp_call(record: McpCallRecord) -> Result<(), String> {
    if crate::recording::no_record() {
        return Ok(());
    }
    let mut attempt = 0u64;
    loop {
        match record_mcp_call_once(&record).await {
            Ok(()) => return Ok(()),
            Err(err) if insert_is_retryable(&err) && attempt < 3 => {
                attempt += 1;
                tokio::time::sleep(std::time::Duration::from_millis(20 * attempt)).await;
            }
            Err(err) => return Err(err),
        }
    }
}

/// How far back (in call-log ids) a follow-up looks for the call it continues,
/// and how far ahead an older call looks for its follow-ups.
const FOLLOW_UP_WINDOW: i64 = 5_000;

/// The most recent earlier call of `project` whose reply carried what
/// `follow_up` continues. `before` bounds the search for a row already stored.
/// A call that is itself a follow-up is never an origin.
async fn find_origin_call(
    pool: &sqlx::SqlitePool,
    project: Option<&str>,
    follow_up: &crate::call_links::FollowUp,
    before: Option<i64>,
) -> Option<i64> {
    sqlx::query_scalar::<_, i64>(
        "SELECT id FROM mcp_call_log
         WHERE project IS ?1 AND (?2 IS NULL OR tool = ?2) AND tool <> 'ax_expand'
           AND (?3 IS NULL OR id < ?3)
           AND id > COALESCE(?3, (SELECT COALESCE(MAX(id), 0) + 1 FROM mcp_call_log)) - ?5
           AND origin_call_id IS NULL
           AND COALESCE(request_preview, '') NOT LIKE '%model-job%'
           AND COALESCE(request_preview, '') NOT LIKE '%modelJob%'
           AND response_preview LIKE ?4 ESCAPE '\\'
         ORDER BY id DESC LIMIT 1",
    )
    .bind(project)
    .bind(follow_up.origin_tool())
    .bind(before)
    .bind(follow_up.like_pattern())
    .bind(FOLLOW_UP_WINDOW)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
}

/// One row of the MCP call log as shown to an administrator. It carries no
/// argument, prompt or response text: only what was called and how it went.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpCallLogEntry {
    pub id: i64,
    /// Unix time in milliseconds.
    pub at: i64,
    pub tool: String,
    pub transport: String,
    pub ok: bool,
    pub duration_ms: Option<i64>,
    pub response_chars: i64,
    pub response_tokens: i64,
    /// Whether this call counts toward the savings estimate (graph answers that replace file reads).
    pub savings_eligible: bool,
    /// Estimated tokens saved compared with reading the files themselves.
    pub tokens_saved: Option<i64>,
    /// Files an agent would have read without this answer, and their estimated tokens.
    pub counterfactual_files: Option<i64>,
    pub counterfactual_tokens: Option<i64>,
    /// Of those files, how many were named exactly by the answer.
    pub counterfactual_exact_files: Option<i64>,
    /// Set when the row was copied in from another machine.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replica_origin: Option<String>,
    /// The chat the call belongs to. Absent on calls recorded before ax kept it,
    /// and on calls made outside a chat.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    /// An ax part made this call itself: shown, never counted in a total.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub internal: bool,
    /// What the caller sent (arguments or command line), secrets masked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_preview: Option<String>,
    /// The start of what ax answered, secrets masked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response_preview: Option<String>,
    /// How many characters of the answer the log kept (the first
    /// [`PREVIEW_MAX_BYTES`] bytes); `response_chars` is what the agent got.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response_kept_chars: Option<i64>,
    /// The user prompt this call carries: stored, or read from the request
    /// preview of a call logged before ax stored it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// The earlier call this follow-up continues.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin_call_id: Option<i64>,
    /// The prompt of that earlier call: a follow-up carries none of its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin_prompt: Option<String>,
    /// Later calls that continue this one, oldest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub follow_ups: Vec<i64>,
    /// Share (0..1) of a preflight reply with no relation to the prompt.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub noise_ratio: Option<f64>,
}

/// The average noise of the preflight calls a call-log filter covers.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpCallNoise {
    /// Average share (0..1) of a preflight reply with no relation to the prompt.
    pub average: Option<f64>,
    /// Preflight calls that carried a noise measurement.
    pub calls: i64,
}

/// Average noise of the preflight calls of `project`, narrowed like a call-log
/// page (`tool`, `session`).
pub async fn mcp_call_noise(
    project: &str,
    tool: Option<&str>,
    session: Option<&str>,
) -> Result<McpCallNoise, String> {
    let project = crate::project_key::project_key(project);
    let pool = open_pool().await.map_err(|e| e.to_string())?;
    let (average, calls): (Option<f64>, i64) = sqlx::query_as(
        "SELECT AVG(noise_ratio), COUNT(noise_ratio) FROM mcp_call_log
         WHERE project = ?1 AND tool = 'ax_preflight' AND noise_ratio IS NOT NULL
           AND (?2 IS NULL OR tool = ?2) AND (?3 IS NULL OR session_id = ?3)",
    )
    .bind(project)
    .bind(tool)
    .bind(session)
    .fetch_one(&pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(McpCallNoise { average, calls })
}

pub const MCP_CALL_LOG_DEFAULT_LIMIT: i64 = 100;
pub const MCP_CALL_LOG_MAX_LIMIT: i64 = 500;

/// Clamp a requested page size to `1..=MCP_CALL_LOG_MAX_LIMIT`.
pub fn mcp_call_log_limit(requested: Option<i64>) -> i64 {
    requested
        .unwrap_or(MCP_CALL_LOG_DEFAULT_LIMIT)
        .clamp(1, MCP_CALL_LOG_MAX_LIMIT)
}

/// Latest MCP calls of one project, newest first. `before` continues after an
/// earlier page (pass the smallest `id` it returned). `session` keeps only the
/// calls of one chat.
pub async fn recent_mcp_calls(
    project: &str,
    limit: Option<i64>,
    before: Option<i64>,
    tool: Option<&str>,
    session: Option<&str>,
) -> Result<Vec<McpCallLogEntry>, String> {
    query_mcp_calls(project, limit, before, tool, session, None, 0).await
}

/// A window of the call log, newest first: `limit` calls from `offset` on, of
/// the calls older than `before` (the list as it stood when it was first read,
/// so new calls do not move the window). Used by virtual lists.
pub async fn mcp_call_window(
    project: &str,
    limit: Option<i64>,
    offset: i64,
    before: Option<i64>,
    tool: Option<&str>,
    session: Option<&str>,
    outcome: Option<&str>,
) -> Result<Vec<McpCallLogEntry>, String> {
    query_mcp_calls_where(
        project,
        limit,
        before,
        tool,
        session,
        None,
        offset.max(0),
        outcome,
    )
    .await
}

/// How many calls of the call log match: the total a virtual list scrolls over.
/// `outcome` is `failed` (only failed calls) or `saving` (only calls that saved tokens).
pub async fn mcp_call_count(
    project: &str,
    before: Option<i64>,
    tool: Option<&str>,
    session: Option<&str>,
    outcome: Option<&str>,
) -> Result<i64, String> {
    let project = crate::project_key::project_key(project);
    let pool = open_pool().await.map_err(|e| e.to_string())?;
    let (count,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM mcp_call_log
         WHERE project = ?1 AND (?2 IS NULL OR id < ?2) AND (?3 IS NULL OR tool = ?3)
               AND (?4 IS NULL OR session_id = ?4)
               AND (?5 IS NULL OR (?5 = 'failed' AND ok = 0)
                    OR (?5 = 'saving' AND (CASE WHEN tokens_saved_est IS NOT NULL THEN tokens_saved_est
                        ELSE COALESCE(counterfactual_tokens_est, 0) - COALESCE(response_tokens_est, 0) END) > 0))",
    )
    .bind(project)
    .bind(before)
    .bind(tool)
    .bind(session)
    .bind(outcome)
    .fetch_one(&pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(count)
}

/// One call of the call log with what the caller sent and what ax answered,
/// secrets masked. A page of the log never carries these bodies; one call does.
pub async fn mcp_call_entry(project: &str, id: i64) -> Result<Option<McpCallLogEntry>, String> {
    Ok(
        query_mcp_calls(project, Some(1), None, None, None, Some(id), 0)
            .await?
            .into_iter()
            .next(),
    )
}

async fn query_mcp_calls(
    project: &str,
    limit: Option<i64>,
    before: Option<i64>,
    tool: Option<&str>,
    session: Option<&str>,
    id: Option<i64>,
    offset: i64,
) -> Result<Vec<McpCallLogEntry>, String> {
    query_mcp_calls_where(project, limit, before, tool, session, id, offset, None).await
}

#[allow(clippy::too_many_arguments)]
async fn query_mcp_calls_where(
    project: &str,
    limit: Option<i64>,
    before: Option<i64>,
    tool: Option<&str>,
    session: Option<&str>,
    id: Option<i64>,
    offset: i64,
    outcome: Option<&str>,
) -> Result<Vec<McpCallLogEntry>, String> {
    use sqlx::Row as _;
    let project = crate::project_key::project_key(project);
    let pool = open_pool().await.map_err(|e| e.to_string())?;
    let rows = sqlx::query(
        "SELECT id, created_at, tool, transport, ok, duration_ms, response_chars, response_tokens_est,
                savings_eligible, tokens_saved_est, counterfactual_files, counterfactual_tokens_est,
                counterfactual_exact_files, replica_origin, session_id, internal,
                request_preview, response_preview, prompt, origin_call_id, noise_ratio
         FROM mcp_call_log
         WHERE project = ?1 AND (?2 IS NULL OR id < ?2) AND (?3 IS NULL OR tool = ?3)
               AND (?5 IS NULL OR session_id = ?5) AND (?6 IS NULL OR id = ?6)
               AND (?8 IS NULL OR (?8 = 'failed' AND ok = 0)
                    OR (?8 = 'saving' AND (CASE WHEN tokens_saved_est IS NOT NULL THEN tokens_saved_est
                        ELSE COALESCE(counterfactual_tokens_est, 0) - COALESCE(response_tokens_est, 0) END) > 0))
         ORDER BY id DESC LIMIT ?4 OFFSET ?7",
    )
    .bind(&project)
    .bind(before)
    .bind(tool)
    .bind(mcp_call_log_limit(limit))
    .bind(session)
    .bind(id)
    .bind(offset)
    .bind(outcome)
    .fetch_all(&pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut full_previews = Vec::with_capacity(rows.len());
    let mut entries = rows
        .iter()
        .map(|row| -> Result<McpCallLogEntry, sqlx::Error> {
            let request: Option<String> = row.try_get("request_preview")?;
            let response: Option<String> = row.try_get("response_preview")?;
            full_previews.push((request.clone(), response.clone()));
            Ok(McpCallLogEntry {
                id: row.try_get("id")?,
                at: row.try_get("created_at")?,
                tool: row.try_get("tool")?,
                transport: row.try_get("transport")?,
                ok: row.try_get::<i64, _>("ok")? != 0,
                duration_ms: row.try_get("duration_ms")?,
                response_chars: row.try_get("response_chars")?,
                response_tokens: row.try_get("response_tokens_est")?,
                savings_eligible: row.try_get::<i64, _>("savings_eligible")? != 0,
                tokens_saved: row.try_get("tokens_saved_est")?,
                counterfactual_files: row.try_get("counterfactual_files")?,
                counterfactual_tokens: row.try_get("counterfactual_tokens_est")?,
                counterfactual_exact_files: row.try_get("counterfactual_exact_files")?,
                replica_origin: row.try_get("replica_origin")?,
                session_id: row
                    .try_get::<Option<String>, _>("session_id")?
                    .filter(|s| !s.is_empty()),
                internal: row.try_get::<i64, _>("internal")? != 0,
                response_kept_chars: response.as_deref().map(|t| t.chars().count() as i64),
                request_preview: request.filter(|_| id.is_some()),
                response_preview: response.filter(|_| id.is_some()),
                prompt: row
                    .try_get::<Option<String>, _>("prompt")?
                    .filter(|p| !p.trim().is_empty()),
                origin_call_id: row.try_get("origin_call_id")?,
                origin_prompt: None,
                follow_ups: Vec::new(),
                noise_ratio: row.try_get("noise_ratio")?,
            })
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    link_call_log_entries(&pool, &project, &mut entries, &full_previews).await;
    Ok(entries)
}

/// Fill the prompt, origin and follow-ups of a page of the call log. Rows
/// logged before ax stored them get both from their request and response
/// previews; nothing is written back.
async fn link_call_log_entries(
    pool: &sqlx::SqlitePool,
    project: &str,
    entries: &mut [McpCallLogEntry],
    previews: &[(Option<String>, Option<String>)],
) {
    use crate::call_links::{like_escape, links_from_preview, pending_jobs};
    // Stored follow-ups of every call on this page, in one read.
    let (low, high) = entries.iter().fold((i64::MAX, i64::MIN), |(lo, hi), e| {
        (lo.min(e.id), hi.max(e.id))
    });
    let stored: Vec<(i64, i64)> = if entries.is_empty() {
        Vec::new()
    } else {
        sqlx::query_as(
            "SELECT origin_call_id, id FROM mcp_call_log
             WHERE origin_call_id BETWEEN ?1 AND ?2 ORDER BY id",
        )
        .bind(low)
        .bind(high)
        .fetch_all(pool)
        .await
        .unwrap_or_default()
    };
    for (entry, (request, response)) in entries.iter_mut().zip(previews) {
        entry.follow_ups = stored
            .iter()
            .filter(|(origin, _)| *origin == entry.id)
            .map(|(_, id)| *id)
            .collect();
        let derived = request
            .as_deref()
            .map(|r| links_from_preview(&entry.tool, r))
            .unwrap_or_default();
        if entry.prompt.is_none() && entry.origin_call_id.is_none() {
            entry.prompt = derived.prompt.clone();
        }
        if entry.origin_call_id.is_none() {
            if let Some(follow_up) = derived.follow_up.as_ref() {
                entry.origin_call_id =
                    find_origin_call(pool, Some(project), follow_up, Some(entry.id)).await;
            }
        }
        // An older call that left a model job pending: the calls that asked for it.
        let is_follow_up = entry.origin_call_id.is_some() || derived.follow_up.is_some();
        if entry.tool == "ax_preflight" && !is_follow_up {
            for job in response.as_deref().map(pending_jobs).unwrap_or_default() {
                let later: Vec<i64> = sqlx::query_scalar(
                    "SELECT id FROM mcp_call_log
                     WHERE project = ?1 AND tool = 'ax_preflight' AND origin_call_id IS NULL
                       AND id > ?2 AND id <= ?2 + ?3 AND request_preview LIKE ?4 ESCAPE '\\'
                     ORDER BY id",
                )
                .bind(project)
                .bind(entry.id)
                .bind(FOLLOW_UP_WINDOW)
                .bind(format!("%{}%", like_escape(&job)))
                .fetch_all(pool)
                .await
                .unwrap_or_default();
                entry.follow_ups.extend(later);
            }
            entry.follow_ups.sort_unstable();
            entry.follow_ups.dedup();
        }
        if let Some(origin) = entry.origin_call_id {
            entry.origin_prompt = call_prompt(pool, origin).await;
        }
    }
}

/// The prompt of one call: stored, else read from its request preview.
async fn call_prompt(pool: &sqlx::SqlitePool, id: i64) -> Option<String> {
    let (tool, prompt, request): (String, Option<String>, Option<String>) =
        sqlx::query_as("SELECT tool, prompt, request_preview FROM mcp_call_log WHERE id = ?1")
            .bind(id)
            .fetch_optional(pool)
            .await
            .ok()
            .flatten()?;
    prompt
        .filter(|p| !p.trim().is_empty())
        .or_else(|| request.and_then(|r| crate::call_links::links_from_preview(&tool, &r).prompt))
}

/// Markdown table of a call-log page.
pub fn format_mcp_call_log(entries: &[McpCallLogEntry]) -> String {
    let mut text = format!("MCP call log: {} call(s), newest first\n", entries.len());
    if !entries.is_empty() {
        text.push_str(
            "\n| Time (UTC) | Tool | Transport | Result | ms | Tokens |\n|---|---|---|---|---|---|\n",
        );
    }
    for entry in entries {
        let time = chrono::DateTime::<chrono::Utc>::from_timestamp_millis(entry.at)
            .map(|t| t.format("%Y-%m-%d %H:%M:%S").to_string())
            .unwrap_or_default();
        let duration = entry
            .duration_ms
            .map(|ms| ms.to_string())
            .unwrap_or_else(|| "-".into());
        text.push_str(&format!(
            "| {time} | {} | {} | {} | {duration} | {} |\n",
            entry.tool,
            entry.transport,
            if entry.ok { "ok" } else { "error" },
            entry.response_tokens
        ));
    }
    text
}

pub fn spawn_record_mcp_call(record: McpCallRecord) {
    crate::background::spawn_write(async move {
        if let Err(err) = record_mcp_call(record).await {
            tracing::warn!("savings log insert failed: {err}");
        }
    });
}

struct CliStash {
    tool: String,
    structured: Value,
    response_text: String,
}

static CLI_STASH: std::sync::Mutex<Option<CliStash>> = std::sync::Mutex::new(None);

/// MCP tool name for a CLI command that should appear on the Savings page.
/// Commands without a twin (`install`, `web`, `mcp`, …) return `None`.
pub fn cli_mcp_tool(command: &str) -> Option<&'static str> {
    match command {
        "query" => Some("ax_search"),
        "explore" => Some("ax_explore"),
        "node" => Some("ax_node"),
        "context" => Some("ax_context"),
        "callers" => Some("ax_callers"),
        "callees" => Some("ax_callees"),
        "impact" => Some("ax_impact"),
        "path" => Some("ax_path"),
        "affected" => Some("ax_affected"),
        "preflight" => Some("ax_preflight"),
        "status" => Some("ax_status"),
        "session" => Some("ax_session"),
        "remember" => Some("ax_remember"),
        "recall" => Some("ax_recall"),
        "sync" => Some("ax_sync"),
        "index" => Some("ax_index"),
        _ => None,
    }
}

/// Keep the structured result of a CLI graph command until [`flush_cli_call`].
pub fn stash_cli_result(tool: &str, structured: &Value, response_text: &str) {
    let mut slot = CLI_STASH.lock().unwrap_or_else(|e| e.into_inner());
    *slot = Some(CliStash {
        tool: tool.to_string(),
        structured: structured.clone(),
        response_text: response_text.to_string(),
    });
}

/// Keep what a CLI command printed as its reply, unless the command stashed
/// its own result. The tool is the command's MCP twin.
pub fn stash_cli_output(tool: &str, printed: &str) {
    let mut slot = CLI_STASH.lock().unwrap_or_else(|e| e.into_inner());
    if slot.is_none() && !printed.trim().is_empty() {
        *slot = Some(CliStash {
            tool: tool.to_string(),
            structured: Value::Object(Default::default()),
            response_text: printed.to_string(),
        });
    }
}

static CLI_LINKS: std::sync::Mutex<Option<crate::call_links::CallLinks>> =
    std::sync::Mutex::new(None);

/// Keep the prompt and follow-up link of the tool a CLI command ran in-process
/// (`ax turn begin` reads its prompt from stdin, so the command line lacks it).
pub fn stash_cli_call_links(tool: &str, args: &Value) {
    let links = crate::call_links::links_from_args(tool, args);
    if links.prompt.is_some() || links.follow_up.is_some() {
        *CLI_LINKS.lock().unwrap_or_else(|e| e.into_inner()) = Some(links);
    }
}

fn take_cli_links() -> Option<crate::call_links::CallLinks> {
    CLI_LINKS.lock().unwrap_or_else(|e| e.into_inner()).take()
}

fn take_cli_stash() -> Option<CliStash> {
    CLI_STASH.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Write one Savings row for a CLI command and wait for the insert.
/// A command with no MCP twin writes nothing. Graph commands should
/// [`stash_cli_result`] first so the counterfactual uses their payload.
pub async fn flush_cli_call(
    command: &str,
    project: Option<&Path>,
    duration_ms: i64,
    ok: bool,
) -> Result<(), String> {
    let stashed = take_cli_stash();
    let (tool, structured, text) = if let Some(stashed) = stashed {
        (stashed.tool, stashed.structured, stashed.response_text)
    } else if let Some(twin) = cli_mcp_tool(command) {
        (
            twin.to_string(),
            Value::Object(Default::default()),
            String::new(),
        )
    } else {
        return Ok(());
    };
    let est = estimate_savings(&tool, &structured, &text, project);
    let eligible = ok && est.savings_eligible;
    // The chat this command ran under: the CLI binding (`--session`, `AX_SESSION`,
    // the current CLI session), else the turn a hook opened.
    let session_id = crate::cli_session::process_session()
        .or_else(|| project.and_then(crate::mcp_verbose_log::open_turn_session));
    if let Some(session) = session_id.as_deref() {
        // Same per-call trail an MCP call leaves: a session event with the reply
        // and a line in the session's durable transcript when one is open.
        if ok && !text.trim().is_empty() {
            let _ = crate::context_cache::note_session_event(
                Some(session),
                &tool,
                &text,
                None,
                project,
            )
            .await;
        }
        // Only a chat this command was run for names its transcript: `--session`,
        // `AX_SESSION` or the turn a hook opened. The CLI's current session is a guess
        // (another program's command would land in a chat it was never part of).
        let named = crate::cli_session::process_binding()
            .is_none_or(|b| matches!(b.origin, "flag" | "env" | "hook-turn"));
        let noted = ok && named && tool != "ax_durable" && !crate::recording::no_record();
        if let (true, Some(root)) = (noted, project) {
            let summary: String = text.chars().take(160).collect();
            let _ = crate::durable::note_project_tool_if_open(root, session, &tool, &summary).await;
        }
    }
    let tool_name = tool.clone();
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let links =
        take_cli_links().unwrap_or_else(|| crate::call_links::links_from_argv(&tool, &argv));
    let noise_ratio = crate::call_links::noise_ratio_of(&structured);
    let inject_items = crate::preflight_quality::manifest_json(&tool, &text);
    record_mcp_call(McpCallRecord {
        tool,
        project: project.map(|p| p.display().to_string()),
        response_chars: text.chars().count() as i64,
        response_tokens_est: est.response_tokens_est,
        counterfactual_files: eligible.then_some(est.counterfactual_files),
        counterfactual_exact_files: eligible.then_some(est.counterfactual_exact_files),
        counterfactual_tokens_est: eligible.then_some(est.counterfactual_tokens_est),
        tokens_saved_est: eligible.then_some(est.tokens_saved_est),
        duration_ms: Some(duration_ms),
        ok,
        savings_eligible: eligible,
        response_preview: est.response_preview,
        counterfactual_preview: eligible.then_some(est.counterfactual_preview).flatten(),
        transport: "cli".into(),
        internal: is_internal_tool(&tool_name),
        request_preview: stored_preview(Some(&cli_command_line())),
        session_id,
        prompt: links.prompt,
        follow_up: links.follow_up,
        noise_ratio,
        inject_items,
    })
    .await
}

/// The command line this process ran with, the program name left out.
fn cli_command_line() -> String {
    std::env::args().skip(1).collect::<Vec<_>>().join(" ")
}

#[derive(Debug, Clone)]
pub struct SavingsQuery {
    pub period: UsagePeriod,
    pub from: Option<String>,
    pub to: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ToolSavingsRow {
    pub tool: String,
    pub calls: i64,
    /// Graph-tool invocations (savings-eligible subset of `calls`).
    pub graph_calls: i64,
    pub failed_calls: i64,
    pub tokens_saved_est: i64,
    pub counterfactual_files: i64,
    pub counterfactual_tokens_est: i64,
    pub graph_response_tokens_est: i64,
    /// Average wall time when `duration_ms` was recorded.
    pub avg_duration_ms: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct DailySavings {
    pub date: String,
    pub tokens_saved_est: i64,
    pub calls: i64,
    pub graph_calls: i64,
    pub failed_calls: i64,
    pub counterfactual_files: i64,
    pub counterfactual_tokens_est: i64,
    pub graph_response_tokens_est: i64,
    pub cost_saved_usd_est: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct WeekdaySavingsRow {
    /// 0 = Sunday … 6 = Saturday (SQLite `%w`).
    pub weekday: i64,
    pub label: String,
    pub tokens_saved_est: i64,
    pub calls: i64,
    pub graph_calls: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct HourSavingsRow {
    /// 0–23 local hour of day.
    pub hour: i64,
    pub label: String,
    pub tokens_saved_est: i64,
    pub calls: i64,
    pub graph_calls: i64,
}

/// Hourly (or finer) savings buckets for navigable time charts.
#[derive(Debug, Clone, Serialize)]
pub struct TimelineBucket {
    /// Local timestamp label, e.g. `2026-07-21 14:00`.
    pub bucket: String,
    pub tokens_saved_est: i64,
    pub calls: i64,
    pub graph_calls: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProjectSavingsRow {
    pub project: String,
    pub calls: i64,
    pub graph_calls: i64,
    pub tokens_saved_est: i64,
    pub counterfactual_files: i64,
}

/// One model or agent line in a session cost rollup.
#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct SessionGroupSpend {
    pub label: String,
    pub usd: f64,
}

/// Catalog spend from imported sessions on one local calendar day.
#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct SessionDaySpend {
    pub day: String,
    pub usd: f64,
}

/// Model, agent, and input-token totals from `agent_session_log` for one period.
#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct SessionCostCoverage {
    pub models: Vec<SessionGroupSpend>,
    pub agents: Vec<SessionGroupSpend>,
    pub input_tokens: i64,
    pub input_known: bool,
    pub output_tokens: i64,
    pub output_known: bool,
    pub spend_usd: f64,
    pub by_day: Vec<SessionDaySpend>,
    /// Recorded session time, rounded up to the next minute. Zero when no session has an end at or after its start.
    pub minutes: u64,
    /// One entry per imported session, so a cost report can merge only the sessions
    /// that have no quoted usage events of their own.
    #[serde(skip)]
    pub sessions: Vec<SessionCostEntry>,
}

/// Catalog spend and token counts of one imported session.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SessionCostEntry {
    pub agent: String,
    pub session_id: String,
    pub model: String,
    pub usd: f64,
    /// Local calendar day the session started, as `YYYY-MM-DD`.
    pub day: Option<String>,
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    /// When the session started, in Unix milliseconds.
    pub started_at: Option<i64>,
}

impl SessionCostCoverage {
    /// The sessions that started at or after `from_ms`, with the totals taken
    /// from those sessions only. A session without a start time is left out.
    /// `minutes` is 0: an entry does not keep how long its session ran.
    pub fn since(&self, from_ms: i64) -> SessionCostCoverage {
        let mut models: HashMap<String, f64> = HashMap::new();
        let mut agents: HashMap<String, f64> = HashMap::new();
        let mut days: HashMap<String, f64> = HashMap::new();
        let mut out = SessionCostCoverage::default();
        for entry in &self.sessions {
            if !entry.started_at.is_some_and(|at| at >= from_ms) {
                continue;
            }
            *models.entry(entry.model.clone()).or_default() += entry.usd;
            *agents.entry(agent_label(&entry.agent)).or_default() += entry.usd;
            if let Some(day) = &entry.day {
                *days.entry(day.clone()).or_default() += entry.usd;
            }
            out.spend_usd += entry.usd;
            if let Some(n) = entry.input_tokens {
                out.input_tokens += n;
                out.input_known = true;
            }
            if let Some(n) = entry.output_tokens {
                out.output_tokens += n;
                out.output_known = true;
            }
            out.sessions.push(entry.clone());
        }
        out.models = groups_by_usd(models);
        out.agents = groups_by_usd(agents);
        out.by_day = days
            .into_iter()
            .map(|(day, usd)| SessionDaySpend { day, usd })
            .collect();
        out.by_day.sort_by(|a, b| a.day.cmp(&b.day));
        out
    }
}

pub(crate) fn session_cost_coverage(sessions: &[AgentSessionRow]) -> SessionCostCoverage {
    let mut models: HashMap<String, f64> = HashMap::new();
    let mut agents: HashMap<String, f64> = HashMap::new();
    let mut days: HashMap<String, f64> = HashMap::new();
    let mut input_tokens = 0i64;
    let mut input_known = false;
    let mut output_tokens = 0i64;
    let mut output_known = false;
    let mut spend_usd = 0.0;
    let mut total_ms = 0i64;
    let mut entries = Vec::with_capacity(sessions.len());
    for session in sessions {
        let usd = session
            .session_cost_usd_est
            .filter(|n| n.is_finite())
            .unwrap_or(0.0);
        let model = session_model_label(&session.model);
        let agent = agent_label(&session.agent);
        let day = session.started_at.and_then(local_iso_day);
        entries.push(SessionCostEntry {
            agent: session.agent.clone(),
            session_id: session.session_id.clone(),
            model: model.clone(),
            usd,
            day: day.clone(),
            input_tokens: session.session_input_tokens.map(|n| n.max(0)),
            output_tokens: session.session_output_tokens.map(|n| n.max(0)),
            started_at: session.started_at,
        });
        *models.entry(model).or_default() += usd;
        *agents.entry(agent).or_default() += usd;
        spend_usd += usd;
        if let Some(day) = day {
            *days.entry(day).or_default() += usd;
        }
        if let Some(n) = session.session_input_tokens {
            input_tokens += n.max(0);
            input_known = true;
        }
        if let Some(n) = session.session_output_tokens {
            output_tokens += n.max(0);
            output_known = true;
        }
        if let (Some(start), Some(end)) = (session.started_at, session.ended_at) {
            if end >= start {
                total_ms = total_ms.saturating_add(end - start);
            }
        }
    }
    let mut by_day: Vec<SessionDaySpend> = days
        .into_iter()
        .map(|(day, usd)| SessionDaySpend { day, usd })
        .collect();
    by_day.sort_by(|a, b| a.day.cmp(&b.day));
    SessionCostCoverage {
        models: groups_by_usd(models),
        agents: groups_by_usd(agents),
        input_tokens,
        input_known,
        output_tokens,
        output_known,
        spend_usd,
        by_day,
        minutes: minutes_from_span_ms(total_ms),
        sessions: entries,
    }
}

fn minutes_from_span_ms(total_ms: i64) -> u64 {
    if total_ms <= 0 {
        0
    } else {
        (total_ms as u64).saturating_add(59_999) / 60_000
    }
}

fn agent_label(agent: &str) -> String {
    let trimmed = agent.trim();
    if trimmed.is_empty() {
        "unknown".to_string()
    } else {
        trimmed.to_string()
    }
}

fn groups_by_usd(map: HashMap<String, f64>) -> Vec<SessionGroupSpend> {
    let mut rows: Vec<SessionGroupSpend> = map
        .into_iter()
        .map(|(label, usd)| SessionGroupSpend { label, usd })
        .collect();
    rows.sort_by(|a, b| {
        b.usd
            .partial_cmp(&a.usd)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.label.cmp(&b.label))
    });
    rows
}

fn local_iso_day(ms: i64) -> Option<String> {
    if ms <= 0 {
        return None;
    }
    let utc = chrono::DateTime::from_timestamp_millis(ms)?;
    let day = utc.with_timezone(&chrono::Local).date_naive();
    Some(format!(
        "{:04}-{:02}-{:02}",
        day.year(),
        day.month(),
        day.day()
    ))
}

/// Savings and session spend grouped by agent model (from imported transcripts).
#[derive(Debug, Clone, Serialize)]
pub struct ModelSavingsRow {
    pub model: String,
    pub sessions: i64,
    pub session_input_tokens: i64,
    pub tokens_saved_est: i64,
    pub ax_calls: i64,
    pub read_calls: i64,
    pub grep_calls: i64,
    pub session_cost_usd_est: f64,
    pub cost_saved_usd_est: f64,
    /// Input $/MTok used for this model's cost estimates.
    pub input_per_mtok: f64,
    /// Pricing source: user | openrouter | artificial_analysis | default.
    pub pricing_source: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemSavingsRow {
    pub origin: String,
    pub calls: i64,
    pub tokens_saved_est: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecentCallRow {
    pub id: i64,
    pub tool: String,
    pub project: Option<String>,
    pub tokens_saved_est: i64,
    pub counterfactual_tokens_est: i64,
    pub response_tokens_est: i64,
    pub counterfactual_files: i64,
    pub ok: bool,
    pub savings_eligible: bool,
    pub duration_ms: Option<i64>,
    pub created_at: i64,
    /// True when a response or counterfactual preview is stored for chip view.
    pub has_preview: bool,
    /// Sending replica node. Empty for calls recorded on this installation.
    pub replica_origin: String,
}

/// Per-call token-chip payload for the Savings detail blade.
#[derive(Debug, Clone, Serialize)]
pub struct CallTokenDetail {
    pub id: i64,
    pub tool: String,
    pub project: Option<String>,
    pub tokens_saved_est: i64,
    pub counterfactual_tokens_est: i64,
    pub response_tokens_est: i64,
    pub counterfactual_files: i64,
    pub ok: bool,
    pub savings_eligible: bool,
    pub duration_ms: Option<i64>,
    pub created_at: i64,
    pub replica_origin: String,
    pub response_preview: Option<String>,
    pub counterfactual_preview: Option<String>,
    /// What the caller sent (arguments or command line), secrets masked.
    pub request_preview: Option<String>,
    /// An ax part made this call itself; it counts in no total.
    pub internal: bool,
    pub response_tokens: TokenizeResult,
    pub counterfactual_tokens: TokenizeResult,
}

/// Estimation constants in effect (defaults or `AX_SAVINGS_*` env overrides).
#[derive(Debug, Clone, Serialize)]
pub struct SavingsAssumptions {
    /// True when the o200k BPE tokenizer is active — response tokens and
    /// counterfactuals for readable files are then measured, not estimated.
    pub exact_tokenizer: bool,
    /// Fallback: characters per token when the tokenizer is unavailable (`AX_SAVINGS_CHARS_PER_TOKEN`).
    pub chars_per_token: usize,
    /// Fallback: tokens per source line for unreadable files (`AX_SAVINGS_TOKENS_PER_LINE`).
    pub tokens_per_line: i64,
    /// Fallback: tokens per file when no line count is known (`AX_SAVINGS_AVG_FILE_TOKENS`).
    pub avg_file_tokens: i64,
    /// Counterfactual baseline: `full` (whole file), `range` (symbol span), or `max`.
    pub counterfactual_mode: String,
}

pub fn current_assumptions() -> SavingsAssumptions {
    SavingsAssumptions {
        exact_tokenizer: tokenizer_available(),
        chars_per_token: chars_per_token(),
        tokens_per_line: tokens_per_line(),
        avg_file_tokens: avg_file_tokens(),
        counterfactual_mode: counterfactual_mode_label().to_string(),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentSessionRow {
    pub agent: String,
    pub session_id: String,
    pub read_calls: i64,
    pub grep_calls: i64,
    pub ax_calls: i64,
    pub session_input_tokens: Option<i64>,
    pub session_output_tokens: Option<i64>,
    /// Model id captured from the session transcript, when available.
    pub model: Option<String>,
    /// USD cost of the session's input tokens at the model's price.
    pub session_cost_usd_est: Option<f64>,
    /// MCP calls logged during this session's time window.
    pub mcp_calls_in_window: i64,
    /// Tokens saved by graph calls during this session's time window.
    pub tokens_saved_in_window: i64,
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SavingsSummary {
    pub period: UsagePeriod,
    pub from: String,
    pub to: String,
    pub from_ms: i64,
    pub to_ms: i64,
    /// All logged calls in the period (MCP and CLI, graph + policy, incl. failed calls).
    pub mcp_calls: i64,
    /// Graph-tool calls only — the subset that can produce savings.
    pub graph_calls: i64,
    /// Calls that returned an error (never counted as savings).
    pub failed_calls: i64,
    /// Sum of per-call savings, each clamped at 0 (a call never costs "negative" savings).
    pub tokens_saved_est: i64,
    /// Unclamped net difference: counterfactual − graph response. Can be lower than
    /// `tokens_saved_est` when individual responses exceeded their counterfactual.
    pub net_tokens_saved_est: i64,
    pub counterfactual_files: i64,
    /// Estimated tokens if agents had read full files (graph tools only).
    pub counterfactual_tokens_est: i64,
    /// Actual graph MCP response tokens (graph tools only).
    pub graph_response_tokens_est: i64,
    /// All MCP tool response tokens (includes policy tools).
    pub response_tokens_est: i64,
    /// Files whose counterfactual tokens were measured exactly (BPE over file contents).
    pub counterfactual_exact_files: i64,
    /// USD saved: `tokens_saved_est` priced at the reference model's input rate.
    pub cost_saved_usd_est: f64,
    /// USD spent on graph responses at the reference model's input rate.
    pub graph_response_cost_usd_est: f64,
    /// USD the counterfactual full-file reads would have cost.
    pub counterfactual_cost_usd_est: f64,
    /// Non-graph MCP calls (policy, status, …) that succeeded.
    pub policy_calls: i64,
    /// Successful calls ÷ all calls (0–100).
    pub success_rate_pct: i64,
    /// Mean response latency when duration was recorded.
    pub avg_duration_ms: i64,
    /// Distinct projects with at least one MCP call.
    pub projects_active: i64,
    /// Tokens lost to per-call clamping vs aggregate net (`tokens_saved_est − net`).
    pub clamp_tokens_absorbed: i64,
    /// Graph calls where per-call savings were > 0.
    pub graph_calls_with_savings: i64,
    /// CLI commands recorded in the period (graph and policy twins).
    pub cli_calls: i64,
    /// Tokens saved by CLI graph commands. Already included in `tokens_saved_est`.
    pub cli_tokens_saved_est: i64,
    /// Pricing in effect (reference model, rates, config source).
    pub pricing: PricingInfo,
    /// Estimation constants in effect when this summary was computed.
    pub assumptions: SavingsAssumptions,
    pub by_tool: Vec<ToolSavingsRow>,
    pub by_project: Vec<ProjectSavingsRow>,
    pub by_model: Vec<ModelSavingsRow>,
    pub by_weekday: Vec<WeekdaySavingsRow>,
    pub by_hour: Vec<HourSavingsRow>,
    pub timeline: Vec<TimelineBucket>,
    pub daily: Vec<DailySavings>,
    pub by_system: Vec<SystemSavingsRow>,
    pub recent_calls: Vec<RecentCallRow>,
    pub agent_sessions: Vec<AgentSessionRow>,
    /// Model, agent, token, and spend totals for every session in the period.
    /// `agent_sessions` is only the latest 50 rows for the table.
    pub session_cost: SessionCostCoverage,
    pub db_path: String,
}

fn session_model_label(model: &Option<String>) -> String {
    model
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .unwrap_or("unknown")
        .to_string()
}

type SessionTuple = (
    String,
    String,
    i64,
    i64,
    i64,
    Option<i64>,
    Option<i64>,
    Option<String>,
    Option<i64>,
    Option<i64>,
    i64,
    i64,
);

fn session_tuple_to_row(
    (
        agent,
        session_id,
        read_calls,
        grep_calls,
        ax_calls,
        session_input_tokens,
        session_output_tokens,
        model,
        started_at,
        ended_at,
        mcp_calls_in_window,
        tokens_saved_in_window,
    ): SessionTuple,
) -> AgentSessionRow {
    let session_cost_usd_est = session_input_tokens.map(|tokens| {
        let pricing = model
            .as_deref()
            .map(price_for_model)
            .unwrap_or_else(reference_pricing);
        input_cost_usd(tokens, pricing)
    });
    AgentSessionRow {
        agent,
        session_id,
        read_calls,
        grep_calls,
        ax_calls,
        session_input_tokens,
        session_output_tokens,
        model,
        session_cost_usd_est,
        mcp_calls_in_window,
        tokens_saved_in_window,
        started_at,
        ended_at,
    }
}

fn aggregate_sessions_by_model(sessions: &[AgentSessionRow]) -> Vec<ModelSavingsRow> {
    let mut by_model: HashMap<String, ModelSavingsRow> = HashMap::new();
    for s in sessions {
        let model = session_model_label(&s.model);
        let (pricing, pricing_source) = s
            .model
            .as_deref()
            .map(price_for_model_with_source)
            .unwrap_or_else(reference_pricing_with_source);
        let session_cost = s.session_cost_usd_est.unwrap_or(0.0);
        let cost_saved = input_cost_usd(s.tokens_saved_in_window, pricing);
        let row = by_model
            .entry(model.clone())
            .or_insert_with(|| ModelSavingsRow {
                model,
                sessions: 0,
                session_input_tokens: 0,
                tokens_saved_est: 0,
                ax_calls: 0,
                read_calls: 0,
                grep_calls: 0,
                session_cost_usd_est: 0.0,
                cost_saved_usd_est: 0.0,
                input_per_mtok: pricing.input_per_mtok,
                pricing_source: pricing_source.clone(),
            });
        row.sessions += 1;
        row.session_input_tokens += s.session_input_tokens.unwrap_or(0);
        row.tokens_saved_est += s.tokens_saved_in_window;
        row.ax_calls += s.ax_calls;
        row.read_calls += s.read_calls;
        row.grep_calls += s.grep_calls;
        row.session_cost_usd_est += session_cost;
        row.cost_saved_usd_est += cost_saved;
    }
    let mut rows: Vec<ModelSavingsRow> = by_model.into_values().collect();
    rows.sort_by(|a, b| {
        b.tokens_saved_est
            .cmp(&a.tokens_saved_est)
            .then_with(|| b.session_input_tokens.cmp(&a.session_input_tokens))
            .then_with(|| a.model.cmp(&b.model))
    });
    rows
}

#[derive(Debug, sqlx::FromRow)]
struct SavingsTotals {
    mcp_calls: i64,
    graph_calls: i64,
    failed_calls: i64,
    tokens_saved_est: i64,
    counterfactual_files: i64,
    counterfactual_tokens_est: i64,
    graph_response_tokens_est: i64,
    response_tokens_est: i64,
    counterfactual_exact_files: i64,
    projects_active: i64,
    avg_duration_raw: f64,
    graph_calls_with_savings: i64,
    cli_calls: i64,
    cli_tokens_saved_est: i64,
}

pub async fn query_savings_summary(q: &SavingsQuery) -> Result<SavingsSummary, String> {
    let range = resolve_period(q.period, q.from.as_deref(), q.to.as_deref())?;
    let pool = open_pool().await.map_err(|e| e.to_string())?;
    let _ = refresh_price_cache_from_db().await;

    let totals = sqlx::query_as::<_, SavingsTotals>(
        "SELECT COUNT(*) AS mcp_calls,
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN 1 ELSE 0 END), 0) AS graph_calls,
                COALESCE(SUM(CASE WHEN ok = 0 THEN 1 ELSE 0 END), 0) AS failed_calls,
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN tokens_saved_est ELSE 0 END), 0) AS tokens_saved_est,
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN counterfactual_files ELSE 0 END), 0) AS counterfactual_files,
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN counterfactual_tokens_est ELSE 0 END), 0) AS counterfactual_tokens_est,
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN response_tokens_est ELSE 0 END), 0) AS graph_response_tokens_est,
                COALESCE(SUM(CASE WHEN internal = 0 THEN response_tokens_est ELSE 0 END), 0) AS response_tokens_est,
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN counterfactual_exact_files ELSE 0 END), 0) AS counterfactual_exact_files,
                COUNT(DISTINCT CASE WHEN project IS NOT NULL AND project != '' THEN project END) AS projects_active,
                COALESCE(AVG(CASE WHEN duration_ms IS NOT NULL THEN duration_ms END), 0.0) AS avg_duration_raw,
                COALESCE(SUM(CASE WHEN savings_eligible = 1 AND tokens_saved_est > 0 THEN 1 ELSE 0 END), 0) AS graph_calls_with_savings,
                COALESCE(SUM(CASE WHEN COALESCE(transport, 'mcp') = 'cli' THEN 1 ELSE 0 END), 0) AS cli_calls,
                COALESCE(SUM(CASE WHEN COALESCE(transport, 'mcp') = 'cli' AND savings_eligible = 1 THEN tokens_saved_est ELSE 0 END), 0) AS cli_tokens_saved_est
         FROM mcp_call_log WHERE created_at >= ? AND created_at <= ?",
    )
    .bind(range.from_ms)
    .bind(range.to_ms)
    .fetch_one(&pool)
    .await
    .map_err(|e| e.to_string())?;

    type ToolTuple = (String, i64, i64, i64, i64, i64, i64, i64, f64);
    let by_tool: Vec<ToolSavingsRow> = sqlx::query_as::<_, ToolTuple>(
        "SELECT tool, COUNT(*) as calls,
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN ok = 0 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN tokens_saved_est ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN counterfactual_files ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN counterfactual_tokens_est ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN response_tokens_est ELSE 0 END), 0),
                COALESCE(AVG(CASE WHEN duration_ms IS NOT NULL THEN duration_ms END), 0.0)
         FROM mcp_call_log WHERE created_at >= ? AND created_at <= ?
         GROUP BY tool ORDER BY 5 DESC, 2 DESC",
    )
    .bind(range.from_ms)
    .bind(range.to_ms)
    .fetch_all(&pool)
    .await
    .map_err(|e| e.to_string())?
    .into_iter()
    .map(
        |(
            tool,
            calls,
            graph_calls,
            failed_calls,
            saved,
            files,
            cf_tokens,
            resp_tokens,
            avg_duration,
        )| ToolSavingsRow {
            tool,
            calls,
            graph_calls,
            failed_calls,
            tokens_saved_est: saved,
            counterfactual_files: files,
            counterfactual_tokens_est: cf_tokens,
            graph_response_tokens_est: resp_tokens,
            avg_duration_ms: avg_duration.round() as i64,
        },
    )
    .collect();

    type DailyTuple = (String, i64, i64, i64, i64, i64, i64, i64);
    let daily_raw: Vec<DailyTuple> = sqlx::query_as(
        "SELECT date(created_at / 1000, 'unixepoch', 'localtime') as d,
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN tokens_saved_est ELSE 0 END), 0),
                COUNT(*),
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN ok = 0 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN counterfactual_files ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN counterfactual_tokens_est ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN response_tokens_est ELSE 0 END), 0)
         FROM mcp_call_log WHERE created_at >= ? AND created_at <= ?
         GROUP BY d ORDER BY d",
    )
    .bind(range.from_ms)
    .bind(range.to_ms)
    .fetch_all(&pool)
    .await
    .map_err(|e| e.to_string())?;

    // One catalog read for the whole period instead of one per day.
    let dates: Vec<String> = daily_raw.iter().map(|row| row.0.clone()).collect();
    let day_prices = crate::pricing::reference_prices_as_of(&pool, &dates).await;
    let mut daily: Vec<DailySavings> = Vec::with_capacity(daily_raw.len());
    for (
        (
            date,
            tokens_saved_est,
            calls,
            graph_calls,
            failed_calls,
            counterfactual_files,
            counterfactual_tokens_est,
            graph_response_tokens_est,
        ),
        (pricing, _),
    ) in daily_raw.into_iter().zip(day_prices)
    {
        daily.push(DailySavings {
            date,
            tokens_saved_est,
            calls,
            graph_calls,
            failed_calls,
            counterfactual_files,
            counterfactual_tokens_est,
            graph_response_tokens_est,
            cost_saved_usd_est: input_cost_usd(tokens_saved_est, pricing),
        });
    }

    type ProjectTuple = (String, i64, i64, i64, i64);
    let by_project: Vec<ProjectSavingsRow> = sqlx::query_as::<_, ProjectTuple>(
        "SELECT COALESCE(NULLIF(project, ''), '(no project)') as p,
                COUNT(*),
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN tokens_saved_est ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN counterfactual_files ELSE 0 END), 0)
         FROM mcp_call_log WHERE created_at >= ? AND created_at <= ?
         GROUP BY p ORDER BY 4 DESC, 2 DESC LIMIT 25",
    )
    .bind(range.from_ms)
    .bind(range.to_ms)
    .fetch_all(&pool)
    .await
    .map_err(|e| e.to_string())?
    .into_iter()
    .map(|(project, calls, graph_calls, tokens_saved_est, counterfactual_files)| ProjectSavingsRow {
        project,
        calls,
        graph_calls,
        tokens_saved_est,
        counterfactual_files,
    })
    .collect();

    type RecentTuple = (
        i64,
        String,
        Option<String>,
        Option<i64>,
        Option<i64>,
        i64,
        Option<i64>,
        i64,
        i64,
        Option<i64>,
        i64,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let recent_calls: Vec<RecentCallRow> = sqlx::query_as::<_, RecentTuple>(
        "SELECT id, tool, project, tokens_saved_est, counterfactual_tokens_est, response_tokens_est,
                counterfactual_files, ok, savings_eligible, duration_ms, created_at,
                response_preview, counterfactual_preview, replica_origin
         FROM mcp_call_log WHERE created_at >= ? AND created_at <= ?
         ORDER BY created_at DESC LIMIT 40",
    )
    .bind(range.from_ms)
    .bind(range.to_ms)
    .fetch_all(&pool)
    .await
    .map_err(|e| e.to_string())?
    .into_iter()
    .map(
        |(
            id,
            tool,
            project,
            tokens_saved_est,
            counterfactual_tokens_est,
            response_tokens_est,
            counterfactual_files,
            ok,
            savings_eligible,
            duration_ms,
            created_at,
            response_preview,
            counterfactual_preview,
            replica_origin,
        )| {
            let has_preview = response_preview
                .as_ref()
                .is_some_and(|s| !s.is_empty())
                || counterfactual_preview.as_ref().is_some_and(|s| !s.is_empty());
            RecentCallRow {
                id,
                tool,
                project,
                tokens_saved_est: tokens_saved_est.unwrap_or(0),
                counterfactual_tokens_est: counterfactual_tokens_est.unwrap_or(0),
                response_tokens_est,
                counterfactual_files: counterfactual_files.unwrap_or(0),
                ok: ok != 0,
                savings_eligible: savings_eligible != 0,
                duration_ms,
                created_at,
                has_preview,
                replica_origin: replica_origin.unwrap_or_default(),
            }
        },
    )
    .collect();

    const WEEKDAY_LABELS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    type WeekdayTuple = (i64, i64, i64, i64);
    let weekday_raw: Vec<WeekdayTuple> = sqlx::query_as(
        "SELECT CAST(strftime('%w', created_at / 1000, 'unixepoch', 'localtime') AS INTEGER) as wd,
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN tokens_saved_est ELSE 0 END), 0),
                COUNT(*),
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN 1 ELSE 0 END), 0)
         FROM mcp_call_log WHERE created_at >= ? AND created_at <= ?
         GROUP BY wd ORDER BY wd",
    )
    .bind(range.from_ms)
    .bind(range.to_ms)
    .fetch_all(&pool)
    .await
    .map_err(|e| e.to_string())?;

    let by_weekday: Vec<WeekdaySavingsRow> = weekday_raw
        .into_iter()
        .map(
            |(weekday, tokens_saved_est, calls, graph_calls)| WeekdaySavingsRow {
                label: WEEKDAY_LABELS
                    .get(weekday as usize)
                    .copied()
                    .unwrap_or("?")
                    .to_string(),
                weekday,
                tokens_saved_est,
                calls,
                graph_calls,
            },
        )
        .collect();

    type HourTuple = (i64, i64, i64, i64);
    let hour_raw: Vec<HourTuple> = sqlx::query_as(
        "SELECT CAST(strftime('%H', created_at / 1000, 'unixepoch', 'localtime') AS INTEGER) as hr,
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN tokens_saved_est ELSE 0 END), 0),
                COUNT(*),
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN 1 ELSE 0 END), 0)
         FROM mcp_call_log WHERE created_at >= ? AND created_at <= ?
         GROUP BY hr ORDER BY hr",
    )
    .bind(range.from_ms)
    .bind(range.to_ms)
    .fetch_all(&pool)
    .await
    .map_err(|e| e.to_string())?;

    let mut hour_map: std::collections::HashMap<i64, (i64, i64, i64)> =
        std::collections::HashMap::new();
    for (hour, tokens_saved_est, calls, graph_calls) in hour_raw {
        hour_map.insert(hour, (tokens_saved_est, calls, graph_calls));
    }
    let by_hour: Vec<HourSavingsRow> = (0..24)
        .map(|hour| {
            let (tokens_saved_est, calls, graph_calls) =
                hour_map.get(&hour).copied().unwrap_or((0, 0, 0));
            HourSavingsRow {
                hour,
                label: format!("{hour:02}"),
                tokens_saved_est,
                calls,
                graph_calls,
            }
        })
        .collect();

    type TimelineTuple = (String, i64, i64, i64);
    let timeline: Vec<TimelineBucket> = sqlx::query_as::<_, TimelineTuple>(
        "SELECT strftime('%Y-%m-%d %H:00', created_at / 1000, 'unixepoch', 'localtime') as bucket,
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN tokens_saved_est ELSE 0 END), 0),
                COUNT(*),
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN 1 ELSE 0 END), 0)
         FROM mcp_call_log WHERE created_at >= ? AND created_at <= ?
         GROUP BY bucket ORDER BY bucket",
    )
    .bind(range.from_ms)
    .bind(range.to_ms)
    .fetch_all(&pool)
    .await
    .map_err(|e| e.to_string())?
    .into_iter()
    .map(
        |(bucket, tokens_saved_est, calls, graph_calls)| TimelineBucket {
            bucket,
            tokens_saved_est,
            calls,
            graph_calls,
        },
    )
    .collect();

    type SessionTuple = (
        String,
        String,
        i64,
        i64,
        i64,
        Option<i64>,
        Option<i64>,
        Option<String>,
        Option<i64>,
        Option<i64>,
        i64,
        i64,
    );
    // Every MCP call belongs to at most one session: among the sessions whose
    // window contains it, the one in the call's project, then the one started
    // last. Overlapping sessions never count the same call twice. Only
    // sessions that overlap the calls in range can own one, so `windows`
    // leaves out the rest of the imported history.
    const SESSIONS_SQL: &str = "WITH in_range AS (
           SELECT * FROM agent_session_log s
           WHERE COALESCE(s.started_at, s.source_mtime) >= ?1
             AND COALESCE(s.started_at, s.source_mtime) <= ?2
         ),
         windows AS MATERIALIZED (
           SELECT s.id, s.started_at, s.ended_at,
                  (SELECT e.project FROM agent_usage_event e
                    WHERE e.agent = s.agent AND e.session_id = s.session_id
                      AND e.project IS NOT NULL
                    LIMIT 1) AS project
           FROM agent_session_log s
           WHERE s.started_at IS NOT NULL AND s.ended_at IS NOT NULL
             AND s.ended_at >= (SELECT MIN(started_at) FROM in_range)
             AND s.started_at <= (SELECT MAX(ended_at) FROM in_range)
         ),
         owned AS MATERIALIZED (
           SELECT m.savings_eligible, m.tokens_saved_est,
                  (SELECT c.id FROM (
                     SELECT w.id, w.started_at,
                            COALESCE(w.project = m.project, 0) AS same_project
                     FROM windows w
                     WHERE m.created_at BETWEEN w.started_at AND w.ended_at) c
                    ORDER BY c.same_project DESC, c.started_at DESC, c.id DESC
                    LIMIT 1) AS owner
           FROM mcp_call_log m
           WHERE m.created_at >= (SELECT MIN(started_at) FROM in_range)
             AND m.created_at <= (SELECT MAX(ended_at) FROM in_range)
         )
         SELECT s.agent, s.session_id, s.read_calls, s.grep_calls, s.ax_calls,
                s.session_input_tokens, s.session_output_tokens, s.model,
                s.started_at, s.ended_at,
                (SELECT COUNT(*) FROM owned o WHERE o.owner = s.id),
                (SELECT COALESCE(SUM(o.tokens_saved_est), 0) FROM owned o
                  WHERE o.owner = s.id AND o.savings_eligible = 1)
         FROM in_range s
         ORDER BY COALESCE(s.started_at, s.source_mtime) DESC";

    let session_rows: Vec<AgentSessionRow> = sqlx::query_as::<_, SessionTuple>(SESSIONS_SQL)
        .bind(range.from_ms)
        .bind(range.to_ms)
        .fetch_all(&pool)
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(session_tuple_to_row)
        .collect();

    let session_cost = session_cost_coverage(&session_rows);
    let by_model = aggregate_sessions_by_model(&session_rows);
    let agent_sessions: Vec<AgentSessionRow> = session_rows.into_iter().take(50).collect();

    let SavingsTotals {
        mcp_calls,
        graph_calls,
        failed_calls,
        tokens_saved_est,
        counterfactual_files,
        counterfactual_tokens_est,
        graph_response_tokens_est,
        response_tokens_est,
        counterfactual_exact_files,
        projects_active,
        avg_duration_raw,
        graph_calls_with_savings,
        cli_calls,
        cli_tokens_saved_est,
    } = totals;

    let net_tokens_saved_est = counterfactual_tokens_est - graph_response_tokens_est;
    let clamp_tokens_absorbed = tokens_saved_est - net_tokens_saved_est;
    let policy_calls = (mcp_calls - graph_calls).max(0);
    let success_rate_pct = if mcp_calls > 0 {
        ((mcp_calls - failed_calls) * 100 / mcp_calls).max(0)
    } else {
        0
    };

    let by_system: Vec<SystemSavingsRow> = sqlx::query_as::<_, (String, i64, i64)>(
        "SELECT COALESCE(replica_origin, ''),
                COUNT(*),
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN tokens_saved_est ELSE 0 END), 0)
         FROM mcp_call_log WHERE created_at >= ? AND created_at <= ?
         GROUP BY 1 ORDER BY 2 DESC",
    )
    .bind(range.from_ms)
    .bind(range.to_ms)
    .fetch_all(&pool)
    .await
    .map_err(|e| e.to_string())?
    .into_iter()
    .map(|(origin, calls, tokens_saved_est)| SystemSavingsRow {
        origin,
        calls,
        tokens_saved_est,
    })
    .collect();

    let reference = reference_pricing();
    Ok(SavingsSummary {
        period: range.period,
        from: range.from_date,
        to: range.to_date,
        from_ms: range.from_ms,
        to_ms: range.to_ms,
        mcp_calls,
        graph_calls,
        failed_calls,
        tokens_saved_est,
        net_tokens_saved_est,
        counterfactual_files,
        counterfactual_tokens_est,
        graph_response_tokens_est,
        response_tokens_est,
        counterfactual_exact_files,
        cost_saved_usd_est: input_cost_usd(tokens_saved_est, reference),
        graph_response_cost_usd_est: input_cost_usd(graph_response_tokens_est, reference),
        counterfactual_cost_usd_est: input_cost_usd(counterfactual_tokens_est, reference),
        policy_calls,
        success_rate_pct,
        avg_duration_ms: avg_duration_raw.round() as i64,
        projects_active,
        clamp_tokens_absorbed,
        graph_calls_with_savings,
        cli_calls,
        cli_tokens_saved_est,
        pricing: pricing_info(),
        assumptions: current_assumptions(),
        by_tool,
        by_project,
        by_model,
        by_weekday,
        by_hour,
        timeline,
        daily,
        by_system,
        recent_calls,
        agent_sessions,
        session_cost,
        db_path: usage_db_path().display().to_string(),
    })
}

/// Load one MCP call with tokenized preview chips for the Savings UI.
pub async fn query_call_token_detail(id: i64) -> Result<CallTokenDetail, String> {
    let pool = open_pool().await.map_err(|e| e.to_string())?;
    type DetailTuple = (
        i64,
        String,
        Option<String>,
        Option<i64>,
        Option<i64>,
        i64,
        Option<i64>,
        i64,
        i64,
        Option<i64>,
        i64,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        i64,
    );
    let row = sqlx::query_as::<_, DetailTuple>(
        "SELECT id, tool, project, tokens_saved_est, counterfactual_tokens_est, response_tokens_est,
                counterfactual_files, ok, savings_eligible, duration_ms, created_at,
                response_preview, counterfactual_preview, replica_origin, request_preview, internal
         FROM mcp_call_log WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(&pool)
    .await
    .map_err(|e| e.to_string())?
    .ok_or_else(|| format!("call {id} not found"))?;

    let (
        id,
        tool,
        project,
        tokens_saved_est,
        counterfactual_tokens_est,
        response_tokens_est,
        counterfactual_files,
        ok,
        savings_eligible,
        duration_ms,
        created_at,
        response_preview,
        counterfactual_preview,
        replica_origin,
        request_preview,
        internal,
    ) = row;

    let response_tokens = tokenize_text(response_preview.as_deref().unwrap_or(""));
    let counterfactual_tokens = tokenize_text(counterfactual_preview.as_deref().unwrap_or(""));

    Ok(CallTokenDetail {
        id,
        tool,
        project,
        tokens_saved_est: tokens_saved_est.unwrap_or(0),
        counterfactual_tokens_est: counterfactual_tokens_est.unwrap_or(0),
        response_tokens_est,
        counterfactual_files: counterfactual_files.unwrap_or(0),
        ok: ok != 0,
        savings_eligible: savings_eligible != 0,
        duration_ms,
        created_at,
        replica_origin: replica_origin.unwrap_or_default(),
        response_preview,
        counterfactual_preview,
        request_preview,
        internal: internal != 0,
        response_tokens,
        counterfactual_tokens,
    })
}

fn cursor_hook_session_id(input: &Value) -> Option<String> {
    for key in ["session_id", "conversation_id"] {
        if let Some(id) = input.get(key).and_then(|v| v.as_str()) {
            let id = id.trim();
            if !id.is_empty() {
                return Some(id.to_string());
            }
        }
    }
    None
}

/// Extract Cursor `session_id` from a sessionStart hook payload (model optional).
pub fn parse_cursor_hook_session_id(input: &Value) -> Option<String> {
    let event = input
        .get("hook_event_name")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if event != "sessionStart" && event != "beforeSubmitPrompt" {
        return None;
    }
    cursor_hook_session_id(input)
}

fn cursor_hook_model_params(input: &Value) -> Vec<(String, String)> {
    input
        .get("model_params")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let id = item.get("id").and_then(|v| v.as_str())?.to_string();
                    let value = item
                        .get("value")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    Some((id, value))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Parse a Cursor hook stdin payload into `(session_id, model)` for sessionStart.
pub fn parse_cursor_hook_model(input: &Value) -> Option<(String, String)> {
    let event = input
        .get("hook_event_name")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if event != "sessionStart" {
        return None;
    }
    let session_id = cursor_hook_session_id(input)?;
    let model_id = input
        .get("model_id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| input.get("model").and_then(|v| v.as_str()))
        .unwrap_or("")
        .trim()
        .to_string();
    if model_id.is_empty() {
        return None;
    }
    let model = normalize_cursor_model(&model_id, &cursor_hook_model_params(input));
    if model.is_empty() {
        return None;
    }
    Some((session_id, model))
}

/// Persist a model tag from a Cursor sessionStart hook without touching tool-call counts.
pub async fn record_session_model_tag(
    agent: &str,
    session_id: &str,
    model: &str,
) -> Result<(), String> {
    let model = model.trim();
    let session_id = session_id.trim();
    if model.is_empty() || session_id.is_empty() {
        return Err("session_id and model are required".into());
    }
    let pool = open_pool().await.map_err(|e| e.to_string())?;
    sqlx::query(
        "INSERT INTO agent_session_log
         (agent, session_id, read_calls, grep_calls, ax_calls, source_mtime, model)
         VALUES (?, ?, 0, 0, 0, 0, ?)
         ON CONFLICT(agent, session_id) DO UPDATE SET model = excluded.model",
    )
    .bind(agent)
    .bind(session_id)
    .bind(model)
    .execute(&pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportResult {
    pub claude_sessions: usize,
    pub cursor_sessions: usize,
    /// Sessions of the GitHub Copilot CLI read from `~/.copilot/session-state`.
    pub copilot_sessions: usize,
    pub cursor_state_enriched: usize,
    pub skipped: usize,
    /// Every transcript folder the import looked in, found or not.
    pub sources: Vec<TranscriptSource>,
}

/// One folder of agent transcripts and what an import found there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptSource {
    /// `claude` or `cursor`.
    pub agent: String,
    /// The folder, or `None` when the home directory is unknown.
    pub dir: Option<String>,
    pub exists: bool,
    /// Transcript files found in the folder.
    pub transcripts: usize,
    /// Of those, how many were new or changed and are now stored.
    pub imported: usize,
}

#[derive(Default)]
struct SessionAccum {
    read_calls: i64,
    grep_calls: i64,
    ax_calls: i64,
    session_input_tokens: i64,
    session_output_tokens: i64,
    cache_read_tokens: i64,
    cache_write_tokens: i64,
    saw_usage: bool,
    events: Vec<crate::cost::CostUsage>,
    model: Option<String>,
    started_at: Option<i64>,
    ended_at: Option<i64>,
    /// Usage already counted per API response (message id or request id), with
    /// the index of its event. Transcripts repeat one response's usage on every
    /// content-block line.
    seen_responses: HashMap<String, (ResponseUsage, Option<usize>)>,
}

#[derive(Debug, Default, Clone, Copy)]
struct ResponseUsage {
    input: Option<i64>,
    output: Option<i64>,
    cache_read: Option<i64>,
    cache_write: Option<i64>,
}

impl ResponseUsage {
    fn max(self, other: Self) -> Self {
        fn m(a: Option<i64>, b: Option<i64>) -> Option<i64> {
            match (a, b) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            }
        }
        Self {
            input: m(self.input, other.input),
            output: m(self.output, other.output),
            cache_read: m(self.cache_read, other.cache_read),
            cache_write: m(self.cache_write, other.cache_write),
        }
    }
}

/// The id of the API response a transcript line belongs to: the message id,
/// else the line's request id.
fn response_key(msg: &Value, line: &Value) -> Option<String> {
    msg.get("id")
        .or_else(|| line.get("requestId"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn parse_iso_ms(s: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|dt| dt.timestamp_millis())
}

/// The file's modification time in ms, or `None` when it cannot be read.
fn file_mtime_ms(path: &Path) -> Option<i64> {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
}

#[cfg(test)]
async fn upsert_agent_session(
    agent: &str,
    session_id: &str,
    acc: &SessionAccum,
    source_mtime: i64,
) -> Result<bool, String> {
    let pool = open_pool().await.map_err(|e| e.to_string())?;
    let mut conn = pool.acquire().await.map_err(|e| e.to_string())?;
    upsert_agent_session_in(&mut conn, agent, session_id, acc, Some(source_mtime)).await
}

/// Write one session row. A row is replaced when the transcript is at least as
/// new as the stored one, so a re-import after a failed write redoes it. An
/// unknown mtime (`None`) always writes and keeps the stored mtime.
async fn upsert_agent_session_in(
    conn: &mut sqlx::SqliteConnection,
    agent: &str,
    session_id: &str,
    acc: &SessionAccum,
    source_mtime: Option<i64>,
) -> Result<bool, String> {
    let input = if acc.session_input_tokens > 0 {
        Some(acc.session_input_tokens)
    } else {
        None
    };
    let output = if acc.session_output_tokens > 0 {
        Some(acc.session_output_tokens)
    } else {
        None
    };
    let result = sqlx::query(
        "INSERT INTO agent_session_log
         (agent, session_id, read_calls, grep_calls, ax_calls, session_input_tokens,
          session_output_tokens, cache_read_tokens, cache_write_tokens, model, source_mtime, started_at, ended_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(agent, session_id) DO UPDATE SET
           read_calls = excluded.read_calls,
           grep_calls = excluded.grep_calls,
           ax_calls = excluded.ax_calls,
           session_input_tokens = COALESCE(excluded.session_input_tokens, agent_session_log.session_input_tokens),
           session_output_tokens = COALESCE(excluded.session_output_tokens, agent_session_log.session_output_tokens),
           cache_read_tokens = COALESCE(excluded.cache_read_tokens, agent_session_log.cache_read_tokens),
           cache_write_tokens = COALESCE(excluded.cache_write_tokens, agent_session_log.cache_write_tokens),
           model = COALESCE(excluded.model, agent_session_log.model),
           source_mtime = MAX(excluded.source_mtime, COALESCE(agent_session_log.source_mtime, 0)),
           started_at = COALESCE(excluded.started_at, agent_session_log.started_at),
           ended_at = COALESCE(excluded.ended_at, agent_session_log.ended_at)
         WHERE ?14 OR excluded.source_mtime >= COALESCE(agent_session_log.source_mtime, 0)",
    )
    .bind(agent)
    .bind(session_id)
    .bind(acc.read_calls)
    .bind(acc.grep_calls)
    .bind(acc.ax_calls)
    .bind(input)
    .bind(output)
    .bind(if acc.saw_usage { Some(acc.cache_read_tokens) } else { None })
    .bind(if acc.saw_usage { Some(acc.cache_write_tokens) } else { None })
    .bind(&acc.model)
    .bind(source_mtime.unwrap_or(0))
    .bind(acc.started_at)
    .bind(acc.ended_at)
    .bind(source_mtime.is_none())
    .execute(&mut *conn)
    .await
    .map_err(|e| e.to_string())?;
    Ok(result.rows_affected() > 0)
}

fn classify_claude_tool(name: &str, acc: &mut SessionAccum) {
    if name.starts_with("mcp__ax__") || name.starts_with("ax_") {
        acc.ax_calls += 1;
    } else if name == "Read" {
        acc.read_calls += 1;
    } else if name == "Grep" {
        acc.grep_calls += 1;
    }
}

fn classify_cursor_tool(name: &str, input: &Value, acc: &mut SessionAccum) {
    if name == "Read" {
        acc.read_calls += 1;
    } else if name == "Grep" {
        acc.grep_calls += 1;
    } else if name == "CallMcpTool" {
        let server = input.get("server").and_then(|v| v.as_str()).unwrap_or("");
        let tool = input.get("toolName").and_then(|v| v.as_str()).unwrap_or("");
        if server.contains("ax") || tool.starts_with("ax_") {
            acc.ax_calls += 1;
        }
    }
}

/// One Copilot CLI tool call (`tool.execution_start`, `data.toolName` and
/// `data.arguments`), counted as a read, a search or a graph call (F-031):
/// `view`/`read` read a file; `grep`, `glob` and a shell search (`rg`, `grep`,
/// `Select-String`, `findstr`) search; an ax MCP tool (`ax_*`, `ax-ax_*`) or an
/// `ax explore|node|search|…` command line is a graph call.
fn classify_copilot_tool(data: &Value, acc: &mut SessionAccum) {
    let Some(name) = data.get("toolName").and_then(Value::as_str) else {
        return;
    };
    let name = name.trim().to_ascii_lowercase();
    // MCP tools come as `<server>-<tool>` (`ax-ax_explore`) or the bare tool name.
    let tool = name.rsplit(['-', '/']).next().unwrap_or(&name);
    if tool.starts_with("ax_") || name.starts_with("ax-") || name.starts_with("mcp__ax__") {
        acc.ax_calls += 1;
        return;
    }
    match name.as_str() {
        "view" | "read" | "read_file" | "readfile" => acc.read_calls += 1,
        "grep" | "glob" | "search" | "file_search" | "grep_search" => acc.grep_calls += 1,
        "bash" | "shell" | "powershell" | "pwsh" | "run_in_terminal" | "terminal" => {
            let args = data.get("arguments").unwrap_or(&Value::Null);
            let command = ["command", "cmd", "script", "input"]
                .iter()
                .find_map(|k| args.get(*k).and_then(Value::as_str))
                .or_else(|| args.as_str())
                .unwrap_or("");
            match shell_command_kind(command) {
                Some(ShellKind::Graph) => acc.ax_calls += 1,
                Some(ShellKind::Search) => acc.grep_calls += 1,
                Some(ShellKind::Read) => acc.read_calls += 1,
                None => {}
            }
        }
        _ => {}
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShellKind {
    Graph,
    Search,
    Read,
}

/// What a shell command line does, as the savings count it: an ax graph call,
/// a text search or a file read. The first command of a pipe decides; an ax
/// graph command anywhere in the line counts as one.
fn shell_command_kind(command: &str) -> Option<ShellKind> {
    const AX_GRAPH: &[&str] = &[
        "explore", "node", "search", "query", "callers", "callees", "impact", "context", "path",
    ];
    let words: Vec<String> = command
        .split(|c: char| c.is_whitespace() || c == ';' || c == '|' || c == '&' || c == '(')
        .filter(|w| !w.is_empty())
        .map(|w| w.trim_matches(['"', '\'']).to_ascii_lowercase())
        .collect();
    let is_ax = |w: &str| {
        let base = w.rsplit(['/', '\\']).next().unwrap_or(w);
        base == "ax" || base == "ax.exe"
    };
    if words
        .windows(2)
        .any(|p| is_ax(&p[0]) && AX_GRAPH.contains(&p[1].as_str()))
    {
        return Some(ShellKind::Graph);
    }
    let first = words.first()?;
    let first = first.rsplit(['/', '\\']).next().unwrap_or(first);
    match first {
        "rg" | "grep" | "egrep" | "fgrep" | "ag" | "findstr" | "select-string" | "sls"
        | "git-grep" => Some(ShellKind::Search),
        "git" if words.get(1).is_some_and(|w| w == "grep") => Some(ShellKind::Search),
        "find" | "fd" | "get-childitem" | "gci" | "dir" | "ls"
            if words.iter().any(|w| w.contains('*')) =>
        {
            Some(ShellKind::Search)
        }
        "cat" | "type" | "get-content" | "gc" | "head" | "tail" | "less" | "more" | "sed" => {
            Some(ShellKind::Read)
        }
        _ if words.iter().any(|w| w == "select-string" || w == "sls") => Some(ShellKind::Search),
        _ => None,
    }
}

fn add_usage_from_message(
    msg: &Value,
    acc: &mut SessionAccum,
    capture_event: bool,
    response: Option<String>,
) {
    if acc.model.is_none() {
        if let Some(model) = msg.get("model").and_then(|m| m.as_str()) {
            if !model.is_empty() {
                acc.model = Some(model.to_string());
            }
        }
    }
    let Some(usage) = msg.get("usage") else {
        return;
    };
    let current = ResponseUsage {
        input: usage
            .get("input_tokens")
            .or_else(|| usage.get("prompt_tokens"))
            .and_then(json_i64),
        output: usage
            .get("output_tokens")
            .or_else(|| usage.get("completion_tokens"))
            .and_then(json_i64),
        cache_read: usage.get("cache_read_input_tokens").and_then(json_i64),
        cache_write: usage.get("cache_creation_input_tokens").and_then(json_i64),
    };
    acc.saw_usage = true;
    let (previous, event_idx) = match response
        .as_ref()
        .and_then(|key| acc.seen_responses.get(key))
    {
        Some(&(prev, idx)) => (Some(prev), idx),
        None => (None, None),
    };
    // A repeated response counts once, at the largest value seen for each field.
    let counted = previous.map_or(current, |p| p.max(current));
    let base = previous.unwrap_or_default();
    let delta =
        |new: Option<i64>, old: Option<i64>| new.unwrap_or(0).max(0) - old.unwrap_or(0).max(0);
    acc.session_input_tokens += delta(counted.input, base.input);
    acc.session_output_tokens += delta(counted.output, base.output);
    acc.cache_read_tokens += delta(counted.cache_read, base.cache_read);
    acc.cache_write_tokens += delta(counted.cache_write, base.cache_write);

    let event_idx = match event_idx {
        Some(idx) => {
            if let Some(event) = acc.events.get_mut(idx) {
                event.input_tokens = counted.input;
                event.output_tokens = counted.output;
                event.cache_read_tokens = counted.cache_read;
                event.cache_write_tokens = counted.cache_write;
            }
            Some(idx)
        }
        None if capture_event => {
            acc.events.push(crate::cost::CostUsage {
                provider: None,
                model: acc.model.clone(),
                input_tokens: counted.input,
                output_tokens: counted.output,
                cache_read_tokens: counted.cache_read,
                cache_write_tokens: counted.cache_write,
                timestamp_ms: acc.ended_at.or(acc.started_at),
                session_id: None,
                turn_id: Some(acc.events.len().to_string()),
                confidence: crate::cost::CostConfidence::Estimated,
            });
            Some(acc.events.len() - 1)
        }
        None => None,
    };
    if let Some(key) = response {
        acc.seen_responses.insert(key, (counted, event_idx));
    }
}

fn process_claude_line(line: &str, acc: &mut SessionAccum) {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return;
    };
    if let Some(ts) = v
        .get("timestamp")
        .and_then(|t| t.as_str())
        .and_then(parse_iso_ms)
    {
        acc.started_at = Some(acc.started_at.map_or(ts, |s| s.min(ts)));
        acc.ended_at = Some(acc.ended_at.map_or(ts, |e| e.max(ts)));
    }
    let wrapped = v.get("message");
    let msg = wrapped.unwrap_or(&v);
    let response = response_key(msg, &v);
    let on_message =
        msg.get("role").and_then(|r| r.as_str()) == Some("assistant") && msg.get("usage").is_some();
    if msg.get("role").and_then(|r| r.as_str()) == Some("assistant") {
        add_usage_from_message(msg, acc, on_message, response.clone());
    }
    // Usage at the top level of a wrapped line. A flat line was handled above.
    if wrapped.is_some() {
        let top_key = response.map(|k| format!("{k}#line"));
        add_usage_from_message(&v, acc, !on_message && v.get("usage").is_some(), top_key);
    }
    let content = msg.get("content").and_then(|c| c.as_array()).or_else(|| {
        v.get("message")
            .and_then(|m| m.get("content"))
            .and_then(|c| c.as_array())
    });
    if let Some(items) = content {
        for item in items {
            if item.get("type").and_then(|t| t.as_str()) == Some("tool_use") {
                if let Some(name) = item.get("name").and_then(|n| n.as_str()) {
                    classify_claude_tool(name, acc);
                }
            }
        }
    }
}

fn process_cursor_line(line: &str, acc: &mut SessionAccum) {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return;
    };
    if let Some(ts) = v
        .get("timestamp")
        .and_then(|t| t.as_str())
        .and_then(parse_iso_ms)
    {
        acc.started_at = Some(acc.started_at.map_or(ts, |s| s.min(ts)));
        acc.ended_at = Some(acc.ended_at.map_or(ts, |e| e.max(ts)));
    }
    if v.get("role").and_then(|r| r.as_str()) != Some("assistant") {
        return;
    }
    let Some(msg) = v.get("message") else {
        return;
    };
    // Cursor transcripts usually omit usage; capture it (and the model) when present.
    let response = response_key(msg, &v);
    add_usage_from_message(msg, acc, true, response);
    let Some(items) = msg.get("content").and_then(|c| c.as_array()) else {
        return;
    };
    for item in items {
        if item.get("type").and_then(|t| t.as_str()) == Some("tool_use") {
            let name = item.get("name").and_then(|n| n.as_str()).unwrap_or("");
            let input = item.get("input").cloned().unwrap_or(Value::Null);
            classify_cursor_tool(name, &input, acc);
        }
    }
}

/// True when a transcript must be read: it was never imported, its mtime or
/// the stored one is unknown, or the file changed since the last import.
fn transcript_needs_import(stored: Option<i64>, mtime: Option<i64>) -> bool {
    match (stored, mtime) {
        (Some(stored), Some(mtime)) => mtime > stored,
        _ => true,
    }
}

/// The mtime stored at the last import of this session, if any.
///
/// A session that has transcript usage but no per-turn usage events was
/// imported by a version without those events (before v10.0.0). It reports no
/// stored mtime, so its unchanged transcript is read once more and the events
/// are backfilled. The current import writes an event for every usage it
/// counts, so this does not repeat.
///
/// Only output and cache tokens mark such a session. Input tokens alone do
/// not: Cursor `state.vscdb` stores them for sessions whose transcripts have
/// no usage lines, and those sessions never get usage events, so counting
/// them would read the same transcript on every import.
async fn stored_source_mtime(agent: &str, session_id: &str) -> Result<Option<i64>, String> {
    let pool = open_pool().await.map_err(|e| e.to_string())?;
    let stored: Option<(Option<i64>, bool)> = sqlx::query_as(
        "SELECT s.source_mtime,
           COALESCE(s.session_output_tokens, 0)
             + COALESCE(s.cache_read_tokens, 0) + COALESCE(s.cache_write_tokens, 0) > 0
           AND NOT EXISTS (
             SELECT 1 FROM agent_usage_event e
             WHERE e.agent = s.agent AND e.session_id = s.session_id
           )
         FROM agent_session_log s WHERE s.agent = ? AND s.session_id = ?",
    )
    .bind(agent)
    .bind(session_id)
    .fetch_optional(&pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(match stored {
        Some((_, true)) | None => None,
        Some((mtime, false)) => mtime,
    })
}

/// Move the usage events of an unchanged transcript to the project it maps to
/// now. A session imported before its project path was known keeps the folder
/// name until a later import finds the path.
async fn remap_usage_event_project(
    agent: &str,
    session_id: &str,
    project: Option<&str>,
) -> Result<(), String> {
    let pool = open_pool().await.map_err(|e| e.to_string())?;
    sqlx::query(
        "UPDATE agent_usage_event SET project = ?
         WHERE agent = ? AND session_id = ? AND project IS NOT ?",
    )
    .bind(project)
    .bind(agent)
    .bind(session_id)
    .bind(project)
    .execute(&pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Read and parse one JSONL transcript off the async worker.
async fn parse_transcript(
    path: &Path,
    process_line: fn(&str, &mut SessionAccum),
) -> Result<SessionAccum, String> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        use std::io::BufRead;
        let file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
        let mut acc = SessionAccum::default();
        for line in std::io::BufReader::new(file).lines() {
            let line = line.map_err(|e| e.to_string())?;
            if line.trim().is_empty() {
                continue;
            }
            process_line(&line, &mut acc);
        }
        Ok(acc)
    })
    .await
    .map_err(|e| e.to_string())?
}

async fn import_claude_file(path: &Path, roots: &[String]) -> Result<bool, String> {
    let session_id = claude_session_id(path);
    import_transcript("claude", &session_id, path, roots, process_claude_line).await
}

/// The session id of a Claude Code transcript: the file name, and for a
/// subagent's transcript (`{slug}/{session}/subagents/agent-{id}.jsonl`) the
/// parent session and the agent, `{session}/agent-{id}`. A subagent's model
/// calls are its own API calls; they are in no other transcript.
fn claude_session_id(path: &Path) -> String {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("unknown")
        .to_string();
    match claude_subagent_parent(path) {
        Some(parent) => format!("{parent}/{stem}"),
        None => stem,
    }
}

/// The parent session folder name when `path` is a subagent transcript.
fn claude_subagent_parent(path: &Path) -> Option<&str> {
    let dir = path.parent()?;
    if dir.file_name()?.to_str()? != "subagents" {
        return None;
    }
    dir.parent()?.file_name()?.to_str()
}

async fn import_cursor_file(path: &Path, roots: &[String]) -> Result<bool, String> {
    let session_id = path
        .parent()
        .and_then(|p| p.file_name())
        .or_else(|| path.file_stem())
        .and_then(|s| s.to_str())
        .unwrap_or("unknown")
        .to_string();
    import_transcript("cursor", &session_id, path, roots, process_cursor_line).await
}

/// Import one transcript. The session row and its per-turn usage events are
/// written in one transaction, so a failed write leaves nothing behind and the
/// next import redoes both. An unchanged file is not read again; only its
/// project is updated when the known project paths now map it elsewhere.
async fn import_transcript(
    agent: &str,
    session_id: &str,
    path: &Path,
    roots: &[String],
    process_line: fn(&str, &mut SessionAccum),
) -> Result<bool, String> {
    let mtime = file_mtime_ms(path);
    let project = transcript_project(agent, path, roots);
    let stored = stored_source_mtime(agent, session_id).await?;
    if !transcript_needs_import(stored, mtime) {
        remap_usage_event_project(agent, session_id, project.as_deref()).await?;
        return Ok(false);
    }
    let acc = parse_transcript(path, process_line).await?;
    if acc.read_calls == 0
        && acc.grep_calls == 0
        && acc.ax_calls == 0
        && acc.session_input_tokens == 0
        && acc.session_output_tokens == 0
        && acc.cache_read_tokens == 0
        && acc.cache_write_tokens == 0
    {
        return Ok(false);
    }
    let pool = open_pool().await.map_err(|e| e.to_string())?;
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    let wrote = upsert_agent_session_in(&mut tx, agent, session_id, &acc, mtime).await?;
    if wrote {
        persist_usage_events_in(&mut tx, agent, session_id, project.as_deref(), &acc.events)
            .await?;
    }
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(wrote)
}

/// Write a session's per-turn usage events on the caller's connection, which
/// holds the import transaction.
async fn persist_usage_events_in(
    conn: &mut sqlx::SqliteConnection,
    agent: &str,
    session_id: &str,
    project: Option<&str>,
    events: &[crate::cost::CostUsage],
) -> Result<(), String> {
    for event in events {
        let turn_id = event.turn_id.clone().unwrap_or_default();
        sqlx::query(
            "INSERT INTO agent_usage_event
             (agent, session_id, turn_id, project, provider, model,
              input_tokens, output_tokens, cache_read_tokens, cache_write_tokens,
              confidence, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(agent, session_id, turn_id) DO UPDATE SET
               project = excluded.project,
               provider = excluded.provider,
               model = excluded.model,
               input_tokens = excluded.input_tokens,
               output_tokens = excluded.output_tokens,
               cache_read_tokens = excluded.cache_read_tokens,
               cache_write_tokens = excluded.cache_write_tokens,
               confidence = excluded.confidence,
               created_at = excluded.created_at",
        )
        .bind(agent)
        .bind(session_id)
        .bind(turn_id)
        .bind(project)
        .bind(&event.provider)
        .bind(&event.model)
        .bind(event.input_tokens)
        .bind(event.output_tokens)
        .bind(event.cache_read_tokens)
        .bind(event.cache_write_tokens)
        .bind(match event.confidence {
            crate::cost::CostConfidence::Actual => "actual",
            crate::cost::CostConfidence::Estimated => "estimated",
            crate::cost::CostConfidence::Unknown => "unknown",
        })
        .bind(event.timestamp_ms.unwrap_or(0))
        .execute(&mut *conn)
        .await
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Project paths this machine has logged ax calls or sessions for.
async fn known_project_roots() -> Vec<String> {
    let Ok(pool) = open_pool().await else {
        return Vec::new();
    };
    sqlx::query_scalar::<_, String>(
        "SELECT project FROM mcp_call_log WHERE project IS NOT NULL AND project != ''
         UNION SELECT project FROM ax_durable_scope WHERE project != ''
         UNION SELECT root FROM ax_project_store",
    )
    .fetch_all(&pool)
    .await
    .unwrap_or_default()
}

/// Claude Code folder name for a project path: every character other than an
/// ASCII letter or digit becomes `-` (`/Users/me/ax` → `-Users-me-ax`).
fn claude_project_slug(root: &str) -> String {
    root.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// The project a transcript belongs to. The agent's folder slug is mapped back
/// to the one known project path with that slug; without a single match the
/// slug itself is kept. Cursor keeps transcripts under
/// `projects/{slug}/agent-transcripts/{id}/{id}.jsonl`, Claude Code under
/// `projects/{slug}/{id}.jsonl`.
fn transcript_project(agent: &str, path: &Path, roots: &[String]) -> Option<String> {
    let slug_dir = if agent == "cursor" {
        path.ancestors()
            .find(|a| a.file_name().and_then(|n| n.to_str()) == Some("agent-transcripts"))?
            .parent()?
    } else if claude_subagent_parent(path).is_some() {
        // {slug}/{session}/subagents/agent-{id}.jsonl
        path.parent()?.parent()?.parent()?
    } else {
        path.parent()?
    };
    let slug = slug_dir.file_name()?.to_str()?;
    let mut matches = roots.iter().filter(|root| {
        if agent == "cursor" {
            crate::mcp_audit::cursor_project_slug(Path::new(root.as_str())) == slug
        } else {
            claude_project_slug(root) == slug
        }
    });
    match (matches.next(), matches.next()) {
        (Some(root), None) => Some(root.clone()),
        _ => Some(slug.to_string()),
    }
}

/// Where Claude Code keeps its transcripts: `CLAUDE_CONFIG_DIR/projects` when
/// that variable is set (Claude Code reads it too), else `<home>/.claude/projects`.
fn claude_projects_dir() -> Option<PathBuf> {
    claude_projects_dir_from(
        std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from),
        ax_utils::paths::home_dir(),
    )
}

fn claude_projects_dir_from(config_dir: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    config_dir
        .filter(|dir| !dir.as_os_str().is_empty())
        .or_else(|| home.map(|h| h.join(".claude")))
        .map(|dir| dir.join("projects"))
}

fn cursor_projects_dir() -> Option<PathBuf> {
    ax_utils::paths::home_dir().map(|h| h.join(".cursor").join("projects"))
}

/// Cursor stores one transcript per chat: `agent-transcripts/{id}/{id}.jsonl`.
fn cursor_transcript_matches(path: &Path) -> bool {
    let path_str = path.to_string_lossy();
    if !path_str.contains("agent-transcripts") || path_str.contains("subagents") {
        return false;
    }
    if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
        return false;
    }
    let parent_name = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str());
    let file_stem = path.file_stem().and_then(|s| s.to_str());
    parent_name.is_some() && parent_name == file_stem
}

/// A Claude Code transcript: a chat's `{slug}/{id}.jsonl`, or a subagent's
/// `{slug}/{id}/subagents/agent-{a}.jsonl`. A subagent's responses carry
/// message ids no chat transcript holds (checked on 14,415 December
/// responses: no overlap), so leaving them out undercounted the model calls by
/// about a third.
fn claude_transcript_matches(path: &Path) -> bool {
    if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
        return false;
    }
    let in_subagents = path
        .components()
        .any(|c| c.as_os_str() == std::ffi::OsStr::new("subagents"));
    !in_subagents || claude_subagent_parent(path).is_some()
}

/// The transcript files of one agent under `dir`. A missing folder has none.
fn transcript_files(dir: Option<&Path>, matches: fn(&Path) -> bool) -> Vec<PathBuf> {
    let Some(dir) = dir.filter(|d| d.is_dir()) else {
        return Vec::new();
    };
    WalkDir::new(dir)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .map(|e| e.into_path())
        .filter(|path| matches(path))
        .collect()
}

/// Import every transcript of one agent under `dir`. Returns what was found
/// and how many files were skipped (unchanged, empty or unreadable).
async fn import_transcript_dir(
    agent: &str,
    dir: Option<&Path>,
    roots: &[String],
) -> (TranscriptSource, usize) {
    let matches: fn(&Path) -> bool = if agent == "cursor" {
        cursor_transcript_matches
    } else {
        claude_transcript_matches
    };
    let files = transcript_files(dir, matches);
    let mut imported = 0usize;
    let mut skipped = 0usize;
    for path in &files {
        let result = if agent == "cursor" {
            import_cursor_file(path, roots).await
        } else {
            import_claude_file(path, roots).await
        };
        match result {
            Ok(true) => imported += 1,
            Ok(false) => skipped += 1,
            Err(e) => eprintln!("ax savings import: {}: {e}", path.display()),
        }
    }
    let source = TranscriptSource {
        agent: agent.to_string(),
        dir: dir.map(|d| d.display().to_string()),
        exists: dir.is_some_and(Path::is_dir),
        transcripts: files.len(),
        imported,
    };
    (source, skipped)
}

pub async fn import_agent_logs(claude: bool, cursor: bool) -> Result<ImportResult, String> {
    let claude_dir = claude.then(claude_projects_dir);
    let cursor_dir = cursor.then(cursor_projects_dir);
    let mut result = import_agent_logs_from(
        claude_dir.as_ref().map(|d| d.as_deref()),
        cursor_dir.as_ref().map(|d| d.as_deref()),
    )
    .await;
    if cursor {
        let (state_enriched, state_skipped) =
            import_cursor_composer_state().await.unwrap_or((0, 0));
        result.cursor_state_enriched = state_enriched;
        result.skipped += state_skipped;
    }
    // The Copilot CLI comes with every import of all agents.
    if claude && cursor {
        let roots = known_project_roots().await;
        let dir = copilot_sessions_dir();
        let (source, skipped) = import_copilot_dir(dir.as_deref(), &roots).await;
        result.copilot_sessions = source.imported;
        result.skipped += skipped;
        result.sources.push(source);
    }
    Ok(result)
}

/// Where the GitHub Copilot CLI keeps its sessions: `COPILOT_HOME/session-state`
/// when that variable is set, else `<home>/.copilot/session-state`.
fn copilot_sessions_dir() -> Option<PathBuf> {
    std::env::var_os("COPILOT_HOME")
        .map(PathBuf::from)
        .filter(|dir| !dir.as_os_str().is_empty())
        .or_else(|| ax_utils::paths::home_dir().map(|h| h.join(".copilot")))
        .map(|dir| dir.join("session-state"))
}

/// A Copilot CLI session: `session-state/<id>/events.jsonl`, or the older
/// `session-state/<id>.jsonl`.
fn copilot_transcript_matches(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()) == Some("jsonl")
        && !path.to_string_lossy().contains("subagents")
}

fn copilot_session_id(path: &Path) -> String {
    let named = if path.file_name().and_then(|n| n.to_str()) == Some("events.jsonl") {
        path.parent().and_then(|p| p.file_name())
    } else {
        path.file_stem()
    };
    named
        .and_then(|s| s.to_str())
        .unwrap_or("unknown")
        .to_string()
}

/// The marker of the one-time re-read of Copilot sessions imported before their
/// tool calls were counted (F-031). Set once every session was read again.
const COPILOT_TOOL_COUNTS_MARKER: &str = "copilot-tool-calls-v1";

/// Whether the one-time step `name` already ran on this machine's usage store.
async fn import_marker_done(name: &str) -> bool {
    let Ok(pool) = open_pool().await else {
        return false;
    };
    sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM savings_import_marker WHERE name = ?")
        .bind(name)
        .fetch_one(&pool)
        .await
        .is_ok_and(|n| n > 0)
}

async fn mark_import_marker(name: &str) {
    if let Ok(pool) = open_pool().await {
        let _ = sqlx::query(
            "INSERT OR IGNORE INTO savings_import_marker (name, done_at_ms) VALUES (?1, ?2)",
        )
        .bind(name)
        .bind(chrono::Utc::now().timestamp_millis())
        .execute(&pool)
        .await;
    }
}

async fn import_copilot_dir(dir: Option<&Path>, roots: &[String]) -> (TranscriptSource, usize) {
    let files = transcript_files(dir, copilot_transcript_matches);
    let mut imported = 0usize;
    let mut skipped = 0usize;
    // Sessions imported before tool calls were counted are read once more, unchanged or not.
    let reread = !import_marker_done(COPILOT_TOOL_COUNTS_MARKER).await;
    let mut failed = false;
    for path in &files {
        match import_copilot_file_with(path, roots, reread).await {
            Ok(true) => imported += 1,
            Ok(false) => skipped += 1,
            Err(e) => {
                failed = true;
                eprintln!("ax savings import: {}: {e}", path.display());
            }
        }
    }
    // A failed session keeps the re-read open, so the next import tries it again.
    if reread && !failed && dir.is_some() {
        mark_import_marker(COPILOT_TOOL_COUNTS_MARKER).await;
    }
    let source = TranscriptSource {
        agent: "copilot".to_string(),
        dir: dir.map(|d| d.display().to_string()),
        exists: dir.is_some_and(Path::is_dir),
        transcripts: files.len(),
        imported,
    };
    (source, skipped)
}

/// Import one Copilot CLI session. Its usage is the per-model total of the
/// `session.shutdown` event (`data.modelMetrics.<model>.usage`), where
/// `inputTokens` includes the cached tokens and reasoning is billed as output.
/// A session that is still open has no such event yet and is read again later.
#[cfg(test)]
async fn import_copilot_file(path: &Path, roots: &[String]) -> Result<bool, String> {
    import_copilot_file_with(path, roots, false).await
}

/// [`import_copilot_file`]; `reread` reads the session even when it is unchanged.
async fn import_copilot_file_with(
    path: &Path,
    roots: &[String],
    reread: bool,
) -> Result<bool, String> {
    let session_id = copilot_session_id(path);
    let mtime = file_mtime_ms(path);
    let stored = stored_source_mtime("copilot", &session_id).await?;
    if !reread && !transcript_needs_import(stored, mtime) {
        return Ok(false);
    }
    let file = path.to_path_buf();
    let text = tokio::task::spawn_blocking(move || std::fs::read_to_string(file))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let (acc, cwd) = parse_copilot_events(&text, &session_id);
    // A session with neither usage nor tool calls has nothing to keep yet. One that is still
    // open but read or searched is kept for its counts; its usage follows at shutdown.
    if acc.session_input_tokens == 0
        && acc.session_output_tokens == 0
        && acc.cache_read_tokens == 0
        && acc.cache_write_tokens == 0
        && acc.read_calls + acc.grep_calls + acc.ax_calls == 0
    {
        return Ok(false);
    }
    let project = cwd.map(|cwd| copilot_project(&cwd, roots));
    let pool = open_pool().await.map_err(|e| e.to_string())?;
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    let wrote = upsert_agent_session_in(&mut tx, "copilot", &session_id, &acc, mtime).await?;
    if wrote {
        persist_usage_events_in(
            &mut tx,
            "copilot",
            &session_id,
            project.as_deref(),
            &acc.events,
        )
        .await?;
    }
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(wrote)
}

/// The known project that holds `cwd` (the deepest one), else `cwd` itself.
fn copilot_project(cwd: &str, roots: &[String]) -> String {
    let cwd_path = Path::new(cwd);
    roots
        .iter()
        .filter(|root| cwd_path.starts_with(Path::new(root.as_str())))
        .max_by_key(|root| root.len())
        .cloned()
        .unwrap_or_else(|| cwd.to_string())
}

/// The usage and working folder of one Copilot CLI events file.
fn parse_copilot_events(text: &str, session_id: &str) -> (SessionAccum, Option<String>) {
    let mut acc = SessionAccum::default();
    let mut cwd: Option<String> = None;
    let int = |v: &Value, key: &str| v.get(key).and_then(Value::as_i64).unwrap_or(0).max(0);
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let ts = v
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(parse_iso_ms);
        if let Some(ts) = ts {
            acc.started_at = Some(acc.started_at.map_or(ts, |s| s.min(ts)));
            acc.ended_at = Some(acc.ended_at.map_or(ts, |e| e.max(ts)));
        }
        let data = v.get("data").unwrap_or(&Value::Null);
        match v.get("type").and_then(Value::as_str) {
            Some("session.start") if cwd.is_none() => {
                let context = data.get("context").unwrap_or(&Value::Null);
                cwd = ["gitRoot", "cwd"]
                    .iter()
                    .find_map(|key| context.get(*key).or_else(|| data.get(*key)))
                    .and_then(Value::as_str)
                    .map(str::to_string);
            }
            Some("tool.execution_start") => classify_copilot_tool(data, &mut acc),
            Some("session.shutdown") => {
                let Some(models) = data.get("modelMetrics").and_then(Value::as_object) else {
                    continue;
                };
                // A session resumed and shut down again repeats its totals: the last one counts.
                acc.events.clear();
                acc.session_input_tokens = 0;
                acc.session_output_tokens = 0;
                acc.cache_read_tokens = 0;
                acc.cache_write_tokens = 0;
                for (model, metrics) in models {
                    let usage = metrics.get("usage").unwrap_or(&Value::Null);
                    let cache_read = int(usage, "cacheReadTokens");
                    let cache_write = int(usage, "cacheWriteTokens");
                    let input = (int(usage, "inputTokens") - cache_read - cache_write).max(0);
                    let output = int(usage, "outputTokens") + int(usage, "reasoningTokens");
                    acc.session_input_tokens += input;
                    acc.session_output_tokens += output;
                    acc.cache_read_tokens += cache_read;
                    acc.cache_write_tokens += cache_write;
                    let (provider, name) = match model.split_once('/') {
                        Some((provider, name)) => (provider.to_string(), name.to_string()),
                        None => ("github-copilot".to_string(), model.clone()),
                    };
                    acc.model = Some(name.clone());
                    acc.events.push(crate::cost::CostUsage {
                        provider: Some(provider),
                        model: Some(name),
                        input_tokens: Some(input),
                        output_tokens: Some(output),
                        cache_read_tokens: Some(cache_read),
                        cache_write_tokens: Some(cache_write),
                        timestamp_ms: ts,
                        session_id: Some(session_id.to_string()),
                        turn_id: Some(format!("shutdown:{model}")),
                        confidence: crate::cost::CostConfidence::Actual,
                    });
                }
                acc.saw_usage = true;
            }
            _ => {}
        }
    }
    (acc, cwd)
}

/// Import the transcripts under the given folders. The outer `Option` says
/// whether that agent is imported at all; the inner one is its folder, `None`
/// when the home directory is unknown.
pub(crate) async fn import_agent_logs_from(
    claude: Option<Option<&Path>>,
    cursor: Option<Option<&Path>>,
) -> ImportResult {
    let roots = known_project_roots().await;
    let mut result = ImportResult {
        claude_sessions: 0,
        cursor_sessions: 0,
        copilot_sessions: 0,
        cursor_state_enriched: 0,
        skipped: 0,
        sources: Vec::new(),
    };
    if let Some(dir) = claude {
        let (source, skipped) = import_transcript_dir("claude", dir, &roots).await;
        result.claude_sessions = source.imported;
        result.skipped += skipped;
        result.sources.push(source);
    }
    if let Some(dir) = cursor {
        let (source, skipped) = import_transcript_dir("cursor", dir, &roots).await;
        result.cursor_sessions = source.imported;
        result.skipped += skipped;
        result.sources.push(source);
    }
    result
}

#[cfg(test)]
mod tests {
    #[test]
    fn copilot_usage_is_the_shutdown_total_per_model() {
        let text = [
            r#"{"type":"session.start","timestamp":"2026-12-10T10:00:00Z","data":{"sessionId":"s1","context":{"cwd":"/w/app/src","gitRoot":"/w/app"}}}"#,
            r#"{"type":"assistant.message","timestamp":"2026-12-10T10:01:00Z","data":{"content":"hi","outputTokens":12}}"#,
            r#"{"type":"session.shutdown","timestamp":"2026-12-10T10:05:00Z","data":{"modelMetrics":{"claude-sonnet-4.5":{"requests":{"count":3},"usage":{"inputTokens":52030,"outputTokens":3100,"reasoningTokens":40,"cacheReadTokens":48000,"cacheWriteTokens":1200}}}}}"#,
        ]
        .join("\n");
        let (acc, cwd) = parse_copilot_events(&text, "s1");
        assert_eq!(cwd.as_deref(), Some("/w/app"));
        assert_eq!(acc.session_input_tokens, 2830);
        assert_eq!(acc.session_output_tokens, 3140);
        assert_eq!(acc.cache_read_tokens, 48000);
        assert_eq!(acc.cache_write_tokens, 1200);
        assert_eq!(acc.events.len(), 1);
        assert_eq!(acc.events[0].provider.as_deref(), Some("github-copilot"));
        assert_eq!(
            copilot_project("/w/app/src", &["/w".into(), "/w/app".into()]),
            "/w/app"
        );
        assert_eq!(copilot_project("/x", &["/w".into()]), "/x");
    }

    #[test]
    fn copilot_tool_calls_are_counted_as_reads_searches_and_graph_calls() {
        let line = |name: &str, args: &str| {
            format!(
                r#"{{"type":"tool.execution_start","timestamp":"2026-12-10T10:02:00Z","data":{{"toolCallId":"c","toolName":"{name}","arguments":{args}}}}}"#
            )
        };
        let text = [
            line("view", r#"{"path":"/w/app/src/main.rs"}"#),
            line("view", r#"{"path":"/w/app/src/lib.rs"}"#),
            line("grep", r#"{"pattern":"fn main"}"#),
            line("glob", r#"{"pattern":"**/*.rs"}"#),
            line(
                "powershell",
                r#"{"command":"Get-ChildItem -Recurse | Select-String -Pattern 'foo'"}"#,
            ),
            line("bash", r#"{"command":"rg -n foo src"}"#),
            line(
                "bash",
                r#"{"command":"cd /w/app && ax explore \"how does import work\""}"#,
            ),
            line(
                "powershell",
                r#"{"command":"ax.exe node parse_copilot_events"}"#,
            ),
            line("ax-ax_explore", r#"{"query":"x"}"#),
            line("ax_node", r#"{"name":"y"}"#),
            line("bash", r#"{"command":"cat README.md"}"#),
            line("bash", r#"{"command":"cargo test -p ax-usage"}"#),
            line("edit", r#"{"path":"a"}"#),
        ]
        .join("\n");
        let (acc, _) = parse_copilot_events(&text, "s3");
        assert_eq!(acc.read_calls, 3, "two views and a cat");
        assert_eq!(acc.grep_calls, 4, "grep, glob, Select-String and rg");
        assert_eq!(acc.ax_calls, 4, "two MCP calls and two ax commands");
        assert_eq!(shell_command_kind("git grep foo"), Some(ShellKind::Search));
        assert_eq!(shell_command_kind("echo ax is great"), None);
        assert_eq!(shell_command_kind(""), None);
    }

    #[tokio::test]
    async fn copilot_sessions_imported_before_tool_counts_are_read_once_more() {
        let _env = UsageDbEnv::new().await;
        let pool = open_pool().await.expect("pool");
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("session-state");
        let file = dir.join("s4/events.jsonl");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(
            &file,
            [
                r#"{"type":"session.start","timestamp":"2026-12-10T10:00:00Z","data":{"sessionId":"s4","context":{"cwd":"/w/app"}}}"#,
                r#"{"type":"tool.execution_start","timestamp":"2026-12-10T10:01:00Z","data":{"toolName":"view","arguments":{"path":"a"}}}"#,
                r#"{"type":"tool.execution_start","timestamp":"2026-12-10T10:01:30Z","data":{"toolName":"grep","arguments":{"pattern":"b"}}}"#,
                r#"{"type":"session.shutdown","timestamp":"2026-12-10T10:05:00Z","data":{"modelMetrics":{"gpt-5":{"usage":{"inputTokens":100,"outputTokens":20}}}}}"#,
            ]
            .join("\n"),
        )
        .unwrap();
        // An older import stored the session with its mtime and no tool counts.
        assert!(import_copilot_file(&file, &[]).await.unwrap());
        sqlx::query(
            "UPDATE agent_session_log SET read_calls = 0, grep_calls = 0 WHERE agent = 'copilot'",
        )
        .execute(&pool)
        .await
        .unwrap();
        assert!(
            !import_copilot_file(&file, &[]).await.unwrap(),
            "unchanged: not read again"
        );
        // The first import of this version reads every session once more.
        let (source, _) = import_copilot_dir(Some(&dir), &[]).await;
        assert_eq!(source.imported, 1);
        let counts: (i64, i64) = sqlx::query_as(
            "SELECT read_calls, grep_calls FROM agent_session_log WHERE agent = 'copilot' AND session_id = 's4'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(counts, (1, 1));
        // The marker is set: the next import skips the unchanged session again.
        let (again, skipped) = import_copilot_dir(Some(&dir), &[]).await;
        assert_eq!((again.imported, skipped), (0, 1));
    }

    #[test]
    fn an_open_copilot_session_has_no_usage_yet() {
        let text = r#"{"type":"session.start","timestamp":"2026-12-10T10:00:00Z","data":{"sessionId":"s2"}}"#;
        let (acc, _) = parse_copilot_events(text, "s2");
        assert_eq!(acc.session_input_tokens + acc.session_output_tokens, 0);
        assert!(acc.events.is_empty());
        assert_eq!(
            copilot_session_id(Path::new("/h/.copilot/session-state/abc/events.jsonl")),
            "abc"
        );
        assert_eq!(
            copilot_session_id(Path::new("/h/.copilot/session-state/old.jsonl")),
            "old"
        );
    }

    use super::*;
    use crate::tokenizer::count_file_tokens;
    use serde_json::json;

    use crate::store::UsageDbEnv;

    fn long_response(chars: usize) -> String {
        "response text ".repeat(chars / 14 + 1)
    }

    fn session_row(
        agent: &str,
        model: Option<&str>,
        input: Option<i64>,
        cost: Option<f64>,
        started_at: Option<i64>,
    ) -> AgentSessionRow {
        AgentSessionRow {
            agent: agent.into(),
            session_id: "s".into(),
            read_calls: 0,
            grep_calls: 0,
            ax_calls: 0,
            session_input_tokens: input,
            session_output_tokens: None,
            model: model.map(str::to_string),
            session_cost_usd_est: cost,
            mcp_calls_in_window: 0,
            tokens_saved_in_window: 0,
            started_at,
            ended_at: started_at,
        }
    }

    #[test]
    fn session_cost_coverage_groups_models_and_agents() {
        let rows = vec![
            session_row(
                "cursor",
                Some("grok-4.7"),
                Some(100),
                Some(1.25),
                Some(1_759_000_000_000),
            ),
            session_row(
                "cursor",
                Some("claude-opus-5-5"),
                Some(40),
                Some(0.5),
                Some(1_759_000_000_000),
            ),
            session_row("cursor", Some("composer-2.5"), None, None, None),
        ];
        let cov = session_cost_coverage(&rows);
        assert_eq!(cov.input_tokens, 140);
        assert!(cov.input_known);
        assert!(!cov.output_known);
        assert!((cov.spend_usd - 1.75).abs() < 1e-9);
        let models: Vec<&str> = cov.models.iter().map(|m| m.label.as_str()).collect();
        assert!(models.contains(&"grok-4.7"), "{models:?}");
        assert!(models.contains(&"claude-opus-5-5"), "{models:?}");
        assert!(models.contains(&"composer-2.5"), "{models:?}");
        assert_eq!(cov.agents.len(), 1);
        assert_eq!(cov.agents[0].label, "cursor");
        assert!((cov.agents[0].usd - 1.75).abs() < 1e-9);
        assert_eq!(cov.by_day.len(), 1);
        assert!((cov.by_day[0].usd - 1.75).abs() < 1e-9);
        assert_eq!(cov.minutes, 0);
    }

    #[test]
    fn session_cost_coverage_rounds_spans_up_to_minutes() {
        let start = 1_759_000_000_000;
        let mut one = session_row("cursor", Some("grok-4.7"), Some(60), Some(1.0), Some(start));
        one.ended_at = Some(start + 90_000);
        assert_eq!(session_cost_coverage(&[one]).minutes, 2);

        let mut left = session_row("cursor", Some("grok-4.7"), Some(10), Some(0.1), Some(start));
        left.ended_at = Some(start + 30_000);
        let mut right = session_row(
            "cursor",
            Some("grok-4.7"),
            Some(10),
            Some(0.1),
            Some(start + 60_000),
        );
        right.ended_at = Some(start + 90_000);
        assert_eq!(session_cost_coverage(&[left, right]).minutes, 1);

        let mut open = session_row("cursor", Some("grok-4.7"), Some(10), Some(0.1), Some(start));
        open.ended_at = None;
        assert_eq!(session_cost_coverage(&[open]).minutes, 0);

        let mut backwards =
            session_row("cursor", Some("grok-4.7"), Some(10), Some(0.1), Some(start));
        backwards.ended_at = Some(start - 1);
        assert_eq!(session_cost_coverage(&[backwards]).minutes, 0);
    }

    #[test]
    fn estimate_from_explore_result() {
        let structured = json!({
            "entries": [{
                "node": { "filePath": "src/a.rs", "endLine": 100 },
                "callers": [{ "filePath": "src/b.rs", "endLine": 50 }],
                "callees": []
            }]
        });
        let est = estimate_savings("ax_explore", &structured, &long_response(800), None);
        assert_eq!(est.counterfactual_files, 2);
        assert!(est.counterfactual_tokens_est > est.response_tokens_est);
        assert!(est.tokens_saved_est > 0);
    }

    #[test]
    fn saved_tokens_clamped_at_zero_per_call() {
        // Response larger than the counterfactual (small file, verbose response):
        // savings clamp to 0 instead of going negative.
        let structured = json!({ "node": { "filePath": "src/tiny.rs", "endLine": 2 } });
        let est = estimate_savings("ax_node", &structured, &long_response(100_000), None);
        assert!(est.response_tokens_est > est.counterfactual_tokens_est);
        assert_eq!(est.tokens_saved_est, 0);
    }

    #[test]
    fn no_file_refs_means_zero_savings() {
        // Conservative: a graph response without file references claims no savings.
        let est = estimate_savings(
            "ax_search",
            &json!({ "matches": [] }),
            &long_response(400),
            None,
        );
        assert!(est.savings_eligible);
        assert_eq!(est.counterfactual_files, 0);
        assert_eq!(est.counterfactual_tokens_est, 0);
        assert_eq!(est.tokens_saved_est, 0);
    }

    #[test]
    fn same_file_counted_once_per_call() {
        // Two hits in the same file — counterfactual uses the max end line, once.
        let structured = json!({
            "entries": [
                { "filePath": "src/a.rs", "endLine": 40 },
                { "filePath": "src/a.rs", "endLine": 120 }
            ]
        });
        let est = estimate_savings("ax_explore", &structured, "", None);
        assert_eq!(est.counterfactual_files, 1);
        assert_eq!(est.counterfactual_exact_files, 0);
        assert_eq!(est.counterfactual_tokens_est, 120 * tokens_per_line());
    }

    #[test]
    fn readable_file_counterfactual_is_measured_exactly() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().to_path_buf();
        let file = dir.join("measured.rs");
        std::fs::write(&file, "fn alpha() {}\nfn beta() {}\nfn gamma() {}\n").unwrap();

        let structured = json!({ "node": { "filePath": "measured.rs", "endLine": 3 } });
        let est = estimate_savings("ax_node", &structured, "", Some(&dir));
        assert_eq!(est.counterfactual_files, 1);
        assert_eq!(est.counterfactual_exact_files, 1);
        // Exact measurement, not 3 lines x 9 tokens.
        assert_ne!(est.counterfactual_tokens_est, 3 * tokens_per_line());
        assert!(est.counterfactual_tokens_est > 0);

        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn path_only_ref_still_counts_file() {
        let structured = json!({ "node": { "filePath": "src/a.rs" } });
        let est = estimate_savings("ax_node", &structured, "", None);
        assert_eq!(est.counterfactual_files, 1);
        assert!(est.counterfactual_tokens_est > 0);
    }

    #[test]
    fn related_files_array_increments_counterfactual() {
        let structured = json!({
            "relatedFiles": ["src/a.rs", "src/b.rs"],
            "codeBlocks": [{
                "filePath": "src/c.rs",
                "startLine": 1,
                "endLine": 20,
                "content": "fn main() {}"
            }]
        });
        let est = estimate_savings("ax_context", &structured, &long_response(200), None);
        assert_eq!(est.counterfactual_files, 3);
        assert!(est.tokens_saved_est >= 0);
    }

    #[test]
    fn range_mode_uses_line_span_when_set() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("span.rs");
        std::fs::write(
            &file,
            (1..=50)
                .map(|i| format!("fn f{i}() {{}}"))
                .collect::<Vec<_>>()
                .join("\n"),
        )
        .unwrap();

        // The mode is passed in, not set in the shared process environment,
        // so parallel tests that expect the default `full` mode are unaffected.
        let structured = json!({ "node": { "filePath": "span.rs", "startLine": 2, "endLine": 4 } });
        let est = estimate_savings_in_mode(
            "ax_node",
            &structured,
            "",
            Some(dir.path()),
            CounterfactualMode::Range,
        );
        let full_only = count_file_tokens(&file).unwrap();
        assert!(est.counterfactual_tokens_est < full_only);
    }

    #[test]
    fn policy_tool_not_eligible() {
        let est = estimate_savings("ax_preflight", &json!({}), &long_response(5000), None);
        assert!(!est.savings_eligible);
        assert_eq!(est.tokens_saved_est, 0);
    }

    #[test]
    fn cache_tokens_stay_out_of_input() {
        let line = r#"{"timestamp":"2026-10-03T12:00:00Z","message":{"role":"assistant","model":"claude-sonnet","usage":{"input_tokens":100,"output_tokens":20,"cache_read_input_tokens":40,"cache_creation_input_tokens":10}}}"#;
        let mut acc = SessionAccum::default();
        process_claude_line(line, &mut acc);
        assert_eq!(acc.session_input_tokens, 100);
        assert_eq!(acc.session_output_tokens, 20);
        assert_eq!(acc.cache_read_tokens, 40);
        assert_eq!(acc.cache_write_tokens, 10);
        assert_eq!(acc.events.len(), 1);
        assert_eq!(acc.events[0].input_tokens, Some(100));
        assert_eq!(acc.events[0].cache_read_tokens, Some(40));
        assert_eq!(acc.events[0].cache_write_tokens, Some(10));
    }

    #[test]
    fn claude_multi_block_response_counts_usage_once() {
        // Claude Code writes one line per content block; each repeats the same
        // message id and usage object.
        let mut acc = SessionAccum::default();
        for block in ["thinking", "text", "tool_use", "tool_use"] {
            let line = format!(
                r#"{{"timestamp":"2026-10-03T12:00:00Z","requestId":"req_1","message":{{"id":"msg_1","role":"assistant","model":"claude-sonnet","content":[{{"type":"{block}","name":"Read"}}],"usage":{{"input_tokens":2000,"output_tokens":50,"cache_read_input_tokens":7}}}}}}"#
            );
            process_claude_line(&line, &mut acc);
        }
        assert_eq!(acc.session_input_tokens, 2000);
        assert_eq!(acc.session_output_tokens, 50);
        assert_eq!(acc.cache_read_tokens, 7);
        assert_eq!(acc.events.len(), 1);
        // A second response is counted on its own.
        let line = r#"{"message":{"id":"msg_2","role":"assistant","usage":{"input_tokens":10,"output_tokens":1}}}"#;
        process_claude_line(line, &mut acc);
        assert_eq!(acc.session_input_tokens, 2010);
        assert_eq!(acc.events.len(), 2);
    }

    #[test]
    fn claude_repeated_response_keeps_largest_usage() {
        let mut acc = SessionAccum::default();
        let first = r#"{"message":{"id":"msg_1","role":"assistant","usage":{"input_tokens":100,"output_tokens":5}}}"#;
        let last = r#"{"message":{"id":"msg_1","role":"assistant","usage":{"input_tokens":100,"output_tokens":80}}}"#;
        process_claude_line(first, &mut acc);
        process_claude_line(last, &mut acc);
        assert_eq!(acc.session_input_tokens, 100);
        assert_eq!(acc.session_output_tokens, 80);
        assert_eq!(acc.events.len(), 1);
        assert_eq!(acc.events[0].output_tokens, Some(80));
    }

    #[test]
    fn claude_flat_assistant_line_counts_usage_once() {
        let line = r#"{"role":"assistant","usage":{"input_tokens":300,"output_tokens":20}}"#;
        let mut acc = SessionAccum::default();
        process_claude_line(line, &mut acc);
        assert_eq!(acc.session_input_tokens, 300);
        assert_eq!(acc.session_output_tokens, 20);
        assert_eq!(acc.events.len(), 1);
    }

    #[test]
    fn claude_subagent_transcripts_are_their_own_sessions_of_the_chat_project() {
        let chat = Path::new("/h/.claude/projects/-p-app/abc.jsonl");
        let sub = Path::new("/h/.claude/projects/-p-app/abc/subagents/agent-a1.jsonl");
        assert!(claude_transcript_matches(chat));
        assert!(claude_transcript_matches(sub));
        // Only a subagents folder directly under a chat counts.
        assert!(!claude_transcript_matches(Path::new(
            "/h/.claude/projects/-p-app/abc/subagents/deep/agent-a1.jsonl"
        )));
        assert_eq!(claude_session_id(chat), "abc");
        assert_eq!(claude_session_id(sub), "abc/agent-a1");
        let roots = vec!["/p/app".to_string()];
        assert_eq!(
            transcript_project("claude", sub, &roots).as_deref(),
            Some("/p/app")
        );
        assert_eq!(
            transcript_project("claude", chat, &roots).as_deref(),
            Some("/p/app")
        );
    }

    #[test]
    fn claude_tool_classification() {
        let mut acc = SessionAccum::default();
        classify_claude_tool("Read", &mut acc);
        classify_claude_tool("mcp__ax__ax_explore", &mut acc);
        assert_eq!(acc.read_calls, 1);
        assert_eq!(acc.ax_calls, 1);
    }

    #[cfg(windows)]
    #[test]
    fn cursor_transcript_path_filter() {
        let ok = PathBuf::from(r"C:\Users\me\.cursor\projects\p\agent-transcripts\uuid\uuid.jsonl");
        assert!(cursor_transcript_matches(&ok));
        let bad_ext =
            PathBuf::from(r"C:\Users\me\.cursor\projects\p\agent-transcripts\uuid\uuid.txt");
        assert!(!cursor_transcript_matches(&bad_ext));
        let bad_name =
            PathBuf::from(r"C:\Users\me\.cursor\projects\p\agent-transcripts\uuid\other.jsonl");
        assert!(!cursor_transcript_matches(&bad_name));
    }

    #[cfg(unix)]
    #[test]
    fn cursor_transcript_path_filter_unix() {
        let dir = "/home/me/.cursor/projects/p/agent-transcripts/uuid";
        assert!(cursor_transcript_matches(&PathBuf::from(format!(
            "{dir}/uuid.jsonl"
        ))));
        assert!(!cursor_transcript_matches(&PathBuf::from(format!(
            "{dir}/uuid.txt"
        ))));
        assert!(!cursor_transcript_matches(&PathBuf::from(format!(
            "{dir}/other.jsonl"
        ))));
    }

    #[test]
    fn normalize_cursor_model_composer_fast() {
        let params = vec![("fast".to_string(), "true".to_string())];
        assert_eq!(
            normalize_cursor_model("composer-2.5", &params),
            "composer-2.5-fast"
        );
    }

    #[test]
    fn parse_cursor_hook_payload() {
        let input = json!({
            "hook_event_name": "sessionStart",
            "session_id": "218bb987-86eb-45f0-a8e7-eedae17f995c",
            "model_id": "composer-2.5",
            "model_params": [{ "id": "fast", "value": "true" }]
        });
        let (id, model) = parse_cursor_hook_model(&input).expect("parsed");
        assert_eq!(id, "218bb987-86eb-45f0-a8e7-eedae17f995c");
        assert_eq!(model, "composer-2.5-fast");
    }

    #[test]
    fn parse_cursor_hook_session_without_model() {
        let input = json!({
            "hook_event_name": "sessionStart",
            "session_id": "9805fda6-d881-438e-9221-88a0342bdf7a"
        });
        assert_eq!(
            parse_cursor_hook_session_id(&input).as_deref(),
            Some("9805fda6-d881-438e-9221-88a0342bdf7a")
        );
        assert!(
            parse_cursor_hook_model(&input).is_none(),
            "model-less payload should not parse as model tag"
        );
    }

    #[test]
    fn parse_cursor_before_submit_session_id() {
        let input = json!({
            "hook_event_name": "beforeSubmitPrompt",
            "session_id": "cursor-prompt-session",
            "prompt": "hello"
        });
        assert_eq!(
            parse_cursor_hook_session_id(&input).as_deref(),
            Some("cursor-prompt-session")
        );
    }

    #[tokio::test]
    async fn savings_summary_reads_the_price_catalog_once_for_all_days() {
        let _env = UsageDbEnv::new().await;
        let pool = open_pool().await.expect("pool");
        let day = |n: i64| {
            (chrono::Local::now().date_naive() - chrono::Duration::days(n))
                .format("%Y-%m-%d")
                .to_string()
        };
        let reference = crate::pricing::pricing_config().reference_model.clone();
        for (n, input) in [(5, 1.0), (2, 4.0)] {
            sqlx::query("INSERT INTO model_price_daily(date,source,model_id,input_per_mtok,output_per_mtok) VALUES (?, 'openrouter', ?, ?, 1.0)")
                .bind(day(n))
                .bind(format!("anthropic/{reference}"))
                .bind(input)
                .execute(&pool)
                .await
                .unwrap();
        }
        let now = chrono::Utc::now().timestamp_millis();
        for n in 0..5 {
            sqlx::query("INSERT INTO mcp_call_log(tool,response_chars,response_tokens_est,ok,created_at,savings_eligible,tokens_saved_est) VALUES ('ax_node',1,1,1,?,1,1000000)")
                .bind(now - n * 86_400_000)
                .execute(&pool)
                .await
                .unwrap();
        }
        crate::pricing_sync::CATALOG_SCANS.with(|n| n.set(0));
        let summary = query_savings_summary(&SavingsQuery {
            period: UsagePeriod::Week,
            from: None,
            to: None,
        })
        .await
        .expect("summary");
        let scans = crate::pricing_sync::CATALOG_SCANS.with(|n| n.get());
        let mut expected = Vec::new();
        for d in &summary.daily {
            expected.push(input_cost_usd(
                1_000_000,
                crate::pricing::price_as_of(None, &d.date).await.0,
            ));
        }

        assert!(summary.daily.len() >= 4, "{:?}", summary.daily);
        let got: Vec<f64> = summary.daily.iter().map(|d| d.cost_saved_usd_est).collect();
        assert_eq!(got, expected);
        assert!(scans <= 1, "{scans} catalog reads for {} days", got.len());
    }

    #[tokio::test]
    async fn call_log_windows_count_every_call_and_read_any_offset() {
        let _env = UsageDbEnv::new().await;
        let pool = open_pool().await.expect("pool");
        // 250 calls: every tenth failed, every fifth saved tokens.
        for n in 0..250_i64 {
            sqlx::query("INSERT INTO mcp_call_log(tool,project,response_chars,response_tokens_est,ok,created_at,tokens_saved_est) VALUES (?, '/p', 1, 10, ?, ?, ?)")
                .bind(if n % 2 == 0 { "ax_explore" } else { "ax_search" })
                .bind(if n % 10 == 0 { 0 } else { 1 })
                .bind(1_000 + n)
                .bind(if n % 5 == 0 { Some(100_i64) } else { Some(0) })
                .execute(&pool)
                .await
                .unwrap();
        }
        assert_eq!(
            mcp_call_count("/p", None, None, None, None).await.unwrap(),
            250
        );
        assert_eq!(
            mcp_call_count("/p", None, Some("ax_explore"), None, None)
                .await
                .unwrap(),
            125
        );
        assert_eq!(
            mcp_call_count("/p", None, None, None, Some("failed"))
                .await
                .unwrap(),
            25
        );
        assert_eq!(
            mcp_call_count("/p", None, None, None, Some("saving"))
                .await
                .unwrap(),
            50
        );
        assert_eq!(
            mcp_call_count("/other", None, None, None, None)
                .await
                .unwrap(),
            0
        );

        let head = mcp_call_window("/p", Some(100), 0, None, None, None, None)
            .await
            .unwrap();
        assert_eq!(head.len(), 100);
        // The last window: the 50 oldest calls, newest first, with nothing read in between.
        let pin = head[0].id + 1;
        let last = mcp_call_window("/p", Some(100), 200, Some(pin), None, None, None)
            .await
            .unwrap();
        assert_eq!(last.len(), 50);
        assert!(last.windows(2).all(|w| w[0].id > w[1].id));
        assert_eq!(last.first().unwrap().id, head.last().unwrap().id - 101);
        assert_eq!(last.last().unwrap().id, head.last().unwrap().id - 150);
        // A call that comes later does not move the pinned window.
        sqlx::query("INSERT INTO mcp_call_log(tool,project,response_chars,response_tokens_est,ok,created_at) VALUES ('ax_node','/p',1,1,1,9999)")
            .execute(&pool)
            .await
            .unwrap();
        let again = mcp_call_window("/p", Some(100), 200, Some(pin), None, None, None)
            .await
            .unwrap();
        assert_eq!(
            again.iter().map(|c| c.id).collect::<Vec<_>>(),
            last.iter().map(|c| c.id).collect::<Vec<_>>()
        );
        assert_eq!(
            mcp_call_count("/p", Some(pin), None, None, None)
                .await
                .unwrap(),
            250
        );
        // Filters hold in the window too.
        let failed = mcp_call_window("/p", Some(100), 20, None, None, None, Some("failed"))
            .await
            .unwrap();
        assert_eq!(failed.len(), 5);
        assert!(failed.iter().all(|c| !c.ok));
    }

    async fn session_counts(session_id: &str) -> (Option<String>, i64, i64, i64) {
        let pool = open_pool().await.expect("pool");
        sqlx::query_as::<_, (Option<String>, i64, i64, i64)>(
            "SELECT model, read_calls, grep_calls, ax_calls
             FROM agent_session_log WHERE agent = 'cursor' AND session_id = ?",
        )
        .bind(session_id)
        .fetch_one(&pool)
        .await
        .expect("row")
    }

    #[tokio::test]
    async fn tag_session_model_merge() {
        let _env = UsageDbEnv::new().await;

        record_session_model_tag("cursor", "sess-1", "composer-2.5-fast")
            .await
            .expect("tag");
        let acc = SessionAccum {
            read_calls: 3,
            grep_calls: 1,
            ax_calls: 2,
            ..SessionAccum::default()
        };
        upsert_agent_session("cursor", "sess-1", &acc, 1000)
            .await
            .expect("import");
        let (model, read, grep, ax) = session_counts("sess-1").await;
        assert_eq!(model.as_deref(), Some("composer-2.5-fast"));
        assert_eq!((read, grep, ax), (3, 1, 2));

        let acc2 = SessionAccum {
            read_calls: 7,
            grep_calls: 4,
            ax_calls: 3,
            ..SessionAccum::default()
        };
        upsert_agent_session("cursor", "sess-2", &acc2, 2000)
            .await
            .expect("import");
        record_session_model_tag("cursor", "sess-2", "composer-2.5-fast")
            .await
            .expect("tag");
        let (model2, read2, grep2, ax2) = session_counts("sess-2").await;
        assert_eq!(model2.as_deref(), Some("composer-2.5-fast"));
        assert_eq!((read2, grep2, ax2), (7, 4, 3));
    }

    #[tokio::test]
    async fn transcript_import_does_not_wipe_state_tokens() {
        let _env = UsageDbEnv::new().await;

        let state_row = crate::cursor_state::ComposerStateRow {
            session_id: "sess-vscdb".to_string(),
            model: Some("composer-2.5-fast".to_string()),
            input_tokens: Some(126_877),
            started_at: Some(1_000),
            ended_at: Some(2_000),
        };
        let pool = crate::store::open_pool().await.expect("pool");
        crate::cursor_state::upsert_composer_state_row(&pool, &state_row)
            .await
            .expect("state");

        let acc = SessionAccum {
            read_calls: 5,
            grep_calls: 2,
            ax_calls: 1,
            ..SessionAccum::default()
        };
        upsert_agent_session("cursor", "sess-vscdb", &acc, 5000)
            .await
            .expect("transcript");

        let pool = open_pool().await.expect("pool");
        let (model, input, read): (Option<String>, Option<i64>, i64) = sqlx::query_as(
            "SELECT model, session_input_tokens, read_calls
             FROM agent_session_log WHERE agent = 'cursor' AND session_id = 'sess-vscdb'",
        )
        .fetch_one(&pool)
        .await
        .expect("row");

        assert_eq!(model.as_deref(), Some("composer-2.5-fast"));
        assert_eq!(input, Some(126_877));
        assert_eq!(read, 5);
    }

    #[tokio::test]
    async fn cli_flush_records_graph_savings_and_skips_install() {
        let _env = UsageDbEnv::new().await;
        let _ = take_cli_stash();

        stash_cli_result(
            "ax_explore",
            &json!({
                "entries": [{
                    "node": { "file_path": "src/a.rs", "end_line": 100 }
                }]
            }),
            "short",
        );
        flush_cli_call("explore", Some(Path::new("/tmp/ax")), 12, true)
            .await
            .expect("explore flush");

        flush_cli_call("preflight", Some(Path::new("/tmp/ax")), 4, true)
            .await
            .expect("preflight flush");

        let pool = open_pool().await.expect("pool");
        let before_install: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mcp_call_log")
            .fetch_one(&pool)
            .await
            .expect("count");
        flush_cli_call("install", Some(Path::new("/tmp/ax")), 3, true)
            .await
            .expect("install writes nothing");
        let after_install: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mcp_call_log")
            .fetch_one(&pool)
            .await
            .expect("count");
        assert_eq!(before_install, after_install, "install is not an MCP twin");

        let explore: (String, i64, Option<i64>, i64) = sqlx::query_as(
            "SELECT transport, savings_eligible, tokens_saved_est, ok
             FROM mcp_call_log WHERE tool = 'ax_explore'",
        )
        .fetch_one(&pool)
        .await
        .expect("explore row");
        assert_eq!(explore.0, "cli");
        assert_eq!(explore.1, 1);
        assert!(explore.2.unwrap_or(0) > 0, "explore must save tokens");
        assert_eq!(explore.3, 1);

        let preflight: (String, i64) = sqlx::query_as(
            "SELECT transport, savings_eligible FROM mcp_call_log WHERE tool = 'ax_preflight'",
        )
        .fetch_one(&pool)
        .await
        .expect("preflight row");
        assert_eq!(preflight.0, "cli");
        assert_eq!(preflight.1, 0);

        record_mcp_call(McpCallRecord {
            tool: "ax_node".into(),
            project: Some("/tmp/ax".into()),
            response_chars: 4,
            response_tokens_est: 1,
            counterfactual_files: Some(1),
            counterfactual_exact_files: None,
            counterfactual_tokens_est: Some(10),
            tokens_saved_est: Some(9),
            duration_ms: Some(1),
            ok: true,
            savings_eligible: true,
            response_preview: None,
            counterfactual_preview: None,
            transport: "mcp".into(),
            internal: false,
            request_preview: None,
            session_id: None,
            prompt: None,
            follow_up: None,
            noise_ratio: None,
            inject_items: None,
        })
        .await
        .expect("mcp insert");
        let mcp_transport: String =
            sqlx::query_scalar("SELECT transport FROM mcp_call_log WHERE tool = 'ax_node'")
                .fetch_one(&pool)
                .await
                .expect("mcp row");
        assert_eq!(mcp_transport, "mcp");

        let summary = query_savings_summary(&SavingsQuery {
            period: UsagePeriod::Week,
            from: None,
            to: None,
        })
        .await
        .expect("summary");
        assert_eq!(summary.cli_calls, 2);
        assert_eq!(summary.cli_tokens_saved_est, explore.2.unwrap());
        assert!(summary.tokens_saved_est >= summary.cli_tokens_saved_est);
        assert_eq!(
            summary.tokens_saved_est,
            summary.cli_tokens_saved_est + 9,
            "combined total includes the CLI explore row and the MCP row"
        );
    }

    /// An internal call (ax-admin's own) keeps the tokens it sent on its row,
    /// and the totals still leave it out.
    #[tokio::test]
    async fn an_internal_call_keeps_its_tokens_out_of_the_totals() {
        let _env = UsageDbEnv::new().await;
        let pool = open_pool().await.expect("pool");
        for (internal, tokens) in [(true, 77), (false, 5)] {
            record_mcp_call(McpCallRecord {
                tool: "ax_cache_status".into(),
                project: Some("/tmp/ax".into()),
                response_chars: 325,
                response_tokens_est: tokens,
                counterfactual_files: None,
                counterfactual_exact_files: None,
                counterfactual_tokens_est: None,
                tokens_saved_est: None,
                duration_ms: Some(1),
                ok: true,
                savings_eligible: false,
                response_preview: None,
                counterfactual_preview: None,
                transport: "mcp".into(),
                internal,
                request_preview: None,
                session_id: None,
                prompt: None,
                follow_up: None,
                noise_ratio: None,
                inject_items: None,
            })
            .await
            .expect("insert");
        }
        let stored: i64 =
            sqlx::query_scalar("SELECT response_tokens_est FROM mcp_call_log WHERE internal = 1")
                .fetch_one(&pool)
                .await
                .expect("internal row");
        assert_eq!(stored, 77, "the row says what was sent");
        let summary = query_savings_summary(&SavingsQuery {
            period: UsagePeriod::Week,
            from: None,
            to: None,
        })
        .await
        .expect("summary");
        assert_eq!(
            summary.response_tokens_est, 5,
            "internal tokens are not counted"
        );
    }

    #[tokio::test]
    async fn cli_flush_measures_a_markdown_file_exactly() {
        let _env = UsageDbEnv::new().await;
        let _ = take_cli_stash();

        let dir = std::env::temp_dir().join(format!("ax-md-savings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("notes.md");
        let body = "# Notes\n\nCLI savings count this Markdown file.\n";
        std::fs::write(&file, body).unwrap();
        let file_tokens = count_file_tokens(&file).expect("markdown is readable");

        let response = "one line";
        stash_cli_result(
            "ax_explore",
            &json!({
                "entries": [{
                    "node": {
                        "kind": "doc",
                        "file_path": "notes.md",
                        "end_line": 3
                    }
                }]
            }),
            response,
        );
        flush_cli_call("explore", Some(&dir), 8, true)
            .await
            .expect("markdown flush");

        let pool = open_pool().await.expect("pool");
        let row: (i64, i64, i64) = sqlx::query_as(
            "SELECT savings_eligible, counterfactual_exact_files, tokens_saved_est
             FROM mcp_call_log WHERE tool = 'ax_explore'",
        )
        .fetch_one(&pool)
        .await
        .expect("explore row");
        let response_tokens = crate::tokenizer::count_tokens(response) as i64;
        let saved = (file_tokens - response_tokens).max(0);
        assert_eq!(row.0, 1);
        assert_eq!(row.1, 1, "a Markdown file on disk is measured, not guessed");
        assert_eq!(
            row.2, saved,
            "markdown file={file_tokens} response={response_tokens} saved={saved}"
        );
        assert!(
            saved > 0,
            "file tokens {file_tokens}, response {response_tokens}"
        );

        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn locked_database_is_retried_and_a_schema_error_is_not() {
        assert!(insert_is_retryable("database is locked"));
        assert!(insert_is_retryable("SqliteFailure: database is busy"));
        assert!(!insert_is_retryable("no such column: transport"));
    }

    fn sample_record() -> McpCallRecord {
        McpCallRecord {
            tool: "ax_explore".into(),
            project: None,
            response_chars: 1,
            response_tokens_est: 1,
            counterfactual_files: None,
            counterfactual_exact_files: None,
            counterfactual_tokens_est: None,
            tokens_saved_est: None,
            duration_ms: Some(1),
            ok: true,
            savings_eligible: false,
            response_preview: None,
            counterfactual_preview: None,
            transport: "cli".into(),
            internal: false,
            request_preview: None,
            session_id: None,
            prompt: None,
            follow_up: None,
            noise_ratio: None,
            inject_items: None,
        }
    }

    #[tokio::test]
    async fn a_verbatim_and_a_plain_root_log_under_one_project() {
        let _env = UsageDbEnv::new().await;
        for project in [r"\\?\C:\dev\site", r"C:\dev\site"] {
            let mut record = sample_record();
            record.project = Some(project.into());
            record_mcp_call(record).await.unwrap();
        }
        let pool = open_pool().await.unwrap();
        let projects: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT project FROM mcp_call_log WHERE project IS NOT NULL",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(projects, vec![r"\\?\C:\dev\site".to_string()]);
        for reader in [r"C:\dev\site", r"\\?\C:\dev\site"] {
            assert_eq!(
                mcp_call_count(reader, None, None, None, None)
                    .await
                    .unwrap(),
                2,
                "{reader}"
            );
            assert_eq!(
                recent_mcp_calls(reader, None, None, None, None)
                    .await
                    .unwrap()
                    .len(),
                2
            );
        }
    }

    #[tokio::test]
    async fn the_call_log_keeps_the_session_of_a_call_and_filters_on_it() {
        let _env = UsageDbEnv::new().await;
        for (tool, session) in [
            ("ax_explore", Some("chat-a")),
            ("ax_node", Some("chat-b")),
            ("ax_search", Some("chat-a")),
            ("ax_status", None),
            ("ax_sync", Some("  ")),
        ] {
            record_mcp_call(McpCallRecord {
                tool: tool.into(),
                project: Some("/tmp/ax".into()),
                session_id: session.map(str::to_string),
                ..sample_record()
            })
            .await
            .expect("insert");
        }

        let all = recent_mcp_calls("/tmp/ax", None, None, None, None)
            .await
            .expect("all calls");
        let sessions: Vec<(&str, Option<&str>)> = all
            .iter()
            .map(|e| (e.tool.as_str(), e.session_id.as_deref()))
            .collect();
        // Newest first; a call outside a chat and a blank id carry no session.
        assert_eq!(
            sessions,
            [
                ("ax_sync", None),
                ("ax_status", None),
                ("ax_search", Some("chat-a")),
                ("ax_node", Some("chat-b")),
                ("ax_explore", Some("chat-a")),
            ]
        );
        let json = serde_json::to_value(&all).unwrap();
        assert_eq!(json[2]["sessionId"], "chat-a");
        assert!(json[0].get("sessionId").is_none());

        let only_a = recent_mcp_calls("/tmp/ax", None, None, None, Some("chat-a"))
            .await
            .expect("calls of chat-a");
        let tools: Vec<&str> = only_a.iter().map(|e| e.tool.as_str()).collect();
        assert_eq!(tools, ["ax_search", "ax_explore"]);
        // The session filter combines with the tool filter and with paging.
        let narrowed = recent_mcp_calls("/tmp/ax", None, None, Some("ax_explore"), Some("chat-a"))
            .await
            .expect("one tool of chat-a");
        assert_eq!(narrowed.len(), 1);
        let older = recent_mcp_calls("/tmp/ax", Some(1), Some(only_a[0].id), None, Some("chat-a"))
            .await
            .expect("older page of chat-a");
        assert_eq!(older[0].tool, "ax_explore");
        let nobody = recent_mcp_calls("/tmp/ax", None, None, None, Some("chat-z"))
            .await
            .expect("unknown chat");
        assert!(nobody.is_empty());
    }

    #[tokio::test]
    async fn a_prompt_call_and_its_model_job_follow_up_are_linked() {
        let _env = UsageDbEnv::new().await;
        let project = Some("/tmp/ax".to_string());
        let ask = serde_json::json!({"prompt": "admin polish: the call log"});
        let links = crate::call_links::links_from_args("ax_preflight", &ask);
        record_mcp_call(McpCallRecord {
            tool: "ax_preflight".into(),
            project: project.clone(),
            response_preview: Some(
                "<ax_model_pending job=\"pf_7a33fb711537\" wait=\"ax preflight --model-job pf_7a33fb711537 --wait\"/>"
                    .into(),
            ),
            request_preview: request_preview_of(&ask),
            prompt: links.prompt,
            follow_up: links.follow_up,
            ..sample_record()
        })
        .await
        .expect("prompt call");
        // An unrelated call in between is not the origin.
        record_mcp_call(McpCallRecord {
            tool: "ax_preflight".into(),
            project: project.clone(),
            response_preview: Some("<ax_model_pending job=\"pf_other\"/>".into()),
            ..sample_record()
        })
        .await
        .expect("other call");
        let follow = serde_json::json!({"modelJob": "pf_7a33fb711537"});
        let links = crate::call_links::links_from_args("ax_preflight", &follow);
        let result = serde_json::json!({"text": "x", "noise": {"ratio": 0.25, "noiseChars": 25, "totalChars": 100}});
        record_mcp_call(McpCallRecord {
            tool: "ax_preflight".into(),
            project: project.clone(),
            response_chars: 7_127,
            response_preview: Some("# Ax context".into()),
            request_preview: request_preview_of(&follow),
            prompt: links.prompt,
            follow_up: links.follow_up,
            noise_ratio: crate::call_links::noise_ratio_of(&result),
            inject_items: None,
            ..sample_record()
        })
        .await
        .expect("follow-up");

        let calls = recent_mcp_calls("/tmp/ax", None, None, None, None)
            .await
            .expect("calls");
        let (follow_up, other, origin) = (&calls[0], &calls[1], &calls[2]);
        assert_eq!(origin.prompt.as_deref(), Some("admin polish: the call log"));
        assert_eq!(origin.follow_ups, [follow_up.id]);
        assert!(other.follow_ups.is_empty());
        assert_eq!(follow_up.prompt, None);
        assert_eq!(follow_up.origin_call_id, Some(origin.id));
        assert_eq!(
            follow_up.origin_prompt.as_deref(),
            Some("admin polish: the call log")
        );
        assert_eq!(follow_up.noise_ratio, Some(0.25));
        assert_eq!(follow_up.response_chars, 7_127);
        assert_eq!(follow_up.response_kept_chars, Some(12));
        let stored: Option<i64> =
            sqlx::query_scalar("SELECT origin_call_id FROM mcp_call_log WHERE id = ?")
                .bind(follow_up.id)
                .fetch_one(&open_pool().await.unwrap())
                .await
                .unwrap();
        assert_eq!(stored, Some(origin.id));
        let json = serde_json::to_value(follow_up).unwrap();
        assert_eq!(json["originCallId"], origin.id);
        assert_eq!(json["noiseRatio"], 0.25);

        let noise = mcp_call_noise("/tmp/ax", None, None).await.expect("noise");
        assert_eq!(noise.calls, 1);
        assert_eq!(noise.average, Some(0.25));
    }

    #[tokio::test]
    async fn older_rows_show_their_prompt_and_follow_up_from_the_previews() {
        let _env = UsageDbEnv::new().await;
        let pool = open_pool().await.unwrap();
        // Rows as ax wrote them before it stored a prompt or an origin.
        for (request, response) in [
            (
                "preflight --prompt admin polish: rows and links --session axs_1",
                "<ax_model_pending job=\"pf_7a33fb711537\"/>",
            ),
            ("explore --query unrelated", "graph answer"),
            (
                "preflight --model-job pf_7a33fb711537 --skip",
                "# Ax context",
            ),
        ] {
            let tool = if request.starts_with("explore") {
                "ax_explore"
            } else {
                "ax_preflight"
            };
            sqlx::query(
                "INSERT INTO mcp_call_log (tool, project, response_chars, response_tokens_est, ok,
                 created_at, transport, request_preview, response_preview)
                 VALUES (?, '/tmp/ax', 1, 1, 1, 1, 'cli', ?, ?)",
            )
            .bind(tool)
            .bind(request)
            .bind(response)
            .execute(&pool)
            .await
            .unwrap();
        }
        let calls = recent_mcp_calls("/tmp/ax", None, None, None, None)
            .await
            .expect("calls");
        let (follow_up, origin) = (&calls[0], &calls[2]);
        assert_eq!(
            origin.prompt.as_deref(),
            Some("admin polish: rows and links")
        );
        assert_eq!(origin.follow_ups, [follow_up.id]);
        assert_eq!(follow_up.prompt, None);
        assert_eq!(follow_up.origin_call_id, Some(origin.id));
        assert_eq!(
            follow_up.origin_prompt.as_deref(),
            Some("admin polish: rows and links")
        );
        assert_eq!(calls[1].prompt, None);
        // One call alone links the same way.
        let one = mcp_call_entry("/tmp/ax", follow_up.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(one.origin_call_id, Some(origin.id));
        // Nothing was written back.
        let stored: Option<i64> =
            sqlx::query_scalar("SELECT origin_call_id FROM mcp_call_log WHERE id = ?")
                .bind(follow_up.id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(stored, None);
    }

    #[tokio::test]
    async fn savings_insert_reports_a_database_that_cannot_be_opened() {
        let tmp = tempfile::tempdir().unwrap();
        let parent = tmp.path().join("not-a-dir");
        std::fs::write(&parent, b"not a directory").unwrap();
        let _env = UsageDbEnv::at(parent.join("usage.db")).await;
        let result = record_mcp_call(sample_record()).await;
        let err = result.expect_err("a file is not a directory for the usage database");
        assert!(!err.is_empty(), "{err}");
    }

    const IMPORT_LINE: &str = r#"{"timestamp":"2026-10-03T12:00:00Z","role":"assistant","message":{"id":"m1","role":"assistant","content":[{"type":"tool_use","name":"Read","input":{}}],"usage":{"input_tokens":10,"output_tokens":1}}}"#;

    async fn usage_event_projects(pool: &sqlx::SqlitePool) -> Vec<Option<String>> {
        sqlx::query_scalar("SELECT project FROM agent_usage_event ORDER BY session_id")
            .fetch_all(pool)
            .await
            .unwrap()
    }

    // A6
    #[test]
    fn claude_transcripts_follow_claude_config_dir() {
        let home = Some(PathBuf::from("/home/me"));
        assert_eq!(
            claude_projects_dir_from(None, home.clone()),
            Some(PathBuf::from("/home/me/.claude/projects"))
        );
        assert_eq!(
            claude_projects_dir_from(Some(PathBuf::from("/data/claude")), home.clone()),
            Some(PathBuf::from("/data/claude/projects"))
        );
        // An empty variable is no folder.
        assert_eq!(
            claude_projects_dir_from(Some(PathBuf::new()), home),
            Some(PathBuf::from("/home/me/.claude/projects"))
        );
        assert_eq!(claude_projects_dir_from(None, None), None);
    }

    #[tokio::test]
    async fn a_failed_event_write_is_retried_on_the_next_import() {
        let _env = UsageDbEnv::new().await;
        let pool = open_pool().await.expect("pool");
        let tmp = tempfile::tempdir().unwrap();
        let claude = tmp.path().join("claude/-p-app/sess-1.jsonl");
        std::fs::create_dir_all(claude.parent().unwrap()).unwrap();
        std::fs::write(&claude, format!("{IMPORT_LINE}\n")).unwrap();
        // The per-turn event write fails, as on a busy database or a full disk.
        sqlx::query(
            "CREATE TRIGGER fail_usage_event BEFORE INSERT ON agent_usage_event
             BEGIN SELECT RAISE(ABORT, 'disk full'); END",
        )
        .execute(&pool)
        .await
        .unwrap();
        assert!(import_claude_file(&claude, &[]).await.is_err());
        sqlx::query("DROP TRIGGER fail_usage_event")
            .execute(&pool)
            .await
            .unwrap();
        // The unchanged file is imported again, events included.
        assert!(import_claude_file(&claude, &[]).await.unwrap());
        assert_eq!(usage_event_projects(&pool).await.len(), 1);
    }

    #[tokio::test]
    async fn a_session_imported_before_usage_events_gets_them_backfilled() {
        let _env = UsageDbEnv::new().await;
        let pool = open_pool().await.expect("pool");
        let tmp = tempfile::tempdir().unwrap();
        let claude = tmp.path().join("claude/-p-app/sess-1.jsonl");
        std::fs::create_dir_all(claude.parent().unwrap()).unwrap();
        std::fs::write(&claude, format!("{IMPORT_LINE}\n")).unwrap();
        assert!(import_claude_file(&claude, &[]).await.unwrap());
        // A version without per-turn events stored the session row and its
        // mtime but no event rows.
        sqlx::query("DELETE FROM agent_usage_event")
            .execute(&pool)
            .await
            .unwrap();
        // The unchanged file is imported once more to backfill its events.
        assert!(import_claude_file(&claude, &[]).await.unwrap());
        assert_eq!(usage_event_projects(&pool).await.len(), 1);
        // With the events in place, the unchanged file is skipped again.
        assert!(!import_claude_file(&claude, &[]).await.unwrap());
    }

    #[tokio::test]
    async fn an_unchanged_cursor_transcript_with_state_tokens_is_imported_once() {
        let _env = UsageDbEnv::new().await;
        let pool = open_pool().await.expect("pool");
        // state.vscdb gives the session input tokens; the transcript has no
        // usage lines, so the import stores no usage events for it.
        let state_row = crate::cursor_state::ComposerStateRow {
            session_id: "chat-1".to_string(),
            model: Some("composer-2.5-fast".to_string()),
            input_tokens: Some(126_877),
            started_at: Some(1_000),
            ended_at: Some(2_000),
        };
        crate::cursor_state::upsert_composer_state_row(&pool, &state_row)
            .await
            .expect("state");
        let tmp = tempfile::tempdir().unwrap();
        let cursor = tmp
            .path()
            .join("cursor/p-app/agent-transcripts/chat-1/chat-1.jsonl");
        std::fs::create_dir_all(cursor.parent().unwrap()).unwrap();
        let line = r#"{"role":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","name":"Read","input":{}}]}}"#;
        std::fs::write(&cursor, format!("{line}\n")).unwrap();
        assert!(import_cursor_file(&cursor, &[]).await.unwrap());
        // The second import of the unchanged file is skipped.
        assert!(!import_cursor_file(&cursor, &[]).await.unwrap());
        assert!(!import_cursor_file(&cursor, &[]).await.unwrap());
    }

    #[test]
    fn a_transcript_without_a_readable_mtime_is_never_skipped() {
        assert!(transcript_needs_import(None, None));
        assert!(transcript_needs_import(Some(5), None));
        assert!(transcript_needs_import(None, Some(5)));
        assert!(transcript_needs_import(Some(5), Some(6)));
        assert!(!transcript_needs_import(Some(5), Some(5)));
        assert!(!transcript_needs_import(Some(5), Some(4)));
    }

    #[tokio::test]
    async fn an_unchanged_transcript_moves_to_a_project_found_later() {
        let _env = UsageDbEnv::new().await;
        let pool = open_pool().await.expect("pool");
        let tmp = tempfile::tempdir().unwrap();
        let claude = tmp.path().join("claude/-Users-me-later/sess-1.jsonl");
        std::fs::create_dir_all(claude.parent().unwrap()).unwrap();
        std::fs::write(&claude, format!("{IMPORT_LINE}\n")).unwrap();
        assert!(import_claude_file(&claude, &[]).await.unwrap());
        assert_eq!(
            usage_event_projects(&pool).await,
            vec![Some("-Users-me-later".to_string())]
        );
        // The project path becomes known after the first import.
        let roots = vec!["/Users/me/later".to_string()];
        import_claude_file(&claude, &roots).await.unwrap();
        assert_eq!(
            usage_event_projects(&pool).await,
            vec![Some("/Users/me/later".to_string())]
        );
    }

    #[tokio::test]
    async fn imported_transcripts_store_the_project_path() {
        let _env = UsageDbEnv::new().await;
        let pool = open_pool().await.expect("pool");
        let project = "/Users/me/work/my_app";
        sqlx::query("INSERT INTO mcp_call_log(tool,project,response_chars,response_tokens_est,ok,created_at) VALUES ('ax_node',?,1,1,1,1)")
            .bind(project)
            .execute(&pool)
            .await
            .unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let line = r#"{"timestamp":"2026-10-03T12:00:00Z","role":"assistant","message":{"id":"m1","role":"assistant","content":[{"type":"tool_use","name":"Read","input":{}}],"usage":{"input_tokens":10,"output_tokens":1}}}"#;
        let cursor = tmp
            .path()
            .join("cursor/users-me-work-my-app/agent-transcripts/chat-1/chat-1.jsonl");
        let unknown = tmp
            .path()
            .join("cursor/other-place/agent-transcripts/chat-2/chat-2.jsonl");
        let claude = tmp.path().join("claude/-Users-me-work-my-app/sess-1.jsonl");
        for f in [&cursor, &unknown, &claude] {
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, format!("{line}\n")).unwrap();
        }
        let roots = known_project_roots().await;
        assert!(import_cursor_file(&cursor, &roots).await.unwrap());
        assert!(import_cursor_file(&unknown, &roots).await.unwrap());
        assert!(import_claude_file(&claude, &roots).await.unwrap());
        // A second import of unchanged files reads and writes nothing.
        let marker = "UPDATE agent_session_log SET read_calls = 99";
        sqlx::query(marker).execute(&pool).await.unwrap();
        assert!(!import_cursor_file(&cursor, &roots).await.unwrap());
        assert!(!import_claude_file(&claude, &roots).await.unwrap());
        let untouched: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM agent_session_log WHERE read_calls = 99")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(untouched, 3, "an unchanged transcript was re-imported");
        let rows: Vec<(String, String, Option<String>)> = sqlx::query_as(
            "SELECT agent, session_id, project FROM agent_usage_event ORDER BY agent, session_id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            rows,
            vec![
                ("claude".into(), "sess-1".into(), Some(project.into())),
                ("cursor".into(), "chat-1".into(), Some(project.into())),
                ("cursor".into(), "chat-2".into(), Some("other-place".into())),
            ]
        );
    }

    #[tokio::test]
    async fn overlapping_sessions_do_not_share_mcp_calls() {
        let _env = UsageDbEnv::new().await;
        let pool = open_pool().await.expect("pool");
        let now = chrono::Utc::now().timestamp_millis();
        let hour = 3_600_000;
        // Session a (project /p/a) runs for two hours; session b (project /p/b)
        // starts later and overlaps it.
        for (agent, id, start, end, project) in [
            ("cursor", "a", now - 2 * hour, now, "/p/a"),
            ("claude", "b", now - hour, now, "/p/b"),
        ] {
            sqlx::query("INSERT INTO agent_session_log(agent,session_id,source_mtime,started_at,ended_at,model) VALUES (?,?,?,?,?,'m')")
                .bind(agent).bind(id).bind(end).bind(start).bind(end)
                .execute(&pool).await.unwrap();
            sqlx::query("INSERT INTO agent_usage_event(agent,session_id,turn_id,project,confidence,created_at) VALUES (?,?,'0',?,'estimated',?)")
                .bind(agent).bind(id).bind(project).bind(start)
                .execute(&pool).await.unwrap();
        }
        for (at, project, saved) in [
            (now - 90 * 60_000, Some("/p/a"), 100), // only a is open
            (now - 30 * 60_000, Some("/p/a"), 10),  // both open, a's project
            (now - 20 * 60_000, Some("/p/b"), 1),   // both open, b's project
            (now - 10 * 60_000, None, 1000),        // both open, unknown project
        ] {
            sqlx::query("INSERT INTO mcp_call_log(tool,project,response_chars,response_tokens_est,ok,created_at,savings_eligible,tokens_saved_est) VALUES ('ax_node',?,1,1,1,?,1,?)")
                .bind(project).bind(at).bind(saved)
                .execute(&pool).await.unwrap();
        }
        let summary = query_savings_summary(&SavingsQuery {
            period: UsagePeriod::Week,
            from: None,
            to: None,
        })
        .await
        .expect("summary");
        let by_id = |id: &str| {
            summary
                .agent_sessions
                .iter()
                .find(|s| s.session_id == id)
                .map(|s| (s.mcp_calls_in_window, s.tokens_saved_in_window))
                .unwrap()
        };
        assert_eq!(by_id("a"), (2, 110));
        // The unknown-project call goes to the most recently started session.
        assert_eq!(by_id("b"), (2, 1001));
        let by_model: i64 = summary.by_model.iter().map(|r| r.tokens_saved_est).sum();
        assert_eq!(by_model, summary.tokens_saved_est);
    }

    #[tokio::test]
    async fn a_session_that_started_before_the_period_still_owns_its_calls() {
        let _env = UsageDbEnv::new().await;
        let pool = open_pool().await.expect("pool");
        let now = chrono::Utc::now().timestamp_millis();
        let hour = 3_600_000;
        let day = 24 * hour;
        // "early" started before the week and overlaps "late"; "ancient" is
        // long over and overlaps nothing in the period.
        for (agent, id, start, end, project) in [
            ("cursor", "early", now - 8 * day, now - hour, "/p/early"),
            ("claude", "late", now - 2 * hour, now, "/p/late"),
            (
                "claude",
                "ancient",
                now - 30 * day,
                now - 29 * day,
                "/p/early",
            ),
        ] {
            sqlx::query("INSERT INTO agent_session_log(agent,session_id,source_mtime,started_at,ended_at,model) VALUES (?,?,?,?,?,'m')")
                .bind(agent).bind(id).bind(end).bind(start).bind(end)
                .execute(&pool).await.unwrap();
            sqlx::query("INSERT INTO agent_usage_event(agent,session_id,turn_id,project,confidence,created_at) VALUES (?,?,'0',?,'estimated',?)")
                .bind(agent).bind(id).bind(project).bind(start)
                .execute(&pool).await.unwrap();
        }
        for (at, project, saved) in [
            (now - 90 * 60_000, "/p/early", 100), // both open, early's project
            (now - 30 * 60_000, "/p/late", 7),    // only late is open
        ] {
            sqlx::query("INSERT INTO mcp_call_log(tool,project,response_chars,response_tokens_est,ok,created_at,savings_eligible,tokens_saved_est) VALUES ('ax_node',?,1,1,1,?,1,?)")
                .bind(project).bind(at).bind(saved)
                .execute(&pool).await.unwrap();
        }
        let summary = query_savings_summary(&SavingsQuery {
            period: UsagePeriod::Week,
            from: None,
            to: None,
        })
        .await
        .expect("summary");
        let late = summary
            .agent_sessions
            .iter()
            .find(|s| s.session_id == "late")
            .map(|s| (s.mcp_calls_in_window, s.tokens_saved_in_window))
            .unwrap();
        assert_eq!(late, (1, 7));
        assert!(summary
            .agent_sessions
            .iter()
            .all(|s| s.session_id == "late"));
    }
}

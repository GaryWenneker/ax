//! Plan limits according to Claude, as Claude Code reports them to its status
//! line command (`ax statusline`), kept as snapshots in usage.db.
//!
//! Claude Code pipes a JSON object to the status line command after each
//! response. When the account has a plan with limits it holds
//! `rate_limits.<window>` with `used_percentage` (0..100) and `resets_at`
//! (Unix seconds). Claude Code 2.1.278 was seen sending `seven_day` only; every
//! other window it sends (`five_hour`, a per-model week) is kept the same way,
//! under its own key. Nothing here estimates a limit: every percentage shown is
//! one Claude Code sent.

use std::collections::{BTreeMap, HashMap};
use std::io::BufRead;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqlitePool;

use crate::store::open_pool;

/// A snapshot is stored when a value changed, and at least this often.
pub const WRITE_EVERY_MS: i64 = 60 * 60 * 1000;

const WEEK_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// One rate-limit window as Claude Code sent it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitWindow {
    /// The key under `rate_limits` (`seven_day`, `five_hour`, …).
    pub window: String,
    pub used_percentage: f64,
    /// When the window resets, Unix milliseconds.
    pub resets_at_ms: Option<i64>,
}

/// The fields of the status line input ax uses.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusInput {
    pub session_id: Option<String>,
    pub model_id: Option<String>,
    pub model_name: Option<String>,
    pub claude_version: Option<String>,
    pub cwd: Option<String>,
    /// `context_window.used_percentage`.
    pub context_percentage: Option<f64>,
    pub windows: Vec<LimitWindow>,
}

fn str_at(value: &Value, path: &[&str]) -> Option<String> {
    let mut v = value;
    for key in path {
        v = v.get(key)?;
    }
    v.as_str().map(str::to_string).filter(|s| !s.is_empty())
}

/// Read the status line input. Unknown fields are ignored; a window without a
/// numeric `used_percentage` is left out.
pub fn parse_status_input(value: &Value) -> StatusInput {
    let mut windows: Vec<LimitWindow> = value
        .get("rate_limits")
        .and_then(Value::as_object)
        .map(|limits| {
            limits
                .iter()
                .filter_map(|(key, w)| {
                    let used = w.get("used_percentage")?.as_f64()?;
                    let resets = w.get("resets_at").and_then(|r| {
                        r.as_i64()
                            .or_else(|| r.as_f64().map(|f| f as i64))
                            .or_else(|| {
                                r.as_str().and_then(|s| {
                                    chrono::DateTime::parse_from_rfc3339(s)
                                        .ok()
                                        .map(|t| t.timestamp())
                                })
                            })
                    });
                    Some(LimitWindow {
                        window: key.clone(),
                        used_percentage: used,
                        // Seconds; a value already in milliseconds is kept.
                        resets_at_ms: resets
                            .map(|r| if r > 100_000_000_000 { r } else { r * 1000 }),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    windows.sort_by_key(|w| window_order(&w.window));
    StatusInput {
        session_id: str_at(value, &["session_id"]),
        model_id: str_at(value, &["model", "id"]),
        model_name: str_at(value, &["model", "display_name"]),
        claude_version: str_at(value, &["version"]),
        cwd: str_at(value, &["workspace", "current_dir"]).or_else(|| str_at(value, &["cwd"])),
        context_percentage: value
            .get("context_window")
            .and_then(|c| c.get("used_percentage"))
            .and_then(Value::as_f64),
        windows,
    }
}

fn window_order(window: &str) -> (u8, String) {
    let rank = match window {
        "five_hour" => 0,
        "seven_day" => 1,
        w if w.starts_with("seven_day_") => 2,
        _ => 3,
    };
    (rank, window.to_string())
}

/// A short human label for a window key: `five_hour` → "5h", `seven_day` →
/// "Week", `seven_day_opus` → "Week · Opus"; any other key is shown as sent.
pub fn window_label(window: &str) -> String {
    fn title(word: &str) -> String {
        word.split('_')
            .filter(|w| !w.is_empty())
            .map(|w| {
                let mut c = w.chars();
                c.next()
                    .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
    match window {
        "five_hour" => "5h".into(),
        "seven_day" => "Week".into(),
        w => match w.strip_prefix("seven_day_") {
            Some(model) => format!("Week · {}", title(model)),
            None => title(w),
        },
    }
}

fn fmt_pct(p: f64) -> String {
    if (p - p.round()).abs() < 0.05 {
        format!("{}%", p.round() as i64)
    } else {
        format!("{p:.1}%")
    }
}

/// "15:00" today, "Wed 15:00" later, in local time.
fn short_reset(at_ms: i64, now_ms: i64) -> String {
    use chrono::TimeZone;
    let Some(at) = chrono::Local.timestamp_millis_opt(at_ms).single() else {
        return String::new();
    };
    let now = chrono::Local
        .timestamp_millis_opt(now_ms)
        .single()
        .unwrap_or_else(chrono::Local::now);
    if at.date_naive() == now.date_naive() {
        at.format("%H:%M").to_string()
    } else {
        at.format("%a %H:%M").to_string()
    }
}

/// The status line ax prints: model, context, and each limit window Claude
/// Code sent, with when it resets. A value Claude Code did not send is left out.
pub fn render_line(input: &StatusInput, now_ms: i64) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(model) = input.model_name.as_ref().or(input.model_id.as_ref()) {
        parts.push(model.clone());
    }
    if let Some(ctx) = input.context_percentage {
        parts.push(format!("ctx {}", fmt_pct(ctx)));
    }
    for w in &input.windows {
        let label = match w.window.as_str() {
            "seven_day" => "week".to_string(),
            other => window_label(other),
        };
        let mut part = format!("{label} {}", fmt_pct(w.used_percentage));
        if let Some(at) = w.resets_at_ms.filter(|at| *at > now_ms) {
            part.push_str(&format!(" (resets {})", short_reset(at, now_ms)));
        }
        parts.push(part);
    }
    parts.join(" · ")
}

/// What the last written snapshot held, so most status line runs skip the database.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThrottleState {
    pub key: String,
    pub written_at_ms: i64,
}

/// The values a snapshot is compared on: every window's percentage and reset, and the model.
pub fn throttle_key(input: &StatusInput) -> String {
    let mut key = input.model_id.clone().unwrap_or_default();
    for w in &input.windows {
        key.push_str(&format!(
            "|{}={:.2}@{}",
            w.window,
            w.used_percentage,
            w.resets_at_ms.unwrap_or(0)
        ));
    }
    key
}

/// Whether to store a snapshot now: there are windows, and a value changed or
/// the last write is an hour old.
pub fn should_write(previous: Option<&ThrottleState>, input: &StatusInput, now_ms: i64) -> bool {
    if input.windows.is_empty() {
        return false;
    }
    match previous {
        None => true,
        Some(prev) => {
            prev.key != throttle_key(input) || now_ms - prev.written_at_ms >= WRITE_EVERY_MS
        }
    }
}

/// `statusline-state.json` next to usage.db.
pub fn throttle_path() -> PathBuf {
    let db = crate::store::usage_db_path();
    db.parent().map_or_else(
        || PathBuf::from("statusline-state.json"),
        |d| d.join("statusline-state.json"),
    )
}

pub fn load_throttle(path: &Path) -> Option<ThrottleState> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
}

pub fn save_throttle(path: &Path, state: &ThrottleState) {
    if let Ok(body) = serde_json::to_string(state) {
        let _ = ax_utils::atomic_write(path, body.as_bytes());
    }
}

/// Store one snapshot: a row per window.
pub async fn record_with(
    pool: &SqlitePool,
    input: &StatusInput,
    now_ms: i64,
) -> Result<(), String> {
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    for w in &input.windows {
        sqlx::query(
            "INSERT INTO claude_plan_limit (captured_at_ms, window, used_percentage, resets_at_ms,
                 session_id, model_id, model_name, claude_version, context_percentage)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(now_ms)
        .bind(&w.window)
        .bind(w.used_percentage)
        .bind(w.resets_at_ms)
        .bind(&input.session_id)
        .bind(&input.model_id)
        .bind(&input.model_name)
        .bind(&input.claude_version)
        .bind(input.context_percentage)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    }
    tx.commit().await.map_err(|e| e.to_string())
}

/// Store a snapshot when [`should_write`] says so; the throttle state file is
/// updated after a write. Returns whether it wrote.
pub async fn record_throttled(input: &StatusInput, now_ms: i64) -> Result<bool, String> {
    let path = throttle_path();
    let previous = load_throttle(&path);
    if !should_write(previous.as_ref(), input, now_ms) {
        return Ok(false);
    }
    let pool = open_pool().await.map_err(|e| e.to_string())?;
    record_with(&pool, input, now_ms).await?;
    save_throttle(
        &path,
        &ThrottleState {
            key: throttle_key(input),
            written_at_ms: now_ms,
        },
    );
    Ok(true)
}

/// A history range: `24h`, `7d`, `30d`, `90d`, `365d` or `all`.
pub fn range_ms(range: &str) -> Result<Option<i64>, String> {
    let r = range.trim();
    if r.is_empty() {
        return Ok(Some(30 * 24 * 3_600_000));
    }
    if r == "all" {
        return Ok(None);
    }
    let (num, unit) = r.split_at(r.len() - 1);
    let n: i64 = num
        .parse()
        .map_err(|_| format!("range {range:?} is not like 24h, 7d, 30d, 90d or all"))?;
    match unit {
        "h" => Ok(Some(n * 3_600_000)),
        "d" => Ok(Some(n * 24 * 3_600_000)),
        _ => Err(format!(
            "range {range:?} is not like 24h, 7d, 30d, 90d or all"
        )),
    }
}

#[derive(sqlx::FromRow)]
struct Row {
    captured_at_ms: i64,
    window: String,
    used_percentage: f64,
    resets_at_ms: Option<i64>,
    session_id: Option<String>,
    model_name: Option<String>,
    claude_version: Option<String>,
}

/// Plan limits over `range`: the latest reading of each window, its history,
/// the resets in the range, the same week in ax's own transcript tokens, and
/// the threads (sessions) by token share.
pub async fn limits_report(range: &str, now_ms: i64) -> Result<Value, String> {
    let pool = open_pool().await.map_err(|e| e.to_string())?;
    limits_report_with(&pool, range, now_ms).await
}

pub async fn limits_report_with(
    pool: &SqlitePool,
    range: &str,
    now_ms: i64,
) -> Result<Value, String> {
    let span = range_ms(range)?;
    let since = span.map_or(0, |s| now_ms - s);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT captured_at_ms, window, used_percentage, resets_at_ms, session_id, model_name, claude_version
         FROM claude_plan_limit WHERE captured_at_ms >= ? ORDER BY captured_at_ms",
    )
    .bind(since)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    // The latest reading may be older than the range.
    let latest: Vec<Row> = sqlx::query_as(
        "SELECT l.captured_at_ms, l.window, l.used_percentage, l.resets_at_ms, l.session_id, l.model_name, l.claude_version
         FROM claude_plan_limit l
         WHERE l.id = (SELECT id FROM claude_plan_limit x WHERE x.window = l.window
                       ORDER BY captured_at_ms DESC, id DESC LIMIT 1)",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;

    let mut history: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let mut resets: BTreeMap<String, Vec<i64>> = BTreeMap::new();
    let mut last_reset: HashMap<String, i64> = HashMap::new();
    for row in &rows {
        history.entry(row.window.clone()).or_default().push(json!({
            "at": row.captured_at_ms,
            "usedPercentage": row.used_percentage,
            "resetsAt": row.resets_at_ms,
        }));
        // A new reset time means the window before it reset at its own reset time.
        if let Some(at) = row.resets_at_ms {
            match last_reset.insert(row.window.clone(), at) {
                Some(prev) if prev != at && prev <= now_ms => {
                    resets.entry(row.window.clone()).or_default().push(prev);
                }
                _ => {}
            }
        }
    }
    let mut latest = latest;
    latest.sort_by_key(|r| window_order(&r.window));
    let current: Vec<Value> = latest
        .iter()
        .map(|r| {
            let passed = r.resets_at_ms.is_some_and(|at| at <= now_ms);
            json!({
                "window": r.window,
                "label": window_label(&r.window),
                "usedPercentage": r.used_percentage,
                "resetsAt": r.resets_at_ms,
                "capturedAt": r.captured_at_ms,
                "sessionId": r.session_id,
                // ax asked Claude itself, or Claude Code's status line sent it.
                "source": if r.session_id.as_deref() == Some(crate::vendor_quota::CLAUDE_SOURCE) { "claude-api" } else { "statusline" },
                "model": r.model_name,
                "claudeVersion": r.claude_version,
                // The window reset after this reading: Claude Code has not sent a new one yet.
                "resetPassed": passed,
            })
        })
        .collect();

    let week = latest.iter().find(|r| r.window == "seven_day");
    let (from, to, basis) = match week.and_then(|w| w.resets_at_ms) {
        Some(reset) if reset > now_ms => (reset - WEEK_MS, now_ms, "claude-week"),
        _ => (now_ms - WEEK_MS, now_ms, "last-7-days"),
    };
    let ax = ax_window_tokens(pool, from, to).await?;
    let seen_sessions: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT session_id FROM claude_plan_limit
         WHERE session_id IS NOT NULL AND session_id != ? AND captured_at_ms >= ? AND captured_at_ms <= ?",
    )
    .bind(crate::vendor_quota::CLAUDE_SOURCE)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut without_transcript = 0usize;
    for session in &seen_sessions {
        let known: Option<i64> = sqlx::query_scalar(
            "SELECT 1 FROM agent_usage_event WHERE agent = 'claude' AND (session_id = ? OR session_id LIKE ? || '/%') LIMIT 1",
        )
        .bind(session)
        .bind(session)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;
        if known.is_none() {
            without_transcript += 1;
        }
    }
    let threads = threads_with(pool, from, to, 10).await?;

    let text = limits_text(&current, &ax, now_ms);
    Ok(json!({
        "text": text,
        "range": if range.trim().is_empty() { "30d" } else { range.trim() },
        "snapshots": rows.len(),
        "current": current,
        "history": history,
        "resets": resets,
        "compare": {
            "from": from,
            "to": to,
            "basis": basis,
            "claude": week.map(|w| json!({
                "usedPercentage": w.used_percentage,
                "resetsAt": w.resets_at_ms,
                "capturedAt": w.captured_at_ms,
            })),
            "ax": ax,
            "statuslineSessions": seen_sessions.len(),
            "sessionsWithoutTranscript": without_transcript,
        },
        "threads": threads,
        "vendors": crate::vendor_quota::latest_vendor_quotas(pool).await.unwrap_or_else(|_| json!([])),
    }))
}

fn limits_text(current: &[Value], ax: &Value, now_ms: i64) -> String {
    let mut out = String::from("PLAN LIMITS (according to Claude Code)\n");
    if current.is_empty() {
        out.push_str("No readings yet. Claude Code sends them to `ax statusline` after each response (ax statusline install).\n");
    }
    for c in current {
        let pct = c["usedPercentage"].as_f64().unwrap_or(0.0);
        let mut line = format!("{}: {}", c["label"].as_str().unwrap_or(""), fmt_pct(pct));
        if let Some(at) = c["resetsAt"].as_i64() {
            if at > now_ms {
                line.push_str(&format!(", resets {}", short_reset(at, now_ms)));
            } else {
                line.push_str(", reset since this reading");
            }
        }
        out.push_str(&line);
        out.push('\n');
    }
    let total = ax["tokens"].as_i64().unwrap_or(0);
    let no_cache = ax["tokensWithoutCacheRead"].as_i64().unwrap_or(0);
    out.push_str(&format!(
        "ax saw in the same window: {} tokens ({} without cache reads) in {} model calls.\n",
        total,
        no_cache,
        ax["calls"].as_i64().unwrap_or(0)
    ));
    out
}

async fn ax_window_tokens(pool: &SqlitePool, from: i64, to: i64) -> Result<Value, String> {
    let row: (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT COUNT(*), COALESCE(SUM(input_tokens),0), COALESCE(SUM(output_tokens),0),
                COALESCE(SUM(cache_read_tokens),0), COALESCE(SUM(cache_write_tokens),0)
         FROM agent_usage_event WHERE agent = 'claude' AND created_at >= ? AND created_at <= ?",
    )
    .bind(from)
    .bind(to)
    .fetch_one(pool)
    .await
    .map_err(|e| e.to_string())?;
    let (calls, input, output, cache_read, cache_write) = row;
    Ok(json!({
        "calls": calls,
        "input": input,
        "output": output,
        "cacheRead": cache_read,
        "cacheWrite": cache_write,
        "tokens": input + output + cache_read + cache_write,
        "tokensWithoutCacheRead": input + output + cache_write,
    }))
}

/// Claude Code sessions in `[from, to]` by tokens (subagents count toward the
/// session that started them), the top `limit` with a title.
pub async fn threads_with(
    pool: &SqlitePool,
    from: i64,
    to: i64,
    limit: usize,
) -> Result<Value, String> {
    let rows: Vec<(String, i64, i64, i64, Option<String>)> = sqlx::query_as(
        "SELECT CASE WHEN instr(session_id, '/') > 0 THEN substr(session_id, 1, instr(session_id, '/') - 1) ELSE session_id END AS thread,
                SUM(COALESCE(input_tokens,0) + COALESCE(output_tokens,0) + COALESCE(cache_read_tokens,0) + COALESCE(cache_write_tokens,0)) AS tokens,
                COUNT(*) AS calls,
                MAX(created_at) AS last_at,
                MAX(project) AS project
         FROM agent_usage_event
         WHERE agent = 'claude' AND created_at >= ? AND created_at <= ?
         GROUP BY thread ORDER BY tokens DESC",
    )
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let total: i64 = rows.iter().map(|r| r.1).sum();
    let mut top = Vec::new();
    for (thread, tokens, calls, last_at, project) in rows.iter().take(limit) {
        let (title, source) = match thread_title(pool, thread).await {
            Some((t, s)) => (Some(t), Some(s)),
            None => (None, None),
        };
        top.push(json!({
            "sessionId": thread,
            "title": title,
            "titleSource": source,
            "tokens": tokens,
            "calls": calls,
            "lastAt": last_at,
            "project": project,
            "share": if total > 0 { *tokens as f64 / total as f64 } else { 0.0 },
        }));
    }
    let rest: i64 = rows.iter().skip(limit).map(|r| r.1).sum();
    Ok(json!({
        "from": from,
        "to": to,
        "total": total,
        "count": rows.len(),
        "top": top,
        "otherThreads": rows.len().saturating_sub(limit),
        "otherTokens": rest,
    }))
}

type TitleCache = HashMap<PathBuf, (u64, std::time::SystemTime, Option<String>)>;

fn title_cache() -> &'static std::sync::Mutex<TitleCache> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<TitleCache>> = std::sync::OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// The title Claude Code gave a transcript: the last `custom-title` (set by
/// the user) or else the last `ai-title`.
pub fn transcript_title(text: impl BufRead) -> Option<String> {
    let mut custom = None;
    let mut ai = None;
    for line in text.lines().map_while(Result::ok) {
        if !line.contains("-title\"") {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        match v.get("type").and_then(Value::as_str) {
            Some("custom-title") => {
                custom = v
                    .get("customTitle")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or(custom)
            }
            Some("ai-title") => {
                ai = v
                    .get("aiTitle")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or(ai)
            }
            _ => {}
        }
    }
    custom
        .or(ai)
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
}

fn transcript_file(session: &str) -> Option<PathBuf> {
    if session.is_empty() || session.contains(['/', '\\', '.']) {
        return None;
    }
    let dir = crate::chat_import::claude_transcripts_dir()?;
    let name = format!("{session}.jsonl");
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path().join(&name))
        .find(|p| p.is_file())
}

fn cached_transcript_title(session: &str) -> Option<String> {
    let path = transcript_file(session)?;
    let meta = std::fs::metadata(&path).ok()?;
    let (len, modified) = (meta.len(), meta.modified().ok()?);
    if let Ok(cache) = title_cache().lock() {
        if let Some((l, m, title)) = cache.get(&path) {
            if *l == len && *m == modified {
                return title.clone();
            }
        }
    }
    let file = std::fs::File::open(&path).ok()?;
    let title = transcript_title(std::io::BufReader::new(file))
        .map(|t| crate::redact::redact_text(&t))
        .and_then(|t| crate::envelope::clean_title(&t, 80));
    if let Ok(mut cache) = title_cache().lock() {
        cache.insert(path, (len, modified, title.clone()));
    }
    title
}

/// A clean title for a Claude Code session: Claude Code's own title from the
/// transcript, else the title ax registered, else the first request; every
/// one without its envelope (`<relay>`, `<wake>`, …).
pub async fn thread_title(pool: &SqlitePool, session: &str) -> Option<(String, &'static str)> {
    if let Some(title) = cached_transcript_title(session) {
        return Some((title, "claude"));
    }
    let titles: Vec<Option<String>> = sqlx::query_scalar(
        "SELECT title FROM ax_session WHERE session_id = ? ORDER BY updated_at_ms DESC",
    )
    .bind(session)
    .fetch_all(pool)
    .await
    .ok()?;
    if let Some(t) = titles
        .iter()
        .flatten()
        .find_map(|t| crate::envelope::clean_title(t, 80))
    {
        return Some((t, "ax-session"));
    }
    let prompts: Vec<String> = sqlx::query_scalar(
        "SELECT prompt_summary FROM ax_session_turn WHERE session_id = ? ORDER BY started_at_ms LIMIT 20",
    )
    .bind(session)
    .fetch_all(pool)
    .await
    .ok()?;
    prompts
        .iter()
        .find_map(|p| crate::envelope::clean_title(p, 80))
        .map(|t| (t, "first-request"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A real status line input from Claude Code 2.1.278 (paths anonymised).
    pub(crate) const SAMPLE_2_1_278: &str =
        include_str!("../tests/fixtures/statusline-2.1.278.json");

    #[test]
    fn the_real_2_1_278_sample_parses() {
        let v: Value = serde_json::from_str(SAMPLE_2_1_278).unwrap();
        let input = parse_status_input(&v);
        assert_eq!(
            input.session_id.as_deref(),
            Some("4b1f2a60-d754-488e-a4eb-f0c3ba216993")
        );
        assert_eq!(input.model_id.as_deref(), Some("claude-haiku-4-5-20251001"));
        assert_eq!(input.model_name.as_deref(), Some("Haiku 4.5"));
        assert_eq!(input.claude_version.as_deref(), Some("2.1.278"));
        assert_eq!(input.context_percentage, Some(20.0));
        assert_eq!(
            input.windows,
            vec![LimitWindow {
                window: "seven_day".into(),
                used_percentage: 78.0,
                resets_at_ms: Some(1_797_429_600_000),
            }]
        );
    }

    #[test]
    fn every_window_is_kept_in_order_with_a_label() {
        let v = json!({ "rate_limits": {
            "seven_day_fable": { "used_percentage": 100, "resets_at": 1797429600 },
            "seven_day": { "used_percentage": 78.4, "resets_at": 1797429600 },
            "five_hour": { "used_percentage": 12, "resets_at": "2026-12-12T18:00:00Z" },
            "spend_limit": { "note": "no percentage" }
        }});
        let input = parse_status_input(&v);
        let keys: Vec<_> = input.windows.iter().map(|w| w.window.as_str()).collect();
        assert_eq!(keys, ["five_hour", "seven_day", "seven_day_fable"]);
        assert_eq!(input.windows[0].resets_at_ms, Some(1_797_098_400_000));
        assert_eq!(window_label("five_hour"), "5h");
        assert_eq!(window_label("seven_day"), "Week");
        assert_eq!(window_label("seven_day_fable"), "Week · Fable");
        assert_eq!(window_label("spend_limit"), "Spend Limit");
    }

    #[test]
    fn an_input_without_limits_has_no_windows_and_is_never_stored() {
        let input = parse_status_input(&json!({ "model": { "display_name": "Opus" } }));
        assert!(input.windows.is_empty());
        assert!(!should_write(None, &input, 0));
        let garbage = parse_status_input(&json!("not an object"));
        assert_eq!(garbage, StatusInput::default());
    }

    #[test]
    fn the_line_shows_only_what_claude_sent() {
        let v: Value = serde_json::from_str(SAMPLE_2_1_278).unwrap();
        let input = parse_status_input(&v);
        let line = render_line(&input, 1_797_088_680_000);
        assert!(
            line.starts_with("Haiku 4.5 · ctx 20% · week 78% (resets "),
            "{line}"
        );
        assert!(!line.contains("5h"), "no five-hour window was sent: {line}");
        // A reset that passed is not shown as upcoming.
        let late = render_line(&input, 1_797_429_600_001);
        assert!(late.ends_with("week 78%"), "{late}");
    }

    #[test]
    fn writes_are_throttled_to_changes_or_once_an_hour() {
        let v: Value = serde_json::from_str(SAMPLE_2_1_278).unwrap();
        let input = parse_status_input(&v);
        let t0 = 1_000_000_000_000;
        assert!(should_write(None, &input, t0));
        let state = ThrottleState {
            key: throttle_key(&input),
            written_at_ms: t0,
        };
        assert!(!should_write(Some(&state), &input, t0 + 60_000));
        assert!(!should_write(Some(&state), &input, t0 + WRITE_EVERY_MS - 1));
        assert!(should_write(Some(&state), &input, t0 + WRITE_EVERY_MS));
        let mut changed = input.clone();
        changed.windows[0].used_percentage = 79.0;
        assert!(should_write(Some(&state), &changed, t0 + 1));
        let mut reset = input.clone();
        reset.windows[0].resets_at_ms = Some(1);
        assert!(should_write(Some(&state), &reset, t0 + 1));
        // Another model is another snapshot.
        let mut model = input;
        model.model_id = Some("claude-fable".into());
        assert!(should_write(Some(&state), &model, t0 + 1));
    }

    #[test]
    fn ranges_parse() {
        assert_eq!(range_ms("24h").unwrap(), Some(86_400_000));
        assert_eq!(range_ms("7d").unwrap(), Some(7 * 86_400_000));
        assert_eq!(range_ms("").unwrap(), Some(30 * 86_400_000));
        assert_eq!(range_ms("all").unwrap(), None);
        assert!(range_ms("week").is_err());
    }

    #[test]
    fn the_title_is_the_users_title_else_claudes() {
        let text = concat!(
            "{\"type\":\"user\",\"message\":{\"content\":\"hi\"}}\n",
            "{\"type\":\"ai-title\",\"aiTitle\":\"Old title\"}\n",
            "{\"type\":\"ai-title\",\"aiTitle\":\"Release ax 2026.7.0\"}\n",
        );
        assert_eq!(
            transcript_title(text.as_bytes()).as_deref(),
            Some("Release ax 2026.7.0")
        );
        let custom =
            format!("{text}{{\"type\":\"custom-title\",\"customTitle\":\"My release\"}}\n");
        assert_eq!(
            transcript_title(custom.as_bytes()).as_deref(),
            Some("My release")
        );
        assert_eq!(transcript_title("{\"type\":\"user\"}".as_bytes()), None);
    }

    async fn pool() -> (tempfile::TempDir, SqlitePool) {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::store::open_pool_at(&dir.path().join("usage.db"))
            .await
            .unwrap();
        (dir, pool)
    }

    async fn usage(pool: &SqlitePool, session: &str, at: i64, input: i64, cache_read: i64) {
        sqlx::query(
            "INSERT INTO agent_usage_event (agent, session_id, turn_id, project, model, input_tokens, output_tokens,
                 cache_read_tokens, cache_write_tokens, confidence, created_at)
             VALUES ('claude', ?, ?, '/w/app', 'claude-opus', ?, 10, ?, 5, 'exact', ?)",
        )
        .bind(session)
        .bind(format!("t{at}"))
        .bind(input)
        .bind(cache_read)
        .bind(at)
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn the_report_has_history_resets_the_week_in_ax_tokens_and_threads() {
        let (_d, pool) = pool().await;
        let day = 86_400_000;
        let now = 1_797_088_680_000;
        let week_end = now + 3 * day;
        let mut input = parse_status_input(&json!({
            "session_id": "s-1",
            "model": { "id": "claude-opus", "display_name": "Opus" },
            "rate_limits": { "seven_day": { "used_percentage": 95, "resets_at": (now - 4 * day) / 1000 } }
        }));
        record_with(&pool, &input, now - 5 * day).await.unwrap();
        input.windows[0].used_percentage = 10.0;
        input.windows[0].resets_at_ms = Some(week_end);
        record_with(&pool, &input, now - 3 * day).await.unwrap();
        input.windows[0].used_percentage = 78.0;
        input.session_id = Some("s-cloud".into());
        record_with(&pool, &input, now - day).await.unwrap();
        // ax's transcripts: one inside the week, a subagent of it, one before it.
        usage(&pool, "s-1", now - 2 * day, 100, 1000).await;
        usage(&pool, "s-1/agent-a1", now - 2 * day + 1, 50, 500).await;
        usage(&pool, "s-2", now - day, 20, 0).await;
        usage(&pool, "s-old", week_end - 8 * day, 999, 999).await;
        sqlx::query("INSERT INTO ax_session (project_id, session_id, title, created_at_ms, updated_at_ms) VALUES ('p', 's-2', ?, 0, 0)")
            .bind("<wake reason=\"mention\">\n  <project id=\"c\" type=\"project\">\n    <message trigger=\"true\" from=\"human\">Fix the build</message>\n  </project>\n</wake>")
            .execute(&pool).await.unwrap();

        // A reading stored late (out of order) is history, not the latest.
        let mut late = input.clone();
        late.windows[0].used_percentage = 40.0;
        record_with(&pool, &late, now - 2 * day).await.unwrap();

        let report = limits_report_with(&pool, "30d", now).await.unwrap();
        assert_eq!(report["current"][0]["usedPercentage"], 78.0);
        assert_eq!(report["current"][0]["resetsAt"], week_end);
        assert_eq!(report["history"]["seven_day"].as_array().unwrap().len(), 4);
        assert_eq!(report["resets"]["seven_day"], json!([now - 4 * day]));
        let compare = &report["compare"];
        assert_eq!(compare["basis"], "claude-week");
        assert_eq!(compare["from"], week_end - WEEK_MS);
        assert_eq!(compare["claude"]["usedPercentage"], 78.0);
        assert_eq!(compare["ax"]["calls"], 3);
        assert_eq!(compare["ax"]["cacheRead"], 1500);
        assert_eq!(compare["ax"]["tokens"], 170 + 30 + 1500 + 15);
        assert_eq!(compare["ax"]["tokensWithoutCacheRead"], 170 + 30 + 15);
        assert_eq!(
            compare["sessionsWithoutTranscript"], 1,
            "s-cloud has no transcript"
        );
        let threads = &report["threads"];
        assert_eq!(threads["count"], 2);
        assert_eq!(threads["top"][0]["sessionId"], "s-1");
        assert_eq!(threads["top"][0]["tokens"], 150 + 20 + 1500 + 10);
        assert_eq!(threads["top"][1]["title"], "Fix the build");
        assert_eq!(threads["top"][1]["titleSource"], "ax-session");
        assert!(report["text"].as_str().unwrap().contains("Week: 78%"));
    }

    #[tokio::test]
    async fn without_readings_the_report_says_so_and_uses_the_last_seven_days() {
        let (_d, pool) = pool().await;
        let report = limits_report_with(&pool, "7d", 1_797_088_680_000)
            .await
            .unwrap();
        assert_eq!(report["current"], json!([]));
        assert_eq!(report["compare"]["basis"], "last-7-days");
        assert!(report["compare"]["claude"].is_null());
        assert!(report["text"].as_str().unwrap().contains("No readings yet"));
    }
}

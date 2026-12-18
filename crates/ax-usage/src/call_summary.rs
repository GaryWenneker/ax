//! The Usage page's figures for one period of the call log, computed over
//! every call of that period in `mcp_call_log`.
//!
//! The page used to load the latest 500 calls and add them up in the browser,
//! so "7 days" covered a day and a half on a busy machine and said "0 tokens
//! saved" while the week held three graph answers that saved 174k tokens.
//!
//! Formulas, per call `c` that is not internal (an ax part's own call):
//! - `saved(c)` = `tokens_saved_est` when stored, else
//!   `counterfactual_tokens_est - response_tokens_est`; never below 0.
//! - `c` counts toward savings when `savings_eligible` or `saved(c) > 0`.
//! - `without_ax(c)` = `counterfactual_tokens_est`, else `response + saved(c)`.
//!
//! Period totals sum those over the counting calls; `percentSaved` is
//! `saved / withoutAx`; `savedPerCall` is `saved / countingCalls`; the median
//! is over the calls with `saved(c) > 0`; `callsThatSave` is that number of
//! calls over all non-internal calls of the period.
//!
//! The breakdowns split the same counting calls, so each one adds up to the
//! period totals: by kind (`files`: the answer replaced reading files, `cache`:
//! a repeated graph call answered from the chat cache, `nomatch`: a lookup that
//! found nothing, `answer`: any other graph answer that named no files; the
//! last two save nothing, because no file would have been read), by transport (MCP or CLI), by agent (from the session the
//! call joined; `unknown` when the call carries no session) and by session.
//! `flow` separates the directions: inbound is what ax's answers put into the
//! agent's context (sent, and without ax); outbound is what the agent wrote to
//! ask (the request, counted where the call log keeps it).

use serde::Serialize;

use crate::store::open_pool;

/// Which calls a summary covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallScope {
    /// The latest `n` calls that are not internal.
    Latest(i64),
    /// Every call at or after this Unix ms.
    Since(i64),
    /// Every call at or after the first Unix ms and before the second.
    Between(i64, i64),
}

/// One row of the call log, as far as the summary needs it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CallRow {
    pub id: i64,
    pub at: i64,
    pub tool: String,
    pub ok: bool,
    pub duration_ms: Option<i64>,
    pub response_tokens: i64,
    pub savings_eligible: bool,
    pub tokens_saved: Option<i64>,
    pub counterfactual_files: Option<i64>,
    pub counterfactual_tokens: Option<i64>,
    /// `mcp` or `cli`.
    pub transport: String,
    /// The agent of the session the call joined, when known.
    pub agent: Option<String>,
    pub session_id: Option<String>,
    /// The session's title, when it has one.
    pub session_title: Option<String>,
    /// The answer was `[ax cache hit]`: a repeated graph call.
    pub cache_hit: bool,
    /// The lookup found nothing (`(no matches)` in the answer).
    pub no_match: bool,
    /// The repo area most of the answer's file paths are in (`crates/ax-usage`,
    /// `site`), when the answer names files.
    pub area: Option<String>,
    /// The language most of those files are in (`Rust`, `TypeScript`).
    pub language: Option<String>,
    /// Tokens of the request the agent wrote, when the log kept it.
    pub request_tokens: Option<i64>,
}

impl CallRow {
    /// The area this call's saving is filed under; `(no files)` without paths.
    pub fn area_key(&self) -> &str {
        self.area.as_deref().unwrap_or("(no files)")
    }

    /// The language this call's saving is filed under.
    pub fn language_key(&self) -> &str {
        self.language.as_deref().unwrap_or("(no files)")
    }

    /// Which kind of saving this call is; see the module docs.
    pub fn kind(&self) -> &'static str {
        if self.cache_hit {
            "cache"
        } else if self.counterfactual_files.unwrap_or(0) > 0 {
            "files"
        } else if self.no_match {
            "nomatch"
        } else {
            "answer"
        }
    }

    /// Tokens this call saved; see the module docs.
    pub fn saved(&self) -> i64 {
        match (self.tokens_saved, self.counterfactual_tokens) {
            (Some(saved), _) => saved.max(0),
            (None, Some(without)) => (without - self.response_tokens).max(0),
            (None, None) => 0,
        }
    }

    fn counts(&self) -> bool {
        self.savings_eligible || self.saved() > 0
    }

    fn without_ax(&self) -> i64 {
        self.counterfactual_tokens
            .unwrap_or(self.response_tokens + self.saved())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolSavingRow {
    pub tool: String,
    pub calls: i64,
    pub sent: i64,
    pub without_ax: i64,
    pub saved: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolUseRow {
    pub tool: String,
    pub calls: i64,
    pub errors: i64,
    /// Tokens the tool's answers sent.
    pub tokens: i64,
    pub saved: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bucket {
    pub start: i64,
    /// Exclusive.
    pub end: i64,
    pub saved: i64,
    pub sent: i64,
    pub calls: i64,
    /// The slice's saved tokens split the ways the page splits them: by kind
    /// (`files`, `cache`, `answer`), tool, agent and transport. Each adds up
    /// to `saved`; a key with nothing saved is left out.
    pub saved_by_kind: std::collections::BTreeMap<String, i64>,
    pub saved_by_tool: std::collections::BTreeMap<String, i64>,
    pub saved_by_agent: std::collections::BTreeMap<String, i64>,
    pub saved_by_transport: std::collections::BTreeMap<String, i64>,
    /// By the repo area and the language of the files the answer named.
    pub saved_by_area: std::collections::BTreeMap<String, i64>,
    pub saved_by_language: std::collections::BTreeMap<String, i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BestCall {
    pub id: i64,
    pub tool: String,
    pub at: i64,
    pub saved: i64,
    pub files: Option<i64>,
}

/// One group of a breakdown: the counting calls that share `key`.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavingGroup {
    pub key: String,
    /// A readable name where the key is an id (a session's title).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub calls: i64,
    pub sent: i64,
    pub without_ax: i64,
    pub saved: i64,
}

/// Tokens by direction, over the counting calls.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenFlow {
    /// Into the agent's context: what ax's answers sent.
    pub inbound_sent: i64,
    /// Into the agent's context without ax: the files it would have read.
    pub inbound_without_ax: i64,
    /// Out of the agent: the requests it wrote, over the calls whose request was kept.
    pub outbound_request: i64,
    pub outbound_known_calls: i64,
}

/// How many sessions `by_session` lists; the rest are one `other` group.
pub const TOP_SESSIONS: usize = 20;

/// What the Usage page shows for one period.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CallSummary {
    /// Non-internal calls in the period.
    pub calls: i64,
    pub errors: i64,
    /// Internal calls in the period, left out of every figure.
    pub internal_calls: i64,
    /// Oldest and newest call, Unix ms.
    pub from: Option<i64>,
    pub to: Option<i64>,
    /// Every token the calls' answers sent.
    pub tokens: i64,
    pub saved: i64,
    pub without_ax: i64,
    /// Tokens the counting calls sent.
    pub sent: i64,
    pub counting_calls: i64,
    /// Calls with `saved > 0`.
    pub saving_calls: i64,
    pub files_avoided: i64,
    pub saved_per_call: i64,
    pub median_saved: i64,
    pub best: Option<BestCall>,
    /// Most saved first.
    pub per_tool: Vec<ToolSavingRow>,
    /// Most calls first.
    pub busiest: Vec<ToolUseRow>,
    /// Oldest first; empty without calls.
    pub timeline: Vec<Bucket>,
    /// Most saved first; see the module docs.
    pub by_kind: Vec<SavingGroup>,
    pub by_transport: Vec<SavingGroup>,
    pub by_agent: Vec<SavingGroup>,
    /// The `TOP_SESSIONS` sessions that saved most, then `other`.
    pub by_session: Vec<SavingGroup>,
    /// By the repo area and the language of the files the answers named.
    pub by_area: Vec<SavingGroup>,
    pub by_language: Vec<SavingGroup>,
    pub flow: TokenFlow,
}

type Groups = std::collections::BTreeMap<String, SavingGroup>;

fn add_to(groups: &mut Groups, key: &str, label: Option<&String>, row: &CallRow, saved: i64) {
    let g = groups
        .entry(key.to_string())
        .or_insert_with(|| SavingGroup {
            key: key.to_string(),
            ..Default::default()
        });
    if g.label.is_none() {
        g.label = label.cloned();
    }
    g.calls += 1;
    g.sent += row.response_tokens;
    g.without_ax += row.without_ax();
    g.saved += saved;
}

fn most_saved(groups: Groups) -> Vec<SavingGroup> {
    let mut out: Vec<SavingGroup> = groups.into_values().collect();
    out.sort_by(|a, b| b.saved.cmp(&a.saved).then_with(|| a.key.cmp(&b.key)));
    out
}

/// The first `top` groups, and the rest summed as `other`.
fn top_and_other(mut groups: Vec<SavingGroup>, top: usize) -> Vec<SavingGroup> {
    if groups.len() <= top {
        return groups;
    }
    let rest = groups.split_off(top);
    let mut other = SavingGroup {
        key: "other".into(),
        label: Some(format!("{} other sessions", rest.len())),
        ..Default::default()
    };
    for g in rest {
        other.calls += g.calls;
        other.sent += g.sent;
        other.without_ax += g.without_ax;
        other.saved += g.saved;
    }
    groups.push(other);
    groups
}

/// The summary of `rows` (any order), with `buckets` time slices. Rows marked
/// internal must already be left out; `internal_calls` is passed through.
pub fn summarize(rows: &[CallRow], internal_calls: i64, buckets: usize) -> CallSummary {
    let mut s = CallSummary {
        internal_calls,
        calls: rows.len() as i64,
        ..Default::default()
    };
    let mut per_tool: std::collections::BTreeMap<&str, ToolSavingRow> = Default::default();
    let mut busiest: std::collections::BTreeMap<&str, ToolUseRow> = Default::default();
    let mut savers: Vec<i64> = Vec::new();
    let (mut kinds, mut transports, mut agents, mut sessions) =
        (Groups::new(), Groups::new(), Groups::new(), Groups::new());
    let (mut areas, mut languages) = (Groups::new(), Groups::new());
    for row in rows {
        let saved = row.saved();
        s.from = Some(s.from.map_or(row.at, |f| f.min(row.at)));
        s.to = Some(s.to.map_or(row.at, |t| t.max(row.at)));
        s.tokens += row.response_tokens;
        if !row.ok {
            s.errors += 1;
        }
        let use_row = busiest.entry(&row.tool).or_insert_with(|| ToolUseRow {
            tool: row.tool.clone(),
            ..Default::default()
        });
        use_row.calls += 1;
        use_row.tokens += row.response_tokens;
        use_row.saved += saved;
        if !row.ok {
            use_row.errors += 1;
        }
        if !row.counts() {
            continue;
        }
        s.counting_calls += 1;
        s.saved += saved;
        s.sent += row.response_tokens;
        s.without_ax += row.without_ax();
        s.files_avoided += row.counterfactual_files.unwrap_or(0);
        let t = per_tool.entry(&row.tool).or_insert_with(|| ToolSavingRow {
            tool: row.tool.clone(),
            ..Default::default()
        });
        t.calls += 1;
        t.sent += row.response_tokens;
        t.without_ax += row.without_ax();
        t.saved += saved;
        add_to(&mut kinds, row.kind(), None, row, saved);
        add_to(&mut areas, row.area_key(), None, row, saved);
        add_to(&mut languages, row.language_key(), None, row, saved);
        add_to(&mut transports, &row.transport, None, row, saved);
        add_to(
            &mut agents,
            row.agent.as_deref().unwrap_or("unknown"),
            None,
            row,
            saved,
        );
        add_to(
            &mut sessions,
            row.session_id.as_deref().unwrap_or("none"),
            row.session_title.as_ref(),
            row,
            saved,
        );
        s.flow.inbound_sent += row.response_tokens;
        s.flow.inbound_without_ax += row.without_ax();
        if let Some(request) = row.request_tokens {
            s.flow.outbound_request += request;
            s.flow.outbound_known_calls += 1;
        }
        if saved > 0 {
            savers.push(saved);
            let better = s.best.as_ref().is_none_or(|b| saved > b.saved);
            if better {
                s.best = Some(BestCall {
                    id: row.id,
                    tool: row.tool.clone(),
                    at: row.at,
                    saved,
                    files: row.counterfactual_files,
                });
            }
        }
    }
    s.saving_calls = savers.len() as i64;
    if s.counting_calls > 0 {
        s.saved_per_call = (s.saved as f64 / s.counting_calls as f64).round() as i64;
    }
    savers.sort_unstable();
    s.median_saved = median(&savers);
    s.per_tool = per_tool.into_values().collect();
    s.per_tool
        .sort_by(|a, b| b.saved.cmp(&a.saved).then_with(|| a.tool.cmp(&b.tool)));
    s.busiest = busiest.into_values().collect();
    s.busiest
        .sort_by(|a, b| b.calls.cmp(&a.calls).then_with(|| a.tool.cmp(&b.tool)));
    s.timeline = timeline(rows, buckets);
    s.by_kind = most_saved(kinds);
    s.by_transport = most_saved(transports);
    s.by_agent = most_saved(agents);
    s.by_session = top_and_other(most_saved(sessions), TOP_SESSIONS);
    s.by_area = most_saved(areas);
    s.by_language = most_saved(languages);
    s
}

/// A path's repo area: the first two segments under a folder that holds
/// packages (`crates/ax-usage`, `packages/web`), else the first segment;
/// `(root)` for a file at the top.
pub fn area_of(path: &str) -> String {
    let parts: Vec<&str> = path.trim_start_matches("./").split('/').collect();
    match parts.as_slice() {
        [_] | [] => "(root)".into(),
        [first, second, _, ..]
            if matches!(
                *first,
                "crates" | "packages" | "apps" | "libs" | "services" | "plugins"
            ) =>
        {
            format!("{first}/{second}")
        }
        [first, ..] => (*first).to_string(),
    }
}

/// The language of a file, by its extension.
pub fn language_of(path: &str) -> Option<String> {
    let ext = path.rsplit_once('.')?.1.to_ascii_lowercase();
    let name = match ext.as_str() {
        "rs" => "Rust",
        "ts" | "tsx" | "mts" | "cts" => "TypeScript",
        "js" | "jsx" | "mjs" | "cjs" => "JavaScript",
        "py" => "Python",
        "go" => "Go",
        "java" | "kt" => "JVM",
        "cs" => "C#",
        "c" | "h" | "cc" | "cpp" | "hpp" => "C/C++",
        "swift" => "Swift",
        "rb" => "Ruby",
        "php" => "PHP",
        "md" | "mdx" => "Markdown",
        "css" | "scss" | "html" | "astro" | "vue" | "svelte" => "Web markup",
        "json" | "toml" | "yaml" | "yml" => "Config",
        "sh" | "bash" | "zsh" | "ps1" => "Shell",
        "sql" => "SQL",
        _ => return None,
    };
    Some(name.into())
}

/// The file paths an answer names (`dir/file.ext`, as in `path:12-40` or
/// `path::Symbol`), each once.
pub fn paths_in(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.split(|c: char| {
        c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | '`' | '"' | '\'' | ',')
    }) {
        let token = raw.split("::").next().unwrap_or("");
        let token = token
            .split(':')
            .next()
            .unwrap_or("")
            .trim_end_matches(['.', ';']);
        if !token.contains('/') || token.contains("//") || token.starts_with('/') && token.len() < 3
        {
            continue;
        }
        let Some((_, ext)) = token.rsplit_once('.') else {
            continue;
        };
        if ext.is_empty() || ext.len() > 6 || !ext.chars().all(|c| c.is_ascii_alphanumeric()) {
            continue;
        }
        if language_of(token).is_none() {
            continue;
        }
        let token = token.to_string();
        if !out.contains(&token) {
            out.push(token);
        }
    }
    out
}

/// The value most `items` share; ties go to the first seen.
fn most_common(items: impl Iterator<Item = String>) -> Option<String> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for item in items {
        match counts.iter_mut().find(|(k, _)| *k == item) {
            Some((_, n)) => *n += 1,
            None => counts.push((item, 1)),
        }
    }
    let best = counts.iter().map(|(_, n)| *n).max()?;
    counts.into_iter().find(|(_, n)| *n == best).map(|(k, _)| k)
}

/// The main area and language of an answer, from the paths it names.
pub fn area_and_language(text: &str) -> (Option<String>, Option<String>) {
    let paths = paths_in(text);
    (
        most_common(paths.iter().map(|p| area_of(p))),
        most_common(paths.iter().filter_map(|p| language_of(p))),
    )
}

/// The middle value of sorted `values`; with an even count the mean of the
/// two middle values, rounded. 0 when empty.
fn median(sorted: &[i64]) -> i64 {
    let n = sorted.len();
    if n == 0 {
        return 0;
    }
    if n % 2 == 1 {
        sorted[n / 2]
    } else {
        ((sorted[n / 2 - 1] + sorted[n / 2]) as f64 / 2.0).round() as i64
    }
}

/// `count` equal slices from the oldest to the newest call.
fn timeline(rows: &[CallRow], count: usize) -> Vec<Bucket> {
    let (Some(from), Some(to)) = (
        rows.iter().map(|r| r.at).min(),
        rows.iter().map(|r| r.at).max(),
    ) else {
        return Vec::new();
    };
    let count = count.clamp(1, 200);
    let to = to + 1;
    let width = ((to - from) as f64 / count as f64).ceil().max(1.0) as i64;
    let mut out: Vec<Bucket> = (0..count as i64)
        .map(|i| Bucket {
            start: from + i * width,
            end: from + (i + 1) * width,
            ..Default::default()
        })
        .collect();
    for row in rows {
        let i = (((row.at - from) / width) as usize).min(count - 1);
        let b = &mut out[i];
        let saved = row.saved();
        b.saved += saved;
        b.sent += row.response_tokens;
        b.calls += 1;
        if saved != 0 {
            *b.saved_by_kind.entry(row.kind().to_string()).or_default() += saved;
            *b.saved_by_tool.entry(row.tool.clone()).or_default() += saved;
            let agent = row.agent.as_deref().unwrap_or("unknown").to_string();
            *b.saved_by_agent.entry(agent).or_default() += saved;
            *b.saved_by_transport
                .entry(row.transport.clone())
                .or_default() += saved;
            *b.saved_by_area
                .entry(row.area_key().to_string())
                .or_default() += saved;
            *b.saved_by_language
                .entry(row.language_key().to_string())
                .or_default() += saved;
        }
    }
    out
}

macro_rules! columns {
    () => {
        "id, created_at, tool, ok != 0, duration_ms, response_tokens_est, savings_eligible != 0, \
         tokens_saved_est, counterfactual_files, counterfactual_tokens_est, transport, \
         (SELECT s.agent FROM ax_session s WHERE s.session_id = mcp_call_log.session_id LIMIT 1), \
         session_id, \
         (SELECT s.title FROM ax_session s WHERE s.session_id = mcp_call_log.session_id LIMIT 1), \
         CASE WHEN savings_eligible != 0 OR COALESCE(tokens_saved_est, 0) > 0 \
                   OR COALESCE(counterfactual_tokens_est, 0) > response_tokens_est \
              THEN response_preview END, \
         request_preview"
    };
}

/// The summary of `project`'s calls in `scope`, read from `mcp_call_log`.
pub async fn call_log_summary(
    project: &str,
    scope: CallScope,
    buckets: usize,
) -> Result<CallSummary, String> {
    let project = crate::project_key::project_key(project);
    let project = project.as_str();
    let pool = open_pool().await.map_err(|e| e.to_string())?;
    type Row = (
        i64,
        i64,
        String,
        bool,
        Option<i64>,
        i64,
        bool,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let (rows, internal): (Vec<Row>, i64) = match scope {
        CallScope::Latest(n) => {
            let n = n.clamp(1, 100_000);
            let rows = sqlx::query_as(concat!(
                "SELECT ",
                columns!(),
                " FROM mcp_call_log WHERE project = ? AND internal = 0 ORDER BY id DESC LIMIT ?"
            ))
            .bind(project)
            .bind(n)
            .fetch_all(&pool)
            .await
            .map_err(|e| e.to_string())?;
            let oldest = rows.last().map(|r: &Row| r.0).unwrap_or(i64::MAX);
            let internal: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM mcp_call_log WHERE project = ? AND internal != 0 AND id >= ?",
            )
            .bind(project)
            .bind(oldest)
            .fetch_one(&pool)
            .await
            .map_err(|e| e.to_string())?;
            (rows, internal)
        }
        CallScope::Since(_) | CallScope::Between(..) => {
            let (from_ms, until_ms) = match scope {
                CallScope::Between(from, until) => (from, until),
                CallScope::Since(from) => (from, i64::MAX),
                CallScope::Latest(_) => unreachable!(),
            };
            let rows = sqlx::query_as(concat!(
                "SELECT ",
                columns!(),
                " FROM mcp_call_log WHERE project = ? AND internal = 0 AND created_at >= ? AND created_at < ? ORDER BY id DESC"
            ))
            .bind(project)
            .bind(from_ms)
            .bind(until_ms)
            .fetch_all(&pool)
            .await
            .map_err(|e| e.to_string())?;
            let internal: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM mcp_call_log
                 WHERE project = ? AND internal != 0 AND created_at >= ? AND created_at < ?",
            )
            .bind(project)
            .bind(from_ms)
            .bind(until_ms)
            .fetch_one(&pool)
            .await
            .map_err(|e| e.to_string())?;
            (rows, internal)
        }
    };
    let rows: Vec<CallRow> = rows
        .into_iter()
        .map(
            |(
                id,
                at,
                tool,
                ok,
                duration_ms,
                response,
                eligible,
                saved,
                files,
                without,
                transport,
                agent,
                session_id,
                session_title,
                answer,
                request,
            )| {
                let answer = answer.unwrap_or_default();
                let (area, language) = area_and_language(&answer);
                CallRow {
                    id,
                    at,
                    tool,
                    ok,
                    duration_ms,
                    response_tokens: response,
                    savings_eligible: eligible,
                    tokens_saved: saved,
                    counterfactual_files: files,
                    counterfactual_tokens: without,
                    transport,
                    agent: agent.filter(|a| !a.is_empty()),
                    session_id: session_id.filter(|s| !s.is_empty()),
                    session_title: session_title.filter(|t| !t.is_empty()),
                    cache_hit: answer.starts_with("[ax cache hit]"),
                    no_match: answer.contains("(no matches)"),
                    area,
                    language,
                    request_tokens: request
                        .filter(|r| !r.is_empty())
                        .map(|r| crate::tokenizer::count_tokens(&r) as i64),
                }
            },
        )
        .collect();
    Ok(summarize(&rows, internal, buckets))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(
        id: i64,
        at: i64,
        tool: &str,
        response: i64,
        saved: Option<i64>,
        without: Option<i64>,
    ) -> CallRow {
        CallRow {
            id,
            at,
            tool: tool.into(),
            ok: true,
            duration_ms: Some(5),
            response_tokens: response,
            savings_eligible: without.is_some(),
            tokens_saved: saved,
            counterfactual_files: without.map(|_| 2),
            counterfactual_tokens: without,
            transport: "mcp".into(),
            ..Default::default()
        }
    }

    /// The fixture: Gary's last seven days of graph answers, plus a search
    /// that found nothing and a preflight that does not count.
    fn week() -> Vec<CallRow> {
        vec![
            row(1, 1_000, "ax_explore", 1_681, Some(86_421), Some(88_102)),
            row(2, 2_000, "ax_explore", 3_874, Some(26_782), Some(30_656)),
            row(3, 3_000, "ax_node", 2_173, Some(61_951), Some(64_124)),
            row(4, 4_000, "ax_search", 8, Some(0), Some(0)),
            CallRow {
                ok: false,
                ..row(5, 5_000, "ax_preflight", 900, None, None)
            },
        ]
    }

    #[test]
    fn totals_follow_the_documented_formulas() {
        let s = summarize(&week(), 2, 4);
        assert_eq!(s.calls, 5);
        assert_eq!(s.errors, 1);
        assert_eq!(s.internal_calls, 2);
        assert_eq!(s.saved, 86_421 + 26_782 + 61_951);
        assert_eq!(s.without_ax, 88_102 + 30_656 + 64_124);
        assert_eq!(s.sent, 1_681 + 3_874 + 2_173 + 8);
        assert_eq!(s.tokens, 1_681 + 3_874 + 2_173 + 8 + 900);
        assert_eq!(s.counting_calls, 4);
        assert_eq!(s.saving_calls, 3);
        assert_eq!(s.files_avoided, 8);
        assert_eq!(s.saved_per_call, (175_154f64 / 4.0).round() as i64);
        assert_eq!(s.median_saved, 61_951);
        let best = s.best.unwrap();
        assert_eq!((best.id, best.saved), (1, 86_421));
        assert_eq!((s.from, s.to), (Some(1_000), Some(5_000)));
    }

    #[test]
    fn per_tool_is_most_saved_first_and_adds_up_to_the_totals() {
        let s = summarize(&week(), 0, 4);
        let tools: Vec<(&str, i64, i64)> = s
            .per_tool
            .iter()
            .map(|t| (t.tool.as_str(), t.calls, t.saved))
            .collect();
        assert_eq!(
            tools,
            vec![
                ("ax_explore", 2, 113_203),
                ("ax_node", 1, 61_951),
                ("ax_search", 1, 0)
            ]
        );
        assert_eq!(s.per_tool.iter().map(|t| t.saved).sum::<i64>(), s.saved);
        assert_eq!(s.per_tool.iter().map(|t| t.sent).sum::<i64>(), s.sent);
        assert_eq!(
            s.per_tool.iter().map(|t| t.without_ax).sum::<i64>(),
            s.without_ax
        );
        assert_eq!(s.busiest[0].tool, "ax_explore");
        assert_eq!(s.busiest.iter().map(|t| t.calls).sum::<i64>(), s.calls);
        assert_eq!(
            s.busiest
                .iter()
                .find(|t| t.tool == "ax_preflight")
                .unwrap()
                .errors,
            1
        );
    }

    #[test]
    fn saved_falls_back_to_counterfactual_minus_sent_and_never_goes_negative() {
        assert_eq!(row(1, 0, "ax_node", 100, None, Some(700)).saved(), 600);
        assert_eq!(row(1, 0, "ax_node", 900, None, Some(700)).saved(), 0);
        assert_eq!(row(1, 0, "ax_node", 100, Some(-5), Some(50)).saved(), 0);
        assert_eq!(row(1, 0, "ax_status", 100, None, None).saved(), 0);
    }

    #[test]
    fn the_median_of_an_even_count_is_the_mean_of_the_middle_two() {
        assert_eq!(median(&[]), 0);
        assert_eq!(median(&[5]), 5);
        assert_eq!(median(&[1, 3]), 2);
        assert_eq!(median(&[1, 2, 10, 40]), 6);
    }

    #[test]
    fn the_timeline_holds_every_call_once() {
        let s = summarize(&week(), 0, 4);
        assert_eq!(s.timeline.len(), 4);
        assert_eq!(s.timeline.iter().map(|b| b.calls).sum::<i64>(), 5);
        assert_eq!(s.timeline.iter().map(|b| b.saved).sum::<i64>(), s.saved);
        for b in &s.timeline {
            for split in [
                &b.saved_by_kind,
                &b.saved_by_tool,
                &b.saved_by_agent,
                &b.saved_by_transport,
                &b.saved_by_area,
                &b.saved_by_language,
            ] {
                assert_eq!(
                    split.values().sum::<i64>(),
                    b.saved,
                    "every split adds up to the slice"
                );
            }
        }
        assert_eq!(s.timeline.iter().map(|b| b.sent).sum::<i64>(), s.tokens);
        assert!(summarize(&[], 0, 4).timeline.is_empty());
    }

    #[tokio::test]
    async fn a_period_covers_every_call_not_only_the_latest_page() {
        use crate::savings::{record_mcp_call, McpCallRecord};
        let _env = crate::store::UsageDbEnv::new().await;
        let record = |tool: &str, saved: Option<i64>, internal: bool| McpCallRecord {
            tool: tool.into(),
            project: Some("/p/app".into()),
            response_chars: 40,
            response_tokens_est: 10,
            counterfactual_files: saved.map(|_| 1),
            counterfactual_exact_files: saved.map(|_| 1),
            counterfactual_tokens_est: saved.map(|s| s + 10),
            tokens_saved_est: saved,
            duration_ms: Some(1),
            ok: true,
            savings_eligible: saved.is_some(),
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
        };
        // One old saving call behind 600 newer calls that save nothing.
        record_mcp_call(record("ax_explore", Some(5_000), false))
            .await
            .unwrap();
        for _ in 0..600 {
            record_mcp_call(record("ax_sessions", None, false))
                .await
                .unwrap();
        }
        record_mcp_call(record("ax_logs", None, true))
            .await
            .unwrap();

        let week = call_log_summary("/p/app", CallScope::Since(0), 24)
            .await
            .unwrap();
        assert_eq!(week.calls, 601);
        assert_eq!(week.internal_calls, 1);
        assert_eq!(week.saved, 5_000);
        assert_eq!(week.counting_calls, 1);

        let latest = call_log_summary("/p/app", CallScope::Latest(500), 24)
            .await
            .unwrap();
        assert_eq!(latest.calls, 500);
        assert_eq!(latest.saved, 0);
        assert_eq!(latest.internal_calls, 1);

        let other = call_log_summary("/p/other", CallScope::Since(0), 24)
            .await
            .unwrap();
        assert_eq!(other.calls, 0);
    }

    #[test]
    fn an_answer_is_filed_under_the_area_and_language_most_of_its_files_share() {
        let answer = "Search: fetch (3)\n- crates/ax-usage/src/a.rs::f — crates/ax-usage/src/a.rs:1-9 (Function)\n\
                      - crates/ax-usage/src/b.rs:4-8\n- site/src/x.ts::g — site/src/x.ts:2-3";
        assert_eq!(
            paths_in(answer),
            vec![
                "crates/ax-usage/src/a.rs",
                "crates/ax-usage/src/b.rs",
                "site/src/x.ts"
            ]
        );
        assert_eq!(
            area_and_language(answer),
            (Some("crates/ax-usage".into()), Some("Rust".into()))
        );
        assert_eq!(area_of("README.md"), "(root)");
        assert_eq!(area_of("scripts/npm-shim.js"), "scripts");
        assert_eq!(area_and_language("(no matches)"), (None, None));
        assert!(paths_in("see https://example.com/a.js").is_empty());
    }

    #[test]
    fn a_lookup_that_found_nothing_is_its_own_kind() {
        let row = CallRow {
            no_match: true,
            ..Default::default()
        };
        assert_eq!(row.kind(), "nomatch");
        let files = CallRow {
            no_match: true,
            counterfactual_files: Some(2),
            ..Default::default()
        };
        assert_eq!(files.kind(), "files");
        assert_eq!(CallRow::default().kind(), "answer");
    }

    #[test]
    fn every_breakdown_adds_up_to_the_period_totals() {
        let mut rows = week();
        rows[0].transport = "cli".into();
        rows[0].agent = Some("claude".into());
        rows[0].session_id = Some("s1".into());
        rows[0].session_title = Some("Fix budget".into());
        rows[1].cache_hit = true;
        rows[1].request_tokens = Some(12);
        rows[2].counterfactual_files = Some(0);
        let s = summarize(&rows, 0, 4);
        for (name, groups) in [
            ("kind", &s.by_kind),
            ("transport", &s.by_transport),
            ("area", &s.by_area),
            ("language", &s.by_language),
            ("agent", &s.by_agent),
            ("session", &s.by_session),
        ] {
            assert_eq!(
                groups.iter().map(|g| g.saved).sum::<i64>(),
                s.saved,
                "{name}"
            );
            assert_eq!(groups.iter().map(|g| g.sent).sum::<i64>(), s.sent, "{name}");
            assert_eq!(
                groups.iter().map(|g| g.calls).sum::<i64>(),
                s.counting_calls,
                "{name}"
            );
        }
        let key =
            |groups: &[SavingGroup], k: &str| groups.iter().find(|g| g.key == k).cloned().unwrap();
        assert_eq!(key(&s.by_kind, "files").saved, 86_421);
        assert_eq!(key(&s.by_kind, "cache").saved, 26_782);
        assert_eq!(key(&s.by_kind, "answer").saved, 61_951);
        assert_eq!(s.by_kind[0].key, "files", "most saved first");
        assert_eq!(key(&s.by_transport, "cli").saved, 86_421);
        assert_eq!(key(&s.by_agent, "claude").saved, 86_421);
        assert_eq!(key(&s.by_agent, "unknown").calls, 3);
        assert_eq!(
            key(&s.by_session, "s1").label.as_deref(),
            Some("Fix budget")
        );
        assert_eq!(s.flow.inbound_sent, s.sent);
        assert_eq!(s.flow.inbound_without_ax, s.without_ax);
        assert_eq!(
            (s.flow.outbound_request, s.flow.outbound_known_calls),
            (12, 1)
        );
    }

    #[test]
    fn sessions_beyond_the_top_are_summed_as_other() {
        let rows: Vec<CallRow> = (0..(TOP_SESSIONS as i64 + 5))
            .map(|i| CallRow {
                session_id: Some(format!("s{i:02}")),
                ..row(i, i * 10, "ax_node", 10, Some(100 + i), Some(110 + i))
            })
            .collect();
        let s = summarize(&rows, 0, 2);
        assert_eq!(s.by_session.len(), TOP_SESSIONS + 1);
        let other = s.by_session.last().unwrap();
        assert_eq!(other.key, "other");
        assert_eq!(other.calls, 5);
        assert_eq!(s.by_session.iter().map(|g| g.saved).sum::<i64>(), s.saved);
    }
}

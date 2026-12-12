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

use serde::Serialize;

use crate::store::open_pool;

/// Which calls a summary covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallScope {
    /// The latest `n` calls that are not internal.
    Latest(i64),
    /// Every call at or after this Unix ms.
    Since(i64),
}

/// One row of the call log, as far as the summary needs it.
#[derive(Debug, Clone, PartialEq)]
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
}

impl CallRow {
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
    s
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
        b.saved += row.saved();
        b.sent += row.response_tokens;
        b.calls += 1;
    }
    out
}

macro_rules! columns {
    () => {
        "id, created_at, tool, ok != 0, duration_ms, response_tokens_est, savings_eligible != 0, \
         tokens_saved_est, counterfactual_files, counterfactual_tokens_est"
    };
}

/// The summary of `project`'s calls in `scope`, read from `mcp_call_log`.
pub async fn call_log_summary(
    project: &str,
    scope: CallScope,
    buckets: usize,
) -> Result<CallSummary, String> {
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
        CallScope::Since(from_ms) => {
            let rows = sqlx::query_as(concat!(
                "SELECT ",
                columns!(),
                " FROM mcp_call_log WHERE project = ? AND internal = 0 AND created_at >= ? ORDER BY id DESC"
            ))
            .bind(project)
            .bind(from_ms)
            .fetch_all(&pool)
            .await
            .map_err(|e| e.to_string())?;
            let internal: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM mcp_call_log
                 WHERE project = ? AND internal != 0 AND created_at >= ?",
            )
            .bind(project)
            .bind(from_ms)
            .fetch_one(&pool)
            .await
            .map_err(|e| e.to_string())?;
            (rows, internal)
        }
    };
    let rows: Vec<CallRow> = rows
        .into_iter()
        .map(
            |(id, at, tool, ok, duration_ms, response, eligible, saved, files, without)| CallRow {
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
}

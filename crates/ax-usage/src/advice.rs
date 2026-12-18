//! Savings advice from the MCP call log: answers that were larger than they
//! had to be, and tools that keep failing. The log stores no arguments, so a
//! repeated identical call cannot be found here.

use serde::Serialize;
use sqlx::SqlitePool;

/// A successful answer above this many estimated tokens counts as large.
pub const LARGE_ANSWER_TOKENS: i64 = 2_000;
/// A tool needs at least this many failed calls before it is named.
pub const MIN_FAILED_CALLS: i64 = 3;
/// How far back the call log is read.
pub const ADVICE_WINDOW_DAYS: i64 = 30;

/// `source` of advice derived from the MCP call log.
pub const SOURCE_CALL_LOG: &str = "call-log";
/// `source` of advice the read guard stored when it stopped a read or search.
pub const SOURCE_READ_GUARD: &str = "read-guard";

/// One piece of savings advice, as `ax_optimization_advice` reports it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AdviceItem {
    /// The tool that was called.
    pub label: String,
    /// What to use or do instead.
    pub alternative: String,
    pub calls: u64,
    /// Tokens of the calls the advice is about.
    pub tokens: u64,
    pub estimated_reduction_percent: f64,
    /// `call-log` or `read-guard`.
    pub source: String,
    pub rule: String,
    /// One sentence that says what to do.
    pub advice: String,
    pub avoidable_tokens: u64,
    /// False when no size was recorded for these calls.
    pub measured: bool,
}

/// Call-log totals of one tool over the advice window.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ToolCallStats {
    pub tool: String,
    /// Every call of the tool in the window, failed ones included.
    pub calls: i64,
    pub failed: i64,
    /// Tokens of the failed answers.
    pub failed_tokens: i64,
    /// Successful calls with an answer above [`LARGE_ANSWER_TOKENS`].
    pub large_calls: i64,
    pub large_tokens: i64,
    /// Tokens of those answers above the threshold.
    pub large_excess: i64,
}

/// Advice for the tools in `stats`: one `large-answer` item per tool with a
/// large answer, one `failed-calls` item per tool with [`MIN_FAILED_CALLS`] or
/// more failures.
pub fn advise_calls(stats: &[ToolCallStats]) -> Vec<AdviceItem> {
    let count = |n: i64| u64::try_from(n).unwrap_or(0);
    let mut items = Vec::new();
    for tool in stats {
        if tool.failed >= MIN_FAILED_CALLS {
            let tokens = count(tool.failed_tokens);
            items.push(AdviceItem {
                label: tool.tool.clone(),
                alternative: "valid arguments".into(),
                calls: count(tool.failed),
                tokens,
                estimated_reduction_percent: if tokens > 0 { 100.0 } else { 0.0 },
                source: SOURCE_CALL_LOG.into(),
                rule: "failed-calls".into(),
                advice: format!(
                    "{} of {} calls failed. Check the arguments before the call.",
                    tool.failed, tool.calls
                ),
                avoidable_tokens: tokens,
                measured: true,
            });
        }
        if tool.large_calls > 0 {
            let tokens = count(tool.large_tokens);
            let excess = count(tool.large_excess);
            items.push(AdviceItem {
                label: tool.tool.clone(),
                alternative: "a narrower call".into(),
                calls: count(tool.large_calls),
                tokens,
                estimated_reduction_percent: if tokens > 0 {
                    excess as f64 * 100.0 / tokens as f64
                } else {
                    0.0
                },
                source: SOURCE_CALL_LOG.into(),
                rule: "large-answer".into(),
                advice: format!(
                    "{} of {} {} over {LARGE_ANSWER_TOKENS} tokens. Ask for less in one call: a narrower question or a lower limit.",
                    tool.large_calls,
                    tool.calls,
                    if tool.calls == 1 { "answer was" } else { "answers were" }
                ),
                avoidable_tokens: excess,
                measured: true,
            });
        }
    }
    items
}

/// Most avoidable tokens first, then most calls, then by tool, alternative and rule.
pub fn sort_advice(items: &mut [AdviceItem]) {
    items.sort_by(|a, b| {
        b.avoidable_tokens
            .cmp(&a.avoidable_tokens)
            .then_with(|| b.calls.cmp(&a.calls))
            .then_with(|| a.label.cmp(&b.label))
            .then_with(|| a.alternative.cmp(&b.alternative))
            .then_with(|| a.rule.cmp(&b.rule))
    });
}

/// Per-tool totals of one project's call log from `from_ms` on.
pub async fn tool_call_stats_in(
    pool: &SqlitePool,
    project: &str,
    from_ms: i64,
) -> Result<Vec<ToolCallStats>, String> {
    let key = crate::project_key::project_key(project);
    let rows: Vec<(String, i64, i64, i64, i64, i64, i64)> = sqlx::query_as(
        "SELECT tool,
                COUNT(*),
                COALESCE(SUM(CASE WHEN ok = 0 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN ok = 0 AND internal = 0 THEN response_tokens_est ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN ok != 0 AND internal = 0 AND response_tokens_est > ?1 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN ok != 0 AND internal = 0 AND response_tokens_est > ?1 THEN response_tokens_est ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN ok != 0 AND internal = 0 AND response_tokens_est > ?1 THEN response_tokens_est - ?1 ELSE 0 END), 0)
         FROM mcp_call_log
         WHERE project = ?2 AND created_at >= ?3
         GROUP BY tool
         ORDER BY tool",
    )
    .bind(LARGE_ANSWER_TOKENS)
    .bind(&key)
    .bind(from_ms)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(
            |(tool, calls, failed, failed_tokens, large_calls, large_tokens, large_excess)| {
                ToolCallStats {
                    tool,
                    calls,
                    failed,
                    failed_tokens,
                    large_calls,
                    large_tokens,
                    large_excess,
                }
            },
        )
        .collect())
}

/// Advice from the last [`ADVICE_WINDOW_DAYS`] days of one project's call log.
pub async fn call_log_advice(project: &str, now_ms: i64) -> Result<Vec<AdviceItem>, String> {
    let pool = crate::store::open_pool().await.map_err(|e| e.to_string())?;
    let from_ms = now_ms - ADVICE_WINDOW_DAYS * 86_400_000;
    let stats = tool_call_stats_in(&pool, project, from_ms).await?;
    Ok(advise_calls(&stats))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats(tool: &str) -> ToolCallStats {
        ToolCallStats {
            tool: tool.into(),
            ..ToolCallStats::default()
        }
    }

    #[test]
    fn a_tool_with_large_answers_gets_one_item_with_the_tokens_above_the_threshold() {
        // Answers of 5,000 and 2,500 tokens are large; one of 800 is not.
        let items = advise_calls(&[ToolCallStats {
            calls: 3,
            large_calls: 2,
            large_tokens: 7_500,
            large_excess: 3_500,
            ..stats("ax_explore")
        }]);
        assert_eq!(items.len(), 1);
        let item = &items[0];
        assert_eq!(item.label, "ax_explore");
        assert_eq!(item.rule, "large-answer");
        assert_eq!(item.source, "call-log");
        assert_eq!(item.calls, 2);
        assert_eq!(item.tokens, 7_500);
        assert_eq!(item.avoidable_tokens, 3_500);
        assert!((item.estimated_reduction_percent - 3_500.0 / 7_500.0 * 100.0).abs() < 1e-9);
        assert!(item.measured);
        assert_eq!(item.alternative, "a narrower call");
        assert_eq!(
            item.advice,
            "2 of 3 answers were over 2000 tokens. Ask for less in one call: a narrower question or a lower limit."
        );
        let one = advise_calls(&[ToolCallStats {
            calls: 1,
            large_calls: 1,
            large_tokens: 2_001,
            large_excess: 1,
            ..stats("ax_rules")
        }]);
        assert_eq!(
            one[0].advice,
            "1 of 1 answer was over 2000 tokens. Ask for less in one call: a narrower question or a lower limit."
        );
    }

    #[test]
    fn three_failed_calls_get_an_item_and_two_do_not() {
        let two = advise_calls(&[ToolCallStats {
            calls: 9,
            failed: 2,
            failed_tokens: 80,
            ..stats("ax_node")
        }]);
        assert!(two.is_empty(), "{two:?}");
        let three = advise_calls(&[ToolCallStats {
            calls: 9,
            failed: 3,
            failed_tokens: 120,
            ..stats("ax_node")
        }]);
        assert_eq!(three.len(), 1);
        let item = &three[0];
        assert_eq!(item.rule, "failed-calls");
        assert_eq!(item.source, "call-log");
        assert_eq!(item.label, "ax_node");
        assert_eq!(item.calls, 3);
        assert_eq!(item.tokens, 120);
        assert_eq!(item.avoidable_tokens, 120);
        assert_eq!(item.estimated_reduction_percent, 100.0);
        assert!(item.measured);
        assert_eq!(item.alternative, "valid arguments");
        assert_eq!(
            item.advice,
            "3 of 9 calls failed. Check the arguments before the call."
        );
    }

    #[test]
    fn failed_calls_without_tokens_report_no_reduction() {
        let items = advise_calls(&[ToolCallStats {
            calls: 4,
            failed: 4,
            ..stats("ax_sync")
        }]);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].tokens, 0);
        assert_eq!(items[0].avoidable_tokens, 0);
        assert_eq!(items[0].estimated_reduction_percent, 0.0);
    }

    #[test]
    fn a_tool_can_get_both_items_and_a_quiet_tool_gets_none() {
        let items = advise_calls(&[
            ToolCallStats {
                calls: 10,
                failed: 3,
                failed_tokens: 30,
                large_calls: 1,
                large_tokens: 2_001,
                large_excess: 1,
                ..stats("ax_explore")
            },
            ToolCallStats {
                calls: 50,
                ..stats("ax_search")
            },
        ]);
        let rules: Vec<(&str, &str)> = items
            .iter()
            .map(|i| (i.label.as_str(), i.rule.as_str()))
            .collect();
        assert_eq!(
            rules,
            vec![
                ("ax_explore", "failed-calls"),
                ("ax_explore", "large-answer")
            ]
        );
    }

    fn item(label: &str, alternative: &str, rule: &str, calls: u64, avoidable: u64) -> AdviceItem {
        AdviceItem {
            label: label.into(),
            alternative: alternative.into(),
            calls,
            tokens: avoidable,
            estimated_reduction_percent: 0.0,
            source: SOURCE_CALL_LOG.into(),
            rule: rule.into(),
            advice: String::new(),
            avoidable_tokens: avoidable,
            measured: true,
        }
    }

    #[test]
    fn advice_is_ordered_by_avoidable_tokens_then_calls_then_names() {
        let mut items = vec![
            item("b", "x", "r", 5, 10),
            item("z", "x", "r", 1, 900),
            item("a", "y", "r", 5, 10),
            item("a", "x", "s", 5, 10),
            item("a", "x", "r", 5, 10),
            item("c", "x", "r", 9, 10),
            item("d", "x", "r", 99, 0),
        ];
        sort_advice(&mut items);
        let order: Vec<(&str, &str, &str)> = items
            .iter()
            .map(|i| (i.label.as_str(), i.alternative.as_str(), i.rule.as_str()))
            .collect();
        assert_eq!(
            order,
            vec![
                ("z", "x", "r"),
                ("c", "x", "r"),
                ("a", "x", "r"),
                ("a", "x", "s"),
                ("a", "y", "r"),
                ("b", "x", "r"),
                ("d", "x", "r"),
            ]
        );
    }

    #[tokio::test]
    async fn call_log_advice_reads_the_last_thirty_days_of_the_usage_database() {
        let _env = crate::store::UsageDbEnv::new().await;
        let pool = crate::store::open_pool().await.unwrap();
        let now = 100 * 86_400_000;
        let window_start = now - ADVICE_WINDOW_DAYS * 86_400_000;
        log(&pool, "ax_explore", "/p", 5_000, true, window_start).await;
        log(&pool, "ax_explore", "/p", 90_000, true, window_start - 1).await;
        log(&pool, "ax_explore", "/other", 90_000, true, now).await;

        let items = call_log_advice("/p", now).await.unwrap();
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0].label, "ax_explore");
        assert_eq!(items[0].rule, "large-answer");
        assert_eq!(
            (items[0].calls, items[0].tokens, items[0].avoidable_tokens),
            (1, 5_000, 3_000)
        );
        assert!(call_log_advice("/nobody", now).await.unwrap().is_empty());
    }

    async fn log(pool: &SqlitePool, tool: &str, project: &str, tokens: i64, ok: bool, at: i64) {
        sqlx::query(
            "INSERT INTO mcp_call_log (tool, project, response_chars, response_tokens_est, ok, created_at)
             VALUES (?, ?, 0, ?, ?, ?)",
        )
        .bind(tool)
        .bind(project)
        .bind(tokens)
        .bind(i64::from(ok))
        .bind(at)
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn stats_count_one_project_from_the_start_of_the_window() {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::store::open_pool_at(&dir.path().join("usage.db"))
            .await
            .unwrap();
        // In the window, this project.
        log(&pool, "ax_explore", "/p", 5_000, true, 1_000).await;
        log(&pool, "ax_explore", "/p", 2_500, true, 1_001).await;
        log(&pool, "ax_explore", "/p", 800, true, 1_002).await;
        log(&pool, "ax_explore", "/p", 2_000, true, 1_003).await; // at the threshold: not large
        log(&pool, "ax_explore", "/p", 9_000, false, 1_004).await; // failed: not a large answer
        log(&pool, "ax_node", "/p", 40, false, 1_000).await;
        // Outside: before the window, and another project.
        log(&pool, "ax_explore", "/p", 50_000, true, 999).await;
        log(&pool, "ax_explore", "/other", 50_000, true, 2_000).await;

        let stats = tool_call_stats_in(&pool, "/p", 1_000).await.unwrap();
        assert_eq!(
            stats,
            vec![
                ToolCallStats {
                    tool: "ax_explore".into(),
                    calls: 5,
                    failed: 1,
                    failed_tokens: 9_000,
                    large_calls: 2,
                    large_tokens: 7_500,
                    large_excess: 3_500,
                },
                ToolCallStats {
                    tool: "ax_node".into(),
                    calls: 1,
                    failed: 1,
                    failed_tokens: 40,
                    large_calls: 0,
                    large_tokens: 0,
                    large_excess: 0,
                },
            ]
        );
        assert!(tool_call_stats_in(&pool, "/nobody", 0)
            .await
            .unwrap()
            .is_empty());
    }
}

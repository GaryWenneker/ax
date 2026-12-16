//! Reconciliation of the Usage page's figures with plain SQL on a real
//! `usage.db`. Skipped unless `AX_RECONCILE_DB` names a COPY of the database
//! (`cp -c ~/.ax/usage.db* <dir>/`): the run imports the transcripts into it.
//!
//! ```text
//! AX_RECONCILE_DB=/tmp/copy/usage.db AX_RECONCILE_PROJECT=/Users/me/app \
//!   cargo test -p ax-usage --test usage_reconcile -- --nocapture
//! ```
//!
//! For each figure it prints what ax answers and what an independent SQL
//! query gives, and fails when they differ.

use ax_usage::call_summary::{call_log_summary, CallScope};
use serde_json::Value;

const DAY_MS: i64 = 24 * 3600 * 1000;

#[tokio::test]
async fn usage_page_figures_match_sql_on_a_copy_of_real_data() {
    let Ok(db) = std::env::var("AX_RECONCILE_DB") else {
        eprintln!("AX_RECONCILE_DB not set: skipped");
        return;
    };
    assert!(
        !db.contains("/.ax/"),
        "point AX_RECONCILE_DB at a copy, never at ~/.ax/usage.db"
    );
    std::env::set_var("AX_USAGE_DB", &db);
    let project = std::env::var("AX_RECONCILE_PROJECT").unwrap_or_else(|_| "/Users/gary/io".into());
    let now = chrono::Utc::now().timestamp_millis();
    let pool = ax_usage::open_pool().await.expect("pool");

    // 1. Savings over 7 days: every call, not the latest 500.
    let since = now - 7 * DAY_MS;
    let ax = call_log_summary(&project, CallScope::Since(since), 24)
        .await
        .unwrap();
    let sql: (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT COUNT(*),
                COALESCE(SUM(CASE WHEN savings_eligible = 1 OR COALESCE(tokens_saved_est, counterfactual_tokens_est - response_tokens_est, 0) > 0
                    THEN MAX(COALESCE(tokens_saved_est, counterfactual_tokens_est - response_tokens_est, 0), 0) END), 0),
                COALESCE(SUM(CASE WHEN savings_eligible = 1 OR COALESCE(tokens_saved_est, counterfactual_tokens_est - response_tokens_est, 0) > 0
                    THEN COALESCE(counterfactual_tokens_est, response_tokens_est + MAX(COALESCE(tokens_saved_est, 0), 0)) END), 0),
                COALESCE(SUM(CASE WHEN savings_eligible = 1 OR COALESCE(tokens_saved_est, counterfactual_tokens_est - response_tokens_est, 0) > 0
                    THEN response_tokens_est END), 0),
                COALESCE(SUM(CASE WHEN savings_eligible = 1 OR COALESCE(tokens_saved_est, counterfactual_tokens_est - response_tokens_est, 0) > 0
                    THEN 1 END), 0)
         FROM mcp_call_log WHERE project = ? AND internal = 0 AND created_at >= ?",
    )
    .bind(&project)
    .bind(since)
    .fetch_one(&pool)
    .await
    .unwrap();
    println!(
        "7 days  calls        ax {:>12}  sql {:>12}",
        ax.calls, sql.0
    );
    println!(
        "7 days  saved        ax {:>12}  sql {:>12}",
        ax.saved, sql.1
    );
    println!(
        "7 days  without ax   ax {:>12}  sql {:>12}",
        ax.without_ax, sql.2
    );
    println!("7 days  sent         ax {:>12}  sql {:>12}", ax.sent, sql.3);
    println!(
        "7 days  counting     ax {:>12}  sql {:>12}",
        ax.counting_calls, sql.4
    );
    assert_eq!(
        (
            ax.calls,
            ax.saved,
            ax.without_ax,
            ax.sent,
            ax.counting_calls
        ),
        sql
    );

    // 2. Month cost at list prices, per model, against SQL with the catalog
    //    row of the same model id (dots and dashes alike).
    if std::env::var("AX_RECONCILE_IMPORT").is_ok() {
        let result = ax_usage::import_agent_logs(true, true).await.unwrap();
        println!(
            "imported: {} claude, {} cursor sessions",
            result.claude_sessions, result.cursor_sessions
        );
    }
    ax_usage::refresh_price_cache_from_db().await.unwrap();
    let usage = ax_usage::month_usage(None).await.unwrap();
    let from = usage["from"].as_str().unwrap().to_string();
    let from_ms = chrono::NaiveDate::parse_from_str(&from, "%Y-%m-%d")
        .unwrap()
        .and_hms_opt(0, 0, 0)
        .unwrap()
        .and_local_timezone(chrono::Local)
        .unwrap()
        .timestamp_millis();
    let rows: Vec<(String, i64, f64)> = sqlx::query_as(
        "WITH latest AS (
           SELECT model_id, input_per_mtok, output_per_mtok, cache_read_per_mtok, cache_write_per_mtok
           FROM model_price_daily p
           WHERE source = 'openrouter' AND date = (SELECT MAX(date) FROM model_price_daily q
                                                   WHERE q.source = 'openrouter' AND q.model_id = p.model_id)
         )
         SELECT e.model, COUNT(*),
                SUM(COALESCE(e.input_tokens, 0) * l.input_per_mtok
                  + COALESCE(e.output_tokens, 0) * l.output_per_mtok
                  + COALESCE(e.cache_read_tokens, 0) * l.cache_read_per_mtok
                  + COALESCE(e.cache_write_tokens, 0) * l.cache_write_per_mtok) / 1e6
         FROM agent_usage_event e
         JOIN latest l ON replace(l.model_id, '.', '-') = 'anthropic/' || replace(e.model, '.', '-')
         WHERE e.created_at >= ? AND e.created_at <= ?
         GROUP BY e.model ORDER BY e.model",
    )
    .bind(from_ms)
    .bind(now)
    .fetch_all(&pool)
    .await
    .unwrap();
    let sql_total: f64 = rows.iter().map(|r| r.2).sum();
    let sql_events: i64 = rows.iter().map(|r| r.1).sum();
    let ax_usd = usage["costUsd"].as_f64().unwrap();
    println!(
        "month   model calls  ax {:>12}  sql {:>12} (priced claude calls)",
        usage["events"], sql_events
    );
    for (model, events, usd) in &rows {
        println!("month   {model:<20} {events:>6} calls  sql ${usd:.2}");
    }
    let ax_models: Vec<(String, f64)> = usage["models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            (
                m["model"].as_str().unwrap_or("").to_string(),
                m["cost"].as_f64().unwrap_or(0.0),
            )
        })
        .collect();
    println!(
        "month   ax per model ({}): {ax_models:?}",
        usage["currency"]
    );
    println!("month   cost USD     ax {ax_usd:>12.2}  sql {sql_total:>12.2}");
    // Cursor sessions without per-call usage have no price; they add nothing.
    assert!(
        (ax_usd - sql_total).abs() < 0.01,
        "ax {ax_usd} sql {sql_total}"
    );
    let _: &Value = &usage;
}

//! Keeps the imported agent transcripts fresh for callers that only read
//! (`ax_cost`), and sums what the graph saved one project this month.
//!
//! `ax costs` imports the transcripts itself. A machine where only the admin
//! UI is used never ran it, so its Usage page stayed empty. [`refresh_agent_logs`]
//! runs the same import at most once per [`IMPORT_MAX_AGE`] and reports where
//! it looked.

use std::future::Future;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};

use crate::period::{resolve_period, UsagePeriod};
use crate::pricing::{
    input_cost_usd, pricing_info, reference_pricing, refresh_price_cache_from_db,
};
use crate::savings::{import_agent_logs, ImportResult, TranscriptSource};
use crate::store::open_pool;

/// An import younger than this is not repeated by a read.
pub const IMPORT_MAX_AGE: Duration = Duration::from_secs(300);
/// How long a read waits for a running import before it answers without it.
pub const IMPORT_READ_WAIT: Duration = Duration::from_secs(4);
/// How long an import that was asked for is waited for.
pub const IMPORT_FORCED_WAIT: Duration = Duration::from_secs(120);

/// What the last transcript import did, for the `import` block of `ax_cost`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportStatus {
    /// `done`, `running` or `failed`.
    pub state: &'static str,
    /// When the last import finished, Unix ms. `None` before the first one.
    pub at: Option<i64>,
    /// Folders the last finished import looked in.
    pub sources: Vec<TranscriptSource>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

struct LastRun {
    finished: Instant,
    at_ms: i64,
    outcome: Result<ImportResult, String>,
}

static LAST: Mutex<Option<LastRun>> = Mutex::new(None);
static RUNNING: AtomicBool = AtomicBool::new(false);

/// Clears [`RUNNING`] when the import task ends, also when it panics.
struct RunningGuard;

impl Drop for RunningGuard {
    fn drop(&mut self) {
        RUNNING.store(false, Ordering::SeqCst);
    }
}

fn last() -> std::sync::MutexGuard<'static, Option<LastRun>> {
    LAST.lock().unwrap_or_else(|e| e.into_inner())
}

fn status() -> ImportStatus {
    let running = RUNNING.load(Ordering::SeqCst);
    let guard = last();
    let (at, sources, error) = match guard.as_ref() {
        Some(run) => match &run.outcome {
            Ok(result) => (Some(run.at_ms), result.sources.clone(), None),
            Err(err) => (Some(run.at_ms), Vec::new(), Some(err.clone())),
        },
        None => (None, Vec::new(), None),
    };
    let state = if running {
        "running"
    } else if error.is_some() {
        "failed"
    } else {
        "done"
    };
    ImportStatus {
        state,
        at,
        sources,
        error,
    }
}

/// Import the agent transcripts when the last import is older than
/// [`IMPORT_MAX_AGE`] or `force` is set, and wait up to `wait` for it. A
/// longer import keeps running and the status says `running`.
pub async fn refresh_agent_logs(force: bool, wait: Duration) -> ImportStatus {
    refresh_with(force, wait, || import_agent_logs(true, true)).await
}

async fn refresh_with<F, Fut>(force: bool, wait: Duration, run: F) -> ImportStatus
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: Future<Output = Result<ImportResult, String>> + Send + 'static,
{
    let fresh = last()
        .as_ref()
        .is_some_and(|run| run.finished.elapsed() < IMPORT_MAX_AGE);
    let deadline = Instant::now() + wait;
    if (force || !fresh) && !RUNNING.swap(true, Ordering::SeqCst) {
        tokio::spawn(async move {
            let _guard = RunningGuard;
            let outcome = run().await;
            *last() = Some(LastRun {
                finished: Instant::now(),
                at_ms: chrono::Utc::now().timestamp_millis(),
                outcome,
            });
        });
    }
    while RUNNING.load(Ordering::SeqCst) && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    status()
}

/// What the graph saved `project` this month, from its call log: the
/// `savings` block of `ax_cost`. Money is in USD at the reference model's
/// input price. Internal calls (an ax part's own) count in no total.
pub async fn project_savings_month(project: &Path) -> Result<Value, String> {
    let range = resolve_period(UsagePeriod::MonthToDate, None, None)?;
    let pool = open_pool().await.map_err(|e| e.to_string())?;
    let _ = refresh_price_cache_from_db().await;
    let project = crate::project_key::project_key(&project.display().to_string());
    let (calls, graph_calls, with_savings, cli_calls, saved, without_ax, sent): (
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
    ) = sqlx::query_as(
        "SELECT COUNT(*),
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN savings_eligible = 1 AND tokens_saved_est > 0 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN COALESCE(transport, 'mcp') = 'cli' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN MAX(tokens_saved_est, 0) ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN counterfactual_tokens_est ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN savings_eligible = 1 THEN response_tokens_est ELSE 0 END), 0)
         FROM mcp_call_log WHERE project = ? AND internal = 0 AND created_at >= ? AND created_at <= ?",
    )
    .bind(&project)
    .bind(range.from_ms)
    .bind(range.to_ms)
    .fetch_one(&pool)
    .await
    .map_err(|e| e.to_string())?;
    let top_tools: Vec<(String, i64)> = sqlx::query_as(
        "SELECT tool, COUNT(*) FROM mcp_call_log
         WHERE project = ? AND internal = 0 AND created_at >= ? AND created_at <= ?
         GROUP BY tool ORDER BY 2 DESC, 1 LIMIT 3",
    )
    .bind(&project)
    .bind(range.from_ms)
    .bind(range.to_ms)
    .fetch_all(&pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(json!({
        "period": "month_to_date",
        "from": range.from_date,
        "to": range.to_date,
        "calls": calls,
        "graphCalls": graph_calls,
        "callsWithSavings": with_savings,
        "cliCalls": cli_calls,
        "tokensSaved": saved,
        "withoutAxTokens": without_ax,
        "sentTokens": sent,
        "costSavedUsd": input_cost_usd(saved, reference_pricing()),
        "referenceModel": pricing_info().reference_model,
        "topTools": top_tools
            .into_iter()
            .map(|(tool, calls)| json!({ "tool": tool, "calls": calls }))
            .collect::<Vec<_>>(),
    }))
}

/// One line for a text report: this month's savings of the project.
pub fn project_savings_line(savings: &Value) -> String {
    let int = |key: &str| savings.get(key).and_then(Value::as_i64).unwrap_or(0);
    let usd = savings
        .get("costSavedUsd")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    format!(
        "Saved this month: {} tokens (${usd:.2}), {} graph calls of {} calls",
        int("tokensSaved"),
        int("graphCalls"),
        int("calls"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::savings::{import_agent_logs_from, record_mcp_call, McpCallRecord};
    use crate::store::UsageDbEnv;
    use std::path::PathBuf;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;

    fn reset() {
        *last() = None;
        RUNNING.store(false, Ordering::SeqCst);
    }

    /// A Claude Code transcript line with usage, stamped now.
    fn usage_line(id: &str) -> String {
        json!({
            "type": "assistant",
            "timestamp": chrono::Utc::now().to_rfc3339(),
            "requestId": id,
            "message": {
                "id": id,
                "role": "assistant",
                "model": "claude-sonnet-4",
                "usage": { "input_tokens": 1200, "output_tokens": 300 }
            }
        })
        .to_string()
    }

    fn write_transcript(root: &Path, slug: &str, id: &str) -> PathBuf {
        let path = root.join(slug).join(format!("{id}.jsonl"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, format!("{}\n", usage_line(id))).unwrap();
        path
    }

    fn empty_result() -> ImportResult {
        ImportResult {
            claude_sessions: 0,
            cursor_sessions: 0,
            copilot_sessions: 0,
            cursor_state_enriched: 0,
            skipped: 0,
            sources: Vec::new(),
        }
    }

    // A1
    #[tokio::test]
    async fn a_refresh_imports_transcripts_so_month_usage_has_events() {
        let _env = UsageDbEnv::new().await;
        reset();
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("projects");
        write_transcript(&dir, "-p-app", "sess-1");
        let before = crate::month_usage(None).await.unwrap();
        assert_eq!(before["events"], 0);

        let status = refresh_with(false, Duration::from_secs(30), move || async move {
            Ok(import_agent_logs_from(Some(Some(dir.as_path())), None).await)
        })
        .await;

        assert_eq!(status.state, "done");
        assert!(status.at.is_some());
        assert_eq!(status.sources.len(), 1);
        assert_eq!(status.sources[0].imported, 1);
        let after = crate::month_usage(None).await.unwrap();
        assert_eq!(after["events"], 1);
        assert_eq!(after["tokens"]["input"], 1200);
    }

    // A2, A3
    #[tokio::test]
    async fn a_fresh_import_is_not_repeated_unless_forced() {
        let _env = UsageDbEnv::new().await;
        reset();
        let runs = Arc::new(AtomicUsize::new(0));
        let counted = |runs: &Arc<AtomicUsize>| {
            let runs = runs.clone();
            move || async move {
                runs.fetch_add(1, Ordering::SeqCst);
                Ok(empty_result())
            }
        };
        let wait = Duration::from_secs(30);
        let first = refresh_with(false, wait, counted(&runs)).await;
        let second = refresh_with(false, wait, counted(&runs)).await;
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        assert_eq!(first.at, second.at);

        refresh_with(true, wait, counted(&runs)).await;
        assert_eq!(runs.load(Ordering::SeqCst), 2);
    }

    // A4, A5
    #[tokio::test]
    async fn sources_say_what_each_folder_held() {
        let _env = UsageDbEnv::new().await;
        let tmp = tempfile::tempdir().unwrap();
        let claude = tmp.path().join("claude");
        write_transcript(&claude, "-p-app", "sess-1");
        import_agent_logs_from(Some(Some(claude.as_path())), None).await;
        write_transcript(&claude, "-p-app", "sess-2");
        let missing = tmp.path().join("no-cursor");

        let result =
            import_agent_logs_from(Some(Some(claude.as_path())), Some(Some(missing.as_path())))
                .await;

        assert_eq!(
            result.sources,
            vec![
                TranscriptSource {
                    agent: "claude".into(),
                    dir: Some(claude.display().to_string()),
                    exists: true,
                    transcripts: 2,
                    imported: 1,
                },
                TranscriptSource {
                    agent: "cursor".into(),
                    dir: Some(missing.display().to_string()),
                    exists: false,
                    transcripts: 0,
                    imported: 0,
                },
            ]
        );
        assert_eq!(result.claude_sessions, 1);
        assert_eq!(result.skipped, 1);
    }

    // N3
    #[tokio::test]
    async fn a_slow_import_answers_running_and_finishes_later() {
        let _env = UsageDbEnv::new().await;
        reset();
        let status = refresh_with(false, Duration::from_millis(50), || async {
            tokio::time::sleep(Duration::from_millis(400)).await;
            Ok(empty_result())
        })
        .await;
        assert_eq!(status.state, "running");
        assert_eq!(status.at, None);

        // A second read does not start a second import; it waits for the first.
        let second = Arc::new(AtomicUsize::new(0));
        let started = second.clone();
        let done = refresh_with(false, Duration::from_secs(30), move || async move {
            started.fetch_add(1, Ordering::SeqCst);
            Ok(empty_result())
        })
        .await;
        assert_eq!(second.load(Ordering::SeqCst), 0);
        assert_eq!(done.state, "done");
        assert!(done.at.is_some());
    }

    // A9
    #[tokio::test]
    async fn a_failed_import_reports_failed_with_the_reason() {
        let _env = UsageDbEnv::new().await;
        reset();
        let status = refresh_with(true, Duration::from_secs(30), || async {
            Err("disk full".to_string())
        })
        .await;
        assert_eq!(status.state, "failed");
        assert_eq!(status.error.as_deref(), Some("disk full"));
        assert!(status.sources.is_empty());
        reset();
    }

    fn call(tool: &str, project: &str, transport: &str, saved: Option<i64>) -> McpCallRecord {
        McpCallRecord {
            tool: tool.into(),
            project: Some(project.into()),
            response_chars: 400,
            response_tokens_est: 100,
            counterfactual_files: saved.map(|_| 2),
            counterfactual_exact_files: saved.map(|_| 2),
            counterfactual_tokens_est: saved.map(|s| s + 100),
            tokens_saved_est: saved,
            duration_ms: Some(5),
            ok: true,
            savings_eligible: saved.is_some(),
            response_preview: None,
            counterfactual_preview: None,
            transport: transport.into(),
            internal: false,
            request_preview: None,
            session_id: None,
            prompt: None,
            follow_up: None,
            noise_ratio: None,
            inject_items: None,
        }
    }

    // B1
    #[tokio::test]
    async fn project_savings_sum_only_this_projects_calls() {
        let _env = UsageDbEnv::new().await;
        for record in [
            call("ax_explore", "/p/app", "mcp", Some(700)),
            call("ax_node", "/p/app", "mcp", Some(300)),
            call("ax_preflight", "/p/app", "cli", None),
            call("ax_preflight", "/p/app", "cli", None),
            call("ax_preflight", "/p/app", "cli", None),
            call("ax_explore", "/p/other", "mcp", Some(5000)),
        ] {
            record_mcp_call(record).await.unwrap();
        }

        let savings = project_savings_month(Path::new("/p/app")).await.unwrap();

        assert_eq!(savings["period"], "month_to_date");
        assert_eq!(savings["calls"], 5);
        assert_eq!(savings["graphCalls"], 2);
        assert_eq!(savings["callsWithSavings"], 2);
        assert_eq!(savings["cliCalls"], 3);
        assert_eq!(savings["tokensSaved"], 1000);
        assert_eq!(savings["withoutAxTokens"], 1200);
        assert_eq!(savings["sentTokens"], 200);
        let expected = input_cost_usd(1000, reference_pricing());
        assert!(expected > 0.0);
        assert_eq!(savings["costSavedUsd"].as_f64().unwrap(), expected);
        assert_eq!(savings["referenceModel"], pricing_info().reference_model);
        assert_eq!(
            savings["topTools"],
            json!([
                { "tool": "ax_preflight", "calls": 3 },
                { "tool": "ax_explore", "calls": 1 },
                { "tool": "ax_node", "calls": 1 },
            ])
        );
        assert_eq!(
            project_savings_line(&savings),
            format!("Saved this month: 1000 tokens (${expected:.2}), 2 graph calls of 5 calls")
        );
    }

    // B2
    #[tokio::test]
    async fn project_savings_are_zero_without_calls() {
        let _env = UsageDbEnv::new().await;
        let savings = project_savings_month(Path::new("/p/empty")).await.unwrap();
        for key in [
            "calls",
            "graphCalls",
            "callsWithSavings",
            "cliCalls",
            "tokensSaved",
            "withoutAxTokens",
            "sentTokens",
        ] {
            assert_eq!(savings[key], 0, "{key}");
        }
        assert_eq!(savings["costSavedUsd"], 0.0);
        assert_eq!(savings["topTools"], json!([]));
    }
}

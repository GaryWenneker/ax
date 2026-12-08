//! SPEC-11 U8, scenario 12: each hot read uses its index. The queries are
//! the ones the code runs (the same constants and builders), planned with
//! `EXPLAIN QUERY PLAN` on a migrated store. With `AX_EXPLAIN_OUT` set to a
//! file path, the plans are written there for the evidence.

use crate::runs::RunFilter;
use crate::{events, health, runs, workflow};

/// One hot read: its name, the SQL the code runs, and the index its plan
/// must name.
struct HotRead {
    name: &'static str,
    sql: String,
    index: &'static str,
}

fn hot_reads() -> Vec<HotRead> {
    let filter = |agent: Option<&str>, schedule: Option<&str>| RunFilter {
        agent: agent.map(str::to_string),
        schedule: schedule.map(str::to_string),
        ..RunFilter::default()
    };
    vec![
        HotRead {
            name: "runs, newest first (runs page, overview window)",
            sql: runs::list_runs_sql(&filter(None, None)),
            index: "orch_runs_created",
        },
        HotRead {
            name: "runs of an agent, newest first",
            sql: runs::list_runs_sql(&filter(Some("a"), None)),
            index: "orch_runs_agent",
        },
        HotRead {
            name: "runs of a schedule, newest first",
            sql: runs::list_runs_sql(&filter(None, Some("s"))),
            index: "orch_runs_schedule",
        },
        HotRead {
            name: "runs page: a state, newest first",
            sql: runs::list_runs_sql(&RunFilter {
                state: Some("failed".into()),
                ..RunFilter::default()
            }),
            index: "orch_runs_state",
        },
        HotRead {
            name: "runs page: a date range, newest first",
            sql: runs::list_runs_sql(&RunFilter {
                from: Some(1),
                to: Some(2),
                ..RunFilter::default()
            }),
            index: "orch_runs_created",
        },
        HotRead {
            name: "runs page: a state and a date range",
            sql: runs::list_runs_sql(&RunFilter {
                state: Some("failed".into()),
                from: Some(1),
                to: Some(2),
                ..RunFilter::default()
            }),
            index: "orch_runs_state",
        },
        HotRead {
            name: "runs page: trigger, vendor and text, the next page",
            sql: runs::list_runs_sql(&RunFilter {
                trigger: Some("manual".into()),
                vendor: Some("claude".into()),
                text: Some("x".into()),
                cursor: Some("5:a".into()),
                ..RunFilter::default()
            }),
            index: "orch_runs_created",
        },
        HotRead {
            name: "runs page: an agent, the next page",
            sql: runs::list_runs_sql(&RunFilter {
                agent: Some("a".into()),
                cursor: Some("5:a".into()),
                ..RunFilter::default()
            }),
            index: "orch_runs_agent",
        },
        HotRead {
            name: "runs of a schedule in the last hour (maxRunsPerHour)",
            sql: runs::SCHEDULE_RUNS_LAST_HOUR_SQL.to_string(),
            index: "orch_runs_schedule",
        },
        HotRead {
            name: "runs of a workflow run",
            sql: workflow::RUNS_OF_WORKFLOW_RUN_SQL.to_string(),
            index: "orch_runs_workflow_run",
        },
        HotRead {
            name: "runs started in a budget period (scoped limits)",
            sql: runs::STARTED_SQL.to_string(),
            index: "orch_runs_created",
        },
        HotRead {
            name: "money spent in a budget period (ledger)",
            sql: runs::SPENT_SQL.to_string(),
            index: "orch_budget_ledger_at",
        },
        HotRead {
            name: "ledger rows of one run",
            sql: runs::LEDGER_OF_RUN_SQL.to_string(),
            index: "sqlite_autoindex_orch_budget_ledger_1",
        },
        HotRead {
            name: "events waiting to be handled",
            sql: events::PENDING_SQL.to_string(),
            index: "orch_events_pending",
        },
        HotRead {
            name: "events, newest first",
            sql: events::query_sql(&events::EventQuery::default()),
            index: "orch_events_at",
        },
        HotRead {
            name: "events of a type, newest first",
            sql: events::query_sql(&events::EventQuery {
                r#type: Some("custom.a".into()),
                ..events::EventQuery::default()
            }),
            index: "orch_events_type",
        },
        HotRead {
            name: "workflow runs, newest first",
            sql: workflow::history_sql(false),
            index: "orch_workflow_runs_created",
        },
        HotRead {
            name: "workflow runs of a workflow, newest first",
            sql: workflow::history_sql(true),
            index: "orch_workflow_runs_workflow",
        },
        HotRead {
            name: "health: runs per active state",
            sql: health::STATE_COUNTS_SQL.to_string(),
            index: "orch_runs_state",
        },
        HotRead {
            name: "health: blocked runs",
            sql: health::BLOCKED_COUNT_SQL.to_string(),
            index: "orch_runs_state",
        },
        HotRead {
            name: "retention: runs that ended before the cutoff",
            sql: runs::PRUNE_RUNS_SQL.to_string(),
            index: "orch_runs_ended",
        },
    ]
}

#[tokio::test]
async fn each_hot_read_uses_its_index() {
    let dir = tempfile::tempdir().unwrap();
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(dir.path().join("ax.db"))
                .create_if_missing(true),
        )
        .await
        .unwrap();
    crate::ensure_schema(&pool).await.unwrap();
    let version: String = sqlx::query_scalar("SELECT sqlite_version()")
        .fetch_one(&pool)
        .await
        .unwrap();
    let mut out = format!(
        "EXPLAIN QUERY PLAN of the orchestration hot reads (SPEC-11 U8, scenario 12)\n\
         Store: a new store migrated to schema step {}; SQLite {version}.\n\
         Generated by `cargo test -p ax-orchestrator --lib plans` with AX_EXPLAIN_OUT set.\n",
        crate::SCHEMA_VERSION
    );
    let mut missing = Vec::new();
    for read in hot_reads() {
        let rows: Vec<(i64, i64, i64, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "EXPLAIN QUERY PLAN {}",
            read.sql
        )))
        .fetch_all(&pool)
        .await
        .unwrap_or_else(|error| panic!("{}: {error}\n{}", read.name, read.sql));
        let plan: Vec<String> = rows.into_iter().map(|row| row.3).collect();
        let sql = read.sql.split_whitespace().collect::<Vec<_>>().join(" ");
        out.push_str(&format!(
            "\n## {}\nexpected index: {}\nsql: {sql}\n",
            read.name, read.index
        ));
        for line in &plan {
            out.push_str(&format!("  {line}\n"));
        }
        let named = format!("INDEX {}", read.index);
        let uses = plan.iter().any(|line| {
            line.split(&named)
                .nth(1)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
        });
        // No table read whole: every SCAN goes through an index.
        let full_scan = plan
            .iter()
            .any(|line| line.starts_with("SCAN ") && !line.contains(" USING "));
        if !uses || full_scan {
            missing.push(format!("{}: {plan:?}", read.name));
        }
    }
    if let Ok(path) = std::env::var("AX_EXPLAIN_OUT") {
        std::fs::write(path, &out).unwrap();
    }
    assert!(missing.is_empty(), "{missing:#?}\n{out}");
}

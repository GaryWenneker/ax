//! SPEC-09 C5, end to end through ax-mcp: a tool call made by an MCP server
//! process that carries an active run's `AX_RUN_ID` marks what it writes as
//! that run's, and `sources::poll` turns the write into an event caused by
//! the run. The same write from a process without the variable has no cause.
//!
//! The variable is set only on a child process (this test binary re-run as
//! `probe_remember_as_a_run`), so no test in this process sees it and no
//! environment lock is needed.
#![cfg(feature = "orchestration")]

use ax_mcp::ToolHandler;
use serde_json::json;

const PROBE_ROOT: &str = "AX_ATTRIBUTION_PROBE_ROOT";
const PROBE_OUT: &str = "AX_ATTRIBUTION_PROBE_OUT";
const PROBE: &str = "probe_remember_as_a_run";

fn isolate() {
    static HOME: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    let home = HOME.get_or_init(|| tempfile::tempdir().unwrap());
    std::env::set_var("AX_HOME_DIR", home.path());
    std::env::set_var("AX_USAGE_DB", home.path().join("usage.db"));
}

/// Not a test on its own: the MCP server of a run, started by the test
/// below. It stores one memory through `ax_remember` and writes its id.
#[tokio::test]
async fn probe_remember_as_a_run() {
    let (Some(root), Some(out)) = (std::env::var_os(PROBE_ROOT), std::env::var_os(PROBE_OUT))
    else {
        return;
    };
    isolate();
    let mut ax = ax_core::Ax::open(std::path::Path::new(&root))
        .await
        .unwrap();
    let title = std::path::Path::new(&out)
        .file_stem()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let stored = ToolHandler::call_tool(
        &mut ax,
        "ax_remember",
        json!({"title": title, "body": "A decision.", "kind": "decision"}),
    )
    .await
    .unwrap();
    let id = stored["structuredContent"]["id"]
        .as_str()
        .or_else(|| stored["id"].as_str())
        .expect("memory id")
        .to_string();
    std::fs::write(out, id).unwrap();
}

/// Run the probe as a child, with `AX_RUN_ID` set to `run` or unset.
fn remember(root: &std::path::Path, name: &str, run: Option<&str>) -> String {
    let out = root.join(format!("{name}.id"));
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command
        .args([PROBE, "--exact", "--test-threads=1"])
        .env(PROBE_ROOT, root)
        .env(PROBE_OUT, &out)
        .env_remove("AX_RUN_TOKEN")
        .env_remove("AX_RUN_ID");
    if let Some(run) = run {
        command.env("AX_RUN_ID", run);
    }
    let done = command.output().unwrap();
    assert!(
        done.status.success(),
        "{}{}",
        String::from_utf8_lossy(&done.stdout),
        String::from_utf8_lossy(&done.stderr)
    );
    std::fs::read_to_string(out).expect("the probe ran")
}

#[tokio::test]
async fn a_memory_written_through_mcp_by_a_run_is_an_event_caused_by_that_run() {
    if std::env::var_os(PROBE_ROOT).is_some() {
        return;
    }
    isolate();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let ax = ax_core::Ax::init(root).await.unwrap();
    let pool = ax.db_pool().clone();
    drop(ax);
    ax_orchestrator::ensure_schema(&pool).await.unwrap();
    // An active run of the agent `writer`, as a worker leaves it while the
    // agent's process runs.
    sqlx::query(
        "INSERT INTO orch_runs (id, agent_id, state, trigger_kind, created_at, event_depth)
         VALUES ('run-1', 'writer', 'running', 'manual', ?1, 0)",
    )
    .bind(ax_orchestrator::runs::now_ms())
    .execute(&pool)
    .await
    .unwrap();
    // The first look sets the source positions; nothing before it is an event.
    ax_orchestrator::sources::poll(&pool, root).await.unwrap();

    let by_run = remember(root, "by-run", Some("run-1"));
    let by_person = remember(root, "by-person", None);
    let marks: Vec<(String, String)> =
        sqlx::query_as("SELECT position, run_id FROM orch_write_marks WHERE source = 'memory'")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(marks.len(), 1, "{marks:?}");
    assert!(marks[0].0.ends_with(&format!(":{by_run}")), "{marks:?}");
    assert_eq!(marks[0].1, "run-1");

    let found = ax_orchestrator::sources::poll(&pool, root).await.unwrap();
    let event_of = |id: &str| {
        found
            .iter()
            .find(|event| event.r#type == "memory.changed" && event.payload["id"] == id)
            .unwrap_or_else(|| panic!("no event for {id}: {found:?}"))
            .clone()
    };
    let caused = event_of(&by_run);
    assert_eq!(caused.causation_run.as_deref(), Some("run-1"));
    assert_eq!(caused.origin_agent.as_deref(), Some("writer"));
    assert_eq!(caused.depth, 1);
    let free = event_of(&by_person);
    assert_eq!(free.causation_run, None, "a person's write has no cause");
    assert_eq!(free.depth, 0);
}

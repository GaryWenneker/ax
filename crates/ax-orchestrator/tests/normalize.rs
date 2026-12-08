//! SPEC-06 slice 06-D, scenario 6: a vendor's output is normalized into its
//! result, cost, turns and session; the raw output stays in the logs.
//!
//! The fixtures are written from Claude Code's documented JSON shape, not
//! recorded (see `fixtures/claude/README.md`).

use ax_orchestrator::exec::{self, Enforced, ExecOptions, ShellRuntime, VendorAdapter};
use ax_orchestrator::runs::{self, NewRun, RunState};
use ax_orchestrator::vendor::{ClaudeCode, NormalizedOutput};
use ax_orchestrator::{AgentDefinition, Registry, Scope};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/claude")
        .join(name)
}

fn read(name: &str) -> String {
    std::fs::read_to_string(fixture(name)).unwrap()
}

#[test]
fn claude_code_output_is_normalized_from_its_json() {
    let done = ClaudeCode.normalize_output(&read("success.json")).unwrap();
    assert_eq!(
        done,
        NormalizedOutput {
            result: Some("The answer is 42.".into()),
            session_id: Some("6f1c2b9e-0d4a-4c51-9a7e-2b8c1d3e4f50".into()),
            cost_usd: Some(0.0031),
            turns: Some(1),
        }
    );
    let usage = ClaudeCode.usage(&read("success.json")).unwrap();
    assert_eq!((usage.cost_usd, usage.turns), (Some(0.0031), Some(1)));

    // The error arm has no result; the rest is still read.
    let stopped = ClaudeCode
        .normalize_output(&read("max-turns.json"))
        .unwrap();
    assert_eq!(stopped.result, None);
    assert_eq!(stopped.turns, Some(2));
    assert_eq!(stopped.cost_usd, Some(0.0102));
    assert_eq!(
        stopped.session_id.as_deref(),
        Some("0b7d6e5f-1a2b-4c3d-8e9f-a0b1c2d3e4f5")
    );

    // Not a JSON object, or fields of another type: nothing is known, and
    // nothing fails.
    for text in [
        "plain text answer",
        "[1, 2]",
        "{\"result\": 7, \"num_turns\": \"two\", \"total_cost_usd\": \"cheap\"}",
        "",
    ] {
        let unknown = ClaudeCode.normalize_output(text).unwrap();
        assert_eq!(unknown, NormalizedOutput::default(), "{text}");
    }
}

/// A shell runtime whose output is read as Claude Code's.
struct AsClaude(ShellRuntime);

impl VendorAdapter for AsClaude {
    fn id(&self) -> &str {
        self.0.id()
    }
    fn enforced(&self) -> Enforced {
        self.0.enforced()
    }
    fn execute(
        &self,
        agent: &ax_orchestrator::ResolvedAgent,
        prompt: &str,
    ) -> ax_orchestrator::Result<exec::CommandSpec> {
        self.0.execute(agent, prompt)
    }
    fn normalize_output(&self, stdout: &str) -> ax_orchestrator::Result<NormalizedOutput> {
        ClaudeCode.normalize_output(stdout)
    }
    fn usage(&self, stdout: &str) -> ax_orchestrator::Result<ax_orchestrator::vendor::Usage> {
        ClaudeCode.usage(stdout)
    }
}

async fn connect(path: &Path) -> sqlx::SqlitePool {
    SqlitePoolOptions::new()
        .connect_with(
            SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal),
        )
        .await
        .unwrap()
}

async fn run_with(script: &str) -> (runs::Run, Vec<runs::LogLine>) {
    let dir = tempfile::tempdir().unwrap();
    let pool = connect(&dir.path().join("ax.db")).await;
    let registry = Registry::new(
        connect(&dir.path().join("global.db")).await,
        Some(pool.clone()),
    )
    .with_module(std::sync::Arc::new(ax_orchestrator::ModuleStatus::on()))
    .with_runtime("mock");
    let definition: AgentDefinition = serde_json::from_value(json!({
        "id": "answer", "name": "answer", "vendor": "mock",
        "permissions": { "filesystem": "write", "network": "any", "gitCommit": true,
                         "gitPush": true, "deploy": true },
        "grants": { "git": "unenforced-accepted", "deploy": "unenforced-accepted" } }))
    .unwrap();
    registry
        .create(Scope::Project, definition, "gary")
        .await
        .unwrap();
    registry.set_enabled("answer", true).await.unwrap();
    runs::create_run(
        &registry,
        NewRun {
            agent_id: "answer".into(),
            prompt: "task".into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await
    .unwrap();
    let options = ExecOptions {
        poll: Duration::from_millis(50),
        kill_grace: Duration::from_millis(300),
        worktrees: false,
        ..ExecOptions::local(dir.path(), true)
    };
    let runtime = AsClaude(ShellRuntime {
        vendor: "mock".into(),
        script: script.into(),
        enforced: Enforced::default(),
    });
    let run = exec::work_once(&registry, &options, Some(&runtime))
        .await
        .unwrap()
        .unwrap();
    let logs = runs::logs(&pool, &run.id, 0).await.unwrap();
    (run, logs)
}

#[tokio::test]
async fn a_run_stores_the_result_text_and_keeps_the_raw_json_in_its_logs() {
    let script = format!("cat '{}'", fixture("success.json").display());
    let (run, logs) = run_with(&script).await;
    assert_eq!(run.state, RunState::Completed, "{:?}", run.error);
    assert_eq!(run.output.as_deref(), Some("The answer is 42."));
    assert_eq!(run.cost_usd, Some(0.0031));
    assert_eq!(run.cost_kind, "reported");
    assert_eq!(run.turns, Some(1));
    assert_eq!(
        run.vendor_session.as_deref(),
        Some("6f1c2b9e-0d4a-4c51-9a7e-2b8c1d3e4f50")
    );
    assert!(
        logs.iter()
            .any(|line| line.stream == "stdout" && line.text.contains("\"total_cost_usd\"")),
        "{logs:?}"
    );
}

#[tokio::test]
async fn a_run_without_a_result_keeps_its_stdout_as_output() {
    // The error arm: no result text, so the output is the stdout as before,
    // while cost, turns and session are still stored.
    let script = format!("cat '{}'", fixture("max-turns.json").display());
    let (run, _) = run_with(&script).await;
    assert!(run.output.as_deref().unwrap().contains("error_max_turns"));
    assert_eq!(run.turns, Some(2));
    assert_eq!(run.cost_kind, "reported");

    // Not JSON: the text, and nothing else is known.
    let (run, _) = run_with("echo plain text answer").await;
    assert_eq!(run.state, RunState::Completed, "{:?}", run.error);
    assert_eq!(
        run.output.as_deref().map(str::trim),
        Some("plain text answer")
    );
    assert_eq!(
        (run.cost_usd, run.turns, run.vendor_session),
        (None, None, None)
    );
    assert_eq!(run.cost_kind, "unknown");
}

//! SPEC-06 slice 06-C: the matrix schema (scenario 4), the claimed tool
//! restriction (scenario 5) and the other vendors (scenario 9).

use ax_orchestrator::exec::{self, Enforced, ExecOptions, ShellRuntime, VendorAdapter};
use ax_orchestrator::runs::{self, NewRun, RunState};
use ax_orchestrator::vendor::{self, ClaudeCode, CLAIMED};
use ax_orchestrator::{AgentDefinition, Error, Registry, Scope};
use serde_json::{json, Value};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use std::path::Path;
use std::time::Duration;

fn with_cell(state: &str, source: Value) -> Value {
    let mut matrix = vendor::matrix().unwrap();
    matrix["vendors"][0]["capabilities"]["subagents"] = json!({ "state": state, "source": source });
    matrix
}

/// Scenario 4: a `supported` or `partial` cell needs a URL or a recorded run.
#[test]
fn the_matrix_schema_refuses_a_claim_without_a_proper_source() {
    assert_eq!(
        vendor::check_matrix(&vendor::matrix().unwrap()),
        Vec::<String>::new()
    );

    for (state, source) in [
        ("supported", Value::Null),
        ("supported", json!("Observed 2026-11-29: it loaded")),
        ("partial", json!("")),
        ("partial", json!("run:")),
        ("supported", json!("run:evidence/claude.md")),
        ("supported", json!("http://example.com/docs")),
        ("unknown_state", Value::Null),
        (
            "not_verified",
            json!("free text behind a not_verified cell"),
        ),
    ] {
        let problems = vendor::check_matrix(&with_cell(state, source.clone()));
        assert!(
            problems
                .iter()
                .any(|p| p.contains("claude") && p.contains("subagents")),
            "{state} {source} passed: {problems:?}"
        );
    }
    for source in [
        "https://code.claude.com/docs/en/sub-agents",
        "run:evidence/record-claude.json#subagents",
    ] {
        assert_eq!(
            vendor::check_matrix(&with_cell("supported", json!(source))),
            Vec::<String>::new(),
            "{source}"
        );
    }

    // A cell with another key, or a vendor-level claim no cell backs.
    let mut extra = vendor::matrix().unwrap();
    extra["vendors"][0]["capabilities"]["subagents"]["note"] = json!("x");
    assert!(!vendor::check_matrix(&extra).is_empty());
    let mut level = vendor::matrix().unwrap();
    level["vendors"][1]["configuration"] = json!("supported");
    assert!(vendor::check_matrix(&level)
        .iter()
        .any(|p| p.contains("copilot") && p.contains("configuration")));
    // An enforcement label is the claim or a sourced verification.
    let mut label = vendor::matrix().unwrap();
    label["vendors"][0]["enforcement"]["tools"] = json!("enforced");
    assert!(!vendor::check_matrix(&label).is_empty());
}

/// Q6-2: the Claude cells that had free-text sources are `not_verified`, and
/// scenario 9: every other vendor's cell is too.
#[test]
fn no_cell_claims_more_than_its_source_and_other_vendors_are_not_verified() {
    let matrix = vendor::matrix().unwrap();
    for entry in matrix["vendors"].as_array().unwrap() {
        let id = entry["id"].as_str().unwrap();
        for (name, cell) in entry["capabilities"].as_object().unwrap() {
            if id != "claude" {
                assert_eq!(cell["state"], "not_verified", "{id} {name}");
            }
            assert!(
                !cell["source"]
                    .as_str()
                    .is_some_and(|s| s.starts_with("Observed")),
                "{id} {name}"
            );
        }
        if id != "claude" {
            assert!(
                matches!(vendor::adapter(id).err(), Some(Error::Unsupported(..))),
                "{id}"
            );
        }
    }
}

/// Scenario 5, the capabilities half.
#[test]
fn claude_code_reports_its_tool_restriction_as_a_claim() {
    let entry = vendor::matrix_entry("claude").unwrap();
    assert_eq!(entry["enforcement"]["tools"], CLAIMED);
    assert_eq!(
        ClaudeCode.capabilities().unwrap()["enforcement"]["tools"],
        CLAIMED
    );
    assert_eq!(ClaudeCode.claims(), json!({ "tools": CLAIMED }));
    // The gate still counts it as enforced: no current run is blocked.
    assert!(ClaudeCode.enforced().tools);
    // A vendor without claims has none.
    let shell = ShellRuntime {
        vendor: "mock".into(),
        script: String::new(),
        enforced: Enforced::default(),
    };
    assert_eq!(shell.claims(), json!({}));
}

/// A test runtime that enforces tools by claim, as Claude Code does.
struct Claiming(ShellRuntime);

impl VendorAdapter for Claiming {
    fn id(&self) -> &str {
        self.0.id()
    }
    fn enforced(&self) -> Enforced {
        ClaudeCode.enforced()
    }
    fn claims(&self) -> Value {
        ClaudeCode.claims()
    }
    fn execute(
        &self,
        agent: &ax_orchestrator::ResolvedAgent,
        prompt: &str,
    ) -> ax_orchestrator::Result<exec::CommandSpec> {
        self.0.execute(agent, prompt)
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

/// Scenario 5, the run half: an agent with a tool list runs, and its snapshot
/// says the restriction is claimed, not verified.
#[tokio::test]
async fn a_run_with_a_tool_list_is_not_blocked_and_its_snapshot_names_the_claim() {
    let dir = tempfile::tempdir().unwrap();
    let pool = connect(&dir.path().join("ax.db")).await;
    let registry = Registry::new(
        connect(&dir.path().join("global.db")).await,
        Some(pool.clone()),
    )
    .with_module(std::sync::Arc::new(ax_orchestrator::ModuleStatus::on()))
    .with_runtime("mock");
    let definition: AgentDefinition = serde_json::from_value(json!({
        "id": "reader", "name": "reader", "vendor": "mock",
        "permissions": { "filesystem": "write", "network": "any", "gitCommit": true,
                         "gitPush": true, "deploy": true },
        "grants": { "git": "unenforced-accepted", "deploy": "unenforced-accepted" },
        "tools": { "allow": ["read"], "deny": ["bash"] } }))
    .unwrap();
    registry
        .create(Scope::Project, definition, "gary")
        .await
        .unwrap();
    registry.set_enabled("reader", true).await.unwrap();
    runs::create_run(
        &registry,
        NewRun {
            agent_id: "reader".into(),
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
    let runtime = Claiming(ShellRuntime {
        vendor: "mock".into(),
        script: "echo done".into(),
        enforced: Enforced::default(),
    });
    let run = exec::work_once(&registry, &options, Some(&runtime))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(run.state, RunState::Completed, "{:?}", run.error);
    let text: String = sqlx::query_scalar("SELECT snapshot FROM orch_runs WHERE id = ?1")
        .bind(&run.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    let snapshot: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(snapshot["enforcement"], json!({ "tools": CLAIMED }));
    // Only the granted git and deploy controls go unenforced; tools is not
    // among them, because the vendor's claim counts.
    let accepted = snapshot["unenforcedAccepted"].to_string();
    assert!(!accepted.contains("tool"), "{accepted}");
}

//! SPEC-05 slice 05-F: a context that fails, the sealed context manifest and
//! the replay modes (scenarios 22–24, the orchestrator side).

use ax_orchestrator::exec::{
    self, BuiltContext, ContextProvider, Enforced, ExecOptions, ShellRuntime,
};
use ax_orchestrator::runs::{self, NewRun, RunState};
use ax_orchestrator::{
    canonical_json, content_hash, AgentDefinition, Registry, ResolvedAgent, Scope,
};
use serde_json::{json, Value};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

struct Fixture {
    dir: tempfile::TempDir,
    pool: sqlx::SqlitePool,
    registry: Registry,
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

async fn fixture(extra: Value) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let pool = connect(&dir.path().join("ax.db")).await;
    let registry = Registry::new(
        connect(&dir.path().join("global.db")).await,
        Some(pool.clone()),
    )
    .with_module(Arc::new(ax_orchestrator::ModuleStatus::on()))
    .with_runtime("mock");
    let mut body = json!({
        "id": "worker", "name": "worker", "vendor": "mock",
        "permissions": { "filesystem": "write", "network": "any" } });
    body.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    let definition: AgentDefinition = serde_json::from_value(body).unwrap();
    registry
        .create(Scope::Project, definition, "gary")
        .await
        .unwrap();
    registry.set_enabled("worker", true).await.unwrap();
    Fixture {
        dir,
        pool,
        registry,
    }
}

/// A provider that answers with a fixed context, or fails, and counts calls.
struct Provider {
    answer: Result<String, String>,
    calls: Arc<AtomicUsize>,
}

impl ContextProvider for Provider {
    fn context<'a>(
        &'a self,
        _agent: &'a ResolvedAgent,
        _prompt: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Option<BuiltContext>, String>> + Send + 'a>,
    > {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.answer.clone().map(|text| {
                Some(BuiltContext {
                    text,
                    matched_rules: vec!["no-secrets".into()],
                    matched_skills: vec!["review".into()],
                    budget: json!({ "limit": 8000, "used": 12 }),
                })
            })
        })
    }
}

fn options(f: &Fixture, answer: Result<&str, &str>, calls: &Arc<AtomicUsize>) -> ExecOptions {
    ExecOptions {
        poll: Duration::from_millis(50),
        kill_grace: Duration::from_millis(300),
        worktrees: false,
        context: Some(Arc::new(Provider {
            answer: answer.map(str::to_string).map_err(str::to_string),
            calls: calls.clone(),
        })),
        ..ExecOptions::local(f.dir.path(), true)
    }
}

fn shell() -> ShellRuntime {
    ShellRuntime {
        vendor: "mock".into(),
        script: "cat > /dev/null; echo done".into(),
        enforced: Enforced::all(),
    }
}

async fn run(f: &Fixture, options: &ExecOptions) -> runs::Run {
    runs::create_run(
        &f.registry,
        NewRun {
            agent_id: "worker".into(),
            prompt: "task".into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await
    .unwrap();
    exec::work_once(&f.registry, options, Some(&shell()))
        .await
        .unwrap()
        .unwrap()
}

/// Scenario 22 (the run side): a context that cannot be built is recorded as
/// a run event and the run goes on; with `context.required` it fails.
#[tokio::test]
async fn a_failed_context_is_recorded_and_fails_a_run_that_requires_it() {
    let calls = Arc::new(AtomicUsize::new(0));
    let f = fixture(json!({})).await;
    let done = run(&f, &options(&f, Err("the index is broken"), &calls)).await;
    assert_eq!(done.state, RunState::Completed, "{done:?}");
    let events = runs::events(&f.pool, &done.id).await.unwrap();
    assert!(
        events
            .iter()
            .any(|event| event.message == "context failed: the index is broken"),
        "{events:?}"
    );
    let f = fixture(json!({ "context": { "required": true, "maxTokens": 2000 } })).await;
    let failed = run(&f, &options(&f, Err("the index is broken"), &calls)).await;
    assert_eq!(failed.state, RunState::Failed, "{failed:?}");
    assert_eq!(
        failed.error.as_deref(),
        Some("context failed: the index is broken")
    );
}

/// Scenario 23: the manifest is a row of its own, linked from the run, with
/// the matched rules and skills and the budget; its hash computes again from
/// its body. Prune removes it with the snapshot.
#[tokio::test]
async fn the_manifest_is_sealed_and_pruned_with_the_snapshot() {
    let calls = Arc::new(AtomicUsize::new(0));
    let f = fixture(json!({})).await;
    let done = run(&f, &options(&f, Ok("project notes"), &calls)).await;
    assert_eq!(done.state, RunState::Completed, "{done:?}");
    let (id, hash, body) = runs::manifest(&f.pool, &done.id).await.unwrap().unwrap();
    assert!(!id.is_empty());
    assert_eq!(content_hash(&canonical_json(&body).unwrap()), hash);
    assert_eq!(done.snapshot_hash.as_deref(), Some(hash.as_str()));
    let mut keys: Vec<&str> = body
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "agent",
            "agentVersion",
            "context",
            "contextBudget",
            "contextHash",
            "enforcement",
            "envPassed",
            "envWithheld",
            "grantsUsed",
            "matchedRules",
            "matchedSkills",
            "prompt",
            "replayMode",
            "replayOf",
            "repositoryRevision",
            "runId",
            "scheduleId",
            "trigger",
            "unenforcedAccepted",
            "vendor",
            "workflowRunId",
        ]
    );
    assert_eq!(body["matchedRules"], json!(["no-secrets"]));
    assert_eq!(body["matchedSkills"], json!(["review"]));
    assert_eq!(body["contextBudget"]["limit"], json!(8000));
    assert_eq!(body["context"], json!("project notes"));
    assert_eq!(runs::sealed_body(&f.pool, &done.id).await.unwrap(), body);
    runs::prune(&f.pool, i64::MAX).await.unwrap();
    assert!(runs::manifest(&f.pool, &done.id).await.unwrap().is_none());
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM orch_context_manifests")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

/// Scenario 24: `original` reuses the manifest's context without building it
/// again; `latest` builds it again. Another vendor is refused while its
/// matrix cell is not `supported`, and the cell is named.
#[tokio::test]
async fn replay_modes_reuse_or_rebuild_the_context() {
    let calls = Arc::new(AtomicUsize::new(0));
    let f = fixture(json!({})).await;
    let first = run(&f, &options(&f, Ok("first context"), &calls)).await;
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    // A later context differs; `original` must not see it.
    let later = options(&f, Ok("later context"), &calls);
    runs::replay(&f.registry, &first.id, "original", None, "gary")
        .await
        .unwrap();
    let original = exec::work_once(&f.registry, &later, Some(&shell()))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(original.state, RunState::Completed, "{original:?}");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "original built the context again"
    );
    let body = runs::sealed_body(&f.pool, &original.id).await.unwrap();
    assert_eq!(body["context"], json!("first context"));
    assert_eq!(body["matchedRules"], json!(["no-secrets"]));
    runs::replay(&f.registry, &first.id, "latest", None, "gary")
        .await
        .unwrap();
    let latest = exec::work_once(&f.registry, &later, Some(&shell()))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    let body = runs::sealed_body(&f.pool, &latest.id).await.unwrap();
    assert_eq!(body["context"], json!("later context"));
    let refused = runs::replay(
        &f.registry,
        &first.id,
        "latest",
        Some("codex".into()),
        "gary",
    )
    .await
    .unwrap_err();
    assert_eq!(
        refused.to_string(),
        "a replay with vendor codex is refused: its matrix cell nonInteractiveExecution is not_verified, not supported"
    );
}

/// Scenario 24, the wording: a replay reproduces the context, never the
/// output, and nothing says otherwise.
#[test]
fn nothing_promises_a_reproducible_output() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let files = [
        "crates/ax-orchestrator/src/runs.rs",
        "crates/ax-orchestrator/src/exec.rs",
        "crates/ax-cli/src/commands/orch.rs",
        "site/src/content/docs/guides/agent-orchestration.md",
        "README.md",
    ];
    for file in files {
        let text = std::fs::read_to_string(root.join(file))
            .unwrap()
            .to_lowercase();
        assert!(
            !text.contains(&["output", " reproducible"].concat()),
            "{file}"
        );
    }
    let cli = std::fs::read_to_string(root.join("crates/ax-cli/src/commands/orch.rs")).unwrap();
    assert!(cli.contains("context reproducible"));
}

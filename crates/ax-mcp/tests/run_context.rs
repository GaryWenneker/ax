//! SPEC-05 slice 05-F: an agent run's context comes from the preflight engine
//! (scenarios 22 and 25, the engine side).

use ax_core::Ax;
use ax_mcp::orchestration_host::AxContext;
use ax_mcp::tools::{run_context, RunSelectors};
use ax_mcp::ToolHandler;
use ax_orchestrator::exec::ContextProvider;
use ax_orchestrator::{AgentDefinition, ModuleStatus, Registry, Scope};
use serde_json::{json, Value};
use std::sync::Arc;

const RULE: &str = "Never print a credential, not even in a test fixture.";

/// The home and usage database of this test binary are temporary.
fn isolate() {
    static BASE: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    let base = BASE.get_or_init(|| tempfile::tempdir().unwrap());
    std::fs::create_dir_all(base.path().join("home")).unwrap();
    std::env::set_var("AX_HOME_DIR", base.path().join("home"));
    std::env::set_var("AX_USAGE_DB", base.path().join("usage.db"));
}

/// A project with one rule that the task text does not match.
async fn project() -> (tempfile::TempDir, Ax) {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    let ax = Ax::init(dir.path()).await.unwrap();
    let rules = dir.path().join(".agents/rules");
    std::fs::create_dir_all(&rules).unwrap();
    std::fs::write(
        rules.join("no-secrets.mdc"),
        format!(
            "---\nid: no-secrets\nlevel: WARNING\ndescription: credentials in output\n\
             triggers: [\"credential leak\"]\n---\n{RULE}\n"
        ),
    )
    .unwrap();
    ax_policy::index_policy(ax.db_pool(), dir.path(), true)
        .await
        .unwrap();
    (dir, ax)
}

/// Scenario 22: an agent that names `no-secrets` gets it, whatever its task
/// says, and the manifest's matched rules say so.
#[tokio::test]
async fn the_rules_an_agent_names_reach_its_context() {
    let (dir, ax) = project().await;
    let global = tempfile::tempdir().unwrap();
    let global = sqlx::SqlitePool::connect(&format!(
        "sqlite://{}?mode=rwc",
        global.path().join("global.db").display()
    ))
    .await
    .unwrap();
    let registry =
        Registry::new(global, Some(ax.db_pool().clone())).with_module(Arc::new(ModuleStatus::on()));
    let definition: AgentDefinition = serde_json::from_value(json!({
        "id": "fixer", "name": "fixer", "description": "Fixes typos",
        "rules": ["no-secrets"], "context": { "maxTokens": 4000 } }))
    .unwrap();
    registry
        .create(Scope::Project, definition, "gary")
        .await
        .unwrap();
    let agent = registry.resolve("fixer", None).await.unwrap();
    let provider = AxContext {
        root: dir.path().to_path_buf(),
    };
    let built = provider
        .context(&agent, "Fix the typo in the README heading.")
        .await
        .unwrap()
        .unwrap();
    assert!(
        built.matched_rules.contains(&"no-secrets".to_string()),
        "{built:?}"
    );
    assert!(built.text.contains(RULE), "{}", built.text);
    assert_eq!(built.budget["limit"], json!(4000), "{}", built.budget);
}

/// Scenario 22: a broken index is an error that says so, never an empty
/// context.
#[tokio::test]
async fn a_broken_index_is_an_error() {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("not-a-project");
    std::fs::write(&file, "x").unwrap();
    let agent: ax_orchestrator::ResolvedAgent = {
        let (dir, ax) = project().await;
        let global = sqlx::SqlitePool::connect(&format!(
            "sqlite://{}?mode=rwc",
            dir.path().join("global.db").display()
        ))
        .await
        .unwrap();
        let registry = Registry::new(global, Some(ax.db_pool().clone()))
            .with_module(Arc::new(ModuleStatus::on()));
        let definition: AgentDefinition = serde_json::from_value(json!({
            "id": "fixer", "name": "fixer", "description": "Fixes typos" }))
        .unwrap();
        registry
            .create(Scope::Project, definition, "gary")
            .await
            .unwrap();
        registry.resolve("fixer", None).await.unwrap()
    };
    let error = AxContext { root: file }
        .context(&agent, "Fix the typo.")
        .await
        .unwrap_err();
    assert!(error.contains("cannot be opened"), "{error}");
    // A named rule that does not exist is an error too.
    let (_dir, mut ax) = project().await;
    let missing = run_context(
        &mut ax,
        "Fix the typo.",
        &RunSelectors {
            rules: vec!["ghost".into()],
            max_tokens: 4000,
            ..RunSelectors::default()
        },
    )
    .await
    .unwrap_err();
    assert_eq!(missing, "rule ghost not found");
}

/// Every row count of a SQLite database.
async fn counts(pool: &sqlx::SqlitePool) -> Vec<(String, i64)> {
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    let mut out = Vec::new();
    for table in tables {
        let count: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT COUNT(*) FROM \"{table}\""
        )))
        .fetch_one(pool)
        .await
        .unwrap();
        out.push((table, count));
    }
    out
}

async fn preflight_tokens(ax: &mut Ax, prompt: &str) -> (u64, usize) {
    let out: Value = ToolHandler::call_tool(ax, "ax_preflight", json!({ "prompt": prompt }))
        .await
        .unwrap();
    let used = out["contextBudget"]["used"]
        .as_u64()
        .or_else(|| out["contextBudget"]["tokens"].as_u64())
        .unwrap_or_default();
    (used, out["inject"].as_str().unwrap_or_default().len())
}

/// Scenario 25: ten run contexts write no row anywhere in the project store,
/// and an interactive preflight is the same before and after (±5 %).
#[tokio::test]
async fn run_contexts_leave_preflight_and_the_store_alone() {
    let (_dir, mut ax) = project().await;
    let prompt = "Explain how the parser handles a credential leak.";
    let (tokens_before, chars_before) = preflight_tokens(&mut ax, prompt).await;
    let rows_before = counts(ax.db_pool()).await;
    let started = std::time::Instant::now();
    for i in 0..10 {
        run_context(
            &mut ax,
            &format!("Fix typo number {i}."),
            &RunSelectors {
                rules: vec!["no-secrets".into()],
                max_tokens: 8000,
                ..RunSelectors::default()
            },
        )
        .await
        .unwrap();
    }
    let per_run = started.elapsed() / 10;
    assert_eq!(
        counts(ax.db_pool()).await,
        rows_before,
        "a run context wrote a row"
    );
    let (tokens_after, chars_after) = preflight_tokens(&mut ax, prompt).await;
    let within = |a: f64, b: f64| (a - b).abs() <= 0.05 * a.max(1.0);
    assert!(
        within(tokens_before as f64, tokens_after as f64),
        "{tokens_before} -> {tokens_after}"
    );
    assert!(
        within(chars_before as f64, chars_after as f64),
        "{chars_before} -> {chars_after}"
    );
    eprintln!(
        "preflight-cost: tokens {tokens_before} -> {tokens_after}, inject chars {chars_before} -> {chars_after}, run context {per_run:?} each"
    );
}

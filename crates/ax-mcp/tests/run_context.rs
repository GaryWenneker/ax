//! SPEC-05 slice 05-F: an agent run's context comes from the preflight engine
//! (scenarios 22 and 25, the engine side).
#![cfg(feature = "orchestration")]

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

/// SPEC-08 C1 (Q8-2): a project with a team rule that always applies, a rule
/// and a memory the task text matches, and a memory with the agent's tag.
async fn matching_project() -> (tempfile::TempDir, Ax) {
    let (dir, ax) = project().await;
    std::fs::write(
        dir.path().join(".agents/rules/team-base.mdc"),
        "---\nid: team-base\nlevel: WARNING\ndescription: team base\nalwaysApply: true\n---\nKeep commits small.\n",
    )
    .unwrap();
    ax_policy::index_policy(ax.db_pool(), dir.path(), true)
        .await
        .unwrap();
    ax_memory::remember(
        ax.db_pool(),
        ax_memory::RememberInput {
            title: "Credential leak in the parser tests".into(),
            body: "The parser tests once printed a credential leak; mask it.".into(),
            kind: Some("decision".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    ax_memory::remember(
        ax.db_pool(),
        ax_memory::RememberInput {
            title: "Release notes are written in English".into(),
            body: "Release notes stay in English.".into(),
            kind: Some("convention".into()),
            tags: vec!["agent-notes".into()],
            ..Default::default()
        },
    )
    .await
    .unwrap();
    (dir, ax)
}

const TASK: &str = "Look at the credential leak in the parser tests.";

/// Scenario 2: with matching off (the default) a run gets what the agent
/// names and the team's always-apply rules, nothing matched by its text.
#[tokio::test]
async fn with_matching_off_a_run_gets_only_what_the_agent_names() {
    let (_dir, mut ax) = matching_project().await;
    let built = run_context(
        &mut ax,
        TASK,
        &RunSelectors {
            memory_tags: vec!["agent-notes".into()],
            max_tokens: 8000,
            ..RunSelectors::default()
        },
    )
    .await
    .unwrap();
    assert!(
        !built.matched_rules.contains(&"no-secrets".to_string()),
        "{built:?}"
    );
    assert!(
        built.matched_rules.contains(&"team-base".to_string()),
        "{built:?}"
    );
    assert!(
        !built.text.contains("Credential leak in the parser tests"),
        "{}",
        built.text
    );
    assert!(
        built.text.contains("Release notes are written in English"),
        "{}",
        built.text
    );
    // No tag named: no memory at all.
    let none = run_context(
        &mut ax,
        TASK,
        &RunSelectors {
            max_tokens: 8000,
            ..RunSelectors::default()
        },
    )
    .await
    .unwrap();
    assert!(
        !none.text.contains("Release notes are written in English"),
        "{}",
        none.text
    );
    assert!(
        !none.text.contains("Credential leak in the parser tests"),
        "{}",
        none.text
    );
}

/// Scenario 3: with matching on, the rule the text matches is added.
#[tokio::test]
async fn with_matching_on_the_matched_rule_is_added() {
    let (_dir, mut ax) = matching_project().await;
    let built = run_context(
        &mut ax,
        TASK,
        &RunSelectors {
            matching: true,
            max_tokens: 8000,
            ..RunSelectors::default()
        },
    )
    .await
    .unwrap();
    assert!(
        built.matched_rules.contains(&"no-secrets".to_string()),
        "{built:?}"
    );
}

/// SPEC-08 U3: `memory.scopes` without `project` gives no project memory.
#[tokio::test]
async fn memory_scopes_without_project_read_no_project_memory() {
    let (_dir, mut ax) = matching_project().await;
    let built = run_context(
        &mut ax,
        TASK,
        &RunSelectors {
            memory_tags: vec!["agent-notes".into()],
            skip_project_memory: true,
            max_tokens: 8000,
            ..RunSelectors::default()
        },
    )
    .await
    .unwrap();
    assert!(
        !built.text.contains("Release notes are written in English"),
        "{}",
        built.text
    );
}

/// Scenario 2 (SPEC-08 U4): an agent that selects two skills and one rule,
/// with matching off. Its run's sealed context holds exactly those and the
/// always-apply rules, and the editor's preview returns the same context,
/// built by the same provider.
#[tokio::test]
async fn the_preview_returns_the_context_the_run_sealed() {
    use ax_mcp::agent_editor::{preview, Subject};
    use ax_orchestrator::exec::{self, Enforced, ExecOptions, ShellRuntime};
    use ax_orchestrator::runs::{self, NewRun};

    let (dir, ax) = matching_project().await;
    // A CRITICAL rule the task text triggers, not always-apply: with matching
    // off it is not part of the context (SPEC-08 C1; review 08-1).
    std::fs::write(
        dir.path().join(".agents/rules/leak-guard.mdc"),
        "---\nid: leak-guard\nlevel: CRITICAL\ndescription: leak guard\ntriggers: [credential leak]\n---\nNever print a credential.\n",
    )
    .unwrap();
    for name in ["first-skill", "second-skill", "third-skill"] {
        let folder = dir.path().join(".agents/skills").join(name);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("SKILL.md"),
            // A secret in a selected skill (review 08-3): the run redacts it,
            // so the preview must too.
            format!("---\nname: {name}\ndescription: the {name} for credential leak work\n---\nBody of {name}.\naws AKIAIOSFODNN7EXAMPLE\n"),
        )
        .unwrap();
    }
    ax_policy::index_policy(ax.db_pool(), dir.path(), true)
        .await
        .unwrap();
    let global = sqlx::SqlitePool::connect(&format!(
        "sqlite://{}?mode=rwc",
        dir.path().join("global.db").display()
    ))
    .await
    .unwrap();
    let registry = Registry::new(global, Some(ax.db_pool().clone()))
        .with_module(Arc::new(ModuleStatus::on()))
        .with_runtime("mock");
    let definition: AgentDefinition = serde_json::from_value(json!({
        "id": "fixer", "name": "fixer", "description": "Fixes typos", "vendor": "mock",
        "skills": ["first-skill", "second-skill"], "rules": ["no-secrets"],
        "permissions": { "filesystem": "write", "network": "any", "gitCommit": true,
                         "gitPush": true, "deploy": true },
        "grants": { "git": "unenforced-accepted", "deploy": "unenforced-accepted" },
        "context": { "maxTokens": 8000 } }))
    .unwrap();
    registry
        .create(Scope::Project, definition, "gary")
        .await
        .unwrap();
    registry.set_enabled("fixer", true).await.unwrap();

    let run = runs::create_run(
        &registry,
        NewRun {
            agent_id: "fixer".into(),
            prompt: TASK.into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await
    .unwrap();
    let pool = ax.db_pool().clone();
    let claimed = runs::claim(&pool, &run.id, "test", 60_000).await.unwrap();
    let options = ExecOptions {
        context: Some(Arc::new(AxContext {
            root: dir.path().to_path_buf(),
        })),
        ..ExecOptions::local(dir.path(), true)
    };
    let runtime = ShellRuntime {
        vendor: "mock".into(),
        script: "cat >/dev/null".into(),
        enforced: Enforced::default(),
    };
    let done = exec::execute(&registry, claimed, &runtime, &options)
        .await
        .unwrap();
    assert_eq!(done.state.as_str(), "completed", "{done:?}");
    let sealed = runs::sealed_body(&pool, &run.id).await.unwrap();

    let shown = preview(&registry, dir.path(), Subject::Stored("fixer"), None, TASK)
        .await
        .unwrap();
    let context = &shown["context"];
    assert_eq!(context["built"], json!(true), "{context}");
    assert_eq!(
        context["text"], sealed["context"],
        "the preview's context is the run's"
    );
    assert!(
        !context["text"]
            .as_str()
            .unwrap()
            .contains("AKIAIOSFODNN7EXAMPLE"),
        "the preview shows no secret the run would not get"
    );
    assert_eq!(context["matchedRules"], sealed["matchedRules"]);
    assert_eq!(context["matchedSkills"], sealed["matchedSkills"]);
    // Exactly the selection and the rules that always apply: matching is
    // off, so the third skill, whose description the task matches, and the
    // CRITICAL rule the task triggers are not there.
    let mut skills: Vec<String> = serde_json::from_value(context["matchedSkills"].clone()).unwrap();
    skills.sort();
    assert_eq!(skills, ["first-skill", "second-skill"], "{context}");
    let rules: Vec<String> = serde_json::from_value(context["matchedRules"].clone()).unwrap();
    assert!(rules.contains(&"no-secrets".to_string()), "{context}");
    assert!(rules.contains(&"team-base".to_string()), "{context}");
    let listed = ax_policy::list_rules(ax.db_pool()).await.unwrap();
    assert!(
        listed.iter().any(|row| row.id == "leak-guard"),
        "the CRITICAL rule is indexed"
    );
    assert!(!rules.contains(&"leak-guard".to_string()), "{context}");
    for rule in &rules {
        // The emoji rule comes from the chat style setting, not from the index.
        let Some(row) = listed.iter().find(|row| &row.id == rule) else {
            assert_eq!(rule, ax_policy::emoji::RULE_ID, "{rule} is not indexed");
            continue;
        };
        assert!(
            rule == "no-secrets" || row.always_apply,
            "{rule} was matched by the task text"
        );
    }
    assert_eq!(shown["readiness"]["runnable"], json!(true), "{shown}");
}

/// Review 08-1: with matching off the context does not depend on the task
/// text, so an agent with no description, previewed with no prompt, still
/// gets the skills it names and the always-apply rules.
#[tokio::test]
async fn an_empty_task_still_gets_the_named_context_when_matching_is_off() {
    use ax_mcp::agent_editor::{preview, Subject};

    let (dir, ax) = matching_project().await;
    let folder = dir.path().join(".agents/skills/named-skill");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("SKILL.md"),
        "---\nname: named-skill\ndescription: a named skill\n---\nBody.\n",
    )
    .unwrap();
    ax_policy::index_policy(ax.db_pool(), dir.path(), true)
        .await
        .unwrap();
    let global = sqlx::SqlitePool::connect(&format!(
        "sqlite://{}?mode=rwc",
        dir.path().join("global.db").display()
    ))
    .await
    .unwrap();
    let registry = Registry::new(global, Some(ax.db_pool().clone()))
        .with_module(Arc::new(ModuleStatus::on()))
        .with_runtime("mock");
    let draft: AgentDefinition = serde_json::from_value(json!({
        "id": "quiet", "name": "quiet", "vendor": "mock", "skills": ["named-skill"] }))
    .unwrap();
    let shown = preview(&registry, dir.path(), Subject::Draft(&draft), None, "")
        .await
        .unwrap();
    let context = &shown["context"];
    assert_eq!(context["built"], json!(true), "{context}");
    let skills: Vec<String> = serde_json::from_value(context["matchedSkills"].clone()).unwrap();
    assert_eq!(skills, ["named-skill"], "{context}");
    let rules: Vec<String> = serde_json::from_value(context["matchedRules"].clone()).unwrap();
    assert!(rules.contains(&"team-base".to_string()), "{context}");
}

/// Review 08-2: a tagged memory older than the newest 1000 kept memories
/// still reaches a run whose agent names its tag (matching off).
#[tokio::test]
async fn a_tagged_memory_behind_a_thousand_newer_ones_still_reaches_the_run() {
    let (_dir, mut ax) = project().await;
    ax_memory::remember(
        ax.db_pool(),
        ax_memory::RememberInput {
            title: "Old tagged convention".into(),
            body: "Old tagged convention body.".into(),
            kind: Some("convention".into()),
            tags: vec!["deep-notes".into()],
            ..Default::default()
        },
    )
    .await
    .unwrap();
    for n in 0..1000 {
        ax_memory::remember(
            ax.db_pool(),
            ax_memory::RememberInput {
                title: format!("Newer note {n}"),
                body: format!("Newer note body {n}."),
                kind: Some("note".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    }
    let built = run_context(
        &mut ax,
        "",
        &RunSelectors {
            memory_tags: vec!["deep-notes".into()],
            max_tokens: 8000,
            ..RunSelectors::default()
        },
    )
    .await
    .unwrap();
    assert!(
        built.text.contains("Old tagged convention"),
        "{}",
        built.text
    );
}

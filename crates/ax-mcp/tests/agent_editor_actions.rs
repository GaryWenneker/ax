//! SPEC-08 U3, U4, U9: the reads behind the structured agent editor:
//! `agentPreview`, `agentValidate` and `contextOptions` on `ax_orchestration`.

#![allow(dead_code)]

use ax_mcp::remote::orchestration::tool;
use serde_json::{json, Value};

struct Project {
    dir: tempfile::TempDir,
    db: ax_db::Database,
}

impl Project {
    async fn new() -> Self {
        isolate();
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        let db = ax_db::Database::open(&dir.path().join(".ax").join("ax.db"))
            .await
            .unwrap();
        Self { dir, db }
    }

    async fn call(&self, args: Value) -> Result<Value, String> {
        tool(self.dir.path(), &args, "gary").await
    }

    async fn ok(&self, args: Value) -> Value {
        self.call(args.clone())
            .await
            .unwrap_or_else(|error| panic!("{args}: {error}"))
    }

    async fn refused(&self, args: Value) -> String {
        match self.call(args.clone()).await {
            Ok(answer) => panic!("{args} was accepted: {answer}"),
            Err(error) => error,
        }
    }

    async fn sql(&self, statement: &str) {
        // A test helper: the statement lives for the test process.
        let statement: &'static str = Box::leak(statement.to_string().into_boxed_str());
        sqlx::raw_sql(statement)
            .execute(self.db.pool())
            .await
            .unwrap_or_else(|error| panic!("{statement}: {error}"));
    }

    /// One agent, so schedules and workflows have something to name.
    async fn agent(&self, id: &str) {
        self.ok(json!({"action": "agentSave", "body": {"id": id, "name": id, "vendor": "claude"}}))
            .await;
        // Run rows are written straight to the store below.
        ax_orchestrator::ensure_schema(self.db.pool())
            .await
            .unwrap();
    }

    /// A run row as a worker would leave it.
    async fn run(&self, id: &str, agent: &str, state: &str, cost: Option<f64>, created: i64) {
        let cost = cost.map_or("NULL".to_string(), |cost| cost.to_string());
        self.sql(&format!(
            "INSERT INTO orch_runs (id, agent_id, state, trigger_kind, cost_usd, created_at)
             VALUES ('{id}', '{agent}', '{state}', 'manual', {cost}, {created})"
        ))
        .await;
    }
}

/// The machine store lives in a temporary ax home, and the module is on for it.
fn isolate() {
    static HOME: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    let home = HOME.get_or_init(|| {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".ax")).unwrap();
        std::fs::write(
            home.path().join(".ax").join("config.json"),
            r#"{"orchestration":{"enabled":true}}"#,
        )
        .unwrap();
        home
    });
    std::env::set_var("AX_HOME_DIR", home.path());
}

/// SPEC-08 U4: a draft is previewed against the stored parent: each field
/// names the layers that set it, each control says whether the vendor
/// enforces it, the cost bound is the agent's, and an unsaved draft cannot run.
#[tokio::test]
async fn a_draft_is_previewed_with_origins_controls_cost_and_readiness() {
    let p = Project::new().await;
    p.ok(json!({"action": "agentSave", "body": {
        "id": "base", "name": "base", "vendor": "claude",
        "budget": {"maxCostUsd": 2.5}}}))
        .await;
    let draft = json!({"id": "child", "name": "child", "parent": "base",
        "model": "sonnet", "tools": {"allow": ["Read"]}});
    let shown = p
        .ok(json!({"action": "agentPreview", "body": draft, "prompt": "hello"}))
        .await;
    let origins = &shown["origins"];
    assert_eq!(origins["model"][0]["id"], json!("child"), "{origins}");
    assert_eq!(origins["vendor"][0]["id"], json!("base"), "{origins}");
    assert_eq!(
        origins["budget.maxCostUsd"][0]["id"],
        json!("base"),
        "{origins}"
    );
    assert_eq!(origins["tools.allow"][0]["id"], json!("child"), "{origins}");
    assert_eq!(shown["resolved"]["model"], json!("sonnet"));
    assert_eq!(shown["cost"], json!({"boundUsd": 2.5, "from": "agent"}));
    let control = |key: &str| {
        shown["controls"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["key"] == json!(key))
            .cloned()
            .unwrap()
    };
    // The default network is none: a restriction the claude runtime does not enforce.
    assert_eq!(control("network")["restricted"], json!(true));
    assert_eq!(control("network")["enforced"], json!(false));
    // Claude applies the tool lists, as a claim until a recorded run shows it.
    assert_eq!(control("tools")["enforced"], json!(true));
    assert_eq!(control("tools")["claim"], json!("claimed, not verified"));
    let readiness = &shown["readiness"];
    assert_eq!(readiness["vendor"], json!("claude"));
    assert_eq!(readiness["runnable"], json!(false));
    assert!(
        readiness["blockers"].to_string().contains("not saved"),
        "{readiness}"
    );
    // The context is built, or the reason it is not is given: never an empty answer.
    let context = &shown["context"];
    assert!(
        context["built"] == json!(true) || context["error"].as_str().is_some_and(|e| !e.is_empty()),
        "{context}"
    );
    // A stored agent that is disabled names that.
    let stored = p.ok(json!({"action": "agentPreview", "id": "base"})).await;
    assert!(
        stored["readiness"]["blockers"]
            .to_string()
            .contains("disabled"),
        "{stored}"
    );
    assert_eq!(stored["version"], json!(1));
    let both = p
        .refused(json!({"action": "agentPreview", "id": "base", "body": draft}))
        .await;
    assert!(both.contains("not both"), "{both}");
    let missing = p
        .refused(json!({"action": "agentPreview", "id": "ghost"}))
        .await;
    assert!(missing.contains("ghost"), "{missing}");
}

/// SPEC-08 U9: `agentValidate` makes the checks of a save and stores nothing.
#[tokio::test]
async fn validate_makes_the_checks_of_a_save_and_stores_nothing() {
    let p = Project::new().await;
    let good = p
        .ok(json!({"action": "agentValidate", "body": {"id": "fresh", "name": "fresh"}}))
        .await;
    assert_eq!(good["valid"], json!(true), "{good}");
    let listed = p.ok(json!({"action": "agents"})).await;
    assert_eq!(listed["agents"], json!([]), "nothing is stored: {listed}");
    let orphan = p
        .ok(json!({"action": "agentValidate", "body": {"id": "fresh", "name": "fresh", "parent": "ghost"}}))
        .await;
    assert_eq!(orphan["valid"], json!(false), "{orphan}");
    assert!(
        orphan["problem"].as_str().unwrap().contains("ghost"),
        "{orphan}"
    );
    let unknown = p
        .ok(json!({"action": "agentValidate", "body": {"id": "fresh", "name": "fresh", "permissions": {"colour": "red"}}}))
        .await;
    assert_eq!(unknown["valid"], json!(false), "{unknown}");
    assert!(
        unknown["problem"]
            .as_str()
            .unwrap()
            .contains("permissions.colour"),
        "{unknown}"
    );
    // A save of the same body is refused with the same key named (SPEC-08 C5).
    let saved = p
        .refused(json!({"action": "agentSave", "body": {"id": "fresh", "name": "fresh", "permissions": {"colour": "red"}}}))
        .await;
    assert!(saved.contains("permissions.colour"), "{saved}");
}

/// SPEC-08 U3: the pickers' items: rules, skills, specs, plans and the
/// memory tags in use with their counts.
#[tokio::test]
async fn context_options_list_what_an_agent_can_select() {
    let p = Project::new().await;
    let rules = p.dir.path().join(".agents/rules");
    std::fs::create_dir_all(&rules).unwrap();
    std::fs::write(
        rules.join("tidy.mdc"),
        "---\nid: tidy\nlevel: WARNING\ndescription: tidy\ntriggers: [\"tidy up\"]\n---\nKeep it tidy.\n",
    )
    .unwrap();
    let skill = p.dir.path().join(".agents/skills/release");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(
        skill.join("SKILL.md"),
        "---\nname: release\ndescription: Cut a release\n---\nSteps.\n",
    )
    .unwrap();
    ax_policy::index_policy(p.db.pool(), p.dir.path(), true)
        .await
        .unwrap();
    for (title, tags) in [("one", vec!["ops"]), ("two", vec!["ops", "docs"])] {
        ax_memory::remember(
            p.db.pool(),
            ax_memory::RememberInput {
                title: title.into(),
                body: format!("{title} body"),
                kind: Some("note".into()),
                tags: tags.into_iter().map(str::to_string).collect(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    }
    let options = p.ok(json!({"action": "contextOptions"})).await;
    assert!(
        options["rules"]
            .as_array()
            .unwrap()
            .iter()
            .any(|rule| rule["id"] == json!("tidy")),
        "{options}"
    );
    assert!(
        options["skills"]
            .as_array()
            .unwrap()
            .iter()
            .any(|skill| skill["name"] == json!("release")),
        "{options}"
    );
    assert_eq!(options["specs"], json!([]), "{options}");
    assert_eq!(options["plans"], json!([]), "{options}");
    assert_eq!(
        options["memoryTags"],
        json!([{"tag": "docs", "count": 1}, {"tag": "ops", "count": 2}]),
        "{options}"
    );
}

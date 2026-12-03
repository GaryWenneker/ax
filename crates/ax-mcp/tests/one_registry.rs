//! One agent registry (agent-orchestration-overhaul SPEC-04): the
//! orchestration interfaces and the policy interface write the same store,
//! hold agents to the same narrowing rules, and refuse to delete an agent
//! that something still runs.

use ax_mcp::orchestration_host::{agent_usages, check_policy_agent, policy_definitions};
use ax_orchestrator::schedule::{self, Schedule};
use ax_orchestrator::{AgentDefinition, Error, ModuleStatus, Registry, Scope};
use serde_json::json;
use std::sync::Arc;

struct Project {
    dir: tempfile::TempDir,
    db: ax_db::Database,
}

impl Project {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        let db = ax_db::Database::open(&dir.path().join(".ax").join("ax.db"))
            .await
            .unwrap();
        Self { dir, db }
    }

    async fn registry(&self) -> Registry {
        let global = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
            .await
            .unwrap();
        Registry::new(global, Some(self.db.pool().clone()))
            .with_module(Arc::new(ModuleStatus::on()))
            .with_definitions(policy_definitions(self.db.pool(), self.dir.path()))
    }

    fn file(&self, id: &str) -> Option<String> {
        std::fs::read_to_string(self.dir.path().join(format!(".agents/agents/{id}.md"))).ok()
    }
}

fn definition(value: serde_json::Value) -> AgentDefinition {
    serde_json::from_value(value).unwrap()
}

/// The machine store of these tests lives in a temporary ax home.
fn isolate() {
    static HOME: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    let home = HOME.get_or_init(|| tempfile::tempdir().unwrap());
    std::env::set_var("AX_HOME_DIR", home.path());
}

#[tokio::test]
async fn one_store_for_both_interfaces() {
    isolate();
    let p = Project::new().await;
    let registry = p.registry().await;

    // u1: an agent created through orchestration is a policy agent, off.
    registry
        .create(
            Scope::Project,
            definition(
                json!({"id": "writer", "name": "Writer", "description": "Writes",
                              "vendor": "mock", "permissions": {"filesystem": "write"},
                              "budget": {"maxTurns": 4}}),
            ),
            "gary",
        )
        .await
        .unwrap();
    let text = p.file("writer").expect("the policy file");
    assert!(
        text.contains("vendor: mock") && text.contains("maxTurns: 4"),
        "{text}"
    );
    assert!(text.contains("enabled: false"), "{text}");
    let policy = ax_policy::get_agent(p.db.pool(), p.dir.path(), "writer")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        policy.frontmatter.properties["displayName"],
        json!("Writer")
    );
    let record = registry.get("writer").await.unwrap();
    assert_eq!(record.source, "policy");
    assert!(!record.enabled);

    // u2: a save through orchestration is a new version in policy; a save
    // based on an old version is a conflict.
    let mut changed = record.definition.clone();
    changed.instructions = Some("Write tests first.".into());
    let saved = registry
        .save("writer", changed.clone(), record.version, "gary")
        .await
        .unwrap();
    assert_eq!(saved.version, record.version + 1);
    assert!(p.file("writer").unwrap().contains("Write tests first."));
    changed.instructions = Some("Again.".into());
    assert!(matches!(
        registry
            .save("writer", changed, record.version, "gary")
            .await,
        Err(Error::Conflict { .. })
    ));

    // u3: a save through policy is seen by orchestration at once.
    let frontmatter = ax_policy::AgentFrontmatter::from_json(&json!({
        "name": "writer", "description": "Writes", "vendor": "mock", "displayName": "Writer",
        "permissions": {"filesystem": "write"}, "maxTurns": 9, "enabled": true}))
    .unwrap();
    ax_policy::save_agent(p.db.pool(), p.dir.path(), frontmatter, "From policy.")
        .await
        .unwrap();
    let seen = registry.resolve("writer", None).await.unwrap();
    assert_eq!(seen.merged.instructions, "From policy.");
    assert!(registry.get("writer").await.unwrap().enabled);

    // u4: the same narrowing rule on both interfaces.
    registry
        .create(
            Scope::Project,
            definition(json!({"id": "base", "name": "base", "kind": "template",
                              "permissions": {"filesystem": "read"}})),
            "gary",
        )
        .await
        .unwrap();
    let wider = definition(json!({"id": "child", "name": "child", "parent": "base",
                                  "permissions": {"filesystem": "write"}}));
    assert!(matches!(
        registry.create(Scope::Project, wider, "gary").await,
        Err(Error::Widens { .. })
    ));
    let wider = ax_policy::AgentFrontmatter::from_json(&json!({
        "name": "child", "description": "Child", "parent": "base",
        "permissions": {"filesystem": "write"}}))
    .unwrap();
    let refused = check_policy_agent(p.db.pool(), p.dir.path(), &wider, "x")
        .await
        .unwrap_err();
    assert!(refused.contains("would grant more"), "{refused}");
    assert!(p.file("child").is_none());

    // u5: delete is refused while a schedule runs the agent, on both
    // interfaces, and the refusal names the schedule.
    let job: Schedule = serde_json::from_value(json!({
        "id": "nightly", "agent": "writer",
        "trigger": { "kind": "once", "at": 4_102_444_800_000_i64 } }))
    .unwrap();
    schedule::save(&registry, job, "gary").await.unwrap();
    schedule::set_enabled(p.db.pool(), "nightly", false, "gary")
        .await
        .unwrap();
    match registry.delete("writer").await {
        Err(Error::Referenced { dependents, .. }) => {
            assert_eq!(dependents, vec!["schedule nightly".to_string()])
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        agent_usages(p.db.pool(), p.dir.path(), "writer")
            .await
            .unwrap(),
        vec!["schedule nightly".to_string()]
    );
    assert!(p.file("writer").is_some());

    // u6: an agent nothing uses is deleted from policy.
    registry
        .create(
            Scope::Project,
            definition(json!({"id": "spare", "name": "spare", "vendor": "mock"})),
            "gary",
        )
        .await
        .unwrap();
    registry.delete("spare").await.unwrap();
    assert!(p.file("spare").is_none());
    assert!(matches!(
        registry.get("spare").await,
        Err(Error::NotFound(_))
    ));
}

#[tokio::test]
async fn files_the_old_writer_left_are_adopted_and_edited_ones_are_left_alone() {
    isolate();
    let p = Project::new().await;
    let root = p.dir.path();
    std::fs::create_dir_all(root.join(".claude/agents")).unwrap();
    for name in ["kept", "edited"] {
        let frontmatter = ax_policy::AgentFrontmatter::from_json(
            &json!({"name": name, "description": "Old", "enabled": false}),
        )
        .unwrap();
        ax_policy::save_agent(p.db.pool(), root, frontmatter, "x")
            .await
            .unwrap();
    }
    // What the orchestrator's writer left: two files and its ownership rows.
    ax_orchestrator::ensure_schema(p.db.pool()).await.unwrap();
    for (name, written, now) in [
        (
            "kept",
            "---\nname: kept\n---\nold body\n",
            "---\nname: kept\n---\nold body\n",
        ),
        (
            "edited",
            "---\nname: edited\n---\nold body\n",
            "hand edited\n",
        ),
    ] {
        std::fs::write(root.join(format!(".claude/agents/{name}.md")), now).unwrap();
        sqlx::query(
            "INSERT INTO orch_vendor_files (vendor, agent_id, path, content_hash, agent_version, written_at)
             VALUES ('claude', ?1, ?2, ?3, 1, 1)",
        )
        .bind(name)
        .bind(format!(".claude/agents/{name}.md"))
        .bind(ax_orchestrator::content_hash(written))
        .execute(p.db.pool())
        .await
        .unwrap();
    }
    let adopted = ax_mcp::orchestration_host::adopt_orchestrator_files(p.db.pool(), root)
        .await
        .unwrap();
    assert_eq!(adopted, vec!["kept".to_string()]);
    // Both agents are off: Ax removes the file it owns and leaves the other.
    let items =
        ax_mcp::orchestration_host::sync_claude_agents(p.db.pool(), root, &[], false, false)
            .await
            .unwrap();
    assert!(!root.join(".claude/agents/kept.md").exists(), "{items:?}");
    assert_eq!(
        std::fs::read_to_string(root.join(".claude/agents/edited.md")).unwrap(),
        "hand edited\n"
    );
}

#[tokio::test]
async fn a_project_override_of_a_global_agent_is_a_policy_file() {
    isolate();
    let p = Project::new().await;
    let registry = p.registry().await;
    let id = format!("g-{}", std::process::id());
    registry
        .create(
            Scope::Global,
            definition(json!({"id": id, "name": "Global", "vendor": "mock",
                              "permissions": {"filesystem": "write"}})),
            "gary",
        )
        .await
        .unwrap();
    // Through orchestration: the override becomes `.agents/agents/<id>.md`.
    let patch: ax_orchestrator::Patch =
        serde_json::from_value(json!({"permissions": {"filesystem": "read"}})).unwrap();
    registry
        .set_project_override(&id, patch, "gary")
        .await
        .unwrap();
    let text = p.file(&id).expect("the override file");
    assert!(
        text.contains("overrides: global") && text.contains("enabled: false"),
        "{text}"
    );
    let resolved = registry.resolve(&id, None).await.unwrap();
    assert_eq!(
        resolved.merged.permissions.filesystem,
        ax_orchestrator::Filesystem::Read
    );
    assert!(resolved
        .merged
        .layers
        .iter()
        .any(|layer| layer.kind == ax_orchestrator::LayerKind::ProjectOverride));
    assert_eq!(registry.get(&id).await.unwrap().scope, Scope::Global);
    // A wider override is refused on both interfaces.
    let wider: ax_orchestrator::Patch =
        serde_json::from_value(json!({"permissions": {"network": "any"}})).unwrap();
    assert!(matches!(
        registry.set_project_override(&id, wider, "gary").await,
        Err(Error::Widens { .. })
    ));
    let wider = ax_policy::AgentFrontmatter::from_json(&json!({
        "name": id, "description": "x", "overrides": "global",
        "permissions": {"network": "any"}}))
    .unwrap();
    assert!(check_policy_agent(p.db.pool(), p.dir.path(), &wider, "")
        .await
        .unwrap_err()
        .contains("would grant more"));
    // A plain policy agent with a global id is named, not used.
    let plain =
        ax_policy::AgentFrontmatter::from_json(&json!({"name": id, "description": "x"})).unwrap();
    assert!(check_policy_agent(p.db.pool(), p.dir.path(), &plain, "")
        .await
        .is_err());
    ax_policy::save_agent(p.db.pool(), p.dir.path(), plain, "")
        .await
        .unwrap();
    let error = registry.get(&id).await.unwrap_err().to_string();
    assert!(error.contains("overrides: global"), "{error}");
}

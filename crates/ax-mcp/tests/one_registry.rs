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

/// Makes the next read-in of `.agents/agents` fail: a hand-added agent file
/// whose row the database refuses.
async fn break_the_refresh(p: &Project) {
    let folder = p.dir.path().join(".agents/agents");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("by-hand.md"),
        "---\nname: by-hand\ndescription: d\n---\n\nBody.\n",
    )
    .unwrap();
    sqlx::query(
        "CREATE TRIGGER no_index BEFORE INSERT ON policy_agents
         BEGIN SELECT RAISE(ABORT, 'injected'); END",
    )
    .execute(p.db.pool())
    .await
    .unwrap();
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
    // Switching the override file on through policy exports nothing: a patch
    // is not an agent (review round 1).
    std::fs::create_dir_all(p.dir.path().join(".claude")).unwrap();
    ax_policy::set_agent_enabled(p.db.pool(), p.dir.path(), &id, true)
        .await
        .unwrap();
    assert!(!p
        .dir
        .path()
        .join(format!(".claude/agents/{id}.md"))
        .exists());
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

#[tokio::test]
async fn migrate_moves_stored_agents_into_policy_and_rollback_puts_them_back() {
    isolate();
    let p = Project::new().await;
    let root = p.dir.path();
    let global_pool = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
        .await
        .unwrap();
    // The orchestrator's own store, as a build before the one registry wrote it.
    let old = Registry::new(global_pool, Some(p.db.pool().clone()))
        .with_module(Arc::new(ModuleStatus::on()));
    let base = definition(json!({"id": "m-base", "name": "base", "kind": "template",
                                 "permissions": {"filesystem": "write"}}));
    old.create(Scope::Project, base, "gary").await.unwrap();
    let mut worker = definition(
        json!({"id": "m-worker", "name": "Worker", "parent": "m-base",
                                       "vendor": "mock", "instructions": "v1"}),
    );
    old.create(Scope::Project, worker.clone(), "gary")
        .await
        .unwrap();
    for (version, text) in [(1, "v2"), (2, "v3")] {
        worker.instructions = Some(text.into());
        old.save("m-worker", worker.clone(), version, "gary")
            .await
            .unwrap();
    }
    old.set_enabled("m-worker", true).await.unwrap();
    old.create(
        Scope::Project,
        definition(json!({"id": "m-retired", "name": "retired"})),
        "gary",
    )
    .await
    .unwrap();
    old.archive("m-retired").await.unwrap();
    let global_id = format!("m-global-{}", std::process::id());
    old.create(
        Scope::Global,
        definition(json!({"id": global_id, "name": "g", "permissions": {"filesystem": "write"}})),
        "gary",
    )
    .await
    .unwrap();
    let patch: ax_orchestrator::Patch =
        serde_json::from_value(json!({"permissions": {"filesystem": "read"}})).unwrap();
    old.set_project_override(&global_id, patch, "gary")
        .await
        .unwrap();
    // Its Claude Code file, written by the old writer.
    std::fs::create_dir_all(root.join(".claude/agents")).unwrap();
    let options = ax_orchestrator::sync::SyncOptions {
        dry_run: false,
        force: false,
        agents: vec!["m-worker".into()],
    };
    ax_orchestrator::sync::sync(&old, root, "claude", &options)
        .await
        .unwrap();
    let ide = root.join(".claude/agents/m-worker.md");
    let old_ide = std::fs::read_to_string(&ide).unwrap();
    let job: Schedule = serde_json::from_value(json!({
        "id": "m-nightly", "agent": "m-worker",
        "trigger": { "kind": "once", "at": 4_102_444_800_000_i64 } }))
    .unwrap();
    schedule::save(&old, job, "gary").await.unwrap();

    let registry = p.registry().await;
    // Before the migration the one registry refuses to write a stored agent.
    let mut edit = registry.get("m-worker").await.unwrap();
    edit.definition.instructions = Some("v4".into());
    let refused = registry
        .save("m-worker", edit.definition, 3, "gary")
        .await
        .unwrap_err();
    assert!(
        refused.to_string().contains("ax agent migrate"),
        "{refused}"
    );
    // A stop is never refused (finding R1-7): it still reaches the old tables.
    registry.set_enabled("m-retired", false).await.unwrap();
    registry.archive("m-retired").await.unwrap();

    // Dry run: every agent with its outcome, nothing written.
    let dry = ax_mcp::agent_migration::migrate(&registry, p.db.pool(), root, true)
        .await
        .unwrap();
    let outcome = |report: &ax_mcp::agent_migration::MigrationReport, id: &str| {
        report
            .items
            .iter()
            .find(|item| item.agent == id)
            .map(|item| item.outcome.clone())
            .unwrap()
    };
    for id in ["m-base", "m-worker", "m-retired", global_id.as_str()] {
        assert_eq!(outcome(&dry, id), "imported", "{id}");
    }
    assert!(p.file("m-worker").is_none() && dry.backup.is_none());

    // The run.
    let report = ax_mcp::agent_migration::migrate(&registry, p.db.pool(), root, false)
        .await
        .unwrap();
    let backup = report.backup.clone().expect("a backup");
    let text = p.file("m-worker").unwrap();
    assert!(
        text.contains("importedFrom: orch:m-worker@3") && text.contains("v3"),
        "{text}"
    );
    assert!(text.contains("parent: m-base"), "{text}");
    let record = registry.get("m-worker").await.unwrap();
    assert_eq!(
        (record.source.as_str(), record.version, record.enabled),
        ("policy", 3, true)
    );
    assert!(
        !registry.get("m-retired").await.unwrap().enabled,
        "archived becomes off"
    );
    assert!(p.file(&global_id).unwrap().contains("overrides: global"));
    let resolved = registry.resolve(&global_id, None).await.unwrap();
    assert_eq!(
        resolved.merged.permissions.filesystem,
        ax_orchestrator::Filesystem::Read
    );
    let revisions: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM policy_revisions WHERE kind = 'agent' AND item_id = 'm-worker'",
    )
    .fetch_one(p.db.pool())
    .await
    .unwrap();
    assert!(revisions >= 3, "the history is kept: {revisions}");
    assert_eq!(report.adopted, vec!["m-worker".to_string()]);
    assert!(std::fs::read_to_string(&ide)
        .unwrap()
        .contains("name: m-worker"));
    // The schedule still names an agent that exists.
    assert!(registry
        .usages("m-worker")
        .await
        .unwrap()
        .contains(&"schedule m-nightly".to_string()));
    // Its history is the stored one, numbered as before (finding R1-1).
    let history = registry.history("m-worker").await.unwrap();
    let seen: Vec<(i64, Option<String>)> = history
        .iter()
        .map(|r| (r.version, r.definition.instructions.clone()))
        .collect();
    assert_eq!(
        history.iter().map(|r| r.version).collect::<Vec<_>>(),
        vec![1, 2, 3],
        "{seen:?}"
    );
    assert_eq!(history[0].definition.instructions.as_deref(), Some("v1"));
    assert_eq!(history[2].definition.instructions.as_deref(), Some("v3"));
    // Now the registry writes it, through policy.
    registry.set_enabled("m-worker", false).await.unwrap();
    registry.set_enabled("m-worker", true).await.unwrap();

    // A second run changes nothing.
    let again = ax_mcp::agent_migration::migrate(&registry, p.db.pool(), root, false)
        .await
        .unwrap();
    assert!(again.backup.is_none());
    // Every agent, including those with an empty description, is the same
    // agent in policy: merged, not a conflict (finding R1-5).
    assert!(
        again.items.iter().all(|item| item.outcome == "merged"),
        "{again:?}"
    );

    // Rollback: the policy agents go, the old file and ownership return.
    let restored = ax_mcp::agent_migration::rollback(p.db.pool(), root, None)
        .await
        .unwrap();
    assert_eq!(restored.restored.len(), 4, "{restored:?}");
    assert!(restored.left.is_empty(), "{restored:?}");
    assert!(p.file("m-worker").is_none());
    assert_eq!(std::fs::read_to_string(&ide).unwrap(), old_ide);
    let back = registry.get("m-worker").await.unwrap();
    assert_ne!(back.source, "policy");
    assert_eq!(back.version, 3);
    let owned: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM orch_vendor_files WHERE vendor = 'claude' AND agent_id = 'm-worker'",
    )
    .fetch_one(p.db.pool())
    .await
    .unwrap();
    assert_eq!(owned, 1);
    assert!(
        !std::path::Path::new(&backup).exists(),
        "the backup is marked rolled back"
    );
}

#[tokio::test]
async fn migrate_reports_a_conflict_and_leaves_both_alone() {
    isolate();
    let p = Project::new().await;
    let root = p.dir.path();
    let global_pool = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
        .await
        .unwrap();
    let old = Registry::new(global_pool, Some(p.db.pool().clone()))
        .with_module(Arc::new(ModuleStatus::on()));
    old.create(
        Scope::Project,
        definition(json!({"id": "c-agent", "name": "c", "instructions": "stored"})),
        "gary",
    )
    .await
    .unwrap();
    let mine = ax_policy::AgentFrontmatter::from_json(
        &json!({"name": "c-agent", "description": "Hand written"}),
    )
    .unwrap();
    ax_policy::save_agent(p.db.pool(), root, mine, "policy words")
        .await
        .unwrap();
    let before = p.file("c-agent").unwrap();
    let registry = p.registry().await;
    let report = ax_mcp::agent_migration::migrate(&registry, p.db.pool(), root, false)
        .await
        .unwrap();
    assert_eq!(report.items[0].outcome, "conflict");
    assert!(report.backup.is_none());
    assert_eq!(p.file("c-agent").unwrap(), before);
}

/// Review round 1, findings 1 to 3: a policy agent's history and restore
/// come from policy; a stale save is a conflict even when the registry's own
/// check has passed; an edit keeps the stored switch of an agent that waits
/// for review.
#[tokio::test]
async fn history_restore_conflicts_and_the_stored_switch() {
    isolate();
    let p = Project::new().await;
    let root = p.dir.path();
    let registry = p.registry().await;
    let mut agent = definition(json!({"id": "h-agent", "name": "H", "description": "d",
                                      "instructions": "one"}));
    registry
        .create(Scope::Project, agent.clone(), "gary")
        .await
        .unwrap();
    agent.instructions = Some("two".into());
    registry
        .save("h-agent", agent.clone(), 1, "gary")
        .await
        .unwrap();
    let history = registry.history("h-agent").await.unwrap();
    assert_eq!(
        history
            .iter()
            .map(|r| (
                r.version,
                r.definition.instructions.as_deref().unwrap_or_default()
            ))
            .collect::<Vec<_>>(),
        vec![(1, "one"), (2, "two")]
    );
    let restored = registry.restore("h-agent", 1, "gary").await.unwrap();
    assert_eq!(
        (
            restored.version,
            restored
                .definition
                .instructions
                .as_deref()
                .unwrap_or_default()
        ),
        (3, "one")
    );
    assert_eq!(registry.history("h-agent").await.unwrap().len(), 3);

    // The writer checks the version under its own lock: a save based on
    // version 2 is refused although the agent exists, as a second process
    // would see it after the first one wrote.
    let writer = policy_definitions(p.db.pool(), root);
    agent.instructions = Some("stale".into());
    let stale = writer.save(&agent, None, Some(2)).await.unwrap_err();
    assert!(
        matches!(
            stale,
            Error::Conflict {
                current: 3,
                based_on: 2
            }
        ),
        "{stale:?}"
    );
    assert!(p.file("h-agent").unwrap().contains("one"));
    // And through the policy interface.
    let fm =
        ax_policy::AgentFrontmatter::from_json(&json!({"name": "h-agent", "description": "d"}))
            .unwrap();
    let refused = ax_policy::save_agent_based_on(p.db.pool(), root, fm, "x", 1)
        .await
        .unwrap_err();
    assert_eq!(ax_policy::parse_version_conflict(&refused), Some((3, 1)));

    // An enabled agent that waits for review keeps `enabled: true` through
    // an orchestration edit.
    let text = std::fs::read_to_string(root.join(".agents/agents/h-agent.md")).unwrap();
    let fm = ax_policy::AgentFrontmatter::from_json(&json!({"name": "h-agent", "description": "d",
                                                           "enabled": true, "status": "pending"}))
    .unwrap();
    let (_, body) = ax_policy::parse_agent(&text).unwrap();
    ax_policy::save_agent(p.db.pool(), root, fm, &body)
        .await
        .unwrap();
    let current = registry.get("h-agent").await.unwrap();
    assert!(!current.enabled, "pending review: not runnable");
    agent.instructions = Some("edited".into());
    registry
        .save("h-agent", agent, current.version, "gary")
        .await
        .unwrap();
    let after = ax_policy::get_agent(p.db.pool(), root, "h-agent")
        .await
        .unwrap()
        .unwrap();
    assert!(after.frontmatter.enabled, "the stored switch stays on");
    assert_eq!(after.frontmatter.status, "pending");
}

/// Review round 1, finding 4: rollback puts an old Claude Code file back only
/// where nothing else stands, never through a link, and refuses a backup
/// whose agent names are not names.
#[cfg(unix)]
#[tokio::test]
async fn rollback_leaves_edited_files_and_links_alone() {
    isolate();
    let p = Project::new().await;
    let root = p.dir.path();
    let global_pool = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
        .await
        .unwrap();
    let old = Registry::new(global_pool, Some(p.db.pool().clone()))
        .with_module(Arc::new(ModuleStatus::on()));
    for id in ["k-edited", "k-linked"] {
        old.create(
            Scope::Project,
            definition(json!({"id": id, "name": id, "description": "d"})),
            "gary",
        )
        .await
        .unwrap();
        old.set_enabled(id, true).await.unwrap();
    }
    std::fs::create_dir_all(root.join(".claude/agents")).unwrap();
    let options = ax_orchestrator::sync::SyncOptions {
        dry_run: false,
        force: false,
        agents: vec!["k-edited".into(), "k-linked".into()],
    };
    ax_orchestrator::sync::sync(&old, root, "claude", &options)
        .await
        .unwrap();
    let registry = p.registry().await;
    ax_mcp::agent_migration::migrate(&registry, p.db.pool(), root, false)
        .await
        .unwrap();
    // After the migration: one file edited by hand, and the other replaced
    // by a link to a file outside the project.
    let edited = root.join(".claude/agents/k-edited.md");
    std::fs::write(&edited, "mine\n").unwrap();
    let outside = tempfile::tempdir().unwrap();
    let target = outside.path().join("target.md");
    std::fs::write(&target, "outside\n").unwrap();
    let linked = root.join(".claude/agents/k-linked.md");
    let _ = std::fs::remove_file(&linked);
    std::os::unix::fs::symlink(&target, &linked).unwrap();

    let report = ax_mcp::agent_migration::rollback(p.db.pool(), root, None)
        .await
        .unwrap();
    assert_eq!(report.restored.len(), 2, "{report:?}");
    assert_eq!(report.left.len(), 2, "{report:?}");
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        "outside\n",
        "not written through the link"
    );
    assert_eq!(std::fs::read_to_string(&edited).unwrap(), "mine\n");
    let owned: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM orch_vendor_files")
        .fetch_one(p.db.pool())
        .await
        .unwrap();
    assert_eq!(owned, 0, "no ownership of files that are not the old ones");

    // A backup with a name that would leave the folder is refused whole.
    let dir = root.join(".ax/backups");
    std::fs::write(
        dir.join("agent-migrate-9999999999999.json"),
        r#"{"createdAt":9999999999999,"saved":[{"agent":"../../evil","ideFile":"x","vendorRow":null}]}"#,
    )
    .unwrap();
    let refused = ax_mcp::agent_migration::rollback(p.db.pool(), root, None)
        .await
        .unwrap_err();
    assert!(refused.contains("not valid"), "{refused}");
    assert!(!root.join("evil").exists() && !root.join("../evil").exists());
}

/// Review round 2, finding 4: two migrations at once (say the CLI and the
/// server) import each agent and its history once.
#[tokio::test]
async fn two_migrations_at_once_import_once() {
    isolate();
    let p = Project::new().await;
    let root = p.dir.path();
    let global_pool = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
        .await
        .unwrap();
    let old = Registry::new(global_pool, Some(p.db.pool().clone()))
        .with_module(Arc::new(ModuleStatus::on()));
    let mut agent = definition(json!({"id": "t-agent", "name": "T", "description": "d",
                                      "instructions": "v1"}));
    old.create(Scope::Project, agent.clone(), "gary")
        .await
        .unwrap();
    for (version, text) in [(1, "v2"), (2, "v3")] {
        agent.instructions = Some(text.into());
        old.save("t-agent", agent.clone(), version, "gary")
            .await
            .unwrap();
    }
    let first = p.registry().await;
    let second = p.registry().await;
    let (a, b) = tokio::join!(
        ax_mcp::agent_migration::migrate(&first, p.db.pool(), root, false),
        ax_mcp::agent_migration::migrate(&second, p.db.pool(), root, false),
    );
    // One run imports; the other reports merged, or stops at the conflict.
    assert!(a.is_ok() || b.is_ok(), "{a:?} {b:?}");
    let versions: Vec<i64> = sqlx::query_scalar(
        "SELECT version FROM policy_revisions WHERE kind = 'agent' AND item_id = 't-agent'
         ORDER BY version",
    )
    .fetch_all(p.db.pool())
    .await
    .unwrap();
    assert_eq!(versions, vec![1, 2, 3]);
    assert_eq!(first.get("t-agent").await.unwrap().version, 3);
}

/// Review round 3: an import never mixes histories and leaves nothing behind
/// when it fails.
#[tokio::test]
async fn an_import_never_mixes_histories_and_a_failed_one_leaves_nothing() {
    isolate();
    let p = Project::new().await;
    let root = p.dir.path();
    let global_pool = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
        .await
        .unwrap();
    let old = Registry::new(global_pool, Some(p.db.pool().clone()))
        .with_module(Arc::new(ModuleStatus::on()));
    for id in ["x-mixed", "x-blocked"] {
        let mut agent = definition(json!({"id": id, "name": id, "description": "d",
                                          "instructions": "s1"}));
        old.create(Scope::Project, agent.clone(), "gary")
            .await
            .unwrap();
        agent.instructions = Some("s2".into());
        old.save(id, agent, 1, "gary").await.unwrap();
    }
    // A policy agent with the first id lived and was deleted: its v1 and v2
    // stay in policy.
    for body in ["p1", "p2"] {
        let fm =
            ax_policy::AgentFrontmatter::from_json(&json!({"name": "x-mixed", "description": "d"}))
                .unwrap();
        ax_policy::save_agent(p.db.pool(), root, fm, body)
            .await
            .unwrap();
    }
    ax_policy::delete_agent(p.db.pool(), root, "x-mixed")
        .await
        .unwrap();
    // A file that cannot be read as an agent stands where the second goes.
    let blocked = root.join(".agents/agents/x-blocked.md");
    std::fs::write(&blocked, "not an agent\n").unwrap();

    let registry = p.registry().await;
    let plan = ax_mcp::agent_migration::migrate(&registry, p.db.pool(), root, true)
        .await
        .unwrap();
    let mixed = plan.items.iter().find(|i| i.agent == "x-mixed").unwrap();
    assert_eq!(mixed.outcome, "conflict", "{plan:?}");
    let failed = ax_mcp::agent_migration::migrate(&registry, p.db.pool(), root, false).await;
    assert!(failed.is_err(), "{failed:?}");
    let count = |id: &'static str| {
        let pool = p.db.pool().clone();
        async move {
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM policy_revisions WHERE kind = 'agent' AND item_id = ?1",
            )
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    assert_eq!(count("x-mixed").await, 2, "the earlier history only");
    assert_eq!(
        count("x-blocked").await,
        0,
        "nothing left by the failed import"
    );
    // Once the file is out of the way, the retry imports the history once.
    std::fs::remove_file(&blocked).unwrap();
    ax_mcp::agent_migration::migrate(&registry, p.db.pool(), root, false)
        .await
        .unwrap();
    let versions: Vec<i64> = sqlx::query_scalar(
        "SELECT version FROM policy_revisions WHERE kind = 'agent' AND item_id = 'x-blocked'
         ORDER BY version",
    )
    .fetch_all(p.db.pool())
    .await
    .unwrap();
    assert_eq!(versions, vec![1, 2]);
}

/// Review round 4: an import whose history cannot be written takes the agent
/// back out, so the next run imports it whole.
#[tokio::test]
async fn a_failed_history_import_keeps_nothing() {
    isolate();
    let p = Project::new().await;
    let root = p.dir.path();
    let global_pool = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
        .await
        .unwrap();
    let old = Registry::new(global_pool, Some(p.db.pool().clone()))
        .with_module(Arc::new(ModuleStatus::on()));
    let mut agent = definition(json!({"id": "f-agent", "name": "F", "description": "d",
                                      "instructions": "one"}));
    old.create(Scope::Project, agent.clone(), "gary")
        .await
        .unwrap();
    agent.instructions = Some("two".into());
    old.save("f-agent", agent, 1, "gary").await.unwrap();
    // The history insert fails, after the agent itself was saved.
    sqlx::query(
        "CREATE TRIGGER fail_import BEFORE INSERT ON policy_revisions
         WHEN NEW.source = 'import' BEGIN SELECT RAISE(ABORT, 'injected'); END",
    )
    .execute(p.db.pool())
    .await
    .unwrap();
    let registry = p.registry().await;
    let failed = ax_mcp::agent_migration::migrate(&registry, p.db.pool(), root, false)
        .await
        .unwrap_err();
    assert!(failed.contains("nothing was kept"), "{failed}");
    assert!(p.file("f-agent").is_none());
    let left: i64 = sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM policy_agents WHERE name = 'f-agent')
              + (SELECT COUNT(*) FROM policy_revisions WHERE item_id = 'f-agent')",
    )
    .fetch_one(p.db.pool())
    .await
    .unwrap();
    assert_eq!(left, 0);
    sqlx::query("DROP TRIGGER fail_import")
        .execute(p.db.pool())
        .await
        .unwrap();
    ax_mcp::agent_migration::migrate(&registry, p.db.pool(), root, false)
        .await
        .unwrap();
    assert_eq!(registry.get("f-agent").await.unwrap().version, 2);
    assert_eq!(registry.history("f-agent").await.unwrap().len(), 2);
}

/// Review round 5: a failure in any step of the save itself (the row, the
/// save revision, the IDE copy's record) takes back what the import wrote,
/// and a second run imports the agent whole.
#[tokio::test]
async fn a_failed_save_step_keeps_nothing_and_the_next_run_imports() {
    isolate();
    let failures = [
        "BEFORE INSERT ON policy_agents",
        "BEFORE INSERT ON policy_revisions WHEN NEW.source = 'save'",
        "BEFORE UPDATE OF export_hash ON policy_agents WHEN NEW.export_hash IS NOT NULL",
    ];
    for (n, failure) in failures.iter().enumerate() {
        let p = Project::new().await;
        let root = p.dir.path();
        // Policy exports into an existing Claude Code agents folder.
        std::fs::create_dir_all(root.join(".claude/agents")).unwrap();
        let global_pool = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
            .await
            .unwrap();
        let old = Registry::new(global_pool, Some(p.db.pool().clone()))
            .with_module(Arc::new(ModuleStatus::on()));
        let id = format!("s{n}-agent");
        let agent = definition(json!({"id": id, "name": "S", "description": "d",
                                      "instructions": "one"}));
        old.create(Scope::Project, agent, "gary").await.unwrap();
        old.set_enabled(&id, true).await.unwrap();
        // The trigger text is one of the fixed strings above.
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "CREATE TRIGGER fail_save {failure} BEGIN SELECT RAISE(ABORT, 'injected'); END"
        )))
        .execute(p.db.pool())
        .await
        .unwrap();
        let registry = p.registry().await;
        let failed = ax_mcp::agent_migration::migrate(&registry, p.db.pool(), root, false)
            .await
            .unwrap_err();
        assert!(failed.contains("nothing was kept"), "{failure}: {failed}");
        assert!(p.file(&id).is_none(), "{failure}: the policy file is left");
        assert!(
            !root.join(format!(".claude/agents/{id}.md")).exists(),
            "{failure}: the IDE copy is left"
        );
        let left: i64 = sqlx::query_scalar(
            "SELECT (SELECT COUNT(*) FROM policy_agents WHERE name = ?1)
                  + (SELECT COUNT(*) FROM policy_revisions WHERE item_id = ?1)",
        )
        .bind(&id)
        .fetch_one(p.db.pool())
        .await
        .unwrap();
        assert_eq!(left, 0, "{failure}");
        sqlx::query("DROP TRIGGER fail_save")
            .execute(p.db.pool())
            .await
            .unwrap();
        let report = ax_mcp::agent_migration::migrate(&registry, p.db.pool(), root, false)
            .await
            .unwrap();
        assert_eq!(report.items[0].outcome, "imported", "{failure}");
        assert!(p.file(&id).is_some(), "{failure}");
        assert!(
            root.join(format!(".claude/agents/{id}.md")).exists(),
            "{failure}: {:?}",
            p.file(&id)
        );
        assert_eq!(registry.get(&id).await.unwrap().version, 1, "{failure}");
    }
}

/// Review round 5: an error answer carries the failed refresh too, so an
/// agent that was not read in does not just look missing.
#[tokio::test]
async fn an_error_answer_carries_the_failed_refresh() {
    isolate();
    let p = Project::new().await;
    let root = p.dir.path();
    // Reading the agents in fails the same way on every platform: a file
    // added by hand cannot be indexed.
    break_the_refresh(&p).await;
    let failed = ax_mcp::remote::orchestration::tool(
        root,
        &json!({"action": "agent", "id": "by-hand"}),
        "gary",
    )
    .await
    .unwrap_err();
    assert!(
        failed.contains("Warning") && failed.contains("injected"),
        "{failed}"
    );
}

/// Review round 4: when `.agents/agents` cannot be read in, the remote tool
/// says so with its answer instead of looking like "no agents".
#[tokio::test]
async fn a_failed_refresh_is_shown_with_the_answer() {
    isolate();
    let p = Project::new().await;
    let root = p.dir.path();
    // Reading the agents in fails the same way on every platform: a file
    // added by hand cannot be indexed.
    break_the_refresh(&p).await;
    let answer = ax_mcp::remote::orchestration::tool(root, &json!({"action": "agents"}), "gary")
        .await
        .unwrap();
    assert!(
        answer["warning"].as_str().unwrap().contains("injected"),
        "{answer}"
    );
    assert!(
        answer["text"].as_str().unwrap().contains("Warning"),
        "{answer}"
    );
}

/// SPEC-05 scenario 21: a remote credential changes project agents only, is
/// written to the audit trail as itself, and a client key cannot change
/// anything an author or operator decides.
#[tokio::test]
async fn a_remote_credential_changes_project_agents_only_as_itself() {
    use ax_orchestrator::gate::Identity;
    isolate();
    // The module is on for this machine (the other tests here pass their own
    // module switch to the registry).
    let machine = std::path::PathBuf::from(std::env::var_os("AX_HOME_DIR").unwrap()).join(".ax");
    std::fs::create_dir_all(&machine).unwrap();
    std::fs::write(
        machine.join("config.json"),
        r#"{"orchestration":{"enabled":true}}"#,
    )
    .unwrap();
    let p = Project::new().await;
    let root = p.dir.path();
    let registry = p.registry().await;
    let global_id = format!("machine-{}", uuid::Uuid::new_v4().simple());
    registry
        .create(
            Scope::Global,
            definition(json!({"id": global_id, "name": "machine helper", "vendor": "claude"})),
            "gary",
        )
        .await
        .unwrap();
    let admin = Identity::ProjectAdmin {
        actor: "key-7".into(),
    };
    for args in [
        json!({"action": "agentEnable", "id": global_id}),
        json!({"action": "agentDisable", "id": global_id}),
        json!({"action": "agentSave", "body": {"id": global_id, "name": "x", "vendor": "claude"}}),
    ] {
        let refused = ax_mcp::remote::orchestration::remote_tool(root, &args, &admin)
            .await
            .unwrap_err();
        assert!(
            refused.contains("global agents are changed on the machine"),
            "{args}: {refused}"
        );
    }
    // Review 08-1: agentValidate gives the verdict agentSave gives (U9).
    let verdict = ax_mcp::remote::orchestration::remote_tool(
        root,
        &json!({"action": "agentValidate", "body": {"id": global_id, "name": "x", "vendor": "claude"}}),
        &admin,
    )
    .await
    .unwrap();
    assert_eq!(verdict["valid"], json!(false), "{verdict}");
    assert!(
        verdict["problem"]
            .as_str()
            .unwrap_or_default()
            .contains("global agents are changed on the machine"),
        "{verdict}"
    );
    // The machine's own interface still changes it.
    ax_mcp::remote::orchestration::tool(
        root,
        &json!({"action": "agentEnable", "id": global_id}),
        "gary",
    )
    .await
    .unwrap();
    // A project agent: created and enabled, audited as the credential.
    let saved = ax_mcp::remote::orchestration::remote_tool(
        root,
        &json!({"action": "templateInstall", "id": "code-reviewer"}),
        &admin,
    )
    .await
    .unwrap();
    assert_eq!(saved["enabled"], json!(false), "{saved}");
    ax_mcp::remote::orchestration::remote_tool(
        root,
        &json!({"action": "agentEnable", "id": "code-reviewer"}),
        &admin,
    )
    .await
    .unwrap();
    assert!(registry.get("code-reviewer").await.unwrap().enabled);
    let actors: Vec<String> =
        sqlx::query_scalar("SELECT DISTINCT actor FROM orch_audit WHERE subject = 'code-reviewer'")
            .fetch_all(p.db.pool())
            .await
            .unwrap();
    assert_eq!(actors, vec!["key-7".to_string()]);
    // A client key reads and stops, nothing more; the refusal is audited.
    let client = Identity::Client {
        actor: "client-3".into(),
    };
    ax_mcp::remote::orchestration::remote_tool(root, &json!({"action": "agents"}), &client)
        .await
        .unwrap();
    let refused = ax_mcp::remote::orchestration::remote_tool(
        root,
        &json!({"action": "killSwitch", "state": "off"}),
        &client,
    )
    .await
    .unwrap_err();
    assert!(
        refused.contains("this credential cannot turn the kill switch off"),
        "{refused}"
    );
    ax_mcp::remote::orchestration::remote_tool(
        root,
        &json!({"action": "killSwitch", "state": "on"}),
        &client,
    )
    .await
    .unwrap();
    let audited: Vec<String> =
        sqlx::query_scalar("SELECT actor FROM orch_audit WHERE action = 'gate.refused'")
            .fetch_all(p.db.pool())
            .await
            .unwrap();
    assert_eq!(audited, vec!["client-3".to_string()]);
}

/// SPEC-05 X15: grants are a policy key that maps to the definition, are
/// never exported to the vendor file, and a change through the policy
/// interface is audited.
#[tokio::test]
async fn grants_are_policy_only_and_a_change_is_audited() {
    isolate();
    let p = Project::new().await;
    let root = p.dir.path();
    // The audit trail lives in the orchestration tables; a project that never
    // used the module has none, and nothing is created for it.
    ax_orchestrator::ensure_schema(p.db.pool()).await.unwrap();
    let frontmatter = ax_policy::AgentFrontmatter::from_json(&json!({
        "name": "fetcher", "description": "Fetches", "vendor": "claude",
        "grants": { "network": "unenforced-accepted" } }))
    .unwrap();
    check_policy_agent(p.db.pool(), root, &frontmatter, "Fetch.")
        .await
        .unwrap();
    let before = ax_mcp::orchestration_host::grants_of(p.db.pool(), root, "fetcher").await;
    assert!(before.is_empty());
    ax_policy::save_agent(p.db.pool(), root, frontmatter, "Fetch.")
        .await
        .unwrap();
    ax_mcp::orchestration_host::audit_policy_grants(p.db.pool(), root, "fetcher", &before)
        .await
        .unwrap();
    let registry = p.registry().await;
    let stored = registry.get("fetcher").await.unwrap();
    assert!(stored.definition.grants.contains_key("network"));
    let audit: Vec<(String, String)> =
        sqlx::query_as("SELECT actor, detail FROM orch_audit WHERE action = 'agent.grants'")
            .fetch_all(p.db.pool())
            .await
            .unwrap();
    assert_eq!(
        audit,
        vec![(
            "policy".to_string(),
            "added: network; removed: ".to_string()
        )]
    );
    // An unknown grant key does not map.
    let unknown = ax_policy::AgentFrontmatter::from_json(&json!({
        "name": "odd", "description": "Odd", "grants": { "everything": "unenforced-accepted" } }))
    .unwrap();
    let refused = check_policy_agent(p.db.pool(), root, &unknown, "")
        .await
        .unwrap_err();
    assert!(refused.contains("grants names"), "{refused}");
    assert!(ax_policy::ORCHESTRATION_ONLY_KEYS.contains(&"grants"));
}

/// Review 08-2: the preview of a project's override of a global agent (an
/// item with `overrides: global`) is the global agent with that draft in place
/// of the stored override; a plain draft with a global agent's id is refused,
/// as its save is.
#[tokio::test]
async fn the_preview_of_an_override_is_the_global_agent_with_the_draft_patch() {
    isolate();
    let machine = std::path::PathBuf::from(std::env::var_os("AX_HOME_DIR").unwrap()).join(".ax");
    std::fs::create_dir_all(&machine).unwrap();
    std::fs::write(
        machine.join("config.json"),
        r#"{"orchestration":{"enabled":true}}"#,
    )
    .unwrap();
    let p = Project::new().await;
    let root = p.dir.path();
    let registry = p.registry().await;
    let id = format!("ov-{}", uuid::Uuid::new_v4().simple());
    registry
        .create(
            Scope::Global,
            definition(json!({"id": id, "name": "Global", "vendor": "claude",
                              "instructions": "Global instructions.",
                              "permissions": {"filesystem": "write"}})),
            "gary",
        )
        .await
        .unwrap();
    let stored: ax_orchestrator::Patch =
        serde_json::from_value(json!({"permissions": {"filesystem": "read"}})).unwrap();
    registry
        .set_project_override(&id, stored, "gary")
        .await
        .unwrap();
    let call = |args: serde_json::Value| async move {
        ax_mcp::remote::orchestration::tool(root, &args, "gary").await
    };
    // The draft sets a model; the stored override's filesystem is replaced by
    // the draft's (none: the global agent's write), the global instructions stay.
    let shown = call(json!({"action": "agentPreview", "item": {
        "frontmatter": {"name": id, "description": "x", "overrides": "global", "model": "draft-model"},
        "body": ""}}))
    .await
    .unwrap();
    let resolved = &shown["resolved"];
    assert_eq!(resolved["model"], json!("draft-model"), "{shown}");
    assert_eq!(
        resolved["instructions"],
        json!("Global instructions."),
        "{shown}"
    );
    assert_eq!(
        resolved["permissions"]["filesystem"],
        json!("write"),
        "{shown}"
    );
    // The stored override itself previews as saved.
    let same = call(json!({"action": "agentPreview", "item": {
        "frontmatter": {"name": id, "description": "x", "overrides": "global",
                        "permissions": {"filesystem": "read"}},
        "body": ""}}))
    .await
    .unwrap();
    let blockers = same["readiness"]["blockers"].to_string();
    assert!(!blockers.contains("not saved"), "{same}");
    // A plain draft with the global id: refused, as the save refuses it.
    let plain = call(json!({"action": "agentPreview", "item": {
        "frontmatter": {"name": id, "description": "x"}, "body": ""}}))
    .await
    .unwrap_err();
    assert!(plain.contains("overrides: global"), "{plain}");
}

/// Review 08-4: an override of a global agent is a patch; a key the patch
/// cannot hold (context, grants, vendor overrides, parent) is refused by name,
/// not saved and then ignored.
#[tokio::test]
async fn an_override_refuses_keys_it_cannot_apply() {
    isolate();
    let machine = std::path::PathBuf::from(std::env::var_os("AX_HOME_DIR").unwrap()).join(".ax");
    std::fs::create_dir_all(&machine).unwrap();
    std::fs::write(
        machine.join("config.json"),
        r#"{"orchestration":{"enabled":true}}"#,
    )
    .unwrap();
    let p = Project::new().await;
    let root = p.dir.path();
    let registry = p.registry().await;
    let id = format!("ovk-{}", uuid::Uuid::new_v4().simple());
    registry
        .create(
            Scope::Global,
            definition(json!({"id": id, "name": "Global", "vendor": "claude"})),
            "gary",
        )
        .await
        .unwrap();
    // A plain patch key is fine.
    let fine = ax_mcp::remote::orchestration::tool(
        root,
        &json!({"action": "agentValidate", "item": {
            "frontmatter": {"name": id, "description": "x", "overrides": "global", "model": "m"},
            "body": ""}}),
        "gary",
    )
    .await
    .unwrap();
    assert_eq!(fine["valid"], json!(true), "{fine}");
    let verdict = ax_mcp::remote::orchestration::tool(
        root,
        &json!({"action": "agentValidate", "item": {
            "frontmatter": {"name": id, "description": "x", "overrides": "global",
                            "context": {"matching": true}},
            "body": ""}}),
        "gary",
    )
    .await
    .unwrap();
    assert_eq!(verdict["valid"], json!(false), "{verdict}");
    assert!(
        verdict["problem"]
            .as_str()
            .unwrap_or_default()
            .contains("context"),
        "{verdict}"
    );
}

/// Review 08-5: with a conflicting project file stored (a global agent's id
/// without `overrides: global`), a plain item with that id is still refused,
/// never previewed as the global layer.
#[tokio::test]
async fn a_plain_item_with_a_global_id_is_refused_also_beside_a_conflicting_file() {
    isolate();
    let machine = std::path::PathBuf::from(std::env::var_os("AX_HOME_DIR").unwrap()).join(".ax");
    std::fs::create_dir_all(&machine).unwrap();
    std::fs::write(
        machine.join("config.json"),
        r#"{"orchestration":{"enabled":true}}"#,
    )
    .unwrap();
    let p = Project::new().await;
    let root = p.dir.path();
    let registry = p.registry().await;
    let id = format!("glc-{}", uuid::Uuid::new_v4().simple());
    registry
        .create(
            Scope::Global,
            definition(json!({"id": id, "name": "Global", "vendor": "claude"})),
            "gary",
        )
        .await
        .unwrap();
    let folder = root.join(".agents/agents");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join(format!("{id}.md")),
        format!("---\nname: {id}\ndescription: d\nmodel: zz\n---\n\nBody.\n"),
    )
    .unwrap();
    let refused = ax_mcp::remote::orchestration::tool(
        root,
        &json!({"action": "agentPreview", "item": {
            "frontmatter": {"name": id, "description": "d", "model": "zz"}, "body": "Body."}}),
        "gary",
    )
    .await
    .unwrap_err();
    assert!(refused.contains("overrides: global"), "{refused}");
}

/// Review 08-5: `kind` is refused in an override like the other keys a patch
/// cannot hold, and a hand-written override file that holds one is a problem
/// with the agent, not a patch that silently lost it.
#[tokio::test]
async fn an_override_with_a_key_the_patch_drops_is_named() {
    isolate();
    let machine = std::path::PathBuf::from(std::env::var_os("AX_HOME_DIR").unwrap()).join(".ax");
    std::fs::create_dir_all(&machine).unwrap();
    std::fs::write(
        machine.join("config.json"),
        r#"{"orchestration":{"enabled":true}}"#,
    )
    .unwrap();
    let p = Project::new().await;
    let root = p.dir.path();
    let registry = p.registry().await;
    let id = format!("ovd-{}", uuid::Uuid::new_v4().simple());
    registry
        .create(
            Scope::Global,
            definition(json!({"id": id, "name": "Global", "vendor": "claude"})),
            "gary",
        )
        .await
        .unwrap();
    let verdict = ax_mcp::remote::orchestration::tool(
        root,
        &json!({"action": "agentValidate", "item": {
            "frontmatter": {"name": id, "description": "x", "overrides": "global",
                            "kind": "template"},
            "body": ""}}),
        "gary",
    )
    .await
    .unwrap();
    assert_eq!(verdict["valid"], json!(false), "{verdict}");
    assert!(
        verdict["problem"]
            .as_str()
            .unwrap_or_default()
            .contains("kind"),
        "{verdict}"
    );
    // Written past the checks, as a hand edit would be.
    let frontmatter = ax_policy::AgentFrontmatter::from_json(&json!({
        "name": id, "description": "x", "overrides": "global", "model": "m",
        "grants": {"git": "unenforced-accepted"}
    }))
    .unwrap();
    ax_policy::save_agent(p.db.pool(), root, frontmatter, "")
        .await
        .unwrap();
    let (_, problem) = registry.lookup(&id).await.unwrap();
    let problem = problem
        .map(|problem| problem.to_string())
        .unwrap_or_default();
    assert!(problem.contains("grants"), "{problem}");
}

/// Review 08-6 (scenario 11): a stale restore is refused with `conflict`,
/// also when the version it restores equals the stored one.
#[tokio::test]
async fn a_stale_restore_of_equal_content_is_a_conflict() {
    isolate();
    let p = Project::new().await;
    let registry = p.registry().await;
    let id = format!("rst-{}", uuid::Uuid::new_v4().simple());
    let agent = |model: &str| definition(json!({"id": id, "name": "G", "model": model}));
    registry
        .create(Scope::Global, agent("a"), "gary")
        .await
        .unwrap();
    registry.save(&id, agent("b"), 1, "gary").await.unwrap();
    registry.save(&id, agent("a"), 2, "gary").await.unwrap();
    match registry.restore_based_on(&id, 1, Some(2), "gary").await {
        Err(Error::Conflict {
            current: 3,
            based_on: 2,
        }) => {}
        other => panic!("{other:?}"),
    }
}

/// Review 08-7: a display name in an override is refused by name too (a
/// patch has no place for it), and metadata is named by the keys the file
/// holds, not as `metadata`.
#[tokio::test]
async fn an_override_names_a_display_name_and_the_metadata_keys() {
    isolate();
    let machine = std::path::PathBuf::from(std::env::var_os("AX_HOME_DIR").unwrap()).join(".ax");
    std::fs::create_dir_all(&machine).unwrap();
    std::fs::write(
        machine.join("config.json"),
        r#"{"orchestration":{"enabled":true}}"#,
    )
    .unwrap();
    let p = Project::new().await;
    let root = p.dir.path();
    let registry = p.registry().await;
    let id = format!("ovn-{}", uuid::Uuid::new_v4().simple());
    registry
        .create(
            Scope::Global,
            definition(json!({"id": id, "name": "Global", "vendor": "claude"})),
            "gary",
        )
        .await
        .unwrap();
    let verdict = ax_mcp::remote::orchestration::tool(
        root,
        &json!({"action": "agentValidate", "item": {
            "frontmatter": {"name": id, "description": "x", "overrides": "global",
                            "displayName": "Mine", "tags": ["a"]},
            "body": ""}}),
        "gary",
    )
    .await
    .unwrap();
    assert_eq!(verdict["valid"], json!(false), "{verdict}");
    let problem = verdict["problem"].as_str().unwrap_or_default();
    assert!(
        problem.contains("displayName")
            && problem.contains("tags")
            && !problem.contains("metadata"),
        "{verdict}"
    );
}

//! The registry behaviours of SPEC-1, in the order of that document.

use ax_orchestrator::{
    orchestration_enabled, orchestration_enabled_from, parse_definition, AgentDefinition, Error,
    Filesystem, LayerKind, Network, Patch, RefKind, Registry, Scope,
};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::path::Path;

async fn open(path: &Path) -> SqlitePool {
    SqlitePoolOptions::new()
        .max_connections(8)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal),
        )
        .await
        .unwrap()
}

async fn run(pool: &SqlitePool, script: &'static str) {
    // A trigger body holds semicolons of its own, so it runs as one statement.
    let statements: Vec<&'static str> = if script.trim_start().starts_with("CREATE TRIGGER") {
        vec![script]
    } else {
        script.split(';').filter(|s| !s.trim().is_empty()).collect()
    };
    for statement in statements {
        sqlx::query(statement).execute(pool).await.unwrap();
    }
}

struct Fixture {
    dir: tempfile::TempDir,
    global: SqlitePool,
    project: SqlitePool,
    registry: Registry,
}

/// A machine store and a project store with the tables that references point at.
async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let global = open(&dir.path().join("global.db")).await;
    let project = open(&dir.path().join("ax.db")).await;
    run(
        &project,
        "CREATE TABLE policy_skills (name TEXT PRIMARY KEY);
         CREATE TABLE policy_rules (id TEXT PRIMARY KEY);
         CREATE TABLE specs (id TEXT PRIMARY KEY);
         CREATE TABLE plans (id TEXT PRIMARY KEY);
         INSERT INTO policy_skills VALUES ('x'), ('y');
         INSERT INTO policy_rules VALUES ('r1');
         INSERT INTO specs VALUES ('s1');
         INSERT INTO plans VALUES ('p1')",
    )
    .await;
    run(
        &global,
        "CREATE TABLE global_policy_skills (item_id TEXT);
         CREATE TABLE global_policy_rules (item_id TEXT);
         INSERT INTO global_policy_skills VALUES ('gx');
         INSERT INTO global_policy_rules VALUES ('gr')",
    )
    .await;
    let registry = Registry::new(global.clone(), Some(project.clone()));
    Fixture {
        dir,
        global,
        project,
        registry,
    }
}

fn def(value: serde_json::Value) -> AgentDefinition {
    serde_json::from_value(value).unwrap()
}

fn agent(id: &str) -> AgentDefinition {
    def(json!({ "id": id, "name": id }))
}

async fn revisions(pool: &SqlitePool, id: &str) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM orch_agent_revisions WHERE agent_id = ?1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

fn widens(error: Error, field: &str, agent: &str) {
    assert_eq!(
        error,
        Error::Widens {
            field: field.into(),
            agent: agent.into()
        }
    );
}

// Create, save, history

#[tokio::test]
async fn a_created_agent_is_version_1_disabled_and_readable() {
    let f = fixture().await;
    let created = f
        .registry
        .create(Scope::Project, agent("reviewer"), "gary")
        .await
        .unwrap();
    let read = f.registry.get("reviewer").await.unwrap();
    assert_eq!(read, created);
    assert_eq!(read.version, 1);
    assert!(!read.enabled);
    assert!(!read.archived);
    assert_eq!(read.source, "create");
    assert_eq!(read.actor, "gary");
    assert_eq!(read.based_on, None);
    assert_eq!(read.scope, Scope::Project);
    assert_eq!(read.definition, agent("reviewer"));
    assert_eq!(read.content_hash.len(), 64);
    assert!(read.content_hash.chars().all(|c| c.is_ascii_hexdigit()));
    assert!(read.created_at > 1_700_000_000_000);
}

#[tokio::test]
async fn creating_an_existing_id_is_refused() {
    let f = fixture().await;
    f.registry
        .create(Scope::Project, agent("reviewer"), "gary")
        .await
        .unwrap();
    let error = f
        .registry
        .create(Scope::Project, agent("reviewer"), "gary")
        .await
        .unwrap_err();
    assert_eq!(
        error,
        Error::AlreadyExists {
            id: "reviewer".into(),
            scope: Scope::Project
        }
    );
    assert_eq!(revisions(&f.project, "reviewer").await, 1);
}

#[tokio::test]
async fn a_save_appends_a_revision_and_keeps_the_previous_body() {
    let f = fixture().await;
    f.registry
        .create(Scope::Project, agent("reviewer"), "gary")
        .await
        .unwrap();
    let mut next = agent("reviewer");
    next.description = "Reviews changes.".into();
    let saved = f
        .registry
        .save("reviewer", next.clone(), 1, "gary")
        .await
        .unwrap();
    assert_eq!(saved.version, 2);
    assert_eq!(saved.based_on, Some(1));
    assert_eq!(saved.source, "edit");
    let history = f.registry.history("reviewer").await.unwrap();
    assert_eq!(
        history.iter().map(|r| r.version).collect::<Vec<_>>(),
        vec![1, 2]
    );
    assert_eq!(history[0].definition, agent("reviewer"));
    assert_eq!(history[1].definition, next);
    assert_ne!(history[0].content_hash, history[1].content_hash);
    assert_eq!(f.registry.get("reviewer").await.unwrap().version, 2);
}

#[tokio::test]
async fn a_save_with_the_same_body_adds_no_revision() {
    let f = fixture().await;
    f.registry
        .create(Scope::Project, agent("reviewer"), "gary")
        .await
        .unwrap();
    let saved = f
        .registry
        .save("reviewer", agent("reviewer"), 1, "gary")
        .await
        .unwrap();
    assert_eq!(saved.version, 1);
    assert_eq!(revisions(&f.project, "reviewer").await, 1);
}

#[tokio::test]
async fn a_save_based_on_an_old_version_is_a_conflict() {
    let f = fixture().await;
    f.registry
        .create(Scope::Project, agent("reviewer"), "gary")
        .await
        .unwrap();
    let mut second = agent("reviewer");
    second.description = "two".into();
    f.registry
        .save("reviewer", second, 1, "gary")
        .await
        .unwrap();
    let mut third = agent("reviewer");
    third.description = "three".into();
    let error = f
        .registry
        .save("reviewer", third, 1, "gary")
        .await
        .unwrap_err();
    assert_eq!(
        error,
        Error::Conflict {
            current: 2,
            based_on: 1
        }
    );
    assert_eq!(revisions(&f.project, "reviewer").await, 2);
    assert_eq!(
        f.registry
            .get("reviewer")
            .await
            .unwrap()
            .definition
            .description,
        "two"
    );
}

#[tokio::test]
async fn history_is_not_capped() {
    let f = fixture().await;
    f.registry
        .create(Scope::Project, agent("reviewer"), "gary")
        .await
        .unwrap();
    for version in 1..=60 {
        let mut next = agent("reviewer");
        next.description = format!("edit {version}");
        f.registry
            .save("reviewer", next, version, "gary")
            .await
            .unwrap();
    }
    let history = f.registry.history("reviewer").await.unwrap();
    assert_eq!(
        history.iter().map(|r| r.version).collect::<Vec<_>>(),
        (1..=61).collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn restore_writes_the_old_body_as_a_new_revision() {
    let f = fixture().await;
    let first = f
        .registry
        .create(Scope::Project, agent("reviewer"), "gary")
        .await
        .unwrap();
    for version in 1..=2 {
        let mut next = agent("reviewer");
        next.description = format!("edit {version}");
        f.registry
            .save("reviewer", next, version, "gary")
            .await
            .unwrap();
    }
    let restored = f.registry.restore("reviewer", 1, "anna").await.unwrap();
    assert_eq!(restored.version, 4);
    assert_eq!(restored.source, "restore");
    assert_eq!(restored.actor, "anna");
    assert_eq!(restored.based_on, Some(3));
    assert_eq!(restored.definition, first.definition);
    assert_eq!(restored.content_hash, first.content_hash);
    assert_eq!(
        f.registry.restore("reviewer", 9, "anna").await.unwrap_err(),
        Error::not_found("agent", "reviewer@9")
    );
}

#[tokio::test]
async fn the_id_cannot_change_in_a_save() {
    let f = fixture().await;
    f.registry
        .create(Scope::Project, agent("reviewer"), "gary")
        .await
        .unwrap();
    let error = f
        .registry
        .save("reviewer", agent("other"), 1, "gary")
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Invalid(ref text) if text.contains("id")));
    assert_eq!(
        f.registry
            .save("missing", agent("missing"), 1, "gary")
            .await
            .unwrap_err(),
        Error::not_found("agent", "missing")
    );
}

// Scopes

#[tokio::test]
async fn a_project_lists_its_own_and_the_global_agents() {
    let f = fixture().await;
    f.registry
        .create(Scope::Global, agent("helper"), "gary")
        .await
        .unwrap();
    f.registry
        .create(Scope::Project, agent("reviewer"), "gary")
        .await
        .unwrap();
    let listed: Vec<(String, Scope)> = f
        .registry
        .list(false)
        .await
        .unwrap()
        .into_iter()
        .map(|r| (r.definition.id, r.scope))
        .collect();
    assert_eq!(
        listed,
        vec![
            ("helper".to_string(), Scope::Global),
            ("reviewer".to_string(), Scope::Project)
        ]
    );
    let machine = Registry::new(f.global.clone(), None);
    let listed: Vec<String> = machine
        .list(false)
        .await
        .unwrap()
        .into_iter()
        .map(|r| r.definition.id)
        .collect();
    assert_eq!(listed, vec!["helper".to_string()]);
    assert!(matches!(
        machine.create(Scope::Project, agent("x"), "gary").await,
        Err(Error::Invalid(_))
    ));
}

#[tokio::test]
async fn a_project_agent_cannot_take_a_global_id() {
    let f = fixture().await;
    f.registry
        .create(Scope::Global, agent("helper"), "gary")
        .await
        .unwrap();
    assert_eq!(
        f.registry
            .create(Scope::Project, agent("helper"), "gary")
            .await
            .unwrap_err(),
        Error::AlreadyExists {
            id: "helper".into(),
            scope: Scope::Global
        }
    );
    f.registry
        .create(Scope::Project, agent("reviewer"), "gary")
        .await
        .unwrap();
    assert_eq!(
        f.registry
            .create(Scope::Global, agent("reviewer"), "gary")
            .await
            .unwrap_err(),
        Error::AlreadyExists {
            id: "reviewer".into(),
            scope: Scope::Project
        }
    );
}

#[tokio::test]
async fn a_global_agent_cannot_reference_project_specs_or_plans() {
    let f = fixture().await;
    for field in ["specs", "plans"] {
        let body = def(json!({ "id": "helper", "name": "helper", field: ["s1"] }));
        let error = f
            .registry
            .create(Scope::Global, body, "gary")
            .await
            .unwrap_err();
        assert!(
            matches!(error, Error::Invalid(ref text) if text.contains(field)),
            "{error:?}"
        );
    }
    // A global parent must itself be global.
    f.registry
        .create(Scope::Project, agent("local"), "gary")
        .await
        .unwrap();
    let error = f
        .registry
        .create(
            Scope::Global,
            def(json!({ "id": "helper", "name": "helper", "parent": "local" })),
            "gary",
        )
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Invalid(ref text) if text.contains("parent")));
}

// Precedence and resolve

async fn parent_and_child(f: &Fixture, parent: serde_json::Value, child: serde_json::Value) {
    f.registry
        .create(Scope::Project, def(parent), "gary")
        .await
        .unwrap();
    f.registry
        .create(Scope::Project, def(child), "gary")
        .await
        .unwrap();
}

#[tokio::test]
async fn a_child_replaces_scalars_and_lists_of_its_parent() {
    let f = fixture().await;
    parent_and_child(
        &f,
        json!({ "id": "base", "name": "Base", "model": "a", "vendor": "claude", "skills": ["x"] }),
        json!({ "id": "kid", "name": "Kid", "parent": "base", "model": "b", "skills": ["y"] }),
    )
    .await;
    let resolved = f.registry.resolve("kid", None).await.unwrap();
    assert_eq!(resolved.merged.model.as_deref(), Some("b"));
    assert_eq!(resolved.merged.vendor.as_deref(), Some("claude"));
    assert_eq!(resolved.merged.skills, vec!["y".to_string()]);
    assert_eq!(resolved.id, "kid");
    assert_eq!(resolved.name, "Kid");
}

#[tokio::test]
async fn append_adds_to_the_parent_list_without_duplicates() {
    let f = fixture().await;
    parent_and_child(
        &f,
        json!({ "id": "base", "name": "Base", "skills": ["x"] }),
        json!({ "id": "kid", "name": "Kid", "parent": "base", "skills": ["y", "x"],
                "listMode": { "skills": "append" } }),
    )
    .await;
    let resolved = f.registry.resolve("kid", None).await.unwrap();
    assert_eq!(
        resolved.merged.skills,
        vec!["x".to_string(), "y".to_string()]
    );
}

#[tokio::test]
async fn an_absent_field_inherits() {
    let f = fixture().await;
    parent_and_child(
        &f,
        json!({ "id": "base", "name": "Base", "instructions": "Be exact.", "rules": ["r1"],
                "specs": ["s1"], "plans": ["p1"],
                "fallbacks": [{ "vendor": "codex", "model": "m" }],
                "memory": { "scopes": ["project"], "tags": ["site"], "maxItems": 5 } }),
        json!({ "id": "kid", "name": "Kid", "parent": "base" }),
    )
    .await;
    let resolved = f.registry.resolve("kid", None).await.unwrap();
    assert_eq!(resolved.merged.instructions, "Be exact.");
    assert_eq!(resolved.merged.rules, vec!["r1".to_string()]);
    assert_eq!(resolved.merged.specs, vec!["s1".to_string()]);
    assert_eq!(resolved.merged.plans, vec!["p1".to_string()]);
    assert_eq!(resolved.merged.fallbacks[0].vendor, "codex");
    assert_eq!(resolved.merged.memory.max_items, Some(5));
}

#[tokio::test]
async fn a_project_override_applies_over_a_global_agent_only_in_that_project() {
    let f = fixture().await;
    f.registry
        .create(
            Scope::Global,
            def(json!({ "id": "helper", "name": "Helper", "model": "a" })),
            "gary",
        )
        .await
        .unwrap();
    let patch: Patch = serde_json::from_value(json!({ "model": "c" })).unwrap();
    assert_eq!(
        f.registry
            .set_project_override("helper", patch.clone(), "gary")
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        f.registry
            .set_project_override("helper", patch, "gary")
            .await
            .unwrap(),
        1,
        "the same override adds no version"
    );
    let patch: Patch = serde_json::from_value(json!({ "model": "d" })).unwrap();
    assert_eq!(
        f.registry
            .set_project_override("helper", patch, "gary")
            .await
            .unwrap(),
        2
    );
    let here = f.registry.resolve("helper", None).await.unwrap();
    assert_eq!(here.merged.model.as_deref(), Some("d"));
    let other = Registry::new(
        f.global.clone(),
        Some(open(&f.dir.path().join("other.db")).await),
    );
    let there = other.resolve("helper", None).await.unwrap();
    assert_eq!(there.merged.model.as_deref(), Some("a"));
    // Only a global agent takes a project override.
    f.registry
        .create(Scope::Project, agent("local"), "gary")
        .await
        .unwrap();
    assert!(matches!(
        f.registry
            .set_project_override("local", Patch::default(), "gary")
            .await,
        Err(Error::Invalid(_))
    ));
    assert_eq!(
        f.registry
            .set_project_override("nobody", Patch::default(), "gary")
            .await
            .unwrap_err(),
        Error::not_found("agent", "nobody")
    );
}

#[tokio::test]
async fn a_vendor_override_applies_last_and_only_for_that_vendor() {
    let f = fixture().await;
    f.registry
        .create(
            Scope::Global,
            def(json!({ "id": "helper", "name": "Helper", "model": "a",
                        "vendorOverrides": { "claude": { "model": "d", "instructions": "Short." } } })),
            "gary",
        )
        .await
        .unwrap();
    let patch: Patch = serde_json::from_value(json!({ "model": "c" })).unwrap();
    f.registry
        .set_project_override("helper", patch, "gary")
        .await
        .unwrap();
    let claude = f.registry.resolve("helper", Some("claude")).await.unwrap();
    assert_eq!(claude.merged.model.as_deref(), Some("d"));
    assert_eq!(claude.merged.instructions, "Short.");
    for vendor in [Some("codex"), None] {
        let other = f.registry.resolve("helper", vendor).await.unwrap();
        assert_eq!(other.merged.model.as_deref(), Some("c"));
        assert_eq!(other.merged.instructions, "");
    }
}

#[tokio::test]
async fn resolve_reports_the_layers_it_used() {
    let f = fixture().await;
    f.registry
        .create(
            Scope::Global,
            def(json!({ "id": "base", "name": "Base", "kind": "template",
                        "vendorOverrides": { "claude": { "model": "t" } } })),
            "gary",
        )
        .await
        .unwrap();
    f.registry
        .create(
            Scope::Global,
            def(json!({ "id": "helper", "name": "Helper", "parent": "base",
                        "vendorOverrides": { "claude": { "model": "d" } } })),
            "gary",
        )
        .await
        .unwrap();
    let mut edit = f.registry.get("helper").await.unwrap().definition;
    edit.description = "second".into();
    f.registry.save("helper", edit, 1, "gary").await.unwrap();
    let patch: Patch = serde_json::from_value(json!({ "model": "c" })).unwrap();
    f.registry
        .set_project_override("helper", patch, "gary")
        .await
        .unwrap();
    let resolved = f.registry.resolve("helper", Some("claude")).await.unwrap();
    let layers: Vec<(LayerKind, Scope, &str, i64)> = resolved
        .merged
        .layers
        .iter()
        .map(|l| (l.kind, l.scope, l.id.as_str(), l.version))
        .collect();
    assert_eq!(
        layers,
        vec![
            (LayerKind::Agent, Scope::Global, "base", 1),
            (LayerKind::Agent, Scope::Global, "helper", 2),
            (LayerKind::ProjectOverride, Scope::Project, "helper", 1),
            (LayerKind::VendorOverride, Scope::Global, "base", 1),
            (LayerKind::VendorOverride, Scope::Global, "helper", 2),
        ]
    );
    assert_eq!(resolved.merged.model.as_deref(), Some("d"));
    assert_eq!(
        f.registry.resolve("nobody", None).await.unwrap_err(),
        Error::not_found("agent", "nobody")
    );
}

// Narrowing

#[tokio::test]
async fn a_child_cannot_widen_filesystem() {
    let f = fixture().await;
    f.registry
        .create(
            Scope::Project,
            def(json!({ "id": "base", "name": "Base", "permissions": { "filesystem": "read" } })),
            "gary",
        )
        .await
        .unwrap();
    let error = f
        .registry
        .create(
            Scope::Project,
            def(json!({ "id": "kid", "name": "Kid", "parent": "base",
                        "permissions": { "filesystem": "write" } })),
            "gary",
        )
        .await
        .unwrap_err();
    widens(error, "permissions.filesystem", "kid");
    assert_eq!(
        f.registry.get("kid").await.unwrap_err(),
        Error::not_found("agent", "kid")
    );
}

#[tokio::test]
async fn a_child_cannot_drop_a_budget_limit() {
    let f = fixture().await;
    f.registry
        .create(
            Scope::Project,
            def(json!({ "id": "base", "name": "Base", "budget": { "maxCostUsd": 5 } })),
            "gary",
        )
        .await
        .unwrap();
    let error = f
        .registry
        .create(
            Scope::Project,
            def(json!({ "id": "kid", "name": "Kid", "parent": "base",
                        "budget": { "maxCostUsd": 10 } })),
            "gary",
        )
        .await
        .unwrap_err();
    widens(error, "budget.maxCostUsd", "kid");
    let error = f
        .registry
        .create(
            Scope::Project,
            def(json!({ "id": "kid", "name": "Kid", "parent": "base",
                        "vendorOverrides": { "claude": { "budget": { "maxCostUsd": null } } } })),
            "gary",
        )
        .await
        .unwrap_err();
    widens(error, "budget.maxCostUsd", "kid");
}

#[tokio::test]
async fn a_child_cannot_turn_off_required_approval() {
    let f = fixture().await;
    f.registry
        .create(
            Scope::Project,
            def(json!({ "id": "base", "name": "Base",
                        "executionPolicy": { "requiresApproval": true } })),
            "gary",
        )
        .await
        .unwrap();
    let error = f
        .registry
        .create(
            Scope::Project,
            def(json!({ "id": "kid", "name": "Kid", "parent": "base",
                        "executionPolicy": { "requiresApproval": false } })),
            "gary",
        )
        .await
        .unwrap_err();
    widens(error, "executionPolicy.requiresApproval", "kid");
}

#[tokio::test]
async fn an_override_cannot_add_a_network_host() {
    let f = fixture().await;
    f.registry
        .create(
            Scope::Global,
            def(json!({ "id": "helper", "name": "Helper",
                        "permissions": { "network": { "allowlist": ["a.example"] } } })),
            "gary",
        )
        .await
        .unwrap();
    let patch: Patch = serde_json::from_value(
        json!({ "permissions": { "network": { "allowlist": ["a.example", "b.example"] } } }),
    )
    .unwrap();
    let error = f
        .registry
        .set_project_override("helper", patch, "gary")
        .await
        .unwrap_err();
    widens(error, "permissions.network", "helper");
    let overrides: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM orch_agent_overrides")
        .fetch_one(&f.project)
        .await
        .unwrap();
    assert_eq!(overrides, 0);
}

#[tokio::test]
async fn a_child_may_narrow_every_permission() {
    let f = fixture().await;
    parent_and_child(
        &f,
        json!({ "id": "base", "name": "Base",
                "permissions": { "filesystem": "write", "network": "any", "gitCommit": true,
                                 "gitPush": true, "gitBranches": ["main", "dev"], "deploy": true },
                "budget": { "maxCostUsd": 10, "maxTurns": 50 },
                "executionPolicy": { "timeoutSecs": 900, "maxRetries": 3 },
                "tools": { "allow": ["read", "edit", "bash"], "deny": ["rm"] } }),
        json!({ "id": "kid", "name": "Kid", "parent": "base",
                "permissions": { "filesystem": "read", "network": { "allowlist": ["a.example"] },
                                 "gitCommit": true, "gitPush": false, "gitBranches": ["dev"],
                                 "deploy": false },
                "budget": { "maxCostUsd": 2.5, "maxTurns": 50, "maxInputTokens": 1000 },
                "executionPolicy": { "timeoutSecs": 60, "maxRetries": 0, "requiresApproval": true },
                "tools": { "allow": ["read"], "deny": ["rm", "curl"] } }),
    )
    .await;
    let resolved = f.registry.resolve("kid", None).await.unwrap().merged;
    assert_eq!(resolved.permissions.filesystem, Filesystem::Read);
    assert_eq!(
        resolved.permissions.network,
        Network::Allowlist(["a.example".to_string()].into())
    );
    assert!(resolved.permissions.git_commit);
    assert!(!resolved.permissions.git_push);
    assert!(!resolved.permissions.deploy);
    assert_eq!(
        resolved.permissions.git_branches,
        ["dev".to_string()].into()
    );
    assert_eq!(resolved.budget.max_cost_usd, Some(2.5));
    assert_eq!(resolved.budget.max_turns, Some(50));
    assert_eq!(resolved.budget.max_input_tokens, Some(1000));
    assert_eq!(resolved.budget.max_output_tokens, None);
    assert_eq!(resolved.execution_policy.timeout_secs, Some(60));
    assert_eq!(resolved.execution_policy.max_retries, Some(0));
    assert!(resolved.execution_policy.requires_approval);
    assert_eq!(resolved.tools.allow, Some(["read".to_string()].into()));
    assert_eq!(
        resolved.tools.deny,
        ["curl".to_string(), "rm".to_string()].into()
    );
}

#[tokio::test]
async fn a_parent_change_that_would_widen_a_child_is_refused() {
    let f = fixture().await;
    parent_and_child(
        &f,
        json!({ "id": "base", "name": "Base", "budget": { "maxCostUsd": 10 } }),
        json!({ "id": "kid", "name": "Kid", "parent": "base", "budget": { "maxCostUsd": 8 } }),
    )
    .await;
    let lower = def(json!({ "id": "base", "name": "Base", "budget": { "maxCostUsd": 5 } }));
    let error = f.registry.save("base", lower, 1, "gary").await.unwrap_err();
    widens(error, "budget.maxCostUsd", "kid");
    assert_eq!(f.registry.get("base").await.unwrap().version, 1);
}

// Validation

#[tokio::test]
async fn an_unknown_field_is_refused() {
    for body in [
        r#"{"id":"a","name":"A","foo":1}"#,
        r#"{"id":"a","name":"A","apiKey":"secret"}"#,
    ] {
        let error = parse_definition(body).unwrap_err();
        let field = if body.contains("foo") {
            "foo"
        } else {
            "apiKey"
        };
        assert!(
            matches!(error, Error::Invalid(ref text) if text.contains(field)),
            "{error:?}"
        );
    }
    assert_eq!(
        parse_definition(r#"{"id":"a","name":"A"}"#).unwrap(),
        agent("a").tap_name("A")
    );
}

trait TapName {
    fn tap_name(self, name: &str) -> Self;
}
impl TapName for AgentDefinition {
    fn tap_name(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }
}

#[tokio::test]
async fn a_missing_parent_is_refused() {
    let f = fixture().await;
    let error = f
        .registry
        .create(
            Scope::Project,
            def(json!({ "id": "kid", "name": "Kid", "parent": "ghost" })),
            "gary",
        )
        .await
        .unwrap_err();
    assert_eq!(
        error,
        Error::MissingReference {
            kind: "parent".into(),
            id: "ghost".into()
        }
    );
}

#[tokio::test]
async fn a_parent_cycle_is_refused() {
    let f = fixture().await;
    f.registry
        .create(Scope::Project, agent("b"), "gary")
        .await
        .unwrap();
    f.registry
        .create(
            Scope::Project,
            def(json!({ "id": "a", "name": "a", "parent": "b" })),
            "gary",
        )
        .await
        .unwrap();
    let error = f
        .registry
        .save(
            "b",
            def(json!({ "id": "b", "name": "b", "parent": "a" })),
            1,
            "gary",
        )
        .await
        .unwrap_err();
    assert_eq!(
        error,
        Error::Cycle(vec!["b".into(), "a".into(), "b".into()])
    );
    let error = f
        .registry
        .save(
            "b",
            def(json!({ "id": "b", "name": "b", "parent": "b" })),
            1,
            "gary",
        )
        .await
        .unwrap_err();
    assert_eq!(error, Error::Cycle(vec!["b".into(), "b".into()]));
}

#[tokio::test]
async fn a_parent_chain_longer_than_8_is_refused() {
    let f = fixture().await;
    f.registry
        .create(Scope::Project, agent("a1"), "gary")
        .await
        .unwrap();
    for n in 2..=8 {
        f.registry
            .create(
                Scope::Project,
                def(json!({ "id": format!("a{n}"), "name": "n", "parent": format!("a{}", n - 1) })),
                "gary",
            )
            .await
            .unwrap();
    }
    assert_eq!(
        f.registry
            .resolve("a8", None)
            .await
            .unwrap()
            .merged
            .layers
            .len(),
        8
    );
    let error = f
        .registry
        .create(
            Scope::Project,
            def(json!({ "id": "a9", "name": "n", "parent": "a8" })),
            "gary",
        )
        .await
        .unwrap_err();
    assert_eq!(error, Error::ChainTooLong("a9".into()));
}

#[tokio::test]
async fn a_missing_skill_rule_spec_or_plan_is_refused() {
    let f = fixture().await;
    for (field, kind) in [
        ("skills", "skill"),
        ("rules", "rule"),
        ("specs", "spec"),
        ("plans", "plan"),
    ] {
        let error = f
            .registry
            .create(
                Scope::Project,
                def(json!({ "id": "kid", "name": "Kid", field: ["ghost"] })),
                "gary",
            )
            .await
            .unwrap_err();
        assert_eq!(
            error,
            Error::MissingReference {
                kind: kind.into(),
                id: "ghost".into()
            }
        );
    }
    f.registry
        .create(
            Scope::Project,
            def(
                json!({ "id": "kid", "name": "Kid", "skills": ["x"], "rules": ["r1"],
                        "specs": ["s1"], "plans": ["p1"] }),
            ),
            "gary",
        )
        .await
        .unwrap();
    // Global scope looks in the machine's policy tables, not the project's.
    for (field, kind, good, bad) in [
        ("skills", "skill", "gx", "x"),
        ("rules", "rule", "gr", "r1"),
    ] {
        let error = f
            .registry
            .create(
                Scope::Global,
                def(json!({ "id": format!("g-{field}"), "name": "G", field: [bad] })),
                "gary",
            )
            .await
            .unwrap_err();
        assert_eq!(
            error,
            Error::MissingReference {
                kind: kind.into(),
                id: bad.into()
            }
        );
        f.registry
            .create(
                Scope::Global,
                def(json!({ "id": format!("g-{field}"), "name": "G", field: [good] })),
                "gary",
            )
            .await
            .unwrap();
    }
    // A store with no policy tables has no skills.
    let bare = Registry::new(
        f.global.clone(),
        Some(open(&f.dir.path().join("bare.db")).await),
    );
    assert_eq!(
        bare.create(
            Scope::Project,
            def(json!({ "id": "bare", "name": "Bare", "skills": ["x"] })),
            "gary"
        )
        .await
        .unwrap_err(),
        Error::MissingReference {
            kind: "skill".into(),
            id: "x".into()
        }
    );
}

#[tokio::test]
async fn a_template_cannot_be_enabled() {
    let f = fixture().await;
    f.registry
        .create(
            Scope::Project,
            def(json!({ "id": "base", "name": "Base", "kind": "template" })),
            "gary",
        )
        .await
        .unwrap();
    assert!(matches!(
        f.registry.set_enabled("base", true).await,
        Err(Error::Invalid(ref text)) if text.contains("template")
    ));
    assert!(!f.registry.get("base").await.unwrap().enabled);
}

#[tokio::test]
async fn an_invalid_id_is_refused() {
    let f = fixture().await;
    let long = "a".repeat(65);
    for id in ["Reviewer", "-x", "", long.as_str(), "a b", "a_b"] {
        let error = f
            .registry
            .create(Scope::Project, agent(id), "gary")
            .await
            .unwrap_err();
        assert!(
            matches!(error, Error::Invalid(ref text) if text.contains("id")),
            "{id}: {error:?}"
        );
    }
    let longest = "a".repeat(64);
    for id in ["a", "0", "a-b-9", longest.as_str()] {
        f.registry
            .create(Scope::Project, agent(id), "gary")
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn a_vendor_override_cannot_set_other_fields() {
    let error =
        parse_definition(r#"{"id":"a","name":"A","vendorOverrides":{"claude":{"skills":["x"]}}}"#)
            .unwrap_err();
    assert!(matches!(error, Error::Invalid(ref text) if text.contains("skills")));
}

// Lifecycle

#[tokio::test]
async fn enable_and_disable_change_no_revision() {
    let f = fixture().await;
    f.registry
        .create(Scope::Project, agent("reviewer"), "gary")
        .await
        .unwrap();
    f.registry.set_enabled("reviewer", true).await.unwrap();
    let read = f.registry.get("reviewer").await.unwrap();
    assert!(read.enabled);
    assert_eq!(read.version, 1);
    f.registry.set_enabled("reviewer", false).await.unwrap();
    assert!(!f.registry.get("reviewer").await.unwrap().enabled);
    assert_eq!(revisions(&f.project, "reviewer").await, 1);
    assert_eq!(
        f.registry.set_enabled("nobody", true).await.unwrap_err(),
        Error::not_found("agent", "nobody")
    );
}

#[tokio::test]
async fn an_archived_agent_is_disabled_hidden_from_the_default_list_and_still_readable() {
    let f = fixture().await;
    f.registry
        .create(Scope::Project, agent("reviewer"), "gary")
        .await
        .unwrap();
    f.registry
        .create(Scope::Project, agent("writer"), "gary")
        .await
        .unwrap();
    f.registry.set_enabled("reviewer", true).await.unwrap();
    f.registry.archive("reviewer").await.unwrap();
    let read = f.registry.get("reviewer").await.unwrap();
    assert!(read.archived);
    assert!(!read.enabled);
    let ids = |records: Vec<ax_orchestrator::AgentRecord>| {
        records
            .into_iter()
            .map(|r| r.definition.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(f.registry.list(false).await.unwrap()), vec!["writer"]);
    assert_eq!(
        ids(f.registry.list(true).await.unwrap()),
        vec!["reviewer", "writer"]
    );
    assert_eq!(
        f.registry.archive("nobody").await.unwrap_err(),
        Error::not_found("agent", "nobody")
    );
}

#[tokio::test]
async fn an_archived_agent_cannot_be_enabled_or_saved_until_unarchived() {
    let f = fixture().await;
    f.registry
        .create(Scope::Project, agent("reviewer"), "gary")
        .await
        .unwrap();
    f.registry.archive("reviewer").await.unwrap();
    let archived = Error::Archived("reviewer".into());
    assert_eq!(
        f.registry.set_enabled("reviewer", true).await.unwrap_err(),
        archived
    );
    let mut next = agent("reviewer");
    next.description = "edit".into();
    assert_eq!(
        f.registry
            .save("reviewer", next.clone(), 1, "gary")
            .await
            .unwrap_err(),
        archived
    );
    f.registry.unarchive("reviewer").await.unwrap();
    let read = f.registry.get("reviewer").await.unwrap();
    assert!(!read.archived);
    assert!(!read.enabled, "unarchiving does not enable");
    f.registry.save("reviewer", next, 1, "gary").await.unwrap();
    f.registry.set_enabled("reviewer", true).await.unwrap();
    assert_eq!(
        f.registry.unarchive("nobody").await.unwrap_err(),
        Error::not_found("agent", "nobody")
    );
}

#[tokio::test]
async fn clone_creates_a_new_id_at_version_1_with_the_source_recorded() {
    let f = fixture().await;
    f.registry
        .create(Scope::Project, agent("reviewer"), "gary")
        .await
        .unwrap();
    for version in 1..=2 {
        let mut next = agent("reviewer");
        next.description = format!("edit {version}");
        f.registry
            .save("reviewer", next, version, "gary")
            .await
            .unwrap();
    }
    f.registry.set_enabled("reviewer", true).await.unwrap();
    let copy = f
        .registry
        .clone_agent("reviewer", "reviewer-2", Scope::Project, "anna")
        .await
        .unwrap();
    assert_eq!(copy.version, 1);
    assert_eq!(copy.source, "clone");
    assert_eq!(copy.actor, "anna");
    assert_eq!(copy.cloned_from.as_deref(), Some("reviewer@3"));
    assert!(!copy.enabled);
    assert_eq!(copy.definition.id, "reviewer-2");
    assert_eq!(copy.definition.description, "edit 2");
    assert_eq!(f.registry.get("reviewer-2").await.unwrap(), copy);
    let source = f.registry.get("reviewer").await.unwrap();
    assert_eq!(source.version, 3);
    assert!(source.enabled);
    assert_eq!(source.cloned_from, None);
    assert_eq!(
        f.registry
            .clone_agent("nobody", "x", Scope::Project, "anna")
            .await
            .unwrap_err(),
        Error::not_found("agent", "nobody")
    );
}

#[tokio::test]
async fn delete_needs_an_archived_agent() {
    let f = fixture().await;
    f.registry
        .create(Scope::Project, agent("reviewer"), "gary")
        .await
        .unwrap();
    assert_eq!(
        f.registry.delete("reviewer").await.unwrap_err(),
        Error::NotArchived("reviewer".into())
    );
    assert_eq!(f.registry.get("reviewer").await.unwrap().version, 1);
    assert_eq!(
        f.registry.delete("nobody").await.unwrap_err(),
        Error::not_found("agent", "nobody")
    );
}

#[tokio::test]
async fn delete_removes_the_agent_and_its_revisions_and_leaves_a_tombstone() {
    let f = fixture().await;
    f.registry
        .create(
            Scope::Project,
            def(json!({ "id": "reviewer", "name": "R", "skills": ["x"] })),
            "gary",
        )
        .await
        .unwrap();
    f.registry
        .create(Scope::Project, agent("writer"), "gary")
        .await
        .unwrap();
    f.registry.archive("reviewer").await.unwrap();
    f.registry.delete("reviewer").await.unwrap();
    assert_eq!(
        f.registry.get("reviewer").await.unwrap_err(),
        Error::not_found("agent", "reviewer")
    );
    assert_eq!(revisions(&f.project, "reviewer").await, 0);
    assert_eq!(revisions(&f.project, "writer").await, 1);
    assert!(f
        .registry
        .dependents(RefKind::Skill, "x")
        .await
        .unwrap()
        .is_empty());
    let (kind, deleted_at): (String, i64) =
        sqlx::query_as("SELECT kind, deleted_at FROM orch_tombstones WHERE id = 'reviewer'")
            .fetch_one(&f.project)
            .await
            .unwrap();
    assert_eq!(kind, "agent");
    assert!(deleted_at > 1_700_000_000_000);
    // The id is free again, and deleting it a second time leaves one tombstone.
    f.registry
        .create(Scope::Project, agent("reviewer"), "gary")
        .await
        .unwrap();
    f.registry.archive("reviewer").await.unwrap();
    f.registry.delete("reviewer").await.unwrap();
    let tombstones: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM orch_tombstones")
        .fetch_one(&f.project)
        .await
        .unwrap();
    assert_eq!(tombstones, 1);
}

#[tokio::test]
async fn delete_is_refused_while_another_agent_names_it_as_parent() {
    let f = fixture().await;
    f.registry
        .create(Scope::Global, agent("base"), "gary")
        .await
        .unwrap();
    f.registry
        .create(
            Scope::Project,
            def(json!({ "id": "kid", "name": "Kid", "parent": "base" })),
            "gary",
        )
        .await
        .unwrap();
    f.registry.archive("base").await.unwrap();
    assert_eq!(
        f.registry.delete("base").await.unwrap_err(),
        Error::Referenced {
            id: "base".into(),
            dependents: vec!["kid".into()]
        }
    );
    assert!(f.registry.get("base").await.unwrap().archived);
}

// Dependencies

#[tokio::test]
async fn dependents_lists_every_agent_that_references_a_skill_rule_spec_plan_or_parent() {
    let f = fixture().await;
    f.registry
        .create(
            Scope::Global,
            def(json!({ "id": "base", "name": "Base", "skills": ["gx"] })),
            "gary",
        )
        .await
        .unwrap();
    f.registry
        .create(
            Scope::Project,
            def(
                json!({ "id": "kid", "name": "Kid", "parent": "base", "skills": ["x"],
                        "rules": ["r1"], "specs": ["s1"], "plans": ["p1"] }),
            ),
            "gary",
        )
        .await
        .unwrap();
    f.registry
        .create(
            Scope::Project,
            def(json!({ "id": "other", "name": "Other", "skills": ["x", "y"] })),
            "gary",
        )
        .await
        .unwrap();
    let agents = |found: Vec<ax_orchestrator::Dependent>| {
        found
            .into_iter()
            .map(|d| (d.scope, d.agent))
            .collect::<Vec<_>>()
    };
    let project = |id: &str| (Scope::Project, id.to_string());
    assert_eq!(
        agents(f.registry.dependents(RefKind::Skill, "x").await.unwrap()),
        vec![project("kid"), project("other")]
    );
    assert_eq!(
        agents(f.registry.dependents(RefKind::Skill, "gx").await.unwrap()),
        vec![(Scope::Global, "base".to_string())]
    );
    for (kind, id) in [
        (RefKind::Rule, "r1"),
        (RefKind::Spec, "s1"),
        (RefKind::Plan, "p1"),
        (RefKind::Parent, "base"),
    ] {
        assert_eq!(
            agents(f.registry.dependents(kind, id).await.unwrap()),
            vec![project("kid")],
            "{kind:?}"
        );
    }
    assert!(f
        .registry
        .dependents(RefKind::Rule, "x")
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn references_follow_the_current_revision() {
    let f = fixture().await;
    f.registry
        .create(
            Scope::Project,
            def(json!({ "id": "kid", "name": "Kid", "skills": ["x", "y"] })),
            "gary",
        )
        .await
        .unwrap();
    f.registry
        .save(
            "kid",
            def(json!({ "id": "kid", "name": "Kid", "skills": ["y"] })),
            1,
            "gary",
        )
        .await
        .unwrap();
    assert!(f
        .registry
        .dependents(RefKind::Skill, "x")
        .await
        .unwrap()
        .is_empty());
    assert_eq!(
        f.registry
            .dependents(RefKind::Skill, "y")
            .await
            .unwrap()
            .len(),
        1
    );
}

// Setting

#[test]
fn orchestration_is_off_when_nothing_is_set() {
    assert_eq!(orchestration_enabled_from(None, None), (false, vec![]));
    assert_eq!(
        orchestration_enabled_from(Some("{}"), Some(r#"{"orchestration":{}}"#)),
        (false, vec![])
    );
    let dir = tempfile::tempdir().unwrap();
    assert!(!orchestration_enabled(None, None));
    assert!(!orchestration_enabled(
        Some(&dir.path().join("missing.json")),
        Some(dir.path())
    ));
}

#[test]
fn orchestration_is_on_only_when_the_machine_says_so_and_the_project_does_not_say_no() {
    let on = r#"{"orchestration":{"enabled":true}}"#;
    let off = r#"{"orchestration":{"enabled":false}}"#;
    assert_eq!(orchestration_enabled_from(Some(on), None), (true, vec![]));
    assert_eq!(
        orchestration_enabled_from(Some(on), Some("{}")),
        (true, vec![])
    );
    assert_eq!(
        orchestration_enabled_from(Some(on), Some(on)),
        (true, vec![])
    );
    assert_eq!(
        orchestration_enabled_from(Some(on), Some(off)),
        (false, vec![])
    );
    assert_eq!(orchestration_enabled_from(None, Some(on)), (false, vec![]));
    assert_eq!(
        orchestration_enabled_from(Some(off), Some(on)),
        (false, vec![])
    );
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.json");
    std::fs::write(&config, on).unwrap();
    assert!(orchestration_enabled(Some(&config), None));
    assert!(orchestration_enabled(Some(&config), Some(dir.path())));
    std::fs::write(dir.path().join("ax.json"), off).unwrap();
    assert!(!orchestration_enabled(Some(&config), Some(dir.path())));
    assert!(!orchestration_enabled(None, Some(dir.path())));
}

#[test]
fn a_wrongly_typed_value_is_off_and_named() {
    let (enabled, notes) =
        orchestration_enabled_from(Some(r#"{"orchestration":{"enabled":"yes"}}"#), None);
    assert!(!enabled);
    assert_eq!(notes.len(), 1);
    assert!(notes[0].contains("orchestration.enabled") && notes[0].contains("global config"));
    let on = r#"{"orchestration":{"enabled":true}}"#;
    let (enabled, notes) =
        orchestration_enabled_from(Some(on), Some(r#"{"orchestration":{"enabled":0}}"#));
    assert!(!enabled, "a project value that cannot be read turns it off");
    assert!(notes[0].contains("ax.json"));
    let (enabled, notes) = orchestration_enabled_from(Some("not json"), None);
    assert!(!enabled);
    assert!(notes[0].contains("global config"));
    let (enabled, notes) = orchestration_enabled_from(Some(on), Some("[1"));
    assert!(!enabled);
    assert!(notes[0].contains("ax.json"));
    let (enabled, notes) = orchestration_enabled_from(Some(r#"{"orchestration":7}"#), None);
    assert!(!enabled);
    assert_eq!(notes.len(), 1);
}

// Schema

#[tokio::test]
async fn ensure_schema_is_idempotent_and_writes_nothing_when_complete() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ax.db");
    let pool = open(&path).await;
    ax_orchestrator::ensure_schema(&pool).await.unwrap();
    ax_orchestrator::ensure_schema(&pool).await.unwrap();
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name LIKE 'orch_%' ORDER BY name",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    // 18 tables, plus the service lease (SPEC-03), the schema steps (SPEC-04
    // R14), the event outcomes (SPEC-09 C7), the debounce of event triggers
    // and the writes of runs (SPEC-09 C3, C5), and the bursts that fired
    // (review 09 round 9), and the budget ledger (SPEC-11 U1).
    assert_eq!(tables.len(), 27);
    assert!(tables.contains(&"orch_budget_ledger".to_string()));
    assert!(tables.contains(&"orch_event_bursts".to_string()));
    assert!(tables.contains(&"orch_event_pending".to_string()));
    assert!(tables.contains(&"orch_write_marks".to_string()));
    assert!(tables.contains(&"orch_event_outcomes".to_string()));
    assert!(tables.contains(&"orch_schema_version".to_string()));
    assert!(
        tables.contains(&"orch_agents".to_string()) && tables.contains(&"orch_runs".to_string())
    );

    pool.close().await;
    let read_only = SqlitePoolOptions::new()
        .connect_with(SqliteConnectOptions::new().filename(&path).read_only(true))
        .await
        .unwrap();
    ax_orchestrator::ensure_schema(&read_only).await.unwrap();
    // An incomplete schema cannot be completed through a read-only pool.
    let bare = dir.path().join("bare.db");
    open(&bare).await.close().await;
    let read_only = SqlitePoolOptions::new()
        .connect_with(SqliteConnectOptions::new().filename(&bare).read_only(true))
        .await
        .unwrap();
    assert!(matches!(
        ax_orchestrator::ensure_schema(&read_only).await,
        Err(Error::Storage(_))
    ));
}

#[tokio::test]
async fn an_existing_database_keeps_its_tables_and_rows() {
    let dir = tempfile::tempdir().unwrap();
    let database = ax_db::Database::open(&dir.path().join("ax.db"))
        .await
        .unwrap();
    let pool = database.pool();
    sqlx::query(
        "INSERT INTO project_metadata (key, value, updated_at) VALUES ('sample', 'row', 1)",
    )
    .execute(pool)
    .await
    .unwrap();
    async fn snapshot(pool: &SqlitePool) -> Vec<(String, i64)> {
        let tables: Vec<String> = sqlx::query_scalar(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'orch_%'
             AND name NOT LIKE 'sqlite_%' AND sql NOT LIKE 'CREATE VIRTUAL%' ORDER BY name",
        )
        .fetch_all(pool)
        .await
        .unwrap();
        let mut counts = Vec::new();
        for table in tables {
            let count: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT COUNT(*) FROM \"{table}\""
            )))
            .fetch_one(pool)
            .await
            .unwrap();
            counts.push((table, count));
        }
        counts
    }
    let before = snapshot(pool).await;
    let version: i64 = sqlx::query_scalar("PRAGMA user_version")
        .fetch_one(pool)
        .await
        .unwrap();
    assert!(before.len() > 20, "the migrated database has its tables");
    assert!(before.contains(&("project_metadata".to_string(), 1)));
    let registry = Registry::new(pool.clone(), Some(pool.clone()));
    registry
        .create(Scope::Project, agent("reviewer"), "gary")
        .await
        .unwrap();
    assert_eq!(snapshot(pool).await, before);
    let after: i64 = sqlx::query_scalar("PRAGMA user_version")
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(after, version);
    let check: String = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(check, "ok");
}

// Failure model

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sixteen_concurrent_saves_give_one_winner_per_version() {
    let f = fixture().await;
    f.registry
        .create(Scope::Project, agent("reviewer"), "gary")
        .await
        .unwrap();
    for round in 1..=5_i64 {
        let mut tasks = Vec::new();
        for writer in 0..16 {
            let registry = f.registry.clone();
            tasks.push(tokio::spawn(async move {
                let mut next = agent("reviewer");
                next.description = format!("round {round} writer {writer}");
                registry.save("reviewer", next, round, "gary").await
            }));
        }
        let mut won = 0;
        for task in tasks {
            match task.await.unwrap() {
                Ok(record) => {
                    assert_eq!(record.version, round + 1);
                    won += 1;
                }
                Err(Error::Conflict { current, based_on }) => {
                    assert_eq!((current, based_on), (round + 1, round));
                }
                Err(other) => panic!("unexpected {other:?}"),
            }
        }
        assert_eq!(won, 1, "round {round}");
    }
    let history = f.registry.history("reviewer").await.unwrap();
    assert_eq!(
        history.iter().map(|r| r.version).collect::<Vec<_>>(),
        vec![1, 2, 3, 4, 5, 6]
    );
}

#[tokio::test]
async fn a_failure_after_the_revision_leaves_no_revision() {
    let f = fixture().await;
    f.registry
        .create(Scope::Project, agent("reviewer"), "gary")
        .await
        .unwrap();
    sqlx::query(
        "CREATE TRIGGER fail_refs BEFORE INSERT ON orch_references
         BEGIN SELECT RAISE(ABORT, 'boom'); END",
    )
    .execute(&f.project)
    .await
    .unwrap();
    let next = def(json!({ "id": "reviewer", "name": "reviewer", "skills": ["x"] }));
    let error = f
        .registry
        .save("reviewer", next.clone(), 1, "gary")
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Storage(ref text) if text.contains("boom")));
    assert_eq!(revisions(&f.project, "reviewer").await, 1);
    assert_eq!(f.registry.get("reviewer").await.unwrap().version, 1);
    let error = f
        .registry
        .create(
            Scope::Project,
            def(json!({ "id": "writer", "name": "writer", "skills": ["x"] })),
            "gary",
        )
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Storage(_)));
    assert_eq!(
        f.registry.get("writer").await.unwrap_err(),
        Error::not_found("agent", "writer")
    );
    sqlx::query("DROP TRIGGER fail_refs")
        .execute(&f.project)
        .await
        .unwrap();
    assert_eq!(
        f.registry
            .save("reviewer", next, 1, "gary")
            .await
            .unwrap()
            .version,
        2
    );
}

// Views across projects

#[tokio::test]
async fn a_parent_change_that_makes_a_descendant_chain_too_long_is_refused() {
    let f = fixture().await;
    f.registry
        .create(Scope::Project, agent("a1"), "gary")
        .await
        .unwrap();
    for n in 2..=8 {
        f.registry
            .create(
                Scope::Project,
                def(json!({ "id": format!("a{n}"), "name": "n", "parent": format!("a{}", n - 1) })),
                "gary",
            )
            .await
            .unwrap();
    }
    f.registry
        .create(Scope::Project, agent("root"), "gary")
        .await
        .unwrap();
    let error = f
        .registry
        .save(
            "a1",
            def(json!({ "id": "a1", "name": "a1", "parent": "root" })),
            1,
            "gary",
        )
        .await
        .unwrap_err();
    assert!(matches!(error, Error::ChainTooLong(_)), "{error:?}");
    assert_eq!(f.registry.get("a1").await.unwrap().version, 1);
}

#[tokio::test]
async fn an_agent_whose_parent_was_deleted_elsewhere_does_not_block_other_saves() {
    let f = fixture().await;
    f.registry
        .create(Scope::Global, agent("base"), "gary")
        .await
        .unwrap();
    f.registry
        .create(
            Scope::Project,
            def(json!({ "id": "kid", "name": "Kid", "parent": "base" })),
            "gary",
        )
        .await
        .unwrap();
    // Another project cannot see `kid`, so it may delete the global parent.
    let elsewhere = Registry::new(
        f.global.clone(),
        Some(open(&f.dir.path().join("other.db")).await),
    );
    elsewhere.archive("base").await.unwrap();
    elsewhere.delete("base").await.unwrap();
    assert_eq!(
        f.registry.resolve("kid", None).await.unwrap_err(),
        Error::MissingReference {
            kind: "parent".into(),
            id: "base".into()
        }
    );
    f.registry
        .create(Scope::Project, agent("writer"), "gary")
        .await
        .unwrap();
}

#[tokio::test]
async fn a_project_agent_hides_a_global_agent_created_later_with_the_same_id() {
    let f = fixture().await;
    f.registry
        .create(
            Scope::Project,
            def(json!({ "id": "helper", "name": "Local" })),
            "gary",
        )
        .await
        .unwrap();
    let elsewhere = Registry::new(
        f.global.clone(),
        Some(open(&f.dir.path().join("other.db")).await),
    );
    elsewhere
        .create(
            Scope::Global,
            def(json!({ "id": "helper", "name": "Shared" })),
            "gary",
        )
        .await
        .unwrap();
    let seen = f.registry.get("helper").await.unwrap();
    assert_eq!(seen.scope, Scope::Project);
    assert_eq!(seen.definition.name, "Local");
    assert_eq!(
        elsewhere.get("helper").await.unwrap().definition.name,
        "Shared"
    );
    assert_eq!(f.registry.list(true).await.unwrap().len(), 1);
}

#[tokio::test]
async fn deleting_a_global_agent_removes_this_projects_override_of_it() {
    let f = fixture().await;
    f.registry
        .create(Scope::Global, agent("helper"), "gary")
        .await
        .unwrap();
    let patch: Patch = serde_json::from_value(json!({ "model": "c" })).unwrap();
    f.registry
        .set_project_override("helper", patch, "gary")
        .await
        .unwrap();
    f.registry.archive("helper").await.unwrap();
    f.registry.delete("helper").await.unwrap();
    f.registry
        .create(Scope::Global, agent("helper"), "gary")
        .await
        .unwrap();
    let resolved = f.registry.resolve("helper", None).await.unwrap();
    assert_eq!(resolved.merged.model, None);
    assert_eq!(resolved.merged.layers.len(), 1);
    // A project override is checked like any layer.
    let patch: Patch = serde_json::from_value(json!({ "budget": { "maxTurns": 0 } })).unwrap();
    assert!(matches!(
        f.registry
            .set_project_override("helper", patch, "gary")
            .await,
        Err(Error::Invalid(_))
    ));
}

/// D3 measurement, not a pass/fail gate. Run with
/// `cargo test -p ax-orchestrator --release --test registry -- --ignored --nocapture contention`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "measurement for the evidence report"]
async fn contention_with_a_busy_writer() {
    let f = fixture().await;
    run(&f.project, "CREATE TABLE busy (n INTEGER, text TEXT)").await;
    f.registry
        .create(Scope::Project, agent("reviewer"), "gary")
        .await
        .unwrap();
    // The pause between two writer batches, in milliseconds. 0 is a writer that never lets go.
    let pause = std::time::Duration::from_millis(
        std::env::var("CONTENTION_PAUSE_MS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(0),
    );
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let writer = {
        let (pool, stop) = (f.project.clone(), stop.clone());
        tokio::spawn(async move {
            let mut batches = 0_u64;
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                let mut tx = pool.begin().await.unwrap();
                for n in 0..5000_i64 {
                    sqlx::query("INSERT INTO busy VALUES (?1, 'a row of indexer-sized text')")
                        .bind(n)
                        .execute(&mut *tx)
                        .await
                        .unwrap();
                }
                tx.commit().await.unwrap();
                batches += 1;
                tokio::time::sleep(pause).await;
            }
            batches
        })
    };
    let mut timings = Vec::new();
    let mut failures = Vec::new();
    for version in 1..=1000_i64 {
        let mut next = agent("reviewer");
        next.description = format!("edit {version}");
        let started = std::time::Instant::now();
        match f.registry.save("reviewer", next, version, "gary").await {
            Ok(_) => timings.push(started.elapsed()),
            Err(error) => {
                failures.push(error.to_string());
                break;
            }
        }
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let batches = writer.await.unwrap();
    timings.sort();
    let at = |percent: usize| {
        timings
            .get((timings.len() * percent / 100).min(timings.len().saturating_sub(1)))
            .copied()
    };
    println!(
        "contention: pause={pause:?} saves={} failures={failures:?} p50={:?} p99={:?} max={:?} writer_batches={batches}",
        timings.len(),
        at(50),
        at(99),
        at(100)
    );
}

// Storage faults

#[tokio::test]
async fn a_stored_row_that_cannot_be_read_stops_the_registry() {
    let f = fixture().await;
    f.registry
        .create(Scope::Global, agent("helper"), "gary")
        .await
        .unwrap();
    ax_orchestrator::ensure_schema(&f.project).await.unwrap();
    sqlx::query(
        "INSERT INTO orch_agent_overrides VALUES ('helper', 1, '{\"skils\":[]}', 'h', 'x', 1)",
    )
    .execute(&f.project)
    .await
    .unwrap();
    let error = f.registry.get("helper").await.unwrap_err();
    assert!(
        matches!(error, Error::Invalid(ref text) if text.contains("skils")),
        "{error:?}"
    );
}

#[tokio::test]
async fn an_agent_row_without_a_revision_still_blocks_its_id() {
    let f = fixture().await;
    // Reading creates no table (SPEC-04): create them as a write would.
    ax_orchestrator::ensure_schema(&f.project).await.unwrap();
    sqlx::query(
        "INSERT INTO orch_agents (id, kind, current_version, created_at, updated_at)
         VALUES ('orphan', 'agent', 1, 1, 1)",
    )
    .execute(&f.project)
    .await
    .unwrap();
    assert_eq!(
        f.registry
            .create(Scope::Project, agent("orphan"), "gary")
            .await
            .unwrap_err(),
        Error::AlreadyExists {
            id: "orphan".into(),
            scope: Scope::Project
        }
    );
    assert_eq!(revisions(&f.project, "orphan").await, 0);
}

#[tokio::test]
async fn a_storage_fault_on_the_agent_row_is_reported_as_storage() {
    let f = fixture().await;
    f.registry
        .create(Scope::Project, agent("reviewer"), "gary")
        .await
        .unwrap();
    run(
        &f.project,
        "CREATE TRIGGER fail_agents BEFORE INSERT ON orch_agents
         BEGIN SELECT RAISE(ABORT, 'boom'); END",
    )
    .await;
    let error = f
        .registry
        .create(Scope::Project, agent("writer"), "gary")
        .await
        .unwrap_err();
    assert!(
        matches!(error, Error::Storage(ref text) if text.contains("boom")),
        "{error:?}"
    );
    // The agent disappears between the read and the write of a save.
    run(
        &f.project,
        "CREATE TRIGGER vanish BEFORE UPDATE ON orch_agents
         BEGIN DELETE FROM orch_agents WHERE id = OLD.id; END",
    )
    .await;
    let mut next = agent("reviewer");
    next.description = "edit".into();
    assert_eq!(
        f.registry
            .save("reviewer", next, 1, "gary")
            .await
            .unwrap_err(),
        Error::not_found("agent", "reviewer")
    );
    assert_eq!(revisions(&f.project, "reviewer").await, 1);
}

// Stored columns and shapes

#[tokio::test]
async fn the_agent_row_follows_the_kind_and_parent_of_the_current_revision() {
    let f = fixture().await;
    f.registry
        .create(
            Scope::Project,
            def(json!({ "id": "base", "name": "Base", "kind": "template" })),
            "gary",
        )
        .await
        .unwrap();
    f.registry
        .create(Scope::Project, agent("kid"), "gary")
        .await
        .unwrap();
    let row = |id: &'static str| {
        let pool = f.project.clone();
        async move {
            sqlx::query_as::<_, (String, Option<String>, String)>(
                "SELECT kind, parent, review_state FROM orch_agents WHERE id = ?1",
            )
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    assert_eq!(
        row("base").await,
        ("template".into(), None, "accepted".into())
    );
    assert_eq!(row("kid").await, ("agent".into(), None, "accepted".into()));
    f.registry
        .save(
            "kid",
            def(json!({ "id": "kid", "name": "kid", "parent": "base", "kind": "template" })),
            1,
            "gary",
        )
        .await
        .unwrap();
    assert_eq!(
        row("kid").await,
        ("template".into(), Some("base".into()), "accepted".into())
    );
}

#[tokio::test]
async fn metadata_is_stored_when_set_and_left_out_when_empty() {
    let f = fixture().await;
    assert_eq!(
        ax_orchestrator::canonical_json(&agent("a")).unwrap(),
        r#"{"id":"a","kind":"agent","name":"a"}"#
    );
    let tagged = def(json!({ "id": "a", "name": "a",
        "metadata": { "tags": ["site"], "owner": "gary", "extra": { "team": "web" } } }));
    assert_eq!(
        ax_orchestrator::canonical_json(&tagged).unwrap(),
        r#"{"id":"a","kind":"agent","metadata":{"extra":{"team":"web"},"owner":"gary","tags":["site"]},"name":"a"}"#
    );
    f.registry
        .create(Scope::Project, tagged.clone(), "gary")
        .await
        .unwrap();
    assert_eq!(f.registry.get("a").await.unwrap().definition, tagged);
    let resolved = f.registry.resolve("a", None).await.unwrap();
    assert_eq!(resolved.metadata.owner.as_deref(), Some("gary"));
    assert_eq!(resolved.description, "");
    assert_eq!(resolved.kind, ax_orchestrator::AgentKind::Agent);
}

#[tokio::test]
async fn a_vendor_override_narrows_tools_permissions_and_execution_limits() {
    let f = fixture().await;
    let base = json!({ "id": "helper", "name": "Helper",
        "permissions": { "filesystem": "write" },
        "tools": { "allow": ["read", "edit"] },
        "executionPolicy": { "timeoutSecs": 900 } });
    let mut narrowed = base.clone();
    narrowed["vendorOverrides"] = json!({ "claude": {
        "permissions": { "filesystem": "read" },
        "tools": { "allow": ["read"] },
        "executionPolicy": { "timeoutSecs": 60 } } });
    f.registry
        .create(Scope::Project, def(narrowed), "gary")
        .await
        .unwrap();
    let claude = f
        .registry
        .resolve("helper", Some("claude"))
        .await
        .unwrap()
        .merged;
    assert_eq!(claude.permissions.filesystem, Filesystem::Read);
    assert_eq!(claude.tools.allow, Some(["read".to_string()].into()));
    assert_eq!(claude.execution_policy.timeout_secs, Some(60));
    let plain = f.registry.resolve("helper", None).await.unwrap().merged;
    assert_eq!(plain.permissions.filesystem, Filesystem::Write);
    assert_eq!(plain.execution_policy.timeout_secs, Some(900));
    for (field, wider) in [
        (
            "permissions.network",
            json!({ "permissions": { "network": "any" } }),
        ),
        (
            "tools.allow",
            json!({ "tools": { "allow": ["read", "bash"] } }),
        ),
        (
            "executionPolicy.timeoutSecs",
            json!({ "executionPolicy": { "timeoutSecs": 1800 } }),
        ),
    ] {
        let mut body = base.clone();
        body["id"] = json!("wide");
        body["vendorOverrides"] = json!({ "codex": wider });
        let error = f
            .registry
            .create(Scope::Project, def(body), "gary")
            .await
            .unwrap_err();
        widens(error, field, "wide");
    }
}

#[tokio::test]
async fn a_partly_created_schema_is_completed() {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(&dir.path().join("ax.db")).await;
    run(
        &pool,
        "CREATE TABLE orch_agents (id TEXT PRIMARY KEY, kind TEXT NOT NULL, parent TEXT,
            current_version INTEGER NOT NULL, enabled INTEGER NOT NULL DEFAULT 0,
            archived_at INTEGER, cloned_from TEXT,
            review_state TEXT NOT NULL DEFAULT 'accepted',
            created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
         CREATE TABLE orch_tombstones (kind TEXT NOT NULL, id TEXT NOT NULL,
            deleted_at INTEGER NOT NULL, PRIMARY KEY (kind, id))",
    )
    .await;
    ax_orchestrator::ensure_schema(&pool).await.unwrap();
    let tables: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name LIKE 'orch_%'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(tables, 27);
}

#[tokio::test]
async fn an_agent_broken_from_another_project_is_refused_at_resolve_and_blocks_nothing_else() {
    let f = fixture().await;
    f.registry
        .create(
            Scope::Global,
            def(json!({ "id": "base", "name": "Base", "budget": { "maxCostUsd": 10 } })),
            "gary",
        )
        .await
        .unwrap();
    f.registry
        .create(
            Scope::Project,
            def(json!({ "id": "kid", "name": "Kid", "parent": "base",
                        "budget": { "maxCostUsd": 8 } })),
            "gary",
        )
        .await
        .unwrap();
    // Another project cannot see `kid`, so it may lower the shared parent's limit.
    let elsewhere = Registry::new(
        f.global.clone(),
        Some(open(&f.dir.path().join("other.db")).await),
    );
    elsewhere
        .save(
            "base",
            def(json!({ "id": "base", "name": "Base", "budget": { "maxCostUsd": 5 } })),
            1,
            "gary",
        )
        .await
        .unwrap();
    widens(
        f.registry.resolve("kid", None).await.unwrap_err(),
        "budget.maxCostUsd",
        "kid",
    );
    f.registry
        .create(Scope::Project, agent("writer"), "gary")
        .await
        .unwrap();
    let mut edit = agent("writer");
    edit.description = "edit".into();
    f.registry.save("writer", edit, 1, "gary").await.unwrap();
}

/// 10-R12 S2: an id the user typed with a space is still called an agent,
/// and a typed id that starts with another kind's name is not taken for that
/// kind. The kind comes from the caller, not from the id's text.
#[tokio::test]
async fn a_typed_id_with_a_space_is_still_named_an_agent() {
    let f = fixture().await;
    for (id, text) in [
        ("my agent", "agent my agent was not found"),
        ("workflow x", "agent workflow x was not found"),
    ] {
        assert_eq!(
            f.registry.get(id).await.unwrap_err().to_string(),
            text,
            "get {id}"
        );
        assert_eq!(
            f.registry
                .set_enabled(id, true)
                .await
                .unwrap_err()
                .to_string(),
            text,
            "set_enabled {id}"
        );
    }
}

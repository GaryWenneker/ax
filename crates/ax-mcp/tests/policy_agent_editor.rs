//! SPEC-08 U1, U10 (scenario 8): the structured agent editor saves through
//! `ax_policy_manage`, which reads the version and refuses a taken id
//! (`create`) and a stale save (`basedOn`); unknown keys stay in the file,
//! and an unknown key inside a known section is refused with its name.
#![cfg(feature = "orchestration")]

use ax_mcp::ToolHandler;
use serde_json::{json, Value};

fn isolate() {
    static HOME: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    let home = HOME.get_or_init(|| tempfile::tempdir().unwrap());
    std::env::set_var("AX_HOME_DIR", home.path());
    std::env::set_var("AX_USAGE_DB", home.path().join("usage.db"));
}

async fn project() -> (tempfile::TempDir, ax_core::Ax) {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    let ax = ax_core::Ax::init(dir.path()).await.unwrap();
    (dir, ax)
}

async fn manage(ax: &mut ax_core::Ax, args: Value) -> Result<Value, String> {
    ToolHandler::call_tool(ax, "ax_policy_manage", args)
        .await
        .map_err(|e| e.to_string())
}

fn save(frontmatter: Value) -> Value {
    json!({ "action": "save", "kind": "agent", "item": { "frontmatter": frontmatter, "body": "You review." } })
}

#[tokio::test]
async fn get_reads_the_version_and_create_and_based_on_are_checked() {
    let (_dir, mut ax) = project().await;
    let fm = json!({ "name": "reviewer", "description": "Reviews." });
    let mut first = save(fm.clone());
    first["create"] = json!(true);
    manage(&mut ax, first.clone()).await.unwrap();
    let got = manage(
        &mut ax,
        json!({ "action": "get", "kind": "agent", "id": "reviewer" }),
    )
    .await
    .unwrap();
    assert_eq!(got["version"], json!(1), "{got}");
    // A create on a taken id is `exists`.
    let taken = manage(&mut ax, first).await.unwrap_err();
    assert!(taken.contains("exists:"), "{taken}");
    // A save on the version read is stored; one on an older version is `conflict`.
    let mut next = save(json!({ "name": "reviewer", "description": "Reviews twice." }));
    next["basedOn"] = json!(1);
    let saved = manage(&mut ax, next.clone()).await.unwrap();
    assert_eq!(saved["version"], json!(2), "{saved}");
    let stale = manage(&mut ax, next).await.unwrap_err();
    assert!(
        stale.contains("conflict:") && stale.contains("version 2"),
        "{stale}"
    );
    // create and basedOn together are refused.
    let mut both = save(fm);
    both["create"] = json!(true);
    both["basedOn"] = json!(2);
    let both = manage(&mut ax, both).await.unwrap_err();
    assert!(
        both.contains("create") && both.contains("basedOn"),
        "{both}"
    );
}

#[tokio::test]
async fn unknown_keys_stay_and_an_unknown_key_in_a_section_is_named() {
    let (dir, mut ax) = project().await;
    manage(
        &mut ax,
        save(json!({ "name": "keeper", "description": "Keeps.", "team": "platform" })),
    )
    .await
    .unwrap();
    let got = manage(
        &mut ax,
        json!({ "action": "get", "kind": "agent", "id": "keeper" }),
    )
    .await
    .unwrap();
    assert_eq!(
        got["item"]["frontmatter"]["team"],
        json!("platform"),
        "{got}"
    );
    let refused = manage(
        &mut ax,
        save(json!({ "name": "keeper", "description": "Keeps.", "permissions": { "filesystem": "read", "colour": "red" } })),
    )
    .await
    .unwrap_err();
    assert!(refused.contains("permissions.colour"), "{refused}");
    // The refused save left the file readable and as it was.
    let file = std::fs::read_to_string(dir.path().join(".agents/agents/keeper.md")).unwrap();
    assert!(!file.contains("colour"), "{file}");
}

/// Review 08-3: `create` and `basedOn` are checks of an agent save; on a rule
/// or skill save they are refused, never ignored (a caller must not believe a
/// create or a version check was applied).
#[tokio::test]
async fn create_and_based_on_are_refused_where_they_are_not_checked() {
    let (_dir, mut ax) = project().await;
    for (key, value) in [("create", json!(true)), ("basedOn", json!(1))] {
        for (kind, frontmatter) in [
            (
                "rule",
                json!({ "id": "x-rule", "level": "INFO", "triggers": ["xword"], "scope": "project" }),
            ),
            ("skill", json!({ "name": "x-skill", "description": "x" })),
        ] {
            let mut args = json!({ "action": "save", "kind": kind,
                "item": { "frontmatter": frontmatter, "body": "# X\n\nx" } });
            args[key] = value.clone();
            let refused = manage(&mut ax, args).await.unwrap_err();
            assert!(refused.contains(key), "{kind} {key}: {refused}");
        }
        let refused = manage(
            &mut ax,
            json!({ "action": "get", "kind": "agent", "id": "x", key: value }),
        )
        .await
        .unwrap_err();
        assert!(refused.contains(key), "agent get {key}: {refused}");
    }
}

/// Review 08-4: `create` is refused with `exists` when the id is taken by a
/// project agent that is still in the orchestrator's own tables (not yet
/// migrated), as `agentSave {create}` refuses it.
#[tokio::test]
async fn create_is_refused_for_an_agent_not_yet_migrated() {
    let (_dir, mut ax) = project().await;
    let global = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
        .await
        .unwrap();
    let old = ax_orchestrator::Registry::new(global, Some(ax.db_pool().clone()))
        .with_module(std::sync::Arc::new(ax_orchestrator::ModuleStatus::on()));
    let legacy: ax_orchestrator::AgentDefinition =
        serde_json::from_value(json!({"id": "legacy", "name": "legacy"})).unwrap();
    old.create(ax_orchestrator::Scope::Project, legacy, "gary")
        .await
        .unwrap();
    let mut args = save(json!({ "name": "legacy", "description": "New." }));
    args["create"] = json!(true);
    let refused = manage(&mut ax, args).await.unwrap_err();
    assert!(refused.contains("exists:"), "{refused}");
}

/// Review 08-6: `create` on the id of a stored agent whose file cannot be
/// read is refused with `exists`, not with that file's problem: the id is
/// taken all the same.
#[tokio::test]
async fn create_on_the_id_of_an_unreadable_agent_is_exists() {
    let (dir, mut ax) = project().await;
    // Written past the checks, as a hand edit would be.
    let frontmatter = ax_policy::AgentFrontmatter::from_json(&json!({
        "name": "broken", "description": "x", "permissions": {"colour": "red"}
    }))
    .unwrap();
    ax_policy::save_agent(ax.db_pool(), dir.path(), frontmatter, "x")
        .await
        .unwrap();
    let mut args = save(json!({ "name": "broken", "description": "New." }));
    args["create"] = json!(true);
    let refused = manage(&mut ax, args).await.unwrap_err();
    assert!(refused.contains("exists:"), "{refused}");
}

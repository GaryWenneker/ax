//! `ax_learned_memory` dataset actions (AX-SPEC-INTELLIGENCE-001 P07, round
//! P07-R05), called in process: the tool stays out of the default
//! `tools/list`; `dataset_list`, `dataset_show`, `dataset_validate` and
//! `dataset_build` are refused with `prohibited` while learned memory is off
//! and work once the machine config enables it. The remote gates
//! (`dataset_build` is admin) are covered by the unit tests in `tools.rs`
//! and `remote_admin.rs`.
//!
//! One test function on purpose: the process home (`AX_HOME_DIR`) is shared
//! by every test of this binary, and this test switches learned memory on.
mod common;

use ax_mcp::tools::{error_code_for, ErrorCode, ToolHandler};
use serde_json::{json, Value};

/// Verified, eligible decision memories `(id, body)`.
const MEMORIES: [(&str, &str); 4] = [
    (
        "m-store",
        "The reflections store lives beside the knowledge store on this machine",
    ),
    (
        "m-manifest",
        "Dataset manifests list every item hash together with its lineage",
    ),
    (
        "m-lock",
        "The build lock keeps one dataset build per project at a time",
    ),
    (
        "m-templates",
        "Template answers are rendered from verified statements without a model",
    ),
];

/// Active, trusted, manual decision memories, written straight into the
/// project's `ax.db`, so they are verified and training-eligible.
async fn remember(pool: &sqlx::SqlitePool) {
    for (n, &(id, body)) in MEMORIES.iter().enumerate() {
        sqlx::query(
            "INSERT INTO memories
               (id, kind, title, body, tags, source, created_at, updated_at,
                status, enabled, trust_level, instruction_like, author)
             VALUES (?1, 'decision', '', ?2, '[]', 'manual', ?3, ?3,
                     'active', 1, 'trusted', 0, '')",
        )
        .bind(id)
        .bind(body)
        .bind(10 + n as i64)
        .execute(pool)
        .await
        .expect("insert memory");
    }
}

fn enable(home: &std::path::Path) {
    let path = home.join(".ax").join("config.json");
    std::fs::create_dir_all(path.parent().expect("parent")).expect("ax home");
    let config = json!({
        "memoryProviders": { "enabled": true, "providers": { "learned": true } }
    });
    std::fs::write(path, serde_json::to_vec(&config).expect("json")).expect("config");
}

async fn call(ax: &mut ax_core::Ax, args: Value) -> Value {
    ToolHandler::call_tool(ax, "ax_learned_memory", args.clone())
        .await
        .unwrap_or_else(|error| panic!("{args}: {error}"))
}

#[tokio::test]
async fn dataset_actions_are_unlisted_off_by_default_and_work_when_enabled() {
    let base = common::isolate_process();
    let home = base.join("home");

    // Unlisted in the default catalog, whatever the project has.
    for project_has_policy in [false, true] {
        let listed = ToolHandler::list_tools(project_has_policy).await;
        let names: Vec<&str> = listed["tools"]
            .as_array()
            .expect("tools")
            .iter()
            .filter_map(|tool| tool["name"].as_str())
            .collect();
        assert!(!names.contains(&"ax_learned_memory"), "{names:?}");
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let mut ax = ax_core::Ax::init(dir.path()).await.expect("init");
    remember(ax.db_pool()).await;

    // Off: every dataset action is refused and nothing is created.
    let version = "ds_0123456789abcdef0123456789abcdef";
    for args in [
        json!({"action": "dataset_list"}),
        json!({"action": "dataset_show", "version": version}),
        json!({"action": "dataset_show", "version": version, "items": 3}),
        json!({"action": "dataset_validate", "version": version}),
        json!({"action": "dataset_build"}),
        json!({"action": "dataset_build", "dryRun": true, "seed": 2}),
    ] {
        let error = ToolHandler::call_tool(&mut ax, "ax_learned_memory", args.clone())
            .await
            .expect_err("off");
        assert!(error.starts_with("prohibited: "), "{args}: {error}");
        assert_eq!(
            error_code_for("ax_learned_memory", &error),
            Some(ErrorCode::Prohibited),
            "{args}"
        );
    }
    let status = call(&mut ax, json!({"action": "status"})).await;
    assert_eq!(status["enabled"], json!(false), "{status}");
    assert!(!home.join(".ax").join("learned-memory").exists());

    // On.
    enable(&home);
    let consolidated = call(&mut ax, json!({"action": "consolidate"})).await;
    assert!(
        consolidated["report"]["created"].as_u64().unwrap_or(0) >= MEMORIES.len() as u64,
        "{consolidated}"
    );

    let dry = call(&mut ax, json!({"action": "dataset_build", "dryRun": true})).await;
    assert_eq!(dry["outcome"]["dry_run"], json!(true), "{dry}");
    assert_eq!(dry["outcome"]["written"], json!(false), "{dry}");
    let predicted = dry["outcome"]["dataset_version"]
        .as_str()
        .expect("a predicted version")
        .to_string();
    assert!(dry["text"]
        .as_str()
        .is_some_and(|text| text.starts_with("Dry run")));

    let built = call(&mut ax, json!({"action": "dataset_build"})).await;
    let outcome = &built["outcome"];
    assert_eq!(outcome["status"], json!("built"), "{built}");
    assert_eq!(outcome["may_transfer"], json!(false), "{built}");
    let version = outcome["dataset_version"]
        .as_str()
        .expect("a dataset version")
        .to_string();
    assert_eq!(version, predicted);
    let items = outcome["report"]["items"].as_u64().expect("items");
    assert!(items > 0, "{built}");

    let again = call(&mut ax, json!({"action": "dataset_build", "seed": 0})).await;
    assert_eq!(again["outcome"]["status"], json!("unchanged"), "{again}");

    let listed = call(&mut ax, json!({"action": "dataset_list"})).await;
    let datasets = listed["datasets"].as_array().expect("datasets");
    assert_eq!(datasets.len(), 1, "{listed}");
    assert_eq!(datasets[0]["dataset_version"], json!(version), "{listed}");
    assert_eq!(datasets[0]["state"], json!("built"), "{listed}");
    assert!(listed["text"].is_string(), "{listed}");

    let shown = call(
        &mut ax,
        json!({"action": "dataset_show", "version": version}),
    )
    .await;
    assert_eq!(shown["state"]["state"], json!("built"), "{shown}");
    assert_eq!(shown["manifest"]["item_count"], json!(items), "{shown}");
    assert_eq!(shown["manifest"]["may_transfer"], json!(false), "{shown}");
    assert_eq!(shown["items"], json!([]), "no text unless asked: {shown}");

    let with_items = call(
        &mut ax,
        json!({"action": "dataset_show", "version": version, "items": 2}),
    )
    .await;
    let shown_items = with_items["items"].as_array().expect("items");
    assert!(shown_items.len() <= 2, "{with_items}");

    let checked = call(
        &mut ax,
        json!({"action": "dataset_validate", "version": version}),
    )
    .await;
    assert_eq!(checked["ok"], json!(true), "{checked}");
    assert!(checked["text"]
        .as_str()
        .is_some_and(|text| text.contains("valid")));

    // Argument errors.
    for args in [
        json!({"action": "dataset_show"}),
        json!({"action": "dataset_show", "version": "nope"}),
        json!({"action": "dataset_build", "seed": "five"}),
        json!({"action": "dataset_build", "dryRun": "yes"}),
    ] {
        let error = ToolHandler::call_tool(&mut ax, "ax_learned_memory", args.clone())
            .await
            .expect_err("bad arguments");
        assert!(!error.starts_with("prohibited"), "{args}: {error}");
    }
    let error = ToolHandler::call_tool(
        &mut ax,
        "ax_learned_memory",
        json!({"action": "dataset_show", "version": "nope"}),
    )
    .await
    .expect_err("malformed version");
    assert_eq!(
        error_code_for("ax_learned_memory", &error),
        Some(ErrorCode::Invalid),
        "{error}"
    );
}

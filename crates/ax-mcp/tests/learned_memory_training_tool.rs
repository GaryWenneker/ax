//! `ax_learned_memory` training actions (AX-SPEC-INTELLIGENCE-001 P08,
//! round P08-R05), called in process: the tool stays out of the default
//! `tools/list`; `hardware` always answers; `train_status`, `feasibility`,
//! `train` and `train_cancel` are refused with `prohibited` while learned
//! memory is off; `train_status` and `feasibility` answer once learned
//! memory is on, while `train` stays refused until the machine config
//! enables training; `train` never accepts `allowUnsupportedHardware`.
//! The runs themselves are covered by `ax-training/tests/p08_scenarios.rs`.
//!
//! One test function on purpose: the process home (`AX_HOME_DIR`) is shared
//! by every test of this binary, and this test changes the machine config.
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
        "The run lock keeps one training job per project at a time",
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

fn write_config(home: &std::path::Path, config: &Value) {
    let path = home.join(".ax").join("config.json");
    std::fs::create_dir_all(path.parent().expect("parent")).expect("ax home");
    std::fs::write(path, serde_json::to_vec(config).expect("json")).expect("config");
}

fn learned_on() -> Value {
    json!({ "memoryProviders": { "enabled": true, "providers": { "learned": true } } })
}

/// Learned memory and training on, with a trainer that is never started
/// (no dataset exists) and one base model.
fn training_on(home: &std::path::Path) -> Value {
    let model = home.join("models").join("base");
    std::fs::create_dir_all(&model).expect("model dir");
    let mut config = learned_on();
    config["learnedMemory"] = json!({ "training": {
        "enabled": true,
        "trainer": { "command": ["/nonexistent/ax-test-trainer"] },
        "baseModels": [{
            "id": "stub/base",
            "revision": "0123456789abcdef0123456789abcdef01234567",
            "licence": "apache-2.0",
            "path": model,
            "parameters": 1000,
            "format": "safetensors"
        }]
    } });
    config
}

async fn call(ax: &mut ax_core::Ax, args: Value) -> Value {
    ToolHandler::call_tool(ax, "ax_learned_memory", args.clone())
        .await
        .unwrap_or_else(|error| panic!("{args}: {error}"))
}

/// The call fails with `code` (`prohibited`, `invalid`, `not_found`) and
/// the MCP error code `expected`.
async fn refused(ax: &mut ax_core::Ax, args: Value, code: &str, expected: ErrorCode) -> String {
    let error = ToolHandler::call_tool(ax, "ax_learned_memory", args.clone())
        .await
        .expect_err("refused");
    assert!(error.starts_with(&format!("{code}: ")), "{args}: {error}");
    assert_eq!(
        error_code_for("ax_learned_memory", &error),
        Some(expected),
        "{args}: {error}"
    );
    error
}

#[tokio::test]
async fn training_actions_are_unlisted_gated_and_never_take_the_hardware_override() {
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

    // Off. `hardware` still reports the machine and why training is off.
    let hardware = call(&mut ax, json!({"action": "hardware"})).await;
    assert_eq!(
        hardware["learned_memory_enabled"],
        json!(false),
        "{hardware}"
    );
    assert_eq!(hardware["training_enabled"], json!(false), "{hardware}");
    assert!(
        hardware["training_off_reason"]
            .as_str()
            .is_some_and(|reason| reason.starts_with("learned memory is off")),
        "{hardware}"
    );
    assert!(hardware["support"].as_array().is_some(), "{hardware}");
    assert!(
        hardware["text"]
            .as_str()
            .is_some_and(|text| text.starts_with("Training is off")),
        "{hardware}"
    );

    for args in [
        json!({"action": "train_status"}),
        json!({"action": "train_status", "job": "job_0123456789abcdef"}),
        json!({"action": "feasibility"}),
        json!({"action": "train"}),
        json!({"action": "train", "seed": 2, "hyperparameters": {"rank": 4}}),
        json!({"action": "train_cancel", "job": "job_0123456789abcdef"}),
    ] {
        let error = refused(&mut ax, args.clone(), "prohibited", ErrorCode::Prohibited).await;
        assert!(error.contains("learned memory is off"), "{args}: {error}");
    }
    // The hardware override is refused before any gate, in either spelling.
    for args in [
        json!({"action": "train", "allowUnsupportedHardware": true}),
        json!({"action": "train", "allowUnsupportedHardware": false}),
        json!({"action": "train", "allow_unsupported_hardware": true}),
    ] {
        refused(&mut ax, args, "invalid", ErrorCode::Invalid).await;
    }
    assert!(!home.join(".ax").join("learned-memory").exists());

    // Learned memory on, training off: the reads answer, train is refused.
    write_config(&home, &learned_on());
    let consolidated = call(&mut ax, json!({"action": "consolidate"})).await;
    assert!(
        consolidated["report"]["created"].as_u64().unwrap_or(0) >= MEMORIES.len() as u64,
        "{consolidated}"
    );
    let hardware = call(&mut ax, json!({"action": "hardware"})).await;
    assert_eq!(
        hardware["learned_memory_enabled"],
        json!(true),
        "{hardware}"
    );
    assert_eq!(hardware["training_enabled"], json!(false), "{hardware}");
    assert!(
        hardware["training_off_reason"]
            .as_str()
            .is_some_and(|reason| reason.starts_with("training is off")),
        "{hardware}"
    );

    let status = call(&mut ax, json!({"action": "train_status"})).await;
    assert_eq!(status["jobs"], json!([]), "{status}");
    assert_eq!(status["training_enabled"], json!(false), "{status}");
    assert!(
        status["training_off_reason"]
            .as_str()
            .is_some_and(|reason| reason.starts_with("training is off")),
        "{status}"
    );

    let feasibility = call(&mut ax, json!({"action": "feasibility"})).await;
    assert_eq!(feasibility["record"], Value::Null, "{feasibility}");
    assert_eq!(feasibility["evaluations"], json!([]), "{feasibility}");
    assert!(
        feasibility["text"]
            .as_str()
            .is_some_and(|text| text.starts_with("No feasibility record yet")),
        "{feasibility}"
    );

    let error = refused(
        &mut ax,
        json!({"action": "train"}),
        "prohibited",
        ErrorCode::Prohibited,
    )
    .await;
    assert!(error.contains("training is off"), "{error}");
    refused(
        &mut ax,
        json!({"action": "train", "allowUnsupportedHardware": true}),
        "invalid",
        ErrorCode::Invalid,
    )
    .await;

    // Training on, but no dataset is built: train is not found, and the
    // hardware override is still refused. No job is created.
    write_config(&home, &training_on(&home));
    let hardware = call(&mut ax, json!({"action": "hardware"})).await;
    assert_eq!(hardware["training_enabled"], json!(true), "{hardware}");
    assert_eq!(hardware["training_off_reason"], Value::Null, "{hardware}");
    assert_eq!(hardware["base_models"], json!(["stub/base"]), "{hardware}");

    refused(
        &mut ax,
        json!({"action": "train"}),
        "not_found",
        ErrorCode::Invalid,
    )
    .await;
    refused(
        &mut ax,
        json!({"action": "train", "allowUnsupportedHardware": true}),
        "invalid",
        ErrorCode::Invalid,
    )
    .await;
    let status = call(&mut ax, json!({"action": "train_status"})).await;
    assert_eq!(status["jobs"], json!([]), "{status}");
    assert_eq!(status["training_enabled"], json!(true), "{status}");
}

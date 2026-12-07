//! `ax_learned_memory` in P12 (AX-SPEC-INTELLIGENCE-001 P12.C, round
//! P12-R03), called in process:
//! - a deferred operation (`DEFERRED_OPERATIONS`: models, query, benchmark,
//!   enable, disable) fails with taxonomy `unsupported` and its deferral
//!   message, before any gate, locally and remotely; so does the
//!   unsupported `doctor` (`UNSUPPORTED_OPERATIONS`, P12-SV-F02);
//! - `train` with `dryRun: true` returns the plan of
//!   `ax learned-memory train --dry-run` and starts no job; the training
//!   gate and the hardware-override refusal apply as without `dryRun`; a
//!   remote answer names no local path.
//!
//! One test function on purpose: the process home (`AX_HOME_DIR`) is shared
//! by every test of this binary, and this test changes the machine config.
mod common;

use ax_mcp::offline_tool::{remote_submitter, with_remote_caller};
use ax_mcp::tools::{error_code_for, ErrorCode, ToolHandler};
use ax_remote_client::capability::{DEFERRED_OPERATIONS, UNSUPPORTED_OPERATIONS};
use serde_json::{json, Value};

/// Verified, eligible decision memories `(id, body)` (as in
/// `learned_memory_training_tool.rs`).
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

/// Learned memory and training on, with a trainer a dry run never starts.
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

async fn refused(ax: &mut ax_core::Ax, args: Value) -> String {
    ToolHandler::call_tool(ax, "ax_learned_memory", args.clone())
        .await
        .expect_err("refused")
}

/// Every deferred operation fails `unsupported` with its message.
async fn deferred_are_unsupported(ax: &mut ax_core::Ax) {
    for deferred in DEFERRED_OPERATIONS {
        let error = refused(ax, json!({ "action": deferred.action })).await;
        assert_eq!(
            error,
            format!("unsupported: {}", deferred.message()),
            "{}",
            deferred.action
        );
        assert_eq!(
            error_code_for("ax_learned_memory", &error),
            Some(ErrorCode::Unsupported),
            "{error}"
        );
        assert!(error.contains(deferred.step), "{error}");
    }
    for unsupported in UNSUPPORTED_OPERATIONS {
        let error = refused(ax, json!({ "action": unsupported.action })).await;
        assert_eq!(
            error,
            format!("unsupported: {}", unsupported.message()),
            "{}",
            unsupported.action
        );
        assert_eq!(
            error_code_for("ax_learned_memory", &error),
            Some(ErrorCode::Unsupported),
            "{error}"
        );
    }
}

#[tokio::test]
async fn deferred_actions_are_unsupported_and_a_train_dry_run_starts_nothing() {
    let base = common::isolate_process();
    let home = base.join("home");
    let dir = tempfile::tempdir().expect("tempdir");
    let mut ax = ax_core::Ax::init(dir.path()).await.expect("init");
    remember(ax.db_pool()).await;

    // Learned memory off: deferred names are unsupported, not prohibited.
    deferred_are_unsupported(&mut ax).await;
    // A dry run still needs the training gate.
    let error = refused(&mut ax, json!({"action": "train", "dryRun": true})).await;
    assert!(error.starts_with("prohibited: "), "{error}");
    assert_eq!(
        error_code_for("ax_learned_memory", &error),
        Some(ErrorCode::Prohibited)
    );

    // Learned memory and training on, a dataset built.
    write_config(&home, &training_on(&home));
    deferred_are_unsupported(&mut ax).await;
    call(&mut ax, json!({"action": "consolidate"})).await;
    let built = call(&mut ax, json!({"action": "dataset_build"})).await;
    let version = built["outcome"]["dataset_version"]
        .as_str()
        .unwrap_or_else(|| panic!("a dataset version: {built}"))
        .to_string();

    // The hardware override stays CLI-only, with or without dryRun.
    let error = refused(
        &mut ax,
        json!({"action": "train", "dryRun": true, "allowUnsupportedHardware": true}),
    )
    .await;
    assert!(error.starts_with("invalid: "), "{error}");

    // The plan: a job id, the dataset, the request; nothing started.
    let plan = call(
        &mut ax,
        json!({"action": "train", "dryRun": true, "seed": 3}),
    )
    .await;
    let job_id = plan["job_id"].as_str().expect("a job id").to_string();
    assert!(job_id.starts_with("job_"), "{plan}");
    assert_eq!(plan["existing_state"], Value::Null, "{plan}");
    assert_eq!(plan["hardware_overridden"], json!(false), "{plan}");
    match plan["refused"].as_str() {
        None => {}
        Some(reason) => assert!(reason.starts_with("unsupported_hardware"), "{plan}"),
    }
    let request = &plan["request"];
    assert_eq!(request["job_id"], json!(job_id), "{plan}");
    assert_eq!(request["attempt"], json!(1), "{plan}");
    assert_eq!(request["seed"], json!("3"), "{plan}");
    assert_eq!(
        request["dataset"]["dataset_version"],
        json!(version),
        "{plan}"
    );
    assert!(
        request["output_dir"].is_string(),
        "local answers keep paths"
    );
    assert!(
        plan["text"].as_str().is_some_and(
            |text| text.starts_with("Dry run: job ") && text.ends_with("Nothing was started.")
        ),
        "{plan}"
    );
    let status = call(&mut ax, json!({"action": "train_status"})).await;
    assert_eq!(
        status["jobs"],
        json!([]),
        "a dry run starts no job: {status}"
    );

    // The same id twice: a dry run is repeatable and still starts nothing.
    let again = call(
        &mut ax,
        json!({"action": "train", "dryRun": true, "seed": 3}),
    )
    .await;
    assert_eq!(again["job_id"], json!(job_id));
    assert_eq!(again["existing_state"], Value::Null);

    // Remotely: deferred names are unsupported; a plan names no local path.
    let home_text = home.display().to_string();
    for deferred in DEFERRED_OPERATIONS {
        let answer = with_remote_caller(
            remote_submitter(true, true, None),
            "admin-principal".into(),
            ToolHandler::call_tool(
                &mut ax,
                "ax_learned_memory",
                json!({ "action": deferred.action }),
            ),
        )
        .await;
        let error = answer.expect_err("deferred");
        assert_eq!(
            error_code_for("ax_learned_memory", &error),
            Some(ErrorCode::Unsupported),
            "{error}"
        );
    }
    let remote = with_remote_caller(
        remote_submitter(true, true, None),
        "admin-principal".into(),
        ToolHandler::call_tool(
            &mut ax,
            "ax_learned_memory",
            json!({"action": "train", "dryRun": true, "seed": 3}),
        ),
    )
    .await;
    match remote {
        Ok(plan) => {
            let text = plan.to_string();
            assert!(!text.contains(&home_text), "{text}");
            assert!(plan["request"].get("output_dir").is_none(), "{plan}");
            assert!(plan["request"].get("checkpoint_dir").is_none(), "{plan}");
            assert!(
                plan["request"]["base_model"].get("path").is_none(),
                "{plan}"
            );
            assert!(
                plan["request"]["dataset"].get("train_items").is_none(),
                "{plan}"
            );
        }
        // A remote principal may not see a dataset derived from memories it
        // does not own; that is a refusal with a taxonomy code, never a path.
        Err(error) => {
            assert!(
                error_code_for("ax_learned_memory", &error).is_some(),
                "{error}"
            );
            assert!(!error.contains(&home_text), "{error}");
        }
    }
    let status = call(&mut ax, json!({"action": "train_status"})).await;
    assert_eq!(status["jobs"], json!([]), "{status}");
}

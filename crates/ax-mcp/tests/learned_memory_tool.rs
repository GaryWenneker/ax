//! `ax_learned_memory` (AX-SPEC-INTELLIGENCE-001 P06-R04): kept out of the
//! default `tools/list` (OD-17 ceiling), callable by name, and off by
//! default: every action but `status` is refused with `prohibited`, and
//! `status` creates nothing. The remote gates are in `remote_admin.rs`.
mod common;

use ax_mcp::tools::{error_code_for, ErrorCode, ToolHandler};
use serde_json::json;

#[tokio::test]
async fn learned_memory_is_unlisted_callable_and_off_by_default() {
    let base = common::isolate_process();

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
    assert_eq!(
        ToolHandler::tool_definitions(&["ax_learned_memory"]).len(),
        1,
        "the full catalog describes it"
    );

    let dir = tempfile::tempdir().expect("tempdir");
    let mut ax = ax_core::Ax::init(dir.path()).await.expect("init");
    let status = ToolHandler::call_tool(&mut ax, "ax_learned_memory", json!({}))
        .await
        .expect("status works while off");
    assert_eq!(status["enabled"], json!(false), "{status}");
    assert_eq!(status["store_exists"], json!(false), "{status}");
    assert!(
        status["text"]
            .as_str()
            .is_some_and(|text| text.contains("Learned memory is off")),
        "{status}"
    );

    for args in [
        json!({"action": "consolidate"}),
        json!({"action": "consolidate", "dryRun": true}),
        json!({"action": "show", "id": "knw_x"}),
        json!({"action": "conflicts"}),
        json!({"action": "resolve", "conflictId": "c1", "resolution": "kept a"}),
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
    let error = ToolHandler::call_tool(&mut ax, "ax_learned_memory", json!({"action": "nope"}))
        .await
        .expect_err("unknown action");
    assert_eq!(
        error_code_for("ax_learned_memory", &error),
        Some(ErrorCode::Invalid),
        "{error}"
    );

    // Off means nothing was written for learned memory.
    assert!(!base
        .join("home")
        .join(".ax")
        .join("learned-memory")
        .exists());
}

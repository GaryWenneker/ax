//! `ax_intel action=features`: what each feature took, counted from the kept turns.
use ax_core::Ax;
use ax_mcp::{server::handle_request, McpEngine};
use serde_json::json;

fn isolate() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let base = std::env::temp_dir().join(format!("ax-features-{}", std::process::id()));
        std::fs::create_dir_all(base.join("home")).unwrap();
        std::env::set_var("AX_HOME_DIR", base.join("home"));
        std::env::set_var("AX_USAGE_DB", base.join("usage.db"));
        std::env::set_var("AX_INTEL_MODEL_SUMMARY", "0");
    });
}

fn turn(
    session: &str,
    id: &str,
    request: &str,
    branch: &str,
    back_ms: i64,
) -> ax_memory::intel::TurnEnd {
    ax_memory::intel::TurnEnd {
        turn_id: id.into(),
        session_id: session.into(),
        session_name: "Ledger".into(),
        request: request.into(),
        outcome: "Done.".into(),
        branch: branch.into(),
        at_ms: ax_memory::intel::now_ms() - back_ms,
        ..Default::default()
    }
}

#[tokio::test]
async fn the_turns_of_a_feature_are_counted_through_the_tool() {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    drop(Ax::init(root).await.unwrap());
    ax_memory::intel::record_turn(
        root,
        turn("a", "1", "Round the total", "feat/ledger", 3_000),
    )
    .unwrap();
    ax_memory::intel::record_turn(
        root,
        turn("a", "2", "Also for refunds", "feat/ledger", 2_000),
    )
    .unwrap();
    ax_memory::intel::record_turn(root, turn("b", "1", "Fix the legend", "fix/legend", 1_000))
        .unwrap();
    // Kept before turns named their branch, and it made no commit: not placed.
    ax_memory::intel::record_turn(root, turn("c", "1", "Why a cent?", "", 500)).unwrap();

    let mut engine = McpEngine::with_project_root(root.to_path_buf());
    let out = handle_request(
        &mut engine,
        "tools/call",
        json!({"name":"ax_intel", "arguments": { "action": "features" }}),
    )
    .await
    .result
    .unwrap();
    assert_eq!(out["isError"], false, "{out}");
    let text = out["content"][0]["text"].as_str().unwrap();
    assert!(
        text.starts_with("3 of 4 kept turn(s) belong to a feature: 3 name their branch, 0 got it from a commit a pull request merged."),
        "{text}"
    );
    let ledger = text
        .find("- feat/ledger: 2 turn(s), 2 asked by the person, 1 session(s)")
        .expect(text);
    let legend = text
        .find("- fix/legend: 1 turn(s), 1 asked by the person, 1 session(s)")
        .expect(text);
    assert!(legend < ledger, "the newest feature first\n{text}");

    // One feature when the limit says so, and the rest is counted.
    let out = handle_request(
        &mut engine,
        "tools/call",
        json!({"name":"ax_intel", "arguments": { "action": "features", "limit": 1 }}),
    )
    .await
    .result
    .unwrap();
    let text = out["content"][0]["text"].as_str().unwrap();
    assert!(
        !text.contains("feat/ledger") && text.ends_with("1 more feature(s): pass a higher limit."),
        "{text}"
    );
}

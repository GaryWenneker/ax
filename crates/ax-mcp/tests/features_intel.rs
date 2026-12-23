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
        text.starts_with("3 of 4 kept turn(s) belong to a feature (75.0%): 3 name their branch, 0 got it from a commit a pull request merged."),
        "{text}"
    );
    let ledger = text
        .find("- feat/ledger: 2 turn(s), 2 asked by the person, 0 correction(s), 1 session(s)")
        .expect(text);
    let legend = text
        .find("- fix/legend: 1 turn(s), 1 asked by the person, 0 correction(s), 1 session(s)")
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

fn text_of(out: &serde_json::Value) -> String {
    assert_eq!(out["isError"], false, "{out}");
    out["content"][0]["text"].as_str().unwrap().to_string()
}

async fn call(engine: &mut McpEngine, name: &str, args: serde_json::Value) -> serde_json::Value {
    handle_request(
        engine,
        "tools/call",
        json!({ "name": name, "arguments": args }),
    )
    .await
    .result
    .unwrap()
}

/// An agent without hooks and without a shell keeps its own turns, and a new
/// chat on that branch gets the feature's handoff in its first preflight.
#[tokio::test]
async fn an_agent_keeps_its_turns_and_a_new_chat_gets_the_handoff_of_its_feature() {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    drop(Ax::init(root).await.unwrap());
    std::fs::create_dir_all(root.join("specs/2026-01-02-ledger")).unwrap();
    std::fs::write(
        root.join("specs/2026-01-02-ledger/SPEC.md"),
        "# Ledger\n\n### Phase 2: rounding\n",
    )
    .unwrap();
    let mut engine = McpEngine::with_project_root(root.to_path_buf());

    let kept = call(
        &mut engine,
        "ax_session",
        json!({
            "action": "turn",
            "session": "cloud-1",
            "prompt": "Build phase 2 of specs/2026-01-02-ledger/SPEC.md",
            "outcome": "Rounded half-up. Not done: refunds still round up.",
            "branch": "feat/ledger",
            "elsewhere": true,
            "files": ["src/ledger.rs"],
            "commits": ["abc1234 Round the total half-up"],
        }),
    )
    .await;
    let text = text_of(&kept);
    assert!(
        text.contains("is kept, on branch feat/ledger, bound to specs/2026-01-02-ledger: 1 file(s), 1 commit(s)."),
        "{text}"
    );
    let missing = call(
        &mut engine,
        "ax_session",
        json!({ "action": "turn", "session": "cloud-1", "prompt": "x" }),
    )
    .await;
    assert_eq!(
        missing["isError"], true,
        "a turn without an outcome is not kept"
    );

    // The feature in full, by a part of its name.
    let feature = text_of(
        &call(
            &mut engine,
            "ax_intel",
            json!({ "action": "feature", "name": "ledger" }),
        )
        .await,
    );
    assert!(
        feature.starts_with("feat/ledger (no merge commit found). 1 turn(s) in 1 session(s)"),
        "{feature}"
    );
    assert!(
        feature.contains("Spec: specs/2026-01-02-ledger, phase 2 (named by a request)"),
        "{feature}"
    );
    assert!(
        feature.contains("Not done: refunds still round up."),
        "{feature}"
    );
    assert!(
        feature.contains("Commits: abc1234 Round the total half-up"),
        "{feature}"
    );

    // A new chat that names its branch gets that feature first.
    let preflight = call(
        &mut engine,
        "ax_preflight",
        json!({ "prompt": "ga verder", "session": "cloud-2", "branch": "feat/ledger" }),
    )
    .await;
    let block = text_of(&preflight);
    let at = block
        .find("This feature: feat/ledger (no merge commit found; you are on its branch).")
        .expect(&block);
    assert!(
        block[at..].contains("Rounded half-up. Not done: refunds still round up."),
        "how its last turn ended, whole\n{block}"
    );
    assert!(
        block[at..].contains(
            "The person asked last: \"Build phase 2 of specs/2026-01-02-ledger/SPEC.md\""
        ),
        "{block}"
    );

    // What comparable work took.
    let estimate = text_of(
        &call(
            &mut engine,
            "ax_intel",
            json!({ "action": "estimate", "prompt": "Build phase 2 of the ledger spec: rounding" }),
        )
        .await,
    );
    assert!(
        estimate.starts_with("1 of 1 feature(s) are like this plan by their words."),
        "{estimate}"
    );
}

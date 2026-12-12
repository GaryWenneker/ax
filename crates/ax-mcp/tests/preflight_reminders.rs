//! Always-apply rules go out in full once per session; later preflights of the
//! same connection that pass no `ctx` get a one-line reminder. Agents almost
//! never pass `ctx` back (0 of 177 calls in a week), so before this every
//! prompt carried every always-apply body again.
mod common;

use ax_core::Ax;
use ax_mcp::{server::handle_request, McpEngine};
use serde_json::{json, Value};

const BODY: &str = "# Build only after a yes\n\nEvery local build needs the owner's yes. DETAILED STEPS THAT ARE LONG.";

async fn preflight(engine: &mut McpEngine, args: Value) -> (String, Value) {
    let out = handle_request(
        engine,
        "tools/call",
        json!({"name": "ax_preflight", "arguments": args}),
    )
    .await
    .result
    .unwrap();
    assert_eq!(out["isError"], false, "{out}");
    (
        out["content"][0]["text"].as_str().unwrap().to_string(),
        out["structuredContent"].clone(),
    )
}

#[tokio::test]
async fn an_always_rule_is_sent_once_then_reminded_until_a_reset() {
    common::isolate_process();
    let dir = tempfile::tempdir().unwrap();
    let ax = Ax::init(dir.path()).await.unwrap();
    let rules = dir.path().join(".agents/rules");
    std::fs::create_dir_all(&rules).unwrap();
    std::fs::write(
        rules.join("build-gate.mdc"),
        format!("---\nid: build-gate\nlevel: CRITICAL\nalwaysApply: true\n---\n{BODY}\n"),
    )
    .unwrap();
    ax_policy::index_policy(ax.db_pool(), dir.path(), true)
        .await
        .unwrap();
    drop(ax);
    let mut engine = McpEngine::with_project_root(dir.path().to_path_buf());
    let args =
        json!({"session": "reminders", "prompt": "run a local build after the owner says yes"});

    let (first, _) = preflight(&mut engine, args.clone()).await;
    assert!(first.contains("DETAILED STEPS"), "{first}");

    let (second, structured) = preflight(&mut engine, args.clone()).await;
    assert!(!second.contains("DETAILED STEPS"), "{second}");
    assert!(
        second.contains("- [CRITICAL] build-gate: Build only after a yes"),
        "{second}"
    );
    assert!(second.contains("ax_guard"), "{second}");
    assert_eq!(
        structured["guardRequired"], true,
        "guard semantics unchanged"
    );

    // A reset (compaction, /clear) brings the body again.
    let mut reset = args.clone();
    reset["context_reset"] = json!(true);
    let (third, _) = preflight(&mut engine, reset).await;
    assert!(third.contains("DETAILED STEPS"), "{third}");
}

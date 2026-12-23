//! Preflight's "where you left off" section: the first preflight of a chat gets
//! the project's latest sessions and the index of its notes, once.
use ax_core::Ax;
use ax_mcp::{server::handle_request, McpEngine};
use serde_json::json;

fn isolate() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let base = std::env::temp_dir().join(format!("ax-resume-{}", std::process::id()));
        std::fs::create_dir_all(base.join("home")).unwrap();
        std::env::set_var("AX_HOME_DIR", base.join("home"));
        std::env::set_var("AX_USAGE_DB", base.join("usage.db"));
        std::env::set_var("AX_INTEL_MODEL_SUMMARY", "0");
    });
}

/// A preflight; returns its text and the context marker it hands out.
async fn preflight(
    engine: &mut McpEngine,
    session: &str,
    prompt: &str,
    ctx: Option<&str>,
) -> (String, Option<String>) {
    let mut args = json!({ "session": session, "prompt": prompt });
    if let Some(ctx) = ctx {
        args["ctx"] = json!(ctx);
    }
    let out = handle_request(
        engine,
        "tools/call",
        json!({"name":"ax_preflight", "arguments": args}),
    )
    .await
    .result
    .unwrap();
    assert_eq!(out["isError"], false, "{out}");
    let text = out["content"][0]["text"].as_str().unwrap().to_string();
    let marker = text
        .split("<ax_ctx id=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .map(str::to_string);
    (text, marker)
}

#[tokio::test]
async fn a_new_chat_gets_where_work_was_left_once() {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    drop(Ax::init(root).await.unwrap());
    ax_memory::project_notes::set(
        root,
        "release flow",
        "- 2026-12-10: tag first",
        "How ax is released",
    )
    .unwrap();
    ax_memory::intel::record_turn(
        root,
        ax_memory::intel::TurnEnd {
            turn_id: "1".into(),
            session_id: "axs-yesterday".into(),
            session_name: "Public address".into(),
            request: "Open the admin at a public address".into(),
            outcome: "The address works behind an access key. The docs still need pictures.".into(),
            at_ms: ax_memory::intel::now_ms() - 3_600_000,
            ..Default::default()
        },
    )
    .unwrap();

    let mut engine = McpEngine::with_project_root(root.to_path_buf());
    // The prompt shares no word with the earlier session: the block does not depend on it.
    let (first, ctx) = preflight(&mut engine, "axs-today", "ga verder", None).await;
    assert!(
        first.contains("<ax_section name=\"where_you_left_off\">"),
        "{first}"
    );
    assert!(
        first.contains(
            "session \"Public address\" (axs-yesterday), 1 turn(s)\n  Ended (turn 1): The address works behind an access key. The docs still need pictures.\n  The person asked last: \"Open the admin at a public address\""
        ),
        "how it ended, whole: what is still to do is its second sentence\n{first}"
    );
    assert!(
        first.contains("ax_intel action=resume sessionId=<id>"),
        "{first}"
    );
    assert!(
        first.contains("- release-flow: How ax is released"),
        "{first}"
    );

    // The next turn of the same chat already has it.
    let ctx = ctx.expect("preflight hands out a context marker");
    let (second, _) = preflight(&mut engine, "axs-today", "en nu de plaatjes", Some(&ctx)).await;
    assert!(!second.contains("where_you_left_off"), "{second}");

    // Going on with that session: its last turns in full.
    let out = handle_request(
        &mut engine,
        "tools/call",
        json!({"name":"ax_intel", "arguments": { "session": "axs-today", "action": "resume", "sessionId": "axs-yesterday" }}),
    )
    .await
    .result
    .unwrap();
    assert_eq!(out["isError"], false, "{out}");
    let detail = out["content"][0]["text"].as_str().unwrap();
    assert!(
        detail.contains("the last 1 of 1 kept turn(s)")
            && detail.contains("  Asked: Open the admin at a public address\n  Outcome: The address works behind an access key. The docs still need pictures."),
        "{detail}"
    );

    // The session that did the work does not get itself.
    let (own, _) = preflight(&mut engine, "axs-yesterday", "ga verder", None).await;
    assert!(!own.contains("(axs-yesterday)"), "{own}");
}

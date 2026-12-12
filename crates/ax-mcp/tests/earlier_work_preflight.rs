//! Preflight's "Earlier work on <topic>" section: the full block the first time
//! a session meets the topic, one line on the next turns of that session.
use ax_core::Ax;
use ax_mcp::{server::handle_request, McpEngine};
use serde_json::json;

fn isolate() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let base = std::env::temp_dir().join(format!("ax-earlier-work-{}", std::process::id()));
        std::fs::create_dir_all(base.join("home")).unwrap();
        std::env::set_var("AX_HOME_DIR", base.join("home"));
        std::env::set_var("AX_USAGE_DB", base.join("usage.db"));
        std::env::set_var("AX_INTEL_MODEL_SUMMARY", "0");
    });
}

async fn preflight_text(
    engine: &mut McpEngine,
    session: &str,
    prompt: &str,
    reset: bool,
) -> String {
    preflight_in(engine, session, prompt, reset, None).await.0
}

/// A preflight in one context window: `ctx` is the marker the previous reply
/// handed out (`<ax_ctx id=…>`); bodies are only withheld for a caller that
/// passes it back. Returns the text and the marker of this reply.
async fn preflight_in(
    engine: &mut McpEngine,
    session: &str,
    prompt: &str,
    reset: bool,
    ctx: Option<&str>,
) -> (String, Option<String>) {
    let mut args = json!({ "session": session, "prompt": prompt, "context_reset": reset });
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
async fn earlier_work_is_sent_once_per_session_then_reminded() {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("lib.rs"), "pub fn release() {}\n").unwrap();
    let _ax = Ax::init(dir.path()).await.unwrap();
    let root = dir.path();
    ax_memory::project_notes::set(
        root,
        "release flow",
        "- 2026-12-11: tag first",
        "How ax is released",
    )
    .unwrap();
    ax_memory::artifacts::create(
        root,
        ax_memory::artifacts::NewArtifact {
            title: "Release plan".into(),
            kind: "plan".into(),
            topic: "release flow".into(),
            body: "1. Tag\n2. Publish\n".into(),
            ..Default::default()
        },
    )
    .unwrap();
    ax_memory::intel::record_turn(
        root,
        ax_memory::intel::TurnEnd {
            turn_id: "trn_1".into(),
            session_id: "axs-earlier".into(),
            session_name: "Release work".into(),
            request: "Fix the release flow so tags come first".into(),
            outcome: "Tags come first now.".into(),
            commits: vec!["abc1234def Release: tag first".into()],
            ..Default::default()
        },
    )
    .unwrap();

    let mut engine = McpEngine::with_project_root(root.to_path_buf());
    let prompt = "how does the release flow work?";
    let (first, ctx) = preflight_in(&mut engine, "axs-later", prompt, false, None).await;
    assert!(
        first.contains("<ax_section name=\"earlier_work\">"),
        "{first}"
    );
    assert!(first.contains("Earlier work on release-flow:"), "{first}");
    assert!(
        first.contains("session \"Release work\" (axs-earlier)"),
        "{first}"
    );
    assert!(
        first.contains("Commits: abc1234d Release: tag first"),
        "{first}"
    );
    assert!(
        first.contains("ax_artifact action=get slug=release-plan"),
        "{first}"
    );

    let ctx = ctx.expect("preflight hands out a context marker");
    let (second, _) = preflight_in(&mut engine, "axs-later", prompt, false, Some(&ctx)).await;
    assert!(
        second.contains("unchanged since an earlier turn of this session"),
        "{second}"
    );
    assert!(!second.contains("Commits: abc1234d"), "{second}");

    // The same session without the marker (a subagent, or after /clear) gets it in full.
    let fresh = preflight_text(&mut engine, "axs-later", prompt, false).await;
    assert!(fresh.contains("Commits: abc1234d"), "{fresh}");

    // Another session gets the whole block.
    let other = preflight_text(&mut engine, "axs-other", prompt, false).await;
    assert!(other.contains("Commits: abc1234d"), "{other}");

    // An unrelated prompt gets no section.
    let none = preflight_text(&mut engine, "axs-none", "rename the logo colour", false).await;
    assert!(!none.contains("earlier_work"), "{none}");
}

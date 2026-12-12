//! Questions about ax itself are answered from ax's own state, a follow-up
//! without a topic carries the previous question, and praise is never searched
//! word by word (Gary, 2026-12-12).
mod common;
use ax_core::Ax;
use ax_mcp::ToolHandler;
use serde_json::json;

#[tokio::test]
async fn build_index_and_follow_up_questions_are_answered_by_ax_itself() {
    common::isolate_process();
    let dir = tempfile::tempdir().unwrap();
    let mut ax = Ax::init(dir.path()).await.unwrap();

    let build = ToolHandler::call_tool(
        &mut ax,
        "ax_history",
        json!({ "query": "hoe laat is deze laatste versie gebouwd" }),
    )
    .await
    .unwrap();
    assert_eq!(build["system"], "build");
    let text = build["text"].as_str().unwrap();
    assert!(text.contains("was built on"), "{text}");
    assert!(text.contains(ax_mcp::build_info::VERSION), "{text}");
    assert!(build["build"]["builtAtMs"].as_i64().unwrap() > 0);

    let index = ToolHandler::call_tool(
        &mut ax,
        "ax_history",
        json!({ "query": "en wanneer was de laatste index dan gedaan?" }),
    )
    .await
    .unwrap();
    assert_eq!(index["system"], "index");
    assert!(!index["text"].as_str().unwrap().contains("geen tijdstip"));

    let follow_up = ToolHandler::call_tool(
        &mut ax,
        "ax_history",
        json!({
            "query": "heel erg leuk, maar ik bedoel natuurlijk hoe laat.",
            "previous": "hoe laat is deze laatste versie gebouwd",
        }),
    )
    .await
    .unwrap();
    assert_eq!(follow_up["system"], "build", "{follow_up}");

    // Without the earlier question, praise is no topic: nothing is searched.
    let praise = ToolHandler::call_tool(
        &mut ax,
        "ax_history",
        json!({ "query": "heel erg leuk, maar ik bedoel natuurlijk hoe laat." }),
    )
    .await
    .unwrap();
    assert_eq!(praise["noTopic"], true, "{praise}");
    assert_eq!(praise["count"], 0);
}

#[tokio::test]
async fn status_reads_the_index_time_and_names_the_program() {
    common::isolate_process();
    let dir = tempfile::tempdir().unwrap();
    let mut ax = Ax::init(dir.path()).await.unwrap();
    let status = ToolHandler::call_tool(&mut ax, "ax_status", json!({}))
        .await
        .unwrap();
    let text = status["text"].as_str().unwrap();
    assert!(text.contains("Program: ax "), "{text}");
    assert_eq!(status["build"]["program"], "ax");
}

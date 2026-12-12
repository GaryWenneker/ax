//! Preflight latency while another process writes the project database.
//!
//! The parent folder of many projects (`~/io`, 115k files) is re-indexed
//! nearly all the time: its catch-up and watcher syncs hold the SQLite write
//! lock for minutes. A preflight that writes `ax.db` on its hot path then
//! waits for the whole `busy_timeout` (180 s by default) and only then goes
//! on: the call log showed preflight durations of 193 s and 386 s. A
//! preflight only reads; whatever it records must never wait for the lock.
mod common;

use std::time::{Duration, Instant};

use ax_core::Ax;
use ax_extraction::orchestrator::IndexOptions;
use ax_mcp::ToolHandler;
use serde_json::json;
use sqlx::Connection as _;

#[tokio::test]
async fn preflight_does_not_wait_for_a_writer_that_holds_the_database() {
    common::isolate_process();
    // The shortest busy timeout ax allows; a preflight that waits for the
    // writer at all takes at least this long.
    std::env::set_var("AX_DB_BUSY_TIMEOUT_SECS", "5");
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("src/quality.rs"),
        "pub fn score_preflight() -> u32 { 1 }\npub fn missing_fetches() -> u32 { score_preflight() }\n",
    )
    .unwrap();
    let rules = root.join(".agents/rules");
    std::fs::create_dir_all(&rules).unwrap();
    std::fs::write(
        rules.join("critical.mdc"),
        "---\nid: critical\nlevel: CRITICAL\nalwaysApply: true\n---\nNever bypass project authorization.\n",
    )
    .unwrap();
    let mut ax = Ax::init(root).await.unwrap();
    ax.index_all(IndexOptions::default(), None).await.unwrap();
    ax_policy::index_policy(ax.db_pool(), root, true)
        .await
        .unwrap();
    // Warm up: the first preflight creates what a later one only reads.
    ToolHandler::call_tool(
        &mut ax,
        "ax_preflight",
        json!({ "prompt": "warm up score_preflight" }),
    )
    .await
    .unwrap();

    // Another process (a sync of a large tree) holds the write lock.
    let db = root.join(".ax/ax.db");
    let mut writer = sqlx::SqliteConnection::connect(&format!("sqlite://{}", db.display()))
        .await
        .unwrap();
    sqlx::query("BEGIN IMMEDIATE")
        .execute(&mut writer)
        .await
        .unwrap();

    let started = Instant::now();
    let reply = ToolHandler::call_tool(
        &mut ax,
        "ax_preflight",
        json!({
            "prompt": "How does score_preflight count missing_fetches in src/quality.rs?",
            "session": "axs_latency_test"
        }),
    )
    .await
    .unwrap();
    let took = started.elapsed();
    sqlx::query("ROLLBACK").execute(&mut writer).await.unwrap();
    println!("preflight took {took:?}; timings {}", reply["timings"]);
    assert!(
        reply["inject"]
            .as_str()
            .unwrap_or("")
            .contains("Never bypass project authorization"),
        "the policy is still delivered: {}",
        reply["inject"]
    );
    assert!(
        took < Duration::from_secs(2),
        "preflight waited {took:?} for the writer; stages: {}",
        reply["timings"]
    );
}

/// The same on a copy of a real project database (`AX_EVAL_ROOT`, see
/// `preflight_retrieval_eval.rs`): which preflight stage waits for the writer.
///
/// ```text
/// AX_EVAL_ROOT=<dir with a .backup copy of .ax/ax.db> \
/// cargo test -p ax-mcp --test preflight_latency -- --ignored --nocapture
/// ```
#[tokio::test]
#[ignore = "reads a real copy: set AX_EVAL_ROOT"]
async fn preflight_on_a_real_copy_does_not_wait_for_a_writer() {
    let Ok(root) = std::env::var("AX_EVAL_ROOT") else {
        eprintln!("AX_EVAL_ROOT is not set");
        return;
    };
    common::isolate_process();
    std::env::set_var("AX_DB_BUSY_TIMEOUT_SECS", "5");
    let root = std::path::PathBuf::from(root);
    let mut ax = Ax::open(&root).await.unwrap();
    let prompt =
        "Fix how ax answers TOPIC questions in AX Admin History chat (ax_history / plan_history)";
    ToolHandler::call_tool(&mut ax, "ax_preflight", json!({ "prompt": prompt }))
        .await
        .unwrap();
    let db = root.join(".ax/ax.db");
    let mut writer = sqlx::SqliteConnection::connect(&format!("sqlite://{}", db.display()))
        .await
        .unwrap();
    sqlx::query("BEGIN IMMEDIATE")
        .execute(&mut writer)
        .await
        .unwrap();
    for session in ["axs_latency_a", "axs_latency_b"] {
        let started = Instant::now();
        let reply = ToolHandler::call_tool(
            &mut ax,
            "ax_preflight",
            json!({ "prompt": prompt, "session": session }),
        )
        .await
        .unwrap();
        println!(
            "preflight took {:?}; timings {}",
            started.elapsed(),
            reply["timings"]
        );
    }
    sqlx::query("ROLLBACK").execute(&mut writer).await.unwrap();
}

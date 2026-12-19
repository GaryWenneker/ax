//! `AX_NO_RECORD=1`: a validation round leaves no call-log row, no activity
//! event and no session-index row, and does not touch a session that exists.
//! One test, because the switch is an environment variable of the process.

use std::path::Path;

async fn count(pool: &sqlx::SqlitePool, table: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
        .fetch_one(pool)
        .await
        .unwrap()
}

fn call(project: &Path) -> ax_usage::McpCallRecord {
    ax_usage::McpCallRecord {
        tool: "ax_recall".into(),
        project: Some(project.display().to_string()),
        response_chars: 10,
        response_tokens_est: 3,
        counterfactual_files: None,
        counterfactual_exact_files: None,
        counterfactual_tokens_est: None,
        tokens_saved_est: None,
        duration_ms: Some(1),
        ok: true,
        savings_eligible: false,
        response_preview: None,
        counterfactual_preview: None,
        transport: "cli".into(),
        session_id: Some("axs_kept".into()),
        internal: false,
        request_preview: None,
        prompt: None,
        follow_up: None,
        noise_ratio: None,
        inject_items: None,
    }
}

async fn every_write(root: &Path, key: &str) {
    ax_usage::record_mcp_call(call(root)).await.unwrap();
    ax_usage::record_activity(
        root,
        ax_usage::ActivityRecord {
            idempotency_key: key.into(),
            operation: "command.recall".into(),
            summary: "recall".into(),
            session_id: Some("axs_kept".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    ax_usage::note_session_event(Some("axs_kept"), "ax_recall", "a reply", None, Some(root))
        .await
        .unwrap();
    ax_usage::register_session(
        root,
        ax_usage::RegisterSession {
            session_id: "axs_kept".into(),
            source: "cli".into(),
            reactivate: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn a_run_with_recording_off_leaves_no_rows() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    std::env::set_var("HOME", &home);
    std::env::set_var("AX_HOME_DIR", &home);
    std::env::set_var("AX_USAGE_DB", home.join("usage.db"));
    std::env::remove_var("AX_PROJECT_HISTORY_STORE");
    std::env::remove_var("AX_NO_RECORD");
    let root = dir.path().join("project");
    std::fs::create_dir_all(root.join(".ax")).unwrap();
    let root = root.canonicalize().unwrap();
    let pool = ax_usage::open_pool().await.unwrap();

    // Recording on: each write leaves its row, and the session exists.
    every_write(&root, "k-1").await;
    let before = [
        count(&pool, "mcp_call_log").await,
        count(&pool, "ax_activity_event").await,
        count(&pool, "mcp_session_index").await,
    ];
    assert_eq!(before, [1, 1, 1]);
    // The session was completed long ago.
    sqlx::query(
        "UPDATE ax_session SET status = 'completed', completed_at_ms = 5, updated_at_ms = 5",
    )
    .execute(&pool)
    .await
    .unwrap();

    // Recording off: the same writes change nothing.
    std::env::set_var("AX_NO_RECORD", "1");
    every_write(&root, "k-2").await;
    std::env::remove_var("AX_NO_RECORD");
    let after = [
        count(&pool, "mcp_call_log").await,
        count(&pool, "ax_activity_event").await,
        count(&pool, "mcp_session_index").await,
    ];
    assert_eq!(after, before, "no call-log row, event or index row");
    let (status, updated): (String, i64) = sqlx::query_as(
        "SELECT status, updated_at_ms FROM ax_session WHERE session_id = 'axs_kept'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        (status.as_str(), updated),
        ("completed", 5),
        "the session is not touched"
    );
}

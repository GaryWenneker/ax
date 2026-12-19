//! A CLI command an agent runs through a pipe is in the call log with its
//! reply measured, as the MCP call would be.

mod common;

use common::{ax_command, isolated_home};

#[tokio::test]
async fn a_piped_cli_command_logs_its_reply_like_an_mcp_call() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let init = ax_command()
        .current_dir(root)
        .args(["init"])
        .output()
        .unwrap();
    assert!(
        init.status.success(),
        "{}",
        String::from_utf8_lossy(&init.stderr)
    );

    let out = ax_command()
        .current_dir(root)
        .args(["history", "today"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let printed = String::from_utf8_lossy(&out.stdout).to_string();
    // The output still reaches the caller in full.
    assert!(!printed.trim().is_empty(), "{printed}");

    let db = isolated_home().join("usage.db");
    let rows = call_log(&db).await;
    assert!(
        rows.iter()
            .any(|(tool, transport, chars)| tool == "ax_history"
                && transport == "cli"
                && *chars == printed.chars().count() as i64),
        "{rows:?} vs {} printed characters",
        printed.chars().count()
    );
}

async fn call_log(db: &std::path::Path) -> Vec<(String, String, i64)> {
    use sqlx::sqlite::SqliteConnectOptions;
    use sqlx::ConnectOptions;
    let mut conn = SqliteConnectOptions::new()
        .filename(db)
        .read_only(true)
        .connect()
        .await
        .unwrap();
    sqlx::query_as("SELECT tool, transport, response_chars FROM mcp_call_log")
        .fetch_all(&mut conn)
        .await
        .unwrap()
}

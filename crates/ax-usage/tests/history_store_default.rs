//! Regression (2026-12-12): a build that kept project history in
//! `<project>/.ax/history.db` read only that file, so Sessions, History and
//! the Overview lost every session already stored in the home `usage.db`.
//!
//! By default the home store holds every project's history again: reads see
//! the rows it already has, an (empty or filled) project store next to it
//! hides nothing, rows an earlier build wrote into the project store stay
//! readable, and no row is ever removed from the home store.

use std::path::Path;

async fn count(pool: &sqlx::SqlitePool, sql: &str, bind: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_string()))
        .bind(bind)
        .fetch_one(pool)
        .await
        .unwrap()
}

fn project(dir: &Path, name: &str) -> std::path::PathBuf {
    let root = dir.join(name);
    std::fs::create_dir_all(root.join(".ax")).unwrap();
    root.canonicalize().unwrap()
}

#[tokio::test]
async fn existing_home_rows_stay_readable_next_to_a_project_store() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    std::env::set_var("HOME", &home);
    std::env::set_var("AX_HOME_DIR", &home);
    std::env::set_var("AX_USAGE_DB", home.join("usage.db"));
    std::env::remove_var("AX_PROJECT_HISTORY_STORE");
    assert!(!ax_usage::project_store_enabled());

    // Sessions stored by earlier builds, in the home store.
    let old = project(dir.path(), "old");
    let scope = ax_usage::project_scope(&old);
    let usage = ax_usage::open_pool().await.unwrap();
    for i in 0..3 {
        sqlx::query(
            "INSERT INTO ax_session (project_id, session_id, created_at_ms, updated_at_ms) VALUES (?, ?, 1, 1)",
        )
        .bind(&scope)
        .bind(format!("axs_old_{i}"))
        .execute(&usage)
        .await
        .unwrap();
    }
    // An empty project store next to it, as on the machine where this was
    // found: another process (an e2e run with its own home) opened it first,
    // so its marker says the move from home is done and nothing was moved.
    let other_home = dir.path().join("other-home");
    std::fs::create_dir_all(&other_home).unwrap();
    std::env::set_var("AX_USAGE_DB", other_home.join("usage.db"));
    std::env::set_var("AX_PROJECT_HISTORY_STORE", "1");
    ax_usage::list_sessions(&old, &ax_usage::SessionFilter::default())
        .await
        .unwrap();
    std::env::remove_var("AX_PROJECT_HISTORY_STORE");
    std::env::set_var("AX_USAGE_DB", home.join("usage.db"));
    assert!(old.join(".ax/history.db").is_file());

    let listed = ax_usage::list_sessions(&old, &ax_usage::SessionFilter::default())
        .await
        .unwrap();
    assert_eq!(listed.len(), 3, "every stored session is listed");
    assert!(ax_usage::get_session(&old, "axs_old_1")
        .await
        .unwrap()
        .is_some());

    // A session an earlier build wrote into a project's own store.
    let moved = project(dir.path(), "moved");
    std::env::set_var("AX_PROJECT_HISTORY_STORE", "1");
    ax_usage::register_session(
        &moved,
        ax_usage::RegisterSession {
            session_id: "axs_in_project_store".into(),
            source: "test".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert!(moved.join(".ax/history.db").is_file());
    // A cached answer in that store is not history and stays where it is: the
    // home store drops old cache rows, so copying them made every command
    // (`ax version` too) write them again.
    let in_project = ax_usage::open_project_pool(&moved).await.unwrap();
    sqlx::query(
        "INSERT INTO mcp_context_cache (id, tool, body, original_tokens, created_at, expires_at, project)
         VALUES ('ctx_old', 'ax_explore', 'x', 1, 1, 2, ?)",
    )
    .bind(ax_usage::project_scope(&moved))
    .execute(&in_project)
    .await
    .unwrap();
    std::env::remove_var("AX_PROJECT_HISTORY_STORE");

    let listed = ax_usage::list_sessions(&moved, &ax_usage::SessionFilter::default())
        .await
        .unwrap();
    assert_eq!(listed.len(), 1, "a row in the project store stays readable");
    assert_eq!(
        count(
            &usage,
            "SELECT COUNT(*) FROM mcp_context_cache WHERE id = ?",
            "ctx_old"
        )
        .await,
        0,
        "a cache row is not copied into the home store"
    );

    // New writes go to the home store; nothing was removed from it.
    ax_usage::register_session(
        &old,
        ax_usage::RegisterSession {
            session_id: "axs_new".into(),
            source: "test".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(
        count(
            &usage,
            "SELECT COUNT(*) FROM ax_session WHERE project_id = ?",
            &scope
        )
        .await,
        4
    );
    let listed = ax_usage::list_sessions(&old, &ax_usage::SessionFilter::default())
        .await
        .unwrap();
    assert_eq!(listed.len(), 4);
}

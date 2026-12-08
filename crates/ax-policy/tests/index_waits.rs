//! A policy index (run by `ax sync`, preflight and the watcher) waits for
//! another writer of the project store, such as the orchestration service,
//! instead of failing at once with "database is locked". Its transaction read
//! the stored rows first and wrote after: SQLite refuses such an upgrade at
//! once, whatever the busy timeout (EVIDENCE-11, 11-E: `ax sync` refused
//! "The index is busy" after 0.93 s while the orchestrator wrote).

use std::time::Duration;

use ax_policy::index_policy;
use sqlx::Connection;

#[tokio::test]
async fn an_index_waits_for_another_writer_instead_of_failing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    std::fs::create_dir_all(root.join(".ax")).unwrap();
    let rules = root.join(".agents").join("rules");
    std::fs::create_dir_all(&rules).unwrap();
    std::fs::write(
        rules.join("first.mdc"),
        "---\nid: first\nlevel: WARNING\nalwaysApply: true\n---\n\nFirst.",
    )
    .unwrap();
    let path = root.join(".ax").join("ax.db");
    let db = ax_db::Database::open(&path).await.unwrap();
    let pool = db.pool().clone();
    index_policy(&pool, &root, false).await.unwrap();
    // A changed rule, so the next pass writes a row as well as pruning.
    std::fs::write(
        rules.join("first.mdc"),
        "---\nid: first\nlevel: WARNING\nalwaysApply: true\n---\n\nFirst, changed.",
    )
    .unwrap();

    // Another process holds the write lock for 2 s (longer than the reads of
    // the index take) and commits a change.
    let mut other = sqlx::SqliteConnection::connect(&format!("sqlite://{}", path.display()))
        .await
        .unwrap();
    sqlx::query("BEGIN IMMEDIATE")
        .execute(&mut other)
        .await
        .unwrap();
    sqlx::query("CREATE TABLE IF NOT EXISTS other_writer (x INTEGER)")
        .execute(&mut other)
        .await
        .unwrap();
    sqlx::query("INSERT INTO other_writer (x) VALUES (1)")
        .execute(&mut other)
        .await
        .unwrap();
    let holder = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(2_000)).await;
        sqlx::query("COMMIT").execute(&mut other).await.unwrap();
    });
    let indexed = index_policy(&pool, &root, false).await;
    holder.await.unwrap();
    indexed.unwrap();
    let row = ax_policy::get_rule(&pool, "first").await.unwrap().unwrap();
    assert!(row.body.contains("changed"), "{}", row.body);
}

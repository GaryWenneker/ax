//! `ax web` keeps the index live. A file written while the server is open
//! shows up without a separate `ax watch` process.

use std::time::Duration;

#[tokio::test]
async fn ax_web_indexes_a_file_written_while_it_is_open() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    ax_core::Ax::init(&root).await.unwrap();

    let hub = ax_web::WebHub::open(root.clone(), false, 0).await.unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;

    let src = root.join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        src.join("hello_watch.rs"),
        "pub fn hello_watch_marker() {}\n",
    )
    .unwrap();

    let mut found = false;
    for _ in 0..80 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let n: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM nodes WHERE name = 'hello_watch_marker'",
        )
        .fetch_one(&hub.read().await.graph_pool)
        .await
        .unwrap();
        if n > 0 {
            found = true;
            break;
        }
    }
    assert!(
        found,
        "ax web must run the same index watch as ax watch"
    );
}

#[tokio::test]
async fn a_read_only_web_does_not_index_files_written_while_it_is_open() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    ax_core::Ax::init(&root).await.unwrap();

    let hub = ax_web::WebHub::open(root.clone(), true, 0).await.unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    std::fs::write(root.join("quiet.rs"), "pub fn quiet_watch_marker() {}\n").unwrap();

    for _ in 0..80 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let n: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM nodes WHERE name = 'quiet_watch_marker'")
                .fetch_one(&hub.read().await.graph_pool)
                .await
                .unwrap();
        assert_eq!(n, 0, "read-only ax web must not run ax watch");
    }
}

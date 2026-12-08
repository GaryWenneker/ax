//! The index writes of `ax sync` wait for another writer of the project
//! store (such as the orchestration service) as the busy timeout says,
//! instead of failing at once with "database is locked" (EVIDENCE-11, 11-E:
//! `ax sync` refused "The index is busy" while the orchestrator wrote).

use std::time::Duration;

use ax_db::queries::QueryBuilder;
use ax_db::Database;
use ax_types::{Language, Node, NodeKind};
use sqlx::Connection;

fn node(id: &str, file: &str) -> Node {
    Node {
        id: id.to_string(),
        kind: NodeKind::Function,
        name: id.to_string(),
        qualified_name: id.to_string(),
        file_path: file.to_string(),
        language: Language::Rust,
        start_line: 1,
        end_line: 2,
        start_column: 0,
        end_column: 0,
        docstring: None,
        signature: None,
        visibility: None,
        is_exported: None,
        is_async: None,
        is_static: None,
        is_abstract: None,
        decorators: None,
        type_parameters: None,
        return_type: None,
        updated_at: 0,
    }
}

/// Another process writes the store in short transactions until `stop`:
/// it holds the write lock up to `hold_ms` and lets go for 1 ms.
fn busy_writer(
    path: std::path::PathBuf,
    hold_ms: u64,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> tokio::task::JoinHandle<u64> {
    tokio::spawn(async move {
        let mut other = sqlx::SqliteConnection::connect(&format!("sqlite://{}", path.display()))
            .await
            .unwrap();
        sqlx::query("PRAGMA busy_timeout = 180000")
            .execute(&mut other)
            .await
            .unwrap();
        sqlx::query("CREATE TABLE IF NOT EXISTS other_writer (x INTEGER, pad TEXT)")
            .execute(&mut other)
            .await
            .unwrap();
        let mut n = 0u64;
        while !stop.load(std::sync::atomic::Ordering::SeqCst) {
            sqlx::query("BEGIN IMMEDIATE")
                .execute(&mut other)
                .await
                .unwrap();
            sqlx::query("INSERT INTO other_writer (x, pad) VALUES (1, ?)")
                .bind("x".repeat(200))
                .execute(&mut other)
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(n % (hold_ms + 1))).await;
            sqlx::query("COMMIT").execute(&mut other).await.unwrap();
            n += 1;
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        n
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn index_writes_wait_for_a_busy_writer_instead_of_failing() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("ax.db");
    let db = Database::open(&path).await.unwrap();
    let q = QueryBuilder::new(db.pool().clone());
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let writer = busy_writer(path.clone(), 20, stop.clone());
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut failures = Vec::new();
    for round in 0..40 {
        let file = format!("src/f{}.rs", round % 5);
        let nodes: Vec<Node> = (0..30)
            .map(|n| node(&format!("{file}::n{n}"), &file))
            .collect();
        if let Err(error) = q.clear_file_for_reindex(&file).await {
            failures.push(format!("clear {round}: {error}"));
        }
        if let Err(error) = q.upsert_nodes(&nodes).await {
            failures.push(format!("nodes {round}: {error}"));
        }
    }
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let writes = writer.await.unwrap();
    assert!(writes > 0);
    assert!(
        failures.is_empty(),
        "{} failed: {failures:#?}",
        failures.len()
    );
}

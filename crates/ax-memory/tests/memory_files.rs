//! memory_files (schema 50): one indexed row per path in memories.files, kept
//! in step by triggers and backfilled for memories written before it existed.

use ax_db::Database;
use ax_memory::{remember, RememberInput};

async fn paths_of(db: &Database, id: &str) -> Vec<String> {
    sqlx::query_scalar("SELECT path FROM memory_files WHERE memory_id = ? ORDER BY path")
        .bind(id)
        .fetch_all(db.pool())
        .await
        .unwrap()
}

fn note(title: &str, files: &[&str]) -> RememberInput {
    RememberInput {
        title: title.into(),
        body: format!("{title} body"),
        kind: Some("decision".into()),
        tags: vec![],
        files: files.iter().map(|f| f.to_string()).collect(),
        source: Some("test".into()),
    }
}

#[tokio::test]
async fn paths_follow_inserts_updates_and_deletes() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("ax.db")).await.unwrap();
    let row = remember(db.pool(), note("Store paths", &["src/a.rs", "src/b.rs"]))
        .await
        .unwrap();
    assert_eq!(paths_of(&db, &row.id).await, ["src/a.rs", "src/b.rs"]);

    sqlx::query("UPDATE memories SET files = '[\"src/c.rs\"]' WHERE id = ?")
        .bind(&row.id)
        .execute(db.pool())
        .await
        .unwrap();
    assert_eq!(paths_of(&db, &row.id).await, ["src/c.rs"]);

    // Malformed JSON never fails the write; it just has no paths.
    sqlx::query("UPDATE memories SET files = 'not json' WHERE id = ?")
        .bind(&row.id)
        .execute(db.pool())
        .await
        .unwrap();
    assert!(paths_of(&db, &row.id).await.is_empty());

    sqlx::query("DELETE FROM memories WHERE id = ?")
        .bind(&row.id)
        .execute(db.pool())
        .await
        .unwrap();
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM memory_files WHERE memory_id = ?")
        .bind(&row.id)
        .fetch_one(db.pool())
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn migration_50_backfills_memories_written_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ax.db");
    let db = Database::open(&path).await.unwrap();
    let row = remember(db.pool(), note("Older memory", &["src/old.rs"]))
        .await
        .unwrap();
    // Back to schema 49: no table, no triggers.
    for sql in [
        "DROP TRIGGER memory_files_ai",
        "DROP TRIGGER memory_files_ad",
        "DROP TRIGGER memory_files_au",
        "DROP TABLE memory_files",
        "DELETE FROM schema_versions WHERE version >= 50",
    ] {
        sqlx::query(sql).execute(db.pool()).await.unwrap();
    }
    db.close().await;

    let db = Database::open(&path).await.unwrap();
    assert_eq!(paths_of(&db, &row.id).await, ["src/old.rs"]);
}

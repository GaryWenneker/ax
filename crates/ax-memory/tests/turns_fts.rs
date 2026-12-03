//! memories_turns_fts (schema 51): a full-text index over turn memories only,
//! kept in step by triggers and backfilled for turns written before it.

use ax_db::Database;
use ax_memory::{related_turns, remember, save_turn, RememberInput, TurnRecord};

async fn indexed(db: &Database, id: &str) -> Vec<String> {
    sqlx::query_scalar("SELECT title FROM memories_turns_fts WHERE id = ?")
        .bind(id)
        .fetch_all(db.pool())
        .await
        .unwrap()
}

async fn turn(db: &Database, id: &str, title: &str) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    save_turn(
        db.pool(),
        &TurnRecord {
            id: id.into(),
            title: title.into(),
            body: format!("{title}, then checked the result."),
            files: vec![],
        },
        now,
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn only_turns_enter_and_they_follow_updates_and_deletes() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("ax.db")).await.unwrap();
    turn(&db, "turn-a", "restart the remote server").await;
    let decision = remember(
        db.pool(),
        RememberInput {
            title: "Restart the remote server with launchctl".into(),
            body: "kickstart the launch agent".into(),
            kind: Some("decision".into()),
            tags: vec![],
            files: vec![],
            source: Some("test".into()),
        },
    )
    .await
    .unwrap();
    assert_eq!(indexed(&db, "turn-a").await, ["restart the remote server"]);
    assert!(indexed(&db, &decision.id).await.is_empty(), "not a turn");

    sqlx::query("UPDATE memories SET title = 'rebuild the binary' WHERE id = 'turn-a'")
        .execute(db.pool())
        .await
        .unwrap();
    assert_eq!(indexed(&db, "turn-a").await, ["rebuild the binary"]);

    // A row that stops being a turn leaves the index; one that becomes a turn joins it.
    sqlx::query("UPDATE memories SET kind = 'note' WHERE id = 'turn-a'")
        .execute(db.pool())
        .await
        .unwrap();
    assert!(indexed(&db, "turn-a").await.is_empty());
    sqlx::query("UPDATE memories SET kind = 'turn' WHERE id = 'turn-a'")
        .execute(db.pool())
        .await
        .unwrap();
    assert_eq!(indexed(&db, "turn-a").await, ["rebuild the binary"]);

    sqlx::query("DELETE FROM memories WHERE id = 'turn-a'")
        .execute(db.pool())
        .await
        .unwrap();
    assert!(indexed(&db, "turn-a").await.is_empty());
}

#[tokio::test]
async fn migration_51_backfills_turns_written_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ax.db");
    let db = Database::open(&path).await.unwrap();
    turn(&db, "turn-old", "restart the remote server").await;
    // Back to schema 50: no turn index, no triggers.
    for sql in [
        "DROP TRIGGER memories_turns_fts_ai",
        "DROP TRIGGER memories_turns_fts_ad",
        "DROP TRIGGER memories_turns_fts_au",
        "DROP TABLE memories_turns_fts",
        "DELETE FROM schema_versions WHERE version >= 51",
    ] {
        sqlx::query(sql).execute(db.pool()).await.unwrap();
    }
    db.close().await;

    let db = Database::open(&path).await.unwrap();
    assert_eq!(
        indexed(&db, "turn-old").await,
        ["restart the remote server"]
    );
    let turns = related_turns(db.pool(), "how does the remote server restart work", &[], 3)
        .await
        .unwrap();
    assert_eq!(
        turns.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        vec!["turn-old"]
    );
}

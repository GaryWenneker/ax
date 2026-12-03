//! Preflight memory recall and the link catalog with a store full of automatic
//! change records. A real store had 428k memories, 99.6% of them `graph_diff`
//! (archive) and `file_change` (hot) rows; recall then scored every one of
//! them and the link catalog loaded them all, which made a preflight take 22 s.

use ax_db::Database;
use ax_memory::{
    link_catalog, recall_for_prompt, related_turns, remember, save_turn, RememberInput, TurnRecord,
};

const CHANGE_ROWS: usize = 3000;

async fn store_with_change_records() -> (tempfile::TempDir, Database, String) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("ax.db")).await.unwrap();
    let durable = remember(
        db.pool(),
        RememberInput {
            title: "Rebuild the headless binary before restarting the remote server".into(),
            body: "Rebuild with slim build, install, sign, then restart the remote server.".into(),
            kind: Some("decision".into()),
            tags: vec![],
            files: vec![],
            source: Some("test".into()),
        },
    )
    .await
    .unwrap();
    // Change records that share every prompt word, so a search that starts
    // from the full-text index matches all of them.
    let mut tx = db.pool().begin().await.unwrap();
    for n in 0..CHANGE_ROWS {
        for (kind, tier) in [("file_change", "t2"), ("graph_diff", "t3")] {
            sqlx::query(
                "INSERT INTO memories (id, kind, title, body, tags, files, confidence, source, created_at, updated_at, status, tier, enabled)
                 VALUES (?, ?, ?, ?, '[]', '[]', 1.0, 'watcher', ?, ?, 'active', ?, 1)",
            )
            .bind(format!("{kind}-{n}"))
            .bind(kind)
            .bind(format!("changed rebuild headless remote server {n}"))
            .bind("changed rebuild headless binary restarting remote server")
            .bind(n as i64)
            .bind(n as i64)
            .bind(tier)
            .execute(&mut *tx)
            .await
            .unwrap();
        }
    }
    tx.commit().await.unwrap();
    (dir, db, durable.id)
}

#[tokio::test]
async fn preflight_recall_skips_change_records_and_finds_the_decision() {
    let (_dir, db, durable) = store_with_change_records().await;
    let hits = recall_for_prompt(
        db.pool(),
        "rebuild the headless binary and restart the remote server",
        3,
    )
    .await
    .unwrap();
    assert!(
        hits.iter().any(|hit| hit.memory.id == durable),
        "the decision must be recalled, got {hits:?}"
    );
    assert!(
        hits.iter()
            .all(|hit| hit.memory.kind != "file_change" && hit.memory.kind != "graph_diff"),
        "change records never reach preflight, got {hits:?}"
    );
}

#[tokio::test]
async fn the_link_catalog_leaves_out_change_records() {
    let (_dir, db, durable) = store_with_change_records().await;
    let catalog = link_catalog(db.pool()).await.unwrap();
    assert!(catalog.iter().any(|row| row.id == durable));
    assert!(
        catalog
            .iter()
            .all(|row| row.kind != "file_change" && row.kind != "graph_diff"),
        "catalog holds {} rows",
        catalog.len()
    );
}

#[tokio::test]
async fn turn_history_finds_the_turn_among_change_records() {
    let (_dir, db, _durable) = store_with_change_records().await;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    save_turn(
        db.pool(),
        &TurnRecord {
            id: "turn-rebuild".into(),
            title: "rebuild the headless binary".into(),
            body: "We rebuilt the headless binary and restarted the remote server.".into(),
            files: vec![],
        },
        now,
    )
    .await
    .unwrap();
    let turns = related_turns(
        db.pool(),
        "rebuild the headless binary and restart the remote server",
        &[],
        3,
    )
    .await
    .unwrap();
    assert_eq!(
        turns.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        vec!["turn-rebuild"],
        "only the turn is related; change records never are"
    );
}

#[tokio::test]
async fn the_hot_kind_filter_reads_the_tier_kind_index() {
    let (_dir, db, _durable) = store_with_change_records().await;
    // The filter preflight's injectable recall, vector scan and PMI sample use.
    let plan: Vec<(i64, i64, i64, String)> = sqlx::query_as(
        "EXPLAIN QUERY PLAN
         SELECT id FROM memories
         WHERE tier = 't2' AND enabled = 1
           AND kind NOT IN ('turn', 'doc', 'graph_diff', 'activity', 'file_change')",
    )
    .fetch_all(db.pool())
    .await
    .unwrap();
    assert!(
        plan.iter()
            .any(|row| row.3.contains("idx_memories_tier_kind")),
        "change records are skipped in the index, not read row by row: {plan:?}"
    );
}

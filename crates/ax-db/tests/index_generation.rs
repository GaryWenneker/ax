//! The index generation: one counter that every change to `files` bumps in
//! the same transaction, so a reader can tell "unchanged" from one row.

use ax_db::index_state::{index_fingerprint, index_generation, indexed_hashes_for};
use ax_db::queries::QueryBuilder;
use ax_db::Database;
use ax_types::{FileRecord, Language};

fn file(path: &str, hash: &str) -> FileRecord {
    FileRecord {
        path: path.into(),
        content_hash: hash.into(),
        language: Language::Rust,
        size: 1,
        modified_at: 0,
        indexed_at: 0,
        node_count: 0,
        errors: None,
    }
}

async fn open(dir: &std::path::Path) -> Database {
    Database::open(&dir.join("ax.db")).await.unwrap()
}

#[tokio::test]
async fn every_file_write_bumps_the_generation() {
    let dir = tempfile::tempdir().unwrap();
    let db = open(dir.path()).await;
    let q = QueryBuilder::new(db.pool().clone());
    let g0 = index_generation(db.pool()).await.unwrap();

    q.upsert_file(&file("src/a.rs", "h1")).await.unwrap();
    let g1 = index_generation(db.pool()).await.unwrap();
    assert!(g1 > g0, "insert: {g0} -> {g1}");

    q.upsert_file(&file("src/a.rs", "h2")).await.unwrap();
    let g2 = index_generation(db.pool()).await.unwrap();
    assert!(g2 > g1, "hash update: {g1} -> {g2}");

    q.clear_file("src/a.rs").await.unwrap();
    let g3 = index_generation(db.pool()).await.unwrap();
    assert!(g3 > g2, "delete: {g2} -> {g3}");

    q.upsert_file(&file("src/b.rs", "h1")).await.unwrap();
    let g4 = index_generation(db.pool()).await.unwrap();
    q.clear_all().await.unwrap();
    assert!(index_generation(db.pool()).await.unwrap() > g4, "clear_all");
}

#[tokio::test]
async fn a_rolled_back_write_leaves_the_generation_alone() {
    let dir = tempfile::tempdir().unwrap();
    let db = open(dir.path()).await;
    let before = index_generation(db.pool()).await.unwrap();
    let mut tx = db.pool().begin().await.unwrap();
    sqlx::query("INSERT INTO files VALUES ('x.rs','h','rust',1,1,1,1,NULL)")
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.rollback().await.unwrap();
    assert_eq!(index_generation(db.pool()).await.unwrap(), before);
}

#[tokio::test]
async fn reads_leave_the_fingerprint_alone_and_writes_change_it() {
    let dir = tempfile::tempdir().unwrap();
    let db = open(dir.path()).await;
    let q = QueryBuilder::new(db.pool().clone());
    q.upsert_file(&file("src/a.rs", "h1")).await.unwrap();
    let f1 = index_fingerprint(db.pool()).await.unwrap();
    let _ = q.get_all_files().await.unwrap();
    assert_eq!(index_fingerprint(db.pool()).await.unwrap(), f1);
    q.upsert_file(&file("src/a.rs", "h2")).await.unwrap();
    assert_ne!(index_fingerprint(db.pool()).await.unwrap(), f1);
}

#[tokio::test]
async fn two_databases_never_share_a_fingerprint() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let (da, db) = (open(a.path()).await, open(b.path()).await);
    assert_eq!(
        index_generation(da.pool()).await.unwrap(),
        index_generation(db.pool()).await.unwrap()
    );
    assert_ne!(
        index_fingerprint(da.pool()).await.unwrap(),
        index_fingerprint(db.pool()).await.unwrap(),
        "a rebuilt database restarts the counter, so the epoch must differ"
    );
}

#[tokio::test]
async fn hashes_are_loaded_only_for_the_asked_paths() {
    let dir = tempfile::tempdir().unwrap();
    let db = open(dir.path()).await;
    let q = QueryBuilder::new(db.pool().clone());
    for i in 0..1200 {
        q.upsert_file(&file(&format!("src/f{i}.rs"), &format!("h{i}")))
            .await
            .unwrap();
    }
    let asked: Vec<String> = (0..1100)
        .step_by(2)
        .map(|i| format!("src/f{i}.rs"))
        .chain(["src/missing.rs".to_string()])
        .collect();
    let got = indexed_hashes_for(db.pool(), &asked).await.unwrap();
    assert_eq!(got.len(), 550);
    assert_eq!(got.get("src/f998.rs").map(String::as_str), Some("h998"));
    assert!(!got.contains_key("src/f1.rs"));
    assert!(!got.contains_key("src/missing.rs"));
    assert!(indexed_hashes_for(db.pool(), &[]).await.unwrap().is_empty());
}

#[tokio::test]
async fn an_older_database_gains_the_counter_on_open() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ax.db");
    {
        let db = Database::open(&path).await.unwrap();
        for sql in [
            "DROP TRIGGER files_generation_ai",
            "DROP TRIGGER files_generation_au",
            "DROP TRIGGER files_generation_ad",
            "DROP TABLE index_state",
            // A database from before version 47: later versions are gone too.
            "DELETE FROM schema_versions WHERE version >= 47",
        ] {
            sqlx::query(sql).execute(db.pool()).await.unwrap();
        }
        db.pool().close().await;
    }
    let db = Database::open(&path).await.unwrap();
    let q = QueryBuilder::new(db.pool().clone());
    let before = index_generation(db.pool()).await.unwrap();
    q.upsert_file(&file("src/a.rs", "h1")).await.unwrap();
    assert!(index_generation(db.pool()).await.unwrap() > before);
}

#[tokio::test]
async fn the_fingerprint_is_sixteen_hex_digits_that_all_move() {
    let dir = tempfile::tempdir().unwrap();
    let db = open(dir.path()).await;
    let q = QueryBuilder::new(db.pool().clone());
    let before = index_fingerprint(db.pool()).await.unwrap();
    q.upsert_file(&file("src/a.rs", "h1")).await.unwrap();
    let after = index_fingerprint(db.pool()).await.unwrap();
    for f in [&before, &after] {
        assert_eq!(f.len(), 16, "{f}");
        assert!(f.chars().all(|c| c.is_ascii_hexdigit()), "{f}");
    }
    assert_ne!(before[..8], after[..8], "a shown prefix must change too");
}

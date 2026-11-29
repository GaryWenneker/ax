//! `list_filtered` scope (kept / automatic / all) and `kind_counts`.

use ax_memory::{
    kind_counts, list_filtered, remember, MemoryListFilter, MemoryScope, RememberInput,
    RECALL_ONLY_KINDS,
};
use sqlx::SqlitePool;

async fn open() -> (tempfile::TempDir, ax_db::Database) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    std::fs::create_dir_all(root.join(".ax")).unwrap();
    let db = ax_db::Database::open(&root.join(".ax/ax.db"))
        .await
        .unwrap();
    (tmp, db)
}

/// Stores one memory and sets its kind directly, so the test does not depend
/// on which kinds `remember` accepts.
async fn add(pool: &SqlitePool, title: &str, kind: &str) -> String {
    let row = remember(
        pool,
        RememberInput {
            title: title.into(),
            body: format!("Body of {title}."),
            kind: Some("note".into()),
            tags: vec![],
            files: vec![],
            source: Some("manual".into()),
        },
    )
    .await
    .unwrap();
    sqlx::query("UPDATE memories SET kind = ? WHERE id = ?")
        .bind(kind)
        .bind(&row.id)
        .execute(pool)
        .await
        .unwrap();
    row.id
}

/// Two decisions, one fix, and one row of every automatic kind.
async fn seed(pool: &SqlitePool) {
    add(pool, "Use SQLite", "decision").await;
    add(pool, "Use WAL mode", "decision").await;
    add(pool, "Fix the retry loop", "fix").await;
    for kind in RECALL_ONLY_KINDS {
        add(pool, &format!("automatic {kind}"), kind).await;
    }
}

fn scoped(scope: MemoryScope) -> MemoryListFilter {
    MemoryListFilter {
        scope,
        ..Default::default()
    }
}

async fn kinds_of(pool: &SqlitePool, filter: &MemoryListFilter) -> (Vec<String>, i64) {
    let (rows, total) = list_filtered(pool, filter, 100, 0).await.unwrap();
    let mut kinds: Vec<String> = rows.into_iter().map(|r| r.kind).collect();
    kinds.sort();
    (kinds, total)
}

#[tokio::test]
async fn list_scope_kept_excludes_automatic_kinds() {
    let (_tmp, db) = open().await;
    seed(db.pool()).await;
    let (kinds, total) = kinds_of(db.pool(), &scoped(MemoryScope::Kept)).await;
    assert_eq!(kinds, ["decision", "decision", "fix"]);
    assert_eq!(total, 3);
}

#[tokio::test]
async fn list_scope_automatic_keeps_only_automatic_kinds() {
    let (_tmp, db) = open().await;
    seed(db.pool()).await;
    let (kinds, total) = kinds_of(db.pool(), &scoped(MemoryScope::Automatic)).await;
    let mut expected: Vec<String> = RECALL_ONLY_KINDS.iter().map(|k| k.to_string()).collect();
    expected.sort();
    assert_eq!(kinds, expected);
    assert_eq!(total, RECALL_ONLY_KINDS.len() as i64);
}

#[tokio::test]
async fn list_without_scope_is_unchanged() {
    let (_tmp, db) = open().await;
    seed(db.pool()).await;
    let everything = 3 + RECALL_ONLY_KINDS.len();
    let (default_kinds, default_total) = kinds_of(db.pool(), &MemoryListFilter::default()).await;
    assert_eq!(default_kinds.len(), everything);
    assert_eq!(default_total, everything as i64);
    let (all_kinds, all_total) = kinds_of(db.pool(), &scoped(MemoryScope::All)).await;
    assert_eq!(all_kinds, default_kinds);
    assert_eq!(all_total, default_total);
}

#[tokio::test]
async fn scope_combines_with_other_filters() {
    let (_tmp, db) = open().await;
    seed(db.pool()).await;
    let pool = db.pool();

    let kept_turn = MemoryListFilter {
        scope: MemoryScope::Kept,
        kind: Some("turn".into()),
        ..Default::default()
    };
    assert_eq!(kinds_of(pool, &kept_turn).await, (vec![], 0));

    let kept_decision = MemoryListFilter {
        scope: MemoryScope::Kept,
        kind: Some("decision".into()),
        text: Some("wal".into()),
        ..Default::default()
    };
    assert_eq!(
        kinds_of(pool, &kept_decision).await,
        (vec!["decision".to_string()], 1)
    );

    // "automatic" is in the title of every automatic row and of no kept row.
    let kept_text = MemoryListFilter {
        scope: MemoryScope::Kept,
        text: Some("automatic".into()),
        ..Default::default()
    };
    assert_eq!(kinds_of(pool, &kept_text).await, (vec![], 0));

    sqlx::query("UPDATE memories SET enabled = 0 WHERE title = 'Use SQLite'")
        .execute(pool)
        .await
        .unwrap();
    let kept_off = MemoryListFilter {
        scope: MemoryScope::Kept,
        enabled: Some(false),
        ..Default::default()
    };
    assert_eq!(
        kinds_of(pool, &kept_off).await,
        (vec!["decision".to_string()], 1)
    );
}

#[tokio::test]
async fn kind_counts_ignore_the_kind_filter() {
    let (_tmp, db) = open().await;
    seed(db.pool()).await;
    let pool = db.pool();
    let pairs = |v: &[(&str, i64)]| -> Vec<(String, i64)> {
        v.iter().map(|(k, n)| (k.to_string(), *n)).collect()
    };

    let kept = MemoryListFilter {
        scope: MemoryScope::Kept,
        kind: Some("fix".into()),
        ..Default::default()
    };
    assert_eq!(
        kind_counts(pool, &kept).await.unwrap(),
        pairs(&[("decision", 2), ("fix", 1)])
    );

    // Text and scope still narrow the counts; a kind without rows is absent.
    let wal = MemoryListFilter {
        scope: MemoryScope::Kept,
        text: Some("wal".into()),
        ..Default::default()
    };
    assert_eq!(
        kind_counts(pool, &wal).await.unwrap(),
        pairs(&[("decision", 1)])
    );

    let all = kind_counts(pool, &MemoryListFilter::default())
        .await
        .unwrap();
    assert_eq!(all.len(), 2 + RECALL_ONLY_KINDS.len());
    let names: Vec<&str> = all.iter().map(|(k, _)| k.as_str()).collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted, "sorted by kind");
}

#[test]
fn scope_parses_its_three_names_only() {
    assert_eq!(MemoryScope::parse("kept"), Some(MemoryScope::Kept));
    assert_eq!(
        MemoryScope::parse("automatic"),
        Some(MemoryScope::Automatic)
    );
    assert_eq!(MemoryScope::parse("all"), Some(MemoryScope::All));
    assert_eq!(MemoryScope::parse("Kept"), None);
    assert_eq!(MemoryScope::parse(""), None);
    assert_eq!(MemoryScope::default(), MemoryScope::All);
}

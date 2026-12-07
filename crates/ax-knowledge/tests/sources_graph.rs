//! The code-relationship source over the current code graph in a temporary
//! project `ax.db` (P06-C01-B, audit finding P06-R06-F05).

use ax_db::Database;
use ax_knowledge::model::{KnowledgeType, SourceKind};
use ax_knowledge::sources::adapters::SourceOptions;
use ax_knowledge::sources::graph::{CodeRelationshipSource, RELATIONSHIP_EDGE_KINDS};
use ax_knowledge::sources::{Authority, Cursor, Source, SourceRecord};
use sqlx::SqlitePool;
use tempfile::TempDir;

async fn open() -> (TempDir, Database) {
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::create_dir_all(dir.path().join(".ax")).expect("ax dir");
    let db = Database::open(&dir.path().join(".ax").join("ax.db"))
        .await
        .expect("open ax.db");
    (dir, db)
}

async fn exec(pool: &SqlitePool, sql: &'static str) {
    sqlx::query(sql).execute(pool).await.expect(sql);
}

/// Three symbols in three files: `a` and `b` named by their qualified
/// names, `c` by its plain name (empty qualified name).
async fn seed_nodes(pool: &SqlitePool) {
    exec(
        pool,
        "INSERT INTO nodes (id, kind, name, qualified_name, file_path, language,
                            start_line, end_line, start_column, end_column, updated_at) VALUES
           ('a', 'function', 'run', 'app::run', 'src/a.rs', 'rust', 1, 2, 0, 0, 10),
           ('b', 'struct', 'Loader', 'app::Loader', 'src/b.rs', 'rust', 1, 2, 0, 0, 20),
           ('c', 'trait', 'Load', '', 'src/c.rs', 'rust', 1, 2, 0, 0, 5)",
    )
    .await;
}

/// The indexer's view: a call written twice (two lines), an implements
/// edge, and kinds the source leaves out.
async fn seed_edges(pool: &SqlitePool) {
    exec(
        pool,
        "INSERT INTO edges (source, target, kind, line, col) VALUES
           ('a', 'b', 'calls', 3, 4),
           ('a', 'b', 'calls', 7, 4),
           ('b', 'c', 'implements', 1, 0),
           ('a', 'c', 'contains', 1, 0),
           ('a', 'c', 'references', 9, 2),
           ('a', 'b', 'covers', 1, 0)",
    )
    .await;
}

async fn every_record(source: &dyn Source, limit: usize) -> Vec<SourceRecord> {
    let mut out = Vec::new();
    let mut cursor: Option<Cursor> = None;
    loop {
        let page = source.page(cursor.as_ref(), limit).await.expect("page");
        assert!(page.records.len() <= limit.max(1));
        out.extend(page.records);
        match page.next {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    out
}

async fn revisions(source: &dyn Source) -> Vec<(String, String)> {
    source.revisions().await.expect("revisions")
}

async fn revision_of(source: &dyn Source, id: &str) -> Option<String> {
    revisions(source)
        .await
        .into_iter()
        .find(|(listed, _)| listed == id)
        .map(|(_, revision)| revision)
}

#[tokio::test]
async fn graph_serves_relationship_edges_from_the_current_graph() {
    let (_dir, db) = open().await;
    let pool = db.pool();
    seed_nodes(pool).await;
    seed_edges(pool).await;

    let source = CodeRelationshipSource::new(pool.clone(), SourceOptions::default());
    let records = every_record(&source, 1).await;
    let ids: Vec<&str> = records.iter().map(|r| r.id.as_str()).collect();
    // One record per (source, target, kind); contains, references and
    // covers are not served. Both edges date from node `b` (20).
    assert_eq!(ids, ["a|calls|b", "b|implements|c"]);

    let calls = &records[0];
    assert_eq!(calls.kind, SourceKind::CodeRelationship);
    assert_eq!(calls.knowledge_type, KnowledgeType::CodeRelationship);
    assert_eq!(calls.statement, "`app::run` calls `app::Loader`");
    assert_eq!(calls.authority, Authority::Authoritative);
    assert_eq!(calls.updated_at_ms, 20);
    // Without edge history the creation time is the update time.
    assert_eq!(calls.created_at_ms, 20);
    // An end with an empty qualified name is named by its name.
    assert_eq!(records[1].statement, "`app::Loader` implements `Load`");

    let listed = revisions(&source).await;
    let listed_ids: Vec<&str> = listed.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(listed_ids, ids);
    assert_eq!(listed[0].1, calls.revision);
}

#[tokio::test]
async fn every_served_kind_is_read() {
    let (_dir, db) = open().await;
    let pool = db.pool();
    seed_nodes(pool).await;
    for kind in RELATIONSHIP_EDGE_KINDS {
        sqlx::query(
            "INSERT INTO edges (source, target, kind, line, col) VALUES ('a', 'c', ?1, 1, 0)",
        )
        .bind(kind)
        .execute(pool)
        .await
        .expect("insert edge");
    }
    let source = CodeRelationshipSource::new(pool.clone(), SourceOptions::default());
    assert_eq!(
        every_record(&source, 100).await.len(),
        RELATIONSHIP_EDGE_KINDS.len()
    );
}

#[tokio::test]
async fn a_reindex_of_unchanged_edges_keeps_revisions_and_moves_after_the_cursor() {
    let (_dir, db) = open().await;
    let pool = db.pool();
    seed_nodes(pool).await;
    seed_edges(pool).await;
    let source = CodeRelationshipSource::new(pool.clone(), SourceOptions::default());
    let before = revisions(&source).await;
    let last = every_record(&source, 10).await.last().map(Cursor::after);
    let last = last.expect("a record");

    // The indexer rewrites the same edges (new row ids) and touches nodes.
    exec(pool, "DELETE FROM edges").await;
    seed_edges(pool).await;
    exec(pool, "UPDATE nodes SET updated_at = 99").await;

    assert_eq!(revisions(&source).await, before);
    let page = source.page(Some(&last), 10).await.expect("page");
    let moved: Vec<&str> = page.records.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(moved, ["a|calls|b", "b|implements|c"]);
    assert!(page.records.iter().all(|r| r.updated_at_ms == 99));

    // A renamed end is a new revision; a removed edge leaves the set.
    exec(
        pool,
        "UPDATE nodes SET qualified_name = 'app::FileLoader' WHERE id = 'b'",
    )
    .await;
    let renamed = revision_of(&source, "a|calls|b")
        .await
        .expect("still served");
    assert_ne!(
        Some(renamed),
        before.first().map(|(_, revision)| revision.clone())
    );
    exec(pool, "DELETE FROM edges WHERE kind = 'calls'").await;
    assert!(revision_of(&source, "a|calls|b").await.is_none());
    assert!(revision_of(&source, "b|implements|c").await.is_some());
}

#[tokio::test]
async fn edge_history_dates_the_record_without_changing_its_revision() {
    let (_dir, db) = open().await;
    let pool = db.pool();
    seed_nodes(pool).await;
    seed_edges(pool).await;
    let source = CodeRelationshipSource::new(pool.clone(), SourceOptions::default());
    let before = revision_of(&source, "a|calls|b").await;

    exec(
        pool,
        "INSERT INTO graph_edge_versions
           (source_key, target_key, kind, version, valid_from, valid_to, commit_id) VALUES
           ('a', 'b', 'calls', 1, 2, 3, 'c1'),
           ('a', 'b', 'calls', 2, 4, NULL, 'c2')",
    )
    .await;
    let records = every_record(&source, 10).await;
    let calls = records
        .iter()
        .find(|r| r.id == "a|calls|b")
        .expect("calls edge");
    // The open version dates the edge; the closed one is ignored.
    assert_eq!(calls.created_at_ms, 4);
    assert_eq!(calls.updated_at_ms, 20);
    assert_eq!(revision_of(&source, "a|calls|b").await, before);
}

#[tokio::test]
async fn the_cap_keeps_the_first_edges_in_id_order() {
    let (_dir, db) = open().await;
    let pool = db.pool();
    seed_nodes(pool).await;
    seed_edges(pool).await;
    // `b|implements|c` is older than `a|calls|b` now; the cap still keeps
    // the first id, because it never depends on timestamps.
    exec(
        pool,
        "UPDATE nodes SET updated_at = 1 WHERE id IN ('b', 'c')",
    )
    .await;
    exec(pool, "UPDATE nodes SET updated_at = 50 WHERE id = 'a'").await;
    let capped = CodeRelationshipSource::new(
        pool.clone(),
        SourceOptions {
            max_graph_edges: 1,
            ..SourceOptions::default()
        },
    );
    let listed = revisions(&capped).await;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].0, "a|calls|b");
    let records = every_record(&capped, 10).await;
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].id, "a|calls|b");
}

#[tokio::test]
async fn paging_over_many_pages_serves_every_edge_once_in_cursor_order() {
    let (_dir, db) = open().await;
    let pool = db.pool();
    // Ten symbols with spread update times; every symbol calls every other.
    let nodes: Vec<String> = (0..10).map(|n| format!("n{n}")).collect();
    for (n, id) in nodes.iter().enumerate() {
        sqlx::query(
            "INSERT INTO nodes (id, kind, name, qualified_name, file_path, language,
                                start_line, end_line, start_column, end_column, updated_at)
             VALUES (?1, 'function', ?1, '', 'src/lib.rs', 'rust', 1, 2, 0, 0, ?2)",
        )
        .bind(id)
        .bind(i64::try_from(n % 4).expect("small"))
        .execute(pool)
        .await
        .expect("insert node");
    }
    for source in &nodes {
        for target in nodes.iter().filter(|target| *target != source) {
            sqlx::query(
                "INSERT INTO edges (source, target, kind, line, col) VALUES (?1, ?2, 'calls', 1, 0)",
            )
            .bind(source)
            .bind(target)
            .execute(pool)
            .await
            .expect("insert edge");
        }
    }
    let expected = nodes.len() * (nodes.len() - 1);

    let source = CodeRelationshipSource::new(pool.clone(), SourceOptions::default());
    // 90 edges in pages of 7: thirteen pages.
    let records = every_record(&source, 7).await;
    assert_eq!(records.len(), expected);
    let mut ids: Vec<&str> = records.iter().map(|r| r.id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), expected, "an edge was served twice");
    // Strictly increasing in the (updated_at, id) cursor order.
    assert!(records
        .windows(2)
        .all(|pair| Cursor::after(&pair[0]) < Cursor::after(&pair[1])));
    // The pages and the revisions list the same set in the same order.
    let listed = revisions(&source).await;
    let listed_ids: Vec<&str> = listed.iter().map(|(id, _)| id.as_str()).collect();
    let paged_ids: Vec<&str> = records.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(listed_ids, paged_ids);

    // A page after a cursor continues the snapshot the first page took: an
    // edge added meanwhile is served from the next page from the start.
    let first = source.page(None, 7).await.expect("page");
    let next = first.next.expect("more pages");
    exec(
        pool,
        "INSERT INTO edges (source, target, kind, line, col) VALUES ('n0', 'n0', 'calls', 1, 0)",
    )
    .await;
    let rest = every_record_after(&source, next, 7).await;
    assert_eq!(first.records.len() + rest.len(), expected);
    assert_eq!(every_record(&source, 7).await.len(), expected + 1);
}

async fn every_record_after(
    source: &dyn Source,
    cursor: Cursor,
    limit: usize,
) -> Vec<SourceRecord> {
    let mut out = Vec::new();
    let mut cursor = cursor;
    loop {
        let page = source.page(Some(&cursor), limit).await.expect("page");
        out.extend(page.records);
        match page.next {
            Some(next) => cursor = next,
            None => break,
        }
    }
    out
}

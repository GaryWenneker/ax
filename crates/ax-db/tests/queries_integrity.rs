//! clear_all atomicity and doc extension statistics.

use ax_db::queries::QueryBuilder;
use ax_db::Database;
use ax_types::{FileRecord, Language, Node, NodeKind};

fn doc(id: &str, path: &str) -> Node {
    Node {
        id: id.into(),
        kind: NodeKind::Doc,
        name: id.into(),
        qualified_name: path.into(),
        file_path: path.into(),
        language: Language::Unknown,
        start_line: 1,
        end_line: 1,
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

fn file(path: &str) -> FileRecord {
    FileRecord {
        path: path.into(),
        content_hash: "h".into(),
        language: Language::Unknown,
        size: 1,
        modified_at: 0,
        indexed_at: 0,
        node_count: 1,
        errors: None,
    }
}

#[tokio::test]
async fn doc_extensions_come_from_the_last_dot_of_the_file_name() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("ax.db")).await.unwrap();
    let q = QueryBuilder::new(db.pool().clone());
    let paths = [
        "docs/v1.2/guide.md",
        "docs/specs/0.1-fixes.md",
        "docs/plan.draft.json",
        "README.MD",
        "docs/.hidden/notes.txt",
        "LICENSE",
        "docs/v1.2/Makefile",
    ];
    for (i, p) in paths.iter().enumerate() {
        q.upsert_file(&file(p)).await.unwrap();
        q.upsert_nodes(&[doc(&format!("d{i}"), p)]).await.unwrap();
    }
    let mut got: Vec<(String, i64)> = q
        .count_doc_extensions()
        .await
        .unwrap()
        .into_iter()
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            ("(no ext)".to_string(), 2),
            ("json".to_string(), 1),
            ("md".to_string(), 3),
            ("txt".to_string(), 1),
        ]
    );
}

#[tokio::test]
async fn clear_all_removes_everything_or_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("ax.db")).await.unwrap();
    let q = QueryBuilder::new(db.pool().clone());
    q.upsert_file(&file("docs/a.md")).await.unwrap();
    q.upsert_nodes(&[doc("d", "docs/a.md")]).await.unwrap();
    // Make the fourth DELETE (files) fail after nodes were deleted.
    sqlx::query(
        "CREATE TRIGGER refuse_files_delete BEFORE DELETE ON files
         BEGIN SELECT RAISE(ABORT, 'refused'); END",
    )
    .execute(db.pool())
    .await
    .unwrap();
    assert!(q.clear_all().await.is_err());
    let nodes: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM nodes")
        .fetch_one(db.pool())
        .await
        .unwrap();
    assert_eq!(
        nodes, 1,
        "a failed clear_all must roll the node delete back"
    );

    sqlx::query("DROP TRIGGER refuse_files_delete")
        .execute(db.pool())
        .await
        .unwrap();
    q.clear_all().await.unwrap();
    for table in [
        "nodes",
        "files",
        "edges",
        "unresolved_refs",
        "file_contents",
    ] {
        // Safe: `table` is one of the literal table names above.
        let n: i64 =
            sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}")))
                .fetch_one(db.pool())
                .await
                .unwrap();
        assert_eq!(n, 0, "{table}");
    }
}

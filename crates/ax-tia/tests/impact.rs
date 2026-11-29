//! Test-impact selection over a small stored graph.

use ax_db::queries::QueryBuilder;
use ax_db::Database;
use ax_tia::{affected_files_from_changes, find_impacted_tests, TiaOptions};
use ax_types::{Edge, EdgeKind, FileRecord, Language, Node, NodeKind};

fn node(id: &str, kind: NodeKind, name: &str, file: &str) -> Node {
    Node {
        id: id.into(),
        kind,
        name: name.into(),
        qualified_name: format!("{file}::{name}"),
        file_path: file.into(),
        language: Language::Rust,
        start_line: 1,
        end_line: 3,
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

fn edge(source: &str, target: &str, kind: EdgeKind) -> Edge {
    Edge {
        source: source.into(),
        target: target.into(),
        kind,
        metadata: None,
        line: None,
        column: None,
        provenance: None,
        confidence: None,
    }
}

async fn graph(root: &std::path::Path, nodes: &[Node], edges: &[Edge]) -> sqlx::SqlitePool {
    let db = Database::open(&root.join("ax.db")).await.unwrap();
    let q = QueryBuilder::new(db.pool().clone());
    let mut files: Vec<&str> = nodes.iter().map(|n| n.file_path.as_str()).collect();
    files.sort();
    files.dedup();
    for f in files {
        q.upsert_file(&FileRecord {
            path: f.into(),
            content_hash: "h".into(),
            language: Language::Rust,
            size: 1,
            modified_at: 0,
            indexed_at: 0,
            node_count: 1,
            errors: None,
        })
        .await
        .unwrap();
    }
    q.upsert_nodes(nodes).await.unwrap();
    q.upsert_edges(edges).await.unwrap();
    db.pool().clone()
}

fn names(r: &ax_tia::TiaResult) -> Vec<String> {
    let mut v: Vec<String> = r.tests.iter().map(|t| t.name.clone()).collect();
    v.sort();
    v
}

#[tokio::test]
async fn an_edited_test_file_selects_its_own_tests() {
    let dir = tempfile::tempdir().unwrap();
    let pool = graph(
        dir.path(),
        &[
            node("lib", NodeKind::Function, "add", "src/lib.rs"),
            node("t1", NodeKind::Function, "adds_two", "tests/math.rs"),
            node("t2", NodeKind::Function, "adds_zero", "tests/math.rs"),
        ],
        &[edge("t1", "lib", EdgeKind::Calls)],
    )
    .await;
    let r = affected_files_from_changes(&pool, &["tests/math.rs".into()], &TiaOptions::default())
        .await
        .unwrap();
    assert_eq!(names(&r), vec!["adds_two", "adds_zero"]);
    assert_eq!(r.test_files, vec!["tests/math.rs".to_string()]);
}

#[tokio::test]
async fn a_changed_constant_selects_the_tests_that_use_it() {
    let dir = tempfile::tempdir().unwrap();
    let pool = graph(
        dir.path(),
        &[
            node("limit", NodeKind::Constant, "LIMIT", "src/config.rs"),
            node("t", NodeKind::Function, "respects_limit", "tests/config.rs"),
        ],
        &[edge("t", "limit", EdgeKind::References)],
    )
    .await;
    let r = affected_files_from_changes(&pool, &["src/config.rs".into()], &TiaOptions::default())
        .await
        .unwrap();
    assert_eq!(names(&r), vec!["respects_limit"]);
}

#[tokio::test]
async fn shared_callers_are_reported_once_and_depth_counts_from_the_nearest_change() {
    let dir = tempfile::tempdir().unwrap();
    // a <- mid <- t_far ; b <- t_near ; t_near also calls a through mid.
    let pool = graph(
        dir.path(),
        &[
            node("a", NodeKind::Function, "a", "src/a.rs"),
            node("b", NodeKind::Function, "b", "src/b.rs"),
            node("mid", NodeKind::Function, "mid", "src/mid.rs"),
            node("t_far", NodeKind::Test, "far", "tests/t.rs"),
            node("t_near", NodeKind::Test, "near", "tests/t.rs"),
        ],
        &[
            edge("mid", "a", EdgeKind::Calls),
            edge("t_far", "mid", EdgeKind::Calls),
            edge("t_near", "b", EdgeKind::Calls),
            edge("t_near", "mid", EdgeKind::Calls),
        ],
    )
    .await;
    let opts = TiaOptions::default().with_depth(1);
    let r = find_impacted_tests(&pool, &["a".into(), "b".into()], &opts)
        .await
        .unwrap();
    assert_eq!(names(&r), vec!["near"]);
    let opts = TiaOptions::default().with_depth(2);
    let r = find_impacted_tests(&pool, &["a".into(), "b".into()], &opts)
        .await
        .unwrap();
    assert_eq!(names(&r), vec!["far", "near"]);
    assert_eq!(r.dirty_node_count, 2);
}

#[tokio::test]
async fn an_edited_test_file_without_symbols_is_still_reported() {
    let dir = tempfile::tempdir().unwrap();
    let pool = graph(
        dir.path(),
        &[node("lib", NodeKind::Function, "add", "src/lib.ts")],
        &[],
    )
    .await;
    let r = affected_files_from_changes(&pool, &["web/app.spec.ts".into()], &TiaOptions::default())
        .await
        .unwrap();
    assert_eq!(r.test_files, vec!["web/app.spec.ts".to_string()]);
}

#[tokio::test]
async fn without_test_files_an_edited_test_file_reports_only_its_tests() {
    let dir = tempfile::tempdir().unwrap();
    let pool = graph(
        dir.path(),
        &[
            node("setup", NodeKind::Function, "setup", "tests/common.rs"),
            node("t_own", NodeKind::Test, "own_case", "tests/common.rs"),
            node("t_other", NodeKind::Test, "other_case", "tests/other.rs"),
        ],
        &[
            edge("t_own", "setup", EdgeKind::Calls),
            edge("t_other", "setup", EdgeKind::Calls),
        ],
    )
    .await;
    let opts = TiaOptions {
        include_test_files: false,
        ..TiaOptions::default()
    };
    let r = affected_files_from_changes(&pool, &["tests/common.rs".into()], &opts)
        .await
        .unwrap();
    // The helper is no test, but callers of it are still found.
    assert_eq!(names(&r), vec!["other_case", "own_case"]);
}

//! The global name fallback must not pass off a guess as an exact match.

use ax_db::queries::QueryBuilder;
use ax_db::Database;
use ax_resolution::name_matcher::NameMatcher;
use ax_resolution::types::{ResolvedBy, UnresolvedRef};
use ax_types::{FileRecord, Language, Node, NodeKind, ReferenceKind};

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

fn file(path: &str) -> FileRecord {
    FileRecord {
        path: path.into(),
        content_hash: "h".into(),
        language: Language::Rust,
        size: 1,
        modified_at: 0,
        indexed_at: 0,
        node_count: 1,
        errors: None,
    }
}

async fn db_with(root: &std::path::Path, nodes: &[Node]) -> QueryBuilder {
    let db = Database::open(&root.join("ax.db")).await.unwrap();
    let q = QueryBuilder::new(db.pool().clone());
    let mut paths: Vec<&str> = nodes.iter().map(|n| n.file_path.as_str()).collect();
    paths.push("src/caller.rs");
    paths.sort();
    paths.dedup();
    for p in paths {
        q.upsert_file(&file(p)).await.unwrap();
    }
    q.upsert_nodes(nodes).await.unwrap();
    q
}

fn call(name: &str, from_file: &str, kind: ReferenceKind) -> UnresolvedRef {
    UnresolvedRef {
        from_node_id: "caller".into(),
        reference_name: name.into(),
        reference_kind: kind,
        line: 2,
        column: 4,
        file_path: from_file.into(),
        language: Language::Rust,
        candidates: None,
    }
}

#[tokio::test]
async fn a_call_never_resolves_to_a_doc_or_route_node() {
    let dir = tempfile::tempdir().unwrap();
    let q = db_with(
        dir.path(),
        &[
            node("doc", NodeKind::Doc, "run", "docs/run.md"),
            node("route", NodeKind::Route, "run", "src/routes.rs"),
        ],
    )
    .await;
    let mut m = NameMatcher::new();
    let got = m
        .resolve_ref(&q, &call("run", "src/caller.rs", ReferenceKind::Calls))
        .await;
    assert!(got.is_none(), "a call resolved to {got:?}");
}

#[tokio::test]
async fn one_compatible_candidate_is_an_exact_match() {
    let dir = tempfile::tempdir().unwrap();
    let q = db_with(
        dir.path(),
        &[
            node("doc", NodeKind::Doc, "run", "docs/run.md"),
            node("fn", NodeKind::Function, "run", "src/other.rs"),
        ],
    )
    .await;
    let mut m = NameMatcher::new();
    let got = m
        .resolve_ref(&q, &call("run", "src/caller.rs", ReferenceKind::Calls))
        .await
        .expect("resolved");
    assert_eq!(got.target_node_id, "fn");
    assert_eq!(got.resolved_by, ResolvedBy::ExactMatch);
    assert_eq!(got.confidence, 1.0);
}

#[tokio::test]
async fn several_candidates_make_a_fuzzy_low_confidence_match() {
    let dir = tempfile::tempdir().unwrap();
    let q = db_with(
        dir.path(),
        &[
            node("a", NodeKind::Function, "new", "crates/a/src/lib.rs"),
            node("b", NodeKind::Function, "new", "crates/b/src/lib.rs"),
        ],
    )
    .await;
    let mut m = NameMatcher::new();
    let got = m
        .resolve_ref(&q, &call("new", "src/caller.rs", ReferenceKind::Calls))
        .await
        .expect("resolved");
    assert_eq!(got.resolved_by, ResolvedBy::Fuzzy);
    assert!(got.confidence < 1.0, "confidence {}", got.confidence);
}

#[tokio::test]
async fn the_nearest_directory_wins_over_a_far_candidate() {
    let dir = tempfile::tempdir().unwrap();
    let q = db_with(
        dir.path(),
        &[
            node("far", NodeKind::Function, "helper", "crates/a/src/lib.rs"),
            node("near", NodeKind::Function, "helper", "crates/b/src/util.rs"),
        ],
    )
    .await;
    let mut m = NameMatcher::new();
    let got = m
        .resolve_ref(
            &q,
            &call("helper", "crates/b/src/main.rs", ReferenceKind::Calls),
        )
        .await
        .expect("resolved");
    assert_eq!(got.target_node_id, "near");
    assert_eq!(got.resolved_by, ResolvedBy::ExactMatch);
}

#[tokio::test]
async fn too_many_candidates_stay_unresolved() {
    let dir = tempfile::tempdir().unwrap();
    let nodes: Vec<Node> = (0..40)
        .map(|i| {
            node(
                &format!("n{i}"),
                NodeKind::Method,
                "new",
                &format!("crates/c{i}/src/lib.rs"),
            )
        })
        .collect();
    let q = db_with(dir.path(), &nodes).await;
    let mut m = NameMatcher::new();
    let got = m
        .resolve_ref(&q, &call("new", "src/caller.rs", ReferenceKind::Calls))
        .await;
    assert!(got.is_none(), "picked {got:?} out of 40 candidates");
}

#[tokio::test]
async fn extends_only_targets_type_like_nodes() {
    let dir = tempfile::tempdir().unwrap();
    let q = db_with(
        dir.path(),
        &[
            node("fn", NodeKind::Function, "Base", "src/a.rs"),
            node("cls", NodeKind::Class, "Base", "src/b.rs"),
        ],
    )
    .await;
    let mut m = NameMatcher::new();
    let got = m
        .resolve_ref(&q, &call("Base", "lib/caller.rs", ReferenceKind::Extends))
        .await
        .expect("resolved");
    assert_eq!(got.target_node_id, "cls");
}

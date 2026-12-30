use ax_db::queries::QueryBuilder;
use ax_db::Database;
use ax_types::{Language, Node, NodeKind, SearchOptions};

fn node(id: &str, kind: NodeKind, name: &str, file: &str, language: Language) -> Node {
    Node {
        id: id.to_string(),
        kind,
        name: name.to_string(),
        qualified_name: name.to_string(),
        file_path: file.to_string(),
        language,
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

#[tokio::test]
async fn exact_name_supplement_respects_kind_language_and_path_filters() {
    let root = tempfile::tempdir().unwrap();
    let db = Database::open(&root.path().join("ax.db")).await.unwrap();
    let q = QueryBuilder::new(db.pool().clone());
    q.upsert_nodes(&[
        node(
            "f-runner",
            NodeKind::Function,
            "runner",
            "src/lib.rs",
            Language::Rust,
        ),
        node(
            "f-run",
            NodeKind::Function,
            "run",
            "src/main.rs",
            Language::Rust,
        ),
        node(
            "s-run",
            NodeKind::Struct,
            "run",
            "src/types.rs",
            Language::Rust,
        ),
        node(
            "t-run",
            NodeKind::Function,
            "run",
            "tests/it.rs",
            Language::Rust,
        ),
        node(
            "py-run",
            NodeKind::Function,
            "run",
            "src/run.py",
            Language::Python,
        ),
    ])
    .await
    .unwrap();

    let opts = SearchOptions {
        kinds: Some(vec![NodeKind::Function]),
        languages: Some(vec![Language::Rust]),
        exclude_patterns: Some(vec!["tests/".to_string()]),
        limit: Some(20),
        ..Default::default()
    };
    let results = q.search_nodes("run", &opts).await.unwrap();
    let ids: Vec<&str> = results.iter().map(|r| r.node.id.as_str()).collect();
    assert!(ids.contains(&"f-run"), "{ids:?}");
    assert!(ids.contains(&"f-runner"), "{ids:?}");
    for excluded in ["s-run", "t-run", "py-run"] {
        assert!(!ids.contains(&excluded), "{excluded} leaked: {ids:?}");
    }

    let only_src = SearchOptions {
        include_patterns: Some(vec!["src/lib.rs".to_string()]),
        limit: Some(20),
        ..Default::default()
    };
    let results = q.search_nodes("runner run", &only_src).await.unwrap();
    assert!(
        results.iter().all(|r| r.node.file_path == "src/lib.rs"),
        "{:?}",
        results.iter().map(|r| &r.node.id).collect::<Vec<_>>()
    );
    db.close().await;
}

/// Path filters run in SQL, before LIMIT: a match outside the first page of
/// unfiltered rows is still found.
#[tokio::test]
async fn path_filters_apply_before_the_limit() {
    let root = tempfile::tempdir().unwrap();
    let db = Database::open(&root.path().join("ax.db")).await.unwrap();
    let q = QueryBuilder::new(db.pool().clone());
    let mut nodes: Vec<Node> = (0..300)
        .map(|i| {
            node(
                &format!("n{i}"),
                NodeKind::Function,
                "run",
                &format!("crates/other{i}/src/lib.rs"),
                Language::Rust,
            )
        })
        .collect();
    nodes.push(node(
        "wanted",
        NodeKind::Function,
        "run",
        "crates/ax-db/src/lib.rs",
        Language::Rust,
    ));
    q.upsert_nodes(&nodes).await.unwrap();

    for query in ["run", ""] {
        let opts = SearchOptions {
            include_patterns: Some(vec!["crates/ax-db/".to_string()]),
            limit: Some(5),
            ..Default::default()
        };
        let got = q.search_nodes(query, &opts).await.unwrap();
        let ids: Vec<&str> = got.iter().map(|r| r.node.id.as_str()).collect();
        assert_eq!(ids, vec!["wanted"], "query {query:?}");
    }

    let opts = SearchOptions {
        exclude_patterns: Some(vec!["crates/other".to_string()]),
        limit: Some(5),
        ..Default::default()
    };
    let got = q.search_nodes("", &opts).await.unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].node.id, "wanted");
}

fn names(found: &[ax_types::SearchResult], kind: NodeKind) -> Vec<&str> {
    let nodes = found.iter().map(|r| &r.node).filter(|n| n.kind == kind);
    nodes.map(|n| n.file_path.as_str()).collect()
}

/// A C# namespace that `files` files add to, each with one class.
async fn billing(q: &QueryBuilder, files: usize) {
    let mut nodes = Vec::new();
    for i in 0..files {
        let file = format!("src/Billing/File{i}.cs");
        let class = format!("Class{i}");
        for (kind, name) in [
            (NodeKind::Module, "Shop.Billing"),
            (NodeKind::Class, &class),
        ] {
            let mut node = node(
                &format!("{file}::{name}"),
                kind,
                name,
                &file,
                Language::Csharp,
            );
            node.qualified_name = node.id.clone();
            nodes.push(node);
        }
    }
    q.upsert_nodes(&nodes).await.unwrap();
}

/// Every file opens the namespace again. The parts would fill the first page and the rows that
/// are ranked for it.
#[tokio::test]
async fn a_namespace_of_many_files_is_one_hit_among_the_code_in_it() {
    let root = tempfile::tempdir().unwrap();
    let db = Database::open(&root.path().join("ax.db")).await.unwrap();
    let q = QueryBuilder::new(db.pool().clone());
    billing(&q, 150).await;

    // In words, as part of a word (no full-text match), and by its exact name.
    for (query, hits) in [("billing", 10), ("illin", 10), ("Shop.Billing", 1)] {
        let found = q.search_nodes(query, &limit(10)).await.unwrap();
        assert_eq!(found.len(), hits, "{query}");
        assert_eq!(
            names(&found, NodeKind::Module),
            ["src/Billing/File0.cs"],
            "{query}: the shortest path"
        );
    }

    // The part is one of the files that the search is limited to.
    let some_files = SearchOptions {
        include_patterns: Some(vec!["File14".into()]),
        exclude_patterns: Some(vec!["File14.".into()]),
        ..limit(50)
    };
    let found = q.search_nodes("billing", &some_files).await.unwrap();
    assert_eq!(names(&found, NodeKind::Module), ["src/Billing/File140.cs"]);
    assert_eq!(names(&found, NodeKind::Class).len(), 10);

    // Asked for by kind, every file's part is there.
    let by_kind = SearchOptions {
        kinds: Some(vec![NodeKind::Module]),
        ..limit(200)
    };
    let found = q.search_nodes("billing", &by_kind).await.unwrap();
    assert_eq!(names(&found, NodeKind::Module).len(), 150);
    db.close().await;
}

/// Ruby modules with one name are often different code, such as every `ClassMethods` of a project.
#[tokio::test]
async fn a_name_in_three_files_is_one_cpp_namespace_but_three_ruby_modules() {
    let files = ["lib/tax", "app/order", "app/refund"];
    for (kind, language, hits) in [
        (NodeKind::Namespace, Language::Cpp, 1),
        (NodeKind::Module, Language::Ruby, 3),
    ] {
        let root = tempfile::tempdir().unwrap();
        let db = Database::open(&root.path().join("ax.db")).await.unwrap();
        let q = QueryBuilder::new(db.pool().clone());
        q.upsert_nodes(&files.map(|f| node(f, kind, "ClassMethods", f, language)))
            .await
            .unwrap();
        let found = q.search_nodes("ClassMethods", &limit(10)).await.unwrap();
        assert_eq!(names(&found, kind), files[..hits], "{language:?}");
        db.close().await;
    }
}

/// Only the first rows of the full-text search are scored, and it puts long doc comments last.
#[tokio::test]
async fn a_documented_symbol_is_the_first_hit_for_its_name() {
    let root = tempfile::tempdir().unwrap();
    let db = Database::open(&root.path().join("ax.db")).await.unwrap();
    let q = QueryBuilder::new(db.pool().clone());
    let class = |name: &str| node(name, NodeKind::Class, name, "src/All.cs", Language::Csharp);
    let mut nodes: Vec<Node> = (0..150).map(|i| class(&format!("Pipeline{i}"))).collect();
    let mut documented = class("Pipeline");
    documented.docstring = Some("Runs a callback through its strategies, in their order.".into());
    nodes.push(documented);
    q.upsert_nodes(&nodes).await.unwrap();

    for query in ["Pipeline", " pipeline "] {
        let found = q.search_nodes(query, &limit(1)).await.unwrap();
        assert_eq!(found[0].node.name, "Pipeline", "{query:?}");
    }
    db.close().await;
}

/// `ax callers`, `ax impact` and others look up one symbol: the first hit.
#[tokio::test]
async fn code_comes_before_a_namespace_with_the_same_name() {
    let root = tempfile::tempdir().unwrap();
    let db = Database::open(&root.path().join("ax.db")).await.unwrap();
    let q = QueryBuilder::new(db.pool().clone());
    let file = "samples/Chaos/Program.cs";
    q.upsert_nodes(&[
        node("ns", NodeKind::Module, "Chaos", file, Language::Csharp),
        node(
            "class",
            NodeKind::Class,
            "Chaos",
            "src/Chaos.Index.cs",
            Language::Csharp,
        ),
    ])
    .await
    .unwrap();
    let found = q.search_nodes("chaos", &limit(1)).await.unwrap();
    assert_eq!(found[0].node.id, "class");
    db.close().await;
}

fn limit(limit: u32) -> SearchOptions {
    SearchOptions {
        limit: Some(limit),
        ..Default::default()
    }
}

//! Reverse BFS from changed symbols to test nodes.

use std::collections::{HashMap, HashSet};

use ax_db::queries::QueryBuilder;
use ax_types::{EdgeKind, Node, NodeKind};
use sqlx::SqlitePool;

use crate::options::{is_test_path, TiaOptions};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ImpactedTest {
    pub id: String,
    pub name: String,
    pub file_path: String,
    pub qualified_name: String,
    pub runner_hint: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TiaResult {
    pub tests: Vec<ImpactedTest>,
    pub test_files: Vec<String>,
    pub dirty_node_count: usize,
}

/// Edges a change propagates along, followed backwards from the change.
const IMPACT_EDGES: [EdgeKind; 7] = [
    EdgeKind::Covers,
    EdgeKind::Calls,
    EdgeKind::Imports,
    EdgeKind::References,
    EdgeKind::Instantiates,
    EdgeKind::Extends,
    EdgeKind::Implements,
];

/// Stop growing the reachable set past this many nodes.
const MAX_REACHED: usize = 50_000;

pub async fn find_impacted_tests(
    pool: &SqlitePool,
    dirty_node_ids: &[String],
    opts: &TiaOptions,
) -> Result<TiaResult, ax_utils::errors::AxError> {
    find_impacted_tests_with(pool, dirty_node_ids, Vec::new(), Vec::new(), opts).await
}

/// One multi-source reverse BFS from all dirty nodes with a shared visited
/// set, so overlapping callers are expanded once and depth counts from the
/// nearest change. `direct_tests` and `direct_files` (edited test files and
/// their tests) are reported as they are.
async fn find_impacted_tests_with(
    pool: &SqlitePool,
    dirty_node_ids: &[String],
    direct_tests: Vec<Node>,
    direct_files: Vec<String>,
    opts: &TiaOptions,
) -> Result<TiaResult, ax_utils::errors::AxError> {
    let queries = QueryBuilder::new(pool.clone());

    let mut tests: HashMap<String, Node> = HashMap::new();
    let mut test_files: HashSet<String> = direct_files.into_iter().collect();
    for node in direct_tests {
        test_files.insert(node.file_path.clone());
        tests.insert(node.id.clone(), node);
    }

    let mut visited: HashSet<String> = dirty_node_ids.iter().cloned().collect();
    let mut frontier: Vec<String> = visited.iter().cloned().collect();
    let mut depth = 0;
    while !frontier.is_empty() && depth < opts.depth && visited.len() < MAX_REACHED {
        depth += 1;
        let mut next_ids = Vec::new();
        for id in &frontier {
            for e in queries.get_incoming_edges(id).await? {
                if IMPACT_EDGES.contains(&e.kind) && visited.insert(e.source.clone()) {
                    next_ids.push(e.source);
                }
            }
        }
        // Every reached node is loaded once, in one batch per level.
        let reached = queries.get_nodes_by_ids(&next_ids).await?;
        for node in &reached {
            if node.kind == NodeKind::Test {
                test_files.insert(node.file_path.clone());
                tests.insert(node.id.clone(), node.clone());
            } else if opts.include_test_files && is_test_path(&node.file_path, &opts.filter) {
                test_files.insert(node.file_path.clone());
                if matches!(node.kind, NodeKind::Function | NodeKind::Method) {
                    tests.insert(node.id.clone(), node.clone());
                }
            }
        }
        frontier = next_ids;
    }

    let mut tests: Vec<ImpactedTest> = tests
        .into_values()
        .filter(|node| {
            opts.filter
                .as_ref()
                .is_none_or(|g| g.is_match(&node.file_path))
        })
        .map(|node| ImpactedTest {
            runner_hint: runner_hint_for(&node),
            id: node.id,
            name: node.name,
            file_path: node.file_path,
            qualified_name: node.qualified_name,
        })
        .collect();
    tests.sort_by(|a, b| a.qualified_name.cmp(&b.qualified_name));

    let mut files: Vec<String> = test_files.into_iter().collect();
    files.sort();

    Ok(TiaResult {
        tests,
        test_files: files,
        dirty_node_count: dirty_node_ids.len(),
    })
}

/// Node kinds whose change can break a test that uses them.
fn is_dirty_kind(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::Function
            | NodeKind::Method
            | NodeKind::Class
            | NodeKind::Struct
            | NodeKind::Trait
            | NodeKind::Interface
            | NodeKind::Enum
            | NodeKind::TypeAlias
            | NodeKind::Constant
            | NodeKind::Variable
            | NodeKind::Component
    )
}

pub async fn affected_files_from_changes(
    pool: &SqlitePool,
    changed_files: &[String],
    opts: &TiaOptions,
) -> Result<TiaResult, ax_utils::errors::AxError> {
    let queries = QueryBuilder::new(pool.clone());
    let mut dirty_ids = Vec::new();
    let mut direct_tests = Vec::new();
    let mut direct_files = Vec::new();

    for path in changed_files {
        let nodes = queries.get_nodes_by_file(path).await?;
        if is_test_path(path, &opts.filter) {
            // An edited test file selects its own tests, and helpers in it
            // still reach the tests in other files that call them. Like the
            // graph walk, a plain function counts as a test only when
            // `include_test_files` is set.
            direct_files.push(path.clone());
            for node in nodes {
                let helper = matches!(node.kind, NodeKind::Function | NodeKind::Method);
                if node.kind == NodeKind::Test || helper {
                    dirty_ids.push(node.id.clone());
                }
                if node.kind == NodeKind::Test || (helper && opts.include_test_files) {
                    direct_tests.push(node);
                }
            }
            continue;
        }
        for node in nodes {
            if is_dirty_kind(node.kind) {
                dirty_ids.push(node.id.clone());
            }
        }
    }

    find_impacted_tests_with(pool, &dirty_ids, direct_tests, direct_files, opts).await
}

/// `s` as one shell word: unchanged when it is plain, else single-quoted.
fn shell_quote(s: &str) -> String {
    let plain = !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-./:=@%+,".contains(c));
    if plain {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

/// A command that runs the test. Rust tests use a name filter, never
/// libtest's `--exact`: that needs the full module path (`mod::name`), which
/// the node does not carry reliably, and a wrong path runs zero tests. A
/// filter may run a few more tests but never none. An integration test
/// (`tests/<name>.rs`) also names its `--test` target.
fn runner_hint_for(node: &ax_types::Node) -> String {
    let path = &node.file_path;
    let name = shell_quote(&node.name);
    if path.ends_with(".rs") {
        match integration_test_target(path) {
            Some(target) => format!("cargo test --test {} {name}", shell_quote(target)),
            None => format!("cargo test {name}"),
        }
    } else if path.ends_with(".ts")
        || path.ends_with(".tsx")
        || path.ends_with(".js")
        || path.ends_with(".jsx")
    {
        // Prefer jest when the path looks like a Jest suite; otherwise Vitest.
        if path.contains("__tests__") || path.contains(".test.") || path.contains(".spec.") {
            format!("npx jest -t {name}")
        } else {
            format!("npx vitest run -t {name}")
        }
    } else if path.ends_with(".py") {
        format!("pytest -k {name}")
    } else if path.ends_with(".go") {
        format!("go test -run {name}")
    } else {
        node.name.clone()
    }
}

/// `math` for `tests/math.rs` or `crates/x/tests/math.rs`; `None` for unit
/// tests under `src/` and for helpers in `tests/<dir>/`.
fn integration_test_target(path: &str) -> Option<&str> {
    let (dir, file) = path.rsplit_once('/').unwrap_or(("", path));
    let in_tests = dir == "tests" || dir.ends_with("/tests");
    in_tests.then(|| file.strip_suffix(".rs")).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ax_types::Language;

    fn test_node(name: &str, file: &str) -> Node {
        Node {
            id: "id".into(),
            kind: NodeKind::Function,
            name: name.into(),
            qualified_name: format!("{file}::{name}"),
            file_path: file.into(),
            language: Language::Rust,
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

    #[test]
    fn rust_unit_test_hint_filters_by_name_without_exact() {
        let hint = runner_hint_for(&test_node(
            "parses_controller",
            "crates/ax-resolution/src/frameworks/laravel.rs",
        ));
        assert_eq!(hint, "cargo test parses_controller");
    }

    #[test]
    fn rust_integration_test_hint_names_the_target() {
        let hint = runner_hint_for(&test_node("adds_two", "crates/ax-tia/tests/impact.rs"));
        assert_eq!(hint, "cargo test --test impact adds_two");
    }

    #[test]
    fn rust_integration_test_in_a_mod_still_runs() {
        // `mod math { #[test] fn adds_two() }` has the libtest path
        // `math::adds_two`; `--exact adds_two` would run zero tests.
        let mut node = test_node("adds_two", "crates/ax-tia/tests/impact.rs");
        node.qualified_name = "crates/ax-tia/tests/impact.rs::math::adds_two".into();
        let hint = runner_hint_for(&node);
        assert!(!hint.contains("--exact"), "{hint}");
        assert_eq!(hint, "cargo test --test impact adds_two");
    }

    #[test]
    fn hints_quote_names_for_the_shell() {
        let hint = runner_hint_for(&test_node("it's $(rm) ok", "web/src/app.test.ts"));
        assert_eq!(hint, r"npx jest -t 'it'\''s $(rm) ok'");
        let hint = runner_hint_for(&test_node("test_parse", "python/test_parser.py"));
        assert_eq!(hint, "pytest -k test_parse");
    }
}

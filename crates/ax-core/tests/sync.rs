//! Integration tests for incremental sync on the Ax facade.

use std::path::Path;

use ax_core::Ax;
use ax_extraction::orchestrator::IndexOptions;
use ax_types::{NodeKind, SearchOptions};

/// Keep these tests off the developer's real `~/.ax/global.db`: every Ax
/// opened in this binary uses a per-process path that does not exist.
fn isolate_global_db() -> std::path::PathBuf {
    let path = std::env::temp_dir()
        .join(format!("ax-core-tests-{}", std::process::id()))
        .join("global.db");
    ax_core::override_global_db_path(Some(path.clone()));
    path
}

fn quiet_opts() -> IndexOptions {
    IndexOptions {
        quiet: true,
        ..Default::default()
    }
}

fn write(root: &Path, rel: &str, contents: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, contents).unwrap();
}

async fn init_project(root: &Path) -> Ax {
    isolate_global_db();
    write(
        root,
        "src/app.ts",
        "export function greet(name: string) { return `hi ${name}`; }\n",
    );
    write(
        root,
        "src/util.ts",
        "export function add(a: number, b: number) { return a + b; }\n",
    );
    let mut ax = Ax::init(root).await.unwrap();
    ax.index_all(quiet_opts(), None).await.unwrap();
    ax
}

#[tokio::test]
async fn sync_without_changes_indexes_nothing() {
    isolate_global_db();
    let dir = tempfile::tempdir().unwrap();
    let mut ax = init_project(dir.path()).await;

    let result = ax.sync(quiet_opts(), None).await.unwrap();
    assert_eq!(result.files_indexed, 0, "no files changed, nothing to sync");

    ax.destroy().await.unwrap();
}

/// A class and its constructor have one name, and every file opens its namespace again.
#[tokio::test]
async fn a_csharp_index_has_the_type_of_a_name_and_a_namespace_is_one_hit() {
    isolate_global_db();
    let dir = tempfile::tempdir().unwrap();
    for name in ["Invoice", "Order", "Refund"] {
        write(
            dir.path(),
            &format!("src/Billing/{name}.cs"),
            &format!(
                "namespace Shop.Billing;

public class {name}
{{
    public {name}(int id) {{ Store(id); }}
    void Store(int id) {{ }}
}}
"
            ),
        );
    }
    let mut ax = Ax::init(dir.path()).await.unwrap();
    ax.index_all(quiet_opts(), None).await.unwrap();

    let search = SearchOptions::default();
    let found = ax.search_nodes("billing", &search).await.unwrap();
    let mut symbols: Vec<(&str, &str, i32)> = found
        .iter()
        .map(|r| {
            (
                r.node.kind.as_str(),
                r.node.name.as_str(),
                r.node.start_line,
            )
        })
        .filter(|(kind, _, _)| *kind != "file")
        .collect();
    symbols.sort();
    assert_eq!(
        symbols,
        [
            ("class", "Invoice", 3),
            ("class", "Order", 3),
            ("class", "Refund", 3),
            ("method", "Store", 6),
            ("method", "Store", 6),
            ("method", "Store", 6),
            ("module", "Shop.Billing", 1),
        ]
    );
    let store = found.iter().find(|r| r.node.name == "Store").unwrap();
    let callers = ax.get_callers(&store.node.id, 1).await.unwrap();
    assert_eq!(callers.len(), 1);
    assert_eq!(callers[0].kind, NodeKind::Class, "the constructor's call");

    let parts = SearchOptions {
        kinds: Some(vec![NodeKind::Module]),
        ..Default::default()
    };
    assert_eq!(ax.search_nodes("billing", &parts).await.unwrap().len(), 3);
    ax.destroy().await.unwrap();
}

#[tokio::test]
async fn background_sync_reconciles_offline_edits_and_watches_live_edits() {
    isolate_global_db();
    let dir = tempfile::tempdir().unwrap();
    let mut ax = init_project(dir.path()).await;
    write(
        dir.path(),
        "src/app.ts",
        "export function offlineChange() { return 1; }\n",
    );
    let task = Ax::spawn_background_watch(dir.path().to_path_buf());
    for symbol in ["offlineChange", "liveChange"] {
        tokio::time::timeout(std::time::Duration::from_secs(20), async {
            loop {
                let hits = ax
                    .search_nodes(symbol, &ax_types::SearchOptions::default())
                    .await
                    .unwrap();
                if hits.iter().any(|r| r.node.name == symbol) {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        })
        .await
        .unwrap();
        if symbol == "offlineChange" {
            write(
                dir.path(),
                "src/app.ts",
                "export function liveChange() { return 2; }\n",
            );
        }
    }
    task.abort();
    let _ = task.await;
    ax.destroy().await.unwrap();
}

#[tokio::test]
async fn sync_reindexes_only_changed_file() {
    isolate_global_db();
    let dir = tempfile::tempdir().unwrap();
    let mut ax = init_project(dir.path()).await;

    write(
        dir.path(),
        "src/app.ts",
        "export function farewell(name: string) { return `bye ${name}`; }\n",
    );
    let result = ax.sync(quiet_opts(), None).await.unwrap();
    assert_eq!(result.files_indexed, 1, "only the modified file re-indexes");

    let hits = ax
        .search_nodes("farewell", &ax_types::SearchOptions::default())
        .await
        .unwrap();
    assert!(
        hits.iter().any(|r| r.node.name == "farewell"),
        "new symbol is searchable after sync"
    );

    ax.destroy().await.unwrap();
}

#[tokio::test]
async fn sync_skips_touched_file_with_same_content() {
    isolate_global_db();
    let dir = tempfile::tempdir().unwrap();
    let mut ax = init_project(dir.path()).await;

    // Rewrite identical bytes: mtime changes, content hash does not.
    let path = dir.path().join("src/app.ts");
    let contents = std::fs::read_to_string(&path).unwrap();
    // Sleep so the new mtime differs even on coarse filesystem clocks.
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    std::fs::write(&path, contents).unwrap();

    let result = ax.sync(quiet_opts(), None).await.unwrap();
    assert_eq!(
        result.files_indexed, 0,
        "identical content must not re-extract"
    );

    ax.destroy().await.unwrap();
}

#[tokio::test]
async fn sync_picks_up_new_and_deleted_files() {
    isolate_global_db();
    let dir = tempfile::tempdir().unwrap();
    let mut ax = init_project(dir.path()).await;

    write(
        dir.path(),
        "src/extra.ts",
        "export function extra() { return 42; }\n",
    );
    std::fs::remove_file(dir.path().join("src/util.ts")).unwrap();

    let result = ax.sync(quiet_opts(), None).await.unwrap();
    assert_eq!(result.files_indexed, 2, "one added + one removed");

    let hits = ax
        .search_nodes("add", &ax_types::SearchOptions::default())
        .await
        .unwrap();
    assert!(
        !hits.iter().any(|r| r.node.name == "add"),
        "symbols from deleted files are gone"
    );

    ax.destroy().await.unwrap();
}

#[tokio::test]
async fn sync_reindexes_everything_on_extractor_version_change() {
    isolate_global_db();
    let dir = tempfile::tempdir().unwrap();
    let mut ax = init_project(dir.path()).await;

    ax.queries()
        .set_metadata("extraction_version", "0-outdated")
        .await
        .unwrap();

    let result = ax.sync(quiet_opts(), None).await.unwrap();
    assert!(
        result.files_indexed >= 2,
        "stale extraction version forces a full reindex, got {}",
        result.files_indexed
    );

    let stored = ax
        .queries()
        .get_metadata("extraction_version")
        .await
        .unwrap();
    assert_eq!(
        stored.as_deref(),
        Some(ax_extraction::EXTRACTION_VERSION),
        "version metadata is refreshed after reindex"
    );

    ax.destroy().await.unwrap();
}

/// The records say what changed in the code. Another extractor lists other symbols in the same code.
#[tokio::test]
async fn an_upgrade_of_the_extractor_records_no_changed_symbols() {
    async fn records(ax: &Ax) -> Vec<String> {
        sqlx::query_scalar("SELECT title FROM memories WHERE kind = 'graph_diff' ORDER BY title")
            .fetch_all(ax.db_pool())
            .await
            .unwrap()
    }
    isolate_global_db();
    let dir = tempfile::tempdir().unwrap();
    let mut ax = init_project(dir.path()).await;

    // What an older one left: a symbol with another kind, and one that it did not list.
    for sql in [
        "UPDATE graph_symbol_state SET fingerprint = replace(fingerprint, 'greet|function', 'greet|method')
         WHERE fingerprint LIKE 'greet|function|%'",
        "DELETE FROM graph_symbol_state WHERE fingerprint LIKE 'add|function|%'",
    ] {
        let done = sqlx::query(sql).execute(ax.db_pool()).await.unwrap();
        assert_eq!(done.rows_affected(), 1, "{sql}");
    }
    ax.queries()
        .set_metadata("extraction_version", "0-outdated")
        .await
        .unwrap();
    ax.sync(quiet_opts(), None).await.unwrap();
    assert_eq!(records(&ax).await, Vec::<String>::new());

    // The next edit is recorded as before.
    write(
        dir.path(),
        "src/util.ts",
        "export function sum(a: number, b: number) { return a + b; }\n",
    );
    ax.sync(quiet_opts(), None).await.unwrap();
    assert_eq!(
        records(&ax).await,
        ["added function sum", "removed function add"]
    );
    ax.destroy().await.unwrap();
}

/// The watcher reads only the saved files. The others are still those of the older extractor.
#[tokio::test]
async fn an_outdated_index_stays_outdated_when_only_one_file_is_read_again() {
    isolate_global_db();
    let dir = tempfile::tempdir().unwrap();
    let mut ax = init_project(dir.path()).await;
    ax.queries()
        .set_metadata("extraction_version", "0-outdated")
        .await
        .unwrap();

    let saved = ["src/app.ts".to_string()];
    let one = ax
        .index_files(&saved, quiet_opts(), &mut None)
        .await
        .unwrap();
    assert_eq!(one.files_indexed, 1);
    let all = ax.sync(quiet_opts(), None).await.unwrap();
    assert!(
        all.files_indexed >= 2,
        "every file is read again, got {}",
        all.files_indexed
    );
    ax.destroy().await.unwrap();
}

#[tokio::test]
async fn sync_after_extractor_upgrade_drops_old_format_contract_ids() {
    isolate_global_db();
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "api/openapi.yaml",
        "openapi: 3.0.0\npaths:\n  /users:\n    get:\n      operationId: listUsers\n",
    );
    let mut ax = init_project(dir.path()).await;

    // What the previous extractor left: a stamp of the old version and a
    // contract id without the file in it.
    let old_id = "contract:openapi:GET:/users";
    ax.queries()
        .upsert_nodes(&[ax_types::Node {
            id: old_id.into(),
            kind: ax_types::NodeKind::Route,
            name: "GET /users".into(),
            qualified_name: old_id.into(),
            file_path: "api/openapi.yaml".into(),
            language: ax_types::Language::Unknown,
            start_line: 1,
            end_line: 1,
            start_column: 0,
            end_column: 0,
            docstring: None,
            signature: None,
            visibility: None,
            is_exported: Some(true),
            is_async: None,
            is_static: None,
            is_abstract: None,
            decorators: None,
            type_parameters: None,
            return_type: None,
            updated_at: 0,
        }])
        .await
        .unwrap();
    ax.queries()
        .set_metadata("extraction_version", "7")
        .await
        .unwrap();
    assert_ne!(ax_extraction::EXTRACTION_VERSION, "7");

    let result = ax.sync(quiet_opts(), None).await.unwrap();
    assert!(
        result.files_indexed >= 2,
        "an older extraction version forces a full reindex, got {}",
        result.files_indexed
    );
    let ids: Vec<String> =
        sqlx::query_scalar("SELECT id FROM nodes WHERE substr(id, 1, 9) = 'contract:'")
            .fetch_all(ax.db_pool())
            .await
            .unwrap();
    assert_eq!(
        ids,
        vec!["contract:openapi:api/openapi.yaml:GET:/users".to_string()],
        "only the current per-file contract id remains"
    );

    ax.destroy().await.unwrap();
}

#[tokio::test]
async fn sync_resolves_only_affected_files() {
    isolate_global_db();
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "src/alpha.ts",
        r#"
import { useState } from "react";
export function alpha() {
  console.log("a");
  useState(0);
  fetch("/api");
  JSON.parse("{}");
}
"#,
    );
    write(
        dir.path(),
        "src/beta.ts",
        r#"
import { useEffect } from "react";
export function beta() {
  console.log("b");
  useEffect(() => {});
  Math.random();
  Promise.resolve(1);
}
"#,
    );
    let mut ax = Ax::init(dir.path()).await.unwrap();
    ax.index_all(quiet_opts(), None).await.unwrap();

    let beta_before = ax
        .queries()
        .get_unresolved_refs_by_files(&["src/beta.ts".into()])
        .await
        .unwrap()
        .len();
    assert!(
        beta_before > 0,
        "beta.ts should have unresolved refs after full index"
    );

    write(
        dir.path(),
        "src/alpha.ts",
        r#"
import { useState } from "react";
export function alphaRenamed() {
  console.log("a2");
  useState(1);
  fetch("/api/v2");
  JSON.parse("[]");
}
"#,
    );
    ax.sync(quiet_opts(), None).await.unwrap();

    let beta_after = ax
        .queries()
        .get_unresolved_refs_by_files(&["src/beta.ts".into()])
        .await
        .unwrap()
        .len();
    assert_eq!(
        beta_after, beta_before,
        "unchanged file's unresolved backlog must not be reprocessed on incremental sync"
    );

    ax.destroy().await.unwrap();
}

#[tokio::test]
async fn index_names_each_maintenance_step() {
    isolate_global_db();
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "src/app.ts",
        "export function greet(name: string) { return name; }\n",
    );
    let mut ax = Ax::init(dir.path()).await.unwrap();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let capture = std::sync::Arc::clone(&seen);
    let progress = Box::new(move |event: ax_types::IndexProgress| {
        if event.phase == ax_types::IndexPhase::Optimizing {
            if let Some(label) = event.file_path {
                capture.lock().expect("progress").push(label);
            }
        }
    }) as Box<dyn FnMut(ax_types::IndexProgress) + Send>;
    ax.index_all(quiet_opts(), Some(progress)).await.unwrap();
    let labels = seen.lock().expect("progress").clone();
    assert_eq!(
        labels,
        vec![
            "markdown docs".to_string(),
            "contracts".to_string(),
            "SQLite maintenance".to_string(),
            "graph episodes".to_string(),
            "activity engrams".to_string(),
            "rename re-anchor".to_string(),
            "anchor flags".to_string(),
            "memory consolidation".to_string(),
            "memory re-embed".to_string(),
        ]
    );
    ax.destroy().await.unwrap();
}

#[tokio::test]
async fn incremental_index_keeps_project_wide_resolution_stats() {
    isolate_global_db();
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "src/app.ts",
        "export function greet() { console.log(\"hi\"); missingHelper(); }\n",
    );
    write(dir.path(), "src/util.ts", "export const ZERO = 0;\n");
    let mut ax = Ax::init(dir.path()).await.unwrap();
    ax.index_all(quiet_opts(), None).await.unwrap();
    let before = ax.get_stats().await.unwrap();
    assert!(
        before.resolution_total.unwrap_or(0) > 0,
        "full index records project-wide totals: {before:?}"
    );

    // A file with no references at all.
    write(dir.path(), "src/util.ts", "export const ONE = 1;\n");
    ax.index_files(&["src/util.ts".into()], quiet_opts(), &mut None)
        .await
        .unwrap();
    let after = ax.get_stats().await.unwrap();
    assert_eq!(after.resolution_total, before.resolution_total);
    assert_eq!(after.resolution_resolved, before.resolution_resolved);
    assert_eq!(after.resolution_unresolved, before.resolution_unresolved);

    ax.destroy().await.unwrap();
}

type Labels = std::sync::Arc<std::sync::Mutex<Vec<String>>>;
type Progress = Option<Box<dyn FnMut(ax_types::IndexProgress) + Send>>;

fn optimizing_labels() -> (Labels, Progress) {
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let capture = std::sync::Arc::clone(&seen);
    let progress = Box::new(move |event: ax_types::IndexProgress| {
        if event.phase == ax_types::IndexPhase::Optimizing {
            if let Some(label) = event.file_path {
                capture.lock().expect("progress").push(label);
            }
        }
    }) as Box<dyn FnMut(ax_types::IndexProgress) + Send>;
    (seen, Some(progress))
}

async fn doc_links_to(ax: &Ax, symbol: &str) -> Vec<String> {
    let hits = ax
        .search_nodes(symbol, &ax_types::SearchOptions::default())
        .await
        .unwrap();
    let mut sources = Vec::new();
    for hit in hits.iter().filter(|h| h.node.name == symbol) {
        for edge in ax.queries().get_incoming_edges(&hit.node.id).await.unwrap() {
            if edge.source.starts_with("doc:") {
                sources.push(edge.source);
            }
        }
    }
    sources
}

async fn docs_project(root: &Path) -> Ax {
    write(
        root,
        "src/app.ts",
        "export function greetUser(name: string) { return name; }\n",
    );
    write(
        root,
        "src/util.ts",
        "export function addNumbers(a: number, b: number) { return a + b; }\n",
    );
    write(root, "README.md", "# Demo\n\nCall `greetUser` to say hi.\n");
    let mut ax = Ax::init(root).await.unwrap();
    ax.index_all(quiet_opts(), None).await.unwrap();
    ax
}

#[tokio::test]
async fn scoped_index_of_a_code_file_skips_project_wide_passes() {
    isolate_global_db();
    let dir = tempfile::tempdir().unwrap();
    let mut ax = docs_project(dir.path()).await;
    write(
        dir.path(),
        "src/util.ts",
        "export function addNumbers(a: number, b: number) { return b + a; }\n",
    );
    let (seen, mut progress) = optimizing_labels();
    ax.index_files(&["src/util.ts".into()], quiet_opts(), &mut progress)
        .await
        .unwrap();
    let labels = seen.lock().expect("progress").clone();
    assert!(
        !labels
            .iter()
            .any(|l| l == "markdown docs" || l == "contracts"),
        "a code-only change must not rescan every doc and contract: {labels:?}"
    );
    assert!(
        labels.iter().any(|l| l == "SQLite optimize"),
        "a scoped run uses the light maintenance step: {labels:?}"
    );
    ax.destroy().await.unwrap();
}

#[tokio::test]
async fn doc_links_survive_a_scoped_reindex_of_the_code_file() {
    isolate_global_db();
    let dir = tempfile::tempdir().unwrap();
    let mut ax = docs_project(dir.path()).await;
    assert_eq!(doc_links_to(&ax, "greetUser").await, vec!["doc:README.md"]);

    write(
        dir.path(),
        "src/app.ts",
        "export function greetUser(name: string) { return `hi ${name}`; }\n",
    );
    ax.index_files(&["src/app.ts".into()], quiet_opts(), &mut None)
        .await
        .unwrap();
    assert_eq!(
        doc_links_to(&ax, "greetUser").await,
        vec!["doc:README.md"],
        "re-extracting the code file must keep the doc's link to it"
    );
    ax.destroy().await.unwrap();
}

#[tokio::test]
async fn scoped_index_of_a_doc_file_relinks_docs() {
    isolate_global_db();
    let dir = tempfile::tempdir().unwrap();
    let mut ax = docs_project(dir.path()).await;
    write(
        dir.path(),
        "README.md",
        "# Demo\n\nCall `addNumbers` to add.\n",
    );
    let (seen, mut progress) = optimizing_labels();
    ax.index_files(&["README.md".into()], quiet_opts(), &mut progress)
        .await
        .unwrap();
    assert!(seen
        .lock()
        .expect("progress")
        .iter()
        .any(|l| l == "markdown docs"));
    assert_eq!(doc_links_to(&ax, "addNumbers").await, vec!["doc:README.md"]);
    assert!(doc_links_to(&ax, "greetUser").await.is_empty());
    ax.destroy().await.unwrap();
}

async fn file_change_titles(ax: &Ax) -> Vec<String> {
    sqlx::query_scalar("SELECT title FROM memories WHERE kind = 'file_change' ORDER BY title")
        .fetch_all(ax.db_pool())
        .await
        .unwrap()
}

#[tokio::test]
async fn excluded_paths_write_no_file_change_memory() {
    isolate_global_db();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git/info")).unwrap();
    std::fs::write(root.join(".git/info/exclude"), ".claude/worktrees/\n").unwrap();
    write(root, ".gitignore", "/target-dev/\n");
    write(root, "web/.gitignore", "test-results/\n");
    let mut ax = init_project(root).await;
    let before = file_change_titles(&ax).await;

    let junk = [
        "target-dev/release/build/x/out.rs",
        "target/debug/build/y/lib.rs",
        "web/test-results/.playwright-artifacts-0/trace.ts",
        "site/node_modules/pkg/index.js",
        ".claude/worktrees/wt/src/app.ts",
    ];
    for rel in junk {
        write(root, rel, "export function junk() { return 0; }\n");
    }
    write(
        root,
        "src/app.ts",
        "export function edited() { return 3; }\n",
    );
    let mut paths: Vec<String> = junk.iter().map(|rel| rel.to_string()).collect();
    paths.push("src/app.ts".into());
    ax.index_files(&paths, quiet_opts(), &mut None)
        .await
        .unwrap();

    let after = file_change_titles(&ax).await;
    let new: Vec<&String> = after.iter().filter(|t| !before.contains(t)).collect();
    assert_eq!(
        new,
        vec!["changed src/app.ts"],
        "only the source edit is captured"
    );

    ax.destroy().await.unwrap();
}

/// A sync that waits for `.ax/ax.lock` must not block the runtime thread:
/// on a single-threaded runtime other tasks keep running meanwhile.
#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn waiting_for_the_index_lock_does_not_block_the_runtime() {
    isolate_global_db();
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    let dir = tempfile::tempdir().unwrap();
    let mut ax = init_project(dir.path()).await;
    write(
        dir.path(),
        "src/util.ts",
        "export function sub() { return 0; }\n",
    );

    let mut holder = ax_utils::file_lock::FileLock::new(&dir.path().join(".ax"));
    holder.acquire().unwrap();
    let releaser = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(500));
        drop(holder);
    });
    let ticks = Arc::new(AtomicUsize::new(0));
    let t = ticks.clone();
    let ticker = tokio::spawn(async move {
        loop {
            t.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    let result = ax.sync(quiet_opts(), None).await.unwrap();
    ticker.abort();
    releaser.join().unwrap();
    assert_eq!(result.files_indexed, 1);
    assert!(
        ticks.load(Ordering::SeqCst) >= 10,
        "runtime blocked while waiting for the lock: {} ticks",
        ticks.load(Ordering::SeqCst)
    );
    ax.destroy().await.unwrap();
}

#[tokio::test]
async fn ax_uses_the_overridden_global_db_and_never_the_users() {
    let global = isolate_global_db();
    let dir = tempfile::tempdir().unwrap();
    let mut ax = init_project(dir.path()).await;
    assert_eq!(ax.global_db_path(), Some(global.as_path()));
    let report = ax.dedup_policy(true).await;
    assert_eq!(
        report.skipped,
        Some(format!("no global.db at {}", global.display()))
    );
    ax.destroy().await.unwrap();
}

/// F-019: a scoped sync runs the project-wide contract pass only when a touched
/// file is a contract now or was one, not for every JSON or YAML file.
#[tokio::test]
async fn a_scoped_sync_runs_the_contract_pass_only_for_contract_files() {
    isolate_global_db();
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "api/openapi.yaml",
        "openapi: 3.0.0\npaths:\n  /users:\n    get:\n      operationId: listUsers\n",
    );
    write(dir.path(), "package.json", "{\"name\": \"demo\"}\n");
    write(dir.path(), "data/item.yml", "---\nID: one\n");
    let mut ax = init_project(dir.path()).await;

    async fn stages(ax: &mut Ax) -> Vec<String> {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let capture = std::sync::Arc::clone(&seen);
        let progress = Box::new(move |event: ax_types::IndexProgress| {
            if event.phase == ax_types::IndexPhase::Optimizing {
                if let Some(label) = event.file_path {
                    capture.lock().expect("progress").push(label);
                }
            }
        }) as Box<dyn FnMut(ax_types::IndexProgress) + Send>;
        ax.sync(quiet_opts(), Some(progress)).await.unwrap();
        let labels = seen.lock().expect("progress").clone();
        labels
    }
    async fn contract_ids(ax: &Ax) -> Vec<String> {
        sqlx::query_scalar("SELECT id FROM nodes WHERE substr(id, 1, 9) = 'contract:' ORDER BY id")
            .fetch_all(ax.db_pool())
            .await
            .unwrap()
    }
    assert_eq!(
        contract_ids(&ax).await,
        vec!["contract:openapi:api/openapi.yaml:GET:/users".to_string()]
    );

    // Data files that are not contracts: no project-wide scan.
    write(
        dir.path(),
        "package.json",
        "{\"name\": \"demo\", \"version\": \"2\"}\n",
    );
    write(dir.path(), "data/item.yml", "---\nID: two\nName: changed\n");
    let labels = stages(&mut ax).await;
    assert!(!labels.is_empty(), "the sync saw the change");
    assert!(
        !labels.iter().any(|l| l == "contracts"),
        "no contract pass for package.json or a data file: {labels:?}"
    );

    // A contract changed: the pass runs and picks up the new operation.
    write(
        dir.path(),
        "api/openapi.yaml",
        "openapi: 3.0.0\npaths:\n  /users:\n    get:\n      operationId: listUsers\n  /teams:\n    get:\n      operationId: listTeams\n",
    );
    let labels = stages(&mut ax).await;
    assert!(labels.iter().any(|l| l == "contracts"), "{labels:?}");
    assert_eq!(contract_ids(&ax).await.len(), 2);

    // A contract edited into something else: its operations go away.
    write(
        dir.path(),
        "api/openapi.yaml",
        "kind: ConfigMap\nname: no-longer-an-api\n",
    );
    stages(&mut ax).await;
    assert!(
        contract_ids(&ax).await.is_empty(),
        "{:?}",
        contract_ids(&ax).await
    );

    ax.destroy().await.unwrap();
}

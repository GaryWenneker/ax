//! `.git` internals and ignored paths never reach the index, whatever the route.
//!
//! The full scan prunes `.git` by name. `index_files` takes paths from callers
//! that did not run the scan (the file watcher above all), so it has to apply
//! the same rules itself; an old watcher once fed it every write git made, and
//! each one became a `files` row with language `unknown` and 0 symbols.
//!
//! Run: cargo test -p ax-extraction --test git_internals_never_indexed

use ax_db::queries::QueryBuilder;
use ax_db::Database;
use ax_extraction::orchestrator::{ExtractionOrchestrator, IndexOptions};
use ax_types::{FileRecord, Language};

struct Fixture {
    root: std::path::PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "ax-git-internals-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&root).expect("create fixture dir");
        Self { root }
    }

    fn write(&self, rel: &str, body: &str) {
        let path = self.root.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent");
        }
        std::fs::write(path, body).expect("write fixture file");
    }

    async fn open(&self) -> (Database, QueryBuilder, ExtractionOrchestrator) {
        // Outside the project tree, like a real `.ax` would be skipped anyway.
        let db = Database::open(&self.root.with_extension("db"))
            .await
            .expect("open db");
        let queries = QueryBuilder::new(db.pool().clone());
        let orchestrator = ExtractionOrchestrator::new(self.root.clone());
        (db, queries, orchestrator)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
        let _ = std::fs::remove_file(self.root.with_extension("db"));
        let _ = std::fs::remove_file(self.root.with_extension("db-wal"));
        let _ = std::fs::remove_file(self.root.with_extension("db-shm"));
    }
}

const GIT_PATHS: &[&str] = &[
    ".git/config",
    ".git/gk/config",
    ".git/objects/fc/4062f0e196e80879e9d350ce03945cd199a370",
    ".git/logs/refs/heads/main",
    ".git/worktrees/w/HEAD",
];

/// Session worktrees under `.claude/worktrees/`, a linked worktree anywhere
/// else in the tree, and a submodule (which must stay indexed).
fn write_nested_checkouts(fx: &Fixture) {
    fx.write(
        ".claude/worktrees/w/.git",
        "gitdir: /repo/.git/worktrees/w\n",
    );
    fx.write(".claude/worktrees/w/src/lib.rs", "pub fn dup() {}\n");
    fx.write(".claude/worktrees/w/.agents/rules/r.mdc", "# rule\n");
    fx.write(".claude/worktrees/w/README.md", "# copy\n");
    fx.write("wt/.git", "gitdir: /repo/.git/worktrees/wt\n");
    fx.write("wt/src/dup.rs", "pub fn dup_again() {}\n");
    fx.write("wt/README.md", "# copy\n");
    fx.write("sub/.git", "gitdir: ../.git/modules/sub\n");
    fx.write("sub/src/vendored.rs", "pub fn vendored() {}\n");
}

const NESTED_CHECKOUT_PATHS: &[&str] = &[
    ".claude/worktrees/w/src/lib.rs",
    ".claude/worktrees/w/.agents/rules/r.mdc",
    ".claude/worktrees/w/README.md",
    "wt/src/dup.rs",
    "wt/README.md",
];

async fn indexed_paths(queries: &QueryBuilder) -> Vec<String> {
    queries
        .get_all_files()
        .await
        .expect("list files")
        .into_iter()
        .map(|f| f.path)
        .collect()
}

#[tokio::test]
async fn editing_a_file_under_git_never_reaches_the_index() {
    let fx = Fixture::new("edit");
    fx.write("src/lib.rs", "pub fn keep() -> u32 {\n    7\n}\n");
    fx.write(".gitignore", "ignored/\n");
    fx.write("ignored/skip.rs", "pub fn skip() {}\n");
    for rel in GIT_PATHS {
        fx.write(rel, "git internals\n");
    }
    write_nested_checkouts(&fx);
    let (_db, queries, orchestrator) = fx.open().await;
    let opts = IndexOptions::default();
    orchestrator
        .index_all(&queries, &opts, None)
        .await
        .expect("index_all");

    // Edit under .git/ and hand the paths to index_files exactly as a watcher
    // would, next to a real source edit.
    for rel in GIT_PATHS {
        fx.write(rel, "git internals, changed\n");
    }
    fx.write("src/lib.rs", "pub fn keep() -> u32 {\n    8\n}\n");
    let mut paths: Vec<String> = GIT_PATHS.iter().map(|s| s.to_string()).collect();
    paths.push("ignored/skip.rs".into());
    paths.extend(NESTED_CHECKOUT_PATHS.iter().map(|s| s.to_string()));
    paths.push("src/lib.rs".into());
    orchestrator
        .index_files(&queries, &paths, &opts, None)
        .await
        .expect("index_files");

    orchestrator
        .sync_changed(&queries, &opts, None)
        .await
        .expect("sync_changed");

    let files = indexed_paths(&queries).await;
    assert!(files.iter().any(|p| p == "src/lib.rs"), "{files:?}");
    assert!(
        files.iter().all(|p| !p.starts_with(".git/")),
        ".git internals must never get a files row: {files:?}"
    );
    assert!(
        files.iter().all(|p| p != "ignored/skip.rs"),
        "gitignored paths must not get a files row: {files:?}"
    );
    for rel in NESTED_CHECKOUT_PATHS {
        assert!(
            !files.iter().any(|p| p == rel),
            "{rel} is inside a nested worktree and duplicates the project: {files:?}"
        );
    }
    assert!(
        files.iter().any(|p| p == "sub/src/vendored.rs"),
        "a submodule is not a worktree and stays indexed: {files:?}"
    );
    for rel in GIT_PATHS {
        assert!(
            queries
                .get_file_content(rel)
                .await
                .expect("query source")
                .is_none(),
            "{rel} must not be stored"
        );
    }
}

#[tokio::test]
async fn git_rows_an_older_binary_left_are_removed() {
    let fx = Fixture::new("purge");
    fx.write("src/lib.rs", "pub fn keep() {}\n");
    for rel in GIT_PATHS {
        fx.write(rel, "git internals\n");
    }
    let (_db, queries, orchestrator) = fx.open().await;
    let opts = IndexOptions::default();
    orchestrator
        .index_all(&queries, &opts, None)
        .await
        .expect("index_all");

    let seed = |path: &str| FileRecord {
        path: path.to_string(),
        content_hash: "deadbeef".into(),
        language: Language::Unknown,
        size: 1,
        modified_at: 1,
        indexed_at: 1,
        node_count: 0,
        errors: None,
    };
    write_nested_checkouts(&fx);
    for rel in GIT_PATHS.iter().chain(NESTED_CHECKOUT_PATHS) {
        queries.upsert_file(&seed(rel)).await.expect("seed row");
    }
    assert_eq!(
        indexed_paths(&queries)
            .await
            .iter()
            .filter(|p| p.starts_with(".git/"))
            .count(),
        GIT_PATHS.len(),
        "fixture must actually seed the rows"
    );

    // Watcher route: the path comes by again and its stale row is dropped.
    orchestrator
        .index_files(&queries, &[GIT_PATHS[0].to_string()], &opts, None)
        .await
        .expect("index_files");
    assert!(
        !queries.file_row_exists(GIT_PATHS[0]).await.expect("query"),
        "index_files must drop a row for a path the scan rules reject"
    );

    // Sync route: every remaining .git row goes on the next sync.
    let result = orchestrator
        .sync_changed(&queries, &opts, None)
        .await
        .expect("sync_changed");
    let files = indexed_paths(&queries).await;
    assert!(
        files.iter().all(|p| !p.starts_with(".git/")),
        "sync must remove .git rows: {files:?}"
    );
    for rel in NESTED_CHECKOUT_PATHS {
        assert!(
            !files.iter().any(|p| p == rel),
            "sync must remove {rel}: {files:?}"
        );
    }
    assert_eq!(
        result.files_removed as usize,
        GIT_PATHS.len() - 1 + NESTED_CHECKOUT_PATHS.len()
    );
    assert!(files.iter().any(|p| p == "src/lib.rs"), "{files:?}");
}

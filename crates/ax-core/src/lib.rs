//! Ax facade - wires all layers together.

pub mod okf;
pub mod policy_dedup;
mod project_config;
pub mod report;
pub mod review_language;
pub mod stats_format;
pub mod workspace;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ax_context::builder::ContextBuilder;
use ax_context::directory::{get_ax_dir, is_initialized};
use ax_context::explore::ExploreBuilder;
use ax_db::queries::QueryBuilder;
use ax_db::{Database, DB_FILENAME};
use ax_extraction::orchestrator::{ExtractionOrchestrator, IndexOptions, IndexResult};
use ax_extraction::EXTRACTION_VERSION;
use ax_graph::queries::GraphQueryManager;
use ax_graph::query_parser::parse_query;
use ax_graph::query_utils::matches_parsed_query;
use ax_graph::traversal::GraphTraverser;
use ax_resolution::ReferenceResolver;
use ax_sync::watcher::{FileWatcher, WatcherOptions};
use ax_types::{
    BuildContextOptions, ExploreOptions, ExploreResult, GraphStats, IndexPhase, IndexProgress,
    PendingFile, SearchOptions, SearchResult, TaskContext, TaskInput,
};
use ax_utils::file_lock::FileLock;
use ax_utils::mutex::AsyncMutex;

pub use okf::{
    export_okf_bundle, publish_okf_wiki, validate_okf_bundle, OkfConfig, OkfExportOptions,
    OkfExportReport, OkfPublishOptions, OkfPublishReport, OkfValidateReport, OkfWikiConfig,
};
pub use project_config::ProjectConfig;
pub use workspace::{
    discover_members, find_workspace_root, load_workspace_config, member_roots,
    write_workspace_config, WorkspaceConfig, WorkspaceMember,
};

/// How long a *read* waits for the in-process index mutex before giving up and
/// serving stale-labelled source. Reads must stay bounded; a graph query is on
/// the agent's critical path and an index can run for minutes.
const SOURCE_RESYNC_MUTEX_WAIT: std::time::Duration = std::time::Duration::from_millis(750);

/// Same idea for the cross-process `.ax/ax.lock`: try briefly, never camp on it.
const SOURCE_RESYNC_FILE_LOCK_WAIT: std::time::Duration = std::time::Duration::from_millis(750);

fn project_db(project_root: &std::path::Path) -> std::path::PathBuf {
    project_root.join(".ax").join("ax.db")
}

pub fn database_incident_notice(project_root: &std::path::Path) -> Option<String> {
    ax_db::integrity::incident_notice(&project_db(project_root))
}

pub fn database_incident_value(project_root: &std::path::Path) -> Option<serde_json::Value> {
    ax_db::integrity::incident_value(&project_db(project_root))
}

pub fn take_unclean_shutdown(project_root: &std::path::Path) -> bool {
    ax_db::integrity::take_unclean_shutdown(project_root)
}

pub fn mark_clean_shutdown(project_root: &std::path::Path) {
    ax_db::integrity::mark_clean_shutdown(project_root);
}

pub async fn run_database_check(project_root: &std::path::Path, force: bool) {
    let db = project_db(project_root);
    if db.is_file() {
        let result = if force {
            ax_db::integrity::run_quick_check(&db, true).await
        } else {
            ax_db::integrity::run_due_quick_check(&db).await
        };
        if let Err(err) = result {
            tracing::warn!("database check: {err}");
        }
    }
}

pub async fn run_due_database_check(project_root: &std::path::Path) {
    run_database_check(project_root, false).await;
}

pub struct Ax {
    db: Database,
    queries: QueryBuilder,
    project_root: PathBuf,
    config: ProjectConfig,
    orchestrator: ExtractionOrchestrator,
    resolver: ReferenceResolver,
    graph_manager: GraphQueryManager,
    traverser: GraphTraverser,
    context_builder: ContextBuilder,
    explore_builder: ExploreBuilder,
    index_mutex: Arc<AsyncMutex<()>>,
    file_lock: FileLock,
    watcher: Option<FileWatcher>,
    /// The company policy store (`~/.ax/global.db` or `AX_GLOBAL_DB`), or
    /// the path [`override_global_db_path`] set; `None` when unresolvable.
    global_db: Option<PathBuf>,
}

/// A process-wide replacement for the global.db path new [`Ax`] values use.
static GLOBAL_DB_OVERRIDE: std::sync::RwLock<Option<PathBuf>> = std::sync::RwLock::new(None);

/// Make every [`Ax`] opened after this call use `path` as its global.db
/// instead of `~/.ax/global.db`. For tests and embedders that must not read
/// or write the user's real policy store; `None` restores the default.
pub fn override_global_db_path(path: Option<PathBuf>) {
    if let Ok(mut slot) = GLOBAL_DB_OVERRIDE.write() {
        *slot = path;
    }
}

fn resolve_global_db() -> Option<PathBuf> {
    if let Some(path) = GLOBAL_DB_OVERRIDE.read().ok().and_then(|g| g.clone()) {
        return Some(path);
    }
    ax_global_db::global_db_path().ok()
}

impl Ax {
    pub async fn init(root: &Path) -> Result<Self, ax_utils::errors::AxError> {
        let root = root.canonicalize().map_err(|e| {
            ax_utils::errors::AxError::File(ax_utils::errors::FileError::with_path(
                e.to_string(),
                root.display().to_string(),
            ))
        })?;
        let ax_dir = get_ax_dir(&root);
        std::fs::create_dir_all(&ax_dir).map_err(|e| {
            ax_utils::errors::AxError::File(ax_utils::errors::FileError::with_path(
                e.to_string(),
                ax_dir.display().to_string(),
            ))
        })?;
        let db_path = ax_dir.join(DB_FILENAME);
        ax_policy::ensure_scaffold(&ax_dir).map_err(|e| {
            ax_utils::errors::AxError::File(ax_utils::errors::FileError::with_path(
                e.to_string(),
                ax_dir.display().to_string(),
            ))
        })?;
        let db = Database::open(&db_path).await?;
        Self::from_db(root, db).await
    }

    pub async fn open(root: &Path) -> Result<Self, ax_utils::errors::AxError> {
        let root = root.canonicalize().map_err(|e| {
            ax_utils::errors::AxError::File(ax_utils::errors::FileError::with_path(
                e.to_string(),
                root.display().to_string(),
            ))
        })?;
        if !is_initialized(&root) {
            return Err(ax_utils::errors::AxError::Other(
                "project not initialized - run ax init".to_string(),
            ));
        }
        let db_path = get_ax_dir(&root).join(DB_FILENAME);
        let db = Database::open(&db_path).await?;
        Self::from_db(root, db).await
    }

    async fn from_db(
        project_root: PathBuf,
        db: Database,
    ) -> Result<Self, ax_utils::errors::AxError> {
        let root = project_root.clone();
        let config = ProjectConfig::load(&root);
        let ax_dir = get_ax_dir(&root);
        let file_lock = FileLock::new(&ax_dir);
        let pool = db.pool().clone();
        let mut ax = Self {
            db,
            queries: QueryBuilder::new(pool.clone()),
            project_root: root.clone(),
            config,
            orchestrator: ExtractionOrchestrator::new(root.clone()),
            resolver: ReferenceResolver::new(&root),
            graph_manager: GraphQueryManager::new(QueryBuilder::new(pool.clone())),
            traverser: GraphTraverser::new(QueryBuilder::new(pool.clone())),
            context_builder: ContextBuilder::new(
                QueryBuilder::new(pool.clone()),
                GraphTraverser::new(QueryBuilder::new(pool.clone())),
            ),
            explore_builder: ExploreBuilder::new(
                QueryBuilder::new(pool.clone()),
                GraphTraverser::new(QueryBuilder::new(pool.clone())),
            ),
            index_mutex: Arc::new(AsyncMutex::new(())),
            file_lock,
            watcher: None,
            global_db: resolve_global_db(),
        };
        ax.wire_layers();
        Ok(ax)
    }
    fn wire_layers(&mut self) {
        let pool = self.db.pool().clone();
        self.queries = QueryBuilder::new(pool.clone());
        self.traverser = GraphTraverser::new(QueryBuilder::new(pool.clone()));
        self.graph_manager = GraphQueryManager::new(QueryBuilder::new(pool.clone()));
        self.orchestrator = ExtractionOrchestrator::new(self.project_root.clone());
        self.resolver = ReferenceResolver::new(&self.project_root);
        self.context_builder = ContextBuilder::new(
            QueryBuilder::new(pool.clone()),
            GraphTraverser::new(QueryBuilder::new(pool.clone())),
        );
        self.explore_builder = ExploreBuilder::new(
            QueryBuilder::new(pool.clone()),
            GraphTraverser::new(QueryBuilder::new(pool)),
        );
    }

    /// CG: `reopenIfReplaced` — heal stale DB handle when `.ax/` was recreated (#925).
    pub async fn reopen_if_replaced(&mut self) -> Result<bool, ax_utils::errors::AxError> {
        if !self.db.is_replaced_on_disk() {
            return Ok(false);
        }
        self.reopen_db().await?;
        Ok(true)
    }

    /// Reopen SQLite from disk — picks up WAL commits from other processes (CLI, ax web).
    pub async fn reopen_db(&mut self) -> Result<(), ax_utils::errors::AxError> {
        let db_path = self.db.path().to_path_buf();
        let fresh = Database::open(&db_path).await?;
        self.db.close().await;
        self.db = fresh;
        self.wire_layers();
        Ok(())
    }

    pub fn project_root(&self) -> &Path {
        &self.project_root
    }

    pub fn config(&self) -> &ProjectConfig {
        &self.config
    }

    /// Re-extract every file the scan finds and replace its rows one file at
    /// a time. The graph is never emptied first: when the run fails halfway,
    /// files it did not reach keep their previous rows. After a complete
    /// extraction, files the scan no longer finds (deleted, excluded or now
    /// generated) are dropped.
    pub async fn index_all(
        &mut self,
        opts: IndexOptions,
        mut on_progress: Option<Box<dyn FnMut(IndexProgress) + Send>>,
    ) -> Result<IndexResult, ax_utils::errors::AxError> {
        let _guard = self.index_mutex.lock().await;
        self.file_lock.acquire_async().await?;
        let index_opts = self.merge_index_opts(&opts);
        let started = unix_ms();
        let result = self
            .orchestrator
            .index_all(&self.queries, &index_opts, on_progress.as_mut())
            .await;
        let result = match result {
            Ok(result) => drop_files_not_indexed_since(&self.queries, started)
                .await
                .map(|()| result),
            Err(e) => Err(e),
        };
        let result = match result {
            Ok(result) => {
                finalize_after_extract(
                    &mut self.resolver,
                    &self.queries,
                    &self.db,
                    &self.project_root,
                    &index_opts.exclude,
                    FinalizeRun {
                        scope: None,
                        read_path: false,
                    },
                    &mut on_progress,
                )
                .await
                // No `?`: the file lock below must be released on errors too.
                .map(|_| result)
            }
            Err(e) => Err(e),
        };
        if result.is_ok() {
            // Before the lock goes: "checked" means this run saw the disk.
            let _ = self.queries.record_index_check().await;
        }
        let _ = self.file_lock.release();
        if result.is_ok() {
            let _ = ax_policy::index_policy(self.db.pool(), &self.project_root, false).await;
            // A pull or checkout moved HEAD: import what colleagues committed.
            let _ = ax_policy::shared::after_sync(self.db.pool(), &self.project_root).await;
            self.dedup_policy(true).await;
        }
        result
    }

    pub async fn sync(
        &mut self,
        opts: IndexOptions,
        mut on_progress: Option<Box<dyn FnMut(IndexProgress) + Send>>,
    ) -> Result<IndexResult, ax_utils::errors::AxError> {
        // A different extractor version means the whole graph is stale —
        // incremental sync would silently keep old nodes, so reindex fully.
        let stored_version = self
            .queries
            .get_metadata("extraction_version")
            .await
            .unwrap_or(None);
        if stored_version.as_deref() != Some(EXTRACTION_VERSION) {
            tracing::info!("{}", full_reindex_reason(stored_version.as_deref()));
            return self.index_all(opts, on_progress).await;
        }
        let _guard = self.index_mutex.lock().await;
        self.file_lock.acquire_async().await?;
        let index_opts = self.merge_index_opts(&opts);
        let result = self
            .orchestrator
            .sync_changed(&self.queries, &index_opts, on_progress.as_mut())
            .await;
        let result = match result {
            Ok(sync) => {
                let finalized = if sync.had_changes() {
                    finalize_after_extract(
                        &mut self.resolver,
                        &self.queries,
                        &self.db,
                        &self.project_root,
                        &index_opts.exclude,
                        FinalizeRun {
                            scope: Some(&sync.affected_files),
                            read_path: false,
                        },
                        &mut on_progress,
                    )
                    .await
                    .map(|_| ())
                } else {
                    Ok(())
                };
                // No `?`: the file lock below must be released on errors too.
                finalized.map(|()| IndexResult {
                    files_indexed: sync.files_indexed + sync.files_removed,
                    duration_ms: sync.duration_ms,
                })
            }
            Err(e) => Err(e),
        };
        if result.is_ok() {
            // Before the lock goes: "checked" means this run saw the disk.
            let _ = self.queries.record_index_check().await;
        }
        let _ = self.file_lock.release();
        if result.is_ok() {
            let _ = ax_policy::index_policy(self.db.pool(), &self.project_root, false).await;
            // A pull or checkout moved HEAD: import what colleagues committed.
            let _ = ax_policy::shared::after_sync(self.db.pool(), &self.project_root).await;
            self.dedup_policy(true).await;
        }
        result
    }

    fn merge_index_opts(&self, opts: &IndexOptions) -> IndexOptions {
        IndexOptions {
            force: opts.force,
            quiet: opts.quiet,
            custom_extensions: self.config.extensions.clone(),
            exclude: self.config.exclude.clone(),
        }
    }

    /// CG: `indexFiles` — incremental re-index for changed paths only.
    pub async fn index_files(
        &mut self,
        paths: &[String],
        opts: IndexOptions,
        on_progress: &mut Option<Box<dyn FnMut(IndexProgress) + Send>>,
    ) -> Result<IndexResult, ax_utils::errors::AxError> {
        if paths.is_empty() {
            return Ok(IndexResult {
                files_indexed: 0,
                duration_ms: 0,
            });
        }
        // Lock through a cloned Arc so the guard borrows the local, leaving
        // `&mut self` available for the indexing call below.
        let mutex = Arc::clone(&self.index_mutex);
        let _guard = mutex.lock().await;
        self.index_files_locked(
            paths,
            opts,
            on_progress,
            ax_utils::file_lock::DEFAULT_LOCK_WAIT,
            false,
        )
        .await
    }

    /// Re-index `paths`, assuming the caller already holds `index_mutex`.
    ///
    /// `lock_wait` bounds the on-disk lock acquisition so a read-path caller
    /// cannot hang behind another process's long index. `read_path` skips the
    /// project-wide memory passes after the re-extract and resolve.
    async fn index_files_locked(
        &mut self,
        paths: &[String],
        opts: IndexOptions,
        on_progress: &mut Option<Box<dyn FnMut(IndexProgress) + Send>>,
        lock_wait: std::time::Duration,
        read_path: bool,
    ) -> Result<IndexResult, ax_utils::errors::AxError> {
        self.file_lock.acquire_wait_async(lock_wait).await?;
        let index_opts = self.merge_index_opts(&opts);
        let result = self
            .orchestrator
            .index_files(&self.queries, paths, &index_opts, on_progress.as_mut())
            .await;
        let result = match result {
            Ok(result) => {
                finalize_after_extract(
                    &mut self.resolver,
                    &self.queries,
                    &self.db,
                    &self.project_root,
                    &index_opts.exclude,
                    FinalizeRun {
                        scope: Some(paths),
                        read_path,
                    },
                    on_progress,
                )
                .await
                // No `?`: the file lock below must be released on errors too.
                .map(|_| result)
            }
            Err(e) => Err(e),
        };
        let _ = self.file_lock.release();
        result
    }

    /// Re-index paths whose stored source drifted from the working tree, so the
    /// next graph read can serve verified-fresh snippets.
    ///
    /// Best-effort: if either lock is busy, or the re-index fails, this returns
    /// `false` and the caller serves stale-labelled text. Both lock waits are
    /// bounded, and once the locks are held the work is limited to the stale
    /// files: re-extract, resolve, light SQLite maintenance and change capture.
    /// Doc and contract rescans and the memory passes are left to the next
    /// sync or watch batch.
    ///
    /// Doc files (Markdown, JSON and other opaque docs) and files holding `contract:` or `doc:` nodes (an
    /// OpenAPI YAML/JSON, `.proto` or GraphQL file) are not re-extracted here:
    /// those nodes come only from the project-wide doc and contract passes, so
    /// a re-extract would drop them. Such files keep their stale label and their
    /// stored hash, so the next sync or watch batch sees the change and runs
    /// those passes. Other YAML files are re-extracted as usual.
    async fn try_resync_source(&mut self, paths: &[String]) -> bool {
        let paths = read_path_resync_paths(&self.queries, paths).await;
        if paths.is_empty() {
            return false;
        }
        let paths = paths.as_slice();
        let mutex = Arc::clone(&self.index_mutex);
        let guard = match tokio::time::timeout(SOURCE_RESYNC_MUTEX_WAIT, mutex.lock()).await {
            Ok(g) => g,
            Err(_) => {
                tracing::debug!("source resync skipped: index busy");
                return false;
            }
        };
        let mut no_progress: Option<Box<dyn FnMut(IndexProgress) + Send>> = None;
        let outcome = self
            .index_files_locked(
                paths,
                IndexOptions {
                    quiet: true,
                    ..IndexOptions::default()
                },
                &mut no_progress,
                SOURCE_RESYNC_FILE_LOCK_WAIT,
                true,
            )
            .await;
        drop(guard);
        match outcome {
            Ok(_) => true,
            Err(e) => {
                tracing::debug!("source resync failed: {e}");
                false
            }
        }
    }

    /// Spawn a background task that watches the project and incrementally re-indexes changed files.
    /// Coordinates with other index operations via the on-disk file lock.
    pub fn spawn_background_watch(project_root: PathBuf) -> tokio::task::JoinHandle<()> {
        Self::spawn_background_watch_as(project_root, "watch")
    }

    pub fn spawn_background_watch_as(
        project_root: PathBuf,
        role: &'static str,
    ) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let db = project_db(&project_root);
            if ax_db::integrity::writers_blocked(&db) {
                tracing::warn!("background watch skipped: database incident. Run ax db repair");
                return;
            }
            let mut ax = match Ax::open(&project_root).await {
                Ok(ax) => ax,
                Err(e) => {
                    tracing::warn!("background watch: could not open project: {}", e);
                    return;
                }
            };
            let stamp = ax_db::builds::current_build_stamp(env!("CARGO_PKG_VERSION"));
            if let Err(e) =
                ax_db::builds::register_build(ax.db_pool(), role, std::process::id() as i64, &stamp)
                    .await
            {
                // A failed registration still checks stamps that are already stored.
                tracing::warn!("background watch could not register its build: {e}");
            }
            if let Ok(false) = ax_db::builds::writers_allowed(ax.db_pool(), &stamp).await {
                tracing::warn!("background watch skipped: a newer build is registered");
                return;
            }
            let opts = IndexOptions {
                quiet: true,
                ..IndexOptions::default()
            };
            // Register before reconciling so edits during startup are queued too.
            // Web and standalone nodes need the same catch-up as MCP sessions.
            if let Err(e) = ax.watch().await {
                tracing::warn!("background watch could not start: {}", e);
                return;
            }
            if let Err(e) = ax.sync(opts.clone(), None).await {
                tracing::warn!("background watch catch-up failed: {}", e);
            }
            if let Err(e) = ax.watch_and_sync(opts, None).await {
                tracing::warn!("background watch stopped: {}", e);
            }
        })
    }

    /// Debounced watch loop: re-index files after they stop changing (CG watcher sync).
    pub async fn watch_and_sync(
        &mut self,
        opts: IndexOptions,
        mut on_progress: Option<Box<dyn FnMut(IndexProgress) + Send>>,
    ) -> Result<(), ax_utils::errors::AxError> {
        if !self.is_watching().await {
            self.watch().await?;
        }
        let debounce_ms = self
            .watcher
            .as_ref()
            .map(|w| w.debounce_ms())
            .unwrap_or_else(ax_sync::watcher::resolve_watch_debounce_ms);
        let poll_ms = 200u64;
        let stamp = ax_db::builds::current_build_stamp(env!("CARGO_PKG_VERSION"));
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(poll_ms)).await;
            if let Ok(false) = ax_db::builds::writers_allowed(self.db_pool(), &stamp).await {
                tracing::warn!("background watch stopped: a newer build is registered");
                break Ok(());
            }
            if self.is_indexing().await {
                continue;
            }
            // The OS dropped events, so the pending list is incomplete: only a
            // full sync (which compares content hashes) finds what changed.
            if self
                .watcher
                .as_ref()
                .is_some_and(|w| w.take_rescan_request())
            {
                if let Some(w) = &self.watcher {
                    tracing::warn!(
                        "file watcher degraded ({}); running a full sync",
                        w.get_degraded_reason().await.unwrap_or_default()
                    );
                }
                let ok = match self.sync(opts.clone(), None).await {
                    Ok(_) => true,
                    Err(e) => {
                        tracing::warn!("watcher catch-up sync failed, will retry: {}", e);
                        false
                    }
                };
                if let Some(w) = &self.watcher {
                    w.rescan_done(ok);
                }
                continue;
            }
            let ready = if let Some(w) = &self.watcher {
                w.get_ready_files(debounce_ms).await
            } else {
                vec![]
            };
            if ready.is_empty() {
                continue;
            }
            let taken = match &self.watcher {
                Some(w) => w.mark_indexing(&ready).await,
                None => Vec::new(),
            };
            let succeeded = match self
                .index_files(&ready, opts.clone(), &mut on_progress)
                .await
            {
                Ok(r) => {
                    if !opts.quiet {
                        tracing::info!(
                            "auto-sync: {} file(s) in {}ms",
                            r.files_indexed,
                            r.duration_ms
                        );
                    }
                    true
                }
                Err(e) => {
                    tracing::warn!("auto-sync failed, will retry: {}", e);
                    false
                }
            };
            // Keeps failed files and files saved again during the batch pending.
            if let Some(w) = &self.watcher {
                w.finish_indexing(&taken, succeeded).await;
            }
        }
    }

    pub async fn is_indexing(&self) -> bool {
        self.index_mutex.try_lock().is_err()
    }

    pub async fn watch(&mut self) -> Result<(), ax_utils::errors::AxError> {
        let mut watcher = FileWatcher::new(self.project_root.clone());
        watcher.start(WatcherOptions::default()).await?;
        self.watcher = Some(watcher);
        Ok(())
    }

    pub async fn unwatch(&mut self) {
        if let Some(mut w) = self.watcher.take() {
            w.stop().await;
        }
    }

    pub async fn is_watching(&self) -> bool {
        match &self.watcher {
            Some(w) => w.is_active().await,
            None => false,
        }
    }

    pub async fn get_pending_files(&self) -> Vec<PendingFile> {
        // Prefer the process-global registry so MCP tool Ax instances see
        // pending files owned by the background watcher Ax.
        let global = ax_sync::global_pending_files(&self.project_root);
        if !global.is_empty() {
            return global;
        }
        if let Some(w) = &self.watcher {
            w.get_pending_files().await
        } else {
            vec![]
        }
    }

    pub async fn get_stats(&self) -> Result<GraphStats, ax_utils::errors::AxError> {
        self.queries.get_stats().await
    }

    pub async fn get_last_indexed_at(&self) -> Result<i64, ax_utils::errors::AxError> {
        self.queries.get_last_indexed_at().await
    }

    pub async fn search_nodes(
        &self,
        query: &str,
        opts: &SearchOptions,
    ) -> Result<Vec<SearchResult>, ax_utils::errors::AxError> {
        let parsed = parse_query(query);
        let mut merged = opts.clone();
        if !parsed.kinds.is_empty() {
            merged.kinds = Some(parsed.kinds.clone());
        }
        if !parsed.languages.is_empty() {
            merged.languages = Some(parsed.languages.clone());
        }
        if !parsed.path_filters.is_empty() {
            merged.include_patterns = Some(parsed.path_filters.clone());
        }
        let results = self.queries.search_nodes(&parsed.text, &merged).await?;
        Ok(results
            .into_iter()
            .filter(|r| matches_parsed_query(&r.node, &parsed))
            .collect())
    }

    pub async fn get_node(
        &self,
        id: &str,
    ) -> Result<Option<ax_types::Node>, ax_utils::errors::AxError> {
        self.queries.get_node_by_id(id).await
    }

    /// Task context from the graph, with one bounded freshness repair.
    ///
    /// Code blocks come from the source store. If any entry point's stored source
    /// drifted from the working tree, re-index those files once and rebuild —
    /// never more than once, so a file that keeps failing cannot spin.
    pub async fn build_context(
        &mut self,
        input: TaskInput,
        opts: BuildContextOptions,
    ) -> Result<TaskContext, ax_utils::errors::AxError> {
        let ctx = self
            .context_builder
            .build_context(input.clone(), opts.clone())
            .await?;
        let paths: Vec<String> = ctx
            .code_blocks
            .iter()
            .map(|b| b.file_path.clone())
            .collect::<std::collections::HashSet<_>>()
            .into_iter()
            .collect();
        let stale = self.queries.stale_source_paths(&paths).await?;
        if stale.is_empty() || !self.try_resync_source(&stale).await {
            return Ok(ctx);
        }
        self.context_builder.build_context(input, opts).await
    }

    /// Explore the graph, with one bounded freshness repair.
    ///
    /// Snippets are served from the source store (never the working tree). A
    /// hash mismatch triggers a single scoped re-index of the affected files and
    /// one retry; if the index is busy the first result stands, with its stale
    /// labels intact.
    pub async fn explore(
        &mut self,
        query: &str,
        opts: ExploreOptions,
    ) -> Result<ExploreResult, ax_utils::errors::AxError> {
        let result = self.explore_builder.explore(query, opts.clone()).await?;
        let stale = self.explore_builder.stale_files(&result).await?;
        if stale.is_empty() || !self.try_resync_source(&stale).await {
            return Ok(result);
        }
        self.explore_builder.explore(query, opts).await
    }

    pub async fn get_impact_radius(
        &self,
        node_id: &str,
        depth: u32,
    ) -> Result<ax_types::Subgraph, ax_utils::errors::AxError> {
        self.traverser.get_impact_radius(node_id, depth).await
    }

    /// Whole-graph insights: Leiden communities, god nodes, and surprising
    /// cross-community connections. Persists community assignments as a side
    /// effect so later queries and the web API can reuse them.
    pub async fn insights(
        &self,
        resolution: f64,
        god_limit: usize,
        surprising_limit: usize,
    ) -> Result<ax_graph::GraphInsights, ax_utils::errors::AxError> {
        self.graph_manager
            .compute_insights(resolution, god_limit, surprising_limit)
            .await
    }

    /// Non-exported symbols with no inbound references (best-effort dead code).
    pub async fn find_dead_code(&self) -> Result<Vec<ax_types::Node>, ax_utils::errors::AxError> {
        self.graph_manager.find_dead_code().await
    }

    /// Render a full Markdown architecture report from the current graph.
    pub async fn architecture_report(
        &self,
        resolution: f64,
    ) -> Result<String, ax_utils::errors::AxError> {
        let insights = self.insights(resolution, 15, 15).await?;
        let dead_code = self.find_dead_code().await?;
        let unresolved = self.queries.get_unresolved_refs().await?;
        let names: Vec<String> = unresolved.into_iter().map(|u| u.reference_name).collect();
        let (unresolved_total, unresolved_top) = report::summarize_unresolved(&names, 20);
        let project_name = self
            .project_root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("project");
        let input = report::ReportInput {
            project_name,
            insights: &insights,
            dead_code: &dead_code,
            unresolved_total,
            unresolved_top: &unresolved_top,
        };
        Ok(report::render_architecture_report(&input))
    }

    pub async fn get_callers(
        &self,
        node_id: &str,
        depth: u32,
    ) -> Result<Vec<ax_types::Node>, ax_utils::errors::AxError> {
        self.traverser.get_callers(node_id, depth).await
    }

    pub async fn get_callees(
        &self,
        node_id: &str,
        depth: u32,
    ) -> Result<Vec<ax_types::Node>, ax_utils::errors::AxError> {
        self.traverser.get_callees(node_id, depth).await
    }

    /// Call-graph cycles (non-trivial SCCs on Calls/References edges).
    pub async fn find_cycles(
        &self,
        limit: usize,
    ) -> Result<Vec<ax_graph::CallCycle>, ax_utils::errors::AxError> {
        let edges = self.queries.get_all_edges().await?;
        // Over-fetch then drop cycles that only live in bundles/dist.
        let fetch = if limit == 0 {
            0
        } else {
            limit.saturating_mul(8).max(64)
        };
        let mut cycles = ax_graph::find_call_cycles(&edges, fetch);
        let mut kept = Vec::new();
        for c in cycles.drain(..) {
            let mut bundleish = false;
            for id in &c.nodes {
                if let Ok(Some(n)) = self.get_node(id).await {
                    let fp = n.file_path.replace('\\', "/").to_ascii_lowercase();
                    if fp.contains("/dist/")
                        || fp.contains("/node_modules/")
                        || fp.contains("/vendor/")
                        || fp.contains(".min.js")
                    {
                        bundleish = true;
                        break;
                    }
                }
            }
            if !bundleish {
                kept.push(c);
            }
            if limit > 0 && kept.len() >= limit {
                break;
            }
        }
        Ok(kept)
    }

    /// Shortest Calls/References path between two node ids.
    pub async fn find_path(
        &self,
        from_id: &str,
        to_id: &str,
    ) -> Result<Option<Vec<String>>, ax_utils::errors::AxError> {
        let edges = self.queries.get_all_edges().await?;
        Ok(ax_graph::shortest_call_path(&edges, from_id, to_id))
    }

    /// Public API surface for a module/path prefix.
    ///
    /// Matches exported symbols (`is_exported`) or `Visibility::Public`, whose
    /// file path / qualified name contains the module needle (e.g. `ax-mcp`
    /// or `crates/ax-mcp`).
    pub async fn module_api(
        &self,
        module: &str,
        limit: usize,
    ) -> Result<Vec<ax_types::Node>, ax_utils::errors::AxError> {
        use ax_types::{NodeKind, Visibility};

        let needle = module.trim().trim_matches('/').replace('\\', "/");
        let needle_l = needle.to_ascii_lowercase();
        let nodes = self.queries.get_all_nodes().await?;
        let in_module = |n: &ax_types::Node| {
            let fp = n.file_path.replace('\\', "/").to_ascii_lowercase();
            let qn = n.qualified_name.replace('\\', "/").to_ascii_lowercase();
            // Skip build artifacts / bundles.
            if fp.contains("/dist/") || fp.contains("\\dist\\") || fp.contains("/node_modules/") {
                return false;
            }
            path_matches_module(&fp, &needle_l) || path_matches_module(&qn, &needle_l)
        };
        let is_api_kind = |n: &ax_types::Node| {
            matches!(
                n.kind,
                NodeKind::Function
                    | NodeKind::Method
                    | NodeKind::Struct
                    | NodeKind::Class
                    | NodeKind::Trait
                    | NodeKind::Interface
                    | NodeKind::Enum
                    | NodeKind::TypeAlias
                    | NodeKind::Module
                    | NodeKind::Component
                    | NodeKind::Route
            )
        };
        let is_public = |n: &ax_types::Node| {
            n.is_exported.unwrap_or(false) || matches!(n.visibility, Some(Visibility::Public))
        };

        let mut out: Vec<_> = nodes
            .iter()
            .filter(|n| in_module(n) && is_api_kind(n) && is_public(n))
            .cloned()
            .collect();
        // Many extractors leave is_exported unset/false for Rust `pub` items.
        // Fall back to API-kind symbols under the module path.
        if out.is_empty() {
            out = nodes
                .into_iter()
                .filter(|n| in_module(n) && is_api_kind(n))
                .collect();
        }
        out.sort_by(|a, b| a.qualified_name.cmp(&b.qualified_name));
        if limit > 0 && out.len() > limit {
            out.truncate(limit);
        }
        Ok(out)
    }

    pub async fn clear(&mut self) -> Result<(), ax_utils::errors::AxError> {
        self.queries.clear_all().await
    }

    pub async fn destroy(&mut self) -> Result<(), ax_utils::errors::AxError> {
        self.unwatch().await;
        self.file_lock.release()?;
        self.db.close().await;
        Ok(())
    }

    pub async fn get_affected_files(
        &self,
        changed_files: &[String],
    ) -> Result<Vec<String>, ax_utils::errors::AxError> {
        use ax_graph::query_utils::is_test_file;
        use std::collections::HashSet;

        let mut affected = HashSet::new();
        for path in changed_files {
            if is_test_file(path) {
                affected.insert(path.clone());
            }
            let nodes = self.queries.get_nodes_by_file(path).await?;
            for node in nodes {
                let sg = self.traverser.get_impact_radius(&node.id, 2).await?;
                for n in sg.nodes.values() {
                    if is_test_file(&n.file_path) {
                        affected.insert(n.file_path.clone());
                    }
                }
            }
        }
        Ok(affected.into_iter().collect())
    }

    pub fn queries(&self) -> &QueryBuilder {
        &self.queries
    }

    pub fn db_pool(&self) -> &sqlx::SqlitePool {
        self.db.pool()
    }

    pub async fn index_policy(
        &self,
        force: bool,
    ) -> Result<ax_policy::PolicyIndexResult, ax_utils::errors::AxError> {
        let result = ax_policy::index_policy(self.db.pool(), &self.project_root, force).await?;
        self.dedup_policy(true).await;
        Ok(result)
    }

    /// The global.db this instance reads company policy from.
    pub fn global_db_path(&self) -> Option<&Path> {
        self.global_db.as_deref()
    }

    /// Remove project copies of rules and skills that the global level already holds.
    pub async fn dedup_policy(&self, dry_run: bool) -> policy_dedup::DedupReport {
        let project = Some((self.db.pool(), self.project_root.as_path()));
        let report = match &self.global_db {
            Some(path) => policy_dedup::run(path, project, dry_run).await,
            None => policy_dedup::run_default(project, dry_run).await,
        };
        report.log();
        report
    }

    pub async fn ensure_policy_ready(
        &self,
    ) -> Result<ax_policy::PolicyIndexResult, ax_utils::errors::AxError> {
        ax_policy::ensure_policy_ready(self.db.pool(), &self.project_root).await
    }

    pub async fn policy_status(
        &self,
    ) -> Result<ax_policy::PolicyStatus, ax_utils::errors::AxError> {
        ax_policy::policy_status(self.db.pool(), &self.project_root).await
    }

    pub async fn match_policy(
        &self,
        input: ax_policy::MatchInput,
    ) -> Result<ax_policy::MatchResult, ax_utils::errors::AxError> {
        let extras = self.global_policy_skills().await;
        let mut result =
            ax_policy::match_policy_with_extra_skills(self.db.pool(), &input, extras).await?;
        // `chat.emoji` decides the emoji-moments rule, seeded file or not.
        ax_policy::emoji::apply_to_match(&self.project_root, &mut result);
        Ok(result)
    }

    /// Project rules, and skills with the global ones merged in, as preflight matches them.
    pub async fn policy_rows(
        &self,
    ) -> Result<
        (
            Vec<ax_policy::types::PolicyRuleRow>,
            Vec<ax_policy::types::PolicySkillRow>,
        ),
        ax_utils::errors::AxError,
    > {
        let (rules, skills) = ax_policy::matcher::cached_rules_and_skills(self.db.pool()).await?;
        let extras = self.global_policy_skills().await;
        let skills = if extras.is_empty() {
            (*skills).clone()
        } else {
            ax_policy::matcher::merge_skills((*skills).clone(), extras)
        };
        Ok(((*rules).clone(), skills))
    }

    pub async fn get_policy_skill(
        &self,
        name: &str,
    ) -> Result<Option<ax_policy::types::PolicySkillRow>, ax_utils::errors::AxError> {
        if let Some(row) = ax_policy::get_skill(self.db.pool(), name).await? {
            return Ok(Some(row));
        }
        let extras = self.global_policy_skills().await;
        Ok(ax_policy::find_skill(&extras, name).cloned())
    }

    pub async fn list_policy_skills(
        &self,
    ) -> Result<Vec<ax_policy::types::PolicySkillRow>, ax_utils::errors::AxError> {
        let local = ax_policy::list_skills(self.db.pool()).await?;
        Ok(ax_policy::merge_skills(
            local,
            self.global_policy_skills().await,
        ))
    }

    async fn global_policy_skills(&self) -> Vec<ax_policy::types::PolicySkillRow> {
        match &self.global_db {
            Some(path) => load_global_policy_skills(path).await,
            None => Vec::new(),
        }
    }

    pub fn policy_exists(&self) -> bool {
        ax_policy::policy_tools_enabled(&self.project_root)
    }

    pub async fn guard_operation(
        &self,
        path: &Path,
        op: ax_policy::GuardOp,
        content: Option<&[u8]>,
    ) -> Result<ax_policy::GuardResult, ax_utils::errors::AxError> {
        let extras = self.global_policy_skills().await;
        ax_policy::guard_operation_with_extra_skills(
            self.db.pool(),
            &self.project_root,
            path,
            op,
            content,
            extras,
        )
        .await
    }
}

/// What identifies one state of global.db on disk: its path and the size
/// and mtime of the file and its WAL (a commit may touch only the WAL).
#[derive(Clone, PartialEq, Eq, Debug)]
struct GlobalDbStamp {
    path: PathBuf,
    main: Option<(u64, std::time::SystemTime)>,
    wal: Option<(u64, std::time::SystemTime)>,
}

impl GlobalDbStamp {
    fn read(path: &Path) -> Self {
        let stat = |p: &Path| {
            std::fs::metadata(p)
                .ok()
                .and_then(|m| Some((m.len(), m.modified().ok()?)))
        };
        let mut wal = path.as_os_str().to_owned();
        wal.push("-wal");
        Self {
            path: path.to_path_buf(),
            main: stat(path),
            wal: stat(Path::new(&wal)),
        }
    }
}

type GlobalSkillCache =
    std::sync::Mutex<Option<(GlobalDbStamp, Vec<ax_policy::types::PolicySkillRow>)>>;

/// Parsed global skills, reused while global.db is unchanged on disk, so a
/// preflight or guard does not open a pool and parse every skill each call.
static GLOBAL_SKILLS: GlobalSkillCache = std::sync::Mutex::new(None);

async fn load_global_policy_skills(path: &Path) -> Vec<ax_policy::types::PolicySkillRow> {
    let stamp = GlobalDbStamp::read(path);
    if stamp.main.is_none() {
        return Vec::new();
    }
    if let Ok(cache) = GLOBAL_SKILLS.lock() {
        if let Some((cached, rows)) = cache.as_ref() {
            if *cached == stamp {
                return rows.clone();
            }
        }
    }
    let Ok(pool) = ax_global_db::open_pool(path, false).await else {
        return Vec::new();
    };
    let payloads = ax_global_db::policy::list_skill_payloads(&pool).await;
    pool.close().await;
    let Ok(payloads) = payloads else {
        return Vec::new();
    };
    let rows: Vec<_> = payloads
        .into_iter()
        .filter_map(|(id, value)| skill_row_from_global_payload(&id, value))
        .collect();
    // Stamp taken before the read: a write during it changes the stamp, so
    // the next call reads again instead of trusting a stale cache.
    if let Ok(mut cache) = GLOBAL_SKILLS.lock() {
        *cache = Some((stamp, rows.clone()));
    }
    rows
}

fn skill_row_from_global_payload(
    item_id: &str,
    mut value: serde_json::Value,
) -> Option<ax_policy::types::PolicySkillRow> {
    if let Some(obj) = value.as_object_mut() {
        obj.insert("sourcePath".into(), serde_json::json!("global.db"));
        obj.insert("scope".into(), serde_json::json!("company"));
        if obj
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .is_empty()
        {
            obj.insert("name".into(), serde_json::json!(item_id));
        }
    }
    serde_json::from_value(value).ok()
}

fn path_matches_module(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    if haystack == needle
        || haystack.starts_with(&format!("{needle}/"))
        || haystack.starts_with(&format!("{needle}::"))
        || haystack.contains(&format!("/{needle}/"))
        || haystack.contains(&format!("/{needle}::"))
        || haystack.contains(&format!("/{needle}"))
        || haystack.contains(&format!("::{needle}"))
        || haystack.contains(&format!("::{needle}::"))
        || haystack.ends_with(&format!("/{needle}"))
    {
        return true;
    }
    // Bare crate name → crates/<name>/
    if !needle.contains('/') {
        let under_crates = format!("crates/{needle}/");
        let under_crates_exact = format!("crates/{needle}");
        if haystack.contains(&under_crates) || haystack.contains(&under_crates_exact) {
            return true;
        }
    }
    false
}

fn report_optimizing(on_progress: &mut Option<Box<dyn FnMut(IndexProgress) + Send>>, label: &str) {
    if let Some(cb) = on_progress.as_mut() {
        cb(IndexProgress {
            phase: IndexPhase::Optimizing,
            current: 1,
            total: 1,
            file_path: Some(label.into()),
        });
    }
}

fn unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Drop every file row (with its nodes, edges and stored source) that a full
/// extraction started at `started` did not write. Replicated rows (paths
/// under `ax-replica/`) come from imported datasets, not from the scan, so
/// they are always kept.
async fn drop_files_not_indexed_since(
    queries: &QueryBuilder,
    started: i64,
) -> Result<(), ax_utils::errors::AxError> {
    for file in queries.get_all_files().await? {
        if file.path.starts_with(ax_db::replication::PREFIX) {
            continue;
        }
        if file.indexed_at < started {
            queries.clear_file(&file.path).await?;
        }
    }
    Ok(())
}

/// The stale paths a read-path resync may re-extract: everything except doc
/// files (Markdown, and opaque docs such as JSON, which get a `doc:` node) and
/// files that hold `contract:` or `doc:` nodes (see `Ax::try_resync_source`).
/// A YAML, `.proto` or GraphQL file without such nodes (a compose or k8s file)
/// is re-extracted as usual. When the stored nodes cannot be read, the file is
/// left to the next sync.
async fn read_path_resync_paths(queries: &QueryBuilder, paths: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for p in paths {
        if ax_extraction::markdown::is_doc_path(p) {
            continue;
        }
        if ax_extraction::contracts::may_be_contract_path(p) {
            let pass_owned = match queries.get_nodes_by_file(p).await {
                Ok(nodes) => nodes
                    .iter()
                    .any(|n| n.id.starts_with("contract:") || n.id.starts_with("doc:")),
                Err(_) => true,
            };
            if pass_owned {
                continue;
            }
        }
        out.push(p.clone());
    }
    out
}

/// Why `sync` re-indexes the whole project instead of the changed files.
pub fn full_reindex_reason(stored_version: Option<&str>) -> String {
    match stored_version {
        None => format!(
            "full re-index: the index has no extraction version (new or cleared index); this ax writes version {EXTRACTION_VERSION}"
        ),
        Some(stored) => format!(
            "full re-index: the index was built with extraction version {stored} and this ax writes version {EXTRACTION_VERSION}, so every file is extracted again"
        ),
    }
}

/// Whether a scoped run touched a contract file: one that is a contract now,
/// or one the index still holds contract nodes of (a contract edited into
/// something else, or removed).
async fn contract_paths_touched(
    project_root: &Path,
    queries: &QueryBuilder,
    paths: &[String],
) -> bool {
    for p in paths {
        if !ax_extraction::contracts::may_be_contract_path(p) {
            continue;
        }
        let rel = Path::new(p)
            .strip_prefix(project_root)
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| p.clone());
        if ax_extraction::contracts::is_contract_file(project_root, &rel)
            || ax_extraction::contracts::indexed_as_contract(queries, &rel).await
        {
            return true;
        }
    }
    false
}

/// What a finalize pass covers.
#[derive(Clone, Copy)]
struct FinalizeRun<'a> {
    /// `None` (or empty) for a project-wide run; otherwise the touched paths.
    scope: ax_resolution::ResolutionScope<'a>,
    /// A read-path resync: skip the project-wide memory passes.
    read_path: bool,
}

/// How long each finalize stage took. A sync of many files spends most of its
/// time here, after the extraction its own `duration_ms` reports, so the
/// stages are logged to find the slow one.
struct FinalizeStages {
    started: std::time::Instant,
    current: (&'static str, std::time::Instant),
    done: Vec<(&'static str, u128)>,
}

/// A finalize stage that takes longer is logged as it ends.
const SLOW_STAGE_MS: u128 = 5_000;

impl FinalizeStages {
    fn new() -> Self {
        let now = std::time::Instant::now();
        Self {
            started: now,
            current: ("resolve", now),
            done: Vec::new(),
        }
    }

    fn mark(
        &mut self,
        on_progress: &mut Option<Box<dyn FnMut(IndexProgress) + Send>>,
        label: &'static str,
    ) {
        let now = std::time::Instant::now();
        let took = now.duration_since(self.current.1).as_millis();
        if took >= SLOW_STAGE_MS {
            // Logged as it ends, so a run that stalls later still shows how far it got.
            tracing::info!("finalize stage {} took {took}ms", self.current.0);
        }
        self.done.push((self.current.0, took));
        tracing::debug!("finalize stage {label} starts");
        self.current = (label, now);
        report_optimizing(on_progress, label);
    }

    fn finish(&mut self) {
        let now = std::time::Instant::now();
        self.done.push((
            self.current.0,
            now.duration_since(self.current.1).as_millis(),
        ));
        let total = now.duration_since(self.started).as_millis();
        if total >= 1_000 {
            let parts: Vec<String> = self
                .done
                .iter()
                .filter(|(_, ms)| *ms >= 50)
                .map(|(label, ms)| format!("{label}={ms}ms"))
                .collect();
            tracing::info!("finalize took {total}ms: {}", parts.join(" "));
        }
    }
}

async fn finalize_after_extract(
    resolver: &mut ReferenceResolver,
    queries: &QueryBuilder,
    db: &Database,
    project_root: &Path,
    exclude: &[String],
    run: FinalizeRun<'_>,
    on_progress: &mut Option<Box<dyn FnMut(IndexProgress) + Send>>,
) -> Result<(), ax_utils::errors::AxError> {
    let FinalizeRun { scope, read_path } = run;
    let mut stages = FinalizeStages::new();
    let project_wide = scope.is_none_or(|paths| paths.is_empty());
    let _ = ax_resolution::prune_stale_unresolved_refs(queries).await?;
    let resolution = resolver
        .resolve_all(queries, scope, on_progress.as_mut())
        .await?;
    // A scoped run counts only the references of the files it touched, so
    // only a project-wide run may replace the project-wide totals.
    if project_wide {
        queries
            .set_metadata("resolution_total", &resolution.stats.total.to_string())
            .await?;
        queries
            .set_metadata(
                "resolution_resolved",
                &resolution.stats.resolved.to_string(),
            )
            .await?;
        queries
            .set_metadata(
                "resolution_unresolved",
                &resolution.stats.unresolved.to_string(),
            )
            .await?;
    }
    // The doc and contract passes rescan the whole project. A scoped run
    // needs them only when it touched such a file; links from docs into
    // re-extracted code are carried over by the orchestrator. A read-path
    // resync never runs them: the next sync or watch batch does.
    let touched = |is_kind: fn(&str) -> bool| {
        !read_path && scope.is_some_and(|paths| paths.iter().any(|p| is_kind(p)))
    };
    if project_wide || touched(ax_extraction::markdown::is_doc_path) {
        stages.mark(on_progress, "markdown docs");
        let docs_indexed =
            ax_extraction::markdown::index_markdown(project_root, queries, exclude).await?;
        queries
            .set_metadata("docs_indexed", &docs_indexed.to_string())
            .await?;
    }
    // The contract pass reads the head of every YAML/JSON file of the project,
    // so a scoped run starts it only when a touched file is a contract now or
    // the index holds contract nodes of it (it was one), not for any JSON/YAML.
    let contract_touched = !read_path
        && match scope {
            Some(paths) => contract_paths_touched(project_root, queries, paths).await,
            None => false,
        };
    if project_wide || contract_touched {
        stages.mark(on_progress, "contracts");
        let contracts_indexed =
            ax_extraction::contracts::index_contracts(project_root, queries, exclude).await?;
        queries
            .set_metadata("contracts_indexed", &contracts_indexed.to_string())
            .await?;
    }
    if project_wide {
        stages.mark(on_progress, "SQLite maintenance");
        db.run_maintenance().await?;
    } else {
        stages.mark(on_progress, "SQLite optimize");
        db.run_light_maintenance().await?;
    }
    queries
        .set_metadata("package_version", env!("CARGO_PKG_VERSION"))
        .await?;
    // After a scoped run the other files can still be those of an older extractor.
    if scope.is_none() {
        let stored = queries.get_metadata("extraction_version").await?;
        if stored.as_deref() != Some(EXTRACTION_VERSION) {
            // Another extractor lists other symbols in the same code. Those are no changes.
            ax_memory::forget_graph_state(db.pool()).await?;
        }
        queries
            .set_metadata("extraction_version", EXTRACTION_VERSION)
            .await?;
        queries.record_full_sync().await?;
    }
    if let Some(paths) = scope {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        stages.mark(on_progress, "file-change capture");
        // Watcher batches carry every path that changed on disk: build output,
        // node_modules, worktrees, test artifacts. Only paths the index keeps
        // earn a file-change memory.
        let paths = &ax_extraction::retain_indexed_paths(project_root, exclude, paths);
        if let Err(error) =
            ax_memory::capture_affected_paths(db.pool(), project_root, paths, now).await
        {
            tracing::warn!("file-change capture failed: {error}");
        }
        stages.mark(on_progress, "graph versions");
        if let Err(error) =
            ax_memory::record_versions_for_paths(db.pool(), project_root, paths, now).await
        {
            tracing::warn!("graph version capture failed: {error}");
        }
    }
    // A read-path resync only refreshes stale source for the current read;
    // the project-wide memory passes run with the next sync or watch batch.
    if read_path {
        stages.finish();
        return Ok(());
    }
    stages.mark(on_progress, "graph episodes");
    if let Err(error) = ax_memory::capture_graph_episodes(db.pool()).await {
        tracing::warn!("graph episode capture failed: {error}");
    }
    stages.mark(on_progress, "activity engrams");
    if let Err(error) = ax_memory::capture_activity_engrams(db.pool()).await {
        tracing::warn!("activity engram capture failed: {error}");
    }
    stages.mark(on_progress, "rename re-anchor");
    if let Err(error) = ax_memory::reanchor_renames(db.pool()).await {
        tracing::warn!("rename re-anchor failed: {error}");
    }
    stages.mark(on_progress, "anchor flags");
    if let Err(error) = ax_memory::refresh_anchor_flags(db.pool()).await {
        tracing::warn!("anchor flag refresh failed: {error}");
    }
    stages.mark(on_progress, "memory consolidation");
    if let Err(error) = ax_memory::consolidate(db.pool()).await {
        tracing::warn!("memory consolidation failed: {error}");
    }
    stages.mark(on_progress, "memory re-embed");
    if let Err(error) = ax_memory::reembed_stale(db.pool(), 32).await {
        tracing::warn!("memory re-embed failed: {error}");
    }
    stages.finish();
    Ok(())
}

#[cfg(test)]
mod read_path_tests {
    use super::*;

    #[tokio::test]
    async fn a_read_path_resync_skips_project_wide_passes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join("src/app.ts"),
            "export function a() { return 1; }\n",
        )
        .unwrap();
        let mut ax = Ax::init(root).await.unwrap();
        let quiet = IndexOptions {
            quiet: true,
            ..IndexOptions::default()
        };
        ax.index_all(quiet.clone(), None).await.unwrap();
        std::fs::write(
            root.join("src/app.ts"),
            "export function b() { return 2; }\n",
        )
        .unwrap();

        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let capture = Arc::clone(&seen);
        let mut progress: Option<Box<dyn FnMut(IndexProgress) + Send>> =
            Some(Box::new(move |event: IndexProgress| {
                if event.phase == ax_types::IndexPhase::Optimizing {
                    if let Some(label) = event.file_path {
                        capture.lock().unwrap().push(label);
                    }
                }
            }));
        let mutex = Arc::clone(&ax.index_mutex);
        let _guard = mutex.lock().await;
        ax.index_files_locked(
            &["src/app.ts".to_string()],
            quiet,
            &mut progress,
            SOURCE_RESYNC_FILE_LOCK_WAIT,
            true,
        )
        .await
        .unwrap();
        let labels = seen.lock().unwrap().clone();
        assert_eq!(
            labels,
            vec![
                "SQLite optimize".to_string(),
                "file-change capture".to_string(),
                "graph versions".to_string(),
            ]
        );
    }

    const OPENAPI_V1: &str = "openapi: 3.0.0\ninfo:\n  title: a\n  version: '1'\npaths:\n  /users:\n    get:\n      operationId: listUsers\n";
    const OPENAPI_V2: &str = "openapi: 3.0.0\ninfo:\n  title: b\n  version: '2'\npaths:\n  /users:\n    get:\n      operationId: listUsers\n    post:\n      operationId: addUser\n";

    async fn node_ids(ax: &Ax, file: &str, prefix: &str) -> Vec<String> {
        let mut ids: Vec<String> = ax
            .queries
            .get_nodes_by_file(file)
            .await
            .unwrap()
            .into_iter()
            .map(|n| n.id)
            .filter(|id| id.starts_with(prefix))
            .collect();
        ids.sort();
        ids
    }

    async fn file_hash(ax: &Ax, rel: &str) -> String {
        ax.queries
            .get_all_files()
            .await
            .unwrap()
            .into_iter()
            .find(|f| f.path == rel)
            .unwrap_or_else(|| panic!("{rel} is indexed"))
            .content_hash
    }

    fn sorted(mut v: Vec<String>) -> Vec<String> {
        v.sort();
        v
    }

    /// Change `rel` on disk and put the new text in the source store, leaving
    /// the `files` row on the old hash: the drift a read path detects.
    async fn write_drift(ax: &Ax, root: &std::path::Path, rel: &str, text: &str) {
        std::fs::write(root.join(rel), text).unwrap();
        let h = blake3::hash(text.as_bytes()).to_hex().to_string();
        ax.queries.upsert_file_content(rel, &h, text).await.unwrap();
    }

    #[tokio::test]
    async fn a_read_path_resync_refreshes_plain_yaml_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("openapi.yaml"), OPENAPI_V1).unwrap();
        std::fs::write(root.join("deploy.yaml"), "name: web\nreplicas: 1\n").unwrap();
        std::fs::write(
            root.join("compose.yml"),
            "services:\n  web:\n    image: a\n",
        )
        .unwrap();
        let mut ax = Ax::init(root).await.unwrap();
        ax.index_all(
            IndexOptions {
                quiet: true,
                ..IndexOptions::default()
            },
            None,
        )
        .await
        .unwrap();

        write_drift(&ax, root, "deploy.yaml", "name: web\nreplicas: 3\n").await;
        write_drift(
            &ax,
            root,
            "compose.yml",
            "services:\n  web:\n    image: b\n",
        )
        .await;
        let stale = vec!["compose.yml".to_string(), "deploy.yaml".to_string()];
        assert_eq!(
            sorted(ax.queries.stale_source_paths(&stale).await.unwrap()),
            stale
        );

        assert!(ax.try_resync_source(&stale).await);
        assert!(
            ax.queries
                .stale_source_paths(&stale)
                .await
                .unwrap()
                .is_empty(),
            "plain YAML files are re-extracted on the read path"
        );
    }

    #[tokio::test]
    async fn a_read_path_resync_leaves_doc_and_contract_files_alone() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir(root.join("src")).unwrap();
        std::fs::write(root.join("openapi.yaml"), OPENAPI_V1).unwrap();
        std::fs::write(
            root.join("api.json"),
            r#"{"openapi": "3.0.0", "info": {"title": "a", "version": "1"}, "paths": {"/items": {"get": {"operationId": "listItems"}}}}"#,
        )
        .unwrap();
        std::fs::write(root.join("README.md"), "# A\n").unwrap();
        std::fs::write(root.join("deploy.yaml"), "name: web\nreplicas: 1\n").unwrap();
        std::fs::write(root.join("package.json"), "{\"name\": \"a\"}\n").unwrap();
        std::fs::write(root.join("src/app.ts"), "export function a() {}\n").unwrap();
        let mut ax = Ax::init(root).await.unwrap();
        ax.index_all(
            IndexOptions {
                quiet: true,
                ..IndexOptions::default()
            },
            None,
        )
        .await
        .unwrap();
        assert!(!node_ids(&ax, "api.json", "contract:").await.is_empty());

        let paths = [
            "openapi.yaml",
            "api.json",
            "README.md",
            "deploy.yaml",
            "package.json",
            "src/app.ts",
        ]
        .map(String::from);
        assert_eq!(
            read_path_resync_paths(&ax.queries, &paths).await,
            ["deploy.yaml", "src/app.ts"].map(String::from),
            "package.json is a doc file: the doc pass owns its doc: node"
        );
    }

    #[tokio::test]
    async fn a_read_path_resync_keeps_contract_nodes_and_the_next_sync_refreshes_them() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("openapi.yaml"), OPENAPI_V1).unwrap();
        std::fs::write(root.join("README.md"), "# A\n").unwrap();
        let mut ax = Ax::init(root).await.unwrap();
        let quiet = IndexOptions {
            quiet: true,
            ..IndexOptions::default()
        };
        ax.index_all(quiet.clone(), None).await.unwrap();
        let before = node_ids(&ax, "openapi.yaml", "contract:").await;
        assert!(
            before.iter().any(|id| id.contains(":GET:/users")),
            "fixture produced no contract nodes: {before:?}"
        );
        let docs_before = node_ids(&ax, "README.md", "doc:").await;

        // A read path sees drift when the source store holds newer text than
        // the `files` row: store the new text the way a read-path refresh does.
        let old_hash = file_hash(&ax, "openapi.yaml").await;
        write_drift(&ax, root, "openapi.yaml", OPENAPI_V2).await;
        write_drift(&ax, root, "README.md", "# B\n").await;
        let stale = vec!["openapi.yaml".to_string(), "README.md".to_string()];
        assert_eq!(
            ax.queries.stale_source_paths(&stale).await.unwrap(),
            vec!["openapi.yaml".to_string()],
        );

        assert!(!ax.try_resync_source(&stale).await);
        assert_eq!(node_ids(&ax, "openapi.yaml", "contract:").await, before);
        assert_eq!(node_ids(&ax, "README.md", "doc:").await, docs_before);
        assert_eq!(
            file_hash(&ax, "openapi.yaml").await,
            old_hash,
            "the contract file keeps its old hash so the next sync revisits it"
        );

        ax.sync(quiet, None).await.unwrap();
        let after = node_ids(&ax, "openapi.yaml", "contract:").await;
        assert!(
            after.iter().any(|id| id.contains(":GET:/users")),
            "{after:?}"
        );
        assert!(
            after.iter().any(|id| id.contains(":POST:/users")),
            "{after:?}"
        );
    }
}

#[cfg(test)]
mod global_skill_cache_tests {
    use super::*;

    #[tokio::test]
    async fn global_skills_are_cached_until_the_file_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("global.db");
        assert!(load_global_policy_skills(&path).await.is_empty());
        let pool = ax_global_db::open_and_init(&path).await.unwrap();
        let first = GlobalDbStamp::read(&path);
        assert!(first.main.is_some());
        assert!(load_global_policy_skills(&path).await.is_empty());
        let cached = GLOBAL_SKILLS
            .lock()
            .unwrap()
            .as_ref()
            .map(|(s, _)| s.clone());
        assert_eq!(cached.as_ref(), Some(&first), "the read was not cached");

        sqlx::query("CREATE TABLE cache_probe (x INTEGER)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO cache_probe VALUES (1)")
            .execute(&pool)
            .await
            .unwrap();
        assert_ne!(
            GlobalDbStamp::read(&path),
            first,
            "a write must change the stamp"
        );
        pool.close().await;
    }
}

#[cfg(test)]
mod index_check_tests {
    use super::*;

    /// A sync that finds nothing to change still confirms the index current:
    /// `last_checked` moves, `last_updated` (the newest node write) does not.
    #[tokio::test]
    async fn a_sync_without_changes_records_the_check() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join("src/app.ts"),
            "export function a() { return 1; }\n",
        )
        .unwrap();
        let mut ax = Ax::init(root).await.unwrap();
        let quiet = IndexOptions {
            quiet: true,
            ..IndexOptions::default()
        };
        ax.index_all(quiet.clone(), None).await.unwrap();
        let first = ax.get_stats().await.unwrap();
        let first_check = first.last_checked.expect("index_all records a check");

        std::thread::sleep(std::time::Duration::from_millis(5));
        let synced = ax.sync(quiet, None).await.unwrap();
        assert_eq!(synced.files_indexed, 0);
        let second = ax.get_stats().await.unwrap();
        assert_eq!(second.last_updated, first.last_updated, "nothing changed");
        assert!(
            second.last_checked.unwrap() > first_check,
            "but the check moved"
        );
    }
}

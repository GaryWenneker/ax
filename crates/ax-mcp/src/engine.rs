//! Shared MCP engine with lazy Ax initialization.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use ax_context::directory::find_nearest_ax_root;
use ax_core::Ax;
use ax_extraction::orchestrator::IndexOptions;
use ax_offline::Spool;
use sqlx::SqlitePool;
use tokio::sync::Mutex;

use crate::chat_session::TurnCounter;
use crate::policy_session::PolicySessions;

async fn seed_memories_if_empty(pool: &SqlitePool, project_root: &Path) {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM memories")
        .fetch_one(pool)
        .await
        .unwrap_or(-1);
    if count != 0 {
        return;
    }
    if project_root.join(".git").exists() {
        match ax_memory::capture_git_history(pool, project_root, 100).await {
            Ok(r) => {
                eprintln!(
                    "{}",
                    ax_usage::format_ax_tagged(format!(
                        "auto-seeded memory vault: {} captured, {} trivial skipped",
                        r.captured, r.skipped_trivial
                    ))
                );
                return;
            }
            Err(e) => eprintln!(
                "{}",
                ax_usage::format_ax_tagged(format!(
                    "git memory seed failed, falling back to graph: {e}"
                ))
            ),
        }
    }
    match ax_memory::seed_from_graph(pool).await {
        Ok(n) if n > 0 => eprintln!(
            "{}",
            ax_usage::format_ax_tagged(format!(
                "auto-seeded memory vault from graph: {n} memories"
            ))
        ),
        Ok(_) => {}
        Err(e) => eprintln!(
            "{}",
            ax_usage::format_ax_tagged(format!("graph memory seed failed: {e}"))
        ),
    }
}

/// Work that reconciles the index with the filesystem for one project root.
type CatchUpRunner = Arc<
    dyn Fn(PathBuf) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>
        + Send
        + Sync,
>;

/// Seeds an empty memory vault, then syncs files changed while no server ran.
///
/// Runs on its own Ax handle so the engine's handle keeps answering requests.
async fn run_catch_up(root: PathBuf) {
    let mut ax = match Ax::open(&root).await {
        Ok(ax) => ax,
        Err(e) => {
            tracing::warn!("connect-time catch-up could not open the project: {}", e);
            return;
        }
    };
    seed_memories_if_empty(ax.db_pool(), &root).await;
    let opts = IndexOptions {
        quiet: true,
        ..IndexOptions::default()
    };
    match ax.sync(opts, None).await {
        Ok(result) if result.files_indexed > 0 => {
            catch_up_results()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(root.clone(), (result.files_indexed, result.duration_ms));
            tracing::info!(
                "connect-time catch-up: synced {} file(s) in {}ms",
                result.files_indexed,
                result.duration_ms
            );
        }
        Ok(_) => {}
        Err(e) => tracing::warn!("connect-time catch-up failed: {}", e),
    }
}

/// Seeds the memory vault of a project that has none yet, from its git
/// history or else from its graph. The remote server runs this once per
/// registered project at startup, since its engines start no catch-up.
pub async fn seed_project_memories(root: PathBuf) {
    match Ax::open(&root).await {
        Ok(ax) => seed_memories_if_empty(ax.db_pool(), &root).await,
        Err(e) => tracing::warn!("memory seed could not open the project: {}", e),
    }
}

/// What a finished catch-up synced, per root, until an `ax_sync` or `ax_index`
/// reply reports it. That call waits for the catch-up and then finds nothing
/// left to do, so without this it answered "Synced 0 file(s)" after the
/// catch-up had just re-indexed every changed file (`ax tool ax_sync`).
fn catch_up_results() -> &'static std::sync::Mutex<std::collections::HashMap<PathBuf, (u32, u64)>> {
    static RESULTS: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<PathBuf, (u32, u64)>>,
    > = std::sync::OnceLock::new();
    RESULTS.get_or_init(Default::default)
}

/// Adds what the catch-up of `root` synced to an `ax_sync` or `ax_index` reply, once.
fn add_catch_up_result(root: &Path, mut value: serde_json::Value) -> serde_json::Value {
    let Some((files, ms)) = catch_up_results()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(root)
    else {
        return value;
    };
    let Some(obj) = value.as_object_mut() else {
        return value;
    };
    obj.insert("catchUpFilesIndexed".into(), files.into());
    obj.insert("catchUpDurationMs".into(), ms.into());
    if let Some(own) = obj.get("filesIndexed").and_then(|v| v.as_u64()) {
        obj.insert("filesIndexed".into(), (own + u64::from(files)).into());
    }
    if let Some(text) = obj.get("text").and_then(|t| t.as_str()) {
        let text = format!(
            "{text}\nThe startup catch-up synced {files} file(s) in {ms}ms just before this call."
        );
        obj.insert("text".into(), serde_json::Value::String(text));
    }
    value
}

fn default_catch_up_runner() -> CatchUpRunner {
    Arc::new(|root| Box::pin(run_catch_up(root)))
}

/// The connect-time catch-up of one project root, shared by every engine of
/// this process: it runs once per root, not once per engine.
#[derive(Clone)]
struct CatchUp {
    running: Arc<AtomicBool>,
    /// Held by the catch-up while it runs; a sync or index call waits for it.
    lock: Arc<Mutex<()>>,
}

fn catch_ups() -> &'static std::sync::Mutex<std::collections::HashMap<PathBuf, CatchUp>> {
    static CATCH_UPS: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<PathBuf, CatchUp>>,
    > = std::sync::OnceLock::new();
    CATCH_UPS.get_or_init(Default::default)
}

/// Tools that sync or index the project themselves, and so wait for a running
/// catch-up instead of contending with it for the project's file lock.
fn waits_for_catch_up(tool: &str) -> bool {
    matches!(tool, "ax_sync" | "ax_index")
}

/// How a tool depends on the stored policy. The one place that classifies
/// tools for the stdio server, the remote server and in-process calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyNeed {
    /// Does not read policy, or only reports it (`ax_status`): no refresh.
    None,
    /// Matches policy for an agent: refresh, waiting at most the budget.
    Fresh,
    /// Enforces or changes policy (`ax_guard`, `ax_policy_capture`): wait for
    /// the refresh up to [`policy_exact_budget`]; past it the reply says the
    /// policy is still refreshing, so outdated rules are never used silently.
    Exact,
}

/// The policy need of `tool` (see [`PolicyNeed`]).
pub fn policy_need(tool: &str) -> PolicyNeed {
    match tool {
        "ax_guard" | "ax_policy_capture" => PolicyNeed::Exact,
        "ax_preflight" | "ax_rules" | "ax_skill" => PolicyNeed::Fresh,
        _ => PolicyNeed::None,
    }
}

/// How long an interactive policy tool waits for a policy refresh before it
/// answers from the last verified policy. `AX_POLICY_REFRESH_BUDGET_MS`
/// overrides it (50 to 30000, default 750).
pub fn policy_refresh_budget() -> std::time::Duration {
    let ms = std::env::var("AX_POLICY_REFRESH_BUDGET_MS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(750)
        .clamp(50, 30_000);
    std::time::Duration::from_millis(ms)
}

/// How long a guard or policy capture waits for a policy refresh. Longer than
/// [`policy_refresh_budget`], since these enforce or change policy, but still
/// bounded. `AX_POLICY_EXACT_BUDGET_MS` overrides it (100 to 120000, default 10000).
pub fn policy_exact_budget() -> std::time::Duration {
    let ms = std::env::var("AX_POLICY_EXACT_BUDGET_MS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(10_000)
        .clamp(100, 120_000);
    std::time::Duration::from_millis(ms)
}

/// Outcome of [`McpEngine::refresh_policy`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyRefresh {
    NotNeeded,
    /// The policy is verified against its sources.
    Done(ax_policy::PolicyFreshness),
    /// The refresh is still running in the background; the call answers from
    /// the policy as last verified.
    Pending {
        budget_ms: u64,
    },
}

impl PolicyRefresh {
    /// Adds `policyFreshness` to an object reply when the policy could not be
    /// verified within the budget, so the agent knows. A verified policy adds
    /// nothing.
    pub fn annotate(&self, mut value: serde_json::Value) -> serde_json::Value {
        let PolicyRefresh::Pending { budget_ms } = self else {
            return value;
        };
        let Some(obj) = value.as_object_mut() else {
            return value;
        };
        obj.insert(
            "policyFreshness".into(),
            serde_json::json!({"state": "refreshing", "budgetMs": budget_ms}),
        );
        if let Some(text) = obj.get("text").and_then(|t| t.as_str()) {
            let text = format!(
                "{text}\n### Policy refresh: in progress\nA policy change is still being imported (over {budget_ms} ms). Rules above are the last verified policy; call again to get the update.\n"
            );
            obj.insert("text".into(), serde_json::Value::String(text));
        }
        value
    }
}

pub struct McpEngine {
    remote: bool,
    /// Who causes the calls on this engine; an observer's reads are not recorded.
    event_source: crate::event_source::EventSource,
    ax: Arc<Mutex<Option<Ax>>>,
    project_root: Option<PathBuf>,
    catch_up_started: Arc<AtomicBool>,
    /// The process-wide catch-up of this engine's root, once it started.
    catch_up: Option<CatchUp>,
    catch_up_runner: CatchUpRunner,
    policy_sessions: PolicySessions,
    turns: TurnCounter,
    /// How many times this engine opened an `Ax` handle.
    opens: u64,
    /// How calls on this engine reach ax, as the call log records it: `mcp`
    /// (default) or `cli` for `ax tool`, which runs the same pipeline in-process.
    transport: &'static str,
    /// What the client of the current request set `AX_MCP_TOOLS` to, once its
    /// proxy said so (the inner `None`: not set). `None`: this process's own.
    client_tools: Option<Option<String>>,
}

/// True when the project's spool holds events waiting for import. Cheap: it
/// stops at the first directory entry and creates nothing.
fn offline_work_waiting(root: &Path) -> bool {
    let spool = Spool::root_for(root);
    let has_entry = |dir: &str| {
        std::fs::read_dir(spool.join(dir))
            .map(|mut it| it.next().is_some())
            .unwrap_or(false)
    };
    has_entry("pending") || has_entry("processing")
}

/// Offline spool triggers of a local MCP server (resilient memory, SPEC.md
/// section 5.2): once when the server opens the project, which is also what
/// an agent's reconnect is (a new stdio server), then every
/// `sync_interval_seconds` while it runs. `ax.json` `"offline"` decides; it
/// is read again every round, so a change needs no restart. One worker per
/// project root per process.
///
/// The worker starts after the connect-time index catch-up and runs only
/// when events wait: it never creates the spool or writes a snapshot on its
/// own (preflight does), so an idle project costs a directory read per round
/// and the catch-up never competes with an import.
fn start_offline_worker(root: PathBuf, pool: sqlx::SqlitePool, catch_up: Option<Arc<AtomicBool>>) {
    use ax_offline::Trigger;
    static STARTED: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<PathBuf>>> =
        std::sync::OnceLock::new();
    let first = STARTED
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(root.clone());
    if !first {
        return;
    }
    tokio::spawn(async move {
        if let Some(running) = catch_up {
            while running.load(Ordering::SeqCst) {
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            }
        }
        let config = ax_offline::config::load(&root).config;
        let trigger = if config.trigger_allowed(Trigger::Startup) {
            Trigger::Startup
        } else {
            Trigger::Reconnect
        };
        if offline_work_waiting(&root) {
            let _ = ax_usage::offline::sync_for(&root, &pool, trigger).await;
        }
        loop {
            let config = ax_offline::config::load(&root).config;
            let wait = if config.trigger_allowed(Trigger::Periodic) {
                config.sync_interval_seconds
            } else {
                60
            };
            tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
            if !offline_work_waiting(&root) {
                continue;
            }
            if let Some(result) = ax_usage::offline::sync_for(&root, &pool, Trigger::Periodic).await
            {
                if let ax_memory::offline::SyncOutcome::Ran(report) = &result.outcome {
                    crate::verbose::push_line(format!("offline periodic sync {report:?}"));
                }
            }
        }
    });
}

impl Default for McpEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl McpEngine {
    pub fn new() -> Self {
        Self {
            remote: false,
            event_source: crate::event_source::EventSource::Agent,
            ax: Arc::new(Mutex::new(None)),
            project_root: None,
            catch_up_started: Arc::new(AtomicBool::new(false)),
            catch_up: None,
            catch_up_runner: default_catch_up_runner(),
            policy_sessions: PolicySessions::default(),
            turns: TurnCounter::default(),
            opens: 0,
            transport: "mcp",
            client_tools: None,
        }
    }

    pub fn with_project_root(project_root: PathBuf) -> Self {
        Self {
            remote: false,
            event_source: crate::event_source::EventSource::Agent,
            ax: Arc::new(Mutex::new(None)),
            project_root: Some(project_root),
            catch_up_started: Arc::new(AtomicBool::new(false)),
            catch_up: None,
            catch_up_runner: default_catch_up_runner(),
            policy_sessions: PolicySessions::default(),
            turns: TurnCounter::default(),
            opens: 0,
            transport: "mcp",
            client_tools: None,
        }
    }

    /// Start the debounced file watcher and connect-time catch-up background services.
    pub fn start_background_services(project_root: &Path) {
        drop(Ax::spawn_background_watch_as(
            project_root.to_path_buf(),
            "mcp",
        ));
        ax_usage::spawn_ensure_daily_pricing_sync();
        ax_usage::warm_tokenizer();
    }

    pub fn policy_sessions(&mut self) -> &mut PolicySessions {
        &mut self.policy_sessions
    }

    /// Remote conversations must never inherit a local Cursor hook's chat ID.
    ///
    /// A remote engine starts no catch-up: at startup the remote server seeds
    /// each registered project's empty memory vault, and its background watch
    /// syncs the project and keeps it current, so a session never starts index
    /// work of its own.
    pub fn for_remote(project_root: PathBuf) -> Self {
        let mut engine = Self::with_project_root(project_root);
        engine.remote = true;
        engine
    }

    pub fn is_remote(&self) -> bool {
        self.remote
    }

    /// Who causes the calls on this engine (see `event_source`).
    pub fn event_source(&self) -> crate::event_source::EventSource {
        self.event_source
    }

    /// Set per request by the remote server from the request's
    /// `x-ax-event-source` header.
    pub fn set_event_source(&mut self, source: crate::event_source::EventSource) {
        self.event_source = source;
    }

    /// Set per request by the daemon, which serves every client of a project on
    /// one engine: what this request's client set `AX_MCP_TOOLS` to, when its
    /// proxy passed that on (`tool_filter::client_announcement`).
    pub fn set_client_tools(&mut self, tools: Option<Option<String>>) {
        self.client_tools = tools;
    }

    /// `AX_MCP_TOOLS` for the caller of this request: the client's own value
    /// when the daemon knows it, otherwise this process's.
    pub(crate) fn tools_setting(&self) -> Option<String> {
        match &self.client_tools {
            Some(tools) => tools.clone(),
            None => crate::tool_filter::tools_setting_from_env(),
        }
    }

    /// Which tools `tools/list` shows the caller of this request. A remote
    /// caller never gets the lean catalog (`tool_filter::without_lean`).
    pub(crate) fn tool_allowlist(&self) -> Option<std::collections::HashSet<String>> {
        let allowlist =
            crate::tool_filter::resolve_tool_allowlist_from(self.tools_setting().as_deref());
        if self.remote {
            crate::tool_filter::without_lean(allowlist)
        } else {
            allowlist
        }
    }

    /// What this engine knows about `chat` that a later process needs to answer
    /// like the same MCP connection: rule and skill bodies already delivered, the
    /// graph reuse namespace and the preflight turns since the last session write.
    pub fn export_chat_state(&self, chat: &str) -> serde_json::Value {
        serde_json::json!({
            "connection": self.policy_sessions.snapshot(),
            "turns": self.turns.count(chat),
        })
    }

    /// Restore what [`Self::export_chat_state`] saved. Unknown or broken state is ignored.
    pub fn import_chat_state(&mut self, chat: &str, state: &serde_json::Value) {
        if let Some(connection) = state
            .get("connection")
            .cloned()
            .and_then(|c| serde_json::from_value(c).ok())
        {
            self.policy_sessions.restore(connection);
        }
        if let Some(turns) = state.get("turns").and_then(serde_json::Value::as_u64) {
            self.turns
                .set_count(chat, turns.min(u64::from(u32::MAX)) as u32);
        }
    }

    /// The transport the call log records for this engine's calls.
    pub fn transport(&self) -> &'static str {
        self.transport
    }

    /// Record this engine's calls under `transport` (`cli` for `ax tool`).
    pub fn set_transport(&mut self, transport: &'static str) {
        self.transport = transport;
    }

    /// Preflight turns per chat since its last `ax_session` write.
    pub fn turns(&mut self) -> &mut TurnCounter {
        &mut self.turns
    }

    pub async fn ensure_initialized(&mut self) -> Result<(), String> {
        if self.ax.lock().await.is_some() {
            return Ok(());
        }
        let root = if let Some(r) = &self.project_root {
            r.clone()
        } else {
            let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
            find_nearest_ax_root(&cwd).unwrap_or(cwd)
        };
        self.project_root = Some(root.clone());
        let ax = self.open_handle(&root).await?;
        let pool = ax.db_pool().clone();
        *self.ax.lock().await = Some(ax);
        self.start_catch_up(root.clone());
        if !self.remote {
            let catch_up = self.catch_up.as_ref().map(|c| c.running.clone());
            start_offline_worker(root, pool, catch_up);
        }
        Ok(())
    }

    /// Starts the connect-time catch-up in the background, so the request that
    /// opened the handle is answered without waiting for it. It runs once per
    /// project root in this process; a later engine for the same root joins
    /// the one already started. Remote engines start none.
    fn start_catch_up(&mut self, root: PathBuf) {
        if self.catch_up_started.swap(true, Ordering::SeqCst) || self.remote {
            return;
        }
        let mut started = catch_ups().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = started.get(&root) {
            self.catch_up = Some(existing.clone());
            return;
        }
        let catch_up = CatchUp {
            running: Arc::new(AtomicBool::new(true)),
            lock: Arc::new(Mutex::new(())),
        };
        // A new mutex is free; holding its guard from here on means a sync or
        // index call cannot slip in before the task starts.
        let Ok(held) = Arc::clone(&catch_up.lock).try_lock_owned() else {
            return;
        };
        started.insert(root.clone(), catch_up.clone());
        drop(started);
        self.catch_up = Some(catch_up.clone());
        let work = (self.catch_up_runner)(root);
        tokio::spawn(async move {
            /// Clears the flag and releases the lock also when the catch-up panics.
            struct Done {
                running: Arc<AtomicBool>,
                _held: tokio::sync::OwnedMutexGuard<()>,
            }
            impl Drop for Done {
                fn drop(&mut self) {
                    self.running.store(false, Ordering::SeqCst);
                }
            }
            let _done = Done {
                running: catch_up.running,
                _held: held,
            };
            work.await;
        });
    }

    /// True while the connect-time catch-up sync is still running.
    pub fn catch_up_running(&self) -> bool {
        self.catch_up
            .as_ref()
            .is_some_and(|c| c.running.load(Ordering::SeqCst))
    }

    /// Waits for a running catch-up before a tool that syncs or indexes the
    /// project itself, so the two do not contend for the project's file lock.
    pub async fn wait_for_catch_up(&self, tool: &str) {
        if !waits_for_catch_up(tool) {
            return;
        }
        if let Some(catch_up) = &self.catch_up {
            drop(catch_up.lock.lock().await);
        }
    }

    /// Marks an `ax_status` reply while the catch-up sync still runs, so an agent
    /// knows the index may not show files changed while no server ran yet.
    pub fn note_catch_up(&self, tool: &str, mut value: serde_json::Value) -> serde_json::Value {
        if waits_for_catch_up(tool) {
            return match &self.project_root {
                Some(root) => add_catch_up_result(root, value),
                None => value,
            };
        }
        if tool != "ax_status" || !self.catch_up_running() {
            return value;
        }
        let Some(obj) = value.as_object_mut() else {
            return value;
        };
        obj.insert("catchUp".into(), serde_json::Value::from("running"));
        if let Some(text) = obj.get("text").and_then(|t| t.as_str()) {
            let text = format!(
                "{text}\n### Catch-up sync: in progress\nFiles changed while no ax server ran are still being indexed.\n"
            );
            obj.insert("text".into(), serde_json::Value::String(text));
        }
        value
    }

    /// Brings the stored policy up to date and waits for it, however long it
    /// takes. See [`Self::refresh_policy`].
    pub async fn ensure_policy_fresh(&mut self) -> Result<(), String> {
        self.refresh_policy(PolicyNeed::Exact).await.map(|_| ())
    }

    /// Policy freshness on the engine's one Ax handle.
    ///
    /// Opens the handle when there is none yet and reopens it only when the
    /// database file was replaced on disk. The refresh itself
    /// ([`ax_policy::ensure_policy_fresh`]) runs without the engine lock, so
    /// other calls on this engine are not held up behind a policy scan or a
    /// busy database; it runs only when a policy source or a stored row changed.
    ///
    /// [`PolicyNeed::Fresh`] waits at most [`policy_refresh_budget`],
    /// [`PolicyNeed::Exact`] at most [`policy_exact_budget`]; a refresh that
    /// takes longer keeps running in the background and the call returns
    /// [`PolicyRefresh::Pending`], which the reply reports.
    pub async fn refresh_policy(&mut self, need: PolicyNeed) -> Result<PolicyRefresh, String> {
        if need == PolicyNeed::None {
            self.ensure_initialized().await?;
            self.reopen_if_replaced().await?;
            return Ok(PolicyRefresh::NotNeeded);
        }
        let root = if let Some(r) = &self.project_root {
            r.clone()
        } else {
            let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
            find_nearest_ax_root(&cwd).ok_or_else(|| "no ax project root".to_string())?
        };
        self.project_root = Some(root.clone());
        if self.ax.lock().await.is_none() {
            let ax = self.open_handle(&root).await?;
            *self.ax.lock().await = Some(ax);
            self.start_catch_up(root.clone());
        } else {
            self.reopen_if_replaced().await?;
        }
        let waited = std::time::Instant::now();
        let pool = {
            let guard = self.ax.lock().await;
            guard
                .as_ref()
                .ok_or("ax not initialized")?
                .db_pool()
                .clone()
        };
        crate::perf::record_since("engine_lock_wait", waited);
        // Every wait is bounded. The stored rows are the policy as last
        // imported (by this or an earlier process), so a refresh stuck behind a
        // long writer (a catch-up sync after a restart) never stalls a call: it
        // finishes in the background and the reply says so.
        let started = std::time::Instant::now();
        // A task of its own: a refresh cut off by the budget finishes instead of
        // being dropped part way, and never leaves a transaction open.
        let mut refresh =
            tokio::spawn(async move { ax_policy::ensure_policy_fresh(&pool, &root).await });
        let budget = match need {
            PolicyNeed::None | PolicyNeed::Fresh => policy_refresh_budget(),
            PolicyNeed::Exact => policy_exact_budget(),
        };
        let joined = match tokio::time::timeout(budget, &mut refresh).await {
            Ok(joined) => joined,
            Err(_) => {
                crate::perf::record_since("policy_refresh_pending", started);
                crate::perf::warn_repeated(
                    "policy_refresh_pending",
                    &format!(
                        "policy refresh still running after {} ms (a writer holds the database); the call uses the stored policy",
                        budget.as_millis()
                    ),
                );
                return Ok(PolicyRefresh::Pending {
                    budget_ms: budget.as_millis() as u64,
                });
            }
        };
        let freshness = joined
            .map_err(|e| format!("policy refresh task failed: {e}"))?
            .map_err(|e| e.to_string())?;
        crate::perf::record_since("policy_freshness", started);
        if freshness.refreshed {
            crate::perf::record("policy_refresh", freshness.refresh_ms as f64);
        }
        Ok(PolicyRefresh::Done(freshness))
    }

    async fn open_handle(&mut self, root: &Path) -> Result<Ax, String> {
        let ax = Ax::open(root).await.map_err(|e| e.to_string())?;
        self.opens += 1;
        Ok(ax)
    }

    pub async fn reopen_if_replaced(&mut self) -> Result<bool, String> {
        let mut guard = self.ax.lock().await;
        if let Some(ax) = guard.as_mut() {
            ax.reopen_if_replaced().await.map_err(|e| e.to_string())
        } else {
            Ok(false)
        }
    }

    pub async fn lock_ax(&self) -> tokio::sync::MutexGuard<'_, Option<Ax>> {
        self.ax.lock().await
    }

    pub fn project_root(&self) -> Option<&PathBuf> {
        self.project_root.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn project() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir_all(&root).unwrap();
        drop(Ax::init(&root).await.expect("init ax project"));
        let root = root.canonicalize().unwrap();
        (dir, root)
    }

    /// A catch-up that never finishes, like a sync of thousands of files.
    fn stalled_catch_up() -> CatchUpRunner {
        Arc::new(|_root| Box::pin(std::future::pending::<()>()))
    }

    #[tokio::test]
    async fn first_request_does_not_wait_for_the_catch_up_sync() {
        let _env = crate::test_env::shared().await;
        let (_dir, root) = project().await;
        let mut engine = McpEngine::with_project_root(root);
        engine.catch_up_runner = stalled_catch_up();
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            engine.ensure_initialized(),
        )
        .await
        .expect("ensure_initialized waited for the catch-up")
        .expect("initialized");
        assert!(engine.lock_ax().await.is_some());
        assert!(engine.catch_up_running());
    }

    #[test]
    fn a_sync_reply_reports_what_the_catch_up_synced_once() {
        let root = PathBuf::from("/tmp/ax-catch-up-report-test");
        catch_up_results()
            .lock()
            .unwrap()
            .insert(root.clone(), (1314, 540_000));
        let reply = serde_json::json!({"text": "Synced 0 file(s) in 113ms", "filesIndexed": 0});
        let noted = add_catch_up_result(&root, reply.clone());
        assert_eq!(noted["filesIndexed"], 1314);
        assert_eq!(noted["catchUpFilesIndexed"], 1314);
        assert!(noted["text"]
            .as_str()
            .unwrap()
            .contains("catch-up synced 1314 file(s)"));
        assert_eq!(
            add_catch_up_result(&root, reply.clone()),
            reply,
            "reported once"
        );
    }

    fn no_catch_up() -> CatchUpRunner {
        Arc::new(|_root| Box::pin(async {}))
    }

    #[tokio::test]
    async fn a_policy_tool_first_also_starts_the_catch_up() {
        let _env = crate::test_env::shared().await;
        let (_dir, root) = project().await;
        let mut engine = McpEngine::with_project_root(root);
        engine.catch_up_runner = stalled_catch_up();
        engine.ensure_policy_fresh().await.expect("policy fresh");
        assert!(engine.catch_up_running());
        // A later first non-policy call does not start a second catch-up.
        engine.ensure_initialized().await.expect("initialized");
        assert!(engine.catch_up_started.load(Ordering::SeqCst));
    }

    fn counting_catch_up(count: Arc<std::sync::atomic::AtomicUsize>) -> CatchUpRunner {
        Arc::new(move |_root| {
            count.fetch_add(1, Ordering::SeqCst);
            Box::pin(std::future::pending::<()>())
        })
    }

    #[tokio::test]
    async fn remote_engines_start_no_catch_up() {
        let _env = crate::test_env::shared().await;
        let (_dir, root) = project().await;
        let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        for _ in 0..4 {
            let mut engine = McpEngine::for_remote(root.clone());
            engine.catch_up_runner = counting_catch_up(Arc::clone(&count));
            engine.ensure_initialized().await.expect("initialized");
            engine.ensure_policy_fresh().await.expect("policy fresh");
            assert!(!engine.catch_up_running());
        }
        assert_eq!(
            count.load(Ordering::SeqCst),
            0,
            "a remote session started a catch-up"
        );
    }

    #[tokio::test]
    async fn engines_of_one_project_share_a_single_catch_up() {
        let _env = crate::test_env::shared().await;
        let (_dir, root) = project().await;
        let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut engines = Vec::new();
        for _ in 0..4 {
            let mut engine = McpEngine::with_project_root(root.clone());
            engine.catch_up_runner = counting_catch_up(Arc::clone(&count));
            engine.ensure_initialized().await.expect("initialized");
            assert!(engine.catch_up_running());
            engines.push(engine);
        }
        assert_eq!(
            count.load(Ordering::SeqCst),
            1,
            "each engine started its own catch-up"
        );
    }

    #[tokio::test]
    async fn sync_and_index_calls_wait_for_the_catch_up() {
        let _env = crate::test_env::shared().await;
        let (_dir, root) = project().await;
        let mut engine = McpEngine::with_project_root(root);
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let rx = Arc::new(std::sync::Mutex::new(Some(rx)));
        engine.catch_up_runner = Arc::new(move |_root| {
            let rx = rx.lock().unwrap().take();
            Box::pin(async move {
                if let Some(rx) = rx {
                    let _ = rx.await;
                }
            })
        });
        engine.ensure_initialized().await.expect("initialized");
        let short = std::time::Duration::from_millis(200);
        for tool in ["ax_sync", "ax_index"] {
            assert!(
                tokio::time::timeout(short, engine.wait_for_catch_up(tool))
                    .await
                    .is_err(),
                "{tool} did not wait for the running catch-up"
            );
        }
        tokio::time::timeout(short, engine.wait_for_catch_up("ax_search"))
            .await
            .expect("a read-only tool waited for the catch-up");
        tx.send(()).unwrap();
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            engine.wait_for_catch_up("ax_sync"),
        )
        .await
        .expect("ax_sync still waited after the catch-up finished");
        assert!(!engine.catch_up_running());
    }

    #[tokio::test]
    async fn the_catch_up_flag_clears_when_the_sync_finishes() {
        let _env = crate::test_env::shared().await;
        let (_dir, root) = project().await;
        let mut engine = McpEngine::with_project_root(root);
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let rx = Arc::new(std::sync::Mutex::new(Some(rx)));
        engine.catch_up_runner = Arc::new(move |_root| {
            let rx = rx.lock().unwrap().take();
            Box::pin(async move {
                if let Some(rx) = rx {
                    let _ = rx.await;
                }
            })
        });
        engine.ensure_initialized().await.expect("initialized");
        assert!(engine.catch_up_running());
        let status = serde_json::json!({"text": "## ax Status\n"});
        let noted = engine.note_catch_up("ax_status", status.clone());
        assert_eq!(noted["catchUp"], "running");
        assert!(noted["text"]
            .as_str()
            .unwrap()
            .contains("Catch-up sync: in progress"));
        assert_eq!(engine.note_catch_up("ax_search", status.clone()), status);
        tx.send(()).unwrap();
        for _ in 0..100 {
            if !engine.catch_up_running() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(!engine.catch_up_running());
        assert_eq!(engine.note_catch_up("ax_status", status.clone()), status);
    }

    #[tokio::test]
    async fn the_real_catch_up_indexes_files_changed_while_no_server_ran() {
        let _env = crate::test_env::shared().await;
        let (_dir, root) = project().await;
        std::fs::write(root.join("late.rs"), "pub fn written_while_offline() {}\n").unwrap();
        run_catch_up(root.clone()).await;
        let mut ax = Ax::open(&root).await.unwrap();
        let found = crate::tools::ToolHandler::call_tool(
            &mut ax,
            "ax_search",
            serde_json::json!({"query": "written_while_offline"}),
        )
        .await
        .expect("ax_search");
        assert!(
            found.to_string().contains("written_while_offline"),
            "{found}"
        );
    }

    #[tokio::test]
    async fn a_remote_project_with_an_empty_vault_gets_seeded_memories() {
        let _env = crate::test_env::shared().await;
        let (_dir, root) = project().await;
        std::fs::write(root.join("lib.rs"), "pub fn seeded_from_the_graph() {}\n").unwrap();
        let mut ax = Ax::open(&root).await.unwrap();
        ax.sync(
            IndexOptions {
                quiet: true,
                ..IndexOptions::default()
            },
            None,
        )
        .await
        .unwrap();
        let memories = |pool: SqlitePool| async move {
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM memories")
                .fetch_one(&pool)
                .await
                .unwrap()
        };
        // Start from an empty vault, whatever indexing stored.
        sqlx::query("DELETE FROM memories")
            .execute(ax.db_pool())
            .await
            .unwrap();
        assert_eq!(memories(ax.db_pool().clone()).await, 0);
        seed_project_memories(root.clone()).await;
        let seeded = memories(ax.db_pool().clone()).await;
        assert!(seeded > 0, "the empty vault was not seeded");
        // A vault that holds memories is left alone.
        seed_project_memories(root).await;
        assert_eq!(memories(ax.db_pool().clone()).await, seeded);
    }

    #[test]
    fn status_is_read_only_and_guards_wait_for_the_policy() {
        assert_eq!(policy_need("ax_status"), PolicyNeed::None);
        assert_eq!(policy_need("ax_search"), PolicyNeed::None);
        assert_eq!(policy_need("ax_preflight"), PolicyNeed::Fresh);
        assert_eq!(policy_need("ax_rules"), PolicyNeed::Fresh);
        assert_eq!(policy_need("ax_skill"), PolicyNeed::Fresh);
        assert_eq!(policy_need("ax_guard"), PolicyNeed::Exact);
        assert_eq!(policy_need("ax_policy_capture"), PolicyNeed::Exact);
    }

    fn warnings_of(key: &str) -> u64 {
        crate::perf::snapshot()["warnings"][key]["count"]
            .as_u64()
            .unwrap_or(0)
    }

    /// The production report: every ~30 s `ensure_policy_fresh failed (tool
    /// ax_status continues): database is locked`. Status runs no policy refresh
    /// now, so a writer holding the lock neither fails nor slows it.
    #[tokio::test]
    async fn status_answers_at_once_while_another_connection_writes() {
        let _env = crate::test_env::shared().await;
        let (_dir, root) = project().await;
        let mut engine = McpEngine::with_project_root(root.clone());
        engine.catch_up_runner = no_catch_up();
        engine.ensure_initialized().await.expect("initialized");
        let other = Ax::open(&root).await.expect("second handle");
        let mut writer = other.db_pool().acquire().await.unwrap();
        sqlx::query("BEGIN IMMEDIATE")
            .execute(&mut *writer)
            .await
            .unwrap();
        let before = warnings_of("ensure_policy_fresh");
        for _ in 0..5 {
            let status = tokio::time::timeout(
                std::time::Duration::from_secs(2),
                crate::invoke::call_tool(&mut engine, "ax_status", serde_json::json!({})),
            )
            .await
            .expect("ax_status waited for the writer")
            .expect("ax_status");
            assert!(status["text"].as_str().unwrap_or("").contains("Status"));
        }
        assert_eq!(warnings_of("ensure_policy_fresh"), before);
        sqlx::query("ROLLBACK").execute(&mut *writer).await.unwrap();
    }

    /// Admin polling and agent sessions side by side, while another connection
    /// writes in short transactions: no call fails and no refresh warning is logged.
    #[tokio::test]
    async fn concurrent_status_and_rules_calls_under_a_writer_loop() {
        let _env = crate::test_env::shared().await;
        let (_dir, root) = project().await;
        let stop = Arc::new(AtomicBool::new(false));
        let writer = {
            let root = root.clone();
            let stop = Arc::clone(&stop);
            tokio::spawn(async move {
                let ax = Ax::open(&root).await.expect("writer handle");
                let pool = ax.db_pool().clone();
                sqlx::query("CREATE TABLE IF NOT EXISTS contention_probe (n INTEGER)")
                    .execute(&pool)
                    .await
                    .unwrap();
                let mut writes = 0u64;
                while !stop.load(Ordering::SeqCst) {
                    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
                    sqlx::query("INSERT INTO contention_probe (n) VALUES (1)")
                        .execute(&mut *tx)
                        .await
                        .unwrap();
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                    tx.commit().await.unwrap();
                    writes += 1;
                }
                writes
            })
        };
        let before = warnings_of("ensure_policy_fresh");
        let clients = (0..8).map(|i| {
            let root = root.clone();
            tokio::spawn(async move {
                let mut engine = McpEngine::with_project_root(root);
                engine.catch_up_runner = no_catch_up();
                let tool = if i % 2 == 0 { "ax_status" } else { "ax_rules" };
                for _ in 0..15 {
                    crate::invoke::call_tool(&mut engine, tool, serde_json::json!({}))
                        .await
                        .unwrap_or_else(|e| panic!("{tool} failed: {e}"));
                }
            })
        });
        for client in clients.collect::<Vec<_>>() {
            client.await.expect("client panicked");
        }
        stop.store(true, Ordering::SeqCst);
        assert!(writer.await.unwrap() > 0, "the writer never wrote");
        assert_eq!(warnings_of("ensure_policy_fresh"), before);
    }

    #[tokio::test]
    async fn a_policy_change_is_visible_to_the_next_rules_call() {
        let _env = crate::test_env::shared().await;
        let (_dir, root) = project().await;
        let mut engine = McpEngine::with_project_root(root.clone());
        engine.catch_up_runner = no_catch_up();
        crate::invoke::call_tool(&mut engine, "ax_rules", serde_json::json!({}))
            .await
            .expect("first rules call");
        let dir = ax_policy::agents_share::agents_dir(&root).join(ax_policy::paths::RULES_DIR);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("edited-on-disk.mdc"),
            "---\nid: edited-on-disk\nlevel: CRITICAL\nalwaysApply: true\n---\nWritten by an editor.\n",
        )
        .unwrap();
        // A refresh over the budget answers "refreshing"; the documented
        // remedy is to call again.
        let mut listed = serde_json::Value::Null;
        for _ in 0..50 {
            listed = crate::invoke::call_tool(&mut engine, "ax_rules", serde_json::json!({}))
                .await
                .expect("second rules call");
            if listed.get("policyFreshness").is_none() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        assert!(listed.to_string().contains("edited-on-disk"), "{listed}");
    }

    /// The 2026-12-02 hang: a preflight waited 356 s for a policy import stuck
    /// behind the daemon's catch-up sync. Every policy wait is bounded now.
    #[tokio::test]
    async fn a_policy_refresh_behind_a_long_writer_never_stalls_the_call() {
        let _env = crate::test_env::shared().await;
        let (_dir, root) = project().await;
        let mut engine = McpEngine::with_project_root(root.clone());
        engine.catch_up_runner = no_catch_up();
        // A changed policy, so the refresh has to write.
        let dir = ax_policy::agents_share::agents_dir(&root).join(ax_policy::paths::RULES_DIR);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("needs-a-write.mdc"),
            "---\nid: needs-a-write\nlevel: CRITICAL\nalwaysApply: true\n---\nBody.\n",
        )
        .unwrap();
        let other = Ax::open(&root).await.expect("second handle");
        let mut writer = other.db_pool().acquire().await.unwrap();
        sqlx::query("BEGIN IMMEDIATE")
            .execute(&mut *writer)
            .await
            .unwrap();
        let started = std::time::Instant::now();
        let refresh = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            engine.refresh_policy(PolicyNeed::Fresh),
        )
        .await
        .expect("the first preflight refresh waited for the writer")
        .expect("refresh");
        assert!(
            matches!(refresh, PolicyRefresh::Pending { .. }),
            "{refresh:?}"
        );
        assert!(started.elapsed() < policy_refresh_budget() + std::time::Duration::from_secs(2));
        let noted = refresh.annotate(serde_json::json!({"text": "rules"}));
        assert_eq!(noted["policyFreshness"]["state"], "refreshing");
        sqlx::query("ROLLBACK").execute(&mut *writer).await.unwrap();
    }

    #[tokio::test]
    async fn policy_tool_calls_keep_one_ax_handle() {
        let _env = crate::test_env::shared().await;
        let (_dir, root) = project().await;
        let mut engine = McpEngine::with_project_root(root);
        engine.catch_up_runner = no_catch_up();
        for _ in 0..3 {
            engine.ensure_policy_fresh().await.expect("policy fresh");
        }
        assert_eq!(engine.opens, 1, "policy calls reopened the database");
        assert!(engine.lock_ax().await.is_some());
    }

    #[tokio::test]
    async fn policy_tool_calls_see_rules_saved_by_another_process() {
        let _env = crate::test_env::shared().await;
        let (_dir, root) = project().await;
        let mut engine = McpEngine::with_project_root(root.clone());
        engine.catch_up_runner = no_catch_up();
        engine.ensure_policy_fresh().await.expect("policy fresh");
        // Another process (the CLI, another daemon) saves a rule with its own handle.
        let mut other = Ax::open(&root).await.expect("open second handle");
        let saved = crate::tools::ToolHandler::call_tool(
            &mut other,
            "ax_policy_capture",
            serde_json::json!({"action":"save","rule":{
                "frontmatter":{"id":"fresh-rule","level":"CRITICAL","alwaysApply":true},
                "body":"Never write the marker.\n\nguard: forbid-content: \"FRESH_MARKER\"\n"}}),
        )
        .await
        .expect("save rule");
        assert_eq!(saved["ok"], true, "{saved}");
        drop(other);
        engine.ensure_policy_fresh().await.expect("policy fresh");
        let mut guard = engine.lock_ax().await;
        let ax = guard.as_mut().unwrap();
        let listed = crate::tools::ToolHandler::call_tool(ax, "ax_rules", serde_json::json!({}))
            .await
            .expect("ax_rules");
        assert!(listed.to_string().contains("fresh-rule"), "{listed}");
        drop(guard);
        assert_eq!(engine.opens, 1);
    }
}

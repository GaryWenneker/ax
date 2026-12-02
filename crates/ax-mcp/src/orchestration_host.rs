//! Hosting the orchestration service in a long-running ax process.
//!
//! `ax mcp remote serve` and `ax server run` start one supervisor per project
//! they serve (agent-orchestration-overhaul SPEC-03). The supervisor follows
//! the module setting itself: nothing runs, and no orchestration table is
//! touched, while Agent orchestration is off.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ax_orchestrator::exec::ContextProvider;
use ax_orchestrator::service::{ServiceOptions, Supervisor};
use ax_orchestrator::{ConfigFiles, ModuleSource, Registry, ResolvedAgent};

/// Project context from the ax graph, memory and policy, built for the task
/// of one run. The same provider serves the service and `ax agent run`.
pub struct AxContext {
    pub root: PathBuf,
}

impl ContextProvider for AxContext {
    fn context<'a>(
        &'a self,
        agent: &'a ResolvedAgent,
        prompt: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<String>> + Send + 'a>> {
        Box::pin(async move {
            let task = format!("{}\n{}", agent.description, prompt);
            if task.trim().is_empty() {
                return None;
            }
            let mut ax = ax_core::Ax::open(&self.root).await.ok()?;
            let built = ax
                .build_context(
                    ax_types::TaskInput::Text(task),
                    ax_types::BuildContextOptions::default(),
                )
                .await
                .ok()?;
            Some(ax_context::format_context_as_markdown(&built))
        })
    }
}

/// The machine config and the project's `ax.json`, read again for every check.
pub fn module_source(root: &Path) -> Arc<dyn ModuleSource> {
    ConfigFiles::new(ax_utils::paths::home_dir().as_deref(), Some(root)).shared()
}

/// A registry over the machine store and the project store of `root`, with
/// the module read from the settings files. `None` when `root` has no ax
/// database (not initialised).
pub async fn open_registry(root: &Path) -> Result<Option<Registry>, String> {
    let database = root.join(".ax").join("ax.db");
    if !database.is_file() {
        return Ok(None);
    }
    let global_path = ax_global_db::global_db_path().map_err(|e| e.to_string())?;
    let global = ax_global_db::open_and_init(&global_path)
        .await
        .map_err(|e| e.to_string())?;
    let project = ax_db::Database::open(&database)
        .await
        .map_err(|e| e.to_string())?;
    Ok(Some(
        Registry::new(global, Some(project.pool().clone())).with_module(module_source(root)),
    ))
}

/// The options a host uses for one project.
pub fn service_options(root: &Path, host: &str) -> ServiceOptions {
    let mut options = ServiceOptions::new(root.to_path_buf(), host);
    options.context = Some(Arc::new(AxContext {
        root: root.to_path_buf(),
    }));
    options
}

/// The supervisors of one host process.
#[derive(Default)]
pub struct Services {
    running: Vec<Supervisor>,
}

impl Services {
    /// One supervisor per project root that has an ax database. A project
    /// that cannot be opened is reported and skipped; the host still starts.
    pub async fn start(roots: &[PathBuf], host: &str) -> Self {
        let mut running = Vec::new();
        for root in roots {
            match open_registry(root).await {
                Ok(Some(registry)) => {
                    running.push(Supervisor::start(registry, service_options(root, host)));
                }
                Ok(None) => {}
                Err(error) => eprintln!(
                    "ax orchestration [{}]: the service cannot open the project: {error}",
                    root.display()
                ),
            }
        }
        Self { running }
    }

    /// The health of each supervisor, for status answers.
    pub fn health(&self) -> Vec<ax_orchestrator::service::Health> {
        self.running.iter().map(Supervisor::health).collect()
    }

    /// A handle that asks every supervisor to stop at once; a host fires it
    /// as soon as its shutdown signal arrives.
    pub fn stopper(&self) -> Stopper {
        Stopper(self.running.iter().map(Supervisor::stopper).collect())
    }

    /// Stop every supervisor together: no new claims anywhere, running runs
    /// get their grace period in parallel, leases are released.
    pub async fn stop(self) {
        self.stopper().signal();
        let joins = self.running.into_iter().map(Supervisor::join);
        futures_join_all(joins).await;
    }
}

/// Stops all supervisors of a host.
#[derive(Clone, Default)]
pub struct Stopper(Vec<ax_orchestrator::service::Stopper>);

impl Stopper {
    pub fn signal(&self) {
        for stopper in &self.0 {
            stopper.signal();
        }
    }
}

/// Wait for every future, together.
async fn futures_join_all<F: std::future::Future<Output = ()> + Send + 'static>(
    futures: impl Iterator<Item = F>,
) {
    let mut set = tokio::task::JoinSet::new();
    for future in futures {
        set.spawn(future);
    }
    while set.join_next().await.is_some() {}
}

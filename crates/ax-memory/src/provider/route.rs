//! Opt-in provider routing for `ax_recall` and preflight retrieval
//! (AX-SPEC-INTELLIGENCE-001 P12.E, plan P12 decision 7, owner decision
//! OD-30 answers 2 and 3).
//!
//! - Routing runs only when `memoryProviders.enabled` is true for the
//!   project: the machine (`~/.ax/config.json`) decides and the project
//!   (`ax.json`) may only restrict, exactly as [`load`](super::load_config)
//!   reads them. It is off by default. While it is off, [`route_recall`] and
//!   [`route_prompt_memories`] call today's retrieval
//!   ([`crate::search`], [`crate::recall_for_prompt_near`]) and nothing
//!   else, so the answers are byte-identical and carry no metadata.
//! - While it is on, the P02 [`ProviderExecutor`] runs over
//!   [`ROUTED_KINDS`] (`hybrid → lexical`, in the configured order) with the
//!   configured timeout and breaker. Any provider error, timeout or empty
//!   execution falls back to today's path, and [`RouteMeta`] says so.
//! - `learned` is never routed: it is removed from the order, switched off
//!   in the executor's configuration and filtered out of the provider list,
//!   so it is never asked for its availability or started (threat T16).
//! - The project is a [`ResolvedProject`] built from server state only
//!   ([`ResolvedProject::for_host`]): the remote host's configured project
//!   id when there is one, otherwise the canonical local root.
//! - Routing never switches transports and never retries elsewhere; it only
//!   chooses how this process ranks memories.

use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde::Serialize;
use sqlx::SqlitePool;

use ax_utils::errors::AxError;

use super::config::{load, LoadedConfig};
use super::{
    elapsed_ms, Attempt, AttemptStatus, CallerScope, CancelToken, HybridProvider, LexicalProvider,
    MemoryProvider, MemoryProvidersConfig, ProviderExecutor, ProviderKind, ProviderQuery,
    ProviderResult, QueryPurpose, RecallScope, ResolvedProject,
};
use crate::brain::{Depth, SearchRequest};
use crate::types::MemoryMatch;

/// The kinds routing may run, in their default order. `learned` is never
/// among them.
pub const ROUTED_KINDS: [ProviderKind; 2] = [ProviderKind::Hybrid, ProviderKind::Lexical];

impl ResolvedProject {
    /// The project this process serves (owner decision OD-30 answer 3): the
    /// remote host's configured project id as the replication id when the
    /// host passes one, and the canonical local root (canonicalised when the
    /// path exists, as given otherwise). An empty or whitespace-padded id is
    /// ignored, so the canonical root is used. Build it from server state
    /// only, never from caller input. The verified mapping between a
    /// replication id and a checkout (ADR-008) is P14.D/F.
    pub fn for_host(host_project_id: Option<&str>, root: &Path) -> Self {
        let canonical_root = root
            .canonicalize()
            .unwrap_or_else(|_| root.to_path_buf())
            .to_string_lossy()
            .into_owned();
        let replication_id = host_project_id
            .filter(|id| !id.is_empty() && id.trim() == *id)
            .map(str::to_string);
        Self {
            replication_id,
            canonical_root,
        }
    }
}

/// One provider in a routed execution, as the `providers` metadata shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteAttempt {
    pub provider: String,
    pub kind: ProviderKind,
    /// `succeeded`, `failed`, `skipped` or `cancelled`.
    pub status: &'static str,
    /// The ADR-002 code of a failure or skip.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<&'static str>,
}

impl RouteAttempt {
    fn from_attempt(attempt: &Attempt) -> Self {
        let status = match attempt.status {
            AttemptStatus::Succeeded => "succeeded",
            AttemptStatus::Failed => "failed",
            AttemptStatus::Skipped => "skipped",
            AttemptStatus::Cancelled => "cancelled",
        };
        Self {
            provider: attempt.provider_id.clone(),
            kind: attempt.kind,
            status,
            code: attempt.code,
        }
    }
}

fn route_attempts(attempts: &[Attempt]) -> Vec<RouteAttempt> {
    attempts.iter().map(RouteAttempt::from_attempt).collect()
}

/// The optional, additive `providers` metadata of a routed answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteMeta {
    /// The kinds whose answer was used; empty after a fallback.
    pub answered: Vec<ProviderKind>,
    /// Every provider the executor considered, in attempt order.
    pub attempts: Vec<RouteAttempt>,
    /// True when the answer came from today's path instead.
    pub fallback: bool,
    /// Why the providers produced no usable answer (ADR-002 code).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback_code: Option<&'static str>,
    /// True when the answer is not the first preference's full answer.
    pub degraded: bool,
    /// Time spent in routing, fallback included.
    pub latency_ms: u64,
}

/// A retrieval answer and, when routing ran, its metadata.
#[derive(Debug, Clone, PartialEq)]
pub struct Routed<T> {
    pub value: T,
    /// `None` when routing is off or did not apply to the request.
    pub providers: Option<RouteMeta>,
}

impl<T> Routed<T> {
    fn plain(value: T) -> Self {
        Self {
            value,
            providers: None,
        }
    }
}

/// Routing for one project: the executor (shared per project, so its
/// breakers last across calls) and the server-resolved project.
#[derive(Debug, Clone)]
pub struct Router {
    executor: Arc<ProviderExecutor>,
    resolved: ResolvedProject,
}

impl Router {
    /// The router for the project at `root`, or `None` while
    /// `memoryProviders.enabled` is false for it (the default).
    /// `host_project_id` is the remote host's configured project id, if
    /// this process serves the project remotely (see
    /// [`ResolvedProject::for_host`]).
    pub fn load(root: &Path, host_project_id: Option<&str>) -> Option<Self> {
        let machine = machine_config_path();
        let loaded = load_cached(machine.as_deref(), root);
        if !loaded.config.enabled {
            return None;
        }
        let resolved = ResolvedProject::for_host(host_project_id, root);
        let key = resolved
            .activation_key()
            .unwrap_or(resolved.canonical_root.as_str())
            .to_string();
        Some(Self {
            executor: shared_executor(&key, routed_config(loaded.config)),
            resolved,
        })
    }

    /// A router with its own executor for `config`, or `None` when the
    /// layer is off. For tests and embedders.
    pub fn from_config(config: MemoryProvidersConfig, resolved: ResolvedProject) -> Option<Self> {
        if !config.enabled {
            return None;
        }
        Some(Self {
            executor: Arc::new(ProviderExecutor::new(routed_config(config))),
            resolved,
        })
    }

    pub fn executor(&self) -> &ProviderExecutor {
        &self.executor
    }

    pub fn resolved(&self) -> &ResolvedProject {
        &self.resolved
    }
}

/// `~/.ax/config.json` (honouring `AX_HOME_DIR`).
fn machine_config_path() -> Option<PathBuf> {
    ax_utils::paths::home_dir().map(|home| home.join(".ax").join("config.json"))
}

/// One version of a configuration file: `None` when it does not exist,
/// otherwise its modification time and length.
type FileStamp = Option<(std::time::SystemTime, u64)>;

/// A file changed less than this long ago is read again on every call: on
/// a filesystem with coarse modification times a same-length edit within
/// that window would otherwise keep the old settings (as
/// `ax_offline::config::load_transports` does).
const CONFIG_SETTLE: std::time::Duration = std::time::Duration::from_secs(3);

/// The stamp of a configuration file, or `Err` when it may not be cached:
/// its metadata cannot be read for another reason than absence, or it
/// changed within [`CONFIG_SETTLE`] (or in the future).
fn config_stamp(path: &Path) -> Result<FileStamp, ()> {
    match std::fs::metadata(path) {
        Ok(meta) => {
            let modified = meta.modified().map_err(|_| ())?;
            if !modified.elapsed().is_ok_and(|age| age >= CONFIG_SETTLE) {
                return Err(());
            }
            Ok(Some((modified, meta.len())))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(()),
    }
}

/// [`load`] with its warnings logged.
fn read_config(machine: Option<&Path>, root: &Path) -> LoadedConfig {
    let loaded = load(machine, root);
    for warning in &loaded.warnings {
        tracing::debug!("memoryProviders: {warning}");
    }
    loaded
}

/// The routing configuration of the project at `root`, parsed again only
/// when the machine file or the project's `ax.json` changed (modification
/// time and length, or a file that appeared or went away). Routing is off by
/// default and preflight, the hottest path, asks on every turn: without
/// this, every call would open and parse both files to learn nothing
/// changed (P12-R07 F08). A file whose stamp cannot be cached is read on
/// every call, as before.
fn load_cached(machine: Option<&Path>, root: &Path) -> LoadedConfig {
    type Key = (Option<PathBuf>, PathBuf);
    type Entry = ((FileStamp, FileStamp), LoadedConfig);
    static CACHE: OnceLock<Mutex<HashMap<Key, Entry>>> = OnceLock::new();
    let machine_stamp = machine.map(config_stamp).transpose();
    let project_stamp = config_stamp(&root.join("ax.json"));
    let (Ok(machine_stamp), Ok(project_stamp)) = (machine_stamp, project_stamp) else {
        return read_config(machine, root);
    };
    let stamps = (machine_stamp.flatten(), project_stamp);
    let key: Key = (machine.map(Path::to_path_buf), root.to_path_buf());
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(cache) = cache.lock() {
        if let Some((seen, loaded)) = cache.get(&key) {
            if *seen == stamps {
                return loaded.clone();
            }
        }
    }
    let loaded = read_config(machine, root);
    if let Ok(mut cache) = cache.lock() {
        cache.insert(key, (stamps, loaded.clone()));
    }
    loaded
}

/// The configuration routing runs with: only [`ROUTED_KINDS`], in the
/// configured order, and `learned` switched off whatever the files say.
fn routed_config(mut config: MemoryProvidersConfig) -> MemoryProvidersConfig {
    config.order.retain(|kind| ROUTED_KINDS.contains(kind));
    config.providers.learned = false;
    config
}

/// One executor per project key, replaced when the configuration changes.
fn shared_executor(key: &str, config: MemoryProvidersConfig) -> Arc<ProviderExecutor> {
    static EXECUTORS: OnceLock<Mutex<HashMap<String, Arc<ProviderExecutor>>>> = OnceLock::new();
    let executors = EXECUTORS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut executors = match executors.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if let Some(existing) = executors.get(key) {
        if existing.config() == &config {
            return Arc::clone(existing);
        }
    }
    let executor = Arc::new(ProviderExecutor::new(config));
    executors.insert(key.to_string(), Arc::clone(&executor));
    executor
}

/// Whether `provider` may be routed: a [`ROUTED_KINDS`] kind and never
/// advisory. Reads only the provider's static description.
fn routable(provider: &dyn MemoryProvider) -> bool {
    let kind = provider.info().kind;
    ROUTED_KINDS.contains(&kind) && !kind.is_advisory() && !provider.is_advisory()
}

/// Run `query` through the providers when `router` is given, else run
/// `old` (today's path) and nothing else.
///
/// With a router: the executor tries the routable `providers` (learned and
/// every kind outside [`ROUTED_KINDS`] are dropped first, so they are never
/// started) under the configured deadline and breaker. An authoritative
/// answer is turned into `T` by `map`. Any executor error, a
/// non-authoritative answer or a failing `map` falls back to `old`, and the
/// metadata records the fallback and its code. An error of `old` itself is
/// returned as today.
pub async fn route<T, Old, OldFut, Map, MapFut>(
    router: Option<&Router>,
    providers: &[&dyn MemoryProvider],
    pool: &SqlitePool,
    query: &ProviderQuery,
    old: Old,
    map: Map,
) -> Result<Routed<T>, AxError>
where
    Old: FnOnce() -> OldFut,
    OldFut: Future<Output = Result<T, AxError>>,
    Map: FnOnce(ProviderResult) -> MapFut,
    MapFut: Future<Output = Result<T, AxError>>,
{
    let Some(router) = router else {
        return Ok(Routed::plain(old().await?));
    };
    let started = std::time::Instant::now();
    let candidates: Vec<&dyn MemoryProvider> = providers
        .iter()
        .copied()
        .filter(|provider| routable(*provider))
        .collect();
    let caller = CallerScope {
        project_ids: router
            .resolved
            .activation_key()
            .map(str::to_string)
            .into_iter()
            .collect(),
        may_read_memory: true,
    };
    let executed = router
        .executor
        .execute(
            &candidates,
            pool,
            query,
            &router.resolved,
            &caller,
            &CancelToken::new(),
        )
        .await;
    let (attempts, code) = match executed {
        Ok(outcome) if outcome.authoritative => {
            let attempts = route_attempts(&outcome.attempts);
            let kind = outcome.result.provider.kind;
            let degraded = outcome.degraded;
            match map(outcome.result).await {
                Ok(value) => {
                    return Ok(Routed {
                        value,
                        providers: Some(RouteMeta {
                            answered: vec![kind],
                            attempts,
                            fallback: false,
                            fallback_code: None,
                            degraded,
                            latency_ms: elapsed_ms(started),
                        }),
                    });
                }
                Err(_) => (attempts, "internal"),
            }
        }
        Ok(outcome) => (route_attempts(&outcome.attempts), "unavailable"),
        Err(error) => (route_attempts(error.attempts()), error.code()),
    };
    let value = old().await?;
    Ok(Routed {
        value,
        providers: Some(RouteMeta {
            answered: Vec::new(),
            attempts,
            fallback: true,
            fallback_code: Some(code),
            degraded: true,
            latency_ms: elapsed_ms(started),
        }),
    })
}

/// Turn a provider ranking back into recall matches: each enabled memory
/// with the provider's score, in the provider's order. `why` is not set.
async fn hydrate(
    pool: &SqlitePool,
    result: ProviderResult,
    limit: usize,
) -> Result<Vec<MemoryMatch>, AxError> {
    let mut matches = Vec::with_capacity(result.items.len().min(limit));
    for item in result.items.into_iter().take(limit) {
        if let Some(memory) = crate::store::get(pool, &item.memory_id).await? {
            if memory.enabled {
                matches.push(MemoryMatch {
                    memory,
                    score: item.score,
                    why: None,
                });
            }
        }
    }
    Ok(matches)
}

/// Whether routing applies to a recall request: free text at hot depth.
/// Id, cue, archive and backup lookups always take today's path.
fn routable_request(request: &SearchRequest) -> bool {
    request.id.as_deref().is_none_or(str::is_empty)
        && request.cue.as_deref().is_none_or(str::is_empty)
        && request.depth == Depth::Hot
        && !request.query.trim().is_empty()
}

/// `ax_recall`: [`crate::search`], routed when `router` is given and the
/// request is free text at hot depth (see [`route`]).
pub async fn route_recall(
    router: Option<&Router>,
    pool: &SqlitePool,
    request: &SearchRequest,
) -> Result<Routed<Vec<MemoryMatch>>, AxError> {
    let Some(router) = router.filter(|_| routable_request(request)) else {
        return Ok(Routed::plain(crate::brain::search(pool, request).await?));
    };
    // Clamped exactly like `search`.
    let limit = request.limit.max(1);
    let query = ProviderQuery {
        purpose: QueryPurpose::Recall,
        text: request.query.clone(),
        files: request.files.clone(),
        limit,
        ..ProviderQuery::default()
    };
    // `search` at hot depth ranks what preflight may inject.
    let hybrid = HybridProvider::new(RecallScope::Injectable);
    let lexical = LexicalProvider::new(RecallScope::Injectable);
    route(
        Some(router),
        &[&hybrid, &lexical],
        pool,
        &query,
        || crate::brain::search(pool, request),
        |result| hydrate(pool, result, limit),
    )
    .await
}

/// Preflight retrieval: [`crate::recall_for_prompt_near`], routed when
/// `router` is given and the prompt is not blank (see [`route`]). A routed
/// answer replaces only the ranking `recall_for_prompt_near` gets from
/// `recall_scoped`; the cue hits, the injectable filter, the overfetch and
/// the final order are the same.
pub async fn route_prompt_memories(
    router: Option<&Router>,
    pool: &SqlitePool,
    prompt: &str,
    files: &[String],
    limit: usize,
) -> Result<Routed<Vec<MemoryMatch>>, AxError> {
    let Some(router) = router.filter(|_| !prompt.trim().is_empty()) else {
        return Ok(Routed::plain(
            crate::recall_for_prompt_near(pool, prompt, files, limit).await?,
        ));
    };
    let query = ProviderQuery {
        purpose: QueryPurpose::Preflight,
        text: prompt.to_string(),
        files: files.to_vec(),
        limit: limit.saturating_mul(4).max(20),
        ..ProviderQuery::default()
    };
    let hybrid = HybridProvider::new(RecallScope::Injectable);
    let lexical = LexicalProvider::new(RecallScope::Injectable);
    route(
        Some(router),
        &[&hybrid, &lexical],
        pool,
        &query,
        || crate::recall_for_prompt_near(pool, prompt, files, limit),
        |result| routed_prompt_memories(pool, prompt, limit, result),
    )
    .await
}

/// `recall_for_prompt_near` with the provider ranking in place of
/// `recall_scoped`.
async fn routed_prompt_memories(
    pool: &SqlitePool,
    prompt: &str,
    limit: usize,
    result: ProviderResult,
) -> Result<Vec<MemoryMatch>, AxError> {
    let mut scoped = hydrate(pool, result, usize::MAX).await?;
    let mut kept = Vec::new();
    let mut seen = BTreeSet::new();
    let cue_hits = crate::brain::prompt_cues(pool, prompt, limit)
        .await
        .unwrap_or_default();
    for hit in cue_hits {
        if seen.insert(hit.memory.id.clone()) {
            kept.push(hit);
        }
    }
    scoped.retain(|m| m.score > 0.0 && !crate::is_recall_only(&m.memory.kind));
    for hit in scoped {
        if crate::brain::is_injectable(pool, &hit.memory.id)
            .await
            .unwrap_or(false)
            && seen.insert(hit.memory.id.clone())
        {
            kept.push(hit);
        }
    }
    kept.sort_by(|a, b| {
        let sa = (a.score * 100.0).round() as i64;
        let sb = (b.score * 100.0).round() as i64;
        sb.cmp(&sa).then_with(|| a.memory.id.cmp(&b.memory.id))
    });
    kept.truncate(limit);
    Ok(kept)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::{
        Availability, BoxFuture, ProviderError, ProviderInfo, ProviderItem,
        PROVIDER_SCHEMA_VERSION, PROVIDER_VERSION,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    enum Behaviour {
        Answer,
        Fail,
        /// Never answers: only the executor's deadline ends the call.
        Hang,
    }

    struct Fake {
        id: &'static str,
        kind: ProviderKind,
        behaviour: Behaviour,
        retrieves: AtomicUsize,
        availability_checks: AtomicUsize,
    }

    impl Fake {
        fn new(id: &'static str, kind: ProviderKind, behaviour: Behaviour) -> Self {
            Self {
                id,
                kind,
                behaviour,
                retrieves: AtomicUsize::new(0),
                availability_checks: AtomicUsize::new(0),
            }
        }

        fn retrieves(&self) -> usize {
            self.retrieves.load(Ordering::SeqCst)
        }

        fn availability_checks(&self) -> usize {
            self.availability_checks.load(Ordering::SeqCst)
        }

        fn result(&self) -> ProviderResult {
            ProviderResult {
                schema_version: PROVIDER_SCHEMA_VERSION,
                provider: self.info(),
                availability: Availability::Available,
                items: vec![ProviderItem {
                    memory_id: format!("{}-1", self.id),
                    score: 1.0,
                    rank: 0,
                    evidence: Vec::new(),
                }],
                claims: Vec::new(),
                degraded: false,
                elapsed_ms: 0,
            }
        }
    }

    impl MemoryProvider for Fake {
        fn info(&self) -> ProviderInfo {
            ProviderInfo {
                id: self.id.into(),
                kind: self.kind,
                version: PROVIDER_VERSION.into(),
                model_version: None,
                external: false,
            }
        }

        fn availability(&self) -> Availability {
            self.availability_checks.fetch_add(1, Ordering::SeqCst);
            Availability::Available
        }

        fn retrieve<'a>(
            &'a self,
            _pool: &'a SqlitePool,
            _query: &'a ProviderQuery,
        ) -> BoxFuture<'a, Result<ProviderResult, ProviderError>> {
            self.retrieves.fetch_add(1, Ordering::SeqCst);
            match self.behaviour {
                Behaviour::Answer => Box::pin(std::future::ready(Ok(self.result()))),
                Behaviour::Fail => Box::pin(std::future::ready(Err(ProviderError::Internal {
                    message: "boom".into(),
                }))),
                Behaviour::Hang => Box::pin(std::future::pending()),
            }
        }
    }

    fn pool() -> SqlitePool {
        // Never connected: fakes do not touch it.
        SqlitePool::connect_lazy("sqlite::memory:").unwrap()
    }

    fn resolved() -> ResolvedProject {
        ResolvedProject {
            replication_id: None,
            canonical_root: "/work/proj".into(),
        }
    }

    fn enabled() -> MemoryProvidersConfig {
        MemoryProvidersConfig {
            enabled: true,
            ..MemoryProvidersConfig::default()
        }
    }

    fn router(config: MemoryProvidersConfig) -> Router {
        Router::from_config(config, resolved()).expect("routing is on")
    }

    /// Runs `route` over `providers`; the old path answers `["old"]` and
    /// counts its calls, the map turns a result into its memory ids.
    async fn run(
        router: Option<&Router>,
        providers: &[&dyn MemoryProvider],
        old_calls: &AtomicUsize,
    ) -> Routed<Vec<String>> {
        route(
            router,
            providers,
            &pool(),
            &ProviderQuery::new("retry lock", 5),
            || async move {
                old_calls.fetch_add(1, Ordering::SeqCst);
                Ok::<Vec<String>, AxError>(vec!["old".to_string()])
            },
            |result| async move {
                Ok::<Vec<String>, AxError>(
                    result
                        .items
                        .into_iter()
                        .map(|item| item.memory_id)
                        .collect(),
                )
            },
        )
        .await
        .expect("routed")
    }

    fn statuses(meta: &RouteMeta) -> Vec<(&str, &str, Option<&str>)> {
        meta.attempts
            .iter()
            .map(|a| (a.provider.as_str(), a.status, a.code))
            .collect()
    }

    #[tokio::test]
    async fn off_takes_the_old_path_and_calls_no_provider() {
        let hybrid = Fake::new("hybrid", ProviderKind::Hybrid, Behaviour::Answer);
        let lexical = Fake::new("lexical", ProviderKind::Lexical, Behaviour::Answer);
        let old = AtomicUsize::new(0);
        let routed = run(None, &[&hybrid, &lexical], &old).await;
        assert_eq!(routed.value, vec!["old".to_string()]);
        assert_eq!(routed.providers, None);
        assert_eq!(old.load(Ordering::SeqCst), 1);
        for fake in [&hybrid, &lexical] {
            assert_eq!(fake.retrieves(), 0);
            assert_eq!(fake.availability_checks(), 0);
        }
        // A disabled configuration gives no router at all.
        assert!(Router::from_config(MemoryProvidersConfig::default(), resolved()).is_none());
    }

    #[tokio::test]
    async fn on_the_hybrid_provider_answers() {
        let router = router(enabled());
        let hybrid = Fake::new("hybrid", ProviderKind::Hybrid, Behaviour::Answer);
        let lexical = Fake::new("lexical", ProviderKind::Lexical, Behaviour::Answer);
        let old = AtomicUsize::new(0);
        // Given lexical first: the configured order still puts hybrid first.
        let routed = run(Some(&router), &[&lexical, &hybrid], &old).await;
        assert_eq!(routed.value, vec!["hybrid-1".to_string()]);
        assert_eq!(old.load(Ordering::SeqCst), 0);
        assert_eq!(lexical.retrieves(), 0);
        let meta = routed.providers.expect("metadata");
        assert_eq!(meta.answered, vec![ProviderKind::Hybrid]);
        assert!(!meta.fallback);
        assert_eq!(meta.fallback_code, None);
        assert!(!meta.degraded);
        assert_eq!(statuses(&meta), vec![("hybrid", "succeeded", None)]);
        let shown = serde_json::to_value(&meta).unwrap();
        assert_eq!(shown["answered"], serde_json::json!(["hybrid"]));
        assert_eq!(shown["fallback"], serde_json::json!(false));
        assert!(shown.get("fallbackCode").is_none());
        assert!(shown["latencyMs"].is_u64());
    }

    #[tokio::test]
    async fn a_hybrid_error_falls_to_lexical() {
        let router = router(enabled());
        let hybrid = Fake::new("hybrid", ProviderKind::Hybrid, Behaviour::Fail);
        let lexical = Fake::new("lexical", ProviderKind::Lexical, Behaviour::Answer);
        let old = AtomicUsize::new(0);
        let routed = run(Some(&router), &[&hybrid, &lexical], &old).await;
        assert_eq!(routed.value, vec!["lexical-1".to_string()]);
        assert_eq!(old.load(Ordering::SeqCst), 0);
        let meta = routed.providers.expect("metadata");
        assert_eq!(meta.answered, vec![ProviderKind::Lexical]);
        assert!(!meta.fallback);
        assert!(meta.degraded);
        assert_eq!(
            statuses(&meta),
            vec![
                ("hybrid", "failed", Some("internal")),
                ("lexical", "succeeded", None)
            ]
        );
    }

    /// The deadline path: a hybrid call that never answers is ended by the
    /// executor's deadline (`timeout_uncertain`), and lexical answers. No
    /// assertion depends on how long that took.
    #[tokio::test]
    async fn a_hybrid_past_its_deadline_falls_to_lexical() {
        let router = router(MemoryProvidersConfig {
            timeout_ms: 1,
            ..enabled()
        });
        let hybrid = Fake::new("hybrid", ProviderKind::Hybrid, Behaviour::Hang);
        let lexical = Fake::new("lexical", ProviderKind::Lexical, Behaviour::Answer);
        let old = AtomicUsize::new(0);
        let routed = run(Some(&router), &[&hybrid, &lexical], &old).await;
        assert_eq!(routed.value, vec!["lexical-1".to_string()]);
        assert_eq!(hybrid.retrieves(), 1);
        let meta = routed.providers.expect("metadata");
        assert_eq!(meta.answered, vec![ProviderKind::Lexical]);
        assert_eq!(
            statuses(&meta),
            vec![
                ("hybrid", "failed", Some("timeout_uncertain")),
                ("lexical", "succeeded", None)
            ]
        );
    }

    #[tokio::test]
    async fn when_every_provider_fails_the_old_path_answers() {
        let router = router(enabled());
        let hybrid = Fake::new("hybrid", ProviderKind::Hybrid, Behaviour::Fail);
        let lexical = Fake::new("lexical", ProviderKind::Lexical, Behaviour::Fail);
        let old = AtomicUsize::new(0);
        let routed = run(Some(&router), &[&hybrid, &lexical], &old).await;
        assert_eq!(routed.value, vec!["old".to_string()]);
        assert_eq!(old.load(Ordering::SeqCst), 1);
        let meta = routed.providers.expect("metadata");
        assert!(meta.answered.is_empty());
        assert!(meta.fallback);
        assert!(meta.degraded);
        assert_eq!(meta.fallback_code, Some("unavailable"));
        assert_eq!(
            statuses(&meta),
            vec![
                ("hybrid", "failed", Some("internal")),
                ("lexical", "failed", Some("internal"))
            ]
        );
        // No routable provider at all is a fallback too.
        let routed = run(Some(&router), &[], &old).await;
        assert_eq!(routed.value, vec!["old".to_string()]);
        assert_eq!(
            routed.providers.expect("metadata").fallback_code,
            Some("unavailable")
        );
    }

    #[tokio::test]
    async fn a_failing_map_falls_back_to_the_old_path() {
        let router = router(enabled());
        let hybrid = Fake::new("hybrid", ProviderKind::Hybrid, Behaviour::Answer);
        let old_calls = AtomicUsize::new(0);
        let counter = &old_calls;
        let routed: Routed<Vec<String>> = route(
            Some(&router),
            &[&hybrid],
            &pool(),
            &ProviderQuery::new("retry", 5),
            || async move {
                counter.fetch_add(1, Ordering::SeqCst);
                Ok::<Vec<String>, AxError>(vec!["old".to_string()])
            },
            |_result| async move { Err::<Vec<String>, AxError>(AxError::Other("gone".into())) },
        )
        .await
        .unwrap();
        assert_eq!(routed.value, vec!["old".to_string()]);
        assert_eq!(old_calls.load(Ordering::SeqCst), 1);
        let meta = routed.providers.expect("metadata");
        assert!(meta.fallback);
        assert_eq!(meta.fallback_code, Some("internal"));
    }

    #[tokio::test]
    async fn a_configured_learned_provider_is_never_started() {
        let mut config = enabled();
        config.providers.learned = true;
        config.order = vec![
            ProviderKind::Learned,
            ProviderKind::Hybrid,
            ProviderKind::Lexical,
        ];
        let router = router(config);
        assert_eq!(
            router.executor().config().order,
            vec![ProviderKind::Hybrid, ProviderKind::Lexical]
        );
        assert!(!router.executor().config().providers.learned);
        let learned = Fake::new("learned", ProviderKind::Learned, Behaviour::Answer);
        let hybrid = Fake::new("hybrid", ProviderKind::Hybrid, Behaviour::Answer);
        let old = AtomicUsize::new(0);
        let routed = run(Some(&router), &[&learned, &hybrid], &old).await;
        assert_eq!(routed.value, vec!["hybrid-1".to_string()]);
        assert_eq!(learned.retrieves(), 0);
        assert_eq!(learned.availability_checks(), 0);
        let meta = routed.providers.expect("metadata");
        assert!(meta
            .attempts
            .iter()
            .all(|a| a.kind != ProviderKind::Learned));
        // Even with only learned given, nothing starts and the old path answers.
        let routed = run(Some(&router), &[&learned], &old).await;
        assert_eq!(routed.value, vec!["old".to_string()]);
        assert_eq!(learned.retrieves(), 0);
        assert_eq!(learned.availability_checks(), 0);
        // The real learned provider is not routable either.
        assert!(!routable(&crate::provider::LearnedProvider::new()));
    }

    #[test]
    fn the_cached_configuration_follows_file_changes() {
        let dir = tempfile::tempdir().unwrap();
        let machine = dir.path().join("config.json");
        let project = dir.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(600);
        let write = |text: &str, modified: std::time::SystemTime| {
            std::fs::write(&machine, text).unwrap();
            std::fs::File::options()
                .write(true)
                .open(&machine)
                .unwrap()
                .set_modified(modified)
                .unwrap();
        };
        // No file: off, from the cache on the second call too.
        assert!(!load_cached(Some(&machine), &project).config.enabled);
        assert!(!load_cached(Some(&machine), &project).config.enabled);
        // A settled file that switches routing on is read once it appears.
        write(r#"{ "memoryProviders": { "enabled": true } }"#, old);
        assert!(load_cached(Some(&machine), &project).config.enabled);
        assert!(load_cached(Some(&machine), &project).config.enabled);
        // A fresh edit is read at once, whatever the cache holds.
        write(
            r#"{ "memoryProviders": { "enabled": false } }"#,
            std::time::SystemTime::now(),
        );
        assert!(!load_cached(Some(&machine), &project).config.enabled);
        // Settled again with another stamp: the new content.
        write(
            r#"{ "memoryProviders": { "enabled": true } }"#,
            old + std::time::Duration::from_secs(1),
        );
        assert!(load_cached(Some(&machine), &project).config.enabled);
        // Gone: off again.
        std::fs::remove_file(&machine).unwrap();
        assert!(!load_cached(Some(&machine), &project).config.enabled);
    }

    #[test]
    fn the_host_project_id_wins_and_the_canonical_root_is_the_alias() {
        let dir = tempfile::tempdir().unwrap();
        let canonical = dir
            .path()
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let hosted = ResolvedProject::for_host(Some("proj-42"), dir.path());
        assert_eq!(hosted.replication_id.as_deref(), Some("proj-42"));
        assert_eq!(hosted.canonical_root, canonical);
        assert_eq!(hosted.activation_key(), Some("proj-42"));
        for local in [
            ResolvedProject::for_host(None, dir.path()),
            ResolvedProject::for_host(Some(""), dir.path()),
            ResolvedProject::for_host(Some(" proj-42"), dir.path()),
        ] {
            assert_eq!(local.replication_id, None);
            assert_eq!(local.activation_key(), Some(canonical.as_str()));
        }
    }

    // Real databases: the off path is today's path, byte for byte.

    async fn seeded() -> (tempfile::TempDir, ax_db::Database) {
        let dir = tempfile::tempdir().unwrap();
        let db = ax_db::Database::open(&dir.path().join("ax.db"))
            .await
            .unwrap();
        for (title, body, kind) in [
            (
                "Retry locked database writes",
                "Wrap every write in retry_locked so a busy lock does not fail the turn.",
                "decision",
            ),
            (
                "Lock order for the vault",
                "Take the vault lock before the index lock to avoid a retry storm.",
                "convention",
            ),
            (
                "Unrelated note about colours",
                "The theme uses tokens for every colour.",
                "decision",
            ),
        ] {
            crate::store::remember(
                db.pool(),
                crate::types::RememberInput {
                    title: title.into(),
                    body: body.into(),
                    kind: Some(kind.into()),
                    tags: vec![],
                    files: vec![],
                    source: Some("test".into()),
                },
            )
            .await
            .unwrap();
        }
        (dir, db)
    }

    fn free_text(query: &str) -> SearchRequest {
        SearchRequest {
            query: query.into(),
            limit: 5,
            ..SearchRequest::default()
        }
    }

    #[tokio::test]
    async fn off_recall_is_byte_identical_to_search() {
        let (_dir, db) = seeded().await;
        let pool = db.pool();
        for request in [
            free_text("retry lock"),
            free_text("colours"),
            SearchRequest {
                cue: Some("retry".into()),
                ..free_text("")
            },
        ] {
            let routed = route_recall(None, pool, &request).await.unwrap();
            let today = crate::brain::search(pool, &request).await.unwrap();
            assert_eq!(routed.providers, None);
            assert_eq!(
                serde_json::to_string(&routed.value).unwrap(),
                serde_json::to_string(&today).unwrap()
            );
        }
    }

    #[tokio::test]
    async fn off_preflight_memories_are_byte_identical() {
        let (_dir, db) = seeded().await;
        let pool = db.pool();
        for prompt in ["how do we retry a lock?", ""] {
            let routed = route_prompt_memories(None, pool, prompt, &[], 3)
                .await
                .unwrap();
            let today = crate::recall_for_prompt_near(pool, prompt, &[], 3)
                .await
                .unwrap();
            assert_eq!(routed.providers, None);
            assert_eq!(
                serde_json::to_string(&routed.value).unwrap(),
                serde_json::to_string(&today).unwrap()
            );
        }
    }

    #[tokio::test]
    async fn on_recall_is_answered_by_the_real_hybrid_provider() {
        let (dir, db) = seeded().await;
        let pool = db.pool();
        // A generous deadline, so a slow machine cannot turn this into a
        // lexical answer.
        let config = MemoryProvidersConfig {
            timeout_ms: 60_000,
            ..enabled()
        };
        let router = Router::from_config(config, ResolvedProject::for_host(None, dir.path()))
            .expect("routing is on");
        let request = free_text("retry lock");
        let routed = route_recall(Some(&router), pool, &request).await.unwrap();
        let meta = routed.providers.expect("metadata");
        assert_eq!(meta.answered, vec![ProviderKind::Hybrid]);
        assert!(!meta.fallback);
        // Hybrid is today's recall: the same memories, order and scores.
        let today = crate::brain::search(pool, &request).await.unwrap();
        let ids = |matches: &[MemoryMatch]| -> Vec<(String, String)> {
            matches
                .iter()
                .map(|m| (m.memory.id.clone(), format!("{:.6}", m.score)))
                .collect()
        };
        assert!(!today.is_empty());
        assert_eq!(ids(&routed.value), ids(&today));
        // A cue lookup is never routed.
        let cue = SearchRequest {
            cue: Some("retry".into()),
            ..free_text("")
        };
        assert_eq!(
            route_recall(Some(&router), pool, &cue)
                .await
                .unwrap()
                .providers,
            None
        );
        // Preflight is routed too, and keeps only injectable memories.
        let routed = route_prompt_memories(Some(&router), pool, "retry lock", &[], 3)
            .await
            .unwrap();
        assert_eq!(
            routed.providers.expect("metadata").answered,
            vec![ProviderKind::Hybrid]
        );
        assert!(routed.value.len() <= 3);
    }
}

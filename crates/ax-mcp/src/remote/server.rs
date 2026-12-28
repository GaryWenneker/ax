use super::{
    auth::{bearer_token, Principal, TokenVerifier, ADMIN_SCOPE, CONTEXT_SCOPE, WRITE_SCOPE},
    config::{Project, RemoteConfig},
};
use crate::{engine::McpEngine, server::handle_request, transport::JsonRpcRequest};
use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, Semaphore};

const SESSION_TTL: Duration = Duration::from_secs(1800);
const MAX_SESSIONS: usize = 128;
/// Sessions one principal may hold; a new one replaces that principal's oldest.
const MAX_SESSIONS_PER_PRINCIPAL: usize = 8;
/// Requests served at once, across all principals.
const MAX_REQUESTS: usize = 16;
/// Requests one principal may have in flight, so it cannot use up the shared slots.
const MAX_REQUESTS_PER_PRINCIPAL: usize = 4;
/// Requests being authenticated at once. Kept apart from the request slots, so
/// callers without a valid token never make the server busy for those with one.
const MAX_AUTHENTICATING: usize = 32;
/// Chat ids and cache ids one principal keeps per project; the oldest are
/// forgotten first.
const MAX_HANDLES: usize = 4096;
/// Requests one principal may send per minute over the stateless (modern)
/// protocol, which holds no session the session cap could count.
const MODERN_REQUESTS_PER_MINUTE: u32 = 600;
const RATE_WINDOW: Duration = Duration::from_secs(60);
const CONTEXT_TOOLS: &[&str] = &[
    "ax_preflight",
    "ax_rules",
    "ax_skill",
    "ax_agents",
    "ax_guard",
    "ax_explore",
    "ax_search",
    "ax_node",
    "ax_callers",
    "ax_callees",
    "ax_impact",
    "ax_path",
    "ax_cycles",
    "ax_api",
    "ax_context",
    "ax_session",
    "ax_durable",
    "ax_affected",
    "ax_insights",
    "ax_graph",
    "ax_report",
    "ax_status",
    "ax_recall",
    "ax_history",
    // The answer model's jobs: a read grant is enough (docs/guides/semantic-search).
    "ax_answer",
    "ax_expand",
    "ax_stash",
    "ax_cache_status",
    "ax_policy_capture",
];
const WRITE_TOOLS: &[&str] = &["ax_remember"];
/// Argument names a caller may use to name its chat. Remote calls validate all
/// of them, accept at most one, and replace them with `session`.
const CHAT_ID_KEYS: [&str; 5] = [
    "session",
    "sessionId",
    "conversation",
    "conversationId",
    "chatId",
];
/// Management tools. Listed and callable only with `ax:admin` and an explicit
/// admin grant on the project (see `Principal::can_admin`).
const ADMIN_TOOLS: &[&str] = &[
    "ax_sync",
    "ax_index",
    "ax_policy_index",
    "ax_files",
    "ax_cost",
    "ax_tool_economics",
    "ax_budget",
    "ax_offline",
    "ax_neural_model",
    "ax_optimization_advice",
    "ax_logs",
    "ax_policy_manage",
    "ax_seeding",
    "ax_sessions",
    "ax_specs",
    "ax_settings",
    // Read-only remotely: the manifest and the original artifacts of a turn.
    "ax_delivery",
    // Read-only: what Neural Intelligence reports about itself and finds.
    "ax_neural_status",
    "ax_neural_search",
    "ax_neural_rank",
    "ax_neural_predict",
    "ax_neural_explain",
    "ax_neural_model_list",
    "ax_neural_model_status",
];
/// Admin tools that change the project. They run alone on the project and take
/// an index slot. `ax_policy_manage` reads with `action=get` and is then not one;
/// `ax_specs` and `ax_budget` only change something with a write action.
const ADMIN_MUTATING_TOOLS: &[&str] = &[
    "ax_sync",
    "ax_index",
    "ax_policy_index",
    "ax_policy_manage",
    "ax_seeding",
    "ax_specs",
    "ax_budget",
];
const TOOL_TIMEOUT: Duration = Duration::from_secs(120);
/// A full index of a large project takes longer than a context query. Kept
/// under ten minutes so a client that waits ten minutes sees this answer.
const ADMIN_TOOL_TIMEOUT: Duration = Duration::from_secs(570);
/// Index-changing admin calls that may run or wait at the same time, across
/// all projects. They hold a request slot for minutes; context calls must not starve.
const ADMIN_MUTATION_SLOTS: usize = 4;
/// How long a call waits for a running index of its project before it is
/// told to come back later. Short, so waiting calls never use up the request
/// slots that other projects need.
const PROJECT_WAIT: Duration = Duration::from_secs(2);

struct Session {
    principal: String,
    project: String,
    version: String,
    last_seen: Instant,
    engine: Arc<Mutex<SessionEngine>>,
}
struct SessionEngine {
    engine: McpEngine,
    current_chat: Option<String>,
}
/// The engine that serves one principal's stateless requests on one project.
struct ModernEngine {
    last_seen: Instant,
    engine: Arc<Mutex<SessionEngine>>,
}

/// Chat and cache ids issued to one principal on one project. They outlive a
/// transport session, so a client that reconnects keeps its chat.
#[derive(Default)]
struct OwnedHandles {
    chats: RecentIds,
    caches: RecentIds,
}

/// A bounded set of ids that forgets the oldest one when it is full.
#[derive(Default)]
struct RecentIds {
    order: std::collections::VecDeque<String>,
    ids: HashSet<String>,
}

impl RecentIds {
    fn contains(&self, id: &str) -> bool {
        self.ids.contains(id)
    }

    fn insert(&mut self, id: &str) {
        if !self.ids.insert(id.to_owned()) {
            return;
        }
        self.order.push_back(id.to_owned());
        while self.order.len() > MAX_HANDLES {
            if let Some(old) = self.order.pop_front() {
                self.ids.remove(&old);
            }
        }
    }
}

type HandleOwner = (String, String);
/// The spare engines of one principal on one project (see `observer_lane`).
type ObserverLane = Vec<Arc<Mutex<SessionEngine>>>;
#[derive(Clone)]
pub struct RemoteState {
    config: Arc<RemoteConfig>,
    verifier: TokenVerifier,
    sessions: Arc<Mutex<HashMap<String, Session>>>,
    /// Per (principal id, project id): the engine of its stateless requests.
    /// Kept apart from `sessions`, so modern traffic never uses up the legacy cap.
    modern: Arc<Mutex<HashMap<HandleOwner, ModernEngine>>>,
    /// Spare engines for an observer's reads (ax-admin), per principal and
    /// project: see [`observer_lane`].
    observer_lanes: Arc<Mutex<HashMap<HandleOwner, ObserverLane>>>,
    /// Per principal id: when its rate window opened and the requests in it.
    modern_rate: Arc<std::sync::Mutex<HashMap<String, (Instant, u32)>>>,
    modern_rate_limit: u32,
    /// Per (principal id, project id): the chat and cache ids it was issued.
    handles: Arc<std::sync::Mutex<HashMap<HandleOwner, OwnedHandles>>>,
    concurrency: Arc<Semaphore>,
    /// Bounds the token checks (database lookups, a key refresh) running at once.
    authenticating: Arc<Semaphore>,
    /// Per principal id: its share of the request slots.
    principal_slots: Arc<std::sync::Mutex<HashMap<String, Arc<Semaphore>>>>,
    /// Per project: tool calls share this lock, an index-changing admin call
    /// takes it alone. Sessions of one process would otherwise wait on each
    /// other's database and file locks until those time out (a read may sync
    /// changed files, so it can be a writer too).
    mutations: Arc<Mutex<HashMap<String, Arc<tokio::sync::RwLock<()>>>>>,
    admin_slots: Arc<Semaphore>,
    admin_timeout: Duration,
    /// Held (shared) by every index run, also after its request timed out.
    /// Shutdown takes it alone, so a run is not cut off halfway.
    admin_running: Arc<tokio::sync::RwLock<()>>,
    control: Option<String>,
    shutdown: Option<tokio::sync::watch::Sender<bool>>,
    /// The projects a knowledge export is running for.
    exports: super::knowledge_export::Running,
    /// The projects whose vault folders are being changed.
    vault_changes: super::knowledge_export::Running,
    /// Where plugin trust is recorded when it is not the machine's own store.
    /// Tests set it, so they never write to this computer's store.
    plugin_trust: Option<std::path::PathBuf>,
    /// Set when this process can run the replication service; `ax_replication`
    /// exists only then.
    #[cfg(feature = "replication")]
    replication: Option<Arc<super::replication::Host>>,
    /// The global database that holds `axc_` client tokens, opened on first use
    /// and then shared, so a request never opens a pool or runs schema setup.
    client_db: Arc<tokio::sync::OnceCell<sqlx::SqlitePool>>,
    /// The orchestration services this process hosts, read from memory by
    /// `/health` (SPEC-11 U5).
    #[cfg(feature = "orchestration")]
    orchestration: Arc<Vec<ax_orchestrator::service::HealthHandle>>,
}

impl RemoteState {
    pub fn new(config: Arc<RemoteConfig>, verifier: TokenVerifier) -> Self {
        Self {
            config,
            verifier,
            sessions: Arc::new(Mutex::new(HashMap::new())),
            modern: Arc::new(Mutex::new(HashMap::new())),
            observer_lanes: Arc::new(Mutex::new(HashMap::new())),
            modern_rate: Arc::default(),
            modern_rate_limit: MODERN_REQUESTS_PER_MINUTE,
            handles: Arc::default(),
            concurrency: Arc::new(Semaphore::new(MAX_REQUESTS)),
            authenticating: Arc::new(Semaphore::new(MAX_AUTHENTICATING)),
            principal_slots: Arc::default(),
            mutations: Arc::new(Mutex::new(HashMap::new())),
            admin_slots: Arc::new(Semaphore::new(ADMIN_MUTATION_SLOTS)),
            admin_timeout: ADMIN_TOOL_TIMEOUT,
            admin_running: Arc::new(tokio::sync::RwLock::new(())),
            control: None,
            shutdown: None,
            exports: super::knowledge_export::Running::default(),
            vault_changes: super::knowledge_export::Running::default(),
            plugin_trust: None,
            #[cfg(feature = "replication")]
            replication: None,
            client_db: Arc::new(tokio::sync::OnceCell::new()),
            #[cfg(feature = "orchestration")]
            orchestration: Arc::default(),
        }
    }

    /// The orchestration services `/health` reports on.
    #[cfg(feature = "orchestration")]
    pub fn with_orchestration(
        mut self,
        services: Vec<ax_orchestrator::service::HealthHandle>,
    ) -> Self {
        self.orchestration = Arc::new(services);
        self
    }

    /// Offers `ax_replication`: this process can run the replication service.
    #[cfg(feature = "replication")]
    pub fn with_replication(mut self, host: super::replication::Host) -> Self {
        self.replication = Some(Arc::new(host));
        self
    }

    /// Uses `pool` (the global database) to authenticate `axc_` client tokens.
    /// Lets `ax_server` stop this server: sending `true` begins the shutdown.
    pub fn with_shutdown(mut self, shutdown: tokio::sync::watch::Sender<bool>) -> Self {
        self.shutdown = Some(shutdown);
        self
    }

    /// Sets how many stateless requests one principal may send per minute.
    pub fn with_modern_rate_limit(mut self, per_minute: u32) -> Self {
        self.modern_rate_limit = per_minute;
        self
    }

    /// Counts one stateless request of `principal`; false once it is over its limit.
    fn modern_rate_allows(&self, principal: &str) -> bool {
        let mut rates = self.modern_rate.lock().unwrap_or_else(|e| e.into_inner());
        if rates.len() >= 1024 {
            rates.retain(|_, (opened, _)| opened.elapsed() < RATE_WINDOW);
        }
        let (opened, count) = rates
            .entry(principal.to_owned())
            .or_insert((Instant::now(), 0));
        if opened.elapsed() >= RATE_WINDOW {
            *opened = Instant::now();
            *count = 0;
        }
        if *count >= self.modern_rate_limit {
            return false;
        }
        *count += 1;
        true
    }

    /// Records plugin trust in `store` instead of the machine's own store.
    pub fn with_plugin_trust_store(mut self, store: std::path::PathBuf) -> Self {
        self.plugin_trust = Some(store);
        self
    }

    pub fn with_client_db(self, pool: sqlx::SqlitePool) -> Self {
        Self {
            client_db: Arc::new(tokio::sync::OnceCell::new_with(Some(pool))),
            ..self
        }
    }

    /// The request slots of one principal.
    fn principal_slots(&self, principal: &str) -> Arc<Semaphore> {
        let mut slots = self
            .principal_slots
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if slots.len() >= 1024 {
            // Forget principals with no request in flight.
            slots.retain(|_, slot| Arc::strong_count(slot) > 1);
        }
        slots
            .entry(principal.to_owned())
            .or_insert_with(|| Arc::new(Semaphore::new(MAX_REQUESTS_PER_PRINCIPAL)))
            .clone()
    }

    async fn client_db(&self) -> Result<&sqlx::SqlitePool, String> {
        self.client_db
            .get_or_try_init(|| async {
                let path = ax_global_db::global_db_path().map_err(|e| e.to_string())?;
                ax_global_db::open_and_init(&path)
                    .await
                    .map_err(|e| e.to_string())
            })
            .await
    }

    /// Takes a project's lock alone, as an index run does, until the guard is
    /// dropped. For embedders that change a project's index themselves, and tests.
    pub async fn hold_project(&self, project: &str) -> tokio::sync::OwnedRwLockWriteGuard<()> {
        project_lock(self, project).await.write_owned().await
    }

    /// Overrides how long an admin call may take and how many index-changing
    /// calls may be in flight. For tests and embedders with other limits.
    pub fn with_admin_limits(mut self, timeout: Duration, mutation_slots: usize) -> Self {
        self.admin_timeout = timeout;
        self.admin_slots = Arc::new(Semaphore::new(mutation_slots));
        self
    }
}

pub fn router(state: RemoteState) -> Router {
    let provider = state
        .verifier
        .oauth_store()
        .map(|store| super::oauth::router(store, state.config.clone()));
    let app = Router::new()
        .route("/health", get(health))
        .route("/.well-known/oauth-protected-resource", get(metadata))
        .route("/_ax/host/status", axum::routing::post(host_status))
        .route("/_ax/host/stop", axum::routing::post(host_stop))
        .route(
            "/projects/{project}/mcp",
            axum::routing::post(post).delete(delete),
        )
        .route("/projects/{project}/events", get(events))
        .layer(DefaultBodyLimit::max(128 * 1024))
        .with_state(state);
    match provider {
        Some(provider) => app.merge(provider),
        None => app,
    }
}

fn control(state: &RemoteState, headers: &HeaderMap) -> bool {
    use subtle::ConstantTimeEq;
    let Some(expected) = &state.control else {
        return false;
    };
    let Some(candidate) = bearer_token(headers) else {
        return false;
    };
    expected.len() == candidate.len() && bool::from(expected.as_bytes().ct_eq(candidate.as_bytes()))
}
/// Runs a tool call as the credential's caller, so the agent checks inside
/// policy tools judge it (review 08-6). A build without the `orchestration`
/// feature has no such checks and runs the call as it is.
#[cfg(feature = "orchestration")]
macro_rules! as_caller {
    ($caller:expr, $call:expr) => {
        crate::orchestration_host::as_caller($caller, $call)
    };
}
#[cfg(not(feature = "orchestration"))]
macro_rules! as_caller {
    ($caller:expr, $call:expr) => {
        $call
    };
}

/// Unauthenticated: `ready` says this server answers (ax-admin's discovery
/// and probes read it so); `orchestration` is the readiness of the services
/// it hosts from the health model (SPEC-11 U5), from their own reports in
/// memory: counts by state only, no project, path, owner or error text, and
/// no database read.
/// Built without the `orchestration` feature (SPEC-12 V8) it hosts none.
#[cfg(feature = "orchestration")]
async fn health(State(state): State<RemoteState>) -> Response {
    let reports: Vec<_> = state
        .orchestration
        .iter()
        .map(|handle| handle.get())
        .collect();
    let orchestration = ax_orchestrator::health::services_summary(&reports);
    no_store(Json(json!({"ready": true, "orchestration": orchestration})).into_response())
}

#[cfg(not(feature = "orchestration"))]
async fn health(State(_state): State<RemoteState>) -> Response {
    no_store(Json(json!({"ready": true})).into_response())
}

async fn host_status(State(state): State<RemoteState>, headers: HeaderMap) -> Response {
    if !control(&state, &headers) {
        return error(
            StatusCode::UNAUTHORIZED,
            "Local control authorization required",
        );
    }
    no_store(Json(json!({"ready":true,"publicUrl":state.config.public_url})).into_response())
}
async fn host_stop(State(state): State<RemoteState>, headers: HeaderMap) -> Response {
    if !control(&state, &headers) {
        return error(
            StatusCode::UNAUTHORIZED,
            "Local control authorization required",
        );
    }
    if state
        .shutdown
        .as_ref()
        .is_none_or(|tx| tx.send(true).is_err())
    {
        return error(StatusCode::CONFLICT, "Service cannot stop");
    }
    no_store(Json(json!({"stopping":true})).into_response())
}

async fn metadata(State(state): State<RemoteState>) -> Response {
    no_store(Json(json!({"resource":state.config.public_url, "authorization_servers":[state.config.oauth.issuer], "scopes_supported":scopes_supported(&state.config), "bearer_methods_supported":["header"]})).into_response())
}

/// `ax:admin` is advertised only where a token can carry it: an external
/// provider with an admin subject. The built-in authorization server rejects
/// scopes it does not issue, so a client that asks for every advertised scope
/// must not be told about one it cannot get. API keys need no OAuth scope.
fn scopes_supported(config: &RemoteConfig) -> Vec<&'static str> {
    let mut scopes = vec![CONTEXT_SCOPE, WRITE_SCOPE];
    if !config.oauth.built_in && config.projects.iter().any(|p| !p.admin_subjects.is_empty()) {
        scopes.push(ADMIN_SCOPE);
    }
    scopes
}

fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert("cache-control", HeaderValue::from_static("no-store"));
    response
}
fn error(status: StatusCode, message: &str) -> Response {
    no_store((status, Json(json!({"error":message}))).into_response())
}
fn challenge(state: &RemoteState, status: StatusCode, scope: &str) -> Response {
    let mut response = error(
        status,
        if status == StatusCode::UNAUTHORIZED {
            "Authentication required"
        } else {
            "Access denied"
        },
    );
    let value = format!(
        "Bearer resource_metadata=\"{}\", scope=\"{}\", error=\"{}\"",
        state.config.metadata_url(),
        scope,
        if status == StatusCode::UNAUTHORIZED {
            "invalid_token"
        } else {
            "insufficient_scope"
        }
    );
    if let Ok(header) = HeaderValue::from_str(&value) {
        response.headers_mut().insert("www-authenticate", header);
    }
    response
}
/// A JSON-RPC error answered with HTTP `status`, as the 2026-07-28 transport
/// requires for protocol errors.
fn rpc_error(
    status: StatusCode,
    id: Option<Value>,
    code: i32,
    message: &str,
    data: Option<Value>,
) -> Response {
    let mut error = json!({"code": code, "message": message});
    if let Some(data) = data {
        error["data"] = data;
    }
    no_store((status, Json(json!({"jsonrpc":"2.0","id":id,"error":error}))).into_response())
}

/// `UnsupportedProtocolVersionError`, listing every version this server speaks.
fn unsupported_version(id: Option<Value>, requested: Option<&str>) -> Response {
    rpc_error(
        StatusCode::BAD_REQUEST,
        id,
        crate::protocol::UNSUPPORTED_PROTOCOL_VERSION,
        crate::protocol::UNSUPPORTED_VERSION_MESSAGE,
        Some(crate::protocol::unsupported_version_data(requested)),
    )
}

fn rpc(id: Option<Value>, result: Result<Value, (&str, i32)>) -> Response {
    let body = match result {
        Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
        Err((message, code)) => {
            json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
        }
    };
    no_store(Json(body).into_response())
}

async fn authorize(
    state: &RemoteState,
    headers: &HeaderMap,
    project: &str,
) -> Result<
    (
        Principal,
        Project,
        Option<ax_global_db::access::ClientPrincipal>,
    ),
    Box<Response>,
> {
    if let Some(origin) = headers.get("origin") {
        let origin = origin
            .to_str()
            .map_err(|_| Box::new(error(StatusCode::FORBIDDEN, "Invalid origin")))?;
        if origin != state.config.public_url
            && !state
                .config
                .allowed_origins
                .iter()
                .any(|o| o.trim_end_matches('/') == origin)
        {
            return Err(Box::new(error(
                StatusCode::FORBIDDEN,
                "Origin is not allowed",
            )));
        }
    }
    let token = bearer_token(headers)
        .ok_or_else(|| Box::new(challenge(state, StatusCode::UNAUTHORIZED, CONTEXT_SCOPE)))?;
    let client = if token.starts_with("axc_") {
        let db = state.client_db().await.map_err(|_| {
            Box::new(error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Access database unavailable",
            ))
        })?;
        Some(
            ax_global_db::access::authenticate_client_token(db, token)
                .await
                .ok()
                .flatten()
                .ok_or_else(|| {
                    Box::new(challenge(state, StatusCode::UNAUTHORIZED, CONTEXT_SCOPE))
                })?,
        )
    } else {
        None
    };
    let principal = if let Some(client) = &client {
        let mut scopes = HashSet::from([CONTEXT_SCOPE.to_string()]);
        if client.allows("memory:write") || client.allows("share:write") {
            scopes.insert(WRITE_SCOPE.to_string());
        }
        Principal {
            id: format!("client:{}", client.client_id),
            subject: Some(client.member_id.clone()),
            scopes,
            key_projects: Vec::new(),
            key_write: false,
            key_admin: false,
        }
    } else {
        state
            .verifier
            .verify(token)
            .await
            .map_err(|_| Box::new(challenge(state, StatusCode::UNAUTHORIZED, CONTEXT_SCOPE)))?
    };
    let project = state
        .config
        .projects
        .iter()
        .find(|p| p.id == project)
        .ok_or_else(|| Box::new(error(StatusCode::NOT_FOUND, "Unknown project")))?
        .clone();
    if !principal.permits(&project) {
        return Err(Box::new(challenge(
            state,
            StatusCode::FORBIDDEN,
            CONTEXT_SCOPE,
        )));
    }
    Ok((principal, project, client))
}

/// Drops expired sessions and makes room for one more session of `principal`:
/// at its cap, its least recently used session is closed. False when the server
/// has no room left for it.
fn session_room(sessions: &mut HashMap<String, Session>, principal: &str) -> bool {
    sessions.retain(|_, s| s.last_seen.elapsed() < SESSION_TTL);
    let mut own: Vec<(Instant, String)> = sessions
        .iter()
        .filter(|(_, s)| s.principal == principal)
        .map(|(id, s)| (s.last_seen, id.clone()))
        .collect();
    if own.len() >= MAX_SESSIONS_PER_PRINCIPAL {
        own.sort();
        for (_, id) in own.iter().take(own.len() + 1 - MAX_SESSIONS_PER_PRINCIPAL) {
            sessions.remove(id);
        }
    }
    sessions.len() < MAX_SESSIONS
}

/// Whether this `ax_memory_manage` call changes a memory. Reads (list, get) need
/// only the context grant, as `ax_recall` does; changes need write, as `ax_remember`.
/// Whether this `ax_project_memory` call changes a note.
fn project_memory_writes(args: &Value) -> bool {
    args.get("action")
        .and_then(Value::as_str)
        .is_some_and(|action| crate::tools::PROJECT_MEMORY_WRITE_ACTIONS.contains(&action))
}

/// Whether this `ax_artifact`, `ax_intel` or `ax_track` call changes something.
fn intel_writes(name: &str, args: &Value) -> bool {
    let action = args.get("action").and_then(Value::as_str);
    match name {
        "ax_track" => action.is_some_and(|a| ax_usage::tracker::WRITE_ACTIONS.contains(&a)),
        "ax_artifact" => {
            action.is_some_and(|a| crate::intel_tool::ARTIFACT_WRITE_ACTIONS.contains(&a))
        }
        "ax_intel" => action.is_some_and(|a| crate::intel_tool::INTEL_WRITE_ACTIONS.contains(&a)),
        _ => false,
    }
}

fn memory_manage_writes(args: &Value) -> bool {
    args.get("action")
        .and_then(Value::as_str)
        .is_some_and(|action| crate::tools::MEMORY_MANAGE_WRITE_ACTIONS.contains(&action))
}

/// Whether this `ax_specs` call changes a spec (save, approve, import).
fn specs_writes(args: &Value) -> bool {
    args.get("action")
        .and_then(Value::as_str)
        .is_some_and(|action| crate::tools::SPECS_WRITE_ACTIONS.contains(&action))
}

/// Whether this `ax_budget` call changes the stored budget (`action=set`).
fn budget_writes(args: &Value) -> bool {
    args.get("action")
        .and_then(Value::as_str)
        .is_some_and(|action| crate::tools::BUDGET_WRITE_ACTIONS.contains(&action))
}

/// `ax_offline` actions that change the spool or the database.
fn offline_writes(args: &Value) -> bool {
    !matches!(
        args.get("action").and_then(Value::as_str),
        None | Some(
            "status"
                | "list"
                | "inspect"
                | "validate"
                | "conflicts"
                | "doctor"
                | "clients"
                | "settings"
        )
    )
}

pub fn tool_permitted(name: &str, args: &Value, write: bool) -> bool {
    // A client without the admin grant uploads its offline events: the
    // remote cannot read the client's files (SPEC.md section 5.3). Only
    // `status` (to learn the project id) and `import` are open to it.
    if name == "ax_offline" {
        return write
            && matches!(
                args.get("action").and_then(Value::as_str),
                Some("status" | "import")
            );
    }
    if name == "ax_policy_capture" && args.get("action").and_then(Value::as_str) == Some("save") {
        return write;
    }
    if name == "ax_memory_manage" {
        return write || !memory_manage_writes(args);
    }
    if name == "ax_project_memory" {
        return write || !project_memory_writes(args);
    }
    if name == "ax_artifact" || name == "ax_intel" || name == "ax_track" {
        return write || !intel_writes(name, args);
    }
    CONTEXT_TOOLS.contains(&name) || (write && WRITE_TOOLS.contains(&name))
}

async fn project_lock(state: &RemoteState, project: &str) -> Arc<tokio::sync::RwLock<()>> {
    state
        .mutations
        .lock()
        .await
        .entry(project.to_owned())
        .or_default()
        .clone()
}

/// Who may use `ax_access`, and as what: a client token with at least one
/// `admin:*` scope, or a credential with the project admin grant.
fn access_actor(
    principal: &Principal,
    client: Option<&ax_global_db::access::ClientPrincipal>,
    admin: bool,
) -> Option<crate::access_tool::Actor> {
    match client {
        Some(client) => Some(crate::access_tool::Actor::client(client)).filter(|actor| actor.any()),
        None => admin.then(|| crate::access_tool::Actor::project_admin(principal.id.clone())),
    }
}

/// Runs `ax_access` against the machine's access database. It does not go
/// through the project engine, so its answer (which may hold a new token) is
/// never written to a trace or the call log.
/// Adds what this server may say about itself to an `ax_settings` answer:
/// its public address, the project, how people sign in and whether
/// replication can run here. Never a key, a key hash, a signing key or a path.
fn add_remote_status(value: &mut Value, state: &RemoteState, project: &str) {
    let Some(status) = value
        .pointer_mut("/structuredContent/status")
        .and_then(Value::as_object_mut)
    else {
        return;
    };
    let config = &state.config;
    let sign_in = if config.oauth.built_in {
        json!({ "built_in": true })
    } else {
        let provider = reqwest::Url::parse(&config.oauth.issuer)
            .ok()
            .and_then(|issuer| issuer.host_str().map(str::to_owned));
        json!({ "built_in": false, "provider": provider })
    };
    #[cfg(feature = "replication")]
    let replication = state.replication.is_some();
    #[cfg(not(feature = "replication"))]
    let replication = false;
    status.insert(
        "remote".into(),
        json!({
            "public_url": config.public_url,
            "project": project,
            "project_url": format!("{}/projects/{project}/mcp", config.public_url),
            "sign_in": sign_in,
            "replication": replication,
        }),
    );
}

async fn access_call(
    id: Option<Value>,
    actor: &crate::access_tool::Actor,
    args: &Value,
) -> Response {
    let pool = match ax_global_db::global_db_path() {
        Ok(path) => ax_global_db::open_and_init(&path).await.ok(),
        Err(_) => None,
    };
    let Some(pool) = pool else {
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Access database unavailable",
        );
    };
    let result = match crate::access_tool::access_tool(&pool, actor, args).await {
        Ok(mut value) => {
            let text = value
                .as_object_mut()
                .and_then(|o| o.remove("text"))
                .and_then(|t| t.as_str().map(str::to_owned))
                .unwrap_or_default();
            json!({"content":[{"type":"text","text":text}],"structuredContent":value,"isError":false})
        }
        Err(message) => json!({"content":[{"type":"text","text":message}],"isError":true}),
    };
    rpc(id, Ok(result))
}

/// Who is offered `ax_global_policy`, and as what. The project admin grant
/// has an owner's rights, as for `ax_access`. A client token changes with the
/// `admin:global-policy` scope, which only an owner or an appointed manager
/// can carry; a client token with another admin scope reads. Every other
/// credential reads global rules and skills where it always did (`ax_rules`,
/// `ax_skill`) and is not offered this tool.
fn global_policy_actor(
    principal: &Principal,
    client: Option<&ax_global_db::access::ClientPrincipal>,
    admin: bool,
) -> Option<super::global_policy::Actor> {
    match client {
        Some(client) => {
            let actor = super::global_policy::Actor::client(client);
            (actor.manage || crate::access_tool::Actor::client(client).any()).then_some(actor)
        }
        None => admin.then(|| super::global_policy::Actor::project_admin(principal.id.clone())),
    }
}

/// Runs `ax_global_policy` against the machine's access database. Like
/// `ax_access` it does not go through the project engine: it is about the
/// machine, not about the project of the connection. A change runs to its end
/// also when this request is cancelled.
async fn global_policy_call(
    id: Option<Value>,
    actor: super::global_policy::Actor,
    args: Value,
) -> Response {
    let work = async move {
        let path = ax_global_db::global_db_path().map_err(|_| ())?;
        let home = ax_utils::paths::home_dir().ok_or(())?;
        let pool = ax_global_db::open_and_init(&path).await.map_err(|_| ())?;
        let result = super::global_policy::tool(&pool, &home, &actor, &args).await;
        pool.close().await;
        Ok::<_, ()>(result)
    };
    let Ok(Ok(result)) = tokio::spawn(work).await else {
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Access database unavailable",
        );
    };
    let result = match result {
        Ok(mut value) => {
            let text = value
                .as_object_mut()
                .and_then(|o| o.remove("text"))
                .and_then(|t| t.as_str().map(str::to_owned))
                .unwrap_or_default();
            json!({"content":[{"type":"text","text":text}],"structuredContent":value,"isError":false})
        }
        Err(message) => json!({"content":[{"type":"text","text":message}],"isError":true}),
    };
    rpc(id, Ok(result))
}

/// Who may use `ax_api_keys`, and with which grants of its own: a credential
/// with the project admin grant, or a client token that may manage clients.
fn api_keys_caller(
    principal: &Principal,
    client: Option<&ax_global_db::access::ClientPrincipal>,
    project: &Project,
    admin: bool,
) -> Option<super::api_keys::Caller> {
    let allowed = match client {
        Some(client) => crate::access_tool::Actor::client(client).clients,
        None => admin,
    };
    allowed.then(|| super::api_keys::Caller {
        project: project.id.clone(),
        key_id: principal.id.strip_prefix("key:").map(str::to_owned),
        write: principal.can_write(project),
        admin,
    })
}

/// Runs `ax_api_keys`. Like `ax_access` it is answered before the project
/// engine, so a new key never reaches a trace or the call log.
async fn api_keys_call(
    state: &RemoteState,
    id: Option<Value>,
    principal: &Principal,
    client: Option<&ax_global_db::access::ClientPrincipal>,
    caller: super::api_keys::Caller,
    args: Value,
) -> Response {
    let store = state.verifier.api_keys().clone();
    // The change reads and writes the configuration file.
    let done = tokio::task::spawn_blocking(move || {
        let mut audit = Vec::new();
        let result = store.tool(&caller, &args, &mut audit);
        (result, audit)
    })
    .await;
    let Ok((result, audit)) = done else {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "API keys unavailable");
    };
    if !audit.is_empty() {
        // Best effort, as for `ax_access`: the change stands without its row.
        let pool = match ax_global_db::global_db_path() {
            Ok(path) => ax_global_db::open_and_init(&path).await.ok(),
            Err(_) => None,
        };
        if let Some(pool) = pool {
            for row in audit {
                let mut details = row.details;
                details["actor"] = json!(principal.id);
                details["via"] = json!("remote-mcp");
                let _ = ax_global_db::access::audit(
                    &pool,
                    client.map(|c| c.member_id.as_str()),
                    client.map(|c| c.client_id.as_str()),
                    row.event,
                    "api_key",
                    &row.key,
                    &details,
                )
                .await;
            }
        }
    }
    let result = match result {
        Ok(mut value) => {
            let text = value
                .as_object_mut()
                .and_then(|o| o.remove("text"))
                .and_then(|t| t.as_str().map(str::to_owned))
                .unwrap_or_default();
            json!({"content":[{"type":"text","text":text}],"structuredContent":value,"isError":false})
        }
        Err(message) => json!({"content":[{"type":"text","text":message}],"isError":true}),
    };
    rpc(id, Ok(result))
}

/// Who may use `ax_knowledge_export`: a credential with the project admin
/// grant. A client token never holds that grant.
fn knowledge_export_allowed(
    client: Option<&ax_global_db::access::ClientPrincipal>,
    admin: bool,
) -> bool {
    client.is_none() && admin
}

/// Who may use `ax_vault_folders`: a credential with the project admin grant.
/// By the owner's decision that credential may add any folder the server
/// process can read; a client token never holds the grant.
fn vault_folders_allowed(
    client: Option<&ax_global_db::access::ClientPrincipal>,
    admin: bool,
) -> bool {
    client.is_none() && admin
}

/// One audit row for `ax_vault_folders`. Best effort.
async fn vault_audit(
    principal: &Principal,
    client: Option<&ax_global_db::access::ClientPrincipal>,
    event: &str,
    folder: &str,
    mut details: Value,
) {
    let Ok(path) = ax_global_db::global_db_path() else {
        return;
    };
    let Ok(pool) = ax_global_db::open_and_init(&path).await else {
        return;
    };
    details["actor"] = json!(principal.id);
    details["via"] = json!("remote-mcp");
    let _ = ax_global_db::access::audit(
        &pool,
        client.map(|c| c.member_id.as_str()),
        client.map(|c| c.client_id.as_str()),
        event,
        "vault_folder",
        folder,
        &details,
    )
    .await;
}

/// Runs `ax_vault_folders`. A change runs to its end also when this request
/// is cancelled: the list and the memories never disagree because nobody waited.
async fn vault_folders_call(
    state: &RemoteState,
    id: Option<Value>,
    principal: &Principal,
    project: &Project,
    args: Value,
) -> Response {
    let running = state.vault_changes.clone();
    let root = project.root.clone();
    let project_id = project.id.clone();
    let work = async move {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(root.join(".ax/ax.db"))
                    .busy_timeout(Duration::from_secs(15)),
            )
            .await;
        let mut audit = Vec::new();
        let result = match pool {
            Ok(pool) => {
                let result = super::vault_folders::tool(
                    &running,
                    &project_id,
                    &root,
                    &pool,
                    &args,
                    &mut audit,
                )
                .await;
                pool.close().await;
                result
            }
            Err(_) => Err("Cannot open the project database".to_string()),
        };
        (result, audit)
    };
    let Ok((result, audit)) = tokio::spawn(work).await else {
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Vault folders unavailable",
        );
    };
    for row in audit {
        let mut details = row.details;
        details["project"] = json!(project.id);
        vault_audit(principal, None, row.event, &row.folder, details).await;
    }
    let result = match result {
        Ok(mut value) => {
            let text = value
                .as_object_mut()
                .and_then(|o| o.remove("text"))
                .and_then(|t| t.as_str().map(str::to_owned))
                .unwrap_or_default();
            json!({"content":[{"type":"text","text":text}],"structuredContent":value,"isError":false})
        }
        Err(message) => json!({"content":[{"type":"text","text":message}],"isError":true}),
    };
    rpc(id, Ok(result))
}

/// One audit row for a tool of the admin grant. Best effort: the answer
/// stands without its row.
async fn admin_audit(
    principal: &Principal,
    client: Option<&ax_global_db::access::ClientPrincipal>,
    subject_type: &str,
    subject: &str,
    event: &str,
    mut details: Value,
) {
    let Ok(path) = ax_global_db::global_db_path() else {
        return;
    };
    let Ok(pool) = ax_global_db::open_and_init(&path).await else {
        return;
    };
    details["actor"] = json!(principal.id);
    details["via"] = json!("remote-mcp");
    let _ = ax_global_db::access::audit(
        &pool,
        client.map(|c| c.member_id.as_str()),
        client.map(|c| c.client_id.as_str()),
        event,
        subject_type,
        subject,
        &details,
    )
    .await;
}

/// The one action name of `args` that is in `known`, else "other": an audit
/// row never holds the caller's own text.
fn known_action(args: &Value, known: &[&'static str], default: &'static str) -> &'static str {
    match args.get("action").and_then(Value::as_str) {
        None => default,
        Some(action) => known
            .iter()
            .copied()
            .find(|name| *name == action)
            .unwrap_or("other"),
    }
}

/// Who may use `ax_policy_review`: a credential with the project admin grant.
fn policy_review_allowed(
    client: Option<&ax_global_db::access::ClientPrincipal>,
    admin: bool,
) -> bool {
    client.is_none() && admin
}

/// Runs `ax_policy_review`. A decision runs to its end also when this
/// request is cancelled: an item is never half approved.
async fn policy_review_call(
    id: Option<Value>,
    principal: &Principal,
    project: &Project,
    args: Value,
) -> Response {
    let root = project.root.clone();
    let work = async move {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(root.join(".ax/ax.db"))
                    .busy_timeout(Duration::from_secs(15)),
            )
            .await;
        let mut audit = Vec::new();
        let result = match pool {
            Ok(pool) => {
                let result = super::policy_review::tool(&root, &pool, &args, &mut audit).await;
                pool.close().await;
                result
            }
            Err(_) => Err("Cannot open the project database".to_string()),
        };
        (result, audit)
    };
    let Ok((result, audit)) = tokio::spawn(work).await else {
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Policy review unavailable",
        );
    };
    for row in audit {
        let mut details = row.details;
        details["project"] = json!(project.id);
        admin_audit(
            principal,
            None,
            "policy_review",
            &row.id,
            row.event,
            details,
        )
        .await;
    }
    let result = match result {
        Ok(mut value) => {
            let text = value
                .as_object_mut()
                .and_then(|o| o.remove("text"))
                .and_then(|t| t.as_str().map(str::to_owned))
                .unwrap_or_default();
            json!({"content":[{"type":"text","text":text}],"structuredContent":value,"isError":false})
        }
        Err(message) => json!({"content":[{"type":"text","text":message}],"isError":true}),
    };
    rpc(id, Ok(result))
}

/// Runs `ax_login` against the access database of this machine.
async fn login_call(
    id: Option<Value>,
    principal: &Principal,
    project: &Project,
    args: Value,
) -> Response {
    let pool = match ax_global_db::global_db_path() {
        Ok(path) => ax_global_db::open_and_init(&path).await.ok(),
        Err(_) => None,
    };
    let Some(pool) = pool else {
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Access database unavailable",
        );
    };
    let mut audit = Vec::new();
    let result = super::login::tool(&pool, &args, &mut audit).await;
    for row in audit {
        let mut details = row.details;
        details["project"] = json!(project.id);
        admin_audit(
            principal,
            None,
            row.subject_type,
            &row.subject,
            row.event,
            details,
        )
        .await;
    }
    let result = match result {
        Ok(mut value) => {
            let text = value
                .as_object_mut()
                .and_then(|o| o.remove("text"))
                .and_then(|t| t.as_str().map(str::to_owned))
                .unwrap_or_default();
            json!({"content":[{"type":"text","text":text}],"structuredContent":value,"isError":false})
        }
        Err(message) => json!({"content":[{"type":"text","text":message}],"isError":true}),
    };
    rpc(id, Ok(result))
}

/// Runs `ax_policy_share`. A save or a sync runs to its end also when this
/// request is cancelled.
async fn policy_share_call(
    id: Option<Value>,
    principal: &Principal,
    project: &Project,
    args: Value,
) -> Response {
    let root = project.root.clone();
    let work = async move {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(root.join(".ax/ax.db"))
                    .busy_timeout(Duration::from_secs(15)),
            )
            .await;
        let mut audit = Vec::new();
        let result = match pool {
            Ok(pool) => {
                let result = super::policy_share::tool(&root, &pool, &args, &mut audit).await;
                pool.close().await;
                result
            }
            Err(_) => Err("Cannot open the project database".to_string()),
        };
        (result, audit)
    };
    let Ok((result, audit)) = tokio::spawn(work).await else {
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Policy sharing unavailable",
        );
    };
    for row in audit {
        admin_audit(
            principal,
            None,
            "policy_share",
            &project.id,
            row.event,
            row.details,
        )
        .await;
    }
    let result = match result {
        Ok(mut value) => {
            let text = value
                .as_object_mut()
                .and_then(|o| o.remove("text"))
                .and_then(|t| t.as_str().map(str::to_owned))
                .unwrap_or_default();
            json!({"content":[{"type":"text","text":text}],"structuredContent":value,"isError":false})
        }
        Err(message) => json!({"content":[{"type":"text","text":message}],"isError":true}),
    };
    rpc(id, Ok(result))
}

/// Runs `ax_policy_pack`. A change runs to its end also when this request is
/// cancelled: an import or a restore is never left half done.
async fn policy_pack_call(
    id: Option<Value>,
    principal: &Principal,
    project: &Project,
    args: Value,
) -> Response {
    let root = project.root.clone();
    let work = async move {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(root.join(".ax/ax.db"))
                    .busy_timeout(Duration::from_secs(15)),
            )
            .await;
        let mut audit = Vec::new();
        let result = match pool {
            Ok(pool) => {
                let result = super::policy_pack::tool(&root, &pool, &args, &mut audit).await;
                pool.close().await;
                result
            }
            Err(_) => Err("Cannot open the project database".to_string()),
        };
        (result, audit)
    };
    let Ok((result, audit)) = tokio::spawn(work).await else {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "Policy pack unavailable");
    };
    for row in audit {
        admin_audit(
            principal,
            None,
            "policy_pack",
            &project.id,
            row.event,
            row.details,
        )
        .await;
    }
    let result = match result {
        Ok(mut value) => {
            let text = value
                .as_object_mut()
                .and_then(|o| o.remove("text"))
                .and_then(|t| t.as_str().map(str::to_owned))
                .unwrap_or_default();
            json!({"content":[{"type":"text","text":text}],"structuredContent":value,"isError":false})
        }
        Err(message) => json!({"content":[{"type":"text","text":message}],"isError":true}),
    };
    rpc(id, Ok(result))
}

/// Who may use `ax_server`: a credential with the project admin grant.
fn server_stop_allowed(
    client: Option<&ax_global_db::access::ClientPrincipal>,
    admin: bool,
) -> bool {
    client.is_none() && admin
}

/// Who may use `ax_bridge_admin`: a signed-in credential with the project
/// admin grant, as AX Admin holds it. A team client is never one.
fn bridge_admin_allowed(
    client: Option<&ax_global_db::access::ClientPrincipal>,
    admin: bool,
) -> bool {
    client.is_none() && admin
}

fn bridge_answer(id: Option<Value>, result: Result<Value, String>) -> Response {
    let result = match result {
        Ok(mut value) => {
            let text = value
                .as_object_mut()
                .and_then(|o| o.remove("text"))
                .and_then(|t| t.as_str().map(str::to_owned))
                .unwrap_or_default();
            json!({"content":[{"type":"text","text":text}],"structuredContent":value,"isError":false})
        }
        Err(message) => json!({"content":[{"type":"text","text":message}],"isError":true}),
    };
    rpc(id, Ok(result))
}

/// Runs `ax_bridge_admin` on this machine's bridge store. Approvals and task
/// moves are written with `Writer::Admin` and the principal as `decided_by`.
/// A decision runs to its end also when this request is cancelled.
async fn bridge_admin_call(
    id: Option<Value>,
    principal: &Principal,
    project: &Project,
    args: Value,
) -> Response {
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("overview")
        .to_string();
    let approver = principal.id.clone();
    let work = {
        let args = args.clone();
        let action = action.clone();
        async move {
            let pool = ax_usage::open_pool().await.map_err(|e| e.to_string())?;
            ax_usage::bridge::admin::run(&pool, &action, &args, &approver).await
        }
    };
    let Ok(result) = tokio::spawn(work).await else {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "Bridge unavailable");
    };
    if ax_usage::bridge::admin::WRITE_ACTIONS.contains(&action.as_str()) {
        let action = known_action(&args, ax_usage::bridge::admin::ACTIONS, "overview");
        let mut details = json!({ "action": action, "project": project.id });
        match &result {
            Ok(v) => {
                details["messageId"] = v["messageId"].clone();
                details["type"] = v["type"].clone();
            }
            Err(_) => details["refused"] = json!(true),
        }
        admin_audit(
            principal,
            None,
            "bridge",
            &project.id,
            "bridge.decision",
            details,
        )
        .await;
    }
    bridge_answer(id, result)
}

/// Runs `ax_bridge_remote` (push, pull, put_file, get_file) on this
/// machine's bridge store. What arrives is stored with `Origin::Remote`.
async fn bridge_remote_call(id: Option<Value>, action: String, args: Value) -> Response {
    let work = async move {
        let pool = ax_usage::open_pool().await.map_err(|e| e.to_string())?;
        ax_usage::bridge::remote::serve(&pool, &action, &args).await
    };
    let Ok(result) = tokio::spawn(work).await else {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "Bridge unavailable");
    };
    bridge_answer(id, result)
}

fn bridge_admin_definition() -> Value {
    json!({
        "name": "ax_bridge_admin",
        "description": "Remote MCP only, admin grant. The agent bridge of this machine as AX Admin shows it, and the user's decisions. overview (default): threads with their ax sessions, tasks with approval state and durable tasks, findings, the newest messages, every decision. thread: one thread with envelopes and receipts. approve / deny: the user's answer to a task.request that asks for approval (message: its id, #seq or task id; deny needs reason). move: set a task's state (task, state). Decisions are written as the signed-in user and are the only approvals that count on this machine.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ax_usage::bridge::admin::ACTIONS, "description": "Default overview" },
                "thread": { "type": "string", "description": "thread: the thread id" },
                "message": { "type": "string", "description": "approve, deny: task.request id, #seq or task id" },
                "task": { "type": "string", "description": "move: T-NNN" },
                "state": { "type": "string", "enum": ax_usage::bridge::validate::MOVE_STATES, "description": "move: the new state" },
                "reason": { "type": "string", "description": "deny (required), move (optional)" },
                "note": { "type": "string", "description": "approve: optional note" },
                "limit": { "type": "integer", "description": "overview: newest messages to return (default 200)" }
            },
            "additionalProperties": false
        }
    })
}

fn bridge_remote_definition() -> Value {
    json!({
        "name": ax_usage::bridge::remote::TOOL,
        "description": "Remote MCP only. Bridge messages and receipts between machines (ax bridge push / pull). push stores messages and receipts (write grant); pull returns those after sinceSeq / sinceReceipt; put_file and get_file move attachment bytes in 64 KB chunks. Idempotent by message_id and (message_id, agent). Everything pushed is stored as origin remote: an approval that travels never counts as the user's word.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["push", "pull", "put_file", "get_file"] },
                "messages": { "type": "array", "items": { "type": "object" }, "description": "push: v1 envelopes, oldest first" },
                "receipts": { "type": "array", "items": { "type": "object" }, "description": "push: {message_id, agent, read_at, note}" },
                "sinceSeq": { "type": "integer" },
                "sinceReceipt": { "type": "integer" },
                "messageId": { "type": "string" },
                "path": { "type": "string" },
                "sha256": { "type": "string" },
                "size": { "type": "integer" },
                "offset": { "type": "integer" },
                "dataBase64": { "type": "string" }
            },
            "additionalProperties": false
        }
    })
}

fn server_definition() -> Value {
    json!({
        "name": "ax_server",
        "description": "Remote MCP only. This server process. status (default) says whether it can be stopped from here and how many projects it serves. stop with confirm: true shuts the whole server down for every project and every connected client, after running index operations finished. It cannot be started again through this connection: somebody at the machine, or its service manager, starts it.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["status", "stop"], "description": "Default status" },
                "confirm": { "type": "boolean", "description": "For stop: must be true" }
            },
            "additionalProperties": false
        }
    })
}

/// Runs `ax_server`. The stop is recorded before it begins, and the answer
/// is sent while the server shuts down gracefully.
async fn server_call(
    state: &RemoteState,
    id: Option<Value>,
    principal: &Principal,
    project: &Project,
    args: Value,
) -> Response {
    let fail = |message: &str| json!({"content":[{"type":"text","text":message}],"isError":true});
    let can_stop = state.shutdown.is_some();
    let result = 'answer: {
        let Some(arguments) = args.as_object() else {
            break 'answer fail("Tool arguments must be an object");
        };
        if let Some(extra) = arguments
            .keys()
            .find(|key| !matches!(key.as_str(), "action" | "confirm" | "session"))
        {
            break 'answer fail(&format!("unknown argument {extra:?}"));
        }
        match args
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or("status")
        {
            "status" => {
                let projects = state.config.projects.len();
                json!({
                    "content":[{"type":"text","text":format!("This server serves {projects} projects")}],
                    "structuredContent":{"canStop":can_stop,"projects":projects},
                    "isError":false
                })
            }
            "stop" => {
                if args.get("confirm") != Some(&Value::Bool(true)) {
                    break 'answer fail("Nothing was stopped. To stop this server, call stop with confirm: true. It ends the server for every project and every client, and it cannot be started again through this connection.");
                }
                let Some(shutdown) = state.shutdown.as_ref() else {
                    break 'answer fail("This server cannot be stopped from here");
                };
                admin_audit(
                    principal,
                    None,
                    "server",
                    &state.config.public_url,
                    "server.stopped",
                    json!({ "project": project.id }),
                )
                .await;
                if shutdown.send(true).is_err() {
                    break 'answer fail("This server cannot be stopped from here");
                }
                json!({
                    "content":[{"type":"text","text":"The server is stopping. Start it again on the machine itself."}],
                    "structuredContent":{"stopping":true},
                    "isError":false
                })
            }
            other => fail(&format!("unknown action {other:?}: use status or stop")),
        }
    };
    rpc(id, Ok(result))
}

/// Who may use `ax_orchestration`: a credential with the project admin grant.
/// A build without the `orchestration` feature has no such tool (SPEC-12 V8).
#[cfg(feature = "orchestration")]
fn orchestration_allowed(
    client: Option<&ax_global_db::access::ClientPrincipal>,
    admin: bool,
) -> bool {
    client.is_none() && admin
}

/// Runs `ax_orchestration`. The server records; a scheduler on the machine executes.
#[cfg(feature = "orchestration")]
async fn orchestration_call(
    id: Option<Value>,
    project: &Project,
    principal: &Principal,
    args: Value,
) -> Response {
    // The credential's own identity is the actor (SPEC-05 X18): the member it
    // was issued to, else the key's id.
    let identity = ax_orchestrator::gate::Identity::ProjectAdmin {
        actor: principal
            .subject
            .clone()
            .unwrap_or_else(|| principal.id.clone()),
    };
    let result = match super::orchestration::remote_tool(&project.root, &args, &identity).await {
        Ok(mut value) => {
            let text = value
                .as_object_mut()
                .and_then(|o| o.remove("text"))
                .and_then(|t| t.as_str().map(str::to_owned))
                .unwrap_or_default();
            json!({"content":[{"type":"text","text":text}],"structuredContent":value,"isError":false})
        }
        Err(message) => json!({"content":[{"type":"text","text":message}],"isError":true}),
    };
    rpc(id, Ok(result))
}

/// Who may use `ax_plugins`: a credential with the project admin grant. It
/// may trust a plugin, which lets that plugin's code run on this machine.
fn plugins_allowed(client: Option<&ax_global_db::access::ClientPrincipal>, admin: bool) -> bool {
    client.is_none() && admin
}

/// The answer of a tool that is answered here, not by the project engine.
fn direct_answer(result: Result<Value, String>) -> Value {
    match result {
        Ok(mut value) => {
            let text = value
                .as_object_mut()
                .and_then(|o| o.remove("text"))
                .and_then(|t| t.as_str().map(str::to_owned))
                .unwrap_or_default();
            json!({"content":[{"type":"text","text":text}],"structuredContent":value,"isError":false})
        }
        Err(message) => json!({"content":[{"type":"text","text":message}],"isError":true}),
    }
}

/// Who may use `ax_sign_ins`: a credential with the project admin grant, on a
/// server that runs the built-in sign-in. `None` otherwise.
fn sign_ins_store(
    state: &RemoteState,
    client: Option<&ax_global_db::access::ClientPrincipal>,
    admin: bool,
) -> Option<super::oauth::OAuthStore> {
    if client.is_some() || !admin {
        return None;
    }
    state.verifier.oauth_store()
}

/// Runs `ax_sign_ins`. Answered before the project engine, so a decision on a
/// sign-in never reaches a trace or the call log.
async fn sign_ins_call(
    id: Option<Value>,
    principal: &Principal,
    project: &Project,
    store: super::oauth::OAuthStore,
    args: Value,
) -> Response {
    let result = super::sign_ins::tool(&store, &project.id, &args).await;
    if let Ok(value) = &result {
        if let (Some(request), Some(decision)) = (
            value.get("changed").and_then(Value::as_str),
            value.get("decision").and_then(Value::as_str),
        ) {
            let subject = value["requests"]
                .as_array()
                .and_then(|all| all.iter().find(|r| r["id"] == request))
                .cloned()
                .unwrap_or(Value::Null);
            admin_audit(
                principal,
                None,
                "sign_in",
                request,
                &format!("sign_in.{decision}"),
                json!({
                    "project": project.id,
                    "client": subject["clientName"],
                    "scope": subject["scope"],
                }),
            )
            .await;
        }
    }
    rpc(id, Ok(direct_answer(result)))
}

/// Runs `ax_plugins`: reads the plugin folders of the project, and reads or
/// changes the trust store of this machine.
async fn plugins_call(
    state: &RemoteState,
    id: Option<Value>,
    principal: &Principal,
    project: &Project,
    args: Value,
) -> Response {
    let root = project.root.clone();
    let store = state
        .plugin_trust
        .clone()
        .or_else(ax_plugins::trust_store_path);
    let done = tokio::task::spawn_blocking(move || {
        let mut audit = Vec::new();
        let result = super::plugins::tool(&root, &args, store.as_deref(), &mut audit);
        (result, audit)
    })
    .await;
    let Ok((result, audit)) = done else {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "Plugins unavailable");
    };
    for row in audit {
        let mut details = row.details;
        details["project"] = json!(project.id);
        admin_audit(principal, None, "plugin", &row.plugin, row.event, details).await;
    }
    let result = match result {
        Ok(mut value) => {
            let text = value
                .as_object_mut()
                .and_then(|o| o.remove("text"))
                .and_then(|t| t.as_str().map(str::to_owned))
                .unwrap_or_default();
            json!({"content":[{"type":"text","text":text}],"structuredContent":value,"isError":false})
        }
        Err(message) => json!({"content":[{"type":"text","text":message}],"isError":true}),
    };
    rpc(id, Ok(result))
}

/// One audit row for `ax_knowledge_export`. Best effort: the answer stands
/// without its row.
async fn knowledge_audit(
    principal: &Principal,
    client: Option<&ax_global_db::access::ClientPrincipal>,
    project: &str,
    event: &str,
    mut details: Value,
) {
    let Ok(path) = ax_global_db::global_db_path() else {
        return;
    };
    let Ok(pool) = ax_global_db::open_and_init(&path).await else {
        return;
    };
    details["actor"] = json!(principal.id);
    details["via"] = json!("remote-mcp");
    let _ = ax_global_db::access::audit(
        &pool,
        client.map(|c| c.member_id.as_str()),
        client.map(|c| c.client_id.as_str()),
        event,
        "knowledge_export",
        project,
        &details,
    )
    .await;
}

/// Runs `ax_knowledge_export`. An export runs to its end also when this
/// request is cancelled or times out: half a bundle is never left behind
/// because nobody waited.
async fn knowledge_export_call(
    state: &RemoteState,
    id: Option<Value>,
    principal: &Principal,
    project: &Project,
    args: Value,
) -> Response {
    let running = state.exports.clone();
    let root = project.root.clone();
    let project_id = project.id.clone();
    let work = async move {
        let graph = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(root.join(".ax/ax.db"))
                    .read_only(true),
            )
            .await;
        let mut audit = Vec::new();
        let result = match graph {
            Ok(graph) => {
                let result = super::knowledge_export::tool(
                    &running,
                    &project_id,
                    &root,
                    &graph,
                    &args,
                    &mut audit,
                )
                .await;
                graph.close().await;
                result
            }
            Err(_) => Err("Cannot open the project database".to_string()),
        };
        (result, audit)
    };
    let Ok((result, audit)) = tokio::spawn(work).await else {
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Knowledge export unavailable",
        );
    };
    for row in audit {
        knowledge_audit(principal, None, &project.id, row.event, row.details).await;
    }
    let result = match result {
        Ok(mut value) => {
            let text = value
                .as_object_mut()
                .and_then(|o| o.remove("text"))
                .and_then(|t| t.as_str().map(str::to_owned))
                .unwrap_or_default();
            json!({"content":[{"type":"text","text":text}],"structuredContent":value,"isError":false})
        }
        Err(message) => json!({"content":[{"type":"text","text":message}],"isError":true}),
    };
    rpc(id, Ok(result))
}

/// Who may use `ax_replication`: a credential with the project admin grant,
/// or a client token that may manage nodes. `None` also when this server
/// cannot run the service at all.
#[cfg(feature = "replication")]
fn replication_caller(
    state: &RemoteState,
    client: Option<&ax_global_db::access::ClientPrincipal>,
    admin: bool,
) -> Option<super::replication::Caller> {
    state.replication.as_ref()?;
    let allowed = match client {
        Some(client) => crate::access_tool::Actor::client(client).nodes,
        None => admin,
    };
    allowed.then_some(super::replication::Caller { admin })
}

/// Runs `ax_replication`. Answered before the project engine, so a
/// credential never reaches a trace or the call log.
#[cfg(feature = "replication")]
async fn replication_call(
    state: &RemoteState,
    id: Option<Value>,
    principal: &Principal,
    client: Option<&ax_global_db::access::ClientPrincipal>,
    project: &Project,
    caller: super::replication::Caller,
    args: Value,
) -> Response {
    let Some(host) = state.replication.clone() else {
        return error(StatusCode::FORBIDDEN, "Tool is unavailable remotely");
    };
    let root = project.root.clone();
    let project_id = project.id.clone();
    let actor = principal.id.clone();
    let ids = client.map(|c| (c.member_id.clone(), c.client_id.clone()));
    // A change runs to its end also when this request is cancelled or times
    // out: there is never a running service without saved settings.
    let done = super::replication::detached(async move {
        let access = match ax_global_db::global_db_path() {
            Ok(path) => ax_global_db::open_and_init(&path)
                .await
                .map_err(|_| "Access database unavailable".to_string()),
            Err(_) => Err("Access database unavailable".to_string()),
        };
        let graph = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(root.join(".ax/ax.db"))
                    .read_only(true),
            )
            .await;
        let mut audit = Vec::new();
        let result = match graph {
            Ok(graph) => {
                let result = super::replication::tool(
                    &host,
                    &root,
                    &graph,
                    access.clone(),
                    &caller,
                    &args,
                    &mut audit,
                )
                .await;
                graph.close().await;
                result
            }
            Err(_) => Err("Cannot open the project database".to_string()),
        };
        // Best effort, as for `ax_access`: the change stands without its row.
        if let Ok(pool) = &access {
            for row in audit {
                let mut details = row.details;
                details["actor"] = json!(actor);
                details["via"] = json!("remote-mcp");
                let _ = ax_global_db::access::audit(
                    pool,
                    ids.as_ref().map(|i| i.0.as_str()),
                    ids.as_ref().map(|i| i.1.as_str()),
                    row.event,
                    "replication",
                    &project_id,
                    &details,
                )
                .await;
            }
        }
        result
    })
    .await;
    let result = match done {
        Some(Ok(mut value)) => {
            let text = value
                .as_object_mut()
                .and_then(|o| o.remove("text"))
                .and_then(|t| t.as_str().map(str::to_owned))
                .unwrap_or_default();
            json!({"content":[{"type":"text","text":text}],"structuredContent":value,"isError":false})
        }
        Some(Err(message)) => json!({"content":[{"type":"text","text":message}],"isError":true}),
        None => return error(StatusCode::INTERNAL_SERVER_ERROR, "Replication unavailable"),
    };
    rpc(id, Ok(result))
}

/// The client name ax-admin gives when it opens a session (`clientInfo`).
const ADMIN_CLIENT: &str = "ax-admin";

/// Tools that only read, whatever their arguments.
const READ_TOOLS: &[&str] = &[
    "ax_status",
    "ax_rules",
    "ax_skill",
    "ax_agents",
    "ax_explore",
    "ax_search",
    "ax_node",
    "ax_callers",
    "ax_callees",
    "ax_impact",
    "ax_path",
    "ax_cycles",
    "ax_api",
    "ax_context",
    "ax_affected",
    "ax_insights",
    "ax_report",
    "ax_recall",
    "ax_history",
    "ax_answer",
    "ax_expand",
    "ax_cache_status",
    "ax_files",
    "ax_cost",
    "ax_tool_economics",
    "ax_optimization_advice",
    "ax_logs",
    "ax_sessions",
    "ax_delivery",
    "ax_neural_status",
    "ax_neural_search",
    "ax_neural_rank",
    "ax_neural_predict",
    "ax_neural_explain",
    "ax_neural_model_list",
    "ax_neural_model_status",
];

/// Whether a call only reads (SPEC-11 U7, Q11-11): a read tool, or an admin
/// tool with a read action. A call that may change something, or a tool not
/// named here, is recorded as before.
fn admin_read(name: &str, args: &Value) -> bool {
    match name {
        "ax_policy_index" | "ax_policy_manage" | "ax_specs" | "ax_budget" => {
            !admin_call_mutates(name, args)
        }
        "ax_memory_manage" => !memory_manage_writes(args),
        "ax_project_memory" => !project_memory_writes(args),
        "ax_artifact" | "ax_intel" | "ax_track" => !intel_writes(name, args),
        "ax_neural_model" => !crate::model_tool::writes(args),
        _ => READ_TOOLS.contains(&name),
    }
}

pub fn admin_tool_permitted(name: &str, admin: bool) -> bool {
    admin && ADMIN_TOOLS.contains(&name)
}

/// Frontmatter keys a remote caller may set when saving a rule. Everything
/// that chooses where the rule is written (`source`, `storage`, `rootId`) or
/// that the schema does not know is refused, so a remote save can only write
/// `.agents/rules/<id>.mdc` inside the selected project.
const REMOTE_RULE_FRONTMATTER_KEYS: &[&str] = &[
    "id",
    "level",
    "alwaysApply",
    "globs",
    "triggers",
    "tags",
    "priority",
    "enabled",
    "status",
    "share",
    "scope",
    "group",
    "description",
];

/// A remote `ax_policy_capture` save: the rule (or the skill or agent it
/// carries, T-011) stays in the project, with the same frontmatter keys.
fn remote_capture_allowed(args: &Value) -> bool {
    let present: Vec<&str> = ["rule", "skill", "agent", "item"]
        .into_iter()
        .filter(|key| args.get(*key).is_some_and(|v| !v.is_null()))
        .collect();
    if present.is_empty() {
        return remote_rule_frontmatter_allowed(&args["rule"]["frontmatter"]);
    }
    present
        .iter()
        .all(|key| remote_rule_frontmatter_allowed(&args[*key]["frontmatter"]))
}

fn remote_rule_frontmatter_allowed(frontmatter: &Value) -> bool {
    let Some(fields) = frontmatter.as_object() else {
        return false;
    };
    if fields
        .keys()
        .any(|key| !REMOTE_RULE_FRONTMATTER_KEYS.contains(&key.as_str()))
    {
        return false;
    }
    if fields
        .get("scope")
        .is_some_and(|scope| scope.as_str() != Some("project"))
    {
        return false;
    }
    fields.get("id").and_then(Value::as_str).is_some_and(|id| {
        !id.is_empty()
            && id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    })
}

/// Whether an `ax_policy_manage` item stays in this project: no other scope
/// and no policy root of its own. `wide` is the holder of the global policy
/// capability: another scope is then the tool's to judge, a policy root is
/// refused as before.
fn remote_policy_manage_allowed(args: &Value, wide: bool) -> bool {
    let fm = &args["item"]["frontmatter"];
    // A personal agent (T-015) is named by a top-level `scope` too.
    let other_scope = |value: &Value| {
        value
            .get("scope")
            .and_then(Value::as_str)
            .is_some_and(|scope| scope != "project")
    };
    !((!wide && (other_scope(fm) || other_scope(args)))
        || fm.get("rootId").is_some_and(|id| !id.is_null())
        || fm.get("root_id").is_some_and(|id| !id.is_null()))
}

/// Who may change a rule or skill outside the project scope with
/// `ax_policy_manage`: whoever may change the global level with
/// `ax_global_policy` (docs/specs/admin-context-menus/SPEC.md, A1).
fn policy_scope_grant(
    principal: &Principal,
    client: Option<&ax_global_db::access::ClientPrincipal>,
    admin: bool,
) -> Option<crate::policy_scope_grant::Grant> {
    global_policy_actor(principal, client, admin)
        .filter(|actor| actor.manage)
        .map(|actor| crate::policy_scope_grant::Grant {
            label: actor.label,
            member_id: actor.member_id,
            client_id: actor.client_id,
        })
}

/// Whether this admin call changes the project (see `ADMIN_MUTATING_TOOLS`).
fn admin_call_mutates(name: &str, args: &Value) -> bool {
    if name == "ax_policy_index"
        && matches!(
            args.get("action").and_then(Value::as_str),
            Some("history" | "shared" | "export" | "sources" | "trash")
        )
    {
        return false;
    }
    if name == "ax_policy_manage"
        && matches!(
            args.get("action").and_then(Value::as_str),
            Some("get" | "pending")
        )
    {
        return false;
    }
    if name == "ax_specs" && !specs_writes(args) {
        return false;
    }
    if name == "ax_seeding" && !seeding_writes(args) {
        return false;
    }
    if name == "ax_budget" && !budget_writes(args) {
        return false;
    }
    if name == "ax_offline" {
        return offline_writes(args);
    }
    ADMIN_MUTATING_TOOLS.contains(&name)
}

/// Whether an `ax_history` call sets or clears the machine's default project.
fn history_default_project_writes(name: &str, args: &Value) -> bool {
    name == "ax_history"
        && args.get("action").and_then(Value::as_str) == Some("default_project")
        && (args.get("clear").and_then(Value::as_bool) == Some(true)
            || ["path", "project"].iter().any(|k| {
                args.get(*k)
                    .and_then(Value::as_str)
                    .is_some_and(|v| !v.trim().is_empty())
            }))
}

/// Whether an `ax_seeding` call changes files: apply, and an import that is
/// not a dry run.
fn seeding_writes(args: &Value) -> bool {
    match args.get("action").and_then(Value::as_str) {
        Some("apply") => true,
        Some("import") => args.get("dryRun").and_then(Value::as_bool) != Some(true),
        _ => false,
    }
}

fn client_tool_permitted(
    client: Option<&ax_global_db::access::ClientPrincipal>,
    name: &str,
    args: &Value,
) -> bool {
    let Some(client) = client else {
        return true;
    };
    let scope = match name {
        // Decided by `access_actor`: the admin:* scopes, not a context scope.
        "ax_access" => return true,
        // Decided by `global_policy_actor`: its own scope, or another admin scope to read.
        "ax_global_policy" => return true,
        // Decided by `api_keys_caller`.
        "ax_api_keys" => return true,
        // Decided by `replication_caller`.
        "ax_replication" => return true,
        // Decided by `knowledge_export_allowed`.
        "ax_knowledge_export" => return true,
        // Decided by `sign_ins_store`.
        "ax_sign_ins" => return true,
        // Decided by `plugins_allowed`.
        "ax_plugins" => return true,
        // Decided by `orchestration_allowed`.
        #[cfg(feature = "orchestration")]
        "ax_orchestration" => return true,
        // Decided by `vault_folders_allowed`.
        "ax_vault_folders" => return true,
        // Decided by `server_stop_allowed`.
        "ax_server" => return true,
        // Decided by `policy_review_allowed`.
        "ax_policy_review" => return true,
        // Decided by `policy_review_allowed` as well: the same grant.
        "ax_policy_pack" | "ax_policy_share" => return true,
        // Decided by `server_stop_allowed`: the admin grant.
        "ax_login" => return true,
        // Decided by `bridge_admin_allowed`: never a team client.
        "ax_bridge_admin" => return true,
        "ax_bridge_remote"
            if args
                .get("action")
                .and_then(Value::as_str)
                .is_some_and(|a| ax_usage::bridge::remote::WRITE_ACTIONS.contains(&a)) =>
        {
            "memory:write"
        }
        "ax_bridge_remote" => "memory:read",
        "ax_preflight" => "preflight:read",
        // Choosing or probing this machine's answer CLI is the model grant.
        "ax_answer" if crate::answer_backends::writes(args) => "admin:nodes",
        "ax_recall" | "ax_history" | "ax_answer" => "memory:read",
        "ax_remember" => "memory:write",
        // A turn the agent keeps itself is a kept turn and its memory.
        "ax_session" if args.get("action").and_then(Value::as_str) == Some("turn") => {
            "memory:write"
        }
        "ax_offline" => "memory:write",
        "ax_memory_manage" if memory_manage_writes(args) => "memory:write",
        "ax_project_memory" if project_memory_writes(args) => "memory:write",
        "ax_project_memory" => "memory:read",
        "ax_artifact" | "ax_intel" | "ax_track" if intel_writes(name, args) => "memory:write",
        "ax_artifact" | "ax_intel" | "ax_track" => "memory:read",
        "ax_memory_manage" => "memory:read",
        "ax_neural_model" if crate::model_tool::writes(args) => "admin:nodes",
        "ax_policy_capture" if args.get("action").and_then(Value::as_str) == Some("save") => {
            "share:write"
        }
        "ax_policy_manage"
            if !matches!(
                args.get("action").and_then(Value::as_str),
                Some("get" | "pending")
            ) =>
        {
            "share:write"
        }
        "ax_specs" if specs_writes(args) => "share:write",
        "ax_seeding" if seeding_writes(args) => "share:write",
        "ax_seeding" => "share:read",
        "ax_specs" => "share:read",
        "ax_rules" | "ax_skill" | "ax_agents" | "ax_guard" | "ax_policy_capture"
        | "ax_policy_manage" => "share:read",
        _ => "context:read",
    };
    client.allows(scope)
}

/// The project's live changes as Server-Sent Events (see `remote::live`): one
/// `change` event per settled burst of writes, naming the topics that changed.
/// The caller authenticates as for `/mcp`; a lagging reader gets a `change` for
/// every topic, so it reads everything once instead of missing something.
async fn events(
    State(state): State<RemoteState>,
    Path(project_id): Path<String>,
    headers: HeaderMap,
) -> Response {
    use axum::response::sse::{Event, KeepAlive, Sse};
    let (_principal, project, _client) = match authorize(&state, &headers, &project_id).await {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let mut rx = match super::live::subscribe(&project.root).await {
        Ok(rx) => rx,
        Err(e) => {
            tracing::warn!(target: "ax_mcp::live", "{e}");
            return error(
                StatusCode::SERVICE_UNAVAILABLE,
                "Live changes are not available",
            );
        }
    };
    let stream = async_stream::stream! {
        yield Ok::<Event, std::convert::Infallible>(Event::default().event("ready").data("{}"));
        let stop = super::live::stopped();
        tokio::pin!(stop);
        loop {
            let received = tokio::select! {
                received = rx.recv() => received,
                () = &mut stop => break,
            };
            let change = match received {
                Ok(change) => change,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => super::live::Change {
                    topics: vec!["usage", "history", "graph", "memory", "policy", "settings", "global"],
                    at: 0,
                },
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            };
            let data = serde_json::to_string(&change).unwrap_or_else(|_| "{}".into());
            yield Ok(Event::default().event("change").data(data));
        }
    };
    Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(std::time::Duration::from_secs(20)))
        .into_response()
}

async fn post(
    state: State<RemoteState>,
    project_id: Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let modern = serde_json::from_slice::<Value>(&body)
        .ok()
        .and_then(|v| {
            v.get("params")
                .and_then(crate::protocol::request_version)
                .map(crate::protocol::is_modern)
        })
        .unwrap_or(false);
    let response = post_request(state, project_id, headers, body).await;
    if modern {
        complete_result(response).await
    } else {
        response
    }
}

/// Gives the result of a stateless-era answer its `resultType`. Some answers
/// (refusals, unknown ids) are built here and never pass `handle_request`.
async fn complete_result(response: Response) -> Response {
    let (mut parts, body) = response.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, usize::MAX).await else {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "Ax request failed");
    };
    let mut value = match serde_json::from_slice::<Value>(&bytes) {
        Ok(value) if value.get("result").is_some_and(Value::is_object) => value,
        _ => return Response::from_parts(parts, axum::body::Body::from(bytes)),
    };
    crate::protocol::mark_complete(&mut value["result"]);
    let Ok(bytes) = serde_json::to_vec(&value) else {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "Ax request failed");
    };
    parts.headers.remove(axum::http::header::CONTENT_LENGTH);
    Response::from_parts(parts, axum::body::Body::from(bytes))
}

async fn post_request(
    State(state): State<RemoteState>,
    Path(project_id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    // Authentication has its own small pool: the shared request slots and the
    // principal's slots are taken only once the caller is known.
    let (principal, project, client) = {
        let Ok(_authenticating) = state.authenticating.clone().try_acquire_owned() else {
            return error(StatusCode::TOO_MANY_REQUESTS, "Server is busy");
        };
        match authorize(&state, &headers, &project_id).await {
            Ok(v) => v,
            Err(e) => return *e,
        }
    };
    let Ok(principal_permit) = state.principal_slots(&principal.id).try_acquire_owned() else {
        return error(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many requests in flight for this connection",
        );
    };
    let permit = match state.concurrency.clone().try_acquire_owned() {
        Ok(p) => p,
        Err(_) => return error(StatusCode::TOO_MANY_REQUESTS, "Server is busy"),
    };
    if let Err(response) = check_transport(&headers) {
        return *response;
    }
    // ax-admin marks its requests: its reads are monitoring, not AX activity.
    let event_source = crate::event_source::EventSource::from_header(
        headers
            .get(crate::event_source::EVENT_SOURCE_HEADER)
            .and_then(|v| v.to_str().ok()),
    );
    let mut request = match parse_request(&body) {
        Ok(request) => request,
        Err(response) => return *response,
    };
    let modern = request
        .params
        .as_ref()
        .and_then(crate::protocol::request_version)
        .map(str::to_owned);
    let engine = if let Some(version) = modern.as_deref() {
        // Stateless era: everything the handshake carried is in this request.
        if let Err(response) = check_modern_headers(&headers, &request, version) {
            return *response;
        }
        if !crate::protocol::is_modern(version) {
            return unsupported_version(request.id, Some(version));
        }
        if request.id.is_none() {
            return error(StatusCode::BAD_REQUEST, "Unsupported notification");
        }
        if !matches!(
            request.method.as_str(),
            "server/discover" | "tools/list" | "tools/call"
        ) {
            return rpc(request.id, Err(("Method not found", -32601)));
        }
        if !state.modern_rate_allows(&principal.id) {
            return error(
                StatusCode::TOO_MANY_REQUESTS,
                "Too many requests for this connection",
            );
        }
        modern_engine(&state, &principal, &project).await
    } else {
        if request.method == "initialize" {
            return initialize(&state, principal, project, request).await;
        }
        let engine = match session_engine(&state, &headers, &request.id, &principal, &project).await
        {
            Ok(engine) => engine,
            Err(response) => return *response,
        };
        if request.id.is_none() {
            return if request.method == "notifications/initialized" {
                no_store(StatusCode::ACCEPTED.into_response())
            } else {
                error(StatusCode::BAD_REQUEST, "Unsupported notification")
            };
        }
        if request.method == "ping" {
            return rpc(request.id, Ok(json!({})));
        }
        if !matches!(request.method.as_str(), "tools/list" | "tools/call") {
            return rpc(request.id, Err(("Method not found", -32601)));
        }
        engine
    };
    let write = principal.can_write(&project);
    let admin = principal.can_admin(&project);
    let mut timeout = TOOL_TIMEOUT;
    let mut mutation = None;
    let mut shared = None;
    let engine = observer_lane(&state, &principal, &project, event_source, &request, engine).await;
    let (mut engine, permit) = match engine.clone().try_lock_owned() {
        Ok(guard) => (guard, permit),
        Err(_) => {
            // Waiting for this connection's own busy session must not hold a
            // server-wide request slot that other connections need.
            drop(permit);
            let guard =
                match tokio::time::timeout(Duration::from_secs(30), engine.lock_owned()).await {
                    Ok(guard) => guard,
                    Err(_) => return error(StatusCode::TOO_MANY_REQUESTS, "Connection is busy"),
                };
            let Ok(permit) = state.concurrency.clone().try_acquire_owned() else {
                return error(StatusCode::TOO_MANY_REQUESTS, "Server is busy");
            };
            (guard, permit)
        }
    };
    // Per request: one MCP session may mix both, and only the header decides.
    engine.engine.set_event_source(event_source);
    let owner: HandleOwner = (principal.id.clone(), project.id.clone());
    let mut settings_call = false;
    // A read ax-admin makes with the admin key (SPEC-11 U7).
    let mut unrecorded = false;
    // Set for an `ax_policy_manage` call by the holder of the global policy
    // capability: it may change an item outside the project scope.
    let mut policy_grant = None;
    if request.method == "tools/call" {
        let params = request.params.get_or_insert_with(|| json!({}));
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        settings_call = name == "ax_settings";
        let args = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        if !client_tool_permitted(client.as_ref(), &name, &args) {
            return error(StatusCode::FORBIDDEN, "Insufficient client scope");
        }
        // The default project is a setting of the machine (`~/.ax/config.json`):
        // a remote caller may read it, only the machine's own CLI or MCP changes it.
        if history_default_project_writes(&name, &args) {
            return error(
                StatusCode::FORBIDDEN,
                "The default project is set on the machine itself: ax history default-project",
            );
        }
        if name == "ax_access" {
            let Some(actor) = access_actor(&principal, client.as_ref(), admin) else {
                return error(StatusCode::FORBIDDEN, "Tool is unavailable remotely");
            };
            if !args.is_object() {
                return rpc(
                    request.id,
                    Err(("Tool arguments must be an object", -32602)),
                );
            }
            if args.get("projectPath").is_some() || args.get("project_path").is_some() {
                return rpc(
                    request.id,
                    Err((
                        "Project and policy session are selected by the authenticated connection",
                        -32602,
                    )),
                );
            }
            return access_call(request.id, &actor, &args).await;
        }
        if name == "ax_global_policy" {
            let Some(actor) = global_policy_actor(&principal, client.as_ref(), admin) else {
                return error(StatusCode::FORBIDDEN, "Tool is unavailable remotely");
            };
            if !args.is_object() {
                return rpc(
                    request.id,
                    Err(("Tool arguments must be an object", -32602)),
                );
            }
            if args.get("projectPath").is_some() || args.get("project_path").is_some() {
                return rpc(
                    request.id,
                    Err((
                        "Project and policy session are selected by the authenticated connection",
                        -32602,
                    )),
                );
            }
            return global_policy_call(request.id, actor, args).await;
        }
        if name == "ax_api_keys" {
            let Some(caller) = api_keys_caller(&principal, client.as_ref(), &project, admin) else {
                return error(StatusCode::FORBIDDEN, "Tool is unavailable remotely");
            };
            if !args.is_object() {
                return rpc(
                    request.id,
                    Err(("Tool arguments must be an object", -32602)),
                );
            }
            if args.get("projectPath").is_some() || args.get("project_path").is_some() {
                return rpc(
                    request.id,
                    Err((
                        "Project and policy session are selected by the authenticated connection",
                        -32602,
                    )),
                );
            }
            return api_keys_call(
                &state,
                request.id,
                &principal,
                client.as_ref(),
                caller,
                args,
            )
            .await;
        }
        if name == "ax_policy_review" {
            if !policy_review_allowed(client.as_ref(), admin) {
                let action = known_action(&args, &["list", "show", "approve", "reject"], "list");
                admin_audit(
                    &principal,
                    client.as_ref(),
                    "policy_review",
                    &project.id,
                    "policy.review_denied",
                    json!({ "action": action, "project": project.id }),
                )
                .await;
                return error(StatusCode::FORBIDDEN, "Tool is unavailable remotely");
            }
            if args.get("projectPath").is_some() || args.get("project_path").is_some() {
                return rpc(
                    request.id,
                    Err((
                        "Project and policy session are selected by the authenticated connection",
                        -32602,
                    )),
                );
            }
            return policy_review_call(request.id, &principal, &project, args).await;
        }
        if name == "ax_login" {
            if !server_stop_allowed(client.as_ref(), admin) {
                let action = known_action(
                    &args,
                    &[
                        "status",
                        "revoke_session",
                        "revoke_member_sessions",
                        "revoke_passkey",
                    ],
                    "status",
                );
                admin_audit(
                    &principal,
                    client.as_ref(),
                    "web_login",
                    &project.id,
                    "web_auth.remote_denied",
                    json!({ "action": action }),
                )
                .await;
                return error(StatusCode::FORBIDDEN, "Tool is unavailable remotely");
            }
            if args.get("projectPath").is_some() || args.get("project_path").is_some() {
                return rpc(
                    request.id,
                    Err((
                        "Project and policy session are selected by the authenticated connection",
                        -32602,
                    )),
                );
            }
            return login_call(request.id, &principal, &project, args).await;
        }
        if name == "ax_policy_share" {
            if !policy_review_allowed(client.as_ref(), admin) {
                let action = known_action(
                    &args,
                    &[
                        "status",
                        "set_config",
                        "sync",
                        "ms_start",
                        "ms_poll",
                        "ms_set_client",
                        "ms_sign_out",
                    ],
                    "status",
                );
                admin_audit(
                    &principal,
                    client.as_ref(),
                    "policy_share",
                    &project.id,
                    "policy_share.denied",
                    json!({ "action": action }),
                )
                .await;
                return error(StatusCode::FORBIDDEN, "Tool is unavailable remotely");
            }
            if args.get("projectPath").is_some() || args.get("project_path").is_some() {
                return rpc(
                    request.id,
                    Err((
                        "Project and policy session are selected by the authenticated connection",
                        -32602,
                    )),
                );
            }
            return policy_share_call(request.id, &principal, &project, args).await;
        }
        if name == "ax_policy_pack" {
            if !policy_review_allowed(client.as_ref(), admin) {
                let action = known_action(
                    &args,
                    &[
                        "status",
                        "export",
                        "import",
                        "package_create",
                        "package_preview",
                        "package_diff",
                        "package_restore",
                    ],
                    "status",
                );
                admin_audit(
                    &principal,
                    client.as_ref(),
                    "policy_pack",
                    &project.id,
                    "policy_pack.denied",
                    json!({ "action": action }),
                )
                .await;
                return error(StatusCode::FORBIDDEN, "Tool is unavailable remotely");
            }
            if args.get("projectPath").is_some() || args.get("project_path").is_some() {
                return rpc(
                    request.id,
                    Err((
                        "Project and policy session are selected by the authenticated connection",
                        -32602,
                    )),
                );
            }
            return policy_pack_call(request.id, &principal, &project, args).await;
        }
        if name == ax_usage::bridge::remote::TOOL {
            let action = args.get("action").and_then(Value::as_str).unwrap_or("pull");
            let writes = ax_usage::bridge::remote::WRITE_ACTIONS.contains(&action);
            // Push needs the write grant; pull a read grant. Never the admin's:
            // what arrives is stored as remote history, never as local.
            if writes && !write {
                return error(StatusCode::FORBIDDEN, "Tool is unavailable remotely");
            }
            if !args.is_object() {
                return rpc(
                    request.id,
                    Err(("Tool arguments must be an object", -32602)),
                );
            }
            return bridge_remote_call(request.id, action.to_string(), args).await;
        }
        if name == "ax_bridge_admin" {
            if !bridge_admin_allowed(client.as_ref(), admin) {
                let action = known_action(&args, ax_usage::bridge::admin::ACTIONS, "overview");
                admin_audit(
                    &principal,
                    client.as_ref(),
                    "bridge",
                    &project.id,
                    "bridge.admin_denied",
                    json!({ "action": action, "project": project.id }),
                )
                .await;
                return error(StatusCode::FORBIDDEN, "Tool is unavailable remotely");
            }
            if !args.is_object() {
                return rpc(
                    request.id,
                    Err(("Tool arguments must be an object", -32602)),
                );
            }
            return bridge_admin_call(request.id, &principal, &project, args).await;
        }
        if name == "ax_server" {
            if !server_stop_allowed(client.as_ref(), admin) {
                let action = known_action(&args, &["status", "stop"], "status");
                admin_audit(
                    &principal,
                    client.as_ref(),
                    "server",
                    &state.config.public_url,
                    "server.denied",
                    json!({ "action": action, "project": project.id }),
                )
                .await;
                return error(StatusCode::FORBIDDEN, "Tool is unavailable remotely");
            }
            if args.get("projectPath").is_some() || args.get("project_path").is_some() {
                return rpc(
                    request.id,
                    Err((
                        "Project and policy session are selected by the authenticated connection",
                        -32602,
                    )),
                );
            }
            return server_call(&state, request.id, &principal, &project, args).await;
        }
        if name == "ax_vault_folders" {
            if !vault_folders_allowed(client.as_ref(), admin) {
                let action = args.get("action").and_then(Value::as_str).unwrap_or("list");
                // Only a known action name is recorded, never the caller's own text.
                let action = ["list", "add", "sync", "set_index", "remove"]
                    .into_iter()
                    .find(|known| *known == action)
                    .unwrap_or("other");
                vault_audit(
                    &principal,
                    client.as_ref(),
                    "vault.denied",
                    &project.id,
                    json!({ "action": action, "project": project.id }),
                )
                .await;
                return error(StatusCode::FORBIDDEN, "Tool is unavailable remotely");
            }
            if args.get("projectPath").is_some() || args.get("project_path").is_some() {
                return rpc(
                    request.id,
                    Err((
                        "Project and policy session are selected by the authenticated connection",
                        -32602,
                    )),
                );
            }
            return vault_folders_call(&state, request.id, &principal, &project, args).await;
        }
        #[cfg(feature = "orchestration")]
        if name == "ax_orchestration" {
            if !orchestration_allowed(client.as_ref(), admin) {
                return error(StatusCode::FORBIDDEN, "Tool is unavailable remotely");
            }
            if args.get("projectPath").is_some() || args.get("project_path").is_some() {
                return rpc(
                    request.id,
                    Err((
                        "Project and policy session are selected by the authenticated connection",
                        -32602,
                    )),
                );
            }
            return orchestration_call(request.id, &project, &principal, args).await;
        }
        if name == "ax_plugins" {
            if !plugins_allowed(client.as_ref(), admin) {
                let action = known_action(&args, &["list", "trust", "untrust"], "list");
                admin_audit(
                    &principal,
                    client.as_ref(),
                    "plugin",
                    &project.id,
                    "plugin.denied",
                    json!({ "action": action, "project": project.id }),
                )
                .await;
                return error(StatusCode::FORBIDDEN, "Tool is unavailable remotely");
            }
            if args.get("projectPath").is_some() || args.get("project_path").is_some() {
                return rpc(
                    request.id,
                    Err((
                        "Project and policy session are selected by the authenticated connection",
                        -32602,
                    )),
                );
            }
            return plugins_call(&state, request.id, &principal, &project, args).await;
        }
        if name == "ax_sign_ins" {
            let Some(store) = sign_ins_store(&state, client.as_ref(), admin) else {
                return error(StatusCode::FORBIDDEN, "Tool is unavailable remotely");
            };
            if args.get("projectPath").is_some() || args.get("project_path").is_some() {
                return rpc(
                    request.id,
                    Err((
                        "Project and policy session are selected by the authenticated connection",
                        -32602,
                    )),
                );
            }
            return sign_ins_call(request.id, &principal, &project, store, args).await;
        }
        if name == "ax_knowledge_export" {
            if !knowledge_export_allowed(client.as_ref(), admin) {
                let action = known_action(
                    &args,
                    &["status", "export", "validate", "publish"],
                    "status",
                );
                knowledge_audit(
                    &principal,
                    client.as_ref(),
                    &project.id,
                    "knowledge.denied",
                    json!({ "action": action }),
                )
                .await;
                return error(StatusCode::FORBIDDEN, "Tool is unavailable remotely");
            }
            if !args.is_object() {
                return rpc(
                    request.id,
                    Err(("Tool arguments must be an object", -32602)),
                );
            }
            if args.get("projectPath").is_some() || args.get("project_path").is_some() {
                return rpc(
                    request.id,
                    Err((
                        "Project and policy session are selected by the authenticated connection",
                        -32602,
                    )),
                );
            }
            return knowledge_export_call(&state, request.id, &principal, &project, args).await;
        }
        if name == "ax_replication" {
            #[cfg(feature = "replication")]
            if let Some(caller) = replication_caller(&state, client.as_ref(), admin) {
                if !args.is_object() {
                    return rpc(
                        request.id,
                        Err(("Tool arguments must be an object", -32602)),
                    );
                }
                if args.get("projectPath").is_some() || args.get("project_path").is_some() {
                    return rpc(
                        request.id,
                        Err((
                            "Project and policy session are selected by the authenticated connection",
                            -32602,
                        )),
                    );
                }
                return replication_call(
                    &state,
                    request.id,
                    &principal,
                    client.as_ref(),
                    &project,
                    caller,
                    args,
                )
                .await;
            }
            return error(StatusCode::FORBIDDEN, "Tool is unavailable remotely");
        }
        // A remote caller sends attachment bytes; it never names a file on this server.
        if name == "ax_artifact" && crate::intel_tool::attachments_name_paths(&args) {
            return rpc(
                request.id,
                Err((
                    "Remotely, attachments are sent as {name, dataBase64}; a path on the server is not read",
                    -32602,
                )),
            );
        }
        if admin_tool_permitted(&name, admin) {
            timeout = state.admin_timeout;
            // Remotely this tool re-imports the project's own policy files, lists
            // the project's removal history and restores a removed item of the
            // project. `audit`, and a restore of the machine's global policy,
            // reach policy that belongs to every project on this host.
            // A rebuild writes a directory on this server; only the machine's
            // own CLI does that.
            if name == "ax_delivery" && args.get("action").and_then(Value::as_str) == Some("replay")
            {
                return error(
                    StatusCode::FORBIDDEN,
                    "Only action=manifest and artifact are available remotely",
                );
            }
            if name == "ax_policy_index"
                && args.get("action").is_some_and(|action| {
                    !matches!(
                        action.as_str(),
                        Some(
                            "index"
                                | "history"
                                | "restore"
                                | "shared"
                                | "export"
                                | "adopt"
                                | "resolve"
                                | "trash"
                                | "trash-restore"
                                | "sources"
                                | "source-sync"
                        )
                    )
                })
            {
                return error(
                    StatusCode::FORBIDDEN,
                    "Only action=index, history, restore, shared, export, adopt, resolve, trash, trash-restore, sources and source-sync are available remotely",
                );
            }
            if admin_call_mutates(&name, &args) {
                let Ok(slot) = state.admin_slots.clone().try_acquire_owned() else {
                    return error(
                        StatusCode::TOO_MANY_REQUESTS,
                        "Too many index operations are running; try again later",
                    );
                };
                mutation = Some((project_lock(&state, &project.id).await, slot));
            }
        } else if !tool_permitted(&name, &args, write) {
            if WRITE_TOOLS.contains(&name.as_str())
                || name == "ax_policy_capture"
                || name == "ax_memory_manage"
                || name == "ax_project_memory"
                || name == "ax_artifact"
                || name == "ax_intel"
                || name == "ax_track"
            {
                let auth = format!("Bearer resource_metadata=\"{}\", scope=\"{} {}\", error=\"insufficient_scope\"",
                    state.config.metadata_url(), CONTEXT_SCOPE, WRITE_SCOPE);
                return rpc(
                    request.id,
                    Ok(json!({
                        "content":[{"type":"text","text":"This tool needs ax:write and an explicit project write grant."}],
                        "isError":true,
                        "_meta":{"mcp/www_authenticate":[auth]}
                    })),
                );
            }
            return error(StatusCode::FORBIDDEN, "Tool is unavailable remotely");
        }
        if name == "ax_policy_capture"
            && args.get("action").and_then(Value::as_str) == Some("save")
            && !remote_capture_allowed(&args)
        {
            return error(
                StatusCode::FORBIDDEN,
                "Remote policy writes must remain project-local",
            );
        }
        // F-021: the import reads this machine's VS Code folders, a host
        // setting like the others an admin changes; a folder of its choosing
        // is never read for a remote caller.
        if name == "ax_intel"
            && args.get("action").and_then(Value::as_str) == Some("import_host")
            && (!admin || args.get("dir").is_some_and(|d| !d.is_null()))
        {
            return error(
                StatusCode::FORBIDDEN,
                "Importing a host's memory needs the admin grant and reads the default folders only",
            );
        }
        // The rebuild test makes checkouts in a folder of the caller's choosing
        // on this machine: it is run there with the CLI, never for a remote caller.
        if name == "ax_intel"
            && matches!(
                args.get("action").and_then(Value::as_str),
                Some("rebuild_prepare" | "rebuild_score")
            )
        {
            return error(
                StatusCode::FORBIDDEN,
                "The rebuild test runs on the machine that has the project: use ax intel rebuild-prepare there",
            );
        }
        if name == "ax_policy_manage" {
            policy_grant = policy_scope_grant(&principal, client.as_ref(), admin);
            if !remote_policy_manage_allowed(&args, policy_grant.is_some()) {
                return error(
                    StatusCode::FORBIDDEN,
                    "Remote policy writes must remain project-local",
                );
            }
        }
        if name == "ax_seeding"
            && args
                .get("scope")
                .and_then(Value::as_str)
                .is_some_and(|s| s != "project")
        {
            return error(
                StatusCode::FORBIDDEN,
                "Remote seeding changes must remain project-local",
            );
        }
        unrecorded = admin
            && admin_read(&name, &args)
            && engine.engine.policy_sessions().client_name() == ADMIN_CLIENT;
        let mut args = match validated_call_args(&request.id, &project, args) {
            Ok(args) => args,
            Err(response) => return *response,
        };
        if name == "ax_expand" {
            let id = args.get("id").and_then(Value::as_str).unwrap_or("");
            if !with_handles(&state, &owner, |h| h.caches.contains(id)) {
                return unknown_handle(
                    request.id,
                    "Unknown cache id for this account and project. Run the query again to get a new one.",
                );
            }
        }
        let supplied = crate::remote::server::chat_argument(&args);
        let chat = if let Some(id) = supplied {
            if !with_handles(&state, &owner, |h| h.chats.contains(&id)) {
                return unknown_handle(
                    request.id,
                    "Unknown chat id for this account and project. Call ax_preflight and omit `session` to start a new chat.",
                );
            }
            id
        } else if name == "ax_preflight" || engine.current_chat.is_none() {
            let id = crate::chat_session::mint_session();
            with_handles(&state, &owner, |h| h.chats.insert(&id));
            id
        } else {
            engine.current_chat.clone().expect("chat checked")
        };
        for key in CHAT_ID_KEYS {
            args.as_object_mut().expect("object checked").remove(key);
        }
        args["session"] = json!(chat);
        engine.current_chat = Some(chat);
        params["arguments"] = args;
        if mutation.is_none() {
            shared = Some(project_lock(&state, &project.id).await);
        }
    }
    let durable_branch = durable_branch(request.params.as_ref());
    // The agent checks inside policy tools judge this credential (review 08-6):
    // the project admin grant is an operator's, any other key a client's.
    #[cfg(feature = "orchestration")]
    let caller = {
        let actor = principal
            .subject
            .clone()
            .unwrap_or_else(|| principal.id.clone());
        if admin {
            ax_orchestrator::gate::Identity::ProjectAdmin { actor }
        } else {
            ax_orchestrator::gate::Identity::Client { actor }
        }
    };
    let method = request.method.clone();
    let params = request.params.take().unwrap_or(Value::Null);
    let (outcome, mut engine) = if let Some((lock, slot)) = mutation {
        // An index run must finish even when this request times out or the
        // client goes away: a run dropped halfway leaves a mix of old and new
        // rows and its file lock held. The task keeps the session and its request slot
        // until it is done.
        let running = state.admin_running.clone().read_owned().await;
        let mut task = tokio::spawn(async move {
            let _held = (permit, principal_permit, slot, running);
            let _exclusive = lock.write_owned().await;
            let outcome = crate::policy_scope_grant::with(
                policy_grant,
                as_caller!(caller, handle_request(&mut engine.engine, &method, params)),
            )
            .await;
            (outcome, engine)
        });
        match tokio::time::timeout(timeout, &mut task).await {
            Ok(Ok((outcome, session))) => (outcome, session),
            Ok(Err(_)) => return error(StatusCode::INTERNAL_SERVER_ERROR, "Ax tool failed"),
            Err(_) => {
                // Nobody waits for the answer any more; keep its trace.
                let root = project.root.clone();
                tokio::spawn(async move {
                    match task.await {
                        Ok((outcome, _session)) => {
                            if !outcome.verbose_lines.is_empty() {
                                crate::verbose::append_verbose_log_file(
                                    &outcome.verbose_lines,
                                    Some(&root),
                                );
                            }
                            if outcome.result.is_err() {
                                ax_usage::log_workspace(Some(&root), "index operation failed after its request timed out via=remote-mcp");
                            }
                        }
                        Err(_) => ax_usage::log_workspace(
                            Some(&root),
                            "index operation stopped unexpectedly via=remote-mcp",
                        ),
                    }
                });
                return no_store(
                    (
                        StatusCode::GATEWAY_TIMEOUT,
                        Json(json!({"error":"The operation is still running on the server","running":true})),
                    )
                        .into_response(),
                );
            }
        }
    } else {
        let _permit = (permit, principal_permit);
        // A running index has the project to itself. Wait a moment for it,
        // then say so instead of holding a request slot for minutes.
        let _shared = match shared {
            Some(lock) => match tokio::time::timeout(PROJECT_WAIT, lock.read_owned()).await {
                Ok(guard) => Some(guard),
                Err(_) => {
                    let mut response = no_store(
                        (
                            StatusCode::SERVICE_UNAVAILABLE,
                            Json(json!({"error":"This project is being re-indexed; try again when it is done","reindexing":true})),
                        )
                            .into_response(),
                    );
                    response
                        .headers_mut()
                        .insert("retry-after", HeaderValue::from_static("5"));
                    return response;
                }
            },
            None => None,
        };
        match tokio::time::timeout(
            timeout,
            crate::server::recording(
                unrecorded,
                crate::policy_scope_grant::with(
                    policy_grant,
                    as_caller!(caller, handle_request(&mut engine.engine, &method, params)),
                ),
            ),
        )
        .await
        {
            Ok(outcome) => (outcome, engine),
            Err(_) => return error(StatusCode::GATEWAY_TIMEOUT, "Ax tool timed out"),
        }
    };
    if !outcome.verbose_lines.is_empty() {
        crate::verbose::append_verbose_log_file(&outcome.verbose_lines, Some(&project.root));
    }
    let mut value = match outcome.result {
        Ok(v) => v,
        // Argument errors describe the caller's input and are safe to return.
        Err(message) if outcome.error_code == crate::transport::INVALID_PARAMS => {
            return rpc(request.id, Err((&message, outcome.error_code)));
        }
        // Anything else may name server paths or internals: keep it in the
        // server log and answer with a generic message.
        Err(message) => {
            tracing::warn!(
                project = %project.id,
                method = %request.method,
                "remote MCP request failed: {message}"
            );
            ax_usage::log_workspace(
                Some(&project.root),
                format!(
                    "request failed method={} via=remote-mcp: {message}",
                    request.method
                ),
            );
            return rpc(request.id, Err(("Ax request failed", outcome.error_code)));
        }
    };
    if settings_call {
        add_remote_status(&mut value, &state, &project.id);
    }
    if request.method == "server/discover" {
        let base = value["instructions"].as_str().unwrap_or("").to_owned();
        value["instructions"] = json!(remote_instructions(&base, &project.id));
    }
    if request.method == "tools/list" {
        rewrite_tool_list(&state, &mut value, &principal, &project, client.as_ref());
    }
    register_handles(&state, &owner, &mut value, durable_branch);
    if request.method == "tools/call" {
        crate::server::strip_for_text_only_client(&mut engine.engine, &mut value);
    }
    rpc(request.id, Ok(value))
}

/// `Err` with `response`, boxed: a `Response` is large.
fn reject<T>(response: Response) -> Result<T, Box<Response>> {
    Err(Box::new(response))
}

/// Refuses a POST whose Content-Type or Accept the transport does not allow.
fn check_transport(headers: &HeaderMap) -> Result<(), Box<Response>> {
    if headers
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .map(str::trim)
        != Some("application/json")
    {
        return reject(error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "Content-Type must be application/json",
        ));
    }
    let accept = headers
        .get("accept")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !accept.contains("application/json") || !accept.contains("text/event-stream") {
        return reject(error(
            StatusCode::NOT_ACCEPTABLE,
            "Accept must include application/json and text/event-stream",
        ));
    }
    Ok(())
}

/// The JSON-RPC request in `body`, or the error reply for a malformed one.
fn parse_request(body: &[u8]) -> Result<JsonRpcRequest, Box<Response>> {
    let request: JsonRpcRequest = match serde_json::from_slice(body) {
        Ok(r) => r,
        Err(_) => return reject(rpc(None, Err(("Invalid JSON-RPC request", -32700)))),
    };
    if request.jsonrpc != "2.0"
        || request
            .id
            .as_ref()
            .is_some_and(|id| !(id.is_string() || id.is_number() || id.is_null()))
    {
        return reject(rpc(None, Err(("Invalid JSON-RPC request", -32600))));
    }
    Ok(request)
}

/// The server instructions a remote client gets, from `initialize` or `server/discover`.
fn remote_instructions(base: &str, project: &str) -> String {
    format!("{base}\nRemote project: {project}. This server permits context tools and explicitly granted memory/policy writes only. Index, sync, ship, LSP and shell-running operations are unavailable remotely. Use the session returned by preflight; a new preflight without it starts a new chat.")
}

/// Refuses a modern request whose transport headers are missing or disagree
/// with its body. The body is the source of truth.
fn check_modern_headers(
    headers: &HeaderMap,
    request: &JsonRpcRequest,
    version: &str,
) -> Result<(), Box<Response>> {
    let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    let missing = |name: &str| {
        reject(rpc_error(
            StatusCode::BAD_REQUEST,
            request.id.clone(),
            -32600,
            &format!("{name} header is required"),
            None,
        ))
    };
    let mismatch = |name: &str| {
        reject(rpc_error(
            StatusCode::BAD_REQUEST,
            request.id.clone(),
            crate::protocol::HEADER_MISMATCH,
            &format!("{name} header does not match the request body"),
            None,
        ))
    };
    match header("mcp-protocol-version") {
        None => return missing("MCP-Protocol-Version"),
        Some(v) if v != version => return mismatch("MCP-Protocol-Version"),
        Some(_) => {}
    }
    match header("mcp-method") {
        None => return missing("Mcp-Method"),
        Some(m) if m != request.method => return mismatch("Mcp-Method"),
        Some(_) => {}
    }
    if request.method == "tools/call" {
        let name = request
            .params
            .as_ref()
            .and_then(|p| p.get("name"))
            .and_then(Value::as_str);
        match header("mcp-name") {
            None => return missing("Mcp-Name"),
            Some(n) if Some(n) != name => return mismatch("Mcp-Name"),
            Some(_) => {}
        }
    }
    Ok(())
}

/// The engine that serves `principal`'s stateless requests on `project`. One
/// per pair, idle ones expire like sessions, and the cache is bounded.
async fn modern_engine(
    state: &RemoteState,
    principal: &Principal,
    project: &Project,
) -> Arc<Mutex<SessionEngine>> {
    let key: HandleOwner = (principal.id.clone(), project.id.clone());
    let mut engines = state.modern.lock().await;
    engines.retain(|_, e| e.last_seen.elapsed() < SESSION_TTL);
    if let Some(entry) = engines.get_mut(&key) {
        entry.last_seen = Instant::now();
        return entry.engine.clone();
    }
    if engines.len() >= MAX_SESSIONS {
        let oldest = engines
            .iter()
            .min_by_key(|(_, e)| e.last_seen)
            .map(|(k, _)| k.clone());
        if let Some(oldest) = oldest {
            engines.remove(&oldest);
        }
    }
    let engine = Arc::new(Mutex::new(SessionEngine {
        engine: McpEngine::for_remote(project.root.clone()),
        current_chat: None,
    }));
    engines.insert(
        key,
        ModernEngine {
            last_seen: Instant::now(),
            engine: engine.clone(),
        },
    );
    engine
}

/// Spare engines an observer's reads may use beside its session's own.
const OBSERVER_LANES: usize = 3;

/// The engine a request runs on. One connection's calls share one engine and
/// run one after another. A page in ax-admin asks for several figures at once,
/// so an observer's read-only call that finds its engine busy runs on a spare
/// one instead (up to [`OBSERVER_LANES`]). Its reads record nothing and keep no
/// chat, so no state is split. Writes and agents' calls stay on their engine.
async fn observer_lane(
    state: &RemoteState,
    principal: &Principal,
    project: &Project,
    source: crate::event_source::EventSource,
    request: &JsonRpcRequest,
    engine: Arc<Mutex<SessionEngine>>,
) -> Arc<Mutex<SessionEngine>> {
    if source != crate::event_source::EventSource::Observer || request.method != "tools/call" {
        return engine;
    }
    let params = request.params.as_ref();
    let name = params
        .and_then(|p| p.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let args = params
        .and_then(|p| p.get("arguments"))
        .cloned()
        .unwrap_or_else(|| json!({}));
    if !crate::event_source::read_only_call(name, &args) {
        return engine;
    }
    let mut lanes = state.observer_lanes.lock().await;
    if lanes.len() >= MAX_SESSIONS {
        lanes.retain(|_, lane| lane.iter().any(|e| Arc::strong_count(e) > 1));
    }
    let lane = lanes
        .entry((principal.id.clone(), project.id.clone()))
        .or_default();
    // The first read of an observer opens all its spare engines at once, in the
    // background: opening one (the project's databases, policy and graph) took
    // 3 to 24 s, and a page asks for several figures at the same moment.
    if lane.is_empty() {
        for _ in 0..OBSERVER_LANES {
            let spare = spare_engine(project, source);
            lane.push(spare.clone());
            tokio::spawn(async move {
                let mut warm = spare.lock().await;
                let _ = warm.engine.ensure_initialized().await;
            });
        }
    }
    if engine.try_lock().is_ok() {
        return engine;
    }
    if let Some(free) = lane.iter().find(|e| e.try_lock().is_ok()) {
        return free.clone();
    }
    if lane.len() < OBSERVER_LANES {
        let spare = spare_engine(project, source);
        lane.push(spare.clone());
        return spare;
    }
    engine
}

/// A spare engine for an observer's reads on `project` (see `observer_lane`).
fn spare_engine(
    project: &Project,
    source: crate::event_source::EventSource,
) -> Arc<Mutex<SessionEngine>> {
    let mut spare = McpEngine::for_remote(project.root.clone());
    spare.set_event_source(source);
    Arc::new(Mutex::new(SessionEngine {
        engine: spare,
        current_chat: None,
    }))
}

/// Answers `initialize`: starts a session for `principal` on `project`.
async fn initialize(
    state: &RemoteState,
    principal: Principal,
    project: Project,
    request: JsonRpcRequest,
) -> Response {
    if request.id.is_none() {
        return error(StatusCode::BAD_REQUEST, "initialize needs an ID");
    }
    let params = request.params.clone().unwrap_or(Value::Null);
    let version =
        crate::protocol::negotiate_legacy(params.get("protocolVersion").and_then(Value::as_str))
            .to_string();
    if !session_room(&mut *state.sessions.lock().await, &principal.id) {
        return error(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many active MCP sessions",
        );
    }
    let mut engine = McpEngine::for_remote(project.root.clone());
    let outcome = handle_request(&mut engine, "initialize", params).await;
    let mut result = match outcome.result {
        Ok(r) => r,
        Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "Cannot initialize MCP"),
    };
    result["protocolVersion"] = json!(version);
    let base = result["instructions"].as_str().unwrap_or("").to_owned();
    result["instructions"] = json!(remote_instructions(&base, &project.id));
    let session_id = uuid::Uuid::new_v4().to_string();
    let mut sessions = state.sessions.lock().await;
    if !session_room(&mut sessions, &principal.id) {
        return error(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many active MCP sessions",
        );
    }
    sessions.insert(
        session_id.clone(),
        Session {
            principal: principal.id,
            project: project.id,
            version: version.to_string(),
            last_seen: Instant::now(),
            engine: Arc::new(Mutex::new(SessionEngine {
                engine,
                current_chat: None,
            })),
        },
    );
    let mut response = rpc(request.id, Ok(result));
    response.headers_mut().insert(
        "mcp-session-id",
        HeaderValue::from_str(&session_id).expect("UUID is a valid header"),
    );
    response
}

/// The engine of the session named by the `Mcp-Session-Id` header, after
/// checking that it belongs to `principal` and `project` and uses the
/// negotiated protocol version.
async fn session_engine(
    state: &RemoteState,
    headers: &HeaderMap,
    id: &Option<Value>,
    principal: &Principal,
    project: &Project,
) -> Result<Arc<Mutex<SessionEngine>>, Box<Response>> {
    let session_id = match headers.get("mcp-session-id").and_then(|v| v.to_str().ok()) {
        Some(id) => id,
        // Neither a session nor a stateless request: answer as a modern
        // server, so a dual-era client knows to use the stateless protocol.
        None => return reject(unsupported_version(id.clone(), None)),
    };
    let engine = {
        let mut sessions = state.sessions.lock().await;
        sessions.retain(|_, s| s.last_seen.elapsed() < SESSION_TTL);
        let session = match sessions.get_mut(session_id) {
            Some(s) => s,
            None => {
                return reject(error(
                    StatusCode::NOT_FOUND,
                    "Unknown or expired MCP session",
                ))
            }
        };
        if session.principal != principal.id || session.project != project.id {
            return reject(error(
                StatusCode::FORBIDDEN,
                "Session belongs to another connection",
            ));
        }
        if headers
            .get("mcp-protocol-version")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("2025-03-26")
            != session.version
        {
            return reject(error(
                StatusCode::BAD_REQUEST,
                "MCP protocol version does not match the initialized session",
            ));
        }
        session.last_seen = Instant::now();
        session.engine.clone()
    };
    Ok(engine)
}

/// The `tools/call` arguments after the checks every remote call passes: an
/// object, no project or policy session of its own, valid and agreeing chat
/// ids, valid context arguments. Local-only arguments are dropped.
fn validated_call_args(
    id: &Option<Value>,
    project: &Project,
    args: Value,
) -> Result<Value, Box<Response>> {
    if !args.is_object() {
        return reject(rpc(
            id.clone(),
            Err(("Tool arguments must be an object", -32602)),
        ));
    }
    if args.get("projectPath").is_some()
        || args.get("project_path").is_some()
        || args.get("__axSession").is_some()
    {
        return reject(rpc(
            id.clone(),
            Err((
                "Project and policy session are selected by the authenticated connection",
                -32602,
            )),
        ));
    }
    // Validate every public identity before normalization. Invalid IDs must not
    // silently turn into a newly minted chat or overwrite the selected project.
    for key in CHAT_ID_KEYS {
        if let Some(value) = args.get(key) {
            if ax_usage::session_from_args(&json!({"session":value})).is_none() {
                return reject(rpc(
                    id.clone(),
                    Err(("Invalid explicit chat identifier", -32602)),
                ));
            }
        }
    }
    if crate::request_context::validate(&project.root, &args).is_err() {
        return reject(rpc(
            id.clone(),
            Err(("Invalid tool context arguments", -32602)),
        ));
    }
    let supplied_ids: HashSet<_> = CHAT_ID_KEYS
        .into_iter()
        .filter_map(|key| args.get(key).and_then(Value::as_str))
        .collect();
    if supplied_ids.len() > 1 {
        return reject(rpc(
            id.clone(),
            Err(("Conflicting chat identifiers", -32602)),
        ));
    }
    let mut args = crate::request_context::public_args(args);
    // Local windows cannot influence a remote conversation's identity.
    args.as_object_mut()
        .expect("object checked")
        .remove("window_id");
    Ok(args)
}

/// The `ax_durable` action whose reply may name a new chat (fork, handoff).
fn durable_branch(params: Option<&Value>) -> Option<String> {
    params.and_then(|params| {
        if params["name"] == "ax_durable" {
            params
                .pointer("/arguments/action")
                .and_then(Value::as_str)
                .filter(|action| matches!(*action, "fork" | "handoff"))
                .map(str::to_owned)
        } else {
            None
        }
    })
}

/// Shapes the `tools/list` reply for this connection: only permitted tools,
/// the admin tools for an admin grant, OAuth scopes and hints per tool, and
/// no arguments the remote server sets itself.
fn rewrite_tool_list(
    state: &RemoteState,
    value: &mut Value,
    principal: &Principal,
    project: &Project,
    client: Option<&ax_global_db::access::ClientPrincipal>,
) {
    let write = principal.can_write(project);
    let admin = principal.can_admin(project);
    if let Some(tools) = value.get_mut("tools").and_then(Value::as_array_mut) {
        tools.retain(|t| {
            tool_permitted(t["name"].as_str().unwrap_or(""), &Value::Null, write)
                && client_tool_permitted(client, t["name"].as_str().unwrap_or(""), &Value::Null)
        });
        // Outside the local default catalog, but context tools remotely.
        // ax_graph feeds the admin's Architecture map (docs/specs/architecture-restore).
        for name in [
            "ax_memory_manage",
            "ax_project_memory",
            "ax_artifact",
            "ax_intel",
            "ax_track",
            "ax_agents",
            "ax_graph",
            "ax_answer",
            // AX Admin's Stats page reads it; a context tool here, on request locally.
            "ax_cache_status",
        ] {
            if tool_permitted(name, &Value::Null, write)
                && client_tool_permitted(client, name, &Value::Null)
                && !tools.iter().any(|t| t["name"] == name)
            {
                tools.extend(crate::tools::ToolHandler::tool_definitions(&[name]));
            }
        }
        if admin {
            // The local catalog hides heavy tools unless AX_MCP_TOOLS lists them.
            // An admin grant is the opt-in here, so take them from the full catalog.
            tools.extend(crate::tools::ToolHandler::tool_definitions(ADMIN_TOOLS));
        }
        if access_actor(principal, client, admin).is_some() {
            tools.push(crate::access_tool::definition());
        }
        if global_policy_actor(principal, client, admin).is_some() {
            tools.push(super::global_policy::definition());
        }
        if api_keys_caller(principal, client, project, admin).is_some() {
            tools.push(super::api_keys::definition());
        }
        #[cfg(feature = "replication")]
        if replication_caller(state, client, admin).is_some() {
            tools.push(super::replication::definition());
        }
        if knowledge_export_allowed(client, admin) {
            tools.push(super::knowledge_export::definition());
        }
        if plugins_allowed(client, admin) {
            tools.push(super::plugins::definition());
        }
        if sign_ins_store(state, client, admin).is_some() {
            tools.push(super::sign_ins::definition());
        }
        #[cfg(feature = "orchestration")]
        if orchestration_allowed(client, admin) {
            tools.push(super::orchestration::definition());
        }
        if vault_folders_allowed(client, admin) {
            tools.push(super::vault_folders::definition());
        }
        if server_stop_allowed(client, admin) {
            tools.push(server_definition());
            tools.push(super::login::definition());
        }
        if bridge_admin_allowed(client, admin) {
            tools.push(bridge_admin_definition());
        }
        if client_tool_permitted(client, ax_usage::bridge::remote::TOOL, &Value::Null) {
            tools.push(bridge_remote_definition());
        }
        if policy_review_allowed(client, admin) {
            tools.push(super::policy_review::definition());
            tools.push(super::policy_pack::definition());
            tools.push(super::policy_share::definition());
        }
        for tool in tools {
            let name = tool["name"].as_str().unwrap_or("").to_owned();
            let admin_tool = ADMIN_TOOLS.contains(&name.as_str())
                || matches!(
                    name.as_str(),
                    "ax_access"
                        | "ax_global_policy"
                        | "ax_api_keys"
                        | "ax_replication"
                        | "ax_knowledge_export"
                        | "ax_plugins"
                        | "ax_sign_ins"
                        | "ax_orchestration"
                        | "ax_vault_folders"
                        | "ax_server"
                        | "ax_policy_review"
                        | "ax_policy_pack"
                        | "ax_policy_share"
                        | "ax_login"
                        | "ax_bridge_admin"
                );
            let requires_write = WRITE_TOOLS.contains(&name.as_str())
                || (write && matches!(name.as_str(), "ax_policy_capture" | "ax_memory_manage"));
            let policy_capture = name == "ax_policy_capture";
            let memory_manage = name == "ax_memory_manage";
            let scopes = if admin_tool {
                vec![CONTEXT_SCOPE, WRITE_SCOPE, ADMIN_SCOPE]
            } else if requires_write {
                vec![CONTEXT_SCOPE, WRITE_SCOPE]
            } else {
                vec![CONTEXT_SCOPE]
            };
            tool["securitySchemes"] = json!([{"type":"oauth2", "scopes":scopes}]);
            tool["_meta"]["securitySchemes"] = tool["securitySchemes"].clone();
            let read_only = !requires_write
                && !ADMIN_MUTATING_TOOLS.contains(&name.as_str())
                && !matches!(
                    name.as_str(),
                    "ax_session"
                        | "ax_durable"
                        | "ax_stash"
                        | "ax_policy_capture"
                        | "ax_settings"
                        | "ax_access"
                        | "ax_global_policy"
                        | "ax_api_keys"
                        | "ax_replication"
                        | "ax_knowledge_export"
                        | "ax_vault_folders"
                        | "ax_plugins"
                        | "ax_sign_ins"
                        | "ax_orchestration"
                        | "ax_server"
                        | "ax_policy_review"
                        | "ax_policy_pack"
                        | "ax_policy_share"
                        | "ax_login"
                        | "ax_bridge_admin"
                        | "ax_bridge_remote"
                );
            // ax_remember action=purge deletes a memory permanently.
            let destructive = name == "ax_remember";
            tool["annotations"] = json!({"readOnlyHint":read_only,"destructiveHint":destructive,"openWorldHint":false});
            if let Some(props) = tool
                .pointer_mut("/inputSchema/properties")
                .and_then(Value::as_object_mut)
            {
                props.remove("projectPath");
                props.remove("project_path");
                props.remove("window_id");
                if name == "ax_policy_index" {
                    // Discovery shows the actions that are allowed remotely.
                    if let Some(action) = props.get_mut("action") {
                        action["enum"] = json!([
                            "index",
                            "history",
                            "restore",
                            "shared",
                            "export",
                            "adopt",
                            "resolve",
                            "trash",
                            "trash-restore",
                            "sources",
                            "source-sync"
                        ]);
                        action["description"] = json!("index re-imports the project's policy files. history lists what was removed from and restored to this project. restore writes one removed bundled rule or skill of this project back; pass id. shared lists the agents, skills and rules colleagues share through the repository, the shared global locations of this server's user and the server items passed in external, with source, author and conflicts. export gives this project's rules, skills and agents as file text, for colleagues who pull them. adopt copies one shared item into this project's team policy and never replaces a different file without overwrite. resolve settles one conflict: keep lists the project files that get the merged body, trash moves project files to the policy trash, ignore hides it until a text changes. trash lists the policy trash; trash-restore puts one batch back. sources lists the shared global locations; source-sync pulls them.");
                    }
                }
                if !write && (policy_capture || memory_manage) {
                    // Discovery reflects the same action-level write ACL as invocation.
                    if let Some(actions) = props
                        .get_mut("action")
                        .and_then(|a| a.get_mut("enum"))
                        .and_then(Value::as_array_mut)
                    {
                        actions.retain(|action| {
                            action != "save"
                                && !action.as_str().is_some_and(|a| {
                                    memory_manage
                                        && crate::tools::MEMORY_MANAGE_WRITE_ACTIONS.contains(&a)
                                })
                        });
                    }
                    if memory_manage {
                        for key in ["title", "body", "tags"] {
                            props.remove(key);
                        }
                    }
                }
                props.insert("session".into(), json!({"type":"string","description":"Server-issued chat ID returned by preflight; omit on a new chat"}));
            }
        }
    }
}

/// Records the chat and cache ids a reply issued as owned by `owner`.
fn register_handles(
    state: &RemoteState,
    owner: &HandleOwner,
    value: &mut Value,
    durable_branch: Option<String>,
) {
    if value.get("isError").and_then(Value::as_bool) != Some(true) {
        if let Some(action) = durable_branch {
            let prefix = format!("<ax_durable_{action} parent=");
            let child = value
                .pointer("/content/0/text")
                .and_then(Value::as_str)
                .filter(|text| text.starts_with(&prefix))
                .and_then(|text| text.lines().next())
                .and_then(|header| header.split(" child=").nth(1))
                .map(|rest| rest.split([' ', '>']).next().unwrap_or(""))
                .filter(|id| ax_usage::session_from_args(&json!({"session":id})).is_some())
                .map(str::to_owned);
            if let Some(child) = child {
                // The durable handler mints this ID; caller-supplied transcript text
                // can never register a foreign conversation.
                value["structuredContent"]["session"] = json!(child);
            }
        }
    }
    if let Some(chat) = value
        .pointer("/structuredContent/session")
        .and_then(Value::as_str)
    {
        // Only server-produced fork/handoff IDs become owned by this principal.
        with_handles(state, owner, |h| h.chats.insert(chat));
    }
    if value.get("isError").and_then(Value::as_bool) != Some(true) {
        for pointer in [
            "/structuredContent/contextCacheId",
            "/structuredContent/contextCacheHit",
            "/structuredContent/id",
        ] {
            if let Some(id) = value.pointer(pointer).and_then(Value::as_str) {
                if id.starts_with("cc_") {
                    with_handles(state, owner, |h| h.caches.insert(id));
                }
            }
        }
    }
}

/// Run `f` on the ids that `owner` was issued.
fn with_handles<T>(
    state: &RemoteState,
    owner: &HandleOwner,
    f: impl FnOnce(&mut OwnedHandles) -> T,
) -> T {
    let mut handles = state.handles.lock().unwrap_or_else(|e| e.into_inner());
    f(handles.entry(owner.clone()).or_default())
}

/// A tool error for a chat or cache id this principal was not issued (or
/// that the server no longer knows after a restart). It is a normal tool
/// result, so clients do not mistake it for a failed sign-in.
fn unknown_handle(id: Option<Value>, message: &str) -> Response {
    rpc(
        id,
        Ok(json!({"content":[{"type":"text","text":message}],"isError":true})),
    )
}

fn chat_argument(args: &Value) -> Option<String> {
    ax_usage::session_from_args(args)
}

async fn delete(
    State(state): State<RemoteState>,
    Path(project_id): Path<String>,
    headers: HeaderMap,
) -> Response {
    // The stateless era has no session to end: DELETE is not part of it.
    if headers
        .get("mcp-protocol-version")
        .and_then(|v| v.to_str().ok())
        .is_some_and(crate::protocol::is_modern)
    {
        return error(StatusCode::METHOD_NOT_ALLOWED, "Method not allowed");
    }
    let (principal, project, _client) = match authorize(&state, &headers, &project_id).await {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let id = headers
        .get("mcp-session-id")
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    let mut sessions = state.sessions.lock().await;
    let Some(session) = sessions.get(id) else {
        return error(StatusCode::NOT_FOUND, "Unknown MCP session");
    };
    if session.principal != principal.id || session.project != project.id {
        return error(
            StatusCode::FORBIDDEN,
            "Session belongs to another connection",
        );
    }
    sessions.remove(id);
    no_store(StatusCode::NO_CONTENT.into_response())
}

pub async fn bind(port: u16) -> Result<tokio::net::TcpListener, String> {
    bind_on(std::net::Ipv4Addr::LOCALHOST.into(), port).await
}

/// Bind the listener on an explicit address. Loopback is the default; a container behind a
/// platform's HTTPS ingress (Container Apps, Render, Koyeb, Cloud Run) passes `0.0.0.0`.
pub async fn bind_on(host: std::net::IpAddr, port: u16) -> Result<tokio::net::TcpListener, String> {
    tokio::net::TcpListener::bind((host, port))
        .await
        .map_err(|e| format!("Cannot bind remote MCP listener: {e}"))
}

pub async fn serve(config: RemoteConfig, port: u16, socket: Option<PathBuf>) -> Result<(), String> {
    serve_on(config, std::net::Ipv4Addr::LOCALHOST.into(), port, socket).await
}

/// Reads `AX_REMOTE_HOST_CONTROL`: unset is `None`; a set value must be 32 to
/// 4096 printable ASCII characters without whitespace.
fn host_control_from_env() -> Result<Option<String>, String> {
    let Ok(control) = std::env::var("AX_REMOTE_HOST_CONTROL") else {
        return Ok(None);
    };
    if control.len() < 32
        || control.len() > 4096
        || !control.is_ascii()
        || control
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
    {
        return Err("Invalid host control credential".into());
    }
    Ok(Some(control))
}

pub async fn serve_on(
    config: RemoteConfig,
    host: std::net::IpAddr,
    port: u16,
    socket: Option<PathBuf>,
) -> Result<(), String> {
    ax_neural::semantic::answer_model::warm();
    serve_with_launch(config, host, port, socket, None).await
}

/// Like [`serve_on`]; `config_path` is the file the configuration was loaded
/// from, recorded so ax-admin on this computer can start the server again.
pub async fn serve_from_file(
    config: RemoteConfig,
    config_path: &std::path::Path,
    host: std::net::IpAddr,
    port: u16,
    socket: Option<PathBuf>,
) -> Result<(), String> {
    let launch = super::runtime_file::Launch {
        config: config_path.to_owned(),
        bind: host,
        socket: socket.clone(),
    };
    serve_with_launch(config, host, port, socket, Some(launch)).await
}

async fn serve_with_launch(
    mut config: RemoteConfig,
    host: std::net::IpAddr,
    port: u16,
    socket: Option<PathBuf>,
    launch: Option<super::runtime_file::Launch>,
) -> Result<(), String> {
    config.validate()?;
    // Check the host control credential before anything is registered, bound or
    // spawned, so a bad value leaves no lease, socket or watcher behind.
    let control = host_control_from_env()?;
    if !host.is_loopback() {
        // Plain HTTP on a non-loopback address is only safe behind TLS termination.
        tracing::warn!(
            "remote MCP listens on {host}:{port}; expose it only through an HTTPS proxy or ingress for {}",
            config.public_url
        );
    }
    // Register only validated public metadata, even if later network startup fails.
    let snapshot = super::publications::register(&config, None, None).await?;
    let catalogue =
        ax_global_db::open_and_init(&ax_global_db::global_db_path().map_err(|e| e.to_string())?)
            .await
            .map_err(|e| e.to_string())?;
    let config = Arc::new(config);
    let verifier = TokenVerifier::discover(config.clone()).await?;
    // Started from a file: API key changes can be saved to it.
    let verifier = match &launch {
        Some(launch) => verifier.with_api_key_file(launch.config.clone()),
        None => verifier,
    };
    let listener = bind_on(host, port).await?;
    // Every preflight counts tokens: build the encoder now, not in the first one.
    ax_usage::warm_tokenizer();
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    let bridge = start_socket_bridge(socket.as_deref(), addr).await?;
    let instance =
        match ax_global_db::remote_mcp_publications::start_lease(&catalogue, &snapshot).await {
            Ok(instance) => instance,
            Err(error) => {
                if let Some(task) = bridge {
                    task.abort();
                }
                if let Some(path) = &socket {
                    let _ = tokio::fs::remove_file(path).await;
                }
                return Err(error.to_string());
            }
        };
    let heartbeat_pool = catalogue.clone();
    let heartbeat_publisher = snapshot.id.clone();
    let heartbeat_instance = instance.clone();
    let heartbeat = tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(15));
        loop {
            interval.tick().await;
            if let Err(error) = ax_global_db::remote_mcp_publications::heartbeat(
                &heartbeat_pool,
                &heartbeat_publisher,
                &heartbeat_instance,
            )
            .await
            {
                tracing::warn!("remote MCP runtime heartbeat failed: {error}");
            }
        }
    });
    // Plan usage from Claude and GitHub Copilot, for the Usage page; the
    // Claude desktop app never runs `ax statusline`.
    let plan_fetch = ax_usage::vendor_quota::spawn_background();
    // Remote IDE/browser clients need a current graph without waiting for a
    // first tool call. Only explicitly registered projects are watched.
    let sync_tasks: Vec<_> = config
        .projects
        .iter()
        .map(|project| ax_core::Ax::spawn_background_watch_as(project.root.clone(), "mcp"))
        .collect();
    // Agent orchestration: one supervisor per project. It follows the module
    // setting itself and does nothing while the module is off.
    #[cfg(feature = "orchestration")]
    let orchestration = {
        let roots: Vec<_> = config.projects.iter().map(|p| p.root.clone()).collect();
        crate::orchestration_host::Services::start(&roots, "remote-mcp").await
    };
    #[cfg(feature = "orchestration")]
    let orchestration_stopper = orchestration.stopper();
    // Remote engines start no connect-time catch-up, so an empty memory vault
    // is seeded here, once per registered project.
    for project in &config.projects {
        tokio::spawn(crate::engine::seed_project_memories(project.root.clone()));
    }
    println!(
        "{}",
        json!({"port":addr.port(),"local_url":format!("http://{addr}"),"public_url":config.public_url,"socket":socket,"projects":config.projects.iter().map(|p| json!({"id":p.id,"url":format!("{}/projects/{}/mcp",config.public_url,p.id)})).collect::<Vec<_>>() })
    );
    // Lets ax-admin on this computer find the server; removed again on stop.
    let announcement = super::runtime_file::RuntimeFile::announce(&snapshot, addr, launch.as_ref());
    let (shutdown, mut receiver) = tokio::sync::watch::channel(false);
    let state = RemoteState::new(config, verifier).with_client_db(catalogue.clone());
    #[cfg(feature = "orchestration")]
    let state = state.with_orchestration(orchestration.health_handles());
    let mut state = state;
    // A full build of ax can run the replication service: offer the tool, and
    // bring back the services saved for these projects, as `ax web` does.
    #[cfg(feature = "replication")]
    if ax_replication_setup::setup::executable().is_ok() {
        let roots: Vec<_> = state
            .config
            .projects
            .iter()
            .map(|p| p.root.clone())
            .collect();
        state = state.with_replication(super::replication::Host::new());
        tokio::spawn(async move {
            for root in roots {
                if let Err(error) = ax_replication_setup::setup::auto_start(&root).await {
                    tracing::warn!("replication automatic startup failed: {error}");
                }
            }
        });
    }
    let admin_running = state.admin_running.clone();
    // The local control address needs its credential; `ax_server` needs the
    // admin grant. Both stop the server through this one channel.
    state.shutdown = Some(shutdown);
    if let Some(control) = control {
        state.control = Some(control);
    }
    let result = axum::serve(listener, router(state))
        .with_graceful_shutdown(async move {
            // Container platforms stop with SIGTERM; shutting down cleanly releases the
            // publication lease so a restarted container can start at once.
            tokio::select! {_=tokio::signal::ctrl_c()=>{},_=terminate()=>{},_=receiver.changed()=>{}}
            // Open live streams would hold the graceful shutdown up forever.
            super::live::stop_all();
            // The orchestration service stops taking work at once, while open
            // connections are still being closed.
            #[cfg(feature = "orchestration")]
            orchestration_stopper.signal();
            // A `vendors` or `workers` action may be running version commands in
            // their own process groups, which the signal did not reach. They are
            // killed, and no new one starts, so the request ends instead of waiting
            // out each command's time limit.
            #[cfg(feature = "orchestration")]
            ax_orchestrator::vendor::stop_version_checks();
        })
        .await
        .map_err(|e| e.to_string());
    // Running agent runs get their grace period; the service leases are released.
    #[cfg(feature = "orchestration")]
    orchestration.stop().await;
    // An index run that outlived its request finishes before the process ends.
    if admin_running.try_write().is_err() {
        eprintln!("ax: waiting for a running index operation to finish before stopping (up to {} seconds)", ADMIN_TOOL_TIMEOUT.as_secs());
    }
    if tokio::time::timeout(ADMIN_TOOL_TIMEOUT, admin_running.write())
        .await
        .is_err()
    {
        tracing::warn!("remote MCP stopped while an index operation was still running");
    }
    heartbeat.abort();
    plan_fetch.abort();
    drop(announcement);
    if let Err(error) =
        ax_global_db::remote_mcp_publications::stop_lease(&catalogue, &snapshot.id, &instance).await
    {
        tracing::warn!("remote MCP runtime stop registration failed: {error}");
    }
    if let Some(task) = bridge {
        task.abort();
    }
    for task in sync_tasks {
        task.abort();
    }
    if let Some(path) = socket {
        let _ = tokio::fs::remove_file(path).await;
    }
    result
}

#[cfg(unix)]
async fn terminate() {
    match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        Ok(mut signal) => {
            signal.recv().await;
        }
        Err(_) => std::future::pending::<()>().await,
    }
}

#[cfg(not(unix))]
async fn terminate() {
    std::future::pending::<()>().await
}

#[cfg(unix)]
async fn start_socket_bridge(
    path: Option<&std::path::Path>,
    addr: std::net::SocketAddr,
) -> Result<Option<tokio::task::JoinHandle<()>>, String> {
    use std::os::unix::fs::PermissionsExt;
    let Some(path) = path else { return Ok(None) };
    // Never remove somebody else's socket or an existing live listener.
    if path.exists() {
        return Err(
            "Socket path already exists; stop its owner or remove a stale socket explicitly".into(),
        );
    }
    let listener = tokio::net::UnixListener::bind(path).map_err(|e| e.to_string())?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        .map_err(|e| e.to_string())?;
    Ok(Some(tokio::spawn(async move {
        let limit = Arc::new(Semaphore::new(32));
        while let Ok((stream, _)) = listener.accept().await {
            // At the connection limit, wait for a free slot instead of
            // dropping a connection that was already accepted.
            let Ok(permit) = limit.clone().acquire_owned().await else {
                break;
            };
            tokio::spawn(async move {
                let _permit = permit;
                if let Ok(tcp) = tokio::net::TcpStream::connect(addr).await {
                    bridge_streams(stream, tcp, SOCKET_IDLE_TIMEOUT).await;
                }
            });
        }
    })))
}

/// How long a socket bridge connection may stay silent before it is closed.
/// Longer than the admin tool timeout, so a slow admin call that sends
/// nothing until it answers still gets its answer through the bridge.
const SOCKET_IDLE_TIMEOUT: Duration = Duration::from_secs(ADMIN_TOOL_TIMEOUT.as_secs() + 60);

/// Copy bytes both ways between `client` and `upstream` until either side
/// closes or no byte has moved in either direction for `idle`.
#[cfg_attr(not(unix), allow(dead_code))]
async fn bridge_streams<A, B>(client: A, mut upstream: B, idle: Duration)
where
    A: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    B: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let activity = Arc::new(std::sync::Mutex::new(tokio::time::Instant::now()));
    let mut client = ActivityStream {
        inner: client,
        last: activity.clone(),
    };
    let watchdog = async {
        loop {
            let deadline = *activity.lock().unwrap_or_else(|e| e.into_inner()) + idle;
            if tokio::time::Instant::now() >= deadline {
                return;
            }
            tokio::time::sleep_until(deadline).await;
        }
    };
    tokio::select! {
        _ = tokio::io::copy_bidirectional(&mut client, &mut upstream) => {}
        _ = watchdog => {}
    }
}

/// Stream wrapper that records the time of the last byte read or written.
#[cfg_attr(not(unix), allow(dead_code))]
struct ActivityStream<S> {
    inner: S,
    last: Arc<std::sync::Mutex<tokio::time::Instant>>,
}

impl<S> ActivityStream<S> {
    fn touch(&self) {
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = tokio::time::Instant::now();
    }
}

impl<S: tokio::io::AsyncRead + Unpin> tokio::io::AsyncRead for ActivityStream<S> {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        let poll = std::pin::Pin::new(&mut self.inner).poll_read(cx, buf);
        if matches!(poll, std::task::Poll::Ready(Ok(()))) && buf.filled().len() > before {
            self.touch();
        }
        poll
    }
}

impl<S: tokio::io::AsyncWrite + Unpin> tokio::io::AsyncWrite for ActivityStream<S> {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        data: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        let poll = std::pin::Pin::new(&mut self.inner).poll_write(cx, data);
        if matches!(poll, std::task::Poll::Ready(Ok(n)) if n > 0) {
            self.touch();
        }
        poll
    }

    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

#[cfg(not(unix))]
async fn start_socket_bridge(
    path: Option<&std::path::Path>,
    _addr: std::net::SocketAddr,
) -> Result<Option<tokio::task::JoinHandle<()>>, String> {
    if path.is_some() {
        Err("Unix socket upstream is available on macOS/Linux; use TCP on Windows".into())
    } else {
        Ok(None)
    }
}

#[cfg(all(test, unix))]
mod socket_tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn remote_socket_refuses_existing_paths_without_removing_them() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("upstream.sock");
        std::fs::write(&path, "existing owner's file").unwrap();
        assert!(
            start_socket_bridge(Some(&path), "127.0.0.1:1".parse().unwrap())
                .await
                .is_err()
        );
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "existing owner's file"
        );
    }

    #[tokio::test]
    async fn remote_socket_forwards_to_actual_dynamic_port() {
        // Managed local runtimes can forbid AF_UNIX. CI enables this explicitly
        // on macOS/Linux, where a failure must fail the job.
        if std::env::var("AX_TEST_UNIX_SOCKETS").as_deref() != Ok("1") {
            eprintln!("Unix socket forwarding check requires AX_TEST_UNIX_SOCKETS=1");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("upstream.sock");
        let listener = bind(0).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let upstream = tokio::spawn(async move {
            axum::serve(
                listener,
                Router::new().route("/health", get(|| async { "ready" })),
            )
            .await
            .unwrap();
        });
        let bridge = start_socket_bridge(Some(&path), addr)
            .await
            .unwrap()
            .unwrap();
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let mut socket = tokio::net::UnixStream::connect(&path).await.unwrap();
        socket
            .write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut response = String::new();
        tokio::time::timeout(Duration::from_secs(5), socket.read_to_string(&mut response))
            .await
            .unwrap()
            .unwrap();
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
        assert!(response.ends_with("ready"), "{response}");
        bridge.abort();
        upstream.abort();
    }
}

#[cfg(test)]
mod bridge_tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A slow admin call answers after a long quiet stretch; the bridge must
    /// still deliver the answer as long as the stretch is under the idle limit.
    #[tokio::test(start_paused = true)]
    async fn bridge_keeps_a_quiet_connection_open_until_the_idle_limit() {
        assert!(SOCKET_IDLE_TIMEOUT > ADMIN_TOOL_TIMEOUT);
        let (client, mut client_peer) = tokio::io::duplex(1024);
        let (upstream, mut upstream_peer) = tokio::io::duplex(1024);
        let bridge = tokio::spawn(bridge_streams(client, upstream, SOCKET_IDLE_TIMEOUT));

        client_peer.write_all(b"request").await.unwrap();
        let mut buf = [0u8; 7];
        upstream_peer.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"request");

        // The server works for the full admin timeout before it answers.
        tokio::time::sleep(ADMIN_TOOL_TIMEOUT).await;
        upstream_peer.write_all(b"answer").await.unwrap();
        let mut buf = [0u8; 6];
        client_peer.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"answer");

        // Traffic resets the idle clock: a connection that keeps talking
        // lives well past any single idle window.
        for _ in 0..4 {
            tokio::time::sleep(SOCKET_IDLE_TIMEOUT / 2).await;
            client_peer.write_all(b"x").await.unwrap();
            let mut one = [0u8; 1];
            upstream_peer.read_exact(&mut one).await.unwrap();
        }
        assert!(!bridge.is_finished());
        bridge.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn bridge_closes_a_connection_that_stays_idle() {
        let (client, _client_peer) = tokio::io::duplex(1024);
        let (upstream, _upstream_peer) = tokio::io::duplex(1024);
        let idle = Duration::from_secs(10);
        tokio::time::timeout(idle * 2, bridge_streams(client, upstream, idle))
            .await
            .expect("an idle bridge connection closes after the idle limit");
    }
}

#[cfg(test)]
mod bind_tests {
    use super::*;

    #[tokio::test]
    async fn default_bind_stays_on_loopback() {
        let listener = bind(0).await.unwrap();
        assert!(listener.local_addr().unwrap().ip().is_loopback());
    }

    #[tokio::test]
    async fn explicit_bind_uses_the_given_address() {
        let any: std::net::IpAddr = "0.0.0.0".parse().unwrap();
        let listener = bind_on(any, 0).await.unwrap();
        let addr = listener.local_addr().unwrap();
        assert_eq!(addr.ip(), any);
        assert_ne!(addr.port(), 0);
    }
}

#[cfg(test)]
mod client_scope_tests {
    use super::*;
    #[test]
    fn seeding_reads_need_share_read_and_changes_need_share_write() {
        let reader = ax_global_db::access::ClientPrincipal {
            member_id: "m1".into(),
            client_id: "c1".into(),
            role: ax_global_db::access::MemberRole::Readonly,
            scopes: vec!["share:read".into()],
        };
        for args in [
            json!({}),
            json!({"action": "list"}),
            json!({"action": "plan", "profile": "full"}),
            json!({"action": "export"}),
            json!({"action": "import", "dryRun": true}),
        ] {
            assert!(
                client_tool_permitted(Some(&reader), "ax_seeding", &args),
                "{args}"
            );
            assert!(!admin_call_mutates("ax_seeding", &args), "{args}");
        }
        for args in [json!({"action": "apply"}), json!({"action": "import"})] {
            assert!(
                !client_tool_permitted(Some(&reader), "ax_seeding", &args),
                "{args}"
            );
            assert!(admin_call_mutates("ax_seeding", &args), "{args}");
        }
        assert!(ADMIN_TOOLS.contains(&"ax_seeding"));
    }

    #[test]
    fn client_scopes_apply_to_each_tool_and_policy_action() {
        let client = ax_global_db::access::ClientPrincipal {
            member_id: "m1".into(),
            client_id: "c1".into(),
            role: ax_global_db::access::MemberRole::Readonly,
            scopes: vec!["context:read".into(), "preflight:read".into()],
        };
        assert!(client_tool_permitted(
            Some(&client),
            "ax_preflight",
            &Value::Null
        ));
        assert!(client_tool_permitted(
            Some(&client),
            "ax_explore",
            &Value::Null
        ));
        assert!(!client_tool_permitted(
            Some(&client),
            "ax_recall",
            &Value::Null
        ));
        assert!(!client_tool_permitted(
            Some(&client),
            "ax_remember",
            &Value::Null
        ));
        assert!(!client_tool_permitted(
            Some(&client),
            "ax_policy_capture",
            &json!({"action":"save"})
        ));
        assert!(client_tool_permitted(None, "ax_recall", &Value::Null));
    }

    #[test]
    fn a_remote_caller_reads_the_default_project_but_never_sets_it() {
        assert!(!history_default_project_writes(
            "ax_history",
            &json!({"action": "default_project"})
        ));
        for args in [
            json!({"action": "default_project", "path": "/srv/notes"}),
            json!({"action": "default_project", "clear": true}),
        ] {
            assert!(
                history_default_project_writes("ax_history", &args),
                "{args}"
            );
        }
    }

    #[test]
    fn specs_reads_are_admin_reads_and_saves_or_approvals_are_changes() {
        assert!(admin_tool_permitted("ax_specs", true));
        assert!(!admin_tool_permitted("ax_specs", false));
        assert!(!tool_permitted("ax_specs", &json!({"action":"list"}), true));
        for read in [
            json!({}),
            json!({"action":"list"}),
            json!({"action":"get"}),
            json!({"action":"plan"}),
        ] {
            assert!(!admin_call_mutates("ax_specs", &read), "{read}");
        }
        for write in [
            json!({"action":"save"}),
            json!({"action":"approve"}),
            json!({"action":"import"}),
        ] {
            assert!(admin_call_mutates("ax_specs", &write), "{write}");
        }
        let reader = ax_global_db::access::ClientPrincipal {
            member_id: "m1".into(),
            client_id: "c1".into(),
            role: ax_global_db::access::MemberRole::Readonly,
            scopes: vec!["share:read".into()],
        };
        assert!(client_tool_permitted(
            Some(&reader),
            "ax_specs",
            &json!({"action":"get"})
        ));
        assert!(!client_tool_permitted(
            Some(&reader),
            "ax_specs",
            &json!({"action":"approve"})
        ));
    }

    #[test]
    fn budget_checks_are_admin_reads_and_set_is_a_change() {
        assert!(admin_tool_permitted("ax_budget", true));
        assert!(!admin_tool_permitted("ax_budget", false));
        assert!(!tool_permitted("ax_budget", &json!({"action":"set"}), true));
        for read in [json!({}), json!({"action":"check"})] {
            assert!(!admin_call_mutates("ax_budget", &read), "{read}");
        }
        assert!(admin_call_mutates(
            "ax_budget",
            &json!({"action":"set","monthly":50})
        ));
    }

    #[test]
    fn a_budget_reset_and_its_undo_are_changes_only_an_admin_may_make() {
        for write in [
            json!({"action":"reset"}),
            json!({"action":"reset","undo":true}),
        ] {
            assert!(admin_call_mutates("ax_budget", &write), "{write}");
            assert!(!tool_permitted("ax_budget", &write, true), "{write}");
            assert!(!tool_permitted("ax_budget", &write, false), "{write}");
        }
    }
}

#[cfg(test)]
mod answer_args_tests {
    use super::*;

    fn project() -> Project {
        Project {
            id: "alpha".into(),
            root: std::env::temp_dir(),
            subjects: vec!["owner".into()],
            write_subjects: Vec::new(),
            admin_subjects: Vec::new(),
        }
    }

    /// What AX Admin's History chat sends: the period's chats (Claude session uuids,
    /// claude.ai and Codex ids in their `session` fields) and the earlier turns of the chat.
    #[test]
    fn an_answer_with_real_history_and_earlier_turns_passes_the_chat_id_check() {
        let args = json!({
            "action": "start",
            "question": "wat deed je gisteren",
            "history": {"chats": [
                {"agent": "claude", "project": "/Users/gary/io", "session": "cc84e74d-f633-4ce1-9b1a-1f2e3d4c5b6a", "turns": [{"request": "fix it", "atMs": 1}]},
                {"agent": "claude", "project": "/Users/gary/io", "session": "cmsg_01HXYZabc"},
                {"agent": "codex", "project": "/Users/gary/io", "session": "rollout-2026-12-11T10-00-00-0193"}
            ], "commits": [{"hash": "abc1234", "subject": "Fix (#42)"}], "remote": "git@github.com:acme/app.git"},
            "earlierTurns": [{"role": "user", "text": "wat deed je gisteren"}, {"role": "assistant", "text": "- Ledger [1]"}]
        });
        let kept = validated_call_args(&Some(json!(1)), &project(), args)
            .unwrap_or_else(|_| panic!("rejected"));
        assert_eq!(kept["earlierTurns"].as_array().map(Vec::len), Some(2));
        assert_eq!(kept["history"]["chats"][1]["session"], "cmsg_01HXYZabc");
        // `conversation` is a chat id over remote MCP: an array there is still refused.
        let old = json!({"action": "start", "question": "q", "conversation": [{"role": "user", "text": "q"}]});
        assert!(validated_call_args(&Some(json!(1)), &project(), old).is_err());
    }
}

#[cfg(test)]
mod host_policy_gate_tests {
    use super::*;

    /// T-011: a remote capture of a skill or agent is refused like a rule
    /// outside the project; a project rule still passes.
    #[test]
    fn remote_capture_keeps_rules_in_the_project_and_refuses_skills_and_agents() {
        let rule =
            json!({"action":"save","rule":{"frontmatter":{"id":"a","level":"INFO"},"body":"b"}});
        assert!(remote_capture_allowed(&rule));
        let wide_rule =
            json!({"action":"save","rule":{"frontmatter":{"id":"a","scope":"company"},"body":"b"}});
        assert!(!remote_capture_allowed(&wide_rule));
        let agent = json!({"action":"save","kind":"agent","agent":{"frontmatter":{"name":"x","scope":"private_user"},"body":"b"}});
        assert!(!remote_capture_allowed(&agent));
        let skill =
            json!({"action":"save","kind":"skill","skill":{"frontmatter":{"name":"x"},"body":"b"}});
        assert!(!remote_capture_allowed(&skill));
    }

    /// T-015: a personal agent named by a top-level scope needs the grant.
    #[test]
    fn a_personal_agent_change_needs_the_global_policy_grant() {
        let args = json!({"action":"delete","kind":"agent","scope":"private_user","id":"x"});
        assert!(!remote_policy_manage_allowed(&args, false));
        assert!(remote_policy_manage_allowed(&args, true));
        let project = json!({"action":"delete","kind":"agent","scope":"project","id":"x"});
        assert!(remote_policy_manage_allowed(&project, false));
    }
}

use super::{
    auth::{bearer_token, Principal, TokenVerifier, ADMIN_SCOPE, CONTEXT_SCOPE, WRITE_SCOPE},
    config::{Project, RemoteConfig},
};
use crate::{engine::McpEngine, server::handle_request, transport::JsonRpcRequest};
use ax_remote_client::capability::{self, RemoteTier};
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
// The remote tiers come from the capability registry
// (`ax_remote_client::capability::RemoteTier`): `Context` and `Write` are
// checked by `tool_permitted`, `Admin`/`AdminMutating` by
// `admin_tool_permitted` and `admin_call_mutates`. The tests in
// `registry_tier_tests` pin them to the literal lists they replaced.

/// Argument names a caller may use to name its chat. Remote calls validate all
/// of them, accept at most one, and replace them with `session`.
const CHAT_ID_KEYS: [&str; 5] = [
    "session",
    "sessionId",
    "conversation",
    "conversationId",
    "chatId",
];
/// Management tools (registry tiers `Admin` and `AdminMutating`), in registry
/// order. Listed and callable only with `ax:admin` and an explicit admin grant
/// on the project (see `Principal::can_admin`). `ax_intelligence` is present
/// only in a build with the `intelligence` feature; it is admin for every
/// action and a write action also runs alone on the project.
///
/// `AdminMutating` tools change the project: they run alone on the project
/// and take an index slot. `ax_policy_manage` reads with `action=get` and is
/// then not one; `ax_specs` and `ax_budget` only change something with a
/// write action (`admin_call_mutates`).
fn admin_tools() -> Vec<&'static str> {
    capability::ids_in_remote_tier(RemoteTier::is_admin).collect()
}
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
    /// The REST `Idempotency-Key`s bound to their request (P12-R07 F06).
    idempotency: Arc<super::tools_rest::IdempotencyKeys>,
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
            idempotency: Arc::default(),
            #[cfg(feature = "orchestration")]
            orchestration: Arc::default(),
        }
    }

    /// The REST `Idempotency-Key`s this host bound to their request.
    pub(super) fn idempotency_keys(&self) -> &super::tools_rest::IdempotencyKeys {
        &self.idempotency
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

    /// Whether the caller an offline event was uploaded by
    /// ([`Principal::offline_principal`]) still holds its access, from the
    /// store of record: the global database for `axc_` clients, the
    /// server's keys and sign-ins for the rest
    /// ([`TokenVerifier::principal_status`]). A database that cannot be
    /// opened or read makes it unverifiable.
    pub async fn principal_status(&self, principal: &str) -> ax_memory::offline::PrincipalStatus {
        if let Some(id) = principal.strip_prefix("client:") {
            return match self.client_db().await {
                Ok(pool) => super::auth::client_status(pool, id).await,
                Err(_) => ax_memory::offline::PrincipalStatus::Unavailable,
            };
        }
        self.verifier.principal_status(principal).await
    }

    /// The check of uploading principals this server registers for every
    /// offline import in its process
    /// ([`ax_memory::offline::set_principal_check`], P04-C01-F02).
    pub fn principal_check(&self) -> ax_memory::offline::PrincipalCheck {
        let state = self.clone();
        Arc::new(
            move |principal: String| -> std::pin::Pin<
                Box<dyn std::future::Future<Output = ax_memory::offline::PrincipalStatus> + Send>,
            > {
                let state = state.clone();
                Box::pin(async move { state.principal_status(&principal).await })
            },
        )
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
        // REST over the same pipeline (P12 decision 4), in every build.
        .route(
            capability::GENERIC_TOOL_ROUTE,
            get(super::tools_rest::tool_route).post(super::tools_rest::tool_route),
        )
        .route(
            capability::CAPABILITIES_ROUTE,
            get(super::tools_rest::capabilities_route),
        )
        .route(
            capability::OPENAPI_ROUTE,
            get(super::tools_rest::openapi_route),
        )
        .merge(intelligence_routes())
        .route("/projects/{project}/events", get(events))
        .layer(DefaultBodyLimit::max(128 * 1024))
        .with_state(state);
    match provider {
        Some(provider) => app.merge(provider),
        None => app,
    }
}

/// The REST routes of AX Intelligence; none in a build without the feature.
fn intelligence_routes() -> Router<RemoteState> {
    #[cfg(feature = "intelligence")]
    {
        Router::new()
            .route(
                "/v1/projects/{project}/intelligence/{action}",
                get(intelligence_rest).post(intelligence_rest),
            )
            .route(
                "/v1/openapi/intelligence.json",
                get(|| async {
                    no_store(Json(super::intelligence_rest::openapi()).into_response())
                }),
            )
    }
    #[cfg(not(feature = "intelligence"))]
    {
        Router::new()
    }
}

#[cfg(feature = "intelligence")]
async fn intelligence_rest(
    State(state): State<RemoteState>,
    Path((project_id, action)): Path<(String, String)>,
    method: axum::http::Method,
    uri: axum::http::Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    use super::intelligence_rest as rest;
    let fail = |status: StatusCode, code: &str, message: &str| {
        no_store((status, Json(rest::error_body(code, message))).into_response())
    };
    let (principal, project, _client) = {
        let Ok(_authenticating) = state.authenticating.clone().try_acquire_owned() else {
            return fail(
                StatusCode::TOO_MANY_REQUESTS,
                "rate_limited",
                "Server is busy",
            );
        };
        match authorize(&state, &headers, &project_id).await {
            Ok(v) => v,
            Err(e) => return *e,
        }
    };
    // The project's transports setting decides whether REST may reach it at
    // all (OD-31, P12-R07 F13), as on the generic route.
    if !rest_permitted(&project.root) {
        return fail(
            StatusCode::FORBIDDEN,
            "prohibited",
            super::tools_rest::REST_FORBIDDEN,
        );
    }
    if !principal.can_admin(&project) {
        return fail(
            StatusCode::FORBIDDEN,
            "permission_denied",
            "AX Intelligence needs ax:admin and an admin grant on this project",
        );
    }
    if !rest::is_known(&action) {
        return fail(
            StatusCode::NOT_FOUND,
            "not_found",
            "Not an action of AX Intelligence",
        );
    }
    let write = rest::is_write(&action);
    // HEAD is GET without a body: it reads, never writes (P12-R07 F02).
    let reads = matches!(method, axum::http::Method::GET | axum::http::Method::HEAD);
    if reads && write {
        return fail(
            StatusCode::METHOD_NOT_ALLOWED,
            "method_not_allowed",
            "This action changes something; use POST",
        );
    }
    let args = if method == axum::http::Method::POST && !body.is_empty() {
        if headers
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .map(str::trim)
            != Some("application/json")
        {
            return fail(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "unsupported_media_type",
                "Content-Type must be application/json",
            );
        }
        match serde_json::from_slice::<Value>(&body) {
            Ok(value @ Value::Object(_)) => value,
            _ => {
                return fail(
                    StatusCode::BAD_REQUEST,
                    "config_invalid",
                    "The body must be a JSON object of arguments",
                )
            }
        }
    } else if reads {
        super::intelligence_rest::query_args(uri.query())
    } else {
        json!({})
    };
    let Ok(_principal_permit) = state.principal_slots(&principal.id).try_acquire_owned() else {
        return fail(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "Too many requests in flight for this connection",
        );
    };
    let Ok(_permit) = state.concurrency.clone().try_acquire_owned() else {
        return fail(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "Server is busy",
        );
    };
    // A write runs alone on the project, as an index-changing MCP call does.
    let mut _slot = None;
    let lock = project_lock(&state, &project.id).await;
    let _write_guard;
    let _read_guard;
    if write {
        let Ok(slot) = state.admin_slots.clone().try_acquire_owned() else {
            return fail(
                StatusCode::TOO_MANY_REQUESTS,
                "rate_limited",
                "Too many changing operations are running; try again later",
            );
        };
        _slot = Some(slot);
        _write_guard = Some(lock.clone().write_owned().await);
        _read_guard = None;
    } else {
        _read_guard = Some(lock.clone().read_owned().await);
        _write_guard = None;
    }
    let db_path = project.root.join(".ax").join("ax.db");
    let db = if db_path.is_file() {
        ax_db::Database::open(&db_path).await.ok()
    } else {
        None
    };
    let run = ax_intelligence::dispatch::handle_for_root(
        &project.root,
        &action,
        &args,
        db.as_ref().map(ax_db::Database::pool),
    );
    let outcome = match tokio::time::timeout(state.admin_timeout, run).await {
        Ok(outcome) => outcome,
        Err(_) => {
            return fail(
                StatusCode::GATEWAY_TIMEOUT,
                "timeout",
                "The action did not finish in time",
            )
        }
    };
    match outcome {
        Ok(value) => {
            if write {
                admin_audit(
                    &principal,
                    _client.as_ref(),
                    "intelligence_action",
                    &action,
                    "intelligence_change",
                    json!({ "project": project.id }),
                )
                .await;
            }
            no_store(Json(value).into_response())
        }
        Err(body) => {
            let parsed: Value =
                serde_json::from_str(&body).unwrap_or_else(|_| rest::error_body("storage", &body));
            let code = parsed
                .pointer("/error/code")
                .and_then(Value::as_str)
                .unwrap_or("storage")
                .to_string();
            no_store((rest::status_of(&code), Json(parsed)).into_response())
        }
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
            key_fingerprint: None,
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

/// Whether this `ax_artifact` or `ax_intel` call changes something.
fn intel_writes(name: &str, args: &Value) -> bool {
    let action = args.get("action").and_then(Value::as_str);
    match name {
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

/// Whether this call is an action the capability registry keeps for the
/// admin grant remotely although its tool is in a lower tier (OD-40:
/// `ax_answer` `backend` and `test`).
fn remote_admin_action(name: &str, args: &Value) -> bool {
    capability::remote_admin_action(name, args.get("action").and_then(Value::as_str))
}

/// Whether the admin path runs this call: an admin-tier tool
/// ([`admin_tool_permitted`]), or a [`remote_admin_action`] of a lower-tier
/// tool, for a caller with the admin grant.
fn admin_call_permitted(name: &str, args: &Value, admin: bool) -> bool {
    admin_tool_permitted(name, admin) || (admin && remote_admin_action(name, args))
}

pub fn tool_permitted(name: &str, args: &Value, write: bool) -> bool {
    // OD-40: an action the registry keeps for the admin grant is never open
    // to a lower grant; a caller with it reaches the action through
    // `admin_call_permitted`.
    if remote_admin_action(name, args) {
        return false;
    }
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
    if name == "ax_artifact" || name == "ax_intel" {
        return write || !intel_writes(name, args);
    }
    // Learned memory (P06, P07, P08): status, show, conflicts, dataset_list,
    // dataset_show, dataset_validate, hardware, train_status and feasibility
    // read with any project grant; every other call (dataset_build, train,
    // train_cancel, evaluate and a missing action included) is admin only
    // and reaches the tool through `admin_tool_permitted`.
    if name == "ax_learned_memory" {
        return !crate::tools::learned_memory_admin(args);
    }
    capability::is_remote_context(name) || (write && capability::is_remote_write(name))
}

/// The learned-memory tool (P06–P08).
const LEARNED_MEMORY: &str = "ax_learned_memory";

/// Whether `tools/list` offers `ax_learned_memory` to a caller without the
/// admin grant: learned memory is `enabled` for the project on this host and
/// the caller may call a read action ([`learned_memory_readable`]).
fn learned_memory_listed(
    enabled: bool,
    write: bool,
    client: Option<&ax_global_db::access::ClientPrincipal>,
) -> bool {
    enabled && learned_memory_readable(write, client)
}

/// Whether a caller with these grants may call some read action of
/// `ax_learned_memory`: the gates a call meets (`tool_permitted`,
/// `client_tool_permitted`), tried with each read action.
fn learned_memory_readable(
    write: bool,
    client: Option<&ax_global_db::access::ClientPrincipal>,
) -> bool {
    crate::tools::LEARNED_MEMORY_READ_ACTIONS
        .iter()
        .any(|action| {
            let args = json!({ "action": action });
            tool_permitted(LEARNED_MEMORY, &args, write)
                && client_tool_permitted(client, LEARNED_MEMORY, &args)
        })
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

/// Adds the caller's own grants to an `ax_capabilities` answer over remote
/// (P12 decision 5), as `add_remote_status` adds the host to `ax_settings`:
/// what kind of credential called, its project grants and its scopes. Never
/// a key, a token, a subject or another caller's grant.
fn add_caller(
    value: &mut Value,
    principal: &Principal,
    project: &Project,
    client: Option<&ax_global_db::access::ClientPrincipal>,
) {
    let Some(content) = value
        .pointer_mut("/structuredContent")
        .and_then(Value::as_object_mut)
    else {
        return;
    };
    content.insert("caller".into(), caller_block(principal, project, client));
}

/// The `caller` block of [`add_caller`].
fn caller_block(
    principal: &Principal,
    project: &Project,
    client: Option<&ax_global_db::access::ClientPrincipal>,
) -> Value {
    let credential = match principal.id.split_once(':').map(|(kind, _)| kind) {
        Some("key") => "api_key",
        Some("client") => "client_token",
        Some("oauth") => "oauth",
        _ => "token",
    };
    let mut scopes: Vec<&str> = principal.scopes.iter().map(String::as_str).collect();
    scopes.sort_unstable();
    let client_scopes = client.map(|client| {
        let mut scopes = client.scopes.clone();
        scopes.sort_unstable();
        scopes
    });
    json!({
        "transport": "remote",
        "credential": credential,
        "project": project.id,
        "grants": {
            "read": principal.permits(project),
            "write": principal.can_write(project),
            "admin": principal.can_admin(project),
        },
        "scopes": scopes,
        "clientScopes": client_scopes,
    })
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
/// stands without its row, and a row that cannot be written is reported in
/// the server log (P13-C01, SV-F02), so a gap in the admin log is seen.
async fn admin_audit(
    principal: &Principal,
    client: Option<&ax_global_db::access::ClientPrincipal>,
    subject_type: &str,
    subject: &str,
    event: &str,
    mut details: Value,
) {
    details["actor"] = json!(principal.id);
    details["via"] = json!("remote-mcp");
    let written = async {
        let path = ax_global_db::global_db_path()?;
        let pool = ax_global_db::open_and_init(&path).await?;
        ax_global_db::access::audit(
            &pool,
            client.map(|c| c.member_id.as_str()),
            client.map(|c| c.client_id.as_str()),
            event,
            subject_type,
            subject,
            &details,
        )
        .await
    }
    .await;
    audit_failure_reported(written, subject, event);
}

/// Reports an audit row that could not be written in the server log, and
/// says whether it did. The admin call it belongs to still succeeds.
fn audit_failure_reported(written: anyhow::Result<()>, subject: &str, event: &str) -> bool {
    let Err(error) = written else {
        return false;
    };
    tracing::warn!(
        subject = %subject,
        event = %event,
        "remote MCP could not write an audit row: {error:#}"
    );
    true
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

pub(super) fn server_definition() -> Value {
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
        "ax_artifact" | "ax_intel" => !intel_writes(name, args),
        "ax_neural_model" => !crate::model_tool::writes(args),
        // OD-40: `backend` and `test` change or run something on the host.
        "ax_answer" => !remote_admin_action(name, args),
        _ => READ_TOOLS.contains(&name),
    }
}

pub fn admin_tool_permitted(name: &str, admin: bool) -> bool {
    admin && capability::is_remote_admin(name)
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
    !((!wide
        && fm
            .get("scope")
            .and_then(Value::as_str)
            .is_some_and(|scope| scope != "project"))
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

/// Whether this admin call changes the project (registry tier `AdminMutating`).
fn admin_call_mutates(name: &str, args: &Value) -> bool {
    if name == "ax_policy_index"
        && matches!(
            args.get("action").and_then(Value::as_str),
            Some("history" | "shared" | "export" | "sources" | "trash")
        )
    {
        return false;
    }
    if name == "ax_policy_manage" && args.get("action").and_then(Value::as_str) == Some("get") {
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
    if name == "ax_intelligence" && !crate::tools::intelligence_writes(args) {
        return false;
    }
    if name == "ax_learned_memory" {
        return learned_memory_mutates(args);
    }
    capability::is_remote_admin_mutating(name)
}

/// Whether an `ax_learned_memory` call runs consolidation (consolidate, and
/// resolve with its refresh) or writes a dataset (dataset_build that is not
/// a dry run): it then runs alone on the project. A dataset dry run writes
/// nothing (its reflections store is opened read-only or is a temporary
/// one) and holds only the project's own build lock, so it does not.
/// Training (P08): `train` (it creates and starts a job; the job itself runs
/// on in the background under the runner's own run lock), `train_cancel`
/// (it changes a job) and `evaluate` (it writes the evaluation report and
/// the feasibility record) run alone on the project as well.
fn learned_memory_mutates(args: &Value) -> bool {
    match args.get("action").and_then(Value::as_str) {
        Some("consolidate" | "resolve" | "train" | "train_cancel" | "evaluate") => true,
        // P14 decision 4: a sweep consolidates, revokes and vacuums.
        Some("dataset_build" | "sweep") => {
            args.get("dryRun").and_then(Value::as_bool) != Some(true)
        }
        _ => false,
    }
}

/// Whether an `ax_seeding` call changes files: apply, and a repair (P13
/// plan decision 2: it rewrites outdated managed instruction blocks, never
/// an edited one), an import or a remove_internal that is not a dry run.
fn seeding_writes(args: &Value) -> bool {
    match args.get("action").and_then(Value::as_str) {
        Some("apply") => true,
        Some("import") | Some("remove_internal") | Some("repair") => {
            args.get("dryRun").and_then(Value::as_bool) != Some(true)
        }
        _ => false,
    }
}

/// Whether this call is an admin write the admin action log records (P13
/// plan decision 5, OD-35 answer 4): `ax_settings set`, an `ax_seeding`
/// write, one of the six `ax_learned_memory` admin actions that is not a
/// dry run (an unknown action is counted, so its refusal is recorded), or
/// an action the registry keeps for the admin grant remotely (OD-40:
/// `ax_answer` `backend` and `test`). Other admin-tier tools keep their own
/// audit rows or none.
fn audited_admin_write(name: &str, args: &Value) -> bool {
    if remote_admin_action(name, args) {
        return true;
    }
    match name {
        "ax_settings" => args.get("action").and_then(Value::as_str) == Some("set"),
        "ax_seeding" => seeding_writes(args),
        // An admin action that writes: `affected` reads (P14 decision 4), so
        // neither it nor its refusal is an admin write.
        LEARNED_MEMORY => {
            crate::tools::learned_memory_admin(args)
                && crate::tools::learned_memory_writes(args)
                && args.get("dryRun").and_then(Value::as_bool) != Some(true)
        }
        _ => false,
    }
}

/// The `denied` row of a refused admin write ([`audited_admin_write`]):
/// the action name and the project only. Best effort, as [`admin_audit`].
async fn audit_denied_admin_write(
    principal: &Principal,
    client: Option<&ax_global_db::access::ClientPrincipal>,
    project: &Project,
    name: &str,
    args: &Value,
) {
    if !audited_admin_write(name, args) {
        return;
    }
    if let Some(entry) = crate::admin_tool::denied_entry(name, args, &project.id) {
        admin_audit(
            principal,
            client,
            entry.subject_type,
            &project.id,
            &entry.event,
            entry.details,
        )
        .await;
    }
}

/// Who may use `ax_admin` (P13 plan decision 5): a credential with the
/// project admin grant. A client token never holds it.
fn admin_view_allowed(client: Option<&ax_global_db::access::ClientPrincipal>, admin: bool) -> bool {
    client.is_none() && admin
}

/// Runs `ax_admin` (read-only). Answered here, not by the project engine:
/// the log is read from the machine's global database, filtered to this
/// project, and the governance view reads only the project's own file.
async fn admin_view_call(id: Option<Value>, project: &Project, args: Value) -> Response {
    let answer = match crate::admin_tool::admin_tool(&project.root, &project.id, &args).await {
        Ok(value) => direct_answer(Ok(value)),
        // `<code>: <message>`: the ADR-002 code goes with the error, so REST
        // answers with its status (an invalid argument is a 400).
        Err(message) => {
            let code = message
                .split_once(": ")
                .and_then(|(code, _)| capability::ErrorCode::parse(code))
                .unwrap_or(capability::ErrorCode::Internal);
            json!({
                "content": [{"type": "text", "text": message}],
                "structuredContent": {"error": message, "errorData": {"code": code.as_str()}},
                "isError": true
            })
        }
    };
    rpc(id, Ok(answer))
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
        "ax_preflight" => "preflight:read",
        // Choosing or probing this machine's answer CLI is the model grant
        // as a pre-check; the decision is the project admin grant (OD-40,
        // `admin_call_permitted`), which a client token never holds.
        "ax_answer" if crate::answer_backends::writes(args) => "admin:nodes",
        "ax_recall" | "ax_history" | "ax_answer" => "memory:read",
        "ax_remember" => "memory:write",
        "ax_offline" => "memory:write",
        "ax_memory_manage" if memory_manage_writes(args) => "memory:write",
        "ax_project_memory" if project_memory_writes(args) => "memory:write",
        "ax_project_memory" => "memory:read",
        "ax_artifact" | "ax_intel" if intel_writes(name, args) => "memory:write",
        "ax_artifact" | "ax_intel" => "memory:read",
        "ax_memory_manage" => "memory:read",
        // The admin grant decides consolidate, resolve, dataset_build, train,
        // train_cancel, evaluate, affected and sweep afterwards; a client
        // token never holds it. The scope follows the registry's write
        // (`memory:read` for `affected`, P14-R01); an unknown action needs
        // `memory:write` (fail closed).
        "ax_learned_memory" if crate::tools::learned_memory_writes(args) => "memory:write",
        "ax_learned_memory" => "memory:read",
        "ax_neural_model" if crate::model_tool::writes(args) => "admin:nodes",
        "ax_policy_capture" if args.get("action").and_then(Value::as_str) == Some("save") => {
            "share:write"
        }
        "ax_policy_manage" if args.get("action").and_then(Value::as_str) != Some("get") => {
            "share:write"
        }
        "ax_specs" if specs_writes(args) => "share:write",
        "ax_seeding" if seeding_writes(args) => "share:write",
        "ax_seeding" => "share:read",
        "ax_specs" => "share:read",
        "ax_rules" | "ax_skill" | "ax_agents" | "ax_guard" | "ax_policy_capture"
        | "ax_policy_manage" => "share:read",
        // Admin-only (registry `ClientScope::AdminGrant`, P02-I-F003): a client
        // token never holds the admin grant, so `admin_tool_permitted` refuses
        // it after this pre-check. The pre-check scope is the one the
        // fall-through gave before, so a client sees the same answer.
        "ax_intelligence" => capability::ADMIN_GRANT_CLIENT_PRECHECK,
        // The same for `ax_admin` (P13): decided by `admin_view_allowed`.
        "ax_admin" => capability::ADMIN_GRANT_CLIENT_PRECHECK,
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
    let mut rx = match super::live::subscribe(&project.root) {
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

/// Serves one JSON-RPC request of the remote MCP route. The REST adapter
/// (`tools_rest`) calls it with a stateless `tools/call` and the caller's
/// own headers, so a REST call meets exactly these checks (threat T7).
pub(super) async fn post_request(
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
    // The host enforces the project's transports setting (OD-31, P12-R07
    // F13): a REST call to a project that forbids REST is refused before it
    // runs, so behaviour agrees with discovery, which reports REST
    // `prohibited` there.
    let rest_call = is_rest_call(&request);
    if rest_call && !rest_permitted(&project.root) {
        return error(StatusCode::FORBIDDEN, super::tools_rest::REST_FORBIDDEN);
    }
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
    // The caller's authority for events it uploads with `ax_offline import`:
    // the import applies only what these grants could write online (T12,
    // OD-14). Every request runs inside it, so no tool call of a remote
    // caller is ever imported as the project's own spool.
    let submitter = {
        let allows = client
            .as_ref()
            .map(|client| move |scope: &str| client.allows(scope));
        crate::offline_tool::remote_submitter(
            write,
            admin,
            allows.as_ref().map(|f| f as &dyn Fn(&str) -> bool),
        )
    };
    // Recorded with every event it uploads, so an import after this
    // caller's revocation denies the event (P04-C01-F02).
    let uploader = principal.offline_principal();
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
    let mut capabilities_call = false;
    // A read ax-admin makes with the admin key (SPEC-11 U7).
    let mut unrecorded = false;
    // An admin write the admin action log records once it succeeded (P13
    // plan decision 5): the tool and its arguments, for the row's keys,
    // action and ids only.
    let mut audited: Option<(String, Value)> = None;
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
        capabilities_call = name == super::tools_rest::DISCOVERY_TOOL;
        let args = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        // An operation that is not built (deferred or unsupported) answers
        // `unsupported` before any grant check, for every caller and over
        // MCP and REST alike (P12-R07 F04, SV-F04): no grant makes it exist.
        if let Some(reply) = crate::server::refused_operation_reply(&name, &args) {
            return rpc(request.id, Ok(reply));
        }
        if !client_tool_permitted(client.as_ref(), &name, &args) {
            audit_denied_admin_write(&principal, client.as_ref(), &project, &name, &args).await;
            return error(StatusCode::FORBIDDEN, "Insufficient client scope");
        }
        if name == crate::admin_tool::TOOL {
            if !admin_view_allowed(client.as_ref(), admin) {
                if let Some(entry) = crate::admin_tool::denied_entry(&name, &args, &project.id) {
                    admin_audit(
                        &principal,
                        client.as_ref(),
                        entry.subject_type,
                        &project.id,
                        &entry.event,
                        entry.details,
                    )
                    .await;
                }
                return error(StatusCode::FORBIDDEN, "Tool is unavailable remotely");
            }
            if !(args.is_object() || args.is_null()) {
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
            return admin_view_call(request.id, &project, args).await;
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
        if admin_call_permitted(&name, &args, admin) {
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
            // OD-36: the machine-wide learned memory switches change every
            // project on this host, so only `ax settings set` on the server
            // changes them; the admin grant of one project sets the project
            // restrictions only. The same 403 over MCP and REST, and a
            // `denied` row in the admin log.
            let machine_wide = if name == "ax_settings" {
                crate::settings_tool::remote_machine_wide_refusal(&args)
            } else {
                None
            };
            if let Some(refusal) = machine_wide {
                audit_denied_admin_write(&principal, client.as_ref(), &project, &name, &args).await;
                return error(StatusCode::FORBIDDEN, &refusal);
            }
            if audited_admin_write(&name, &args) {
                audited = Some((name.clone(), args.clone()));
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
            audit_denied_admin_write(&principal, client.as_ref(), &project, &name, &args).await;
            if capability::is_remote_write(&name)
                || name == "ax_policy_capture"
                || name == "ax_memory_manage"
                || name == "ax_project_memory"
                || name == "ax_artifact"
                || name == "ax_intel"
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
            && !remote_rule_frontmatter_allowed(&args["rule"]["frontmatter"])
        {
            return error(
                StatusCode::FORBIDDEN,
                "Remote policy writes must remain project-local",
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
            audit_denied_admin_write(&principal, client.as_ref(), &project, &name, &args).await;
            return error(
                StatusCode::FORBIDDEN,
                "Remote seeding changes must remain project-local",
            );
        }
        // The request's own client name, not the one a shared engine kept
        // from its last request (P14-R10-F09, carried M02): a REST call
        // after an ax-admin read is recorded.
        unrecorded = admin
            && admin_read(&name, &args)
            && request_client_name(engine.engine.policy_sessions().client_name(), params)
                == ADMIN_CLIENT;
        let mut args = match validated_call_args(&request.id, &project, &name, args) {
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
        } else if rest_call || name == "ax_preflight" || engine.current_chat.is_none() {
            // A REST call is stateless (P12-C03, F11): without a chat of its
            // own it gets a new one, never the chat the engine keeps for the
            // MCP traffic it shares, so it neither reads nor fills that
            // chat's policy and conversation caches.
            let id = crate::chat_session::mint_session();
            with_handles(&state, &owner, |h| h.chats.insert(&id));
            id
        } else {
            engine.current_chat.clone().expect("chat checked")
        };
        for key in chat_id_keys(&name) {
            args.as_object_mut().expect("object checked").remove(key);
        }
        args["session"] = json!(chat);
        // Only MCP traffic moves the chat a later call without one continues.
        if !rest_call {
            engine.current_chat = Some(chat);
        }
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
    // A REST call names its client on every request; it must not become the
    // client of the engine its MCP traffic shares (P12-R06 F3).
    let pinned = pinned_client(&mut engine.engine, &params);
    let (outcome, mut engine) = if let Some((lock, slot)) = mutation {
        // An index run must finish even when this request times out or the
        // client goes away: a run dropped halfway leaves a mix of old and new
        // rows and its file lock held. The task keeps the session and its request slot
        // until it is done.
        let running = state.admin_running.clone().read_owned().await;
        let task_pinned = pinned.clone();
        let mut task = tokio::spawn(async move {
            let _held = (permit, principal_permit, slot, running);
            let _exclusive = lock.write_owned().await;
            let outcome = crate::offline_tool::with_remote_caller(
                submitter,
                uploader,
                crate::policy_scope_grant::with(
                    policy_grant,
                    as_caller!(caller, handle_request(&mut engine.engine, &method, params)),
                ),
            )
            .await;
            restore_client(&mut engine.engine, task_pinned);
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
        let call = crate::offline_tool::with_remote_caller(
            submitter,
            uploader,
            crate::server::recording(
                unrecorded,
                crate::policy_scope_grant::with(
                    policy_grant,
                    as_caller!(caller, handle_request(&mut engine.engine, &method, params)),
                ),
            ),
        );
        let finished = tokio::time::timeout(timeout, call).await;
        restore_client(&mut engine.engine, pinned.clone());
        match finished {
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
    // The admin action log (P13 plan decision 5): one row after a
    // successful admin write; a tool error writes none. Kept apart from the
    // call log (`ax_logs`) and from the orchestration audit.
    if let Some((name, args)) = audited.as_ref() {
        if value.get("isError").and_then(Value::as_bool) != Some(true) {
            if let Some(entry) = crate::admin_tool::write_entry(
                name,
                args,
                value.get("structuredContent"),
                &project.id,
            ) {
                admin_audit(
                    &principal,
                    client.as_ref(),
                    entry.subject_type,
                    &project.id,
                    &entry.event,
                    entry.details,
                )
                .await;
            }
        }
    }
    if settings_call {
        add_remote_status(&mut value, &state, &project.id);
    }
    if capabilities_call {
        add_caller(&mut value, &principal, &project, client.as_ref());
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
        match pinned {
            // The engine's client was restored; the reply is for the REST client.
            Some(_) => crate::server::strip_for_named_client(
                super::tools_rest::REST_CLIENT_NAME,
                &mut value,
            ),
            None => crate::server::strip_for_text_only_client(&mut engine.engine, &mut value),
        }
    }
    rpc(request.id, Ok(value))
}

/// The engine's client name before a REST call (`REST_CLIENT_NAME` in its
/// `_meta`), so [`restore_client`] can put it back; `None` for any other
/// request. A modern request sets the engine's client name
/// (`handle_request`), and the engine of a principal and project is shared
/// by its MCP and REST traffic: without this, an MCP client that sends no
/// `clientInfo` after a REST call would get the REST client's reply shape
/// (P12-R02 limitation, P12-R06 F3).
fn pinned_client(engine: &mut McpEngine, params: &Value) -> Option<String> {
    (crate::protocol::client_name(params) == Some(super::tools_rest::REST_CLIENT_NAME))
        .then(|| engine.policy_sessions().client_name().to_owned())
}

/// The client name a `tools/call` request runs under, read before
/// `handle_request` sets it: the name in the request's own `_meta` (every
/// REST call and every modern request carries one), else `engine_client`,
/// the name this MCP session's `initialize` gave the engine. The engine of a
/// principal and project is shared by its MCP and REST traffic, so the
/// engine's current name alone may be the previous request's
/// (P14-R10-F09, carried M02).
fn request_client_name(engine_client: &str, params: &Value) -> String {
    crate::protocol::client_name(params)
        .unwrap_or(engine_client)
        .to_owned()
}

/// Puts back the client name [`pinned_client`] saved.
fn restore_client(engine: &mut McpEngine, pinned: Option<String>) {
    if let Some(name) = pinned {
        engine.policy_sessions().set_client_name(&name);
    }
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

/// Whether `request` is a call of the REST adapter: a `tools/call` whose
/// client is [`super::tools_rest::REST_CLIENT_NAME`].
fn is_rest_call(request: &JsonRpcRequest) -> bool {
    request.method == "tools/call"
        && request
            .params
            .as_ref()
            .and_then(crate::protocol::client_name)
            == Some(super::tools_rest::REST_CLIENT_NAME)
}

/// Whether the transports setting of the project at `root` (its `ax.json`
/// and this machine's `~/.ax/config.json`) permits REST.
pub(super) fn rest_permitted(root: &std::path::Path) -> bool {
    ax_offline::config::load_transports(root)
        .config
        .allows(ax_offline::Transport::Rest)
}

/// The server instructions a remote client gets, from `initialize` or
/// `server/discover`: the base instructions, the project sentence, and the
/// remote note. The note has one generator,
/// `ax_policy::instructions::remote_note::remote_note_for`, resolved for the
/// features this host was built with (P12-R06 F1); only the sentence that
/// names this project is written here.
fn remote_instructions(base: &str, project: &str) -> String {
    let discovery = capability::CAPABILITIES_ROUTE.replace("{project}", project);
    let note =
        ax_policy::instructions::remote_note::remote_note_for(&super::tools_rest::feature_built);
    format!("{base}\nRemote project: {project} (discovery: `GET {discovery}`). {note}")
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

/// The chat id argument names of `tool`: [`CHAT_ID_KEYS`] without the
/// aliases its own schema declares as an argument of its own. `sessionId`
/// of `ax_tool_economics`, `ax_cost` and the spec tools is the session the
/// tool reports on or records, not the caller's chat handle, so it is
/// passed on unchanged (P12-R07 F05). `session` always names the chat.
fn chat_id_keys(tool: &str) -> Vec<&'static str> {
    let properties = super::tools_rest::input_schema(tool)
        .and_then(|schema| schema.get("properties"))
        .and_then(Value::as_object);
    CHAT_ID_KEYS
        .into_iter()
        .filter(|key| {
            *key == CHAT_ID_KEYS[0] || !properties.is_some_and(|props| props.contains_key(*key))
        })
        .collect()
}

/// The `tools/call` arguments after the checks every remote call passes: an
/// object, no project or policy session of its own, valid and agreeing chat
/// ids ([`chat_id_keys`] of `tool`), valid context arguments. Local-only
/// arguments are dropped.
fn validated_call_args(
    id: &Option<Value>,
    project: &Project,
    tool: &str,
    args: Value,
) -> Result<Value, Box<Response>> {
    let chat_keys = chat_id_keys(tool);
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
    for key in chat_keys.iter().copied() {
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
    let supplied_ids: HashSet<_> = chat_keys
        .iter()
        .filter_map(|key| args.get(*key).and_then(Value::as_str))
        .collect();
    if supplied_ids.len() > 1 {
        return reject(rpc(
            id.clone(),
            Err(("Conflicting chat identifiers", -32602)),
        ));
    }
    let mut args = crate::request_context::public_args(args);
    let object = args.as_object_mut().expect("object checked");
    // An alias names the chat as `session` does (checked above: one id at
    // most). The chat handling reads `session` only, so without this a
    // chat continued under an alias (an MCP chat moved to REST) would start
    // a new one (P12-R06).
    if !object.contains_key(CHAT_ID_KEYS[0]) {
        if let Some(value) = chat_keys
            .iter()
            .skip(1)
            .find_map(|key| object.get(*key).cloned())
        {
            object.insert(CHAT_ID_KEYS[0].to_owned(), value);
        }
    }
    // Local windows cannot influence a remote conversation's identity.
    object.remove("window_id");
    // Provider routing keys this project by the host's configured id
    // (P12-R04, OD-30 q3). `public_args` stripped any value a caller sent.
    object.insert(
        crate::tools::HOST_PROJECT_ID_ARG.to_owned(),
        Value::String(project.id.clone()),
    );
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
            "ax_agents",
            "ax_graph",
            "ax_answer",
        ] {
            if tool_permitted(name, &Value::Null, write)
                && client_tool_permitted(client, name, &Value::Null)
                && !tools.iter().any(|t| t["name"] == name)
            {
                tools.extend(crate::tools::ToolHandler::tool_definitions(&[name]));
            }
        }
        // Learned memory without the admin grant: listed when a read action
        // may be called (`tool_permitted`, `client_tool_permitted`), with the
        // read actions only. The admin grant lists every action below; the
        // admin actions stay refused on call either way (P12 decision 6).
        // Only while learned memory is on for this project on this host
        // (P12-R07 F03): off, every action but `status` is refused, so a
        // non-admin would be offered a tool it cannot use.
        if !admin {
            if learned_memory_listed(
                ax_knowledge::config::gate(&project.root).enabled,
                write,
                client,
            ) {
                if !tools.iter().any(|t| t["name"] == LEARNED_MEMORY) {
                    tools.extend(crate::tools::ToolHandler::tool_definitions(&[
                        LEARNED_MEMORY,
                    ]));
                }
            } else {
                tools.retain(|t| t["name"] != LEARNED_MEMORY);
            }
        }
        if admin {
            // The local catalog hides heavy tools unless AX_MCP_TOOLS lists them.
            // An admin grant is the opt-in here, so take them from the full catalog.
            tools.extend(crate::tools::ToolHandler::tool_definitions(&admin_tools()));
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
        if policy_review_allowed(client, admin) {
            tools.push(super::policy_review::definition());
            tools.push(super::policy_pack::definition());
            tools.push(super::policy_share::definition());
        }
        // `ax_admin` (P13): an admin-tier tool without a local schema, so
        // `tool_definitions(&admin_tools())` above skips it.
        if admin_view_allowed(client, admin)
            && !tools.iter().any(|t| t["name"] == crate::admin_tool::TOOL)
        {
            tools.push(crate::admin_tool::definition());
        }
        for tool in tools {
            let name = tool["name"].as_str().unwrap_or("").to_owned();
            // Listed for its read actions only (see above).
            let learned_reads = name == LEARNED_MEMORY && !admin;
            let admin_tool = (capability::is_remote_admin(&name) && !learned_reads)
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
                );
            let requires_write = capability::is_remote_write(&name)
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
            let read_only = learned_reads
                || (!requires_write
                    && !capability::is_remote_admin_mutating(&name)
                    && !matches!(
                        name.as_str(),
                        "ax_session"
                            | "ax_durable"
                            | "ax_stash"
                            | "ax_policy_capture"
                            | "ax_settings"
                            | "ax_learned_memory"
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
                    ));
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
                if learned_reads {
                    // Discovery shows the actions this caller may call.
                    if let Some(actions) = props
                        .get_mut("action")
                        .and_then(|a| a.get_mut("enum"))
                        .and_then(Value::as_array_mut)
                    {
                        actions.retain(|action| {
                            action.as_str().is_some_and(|a| {
                                crate::tools::LEARNED_MEMORY_READ_ACTIONS.contains(&a)
                            })
                        });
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
    // Every offline import in this process (an upload, a preflight sync, a
    // manual sync) re-checks the principal that uploaded a remote event
    // against this server's clients, keys and sign-ins (P04-C01-F02).
    ax_memory::offline::set_principal_check(Some(state.principal_check()));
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
    // Training jobs a remote admin started in this process are stopped and
    // recorded as interrupted before it ends, on a clean stop and when
    // serving failed alike (P08-C01-N02). Blocking (signals, a bounded
    // wait, the store write), so off the async workers.
    if tokio::task::spawn_blocking(crate::daemon::stop_supervised_training)
        .await
        .is_err()
    {
        tracing::warn!("remote MCP could not stop its training jobs before stopping");
    }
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
    ax_memory::offline::set_principal_check(None);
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
mod client_name_tests {
    use super::*;

    /// P14-R10-F09: whether an admin read is left out of the call log is
    /// decided on the request's own client name. A REST call on an engine
    /// whose last client was ax-admin is a REST call; a call without a
    /// name in `_meta` keeps the session's name.
    #[test]
    fn the_request_names_its_own_client() {
        assert_eq!(
            crate::protocol::META_CLIENT_INFO,
            "io.modelcontextprotocol/clientInfo"
        );
        let named = |name: &str| {
            json!({
                "name": "ax_admin",
                "arguments": {},
                "_meta": { "io.modelcontextprotocol/clientInfo": { "name": name } },
            })
        };
        let rest = named(super::super::tools_rest::REST_CLIENT_NAME);
        assert_eq!(
            request_client_name(ADMIN_CLIENT, &rest),
            super::super::tools_rest::REST_CLIENT_NAME
        );
        assert_ne!(request_client_name(ADMIN_CLIENT, &rest), ADMIN_CLIENT);
        assert_eq!(
            request_client_name("some-editor", &named(ADMIN_CLIENT)),
            ADMIN_CLIENT
        );
        let bare = json!({ "name": "ax_admin", "arguments": {} });
        assert_eq!(request_client_name(ADMIN_CLIENT, &bare), ADMIN_CLIENT);
        assert_eq!(request_client_name("some-editor", &bare), "some-editor");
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
            // P03-C01-F03: a dry run of remove_internal only reports.
            json!({"action": "remove_internal", "dryRun": true}),
            // P13 plan decision 2: the instruction status only reads.
            json!({"action": "instructions"}),
            // P13-C01 (SV-F01): a dry-run repair answers as instructions.
            json!({"action": "repair", "dryRun": true}),
        ] {
            assert!(
                client_tool_permitted(Some(&reader), "ax_seeding", &args),
                "{args}"
            );
            assert!(!admin_call_mutates("ax_seeding", &args), "{args}");
        }
        let writer = ax_global_db::access::ClientPrincipal {
            scopes: vec!["share:read".into(), "share:write".into()],
            ..reader.clone()
        };
        for args in [
            json!({"action": "apply"}),
            json!({"action": "import"}),
            // P03-C01-F03: remove_internal deletes seeded files: a change,
            // also when dryRun is false or not a boolean.
            json!({"action": "remove_internal"}),
            json!({"action": "remove_internal", "dryRun": false}),
            json!({"action": "remove_internal", "dryRun": "true"}),
            // P13 plan decision 2: repair rewrites instruction blocks.
            json!({"action": "repair"}),
            json!({"action": "repair", "dryRun": false}),
        ] {
            assert!(
                !client_tool_permitted(Some(&reader), "ax_seeding", &args),
                "{args}"
            );
            assert!(
                client_tool_permitted(Some(&writer), "ax_seeding", &args),
                "{args}"
            );
            assert!(admin_call_mutates("ax_seeding", &args), "{args}");
        }
        assert!(capability::is_remote_admin("ax_seeding"));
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
mod registry_tier_tests {
    use super::*;
    use ax_remote_client::capability::{ClientScope, CAPABILITIES};

    // The literal tier lists the capability registry replaced (P02-R01),
    // verbatim, plus what main added to them since (`ax_answer`,
    // `ax_neural_model`, `ax_delivery` and the remote Neural Intelligence
    // reads; merge of main f0748efa). Changing a remote tier is a reviewed
    // registry change that also updates this snapshot.
    const OLD_CONTEXT_TOOLS: &[&str] = &[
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
        // The answer model's jobs: a read grant is enough.
        "ax_answer",
        "ax_expand",
        "ax_stash",
        "ax_cache_status",
        // P12 decision 5: discovery, read-only with any project grant.
        "ax_capabilities",
        "ax_policy_capture",
    ];
    const OLD_WRITE_TOOLS: &[&str] = &["ax_remember"];
    const OLD_ADMIN_TOOLS: &[&str] = &[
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
        // Present only in a build with the `intelligence` feature. Admin for
        // every action; a write action also runs alone on the project.
        "ax_intelligence",
        // P06, P07, P08: admin for consolidate, resolve, dataset_build, train,
        // train_cancel and evaluate; status, show, conflicts, the dataset reads,
        // hardware, train_status and feasibility read with any project grant (`tool_permitted`).
        "ax_learned_memory",
        // P13 plan decision 5: read-only, admin grant, answered by the
        // remote server itself (`admin_view_allowed`, `admin_tool`).
        "ax_admin",
    ];
    const OLD_ADMIN_MUTATING_TOOLS: &[&str] = &[
        "ax_sync",
        "ax_index",
        "ax_policy_index",
        "ax_policy_manage",
        "ax_seeding",
        "ax_specs",
        "ax_budget",
        "ax_intelligence",
    ];

    /// Every registered id plus names no list holds.
    fn probe_names() -> Vec<&'static str> {
        let mut names: Vec<&'static str> = CAPABILITIES.iter().map(|c| c.id).collect();
        names.extend(["", "ax_unknown", "AX_SYNC", "ax_sync "]);
        names
    }

    fn ids(pred: fn(&str) -> bool) -> Vec<&'static str> {
        CAPABILITIES
            .iter()
            .map(|c| c.id)
            .filter(|id| pred(id))
            .collect()
    }

    fn sorted(mut names: Vec<&'static str>) -> Vec<&'static str> {
        names.sort_unstable();
        names
    }

    #[test]
    fn derived_remote_tiers_equal_the_old_literal_lists() {
        assert_eq!(
            sorted(ids(capability::is_remote_context)),
            sorted(OLD_CONTEXT_TOOLS.to_vec())
        );
        assert_eq!(
            sorted(ids(capability::is_remote_write)),
            sorted(OLD_WRITE_TOOLS.to_vec())
        );
        assert_eq!(
            sorted(ids(capability::is_remote_admin_mutating)),
            sorted(OLD_ADMIN_MUTATING_TOOLS.to_vec())
        );
        // The remote `tools/list` appends the admin tools in this order.
        assert_eq!(admin_tools(), OLD_ADMIN_TOOLS.to_vec());
        for name in probe_names() {
            assert_eq!(
                capability::is_remote_context(name),
                OLD_CONTEXT_TOOLS.contains(&name),
                "{name:?}"
            );
            assert_eq!(
                capability::is_remote_write(name),
                OLD_WRITE_TOOLS.contains(&name),
                "{name:?}"
            );
            assert_eq!(
                capability::is_remote_admin(name),
                OLD_ADMIN_TOOLS.contains(&name),
                "{name:?}"
            );
            assert_eq!(
                capability::is_remote_admin_mutating(name),
                OLD_ADMIN_MUTATING_TOOLS.contains(&name),
                "{name:?}"
            );
            for admin in [false, true] {
                assert_eq!(
                    admin_tool_permitted(name, admin),
                    admin && OLD_ADMIN_TOOLS.contains(&name),
                    "{name:?}"
                );
            }
        }
    }

    #[test]
    fn tool_permitted_matches_the_old_lists() {
        for name in probe_names() {
            // These are decided by their own arms before the lists.
            if matches!(
                name,
                "ax_offline"
                    | "ax_policy_capture"
                    | "ax_memory_manage"
                    | "ax_learned_memory"
                    | "ax_project_memory"
                    | "ax_artifact"
                    | "ax_intel"
            ) {
                continue;
            }
            for write in [false, true] {
                let old =
                    OLD_CONTEXT_TOOLS.contains(&name) || (write && OLD_WRITE_TOOLS.contains(&name));
                assert_eq!(
                    tool_permitted(name, &Value::Null, write),
                    old,
                    "{name:?} write={write}"
                );
            }
        }
    }

    #[test]
    fn admin_call_mutates_matches_the_old_list() {
        // Names without a per-action rule: the list alone decides.
        for name in probe_names() {
            if matches!(
                name,
                "ax_policy_index"
                    | "ax_policy_manage"
                    | "ax_specs"
                    | "ax_seeding"
                    | "ax_budget"
                    | "ax_offline"
                    | "ax_intelligence"
                    | "ax_learned_memory"
            ) {
                continue;
            }
            assert_eq!(
                admin_call_mutates(name, &json!({})),
                OLD_ADMIN_MUTATING_TOOLS.contains(&name),
                "{name:?}"
            );
        }
        assert!(admin_call_mutates("ax_policy_index", &json!({})));
        assert!(!admin_call_mutates(
            "ax_policy_index",
            &json!({"action": "history"})
        ));
        assert!(admin_call_mutates(
            "ax_policy_manage",
            &json!({"action": "set"})
        ));
        assert!(!admin_call_mutates(
            "ax_policy_manage",
            &json!({"action": "get"})
        ));
    }

    fn client(scopes: &[&str]) -> ax_global_db::access::ClientPrincipal {
        ax_global_db::access::ClientPrincipal {
            member_id: "m1".into(),
            client_id: "c1".into(),
            role: ax_global_db::access::MemberRole::Readonly,
            scopes: scopes.iter().map(|s| s.to_string()).collect(),
        }
    }

    /// Arguments for which the tool's action classifier says "writes".
    fn write_args(id: &str) -> Value {
        match id {
            "ax_memory_manage" => json!({"action": crate::tools::MEMORY_MANAGE_WRITE_ACTIONS[0]}),
            "ax_policy_capture" => json!({"action": "save"}),
            "ax_policy_manage" => json!({"action": "set"}),
            "ax_specs" => json!({"action": crate::tools::SPECS_WRITE_ACTIONS[0]}),
            "ax_seeding" => json!({"action": "apply"}),
            "ax_learned_memory" => json!({"action": "consolidate"}),
            "ax_answer" => json!({"action": "backend"}),
            "ax_neural_model" => json!({"action": crate::model_tool::WRITE_ACTIONS[0]}),
            "ax_project_memory" => {
                json!({"action": crate::tools::PROJECT_MEMORY_WRITE_ACTIONS[0]})
            }
            "ax_artifact" => json!({"action": crate::intel_tool::ARTIFACT_WRITE_ACTIONS[0]}),
            "ax_intel" => json!({"action": crate::intel_tool::INTEL_WRITE_ACTIONS[0]}),
            other => panic!("no write arguments for {other}"),
        }
    }

    /// Arguments for which the tool's action classifier says "reads".
    fn read_args(id: &str) -> Value {
        match id {
            "ax_policy_manage" => json!({"action": "get"}),
            "ax_learned_memory" => json!({"action": "status"}),
            _ => Value::Null,
        }
    }

    #[test]
    fn registry_client_scopes_match_client_tool_permitted() {
        let nobody = client(&[]);
        for c in CAPABILITIES {
            // Without its module there is no such tool to gate.
            if c.id == "ax_orchestration" && !cfg!(feature = "orchestration") {
                continue;
            }
            match c.client_scope {
                ClientScope::OwnGate => {
                    assert!(
                        client_tool_permitted(Some(&nobody), c.id, &Value::Null),
                        "{} is decided by its own gate",
                        c.id
                    );
                }
                ClientScope::NotRemote => {}
                ClientScope::Fixed(_) | ClientScope::AdminGrant => {
                    let scope = c.client_scope_for(false).expect("a scope");
                    let args = read_args(c.id);
                    assert!(
                        client_tool_permitted(Some(&client(&[scope])), c.id, &args),
                        "{} with {scope}",
                        c.id
                    );
                    assert!(
                        !client_tool_permitted(Some(&nobody), c.id, &args),
                        "{} without {scope}",
                        c.id
                    );
                }
                ClientScope::PerAction { read, write } => {
                    let reads = read_args(c.id);
                    assert!(
                        client_tool_permitted(Some(&client(&[read])), c.id, &reads),
                        "{} read with {read}",
                        c.id
                    );
                    assert!(
                        !client_tool_permitted(Some(&nobody), c.id, &reads),
                        "{} read without {read}",
                        c.id
                    );
                    let writes = write_args(c.id);
                    assert!(
                        client_tool_permitted(Some(&client(&[write])), c.id, &writes),
                        "{} write with {write}",
                        c.id
                    );
                    assert!(
                        !client_tool_permitted(Some(&client(&[read])), c.id, &writes),
                        "{} write with only {read}",
                        c.id
                    );
                }
            }
        }
    }

    /// OD-40 (MRG-F02): `ax_answer` `backend` and `test` need the admin
    /// grant remotely and are admin-log writes; `start`, `status` and the
    /// other actions keep any project grant. A read or write grant never
    /// reaches the two, and the admin path never takes the others.
    #[test]
    fn answer_backend_and_test_need_the_admin_grant() {
        let name = "ax_answer";
        assert!(capability::is_remote_context(name));
        assert!(!capability::is_remote_admin(name));
        for action in ["backend", "test"] {
            let args = json!({"action": action, "backend": "codex"});
            for write in [false, true] {
                assert!(
                    !tool_permitted(name, &args, write),
                    "{action} write={write}"
                );
            }
            assert!(!admin_call_permitted(name, &args, false), "{action}");
            assert!(admin_call_permitted(name, &args, true), "{action}");
            assert!(!admin_call_mutates(name, &args), "{action}");
            assert!(audited_admin_write(name, &args), "{action}");
            assert!(!admin_read(name, &args), "{action}");
            assert!(
                !client_tool_permitted(Some(&client(&["memory:read"])), name, &args),
                "{action}"
            );
        }
        for action in [
            "status", "start", "poll", "cancel", "choose", "jobs", "warm", "terms", "code",
            "backends",
        ] {
            let args = json!({ "action": action });
            assert!(tool_permitted(name, &args, false), "{action}");
            assert!(!admin_call_permitted(name, &args, true), "{action}");
            assert!(!audited_admin_write(name, &args), "{action}");
            assert!(admin_read(name, &args), "{action}");
        }
        // `tools/list` (no arguments) still offers the tool to every grant.
        assert!(tool_permitted(name, &Value::Null, false));
        assert!(!admin_call_permitted(name, &Value::Null, true));
    }

    /// P06, P07, P08: learned-memory reads (the dataset reads, hardware,
    /// train_status and feasibility included) need only a project grant (and
    /// `memory:read` on a client token); consolidate, resolve, dataset_build,
    /// train, train_cancel and evaluate need the admin grant, and a call
    /// without a read action is treated as admin (fail closed).
    #[test]
    fn learned_memory_reads_with_any_grant_and_changes_need_admin() {
        let name = "ax_learned_memory";
        assert!(capability::is_remote_admin(name));
        assert!(!capability::is_remote_admin_mutating(name));
        for action in [
            "status",
            "show",
            "conflicts",
            "dataset_list",
            "dataset_show",
            "dataset_validate",
            "hardware",
            "train_status",
            "feasibility",
        ] {
            let args = json!({ "action": action });
            for write in [false, true] {
                assert!(tool_permitted(name, &args, write), "{action}");
            }
            assert!(!admin_call_mutates(name, &args), "{action}");
            assert!(client_tool_permitted(
                Some(&client(&["memory:read"])),
                name,
                &args
            ));
        }
        for args in [
            json!({}),
            json!({"action": "consolidate"}),
            json!({"action": "consolidate", "dryRun": true}),
            json!({"action": "resolve", "conflictId": "c", "resolution": "r"}),
            json!({"action": "dataset_build"}),
            json!({"action": "dataset_build", "dryRun": true, "seed": 3}),
            json!({"action": "train"}),
            json!({"action": "train", "version": "ds_1", "seed": 2}),
            json!({"action": "train_cancel", "job": "job_1"}),
            json!({"action": "evaluate"}),
            json!({"action": "evaluate", "version": "ds_1"}),
            json!({"action": "something_new"}),
        ] {
            for write in [false, true] {
                assert!(!tool_permitted(name, &args, write), "{args}");
            }
            assert!(!admin_tool_permitted(name, false), "{args}");
            assert!(admin_tool_permitted(name, true), "{args}");
            assert!(!client_tool_permitted(
                Some(&client(&["memory:read"])),
                name,
                &args
            ));
        }
        assert!(admin_call_mutates(name, &json!({"action": "consolidate"})));
        assert!(admin_call_mutates(name, &json!({"action": "resolve"})));
        assert!(admin_call_mutates(
            name,
            &json!({"action": "dataset_build"})
        ));
        assert!(admin_call_mutates(
            name,
            &json!({"action": "dataset_build", "dryRun": false})
        ));
        assert!(!admin_call_mutates(
            name,
            &json!({"action": "dataset_build", "dryRun": true})
        ));
        assert!(!admin_call_mutates(name, &json!({})));
        // P08: starting or cancelling a job and writing an evaluation run
        // alone on the project.
        for action in ["train", "train_cancel", "evaluate"] {
            assert!(
                admin_call_mutates(name, &json!({ "action": action })),
                "{action}"
            );
        }
        // P14 decision 4: `affected` reads but needs the admin grant (client
        // scope `memory:read`, as the registry derives it); `sweep` writes,
        // runs alone on the project unless it is a dry run, and is the
        // audited one.
        for action in ["affected", "sweep"] {
            let args = json!({ "action": action });
            for write in [false, true] {
                assert!(!tool_permitted(name, &args, write), "{action}");
            }
            assert!(
                !crate::tools::LEARNED_MEMORY_READ_ACTIONS.contains(&action),
                "{action}"
            );
        }
        let reader = client(&["memory:read"]);
        let writer = client(&["memory:write"]);
        let affected = json!({"action": "affected", "sourceId": "memory:m1"});
        assert!(client_tool_permitted(Some(&reader), name, &affected));
        assert!(!client_tool_permitted(Some(&client(&[])), name, &affected));
        assert!(!admin_call_mutates(name, &affected));
        assert!(!audited_admin_write(name, &affected));
        let sweep = json!({"action": "sweep"});
        let dry_sweep = json!({"action": "sweep", "dryRun": true});
        assert!(!client_tool_permitted(Some(&reader), name, &sweep));
        assert!(client_tool_permitted(Some(&writer), name, &sweep));
        assert!(admin_call_mutates(name, &sweep));
        assert!(!admin_call_mutates(name, &dry_sweep));
        assert!(audited_admin_write(name, &sweep));
        assert!(!audited_admin_write(name, &dry_sweep));
    }

    /// P02-I-F003: the client scope of `ax_intelligence` is explicit, and a
    /// client token (which never holds the admin grant) never reaches it.
    #[test]
    fn intelligence_is_admin_only_for_client_tokens() {
        let c = capability::get("ax_intelligence").expect("registered");
        assert_eq!(c.client_scope, ClientScope::AdminGrant);
        assert!(capability::is_remote_admin_mutating("ax_intelligence"));
        // Pre-check unchanged: the same answer a client got before.
        assert!(client_tool_permitted(
            Some(&client(&[capability::ADMIN_GRANT_CLIENT_PRECHECK])),
            "ax_intelligence",
            &Value::Null
        ));
        // The decision: the admin grant, or nothing.
        assert!(!admin_tool_permitted("ax_intelligence", false));
        for write in [false, true] {
            assert!(!tool_permitted("ax_intelligence", &Value::Null, write));
            assert!(!tool_permitted(
                "ax_intelligence",
                &json!({"action": "status"}),
                write
            ));
        }
    }

    #[test]
    fn remote_only_registry_entries_have_a_definition_and_a_gate() {
        #[allow(unused_mut)]
        let mut definitions = vec![
            crate::access_tool::definition(),
            crate::remote::global_policy::definition(),
            crate::remote::api_keys::definition(),
            crate::remote::knowledge_export::definition(),
            crate::remote::plugins::definition(),
            crate::remote::sign_ins::definition(),
            crate::remote::vault_folders::definition(),
            server_definition(),
            crate::remote::login::definition(),
            crate::remote::policy_review::definition(),
            crate::remote::policy_pack::definition(),
            crate::remote::policy_share::definition(),
        ];
        #[cfg(feature = "replication")]
        definitions.push(crate::remote::replication::definition());
        #[cfg(feature = "orchestration")]
        definitions.push(crate::remote::orchestration::definition());
        let defined: Vec<String> = definitions
            .iter()
            .filter_map(|d| d["name"].as_str().map(str::to_owned))
            .collect();
        let source = include_str!("server.rs");
        for c in CAPABILITIES {
            let RemoteTier::RemoteOnly(gate) = c.remote else {
                continue;
            };
            assert!(
                source.contains(&format!("fn {gate}(")),
                "{}: gate {gate} is not a function of remote::server",
                c.id
            );
            if c.feature.is_some_and(|f| !super::super::tools_rest::feature_built(f)) {
                continue;
            }
            assert!(
                defined.iter().any(|name| name == c.id),
                "{} is remote-only but has no definition()",
                c.id
            );
        }
        for name in &defined {
            let c = capability::get(name)
                .unwrap_or_else(|| panic!("{name} has a definition but no registry entry"));
            assert!(
                matches!(c.remote, RemoteTier::RemoteOnly(_)),
                "{name} has its own definition but is not RemoteOnly"
            );
        }
    }

    /// P13 plan decision 5: `ax_admin` is an admin-tier tool (not
    /// RemoteOnly, so it is not in the list above) with its own definition,
    /// because it has no local schema. The remote server answers it before
    /// the project engine, for the admin grant without a client token only.
    #[test]
    fn ax_admin_has_its_own_definition_and_the_admin_gate() {
        let id = crate::admin_tool::TOOL;
        let c = capability::get(id).expect("registered");
        assert_eq!(c.remote, RemoteTier::Admin);
        assert!(!c.cli.tool);
        assert_eq!(crate::admin_tool::definition()["name"], id);
        assert!(crate::tools::ToolHandler::tool_definitions(&admin_tools())
            .iter()
            .all(|t| t["name"] != id));
        assert!(admin_view_allowed(None, true));
        assert!(!admin_view_allowed(None, false));
        assert!(!admin_view_allowed(Some(&client(&["context:read"])), true));
        for action in ["log", "governance"] {
            let args = json!({ "action": action });
            assert!(!admin_call_mutates(id, &args), "{action}");
            assert!(!audited_admin_write(id, &args), "{action}");
        }
    }

    /// P13 plan decision 5 (OD-35 answer 4): the calls whose success writes
    /// an admin-log row, and whose refusal writes a `denied` row.
    #[test]
    fn the_admin_log_records_settings_seeding_and_learned_memory_writes() {
        assert!(audited_admin_write(
            "ax_settings",
            &json!({"action": "set", "values": {}})
        ));
        assert!(!audited_admin_write(
            "ax_settings",
            &json!({"action": "get"})
        ));
        assert!(!audited_admin_write("ax_settings", &json!({})));
        for args in [
            json!({"action": "apply"}),
            json!({"action": "repair"}),
            json!({"action": "import"}),
            json!({"action": "remove_internal"}),
        ] {
            assert!(audited_admin_write("ax_seeding", &args), "{args}");
        }
        for args in [
            json!({"action": "list"}),
            json!({"action": "instructions"}),
            json!({"action": "import", "dryRun": true}),
            // P13-C01 (SV-F01): a dry-run repair writes nothing.
            json!({"action": "repair", "dryRun": true}),
        ] {
            assert!(!audited_admin_write("ax_seeding", &args), "{args}");
        }
        for action in crate::admin_tool::LEARNED_MEMORY_AUDITED {
            assert!(
                audited_admin_write(LEARNED_MEMORY, &json!({ "action": action })),
                "{action}"
            );
        }
        assert!(!audited_admin_write(
            LEARNED_MEMORY,
            &json!({"action": "consolidate", "dryRun": true})
        ));
        assert!(!audited_admin_write(
            LEARNED_MEMORY,
            &json!({"action": "status"})
        ));
        for name in ["ax_sync", "ax_index", "ax_policy_manage", "ax_remember"] {
            assert!(
                !audited_admin_write(name, &json!({"action": "set"})),
                "{name}"
            );
        }
    }
}

/// `ax_status` and the operation lookup as a remote caller meets them
/// (P04-C01-F05, P04-R05-F08): the status carries a compact transports
/// section without server paths, and an operation is committed only by its
/// ledger row.
#[cfg(test)]
mod status_and_operation_tests {
    use crate::tools::ToolHandler;
    use serde_json::json;

    async fn project() -> (tempfile::TempDir, ax_core::Ax) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lib.rs"), "pub fn f() {}\n").unwrap();
        let ax = ax_core::Ax::init(dir.path()).await.unwrap();
        (dir, ax)
    }

    fn note(body: &str) -> ax_memory::RememberInput {
        ax_memory::RememberInput {
            title: "".into(),
            body: body.into(),
            kind: None,
            tags: vec![],
            files: vec![],
            source: Some("mcp".into()),
        }
    }

    #[tokio::test]
    async fn ax_status_reports_the_transports_without_server_paths() {
        let (_dir, mut ax) = project().await;
        let project_file = ax.project_root().join("ax.json");
        // A forbidden transport and an unknown key: the warning names the
        // project file, which the status shows by its name only.
        std::fs::write(&project_file, r#"{"transports":{"rest":false,"retry":3}}"#).unwrap();
        let status = ToolHandler::call_tool(&mut ax, "ax_status", json!({}))
            .await
            .unwrap();
        let transports = &status["transports"];
        let forbidden = transports["forbidden"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        assert!(forbidden.contains(&json!("rest")), "{status}");
        let order = transports["order"].as_array().cloned().unwrap_or_default();
        assert!(!order.contains(&json!("rest")), "{status}");
        let warnings = transports["warnings"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        assert!(
            warnings.iter().any(|w| w
                .as_str()
                .is_some_and(|w| w == "ax.json: unknown transports key `retry`")),
            "{status}"
        );
        let root = ax.project_root().display().to_string();
        assert!(!transports.to_string().contains(&root), "{status}");
        let text = status["text"].as_str().unwrap_or_default();
        assert!(text.contains("Transports: "), "{text}");
        assert!(
            text.contains("warning: ax.json: unknown transports key"),
            "{text}"
        );
        assert!(!text.contains(&root), "{text}");
    }

    #[tokio::test]
    async fn only_a_ledger_row_makes_an_operation_committed() {
        let (_dir, ax) = project().await;
        let pool = ax.db_pool();
        // A memory id passed as an operation id: not committed, not
        // retryable under that id.
        let memory = ax_memory::remember(pool, note("A memory, not an operation."))
            .await
            .unwrap();
        let status = crate::tools::operation_status(ax.project_root(), pool, &memory.id)
            .await
            .unwrap();
        assert_eq!(status["status"], "id_taken", "{status}");
        assert_eq!(status["committed"], false);
        assert_eq!(status["memoryWithThisId"], true);
        assert!(matches!(
            ax_offline::after_reconcile(status["status"].as_str().unwrap_or_default()),
            ax_offline::AfterReconcile::Review
        ));
        // A write under an operation id has its ledger row: committed.
        ax_memory::offline::remember_operation(pool, "op-ledger-1", note("An operation."), &[])
            .await
            .unwrap();
        let status = crate::tools::operation_status(ax.project_root(), pool, "op-ledger-1")
            .await
            .unwrap();
        assert_eq!(status["status"], "committed", "{status}");
        assert_eq!(status["via"], "online");
        assert_eq!(status["ids"]["memory_id"], "op-ledger-1");
    }
}

/// P04-C01-F02: the remote server answers, from its store of record, whether
/// the principal that uploaded an offline event still holds its access.
#[cfg(test)]
mod offline_principals {
    use super::*;
    use ax_memory::offline::PrincipalStatus;

    const ORIGIN: &str = "https://ax.example.com";

    fn config(built_in: bool) -> Arc<RemoteConfig> {
        Arc::new(RemoteConfig {
            public_url: ORIGIN.into(),
            oauth: super::super::config::OAuthConfig {
                built_in,
                issuer: "https://issuer.example.com/".into(),
                jwks_uri: "https://issuer.example.com/jwks".into(),
                clock_skew_seconds: super::super::config::DEFAULT_CLOCK_SKEW_SECONDS,
            },
            projects: vec![],
            api_keys: vec![super::super::config::ApiKey {
                id: "ide".into(),
                sha256: "00".repeat(32),
                projects: vec!["alpha".into()],
                write: true,
                admin: false,
            }],
            allowed_origins: vec![],
            client_address_header: None,
        })
    }

    fn state(built_in: Option<super::super::oauth::OAuthStore>) -> RemoteState {
        let remote = config(built_in.is_some());
        let verifier = TokenVerifier::with_keys(
            remote.clone(),
            jsonwebtoken::jwk::JwkSet { keys: vec![] },
            reqwest::Client::new(),
        );
        let verifier = match built_in {
            Some(store) => verifier.with_oauth_store(store),
            None => verifier,
        };
        RemoteState::new(remote, verifier)
    }

    /// One delivered built-in sign-in `id` of project `alpha`.
    async fn sign_in(store: &super::super::oauth::OAuthStore, id: &str) {
        sqlx::query(
            "INSERT INTO remote_oauth_requests
                (origin,id,nonce_hash,client_id,redirect,state,challenge,scope,project,resource,expires,status)
             VALUES (?,?,?,'native','http://127.0.0.1/callback','s','c','ax:context ax:write','alpha',?,?,'delivered')",
        )
        .bind(ORIGIN)
        .bind(id)
        .bind(format!("nonce-{id}"))
        .bind(ORIGIN)
        .bind(i64::MAX)
        .execute(&store.pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn clients_are_checked_against_the_global_database() {
        use ax_global_db::access;
        let dir = tempfile::tempdir().unwrap();
        let pool = ax_global_db::open_and_init(&dir.path().join("global.db"))
            .await
            .unwrap();
        access::bootstrap_owner(&pool, "owner", "Owner", None)
            .await
            .unwrap();
        access::create_member(&pool, "leaver", "Leaver", None, access::MemberRole::Member)
            .await
            .unwrap();
        let read = ["context:read".to_string()];
        for (client, member) in [
            ("c-active", "owner"),
            ("c-revoked", "owner"),
            ("c-leaver", "leaver"),
        ] {
            access::create_client(&pool, client, member, "IDE", "ide", &read)
                .await
                .unwrap();
        }
        assert!(access::revoke_client(&pool, "c-revoked").await.unwrap());
        access::update_member_roles(&pool, "leaver", &[access::MemberRole::Member], "disabled")
            .await
            .unwrap();
        let state = state(None).with_client_db(pool.clone());
        for (principal, expected) in [
            ("client:c-active", PrincipalStatus::Active),
            ("client:c-revoked", PrincipalStatus::Revoked),
            ("client:c-leaver", PrincipalStatus::Revoked),
            ("client:c-removed", PrincipalStatus::Revoked),
        ] {
            assert_eq!(
                state.principal_status(principal).await,
                expected,
                "{principal}"
            );
        }
        // The check registered at startup answers the same.
        let check = state.principal_check();
        assert_eq!(
            check("client:c-revoked".into()).await,
            PrincipalStatus::Revoked
        );
        assert_eq!(
            check("client:c-active".into()).await,
            PrincipalStatus::Active
        );
        // A database that cannot be read decides nothing: unverifiable.
        pool.close().await;
        assert_eq!(
            state.principal_status("client:c-active").await,
            PrincipalStatus::Unavailable
        );
    }

    #[tokio::test]
    async fn keys_sign_ins_and_external_subjects_are_checked_by_the_verifier() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        let store = super::super::oauth::OAuthStore::with_pool(pool, ORIGIN)
            .await
            .unwrap();
        sign_in(&store, "grant-live").await;
        sign_in(&store, "grant-revoked").await;
        store
            .decide("alpha", "grant-revoked", "revoke")
            .await
            .unwrap();
        let built_in = state(Some(store));
        // P05-R06-F13: a key is named with its fingerprint; another key under
        // the same id is revoked, and a bare id (recorded before) cannot be
        // told apart from a re-created key.
        let ide = format!(
            "key:ide:{}",
            super::super::auth::key_fingerprint(&"00".repeat(32))
        );
        let recreated = format!(
            "key:ide:{}",
            super::super::auth::key_fingerprint(&"11".repeat(32))
        );
        for (principal, expected) in [
            (ide.as_str(), PrincipalStatus::Active),
            (recreated.as_str(), PrincipalStatus::Revoked),
            ("key:ide", PrincipalStatus::Unavailable),
            ("key:removed", PrincipalStatus::Revoked),
            ("oauth:grant-live", PrincipalStatus::Active),
            ("oauth:grant-revoked", PrincipalStatus::Revoked),
            ("oauth:grant-removed", PrincipalStatus::Revoked),
            ("oidc:ann", PrincipalStatus::Active),
            ("test", PrincipalStatus::Unavailable),
        ] {
            assert_eq!(
                built_in.principal_status(principal).await,
                expected,
                "{principal}"
            );
        }
        // Without the built-in sign-in nothing can say whether a grant holds.
        assert_eq!(
            state(None).principal_status("oauth:grant-live").await,
            PrincipalStatus::Unavailable
        );
    }
}

/// P12-C01: the corrective round for the P12-R07 audit.
#[cfg(test)]
mod p12_c01_tests {
    use super::*;

    /// F03: a non-admin is offered `ax_learned_memory` only while learned
    /// memory is on for the project and a read action is callable.
    #[test]
    fn learned_memory_is_listed_to_a_non_admin_only_while_it_is_on() {
        for write in [false, true] {
            assert!(!learned_memory_listed(false, write, None), "{write}");
            assert_eq!(
                learned_memory_listed(true, write, None),
                learned_memory_readable(write, None),
                "{write}"
            );
        }
        assert!(learned_memory_listed(true, false, None));
    }

    /// F05: an alias a tool's own schema declares is that tool's argument,
    /// not the chat handle.
    #[test]
    fn a_session_id_the_tool_declares_is_not_a_chat_handle() {
        for tool in [
            "ax_tool_economics",
            "ax_cost",
            "ax_spec_plan",
            "ax_spec_select",
        ] {
            let keys = chat_id_keys(tool);
            assert_eq!(keys[0], "session", "{tool}");
            assert!(!keys.contains(&"sessionId"), "{tool}: {keys:?}");
            assert!(keys.contains(&"chatId"), "{tool}: {keys:?}");
        }
        for tool in ["ax_preflight", "ax_session", "ax_recall", "no_such_tool"] {
            assert_eq!(chat_id_keys(tool), CHAT_ID_KEYS.to_vec(), "{tool}");
        }
    }

    /// F04: an operation that is not built has one reply, whoever asks.
    #[test]
    fn an_operation_that_is_not_built_has_its_unsupported_reply() {
        let operations = capability::DEFERRED_OPERATIONS
            .iter()
            .map(|op| (op.capability, op.action, op.message()))
            .chain(
                capability::UNSUPPORTED_OPERATIONS
                    .iter()
                    .map(|op| (op.capability, op.action, op.message())),
            );
        for (tool, action, message) in operations {
            let reply = crate::server::refused_operation_reply(tool, &json!({ "action": action }))
                .unwrap_or_else(|| panic!("{tool} {action}: no refusal"));
            assert_eq!(reply["isError"], json!(true), "{reply}");
            assert_eq!(
                crate::tools::reply_error_code(tool, &reply),
                Some(capability::ErrorCode::Unsupported),
                "{reply}"
            );
            assert!(
                reply["structuredContent"]["error"]
                    .as_str()
                    .is_some_and(|text| text.contains(&message)),
                "{reply}"
            );
        }
        for args in [
            json!({"action": "status"}),
            json!({"action": "train"}),
            json!({}),
            json!({"action": 3}),
        ] {
            assert!(
                crate::server::refused_operation_reply("ax_learned_memory", &args).is_none(),
                "{args}"
            );
        }
        assert!(crate::server::refused_operation_reply("ax_status", &json!({})).is_none());
    }

    /// F12, SV-F07: the remote part of the server instructions is bounded
    /// and points to discovery instead of naming every tool.
    #[test]
    fn the_remote_instructions_are_bounded() {
        let text = remote_instructions("", "alpha");
        let ceiling = ax_policy::instructions::remote_note::REMOTE_NOTE_MAX_BYTES + 256;
        assert!(text.len() <= ceiling, "{} bytes: {text}", text.len());
        assert!(text.contains("`ax_capabilities`"), "{text}");
        assert!(
            text.contains("GET /v1/projects/alpha/capabilities"),
            "{text}"
        );
        assert!(!text.contains("`ax_explore`"), "{text}");
    }

    /// F13: the project's transports setting decides whether REST reaches it.
    #[test]
    fn the_transports_setting_decides_whether_rest_reaches_a_project() {
        let dir = tempfile::tempdir().unwrap();
        let forbidden = dir.path().join("forbidden");
        std::fs::create_dir_all(&forbidden).unwrap();
        std::fs::write(
            forbidden.join("ax.json"),
            r#"{"transports":{"rest":false}}"#,
        )
        .unwrap();
        assert!(!rest_permitted(&forbidden));
        let left_out = dir.path().join("left_out");
        std::fs::create_dir_all(&left_out).unwrap();
        std::fs::write(
            left_out.join("ax.json"),
            r#"{"transports":{"order":["mcp","cli","offline"]}}"#,
        )
        .unwrap();
        assert!(!rest_permitted(&left_out));
    }
}

/// P13-C01 (SV-F02): a failed audit write is reported in the server log.
#[cfg(test)]
mod audit_failure_tests {
    use super::audit_failure_reported;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tracing::{span, Event, Level, Metadata, Subscriber};

    /// Counts the warnings logged while it is the default subscriber.
    struct Warnings(Arc<AtomicUsize>);

    impl Subscriber for Warnings {
        fn enabled(&self, _: &Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
            span::Id::from_u64(1)
        }
        fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
        fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
        fn event(&self, event: &Event<'_>) {
            if *event.metadata().level() == Level::WARN {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        fn enter(&self, _: &span::Id) {}
        fn exit(&self, _: &span::Id) {}
    }

    #[test]
    fn a_failed_audit_write_is_logged_and_a_written_one_is_not() {
        let count = Arc::new(AtomicUsize::new(0));
        let reported = tracing::subscriber::with_default(Warnings(count.clone()), || {
            (
                audit_failure_reported(Ok(()), "alpha", "settings.set"),
                audit_failure_reported(
                    Err(anyhow::anyhow!("database is locked")),
                    "alpha",
                    "settings.set",
                ),
            )
        });
        assert_eq!(reported, (false, true));
        assert_eq!(count.load(Ordering::SeqCst), 1);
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
        let kept = validated_call_args(&Some(json!(1)), &project(), "ax_answer", args)
            .unwrap_or_else(|_| panic!("rejected"));
        assert_eq!(kept["earlierTurns"].as_array().map(Vec::len), Some(2));
        assert_eq!(kept["history"]["chats"][1]["session"], "cmsg_01HXYZabc");
        // `conversation` is a chat id over remote MCP: an array there is still refused.
        let old = json!({"action": "start", "question": "q", "conversation": [{"role": "user", "text": "q"}]});
        assert!(validated_call_args(&Some(json!(1)), &project(), "ax_answer", old).is_err());
    }
}

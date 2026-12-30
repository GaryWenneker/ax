//! Loopback HTTP API for the browser UI. It never returns a key or token.
use crate::{
    login::{LoginBackend, LoginState},
    mcp::{McpError, Remote, RemoteInfo, StaticToken, TokenSource},
    secrets::SecretStore,
    store::{default_name, project_url, AuthKind, SavedConnection, Store},
};
use axum::{
    body::Body,
    extract::{Path, Request, State},
    http::{header, HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::HashMap, path::PathBuf, sync::Arc, time::Duration};
use subtle::ConstantTimeEq;
use tokio::sync::Mutex;

#[cfg(feature = "embed-ui")]
static EMBEDDED_UI: include_dir::Dir<'_> = include_dir::include_dir!("$OUT_DIR/admin_dist");

/// The most interface files a folder may hold, and their total size. The real
/// interface is about fifty files and two megabytes.
const MAX_UI_FILES: usize = 5_000;
const MAX_UI_BYTES: u64 = 128 * 1024 * 1024;

/// Where the files of the browser interface come from.
#[derive(Default)]
pub enum Ui {
    /// No interface: every page request answers that there is none.
    #[default]
    None,
    /// The interface built into this program (the standalone ax-admin).
    #[cfg(feature = "embed-ui")]
    Embedded,
    /// Files read from a folder when the program started, by their path
    /// relative to that folder (`index.html`, `assets/app.js`).
    Files(HashMap<String, Vec<u8>>),
}

impl Ui {
    /// The interface built into this program.
    #[cfg(feature = "embed-ui")]
    pub fn embedded() -> Self {
        Self::Embedded
    }

    /// Reads an unpacked interface from `dir`. Everything is read once, here:
    /// a request can never name a file outside the folder. Only regular files
    /// are taken; a link is not followed. The folder must hold `index.html`.
    pub fn from_dir(dir: &std::path::Path) -> Result<Self, String> {
        let mut files = HashMap::new();
        let mut total = 0u64;
        let mut pending = vec![(dir.to_path_buf(), String::new())];
        while let Some((folder, prefix)) = pending.pop() {
            let entries = std::fs::read_dir(&folder)
                .map_err(|e| format!("cannot read {}: {e}", folder.display()))?;
            for entry in entries {
                let entry = entry.map_err(|e| format!("cannot read {}: {e}", folder.display()))?;
                let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                let kind = entry
                    .file_type()
                    .map_err(|e| format!("cannot read {}: {e}", entry.path().display()))?;
                let relative = format!("{prefix}{name}");
                if kind.is_dir() {
                    pending.push((entry.path(), format!("{relative}/")));
                } else if kind.is_file() {
                    let bytes = std::fs::read(entry.path())
                        .map_err(|e| format!("cannot read {}: {e}", entry.path().display()))?;
                    total += bytes.len() as u64;
                    if files.len() >= MAX_UI_FILES || total > MAX_UI_BYTES {
                        return Err(format!(
                            "{} holds more than an interface does",
                            dir.display()
                        ));
                    }
                    files.insert(relative, bytes);
                }
            }
        }
        if !files.contains_key("index.html") {
            return Err(format!(
                "{} holds no index.html: it is not an unpacked ax-admin interface",
                dir.display()
            ));
        }
        Ok(Self::Files(files))
    }

    fn file(&self, path: &str) -> Option<&[u8]> {
        match self {
            Self::None => None,
            #[cfg(feature = "embed-ui")]
            Self::Embedded => EMBEDDED_UI.get_file(path).map(|file| file.contents()),
            Self::Files(files) => files.get(path).map(Vec::as_slice),
        }
    }
}

pub const CSRF_HEADER: &str = "x-ax-admin-csrf";
const MAX_BODY: usize = 256 * 1024;
const LOGIN_TTL: Duration = Duration::from_secs(900);
const ABANDON_POLL: Duration = Duration::from_millis(500);
/// The page saves a finished sign-in within a second or two.
const SIGN_IN_GRACE: Duration = Duration::from_secs(60);

#[derive(Clone)]
struct PendingLogin {
    name: String,
    url: String,
    client_id: String,
    write: bool,
}

/// Cached clients, and a counter per connection that changes whenever its
/// address or key changes. A client built from what was read before a change
/// is not cached, so a key is never paired with an address it was not saved for.
#[derive(Default)]
struct Remotes {
    clients: HashMap<String, Arc<Remote>>,
    changes: HashMap<String, u64>,
}

impl Remotes {
    fn version(&self, id: &str) -> u64 {
        self.changes.get(id).copied().unwrap_or(0)
    }
    /// Forgets the client of a connection whose address or key is changing.
    fn invalidate(&mut self, id: &str) {
        *self.changes.entry(id.to_owned()).or_default() += 1;
        self.clients.remove(id);
    }
}

pub struct App {
    /// File-backed, so it is only touched on the blocking pool (`App::store`).
    store: Arc<std::sync::Mutex<Store>>,
    secrets: Arc<dyn SecretStore>,
    logins: Arc<dyn LoginBackend>,
    /// One client per connection. The lock is only ever held for a moment:
    /// nothing slow (network, credential store) happens under it.
    remotes: Mutex<Remotes>,
    /// How long a finished sign-in may wait to be saved before it is dropped.
    sign_in_grace: Duration,
    /// How often an open sign-in is asked where it stands.
    sign_in_poll: Duration,
    pending: Mutex<HashMap<String, PendingLogin>>,
    /// Addresses with tokens from a finished sign-in that nobody saved, kept
    /// because another attempt for the address was open at that moment.
    leftovers: Mutex<std::collections::HashSet<String>>,
    csrf: String,
    port: u16,
    /// The public HTTPS address in front of the port, when one is turned on
    /// (see `public`).
    public: Option<Arc<crate::public::Public>>,
    /// Where local remote MCP servers announce themselves (see `discover`).
    runtime_dir: Option<PathBuf>,
    /// Output of servers started from here (`<home>/logs`).
    log_dir: PathBuf,
    /// One start at a time: a second click waits and then finds it running.
    starting: Mutex<()>,
    /// Set by Disconnect, cleared when a connection is chosen or saved. Kept in
    /// memory only: the next start opens the connection that was active last.
    disconnected: std::sync::atomic::AtomicBool,
    /// The browser interface this process serves.
    ui: Ui,
    /// The release check and the one-click update.
    pub updater: Arc<crate::update::Updater>,
    /// The local environments (see `environments`).
    pub environments: crate::environments::Manager,
    /// `ax init` runs started from here (see `init`).
    pub init_jobs: crate::init::Jobs,
    /// Saved connections whose team policy is pulled (see `shared_servers`).
    pub shared_servers: crate::shared_servers::SharedServers,
}

/// The interface an `App` serves unless it is given one: the embedded
/// interface in a program that has it.
fn default_ui() -> Ui {
    #[cfg(feature = "embed-ui")]
    {
        Ui::Embedded
    }
    #[cfg(not(feature = "embed-ui"))]
    {
        Ui::None
    }
}

impl App {
    /// `port` is the loopback port the listener is bound to; requests naming
    /// any other host are refused.
    pub fn new(
        home: PathBuf,
        secrets: Arc<dyn SecretStore>,
        logins: Arc<dyn LoginBackend>,
        port: u16,
    ) -> Result<Arc<Self>, String> {
        Self::with_sign_in_grace(home, secrets, logins, port, SIGN_IN_GRACE)
    }

    /// Like `new`, with another wait before a finished sign-in that the page
    /// never saved is dropped.
    pub fn with_sign_in_grace(
        home: PathBuf,
        secrets: Arc<dyn SecretStore>,
        logins: Arc<dyn LoginBackend>,
        port: u16,
        sign_in_grace: Duration,
    ) -> Result<Arc<Self>, String> {
        Self::with_sign_in_timing(home, secrets, logins, port, sign_in_grace, ABANDON_POLL)
    }

    /// Like `with_sign_in_grace`, and `sign_in_poll` sets how often an open
    /// sign-in is asked where it stands.
    pub fn with_sign_in_timing(
        home: PathBuf,
        secrets: Arc<dyn SecretStore>,
        logins: Arc<dyn LoginBackend>,
        port: u16,
        sign_in_grace: Duration,
        sign_in_poll: Duration,
    ) -> Result<Arc<Self>, String> {
        Self::build(
            home,
            secrets,
            logins,
            port,
            sign_in_grace,
            sign_in_poll,
            default_ui(),
        )
    }

    /// Like `new`, serving `ui` as the browser interface.
    pub fn with_ui(
        home: PathBuf,
        secrets: Arc<dyn SecretStore>,
        logins: Arc<dyn LoginBackend>,
        port: u16,
        ui: Ui,
    ) -> Result<Arc<Self>, String> {
        Self::build(home, secrets, logins, port, SIGN_IN_GRACE, ABANDON_POLL, ui)
    }

    fn build(
        home: PathBuf,
        secrets: Arc<dyn SecretStore>,
        logins: Arc<dyn LoginBackend>,
        port: u16,
        sign_in_grace: Duration,
        sign_in_poll: Duration,
        ui: Ui,
    ) -> Result<Arc<Self>, String> {
        Ok(Arc::new(Self {
            ui,
            updater: Arc::new(crate::update::Updater::new(&home)),
            log_dir: home.join("logs"),
            starting: Mutex::new(()),
            disconnected: std::sync::atomic::AtomicBool::new(false),
            store: Arc::new(std::sync::Mutex::new(Store::open(&home)?)),
            secrets,
            logins,
            remotes: Mutex::new(Remotes::default()),
            sign_in_grace,
            sign_in_poll,
            pending: Mutex::new(HashMap::new()),
            leftovers: Mutex::new(std::collections::HashSet::new()),
            csrf: format!(
                "{}{}",
                uuid::Uuid::new_v4().simple(),
                uuid::Uuid::new_v4().simple()
            ),
            port,
            public: crate::public::Public::load(&home)?.map(Arc::new),
            runtime_dir: ax_utils::paths::remote_runtime_dir(),
            environments: crate::environments::Manager::new(
                std::env::var_os("AX_ADMIN_ENVIRONMENTS_FILE")
                    .filter(|v| !v.is_empty())
                    .map(PathBuf::from)
                    .or_else(crate::environments::default_file),
            ),
            init_jobs: crate::init::Jobs::default(),
            shared_servers: crate::shared_servers::SharedServers::new(&home),
        }))
    }

    fn is_disconnected(&self) -> bool {
        self.disconnected.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn set_disconnected(&self, value: bool) {
        self.disconnected
            .store(value, std::sync::atomic::Ordering::SeqCst);
    }

    /// The active connection as the page sees it: none after Disconnect.
    fn shown_active(&self, active: Option<String>) -> Option<String> {
        active.filter(|_| !self.is_disconnected())
    }

    fn allowed_hosts(&self) -> [String; 3] {
        [
            format!("127.0.0.1:{}", self.port),
            format!("localhost:{}", self.port),
            format!("[::1]:{}", self.port),
        ]
    }
}

/// Binds the listener. ax-admin has no option for a non-loopback address.
pub async fn bind(port: u16) -> Result<tokio::net::TcpListener, String> {
    tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .map_err(|e| format!("Cannot listen on 127.0.0.1:{port}: {e}"))
}

struct ApiError(StatusCode, &'static str, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"code": self.1, "error": self.2}))).into_response()
    }
}

impl From<McpError> for ApiError {
    fn from(e: McpError) -> Self {
        let status = match e {
            McpError::UnknownTool(_) => StatusCode::NOT_FOUND,
            // The environment could not be reached, or something else answered.
            McpError::Unreachable | McpError::Redirect | McpError::NotMcp(_) => {
                StatusCode::BAD_GATEWAY
            }
            McpError::Timeout | McpError::StillRunning => StatusCode::GATEWAY_TIMEOUT,
            McpError::Busy => StatusCode::TOO_MANY_REQUESTS,
            McpError::Reindexing => StatusCode::SERVICE_UNAVAILABLE,
            // The environment answered and said no.
            _ => StatusCode::UNPROCESSABLE_ENTITY,
        };
        Self(status, e.code(), e.message())
    }
}

/// A local failure that leaves something behind. Never contains a secret.
/// It goes to ax-admin's own diagnostic log (`diagnostics`), never to AX.
fn warn(what: &str, error: &str) {
    tracing::warn!("{what}: {error}");
}

fn bad_request(message: impl Into<String>) -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, "invalid_request", message.into())
}
fn internal(message: impl Into<String>) -> ApiError {
    ApiError(
        StatusCode::INTERNAL_SERVER_ERROR,
        "local_error",
        message.into(),
    )
}
fn unknown_connection() -> ApiError {
    ApiError(
        StatusCode::NOT_FOUND,
        "unknown_connection",
        "Unknown connection".into(),
    )
}

type Api<T = Value> = Result<(StatusCode, Json<T>), ApiError>;

fn ok(value: Value) -> Api {
    Ok((StatusCode::OK, Json(value)))
}

async fn blocking<T: Send + 'static>(
    task: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, ApiError> {
    // The OS credential store may block (and on Linux drives its own executor).
    tokio::task::spawn_blocking(task)
        .await
        .map_err(|_| internal("Credential store task failed"))?
        .map_err(internal)
}

fn forbidden(message: &str) -> Response {
    let mut response = ApiError(StatusCode::FORBIDDEN, "forbidden", message.into()).into_response();
    no_store(&mut response);
    response
}

/// Rejects requests that do not come from this application's own page.
async fn guard(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    let headers = request.headers();
    let hosts = app.allowed_hosts();
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok());
    let public = app
        .public
        .clone()
        .filter(|public| host.is_some_and(|host| public.is_host(host)));
    if let Some(public) = public {
        return public_guard(&app, &public, request, next).await;
    }
    if !host.is_some_and(|host| hosts.iter().any(|allowed| allowed == host)) {
        return forbidden("Request host is not allowed");
    }
    if let Some(origin) = headers.get(header::ORIGIN) {
        let allowed = origin
            .to_str()
            .ok()
            .and_then(|origin| origin.strip_prefix("http://"))
            .is_some_and(|origin| hosts.iter().any(|allowed| allowed == origin));
        if !allowed {
            return forbidden("Request origin is not allowed");
        }
    }
    checked(&app, request, next).await
}

/// The request token check every change needs, then the request itself.
async fn checked(app: &App, request: Request, next: Next) -> Response {
    let headers = request.headers();
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        let token = headers
            .get(CSRF_HEADER)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if token.len() != app.csrf.len() || !bool::from(token.as_bytes().ct_eq(app.csrf.as_bytes()))
        {
            return forbidden("Missing or invalid request token; reload the page");
        }
    }
    let mut response = next.run(request).await;
    no_store(&mut response);
    response
}

/// Requests for the public address: the sign-in page and its form, and for a
/// signed-in browser everything the loopback page may do.
async fn public_guard(
    app: &App,
    public: &crate::public::Public,
    request: Request,
    next: Next,
) -> Response {
    let headers = request.headers();
    if let Some(origin) = headers.get(header::ORIGIN) {
        if origin.to_str().ok() != Some(public.origin()) {
            return public_headers(forbidden("Request origin is not allowed"));
        }
    }
    let token = headers
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(crate::public::cookie_value)
        .unwrap_or("")
        .to_owned();
    let path = request.uri().path().to_owned();
    let method = request.method().clone();
    if path == "/api/public/login" && method == Method::POST {
        return public_headers(public_sign_in(public, request).await);
    }
    if path == "/api/public/logout" && method == Method::POST {
        // Same-origin only: an Origin header is required here.
        if headers.get(header::ORIGIN).is_none() {
            return public_headers(forbidden("Request origin is missing"));
        }
        public.sign_out(&token);
        let mut response = Response::builder()
            .status(StatusCode::SEE_OTHER)
            .header(header::LOCATION, "/")
            .body(Body::empty())
            .unwrap_or_default();
        set_cookie(&mut response, &crate::public::cleared_cookie());
        return public_headers(response);
    }
    if !public.is_signed_in(&token) {
        let response = if path.starts_with("/api/") {
            ApiError(
                StatusCode::UNAUTHORIZED,
                "sign_in_required",
                "Sign in at the public address first".into(),
            )
            .into_response()
        } else if matches!(method, Method::GET | Method::HEAD) {
            login_response(StatusCode::OK, None)
        } else {
            StatusCode::METHOD_NOT_ALLOWED.into_response()
        };
        return public_headers(response);
    }
    public_headers(checked(app, request, next).await)
}

async fn public_sign_in(public: &crate::public::Public, request: Request) -> Response {
    // A form post from the sign-in page always names its origin.
    if request.headers().get(header::ORIGIN).is_none() {
        return forbidden("Request origin is missing");
    }
    let Ok(body) = axum::body::to_bytes(request.into_body(), 4096).await else {
        return login_response(StatusCode::BAD_REQUEST, Some("The form could not be read."));
    };
    let key = url::form_urlencoded::parse(&body)
        .find(|(name, _)| name == "key")
        .map(|(_, value)| value.into_owned())
        .unwrap_or_default();
    match public.sign_in(&key) {
        crate::public::SignIn::Ok(token) => {
            let mut response = Response::builder()
                .status(StatusCode::SEE_OTHER)
                .header(header::LOCATION, "/")
                .body(Body::empty())
                .unwrap_or_default();
            set_cookie(&mut response, &crate::public::session_cookie(&token));
            response
        }
        crate::public::SignIn::Wrong => {
            login_response(StatusCode::UNAUTHORIZED, Some("That key is not right."))
        }
        crate::public::SignIn::Paused => login_response(
            StatusCode::TOO_MANY_REQUESTS,
            Some("Too many wrong keys. Try again in ten minutes."),
        ),
    }
}

fn login_response(status: StatusCode, message: Option<&str>) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        crate::public::login_page(message),
    )
        .into_response()
}

fn set_cookie(response: &mut Response, value: &str) {
    if let Ok(value) = HeaderValue::from_str(value) {
        response.headers_mut().append(header::SET_COOKIE, value);
    }
}

/// What every answer at the public address carries: never cached, never
/// framed, no referrer.
fn public_headers(mut response: Response) -> Response {
    no_store(&mut response);
    let headers = response.headers_mut();
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        header::STRICT_TRANSPORT_SECURITY,
        HeaderValue::from_static("max-age=31536000"),
    );
    response
}

fn no_store(response: &mut Response) {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
}

pub fn router(app: Arc<App>) -> Router {
    let api = Router::new()
        .route(
            "/connections",
            get(list_connections).post(create_connection),
        )
        .route("/connections/test", post(test_connection))
        .route(
            "/connections/{id}",
            put(update_connection).delete(remove_connection),
        )
        .route("/connections/disconnect", post(disconnect_connection))
        .route("/connections/{id}/activate", post(activate_connection))
        .route("/login", post(start_login))
        .route("/login/{id}", get(login_status).delete(cancel_login))
        .route("/login/{id}/complete", post(complete_login))
        .route("/discover", get(discover_local))
        .route("/discover/{server}/start", post(start_local))
        .route("/discover/{server}/restart", post(restart_local))
        .route("/discover/{server}/connect", post(connect_local))
        .route("/update", get(update_status).post(start_update))
        .route("/host", get(host_info))
        .route(
            "/environments",
            get(list_environments).post(create_environment),
        )
        .route("/environments/free-port", get(environment_free_port))
        .route(
            "/environments/{id}",
            put(update_environment).delete(remove_environment),
        )
        .route("/environments/{id}/{action}", post(control_environment))
        .route("/shared-servers", get(list_shared_servers))
        .route("/shared-servers/items", get(shared_server_items))
        .route("/shared-servers/{id}", put(set_shared_server))
        .route("/shared-servers/{id}/sync", post(sync_shared_server))
        .route(
            "/shared-sources",
            get(list_shared_sources).post(add_shared_source),
        )
        .route(
            "/shared-sources/suggestions",
            get(shared_source_suggestions),
        )
        .route("/shared-sources/{id}", delete(remove_shared_source))
        .route("/shared-sources/{id}/sync", post(sync_shared_source))
        .route("/folders", get(list_folders))
        .route("/init", get(init_options).post(start_init))
        .route("/init/{id}", get(init_job))
        .route("/init/{id}/connect", post(connect_init))
        .route("/remote/health", get(remote_health))
        .route("/remote/info", get(remote_info))
        .route("/remote/tools/{name}", post(call_tool))
        .route("/remote/events", get(remote_events))
        .fallback(|| async {
            ApiError(
                StatusCode::NOT_FOUND,
                "not_found",
                "Unknown API route".into(),
            )
        });
    Router::new()
        .nest("/api", api)
        .fallback(static_file)
        .layer(axum::extract::DefaultBodyLimit::max(MAX_BODY))
        .layer(middleware::from_fn_with_state(app.clone(), guard))
        .with_state(app)
}

async fn static_file(State(app): State<Arc<App>>, request: Request) -> Response {
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let path = request.uri().path().trim_start_matches('/');
    // Unknown paths are client-side routes of the single-page UI.
    let (name, contents) = match app.ui.file(path).filter(|_| !path.is_empty()) {
        Some(contents) => (path, contents),
        None => match app.ui.file("index.html") {
            Some(contents) => ("index.html", contents),
            None => {
                return (StatusCode::NOT_FOUND, "ax-admin was built without its UI").into_response()
            }
        },
    };
    let kind = match std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
    {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("json") => "application/json; charset=utf-8",
        Some("webmanifest") => "application/manifest+json",
        Some("woff2") => "font/woff2",
        Some("ttf") => "font/ttf",
        Some("png") => "image/png",
        _ => "application/octet-stream",
    };
    Response::builder()
        .header(header::CONTENT_TYPE, kind)
        .header("x-content-type-options", "nosniff")
        .header(
            "content-security-policy",
            "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
        )
        .body(Body::from(contents.to_vec()))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn connection_json(connection: &SavedConnection, active: Option<&str>) -> Value {
    json!({
        "id": connection.id,
        "name": connection.name,
        "url": connection.url,
        "auth": connection.auth,
        "clientId": connection.client_id,
        "write": connection.write,
        "folder": connection.folder,
        "active": active == Some(connection.id.as_str()),
    })
}

/// Remote MCP servers running on this computer, for the connection form.
/// `saved` marks an address that already has a saved connection.
async fn discover_local(State(app): State<Arc<App>>) -> Api {
    let found = crate::discover::discover_in(app.runtime_dir.as_deref()).await;
    let saved: Vec<String> = app
        .store(|store| store.list().iter().map(|c| c.url.clone()).collect())
        .await?;
    ok(json!({
        "servers": found.iter().map(|d| json!({
            "serverId": d.server_id,
            "running": d.running,
            "name": d.name,
            "url": d.url,
            "publicUrl": d.public_url,
            "projectId": d.project_id,
            "folder": d.folder,
            "canMakeKey": d.can_make_key,
            "saved": saved.iter().any(|url| same_address(url, &d.url)),
        })).collect::<Vec<_>>(),
    }))
}

/// Starts a stopped local server with the configuration it last ran with,
/// then answers with the refreshed list.
async fn start_local(State(app): State<Arc<App>>, Path(server): Path<String>) -> Api {
    use crate::discover::{start_in, StartError};
    let Some(dir) = app.runtime_dir.clone() else {
        return Err(ApiError(
            StatusCode::NOT_FOUND,
            "unknown_server",
            StartError::Unknown.message(),
        ));
    };
    {
        let _one = app.starting.lock().await;
        match start_in(&dir, &server, &app.log_dir).await {
            Ok(()) => {}
            Err(e @ StartError::Unknown) => {
                return Err(ApiError(
                    StatusCode::NOT_FOUND,
                    "unknown_server",
                    e.message(),
                ))
            }
            Err(e @ StartError::NotStartable(_)) => {
                return Err(ApiError(StatusCode::CONFLICT, "not_startable", e.message()))
            }
            Err(e @ StartError::Failed(_)) => {
                return Err(ApiError(
                    StatusCode::BAD_GATEWAY,
                    "start_failed",
                    e.message(),
                ))
            }
        }
    }
    discover_local(State(app)).await
}

/// Restarts a running local server on the `ax` program now on disk, then
/// answers with the refreshed list.
async fn restart_local(State(app): State<Arc<App>>, Path(server): Path<String>) -> Api {
    use crate::discover::{restart_in, StartError};
    let Some(dir) = app.runtime_dir.clone() else {
        return Err(ApiError(
            StatusCode::NOT_FOUND,
            "unknown_server",
            StartError::Unknown.message(),
        ));
    };
    {
        let _one = app.starting.lock().await;
        match restart_in(&dir, &server, &app.log_dir).await {
            Ok(()) => {}
            Err(e @ StartError::Unknown) => {
                return Err(ApiError(
                    StatusCode::NOT_FOUND,
                    "unknown_server",
                    e.message(),
                ))
            }
            Err(e @ StartError::NotStartable(_)) => {
                return Err(ApiError(
                    StatusCode::CONFLICT,
                    "not_restartable",
                    e.message(),
                ))
            }
            Err(e @ StartError::Failed(_)) => {
                return Err(ApiError(
                    StatusCode::BAD_GATEWAY,
                    "restart_failed",
                    e.message(),
                ))
            }
        }
    }
    // Every client of this environment talks to a new process now.
    app.remotes.lock().await.clients.clear();
    discover_local(State(app)).await
}

/// The local server (id, name) that the active connection talks to, if the
/// connection points at an Ax server on this computer.
async fn active_local_server(app: &App) -> Option<(String, String)> {
    let active = app
        .store(|store| store.active().cloned())
        .await
        .ok()
        .flatten()
        .filter(|_| !app.is_disconnected())?;
    crate::discover::discover_in(app.runtime_dir.as_deref())
        .await
        .into_iter()
        .find(|d| d.running && same_address(&d.url, &active.url))
        .map(|d| (d.server_id, d.name))
}

#[derive(Deserialize)]
struct UpdateQuery {
    #[serde(default)]
    refresh: Option<String>,
    /// `1`: also list the ax processes the update would stop.
    #[serde(default)]
    processes: Option<String>,
}

/// Whether a newer release exists, what the update would do, and how a
/// running update goes. Never fails: offline means no update is shown.
async fn update_status(
    State(app): State<Arc<App>>,
    axum::extract::Query(query): axum::extract::Query<UpdateQuery>,
) -> Api {
    let force = query.refresh.as_deref() == Some("1");
    let server = active_local_server(&app).await;
    let with_processes = query.processes.as_deref() == Some("1");
    ok(app.updater.status(force, server, with_processes).await)
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct UpdateInput {
    /// The version the active server reports, as the page knows it.
    #[serde(default)]
    server_version: Option<String>,
}

/// Starts the update of ax and AX Admin on this computer. Only this page can
/// ask (loopback, request token); a remote server is never changed from here.
async fn start_update(State(app): State<Arc<App>>, body: axum::body::Bytes) -> Api {
    let input: UpdateInput = if body.is_empty() {
        UpdateInput::default()
    } else {
        parse(&body)?
    };
    let server = active_local_server(&app).await;
    match app
        .updater
        .start(server, input.server_version, app.runtime_dir.clone())
        .await
    {
        Ok(job) => ok(json!({ "job": job })),
        Err(message) => Err(ApiError(StatusCode::CONFLICT, "update_refused", message)),
    }
}

fn same_address(a: &str, b: &str) -> bool {
    match (project_url(a), project_url(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

async fn list_connections(State(app): State<Arc<App>>) -> Api {
    fill_folders(&app).await;
    let (connections, active) = app
        .store(|store| (store.list().to_vec(), store.active_id().map(str::to_owned)))
        .await?;
    let active = app.shown_active(active);
    ok(json!({
        "csrf": app.csrf,
        "activeId": active,
        "connections": connections.iter().map(|c| connection_json(c, active.as_deref())).collect::<Vec<_>>(),
    }))
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum AuthInput {
    ApiKey { key: String },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConnectionInput {
    /// Test or edit a saved connection with its stored credential.
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    auth: Option<AuthInput>,
}

fn parse<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, ApiError> {
    serde_json::from_slice(body).map_err(|_| bad_request("The request is not valid"))
}

fn api_key(auth: Option<AuthInput>) -> Result<String, ApiError> {
    let Some(AuthInput::ApiKey { key }) = auth else {
        return Err(bad_request("Enter the credentials for this environment"));
    };
    let key = key.trim().to_owned();
    if key.is_empty() {
        return Err(bad_request("Enter the credentials for this environment"));
    }
    if key.len() > 16384
        || key
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
    {
        return Err(bad_request("The key contains spaces or is too long"));
    }
    Ok(key)
}

fn connection_name(name: Option<String>, url: &url::Url) -> Result<String, ApiError> {
    let name = name.unwrap_or_default().trim().to_owned();
    if name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Err(bad_request("Use a name of at most 80 characters"));
    }
    Ok(if name.is_empty() {
        default_name(url)
    } else {
        name
    })
}

fn info_json(info: &RemoteInfo) -> Value {
    json!({
        "serverName": info.server_name,
        "serverVersion": info.server_version,
        // "When was this version built?": the server's stamp and this program's own.
        "serverBuild": { "program": "ax", "version": info.server_version, "commit": info.server_commit, "builtAt": info.server_built_at },
        "protocolVersion": info.protocol_version,
        "adminVersion": env!("CARGO_PKG_VERSION"),
        "adminBuild": {
            "program": "ax-admin",
            "version": env!("CARGO_PKG_VERSION"),
            "commit": env!("AX_ADMIN_BUILD_COMMIT"),
            "builtAtMs": env!("AX_ADMIN_BUILD_EPOCH").parse::<i64>().unwrap_or(0) * 1000,
        },
        "tools": info.tools,
    })
}

async fn probe(
    url: url::Url,
    tokens: Arc<dyn TokenSource>,
) -> Result<(Arc<Remote>, RemoteInfo), ApiError> {
    let remote = Arc::new(Remote::new(url, tokens)?);
    let info = remote.info().await?;
    Ok((remote, info))
}

impl App {
    /// Runs `work` on the saved connections, off the async threads.
    async fn store<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Store) -> T + Send + 'static,
    ) -> Result<T, ApiError> {
        let store = self.store.clone();
        tokio::task::spawn_blocking(move || {
            // A panic elsewhere cannot leave the store half-changed: it only
            // changes after a successful write.
            let mut guard = store.lock().unwrap_or_else(|e| e.into_inner());
            work(&mut guard)
        })
        .await
        .map_err(|_| internal("Configuration task failed"))
    }

    async fn saved(&self, id: &str) -> Result<SavedConnection, ApiError> {
        let id = id.to_owned();
        self.store(move |store| store.get(&id).cloned())
            .await?
            .ok_or_else(unknown_connection)
    }

    async fn stored_tokens(
        &self,
        connection: &SavedConnection,
    ) -> Result<Arc<dyn TokenSource>, ApiError> {
        match connection.auth {
            AuthKind::Oauth => Ok(self.logins.tokens(&connection.url)),
            AuthKind::ApiKey => {
                let secrets = self.secrets.clone();
                let id = connection.id.clone();
                let key = blocking(move || secrets.get(&id)).await?.ok_or_else(|| {
                    ApiError(
                        StatusCode::UNPROCESSABLE_ENTITY,
                        "credential_unavailable",
                        "The key for this connection is no longer in the OS credential store. Edit the connection and enter it again.".into(),
                    )
                })?;
                Ok(Arc::new(StaticToken(key)))
            }
        }
    }

    /// The client of the active connection.
    async fn active_remote(&self) -> Result<(SavedConnection, Arc<Remote>), ApiError> {
        for _ in 0..4 {
            // The counters are noted before anything is read. A change that
            // happens after this point, however quickly, makes the check at
            // the end fail, so nothing read here can be cached stale.
            let versions = self.remotes.lock().await.changes.clone();
            let connection = self
                .store(|store| store.active().cloned())
                .await?
                .filter(|_| !self.is_disconnected())
                .ok_or_else(|| {
                    ApiError(
                        StatusCode::CONFLICT,
                        "no_active_connection",
                        "Connect to an Ax environment first".into(),
                    )
                })?;
            let version = versions.get(&connection.id).copied().unwrap_or(0);
            if let Some(remote) = self.remotes.lock().await.clients.get(&connection.id) {
                return Ok((connection, remote.clone()));
            }
            // Slow: the credential store may ask the user to unlock it.
            let url = project_url(&connection.url).map_err(internal)?;
            let remote = Arc::new(Remote::new(url, self.stored_tokens(&connection).await?)?);
            let mut remotes = self.remotes.lock().await;
            if remotes.version(&connection.id) == version {
                remotes
                    .clients
                    .insert(connection.id.clone(), remote.clone());
                return Ok((connection, remote));
            }
            // The connection changed meanwhile: read it again.
        }
        Err(ApiError(
            StatusCode::CONFLICT,
            "connection_changing",
            "This connection is being changed. Try again.".into(),
        ))
    }

    /// Whether a saved connection (other than `except`) uses the sign-in for `url`.
    async fn sign_in_is_used(&self, url: &str, except: Option<&str>) -> Result<bool, ApiError> {
        let (url, except) = (url.to_owned(), except.map(str::to_owned));
        self.store(move |store| {
            store.list().iter().any(|c| {
                c.auth == AuthKind::Oauth
                    && c.url == url
                    && Some(c.id.as_str()) != except.as_deref()
            })
        })
        .await
    }

    async fn sign_in_is_open(&self, url: &str) -> bool {
        self.pending.lock().await.values().any(|p| p.url == url)
    }

    /// For the end of an attempt that stored nothing itself. Tokens are removed
    /// only when ax-admin itself left them: an earlier attempt for this address
    /// finished without being saved and was kept because this one was open.
    /// Tokens that `ax mcp remote login` stored are never touched from here.
    async fn drop_leftover_sign_in(&self, url: &str) {
        if !self.leftovers.lock().await.contains(url) || self.sign_in_is_open(url).await {
            return;
        }
        self.leftovers.lock().await.remove(url);
        if let Ok(false) = self.sign_in_is_used(url, None).await {
            if let Err(e) = self.logins.logout(url).await {
                warn("tokens of an unfinished sign-in were not removed", &e);
            }
        }
    }

    /// Forgets the tokens of a sign-in that finished and that no saved
    /// connection uses.
    async fn drop_unused_sign_in(&self, url: &str) {
        // A newer attempt for the same address may have just stored them.
        // Remember that they are ours to remove when that attempt ends.
        if self.sign_in_is_open(url).await {
            self.leftovers.lock().await.insert(url.to_owned());
            return;
        }
        // Decided here and now: nothing of this address is left for later.
        self.leftovers.lock().await.remove(url);
        match self.sign_in_is_used(url, None).await {
            Ok(true) => {}
            Ok(false) => {
                if let Err(e) = self.logins.logout(url).await {
                    warn("tokens of an unused sign-in were not removed", &e);
                }
            }
            Err(e) => warn("could not check whether a sign-in is still used", &e.2),
        }
    }
}

/// How many polls of an open sign-in fit in its lifetime.
fn polls_until_expiry(poll: Duration) -> u128 {
    LOGIN_TTL.as_millis() / poll.as_millis().max(1)
}

/// Follows one sign-in to its end. The page normally saves it within a second
/// of the browser answering. If the page is gone by then (closed, reloaded,
/// lost its connection to ax-admin), the attempt is dropped after a grace
/// period and its tokens removed, so no sign-in is left behind unseen.
fn watch_sign_in(app: Arc<App>, id: String, url: String) {
    tokio::spawn(async move {
        for _ in 0..polls_until_expiry(app.sign_in_poll) {
            // Saved or cancelled meanwhile: those paths clean up themselves.
            if !app.pending.lock().await.contains_key(&id) {
                return;
            }
            match app.logins.status(&id).await {
                Some(LoginState::Pending) => tokio::time::sleep(app.sign_in_poll).await,
                Some(LoginState::Connected) => {
                    tokio::time::sleep(app.sign_in_grace).await;
                    if app.pending.lock().await.remove(&id).is_some() {
                        app.drop_unused_sign_in(&url).await;
                    }
                    return;
                }
                Some(LoginState::Failed(_)) | None => {
                    app.pending.lock().await.remove(&id);
                    app.drop_leftover_sign_in(&url).await;
                    return;
                }
            }
        }
        app.pending.lock().await.remove(&id);
        app.drop_leftover_sign_in(&url).await;
    });
}

/// A sign-in the user gave up on may still complete in the browser. Wait for
/// its outcome and remove the tokens it stored, so nothing is left behind.
fn abandon(app: Arc<App>, id: String, url: String) {
    tokio::spawn(async move {
        for _ in 0..polls_until_expiry(app.sign_in_poll) {
            match app.logins.status(&id).await {
                Some(LoginState::Pending) => tokio::time::sleep(app.sign_in_poll).await,
                Some(LoginState::Connected) => {
                    app.drop_unused_sign_in(&url).await;
                    return;
                }
                Some(LoginState::Failed(_)) | None => return,
            }
        }
    });
}

async fn test_connection(State(app): State<Arc<App>>, body: axum::body::Bytes) -> Api {
    let input: ConnectionInput = parse(&body)?;
    let (url, tokens): (url::Url, Arc<dyn TokenSource>) = match input.id {
        // A saved credential is only ever sent to the address it was saved for.
        Some(id) => {
            if input.url.is_some() || input.auth.is_some() || input.name.is_some() {
                return Err(bad_request(
                    "A saved connection is tested as it is saved. To try another address or key, enter both.",
                ));
            }
            let saved = app.saved(&id).await?;
            let url = project_url(&saved.url).map_err(internal)?;
            (url, app.stored_tokens(&saved).await?)
        }
        None => {
            let url = project_url(input.url.as_deref().unwrap_or("")).map_err(bad_request)?;
            let key = api_key(input.auth)?;
            // The form reports the same input errors for Test as for Save.
            connection_name(input.name, &url)?;
            (url, Arc::new(StaticToken(key)))
        }
    };
    let (_, info) = probe(url, tokens).await?;
    ok(json!({"ok": true, "info": info_json(&info)}))
}

async fn create_connection(State(app): State<Arc<App>>, body: axum::body::Bytes) -> Api {
    let input: ConnectionInput = parse(&body)?;
    if input.id.is_some() {
        return Err(bad_request("A new connection has no id"));
    }
    let url = project_url(input.url.as_deref().unwrap_or("")).map_err(bad_request)?;
    let key = api_key(input.auth)?;
    let name = connection_name(input.name, &url)?;
    let folder = folder_of_url(&app, url.as_str()).await;
    save_key_connection(&app, url, key, name, folder).await
}

/// The project folder of an address served on this computer: from the
/// announcement of the server (its configuration's project root), else from a
/// local environment on that port.
async fn folder_of_url(app: &App, url: &str) -> Option<String> {
    if let Some(dir) = app.runtime_dir.clone() {
        let found = tokio::task::spawn_blocking(move || crate::discover::announced(&dir))
            .await
            .unwrap_or_default();
        if let Some(folder) = found
            .iter()
            .find(|d| same_address(&d.url, url))
            .and_then(|d| d.folder.clone())
        {
            return Some(folder);
        }
    }
    let parsed = url::Url::parse(url).ok()?;
    let local = match parsed.host() {
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        Some(url::Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
        None => false,
    };
    let port = parsed.port()?;
    if !local {
        return None;
    }
    app.environments
        .list()
        .await
        .ok()?
        .into_iter()
        .find(|e| e.port == port)
        .map(|e| e.folder.display().to_string())
}

/// Saved connections made before AX Admin kept the folder get it once it is known.
async fn fill_folders(app: &App) {
    let Ok(missing) = app
        .store(|store| {
            store
                .list()
                .iter()
                .filter(|c| c.folder.is_none())
                .map(|c| (c.id.clone(), c.url.clone()))
                .collect::<Vec<_>>()
        })
        .await
    else {
        return;
    };
    for (id, url) in missing {
        if let Some(folder) = folder_of_url(app, &url).await {
            let result = app
                .store(move |store| store.update(&id, |c| c.folder = Some(folder)))
                .await;
            if let Ok(Err(e)) = result {
                warn("the folder of a connection was not saved", &e);
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ConnectLocalInput {
    url: String,
    #[serde(default)]
    name: Option<String>,
}

/// Connects to a project of an ax served on this computer without a pasted key:
/// AX Admin adds a new admin API key to the server's configuration, restarts the
/// server so it loads the key, and saves the connection with the key and folder.
/// An address that is already saved is made the active connection instead.
async fn connect_local(
    State(app): State<Arc<App>>,
    Path(server): Path<String>,
    body: axum::body::Bytes,
) -> Api {
    use crate::discover::StartError;
    let input: ConnectLocalInput = parse(&body)?;
    let Some(dir) = app.runtime_dir.clone() else {
        return Err(ApiError(
            StatusCode::NOT_FOUND,
            "unknown_server",
            StartError::Unknown.message(),
        ));
    };
    let found = {
        let dir = dir.clone();
        tokio::task::spawn_blocking(move || crate::discover::announced(&dir))
            .await
            .unwrap_or_default()
    };
    let Some(project) = found
        .into_iter()
        .find(|d| d.server_id == server && same_address(&d.url, &input.url))
    else {
        return Err(ApiError(
            StatusCode::NOT_FOUND,
            "unknown_server",
            StartError::Unknown.message(),
        ));
    };
    let known = {
        let url = project.url.clone();
        app.store(move |store| {
            store
                .list()
                .iter()
                .find(|c| same_address(&c.url, &url))
                .map(|c| c.id.clone())
        })
        .await?
    };
    if let Some(id) = known {
        let _active = activate_connection(State(app.clone()), Path(id.clone())).await?;
        let connection = app.saved(&id).await?;
        return ok(json!({"connection": connection_json(&connection, Some(&id))}));
    }
    let map = |e: StartError| match e {
        StartError::Unknown => ApiError(StatusCode::NOT_FOUND, "unknown_server", e.message()),
        StartError::NotStartable(_) => ApiError(StatusCode::CONFLICT, "not_startable", e.message()),
        StartError::Failed(_) => ApiError(StatusCode::BAD_GATEWAY, "start_failed", e.message()),
    };
    let token = {
        let _one = app.starting.lock().await;
        let token = crate::discover::make_key(&dir, &server, &project.project_id)
            .await
            .map_err(map)?;
        crate::discover::restart_in(&dir, &server, &app.log_dir)
            .await
            .map_err(map)?;
        token
    };
    let url = project_url(&project.url).map_err(bad_request)?;
    let name = connection_name(input.name.or(Some(project.name.clone())), &url)?;
    save_key_connection(&app, url, token, name, project.folder.clone()).await
}

/// Probe `url` with `key` and save it as the active connection.
async fn save_key_connection(
    app: &Arc<App>,
    url: url::Url,
    key: String,
    name: String,
    folder: Option<String>,
) -> Api {
    // Nothing is stored until the server has accepted the address and key.
    let (remote, info) = probe(url.clone(), Arc::new(StaticToken(key.clone()))).await?;
    let connection = SavedConnection {
        id: uuid::Uuid::new_v4().to_string(),
        name,
        url: url.to_string(),
        auth: AuthKind::ApiKey,
        client_id: None,
        write: false,
        folder,
    };
    let secrets = app.secrets.clone();
    let id = connection.id.clone();
    blocking(move || secrets.set(&id, &key)).await?;
    let saved = connection.clone();
    let result = app
        .store(move |store| store.upsert(saved, true))
        .await
        .and_then(|r| r.map_err(internal));
    if result.is_ok() {
        app.set_disconnected(false);
    }
    if let Err(e) = result {
        // Without its entry the key would be unreachable: take it out again.
        let secrets = app.secrets.clone();
        let id = connection.id.clone();
        if let Err(undo) = blocking(move || secrets.delete(&id)).await {
            warn(
                "the key of a connection that could not be saved was not removed",
                &undo.2,
            );
        }
        return Err(e);
    }
    app.remotes
        .lock()
        .await
        .clients
        .insert(connection.id.clone(), remote);
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "connection": connection_json(&connection, Some(&connection.id)),
            "info": info_json(&info),
        })),
    ))
}

/// Pull the team policy of one saved connection into the cache. A failed pull
/// keeps the items of the last one that worked.
pub async fn pull_shared_server(
    app: &App,
    id: &str,
) -> Result<crate::shared_servers::Cache, String> {
    use crate::shared_servers::{items_from_answer, now_ms, Cache};
    let connection = app.saved(id).await.map_err(|e| e.2)?;
    let mut cache = app.shared_servers.cache(id).unwrap_or_default();
    cache.connection_id = connection.id.clone();
    cache.name = connection.name.clone();
    cache.url = connection.url.clone();
    let now = now_ms();
    cache.tried_at = Some(now);
    let answer: Result<Value, String> = async {
        let url = project_url(&connection.url)?;
        let tokens = app.stored_tokens(&connection).await.map_err(|e| e.2)?;
        let remote = Remote::new(url, tokens).map_err(|e| ApiError::from(e).2)?;
        remote
            .call_tool("ax_policy_index", json!({"action": "export"}))
            .await
            .map_err(|e| ApiError::from(e).2)
    }
    .await;
    match answer.and_then(|a| items_from_answer(&a)) {
        Ok((project, items)) => {
            cache.items = items;
            cache.project = project;
            cache.synced_at = Some(now);
            cache.error = None;
        }
        Err(e) => cache.error = Some(e),
    }
    let saved: Cache = cache;
    app.shared_servers.save_cache(&saved)?;
    Ok(saved)
}

/// Pull every shared server now and then (see `shared_servers::PULL_EVERY`).
pub fn spawn_shared_pulls(app: Arc<App>) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(5)).await;
        loop {
            for id in app.shared_servers.enabled_ids() {
                let _ = pull_shared_server(&app, &id).await;
            }
            tokio::time::sleep(crate::shared_servers::PULL_EVERY).await;
        }
    });
}

fn shared_server_json(app: &App, c: &SavedConnection, active: Option<&str>) -> Value {
    let cache = app.shared_servers.cache(&c.id);
    json!({
        "id": c.id,
        "name": c.name,
        "url": c.url,
        "active": active == Some(c.id.as_str()),
        "enabled": app.shared_servers.enabled(&c.id),
        "syncedAt": cache.as_ref().and_then(|x| x.synced_at),
        "triedAt": cache.as_ref().and_then(|x| x.tried_at),
        "error": cache.as_ref().and_then(|x| x.error.clone()),
        "project": cache.as_ref().and_then(|x| x.project.clone()),
        "items": cache.as_ref().map(|x| x.items.len()).unwrap_or(0),
    })
}

/// Every saved connection, with whether its team policy is pulled.
async fn list_shared_servers(State(app): State<Arc<App>>) -> Api {
    let (list, active) = app
        .store(|store| (store.list().to_vec(), store.active().map(|c| c.id.clone())))
        .await?;
    let rows: Vec<Value> = list
        .iter()
        .map(|c| shared_server_json(&app, c, active.as_deref()))
        .collect();
    ok(json!({ "servers": rows, "everyMinutes": crate::shared_servers::PULL_EVERY.as_secs() / 60 }))
}

/// The pulled items of every shared server, for the Shared overview.
async fn shared_server_items(State(app): State<Arc<App>>) -> Api {
    ok(json!({ "items": app.shared_servers.external() }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SharedServerInput {
    enabled: bool,
}

/// Turn pulling on (and pull now) or off for a saved connection.
async fn set_shared_server(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> Api {
    let input: SharedServerInput = parse(&body)?;
    let connection = app.saved(&id).await?;
    app.shared_servers
        .set_enabled(&connection.id, input.enabled)
        .map_err(internal)?;
    if input.enabled {
        let _ = pull_shared_server(&app, &connection.id).await;
    }
    let active = app
        .store(|store| store.active().map(|c| c.id.clone()))
        .await?;
    ok(shared_server_json(&app, &connection, active.as_deref()))
}

/// Pull one shared server now.
async fn sync_shared_server(State(app): State<Arc<App>>, Path(id): Path<String>) -> Api {
    let connection = app.saved(&id).await?;
    pull_shared_server(&app, &connection.id)
        .await
        .map_err(internal)?;
    let active = app
        .store(|store| store.active().map(|c| c.id.clone()))
        .await?;
    ok(shared_server_json(&app, &connection, active.as_deref()))
}

/// Run `ax policy shared …` on this computer: the global locations live in
/// the user's `~/.ax`, next to AX Admin.
async fn run_ax_shared(args: Vec<String>) -> Result<String, ApiError> {
    let program = crate::environments::ax_binary().ok_or_else(|| {
        ApiError(
            StatusCode::BAD_GATEWAY,
            "failed",
            "ax was not found beside AX Admin or on the PATH".into(),
        )
    })?;
    let out = tokio::time::timeout(
        Duration::from_secs(90),
        tokio::process::Command::new(program)
            .args(["policy", "shared"])
            .args(&args)
            .env("NO_COLOR", "1")
            .stdin(std::process::Stdio::null())
            .output(),
    )
    .await
    .map_err(|_| {
        ApiError(
            StatusCode::GATEWAY_TIMEOUT,
            "failed",
            "ax took too long".into(),
        )
    })?
    .map_err(|e| internal(e.to_string()))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let line = err
        .lines()
        .map(|l| l.trim().trim_start_matches("Error: ").trim())
        .rfind(|l| !l.is_empty())
        .unwrap_or("ax policy shared failed")
        .to_string();
    Err(ApiError(StatusCode::BAD_REQUEST, "invalid", line))
}

async fn shared_sources_list() -> Api {
    let text = run_ax_shared(vec!["list".into(), "--json".into()]).await?;
    let sources: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!([]));
    ok(json!({ "sources": sources }))
}

/// The shared global locations of this computer (`~/.ax/shared-sources.json`).
async fn list_shared_sources() -> Api {
    shared_sources_list().await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SharedSourceInput {
    location: String,
    #[serde(default)]
    name: Option<String>,
}

/// Register a folder or git address (no credentials) as a shared location.
async fn add_shared_source(body: axum::body::Bytes) -> Api {
    let input: SharedSourceInput = parse(&body)?;
    let location = input.location.trim().to_string();
    if location.is_empty() || location.starts_with('-') {
        return Err(bad_request("Give a folder or a git address"));
    }
    let mut args = vec!["add".to_string()];
    if let Some(name) = input
        .name
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
    {
        args.push("--name".into());
        args.push(name);
    }
    args.push("--".into());
    args.push(location);
    run_ax_shared(args).await?;
    shared_sources_list().await
}

fn source_id(id: &str) -> Result<String, ApiError> {
    if id.is_empty()
        || id.starts_with('-')
        || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err(bad_request("Unknown shared location"));
    }
    Ok(id.to_string())
}

/// Synced drives and folders on this computer that look like a shared location,
/// so the Sources blade can offer them instead of asking for a typed path.
/// Without `scan=true` only the drives are listed: nothing inside a drive or a
/// guarded folder is read until the user asks, so macOS never prompts unasked.
async fn shared_source_suggestions(
    axum::extract::Query(q): axum::extract::Query<SuggestionsQuery>,
) -> Api {
    let Some(home) = ax_utils::paths::home_dir() else {
        return ok(json!({ "drives": [], "folders": [], "partial": false, "scanned": false }));
    };
    let scan = q.scan;
    let found = tokio::task::spawn_blocking(move || {
        if scan {
            crate::shared_suggestions::suggest(&home)
        } else {
            crate::shared_suggestions::drives_only(&home)
        }
    })
    .await
    .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, "failed", e.to_string()))?;
    let mut answer = serde_json::to_value(found).unwrap_or(Value::Null);
    if let Some(o) = answer.as_object_mut() {
        o.insert("scanned".into(), Value::Bool(scan));
    }
    ok(answer)
}

#[derive(Deserialize, Default)]
struct SuggestionsQuery {
    #[serde(default)]
    scan: bool,
}

async fn remove_shared_source(Path(id): Path<String>) -> Api {
    run_ax_shared(vec!["remove".into(), source_id(&id)?]).await?;
    shared_sources_list().await
}

async fn sync_shared_source(Path(id): Path<String>) -> Api {
    run_ax_shared(vec!["sync".into(), source_id(&id)?]).await?;
    shared_sources_list().await
}

#[derive(Deserialize, Default)]
struct FoldersQuery {
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    hidden: bool,
}

/// The folders inside one folder of this computer (the home folder when no path is
/// given), for the folder picker of Initialize a project.
async fn list_folders(axum::extract::Query(q): axum::extract::Query<FoldersQuery>) -> Api {
    let home = ax_utils::paths::home_dir();
    let dir = match q.path.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) => crate::folders::expand(p, home.as_deref()),
        None => home.clone().unwrap_or_else(|| PathBuf::from("/")),
    };
    let hidden = q.hidden;
    let listing =
        tokio::task::spawn_blocking(move || crate::folders::list(&dir, hidden, home.as_deref()))
            .await
            .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, "failed", e.to_string()))?;
    match listing {
        Ok(l) => ok(serde_json::to_value(l).unwrap_or(Value::Null)),
        Err(e @ crate::folders::ListError::NotFound(_)) => {
            Err(ApiError(StatusCode::NOT_FOUND, "not_found", e.message()))
        }
        Err(e @ crate::folders::ListError::Denied(_)) => {
            Err(ApiError(StatusCode::FORBIDDEN, "denied", e.message()))
        }
        Err(e) => Err(bad_request(e.message())),
    }
}

/// What `ax init` can be asked for, for the form.
async fn init_options() -> Api {
    let ides: Vec<Value> = crate::init::IDES
        .iter()
        .map(|(id, label)| json!({"id": id, "label": label}))
        .collect();
    ok(json!({
        "profiles": crate::init::PROFILES,
        "modes": crate::init::MODES,
        "extras": crate::init::EXTRAS,
        "ides": ides,
        "axFound": crate::environments::ax_binary().is_some(),
    }))
}

/// Starts `ax init` (and `ax mcp remote init` when asked) for a folder here.
async fn start_init(State(app): State<Arc<App>>, body: axum::body::Bytes) -> Api {
    let input: crate::init::Request = parse(&body)?;
    let home = ax_utils::paths::home_dir();
    let plan = crate::init::plan(&input, home.as_deref()).map_err(|e| match e {
        crate::init::PlanError::Initialized(m) => {
            ApiError(StatusCode::CONFLICT, "already_initialized", m)
        }
        crate::init::PlanError::Invalid(m) => bad_request(m),
    })?;
    let program = crate::environments::ax_binary().ok_or_else(|| {
        ApiError(
            StatusCode::BAD_GATEWAY,
            "failed",
            "ax was not found beside AX Admin or on the PATH.".into(),
        )
    })?;
    let job = app.init_jobs.start(plan, program).await;
    let answer = job.lock().await.json(0);
    Ok((StatusCode::CREATED, Json(answer)))
}

#[derive(Deserialize, Default)]
struct FromQuery {
    #[serde(default)]
    from: usize,
}

async fn init_job(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    axum::extract::Query(q): axum::extract::Query<FromQuery>,
) -> Api {
    let job = app
        .init_jobs
        .get(&id)
        .await
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "unknown_job", "Unknown run".into()))?;
    let answer = job.lock().await.json(q.from);
    ok(answer)
}

#[derive(Deserialize, Default)]
struct ConnectInitInput {
    #[serde(default)]
    name: Option<String>,
}

/// After a run that wrote the serving configuration: add the folder as an
/// environment (or use the one there is), start it and connect with its key.
async fn connect_init(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> Api {
    use crate::environments as envs;
    let input: ConnectInitInput = if body.is_empty() {
        ConnectInitInput::default()
    } else {
        parse(&body)?
    };
    let job = app
        .init_jobs
        .get(&id)
        .await
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "unknown_job", "Unknown run".into()))?;
    let (folder, port, token, url) = {
        let j = job.lock().await;
        match (&j.state, j.plan.serve_port, &j.token, &j.project_url) {
            (crate::init::State::Done, Some(port), Some(token), Some(url)) => {
                (j.plan.folder.clone(), port, token.clone(), url.clone())
            }
            _ => return Err(bad_request(
                "This run did not make a key to connect with. Connect from Connections instead.",
            )),
        }
    };
    let admin_port = app.port;
    let name = input.name.filter(|n| !n.trim().is_empty());
    let env_name = name.clone();
    let target = folder.clone();
    let env = app
        .environments
        .update(move |list| {
            if let Some(found) = list.iter().find(|e| e.folder == target) {
                return Ok(found.clone());
            }
            let input = envs::Input {
                name: env_name,
                folder: target.display().to_string(),
                port,
                config: None,
            };
            let (name, folder, port, config) = envs::validate(&input, list, admin_port)?;
            let env = envs::Environment {
                id: uuid::Uuid::new_v4().simple().to_string(),
                name,
                folder,
                port,
                config,
                started: None,
            };
            list.push(env.clone());
            Ok(env)
        })
        .await
        .map_err(bad_request)?;
    {
        let lock = app.environments.lock_of(&env.id);
        let _one = lock.lock().await;
        if let Some(started) = envs::start(&env, &app.log_dir).await.map_err(env_error)? {
            let id = env.id.clone();
            app.environments
                .update(move |list| {
                    if let Some(e) = list.iter_mut().find(|e| e.id == id) {
                        e.started = Some(started);
                    }
                    Ok(())
                })
                .await
                .map_err(internal)?;
        }
    }
    // The address for the environment's own port.
    let url = url.replace(&format!(":{port}/"), &format!(":{}/", env.port));
    let url = project_url(&url).map_err(bad_request)?;
    let name = connection_name(name.or(Some(env.name.clone())), &url)?;
    let (status, Json(mut answer)) =
        save_key_connection(&app, url, token, name, Some(folder.display().to_string())).await?;
    answer["environment"] = json!(env.id);
    Ok((status, Json(answer)))
}

async fn update_connection(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> Api {
    let input: ConnectionInput = parse(&body)?;
    let saved = app.saved(&id).await?;
    let url = match input.url.as_deref() {
        Some(url) => project_url(url).map_err(bad_request)?,
        None => project_url(&saved.url).map_err(internal)?,
    };
    let url_changed = url.as_str() != saved.url;
    if saved.auth == AuthKind::Oauth && (url_changed || input.auth.is_some()) {
        return Err(bad_request(
            "A browser sign-in belongs to one address. Remove this connection and sign in to the other address.",
        ));
    }
    let new_key = match input.auth {
        Some(auth) => Some(api_key(Some(auth))?),
        None => None,
    };
    // A saved key belongs to the address it was saved for. It is never sent
    // to another address; the user enters the key for the new one.
    if url_changed && new_key.is_none() {
        return Err(bad_request("Enter the key again to use another address"));
    }
    let new_name = match input.name {
        Some(name) => Some(connection_name(Some(name), &url)?),
        None => None,
    };
    if let Some(key) = &new_key {
        probe(url.clone(), Arc::new(StaticToken(key.clone()))).await?;
    }
    // From here the key and the entry change. A client built in between is
    // not cached (see `Remotes`), and none is left over afterwards.
    app.remotes.lock().await.invalidate(&id);
    let previous_key = match &new_key {
        Some(key) => {
            let (secrets, id, key) = (app.secrets.clone(), id.clone(), key.clone());
            Some(
                blocking(move || {
                    let previous = secrets.get(&id)?;
                    secrets.set(&id, &key)?;
                    Ok(previous)
                })
                .await?,
            )
        }
        None => None,
    };
    // The edit is applied to the entry as it is now, in one step: a removal
    // that finished meanwhile is not undone by writing back an older copy.
    let (edit_id, new_url) = (id.clone(), url.to_string());
    let result = app
        .store(move |store| {
            store
                .update(&edit_id, |connection| {
                    connection.url = new_url;
                    if let Some(name) = new_name {
                        connection.name = name;
                    }
                })
                .map(|updated| updated.map(|c| (c, store.active_id().map(str::to_owned))))
        })
        .await
        .and_then(|r| r.map_err(internal))
        .and_then(|r| r.ok_or_else(unknown_connection));
    let (updated, active) = match result {
        Ok((updated, active)) => (updated, app.shown_active(active)),
        Err(e) => {
            if let Some(previous) = previous_key {
                // The entry still names the old address: put its key back. A
                // connection that is gone keeps no key at all.
                let gone = e.1 == "unknown_connection";
                let (secrets, id) = (app.secrets.clone(), id.clone());
                let undo = blocking(move || match previous {
                    Some(key) if !gone => secrets.set(&id, &key),
                    _ => secrets.delete(&id),
                })
                .await;
                if let Err(undo) = undo {
                    warn(
                        "the previous key of a connection could not be restored",
                        &undo.2,
                    );
                }
            }
            app.remotes.lock().await.invalidate(&id);
            return Err(e);
        }
    };
    app.remotes.lock().await.invalidate(&id);
    ok(json!({"connection": connection_json(&updated, active.as_deref())}))
}

async fn remove_connection(State(app): State<Arc<App>>, Path(id): Path<String>) -> Api {
    let saved = app.saved(&id).await?;
    app.remotes.lock().await.invalidate(&id);
    // The credential goes first. If the entry cannot be removed afterwards it
    // is still listed, and removing it again works.
    match saved.auth {
        AuthKind::ApiKey => {
            let (secrets, key_id) = (app.secrets.clone(), id.clone());
            blocking(move || secrets.delete(&key_id)).await?;
        }
        AuthKind::Oauth => {
            // Another saved connection may use the same sign-in.
            if !app.sign_in_is_used(&saved.url, Some(&id)).await? {
                app.logins.logout(&saved.url).await.map_err(internal)?;
            }
        }
    }
    let remove_id = id.clone();
    let active = app
        .store(move |store| {
            store
                .remove(&remove_id)
                .map(|_| store.active_id().map(str::to_owned))
        })
        .await?
        .map_err(internal)?;
    let active = app.shown_active(active);
    app.remotes.lock().await.invalidate(&id);
    ok(json!({"removed": id, "activeId": active}))
}

async fn activate_connection(State(app): State<Arc<App>>, Path(id): Path<String>) -> Api {
    let target = id.clone();
    let found = app
        .store(move |store| match store.get(&target) {
            Some(_) => store.activate(&target).map(|()| true),
            None => Ok(false),
        })
        .await?
        .map_err(internal)?;
    if !found {
        return Err(unknown_connection());
    }
    app.set_disconnected(false);
    ok(json!({"activeId": id}))
}

/// Stops using the active connection until ax-admin stops; nothing is
/// removed or written. The page shows the connect screen with the saved
/// connections until one is chosen again. The next start reconnects to the
/// connection that was active last.
async fn disconnect_connection(State(app): State<Arc<App>>) -> Api {
    app.set_disconnected(true);
    ok(json!({"activeId": null}))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LoginInput {
    #[serde(default)]
    name: Option<String>,
    url: String,
    client_id: String,
    #[serde(default)]
    write: bool,
    /// Also ask for the admin scope (the management pages).
    #[serde(default)]
    admin: bool,
}

fn unknown_sign_in() -> ApiError {
    ApiError(
        StatusCode::NOT_FOUND,
        "unknown_sign_in",
        "This sign-in is no longer active. Start again.".into(),
    )
}

async fn start_login(State(app): State<Arc<App>>, body: axum::body::Bytes) -> Api {
    let input: LoginInput = parse(&body)?;
    let url = project_url(&input.url).map_err(bad_request)?;
    let client_id = input.client_id.trim().to_owned();
    if client_id.is_empty() || client_id.len() > 512 || client_id.chars().any(char::is_control) {
        return Err(bad_request(
            "Enter the public client ID from the environment's connection details",
        ));
    }
    let name = connection_name(input.name, &url)?;
    let write = input.write || input.admin;
    let started = app
        .logins
        .start(url.to_string(), client_id.clone(), write, input.admin)
        .await
        .map_err(|e| ApiError(StatusCode::UNPROCESSABLE_ENTITY, "sign_in_failed", e))?;
    // Recorded before its watcher starts: the watcher stops as soon as it
    // does not find the attempt.
    app.pending.lock().await.insert(
        started.id.clone(),
        PendingLogin {
            name,
            url: url.to_string(),
            client_id,
            write,
        },
    );
    watch_sign_in(app.clone(), started.id.clone(), url.to_string());
    ok(json!({"id": started.id, "authorizationUrl": started.authorization_url}))
}

/// Reports where a sign-in stands. It changes nothing; `complete_login` saves.
async fn login_status(State(app): State<Arc<App>>, Path(id): Path<String>) -> Api {
    if !app.pending.lock().await.contains_key(&id) {
        return Err(unknown_sign_in());
    }
    match app.logins.status(&id).await {
        Some(LoginState::Pending) => ok(json!({"state": "pending"})),
        Some(LoginState::Connected) => ok(json!({"state": "ready"})),
        Some(LoginState::Failed(message)) => ok(json!({"state": "failed", "message": message})),
        None => ok(json!({"state": "failed", "message": "The sign-in expired. Start again."})),
    }
}

/// Saves the connection of a finished sign-in, once the server accepts its token.
async fn complete_login(State(app): State<Arc<App>>, Path(id): Path<String>) -> Api {
    let state = match app.pending.lock().await.get(&id) {
        Some(_) => app.logins.status(&id).await,
        None => return Err(unknown_sign_in()),
    };
    let failed = |message: String| ok(json!({"state": "failed", "message": message}));
    match state {
        Some(LoginState::Pending) => {
            return Err(ApiError(
                StatusCode::CONFLICT,
                "sign_in_pending",
                "The sign-in is not finished yet".into(),
            ))
        }
        Some(LoginState::Failed(message)) => {
            app.pending.lock().await.remove(&id);
            return failed(message);
        }
        None => {
            app.pending.lock().await.remove(&id);
            return failed("The sign-in expired. Start again.".into());
        }
        Some(LoginState::Connected) => {}
    }
    // Taken out first, so two requests cannot save the connection twice.
    let Some(login) = app.pending.lock().await.remove(&id) else {
        return Err(unknown_sign_in());
    };
    let folder = folder_of_url(&app, &login.url).await;
    let connection = SavedConnection {
        id: uuid::Uuid::new_v4().to_string(),
        name: login.name,
        url: login.url,
        auth: AuthKind::Oauth,
        client_id: Some(login.client_id),
        write: login.write,
        folder,
    };
    let url = project_url(&connection.url).map_err(internal)?;
    let (remote, info) = match probe(url, app.logins.tokens(&connection.url)).await {
        Ok(v) => v,
        Err(e) => {
            app.drop_unused_sign_in(&connection.url).await;
            return failed(e.2);
        }
    };
    let to_save = connection.clone();
    if let Err(e) = app
        .store(move |store| store.upsert(to_save, true))
        .await
        .and_then(|r| r.map_err(internal))
    {
        app.drop_unused_sign_in(&connection.url).await;
        return Err(e);
    }
    app.set_disconnected(false);
    app.remotes
        .lock()
        .await
        .clients
        .insert(connection.id.clone(), remote);
    app.leftovers.lock().await.remove(&connection.url);
    ok(json!({
        "state": "connected",
        "connection": connection_json(&connection, Some(&connection.id)),
        "info": info_json(&info),
    }))
}

async fn cancel_login(State(app): State<Arc<App>>, Path(id): Path<String>) -> Api {
    let Some(login) = app.pending.lock().await.remove(&id) else {
        return Err(unknown_sign_in());
    };
    if app.logins.cancel(&id).await.is_err() {
        // Too late to stop: the browser already answered and the tokens are
        // being stored. Remove them when that has happened.
        abandon(app.clone(), id, login.url);
    } else {
        app.drop_leftover_sign_in(&login.url).await;
    }
    ok(json!({"cancelled": true}))
}

/// A light check of the active environment for the page's health watch: only
/// `GET <origin>/health`, no credentials and no MCP session. `up` is true for a
/// 2xx answer.
async fn remote_health(State(app): State<Arc<App>>) -> Api {
    let connection = app
        .store(|store| store.active().cloned())
        .await?
        .filter(|_| !app.is_disconnected())
        .ok_or_else(|| {
            ApiError(
                StatusCode::CONFLICT,
                "no_active_connection",
                "Connect to an Ax environment first".into(),
            )
        })?;
    let mut url = project_url(&connection.url).map_err(internal)?;
    url.set_path("/health");
    url.set_query(None);
    url.set_fragment(None);
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| internal(e.to_string()))?;
    let (status, error) = match http.get(url).send().await {
        Ok(r) => (Some(r.status().as_u16()), None),
        Err(e) if e.is_timeout() => (None, Some("No answer in time")),
        Err(e) if e.is_connect() => (None, Some("Connection refused")),
        Err(_) => (None, Some("No HTTP answer")),
    };
    ok(json!({
        "connection": connection.id,
        "up": status.is_some_and(|s| (200..300).contains(&s)),
        "status": status,
        "error": error,
    }))
}

async fn remote_info(State(app): State<Arc<App>>) -> Api {
    let (connection, remote) = app.active_remote().await?;
    let info = remote.info().await?;
    let mut value = info_json(&info);
    value["connection"] = connection_json(&connection, Some(&connection.id));
    ok(value)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CallInput {
    /// The connection the page shows. A call for another one is refused.
    connection: String,
    #[serde(default)]
    arguments: Option<Value>,
}

#[derive(Deserialize)]
struct EventsQuery {
    connection: String,
}

/// The active environment's live changes, passed through as Server-Sent
/// Events, so the page updates the parts that changed when they change. The
/// stream ends when the environment is switched or the server goes away; the
/// page then connects again.
async fn remote_events(
    State(app): State<Arc<App>>,
    axum::extract::Query(query): axum::extract::Query<EventsQuery>,
) -> Result<Response, ApiError> {
    let (connection, remote) = app.active_remote().await?;
    if connection.id != query.connection {
        return Err(ApiError(
            StatusCode::CONFLICT,
            "connection_changed",
            format!(
                "{} is the active environment now. Reload to continue.",
                connection.name
            ),
        ));
    }
    let mut upstream = remote.events().await.map_err(ApiError::from)?;
    let body = async_stream::stream! {
        loop {
            match upstream.chunk().await {
                Ok(Some(bytes)) => yield Ok::<_, std::io::Error>(bytes),
                Ok(None) => break,
                Err(e) => {
                    yield Err(std::io::Error::other(e.to_string()));
                    break;
                }
            }
        }
    };
    Ok(Response::builder()
        .header("content-type", "text/event-stream")
        .header("cache-control", "no-cache")
        .header("x-accel-buffering", "no")
        .body(Body::from_stream(body))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()))
}

async fn call_tool(
    State(app): State<Arc<App>>,
    Path(name): Path<String>,
    body: axum::body::Bytes,
) -> Api {
    let input: CallInput = parse(&body)?;
    let arguments = input.arguments.unwrap_or_else(|| json!({}));
    if !arguments.is_object() {
        return Err(bad_request("Tool arguments must be an object"));
    }
    let (connection, remote) = app.active_remote().await?;
    // Another window may have switched environments since this page loaded.
    if connection.id != input.connection {
        return Err(ApiError(
            StatusCode::CONFLICT,
            "connection_changed",
            format!(
                "{} is the active environment now. Reload to continue.",
                connection.name
            ),
        ));
    }
    // Diagnostics name the tool and the outcome, never arguments or answers.
    let started = std::time::Instant::now();
    let result = match remote.call_tool(&name, arguments).await {
        Ok(result) => {
            tracing::debug!(tool = %name, ms = started.elapsed().as_millis() as u64, "tool call");
            result
        }
        Err(e) => {
            tracing::warn!(tool = %name, code = e.code(), "tool call failed");
            return Err(e.into());
        }
    };
    let text = result
        .get("content")
        .and_then(Value::as_array)
        .map(|parts| {
            parts
                .iter()
                .filter_map(|part| part.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    ok(json!({
        "text": text,
        "structuredContent": result.get("structuredContent").cloned().unwrap_or(Value::Null),
        "isError": result.get("isError").and_then(Value::as_bool).unwrap_or(false),
    }))
}

// ------------------------------------------------------- environments ----

/// This computer, so the page writes commands for its shell.
async fn host_info(State(app): State<Arc<App>>) -> Api {
    let mut host = serde_json::to_value(crate::environments::host()).unwrap_or(Value::Null);
    host["adminPort"] = json!(app.port);
    ok(host)
}

fn url_port(url: &str) -> Option<u16> {
    let url = url::Url::parse(url).ok()?;
    let loopback = match url.host()? {
        url::Host::Domain(d) => d.eq_ignore_ascii_case("localhost"),
        url::Host::Ipv4(ip) => ip.is_loopback(),
        url::Host::Ipv6(ip) => ip.is_loopback(),
    };
    loopback.then(|| url.port_or_known_default()).flatten()
}

fn env_error(e: crate::environments::ControlError) -> ApiError {
    use crate::environments::ControlError as E;
    let message = e.message().to_owned();
    match e {
        E::Managed(_) => ApiError(StatusCode::CONFLICT, "managed", message),
        E::NeedsConfirm(_) => ApiError(StatusCode::CONFLICT, "needs_confirm", message),
        E::Refused(_) => ApiError(StatusCode::CONFLICT, "refused", message),
        E::Failed(_) => ApiError(StatusCode::BAD_GATEWAY, "failed", message),
    }
}

/// The saved environments with what runs on their ports, the other ax servers
/// that announce themselves on this computer, and a free port to suggest.
async fn list_environments(State(app): State<Arc<App>>) -> Api {
    use crate::environments as envs;
    let list = app.environments.list().await.map_err(internal)?;
    let (connections, active) = app
        .store(|store| (store.list().to_vec(), store.active_id().map(str::to_owned)))
        .await?;
    let active = app.shown_active(active);
    let found = crate::discover::discover_in(app.runtime_dir.as_deref()).await;
    let links = |port: u16| {
        let conns: Vec<Value> = connections
            .iter()
            .filter(|c| url_port(&c.url) == Some(port))
            .map(|c| json!({"id": c.id, "name": c.name, "url": c.url, "active": active.as_deref() == Some(c.id.as_str())}))
            .collect();
        let projects: Vec<Value> = found
            .iter()
            .filter(|d| url_port(&d.url) == Some(port))
            .map(|d| json!({"name": d.name, "url": d.url, "projectId": d.project_id}))
            .collect();
        (conns, projects)
    };
    let statuses = futures_join(list.iter().map(|e| {
        let env = e.clone();
        let app = app.clone();
        async move { envs::status(env.port, Some(&env), &app.environments.versions).await }
    }))
    .await;
    // The ax `ax init` would run with: a project it was not run in yet is due.
    let installed = match envs::ax_binary() {
        Some(program) => app.environments.versions.get(&program).await,
        None => None,
    };
    let init_due = |folder: &std::path::Path| {
        ax_utils::init_stamp::due(folder, installed.as_deref()?).map(|due| due.json())
    };
    let mut rows = Vec::new();
    for (env, status) in list.iter().zip(statuses) {
        let (conns, projects) = links(env.port);
        rows.push(json!({
            "id": env.id,
            "name": env.name,
            "folder": env.folder,
            "port": env.port,
            "config": env.config,
            "configExists": env.config.is_file(),
            "folderExists": env.folder.is_dir(),
            "initialized": env.folder.join(".ax").join("ax.db").is_file(),
            "initDue": init_due(&env.folder),
            "status": status,
            "connections": conns,
            "projects": projects,
        }));
    }
    // Servers that announce themselves and are not in the list.
    let mut other_ports: Vec<u16> = found
        .iter()
        .filter_map(|d| url_port(&d.url))
        .filter(|p| !list.iter().any(|e| e.port == *p))
        .collect();
    other_ports.sort_unstable();
    other_ports.dedup();
    let other_status = futures_join(other_ports.iter().map(|port| {
        let (app, port) = (app.clone(), *port);
        async move { envs::status(port, None, &app.environments.versions).await }
    }))
    .await;
    let mut others = Vec::new();
    for (port, status) in other_ports.into_iter().zip(other_status) {
        let (conns, projects) = links(port);
        let name = found
            .iter()
            .find(|d| url_port(&d.url) == Some(port))
            .map(|d| d.name.clone())
            .unwrap_or_default();
        others.push(json!({
            "port": port,
            "name": name,
            "folder": status.cwd,
            "initDue": status.cwd.as_deref().and_then(|cwd| init_due(std::path::Path::new(cwd))),
            "config": status.config,
            "status": status,
            "connections": conns,
            "projects": projects,
        }));
    }
    let taken: Vec<u16> = list.iter().map(|e| e.port).chain([app.port]).collect();
    ok(json!({
        "host": crate::environments::host(),
        "file": app.environments.file(),
        "environments": rows,
        "found": others,
        "suggestedPort": envs::free_port(7200, &taken),
    }))
}

/// Runs the futures at the same time, keeping their order.
async fn futures_join<F: std::future::Future + Send + 'static>(
    items: impl Iterator<Item = F>,
) -> Vec<F::Output>
where
    F::Output: Send + Default + 'static,
{
    let handles: Vec<_> = items.map(tokio::spawn).collect();
    let mut out = Vec::with_capacity(handles.len());
    for h in handles {
        out.push(h.await.unwrap_or_default());
    }
    out
}

async fn environment_free_port(State(app): State<Arc<App>>) -> Api {
    let list = app.environments.list().await.map_err(internal)?;
    let taken: Vec<u16> = list.iter().map(|e| e.port).chain([app.port]).collect();
    ok(json!({ "port": crate::environments::free_port(7200, &taken) }))
}

async fn create_environment(State(app): State<Arc<App>>, body: axum::body::Bytes) -> Api {
    let input: crate::environments::Input = parse(&body)?;
    let admin_port = app.port;
    let env = app
        .environments
        .update(move |list| {
            let (name, folder, port, config) =
                crate::environments::validate(&input, list, admin_port)?;
            let env = crate::environments::Environment {
                id: uuid::Uuid::new_v4().simple().to_string(),
                name,
                folder,
                port,
                config,
                started: None,
            };
            list.push(env.clone());
            Ok(env)
        })
        .await
        .map_err(bad_request)?;
    ok(json!({ "id": env.id }))
}

async fn update_environment(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> Api {
    let input: crate::environments::Input = parse(&body)?;
    let admin_port = app.port;
    app.environments
        .update(move |list| {
            let at = list
                .iter()
                .position(|e| e.id == id)
                .ok_or_else(|| "Unknown environment".to_string())?;
            let others: Vec<_> = list.iter().filter(|e| e.id != id).cloned().collect();
            let (name, folder, port, config) =
                crate::environments::validate(&input, &others, admin_port)?;
            let e = &mut list[at];
            if e.port != port || e.folder != folder || e.config != config {
                // What runs now keeps its record only for the old address.
                if e.port != port {
                    e.started = None;
                }
            }
            e.name = name;
            e.folder = folder;
            e.port = port;
            e.config = config;
            Ok(())
        })
        .await
        .map_err(bad_request)?;
    ok(json!({}))
}

/// Removes an environment from the list. What runs keeps running.
async fn remove_environment(State(app): State<Arc<App>>, Path(id): Path<String>) -> Api {
    app.environments
        .update(move |list| {
            let before = list.len();
            list.retain(|e| e.id != id);
            if list.len() == before {
                return Err("Unknown environment".to_string());
            }
            Ok(())
        })
        .await
        .map_err(|e| ApiError(StatusCode::NOT_FOUND, "unknown_environment", e))?;
    ok(json!({}))
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct ControlInput {
    /// The user confirmed stopping a process AX Admin did not start.
    #[serde(default)]
    confirm: bool,
}

/// Starts, stops or restarts an environment. Loopback and the request token
/// only (see `guard`), like every other change.
async fn control_environment(
    State(app): State<Arc<App>>,
    Path((id, action)): Path<(String, String)>,
    body: axum::body::Bytes,
) -> Api {
    use crate::environments as envs;
    let input: ControlInput = if body.is_empty() {
        ControlInput::default()
    } else {
        parse(&body)?
    };
    let lock = app.environments.lock_of(&id);
    let _one = lock.lock().await;
    let env = app
        .environments
        .list()
        .await
        .map_err(internal)?
        .into_iter()
        .find(|e| e.id == id)
        .ok_or_else(|| {
            ApiError(
                StatusCode::NOT_FOUND,
                "unknown_environment",
                "Unknown environment".into(),
            )
        })?;
    let record = |started: Option<envs::Started>| {
        let id = id.clone();
        let app = app.clone();
        async move {
            app.environments
                .update(move |list| {
                    if let Some(e) = list.iter_mut().find(|e| e.id == id) {
                        e.started = started;
                    }
                    Ok(())
                })
                .await
                .map_err(internal)
        }
    };
    match action.as_str() {
        "start" => {
            if let Some(started) = envs::start(&env, &app.log_dir).await.map_err(env_error)? {
                record(Some(started)).await?;
            }
        }
        "stop" => {
            envs::stop(&env, input.confirm).await.map_err(env_error)?;
            record(None).await?;
        }
        "restart" => {
            envs::stop(&env, input.confirm).await.map_err(env_error)?;
            record(None).await?;
            let mut stopped = env.clone();
            stopped.started = None;
            if let Some(started) = envs::start(&stopped, &app.log_dir)
                .await
                .map_err(env_error)?
            {
                record(Some(started)).await?;
            }
        }
        _ => {
            return Err(ApiError(
                StatusCode::NOT_FOUND,
                "not_found",
                "Unknown API route".into(),
            ))
        }
    }
    // Clients of this address talk to a new process now.
    app.remotes.lock().await.clients.clear();
    ok(json!({}))
}

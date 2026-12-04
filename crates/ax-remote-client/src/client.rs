use crate::{
    credentials::{self, Connection, Tokens},
    https_url,
};
use axum::{
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::get,
    Router,
};
use oauth2::{CsrfToken, PkceCodeChallenge};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
    time::Duration,
};
use subtle::ConstantTimeEq;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    sync::{oneshot, Mutex},
};
use url::Url;

#[derive(Clone, Serialize)]
pub struct LoginStatus {
    pub id: String,
    pub state: String,
    pub message: Option<String>,
}
#[derive(Serialize)]
pub struct LoginStart {
    pub id: String,
    pub authorization_url: String,
}
struct Attempt {
    status: LoginStatus,
    started: std::time::Instant,
    /// When the sign-in connected or failed; `None` while it is pending.
    finished: Option<std::time::Instant>,
    cancel: CallbackSender,
}

/// At most this many sign-ins may be pending at once.
const MAX_PENDING_ATTEMPTS: usize = 16;
/// How long the outcome of a finished sign-in stays readable.
const FINISHED_RETENTION: Duration = Duration::from_secs(120);

impl Attempt {
    fn pending(id: &str, cancel: CallbackSender) -> Self {
        Attempt {
            status: LoginStatus {
                id: id.to_string(),
                state: "pending".into(),
                message: None,
            },
            started: std::time::Instant::now(),
            finished: None,
            cancel,
        }
    }

    /// Records the outcome of the sign-in.
    fn finish(&mut self, result: Result<(), String>) {
        self.status.state = if result.is_ok() {
            "connected"
        } else {
            "failed"
        }
        .into();
        self.status.message = result.err();
        self.finished = Some(std::time::Instant::now());
    }
}

/// Adds `attempt` under `id` after dropping old entries, unless too many
/// sign-ins are pending.
fn admit(all: &mut HashMap<String, Attempt>, id: String, attempt: Attempt) -> Result<(), String> {
    all.retain(|_, a| match a.finished {
        Some(finished) => finished.elapsed() < FINISHED_RETENTION,
        None => a.started.elapsed() < Duration::from_secs(900),
    });
    let pending = all.values().filter(|a| a.finished.is_none()).count();
    if pending >= MAX_PENDING_ATTEMPTS {
        return Err("Too many pending sign-ins; wait for a previous attempt to finish".into());
    }
    all.insert(id, attempt);
    Ok(())
}
fn attempts() -> &'static Mutex<HashMap<String, Attempt>> {
    static ATTEMPTS: OnceLock<Mutex<HashMap<String, Attempt>>> = OnceLock::new();
    ATTEMPTS.get_or_init(|| Mutex::new(HashMap::new()))
}
fn http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|_| "Cannot initialize HTTP client".into())
}

#[derive(Deserialize)]
struct ResourceMetadata {
    resource: String,
    authorization_servers: Vec<String>,
}
#[derive(Deserialize)]
struct OAuthMetadata {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    revocation_endpoint: Option<String>,
    #[serde(default)]
    code_challenge_methods_supported: Vec<String>,
    #[serde(default)]
    authorization_response_iss_parameter_supported: bool,
}

async fn bounded_json<T: serde::de::DeserializeOwned>(
    response: reqwest::Response,
) -> Result<T, String> {
    bounded_json_limit(response, 128 * 1024, "OAuth").await
}

/// The JSON body of a 2xx `response`, read up to `limit` bytes. `what` names
/// the service in the error messages ("OAuth", "Remote MCP").
async fn bounded_json_limit<T: serde::de::DeserializeOwned>(
    response: reqwest::Response,
    limit: usize,
    what: &str,
) -> Result<T, String> {
    let bytes = bounded_body(response, limit, what).await?;
    serde_json::from_slice(&bytes).map_err(|_| format!("Invalid {what} response"))
}

/// The body of a 2xx `response`, read up to `limit` bytes.
async fn bounded_body(
    response: reqwest::Response,
    limit: usize,
    what: &str,
) -> Result<Vec<u8>, String> {
    let mut response = response
        .error_for_status()
        .map_err(|_| format!("{what} service returned an error"))?;
    if response.content_length().is_some_and(|n| n > limit as u64) {
        return Err(format!("{what} response is too large"));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| format!("Cannot read {what} response"))?
    {
        if chunk.len() > limit.saturating_sub(bytes.len()) {
            return Err(format!("{what} response is too large"));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// The JSON-RPC message of an MCP reply. The server may answer with one JSON
/// document or, as the Streamable HTTP transport allows, with a
/// `text/event-stream` whose `data:` lines carry the message. `id` is the id
/// of the request this replies to.
///
/// An event stream is read one chunk at a time and the reply is returned as
/// soon as the event that holds it is complete: a server may keep the stream
/// open after the response (keep-alives, later notifications), so waiting for
/// the end would run into the request timeout. `limit` counts every byte
/// read from the stream so far.
async fn mcp_reply(
    response: reqwest::Response,
    limit: usize,
    id: Option<&Value>,
) -> Result<Value, String> {
    let invalid = || "Invalid Remote MCP response".to_string();
    let event_stream = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|h| h.to_str().ok())
        .is_some_and(|t| t.trim_start().starts_with("text/event-stream"));
    if !event_stream {
        let bytes = bounded_body(response, limit, "Remote MCP").await?;
        return serde_json::from_slice(&bytes).map_err(|_| invalid());
    }
    let mut response = response
        .error_for_status()
        .map_err(|_| "Remote MCP service returned an error".to_string())?;
    if response.content_length().is_some_and(|n| n > limit as u64) {
        return Err("Remote MCP response is too large".into());
    }
    let mut stream = EventStream::default();
    let mut read = 0usize;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Cannot read Remote MCP response".to_string())?
    {
        if chunk.len() > limit.saturating_sub(read) {
            return Err("Remote MCP response is too large".into());
        }
        read += chunk.len();
        if let Some(reply) = stream
            .push(&chunk)
            .iter()
            .find_map(|data| reply_in_event(data, id))
        {
            return Ok(reply);
        }
    }
    stream
        .finish()
        .iter()
        .find_map(|data| reply_in_event(data, id))
        .ok_or_else(invalid)
}

/// An incremental `text/event-stream` parser. Lines end with `\r\n`, `\n` or
/// a bare `\r`, as the SSE format allows; a blank line ends an event. Only
/// the `data` field matters here.
#[derive(Default)]
struct EventStream {
    /// Bytes after the last complete line.
    pending: Vec<u8>,
    /// The data of the event being read; `None` until its first `data` line.
    data: Option<String>,
}

impl EventStream {
    /// Adds `bytes` and returns the data of every event they complete.
    fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        self.pending.extend_from_slice(bytes);
        let mut events = Vec::new();
        let mut start = 0;
        let mut i = 0;
        while i < self.pending.len() {
            let byte = self.pending[i];
            if byte != b'\n' && byte != b'\r' {
                i += 1;
                continue;
            }
            // A `\r` at the end may be the first half of a `\r\n` that the
            // next chunk completes.
            if byte == b'\r' && i + 1 == self.pending.len() {
                break;
            }
            let line = String::from_utf8_lossy(&self.pending[start..i]).into_owned();
            self.line(&line, &mut events);
            i += if byte == b'\r' && self.pending[i + 1] == b'\n' {
                2
            } else {
                1
            };
            start = i;
        }
        self.pending.drain(..start);
        events
    }

    /// Ends the stream and returns the data of the events still open.
    fn finish(&mut self) -> Vec<String> {
        let mut events = Vec::new();
        let rest = std::mem::take(&mut self.pending);
        let rest = rest.strip_suffix(b"\r").unwrap_or(&rest);
        if !rest.is_empty() {
            self.line(&String::from_utf8_lossy(rest), &mut events);
        }
        events.extend(self.data.take());
        events
    }

    fn line(&mut self, line: &str, events: &mut Vec<String>) {
        if line.is_empty() {
            events.extend(self.data.take());
            return;
        }
        let (field, value) = match line.split_once(':') {
            Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
            None => (line, ""),
        };
        if field != "data" {
            return;
        }
        match &mut self.data {
            Some(data) => {
                data.push('\n');
                data.push_str(value);
            }
            None => self.data = Some(value.to_owned()),
        }
    }
}

/// The reply in one event's `data` to the request with `id` (to any request
/// when `id` is `None`): a response (has `result` or `error`) with that id,
/// or an error with id `null`, which a server sends when it cannot tell the
/// request id (a parse error, an invalid request). That error is given the
/// request's id so the IDE can match it. Notifications, server-to-client
/// requests and responses to other requests give `None`.
fn reply_in_event(data: &str, id: Option<&Value>) -> Option<Value> {
    let mut value: Value = serde_json::from_str(data).ok()?;
    if value.get("result").is_none() && value.get("error").is_none() {
        return None;
    }
    let Some(id) = id else {
        return Some(value);
    };
    if value.get("id") == Some(id) {
        return Some(value);
    }
    if value.get("error").is_some() && value.get("id") == Some(&Value::Null) {
        value["id"] = id.clone();
        return Some(value);
    }
    None
}

/// The reply to the request with `id` in a complete event stream `text`.
#[cfg(test)]
fn event_stream_message(text: &str, id: Option<&Value>) -> Option<Value> {
    let mut stream = EventStream::default();
    let mut events = stream.push(text.as_bytes());
    events.extend(stream.finish());
    events.iter().find_map(|data| reply_in_event(data, id))
}

async fn discover(url: &str) -> Result<(ResourceMetadata, OAuthMetadata), String> {
    discover_with(&http_client()?, url, https_url).await
}

/// `discover` with the HTTP client and the URL check (`https_url` outside tests)
/// passed in.
async fn discover_with(
    client: &reqwest::Client,
    url: &str,
    https_url: fn(&str) -> Result<Url, String>,
) -> Result<(ResourceMetadata, OAuthMetadata), String> {
    let project_url = https_url(url)?;
    if !project_url.path().starts_with("/projects/") || !project_url.path().ends_with("/mcp") {
        return Err("Use the server's /projects/PROJECT/mcp URL".into());
    }
    let origin = project_url.origin().ascii_serialization();
    let resource: ResourceMetadata = bounded_json(
        client
            .get(format!("{origin}/.well-known/oauth-protected-resource"))
            .send()
            .await
            .map_err(|_| "Cannot discover remote MCP server")?,
    )
    .await?;
    if resource.resource != origin {
        return Err("Remote resource does not match server origin".into());
    }
    let issuer = resource
        .authorization_servers
        .first()
        .ok_or("No OAuth issuer advertised")?;
    let issuer_url = https_url(issuer)?;
    let discovery = format!(
        "{}/.well-known/oauth-authorization-server{}",
        issuer_url.origin().ascii_serialization(),
        issuer_url.path().trim_end_matches('/')
    );
    let response = client
        .get(discovery)
        .send()
        .await
        .map_err(|_| "Cannot discover OAuth issuer")?;
    let metadata: OAuthMetadata = if response.status() == reqwest::StatusCode::NOT_FOUND {
        bounded_json(
            client
                .get(format!(
                    "{}/.well-known/openid-configuration",
                    issuer.trim_end_matches('/')
                ))
                .send()
                .await
                .map_err(|_| "Cannot discover OAuth issuer")?,
        )
        .await?
    } else {
        bounded_json(response).await?
    };
    if &metadata.issuer != issuer {
        return Err("OAuth issuer metadata does not match the advertised issuer".into());
    }
    https_url(&metadata.authorization_endpoint)?;
    https_url(&metadata.token_endpoint)?;
    if let Some(endpoint) = &metadata.revocation_endpoint {
        https_url(endpoint)?;
    }
    if !metadata
        .code_challenge_methods_supported
        .iter()
        .any(|s| s == "S256")
    {
        return Err("OAuth provider must support PKCE S256".into());
    }
    Ok((resource, metadata))
}

type CallbackSender = Arc<Mutex<Option<oneshot::Sender<Result<String, String>>>>>;

#[derive(Clone)]
struct CallbackState {
    expected_state: String,
    issuer: String,
    require_issuer: bool,
    port: u16,
    sender: CallbackSender,
}

fn same_secret(a: &str, b: &str) -> bool {
    bool::from(
        Sha256::digest(a.as_bytes())
            .as_slice()
            .ct_eq(Sha256::digest(b.as_bytes()).as_slice()),
    )
}

async fn callback(
    State(state): State<CallbackState>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    if headers.get("host").and_then(|h| h.to_str().ok())
        != Some(format!("127.0.0.1:{}", state.port).as_str())
    {
        return (StatusCode::FORBIDDEN, "Invalid callback host");
    }
    if !query
        .get("state")
        .is_some_and(|value| same_secret(value, &state.expected_state))
    {
        return (
            StatusCode::BAD_REQUEST,
            "Invalid OAuth state; return to Ax and try again",
        );
    }
    let denied = query.contains_key("error");
    // A wrong `iss` is always refused. A missing one is refused only on a
    // reply that carries a code: a denial accepts no code, so completing it
    // does not weaken the mix-up defense, and it ends the attempt at once
    // instead of leaving it pending until the timeout.
    let issuer_ok = match query.get("iss") {
        Some(issuer) => issuer == &state.issuer,
        None => denied || !state.require_issuer,
    };
    if !issuer_ok {
        return (
            StatusCode::BAD_REQUEST,
            "Invalid OAuth issuer; return to Ax",
        );
    }
    let result = if denied {
        Err("Sign-in cancelled or denied by the OAuth provider".into())
    } else {
        query
            .get("code")
            .filter(|c| !c.is_empty())
            .cloned()
            .ok_or_else(|| "OAuth callback has no authorization code".into())
    };
    let Some(sender) = state.sender.lock().await.take() else {
        return (
            StatusCode::BAD_REQUEST,
            "This sign-in has already completed",
        );
    };
    let _ = sender.send(result);
    (
        StatusCode::OK,
        "Authorization received. Return to Ax to see whether the connection completed.",
    )
}

pub async fn start_login(
    url: String,
    client_id: String,
    write: bool,
) -> Result<LoginStart, String> {
    start_login_scoped(url, client_id, write, false).await
}

/// The scope string of a sign-in. `ax:admin` is requested only on demand: an
/// authorization server that does not issue it rejects the whole request.
pub fn login_scope(write: bool, admin: bool) -> String {
    let mut scope = String::from("ax:context");
    if write || admin {
        scope.push_str(" ax:write");
    }
    if admin {
        scope.push_str(" ax:admin");
    }
    scope.push_str(" offline_access");
    scope
}

/// Like `start_login`, optionally also asking for the admin scope (which needs
/// write access and an admin grant on the server).
pub async fn start_login_scoped(
    url: String,
    client_id: String,
    write: bool,
    admin: bool,
) -> Result<LoginStart, String> {
    start_login_as(url, client_id, write, admin, credentials::USER_AX).await
}

/// Like `start_login_scoped`, recording `user` as a user of the stored
/// sign-in so that [`release`] by another user leaves it in place.
pub async fn start_login_as(
    url: String,
    client_id: String,
    write: bool,
    admin: bool,
    user: &'static str,
) -> Result<LoginStart, String> {
    let scope = login_scope(write, admin);
    if client_id.trim().is_empty() || client_id.len() > 2048 {
        return Err("A registered native OAuth client ID is required".into());
    }
    let (resource, metadata) = discover(&url).await?;
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|_| "Cannot bind OAuth callback listener")?;
    let port = listener
        .local_addr()
        .map_err(|_| "Cannot resolve callback port")?
        .port();
    let redirect = format!("http://127.0.0.1:{port}/callback");
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let csrf = CsrfToken::new_random();
    let (sender, receiver) = oneshot::channel();
    let state = CallbackState {
        expected_state: csrf.secret().clone(),
        issuer: metadata.issuer.clone(),
        require_issuer: metadata.authorization_response_iss_parameter_supported,
        port,
        sender: Arc::new(Mutex::new(Some(sender))),
    };
    let mut authorization = Url::parse(&metadata.authorization_endpoint)
        .map_err(|_| "Invalid authorization endpoint")?;
    authorization.query_pairs_mut().extend_pairs([
        ("response_type", "code"),
        ("client_id", &client_id),
        ("redirect_uri", &redirect),
        ("state", csrf.secret()),
        ("code_challenge", challenge.as_str()),
        ("code_challenge_method", "S256"),
        ("resource", &resource.resource),
        ("scope", scope.as_str()),
    ]);
    let id = uuid::Uuid::new_v4().to_string();
    admit(
        &mut *attempts().lock().await,
        id.clone(),
        Attempt::pending(&id, state.sender.clone()),
    )?;
    let callback_task = tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            Router::new()
                .route("/callback", get(callback))
                .with_state(state),
        )
        .await;
    });
    let task_id = id.clone();
    tokio::spawn(async move {
        let result = async {
            let code = tokio::time::timeout(Duration::from_secs(300), receiver)
                .await
                .map_err(|_| "Sign-in timed out")?
                .map_err(|_| "Sign-in stopped")??;
            let client = http_client()?;
            let (connection, tokens) = exchange_login(
                &client,
                url,
                client_id,
                (resource, metadata),
                &code,
                &redirect,
                verifier.secret(),
            )
            .await?;
            let connection = credentials::Connection {
                users: vec![user.to_string()],
                ..connection
            };
            tokio::task::spawn_blocking(move || credentials::save(connection, &tokens))
                .await
                .map_err(|_| "Credential storage task failed")??;
            Ok::<(), String>(())
        }
        .await;
        callback_task.abort();
        if let Some(attempt) = attempts().lock().await.get_mut(&task_id) {
            attempt.finish(result);
        }
    });
    Ok(LoginStart {
        id,
        authorization_url: authorization.to_string(),
    })
}

/// Exchange only with the discovered issuer and verify real project access before
/// handing credentials to storage. Transport is injectable for local issuer tests.
async fn exchange_login(
    client: &reqwest::Client,
    url: String,
    client_id: String,
    discovery: (ResourceMetadata, OAuthMetadata),
    code: &str,
    redirect: &str,
    verifier: &str,
) -> Result<(Connection, Tokens), String> {
    let (resource, metadata) = discovery;
    let response = client
        .post(&metadata.token_endpoint)
        .form(&[
            ("grant_type", "authorization_code"),
            ("client_id", &client_id),
            ("code", code),
            ("redirect_uri", redirect),
            ("code_verifier", verifier),
            ("resource", &resource.resource),
        ])
        .send()
        .await
        .map_err(|_| "Cannot exchange authorization code")?;
    let token: TokenResponse = bounded_json(response).await?;
    token.validate()?;
    verify_connection(client, &url, &token.access_token)
        .await
        .map_err(Verify::into_message)?;
    Ok((
        Connection {
            url,
            client_id,
            issuer: metadata.issuer,
            resource: resource.resource,
            token_endpoint: metadata.token_endpoint,
            revocation_endpoint: metadata.revocation_endpoint,
            expires_at: credentials::now() + token.expires_in,
            users: Vec::new(),
        },
        Tokens {
            access_token: token.access_token,
            refresh_token: token.refresh_token,
        },
    ))
}

async fn exchange_refresh(
    client: &reqwest::Client,
    connection: Connection,
    refresh: String,
) -> Result<(Connection, Tokens), String> {
    let response = client
        .post(&connection.token_endpoint)
        .form(&[
            ("grant_type", "refresh_token"),
            ("client_id", &connection.client_id),
            ("refresh_token", &refresh),
            ("resource", &connection.resource),
        ])
        .send()
        .await
        .map_err(|_| "Cannot refresh remote credentials")?;
    let response: TokenResponse = bounded_json(response).await?;
    response.validate()?;
    Ok((
        Connection {
            expires_at: credentials::now() + response.expires_in,
            ..connection
        },
        Tokens {
            access_token: response.access_token,
            refresh_token: Some(response.refresh_token.unwrap_or(refresh)),
        },
    ))
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    token_type: String,
    expires_in: u64,
}
impl TokenResponse {
    fn validate(&self) -> Result<(), String> {
        if self.access_token.is_empty()
            || !self.token_type.eq_ignore_ascii_case("bearer")
            || self.expires_in == 0
            || self.expires_in > 86400
        {
            Err("Provider did not issue a short-lived Bearer access token".into())
        } else {
            Ok(())
        }
    }
}

/// Why a token could not be shown to reach the project.
#[derive(Debug)]
enum Verify {
    /// The server answered 401 or 403: this account has no access.
    Denied,
    /// The server could not answer now (transport error, 5xx, 429, a bad reply).
    Unavailable(String),
}

impl Verify {
    fn into_message(self) -> String {
        match self {
            Verify::Denied => {
                "OAuth succeeded but this account cannot access the selected Ax project".into()
            }
            Verify::Unavailable(message) => message,
        }
    }
}

async fn verify_connection(client: &reqwest::Client, url: &str, token: &str) -> Result<(), Verify> {
    let response = client.post(url).bearer_auth(token).header("accept", "application/json, text/event-stream")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":crate::mcp_versions::LATEST_LEGACY,"capabilities":{},"clientInfo":{"name":"ax-login","version":env!("CARGO_PKG_VERSION")}}}))
        .send().await.map_err(|_| Verify::Unavailable("Cannot verify authenticated MCP access".into()))?;
    let status = response.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(Verify::Denied);
    }
    if !status.is_success() {
        return Err(Verify::Unavailable(format!(
            "Cannot verify MCP access: the server returned HTTP {}",
            status.as_u16()
        )));
    }
    let session = response
        .headers()
        .get("mcp-session-id")
        .and_then(|h| h.to_str().ok())
        .map(str::to_owned);
    let value = mcp_reply(response, 128 * 1024, Some(&json!(1)))
        .await
        .map_err(Verify::Unavailable)?;
    if value.get("result").is_none() {
        return Err(Verify::Unavailable(
            "Remote MCP initialization failed".into(),
        ));
    }
    if let Some(session) = session {
        let _ = client
            .delete(url)
            .bearer_auth(token)
            .header("mcp-session-id", session)
            .send()
            .await;
    }
    Ok(())
}

pub async fn login_status(id: &str) -> Option<LoginStatus> {
    attempts().lock().await.get(id).map(|a| a.status.clone())
}

/// Cancel a pending browser login without waiting for its timeout.
pub async fn cancel_login(id: &str) -> Result<(), String> {
    let cancel = attempts()
        .lock()
        .await
        .get(id)
        .ok_or("Sign-in attempt unavailable")?
        .cancel
        .clone();
    let sender = cancel.lock().await.take()
        .ok_or("Sign-in already completed or is verifying access; wait for the result, then disconnect if needed")?;
    sender
        .send(Err("Sign-in cancelled".into()))
        .map_err(|_| "Sign-in attempt already stopped".to_string())
}

pub async fn login(url: String, client_id: String, write: bool) -> Result<(), String> {
    let started = start_login(url, client_id, write).await?;
    eprintln!(
        "Authorize Ax in your browser: {}",
        started.authorization_url
    );
    open_browser(&started.authorization_url);
    loop {
        let status = login_status(&started.id)
            .await
            .ok_or("Sign-in attempt unavailable")?;
        match status.state.as_str() {
            "connected" => {
                println!("Connected to remote Ax.");
                return Ok(());
            }
            "failed" => return Err(status.message.unwrap_or("Sign-in failed".into())),
            _ => tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(500)) => {},
                _ = tokio::signal::ctrl_c() => {
                    cancel_login(&started.id).await?;
                    return Err("Sign-in cancelled".into());
                }
            },
        }
    }
}

pub fn open_browser(url: &str) {
    #[cfg(target_os = "macos")]
    let command = std::process::Command::new("open").arg(url).spawn();
    #[cfg(target_os = "windows")]
    let command = std::process::Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", url])
        .spawn();
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let command = std::process::Command::new("xdg-open").arg(url).spawn();
    let _ = command;
}

pub async fn access_token(url: &str) -> Result<String, String> {
    token_for(url, false).await.map(|t| t.value)
}

/// A new access token from the refresh token, even when the stored one has not
/// expired yet. Use after the server rejected the stored token.
pub async fn refresh_access_token(url: &str) -> Result<String, String> {
    token_for(url, true).await.map(|t| t.value)
}

/// An access token and the time (Unix seconds) it expires.
#[derive(Clone, Debug, PartialEq)]
struct AccessToken {
    value: String,
    expires_at: u64,
}

impl AccessToken {
    /// Whether it is valid for more than `EXPIRY_MARGIN` seconds.
    fn usable(&self) -> bool {
        self.expires_at > credentials::now() + EXPIRY_MARGIN
    }
}

async fn token_for(url: &str, force_refresh: bool) -> Result<AccessToken, String> {
    let url = url.to_owned();
    let lock_url = url.clone();
    let _refresh_lock = tokio::task::spawn_blocking(move || credentials::lock_refresh(&lock_url))
        .await
        .map_err(|_| "Credential lock task failed")??;
    let (connection, tokens) = tokio::task::spawn_blocking(move || {
        Ok::<_, String>((
            credentials::connection(&url)?,
            credentials::load_tokens(&url)?,
        ))
    })
    .await
    .map_err(|_| "Credential lookup failed")??;
    current_or_renewed(
        &http_client()?,
        connection,
        tokens,
        force_refresh,
        credentials::save,
    )
    .await
}

/// Seconds before expiry at which a stored access token is renewed.
const EXPIRY_MARGIN: u64 = 30;

/// The stored access token while it is valid for more than `EXPIRY_MARGIN`
/// seconds (and no refresh is forced), otherwise a renewed one stored with `save`.
async fn current_or_renewed<F>(
    client: &reqwest::Client,
    connection: Connection,
    tokens: Tokens,
    force_refresh: bool,
    save: F,
) -> Result<AccessToken, String>
where
    F: FnOnce(Connection, &Tokens) -> Result<(), String> + Send + 'static,
{
    let stored = AccessToken {
        value: tokens.access_token,
        expires_at: connection.expires_at,
    };
    if !force_refresh && stored.usable() {
        return Ok(stored);
    }
    let refresh = tokens
        .refresh_token
        .ok_or("Sign-in expired; reconnect to Ax")?;
    renew(client, connection, refresh, save).await
}

/// Redeem `refresh`, store the new tokens with `save` and return the new access token.
///
/// The provider may rotate the refresh token, so the new tokens are stored as soon
/// as it answers, before the project is checked. Only a 401 or 403 from the MCP
/// server fails the renewal; when the server is briefly unavailable the new
/// access token is returned and the request that needs it reports the outage.
async fn renew<F>(
    client: &reqwest::Client,
    connection: Connection,
    refresh: String,
    save: F,
) -> Result<AccessToken, String>
where
    F: FnOnce(Connection, &Tokens) -> Result<(), String> + Send + 'static,
{
    let url = connection.url.clone();
    let (updated, tokens) = exchange_refresh(client, connection, refresh).await?;
    let token = AccessToken {
        value: tokens.access_token.clone(),
        expires_at: updated.expires_at,
    };
    tokio::task::spawn_blocking(move || save(updated, &tokens))
        .await
        .map_err(|_| "Credential update failed")??;
    // A refresh may revoke a project's grant; report that instead of a renewal.
    match verify_connection(client, &url, &token.value).await {
        Err(Verify::Denied) => Err(Verify::Denied.into_message()),
        Ok(()) | Err(Verify::Unavailable(_)) => Ok(token),
    }
}

/// Removes the sign-in for `url` for every user and revokes its tokens.
pub async fn logout(url: &str) -> Result<(), String> {
    let url = url.to_owned();
    // Serialize with refresh so an in-flight refresh cannot recreate a disconnected login.
    let lock_url = url.clone();
    let _refresh_lock = tokio::task::spawn_blocking(move || credentials::lock_refresh(&lock_url))
        .await
        .map_err(|_| "Credential lock task failed")??;
    revoke_locked(url).await
}

/// Lets `user` stop using the sign-in for `url`. The tokens are removed and
/// revoked only when no other user (such as `ax mcp remote`, or an entry
/// whose users are unknown) still uses them.
pub async fn release(url: &str, user: &'static str) -> Result<(), String> {
    let url = url.to_owned();
    let lock_url = url.clone();
    let _refresh_lock = tokio::task::spawn_blocking(move || credentials::lock_refresh(&lock_url))
        .await
        .map_err(|_| "Credential lock task failed")??;
    let release_url = url.clone();
    let unused = tokio::task::spawn_blocking(move || credentials::release(&release_url, user))
        .await
        .map_err(|_| "Credential storage task failed")??;
    if unused {
        revoke_locked(url).await
    } else {
        Ok(())
    }
}

/// The body of `logout`; the caller holds the refresh lock of `url`.
async fn revoke_locked(url: String) -> Result<(), String> {
    // File locks, file I/O and the OS credential store block, so they run off
    // the async executor.
    let (connection, tokens) = tokio::task::spawn_blocking(move || {
        let connection = credentials::find_connection(&url)?;
        let tokens = credentials::load_tokens(&url).ok();
        // Always remove local access even if remote revocation is unavailable,
        // and even when the metadata entry is missing: the secret alone must
        // not outlive a logout.
        credentials::remove(&url)?;
        Ok::<_, String>((connection, tokens))
    })
    .await
    .map_err(|_| "Credential storage task failed")??;
    // Without a metadata entry there is no provider to revoke the tokens at.
    let Some(connection) = connection else {
        return Ok(());
    };
    if let (Some(endpoint), Some(tokens)) = (connection.revocation_endpoint, tokens) {
        if !revoke_at_provider(&http_client()?, &endpoint, &connection.client_id, tokens).await {
            eprintln!(
                "Local connection removed; provider token revocation could not be confirmed."
            );
        }
    }
    Ok(())
}

/// Asks the provider to revoke the refresh token (or the access token when there
/// is none). True when the provider confirmed it.
async fn revoke_at_provider(
    client: &reqwest::Client,
    endpoint: &str,
    client_id: &str,
    tokens: Tokens,
) -> bool {
    let token = tokens.refresh_token.unwrap_or(tokens.access_token);
    client
        .post(endpoint)
        .form(&[("token", token.as_str()), ("client_id", client_id)])
        .send()
        .await
        .is_ok_and(|r| r.status().is_success())
}

/// Stdio bridge for IDEs that cannot connect to authenticated HTTP directly.
pub async fn proxy(url: String) -> Result<(), String> {
    https_url(&url)?;
    let client = http_client()?;
    proxy_io(
        &client,
        &url,
        &StoredTokens(&url),
        BufReader::new(tokio::io::stdin()),
        tokio::io::stdout(),
    )
    .await
}

/// Where the proxy gets its bearer token. The proxy keeps the token it got
/// and asks again only when it is about to expire or the server rejected it.
trait TokenSource {
    async fn access(&self) -> Result<AccessToken, String>;
    async fn refresh(&self) -> Result<AccessToken, String>;
}

/// The tokens stored for one remote address.
struct StoredTokens<'a>(&'a str);

impl TokenSource for StoredTokens<'_> {
    async fn access(&self) -> Result<AccessToken, String> {
        token_for(self.0, false).await
    }
    async fn refresh(&self) -> Result<AccessToken, String> {
        token_for(self.0, true).await
    }
}

/// The cached token while it is usable, else a new one from `tokens`. Each
/// lookup of the stored token takes two file locks and reads the OS
/// credential store, so the proxy does it once per token, not per request.
async fn cached_token<T: TokenSource>(
    tokens: &T,
    cache: &mut Option<AccessToken>,
) -> Result<String, String> {
    if let Some(token) = cache.as_ref().filter(|t| t.usable()) {
        return Ok(token.value.clone());
    }
    let token = tokens.access().await?;
    let value = token.value.clone();
    *cache = Some(token);
    Ok(value)
}

/// The largest request line the proxy forwards.
const MAX_REQUEST_LINE: usize = 128 * 1024;
/// The largest reply the proxy reads from the server.
const MAX_REPLY: usize = 8 * 1024 * 1024;
/// How much of an HTTP error body the proxy reads for its message.
const MAX_ERROR_BODY: usize = 16 * 1024;

/// The MCP session the proxy holds with the server on behalf of the IDE.
struct ProxySession {
    id: Option<String>,
    version: String,
    /// The IDE's `initialize` request, replayed when the server lost the session.
    initialize: Option<Value>,
}

/// Why one request could not be answered by the server.
struct ProxyError {
    message: String,
    http_status: Option<u16>,
}

impl From<String> for ProxyError {
    fn from(message: String) -> Self {
        ProxyError {
            message,
            http_status: None,
        }
    }
}

fn rpc_error(id: Value, code: i64, message: &str, http_status: Option<u16>) -> Value {
    let mut error = json!({ "code": code, "message": message });
    if let Some(status) = http_status {
        error["data"] = json!({ "httpStatus": status });
    }
    json!({ "jsonrpc": "2.0", "id": id, "error": error })
}

async fn write_line<W: tokio::io::AsyncWrite + Unpin>(
    output: &mut W,
    value: &Value,
) -> Result<(), String> {
    output
        .write_all(format!("{value}\n").as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    output.flush().await.map_err(|e| e.to_string())
}

/// The proxy loop: one JSON-RPC message per line from `reader`, one reply per
/// line to `writer`.
///
/// A request the server does not answer (an HTTP error status, an unreachable
/// server, a line that is not JSON) gets a JSON-RPC error with its id and the
/// loop goes on; a notification gets no reply. A 401 refreshes the token once
/// and retries; a 404 for a known session initializes a new session with the
/// IDE's own `initialize` request and retries.
async fn proxy_io<R, W, T>(
    client: &reqwest::Client,
    url: &str,
    tokens: &T,
    reader: R,
    mut output: W,
) -> Result<(), String>
where
    R: tokio::io::AsyncBufRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
    T: TokenSource,
{
    let mut input = reader.lines();
    let mut session = ProxySession {
        id: None,
        version: "2025-11-25".to_string(),
        initialize: None,
    };
    let mut cache: Option<AccessToken> = None;
    while let Some(line) = input.next_line().await.map_err(|e| e.to_string())? {
        if line.trim().is_empty() {
            continue;
        }
        if line.len() > MAX_REQUEST_LINE {
            let reply = rpc_error(Value::Null, -32600, "MCP request is too large", None);
            write_line(&mut output, &reply).await?;
            continue;
        }
        let Ok(request) = serde_json::from_str::<Value>(&line) else {
            let reply = rpc_error(Value::Null, -32700, "Invalid JSON-RPC input", None);
            write_line(&mut output, &reply).await?;
            continue;
        };
        match forward(client, url, tokens, &mut cache, &mut session, &request).await {
            Ok(Some(value)) => write_line(&mut output, &value).await?,
            Ok(None) => {}
            Err(error) => {
                // A notification has no id and gets no reply.
                if let Some(id) = request.get("id") {
                    let reply = rpc_error(id.clone(), -32000, &error.message, error.http_status);
                    write_line(&mut output, &reply).await?;
                }
            }
        }
    }
    if let Some(id) = session.id {
        if let Ok(token) = cached_token(tokens, &mut cache).await {
            let _ = client
                .delete(url)
                .bearer_auth(token)
                .header("mcp-session-id", id)
                .send()
                .await;
        }
    }
    Ok(())
}

async fn send(
    client: &reqwest::Client,
    url: &str,
    token: &str,
    session: &ProxySession,
    request: &Value,
) -> Result<reqwest::Response, ProxyError> {
    let mut builder = client
        .post(url)
        .bearer_auth(token)
        .header("accept", "application/json, text/event-stream")
        .json(request);
    if let Some(id) = &session.id {
        builder = builder
            .header("mcp-session-id", id)
            .header("mcp-protocol-version", &session.version);
    }
    builder
        .send()
        .await
        .map_err(|_| ProxyError::from("Cannot reach remote MCP server".to_string()))
}

/// Sends one request to the server and returns its reply (`None` for 202).
async fn forward<T: TokenSource>(
    client: &reqwest::Client,
    url: &str,
    tokens: &T,
    cache: &mut Option<AccessToken>,
    session: &mut ProxySession,
    request: &Value,
) -> Result<Option<Value>, ProxyError> {
    let is_initialize = request["method"] == "initialize";
    let mut token = cached_token(tokens, cache).await?;
    let mut refreshed = false;
    let mut reinitialized = false;
    loop {
        let response = send(client, url, &token, session, request).await?;
        let status = response.status();
        if status == reqwest::StatusCode::UNAUTHORIZED && !refreshed {
            refreshed = true;
            let fresh = tokens.refresh().await?;
            token = fresh.value.clone();
            *cache = Some(fresh);
            continue;
        }
        if status == reqwest::StatusCode::NOT_FOUND
            && session.id.is_some()
            && !is_initialize
            && !reinitialized
        {
            if let Some(initialize) = session.initialize.clone() {
                reinitialized = true;
                session.id = None;
                reinitialize(client, url, &token, session, &initialize).await?;
                continue;
            }
        }
        if !status.is_success() {
            return Err(http_error(response).await);
        }
        if let Some(id) = response
            .headers()
            .get("mcp-session-id")
            .and_then(|h| h.to_str().ok())
        {
            session.id = Some(id.to_owned());
        }
        if status == reqwest::StatusCode::ACCEPTED {
            return Ok(None);
        }
        let value = mcp_reply(response, MAX_REPLY, request.get("id"))
            .await
            .map_err(|_| ProxyError::from("Invalid reply from remote MCP server".to_string()))?;
        if is_initialize {
            if let Some(v) = value
                .pointer("/result/protocolVersion")
                .and_then(Value::as_str)
            {
                session.version = v.to_owned();
            }
            session.initialize = Some(request.clone());
        }
        return Ok(Some(value));
    }
}

/// Starts a new server session with the IDE's earlier `initialize` request.
async fn reinitialize(
    client: &reqwest::Client,
    url: &str,
    token: &str,
    session: &mut ProxySession,
    initialize: &Value,
) -> Result<(), ProxyError> {
    let response = send(client, url, token, session, initialize).await?;
    if !response.status().is_success() {
        return Err(http_error(response).await);
    }
    session.id = response
        .headers()
        .get("mcp-session-id")
        .and_then(|h| h.to_str().ok())
        .map(str::to_owned);
    let value = mcp_reply(response, MAX_REPLY, initialize.get("id"))
        .await
        .map_err(|_| ProxyError::from("Invalid reply from remote MCP server".to_string()))?;
    if let Some(v) = value
        .pointer("/result/protocolVersion")
        .and_then(Value::as_str)
    {
        session.version = v.to_owned();
    }
    let initialized = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    let _ = send(client, url, token, session, &initialized).await;
    Ok(())
}

/// The error for a non-2xx reply, with the server's own error text.
async fn http_error(mut response: reqwest::Response) -> ProxyError {
    let status = response.status();
    let mut body = Vec::new();
    while let Ok(Some(chunk)) = response.chunk().await {
        let room = MAX_ERROR_BODY.saturating_sub(body.len());
        body.extend_from_slice(&chunk[..chunk.len().min(room)]);
        if body.len() >= MAX_ERROR_BODY {
            break;
        }
    }
    let detail = serde_json::from_slice::<Value>(&body)
        .ok()
        .and_then(|v| {
            v.get("error")
                .and_then(|e| e.as_str().or_else(|| e.get("message")?.as_str()))
                .map(str::to_owned)
        })
        .unwrap_or_else(|| {
            ax_utils::truncate_chars(String::from_utf8_lossy(&body).trim(), 500, "...")
        });
    let message = if detail.is_empty() {
        format!("Remote MCP returned HTTP {}", status.as_u16())
    } else {
        format!("Remote MCP returned HTTP {}: {detail}", status.as_u16())
    };
    ProxyError {
        message,
        http_status: Some(status.as_u16()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    #[tokio::test]
    async fn browser_callback_rejects_host_state_and_issuer_then_consumes_code_once() {
        let (sender, mut receiver) = oneshot::channel();
        let app = Router::new()
            .route("/callback", get(callback))
            .with_state(CallbackState {
                expected_state: "random-state".into(),
                issuer: "https://issuer.example/".into(),
                require_issuer: true,
                port: 1234,
                sender: Arc::new(Mutex::new(Some(sender))),
            });
        for (host, query) in [
            (
                "attacker.example",
                "state=random-state&iss=https%3A%2F%2Fissuer.example%2F&code=good",
            ),
            (
                "127.0.0.1:1234",
                "state=wrong&iss=https%3A%2F%2Fissuer.example%2F&code=good",
            ),
            (
                "127.0.0.1:1234",
                "state=random-state&iss=https%3A%2F%2Fwrong.example%2F&code=good",
            ),
            ("127.0.0.1:1234", "state=random-state&code=good"),
        ] {
            let response = app
                .clone()
                .oneshot(
                    Request::builder()
                        .uri(format!("/callback?{query}"))
                        .header("host", host)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert!(!response.status().is_success());
            assert!(matches!(
                receiver.try_recv(),
                Err(oneshot::error::TryRecvError::Empty)
            ));
        }
        let request = || {
            Request::builder()
                .uri("/callback?state=random-state&iss=https%3A%2F%2Fissuer.example%2F&code=good")
                .header("host", "127.0.0.1:1234")
                .body(Body::empty())
                .unwrap()
        };
        assert_eq!(
            app.clone().oneshot(request()).await.unwrap().status(),
            StatusCode::OK
        );
        assert_eq!(receiver.await.unwrap().unwrap(), "good");
        assert_eq!(
            app.oneshot(request()).await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );
    }

    #[tokio::test]
    async fn browser_denial_completes_with_an_error_instead_of_a_connection() {
        let (sender, receiver) = oneshot::channel();
        let app = Router::new()
            .route("/callback", get(callback))
            .with_state(CallbackState {
                expected_state: "state".into(),
                issuer: "https://issuer.example/".into(),
                require_issuer: false,
                port: 1234,
                sender: Arc::new(Mutex::new(Some(sender))),
            });
        let request = Request::builder()
            .uri("/callback?state=state&error=access_denied")
            .header("host", "127.0.0.1:1234")
            .body(Body::empty())
            .unwrap();
        assert_eq!(app.oneshot(request).await.unwrap().status(), StatusCode::OK);
        assert!(receiver.await.unwrap().unwrap_err().contains("denied"));
    }
    #[tokio::test]
    async fn cancelling_login_completes_callback_and_unknown_attempt_is_rejected() {
        let id = uuid::Uuid::new_v4().to_string();
        let (sender, receiver) = oneshot::channel();
        attempts().lock().await.insert(
            id.clone(),
            Attempt::pending(&id, Arc::new(Mutex::new(Some(sender)))),
        );
        cancel_login(&id).await.unwrap();
        assert!(receiver.await.unwrap().unwrap_err().contains("cancelled"));
        assert!(cancel_login(&id).await.is_err());
        attempts().lock().await.remove(&id);
        assert!(cancel_login(&id).await.is_err());
    }

    #[tokio::test]
    async fn a_provider_error_without_iss_completes_the_sign_in_with_the_denial() {
        let (sender, receiver) = oneshot::channel();
        let app = Router::new()
            .route("/callback", get(callback))
            .with_state(CallbackState {
                expected_state: "state".into(),
                issuer: "https://issuer.example/".into(),
                require_issuer: true,
                port: 1234,
                sender: Arc::new(Mutex::new(Some(sender))),
            });
        let request = |query: &str| {
            Request::builder()
                .uri(format!("/callback?{query}"))
                .header("host", "127.0.0.1:1234")
                .body(Body::empty())
                .unwrap()
        };
        // A wrong issuer is still refused, error or not.
        let wrong = app
            .clone()
            .oneshot(request(
                "state=state&error=access_denied&iss=https%3A%2F%2Fwrong.example%2F",
            ))
            .await
            .unwrap();
        assert_eq!(wrong.status(), StatusCode::BAD_REQUEST);
        let response = app
            .oneshot(request("state=state&error=access_denied"))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let result = tokio::time::timeout(Duration::from_secs(1), receiver)
            .await
            .expect("the attempt completes at once")
            .unwrap();
        assert!(result.unwrap_err().contains("denied"));
    }

    #[test]
    fn finished_attempts_do_not_count_against_the_pending_limit() {
        let mut all = HashMap::new();
        for n in 0..MAX_PENDING_ATTEMPTS {
            let id = format!("done-{n}");
            let mut attempt = Attempt::pending(&id, Arc::default());
            attempt.finish(if n % 2 == 0 {
                Ok(())
            } else {
                Err("failed".into())
            });
            all.insert(id, attempt);
        }
        admit(
            &mut all,
            "new".into(),
            Attempt::pending("new", Arc::default()),
        )
        .expect("only pending sign-ins count");
        // Pending ones still do.
        let mut all = HashMap::new();
        for n in 0..MAX_PENDING_ATTEMPTS {
            let id = format!("pending-{n}");
            all.insert(id.clone(), Attempt::pending(&id, Arc::default()));
        }
        assert!(admit(
            &mut all,
            "new".into(),
            Attempt::pending("new", Arc::default())
        )
        .is_err());
    }

    #[test]
    fn a_finished_attempt_is_dropped_after_its_short_retention() {
        let mut all = HashMap::new();
        let mut done = Attempt::pending("done", Arc::default());
        done.finish(Ok(()));
        done.finished =
            Some(std::time::Instant::now() - FINISHED_RETENTION - Duration::from_secs(1));
        all.insert("done".to_string(), done);
        let mut recent = Attempt::pending("recent", Arc::default());
        recent.finish(Err("failed".into()));
        all.insert("recent".to_string(), recent);
        admit(
            &mut all,
            "new".into(),
            Attempt::pending("new", Arc::default()),
        )
        .unwrap();
        assert!(!all.contains_key("done"));
        assert_eq!(all["recent"].status.state, "failed");
        assert!(all.contains_key("new"));
    }

    #[test]
    fn secret_comparison_requires_exact_state() {
        assert!(same_secret("a", "a"));
        assert!(!same_secret("a", "b"));
        assert!(!same_secret("", "a"));
    }
    #[test]
    fn token_response_requires_short_lived_bearer() {
        let mut t = TokenResponse {
            access_token: "secret".into(),
            refresh_token: None,
            token_type: "Bearer".into(),
            expires_in: 3600,
        };
        assert!(t.validate().is_ok());
        t.token_type = "mac".into();
        assert!(t.validate().is_err());
    }
}

#[cfg(test)]
mod scope_tests {
    use super::login_scope;

    #[test]
    fn the_admin_scope_is_requested_only_on_demand_and_implies_write() {
        assert_eq!(login_scope(false, false), "ax:context offline_access");
        assert_eq!(
            login_scope(true, false),
            "ax:context ax:write offline_access"
        );
        assert_eq!(
            login_scope(true, true),
            "ax:context ax:write ax:admin offline_access"
        );
        assert_eq!(
            login_scope(false, true),
            "ax:context ax:write ax:admin offline_access"
        );
    }
}

#[cfg(test)]
mod exchange_tests {
    use super::*;
    use axum::{extract::Form, routing::post, Json};

    async fn token_endpoint(Form(form): Form<HashMap<String, String>>) -> Json<Value> {
        assert_eq!(
            form.get("resource").map(String::as_str),
            Some("https://ax.example.com")
        );
        assert_eq!(form.get("client_id").map(String::as_str), Some("native"));
        if form["grant_type"] == "authorization_code" {
            assert_eq!(form["code"], "one-use-code");
            assert_eq!(form["code_verifier"], "pkce-secret");
            assert_eq!(form["redirect_uri"], "http://127.0.0.1:1234/callback");
            Json(
                json!({"access_token":"access-one","refresh_token":"refresh-one","token_type":"Bearer","expires_in":600}),
            )
        } else {
            assert_eq!(form["refresh_token"], "refresh-one");
            Json(
                json!({"access_token":"access-two","refresh_token":"refresh-two","token_type":"Bearer","expires_in":600}),
            )
        }
    }
    async fn mcp(headers: HeaderMap) -> impl IntoResponse {
        if headers.get("authorization").and_then(|h| h.to_str().ok()) == Some("Bearer access-one")
            || headers.get("authorization").and_then(|h| h.to_str().ok())
                == Some("Bearer access-two")
        {
            (
                StatusCode::OK,
                Json(json!({"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-11-25"}})),
            )
        } else {
            (StatusCode::FORBIDDEN, Json(json!({"error":"denied"})))
        }
    }
    fn resource() -> ResourceMetadata {
        ResourceMetadata {
            resource: "https://ax.example.com".into(),
            authorization_servers: vec!["https://issuer.example/".into()],
        }
    }
    fn metadata(base: &str) -> OAuthMetadata {
        OAuthMetadata {
            issuer: "https://issuer.example/".into(),
            authorization_endpoint: format!("{base}/authorize"),
            token_endpoint: format!("{base}/token"),
            revocation_endpoint: None,
            code_challenge_methods_supported: vec!["S256".into()],
            authorization_response_iss_parameter_supported: true,
        }
    }
    #[tokio::test]
    async fn local_provider_exchange_checks_pkce_resource_project_access_and_rotating_refresh() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let app = Router::new()
            .route("/token", post(token_endpoint))
            .route("/projects/demo/mcp", post(mcp))
            .route(
                "/projects/denied/mcp",
                post(|| async { StatusCode::FORBIDDEN }),
            );
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = http_client().unwrap();
        let (connection, tokens) = exchange_login(
            &client,
            format!("{base}/projects/demo/mcp"),
            "native".into(),
            (resource(), metadata(&base)),
            "one-use-code",
            "http://127.0.0.1:1234/callback",
            "pkce-secret",
        )
        .await
        .unwrap();
        assert_eq!(tokens.access_token, "access-one");
        assert_eq!(tokens.refresh_token.as_deref(), Some("refresh-one"));
        let (_, refreshed) = exchange_refresh(&client, connection, "refresh-one".into())
            .await
            .unwrap();
        assert_eq!(refreshed.access_token, "access-two");
        assert_eq!(refreshed.refresh_token.as_deref(), Some("refresh-two"));
        let denied = exchange_login(
            &client,
            format!("{base}/projects/denied/mcp"),
            "native".into(),
            (resource(), metadata(&base)),
            "one-use-code",
            "http://127.0.0.1:1234/callback",
            "pkce-secret",
        )
        .await;
        assert!(denied.err().unwrap().contains("cannot access"));
        task.abort();
    }

    type Saved = Arc<std::sync::Mutex<Vec<(Connection, Option<String>)>>>;

    fn recorder() -> (
        Saved,
        impl FnOnce(Connection, &Tokens) -> Result<(), String> + Send + 'static,
    ) {
        let saved: Saved = Arc::default();
        let sink = saved.clone();
        (saved, move |connection: Connection, tokens: &Tokens| {
            sink.lock()
                .unwrap()
                .push((connection, tokens.refresh_token.clone()));
            Ok(())
        })
    }

    fn connection_to(base: &str, project: &str) -> Connection {
        Connection {
            url: format!("{base}/projects/{project}/mcp"),
            client_id: "native".into(),
            issuer: "https://issuer.example/".into(),
            resource: "https://ax.example.com".into(),
            token_endpoint: format!("{base}/token"),
            revocation_endpoint: None,
            expires_at: 1,
            users: vec![credentials::USER_AX.into()],
        }
    }

    async fn provider_with_mcp_status(status: StatusCode) -> (String, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let app = Router::new().route("/token", post(token_endpoint)).route(
            "/projects/demo/mcp",
            post(move || async move { (status, Json(json!({"error":"busy"}))) }),
        );
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (base, task)
    }

    #[tokio::test]
    async fn a_rotated_refresh_token_is_kept_when_the_server_is_briefly_unavailable() {
        for status in [
            StatusCode::SERVICE_UNAVAILABLE,
            StatusCode::TOO_MANY_REQUESTS,
            StatusCode::GATEWAY_TIMEOUT,
        ] {
            let (base, task) = provider_with_mcp_status(status).await;
            let (saved, save) = recorder();
            let token = renew(
                &http_client().unwrap(),
                connection_to(&base, "demo"),
                "refresh-one".into(),
                save,
            )
            .await;
            assert_eq!(
                token.map(|t| t.value).as_deref(),
                Ok("access-two"),
                "{status}"
            );
            let saved = saved.lock().unwrap();
            assert_eq!(saved.len(), 1, "{status}");
            assert_eq!(saved[0].1.as_deref(), Some("refresh-two"));
            assert!(saved[0].0.expires_at > credentials::now());
            task.abort();
        }
    }

    #[tokio::test]
    async fn a_revoked_grant_is_reported_but_the_rotated_refresh_token_is_still_stored() {
        for status in [StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN] {
            let (base, task) = provider_with_mcp_status(status).await;
            let (saved, save) = recorder();
            let result = renew(
                &http_client().unwrap(),
                connection_to(&base, "demo"),
                "refresh-one".into(),
                save,
            )
            .await;
            assert!(result.unwrap_err().contains("cannot access"), "{status}");
            assert_eq!(saved.lock().unwrap()[0].1.as_deref(), Some("refresh-two"));
            task.abort();
        }
    }
}

#[cfg(test)]
mod proxy_tests {
    use super::*;
    use axum::{routing::post, Json};
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Default)]
    struct Server {
        session: std::sync::Mutex<Option<String>>,
        sessions_started: AtomicUsize,
        restarted: std::sync::atomic::AtomicBool,
        calls: std::sync::Mutex<Vec<String>>,
    }

    fn err(status: StatusCode, message: &str) -> axum::response::Response {
        (status, Json(json!({ "error": message }))).into_response()
    }

    async fn mcp(
        State(server): State<Arc<Server>>,
        headers: HeaderMap,
        Json(request): Json<Value>,
    ) -> axum::response::Response {
        let header = |name: &str| headers.get(name).and_then(|h| h.to_str().ok());
        if header("authorization") != Some("Bearer fresh") {
            return err(StatusCode::UNAUTHORIZED, "Authentication required");
        }
        let method = request["method"].as_str().unwrap_or_default().to_string();
        server.calls.lock().unwrap().push(method.clone());
        if method == "initialize" {
            let n = server.sessions_started.fetch_add(1, Ordering::SeqCst);
            let id = format!("session-{n}");
            *server.session.lock().unwrap() = Some(id.clone());
            let mut response = Json(json!({
                "jsonrpc": "2.0",
                "id": request["id"],
                "result": { "protocolVersion": "2025-06-18" }
            }))
            .into_response();
            response
                .headers_mut()
                .insert("mcp-session-id", id.parse().unwrap());
            return response;
        }
        let current = server.session.lock().unwrap().clone();
        if current.is_none() || header("mcp-session-id") != current.as_deref() {
            return err(StatusCode::NOT_FOUND, "Unknown or expired MCP session");
        }
        assert_eq!(header("mcp-protocol-version"), Some("2025-06-18"));
        if request.get("id").is_none() {
            return StatusCode::ACCEPTED.into_response();
        }
        match request.pointer("/params/name").and_then(Value::as_str) {
            Some("forbidden") => err(StatusCode::FORBIDDEN, "Tool is unavailable remotely"),
            Some("busy") => err(
                StatusCode::SERVICE_UNAVAILABLE,
                "Project is being re-indexed",
            ),
            Some("restart") if !server.restarted.swap(true, Ordering::SeqCst) => {
                *server.session.lock().unwrap() = None;
                err(StatusCode::NOT_FOUND, "Unknown or expired MCP session")
            }
            _ => Json(json!({"jsonrpc":"2.0","id":request["id"],"result":{"ok":true}}))
                .into_response(),
        }
    }

    struct FakeTokens {
        current: std::sync::Mutex<String>,
        refreshes: AtomicUsize,
        accesses: AtomicUsize,
        expires_at: u64,
    }

    impl FakeTokens {
        fn new(token: &str) -> Self {
            Self::expiring(token, credentials::now() + 3600)
        }
        fn expiring(token: &str, expires_at: u64) -> Self {
            FakeTokens {
                current: std::sync::Mutex::new(token.into()),
                refreshes: AtomicUsize::new(0),
                accesses: AtomicUsize::new(0),
                expires_at,
            }
        }
    }

    impl TokenSource for FakeTokens {
        async fn access(&self) -> Result<AccessToken, String> {
            self.accesses.fetch_add(1, Ordering::SeqCst);
            Ok(AccessToken {
                value: self.current.lock().unwrap().clone(),
                expires_at: self.expires_at,
            })
        }
        async fn refresh(&self) -> Result<AccessToken, String> {
            self.refreshes.fetch_add(1, Ordering::SeqCst);
            *self.current.lock().unwrap() = "fresh".into();
            Ok(AccessToken {
                value: "fresh".into(),
                expires_at: self.expires_at,
            })
        }
    }

    async fn serve() -> (String, Arc<Server>, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let url = format!(
            "http://{}/projects/demo/mcp",
            listener.local_addr().unwrap()
        );
        let server = Arc::new(Server::default());
        let app = Router::new()
            .route(
                "/projects/demo/mcp",
                post(mcp).delete(|| async { StatusCode::OK }),
            )
            .with_state(server.clone());
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (url, server, task)
    }

    async fn run(url: &str, tokens: &FakeTokens, lines: &[String]) -> Vec<Value> {
        let input = lines.join("\n") + "\n";
        let mut output = Vec::new();
        proxy_io(
            &http_client().unwrap(),
            url,
            tokens,
            input.as_bytes(),
            &mut output,
        )
        .await
        .expect("the proxy keeps running until its input ends");
        String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    fn initialize(id: u64) -> String {
        json!({"jsonrpc":"2.0","id":id,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"ide","version":"1"}}}).to_string()
    }

    fn call(id: u64, name: &str) -> String {
        json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":{}}})
            .to_string()
    }

    #[tokio::test]
    async fn per_call_http_errors_become_json_rpc_errors_and_the_proxy_keeps_running() {
        let (url, _server, task) = serve().await;
        let tokens = FakeTokens::new("fresh");
        let replies = run(
            &url,
            &tokens,
            &[
                initialize(1),
                json!({"jsonrpc":"2.0","method":"notifications/initialized"}).to_string(),
                "{not json".into(),
                call(2, "forbidden"),
                call(3, "busy"),
                format!("\"{}\"", "x".repeat(200 * 1024)),
                call(4, "ok"),
            ],
        )
        .await;
        assert_eq!(replies.len(), 6, "{replies:?}");
        assert_eq!(replies[0]["id"], 1);
        assert_eq!(replies[1]["id"], Value::Null);
        assert_eq!(replies[1]["error"]["code"], -32700);
        assert_eq!(replies[2]["id"], 2);
        assert!(replies[2]["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Tool is unavailable remotely"));
        assert_eq!(replies[2]["error"]["data"]["httpStatus"], 403);
        assert_eq!(replies[3]["id"], 3);
        assert!(replies[3]["error"]["message"]
            .as_str()
            .unwrap()
            .contains("re-indexed"));
        assert_eq!(replies[4]["id"], Value::Null);
        assert_eq!(replies[4]["error"]["code"], -32600);
        assert_eq!(replies[5]["id"], 4);
        assert_eq!(replies[5]["result"]["ok"], true);
        task.abort();
    }

    #[tokio::test]
    async fn a_rejected_token_is_refreshed_once_and_the_request_retried() {
        let (url, _server, task) = serve().await;
        let tokens = FakeTokens::new("stale");
        let replies = run(&url, &tokens, &[initialize(1), call(2, "ok")]).await;
        assert_eq!(replies[0]["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(replies[1]["result"]["ok"], true);
        assert_eq!(tokens.refreshes.load(Ordering::SeqCst), 1);
        task.abort();
    }

    #[tokio::test]
    async fn a_valid_token_is_looked_up_once_for_many_requests() {
        let (url, _server, task) = serve().await;
        let tokens = FakeTokens::new("fresh");
        let replies = run(
            &url,
            &tokens,
            &[initialize(1), call(2, "ok"), call(3, "ok"), call(4, "ok")],
        )
        .await;
        assert_eq!(replies.len(), 4, "{replies:?}");
        assert_eq!(tokens.accesses.load(Ordering::SeqCst), 1);
        task.abort();
    }

    #[tokio::test]
    async fn a_token_about_to_expire_is_looked_up_again() {
        let (url, _server, task) = serve().await;
        let tokens = FakeTokens::expiring("fresh", credentials::now() + EXPIRY_MARGIN - 1);
        let replies = run(
            &url,
            &tokens,
            &[initialize(1), call(2, "ok"), call(3, "ok")],
        )
        .await;
        assert_eq!(replies.len(), 3, "{replies:?}");
        // One lookup per request, plus one for closing the session.
        assert_eq!(tokens.accesses.load(Ordering::SeqCst), 4);
        task.abort();
    }

    /// Answers every POST as a one-event `text/event-stream`, as the
    /// Streamable HTTP transport allows.
    async fn serve_event_stream() -> (String, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let url = format!(
            "http://{}/projects/demo/mcp",
            listener.local_addr().unwrap()
        );
        let app = Router::new().route(
            "/projects/demo/mcp",
            post(|Json(request): Json<Value>| async move {
                let reply = json!({"jsonrpc":"2.0","id":request["id"],"result":{"protocolVersion":"2025-06-18","ok":true}});
                let body = format!(
                    ": keep-alive\n\nevent: message\nid: 1\ndata: {}\n\n",
                    reply
                );
                (
                    [
                        ("content-type", "text/event-stream"),
                        ("mcp-session-id", "sse-session"),
                    ],
                    body,
                )
            })
            .delete(|| async { StatusCode::OK }),
        );
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (url, task)
    }

    #[tokio::test]
    async fn an_event_stream_reply_is_read_as_its_json_message() {
        let (url, task) = serve_event_stream().await;
        let tokens = FakeTokens::new("fresh");
        let replies = run(&url, &tokens, &[initialize(1), call(2, "ok")]).await;
        assert_eq!(replies.len(), 2, "{replies:?}");
        assert_eq!(replies[0]["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(replies[1]["id"], 2);
        assert_eq!(replies[1]["result"]["ok"], true, "{replies:?}");
        task.abort();
    }

    /// Answers every POST with a `text/event-stream` that carries only a
    /// progress notification and a server-to-client request, then ends
    /// before the response arrives.
    async fn serve_event_stream_without_response() -> (String, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let url = format!(
            "http://{}/projects/demo/mcp",
            listener.local_addr().unwrap()
        );
        let app = Router::new().route(
            "/projects/demo/mcp",
            post(|| async {
                let progress = json!({"jsonrpc":"2.0","method":"notifications/progress","params":{"progressToken":"t","progress":1}});
                let ask = json!({"jsonrpc":"2.0","id":"s1","method":"sampling/createMessage","params":{}});
                let body = format!("data: {progress}\n\ndata: {ask}\n\n");
                ([("content-type", "text/event-stream")], body)
            })
            .delete(|| async { StatusCode::OK }),
        );
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (url, task)
    }

    #[tokio::test]
    async fn an_event_stream_without_a_response_becomes_a_json_rpc_error() {
        let (url, task) = serve_event_stream_without_response().await;
        let tokens = FakeTokens::new("fresh");
        let replies = run(&url, &tokens, &[call(2, "ok")]).await;
        assert_eq!(replies.len(), 1, "{replies:?}");
        assert_eq!(replies[0]["id"], 2, "{replies:?}");
        assert!(replies[0]["error"].is_object(), "{replies:?}");
        assert!(replies[0].get("method").is_none(), "{replies:?}");
        task.abort();
    }

    #[test]
    fn an_event_stream_response_for_another_request_is_not_taken_as_the_reply() {
        let other = json!({"jsonrpc":"2.0","id":7,"result":{}});
        let mine = json!({"jsonrpc":"2.0","id":2,"result":{"ok":true}});
        let text = format!("data: {other}\n\ndata: {mine}\n\n");
        assert_eq!(event_stream_message(&text, Some(&json!(2))), Some(mine));
        let only_other = format!("data: {other}\n\n");
        assert_eq!(event_stream_message(&only_other, Some(&json!(2))), None);
    }

    #[test]
    fn an_event_stream_error_with_id_null_is_the_reply_to_the_request() {
        let error =
            json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}});
        let text = format!("data: {error}\n\n");
        let reply = event_stream_message(&text, Some(&json!(2))).expect("the error is passed on");
        assert_eq!(reply["id"], 2, "{reply}");
        assert_eq!(reply["error"]["code"], -32700, "{reply}");
        assert_eq!(reply["error"]["message"], "Parse error", "{reply}");
    }

    #[test]
    fn an_event_stream_with_bare_carriage_returns_is_parsed() {
        let mine = json!({"jsonrpc":"2.0","id":2,"result":{"ok":true}});
        let text = format!(": ping\r\revent: message\rdata: {mine}\r\r");
        assert_eq!(event_stream_message(&text, Some(&json!(2))), Some(mine));
    }

    #[test]
    fn an_event_split_across_chunks_is_parsed_once_it_is_complete() {
        let mine = json!({"jsonrpc":"2.0","id":2,"result":{"ok":true}});
        let text = format!("data: {mine}\r\n\r\n");
        let (head, tail) = text.split_at(text.len() - 3);
        let mut stream = EventStream::default();
        assert!(stream.push(head.as_bytes()).is_empty());
        let events = stream.push(tail.as_bytes());
        assert_eq!(events, vec![mine.to_string()]);
        assert!(stream.finish().is_empty());
    }

    /// Answers one POST with a `text/event-stream` that carries the
    /// response to request id 1 and then stays open without closing.
    async fn serve_event_stream_held_open() -> (String, tokio::task::JoinHandle<()>) {
        use tokio::io::AsyncReadExt;
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let url = format!(
            "http://{}/projects/demo/mcp",
            listener.local_addr().unwrap()
        );
        let task = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = vec![0u8; 16 * 1024];
            let _ = socket.read(&mut request).await;
            let reply = json!({"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18"}});
            let event = format!("data: {reply}\n\n");
            let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n";
            let chunk = format!("{:x}\r\n{event}\r\n", event.len());
            socket.write_all(head.as_bytes()).await.unwrap();
            socket.write_all(chunk.as_bytes()).await.unwrap();
            socket.flush().await.unwrap();
            // Keep the stream open, as a server that sends keep-alives would.
            loop {
                tokio::time::sleep(Duration::from_secs(1)).await;
                if socket.write_all(b"d\r\n: keepalive\n\n\r\n").await.is_err() {
                    break;
                }
            }
        });
        (url, task)
    }

    #[tokio::test]
    async fn an_event_stream_held_open_after_the_response_returns_the_response() {
        let (url, task) = serve_event_stream_held_open().await;
        let result = tokio::time::timeout(
            Duration::from_secs(5),
            verify_connection(&http_client().unwrap(), &url, "fresh"),
        )
        .await
        .expect("the reply is returned without waiting for the stream to end");
        assert!(
            result.is_ok(),
            "{:?}",
            result.err().map(Verify::into_message)
        );
        task.abort();
    }

    #[tokio::test]
    async fn the_access_check_accepts_an_event_stream_reply() {
        let (url, task) = serve_event_stream().await;
        let result = verify_connection(&http_client().unwrap(), &url, "fresh").await;
        assert!(
            result.is_ok(),
            "{:?}",
            result.err().map(Verify::into_message)
        );
        task.abort();
    }

    #[tokio::test]
    async fn an_unreadable_mcp_reply_is_not_reported_as_an_oauth_error() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let url = format!(
            "http://{}/projects/demo/mcp",
            listener.local_addr().unwrap()
        );
        let app = Router::new().route("/projects/demo/mcp", post(|| async { "not json" }));
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let message = verify_connection(&http_client().unwrap(), &url, "fresh")
            .await
            .err()
            .map(Verify::into_message)
            .unwrap();
        assert!(!message.contains("OAuth"), "{message}");
        assert!(message.contains("MCP"), "{message}");
        task.abort();
    }

    #[tokio::test]
    async fn an_expired_session_is_initialized_again_and_the_request_retried() {
        let (url, server, task) = serve().await;
        let tokens = FakeTokens::new("fresh");
        let replies = run(&url, &tokens, &[initialize(1), call(2, "restart")]).await;
        assert_eq!(replies.len(), 2, "{replies:?}");
        assert_eq!(replies[1]["id"], 2);
        assert_eq!(replies[1]["result"]["ok"], true);
        assert_eq!(server.sessions_started.load(Ordering::SeqCst), 2);
        task.abort();
    }
}

#[cfg(test)]
mod discovery_tests {
    use super::*;
    use axum::{extract::Form, routing::post, Json};

    #[derive(Clone, Default)]
    struct Provider {
        base: String,
        wrong_resource: bool,
        wrong_issuer: bool,
        no_s256: bool,
        only_openid: bool,
    }

    impl Provider {
        fn issuer(&self) -> String {
            format!("{}/tenant", self.base)
        }
        fn metadata(&self) -> Value {
            let issuer = if self.wrong_issuer {
                "https://other.example/tenant".to_string()
            } else {
                self.issuer()
            };
            let methods = if self.no_s256 {
                vec!["plain"]
            } else {
                vec!["S256"]
            };
            json!({
                "issuer": issuer,
                "authorization_endpoint": format!("{}/authorize", self.base),
                "token_endpoint": format!("{}/token", self.base),
                "code_challenge_methods_supported": methods,
            })
        }
    }

    /// Accepts the loopback http URLs of the local test provider.
    fn any_url(value: &str) -> Result<Url, String> {
        Url::parse(value).map_err(|_| "Invalid URL".to_string())
    }

    async fn serve(provider: Provider) -> (Provider, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let provider = Provider {
            base: format!("http://{}", listener.local_addr().unwrap()),
            ..provider
        };
        let state = provider.clone();
        let app = Router::new()
            .route(
                "/.well-known/oauth-protected-resource",
                get(|State(p): State<Provider>| async move {
                    let resource = if p.wrong_resource {
                        "https://elsewhere.example".to_string()
                    } else {
                        p.base.clone()
                    };
                    Json(json!({"resource": resource, "authorization_servers": [p.issuer()]}))
                }),
            )
            .route(
                "/.well-known/oauth-authorization-server/tenant",
                get(|State(p): State<Provider>| async move {
                    if p.only_openid {
                        StatusCode::NOT_FOUND.into_response()
                    } else {
                        Json(p.metadata()).into_response()
                    }
                }),
            )
            .route(
                "/tenant/.well-known/openid-configuration",
                get(|State(p): State<Provider>| async move { Json(p.metadata()) }),
            )
            .with_state(state);
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (provider, task)
    }

    async fn discover_from(provider: Provider) -> Result<(String, String), String> {
        let (provider, task) = serve(provider).await;
        let url = format!("{}/projects/demo/mcp", provider.base);
        let result = discover_with(&http_client().unwrap(), &url, any_url).await;
        task.abort();
        result.map(|(resource, metadata)| (resource.resource, metadata.issuer))
    }

    #[tokio::test]
    async fn discovery_finds_the_issuer_through_oauth_metadata_or_the_openid_fallback() {
        for only_openid in [false, true] {
            let (resource, issuer) = discover_from(Provider {
                only_openid,
                ..Provider::default()
            })
            .await
            .unwrap();
            assert!(resource.starts_with("http://127.0.0.1:"));
            assert_eq!(issuer, format!("{resource}/tenant"));
        }
    }

    #[tokio::test]
    async fn discovery_rejects_a_foreign_resource_a_mismatched_issuer_and_no_pkce() {
        let cases = [
            (
                Provider {
                    wrong_resource: true,
                    ..Provider::default()
                },
                "does not match server origin",
            ),
            (
                Provider {
                    wrong_issuer: true,
                    ..Provider::default()
                },
                "does not match the advertised issuer",
            ),
            (
                Provider {
                    wrong_issuer: true,
                    only_openid: true,
                    ..Provider::default()
                },
                "does not match the advertised issuer",
            ),
            (
                Provider {
                    no_s256: true,
                    ..Provider::default()
                },
                "PKCE S256",
            ),
        ];
        for (provider, expected) in cases {
            let error = discover_from(provider).await.unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
    }

    #[tokio::test]
    async fn discovery_requires_an_https_project_mcp_url() {
        let client = http_client().unwrap();
        for url in [
            "http://ax.example/projects/demo/mcp",
            "https://ax.example/other",
            "https://user:pw@ax.example/projects/demo/mcp",
        ] {
            assert!(
                discover_with(&client, url, https_url).await.is_err(),
                "{url}"
            );
        }
    }

    fn connection(token_endpoint: &str, expires_at: u64) -> Connection {
        Connection {
            url: "http://127.0.0.1:9/projects/demo/mcp".into(),
            client_id: "native".into(),
            issuer: "https://issuer.example/".into(),
            resource: "https://ax.example.com".into(),
            token_endpoint: token_endpoint.into(),
            revocation_endpoint: None,
            expires_at,
            users: Vec::new(),
        }
    }

    fn tokens(refresh: Option<&str>) -> Tokens {
        Tokens {
            access_token: "stored-access".into(),
            refresh_token: refresh.map(str::to_owned),
        }
    }

    fn never_saved(_: Connection, _: &Tokens) -> Result<(), String> {
        panic!("nothing is renewed")
    }

    #[tokio::test]
    async fn a_stored_token_is_used_until_thirty_seconds_before_it_expires() {
        let client = http_client().unwrap();
        // Port 9 (discard) is not served: any network use would fail.
        let unreachable = "http://127.0.0.1:9/token";
        let fresh = credentials::now() + EXPIRY_MARGIN + 60;
        let token = current_or_renewed(
            &client,
            connection(unreachable, fresh),
            tokens(Some("r")),
            false,
            never_saved,
        )
        .await;
        assert_eq!(token.map(|t| t.value).as_deref(), Ok("stored-access"));
        for (expires_at, force) in [
            (credentials::now() + EXPIRY_MARGIN - 1, false),
            (fresh, true),
        ] {
            let error = current_or_renewed(
                &client,
                connection(unreachable, expires_at),
                tokens(Some("r")),
                force,
                never_saved,
            )
            .await
            .unwrap_err();
            assert!(error.contains("Cannot refresh"), "{error}");
        }
    }

    #[tokio::test]
    async fn an_expired_sign_in_without_a_refresh_token_asks_to_reconnect() {
        let error = current_or_renewed(
            &http_client().unwrap(),
            connection("http://127.0.0.1:9/token", 1),
            tokens(None),
            false,
            never_saved,
        )
        .await
        .unwrap_err();
        assert!(error.contains("reconnect"), "{error}");
    }

    #[tokio::test]
    async fn logout_revokes_the_refresh_token_or_else_the_access_token() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen: Arc<Mutex<Vec<HashMap<String, String>>>> = Arc::default();
        let sink = seen.clone();
        let app = Router::new()
            .route(
                "/revoke",
                post(move |Form(form): Form<HashMap<String, String>>| {
                    let sink = sink.clone();
                    async move {
                        sink.lock().await.push(form);
                        StatusCode::OK
                    }
                }),
            )
            .route("/broken", post(|| async { StatusCode::BAD_REQUEST }));
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = http_client().unwrap();
        let endpoint = format!("{base}/revoke");
        assert!(revoke_at_provider(&client, &endpoint, "native", tokens(Some("refresh"))).await);
        assert!(revoke_at_provider(&client, &endpoint, "native", tokens(None)).await);
        assert!(
            !revoke_at_provider(&client, &format!("{base}/broken"), "native", tokens(None)).await
        );
        let seen = seen.lock().await;
        assert_eq!(seen[0]["token"], "refresh");
        assert_eq!(seen[0]["client_id"], "native");
        assert_eq!(seen[1]["token"], "stored-access");
        task.abort();
    }
}

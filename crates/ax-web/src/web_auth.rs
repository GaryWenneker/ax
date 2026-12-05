//! Optional human authentication for Command Center. Client/MCP/replica principals
//! remain separate from short-lived browser sessions.
use crate::workspace_state::WebHub;
use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use ax_global_db::access;
use axum::{
    extract::{ConnectInfo, Path, Request, State},
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::Deserialize;
use sqlx::SqlitePool;
use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::OnceLock,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;
use uuid::Uuid;
use webauthn_rs::prelude::*;

type ErrorResponse = (StatusCode, Json<serde_json::Value>);
const PUBLIC_LOGIN_DENIED: &str = "Invalid credentials";
const PUBLIC_RECOVERY_DENIED: &str = "Invalid recovery code";
fn err(status: StatusCode, reason: &'static str) -> ErrorResponse {
    (status, Json(serde_json::json!({"error":reason})))
}
/// Logs the cause of a server-side failure and answers with `reason` only:
/// the response names no path, SQL or library error.
fn internal<E: std::fmt::Display>(reason: &'static str) -> impl FnOnce(E) -> ErrorResponse {
    move |error| {
        tracing::error!("web auth: {reason}: {error}");
        err(StatusCode::INTERNAL_SERVER_ERROR, reason)
    }
}
/// A security event that could not be recorded is logged instead of dropped.
fn log_audit<T, E: std::fmt::Display>(result: Result<T, E>) {
    if let Err(error) = result {
        tracing::warn!("web auth: security audit record not written: {error}");
    }
}
fn hash(s: &str) -> String {
    blake3::hash(s.as_bytes()).to_hex().to_string()
}
fn fresh_secret() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}
fn cookie_value(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::COOKIE)?
        .to_str()
        .ok()?
        .split(';')
        .find_map(|part| part.trim().strip_prefix("ax_web_session="))
}
fn local_owner_can_manage_without_session(trusted_local: bool, local: bool) -> bool {
    trusted_local && local
}

/// The person at this computer: a loopback socket peer with no proxy header,
/// on the loopback address. A reverse proxy or tunnel on this computer
/// forwards other people, so its requests need a signed-in session.
fn local_request(headers: &HeaderMap, peer: SocketAddr, port: u16) -> bool {
    crate::request_guard::peer_is_local(Some(peer), headers)
        && crate::local_owner::loopback_browser(headers, port)
}

async fn db() -> Result<SqlitePool, ErrorResponse> {
    crate::global_pool::global_pool().await.map_err(|e| {
        // The cause stays in the log; the response names no path or SQL.
        tracing::error!("global database unavailable: {e}");
        err(StatusCode::INTERNAL_SERVER_ERROR, "Database unavailable")
    })
}
async fn enabled(pool: &SqlitePool) -> Result<bool, ErrorResponse> {
    sqlx::query_scalar::<_, i64>("SELECT enabled FROM web_auth_settings WHERE singleton=1")
        .fetch_optional(pool)
        .await
        .map(|v| v.unwrap_or(0) != 0)
        .map_err(internal("Authentication configuration unavailable"))
}
pub(crate) async fn web_login_enabled(pool: &SqlitePool) -> bool {
    // A database error must never silently disable protection.
    enabled(pool).await.unwrap_or(true)
}
pub(crate) async fn session_member(
    pool: &SqlitePool,
    headers: &HeaderMap,
) -> Option<(String, access::MemberRole)> {
    let token = cookie_value(headers)?;
    if token.len() != 64 || !token.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let token_hash = hash(token);
    let (id, role, last_seen): (String, String, i64) = sqlx::query_as(
        "SELECT s.member_id, m.role, s.last_seen_at FROM web_sessions s
         JOIN team_members m ON m.id=s.member_id
         WHERE s.token_hash=? AND s.revoked_at IS NULL AND m.status='active'
         AND s.expires_at > unixepoch() AND s.last_seen_at > unixepoch()-1800",
    )
    .bind(&token_hash)
    .fetch_optional(pool)
    .await
    .ok()??;
    // The idle timeout counts in minutes, so one write a minute is enough;
    // a write on every request competes for global.db's write lock.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    if now - last_seen >= LAST_SEEN_EVERY_SECS {
        let _ = sqlx::query("UPDATE web_sessions SET last_seen_at=unixepoch() WHERE token_hash=?")
            .bind(&token_hash)
            .execute(pool)
            .await;
    }
    let role = [
        access::MemberRole::Owner,
        access::MemberRole::Approver,
        access::MemberRole::Admin,
        access::MemberRole::Member,
        access::MemberRole::Readonly,
    ]
    .into_iter()
    .find(|r| r.as_str() == role)?;
    Some((id, role))
}
/// How often a session's `last_seen_at` is written.
const LAST_SEEN_EVERY_SECS: i64 = 60;
async fn member_for_session(pool: &SqlitePool, headers: &HeaderMap) -> Option<String> {
    session_member(pool, headers).await.map(|(id, _)| id)
}
/// The active member a sign-in identity names: an exact id first, then an
/// email, then a display name.
async fn resolve_identity<'c, E>(exec: E, identity: &str) -> Result<Option<String>, sqlx::Error>
where
    E: sqlx::Executor<'c, Database = sqlx::Sqlite>,
{
    // Display names are not unique: one that names more than one active
    // member names nobody.
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT id, CASE WHEN id=? THEN 0 WHEN email=? THEN 1 ELSE 2 END AS rank
         FROM team_members WHERE status='active'
         AND (id=? OR email=? OR display_name=?)
         ORDER BY rank, id LIMIT 2",
    )
    .bind(identity)
    .bind(identity)
    .bind(identity)
    .bind(identity)
    .bind(identity)
    .fetch_all(exec)
    .await?;
    Ok(match rows.as_slice() {
        [(id, rank), ..] if *rank < 2 => Some(id.clone()),
        [(id, _)] => Some(id.clone()),
        _ => None,
    })
}
fn trusted_local_mode(hub: &WebHub) -> bool {
    // A TLS/public canonical origin can be proxied into a loopback listener.
    // That cannot act as proof of local Owner identity before sign-in.
    hub.local_only
        && configured_origin_is_local(std::env::var("AX_WEB_AUTH_ORIGIN").ok().as_deref())
}
/// No `AX_WEB_AUTH_ORIGIN`, or one on a loopback host over plain http.
fn configured_origin_is_local(configured: Option<&str>) -> bool {
    configured.is_none_or(|configured| {
        Url::parse(configured).is_ok_and(|url| url.scheme() == "http" && loopback_host(&url))
    })
}
/// `localhost`, `127.0.0.1` or `[::1]`: the hosts a local origin may name.
fn loopback_host(url: &Url) -> bool {
    // `host_str` keeps the brackets of an IPv6 host and normalizes the rest.
    matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
}
async fn require_recent_login(pool: &SqlitePool, headers: &HeaderMap) -> Result<(), ErrorResponse> {
    let token = cookie_value(headers).unwrap_or("");
    let recent: Option<(i64,)> = sqlx::query_as(
        "SELECT 1 FROM web_sessions WHERE token_hash = ? AND revoked_at IS NULL
         AND expires_at > unixepoch() AND authenticated_at >= unixepoch() - 300",
    )
    .bind(hash(token))
    .fetch_optional(pool)
    .await
    .map_err(internal("Session unavailable"))?;
    if recent.is_none() {
        return Err(err(
            StatusCode::FORBIDDEN,
            "Sign in again to make this change",
        ));
    }
    Ok(())
}
async fn require_recent_if_enabled(
    pool: &SqlitePool,
    headers: &HeaderMap,
) -> Result<(), ErrorResponse> {
    if enabled(pool).await? {
        require_recent_login(pool, headers).await?;
    }
    Ok(())
}
async fn browser_member(
    pool: &SqlitePool,
    headers: &HeaderMap,
    peer: SocketAddr,
    hub: &WebHub,
) -> Result<String, ErrorResponse> {
    if let Some(id) = member_for_session(pool, headers).await {
        return Ok(id);
    }
    // The person at this computer can set a password before any web session
    // exists.
    if local_owner_can_manage_without_session(
        trusted_local_mode(hub),
        local_request(headers, peer, hub.port),
    ) {
        return access::list_members(pool)
            .await
            .map_err(internal("Members unavailable"))?
            .into_iter()
            .find(|m| m.role == access::MemberRole::Owner && m.status == "active")
            .map(|m| m.id)
            .ok_or_else(|| err(StatusCode::FORBIDDEN, "Owner missing"));
    }
    Err(err(StatusCode::UNAUTHORIZED, "Sign in required"))
}
async fn require_owner(pool: &SqlitePool, member_id: &str) -> Result<(), ErrorResponse> {
    let owner: Option<(String,)> =
        sqlx::query_as("SELECT role FROM team_members WHERE id=? AND status='active'")
            .bind(member_id)
            .fetch_optional(pool)
            .await
            .map_err(internal("Members unavailable"))?;
    if owner.is_some_and(|(role,)| role == "owner") {
        Ok(())
    } else {
        Err(err(StatusCode::FORBIDDEN, "Owner role required"))
    }
}
/// Session cookie for browser login: `HttpOnly`, `SameSite=Strict`, and `Secure` on HTTPS (or proxied HTTPS).
fn session_cookie(token: &str, secure: bool) -> String {
    format!(
        "ax_web_session={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age=28800{}",
        if secure { "; Secure" } else { "" }
    )
}
fn clear_cookie(secure: bool) -> String {
    format!(
        "ax_web_session=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0{}",
        if secure { "; Secure" } else { "" }
    )
}
fn cookie_response(body: serde_json::Value, cookie: String) -> Response {
    let mut response = Json(body).into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&cookie).expect("valid cookie"),
    );
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}
async fn establish(
    pool: &SqlitePool,
    member_id: &str,
    headers: &HeaderMap,
    secure: bool,
) -> Result<Response, ErrorResponse> {
    if let Some(existing) = cookie_value(headers) {
        let _ = sqlx::query("UPDATE web_sessions SET revoked_at=unixepoch() WHERE token_hash=?")
            .bind(hash(existing))
            .execute(pool)
            .await;
    }
    let token = fresh_secret();
    sqlx::query("INSERT INTO web_sessions (id,token_hash,member_id,expires_at) VALUES (?,?,?,unixepoch()+28800)")
        .bind(Uuid::new_v4().to_string()).bind(hash(&token)).bind(member_id).execute(pool).await
        .map_err(internal("Cannot establish session"))?;
    Ok(cookie_response(
        serde_json::json!({"authenticated":true}),
        session_cookie(&token, secure),
    ))
}
fn page_origin(headers: &HeaderMap) -> Result<Url, ErrorResponse> {
    if let Ok(value) = std::env::var("AX_WEB_AUTH_ORIGIN") {
        return parse_origin(&value);
    }
    if let Some(value) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if let Ok(url) = parse_origin(value) {
            return Ok(url);
        }
    }
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        == Some("https")
        && !host.is_empty()
    {
        return parse_origin(&format!("https://{host}"));
    }
    if host.starts_with("localhost:")
        || host.starts_with("127.0.0.1:")
        || host.starts_with("[::1]:")
    {
        return parse_origin(&format!("http://{host}"));
    }
    origin()
}

/// Whether the request's `Origin` is the page this server serves. That page
/// is `AX_WEB_AUTH_ORIGIN` when set, else the request's own `Host` (checked
/// by [`crate::request_guard::guard`]) over HTTPS, or over HTTP too unless a
/// proxy reports HTTPS. The `Origin` value itself never decides what is
/// trusted, so a sibling subdomain cannot pass.
fn own_page_origin(headers: &HeaderMap, authority: Option<&str>) -> bool {
    let Some(sent) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    if let Ok(value) = std::env::var("AX_WEB_AUTH_ORIGIN") {
        return parse_origin(&value).is_ok_and(|url| sent == url.as_str().trim_end_matches('/'));
    }
    let Some(host) = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .or(authority)
        .filter(|host| !host.is_empty())
    else {
        return false;
    };
    let https_proxy = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        == Some("https");
    sent.eq_ignore_ascii_case(&format!("https://{host}"))
        || (!https_proxy && sent.eq_ignore_ascii_case(&format!("http://{host}")))
}

fn origin() -> Result<Url, ErrorResponse> {
    let value =
        std::env::var("AX_WEB_AUTH_ORIGIN").unwrap_or_else(|_| "http://localhost:7070".to_string());
    parse_origin(&value)
}

fn parse_origin(value: &str) -> Result<Url, ErrorResponse> {
    let url = Url::parse(value)
        .map_err(|_| err(StatusCode::BAD_REQUEST, "Invalid AX_WEB_AUTH_ORIGIN"))?;
    let host = url.host_str().unwrap_or("");
    if host.is_empty()
        || !(url.scheme() == "https" || (url.scheme() == "http" && loopback_host(&url)))
    {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Passkeys require HTTPS or localhost",
        ));
    }
    Ok(url)
}
fn webauthn(headers: &HeaderMap) -> Result<Webauthn, ErrorResponse> {
    let url = page_origin(headers)?;
    let rp_id = url
        .host_str()
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "RP ID missing"))?;
    WebauthnBuilder::new(rp_id, &url)
        .and_then(|builder| builder.build())
        .map_err(internal("WebAuthn configuration invalid"))
}
fn secure_origin(headers: &HeaderMap) -> bool {
    page_origin(headers).is_ok_and(|u| u.scheme() == "https")
}
fn passkey_ceremonies() -> &'static Mutex<HashMap<String, (Instant, Ceremony)>> {
    static STORE: OnceLock<Mutex<HashMap<String, (Instant, Ceremony)>>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(HashMap::new()))
}
/// How long a failed sign-in attempt counts against its keys.
const ATTEMPT_WINDOW: Duration = Duration::from_secs(300);
/// Attempts for one identity from one address within the window.
const ATTEMPTS_PER_IDENTITY: u32 = 5;
/// Attempts from one address within the window, whatever identity they name.
/// Not applied to a reverse proxy or tunnel on this computer: all its clients
/// share its address, so one client could lock everyone out.
const ATTEMPTS_PER_ADDRESS: u32 = 30;
/// Most keys tracked at once. When full, new attempts are refused.
const MAX_TRACKED_KEYS: usize = 10_000;

/// Sign-in attempt counters. An attempt is counted before the password is
/// checked, so parallel requests cannot all pass the limit at once.
#[derive(Default)]
struct AttemptLimiter {
    entries: HashMap<String, (u32, Instant)>,
}

impl AttemptLimiter {
    fn prune(&mut self, now: Instant) {
        self.entries
            .retain(|_, (_, first)| now.saturating_duration_since(*first) < ATTEMPT_WINDOW);
    }

    fn count(&self, key: &str) -> u32 {
        self.entries.get(key).map_or(0, |(count, _)| *count)
    }

    /// Counts one attempt against every `(key, limit)` pair, or against none
    /// when any key is at its limit or the table is full.
    fn reserve(&mut self, keys: &[(&str, u32)], now: Instant) -> bool {
        self.prune(now);
        if keys.iter().any(|(key, limit)| self.count(key) >= *limit) {
            return false;
        }
        let new_keys = keys
            .iter()
            .filter(|(key, _)| !self.entries.contains_key(*key))
            .count();
        if self.entries.len() + new_keys > MAX_TRACKED_KEYS {
            return false;
        }
        for (key, _) in keys {
            self.entries.entry((*key).to_string()).or_insert((0, now)).0 += 1;
        }
        true
    }

    /// A successful sign-in clears its identity key and returns its attempt to
    /// the address.
    fn forgive(&mut self, identity_key: &str, address_key: Option<&str>) {
        self.entries.remove(identity_key);
        let Some(address_key) = address_key else {
            return;
        };
        if let Some(entry) = self.entries.get_mut(address_key) {
            entry.0 = entry.0.saturating_sub(1);
            if entry.0 == 0 {
                self.entries.remove(address_key);
            }
        }
    }
}

fn login_attempts() -> &'static Mutex<AttemptLimiter> {
    static STORE: OnceLock<Mutex<AttemptLimiter>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(AttemptLimiter::default()))
}

/// The rate-limit keys of one sign-in kind (`login` or `recovery`).
struct AttemptKeys {
    identity: String,
    /// `None` for a reverse proxy or tunnel on this computer.
    address: Option<String>,
}

impl AttemptKeys {
    fn limits(&self) -> Vec<(&str, u32)> {
        let mut limits = vec![(self.identity.as_str(), ATTEMPTS_PER_IDENTITY)];
        if let Some(address) = &self.address {
            limits.push((address.as_str(), ATTEMPTS_PER_ADDRESS));
        }
        limits
    }
}

fn attempt_keys(kind: &str, peer: SocketAddr, headers: &HeaderMap, identity: &str) -> AttemptKeys {
    let ip = peer.ip().to_canonical();
    let proxied = crate::request_guard::peer_is_local_proxy(Some(peer), headers);
    AttemptKeys {
        identity: format!("{kind}:{ip}:{}", hash(identity)),
        address: (!proxied).then(|| format!("{kind}-address:{ip}")),
    }
}

async fn reserve_attempt(keys: &AttemptKeys) -> bool {
    login_attempts()
        .lock()
        .await
        .reserve(&keys.limits(), Instant::now())
}

async fn forgive_attempt(keys: &AttemptKeys) {
    login_attempts()
        .lock()
        .await
        .forgive(&keys.identity, keys.address.as_deref());
}

/// Argon2 work at once. Each run takes tens of milliseconds of CPU and about
/// 19 MB, so a burst of sign-ins waits here instead of starving the server.
fn hashing_slots() -> &'static tokio::sync::Semaphore {
    static SLOTS: OnceLock<tokio::sync::Semaphore> = OnceLock::new();
    SLOTS.get_or_init(|| tokio::sync::Semaphore::new(4))
}

/// Runs Argon2 work on the blocking pool, a few at a time, so the async
/// workers keep serving other requests.
async fn run_argon2<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ErrorResponse> {
    let failed = || err(StatusCode::INTERNAL_SERVER_ERROR, "Password check failed");
    let _slot = hashing_slots().acquire().await.map_err(|_| failed())?;
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| failed())
}

/// Checks `password` against a stored Argon2 hash, or against the unusable
/// dummy hash when `digest` is `None` so unknown identities take as long.
async fn verify_password(password: String, digest: Option<String>) -> Result<bool, ErrorResponse> {
    run_argon2(move || {
        let digest = digest.as_deref().unwrap_or_else(|| dummy_password_hash());
        PasswordHash::new(digest).ok().is_some_and(|parsed| {
            Argon2::default()
                .verify_password(password.as_bytes(), &parsed)
                .is_ok()
        })
    })
    .await
}

/// A new Argon2 hash of `password`.
async fn hash_new_password(password: String) -> Result<String, ErrorResponse> {
    run_argon2(move || {
        let salt = SaltString::generate(&mut OsRng);
        Argon2::default()
            .hash_password(password.as_bytes(), &salt)
            .map(|hash| hash.to_string())
    })
    .await?
    .map_err(internal("Password setup failed"))
}
fn dummy_password_hash() -> &'static str {
    static DUMMY: OnceLock<String> = OnceLock::new();
    DUMMY.get_or_init(|| {
        let salt = SaltString::generate(&mut OsRng);
        Argon2::default()
            .hash_password(b"dummy-unusable-password", &salt)
            .expect("argon2 dummy hash")
            .to_string()
    })
}
enum Ceremony {
    Register {
        member_id: String,
        state: PasskeyRegistration,
    },
    Discover {
        state: DiscoverableAuthentication,
    },
}
async fn store_challenge(ceremony: Ceremony) -> String {
    let id = fresh_secret();
    let mut map = passkey_ceremonies().lock().await;
    insert_bounded(&mut map, id.clone(), ceremony, MAX_CEREMONIES);
    id
}
const MAX_CEREMONIES: usize = 1000;
/// Adds one live ceremony, dropping expired ones first.
fn insert_bounded<T>(
    map: &mut std::collections::HashMap<String, (Instant, T)>,
    id: String,
    value: T,
    cap: usize,
) {
    map.retain(|_, (created, _)| created.elapsed() < Duration::from_secs(180));
    // Unauthenticated callers can fill the store; dropping everything would
    // cancel the sign-ins of real users, so only the oldest ones go.
    while map.len() >= cap {
        let Some(oldest) = map
            .iter()
            .min_by_key(|(_, (created, _))| *created)
            .map(|(id, _)| id.clone())
        else {
            break;
        };
        map.remove(&oldest);
    }
    map.insert(id, (Instant::now(), value));
}
async fn consume_challenge(id: &str) -> Option<Ceremony> {
    let (when, state) = passkey_ceremonies().lock().await.remove(id)?;
    (when.elapsed() < Duration::from_secs(180)).then_some(state)
}
#[derive(Deserialize)]
struct PasswordBody {
    identity: String,
    password: String,
}
#[derive(Deserialize)]
struct SetupBody {
    password: String,
}
#[derive(Deserialize)]
struct ConfigBody {
    enabled: bool,
}
#[derive(Deserialize)]
struct CeremonyBody {
    ceremony: String,
    credential: serde_json::Value,
}
#[derive(Deserialize)]
struct AvatarBody {
    image: Option<String>,
}

fn acceptable_avatar(image: &str) -> bool {
    const PREFIX: &str = "data:image/jpeg;base64,";
    let Some(body) = image.strip_prefix(PREFIX) else {
        return false;
    };
    (1..=65_536).contains(&image.len())
        && base64::engine::general_purpose::STANDARD
            .decode(body)
            .is_ok()
}

#[derive(Deserialize)]
struct PasskeyLabel {
    label: String,
}

async fn status(headers: HeaderMap) -> Result<Json<serde_json::Value>, ErrorResponse> {
    let pool = db().await?;
    let canonical_origin = page_origin(&headers)
        .ok()
        .map(|url| url.origin().ascii_serialization());
    Ok(Json(
        serde_json::json!({"enabled":enabled(&pool).await?,"passkeys":canonical_origin.is_some(),"origin":canonical_origin}),
    ))
}
async fn session(headers: HeaderMap) -> Result<Json<serde_json::Value>, ErrorResponse> {
    let pool = db().await?;
    if !enabled(&pool).await? {
        return Ok(Json(
            serde_json::json!({"enabled":false,"authenticated":false}),
        ));
    }
    let id = member_for_session(&pool, &headers)
        .await
        .ok_or_else(|| err(StatusCode::UNAUTHORIZED, "Sign in required"))?;
    let user = access::list_members(&pool)
        .await
        .map_err(internal("Members unavailable"))?
        .into_iter()
        .find(|m| m.id == id)
        .ok_or_else(|| err(StatusCode::UNAUTHORIZED, "Invalid session"))?;
    let mut member = serde_json::to_value(&user).map_err(internal("Members unavailable"))?;
    let avatar = access::member_avatar(&pool, &id)
        .await
        .map_err(internal("Members unavailable"))?;
    member["avatar"] = serde_json::json!(avatar);
    Ok(Json(
        serde_json::json!({"authenticated":true,"member":member}),
    ))
}
async fn setup(
    State(hub): State<WebHub>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<SetupBody>,
) -> Result<Json<serde_json::Value>, ErrorResponse> {
    let pool = db().await?;
    if enabled(&pool).await? {
        return Err(err(StatusCode::FORBIDDEN, "Already enabled"));
    }
    if hub.readonly || !hub.local_only || !local_request(&headers, peer, hub.port) {
        return Err(err(StatusCode::FORBIDDEN, "Local Owner required"));
    }
    if body.password.len() < 12 || body.password.len() > 1024 {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Password must be 12-1024 characters",
        ));
    }
    let owner = access::list_members(&pool)
        .await
        .map_err(internal("Members unavailable"))?
        .into_iter()
        .find(|m| m.role == access::MemberRole::Owner && m.status == "active")
        .ok_or_else(|| err(StatusCode::FORBIDDEN, "Owner required"))?;
    let verifier = hash_new_password(body.password).await?;
    sqlx::query(
        "INSERT INTO web_password_credentials(member_id,password_hash) VALUES (?,?)
                 ON CONFLICT(member_id) DO UPDATE SET password_hash=excluded.password_hash",
    )
    .bind(&owner.id)
    .bind(verifier)
    .execute(&pool)
    .await
    .map_err(internal("Password setup failed"))?;
    Ok(Json(
        serde_json::json!({"configured":true,"member_id":owner.id}),
    ))
}
async fn configure(
    State(hub): State<WebHub>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<ConfigBody>,
) -> Result<Json<serde_json::Value>, ErrorResponse> {
    let pool = db().await?;
    if hub.readonly {
        return Err(err(StatusCode::FORBIDDEN, "Read-only"));
    }
    let current = enabled(&pool).await?;
    let actor = browser_member(&pool, &headers, peer, &hub).await?;
    require_owner(&pool, &actor).await?;
    if !hub.local_only || !local_request(&headers, peer, hub.port) {
        return Err(err(
            StatusCode::FORBIDDEN,
            "Change authentication only at local Command Center",
        ));
    }
    if body.enabled {
        origin()?;
        let count: (i64,) =sqlx::query_as(
            "SELECT COUNT(*) FROM web_password_credentials w JOIN team_members m ON m.id=w.member_id
             WHERE m.role='owner' AND m.status='active'"
        ).fetch_one(&pool).await
            .map_err(internal("Owner credentials unavailable"))?;
        let keys: (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM web_passkeys p JOIN team_members m ON m.id=p.member_id
             WHERE m.role='owner' AND m.status='active' AND p.revoked_at IS NULL",
        )
        .fetch_one(&pool)
        .await
        .map_err(internal("Owner passkeys unavailable"))?;
        if count.0 + keys.0 == 0 {
            return Err(err(
                StatusCode::CONFLICT,
                "Enroll an Owner sign-in method first",
            ));
        }
    }
    if current && !body.enabled {
        // A fresh full authentication is required to disable the guard.
        let recent: Option<(i64,)> = sqlx::query_as(
            "SELECT 1 FROM web_sessions WHERE token_hash=? AND authenticated_at>=unixepoch()-300
             AND revoked_at IS NULL",
        )
        .bind(hash(cookie_value(&headers).unwrap_or("")))
        .fetch_optional(&pool)
        .await
        .map_err(internal("Session unavailable"))?;
        if recent.is_none() {
            return Err(err(
                StatusCode::FORBIDDEN,
                "Reauthenticate before disabling login",
            ));
        }
    }
    let mut transaction = pool
        .begin()
        .await
        .map_err(internal("Cannot update authentication"))?;
    sqlx::query(
        "INSERT INTO web_auth_settings(singleton,enabled) VALUES (1,?)
                 ON CONFLICT(singleton) DO UPDATE SET enabled=excluded.enabled",
    )
    .bind(body.enabled)
    .execute(&mut *transaction)
    .await
    .map_err(internal("Cannot update authentication"))?;
    sqlx::query("UPDATE web_sessions SET revoked_at=unixepoch() WHERE revoked_at IS NULL")
        .execute(&mut *transaction)
        .await
        .map_err(internal("Cannot revoke sessions"))?;
    transaction
        .commit()
        .await
        .map_err(internal("Cannot finalize authentication change"))?;
    log_audit(
        access::audit(
            &pool,
            Some(&actor),
            None,
            "web_auth.config_updated",
            "installation",
            "1",
            &serde_json::json!({"enabled":body.enabled}),
        )
        .await,
    );
    Ok(Json(serde_json::json!({"enabled":body.enabled})))
}
async fn password_login(
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<PasswordBody>,
) -> Result<Response, ErrorResponse> {
    let pool = db().await?;
    if !enabled(&pool).await? {
        return Err(err(StatusCode::CONFLICT, "Login disabled"));
    }
    let identity = body.identity.trim();
    if identity.is_empty() || body.password.len() > 1024 {
        return Err(err(StatusCode::UNAUTHORIZED, PUBLIC_LOGIN_DENIED));
    }
    let keys = attempt_keys("login", peer, &headers, identity);
    if !reserve_attempt(&keys).await {
        return Err(err(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many login attempts",
        ));
    }
    let member = resolve_identity(&pool, identity)
        .await
        .map_err(internal("Sign-in unavailable"))?;
    let row: Option<(String, String)> = match member {
        Some(id) => sqlx::query_as(
            "SELECT member_id, password_hash FROM web_password_credentials WHERE member_id=?",
        )
        .bind(id)
        .fetch_optional(&pool)
        .await
        .map_err(internal("Sign-in unavailable"))?,
        None => None,
    };
    // Always run Argon2, even for unknown identities, to avoid timing
    // differences that disclose account existence.
    let digest = row.as_ref().map(|(_, hash)| hash.clone());
    if !verify_password(body.password, digest).await? {
        return Err(err(StatusCode::UNAUTHORIZED, PUBLIC_LOGIN_DENIED));
    }
    forgive_attempt(&keys).await;
    establish(
        &pool,
        &row.expect("valid account has a password").0,
        &headers,
        secure_origin(&headers),
    )
    .await
}
async fn user_password(
    State(hub): State<WebHub>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(target): Path<String>,
    Json(body): Json<SetupBody>,
) -> Result<Json<serde_json::Value>, ErrorResponse> {
    let pool = db().await?;
    if hub.readonly {
        return Err(err(StatusCode::FORBIDDEN, "Read-only"));
    }
    let actor = browser_member(&pool, &headers, peer, &hub).await?;
    require_owner(&pool, &actor).await?;
    if member_for_session(&pool, &headers).await.is_some() {
        require_recent_if_enabled(&pool, &headers).await?;
    }
    let req_origin = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok());
    let trusted = local_request(&headers, peer, hub.port)
        || origin().is_ok_and(|url| req_origin == Some(url.as_str().trim_end_matches('/')));
    if !trusted {
        return Err(err(StatusCode::FORBIDDEN, "Untrusted request origin"));
    }
    if body.password.len() < 12 || body.password.len() > 1024 {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Password must be 12-1024 characters",
        ));
    }
    let exists: Option<(String,)> =
        sqlx::query_as("SELECT id FROM team_members WHERE id=? AND status='active'")
            .bind(&target)
            .fetch_optional(&pool)
            .await
            .map_err(internal("User lookup failed"))?;
    if exists.is_none() {
        return Err(err(StatusCode::NOT_FOUND, "Active user not found"));
    }
    let verifier = hash_new_password(body.password).await?;
    let mut tx = pool
        .begin()
        .await
        .map_err(internal("Password update failed"))?;
    sqlx::query(
        "INSERT INTO web_password_credentials(member_id,password_hash) VALUES (?,?)
         ON CONFLICT(member_id) DO UPDATE SET password_hash=excluded.password_hash",
    )
    .bind(&target)
    .bind(verifier)
    .execute(&mut *tx)
    .await
    .map_err(internal("Password update failed"))?;
    sqlx::query(
        "UPDATE web_sessions SET revoked_at=unixepoch() WHERE member_id=? AND revoked_at IS NULL",
    )
    .bind(&target)
    .execute(&mut *tx)
    .await
    .map_err(internal("Sessions unavailable"))?;
    tx.commit()
        .await
        .map_err(internal("Password update failed"))?;
    log_audit(
        access::audit(
            &pool,
            Some(&actor),
            None,
            "web_auth.password_reset",
            "member",
            &target,
            &serde_json::json!({}),
        )
        .await,
    );
    Ok(Json(serde_json::json!({"updated":true})))
}
#[derive(Deserialize)]
struct RecoveryLogin {
    identity: String,
    code: String,
}

async fn list_sessions(
    State(hub): State<WebHub>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ErrorResponse> {
    let pool = db().await?;
    let member = browser_member(&pool, &headers, peer, &hub).await?;
    let rows: Vec<(String, i64, i64, i64)> = sqlx::query_as(
        "SELECT id,created_at,last_seen_at,expires_at FROM web_sessions
         WHERE member_id=? AND revoked_at IS NULL AND expires_at>unixepoch()
         ORDER BY created_at DESC LIMIT 100",
    )
    .bind(member)
    .fetch_all(&pool)
    .await
    .map_err(internal("Sessions unavailable"))?;
    let current_hash = hash(cookie_value(&headers).unwrap_or(""));
    let current_id: Option<(String,)> =
        sqlx::query_as("SELECT id FROM web_sessions WHERE token_hash=? AND revoked_at IS NULL")
            .bind(current_hash)
            .fetch_optional(&pool)
            .await
            .map_err(internal("Sessions unavailable"))?;
    let active = current_id.map(|(id,)| id);
    Ok(Json(serde_json::json!({"sessions":rows.into_iter()
        .map(|(id,created_at,last_seen_at,expires_at)|serde_json::json!({
            "id":id,"current":active.as_deref()==Some(id.as_str()),
            "created_at":created_at,"last_seen_at":last_seen_at,"expires_at":expires_at
        })).collect::<Vec<_>>()})))
}
async fn revoke_session(
    State(hub): State<WebHub>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ErrorResponse> {
    if hub.readonly {
        return Err(err(StatusCode::FORBIDDEN, "Read-only"));
    }
    let pool = db().await?;
    let actor = browser_member(&pool, &headers, peer, &hub).await?;
    require_recent_if_enabled(&pool, &headers).await?;
    let result = sqlx::query(
        "UPDATE web_sessions SET revoked_at=unixepoch()
        WHERE id=? AND member_id=? AND revoked_at IS NULL",
    )
    .bind(&id)
    .bind(&actor)
    .execute(&pool)
    .await
    .map_err(internal("Cannot revoke session"))?;
    if result.rows_affected() == 0 {
        return Err(err(StatusCode::NOT_FOUND, "Session unavailable"));
    }
    log_audit(
        access::audit(
            &pool,
            Some(&actor),
            None,
            "web_auth.session_revoked",
            "web_session",
            &id,
            &serde_json::json!({}),
        )
        .await,
    );
    Ok(Json(serde_json::json!({"revoked":true})))
}
async fn rotate_recovery(
    State(hub): State<WebHub>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ErrorResponse> {
    if hub.readonly {
        return Err(err(StatusCode::FORBIDDEN, "Read-only"));
    }
    let pool = db().await?;
    let actor = browser_member(&pool, &headers, peer, &hub).await?;
    require_recent_if_enabled(&pool, &headers).await?;
    let mut tx = pool
        .begin()
        .await
        .map_err(internal("Recovery storage unavailable"))?;
    sqlx::query("DELETE FROM web_recovery_codes WHERE member_id=?")
        .bind(&actor)
        .execute(&mut *tx)
        .await
        .map_err(internal("Recovery storage unavailable"))?;
    let mut codes = Vec::with_capacity(10);
    for _ in 0..10 {
        let code = format!("axr-{}", fresh_secret());
        sqlx::query("INSERT INTO web_recovery_codes (member_id,verifier) VALUES (?,?)")
            .bind(&actor)
            .bind(hash(&code))
            .execute(&mut *tx)
            .await
            .map_err(internal("Recovery storage unavailable"))?;
        codes.push(code);
    }
    tx.commit()
        .await
        .map_err(internal("Recovery storage unavailable"))?;
    log_audit(
        access::audit(
            &pool,
            Some(&actor),
            None,
            "web_auth.recovery_rotated",
            "member",
            &actor,
            &serde_json::json!({"count":10}),
        )
        .await,
    );
    Ok(Json(serde_json::json!({"codes":codes})))
}
async fn recover_login(
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<RecoveryLogin>,
) -> Result<Response, ErrorResponse> {
    let pool = db().await?;
    if !enabled(&pool).await? {
        return Err(err(StatusCode::CONFLICT, "Sign-in disabled"));
    }
    let identity = body.identity.trim();
    if !body.code.starts_with("axr-") || body.code.len() > 100 || identity.is_empty() {
        return Err(err(StatusCode::UNAUTHORIZED, PUBLIC_RECOVERY_DENIED));
    }
    let keys = attempt_keys("recovery", peer, &headers, identity);
    if !reserve_attempt(&keys).await {
        return Err(err(StatusCode::TOO_MANY_REQUESTS, "Too many attempts"));
    }
    let verifier = hash(&body.code);
    let mut tx = pool
        .begin()
        .await
        .map_err(internal("Recovery unavailable"))?;
    let member: Option<(String,)> = resolve_identity(&mut *tx, identity)
        .await
        .map_err(internal("Recovery unavailable"))?
        .map(|id| (id,));
    let code_holder: Option<(String,)> = sqlx::query_as(
        "SELECT member_id FROM web_recovery_codes
         WHERE verifier=? AND consumed_at IS NULL LIMIT 1",
    )
    .bind(&verifier)
    .fetch_optional(&mut *tx)
    .await
    .map_err(internal("Recovery unavailable"))?;
    let member_id = match (member, code_holder) {
        (Some((id,)), Some((code_member,))) if id == code_member => id,
        _ => return Err(err(StatusCode::UNAUTHORIZED, PUBLIC_RECOVERY_DENIED)),
    };
    let updated = sqlx::query(
        "UPDATE web_recovery_codes SET consumed_at=unixepoch()
        WHERE member_id=? AND verifier=? AND consumed_at IS NULL",
    )
    .bind(&member_id)
    .bind(&verifier)
    .execute(&mut *tx)
    .await
    .map_err(internal("Recovery unavailable"))?;
    if updated.rows_affected() != 1 {
        return Err(err(StatusCode::UNAUTHORIZED, PUBLIC_RECOVERY_DENIED));
    }
    tx.commit()
        .await
        .map_err(internal("Recovery unavailable"))?;
    log_audit(
        access::audit(
            &pool,
            Some(&member_id),
            None,
            "web_auth.recovery_used",
            "member",
            &member_id,
            &serde_json::json!({}),
        )
        .await,
    );
    forgive_attempt(&keys).await;
    establish(&pool, &member_id, &headers, secure_origin(&headers)).await
}
async fn logout(headers: HeaderMap) -> Result<Response, ErrorResponse> {
    let pool = db().await?;
    if let Some(token) = cookie_value(&headers) {
        sqlx::query("UPDATE web_sessions SET revoked_at=unixepoch() WHERE token_hash=?")
            .bind(hash(token))
            .execute(&pool)
            .await
            .map_err(internal("Logout failed"))?;
    }
    Ok(cookie_response(
        serde_json::json!({"authenticated":false}),
        clear_cookie(secure_origin(&headers)),
    ))
}
async fn passkeys(
    State(hub): State<WebHub>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ErrorResponse> {
    let pool = db().await?;
    let actor = browser_member(&pool, &headers, peer, &hub).await?;
    let rows: Vec<(String,String,String,Option<i64>)> = sqlx::query_as(
        "SELECT id,label,created_at,revoked_at FROM web_passkeys WHERE member_id=? ORDER BY created_at"
    ).bind(actor).fetch_all(&pool).await
        .map_err(internal("Passkeys unavailable"))?;
    Ok(Json(
        serde_json::json!({"passkeys":rows.into_iter().map(|(id,label,created_at,revoked_at)|
        serde_json::json!({"id":id,"label":label,"created_at":created_at,"revoked":revoked_at.is_some()})).collect::<Vec<_>>()}),
    ))
}
async fn register_start(
    State(hub): State<WebHub>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ErrorResponse> {
    if hub.readonly {
        return Err(err(StatusCode::FORBIDDEN, "Read-only"));
    }
    let pool = db().await?;
    let actor = browser_member(&pool, &headers, peer, &hub).await?;
    require_recent_if_enabled(&pool, &headers).await?;
    let user = access::list_members(&pool)
        .await
        .map_err(internal("Members unavailable"))?
        .into_iter()
        .find(|m| m.id == actor)
        .ok_or_else(|| err(StatusCode::FORBIDDEN, "Unknown user"))?;
    let user_id = Uuid::parse_str(&actor).unwrap_or_else(|_| {
        let digest = blake3::hash(actor.as_bytes());
        Uuid::from_bytes(digest.as_bytes()[..16].try_into().expect("16 bytes"))
    });
    let (options, state) = webauthn(&headers)?
        .start_passkey_registration(
            user_id,
            user.email.as_deref().unwrap_or(&user.display_name),
            &user.display_name,
            None,
        )
        .map_err(|_| err(StatusCode::BAD_REQUEST, "Cannot start passkey registration"))?;
    let ceremony = store_challenge(Ceremony::Register {
        member_id: actor,
        state,
    })
    .await;
    Ok(Json(
        serde_json::json!({"ceremony":ceremony,"options":options}),
    ))
}
async fn register_finish(
    State(hub): State<WebHub>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<CeremonyBody>,
) -> Result<Json<serde_json::Value>, ErrorResponse> {
    if hub.readonly {
        return Err(err(StatusCode::FORBIDDEN, "Read-only"));
    }
    let pool = db().await?;
    let actor = browser_member(&pool, &headers, peer, &hub).await?;
    require_recent_if_enabled(&pool, &headers).await?;
    let state = match consume_challenge(&body.ceremony).await {
        Some(Ceremony::Register { member_id, state }) if member_id == actor => state,
        _ => {
            return Err(err(
                StatusCode::BAD_REQUEST,
                "Registration expired or invalid",
            ))
        }
    };
    let credential: RegisterPublicKeyCredential = serde_json::from_value(body.credential)
        .map_err(|_| err(StatusCode::BAD_REQUEST, "Malformed registration"))?;
    let passkey = webauthn(&headers)?
        .finish_passkey_registration(&credential, &state)
        .map_err(|_| err(StatusCode::BAD_REQUEST, "Passkey registration rejected"))?;
    let id = fresh_secret();
    sqlx::query(
        "INSERT INTO web_passkeys(id,member_id,credential_id,credential_json,label)
                 VALUES (?,?,?,?,?)",
    )
    .bind(&id)
    .bind(&actor)
    .bind(URL_SAFE_NO_PAD.encode(passkey.cred_id()))
    .bind(serde_json::to_string(&passkey).map_err(internal("Passkey storage failed"))?)
    .bind("Passkey")
    .execute(&pool)
    .await
    .map_err(|_| err(StatusCode::CONFLICT, "Passkey already registered"))?;
    log_audit(
        access::audit(
            &pool,
            Some(&actor),
            None,
            "web_auth.passkey_added",
            "passkey",
            &id,
            &serde_json::json!({}),
        )
        .await,
    );
    Ok(Json(serde_json::json!({"id":id,"created":true})))
}
fn discoverable_challenge(mut options: RequestChallengeResponse) -> serde_json::Value {
    options.mediation = None;
    options.public_key.allow_credentials.clear();
    let mut value = serde_json::to_value(&options).unwrap_or_else(|_| serde_json::json!({}));
    if let Some(public_key) = value
        .get_mut("publicKey")
        .and_then(|item| item.as_object_mut())
    {
        if public_key
            .get("allowCredentials")
            .and_then(|item| item.as_array())
            .is_some_and(|items| items.is_empty())
        {
            public_key.remove("allowCredentials");
        }
    }
    value
}

async fn auth_start(headers: HeaderMap) -> Result<Json<serde_json::Value>, ErrorResponse> {
    let pool = db().await?;
    if !enabled(&pool).await? {
        return Err(err(StatusCode::CONFLICT, "Login disabled"));
    }
    let (options, state) = webauthn(&headers)?
        .start_discoverable_authentication()
        .map_err(|_| err(StatusCode::BAD_REQUEST, "Cannot start passkey sign-in"))?;
    let ceremony = store_challenge(Ceremony::Discover { state }).await;
    Ok(Json(serde_json::json!({
        "ceremony": ceremony,
        "options": discoverable_challenge(options),
    })))
}
async fn auth_finish(
    headers: HeaderMap,
    Json(body): Json<CeremonyBody>,
) -> Result<Response, ErrorResponse> {
    let pool = db().await?;
    if !enabled(&pool).await? {
        return Err(err(StatusCode::CONFLICT, "Login disabled"));
    }
    let ceremony = consume_challenge(&body.ceremony).await;
    let credential: PublicKeyCredential = serde_json::from_value(body.credential)
        .map_err(|_| err(StatusCode::BAD_REQUEST, "Malformed assertion"))?;
    let (member_id, verified, mut passkey, record_id) = match ceremony {
        Some(Ceremony::Discover { state }) => {
            let id = URL_SAFE_NO_PAD.encode(credential.get_credential_id());
            let stored: Option<(String, String, String)> = sqlx::query_as(
                "SELECT p.id, p.credential_json, p.member_id
                 FROM web_passkeys p
                 JOIN team_members m ON m.id = p.member_id
                 WHERE p.credential_id=? AND p.revoked_at IS NULL AND m.status='active'",
            )
            .bind(&id)
            .fetch_optional(&pool)
            .await
            .map_err(internal("Credential lookup failed"))?;
            let (record_id, json, member_id) =
                stored.ok_or_else(|| err(StatusCode::UNAUTHORIZED, "No available passkey"))?;
            let passkey: Passkey =
                serde_json::from_str(&json).map_err(internal("Stored key malformed"))?;
            let verified = webauthn(&headers)?
                .finish_discoverable_authentication_v2(&credential, state, &passkey)
                .map_err(|_| err(StatusCode::UNAUTHORIZED, "Passkey assertion rejected"))?;
            (member_id, verified, passkey, record_id)
        }
        _ => {
            return Err(err(
                StatusCode::BAD_REQUEST,
                "Authentication expired or invalid",
            ))
        }
    };
    if !verified.user_verified() {
        return Err(err(StatusCode::UNAUTHORIZED, "User verification required"));
    }
    if passkey.update_credential(&verified).is_none() {
        return Err(err(StatusCode::UNAUTHORIZED, "Passkey identity mismatch"));
    }
    sqlx::query("UPDATE web_passkeys SET credential_json=?,last_used_at=unixepoch() WHERE id=?")
        .bind(serde_json::to_string(&passkey).map_err(internal("Cannot update passkey"))?)
        .bind(record_id)
        .execute(&pool)
        .await
        .map_err(internal("Cannot update passkey"))?;
    establish(&pool, &member_id, &headers, secure_origin(&headers)).await
}
/// Atomically revoke an authenticator only if the last active Owner keeps
/// another viable sign-in method.
async fn revoke_passkey_in_db(
    pool: &SqlitePool,
    actor: &str,
    id: &str,
) -> Result<bool, ErrorResponse> {
    let result = sqlx::query(
        "UPDATE web_passkeys SET revoked_at=unixepoch()
         WHERE id=? AND member_id=? AND revoked_at IS NULL
           AND (NOT EXISTS (
                    SELECT 1 FROM team_members WHERE id=? AND role='owner' AND status='active'
                ) OR EXISTS (
                    SELECT 1 FROM web_password_credentials WHERE member_id=?
                ) OR EXISTS (
                    SELECT 1 FROM web_passkeys AS other
                    WHERE other.member_id=? AND other.id!=? AND other.revoked_at IS NULL
                ))",
    )
    .bind(id)
    .bind(actor)
    .bind(actor)
    .bind(actor)
    .bind(actor)
    .bind(id)
    .execute(pool)
    .await
    .map_err(internal("Cannot revoke passkey"))?;
    Ok(result.rows_affected() == 1)
}
async fn remove_key(
    State(hub): State<WebHub>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ErrorResponse> {
    if hub.readonly {
        return Err(err(StatusCode::FORBIDDEN, "Read-only"));
    }
    let pool = db().await?;
    let actor = browser_member(&pool, &headers, peer, &hub).await?;
    require_recent_if_enabled(&pool, &headers).await?;
    if !revoke_passkey_in_db(&pool, &actor, &id).await? {
        return Err(err(
            StatusCode::CONFLICT,
            "Passkey not found or final Owner login method",
        ));
    }
    log_audit(
        access::audit(
            &pool,
            Some(&actor),
            None,
            "web_auth.passkey_revoked",
            "passkey",
            &id,
            &serde_json::json!({}),
        )
        .await,
    );
    Ok(Json(serde_json::json!({"revoked":true})))
}
async fn rename_key(
    State(hub): State<WebHub>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<PasskeyLabel>,
) -> Result<Json<serde_json::Value>, ErrorResponse> {
    if hub.readonly {
        return Err(err(StatusCode::FORBIDDEN, "Read-only"));
    }
    let pool = db().await?;
    let actor = browser_member(&pool, &headers, peer, &hub).await?;
    if body.label.trim().is_empty() || body.label.len() > 80 {
        return Err(err(StatusCode::BAD_REQUEST, "Invalid label"));
    }
    let result = sqlx::query(
        "UPDATE web_passkeys SET label=? WHERE id=? AND member_id=? AND revoked_at IS NULL",
    )
    .bind(body.label.trim())
    .bind(id)
    .bind(actor)
    .execute(&pool)
    .await
    .map_err(internal("Cannot rename passkey"))?;
    if result.rows_affected() != 1 {
        return Err(err(StatusCode::NOT_FOUND, "Passkey not found"));
    }
    Ok(Json(serde_json::json!({"updated":true})))
}
async fn save_avatar(
    State(hub): State<WebHub>,
    headers: HeaderMap,
    Json(body): Json<AvatarBody>,
) -> Result<Json<serde_json::Value>, ErrorResponse> {
    if hub.readonly {
        return Err(err(StatusCode::FORBIDDEN, "Read-only"));
    }
    let pool = db().await?;
    let id = member_for_session(&pool, &headers)
        .await
        .ok_or_else(|| err(StatusCode::UNAUTHORIZED, "Sign in required"))?;
    let image = match body.image.as_deref() {
        None | Some("") => None,
        Some(value) if acceptable_avatar(value) => Some(value),
        Some(_) => return Err(err(StatusCode::BAD_REQUEST, "Invalid photo")),
    };
    access::set_member_avatar(&pool, &id, image)
        .await
        .map_err(internal("Cannot save photo"))?;
    Ok(Json(serde_json::json!({"saved": true})))
}

/// Public paths and machine principals retain their existing authentication.
fn excluded(path: &str) -> bool {
    path == "/api/web-auth/status"
        || path == "/api/web-auth/session"
        || path == "/api/web-auth/avatar"
        || path == "/api/web-auth/login"
        || path == "/api/web-auth/logout"
        || path == "/api/web-auth/passkeys/authentication/start"
        || path == "/api/web-auth/passkeys/authentication/finish"
        || path == "/api/web-auth/setup"
        || path == "/api/web-auth/config"
        || path == "/api/web-auth/recovery/login"
        || path == "/api/web-auth/recovery/rotate"
        || path == "/api/web-auth/sessions"
        || path.starts_with("/api/web-auth/sessions/")
        || path.starts_with("/api/web-auth/users/")
        || path == "/api/web-auth/passkeys"
        || path.starts_with("/api/web-auth/passkeys/")
        || path.starts_with("/mcp")
        || path.starts_with("/api/share")
}

fn is_vault_path(path: &str) -> bool {
    path == "/dav"
        || path.starts_with("/dav/")
        || path == "/ax"
        || path.starts_with("/ax/")
        || path == "/api/dav"
        || path.starts_with("/api/dav/")
}
pub async fn gate(State(hub): State<WebHub>, mut req: Request, next: Next) -> Response {
    let path = req.uri().path();
    // All JSON data routes require the gate. The static SPA shell itself can
    // load to display a login without exposing any indexed project data, so
    // it is served before any database work and even when global.db is down.
    if excluded(path) || (!is_vault_path(path) && !path.starts_with("/api/") && path != "/api") {
        return next.run(req).await;
    }
    // Client credentials (`axc_`) are not browser sessions. The share-token
    // middleware inside this gate authenticates them and applies their scopes
    // (`http_scope`), whether or not web login is on.
    let bearer = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|value| value.starts_with("Bearer axc_"));
    if bearer && path.starts_with("/api/") {
        return next.run(req).await;
    }
    let pool = match db().await {
        Ok(pool) => pool,
        Err((s, j)) => return (s, j).into_response(),
    };
    let active = match enabled(&pool).await {
        Ok(value) => value,
        Err((s, j)) => return (s, j).into_response(),
    };
    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|v| v.0);
    // Login is opt-in. Until an Owner turns it on, APIs keep their existing
    // access rules. A public host must not be locked until that setup exists.
    if !active {
        return next.run(req).await;
    }
    let share_token = std::env::var("AX_SHARE_TOKEN").ok();
    if is_vault_path(path)
        && crate::share_auth::request_has_share_token(
            req.headers(),
            req.uri().query(),
            share_token.as_deref(),
        )
    {
        return next.run(req).await;
    }
    let Some((member_id, role)) = session_member(&pool, req.headers()).await else {
        return err(StatusCode::UNAUTHORIZED, "Sign in required").into_response();
    };
    if req.method() != Method::GET && req.method() != Method::HEAD {
        // Reject mutations from any other page, same-site ones included.
        // The local Command Center accepts either loopback spelling.
        let local_origin = peer.is_some_and(|addr| local_request(req.headers(), addr, hub.port));
        if !local_origin
            && !own_page_origin(req.headers(), req.uri().authority().map(|a| a.as_str()))
        {
            return err(StatusCode::FORBIDDEN, "Untrusted request origin").into_response();
        }
    }
    // Coarse Command Center permissions are enforced here before resource-level ACLs.
    // All write operations require a writable human role, and management APIs
    // require Admin or Owner. Client token scopes remain independent.
    // Routes that act on this computer (agent CLIs and their terminal,
    // language servers, OS drive mounts, sign-in setup) are management too.
    let admin_path = path == "/api/agent"
        || path.starts_with("/api/agent/")
        || path.starts_with("/api/lsp/")
        || path == "/api/dav/mount"
        || path.starts_with("/api/dav/mount/")
        || path.starts_with("/api/auth/microsoft")
        || path.starts_with("/api/remote-mcp/")
        || path.starts_with("/api/access/")
        || path.starts_with("/api/ops/")
        || path.starts_with("/api/ship/")
        || path.starts_with("/api/workspace/")
        || path.starts_with("/api/plugins/")
        || path.starts_with("/api/policy/share")
        || path.starts_with("/api/vault/")
        || path.starts_with("/api/actions/");
    if admin_path && !role.permits("admin:team") {
        return err(StatusCode::FORBIDDEN, "Administrative role required").into_response();
    }
    // A WebSocket opens with GET but carries a live session that can change
    // things, so it counts as a write.
    let websocket = req
        .headers()
        .get(header::UPGRADE)
        .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"websocket"));
    let write = websocket || (req.method() != Method::GET && req.method() != Method::HEAD);
    if write && !role.permits("memory:write") {
        return err(StatusCode::FORBIDDEN, "Write permission required").into_response();
    }
    req.extensions_mut().insert(member_id);
    req.extensions_mut().insert(SignedIn);
    next.run(req).await
}

/// Set by [`gate`] on a request that passed web sign-in and its role rules.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SignedIn;
async fn no_store(req: Request, next: Next) -> Response {
    let mut response = next.run(req).await;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}
pub fn router(hub: WebHub) -> Router {
    Router::new()
        .route("/status", get(status))
        .route("/session", get(session))
        .route("/avatar", post(save_avatar))
        .route("/setup", post(setup))
        .route("/config", post(configure))
        .route("/login", post(password_login))
        .route("/logout", post(logout))
        .route("/recovery/login", post(recover_login))
        .route("/recovery/rotate", post(rotate_recovery))
        .route("/sessions", get(list_sessions))
        .route("/sessions/{id}", axum::routing::delete(revoke_session))
        .route("/users/{id}/password", post(user_password))
        .route("/passkeys", get(passkeys))
        .route("/passkeys/registration/start", post(register_start))
        .route("/passkeys/registration/finish", post(register_finish))
        .route("/passkeys/authentication/start", post(auth_start))
        .route("/passkeys/authentication/finish", post(auth_finish))
        .route(
            "/passkeys/{id}",
            axum::routing::delete(remove_key).patch(rename_key),
        )
        .layer(axum::middleware::from_fn(no_store))
        .with_state(hub)
}
#[cfg(test)]
mod tests {
    use super::*;
    /// `web_passkeys.credential_json` written by webauthn-rs 0.5.5 must still load
    /// and round-trip unchanged, so stored passkeys keep working after upgrades.
    #[test]
    fn passkeys_stored_by_webauthn_0_5_still_load() {
        let stored = r#"{"cred":{"cred_id":"AQIDBAUGBwgJCgsMDQ4PEA","cred":{"type_":"ES256","key":{"EC_EC2":{"curve":"SECP256R1","x":"wn5_bfwXgxX8Bt9jLP6MG-YRXgWFHGgpkEWrlaEayPM","y":"j3u3nBiyFfh1n6JFqzS8_Bo7Bi9nXBM6dWf5ANsIX8Q"}}},"counter":7,"transports":["internal","hybrid"],"user_verified":true,"backup_eligible":true,"backup_state":true,"registration_policy":"required","extensions":{"cred_protect":"Ignored","hmac_create_secret":"NotRequested","appid":"NotRequested","cred_props":{"Unsigned":{"rk":true}}},"attestation":{"data":"None","metadata":"None"},"attestation_format":"none"}}"#;
        let passkey: Passkey = serde_json::from_str(stored).expect("0.5 passkey loads");
        assert_eq!(
            URL_SAFE_NO_PAD.encode(passkey.cred_id()),
            "AQIDBAUGBwgJCgsMDQ4PEA"
        );
        assert_eq!(serde_json::to_string(&passkey).unwrap(), stored);
    }

    #[test]
    fn every_loopback_origin_counts_as_local() {
        assert!(configured_origin_is_local(None));
        for origin in [
            "http://localhost:7070",
            "http://127.0.0.1:7070",
            "http://[::1]:7070",
        ] {
            assert!(configured_origin_is_local(Some(origin)), "{origin}");
            assert!(parse_origin(origin).is_ok(), "{origin}");
        }
        for origin in [
            "https://ax.example.com",
            "http://example.com:7070",
            "http://localhost.example.com:7070",
            "https://localhost:7070",
            "not a url",
        ] {
            assert!(!configured_origin_is_local(Some(origin)), "{origin}");
        }
    }

    #[test]
    fn a_full_ceremony_store_drops_only_the_oldest() {
        let mut map = HashMap::new();
        for n in 0..3u32 {
            insert_bounded(&mut map, format!("c{n}"), n, 3);
        }
        insert_bounded(&mut map, "c3".into(), 3, 3);
        assert_eq!(map.len(), 3);
        assert!(!map.contains_key("c0"), "the oldest ceremony goes");
        for id in ["c1", "c2", "c3"] {
            assert!(map.contains_key(id), "{id} was dropped");
        }
    }

    async fn auth_pool() -> (tempfile::TempDir, SqlitePool) {
        let directory = tempfile::tempdir().unwrap();
        let pool = ax_global_db::open_and_init(&directory.path().join("auth.db"))
            .await
            .unwrap();
        (directory, pool)
    }

    #[tokio::test]
    async fn sign_in_identity_prefers_id_then_email_and_refuses_a_shared_display_name() {
        let (_dir, pool) = auth_pool().await;
        access::bootstrap_owner(&pool, "owner", "Owner", Some("owner@example.com"))
            .await
            .unwrap();
        // Another member whose display name is the owner's email and id.
        access::create_member(
            &pool,
            "m1",
            "owner@example.com",
            None,
            access::MemberRole::Member,
        )
        .await
        .unwrap();
        access::create_member(&pool, "m2", "owner", None, access::MemberRole::Member)
            .await
            .unwrap();
        access::create_member(&pool, "m3", "Sam", None, access::MemberRole::Member)
            .await
            .unwrap();
        access::create_member(&pool, "m4", "Sam", None, access::MemberRole::Member)
            .await
            .unwrap();
        for _ in 0..5 {
            assert_eq!(
                resolve_identity(&pool, "owner@example.com")
                    .await
                    .unwrap()
                    .as_deref(),
                Some("owner")
            );
            assert_eq!(
                resolve_identity(&pool, "owner").await.unwrap().as_deref(),
                Some("owner")
            );
        }
        assert_eq!(resolve_identity(&pool, "Sam").await.unwrap(), None);
        assert_eq!(
            resolve_identity(&pool, "m3").await.unwrap().as_deref(),
            Some("m3")
        );
    }

    #[tokio::test]
    async fn a_session_lookup_writes_last_seen_at_most_once_a_minute() {
        let (_dir, pool) = auth_pool().await;
        access::bootstrap_owner(&pool, "owner", "Owner", None)
            .await
            .unwrap();
        let token = "a".repeat(64);
        sqlx::query(
            "INSERT INTO web_sessions (id,token_hash,member_id,expires_at,last_seen_at)
             VALUES ('s1',?,'owner',unixepoch()+3600,unixepoch()-30)",
        )
        .bind(hash(&token))
        .execute(&pool)
        .await
        .unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            format!("ax_web_session={token}").parse().unwrap(),
        );
        let seen = || async {
            sqlx::query_scalar::<_, i64>("SELECT last_seen_at FROM web_sessions WHERE id='s1'")
                .fetch_one(&pool)
                .await
                .unwrap()
        };
        let before = seen().await;
        let (id, role) = session_member(&pool, &headers).await.expect("signed in");
        assert_eq!((id.as_str(), role), ("owner", access::MemberRole::Owner));
        assert_eq!(seen().await, before, "a fresh session is not rewritten");
        sqlx::query("UPDATE web_sessions SET last_seen_at=unixepoch()-120")
            .execute(&pool)
            .await
            .unwrap();
        let stale = seen().await;
        session_member(&pool, &headers).await.expect("signed in");
        assert!(seen().await > stale, "an older session is refreshed");
    }
    #[test]
    fn attempts_older_than_the_window_are_dropped() {
        let mut limiter = AttemptLimiter::default();
        let start = Instant::now();
        for n in 0..100 {
            let key = format!("login:198.51.100.1:{n}");
            assert!(limiter.reserve(&[(&key, 5)], start));
        }
        assert_eq!(limiter.entries.len(), 100);
        let later = start + ATTEMPT_WINDOW + Duration::from_secs(1);
        assert!(limiter.reserve(&[("login:198.51.100.2:x", 5)], later));
        assert_eq!(limiter.entries.len(), 1, "expired keys are pruned");
    }

    #[test]
    fn a_full_table_refuses_new_keys_but_not_known_ones() {
        let mut limiter = AttemptLimiter::default();
        let now = Instant::now();
        for n in 0..MAX_TRACKED_KEYS {
            limiter.entries.insert(format!("k{n}"), (1, now));
        }
        assert!(!limiter.reserve(&[("new", 5)], now));
        assert!(limiter.reserve(&[("k1", 5)], now));
        assert_eq!(limiter.entries.len(), MAX_TRACKED_KEYS);
    }

    #[test]
    fn a_limited_key_counts_nothing_and_success_forgives() {
        let mut limiter = AttemptLimiter::default();
        let now = Instant::now();
        for _ in 0..5 {
            assert!(limiter.reserve(&[("id", 5), ("ip", 30)], now));
        }
        assert!(!limiter.reserve(&[("id", 5), ("ip", 30)], now));
        assert_eq!(limiter.count("ip"), 5, "a refused attempt is not counted");
        limiter.forgive("id", Some("ip"));
        assert_eq!(limiter.count("id"), 0);
        assert_eq!(limiter.count("ip"), 4);
    }

    /// Behind a tunnel every visitor arrives from 127.0.0.1. Failures under
    /// many identities must not lock sign-in for a different identity.
    #[test]
    fn failures_through_a_local_proxy_do_not_block_other_identities() {
        let peer: SocketAddr = "127.0.0.1:40000".parse().unwrap();
        let mut proxied = HeaderMap::new();
        proxied.insert("cf-connecting-ip", "198.51.100.9".parse().unwrap());
        let mut limiter = AttemptLimiter::default();
        let now = Instant::now();
        for n in 0..ATTEMPTS_PER_ADDRESS * 2 {
            let keys = attempt_keys("login", peer, &proxied, &format!("guess-{}", n % 10));
            assert!(keys.address.is_none());
            limiter.reserve(&keys.limits(), now);
        }
        let owner = attempt_keys("login", peer, &proxied, "owner");
        assert!(limiter.reserve(&owner.limits(), now));
        // A direct peer still has its address-wide limit.
        let direct: SocketAddr = "203.0.113.7:40000".parse().unwrap();
        for n in 0..ATTEMPTS_PER_ADDRESS {
            let keys = attempt_keys("login", direct, &HeaderMap::new(), &format!("u{n}"));
            assert!(limiter.reserve(&keys.limits(), now));
        }
        let next = attempt_keys("login", direct, &HeaderMap::new(), "owner");
        assert!(!limiter.reserve(&next.limits(), now));
    }

    #[tokio::test]
    async fn revoking_two_owner_passkeys_preserves_one() {
        let directory = tempfile::tempdir().unwrap();
        let pool = ax_global_db::open_and_init(&directory.path().join("auth.db"))
            .await
            .unwrap();
        access::bootstrap_owner(&pool, "owner", "Local owner", None)
            .await
            .unwrap();
        for id in ["key-a", "key-b"] {
            sqlx::query(
                "INSERT INTO web_passkeys(id,member_id,credential_id,credential_json)
                VALUES (?, 'owner', ?, '{}')",
            )
            .bind(id)
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        }
        let (left, right) = tokio::join!(
            revoke_passkey_in_db(&pool, "owner", "key-a"),
            revoke_passkey_in_db(&pool, "owner", "key-b")
        );
        assert!(left.unwrap_or(false) || right.unwrap_or(false));
        let still_active: (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM web_passkeys WHERE member_id='owner' AND revoked_at IS NULL",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(
            still_active.0, 1,
            "an active Owner must retain a usable passkey"
        );
        assert!(!revoke_passkey_in_db(&pool, "owner", "key-a").await.unwrap());
        assert!(!revoke_passkey_in_db(&pool, "owner", "key-b").await.unwrap());
    }
    #[test]
    fn discoverable_sign_in_challenge_names_no_account() {
        let url = Url::parse("http://localhost:7070").unwrap();
        let webauthn = WebauthnBuilder::new("localhost", &url)
            .unwrap()
            .build()
            .unwrap();
        let (options, _state) = webauthn.start_discoverable_authentication().unwrap();
        let value = discoverable_challenge(options);
        let public_key = &value["publicKey"];
        assert!(public_key["challenge"]
            .as_str()
            .is_some_and(|challenge| !challenge.is_empty()));
        assert!(public_key.get("allowCredentials").is_none());
        assert!(value.get("mediation").is_none());
    }
    #[test]
    fn public_login_and_recovery_use_single_denial_messages() {
        assert_eq!(PUBLIC_LOGIN_DENIED, "Invalid credentials");
        assert_eq!(PUBLIC_RECOVERY_DENIED, "Invalid recovery code");
        assert!(session_cookie("abc", true).contains("HttpOnly"));
        assert!(session_cookie("abc", true).contains("Secure"));
        assert!(session_cookie("abc", false).contains("HttpOnly"));
        assert!(!session_cookie("abc", false).contains("Secure"));
    }

    #[test]
    fn invalid_origins_and_cookie_parsing() {
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, "localhost:7070".parse().unwrap());
        let peer = "127.0.0.1:23456".parse().unwrap();
        assert!(local_request(&headers, peer, 7070));
        // A proxy on this computer forwarding someone else is not local,
        // even when it sets the loopback Host.
        headers.insert("x-forwarded-for", "203.0.113.7".parse().unwrap());
        assert!(!local_request(&headers, peer, 7070));
        headers.remove("x-forwarded-for");
        headers.insert(header::HOST, "admin.example.com".parse().unwrap());
        headers.insert(header::ORIGIN, "https://admin.example.com".parse().unwrap());
        assert!(!local_request(&headers, peer, 7070));
        assert!(!local_request(&HeaderMap::new(), peer, 7070));
        assert!(!local_request(
            &headers,
            "203.0.113.7:23456".parse().unwrap(),
            7070
        ));
    }

    #[test]
    fn reverse_proxy_browser_needs_a_session_to_set_a_password() {
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, "admin.example.com".parse().unwrap());
        headers.insert(header::ORIGIN, "https://admin.example.com".parse().unwrap());
        headers.insert("x-forwarded-for", "203.0.113.7".parse().unwrap());
        headers.insert("x-forwarded-proto", "https".parse().unwrap());
        let peer = "127.0.0.1:23456".parse().unwrap();
        assert!(!local_request(&headers, peer, 7070));
        let mut tunnel = HeaderMap::new();
        tunnel.insert(header::HOST, "127.0.0.1:7070".parse().unwrap());
        tunnel.insert("x-forwarded-proto", "https".parse().unwrap());
        assert!(!local_request(&tunnel, peer, 7070));
        let mut local = HeaderMap::new();
        local.insert(header::HOST, "127.0.0.1:7070".parse().unwrap());
        assert!(local_request(&local, peer, 7070));
        local.insert("sec-fetch-site", "cross-site".parse().unwrap());
        assert!(!local_request(&local, peer, 7070));
    }
}

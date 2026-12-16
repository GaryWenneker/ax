//! Minimal authenticated HTTP transport for standalone Ax snapshots.
//!
//! The listener defaults to loopback. TLS termination for hosted deployments
//! belongs to a reverse proxy; bind a private interface only by explicit opt-in.

use crate::{
    server_cli,
    server_config::{NodeRole, ServerConfig},
    server_discovery, server_push, server_snapshot,
};
use axum::{
    body::Bytes,
    extract::{ConnectInfo, DefaultBodyLimit, Path as AxumPath, State},
    http::{header, HeaderMap, StatusCode},
    middleware,
    routing::{get, post},
    Json, Router,
};
use sqlx::SqlitePool;
use std::{
    net::{IpAddr, SocketAddr},
    path::Path,
    sync::Arc,
};
use subtle::ConstantTimeEq;
use tokio::sync::Semaphore;

struct StateData {
    config: ServerConfig,
    access_db: SqlitePool,
    exports: Semaphore,
    control: Option<String>,
    shutdown: Option<tokio::sync::watch::Sender<bool>>,
}

fn project_bootstrap_token(config: &ServerConfig, project_id: &str) -> Option<String> {
    let project = config
        .projects
        .iter()
        .find(|project| project.id == project_id)?;
    let token = std::env::var(&project.token_env).ok()?;
    if token.len() < 32 || !token.is_ascii() || token.bytes().any(|b| b.is_ascii_whitespace()) {
        return None;
    }
    Some(token)
}

fn exact_secret(candidate: &str, expected: &str) -> bool {
    candidate.len() == expected.len() && bool::from(candidate.as_bytes().ct_eq(expected.as_bytes()))
}

fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .filter(|token| !token.is_empty())
}

async fn health(State(state): State<Arc<StateData>>) -> Json<serde_json::Value> {
    Json(
        serde_json::json!({"status":"ok", "node_id":state.config.node_id, "role":state.config.role}),
    )
}

/// The public routes of this server as an OpenAPI 3.1 document. It names
/// routes and their answers only: no project, node or key of this server.
fn openapi_document() -> serde_json::Value {
    let project = serde_json::json!({"name": "id", "in": "path", "required": true,
        "description": "Project id", "schema": {"type": "string"}});
    let hash = serde_json::json!({"name": "hash", "in": "path", "required": true,
        "description": "SHA-256 of the chunk, hex", "schema": {"type": "string"}});
    let node = serde_json::json!([{"nodeCredential": []}]);
    let refused = serde_json::json!({
        "401": {"description": "No credential, or one this server does not accept for the project"},
        "403": {"description": "The credential belongs to another node than x-ax-node-id names"},
        "404": {"description": "This node is not a Primary, or a valid node asked for a project it does not hold"}
    });
    let with = |ok: serde_json::Value| {
        let mut responses = refused.clone();
        responses["200"] = ok;
        responses
    };
    serde_json::json!({
        "openapi": "3.1.0",
        "info": {
            "title": "ax server",
            "version": env!("CARGO_PKG_VERSION"),
            "description": "Replication routes of `ax server run`. Every answer carries x-ax-version and x-ax-replication-protocol."
        },
        "components": {"securitySchemes": {
            "nodeCredential": {"type": "http", "scheme": "bearer",
                "description": "The credential a node got at enrollment"},
            "enrollmentKey": {"type": "http", "scheme": "bearer",
                "description": "The project key or a pairing code"}
        }},
        "paths": {
            "/health": {"get": {"operationId": "health", "summary": "Whether the server answers, its node id and role",
                "responses": {"200": {"description": "status, node_id and role"}}}},
            "/openapi.json": {"get": {"operationId": "openapi", "summary": "This document",
                "responses": {"200": {"description": "The OpenAPI document"}}}},
            "/v1/enrollment": {"post": {"operationId": "enroll", "summary": "Pair a Replica and give it its own node credential",
                "security": [{"enrollmentKey": []}],
                "responses": {"200": {"description": "The node credential and the projects it may read"},
                    "401": {"description": "No key, or one this server does not accept"},
                    "404": {"description": "This node does not pair Replicas, or the key opens no project here"}}}},
            "/v1/projects/{id}/snapshot": {"get": {"operationId": "projectSnapshot", "summary": "The project as a snapshot manifest",
                "parameters": [project.clone()], "security": node.clone(),
                "responses": with(serde_json::json!({"description": "The snapshot manifest"}))}},
            "/v1/projects/{id}/exchange": {"post": {"operationId": "projectExchange", "summary": "Send this node's changes and receive the Primary's",
                "parameters": [project.clone()], "security": node.clone(),
                "responses": with(serde_json::json!({"description": "The changes of the Primary"}))}},
            "/v1/projects/{id}/chunks/{hash}": {
                "get": {"operationId": "chunkRead", "summary": "One chunk of a snapshot",
                    "parameters": [project.clone(), hash.clone()], "security": node.clone(),
                    "responses": with(serde_json::json!({"description": "The chunk bytes"}))},
                "put": {"operationId": "chunkWrite", "summary": "Store one chunk of a snapshot",
                    "parameters": [project, hash], "security": node,
                    "responses": with(serde_json::json!({"description": "Stored"}))}
            }
        }
    })
}

async fn openapi() -> Json<serde_json::Value> {
    Json(openapi_document())
}

fn authorize_control(state: &StateData, headers: &HeaderMap) -> Result<(), StatusCode> {
    let expected = state.control.as_deref().ok_or(StatusCode::NOT_FOUND)?;
    let candidate = bearer_token(headers).ok_or(StatusCode::UNAUTHORIZED)?;
    if !exact_secret(candidate, expected) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok(())
}

async fn managed_status(
    State(state): State<Arc<StateData>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, StatusCode> {
    if !control_peer_allowed(peer) {
        return Err(StatusCode::NOT_FOUND);
    }
    authorize_control(&state, &headers)?;
    Ok(Json(
        serde_json::json!({"node_id":state.config.node_id,"cluster_id":state.config.cluster_id,"role":state.config.role}),
    ))
}

async fn managed_stop(
    State(state): State<Arc<StateData>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, StatusCode> {
    if !control_peer_allowed(peer) {
        return Err(StatusCode::NOT_FOUND);
    }
    authorize_control(&state, &headers)?;
    state
        .shutdown
        .as_ref()
        .ok_or(StatusCode::NOT_FOUND)?
        .send(true)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({"stopped":true})))
}

/// Grant a pairing node access to one project.
///
/// The registration write and its `node.registered` audit row happen only
/// when the node is not yet trusted for the project. A trusted grant is a
/// read and nothing more. A revoked node or project grant stays revoked.
pub(crate) async fn ensure_trusted_replica(
    pool: &SqlitePool,
    node_id: &str,
    project_id: &str,
) -> Result<(), String> {
    let granted: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM replication_nodes n
            JOIN node_project_access a ON a.node_id = n.id
         WHERE n.id = ? AND n.trust_state = 'trusted'
           AND a.project_id = ? AND a.revoked_at IS NULL)",
    )
    .bind(node_id)
    .bind(project_id)
    .fetch_one(pool)
    .await
    .map_err(|e| e.to_string())?;
    if granted {
        return Ok(());
    }
    ax_global_db::access::register_trusted_replica(pool, node_id, node_id, None, project_id)
        .await
        .map_err(|e| e.to_string())
}

/// Record the UDP socket a paired replica sends its heartbeats from.
pub(crate) async fn record_replica_endpoint(
    pool: &SqlitePool,
    node_id: &str,
    endpoint: &str,
) -> Result<(), String> {
    sqlx::query(
        "UPDATE replication_nodes SET endpoint = ?, last_seen_at = CURRENT_TIMESTAMP
         WHERE id = ? AND trust_state = 'trusted'",
    )
    .bind(endpoint)
    .bind(node_id)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// The `x-ax-node-id` header when it is a well-formed node id.
fn header_node_id(headers: &HeaderMap) -> Option<&str> {
    headers
        .get("x-ax-node-id")
        .and_then(|value| value.to_str().ok())
        .filter(|value| {
            !value.is_empty()
                && value.len() <= 128
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        })
}

/// Authenticate a replication data request (snapshot, exchange, chunks).
///
/// Only a node's own credential is accepted. The shared project key pairs a
/// node through `/v1/enrollment` and is refused here, so a holder of that key
/// cannot act as a paired node or read data without pairing. A revoke blocks
/// only that node id: the shared key can still pair a new node id, so rotate
/// the project's pairing key to lock its holder out. Returns the
/// authenticated node id.
async fn authorize_project(
    state: &StateData,
    id: &str,
    headers: &HeaderMap,
) -> Result<String, StatusCode> {
    if state.config.role != NodeRole::Primary {
        return Err(StatusCode::NOT_FOUND);
    }
    // The credential is asked for before the project is looked up. Only a
    // caller whose node credential is valid here learns that a project is not
    // held; anyone else gets the answer of a wrong credential, so project ids
    // cannot be probed without access.
    let token = bearer_token(headers).ok_or(StatusCode::UNAUTHORIZED)?;
    if !state.config.projects.iter().any(|project| project.id == id) {
        let known_node = ax_global_db::access::authenticate_node_token(&state.access_db, token)
            .await
            .map_err(|error| {
                tracing::warn!(project = %id, "node authentication failed: {}", error);
                StatusCode::INTERNAL_SERVER_ERROR
            })?
            .is_some();
        return Err(if known_node {
            StatusCode::NOT_FOUND
        } else {
            StatusCode::UNAUTHORIZED
        });
    }
    let node_id = header_node_id(headers);
    let principal =
        ax_global_db::access::authenticate_node_token_for_project(&state.access_db, token, id)
            .await
            .map_err(|error| {
                tracing::warn!(project = %id, "node authentication failed: {}", error);
                StatusCode::INTERNAL_SERVER_ERROR
            })?;
    let Some(principal) = principal else {
        if project_bootstrap_token(&state.config, id)
            .is_some_and(|expected| exact_secret(token, &expected))
        {
            tracing::warn!(
                project = %id,
                node = node_id.unwrap_or("unknown"),
                "a replica sent the shared project key on a data route; it must pair again to get its own credential"
            );
        }
        return Err(StatusCode::UNAUTHORIZED);
    };
    if node_id.is_some_and(|id| id != principal.node_id) {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(principal.node_id)
}

/// Outcome of a pairing request for every project the shared key opens.
struct Enrolled {
    node_id: String,
    projects: Vec<String>,
    credential: Option<String>,
}

/// Pair a node: the shared project key plus the node id, and the node's
/// current credential when it has one.
///
/// A node id that already holds a live credential can enroll again only with
/// that credential, so the shared key cannot take over a paired node. A
/// revoked node stays revoked. A first pairing (or a re-pair after an
/// operator allowed it) issues a new credential.
async fn enroll_node(state: &StateData, headers: &HeaderMap) -> Result<Enrolled, StatusCode> {
    if state.config.role != NodeRole::Primary {
        return Err(StatusCode::NOT_FOUND);
    }
    let token = bearer_token(headers).ok_or(StatusCode::UNAUTHORIZED)?;
    let opened: Vec<&str> = state
        .config
        .projects
        .iter()
        .filter(|project| {
            project_bootstrap_token(&state.config, &project.id)
                .is_some_and(|expected| exact_secret(token, &expected))
        })
        .map(|project| project.id.as_str())
        .collect();
    if opened.is_empty() {
        return Err(StatusCode::FORBIDDEN);
    }
    let node_id = header_node_id(headers).ok_or(StatusCode::UNAUTHORIZED)?;
    let internal = |error: String| {
        tracing::warn!(node = %node_id, "replica enrollment failed: {}", error);
        StatusCode::INTERNAL_SERVER_ERROR
    };
    let presented = match headers
        .get(ax_replication_setup::server_node_credential::CREDENTIAL_HEADER)
        .and_then(|value| value.to_str().ok())
    {
        Some(credential) => {
            ax_global_db::access::authenticate_node_token(&state.access_db, credential)
                .await
                .map_err(|e| internal(e.to_string()))?
        }
        None => None,
    };
    let holds_credential = presented.as_ref().is_some_and(|p| p.node_id == node_id);
    if !holds_credential
        && ax_global_db::access::node_has_live_credential(&state.access_db, node_id)
            .await
            .map_err(|e| internal(e.to_string()))?
    {
        tracing::warn!(node = %node_id, "enrollment refused: the node id is already paired");
        return Err(StatusCode::CONFLICT);
    }
    let mut projects = Vec::new();
    for project in opened {
        match ensure_trusted_replica(&state.access_db, node_id, project).await {
            Ok(()) => projects.push(project.to_owned()),
            Err(error) if error == "replica is blocked" => {
                tracing::warn!(project = %project, node = %node_id, "enrollment refused: replica is blocked");
            }
            Err(error) => return Err(internal(error)),
        }
    }
    if projects.is_empty() {
        return Err(StatusCode::FORBIDDEN);
    }
    let credential = if holds_credential {
        None
    } else {
        // Checked again atomically: a concurrent first pairing may have won.
        let issued = ax_global_db::access::issue_first_node_credential(&state.access_db, node_id)
            .await
            .map_err(|e| internal(e.to_string()))?;
        let Some(issued) = issued else {
            tracing::warn!(node = %node_id, "enrollment refused: the node id was paired concurrently");
            return Err(StatusCode::CONFLICT);
        };
        Some(issued.token)
    };
    Ok(Enrolled {
        node_id: node_id.to_owned(),
        projects,
        credential,
    })
}

async fn snapshot(
    State(state): State<Arc<StateData>>,
    AxumPath(id): AxumPath<String>,
    headers: HeaderMap,
) -> Result<Json<server_snapshot::Snapshot>, StatusCode> {
    let node_id = authorize_project(&state, &id, &headers).await?;
    let _permit = state
        .exports
        .acquire()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    // The published merge leaves out nodes revoked in this server's access
    // database (P14 plan decision 2).
    let result =
        crate::server_exchange::publish_with_access(&state.config, &id, None, &state.access_db)
            .await
            .map_err(|error| {
                tracing::warn!(project = %id, "snapshot export failed: {}", error);
                StatusCode::INTERNAL_SERVER_ERROR
            })?;
    sqlx::query("UPDATE replication_nodes SET last_seen_at = CURRENT_TIMESTAMP WHERE id = ? AND trust_state = 'trusted'")
        .bind(node_id).execute(&state.access_db).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(result))
}

/// Largest exchange body: one snapshot plus room for its JSON framing.
const EXCHANGE_BODY_LIMIT: usize = server_snapshot::MAX_SNAPSHOT_BYTES + 1024 * 1024;

/// Read and parse an exchange body. Called only after the request has been
/// authenticated, so an anonymous peer cannot make the server buffer it.
async fn read_snapshot_body(
    body: axum::body::Body,
) -> Result<server_snapshot::Snapshot, StatusCode> {
    let bytes = axum::body::to_bytes(body, EXCHANGE_BODY_LIMIT)
        .await
        .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;
    serde_json::from_slice(&bytes).map_err(|_| StatusCode::BAD_REQUEST)
}

async fn exchange(
    State(state): State<Arc<StateData>>,
    AxumPath(id): AxumPath<String>,
    headers: HeaderMap,
    body: axum::body::Body,
) -> Result<Json<crate::server_exchange::ExchangeReply>, StatusCode> {
    let node_id = authorize_project(&state, &id, &headers).await?;
    let incoming = read_snapshot_body(body).await?;
    let warning =
        crate::server_replica::peer_warning(&headers).map_err(|_| StatusCode::CONFLICT)?;
    if incoming.primary_node_id != node_id {
        return Err(StatusCode::FORBIDDEN);
    }
    if incoming.schema_version != 3 {
        return Err(StatusCode::CONFLICT);
    }
    server_snapshot::validate(&incoming, &state.config.cluster_id, &id)
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    let _permit = state
        .exports
        .acquire()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let outcome = async {
        let snapshot = crate::server_exchange::publish_with_access(
            &state.config,
            &id,
            Some(&incoming),
            &state.access_db,
        )
        .await?;
        crate::server_data::apply(&state.config, &snapshot).await?;
        let report = crate::server_apply::apply(&state.config, &snapshot).await?;
        Ok::<_, String>((snapshot, report))
    }
    .await;
    if let Some(project) = state.config.projects.iter().find(|p| p.id == id) {
        let status = outcome
            .as_ref()
            .map(|(snapshot, _)| {
                (
                    "full_data_synced; two_way_preserved".into(),
                    snapshot.revision.clone(),
                )
            })
            .map_err(Clone::clone);
        crate::server_replica::record_attempt(&state.config, project, &status, warning.as_deref())
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }
    let (snapshot, report) = outcome.map_err(|error| {
        tracing::warn!(project=%id,"complete node synchronization failed: {}",error);
        StatusCode::CONFLICT
    })?;
    sqlx::query("UPDATE replication_nodes SET last_sync_at=CURRENT_TIMESTAMP,last_seen_at=CURRENT_TIMESTAMP WHERE id=? AND trust_state='trusted'").bind(&node_id).execute(&state.access_db).await.map_err(|_|StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(crate::server_exchange::ExchangeReply {
        snapshot,
        contributed_revision: incoming.revision,
        memory_conflicts: report.conflicts,
    }))
}

async fn enrollment(
    State(state): State<Arc<StateData>>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let enrolled = enroll_node(&state, &headers).await?;
    Ok(Json(
        serde_json::json!({"protocol_version":3,"ax_version":env!("CARGO_PKG_VERSION"),"node_id":enrolled.node_id,"node_credential":enrolled.credential,"cluster_id":state.config.cluster_id,"project_ids":enrolled.projects,"datasets":["graph","source","logs","agent_history","working_context","durable_sessions","structured_logs","memories","rules","skills"]}),
    ))
}
async fn chunk_read(
    State(state): State<Arc<StateData>>,
    AxumPath((id, hash)): AxumPath<(String, String)>,
    headers: HeaderMap,
) -> Result<Bytes, StatusCode> {
    authorize_project(&state, &id, &headers).await?;
    let root = state
        .config
        .projects
        .iter()
        .find(|p| p.id == id)
        .ok_or(StatusCode::NOT_FOUND)?
        .path
        .clone();
    let bytes = tokio::task::spawn_blocking(move || ax_db::replication::read_chunk(&root, &hash))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|_| StatusCode::NOT_FOUND)?;
    Ok(Bytes::from(bytes))
}
async fn chunk_write(
    State(state): State<Arc<StateData>>,
    AxumPath((id, hash)): AxumPath<(String, String)>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<StatusCode, StatusCode> {
    authorize_project(&state, &id, &headers).await?;
    if bytes.len() > ax_db::replication::CHUNK_BYTES {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    let _permit = state
        .exports
        .acquire()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let root = state
        .config
        .projects
        .iter()
        .find(|p| p.id == id)
        .ok_or(StatusCode::NOT_FOUND)?
        .path
        .clone();
    tokio::task::spawn_blocking(move || ax_db::replication::store_chunk(&root, &hash, &bytes))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    Ok(StatusCode::CREATED)
}

/// A specific private or link-local interface address. The wildcard addresses
/// are not private targets: they also listen on every public interface.
fn private_bind(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_unique_local() || ip.is_unicast_link_local(),
    }
}

/// Addresses of this machine's network interfaces, empty when they cannot be listed.
fn local_interface_addresses() -> Vec<IpAddr> {
    if_addrs::get_if_addrs()
        .map(|items| items.into_iter().map(|item| item.ip()).collect())
        .unwrap_or_default()
}

/// Plain HTTP stays on loopback unless `--allow-private-http` is given and the
/// listener reaches private networks only. A wildcard bind (`0.0.0.0` or `::`)
/// is accepted only when every interface address it listens on is private;
/// otherwise the operator binds one private interface address.
fn check_bind(ip: IpAddr, allow_private_http: bool, interfaces: &[IpAddr]) -> Result<(), String> {
    if ip.is_loopback() {
        return Ok(());
    }
    if !allow_private_http {
        return Err("non-loopback bind requires --allow-private-http on a private network; terminate TLS at the reverse proxy".into());
    }
    if ip.is_unspecified() {
        let reached: Vec<IpAddr> = interfaces
            .iter()
            .copied()
            .filter(|address| !address.is_loopback())
            .filter(|address| ip.is_ipv6() || address.is_ipv4())
            .collect();
        if reached.is_empty() {
            return Err(format!("--bind {ip} listens on every interface, and the interface addresses could not be listed; bind one private interface address instead"));
        }
        if let Some(public) = reached.iter().find(|address| !private_bind(**address)) {
            return Err(format!("--bind {ip} listens on every interface, and {public} is not a private address; bind one private interface address instead"));
        }
        return Ok(());
    }
    if !private_bind(ip) {
        return Err(format!("--bind {ip} is not a private address; plain HTTP is allowed on loopback or a private network only, terminate TLS at the reverse proxy"));
    }
    Ok(())
}

/// Control routes on a listener that also accepts other peers answer only
/// connections from this machine.
fn control_peer_allowed(peer: SocketAddr) -> bool {
    match peer.ip() {
        IpAddr::V4(ip) => ip.is_loopback(),
        IpAddr::V6(ip) => {
            ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
    }
}

/// Whether managed control routes need their own loopback listener. A
/// loopback bind serves them itself. A wildcard bind already accepts loopback
/// connections, and a second listener on 127.0.0.1 with the same port makes
/// the wildcard bind fail on Linux, so it serves them too, to loopback peers
/// only. A specific non-loopback address gets a 127.0.0.1 listener.
fn separate_control_listener(managed: bool, bind: SocketAddr) -> bool {
    managed && !bind.ip().is_loopback() && !bind.ip().is_unspecified()
}

fn public_routes() -> Router<Arc<StateData>> {
    let chunks = Router::new()
        .route(
            "/v1/projects/{id}/chunks/{hash}",
            get(chunk_read).put(chunk_write),
        )
        .layer(DefaultBodyLimit::max(ax_db::replication::CHUNK_BYTES));
    Router::new()
        .route("/health", get(health))
        .route("/openapi.json", get(openapi))
        .route("/v1/enrollment", post(enrollment))
        .route("/v1/projects/{id}/snapshot", get(snapshot))
        .route("/v1/projects/{id}/exchange", post(exchange))
        .layer(DefaultBodyLimit::max(EXCHANGE_BODY_LIMIT))
        .merge(chunks)
        .layer(middleware::map_response(
            |mut response: axum::response::Response| async {
                response.headers_mut().insert(
                    "x-ax-version",
                    axum::http::HeaderValue::from_static(env!("CARGO_PKG_VERSION")),
                );
                response.headers_mut().insert(
                    "x-ax-replication-protocol",
                    axum::http::HeaderValue::from_static(crate::server_replica::PROTOCOL),
                );
                response
            },
        ))
}

/// Public routes plus the managed control routes. Serve them with
/// `into_make_service_with_connect_info::<SocketAddr>()`: the control
/// handlers read the peer address.
fn controlled_routes() -> Router<Arc<StateData>> {
    public_routes()
        .route("/managed/status", post(managed_status))
        .route("/managed/stop", post(managed_stop))
}

pub struct RunOptions {
    pub bind: SocketAddr,
    pub allow_private_http: bool,
    pub discovery_port: Option<u16>,
    pub advertise: Option<String>,
    pub sync_interval_seconds: Option<u64>,
    pub push_port: u16,
    pub auto_apply_memories: bool,
    pub managed: bool,
}

/// Start the listener and serve until the process receives shutdown.
pub async fn run(path: &Path, options: RunOptions) -> Result<(), String> {
    let RunOptions {
        bind,
        allow_private_http,
        discovery_port,
        advertise,
        sync_interval_seconds,
        push_port,
        auto_apply_memories,
        managed,
    } = options;
    let config = server_cli::load(path)?;
    let control = if managed {
        let token = std::env::var("AX_COMMAND_CENTER_NODE_CONTROL")
            .map_err(|_| "managed node control credential is missing")?;
        if token.len() < 32
            || token.len() > 4096
            || !token.is_ascii()
            || token
                .bytes()
                .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
        {
            return Err("managed node control credential is invalid".into());
        }
        Some(token)
    } else {
        None
    };
    if auto_apply_memories && config.role != NodeRole::Replica {
        return Err("--auto-apply-memories is only valid for replicas".into());
    }
    if let Some(seconds) = sync_interval_seconds {
        if config.role != NodeRole::Replica {
            return Err("--sync-interval-seconds is only valid for replicas".into());
        }
        if !(5..=86_400).contains(&seconds) {
            return Err("--sync-interval-seconds must be between 5 and 86400".into());
        }
    }
    if discovery_port.is_some() != advertise.is_some() {
        return Err("LAN discovery requires both --discovery-port and --advertise".into());
    }
    if let Some(url) = advertise.as_deref() {
        server_discovery::validate_advertise(&config, url)?;
    }
    let interfaces = if bind.ip().is_unspecified() {
        local_interface_addresses()
    } else {
        Vec::new()
    };
    check_bind(bind.ip(), allow_private_http, &interfaces)?;
    let access_db_path = ax_global_db::global_db_path().map_err(|e| e.to_string())?;
    let access_db = ax_global_db::open_and_init(&access_db_path)
        .await
        .map_err(|e| e.to_string())?;
    ax_global_db::access::record_local_node(
        &access_db,
        &config.node_id,
        if config.role == NodeRole::Primary {
            "primary"
        } else {
            "replica"
        },
        config.primary_url.as_deref(),
    )
    .await
    .map_err(|e| e.to_string())?;
    let announcement = discovery_port.zip(advertise).map(|(port, url)| {
        let node = config.clone();
        tokio::spawn(async move {
            if let Err(error) = server_discovery::announce(node, url, port).await {
                tracing::warn!("discovery announcement stopped: {}", error);
            }
        })
    });
    // UDP notifications can be lost. All replicas have periodic authenticated
    // polling enabled as a fallback even if no --sync-interval-seconds is set.
    // Discovery is never allowed to change the configured primary URL.
    let polling_interval = if config.role == NodeRole::Replica {
        Some(sync_interval_seconds.unwrap_or(60))
    } else {
        None
    };
    let periodic_sync = polling_interval.map(|seconds| {
        let config_path = path.to_path_buf();
        tokio::spawn(async move {
            loop {
                if let Err(error) =
                    crate::server_replica::sync_with_apply(&config_path, auto_apply_memories).await
                {
                    tracing::warn!("periodic replica synchronization failed: {}", error);
                }
                tokio::time::sleep(std::time::Duration::from_secs(seconds)).await;
            }
        })
    });
    // A signed UDP registration records the replica's actual source socket.
    // The primary sends signed change hints to live registrations only.
    let push_task = if push_port == 0 {
        None
    } else {
        let node = config.clone();
        let config_path = path.to_path_buf();
        Some(tokio::spawn(async move {
            let result = match node.role {
                NodeRole::Primary => server_push::primary(node, bind, push_port).await,
                NodeRole::Replica => {
                    server_push::replica(node, config_path, push_port, auto_apply_memories).await
                }
            };
            if let Err(error) = result {
                tracing::warn!(
                    "UDP push unavailable; HTTPS polling remains active: {}",
                    error
                );
            }
        }))
    };
    let (shutdown, mut shutdown_rx) = tokio::sync::watch::channel(false);
    let state = Arc::new(StateData {
        config,
        access_db,
        exports: Semaphore::new(4),
        control,
        shutdown: managed.then_some(shutdown.clone()),
    });
    let public = public_routes();
    let controlled = controlled_routes();
    let separate_control = separate_control_listener(managed, bind);
    let app = if separate_control {
        public.clone()
    } else {
        controlled.clone()
    }
    .with_state(state.clone());
    let control_task = if separate_control {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", bind.port()))
            .await
            .map_err(|e| format!("Cannot bind local control: {e}"))?;
        let app = controlled.with_state(state.clone());
        let mut receiver = shutdown.subscribe();
        Some(tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .with_graceful_shutdown(async move {
                let _ = receiver.changed().await;
            })
            .await
        }))
    } else {
        None
    };
    let listener = tokio::net::TcpListener::bind(bind)
        .await
        .map_err(|e| e.to_string())?;
    println!(
        "Ax standalone server listening on {}",
        listener.local_addr().map_err(|e| e.to_string())?
    );
    // The detached node outlives web/MCP, so it must keep each registered
    // project's local index synchronized even after those frontends close.
    let sync_tasks: Vec<_> = state
        .config
        .projects
        .iter()
        .map(|project| ax_core::Ax::spawn_background_watch(project.path.clone()))
        .collect();
    // Agent orchestration runs on this node when the module is on: the
    // service never leads on a Replica (it checks the role itself).
    #[cfg(feature = "orchestration")]
    let orchestration = {
        let roots: Vec<_> = state
            .config
            .projects
            .iter()
            .map(|p| p.path.clone())
            .collect();
        ax_mcp::orchestration_host::Services::start(&roots, "server").await
    };
    #[cfg(feature = "orchestration")]
    let orchestration_stopper = orchestration.stopper();
    let result = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        // Service managers stop with SIGTERM: it is a normal stop, as Ctrl-C is.
        if managed {
            tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = terminate() => {}, _ = shutdown_rx.changed() => {} }
        } else {
            tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = terminate() => {} }
        }
        #[cfg(feature = "orchestration")]
        orchestration_stopper.signal();
    })
    .await
    .map_err(|e| e.to_string());
    let _ = shutdown.send(true);
    #[cfg(feature = "orchestration")]
    orchestration.stop().await;
    if let Some(task) = control_task {
        let _ = task.await;
    }
    if let Some(task) = announcement {
        task.abort();
    }
    if let Some(task) = periodic_sync {
        task.abort();
    }
    if let Some(task) = push_task {
        task.abort();
    }
    for task in sync_tasks {
        task.abort();
    }
    result
}

/// SIGTERM on Unix; never on other systems.
async fn terminate() {
    #[cfg(unix)]
    {
        if let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            signal.recv().await;
            return;
        }
    }
    std::future::pending::<()>().await;
}

#[cfg(test)]
mod tests {
    /// The document names every public route and nothing of this server's own data.
    #[test]
    fn the_openapi_document_names_every_public_route() {
        let doc = super::openapi_document();
        let paths: Vec<&str> = doc["paths"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        for route in [
            "/health",
            "/openapi.json",
            "/v1/enrollment",
            "/v1/projects/{id}/snapshot",
            "/v1/projects/{id}/exchange",
            "/v1/projects/{id}/chunks/{hash}",
        ] {
            assert!(paths.contains(&route), "{route} missing in {paths:?}");
        }
        assert_eq!(paths.len(), 6, "{paths:?}");
        assert_eq!(doc["openapi"], "3.1.0");
        for (path, item) in doc["paths"].as_object().unwrap() {
            for (method, operation) in item.as_object().unwrap() {
                assert!(
                    operation["operationId"].is_string() && operation["responses"].is_object(),
                    "{method} {path}"
                );
            }
        }
    }

    use super::*;

    #[test]
    fn bearer_auth_extracts_only_bearer_tokens() {
        let mut headers = HeaderMap::new();
        headers.insert(header::AUTHORIZATION, "Bearer axn_test".parse().unwrap());
        assert_eq!(bearer_token(&headers), Some("axn_test"));
        headers.insert(header::AUTHORIZATION, "Basic axn_test".parse().unwrap());
        assert_eq!(bearer_token(&headers), None);
    }

    #[test]
    fn public_ips_are_not_private_bind_targets() {
        assert!(!private_bind("8.8.8.8".parse().unwrap()));
        assert!(private_bind("192.168.1.5".parse().unwrap()));
        assert!(private_bind("fd00::1".parse().unwrap()));
        // A wildcard bind also listens on public interfaces, so it is not a private target.
        assert!(!private_bind("0.0.0.0".parse().unwrap()));
        assert!(!private_bind("::".parse().unwrap()));
    }

    #[test]
    fn wildcard_bind_is_allowed_only_when_every_interface_is_private() {
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        let lan = [ip("127.0.0.1"), ip("::1"), ip("172.17.0.2"), ip("fe80::1")];
        assert!(check_bind(ip("0.0.0.0"), true, &lan).is_ok());
        assert!(check_bind(ip("::"), true, &lan).is_ok());
        let cloud = [ip("127.0.0.1"), ip("10.0.0.4"), ip("203.0.113.7")];
        let error = check_bind(ip("0.0.0.0"), true, &cloud).unwrap_err();
        assert!(error.contains("203.0.113.7"), "{error}");
        // 0.0.0.0 listens on IPv4 only; a public IPv6 address does not matter to it.
        let v6_public = [ip("192.168.1.5"), ip("2001:db8::5")];
        assert!(check_bind(ip("0.0.0.0"), true, &v6_public).is_ok());
        assert!(check_bind(ip("::"), true, &v6_public).is_err());
        // No interface list: fail closed.
        assert!(check_bind(ip("0.0.0.0"), true, &[]).is_err());
        // The flag is still required, and loopback needs nothing.
        assert!(check_bind(ip("0.0.0.0"), false, &lan).is_err());
        assert!(check_bind(ip("192.168.1.5"), false, &lan).is_err());
        assert!(check_bind(ip("192.168.1.5"), true, &cloud).is_ok());
        assert!(check_bind(ip("8.8.8.8"), true, &lan).is_err());
        assert!(check_bind(ip("127.0.0.1"), false, &cloud).is_ok());
        assert!(check_bind(ip("::1"), false, &cloud).is_ok());
    }

    #[test]
    fn managed_control_gets_a_second_listener_only_for_a_specific_non_loopback_address() {
        let addr = |s: &str| s.parse::<SocketAddr>().unwrap();
        assert!(!separate_control_listener(false, addr("192.168.1.5:9070")));
        assert!(!separate_control_listener(true, addr("127.0.0.1:9070")));
        assert!(!separate_control_listener(true, addr("[::1]:9070")));
        // A wildcard bind already accepts loopback connections. A second listener on
        // 127.0.0.1 with the same port makes the wildcard bind fail on Linux.
        assert!(!separate_control_listener(true, addr("0.0.0.0:9070")));
        assert!(!separate_control_listener(true, addr("[::]:9070")));
        assert!(separate_control_listener(true, addr("192.168.1.5:9070")));
    }

    #[tokio::test]
    async fn managed_control_routes_read_the_peer_address_over_tcp() {
        let _usage = crate::test_env::own_usage_db().await;
        let (shutdown, _receiver) = tokio::sync::watch::channel(false);
        let state = Arc::new(StateData {
            config: ServerConfig {
                schema_version: 1,
                cluster_id: "team".into(),
                node_id: "primary".into(),
                role: NodeRole::Primary,
                primary_url: None,
                projects: vec![],
            },
            access_db: sqlx::sqlite::SqlitePoolOptions::new()
                .connect_lazy("sqlite::memory:")
                .unwrap(),
            exports: Semaphore::new(4),
            control: Some("c".repeat(40)),
            shutdown: Some(shutdown),
        });
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(
                listener,
                controlled_routes()
                    .with_state(state)
                    .into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
        });
        let response = reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .post(format!("http://{address}/managed/status"))
            .bearer_auth("c".repeat(40))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        server.abort();
    }

    #[test]
    fn managed_control_on_a_shared_listener_answers_loopback_peers_only() {
        let peer = |s: &str| s.parse::<SocketAddr>().unwrap();
        assert!(control_peer_allowed(peer("127.0.0.1:50000")));
        assert!(control_peer_allowed(peer("[::1]:50000")));
        assert!(control_peer_allowed(peer("[::ffff:127.0.0.1]:50000")));
        assert!(!control_peer_allowed(peer("192.168.1.20:50000")));
        assert!(!control_peer_allowed(peer("[fd00::2]:50000")));
    }

    #[tokio::test]
    async fn managed_control_requires_its_own_secret_and_is_disabled_for_cli_servers() {
        let _usage = crate::test_env::own_usage_db().await;
        let (shutdown, mut receiver) = tokio::sync::watch::channel(false);
        let mut state = StateData {
            config: ServerConfig {
                schema_version: 1,
                cluster_id: "team".into(),
                node_id: "primary".into(),
                role: NodeRole::Primary,
                primary_url: None,
                projects: vec![],
            },
            access_db: sqlx::sqlite::SqlitePoolOptions::new()
                .connect_lazy("sqlite::memory:")
                .unwrap(),
            exports: Semaphore::new(4),
            control: Some("local-control-secret".into()),
            shutdown: Some(shutdown),
        };
        let mut headers = HeaderMap::new();
        assert_eq!(
            authorize_control(&state, &headers),
            Err(StatusCode::UNAUTHORIZED)
        );
        headers.insert(
            header::AUTHORIZATION,
            "Bearer replication-credential".parse().unwrap(),
        );
        assert_eq!(
            authorize_control(&state, &headers),
            Err(StatusCode::UNAUTHORIZED)
        );
        assert!(!*receiver.borrow());
        headers.insert(
            header::AUTHORIZATION,
            "Bearer local-control-secret".parse().unwrap(),
        );
        let remote = ConnectInfo("192.168.1.20:50000".parse::<SocketAddr>().unwrap());
        let local = ConnectInfo("127.0.0.1:50000".parse::<SocketAddr>().unwrap());
        let shared = Arc::new(state);
        // The right secret from another machine is refused on a shared listener.
        let result = managed_stop(State(shared.clone()), remote, headers.clone()).await;
        assert!(matches!(result, Err(StatusCode::NOT_FOUND)));
        assert!(!*receiver.borrow());
        let result = managed_stop(State(shared), local, headers.clone()).await;
        assert!(result.is_ok());
        receiver.changed().await.unwrap();
        assert!(*receiver.borrow());
        state = StateData {
            config: ServerConfig {
                schema_version: 1,
                cluster_id: "team".into(),
                node_id: "ordinary".into(),
                role: NodeRole::Primary,
                primary_url: None,
                projects: vec![],
            },
            access_db: sqlx::sqlite::SqlitePoolOptions::new()
                .connect_lazy("sqlite::memory:")
                .unwrap(),
            exports: Semaphore::new(4),
            control: None,
            shutdown: None,
        };
        assert_eq!(
            authorize_control(&state, &headers),
            Err(StatusCode::NOT_FOUND)
        );
    }

    #[tokio::test]
    async fn bootstrap_requests_register_a_replica_grant_only_once() {
        use crate::server_config::ProjectRegistration;
        let dir = tempfile::tempdir().unwrap();
        let token = "b".repeat(48);
        let _env = crate::test_env::scoped_env(&[(
            "AX_TEST_BOOTSTRAP_REGISTER_ONCE",
            std::ffi::OsStr::new(&token),
        )])
        .await;
        let db = ax_global_db::open_and_init(&dir.path().join("access.db"))
            .await
            .unwrap();
        let state = StateData {
            config: ServerConfig {
                schema_version: 1,
                cluster_id: "team".into(),
                node_id: "primary".into(),
                role: NodeRole::Primary,
                primary_url: None,
                projects: vec![ProjectRegistration {
                    id: "project".into(),
                    path: dir.path().into(),
                    token_env: "AX_TEST_BOOTSTRAP_REGISTER_ONCE".into(),
                }],
            },
            access_db: db.clone(),
            exports: Semaphore::new(4),
            control: None,
            shutdown: None,
        };
        let state = Arc::new(state);
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            format!("Bearer {token}").parse().unwrap(),
        );
        headers.insert("x-ax-node-id", "replica_1".parse().unwrap());
        let audit_rows = || async {
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM security_audit_log WHERE event_type='node.registered' AND subject_id='replica_1'",
            )
            .fetch_one(&db)
            .await
            .unwrap()
        };
        let credential = enrollment(State(state.clone()), headers.clone())
            .await
            .unwrap()
            .0["node_credential"]
            .as_str()
            .unwrap()
            .to_owned();
        headers.insert("x-ax-node-credential", credential.parse().unwrap());
        // Enrolling again with the credential is a read.
        for _ in 0..5 {
            let reply = enrollment(State(state.clone()), headers.clone())
                .await
                .unwrap();
            assert!(reply.0["node_credential"].is_null());
        }
        assert_eq!(audit_rows().await, 1);
        let mut data = HeaderMap::new();
        data.insert(
            header::AUTHORIZATION,
            format!("Bearer {credential}").parse().unwrap(),
        );
        data.insert("x-ax-node-id", "replica_1".parse().unwrap());
        // A revoked project grant stays revoked: the project key does not
        // restore it and writes no audit row; only an administrator can.
        sqlx::query(
            "UPDATE node_project_access SET revoked_at=CURRENT_TIMESTAMP WHERE node_id='replica_1'",
        )
        .execute(&db)
        .await
        .unwrap();
        for _ in 0..2 {
            assert_eq!(
                enrollment(State(state.clone()), headers.clone())
                    .await
                    .unwrap_err(),
                StatusCode::FORBIDDEN
            );
            assert_eq!(
                authorize_project(&state, "project", &data).await,
                Err(StatusCode::UNAUTHORIZED)
            );
        }
        assert_eq!(audit_rows().await, 1);
        ax_global_db::access::grant_node_project(&db, "replica_1", "project")
            .await
            .unwrap();
        assert_eq!(
            authorize_project(&state, "project", &data).await,
            Ok("replica_1".to_string())
        );
        // A heartbeat records the sender socket of a trusted node only.
        record_replica_endpoint(&db, "replica_1", "192.168.1.9:4000")
            .await
            .unwrap();
        record_replica_endpoint(&db, "stranger", "192.168.1.9:4001")
            .await
            .unwrap();
        let rows: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM replication_nodes WHERE endpoint IS NOT NULL")
                .fetch_one(&db)
                .await
                .unwrap();
        assert_eq!(rows, 1);
        // A revoked node stays blocked.
        ax_global_db::access::revoke_node(&db, "replica_1")
            .await
            .unwrap();
        assert_eq!(
            authorize_project(&state, "project", &data).await,
            Err(StatusCode::UNAUTHORIZED)
        );
        assert_eq!(
            enrollment(State(state.clone()), headers.clone())
                .await
                .unwrap_err(),
            StatusCode::FORBIDDEN
        );
    }

    #[tokio::test]
    async fn shared_key_only_enrolls_and_cannot_claim_a_paired_node() {
        use crate::server_config::ProjectRegistration;
        let dir = tempfile::tempdir().unwrap();
        let token = "k".repeat(48);
        let _env = crate::test_env::scoped_env(&[(
            "AX_TEST_SHARED_KEY_ENROLL_ONLY",
            std::ffi::OsStr::new(&token),
        )])
        .await;
        let db = ax_global_db::open_and_init(&dir.path().join("access.db"))
            .await
            .unwrap();
        let state = Arc::new(StateData {
            config: ServerConfig {
                schema_version: 1,
                cluster_id: "team".into(),
                node_id: "primary".into(),
                role: NodeRole::Primary,
                primary_url: None,
                projects: vec![ProjectRegistration {
                    id: "project".into(),
                    path: dir.path().into(),
                    token_env: "AX_TEST_SHARED_KEY_ENROLL_ONLY".into(),
                }],
            },
            access_db: db.clone(),
            exports: Semaphore::new(4),
            control: None,
            shutdown: None,
        });
        let headers = |bearer: &str, node: &str, credential: Option<&str>| {
            let mut headers = HeaderMap::new();
            headers.insert(
                header::AUTHORIZATION,
                format!("Bearer {bearer}").parse().unwrap(),
            );
            headers.insert("x-ax-node-id", node.parse().unwrap());
            if let Some(credential) = credential {
                headers.insert("x-ax-node-credential", credential.parse().unwrap());
            }
            headers
        };
        // First pairing returns a credential for this node.
        let reply = enrollment(State(state.clone()), headers(&token, "a", None))
            .await
            .unwrap()
            .0;
        let credential = reply["node_credential"].as_str().unwrap().to_owned();
        assert!(credential.starts_with("axn_"));
        assert_eq!(reply["project_ids"], serde_json::json!(["project"]));
        // The shared key no longer reaches project data, for this id or a new one.
        assert_eq!(
            authorize_project(&state, "project", &headers(&token, "a", None)).await,
            Err(StatusCode::UNAUTHORIZED)
        );
        assert_eq!(
            authorize_project(&state, "project", &headers(&token, "fresh", None)).await,
            Err(StatusCode::UNAUTHORIZED)
        );
        // The node's own credential does, under its own id only.
        assert_eq!(
            authorize_project(&state, "project", &headers(&credential, "a", None)).await,
            Ok("a".to_string())
        );
        assert_eq!(
            authorize_project(&state, "project", &headers(&credential, "b", None)).await,
            Err(StatusCode::FORBIDDEN)
        );
        // The shared key cannot pair a second node under a paired id.
        assert_eq!(
            enrollment(State(state.clone()), headers(&token, "a", None))
                .await
                .unwrap_err(),
            StatusCode::CONFLICT
        );
        // The paired node can enroll again with its credential; no new one is issued.
        let again = enrollment(
            State(state.clone()),
            headers(&token, "a", Some(&credential)),
        )
        .await
        .unwrap()
        .0;
        assert!(again["node_credential"].is_null());
        assert_eq!(
            authorize_project(&state, "project", &headers(&credential, "a", None)).await,
            Ok("a".to_string())
        );
        // Revoking the node invalidates its credential and blocks re-pairing under that id.
        ax_global_db::access::revoke_node(&db, "a").await.unwrap();
        assert_eq!(
            authorize_project(&state, "project", &headers(&credential, "a", None)).await,
            Err(StatusCode::UNAUTHORIZED)
        );
        assert_eq!(
            enrollment(State(state.clone()), headers(&token, "a", None))
                .await
                .unwrap_err(),
            StatusCode::FORBIDDEN
        );
        // A node trusted before credentials existed must pair again: the shared
        // key alone does not reach its data, and pairing issues a credential.
        ax_global_db::access::register_trusted_replica(&db, "legacy", "legacy", None, "project")
            .await
            .unwrap();
        assert_eq!(
            authorize_project(&state, "project", &headers(&token, "legacy", None)).await,
            Err(StatusCode::UNAUTHORIZED)
        );
        let repaired = enrollment(State(state.clone()), headers(&token, "legacy", None))
            .await
            .unwrap()
            .0;
        let legacy = repaired["node_credential"].as_str().unwrap();
        assert_eq!(
            authorize_project(&state, "project", &headers(legacy, "legacy", None)).await,
            Ok("legacy".to_string())
        );
    }

    #[tokio::test]
    async fn exchange_bodies_are_capped_and_must_parse() {
        let _usage = crate::test_env::own_usage_db().await;
        let oversized = axum::body::Body::from(vec![b' '; EXCHANGE_BODY_LIMIT + 1]);
        assert_eq!(
            read_snapshot_body(oversized).await.unwrap_err(),
            StatusCode::PAYLOAD_TOO_LARGE
        );
        assert_eq!(
            read_snapshot_body(axum::body::Body::from("{not json"))
                .await
                .unwrap_err(),
            StatusCode::BAD_REQUEST
        );
    }

    #[tokio::test]
    async fn exchange_rejects_unauthenticated_requests_before_reading_the_body() {
        let _usage = crate::test_env::own_usage_db().await;
        use crate::server_config::ProjectRegistration;
        let dir = tempfile::tempdir().unwrap();
        let db = ax_global_db::open_and_init(&dir.path().join("access.db"))
            .await
            .unwrap();
        let state = Arc::new(StateData {
            config: ServerConfig {
                schema_version: 1,
                cluster_id: "team".into(),
                node_id: "primary".into(),
                role: NodeRole::Primary,
                primary_url: None,
                projects: vec![ProjectRegistration {
                    id: "project".into(),
                    path: dir.path().into(),
                    token_env: "AX_TEST_UNUSED_EXCHANGE_BODY".into(),
                }],
            },
            access_db: db,
            exports: Semaphore::new(4),
            control: None,
            shutdown: None,
        });
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let address = listener.local_addr().unwrap();
        let (shutdown, receiver) = tokio::sync::oneshot::channel::<()>();
        let server = tokio::spawn(async move {
            axum::serve(listener, public_routes().with_state(state))
                .with_graceful_shutdown(async move {
                    let _ = receiver.await;
                })
                .await
                .unwrap();
        });
        let client = reqwest::Client::new();
        let post = |body: &'static str, token: Option<&'static str>| {
            let mut request = client
                .post(format!("http://{address}/v1/projects/project/exchange"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(body);
            if let Some(token) = token {
                request = request
                    .bearer_auth(token)
                    .header("x-ax-node-id", "intruder");
            }
            request.send()
        };
        // A body that cannot be parsed shows whether it was read before the token check.
        assert_eq!(
            post("{not json", None).await.unwrap().status(),
            reqwest::StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            post("{not json", Some("wrong-token-wrong-token-wrong-token"))
                .await
                .unwrap()
                .status(),
            reqwest::StatusCode::UNAUTHORIZED
        );
        let _ = shutdown.send(());
        server.await.unwrap();
    }

    #[tokio::test]
    async fn exchange_binds_authenticated_node_and_project_before_retaining_data() {
        let _usage = crate::test_env::own_usage_db().await;
        use crate::server_config::ProjectRegistration;
        let dir = tempfile::tempdir().unwrap();
        let ax = ax_core::Ax::init(dir.path()).await.unwrap();
        let config = ServerConfig {
            schema_version: 1,
            cluster_id: "team".into(),
            node_id: "primary".into(),
            role: NodeRole::Primary,
            primary_url: None,
            projects: vec![ProjectRegistration {
                id: "project".into(),
                path: dir.path().into(),
                token_env: "AX_TEST_UNUSED_ENROLLMENT".into(),
            }],
        };
        let db = ax_global_db::open_and_init(&dir.path().join("access.db"))
            .await
            .unwrap();
        ax_global_db::access::register_trusted_replica(&db, "replica", "Replica", None, "project")
            .await
            .unwrap();
        let credential = ax_global_db::access::issue_node_credential(&db, "replica", None)
            .await
            .unwrap();
        let state = Arc::new(StateData {
            config: config.clone(),
            access_db: db.clone(),
            exports: Semaphore::new(4),
            control: None,
            shutdown: None,
        });
        let mut other = config.clone();
        other.role = NodeRole::Replica;
        other.node_id = "other".into();
        let incoming = server_snapshot::export_native(&other, "project")
            .await
            .unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            format!("Bearer {}", credential.token).parse().unwrap(),
        );
        headers.insert("x-ax-node-id", "replica".parse().unwrap());
        let forged = exchange(
            State(state.clone()),
            AxumPath("project".into()),
            headers.clone(),
            axum::body::Body::from(serde_json::to_vec(&incoming).unwrap()),
        )
        .await;
        assert!(matches!(forged, Err(StatusCode::FORBIDDEN)));
        let wrong_project = exchange(
            State(state.clone()),
            AxumPath("other-project".into()),
            headers.clone(),
            axum::body::Body::from(serde_json::to_vec(&incoming).unwrap()),
        )
        .await;
        assert!(matches!(wrong_project, Err(StatusCode::NOT_FOUND)));
        ax_global_db::access::revoke_node(&db, "replica")
            .await
            .unwrap();
        let blocked = exchange(
            State(state),
            AxumPath("project".into()),
            headers,
            axum::body::Body::from(serde_json::to_vec(&incoming).unwrap()),
        )
        .await;
        assert!(matches!(
            blocked,
            Err(StatusCode::UNAUTHORIZED) | Err(StatusCode::FORBIDDEN)
        ));
        let created: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='ax_node_contributions')",
        )
        .fetch_one(ax.db_pool())
        .await
        .unwrap();
        assert!(!created);
    }
    #[tokio::test]
    async fn three_nodes_exchange_complete_graph_source_memory_logs_and_conversations_over_http() {
        use crate::server_config::ProjectRegistration;
        // Conversation rows from the temp projects must land in a temp usage database.
        let usage_home = tempfile::tempdir().unwrap();
        let usage_db = usage_home.path().join("usage.db");
        let token = "x".repeat(64);
        // Paired replicas keep their credentials under the home directory.
        let _env = crate::test_env::scoped_env(&[
            ("AX_USAGE_DB", usage_db.as_os_str()),
            ("AX_HOME_DIR", usage_home.path().as_os_str()),
            ("AX_TEST_FULL_SYNC_CREDENTIAL", std::ffi::OsStr::new(&token)),
        ])
        .await;
        assert_eq!(ax_usage::usage_db_path(), usage_db);
        let primary_root = tempfile::tempdir().unwrap();
        let a_root = tempfile::tempdir().unwrap();
        let b_root = tempfile::tempdir().unwrap();
        async fn seed(root: &std::path::Path, label: &str) -> ax_core::Ax {
            let ax = ax_core::Ax::init(root).await.unwrap();
            let pool = ax.db_pool();
            sqlx::query("INSERT INTO nodes(id,kind,name,qualified_name,file_path,language,start_line,end_line,start_column,end_column,updated_at) VALUES ('same','function',?,?,'src/main.rs','rust',1,1,0,10,1)").bind(label).bind(label).execute(pool).await.unwrap();
            sqlx::query("INSERT INTO files VALUES ('src/main.rs','hash','rust',1,1,1,1,NULL)")
                .execute(pool)
                .await
                .unwrap();
            sqlx::query("INSERT INTO file_contents VALUES ('src/main.rs','hash',?,?,1)")
                .bind(format!("fn {label}() {{}}\n"))
                .bind(label.len() as i64 + 9)
                .execute(pool)
                .await
                .unwrap();
            sqlx::query("INSERT INTO edges(source,target,kind) VALUES ('same','same','calls')")
                .execute(pool)
                .await
                .unwrap();
            ax_memory::store::remember(
                pool,
                ax_memory::types::RememberInput {
                    title: label.into(),
                    body: format!("Memory from {label}"),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
            std::fs::write(root.join(".ax/mcp-verbose-2026-10-12.log"),format!("2026-10-12T00:00:00.000Z [ax-mcp] inbound tool=ax_node args={{\"node\":\"{label}\"}}\n")).unwrap();
            ax_usage::durable_project_apply(root,"chat",&serde_json::json!({"action":"append","kind":"user","body":format!("Conversation from {label}")})).await.unwrap();
            ax
        }
        let primary_ax = seed(primary_root.path(), "primary").await;
        let a_ax = seed(a_root.path(), "a").await;
        let b_ax = seed(b_root.path(), "b").await;
        let primary = ServerConfig {
            schema_version: 1,
            cluster_id: "team".into(),
            node_id: "primary".into(),
            role: NodeRole::Primary,
            primary_url: None,
            projects: vec![ProjectRegistration {
                id: "project".into(),
                path: primary_root.path().into(),
                token_env: "AX_TEST_FULL_SYNC_CREDENTIAL".into(),
            }],
        };
        let db = ax_global_db::open_and_init(&primary_root.path().join("access.db"))
            .await
            .unwrap();
        let state = Arc::new(StateData {
            config: primary.clone(),
            access_db: db.clone(),
            exports: Semaphore::new(4),
            control: None,
            shutdown: None,
        });
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let address = listener.local_addr().unwrap();
        let (shutdown, receiver) = tokio::sync::oneshot::channel::<()>();
        let server = tokio::spawn(async move {
            axum::serve(listener, public_routes().with_state(state))
                .with_graceful_shutdown(async move {
                    let _ = receiver.await;
                })
                .await
                .unwrap();
        });
        let mut a = primary.clone();
        a.role = NodeRole::Replica;
        a.node_id = "a_1".into();
        a.primary_url = Some(format!("http://{address}"));
        a.projects[0].path = a_root.path().into();
        let mut b = a.clone();
        b.node_id = "b".into();
        b.projects[0].path = b_root.path().into();
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(std::time::Duration::from_secs(60))
            .build()
            .unwrap();
        let unauthorized = client
            .get(format!("http://{address}/v1/projects/project/snapshot"))
            .send()
            .await
            .unwrap();
        assert_eq!(unauthorized.status(), reqwest::StatusCode::UNAUTHORIZED);
        let enroll = client
            .post(format!("http://{address}/v1/enrollment"))
            .bearer_auth(&token)
            .header("x-ax-node-id", "a_1")
            .send()
            .await
            .unwrap()
            .json::<serde_json::Value>()
            .await
            .unwrap();
        assert_eq!(enroll["protocol_version"], 3);
        assert_eq!(enroll["ax_version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(enroll["project_ids"], serde_json::json!(["project"]));
        let a_credential = enroll["node_credential"].as_str().unwrap().to_owned();
        ax_replication_setup::server_node_credential::save(
            &format!("http://{address}"),
            "a_1",
            &a_credential,
        )
        .unwrap();
        // The shared key no longer reaches data once credentials exist.
        let shared = client
            .get(format!("http://{address}/v1/projects/project/snapshot"))
            .bearer_auth(&token)
            .header("x-ax-node-id", "a_1")
            .send()
            .await
            .unwrap();
        assert_eq!(shared.status(), reqwest::StatusCode::UNAUTHORIZED);
        let contribution = crate::server_snapshot::export_native(&a, "project")
            .await
            .unwrap();
        let primary_before = crate::server_snapshot::export_native(&primary, "project")
            .await
            .unwrap();
        let primary_nodes: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM nodes")
            .fetch_one(primary_ax.db_pool())
            .await
            .unwrap();
        let denied = client
            .post(format!("http://{address}/v1/projects/project/exchange"))
            .bearer_auth(&a_credential)
            .header("x-ax-node-id", "a_1")
            .header("x-ax-replication-protocol", "4")
            .header("x-ax-version", "99.0.0")
            .json(&contribution)
            .send()
            .await
            .unwrap();
        assert_eq!(denied.status(), reqwest::StatusCode::CONFLICT);
        let primary_after = crate::server_snapshot::export_native(&primary, "project")
            .await
            .unwrap();
        let a_after = crate::server_snapshot::export_native(&a, "project")
            .await
            .unwrap();
        for path in [
            "state/memories.json",
            "state/rules.json",
            "state/skills.json",
        ] {
            assert_eq!(primary_after.files[path], primary_before.files[path]);
            assert_eq!(a_after.files[path], contribution.files[path]);
        }
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM nodes")
                .fetch_one(primary_ax.db_pool())
                .await
                .unwrap(),
            primary_nodes
        );
        assert_eq!(denied.headers()["x-ax-replication-protocol"], "3");
        assert_eq!(denied.headers()["x-ax-version"], env!("CARGO_PKG_VERSION"));
        async fn sync(client: &reqwest::Client, config: &ServerConfig) {
            let (snapshot, _, _) =
                crate::server_replica::fetch_snapshot(client, config, &config.projects[0])
                    .await
                    .unwrap();
            crate::server_data::apply(config, &snapshot).await.unwrap();
            crate::server_apply::apply(config, &snapshot).await.unwrap();
        }
        // A replica that never paired is told to pair, and the primary keeps nothing.
        let unpaired = crate::server_replica::fetch_snapshot(&client, &b, &b.projects[0])
            .await
            .unwrap_err()
            .to_string();
        assert!(unpaired.contains("ax server enroll"), "{unpaired}");
        ax_replication_setup::server_node_credential::enroll(
            &format!("http://{address}"),
            "b",
            &token,
        )
        .await
        .unwrap();
        sync(&client, &a).await;
        sync(&client, &b).await;
        sync(&client, &a).await;
        for (root, ax) in [
            (primary_root.path(), &primary_ax),
            (a_root.path(), &a_ax),
            (b_root.path(), &b_ax),
        ] {
            let nodes: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM nodes")
                .fetch_one(ax.db_pool())
                .await
                .unwrap();
            assert_eq!(nodes, 3);
            let memories = ax_memory::store::list(ax.db_pool(), 100, 0)
                .await
                .unwrap()
                .0;
            assert!(memories.iter().any(|m| m.body == "Memory from primary"));
            assert!(memories.iter().any(|m| m.body == "Memory from a"));
            assert!(memories.iter().any(|m| m.body == "Memory from b"));
            let matches = ax_memory::store::recall(ax.db_pool(), "Memory from b", 10)
                .await
                .unwrap();
            assert!(matches.iter().any(|m| m.memory.body == "Memory from b"));
            let logs = ax_usage::read_merged_verbose_log(root);
            assert!(logs.contains("primary"));
            assert!(logs.contains("a"));
            assert!(logs.contains("b"));
            let counts = ax_db::replication::counts(ax.db_pool()).await.unwrap();
            assert_eq!(counts.len(), 2);
            assert!(counts.iter().all(|d| d.history_rows >= 3));
        }
        let source: String = sqlx::query_scalar(
            "SELECT content FROM file_contents WHERE path='ax-replica/a_1/src/main.rs'",
        )
        .fetch_one(b_ax.db_pool())
        .await
        .unwrap();
        assert_eq!(source, "fn a() {}\n");
        // Native cleanup must not erase accepted conversations from cluster heads.
        // Each project keeps its conversations in its own .ax/history.db.
        let usage = ax_usage::open_project_pool(a_root.path()).await.unwrap();
        sqlx::query("DELETE FROM ax_durable_entry WHERE conversation_id IN (SELECT conversation FROM ax_durable_scope WHERE project=? AND session NOT GLOB 'replica_*')").bind(ax_usage::project_scope(a_root.path())).execute(&usage).await.unwrap();
        let usage = ax_usage::open_project_pool(b_root.path()).await.unwrap();
        sync(&client, &a).await;
        sync(&client, &b).await;
        let retained:i64=sqlx::query_scalar("SELECT COUNT(*) FROM ax_durable_entry e JOIN ax_durable_scope s ON s.conversation=e.conversation_id WHERE s.project=? AND e.body='Conversation from a'").bind(ax_usage::project_scope(b_root.path())).fetch_one(&usage).await.unwrap();
        assert_eq!(retained, 1);
        let late_root = tempfile::tempdir().unwrap();
        let _late_ax = ax_core::Ax::init(late_root.path()).await.unwrap();
        let mut late = b.clone();
        late.node_id = "late".into();
        late.projects[0].path = late_root.path().into();
        ax_replication_setup::server_node_credential::enroll(
            &format!("http://{address}"),
            "late",
            &token,
        )
        .await
        .unwrap();
        sync(&client, &late).await;
        let usage = ax_usage::open_project_pool(late_root.path()).await.unwrap();
        let late_history:i64=sqlx::query_scalar("SELECT COUNT(*) FROM ax_durable_entry e JOIN ax_durable_scope s ON s.conversation=e.conversation_id WHERE s.project=? AND e.body='Conversation from a'").bind(ax_usage::project_scope(late_root.path())).fetch_one(&usage).await.unwrap();
        assert_eq!(late_history, 1);
        let native = crate::server_snapshot::export_native(&a, "project")
            .await
            .unwrap();
        let items = crate::server_data::manifests(&native).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].nodes, 1);
        // Both restarted application reads and local re-index cleanup retain foreign graph rows.
        let queries = ax_db::queries::QueryBuilder::new(a_ax.db_pool().clone());
        queries.clear_all().await.unwrap();
        let reopened = ax_core::Ax::open(a_root.path()).await.unwrap();
        let foreign: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM nodes WHERE id GLOB 'ax-replica/*'")
                .fetch_one(reopened.db_pool())
                .await
                .unwrap();
        assert_eq!(foreign, 2);
        let before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ax_node_contributions")
            .fetch_one(primary_ax.db_pool())
            .await
            .unwrap();
        let b_credential = ax_replication_setup::server_node_credential::require(
            &format!("http://{address}"),
            "b",
        )
        .unwrap();
        let bad = client
            .post(format!("http://{address}/v1/projects/project/exchange"))
            .bearer_auth(&b_credential)
            .header("x-ax-node-id", "b")
            .json(&native)
            .send()
            .await
            .unwrap();
        assert_eq!(bad.status(), reqwest::StatusCode::FORBIDDEN);
        let after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ax_node_contributions")
            .fetch_one(primary_ax.db_pool())
            .await
            .unwrap();
        assert_eq!(before, after);
        let _ = shutdown.send(());
        server.await.unwrap();
    }
}

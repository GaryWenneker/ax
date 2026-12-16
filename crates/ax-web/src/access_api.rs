use ax_global_db::access;
use axum::{
    extract::{Path, Request, State},
    http::{header, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Extension, Json, Router,
};
use serde::Deserialize;
use std::sync::OnceLock;
use uuid::Uuid;

#[derive(Clone)]
pub(crate) struct Actor {
    pub(crate) member_id: String,
    pub(crate) client_id: Option<String>,
    pub(crate) role: access::MemberRole,
}

fn csrf() -> &'static str {
    static TOKEN: OnceLock<String> = OnceLock::new();
    TOKEN.get_or_init(|| Uuid::new_v4().to_string())
}

async fn authorize(State(hub): State<WebHub>, mut req: Request, next: Next) -> Response {
    let mutation = req.method() != axum::http::Method::GET;
    if mutation && hub.readonly {
        return failure(StatusCode::FORBIDDEN, "Command Center is read-only");
    }
    let db = match pool().await {
        Ok(db) => db,
        Err(_) => {
            return failure(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Access database unavailable",
            )
        }
    };
    let token = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    let actor = if let Some(token) = token {
        let principal = match access::authenticate_client_token(&db, token).await {
            Ok(Some(p)) => p,
            _ => return failure(StatusCode::UNAUTHORIZED, "Invalid client credential"),
        };
        let scope = required_scope(req.uri().path());
        if !principal.allows(scope) {
            let _ = access::audit(
                &db,
                Some(&principal.member_id),
                Some(&principal.client_id),
                "authorization.denied",
                "scope",
                scope,
                &serde_json::json!({}),
            )
            .await;
            return failure(StatusCode::FORBIDDEN, "Insufficient client scope");
        }
        Actor {
            member_id: principal.member_id,
            client_id: Some(principal.client_id),
            role: principal.role,
        }
    } else if crate::web_auth::web_login_enabled(&db).await {
        let Some((member_id, role)) = crate::web_auth::session_member(&db, req.headers()).await
        else {
            return failure(StatusCode::UNAUTHORIZED, "Sign in required");
        };
        if mutation
            && req
                .headers()
                .get("x-ax-access-csrf")
                .and_then(|v| v.to_str().ok())
                != Some(csrf())
        {
            return failure(StatusCode::FORBIDDEN, "Missing CSRF token");
        }
        let required_scope = required_scope(req.uri().path());
        if !role.permits(required_scope) {
            return failure(StatusCode::FORBIDDEN, "Insufficient member permissions");
        }
        Actor {
            member_id,
            client_id: None,
            role,
        }
    } else {
        if !crate::local_owner::browser_serves(req.headers(), hub.port)
            || (mutation
                && req
                    .headers()
                    .get("x-ax-access-csrf")
                    .and_then(|v| v.to_str().ok())
                    != Some(csrf()))
        {
            return failure(
                StatusCode::FORBIDDEN,
                "Local owner session or client credential required",
            );
        }
        let owner = access::list_members(&db).await.ok().and_then(|members| {
            members
                .into_iter()
                .find(|m| m.role == access::MemberRole::Owner && m.status == "active")
        });
        let Some(owner) = owner else {
            return failure(StatusCode::FORBIDDEN, "No active owner");
        };
        Actor {
            member_id: owner.id,
            client_id: None,
            role: access::MemberRole::Owner,
        }
    };
    req.extensions_mut().insert(actor);
    let mut response = next.run(req).await;
    response
        .headers_mut()
        .insert("cache-control", HeaderValue::from_static("no-store"));
    response
}

/// The admin scope an access route needs, decided by the route's first
/// segment (after `/api/access` when present), never by an id further on.
fn required_scope(path: &str) -> &'static str {
    let route = path.strip_prefix("/api/access").unwrap_or(path);
    match route.trim_start_matches('/').split('/').next() {
        Some("team") | Some("global-policy") => "admin:team",
        Some("nodes") => "admin:nodes",
        _ => "admin:clients",
    }
}

#[cfg(test)]
mod scope_tests {
    use super::required_scope;

    #[test]
    fn the_route_decides_the_scope_not_an_id_inside_it() {
        for (path, scope) in [
            ("/team", "admin:team"),
            ("/team/abc", "admin:team"),
            ("/global-policy", "admin:team"),
            ("/api/access/global-policy/clients", "admin:team"),
            ("/api/access/team/abc", "admin:team"),
            ("/nodes", "admin:nodes"),
            ("/nodes/local/stop", "admin:nodes"),
            ("/api/access/nodes", "admin:nodes"),
            ("/clients", "admin:clients"),
            ("/session", "admin:clients"),
            ("/nodes/team-node/revoke", "admin:nodes"),
            ("/clients/team-cli/revoke", "admin:clients"),
            ("/clients/nodes-cli/token", "admin:clients"),
            ("/credentials/teamx/revoke", "admin:clients"),
        ] {
            assert_eq!(required_scope(path), scope, "{path}");
        }
    }
}

fn failure(status: StatusCode, message: &str) -> Response {
    (status, Json(serde_json::json!({"error":message}))).into_response()
}

use crate::workspace_state::WebHub;

#[derive(Deserialize)]
struct CreateMember {
    display_name: String,
    email: Option<String>,
    role: Option<String>,
    roles: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct CreateClient {
    member_id: String,
    display_name: String,
    client_type: String,
    scopes: Vec<String>,
}

pub(crate) async fn pool() -> Result<sqlx::SqlitePool, String> {
    let pool = crate::global_pool::global_pool().await?;
    ensure_owner(&pool).await?;
    Ok(pool)
}

/// Create the local owner when the team is empty. The team is checked with a
/// read first, so the usual request (team already set up) does not write.
async fn ensure_owner(pool: &sqlx::SqlitePool) -> Result<(), String> {
    let has_members: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM team_members)")
        .fetch_one(pool)
        .await
        .map_err(|e| e.to_string())?;
    if has_members {
        return Ok(());
    }
    access::bootstrap_owner(pool, "local-owner", "Local owner", None)
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod pool_tests {
    use super::ensure_owner;
    use sqlx::Connection;
    use std::time::Duration;

    /// Every access request checks for the owner; once one exists, that check
    /// must not need the global.db write lock that the CLI and MCP also use.
    #[tokio::test]
    async fn an_existing_owner_is_checked_without_the_write_lock() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("global.db");
        let pool = crate::global_pool::pool_at(&path).await.unwrap();
        ensure_owner(&pool).await.unwrap();

        // Another process holds the write lock.
        let mut writer = sqlx::SqliteConnection::connect(&format!("sqlite://{}", path.display()))
            .await
            .unwrap();
        sqlx::query("BEGIN IMMEDIATE")
            .execute(&mut writer)
            .await
            .unwrap();

        let checked = tokio::time::timeout(Duration::from_secs(2), ensure_owner(&pool)).await;
        sqlx::query("ROLLBACK").execute(&mut writer).await.unwrap();
        assert!(
            matches!(checked, Ok(Ok(()))),
            "owner check waited for the write lock: {checked:?}"
        );
    }
}

fn role(value: &str) -> Result<access::MemberRole, String> {
    match value {
        "owner" => Ok(access::MemberRole::Owner),
        "approver" => Ok(access::MemberRole::Approver),
        "admin" => Ok(access::MemberRole::Admin),
        "member" => Ok(access::MemberRole::Member),
        "readonly" => Ok(access::MemberRole::Readonly),
        _ => Err("invalid role".into()),
    }
}

fn writable(hub: &WebHub) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    if hub.readonly {
        Err((
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({"error":"Command Center is read-only"})),
        ))
    } else {
        Ok(())
    }
}

type JsonError = (StatusCode, Json<serde_json::Value>);

/// A client credential authenticates with the role of the member it belongs
/// to. Only an Owner may create, issue, rotate or widen one for an Owner;
/// anyone else doing so would gain Owner rights.
async fn may_manage_credentials_of(
    db: &sqlx::SqlitePool,
    actor: &Actor,
    member_id: &str,
) -> Result<(), JsonError> {
    if actor.role == access::MemberRole::Owner {
        return Ok(());
    }
    let members = access::list_members(db).await.map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error":"Members unavailable"})),
        )
    })?;
    if members.iter().any(|m| {
        m.id == member_id
            && (m.role == access::MemberRole::Owner || m.roles.contains(&access::MemberRole::Owner))
    }) {
        return Err((
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({"error":"Only an owner can manage an owner's credentials"})),
        ));
    }
    Ok(())
}

/// [`may_manage_credentials_of`] for the member that owns client `client_id`.
/// An unknown client passes, so the caller reports it as not found.
async fn may_manage_client(
    db: &sqlx::SqlitePool,
    actor: &Actor,
    client_id: &str,
) -> Result<(), JsonError> {
    if actor.role == access::MemberRole::Owner {
        return Ok(());
    }
    let clients = access::list_clients(db).await.map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error":"Clients unavailable"})),
        )
    })?;
    match clients.into_iter().find(|c| c.id == client_id) {
        Some(client) => may_manage_credentials_of(db, actor, &client.member_id).await,
        None => Ok(()),
    }
}

async fn list_team() -> impl IntoResponse {
    match pool().await {
        Ok(pool) => match access::list_members(&pool).await {
            Ok(members) => (
                StatusCode::OK,
                Json(serde_json::json!({"members": members})),
            ),
            Err(e) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":e.to_string()})),
            ),
        },
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error":e})),
        ),
    }
}

async fn create_member(
    Extension(actor): Extension<Actor>,
    State(hub): State<WebHub>,
    Json(body): Json<CreateMember>,
) -> impl IntoResponse {
    if let Err(resp) = writable(&hub) {
        return resp;
    }
    let pool = match pool().await {
        Ok(pool) => pool,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":e})),
            )
        }
    };
    let parsed_roles: Result<Vec<_>, _> = body
        .roles
        .as_ref()
        .map(|roles| roles.iter().map(|r| role(r)).collect())
        .unwrap_or_else(|| {
            body.role
                .as_deref()
                .ok_or_else(|| "At least one role required".to_string())
                .and_then(role)
                .map(|r| vec![r])
        });
    let roles = match parsed_roles {
        Ok(roles) if !roles.is_empty() => roles,
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error":"Invalid role set"})),
            )
        }
    };
    if roles.contains(&access::MemberRole::Owner) && actor.role != access::MemberRole::Owner {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({"error":"Only an owner can assign ownership"})),
        );
    }
    let id = Uuid::new_v4().to_string();
    let created = access::create_member(
        &pool,
        &id,
        &body.display_name,
        body.email.as_deref(),
        roles[0],
    )
    .await;
    let created = match created {
        Ok(()) if roles.len() > 1 => {
            access::update_member_roles(&pool, &id, &roles, "active").await
        }
        other => other,
    };
    match created {
        Ok(()) => {
            let _ = access::audit(
                &pool,
                Some(&actor.member_id),
                actor.client_id.as_deref(),
                "member.created",
                "member",
                &id,
                &serde_json::json!({"role":body.role}),
            )
            .await;
            (StatusCode::CREATED, Json(serde_json::json!({"id":id})))
        }
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error":e.to_string()})),
        ),
    }
}

async fn list_clients() -> impl IntoResponse {
    match pool().await {
        Ok(pool) => match access::list_clients(&pool).await {
            Ok(clients) => match access::list_client_credentials(&pool).await {
                Ok(credentials) => (
                    StatusCode::OK,
                    Json(serde_json::json!({"clients": clients, "credentials":credentials})),
                ),
                Err(_) => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({"error":"Credentials unavailable"})),
                ),
            },
            Err(e) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":e.to_string()})),
            ),
        },
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error":e})),
        ),
    }
}

async fn create_client(
    Extension(actor): Extension<Actor>,
    State(hub): State<WebHub>,
    Json(body): Json<CreateClient>,
) -> impl IntoResponse {
    if let Err(resp) = writable(&hub) {
        return resp;
    }
    let pool = match pool().await {
        Ok(pool) => pool,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":e})),
            )
        }
    };
    if let Err(resp) = may_manage_credentials_of(&pool, &actor, &body.member_id).await {
        return resp;
    }
    let id = Uuid::new_v4().to_string();
    match access::create_client(
        &pool,
        &id,
        &body.member_id,
        &body.display_name,
        &body.client_type,
        &body.scopes,
    )
    .await
    {
        Ok(()) => {
            let _ = access::audit(
                &pool,
                Some(&actor.member_id),
                actor.client_id.as_deref(),
                "client.created",
                "client",
                &id,
                &serde_json::json!({"member_id":body.member_id,"scopes":body.scopes}),
            )
            .await;
            (StatusCode::CREATED, Json(serde_json::json!({"id":id})))
        }
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error":e.to_string()})),
        ),
    }
}

async fn issue_client_token(
    Extension(actor): Extension<Actor>,
    State(hub): State<WebHub>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    if let Err(resp) = writable(&hub) {
        return resp;
    }
    let pool = match pool().await {
        Ok(pool) => pool,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":e})),
            )
        }
    };
    if let Err(resp) = may_manage_client(&pool, &actor, &id).await {
        return resp;
    }
    match access::issue_client_credential(&pool, &id, None).await {
        Ok(credential) => {
            let _ = access::audit(
                &pool,
                Some(&actor.member_id),
                actor.client_id.as_deref(),
                "client.token_issued",
                "client",
                &id,
                &serde_json::json!({"credential_id":credential.credential_id}),
            )
            .await;
            (
                StatusCode::CREATED,
                Json(serde_json::json!({"credential":credential})),
            )
        }
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error":e.to_string()})),
        ),
    }
}

async fn revoke_client(
    Extension(actor): Extension<Actor>,
    State(hub): State<WebHub>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    if let Err(resp) = writable(&hub) {
        return resp;
    }
    let pool = match pool().await {
        Ok(pool) => pool,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":e})),
            )
        }
    };
    match access::revoke_client(&pool, &id).await {
        Ok(true) => {
            let _ = access::audit(
                &pool,
                Some(&actor.member_id),
                actor.client_id.as_deref(),
                "client.revoked",
                "client",
                &id,
                &serde_json::json!({}),
            )
            .await;
            (StatusCode::OK, Json(serde_json::json!({"revoked":true})))
        }
        Ok(false) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error":"client not found or already revoked"})),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error":e.to_string()})),
        ),
    }
}

async fn list_nodes() -> impl IntoResponse {
    match pool().await {
        Ok(pool) => match access::list_nodes(&pool).await {
            Ok(nodes) => (
                StatusCode::OK,
                Json(
                    serde_json::json!({"nodes": nodes, "local": access::local_replication_status(&pool).await.ok().flatten()}),
                ),
            ),
            Err(e) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":e.to_string()})),
            ),
        },
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error":e})),
        ),
    }
}

async fn revoke_node(
    Extension(actor): Extension<Actor>,
    State(hub): State<WebHub>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    if let Err(resp) = writable(&hub) {
        return resp;
    }
    let pool = match pool().await {
        Ok(pool) => pool,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":e})),
            )
        }
    };
    match access::revoke_node(&pool, &id).await {
        Ok(true) => {
            let _ = access::audit(
                &pool,
                Some(&actor.member_id),
                actor.client_id.as_deref(),
                "node.revoked",
                "node",
                &id,
                &serde_json::json!({}),
            )
            .await;
            (StatusCode::OK, Json(serde_json::json!({"revoked":true})))
        }
        Ok(false) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error":"node not found or already revoked"})),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error":e.to_string()})),
        ),
    }
}

async fn remove_node(
    Extension(actor): Extension<Actor>,
    State(hub): State<WebHub>,
    Path(id): Path<String>,
) -> Response {
    if let Err(response) = writable(&hub) {
        return response.into_response();
    }
    let db = match pool().await {
        Ok(db) => db,
        Err(error) => return failure(StatusCode::INTERNAL_SERVER_ERROR, &error),
    };
    match access::remove_revoked_node(&db, &id).await {
        Ok(true) => {
            // Removal has already succeeded; audit failure must not restore the record.
            let _ = access::audit(
                &db,
                Some(&actor.member_id),
                actor.client_id.as_deref(),
                "node.removed",
                "node",
                &id,
                &serde_json::json!({"revocation_preserved":true}),
            )
            .await;
            (StatusCode::OK, Json(serde_json::json!({"removed":true}))).into_response()
        }
        Ok(false) => failure(StatusCode::CONFLICT, "Only a revoked node can be removed"),
        Err(error) => failure(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

#[derive(Deserialize)]
struct UpdateMember {
    role: Option<String>,
    roles: Option<Vec<String>>,
    status: String,
}
#[derive(Deserialize)]
struct UpdateScopes {
    scopes: Vec<String>,
}

async fn session() -> impl IntoResponse {
    Json(serde_json::json!({"csrf":csrf()}))
}

async fn update_member(
    Extension(actor): Extension<Actor>,
    Path(id): Path<String>,
    Json(body): Json<UpdateMember>,
) -> Response {
    let db = match pool().await {
        Ok(db) => db,
        Err(_) => {
            return failure(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Access database unavailable",
            )
        }
    };
    let roles: Vec<access::MemberRole> = match body.roles.as_ref() {
        Some(roles) if !roles.is_empty() => {
            match roles.iter().map(|r| role(r)).collect::<Result<Vec<_>, _>>() {
                Ok(parsed) => parsed,
                Err(_) => return failure(StatusCode::BAD_REQUEST, "Invalid roles"),
            }
        }
        Some(_) => return failure(StatusCode::BAD_REQUEST, "At least one role required"),
        None => match body.role.as_deref().map(role) {
            Some(Ok(role)) => vec![role],
            _ => return failure(StatusCode::BAD_REQUEST, "Invalid role"),
        },
    };
    let members = match access::list_members(&db).await {
        Ok(m) => m,
        Err(_) => return failure(StatusCode::INTERNAL_SERVER_ERROR, "Members unavailable"),
    };
    if actor.role != access::MemberRole::Owner
        && (roles.contains(&access::MemberRole::Owner)
            || members
                .iter()
                .any(|m| m.id == id && m.roles.contains(&access::MemberRole::Owner)))
    {
        return failure(StatusCode::FORBIDDEN, "Only an owner can change ownership");
    }
    match access::update_member_roles(&db, &id, &roles, &body.status).await {
        Ok(()) => {
            let _ = access::audit(
                &db,
                Some(&actor.member_id),
                actor.client_id.as_deref(),
                "member.updated",
                "member",
                &id,
                &serde_json::json!({"roles":body.roles,"role":body.role,"status":body.status}),
            )
            .await;
            Json(serde_json::json!({"updated":true})).into_response()
        }
        Err(_) => failure(
            StatusCode::BAD_REQUEST,
            "Member not found or last active owner cannot be changed",
        ),
    }
}

async fn remove_member(Extension(actor): Extension<Actor>, Path(id): Path<String>) -> Response {
    let db = match pool().await {
        Ok(db) => db,
        Err(_) => {
            return failure(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Access database unavailable",
            )
        }
    };
    let members = match access::list_members(&db).await {
        Ok(members) => members,
        Err(_) => return failure(StatusCode::INTERNAL_SERVER_ERROR, "Members unavailable"),
    };
    if actor.role != access::MemberRole::Owner
        && members
            .iter()
            .any(|member| member.id == id && member.roles.contains(&access::MemberRole::Owner))
    {
        return failure(StatusCode::FORBIDDEN, "Only an owner can remove an owner");
    }
    match access::delete_member(&db, &id).await {
        Ok(()) => {
            let actor_id = (actor.member_id != id).then_some(actor.member_id.as_str());
            let _ = access::audit(
                &db,
                actor_id,
                actor.client_id.as_deref(),
                "member.deleted",
                "member",
                &id,
                &serde_json::json!({}),
            )
            .await;
            Json(serde_json::json!({"deleted": true})).into_response()
        }
        Err(_) => failure(
            StatusCode::BAD_REQUEST,
            "Member not found or the last active owner cannot be removed",
        ),
    }
}

async fn update_scopes(
    Extension(actor): Extension<Actor>,
    Path(id): Path<String>,
    Json(body): Json<UpdateScopes>,
) -> Response {
    let db = match pool().await {
        Ok(db) => db,
        Err(_) => {
            return failure(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Access database unavailable",
            )
        }
    };
    if let Err(resp) = may_manage_client(&db, &actor, &id).await {
        return resp.into_response();
    }
    match access::update_client_scopes(&db, &id, &body.scopes).await {
        Ok(()) => {
            let _ = access::audit(
                &db,
                Some(&actor.member_id),
                actor.client_id.as_deref(),
                "client.scopes_updated",
                "client",
                &id,
                &serde_json::json!({"scopes":body.scopes}),
            )
            .await;
            Json(serde_json::json!({"updated":true})).into_response()
        }
        Err(_) => failure(
            StatusCode::BAD_REQUEST,
            "Invalid scopes or inactive client/member",
        ),
    }
}

async fn rotate_token(Extension(actor): Extension<Actor>, Path(id): Path<String>) -> Response {
    let db = match pool().await {
        Ok(db) => db,
        Err(_) => {
            return failure(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Access database unavailable",
            )
        }
    };
    if let Err(resp) = may_manage_client(&db, &actor, &id).await {
        return resp.into_response();
    }
    match access::rotate_client_credential(&db, &id).await {
        Ok(credential) => {
            let _ = access::audit(
                &db,
                Some(&actor.member_id),
                actor.client_id.as_deref(),
                "client.token_rotated",
                "client",
                &id,
                &serde_json::json!({"credential_id":credential.credential_id}),
            )
            .await;
            (
                StatusCode::CREATED,
                Json(serde_json::json!({"credential":credential})),
            )
                .into_response()
        }
        Err(_) => failure(StatusCode::BAD_REQUEST, "Client or member is not active"),
    }
}

async fn revoke_token(Extension(actor): Extension<Actor>, Path(id): Path<String>) -> Response {
    let db = match pool().await {
        Ok(db) => db,
        Err(_) => {
            return failure(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Access database unavailable",
            )
        }
    };
    match access::revoke_client_credential(&db, &id).await {
        Ok(true) => {
            let _ = access::audit(
                &db,
                Some(&actor.member_id),
                actor.client_id.as_deref(),
                "client.token_revoked",
                "credential",
                &id,
                &serde_json::json!({}),
            )
            .await;
            Json(serde_json::json!({"revoked":true})).into_response()
        }
        Ok(false) => failure(
            StatusCode::NOT_FOUND,
            "Credential not found or already revoked",
        ),
        Err(_) => failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Credential revocation failed",
        ),
    }
}

async fn allow_reenrollment(
    Extension(actor): Extension<Actor>,
    Path(id): Path<String>,
) -> Response {
    let db = match pool().await {
        Ok(db) => db,
        Err(_) => {
            return failure(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Access database unavailable",
            )
        }
    };
    match access::allow_node_reenrollment(&db, &id).await {
        Ok(true) => {
            let _ = access::audit(
                &db,
                Some(&actor.member_id),
                actor.client_id.as_deref(),
                "node.reenrollment_allowed",
                "node",
                &id,
                &serde_json::json!({}),
            )
            .await;
            Json(serde_json::json!({"allowed":true})).into_response()
        }
        Ok(false) => failure(StatusCode::NOT_FOUND, "Blocked node not found"),
        Err(_) => failure(StatusCode::INTERNAL_SERVER_ERROR, "Node update failed"),
    }
}

/// Who manages the rules and skills of the global level, and who may: every
/// owner, plus the members an owner appointed.
async fn list_global_policy_managers(Extension(actor): Extension<Actor>) -> Response {
    let Ok(db) = pool().await else {
        return failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Access database unavailable",
        );
    };
    match access::list_global_policy_managers(&db).await {
        Ok(managers) => Json(serde_json::json!({
            "managers": managers,
            // Whether the caller may appoint and revoke.
            "owner": actor.role == access::MemberRole::Owner,
        }))
        .into_response(),
        Err(_) => failure(StatusCode::INTERNAL_SERVER_ERROR, "Managers unavailable"),
    }
}

const OWNER_APPOINTS: &str = "Only an owner can appoint or revoke a global policy manager";

async fn set_global_policy_manager(actor: Actor, member: String, appoint: bool) -> Response {
    let Ok(db) = pool().await else {
        return failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Access database unavailable",
        );
    };
    if actor.role != access::MemberRole::Owner {
        let _ = access::audit(
            &db,
            Some(&actor.member_id),
            actor.client_id.as_deref(),
            "authorization.denied",
            "member",
            &member,
            &serde_json::json!({ "action": "global_policy.manager", "via": "command-center" }),
        )
        .await;
        return failure(StatusCode::FORBIDDEN, OWNER_APPOINTS);
    }
    let changed = if appoint {
        access::grant_global_policy_manager(&db, &member, &actor.member_id).await
    } else {
        access::revoke_global_policy_manager(&db, &member).await
    };
    match changed {
        Ok(changed) => {
            if changed {
                let action = if appoint {
                    "global_policy.manager_granted"
                } else {
                    "global_policy.manager_revoked"
                };
                let _ = access::audit(
                    &db,
                    Some(&actor.member_id),
                    actor.client_id.as_deref(),
                    action,
                    "member",
                    &member,
                    &serde_json::json!({ "via": "command-center" }),
                )
                .await;
            }
            Json(serde_json::json!({ "member_id": member, "manager": appoint, "changed": changed }))
                .into_response()
        }
        Err(error) => failure(StatusCode::BAD_REQUEST, &error.to_string()),
    }
}

async fn appoint_global_policy_manager(
    Extension(actor): Extension<Actor>,
    Path(member): Path<String>,
) -> Response {
    set_global_policy_manager(actor, member, true).await
}

async fn revoke_global_policy_manager(
    Extension(actor): Extension<Actor>,
    Path(member): Path<String>,
) -> Response {
    set_global_policy_manager(actor, member, false).await
}

pub fn router(hub: WebHub) -> Router {
    Router::new()
        .route("/global-policy", get(list_global_policy_managers))
        .route(
            "/global-policy/{member}",
            axum::routing::put(appoint_global_policy_manager).delete(revoke_global_policy_manager),
        )
        .route("/session", get(session))
        .route(
            "/team/{id}",
            axum::routing::patch(update_member).delete(remove_member),
        )
        .route("/clients/{id}/scopes", axum::routing::patch(update_scopes))
        .route("/clients/{id}/rotate", post(rotate_token))
        .route("/credentials/{id}/revoke", post(revoke_token))
        .route("/team", get(list_team).post(create_member))
        .route("/clients", get(list_clients).post(create_client))
        .route("/clients/{id}/token", post(issue_client_token))
        .route("/clients/{id}/revoke", post(revoke_client))
        .route(
            "/nodes/local",
            get(crate::replication_setup::status).post(crate::replication_setup::start),
        )
        .route(
            "/nodes/local/interfaces",
            get(crate::replication_setup::interfaces),
        )
        .route("/nodes/local/stop", post(crate::replication_setup::stop))
        .route(
            "/nodes/local/credential",
            post(crate::replication_setup::credential),
        )
        .route(
            "/nodes/local/remove",
            post(crate::replication_setup::remove),
        )
        .route(
            "/nodes/local/discover",
            post(crate::replication_setup::discover),
        )
        .route("/nodes", get(list_nodes))
        .route("/nodes/{id}/revoke", post(revoke_node))
        .route("/nodes/{id}/remove", post(remove_node))
        .route("/nodes/{id}/reenroll", post(allow_reenrollment))
        .layer(middleware::from_fn_with_state(hub.clone(), authorize))
        .with_state(hub)
}

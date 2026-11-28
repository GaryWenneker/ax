//! Local-owner setup of a persistent standalone node: the HTTP layer over
//! `ax_replication_setup::setup`. Only the owner at the machine may use these
//! handlers; a client token is refused, also with `admin:nodes`.
use crate::{access_api::Actor, workspace_state::WebHub};
use ax_replication_setup::setup::{self, Failure};
pub(crate) use ax_replication_setup::setup::{DiscoveryRequest, ManagedNode, SetupRequest};
use axum::{
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    Extension, Json,
};
use std::path::Path;

fn fail(status: StatusCode, message: &str) -> Response {
    (status, Json(serde_json::json!({"error":message}))).into_response()
}
fn local_owner(actor: &Actor) -> bool {
    actor.client_id.is_none() && actor.role == ax_global_db::access::MemberRole::Owner
}
/// The answer of the shared setup code as the HTTP response it always was.
fn respond(result: Result<serde_json::Value, Failure>) -> Response {
    match result {
        Ok(value) => Json(value).into_response(),
        Err(failure) => {
            let status = match failure.status {
                setup::StatusCode::FORBIDDEN => StatusCode::FORBIDDEN,
                setup::StatusCode::BAD_REQUEST => StatusCode::BAD_REQUEST,
                setup::StatusCode::NOT_FOUND => StatusCode::NOT_FOUND,
                setup::StatusCode::CONFLICT => StatusCode::CONFLICT,
                setup::StatusCode::INTERNAL_SERVER_ERROR => StatusCode::INTERNAL_SERVER_ERROR,
            };
            fail(status, &failure.message)
        }
    }
}

/// Reuse or start the saved service when web/MCP starts. Child lifetime is
/// independent of IDE refreshes, with authenticated local stop from Settings.
pub async fn auto_start(root: &Path) -> Result<(), String> {
    if let Err(error) = crate::remote_host::auto_start(root).await {
        tracing::warn!("Remote host auto-start failed: {error}");
    }
    setup::auto_start(root).await
}

pub(crate) async fn interfaces(Extension(actor): Extension<Actor>) -> Response {
    if !local_owner(&actor) {
        return fail(
            StatusCode::FORBIDDEN,
            "Only the local Owner can select an interface",
        );
    }
    respond(setup::interfaces().await)
}

pub(crate) async fn status(
    State(hub): State<WebHub>,
    Extension(actor): Extension<Actor>,
) -> Response {
    if !local_owner(&actor) {
        return fail(
            StatusCode::FORBIDDEN,
            "Open the local owner Command Center to configure this node",
        );
    }
    let (root, pool) = {
        let state = hub.read().await;
        (state.project_root.clone(), state.graph_pool.clone())
    };
    let access = match crate::access_api::pool().await {
        Ok(pool) => pool,
        Err(error) => return fail(StatusCode::INTERNAL_SERVER_ERROR, &error),
    };
    let mut managed = hub.replication.lock().await;
    respond(setup::status(&root, &pool, &access, &mut managed).await)
}

pub(crate) async fn start(
    State(hub): State<WebHub>,
    Extension(actor): Extension<Actor>,
    Json(request): Json<SetupRequest>,
) -> Response {
    if !local_owner(&actor) {
        return fail(
            StatusCode::FORBIDDEN,
            "Only the local Owner can configure replication",
        );
    }
    let root = hub.read().await.project_root.clone();
    let mut managed = hub.replication.lock().await;
    respond(setup::start(&root, &mut managed, request).await)
}

pub(crate) async fn stop(
    State(hub): State<WebHub>,
    Extension(actor): Extension<Actor>,
) -> Response {
    if !local_owner(&actor) {
        return fail(
            StatusCode::FORBIDDEN,
            "Only the local Owner can stop replication",
        );
    }
    let root = hub.read().await.project_root.clone();
    let mut managed = hub.replication.lock().await;
    respond(setup::stop(&root, &mut managed).await)
}

pub(crate) async fn credential(
    State(hub): State<WebHub>,
    Extension(actor): Extension<Actor>,
) -> Response {
    if !local_owner(&actor) {
        return fail(
            StatusCode::FORBIDDEN,
            "Only the local Owner can view the replication credential",
        );
    }
    let root = hub.read().await.project_root.clone();
    respond(setup::credential(&root).await)
}

pub(crate) async fn remove(
    State(hub): State<WebHub>,
    Extension(actor): Extension<Actor>,
) -> Response {
    if !local_owner(&actor) {
        return fail(
            StatusCode::FORBIDDEN,
            "Only the local Owner can remove replication configuration",
        );
    }
    let root = hub.read().await.project_root.clone();
    let access = crate::access_api::pool().await;
    let mut managed = hub.replication.lock().await;
    respond(setup::remove(&root, access, &mut managed).await)
}

pub(crate) async fn discover(
    State(hub): State<WebHub>,
    Extension(actor): Extension<Actor>,
    Json(request): Json<DiscoveryRequest>,
) -> Response {
    if !local_owner(&actor) {
        return fail(
            StatusCode::FORBIDDEN,
            "Only the local Owner can discover nodes",
        );
    }
    let root = hub.read().await.project_root.clone();
    respond(setup::discover(&root, request).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_owner_control_cannot_be_granted_to_client_tokens_or_admins() {
        let mut actor = Actor {
            member_id: "owner".into(),
            client_id: None,
            role: ax_global_db::access::MemberRole::Owner,
        };
        assert!(local_owner(&actor));
        actor.client_id = Some("client".into());
        assert!(!local_owner(&actor));
        actor.client_id = None;
        actor.role = ax_global_db::access::MemberRole::Admin;
        assert!(!local_owner(&actor));
    }
}

//! Who may change the rules and skills of the global level through the
//! Command Center (docs/specs/global-policy-managers/SPEC.md, part C).
//!
//! They apply to every project of this machine, so a change needs more than
//! write access to the selected project: an owner, or a member an owner
//! appointed. A share link is not an identity: a request without a signed-in
//! member counts only when it comes from this computer itself.

use ax_global_db::access;
use axum::http::{Extensions, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;

pub(crate) const DENIED: &str = "Only an owner or a global policy manager that an owner appointed can change global rules and skills. Sign in to the Command Center as one, or ask an owner to appoint you.";
const NOT_LOCAL: &str = "Global rules and skills can be changed on the computer that runs the Command Center, or after signing in as an owner or an appointed global policy manager.";

fn forbidden(message: &str) -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(serde_json::json!({ "error": message, "code": "global_policy_forbidden" })),
    )
        .into_response()
}

/// The signed-in member, as [`crate::web_auth::gate`] left it on the request.
pub(crate) fn signed_in_member(extensions: &Extensions) -> Option<String> {
    extensions.get::<crate::web_auth::SignedIn>()?;
    extensions.get::<String>().cloned()
}

/// Passes a request that may change global rules and skills; answers 403
/// otherwise. `what` names the refused action in the audit trail.
pub(crate) async fn require(
    headers: &HeaderMap,
    member: Option<&str>,
    what: &str,
) -> Result<(), Box<Response>> {
    if let Some(member) = member {
        let pool = crate::global_pool::global_pool().await.map_err(|_| {
            Box::new(
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": "Access database unavailable" })),
                )
                    .into_response(),
            )
        })?;
        // A database error must refuse, never allow.
        if access::may_manage_global_policy(&pool, member)
            .await
            .unwrap_or(false)
        {
            return Ok(());
        }
        let _ = access::audit(
            &pool,
            Some(member),
            None,
            "authorization.denied",
            "scope",
            access::GLOBAL_POLICY_SCOPE,
            &serde_json::json!({ "action": what, "via": "command-center" }),
        )
        .await;
        return Err(Box::new(forbidden(DENIED)));
    }
    // Nobody is signed in: sign-in is off, or the gate let a share token
    // through to the vault. A share token is not an identity, so only the
    // person at this computer counts: the owner's own browser or mounted drive.
    if crate::local_owner::local_peer(headers) {
        return Ok(());
    }
    Err(Box::new(forbidden(NOT_LOCAL)))
}

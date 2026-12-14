//! Who may change a rule or skill outside the project scope through
//! `ax_policy_manage` (docs/specs/admin-context-menus/SPEC.md, part A).
//!
//! `ax_policy_manage` changes project items only. The remote server widens
//! that for one call when the credential holds the global policy capability
//! (an owner, a manager an owner appointed, or the project admin grant): it
//! runs the call inside [`with`]. Nothing a caller sends can set it, and a
//! call on stdio never carries it.

use serde_json::{json, Value};

/// The holder of the global policy capability that makes the current call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    /// Written to the audit trail, e.g. `key:ops` or `client:<id>`.
    pub label: String,
    pub member_id: Option<String>,
    pub client_id: Option<String>,
}

tokio::task_local! {
    static GRANT: Option<Grant>;
}

/// Runs `call` for a caller that holds (`Some`) or lacks (`None`) the capability.
pub async fn with<F: std::future::Future>(grant: Option<Grant>, call: F) -> F::Output {
    GRANT.scope(grant, call).await
}

/// The grant of the call that is running; `None` outside [`with`].
pub fn current() -> Option<Grant> {
    GRANT.try_with(Clone::clone).ok().flatten()
}

/// The scopes a holder may change besides `project`.
pub const WIDE_SCOPES: &[&str] = &["company", "workspace", "private_user", "private_project"];

/// One row in the audit trail of the machine for a change outside the project
/// scope. Best effort, as for `ax_global_policy`: the change stands without it.
/// The text of the item is never written.
pub async fn audit(grant: &Grant, event: &str, kind: &str, id: &str, scope: &str, project: &str) {
    let Ok(path) = ax_global_db::global_db_path() else {
        return;
    };
    let Ok(pool) = ax_global_db::open_and_init(&path).await else {
        return;
    };
    let details: Value = json!({
        "actor": grant.label,
        "via": "remote-mcp",
        "tool": "ax_policy_manage",
        "scope": scope,
        "project": project,
    });
    let _ = ax_global_db::access::audit(
        &pool,
        grant.member_id.as_deref(),
        grant.client_id.as_deref(),
        event,
        &format!("policy_{kind}"),
        id,
        &details,
    )
    .await;
    pool.close().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_grant_exists_only_inside_with() {
        assert_eq!(current(), None);
        let grant = Grant {
            label: "key:ops".into(),
            member_id: None,
            client_id: None,
        };
        assert_eq!(
            with(Some(grant.clone()), async { current() }).await,
            Some(grant)
        );
        assert_eq!(with(None, async { current() }).await, None);
        assert_eq!(current(), None);
    }
}

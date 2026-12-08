//! Writer side of the verified replication binding (AX-SPEC-INTELLIGENCE-001
//! P14 plan decision 6, OD-30 answer 3, OD-37 answer 6).
//!
//! The node process binds every registered project after each exchange
//! with the primary: `ax server sync` (and the periodic or pushed sync of
//! `ax server run`) on a Replica, and every `publish` on the Primary. The
//! target comes only from the validated [`ServerConfig`] and the project's
//! own `ax.db` (its offline identity) and checkout (its canonical root),
//! never from request input. The contract, table and reader are
//! [`ax_db::replication_binding`]; `ax-knowledge` reads it.
//!
//! - A successful exchange writes `write_success` (it clears a refusal).
//! - HTTP 401 or 403 from the primary writes `write_refused`.
//! - Any other error writes nothing: the binding keeps its last state.
//!
//! Ordinary replication never depends on the binding: a failed binding
//! write is reported and the exchange result stands.

use crate::server_config::{NodeRole, ProjectRegistration, ServerConfig};
use crate::server_replica::ReplicationError;
use ax_db::replication_binding::{self, BindingRole, BindingTarget};
use sqlx::SqlitePool;

/// What an exchange with the primary did, for the binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// The exchange succeeded.
    Success,
    /// The primary answered HTTP 401 or 403.
    Refused,
}

/// The binding role of a node role.
pub(crate) const fn role(role: NodeRole) -> BindingRole {
    match role {
        NodeRole::Primary => BindingRole::Primary,
        NodeRole::Replica => BindingRole::Replica,
    }
}

/// Milliseconds since the Unix epoch on this node's clock.
pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// The canonical root of a registered checkout, in the form `ax-knowledge`
/// records as the store alias (`project::canonical_root`), so the reader's
/// equality check matches.
pub(crate) fn canonical_root(project: &ProjectRegistration) -> String {
    ax_knowledge::project::canonical_root(&project.path)
        .to_string_lossy()
        .into_owned()
}

/// The binding target of `project` on this node. The ids and the role are
/// the validated server configuration; the offline identity is the one this
/// `ax.db` holds (created once, as the offline spool does).
pub(crate) async fn target(
    config: &ServerConfig,
    project: &ProjectRegistration,
    pool: &SqlitePool,
) -> Result<BindingTarget, String> {
    let offline_identity = ax_memory::offline::project_identity(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(BindingTarget {
        cluster_id: config.cluster_id.clone(),
        project_id: project.id.clone(),
        node_id: config.node_id.clone(),
        role: role(config.role),
        offline_identity,
        canonical_root: canonical_root(project),
    })
}

/// Record `outcome` for `project` in the `ax.db` behind `pool`.
pub(crate) async fn record_in(
    pool: &SqlitePool,
    config: &ServerConfig,
    project: &ProjectRegistration,
    outcome: Outcome,
    now_ms: i64,
) -> Result<(), String> {
    let target = target(config, project, pool).await?;
    let written = match outcome {
        Outcome::Success => replication_binding::write_success(pool, &target, now_ms).await,
        Outcome::Refused => replication_binding::write_refused(pool, &target, now_ms).await,
    };
    written.map_err(|e| e.to_string())
}

/// Record `outcome` for `project`, opening its `ax.db`.
pub(crate) async fn record(
    config: &ServerConfig,
    project: &ProjectRegistration,
    outcome: Outcome,
    now_ms: i64,
) -> Result<(), String> {
    let ax = ax_core::Ax::open(&project.path)
        .await
        .map_err(|e| e.to_string())?;
    record_in(ax.db_pool(), config, project, outcome, now_ms).await
}

/// The binding outcome of one replica sync attempt: a success, a refusal by
/// the primary (an HTTP 401 or 403 status kept in the error, P14-R10-F06),
/// or `None` for every other error.
pub(crate) fn outcome_of(result: &Result<(String, String), ReplicationError>) -> Option<Outcome> {
    match result {
        Ok(_) => Some(Outcome::Success),
        Err(error) if error.primary_refused() => Some(Outcome::Refused),
        Err(_) => None,
    }
}

/// Bind `project` after one replica sync attempt. Returns what was
/// recorded; other errors record nothing.
pub(crate) async fn after_sync(
    config: &ServerConfig,
    project: &ProjectRegistration,
    result: &Result<(String, String), ReplicationError>,
    now_ms: i64,
) -> Result<Option<Outcome>, String> {
    let Some(outcome) = outcome_of(result) else {
        return Ok(None);
    };
    record(config, project, outcome, now_ms).await?;
    Ok(Some(outcome))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ax_db::replication_binding::LeaseState;

    fn config(path: &std::path::Path, role: NodeRole) -> ServerConfig {
        ServerConfig {
            schema_version: 1,
            cluster_id: "team".into(),
            node_id: if role == NodeRole::Primary {
                "primary".into()
            } else {
                "replica".into()
            },
            role,
            primary_url: match role {
                NodeRole::Primary => None,
                NodeRole::Replica => Some("https://example.test".into()),
            },
            projects: vec![ProjectRegistration {
                id: "project".into(),
                path: path.into(),
                token_env: "AX_TEST_UNUSED_BINDING_TOKEN".into(),
            }],
        }
    }

    /// Decision 6: a sync binds the project with the server's ids and role
    /// and the checkout's own identity and canonical root, and the reader
    /// finds it only under that identity and root.
    #[tokio::test]
    async fn sync_binds_the_project_with_identity_and_root() {
        let dir = tempfile::tempdir().unwrap();
        let ax = ax_core::Ax::init(dir.path()).await.unwrap();
        let config = config(dir.path(), NodeRole::Replica);
        let project = &config.projects[0];
        let ok = Ok(("staged_only".to_string(), "revision".to_string()));
        assert_eq!(
            after_sync(&config, project, &ok, 1_000).await.unwrap(),
            Some(Outcome::Success)
        );
        let identity = ax_memory::offline::project_identity(ax.db_pool())
            .await
            .unwrap();
        let root = canonical_root(project);
        let bound = replication_binding::read(ax.db_pool(), &identity, &root)
            .await
            .unwrap()
            .expect("the sync bound the project");
        assert_eq!(bound.cluster_id, "team");
        assert_eq!(bound.project_id, "project");
        assert_eq!(bound.node_id, "replica");
        assert_eq!(bound.role, BindingRole::Replica);
        assert_eq!(bound.offline_identity, identity);
        assert_eq!(bound.canonical_root, root);
        assert_eq!(bound.bound_at_ms, 1_000);
        assert_eq!(bound.last_success_ms, Some(1_000));
        assert_eq!(bound.refused_at_ms, None);
        assert_eq!(bound.lease(2_000, 10_000), LeaseState::Live);
        // The identity is the one the knowledge store is keyed by, and the
        // root is the one it records as its alias.
        let key = ax_knowledge::resolve_project_key(ax.db_pool(), None, dir.path())
            .await
            .unwrap();
        assert_eq!(key.key, identity);
        assert_eq!(key.local_alias.as_deref(), Some(root.as_str()));
        // Another root (a moved or copied checkout) is not bound.
        assert!(
            replication_binding::read(ax.db_pool(), &identity, "/elsewhere")
                .await
                .unwrap()
                .is_none()
        );
        // A later success keeps the binding and moves the last success.
        after_sync(&config, project, &ok, 5_000).await.unwrap();
        let bound = replication_binding::read(ax.db_pool(), &identity, &root)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(bound.bound_at_ms, 1_000);
        assert_eq!(bound.last_success_ms, Some(5_000));
        // A network error that is not a refusal records nothing, even when
        // its text mentions a refusal status.
        let offline = Err(ReplicationError::from(
            "error sending request: connection refused (returned HTTP 401)",
        ));
        assert_eq!(
            after_sync(&config, project, &offline, 9_000).await.unwrap(),
            None
        );
        let unchanged = replication_binding::read(ax.db_pool(), &identity, &root)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(unchanged, bound);
    }

    /// The Primary binds with its own role on publish.
    #[tokio::test]
    async fn primary_binds_with_its_role() {
        let dir = tempfile::tempdir().unwrap();
        let ax = ax_core::Ax::init(dir.path()).await.unwrap();
        let config = config(dir.path(), NodeRole::Primary);
        record_in(
            ax.db_pool(),
            &config,
            &config.projects[0],
            Outcome::Success,
            7,
        )
        .await
        .unwrap();
        let bound = replication_binding::read_recorded(ax.db_pool())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(bound.role, BindingRole::Primary);
        assert_eq!(bound.node_id, "primary");
        assert_eq!(bound.last_success_ms, Some(7));
    }
}

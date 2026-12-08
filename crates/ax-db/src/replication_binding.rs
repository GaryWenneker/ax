//! The verified binding between a replication project and this checkout
//! (AX-SPEC-INTELLIGENCE-001 P14 plan decision 6, OD-30 answer 3, owner
//! decision OD-37 answer 6).
//!
//! One ad-hoc table, [`TABLE`], in the project `ax.db`, as the other
//! `ax_replica_*` ledgers are: created by [`ensure`], no migration, and in
//! neither replicated table list (`TABLES` here in `replication` and in
//! `ax_usage::replication`), so a binding never leaves this node.
//!
//! - **Writer.** Only the node process (`ax server sync`, `ax server run` and
//!   `publish`, ax-cli `replication` feature), from its validated
//!   `ServerConfig` and the project's own offline identity and canonical
//!   root, never from caller input. [`write_success`] after a successful
//!   exchange with the primary (it clears a refusal); [`write_refused`]
//!   after the primary answered HTTP 401 or 403.
//! - **Reader.** `ax-knowledge`, through [`read`]: a binding counts only
//!   while its offline identity and canonical root equal the current ones,
//!   so a moved or copied checkout is unbound until the next sync binds it
//!   again. [`read_recorded`] returns the stored row unverified, for status
//!   texts that explain why a binding does not apply.
//! - **Key.** The knowledge key stays the offline identity. The replication
//!   id is an alias of it; no store is re-keyed.
//!
//! Times are milliseconds since the Unix epoch on this node's clock,
//! passed in by the caller. The lease ([`Binding::lease`]) is a policy
//! bound, not a security proof: a refusal is the hard control.

use anyhow::Result;
use sqlx::{Row, SqlitePool};

use crate::replication::valid_id;

/// The table of the binding in the project `ax.db`.
pub const TABLE: &str = "ax_replica_binding";

/// Longest offline identity or canonical root accepted, in bytes.
pub const MAX_VALUE_BYTES: usize = 4096;

/// Milliseconds in one day, for lease lengths given in days.
pub const DAY_MS: i64 = 24 * 60 * 60 * 1000;

const CREATE: &str = "CREATE TABLE IF NOT EXISTS ax_replica_binding (\
offline_identity TEXT PRIMARY KEY NOT NULL,\
cluster_id TEXT NOT NULL,\
project_id TEXT NOT NULL,\
node_id TEXT NOT NULL,\
role TEXT NOT NULL CHECK (role IN ('primary','replica')),\
canonical_root TEXT NOT NULL,\
bound_at_ms INTEGER NOT NULL,\
last_success_ms INTEGER,\
refused_at_ms INTEGER)";

/// The role this node has in the cluster (`ServerConfig::role`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BindingRole {
    Primary,
    Replica,
}

impl BindingRole {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Replica => "replica",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "primary" => Some(Self::Primary),
            "replica" => Some(Self::Replica),
            _ => None,
        }
    }
}

/// What the node process binds: its validated server state and the
/// project's own identity. Never built from caller input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindingTarget {
    /// `ServerConfig::cluster_id`.
    pub cluster_id: String,
    /// The replication project id (`ProjectRegistration::id`).
    pub project_id: String,
    /// `ServerConfig::node_id`.
    pub node_id: String,
    pub role: BindingRole,
    /// The per-database offline identity of this `ax.db`
    /// (`project_metadata` key `offline_project_id`).
    pub offline_identity: String,
    /// The canonical root of the checkout this `ax.db` belongs to.
    pub canonical_root: String,
}

impl BindingTarget {
    fn validate(&self) -> Result<()> {
        anyhow::ensure!(
            valid_id(&self.cluster_id) && valid_id(&self.project_id) && valid_id(&self.node_id),
            "replication binding: cluster, project and node ids must be letters, digits, '-' or '_'"
        );
        anyhow::ensure!(
            usable(&self.offline_identity),
            "replication binding: invalid offline identity"
        );
        anyhow::ensure!(
            usable(&self.canonical_root),
            "replication binding: invalid canonical root"
        );
        Ok(())
    }
}

/// A stored binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    pub cluster_id: String,
    pub project_id: String,
    pub node_id: String,
    pub role: BindingRole,
    pub offline_identity: String,
    pub canonical_root: String,
    /// When this cluster, project, node, role and root were first bound.
    pub bound_at_ms: i64,
    /// The last successful exchange with the primary; `None` when the
    /// first attempt was refused.
    pub last_success_ms: Option<i64>,
    /// When the primary last refused this node (HTTP 401 or 403); cleared
    /// by the next success.
    pub refused_at_ms: Option<i64>,
}

/// Whether replica-origin data of a binding may still count (P14 plan
/// decision 5). Learned memory only; ordinary replication ignores it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LeaseState {
    /// The last success is younger than the lease and no refusal followed.
    Live,
    /// The last success is older than the lease.
    Expired,
    /// The primary refused this node after its last success (or before
    /// any).
    Refused,
}

impl LeaseState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::Expired => "expired",
            Self::Refused => "refused",
        }
    }
}

impl Binding {
    /// Whether this binding belongs to the checkout with this identity and
    /// canonical root.
    pub fn matches(&self, offline_identity: &str, canonical_root: &str) -> bool {
        self.offline_identity == offline_identity && self.canonical_root == canonical_root
    }

    /// The lease state at `now_ms` for a lease of `lease_ms`. A refusal
    /// wins over the clock; without a success the lease never started.
    pub fn lease(&self, now_ms: i64, lease_ms: i64) -> LeaseState {
        if self.refused_at_ms.is_some() {
            return LeaseState::Refused;
        }
        match self.last_success_ms {
            Some(success) if now_ms.saturating_sub(success) < lease_ms.max(0) => LeaseState::Live,
            _ => LeaseState::Expired,
        }
    }
}

/// Non-empty, not padded with whitespace, no control character, bounded.
fn usable(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_VALUE_BYTES
        && value.trim() == value
        && !value.chars().any(char::is_control)
}

/// Create the table when it is missing. Only the writer calls it.
pub async fn ensure(pool: &SqlitePool) -> Result<()> {
    sqlx::query(CREATE).execute(pool).await?;
    Ok(())
}

/// Record a successful exchange with the primary at `now_ms`: binds the
/// target (a changed cluster, project, node, role or root starts a new
/// binding), sets `last_success_ms` and clears any refusal.
pub async fn write_success(pool: &SqlitePool, target: &BindingTarget, now_ms: i64) -> Result<()> {
    target.validate()?;
    ensure(pool).await?;
    sqlx::query(
        "INSERT INTO ax_replica_binding(offline_identity,cluster_id,project_id,node_id,role,canonical_root,bound_at_ms,last_success_ms,refused_at_ms) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?7,NULL) \
         ON CONFLICT(offline_identity) DO UPDATE SET \
         bound_at_ms=CASE WHEN cluster_id=excluded.cluster_id AND project_id=excluded.project_id AND node_id=excluded.node_id AND role=excluded.role AND canonical_root=excluded.canonical_root THEN bound_at_ms ELSE excluded.bound_at_ms END,\
         cluster_id=excluded.cluster_id,project_id=excluded.project_id,node_id=excluded.node_id,role=excluded.role,canonical_root=excluded.canonical_root,\
         last_success_ms=excluded.last_success_ms,refused_at_ms=NULL",
    )
    .bind(&target.offline_identity)
    .bind(&target.cluster_id)
    .bind(&target.project_id)
    .bind(&target.node_id)
    .bind(target.role.as_str())
    .bind(&target.canonical_root)
    .bind(now_ms)
    .execute(pool)
    .await?;
    Ok(())
}

/// Record that the primary refused this node (HTTP 401 or 403) at
/// `now_ms`. The binding is kept, with its last success; a changed target
/// starts a new binding without one. Nothing else is deleted: ordinary
/// replicated data stays as it is.
pub async fn write_refused(pool: &SqlitePool, target: &BindingTarget, now_ms: i64) -> Result<()> {
    target.validate()?;
    ensure(pool).await?;
    sqlx::query(
        "INSERT INTO ax_replica_binding(offline_identity,cluster_id,project_id,node_id,role,canonical_root,bound_at_ms,last_success_ms,refused_at_ms) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,NULL,?7) \
         ON CONFLICT(offline_identity) DO UPDATE SET \
         bound_at_ms=CASE WHEN cluster_id=excluded.cluster_id AND project_id=excluded.project_id AND node_id=excluded.node_id AND role=excluded.role AND canonical_root=excluded.canonical_root THEN bound_at_ms ELSE excluded.bound_at_ms END,\
         last_success_ms=CASE WHEN cluster_id=excluded.cluster_id AND project_id=excluded.project_id AND node_id=excluded.node_id AND role=excluded.role AND canonical_root=excluded.canonical_root THEN last_success_ms ELSE NULL END,\
         cluster_id=excluded.cluster_id,project_id=excluded.project_id,node_id=excluded.node_id,role=excluded.role,canonical_root=excluded.canonical_root,\
         refused_at_ms=excluded.refused_at_ms",
    )
    .bind(&target.offline_identity)
    .bind(&target.cluster_id)
    .bind(&target.project_id)
    .bind(&target.node_id)
    .bind(target.role.as_str())
    .bind(&target.canonical_root)
    .bind(now_ms)
    .execute(pool)
    .await?;
    Ok(())
}

async fn table_exists(pool: &SqlitePool) -> Result<bool> {
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='ax_replica_binding')",
    )
    .fetch_one(pool)
    .await?;
    Ok(exists)
}

fn binding(row: &sqlx::sqlite::SqliteRow) -> Result<Binding> {
    let role: String = row.try_get("role")?;
    let role = BindingRole::parse(&role)
        .ok_or_else(|| anyhow::anyhow!("replication binding: unknown role"))?;
    Ok(Binding {
        cluster_id: row.try_get("cluster_id")?,
        project_id: row.try_get("project_id")?,
        node_id: row.try_get("node_id")?,
        role,
        offline_identity: row.try_get("offline_identity")?,
        canonical_root: row.try_get("canonical_root")?,
        bound_at_ms: row.try_get("bound_at_ms")?,
        last_success_ms: row.try_get("last_success_ms")?,
        refused_at_ms: row.try_get("refused_at_ms")?,
    })
}

/// The binding of the checkout with this offline identity and canonical
/// root, or `None` when there is none or it was made for another identity
/// or root (a moved or copied checkout). Never writes: a database without
/// the table has no binding.
pub async fn read(
    pool: &SqlitePool,
    offline_identity: &str,
    canonical_root: &str,
) -> Result<Option<Binding>> {
    if !table_exists(pool).await? {
        return Ok(None);
    }
    let row = sqlx::query(
        "SELECT cluster_id,project_id,node_id,role,offline_identity,canonical_root,bound_at_ms,last_success_ms,refused_at_ms \
         FROM ax_replica_binding WHERE offline_identity=?1",
    )
    .bind(offline_identity)
    .fetch_optional(pool)
    .await?;
    match row {
        Some(row) => {
            let found = binding(&row)?;
            Ok(found
                .matches(offline_identity, canonical_root)
                .then_some(found))
        }
        None => Ok(None),
    }
}

/// The most recently bound row, unverified: for status texts that say why
/// a stored binding does not apply. Never use it to admit data; use
/// [`read`]. Never writes.
pub async fn read_recorded(pool: &SqlitePool) -> Result<Option<Binding>> {
    if !table_exists(pool).await? {
        return Ok(None);
    }
    let row = sqlx::query(
        "SELECT cluster_id,project_id,node_id,role,offline_identity,canonical_root,bound_at_ms,last_success_ms,refused_at_ms \
         FROM ax_replica_binding ORDER BY bound_at_ms DESC, offline_identity LIMIT 1",
    )
    .fetch_optional(pool)
    .await?;
    row.as_ref().map(binding).transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn open(dir: &std::path::Path) -> crate::Database {
        crate::Database::open(&dir.join("ax.db")).await.unwrap()
    }

    fn target(role: BindingRole) -> BindingTarget {
        BindingTarget {
            cluster_id: "cluster-1".into(),
            project_id: "project_a".into(),
            node_id: "node-2".into(),
            role,
            offline_identity: "offline-identity-1".into(),
            canonical_root: "/work/project-a".into(),
        }
    }

    /// Decision 6: a binding written by the node reads back for its own
    /// identity and root only; a refusal keeps the last success and the
    /// next success clears it; foreign identities, moved roots and invalid
    /// targets are refused.
    #[tokio::test]
    async fn binding_round_trips_and_rejects_foreign_identity() {
        let dir = tempfile::tempdir().unwrap();
        let db = open(dir.path()).await;
        let pool = db.pool();
        let t = target(BindingRole::Replica);

        // No table: nothing bound, and reading creates nothing.
        assert_eq!(
            read(pool, &t.offline_identity, &t.canonical_root)
                .await
                .unwrap(),
            None
        );
        assert_eq!(read_recorded(pool).await.unwrap(), None);
        assert!(!table_exists(pool).await.unwrap());

        write_success(pool, &t, 1_000).await.unwrap();
        let bound = read(pool, &t.offline_identity, &t.canonical_root)
            .await
            .unwrap()
            .expect("bound");
        assert_eq!(
            bound,
            Binding {
                cluster_id: "cluster-1".into(),
                project_id: "project_a".into(),
                node_id: "node-2".into(),
                role: BindingRole::Replica,
                offline_identity: "offline-identity-1".into(),
                canonical_root: "/work/project-a".into(),
                bound_at_ms: 1_000,
                last_success_ms: Some(1_000),
                refused_at_ms: None,
            }
        );
        assert_eq!(read_recorded(pool).await.unwrap(), Some(bound.clone()));

        // A foreign identity or a moved checkout is not bound.
        assert_eq!(
            read(pool, "offline-identity-2", &t.canonical_root)
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            read(pool, &t.offline_identity, "/elsewhere").await.unwrap(),
            None
        );
        // The recorded row still shows what is stored.
        assert!(read_recorded(pool).await.unwrap().is_some());

        // A refusal keeps the binding and its last success.
        write_refused(pool, &t, 2_000).await.unwrap();
        let refused = read(pool, &t.offline_identity, &t.canonical_root)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(refused.bound_at_ms, 1_000);
        assert_eq!(refused.last_success_ms, Some(1_000));
        assert_eq!(refused.refused_at_ms, Some(2_000));
        assert_eq!(refused.lease(2_001, 30 * DAY_MS), LeaseState::Refused);

        // The next success clears it and keeps the binding time.
        write_success(pool, &t, 3_000).await.unwrap();
        let again = read(pool, &t.offline_identity, &t.canonical_root)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(again.bound_at_ms, 1_000);
        assert_eq!(again.last_success_ms, Some(3_000));
        assert_eq!(again.refused_at_ms, None);
        assert_eq!(again.lease(3_000 + DAY_MS, 30 * DAY_MS), LeaseState::Live);
        assert_eq!(
            again.lease(3_000 + 30 * DAY_MS, 30 * DAY_MS),
            LeaseState::Expired
        );

        // A moved root rebinds on the next sync: a new binding time.
        let moved = BindingTarget {
            canonical_root: "/work/moved".into(),
            ..t.clone()
        };
        write_success(pool, &moved, 4_000).await.unwrap();
        assert_eq!(
            read(pool, &t.offline_identity, &t.canonical_root)
                .await
                .unwrap(),
            None
        );
        let rebound = read(pool, &moved.offline_identity, &moved.canonical_root)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(rebound.bound_at_ms, 4_000);

        // A refusal for a changed target starts a binding without success.
        let other = BindingTarget {
            project_id: "project_b".into(),
            ..moved.clone()
        };
        write_refused(pool, &other, 5_000).await.unwrap();
        let refused_first = read(pool, &other.offline_identity, &other.canonical_root)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(refused_first.project_id, "project_b");
        assert_eq!(refused_first.bound_at_ms, 5_000);
        assert_eq!(refused_first.last_success_ms, None);
        assert_eq!(refused_first.lease(5_000, 30 * DAY_MS), LeaseState::Refused);

        // Invalid targets are refused and write nothing.
        for bad in [
            BindingTarget {
                cluster_id: "a/b".into(),
                ..t.clone()
            },
            BindingTarget {
                project_id: String::new(),
                ..t.clone()
            },
            BindingTarget {
                offline_identity: " padded".into(),
                ..t.clone()
            },
            BindingTarget {
                canonical_root: "/a\nb".into(),
                ..t.clone()
            },
        ] {
            assert!(write_success(pool, &bad, 6_000).await.is_err(), "{bad:?}");
            assert!(write_refused(pool, &bad, 6_000).await.is_err(), "{bad:?}");
        }
        let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ax_replica_binding")
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(rows, 1);
    }

    /// The text of a `const TABLES: &[&str] = &[ ... ];` list in `source`.
    fn tables_list(source: &str) -> &str {
        let start = source
            .find("const TABLES: &[&str] = &[")
            .expect("a TABLES list");
        let rest = &source[start..];
        &rest[..rest.find("];").expect("the end of the TABLES list")]
    }

    /// Decision 6: the binding is in neither replicated table list (the
    /// graph and history datasets of this crate, the usage history of
    /// `ax-usage`), so it never leaves this node.
    #[test]
    fn binding_table_is_not_a_replicated_table() {
        let lists = [
            ("ax-db", tables_list(include_str!("replication.rs"))),
            (
                "ax-usage",
                tables_list(include_str!("../../ax-usage/src/replication.rs")),
            ),
        ];
        for (crate_name, list) in lists {
            assert!(list.contains("\"nodes\"") || list.contains("\"mcp_call_log\""));
            assert!(
                !list.contains(&format!("\"{TABLE}\"")),
                "{TABLE} is replicated by {crate_name}"
            );
            assert!(!list.contains("ax_replica_"), "{crate_name}: {list}");
        }
        assert!(CREATE.contains(TABLE));
        // The role is closed: an unknown role parses to nothing.
        assert_eq!(BindingRole::parse("primary"), Some(BindingRole::Primary));
        assert_eq!(BindingRole::parse("replica"), Some(BindingRole::Replica));
        assert_eq!(BindingRole::parse("Replica"), None);
    }
}

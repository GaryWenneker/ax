//! The project key a knowledge store is keyed by (decision 2, ADR-008).
//!
//! - The replication project id when the server resolved one for the
//!   project ([`ax_memory::provider::ResolvedProject::replication_id`]). No
//!   local table maps a checkout to its replication id yet; that verified
//!   mapping is P12, so callers pass the id they hold from server state and
//!   never from caller input.
//! - Otherwise the per-database offline project identity
//!   ([`ax_memory::offline::project_identity`]), as in P04 decision 6.
//!
//! The local checkout path is recorded as an alias only. It is never the
//! key, so moving a checkout keeps its knowledge.
//!
//! **Replication binding (P14 decisions 5 and 6).** The node process
//! records which replication project this checkout is bound to
//! (`ax_db::replication_binding`). Learned memory reads it with
//! [`read_replica_binding`] only, and accepts it only while its offline
//! identity and canonical root equal the current ones. The binding gives the
//! [`ReplicaLease`]: once it is expired or refused, replica-origin sources
//! no longer count and the records they supported are invalidated with
//! `source_revoked` at the next run (and hidden at read time). Without a
//! matching binding the lease fails closed whenever there is replica data to
//! judge (P14-R10-F01): a checkout that holds replica-origin memories, or
//! whose `ax.db` records a binding for another identity or root (a moved or
//! copied checkout), is [`ReplicaLease::Detached`] until the next successful
//! sync binds it. The knowledge key stays the offline identity; the
//! replication id is an alias of it.

use std::path::{Path, PathBuf};

use ax_db::replication_binding::{Binding, LeaseState};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::error::{KnowledgeError, Result};

/// Where a project key came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeySource {
    /// The replication project id (ADR-008).
    Replication,
    /// The per-database offline identity in `project_metadata`.
    OfflineIdentity,
}

impl KeySource {
    pub fn as_str(self) -> &'static str {
        match self {
            KeySource::Replication => "replication",
            KeySource::OfflineIdentity => "offline_identity",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "replication" => Some(KeySource::Replication),
            "offline_identity" => Some(KeySource::OfflineIdentity),
            _ => None,
        }
    }
}

/// A resolved project key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectKey {
    /// The key records and access scopes carry.
    pub key: String,
    pub source: KeySource,
    /// The canonical local root, recorded as an alias only.
    pub local_alias: Option<String>,
}

impl ProjectKey {
    /// A key the caller already holds. Refused when empty or padded with
    /// whitespace (as `ResolvedProject::activation_key` does).
    pub fn new(
        key: impl Into<String>,
        source: KeySource,
        local_alias: Option<String>,
    ) -> Result<Self> {
        let key = key.into();
        if !usable(&key) {
            return Err(KnowledgeError::Invalid(
                "project key is empty or padded with whitespace".into(),
            ));
        }
        Ok(Self {
            key,
            source,
            local_alias,
        })
    }

    /// The directory name of this project under `learned-memory/`: the key
    /// itself when it is a plain name (letters, digits, `-`, `_`, `.`, at
    /// most 64 characters, not starting with a dot), otherwise `k-` plus 32
    /// hex digits of its blake3 hash. Never contains a path separator.
    pub fn directory_name(&self) -> String {
        let plain = !self.key.is_empty()
            && self.key.len() <= 64
            && !self.key.starts_with('.')
            && self
                .key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
        if plain {
            self.key.clone()
        } else {
            let hex = blake3::hash(self.key.as_bytes()).to_hex();
            format!("k-{}", &hex.as_str()[..32])
        }
    }
}

fn usable(key: &str) -> bool {
    !key.is_empty() && key.trim() == key
}

/// The canonical form of a project root for the alias: canonicalised when
/// the path exists, as given otherwise.
pub fn canonical_root(root: &Path) -> PathBuf {
    root.canonicalize().unwrap_or_else(|_| root.to_path_buf())
}

// ---- the replication binding, reader side (P14 decisions 5 and 6) ----

/// Whether replica-origin sources (replicated memories, P14 decision 1)
/// still count in learned memory, as this checkout's verified replication
/// binding says (`ax_db::replication_binding`, decision 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplicaLease {
    /// No binding for this checkout and nothing to judge: no binding row is
    /// recorded at all and the project `ax.db` holds no replica-origin
    /// memory. The lease does not apply (decision 5); replica-origin sources
    /// are still never authoritative (decision 1).
    #[default]
    Unbound,
    /// No binding for this checkout, but replica data without one: the
    /// project `ax.db` holds replica-origin memories, or a binding is
    /// recorded for another offline identity or root (a moved or copied
    /// checkout, or a Replica that has not synced since the binding
    /// existed). Fails closed (P14-R10-F01): replica-origin sources do not
    /// count until the next successful sync binds this checkout.
    Detached,
    /// The last successful sync is younger than the lease and the primary
    /// did not refuse this node after it.
    Live,
    /// The last successful sync is older than the lease, or there was none.
    Expired,
    /// The primary refused this node (HTTP 401 or 403) after its last
    /// success. Takes effect at once, whatever the clock says.
    Refused,
}

impl ReplicaLease {
    pub fn as_str(self) -> &'static str {
        match self {
            ReplicaLease::Unbound => "unbound",
            ReplicaLease::Detached => "detached",
            ReplicaLease::Live => "live",
            ReplicaLease::Expired => "expired",
            ReplicaLease::Refused => "refused",
        }
    }

    /// Whether replica-origin sources may still support records. `false`
    /// detaches them with `source_revoked` at the next run.
    pub fn admits_replica_sources(self) -> bool {
        matches!(self, ReplicaLease::Unbound | ReplicaLease::Live)
    }

    /// The lease of `binding` (as [`ax_db::replication_binding::read`]
    /// returned it) at `now_ms` for a lease of `lease_ms`. `None` gives
    /// [`ReplicaLease::Unbound`]; [`read_replica_binding`] turns that into
    /// [`ReplicaLease::Detached`] when there is replica data to judge.
    pub fn of(binding: Option<&Binding>, now_ms: i64, lease_ms: i64) -> Self {
        match binding.map(|binding| binding.lease(now_ms, lease_ms)) {
            None => ReplicaLease::Unbound,
            Some(LeaseState::Live) => ReplicaLease::Live,
            Some(LeaseState::Expired) => ReplicaLease::Expired,
            Some(LeaseState::Refused) => ReplicaLease::Refused,
        }
    }
}

/// This checkout's verified binding and its lease.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplicaBinding {
    /// The binding, only when it was made for this checkout's offline
    /// identity and canonical root.
    pub binding: Option<Binding>,
    pub lease: ReplicaLease,
}

/// Read this checkout's binding with `ax_db::replication_binding::read`
/// (the only reader learned memory uses) and judge its lease at `now_ms`.
///
/// The offline identity is the store key when the key is one; otherwise
/// it is read from `project_metadata` without creating it. The canonical
/// root is the key's alias. Without either, or without a binding that
/// matches both, nothing is verified: the checkout is
/// [`ReplicaLease::Unbound`] only when there is no replica data to judge,
/// and [`ReplicaLease::Detached`] (fail closed, P14-R10-F01) when the
/// project holds replica-origin memories or records a binding for another
/// identity or root. Reads only: never creates the binding table.
pub async fn read_replica_binding(
    pool: &SqlitePool,
    project: &ProjectKey,
    lease_ms: i64,
    now_ms: i64,
) -> Result<ReplicaBinding> {
    let identity = match project.source {
        KeySource::OfflineIdentity => Some(project.key.clone()),
        KeySource::Replication => stored_offline_identity(pool).await?,
    };
    let (Some(identity), Some(root)) = (identity, project.local_alias.as_deref()) else {
        return Ok(ReplicaBinding {
            binding: None,
            lease: lease_without_binding(pool).await?,
        });
    };
    let binding = ax_db::replication_binding::read(pool, &identity, root)
        .await
        .map_err(|error| KnowledgeError::Storage(format!("replication binding: {error}")))?;
    let lease = match binding.as_ref() {
        Some(_) => ReplicaLease::of(binding.as_ref(), now_ms, lease_ms),
        None => lease_without_binding(pool).await?,
    };
    Ok(ReplicaBinding { binding, lease })
}

/// The lease of a checkout without a matching binding: `Detached` when a
/// binding is recorded for another identity or root, or when the project
/// holds replica-origin memories; `Unbound` otherwise. Reads only.
async fn lease_without_binding(pool: &SqlitePool) -> Result<ReplicaLease> {
    // `read_recorded` is unverified; it is used here only to refuse, never
    // to admit.
    let recorded = ax_db::replication_binding::read_recorded(pool)
        .await
        .map_err(|error| KnowledgeError::Storage(format!("replication binding: {error}")))?;
    if recorded.is_some() || holds_replica_origin_memories(pool).await? {
        Ok(ReplicaLease::Detached)
    } else {
        Ok(ReplicaLease::Unbound)
    }
}

/// Whether the project `ax.db` holds a replica-origin memory (P14 decision
/// 1, [`crate::sources::memory::is_replica_origin`]). The test is a
/// superset of that function (the id prefix compared without case, the
/// source prefix found anywhere in the lower-cased source), so a variant
/// spelling never makes a checkout look free of replica data. Tombstoned
/// rows count too (fail closed). Reads only; `false` without the table.
pub async fn holds_replica_origin_memories(pool: &SqlitePool) -> Result<bool> {
    if !crate::sources::adapters::table_exists(pool, "memories").await? {
        return Ok(false);
    }
    let found: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM memories
          WHERE id LIKE 'replica:%' OR instr(lower(source), 'ax-replica:') > 0
          LIMIT 1",
    )
    .fetch_optional(pool)
    .await?;
    Ok(found.is_some())
}

/// The offline identity already stored in `project_metadata`, if any.
/// Never writes.
async fn stored_offline_identity(pool: &SqlitePool) -> Result<Option<String>> {
    let table: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'project_metadata'",
    )
    .fetch_optional(pool)
    .await?;
    if table.is_none() {
        return Ok(None);
    }
    let value: Option<String> =
        sqlx::query_scalar("SELECT value FROM project_metadata WHERE key = 'offline_project_id'")
            .fetch_optional(pool)
            .await?;
    Ok(value.filter(|value| usable(value)))
}

/// Resolve the key of the project whose `ax.db` is behind `pool`.
///
/// `replication_id` is the id the server resolved for this project, if any
/// (never caller input). An unusable id (empty or whitespace-padded) is
/// ignored and the offline identity is used. Creating the offline identity
/// writes one `project_metadata` row the first time, exactly as the offline
/// spool does.
pub async fn resolve_project_key(
    pool: &SqlitePool,
    replication_id: Option<&str>,
    root: &Path,
) -> Result<ProjectKey> {
    let alias = Some(canonical_root(root).to_string_lossy().into_owned());
    if let Some(id) = replication_id.filter(|id| usable(id)) {
        return ProjectKey::new(id, KeySource::Replication, alias);
    }
    let identity = ax_memory::offline::project_identity(pool).await?;
    ProjectKey::new(identity, KeySource::OfflineIdentity, alias)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::SqlitePoolOptions;

    async fn metadata_pool() -> SqlitePool {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .expect("pool");
        sqlx::query(
            "CREATE TABLE project_metadata (key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at INTEGER)",
        )
        .execute(&pool)
        .await
        .expect("table");
        pool
    }

    #[tokio::test]
    async fn prefers_the_replication_id() {
        let pool = metadata_pool().await;
        let dir = tempfile::tempdir().expect("tempdir");
        let key = resolve_project_key(&pool, Some("proj-42"), dir.path())
            .await
            .expect("key");
        assert_eq!(key.key, "proj-42");
        assert_eq!(key.source, KeySource::Replication);
        assert!(key.local_alias.is_some());
    }

    #[tokio::test]
    async fn falls_back_to_the_stable_offline_identity() {
        let pool = metadata_pool().await;
        let dir = tempfile::tempdir().expect("tempdir");
        let first = resolve_project_key(&pool, Some(" padded "), dir.path())
            .await
            .expect("key");
        assert_eq!(first.source, KeySource::OfflineIdentity);
        let second = resolve_project_key(&pool, None, dir.path())
            .await
            .expect("key");
        assert_eq!(first.key, second.key);
    }

    #[test]
    fn directory_names_never_escape() {
        let plain = ProjectKey::new("proj-1.a_b", KeySource::Replication, None).expect("key");
        assert_eq!(plain.directory_name(), "proj-1.a_b");
        for odd in ["../etc", "a/b", "..", ".hidden", "x\\y"] {
            let key = ProjectKey::new(odd, KeySource::Replication, None).expect("key");
            let name = key.directory_name();
            assert!(name.starts_with("k-"), "{odd} -> {name}");
            assert_eq!(name.len(), 34);
        }
        assert!(ProjectKey::new("", KeySource::Replication, None).is_err());
        assert!(ProjectKey::new(" a", KeySource::Replication, None).is_err());
    }

    // ---- the replica lease (P14 decisions 5 and 6) ----

    use crate::config::StoreLimits;
    use crate::model::{KnowledgeRecord, KnowledgeStatus, VerificationStatus};
    use crate::sources::adapters::SourceOptions;
    use crate::sources::memory::MemorySource;
    use crate::sources::Source;
    use crate::store::{KnowledgeStore, RecordFilter};
    use crate::{consolidate, RunOptions};
    use ax_db::replication_binding::{
        write_refused, write_success, BindingRole, BindingTarget, DAY_MS,
    };

    const LEASE_MS: i64 = 30 * DAY_MS;
    const BOUND_AT: i64 = 1_800_000_000_000;

    /// A project `ax.db`, its key (offline identity, canonical root as the
    /// alias), a knowledge store, one native and one replica memory.
    struct Node {
        _dir: tempfile::TempDir,
        db: ax_db::Database,
        key: ProjectKey,
        store: KnowledgeStore,
    }

    async fn node() -> Node {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join(".ax")).expect("ax dir");
        let db = ax_db::Database::open(&dir.path().join(".ax").join("ax.db"))
            .await
            .expect("open ax.db");
        let key = resolve_project_key(db.pool(), None, dir.path())
            .await
            .expect("key");
        assert_eq!(key.source, KeySource::OfflineIdentity);
        let store =
            KnowledgeStore::open_at(&dir.path().join("knowledge"), &key, StoreLimits::default())
                .await
                .expect("store");
        for (id, source, title) in [
            (
                "m-native",
                "manual",
                "Use runtime SQLx queries, not compile-time macros",
            ),
            (
                "replica:0a1b",
                "ax-replica:cluster-1:project_a:node-1",
                "The node snapshot keeps schema three with exactly four files",
            ),
        ] {
            sqlx::query(
                "INSERT INTO memories
                   (id, kind, title, body, tags, source, created_at, updated_at,
                    status, enabled, trust_level, instruction_like, author)
                 VALUES (?1, 'decision', ?2, '', '[]', ?3, 10, 10, 'active', 1, 'trusted', 0, '')",
            )
            .bind(id)
            .bind(title)
            .bind(source)
            .execute(db.pool())
            .await
            .expect("memory");
        }
        Node {
            _dir: dir,
            db,
            key,
            store,
        }
    }

    impl Node {
        fn target(&self) -> BindingTarget {
            BindingTarget {
                cluster_id: "cluster-1".into(),
                project_id: "project_a".into(),
                node_id: "node-2".into(),
                role: BindingRole::Replica,
                offline_identity: self.key.key.clone(),
                canonical_root: self.key.local_alias.clone().expect("alias"),
            }
        }

        async fn lease_at(&self, now_ms: i64) -> ReplicaBinding {
            read_replica_binding(self.db.pool(), &self.key, LEASE_MS, now_ms)
                .await
                .expect("binding")
        }

        /// One consolidation with the lease judged at `now_ms`.
        async fn run_at(&self, now_ms: i64) -> ReplicaLease {
            self.run_as(&self.key, now_ms).await
        }

        /// One consolidation with the lease judged for `key` (the same
        /// `ax.db` seen from another checkout root) at `now_ms`.
        async fn run_as(&self, key: &ProjectKey, now_ms: i64) -> ReplicaLease {
            let lease = read_replica_binding(self.db.pool(), key, LEASE_MS, now_ms)
                .await
                .expect("binding")
                .lease;
            let sources: Vec<Box<dyn Source>> = vec![Box::new(MemorySource::new(
                self.db.pool().clone(),
                SourceOptions::default().with_replica_lease(lease),
            ))];
            consolidate(&self.store, &sources, RunOptions::default())
                .await
                .expect("consolidate");
            lease
        }

        async fn record_of(&self, source_id: &str) -> KnowledgeRecord {
            self.find_record_of(source_id)
                .await
                .unwrap_or_else(|| panic!("no record from {source_id}"))
        }

        async fn find_record_of(&self, source_id: &str) -> Option<KnowledgeRecord> {
            let qualified = format!("memory:{source_id}");
            self.store
                .records_unchecked(&RecordFilter {
                    limit: 1000,
                    ..RecordFilter::default()
                })
                .await
                .expect("records")
                .into_iter()
                .find(|record| record.source_ids.contains(&qualified))
        }

        async fn record_id_of(&self, source_id: &str) -> String {
            self.record_of(source_id).await.knowledge_id
        }

        async fn record(&self, knowledge_id: &str) -> KnowledgeRecord {
            self.store
                .record_unchecked(knowledge_id)
                .await
                .expect("read")
                .expect("record")
        }
    }

    fn assert_live_unverified(record: &KnowledgeRecord) {
        assert_eq!(record.status, KnowledgeStatus::Active);
        assert!(record.statement.is_some());
        assert_eq!(record.verification_status, VerificationStatus::Unverified);
        assert!(!record.training_eligible);
    }

    fn assert_revoked(record: &KnowledgeRecord) {
        assert_eq!(record.status, KnowledgeStatus::Invalidated);
        assert_eq!(record.status_reason.as_deref(), Some("source_revoked"));
        assert!(record.statement.is_none());
        assert!(!record.training_eligible);
    }

    async fn assert_native_untouched(node: &Node) {
        let native = node.record_of("m-native").await;
        assert_eq!(native.status, KnowledgeStatus::Active);
        assert_eq!(native.verification_status, VerificationStatus::Verified);
        assert!(native.training_eligible);
    }

    #[test]
    fn lease_states_follow_the_binding() {
        assert_eq!(
            ReplicaLease::of(None, BOUND_AT, LEASE_MS),
            ReplicaLease::Unbound
        );
        assert_eq!(ReplicaLease::default(), ReplicaLease::Unbound);
        assert!(ReplicaLease::Unbound.admits_replica_sources());
        assert!(ReplicaLease::Live.admits_replica_sources());
        assert!(!ReplicaLease::Detached.admits_replica_sources());
        assert!(!ReplicaLease::Expired.admits_replica_sources());
        assert!(!ReplicaLease::Refused.admits_replica_sources());
        let names: Vec<&str> = [
            ReplicaLease::Unbound,
            ReplicaLease::Detached,
            ReplicaLease::Live,
            ReplicaLease::Expired,
            ReplicaLease::Refused,
        ]
        .iter()
        .map(|lease| lease.as_str())
        .collect();
        assert_eq!(names, ["unbound", "detached", "live", "expired", "refused"]);
        assert_eq!(
            serde_json::to_value(ReplicaLease::Detached).expect("json"),
            serde_json::json!("detached")
        );
    }

    /// Decision 5: within the lease a replica memory supports an unverified
    /// record; once the last successful sync is older than the lease, the
    /// next run invalidates it with `source_revoked`. Native knowledge and
    /// the replicated memory row itself are untouched.
    #[tokio::test]
    async fn lease_expired_detaches_replica_sources_with_source_revoked() {
        let node = node().await;
        write_success(node.db.pool(), &node.target(), BOUND_AT)
            .await
            .expect("bind");

        let live = node.lease_at(BOUND_AT + LEASE_MS - 1).await;
        assert_eq!(live.lease, ReplicaLease::Live);
        assert_eq!(
            live.binding.as_ref().map(|b| b.project_id.as_str()),
            Some("project_a")
        );
        assert_eq!(node.run_at(BOUND_AT + DAY_MS).await, ReplicaLease::Live);
        let replica_record = node.record_id_of("replica:0a1b").await;
        assert_live_unverified(&node.record(&replica_record).await);
        assert_native_untouched(&node).await;

        assert_eq!(
            node.run_at(BOUND_AT + LEASE_MS).await,
            ReplicaLease::Expired
        );
        assert_revoked(&node.record(&replica_record).await);
        assert_native_untouched(&node).await;

        // Ordinary replication is not touched: the memory row is still there.
        let rows: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM memories WHERE id = 'replica:0a1b'")
                .fetch_one(node.db.pool())
                .await
                .expect("count");
        assert_eq!(rows, 1);
    }

    /// Decision 5: a refusal (HTTP 401 or 403) after a success ends the
    /// lease at once, however young the success is.
    #[tokio::test]
    async fn refused_binding_detaches_at_once() {
        let node = node().await;
        write_success(node.db.pool(), &node.target(), BOUND_AT)
            .await
            .expect("bind");
        assert_eq!(node.run_at(BOUND_AT + 1).await, ReplicaLease::Live);
        let replica_record = node.record_id_of("replica:0a1b").await;
        assert_live_unverified(&node.record(&replica_record).await);

        write_refused(node.db.pool(), &node.target(), BOUND_AT + 2)
            .await
            .expect("refused");
        assert_eq!(node.run_at(BOUND_AT + 3).await, ReplicaLease::Refused);
        assert_revoked(&node.record(&replica_record).await);
        assert_native_untouched(&node).await;
    }

    /// Decision 6 and P14-R10-F01: only a binding made for this offline
    /// identity and this canonical root counts, and without one the lease
    /// fails closed whenever there is replica data to judge: replica-origin
    /// memories in the `ax.db` (no binding row at all, as on a Replica that
    /// has not synced since bindings exist), or a binding recorded for
    /// another root or identity (a moved or copied checkout). Reading never
    /// creates the table.
    #[tokio::test]
    async fn unbound_checkout_with_replica_data_is_detached() {
        let node = node().await;
        let unbound = node.lease_at(BOUND_AT).await;
        assert_eq!(unbound.lease, ReplicaLease::Detached);
        assert!(unbound.binding.is_none());
        let table: Option<i64> = sqlx::query_scalar(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'ax_replica_binding'",
        )
        .fetch_optional(node.db.pool())
        .await
        .expect("schema");
        assert!(table.is_none(), "a read never creates the binding table");

        // The replica memory supports nothing; native knowledge is as before.
        assert_eq!(node.run_at(BOUND_AT).await, ReplicaLease::Detached);
        if let Some(record) = node.find_record_of("replica:0a1b").await {
            assert_ne!(record.status, KnowledgeStatus::Active, "{record:?}");
            assert!(record.statement.is_none(), "{record:?}");
        }
        assert_native_untouched(&node).await;

        // A refused binding of the same identity at another root: the
        // checkout was moved or copied, so it is not bound here, and the
        // recorded row alone keeps the lease closed.
        let moved = BindingTarget {
            canonical_root: "/somewhere/else".into(),
            ..node.target()
        };
        write_refused(node.db.pool(), &moved, BOUND_AT)
            .await
            .expect("refused elsewhere");
        let read = node.lease_at(BOUND_AT + 1).await;
        assert_eq!(read.lease, ReplicaLease::Detached);
        assert!(read.binding.is_none());

        // Another identity's binding does not count for this one.
        let other = ProjectKey::new(
            "another-identity",
            KeySource::OfflineIdentity,
            node.key.local_alias.clone(),
        )
        .expect("key");
        let foreign = read_replica_binding(node.db.pool(), &other, LEASE_MS, BOUND_AT)
            .await
            .expect("read");
        assert_eq!(foreign.lease, ReplicaLease::Detached);
        assert!(foreign.binding.is_none());

        // Without the canonical root there is nothing to verify against.
        let no_alias =
            ProjectKey::new(node.key.key.clone(), KeySource::OfflineIdentity, None).expect("key");
        let read = read_replica_binding(node.db.pool(), &no_alias, LEASE_MS, BOUND_AT)
            .await
            .expect("read");
        assert_eq!(read.lease, ReplicaLease::Detached);

        // A replication-keyed store reads the stored offline identity, so
        // the binding of this checkout still applies to it.
        write_refused(node.db.pool(), &node.target(), BOUND_AT + 2)
            .await
            .expect("refused here");
        let by_replication_id = ProjectKey::new(
            "project_a",
            KeySource::Replication,
            node.key.local_alias.clone(),
        )
        .expect("key");
        let read = read_replica_binding(node.db.pool(), &by_replication_id, LEASE_MS, BOUND_AT + 3)
            .await
            .expect("read");
        assert_eq!(read.lease, ReplicaLease::Refused);
    }

    /// P14-R10-F01: a refused checkout that is then moved (or copied) keeps
    /// what the replica memories supported invalidated. The moved root has
    /// no matching binding, so the lease is `detached`, not `unbound`, and
    /// the next run does not admit the replica memories again.
    #[tokio::test]
    async fn a_refused_checkout_moved_elsewhere_stays_revoked() {
        let node = node().await;
        write_success(node.db.pool(), &node.target(), BOUND_AT)
            .await
            .expect("bind");
        assert_eq!(node.run_at(BOUND_AT + 1).await, ReplicaLease::Live);
        let replica_record = node.record_id_of("replica:0a1b").await;
        assert_live_unverified(&node.record(&replica_record).await);

        write_refused(node.db.pool(), &node.target(), BOUND_AT + 2)
            .await
            .expect("refused");
        assert_eq!(node.run_at(BOUND_AT + 3).await, ReplicaLease::Refused);
        assert_revoked(&node.record(&replica_record).await);

        // The same `ax.db` under another canonical root.
        for root in ["/moved/checkout", "/copied/checkout"] {
            let moved = ProjectKey::new(
                node.key.key.clone(),
                KeySource::OfflineIdentity,
                Some(root.to_string()),
            )
            .expect("key");
            let read = read_replica_binding(node.db.pool(), &moved, LEASE_MS, BOUND_AT + 4)
                .await
                .expect("read");
            assert_eq!(read.lease, ReplicaLease::Detached, "{root}");
            assert!(!read.lease.admits_replica_sources());
            assert_eq!(
                node.run_as(&moved, BOUND_AT + 5).await,
                ReplicaLease::Detached
            );
            assert_revoked(&node.record(&replica_record).await);
            assert_native_untouched(&node).await;
        }
    }

    /// The ordinary case is unchanged: a project with no replica data and
    /// no binding row is `unbound`, and its native knowledge verifies.
    #[tokio::test]
    async fn a_project_without_replica_data_stays_unbound() {
        let node = node().await;
        sqlx::query("DELETE FROM memories WHERE id = 'replica:0a1b'")
            .execute(node.db.pool())
            .await
            .expect("delete replica row");
        assert!(!holds_replica_origin_memories(node.db.pool())
            .await
            .expect("scan"));
        let read = node.lease_at(BOUND_AT).await;
        assert_eq!(read.lease, ReplicaLease::Unbound);
        assert!(read.lease.admits_replica_sources());
        assert_eq!(node.run_at(BOUND_AT).await, ReplicaLease::Unbound);
        assert_native_untouched(&node).await;

        // A source spelled with a variant case still counts as replica data.
        sqlx::query(
            "INSERT INTO memories
               (id, kind, title, body, tags, source, created_at, updated_at,
                status, enabled, trust_level, instruction_like, author)
             VALUES ('m-variant', 'decision', 'Peers publish nightly', '', '[]',
                     '  AX-Replica:c:p:n', 11, 11, 'active', 1, 'trusted', 0, '')",
        )
        .execute(node.db.pool())
        .await
        .expect("variant row");
        assert!(holds_replica_origin_memories(node.db.pool())
            .await
            .expect("scan"));
        assert_eq!(node.lease_at(BOUND_AT).await.lease, ReplicaLease::Detached);
    }
}

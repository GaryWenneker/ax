//! Durable memories as a source (P06.A, decision 3).
//!
//! Reads the project `ax.db` only:
//! - `memories`: `id`, `kind`, `title`, `body`, `tags` (JSON array),
//!   `source`, `status`, `enabled`, `trust_level`, `instruction_like`,
//!   `author`, `created_at`, `updated_at`;
//! - `memory_links`: `to_id` of rows `from_id = <memory>` with
//!   `kind = 'supersedes'` (a `revoked_supersedes` link is not a
//!   supersession);
//! - `memory_anchors`: any row of the memory with `stale` or `orphan` set;
//! - `memory_tombstones`: a purged id is never served, even if a row with
//!   that id is still present.
//!
//! **Eligible kinds:** decision, architecture (as `architecture_decision`),
//! convention, lesson, bug_fix, policy. Recall-only kinds (turn, doc,
//! graph_diff, activity, file_change) and every other kind (note, git, ...)
//! are not sources.
//!
//! **Authority:**
//! - `rejected`, `noise` or `foreign` status: [`Authority::Rejected`];
//! - `active`, trusted (the stored `trust_level` is `trusted` *and*
//!   [`ax_memory::provenance::trust_level_for`] of its source and kind says
//!   `trusted`) and not instruction-like: [`Authority::Authoritative`];
//! - anything else (a `candidate`, an untrusted origin, instruction-like
//!   text, an unknown status): [`Authority::Unverified`].
//!
//! **Replica-origin memories (P14 decisions 1 and 5, finding F01).** A
//! memory whose id starts with `replica:` or whose source starts with
//! `ax-replica:` came from another node. Replication carries no `status`,
//! `trust_level`, `instruction_like` or `author`, so the stored defaults
//! say nothing about it:
//! - it is at most [`Authority::Unverified`]: never verified and never
//!   training-eligible. A local `rejected`, `noise` or `foreign` status
//!   still makes it [`Authority::Rejected`];
//! - while the checkout's replica lease ([`SourceOptions::replica_lease`])
//!   has ended (expired, the primary refused this node, or replica data
//!   without a binding for this checkout, P14-R10-F01), it is
//!   [`Authority::Revoked`], and the records it supported are invalidated
//!   with `source_revoked`. Its revision includes whether the lease admits
//!   it, so the next run sees the change without an `updated_at` move;
//! - a replica copy whose `ax_replica_memory_ledger` `remote_id` is the id
//!   of a memory this node holds natively, or purged, is not served at all
//!   (F10: one offline event imported on two nodes stays one source).
//!
//! A memory is instruction-like when its stored `instruction_like` flag is
//! set or [`crate::engine::classify::instruction_like`] (the ax-memory
//! detector, widened for derived knowledge) flags its text now (fail
//! closed).
//!
//! **Revision:** [`revision_hash`] over the id, kind, title, body, source,
//! status, enabled, trust level, instruction-like flag, author, tags, the
//! sorted `supersedes` list and the stale-anchor flag, so disabling,
//! rejecting, retagging, superseding or anchoring a memory is a new
//! revision even when `updated_at` did not move.
//!
//! **Paging:** `(updated_at, id)` strictly after the cursor, compared as a
//! tuple, so rows sharing a millisecond are never skipped.

use ax_memory::provenance::trust_level_for;
use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqlitePool};

use crate::canonical::revision_hash;
use crate::engine::classify::instruction_like as is_instruction_like;
use crate::error::Result;
use crate::model::{KnowledgeType, SourceKind};
use crate::project::ReplicaLease;
use crate::sources::adapters::{
    flag, page_of, sql_limit, table_exists, titled_statement, SourceOptions,
};
use crate::sources::{Authority, BoxFuture, Cursor, Page, Source, SourceRecord, SourceScope};

/// Memory kinds that are sources, as stored in `memories.kind`.
pub const MEMORY_SOURCE_KINDS: &[&str] = &[
    "decision",
    "architecture",
    "convention",
    "lesson",
    "bug_fix",
    "policy",
];

/// The rows of every eligible kind, purged ids excluded, with the computed
/// supersedes list and stale-anchor flag. Kept as one subquery so the paged
/// and the full reads see exactly the same rows. `$replica_filter` is an
/// extra `AND ...` condition (F10), empty when the replica ledger does not
/// exist.
macro_rules! memory_rows {
    ($replica_filter:literal) => {
        concat!(
            "SELECT * FROM (
           SELECT m.id AS id, m.kind AS kind, m.title AS title, m.body AS body,
                  m.tags AS tags, m.source AS source, m.status AS status,
                  m.enabled AS enabled, m.trust_level AS trust_level,
                  m.instruction_like AS instruction_like, m.author AS author,
                  m.created_at AS created_at, m.updated_at AS updated_at,
                  (SELECT json_group_array(l.to_id) FROM memory_links l
                    WHERE l.from_id = m.id AND l.kind = 'supersedes') AS supersedes_json,
                  EXISTS (SELECT 1 FROM memory_anchors a
                           WHERE a.memory_id = m.id AND (a.stale != 0 OR a.orphan != 0))
                    AS anchors_stale
             FROM memories m
            WHERE m.kind IN ('decision', 'architecture', 'convention', 'lesson', 'bug_fix', 'policy')
              AND NOT EXISTS (SELECT 1 FROM memory_tombstones t WHERE t.memory_id = m.id)",
            $replica_filter,
            "
         )"
        )
    };
}

/// The three reads, with and without the replica ledger.
struct Queries {
    page_from_start: &'static str,
    page_after: &'static str,
    every_row: &'static str,
}

macro_rules! queries {
    ($replica_filter:literal) => {
        Queries {
            page_from_start: concat!(
                memory_rows!($replica_filter),
                " ORDER BY updated_at, id LIMIT ?1"
            ),
            page_after: concat!(
                memory_rows!($replica_filter),
                " WHERE updated_at > ?1 OR (updated_at = ?1 AND id > ?2) ORDER BY updated_at, id LIMIT ?3"
            ),
            every_row: concat!(memory_rows!($replica_filter), " ORDER BY id"),
        }
    };
}

static WITHOUT_LEDGER: Queries = queries!("");

/// F10: a replica copy whose ledger `remote_id` names a memory this node
/// holds natively (an offline event imported here and on the primary), or
/// one this node purged, is not a source. The subquery is not correlated,
/// so it is evaluated once per statement; `local_id` is never NULL.
static WITH_LEDGER: Queries = queries!(
    "
              AND m.id NOT IN (
                    SELECT r.local_id FROM ax_replica_memory_ledger r
                     WHERE EXISTS (SELECT 1 FROM memories n WHERE n.id = r.remote_id)
                        OR EXISTS (SELECT 1 FROM memory_tombstones p
                                    WHERE p.memory_id = r.remote_id))"
);

/// The table replica apply (`ax server sync`) records its copies in.
pub const REPLICA_LEDGER_TABLE: &str = "ax_replica_memory_ledger";

/// The id prefix of a replica copy (`server_apply::replica_memory_id`).
pub const REPLICA_ID_PREFIX: &str = "replica:";

/// The source prefix replica apply writes (`ax-replica:<cluster>:...`).
pub const REPLICA_SOURCE_PREFIX: &str = "ax-replica:";

/// Whether a memory came from another node through replication (P14
/// decision 1): its id is a replica id, or its source names a replica
/// origin (compared without case, after trimming, so a variant spelling
/// still counts as replica-origin).
pub fn is_replica_origin(id: &str, source: &str) -> bool {
    id.starts_with(REPLICA_ID_PREFIX)
        || source
            .trim()
            .to_ascii_lowercase()
            .starts_with(REPLICA_SOURCE_PREFIX)
}

/// Read-only adapter over the project's durable memories.
#[derive(Debug, Clone)]
pub struct MemorySource {
    pool: SqlitePool,
    options: SourceOptions,
}

impl MemorySource {
    /// An adapter over the project `ax.db` pool.
    pub fn new(pool: SqlitePool, options: SourceOptions) -> Self {
        Self { pool, options }
    }

    /// The reads for the current schema: with the F10 filter once replica
    /// apply has created its ledger.
    async fn queries(&self) -> Result<&'static Queries> {
        if table_exists(&self.pool, REPLICA_LEDGER_TABLE).await? {
            Ok(&WITH_LEDGER)
        } else {
            Ok(&WITHOUT_LEDGER)
        }
    }

    async fn read_page(&self, cursor: Option<&Cursor>, limit: usize) -> Result<Page> {
        let queries = self.queries().await?;
        let rows = self.options.page_rows(limit);
        let fetch = sql_limit(rows.saturating_add(1));
        let found = match cursor {
            None => {
                sqlx::query(queries.page_from_start)
                    .bind(fetch)
                    .fetch_all(&self.pool)
                    .await?
            }
            Some(cursor) => {
                sqlx::query(queries.page_after)
                    .bind(cursor.updated_at_ms)
                    .bind(&cursor.id)
                    .bind(fetch)
                    .fetch_all(&self.pool)
                    .await?
            }
        };
        let lease = self.options.replica_lease;
        let records = found
            .iter()
            .map(|row| memory_record(row, lease))
            .collect::<Result<Vec<_>>>()?;
        Ok(page_of(records, rows))
    }

    async fn read_revisions(&self) -> Result<Vec<(String, String)>> {
        let queries = self.queries().await?;
        let found = sqlx::query(queries.every_row).fetch_all(&self.pool).await?;
        let lease = self.options.replica_lease;
        found
            .iter()
            .map(|row| memory_record(row, lease).map(|record| (record.id, record.revision)))
            .collect()
    }
}

impl Source for MemorySource {
    fn kind(&self) -> SourceKind {
        SourceKind::Memory
    }

    fn page<'a>(&'a self, cursor: Option<&'a Cursor>, limit: usize) -> BoxFuture<'a, Result<Page>> {
        Box::pin(self.read_page(cursor, limit))
    }

    fn revisions(&self) -> BoxFuture<'_, Result<Vec<(String, String)>>> {
        Box::pin(self.read_revisions())
    }
}

/// The knowledge type of a memory kind, `None` for a kind that is not a
/// source.
pub fn knowledge_type_for(kind: &str) -> Option<KnowledgeType> {
    match kind {
        "decision" => Some(KnowledgeType::Decision),
        "architecture" => Some(KnowledgeType::ArchitectureDecision),
        "convention" => Some(KnowledgeType::Convention),
        "lesson" => Some(KnowledgeType::Lesson),
        "bug_fix" => Some(KnowledgeType::BugFix),
        "policy" => Some(KnowledgeType::Policy),
        _ => None,
    }
}

/// The authority of a memory (decision 3; see the module documentation).
pub fn memory_authority(
    status: &str,
    trust_level: &str,
    source: &str,
    kind: &str,
    instruction_like: bool,
) -> Authority {
    let trusted = trust_level.trim().eq_ignore_ascii_case("trusted")
        && trust_level_for(source, kind) == "trusted";
    match status.trim() {
        "rejected" | "noise" | "foreign" => Authority::Rejected,
        "active" if trusted && !instruction_like => Authority::Authoritative,
        _ => Authority::Unverified,
    }
}

/// The authority of a replica-origin memory (P14 decision 1): what
/// [`memory_authority`] says, capped at [`Authority::Unverified`], and
/// [`Authority::Revoked`] while `lease` does not admit replica-origin
/// sources (decision 5). A cap only ever lowers: rejected stays rejected.
pub fn replica_authority(native: Authority, lease: ReplicaLease) -> Authority {
    if !lease.admits_replica_sources() {
        return Authority::Revoked;
    }
    match native {
        Authority::Authoritative => Authority::Unverified,
        other => other,
    }
}

fn memory_record(row: &SqliteRow, lease: ReplicaLease) -> Result<SourceRecord> {
    let id: String = row.try_get("id")?;
    let kind: String = row.try_get("kind")?;
    let title: String = row.try_get("title")?;
    let body: String = row.try_get("body")?;
    let tags_json: String = row.try_get("tags")?;
    let source: String = row.try_get("source")?;
    let status: String = row.try_get("status")?;
    let enabled = row.try_get::<i64, _>("enabled")? != 0;
    let trust_level: String = row.try_get("trust_level")?;
    let stored_instruction_like = row.try_get::<i64, _>("instruction_like")? != 0;
    let author: String = row.try_get("author")?;
    let created_at_ms: i64 = row.try_get("created_at")?;
    let updated_at_ms: i64 = row.try_get("updated_at")?;
    let supersedes_json: Option<String> = row.try_get("supersedes_json")?;
    let anchors_stale = row.try_get::<i64, _>("anchors_stale")? != 0;

    // Unreadable tags fail closed: the memory is treated as private.
    let parsed_tags = serde_json::from_str::<Vec<String>>(&tags_json);
    let tags_unreadable = parsed_tags.is_err();
    let tags = parsed_tags.unwrap_or_default();

    let mut supersedes: Vec<String> = supersedes_json
        .as_deref()
        .map(serde_json::from_str::<Vec<String>>)
        .transpose()?
        .unwrap_or_default();
    supersedes.sort();
    supersedes.dedup();

    let statement = titled_statement(&title, &body);
    let instruction_like =
        stored_instruction_like || is_instruction_like(&title) || is_instruction_like(&body);
    let native_authority =
        memory_authority(&status, &trust_level, &source, &kind, instruction_like);
    let replica_origin = is_replica_origin(&id, &source);
    let authority = if replica_origin {
        replica_authority(native_authority, lease)
    } else {
        native_authority
    };
    // The query selects eligible kinds only; anything else is refused
    // rather than guessed.
    let knowledge_type = knowledge_type_for(&kind).ok_or_else(|| {
        crate::error::KnowledgeError::Storage(format!("memory {id} has a non-source kind {kind}"))
    })?;

    let owner = Some(author.trim().to_string()).filter(|author| !author.is_empty());
    let mut scope = SourceScope::from_tags(&tags, owner.clone());
    if tags_unreadable {
        scope.private = true;
        scope.training_permitted = false;
    }

    let tags_text = serde_json::to_string(&tags)?;
    let supersedes_text = supersedes.join("\n");
    let mut fields: Vec<(&str, &str)> = vec![
        ("id", id.as_str()),
        ("kind", kind.as_str()),
        ("title", title.as_str()),
        ("body", body.as_str()),
        ("source", source.as_str()),
        ("status", status.as_str()),
        ("enabled", flag(enabled)),
        ("trust_level", trust_level.as_str()),
        ("instruction_like", flag(instruction_like)),
        ("author", author.as_str()),
        ("tags", tags_text.as_str()),
        ("tags_unreadable", flag(tags_unreadable)),
        ("supersedes", supersedes_text.as_str()),
        ("anchors_stale", flag(anchors_stale)),
    ];
    // Replica-origin rows only, so native revisions are unchanged: the
    // origin (decision 1) and whether the lease admits it (decision 5), so
    // a lease that ends or returns is a new revision.
    if replica_origin {
        fields.push(("replica_origin", flag(true)));
        fields.push((
            "replica_lease",
            if lease.admits_replica_sources() {
                "admitted"
            } else {
                "revoked"
            },
        ));
    }
    let revision = revision_hash(&fields);

    Ok(SourceRecord {
        kind: SourceKind::Memory,
        id,
        revision,
        statement,
        knowledge_type,
        authority,
        tags,
        author: owner,
        created_at_ms,
        updated_at_ms,
        enabled,
        supersedes,
        anchors_stale,
        instruction_like,
        scope,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authority_follows_status_trust_and_instruction_text() {
        let active = |trust: &str, source: &str, instruction_like: bool| {
            memory_authority("active", trust, source, "decision", instruction_like)
        };
        assert_eq!(active("trusted", "manual", false), Authority::Authoritative);
        assert_eq!(active("untrusted", "manual", false), Authority::Unverified);
        assert_eq!(active("trusted", "import", false), Authority::Unverified);
        assert_eq!(active("trusted", "manual", true), Authority::Unverified);
        for status in ["rejected", "noise", "foreign"] {
            assert_eq!(
                memory_authority(status, "trusted", "manual", "decision", false),
                Authority::Rejected
            );
        }
        assert_eq!(
            memory_authority("candidate", "trusted", "manual", "decision", false),
            Authority::Unverified
        );
        assert_eq!(
            memory_authority("mystery", "trusted", "manual", "decision", false),
            Authority::Unverified
        );
    }

    #[test]
    fn only_durable_kinds_are_sources() {
        for kind in MEMORY_SOURCE_KINDS {
            assert!(knowledge_type_for(kind).is_some(), "{kind}");
        }
        assert_eq!(
            knowledge_type_for("architecture"),
            Some(KnowledgeType::ArchitectureDecision)
        );
        for kind in ax_memory::types::RECALL_ONLY_KINDS {
            assert!(knowledge_type_for(kind).is_none(), "{kind}");
        }
        assert!(knowledge_type_for("note").is_none());
    }

    // ---- P14 decisions 1 and 5, findings F01 and F10 ----

    const REPLICA_SOURCE: &str = "ax-replica:cluster-1:project_a:node-1";

    async fn memory_db() -> (tempfile::TempDir, ax_db::Database) {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir_all(dir.path().join(".ax")).expect("ax dir");
        let db = ax_db::Database::open(&dir.path().join(".ax").join("ax.db"))
            .await
            .expect("open ax.db");
        (dir, db)
    }

    /// A memory row as replica apply leaves it: the stored columns it does
    /// not write keep their defaults unless the test sets them.
    async fn insert(
        pool: &SqlitePool,
        id: &str,
        source: &str,
        status: &str,
        instruction_like: i64,
        updated_at: i64,
    ) {
        sqlx::query(
            "INSERT INTO memories
               (id, kind, title, body, tags, source, created_at, updated_at,
                status, enabled, trust_level, instruction_like, author)
             VALUES (?1, 'decision', ?2, ?3, '[]', ?4, ?5, ?5, ?6, 1, 'trusted', ?7, '')",
        )
        .bind(id)
        .bind(format!("Title {id}"))
        .bind(format!("Body of {id}"))
        .bind(source)
        .bind(updated_at)
        .bind(status)
        .bind(instruction_like)
        .execute(pool)
        .await
        .expect("insert memory");
    }

    async fn served(pool: &SqlitePool, lease: ReplicaLease) -> Vec<SourceRecord> {
        let source = MemorySource::new(
            pool.clone(),
            SourceOptions::default().with_replica_lease(lease),
        );
        let page = source.page(None, 100).await.expect("page");
        assert!(page.next.is_none());
        let mut listed = source.revisions().await.expect("revisions");
        let mut paged: Vec<(String, String)> = page
            .records
            .iter()
            .map(|r| (r.id.clone(), r.revision.clone()))
            .collect();
        paged.sort();
        listed.sort();
        assert_eq!(paged, listed, "pages and revisions see the same rows");
        page.records
    }

    fn find<'a>(records: &'a [SourceRecord], id: &str) -> &'a SourceRecord {
        records
            .iter()
            .find(|record| record.id == id)
            .unwrap_or_else(|| panic!("no record {id}"))
    }

    /// F01: replication leaves `status 'active'` and `trust_level 'trusted'`
    /// on every copy, and `ax-replica:` is a trusted source for ax-memory.
    /// Learned memory still never treats a replica-origin memory as
    /// authoritative, by id or by source.
    #[tokio::test]
    async fn replica_memory_is_never_authoritative() {
        assert!(is_replica_origin("replica:0f3a", "manual"));
        assert!(is_replica_origin("m1", REPLICA_SOURCE));
        assert!(is_replica_origin("m1", "  AX-Replica:c:p:n"));
        assert!(is_replica_origin(
            "m1",
            &format!("{REPLICA_SOURCE}; ax-cluster:node-3")
        ));
        assert!(!is_replica_origin("m1", "manual"));
        assert!(!is_replica_origin("m1", "ax-cluster:node-3"));
        for lease in [ReplicaLease::Unbound, ReplicaLease::Live] {
            assert_eq!(
                replica_authority(Authority::Authoritative, lease),
                Authority::Unverified
            );
        }

        let (_dir, db) = memory_db().await;
        let pool = db.pool();
        insert(pool, "replica:aa", REPLICA_SOURCE, "active", 0, 1).await;
        insert(pool, "copied", REPLICA_SOURCE, "active", 0, 2).await;
        insert(pool, "replica:bb", "manual", "active", 0, 3).await;
        for lease in [ReplicaLease::Unbound, ReplicaLease::Live] {
            let records = served(pool, lease).await;
            assert_eq!(records.len(), 3);
            for record in &records {
                assert_eq!(record.authority, Authority::Unverified, "{}", record.id);
                assert!(!record.is_authoritative(), "{}", record.id);
            }
        }
    }

    /// The cap only lowers: a replica memory a person rejected here stays
    /// rejected, an instruction-like one stays unverified, and once the
    /// lease has ended every replica memory is revoked.
    #[tokio::test]
    async fn replica_memory_keeps_rejected_as_rejected_when_flagged() {
        for lease in [ReplicaLease::Unbound, ReplicaLease::Live] {
            assert_eq!(
                replica_authority(Authority::Rejected, lease),
                Authority::Rejected
            );
            assert_eq!(
                replica_authority(Authority::Unverified, lease),
                Authority::Unverified
            );
        }
        for lease in [ReplicaLease::Expired, ReplicaLease::Refused] {
            for native in [
                Authority::Authoritative,
                Authority::Unverified,
                Authority::Rejected,
            ] {
                assert_eq!(replica_authority(native, lease), Authority::Revoked);
            }
        }

        let (_dir, db) = memory_db().await;
        let pool = db.pool();
        insert(pool, "replica:rejected", REPLICA_SOURCE, "rejected", 0, 1).await;
        insert(pool, "replica:flagged", REPLICA_SOURCE, "active", 1, 2).await;
        insert(pool, "replica:plain", REPLICA_SOURCE, "active", 0, 3).await;

        let live = served(pool, ReplicaLease::Live).await;
        assert_eq!(
            find(&live, "replica:rejected").authority,
            Authority::Rejected
        );
        let flagged = find(&live, "replica:flagged");
        assert_eq!(flagged.authority, Authority::Unverified);
        assert!(flagged.instruction_like);
        assert_eq!(
            find(&live, "replica:plain").authority,
            Authority::Unverified
        );

        // The lease is part of a replica row's revision, so ending it is a
        // change the engine sees without an `updated_at` move.
        let refused = served(pool, ReplicaLease::Refused).await;
        for record in &refused {
            assert_eq!(record.authority, Authority::Revoked, "{}", record.id);
            assert_ne!(record.revision, find(&live, &record.id).revision);
        }
        let expired = served(pool, ReplicaLease::Expired).await;
        for record in &expired {
            assert_eq!(record.revision, find(&refused, &record.id).revision);
        }
    }

    /// Native memories keep the authority and the exact revision they had
    /// before P14, whatever the lease says.
    #[tokio::test]
    async fn native_memory_authority_is_unchanged() {
        let (_dir, db) = memory_db().await;
        let pool = db.pool();
        insert(pool, "m1", "manual", "active", 0, 1).await;
        insert(pool, "m2", "ax-cluster:node-3", "active", 0, 2).await;
        insert(pool, "m3", "import", "active", 0, 3).await;
        insert(pool, "m4", "manual", "rejected", 0, 4).await;

        let before_p14 = |id: &str, source: &str, status: &str| {
            revision_hash(&[
                ("id", id),
                ("kind", "decision"),
                ("title", &format!("Title {id}")),
                ("body", &format!("Body of {id}")),
                ("source", source),
                ("status", status),
                ("enabled", "true"),
                ("trust_level", "trusted"),
                ("instruction_like", "false"),
                ("author", ""),
                ("tags", "[]"),
                ("tags_unreadable", "false"),
                ("supersedes", ""),
                ("anchors_stale", "false"),
            ])
        };
        for lease in [
            ReplicaLease::Unbound,
            ReplicaLease::Live,
            ReplicaLease::Expired,
            ReplicaLease::Refused,
        ] {
            let records = served(pool, lease).await;
            assert_eq!(find(&records, "m1").authority, Authority::Authoritative);
            assert_eq!(find(&records, "m2").authority, Authority::Authoritative);
            assert_eq!(find(&records, "m3").authority, Authority::Unverified);
            assert_eq!(find(&records, "m4").authority, Authority::Rejected);
            assert_eq!(
                find(&records, "m1").revision,
                before_p14("m1", "manual", "active")
            );
            assert_eq!(
                find(&records, "m4").revision,
                before_p14("m4", "manual", "rejected")
            );
        }
    }

    /// F10: one offline event imported natively here (memory id = event id)
    /// and replicated back from the primary is one source, not two. A copy
    /// of a memory this node purged is not served either; other replica
    /// copies still are.
    #[tokio::test]
    async fn replica_copy_of_a_native_offline_event_is_skipped() {
        let (_dir, db) = memory_db().await;
        let pool = db.pool();
        insert(pool, "evt-1", "offline", "active", 0, 1).await;
        insert(pool, "replica:native", REPLICA_SOURCE, "active", 0, 2).await;
        insert(pool, "replica:other", REPLICA_SOURCE, "active", 0, 3).await;
        insert(pool, "replica:purged", REPLICA_SOURCE, "active", 0, 4).await;

        // Before replica apply created its ledger, every row is served.
        assert_eq!(served(pool, ReplicaLease::Unbound).await.len(), 4);

        // The ledger exactly as `ax server sync` creates it.
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS ax_replica_memory_ledger (source TEXT NOT NULL, remote_id TEXT NOT NULL, local_id TEXT NOT NULL, last_applied TEXT NOT NULL, PRIMARY KEY(source, remote_id))",
        )
        .execute(pool)
        .await
        .expect("ledger");
        for (remote, local) in [
            ("evt-1", "replica:native"),
            ("evt-2", "replica:other"),
            ("evt-3", "replica:purged"),
        ] {
            sqlx::query(
                "INSERT INTO ax_replica_memory_ledger (source, remote_id, local_id, last_applied) VALUES (?1, ?2, ?3, '{}')",
            )
            .bind(REPLICA_SOURCE)
            .bind(remote)
            .bind(local)
            .execute(pool)
            .await
            .expect("ledger row");
        }
        sqlx::query("INSERT INTO memory_tombstones (memory_id, purged_at) VALUES ('evt-3', 1)")
            .execute(pool)
            .await
            .expect("tombstone");

        let records = served(pool, ReplicaLease::Live).await;
        let mut ids: Vec<&str> = records.iter().map(|r| r.id.as_str()).collect();
        ids.sort_unstable();
        assert_eq!(ids, ["evt-1", "replica:other"]);
        assert_eq!(find(&records, "evt-1").authority, Authority::Authoritative);
        assert_eq!(
            find(&records, "replica:other").authority,
            Authority::Unverified
        );
    }
}

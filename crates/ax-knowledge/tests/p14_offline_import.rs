//! P14 boundary scenario for offline memory events in learned memory
//! (AX-SPEC-INTELLIGENCE-001 P14.F, acceptance criterion AC05; corrective
//! round P14-C01, finding SV-F03).
//!
//! Unlike the F10 scenario in `p14_replication_sources.rs`, nothing here
//! inserts memory rows by hand: an agent's offline events are published to
//! the project's real spool (`<project>/.ax/offline/pending/`) and imported
//! through the real import path (`ax_memory::offline::sync_offline`, the
//! memory importer that `ax_usage::offline::sync` wraps). The imported
//! memory is then read by the real source adapters and consolidated into a
//! temporary knowledge store. Nothing touches the machine's home directory.
//!
//! It checks the identity of the offline event end to end:
//! - the memory keeps the event id, and the provisional session and turn ids
//!   are mapped to canonical ones and stored on the memory;
//! - the learned record's lineage names `memory:<event id>`;
//! - replaying the same event (a lost acknowledgement puts it back in
//!   `pending/`) is recognised as already imported, and consolidating again
//!   gives no second memory and no second learned record.

use std::path::Path;

use ax_db::replication_binding::DAY_MS;
use ax_db::Database;
use ax_knowledge::{
    all_sources, consolidate, read_replica_binding, resolve_project_key, KeySource,
    KnowledgeRecord, KnowledgeStatus, KnowledgeStore, ProjectKey, RecordFilter, ReplicaLease,
    RunOptions, SourceOptions, StoreLimits,
};
use ax_memory::offline::{project_identity, sync_offline, SyncBudget, SyncOutcome};
use ax_offline::{Event, EventType, Limits, RunReport, Spool, SpoolDir};
use serde_json::json;
use tempfile::TempDir;

const LEASE_MS: i64 = 30 * DAY_MS;
const NOW_MS: i64 = 1_800_000_000_000;
const DECISION: &str = "Offline imports keep one memory per event id and never a second copy";

struct Project {
    dir: TempDir,
    db: Database,
    spool: Spool,
    identity: String,
    key: ProjectKey,
    store: KnowledgeStore,
}

impl Project {
    async fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("project");
        std::fs::create_dir_all(root.join(".ax")).expect("ax dir");
        let db = Database::open(&root.join(".ax").join("ax.db"))
            .await
            .expect("open ax.db");
        let identity = project_identity(db.pool()).await.expect("identity");
        let (spool, _) = Spool::init(&root, Some(&identity), Limits::default()).expect("spool");
        let key = resolve_project_key(db.pool(), None, &root)
            .await
            .expect("key");
        assert_eq!(key.source, KeySource::OfflineIdentity);
        assert_eq!(key.key, identity, "the store key is the offline identity");
        let store =
            KnowledgeStore::open_at(&dir.path().join("knowledge"), &key, StoreLimits::default())
                .await
                .expect("store");
        Self {
            dir,
            db,
            spool,
            identity,
            key,
            store,
        }
    }

    fn root(&self) -> std::path::PathBuf {
        self.dir.path().join("project")
    }

    /// An event of the offline agent, in its provisional session.
    fn event(&self, kind: EventType, sequence: u64, payload: serde_json::Value) -> Event {
        let mut event = Event::new(
            kind,
            &self.identity,
            "offline:agent-1",
            sequence,
            "agent",
            payload,
        );
        event.session_id = Some("offline:chat-1".into());
        event
    }

    /// The real import path.
    async fn import(&self) -> RunReport {
        match sync_offline(&self.root(), self.db.pool(), "test", SyncBudget::FULL)
            .await
            .expect("import")
        {
            SyncOutcome::Ran(report) => report,
            other => panic!("expected an import run, got {other:?}"),
        }
    }

    async fn canonical(&self, offline_id: &str) -> String {
        sqlx::query_scalar("SELECT canonical_id FROM offline_id_map WHERE offline_id = ?")
            .bind(offline_id)
            .fetch_one(self.db.pool())
            .await
            .expect("canonical id")
    }

    /// One consolidation over every production source, as the service
    /// runs it.
    async fn consolidate(&self) -> ReplicaLease {
        let lease = read_replica_binding(self.db.pool(), &self.key, LEASE_MS, NOW_MS)
            .await
            .expect("binding")
            .lease;
        let options = SourceOptions::from_limits(&self.store.limits()).with_replica_lease(lease);
        let sources = all_sources(self.db.pool(), options);
        consolidate(&self.store, &sources, RunOptions::default())
            .await
            .expect("consolidate");
        lease
    }

    async fn records(&self) -> Vec<KnowledgeRecord> {
        self.store
            .records_unchecked(&RecordFilter {
                limit: 1000,
                ..RecordFilter::default()
            })
            .await
            .expect("records")
    }

    async fn holding_decision(&self) -> Vec<KnowledgeRecord> {
        self.records()
            .await
            .into_iter()
            .filter(|record| {
                record
                    .statement
                    .as_deref()
                    .is_some_and(|statement| statement.contains(DECISION))
            })
            .collect()
    }

    async fn offline_memories(&self) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM memories WHERE source = 'offline'")
            .fetch_one(self.db.pool())
            .await
            .expect("count")
    }

    /// The acknowledgement of `event` is lost: the event is back in
    /// `pending/` and its receipt is gone, as after a crash.
    fn lose_acknowledgement(&self, event: &Event) {
        let name = format!("{}.json", event.event_id);
        std::fs::rename(
            self.spool.dir(SpoolDir::Synced).join(&name),
            self.spool.dir(SpoolDir::Pending).join(&name),
        )
        .expect("back to pending");
        let receipt = self.spool.dir(SpoolDir::Receipts).join(&name);
        if Path::new(&receipt).exists() {
            std::fs::remove_file(receipt).expect("receipt");
        }
    }
}

/// AC05 (SV-F03): an offline decision imported through the real spool keeps
/// its identity into learned memory, and a replay of the same event adds
/// neither a memory nor a learned record.
#[tokio::test]
async fn an_offline_event_keeps_its_identity_and_gives_one_learned_record() {
    let project = Project::new().await;
    let started = project.event(EventType::SessionStarted, 0, json!({}));
    let mut turn = project.event(
        EventType::TurnStarted,
        1,
        json!({"prompt": "settle how offline imports are deduplicated"}),
    );
    turn.turn_id = Some("offline:turn-1".into());
    let mut decision = project.event(EventType::DecisionRecorded, 2, json!({ "body": DECISION }));
    decision.turn_id = Some("offline:turn-1".into());
    for event in [&started, &turn, &decision] {
        project.spool.publish(event).expect("publish");
    }

    let report = project.import().await;
    assert_eq!(report.accepted, 3, "{report:?}");
    assert_eq!(report.rejected, 0, "{report:?}");

    // Identity: the memory id is the event id; the provisional session and
    // turn ids are mapped to canonical ones and stored on the memory.
    let session = project.canonical("offline:chat-1").await;
    let turn_id = project.canonical("offline:turn-1").await;
    assert_ne!(session, "offline:chat-1");
    assert_ne!(turn_id, "offline:turn-1");
    let (kind, source, memory_session, memory_turn): (String, String, String, String) =
        sqlx::query_as("SELECT kind, source, session_id, turn_id FROM memories WHERE id = ?")
            .bind(&decision.event_id)
            .fetch_one(project.db.pool())
            .await
            .expect("the decision is a memory under its event id");
    assert_eq!(kind, "decision");
    assert_eq!(source, "offline");
    assert_eq!(memory_session, session);
    assert_eq!(memory_turn, turn_id);
    let turn_session: String =
        sqlx::query_scalar("SELECT session_id FROM agent_turns WHERE id = ?")
            .bind(&turn_id)
            .fetch_one(project.db.pool())
            .await
            .expect("the canonical turn");
    assert_eq!(turn_session, session);
    assert_eq!(project.offline_memories().await, 1);

    // Lineage: one learned record holds the decision, and it cites the
    // memory of the event id.
    assert_eq!(project.consolidate().await, ReplicaLease::Unbound);
    let held = project.holding_decision().await;
    assert_eq!(held.len(), 1, "{held:?}");
    let record = &held[0];
    assert_eq!(record.status, KnowledgeStatus::Active);
    let lineage = format!("memory:{}", decision.event_id);
    assert!(
        record.source_ids.iter().any(|id| *id == lineage),
        "{lineage} in {:?}",
        record.source_ids
    );
    let citing: Vec<KnowledgeRecord> = project
        .records()
        .await
        .into_iter()
        .filter(|record| record.source_ids.iter().any(|id| *id == lineage))
        .collect();
    assert_eq!(citing.len(), 1, "{citing:?}");

    // A replay of the same event is recognised as already imported: no
    // second memory, and consolidating again gives no second record.
    project.lose_acknowledgement(&decision);
    let replay = project.import().await;
    assert_eq!(replay.already_imported, 1, "{replay:?}");
    assert_eq!(replay.accepted, 0, "{replay:?}");
    assert_eq!(project.offline_memories().await, 1);
    let applied: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM offline_applied WHERE event_id = ?")
            .bind(&decision.event_id)
            .fetch_one(project.db.pool())
            .await
            .expect("applied rows");
    assert_eq!(applied, 1);
    project.consolidate().await;
    let again = project.holding_decision().await;
    assert_eq!(again.len(), 1, "{again:?}");
    assert_eq!(again[0].knowledge_id, record.knowledge_id);
}

//! Read-only source adapters over a temporary project `ax.db` (P06-R02).

use ax_db::Database;
use ax_knowledge::model::{KnowledgeType, SourceKind};
use ax_knowledge::sources::adapters::{all, SourceOptions};
use ax_knowledge::sources::graph::CodeRelationshipSource;
use ax_knowledge::sources::memory::MemorySource;
use ax_knowledge::sources::session::SessionOutcomeSource;
use ax_knowledge::sources::spec::{PlanRevisionSource, SpecRevisionSource};
use ax_knowledge::sources::{Authority, Cursor, Source, SourceRecord};
use sqlx::SqlitePool;
use tempfile::TempDir;

async fn open() -> (TempDir, Database) {
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::create_dir_all(dir.path().join(".ax")).expect("ax dir");
    let db = Database::open(&dir.path().join(".ax").join("ax.db"))
        .await
        .expect("open ax.db");
    (dir, db)
}

struct Memory {
    id: &'static str,
    kind: &'static str,
    status: &'static str,
    trust_level: &'static str,
    source: &'static str,
    instruction_like: i64,
    tags: &'static str,
    author: &'static str,
    updated_at: i64,
}

fn memory(id: &'static str, updated_at: i64) -> Memory {
    Memory {
        id,
        kind: "decision",
        status: "active",
        trust_level: "trusted",
        source: "manual",
        instruction_like: 0,
        tags: "[]",
        author: "",
        updated_at,
    }
}

async fn insert(pool: &SqlitePool, m: Memory) {
    sqlx::query(
        "INSERT INTO memories
           (id, kind, title, body, tags, source, created_at, updated_at,
            status, enabled, trust_level, instruction_like, author)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 1, ?10, ?11, ?12)",
    )
    .bind(m.id)
    .bind(m.kind)
    .bind(format!("Title {}", m.id))
    .bind(format!("Body of {}", m.id))
    .bind(m.tags)
    .bind(m.source)
    .bind(m.updated_at)
    .bind(m.updated_at)
    .bind(m.status)
    .bind(m.trust_level)
    .bind(m.instruction_like)
    .bind(m.author)
    .execute(pool)
    .await
    .expect("insert memory");
}

async fn exec(pool: &SqlitePool, sql: &'static str) {
    sqlx::query(sql).execute(pool).await.expect(sql);
}

async fn every_record(source: &dyn Source, limit: usize) -> Vec<SourceRecord> {
    let mut out = Vec::new();
    let mut cursor: Option<Cursor> = None;
    loop {
        let page = source.page(cursor.as_ref(), limit).await.expect("page");
        assert!(page.records.len() <= limit.max(1));
        out.extend(page.records);
        match page.next {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    out
}

fn find<'a>(records: &'a [SourceRecord], id: &str) -> &'a SourceRecord {
    records
        .iter()
        .find(|record| record.id == id)
        .unwrap_or_else(|| panic!("no record {id}"))
}

async fn revision_of(source: &dyn Source, id: &str) -> Option<String> {
    source
        .revisions()
        .await
        .expect("revisions")
        .into_iter()
        .find(|(listed, _)| listed == id)
        .map(|(_, revision)| revision)
}

#[tokio::test]
async fn memory_authority_follows_status_trust_and_instruction_text() {
    let (_dir, db) = open().await;
    let pool = db.pool();
    insert(pool, memory("active", 1)).await;
    insert(
        pool,
        Memory {
            status: "candidate",
            ..memory("candidate", 2)
        },
    )
    .await;
    insert(
        pool,
        Memory {
            trust_level: "untrusted",
            ..memory("untrusted", 3)
        },
    )
    .await;
    insert(
        pool,
        Memory {
            source: "import",
            ..memory("imported", 4)
        },
    )
    .await;
    insert(
        pool,
        Memory {
            instruction_like: 1,
            ..memory("instructive", 5)
        },
    )
    .await;
    for (id, status) in [
        ("rejected", "rejected"),
        ("noise", "noise"),
        ("foreign", "foreign"),
    ] {
        insert(
            pool,
            Memory {
                status,
                ..memory(id, 6)
            },
        )
        .await;
    }
    insert(
        pool,
        Memory {
            kind: "architecture",
            ..memory("architecture", 7)
        },
    )
    .await;
    for (id, kind) in [("turn", "turn"), ("note", "note"), ("doc", "doc")] {
        insert(
            pool,
            Memory {
                kind,
                ..memory(id, 8)
            },
        )
        .await;
    }

    let source = MemorySource::new(pool.clone(), SourceOptions::default());
    assert_eq!(source.kind(), SourceKind::Memory);
    let records = every_record(&source, 3).await;
    let ids: Vec<&str> = records.iter().map(|r| r.id.as_str()).collect();
    assert!(!ids.contains(&"turn") && !ids.contains(&"note") && !ids.contains(&"doc"));
    assert_eq!(records.len(), 9);

    let active = find(&records, "active");
    assert_eq!(active.authority, Authority::Authoritative);
    assert!(active.is_authoritative());
    assert_eq!(active.statement, "Title active\n\nBody of active");
    assert_eq!(active.knowledge_type, KnowledgeType::Decision);
    assert!(active.revision.starts_with("blake3:"));

    for id in ["candidate", "untrusted", "imported", "instructive"] {
        assert_eq!(find(&records, id).authority, Authority::Unverified, "{id}");
    }
    assert!(find(&records, "instructive").instruction_like);
    for id in ["rejected", "noise", "foreign"] {
        assert_eq!(find(&records, id).authority, Authority::Rejected, "{id}");
    }
    assert_eq!(
        find(&records, "architecture").knowledge_type,
        KnowledgeType::ArchitectureDecision
    );
}

#[tokio::test]
async fn private_tags_supersedes_and_stale_anchors_are_carried() {
    let (_dir, db) = open().await;
    let pool = db.pool();
    insert(
        pool,
        Memory {
            tags: r#"["design","Private"]"#,
            author: "ann",
            ..memory("private", 1)
        },
    )
    .await;
    insert(pool, memory("new", 2)).await;
    insert(pool, memory("old", 1)).await;
    insert(pool, memory("revoked", 1)).await;
    insert(pool, memory("anchored", 3)).await;
    insert(pool, memory("orphaned", 3)).await;
    exec(
        pool,
        "INSERT INTO memory_links (from_id, to_id, kind) VALUES
           ('new', 'old', 'supersedes'),
           ('new', 'revoked', 'revoked_supersedes'),
           ('new', 'anchored', 'derived_from')",
    )
    .await;
    exec(
        pool,
        "INSERT INTO memory_anchors (memory_id, node_key, version, stale, orphan) VALUES
           ('anchored', 'n1', 1, 1, 0),
           ('orphaned', 'n2', 1, 0, 1),
           ('new', 'n3', 1, 0, 0)",
    )
    .await;

    let source = MemorySource::new(pool.clone(), SourceOptions::default());
    let records = every_record(&source, 10).await;

    let private = find(&records, "private");
    assert!(private.scope.private);
    assert!(!private.scope.training_permitted);
    assert_eq!(private.scope.owner.as_deref(), Some("ann"));
    assert_eq!(private.author.as_deref(), Some("ann"));
    assert_eq!(private.tags, vec!["design", "Private"]);
    assert!(!find(&records, "old").scope.private);

    assert_eq!(find(&records, "new").supersedes, vec!["old"]);
    assert!(find(&records, "old").supersedes.is_empty());

    assert!(find(&records, "anchored").anchors_stale);
    assert!(find(&records, "orphaned").anchors_stale);
    assert!(!find(&records, "new").anchors_stale);
}

#[tokio::test]
async fn memory_pages_never_skip_rows_sharing_a_millisecond() {
    let (_dir, db) = open().await;
    let pool = db.pool();
    for id in ["m5", "m3", "m1", "m4", "m2"] {
        insert(pool, memory(id, 100)).await;
    }
    insert(pool, memory("m0", 50)).await;
    insert(pool, memory("m6", 200)).await;

    let source = MemorySource::new(pool.clone(), SourceOptions::default());
    let first = source.page(None, 2).await.expect("page");
    let ids: Vec<&str> = first.records.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["m0", "m1"]);
    assert_eq!(
        first.next,
        Some(Cursor {
            updated_at_ms: 100,
            id: "m1".into()
        })
    );

    let records = every_record(&source, 2).await;
    let ids: Vec<&str> = records.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["m0", "m1", "m2", "m3", "m4", "m5", "m6"]);

    // A batch size smaller than the limit bounds the page.
    let small = MemorySource::new(
        pool.clone(),
        SourceOptions {
            batch_size: 3,
            ..SourceOptions::default()
        },
    );
    assert_eq!(small.page(None, 100).await.expect("page").records.len(), 3);
}

#[tokio::test]
async fn memory_revisions_track_enabled_and_deletion() {
    let (_dir, db) = open().await;
    let pool = db.pool();
    insert(pool, memory("toggled", 1)).await;
    insert(pool, memory("deleted", 1)).await;
    insert(pool, memory("purged", 1)).await;
    insert(pool, memory("rejected", 1)).await;
    let source = MemorySource::new(pool.clone(), SourceOptions::default());

    let before = revision_of(&source, "toggled").await.expect("listed");
    exec(pool, "UPDATE memories SET enabled = 0 WHERE id = 'toggled'").await;
    let after = revision_of(&source, "toggled").await.expect("still listed");
    assert_ne!(before, after);
    let records = every_record(&source, 10).await;
    let toggled = find(&records, "toggled");
    assert!(!toggled.enabled);
    assert!(!toggled.is_authoritative());
    assert_eq!(toggled.revision, after);
    exec(pool, "UPDATE memories SET enabled = 1 WHERE id = 'toggled'").await;
    assert_eq!(revision_of(&source, "toggled").await, Some(before));

    let rejected_before = revision_of(&source, "rejected").await.expect("listed");
    exec(
        pool,
        "UPDATE memories SET status = 'rejected' WHERE id = 'rejected'",
    )
    .await;
    let rejected_after = revision_of(&source, "rejected")
        .await
        .expect("still listed");
    assert_ne!(rejected_before, rejected_after);

    exec(pool, "DELETE FROM memories WHERE id = 'deleted'").await;
    exec(
        pool,
        "INSERT INTO memory_tombstones (memory_id, purged_at) VALUES ('purged', 5)",
    )
    .await;
    let listed: Vec<String> = source
        .revisions()
        .await
        .expect("revisions")
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert!(!listed.contains(&"deleted".to_string()));
    assert!(!listed.contains(&"purged".to_string()));
    assert!(listed.contains(&"toggled".to_string()));
    assert!(listed.contains(&"rejected".to_string()));
    let ids: Vec<String> = every_record(&source, 10)
        .await
        .into_iter()
        .map(|r| r.id)
        .collect();
    assert!(!ids.contains(&"deleted".to_string()) && !ids.contains(&"purged".to_string()));
}

#[tokio::test]
async fn spec_and_plan_revisions_map_status_and_supersession() {
    let (_dir, db) = open().await;
    let pool = db.pool();
    let specs = SpecRevisionSource::new(pool.clone(), SourceOptions::default());
    let plans = PlanRevisionSource::new(pool.clone(), SourceOptions::default());
    // No hierarchy tables yet: both sources are empty, nothing is created.
    assert!(every_record(&specs, 10).await.is_empty());
    assert!(plans.revisions().await.expect("revisions").is_empty());

    ax_usage::ensure_hierarchy_schema(pool)
        .await
        .expect("hierarchy schema");
    exec(
        pool,
        "INSERT INTO specs (id, project_id, title, markdown_path, created_at)
         VALUES ('s1', 'p', 'Billing', 'docs/specs/s1/SPEC.md', 1)",
    )
    .await;
    exec(
        pool,
        "INSERT INTO spec_revisions
           (spec_id, version, status, body, content_hash, source, created_at) VALUES
           ('s1', 1, 'superseded', 'Version one', 'h1', 'create', 10),
           ('s1', 2, 'approved', 'Version two', 'h2', 'edit', 20),
           ('s1', 3, 'draft', 'Version three', 'h3', 'edit', 30)",
    )
    .await;
    exec(
        pool,
        "INSERT INTO plans (id, project_id, owner_spec_id, title, created_at)
         VALUES ('pl1', 'p', 's1', 'Rollout', 1)",
    )
    .await;
    exec(
        pool,
        "INSERT INTO plan_revisions
           (plan_id, version, status, body, content_hash, source, session_id, turn_id,
            spec_id, spec_version, spec_content_hash, created_at) VALUES
           ('pl1', 1, 'approved', 'Step one', 'ph1', 'create', 's', 't', 's1', 2, 'h2', 15),
           ('pl1', 2, 'draft', 'Step two', 'ph2', 'edit', 's', 't', 's1', 2, 'h2', 25)",
    )
    .await;

    let records = every_record(&specs, 1).await;
    assert_eq!(records.len(), 3);
    let v1 = find(&records, "s1@1");
    let v2 = find(&records, "s1@2");
    let v3 = find(&records, "s1@3");
    assert_eq!(v1.kind, SourceKind::SpecRevision);
    assert_eq!(v1.authority, Authority::Authoritative);
    assert_eq!(v2.authority, Authority::Authoritative);
    assert_eq!(v3.authority, Authority::Unverified);
    assert_eq!(v2.supersedes, vec!["s1@1"]);
    assert!(v1.supersedes.is_empty() && v3.supersedes.is_empty());
    assert_eq!(v2.statement, "Billing\n\nVersion two");
    assert_eq!(v2.knowledge_type, KnowledgeType::Specification);

    // Approving v3 changes the revisions of v2 and v3 (status), so the
    // id/hash pass sees both even without a cursor move.
    let v2_before = revision_of(&specs, "s1@2").await.expect("listed");
    let v3_before = revision_of(&specs, "s1@3").await.expect("listed");
    exec(
        pool,
        "UPDATE spec_revisions SET status = 'superseded' WHERE spec_id = 's1' AND version = 2",
    )
    .await;
    exec(
        pool,
        "UPDATE spec_revisions SET status = 'approved' WHERE spec_id = 's1' AND version = 3",
    )
    .await;
    assert_ne!(
        revision_of(&specs, "s1@2").await.expect("listed"),
        v2_before
    );
    assert_ne!(
        revision_of(&specs, "s1@3").await.expect("listed"),
        v3_before
    );
    let records = every_record(&specs, 10).await;
    assert_eq!(find(&records, "s1@3").supersedes, vec!["s1@2"]);
    assert_eq!(find(&records, "s1@2").supersedes, vec!["s1@1"]);

    let plan_records = every_record(&plans, 10).await;
    assert_eq!(plan_records.len(), 2);
    let approved = find(&plan_records, "pl1@1");
    assert_eq!(approved.kind, SourceKind::PlanRevision);
    assert_eq!(approved.authority, Authority::Authoritative);
    assert_eq!(approved.knowledge_type, KnowledgeType::Plan);
    assert_eq!(approved.statement, "Rollout\n\nStep one");
    assert_eq!(
        find(&plan_records, "pl1@2").authority,
        Authority::Unverified
    );
}

#[tokio::test]
async fn graph_serves_current_edges_only_within_the_cap() {
    let (_dir, db) = open().await;
    let pool = db.pool();
    exec(
        pool,
        "INSERT INTO nodes (id, kind, name, qualified_name, file_path, language,
                            start_line, end_line, start_column, end_column, updated_at) VALUES
           ('a', 'function', 'run', 'app::run', 'src/a.rs', 'rust', 1, 2, 0, 0, 1),
           ('b', 'function', 'load', 'app::load', 'src/b.rs', 'rust', 1, 2, 0, 0, 1)",
    )
    .await;
    exec(
        pool,
        "INSERT INTO graph_edge_versions
           (source_key, target_key, kind, version, valid_from, valid_to, commit_id) VALUES
           ('a', 'b', 'calls', 1, 10, 20, 'c1'),
           ('a', 'b', 'calls', 2, 20, NULL, 'c2'),
           ('a', 'c', 'imports', 1, 10, 15, 'c1'),
           ('b', 'zz', 'type_reference', 1, 30, NULL, '')",
    )
    .await;

    let source = CodeRelationshipSource::new(pool.clone(), SourceOptions::default());
    let records = every_record(&source, 1).await;
    let ids: Vec<&str> = records.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["a|calls|b", "b|type_reference|zz"]);
    let calls = &records[0];
    assert_eq!(calls.kind, SourceKind::CodeRelationship);
    assert_eq!(calls.statement, "`app::run` calls `app::load`");
    assert_eq!(calls.authority, Authority::Authoritative);
    assert_eq!(calls.updated_at_ms, 20);
    // An end without a node row is named by its key.
    assert_eq!(records[1].statement, "`app::load` type reference `zz`");

    let capped = CodeRelationshipSource::new(
        pool.clone(),
        SourceOptions {
            max_graph_edges: 1,
            ..SourceOptions::default()
        },
    );
    let listed = capped.revisions().await.expect("revisions");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].0, "a|calls|b");
    assert_eq!(every_record(&capped, 10).await.len(), 1);

    // Closing the edge removes it from the current set.
    exec(
        pool,
        "UPDATE graph_edge_versions SET valid_to = 40 WHERE source_key = 'a' AND version = 2",
    )
    .await;
    assert!(revision_of(&source, "a|calls|b").await.is_none());
}

#[tokio::test]
async fn session_outcomes_are_redacted_agent_claims() {
    let (_dir, db) = open().await;
    let pool = db.pool();
    exec(
        pool,
        "INSERT INTO agent_turns (id, session_id, sequence, started_at, ended_at, outcome) VALUES
           ('t1', 's1', 1, 10, 20, 'Deployed the fix. password: hunter2'),
           ('t2', 's1', 2, 30, NULL, NULL),
           ('t3', 's1', 3, 40, 50, '   '),
           ('t4', 's1', 4, 60, NULL, 'Tests pass')",
    )
    .await;

    let source = SessionOutcomeSource::new(pool.clone(), SourceOptions::default());
    let records = every_record(&source, 1).await;
    let ids: Vec<&str> = records.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["t1", "t4"]);
    for record in &records {
        assert_eq!(record.kind, SourceKind::SessionOutcome);
        assert_eq!(record.authority, Authority::AgentClaim);
        assert_eq!(record.knowledge_type, KnowledgeType::SessionOutcome);
        assert!(!record.is_authoritative());
        assert!(!record.scope.training_permitted);
    }
    let t1 = find(&records, "t1");
    assert!(!t1.statement.contains("hunter2"));
    assert_eq!(
        t1.statement,
        ax_utils::redact::redact_text("Deployed the fix. password: hunter2")
    );
    assert_eq!(t1.updated_at_ms, 20);
    assert_eq!(find(&records, "t4").updated_at_ms, 60);
    assert_eq!(source.revisions().await.expect("revisions").len(), 2);
}

#[tokio::test]
async fn all_builds_one_adapter_per_kind() {
    let (_dir, db) = open().await;
    let sources = all(db.pool(), SourceOptions::default());
    let kinds: Vec<SourceKind> = sources.iter().map(|source| source.kind()).collect();
    assert_eq!(
        kinds,
        [
            SourceKind::Memory,
            SourceKind::SpecRevision,
            SourceKind::PlanRevision,
            SourceKind::CodeRelationship,
            SourceKind::SessionOutcome,
        ]
    );
    for source in &sources {
        assert!(source.revisions().await.expect("revisions").is_empty());
    }
}

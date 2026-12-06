//! Plan 11: Memory Intelligence, and the proposals a person decides on.

use std::collections::BTreeSet;

use ax_intelligence::capability::memory::{self, MemoryRecord};
use ax_intelligence::contract::FindingStatus;
use ax_intelligence::proposals::{self, Decider};
use ax_intelligence::storage::{self, Scope};
use ax_intelligence::IntelligenceError;

const NOW: i64 = 1_795_953_600_000;
const DAY: i64 = 86_400_000;

fn record(id: &str, kind: &str, body: &str, age_days: i64) -> MemoryRecord {
    MemoryRecord {
        id: id.into(),
        kind: kind.into(),
        title: String::new(),
        body: body.into(),
        files: vec![],
        confidence: 0.8,
        created_at_ms: NOW - age_days * DAY,
        access_count: 0,
        status: "active".into(),
    }
}

fn vault() -> Vec<MemoryRecord> {
    let mut gone = record(
        "m_gone",
        "decision",
        "The old exporter in tools/export.py writes CSV with a BOM.",
        400,
    );
    gone.files = vec!["tools/export.py".into()];
    let mut here = record(
        "m_here",
        "decision",
        "The parser lives in src/parse.rs and is hand written.",
        10,
    );
    here.files = vec!["src/parse.rs".into(), "src/gone.rs".into()];
    here.access_count = 20;
    let mut candidate = record(
        "m_candidate",
        "note",
        "The login handler refreshes the session token after passkey authentication.",
        1,
    );
    candidate.status = "candidate".into();
    vec![
        record("m_a", "note", "The login handler refreshes the session token after passkey authentication.", 30),
        record("m_b", "note", "The login  handler refreshes the session token after passkey authentication.", 5),
        record("m_c", "convention", "Never commit build output to the repository because it bloats the history.", 50),
        record("m_d", "convention", "Always commit build output when cutting a release so the tag is complete.", 20),
        record("m_e", "note", "Replication exchanges snapshot chunks with the primary over protocol three under the replica prefix today", 3),
        record("m_f", "note", "Replication exchanges snapshot chunks with the primary over protocol three under the replica prefix now", 2),
        record("m_bug", "note", "Fixed the crash in the budget ledger when a reservation was released twice.", 2),
        gone,
        here,
        candidate,
    ]
}

fn files() -> BTreeSet<String> {
    BTreeSet::from(["src/parse.rs".to_string(), "src/main.rs".to_string()])
}

#[test]
fn i4_duplicates_near_duplicates_contradictions_and_obsolete_memories_are_found() {
    let report = memory::analyse("proj-a", &vault(), &files(), NOW);
    let of = |kind: &str| {
        report
            .findings
            .iter()
            .filter(|f| f.kind == kind)
            .collect::<Vec<_>>()
    };

    let duplicates = of("duplicate_memory");
    assert_eq!(duplicates.len(), 1);
    assert_eq!(
        duplicates[0].status,
        FindingStatus::Confirmed,
        "identical text is a fact, checked by code"
    );
    assert_eq!(
        duplicates[0].source_ids,
        ["m_a", "m_b"],
        "the older memory is named first: it stays"
    );

    let near = of("near_duplicate_memory");
    assert_eq!(near.len(), 1);
    assert_eq!(
        (near[0].status, near[0].source_ids.clone()),
        (
            FindingStatus::Suspected,
            vec!["m_e".to_string(), "m_f".to_string()]
        )
    );

    let contradictions = of("contradicting_memories");
    assert_eq!(contradictions.len(), 1);
    assert_eq!(contradictions[0].status, FindingStatus::Suspected);
    assert!(contradictions[0]
        .description
        .contains("commit build output"));

    let obsolete = of("obsolete_memory");
    assert_eq!(
        obsolete
            .iter()
            .map(|f| f.source_ids[0].as_str())
            .collect::<Vec<_>>(),
        ["m_gone"],
        "a memory with one file left is not obsolete"
    );

    assert!(
        report
            .findings
            .iter()
            .all(|f| !f.source_ids.contains(&"m_candidate".to_string())),
        "only active memories are analysed"
    );
    assert!(report.findings.iter().all(|f| !f.evidence.is_empty()));
    assert_eq!(report.suggested_kinds.get("m_bug"), Some(&"bug"));
    assert_eq!(
        report.suggested_kinds.get("m_c"),
        None,
        "a memory that already has a kind keeps it"
    );
    assert_eq!(
        report.importance.first().unwrap().id,
        "m_here",
        "confident, recent and often recalled"
    );
    assert_eq!(report.importance.last().unwrap().id, "m_gone");
    assert!(report
        .importance
        .iter()
        .all(|i| (0.0..=1.0).contains(&i.score)));
}

#[test]
fn i4_every_change_is_a_proposal_with_original_reason_evidence_and_rollback() {
    let records = vault();
    let before = records.clone();
    let report = memory::analyse("proj-a", &records, &files(), NOW);
    assert_eq!(records, before, "the analysis changes no record");
    assert_eq!(report.proposals.len(), 2);
    let duplicate = report
        .proposals
        .iter()
        .find(|p| p.target_id == "m_b")
        .unwrap();
    assert_eq!(duplicate.target_kind, "memory");
    assert_eq!(
        duplicate.original,
        "The login  handler refreshes the session token after passkey authentication.",
        "the original text, byte for byte"
    );
    assert_eq!(
        duplicate.proposed,
        "Archive this memory as superseded by m_a."
    );
    assert!(
        !duplicate.reason.is_empty()
            && !duplicate.rollback.is_empty()
            && !duplicate.expected_impact.is_empty()
    );
    assert_eq!(duplicate.evidence.len(), 2);
    assert_eq!(
        (duplicate.requires.as_str(), duplicate.status.as_str()),
        ("ax:write", "pending")
    );
    assert!(report.proposals.iter().any(|p| p.target_id == "m_gone"));

    // The same analysis again proposes the same ids, and another project gets others.
    let again = memory::analyse("proj-a", &records, &files(), NOW + 1);
    assert_eq!(
        again
            .proposals
            .iter()
            .map(|p| &p.proposal_id)
            .collect::<Vec<_>>(),
        report
            .proposals
            .iter()
            .map(|p| &p.proposal_id)
            .collect::<Vec<_>>()
    );
    let other = memory::analyse("proj-b", &records, &files(), NOW);
    assert_ne!(
        other.proposals[0].proposal_id,
        report.proposals[0].proposal_id
    );
}

#[tokio::test]
async fn e12_a_proposal_waits_for_a_person_with_the_right_permission() {
    let dir = tempfile::tempdir().unwrap();
    let pool = storage::open_user(&dir.path().join("ax.db")).await.unwrap();
    storage::migrate(&pool, Scope::Project).await.unwrap();
    let report = memory::analyse("proj-a", &vault(), &files(), NOW);
    for proposal in &report.proposals {
        assert!(proposals::create(&pool, proposal).await.unwrap());
        assert!(
            !proposals::create(&pool, proposal).await.unwrap(),
            "a second analysis does not add a copy"
        );
    }
    let mut forged = report.proposals[0].clone();
    forged.proposal_id = "forged".into();
    forged.status = "approved".into();
    proposals::create(&pool, &forged).await.unwrap();
    assert_eq!(
        proposals::get(&pool, "proj-a", "forged")
            .await
            .unwrap()
            .unwrap()
            .status,
        "pending",
        "nothing is born approved"
    );

    let pending = proposals::list(&pool, "proj-a", Some("pending"))
        .await
        .unwrap();
    assert_eq!(pending.len(), 3);
    assert!(
        proposals::list(&pool, "proj-b", None)
            .await
            .unwrap()
            .is_empty(),
        "another project sees none"
    );
    assert!(proposals::get(&pool, "proj-b", &pending[0].proposal_id)
        .await
        .unwrap()
        .is_none());

    let id = report.proposals[0].proposal_id.as_str();
    let reader = Decider {
        principal: "agent",
        scopes: &["ax:context".to_string()],
    };
    let writer = Decider {
        principal: "gary",
        scopes: &["ax:context".to_string(), "ax:write".to_string()],
    };
    let nobody = Decider {
        principal: "",
        scopes: &["ax:write".to_string()],
    };
    assert_eq!(
        proposals::decide(&pool, "proj-a", id, "approved", &reader, NOW)
            .await
            .unwrap_err(),
        IntelligenceError::PermissionDenied
    );
    assert_eq!(
        proposals::decide(&pool, "proj-a", id, "approved", &nobody, NOW)
            .await
            .unwrap_err(),
        IntelligenceError::PermissionDenied
    );
    assert_eq!(
        proposals::decide(&pool, "proj-b", id, "approved", &writer, NOW)
            .await
            .unwrap_err()
            .code(),
        "storage",
        "not through another project"
    );
    assert_eq!(
        proposals::decide(&pool, "proj-a", id, "applied", &writer, NOW)
            .await
            .unwrap_err()
            .code(),
        "config_invalid"
    );
    assert_eq!(
        proposals::decide(&pool, "proj-a", id, "rolled_back", &writer, NOW)
            .await
            .unwrap_err()
            .code(),
        "config_invalid",
        "only an approved proposal is rolled back"
    );

    assert_eq!(
        proposals::decide(&pool, "proj-a", id, "revision_requested", &writer, NOW)
            .await
            .unwrap()
            .status,
        "revision_requested"
    );
    let approved = proposals::decide(&pool, "proj-a", id, "approved", &writer, NOW + 1)
        .await
        .unwrap();
    assert_eq!(
        (approved.status.as_str(), approved.target_id.as_str()),
        ("approved", report.proposals[0].target_id.as_str())
    );
    assert_eq!(
        proposals::decide(&pool, "proj-a", id, "rejected", &writer, NOW + 2)
            .await
            .unwrap_err()
            .code(),
        "config_invalid",
        "a decision is not changed afterwards"
    );
    assert_eq!(
        proposals::decide(&pool, "proj-a", id, "rolled_back", &writer, NOW + 3)
            .await
            .unwrap()
            .status,
        "rolled_back"
    );
    assert_eq!(
        proposals::decide(&pool, "proj-a", "forged", "rejected", &writer, NOW)
            .await
            .unwrap()
            .status,
        "rejected"
    );

    let all = proposals::list(&pool, "proj-a", None).await.unwrap();
    assert_eq!(all.iter().filter(|p| p.status == "pending").count(), 1);
    use sqlx::Row;
    let row = sqlx::query(
        "SELECT decided_by, decided_at_ms FROM intelligence_proposals WHERE proposal_id = ?",
    )
    .bind(id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        (
            row.get::<String, _>("decided_by"),
            row.get::<i64, _>("decided_at_ms")
        ),
        ("gary".to_string(), NOW + 3)
    );
}

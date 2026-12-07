//! P07-C01-B F22: golden vectors for the reflection id and the serialised
//! form of one reflection item.
//!
//! A change in the id hashing (domain string, field order, identity form)
//! or in the field order or naming of the serialised record silently
//! changes every reflection id and every dataset item, and breaks
//! reproducibility across versions. These tests pin both for fixed inputs.
//!
//! The expected values cannot be derived by hand (blake3); they were
//! computed at the P07 boundary build with
//! `cargo test -p ax-knowledge --test p07_golden -- --ignored --nocapture print_golden_values`.
//!
//! A deliberate change of the hashing or the serialisation must update the
//! constants here in the same change, and say so in its round record.

use ax_knowledge::reflection::model::{
    is_reflection_id, reflection_id, CandidateParts, REFLECTION_ID_PREFIX,
};
use ax_knowledge::{
    AccessScope, AnswerKind, Classification, KnowledgeRecord, KnowledgeStatus, KnowledgeType,
    Reflection, ReflectionCategory, VerificationStatus, KNOWLEDGE_SCHEMA_VERSION,
};

/// The pinned reflection id of [`golden_id`]. Fill in at the boundary build.
const EXPECTED_REFLECTION_ID: &str = "ref_dc1fa336bf491c33eb547ee0442ff854";
/// The pinned `serde_json::to_string` of [`golden_item`]. Fill in at the
/// boundary build.
const EXPECTED_ITEM_JSON: &str = r#"{"schema_version":1,"reflection_id":"ref_dc1fa336bf491c33eb547ee0442ff854","project_id":"golden-project","category":"factual","answer_kind":"answer","question":"What does the decision record about The golden store state?","answer":"The golden store is kept apart from the main database.","evidence_ids":["knw_00112233445566778899aabbccddeeff"],"evidence_content_hashes":["blake3:0000000000000000000000000000000000000000000000000000000000000001"],"source_revisions":["blake3:rev-golden"],"verification_status":"verified","dataset_version":null,"generator_revision":"ax-reflection-templates/golden","seed":"42","group_id":null,"classification":"internal","access":{"project":"golden-project","owner_only":null},"status":"valid","created_at":"2025-01-01T00:00:00.000Z","content_hash":"blake3:ee609400a960e8b37f49b96d3c2e8cc4ff547f88cb153379b2f68cc68a2d96fa"}"#;

const PROJECT: &str = "golden-project";
const QUESTION: &str = "What does the decision record about The golden store state?";
const ANSWER: &str = "The golden store is kept apart from the main database.";
const EVIDENCE_ID: &str = "knw_00112233445566778899aabbccddeeff";
/// A fixed content hash string: the golden vectors do not depend on the
/// knowledge record hashing.
const EVIDENCE_HASH: &str =
    "blake3:0000000000000000000000000000000000000000000000000000000000000001";
const GENERATOR_REVISION: &str = "ax-reflection-templates/golden";
const SEED: u64 = 42;
/// 2025-01-01T00:00:00Z.
const CREATED_AT_MS: i64 = 1_735_689_600_000;

/// The reflection id of the golden inputs.
fn golden_id() -> String {
    reflection_id(
        PROJECT,
        ReflectionCategory::Factual,
        QUESTION,
        &[EVIDENCE_HASH],
    )
}

/// The one evidence record of the golden item, every field fixed.
fn golden_evidence() -> KnowledgeRecord {
    KnowledgeRecord {
        schema_version: KNOWLEDGE_SCHEMA_VERSION,
        knowledge_id: EVIDENCE_ID.to_string(),
        project_id: PROJECT.to_string(),
        knowledge_type: KnowledgeType::Decision,
        statement: Some(ANSWER.to_string()),
        source_ids: vec!["memory:golden".to_string()],
        source_revisions: vec!["blake3:rev-golden".to_string()],
        verification_status: VerificationStatus::Verified,
        training_eligible: true,
        security_classification: Classification::Internal,
        created_at_ms: CREATED_AT_MS,
        valid_from_ms: CREATED_AT_MS,
        valid_until_ms: None,
        supersedes: Vec::new(),
        content_hash: EVIDENCE_HASH.to_string(),
        status: KnowledgeStatus::Active,
        status_reason: None,
        quality_flags: Vec::new(),
        access: AccessScope::project(PROJECT),
    }
}

/// The golden reflection item: a factual candidate over the golden record.
fn golden_item() -> Reflection {
    let evidence = golden_evidence();
    Reflection::candidate(CandidateParts {
        project_key: PROJECT,
        category: ReflectionCategory::Factual,
        answer_kind: AnswerKind::Answer,
        question: QUESTION,
        answer: ANSWER,
        evidence: &[&evidence],
        generator_revision: GENERATOR_REVISION,
        seed: SEED,
        created_at_ms: CREATED_AT_MS,
    })
}

/// The serialised golden item, as a dataset items file line holds it.
fn golden_item_json() -> String {
    serde_json::to_string(&golden_item()).expect("serialise the golden item")
}

#[test]
fn golden_inputs_are_well_formed_and_deterministic() {
    let id = golden_id();
    assert!(is_reflection_id(&id), "{id}");
    assert!(id.starts_with(REFLECTION_ID_PREFIX));
    assert_eq!(id, golden_id());
    let item = golden_item();
    item.check().expect("the golden item is well formed");
    // The candidate's id is the id of its inputs.
    assert_eq!(item.reflection_id, id);
    assert_eq!(item.evidence_ids, vec![EVIDENCE_ID.to_string()]);
    assert_eq!(
        item.evidence_content_hashes,
        vec![EVIDENCE_HASH.to_string()]
    );
    assert_eq!(golden_item_json(), golden_item_json());
    // The serialised item reads back to the same record.
    let back: Reflection = serde_json::from_str(&golden_item_json()).expect("read back");
    assert_eq!(back, item);
}

#[test]
fn the_reflection_id_matches_its_golden_vector() {
    assert_eq!(golden_id(), EXPECTED_REFLECTION_ID);
}

#[test]
fn the_item_serialisation_matches_its_golden_vector() {
    assert_eq!(golden_item_json(), EXPECTED_ITEM_JSON);
}

/// Prints the values to paste into the constants above. Run with
/// `-- --ignored --nocapture print_golden_values`.
#[test]
#[ignore = "P07-C01-B: helper that prints the golden values"]
fn print_golden_values() {
    println!("EXPECTED_REFLECTION_ID = {:?}", golden_id());
    println!("EXPECTED_ITEM_JSON = {:?}", golden_item_json());
}

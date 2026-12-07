//! Canonical forms and hashes (decisions 4 and 5). Pure functions.
//!
//! - [`normalise_statement`]: the stored form of a statement (NFKC, runs of
//!   whitespace collapsed to one space, trimmed). Case is kept.
//! - [`identity_form`]: the form identity is computed on: the normalised
//!   statement, case-folded. Used for [`knowledge_id`] and similarity only.
//! - [`knowledge_id`]: `knw_` + the first 32 hex digits (128 bits) of
//!   blake3 over the project key, the knowledge type and the identity form.
//! - [`quarantined_knowledge_id`]: the id of a record whose statement holds
//!   a secret. Same `knw_` form, but its own hash domain over the project
//!   key, the knowledge type and the sorted source ids: never the text, so
//!   the id is no hash of the secret and two sources with the same secret
//!   are not linked through it.
//! - [`revision_hash`] and [`content_hash`]: `blake3:` + 64 hex digits.
//!
//! Every hash input is length-prefixed, so no two different field lists hash
//! the same bytes.

use std::collections::BTreeSet;

use unicode_normalization::UnicodeNormalization;

use crate::model::{KnowledgeRecord, KnowledgeType};

/// The algorithm prefix of every hash this crate writes.
pub const HASH_PREFIX: &str = "blake3:";
/// Prefix of a knowledge id.
pub const KNOWLEDGE_ID_PREFIX: &str = "knw_";
/// Prefix of a conflict id.
pub const CONFLICT_ID_PREFIX: &str = "cnf_";
/// Hex digits kept in a knowledge or conflict id.
pub const ID_HEX_LEN: usize = 32;
/// Jaccard token similarity from which two records are near-duplicates.
pub const NEAR_DUPLICATE_THRESHOLD: f64 = 0.8;

/// NFKC, whitespace collapsed to single spaces, trimmed. Case is kept.
pub fn normalise_statement(text: &str) -> String {
    let composed: String = text.nfkc().collect();
    composed.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// [`normalise_statement`], then case-folded (Unicode lowercase). Identity
/// only; never shown.
pub fn identity_form(text: &str) -> String {
    normalise_statement(text).to_lowercase()
}

fn absorb(hasher: &mut blake3::Hasher, field: &[u8]) {
    hasher.update(&(field.len() as u64).to_le_bytes());
    hasher.update(field);
}

/// The stable id of a statement of `knowledge_type` in `project_key`.
/// Statements that differ only in Unicode form, whitespace or case share it.
pub fn knowledge_id(project_key: &str, knowledge_type: KnowledgeType, statement: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    absorb(&mut hasher, b"ax-knowledge/id/v1");
    absorb(&mut hasher, project_key.as_bytes());
    absorb(&mut hasher, knowledge_type.as_str().as_bytes());
    absorb(&mut hasher, identity_form(statement).as_bytes());
    let hex = hasher.finalize().to_hex();
    format!("{KNOWLEDGE_ID_PREFIX}{}", &hex.as_str()[..ID_HEX_LEN])
}

/// The id of a quarantined record (a statement that holds a secret) of
/// `knowledge_type` in `project_key`, derived from its qualified source ids
/// (`memory:<id>`, sorted and deduplicated here) and never from the
/// statement. The hash domain differs from [`knowledge_id`], so no
/// statement id can equal it. The engine quarantines per source, so one
/// source's id is the usual input; a later edit that removes the secret
/// yields a statement id instead, and the quarantined record loses that
/// source (`source_missing`).
pub fn quarantined_knowledge_id<S: AsRef<str>>(
    project_key: &str,
    knowledge_type: KnowledgeType,
    source_ids: &[S],
) -> String {
    let mut ids: Vec<&str> = source_ids.iter().map(<S as AsRef<str>>::as_ref).collect();
    ids.sort_unstable();
    ids.dedup();
    let mut hasher = blake3::Hasher::new();
    absorb(&mut hasher, b"ax-knowledge/quarantined-id/v1");
    absorb(&mut hasher, project_key.as_bytes());
    absorb(&mut hasher, knowledge_type.as_str().as_bytes());
    absorb(&mut hasher, &(ids.len() as u64).to_le_bytes());
    for id in ids {
        absorb(&mut hasher, id.as_bytes());
    }
    let hex = hasher.finalize().to_hex();
    format!("{KNOWLEDGE_ID_PREFIX}{}", &hex.as_str()[..ID_HEX_LEN])
}

/// The id of the conflict between two records. Order does not matter.
pub fn conflict_id(a: &str, b: &str) -> String {
    let (low, high) = if a <= b { (a, b) } else { (b, a) };
    let mut hasher = blake3::Hasher::new();
    absorb(&mut hasher, b"ax-knowledge/conflict/v1");
    absorb(&mut hasher, low.as_bytes());
    absorb(&mut hasher, high.as_bytes());
    let hex = hasher.finalize().to_hex();
    format!("{CONFLICT_ID_PREFIX}{}", &hex.as_str()[..ID_HEX_LEN])
}

/// The revision of a source: a hash over its canonical fields, as
/// `(name, value)` pairs in a fixed order chosen by the source adapter. The
/// fields must include everything that changes eligibility (`enabled`,
/// `status`, trust) as well as the text, so any such change is a new
/// revision (decision 4).
pub fn revision_hash(fields: &[(&str, &str)]) -> String {
    let mut hasher = blake3::Hasher::new();
    absorb(&mut hasher, b"ax-knowledge/revision/v1");
    absorb(&mut hasher, &(fields.len() as u64).to_le_bytes());
    for (name, value) in fields {
        absorb(&mut hasher, name.as_bytes());
        absorb(&mut hasher, value.as_bytes());
    }
    format!("{HASH_PREFIX}{}", hasher.finalize().to_hex())
}

/// The record with its order-free lists sorted: source pairs by id,
/// `supersedes` and `quality_flags` sorted and deduplicated. The store keeps
/// records in this form.
pub fn canonical_record(record: &KnowledgeRecord) -> KnowledgeRecord {
    let mut out = record.clone();
    let mut pairs: Vec<(String, String)> = out
        .source_ids
        .iter()
        .cloned()
        .zip(out.source_revisions.iter().cloned())
        .collect();
    pairs.sort();
    pairs.dedup();
    out.source_ids = pairs.iter().map(|(id, _)| id.clone()).collect();
    out.source_revisions = pairs.into_iter().map(|(_, revision)| revision).collect();
    out.supersedes.sort();
    out.supersedes.dedup();
    out.quality_flags.sort();
    out.quality_flags.dedup();
    out
}

/// The content hash of a whole record: every field except `content_hash`
/// itself, after [`canonical_record`]. Any change of text, lineage, status,
/// classification, access or validity changes it.
pub fn content_hash(record: &KnowledgeRecord) -> String {
    let mut canonical = canonical_record(record);
    canonical.content_hash = String::new();
    // Struct fields serialise in declaration order and every list is
    // sorted, so the bytes are deterministic. Serialising this plain struct
    // cannot fail; the fallback still hashes a stable string.
    let bytes = serde_json::to_vec(&canonical)
        .unwrap_or_else(|error| format!("unserialisable:{error}").into_bytes());
    let mut hasher = blake3::Hasher::new();
    absorb(&mut hasher, b"ax-knowledge/content/v1");
    absorb(&mut hasher, &bytes);
    format!("{HASH_PREFIX}{}", hasher.finalize().to_hex())
}

/// The word tokens of a statement for similarity: [`identity_form`] split
/// on every character that is not alphanumeric.
pub fn tokens(text: &str) -> BTreeSet<String> {
    identity_form(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .collect()
}

/// Jaccard similarity of two token sets, in `0.0..=1.0`. Two empty sets
/// are 0.0: nothing is not evidence of a duplicate.
pub fn jaccard(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    let union = a.union(b).count();
    if union == 0 {
        return 0.0;
    }
    let shared = a.intersection(b).count();
    shared as f64 / union as f64
}

/// Jaccard similarity of two statements' tokens.
pub fn statement_similarity(a: &str, b: &str) -> f64 {
    jaccard(&tokens(a), &tokens(b))
}

/// Whether two statements are near-duplicates (at or above
/// [`NEAR_DUPLICATE_THRESHOLD`]). Identical statements share a knowledge id
/// instead, so callers compare distinct ids only.
pub fn is_near_duplicate(a: &str, b: &str) -> bool {
    statement_similarity(a, b) >= NEAR_DUPLICATE_THRESHOLD
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        AccessScope, Classification, KnowledgeStatus, QualityFlag, VerificationStatus,
        KNOWLEDGE_SCHEMA_VERSION,
    };

    fn record() -> KnowledgeRecord {
        KnowledgeRecord {
            schema_version: KNOWLEDGE_SCHEMA_VERSION,
            knowledge_id: "knw_x".into(),
            project_id: "p".into(),
            knowledge_type: KnowledgeType::Convention,
            statement: Some("Use runtime sqlx queries".into()),
            source_ids: vec!["memory:b".into(), "memory:a".into()],
            source_revisions: vec!["blake3:2".into(), "blake3:1".into()],
            verification_status: VerificationStatus::Verified,
            training_eligible: false,
            security_classification: Classification::Internal,
            created_at_ms: 1,
            valid_from_ms: 1,
            valid_until_ms: None,
            supersedes: vec![],
            content_hash: String::new(),
            status: KnowledgeStatus::Active,
            status_reason: None,
            quality_flags: vec![QualityFlag::TooShort, QualityFlag::InstructionLike],
            access: AccessScope::project("p"),
        }
    }

    #[test]
    fn normalisation_folds_unicode_form_and_whitespace() {
        // U+FB01 (fi ligature) and a full-width A compose under NFKC.
        assert_eq!(normalise_statement("  \u{FB01}le\t\n\u{FF21}  "), "file A");
        assert_eq!(identity_form("Use  SQLX"), "use sqlx");
        assert_eq!(normalise_statement(""), "");
    }

    #[test]
    fn knowledge_id_is_stable_and_identity_based() {
        let a = knowledge_id("p", KnowledgeType::Convention, "Use SQLX  queries");
        let b = knowledge_id("p", KnowledgeType::Convention, " use sqlx queries ");
        assert_eq!(a, b);
        assert!(a.starts_with(KNOWLEDGE_ID_PREFIX));
        assert_eq!(a.len(), KNOWLEDGE_ID_PREFIX.len() + ID_HEX_LEN);
        assert_ne!(
            a,
            knowledge_id("q", KnowledgeType::Convention, "Use SQLX queries")
        );
        assert_ne!(
            a,
            knowledge_id("p", KnowledgeType::Lesson, "Use SQLX queries")
        );
        // Length prefixes keep field boundaries apart.
        assert_ne!(
            knowledge_id("ab", KnowledgeType::Lesson, "c"),
            knowledge_id("a", KnowledgeType::Lesson, "bc")
        );
    }

    #[test]
    fn quarantined_id_comes_from_sources_not_text() {
        let one = quarantined_knowledge_id("p", KnowledgeType::Decision, &["memory:b", "memory:a"]);
        assert_eq!(
            one,
            quarantined_knowledge_id(
                "p",
                KnowledgeType::Decision,
                &["memory:a", "memory:b", "memory:a"]
            )
        );
        assert!(one.starts_with(KNOWLEDGE_ID_PREFIX));
        assert_eq!(one.len(), KNOWLEDGE_ID_PREFIX.len() + ID_HEX_LEN);
        assert_ne!(
            one,
            quarantined_knowledge_id("q", KnowledgeType::Decision, &["memory:a", "memory:b"])
        );
        assert_ne!(
            one,
            quarantined_knowledge_id("p", KnowledgeType::Lesson, &["memory:a", "memory:b"])
        );
        assert_ne!(
            one,
            quarantined_knowledge_id("p", KnowledgeType::Decision, &["memory:a"])
        );
        // Its own domain: a statement equal to a source id is another id.
        assert_ne!(
            quarantined_knowledge_id("p", KnowledgeType::Decision, &["memory:a"]),
            knowledge_id("p", KnowledgeType::Decision, "memory:a")
        );
    }

    #[test]
    fn conflict_id_ignores_order() {
        assert_eq!(conflict_id("knw_a", "knw_b"), conflict_id("knw_b", "knw_a"));
        assert_ne!(conflict_id("knw_a", "knw_b"), conflict_id("knw_a", "knw_c"));
        assert!(conflict_id("x", "y").starts_with(CONFLICT_ID_PREFIX));
    }

    #[test]
    fn revision_hash_sees_every_field() {
        let base = revision_hash(&[("text", "x"), ("enabled", "true")]);
        assert!(base.starts_with(HASH_PREFIX));
        assert_eq!(base.len(), HASH_PREFIX.len() + 64);
        assert_eq!(base, revision_hash(&[("text", "x"), ("enabled", "true")]));
        assert_ne!(base, revision_hash(&[("text", "x"), ("enabled", "false")]));
        assert_ne!(base, revision_hash(&[("text", "x")]));
        assert_ne!(revision_hash(&[("a", "bc")]), revision_hash(&[("ab", "c")]));
    }

    #[test]
    fn content_hash_ignores_list_order_and_itself() {
        let one = record();
        let mut two = record();
        two.source_ids.reverse();
        two.source_revisions.reverse();
        two.quality_flags.reverse();
        two.content_hash = "blake3:anything".into();
        assert_eq!(content_hash(&one), content_hash(&two));

        let canonical = canonical_record(&one);
        assert_eq!(canonical.source_ids, vec!["memory:a", "memory:b"]);
        assert_eq!(canonical.source_revisions, vec!["blake3:1", "blake3:2"]);
        assert_eq!(
            canonical.quality_flags,
            vec![QualityFlag::TooShort, QualityFlag::InstructionLike]
        );
    }

    #[test]
    fn content_hash_changes_with_the_record() {
        let base = content_hash(&record());
        let mut changed = record();
        changed.statement = None;
        assert_ne!(base, content_hash(&changed));
        let mut changed = record();
        changed.status = KnowledgeStatus::Stale;
        assert_ne!(base, content_hash(&changed));
        let mut changed = record();
        changed.access.owner_only = Some("ann".into());
        assert_ne!(base, content_hash(&changed));
        let mut changed = record();
        changed.source_revisions[0] = "blake3:3".into();
        assert_ne!(base, content_hash(&changed));
    }

    #[test]
    fn jaccard_similarity() {
        let a = tokens("Use runtime sqlx queries, not macros");
        assert!(a.contains("sqlx"));
        assert!(!a.contains(","));
        assert_eq!(jaccard(&a, &a), 1.0);
        assert_eq!(jaccard(&BTreeSet::new(), &BTreeSet::new()), 0.0);
        let b = tokens("totally different words");
        assert_eq!(jaccard(&a, &b), 0.0);
        // 4 shared of 5 distinct tokens.
        let close = statement_similarity("a b c d", "a b c d e");
        assert!((close - 0.8).abs() < 1e-9);
        assert!(is_near_duplicate("a b c d", "A b c d e"));
        assert!(!is_near_duplicate("a b c", "a b c d e"));
    }
}

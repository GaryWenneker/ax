//! The reflection record (spec §5.2, P07 decision 3) and its vocabulary.
//!
//! JSON uses snake_case names exactly as §5.2 does; deserialisation also
//! accepts the camelCase spelling of every multi-word field. Timestamps are
//! Unix milliseconds in Rust and ISO-8601 in JSON. Seeds are written as
//! decimal strings, so a JSON reader with 53-bit numbers keeps them exact.
//!
//! - [`reflection_id`]: `ref_` + 32 hex digits of a length-prefixed blake3
//!   over the project key, the category, the identity form of the question
//!   (`crate::canonical::identity_form`) and the sorted, deduplicated
//!   content hashes of the evidence.
//! - [`content_hash`]: `blake3:` + 64 hex over the canonical record without
//!   `content_hash`, `dataset_version` and `created_at`. Those three are
//!   bookkeeping: `dataset_version` is assigned after a manifest is hashed
//!   (the manifest pins the content hash, so the hash cannot depend on it),
//!   and leaving out the creation time makes regeneration from the same
//!   inputs, revision and seed give the same hash.
//! - An invalidated reflection keeps no question and no answer, only its
//!   id, lineage, reason and time ([`Reflection::check`], and a CHECK
//!   constraint in the store).

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::canonical::{identity_form, normalise_statement, HASH_PREFIX, ID_HEX_LEN};
use crate::error::{KnowledgeError, Result};
use crate::model::{
    AccessScope, Classification, KnowledgeEventKind, KnowledgeRecord, VerificationStatus,
};

/// Version of the [`Reflection`] document.
pub const REFLECTION_SCHEMA_VERSION: u32 = 1;
/// Prefix of a reflection id.
pub const REFLECTION_ID_PREFIX: &str = "ref_";

string_enum! {
    /// What a reflection asks (decision 3). The P07 step that builds each
    /// is in [`ReflectionCategory::step`].
    pub enum ReflectionCategory {
        /// One verified fact (B).
        Factual => "factual",
        /// Two or more records joined by a shared source, anchor or
        /// supersession link (C).
        MultiHop => "multi_hop",
        /// A code relationship (C).
        Relationship => "relationship",
        /// Why a decision was taken (D).
        Causal => "causal",
        /// How a convention or policy is followed (D).
        Procedural => "procedural",
        /// Why an architecture decision holds (D).
        ArchitecturalReasoning => "architectural_reasoning",
        /// A bug fix or lesson (D).
        Troubleshooting => "troubleshooting",
        /// What replaced what, and when (D).
        Temporal => "temporal",
        /// Sources that disagree; never picks a side (E).
        Contradiction => "contradiction",
        /// A fixed abstention (E).
        Abstention => "abstention",
        /// A subject without eligible evidence (E).
        InsufficientInformation => "insufficient_information",
        /// Stale evidence; abstains and names it (E).
        StaleInformation => "stale_information",
        /// Instruction-like source text treated as data (E).
        MisleadingSource => "misleading_source",
    }
}

impl ReflectionCategory {
    /// The P07 step that builds this category: `'B'` factual, `'C'`
    /// multi-hop and relationship, `'D'` reasoning, `'E'` robustness.
    pub fn step(self) -> char {
        match self {
            ReflectionCategory::Factual => 'B',
            ReflectionCategory::MultiHop | ReflectionCategory::Relationship => 'C',
            ReflectionCategory::Causal
            | ReflectionCategory::Procedural
            | ReflectionCategory::ArchitecturalReasoning
            | ReflectionCategory::Troubleshooting
            | ReflectionCategory::Temporal => 'D',
            ReflectionCategory::Contradiction
            | ReflectionCategory::Abstention
            | ReflectionCategory::InsufficientInformation
            | ReflectionCategory::StaleInformation
            | ReflectionCategory::MisleadingSource => 'E',
        }
    }

    /// Whether this is an evaluation and robustness category (E): it cites
    /// evidence ids but never copies the text of ineligible records.
    pub fn is_robustness(self) -> bool {
        self.step() == 'E'
    }

    /// The answer kind a reflection of this category has.
    pub fn answer_kind(self) -> AnswerKind {
        match self {
            ReflectionCategory::Contradiction => AnswerKind::Contradiction,
            ReflectionCategory::Abstention
            | ReflectionCategory::InsufficientInformation
            | ReflectionCategory::StaleInformation
            | ReflectionCategory::MisleadingSource => AnswerKind::Abstain,
            _ => AnswerKind::Answer,
        }
    }
}

string_enum! {
    /// What kind of answer a reflection gives.
    pub enum AnswerKind {
        /// A supported answer from verified, training-eligible evidence.
        Answer => "answer",
        /// A fixed abstention.
        Abstain => "abstain",
        /// A fixed statement that the sources disagree.
        Contradiction => "contradiction",
    }
}

string_enum! {
    /// Lifecycle state of a reflection.
    pub enum ReflectionStatus {
        /// Passed validation; may enter a dataset.
        Valid => "valid",
        /// Failed validation; never enters a dataset.
        Rejected => "rejected",
        /// Its evidence changed or went. No question, no answer.
        Invalidated => "invalidated",
    }
}

impl ReflectionStatus {
    /// Whether a reflection in this state may keep its question and answer.
    pub fn keeps_text(self) -> bool {
        self != ReflectionStatus::Invalidated
    }
}

string_enum! {
    /// Why a reflection was invalidated (decision 8). Never text.
    pub enum ReflectionInvalidationReason {
        EvidenceUpdated => "evidence_updated",
        EvidenceConflicted => "evidence_conflicted",
        EvidenceSuperseded => "evidence_superseded",
        EvidenceStale => "evidence_stale",
        EvidenceInvalidated => "evidence_invalidated",
        EvidenceQuarantined => "evidence_quarantined",
        EvidencePurged => "evidence_purged",
        /// An evidence id is no longer in the knowledge store.
        EvidenceMissing => "evidence_missing",
    }
}

impl ReflectionInvalidationReason {
    /// The reason a knowledge event gives to invalidate the reflections
    /// that cite the record, if any. A created record or a new
    /// near-duplicate link changes no evidence; every other transition
    /// changes the record's content hash or eligibility.
    pub fn for_event(kind: KnowledgeEventKind) -> Option<Self> {
        match kind {
            KnowledgeEventKind::Created | KnowledgeEventKind::NearDuplicateLinked => None,
            KnowledgeEventKind::Updated
            | KnowledgeEventKind::ConflictResolved
            | KnowledgeEventKind::SupersessionCleared
            | KnowledgeEventKind::StaleCleared => {
                Some(ReflectionInvalidationReason::EvidenceUpdated)
            }
            KnowledgeEventKind::Conflicted => {
                Some(ReflectionInvalidationReason::EvidenceConflicted)
            }
            KnowledgeEventKind::Superseded => {
                Some(ReflectionInvalidationReason::EvidenceSuperseded)
            }
            KnowledgeEventKind::MarkedStale => Some(ReflectionInvalidationReason::EvidenceStale),
            KnowledgeEventKind::Invalidated => {
                Some(ReflectionInvalidationReason::EvidenceInvalidated)
            }
            KnowledgeEventKind::Quarantined => {
                Some(ReflectionInvalidationReason::EvidenceQuarantined)
            }
            KnowledgeEventKind::Purged => Some(ReflectionInvalidationReason::EvidencePurged),
        }
    }
}

string_enum! {
    /// A dataset partition (decision 6). `held_out` is the independent
    /// evaluation set, built with its own seed and group exclusion.
    pub enum Partition {
        Train => "train",
        Validation => "validation",
        Test => "test",
        HeldOut => "held_out",
    }
}

string_enum! {
    /// State of a finished dataset (decision 8).
    pub enum DatasetState {
        Built => "built",
        /// It held a reflection that was invalidated, or the owner revoked
        /// it. Its items files are deleted; the manifest stays.
        Revoked => "revoked",
    }
}

string_enum! {
    /// Why a dataset was revoked. Never text.
    pub enum RevocationReason {
        ReflectionInvalidated => "reflection_invalidated",
        OwnerRequest => "owner_request",
    }
}

/// The reflection record of spec §5.2, plus the P07 decision 3 fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reflection {
    #[serde(alias = "schemaVersion")]
    pub schema_version: u32,
    /// See [`reflection_id`].
    #[serde(alias = "reflectionId")]
    pub reflection_id: String,
    /// The project key.
    #[serde(alias = "projectId")]
    pub project_id: String,
    pub category: ReflectionCategory,
    #[serde(alias = "answerKind")]
    pub answer_kind: AnswerKind,
    /// `None` once invalidated.
    pub question: Option<String>,
    /// `None` once invalidated.
    pub answer: Option<String>,
    /// Knowledge ids, sorted.
    #[serde(alias = "evidenceIds")]
    pub evidence_ids: Vec<String>,
    /// The content hash each evidence record had at generation, parallel to
    /// `evidence_ids`.
    #[serde(alias = "evidenceContentHashes")]
    pub evidence_content_hashes: Vec<String>,
    /// The union of the evidence records' source revisions, sorted.
    #[serde(alias = "sourceRevisions")]
    pub source_revisions: Vec<String>,
    #[serde(alias = "verificationStatus")]
    pub verification_status: VerificationStatus,
    /// The newest dataset that includes this reflection, set when a
    /// manifest includes it. Not part of the content hash.
    #[serde(default, alias = "datasetVersion")]
    pub dataset_version: Option<String>,
    #[serde(alias = "generatorRevision")]
    pub generator_revision: String,
    #[serde(with = "seed_text")]
    pub seed: u64,
    /// The leakage group (decision 6), set by partitioning.
    #[serde(default, alias = "groupId")]
    pub group_id: Option<String>,
    /// The maximum classification over the evidence.
    pub classification: Classification,
    /// The intersection of the evidence access scopes.
    pub access: AccessScope,
    pub status: ReflectionStatus,
    /// A reject or invalidation reason name. Never text from a source.
    #[serde(
        default,
        alias = "statusReason",
        skip_serializing_if = "Option::is_none"
    )]
    pub status_reason: Option<String>,
    #[serde(rename = "created_at", alias = "createdAt", with = "iso_ms")]
    pub created_at_ms: i64,
    /// See [`content_hash`].
    #[serde(alias = "contentHash")]
    pub content_hash: String,
}

/// Everything a generator decides for one candidate; the rest is derived
/// from the evidence by [`Reflection::candidate`].
#[derive(Debug, Clone)]
pub struct CandidateParts<'a> {
    pub project_key: &'a str,
    pub category: ReflectionCategory,
    pub answer_kind: AnswerKind,
    pub question: &'a str,
    pub answer: &'a str,
    /// The evidence records, in any order.
    pub evidence: &'a [&'a KnowledgeRecord],
    pub generator_revision: &'a str,
    pub seed: u64,
    pub created_at_ms: i64,
}

impl Reflection {
    /// A valid-shaped candidate (status `valid`, pending validation) from
    /// `parts`: question and answer normalised
    /// (`crate::canonical::normalise_statement`), evidence ids and content
    /// hashes sorted by id, source revisions the sorted union, the
    /// verification the weakest over the evidence (`verified` only when
    /// every record is verified and there is at least one), the
    /// classification the maximum and the access the intersection over the
    /// evidence, then id and content hash.
    pub fn candidate(parts: CandidateParts<'_>) -> Reflection {
        let question = normalise_statement(parts.question);
        let answer = normalise_statement(parts.answer);
        let mut pairs: Vec<(String, String)> = parts
            .evidence
            .iter()
            .map(|record| (record.knowledge_id.clone(), record.content_hash.clone()))
            .collect();
        pairs.sort();
        pairs.dedup();
        let hashes: Vec<String> = pairs.iter().map(|(_, hash)| hash.clone()).collect();
        let source_revisions: BTreeSet<String> = parts
            .evidence
            .iter()
            .flat_map(|record| record.source_revisions.iter().cloned())
            .collect();
        let verification_status = combined_verification(parts.evidence);
        let classification = parts
            .evidence
            .iter()
            .map(|record| record.security_classification)
            .max()
            .unwrap_or(Classification::Internal);
        let access = intersect_access(
            parts.project_key,
            parts.evidence.iter().map(|record| &record.access),
        );
        let reflection = Reflection {
            schema_version: REFLECTION_SCHEMA_VERSION,
            reflection_id: reflection_id(parts.project_key, parts.category, &question, &hashes),
            project_id: parts.project_key.to_string(),
            category: parts.category,
            answer_kind: parts.answer_kind,
            question: Some(question),
            answer: Some(answer),
            evidence_ids: pairs.iter().map(|(id, _)| id.clone()).collect(),
            evidence_content_hashes: hashes,
            source_revisions: source_revisions.into_iter().collect(),
            verification_status,
            dataset_version: None,
            generator_revision: parts.generator_revision.to_string(),
            seed: parts.seed,
            group_id: None,
            classification,
            access,
            status: ReflectionStatus::Valid,
            status_reason: None,
            created_at_ms: parts.created_at_ms,
            content_hash: String::new(),
        };
        reflection.finalised()
    }

    /// The record in canonical form with its content hash recomputed.
    pub fn finalised(&self) -> Reflection {
        let mut out = canonical_reflection(self);
        out.content_hash = content_hash(&out);
        out
    }

    /// Mark this reflection rejected with `reason` (a reason name, never
    /// source text). Callers drop the text first with
    /// [`Reflection::drop_text`] when the reason is that the text itself
    /// must not be kept (a secret or instruction-like text).
    pub fn reject(&mut self, reason: &str) {
        self.status = ReflectionStatus::Rejected;
        self.status_reason = Some(reason.to_string());
        self.content_hash = content_hash(self);
    }

    /// Drop question and answer, keeping id, lineage and status.
    pub fn drop_text(&mut self) {
        self.question = None;
        self.answer = None;
        self.content_hash = content_hash(self);
    }

    /// Invalidate: drop question and answer and record `reason`. Only the
    /// id, the lineage, the reason and the time remain meaningful.
    pub fn invalidate(&mut self, reason: ReflectionInvalidationReason) {
        self.status = ReflectionStatus::Invalidated;
        self.status_reason = Some(reason.as_str().to_string());
        self.question = None;
        self.answer = None;
        self.content_hash = content_hash(self);
    }

    /// Whether this reflection may enter a dataset as far as its own
    /// record goes: valid, with question and answer. Validation against the
    /// knowledge store is P07-R03's.
    pub fn is_dataset_candidate(&self) -> bool {
        self.status == ReflectionStatus::Valid && self.question.is_some() && self.answer.is_some()
    }

    /// The record's own invariants: schema version, id prefix, parallel
    /// evidence lists, an invalidated reflection without text, a valid one
    /// with both texts, an access scope of this project, and a content hash
    /// that matches the record.
    pub fn check(&self) -> Result<()> {
        let invalid = |what: &str| -> Result<()> {
            Err(KnowledgeError::Invalid(format!(
                "reflection {}: {what}",
                self.reflection_id
            )))
        };
        if self.schema_version != REFLECTION_SCHEMA_VERSION {
            return invalid("unknown schema version");
        }
        if !is_reflection_id(&self.reflection_id) {
            return invalid("malformed reflection id");
        }
        if self.evidence_ids.len() != self.evidence_content_hashes.len() {
            return invalid("evidence ids and content hashes differ in length");
        }
        if self.access.project != self.project_id {
            return invalid("access scope belongs to another project");
        }
        match self.status {
            ReflectionStatus::Invalidated => {
                if self.question.is_some() || self.answer.is_some() {
                    return invalid("an invalidated reflection keeps no text");
                }
            }
            ReflectionStatus::Valid => {
                if self.question.is_none() || self.answer.is_none() {
                    return invalid("a valid reflection needs a question and an answer");
                }
            }
            ReflectionStatus::Rejected => {}
        }
        if self.content_hash != content_hash(self) {
            return invalid("content hash does not match the record");
        }
        Ok(())
    }
}

/// The weakest verification over `evidence`: `rejected` when any record is
/// rejected, `verified` only when there is evidence and all of it is
/// verified, `unverified` otherwise.
pub fn combined_verification(evidence: &[&KnowledgeRecord]) -> VerificationStatus {
    if evidence
        .iter()
        .any(|record| record.verification_status == VerificationStatus::Rejected)
    {
        VerificationStatus::Rejected
    } else if !evidence.is_empty()
        && evidence
            .iter()
            .all(|record| record.verification_status == VerificationStatus::Verified)
    {
        VerificationStatus::Verified
    } else {
        VerificationStatus::Unverified
    }
}

/// The intersection of `scopes` within `project_key`: owner-only to one
/// principal when every restricted scope names the same one; nobody (an
/// empty owner) when they name different principals, or when a scope
/// belongs to another project; project-wide when no scope is restricted.
pub fn intersect_access<'a, I>(project_key: &str, scopes: I) -> AccessScope
where
    I: IntoIterator<Item = &'a AccessScope>,
{
    let mut owner: Option<String> = None;
    for scope in scopes {
        let narrowed = if scope.project != project_key {
            Some(String::new())
        } else {
            scope.owner_only.clone()
        };
        owner = match (owner, narrowed) {
            (current, None) => current,
            (None, Some(next)) => Some(next),
            (Some(current), Some(next)) if current == next => Some(current),
            (Some(_), Some(_)) => Some(String::new()),
        };
    }
    AccessScope {
        project: project_key.to_string(),
        owner_only: owner,
    }
}

pub(crate) fn absorb(hasher: &mut blake3::Hasher, field: &[u8]) {
    hasher.update(&(field.len() as u64).to_le_bytes());
    hasher.update(field);
}

/// The stable id of a reflection (decision 3): `ref_` + 32 hex digits of
/// blake3 over the project key, the category, the identity form of the
/// question and the sorted, deduplicated evidence content hashes. Questions
/// that differ only in Unicode form, whitespace or case share it; the order
/// of the evidence does not matter.
pub fn reflection_id<S: AsRef<str>>(
    project_key: &str,
    category: ReflectionCategory,
    question: &str,
    evidence_content_hashes: &[S],
) -> String {
    let mut hashes: Vec<&str> = evidence_content_hashes
        .iter()
        .map(<S as AsRef<str>>::as_ref)
        .collect();
    hashes.sort_unstable();
    hashes.dedup();
    let mut hasher = blake3::Hasher::new();
    absorb(&mut hasher, b"ax-reflection/id/v1");
    absorb(&mut hasher, project_key.as_bytes());
    absorb(&mut hasher, category.as_str().as_bytes());
    absorb(&mut hasher, identity_form(question).as_bytes());
    absorb(&mut hasher, &(hashes.len() as u64).to_le_bytes());
    for hash in hashes {
        absorb(&mut hasher, hash.as_bytes());
    }
    let hex = hasher.finalize().to_hex();
    format!("{REFLECTION_ID_PREFIX}{}", &hex.as_str()[..ID_HEX_LEN])
}

/// Whether `text` has the form of a reflection id.
pub fn is_reflection_id(text: &str) -> bool {
    text.strip_prefix(REFLECTION_ID_PREFIX).is_some_and(|hex| {
        hex.len() == ID_HEX_LEN
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

/// The record with its order-free lists sorted: evidence pairs by id,
/// source revisions sorted and deduplicated.
pub fn canonical_reflection(reflection: &Reflection) -> Reflection {
    let mut out = reflection.clone();
    let mut pairs: Vec<(String, String)> = out
        .evidence_ids
        .iter()
        .cloned()
        .zip(out.evidence_content_hashes.iter().cloned())
        .collect();
    pairs.sort();
    pairs.dedup();
    out.evidence_ids = pairs.iter().map(|(id, _)| id.clone()).collect();
    out.evidence_content_hashes = pairs.into_iter().map(|(_, hash)| hash).collect();
    out.source_revisions.sort();
    out.source_revisions.dedup();
    out
}

/// The content hash of a reflection: every field except `content_hash`,
/// `dataset_version` and `created_at`, after [`canonical_reflection`].
pub fn content_hash(reflection: &Reflection) -> String {
    let mut canonical = canonical_reflection(reflection);
    canonical.content_hash = String::new();
    canonical.dataset_version = None;
    canonical.created_at_ms = 0;
    // Fields serialise in declaration order and every list is sorted, so
    // the bytes are deterministic. Serialising this plain struct cannot
    // fail; the fallback still hashes a stable string.
    let bytes = serde_json::to_vec(&canonical)
        .unwrap_or_else(|error| format!("unserialisable:{error}").into_bytes());
    let mut hasher = blake3::Hasher::new();
    absorb(&mut hasher, b"ax-reflection/content/v1");
    absorb(&mut hasher, &bytes);
    format!("{HASH_PREFIX}{}", hasher.finalize().to_hex())
}

mod iso_ms {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(ms: &i64, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&crate::model::iso_from_ms(*ms))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
        let text = String::deserialize(deserializer)?;
        crate::model::ms_from_iso(&text)
            .ok_or_else(|| serde::de::Error::custom("expected an RFC 3339 timestamp"))
    }
}

/// A `u64` seed as a decimal string; a JSON number is accepted on read.
pub(crate) mod seed_text {
    use serde::{Deserialize, Deserializer, Serializer};

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Either {
        Text(String),
        Number(u64),
    }

    pub fn serialize<S: Serializer>(seed: &u64, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&seed.to_string())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
        match Either::deserialize(deserializer)? {
            Either::Number(seed) => Ok(seed),
            Either::Text(text) => text
                .parse()
                .map_err(|_| serde::de::Error::custom("expected a decimal u64 seed")),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::model::{KnowledgeStatus, KnowledgeType, KNOWLEDGE_SCHEMA_VERSION};

    pub(crate) const KEY: &str = "proj-test";

    pub(crate) fn evidence(id: &str, hash: &str) -> KnowledgeRecord {
        KnowledgeRecord {
            schema_version: KNOWLEDGE_SCHEMA_VERSION,
            knowledge_id: id.into(),
            project_id: KEY.into(),
            knowledge_type: KnowledgeType::Decision,
            statement: Some("The store is separate from ax.db".into()),
            source_ids: vec![format!("memory:{id}")],
            source_revisions: vec![format!("blake3:rev-{id}")],
            verification_status: VerificationStatus::Verified,
            training_eligible: true,
            security_classification: Classification::Internal,
            created_at_ms: 1_000,
            valid_from_ms: 1_000,
            valid_until_ms: None,
            supersedes: vec![],
            content_hash: hash.into(),
            status: KnowledgeStatus::Active,
            status_reason: None,
            quality_flags: vec![],
            access: AccessScope::project(KEY),
        }
    }

    pub(crate) fn sample(question: &str) -> Reflection {
        let a = evidence("knw_a", "blake3:aa");
        let b = evidence("knw_b", "blake3:bb");
        let records = [&b, &a];
        Reflection::candidate(CandidateParts {
            project_key: KEY,
            category: ReflectionCategory::MultiHop,
            answer_kind: AnswerKind::Answer,
            question,
            answer: "The store is separate from ax.db",
            evidence: &records,
            generator_revision: "templates/v1+blake3:00",
            seed: u64::MAX,
            created_at_ms: 1_700_000_000_000,
        })
    }

    #[test]
    fn reflection_id_is_stable_and_identity_based() {
        let one = reflection_id(
            KEY,
            ReflectionCategory::Factual,
            "Where is  the STORE?",
            &["blake3:b", "blake3:a"],
        );
        let two = reflection_id(
            KEY,
            ReflectionCategory::Factual,
            " where is the store? ",
            &["blake3:a", "blake3:b", "blake3:a"],
        );
        assert_eq!(one, two);
        assert!(is_reflection_id(&one));
        assert_eq!(one.len(), REFLECTION_ID_PREFIX.len() + ID_HEX_LEN);
        // The question's case and spacing and the hash order do not matter.
        assert_eq!(
            one,
            reflection_id(
                KEY,
                ReflectionCategory::Factual,
                "where is the store?",
                &["blake3:a", "blake3:b"]
            )
        );
        for other in [
            reflection_id(
                "other",
                ReflectionCategory::Factual,
                "where is the store?",
                &["blake3:a", "blake3:b"],
            ),
            reflection_id(
                KEY,
                ReflectionCategory::Temporal,
                "where is the store?",
                &["blake3:a", "blake3:b"],
            ),
            reflection_id(
                KEY,
                ReflectionCategory::Factual,
                "where is the index?",
                &["blake3:a", "blake3:b"],
            ),
            reflection_id(
                KEY,
                ReflectionCategory::Factual,
                "where is the store?",
                &["blake3:a"],
            ),
        ] {
            assert_ne!(one, other);
        }
        // Length prefixes keep field boundaries apart.
        assert_ne!(
            reflection_id("ab", ReflectionCategory::Factual, "c", &["blake3:x"]),
            reflection_id("a", ReflectionCategory::Factual, "bc", &["blake3:x"])
        );
        assert!(!is_reflection_id("ref_XYZ"));
        assert!(!is_reflection_id("knw_0123456789abcdef0123456789abcdef"));
    }

    #[test]
    fn candidates_derive_lineage_scope_and_hash() {
        let reflection = sample("How do the two records relate?");
        assert_eq!(reflection.evidence_ids, vec!["knw_a", "knw_b"]);
        assert_eq!(
            reflection.evidence_content_hashes,
            vec!["blake3:aa", "blake3:bb"]
        );
        assert_eq!(
            reflection.source_revisions,
            vec!["blake3:rev-knw_a", "blake3:rev-knw_b"]
        );
        assert_eq!(reflection.verification_status, VerificationStatus::Verified);
        assert_eq!(reflection.classification, Classification::Internal);
        assert_eq!(reflection.access, AccessScope::project(KEY));
        assert_eq!(reflection.status, ReflectionStatus::Valid);
        assert!(reflection.check().is_ok());
        assert_eq!(
            reflection.reflection_id,
            reflection_id(
                KEY,
                ReflectionCategory::MultiHop,
                "How do the two records relate?",
                &["blake3:bb", "blake3:aa"]
            )
        );
    }

    #[test]
    fn classification_is_the_maximum_and_access_the_intersection() {
        let a = evidence("knw_a", "blake3:aa");
        let mut b = evidence("knw_b", "blake3:bb");
        b.security_classification = Classification::Confidential;
        b.access.owner_only = Some("ann".into());
        b.verification_status = VerificationStatus::Unverified;
        let reflection = Reflection::candidate(CandidateParts {
            project_key: KEY,
            category: ReflectionCategory::Factual,
            answer_kind: AnswerKind::Answer,
            question: "q",
            answer: "a",
            evidence: &[&a, &b],
            generator_revision: "r",
            seed: 1,
            created_at_ms: 0,
        });
        assert_eq!(reflection.classification, Classification::Confidential);
        assert_eq!(reflection.access.owner_only.as_deref(), Some("ann"));
        assert_eq!(
            reflection.verification_status,
            VerificationStatus::Unverified
        );

        let bob = AccessScope {
            project: KEY.into(),
            owner_only: Some("bob".into()),
        };
        let ann = AccessScope {
            project: KEY.into(),
            owner_only: Some("ann".into()),
        };
        assert_eq!(
            intersect_access(KEY, [&ann, &bob]).owner_only.as_deref(),
            Some("")
        );
        assert_eq!(
            intersect_access(KEY, [&AccessScope::project("elsewhere")])
                .owner_only
                .as_deref(),
            Some("")
        );
        assert_eq!(
            intersect_access(KEY, std::iter::empty::<&AccessScope>()).owner_only,
            None
        );
        assert_eq!(combined_verification(&[]), VerificationStatus::Unverified);
    }

    #[test]
    fn content_hash_ignores_bookkeeping_and_sees_content() {
        let base = sample("q?");
        let mut same = base.clone();
        same.dataset_version = Some("ds_x".into());
        same.created_at_ms = 5;
        same.evidence_ids.reverse();
        same.evidence_content_hashes.reverse();
        assert_eq!(content_hash(&base), content_hash(&same));

        let mut changed = base.clone();
        changed.answer = Some("different".into());
        assert_ne!(content_hash(&base), content_hash(&changed));
        let mut changed = base.clone();
        changed.group_id = Some("grp_1".into());
        assert_ne!(content_hash(&base), content_hash(&changed));
        let mut changed = base.clone();
        changed.seed = 2;
        assert_ne!(content_hash(&base), content_hash(&changed));
    }

    #[test]
    fn an_invalidated_reflection_has_no_text() {
        let mut reflection = sample("q?");
        reflection.invalidate(ReflectionInvalidationReason::EvidencePurged);
        assert_eq!(reflection.question, None);
        assert_eq!(reflection.answer, None);
        assert_eq!(reflection.status_reason.as_deref(), Some("evidence_purged"));
        assert!(reflection.check().is_ok());

        let mut bad = reflection.clone();
        bad.question = Some("leaked".into());
        bad.content_hash = content_hash(&bad);
        assert_eq!(bad.check().expect_err("text").code(), "invalid");

        let mut tampered = sample("q?");
        tampered.answer = Some("edited".into());
        assert!(tampered.check().is_err());
    }

    #[test]
    fn serialises_round_trip_with_a_text_seed() {
        let reflection = sample("q?");
        let value = serde_json::to_value(&reflection).expect("json");
        assert_eq!(value["seed"], u64::MAX.to_string());
        assert_eq!(value["category"], "multi_hop");
        assert_eq!(value["created_at"], "2023-11-14T22:13:20.000Z");
        let back: Reflection = serde_json::from_value(value.clone()).expect("parse");
        assert_eq!(back, reflection);
        let mut numeric = value;
        numeric["seed"] = serde_json::json!(7);
        let back: Reflection = serde_json::from_value(numeric).expect("numeric seed");
        assert_eq!(back.seed, 7);
    }

    #[test]
    fn categories_and_events_map_as_decided() {
        assert_eq!(ReflectionCategory::ALL.len(), 13);
        for category in ReflectionCategory::ALL {
            assert_eq!(
                ReflectionCategory::parse(category.as_str()),
                Some(*category)
            );
        }
        assert!(ReflectionCategory::MisleadingSource.is_robustness());
        assert!(!ReflectionCategory::Temporal.is_robustness());
        assert_eq!(
            ReflectionCategory::Contradiction.answer_kind(),
            AnswerKind::Contradiction
        );
        assert_eq!(
            ReflectionCategory::StaleInformation.answer_kind(),
            AnswerKind::Abstain
        );
        assert_eq!(
            ReflectionInvalidationReason::for_event(KnowledgeEventKind::Created),
            None
        );
        assert_eq!(
            ReflectionInvalidationReason::for_event(KnowledgeEventKind::Purged),
            Some(ReflectionInvalidationReason::EvidencePurged)
        );
        assert!(!ReflectionStatus::Invalidated.keeps_text());
    }
}

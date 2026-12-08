//! From a [`SourceRecord`] to a candidate [`KnowledgeRecord`] (P06.B, P06.C,
//! decisions 5, 7 and 8).
//!
//! - **Withdrawals.** A disabled, rejected or revoked (replica lease ended,
//!   `source_revoked`) source, or one whose statement is empty, produces no
//!   record. Records it supported lose it from their
//!   lineage ([`super::invalidate`]).
//! - **Identity.** The statement is normalised
//!   ([`crate::canonical::normalise_statement`]) and the knowledge id is
//!   [`crate::canonical::knowledge_id`] over project, type and statement, so
//!   the same statement from several sources is one record whose lineage
//!   lists every source.
//! - **Support.** What a source contributes ([`Support`]): verification,
//!   classification ([`Classification::for_tags`], `Internal` by default,
//!   `Confidential` for private sources), access (the intersection of the
//!   sources' scopes, [`AccessScope::intersect`]), training permission,
//!   instruction-likeness, anchor staleness and `valid_from` (the source's
//!   creation time, its update time when it has none). Supports merge to
//!   the most restrictive value of each.
//! - **Secrets.** A statement that holds a secret makes a quarantined record
//!   without text ([`super::secrets`]). Its id is
//!   [`crate::canonical::quarantined_knowledge_id`] over project, type and
//!   the source's qualified id, never over the statement, so no stored id is
//!   a hash of the secret and one quarantined record holds one source. When
//!   the source is later edited without the secret it states a statement id
//!   instead, and the quarantined record loses it (`source_missing`).

use crate::canonical::{knowledge_id, normalise_statement, quarantined_knowledge_id};
use crate::model::{
    is_private_tag, AccessScope, Classification, InvalidationReason, KnowledgeRecord,
    KnowledgeStatus, KnowledgeType, QualityFlag, QuarantineReason, VerificationStatus,
    KNOWLEDGE_SCHEMA_VERSION,
};
use crate::sources::{Authority, SourceRecord};

use super::{classify, secrets};

/// A record the engine is about to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub knowledge_id: String,
    pub knowledge_type: KnowledgeType,
    /// The normalised statement. Never stored when `quarantine` is set.
    pub statement: String,
    pub quarantine: Option<QuarantineReason>,
}

/// What a source means for the knowledge store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Extraction {
    /// The source states something: write or merge this candidate.
    Record(Candidate),
    /// The source supports nothing any more: detach it from every record
    /// (with `reason`) and count it as skipped (with `skip`).
    Withdraw {
        reason: InvalidationReason,
        skip: &'static str,
    },
}

/// The candidate for `source` in `project_key`.
pub fn extract(project_key: &str, source: &SourceRecord) -> Extraction {
    // P14 decision 5: a replica-origin source past its lease supports
    // nothing, whatever else it states.
    if source.authority == Authority::Revoked {
        return Extraction::Withdraw {
            reason: InvalidationReason::SourceRevoked,
            skip: "revoked",
        };
    }
    if !source.enabled {
        return Extraction::Withdraw {
            reason: InvalidationReason::SourceDisabled,
            skip: "disabled",
        };
    }
    if source.authority == Authority::Rejected {
        return Extraction::Withdraw {
            reason: InvalidationReason::SourceRejected,
            skip: "rejected",
        };
    }
    let statement = normalise_statement(&source.statement);
    if statement.is_empty() {
        return Extraction::Withdraw {
            reason: InvalidationReason::SourceMissing,
            skip: "empty_statement",
        };
    }
    // The raw text keeps line structure (PEM blocks); the normalised text
    // is what would be stored.
    let quarantine = secrets::scan(&source.statement).or_else(|| secrets::scan(&statement));
    let knowledge_id = match quarantine {
        Some(_) => quarantined_knowledge_id(
            project_key,
            source.knowledge_type,
            &[source.source_ref().qualified()],
        ),
        None => knowledge_id(project_key, source.knowledge_type, &statement),
    };
    Extraction::Record(Candidate {
        knowledge_id,
        knowledge_type: source.knowledge_type,
        statement,
        quarantine,
    })
}

/// What the sources of a record allow, merged to the most restrictive value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Support {
    pub verification: VerificationStatus,
    pub classification: Classification,
    /// [`AccessScope::owner_only`] of the record.
    pub access_owner: Option<String>,
    /// Every source permits training.
    pub training_permitted: bool,
    pub instruction_like: bool,
    pub anchors_stale: bool,
    pub valid_from_ms: i64,
}

impl Support {
    /// The support of one source.
    pub fn of(source: &SourceRecord) -> Self {
        let private = source.scope.private || source.tags.iter().any(|tag| is_private_tag(tag));
        let owner = source.scope.owner.as_deref().or(source.author.as_deref());
        let access_owner = AccessScope::intersect(String::new(), [(private, owner)]).owner_only;
        let mut classification = Classification::for_tags(&source.tags);
        if private && classification < Classification::Confidential {
            classification = Classification::Confidential;
        }
        Self {
            verification: classify::verification_of(source),
            classification,
            access_owner,
            training_permitted: source.scope.training_permitted && !private,
            instruction_like: source.instruction_like
                || classify::instruction_like(&source.statement),
            anchors_stale: source.anchors_stale,
            valid_from_ms: if source.created_at_ms > 0 {
                source.created_at_ms
            } else {
                source.updated_at_ms
            },
        }
    }

    /// A conservative reconstruction from a stored record: exact for every
    /// field but `training_permitted`, which is taken as permitted only when
    /// the record was eligible. Used when a source is added to a record
    /// whose other sources are not at hand; it can only make the result
    /// stricter, and the refresh pass of the run recomputes it exactly.
    pub fn from_record(record: &KnowledgeRecord) -> Self {
        Self {
            verification: record.verification_status,
            classification: record.security_classification,
            access_owner: record.access.owner_only.clone(),
            training_permitted: record.training_eligible,
            instruction_like: record.quality_flags.contains(&QualityFlag::InstructionLike),
            anchors_stale: record.status == KnowledgeStatus::Stale,
            valid_from_ms: record.valid_from_ms,
        }
    }

    /// The support of a record with both sets of sources.
    pub fn merge(self, other: &Support) -> Support {
        let owners = [self.access_owner.as_deref(), other.access_owner.as_deref()];
        let access_owner = AccessScope::intersect(
            String::new(),
            owners
                .into_iter()
                .flatten()
                .map(|owner| (true, Some(owner))),
        )
        .owner_only;
        Support {
            verification: classify::combine(self.verification, other.verification),
            classification: self.classification.max(other.classification),
            access_owner,
            training_permitted: self.training_permitted && other.training_permitted,
            instruction_like: self.instruction_like || other.instruction_like,
            anchors_stale: self.anchors_stale || other.anchors_stale,
            valid_from_ms: self.valid_from_ms.min(other.valid_from_ms),
        }
    }
}

/// The record to upsert for `candidate` with `support`, in `status`.
///
/// From `existing` it keeps the statement text (so the first wording seen
/// stays), `created_at`, `valid_until` (unless the record is being revived
/// from `invalidated`) and `supersedes`. Source ids and revisions are left
/// empty: the store rebuilds them from the lineage.
pub fn build_record(
    project_key: &str,
    candidate: &Candidate,
    support: &Support,
    status: KnowledgeStatus,
    existing: Option<&KnowledgeRecord>,
    now_ms: i64,
) -> KnowledgeRecord {
    let revived = existing.is_some_and(|record| record.status == KnowledgeStatus::Invalidated);
    let statement = if candidate.quarantine.is_some() || !status.keeps_statement() {
        None
    } else {
        existing
            .and_then(|record| record.statement.clone())
            .or_else(|| Some(candidate.statement.clone()))
    };
    let mut record = KnowledgeRecord {
        schema_version: KNOWLEDGE_SCHEMA_VERSION,
        knowledge_id: candidate.knowledge_id.clone(),
        project_id: project_key.to_string(),
        knowledge_type: candidate.knowledge_type,
        statement,
        source_ids: Vec::new(),
        source_revisions: Vec::new(),
        verification_status: support.verification,
        training_eligible: false,
        security_classification: support.classification,
        created_at_ms: existing.map_or(now_ms, |record| record.created_at_ms),
        valid_from_ms: support.valid_from_ms,
        valid_until_ms: if revived {
            None
        } else {
            existing.and_then(|record| record.valid_until_ms)
        },
        supersedes: existing
            .map(|record| record.supersedes.clone())
            .unwrap_or_default(),
        content_hash: String::new(),
        status,
        status_reason: candidate
            .quarantine
            .map(|reason| reason.as_str().to_string()),
        quality_flags: classify::quality_flags(&candidate.statement, support.instruction_like),
        access: AccessScope {
            project: project_key.to_string(),
            owner_only: support.access_owner.clone(),
        },
    };
    record.training_eligible = classify::training_eligible(&record, support.training_permitted);
    debug_assert!(classify::transfer_denied(&record));
    record
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SourceKind;
    use crate::sources::SourceScope;

    fn source(id: &str, statement: &str) -> SourceRecord {
        SourceRecord {
            kind: SourceKind::Memory,
            id: id.into(),
            revision: format!("blake3:{id}"),
            statement: statement.into(),
            knowledge_type: KnowledgeType::Convention,
            authority: Authority::Authoritative,
            tags: vec![],
            author: Some("ann".into()),
            created_at_ms: 10,
            updated_at_ms: 20,
            enabled: true,
            supersedes: vec![],
            anchors_stale: false,
            instruction_like: false,
            scope: SourceScope::from_tags::<&str>(&[], Some("ann".into())),
        }
    }

    fn candidate_of(extraction: Extraction) -> Candidate {
        match extraction {
            Extraction::Record(candidate) => candidate,
            Extraction::Withdraw { skip, .. } => panic!("withdrawn: {skip}"),
        }
    }

    #[test]
    fn same_statement_has_one_identity() {
        let a = candidate_of(extract("p", &source("a", "Use runtime  SQLx queries")));
        let b = candidate_of(extract("p", &source("b", " use runtime sqlx queries")));
        assert_eq!(a.knowledge_id, b.knowledge_id);
        assert_eq!(a.statement, "Use runtime SQLx queries");
        assert_eq!(a.quarantine, None);
    }

    #[test]
    fn a_secret_is_identified_by_its_source_not_its_text() {
        let key = format!("ghp_{}", "A1b2".repeat(9));
        let statement = format!("The staging deploy key is {key} for now");
        let a = candidate_of(extract("p", &source("a", &statement)));
        assert!(a.quarantine.is_some());
        assert_eq!(
            a.knowledge_id,
            quarantined_knowledge_id("p", KnowledgeType::Convention, &["memory:a"])
        );
        assert_ne!(
            a.knowledge_id,
            knowledge_id("p", KnowledgeType::Convention, &statement)
        );
        // The same secret in another source is another record.
        let b = candidate_of(extract("p", &source("b", &statement)));
        assert_ne!(a.knowledge_id, b.knowledge_id);
        // The source without the secret states a statement id.
        let clean = candidate_of(extract("p", &source("a", "Use runtime sqlx queries")));
        assert_eq!(clean.quarantine, None);
        assert_ne!(clean.knowledge_id, a.knowledge_id);
    }

    #[test]
    fn disabled_rejected_and_empty_sources_withdraw() {
        let mut disabled = source("a", "Use runtime sqlx queries");
        disabled.enabled = false;
        assert!(matches!(
            extract("p", &disabled),
            Extraction::Withdraw {
                reason: InvalidationReason::SourceDisabled,
                ..
            }
        ));
        let mut rejected = source("a", "Use runtime sqlx queries");
        rejected.authority = Authority::Rejected;
        assert!(matches!(
            extract("p", &rejected),
            Extraction::Withdraw {
                reason: InvalidationReason::SourceRejected,
                ..
            }
        ));
        assert!(matches!(
            extract("p", &source("a", "  \n ")),
            Extraction::Withdraw { .. }
        ));
    }

    #[test]
    fn private_sources_narrow_support() {
        let open = Support::of(&source("a", "Use runtime sqlx queries"));
        assert_eq!(open.access_owner, None);
        assert_eq!(open.classification, Classification::Internal);
        assert!(open.training_permitted);
        assert_eq!(open.valid_from_ms, 10);

        let mut private = source("b", "Use runtime sqlx queries");
        private.tags = vec!["private".into()];
        private.scope = SourceScope::from_tags(&private.tags, Some("ann".into()));
        let private = Support::of(&private);
        assert_eq!(private.access_owner.as_deref(), Some("ann"));
        assert_eq!(private.classification, Classification::Confidential);
        assert!(!private.training_permitted);

        let merged = open.merge(&private);
        assert_eq!(merged.access_owner.as_deref(), Some("ann"));
        assert_eq!(merged.classification, Classification::Confidential);
        assert!(!merged.training_permitted);
    }

    #[test]
    fn built_records_follow_the_rules() {
        let candidate = candidate_of(extract("p", &source("a", "Use runtime sqlx queries")));
        let support = Support::of(&source("a", "Use runtime sqlx queries"));
        let record = build_record("p", &candidate, &support, KnowledgeStatus::Active, None, 5);
        assert_eq!(record.verification_status, VerificationStatus::Verified);
        assert!(record.training_eligible);
        assert_eq!(record.created_at_ms, 5);

        let mut quarantined = candidate.clone();
        quarantined.quarantine = Some(QuarantineReason::SecretPattern);
        let record = build_record(
            "p",
            &quarantined,
            &support,
            KnowledgeStatus::Quarantined,
            None,
            5,
        );
        assert_eq!(record.statement, None);
        assert!(!record.training_eligible);
        assert_eq!(record.status_reason.as_deref(), Some("secret_pattern"));
    }
}

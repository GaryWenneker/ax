//! External transfer rules (decision 8, T2). Fail closed: in P06 nothing
//! derived from a project may leave the machine, whatever its
//! classification, verification or training eligibility. No transfer path
//! exists in this crate; this function is the single place later phases
//! (P14.B) change, behind an explicit owner decision.

use serde::{Deserialize, Serialize};

use crate::model::KnowledgeRecord;

/// What a transfer would be for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferPurpose {
    /// Training a model outside this machine.
    ExternalTraining,
    /// Sending knowledge to a remote model at query time.
    ExternalInference,
    /// Copying the store to a replica.
    Replication,
    /// Writing knowledge to a file or another tool.
    Export,
}

/// The outcome of [`may_transfer`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum Decision {
    Allowed,
    Denied { reason: String },
}

impl Decision {
    pub fn is_allowed(&self) -> bool {
        matches!(self, Decision::Allowed)
    }
}

/// Whether `record` may leave the machine for `purpose`. Always denied in
/// P06.
pub fn may_transfer(record: &KnowledgeRecord, purpose: TransferPurpose) -> Decision {
    let _ = record;
    let purpose = match purpose {
        TransferPurpose::ExternalTraining => "external training",
        TransferPurpose::ExternalInference => "external inference",
        TransferPurpose::Replication => "replication",
        TransferPurpose::Export => "export",
    };
    Decision::Denied {
        reason: format!(
            "{purpose} of learned knowledge is not permitted: external transfer is closed in this release (P06 fail-closed rule; reviewed in P14.B)"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        AccessScope, Classification, KnowledgeStatus, KnowledgeType, VerificationStatus,
        KNOWLEDGE_SCHEMA_VERSION,
    };

    #[test]
    fn every_transfer_is_denied_even_for_the_most_eligible_record() {
        let record = KnowledgeRecord {
            schema_version: KNOWLEDGE_SCHEMA_VERSION,
            knowledge_id: "knw_a".into(),
            project_id: "p".into(),
            knowledge_type: KnowledgeType::Decision,
            statement: Some("public verified fact".into()),
            source_ids: vec!["memory:a".into()],
            source_revisions: vec!["blake3:a".into()],
            verification_status: VerificationStatus::Verified,
            training_eligible: true,
            security_classification: Classification::Public,
            created_at_ms: 0,
            valid_from_ms: 0,
            valid_until_ms: None,
            supersedes: vec![],
            content_hash: "blake3:x".into(),
            status: KnowledgeStatus::Active,
            status_reason: None,
            quality_flags: vec![],
            access: AccessScope::project("p"),
        };
        for purpose in [
            TransferPurpose::ExternalTraining,
            TransferPurpose::ExternalInference,
            TransferPurpose::Replication,
            TransferPurpose::Export,
        ] {
            let decision = may_transfer(&record, purpose);
            assert!(!decision.is_allowed());
            match decision {
                Decision::Denied { reason } => assert!(reason.contains("not permitted")),
                Decision::Allowed => panic!("allowed"),
            }
        }
    }
}

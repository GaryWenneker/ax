//! The consolidated knowledge record (spec §5.1) and its vocabulary.
//!
//! JSON uses the spec's snake_case names exactly. Deserialisation also
//! accepts the camelCase spelling of every multi-word field, so a document
//! written by a camelCase surface (ADR-007 style) reads back unchanged.
//! Timestamps are kept as Unix milliseconds in Rust and written as ISO-8601
//! (RFC 3339, UTC, milliseconds) in JSON.

use serde::{Deserialize, Serialize};

/// Version of the [`KnowledgeRecord`] document.
pub const KNOWLEDGE_SCHEMA_VERSION: u32 = 1;

/// A closed set of names stored as text. Generates `ALL`, `as_str`, `parse`
/// and `Display`; serde uses the same names.
macro_rules! string_enum {
    (
        $(#[$meta:meta])*
        pub enum $name:ident {
            $( $(#[$vmeta:meta])* $variant:ident => $text:literal ),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        pub enum $name {
            $( $(#[$vmeta])* #[serde(rename = $text)] $variant ),+
        }

        impl $name {
            /// Every value, in declaration order.
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            /// The stored and serialised name.
            pub fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $text),+
                }
            }

            /// The value named `text`, if any. Exact match only.
            pub fn parse(text: &str) -> Option<Self> {
                match text {
                    $($text => Some($name::$variant),)+
                    _ => None,
                }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

string_enum! {
    /// What a knowledge statement is about.
    pub enum KnowledgeType {
        /// A confirmed decision memory.
        Decision => "decision",
        /// An architecture memory or architecture decision record.
        ArchitectureDecision => "architecture_decision",
        Convention => "convention",
        Lesson => "lesson",
        /// A verified fix.
        BugFix => "bug_fix",
        Policy => "policy",
        /// An approved specification revision.
        Specification => "specification",
        /// An approved plan revision.
        Plan => "plan",
        /// A current edge of the code graph.
        CodeRelationship => "code_relationship",
        /// A session or turn outcome. Always an agent claim.
        SessionOutcome => "session_outcome",
    }
}

string_enum! {
    /// Whether a record may be treated as verified (decision 7).
    pub enum VerificationStatus {
        /// Every source is authoritative.
        Verified => "verified",
        /// At least one source is an agent claim or unconfirmed.
        Unverified => "unverified",
        /// A source was rejected.
        Rejected => "rejected",
    }
}

string_enum! {
    /// Data classification, ordered from least to most sensitive.
    ///
    /// The names match `ax_intelligence::contract::DataClass` one to one
    /// (`Public`, `Internal`, `Confidential`, `Restricted`, `Secret`); this
    /// crate does not depend on ax-intelligence, so the mapping is by name.
    /// The spec's example value `project-restricted` is `Internal` and is
    /// accepted when reading.
    pub enum Classification {
        Public => "public",
        /// Readable within the project. The default.
        #[serde(alias = "project-restricted")]
        Internal => "internal",
        /// A source was tagged private, noshare or local.
        Confidential => "confidential",
        Restricted => "restricted",
        Secret => "secret",
    }
}

impl Classification {
    /// The classification a set of source tags implies (decision 8): any of
    /// `private`, `noshare` or `local` makes it `Confidential`, otherwise
    /// `Internal`. Compared case-insensitively.
    pub fn for_tags<S: AsRef<str>>(tags: &[S]) -> Classification {
        if tags.iter().any(|tag| is_private_tag(tag.as_ref())) {
            Classification::Confidential
        } else {
            Classification::Internal
        }
    }
}

/// Whether `tag` restricts a source to its author (`private`, `noshare`,
/// `local`).
pub fn is_private_tag(tag: &str) -> bool {
    let tag = tag.trim();
    ["private", "noshare", "local"]
        .iter()
        .any(|private| tag.eq_ignore_ascii_case(private))
}

string_enum! {
    /// Where a derived record's lineage points.
    pub enum SourceKind {
        Memory => "memory",
        SpecRevision => "spec_revision",
        PlanRevision => "plan_revision",
        CodeRelationship => "code_relationship",
        SessionOutcome => "session_outcome",
    }
}

string_enum! {
    /// Lifecycle state of a record (decision 6).
    pub enum KnowledgeStatus {
        Active => "active",
        /// Part of an open conflict. Never training-eligible.
        Conflicted => "conflicted",
        /// An anchor of a source is stale or orphaned.
        Stale => "stale",
        /// A source was deleted, purged, disabled or rejected. No statement.
        Invalidated => "invalidated",
        /// A secret was found. No statement.
        Quarantined => "quarantined",
    }
}

impl KnowledgeStatus {
    /// Whether a record in this state keeps its statement text.
    pub fn keeps_statement(self) -> bool {
        !matches!(
            self,
            KnowledgeStatus::Invalidated | KnowledgeStatus::Quarantined
        )
    }
}

string_enum! {
    /// Quality findings (decision 7).
    pub enum QualityFlag {
        TooShort => "too_short",
        LowInformation => "low_information",
        /// Reads like an instruction to an agent (T3). Never training-eligible.
        InstructionLike => "instruction_like",
    }
}

string_enum! {
    /// Why a record was invalidated (decision 6).
    pub enum InvalidationReason {
        SourceDeleted => "source_deleted",
        SourcePurged => "source_purged",
        SourceDisabled => "source_disabled",
        SourceRejected => "source_rejected",
        /// The source no longer appears in the source's id/revision listing.
        SourceMissing => "source_missing",
        /// A replica-origin source no longer counts: this node's replication
        /// lease expired, or the primary refused this node (P14 plan
        /// decision 5). Ordinary replicated data is left as it is.
        SourceRevoked => "source_revoked",
    }
}

string_enum! {
    /// Why a record was quarantined (decision 8).
    pub enum QuarantineReason {
        /// `ax_utils::redact` matched.
        SecretPattern => "secret_pattern",
        /// The ax-offline credential detector matched.
        CredentialDetected => "credential_detected",
    }
}

string_enum! {
    /// One transition in the append-only event log P07 reads.
    pub enum KnowledgeEventKind {
        Created => "created",
        Updated => "updated",
        Conflicted => "conflicted",
        ConflictResolved => "conflict_resolved",
        NearDuplicateLinked => "near_duplicate_linked",
        Superseded => "superseded",
        /// The superseding source went: the record's validity is open again.
        SupersessionCleared => "supersession_cleared",
        MarkedStale => "marked_stale",
        StaleCleared => "stale_cleared",
        Invalidated => "invalidated",
        Quarantined => "quarantined",
        Purged => "purged",
    }
}

string_enum! {
    /// State of a conflict between two records.
    pub enum ConflictState {
        Open => "open",
        Resolved => "resolved",
    }
}

string_enum! {
    /// State of a consolidation run.
    pub enum RunState {
        Running => "running",
        Finished => "finished",
        Failed => "failed",
    }
}

/// Who may read a record (decision 8, T1): the intersection of its sources'
/// scopes. Today that is the project, narrowed to one author when any source
/// is private. Per-user ACLs arrive in P14.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AccessScope {
    /// The project key the record belongs to.
    pub project: String,
    /// When set, only this principal may read the record. An empty string
    /// means nobody may (private sources of different or unknown authors).
    #[serde(default, alias = "ownerOnly")]
    pub owner_only: Option<String>,
}

impl AccessScope {
    /// Readable by everyone who may read the project.
    pub fn project(project: impl Into<String>) -> Self {
        Self {
            project: project.into(),
            owner_only: None,
        }
    }

    /// The intersection of the sources' scopes. `sources` yields, per
    /// source, whether it is private and who its author is. One private
    /// author narrows the scope to that author; private sources of different
    /// authors, or a private source without an author, leave nobody.
    pub fn intersect<'a, I>(project: impl Into<String>, sources: I) -> Self
    where
        I: IntoIterator<Item = (bool, Option<&'a str>)>,
    {
        let mut owner: Option<String> = None;
        for (private, author) in sources {
            if !private {
                continue;
            }
            let author = author.map(str::trim).unwrap_or("");
            owner = match owner {
                None => Some(author.to_string()),
                Some(current) if current == author => Some(current),
                Some(_) => Some(String::new()),
            };
        }
        Self {
            project: project.into(),
            owner_only: owner,
        }
    }

    /// Whether `principal` passes the owner restriction. The project check
    /// is the store's (`KnowledgeCaller`).
    pub fn owner_permits(&self, principal: Option<&str>) -> bool {
        match self.owner_only.as_deref() {
            None => true,
            Some("") => false,
            Some(owner) => principal == Some(owner),
        }
    }
}

/// A source a record is derived from, qualified by its kind.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SourceRef {
    pub kind: SourceKind,
    pub id: String,
}

impl SourceRef {
    pub fn new(kind: SourceKind, id: impl Into<String>) -> Self {
        Self {
            kind,
            id: id.into(),
        }
    }

    /// `"<kind>:<id>"`, the form used in [`KnowledgeRecord::source_ids`].
    pub fn qualified(&self) -> String {
        format!("{}:{}", self.kind.as_str(), self.id)
    }

    /// The inverse of [`SourceRef::qualified`].
    pub fn parse_qualified(text: &str) -> Option<Self> {
        let (kind, id) = text.split_once(':')?;
        if id.is_empty() {
            return None;
        }
        Some(Self::new(SourceKind::parse(kind)?, id))
    }
}

/// One lineage row: the exact source revision a record was derived from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineageEntry {
    pub knowledge_id: String,
    pub source: SourceRef,
    /// `blake3:`-prefixed revision hash of the source (decision 4).
    pub source_revision: String,
    pub observed_at_ms: i64,
}

/// The consolidated knowledge record of spec §5.1, plus status, quality and
/// access (the spec asks for access scope and source permissions in the
/// implementation).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KnowledgeRecord {
    #[serde(alias = "schemaVersion")]
    pub schema_version: u32,
    /// `knw_` + truncated blake3 (see `canonical::knowledge_id`).
    #[serde(alias = "knowledgeId")]
    pub knowledge_id: String,
    /// The project key (`project::ProjectKey`).
    #[serde(alias = "projectId")]
    pub project_id: String,
    #[serde(alias = "knowledgeType")]
    pub knowledge_type: KnowledgeType,
    /// `None` when the record is invalidated or quarantined.
    pub statement: Option<String>,
    /// Qualified source ids (`SourceRef::qualified`), sorted.
    #[serde(alias = "sourceIds")]
    pub source_ids: Vec<String>,
    /// The exact revision of each source, parallel to `source_ids`.
    #[serde(alias = "sourceRevisions")]
    pub source_revisions: Vec<String>,
    #[serde(alias = "verificationStatus")]
    pub verification_status: VerificationStatus,
    #[serde(alias = "trainingEligible")]
    pub training_eligible: bool,
    #[serde(alias = "securityClassification")]
    pub security_classification: Classification,
    #[serde(rename = "created_at", alias = "createdAt", with = "iso_ms")]
    pub created_at_ms: i64,
    #[serde(rename = "valid_from", alias = "validFrom", with = "iso_ms")]
    pub valid_from_ms: i64,
    #[serde(
        rename = "valid_until",
        alias = "validUntil",
        with = "iso_ms_option",
        default
    )]
    pub valid_until_ms: Option<i64>,
    /// Knowledge ids this record supersedes.
    #[serde(default)]
    pub supersedes: Vec<String>,
    /// `blake3:`-prefixed hash of the whole record (see
    /// `canonical::content_hash`).
    #[serde(alias = "contentHash")]
    pub content_hash: String,
    pub status: KnowledgeStatus,
    /// Why the record is invalidated or quarantined (an
    /// `InvalidationReason` or `QuarantineReason` name). Never text from a
    /// source.
    #[serde(
        default,
        alias = "statusReason",
        skip_serializing_if = "Option::is_none"
    )]
    pub status_reason: Option<String>,
    #[serde(default, alias = "qualityFlags")]
    pub quality_flags: Vec<QualityFlag>,
    pub access: AccessScope,
}

impl KnowledgeRecord {
    /// Whether a newer record superseded this one: its validity has an end
    /// (`valid_until`) and it was not invalidated. A superseded record keeps
    /// its status and its verification (it was true when it was valid), but
    /// it is history: never training-eligible and never current.
    pub fn is_superseded(&self) -> bool {
        self.valid_until_ms.is_some() && self.status != KnowledgeStatus::Invalidated
    }

    /// Whether this record states current knowledge: active and with an
    /// open validity. A verified current record is the only kind a reader
    /// may treat as today's fact.
    pub fn is_current(&self) -> bool {
        self.status == KnowledgeStatus::Active && self.valid_until_ms.is_none()
    }

    /// The lineage sources, parsed from `source_ids`.
    pub fn sources(&self) -> Vec<SourceRef> {
        self.source_ids
            .iter()
            .filter_map(|id| SourceRef::parse_qualified(id))
            .collect()
    }
}

/// An open or resolved contradiction between two records. `knowledge_a` is
/// the smaller id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conflict {
    pub conflict_id: String,
    pub knowledge_a: String,
    pub knowledge_b: String,
    /// Why the two contradict. Never statement text.
    pub reason: String,
    pub state: ConflictState,
    pub created_at_ms: i64,
    pub resolved_at_ms: Option<i64>,
    pub resolution: Option<String>,
}

/// Two records whose statements are near-duplicates. Linked, never merged.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NearDuplicate {
    pub knowledge_a: String,
    pub knowledge_b: String,
    pub similarity: f64,
    pub created_at_ms: i64,
}

/// One row of the append-only event log. Carries ids and reasons only,
/// never statement text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnowledgeEvent {
    /// Monotonic sequence number; read with `events_since`.
    pub seq: i64,
    pub knowledge_id: String,
    pub kind: KnowledgeEventKind,
    pub detail: Option<String>,
    pub run_id: Option<String>,
    pub at_ms: i64,
}

/// ISO-8601 for a Unix millisecond timestamp (RFC 3339, UTC, milliseconds).
pub fn iso_from_ms(ms: i64) -> String {
    match chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ms) {
        Some(at) => at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        None => "1970-01-01T00:00:00.000Z".to_string(),
    }
}

/// Unix milliseconds of an RFC 3339 timestamp.
pub fn ms_from_iso(text: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|at| at.timestamp_millis())
}

/// The current time in Unix milliseconds.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

mod iso_ms {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(ms: &i64, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&super::iso_from_ms(*ms))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
        let text = String::deserialize(deserializer)?;
        super::ms_from_iso(&text)
            .ok_or_else(|| serde::de::Error::custom("expected an RFC 3339 timestamp"))
    }
}

mod iso_ms_option {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(ms: &Option<i64>, serializer: S) -> Result<S::Ok, S::Error> {
        match ms {
            Some(ms) => serializer.serialize_str(&super::iso_from_ms(*ms)),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<i64>, D::Error> {
        match Option::<String>::deserialize(deserializer)? {
            Some(text) => super::ms_from_iso(&text)
                .map(Some)
                .ok_or_else(|| serde::de::Error::custom("expected an RFC 3339 timestamp")),
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> KnowledgeRecord {
        KnowledgeRecord {
            schema_version: KNOWLEDGE_SCHEMA_VERSION,
            knowledge_id: "knw_0123".into(),
            project_id: "project-1".into(),
            knowledge_type: KnowledgeType::ArchitectureDecision,
            statement: Some("The store is separate from ax.db".into()),
            source_ids: vec!["memory:m1".into()],
            source_revisions: vec!["blake3:abc".into()],
            verification_status: VerificationStatus::Verified,
            training_eligible: true,
            security_classification: Classification::Internal,
            created_at_ms: 1_700_000_000_000,
            valid_from_ms: 1_700_000_000_000,
            valid_until_ms: None,
            supersedes: vec![],
            content_hash: "blake3:def".into(),
            status: KnowledgeStatus::Active,
            status_reason: None,
            quality_flags: vec![],
            access: AccessScope::project("project-1"),
        }
    }

    #[test]
    fn serialises_with_the_spec_names() {
        let value = serde_json::to_value(sample()).expect("serialise");
        let object = value.as_object().expect("object");
        for key in [
            "schema_version",
            "knowledge_id",
            "project_id",
            "knowledge_type",
            "statement",
            "source_ids",
            "source_revisions",
            "verification_status",
            "training_eligible",
            "security_classification",
            "created_at",
            "valid_from",
            "valid_until",
            "supersedes",
            "content_hash",
        ] {
            assert!(object.contains_key(key), "missing {key}");
        }
        assert_eq!(value["knowledge_type"], "architecture_decision");
        assert_eq!(value["security_classification"], "internal");
        assert_eq!(value["verification_status"], "verified");
        assert_eq!(value["created_at"], "2023-11-14T22:13:20.000Z");
        assert!(value["valid_until"].is_null());
        assert_eq!(value["status"], "active");
    }

    #[test]
    fn round_trips_and_accepts_camel_case_and_spec_example_class() {
        let record = sample();
        let text = serde_json::to_string(&record).expect("serialise");
        let back: KnowledgeRecord = serde_json::from_str(&text).expect("parse");
        assert_eq!(back, record);

        let mut camel = serde_json::to_value(&record).expect("serialise");
        let object = camel.as_object_mut().expect("object");
        let knowledge_id = object.remove("knowledge_id").expect("id");
        object.insert("knowledgeId".into(), knowledge_id);
        object.insert(
            "security_classification".into(),
            serde_json::Value::String("project-restricted".into()),
        );
        let back: KnowledgeRecord = serde_json::from_value(camel).expect("parse camelCase");
        assert_eq!(back.knowledge_id, record.knowledge_id);
        assert_eq!(back.security_classification, Classification::Internal);
    }

    #[test]
    fn enums_round_trip_through_their_names() {
        for kind in KnowledgeType::ALL {
            assert_eq!(KnowledgeType::parse(kind.as_str()), Some(*kind));
        }
        for kind in SourceKind::ALL {
            assert_eq!(SourceKind::parse(kind.as_str()), Some(*kind));
        }
        for status in KnowledgeStatus::ALL {
            assert_eq!(KnowledgeStatus::parse(status.as_str()), Some(*status));
        }
        assert_eq!(KnowledgeStatus::parse("Active"), None);
        assert!(Classification::Internal < Classification::Confidential);
        assert!(Classification::Public < Classification::Internal);
    }

    #[test]
    fn private_tags_make_a_record_confidential() {
        assert_eq!(
            Classification::for_tags(&["arch", "Private"]),
            Classification::Confidential
        );
        assert_eq!(
            Classification::for_tags(&["noshare"]),
            Classification::Confidential
        );
        assert_eq!(
            Classification::for_tags(&["arch"]),
            Classification::Internal
        );
        assert_eq!(
            Classification::for_tags::<&str>(&[]),
            Classification::Internal
        );
    }

    #[test]
    fn access_scope_is_the_intersection_of_sources() {
        let open = AccessScope::intersect("p", [(false, Some("ann")), (false, None)]);
        assert_eq!(open.owner_only, None);
        assert!(open.owner_permits(None));

        let one = AccessScope::intersect("p", [(false, Some("bob")), (true, Some("ann"))]);
        assert_eq!(one.owner_only.as_deref(), Some("ann"));
        assert!(one.owner_permits(Some("ann")));
        assert!(!one.owner_permits(Some("bob")));
        assert!(!one.owner_permits(None));

        let two = AccessScope::intersect("p", [(true, Some("ann")), (true, Some("bob"))]);
        assert_eq!(two.owner_only.as_deref(), Some(""));
        assert!(!two.owner_permits(Some("ann")));
        assert!(!two.owner_permits(Some("")));

        let unknown = AccessScope::intersect("p", [(true, None)]);
        assert!(!unknown.owner_permits(Some("")));
        assert!(!unknown.owner_permits(None));
    }

    #[test]
    fn qualified_source_ids_round_trip() {
        let source = SourceRef::new(SourceKind::SpecRevision, "AX-SPEC:3");
        assert_eq!(source.qualified(), "spec_revision:AX-SPEC:3");
        assert_eq!(
            SourceRef::parse_qualified(&source.qualified()),
            Some(source)
        );
        assert_eq!(SourceRef::parse_qualified("memory:"), None);
        assert_eq!(SourceRef::parse_qualified("nothing:1"), None);
    }
}

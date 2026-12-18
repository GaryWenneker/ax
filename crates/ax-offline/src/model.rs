//! Versioned protocol documents: event, ready marker, receipt, snapshot and
//! manifest. Field names are the wire format of SPEC.md and never change
//! within a schema version.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    EVENT_PROTOCOL, MANIFEST_PROTOCOL, READY_PROTOCOL, RECEIPT_PROTOCOL, SCHEMA_VERSION,
    SNAPSHOT_PROTOCOL,
};

/// How a writer published an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Publication {
    /// Written in `staging/` and moved into `pending/` in one step.
    #[default]
    Atomic,
    /// Written straight into `pending/`; complete once its ready marker exists.
    Marker,
}

/// The writer of an event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub agent: String,
    #[serde(default = "default_transport")]
    pub transport: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

fn default_transport() -> String {
    "offline".into()
}

/// Links from an event to ax work items, specs, plans and plan steps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct References {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_item_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_id: Option<String>,
}

/// One immutable offline persistence operation (SPEC.md section 3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub protocol: String,
    pub schema_version: u32,
    pub event_id: String,
    pub event_type: String,
    #[serde(default)]
    pub publication: Publication,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    pub project_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_chat_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
    pub stream_id: String,
    pub sequence: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub depends_on: Vec<String>,
    pub source: Source,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub references: Option<References>,
    pub payload: Value,
}

impl Event {
    /// A new event with a fresh id, publication `atomic` and the current time.
    pub fn new(
        event_type: EventType,
        project_id: impl Into<String>,
        stream_id: impl Into<String>,
        sequence: u64,
        agent: impl Into<String>,
        payload: Value,
    ) -> Self {
        Self {
            protocol: EVENT_PROTOCOL.into(),
            schema_version: SCHEMA_VERSION,
            event_id: crate::ids::new_event_id(),
            event_type: event_type.as_str().into(),
            publication: Publication::Atomic,
            created_at: Some(now_rfc3339()),
            project_id: project_id.into(),
            session_id: None,
            agent_chat_id: None,
            turn_id: None,
            stream_id: stream_id.into(),
            sequence,
            depends_on: Vec::new(),
            source: Source {
                agent: agent.into(),
                transport: default_transport(),
                reason: None,
            },
            references: None,
            payload,
        }
    }

    /// Every identifier the event carries, with the field it came from.
    pub fn identifiers(&self) -> Vec<(&'static str, &str)> {
        let mut out = vec![
            ("event_id", self.event_id.as_str()),
            ("project_id", self.project_id.as_str()),
            ("stream_id", self.stream_id.as_str()),
        ];
        for (name, value) in [
            ("session_id", &self.session_id),
            ("agent_chat_id", &self.agent_chat_id),
            ("turn_id", &self.turn_id),
        ] {
            if let Some(v) = value {
                out.push((name, v.as_str()));
            }
        }
        for dep in &self.depends_on {
            out.push(("depends_on", dep.as_str()));
        }
        if let Some(r) = &self.references {
            for (name, value) in [
                ("references.work_item_id", &r.work_item_id),
                ("references.spec_id", &r.spec_id),
                ("references.plan_id", &r.plan_id),
                ("references.step_id", &r.step_id),
            ] {
                if let Some(v) = value {
                    out.push((name, v.as_str()));
                }
            }
        }
        out
    }
}

/// The event types of schema version 1 (SPEC.md section 3.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum EventType {
    MemoryCreated,
    MemoryUpdated,
    MemoryDeleted,
    DecisionRecorded,
    LessonLearned,
    SessionStarted,
    SessionUpdated,
    SessionCompleted,
    TurnStarted,
    TurnCompleted,
    TurnFailed,
    SpecCreated,
    SpecUpdated,
    PlanCreated,
    PlanUpdated,
    PlanStepStarted,
    PlanStepCompleted,
    PlanStepFailed,
    PlanStepBlocked,
    PlanCompleted,
    ContextUpdated,
    ContextCheckpoint,
    TestResult,
    ErrorRecorded,
    BridgeMessage,
    BridgeReceipt,
}

impl EventType {
    pub const ALL: [EventType; 26] = [
        Self::MemoryCreated,
        Self::MemoryUpdated,
        Self::MemoryDeleted,
        Self::DecisionRecorded,
        Self::LessonLearned,
        Self::SessionStarted,
        Self::SessionUpdated,
        Self::SessionCompleted,
        Self::TurnStarted,
        Self::TurnCompleted,
        Self::TurnFailed,
        Self::SpecCreated,
        Self::SpecUpdated,
        Self::PlanCreated,
        Self::PlanUpdated,
        Self::PlanStepStarted,
        Self::PlanStepCompleted,
        Self::PlanStepFailed,
        Self::PlanStepBlocked,
        Self::PlanCompleted,
        Self::ContextUpdated,
        Self::ContextCheckpoint,
        Self::TestResult,
        Self::ErrorRecorded,
        Self::BridgeMessage,
        Self::BridgeReceipt,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::MemoryCreated => "memory.created",
            Self::MemoryUpdated => "memory.updated",
            Self::MemoryDeleted => "memory.deleted",
            Self::DecisionRecorded => "decision.recorded",
            Self::LessonLearned => "lesson.learned",
            Self::SessionStarted => "session.started",
            Self::SessionUpdated => "session.updated",
            Self::SessionCompleted => "session.completed",
            Self::TurnStarted => "turn.started",
            Self::TurnCompleted => "turn.completed",
            Self::TurnFailed => "turn.failed",
            Self::SpecCreated => "spec.created",
            Self::SpecUpdated => "spec.updated",
            Self::PlanCreated => "plan.created",
            Self::PlanUpdated => "plan.updated",
            Self::PlanStepStarted => "plan.step.started",
            Self::PlanStepCompleted => "plan.step.completed",
            Self::PlanStepFailed => "plan.step.failed",
            Self::PlanStepBlocked => "plan.step.blocked",
            Self::PlanCompleted => "plan.completed",
            Self::ContextUpdated => "context.updated",
            Self::ContextCheckpoint => "context.checkpoint",
            Self::TestResult => "test.result",
            Self::ErrorRecorded => "error.recorded",
            Self::BridgeMessage => "bridge.message",
            Self::BridgeReceipt => "bridge.receipt",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.as_str() == value)
    }

    /// Destructive events are never applied without an authorized resolution.
    pub fn is_destructive(self) -> bool {
        matches!(self, Self::MemoryDeleted)
    }
}

/// `pending/<event_id>.ready.json` of a marker-mode event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadyMarker {
    pub protocol: String,
    pub schema_version: u32,
    pub event_id: String,
}

impl ReadyMarker {
    pub fn new(event_id: impl Into<String>) -> Self {
        Self {
            protocol: READY_PROTOCOL.into(),
            schema_version: SCHEMA_VERSION,
            event_id: event_id.into(),
        }
    }
}

/// The decision about one event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReceiptStatus {
    Accepted,
    AlreadyImported,
    Deferred,
    Conflict,
    Rejected,
    Unauthorized,
    UnsupportedVersion,
    InvalidProject,
}

impl ReceiptStatus {
    /// Only these allow the synced event to be pruned.
    pub fn permits_cleanup(self) -> bool {
        matches!(self, Self::Accepted | Self::AlreadyImported)
    }
}

/// `receipts/<event_id>.json` (SPEC.md section 5.1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub protocol: String,
    pub schema_version: u32,
    pub event_id: String,
    pub project_id: String,
    pub status: ReceiptStatus,
    pub decided_at: String,
    pub content_hash: String,
    #[serde(default)]
    pub canonical_ids: BTreeMap<String, String>,
    #[serde(default)]
    pub duplicate: bool,
    #[serde(default)]
    pub attempts: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl Receipt {
    pub fn new(
        event_id: impl Into<String>,
        project_id: impl Into<String>,
        status: ReceiptStatus,
        content_hash: impl Into<String>,
    ) -> Self {
        Self {
            protocol: RECEIPT_PROTOCOL.into(),
            schema_version: SCHEMA_VERSION,
            event_id: event_id.into(),
            project_id: project_id.into(),
            status,
            decided_at: now_rfc3339(),
            content_hash: content_hash.into(),
            canonical_ids: BTreeMap::new(),
            duplicate: matches!(status, ReceiptStatus::AlreadyImported),
            attempts: 1,
            reason: None,
        }
    }
}

/// A context snapshot under `context/` (Phase E fills `data`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub protocol: String,
    pub schema_version: u32,
    pub snapshot_id: String,
    pub kind: String,
    pub project_id: String,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_revision: Option<String>,
    pub source_transport: String,
    /// `complete` or `partial`.
    pub completeness: String,
    pub classification: String,
    #[serde(default)]
    pub limitations: Vec<String>,
    pub data: Value,
}

impl Snapshot {
    pub fn new(
        kind: impl Into<String>,
        project_id: impl Into<String>,
        source_transport: impl Into<String>,
        data: Value,
    ) -> Self {
        Self {
            protocol: SNAPSHOT_PROTOCOL.into(),
            schema_version: SCHEMA_VERSION,
            snapshot_id: crate::ids::new_event_id(),
            kind: kind.into(),
            project_id: project_id.into(),
            created_at: now_rfc3339(),
            source_revision: None,
            source_transport: source_transport.into(),
            completeness: "complete".into(),
            classification: "project-internal".into(),
            limitations: Vec::new(),
            data,
        }
    }
}

/// `manifest.json`: what an agent needs to write events for this project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub protocol: String,
    pub schema_version: u32,
    /// The ax project id events must carry. `None` until an ax that knows the
    /// id has opened the project; events then wait in `pending/`.
    #[serde(default)]
    pub project_id: Option<String>,
    pub enabled: bool,
    pub publication_modes: Vec<Publication>,
    pub event_types: Vec<String>,
    pub max_event_size_bytes: u64,
    pub created_at: String,
}

impl Manifest {
    pub fn new(project_id: Option<String>, max_event_size_bytes: u64) -> Self {
        Self {
            protocol: MANIFEST_PROTOCOL.into(),
            schema_version: SCHEMA_VERSION,
            project_id,
            enabled: true,
            publication_modes: vec![Publication::Atomic, Publication::Marker],
            event_types: EventType::ALL.iter().map(|t| t.as_str().into()).collect(),
            max_event_size_bytes,
            created_at: now_rfc3339(),
        }
    }
}

pub(crate) fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_event_type_round_trips_through_its_name() {
        for t in EventType::ALL {
            assert_eq!(EventType::parse(t.as_str()), Some(t));
        }
        assert_eq!(EventType::parse("memory.exploded"), None);
    }

    #[test]
    fn a_minimal_event_reads_with_defaults() {
        let raw = json!({
            "protocol": "ax.offline", "schema_version": 1, "event_id": "e1",
            "event_type": "decision.recorded", "project_id": "p", "stream_id": "s",
            "sequence": 0, "source": {"agent": "claude"}, "payload": {"body": "b"}
        });
        let event: Event = serde_json::from_value(raw).unwrap();
        assert_eq!(event.publication, Publication::Atomic);
        assert_eq!(event.source.transport, "offline");
        assert!(event.depends_on.is_empty());
    }

    #[test]
    fn an_unknown_envelope_field_is_refused() {
        let raw = json!({
            "protocol": "ax.offline", "schema_version": 1, "event_id": "e1",
            "event_type": "decision.recorded", "project_id": "p", "stream_id": "s",
            "sequence": 0, "source": {"agent": "claude"}, "payload": {}, "sequnce": 2
        });
        assert!(serde_json::from_value::<Event>(raw).is_err());
    }

    #[test]
    fn only_accepted_and_already_imported_permit_cleanup() {
        assert!(ReceiptStatus::Accepted.permits_cleanup());
        assert!(ReceiptStatus::AlreadyImported.permits_cleanup());
        for s in [
            ReceiptStatus::Deferred,
            ReceiptStatus::Conflict,
            ReceiptStatus::Rejected,
            ReceiptStatus::Unauthorized,
            ReceiptStatus::UnsupportedVersion,
            ReceiptStatus::InvalidProject,
        ] {
            assert!(!s.permits_cleanup());
        }
    }

    #[test]
    fn receipt_status_uses_snake_case_on_the_wire() {
        let r = Receipt::new("e", "p", ReceiptStatus::AlreadyImported, "h");
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["status"], "already_imported");
        assert_eq!(v["duplicate"], true);
        assert_eq!(v["protocol"], "ax.offline.receipt");
    }
}

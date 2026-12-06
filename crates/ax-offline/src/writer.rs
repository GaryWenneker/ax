//! The writing side of the protocol for code that runs inside ax or an agent
//! integration (Phase C steps C.4 and C.5).
//!
//! A [`Writer`] carries the agent's identity (project, session, chat, turn,
//! spec, plan, step) into every event and gives each operation its id before
//! any transport is tried. That id is the operation's identity on every
//! transport: a retry, a fallback to the spool, or a reconciliation after an
//! ambiguous answer all reuse it, so the importer can recognise the operation
//! instead of creating a second record.

use std::path::Path;

use serde_json::Value;

use crate::ids::{is_valid_id, new_provisional_id};
use crate::limits::Limits;
use crate::model::{Event, EventType, References};
use crate::spool::{PublishOutcome, Spool, SpoolError};
use crate::transport::{self, Availability, Failure, Mode, Outcome, Permissions, Transport};

/// Project id an event carries when the spool does not know its project yet.
/// It is provisional, so import waits until the project is resolved.
pub const UNRESOLVED_PROJECT: &str = "offline:unresolved-project";

/// Who is writing, and what the work belongs to. Ids that ax issued are kept
/// as they are; missing ones stay `None` rather than being invented.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Identity {
    pub agent: String,
    pub session_id: Option<String>,
    pub agent_chat_id: Option<String>,
    pub turn_id: Option<String>,
    pub references: References,
}

impl Identity {
    pub fn new(agent: impl Into<String>) -> Self {
        Self {
            agent: agent.into(),
            ..Self::default()
        }
    }

    /// Give the session a provisional id when the agent has none, so its
    /// turns stay together. Returns the id in use.
    pub fn ensure_session(&mut self) -> &str {
        if self.session_id.is_none() {
            self.session_id = Some(new_provisional_id());
        }
        self.session_id.as_deref().unwrap_or_default()
    }

    fn check(&self) -> Result<(), SpoolError> {
        let ids = [
            &self.session_id,
            &self.agent_chat_id,
            &self.turn_id,
            &self.references.work_item_id,
            &self.references.spec_id,
            &self.references.plan_id,
            &self.references.step_id,
        ];
        if ids
            .iter()
            .any(|id| id.as_deref().is_some_and(|v| !is_valid_id(v)))
        {
            return Err(SpoolError::InvalidEventId);
        }
        Ok(())
    }
}

/// One stream of events from one writer: ordered by `sequence`.
pub struct Writer {
    spool: Spool,
    identity: Identity,
    project_id: String,
    stream_id: String,
    next_sequence: u64,
}

impl Writer {
    /// Open (or create) the spool of `project_root` and start a new stream.
    pub fn open(
        project_root: &Path,
        identity: Identity,
        limits: Limits,
    ) -> Result<Self, SpoolError> {
        identity.check()?;
        let spool = match Spool::open(project_root, limits.clone()) {
            Ok(spool) => spool,
            Err(_) => Spool::init(project_root, None, limits)?.0,
        };
        let project_id = spool
            .manifest()?
            .and_then(|m| m.project_id)
            .unwrap_or_else(|| UNRESOLVED_PROJECT.into());
        let agent: String = identity
            .agent
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .take(24)
            .collect();
        let stream_id = format!(
            "offline:{}-{}",
            if agent.is_empty() { "agent" } else { &agent },
            &uuid::Uuid::new_v4().simple().to_string()[..12]
        );
        Ok(Self {
            spool,
            identity,
            project_id,
            stream_id,
            next_sequence: 0,
        })
    }

    pub fn spool(&self) -> &Spool {
        &self.spool
    }

    pub fn identity(&self) -> &Identity {
        &self.identity
    }

    pub fn identity_mut(&mut self) -> &mut Identity {
        &mut self.identity
    }

    pub fn stream_id(&self) -> &str {
        &self.stream_id
    }

    /// Build the next event of this stream. Its `event_id` is the operation
    /// id for every transport that may carry it.
    pub fn prepare(
        &mut self,
        event_type: EventType,
        payload: Value,
        depends_on: Vec<String>,
    ) -> Event {
        let mut event = Event::new(
            event_type,
            self.project_id.clone(),
            self.stream_id.clone(),
            self.next_sequence,
            self.identity.agent.clone(),
            payload,
        );
        self.next_sequence += 1;
        event.session_id = self.identity.session_id.clone();
        event.agent_chat_id = self.identity.agent_chat_id.clone();
        event.turn_id = self.identity.turn_id.clone();
        let refs = &self.identity.references;
        if refs != &References::default() {
            event.references = Some(refs.clone());
        }
        event.depends_on = depends_on;
        event
    }

    /// Publish to the spool. Publishing the same event again is a no-op.
    pub fn publish(&self, event: &Event) -> Result<PublishOutcome, SpoolError> {
        self.spool.publish(event)
    }

    /// Persist `event` through MCP, then the CLI, then the spool
    /// ([`Transport::LOCAL`]; REST is not part of this chain, see
    /// [`Writer::persist_via`]). `mcp` and `cli` perform the operation on
    /// their transport and must pass `event.event_id` along as the operation
    /// id where the transport takes one. After an ambiguous answer the same
    /// event (same id) is written to the spool, marked `ambiguous_outcome`,
    /// so the importer can reconcile it against what may already have landed.
    pub fn persist<M, C>(
        &self,
        event: &Event,
        permissions: Permissions,
        availability: &mut Availability,
        mut mcp: M,
        mut cli: C,
    ) -> Outcome
    where
        M: FnMut(&Event) -> Result<(), Failure>,
        C: FnMut(&Event) -> Result<(), Failure>,
    {
        self.persist_via(
            event,
            &Transport::LOCAL,
            permissions,
            availability,
            |t, e| match t {
                Transport::Mcp => mcp(e),
                Transport::Cli => cli(e),
                Transport::Rest | Transport::Spool => {
                    Err(Failure::Unavailable("transport not supplied".into()))
                }
            },
        )
    }

    /// Persist `event` over `order` (a configured order or the transports a
    /// [`crate::resolve::Resolution`] returned). `attempt` performs the
    /// operation on MCP, the CLI or REST and must pass `event.event_id` along
    /// as the operation id; the spool is handled here and never reaches
    /// `attempt`. A transport `permissions` forbids is never tried. After an
    /// ambiguous answer the same event (same id) is written to the spool,
    /// marked `ambiguous_outcome`, when the spool is permitted and in
    /// `order`; it is never sent to another transport.
    pub fn persist_via<A>(
        &self,
        event: &Event,
        order: &[Transport],
        permissions: Permissions,
        availability: &mut Availability,
        mut attempt: A,
    ) -> Outcome
    where
        A: FnMut(Transport, &Event) -> Result<(), Failure>,
    {
        let mut outcome = transport::persist_in(
            order,
            permissions,
            availability,
            |t| match t {
                Transport::Spool => self.spool_attempt(event),
                other => attempt(other, event),
            },
            std::thread::sleep,
        );
        if outcome.reconcile && permissions.spool && order.contains(&Transport::Spool) {
            let mut marked = event.clone();
            marked.source.transport = "offline".into();
            marked.source.reason = Some("ambiguous_outcome".into());
            if self.spool_attempt(&marked).is_ok() {
                outcome.mode = Mode::Offline;
                outcome.acknowledged_by = Some(Transport::Spool);
            }
        }
        outcome
    }

    fn spool_attempt(&self, event: &Event) -> Result<(), Failure> {
        let mut event = event.clone();
        if event.source.reason.is_none() {
            event.source.reason = Some("mcp_and_cli_unavailable".into());
        }
        self.spool
            .publish(&event)
            .map(|_| ())
            .map_err(spool_failure)
    }
}

/// The reason a [`Failure`] gives for an event the spool refused because it
/// contains a credential.
pub const CREDENTIAL_REFUSED: &str = "credentials detected; event not written";

/// The reason a [`Failure`] gives for an event the spool refused because the
/// `transports` configuration forbids the offline transport (OD-15).
pub const TRANSPORT_FORBIDDEN_REFUSED: &str =
    "offline transport forbidden by configuration; event not written";

/// How a spool error maps onto the transport rules.
///
/// A credential in the event is a refusal by policy (taxonomy `prohibited`,
/// as a blocked secret is elsewhere): the chain stops in `BLOCKED` and the
/// reason says so, instead of passing for a serialization failure.
pub fn spool_failure(error: SpoolError) -> Failure {
    if error.is_credential_refusal() {
        return Failure::PolicyDenied(CREDENTIAL_REFUSED.into());
    }
    match error {
        SpoolError::Disabled => Failure::PolicyDenied("offline persistence disabled".into()),
        SpoolError::TransportForbidden => Failure::PolicyDenied(TRANSPORT_FORBIDDEN_REFUSED.into()),
        SpoolError::ProjectMismatch => Failure::WrongProject,
        SpoolError::Collision { .. } | SpoolError::InvalidEventId | SpoolError::TooLarge { .. } => {
            Failure::Invalid("event refused by the spool".into())
        }
        SpoolError::Json(_) => Failure::Invalid("event did not serialize".into()),
        SpoolError::StoragePressure { .. } => Failure::Unavailable("offline spool full".into()),
        SpoolError::UnsafePath(_) => Failure::PolicyDenied("unsafe spool path".into()),
        SpoolError::Io { .. } => Failure::Unavailable("offline spool not writable".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate::{validate_event, RejectionCode};
    use serde_json::json;

    fn writer(dir: &Path) -> Writer {
        Spool::init(dir, Some("proj"), Limits::default()).unwrap();
        let mut identity = Identity::new("claude");
        identity.session_id = Some("axs_3f59fbb525654661".into());
        identity.turn_id = Some("turn-7".into());
        identity.references.spec_id = Some("AX-SPEC-RESILIENT-MEMORY".into());
        identity.references.plan_id = Some("AX-PLAN-RESILIENT-MEMORY-C".into());
        identity.references.step_id = Some("C.4".into());
        Writer::open(dir, identity, Limits::default()).unwrap()
    }

    #[test]
    fn events_carry_identity_and_sequence() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = writer(dir.path());
        let a = w.prepare(EventType::PlanStepStarted, json!({}), vec![]);
        let b = w.prepare(
            EventType::PlanStepCompleted,
            json!({"evidence": ["x"]}),
            vec![a.event_id.clone()],
        );
        assert_eq!((a.sequence, b.sequence), (0, 1));
        assert_eq!(a.stream_id, b.stream_id);
        assert_eq!(b.session_id.as_deref(), Some("axs_3f59fbb525654661"));
        assert_eq!(b.turn_id.as_deref(), Some("turn-7"));
        assert_eq!(
            b.references.as_ref().unwrap().step_id.as_deref(),
            Some("C.4")
        );
        assert_eq!(b.depends_on, vec![a.event_id.clone()]);
        assert_eq!(b.project_id, "proj");
    }

    #[test]
    fn the_operation_id_survives_every_transport() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = writer(dir.path());
        let event = w.prepare(EventType::DecisionRecorded, json!({"body": "b"}), vec![]);
        let seen = std::cell::RefCell::new(Vec::new());
        let outcome = w.persist(
            &event,
            Permissions::default(),
            &mut Availability::default(),
            |e| {
                seen.borrow_mut().push(e.event_id.clone());
                Err(Failure::Unavailable("down".into()))
            },
            |e| {
                seen.borrow_mut().push(e.event_id.clone());
                Err(Failure::MissingExecutable)
            },
        );
        assert_eq!(outcome.mode, Mode::Offline);
        assert_eq!(
            seen.into_inner(),
            vec![event.event_id.clone(), event.event_id.clone()]
        );
        let path = w
            .spool()
            .dir(crate::SpoolDir::Pending)
            .join(format!("{}.json", event.event_id));
        let bytes = std::fs::read(path).unwrap();
        let valid =
            validate_event(&bytes, &event.event_id, Some("proj"), &Limits::default()).unwrap();
        assert_eq!(
            valid.event.source.reason.as_deref(),
            Some("mcp_and_cli_unavailable")
        );
        // A retry of the same operation is idempotent.
        let again = w.persist(
            &event,
            Permissions::default(),
            &mut Availability::default(),
            |_| Err(Failure::Unavailable("down".into())),
            |_| Err(Failure::MissingExecutable),
        );
        assert_eq!(again.mode, Mode::Offline);
    }

    #[test]
    fn an_ambiguous_answer_is_spooled_under_the_same_id() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = writer(dir.path());
        let event = w.prepare(EventType::DecisionRecorded, json!({"body": "b"}), vec![]);
        let mut cli_called = false;
        let outcome = w.persist(
            &event,
            Permissions::default(),
            &mut Availability::default(),
            |_| Err(Failure::Ambiguous("connection dropped after send".into())),
            |_| {
                cli_called = true;
                Ok(())
            },
        );
        assert!(!cli_called, "an ambiguous write was repeated on the CLI");
        assert!(outcome.reconcile);
        assert_eq!(outcome.mode, Mode::Offline);
        let path = w
            .spool()
            .dir(crate::SpoolDir::Pending)
            .join(format!("{}.json", event.event_id));
        let stored: Event = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(stored.event_id, event.event_id);
        assert_eq!(stored.source.reason.as_deref(), Some("ambiguous_outcome"));
    }

    #[test]
    fn rest_carries_the_same_operation_id_and_never_the_spool() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = writer(dir.path());
        let event = w.prepare(EventType::DecisionRecorded, json!({"body": "b"}), vec![]);
        let mut seen = Vec::new();
        let outcome = w.persist_via(
            &event,
            &Transport::PRIORITY,
            Permissions::default(),
            &mut Availability::default(),
            |t, e| {
                seen.push((t, e.event_id.clone()));
                match t {
                    Transport::Rest => Ok(()),
                    _ => Err(Failure::Unavailable("down".into())),
                }
            },
        );
        assert_eq!(outcome.acknowledged_by, Some(Transport::Rest));
        assert_eq!(outcome.mode, Mode::Degraded);
        assert_eq!(
            seen,
            vec![
                (Transport::Mcp, event.event_id.clone()),
                (Transport::Cli, event.event_id.clone()),
                (Transport::Rest, event.event_id.clone()),
            ]
        );
        let pending = w
            .spool()
            .dir(crate::SpoolDir::Pending)
            .join(format!("{}.json", event.event_id));
        assert!(!pending.exists(), "an acknowledged write was also spooled");
    }

    #[test]
    fn an_ambiguous_rest_write_is_reconciled_not_repeated() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = writer(dir.path());
        let event = w.prepare(EventType::DecisionRecorded, json!({"body": "b"}), vec![]);
        let mut calls = Vec::new();
        let outcome = w.persist_via(
            &event,
            &[Transport::Rest, Transport::Mcp, Transport::Spool],
            Permissions::default(),
            &mut Availability::default(),
            |t, _| {
                calls.push(t);
                Err(Failure::from_error_code(
                    ax_capability::ErrorCode::TimeoutUncertain,
                    "gateway timeout",
                ))
            },
        );
        assert_eq!(
            calls,
            vec![Transport::Rest],
            "an uncertain write was repeated"
        );
        assert!(outcome.reconcile);
        // Kept under the same id for reconciliation, not sent anywhere else.
        assert_eq!(outcome.acknowledged_by, Some(Transport::Spool));
        let path = w
            .spool()
            .dir(crate::SpoolDir::Pending)
            .join(format!("{}.json", event.event_id));
        let stored: Event = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(stored.source.reason.as_deref(), Some("ambiguous_outcome"));
    }

    #[test]
    fn a_forbidden_transport_is_never_handed_the_event() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = writer(dir.path());
        let event = w.prepare(EventType::DecisionRecorded, json!({"body": "b"}), vec![]);
        let perms = Permissions {
            mcp: false,
            rest: false,
            ..Permissions::default()
        };
        let outcome = w.persist_via(
            &event,
            &Transport::PRIORITY,
            perms,
            &mut Availability::default(),
            |t, _| {
                assert_eq!(t, Transport::Cli, "a forbidden transport was tried");
                Err(Failure::MissingExecutable)
            },
        );
        assert_eq!(outcome.acknowledged_by, Some(Transport::Spool));
    }

    #[test]
    fn a_disabled_spool_is_blocked_not_unpersisted() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = writer(dir.path());
        let path = w.spool().root().join("manifest.json");
        let mut m: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        m["enabled"] = json!(false);
        std::fs::write(&path, serde_json::to_vec(&m).unwrap()).unwrap();
        let event = w.prepare(EventType::DecisionRecorded, json!({"body": "b"}), vec![]);
        let outcome = w.persist(
            &event,
            Permissions::default(),
            &mut Availability::default(),
            |_| Err(Failure::Unavailable("down".into())),
            |_| Err(Failure::MissingExecutable),
        );
        assert_eq!(outcome.mode, Mode::Blocked);
    }

    /// P04-R04: a credential refused at capture is reported as such
    /// (BLOCKED, `prohibited`), not as a serialization failure, and nothing
    /// is written.
    #[test]
    fn a_credential_refusal_is_its_own_reason() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = writer(dir.path());
        let event = w.prepare(
            EventType::DecisionRecorded,
            json!({"body": "deploy with ghp_abcdefghijklmnopqrstuvwxyz0123456789"}),
            vec![],
        );
        let refused = w.publish(&event).unwrap_err();
        assert!(refused.is_credential_refusal(), "{refused}");
        let failure = spool_failure(refused);
        assert_eq!(failure, Failure::PolicyDenied(CREDENTIAL_REFUSED.into()));
        assert_eq!(failure.error_code(), ax_capability::ErrorCode::Prohibited);
        let outcome = w.persist(
            &event,
            Permissions::default(),
            &mut Availability::default(),
            |_| Err(Failure::Unavailable("down".into())),
            |_| Err(Failure::MissingExecutable),
        );
        assert_eq!(outcome.mode, Mode::Blocked);
        assert_eq!(outcome.acknowledged_by, None);
        assert_eq!(
            outcome.attempts.last().map(|a| (a.transport, a.failure)),
            Some((Transport::Spool, Some("policy_denied")))
        );
        let pending = w
            .spool()
            .dir(crate::SpoolDir::Pending)
            .join(format!("{}.json", event.event_id));
        assert!(!pending.exists());
        // Other errors keep their mapping.
        assert_eq!(
            spool_failure(SpoolError::Disabled),
            Failure::PolicyDenied("offline persistence disabled".into())
        );
    }

    /// OD-15 (P04-R05-F02): when the project's `transports` configuration
    /// forbids the offline transport, publishing is a policy refusal
    /// (BLOCKED, `prohibited`) with its own reason, and nothing is written.
    #[test]
    fn a_forbidden_offline_transport_refuses_publication() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = writer(dir.path());
        std::fs::write(
            dir.path().join("ax.json"),
            r#"{"transports":{"offline":false}}"#,
        )
        .unwrap();
        let event = w.prepare(EventType::DecisionRecorded, json!({"body": "b"}), vec![]);
        let refused = w.publish(&event).unwrap_err();
        assert!(
            matches!(refused, SpoolError::TransportForbidden),
            "{refused}"
        );
        let failure = spool_failure(refused);
        assert_eq!(
            failure,
            Failure::PolicyDenied(TRANSPORT_FORBIDDEN_REFUSED.into())
        );
        assert_eq!(failure.error_code(), ax_capability::ErrorCode::Prohibited);
        assert_eq!(failure.stop_mode(), Mode::Blocked);
        let outcome = w.persist(
            &event,
            Permissions::default(),
            &mut Availability::default(),
            |_| Err(Failure::Unavailable("down".into())),
            |_| Err(Failure::MissingExecutable),
        );
        assert_eq!(outcome.mode, Mode::Blocked);
        assert_eq!(outcome.acknowledged_by, None);
        let pending = w
            .spool()
            .dir(crate::SpoolDir::Pending)
            .join(format!("{}.json", event.event_id));
        assert!(!pending.exists());
        // Permitted again: the same event is written.
        std::fs::write(dir.path().join("ax.json"), r#"{"transports":{}}"#).unwrap();
        if crate::config::offline_refusal(dir.path()).is_none() {
            w.publish(&event).unwrap();
            assert!(pending.exists());
        }
    }

    #[test]
    fn an_unknown_project_is_provisional_and_waits() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = Writer::open(dir.path(), Identity::new("cursor"), Limits::default()).unwrap();
        let event = w.prepare(EventType::DecisionRecorded, json!({"body": "b"}), vec![]);
        assert_eq!(event.project_id, UNRESOLVED_PROJECT);
        w.publish(&event).unwrap();
        let bytes = serde_json::to_vec_pretty(&event).unwrap();
        // Even once the manifest knows its project, a provisional project id
        // is not imported into it automatically.
        let err =
            validate_event(&bytes, &event.event_id, Some("proj"), &Limits::default()).unwrap_err();
        assert_eq!(err.code, RejectionCode::ProjectIdentityUnresolved);
        assert!(!err.code.is_permanent());
    }

    #[test]
    fn a_session_without_an_ax_id_gets_one_provisional_id() {
        let mut identity = Identity::new("codex");
        let first = identity.ensure_session().to_string();
        assert!(crate::ids::is_provisional(&first));
        assert_eq!(identity.ensure_session(), first);
        let mut bad = Identity::new("codex");
        bad.turn_id = Some("../x".into());
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(
            Writer::open(dir.path(), bad, Limits::default()),
            Err(SpoolError::InvalidEventId)
        ));
    }
}

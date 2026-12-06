//! Who submitted an offline event, and which event types that submitter may
//! apply (threat T12, OD-14).
//!
//! The project's own spool is written by agents on this machine: its events
//! are applied as before, with the checks the online writes make
//! ([`Submitter::Local`]). An event a remote client uploaded through
//! `ax_offline import` carries that client's grants ([`Submitter::Remote`]).
//! Such an event is applied only when the client could have made the same
//! write online with the same grants: each event type maps to the tool that
//! makes that write ([`online_equivalents`]), and the tool's remote tier and
//! client scope in [`ax_capability::CAPABILITIES`] decide. A denied event gets
//! the receipt `unauthorized`; it is never applied and never retried.

use ax_capability::RemoteTier;
use serde::{Deserialize, Serialize};

use crate::model::EventType;

/// The authority under which spooled events are imported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Submitter {
    /// The project's own spool, written on this machine. Only the checks
    /// of the online writes apply (for example no memory paths outside the
    /// project).
    Local,
    /// A remote client that uploaded the events.
    Remote(RemoteGrants),
}

/// The grants a remote caller held when it uploaded events: the same inputs
/// the remote server's tool gates read (`tool_permitted`,
/// `admin_tool_permitted`, `client_tool_permitted`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteGrants {
    /// The project write grant.
    pub write: bool,
    /// The project admin grant.
    pub admin: bool,
    /// The scopes of the caller's client token, limited to the scopes the
    /// registry names ([`registry_client_scopes`]). `None`: the caller used
    /// no client token, so only the project grants decide.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_scopes: Option<Vec<String>>,
}

/// The online writes one event type stands for: `(tool id, writes)` pairs,
/// all of which the submitter must be allowed to make.
///
/// - Memories (`memory.created`, decisions, lessons, test results, errors,
///   plan progress notes and checkpoints) are what `ax_remember` writes.
///   `plan.step.*` and `plan.completed` only add a progress note; they do
///   not touch the spec registry.
/// - `memory.updated` and `memory.deleted` are `ax_memory_manage` writes.
/// - Sessions and turns are what `ax_preflight` records, and an objective
///   or summary becomes a memory (`ax_remember`).
/// - Specs and plans are the spec registry tools (`ax_spec_*`), which are
///   not served remotely.
/// - `context.updated` is the working context of `ax_session`.
pub fn online_equivalents(event_type: EventType) -> &'static [(&'static str, bool)] {
    match event_type {
        EventType::MemoryCreated
        | EventType::DecisionRecorded
        | EventType::LessonLearned
        | EventType::TestResult
        | EventType::ErrorRecorded
        | EventType::PlanStepStarted
        | EventType::PlanStepCompleted
        | EventType::PlanStepFailed
        | EventType::PlanStepBlocked
        | EventType::PlanCompleted
        | EventType::ContextCheckpoint => &[("ax_remember", true)],
        EventType::MemoryUpdated | EventType::MemoryDeleted => &[("ax_memory_manage", true)],
        EventType::SessionStarted
        | EventType::SessionUpdated
        | EventType::SessionCompleted
        | EventType::TurnStarted
        | EventType::TurnCompleted
        | EventType::TurnFailed => &[("ax_preflight", true), ("ax_remember", true)],
        EventType::SpecCreated => &[("ax_spec_create", true)],
        EventType::SpecUpdated => &[("ax_spec_revise", true)],
        EventType::PlanCreated => &[("ax_spec_plan", true)],
        EventType::PlanUpdated => &[("ax_spec_revise", true)],
        EventType::ContextUpdated => &[("ax_session", true)],
    }
}

/// Every client scope the registry asks for, once each. The remote server
/// records which of these a caller's client token holds.
pub fn registry_client_scopes() -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for capability in ax_capability::CAPABILITIES {
        for writes in [false, true] {
            if let Some(scope) = capability.client_scope_for(writes) {
                if !out.contains(&scope) {
                    out.push(scope);
                }
            }
        }
    }
    out
}

impl Submitter {
    /// Why this submitter may not apply an event of `event_type`, or `None`
    /// when it may. A short reason code for the receipt, never payload.
    pub fn denial(&self, event_type: EventType) -> Option<String> {
        match self {
            Self::Local => None,
            Self::Remote(grants) => grants.denial(event_type),
        }
    }

    /// Whether this is a remote submitter.
    pub fn is_remote(&self) -> bool {
        matches!(self, Self::Remote(_))
    }
}

impl RemoteGrants {
    /// The project admin, without a client token: the operator of the
    /// project, who may run every admin tool (`ax_specs`, `ax_sync`,
    /// `ax_offline retry`) and so apply every event type.
    fn is_project_admin(&self) -> bool {
        self.admin && self.client_scopes.is_none()
    }

    fn denial(&self, event_type: EventType) -> Option<String> {
        if self.is_project_admin() {
            return None;
        }
        online_equivalents(event_type)
            .iter()
            .find_map(|(tool, writes)| self.denies(tool, *writes))
    }

    /// Why this caller could not make the online call `tool` (a write when
    /// `writes`), by the tool's remote tier and client scope.
    fn denies(&self, tool: &str, writes: bool) -> Option<String> {
        let Some(capability) = ax_capability::get(tool) else {
            return Some(format!("submitter_not_permitted: {tool}"));
        };
        let tier_allows = match capability.remote {
            // Any project grant reaches the context tier.
            RemoteTier::Context => true,
            RemoteTier::Write => self.write,
            RemoteTier::ContextGated => self.write || !writes,
            RemoteTier::Admin | RemoteTier::AdminMutating => self.admin,
            RemoteTier::RemoteOnly(_) | RemoteTier::NotRemote => false,
        };
        if !tier_allows {
            return Some(format!("submitter_not_permitted: {tool}"));
        }
        if let (Some(scopes), Some(needed)) =
            (&self.client_scopes, capability.client_scope_for(writes))
        {
            if !scopes.iter().any(|scope| scope == needed) {
                return Some(format!("submitter_scope_missing: {needed}"));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(scopes: &[&str]) -> Submitter {
        Submitter::Remote(RemoteGrants {
            write: true,
            admin: false,
            client_scopes: Some(scopes.iter().map(|s| s.to_string()).collect()),
        })
    }

    #[test]
    fn every_equivalent_names_a_registered_tool() {
        for t in EventType::ALL {
            let tools = online_equivalents(t);
            assert!(!tools.is_empty(), "{}", t.as_str());
            for (tool, _) in tools {
                assert!(ax_capability::get(tool).is_some(), "{tool}");
            }
        }
    }

    #[test]
    fn a_memory_writer_applies_memories_only() {
        let writer = client(&["memory:write"]);
        for t in [
            EventType::MemoryCreated,
            EventType::DecisionRecorded,
            EventType::LessonLearned,
            EventType::TestResult,
            EventType::ErrorRecorded,
            EventType::PlanStepCompleted,
            EventType::PlanCompleted,
            EventType::ContextCheckpoint,
            EventType::MemoryUpdated,
            EventType::MemoryDeleted,
        ] {
            assert_eq!(writer.denial(t), None, "{}", t.as_str());
        }
        for t in [
            EventType::SpecCreated,
            EventType::SpecUpdated,
            EventType::PlanCreated,
            EventType::PlanUpdated,
            EventType::ContextUpdated,
            EventType::SessionStarted,
            EventType::TurnCompleted,
        ] {
            assert!(writer.denial(t).is_some(), "{}", t.as_str());
        }
    }

    #[test]
    fn the_context_grant_admits_the_working_context_but_never_specs() {
        let both = client(&["memory:write", "context:read", "preflight:read"]);
        assert_eq!(both.denial(EventType::ContextUpdated), None);
        assert_eq!(both.denial(EventType::SessionStarted), None);
        assert!(both.denial(EventType::SpecCreated).is_some());
        assert!(both.denial(EventType::PlanUpdated).is_some());
        // A credential with the write grant and no client token.
        let credential = Submitter::Remote(RemoteGrants {
            write: true,
            admin: false,
            client_scopes: None,
        });
        assert_eq!(credential.denial(EventType::ContextUpdated), None);
        assert_eq!(credential.denial(EventType::DecisionRecorded), None);
        assert!(credential.denial(EventType::SpecCreated).is_some());
        // Without the write grant nothing that writes memories passes.
        let reader = Submitter::Remote(RemoteGrants::default());
        assert!(reader.denial(EventType::DecisionRecorded).is_some());
        assert!(reader.denial(EventType::MemoryUpdated).is_some());
    }

    #[test]
    fn the_project_admin_and_the_local_spool_apply_everything() {
        let admin = Submitter::Remote(RemoteGrants {
            write: true,
            admin: true,
            client_scopes: None,
        });
        for t in EventType::ALL {
            assert_eq!(admin.denial(t), None, "{}", t.as_str());
            assert_eq!(Submitter::Local.denial(t), None, "{}", t.as_str());
        }
    }

    #[test]
    fn a_submitter_round_trips_as_json() {
        for s in [Submitter::Local, client(&["memory:write"])] {
            let text = serde_json::to_string(&s).unwrap();
            assert_eq!(serde_json::from_str::<Submitter>(&text).unwrap(), s);
        }
        assert_eq!(
            serde_json::to_value(Submitter::Local).unwrap(),
            serde_json::json!({"kind": "local"})
        );
    }

    #[test]
    fn registry_scopes_hold_the_memory_and_context_scopes() {
        let scopes = registry_client_scopes();
        for s in [
            "memory:write",
            "memory:read",
            "context:read",
            "preflight:read",
        ] {
            assert!(scopes.contains(&s), "{s}");
        }
    }
}

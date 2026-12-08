//! Deferred and unsupported operations (AX-SPEC-INTELLIGENCE-001 P12.A,
//! plan decision 3).
//!
//! The Learned Memory operations that spec section 6.4 proposes and that
//! depend on phases owner decision OD-26 deferred (the feasibility gate is
//! `not_measured`) are records here, not tools: no clap subcommand, no
//! schema value and no route exists for them. A call that names one
//! answers [`DEFERRED_ERROR`] (`unsupported`: CLI exit 3, HTTP 501) with
//! [`DeferredOperation::message`], so the caller learns why and where it is
//! planned instead of meeting a fabricated command.
//!
//! A proposed operation that is not built and not planned either
//! ([`UNSUPPORTED_OPERATIONS`], `doctor`) answers the same `unsupported`
//! with [`UnsupportedOperation::message`], but discovery reports it as
//! `unsupported`, not `deferred` (P12-SV-F02). [`refused_operation`] and
//! [`refused_by_cli`] find either kind.
//!
//! The sections of AX Admin that a learned model would need
//! ([`DEFERRED_SECTIONS`], P13 plan decision 3) are records of the same
//! kind: discovery reports them, and the admin draws its deferred rows from
//! that answer only. None of them is an action, a CLI word or a route. P14
//! (plan decision 7) adds `learned_artifact_replication`: the
//! `[learned_memory.replication]` `sync_manifests` and
//! `sync_model_artifacts` of spec section 6.2 are not built.
//!
//! Pure data: no I/O, no dependency.

use crate::ErrorCode;

/// The error code a call of a deferred operation answers.
pub const DEFERRED_ERROR: ErrorCode = ErrorCode::Unsupported;

/// The reason of the operations that wait for a measured learned model.
pub const FEASIBILITY_NOT_MEASURED: &str = "feasibility not measured (OD-26)";

/// Why learned manifests and model artifacts are not replicated (P14 plan
/// decision 7): there is no registered model to sync, and nothing else of
/// the learned layer may leave the machine (threat T2).
pub const NEEDS_REGISTERED_MODEL: &str =
    "needs a registered model (P09) and measured feasibility (OD-26)";

/// One operation that is not built, with why and where it is planned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeferredOperation {
    /// The tool the operation would belong to.
    pub capability: &'static str,
    /// The action name it would have; never an action of any tool.
    pub action: &'static str,
    /// The CLI words spec section 6.4 proposes, after `ax`. Not a command of
    /// the clap tree.
    pub proposed_cli: &'static str,
    /// The spec step that would build it.
    pub step: &'static str,
    /// Why it is not built now.
    pub reason: &'static str,
}

impl DeferredOperation {
    /// The text of the `unsupported` answer.
    pub fn message(&self) -> String {
        format!(
            "{} action `{}` (`ax {}`) is deferred to {}: {}",
            self.capability, self.action, self.proposed_cli, self.step, self.reason
        )
    }
}

const LEARNED: &str = "ax_learned_memory";

const fn learned(
    action: &'static str,
    proposed_cli: &'static str,
    step: &'static str,
    reason: &'static str,
) -> DeferredOperation {
    DeferredOperation {
        capability: LEARNED,
        action,
        proposed_cli,
        step,
        reason,
    }
}

/// Why `enable` and `disable` are no agent operation.
pub const ENABLE_DISABLE_REASON: &str = "machine decides, project restricts (ADR-007): learned memory is switched on with `ax settings set` on the machine (OD-36), and AX Admin can switch it off for a project (P13.A), not by an agent call";

/// Why there is no `doctor`.
pub const DOCTOR_REASON: &str =
    "`status` and `hardware` report what a doctor would (P12 decision 3)";

/// Every deferred operation.
pub static DEFERRED_OPERATIONS: &[DeferredOperation] = &[
    learned(
        "models_list",
        "learned-memory models list",
        "P09",
        FEASIBILITY_NOT_MEASURED,
    ),
    learned(
        "models_activate",
        "learned-memory models activate",
        "P09",
        FEASIBILITY_NOT_MEASURED,
    ),
    learned(
        "models_rollback",
        "learned-memory models rollback",
        "P09",
        FEASIBILITY_NOT_MEASURED,
    ),
    learned(
        "query",
        "learned-memory query",
        "P10",
        FEASIBILITY_NOT_MEASURED,
    ),
    learned(
        "benchmark",
        "learned-memory benchmark",
        "P15",
        FEASIBILITY_NOT_MEASURED,
    ),
    learned(
        "enable",
        "learned-memory enable",
        "P13.A",
        ENABLE_DISABLE_REASON,
    ),
    learned(
        "disable",
        "learned-memory disable",
        "P13.A",
        ENABLE_DISABLE_REASON,
    ),
];

/// A proposed operation that is not built and is not planned in a later
/// step: a call answers [`DEFERRED_ERROR`] (`unsupported`) with
/// [`UnsupportedOperation::message`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnsupportedOperation {
    /// The tool the operation would belong to.
    pub capability: &'static str,
    /// The action name it would have; never an action of any tool.
    pub action: &'static str,
    /// The CLI words spec section 6.4 proposes, after `ax`. Not a command of
    /// the clap tree.
    pub proposed_cli: &'static str,
    /// Why it is not built.
    pub reason: &'static str,
}

impl UnsupportedOperation {
    /// The text of the `unsupported` answer.
    pub fn message(&self) -> String {
        format!(
            "{} action `{}` (`ax {}`) is not supported: {}",
            self.capability, self.action, self.proposed_cli, self.reason
        )
    }
}

/// Every proposed operation that is unsupported, not deferred.
pub static UNSUPPORTED_OPERATIONS: &[UnsupportedOperation] = &[UnsupportedOperation {
    capability: LEARNED,
    action: "doctor",
    proposed_cli: "learned-memory doctor",
    reason: DOCTOR_REASON,
}];

/// The deferred operation `action` of `capability`, if it is one.
pub fn deferred(capability: &str, action: &str) -> Option<&'static DeferredOperation> {
    DEFERRED_OPERATIONS
        .iter()
        .find(|d| d.capability == capability && d.action == action)
}

/// The deferred `ax_learned_memory` action of this name, if it is one.
pub fn deferred_learned_memory_action(action: &str) -> Option<&'static DeferredOperation> {
    deferred(LEARNED, action)
}

/// Whether `action` names a deferred `ax_learned_memory` action.
pub fn is_deferred_learned_memory_action(action: &str) -> bool {
    deferred_learned_memory_action(action).is_some()
}

/// The deferred operation whose proposed CLI words are `words` (after
/// `ax`, single spaces), if any: for the CLI's `unsupported` answer.
pub fn deferred_by_cli(words: &str) -> Option<&'static DeferredOperation> {
    DEFERRED_OPERATIONS.iter().find(|d| d.proposed_cli == words)
}

/// The unsupported operation `action` of `capability`, if it is one.
pub fn unsupported_operation(
    capability: &str,
    action: &str,
) -> Option<&'static UnsupportedOperation> {
    UNSUPPORTED_OPERATIONS
        .iter()
        .find(|u| u.capability == capability && u.action == action)
}

/// The message of the `unsupported` answer to `action` of `capability`
/// when it names an operation that is not built: a deferred one or an
/// unsupported one. `None` for anything else.
pub fn refused_operation(capability: &str, action: &str) -> Option<String> {
    deferred(capability, action)
        .map(DeferredOperation::message)
        .or_else(|| unsupported_operation(capability, action).map(UnsupportedOperation::message))
}

/// [`refused_operation`] for `ax_learned_memory`.
pub fn refused_learned_memory_action(action: &str) -> Option<String> {
    refused_operation(LEARNED, action)
}

/// Whether `action` names an `ax_learned_memory` operation that is not
/// built (deferred or unsupported).
pub fn is_refused_learned_memory_action(action: &str) -> bool {
    refused_learned_memory_action(action).is_some()
}

/// [`refused_operation`] by the proposed CLI words (after `ax`, single
/// spaces): for the CLI's `unsupported` answer (exit 3).
pub fn refused_by_cli(words: &str) -> Option<String> {
    deferred_by_cli(words)
        .map(DeferredOperation::message)
        .or_else(|| {
            UNSUPPORTED_OPERATIONS
                .iter()
                .find(|u| u.proposed_cli == words)
                .map(UnsupportedOperation::message)
        })
}

/// Whether `message` (the text after `unsupported: `) is the answer to an
/// operation that is not built.
pub fn is_refused_message(message: &str) -> bool {
    DEFERRED_OPERATIONS
        .iter()
        .any(|d| message.starts_with(&d.message()))
        || UNSUPPORTED_OPERATIONS
            .iter()
            .any(|u| message.starts_with(&u.message()))
}

/// A section of AX Admin that is not built because it needs a learned model
/// (P13 plan decision 3, owner decision OD-35 answer 9). Discovery reports
/// it under `deferredSections`; AX Admin shows it as a deferred row on the
/// Learned Memory overview and draws no page for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeferredSection {
    /// A stable id, snake case. Never an action, a capability id or a CLI
    /// word.
    pub id: &'static str,
    /// What the admin row says.
    pub title: &'static str,
    /// The spec step that would build it.
    pub step: &'static str,
    /// Why it is not built now.
    pub reason: &'static str,
    /// The deferred operations of [`DEFERRED_OPERATIONS`] the section would
    /// drive, by action name; empty when none is proposed.
    pub operations: &'static [&'static str],
}

impl DeferredSection {
    /// The text of the deferred row.
    pub fn message(&self) -> String {
        format!(
            "{} is deferred to {} and has no page: {}",
            self.title, self.step, self.reason
        )
    }
}

/// Every deferred section of AX Admin, in the order the admin lists them.
pub static DEFERRED_SECTIONS: &[DeferredSection] = &[
    DeferredSection {
        id: "models_and_approval",
        title: "Models and approval",
        step: "P09",
        reason: FEASIBILITY_NOT_MEASURED,
        operations: &["models_list", "models_activate", "models_rollback"],
    },
    DeferredSection {
        id: "evaluation_comparison",
        title: "Evaluation comparison against a learned model",
        step: "P09/P15",
        reason: FEASIBILITY_NOT_MEASURED,
        operations: &[],
    },
    DeferredSection {
        id: "scheduling",
        title: "Training scheduler",
        step: "P11",
        reason: FEASIBILITY_NOT_MEASURED,
        operations: &[],
    },
    DeferredSection {
        id: "learned_routing",
        title: "Learned routing and claim verification",
        step: "P10",
        reason: FEASIBILITY_NOT_MEASURED,
        operations: &["query"],
    },
    DeferredSection {
        id: "benchmarks",
        title: "Benchmarks",
        step: "P15",
        reason: FEASIBILITY_NOT_MEASURED,
        operations: &["benchmark"],
    },
    // P14 plan decision 7: manifest and model artifact sync
    // (`sync_manifests`, `sync_model_artifacts`). The knowledge store,
    // reflections and datasets are never replicated by design (T2); no
    // model artifact may exist (OD-26). No operation is proposed for it.
    DeferredSection {
        id: "learned_artifact_replication",
        title: "Replication of learned manifests and model artifacts",
        step: "P14.D",
        reason: NEEDS_REGISTERED_MODEL,
        operations: &[],
    },
];

/// The deferred section of this id, if it is one.
pub fn deferred_section(id: &str) -> Option<&'static DeferredSection> {
    DEFERRED_SECTIONS.iter().find(|s| s.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// P13 plan decision 3: every deferred section names its step and
    /// reason, and the operations it lists are deferred operations of the
    /// same step, not actions.
    #[test]
    fn deferred_sections_name_a_step_and_reason_and_no_action() {
        let mut ids = HashSet::new();
        for s in DEFERRED_SECTIONS {
            assert!(ids.insert(s.id), "{} twice", s.id);
            assert!(
                !s.id.is_empty() && s.id.chars().all(|ch| ch.is_ascii_lowercase() || ch == '_'),
                "{}: not snake case",
                s.id
            );
            assert!(!s.title.trim().is_empty(), "{}", s.id);
            assert!(s.step.starts_with('P'), "{}: {}", s.id, s.step);
            let reason = match s.id {
                "learned_artifact_replication" => NEEDS_REGISTERED_MODEL,
                _ => FEASIBILITY_NOT_MEASURED,
            };
            assert_eq!(s.reason, reason, "{}", s.id);
            assert!(s.message().contains(s.step), "{}", s.id);
            assert!(s.message().contains(s.reason), "{}", s.id);
            assert_eq!(deferred_section(s.id), Some(s));
            for op in s.operations {
                let d = deferred(LEARNED, op)
                    .unwrap_or_else(|| panic!("{}: {op} is not a deferred operation", s.id));
                assert!(
                    s.step.split('/').any(|step| step == d.step),
                    "{}: {op} is deferred to {}, the section to {}",
                    s.id,
                    d.step,
                    s.step
                );
            }
        }
        let steps: Vec<(&str, &str)> = DEFERRED_SECTIONS.iter().map(|s| (s.id, s.step)).collect();
        assert_eq!(
            steps,
            [
                ("models_and_approval", "P09"),
                ("evaluation_comparison", "P09/P15"),
                ("scheduling", "P11"),
                ("learned_routing", "P10"),
                ("benchmarks", "P15"),
                ("learned_artifact_replication", "P14.D"),
            ]
        );
        assert_eq!(deferred_section("no_such_section"), None);
    }

    /// P14 plan decision 7: manifest and model artifact sync is a deferred
    /// section with its own reason and no operation, last in admin order,
    /// so the older sections keep theirs.
    #[test]
    fn learned_artifact_replication_is_a_deferred_section() {
        let s = deferred_section("learned_artifact_replication").expect("section");
        assert_eq!(s.step, "P14.D");
        assert_eq!(s.reason, NEEDS_REGISTERED_MODEL);
        assert!(s.reason.contains("P09") && s.reason.contains("OD-26"));
        assert!(s.operations.is_empty());
        assert_eq!(DEFERRED_SECTIONS.last(), Some(s));
        assert_eq!(
            s.message(),
            "Replication of learned manifests and model artifacts is deferred to P14.D and has no page: needs a registered model (P09) and measured feasibility (OD-26)"
        );
        // The spec's config words are no capability, action or CLI word.
        for word in ["sync_manifests", "sync_model_artifacts"] {
            assert!(crate::get(word).is_none(), "{word}");
            for c in crate::CAPABILITIES {
                assert!(c.action(word).is_none(), "{}.{word}", c.id);
            }
            assert!(refused_by_cli(word).is_none(), "{word}");
        }
    }

    /// No deferred section is a capability, an action, a native command
    /// word or an action's CLI word of any tool, and none is a deferred or
    /// unsupported operation either: nothing can be called by its id.
    #[test]
    fn no_deferred_section_is_an_action_of_any_tool() {
        for s in DEFERRED_SECTIONS {
            assert!(crate::get(s.id).is_none(), "{}", s.id);
            assert!(crate::get(&format!("ax_{}", s.id)).is_none(), "{}", s.id);
            for c in crate::CAPABILITIES {
                assert!(c.action(s.id).is_none(), "{}.{}", c.id, s.id);
                if let Some(native) = c.cli.native {
                    assert!(
                        !native.split(' ').any(|word| word == s.id),
                        "{}: `ax {native}`",
                        s.id
                    );
                }
                for words in c.actions.iter().filter_map(|a| a.cli) {
                    assert!(
                        !words.split(' ').any(|word| word == s.id),
                        "{}: `ax {words}`",
                        s.id
                    );
                }
            }
            assert!(
                !DEFERRED_OPERATIONS.iter().any(|d| d.action == s.id),
                "{}",
                s.id
            );
            assert!(
                !UNSUPPORTED_OPERATIONS.iter().any(|u| u.action == s.id),
                "{}",
                s.id
            );
            assert!(refused_by_cli(s.id).is_none(), "{}", s.id);
            // An operation a section names is not built: no tool has it as
            // an action (P14 adds `affected` and `sweep`, which are built and
            // so in no section).
            for op in s.operations {
                for c in crate::CAPABILITIES {
                    assert!(c.action(op).is_none(), "{}: {}.{op}", s.id, c.id);
                }
            }
            for built in ["affected", "sweep"] {
                assert!(!s.operations.contains(&built), "{}: {built}", s.id);
                assert_ne!(s.id, built);
            }
        }
    }
}

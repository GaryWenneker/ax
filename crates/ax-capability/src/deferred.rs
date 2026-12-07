//! Deferred operations (AX-SPEC-INTELLIGENCE-001 P12.A, plan decision 3).
//!
//! The Learned Memory operations that spec section 6.4 proposes and that
//! depend on phases owner decision OD-26 deferred (the feasibility gate is
//! `not_measured`) are records here, not tools: no clap subcommand, no
//! schema value and no route exists for them. A call that names one
//! answers [`DEFERRED_ERROR`] (`unsupported`: CLI exit 3, HTTP 501) with
//! [`DeferredOperation::message`], so the caller learns why and where it is
//! planned instead of meeting a fabricated command.
//!
//! Pure data: no I/O, no dependency.

use crate::ErrorCode;

/// The error code a call of a deferred operation answers.
pub const DEFERRED_ERROR: ErrorCode = ErrorCode::Unsupported;

/// The reason of the operations that wait for a measured learned model.
pub const FEASIBILITY_NOT_MEASURED: &str = "feasibility not measured (OD-26)";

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
pub const ENABLE_DISABLE_REASON: &str = "machine decides, project restricts (ADR-007): learned memory is switched on in the machine configuration and AX Admin (P13.A), not by an agent call";

/// Why there is no `doctor`.
pub const DOCTOR_REASON: &str =
    "not built: `status` and `hardware` report what a doctor would (P12 decision 3)";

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
    learned("doctor", "learned-memory doctor", "P12.A", DOCTOR_REASON),
];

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

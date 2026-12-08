//! One error type for every registry operation.

use crate::model::Scope;

/// Why a registry operation was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("agent {id} already exists in the {scope} scope")]
    AlreadyExists { id: String, scope: Scope },
    /// Something was not found. The caller names its kind (`agent`,
    /// `workflow`, `workflow run`, `schedule`, `run`, ...) and the text says
    /// `{kind} {id} was not found` (10-R11 S1). The kind is never guessed from
    /// the id: an id the user typed may hold a space (10-R12 S2). An empty
    /// kind is for a thing that has no id, such as `the claude executable`.
    /// Build one with [`Error::not_found`].
    #[error("{} was not found", named(kind, id))]
    NotFound { kind: &'static str, id: String },
    #[error("agent is at version {current}; the save was based on version {based_on}")]
    Conflict { current: i64, based_on: i64 },
    #[error("invalid definition: {0}")]
    Invalid(String),
    #[error("{field} of agent {agent} would grant more than a lower layer allows")]
    Widens { field: String, agent: String },
    #[error("parent cycle: {}", .0.join(" -> "))]
    Cycle(Vec<String>),
    #[error("parent chain of agent {0} is longer than {max}", max = crate::resolve::MAX_CHAIN)]
    ChainTooLong(String),
    #[error("{kind} {id} does not exist")]
    MissingReference { kind: String, id: String },
    #[error("agent {0} is not archived")]
    NotArchived(String),
    #[error("agent {0} is archived")]
    Archived(String),
    #[error("agent {id} is still referenced by {}", .dependents.join(", "))]
    Referenced { id: String, dependents: Vec<String> },
    #[error("storage: {0}")]
    Storage(String),
    #[error("a run cannot go from {from} to {to}")]
    InvalidTransition { from: String, to: String },
    #[error("run {0} is owned by another worker or a newer claim")]
    StaleWorker(String),
    #[error("orchestration is off: {0}")]
    Disabled(String),
    #[error("blocked: this runtime cannot enforce {}", .0.join(", "))]
    Blocked(Vec<String>),
    #[error("{0} is not supported: {1}")]
    Unsupported(String, String),
    /// Every worker slot is taken: the run stays queued.
    #[error("at capacity: {0}")]
    AtCapacity(String),
    /// No runtime on this machine can execute the run's vendor; refused when
    /// the run is queued (SPEC-05 X5).
    #[error("failed: {0}")]
    NoRuntime(String),
    /// The gate refused the caller this operation (SPEC-05 X13).
    #[error("{0}")]
    Refused(String),
    /// A create of a schedule or workflow whose id is taken (SPEC-07 U4).
    #[error("exists: {kind} {id} is stored already; choose another id")]
    Exists { kind: String, id: String },
    /// A save based on a version that is no longer the stored one (SPEC-07 U4).
    #[error("conflict: {kind} {id} is at version {current}; the save was based on version {based_on}. Reload it and compare")]
    Changed {
        kind: String,
        id: String,
        current: i64,
        based_on: i64,
    },
    /// A schedule's own safeguard held a fire back before anything was
    /// stored (SPEC-09 U6, C6): `outcome` is `cooldown` or `rate_limited`.
    #[error("{reason}")]
    Throttled { outcome: String, reason: String },
    /// A workflow run moved on before this step could start its node: it
    /// was cancelled or ended, or the node no longer waits to start
    /// (SPEC-10 U6). Nothing was stored.
    #[error("workflow run {run} moved on: node {node} can no longer start")]
    Moved { run: String, node: String },
    /// A workflow with problems, every one of them (SPEC-10 U4).
    #[error("the workflow has {} {}: {}", .0.len(), if .0.len() == 1 { "problem" } else { "problems" }, crate::workflow::joined(.0))]
    Problems(Vec<crate::workflow::Problem>),
    /// A delete of something a schedule starts (SPEC-10 U8).
    #[error("{kind} {id} is started by schedule {}; delete the schedule or point it at another {kind} first", .schedules.join(", "))]
    Targeted {
        kind: String,
        id: String,
        schedules: Vec<String>,
    },
    /// A request that is not well-formed; the text says what is wrong.
    #[error("{0}")]
    Request(String),
    /// A delete of something a run still uses (SPEC-07 U4).
    #[error("{kind} {id} has the active run {run}; cancel it before deleting")]
    Active {
        kind: String,
        id: String,
        run: String,
    },
}

impl From<sqlx::Error> for Error {
    fn from(error: sqlx::Error) -> Self {
        let message = error.to_string();
        // A busy error is counted for the health model (SPEC-11 U5).
        ax_utils::sqlite_busy::note(&message);
        Error::Storage(message)
    }
}

impl Error {
    /// `{kind} {id} was not found`: the kind is the caller's, never read
    /// from the id (10-R12 S2).
    pub fn not_found(kind: &'static str, id: impl Into<String>) -> Self {
        Error::NotFound {
            kind,
            id: id.into(),
        }
    }
}

/// What a [`Error::NotFound`] names: its kind, then its id.
fn named(kind: &str, id: &str) -> String {
    if kind.is_empty() {
        id.to_string()
    } else {
        format!("{kind} {id}")
    }
}

/// The result of a registry operation.
pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_error_says_what_and_which() {
        let cases = [
            (
                Error::AlreadyExists {
                    id: "a".into(),
                    scope: Scope::Global,
                },
                "agent a already exists in the global scope",
            ),
            (
                Error::AlreadyExists {
                    id: "a".into(),
                    scope: Scope::Project,
                },
                "agent a already exists in the project scope",
            ),
            (Error::not_found("agent", "a"), "agent a was not found"),
            (
                Error::Conflict {
                    current: 3,
                    based_on: 2,
                },
                "agent is at version 3; the save was based on version 2",
            ),
            (Error::Invalid("x".into()), "invalid definition: x"),
            (
                Error::Widens {
                    field: "budget.maxTurns".into(),
                    agent: "kid".into(),
                },
                "budget.maxTurns of agent kid would grant more than a lower layer allows",
            ),
            (
                Error::Cycle(vec!["b".into(), "a".into(), "b".into()]),
                "parent cycle: b -> a -> b",
            ),
            (
                Error::ChainTooLong("a9".into()),
                "parent chain of agent a9 is longer than 8",
            ),
            (
                Error::MissingReference {
                    kind: "skill".into(),
                    id: "x".into(),
                },
                "skill x does not exist",
            ),
            (Error::NotArchived("a".into()), "agent a is not archived"),
            (Error::Archived("a".into()), "agent a is archived"),
            (
                Error::Referenced {
                    id: "a".into(),
                    dependents: vec!["b".into(), "c".into()],
                },
                "agent a is still referenced by b, c",
            ),
            (Error::Storage("disk".into()), "storage: disk"),
            (
                Error::Exists {
                    kind: "schedule".into(),
                    id: "s".into(),
                },
                "exists: schedule s is stored already; choose another id",
            ),
            (
                Error::Changed {
                    kind: "workflow".into(),
                    id: "w".into(),
                    current: 3,
                    based_on: 2,
                },
                "conflict: workflow w is at version 3; the save was based on version 2. Reload it and compare",
            ),
            (
                Error::Active {
                    kind: "workflow".into(),
                    id: "w".into(),
                    run: "wr-1".into(),
                },
                "workflow w has the active run wr-1; cancel it before deleting",
            ),
            (
                Error::Moved {
                    run: "wr-1".into(),
                    node: "build".into(),
                },
                "workflow run wr-1 moved on: node build can no longer start",
            ),
        ];
        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
        assert_eq!(
            Error::from(sqlx::Error::RowNotFound),
            Error::Storage(sqlx::Error::RowNotFound.to_string())
        );
    }

    /// 10-R11 S1: a not-found names the kind that is missing; 10-R12 S2:
    /// the kind is the caller's, so an id with a space keeps it.
    #[test]
    fn a_not_found_names_its_kind() {
        let cases = [
            ("agent", "nosuch", "agent nosuch was not found"),
            ("agent", "reviewer@9", "agent reviewer@9 was not found"),
            ("agent", "my agent", "agent my agent was not found"),
            ("agent", "workflow x", "agent workflow x was not found"),
            ("workflow", "nosuch", "workflow nosuch was not found"),
            ("workflow", "nosuch@3", "workflow nosuch@3 was not found"),
            ("workflow", "my flow", "workflow my flow was not found"),
            ("workflow run", "wr-1", "workflow run wr-1 was not found"),
            ("schedule", "nosuch", "schedule nosuch was not found"),
            ("run", "r-1", "run r-1 was not found"),
            ("event", "e-1", "event e-1 was not found"),
            ("vendor", "nobody", "vendor nobody was not found"),
            (
                "workflow template",
                "site",
                "workflow template site was not found",
            ),
            (
                "node",
                "build of workflow run wr-1",
                "node build of workflow run wr-1 was not found",
            ),
            (
                "",
                "the claude executable",
                "the claude executable was not found",
            ),
        ];
        for (kind, id, text) in cases {
            assert_eq!(Error::not_found(kind, id).to_string(), text);
        }
    }
}

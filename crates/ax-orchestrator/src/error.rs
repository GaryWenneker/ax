//! One error type for every registry operation.

use crate::model::Scope;

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Error {
    #[error("agent {id} already exists in the {scope} scope")]
    AlreadyExists { id: String, scope: Scope },
    #[error("agent {0} was not found")]
    NotFound(String),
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
}

impl From<sqlx::Error> for Error {
    fn from(error: sqlx::Error) -> Self {
        Error::Storage(error.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

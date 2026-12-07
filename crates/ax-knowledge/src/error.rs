//! Errors of the knowledge layer.

use std::fmt;

use ax_utils::errors::AxError;

/// What went wrong. The variants map onto the ADR-002 error taxonomy used by
/// the surfaces (P06-R04): `Prohibited` and `Unauthorised` are refusals,
/// `Busy` is retryable, the rest are failures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KnowledgeError {
    /// Learned memory is switched off for this project, or the operation is
    /// never allowed in this phase (external transfer).
    Prohibited(String),
    /// The caller's scope does not cover the project or the record.
    Unauthorised(String),
    /// Bad input, or a store that belongs to another project.
    Invalid(String),
    /// No such record, conflict or run.
    NotFound(String),
    /// Another run holds the project lock.
    Busy(String),
    /// A configured quota would be exceeded.
    Quota(String),
    /// SQLite failed.
    Storage(String),
    /// The file system failed.
    Io(String),
}

impl KnowledgeError {
    /// The stable error code for surfaces and JSON output.
    pub fn code(&self) -> &'static str {
        match self {
            KnowledgeError::Prohibited(_) => "prohibited",
            KnowledgeError::Unauthorised(_) => "unauthorised",
            KnowledgeError::Invalid(_) => "invalid",
            KnowledgeError::NotFound(_) => "not_found",
            KnowledgeError::Busy(_) => "busy",
            KnowledgeError::Quota(_) => "quota",
            KnowledgeError::Storage(_) => "storage",
            KnowledgeError::Io(_) => "io",
        }
    }

    fn message(&self) -> &str {
        match self {
            KnowledgeError::Prohibited(m)
            | KnowledgeError::Unauthorised(m)
            | KnowledgeError::Invalid(m)
            | KnowledgeError::NotFound(m)
            | KnowledgeError::Busy(m)
            | KnowledgeError::Quota(m)
            | KnowledgeError::Storage(m)
            | KnowledgeError::Io(m) => m,
        }
    }
}

impl fmt::Display for KnowledgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code(), self.message())
    }
}

impl std::error::Error for KnowledgeError {}

impl From<sqlx::Error> for KnowledgeError {
    fn from(error: sqlx::Error) -> Self {
        KnowledgeError::Storage(error.to_string())
    }
}

impl From<std::io::Error> for KnowledgeError {
    fn from(error: std::io::Error) -> Self {
        KnowledgeError::Io(error.to_string())
    }
}

impl From<serde_json::Error> for KnowledgeError {
    fn from(error: serde_json::Error) -> Self {
        KnowledgeError::Storage(format!("corrupt stored value: {error}"))
    }
}

impl From<AxError> for KnowledgeError {
    fn from(error: AxError) -> Self {
        match error {
            AxError::LockUnavailable(message) => KnowledgeError::Busy(message),
            AxError::File(file) => KnowledgeError::Io(file.to_string()),
            other => KnowledgeError::Storage(other.to_string()),
        }
    }
}

/// Result of the knowledge layer.
pub type Result<T> = std::result::Result<T, KnowledgeError>;

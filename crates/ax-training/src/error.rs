//! Errors of the training layer. The codes are the ones
//! `ax_knowledge::KnowledgeError` uses, so the surfaces (P08-R04) map both
//! the same way (ADR-002 taxonomy), plus `revoked` (P14-R05): a draft
//! adapter whose dataset was revoked is refused on read. Only
//! [`crate::package::read_adapter_manifest`] returns it, and no surface
//! reads adapters yet; a surface that does maps it as `prohibited`
//! ([`TrainingError::surface_code`]).

use std::fmt;

use ax_knowledge::KnowledgeError;
use ax_utils::errors::AxError;

/// The `busy` text: another training job of this project holds the run
/// lock. The lock is released when that process ends, so waiting is the
/// remedy.
pub const TRAINING_BUSY_TEXT: &str =
    "another training job of this project is running; try again when it finishes";

/// What went wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrainingError {
    /// Training is off (learned memory off, training off, no trainer), or
    /// the operation is never allowed in this phase (external training).
    Prohibited(String),
    /// The caller's scope does not cover the project.
    Unauthorised(String),
    /// Bad input: config, descriptor, protocol line, transition, duplicate
    /// job, or a store that belongs to another project.
    Invalid(String),
    /// No such job, model or dataset.
    NotFound(String),
    /// Another job holds the project's run lock, or is already active.
    Busy(String),
    /// A configured limit would be exceeded.
    Quota(String),
    /// The adapter carries a revocation marker (P14-R05, plan decision 9).
    Revoked(String),
    /// SQLite failed.
    Storage(String),
    /// The file system or a process failed.
    Io(String),
}

impl TrainingError {
    /// The stable error code for surfaces and JSON output.
    pub fn code(&self) -> &'static str {
        match self {
            TrainingError::Prohibited(_) => "prohibited",
            TrainingError::Unauthorised(_) => "unauthorised",
            TrainingError::Invalid(_) => "invalid",
            TrainingError::NotFound(_) => "not_found",
            TrainingError::Busy(_) => "busy",
            TrainingError::Quota(_) => "quota",
            TrainingError::Revoked(_) => "revoked",
            TrainingError::Storage(_) => "storage",
            TrainingError::Io(_) => "io",
        }
    }

    /// The code in the knowledge layer's set, for surfaces that map codes
    /// with `ErrorCode::from_knowledge_code`: `revoked` is `prohibited`
    /// (the adapter may not be used); every other code is itself.
    pub fn surface_code(&self) -> &'static str {
        match self {
            TrainingError::Revoked(_) => "prohibited",
            other => other.code(),
        }
    }

    /// The message without the code.
    pub fn message(&self) -> &str {
        match self {
            TrainingError::Prohibited(m)
            | TrainingError::Unauthorised(m)
            | TrainingError::Invalid(m)
            | TrainingError::NotFound(m)
            | TrainingError::Busy(m)
            | TrainingError::Quota(m)
            | TrainingError::Revoked(m)
            | TrainingError::Storage(m)
            | TrainingError::Io(m) => m,
        }
    }
}

impl fmt::Display for TrainingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code(), self.message())
    }
}

impl std::error::Error for TrainingError {}

impl From<KnowledgeError> for TrainingError {
    fn from(error: KnowledgeError) -> Self {
        match error {
            KnowledgeError::Prohibited(m) => TrainingError::Prohibited(m),
            KnowledgeError::Unauthorised(m) => TrainingError::Unauthorised(m),
            KnowledgeError::Invalid(m) => TrainingError::Invalid(m),
            KnowledgeError::NotFound(m) => TrainingError::NotFound(m),
            KnowledgeError::Busy(m) => TrainingError::Busy(m),
            KnowledgeError::Quota(m) => TrainingError::Quota(m),
            KnowledgeError::Storage(m) => TrainingError::Storage(m),
            KnowledgeError::Io(m) => TrainingError::Io(m),
        }
    }
}

impl From<sqlx::Error> for TrainingError {
    fn from(error: sqlx::Error) -> Self {
        TrainingError::Storage(error.to_string())
    }
}

/// An I/O error keeps its message, never a path (`std::io::Error` carries
/// none itself).
impl From<std::io::Error> for TrainingError {
    fn from(error: std::io::Error) -> Self {
        TrainingError::Io(error.to_string())
    }
}

impl From<serde_json::Error> for TrainingError {
    fn from(error: serde_json::Error) -> Self {
        TrainingError::Invalid(format!("malformed JSON: {error}"))
    }
}

/// Error texts may reach remote callers, so they carry no local path: the
/// lock error becomes [`TRAINING_BUSY_TEXT`] and a file error keeps its
/// message without its path. The full text goes to the local debug log.
impl From<AxError> for TrainingError {
    fn from(error: AxError) -> Self {
        ax_utils::logger::log_debug(&format!("training: {error}"));
        match error {
            AxError::LockUnavailable(_) => TrainingError::Busy(TRAINING_BUSY_TEXT.to_string()),
            AxError::File(file) => TrainingError::Io(file.message),
            other => TrainingError::Storage(other.to_string()),
        }
    }
}

/// Result of the training layer.
pub type Result<T> = std::result::Result<T, TrainingError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_mirror_the_knowledge_layer() {
        let pairs = [
            (KnowledgeError::Prohibited("x".into()), "prohibited"),
            (KnowledgeError::Unauthorised("x".into()), "unauthorised"),
            (KnowledgeError::Invalid("x".into()), "invalid"),
            (KnowledgeError::NotFound("x".into()), "not_found"),
            (KnowledgeError::Busy("x".into()), "busy"),
            (KnowledgeError::Quota("x".into()), "quota"),
            (KnowledgeError::Storage("x".into()), "storage"),
            (KnowledgeError::Io("x".into()), "io"),
        ];
        for (knowledge, code) in pairs {
            assert_eq!(knowledge.code(), code);
            assert_eq!(TrainingError::from(knowledge).code(), code);
        }
        let busy = TrainingError::from(AxError::LockUnavailable("/secret/path/ax.lock".into()));
        assert_eq!(busy.code(), "busy");
        assert!(!busy.to_string().contains("/secret"));
    }

    #[test]
    fn revoked_is_its_own_code_and_surfaces_as_prohibited() {
        let revoked = TrainingError::Revoked("the adapter is revoked".into());
        assert_eq!(revoked.code(), "revoked");
        assert_eq!(revoked.surface_code(), "prohibited");
        assert_eq!(revoked.message(), "the adapter is revoked");
        let busy = TrainingError::Busy("x".into());
        assert_eq!(busy.surface_code(), busy.code());
    }
}

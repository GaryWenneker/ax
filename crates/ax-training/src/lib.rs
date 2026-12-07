//! Optional learned-memory training plumbing (spec AX-SPEC-INTELLIGENCE-001,
//! phase P08, under owner decision OD-26).
//!
//! What this crate is and is not:
//!
//! - **No ML dependency.** The trainer is an external program that ax runs
//!   with an argv list (never a shell), a JSON request on stdin and
//!   newline-delimited JSON events on stdout ([`protocol`]). Nothing here
//!   links a model runtime, downloads a model or opens a network
//!   connection.
//! - **Off by default.** Training runs only when learned memory is enabled
//!   (the P06 gate, `ax_knowledge::config`), `learnedMemory.training.enabled`
//!   is true in the **machine** config and a trainer command is configured
//!   there; a project may only restrict ([`config`], ADR-007). External
//!   training is always denied in P08.
//! - **Draft only.** A finished job produces an adapter manifest whose only
//!   possible state is `draft` ([`package`]). Nothing reads it for
//!   inference and there is no activation path; P09 owns the registry.
//!
//! Layout:
//! - [`config`]: `learnedMemory.training` and the training gate.
//! - [`protocol`]: the versioned trainer protocol (request, events).
//! - [`hardware`]: hardware discovery and per-method support states.
//! - [`models`]: allowed base model descriptors and their validation.
//! - [`package`]: the draft adapter manifest and artifact checksums.
//! - [`jobs`]: job ids, states and transitions, and the per-project job
//!   store (`<learned-memory>/<project>/jobs/jobs.db`).
//! - [`evaluation`]: the evaluation contract, the retrieval baseline and
//!   the feasibility record (P08.H; `not_measured` under OD-26).
//! - [`runner`]: runs a job (spawn, protocol, limits, cancellation,
//!   recovery, packaging), and the registry of the jobs this process
//!   supervises ([`runner::supervisor`]), which a process stops and records
//!   before it exits ([`shutdown_supervised`]).
//! - [`service`]: the one service behind `ax learned-memory hardware |
//!   train | evaluate | feasibility` and the matching `ax_learned_memory`
//!   actions (gates, authorisation, defaults, background start).
//! - [`error`]: the error type, with the knowledge layer's codes.
//!
//! The runner (spawn, limits, cancellation; P08-R02), the evaluation
//! contract (P08-R03) and the surfaces (P08-R04) build on these.

/// A closed set of names stored as text. Generates `ALL`, `as_str`, `parse`
/// and `Display`; serde uses the same names. (The same shape as the macro
/// in `ax_knowledge::model`, which is not exported.)
macro_rules! string_enum {
    (
        $(#[$meta:meta])*
        pub enum $name:ident {
            $( $(#[$vmeta:meta])* $variant:ident => $text:literal ),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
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

pub mod config;
pub mod error;
pub mod evaluation;
pub mod hardware;
pub mod jobs;
pub mod models;
pub mod package;
pub mod protocol;
pub mod runner;
pub mod service;

pub use config::{
    current_training_gate, load_training_config, resolve_training_config, training_gate,
    LoadedTrainingConfig, TrainerCommand, TrainingConfig, TrainingGate, TrainingLimits,
};
pub use error::{Result, TrainingError, TRAINING_BUSY_TEXT};
pub use evaluation::{
    default_evaluations_dir, evaluate_with_baseline, read_feasibility, read_report,
    record_feasibility, run_retrieval_baseline, write_report, BaselineConfig, EvaluationReport,
    EvaluationSet, FeasibilityRecord, FeasibilityState, SystemResult, SystemStatus,
};
pub use hardware::{
    discover, discover_cached, support, support_all, GpuInfo, HardwareReport, MethodSupport,
    SupportState, UnsupportedReason,
};
pub use jobs::model::{
    is_job_id, transition, FailureReason, JobEvent, JobEventKind, JobRecord, JobSpec, JobState,
};
pub use jobs::store::{default_jobs_dir, JobFilter, JobStore, RunLock, TransitionDetail};
pub use models::{BaseModelDescriptor, ModelFormat, KNOWN_LICENCES};
pub use package::{
    checksum_path, package_adapter, read_adapter_manifest, write_adapter_manifest, AdapterInput,
    AdapterManifest, AdapterState, ArtifactRef, Checksum,
};
pub use protocol::{
    parse_event, ControlMessage, DatasetInputs, Event, Hyperparameters, RequestLimits,
    TrainRequest, TrainingMethod, MAX_EVENT_LINE_BYTES, PROTOCOL_VERSION,
};
pub use runner::{
    active_supervised, cancel_job, recover, run_job, shutdown_supervised, CancelOutcome,
    CancelToken, DatasetSource, DatasetVerdict, JobOutcome, P07Datasets, RecoveryReport, RunHooks,
    RunObserver, RunOptions, RunRequest, RunUpdate,
};
pub use service::{
    EvaluateResult, FeasibilityResult, HardwareResult, TrainInput, TrainPlan, TrainStarted,
    TrainStatusResult,
};

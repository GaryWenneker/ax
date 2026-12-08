//! Agent registry: the definition of an agent, its revisions, and how layers
//! (parents, a project override, a vendor override) resolve into one agent.
//!
//! Every operation is a function over a pool. Nothing runs by itself: a run
//! starts only when a caller claims it and calls [`exec::execute`], and only
//! with `orchestration.enabled` set.

#![forbid(unsafe_code)]

/// Five-field cron expressions in a timezone.
pub mod cron;
/// Schedules in plain language, shared by the CLI and the admin.
pub mod describe;
mod error;
/// Events and event triggers with loop protection.
pub mod events;
/// Execution of a claimed run through a runtime.
pub mod exec;
/// Who may do what: operation classes and identities (SPEC-05 X12, X13).
pub mod gate;
/// The one health model: module, service, components, runtimes, database
/// and run counts, each from runtime evidence (SPEC-11 U5).
pub mod health;
mod model;
/// Limits and the rule that a higher layer only narrows them.
pub mod narrow;
/// Each hot read uses its index (SPEC-11 U8).
#[cfg(test)]
mod plans;
/// Policy agents as the one definition store (SPEC-04).
pub mod policy_view;
/// Layers and how they merge into one agent.
pub mod resolve;
/// Runs: state machine, queue, leases, kill switch, audit.
pub mod runs;
/// Schedules and the scheduler tick.
pub mod schedule;
mod schema;
/// The orchestration service: supervisor, lease, components, worker pool.
pub mod service;
/// The optional module: on or off, its settings, and its transitions.
pub mod settings;
/// Event sources ax watches itself: specs, plans, memory, Git.
pub mod sources;
mod store;
/// Vendor file generation with ownership tracking.
pub mod sync;
/// Built-in agent templates.
pub mod templates;
mod validate;
/// Vendor adapters and the capability matrix.
pub mod vendor;
/// Workflows: several agents in a validated graph.
pub mod workflow;
/// YAML import and export of definitions.
pub mod yaml;

/// The shared redactor (`ax_utils::redact`). Every free-text column the
/// orchestrator stores passes it at the storage boundary (SPEC-05 X1).
pub use ax_utils::redact::redact_text as redact;
pub use error::{Error, Result};
pub use model::*;
pub use resolve::{LayerKind, LayerRef, ResolvedAgent};
pub use schema::{
    ensure_schema, has_tables, hold_schema, recheck_schema, schema_version, stored_view,
    SCHEMA_VERSION,
};
pub use settings::{
    orchestration_enabled, orchestration_enabled_from, Access, ConfigFiles, ModuleSource,
    ModuleStatus, ModuleWatch, Transition,
};
pub use store::{AgentRecord, Dependent, Preview, RefKind, Registry};
pub use validate::definition as validate_definition;
pub use validate::{MAX_DESCRIPTION, MAX_INSTRUCTIONS, MAX_NAME, MAX_RETRIES};

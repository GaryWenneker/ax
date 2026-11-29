//! Agent registry: the definition of an agent, its revisions, and how layers
//! (parents, a project override, a vendor override) resolve into one agent.
//!
//! Every operation is a function over a pool. Nothing here starts a task,
//! a process or a schedule.

#![forbid(unsafe_code)]

mod error;
mod model;
/// Limits and the rule that a higher layer only narrows them.
pub mod narrow;
/// Layers and how they merge into one agent.
pub mod resolve;
mod schema;
mod settings;
mod store;
mod validate;

pub use error::{Error, Result};
pub use model::*;
pub use resolve::{LayerKind, LayerRef, ResolvedAgent};
pub use schema::ensure_schema;
pub use settings::{orchestration_enabled, orchestration_enabled_from};
pub use store::{AgentRecord, Dependent, RefKind, Registry};
pub use validate::{MAX_DESCRIPTION, MAX_INSTRUCTIONS, MAX_NAME, MAX_RETRIES};

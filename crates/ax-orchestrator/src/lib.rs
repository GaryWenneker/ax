//! Agent registry: the definition of an agent, its revisions, and how layers
//! (parents, a project override, a vendor override) resolve into one agent.
//!
//! Every operation is a function over a pool. Nothing here starts a task,
//! a process or a schedule.

pub mod error;
pub mod model;
pub mod narrow;
pub mod resolve;
pub mod schema;
pub mod settings;
pub mod store;
pub mod validate;

pub use error::{Error, Result};
pub use model::*;
pub use resolve::{LayerKind, LayerRef, ResolvedAgent};
pub use schema::ensure_schema;
pub use settings::{orchestration_enabled, orchestration_enabled_from};
pub use store::{AgentRecord, Dependent, RefKind, Registry};

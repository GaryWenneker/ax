//! Training jobs (P08.D/E, plan decision 5): ids, states and transitions
//! ([`model`]), the versioned schema ([`schema`]) and the per-project job
//! store ([`store`]) at `<learned-memory>/<project dir>/jobs/jobs.db`.
//!
//! The runner (P08-R02) drives a job through the store; this module holds
//! no process code.

pub mod model;
pub mod schema;
pub mod store;

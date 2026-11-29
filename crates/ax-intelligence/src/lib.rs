//! AX Intelligence. Contract: docs/specs/ax-intelligence/SPEC.md.
//!
//! Nothing here runs unless `intelligence.enabled` is true in the user's
//! configuration. A model receives text and a JSON schema, and returns data
//! that is validated and never executed.

pub mod actions;
pub mod assemble;
pub mod budget;
pub mod cache;
pub mod capability;
pub mod config;
pub mod contract;
pub mod credentials;
pub mod dispatch;
pub mod endpoint;
pub mod engine;
pub mod error;
pub mod evaluation;
pub mod jobs;
pub mod learning;
pub mod policy;
pub mod privacy;
pub mod proposals;
pub mod provider;
pub mod router;
pub mod runner;
pub mod runtime;
pub mod shared;
pub mod storage;

pub use contract::CONTRACT_VERSION;
pub use error::IntelligenceError;

//! `ax-bench`: the AX intelligence benchmark and release gates
//! (AX-SPEC-INTELLIGENCE-001 P15, baseline under OD-26).
//!
//! A development tool, not an agent capability (plan decision 2): it is not
//! published, no shipped crate depends on it, and it adds nothing to MCP,
//! the CLI, REST or `tools/list`. The learned-memory `benchmark` operation
//! and the admin `benchmarks` section stay deferred. Its data lives under
//! `benchmarks/intelligence/` (see the README there for the pre-registration
//! protocol).
//!
//! Module owners (rounds of `plans/P15-plan.md`):
//! - R01: [`schema`], [`arms`], [`gates`] (schema, verdicts, evaluation
//!   rule) and the held-out guard in [`load`];
//! - R05: [`load`] (fixture materialisation), [`arms`] runners, [`retrieval`];
//! - R06: [`transport`], [`overhead`], [`fallback`];
//! - R07: [`answer`], [`leakage`], [`resources`], [`env`];
//! - R08: [`gates`] (gate file, inputs collector);
//! - R09: [`report`];
//! - P15-C01a: [`frozen`] (the dataset freeze, SV-F03).

pub mod answer;
pub mod arms;
pub mod env;
pub mod fallback;
pub mod frozen;
pub mod gates;
pub mod leakage;
pub mod load;
pub mod overhead;
pub mod report;
pub mod resources;
pub mod retrieval;
pub mod schema;
pub mod transport;

pub use arms::{ArmId, ArmSpec, ABSTAIN_MIN_SCORE, PREREGISTERED_ARMS};
pub use gates::{GateFile, GateId, GateInputs, GateKind, GatesReport, Verdict};
pub use load::{LoadError, HELDOUT_ENV};
pub use schema::{Case, CaseFile, Category, FixtureManifest, Split};

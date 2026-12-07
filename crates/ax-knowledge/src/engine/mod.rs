//! The consolidation engine (P06-R03; spec P06.C–F, plan decisions 4–9).
//!
//! [`consolidate`] reads [`crate::sources::Source`]s and writes derived
//! records through the store's [`crate::store::Batch`] API:
//!
//! - [`run`]: orchestration: lock, cursor pages in batches with
//!   checkpoints, reconciliation of each source's id/revision listing,
//!   exact refresh, analysis, report; resume after interruption; dry run.
//! - [`extract`]: source row → candidate record: normalised statement,
//!   canonical id (one record per statement, lineage merged), support
//!   (verification, classification, access, training permission, validity).
//! - [`classify`]: verification, quality flags and training eligibility
//!   (decision 7); agent claims are never verified; external transfer is
//!   asserted denied.
//! - [`secrets`]: the secret filter (decision 8); a hit is quarantined
//!   without text.
//! - [`conflict`]: contradicting directives open a conflict (never merged).
//! - [`dedup`]: near-duplicates are linked (never merged), bounded.
//! - [`invalidate`]: detaching sources, invalidation, supersession,
//!   staleness (decision 6).
//! - [`lineage`]: the run's view of the lineage table.
//!
//! Source text is data (T3): nothing here renders a statement into an
//! instruction or prompt, and events, conflict reasons and reports carry
//! ids, names and counts only. The engine opens no network connection.

pub mod classify;
pub mod conflict;
pub mod dedup;
pub mod extract;
pub mod invalidate;
pub mod lineage;
pub mod run;
pub mod secrets;

pub use run::{consolidate, KindCounts, RunOptions, RunReport};

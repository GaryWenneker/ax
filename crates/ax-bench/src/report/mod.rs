//! The benchmark report (P15.H, plan decision 9). Owned by round R09,
//! which fills the strongest baseline, the inconclusive rule, the
//! bottlenecks and the Markdown text. R01 fixes the report record, which
//! is compatible with `ax_training::evaluation::EvaluationReport` in that
//! every arm result is an `ax_training` [`SystemResult`].
//!
//! - [`json`]: `report.json` / `benchmarks/intelligence/results/<sha>.json`.
//! - [`markdown`]: `REPORT.md`.

pub mod json;
pub mod markdown;

use std::collections::BTreeMap;

use ax_training::evaluation::{Interval, SystemResult};
use serde::{Deserialize, Serialize};

use crate::arms::ArmId;
use crate::env::Environment;
use crate::gates::GatesReport;
use crate::schema::{Category, Split};

/// Version of [`BenchReport`].
pub const REPORT_SCHEMA_VERSION: u32 = 1;

/// One arm's result on one split, overall (`category: None`) or for one
/// category.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArmResult {
    pub arm: ArmId,
    pub split: Split,
    pub category: Option<Category>,
    /// `system` is [`ArmId::system_name`].
    pub result: SystemResult,
}

/// The strongest pre-registered arm of a category on held-out MRR.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrongestBaseline {
    pub category: Category,
    pub arm: ArmId,
    pub mrr: f64,
    pub n: u64,
    pub ci95: Option<Interval>,
    /// True when its lead over the runner-up has a CI that includes 0;
    /// nothing is claimed on an inconclusive result (plan decision 7).
    pub inconclusive: bool,
}

/// A previously-seen set (`coding.json`, `graph-discovery-independent.json`),
/// reported on its own and never pooled with the fixture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreviouslySeenResult {
    pub set: String,
    pub path: String,
    pub why_previously_seen: String,
    pub results: Vec<SystemResult>,
}

/// A metric or system that was not measured, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotMeasuredItem {
    pub item: String,
    pub reason: String,
    /// The owner decision or finding behind it (OD-26, P15-F05, ...).
    pub decided_by: Option<String>,
    /// True for DEFERRED items (P15.D) rather than merely unmeasured ones.
    pub deferred: bool,
}

/// A measured bottleneck with a proposed corrective item, never a fix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bottleneck {
    pub rank: u32,
    pub summary: String,
    pub evidence: String,
    pub proposed_corrective_item: String,
}

/// The whole report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchReport {
    pub schema_version: u32,
    pub environment: Environment,
    /// The recorded configuration (seed, repetitions, threshold, ...).
    pub config: BTreeMap<String, String>,
    /// File or set -> `blake3:<hex>` (manifest, case files, gate file).
    pub dataset_hashes: BTreeMap<String, String>,
    /// Always true for fixture-v1; the report says the data is synthetic
    /// and labelled by one model family.
    pub synthetic_data: bool,
    pub arms: Vec<ArmResult>,
    pub strongest_baseline: Vec<StrongestBaseline>,
    pub previously_seen: Vec<PreviouslySeenResult>,
    pub not_measured: Vec<NotMeasuredItem>,
    pub gates: Option<GatesReport>,
    pub bottlenecks: Vec<Bottleneck>,
    /// Commands that reproduce the run.
    pub reproduction: Vec<String>,
}

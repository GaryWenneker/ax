//! Comparative evaluation and the feasibility record (spec P08.H, plan
//! decision 8, under owner decision OD-26).
//!
//! - [`contract`]: the evaluation set (one P07 dataset's held-out
//!   partition), per-system results and the evaluation report stored at
//!   `<learned-memory>/<project>/evaluations/<eval_id>.json`. A report holds
//!   ids, counts, metrics and configuration only, never question or answer
//!   text, so any project reader may see it.
//! - [`metrics`]: Recall@k (k in 1, 3, 5, 10), MRR, evidence coverage,
//!   abstention precision and recall, latency P50/P95, and deterministic
//!   bootstrap 95% confidence intervals (spec §7; the feasibility gate asks
//!   to validate statistical uncertainty).
//! - [`baseline`]: the retrieval baseline, the one system measurable in
//!   P08: the existing ax memory recall over the project's `ax.db`, scored
//!   against the knowledge lineage of each item's evidence.
//! - [`feasibility`]: the feasibility record
//!   (`evaluations/feasibility.json`). Under OD-26 it can only be
//!   `not_measured`: any other state needs a measured learned-side result,
//!   and nothing in P08 measures one.
//!
//! Nothing here trains, downloads or opens a network connection, and the
//! training gate does not apply: the baseline only reads data already on
//! the machine, behind the learned-memory gate (P06).

pub mod baseline;
pub mod contract;
pub mod feasibility;
pub mod metrics;

use std::path::PathBuf;

use ax_knowledge::ProjectKey;

use crate::error::Result;

/// Directory of the evaluation reports under the project directory.
pub const EVALUATIONS_DIR: &str = "evaluations";

/// `<home>/.ax/learned-memory/<project dir>/evaluations`.
pub fn default_evaluations_dir(project: &ProjectKey) -> Result<PathBuf> {
    Ok(ax_knowledge::reflection::store::default_project_dir(project)?.join(EVALUATIONS_DIR))
}

pub use baseline::{
    evaluate_with_baseline, memory_sources, run_baseline_with, run_retrieval_baseline,
    score_baseline, BaselineConfig, EvidenceSources, RecallResult, RecalledMemory,
    BASELINE_REVISION, DEFAULT_ABSTAIN_MIN_SCORE, DEFAULT_RECALL_DEPTH,
};
pub use contract::{
    compute_eval_id, is_eval_id, items_hash, list_reports, read_report, select_partition,
    write_report, EvaluationItem, EvaluationReport, EvaluationSet, ItemCounts, SystemResult,
    SystemStatus, EVALUATION_SCHEMA_VERSION, EVAL_ID_PREFIX, LEARNED_NOT_MEASURED_REASON,
    SYSTEM_LEARNED, SYSTEM_RETRIEVAL_BASELINE,
};
pub use feasibility::{
    read_feasibility, record_feasibility, FeasibilityRecord, FeasibilityState, SystemSummary,
    FEASIBILITY_FILE, FEASIBILITY_SCHEMA_VERSION, NOT_MEASURED_DECIDED_BY, NOT_MEASURED_REASON,
};
pub use metrics::{
    bootstrap_interval, compute_retrieval_metrics, percentile_nearest_rank, summarise_latency,
    AbstentionOutcome, BootstrapConfig, Interval, LatencySummary, MetricValue, RankingOutcome,
    RecallAtK, RetrievalMetrics, DEFAULT_BOOTSTRAP_RESAMPLES, DEFAULT_BOOTSTRAP_SEED, MAX_K,
    RECALL_KS,
};

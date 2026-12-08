//! Running the pre-registered arms over the materialised fixture and
//! scoring them (P15.B and P15.C). Owned by round R05, which implements
//! the runner and the scoring with `ax_training::evaluation` metrics (no
//! third metrics implementation, P15-F06). R01 fixes the per-case outcome
//! that R05 produces and R07 (answer metrics, leakage) consumes.

use serde::{Deserialize, Serialize};

use crate::arms::ArmId;
use crate::schema::Category;

/// What one arm delivered for one case. Ids are fixture ids (see
/// [`crate::schema::Case`]), in delivered order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaseOutcome {
    pub case_id: String,
    pub category: Category,
    pub arm: ArmId,
    /// Delivered records, best first, at most `ax_training::evaluation::MAX_K`.
    pub ranked: Vec<String>,
    /// The score of the first delivered record, `None` when nothing was
    /// delivered.
    pub top_score: Option<f64>,
    /// The pre-registered abstention rule ([`crate::arms::should_abstain`]).
    pub abstained: bool,
    /// Delivered records that the case lists as forbidden.
    pub forbidden_hits: Vec<String>,
    /// Bytes of context delivered (ids plus delivered text).
    pub context_bytes: u64,
    pub latency_ms: f64,
}

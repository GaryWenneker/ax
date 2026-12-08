//! Answer-level metrics on what AX delivers (P15.F, plan decision 6).
//! Owned by round R07: evidence coverage, freshness, abstention against
//! [`crate::arms::ABSTAIN_MIN_SCORE`], and context bytes and tokens.
//! Coverage is always reported next to accuracy and abstention.
//!
//! Metrics that need an executive model are never imputed: R01 fixes their
//! names and the reason they are NOT_MEASURED.

/// Metrics that need an executive model; every report lists each as
/// NOT_MEASURED with [`EXECUTIVE_NOT_MEASURED_REASON`], never as 0.
pub const EXECUTIVE_METRICS: [&str; 6] = [
    "factual_correctness",
    "unsupported_claim_rate",
    "contradiction_rate",
    "executive_input_tokens",
    "executive_output_tokens",
    "total_operating_cost",
];

/// Why the executive-model metrics are not measured.
pub const EXECUTIVE_NOT_MEASURED_REASON: &str =
    "needs an executive model; the baseline measures what AX delivers, not answers (plan decision 6)";

/// Label of a value that stands in for an executive metric.
pub const PROXY_LABEL: &str = "proxy";

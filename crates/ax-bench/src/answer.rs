//! Answer-level metrics on what AX delivers (P15.F, plan decision 6).
//! Owned by round R07: evidence coverage, freshness, abstention against
//! [`crate::arms::ABSTAIN_MIN_SCORE`], and context bytes and tokens.
//! Coverage is always reported next to accuracy and abstention.
//!
//! Metrics that need an executive model are never imputed: R01 fixes their
//! names and the reason they are NOT_MEASURED.
//!
//! Definitions (one arm over one case set):
//! - **evidence coverage**: among the cases that expect an answer, the
//!   share whose first `k` delivered records hold a relevant id. An
//!   abstention counts as *not covered*, so abstaining on everything drives
//!   coverage to 0 instead of hiding the misses (SPEC §7: coverage cannot
//!   be gamed by rejecting all queries). The share among answered cases
//!   only is reported too, always next to the answer rate.
//! - **accuracy** (decision accuracy): the share of all cases where the
//!   arm did the right thing: a covered answer when an answer is expected,
//!   an abstention when abstention is expected.
//! - **abstention precision / recall**: `expect_abstain` against
//!   `abstained`. A ratio with an empty denominator is `None`, never 0.
//! - **freshness**: for a case with `latest`, the case is fresh when
//!   `latest` is delivered and no other relevant record of the case (an
//!   older one of the supersession chain) is ranked above it. A stale
//!   record before the current one, or a missing current one, is a
//!   freshness failure.
//! - **context**: delivered bytes from [`CaseOutcome::context_bytes`], and
//!   tokens as a labelled proxy (see [`TOKENS_PER_BYTE_METHOD`]).

use serde::{Deserialize, Serialize};

use crate::arms::ArmId;
use crate::retrieval::CaseOutcome;
use crate::schema::Case;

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

/// The status every entry of [`EXECUTIVE_METRICS`] carries.
pub const NOT_MEASURED: &str = "NOT_MEASURED";

/// Bytes per token of the context-token approximation.
pub const APPROX_BYTES_PER_TOKEN: u64 = 4;

/// How context tokens are derived. `ax_usage::tokenizer::count_tokens` is
/// not a dependency of ax-bench and [`CaseOutcome`] carries delivered
/// bytes, not text, so tokens are `ceil(bytes / 4)` (the same ratio as that
/// tokenizer's fallback) and always labelled [`PROXY_LABEL`].
pub const TOKENS_PER_BYTE_METHOD: &str =
    "ceil(context_bytes / 4); approximation of ax_usage::tokenizer::count_tokens (not a dependency of ax-bench)";

/// The approximate token count of `bytes` delivered bytes.
pub fn approx_tokens(bytes: u64) -> u64 {
    bytes.div_ceil(APPROX_BYTES_PER_TOKEN)
}

/// What one arm delivered for one case, scored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaseAnswer {
    pub case_id: String,
    pub arm: ArmId,
    pub expect_abstain: bool,
    pub abstained: bool,
    /// `Some(true)` when the first `k` delivered records hold a relevant
    /// id and the arm did not abstain; `None` for an abstention case.
    pub covered: Option<bool>,
    /// `None` when the case has no `latest`.
    pub fresh: Option<bool>,
    pub context_bytes: u64,
    /// [`approx_tokens`] of `context_bytes` ([`PROXY_LABEL`]).
    pub context_tokens_proxy: u64,
}

/// Scores one outcome against its case with coverage depth `k`.
pub fn score_case(case: &Case, outcome: &CaseOutcome, k: usize) -> CaseAnswer {
    let covered = if case.expect_abstain {
        None
    } else {
        Some(!outcome.abstained && covers(case, &outcome.ranked, k))
    };
    CaseAnswer {
        case_id: case.id.clone(),
        arm: outcome.arm,
        expect_abstain: case.expect_abstain,
        abstained: outcome.abstained,
        covered,
        fresh: freshness(case, outcome),
        context_bytes: outcome.context_bytes,
        context_tokens_proxy: approx_tokens(outcome.context_bytes),
    }
}

/// Whether the first `k` of `ranked` hold a relevant id of `case`.
pub fn covers(case: &Case, ranked: &[String], k: usize) -> bool {
    ranked
        .iter()
        .take(k)
        .any(|id| case.relevant.iter().any(|r| r == id))
}

/// Freshness of one outcome: `None` when the case has no `latest`.
/// `Some(false)` when the arm abstained, did not deliver `latest`, or
/// ranked another relevant record (an older one of the chain) above it.
pub fn freshness(case: &Case, outcome: &CaseOutcome) -> Option<bool> {
    let latest = case.latest.as_ref()?;
    if outcome.abstained {
        return Some(false);
    }
    let Some(at) = outcome.ranked.iter().position(|id| id == latest) else {
        return Some(false);
    };
    let stale_first = outcome.ranked[..at]
        .iter()
        .any(|id| id != latest && case.relevant.iter().any(|r| r == id));
    Some(!stale_first)
}

/// Abstention against the expectation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AbstentionMetrics {
    /// Cases where the arm abstained.
    pub abstained: u64,
    /// Cases that expect abstention.
    pub expected: u64,
    /// Abstained where abstention was expected.
    pub correct: u64,
    /// `correct / abstained`; `None` when the arm never abstained.
    pub precision: Option<f64>,
    /// `correct / expected`; `None` when no case expects abstention.
    pub recall: Option<f64>,
}

/// Freshness over the cases with a `latest` record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FreshnessMetrics {
    pub cases: u64,
    pub fresh: u64,
    /// `fresh / cases`; `None` when no case has a `latest` record.
    pub rate: Option<f64>,
    /// Cases with a stale record first or without the current one.
    pub failed_case_ids: Vec<String>,
}

/// Delivered context.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextMetrics {
    pub bytes_total: u64,
    pub bytes_mean: Option<f64>,
    pub tokens_total: u64,
    pub tokens_mean: Option<f64>,
    /// Always [`PROXY_LABEL`]: tokens are approximated from bytes.
    pub tokens_label: String,
    /// [`TOKENS_PER_BYTE_METHOD`].
    pub tokens_method: String,
}

/// A value standing in for an executive metric, labelled [`PROXY_LABEL`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProxyValue {
    /// Always [`PROXY_LABEL`].
    pub label: String,
    /// What the proxy is (e.g. `context_tokens_mean`).
    pub name: String,
    pub value: f64,
}

/// One executive-model metric: always [`NOT_MEASURED`], with the reason,
/// and at most a labelled proxy. There is no value field, so it can never
/// be reported as 0.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecutiveMetric {
    pub metric: String,
    /// Always [`NOT_MEASURED`].
    pub status: String,
    /// Always [`EXECUTIVE_NOT_MEASURED_REASON`].
    pub reason: String,
    pub proxy: Option<ProxyValue>,
}

/// Every entry of [`EXECUTIVE_METRICS`] as NOT_MEASURED.
/// `executive_input_tokens` carries the mean context tokens delivered as a
/// proxy when there is one; nothing else gets a proxy.
pub fn executive_metrics(context_tokens_mean: Option<f64>) -> Vec<ExecutiveMetric> {
    EXECUTIVE_METRICS
        .iter()
        .map(|metric| ExecutiveMetric {
            metric: (*metric).to_string(),
            status: NOT_MEASURED.to_string(),
            reason: EXECUTIVE_NOT_MEASURED_REASON.to_string(),
            proxy: match (*metric, context_tokens_mean) {
                ("executive_input_tokens", Some(value)) => Some(ProxyValue {
                    label: PROXY_LABEL.to_string(),
                    name: "context_tokens_mean".to_string(),
                    value,
                }),
                _ => None,
            },
        })
        .collect()
}

/// Answer-level metrics of one arm. Coverage, accuracy and abstention are
/// fields of this one struct, so a report cannot show one without the
/// others.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnswerMetrics {
    pub arm: ArmId,
    /// Coverage depth.
    pub k: usize,
    /// Cases scored (with an outcome of this arm).
    pub cases: u64,
    /// Cases of the set without an outcome of this arm (not scored).
    pub missing_outcomes: Vec<String>,
    /// Cases that expect an answer.
    pub answerable: u64,
    /// Answerable cases with a relevant id in the first `k` and no
    /// abstention.
    pub covered: u64,
    /// `covered / answerable`; abstentions count as not covered.
    pub answerable_coverage: Option<f64>,
    /// `covered / answered answerable cases`: only meaningful next to
    /// `answer_rate`.
    pub coverage_of_answered: Option<f64>,
    /// Share of answerable cases the arm did not abstain on.
    pub answer_rate: Option<f64>,
    /// Share of all scored cases with the right behaviour.
    pub accuracy: Option<f64>,
    pub abstention: AbstentionMetrics,
    pub freshness: FreshnessMetrics,
    pub context: ContextMetrics,
    /// [`EXECUTIVE_METRICS`], all NOT_MEASURED.
    pub executive: Vec<ExecutiveMetric>,
}

fn count(scored: &[CaseAnswer], keep: impl Fn(&CaseAnswer) -> bool) -> u64 {
    scored.iter().filter(|a| keep(a)).count() as u64
}

fn ratio(numerator: u64, denominator: u64) -> Option<f64> {
    (denominator > 0).then(|| numerator as f64 / denominator as f64)
}

/// Scores every case of `cases` that has an outcome of `arm` in
/// `outcomes` (matched by case id; outcomes of other arms are ignored).
pub fn summarize(arm: ArmId, cases: &[Case], outcomes: &[CaseOutcome], k: usize) -> AnswerMetrics {
    let mut scored = Vec::new();
    let mut missing_outcomes = Vec::new();
    for case in cases {
        match outcomes
            .iter()
            .find(|o| o.arm == arm && o.case_id == case.id)
        {
            Some(outcome) => scored.push(score_case(case, outcome, k)),
            None => missing_outcomes.push(case.id.clone()),
        }
    }

    let n = scored.len() as u64;
    let answerable = count(&scored, |a| !a.expect_abstain);
    let covered = count(&scored, |a| a.covered == Some(true));
    let answered = count(&scored, |a| !a.expect_abstain && !a.abstained);
    let abstained = count(&scored, |a| a.abstained);
    let expected = count(&scored, |a| a.expect_abstain);
    let correct_abstain = count(&scored, |a| a.expect_abstain && a.abstained);
    let right = covered + correct_abstain;
    let fresh_cases = count(&scored, |a| a.fresh.is_some());
    let fresh = count(&scored, |a| a.fresh == Some(true));
    let failed_case_ids = scored
        .iter()
        .filter(|a| a.fresh == Some(false))
        .map(|a| a.case_id.clone())
        .collect();
    let bytes_total: u64 = scored.iter().map(|a| a.context_bytes).sum();
    let tokens_total: u64 = scored.iter().map(|a| a.context_tokens_proxy).sum();
    let tokens_mean = ratio(tokens_total, n);

    AnswerMetrics {
        arm,
        k,
        cases: n,
        missing_outcomes,
        answerable,
        covered,
        answerable_coverage: ratio(covered, answerable),
        coverage_of_answered: ratio(covered, answered),
        answer_rate: ratio(answered, answerable),
        accuracy: ratio(right, n),
        abstention: AbstentionMetrics {
            abstained,
            expected,
            correct: correct_abstain,
            precision: ratio(correct_abstain, abstained),
            recall: ratio(correct_abstain, expected),
        },
        freshness: FreshnessMetrics {
            cases: fresh_cases,
            fresh,
            rate: ratio(fresh, fresh_cases),
            failed_case_ids,
        },
        context: ContextMetrics {
            bytes_total,
            bytes_mean: ratio(bytes_total, n),
            tokens_total,
            tokens_mean,
            tokens_label: PROXY_LABEL.to_string(),
            tokens_method: TOKENS_PER_BYTE_METHOD.to_string(),
        },
        executive: executive_metrics(tokens_mean),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{Category, Split};

    fn case(id: &str, relevant: &[&str], latest: Option<&str>, expect_abstain: bool) -> Case {
        Case {
            id: id.into(),
            category: if expect_abstain {
                Category::InsufficientEvidence
            } else {
                Category::SingleFact
            },
            split: Split::Dev,
            project: "alpha".into(),
            principal: "alpha-reader".into(),
            query: "q".into(),
            files: Vec::new(),
            as_of_ms: None,
            relevant: relevant.iter().map(|s| s.to_string()).collect(),
            forbidden: Vec::new(),
            latest: latest.map(str::to_string),
            expect_abstain,
        }
    }

    fn outcome(case_id: &str, ranked: &[&str], abstained: bool, bytes: u64) -> CaseOutcome {
        CaseOutcome {
            case_id: case_id.into(),
            category: Category::SingleFact,
            arm: ArmId::Hybrid,
            ranked: ranked.iter().map(|s| s.to_string()).collect(),
            top_score: (!ranked.is_empty()).then_some(0.5),
            abstained,
            forbidden_hits: Vec::new(),
            context_bytes: bytes,
            latency_ms: 1.0,
        }
    }

    #[test]
    fn coverage_and_abstention_reported_together() {
        let cases = vec![
            case("c1", &["m1"], None, false),
            case("c2", &["m2"], None, false),
            case("c3", &[], None, true),
            case("c4", &[], None, true),
        ];
        // An arm that abstains on everything: perfect abstention recall,
        // but coverage drops to 0 instead of disappearing.
        let all_abstain: Vec<CaseOutcome> =
            cases.iter().map(|c| outcome(&c.id, &[], true, 0)).collect();
        let m = summarize(ArmId::Hybrid, &cases, &all_abstain, 5);
        assert_eq!(m.cases, 4);
        assert_eq!(m.answerable_coverage, Some(0.0));
        assert_eq!(m.answer_rate, Some(0.0));
        assert_eq!(m.coverage_of_answered, None);
        assert_eq!(m.abstention.recall, Some(1.0));
        assert_eq!(m.abstention.precision, Some(0.5));
        assert_eq!(m.accuracy, Some(0.5));

        // A mixed arm: c1 covered, c2 answered without evidence in the top
        // k, c3 abstained correctly, c4 answered wrongly.
        let mixed = vec![
            outcome("c1", &["x", "m1"], false, 400),
            outcome("c2", &["x", "y", "m2"], false, 401),
            outcome("c3", &[], true, 0),
            outcome("c4", &["z"], false, 3),
        ];
        let m = summarize(ArmId::Hybrid, &cases, &mixed, 2);
        assert_eq!(m.answerable, 2);
        assert_eq!(m.covered, 1);
        assert_eq!(m.answerable_coverage, Some(0.5));
        assert_eq!(m.coverage_of_answered, Some(0.5));
        assert_eq!(m.answer_rate, Some(1.0));
        assert_eq!(m.accuracy, Some(0.5));
        assert_eq!(m.abstention.precision, Some(1.0));
        assert_eq!(m.abstention.recall, Some(0.5));
        assert_eq!(m.context.bytes_total, 804);
        assert_eq!(m.context.tokens_total, 100 + 101 + 1);
        assert_eq!(m.context.tokens_label, PROXY_LABEL);

        // All three live in one serialised object.
        let json = serde_json::to_value(&m).expect("serialise");
        for key in [
            "answerable_coverage",
            "accuracy",
            "abstention",
            "answer_rate",
        ] {
            assert!(json.get(key).is_some(), "{key} missing");
        }

        // A case without an outcome is listed, not scored.
        let m = summarize(ArmId::Hybrid, &cases, &mixed[..3], 2);
        assert_eq!(m.missing_outcomes, vec!["c4".to_string()]);
        assert_eq!(m.cases, 3);
    }

    #[test]
    fn stale_before_current_counts_as_freshness_failure() {
        let c = case("f1", &["spec-v2", "spec-v1"], Some("spec-v2"), false);
        let stale_first = outcome("f1", &["spec-v1", "spec-v2"], false, 10);
        let current_first = outcome("f1", &["spec-v2", "spec-v1"], false, 10);
        let current_missing = outcome("f1", &["spec-v1", "other"], false, 10);
        let unrelated_first = outcome("f1", &["other", "spec-v2"], false, 10);
        assert_eq!(freshness(&c, &stale_first), Some(false));
        assert_eq!(freshness(&c, &current_first), Some(true));
        assert_eq!(freshness(&c, &current_missing), Some(false));
        assert_eq!(freshness(&c, &unrelated_first), Some(true));
        assert_eq!(freshness(&c, &outcome("f1", &[], true, 0)), Some(false));
        // No chain, no freshness.
        assert_eq!(
            freshness(&case("f2", &["m"], None, false), &current_first),
            None
        );

        let m = summarize(ArmId::Hybrid, std::slice::from_ref(&c), &[stale_first], 10);
        assert_eq!(m.freshness.cases, 1);
        assert_eq!(m.freshness.fresh, 0);
        assert_eq!(m.freshness.rate, Some(0.0));
        assert_eq!(m.freshness.failed_case_ids, vec!["f1".to_string()]);
        // Stale first is still covered: freshness is a separate failure.
        assert_eq!(m.answerable_coverage, Some(1.0));
    }

    #[test]
    fn executive_metrics_are_not_measured_never_zero() {
        let metrics = executive_metrics(Some(42.0));
        assert_eq!(metrics.len(), EXECUTIVE_METRICS.len());
        for (metric, name) in metrics.iter().zip(EXECUTIVE_METRICS) {
            assert_eq!(metric.metric, name);
            assert_eq!(metric.status, NOT_MEASURED);
            assert_eq!(metric.reason, EXECUTIVE_NOT_MEASURED_REASON);
            let json = serde_json::to_value(metric).expect("serialise");
            assert!(json.get("value").is_none(), "{name} carries a value");
            if let Some(proxy) = &metric.proxy {
                assert_eq!(proxy.label, PROXY_LABEL);
                assert_eq!(name, "executive_input_tokens");
            }
        }
        assert!(metrics.iter().any(|m| m.proxy.is_some()));

        // Without data there is no proxy, and still no 0.
        for metric in executive_metrics(None) {
            assert!(metric.proxy.is_none());
            let text = serde_json::to_string(&metric).expect("serialise");
            assert!(text.contains(NOT_MEASURED));
            assert!(!text.contains(":0"), "{text}");
        }

        // A summary of an empty arm still lists every executive metric.
        let m = summarize(ArmId::Lexical, &[], &[], 5);
        assert_eq!(m.executive.len(), EXECUTIVE_METRICS.len());
        assert!(m.executive.iter().all(|e| e.status == NOT_MEASURED));
        assert_eq!(m.answerable_coverage, None);
        assert_eq!(m.accuracy, None);
    }
}

//! Evaluation metrics (spec §7) and their statistical uncertainty.
//!
//! Definitions, over the items a system was scored on:
//!
//! - **Recall@k** (k in [`RECALL_KS`]): the fraction of items with at least
//!   one relevant result in the top k (success at k). An item has one
//!   relevant set (the source memories of its evidence), so this is the
//!   usual question-answering retrieval recall.
//! - **MRR**: the mean of `1 / rank` of the first relevant result, 0 when
//!   none was retrieved.
//! - **Evidence coverage**: per item, the fraction of its evidence records
//!   (those with a source the system can retrieve) that have at least one
//!   source among the top [`MAX_K`] results; then the mean over items.
//! - **Abstention precision and recall**: the positive class is "abstain".
//!   Precision is `tp / (tp + fp)` over the items the system abstained on;
//!   recall is `tp / (tp + fn)` over the items that should be abstained on.
//!   `None` when the denominator is 0.
//! - **Latency**: P50 and P95 by the nearest-rank method, the mean and the
//!   maximum, in milliseconds.
//!
//! **Uncertainty.** Every rate gets a 95% percentile bootstrap interval:
//! [`BootstrapConfig::resamples`] resamples of the items with replacement,
//! drawn by SplitMix64 from a fixed seed, and the 2.5th and 97.5th
//! nearest-rank percentiles of the statistic. The same inputs and seed give
//! the same interval bit for bit. The index draw uses a modulo, whose bias
//! is below `n / 2^64` and negligible here.

use serde::{Deserialize, Serialize};

use crate::error::{Result, TrainingError};

/// The cut-offs of Recall@k.
pub const RECALL_KS: [u32; 4] = [1, 3, 5, 10];
/// The largest k; also the depth evidence coverage looks at.
pub const MAX_K: u32 = 10;
/// Bootstrap resamples by default.
pub const DEFAULT_BOOTSTRAP_RESAMPLES: u32 = 1000;
/// The most bootstrap resamples allowed.
pub const MAX_BOOTSTRAP_RESAMPLES: u32 = 100_000;
/// The fixed bootstrap seed by default.
pub const DEFAULT_BOOTSTRAP_SEED: u64 = 20_261_207;
/// The largest seed: JSON readers with 53-bit numbers keep it exact.
pub const MAX_BOOTSTRAP_SEED: u64 = 1 << 53;

/// How confidence intervals are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BootstrapConfig {
    /// 0 disables the intervals.
    pub resamples: u32,
    pub seed: u64,
}

impl Default for BootstrapConfig {
    fn default() -> Self {
        Self {
            resamples: DEFAULT_BOOTSTRAP_RESAMPLES,
            seed: DEFAULT_BOOTSTRAP_SEED,
        }
    }
}

impl BootstrapConfig {
    /// `invalid` when the resamples or the seed are out of range.
    pub fn validate(&self) -> Result<()> {
        if self.resamples > MAX_BOOTSTRAP_RESAMPLES {
            return Err(TrainingError::Invalid(format!(
                "at most {MAX_BOOTSTRAP_RESAMPLES} bootstrap resamples"
            )));
        }
        if self.seed > MAX_BOOTSTRAP_SEED {
            return Err(TrainingError::Invalid(
                "the bootstrap seed must be at most 2^53".into(),
            ));
        }
        Ok(())
    }
}

/// A two-sided 95% confidence interval.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Interval {
    pub low: f64,
    pub high: f64,
}

/// One metric: its value over `n` items and its interval.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MetricValue {
    /// `None` when no item counts towards it.
    pub value: Option<f64>,
    /// The items (or, for abstention, the denominator) it is computed over.
    pub n: u64,
    pub ci95: Option<Interval>,
}

impl MetricValue {
    /// No value.
    pub fn empty() -> Self {
        Self {
            value: None,
            n: 0,
            ci95: None,
        }
    }
}

/// Recall at one cut-off.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RecallAtK {
    pub k: u32,
    pub metric: MetricValue,
}

/// The retrieval and abstention metrics of one system.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RetrievalMetrics {
    /// One entry per k in [`RECALL_KS`], in that order.
    pub recall_at_k: Vec<RecallAtK>,
    pub mrr: MetricValue,
    pub evidence_coverage: MetricValue,
    pub abstention_precision: MetricValue,
    pub abstention_recall: MetricValue,
    pub bootstrap: BootstrapConfig,
}

impl RetrievalMetrics {
    /// Recall at `k`, when `k` is one of [`RECALL_KS`].
    pub fn recall(&self, k: u32) -> Option<&MetricValue> {
        self.recall_at_k
            .iter()
            .find(|entry| entry.k == k)
            .map(|entry| &entry.metric)
    }
}

/// Latency of the scored calls, in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LatencySummary {
    pub samples: u64,
    pub p50_ms: Option<f64>,
    pub p95_ms: Option<f64>,
    pub mean_ms: Option<f64>,
    pub max_ms: Option<f64>,
}

/// The ranking result of one answer item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RankingOutcome {
    /// 1-based rank of the first relevant result; `None` when none was
    /// retrieved.
    pub first_relevant_rank: Option<u32>,
    /// Evidence records with a source the system can retrieve.
    pub evidence_with_source: u32,
    /// Of those, the ones with a source among the top [`MAX_K`].
    pub evidence_covered: u32,
}

impl RankingOutcome {
    /// 1 when a relevant result is in the top `k`, else 0.
    pub fn hit_at(&self, k: u32) -> f64 {
        match self.first_relevant_rank {
            Some(rank) if (1..=k).contains(&rank) => 1.0,
            _ => 0.0,
        }
    }

    /// `1 / rank` of the first relevant result, 0 without one.
    pub fn reciprocal_rank(&self) -> f64 {
        match self.first_relevant_rank {
            Some(rank) if rank >= 1 => 1.0 / f64::from(rank),
            _ => 0.0,
        }
    }

    /// The covered fraction of the evidence; `None` without evidence.
    pub fn coverage(&self) -> Option<f64> {
        if self.evidence_with_source == 0 {
            return None;
        }
        let covered = self.evidence_covered.min(self.evidence_with_source);
        Some(f64::from(covered) / f64::from(self.evidence_with_source))
    }
}

/// Whether an item should be abstained on, and whether it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AbstentionOutcome {
    pub expected: bool,
    pub predicted: bool,
}

/// SplitMix64: a small, fixed, well-mixed generator, so the intervals do
/// not depend on an external crate's algorithm.
struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }
}

/// The `p`th percentile (0 to 100) of `sorted` (ascending) by the
/// nearest-rank method; `None` when empty.
pub fn percentile_nearest_rank(sorted: &[f64], p: f64) -> Option<f64> {
    if sorted.is_empty() {
        return None;
    }
    let p = if p.is_finite() {
        p.clamp(0.0, 100.0)
    } else {
        50.0
    };
    let rank = ((p / 100.0) * sorted.len() as f64).ceil() as usize;
    let index = rank.clamp(1, sorted.len()) - 1;
    Some(sorted[index])
}

/// The 95% percentile bootstrap interval of `statistic` over `n` items.
/// `statistic` gets the resampled item indices and returns `None` when it
/// is undefined for that resample (skipped). `None` when `n` is 0, the
/// resamples are 0, or no resample gave a finite value. Deterministic in
/// `config.seed`.
pub fn bootstrap_interval<F>(n: usize, config: BootstrapConfig, statistic: F) -> Option<Interval>
where
    F: Fn(&[usize]) -> Option<f64>,
{
    let resamples = config.resamples.min(MAX_BOOTSTRAP_RESAMPLES) as usize;
    if n == 0 || resamples == 0 {
        return None;
    }
    let mut rng = SplitMix64(config.seed);
    let mut indices = vec![0usize; n];
    let mut values = Vec::with_capacity(resamples);
    for _ in 0..resamples {
        for slot in indices.iter_mut() {
            *slot = rng.below(n);
        }
        if let Some(value) = statistic(&indices) {
            if value.is_finite() {
                values.push(value);
            }
        }
    }
    values.sort_by(f64::total_cmp);
    Some(Interval {
        low: percentile_nearest_rank(&values, 2.5)?,
        high: percentile_nearest_rank(&values, 97.5)?,
    })
}

fn mean(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    Some(values.iter().sum::<f64>() / values.len() as f64)
}

fn mean_over(values: &[f64], indices: &[usize]) -> Option<f64> {
    if indices.is_empty() {
        return None;
    }
    Some(indices.iter().map(|&index| values[index]).sum::<f64>() / indices.len() as f64)
}

/// The mean of `values` with its interval.
fn mean_metric(values: &[f64], bootstrap: BootstrapConfig) -> MetricValue {
    let value = mean(values);
    MetricValue {
        value,
        n: values.len() as u64,
        ci95: value.and_then(|_| {
            bootstrap_interval(values.len(), bootstrap, |indices| {
                mean_over(values, indices)
            })
        }),
    }
}

/// `(tp, fp, fn)` of the abstention outcomes.
fn confusion<'a>(outcomes: impl Iterator<Item = &'a AbstentionOutcome>) -> (u64, u64, u64) {
    let (mut tp, mut fp, mut fn_) = (0, 0, 0);
    for outcome in outcomes {
        match (outcome.expected, outcome.predicted) {
            (true, true) => tp += 1,
            (false, true) => fp += 1,
            (true, false) => fn_ += 1,
            (false, false) => {}
        }
    }
    (tp, fp, fn_)
}

fn ratio(numerator: u64, denominator: u64) -> Option<f64> {
    (denominator > 0).then(|| numerator as f64 / denominator as f64)
}

/// The metrics of a system from its per-item outcomes.
pub fn compute_retrieval_metrics(
    ranking: &[RankingOutcome],
    abstention: &[AbstentionOutcome],
    bootstrap: BootstrapConfig,
) -> RetrievalMetrics {
    let recall_at_k = RECALL_KS
        .iter()
        .map(|&k| {
            let hits: Vec<f64> = ranking.iter().map(|outcome| outcome.hit_at(k)).collect();
            RecallAtK {
                k,
                metric: mean_metric(&hits, bootstrap),
            }
        })
        .collect();
    let reciprocal: Vec<f64> = ranking
        .iter()
        .map(RankingOutcome::reciprocal_rank)
        .collect();
    let coverage: Vec<f64> = ranking
        .iter()
        .filter_map(RankingOutcome::coverage)
        .collect();

    let (tp, fp, fn_) = confusion(abstention.iter());
    let precision = ratio(tp, tp + fp);
    let recall = ratio(tp, tp + fn_);
    let abstention_precision = MetricValue {
        value: precision,
        n: tp + fp,
        ci95: precision.and_then(|_| {
            bootstrap_interval(abstention.len(), bootstrap, |indices| {
                let (tp, fp, _) = confusion(indices.iter().map(|&index| &abstention[index]));
                ratio(tp, tp + fp)
            })
        }),
    };
    let abstention_recall = MetricValue {
        value: recall,
        n: tp + fn_,
        ci95: recall.and_then(|_| {
            bootstrap_interval(abstention.len(), bootstrap, |indices| {
                let (tp, _, fn_) = confusion(indices.iter().map(|&index| &abstention[index]));
                ratio(tp, tp + fn_)
            })
        }),
    };

    RetrievalMetrics {
        recall_at_k,
        mrr: mean_metric(&reciprocal, bootstrap),
        evidence_coverage: mean_metric(&coverage, bootstrap),
        abstention_precision,
        abstention_recall,
        bootstrap,
    }
}

/// P50, P95, mean and maximum of `samples_ms`; negative or non-finite
/// samples are dropped.
pub fn summarise_latency(samples_ms: &[f64]) -> LatencySummary {
    let mut sorted: Vec<f64> = samples_ms
        .iter()
        .copied()
        .filter(|sample| sample.is_finite() && *sample >= 0.0)
        .collect();
    sorted.sort_by(f64::total_cmp);
    LatencySummary {
        samples: sorted.len() as u64,
        p50_ms: percentile_nearest_rank(&sorted, 50.0),
        p95_ms: percentile_nearest_rank(&sorted, 95.0),
        mean_ms: mean(&sorted),
        max_ms: sorted.last().copied(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn ranked(rank: Option<u32>) -> RankingOutcome {
        RankingOutcome {
            first_relevant_rank: rank,
            evidence_with_source: 2,
            evidence_covered: if rank.is_some_and(|rank| rank <= MAX_K) {
                1
            } else {
                0
            },
        }
    }

    #[test]
    fn recall_at_k_and_mrr_on_fixed_rankings() {
        let outcomes = [
            ranked(Some(1)),
            ranked(Some(3)),
            ranked(None),
            ranked(Some(6)),
        ];
        let metrics = compute_retrieval_metrics(&outcomes, &[], BootstrapConfig::default());
        let at = |k| metrics.recall(k).and_then(|metric| metric.value).unwrap();
        assert!(close(at(1), 0.25));
        assert!(close(at(3), 0.5));
        assert!(close(at(5), 0.5));
        assert!(close(at(10), 0.75));
        assert_eq!(metrics.recall(10).unwrap().n, 4);
        assert!(metrics.recall(2).is_none());
        // (1 + 1/3 + 0 + 1/6) / 4
        assert!(close(metrics.mrr.value.unwrap(), 0.375));
        // Three items cover one of two evidence records, one covers none.
        assert!(close(metrics.evidence_coverage.value.unwrap(), 0.375));
        assert_eq!(
            metrics
                .recall_at_k
                .iter()
                .map(|entry| entry.k)
                .collect::<Vec<_>>(),
            RECALL_KS.to_vec()
        );
    }

    #[test]
    fn empty_inputs_have_no_value_and_no_interval() {
        let metrics = compute_retrieval_metrics(&[], &[], BootstrapConfig::default());
        assert_eq!(metrics.mrr, MetricValue::empty());
        assert_eq!(metrics.abstention_precision, MetricValue::empty());
        assert_eq!(metrics.recall(1).copied(), Some(MetricValue::empty()));
    }

    #[test]
    fn abstention_precision_and_recall() {
        let outcome = |expected, predicted| AbstentionOutcome {
            expected,
            predicted,
        };
        let outcomes = [
            outcome(true, true),
            outcome(true, false),
            outcome(false, true),
            outcome(false, false),
            outcome(true, true),
        ];
        let metrics = compute_retrieval_metrics(&[], &outcomes, BootstrapConfig::default());
        assert!(close(
            metrics.abstention_precision.value.unwrap(),
            2.0 / 3.0
        ));
        assert_eq!(metrics.abstention_precision.n, 3);
        assert!(close(metrics.abstention_recall.value.unwrap(), 2.0 / 3.0));
        assert_eq!(metrics.abstention_recall.n, 3);
        let never = [outcome(false, false), outcome(true, false)];
        let metrics = compute_retrieval_metrics(&[], &never, BootstrapConfig::default());
        assert_eq!(metrics.abstention_precision.value, None);
        assert!(close(metrics.abstention_recall.value.unwrap(), 0.0));
    }

    #[test]
    fn bootstrap_intervals_are_deterministic_and_bracket_the_value() {
        let outcomes: Vec<RankingOutcome> = (0..40)
            .map(|i| ranked(if i % 3 == 0 { None } else { Some(1 + i % 7) }))
            .collect();
        let config = BootstrapConfig::default();
        let first = compute_retrieval_metrics(&outcomes, &[], config);
        let second = compute_retrieval_metrics(&outcomes, &[], config);
        assert_eq!(first, second, "same inputs and seed, same intervals");
        for entry in &first.recall_at_k {
            let value = entry.metric.value.unwrap();
            let ci = entry.metric.ci95.unwrap();
            assert!(ci.low <= ci.high);
            assert!(
                ci.low <= value + 1e-9 && value <= ci.high + 1e-9,
                "{entry:?}"
            );
        }
        // A constant statistic has a degenerate interval.
        let all = vec![ranked(Some(1)); 10];
        let metrics = compute_retrieval_metrics(&all, &[], config);
        let ci = metrics.recall(1).unwrap().ci95.unwrap();
        assert!(close(ci.low, 1.0) && close(ci.high, 1.0));
        // Disabled intervals.
        let none = BootstrapConfig {
            resamples: 0,
            seed: 1,
        };
        let metrics = compute_retrieval_metrics(&outcomes, &[], none);
        assert!(metrics.mrr.value.is_some());
        assert!(metrics.mrr.ci95.is_none());
    }

    #[test]
    fn the_generator_is_fixed() {
        let mut rng = SplitMix64(0);
        // SplitMix64 reference outputs for seed 0.
        assert_eq!(rng.next_u64(), 0xE220_A839_7B1D_CDAF);
        assert_eq!(rng.next_u64(), 0x6E78_9E6A_A1B9_65F4);
    }

    #[test]
    fn percentiles_by_nearest_rank() {
        let sorted: Vec<f64> = (1..=10).map(f64::from).collect();
        assert_eq!(percentile_nearest_rank(&sorted, 50.0), Some(5.0));
        assert_eq!(percentile_nearest_rank(&sorted, 95.0), Some(10.0));
        assert_eq!(percentile_nearest_rank(&sorted, 0.0), Some(1.0));
        assert_eq!(percentile_nearest_rank(&[], 50.0), None);
        let latency = summarise_latency(&[4.0, f64::NAN, 1.0, 3.0, -1.0, 2.0]);
        assert_eq!(latency.samples, 4);
        assert_eq!(latency.p50_ms, Some(2.0));
        assert_eq!(latency.p95_ms, Some(4.0));
        assert_eq!(latency.max_ms, Some(4.0));
        assert!(close(latency.mean_ms.unwrap(), 2.5));
    }

    #[test]
    fn bootstrap_config_limits() {
        assert!(BootstrapConfig::default().validate().is_ok());
        let many = BootstrapConfig {
            resamples: MAX_BOOTSTRAP_RESAMPLES + 1,
            seed: 1,
        };
        assert_eq!(many.validate().unwrap_err().code(), "invalid");
        let wide = BootstrapConfig {
            resamples: 10,
            seed: MAX_BOOTSTRAP_SEED + 1,
        };
        assert_eq!(wide.validate().unwrap_err().code(), "invalid");
    }
}

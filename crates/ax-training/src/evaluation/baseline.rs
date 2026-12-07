//! The retrieval baseline (P08.H, plan decision 8): the existing ax memory
//! recall, scored on the held-out set.
//!
//! For each item of the [`EvaluationSet`]:
//!
//! - **Answer items.** The evidence knowledge ids are mapped to their
//!   source memory ids through the knowledge lineage
//!   (`SourceKind::Memory` rows, [`memory_sources`]). An item whose
//!   evidence has no memory source (spec, plan, code or session records)
//!   is counted as `answer_not_applicable` and not queried. Otherwise the
//!   question is recalled (`ax_memory::recall`, top [`BaselineConfig::depth`]),
//!   and the item hits at rank r when any source memory of its evidence is
//!   the r-th result. Evidence coverage counts the evidence records with a
//!   source memory among the top [`MAX_K`].
//! - **Abstain items** (answer kind `abstain`). The question is recalled;
//!   the baseline **abstains** when no result scores above
//!   [`BaselineConfig::abstain_min_score`] (by default 0: recall already
//!   drops weak term matches, so an empty recall is an abstention).
//!   Applicable answer items enter the abstention metrics as items that
//!   should not be abstained on, with the same rule.
//! - **Contradiction items** are counted and not scored: recall has no
//!   notion of disagreeing sources.
//!
//! **Reads only.** Recall reads the project `ax.db` (callers should pass a
//! read-only pool where they can) and the knowledge store is read through
//! its unchecked lineage reads; the report holds only aggregate metrics and
//! ids. No network: recall embeds with the local hash embedder. The
//! learned-memory gate (P06) applies; the training gate does not, since
//! nothing trains.
//!
//! **Determinism.** Given the same `ax.db`, knowledge store, dataset and
//! configuration at the same time, the ranks and metrics are the same:
//! items run in reflection-id order, one at a time. Two inputs are not
//! deterministic and are recorded in the report's `nondeterminism`:
//! wall-clock latency, and recall's confidence decay and access activation,
//! which depend on the current time. The recall environment overrides
//! (`AX_MEMORY_BENCH_FTS_ONLY`, `AX_MEMORY_BENCH_RAW`) change the ranking
//! and are recorded in the configuration.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::time::Instant;

use ax_knowledge::{AnswerKind, Gate, KnowledgeStore, SourceKind};
use sqlx::SqlitePool;

use super::contract::{
    EvaluationItem, EvaluationReport, EvaluationSet, ItemCounts, SystemResult, SystemStatus,
    SYSTEM_RETRIEVAL_BASELINE,
};
use super::metrics::{
    compute_retrieval_metrics, summarise_latency, AbstentionOutcome, BootstrapConfig,
    RankingOutcome, MAX_K,
};
use crate::error::{Result, TrainingError};
use crate::hardware::HardwareReport;

/// The recall depth by default (the largest k).
pub const DEFAULT_RECALL_DEPTH: usize = MAX_K as usize;
/// The largest recall depth.
pub const MAX_RECALL_DEPTH: usize = 100;
/// The abstention threshold by default: abstain when nothing scores above 0.
pub const DEFAULT_ABSTAIN_MIN_SCORE: f64 = 0.0;
/// The revision of the baseline's scoring rules, recorded in the
/// configuration.
pub const BASELINE_REVISION: &str = "retrieval-baseline/v1";
/// Recall environment variables that change the ranking.
pub const RECALL_ENV_OVERRIDES: [&str; 2] = ["AX_MEMORY_BENCH_FTS_ONLY", "AX_MEMORY_BENCH_RAW"];
/// Nondeterminism notes of a baseline run.
pub const NOTE_LATENCY: &str = "latency is wall-clock time on this machine";
pub const NOTE_RECALL_TIME: &str =
    "memory recall ranks by confidence decay and access activation, which depend on the current time";
/// Reason of a baseline with nothing to score.
pub const NOTHING_TO_SCORE: &str =
    "no item has evidence with a memory source and no item is an abstention item";

/// The baseline's configuration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BaselineConfig {
    /// Results recalled per item; at least [`MAX_K`].
    pub depth: usize,
    /// Abstain when no result scores above this.
    pub abstain_min_score: f64,
    pub bootstrap: BootstrapConfig,
}

impl Default for BaselineConfig {
    fn default() -> Self {
        Self {
            depth: DEFAULT_RECALL_DEPTH,
            abstain_min_score: DEFAULT_ABSTAIN_MIN_SCORE,
            bootstrap: BootstrapConfig::default(),
        }
    }
}

impl BaselineConfig {
    /// `invalid` when the depth, threshold or bootstrap is out of range.
    pub fn validate(&self) -> Result<()> {
        if self.depth < DEFAULT_RECALL_DEPTH || self.depth > MAX_RECALL_DEPTH {
            return Err(TrainingError::Invalid(format!(
                "the recall depth is {DEFAULT_RECALL_DEPTH} to {MAX_RECALL_DEPTH}"
            )));
        }
        if !self.abstain_min_score.is_finite() || self.abstain_min_score < 0.0 {
            return Err(TrainingError::Invalid(
                "the abstention threshold is a finite score of at least 0".into(),
            ));
        }
        self.bootstrap.validate()
    }

    /// The configuration as recorded in the report (part of the id), with
    /// the recall environment overrides that are set.
    pub fn to_config_map(&self) -> BTreeMap<String, String> {
        let overrides: Vec<&str> = RECALL_ENV_OVERRIDES
            .iter()
            .copied()
            .filter(|name| std::env::var_os(name).is_some())
            .collect();
        let mut map = BTreeMap::new();
        map.insert("baseline_revision".into(), BASELINE_REVISION.into());
        map.insert("recall".into(), "ax_memory::recall".into());
        map.insert("depth".into(), self.depth.to_string());
        map.insert(
            "abstain_min_score".into(),
            format!("{}", self.abstain_min_score),
        );
        map.insert(
            "bootstrap_resamples".into(),
            self.bootstrap.resamples.to_string(),
        );
        map.insert("bootstrap_seed".into(), self.bootstrap.seed.to_string());
        map.insert(
            "recall_env_overrides".into(),
            if overrides.is_empty() {
                "none".into()
            } else {
                overrides.join(",")
            },
        );
        map
    }
}

/// One recalled memory: its id and score, never its text.
#[derive(Debug, Clone, PartialEq)]
pub struct RecalledMemory {
    pub memory_id: String,
    pub score: f64,
}

/// The recall of one item, best first, and how long it took.
#[derive(Debug, Clone, PartialEq)]
pub struct RecallResult {
    pub ranked: Vec<RecalledMemory>,
    pub latency_ms: f64,
}

/// Evidence knowledge id → its source memory ids.
pub type EvidenceSources = BTreeMap<String, BTreeSet<String>>;

/// The source memory ids of every evidence record of `set`, from the
/// knowledge lineage (`SourceKind::Memory` rows). Records without a memory
/// source map to an empty set; a record no longer in the store has no
/// lineage and maps to an empty set too.
pub async fn memory_sources(
    knowledge: &KnowledgeStore,
    set: &EvaluationSet,
) -> Result<EvidenceSources> {
    let ids: BTreeSet<&str> = set
        .items
        .iter()
        .filter(|item| item.answer_kind == AnswerKind::Answer)
        .flat_map(|item| item.evidence_ids.iter().map(String::as_str))
        .collect();
    let mut out = EvidenceSources::new();
    for id in ids {
        let memories: BTreeSet<String> = knowledge
            .lineage_unchecked(id)
            .await?
            .into_iter()
            .filter(|entry| entry.source.kind == SourceKind::Memory)
            .map(|entry| entry.source.id)
            .collect();
        out.insert(id.to_string(), memories);
    }
    Ok(out)
}

/// The non-empty source memory sets of `item`'s evidence.
fn evidence_memory_sets<'a>(
    item: &EvaluationItem,
    sources: &'a EvidenceSources,
) -> Vec<&'a BTreeSet<String>> {
    item.evidence_ids
        .iter()
        .filter_map(|id| sources.get(id))
        .filter(|memories| !memories.is_empty())
        .collect()
}

/// Whether `item` is queried: an answer item with a memory-sourced
/// evidence record, or an abstain item.
fn is_queried(item: &EvaluationItem, sources: &EvidenceSources) -> bool {
    match item.answer_kind {
        AnswerKind::Answer => !evidence_memory_sets(item, sources).is_empty(),
        AnswerKind::Abstain => true,
        AnswerKind::Contradiction => false,
    }
}

fn abstains(ranked: &[RecalledMemory], threshold: f64) -> bool {
    !ranked.iter().any(|memory| memory.score > threshold)
}

/// Score the baseline from the recall `results` (by reflection id) of the
/// queried items. Pure: the same inputs give the same result. `invalid`
/// when a queried item has no result or the configuration is out of range.
pub fn score_baseline(
    set: &EvaluationSet,
    sources: &EvidenceSources,
    results: &BTreeMap<String, RecallResult>,
    config: &BaselineConfig,
) -> Result<SystemResult> {
    config.validate()?;
    let result_of = |item: &EvaluationItem| {
        results.get(&item.reflection_id).ok_or_else(|| {
            TrainingError::Invalid(format!("no recall result for item {}", item.reflection_id))
        })
    };
    let mut counts = ItemCounts {
        total: set.items.len() as u64,
        ..ItemCounts::default()
    };
    let mut ranking = Vec::new();
    let mut abstention = Vec::new();
    let mut latencies = Vec::new();
    let coverage_depth = (MAX_K as usize).min(config.depth);
    for item in &set.items {
        match item.answer_kind {
            AnswerKind::Answer => {
                counts.answer += 1;
                let evidence = evidence_memory_sets(item, sources);
                if evidence.is_empty() {
                    counts.answer_not_applicable += 1;
                    continue;
                }
                counts.answer_applicable += 1;
                let result = result_of(item)?;
                let ranked = &result.ranked[..result.ranked.len().min(config.depth)];
                let relevant: BTreeSet<&str> = evidence
                    .iter()
                    .flat_map(|memories| memories.iter().map(String::as_str))
                    .collect();
                let first_relevant_rank = ranked
                    .iter()
                    .position(|memory| relevant.contains(memory.memory_id.as_str()))
                    .map(|index| index as u32 + 1);
                let top = &ranked[..ranked.len().min(coverage_depth)];
                let covered = evidence
                    .iter()
                    .filter(|memories| {
                        top.iter()
                            .any(|memory| memories.contains(&memory.memory_id))
                    })
                    .count();
                ranking.push(RankingOutcome {
                    first_relevant_rank,
                    evidence_with_source: evidence.len() as u32,
                    evidence_covered: covered as u32,
                });
                abstention.push(AbstentionOutcome {
                    expected: false,
                    predicted: abstains(ranked, config.abstain_min_score),
                });
                latencies.push(result.latency_ms);
            }
            AnswerKind::Abstain => {
                counts.abstain += 1;
                let result = result_of(item)?;
                let ranked = &result.ranked[..result.ranked.len().min(config.depth)];
                abstention.push(AbstentionOutcome {
                    expected: true,
                    predicted: abstains(ranked, config.abstain_min_score),
                });
                latencies.push(result.latency_ms);
            }
            AnswerKind::Contradiction => counts.contradiction += 1,
        }
    }
    counts.abstention_evaluated = abstention.len() as u64;
    let config_map = config.to_config_map();
    if ranking.is_empty() && abstention.is_empty() {
        let mut result = SystemResult::not_measured(SYSTEM_RETRIEVAL_BASELINE, NOTHING_TO_SCORE);
        result.counts = Some(counts);
        result.config = config_map;
        return Ok(result);
    }
    Ok(SystemResult {
        system: SYSTEM_RETRIEVAL_BASELINE.to_string(),
        status: SystemStatus::Measured,
        metrics: Some(compute_retrieval_metrics(
            &ranking,
            &abstention,
            config.bootstrap,
        )),
        counts: Some(counts),
        latency: Some(summarise_latency(&latencies)),
        config: config_map,
    })
}

/// Run the baseline with an injected `recall` (question, depth) → ranked
/// memories, one item at a time in reflection-id order, timing each call;
/// then [`score_baseline`]. Only queried items are recalled.
pub async fn run_baseline_with<F, Fut>(
    set: &EvaluationSet,
    sources: &EvidenceSources,
    config: &BaselineConfig,
    mut recall: F,
) -> Result<SystemResult>
where
    F: FnMut(String, usize) -> Fut,
    Fut: Future<Output = Result<Vec<RecalledMemory>>>,
{
    config.validate()?;
    let mut results = BTreeMap::new();
    for item in &set.items {
        if !is_queried(item, sources) {
            continue;
        }
        let started = Instant::now();
        let ranked = recall(item.question.clone(), config.depth).await?;
        let latency_ms = started.elapsed().as_secs_f64() * 1000.0;
        results.insert(
            item.reflection_id.clone(),
            RecallResult { ranked, latency_ms },
        );
    }
    score_baseline(set, sources, &results, config)
}

/// The retrieval baseline on `set` over the project `ax.db` (`pool`) and
/// its knowledge store. `prohibited` when learned memory is off (the P06
/// gate); `invalid` when the knowledge store belongs to another project
/// than the set. Writes nothing.
pub async fn run_retrieval_baseline(
    gate: &Gate,
    set: &EvaluationSet,
    knowledge: &KnowledgeStore,
    pool: &SqlitePool,
    config: &BaselineConfig,
) -> Result<SystemResult> {
    gate.require()?;
    config.validate()?;
    if knowledge.project().key != set.project_key {
        return Err(TrainingError::Invalid(
            "the knowledge store belongs to another project than the dataset".into(),
        ));
    }
    let sources = memory_sources(knowledge, set).await?;
    run_baseline_with(set, &sources, config, |query: String, limit: usize| {
        let pool = pool.clone();
        async move {
            let found = ax_memory::recall(&pool, &query, limit)
                .await
                .map_err(TrainingError::from)?;
            Ok::<Vec<RecalledMemory>, TrainingError>(
                found
                    .into_iter()
                    .map(|matched| RecalledMemory {
                        memory_id: matched.memory.id,
                        score: matched.score,
                    })
                    .collect(),
            )
        }
    })
    .await
}

/// A full P08 evaluation of `set`: the retrieval baseline and the learned
/// side as `not_measured` (OD-26), with the nondeterminism notes. The
/// caller stores it with `write_report`.
pub async fn evaluate_with_baseline(
    gate: &Gate,
    set: &EvaluationSet,
    knowledge: &KnowledgeStore,
    pool: &SqlitePool,
    config: &BaselineConfig,
    hardware: HardwareReport,
    created_at_ms: i64,
) -> Result<EvaluationReport> {
    let baseline = run_retrieval_baseline(gate, set, knowledge, pool, config).await?;
    let mut nondeterminism = Vec::new();
    if baseline.is_measured() {
        nondeterminism.push(NOTE_LATENCY.to_string());
        nondeterminism.push(NOTE_RECALL_TIME.to_string());
    }
    EvaluationReport::new(
        set,
        vec![baseline, SystemResult::learned_not_measured()],
        hardware,
        nondeterminism,
        created_at_ms,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evaluation::contract::tests::{hardware, item, set, QUESTIONS};
    use ax_knowledge::ReflectionCategory;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn memories(ids: &[&str]) -> BTreeSet<String> {
        ids.iter().map(|id| id.to_string()).collect()
    }

    fn recalled(ids: &[(&str, f64)]) -> Vec<RecalledMemory> {
        ids.iter()
            .map(|(id, score)| RecalledMemory {
                memory_id: id.to_string(),
                score: *score,
            })
            .collect()
    }

    /// ref_1 (factual, evidence knw_a ← mem_a), ref_2 (abstain), ref_3
    /// (contradiction), ref_4 (factual, evidence knw_spec with no memory
    /// source), ref_5 (factual, two evidence records, only one recalled).
    fn fixture() -> (EvaluationSet, EvidenceSources) {
        let mut set = set();
        set.items.push(item(
            "ref_4",
            ReflectionCategory::Factual,
            "Which plan revision introduced the gate?",
            &["knw_spec"],
        ));
        set.items.push(item(
            "ref_5",
            ReflectionCategory::MultiHop,
            "Which two decisions shaped the cache?",
            &["knw_e", "knw_f"],
        ));
        let mut sources = EvidenceSources::new();
        sources.insert("knw_a".into(), memories(&["mem_a"]));
        sources.insert("knw_spec".into(), BTreeSet::new());
        sources.insert("knw_e".into(), memories(&["mem_e"]));
        sources.insert("knw_f".into(), memories(&["mem_f1", "mem_f2"]));
        (set, sources)
    }

    fn results() -> BTreeMap<String, RecallResult> {
        let mut results = BTreeMap::new();
        results.insert(
            "ref_1".into(),
            RecallResult {
                ranked: recalled(&[("mem_x", 3.0), ("mem_a", 2.0), ("mem_y", 1.0)]),
                latency_ms: 2.0,
            },
        );
        results.insert(
            "ref_2".into(),
            RecallResult {
                ranked: Vec::new(),
                latency_ms: 1.0,
            },
        );
        results.insert(
            "ref_5".into(),
            RecallResult {
                ranked: recalled(&[("mem_f2", 5.0)]),
                latency_ms: 4.0,
            },
        );
        results
    }

    #[test]
    fn the_baseline_maps_evidence_to_source_memories() {
        let (set, sources) = fixture();
        let result =
            score_baseline(&set, &sources, &results(), &BaselineConfig::default()).expect("score");
        assert!(result.is_measured());
        let counts = result.counts.expect("counts");
        assert_eq!(counts.total, 5);
        assert_eq!(counts.answer, 3);
        assert_eq!(counts.answer_applicable, 2);
        assert_eq!(counts.answer_not_applicable, 1, "spec-only evidence");
        assert_eq!(counts.abstain, 1);
        assert_eq!(counts.contradiction, 1);
        assert_eq!(counts.abstention_evaluated, 3);

        let metrics = result.metrics.expect("metrics");
        // ref_1 hits at rank 2, ref_5 at rank 1.
        assert!(close(metrics.recall(1).unwrap().value.unwrap(), 0.5));
        assert!(close(metrics.recall(3).unwrap().value.unwrap(), 1.0));
        assert!(close(metrics.mrr.value.unwrap(), (0.5 + 1.0) / 2.0));
        // ref_1 covers 1/1, ref_5 covers 1/2.
        assert!(close(metrics.evidence_coverage.value.unwrap(), 0.75));
        // ref_2 abstains (expected), ref_1 and ref_5 answer (expected).
        assert!(close(metrics.abstention_precision.value.unwrap(), 1.0));
        assert!(close(metrics.abstention_recall.value.unwrap(), 1.0));
        let latency = result.latency.expect("latency");
        assert_eq!(latency.samples, 3);
        assert_eq!(latency.p50_ms, Some(2.0));
        assert_eq!(result.config.get("depth").map(String::as_str), Some("10"));
    }

    #[test]
    fn the_threshold_decides_abstention() {
        let (set, sources) = fixture();
        let mut results = results();
        results.get_mut("ref_2").unwrap().ranked = recalled(&[("mem_z", 0.5)]);
        let config = BaselineConfig {
            abstain_min_score: 1.0,
            ..BaselineConfig::default()
        };
        let metrics = score_baseline(&set, &sources, &results, &config)
            .expect("score")
            .metrics
            .expect("metrics");
        assert!(close(metrics.abstention_recall.value.unwrap(), 1.0));
        let metrics = score_baseline(&set, &sources, &results, &BaselineConfig::default())
            .expect("score")
            .metrics
            .expect("metrics");
        assert!(close(metrics.abstention_recall.value.unwrap(), 0.0));
    }

    #[test]
    fn a_missing_result_or_bad_config_is_refused() {
        let (set, sources) = fixture();
        let mut partial = results();
        partial.remove("ref_5");
        let error = score_baseline(&set, &sources, &partial, &BaselineConfig::default());
        assert_eq!(error.unwrap_err().code(), "invalid");
        let shallow = BaselineConfig {
            depth: 3,
            ..BaselineConfig::default()
        };
        assert_eq!(
            score_baseline(&set, &sources, &results(), &shallow)
                .unwrap_err()
                .code(),
            "invalid"
        );
        let negative = BaselineConfig {
            abstain_min_score: f64::NAN,
            ..BaselineConfig::default()
        };
        assert!(negative.validate().is_err());
    }

    #[test]
    fn nothing_to_score_is_not_measured() {
        let (mut set, sources) = fixture();
        set.items
            .retain(|item| item.reflection_id == "ref_3" || item.reflection_id == "ref_4");
        let result = score_baseline(&set, &sources, &BTreeMap::new(), &BaselineConfig::default())
            .expect("score");
        assert!(!result.is_measured());
        assert!(result.metrics.is_none());
        assert_eq!(result.counts.unwrap().answer_not_applicable, 1);
    }

    async fn run_once(
        set: &EvaluationSet,
        sources: &EvidenceSources,
        canned: &BTreeMap<String, RecallResult>,
    ) -> (SystemResult, Vec<String>) {
        let mut asked = Vec::new();
        let result = run_baseline_with(
            set,
            sources,
            &BaselineConfig::default(),
            |question: String, limit: usize| {
                assert_eq!(limit, DEFAULT_RECALL_DEPTH);
                let id = set
                    .items
                    .iter()
                    .find(|item| item.question == question)
                    .map(|item| item.reflection_id.clone())
                    .expect("a set question");
                asked.push(id.clone());
                let ranked = canned
                    .get(&id)
                    .map(|result| result.ranked.clone())
                    .unwrap_or_default();
                async move { Ok::<Vec<RecalledMemory>, TrainingError>(ranked) }
            },
        )
        .await
        .expect("run");
        (result, asked)
    }

    #[tokio::test]
    async fn the_runner_queries_only_scorable_items_deterministically() {
        let (set, sources) = fixture();
        let canned = results();
        let (first, asked) = run_once(&set, &sources, &canned).await;
        let (second, _) = run_once(&set, &sources, &canned).await;
        assert_eq!(
            asked,
            vec!["ref_1", "ref_2", "ref_5"],
            "contradiction and spec-only skipped"
        );
        assert_eq!(
            first.metrics, second.metrics,
            "metrics do not depend on time"
        );
        assert_eq!(first.counts, second.counts);

        // The stored report of the run has no question text.
        let report = EvaluationReport::new(
            &set,
            vec![first, SystemResult::learned_not_measured()],
            hardware(),
            vec![NOTE_LATENCY.into(), NOTE_RECALL_TIME.into()],
            0,
        )
        .expect("report");
        let text = serde_json::to_string(&report).expect("json");
        for question in QUESTIONS {
            assert!(!text.contains(question));
        }
        for item in &set.items {
            assert!(!text.contains(&item.question));
        }
    }
}

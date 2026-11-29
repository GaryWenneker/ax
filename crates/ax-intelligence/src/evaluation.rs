//! Measuring a capability against its baseline. Datasets are files with a
//! hash; each is split once, by a recorded seed, into a development part and
//! a holdout part. A difference is reported as a difference only when a
//! paired bootstrap interval excludes zero.
//!
//! The holdout part is read through [`Dataset::holdout_for_final`] and from
//! nowhere else; the gauntlet checks that by name.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sqlx::{Row, SqlitePool};

use crate::contract::{EvaluationResult, CONTRACT_VERSION};
use crate::error::IntelligenceError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExampleKind {
    Positive,
    /// Nothing is relevant: the right answer is to return nothing.
    Negative,
    Ambiguous,
    Security,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Example {
    pub id: String,
    pub kind: ExampleKind,
    pub query: String,
    /// Ids that should be returned. Empty for a negative example.
    #[serde(default)]
    pub relevant: Vec<String>,
    /// Free-form input of the capability under test (candidate blocks, a
    /// transcript, a spec). The engine does not read it.
    #[serde(default)]
    pub input: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dataset {
    pub name: String,
    pub capability: String,
    /// Who wrote it and how, in one sentence. Shown with every result.
    pub provenance: String,
    pub examples: Vec<Example>,
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

impl Dataset {
    pub fn parse(text: &str) -> Result<Self, IntelligenceError> {
        let dataset: Dataset = serde_json::from_str(text)
            .map_err(|error| IntelligenceError::MalformedResponse(format!("dataset: {error}")))?;
        let mut ids: Vec<&str> = dataset
            .examples
            .iter()
            .map(|example| example.id.as_str())
            .collect();
        ids.sort_unstable();
        if ids.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(IntelligenceError::MalformedResponse(
                "dataset: an example id appears twice".into(),
            ));
        }
        if dataset
            .examples
            .iter()
            .any(|example| (example.kind == ExampleKind::Negative) != example.relevant.is_empty())
        {
            return Err(IntelligenceError::MalformedResponse(
                "dataset: only a negative example has no relevant id".into(),
            ));
        }
        Ok(dataset)
    }

    /// blake3 of the examples in id order: the same content has the same hash
    /// whatever the order in the file.
    pub fn hash(&self) -> String {
        let mut examples: Vec<&Example> = self.examples.iter().collect();
        examples.sort_by(|a, b| a.id.cmp(&b.id));
        let mut hasher = blake3::Hasher::new();
        hasher.update(self.capability.as_bytes());
        for example in examples {
            let text = serde_json::to_string(example).unwrap_or_default();
            hasher.update(&(text.len() as u64).to_le_bytes());
            hasher.update(text.as_bytes());
        }
        hasher.finalize().to_hex().to_string()
    }

    fn in_holdout(example: &Example, seed: u64, holdout_percent: u8) -> bool {
        let mut key = seed.to_le_bytes().to_vec();
        key.extend_from_slice(example.id.as_bytes());
        fnv(&key) % 100 < u64::from(holdout_percent.min(100))
    }

    /// The part to develop against.
    pub fn development(&self, seed: u64, holdout_percent: u8) -> Vec<&Example> {
        self.examples
            .iter()
            .filter(|example| !Self::in_holdout(example, seed, holdout_percent))
            .collect()
    }

    /// The part that is looked at once, by the final evaluation.
    pub fn holdout_for_final(&self, seed: u64, holdout_percent: u8) -> Vec<&Example> {
        self.examples
            .iter()
            .filter(|example| Self::in_holdout(example, seed, holdout_percent))
            .collect()
    }
}

/// What a strategy returned for one example. An empty `ranked` is an abstention.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Outcome {
    pub example_id: String,
    pub ranked: Vec<String>,
    pub tokens: u64,
    pub cost_micros: i64,
    pub latency_ms: u64,
}

fn reciprocal_rank(example: &Example, ranked: &[String]) -> f64 {
    ranked
        .iter()
        .position(|id| example.relevant.contains(id))
        .map_or(0.0, |index| 1.0 / (index + 1) as f64)
}

fn recall_at(example: &Example, ranked: &[String], k: usize) -> f64 {
    if example.relevant.is_empty() {
        return 0.0;
    }
    let found = example
        .relevant
        .iter()
        .filter(|id| ranked.iter().take(k).any(|ranked| ranked == *id))
        .count();
    found as f64 / example.relevant.len() as f64
}

fn precision_at(example: &Example, ranked: &[String], k: usize) -> f64 {
    let top: Vec<&String> = ranked.iter().take(k).collect();
    if top.is_empty() {
        return 0.0;
    }
    top.iter()
        .filter(|id| example.relevant.contains(id))
        .count() as f64
        / top.len() as f64
}

fn ndcg_at(example: &Example, ranked: &[String], k: usize) -> f64 {
    let gain = |index: usize| 1.0 / ((index + 2) as f64).log2();
    let dcg: f64 = ranked
        .iter()
        .take(k)
        .enumerate()
        .filter(|(_, id)| example.relevant.contains(id))
        .map(|(index, _)| gain(index))
        .sum();
    let ideal: f64 = (0..example.relevant.len().min(k)).map(gain).sum();
    if ideal == 0.0 {
        0.0
    } else {
        dcg / ideal
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Score {
    pub metrics: BTreeMap<String, f64>,
    /// Reciprocal rank per example, in example order, for the paired test.
    pub per_example: Vec<f64>,
    pub samples: u64,
}

/// Score the outcomes of one strategy. An example without an outcome counts
/// as an abstention. Ranking metrics are averaged over the examples that have
/// something relevant; the abstention metrics use all of them.
pub fn score(examples: &[&Example], outcomes: &[Outcome]) -> Score {
    let by_id: BTreeMap<&str, &Outcome> = outcomes
        .iter()
        .map(|outcome| (outcome.example_id.as_str(), outcome))
        .collect();
    let empty = Outcome::default();
    let mut sums: BTreeMap<&str, f64> = BTreeMap::new();
    let mut per_example = Vec::new();
    let (
        mut answerable,
        mut negatives,
        mut false_positives,
        mut abstained_right,
        mut answered_right,
    ) = (0u64, 0u64, 0u64, 0u64, 0u64);
    let (mut tokens, mut cost, mut latency) = (0u64, 0i64, 0u64);
    for example in examples {
        let outcome = by_id.get(example.id.as_str()).copied().unwrap_or(&empty);
        tokens += outcome.tokens;
        cost += outcome.cost_micros;
        latency += outcome.latency_ms;
        if example.kind == ExampleKind::Negative {
            negatives += 1;
            if outcome.ranked.is_empty() {
                abstained_right += 1;
            } else {
                false_positives += 1;
            }
            per_example.push(f64::from(u8::from(outcome.ranked.is_empty())));
            continue;
        }
        answerable += 1;
        if !outcome.ranked.is_empty() {
            answered_right += 1;
        }
        let rr = reciprocal_rank(example, &outcome.ranked);
        per_example.push(rr);
        *sums.entry("mrr").or_default() += rr;
        for (name, k) in [
            ("recall_at_1", 1),
            ("recall_at_3", 3),
            ("recall_at_5", 5),
            ("recall_at_10", 10),
        ] {
            *sums.entry(name).or_default() += recall_at(example, &outcome.ranked, k);
        }
        *sums.entry("precision_at_3").or_default() += precision_at(example, &outcome.ranked, 3);
        *sums.entry("ndcg_at_10").or_default() += ndcg_at(example, &outcome.ranked, 10);
    }
    let total = examples.len() as f64;
    let mut metrics: BTreeMap<String, f64> = [
        "mrr",
        "recall_at_1",
        "recall_at_3",
        "recall_at_5",
        "recall_at_10",
        "precision_at_3",
        "ndcg_at_10",
    ]
    .iter()
    .map(|name| {
        (
            (*name).to_string(),
            if answerable == 0 {
                0.0
            } else {
                sums.get(name).copied().unwrap_or(0.0) / answerable as f64
            },
        )
    })
    .collect();
    metrics.insert(
        "false_positive_rate".into(),
        if negatives == 0 {
            0.0
        } else {
            false_positives as f64 / negatives as f64
        },
    );
    metrics.insert(
        "abstention_accuracy".into(),
        if total == 0.0 {
            0.0
        } else {
            (abstained_right + answered_right) as f64 / total
        },
    );
    metrics.insert(
        "mean_latency_ms".into(),
        if total == 0.0 {
            0.0
        } else {
            latency as f64 / total
        },
    );
    metrics.insert("tokens".into(), tokens as f64);
    metrics.insert("cost".into(), cost as f64 / 1_000_000.0);
    Score {
        metrics,
        per_example,
        samples: examples.len() as u64,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Comparison {
    pub baseline: BTreeMap<String, f64>,
    pub candidate: BTreeMap<String, f64>,
    /// Mean of candidate minus baseline over the per-example scores.
    pub difference: f64,
    /// 95 percent paired bootstrap interval of that mean.
    pub interval: (f64, f64),
    /// `better`, `worse` or `no measured difference`.
    pub verdict: &'static str,
    pub samples: u64,
}

/// Compare two strategies scored on the same examples. With fewer than two
/// examples, or with an interval that contains zero, there is no measured
/// difference, whatever the means say.
pub fn compare(baseline: &Score, candidate: &Score, seed: u64) -> Comparison {
    let n = baseline.per_example.len().min(candidate.per_example.len());
    let deltas: Vec<f64> = (0..n)
        .map(|index| candidate.per_example[index] - baseline.per_example[index])
        .collect();
    let mean = |values: &[f64]| {
        if values.is_empty() {
            0.0
        } else {
            values.iter().sum::<f64>() / values.len() as f64
        }
    };
    let difference = mean(&deltas);
    let interval = if n < 2 {
        (f64::NEG_INFINITY, f64::INFINITY)
    } else {
        let mut state = seed | 1;
        let mut next = || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as usize
        };
        let mut means: Vec<f64> = (0..2_000)
            .map(|_| {
                let sample: Vec<f64> = (0..n).map(|_| deltas[next() % n]).collect();
                mean(&sample)
            })
            .collect();
        means.sort_by(f64::total_cmp);
        (means[49], means[1949])
    };
    let verdict = if interval.0 > 0.0 {
        "better"
    } else if interval.1 < 0.0 {
        "worse"
    } else {
        "no measured difference"
    };
    Comparison {
        baseline: baseline.metrics.clone(),
        candidate: candidate.metrics.clone(),
        difference,
        interval,
        verdict,
        samples: n as u64,
    }
}

/// Where a result came from, for the stored record.
pub struct Run<'a> {
    pub evaluation_id: &'a str,
    pub project_id: &'a str,
    pub dataset: &'a Dataset,
    /// `development` or `holdout`.
    pub split: &'a str,
    pub strategy_version: &'a str,
    pub provider: &'a str,
    pub model: &'a str,
    pub now_ms: i64,
}

pub async fn store(
    pool: &SqlitePool,
    run: &Run<'_>,
    score: &Score,
) -> Result<EvaluationResult, IntelligenceError> {
    let result = EvaluationResult {
        schema_version: CONTRACT_VERSION,
        evaluation_id: run.evaluation_id.to_string(),
        capability: run.dataset.capability.clone(),
        dataset_hash: run.dataset.hash(),
        split: run.split.to_string(),
        strategy_version: run.strategy_version.to_string(),
        provider: run.provider.to_string(),
        model: run.model.to_string(),
        metrics: score.metrics.clone(),
        sample_count: score.samples,
        created_at_ms: run.now_ms,
    };
    let json = serde_json::to_string(&result)
        .map_err(|error| IntelligenceError::Storage(error.to_string()))?;
    sqlx::query("INSERT INTO intelligence_evaluations (evaluation_id, project_id, capability, result_json, created_at_ms) VALUES (?, ?, ?, ?, ?)")
        .bind(&result.evaluation_id)
        .bind(run.project_id)
        .bind(&result.capability)
        .bind(json)
        .bind(run.now_ms)
        .execute(pool)
        .await
        .map_err(|error| IntelligenceError::Storage(error.to_string()))?;
    Ok(result)
}

/// Stored results of one project, newest first.
pub async fn list(
    pool: &SqlitePool,
    project_id: &str,
    capability: Option<&str>,
) -> Result<Vec<EvaluationResult>, IntelligenceError> {
    let rows = sqlx::query(
        "SELECT result_json FROM intelligence_evaluations WHERE project_id = ? AND (? IS NULL OR capability = ?)
         ORDER BY created_at_ms DESC, evaluation_id DESC",
    )
    .bind(project_id)
    .bind(capability)
    .bind(capability)
    .fetch_all(pool)
    .await
    .map_err(|error| IntelligenceError::Storage(error.to_string()))?;
    Ok(rows
        .iter()
        .filter_map(|row| serde_json::from_str(&row.get::<String, _>("result_json")).ok())
        .collect())
}

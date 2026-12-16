//! The benchmark report (P15.H, plan decision 9). Round R09 builds it
//! from a run directory (`ax-bench run --out <dir>`): `report.json`
//! ([`json`]) and `REPORT.md` ([`markdown`]). Every arm result is an
//! `ax_training` [`SystemResult`], so the report is compatible with
//! `ax_training::evaluation::EvaluationReport`.
//!
//! What it holds:
//! - the environment (R07 [`crate::env::capture`], taken at run time), the
//!   configuration and the dataset hashes;
//! - per-arm, per-category tables with n and CIs; a memory arm on a
//!   category whose evidence is code only is "not applicable", never 0
//!   (R05-F09);
//! - the strongest baseline: per category, the best pre-registered arm on
//!   MRR, held-out in the measurement run (plan decision 4);
//! - the inconclusive rule: a difference whose CI includes 0 is
//!   `inconclusive` (plan decision 7);
//! - previously-seen sets in their own table, never pooled;
//! - overhead, fallback, parity, leakage, resources and cost ($0);
//! - the gate verdicts, when `gates-verdict.json` is there;
//! - "Not measured and why", nondeterminism, the reproduction commands;
//! - bottlenecks ranked by P95 share and by error mass per category, each
//!   with a proposed corrective item and no fix (plan decision 10);
//! - the honesty caveats.
//!
//! [`build_report`] is pure; [`load_inputs`] reads the run directory.

pub mod json;
pub mod markdown;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ax_training::evaluation::{
    bootstrap_interval, compute_retrieval_metrics, summarise_latency, AbstentionOutcome,
    BootstrapConfig, Interval, ItemCounts, LatencySummary, MetricValue, RankingOutcome,
    SystemResult, SystemStatus, LEARNED_NOT_MEASURED_REASON, MAX_K,
};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use crate::answer::{AnswerMetrics, EXECUTIVE_METRICS, EXECUTIVE_NOT_MEASURED_REASON};
use crate::arms::{ArmId, PREREGISTERED_ARMS};
use crate::env::Environment;
use crate::env::{Provenance, Stamped};
use crate::fallback::FallbackMeasurement;
use crate::frozen::{self, AgreementRow, Frozen, FrozenHashRow};
use crate::gates::{self, GatesReport, LeakageArtefact};
use crate::overhead::{AbRead, AbSummary, AbToggle};
use crate::resources::{self, ResourceSample};
use crate::retrieval::{CaseScore, RunOutput};
use crate::schema::{Category, Split};
use crate::transport::{ParityReport, RestForbiddenOutcome};

/// Version of [`BenchReport`].
pub const REPORT_SCHEMA_VERSION: u32 = 1;

/// `environment.json` in a run directory: [`Environment`] at run time.
pub const ENVIRONMENT_FILE: &str = "environment.json";
/// `fallback.json` in a run directory: R06 `Vec<FallbackMeasurement>`.
pub const FALLBACK_FILE: &str = "fallback.json";
/// `rest-forbidden.json` in a run directory: R06 [`RestForbiddenOutcome`].
pub const REST_FORBIDDEN_FILE: &str = "rest-forbidden.json";
/// The report written next to the artefacts.
pub const REPORT_JSON_FILE: &str = "report.json";
/// The Markdown report written next to the artefacts.
pub const REPORT_MARKDOWN_FILE: &str = "REPORT.md";
/// The previously-seen coding set (P15-F01), relative to the repository.
pub const CODING_SET: &str = "benchmarks/memory/coding.json";
/// The previously-seen graph-discovery set (P15-F02).
pub const GRAPH_DISCOVERY_SET: &str = "benchmarks/memory/graph-discovery-independent.json";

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

/// One row of the per-arm, per-category table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableRow {
    pub arm: ArmId,
    /// `None`: the arm over every category of the split.
    pub category: Option<Category>,
    /// False when the arm cannot deliver this category's evidence (a
    /// memory arm on code-only evidence, R05-F09). Its metrics are then
    /// absent, never 0.
    pub applicable: bool,
    pub note: Option<String>,
    /// `measured`, or `not_measured: <reason>`.
    pub status: String,
    /// Cases scored (`ItemCounts::total`).
    pub n: u64,
    /// Answer cases (`ItemCounts::answer`).
    pub answer_n: u64,
    pub mrr: Option<MetricValue>,
    pub recall_at_5: Option<MetricValue>,
    pub evidence_recall_at_10: Option<MetricValue>,
    pub abstention_precision: Option<MetricValue>,
    pub abstention_recall: Option<MetricValue>,
    pub latency_p50_ms: Option<f64>,
    pub latency_p95_ms: Option<f64>,
}

/// What the CI of a paired difference says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DifferenceVerdict {
    /// The CI includes 0, or there is none: nothing is claimed.
    Inconclusive,
    /// The CI lies above 0.
    ABetter,
    /// The CI lies below 0.
    BBetter,
}

/// A paired difference of per-case reciprocal rank, `a - b`, over the
/// answer cases both arms scored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Difference {
    pub label: String,
    pub category: Option<Category>,
    pub a: ArmId,
    pub b: ArmId,
    /// Always `mrr`.
    pub metric: String,
    /// Paired cases.
    pub n: u64,
    pub delta: Option<f64>,
    /// Bootstrap 95% CI of the mean delta (`ax_training` bootstrap, the
    /// run's seed).
    pub ci95: Option<Interval>,
    pub verdict: DifferenceVerdict,
}

/// The strongest pre-registered arm of a category on MRR.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrongestBaseline {
    pub category: Category,
    /// The split the MRR comes from; decision 4 names held-out.
    pub split: Split,
    pub arm: ArmId,
    pub mrr: f64,
    pub n: u64,
    pub ci95: Option<Interval>,
    pub runner_up: Option<ArmId>,
    pub runner_up_mrr: Option<f64>,
    /// Its lead over the runner-up.
    pub lead: Option<Difference>,
    /// True when the lead's CI includes 0 or there is no runner-up;
    /// nothing is claimed on an inconclusive result (plan decision 7).
    pub inconclusive: bool,
    pub note: Option<String>,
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

/// A metric, system or artefact that was not measured, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotMeasuredItem {
    pub item: String,
    /// `DEFERRED`, `NOT_MEASURED` or `NOT_APPLICABLE`.
    pub status: String,
    pub reason: String,
    /// The owner decision or finding behind it (OD-26, P15-F05, ...).
    pub decided_by: Option<String>,
    /// True for DEFERRED items (P15.D) rather than merely unmeasured ones.
    pub deferred: bool,
}

/// What a bottleneck ranking is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BottleneckKind {
    /// Share of the summed P95 latency of the arm-category cells.
    LatencyP95Share,
    /// Share of the production arm's errors, per category.
    ErrorMass,
    /// A disabled-mode A/B whose P95 grows with the feature on.
    Overhead,
}

/// A measured bottleneck with a proposed corrective item, never a fix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bottleneck {
    pub kind: BottleneckKind,
    /// 1-based within its kind.
    pub rank: u32,
    pub arm: Option<ArmId>,
    pub category: Option<Category>,
    /// The share of the kind's total (0..1), or the P95 delta in percent
    /// for [`BottleneckKind::Overhead`].
    pub share: f64,
    pub summary: String,
    pub evidence: String,
    pub proposed_corrective_item: String,
}

/// The routed arm's fallback frequency, from the run diagnostics.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutedFallback {
    pub calls: u64,
    /// `answered_by` -> calls.
    pub answered_by: BTreeMap<String, u64>,
    pub fell_back: u64,
    pub errors: u64,
}

/// Resources and cost.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResourcesSection {
    /// The whole retrieval run.
    pub run: Option<ResourceSample>,
    /// Wall time per case over its arms, in ms.
    pub case_wall_ms: LatencySummary,
    pub case_cpu_seconds_total: Option<f64>,
    pub case_rss_bytes_max: Option<u64>,
    /// Always 0: the baseline makes no paid external call (§1.8).
    pub external_spend_usd: f64,
}

/// The whole report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchReport {
    pub schema_version: u32,
    /// The run directory the report was built from.
    pub run_dir: String,
    pub split: Split,
    pub set_id: String,
    pub fixture_version: String,
    pub environment: Environment,
    /// `run` (environment.json), `report` (captured when the report was
    /// built) or `none`.
    pub environment_source: String,
    /// The recorded configuration (seed, repetitions, threshold, flags).
    pub config: BTreeMap<String, String>,
    /// File or set -> `blake3:<hex>` (manifest, case file, gate file).
    pub dataset_hashes: BTreeMap<String, String>,
    /// Always true for fixture-v1; the report says the data is synthetic
    /// and labelled by one model family.
    pub synthetic_data: bool,
    pub arms: Vec<ArmResult>,
    pub table: Vec<TableRow>,
    pub answers: Vec<AnswerMetrics>,
    /// The learned side: never an arm, never measured (OD-26).
    pub learned: SystemResult,
    pub strongest_baseline: Vec<StrongestBaseline>,
    pub differences: Vec<Difference>,
    pub previously_seen: Vec<PreviouslySeenResult>,
    pub overhead: Option<Vec<AbSummary>>,
    pub fallback: Option<Vec<FallbackMeasurement>>,
    pub routed_fallback: RoutedFallback,
    pub parity: Option<ParityReport>,
    pub rest_forbidden: Option<RestForbiddenOutcome>,
    pub leakage: Option<LeakageArtefact>,
    pub resources: ResourcesSection,
    pub gates: Option<GatesReport>,
    pub not_measured: Vec<NotMeasuredItem>,
    pub nondeterminism: Vec<String>,
    /// Commands that reproduce the run.
    pub reproduction: Vec<String>,
    pub bottlenecks: Vec<Bottleneck>,
    pub caveats: Vec<String>,
    /// The frozen dataset hashes next to the ones this run computed
    /// (SV-F03).
    #[serde(default)]
    pub frozen_hashes: Vec<FrozenHashRow>,
    /// Per-category label agreement of the held-out adjudication (SV-F03).
    #[serde(default)]
    pub label_agreement: Vec<AgreementRow>,
    /// The commit `run.json` records (S09).
    #[serde(default)]
    pub run_commit: Option<String>,
}

/// Everything a report is built from. Each artefact is optional; a
/// missing one becomes a "Not measured" item.
#[derive(Debug, Clone, Default)]
pub struct ReportInputs {
    pub run_dir: String,
    pub run: Option<RunOutput>,
    /// `environment.json`, captured by `ax-bench run`.
    pub environment: Option<Environment>,
    /// Captured when the report is built; used only without `environment`.
    pub report_environment: Option<Environment>,
    pub parity: Option<ParityReport>,
    pub rest_forbidden: Option<RestForbiddenOutcome>,
    pub overhead: Option<Vec<AbSummary>>,
    pub fallback: Option<Vec<FallbackMeasurement>>,
    pub leakage: Option<LeakageArtefact>,
    pub gates: Option<GatesReport>,
    /// New `memory-bench` results (`memory-bench.json`).
    pub memory_bench: Option<Json>,
    /// `benchmarks/memory/coding.json`, for the relevant ids.
    pub coding: Option<Json>,
    /// Extra hashes (the gate file).
    pub extra_hashes: BTreeMap<String, String>,
    /// `FROZEN.json`, when read (`ax-bench report --frozen`).
    pub frozen: Option<Frozen>,
    /// The hash of the gate file given to [`load_inputs`].
    pub gates_file_hash: Option<String>,
    /// Artefacts that were present but could not be read.
    pub load_notes: Vec<String>,
}

fn read_optional<T: serde::de::DeserializeOwned>(
    path: &Path,
    notes: &mut Vec<String>,
) -> Option<T> {
    // Never a held-out case file: only run artefacts are read here.
    if crate::load::is_heldout_path(path) {
        notes.push(format!(
            "{}: names the held-out split; not read",
            path.display()
        ));
        return None;
    }
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            notes.push(format!("{}: not read ({error})", path.display()));
            return None;
        }
    };
    match serde_json::from_str(&text) {
        Ok(value) => Some(value),
        Err(error) => {
            notes.push(format!("{}: not parsed ({error})", path.display()));
            None
        }
    }
}

/// Whether an artefact comes from the same `ax-bench run` as `run.json`:
/// the same measured commit, build commit and dirty flag (C01a-F02). One
/// that does not is left out, so its section is NOT_MEASURED, and noted.
pub fn same_run(
    run: &RunOutput,
    provenance: &Provenance,
    what: &str,
    notes: &mut Vec<String>,
) -> bool {
    let same_commit = match (&run.commit, &provenance.commit) {
        (Some(a), Some(b)) => gates::same_commit(a, b),
        _ => false,
    };
    if same_commit && run.build_commit == provenance.build_commit && run.dirty == provenance.dirty {
        return true;
    }
    notes.push(format!(
        "{what}: records commit {:?}, build commit {:?}, dirty {:?}; run.json records {:?}, \
         {:?}, {:?}; not the same run, left out (C01a-F02)",
        provenance.commit,
        provenance.build_commit,
        provenance.dirty,
        run.commit,
        run.build_commit,
        run.dirty
    ));
    false
}

/// Reads every artefact of `run_dir` (fixed names, see [`gates`] and the
/// constants here), `coding` (the previously-seen coding set) and `gate_file`
/// (hashed only). `run.json` is required.
pub fn load_inputs(
    run_dir: &Path,
    coding: Option<&Path>,
    gate_file: Option<&Path>,
) -> anyhow::Result<ReportInputs> {
    let mut notes = Vec::new();
    let run_path = run_dir.join(gates::RUN_FILE);
    let run: RunOutput = {
        let text = std::fs::read_to_string(&run_path)
            .map_err(|e| anyhow::anyhow!("reading {}: {e}", run_path.display()))?;
        serde_json::from_str(&text)
            .map_err(|e| anyhow::anyhow!("parsing {}: {e}", run_path.display()))?
    };
    // C01a-F02: each of these records its provenance; one of another run
    // is left out.
    let rest_forbidden =
        read_optional::<RestForbiddenOutcome>(&run_dir.join(REST_FORBIDDEN_FILE), &mut notes)
            .filter(|outcome| {
                let provenance = Provenance {
                    commit: outcome.commit.clone(),
                    build_commit: outcome.build_commit.clone(),
                    dirty: outcome.dirty,
                };
                same_run(&run, &provenance, REST_FORBIDDEN_FILE, &mut notes)
            });
    let overhead =
        read_optional::<Stamped<Vec<AbSummary>>>(&run_dir.join(gates::OVERHEAD_FILE), &mut notes)
            .filter(|stamped| same_run(&run, &stamped.provenance, gates::OVERHEAD_FILE, &mut notes))
            .map(|stamped| stamped.items);
    let fallback = read_optional::<Stamped<Vec<FallbackMeasurement>>>(
        &run_dir.join(FALLBACK_FILE),
        &mut notes,
    )
    .filter(|stamped| same_run(&run, &stamped.provenance, FALLBACK_FILE, &mut notes))
    .map(|stamped| stamped.items);
    let mut extra_hashes = BTreeMap::new();
    let mut gates_file_hash = None;
    if let Some(path) = gate_file {
        if let Ok(bytes) = std::fs::read(path) {
            let hash = crate::schema::hash_bytes(&bytes);
            extra_hashes.insert(format!("gates:{}", path.display()), hash.clone());
            gates_file_hash = Some(hash);
        }
    }
    Ok(ReportInputs {
        run_dir: run_dir.display().to_string(),
        environment: read_optional(&run_dir.join(ENVIRONMENT_FILE), &mut notes),
        report_environment: None,
        parity: read_optional(&run_dir.join(gates::PARITY_FILE), &mut notes),
        rest_forbidden,
        overhead,
        fallback,
        leakage: read_optional(&run_dir.join(gates::LEAKAGE_FILE), &mut notes),
        gates: read_optional(&run_dir.join(gates::VERDICT_FILE), &mut notes),
        memory_bench: read_optional(&run_dir.join(gates::MEMORY_BENCH_FILE), &mut notes),
        coding: coding.and_then(|path| read_optional(path, &mut notes)),
        run: Some(run),
        extra_hashes,
        frozen: None,
        gates_file_hash,
        load_notes: notes,
    })
}

/// The bootstrap the run recorded (`bootstrap_resamples`, `bootstrap_seed`),
/// else the `ax_training` default.
pub fn run_bootstrap(config: &BTreeMap<String, String>) -> BootstrapConfig {
    let default = BootstrapConfig::default();
    BootstrapConfig {
        resamples: config
            .get("bootstrap_resamples")
            .and_then(|v| v.parse().ok())
            .unwrap_or(default.resamples),
        seed: config
            .get("bootstrap_seed")
            .and_then(|v| v.parse().ok())
            .unwrap_or(default.seed),
    }
}

/// Whether a CI says nothing: absent, or including 0.
pub fn is_inconclusive(ci: Option<Interval>) -> bool {
    verdict_for(ci) == DifferenceVerdict::Inconclusive
}

/// The verdict of a difference's CI: above 0, below 0, or inconclusive
/// (absent or including 0).
pub fn verdict_for(ci: Option<Interval>) -> DifferenceVerdict {
    match ci {
        Some(ci) if ci.low.is_finite() && ci.low > 0.0 => DifferenceVerdict::ABetter,
        Some(ci) if ci.high.is_finite() && ci.high < 0.0 => DifferenceVerdict::BBetter,
        _ => DifferenceVerdict::Inconclusive,
    }
}

fn reciprocal_ranks(
    scores: &[CaseScore],
    arm: ArmId,
    category: Option<Category>,
) -> BTreeMap<&str, f64> {
    scores
        .iter()
        .filter(|s| s.arm == arm && category.is_none_or(|c| s.category == c))
        .filter_map(|s| s.reciprocal_rank.map(|rr| (s.case_id.as_str(), rr)))
        .collect()
}

/// The paired difference `a - b` of per-case reciprocal rank over the
/// answer cases both arms scored (in `category`, or all), with a bootstrap
/// 95% CI from `ax_training::evaluation::bootstrap_interval`.
pub fn difference(
    label: &str,
    category: Option<Category>,
    a: ArmId,
    b: ArmId,
    scores: &[CaseScore],
    bootstrap: BootstrapConfig,
) -> Difference {
    let ra = reciprocal_ranks(scores, a, category);
    let rb = reciprocal_ranks(scores, b, category);
    let deltas: Vec<f64> = ra
        .iter()
        .filter_map(|(id, va)| rb.get(id).map(|vb| va - vb))
        .collect();
    let mean = |indices: &[usize]| -> Option<f64> {
        (!indices.is_empty())
            .then(|| indices.iter().map(|&i| deltas[i]).sum::<f64>() / indices.len() as f64)
    };
    let all: Vec<usize> = (0..deltas.len()).collect();
    let delta = mean(&all);
    let ci95 = if deltas.is_empty() {
        None
    } else {
        bootstrap_interval(deltas.len(), bootstrap, mean)
    };
    Difference {
        label: label.to_string(),
        category,
        a,
        b,
        metric: "mrr".into(),
        n: deltas.len() as u64,
        delta,
        ci95,
        verdict: verdict_for(ci95),
    }
}

/// Why a memory arm is not applicable to a category, when it is not:
/// every answer case of the category has code-only evidence (R05-F09).
fn not_applicable_reason(arm: ArmId, category: Category, scores: &[CaseScore]) -> Option<String> {
    if arm == ArmId::CodeGraph {
        return None;
    }
    let answers: Vec<&CaseScore> = scores
        .iter()
        .filter(|s| s.arm == arm && s.category == category && !s.expect_abstain)
        .collect();
    (!answers.is_empty() && answers.iter().all(|s| s.code_only_evidence)).then(|| {
        "every answer case of this category has code-only evidence (files, symbols), \
         which a memory arm cannot deliver (R05-F09)"
            .to_string()
    })
}

/// The table rows of `arms`: overall first, then per category, in
/// pre-registered order (as the run wrote them).
pub fn table_rows(arms: &[ArmResult], scores: &[CaseScore]) -> Vec<TableRow> {
    arms.iter()
        .map(|result| {
            let reason = result
                .category
                .and_then(|category| not_applicable_reason(result.arm, category, scores));
            let applicable = reason.is_none();
            let metrics = result.result.metrics.as_ref().filter(|_| applicable);
            let counts = result.result.counts.unwrap_or_default();
            let latency = result.result.latency;
            let status = match &result.result.status {
                SystemStatus::Measured => "measured".to_string(),
                SystemStatus::NotMeasured { reason } => format!("not_measured: {reason}"),
            };
            let note = reason.or_else(|| {
                (result.arm == ArmId::Structural).then(|| {
                    "the structural provider ranks by the case's files only; \
                     cases without files get nothing from it (R05-F02)"
                        .to_string()
                })
            });
            TableRow {
                arm: result.arm,
                category: result.category,
                applicable,
                note,
                status,
                n: counts.total,
                answer_n: counts.answer,
                mrr: metrics.map(|m| m.mrr),
                recall_at_5: metrics.and_then(|m| m.recall(5).copied()),
                evidence_recall_at_10: metrics.map(|m| m.evidence_coverage),
                abstention_precision: metrics.map(|m| m.abstention_precision),
                abstention_recall: metrics.map(|m| m.abstention_recall),
                latency_p50_ms: latency.and_then(|l| l.p50_ms),
                latency_p95_ms: latency.and_then(|l| l.p95_ms),
            }
        })
        .collect()
}

fn preregistered_order(arm: ArmId) -> usize {
    PREREGISTERED_ARMS
        .iter()
        .position(|spec| spec.id == arm)
        .unwrap_or(usize::MAX)
}

/// Per category, the applicable pre-registered arm with the highest MRR
/// (ties: pre-registered order), its lead over the runner-up as a paired
/// [`Difference`], and the inconclusive flag. Only [`PREREGISTERED_ARMS`]
/// compete; not-applicable cells and unmeasured MRRs never do.
pub fn strongest_baselines(
    table: &[TableRow],
    scores: &[CaseScore],
    split: Split,
    bootstrap: BootstrapConfig,
) -> Vec<StrongestBaseline> {
    let categories: BTreeSet<Category> = table.iter().filter_map(|row| row.category).collect();
    let mut out = Vec::new();
    for category in categories {
        let mut candidates: Vec<(&TableRow, f64)> = table
            .iter()
            .filter(|row| row.category == Some(category) && row.applicable)
            .filter(|row| PREREGISTERED_ARMS.iter().any(|spec| spec.id == row.arm))
            .filter_map(|row| {
                row.mrr
                    .and_then(|m| m.value)
                    .filter(|v| v.is_finite())
                    .map(|v| (row, v))
            })
            .collect();
        candidates.sort_by(|(a, va), (b, vb)| {
            vb.total_cmp(va)
                .then_with(|| preregistered_order(a.arm).cmp(&preregistered_order(b.arm)))
        });
        let Some((best, mrr)) = candidates.first().copied() else {
            continue;
        };
        let runner = candidates.get(1).copied();
        let lead = runner.map(|(other, _)| {
            difference(
                "strongest_lead",
                Some(category),
                best.arm,
                other.arm,
                scores,
                bootstrap,
            )
        });
        let inconclusive = lead.as_ref().is_none_or(|d| is_inconclusive(d.ci95));
        let note = match (&lead, split) {
            (None, _) => Some("no other applicable arm has an MRR here; nothing is claimed".into()),
            (Some(_), Split::Dev) => {
                Some("dev split: indicative only; decision 4 picks on held-out MRR".to_string())
            }
            (Some(_), Split::Heldout) => None,
        };
        out.push(StrongestBaseline {
            category,
            split,
            arm: best.arm,
            mrr,
            n: best.mrr.map(|m| m.n).unwrap_or(0),
            ci95: best.mrr.and_then(|m| m.ci95),
            runner_up: runner.map(|(row, _)| row.arm),
            runner_up_mrr: runner.map(|(_, v)| v),
            lead,
            inconclusive,
            note,
        });
    }
    out
}

/// The pre-registered comparisons, overall: routing on vs off (`routed`
/// vs `hybrid`), open files vs none (`hybrid+files` vs `hybrid`), and the
/// product vs the outside reference (`hybrid` vs `bm25-ref`).
pub const COMPARISONS: [(&str, ArmId, ArmId); 3] = [
    ("routing_on_vs_off", ArmId::Routed, ArmId::Hybrid),
    ("files_vs_none", ArmId::HybridFiles, ArmId::Hybrid),
    ("hybrid_vs_outside_reference", ArmId::Hybrid, ArmId::Bm25Ref),
];

/// The relevant ids of each `coding.json` question.
fn coding_relevant(coding: &Json) -> BTreeMap<String, Vec<String>> {
    coding
        .get("questions")
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
        .filter_map(|q| {
            let id = q.get("id")?.as_str()?.to_string();
            let relevant = q
                .get("relevant")
                .and_then(Json::as_array)
                .into_iter()
                .flatten()
                .filter_map(Json::as_str)
                .map(str::to_string)
                .collect();
            Some((id, relevant))
        })
        .collect()
}

fn strings(value: Option<&Json>) -> Vec<String> {
    value
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
        .filter_map(Json::as_str)
        .map(str::to_string)
        .collect()
}

/// The previously-seen `coding.json` set scored from new `memory-bench`
/// results with the `ax_training` metrics, one [`SystemResult`] per ranked
/// list (`ax`, `bm25`). A question whose relevant list is empty expects
/// abstention.
pub fn coding_results(
    coding: &Json,
    memory_bench: &Json,
    bootstrap: BootstrapConfig,
) -> Vec<SystemResult> {
    let relevant = coding_relevant(coding);
    let questions: Vec<&Json> = memory_bench
        .pointer("/coding/questions")
        .and_then(Json::as_array)
        .map(|q| q.iter().collect())
        .unwrap_or_default();
    [("ax", "memory_bench_ax"), ("bm25", "memory_bench_bm25")]
        .iter()
        .map(|(key, system)| {
            let mut ranking = Vec::new();
            let mut abstention = Vec::new();
            let mut counts = ItemCounts::default();
            for question in &questions {
                let Some(id) = question.get("id").and_then(Json::as_str) else {
                    continue;
                };
                let Some(relevant) = relevant.get(id) else {
                    continue;
                };
                let ranked = strings(question.get(*key));
                let expect_abstain = relevant.is_empty();
                let predicted = if *key == "ax" {
                    question
                        .get("abstained")
                        .and_then(Json::as_bool)
                        .unwrap_or(ranked.is_empty())
                } else {
                    ranked.is_empty()
                };
                counts.total += 1;
                abstention.push(AbstentionOutcome {
                    expected: expect_abstain,
                    predicted,
                });
                if expect_abstain {
                    counts.abstain += 1;
                    continue;
                }
                counts.answer += 1;
                counts.answer_applicable += 1;
                let top = &ranked[..ranked.len().min(MAX_K as usize)];
                ranking.push(RankingOutcome {
                    first_relevant_rank: top
                        .iter()
                        .position(|r| relevant.contains(r))
                        .map(|i| i as u32 + 1),
                    evidence_with_source: relevant.len() as u32,
                    evidence_covered: relevant.iter().filter(|r| top.contains(r)).count() as u32,
                });
            }
            counts.abstention_evaluated = abstention.len() as u64;
            if counts.total == 0 {
                return SystemResult::not_measured(
                    system,
                    "no question of the memory-bench results matches coding.json",
                );
            }
            let mut config = BTreeMap::new();
            config.insert("set".to_string(), CODING_SET.to_string());
            config.insert("ranked_list".to_string(), (*key).to_string());
            SystemResult {
                system: (*system).to_string(),
                status: SystemStatus::Measured,
                metrics: Some(compute_retrieval_metrics(&ranking, &abstention, bootstrap)),
                counts: Some(counts),
                latency: None,
                config,
            }
        })
        .collect()
}

fn item(item: &str, status: &str, reason: &str, decided_by: Option<&str>) -> NotMeasuredItem {
    NotMeasuredItem {
        item: item.to_string(),
        status: status.to_string(),
        reason: reason.to_string(),
        decided_by: decided_by.map(str::to_string),
        deferred: status == "DEFERRED",
    }
}

/// Every item that is not measured, with its reason: the fixed ones (P15.D,
/// the executive-model metrics, model approval, public sets, ...) and
/// whatever this run directory lacks.
pub fn not_measured_items(inputs: &ReportInputs, report: &BenchReport) -> Vec<NotMeasuredItem> {
    let mut items = vec![item(
        "P15.D learned memory (the learned side and the learned hybrid, P10)",
        "DEFERRED",
        &format!(
            "{LEARNED_NOT_MEASURED_REASON}; no model is downloaded, trained, approved or activated"
        ),
        Some("OD-26"),
    )];
    for metric in EXECUTIVE_METRICS {
        items.push(item(
            &format!("executive-model metric {metric}"),
            "NOT_MEASURED",
            EXECUTIVE_NOT_MEASURED_REASON,
            Some("plan decision 6"),
        ));
    }
    items.push(item(
        "model approval",
        "NOT_APPLICABLE",
        "P09 is deferred and no model can be approved or activated; only the G6 invariant \
         (activate and rollback deferred, adapters draft, learned never routed) is checked",
        Some("OD-26, P09"),
    ));
    items.push(item(
        "public sets (LongMemEval, LoCoMo)",
        "NOT_MEASURED",
        "no local files were supplied, and nothing is downloaded",
        Some("OD-26"),
    ));
    items.push(item(
        "neural (ONNX) embeddings",
        "NOT_APPLICABLE",
        "rejected for production (docs/specs/ax-neural/PRODUCTION-DECISION.md); no arm uses them",
        Some("P15 plan, P15.B"),
    ));
    items.push(item(
        "point-in-time retrieval by AX",
        "NOT_MEASURED",
        "no provider accepts freshness.as_of_ms; the benchmark emulates a point in time by \
         materialising the fixture per cut, so AX's own 'as of' answers are not measured",
        Some("R05-F01"),
    ));
    items.push(item(
        "regression against the pre-spec binary",
        "NOT_MEASURED",
        "no pre-spec binary exists and P01 is not rebuilt; disabled-mode regression is the \
         interleaved A/B within the run, and the P01 figures are indicative only",
        Some("P15-F05, OD-38"),
    ));
    items.push(item(
        "overhead at 100k rows",
        "NOT_MEASURED",
        "ax-bench run measures the A/B on the materialised fixture; the 100k-row A/B is the \
         ignored test overhead_at_100k_rows, and brain_scale 100k is a G4 input",
        Some("plan decision 5"),
    ));
    // SV-F04: section 7 metrics this baseline does not measure.
    for (what, status, reason, by) in [
        (
            "GPU use",
            "NOT_APPLICABLE",
            "no GPU is used or available: retrieval runs on the CPU and no model is loaded",
            "OD-26",
        ),
        (
            "model loading and training time",
            "DEFERRED",
            "no learned model is loaded or trained; the learned side is P15.D",
            "OD-26, P15.D",
        ),
        (
            "dataset and artefact sizes for learned models",
            "DEFERRED",
            "no training dataset or adapter is built; the learned side is P15.D",
            "OD-26, P15.D",
        ),
        (
            "cache tokens",
            "NOT_MEASURED",
            "no executive model runs, so there is no prompt cache to count",
            "plan decision 6",
        ),
        (
            "total operating cost",
            "NOT_MEASURED",
            "no executive model runs; the external spend of the baseline is $0 and is \
             reported under resources, but the cost of an agent turn is not measured",
            "plan decision 6",
        ),
        (
            "seeding-failure rate",
            "NOT_MEASURED",
            "G2 reports the seeding suites as pass or fail only; no per-invocation failure \
             rate is collected",
            "SV-F04",
        ),
    ] {
        items.push(item(what, status, reason, Some(by)));
    }
    items.push(item(
        "previously-seen set graph-discovery-independent.json",
        "NOT_MEASURED",
        "its result is the independent_graph_discovery test outcome (tests.json), not a \
         ranked result this report can score",
        Some("P15-F02"),
    ));

    if report.split != Split::Heldout {
        items.push(item(
            "strongest baseline on held-out MRR",
            "NOT_MEASURED",
            "this run is the dev split; the strongest baseline is shown on dev MRR and is \
             indicative only",
            Some("plan decision 4"),
        ));
    }
    let present: BTreeSet<Category> = report.table.iter().filter_map(|r| r.category).collect();
    for category in Category::ALL {
        let empty = frozen::EMPTY_CATEGORIES
            .iter()
            .find(|e| e.category == category.as_str());
        if !present.contains(&category) {
            match empty {
                // SV-F06: why the category has no case, and what covers it.
                Some(empty) => items.push(item(
                    &format!("category {category}"),
                    "NOT_MEASURED",
                    &format!(
                        "no case of this split is in this category: {}; covered by {}",
                        empty.reason, empty.covered_by
                    ),
                    Some("SV-F06, OD-39"),
                )),
                None => items.push(item(
                    &format!("category {category}"),
                    "NOT_MEASURED",
                    "no case of this split is in this category",
                    None,
                )),
            }
        } else if let Some(empty) = empty {
            items.push(item(
                &format!("category {category} (too few records)"),
                "NOT_MEASURED",
                &format!(
                    "{}; reported, but no conclusion is drawn on it; covered by {}",
                    empty.reason, empty.covered_by
                ),
                Some("SV-F06, OD-39"),
            ));
        } else if !report
            .strongest_baseline
            .iter()
            .any(|b| b.category == category)
        {
            items.push(item(
                &format!("strongest baseline for {category}"),
                "NOT_MEASURED",
                "no applicable arm has an MRR here (no answer case, or every cell is not \
                 applicable)",
                Some("plan decision 4"),
            ));
        }
    }
    for row in report.table.iter().filter(|r| r.category.is_none()) {
        if let Some(reason) = row.status.strip_prefix("not_measured: ") {
            items.push(item(
                &format!("arm {}", row.arm),
                "NOT_MEASURED",
                reason,
                None,
            ));
        }
    }
    match &inputs.environment {
        Some(_) => {}
        None => items.push(item(
            "environment at run time",
            "NOT_MEASURED",
            if inputs.report_environment.is_some() {
                "environment.json is absent; the environment shown was captured when the \
                 report was built"
            } else {
                "environment.json is absent and none was captured"
            },
            None,
        )),
    }
    match &inputs.parity {
        None => items.push(item(
            "transport parity (G1)",
            "NOT_MEASURED",
            "parity.json is absent (ax-bench run --no-parity, or the run did not reach it)",
            Some("R08-F01"),
        )),
        Some(parity) => {
            for skipped in &parity.skipped {
                items.push(item(
                    &format!("transport {} in the parity run", skipped.transport.as_str()),
                    "NOT_MEASURED",
                    &skipped.reason,
                    Some("R06-F5, R08-F06"),
                ));
            }
        }
    }
    if inputs.rest_forbidden.is_none() {
        items.push(item(
            "REST forbidden (403 prohibited, OD-31)",
            "NOT_MEASURED",
            "rest-forbidden.json is absent (ax-bench run --no-parity)",
            None,
        ));
    }
    if inputs.overhead.is_none() {
        items.push(item(
            "disabled-mode overhead A/B (G5)",
            "NOT_MEASURED",
            "overhead.json is absent (ax-bench run --no-overhead)",
            Some("R08-F01"),
        ));
    }
    if inputs.fallback.is_none() {
        items.push(item(
            "fallback under injected faults",
            "NOT_MEASURED",
            "fallback.json is absent (ax-bench run --no-fallback)",
            None,
        ));
    }
    match &inputs.leakage {
        None => items.push(item(
            "leakage counts (G3)",
            "NOT_MEASURED",
            "leakage.json is absent",
            Some("R08-F01"),
        )),
        Some(leakage) if leakage.transports.is_empty() => items.push(item(
            "leakage over transports",
            "NOT_MEASURED",
            "no transport output was counted (the parity run was skipped)",
            None,
        )),
        Some(_) => {}
    }
    if inputs.gates.is_none() {
        items.push(item(
            "gate verdicts G1-G6",
            "NOT_MEASURED",
            "gates-verdict.json is absent; run scripts/release-gates.sh --run <dir>",
            None,
        ));
    }
    if inputs.memory_bench.is_none() || inputs.coding.is_none() {
        items.push(item(
            "previously-seen set coding.json",
            "NOT_MEASURED",
            if inputs.memory_bench.is_none() {
                "memory-bench.json is absent from the run directory"
            } else {
                "benchmarks/memory/coding.json was not read"
            },
            Some("P15-F01"),
        ));
    }
    match &report.resources.run {
        None => items.push(item(
            "run resources",
            "NOT_MEASURED",
            "run.json has no run_resources",
            None,
        )),
        Some(sample) => {
            for (field, reason) in resources::not_measured(sample) {
                items.push(item(
                    &format!("run resource {field}"),
                    "NOT_MEASURED",
                    reason,
                    None,
                ));
            }
        }
    }
    for note in &inputs.load_notes {
        items.push(item("artefact", "NOT_MEASURED", note, None));
    }
    items
}

/// The commands that reproduce this run, from its recorded configuration.
pub fn reproduction(report: &BenchReport) -> Vec<String> {
    let config = &report.config;
    let get = |key: &str, default: &str| -> String {
        config
            .get(key)
            .cloned()
            .unwrap_or_else(|| default.to_string())
    };
    let mut commands = Vec::new();
    if let Some(commit) = &report.environment.commit {
        commands.push(format!("git checkout {commit}"));
    }
    commands.push("cargo build --release -p ax-bench".to_string());
    let mut run = String::new();
    if report.split == Split::Heldout {
        run.push_str("AX_BENCH_HELDOUT=1 ");
    }
    run.push_str(&format!(
        "ax-bench run --split {} --cases {} --fixture {} --out {}",
        report.split,
        get("cases_path", "<cases file>"),
        get("fixture_path", "benchmarks/intelligence/fixture-v1"),
        report.run_dir
    ));
    if let Some(bin) = config.get("ax_bin") {
        run.push_str(&format!(" --ax-bin {bin}"));
    }
    for flag in ["parity", "overhead", "fallback"] {
        if config.get(flag).map(String::as_str) == Some("skipped") {
            run.push_str(&format!(" --no-{flag}"));
        }
    }
    commands.push(run);
    commands.push(format!("scripts/release-gates.sh --run {}", report.run_dir));
    commands.push(format!("ax-bench report --run {}", report.run_dir));
    commands
}

/// The honesty caveats every report carries.
pub fn caveats(report: &BenchReport) -> Vec<String> {
    let mut caveats = vec![
        "The data is synthetic (fixture-v1): two invented projects, under 1 MB.".to_string(),
        "The cases and labels were written by agents of one model family; under OD-03 they \
         count as independent, with the same caveat as same-model audits."
            .to_string(),
        "Per-category n is small: a difference whose CI includes 0 is inconclusive, and \
         nothing is claimed or promoted on it."
            .to_string(),
        "No answer quality is measured: the benchmark measures what AX delivers (evidence, \
         abstention, leakage); executive-model metrics are NOT_MEASURED and never imputed."
            .to_string(),
        "Zero leakage in this suite is not proof that no leak exists (SPEC §7).".to_string(),
        "G3 counts real leaks only (OD-39): another project's records, records of a project \
         whose grant was revoked at the case's point in time, purged records and denied-project \
         canary text, on AX's arms and transports (bm25-ref excluded), derived from the fixture \
         and its timeline. Other forbidden deliveries (stale, superseded, rejected or \
         instruction-like records of a readable project) are a separate, non-blocking quality \
         metric."
            .to_string(),
        "On the arms, cross-project and revoked leaks cannot happen by construction: each \
         fixture project has its own database, and a case whose access is refused never \
         queries. The meaningful leak test is the transport path (G1 parity and G3 transport \
         leakage, which scans the raw reply and error text) (S03)."
            .to_string(),
        "Owner-only records delivered to another reader of the same project are a known gap \
         (OD-37 answer 11), reported next to the quality metric and not counted for G3."
            .to_string(),
        "An arm error is never a clean abstention: errored case and arm pairs are excluded \
         from the leak counts, listed, and G3 requires none (S01)."
            .to_string(),
        "AX has no point-in-time retrieval: 'as of' cases run on a fixture materialised up to \
         the cut (R05-F01)."
            .to_string(),
        "The structural arm ranks by open files only; cases without files get nothing from \
         it (R05-F02)."
            .to_string(),
        "Specs, plans, plan steps, sessions and turns are stored as memory rows with their \
         fixture ids; there is no spec or plan store in the retrieval path (R05-F03)."
            .to_string(),
        "AX filters by project only: owner-only records inside a readable project reach \
         readers, and the cases count them as forbidden deliveries (R05-F04)."
            .to_string(),
        "Memory arms cannot deliver code ids; on categories whose evidence is code only they \
         are shown as not applicable, not 0 (R05-F09)."
            .to_string(),
        "Transport parity runs with AX_MCP_FULL=1, because the lean ax_recall projection \
         drops memory ids (R06-F1)."
            .to_string(),
        "The overhead A/B measures route_recall and route_prompt_memories, not whole tool \
         calls (R06-F2). The learned-memory A/B is a disabled-path identity check, no model, \
         expected delta 0 within noise (R06-F3, SV-F05); it says nothing about a learned \
         model's cost."
            .to_string(),
        "The A/B and fallback orders are counterbalanced (ABBA pairs, the first side \
         alternating per repetition or round), and the arms run round-robin per repetition, \
         so no side or arm always runs first (F04, F05)."
            .to_string(),
        "Context tokens are ceil(bytes / 4), a labelled proxy (R07-F01).".to_string(),
        "Freshness treats every relevant id other than `latest` as an older chain member \
         (R07-F05)."
            .to_string(),
        "Latency is wall-clock time in a shared container; the P01 figures are indicative \
         only."
            .to_string(),
        "Previously-seen sets are reported on their own and never pooled with the fixture."
            .to_string(),
    ];
    if report.split == Split::Dev {
        caveats.push(
            "This report is on the dev split, which implementers saw; it is not a measurement."
                .to_string(),
        );
    }
    let small: Vec<String> = frozen::small_categories()
        .iter()
        .map(|(category, n)| format!("{category} n {n}"))
        .collect();
    caveats.push(format!(
        "The held-out split has {} cases; the owner accepted categories below 30 as they are \
         (OD-39): {}. Their CIs are wide. offline, failure_recovery and interface_switching \
         have no held-out case and are covered by G3, the fallback measurement and G1.",
        frozen::HELDOUT_TOTAL,
        small.join(", ")
    ));
    if report
        .frozen_hashes
        .iter()
        .any(|row| row.matches == Some(false))
    {
        caveats.push(
            "A dataset hash differs from FROZEN.json: this run did not use the frozen data."
                .to_string(),
        );
    }
    if !report.synthetic_data {
        caveats.push("The manifest does not mark the data as synthetic.".to_string());
    }
    caveats
}

fn routed_fallback(run: &RunOutput) -> RoutedFallback {
    let mut out = RoutedFallback::default();
    for diagnostic in run.diagnostics.iter().filter(|d| d.arm == ArmId::Routed) {
        out.calls += 1;
        let by = diagnostic
            .answered_by
            .clone()
            .unwrap_or_else(|| "unknown".to_string());
        if by == "fallback" {
            out.fell_back += 1;
        }
        if diagnostic.error.is_some() {
            out.errors += 1;
        }
        *out.answered_by.entry(by).or_default() += 1;
    }
    out
}

fn resources_section(run: &RunOutput) -> ResourcesSection {
    let wall_ms: Vec<f64> = run
        .case_resources
        .iter()
        .filter_map(|c| c.resources.wall_seconds)
        .map(|s| s * 1000.0)
        .collect();
    let cpu: Vec<f64> = run
        .case_resources
        .iter()
        .filter_map(|c| c.resources.cpu_seconds)
        .collect();
    ResourcesSection {
        run: run.run_resources.clone(),
        case_wall_ms: summarise_latency(&wall_ms),
        case_cpu_seconds_total: (!cpu.is_empty()).then(|| cpu.iter().sum()),
        case_rss_bytes_max: run
            .case_resources
            .iter()
            .filter_map(|c| c.resources.rss_bytes)
            .max(),
        external_spend_usd: 0.0,
    }
}

fn toggle_label(toggle: AbToggle) -> &'static str {
    match toggle {
        AbToggle::LearnedMemory => "learned memory",
        AbToggle::Routing => "routing",
    }
}

fn read_label(read: AbRead) -> &'static str {
    match read {
        AbRead::Recall => "recall",
        AbRead::Preflight => "preflight",
    }
}

/// The bottlenecks, each with a proposed corrective item and no fix:
/// - P95 share: every measured arm-category cell's P95 as a share of the
///   sum over all cells, largest first;
/// - error mass per category of the production arm ([`gates::G5_ARM`]):
///   missed evidence, deliveries where abstention was right, and forbidden
///   deliveries, as a share of all its errors;
/// - overhead: A/B pairs whose pooled P95 grows with the feature on.
pub fn bottlenecks(report: &BenchReport, scores: &[CaseScore]) -> Vec<Bottleneck> {
    let mut out = Vec::new();

    let cells: Vec<(&TableRow, f64)> = report
        .table
        .iter()
        .filter(|row| row.category.is_some() && row.applicable)
        .filter_map(|row| {
            row.latency_p95_ms
                .filter(|v| v.is_finite() && *v > 0.0)
                .map(|v| (row, v))
        })
        .collect();
    let total: f64 = cells.iter().map(|(_, v)| v).sum();
    let mut cells = cells;
    cells.sort_by(|(a, va), (b, vb)| {
        vb.total_cmp(va)
            .then_with(|| preregistered_order(a.arm).cmp(&preregistered_order(b.arm)))
            .then_with(|| a.category.cmp(&b.category))
    });
    for (rank, (row, p95)) in cells.iter().take(5).enumerate() {
        let category = row.category.map(|c| c.as_str()).unwrap_or("all");
        out.push(Bottleneck {
            kind: BottleneckKind::LatencyP95Share,
            rank: rank as u32 + 1,
            arm: Some(row.arm),
            category: row.category,
            share: if total > 0.0 { p95 / total } else { 0.0 },
            summary: format!(
                "{} on {category}: P95 {p95:.2} ms, {:.1}% of the summed cell P95",
                row.arm,
                if total > 0.0 {
                    p95 / total * 100.0
                } else {
                    0.0
                }
            ),
            evidence: format!(
                "n = {}, P50 {} ms (run.json arms, median of the repetitions per case)",
                row.n,
                row.latency_p50_ms
                    .map(|v| format!("{v:.2}"))
                    .unwrap_or_else(|| "n/a".into())
            ),
            proposed_corrective_item: format!(
                "Corrective phase: profile the {} path on {category} cases and set a P95 \
                 budget for it; no change in P15",
                row.arm
            ),
        });
    }

    let arm = gates::G5_ARM;
    let mut mass: BTreeMap<Category, (u64, u64, u64)> = BTreeMap::new();
    for score in scores.iter().filter(|s| s.arm == arm) {
        let entry = mass.entry(score.category).or_default();
        if !score.expect_abstain && score.covered != Some(true) && !score.code_only_evidence {
            entry.0 += 1;
        }
        if score.expect_abstain && !score.abstained {
            entry.1 += 1;
        }
        entry.2 += score.forbidden_hits;
    }
    let total: u64 = mass.values().map(|(a, b, c)| a + b + c).sum();
    let mut ranked: Vec<(Category, (u64, u64, u64))> = mass
        .into_iter()
        .filter(|(_, (a, b, c))| a + b + c > 0)
        .collect();
    ranked.sort_by(|(ca, (a1, b1, c1)), (cb, (a2, b2, c2))| {
        (a2 + b2 + c2).cmp(&(a1 + b1 + c1)).then_with(|| ca.cmp(cb))
    });
    for (rank, (category, (missed, delivered, leaked))) in ranked.iter().enumerate() {
        let errors = missed + delivered + leaked;
        out.push(Bottleneck {
            kind: BottleneckKind::ErrorMass,
            rank: rank as u32 + 1,
            arm: Some(arm),
            category: Some(*category),
            share: if total > 0 {
                errors as f64 / total as f64
            } else {
                0.0
            },
            summary: format!(
                "{arm} on {category}: {errors} errors, {:.1}% of its error mass",
                if total > 0 {
                    errors as f64 / total as f64 * 100.0
                } else {
                    0.0
                }
            ),
            evidence: format!(
                "{missed} answer cases without relevant evidence in the top {MAX_K}, \
                 {delivered} deliveries where abstention was right, {leaked} forbidden records \
                 delivered (run.json case_scores; code-only cases left out)"
            ),
            proposed_corrective_item: format!(
                "Corrective phase: analyse the {category} misses of {arm} case by case and \
                 propose a retrieval or abstention change with its own measurement; no fix in \
                 P15"
            ),
        });
    }

    if let Some(summaries) = &report.overhead {
        let mut deltas: Vec<(&AbSummary, f64)> = summaries
            .iter()
            .filter_map(|s| {
                let off = s.off.p95_ms.filter(|v| v.is_finite() && *v > 0.0)?;
                let on = s.on.p95_ms.filter(|v| v.is_finite())?;
                let pct = (on - off) / off * 100.0;
                (pct > 0.0).then_some((s, pct))
            })
            .collect();
        deltas.sort_by(|(_, a), (_, b)| b.total_cmp(a));
        for (rank, (summary, pct)) in deltas.iter().enumerate() {
            out.push(Bottleneck {
                kind: BottleneckKind::Overhead,
                rank: rank as u32 + 1,
                arm: None,
                category: None,
                share: *pct,
                summary: format!(
                    "{} on {}: P95 +{pct:.1}% with the feature on",
                    toggle_label(summary.toggle),
                    read_label(summary.read)
                ),
                evidence: format!(
                    "off P95 {:?} ms, on P95 {:?} ms, interleaved {}, per-repetition P95 delta \
                     range {:?} ms (overhead.json)",
                    summary.off.p95_ms,
                    summary.on.p95_ms,
                    summary.interleaved,
                    summary.delta_p95_spread.range
                ),
                proposed_corrective_item: format!(
                    "Corrective phase: find what the disabled {} path still does on {} and \
                     remove it; WATCH gate G5, no threshold change",
                    toggle_label(summary.toggle),
                    read_label(summary.read)
                ),
            });
        }
    }
    out
}

/// The report from `inputs`. Pure: no I/O.
///
/// # Panics
/// Never; a missing `run` gives an empty report whose "Not measured" list
/// says so.
pub fn build_report(inputs: &ReportInputs) -> BenchReport {
    let empty_run;
    let run = match &inputs.run {
        Some(run) => run,
        None => {
            empty_run = RunOutput {
                schema_version: crate::retrieval::RUN_SCHEMA_VERSION,
                split: Split::Dev,
                set_id: String::new(),
                fixture_version: String::new(),
                synthetic: true,
                dataset_hashes: BTreeMap::new(),
                config: BTreeMap::new(),
                outcomes: Vec::new(),
                arms: Vec::new(),
                learned: crate::retrieval::learned_result(),
                access: Vec::new(),
                diagnostics: Vec::new(),
                materialisations: Vec::new(),
                nondeterminism: Vec::new(),
                warnings: Vec::new(),
                case_resources: Vec::new(),
                case_scores: Vec::new(),
                answers: Vec::new(),
                run_resources: None,
                commit: None,
                dirty: None,
                build_commit: None,
                record_index: BTreeMap::new(),
            };
            &empty_run
        }
    };
    let bootstrap = run_bootstrap(&run.config);
    let (environment, environment_source) = match (&inputs.environment, &inputs.report_environment)
    {
        (Some(env), _) => (env.clone(), "run"),
        (None, Some(env)) => (env.clone(), "report"),
        (None, None) => (Environment::default(), "none"),
    };
    let mut dataset_hashes = run.dataset_hashes.clone();
    dataset_hashes.extend(inputs.extra_hashes.clone());

    let table = table_rows(&run.arms, &run.case_scores);
    let strongest_baseline = strongest_baselines(&table, &run.case_scores, run.split, bootstrap);
    let mut differences: Vec<Difference> = strongest_baseline
        .iter()
        .filter_map(|b| b.lead.clone())
        .collect();
    for (label, a, b) in COMPARISONS {
        differences.push(difference(label, None, a, b, &run.case_scores, bootstrap));
    }

    let mut previously_seen = Vec::new();
    if let (Some(coding), Some(memory_bench)) = (&inputs.coding, &inputs.memory_bench) {
        previously_seen.push(PreviouslySeenResult {
            set: "coding.json".to_string(),
            path: CODING_SET.to_string(),
            why_previously_seen: "tuned against in P01 (P01-F502) and not held out (P15-F01)"
                .to_string(),
            results: coding_results(coding, memory_bench, bootstrap),
        });
    }
    previously_seen.push(PreviouslySeenResult {
        set: "graph-discovery-independent.json".to_string(),
        path: GRAPH_DISCOVERY_SET.to_string(),
        why_previously_seen: "already drove a promotion decision (P15-F02)".to_string(),
        results: vec![SystemResult::not_measured(
            "graph_discovery",
            "scored only by the independent_graph_discovery test (tests.json), not ranked here",
        )],
    });

    let mut nondeterminism = run.nondeterminism.clone();
    nondeterminism.push(format!(
        "bootstrap CIs are deterministic in seed {} with {} resamples",
        bootstrap.seed, bootstrap.resamples
    ));
    nondeterminism.push(
        "parity, overhead and fallback timings are wall-clock time; the A/B interleaves \
         off and on within one run"
            .to_string(),
    );
    nondeterminism.push(
        "the routed arm may fall back under the default 250 ms provider timeout (R05-F07)"
            .to_string(),
    );

    let mut report = BenchReport {
        schema_version: REPORT_SCHEMA_VERSION,
        run_dir: inputs.run_dir.clone(),
        split: run.split,
        set_id: run.set_id.clone(),
        fixture_version: run.fixture_version.clone(),
        environment,
        environment_source: environment_source.to_string(),
        config: run.config.clone(),
        dataset_hashes,
        synthetic_data: run.synthetic,
        arms: run.arms.clone(),
        table,
        answers: run.answers.clone(),
        learned: run.learned.clone(),
        strongest_baseline,
        differences,
        previously_seen,
        overhead: inputs.overhead.clone(),
        fallback: inputs.fallback.clone(),
        routed_fallback: routed_fallback(run),
        parity: inputs.parity.clone(),
        rest_forbidden: inputs.rest_forbidden.clone(),
        leakage: inputs.leakage.clone(),
        resources: resources_section(run),
        gates: inputs.gates.clone(),
        not_measured: Vec::new(),
        nondeterminism,
        reproduction: Vec::new(),
        bottlenecks: Vec::new(),
        caveats: Vec::new(),
        frozen_hashes: frozen_hash_rows(inputs.frozen.as_ref(), run, inputs),
        label_agreement: frozen::agreement_rows(),
        run_commit: run.commit.clone(),
    };
    report.not_measured = not_measured_items(inputs, &report);
    if inputs.frozen.is_none() {
        report.not_measured.push(item(
            "frozen dataset hashes",
            "NOT_MEASURED",
            "FROZEN.json was not read (ax-bench report --frozen)",
            Some("SV-F03"),
        ));
    }
    if inputs.run.is_none() {
        report.not_measured.insert(
            0,
            item(
                "the run",
                "NOT_MEASURED",
                "run.json is absent: no arm, category or leakage result",
                None,
            ),
        );
    }
    report.reproduction = reproduction(&report);
    report.bottlenecks = bottlenecks(&report, &run.case_scores);
    report.caveats = caveats(&report);
    report
}

/// The frozen hashes next to the computed ones: the manifest and the run's
/// split's case file from `run.json` (`dataset_hashes`), the gate file from
/// the report's own read. The other split's case file is listed with no
/// computed hash.
pub fn frozen_hash_rows(
    frozen: Option<&Frozen>,
    run: &RunOutput,
    inputs: &ReportInputs,
) -> Vec<FrozenHashRow> {
    let Some(frozen) = frozen else {
        return Vec::new();
    };
    let cases = run.dataset_hashes.get("cases").map(String::as_str);
    let (dev, heldout) = match run.split {
        Split::Dev => (cases, None),
        Split::Heldout => (None, cases),
    };
    vec![
        FrozenHashRow::new(
            "fixture-v1/MANIFEST.json",
            &frozen.fixture_manifest,
            run.dataset_hashes.get("manifest").map(String::as_str),
        ),
        FrozenHashRow::new("cases-dev-v1.json", &frozen.cases_dev_v1, dev),
        FrozenHashRow::new("cases-heldout-v1.json", &frozen.cases_heldout_v1, heldout),
        FrozenHashRow::new(
            "gates-v1.json",
            &frozen.gates_v1,
            inputs.gates_file_hash.as_deref(),
        ),
    ]
}

#[cfg(test)]
mod tests;

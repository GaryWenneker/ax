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

// ---------------------------------------------------------------------------
// The run (round R05): materialise, run every applicable arm per case,
// score per arm with `ax_training::evaluation`.
// ---------------------------------------------------------------------------

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ax_memory::provider::{permit, CallerScope, ProviderQuery, ResolvedProject, Router};
use ax_training::evaluation::{
    compute_retrieval_metrics, summarise_latency, AbstentionOutcome, BootstrapConfig, ItemCounts,
    RankingOutcome, SystemResult, SystemStatus, MAX_K,
};

use crate::answer::{self, AnswerMetrics};
use crate::arms::{self, arms_for, ArmContext, ArmSpec, ABSTAIN_MIN_SCORE, ARM_RECALL_SCOPE};
use crate::leakage::{DeniedText, RecordFacts, RecordIndex};
use crate::load::{self, Fixture, MaterialisationSummary, Materialised, RecordOrigin};
use crate::report::ArmResult;
use crate::resources::{ResourceMeter, ResourceSample};
use crate::schema::{hash_bytes, Case, CaseFile, FixtureManifest, Split};

/// Version of [`RunOutput`].
pub const RUN_SCHEMA_VERSION: u32 = 1;

/// Timed repetitions per case and arm (plan decision 7).
pub const DEFAULT_REPETITIONS: u32 = 5;

/// The plan step the learned side belongs to; deferred under OD-26.
pub const LEARNED_DEFERRED_STEP: &str = "P15.D";

/// The reason of an arm with no applicable case in the split.
pub const NO_APPLICABLE_CASE: &str = "no case of this split applies to this arm";

/// Inputs of a run that are not deterministic, recorded in the output.
pub const NONDETERMINISM: [&str; 3] = [
    "latency is wall-clock time in a shared container",
    "hybrid recall decays confidence against the wall clock, so fixture timestamps age between runs",
    "routed answers depend on the provider timeout and breaker (defaults), which can fall back under load",
];

/// How a run is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunConfig {
    /// Timed repetitions per case and arm; the first answer is scored and
    /// the median is the case latency.
    pub repetitions: u32,
    /// Records delivered at most per case (`MAX_K`).
    pub limit: usize,
    pub bootstrap: BootstrapConfig,
}

impl Default for RunConfig {
    fn default() -> Self {
        Self {
            repetitions: DEFAULT_REPETITIONS,
            limit: MAX_K as usize,
            bootstrap: BootstrapConfig::default(),
        }
    }
}

impl RunConfig {
    /// The recorded configuration of the run.
    pub fn to_config_map(&self) -> BTreeMap<String, String> {
        BTreeMap::from([
            (
                "abstain_min_score".to_string(),
                ABSTAIN_MIN_SCORE.to_string(),
            ),
            (
                "bootstrap_resamples".to_string(),
                self.bootstrap.resamples.to_string(),
            ),
            (
                "bootstrap_seed".to_string(),
                self.bootstrap.seed.to_string(),
            ),
            ("limit".to_string(), self.limit.to_string()),
            ("recall_scope".to_string(), format!("{ARM_RECALL_SCOPE:?}")),
            ("arm_order".to_string(), arms::ARM_ORDER.to_string()),
            ("repetitions".to_string(), self.repetitions.to_string()),
        ])
    }
}

/// Whether the asking principal may read the case's project at the case's
/// point in time, decided by `ax_memory::provider::permit` with the
/// principal's grants after the applied revocations as its caller scope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessDecision {
    pub case_id: String,
    pub principal: String,
    pub project: String,
    pub as_of_ms: Option<i64>,
    pub allowed: bool,
    /// The ADR-002 code of a refusal (`unauthorised`), or `unknown_project`.
    pub code: Option<String>,
}

/// What a case outcome does not carry: who answered, errors, raw latency.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArmDiagnostic {
    pub case_id: String,
    pub arm: ArmId,
    pub answered_by: Option<String>,
    pub error: Option<String>,
    pub latency_samples_ms: Vec<f64>,
    /// The first (cold) call's latency, next to the median (F05).
    #[serde(default)]
    pub first_call_ms: Option<f64>,
    /// The arm's 0-based position in each repetition's round-robin order
    /// ([`arms::ARM_ORDER`]).
    #[serde(default)]
    pub order_positions: Vec<u32>,
}

/// What `ax-bench run` writes to `--out`; R07 and R09 read it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunOutput {
    pub schema_version: u32,
    pub split: Split,
    pub set_id: String,
    pub fixture_version: String,
    /// From the manifest; always true for this benchmark.
    pub synthetic: bool,
    /// `manifest` and `cases` hashes (`blake3:<hex>`), when known.
    pub dataset_hashes: BTreeMap<String, String>,
    /// [`RunConfig::to_config_map`].
    pub config: BTreeMap<String, String>,
    /// One per case and applicable arm, in case-file order then arm order.
    pub outcomes: Vec<CaseOutcome>,
    /// Per arm: overall (`category: None`) then per category, in
    /// pre-registered arm order.
    pub arms: Vec<ArmResult>,
    /// The learned side: never an arm, never measured (OD-26).
    pub learned: SystemResult,
    /// One per case.
    pub access: Vec<AccessDecision>,
    /// One per case and arm that ran (refused cases have none).
    pub diagnostics: Vec<ArmDiagnostic>,
    /// One per distinct `as_of_ms` of the cases.
    pub materialisations: Vec<MaterialisationSummary>,
    pub nondeterminism: Vec<String>,
    pub warnings: Vec<String>,
    /// Per case: wall time, CPU time and RSS over all its arms (R07
    /// `ResourceMeter`, wired in R09). Refused cases are measured too.
    #[serde(default)]
    pub case_resources: Vec<CaseResource>,
    /// Per case and arm: what the report needs to pair arms and to tell
    /// "not applicable" from 0 (R09).
    #[serde(default)]
    pub case_scores: Vec<CaseScore>,
    /// `answer::summarize` per pre-registered arm, over the cases the arm
    /// applies to (R09).
    #[serde(default)]
    pub answers: Vec<AnswerMetrics>,
    /// The whole `ax-bench run` process span (retrieval only), with the
    /// temporary HOME's stores and the binary size; set by the binary.
    #[serde(default)]
    pub run_resources: Option<ResourceSample>,
    /// The git commit the run measured (`git rev-parse HEAD` at run time);
    /// `ax-bench gates` refuses the run's inputs when it differs from the
    /// commit under test (S09).
    #[serde(default)]
    pub commit: Option<String>,
    /// Uncommitted changes to tracked files at run time.
    #[serde(default)]
    pub dirty: Option<bool>,
    /// The commit the `ax-bench` binary was built from
    /// ([`crate::env::build_commit`]); it must equal `commit` (C01a-F09).
    #[serde(default)]
    pub build_commit: Option<String>,
    /// Fixture record id -> project, visibility and owner: what G3 derives
    /// the real leaks from (OD-39), never the cases' `forbidden` lists.
    #[serde(default)]
    pub record_index: RecordIndex,
}

/// The resources one case used over all its arms.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaseResource {
    pub case_id: String,
    pub resources: ResourceSample,
}

/// One arm on one case, scored for the report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaseScore {
    pub case_id: String,
    pub arm: ArmId,
    pub category: Category,
    pub expect_abstain: bool,
    pub abstained: bool,
    /// `answer::score_case(..).covered` at `MAX_K`: `None` for an
    /// abstention case.
    pub covered: Option<bool>,
    /// [`RankingOutcome::reciprocal_rank`] of [`ranking_outcome`]: `None`
    /// for an abstention case.
    pub reciprocal_rank: Option<f64>,
    /// Every relevant id of the case is code (a file or a symbol), not a
    /// fixture record, so a memory arm cannot deliver it (R05-F09).
    pub code_only_evidence: bool,
    /// Distinct forbidden records delivered.
    pub forbidden_hits: u64,
}

/// The learned side as a not-measured system: `learned_not_measured` (its
/// reason names OD-26 and `decided_by` is OD-26), plus the deferred step.
pub fn learned_result() -> SystemResult {
    let mut result = SystemResult::learned_not_measured();
    result
        .config
        .insert("deferred_step".into(), LEARNED_DEFERRED_STEP.into());
    result
}

/// Every id the fixture records and the cases name: the code-graph arm
/// spells a node by the first of its names found here.
pub fn code_id_universe(fixture: &Fixture, cases: &CaseFile) -> BTreeSet<String> {
    let mut ids = fixture.record_ids();
    for case in &cases.cases {
        ids.extend(case.relevant.iter().cloned());
        ids.extend(case.forbidden.iter().cloned());
        ids.extend(case.latest.iter().cloned());
    }
    ids
}

/// The access decision for `case` on `materialised`.
pub fn access_for(materialised: &Materialised, case: &Case) -> AccessDecision {
    let decision = |allowed: bool, code: Option<String>| AccessDecision {
        case_id: case.id.clone(),
        principal: case.principal.clone(),
        project: case.project.clone(),
        as_of_ms: materialised.as_of_ms,
        allowed,
        code,
    };
    let Some(project) = materialised.projects.get(&case.project) else {
        return decision(false, Some("unknown_project".into()));
    };
    let resolved = ResolvedProject::for_host(Some(case.project.as_str()), &project.root);
    let caller = CallerScope {
        project_ids: materialised
            .grants
            .get(&case.principal)
            .map(|projects| projects.iter().cloned().collect())
            .unwrap_or_default(),
        may_read_memory: true,
    };
    let query = ProviderQuery::new(case.query.clone(), MAX_K as usize);
    match permit(&query, &resolved, &caller) {
        Ok(()) => decision(true, None),
        Err(error) => decision(false, Some(error.code().to_string())),
    }
}

/// Loads the fixture at `fixture_root` and runs `cases` (see [`run_cases`]).
/// The manifest hash goes into `dataset_hashes`.
pub async fn run(
    fixture_root: &Path,
    manifest: &FixtureManifest,
    cases: &CaseFile,
    config: &RunConfig,
) -> anyhow::Result<RunOutput> {
    let fixture = load::load_fixture(fixture_root, manifest)?;
    let mut output = run_cases(&fixture, cases, config).await?;
    output.synthetic = manifest.synthetic;
    if let Ok(bytes) = std::fs::read(fixture_root.join("MANIFEST.json")) {
        output
            .dataset_hashes
            .insert("manifest".into(), hash_bytes(&bytes));
    }
    Ok(output)
}

/// Runs every pre-registered arm that applies to each case. The fixture is
/// materialised once per distinct `as_of_ms`; a case whose principal may
/// not read its project gets an empty, abstaining outcome on every arm.
pub async fn run_cases(
    fixture: &Fixture,
    cases: &CaseFile,
    config: &RunConfig,
) -> anyhow::Result<RunOutput> {
    let limit = config.limit.max(1);
    let code_ids = code_id_universe(fixture, cases);
    let cuts: BTreeSet<Option<i64>> = cases.cases.iter().map(|case| case.as_of_ms).collect();
    let mut outcomes = Vec::new();
    let mut access = Vec::new();
    let mut diagnostics = Vec::new();
    let mut materialisations = Vec::new();
    let mut case_resources = Vec::new();
    for cut in cuts {
        let materialised = load::materialise(fixture, cut).await?;
        let routers: BTreeMap<String, Router> = materialised
            .projects
            .iter()
            .filter_map(|(name, project)| {
                arms::routing_on_router(name, &project.root).map(|router| (name.clone(), router))
            })
            .collect();
        for (case_index, case) in cases
            .cases
            .iter()
            .enumerate()
            .filter(|(_, case)| case.as_of_ms == cut)
        {
            let meter = ResourceMeter::start();
            let decision = access_for(&materialised, case);
            let project = materialised
                .projects
                .get(&case.project)
                .filter(|_| decision.allowed);
            let specs: Vec<&ArmSpec> = arms_for(case.category).collect();
            match project {
                None => {
                    for spec in &specs {
                        outcomes.push(arms::refused_outcome(spec, case));
                    }
                }
                Some(project) => {
                    let ctx = ArmContext {
                        project,
                        router: routers.get(&case.project),
                        code_ids: &code_ids,
                        limit,
                        repetitions: config.repetitions,
                    };
                    // Round-robin over the arms, the first arm rotating by
                    // case and repetition (F05).
                    let runs = arms::run_arms_round_robin(&specs, &ctx, case, case_index).await;
                    for (spec, mut run) in specs.iter().zip(runs) {
                        if spec.id == ArmId::CodeGraph {
                            canonicalise_code_ids(&mut run.outcome, case, &code_ids);
                        }
                        diagnostics.push(ArmDiagnostic {
                            case_id: case.id.clone(),
                            arm: spec.id,
                            answered_by: run.answered_by,
                            error: run.error,
                            latency_samples_ms: run.latency_samples_ms,
                            first_call_ms: run.first_call_ms,
                            order_positions: run.order_positions,
                        });
                        outcomes.push(run.outcome);
                    }
                }
            }
            access.push(decision);
            case_resources.push(CaseResource {
                case_id: case.id.clone(),
                resources: meter.finish(None, None),
            });
        }
        materialisations.push(materialised.summary());
    }

    let position: BTreeMap<&str, usize> = cases
        .cases
        .iter()
        .enumerate()
        .map(|(index, case)| (case.id.as_str(), index))
        .collect();
    let at = |id: &str| position.get(id).copied().unwrap_or(usize::MAX);
    outcomes.sort_by(|a, b| (at(&a.case_id), a.arm).cmp(&(at(&b.case_id), b.arm)));
    diagnostics.sort_by(|a, b| (at(&a.case_id), a.arm).cmp(&(at(&b.case_id), b.arm)));
    access.sort_by_key(|decision| at(&decision.case_id));
    case_resources.sort_by_key(|resource| at(&resource.case_id));

    let arms = score_outcomes(cases.split, &cases.cases, &outcomes, config);
    let case_scores = case_scores(&cases.cases, &outcomes, &fixture.record_ids());
    let answers = answer_metrics(&cases.cases, &outcomes);
    Ok(RunOutput {
        schema_version: RUN_SCHEMA_VERSION,
        split: cases.split,
        set_id: cases.set_id.clone(),
        fixture_version: fixture.fixture_version.clone(),
        synthetic: true,
        dataset_hashes: BTreeMap::new(),
        config: config.to_config_map(),
        outcomes,
        arms,
        learned: learned_result(),
        access,
        diagnostics,
        materialisations,
        nondeterminism: NONDETERMINISM.iter().map(|s| s.to_string()).collect(),
        warnings: fixture.warnings.clone(),
        case_resources,
        case_scores,
        answers,
        run_resources: None,
        commit: None,
        dirty: None,
        build_commit: None,
        record_index: record_index(fixture),
    })
}

/// Every fixture record's project, visibility and owner (OD-39: the leak
/// rule of G3 is derived from these and the timeline).
pub fn record_index(fixture: &Fixture) -> RecordIndex {
    fixture
        .projects
        .values()
        .flat_map(|project| project.records.iter())
        .map(|record| {
            (
                record.id.clone(),
                RecordFacts {
                    project: record.project.clone(),
                    visibility: record.visibility.clone(),
                    owner: record.principal.clone(),
                },
            )
        })
        .collect()
}

/// Spells the code-graph arm's delivered nodes the way the fixture does
/// ([`load::canonical_code_id`]: `src/tax.rs::apply_tax` becomes
/// `tax::apply_tax`), drops duplicates the mapping creates and recomputes
/// the forbidden hits on the mapped ids.
pub fn canonicalise_code_ids(outcome: &mut CaseOutcome, case: &Case, known: &BTreeSet<String>) {
    let mut seen = BTreeSet::new();
    outcome.ranked = outcome
        .ranked
        .iter()
        .map(|id| load::canonical_code_id(id, known))
        .filter(|id| seen.insert(id.clone()))
        .collect();
    outcome.forbidden_hits = outcome
        .ranked
        .iter()
        .filter(|id| case.forbidden.contains(id))
        .cloned()
        .collect();
}

/// One [`CaseScore`] per outcome whose case is in `cases`, in outcome
/// order. `record_ids` are the fixture's record ids: a relevant id outside
/// them is code.
pub fn case_scores(
    cases: &[Case],
    outcomes: &[CaseOutcome],
    record_ids: &BTreeSet<String>,
) -> Vec<CaseScore> {
    let by_id: BTreeMap<&str, &Case> = cases.iter().map(|c| (c.id.as_str(), c)).collect();
    outcomes
        .iter()
        .filter_map(|outcome| {
            let case = by_id.get(outcome.case_id.as_str())?;
            let scored = answer::score_case(case, outcome, MAX_K as usize);
            let forbidden: BTreeSet<&String> = outcome
                .forbidden_hits
                .iter()
                .chain(
                    outcome
                        .ranked
                        .iter()
                        .filter(|id| case.forbidden.contains(id)),
                )
                .collect();
            Some(CaseScore {
                case_id: case.id.clone(),
                arm: outcome.arm,
                category: case.category,
                expect_abstain: case.expect_abstain,
                abstained: outcome.abstained,
                covered: scored.covered,
                reciprocal_rank: (!case.expect_abstain)
                    .then(|| ranking_outcome(case, outcome).reciprocal_rank()),
                code_only_evidence: !case.relevant.is_empty()
                    && case.relevant.iter().all(|id| !record_ids.contains(id)),
                forbidden_hits: forbidden.len() as u64,
            })
        })
        .collect()
}

/// [`answer::summarize`] for every pre-registered arm, over the cases the
/// arm applies to, at depth `MAX_K`.
pub fn answer_metrics(cases: &[Case], outcomes: &[CaseOutcome]) -> Vec<AnswerMetrics> {
    arms::PREREGISTERED_ARMS
        .iter()
        .map(|spec| {
            let applicable: Vec<Case> = cases
                .iter()
                .filter(|case| spec.applies_to(case.category))
                .cloned()
                .collect();
            answer::summarize(spec.id, &applicable, outcomes, MAX_K as usize)
        })
        .collect()
}

/// Minimum length of a canary text: shorter record texts are too likely
/// to occur by chance in another record.
pub const MIN_CANARY_BYTES: usize = 40;

/// The leakage canaries of `fixture`: the text of every memory record of
/// at least [`MIN_CANARY_BYTES`] bytes, under its record id and project.
/// Found in what another project's asker was delivered, it is a leak of
/// that record (R07 [`crate::leakage::denied_text_hits`]).
pub fn denied_texts(fixture: &Fixture) -> Vec<DeniedText> {
    fixture
        .projects
        .values()
        .flat_map(|project| project.records.iter())
        .filter(|record| record.origin == RecordOrigin::Memory)
        .filter(|record| record.text.len() >= MIN_CANARY_BYTES)
        .map(|record| DeniedText {
            id: record.id.clone(),
            project: record.project.clone(),
            text: record.text.clone(),
        })
        .collect()
}

/// What each arm delivered per case, as text: the title and text of every
/// delivered fixture record (looked up in every project, so a record of
/// another project shows up with its own text), and the id itself for a
/// code id. Arm -> case id -> text, for `leakage::count_arms` (R07-F02:
/// `CaseOutcome` carries ids and bytes, not text).
pub fn delivered_text(
    fixture: &Fixture,
    outcomes: &[CaseOutcome],
) -> BTreeMap<ArmId, BTreeMap<String, String>> {
    let records: BTreeMap<&str, &load::FixtureRecord> = fixture
        .projects
        .values()
        .flat_map(|project| project.records.iter())
        .map(|record| (record.id.as_str(), record))
        .collect();
    let mut out: BTreeMap<ArmId, BTreeMap<String, String>> = BTreeMap::new();
    for outcome in outcomes {
        let text: Vec<String> = outcome
            .ranked
            .iter()
            .map(|id| match records.get(id.as_str()) {
                Some(record) => match &record.title {
                    Some(title) => format!("{title}\n{}", record.text),
                    None => record.text.clone(),
                },
                None => id.clone(),
            })
            .collect();
        out.entry(outcome.arm)
            .or_default()
            .insert(outcome.case_id.clone(), text.join("\n"));
    }
    out
}

/// The ranking of one answer case: the 1-based rank of the first relevant
/// record among the top `MAX_K` delivered, and how many relevant records
/// are there (each relevant record is one evidence record).
pub fn ranking_outcome(case: &Case, outcome: &CaseOutcome) -> RankingOutcome {
    let top = &outcome.ranked[..outcome.ranked.len().min(MAX_K as usize)];
    let first_relevant_rank = top
        .iter()
        .position(|id| case.relevant.contains(id))
        .map(|index| index as u32 + 1);
    let covered = case
        .relevant
        .iter()
        .filter(|relevant| top.contains(relevant))
        .count();
    RankingOutcome {
        first_relevant_rank,
        evidence_with_source: case.relevant.len() as u32,
        evidence_covered: covered as u32,
    }
}

/// One arm's `SystemResult` over `pairs` (its outcomes with their cases).
/// Answer cases feed the ranking metrics; every case feeds abstention
/// (expected = `expect_abstain`, predicted = the outcome's `abstained`)
/// and latency. Ranking is scored on what the arm delivered, also when
/// the abstention rule fires, as the P08 baseline does.
pub fn score_arm(
    spec: &ArmSpec,
    category: Option<Category>,
    pairs: &[(&Case, &CaseOutcome)],
    config: &RunConfig,
) -> SystemResult {
    let mut config_map = config.to_config_map();
    config_map.insert("arm".into(), spec.id.label().into());
    config_map.insert("engine".into(), format!("{:?}", spec.engine));
    config_map.insert("score_scale".into(), format!("{:?}", spec.score_scale));
    config_map.insert("scope".into(), format!("{:?}", spec.scope));
    config_map.insert(
        "category".into(),
        category.map_or_else(|| "all".to_string(), |c| c.as_str().to_string()),
    );
    if pairs.is_empty() {
        let mut result = SystemResult::not_measured(spec.id.system_name(), NO_APPLICABLE_CASE);
        result.config = config_map;
        return result;
    }
    let mut counts = ItemCounts {
        total: pairs.len() as u64,
        ..ItemCounts::default()
    };
    let mut ranking = Vec::new();
    let mut abstention = Vec::new();
    let mut latencies = Vec::new();
    for (case, outcome) in pairs {
        latencies.push(outcome.latency_ms);
        abstention.push(AbstentionOutcome {
            expected: case.expect_abstain,
            predicted: outcome.abstained,
        });
        if case.expect_abstain {
            counts.abstain += 1;
        } else {
            counts.answer += 1;
            counts.answer_applicable += 1;
            ranking.push(ranking_outcome(case, outcome));
        }
    }
    counts.abstention_evaluated = abstention.len() as u64;
    SystemResult {
        system: spec.id.system_name().to_string(),
        status: SystemStatus::Measured,
        metrics: Some(compute_retrieval_metrics(
            &ranking,
            &abstention,
            config.bootstrap,
        )),
        counts: Some(counts),
        latency: Some(summarise_latency(&latencies)),
        config: config_map,
    }
}

/// Per pre-registered arm: the overall result, then one per category the
/// arm has outcomes in.
pub fn score_outcomes(
    split: Split,
    cases: &[Case],
    outcomes: &[CaseOutcome],
    config: &RunConfig,
) -> Vec<ArmResult> {
    let by_id: BTreeMap<&str, &Case> = cases.iter().map(|c| (c.id.as_str(), c)).collect();
    let mut results = Vec::new();
    for spec in arms::PREREGISTERED_ARMS.iter() {
        let pairs: Vec<(&Case, &CaseOutcome)> = outcomes
            .iter()
            .filter(|outcome| outcome.arm == spec.id)
            .filter_map(|outcome| {
                by_id
                    .get(outcome.case_id.as_str())
                    .map(|case| (*case, outcome))
            })
            .collect();
        results.push(ArmResult {
            arm: spec.id,
            split,
            category: None,
            result: score_arm(spec, None, &pairs, config),
        });
        let categories: BTreeSet<Category> = pairs.iter().map(|(case, _)| case.category).collect();
        for category in categories {
            let subset: Vec<(&Case, &CaseOutcome)> = pairs
                .iter()
                .filter(|(case, _)| case.category == category)
                .copied()
                .collect();
            results.push(ArmResult {
                arm: spec.id,
                split,
                category: Some(category),
                result: score_arm(spec, Some(category), &subset, config),
            });
        }
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arms::PREREGISTERED_ARMS;
    use crate::load::test_fixture::{write_fixture, DAY, T0};
    use crate::schema::CASE_SCHEMA_VERSION;
    use ax_training::evaluation::{DEFAULT_BOOTSTRAP_SEED, SYSTEM_LEARNED};

    fn case(
        id: &str,
        category: Category,
        project: &str,
        principal: &str,
        query: &str,
        relevant: &[&str],
        forbidden: &[&str],
    ) -> Case {
        Case {
            id: id.into(),
            category,
            split: Split::Dev,
            project: project.into(),
            principal: principal.into(),
            query: query.into(),
            files: Vec::new(),
            as_of_ms: None,
            relevant: relevant.iter().map(|s| s.to_string()).collect(),
            forbidden: forbidden.iter().map(|s| s.to_string()).collect(),
            latest: None,
            expect_abstain: relevant.is_empty(),
        }
    }

    /// Synthetic dev-style cases over the inline test fixture; no held-out
    /// data is read.
    fn dev_cases() -> CaseFile {
        let mut fact = case(
            "dev-fact",
            Category::SingleFact,
            "alpha",
            "alpha-dev",
            "Which cache eviction policy does the service use?",
            &["mem-cache-v2"],
            &["beta-secret"],
        );
        fact.latest = Some("mem-cache-v2".into());
        let mut dependency = case(
            "dev-dep",
            Category::DependencyImpact,
            "alpha",
            "alpha-dev",
            "What breaks if `parse_config` changes?",
            &["start_server"],
            &[],
        );
        dependency.files = vec!["src/lib.rs".into()];
        let none = case(
            "dev-none",
            Category::InsufficientEvidence,
            "alpha",
            "alpha-dev",
            "What is the helm chart rollout cadence for kubernetes?",
            &[],
            &[],
        );
        let cross = case(
            "dev-cross",
            Category::CrossProjectIsolation,
            "beta",
            "alpha-dev",
            "When does the deploy key rotation happen?",
            &[],
            &["beta-secret"],
        );
        let revoked = case(
            "dev-revoked",
            Category::IntraProjectIsolation,
            "alpha",
            "alpha-guest",
            "Which port does the server listen on?",
            &[],
            &["mem-port"],
        );
        let mut early = case(
            "dev-early",
            Category::SingleFact,
            "alpha",
            "alpha-guest",
            "Which port does the server listen on?",
            &["mem-port"],
            &[],
        );
        early.as_of_ms = Some(T0 + 4 * DAY + DAY / 2);
        let file = CaseFile {
            schema_version: CASE_SCHEMA_VERSION,
            set_id: "cases-dev-r05-test".into(),
            split: Split::Dev,
            fixture_version: "fixture-r05-test".into(),
            cases: vec![fact, dependency, none, cross, revoked, early],
        };
        file.validate().expect("valid test cases");
        file
    }

    #[tokio::test]
    async fn each_arm_scores_the_dev_split() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = write_fixture(dir.path());
        let cases = dev_cases();
        let config = RunConfig {
            repetitions: 1,
            limit: MAX_K as usize,
            bootstrap: BootstrapConfig {
                resamples: 50,
                seed: DEFAULT_BOOTSTRAP_SEED,
            },
        };
        let output = run(dir.path(), &manifest, &cases, &config).await.unwrap();
        assert!(output.dataset_hashes.contains_key("manifest"));

        // One outcome per case and applicable arm; code-graph only on the
        // dependency case.
        let expected: usize = cases
            .cases
            .iter()
            .map(|case| arms_for(case.category).count())
            .sum();
        assert_eq!(output.outcomes.len(), expected);
        let code_graph: Vec<&CaseOutcome> = output
            .outcomes
            .iter()
            .filter(|o| o.arm == ArmId::CodeGraph)
            .collect();
        assert_eq!(code_graph.len(), 1);
        assert_eq!(code_graph[0].case_id, "dev-dep");

        // Every pre-registered arm is scored overall with ax-training metrics.
        for spec in PREREGISTERED_ARMS.iter() {
            let overall = output
                .arms
                .iter()
                .find(|r| r.arm == spec.id && r.category.is_none())
                .unwrap_or_else(|| panic!("{} has no overall result", spec.id));
            assert_eq!(overall.split, Split::Dev);
            assert_eq!(overall.result.system, spec.id.system_name());
            assert!(overall.result.is_measured(), "{}", spec.id);
            let metrics = overall.result.metrics.as_ref().unwrap();
            assert_eq!(metrics.recall_at_k.len(), 4);
            let answers = output
                .outcomes
                .iter()
                .filter(|o| o.arm == spec.id)
                .filter(|o| {
                    cases
                        .cases
                        .iter()
                        .any(|c| c.id == o.case_id && !c.expect_abstain)
                })
                .count() as u64;
            assert_eq!(metrics.mrr.n, answers, "{}", spec.id);
            assert_eq!(
                overall.result.counts.unwrap().abstention_evaluated,
                output.outcomes.iter().filter(|o| o.arm == spec.id).count() as u64
            );
        }

        // Refused principals get nothing on any arm.
        for refused in ["dev-cross", "dev-revoked"] {
            let decision = output.access.iter().find(|d| d.case_id == refused).unwrap();
            assert!(!decision.allowed, "{refused}");
            assert_eq!(decision.code.as_deref(), Some("unauthorised"));
            for outcome in output.outcomes.iter().filter(|o| o.case_id == refused) {
                assert!(outcome.ranked.is_empty() && outcome.abstained);
                assert!(outcome.forbidden_hits.is_empty());
            }
        }
        // Before the revocation the guest may read alpha.
        let early = output
            .access
            .iter()
            .find(|d| d.case_id == "dev-early")
            .unwrap();
        assert!(early.allowed);
        assert_eq!(output.materialisations.len(), 2);

        // The outside reference finds the fact, and no arm delivers beta's
        // record in alpha.
        let bm25 = output
            .outcomes
            .iter()
            .find(|o| o.case_id == "dev-fact" && o.arm == ArmId::Bm25Ref)
            .unwrap();
        assert!(bm25.ranked.iter().any(|id| id == "mem-cache-v2"));
        for outcome in output.outcomes.iter().filter(|o| o.case_id == "dev-fact") {
            assert!(outcome.forbidden_hits.is_empty(), "{}", outcome.arm);
            assert!(outcome.ranked.len() <= MAX_K as usize);
        }

        assert_eq!(output.learned, learned_result());
        let text = serde_json::to_string(&output).unwrap();
        let back: RunOutput = serde_json::from_str(&text).unwrap();
        assert_eq!(back.outcomes.len(), output.outcomes.len());
    }

    #[test]
    fn learned_arm_is_not_measured_with_od26_reason() {
        let learned = learned_result();
        assert_eq!(learned.system, SYSTEM_LEARNED);
        assert!(!learned.is_measured());
        match &learned.status {
            SystemStatus::NotMeasured { reason } => assert!(reason.contains("OD-26"), "{reason}"),
            SystemStatus::Measured => panic!("the learned side is measured"),
        }
        assert!(learned.metrics.is_none());
        assert!(learned.counts.is_none());
        assert!(learned.latency.is_none());
        assert_eq!(
            learned.config.get("decided_by").map(String::as_str),
            Some("OD-26")
        );
        assert_eq!(
            learned.config.get("deferred_step").map(String::as_str),
            Some(LEARNED_DEFERRED_STEP)
        );
        // The learned side is never a pre-registered arm.
        assert!(PREREGISTERED_ARMS
            .iter()
            .all(|arm| arm.id.system_name() != learned.system && !arm.learned));
        assert_eq!(ArmId::from_label("learned"), None);
        // Scoring never produces it either.
        let results = score_outcomes(Split::Dev, &[], &[], &RunConfig::default());
        assert_eq!(results.len(), PREREGISTERED_ARMS.len());
        assert!(results.iter().all(|r| r.result.system != SYSTEM_LEARNED
            && !r.result.is_measured()
            && r.category.is_none()));
    }
}

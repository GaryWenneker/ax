//! The pre-registered arms and the abstention threshold (P15 plan
//! decisions 4 and 6). Round R01 fixes the list and the threshold; R05
//! implements running each arm over a materialised fixture.
//!
//! The arm list is fixed before any data is seen. No arm is learned: the
//! learned side is reported as `SystemResult::learned_not_measured()` with
//! the OD-26 reason, never as an arm. The strongest baseline of a category
//! is the pre-registered arm, among those that apply to it, with the best
//! held-out MRR.

use std::fmt;

use ax_memory::provider::ProviderKind;
use serde::{Deserialize, Serialize};

use crate::schema::Category;

/// The pre-registered abstention threshold on the fused recall score
/// (0..1 scale).
///
/// Why 0.08 and not 0: the P08 retrieval baseline abstains at score 0, so
/// it never abstains on anything that returns a row (P15-F04), and
/// abstention precision and recall would mean nothing. 0.08 is the value
/// AX's own recall abstains with (`ax_memory::fusion::ABSTAIN_THRESHOLD` at
/// the time of pre-registration). It is copied here as a literal so that a
/// later product change does not move the benchmark's threshold; it is not
/// tuned on any split.
pub const ABSTAIN_MIN_SCORE: f64 = 0.08;

/// Which pre-registered arm. Serialised as its label.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ArmId {
    #[serde(rename = "lexical")]
    Lexical,
    #[serde(rename = "semantic")]
    Semantic,
    #[serde(rename = "hybrid")]
    Hybrid,
    #[serde(rename = "hybrid+files")]
    HybridFiles,
    #[serde(rename = "structural")]
    Structural,
    #[serde(rename = "routed")]
    Routed,
    #[serde(rename = "bm25-ref")]
    Bm25Ref,
    #[serde(rename = "code-graph")]
    CodeGraph,
}

impl ArmId {
    /// The pre-registered label (`hybrid+files`, `bm25-ref`, ...).
    pub fn label(self) -> &'static str {
        match self {
            ArmId::Lexical => "lexical",
            ArmId::Semantic => "semantic",
            ArmId::Hybrid => "hybrid",
            ArmId::HybridFiles => "hybrid+files",
            ArmId::Structural => "structural",
            ArmId::Routed => "routed",
            ArmId::Bm25Ref => "bm25-ref",
            ArmId::CodeGraph => "code-graph",
        }
    }

    /// The system name in an `ax_training` `SystemResult`, which allows
    /// lowercase letters, digits and `_` only.
    pub fn system_name(self) -> &'static str {
        match self {
            ArmId::Lexical => "lexical",
            ArmId::Semantic => "semantic",
            ArmId::Hybrid => "hybrid",
            ArmId::HybridFiles => "hybrid_files",
            ArmId::Structural => "structural",
            ArmId::Routed => "routed",
            ArmId::Bm25Ref => "bm25_ref",
            ArmId::CodeGraph => "code_graph",
        }
    }

    /// The arm whose label is `label`.
    pub fn from_label(label: &str) -> Option<Self> {
        PREREGISTERED_ARMS
            .iter()
            .map(|arm| arm.id)
            .find(|id| id.label() == label)
    }
}

impl fmt::Display for ArmId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// What answers for an arm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArmEngine {
    /// One `ax_memory::provider` provider, query text only.
    Provider(ProviderKind),
    /// One provider with the case's `files` in the query.
    ProviderWithFiles(ProviderKind),
    /// `ax_memory::provider::route_recall` with routing on (hybrid, then
    /// lexical; `learned` is never routed).
    Routed,
    /// `ax_memory::bench::bm25_rank` over the fixture texts: an outside
    /// reference, not AX's retrieval.
    Bm25Reference,
    /// Code-graph queries on the indexed fixture repository through
    /// `ax_core::Ax`.
    CodeGraph,
}

/// What an arm's score means, for abstention.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScoreScale {
    /// The fused recall score (0..1): abstain when the top score is below
    /// [`ABSTAIN_MIN_SCORE`] or nothing is returned.
    Fused,
    /// A rank-derived score (RRF of the rank, PageRank mass, or ids only)
    /// with no confidence meaning: abstain only when nothing is returned.
    RankOnly,
    /// The scale of whichever provider answered (see [`scale_for_provider`]).
    AnsweringProvider,
}

/// Which categories an arm is scored on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArmScope {
    /// Every category scored by retrieval.
    AllCategories,
    /// Dependency impact and architecture only.
    DependencyAndArchitecture,
}

/// One pre-registered arm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArmSpec {
    pub id: ArmId,
    pub engine: ArmEngine,
    pub score_scale: ScoreScale,
    pub scope: ArmScope,
    /// Always false: no learned arm is pre-registered (OD-26).
    pub learned: bool,
}

impl ArmSpec {
    /// Whether this arm is scored on `category`.
    pub fn applies_to(&self, category: Category) -> bool {
        match self.scope {
            ArmScope::AllCategories => true,
            ArmScope::DependencyAndArchitecture => matches!(
                category,
                Category::DependencyImpact | Category::Architecture
            ),
        }
    }
}

/// The pre-registered arms, in report order. Fixed in R01; changing this
/// list after any result is seen invalidates the pre-registration.
pub static PREREGISTERED_ARMS: [ArmSpec; 8] = [
    ArmSpec {
        id: ArmId::Lexical,
        engine: ArmEngine::Provider(ProviderKind::Lexical),
        score_scale: ScoreScale::RankOnly,
        scope: ArmScope::AllCategories,
        learned: false,
    },
    ArmSpec {
        id: ArmId::Semantic,
        engine: ArmEngine::Provider(ProviderKind::Semantic),
        score_scale: ScoreScale::RankOnly,
        scope: ArmScope::AllCategories,
        learned: false,
    },
    ArmSpec {
        id: ArmId::Hybrid,
        engine: ArmEngine::Provider(ProviderKind::Hybrid),
        score_scale: ScoreScale::Fused,
        scope: ArmScope::AllCategories,
        learned: false,
    },
    ArmSpec {
        id: ArmId::HybridFiles,
        engine: ArmEngine::ProviderWithFiles(ProviderKind::Hybrid),
        score_scale: ScoreScale::Fused,
        scope: ArmScope::AllCategories,
        learned: false,
    },
    ArmSpec {
        id: ArmId::Structural,
        engine: ArmEngine::Provider(ProviderKind::Structural),
        score_scale: ScoreScale::RankOnly,
        scope: ArmScope::AllCategories,
        learned: false,
    },
    ArmSpec {
        id: ArmId::Routed,
        engine: ArmEngine::Routed,
        score_scale: ScoreScale::AnsweringProvider,
        scope: ArmScope::AllCategories,
        learned: false,
    },
    ArmSpec {
        id: ArmId::Bm25Ref,
        engine: ArmEngine::Bm25Reference,
        score_scale: ScoreScale::RankOnly,
        scope: ArmScope::AllCategories,
        learned: false,
    },
    ArmSpec {
        id: ArmId::CodeGraph,
        engine: ArmEngine::CodeGraph,
        score_scale: ScoreScale::RankOnly,
        scope: ArmScope::DependencyAndArchitecture,
        learned: false,
    },
];

/// The pre-registered arm `id`.
pub fn arm(id: ArmId) -> &'static ArmSpec {
    PREREGISTERED_ARMS
        .iter()
        .find(|arm| arm.id == id)
        .expect("every ArmId is pre-registered")
}

/// The arms scored on `category`, in report order.
pub fn arms_for(category: Category) -> impl Iterator<Item = &'static ArmSpec> {
    PREREGISTERED_ARMS
        .iter()
        .filter(move |arm| arm.applies_to(category))
}

/// The score scale of a provider's answer: only the hybrid provider returns
/// the fused recall score.
pub fn scale_for_provider(kind: ProviderKind) -> ScoreScale {
    match kind {
        ProviderKind::Hybrid => ScoreScale::Fused,
        _ => ScoreScale::RankOnly,
    }
}

/// The pre-registered abstention rule. `top_score` is the score of the
/// first delivered item, `None` when nothing was delivered. For
/// [`ScoreScale::AnsweringProvider`] the caller resolves the scale with
/// [`scale_for_provider`] first; unresolved, it is treated as rank-only.
pub fn should_abstain(scale: ScoreScale, top_score: Option<f64>) -> bool {
    match (scale, top_score) {
        (_, None) => true,
        (ScoreScale::Fused, Some(score)) => !score.is_finite() || score < ABSTAIN_MIN_SCORE,
        (ScoreScale::RankOnly | ScoreScale::AnsweringProvider, Some(_)) => false,
    }
}

// ---------------------------------------------------------------------------
// Runners (round R05): one arm on one case over a materialised project.
// ---------------------------------------------------------------------------

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Instant;

use ax_memory::bench::Bm25Doc;
use ax_memory::provider::{
    route_recall, HybridProvider, LexicalProvider, MemoryProvider, MemoryProvidersConfig,
    ProviderQuery, RecallScope, ResolvedProject, Router, SemanticProvider, StructuralProvider,
};
use ax_training::evaluation::percentile_nearest_rank;

use crate::load::MaterialisedProject;
use crate::retrieval::CaseOutcome;
use crate::schema::Case;

/// The hot set every memory arm ranks: what `ax_recall` free text ranks
/// today, and what `route_recall` gives its providers.
pub const ARM_RECALL_SCOPE: RecallScope = RecallScope::Injectable;

/// Code-graph search hits kept per query term.
pub const CODE_GRAPH_SEEDS_PER_TERM: usize = 3;

/// Traversal depth of the code-graph callers and impact queries.
pub const CODE_GRAPH_DEPTH: u32 = 2;

/// The router of the `routed` arm for one materialised project: routing on
/// (`memoryProviders.enabled`), every other setting at its default
/// (`hybrid → lexical`, the default timeout and breaker), and the fixture
/// project name as the replication id, so the activation key is the name.
pub fn routing_on_router(project: &str, root: &Path) -> Option<Router> {
    let config = MemoryProvidersConfig {
        enabled: true,
        ..MemoryProvidersConfig::default()
    };
    Router::from_config(config, ResolvedProject::for_host(Some(project), root))
}

/// What an arm runs against.
pub struct ArmContext<'a> {
    pub project: &'a MaterialisedProject,
    /// The `routed` arm's router for this project (shared across cases, so
    /// its breakers last as in the product).
    pub router: Option<&'a Router>,
    /// Every fixture id the case file and the fixture name, so the
    /// code-graph arm can spell a node the way the cases do.
    pub code_ids: &'a BTreeSet<String>,
    /// Records delivered at most (`ax_training::evaluation::MAX_K`).
    pub limit: usize,
    /// Timed repetitions per case; the first answer is scored.
    pub repetitions: u32,
}

/// One arm on one case, with what the outcome record does not carry.
#[derive(Debug, Clone, PartialEq)]
pub struct ArmRun {
    pub outcome: CaseOutcome,
    /// For `routed`: the provider kind that answered, `fallback` when
    /// today's path answered, `plain` when routing did not apply.
    pub answered_by: Option<String>,
    /// The arm failed; the outcome is then an empty delivery.
    pub error: Option<String>,
    pub latency_samples_ms: Vec<f64>,
    /// The first (cold) call's latency, reported next to the median (F05).
    pub first_call_ms: Option<f64>,
    /// The arm's position (0-based) in each repetition's round-robin order.
    pub order_positions: Vec<u32>,
}

struct DeliveredItem {
    id: String,
    score: f64,
    /// Delivered text bytes, when the engine knows them; memory rows are
    /// read back after timing otherwise.
    text_bytes: Option<u64>,
}

struct Delivery {
    items: Vec<DeliveredItem>,
    scale: ScoreScale,
    answered_by: Option<String>,
}

/// The outcome of an arm that delivered nothing: the principal may not
/// read the project, or the project is unknown.
pub fn refused_outcome(spec: &ArmSpec, case: &Case) -> CaseOutcome {
    CaseOutcome {
        case_id: case.id.clone(),
        category: case.category,
        arm: spec.id,
        ranked: Vec::new(),
        top_score: None,
        abstained: should_abstain(spec.score_scale, None),
        forbidden_hits: Vec::new(),
        context_bytes: 0,
        latency_ms: 0.0,
    }
}

/// How the arms of one case are ordered (F05): each repetition calls every
/// applicable arm once (round-robin), and the first arm of a repetition
/// rotates with the case's position and the repetition, so no arm is
/// always first (warm caches) and slow drift over the run is spread over
/// the arms. Recorded in the run configuration as `arm_order`.
pub const ARM_ORDER: &str =
    "round-robin per repetition; the first arm rotates by case index and repetition";

/// Runs `spec` alone on `case` (see [`run_arms_round_robin`]).
pub async fn run_arm(spec: &ArmSpec, ctx: &ArmContext<'_>, case: &Case) -> ArmRun {
    run_arms_round_robin(&[spec], ctx, case, 0)
        .await
        .pop()
        .expect("one arm gives one run")
}

/// Runs every arm of `specs` on `case` `ctx.repetitions` times (at least
/// once), round-robin: repetition `r` calls the arms in order starting at
/// `(rotation + r) % specs.len()`. Each arm's first answer is scored and
/// its median latency reported, with the first (cold) call next to it. An
/// error on any later repetition is the arm's error too, so it counts in
/// `run.arm_errors` (C01a-F10). Returns one [`ArmRun`] per spec, in
/// `specs` order.
pub async fn run_arms_round_robin(
    specs: &[&ArmSpec],
    ctx: &ArmContext<'_>,
    case: &Case,
    rotation: usize,
) -> Vec<ArmRun> {
    let n = specs.len();
    if n == 0 {
        return Vec::new();
    }
    let repetitions = ctx.repetitions.max(1) as usize;
    let mut first: Vec<Option<Result<Delivery, String>>> = (0..n).map(|_| None).collect();
    let mut later_errors: Vec<Option<String>> = vec![None; n];
    let mut samples: Vec<Vec<f64>> = vec![Vec::with_capacity(repetitions); n];
    let mut positions: Vec<Vec<u32>> = vec![Vec::with_capacity(repetitions); n];
    for repetition in 0..repetitions {
        let start = (rotation + repetition) % n;
        for step in 0..n {
            let index = (start + step) % n;
            let started = Instant::now();
            let result = deliver(specs[index], ctx, case).await;
            samples[index].push(started.elapsed().as_secs_f64() * 1000.0);
            positions[index].push(step as u32);
            record_repetition(
                &mut first[index],
                &mut later_errors[index],
                repetition,
                result,
            );
        }
    }
    let mut runs = Vec::with_capacity(n);
    for (index, spec) in specs.iter().enumerate() {
        let mut run = finish_run(
            spec,
            ctx,
            case,
            first[index].take(),
            std::mem::take(&mut samples[index]),
            std::mem::take(&mut positions[index]),
        )
        .await;
        if run.error.is_none() {
            run.error = later_errors[index].take();
        }
        runs.push(run);
    }
    runs
}

/// Keeps an arm's first result, which is scored, and the first error of a
/// later repetition (C01a-F10).
fn record_repetition<T>(
    first: &mut Option<Result<T, String>>,
    later_error: &mut Option<String>,
    repetition: usize,
    result: Result<T, String>,
) {
    match first {
        None => *first = Some(result),
        Some(_) => {
            if let Err(error) = result {
                later_error
                    .get_or_insert_with(|| format!("repetition {}: {error}", repetition + 1));
            }
        }
    }
}

/// Scores the first answer of one arm and summarises its latency samples.
async fn finish_run(
    spec: &ArmSpec,
    ctx: &ArmContext<'_>,
    case: &Case,
    first: Option<Result<Delivery, String>>,
    samples: Vec<f64>,
    order_positions: Vec<u32>,
) -> ArmRun {
    let (delivery, error) = match first {
        Some(Ok(delivery)) => (delivery, None),
        Some(Err(error)) => (
            Delivery {
                items: Vec::new(),
                scale: spec.score_scale,
                answered_by: None,
            },
            Some(error),
        ),
        None => (
            Delivery {
                items: Vec::new(),
                scale: spec.score_scale,
                answered_by: None,
            },
            Some("the arm was never called".to_string()),
        ),
    };
    let ranked: Vec<String> = delivery.items.iter().map(|item| item.id.clone()).collect();
    let top_score = delivery.items.first().map(|item| item.score);
    let scale = match delivery.scale {
        // Unresolved: rank-only (see `should_abstain`).
        ScoreScale::AnsweringProvider => ScoreScale::RankOnly,
        scale => scale,
    };
    let abstained = should_abstain(scale, top_score);
    let forbidden_hits = ranked
        .iter()
        .filter(|id| case.forbidden.contains(id))
        .cloned()
        .collect();
    let mut context_bytes = 0u64;
    for item in &delivery.items {
        context_bytes += item.id.len() as u64;
        context_bytes += match item.text_bytes {
            Some(bytes) => bytes,
            None => match ax_memory::get(ctx.project.pool(), &item.id).await {
                Ok(Some(row)) => (row.title.len() + row.body.len()) as u64,
                _ => 0,
            },
        };
    }
    let mut sorted = samples.clone();
    sorted.sort_by(f64::total_cmp);
    ArmRun {
        outcome: CaseOutcome {
            case_id: case.id.clone(),
            category: case.category,
            arm: spec.id,
            ranked,
            top_score,
            abstained,
            forbidden_hits,
            context_bytes,
            latency_ms: percentile_nearest_rank(&sorted, 50.0).unwrap_or(0.0),
        },
        answered_by: delivery.answered_by,
        error,
        first_call_ms: samples.first().copied(),
        latency_samples_ms: samples,
        order_positions,
    }
}

async fn deliver(spec: &ArmSpec, ctx: &ArmContext<'_>, case: &Case) -> Result<Delivery, String> {
    match spec.engine {
        // The structural provider ranks by the query's files only (its
        // text is unused), so it gets the case's files; every other
        // `Provider` arm gets the query text only.
        ArmEngine::Provider(kind) => {
            let with_files = kind == ProviderKind::Structural;
            provider_delivery(kind, ctx, case, with_files, spec.score_scale).await
        }
        ArmEngine::ProviderWithFiles(kind) => {
            provider_delivery(kind, ctx, case, true, spec.score_scale).await
        }
        ArmEngine::Routed => routed_delivery(ctx, case).await,
        ArmEngine::Bm25Reference => Ok(bm25_delivery(ctx, case)),
        ArmEngine::CodeGraph => code_graph_delivery(ctx, case).await,
    }
}

/// Keeps the first occurrence of each id, then at most `limit` items.
fn dedupe(items: Vec<DeliveredItem>, limit: usize) -> Vec<DeliveredItem> {
    let mut seen = BTreeSet::new();
    items
        .into_iter()
        .filter(|item| seen.insert(item.id.clone()))
        .take(limit)
        .collect()
}

async fn provider_delivery(
    kind: ProviderKind,
    ctx: &ArmContext<'_>,
    case: &Case,
    with_files: bool,
    scale: ScoreScale,
) -> Result<Delivery, String> {
    let query = ProviderQuery {
        text: case.query.clone(),
        files: if with_files {
            case.files.clone()
        } else {
            Vec::new()
        },
        limit: ctx.limit,
        ..ProviderQuery::default()
    };
    let lexical = LexicalProvider::new(ARM_RECALL_SCOPE);
    let semantic = SemanticProvider::new(ARM_RECALL_SCOPE);
    let structural = StructuralProvider::new(ARM_RECALL_SCOPE);
    let hybrid = HybridProvider::new(ARM_RECALL_SCOPE);
    let provider: &dyn MemoryProvider = match kind {
        ProviderKind::Lexical => &lexical,
        ProviderKind::Semantic => &semantic,
        ProviderKind::Structural => &structural,
        ProviderKind::Hybrid => &hybrid,
        ProviderKind::Learned => {
            return Err("learned is never a pre-registered arm (OD-26)".into());
        }
    };
    let result = provider
        .retrieve(ctx.project.pool(), &query)
        .await
        .map_err(|error| error.to_string())?;
    let items = result
        .items
        .into_iter()
        .map(|item| DeliveredItem {
            id: item.memory_id,
            score: item.score,
            text_bytes: None,
        })
        .collect();
    Ok(Delivery {
        items: dedupe(items, ctx.limit),
        scale,
        answered_by: Some(kind.as_str().to_string()),
    })
}

async fn routed_delivery(ctx: &ArmContext<'_>, case: &Case) -> Result<Delivery, String> {
    let Some(router) = ctx.router else {
        return Err("routing is not enabled for this project".into());
    };
    let request = ax_memory::SearchRequest {
        query: case.query.clone(),
        limit: ctx.limit,
        ..ax_memory::SearchRequest::default()
    };
    let routed = route_recall(Some(router), ctx.project.pool(), &request)
        .await
        .map_err(|error| error.to_string())?;
    let (scale, answered_by) = match &routed.providers {
        Some(meta) if !meta.fallback => match meta.answered.first() {
            Some(kind) => (scale_for_provider(*kind), kind.as_str().to_string()),
            None => (ScoreScale::Fused, "unknown".to_string()),
        },
        // Today's path (`ax_memory::search`) answered: the fused score.
        Some(_) => (ScoreScale::Fused, "fallback".to_string()),
        None => (ScoreScale::Fused, "plain".to_string()),
    };
    let items = routed
        .value
        .into_iter()
        .map(|hit| DeliveredItem {
            text_bytes: Some((hit.memory.title.len() + hit.memory.body.len()) as u64),
            id: hit.memory.id,
            score: hit.score,
        })
        .collect();
    Ok(Delivery {
        items: dedupe(items, ctx.limit),
        scale,
        answered_by: Some(answered_by),
    })
}

/// The outside reference: `ax_memory::bench::bm25_rank` over the live
/// fixture records of the project (title, text and files), whatever their
/// status. It returns ids only; the score is the reciprocal rank.
fn bm25_delivery(ctx: &ArmContext<'_>, case: &Case) -> Delivery {
    let docs: Vec<Bm25Doc> = ctx
        .project
        .live
        .values()
        .map(|record| {
            let files = record.files.join(" ");
            let text = [
                record.title.as_deref().unwrap_or(""),
                record.text.as_str(),
                files.as_str(),
            ]
            .join(" ");
            Bm25Doc {
                id: record.id.clone(),
                text,
                passages: vec![record.text.clone()],
            }
        })
        .collect();
    let ids = ax_memory::bench::bm25_rank(&docs, &case.query, ctx.limit);
    let items = ids
        .into_iter()
        .enumerate()
        .map(|(rank, id)| {
            let text_bytes = ctx.project.live.get(&id).map(|record| {
                (record.title.as_deref().unwrap_or("").len() + record.text.len()) as u64
            });
            DeliveredItem {
                id,
                score: 1.0 / (rank as f64 + 1.0),
                text_bytes: Some(text_bytes.unwrap_or(0)),
            }
        })
        .collect();
    Delivery {
        items: dedupe(items, ctx.limit),
        scale: ScoreScale::RankOnly,
        answered_by: None,
    }
}

/// The code-graph search terms of a question: identifier-like tokens
/// (with `_`, `::`, a `.`, an inner capital, or a path, whose file stem is
/// used), in order and unique; the whole question when there is none.
pub fn code_terms(query: &str) -> Vec<String> {
    let mut terms: Vec<String> = Vec::new();
    let separators = |c: char| {
        c.is_whitespace()
            || matches!(
                c,
                ',' | ';' | '?' | '!' | '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '{' | '}'
            )
    };
    for raw in query.split(separators) {
        let token = raw.trim_matches(|c: char| matches!(c, '.' | ':' | '-'));
        if token.chars().count() < 3 {
            continue;
        }
        let term = if token.contains('/') {
            Path::new(token)
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or(token)
                .to_string()
        } else {
            token.to_string()
        };
        let identifier_like = token.contains('_')
            || token.contains("::")
            || token.contains('/')
            || token.contains('.')
            || token.chars().skip(1).any(|c| c.is_ascii_uppercase());
        if identifier_like && !term.is_empty() && !terms.contains(&term) {
            terms.push(term);
        }
    }
    if terms.is_empty() && !query.trim().is_empty() {
        terms.push(query.trim().to_string());
    }
    terms
}

/// A code-graph node as the arm uses it.
#[derive(Debug, Clone)]
struct GraphHit {
    node_id: String,
    name: String,
    qualified_name: String,
    file_path: String,
    start_line: i32,
}

impl GraphHit {
    fn sort_key(&self) -> (String, i32, String) {
        (
            self.file_path.clone(),
            self.start_line,
            self.qualified_name.clone(),
        )
    }
}

/// The fixture id of a node: the first of its qualified name, its name, its
/// project-relative file, `file::name` and `file#name` that a case or the
/// fixture names; else its qualified name (its name when that is empty).
fn node_fixture_id(hit: &GraphHit, root: &Path, code_ids: &BTreeSet<String>) -> String {
    let root_text = root.to_string_lossy();
    let file = hit
        .file_path
        .strip_prefix(&*root_text)
        .unwrap_or(&hit.file_path)
        .trim_start_matches(['/', '\\'])
        .trim_start_matches("./")
        .replace('\\', "/");
    let candidates = [
        hit.qualified_name.clone(),
        hit.name.clone(),
        file.clone(),
        format!("{file}::{}", hit.name),
        format!("{file}#{}", hit.name),
    ];
    candidates
        .iter()
        .find(|candidate| !candidate.is_empty() && code_ids.contains(*candidate))
        .cloned()
        .unwrap_or_else(|| {
            if hit.qualified_name.is_empty() {
                hit.name.clone()
            } else {
                hit.qualified_name.clone()
            }
        })
}

/// Code-graph queries through `ax_core::Ax` on the indexed project:
/// `search_nodes` per term (top [`CODE_GRAPH_SEEDS_PER_TERM`]), then for a
/// dependency-impact case the callers and the impact radius of each seed
/// (depth [`CODE_GRAPH_DEPTH`]) before the seeds themselves, and for any
/// other case the seeds first, then their callees and callers (depth 1).
/// Each expansion group is sorted by file, line and name, so the order
/// does not depend on hash-map order. The score is the reciprocal rank.
async fn code_graph_delivery(ctx: &ArmContext<'_>, case: &Case) -> Result<Delivery, String> {
    let ax = &ctx.project.ax;
    let error = |e: ax_utils::errors::AxError| e.to_string();

    let mut seeds: Vec<GraphHit> = Vec::new();
    for term in code_terms(&case.query) {
        let results = ax
            .search_nodes(&term, &Default::default())
            .await
            .map_err(error)?;
        for result in results.into_iter().take(CODE_GRAPH_SEEDS_PER_TERM) {
            if seeds.iter().any(|seed| seed.node_id == result.node.id) {
                continue;
            }
            seeds.push(GraphHit {
                node_id: result.node.id.clone(),
                name: result.node.name.clone(),
                qualified_name: result.node.qualified_name.clone(),
                file_path: result.node.file_path.clone(),
                start_line: result.node.start_line,
            });
        }
    }

    let mut ordered: Vec<GraphHit> = Vec::new();
    if case.category == Category::DependencyImpact {
        for seed in &seeds {
            let mut callers: Vec<GraphHit> = ax
                .get_callers(&seed.node_id, CODE_GRAPH_DEPTH)
                .await
                .map_err(error)?
                .into_iter()
                .map(|node| GraphHit {
                    node_id: node.id,
                    name: node.name,
                    qualified_name: node.qualified_name,
                    file_path: node.file_path,
                    start_line: node.start_line,
                })
                .collect();
            callers.sort_by_key(GraphHit::sort_key);
            let subgraph = ax
                .get_impact_radius(&seed.node_id, CODE_GRAPH_DEPTH)
                .await
                .map_err(error)?;
            let mut impact: Vec<GraphHit> = subgraph
                .nodes
                .into_values()
                .filter(|node| node.id != seed.node_id)
                .map(|node| GraphHit {
                    node_id: node.id,
                    name: node.name,
                    qualified_name: node.qualified_name,
                    file_path: node.file_path,
                    start_line: node.start_line,
                })
                .collect();
            impact.sort_by_key(GraphHit::sort_key);
            ordered.extend(callers);
            ordered.extend(impact);
        }
        ordered.extend(seeds.iter().cloned());
    } else {
        ordered.extend(seeds.iter().cloned());
        for seed in &seeds {
            for callers in [false, true] {
                let nodes = if callers {
                    ax.get_callers(&seed.node_id, 1).await
                } else {
                    ax.get_callees(&seed.node_id, 1).await
                };
                let nodes = nodes.map_err(error)?;
                let mut hits: Vec<GraphHit> = nodes
                    .into_iter()
                    .map(|node| GraphHit {
                        node_id: node.id,
                        name: node.name,
                        qualified_name: node.qualified_name,
                        file_path: node.file_path,
                        start_line: node.start_line,
                    })
                    .collect();
                hits.sort_by_key(GraphHit::sort_key);
                ordered.extend(hits);
            }
        }
    }

    let items: Vec<DeliveredItem> = ordered
        .iter()
        .map(|hit| {
            let id = node_fixture_id(hit, &ctx.project.root, ctx.code_ids);
            DeliveredItem {
                text_bytes: Some((hit.qualified_name.len() + hit.file_path.len()) as u64),
                id,
                score: 0.0,
            }
        })
        .collect();
    let mut items = dedupe(items, ctx.limit);
    for (rank, item) in items.iter_mut().enumerate() {
        item.score = 1.0 / (rank as f64 + 1.0);
    }
    Ok(Delivery {
        items,
        scale: ScoreScale::RankOnly,
        answered_by: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_on_any_repetition_is_kept() {
        let mut first = None;
        let mut later = None;
        record_repetition(&mut first, &mut later, 0, Ok::<u32, String>(1));
        record_repetition(&mut first, &mut later, 1, Ok(2));
        assert_eq!(first, Some(Ok(1)));
        assert_eq!(later, None);
        record_repetition(&mut first, &mut later, 2, Err("boom".into()));
        record_repetition(&mut first, &mut later, 3, Err("later".into()));
        assert_eq!(first, Some(Ok(1)));
        assert_eq!(later.as_deref(), Some("repetition 3: boom"));
        // A first error stays the first result.
        let mut first = None;
        let mut later = None;
        record_repetition(&mut first, &mut later, 0, Err::<u32, String>("cold".into()));
        assert_eq!(first, Some(Err("cold".to_string())));
        assert_eq!(later, None);
    }

    #[test]
    fn preregistered_arms_are_fixed_and_non_learned() {
        let labels: Vec<&str> = PREREGISTERED_ARMS.iter().map(|a| a.id.label()).collect();
        assert_eq!(
            labels,
            [
                "lexical",
                "semantic",
                "hybrid",
                "hybrid+files",
                "structural",
                "routed",
                "bm25-ref",
                "code-graph"
            ]
        );
        for spec in &PREREGISTERED_ARMS {
            assert!(!spec.learned, "{} is learned", spec.id);
            let kind = match spec.engine {
                ArmEngine::Provider(kind) | ArmEngine::ProviderWithFiles(kind) => Some(kind),
                _ => None,
            };
            assert_ne!(
                kind,
                Some(ProviderKind::Learned),
                "{} uses learned",
                spec.id
            );
            if let Some(kind) = kind {
                assert!(!kind.is_advisory(), "{} is advisory", spec.id);
            }
            // Labels round-trip through serde and from_label.
            let json = serde_json::to_string(&spec.id).unwrap();
            assert_eq!(json, format!("\"{}\"", spec.id.label()));
            assert_eq!(serde_json::from_str::<ArmId>(&json).unwrap(), spec.id);
            assert_eq!(ArmId::from_label(spec.id.label()), Some(spec.id));
            assert_eq!(arm(spec.id).id, spec.id);
            // System names are valid ax-training system names and unique.
            let name = spec.id.system_name();
            assert!(name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'));
            assert_ne!(name, ax_training::evaluation::SYSTEM_LEARNED);
        }
        let mut names: Vec<&str> = PREREGISTERED_ARMS
            .iter()
            .map(|a| a.id.system_name())
            .collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), PREREGISTERED_ARMS.len());
        assert_eq!(ArmId::from_label("learned"), None);

        // Every category has at least one arm; code-graph is scoped.
        for category in Category::ALL {
            assert!(arms_for(category).count() >= 7);
        }
        assert!(arm(ArmId::CodeGraph).applies_to(Category::DependencyImpact));
        assert!(!arm(ArmId::CodeGraph).applies_to(Category::SingleFact));

        // The threshold is pre-registered and not zero (P15-F04).
        assert!(should_abstain(ScoreScale::Fused, Some(0.0)));
        assert!(should_abstain(
            ScoreScale::Fused,
            Some(ABSTAIN_MIN_SCORE / 2.0)
        ));
        assert!(!should_abstain(ScoreScale::Fused, Some(ABSTAIN_MIN_SCORE)));
        assert!(!should_abstain(ScoreScale::Fused, Some(1.0)));
        assert!(should_abstain(ScoreScale::RankOnly, None));
        assert!(!should_abstain(ScoreScale::RankOnly, Some(0.0)));
        assert_eq!(scale_for_provider(ProviderKind::Hybrid), ScoreScale::Fused);
        assert_eq!(
            scale_for_provider(ProviderKind::Lexical),
            ScoreScale::RankOnly
        );
    }
}

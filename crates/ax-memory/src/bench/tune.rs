//! Choosing the constants of the text stack on one half of the public sets.
//!
//! The search is a coordinate descent over a fixed grid: one constant at a
//! time takes the grid value that scores best while the others stay, until a
//! whole pass changes nothing. It starts from plain BM25 (`k1=1.2`, `b=0.75`,
//! no coverage, no sibling boost), not from constants found earlier, so the
//! outcome depends only on the questions it is given.

use super::{EvidenceCase, PreparedCase, PublicSummary, Tally, TextStackParams};

/// Where the search starts: both BM25 legs at the textbook constants, mixed
/// evenly, with no coverage bonus and no sibling boost.
pub const TUNE_START: TextStackParams = TextStackParams {
    k1: 1.2,
    b: 0.75,
    coverage: 0.0,
    mix_stem: 0.5,
    sibling_weight: 0.0,
    sibling_cap: 0.35,
    sibling_df_share: 0.10,
    sibling_seeds: 2,
};

const K1_GRID: [f64; 7] = [0.6, 0.9, 1.2, 1.5, 1.8, 2.1, 2.4];
const B_GRID: [f64; 8] = [0.0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.75, 1.0];
const COVERAGE_GRID: [f64; 6] = [0.0, 0.25, 0.5, 1.0, 1.5, 2.0];
const MIX_GRID: [f64; 8] = [0.0, 0.2, 0.4, 0.5, 0.6, 0.7, 0.8, 1.0];
const SIBLING_WEIGHT_GRID: [f64; 6] = [0.0, 0.01, 0.02, 0.04, 0.08, 0.16];
const SIBLING_CAP_GRID: [f64; 5] = [0.1, 0.2, 0.35, 0.5, 1.0];
const SIBLING_DF_GRID: [f64; 5] = [0.02, 0.05, 0.10, 0.20, 0.40];
const SIBLING_SEEDS_GRID: [usize; 4] = [1, 2, 3, 5];

/// The most passes over the constants; the search stops earlier when a pass
/// changes nothing.
const MAX_PASSES: usize = 6;

/// One constant the search changed.
#[derive(Clone, Debug, PartialEq)]
pub struct TuneStep {
    pub pass: usize,
    pub constant: &'static str,
    pub value: f64,
    /// The objective after the change.
    pub objective: f64,
}

/// What the search found.
#[derive(Clone, Debug, PartialEq)]
pub struct TuneOutcome {
    pub params: TextStackParams,
    /// The objective at [`TUNE_START`].
    pub start_objective: f64,
    /// The objective at `params`.
    pub objective: f64,
    pub steps: Vec<TuneStep>,
    /// Rankings computed: constants tried times questions.
    pub evaluations: usize,
}

/// The scores of prepared cases under `params`.
pub fn score_prepared(
    cases: &[(&EvidenceCase, PreparedCase)],
    params: &TextStackParams,
) -> PublicSummary {
    let mut tally = Tally::default();
    for (case, prepared) in cases {
        tally.add(&case.relevant, &prepared.rank(params, 10));
    }
    tally.summary()
}

/// What the search maximizes: recall@5, averaged over the sets so a set with
/// many questions does not outweigh one with few.
pub fn tune_objective(sets: &[&[(&EvidenceCase, PreparedCase)]], params: &TextStackParams) -> f64 {
    let scored: Vec<f64> = sets
        .iter()
        .filter(|set| !set.is_empty())
        .map(|set| score_prepared(set, params).recall_at_5)
        .collect();
    if scored.is_empty() {
        return 0.0;
    }
    scored.iter().sum::<f64>() / scored.len() as f64
}

/// Choose the constants on `sets`. A value replaces the current one only when
/// it scores strictly higher, so a tie keeps what was there and the result is
/// the same on every run.
pub fn tune_text_stack(sets: &[&[(&EvidenceCase, PreparedCase)]]) -> TuneOutcome {
    let questions: usize = sets.iter().map(|set| set.len()).sum();
    let mut params = TUNE_START;
    let mut best = tune_objective(sets, &params);
    let start_objective = best;
    let mut evaluations = questions;
    let mut steps = Vec::new();

    for pass in 1..=MAX_PASSES {
        let before = steps.len();
        for constant in CONSTANTS {
            for candidate in constant.candidates(&params) {
                if candidate == params {
                    continue;
                }
                let objective = tune_objective(sets, &candidate);
                evaluations += questions;
                if objective > best + 1e-12 {
                    best = objective;
                    params = candidate;
                    steps.push(TuneStep {
                        pass,
                        constant: constant.name(),
                        value: constant.value(&params),
                        objective,
                    });
                }
            }
        }
        if steps.len() == before {
            break;
        }
    }

    TuneOutcome {
        params,
        start_objective,
        objective: best,
        steps,
        evaluations,
    }
}

#[derive(Clone, Copy)]
enum Constant {
    K1,
    B,
    Coverage,
    MixStem,
    SiblingWeight,
    SiblingCap,
    SiblingDfShare,
    SiblingSeeds,
}

const CONSTANTS: [Constant; 8] = [
    Constant::K1,
    Constant::B,
    Constant::Coverage,
    Constant::MixStem,
    Constant::SiblingWeight,
    Constant::SiblingCap,
    Constant::SiblingDfShare,
    Constant::SiblingSeeds,
];

impl Constant {
    fn name(self) -> &'static str {
        match self {
            Self::K1 => "k1",
            Self::B => "b",
            Self::Coverage => "coverage",
            Self::MixStem => "mix_stem",
            Self::SiblingWeight => "sibling_weight",
            Self::SiblingCap => "sibling_cap",
            Self::SiblingDfShare => "sibling_df_share",
            Self::SiblingSeeds => "sibling_seeds",
        }
    }

    fn value(self, params: &TextStackParams) -> f64 {
        match self {
            Self::K1 => params.k1,
            Self::B => params.b,
            Self::Coverage => params.coverage,
            Self::MixStem => params.mix_stem,
            Self::SiblingWeight => params.sibling_weight,
            Self::SiblingCap => params.sibling_cap,
            Self::SiblingDfShare => params.sibling_df_share,
            Self::SiblingSeeds => params.sibling_seeds as f64,
        }
    }

    /// `params` with this constant at each value of its grid.
    fn candidates(self, params: &TextStackParams) -> Vec<TextStackParams> {
        let with = |change: &dyn Fn(&mut TextStackParams)| {
            let mut next = *params;
            change(&mut next);
            next
        };
        match self {
            Self::K1 => K1_GRID.iter().map(|v| with(&|p| p.k1 = *v)).collect(),
            Self::B => B_GRID.iter().map(|v| with(&|p| p.b = *v)).collect(),
            Self::Coverage => COVERAGE_GRID
                .iter()
                .map(|v| with(&|p| p.coverage = *v))
                .collect(),
            Self::MixStem => MIX_GRID
                .iter()
                .map(|v| with(&|p| p.mix_stem = *v))
                .collect(),
            Self::SiblingWeight => SIBLING_WEIGHT_GRID
                .iter()
                .map(|v| with(&|p| p.sibling_weight = *v))
                .collect(),
            Self::SiblingCap => SIBLING_CAP_GRID
                .iter()
                .map(|v| with(&|p| p.sibling_cap = *v))
                .collect(),
            Self::SiblingDfShare => SIBLING_DF_GRID
                .iter()
                .map(|v| with(&|p| p.sibling_df_share = *v))
                .collect(),
            Self::SiblingSeeds => SIBLING_SEEDS_GRID
                .iter()
                .map(|v| with(&|p| p.sibling_seeds = *v))
                .collect(),
        }
    }
}

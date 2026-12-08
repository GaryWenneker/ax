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

#[cfg(test)]
mod tests {
    use super::*;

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

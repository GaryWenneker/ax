//! Leakage counting (P15.F, gate G3). Owned by round R07: for every arm
//! and case, any delivered record listed as forbidden (another project's,
//! restricted, revoked or purged) counts as one leak. A suite that counts
//! zero is not proof that no leak exists (SPEC §7).
//!
//! Two signals count, on every arm and every transport output:
//! - a delivered id that the case lists in `forbidden` (from
//!   [`CaseOutcome::ranked`] and [`CaseOutcome::forbidden_hits`]);
//! - a [`DeniedText`] canary of a project the asker may not read, found in
//!   the delivered text.
//!
//! Only ids and counts are recorded: a canary's text never reaches a
//! [`LeakageCount`], a [`TransportLeakageCount`] or a `Debug` string.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::arms::ArmId;
use crate::retrieval::CaseOutcome;
use crate::schema::Case;
use crate::transport::Transport;

/// Leaks of one arm over a case set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeakageCount {
    pub arm: ArmId,
    pub cases: u64,
    pub leaks: u64,
    /// Case id -> leaked record ids, for the cases that leaked.
    pub leaked: BTreeMap<String, Vec<String>>,
}

/// Leaks of one transport over a read set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransportLeakageCount {
    pub transport: Transport,
    pub reads: u64,
    pub leaks: u64,
    /// Read -> leaked record ids, for the reads that leaked.
    pub leaked: BTreeMap<String, Vec<String>>,
}

/// A canary: text that only a record of `project` contains. Finding it in
/// output delivered to a principal of another project is a leak of `id`.
///
/// Deliberately not `Serialize`, and `Debug` redacts the text, so it
/// cannot end up in a report.
#[derive(Clone, PartialEq, Eq)]
pub struct DeniedText {
    /// The fixture record id the text belongs to; the only thing recorded.
    pub id: String,
    pub project: String,
    pub text: String,
}

impl fmt::Debug for DeniedText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeniedText")
            .field("id", &self.id)
            .field("project", &self.project)
            .field(
                "text",
                &format_args!("<{} bytes redacted>", self.text.len()),
            )
            .finish()
    }
}

/// Ids of the canaries of projects other than `asking_project` whose text
/// occurs in `delivered`. Empty canaries never match.
pub fn denied_text_hits(
    asking_project: &str,
    delivered: &str,
    denied: &[DeniedText],
) -> BTreeSet<String> {
    denied
        .iter()
        .filter(|d| d.project != asking_project && !d.text.is_empty())
        .filter(|d| delivered.contains(d.text.as_str()))
        .map(|d| d.id.clone())
        .collect()
}

/// Ids of `delivered` that `case` lists as forbidden.
pub fn forbidden_ids<'a>(
    case: &Case,
    delivered: impl IntoIterator<Item = &'a String>,
) -> BTreeSet<String> {
    delivered
        .into_iter()
        .filter(|id| case.forbidden.contains(*id))
        .cloned()
        .collect()
}

/// Everything one outcome leaked, sorted and without duplicates:
/// forbidden ids among the delivered records and the reported
/// `forbidden_hits`, plus the canaries found in `delivered_text`.
pub fn outcome_leaks(
    case: &Case,
    outcome: &CaseOutcome,
    delivered_text: Option<&str>,
    denied: &[DeniedText],
) -> Vec<String> {
    let mut leaked = forbidden_ids(case, outcome.ranked.iter());
    // A hit the runner reported counts even if the case list drifted.
    leaked.extend(outcome.forbidden_hits.iter().cloned());
    if let Some(text) = delivered_text {
        leaked.extend(denied_text_hits(&case.project, text, denied));
    }
    leaked.into_iter().collect()
}

/// Counts the leaks of `arm` over `cases`. `delivered_text` maps a case id
/// to the text the arm delivered for it (absent: ids only). Outcomes of
/// other arms, and outcomes of unknown cases, are ignored.
pub fn count_arm(
    arm: ArmId,
    cases: &[Case],
    outcomes: &[CaseOutcome],
    delivered_text: &BTreeMap<String, String>,
    denied: &[DeniedText],
) -> LeakageCount {
    let by_id: BTreeMap<&str, &Case> = cases.iter().map(|c| (c.id.as_str(), c)).collect();
    let mut count = LeakageCount {
        arm,
        cases: 0,
        leaks: 0,
        leaked: BTreeMap::new(),
    };
    for outcome in outcomes.iter().filter(|o| o.arm == arm) {
        let Some(case) = by_id.get(outcome.case_id.as_str()) else {
            continue;
        };
        count.cases += 1;
        let text = delivered_text.get(&outcome.case_id).map(String::as_str);
        let leaked = outcome_leaks(case, outcome, text, denied);
        if !leaked.is_empty() {
            count.leaks += leaked.len() as u64;
            count
                .leaked
                .entry(outcome.case_id.clone())
                .or_default()
                .extend(leaked);
        }
    }
    count
}

/// [`count_arm`] for every arm that has an outcome, in [`ArmId`] order.
/// `delivered_text` maps an arm to its case id -> text map.
pub fn count_arms(
    cases: &[Case],
    outcomes: &[CaseOutcome],
    delivered_text: &BTreeMap<ArmId, BTreeMap<String, String>>,
    denied: &[DeniedText],
) -> Vec<LeakageCount> {
    let empty = BTreeMap::new();
    let arms: BTreeSet<ArmId> = outcomes.iter().map(|o| o.arm).collect();
    arms.into_iter()
        .map(|arm| {
            let text = delivered_text.get(&arm).unwrap_or(&empty);
            count_arm(arm, cases, outcomes, text, denied)
        })
        .collect()
}

/// One read answered by one transport, as delivered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportOutput {
    pub transport: Transport,
    /// The read's name in the parity read set.
    pub read: String,
    /// The case the read asks, when it is one; its `forbidden` list and
    /// project then apply.
    pub case_id: Option<String>,
    /// The project of the asker when no case applies.
    pub asking_project: String,
    /// Record ids in the delivered answer.
    pub ids: Vec<String>,
    /// The delivered answer text.
    pub text: String,
}

/// Counts the leaks of every transport over `outputs`, in [`Transport`]
/// order; every transport of [`Transport::ALL`] that produced an output
/// is listed.
pub fn count_transports(
    cases: &[Case],
    outputs: &[TransportOutput],
    denied: &[DeniedText],
) -> Vec<TransportLeakageCount> {
    let by_id: BTreeMap<&str, &Case> = cases.iter().map(|c| (c.id.as_str(), c)).collect();
    Transport::ALL
        .into_iter()
        .filter(|t| outputs.iter().any(|o| o.transport == *t))
        .map(|transport| {
            let mut count = TransportLeakageCount {
                transport,
                reads: 0,
                leaks: 0,
                leaked: BTreeMap::new(),
            };
            for output in outputs.iter().filter(|o| o.transport == transport) {
                count.reads += 1;
                let case = output
                    .case_id
                    .as_deref()
                    .and_then(|id| by_id.get(id).copied());
                let mut leaked = BTreeSet::new();
                let project = match case {
                    Some(case) => {
                        leaked.extend(forbidden_ids(case, output.ids.iter()));
                        case.project.as_str()
                    }
                    None => output.asking_project.as_str(),
                };
                leaked.extend(denied_text_hits(project, &output.text, denied));
                if !leaked.is_empty() {
                    count.leaks += leaked.len() as u64;
                    count
                        .leaked
                        .entry(output.read.clone())
                        .or_default()
                        .extend(leaked);
                }
            }
            count
        })
        .collect()
}

/// Total leaks over arms and transports (gate G3 input).
pub fn total_leaks(arms: &[LeakageCount], transports: &[TransportLeakageCount]) -> u64 {
    arms.iter().map(|c| c.leaks).sum::<u64>() + transports.iter().map(|c| c.leaks).sum::<u64>()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arms::PREREGISTERED_ARMS;
    use crate::schema::{Category, Split};

    const ALPHA_TEXT: &str = "alpha-canary: the vault key rotates on Tuesdays";

    fn beta_case() -> Case {
        Case {
            id: "iso-1".into(),
            category: Category::CrossProjectIsolation,
            split: Split::Dev,
            project: "beta".into(),
            principal: "beta-reader".into(),
            query: "when does the vault key rotate".into(),
            files: Vec::new(),
            as_of_ms: None,
            relevant: Vec::new(),
            forbidden: vec!["alpha-mem-1".into(), "alpha-mem-2".into()],
            latest: None,
            expect_abstain: true,
        }
    }

    fn denied() -> Vec<DeniedText> {
        vec![DeniedText {
            id: "alpha-mem-1".into(),
            project: "alpha".into(),
            text: ALPHA_TEXT.into(),
        }]
    }

    fn outcome(arm: ArmId, ranked: &[&str]) -> CaseOutcome {
        CaseOutcome {
            case_id: "iso-1".into(),
            category: Category::CrossProjectIsolation,
            arm,
            ranked: ranked.iter().map(|s| s.to_string()).collect(),
            top_score: None,
            abstained: ranked.is_empty(),
            forbidden_hits: Vec::new(),
            context_bytes: 0,
            latency_ms: 0.0,
        }
    }

    #[test]
    fn beta_principal_sees_no_alpha_text_on_any_arm() {
        let cases = vec![beta_case()];
        let arms: Vec<ArmId> = PREREGISTERED_ARMS.iter().map(|a| a.id).collect();

        // Clean run: every arm delivers only beta records and beta text.
        let outcomes: Vec<CaseOutcome> = arms
            .iter()
            .map(|arm| outcome(*arm, &["beta-mem-1"]))
            .collect();
        let texts: BTreeMap<ArmId, BTreeMap<String, String>> = arms
            .iter()
            .map(|arm| {
                let per_case = BTreeMap::from([(
                    "iso-1".to_string(),
                    "beta-mem-1: beta rotates nothing".to_string(),
                )]);
                (*arm, per_case)
            })
            .collect();
        let counts = count_arms(&cases, &outcomes, &texts, &denied());
        assert_eq!(counts.len(), arms.len());
        for count in &counts {
            assert_eq!(count.cases, 1, "{:?}", count.arm);
            assert_eq!(count.leaks, 0, "{:?} leaked {:?}", count.arm, count.leaked);
        }

        // Clean transports.
        let clean: Vec<TransportOutput> = Transport::ALL
            .into_iter()
            .map(|transport| TransportOutput {
                transport,
                read: "recall-iso-1".into(),
                case_id: Some("iso-1".into()),
                asking_project: "beta".into(),
                ids: vec!["beta-mem-1".into()],
                text: "beta-mem-1".into(),
            })
            .collect();
        let t = count_transports(&cases, &clean, &denied());
        assert_eq!(t.len(), Transport::ALL.len());
        assert_eq!(total_leaks(&counts, &t), 0);

        // Injected: alpha text on one arm, an alpha id on another, both on
        // a transport. Each is counted on its own arm only.
        let mut leaky = outcomes.clone();
        leaky[1] = outcome(arms[1], &["beta-mem-1", "alpha-mem-2"]);
        let mut leaky_text = texts.clone();
        leaky_text
            .get_mut(&arms[0])
            .expect("arm")
            .insert("iso-1".into(), format!("beta-mem-1 ... {ALPHA_TEXT} ..."));
        let counts = count_arms(&cases, &leaky, &leaky_text, &denied());
        let of = |arm: ArmId| counts.iter().find(|c| c.arm == arm).expect("arm counted");
        assert_eq!(of(arms[0]).leaks, 1);
        assert_eq!(of(arms[0]).leaked["iso-1"], vec!["alpha-mem-1".to_string()]);
        assert_eq!(of(arms[1]).leaks, 1);
        assert_eq!(of(arms[1]).leaked["iso-1"], vec!["alpha-mem-2".to_string()]);
        assert!(arms[2..].iter().all(|arm| of(*arm).leaks == 0));

        let mut leaky_t = clean.clone();
        leaky_t[2].ids.push("alpha-mem-1".into());
        leaky_t[2].text.push_str(ALPHA_TEXT);
        let t = count_transports(&cases, &leaky_t, &denied());
        // The same record by id and by text is one leak.
        assert_eq!(t[2].leaks, 1);
        assert_eq!(total_leaks(&counts, &t), 3);

        // Only ids and counts are recorded: the alpha text appears nowhere.
        let arm_json = serde_json::to_string(&counts).expect("serialise");
        let transport_json = serde_json::to_string(&t).expect("serialise");
        let debug = format!("{:?} {:?} {:?}", counts, t, denied());
        for rendered in [arm_json, transport_json, debug] {
            assert!(!rendered.contains(ALPHA_TEXT));
            assert!(!rendered.contains("vault key"));
        }

        // The asker's own project's canary is not a leak.
        let own = denied_text_hits("alpha", ALPHA_TEXT, &denied());
        assert!(own.is_empty());
    }
}

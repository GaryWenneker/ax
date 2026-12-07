//! The quality report of a dataset build (P07 decision 9, step H).
//!
//! Per build, stored in the build summary (`builds.summary_json`) and
//! returned by the build:
//!
//! - candidates, accepted and rejected counts, and the reject reasons
//!   (`ValidationOutcome::reject_counts` of both generator seeds);
//! - the cap (`maxReflectionsPerBuild`) and how many it cut;
//! - item counts per category and partition;
//! - evidence coverage: items with full lineage (evidence ids, a content
//!   hash per id and at least one source revision) over all items;
//! - the abstention and contradiction share, and the duplicate-question
//!   rate (items whose normalised question another item also asks);
//! - the leakage group count and the largest group (a very common source
//!   can make one giant group, a P07-R03 limitation, so it is reported);
//! - the leakage check result (ids only);
//! - per-step timing and sizes;
//! - `may_transfer`, always false.
//!
//! Ratios are integer counts with a per-mille value, so the report has no
//! floating point. The report never holds a question, an answer or any
//! statement text.

use std::collections::{BTreeMap, HashMap};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::canonical::identity_form;
use crate::dataset::leakage::LeakageReport;
use crate::reflection::model::{AnswerKind, Partition, Reflection};
use crate::reflection::validate::RejectReason;

/// Version of the [`QualityReport`] document.
pub const REPORT_SCHEMA_VERSION: u32 = 1;

/// `count` out of `total`, with `count * 1000 / total` (0 when there is
/// nothing to count).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ratio {
    pub count: u64,
    pub total: u64,
    pub per_mille: u64,
}

impl Ratio {
    pub fn new(count: u64, total: u64) -> Self {
        let per_mille = if total == 0 {
            0
        } else {
            count.saturating_mul(1000) / total
        };
        Self {
            count,
            total,
            per_mille,
        }
    }
}

/// One step of a build: how long it took, how much went in and came out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepReport {
    pub step: String,
    pub millis: u64,
    pub input: u64,
    pub output: u64,
}

impl StepReport {
    /// The step `name` started at `started`, ending now.
    pub fn since(name: &str, started: Instant, input: u64, output: u64) -> Self {
        Self {
            step: name.to_string(),
            millis: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            input,
            output,
        }
    }
}

/// The quality report (decision 9). Counts and ids only.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QualityReport {
    pub schema_version: u32,
    /// Knowledge records in the view.
    pub records: u64,
    /// Candidates the generator made under the build seed.
    pub candidates: u64,
    /// Candidates the generator made under the held-out seed.
    pub candidates_held_out_seed: u64,
    /// Distinct reflection ids accepted under either seed.
    pub accepted: u64,
    /// Rejections under either seed.
    pub rejected: u64,
    /// Rejections per reason name.
    pub reject_reasons: BTreeMap<String, u64>,
    /// Accepted ids cut by `max_reflections_per_build` (the highest ids go).
    pub capped: u64,
    pub max_reflections_per_build: u64,
    /// Accepted ids left out because their group's partition takes the
    /// other seed's variant (held-out items come from the held-out seed,
    /// the others from the build seed).
    pub dropped_other_seed: u64,
    /// Items in the dataset.
    pub items: u64,
    /// `{category: {partition: n}}`.
    pub counts: BTreeMap<String, BTreeMap<String, u64>>,
    pub by_partition: BTreeMap<String, u64>,
    pub by_category: BTreeMap<String, u64>,
    pub evidence_coverage: Ratio,
    pub abstention_share: Ratio,
    pub contradiction_share: Ratio,
    pub duplicate_questions: Ratio,
    /// Leakage groups among the items.
    pub groups: u64,
    /// Items in the largest group.
    pub largest_group: u64,
    pub leakage_ok: bool,
    pub leakage: LeakageReport,
    pub steps: Vec<StepReport>,
    /// Always false: datasets never leave the machine.
    pub may_transfer: bool,
}

/// What [`quality_report`] is computed from.
#[derive(Debug, Clone, Copy)]
pub struct ReportInputs<'a> {
    pub records: u64,
    pub candidates: u64,
    pub candidates_held_out_seed: u64,
    pub accepted: u64,
    pub reject_counts: &'a BTreeMap<RejectReason, u64>,
    pub capped: u64,
    pub max_reflections_per_build: u64,
    pub dropped_other_seed: u64,
    pub split: &'a BTreeMap<Partition, Vec<Reflection>>,
    pub leakage: &'a LeakageReport,
}

/// Whether `reflection` carries full lineage: evidence ids, a non-empty
/// content hash per id, and at least one source revision.
pub fn has_full_lineage(reflection: &Reflection) -> bool {
    !reflection.evidence_ids.is_empty()
        && reflection.evidence_ids.len() == reflection.evidence_content_hashes.len()
        && reflection
            .evidence_content_hashes
            .iter()
            .all(|hash| !hash.is_empty())
        && !reflection.source_revisions.is_empty()
}

/// The quality report of a split. Pure; `steps` is filled in by the build.
pub fn quality_report(inputs: ReportInputs<'_>) -> QualityReport {
    let mut report = QualityReport {
        schema_version: REPORT_SCHEMA_VERSION,
        records: inputs.records,
        candidates: inputs.candidates,
        candidates_held_out_seed: inputs.candidates_held_out_seed,
        accepted: inputs.accepted,
        capped: inputs.capped,
        max_reflections_per_build: inputs.max_reflections_per_build,
        dropped_other_seed: inputs.dropped_other_seed,
        leakage_ok: inputs.leakage.ok(),
        leakage: inputs.leakage.clone(),
        may_transfer: false,
        ..QualityReport::default()
    };
    for (reason, count) in inputs.reject_counts {
        report.rejected += count;
        *report
            .reject_reasons
            .entry(reason.as_str().to_string())
            .or_insert(0) += count;
    }

    let mut items: u64 = 0;
    let mut full_lineage: u64 = 0;
    let mut abstain: u64 = 0;
    let mut contradiction: u64 = 0;
    let mut questions: HashMap<String, u64> = HashMap::new();
    let mut groups: HashMap<&str, u64> = HashMap::new();
    for (partition, list) in inputs.split {
        for reflection in list {
            items += 1;
            *report
                .counts
                .entry(reflection.category.as_str().to_string())
                .or_default()
                .entry(partition.as_str().to_string())
                .or_insert(0) += 1;
            *report
                .by_partition
                .entry(partition.as_str().to_string())
                .or_insert(0) += 1;
            *report
                .by_category
                .entry(reflection.category.as_str().to_string())
                .or_insert(0) += 1;
            if has_full_lineage(reflection) {
                full_lineage += 1;
            }
            match reflection.answer_kind {
                AnswerKind::Abstain => abstain += 1,
                AnswerKind::Contradiction => contradiction += 1,
                AnswerKind::Answer => {}
            }
            if let Some(question) = reflection.question.as_deref() {
                *questions.entry(identity_form(question)).or_insert(0) += 1;
            }
            *groups
                .entry(reflection.group_id.as_deref().unwrap_or(""))
                .or_insert(0) += 1;
        }
    }
    let duplicated: u64 = questions.values().filter(|n| **n > 1).sum();
    report.items = items;
    report.evidence_coverage = Ratio::new(full_lineage, items);
    report.abstention_share = Ratio::new(abstain, items);
    report.contradiction_share = Ratio::new(contradiction, items);
    report.duplicate_questions = Ratio::new(duplicated, items);
    report.groups = groups.len() as u64;
    report.largest_group = groups.values().copied().max().unwrap_or(0);
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reflection::model::tests::sample;
    use crate::reflection::model::ReflectionCategory;

    #[test]
    fn counts_shares_and_groups_without_text() {
        let mut one = sample("First question?");
        one.group_id = Some("grp_a".into());
        let mut two = sample("Second question?");
        two.group_id = Some("grp_a".into());
        let mut three = sample("first   QUESTION?");
        three.group_id = Some("grp_b".into());
        three.category = ReflectionCategory::Abstention;
        three.answer_kind = AnswerKind::Abstain;
        let mut split = BTreeMap::new();
        split.insert(Partition::Train, vec![one, two]);
        split.insert(Partition::Test, vec![three]);
        let mut rejects = BTreeMap::new();
        rejects.insert(RejectReason::UnsupportedAnswer, 2);
        rejects.insert(RejectReason::SecretDetected, 1);
        let leakage = LeakageReport::default();
        let report = quality_report(ReportInputs {
            records: 4,
            candidates: 9,
            candidates_held_out_seed: 9,
            accepted: 3,
            reject_counts: &rejects,
            capped: 0,
            max_reflections_per_build: 10,
            dropped_other_seed: 1,
            split: &split,
            leakage: &leakage,
        });
        assert_eq!(report.items, 3);
        assert_eq!(report.rejected, 3);
        assert_eq!(report.reject_reasons.get("unsupported_answer"), Some(&2));
        assert_eq!(report.by_partition.get("train"), Some(&2));
        assert_eq!(
            report
                .counts
                .get("abstention")
                .and_then(|p| p.get("test"))
                .copied(),
            Some(1)
        );
        assert_eq!(report.abstention_share, Ratio::new(1, 3));
        assert_eq!(report.abstention_share.per_mille, 333);
        assert_eq!(report.contradiction_share.count, 0);
        // "First question?" and "first QUESTION?" are the same question.
        assert_eq!(report.duplicate_questions.count, 2);
        assert_eq!(report.evidence_coverage, Ratio::new(3, 3));
        assert_eq!(report.groups, 2);
        assert_eq!(report.largest_group, 2);
        assert!(report.leakage_ok);
        assert!(!report.may_transfer);
        let json = serde_json::to_string(&report).expect("json");
        assert!(!json.contains("question?"), "{json}");
        assert!(!json.contains("separate from"), "{json}");
    }

    #[test]
    fn an_empty_split_has_zero_ratios() {
        let rejects = BTreeMap::new();
        let split = BTreeMap::new();
        let leakage = LeakageReport::default();
        let report = quality_report(ReportInputs {
            records: 0,
            candidates: 0,
            candidates_held_out_seed: 0,
            accepted: 0,
            reject_counts: &rejects,
            capped: 0,
            max_reflections_per_build: 1,
            dropped_other_seed: 0,
            split: &split,
            leakage: &leakage,
        });
        assert_eq!(report.items, 0);
        assert_eq!(report.evidence_coverage, Ratio::default());
        assert_eq!(report.largest_group, 0);
    }
}

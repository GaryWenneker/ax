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
//!   hash per id and at least one source revision) over all items. An
//!   unknown-subject abstention cites nothing by design (P07-C01-B F16): its
//!   lineage is complete and empty, so it counts as covered, and it is also
//!   counted in `evidence_free` so a reviewer sees how many there are;
//! - evaluation-only items (`evaluation_only`, overall and per slice,
//!   P07-C01-F02): items that cite no evidence and so are placed only in
//!   `test` or `held_out` ([`super::partition::is_evaluation_only`]);
//! - the same figures per category, per partition and per (category,
//!   partition) cell (plan decision 9, P07-C01-B F11): items, evidence
//!   coverage, evidence-free items, abstention and contradiction share,
//!   duplicate-question rate, and shares (a category's share of a
//!   partition, a partition's share of a category, a category's share of
//!   all items);
//! - reject reasons per category and per generator-seed pool
//!   ([`RejectionTally`]): rejected candidates have no partition yet, so the
//!   build-seed pool (`train_validation_test`) and the held-out-seed pool
//!   (`held_out`) stand for the partitions they would have entered;
//! - restricted rejections are aggregated (P07-C01-B F21): the reasons
//!   `owner_only_access` and `classification_too_high` are reported together
//!   as [`RESTRICTED_REASON`], never apart, so the report never shows how
//!   many owner-only records a project has. The generator does not cite
//!   owner-only or above-Internal records in most categories, but a
//!   temporal item names the superseded record of a supersession pair
//!   whatever its access or classification, and the validator rejects such
//!   an item; so the bucket is not always empty in a normal build
//!   (P07-C01-F09). Only the aggregated count is reported;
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
use crate::dataset::partition::is_evaluation_only;
use crate::reflection::generate::robustness_evidence_count;
use crate::reflection::model::{AnswerKind, Partition, Reflection};
use crate::reflection::validate::{RejectReason, Rejection};

/// Version of the [`QualityReport`] document. The P07-C01-B fields are
/// additive and default to empty when an older summary is read.
pub const REPORT_SCHEMA_VERSION: u32 = 1;

/// The reported name of every access or classification rejection
/// (`owner_only_access`, `classification_too_high`), see [`reported_reason`].
pub const RESTRICTED_REASON: &str = "restricted";
/// The rejection pool of the build seed: candidates for train, validation
/// and test.
pub const BUILD_SEED_POOL: &str = "train_validation_test";
/// The rejection pool of the held-out seed: candidates for held-out.
pub const HELD_OUT_SEED_POOL: &str = "held_out";

/// The name a reject reason is reported under: [`RESTRICTED_REASON`] for
/// `owner_only_access` and `classification_too_high` (F21: a non-owner
/// reader must not learn how many owner-only records exist), its own name
/// otherwise.
pub fn reported_reason(reason: RejectReason) -> &'static str {
    match reason {
        RejectReason::OwnerOnlyAccess | RejectReason::ClassificationTooHigh => RESTRICTED_REASON,
        other => other.as_str(),
    }
}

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

/// The figures of one slice of the items: one category, one partition, or
/// one (category, partition) cell. Counts only.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SliceReport {
    pub items: u64,
    pub evidence_coverage: Ratio,
    /// Unknown-subject abstentions: items that cite no evidence by design.
    pub evidence_free: u64,
    /// Evaluation-only items (no evidence; `test` or `held_out` only).
    #[serde(default)]
    pub evaluation_only: u64,
    pub abstention_share: Ratio,
    pub contradiction_share: Ratio,
    /// Items whose normalised question another item of the same slice also
    /// asks.
    pub duplicate_questions: Ratio,
    /// For a partition: each category's share of the partition's items. For
    /// a category: each partition's share of the category's items. Empty
    /// for a cell.
    #[serde(default)]
    pub shares: BTreeMap<String, Ratio>,
    /// For a category: rejections per reason name (restricted reasons
    /// aggregated), from [`QualityReport::add_rejections`]. Empty otherwise.
    #[serde(default)]
    pub reject_reasons: BTreeMap<String, u64>,
}

/// Rejections per category, generator-seed pool and reported reason name
/// (`{category: {pool: {reason: n}}}`). Taken from the validation outcomes
/// before they are consumed, then added to the report with
/// [`QualityReport::add_rejections`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RejectionTally(pub BTreeMap<String, BTreeMap<String, BTreeMap<String, u64>>>);

impl RejectionTally {
    /// The tally of the build-seed and held-out-seed rejections.
    pub fn new<'r>(
        build_seed: impl IntoIterator<Item = &'r Rejection>,
        held_out_seed: impl IntoIterator<Item = &'r Rejection>,
    ) -> Self {
        let mut tally = Self::default();
        for (pool, rejections) in [
            (BUILD_SEED_POOL, build_seed.into_iter().collect::<Vec<_>>()),
            (HELD_OUT_SEED_POOL, held_out_seed.into_iter().collect()),
        ] {
            for rejection in rejections {
                tally.add(
                    rejection.reflection.category.as_str(),
                    pool,
                    rejection.reason,
                    1,
                );
            }
        }
        tally
    }

    /// Count `count` rejections of `category` in `pool` for `reason`.
    pub fn add(&mut self, category: &str, pool: &str, reason: RejectReason, count: u64) {
        *self
            .0
            .entry(category.to_string())
            .or_default()
            .entry(pool.to_string())
            .or_default()
            .entry(reported_reason(reason).to_string())
            .or_insert(0) += count;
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
    /// Rejections per reported reason name ([`reported_reason`]: the
    /// restricted reasons are aggregated).
    pub reject_reasons: BTreeMap<String, u64>,
    /// Rejections per category, seed pool and reported reason name, from
    /// [`QualityReport::add_rejections`].
    #[serde(default)]
    pub reject_reasons_by_category: BTreeMap<String, BTreeMap<String, BTreeMap<String, u64>>>,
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
    /// Unknown-subject abstentions: items that cite no evidence by design.
    #[serde(default)]
    pub evidence_free: u64,
    /// Evaluation-only items (P07-C01-F02): no evidence, so placed only in
    /// `test` or `held_out`. `per_partition` gives them per partition.
    #[serde(default)]
    pub evaluation_only: u64,
    pub abstention_share: Ratio,
    pub contradiction_share: Ratio,
    pub duplicate_questions: Ratio,
    /// Per category, with each partition's share of the category and the
    /// category's reject reasons.
    #[serde(default)]
    pub per_category: BTreeMap<String, SliceReport>,
    /// Per partition, with each category's share of the partition.
    #[serde(default)]
    pub per_partition: BTreeMap<String, SliceReport>,
    /// Per category, then partition.
    #[serde(default)]
    pub per_cell: BTreeMap<String, BTreeMap<String, SliceReport>>,
    /// Each category's share of all items.
    #[serde(default)]
    pub category_share: BTreeMap<String, Ratio>,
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

/// Whether `reflection` is an unknown-subject abstention: its category's
/// fixed answers take no evidence id, and it cites none.
pub fn is_evidence_free(reflection: &Reflection) -> bool {
    robustness_evidence_count(reflection.category) == Some(0)
        && reflection.answer_kind == AnswerKind::Abstain
        && reflection.evidence_ids.is_empty()
        && reflection.evidence_content_hashes.is_empty()
}

/// Whether `reflection` carries full lineage: evidence ids, a non-empty
/// content hash per id, and at least one source revision; or, for an
/// unknown-subject abstention ([`is_evidence_free`]), no evidence at all
/// (its lineage is complete and empty).
pub fn has_full_lineage(reflection: &Reflection) -> bool {
    if is_evidence_free(reflection) {
        return true;
    }
    !reflection.evidence_ids.is_empty()
        && reflection.evidence_ids.len() == reflection.evidence_content_hashes.len()
        && reflection
            .evidence_content_hashes
            .iter()
            .all(|hash| !hash.is_empty())
        && !reflection.source_revisions.is_empty()
}

/// Running counts of one slice.
#[derive(Default)]
struct SliceCounts {
    items: u64,
    full_lineage: u64,
    evidence_free: u64,
    evaluation_only: u64,
    abstain: u64,
    contradiction: u64,
    questions: HashMap<String, u64>,
}

impl SliceCounts {
    fn add(&mut self, reflection: &Reflection) {
        self.items += 1;
        if has_full_lineage(reflection) {
            self.full_lineage += 1;
        }
        if is_evidence_free(reflection) {
            self.evidence_free += 1;
        }
        if is_evaluation_only(reflection) {
            self.evaluation_only += 1;
        }
        match reflection.answer_kind {
            AnswerKind::Abstain => self.abstain += 1,
            AnswerKind::Contradiction => self.contradiction += 1,
            AnswerKind::Answer => {}
        }
        if let Some(question) = reflection.question.as_deref() {
            *self.questions.entry(identity_form(question)).or_insert(0) += 1;
        }
    }

    fn report(&self) -> SliceReport {
        let duplicated: u64 = self.questions.values().filter(|n| **n > 1).sum();
        SliceReport {
            items: self.items,
            evidence_coverage: Ratio::new(self.full_lineage, self.items),
            evidence_free: self.evidence_free,
            evaluation_only: self.evaluation_only,
            abstention_share: Ratio::new(self.abstain, self.items),
            contradiction_share: Ratio::new(self.contradiction, self.items),
            duplicate_questions: Ratio::new(duplicated, self.items),
            shares: BTreeMap::new(),
            reject_reasons: BTreeMap::new(),
        }
    }
}

impl QualityReport {
    /// Add per-category rejections (F11): `reject_reasons_by_category`, and
    /// each category's `reject_reasons` in `per_category` (a category with
    /// rejections but no items gets an entry with zero items).
    pub fn add_rejections(&mut self, tally: RejectionTally) {
        for (category, pools) in tally.0 {
            let slice = self.per_category.entry(category.clone()).or_default();
            for reasons in pools.values() {
                for (reason, count) in reasons {
                    *slice.reject_reasons.entry(reason.clone()).or_insert(0) += count;
                }
            }
            let entry = self.reject_reasons_by_category.entry(category).or_default();
            for (pool, reasons) in pools {
                let pool_entry = entry.entry(pool).or_default();
                for (reason, count) in reasons {
                    *pool_entry.entry(reason).or_insert(0) += count;
                }
            }
        }
    }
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
            .entry(reported_reason(*reason).to_string())
            .or_insert(0) += count;
    }

    let mut all = SliceCounts::default();
    let mut by_category: BTreeMap<&'static str, SliceCounts> = BTreeMap::new();
    let mut by_partition: BTreeMap<&'static str, SliceCounts> = BTreeMap::new();
    let mut by_cell: BTreeMap<(&'static str, &'static str), SliceCounts> = BTreeMap::new();
    let mut groups: HashMap<&str, u64> = HashMap::new();
    for (partition, list) in inputs.split {
        for reflection in list {
            let category = reflection.category.as_str();
            all.add(reflection);
            by_category.entry(category).or_default().add(reflection);
            by_partition
                .entry(partition.as_str())
                .or_default()
                .add(reflection);
            by_cell
                .entry((category, partition.as_str()))
                .or_default()
                .add(reflection);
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
            *groups
                .entry(reflection.group_id.as_deref().unwrap_or(""))
                .or_insert(0) += 1;
        }
    }
    let totals = all.report();
    report.items = totals.items;
    report.evidence_coverage = totals.evidence_coverage;
    report.evidence_free = totals.evidence_free;
    report.evaluation_only = totals.evaluation_only;
    report.abstention_share = totals.abstention_share;
    report.contradiction_share = totals.contradiction_share;
    report.duplicate_questions = totals.duplicate_questions;
    for ((category, partition), counts) in &by_cell {
        report
            .per_cell
            .entry(category.to_string())
            .or_default()
            .insert(partition.to_string(), counts.report());
    }
    for (category, counts) in &by_category {
        let mut slice = counts.report();
        for ((cell_category, partition), cell) in &by_cell {
            if cell_category == category {
                slice
                    .shares
                    .insert(partition.to_string(), Ratio::new(cell.items, counts.items));
            }
        }
        report
            .category_share
            .insert(category.to_string(), Ratio::new(counts.items, totals.items));
        report.per_category.insert(category.to_string(), slice);
    }
    for (partition, counts) in &by_partition {
        let mut slice = counts.report();
        for ((category, cell_partition), cell) in &by_cell {
            if cell_partition == partition {
                slice
                    .shares
                    .insert(category.to_string(), Ratio::new(cell.items, counts.items));
            }
        }
        report.per_partition.insert(partition.to_string(), slice);
    }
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
    fn reports_per_category_partition_and_cell() {
        let mut one = sample("First question?");
        one.group_id = Some("grp_a".into());
        let mut two = sample("Second question?");
        two.group_id = Some("grp_b".into());
        let mut three = sample("Third question?");
        three.group_id = Some("grp_c".into());
        three.category = ReflectionCategory::Abstention;
        three.answer_kind = AnswerKind::Abstain;
        // An unknown-subject abstention: no evidence by design.
        let mut four = sample("Fourth question?");
        four.group_id = Some("grp_d".into());
        four.category = ReflectionCategory::InsufficientInformation;
        four.answer_kind = AnswerKind::Abstain;
        four.evidence_ids.clear();
        four.evidence_content_hashes.clear();
        four.source_revisions.clear();
        // An item without full lineage.
        let mut five = sample("Fifth question?");
        five.group_id = Some("grp_e".into());
        five.source_revisions.clear();
        let mut split = BTreeMap::new();
        split.insert(Partition::Train, vec![one, two, three]);
        split.insert(Partition::HeldOut, vec![four, five]);
        let rejects = BTreeMap::new();
        let leakage = LeakageReport::default();
        let report = quality_report(ReportInputs {
            records: 2,
            candidates: 5,
            candidates_held_out_seed: 5,
            accepted: 5,
            reject_counts: &rejects,
            capped: 0,
            max_reflections_per_build: 10,
            dropped_other_seed: 0,
            split: &split,
            leakage: &leakage,
        });
        assert_eq!(report.items, 5);
        assert_eq!(report.evidence_free, 1);
        assert_eq!(report.evidence_coverage, Ratio::new(4, 5));
        assert_eq!(report.abstention_share, Ratio::new(2, 5));

        let train = &report.per_partition["train"];
        assert_eq!(train.items, 3);
        assert_eq!(train.evidence_coverage, Ratio::new(3, 3));
        assert_eq!(train.shares["multi_hop"], Ratio::new(2, 3));
        assert_eq!(train.shares["abstention"], Ratio::new(1, 3));
        let held = &report.per_partition["held_out"];
        assert_eq!(held.items, 2);
        assert_eq!(held.evidence_free, 1);
        assert_eq!(held.evaluation_only, 1);
        assert_eq!(train.evaluation_only, 0);
        assert_eq!(report.evaluation_only, 1);
        assert_eq!(held.evidence_coverage, Ratio::new(1, 2));
        assert_eq!(held.abstention_share, Ratio::new(1, 2));

        let multi_hop = &report.per_category["multi_hop"];
        assert_eq!(multi_hop.items, 3);
        assert_eq!(multi_hop.shares["train"], Ratio::new(2, 3));
        assert_eq!(multi_hop.shares["held_out"], Ratio::new(1, 3));
        assert_eq!(multi_hop.evidence_coverage, Ratio::new(2, 3));
        assert_eq!(report.category_share["multi_hop"], Ratio::new(3, 5));
        assert_eq!(
            report.per_category["insufficient_information"].evidence_free,
            1
        );

        let cell = &report.per_cell["multi_hop"]["held_out"];
        assert_eq!(cell.items, 1);
        assert_eq!(cell.evidence_coverage, Ratio::new(0, 1));
        assert!(cell.shares.is_empty());
        assert_eq!(report.per_cell["multi_hop"]["train"].items, 2);
        let json = serde_json::to_string(&report).expect("json");
        assert!(!json.contains("question?"), "{json}");
    }

    #[test]
    fn restricted_rejections_are_aggregated_per_category_and_pool() {
        let mut rejects = BTreeMap::new();
        rejects.insert(RejectReason::OwnerOnlyAccess, 2);
        rejects.insert(RejectReason::ClassificationTooHigh, 1);
        rejects.insert(RejectReason::UnsupportedAnswer, 4);
        let split = BTreeMap::new();
        let leakage = LeakageReport::default();
        let mut report = quality_report(ReportInputs {
            records: 0,
            candidates: 7,
            candidates_held_out_seed: 0,
            accepted: 0,
            reject_counts: &rejects,
            capped: 0,
            max_reflections_per_build: 10,
            dropped_other_seed: 0,
            split: &split,
            leakage: &leakage,
        });
        assert_eq!(report.rejected, 7);
        assert_eq!(report.reject_reasons.get(RESTRICTED_REASON), Some(&3));
        assert_eq!(report.reject_reasons.get("unsupported_answer"), Some(&4));
        assert!(!report.reject_reasons.contains_key("owner_only_access"));
        assert!(!report
            .reject_reasons
            .contains_key("classification_too_high"));

        let owner_only = Rejection {
            reflection: sample("Private question?"),
            reason: RejectReason::OwnerOnlyAccess,
        };
        let unsupported = Rejection {
            reflection: sample("Unsupported question?"),
            reason: RejectReason::UnsupportedAnswer,
        };
        let classified = Rejection {
            reflection: sample("Classified question?"),
            reason: RejectReason::ClassificationTooHigh,
        };
        let build = [owner_only, unsupported];
        let held = [classified];
        let tally = RejectionTally::new(&build, &held);
        report.add_rejections(tally);
        let pools = &report.reject_reasons_by_category["multi_hop"];
        assert_eq!(pools[BUILD_SEED_POOL][RESTRICTED_REASON], 1);
        assert_eq!(pools[BUILD_SEED_POOL]["unsupported_answer"], 1);
        assert_eq!(pools[HELD_OUT_SEED_POOL][RESTRICTED_REASON], 1);
        let slice = &report.per_category["multi_hop"];
        assert_eq!(slice.items, 0);
        assert_eq!(slice.reject_reasons[RESTRICTED_REASON], 2);
        let json = serde_json::to_string(&report).expect("json");
        assert!(!json.contains("owner_only_access"), "{json}");
        assert!(!json.contains("classification_too_high"), "{json}");
        assert!(!json.contains("question?"), "{json}");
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

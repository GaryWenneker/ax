//! The leakage check (spec §5.2, P07 decision 6, step G).
//!
//! [`check`] reruns the grouping ([`super::partition::group_ids`]) on a
//! finished split and reports:
//!
//! - every group whose members sit in more than one partition;
//! - among those, every group that joins the held-out set with train or
//!   validation (held-out isolation);
//! - every normalised question (identity form) that appears in two
//!   partitions;
//! - every reflection id listed more than once;
//! - every reflection whose recorded `group_id` differs from the recomputed
//!   one (a split built from other inputs, or edited afterwards);
//! - every evaluation-only item
//!   ([`super::partition::is_evaluation_only`], P07-C01-F02) found in
//!   `train` or `validation`.
//!
//! A build fails unless [`LeakageReport::ok`]. The report carries ids and
//! partition names only, never question or answer text.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::canonical::identity_form;
use crate::reflection::model::{Partition, Reflection};
use crate::reflection::KnowledgeView;

use super::partition::{group_ids, is_evaluation_only};

/// A recomputed group found in more than one partition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupCrossing {
    /// The recomputed group id.
    pub group_id: String,
    /// The partitions its members are in, sorted.
    pub partitions: Vec<Partition>,
    /// Its members, sorted.
    pub reflection_ids: Vec<String>,
}

/// A normalised question found in more than one partition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DuplicateQuestion {
    /// The partitions it appears in, sorted.
    pub partitions: Vec<Partition>,
    /// The reflections that ask it, sorted.
    pub reflection_ids: Vec<String>,
}

/// A reflection whose recorded group is not the recomputed one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupIdMismatch {
    pub reflection_id: String,
    pub recorded: Option<String>,
    pub recomputed: String,
}

/// The result of [`check`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeakageReport {
    /// Reflections checked (every listed item, repeats included).
    pub reflections: u64,
    /// Recomputed groups.
    pub groups: u64,
    /// Groups in more than one partition.
    pub crossings: Vec<GroupCrossing>,
    /// Crossings that join held-out with train or validation.
    pub held_out_overlaps: Vec<GroupCrossing>,
    /// Questions in more than one partition.
    pub duplicate_questions: Vec<DuplicateQuestion>,
    /// Reflection ids listed more than once, sorted.
    pub duplicate_reflections: Vec<String>,
    /// Recorded group ids that differ from the recomputed ones.
    pub group_id_mismatches: Vec<GroupIdMismatch>,
    /// Evaluation-only items (no evidence) in `train` or `validation`,
    /// sorted (P07-C01-F02).
    #[serde(default)]
    pub evaluation_only_in_training: Vec<String>,
}

impl LeakageReport {
    /// Whether the split is free of leakage: no crossing, no held-out
    /// overlap, no duplicate question or reflection, every recorded group
    /// id recomputes, and no evaluation-only item is in a training
    /// partition.
    pub fn ok(&self) -> bool {
        self.crossings.is_empty()
            && self.held_out_overlaps.is_empty()
            && self.duplicate_questions.is_empty()
            && self.duplicate_reflections.is_empty()
            && self.group_id_mismatches.is_empty()
            && self.evaluation_only_in_training.is_empty()
    }
}

type Spread<'a> = (BTreeSet<Partition>, BTreeSet<&'a str>);

/// Check the finished split `partitions` against `view`. Pure; linear in
/// the reflections and the view, up to sorting.
pub fn check(
    partitions: &BTreeMap<Partition, Vec<Reflection>>,
    view: &KnowledgeView,
) -> LeakageReport {
    let entries: Vec<(Partition, &Reflection)> = partitions
        .iter()
        .flat_map(|(partition, list)| list.iter().map(move |reflection| (*partition, reflection)))
        .collect();
    let refs: Vec<&Reflection> = entries.iter().map(|(_, reflection)| *reflection).collect();
    let groups = group_ids(&refs, view);

    let mut report = LeakageReport {
        reflections: entries.len() as u64,
        ..LeakageReport::default()
    };
    let mut by_group: BTreeMap<&str, Spread<'_>> = BTreeMap::new();
    let mut by_question: BTreeMap<String, Spread<'_>> = BTreeMap::new();
    let mut seen: BTreeMap<&str, u64> = BTreeMap::new();
    for ((partition, reflection), group) in entries.iter().zip(groups.iter()) {
        let id = reflection.reflection_id.as_str();
        let spread = by_group.entry(group.as_str()).or_default();
        spread.0.insert(*partition);
        spread.1.insert(id);
        if let Some(question) = reflection.question.as_deref() {
            let spread = by_question.entry(identity_form(question)).or_default();
            spread.0.insert(*partition);
            spread.1.insert(id);
        }
        *seen.entry(id).or_insert(0) += 1;
        if matches!(partition, Partition::Train | Partition::Validation)
            && is_evaluation_only(reflection)
        {
            report.evaluation_only_in_training.push(id.to_string());
        }
        if reflection.group_id.as_deref() != Some(group.as_str()) {
            report.group_id_mismatches.push(GroupIdMismatch {
                reflection_id: id.to_string(),
                recorded: reflection.group_id.clone(),
                recomputed: group.clone(),
            });
        }
    }
    report.groups = by_group.len() as u64;

    for (group, (spread, members)) in &by_group {
        if spread.len() < 2 {
            continue;
        }
        let crossing = GroupCrossing {
            group_id: group.to_string(),
            partitions: spread.iter().copied().collect(),
            reflection_ids: members.iter().map(|id| id.to_string()).collect(),
        };
        if spread.contains(&Partition::HeldOut)
            && (spread.contains(&Partition::Train) || spread.contains(&Partition::Validation))
        {
            report.held_out_overlaps.push(crossing.clone());
        }
        report.crossings.push(crossing);
    }
    for (spread, members) in by_question.values() {
        if spread.len() < 2 {
            continue;
        }
        report.duplicate_questions.push(DuplicateQuestion {
            partitions: spread.iter().copied().collect(),
            reflection_ids: members.iter().map(|id| id.to_string()).collect(),
        });
    }
    // Ordered by reflection ids, not by the question text the map is keyed
    // on, so the report reveals nothing about the text through its order.
    report
        .duplicate_questions
        .sort_by(|a, b| a.reflection_ids.cmp(&b.reflection_ids));
    report.duplicate_reflections = seen
        .into_iter()
        .filter(|(_, count)| *count > 1)
        .map(|(id, _)| id.to_string())
        .collect();
    report
        .group_id_mismatches
        .sort_by(|a, b| a.reflection_id.cmp(&b.reflection_id));
    report.evaluation_only_in_training.sort();
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dataset::partition::partition_reflections;
    use crate::dataset::partition::tests::{factual, many, options, view};
    use crate::reflection::model::tests::evidence;
    use crate::reflection::model::{AnswerKind, CandidateParts, ReflectionCategory};

    #[test]
    fn a_clean_split_passes() {
        let (reflections, view) = many(40);
        let split = partition_reflections(reflections, &view, &options(20));
        let report = check(&split, &view);
        assert!(report.ok(), "{report:?}");
        assert_eq!(report.reflections, 40);
        assert_eq!(report.groups, 40);
    }

    #[test]
    fn a_forced_crossing_is_caught() {
        let a = evidence("knw_a", "blake3:a");
        let b = evidence("knw_b", "blake3:b");
        let one = factual(&a, "First?");
        let both = Reflection::candidate(CandidateParts {
            project_key: crate::reflection::model::tests::KEY,
            category: ReflectionCategory::MultiHop,
            answer_kind: AnswerKind::Answer,
            question: "Second?",
            answer: "The store is separate from ax.db",
            evidence: &[&a, &b],
            generator_revision: "templates/v1+blake3:00",
            seed: 1,
            created_at_ms: 1,
        });
        let view = view(vec![a, b], vec![], vec![]);
        // Partition properly first, then move one member across.
        let mut split = partition_reflections(vec![one, both], &view, &options(0));
        assert!(check(&split, &view).ok());
        let (from, _) = split
            .iter()
            .next()
            .map(|(partition, list)| (*partition, list.len()))
            .expect("a partition");
        let to = if from == Partition::Train {
            Partition::Test
        } else {
            Partition::Train
        };
        let moved = split.get_mut(&from).expect("from").remove(0);
        split.entry(to).or_default().push(moved);
        let report = check(&split, &view);
        assert!(!report.ok());
        assert_eq!(report.crossings.len(), 1);
        assert_eq!(report.crossings[0].reflection_ids.len(), 2);
        assert!(report.group_id_mismatches.is_empty());
    }

    #[test]
    fn a_duplicate_question_is_caught() {
        let a = evidence("knw_a", "blake3:a");
        let b = evidence("knw_b", "blake3:b");
        let view = view(vec![a.clone(), b.clone()], vec![], vec![]);
        let mut split = BTreeMap::new();
        split.insert(Partition::Train, vec![factual(&a, "Where is it?")]);
        split.insert(Partition::Validation, vec![factual(&b, "  where IS it? ")]);
        let report = check(&split, &view);
        assert!(!report.ok());
        assert_eq!(report.duplicate_questions.len(), 1);
        assert_eq!(
            report.duplicate_questions[0].partitions,
            vec![Partition::Train, Partition::Validation]
        );
        // The question joins the two into one group, which crosses too.
        assert_eq!(report.crossings.len(), 1);
        // No group id was recorded on these hand-built items.
        assert_eq!(report.group_id_mismatches.len(), 2);
    }

    #[test]
    fn held_out_stays_isolated() {
        let a = evidence("knw_a", "blake3:a");
        let mut b = evidence("knw_b", "blake3:b");
        b.source_ids = a.source_ids.clone();
        let view = view(vec![a.clone(), b.clone()], vec![], vec![]);

        let mut with_validation = BTreeMap::new();
        with_validation.insert(Partition::HeldOut, vec![factual(&a, "A?")]);
        with_validation.insert(Partition::Validation, vec![factual(&b, "B?")]);
        let report = check(&with_validation, &view);
        assert_eq!(report.held_out_overlaps.len(), 1);
        assert!(!report.ok());

        let mut with_test = BTreeMap::new();
        with_test.insert(Partition::HeldOut, vec![factual(&a, "A?")]);
        with_test.insert(Partition::Test, vec![factual(&b, "B?")]);
        let report = check(&with_test, &view);
        assert!(report.held_out_overlaps.is_empty());
        assert_eq!(report.crossings.len(), 1);
        assert!(!report.ok());

        // A real split never puts a held-out group anywhere else.
        let (reflections, view) = many(60);
        let split = partition_reflections(reflections, &view, &options(50));
        let report = check(&split, &view);
        assert!(report.ok(), "{report:?}");
        assert!(split.contains_key(&Partition::HeldOut));
    }

    #[test]
    fn an_evaluation_only_item_in_training_is_caught() {
        let free = crate::dataset::partition::tests::evidence_free("What about topic 7?");
        let view = view(vec![], vec![], vec![]);
        for partition in [Partition::Train, Partition::Validation] {
            let mut split = partition_reflections(vec![free.clone()], &view, &options(0));
            let item = split.values_mut().next().expect("a partition").remove(0);
            split.retain(|_, list| !list.is_empty());
            split.insert(partition, vec![item]);
            let report = check(&split, &view);
            assert!(!report.ok());
            assert_eq!(
                report.evaluation_only_in_training,
                vec![free.reflection_id.clone()]
            );
        }
        // Where partitioning puts it, it passes.
        let split = partition_reflections(vec![free], &view, &options(0));
        assert!(split.contains_key(&Partition::Test));
        assert!(check(&split, &view).ok());
    }

    #[test]
    fn a_repeated_reflection_is_caught() {
        let a = evidence("knw_a", "blake3:a");
        let view = view(vec![a.clone()], vec![], vec![]);
        let item = factual(&a, "A?");
        let mut split = BTreeMap::new();
        split.insert(Partition::Train, vec![item.clone()]);
        split.insert(Partition::Test, vec![item]);
        let report = check(&split, &view);
        assert_eq!(report.duplicate_reflections.len(), 1);
        assert!(!report.ok());
    }
}

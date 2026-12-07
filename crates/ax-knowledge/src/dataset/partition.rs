//! Grouped partitions (spec §5.2, P07 decision 6, step G).
//!
//! Reflections that could leak into each other's evaluation are grouped,
//! and a group lands in exactly one partition.
//!
//! - **Grouping** ([`group_ids`]): a union-find over the reflections and
//!   the keys they touch. Two reflections share a group when they are
//!   connected through any chain of:
//!   - a cited knowledge id;
//!   - a source id of a knowledge record (`source_ids`);
//!   - a near-duplicate link or a supersession link (the view's pairs and
//!     every record's `supersedes`);
//!   - the same normalised question (identity form), so no question can
//!     appear in two partitions.
//!
//!   Source and link edges are taken from every record in the view, not
//!   only the cited ones, so a chain through an uncited record still joins
//!   (fail closed against leakage). Union by size with path compression and
//!   hash-indexed keys keep this linear in reflections, evidence, records,
//!   sources and links; there are no pairwise loops.
//! - **Group id**: `grp_` + 32 hex digits of a length-prefixed blake3 over
//!   the sorted, deduplicated evidence ids of the members. Two different
//!   groups never share an evidence id, so the id is unique; a group whose
//!   members cite no evidence hashes its sorted reflection ids in its own
//!   domain instead. The id does not depend on input order.
//! - **Assignment** ([`assign_partition`]): held-out first, from
//!   `seeded_u64(held_out_seed, "dataset/held_out", group_id) % 100 <
//!   held_out_percent`; every other group goes to train, validation or test
//!   from `seeded_u64(seed, "dataset/split", group_id)` modulo the sum of
//!   the three shares. A group is in one partition only, so the held-out
//!   set shares no group with train, validation or test.
//! - **Evaluation-only groups** ([`is_evaluation_only`],
//!   [`assign_evaluation_partition`], P07-C01-F02): a training item needs
//!   verified evidence (spec P07 acceptance, "verified evidence per training
//!   item"). An item that cites no evidence at all (in practice the
//!   unknown-subject `insufficient_information` abstentions, which are
//!   unverified by construction) is evaluation-only, and so is every group
//!   that holds one. Such a group takes the same held-out draw as any other
//!   group; when the draw does not pick it, it goes to `test`, never to
//!   `train` or `validation`, whatever the shares (also when `test_percent`
//!   is 0). The whole group moves together, so the leakage check still sees
//!   one partition per group.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::canonical::{identity_form, ID_HEX_LEN};
use crate::config::DatasetLimits;
use crate::reflection::model::{absorb, content_hash, Partition, Reflection};
use crate::reflection::{seeded_u64, KnowledgeView};

/// Prefix of a leakage group id.
pub const GROUP_ID_PREFIX: &str = "grp_";
/// Hash domain of the held-out draw.
pub const HELD_OUT_DOMAIN: &str = "dataset/held_out";
/// Hash domain of the train, validation and test draw.
pub const SPLIT_DOMAIN: &str = "dataset/split";

/// How a build partitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartitionOptions {
    /// The build seed; draws train, validation and test.
    pub seed: u64,
    /// The held-out seed; draws the held-out set independently.
    pub held_out_seed: u64,
    /// The shares.
    pub limits: DatasetLimits,
}

/// Union-find with union by size and path compression.
#[derive(Debug, Default)]
struct UnionFind {
    parent: Vec<usize>,
    size: Vec<usize>,
}

impl UnionFind {
    fn with_len(len: usize) -> Self {
        Self {
            parent: (0..len).collect(),
            size: vec![1; len],
        }
    }

    fn push(&mut self) -> usize {
        let id = self.parent.len();
        self.parent.push(id);
        self.size.push(1);
        id
    }

    fn find(&mut self, mut node: usize) -> usize {
        let mut root = node;
        while self.parent[root] != root {
            root = self.parent[root];
        }
        while self.parent[node] != root {
            let next = self.parent[node];
            self.parent[node] = root;
            node = next;
        }
        root
    }

    fn union(&mut self, a: usize, b: usize) {
        let (mut a, mut b) = (self.find(a), self.find(b));
        if a == b {
            return;
        }
        if self.size[a] < self.size[b] {
            std::mem::swap(&mut a, &mut b);
        }
        self.parent[b] = a;
        self.size[a] += self.size[b];
    }
}

/// Key nodes of the union-find, after the reflection nodes.
struct Keys {
    uf: UnionFind,
    index: HashMap<String, usize>,
}

impl Keys {
    fn node(&mut self, kind: char, key: &str) -> usize {
        let name = format!("{kind}:{key}");
        if let Some(&node) = self.index.get(&name) {
            return node;
        }
        let node = self.uf.push();
        self.index.insert(name, node);
        node
    }
}

/// The leakage group of each reflection in `reflections` (by position),
/// under the links in `view`. Pure and independent of input order.
pub fn group_ids(reflections: &[&Reflection], view: &KnowledgeView) -> Vec<String> {
    let count = reflections.len();
    let mut keys = Keys {
        uf: UnionFind::with_len(count),
        index: HashMap::new(),
    };
    for (position, reflection) in reflections.iter().enumerate() {
        for id in &reflection.evidence_ids {
            let node = keys.node('k', id);
            keys.uf.union(position, node);
        }
        if let Some(question) = reflection.question.as_deref() {
            let node = keys.node('q', &identity_form(question));
            keys.uf.union(position, node);
        }
    }
    for record in view.records() {
        let node = keys.node('k', &record.knowledge_id);
        for source in &record.source_ids {
            let other = keys.node('s', source);
            keys.uf.union(node, other);
        }
        for old in &record.supersedes {
            let other = keys.node('k', old);
            keys.uf.union(node, other);
        }
    }
    for link in view.near_duplicates() {
        let a = keys.node('k', &link.knowledge_a);
        let b = keys.node('k', &link.knowledge_b);
        keys.uf.union(a, b);
    }
    for (old, new) in view.supersession_pairs() {
        let a = keys.node('k', old);
        let b = keys.node('k', new);
        keys.uf.union(a, b);
    }

    let roots: Vec<usize> = (0..count).map(|position| keys.uf.find(position)).collect();
    let mut members: HashMap<usize, (BTreeSet<&str>, BTreeSet<&str>)> = HashMap::new();
    for (reflection, root) in reflections.iter().zip(roots.iter()) {
        let entry = members.entry(*root).or_default();
        entry
            .0
            .extend(reflection.evidence_ids.iter().map(String::as_str));
        entry.1.insert(reflection.reflection_id.as_str());
    }
    let ids: HashMap<usize, String> = members
        .iter()
        .map(|(root, (evidence, reflection_ids))| (*root, group_id(evidence, reflection_ids)))
        .collect();
    roots
        .iter()
        .map(|root| ids.get(root).cloned().unwrap_or_default())
        .collect()
}

/// The id of a group whose members cite `evidence_ids` (or, when they cite
/// none, whose members are `reflection_ids`).
pub fn group_id(evidence_ids: &BTreeSet<&str>, reflection_ids: &BTreeSet<&str>) -> String {
    let mut hasher = blake3::Hasher::new();
    let (domain, ids): (&[u8], &BTreeSet<&str>) = if evidence_ids.is_empty() {
        (&b"ax-dataset/group-without-evidence/v1"[..], reflection_ids)
    } else {
        (&b"ax-dataset/group/v1"[..], evidence_ids)
    };
    absorb(&mut hasher, domain);
    absorb(&mut hasher, &(ids.len() as u64).to_le_bytes());
    for id in ids {
        absorb(&mut hasher, id.as_bytes());
    }
    let hex = hasher.finalize().to_hex();
    format!("{GROUP_ID_PREFIX}{}", &hex.as_str()[..ID_HEX_LEN])
}

/// The partition of the group `group_id` under `options`.
pub fn assign_partition(group_id: &str, options: &PartitionOptions) -> Partition {
    if drawn_held_out(group_id, options) {
        return Partition::HeldOut;
    }
    let limits = &options.limits;
    let train = limits.train_percent;
    let validation = limits.validation_percent;
    let total = train
        .saturating_add(validation)
        .saturating_add(limits.test_percent);
    if total == 0 {
        return Partition::Train;
    }
    let bucket = seeded_u64(options.seed, SPLIT_DOMAIN, group_id) % total;
    if bucket < train {
        Partition::Train
    } else if bucket < train.saturating_add(validation) {
        Partition::Validation
    } else {
        Partition::Test
    }
}

/// Whether `reflection` may only be evaluated on, never trained on
/// (P07-C01-F02): it cites no evidence. The validator accepts that only for
/// the unknown-subject `insufficient_information` abstentions, whose
/// verification is `unverified`; the check is on the evidence alone so any
/// other evidence-free item is kept out of training too (fail closed).
pub fn is_evaluation_only(reflection: &Reflection) -> bool {
    reflection.evidence_ids.is_empty()
}

/// The partition of the evaluation-only group `group_id` under `options`:
/// the held-out draw of [`assign_partition`], otherwise `test`. Never
/// `train` or `validation`.
pub fn assign_evaluation_partition(group_id: &str, options: &PartitionOptions) -> Partition {
    if drawn_held_out(group_id, options) {
        Partition::HeldOut
    } else {
        Partition::Test
    }
}

/// The held-out draw: `seeded_u64(held_out_seed, "dataset/held_out",
/// group_id) % 100 < held_out_percent`.
fn drawn_held_out(group_id: &str, options: &PartitionOptions) -> bool {
    let held_out = options.limits.held_out_percent.min(100);
    held_out > 0 && seeded_u64(options.held_out_seed, HELD_OUT_DOMAIN, group_id) % 100 < held_out
}

/// Split accepted `reflections` into partitions (decision 6). Reflections
/// are ordered by id (a repeated id keeps the first by content hash); each
/// gets its `group_id` and a recomputed content hash. A group holding an
/// evaluation-only item ([`is_evaluation_only`]) is placed by
/// [`assign_evaluation_partition`], any other by [`assign_partition`]. Only
/// non-empty
/// partitions are in the map, each in reflection id order. Deterministic:
/// the same reflections, view and options give the same map in any input
/// order.
pub fn partition_reflections(
    mut reflections: Vec<Reflection>,
    view: &KnowledgeView,
    options: &PartitionOptions,
) -> BTreeMap<Partition, Vec<Reflection>> {
    reflections.sort_by(|a, b| {
        a.reflection_id
            .cmp(&b.reflection_id)
            .then_with(|| a.content_hash.cmp(&b.content_hash))
    });
    reflections.dedup_by(|a, b| a.reflection_id == b.reflection_id);
    let groups = {
        let refs: Vec<&Reflection> = reflections.iter().collect();
        group_ids(&refs, view)
    };
    let evaluation_groups: HashSet<String> = reflections
        .iter()
        .zip(groups.iter())
        .filter(|(reflection, _)| is_evaluation_only(reflection))
        .map(|(_, group)| group.clone())
        .collect();
    let mut out: BTreeMap<Partition, Vec<Reflection>> = BTreeMap::new();
    for (mut reflection, group) in reflections.into_iter().zip(groups) {
        let partition = if evaluation_groups.contains(&group) {
            assign_evaluation_partition(&group, options)
        } else {
            assign_partition(&group, options)
        };
        reflection.group_id = Some(group);
        reflection.content_hash = content_hash(&reflection);
        out.entry(partition).or_default().push(reflection);
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::model::{KnowledgeRecord, NearDuplicate};
    use crate::reflection::model::tests::{evidence, KEY};
    use crate::reflection::model::{AnswerKind, CandidateParts, ReflectionCategory};

    pub(crate) fn factual(record: &KnowledgeRecord, question: &str) -> Reflection {
        Reflection::candidate(CandidateParts {
            project_key: KEY,
            category: ReflectionCategory::Factual,
            answer_kind: AnswerKind::Answer,
            question,
            answer: record.statement.as_deref().unwrap_or(""),
            evidence: &[record],
            generator_revision: "templates/v1+blake3:00",
            seed: 1,
            created_at_ms: 1,
        })
    }

    pub(crate) fn view(
        records: Vec<KnowledgeRecord>,
        near: Vec<NearDuplicate>,
        pairs: Vec<(String, String)>,
    ) -> KnowledgeView {
        KnowledgeView::new(KEY, 1, 0, records, Vec::new(), near, pairs)
    }

    fn three() -> (KnowledgeRecord, KnowledgeRecord, KnowledgeRecord) {
        (
            evidence("knw_a", "blake3:a"),
            evidence("knw_b", "blake3:b"),
            evidence("knw_c", "blake3:c"),
        )
    }

    fn groups_of(view: &KnowledgeView, reflections: &[Reflection]) -> Vec<String> {
        let refs: Vec<&Reflection> = reflections.iter().collect();
        group_ids(&refs, view)
    }

    #[test]
    fn a_shared_source_merges_groups() {
        let (a, mut b, c) = three();
        b.source_ids = a.source_ids.clone();
        let reflections = vec![factual(&a, "A?"), factual(&b, "B?"), factual(&c, "C?")];
        let groups = groups_of(&view(vec![a, b, c], vec![], vec![]), &reflections);
        assert_eq!(groups[0], groups[1]);
        assert_ne!(groups[0], groups[2]);
        assert!(groups[0].starts_with(GROUP_ID_PREFIX));
        assert_eq!(groups[0].len(), GROUP_ID_PREFIX.len() + ID_HEX_LEN);
    }

    #[test]
    fn near_duplicate_and_supersession_links_merge_groups() {
        let (a, b, c) = three();
        let reflections = vec![factual(&a, "A?"), factual(&b, "B?"), factual(&c, "C?")];
        let near = vec![NearDuplicate {
            knowledge_a: "knw_a".into(),
            knowledge_b: "knw_b".into(),
            similarity: 0.9,
            created_at_ms: 1,
        }];
        let groups = groups_of(
            &view(vec![a.clone(), b.clone(), c.clone()], near, vec![]),
            &reflections,
        );
        assert_eq!(groups[0], groups[1]);
        assert_ne!(groups[0], groups[2]);

        let pairs = vec![("knw_b".to_string(), "knw_c".to_string())];
        let groups = groups_of(&view(vec![a, b, c], vec![], pairs), &reflections);
        assert_eq!(groups[1], groups[2]);
        assert_ne!(groups[0], groups[1]);
    }

    #[test]
    fn a_chain_through_an_uncited_record_merges_groups() {
        let (a, mut b, c) = three();
        // knw_b is not cited; it shares a source with knw_a and supersedes
        // knw_c.
        b.source_ids = a.source_ids.clone();
        b.supersedes = vec!["knw_c".into()];
        let reflections = vec![factual(&a, "A?"), factual(&c, "C?")];
        let groups = groups_of(&view(vec![a, b, c], vec![], vec![]), &reflections);
        assert_eq!(groups[0], groups[1]);
    }

    #[test]
    fn the_same_question_merges_groups() {
        let (a, b, _) = three();
        let reflections = vec![factual(&a, "Where is it?"), factual(&b, "  where IS it? ")];
        let groups = groups_of(&view(vec![a, b], vec![], vec![]), &reflections);
        assert_eq!(groups[0], groups[1]);
    }

    pub(crate) fn many(count: usize) -> (Vec<Reflection>, KnowledgeView) {
        let records: Vec<KnowledgeRecord> = (0..count)
            .map(|i| evidence(&format!("knw_{i:03}"), &format!("blake3:{i:03}")))
            .collect();
        let reflections = records
            .iter()
            .enumerate()
            .map(|(i, record)| factual(record, &format!("What is fact {i}?")))
            .collect();
        (reflections, view(records, vec![], vec![]))
    }

    pub(crate) fn options(held_out_percent: u64) -> PartitionOptions {
        PartitionOptions {
            seed: 11,
            held_out_seed: 12,
            limits: DatasetLimits {
                held_out_percent,
                ..DatasetLimits::default()
            },
        }
    }

    #[test]
    fn assignment_is_deterministic_and_order_free() {
        let (reflections, view) = many(60);
        let mut reversed = reflections.clone();
        reversed.reverse();
        let one = partition_reflections(reflections, &view, &options(30));
        let two = partition_reflections(reversed, &view, &options(30));
        assert_eq!(one, two);
        let total: usize = one.values().map(Vec::len).sum();
        assert_eq!(total, 60);
        assert!(one.contains_key(&Partition::HeldOut));
        for list in one.values() {
            assert!(list
                .windows(2)
                .all(|pair| pair[0].reflection_id < pair[1].reflection_id));
            for reflection in list {
                assert!(reflection.group_id.is_some());
                assert!(reflection.check().is_ok());
            }
        }
    }

    #[test]
    fn without_a_held_out_share_nothing_is_held_out() {
        let (reflections, view) = many(30);
        let split = partition_reflections(reflections, &view, &options(0));
        assert!(!split.contains_key(&Partition::HeldOut));
    }

    #[test]
    fn a_group_lands_in_one_partition() {
        let (a, mut b, c) = three();
        b.source_ids = a.source_ids.clone();
        let reflections = vec![factual(&a, "A?"), factual(&b, "B?"), factual(&c, "C?")];
        let split = partition_reflections(
            reflections,
            &view(vec![a, b, c], vec![], vec![]),
            &options(10),
        );
        let holding: Vec<&Partition> = split
            .iter()
            .filter(|(_, list)| {
                list.iter().any(|r| {
                    r.evidence_ids == vec!["knw_a".to_string()]
                        || r.evidence_ids == vec!["knw_b".to_string()]
                })
            })
            .map(|(partition, _)| partition)
            .collect();
        assert_eq!(holding.len(), 1);
    }

    pub(crate) fn evidence_free(question: &str) -> Reflection {
        Reflection::candidate(CandidateParts {
            project_key: KEY,
            category: ReflectionCategory::InsufficientInformation,
            answer_kind: AnswerKind::Abstain,
            question,
            answer: "No record in the project covers this.",
            evidence: &[],
            generator_revision: "templates/v1+blake3:00",
            seed: 1,
            created_at_ms: 1,
        })
    }

    /// P07-C01-F02: evidence-free abstentions, and every group holding one,
    /// land only in `test` or `held_out`, whatever the shares.
    #[test]
    fn evaluation_only_groups_never_enter_training() {
        let (mut reflections, view) = many(40);
        let free: Vec<Reflection> = (0..40)
            .map(|i| evidence_free(&format!("What does the project record about topic {i}?")))
            .collect();
        assert!(free.iter().all(is_evaluation_only));
        assert!(free
            .iter()
            .all(|r| r.verification_status == crate::model::VerificationStatus::Unverified));
        reflections.extend(free.iter().cloned());
        // An evidence-bearing item that asks the same question as an
        // evidence-free one shares its group, so it moves with it.
        let first = view.records().next().expect("a record").clone();
        let joined = factual(&first, "What does the project record about topic 0?");
        let joined_id = joined.reflection_id.clone();
        reflections.push(joined);
        let free_ids: BTreeSet<String> = free.iter().map(|r| r.reflection_id.clone()).collect();

        for held_out in [0, 30] {
            let split = partition_reflections(reflections.clone(), &view, &options(held_out));
            for training in [Partition::Train, Partition::Validation] {
                for item in split.get(&training).map(Vec::as_slice).unwrap_or(&[]) {
                    assert!(!free_ids.contains(&item.reflection_id), "{held_out}");
                    assert_ne!(item.reflection_id, joined_id, "{held_out}");
                }
            }
            let in_test = split
                .get(&Partition::Test)
                .map(|list| {
                    list.iter()
                        .filter(|r| free_ids.contains(&r.reflection_id))
                        .count()
                })
                .unwrap_or(0);
            let in_held_out = split
                .get(&Partition::HeldOut)
                .map(|list| {
                    list.iter()
                        .filter(|r| free_ids.contains(&r.reflection_id))
                        .count()
                })
                .unwrap_or(0);
            assert_eq!(in_test + in_held_out, free_ids.len(), "{held_out}");
            if held_out == 0 {
                assert_eq!(in_held_out, 0);
            } else {
                assert!(in_held_out > 0 && in_test > 0, "{in_held_out} {in_test}");
            }
            // The training items still use every share.
            assert!(split.contains_key(&Partition::Train));
            let report = crate::dataset::leakage::check(&split, &view);
            assert!(report.ok(), "{report:?}");
        }

        // Without a test share, evaluation-only groups still go to test.
        let no_test = PartitionOptions {
            seed: 3,
            held_out_seed: 4,
            limits: DatasetLimits {
                train_percent: 90,
                validation_percent: 10,
                test_percent: 0,
                held_out_percent: 0,
                ..DatasetLimits::default()
            },
        };
        for item in &free {
            let group = group_id(
                &BTreeSet::new(),
                &BTreeSet::from([item.reflection_id.as_str()]),
            );
            assert_eq!(
                assign_evaluation_partition(&group, &no_test),
                Partition::Test
            );
        }
    }

    #[test]
    fn shares_follow_the_limits() {
        let all_train = PartitionOptions {
            seed: 1,
            held_out_seed: 2,
            limits: DatasetLimits {
                train_percent: 100,
                validation_percent: 0,
                test_percent: 0,
                held_out_percent: 0,
                ..DatasetLimits::default()
            },
        };
        for i in 0..50 {
            assert_eq!(
                assign_partition(&format!("grp_{i}"), &all_train),
                Partition::Train
            );
        }
    }
}

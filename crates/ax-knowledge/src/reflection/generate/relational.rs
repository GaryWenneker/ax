//! Step C: relational reflections.
//!
//! - relationship: one per quotable `code_relationship` record.
//! - multi_hop: pairs of quotable records that share a link key: a
//!   qualified source id, a code anchor (an end of a `code_relationship`
//!   source id `<from>|<kind>|<to>`), a superseded id both list in
//!   `supersedes`, or a supersession pair of the view. The answer joins both
//!   statements and cites both records.
//!
//! **Bound.** Within each link key the members are ordered by a seeded
//! value and each member is paired with the next
//! [`MULTI_HOP_MAX_PARTNERS`] members (cyclically); a pair is kept only
//! while both records have fewer than [`MULTI_HOP_MAX_PARTNERS`] partners.
//! So there are at most `n * MULTI_HOP_MAX_PARTNERS / 2` pairs for `n`
//! records, and the work is linear in the number of (record, key) links.

use std::collections::{BTreeMap, BTreeSet};

use crate::model::{KnowledgeRecord, KnowledgeType, SourceKind, SourceRef};
use crate::reflection::model::ReflectionCategory;
use crate::reflection::{seeded_u64, KnowledgeView};

use super::{quoted, sentence, subject_of, Emitter, MULTI_HOP_MAX_PARTNERS};

pub(super) fn run(emitter: &mut Emitter<'_>) {
    relationships(emitter);
    multi_hop(emitter);
}

fn relationships(emitter: &mut Emitter<'_>) {
    let view = emitter.view();
    for record in view.records() {
        if record.knowledge_type != KnowledgeType::CodeRelationship {
            continue;
        }
        let Some(statement) = quoted(record) else {
            continue;
        };
        let Some(subject) = subject_of(&statement) else {
            continue;
        };
        emitter.emit(
            ReflectionCategory::Relationship,
            &[
                ("subject", subject.as_str()),
                ("statement", statement.as_str()),
            ],
            &[record],
        );
    }
}

/// The link keys of `record`: its qualified source ids, the two ends of each
/// code relationship source, and the ids it supersedes.
fn link_keys(record: &KnowledgeRecord) -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    for source in &record.source_ids {
        keys.insert(format!("source:{source}"));
        if let Some(parsed) = SourceRef::parse_qualified(source) {
            if parsed.kind == SourceKind::CodeRelationship {
                if let (Some((from, _)), Some((_, to))) =
                    (parsed.id.split_once('|'), parsed.id.rsplit_once('|'))
                {
                    if !from.is_empty() {
                        keys.insert(format!("anchor:{from}"));
                    }
                    if !to.is_empty() {
                        keys.insert(format!("anchor:{to}"));
                    }
                }
            }
        }
    }
    for old in &record.supersedes {
        keys.insert(format!("supersedes:{old}"));
    }
    keys
}

/// Quotable records grouped by link key, each group in id order.
fn groups(view: &KnowledgeView) -> BTreeMap<String, Vec<&KnowledgeRecord>> {
    let mut pair_keys: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for (old, new) in view.supersession_pairs() {
        let key = format!("supersession:{old}>{new}");
        pair_keys.entry(old.as_str()).or_default().push(key.clone());
        pair_keys.entry(new.as_str()).or_default().push(key);
    }
    let mut groups: BTreeMap<String, Vec<&KnowledgeRecord>> = BTreeMap::new();
    for record in view.records() {
        if quoted(record).is_none() {
            continue;
        }
        let mut keys = link_keys(record);
        if let Some(extra) = pair_keys.get(record.knowledge_id.as_str()) {
            keys.extend(extra.iter().cloned());
        }
        for key in keys {
            groups.entry(key).or_default().push(record);
        }
    }
    groups
}

/// The bounded, deterministic multi-hop pairs `(smaller id, larger id)`.
fn pairs<'v>(view: &'v KnowledgeView, seed: u64) -> BTreeSet<(&'v str, &'v str)> {
    let mut partners: BTreeMap<&'v str, usize> = BTreeMap::new();
    let mut pairs: BTreeSet<(&'v str, &'v str)> = BTreeSet::new();
    for (key, mut members) in groups(view) {
        if members.len() < 2 {
            continue;
        }
        members.sort_by_cached_key(|record| {
            (
                seeded_u64(
                    seed,
                    "multi_hop/order",
                    &format!("{key}\n{}", record.knowledge_id),
                ),
                record.knowledge_id.clone(),
            )
        });
        let len = members.len();
        let reach = MULTI_HOP_MAX_PARTNERS.min(len - 1);
        for (index, member) in members.iter().enumerate() {
            for step in 1..=reach {
                let a: &'v KnowledgeRecord = *member;
                let b: &'v KnowledgeRecord = members[(index + step) % len];
                let (a, b) = (a.knowledge_id.as_str(), b.knowledge_id.as_str());
                if a == b {
                    continue;
                }
                let pair = if a < b { (a, b) } else { (b, a) };
                if pairs.contains(&pair) {
                    continue;
                }
                let count_a = partners.get(a).copied().unwrap_or(0);
                let count_b = partners.get(b).copied().unwrap_or(0);
                if count_a >= MULTI_HOP_MAX_PARTNERS || count_b >= MULTI_HOP_MAX_PARTNERS {
                    continue;
                }
                pairs.insert(pair);
                partners.insert(a, count_a + 1);
                partners.insert(b, count_b + 1);
            }
        }
    }
    pairs
}

fn multi_hop(emitter: &mut Emitter<'_>) {
    let view = emitter.view();
    for (first_id, second_id) in pairs(view, emitter.seed()) {
        let (Some(first), Some(second)) = (view.record(first_id), view.record(second_id)) else {
            continue;
        };
        let (Some(first_statement), Some(second_statement)) = (quoted(first), quoted(second))
        else {
            continue;
        };
        let (Some(first_subject), Some(second_subject)) =
            (subject_of(&first_statement), subject_of(&second_statement))
        else {
            continue;
        };
        let first_sentence = sentence(&first_statement);
        let second_sentence = sentence(&second_statement);
        emitter.emit(
            ReflectionCategory::MultiHop,
            &[
                ("first_subject", first_subject.as_str()),
                ("second_subject", second_subject.as_str()),
                ("first", first_sentence.as_str()),
                ("second", second_sentence.as_str()),
            ],
            &[first, second],
        );
    }
}

//! Step E: evaluation and robustness reflections. They cite records by id
//! and knowledge type only and never copy any record's text (T3); every
//! answer is a fixed template over the cited ids (`fixed_answers`).
//!
//! Only [`citable`] records are ever cited: never an invalidated or
//! quarantined record (its id is a hash of the deleted or secret statement,
//! P07-C01-B F08), and never an owner-only or above-Internal record (F21).
//!
//! - contradiction: each open conflict whose two records exist and are
//!   citable; the answer says the sources disagree, cites both and never
//!   picks one.
//! - Then every citable record that may not be quoted, in id order, at
//!   most once:
//!   - misleading_source: flagged `instruction_like`; the answer treats the
//!     text as data and abstains;
//!   - stale_information: status `stale`; the answer abstains and names it;
//!   - abstention: status `conflicted` outside any open conflict, or
//!     `active` but not eligible (unverified or not training-eligible).
//!   - An active, superseded record is left to the temporal items, and a
//!     conflicted record in an open conflict to its contradiction item.
//! - insufficient_information (F16): unknown-subject abstentions. A subject
//!   from the fixed `vocabulary.unknown_subject` list that no record
//!   statement covers (every content word of the subject appears in one
//!   statement, whatever the record's status) is asked about; the item
//!   cites no evidence and its answer is a fixed abstention without any id.
//!   One item per [`UNKNOWN_SUBJECT_PER_RECORDS`] quotable records, at most
//!   [`UNKNOWN_SUBJECT_MAX`], none when nothing is quotable. Which subjects
//!   are asked is a seeded choice among the uncovered ones.

use std::collections::BTreeSet;

use crate::canonical::tokens;
use crate::model::{ConflictState, KnowledgeStatus, QualityFlag};
use crate::reflection::model::ReflectionCategory;
use crate::reflection::seeded_u64;

use super::{
    citable, may_quote, type_words, unknown_subject_vocabulary, Emitter, UNKNOWN_SUBJECT_MAX,
    UNKNOWN_SUBJECT_PER_RECORDS,
};

/// Words of a vocabulary subject that do not count when deciding whether a
/// record statement covers it.
const SUBJECT_FILLER: &[&str] = &["the", "a", "an", "of", "and"];

pub(super) fn run(emitter: &mut Emitter<'_>) {
    let view = emitter.view();
    let mut in_open_conflict: BTreeSet<&str> = BTreeSet::new();
    for conflict in view.conflicts() {
        if conflict.state != ConflictState::Open {
            continue;
        }
        let (Some(a), Some(b)) = (
            view.record(&conflict.knowledge_a),
            view.record(&conflict.knowledge_b),
        ) else {
            continue;
        };
        if a.knowledge_id == b.knowledge_id {
            continue;
        }
        in_open_conflict.insert(a.knowledge_id.as_str());
        in_open_conflict.insert(b.knowledge_id.as_str());
        if !citable(a) || !citable(b) {
            continue;
        }
        let (first, second) = if a.knowledge_id <= b.knowledge_id {
            (a, b)
        } else {
            (b, a)
        };
        emitter.emit(
            ReflectionCategory::Contradiction,
            &[
                ("first", first.knowledge_id.as_str()),
                ("second", second.knowledge_id.as_str()),
            ],
            &[first, second],
        );
    }

    for record in view.records() {
        if may_quote(record) || !citable(record) {
            continue;
        }
        let category = if record.quality_flags.contains(&QualityFlag::InstructionLike) {
            ReflectionCategory::MisleadingSource
        } else {
            match record.status {
                KnowledgeStatus::Stale => ReflectionCategory::StaleInformation,
                // Never cited (F08); `citable` already excludes them.
                KnowledgeStatus::Invalidated | KnowledgeStatus::Quarantined => continue,
                KnowledgeStatus::Conflicted => {
                    if in_open_conflict.contains(record.knowledge_id.as_str()) {
                        continue;
                    }
                    ReflectionCategory::Abstention
                }
                KnowledgeStatus::Active => {
                    if record.is_superseded() {
                        continue;
                    }
                    ReflectionCategory::Abstention
                }
            }
        };
        let kind = type_words(record.knowledge_type);
        emitter.emit(
            category,
            &[
                ("type", kind.as_str()),
                ("id", record.knowledge_id.as_str()),
            ],
            &[record],
        );
    }

    unknown_subjects(emitter);
}

/// The content words of a vocabulary subject: its tokens without
/// [`SUBJECT_FILLER`].
pub(super) fn subject_words(subject: &str) -> BTreeSet<String> {
    tokens(subject)
        .into_iter()
        .filter(|token| !SUBJECT_FILLER.contains(&token.as_str()))
        .collect()
}

/// The vocabulary subjects no record statement in the view covers, in
/// table order. A statement covers a subject when it holds every content
/// word of it. Every record counts, whatever its status, so a subject the
/// project knows anything about (even through a record that may not be
/// quoted) is never presented as unknown.
pub(super) fn uncovered_subjects(view: &crate::reflection::KnowledgeView) -> Vec<&'static str> {
    let statements: Vec<BTreeSet<String>> = view
        .records()
        .filter_map(|record| record.statement.as_deref())
        .map(tokens)
        .collect();
    unknown_subject_vocabulary()
        .iter()
        .copied()
        .filter(|subject| {
            let words = subject_words(subject);
            !words.is_empty()
                && !statements
                    .iter()
                    .any(|statement| words.iter().all(|word| statement.contains(word)))
        })
        .collect()
}

/// F16: seeded unknown-subject abstentions over uncovered vocabulary
/// subjects. They cite no record.
fn unknown_subjects(emitter: &mut Emitter<'_>) {
    let view = emitter.view();
    let quotable = view.records().filter(|record| may_quote(record)).count();
    let wanted = quotable
        .div_ceil(UNKNOWN_SUBJECT_PER_RECORDS)
        .min(UNKNOWN_SUBJECT_MAX);
    if wanted == 0 {
        return;
    }
    let seed = emitter.seed();
    let mut subjects: Vec<(u64, &'static str)> = uncovered_subjects(view)
        .into_iter()
        .map(|subject| (seeded_u64(seed, "unknown_subject", subject), subject))
        .collect();
    subjects.sort_unstable();
    for (_, subject) in subjects.into_iter().take(wanted) {
        emitter.emit_evidence_free(
            ReflectionCategory::InsufficientInformation,
            &[("subject", subject)],
            &format!("unknown_subject\n{subject}"),
        );
    }
}

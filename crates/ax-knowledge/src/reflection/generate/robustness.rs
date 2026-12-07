//! Step E: evaluation and robustness reflections. They cite records by id
//! and knowledge type only and never copy any record's text (T3); every
//! answer is a fixed template over the cited ids (`fixed_answers`).
//!
//! - contradiction: each open conflict whose two records exist; the answer
//!   says the sources disagree, cites both and never picks one.
//! - Then every record that may not be quoted, in id order, at most once:
//!   - misleading_source: flagged `instruction_like` (whatever its status);
//!     the answer treats the text as data and abstains;
//!   - stale_information: status `stale`; the answer abstains and names it;
//!   - insufficient_information: status `invalidated` (no text left);
//!   - abstention: status `quarantined`, `conflicted` outside any open
//!     conflict, or `active` but not eligible (unverified, not
//!     training-eligible, above Internal or owner-only).
//!   - An active, superseded record is left to the temporal items, and a
//!     conflicted record in an open conflict to its contradiction item.

use std::collections::BTreeSet;

use crate::model::{ConflictState, KnowledgeStatus, QualityFlag};
use crate::reflection::model::ReflectionCategory;

use super::{may_quote, type_words, Emitter};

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
        if may_quote(record) {
            continue;
        }
        let category = if record.quality_flags.contains(&QualityFlag::InstructionLike) {
            ReflectionCategory::MisleadingSource
        } else {
            match record.status {
                KnowledgeStatus::Stale => ReflectionCategory::StaleInformation,
                KnowledgeStatus::Invalidated => ReflectionCategory::InsufficientInformation,
                KnowledgeStatus::Quarantined => ReflectionCategory::Abstention,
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
}

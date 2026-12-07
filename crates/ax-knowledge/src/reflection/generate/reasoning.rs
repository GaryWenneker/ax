//! Step D: reasoning reflections.
//!
//! - causal: a quotable `decision` record;
//! - architectural_reasoning: a quotable `architecture_decision` record;
//! - procedural: a quotable `convention` or `policy` record;
//! - troubleshooting: a quotable `bug_fix` or `lesson` record;
//! - temporal: a supersession pair `(old, new)` (from the view's pairs and
//!   from each record's `supersedes`) whose newer record is quotable and
//!   whose older record is superseded (`valid_until` set). The answer states
//!   the newer statement and that the older record, named by id only, ended
//!   at its `valid_until`. Both records are cited.

use std::collections::BTreeSet;

use crate::model::{iso_from_ms, KnowledgeType};
use crate::reflection::model::ReflectionCategory;

use super::{quoted, sentence, subject_of, type_words, Emitter};

pub(super) fn run(emitter: &mut Emitter<'_>) {
    by_type(emitter);
    temporal(emitter);
}

fn category_for(knowledge_type: KnowledgeType) -> Option<ReflectionCategory> {
    match knowledge_type {
        KnowledgeType::Decision => Some(ReflectionCategory::Causal),
        KnowledgeType::ArchitectureDecision => Some(ReflectionCategory::ArchitecturalReasoning),
        KnowledgeType::Convention | KnowledgeType::Policy => Some(ReflectionCategory::Procedural),
        KnowledgeType::BugFix | KnowledgeType::Lesson => Some(ReflectionCategory::Troubleshooting),
        KnowledgeType::Specification
        | KnowledgeType::Plan
        | KnowledgeType::CodeRelationship
        | KnowledgeType::SessionOutcome => None,
    }
}

fn by_type(emitter: &mut Emitter<'_>) {
    let view = emitter.view();
    for record in view.records() {
        let Some(category) = category_for(record.knowledge_type) else {
            continue;
        };
        let Some(statement) = quoted(record) else {
            continue;
        };
        let Some(subject) = subject_of(&statement) else {
            continue;
        };
        let kind = type_words(record.knowledge_type);
        emitter.emit(
            category,
            &[
                ("type", kind.as_str()),
                ("subject", subject.as_str()),
                ("statement", statement.as_str()),
            ],
            &[record],
        );
    }
}

fn temporal(emitter: &mut Emitter<'_>) {
    let view = emitter.view();
    let mut pairs: BTreeSet<(&str, &str)> = view
        .supersession_pairs()
        .iter()
        .map(|(old, new)| (old.as_str(), new.as_str()))
        .collect();
    for record in view.records() {
        for old in &record.supersedes {
            pairs.insert((old.as_str(), record.knowledge_id.as_str()));
        }
    }
    for (old_id, new_id) in pairs {
        if old_id == new_id {
            continue;
        }
        let (Some(old), Some(new)) = (view.record(old_id), view.record(new_id)) else {
            continue;
        };
        if !old.is_superseded() {
            continue;
        }
        let Some(ended) = old.valid_until_ms else {
            continue;
        };
        let Some(statement) = quoted(new) else {
            continue;
        };
        let Some(subject) = subject_of(&statement) else {
            continue;
        };
        let statement = sentence(&statement);
        let ended_at = iso_from_ms(ended);
        emitter.emit(
            ReflectionCategory::Temporal,
            &[
                ("subject", subject.as_str()),
                ("statement", statement.as_str()),
                ("old_id", old.knowledge_id.as_str()),
                ("ended_at", ended_at.as_str()),
            ],
            &[old, new],
        );
    }
}

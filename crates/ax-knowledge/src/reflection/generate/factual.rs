//! Step B: factual reflections. One per quotable record of any type except
//! `code_relationship` (those are step C's relationship items): the
//! question names the record's type and subject, the answer is its
//! statement.

use crate::model::KnowledgeType;
use crate::reflection::model::ReflectionCategory;

use super::{quoted, subject_of, type_words, Emitter};

pub(super) fn run(emitter: &mut Emitter<'_>) {
    let view = emitter.view();
    for record in view.records() {
        if record.knowledge_type == KnowledgeType::CodeRelationship {
            continue;
        }
        let Some(statement) = quoted(record) else {
            continue;
        };
        let Some(subject) = subject_of(&statement) else {
            continue;
        };
        let kind = type_words(record.knowledge_type);
        emitter.emit(
            ReflectionCategory::Factual,
            &[
                ("type", kind.as_str()),
                ("subject", subject.as_str()),
                ("statement", statement.as_str()),
            ],
            &[record],
        );
    }
}

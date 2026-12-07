//! Contradiction detection (decision 6, P06.D). A minimal re-implementation
//! of the directive-polarity check of the ax-intelligence memory analysis;
//! this crate does not depend on ax-intelligence.
//!
//! A statement's directives are `(positive, object)` pairs: a polarity
//! marker followed by its object, the next two to four words up to a clause
//! end (`.`, `,`, `;`, `:`, `!`, `?`), case-folded and stripped of
//! punctuation.
//!
//! | Marker | Polarity |
//! |---|---|
//! | `never`, `don't`, `dont`, `avoid`, `do not`, `must not`, `should not` | negative |
//! | `always`, `must`, `should`, `prefer` | positive |
//! | `use` opening a sentence | positive, object starts at `use` |
//!
//! Two records contradict when one has a directive whose object the other
//! states with the opposite polarity ("Always run the formatter before ..."
//! against "Never run the formatter before ..."; "Use X" against "Do not
//! use X"). The engine then opens a conflict: both sides become
//! `conflicted`, neither is merged, neither is training-eligible. Only
//! records of compatible types are compared ([`compatible`]).

use crate::canonical::identity_form;
use crate::model::KnowledgeType;

/// The conflict reason the engine records. Never statement text.
pub const CONFLICT_REASON: &str = "opposite_directive";

/// Most words kept in a directive's object.
const OBJECT_WORDS: usize = 4;
/// Fewest words a directive's object needs.
const MIN_OBJECT_WORDS: usize = 2;

/// Types whose statements are guidance and can contradict each other.
fn guidance(kind: KnowledgeType) -> bool {
    matches!(
        kind,
        KnowledgeType::Decision
            | KnowledgeType::ArchitectureDecision
            | KnowledgeType::Convention
            | KnowledgeType::Lesson
            | KnowledgeType::BugFix
            | KnowledgeType::Policy
            | KnowledgeType::Specification
            | KnowledgeType::Plan
    )
}

/// Whether records of these types are compared: the same type, or two
/// kinds of guidance. Code relationships and session outcomes only meet
/// their own type.
pub fn compatible(a: KnowledgeType, b: KnowledgeType) -> bool {
    a == b || (guidance(a) && guidance(b))
}

fn ends_clause(word: &str) -> bool {
    word.ends_with(['.', ',', ';', ':', '!', '?'])
}

fn bare(word: &str) -> &str {
    word.trim_matches(|c: char| !c.is_alphanumeric())
}

/// The `(positive, object)` directives of a statement.
pub fn directives(text: &str) -> Vec<(bool, String)> {
    let lower = identity_form(text);
    let words: Vec<&str> = lower.split(' ').filter(|w| !w.is_empty()).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let word = bare(words[i]);
        let next = words.get(i + 1).copied().map(bare);
        let sentence_start = i == 0 || ends_clause(words[i - 1]);
        // (polarity, words the marker takes, whether the object starts at
        // the marker itself)
        let marker = match (word, next) {
            ("do" | "must" | "should", Some("not")) if !ends_clause(words[i]) => Some((false, 2)),
            ("never" | "don't" | "dont" | "avoid", _) => Some((false, 1)),
            ("always" | "must" | "should" | "prefer", _) => Some((true, 1)),
            ("use", _) if sentence_start => Some((true, 0)),
            _ => None,
        };
        let Some((positive, skip)) = marker else {
            i += 1;
            continue;
        };
        let mut object = Vec::new();
        for raw in words.iter().skip(i + skip).take(OBJECT_WORDS) {
            let piece = bare(raw);
            if !piece.is_empty() {
                object.push(piece);
            }
            if ends_clause(raw) {
                break;
            }
        }
        if object.len() >= MIN_OBJECT_WORDS {
            out.push((positive, object.join(" ")));
        }
        i += skip.max(1);
    }
    out
}

/// Whether two directive lists state the same object with opposite
/// polarity.
pub fn contradicts(a: &[(bool, String)], b: &[(bool, String)]) -> bool {
    a.iter().any(|(positive, object)| {
        b.iter()
            .any(|(other, same)| other != positive && same == object)
    })
}

/// [`contradicts`] on two statements.
pub fn statements_contradict(a: &str, b: &str) -> bool {
    contradicts(&directives(a), &directives(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opposite_markers_on_the_same_object_contradict() {
        assert!(statements_contradict(
            "Always run the formatter before every commit",
            "Never run the formatter before every commit"
        ));
        assert!(statements_contradict(
            "Use runtime sqlx queries.",
            "Do not use runtime sqlx queries."
        ));
        assert!(statements_contradict(
            "You must sign every release tag",
            "Releases: you must not sign every release tag"
        ));
    }

    #[test]
    fn same_polarity_or_other_objects_do_not() {
        assert!(!statements_contradict(
            "Always use runtime sqlx queries",
            "Use runtime sqlx queries"
        ));
        assert!(!statements_contradict(
            "Never use unwrap in library code",
            "Always use unwrap in tests"
        ));
        assert!(!statements_contradict(
            "The store keeps lineage per record",
            "The store never drops lineage"
        ));
    }

    #[test]
    fn directives_need_an_object_of_two_words() {
        assert!(directives("Never again.").is_empty());
        assert_eq!(
            directives("Do not use macros, prefer runtime queries"),
            vec![
                (false, "use macros".to_string()),
                (true, "runtime queries".to_string())
            ]
        );
    }

    #[test]
    fn types_must_be_compatible() {
        assert!(compatible(KnowledgeType::Decision, KnowledgeType::Policy));
        assert!(compatible(
            KnowledgeType::CodeRelationship,
            KnowledgeType::CodeRelationship
        ));
        assert!(!compatible(
            KnowledgeType::SessionOutcome,
            KnowledgeType::Decision
        ));
    }
}

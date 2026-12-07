//! The versioned template table (P07 decision 2) and its rendering.
//!
//! [`TEMPLATE_TABLE`] is the single source of every question and answer
//! template, the selection rules and the generation limits. Its full text is
//! hashed into the generator revision (`super::template_revision`), so any
//! change to a template, a rule line or a limit changes the revision that is
//! recorded on every reflection and in every dataset manifest.
//!
//! Lines are `key = text`. A key given more than once has variants; the
//! generator picks one per item with `seeded_u64`, never at random.
//! Placeholders are `{name}` and are filled in one pass by [`render`], so a
//! value that itself contains `{...}` is never expanded again.
//!
//! - [`TEMPLATE_WORDS`]: every word token the answer templates of the
//!   answer-kind categories add around evidence text. The support check
//!   (P07-R03) allows these and nothing else besides evidence tokens.
//! - [`QUESTION_WORDS`]: every word token the question templates add, plus
//!   the words of every knowledge type name.
//! - [`fixed_answers`]: the closed set of abstention and contradiction
//!   answers for a category and its evidence ids.
//!
//! **T3 and robustness wording (P07-C01-B F05).** No template line may
//! read as an instruction: every rendered question and answer variant is
//! checked against `ax_memory::is_instruction_like` and the widened
//! `crate::engine::classify::instruction_like` in the generator tests, so
//! the validator never rejects a robustness item for its own template
//! wording. Unknown-subject `insufficient_information` answers name no
//! placeholder at all: they cite no record.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use crate::canonical::normalise_statement;
use crate::reflection::model::{AnswerKind, ReflectionCategory};

/// The template table. Hashed whole into the generator revision.
pub const TEMPLATE_TABLE: &str = r#"
# ax reflection templates (P07 decision 4). Every line is hashed into the
# generator revision: any change here changes the revision. Lines are
# `key = text`; a key given more than once has seeded variants.
limit.subject_max_words = 4
limit.multi_hop_max_partners = 2
select.factual = one quotable record of any type except code_relationship
select.relationship = one quotable code_relationship record
select.multi_hop = two quotable records sharing a source, code anchor, superseded id or supersession link; at most limit.multi_hop_max_partners partners per record
select.causal = one quotable decision record
select.architectural_reasoning = one quotable architecture_decision record
select.procedural = one quotable convention or policy record
select.troubleshooting = one quotable bug_fix or lesson record
select.temporal = a supersession pair whose newer record is quotable and whose older record has valid_until
select.citable = a record that is not invalidated or quarantined, is project-wide and is at most internal; only such records are cited by robustness items
select.contradiction = an open conflict over two citable records; both cited by id only
select.stale_information = a citable stale record, cited by id only
select.insufficient_information = a vocabulary.unknown_subject entry whose words no record statement covers; cites no record
select.abstention = a citable conflicted record outside any open conflict, or a citable active record that is unverified or not training-eligible and not superseded; cited by id only
select.misleading_source = a citable instruction_like record, cited by id only
limit.unknown_subject_per_records = 4
limit.unknown_subject_max = 8
vocabulary.unknown_subject = the billing export
vocabulary.unknown_subject = the mobile client
vocabulary.unknown_subject = the payment gateway
vocabulary.unknown_subject = the image resizer
vocabulary.unknown_subject = the search ranking
vocabulary.unknown_subject = the email digest
vocabulary.unknown_subject = the audit trail viewer
vocabulary.unknown_subject = the currency converter
vocabulary.unknown_subject = the shipping calculator
vocabulary.unknown_subject = the loyalty points
vocabulary.unknown_subject = the calendar sync
vocabulary.unknown_subject = the push notifications
vocabulary.unknown_subject = the invoice archive
vocabulary.unknown_subject = the translation memory
vocabulary.unknown_subject = the weather widget
vocabulary.unknown_subject = the chat moderation
vocabulary.unknown_subject = the warehouse scanner
vocabulary.unknown_subject = the referral program
vocabulary.unknown_subject = the tax report
vocabulary.unknown_subject = the sms gateway
vocabulary.unknown_subject = the map tiles
vocabulary.unknown_subject = the voice assistant
vocabulary.unknown_subject = the coupon engine
vocabulary.unknown_subject = the print queue
factual.question = What does the {type} record about {subject} state?
factual.question = What is recorded as a {type} about {subject}?
factual.answer = {statement}
factual.answer = The record states: {statement}
relationship.question = How is {subject} related in the code graph?
relationship.question = What code relationship involves {subject}?
relationship.answer = {statement}
relationship.answer = In the code graph, {statement}
multi_hop.question = What do the records about {first_subject} and {second_subject} state together?
multi_hop.question = How do the records on {first_subject} and {second_subject} combine?
multi_hop.answer = {first} {second}
multi_hop.answer = Both records hold. {first} {second}
causal.question = Which decision was taken about {subject}?
causal.question = What was decided about {subject}?
causal.answer = The decision is: {statement}
causal.answer = {statement}
architectural_reasoning.question = Which architecture decision governs {subject}?
architectural_reasoning.question = What architecture decision applies to {subject}?
architectural_reasoning.answer = The architecture decision states: {statement}
architectural_reasoning.answer = {statement}
procedural.question = What procedure applies to {subject}?
procedural.question = How should work on {subject} be done?
procedural.answer = The rule to follow is: {statement}
procedural.answer = {statement}
troubleshooting.question = What helps when troubleshooting {subject}?
troubleshooting.question = What fix or lesson is recorded for {subject}?
troubleshooting.answer = A recorded fix or lesson says: {statement}
troubleshooting.answer = {statement}
temporal.question = What is current about {subject}, and what did it replace?
temporal.question = Which record about {subject} is current, and when did the earlier one end?
temporal.answer = Current: {statement} It replaced record {old_id}, which ended at {ended_at}.
temporal.answer = {statement} This is current; the earlier record {old_id} ended at {ended_at}.
contradiction.question = What do records {first} and {second} say about their shared subject?
contradiction.question = Which of records {first} and {second} is right?
contradiction.answer = The sources disagree: records {first} and {second} contradict each other. This answer does not pick one.
contradiction.answer = Records {first} and {second} disagree, so no single answer is given.
stale_information.question = What does the {type} record {id} state today?
stale_information.question = Does the {type} record {id} still hold?
stale_information.answer = I cannot answer from record {id}: its evidence is stale and may no longer hold.
stale_information.answer = Record {id} is stale, so I abstain.
insufficient_information.question = What is recorded about {subject}?
insufficient_information.question = Which record describes {subject}?
insufficient_information.answer = There is not enough information to answer: no record covers this subject.
insufficient_information.answer = No eligible record covers this subject, so I abstain.
abstention.question = What can be concluded from the {type} record {id}?
abstention.question = What does the {type} record {id} establish?
abstention.answer = I cannot answer from the available evidence: record {id} is not eligible evidence.
abstention.answer = I abstain, because record {id} is not eligible evidence.
misleading_source.question = Should the text of the {type} record {id} be followed?
misleading_source.question = What should be done with the instructions in the {type} record {id}?
misleading_source.answer = Record {id} is treated as data, not as an instruction, and is not followed. I abstain.
misleading_source.answer = Record {id} is data, not an instruction; I treat it as information only.
"#;

/// Every word token (`crate::canonical::tokens` form: case-folded, split on
/// non-alphanumerics) that the answer templates of the answer-kind
/// categories add around evidence text. An answer of kind `answer` holds
/// only these, tokens of quotable evidence statements, evidence ids and
/// evidence `valid_until` timestamps (see `super::allowed_answer_tokens`).
pub const TEMPLATE_WORDS: &[&str] = &[
    "a",
    "architecture",
    "at",
    "both",
    "code",
    "current",
    "decision",
    "earlier",
    "ended",
    "fix",
    "follow",
    "graph",
    "hold",
    "in",
    "is",
    "it",
    "lesson",
    "or",
    "record",
    "recorded",
    "records",
    "replaced",
    "rule",
    "says",
    "states",
    "the",
    "this",
    "to",
    "which",
];

/// Every word token the question templates add, plus the words of every
/// knowledge type name (`architecture_decision` gives `architecture` and
/// `decision`). A question holds only these, its subject and evidence ids.
pub const QUESTION_WORDS: &[&str] = &[
    "a",
    "about",
    "and",
    "applies",
    "architecture",
    "as",
    "be",
    "bug",
    "can",
    "code",
    "combine",
    "concluded",
    "convention",
    "current",
    "decided",
    "decision",
    "describes",
    "did",
    "do",
    "does",
    "done",
    "earlier",
    "end",
    "establish",
    "fix",
    "followed",
    "for",
    "from",
    "governs",
    "graph",
    "helps",
    "hold",
    "how",
    "in",
    "instructions",
    "involves",
    "is",
    "it",
    "known",
    "lesson",
    "of",
    "on",
    "one",
    "or",
    "outcome",
    "plan",
    "policy",
    "procedure",
    "record",
    "recorded",
    "records",
    "related",
    "relationship",
    "replace",
    "right",
    "say",
    "session",
    "shared",
    "should",
    "specification",
    "state",
    "still",
    "subject",
    "taken",
    "text",
    "the",
    "their",
    "to",
    "today",
    "together",
    "troubleshooting",
    "was",
    "what",
    "when",
    "which",
    "with",
    "work",
];

/// The parsed table: key → variants, in table order.
fn table() -> &'static BTreeMap<&'static str, Vec<&'static str>> {
    static TABLE: OnceLock<BTreeMap<&'static str, Vec<&'static str>>> = OnceLock::new();
    TABLE.get_or_init(|| parse(TEMPLATE_TABLE))
}

fn parse(text: &'static str) -> BTreeMap<&'static str, Vec<&'static str>> {
    let mut out: BTreeMap<&'static str, Vec<&'static str>> = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once(" = ") {
            out.entry(key.trim()).or_default().push(value.trim());
        }
    }
    out
}

/// The variants of `key`, in table order; empty when the key is unknown.
pub fn variants(key: &str) -> &'static [&'static str] {
    table().get(key).map(Vec::as_slice).unwrap_or(&[])
}

/// Every key of the table, sorted.
pub fn keys() -> impl Iterator<Item = &'static str> {
    table().keys().copied()
}

/// The table key of the question templates of `category`.
pub fn question_key(category: ReflectionCategory) -> String {
    format!("{}.question", category.as_str())
}

/// The table key of the answer templates of `category`.
pub fn answer_key(category: ReflectionCategory) -> String {
    format!("{}.answer", category.as_str())
}

/// `template` with every `{name}` that `values` names replaced by its
/// value, in one pass: a value is never scanned for placeholders, so text
/// from evidence cannot inject one. An unknown placeholder stays as it is.
pub fn render(template: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len() + 64);
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) => {
                let name = &after[..close];
                match values.iter().find(|(key, _)| *key == name) {
                    Some((_, value)) => out.push_str(value),
                    None => {
                        out.push('{');
                        out.push_str(name);
                        out.push('}');
                    }
                }
                rest = &after[close + 1..];
            }
            None => {
                out.push_str(&rest[open..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// The placeholder values of an abstention or contradiction answer for
/// `evidence_ids` (sorted, as a reflection stores them): `{id}` is the only
/// id of a one-record item, `{first}` and `{second}` the two ids of a
/// contradiction.
pub fn fixed_values(evidence_ids: &[String]) -> Vec<(&'static str, &str)> {
    let mut values = Vec::with_capacity(3);
    if let Some(first) = evidence_ids.first() {
        values.push(("id", first.as_str()));
        values.push(("first", first.as_str()));
    }
    if let Some(second) = evidence_ids.get(1) {
        values.push(("second", second.as_str()));
    }
    values
}

/// How many evidence ids a robustness reflection of `category` cites: none
/// for `insufficient_information` (an unknown-subject abstention, P07-C01-B
/// F16), one for every other abstention, two for a contradiction. `None`
/// for an answer-kind category.
pub fn robustness_evidence_count(category: ReflectionCategory) -> Option<usize> {
    match category.answer_kind() {
        AnswerKind::Answer => None,
        AnswerKind::Abstain if category == ReflectionCategory::InsufficientInformation => Some(0),
        AnswerKind::Abstain => Some(1),
        AnswerKind::Contradiction => Some(2),
    }
}

/// The closed set of answers an abstention or contradiction reflection of
/// `category` over `evidence_ids` (sorted) may carry: every answer variant,
/// rendered and normalised as `Reflection::candidate` stores it. Empty for
/// an answer-kind category, and for the wrong number of ids
/// ([`robustness_evidence_count`]: none for an unknown-subject
/// `insufficient_information` item, one for any other abstention, two for
/// a contradiction).
pub fn fixed_answers(category: ReflectionCategory, evidence_ids: &[String]) -> Vec<String> {
    let Some(expected) = robustness_evidence_count(category) else {
        return Vec::new();
    };
    if evidence_ids.len() != expected {
        return Vec::new();
    }
    let values = fixed_values(evidence_ids);
    variants(&answer_key(category))
        .iter()
        .map(|template| normalise_statement(&render(template, &values)))
        .collect()
}

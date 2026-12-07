//! The deterministic, local, template-based reflection generators (spec
//! AX-SPEC-INTELLIGENCE-001 P07.B–E, plan decisions 2 and 4).
//!
//! - [`TemplateGenerator`]: one [`Generator`] per step group (factual B,
//!   relational C, reasoning D, robustness E) or all of them at once. All
//!   share one revision, [`template_revision`]: [`GENERATOR_CONSTANT`] plus
//!   a hash of [`templates::TEMPLATE_TABLE`].
//! - [`all_generators`] and [`default_generator`]: what the build step
//!   calls.
//!
//! **Determinism.** The same view, seed and `created_at_ms` give the same
//! reflections, byte for byte, in the same order. Records are read in id
//! order, conflicts in conflict id order, pairs from sorted sets; every
//! choice (a template variant, the multi-hop pairing order) is a
//! [`seeded_u64`] value. Nothing reads the clock, a random number
//! generator, hash-map order or thread state. The creation time is an
//! input of the generator ([`TemplateGenerator::new`]), never the clock, and
//! is not part of the reflection content hash anyway.
//!
//! **What may be quoted (T3).** Only a [`may_quote`] record's statement is
//! ever copied into a question or an answer: active, current, verified,
//! training-eligible, at most Internal, project-wide, not instruction-like,
//! with a statement. The text of every other record (quarantined,
//! invalidated, instruction-like, conflicted, stale, superseded, unverified,
//! restricted) never appears in any field; robustness items (E) cite such
//! records by id and knowledge type only. A question of an answer-kind item
//! holds at most a short subject of its evidence ([`subject_of`]), never the
//! whole statement.
//!
//! **What may be cited (T2, P07-C01-B F08 and F21).** Robustness items cite
//! only [`citable`] records: never an invalidated or quarantined record (its
//! `knw_` id is a hash of the deleted or secret statement, so citing it in
//! a fresh dataset would be a confirmation oracle), and never an owner-only
//! or above-Internal record (validation would reject the item anyway, and
//! the rejection count would reveal how many such records exist).
//!
//! **Unknown subjects (F16).** `insufficient_information` items ask about a
//! subject from the fixed `vocabulary.unknown_subject` list in the template
//! table that no record statement covers, cite no evidence and carry a fixed
//! abstention answer. The vocabulary is fixed text, never record text.
//!
//! **Support.** An answer-kind answer is built only from quotable evidence
//! statements, fixed template words ([`TEMPLATE_WORDS`]), evidence ids and
//! evidence `valid_until` timestamps; [`allowed_answer_tokens`] is that set.
//! Abstention and contradiction answers come from [`fixed_answers`].
//!
//! **Bounded.** Multi-hop pairs are at most [`MULTI_HOP_MAX_PARTNERS`] per
//! record, so the output is linear in the number of records (and their
//! link keys), never quadratic.

mod factual;
mod reasoning;
mod relational;
mod robustness;
pub mod templates;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

use crate::canonical::{normalise_statement, tokens};
use crate::error::Result;
use crate::model::{
    iso_from_ms, Classification, KnowledgeRecord, KnowledgeStatus, KnowledgeType, QualityFlag,
    VerificationStatus,
};
use crate::reflection::model::{CandidateParts, Reflection, ReflectionCategory};
use crate::reflection::{generator_revision, seeded_u64, Generator, KnowledgeView};

pub use templates::{
    fixed_answers, robustness_evidence_count, QUESTION_WORDS, TEMPLATE_TABLE, TEMPLATE_WORDS,
};

/// The constant part of the template generator revision. Bump the version
/// when the selection code changes in a way the table does not show.
pub const GENERATOR_CONSTANT: &str = "ax-reflection-templates/v1";
/// At most this many words of a statement form a question subject (also
/// `limit.subject_max_words` in the table).
pub const SUBJECT_MAX_WORDS: usize = 4;
/// At most this many multi-hop partners per record (also
/// `limit.multi_hop_max_partners` in the table).
pub const MULTI_HOP_MAX_PARTNERS: usize = 2;
/// One unknown-subject item per this many quotable records (also
/// `limit.unknown_subject_per_records` in the table).
pub const UNKNOWN_SUBJECT_PER_RECORDS: usize = 4;
/// At most this many unknown-subject items per generation (also
/// `limit.unknown_subject_max` in the table).
pub const UNKNOWN_SUBJECT_MAX: usize = 8;

/// The revision every template generator records:
/// `generator_revision(GENERATOR_CONSTANT, TEMPLATE_TABLE)`.
pub fn template_revision() -> String {
    generator_revision(GENERATOR_CONSTANT, TEMPLATE_TABLE)
}

/// Which step group a [`TemplateGenerator`] runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TemplateScope {
    /// Every step, in the order B, C, D, E.
    All,
    /// B: factual.
    Factual,
    /// C: relationship and multi_hop.
    Relational,
    /// D: causal, procedural, architectural_reasoning, troubleshooting and
    /// temporal.
    Reasoning,
    /// E: contradiction, abstention, insufficient_information,
    /// stale_information and misleading_source.
    Robustness,
}

impl TemplateScope {
    /// The four step groups, in step order.
    pub const STEPS: [TemplateScope; 4] = [
        TemplateScope::Factual,
        TemplateScope::Relational,
        TemplateScope::Reasoning,
        TemplateScope::Robustness,
    ];

    fn runs(self, step: TemplateScope) -> bool {
        self == TemplateScope::All || self == step
    }
}

const FACTUAL_CATEGORIES: &[ReflectionCategory] = &[ReflectionCategory::Factual];
const RELATIONAL_CATEGORIES: &[ReflectionCategory] = &[
    ReflectionCategory::Relationship,
    ReflectionCategory::MultiHop,
];
const REASONING_CATEGORIES: &[ReflectionCategory] = &[
    ReflectionCategory::Causal,
    ReflectionCategory::Procedural,
    ReflectionCategory::ArchitecturalReasoning,
    ReflectionCategory::Troubleshooting,
    ReflectionCategory::Temporal,
];
const ROBUSTNESS_CATEGORIES: &[ReflectionCategory] = &[
    ReflectionCategory::Contradiction,
    ReflectionCategory::Abstention,
    ReflectionCategory::InsufficientInformation,
    ReflectionCategory::StaleInformation,
    ReflectionCategory::MisleadingSource,
];

/// The local template generator (decision 2): no model, no network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TemplateGenerator {
    scope: TemplateScope,
    created_at_ms: i64,
}

impl TemplateGenerator {
    /// Every step group, stamping `created_at_ms` on each candidate. Pass a
    /// fixed value (the build's start time, recorded in the build log) so
    /// the output depends on inputs only.
    pub fn new(created_at_ms: i64) -> Self {
        Self::scoped(TemplateScope::All, created_at_ms)
    }

    /// One step group (or all), stamping `created_at_ms`.
    pub fn scoped(scope: TemplateScope, created_at_ms: i64) -> Self {
        Self {
            scope,
            created_at_ms,
        }
    }

    /// The step group this generator runs.
    pub fn scope(&self) -> TemplateScope {
        self.scope
    }

    /// The creation time stamped on every candidate.
    pub fn created_at_ms(&self) -> i64 {
        self.created_at_ms
    }
}

impl Generator for TemplateGenerator {
    fn name(&self) -> &'static str {
        match self.scope {
            TemplateScope::All => "templates",
            TemplateScope::Factual => "templates/factual",
            TemplateScope::Relational => "templates/relational",
            TemplateScope::Reasoning => "templates/reasoning",
            TemplateScope::Robustness => "templates/robustness",
        }
    }

    fn categories(&self) -> &'static [ReflectionCategory] {
        match self.scope {
            TemplateScope::All => ReflectionCategory::ALL,
            TemplateScope::Factual => FACTUAL_CATEGORIES,
            TemplateScope::Relational => RELATIONAL_CATEGORIES,
            TemplateScope::Reasoning => REASONING_CATEGORIES,
            TemplateScope::Robustness => ROBUSTNESS_CATEGORIES,
        }
    }

    fn revision(&self) -> String {
        template_revision()
    }

    fn generate(&self, view: &KnowledgeView, seed: u64) -> Result<Vec<Reflection>> {
        let mut emitter = Emitter::new(view, seed, self.revision(), self.created_at_ms);
        if self.scope.runs(TemplateScope::Factual) {
            factual::run(&mut emitter);
        }
        if self.scope.runs(TemplateScope::Relational) {
            relational::run(&mut emitter);
        }
        if self.scope.runs(TemplateScope::Reasoning) {
            reasoning::run(&mut emitter);
        }
        if self.scope.runs(TemplateScope::Robustness) {
            robustness::run(&mut emitter);
        }
        Ok(emitter.finish())
    }
}

/// One generator per step group (B, C, D, E), in step order. Together they
/// cover every category; their concatenated output equals
/// [`default_generator`]'s.
pub fn all_generators(created_at_ms: i64) -> Vec<Box<dyn Generator + Send + Sync>> {
    TemplateScope::STEPS
        .iter()
        .map(|scope| {
            Box::new(TemplateGenerator::scoped(*scope, created_at_ms))
                as Box<dyn Generator + Send + Sync>
        })
        .collect()
}

/// The generator for every category at once.
pub fn default_generator(created_at_ms: i64) -> TemplateGenerator {
    TemplateGenerator::new(created_at_ms)
}

/// Whether `record`'s statement may be copied into a reflection: active,
/// current (no `valid_until`), verified, training-eligible, at most
/// Internal, project-wide, not instruction-like and with a non-empty
/// statement. Every other record is cited by id only.
pub fn may_quote(record: &KnowledgeRecord) -> bool {
    record.status == KnowledgeStatus::Active
        && record.valid_until_ms.is_none()
        && record.verification_status == VerificationStatus::Verified
        && record.training_eligible
        && record.security_classification <= Classification::Internal
        && record.access.owner_only.is_none()
        && !record.quality_flags.contains(&QualityFlag::InstructionLike)
        && record
            .statement
            .as_deref()
            .is_some_and(|statement| !normalise_statement(statement).is_empty())
}

/// Whether a robustness item may cite `record` by id: not invalidated or
/// quarantined, project-wide and at most Internal (P07-C01-B F08, F21).
pub fn citable(record: &KnowledgeRecord) -> bool {
    !matches!(
        record.status,
        KnowledgeStatus::Invalidated | KnowledgeStatus::Quarantined
    ) && record.access.owner_only.is_none()
        && record.security_classification <= Classification::Internal
}

/// The fixed subjects unknown-subject items may ask about, in table order
/// (`vocabulary.unknown_subject`).
pub fn unknown_subject_vocabulary() -> &'static [&'static str] {
    templates::variants("vocabulary.unknown_subject")
}

/// The normalised statement of a [`may_quote`] record; `None` for every
/// other record.
pub fn quoted(record: &KnowledgeRecord) -> Option<String> {
    if !may_quote(record) {
        return None;
    }
    record.statement.as_deref().map(normalise_statement)
}

/// The short subject of a statement a question may name: the first
/// backticked name when the statement starts with one (a code
/// relationship, `` `A` calls `B` ``), otherwise its first words, at most
/// [`SUBJECT_MAX_WORDS`] and at most half of them (rounded up), with
/// trailing punctuation dropped. `None` when that would be empty or hold
/// every word token of the statement.
pub fn subject_of(statement: &str) -> Option<String> {
    let text = normalise_statement(statement);
    let backticked = text.strip_prefix('`').and_then(|rest| {
        rest.split_once('`')
            .map(|(name, _)| name.trim().to_string())
            .filter(|name| !name.is_empty() && name.split_whitespace().count() <= SUBJECT_MAX_WORDS)
    });
    let subject = match backticked {
        Some(name) => name,
        None => {
            let words: Vec<&str> = text.split_whitespace().collect();
            if words.is_empty() {
                return None;
            }
            let take = SUBJECT_MAX_WORDS.min(words.len().div_ceil(2)).max(1);
            words[..take].join(" ")
        }
    };
    let subject = subject
        .trim_end_matches(|c: char| !c.is_alphanumeric())
        .to_string();
    if subject.is_empty() || tokens(&subject) == tokens(&text) {
        return None;
    }
    Some(subject)
}

/// The knowledge type as words (`architecture_decision` → `architecture
/// decision`), for questions.
pub fn type_words(knowledge_type: KnowledgeType) -> String {
    knowledge_type.as_str().replace('_', " ")
}

/// `text` ending in a sentence mark, so joined statements read as
/// sentences. Adds punctuation only, never a word token.
pub(crate) fn sentence(text: &str) -> String {
    let trimmed = text.trim_end();
    if trimmed.ends_with(['.', '!', '?']) {
        trimmed.to_string()
    } else {
        format!("{trimmed}.")
    }
}

/// The word tokens an answer-kind answer over `evidence` may hold:
/// [`TEMPLATE_WORDS`], the tokens of every [`may_quote`] evidence statement,
/// of every evidence id and of every evidence `valid_until` timestamp (as
/// `crate::model::iso_from_ms` writes it). Tokens are
/// `crate::canonical::tokens`. The validator (P07-R03) may use this as its
/// support set.
pub fn allowed_answer_tokens(evidence: &[&KnowledgeRecord]) -> BTreeSet<String> {
    let mut allowed: BTreeSet<String> = TEMPLATE_WORDS.iter().map(|w| w.to_string()).collect();
    for record in evidence {
        allowed.extend(tokens(&record.knowledge_id));
        if let Some(until) = record.valid_until_ms {
            allowed.extend(tokens(&iso_from_ms(until)));
        }
        if let Some(statement) = quoted(record) {
            allowed.extend(tokens(&statement));
        }
    }
    allowed
}

/// The seed of the template variant of an evidence-free item. It does not
/// depend on the generation seed, so the build seed and the held-out seed
/// ask an unknown subject with the same question: the same reflection id,
/// one leakage group, one partition (no paraphrase across partitions).
const EVIDENCE_FREE_VARIANT_SEED: u64 = 0;

/// A seeded variant of `key` for the item identified by `identity`.
fn pick_with(seed: u64, key: &str, identity: &str) -> Option<&'static str> {
    let options = templates::variants(key);
    if options.is_empty() {
        return None;
    }
    let index = seeded_u64(seed, key, identity) % options.len() as u64;
    options.get(index as usize).copied()
}

/// Collects candidates in emission order, dropping a repeated reflection id.
pub(crate) struct Emitter<'v> {
    view: &'v KnowledgeView,
    seed: u64,
    revision: String,
    created_at_ms: i64,
    seen: BTreeSet<String>,
    items: Vec<Reflection>,
}

impl<'v> Emitter<'v> {
    fn new(view: &'v KnowledgeView, seed: u64, revision: String, created_at_ms: i64) -> Self {
        Self {
            view,
            seed,
            revision,
            created_at_ms,
            seen: BTreeSet::new(),
            items: Vec::new(),
        }
    }

    /// The view being read. A copy of the reference, so callers can iterate
    /// it while emitting.
    pub(crate) fn view(&self) -> &'v KnowledgeView {
        self.view
    }

    pub(crate) fn seed(&self) -> u64 {
        self.seed
    }

    /// A seeded variant of `key` for the item identified by `identity`.
    fn pick(&self, key: &str, identity: &str) -> Option<&'static str> {
        pick_with(self.seed, key, identity)
    }

    /// Render a seeded question and answer variant of `category` with
    /// `values` and add the candidate over `evidence`. Callers pass only
    /// quotable statement text and subjects in `values` (T3).
    pub(crate) fn emit(
        &mut self,
        category: ReflectionCategory,
        values: &[(&str, &str)],
        evidence: &[&KnowledgeRecord],
    ) {
        if evidence.is_empty() {
            return;
        }
        let mut ids: Vec<&str> = evidence
            .iter()
            .map(|record| record.knowledge_id.as_str())
            .collect();
        ids.sort_unstable();
        ids.dedup();
        let identity = ids.join("\n");
        let (Some(question), Some(answer)) = (
            self.pick(&templates::question_key(category), &identity),
            self.pick(&templates::answer_key(category), &identity),
        ) else {
            return;
        };
        let question = templates::render(question, values);
        let answer = templates::render(answer, values);
        let reflection = Reflection::candidate(CandidateParts {
            project_key: &self.view.project_key,
            category,
            answer_kind: category.answer_kind(),
            question: &question,
            answer: &answer,
            evidence,
            generator_revision: &self.revision,
            seed: self.seed,
            created_at_ms: self.created_at_ms,
        });
        if self.seen.insert(reflection.reflection_id.clone()) {
            self.items.push(reflection);
        }
    }

    /// Render a seeded question and answer variant of `category` with
    /// `values` and add a candidate that cites no evidence (an
    /// unknown-subject abstention). `identity` keys the variant choice,
    /// which does not depend on the generation seed
    /// ([`EVIDENCE_FREE_VARIANT_SEED`]).
    /// Callers pass only fixed vocabulary text in `values`, never record
    /// text, and only categories whose fixed answers take no id
    /// ([`templates::robustness_evidence_count`] is `Some(0)`).
    pub(crate) fn emit_evidence_free(
        &mut self,
        category: ReflectionCategory,
        values: &[(&str, &str)],
        identity: &str,
    ) {
        if templates::robustness_evidence_count(category) != Some(0) {
            return;
        }
        let (Some(question), Some(answer)) = (
            pick_with(
                EVIDENCE_FREE_VARIANT_SEED,
                &templates::question_key(category),
                identity,
            ),
            pick_with(
                EVIDENCE_FREE_VARIANT_SEED,
                &templates::answer_key(category),
                identity,
            ),
        ) else {
            return;
        };
        let question = templates::render(question, values);
        let answer = templates::render(answer, values);
        let reflection = Reflection::candidate(CandidateParts {
            project_key: &self.view.project_key,
            category,
            answer_kind: category.answer_kind(),
            question: &question,
            answer: &answer,
            evidence: &[],
            generator_revision: &self.revision,
            seed: self.seed,
            created_at_ms: self.created_at_ms,
        });
        if self.seen.insert(reflection.reflection_id.clone()) {
            self.items.push(reflection);
        }
    }

    fn finish(self) -> Vec<Reflection> {
        self.items
    }
}

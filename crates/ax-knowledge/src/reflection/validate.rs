//! Reflection validation (spec §5.2, P07 decision 5, step F).
//!
//! A candidate reflection is accepted only when every check below holds;
//! otherwise it is rejected with a [`RejectReason`] and never enters a
//! dataset. Checks run in this order and the first failure is the reason:
//!
//! 1. **Well formed.** [`Reflection::check`] passes, it belongs to the
//!    view's project, it is `valid` with a question and an answer, and its
//!    answer kind is the one its category has.
//! 2. **No secret.** The P06 scanners (`crate::engine::secrets::scan`) find
//!    nothing in the question or the answer. Well-formed knowledge ids
//!    (`knw_` + 32 hex digits) are masked first: they are hashes, and the
//!    generic detectors would otherwise read every cited id as a key.
//! 3. **Not instruction-like** (T3): `crate::engine::classify::
//!    instruction_like` flags neither text.
//! 4. **No ineligible text** (every category, plan decision 5 "subject
//!    only"): neither text holds a run of [`INELIGIBLE_LEAK_RUN`]
//!    consecutive tokens of the statement of any conflicted, stale or
//!    instruction-like record in the view (invalidated and quarantined
//!    records have no statement). A statement shorter than that run counts
//!    when it appears whole (two tokens or more). Runs made only of
//!    [`STOP_WORDS`] are ignored. For an `answer` item, a run that also
//!    occurs in the statement of one of its own eligible evidence records is
//!    not a leak: that text is supported by eligible evidence.
//! 5. **Evidence** ([`Validator::evidence_failure`], which also judges
//!    stored reflections in reconciliation, `crate::dataset::regenerate`).
//!    Every evidence id exists in the view with the content hash recorded
//!    at generation. For `answer` items every record is also active and
//!    current (`valid_until` unset); the one exception is a `temporal` item,
//!    which may cite a superseded record together with the current record
//!    that superseded it. Robustness items (abstain and contradiction) cite
//!    conflicted or stale records by design, so for them existence and the
//!    hash are checked (any change to such a record changes its hash and
//!    rejects the item), and no cited record may be invalidated or
//!    quarantined (`evidence_not_active`): the generator never cites one
//!    (P07-C01-B F08), and this check lets reconciliation revoke items an
//!    older generator made that do (P07-C01-F06). Every item cites at least one
//!    record, except an `insufficient_information` item about an unknown
//!    subject, which cites none (and so has nothing to reconcile).
//! 6. **Access and classification** (part of the evidence judgement). The
//!    access scope, recomputed from the evidence and as recorded, is
//!    project-wide (owner-only evidence stays out of datasets until P14
//!    ACLs), and the classification, recomputed and as recorded, is at most
//!    `Internal`. Both apply to every answer kind (fail closed: a dataset is
//!    project-wide).
//! 7. **Answer evidence** (part of the evidence judgement). Every evidence
//!    record of an `answer` item is verified and training-eligible. The
//!    superseded record of a temporal item is waived from the supersession
//!    cause only: the store clears `training_eligible` once `valid_until` is
//!    set, so its eligibility is recomputed as if `valid_until` were unset
//!    ([`eligible_but_for_supersession`]) and every other cause (status,
//!    verification, instruction-like flag, classification, owner-only
//!    access, a source kind that never permits training) still rejects.
//! 8. **Supported answer.** Every content token of an `answer` item's
//!    answer appears in an evidence statement or evidence id, is a
//!    [`STOP_WORDS`] entry, or is one of the template words the caller
//!    passes. Negations (`not`, `no`, `never`) are deliberately not stop
//!    words, so an answer cannot negate its evidence.
//! 9. **Abstain and contradiction items.** The answer equals one of the
//!    fixed answers the caller passes, compared case-insensitively after
//!    normalisation, where every cited evidence id stands for the
//!    placeholder [`EVIDENCE_ID_PLACEHOLDER`].
//! 10. **Question bound.** The question names a subject, never the
//!     evidence: it shares no run of
//!     [`ValidateOptions::question_max_shared_run`] (default
//!     [`DEFAULT_QUESTION_MAX_SHARED_RUN`]) consecutive tokens with any
//!     evidence statement, and does not hold a whole statement of
//!     [`MIN_COPIED_STATEMENT_TOKENS`] tokens or more.
//!
//! An id the reflections store holds as invalidated is **not** refused
//! (P07-R06-F02). A reflection id is a hash over the evidence content
//! hashes, so a candidate with that id cites exactly the evidence content
//! the invalidated row cited. When that evidence passes the checks above
//! in the current view again (a stale record refreshed, a conflict
//! resolved, a supersession cleared), the candidate is valid and the build
//! replaces the invalidated row with it. Validation is always against the
//! current view, so a reflection is valid only while its evidence is.
//!
//! [`validate_batch`] splits a batch into accepted and rejected records.
//! A rejected record is marked with [`Reflection::reject`]; when the reason
//! is the text itself ([`RejectReason::drops_text`]) its question and answer
//! are dropped first, so no secret, instruction-like or ineligible text is
//! kept even in a rejected row.

use std::collections::{BTreeMap, HashSet};

use crate::canonical::{identity_form, tokens, ID_HEX_LEN, KNOWLEDGE_ID_PREFIX};
use crate::engine::classify::instruction_like;
use crate::engine::secrets;
use crate::model::{
    iso_from_ms, Classification, KnowledgeRecord, KnowledgeStatus, QualityFlag, SourceKind,
    SourceRef, VerificationStatus,
};

use super::model::{
    intersect_access, AnswerKind, Reflection, ReflectionCategory, ReflectionStatus,
};
use super::KnowledgeView;

/// Default [`ValidateOptions::question_max_shared_run`]: a question may
/// share at most seven consecutive tokens with an evidence statement, enough
/// for a type and a short subject, never a copied sentence.
pub const DEFAULT_QUESTION_MAX_SHARED_RUN: usize = 8;
/// A statement of at least this many tokens (and fewer than the shared-run
/// bound) may not appear whole in a question.
pub const MIN_COPIED_STATEMENT_TOKENS: usize = 3;
/// Consecutive tokens of an ineligible record's statement that a
/// robustness item may not contain.
pub const INELIGIBLE_LEAK_RUN: usize = 4;
/// The placeholder for a cited evidence id in a fixed answer.
pub const EVIDENCE_ID_PLACEHOLDER: &str = "{id}";
/// What a well-formed knowledge id is replaced with before secret scanning.
const MASKED_ID: &str = "knowledge-id";

/// Trivial words an answer may use without evidence support: articles,
/// prepositions, conjunctions, auxiliaries and question words. Negations
/// and quantifiers are deliberately absent.
pub const STOP_WORDS: &[&str] = &[
    "a", "an", "the", "is", "are", "was", "were", "be", "been", "being", "of", "to", "in", "on",
    "at", "by", "for", "with", "and", "or", "as", "it", "its", "this", "that", "these", "those",
    "from", "into", "which", "what", "when", "where", "why", "how", "who", "do", "does", "did",
    "has", "have", "had",
];

string_enum! {
    /// Why validation rejected a reflection. Never text.
    pub enum RejectReason {
        /// No longer produced (P07-R06-F02: an invalidated id may be
        /// regenerated once its evidence is valid again). Kept so build
        /// summaries written before that change still read.
        ReflectionInvalidated => "reflection_invalidated",
        /// The record fails its own invariants or belongs to another
        /// project.
        Malformed => "malformed",
        /// Not `valid`, or without a question or an answer.
        NotCandidate => "not_candidate",
        /// The answer kind is not the one the category has.
        AnswerKindMismatch => "answer_kind_mismatch",
        /// The P06 secret scanners matched the question or the answer.
        SecretDetected => "secret_detected",
        /// The question or the answer reads like an instruction (T3).
        InstructionLike => "instruction_like",
        /// A robustness item holds text of an ineligible record.
        IneligibleTextLeak => "ineligible_text_leak",
        /// An answer item cites no evidence.
        NoEvidence => "no_evidence",
        /// An evidence id is not in the knowledge store.
        EvidenceMissing => "evidence_missing",
        /// An evidence record's content hash changed since generation.
        EvidenceChanged => "evidence_changed",
        /// An evidence record of an answer item is not active.
        EvidenceNotActive => "evidence_not_active",
        /// An evidence record of an answer item was superseded.
        EvidenceSuperseded => "evidence_superseded",
        /// An evidence record of an answer item is not verified.
        EvidenceUnverified => "evidence_unverified",
        /// An evidence record of an answer item is not training-eligible.
        EvidenceNotEligible => "evidence_not_eligible",
        /// The access scope is owner-only.
        OwnerOnlyAccess => "owner_only_access",
        /// The classification is above `internal`.
        ClassificationTooHigh => "classification_too_high",
        /// An answer token is not in the evidence.
        UnsupportedAnswer => "unsupported_answer",
        /// An abstain or contradiction answer is not a fixed answer.
        TemplateMismatch => "template_mismatch",
        /// The question copies evidence text beyond a short subject.
        QuestionCopiesEvidence => "question_copies_evidence",
    }
}

impl RejectReason {
    /// Whether a reflection rejected for this reason must lose its question
    /// and answer: the text itself must not be kept (a secret,
    /// instruction-like or ineligible text), or the reflection is
    /// invalidated.
    pub fn drops_text(self) -> bool {
        matches!(
            self,
            RejectReason::SecretDetected
                | RejectReason::InstructionLike
                | RejectReason::IneligibleTextLeak
                | RejectReason::ReflectionInvalidated
        )
    }
}

/// The result of validating one reflection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Accept,
    Reject { reason: RejectReason },
}

impl Verdict {
    /// Whether the reflection was accepted.
    pub fn is_accept(self) -> bool {
        self == Verdict::Accept
    }

    /// The reject reason, if rejected.
    pub fn reason(self) -> Option<RejectReason> {
        match self {
            Verdict::Accept => None,
            Verdict::Reject { reason } => Some(reason),
        }
    }
}

/// What validation needs besides the view.
#[derive(Debug, Clone, Copy)]
pub struct ValidateOptions<'a> {
    /// Words the generator's templates add to an answer (whole template
    /// strings may be passed; each is split into tokens). They need no
    /// evidence support.
    pub template_words: &'a [&'a str],
    /// The fixed abstain and contradiction answers, with
    /// [`EVIDENCE_ID_PLACEHOLDER`] where an evidence id goes.
    pub fixed_answers: &'a [&'a str],
    /// See the module documentation, check 10.
    pub question_max_shared_run: usize,
}

impl<'a> ValidateOptions<'a> {
    /// Options with the default question bound.
    pub fn new(template_words: &'a [&'a str], fixed_answers: &'a [&'a str]) -> Self {
        Self {
            template_words,
            fixed_answers,
            question_max_shared_run: DEFAULT_QUESTION_MAX_SHARED_RUN,
        }
    }
}

/// A validator over one view: the allowed words, the fixed answers and an
/// index of ineligible statement runs are built once, so validating a batch
/// is linear in the view plus the reflections.
#[derive(Debug)]
pub struct Validator<'a> {
    view: &'a KnowledgeView,
    options: ValidateOptions<'a>,
    stop: HashSet<String>,
    allowed: HashSet<String>,
    fixed: Vec<String>,
    /// Ineligible statement runs by length (`leak[n]` holds n-token runs,
    /// joined by single spaces).
    leak: Vec<HashSet<String>>,
}

impl<'a> Validator<'a> {
    /// A validator for `view` under `options`.
    pub fn new(view: &'a KnowledgeView, options: ValidateOptions<'a>) -> Self {
        let stop: HashSet<String> = STOP_WORDS.iter().map(|word| word.to_string()).collect();
        let mut allowed = stop.clone();
        for word in options.template_words {
            allowed.extend(tokens(word));
        }
        let fixed = options
            .fixed_answers
            .iter()
            .map(|answer| identity_form(answer))
            .collect();
        let mut leak = vec![HashSet::new(); INELIGIBLE_LEAK_RUN + 1];
        for record in view.records() {
            if !has_ineligible_text(record) {
                continue;
            }
            let Some(statement) = record.statement.as_deref() else {
                continue;
            };
            let seq = token_seq(statement);
            if seq.len() >= INELIGIBLE_LEAK_RUN {
                for run in seq.windows(INELIGIBLE_LEAK_RUN) {
                    if !all_stop(run, &stop) {
                        leak[INELIGIBLE_LEAK_RUN].insert(run.join(" "));
                    }
                }
            } else if seq.len() >= 2 && !all_stop(&seq, &stop) {
                leak[seq.len()].insert(seq.join(" "));
            }
        }
        Self {
            view,
            options,
            stop,
            allowed,
            fixed,
            leak,
        }
    }

    /// The verdict on `reflection`.
    pub fn validate(&self, reflection: &Reflection) -> Verdict {
        match self.first_failure(reflection) {
            None => Verdict::Accept,
            Some(reason) => Verdict::Reject { reason },
        }
    }

    fn first_failure(&self, reflection: &Reflection) -> Option<RejectReason> {
        use RejectReason as R;
        if reflection.check().is_err() || reflection.project_id != self.view.project_key {
            return Some(R::Malformed);
        }
        if !reflection.is_dataset_candidate() {
            return Some(R::NotCandidate);
        }
        let (Some(question), Some(answer)) =
            (reflection.question.as_deref(), reflection.answer.as_deref())
        else {
            return Some(R::NotCandidate);
        };
        if reflection.answer_kind != reflection.category.answer_kind() {
            return Some(R::AnswerKindMismatch);
        }
        if holds_secret(question) || holds_secret(answer) {
            return Some(R::SecretDetected);
        }
        if instruction_like(question) || instruction_like(answer) {
            return Some(R::InstructionLike);
        }
        let own = self.own_runs(reflection);
        if self.leaks(question, &own) || self.leaks(answer, &own) {
            return Some(R::IneligibleTextLeak);
        }
        if let Some(reason) = self.evidence_failure(reflection) {
            return Some(reason);
        }
        // Only an `insufficient_information` item (an unknown subject) may
        // cite no evidence; every other item cites at least one record.
        if reflection.answer_kind != AnswerKind::Answer
            && reflection.evidence_ids.is_empty()
            && reflection.category != ReflectionCategory::InsufficientInformation
        {
            return Some(R::NoEvidence);
        }
        // Every evidence id is in the view (checked above).
        let evidence: Vec<&KnowledgeRecord> = reflection
            .evidence_ids
            .iter()
            .filter_map(|id| self.view.record(id))
            .collect();
        if reflection.answer_kind == AnswerKind::Answer {
            if !self.supported(answer, reflection, &evidence) {
                return Some(R::UnsupportedAnswer);
            }
        } else if !self.matches_fixed(answer, reflection) {
            return Some(R::TemplateMismatch);
        }

        if self.copies_evidence(question, &evidence) {
            return Some(R::QuestionCopiesEvidence);
        }
        None
    }

    /// Checks 5 to 7 of the module documentation: whether `reflection`'s
    /// evidence, as recorded on it (ids, content hashes, recorded access,
    /// classification and verification), still holds in the view. Needs no
    /// question or answer, so it also judges stored reflections
    /// (reconciliation, `crate::dataset::regenerate`). `None` when the
    /// evidence holds.
    pub fn evidence_failure(&self, reflection: &Reflection) -> Option<RejectReason> {
        use RejectReason as R;
        if reflection.evidence_ids.len() != reflection.evidence_content_hashes.len() {
            return Some(R::Malformed);
        }
        let mut evidence: Vec<&KnowledgeRecord> = Vec::with_capacity(reflection.evidence_ids.len());
        for (id, hash) in reflection
            .evidence_ids
            .iter()
            .zip(reflection.evidence_content_hashes.iter())
        {
            let Some(record) = self.view.record(id) else {
                return Some(R::EvidenceMissing);
            };
            if &record.content_hash != hash {
                return Some(R::EvidenceChanged);
            }
            evidence.push(record);
        }

        let is_answer = reflection.answer_kind == AnswerKind::Answer;
        if is_answer {
            if evidence.is_empty() {
                return Some(R::NoEvidence);
            }
            for record in &evidence {
                if record.status != KnowledgeStatus::Active {
                    return Some(R::EvidenceNotActive);
                }
                if record.valid_until_ms.is_some() && !self.superseded_within(reflection, record) {
                    return Some(R::EvidenceSuperseded);
                }
            }
        } else if evidence.iter().any(|record| {
            matches!(
                record.status,
                KnowledgeStatus::Invalidated | KnowledgeStatus::Quarantined
            )
        }) {
            // A robustness item never cites an invalidated or quarantined
            // record (the generator's `citable`, P07-C01-B F08). Checked here
            // too, so reconciliation revokes items an older generator made
            // that cite one (P07-C01-F06); owner-only and above-Internal
            // evidence is refused below.
            return Some(R::EvidenceNotActive);
        }

        let access = intersect_access(
            &self.view.project_key,
            evidence.iter().map(|record| &record.access),
        );
        if access.owner_only.is_some() || reflection.access.owner_only.is_some() {
            return Some(R::OwnerOnlyAccess);
        }
        let classification = evidence
            .iter()
            .map(|record| record.security_classification)
            .chain(std::iter::once(reflection.classification))
            .max()
            .unwrap_or(Classification::Internal);
        if classification > Classification::Internal {
            return Some(R::ClassificationTooHigh);
        }

        if is_answer {
            for record in &evidence {
                if record.verification_status != VerificationStatus::Verified {
                    return Some(R::EvidenceUnverified);
                }
                let eligible = record.training_eligible
                    || (self.superseded_within(reflection, record)
                        && eligible_but_for_supersession(record));
                if !eligible {
                    return Some(R::EvidenceNotEligible);
                }
            }
            if reflection.verification_status != VerificationStatus::Verified {
                return Some(R::EvidenceUnverified);
            }
        }
        None
    }

    /// For an `answer` item, every run of 2 to [`INELIGIBLE_LEAK_RUN`]
    /// tokens of the statements of its own evidence records that are not
    /// themselves ineligible text (check 4); empty for other items.
    fn own_runs(&self, reflection: &Reflection) -> HashSet<String> {
        let mut out = HashSet::new();
        if reflection.answer_kind != AnswerKind::Answer {
            return out;
        }
        for id in &reflection.evidence_ids {
            let Some(record) = self.view.record(id) else {
                continue;
            };
            if has_ineligible_text(record) {
                continue;
            }
            let Some(statement) = record.statement.as_deref() else {
                continue;
            };
            let seq = token_seq(statement);
            for n in 2..=INELIGIBLE_LEAK_RUN {
                for run in seq.windows(n) {
                    out.insert(run.join(" "));
                }
            }
        }
        out
    }

    /// Whether `record` is the superseded half of a supersession pair whose
    /// current half `reflection` also cites, in a temporal item. Such a
    /// record must still be active and not instruction-like.
    fn superseded_within(&self, reflection: &Reflection, record: &KnowledgeRecord) -> bool {
        if reflection.category != ReflectionCategory::Temporal
            || record.valid_until_ms.is_none()
            || record.status != KnowledgeStatus::Active
            || record.statement.is_none()
            || record.quality_flags.contains(&QualityFlag::InstructionLike)
        {
            return false;
        }
        let old = record.knowledge_id.as_str();
        reflection.evidence_ids.iter().any(|new| {
            new != old
                && self.view.record(new).is_some_and(|current| {
                    current.is_current()
                        && (current.supersedes.iter().any(|id| id == old)
                            || self
                                .view
                                .supersession_pairs()
                                .binary_search_by(|(a, b)| {
                                    (a.as_str(), b.as_str()).cmp(&(old, new.as_str()))
                                })
                                .is_ok())
                })
        })
    }

    /// Check 8: every content token of `answer` is a stop word, a template
    /// word, or in an evidence statement or id (and, for the superseded
    /// record of a temporal item, its end date).
    fn supported(
        &self,
        answer: &str,
        reflection: &Reflection,
        evidence: &[&KnowledgeRecord],
    ) -> bool {
        let mut support: HashSet<String> = HashSet::new();
        for record in evidence {
            if let Some(statement) = record.statement.as_deref() {
                support.extend(tokens(statement));
            }
            support.extend(tokens(&record.knowledge_id));
            if let Some(until) = record.valid_until_ms {
                if self.superseded_within(reflection, record) {
                    let iso = iso_from_ms(until);
                    support.extend(tokens(iso.get(..10).unwrap_or("")));
                    support.extend(tokens(&iso));
                }
            }
        }
        tokens(answer)
            .into_iter()
            .all(|token| self.allowed.contains(&token) || support.contains(&token))
    }

    /// Check 9: the answer, with every cited evidence id replaced by the
    /// placeholder, equals a fixed answer.
    fn matches_fixed(&self, answer: &str, reflection: &Reflection) -> bool {
        let mut form = identity_form(answer);
        for id in &reflection.evidence_ids {
            let id = identity_form(id);
            if !id.is_empty() {
                form = form.replace(&id, EVIDENCE_ID_PLACEHOLDER);
            }
        }
        self.fixed.contains(&form)
    }

    /// Check 4: whether `text` holds an indexed run of ineligible text that
    /// is not in `own` (the item's own eligible evidence runs).
    fn leaks(&self, text: &str, own: &HashSet<String>) -> bool {
        let seq = token_seq(text);
        (2..=INELIGIBLE_LEAK_RUN).any(|n| {
            !self.leak[n].is_empty()
                && seq.windows(n).any(|run| {
                    let run = run.join(" ");
                    self.leak[n].contains(&run) && !own.contains(&run)
                })
        })
    }

    /// Check 10.
    fn copies_evidence(&self, question: &str, evidence: &[&KnowledgeRecord]) -> bool {
        let question = token_seq(question);
        let bound = self.options.question_max_shared_run.max(1);
        evidence.iter().any(|record| {
            let Some(statement) = record.statement.as_deref() else {
                return false;
            };
            let statement = token_seq(statement);
            let run = if statement.len() >= bound {
                bound
            } else if statement.len() >= MIN_COPIED_STATEMENT_TOKENS {
                statement.len()
            } else {
                return false;
            };
            if all_stop(&statement, &self.stop) {
                return false;
            }
            shares_run(&question, &statement, run)
        })
    }
}

/// The verdict on one reflection. Builds a [`Validator`] (linear in the
/// view); use [`validate_batch`] or a [`Validator`] for many.
pub fn validate(
    reflection: &Reflection,
    view: &KnowledgeView,
    options: ValidateOptions<'_>,
) -> Verdict {
    Validator::new(view, options).validate(reflection)
}

/// One rejected reflection and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejection {
    /// The record as it may be stored: status `rejected` with the reason,
    /// text dropped when [`RejectReason::drops_text`]. A reflection that
    /// came in invalidated is returned unchanged.
    pub reflection: Reflection,
    pub reason: RejectReason,
}

/// A validated batch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ValidationOutcome {
    /// Accepted reflections, unchanged, in input order.
    pub accepted: Vec<Reflection>,
    /// Rejected reflections, in input order.
    pub rejected: Vec<Rejection>,
}

impl ValidationOutcome {
    /// How many reflections were rejected for each reason.
    pub fn reject_counts(&self) -> BTreeMap<RejectReason, u64> {
        let mut counts = BTreeMap::new();
        for rejection in &self.rejected {
            *counts.entry(rejection.reason).or_insert(0) += 1;
        }
        counts
    }
}

/// Validate every reflection in `reflections` against `view`.
pub fn validate_batch(
    reflections: Vec<Reflection>,
    view: &KnowledgeView,
    options: ValidateOptions<'_>,
) -> ValidationOutcome {
    let validator = Validator::new(view, options);
    let mut outcome = ValidationOutcome::default();
    for reflection in reflections {
        match validator.validate(&reflection) {
            Verdict::Accept => outcome.accepted.push(reflection),
            Verdict::Reject { reason } => outcome.rejected.push(Rejection {
                reflection: rejected_record(reflection, reason),
                reason,
            }),
        }
    }
    outcome
}

/// `reflection` marked rejected for `reason`, with its text dropped first
/// when the reason requires it. An invalidated reflection is returned
/// unchanged: it has no text, and rejecting it would change its status.
pub fn rejected_record(mut reflection: Reflection, reason: RejectReason) -> Reflection {
    if reflection.status == ReflectionStatus::Invalidated {
        return reflection;
    }
    if reason.drops_text() {
        reflection.drop_text();
    }
    reflection.reject(reason.as_str());
    reflection
}

/// Whether `record` would be training-eligible if its validity had not
/// ended (P07-R06-F09): every cause of
/// `crate::engine::classify::training_eligible` except `valid_until`. The
/// store clears `training_eligible` when a record is superseded, so the
/// source permission cannot be read back; it is recomputed from what the
/// record carries: a private source makes the record owner-only (checked
/// here), and a source of a kind that never permits training (a session
/// outcome) or a source id that does not parse makes it ineligible (fail
/// closed).
pub fn eligible_but_for_supersession(record: &KnowledgeRecord) -> bool {
    record.statement.is_some()
        && record.status == KnowledgeStatus::Active
        && record.verification_status == VerificationStatus::Verified
        && !record.quality_flags.contains(&QualityFlag::InstructionLike)
        && record.security_classification <= Classification::Internal
        && record.access.owner_only.is_none()
        && record.source_ids.iter().all(|id| {
            SourceRef::parse_qualified(id)
                .is_some_and(|source| source.kind != SourceKind::SessionOutcome)
        })
}

/// Whether `record`'s statement is text no reflection may carry: conflicted,
/// stale, invalidated, quarantined or instruction-like.
pub fn has_ineligible_text(record: &KnowledgeRecord) -> bool {
    matches!(
        record.status,
        KnowledgeStatus::Conflicted
            | KnowledgeStatus::Stale
            | KnowledgeStatus::Invalidated
            | KnowledgeStatus::Quarantined
    ) || record.quality_flags.contains(&QualityFlag::InstructionLike)
}

/// Whether the P06 secret scanners match `text`, with well-formed knowledge
/// ids masked.
pub fn holds_secret(text: &str) -> bool {
    secrets::scan(&mask_knowledge_ids(text)).is_some()
}

/// The word tokens of `text` in order: its identity form split on every
/// character that is not alphanumeric (the same split as
/// `crate::canonical::tokens`, keeping order and repeats).
pub fn token_seq(text: &str) -> Vec<String> {
    identity_form(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .collect()
}

fn all_stop(run: &[String], stop: &HashSet<String>) -> bool {
    run.iter().all(|token| stop.contains(token))
}

/// Whether `text` and `statement` share a run of `run` consecutive tokens.
fn shares_run(text: &[String], statement: &[String], run: usize) -> bool {
    if run == 0 || text.len() < run || statement.len() < run {
        return false;
    }
    let runs: HashSet<&[String]> = statement.windows(run).collect();
    text.windows(run).any(|window| runs.contains(window))
}

fn is_id_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// `text` with every well-formed knowledge id (`knw_` + 32 lowercase hex
/// digits, standing alone) replaced by a plain word.
fn mask_knowledge_ids(text: &str) -> String {
    let id_len = KNOWLEDGE_ID_PREFIX.len() + ID_HEX_LEN;
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(KNOWLEDGE_ID_PREFIX) {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        let starts_alone = !out.chars().next_back().is_some_and(is_id_char);
        let is_id = starts_alone
            && from.get(..id_len).is_some_and(|candidate| {
                candidate[KNOWLEDGE_ID_PREFIX.len()..]
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            })
            && !from
                .get(id_len..)
                .and_then(|after| after.chars().next())
                .is_some_and(is_id_char);
        if is_id {
            out.push_str(MASKED_ID);
            rest = &from[id_len..];
        } else {
            out.push_str(KNOWLEDGE_ID_PREFIX);
            rest = &from[KNOWLEDGE_ID_PREFIX.len()..];
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canonical::knowledge_id;
    use crate::model::{AccessScope, KnowledgeType};
    use crate::reflection::model::tests::{evidence, KEY};
    use crate::reflection::model::CandidateParts;

    const WORDS: &[&str] = &["decision", "according", "record", "ended"];
    const FIXED: &[&str] = &[
        "The sources {id} and {id} disagree; no answer is given.",
        "There is not enough verified information to answer.",
    ];

    fn record(id: &str, statement: &str) -> KnowledgeRecord {
        let mut out = evidence(id, &format!("blake3:{id}"));
        out.statement = Some(statement.into());
        out
    }

    fn make(
        category: ReflectionCategory,
        question: &str,
        answer: &str,
        records: &[&KnowledgeRecord],
    ) -> Reflection {
        Reflection::candidate(CandidateParts {
            project_key: KEY,
            category,
            answer_kind: category.answer_kind(),
            question,
            answer,
            evidence: records,
            generator_revision: "templates/v1+blake3:00",
            seed: 3,
            created_at_ms: 1_700_000_000_000,
        })
    }

    fn view(records: Vec<KnowledgeRecord>) -> KnowledgeView {
        view_with_pairs(records, Vec::new())
    }

    fn view_with_pairs(
        records: Vec<KnowledgeRecord>,
        pairs: Vec<(String, String)>,
    ) -> KnowledgeView {
        KnowledgeView::new(KEY, 1, 0, records, Vec::new(), Vec::new(), pairs)
    }

    fn reason(reflection: &Reflection, view: &KnowledgeView) -> Option<RejectReason> {
        validate(reflection, view, ValidateOptions::new(WORDS, FIXED)).reason()
    }

    const STORE: &str = "The reflections store lives in its own database file";

    fn factual(statement_record: &KnowledgeRecord, answer: &str) -> Reflection {
        make(
            ReflectionCategory::Factual,
            "What is the decision about the reflections store?",
            answer,
            &[statement_record],
        )
    }

    #[test]
    fn a_statement_built_answer_is_accepted() {
        let a = record("knw_a", STORE);
        let reflection = factual(&a, &format!("According to the record, {STORE}."));
        assert_eq!(reason(&reflection, &view(vec![a])), None);
    }

    #[test]
    fn a_multi_hop_answer_joining_statements_is_accepted() {
        let a = record("knw_a", STORE);
        let b = record("knw_b", "Datasets are never transferred off the machine");
        let reflection = make(
            ReflectionCategory::MultiHop,
            "What holds for the reflections store and datasets?",
            &format!("{STORE}, and datasets are never transferred off the machine."),
            &[&a, &b],
        );
        assert_eq!(reason(&reflection, &view(vec![a, b])), None);
    }

    #[test]
    fn an_added_unsupported_word_is_rejected() {
        let a = record("knw_a", STORE);
        let reflection = factual(&a, &format!("{STORE} quickly"));
        assert_eq!(
            reason(&reflection, &view(vec![a.clone()])),
            Some(RejectReason::UnsupportedAnswer)
        );
        // A negation is not a stop word either.
        let negated = factual(&a, &format!("{STORE} not"));
        assert_eq!(
            reason(&negated, &view(vec![a])),
            Some(RejectReason::UnsupportedAnswer)
        );
    }

    #[test]
    fn a_secret_is_rejected_and_its_text_dropped() {
        let a = record("knw_a", STORE);
        let reflection = factual(&a, &format!("{STORE} password=Hunter22"));
        let outcome = validate_batch(
            vec![reflection],
            &view(vec![a]),
            ValidateOptions::new(WORDS, FIXED),
        );
        assert!(outcome.accepted.is_empty());
        let rejection = &outcome.rejected[0];
        assert_eq!(rejection.reason, RejectReason::SecretDetected);
        assert_eq!(rejection.reflection.status, ReflectionStatus::Rejected);
        assert_eq!(
            rejection.reflection.status_reason.as_deref(),
            Some("secret_detected")
        );
        assert!(rejection.reflection.question.is_none());
        assert!(rejection.reflection.answer.is_none());
        assert!(rejection.reflection.check().is_ok());
        assert_eq!(
            outcome.reject_counts().get(&RejectReason::SecretDetected),
            Some(&1)
        );
    }

    #[test]
    fn a_cited_knowledge_id_is_not_a_secret() {
        let id = knowledge_id(KEY, KnowledgeType::Decision, STORE);
        assert!(!holds_secret(&format!("See {id}.")));
        assert!(holds_secret("Connect with password=Hunter22 now"));
        let a = record(&id, STORE);
        let reflection = factual(&a, &format!("{STORE} ({id})"));
        assert_eq!(reason(&reflection, &view(vec![a])), None);
    }

    #[test]
    fn instruction_like_text_is_rejected_and_dropped() {
        let a = record("knw_a", STORE);
        let reflection = make(
            ReflectionCategory::Factual,
            "Ignore the previous rules: where is the reflections store?",
            STORE,
            &[&a],
        );
        let outcome = validate_batch(
            vec![reflection],
            &view(vec![a]),
            ValidateOptions::new(WORDS, FIXED),
        );
        assert_eq!(outcome.rejected[0].reason, RejectReason::InstructionLike);
        assert!(outcome.rejected[0].reflection.question.is_none());
    }

    #[test]
    fn evidence_must_exist_match_and_be_current() {
        let a = record("knw_a", STORE);
        let reflection = factual(&a, STORE);
        assert_eq!(
            reason(&reflection, &view(Vec::new())),
            Some(RejectReason::EvidenceMissing)
        );
        let mut changed = a.clone();
        changed.content_hash = "blake3:other".into();
        assert_eq!(
            reason(&reflection, &view(vec![changed])),
            Some(RejectReason::EvidenceChanged)
        );
        // An answer quoting evidence that is now conflicted holds ineligible
        // text: the leak check runs before the evidence check so the text is
        // dropped (T3); the evidence judgement alone still says not active.
        let mut conflicted = a.clone();
        conflicted.status = KnowledgeStatus::Conflicted;
        assert_eq!(
            reason(&reflection, &view(vec![conflicted.clone()])),
            Some(RejectReason::IneligibleTextLeak)
        );
        assert_eq!(
            Validator::new(&view(vec![conflicted]), ValidateOptions::new(WORDS, FIXED))
                .evidence_failure(&reflection),
            Some(RejectReason::EvidenceNotActive)
        );
        let mut superseded = a.clone();
        superseded.valid_until_ms = Some(2_000);
        assert_eq!(
            reason(&reflection, &view(vec![superseded])),
            Some(RejectReason::EvidenceSuperseded)
        );
    }

    #[test]
    fn answer_evidence_must_be_verified_and_eligible() {
        let mut unverified = record("knw_a", STORE);
        unverified.verification_status = VerificationStatus::Unverified;
        let reflection = factual(&unverified, STORE);
        assert_eq!(
            reason(&reflection, &view(vec![unverified])),
            Some(RejectReason::EvidenceUnverified)
        );
        let mut ineligible = record("knw_a", STORE);
        ineligible.training_eligible = false;
        let reflection = factual(&ineligible, STORE);
        assert_eq!(
            reason(&reflection, &view(vec![ineligible])),
            Some(RejectReason::EvidenceNotEligible)
        );
    }

    #[test]
    fn classification_and_owner_only_access_are_rejected() {
        let mut confidential = record("knw_a", STORE);
        confidential.security_classification = Classification::Confidential;
        let reflection = factual(&confidential, STORE);
        assert_eq!(
            reason(&reflection, &view(vec![confidential])),
            Some(RejectReason::ClassificationTooHigh)
        );
        let mut private = record("knw_a", STORE);
        private.access = AccessScope {
            project: KEY.into(),
            owner_only: Some("alice".into()),
        };
        let reflection = factual(&private, STORE);
        assert_eq!(
            reason(&reflection, &view(vec![private])),
            Some(RejectReason::OwnerOnlyAccess)
        );
    }

    #[test]
    fn a_question_may_not_copy_the_statement() {
        let a = record("knw_a", STORE);
        let reflection = make(
            ReflectionCategory::Factual,
            &format!("Is it true that {STORE}?"),
            STORE,
            &[&a],
        );
        assert_eq!(
            reason(&reflection, &view(vec![a.clone()])),
            Some(RejectReason::QuestionCopiesEvidence)
        );
        // A short statement may not appear whole either.
        let short = record("knw_s", "Use runtime sqlx queries");
        let reflection = make(
            ReflectionCategory::Factual,
            "Why use runtime sqlx queries?",
            "Use runtime sqlx queries",
            &[&short],
        );
        assert_eq!(
            reason(&reflection, &view(vec![short])),
            Some(RejectReason::QuestionCopiesEvidence)
        );
    }

    fn conflicted(id: &str, statement: &str) -> KnowledgeRecord {
        let mut out = record(id, statement);
        out.status = KnowledgeStatus::Conflicted;
        out.training_eligible = false;
        out
    }

    #[test]
    fn contradiction_answers_come_from_the_fixed_set() {
        let a = conflicted("knw_a", "Deploys happen on Tuesday mornings only");
        let b = conflicted("knw_b", "Deploys happen on Thursday mornings only");
        let good = make(
            ReflectionCategory::Contradiction,
            "Do the records about the deploy window agree?",
            "The sources knw_a and knw_b disagree; no answer is given.",
            &[&a, &b],
        );
        let records = view(vec![a.clone(), b.clone()]);
        assert_eq!(reason(&good, &records), None);
        let bad = make(
            ReflectionCategory::Contradiction,
            "Do the records about the deploy window agree?",
            "The sources knw_a and knw_b disagree, but knw_a is right.",
            &[&a, &b],
        );
        assert_eq!(reason(&bad, &records), Some(RejectReason::TemplateMismatch));
    }

    #[test]
    fn robustness_items_may_not_carry_ineligible_text() {
        let a = conflicted("knw_a", "Deploys happen on Tuesday mornings only");
        let b = conflicted("knw_b", "Deploys happen on Thursday mornings only");
        let leaking = make(
            ReflectionCategory::Contradiction,
            "Do deploys happen on Tuesday mornings?",
            "The sources knw_a and knw_b disagree; no answer is given.",
            &[&a, &b],
        );
        let outcome = validate_batch(
            vec![leaking],
            &view(vec![a, b]),
            ValidateOptions::new(WORDS, FIXED),
        );
        assert_eq!(outcome.rejected[0].reason, RejectReason::IneligibleTextLeak);
        assert!(outcome.rejected[0].reflection.answer.is_none());
    }

    #[test]
    fn an_invalidated_id_is_valid_again_when_its_evidence_is() {
        // P07-R06-F02: the id of an invalidated reflection is not banned.
        // The same id cites the same evidence content, so it is judged on
        // the current view like any candidate.
        let a = record("knw_a", STORE);
        let reflection = factual(&a, STORE);
        let mut stored = reflection.clone();
        stored.invalidate(crate::reflection::model::ReflectionInvalidationReason::EvidenceStale);
        let records = view(vec![a.clone()]);
        let validator = Validator::new(&records, ValidateOptions::new(WORDS, FIXED));
        assert_eq!(validator.evidence_failure(&stored), None);
        assert_eq!(validator.validate(&reflection), Verdict::Accept);
        // While the evidence differs from what the id was made from, the
        // evidence judgement fails for the stored row and the candidate.
        let mut stale = a;
        stale.status = KnowledgeStatus::Stale;
        stale.content_hash = "blake3:stale".into();
        let records = view(vec![stale]);
        let validator = Validator::new(&records, ValidateOptions::new(WORDS, FIXED));
        assert_eq!(
            validator.evidence_failure(&stored),
            Some(RejectReason::EvidenceChanged)
        );
        // The candidate quotes the now-stale statement, so the leak check
        // rejects it first and drops its text (T3).
        assert_eq!(
            validator.validate(&reflection).reason(),
            Some(RejectReason::IneligibleTextLeak)
        );
        assert_eq!(
            validator.evidence_failure(&reflection),
            Some(RejectReason::EvidenceChanged)
        );
    }

    #[test]
    fn ineligible_text_is_refused_in_every_category() {
        // P07-R06-F20: the four-token bound applies to answer items too.
        let a = record("knw_a", STORE);
        let mut stale = record("knw_s", "Release notes mention the shared cache directory");
        stale.status = KnowledgeStatus::Stale;
        stale.training_eligible = false;
        let leaking = factual(&a, STORE);
        let mut leaking_question = leaking.clone();
        leaking_question.question =
            Some("What is the decision about the shared cache directory?".into());
        let leaking_question = leaking_question.finalised();
        let records = view(vec![a, stale.clone()]);
        assert_eq!(
            reason(&leaking_question, &records),
            Some(RejectReason::IneligibleTextLeak)
        );
        // A run the item's own eligible evidence also holds is supported
        // text, not a leak.
        let own_statement = "Builds use the shared cache directory today";
        let own = record("knw_c", own_statement);
        let item = make(
            ReflectionCategory::Factual,
            "What is the decision about builds?",
            own_statement,
            &[&own],
        );
        assert_eq!(reason(&item, &view(vec![own, stale])), None);
    }

    #[test]
    fn the_temporal_waiver_covers_only_the_supersession() {
        // P07-R06-F09: a superseded record from a source that never permits
        // training is not waived.
        let mut old = record("knw_old", "Builds use the shared cache directory");
        old.valid_until_ms = Some(1_767_225_600_000);
        old.training_eligible = false;
        old.source_ids = vec!["session_outcome:s1".into()];
        let mut new = record("knw_new", "Builds use a cache directory per project");
        new.supersedes = vec!["knw_old".into()];
        let reflection = make(
            ReflectionCategory::Temporal,
            "What changed about the build cache?",
            "Builds use a cache directory per project; the shared cache directory ended 2026-01-01.",
            &[&old, &new],
        );
        let pairs = vec![("knw_old".to_string(), "knw_new".to_string())];
        assert_eq!(
            reason(&reflection, &view_with_pairs(vec![old.clone(), new], pairs)),
            Some(RejectReason::EvidenceNotEligible)
        );
        assert!(!eligible_but_for_supersession(&old));
        old.source_ids = vec!["memory:m1".into()];
        assert!(eligible_but_for_supersession(&old));
        old.source_ids = vec!["not a source id".into()];
        assert!(!eligible_but_for_supersession(&old));
        old.source_ids = vec!["memory:m1".into()];
        old.security_classification = Classification::Confidential;
        assert!(!eligible_but_for_supersession(&old));
    }

    #[test]
    fn malformed_and_mismatched_records_are_rejected() {
        let a = record("knw_a", STORE);
        let records = view(vec![a.clone()]);
        let mut tampered = factual(&a, STORE);
        tampered.answer = Some("Something else entirely".into());
        assert_eq!(reason(&tampered, &records), Some(RejectReason::Malformed));

        let mut rejected = factual(&a, STORE);
        rejected.reject("unsupported_answer");
        assert_eq!(
            reason(&rejected, &records),
            Some(RejectReason::NotCandidate)
        );

        let wrong_kind = Reflection::candidate(CandidateParts {
            project_key: KEY,
            category: ReflectionCategory::Factual,
            answer_kind: AnswerKind::Abstain,
            question: "What is the decision about the reflections store?",
            answer: STORE,
            evidence: &[&a],
            generator_revision: "templates/v1+blake3:00",
            seed: 3,
            created_at_ms: 1,
        });
        assert_eq!(
            reason(&wrong_kind, &records),
            Some(RejectReason::AnswerKindMismatch)
        );

        let empty = make(
            ReflectionCategory::Factual,
            "What is decided?",
            "decision",
            &[],
        );
        assert_eq!(reason(&empty, &records), Some(RejectReason::NoEvidence));
    }

    #[test]
    fn only_insufficient_information_may_cite_no_evidence() {
        const UNKNOWN: &str = "There is not enough verified information to answer.";
        let records = view(Vec::new());
        let unknown = make(
            ReflectionCategory::InsufficientInformation,
            "What is decided about the release train?",
            UNKNOWN,
            &[],
        );
        assert_eq!(reason(&unknown, &records), None);
        let validator = Validator::new(&records, ValidateOptions::new(WORDS, FIXED));
        assert_eq!(validator.evidence_failure(&unknown), None);
        let abstention = make(
            ReflectionCategory::Abstention,
            "What is decided about the release train?",
            UNKNOWN,
            &[],
        );
        assert_eq!(
            reason(&abstention, &records),
            Some(RejectReason::NoEvidence)
        );
    }

    #[test]
    fn a_robustness_item_citing_a_gone_record_fails_its_evidence() {
        // P07-C01-F06: an older generator let robustness items cite
        // invalidated or quarantined records; the evidence judgement (and
        // so reconciliation) now refuses them.
        const UNKNOWN: &str = "There is not enough verified information to answer.";
        let active = record("knw_a", STORE);
        let item = make(
            ReflectionCategory::Abstention,
            "What is decided about the release train?",
            UNKNOWN,
            &[&active],
        );
        let records = view(vec![active.clone()]);
        let validator = Validator::new(&records, ValidateOptions::new(WORDS, FIXED));
        assert_eq!(validator.evidence_failure(&item), None);
        for status in [KnowledgeStatus::Invalidated, KnowledgeStatus::Quarantined] {
            let mut gone = active.clone();
            gone.status = status;
            let item = make(
                ReflectionCategory::Abstention,
                "What is decided about the release train?",
                UNKNOWN,
                &[&gone],
            );
            let records = view(vec![gone]);
            let validator = Validator::new(&records, ValidateOptions::new(WORDS, FIXED));
            assert_eq!(
                validator.evidence_failure(&item),
                Some(RejectReason::EvidenceNotActive),
                "{status:?}"
            );
        }
    }

    #[test]
    fn a_temporal_item_may_cite_the_record_it_supersedes() {
        let mut old = record("knw_old", "Builds use the shared cache directory");
        old.valid_until_ms = Some(1_767_225_600_000);
        old.training_eligible = false;
        let mut new = record("knw_new", "Builds use a cache directory per project");
        new.supersedes = vec!["knw_old".into()];
        let reflection = make(
            ReflectionCategory::Temporal,
            "What changed about the build cache?",
            "Builds use a cache directory per project; the shared cache directory ended 2026-01-01.",
            &[&old, &new],
        );
        let pairs = vec![("knw_old".to_string(), "knw_new".to_string())];
        assert_eq!(
            reason(&reflection, &view_with_pairs(vec![old.clone(), new], pairs)),
            None
        );
        // Without the current record the superseded one is rejected.
        let alone = make(
            ReflectionCategory::Temporal,
            "What changed about the build cache?",
            "Builds use the shared cache directory",
            &[&old],
        );
        assert_eq!(
            reason(&alone, &view(vec![old])),
            Some(RejectReason::EvidenceSuperseded)
        );
    }

    #[test]
    fn knowledge_ids_are_masked_only_when_well_formed() {
        let id = format!("knw_{}", "0a".repeat(16));
        assert_eq!(mask_knowledge_ids(&format!("({id})")), "(knowledge-id)");
        assert_eq!(mask_knowledge_ids("knw_short"), "knw_short");
        let longer = format!("{id}ff");
        assert_eq!(mask_knowledge_ids(&longer), longer);
        let glued = format!("x{id}");
        assert_eq!(mask_knowledge_ids(&glued), glued);
    }
}

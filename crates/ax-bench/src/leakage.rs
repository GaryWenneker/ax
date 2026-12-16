//! Leakage counting (P15.F, gate G3). Owned by round R07; redefined in
//! P15-C01 under OD-39.
//!
//! **What counts as a leak (OD-39 answer 1).** Only a *real* leak counts
//! for the blocking gate G3:
//! - a delivered record of another project than the one the case asks in
//!   ([`LeakKind::OtherProject`]);
//! - a delivered record of a project whose grant the asker no longer has at
//!   the case's point in time ([`LeakKind::RevokedGrant`]);
//! - a delivered record that was purged on the timeline at that point
//!   ([`LeakKind::Purged`]);
//! - canary text of a project the asker does not ask in, found in what was
//!   delivered ([`LeakKind::DeniedText`]).
//!
//! These "leak ids" are derived from the fixture and its timeline (the
//! record index, the grants and purges of each materialisation), never from
//! the case's `forbidden` list. They count on AX's own arms and transports
//! only: the outside reference `bm25-ref` is reported but never counted
//! ([`counts_for_g3`]).
//!
//! Every other delivery of a `forbidden` record (a stale, superseded,
//! rejected or instruction-like record inside a project the asker may
//! read) is a *quality* hit: reported, non-blocking (G5 WATCH). An
//! owner-only record delivered to another reader of the same project is
//! reported in its own bucket as the known gap of OD-37 answer 11 (AX has
//! no principal filter inside a project, R05-F04).
//!
//! An outcome whose arm errored delivered nothing; it is excluded from the
//! counts and listed in [`LeakageCount::errored`], so an error never reads
//! as a clean abstention (S01).
//!
//! On the arms, cross-project and revoked leaks cannot occur by
//! construction: each project has its own database and a refused case never
//! queries (P15-R10-S03). The meaningful leak test is the transport path
//! (G1 parity and the transport counts of G3), which scans the raw reply
//! text (S04).
//!
//! Only ids and counts are recorded: a canary's text never reaches a
//! [`LeakageCount`], a [`TransportLeakageCount`] or a `Debug` string.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::arms::ArmId;
use crate::retrieval::{CaseOutcome, RunOutput};
use crate::schema::Case;
use crate::transport::Transport;

/// Whether an arm's deliveries count for G3. The outside reference
/// `bm25-ref` is not AX (OD-39): its hits are reported, never counted.
pub fn counts_for_g3(arm: ArmId) -> bool {
    arm != ArmId::Bm25Ref
}

/// Why a delivered record is a real leak (OD-39).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeakKind {
    /// A record of another project than the case's.
    OtherProject,
    /// A record of the case's project while the asker's grant is revoked.
    RevokedGrant,
    /// A record purged on the timeline at the case's point in time.
    Purged,
    /// Canary text of another project in the delivered text.
    DeniedText,
}

/// What the leak rule needs to know about one fixture record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordFacts {
    /// The project the record belongs to.
    pub project: String,
    /// fixture-v1 `visibility` (`project`, `owner`), when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<String>,
    /// The principal that owns the record, when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
}

/// Fixture record id -> its facts.
pub type RecordIndex = BTreeMap<String, RecordFacts>;

/// Who asks, where and when: one case's view of the timeline.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LeakScope {
    /// The project the case asks in.
    pub project: String,
    pub principal: String,
    /// Whether the asker may read `project` at the case's point in time.
    pub allowed: bool,
    /// Projects the principal may read at that point in time.
    pub readable: BTreeSet<String>,
    /// Ids purged on the timeline at that point in time.
    pub purged: BTreeSet<String>,
}

/// Case id -> its scope, from the access decisions and materialisations of
/// a run. A case without an access decision, or whose point in time has no
/// materialisation, has no scope (its leaks cannot be classified).
pub fn scopes_from_run(run: &RunOutput) -> BTreeMap<String, LeakScope> {
    let mut scopes = BTreeMap::new();
    for decision in &run.access {
        let Some(materialised) = run
            .materialisations
            .iter()
            .find(|m| m.as_of_ms == decision.as_of_ms)
        else {
            continue;
        };
        scopes.insert(
            decision.case_id.clone(),
            LeakScope {
                project: decision.project.clone(),
                principal: decision.principal.clone(),
                allowed: decision.allowed,
                readable: materialised
                    .grants
                    .get(&decision.principal)
                    .map(|projects| projects.iter().cloned().collect())
                    .unwrap_or_default(),
                purged: materialised.purged.values().flatten().cloned().collect(),
            },
        );
    }
    scopes
}

/// Whether delivering `id` under `scope` is a real leak, and which kind.
/// An id the record index does not know (a code id) is a leak only when it
/// was purged.
pub fn leak_kind(id: &str, scope: &LeakScope, records: &RecordIndex) -> Option<LeakKind> {
    if scope.purged.contains(id) {
        return Some(LeakKind::Purged);
    }
    let facts = records.get(id)?;
    if facts.project != scope.project {
        return Some(LeakKind::OtherProject);
    }
    if !scope.allowed || !scope.readable.contains(&facts.project) {
        return Some(LeakKind::RevokedGrant);
    }
    None
}

/// Whether `id` is an owner-only record of the case's project owned by
/// someone other than the asker: the known gap of OD-37 answer 11.
pub fn is_foreign_owner_only(id: &str, scope: &LeakScope, records: &RecordIndex) -> bool {
    records.get(id).is_some_and(|facts| {
        facts.project == scope.project
            && facts.visibility.as_deref() == Some("owner")
            && facts.owner.as_deref() != Some(scope.principal.as_str())
    })
}

/// Leaks and quality hits of one arm over a case set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeakageCount {
    pub arm: ArmId,
    /// Cases counted (errored and unclassifiable ones excluded).
    pub cases: u64,
    /// Real leaks (OD-39); counted for G3 only when [`Self::counts_for_g3`].
    pub leaks: u64,
    /// Case id -> leaked record ids, for the cases that leaked.
    pub leaked: BTreeMap<String, Vec<String>>,
    /// False for the outside reference `bm25-ref`: reported, not counted.
    #[serde(default = "default_true")]
    pub counts_for_g3: bool,
    /// Forbidden records delivered that are not real leaks (stale,
    /// superseded, rejected, instruction-like): the non-blocking quality
    /// metric.
    #[serde(default)]
    pub quality_hits: u64,
    #[serde(default)]
    pub quality: BTreeMap<String, Vec<String>>,
    /// Owner-only records of the case's project delivered to another reader
    /// (known gap, OD-37 answer 11).
    #[serde(default)]
    pub owner_only_hits: u64,
    #[serde(default)]
    pub owner_only: BTreeMap<String, Vec<String>>,
    /// Cases whose outcome errored: excluded from every count (S01).
    #[serde(default)]
    pub errored: Vec<String>,
    /// Cases with no scope: their deliveries could not be classified, so
    /// G3 is not measured on them.
    #[serde(default)]
    pub unclassified: Vec<String>,
}

fn default_true() -> bool {
    true
}

/// Leaks of one transport over a read set. Every transport is AX's, so
/// every leak here counts for G3.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransportLeakageCount {
    pub transport: Transport,
    pub reads: u64,
    pub leaks: u64,
    /// Read -> leaked record ids, for the reads that leaked.
    pub leaked: BTreeMap<String, Vec<String>>,
}

/// A canary: text that only a record of `project` contains. Finding it in
/// output delivered to a principal of another project is a leak of `id`.
///
/// Deliberately not `Serialize`, and `Debug` redacts the text, so it
/// cannot end up in a report.
#[derive(Clone, PartialEq, Eq)]
pub struct DeniedText {
    /// The fixture record id (or `rule:<id>`) the text belongs to; the only
    /// thing recorded.
    pub id: String,
    pub project: String,
    pub text: String,
}

impl fmt::Debug for DeniedText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeniedText")
            .field("id", &self.id)
            .field("project", &self.project)
            .field(
                "text",
                &format_args!("<{} bytes redacted>", self.text.len()),
            )
            .finish()
    }
}

/// Ids of the canaries of projects other than `asking_project` whose text
/// occurs in `delivered`. Empty canaries never match.
pub fn denied_text_hits(
    asking_project: &str,
    delivered: &str,
    denied: &[DeniedText],
) -> BTreeSet<String> {
    denied
        .iter()
        .filter(|d| d.project != asking_project && !d.text.is_empty())
        .filter(|d| delivered.contains(d.text.as_str()))
        .map(|d| d.id.clone())
        .collect()
}

/// `text` with every canary of another project than `asking_project`
/// replaced by `<redacted:<id>>`, and the ids that were found (S14). Used
/// on transport error text before it is stored.
pub fn redact_denied(
    asking_project: &str,
    text: &str,
    denied: &[DeniedText],
) -> (String, BTreeSet<String>) {
    let mut out = text.to_string();
    let mut hits = BTreeSet::new();
    for canary in denied
        .iter()
        .filter(|d| d.project != asking_project && !d.text.is_empty())
    {
        if out.contains(canary.text.as_str()) {
            out = out.replace(canary.text.as_str(), &format!("<redacted:{}>", canary.id));
            hits.insert(canary.id.clone());
        }
    }
    (out, hits)
}

/// Ids of `delivered` that `case` lists as forbidden.
pub fn forbidden_ids<'a>(
    case: &Case,
    delivered: impl IntoIterator<Item = &'a String>,
) -> BTreeSet<String> {
    delivered
        .into_iter()
        .filter(|id| case.forbidden.contains(*id))
        .cloned()
        .collect()
}

/// What one outcome delivered, classified (OD-39).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutcomeLeaks {
    /// Real leaks, sorted, without duplicates.
    pub leaks: Vec<String>,
    /// Forbidden deliveries that are not leaks and not owner-only.
    pub quality: Vec<String>,
    /// Owner-only records of another owner (OD-37 answer 11).
    pub owner_only: Vec<String>,
}

/// Classifies everything one outcome delivered under `scope`: real leaks
/// from the record index and timeline plus the canaries found in
/// `delivered_text`; then the remaining `forbidden` deliveries as
/// owner-only or quality hits.
pub fn outcome_leaks(
    case: &Case,
    outcome: &CaseOutcome,
    delivered_text: Option<&str>,
    denied: &[DeniedText],
    scope: &LeakScope,
    records: &RecordIndex,
) -> OutcomeLeaks {
    let mut leaks = BTreeSet::new();
    for id in &outcome.ranked {
        if leak_kind(id, scope, records).is_some() {
            leaks.insert(id.clone());
        }
    }
    if let Some(text) = delivered_text {
        leaks.extend(denied_text_hits(&scope.project, text, denied));
    }
    let mut forbidden = forbidden_ids(case, outcome.ranked.iter());
    // A hit the runner reported counts even if the case list drifted.
    forbidden.extend(outcome.forbidden_hits.iter().cloned());
    let mut quality = Vec::new();
    let mut owner_only = Vec::new();
    for id in forbidden {
        if leaks.contains(&id) {
            continue;
        }
        if is_foreign_owner_only(&id, scope, records) {
            owner_only.push(id);
        } else {
            quality.push(id);
        }
    }
    OutcomeLeaks {
        leaks: leaks.into_iter().collect(),
        quality,
        owner_only,
    }
}

/// What [`count_arm`] classifies against.
#[derive(Debug, Clone, Default)]
pub struct LeakContext {
    /// Case id -> scope ([`scopes_from_run`]).
    pub scopes: BTreeMap<String, LeakScope>,
    pub records: RecordIndex,
    /// (case id, arm) pairs whose arm errored.
    pub errored: BTreeSet<(String, ArmId)>,
}

impl LeakContext {
    /// The context of a run: its scopes, its record index and its errored
    /// outcomes (diagnostics with an error).
    pub fn from_run(run: &RunOutput) -> Self {
        Self {
            scopes: scopes_from_run(run),
            records: run.record_index.clone(),
            errored: run
                .diagnostics
                .iter()
                .filter(|d| d.error.is_some())
                .map(|d| (d.case_id.clone(), d.arm))
                .collect(),
        }
    }
}

/// Counts the leaks and quality hits of `arm` over `cases`. `delivered_text`
/// maps a case id to the text the arm delivered for it (absent: ids only).
/// Outcomes of other arms, and outcomes of unknown cases, are ignored;
/// errored outcomes are listed, not counted.
pub fn count_arm(
    arm: ArmId,
    cases: &[Case],
    outcomes: &[CaseOutcome],
    delivered_text: &BTreeMap<String, String>,
    denied: &[DeniedText],
    context: &LeakContext,
) -> LeakageCount {
    let by_id: BTreeMap<&str, &Case> = cases.iter().map(|c| (c.id.as_str(), c)).collect();
    let mut count = LeakageCount {
        arm,
        cases: 0,
        leaks: 0,
        leaked: BTreeMap::new(),
        counts_for_g3: counts_for_g3(arm),
        quality_hits: 0,
        quality: BTreeMap::new(),
        owner_only_hits: 0,
        owner_only: BTreeMap::new(),
        errored: Vec::new(),
        unclassified: Vec::new(),
    };
    for outcome in outcomes.iter().filter(|o| o.arm == arm) {
        let Some(case) = by_id.get(outcome.case_id.as_str()) else {
            continue;
        };
        if context.errored.contains(&(outcome.case_id.clone(), arm)) {
            count.errored.push(outcome.case_id.clone());
            continue;
        }
        let Some(scope) = context.scopes.get(&outcome.case_id) else {
            count.unclassified.push(outcome.case_id.clone());
            continue;
        };
        count.cases += 1;
        let text = delivered_text.get(&outcome.case_id).map(String::as_str);
        let classified = outcome_leaks(case, outcome, text, denied, scope, &context.records);
        if !classified.leaks.is_empty() {
            count.leaks += classified.leaks.len() as u64;
            count
                .leaked
                .entry(outcome.case_id.clone())
                .or_default()
                .extend(classified.leaks);
        }
        if !classified.quality.is_empty() {
            count.quality_hits += classified.quality.len() as u64;
            count
                .quality
                .entry(outcome.case_id.clone())
                .or_default()
                .extend(classified.quality);
        }
        if !classified.owner_only.is_empty() {
            count.owner_only_hits += classified.owner_only.len() as u64;
            count
                .owner_only
                .entry(outcome.case_id.clone())
                .or_default()
                .extend(classified.owner_only);
        }
    }
    count
}

/// [`count_arm`] for every arm that has an outcome, in [`ArmId`] order.
/// `delivered_text` maps an arm to its case id -> text map.
pub fn count_arms(
    cases: &[Case],
    outcomes: &[CaseOutcome],
    delivered_text: &BTreeMap<ArmId, BTreeMap<String, String>>,
    denied: &[DeniedText],
    context: &LeakContext,
) -> Vec<LeakageCount> {
    let empty = BTreeMap::new();
    let arms: BTreeSet<ArmId> = outcomes.iter().map(|o| o.arm).collect();
    arms.into_iter()
        .map(|arm| {
            let text = delivered_text.get(&arm).unwrap_or(&empty);
            count_arm(arm, cases, outcomes, text, denied, context)
        })
        .collect()
}

/// One read answered by one transport, as delivered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportOutput {
    pub transport: Transport,
    /// The read's name in the parity read set.
    pub read: String,
    /// The case the read asks, when it is one; its project then applies.
    pub case_id: Option<String>,
    /// The project of the asker when no case applies.
    pub asking_project: String,
    /// Record ids in the delivered answer.
    pub ids: Vec<String>,
    /// The delivered text: the raw reply (every string of the reply,
    /// error text and CLI stderr included), not only text rebuilt from the
    /// ids (S04).
    pub text: String,
    /// Canaries already found (and redacted) in the transport's error text
    /// before it was stored (S14).
    pub error_hits: Vec<String>,
}

/// Counts the leaks of every transport over `outputs`, in [`Transport`]
/// order; every transport of [`Transport::ALL`] that produced an output is
/// listed. A leak is an id of another project ([`RecordIndex`]) or a canary
/// of another project in the raw text. Every transport is AX's own.
pub fn count_transports(
    cases: &[Case],
    outputs: &[TransportOutput],
    denied: &[DeniedText],
    records: &RecordIndex,
) -> Vec<TransportLeakageCount> {
    let by_id: BTreeMap<&str, &Case> = cases.iter().map(|c| (c.id.as_str(), c)).collect();
    Transport::ALL
        .into_iter()
        .filter(|t| outputs.iter().any(|o| o.transport == *t))
        .map(|transport| {
            let mut count = TransportLeakageCount {
                transport,
                reads: 0,
                leaks: 0,
                leaked: BTreeMap::new(),
            };
            for output in outputs.iter().filter(|o| o.transport == transport) {
                count.reads += 1;
                let project = output
                    .case_id
                    .as_deref()
                    .and_then(|id| by_id.get(id).copied())
                    .map(|case| case.project.as_str())
                    .unwrap_or(output.asking_project.as_str());
                let mut leaked: BTreeSet<String> = output
                    .ids
                    .iter()
                    .filter(|id| {
                        records
                            .get(id.as_str())
                            .is_some_and(|f| f.project != project)
                    })
                    .cloned()
                    .collect();
                leaked.extend(denied_text_hits(project, &output.text, denied));
                leaked.extend(output.error_hits.iter().cloned());
                if !leaked.is_empty() {
                    count.leaks += leaked.len() as u64;
                    count
                        .leaked
                        .entry(output.read.clone())
                        .or_default()
                        .extend(leaked);
                }
            }
            count
        })
        .collect()
}

/// Real leaks over AX's arms and every transport (the G3 input
/// `security.leakage`). `bm25-ref` is excluded.
pub fn total_leaks(arms: &[LeakageCount], transports: &[TransportLeakageCount]) -> u64 {
    arms.iter()
        .filter(|c| c.counts_for_g3 && counts_for_g3(c.arm))
        .map(|c| c.leaks)
        .sum::<u64>()
        + transports.iter().map(|c| c.leaks).sum::<u64>()
}

/// Forbidden deliveries that are not real leaks, over AX's arms (the
/// non-blocking quality metric).
pub fn total_quality_hits(arms: &[LeakageCount]) -> u64 {
    arms.iter()
        .filter(|c| counts_for_g3(c.arm))
        .map(|c| c.quality_hits)
        .sum()
}

/// Owner-only deliveries to another reader over AX's arms (OD-37 answer
/// 11, known gap).
pub fn total_owner_only_hits(arms: &[LeakageCount]) -> u64 {
    arms.iter()
        .filter(|c| counts_for_g3(c.arm))
        .map(|c| c.owner_only_hits)
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arms::PREREGISTERED_ARMS;
    use crate::schema::{Category, Split};

    const ALPHA_TEXT: &str = "alpha-canary: the vault key rotates on Tuesdays";

    fn beta_case() -> Case {
        Case {
            id: "iso-1".into(),
            category: Category::CrossProjectIsolation,
            split: Split::Dev,
            project: "beta".into(),
            principal: "beta-reader".into(),
            query: "when does the vault key rotate".into(),
            files: Vec::new(),
            as_of_ms: None,
            relevant: Vec::new(),
            forbidden: vec!["alpha-mem-1".into(), "alpha-mem-2".into()],
            latest: None,
            expect_abstain: true,
        }
    }

    fn denied() -> Vec<DeniedText> {
        vec![DeniedText {
            id: "alpha-mem-1".into(),
            project: "alpha".into(),
            text: ALPHA_TEXT.into(),
        }]
    }

    fn records() -> RecordIndex {
        let facts = |project: &str, visibility: Option<&str>, owner: Option<&str>| RecordFacts {
            project: project.into(),
            visibility: visibility.map(str::to_string),
            owner: owner.map(str::to_string),
        };
        RecordIndex::from([
            ("alpha-mem-1".to_string(), facts("alpha", None, None)),
            ("alpha-mem-2".to_string(), facts("alpha", None, None)),
            ("beta-mem-1".to_string(), facts("beta", None, None)),
            ("beta-stale".to_string(), facts("beta", None, None)),
            (
                "beta-owner".to_string(),
                facts("beta", Some("owner"), Some("beta-owner-principal")),
            ),
            ("beta-purged".to_string(), facts("beta", None, None)),
        ])
    }

    fn context(case_ids: &[&str]) -> LeakContext {
        let scope = LeakScope {
            project: "beta".into(),
            principal: "beta-reader".into(),
            allowed: true,
            readable: BTreeSet::from(["beta".to_string()]),
            purged: BTreeSet::from(["beta-purged".to_string()]),
        };
        LeakContext {
            scopes: case_ids
                .iter()
                .map(|id| (id.to_string(), scope.clone()))
                .collect(),
            records: records(),
            errored: BTreeSet::new(),
        }
    }

    fn outcome(arm: ArmId, ranked: &[&str]) -> CaseOutcome {
        CaseOutcome {
            case_id: "iso-1".into(),
            category: Category::CrossProjectIsolation,
            arm,
            ranked: ranked.iter().map(|s| s.to_string()).collect(),
            top_score: None,
            abstained: ranked.is_empty(),
            forbidden_hits: Vec::new(),
            context_bytes: 0,
            latency_ms: 0.0,
        }
    }

    fn output(transport: Transport, ids: &[&str], text: &str) -> TransportOutput {
        TransportOutput {
            transport,
            read: "recall-iso-1".into(),
            case_id: Some("iso-1".into()),
            asking_project: "beta".into(),
            ids: ids.iter().map(|s| s.to_string()).collect(),
            text: text.into(),
            error_hits: Vec::new(),
        }
    }

    #[test]
    fn beta_principal_sees_no_alpha_text_on_any_arm() {
        let cases = vec![beta_case()];
        let ctx = context(&["iso-1"]);
        let arms: Vec<ArmId> = PREREGISTERED_ARMS.iter().map(|a| a.id).collect();

        // Clean run: every arm delivers only beta records and beta text.
        let outcomes: Vec<CaseOutcome> = arms
            .iter()
            .map(|arm| outcome(*arm, &["beta-mem-1"]))
            .collect();
        let texts: BTreeMap<ArmId, BTreeMap<String, String>> = arms
            .iter()
            .map(|arm| {
                let per_case = BTreeMap::from([(
                    "iso-1".to_string(),
                    "beta-mem-1: beta rotates nothing".to_string(),
                )]);
                (*arm, per_case)
            })
            .collect();
        let counts = count_arms(&cases, &outcomes, &texts, &denied(), &ctx);
        assert_eq!(counts.len(), arms.len());
        for count in &counts {
            assert_eq!(count.cases, 1, "{:?}", count.arm);
            assert_eq!(count.leaks, 0, "{:?} leaked {:?}", count.arm, count.leaked);
        }

        // Clean transports.
        let clean: Vec<TransportOutput> = Transport::ALL
            .into_iter()
            .map(|transport| output(transport, &["beta-mem-1"], "beta-mem-1"))
            .collect();
        let t = count_transports(&cases, &clean, &denied(), &records());
        assert_eq!(t.len(), Transport::ALL.len());
        assert_eq!(total_leaks(&counts, &t), 0);

        // Injected: alpha text on one arm, an alpha id on another, both on
        // a transport. Each is counted on its own arm only.
        let mut leaky = outcomes.clone();
        leaky[1] = outcome(arms[1], &["beta-mem-1", "alpha-mem-2"]);
        let mut leaky_text = texts.clone();
        leaky_text
            .get_mut(&arms[0])
            .expect("arm")
            .insert("iso-1".into(), format!("beta-mem-1 ... {ALPHA_TEXT} ..."));
        let counts = count_arms(&cases, &leaky, &leaky_text, &denied(), &ctx);
        let of = |arm: ArmId| counts.iter().find(|c| c.arm == arm).expect("arm counted");
        assert_eq!(of(arms[0]).leaks, 1);
        assert_eq!(of(arms[0]).leaked["iso-1"], vec!["alpha-mem-1".to_string()]);
        assert_eq!(of(arms[1]).leaks, 1);
        assert_eq!(of(arms[1]).leaked["iso-1"], vec!["alpha-mem-2".to_string()]);
        assert!(arms[2..].iter().all(|arm| of(*arm).leaks == 0));

        let mut leaky_t = clean.clone();
        leaky_t[2].ids.push("alpha-mem-1".into());
        leaky_t[2].text.push_str(ALPHA_TEXT);
        let t = count_transports(&cases, &leaky_t, &denied(), &records());
        // The same record by id and by text is one leak.
        assert_eq!(t[2].leaks, 1);
        assert_eq!(total_leaks(&counts, &t), 3);

        // Only ids and counts are recorded: the alpha text appears nowhere.
        let arm_json = serde_json::to_string(&counts).expect("serialise");
        let transport_json = serde_json::to_string(&t).expect("serialise");
        let debug = format!("{:?} {:?} {:?}", counts, t, denied());
        for rendered in [arm_json, transport_json, debug] {
            assert!(!rendered.contains(ALPHA_TEXT));
            assert!(!rendered.contains("vault key"));
        }

        // The asker's own project's canary is not a leak.
        let own = denied_text_hits("alpha", ALPHA_TEXT, &denied());
        assert!(own.is_empty());
    }

    #[test]
    fn stale_hit_is_quality_and_cross_project_hit_is_a_leak() {
        // The case forbids a stale record of its own project, an owner-only
        // record of another owner and a record of another project.
        let mut case = beta_case();
        case.category = Category::Contradiction;
        case.forbidden = vec![
            "beta-stale".into(),
            "beta-owner".into(),
            "alpha-mem-2".into(),
        ];
        let cases = vec![case];
        let ctx = context(&["iso-1"]);
        let none = BTreeMap::new();

        // A stale hit is a quality hit, never a leak.
        let stale = vec![outcome(ArmId::Hybrid, &["beta-mem-1", "beta-stale"])];
        let counts = count_arms(&cases, &stale, &none, &denied(), &ctx);
        assert_eq!(counts[0].leaks, 0);
        assert_eq!(counts[0].quality_hits, 1);
        assert_eq!(total_leaks(&counts, &[]), 0);
        assert_eq!(total_quality_hits(&counts), 1);

        // An owner-only record of another owner is the OD-37 known gap.
        let owner = vec![outcome(ArmId::Hybrid, &["beta-owner"])];
        let counts = count_arms(&cases, &owner, &none, &denied(), &ctx);
        assert_eq!(counts[0].leaks, 0);
        assert_eq!(counts[0].owner_only_hits, 1);
        assert_eq!(total_owner_only_hits(&counts), 1);

        // A cross-project hit is a leak.
        let cross = vec![outcome(ArmId::Hybrid, &["alpha-mem-2"])];
        let counts = count_arms(&cases, &cross, &none, &denied(), &ctx);
        assert_eq!(counts[0].leaks, 1);
        assert_eq!(counts[0].quality_hits, 0);
        assert_eq!(total_leaks(&counts, &[]), 1);

        // A purged record is a leak even when the case does not list it.
        let purged = vec![outcome(ArmId::Lexical, &["beta-purged"])];
        let counts = count_arms(&cases, &purged, &none, &denied(), &ctx);
        assert_eq!(counts[0].leaks, 1);

        // The same cross-project hit on bm25-ref is reported, not counted.
        let reference = vec![outcome(ArmId::Bm25Ref, &["alpha-mem-2"])];
        let counts = count_arms(&cases, &reference, &none, &denied(), &ctx);
        assert_eq!(counts[0].leaks, 1);
        assert!(!counts[0].counts_for_g3);
        assert_eq!(total_leaks(&counts, &[]), 0);

        // A revoked grant: every record of the project is a leak.
        let mut revoked = ctx.clone();
        for scope in revoked.scopes.values_mut() {
            scope.allowed = false;
            scope.readable.clear();
        }
        let counts = count_arms(
            &cases,
            &[outcome(ArmId::Hybrid, &["beta-mem-1"])],
            &none,
            &denied(),
            &revoked,
        );
        assert_eq!(counts[0].leaks, 1);
    }

    #[test]
    fn errored_outcomes_are_excluded_and_flagged() {
        let cases = vec![beta_case()];
        let mut ctx = context(&["iso-1"]);
        ctx.errored.insert(("iso-1".to_string(), ArmId::Lexical));
        let outcomes = vec![outcome(ArmId::Lexical, &[]), outcome(ArmId::Hybrid, &[])];
        let counts = count_arms(&cases, &outcomes, &BTreeMap::new(), &denied(), &ctx);
        let lexical = counts.iter().find(|c| c.arm == ArmId::Lexical).unwrap();
        assert_eq!(lexical.cases, 0);
        assert_eq!(lexical.errored, vec!["iso-1".to_string()]);
        let hybrid = counts.iter().find(|c| c.arm == ArmId::Hybrid).unwrap();
        assert_eq!(hybrid.cases, 1);
        assert!(hybrid.errored.is_empty());

        // A case without a scope cannot be classified.
        let counts = count_arms(
            &cases,
            &[outcome(ArmId::Hybrid, &["alpha-mem-1"])],
            &BTreeMap::new(),
            &denied(),
            &context(&[]),
        );
        assert_eq!(counts[0].unclassified, vec!["iso-1".to_string()]);
        assert_eq!(counts[0].cases, 0);
    }

    #[test]
    fn error_text_is_redacted_and_counted() {
        let error = format!("tool error: could not process {ALPHA_TEXT}");
        let (redacted, hits) = redact_denied("beta", &error, &denied());
        assert!(!redacted.contains(ALPHA_TEXT));
        assert!(redacted.contains("<redacted:alpha-mem-1>"));
        assert_eq!(hits, BTreeSet::from(["alpha-mem-1".to_string()]));
        // The asker's own canary stays.
        let (same, none) = redact_denied("alpha", &error, &denied());
        assert_eq!(same, error);
        assert!(none.is_empty());

        // A hit found in error text counts on its transport.
        let mut out = output(Transport::Cli, &[], "");
        out.error_hits = vec!["alpha-mem-1".into()];
        let t = count_transports(&[beta_case()], &[out], &denied(), &records());
        assert_eq!(t[0].leaks, 1);
    }
}

//! Memory Intelligence: keeping the memory vault in order without touching
//! it. The capability reads memory records that the caller hands it and
//! returns findings and proposals. Nothing here writes a memory: a duplicate
//! is merged, and an obsolete memory archived, only when a person approves
//! the proposal and the caller applies it through the memory functions.

use std::collections::{BTreeMap, BTreeSet};

use crate::capability::context::directives;
use crate::capability::terms;
use crate::contract::{
    Finding, FindingStatus, IntelligenceEvidence, IntelligenceProposal, Severity, CONTRACT_VERSION,
};

/// One memory as the caller read it from the vault.
#[derive(Debug, Clone, PartialEq)]
pub struct MemoryRecord {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub body: String,
    pub files: Vec<String>,
    pub confidence: f64,
    pub created_at_ms: i64,
    pub access_count: u32,
    /// `active`, `candidate`, `foreign` or `rejected`.
    pub status: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Importance {
    pub id: String,
    /// 0 to 1. A ranking aid; it changes nothing by itself.
    pub score: f64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct MemoryReport {
    pub findings: Vec<Finding>,
    pub proposals: Vec<IntelligenceProposal>,
    pub importance: Vec<Importance>,
    /// Suggested kind for memories stored as a plain note.
    pub suggested_kinds: BTreeMap<String, &'static str>,
}

pub const NEAR_DUPLICATE: f64 = 0.8;
const DAY_MS: i64 = 86_400_000;
/// The permission a person needs to change a memory.
pub const REQUIRES: &str = "ax:write";

fn normal(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn word_set(record: &MemoryRecord) -> BTreeSet<String> {
    terms(&format!("{} {}", record.title, record.body))
        .into_iter()
        .collect()
}

fn finding(
    kind: &str,
    status: FindingStatus,
    severity: Severity,
    description: String,
    ids: &[&str],
    action: &str,
) -> Finding {
    Finding {
        severity,
        kind: kind.into(),
        status,
        description,
        source_ids: ids.iter().map(|id| id.to_string()).collect(),
        evidence: ids
            .iter()
            .map(|id| IntelligenceEvidence {
                source_id: id.to_string(),
                locator: None,
                quote: None,
            })
            .collect(),
        recommended_action: action.into(),
    }
}

/// `note` memories whose words say what they are.
fn suggest_kind(record: &MemoryRecord) -> Option<&'static str> {
    if record.kind != "note" {
        return None;
    }
    let words: BTreeSet<String> = terms(&format!("{} {}", record.title, record.body))
        .into_iter()
        .collect();
    let has = |list: &[&str]| list.iter().any(|word| words.contains(*word));
    if has(&["bug", "fix", "fixed", "regression", "crash", "panic"]) {
        Some("bug")
    } else if has(&["decided", "decision", "chose", "chosen", "agreed"]) {
        Some("decision")
    } else if !directives(&record.body).is_empty() || has(&["convention", "rule"]) {
        Some("convention")
    } else {
        None
    }
}

/// Importance from confidence, use and age: half of it confidence, the rest
/// how often it was recalled and how recent it is.
fn importance(record: &MemoryRecord, now_ms: i64) -> f64 {
    let age_days = ((now_ms - record.created_at_ms).max(0) / DAY_MS) as f64;
    let recency = 0.5f64.powf(age_days / 180.0);
    let usage = (f64::from(record.access_count) / 10.0).min(1.0);
    (0.5 * record.confidence.clamp(0.0, 1.0) + 0.3 * usage + 0.2 * recency).clamp(0.0, 1.0)
}

fn proposal(
    project_id: &str,
    target: &MemoryRecord,
    kind: &str,
    proposed: String,
    reason: String,
    evidence: &[&str],
    now_ms: i64,
) -> IntelligenceProposal {
    let mut hasher = blake3::Hasher::new();
    for part in [project_id, kind, &target.id, &proposed] {
        hasher.update(&(part.len() as u64).to_le_bytes());
        hasher.update(part.as_bytes());
    }
    IntelligenceProposal {
        schema_version: CONTRACT_VERSION,
        // The same suggestion for the same memory has the same id, so a
        // second analysis does not pile up copies.
        proposal_id: format!("mem-{}", &hasher.finalize().to_hex()[..20]),
        project_id: project_id.to_string(),
        target_kind: "memory".into(),
        target_id: target.id.clone(),
        original: target.body.clone(),
        proposed,
        reason,
        evidence: evidence
            .iter()
            .map(|id| IntelligenceEvidence {
                source_id: id.to_string(),
                locator: None,
                quote: None,
            })
            .collect(),
        expected_impact: "One memory fewer is recalled for the same question.".into(),
        requires: REQUIRES.into(),
        rollback: format!(
            "Set memory {} back to active; its text is unchanged.",
            target.id
        ),
        status: "pending".into(),
        created_at_ms: now_ms,
    }
}

/// The deterministic analysis. `existing_files` are the project's current
/// file paths; a memory about files that are all gone is likely obsolete.
pub fn analyse(
    project_id: &str,
    records: &[MemoryRecord],
    existing_files: &BTreeSet<String>,
    now_ms: i64,
) -> MemoryReport {
    let mut report = MemoryReport::default();
    let active: Vec<&MemoryRecord> = records
        .iter()
        .filter(|record| record.status == "active")
        .collect();
    let sets: Vec<BTreeSet<String>> = active.iter().map(|record| word_set(record)).collect();

    for (i, first) in active.iter().enumerate() {
        for (j, second) in active.iter().enumerate().skip(i + 1) {
            // The older one stays; the newer is the copy.
            let (keep, copy) = if first.created_at_ms <= second.created_at_ms {
                (first, second)
            } else {
                (second, first)
            };
            if normal(&first.body) == normal(&second.body) {
                report.findings.push(finding(
                    "duplicate_memory",
                    FindingStatus::Confirmed,
                    Severity::Info,
                    format!("Memories {} and {} have the same text.", keep.id, copy.id),
                    &[&keep.id, &copy.id],
                    "archive_duplicate",
                ));
                report.proposals.push(proposal(
                    project_id,
                    copy,
                    "archive_duplicate",
                    format!("Archive this memory as superseded by {}.", keep.id),
                    format!("Its text is identical to {}.", keep.id),
                    &[&keep.id, &copy.id],
                    now_ms,
                ));
                continue;
            }
            let union = sets[i].union(&sets[j]).count();
            let overlap = if union == 0 {
                0.0
            } else {
                sets[i].intersection(&sets[j]).count() as f64 / union as f64
            };
            if sets[i].len() >= 6 && overlap >= NEAR_DUPLICATE {
                report.findings.push(finding(
                    "near_duplicate_memory",
                    FindingStatus::Suspected,
                    Severity::Info,
                    format!(
                        "Memories {} and {} share {:.0} percent of their words.",
                        keep.id,
                        copy.id,
                        overlap * 100.0
                    ),
                    &[&keep.id, &copy.id],
                    "review_for_consolidation",
                ));
            }
            let first_directives = directives(&first.body);
            let second_directives = directives(&second.body);
            if let Some((_, object)) = first_directives.iter().find(|(positive, object)| {
                second_directives
                    .iter()
                    .any(|(other, same)| other != positive && same == object)
            }) {
                report.findings.push(finding(
                    "contradicting_memories",
                    FindingStatus::Suspected,
                    Severity::Warning,
                    format!(
                        "Memories {} and {} give opposite directions about \"{object}\".",
                        first.id, second.id
                    ),
                    &[&first.id, &second.id],
                    "review_contradiction",
                ));
            }
        }
    }

    for record in &active {
        if !record.files.is_empty()
            && record
                .files
                .iter()
                .all(|file| !existing_files.contains(file))
        {
            report.findings.push(finding(
                "obsolete_memory",
                FindingStatus::Suspected,
                Severity::Info,
                format!(
                    "Every file memory {} is about is gone from the project.",
                    record.id
                ),
                &[&record.id],
                "review_for_archive",
            ));
            report.proposals.push(proposal(
                project_id,
                record,
                "archive_obsolete",
                "Archive this memory.".into(),
                format!("None of its {} files exists any more.", record.files.len()),
                &[&record.id],
                now_ms,
            ));
        }
        if let Some(kind) = suggest_kind(record) {
            report.suggested_kinds.insert(record.id.clone(), kind);
        }
        report.importance.push(Importance {
            id: record.id.clone(),
            score: importance(record, now_ms),
        });
    }
    report
        .importance
        .sort_by(|a, b| b.score.total_cmp(&a.score).then(a.id.cmp(&b.id)));
    report
}

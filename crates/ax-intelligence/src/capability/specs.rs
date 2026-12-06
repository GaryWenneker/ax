//! Specification and Plan Intelligence. The spec stays the authority: this
//! module reads the Markdown of a spec and its plans and reports what does
//! not hold. It rewrites nothing. A change it suggests is a new draft
//! revision through the spec registry, made by the caller.
//!
//! Every check here is deterministic, so its findings are `confirmed` when
//! they state a fact (a checked box has no evidence) and `suspected` when
//! they read meaning into text (a requirement looks ambiguous).

use std::collections::{BTreeMap, BTreeSet};

use crate::contract::{Finding, FindingStatus, IntelligenceEvidence, Severity};

#[derive(Debug, Clone, PartialEq)]
pub struct Checkbox {
    pub line: usize,
    pub checked: bool,
    pub text: String,
    /// Backticked paths and Markdown link targets after the word "evidence".
    pub evidence: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Requirement {
    /// The scenario id in the first cell of a table row, such as `A1` or `K4`.
    pub id: String,
    pub line: usize,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Parsed {
    pub checkboxes: Vec<Checkbox>,
    pub requirements: Vec<Requirement>,
    /// Backticked tokens that look like file paths.
    pub files: BTreeSet<String>,
}

fn backticked(text: &str) -> Vec<String> {
    text.split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_string)
        .collect()
}

fn link_targets(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("](") {
        let after = &rest[start + 2..];
        let Some(end) = after.find(')') else { break };
        out.push(after[..end].to_string());
        rest = &after[end..];
    }
    out
}

fn looks_like_path(token: &str) -> bool {
    !token.contains(' ')
        && !token.contains("::")
        && !token.starts_with('-')
        && (token.contains('/')
            || token.rsplit_once('.').is_some_and(|(stem, ext)| {
                !stem.is_empty()
                    && (1..=5).contains(&ext.len())
                    && ext.chars().all(|c| c.is_ascii_alphanumeric())
            }))
        && token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c))
}

fn scenario_id(cell: &str) -> bool {
    let cell = cell.trim();
    let letters = cell.chars().take_while(char::is_ascii_uppercase).count();
    (1..=2).contains(&letters)
        && cell.len() > letters
        && cell.len() <= 5
        && cell[letters..].chars().all(|c| c.is_ascii_digit())
}

/// Read checkboxes, scenario rows and named files out of Markdown. Text in a
/// fenced code block is skipped.
pub fn parse(markdown: &str) -> Parsed {
    let mut parsed = Parsed::default();
    let mut fenced = false;
    for (index, raw) in markdown.lines().enumerate() {
        let line = raw.trim();
        if line.starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        for token in backticked(line) {
            if looks_like_path(&token) {
                parsed.files.insert(token);
            }
        }
        let body = line.strip_prefix("- ").or_else(|| line.strip_prefix("* "));
        if let Some((checked, text)) = body.and_then(|body| {
            body.strip_prefix("[ ] ")
                .map(|text| (false, text))
                .or_else(|| {
                    body.strip_prefix("[x] ")
                        .or_else(|| body.strip_prefix("[X] "))
                        .map(|text| (true, text))
                })
        }) {
            let lower = text.to_lowercase();
            let evidence = match lower.find("evidence") {
                Some(at) => {
                    let tail = &text[at..];
                    let mut found: Vec<String> = backticked(tail)
                        .into_iter()
                        .filter(|token| looks_like_path(token))
                        .collect();
                    found.extend(
                        link_targets(tail)
                            .into_iter()
                            .filter(|target| !target.starts_with("http")),
                    );
                    found
                }
                None => Vec::new(),
            };
            parsed.checkboxes.push(Checkbox {
                line: index + 1,
                checked,
                text: text.to_string(),
                evidence,
            });
            continue;
        }
        if let Some(row) = line.strip_prefix('|') {
            let cells: Vec<&str> = row.split('|').map(str::trim).collect();
            if cells.len() >= 2 && scenario_id(cells[0]) {
                parsed.requirements.push(Requirement {
                    id: cells[0].to_string(),
                    line: index + 1,
                    text: cells[1..]
                        .join(" | ")
                        .trim_end_matches(" |")
                        .trim()
                        .to_string(),
                });
            }
        }
    }
    parsed
}

/// A spec or plan as the caller read it from the registry or from disk.
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    pub id: String,
    /// Path of the Markdown file, relative to the project root.
    pub path: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlanDocument {
    pub document: Document,
    /// The spec revision this plan was written against.
    pub pinned_spec_version: u32,
}

pub struct Inputs<'a> {
    pub spec: &'a Document,
    pub spec_version: u32,
    pub plans: &'a [PlanDocument],
    /// Every file path of the project.
    pub existing_files: &'a BTreeSet<String>,
    /// Files changed since the spec revision was approved.
    pub changed_since_approval: &'a BTreeSet<String>,
    /// Names of the tests in the project, as the test runner prints them.
    pub test_names: &'a [String],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Trace {
    pub requirement: String,
    pub plans: Vec<String>,
    pub tests: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SpecReport {
    pub findings: Vec<Finding>,
    pub traces: Vec<Trace>,
    /// Plan id to (checked boxes, all boxes).
    pub progress: BTreeMap<String, (usize, usize)>,
}

const VAGUE: &[&str] = &[
    "should",
    "appropriate",
    "as needed",
    "if possible",
    "etc",
    "user-friendly",
    "fast enough",
    "reasonable",
    "tbd",
    "todo",
    "somehow",
    "and/or",
];

fn finding(
    kind: &str,
    status: FindingStatus,
    severity: Severity,
    description: String,
    source: &str,
    locator: Option<String>,
    action: &str,
) -> Finding {
    Finding {
        severity,
        kind: kind.into(),
        status,
        description,
        source_ids: vec![source.to_string()],
        evidence: vec![IntelligenceEvidence {
            source_id: source.to_string(),
            locator,
            quote: None,
        }],
        recommended_action: action.into(),
    }
}

/// True when `reference`, written in a document at `document_path`, points at
/// a file that exists: as given from the project root, or relative to the
/// document's own folder.
fn resolves(reference: &str, document_path: &str, existing: &BTreeSet<String>) -> bool {
    let reference = reference.split('#').next().unwrap_or(reference);
    if existing.contains(reference) {
        return true;
    }
    let mut parts: Vec<&str> = document_path.split('/').collect();
    parts.pop();
    for segment in reference.split('/') {
        match segment {
            ".." => {
                if parts.pop().is_none() {
                    return false;
                }
            }
            "." | "" => {}
            other => parts.push(other),
        }
    }
    existing.contains(&parts.join("/"))
}

/// May this checkbox be checked? Only with evidence that resolves. This is
/// the rule an agent's "done" is held to.
pub fn may_check(checkbox: &Checkbox, document_path: &str, existing: &BTreeSet<String>) -> bool {
    !checkbox.evidence.is_empty()
        && checkbox
            .evidence
            .iter()
            .all(|reference| resolves(reference, document_path, existing))
}

fn check_boxes(
    document: &Document,
    parsed: &Parsed,
    existing: &BTreeSet<String>,
    findings: &mut Vec<Finding>,
) {
    for checkbox in parsed.checkboxes.iter().filter(|checkbox| checkbox.checked) {
        let at = Some(format!("{}:{}", document.path, checkbox.line));
        if checkbox.evidence.is_empty() {
            findings.push(finding(
                "checked_without_evidence",
                FindingStatus::Confirmed,
                Severity::Warning,
                format!("A checked box in {} names no evidence.", document.id),
                &document.id,
                at,
                "add_evidence_or_uncheck",
            ));
        } else if let Some(missing) = checkbox
            .evidence
            .iter()
            .find(|reference| !resolves(reference, &document.path, existing))
        {
            findings.push(finding(
                "evidence_not_found",
                FindingStatus::Confirmed,
                Severity::Warning,
                format!(
                    "A checked box in {} cites `{missing}`, which is not a file of the project.",
                    document.id
                ),
                &document.id,
                at,
                "fix_reference_or_uncheck",
            ));
        }
    }
}

/// Validate a spec against its plans, the files and the tests.
pub fn validate(inputs: &Inputs<'_>) -> SpecReport {
    let mut report = SpecReport::default();
    let spec = parse(&inputs.spec.text);

    if spec.requirements.is_empty() && spec.checkboxes.is_empty() {
        report.findings.push(finding(
            "missing_acceptance_criteria",
            FindingStatus::Confirmed,
            Severity::Critical,
            format!(
                "{} has no scenario row and no checkbox: nothing in it can be checked.",
                inputs.spec.id
            ),
            &inputs.spec.id,
            Some(inputs.spec.path.clone()),
            "add_acceptance_criteria",
        ));
    }
    let mut seen = BTreeSet::new();
    for requirement in &spec.requirements {
        let at = Some(format!("{}:{}", inputs.spec.path, requirement.line));
        if !seen.insert(requirement.id.as_str()) {
            report.findings.push(finding(
                "duplicate_requirement_id",
                FindingStatus::Confirmed,
                Severity::Warning,
                format!(
                    "Scenario id {} appears more than once in {}.",
                    requirement.id, inputs.spec.id
                ),
                &inputs.spec.id,
                at.clone(),
                "renumber",
            ));
        }
        let lower = requirement.text.to_lowercase();
        if let Some(word) = VAGUE.iter().find(|word| {
            lower
                .split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '/'))
                .any(|token| token == **word)
                || (word.contains(' ') && lower.contains(*word))
        }) {
            report.findings.push(finding(
                "ambiguous_requirement",
                FindingStatus::Suspected,
                Severity::Info,
                format!(
                    "Scenario {} uses \"{word}\", which a test cannot decide.",
                    requirement.id
                ),
                &inputs.spec.id,
                at,
                "state_a_checkable_outcome",
            ));
        }
    }
    check_boxes(
        inputs.spec,
        &spec,
        inputs.existing_files,
        &mut report.findings,
    );

    // Drift: a file the approved spec names was changed after approval.
    for file in spec
        .files
        .iter()
        .filter(|file| inputs.changed_since_approval.contains(*file))
    {
        report.findings.push(finding(
            "possible_drift",
            FindingStatus::Suspected,
            Severity::Warning,
            format!(
                "`{file}` is named in {} and changed after the revision was approved.",
                inputs.spec.id
            ),
            &inputs.spec.id,
            Some(file.clone()),
            "review_implementation",
        ));
    }

    let mut plan_text: Vec<(String, String)> = Vec::new();
    for plan in inputs.plans {
        let parsed = parse(&plan.document.text);
        let done = parsed
            .checkboxes
            .iter()
            .filter(|checkbox| checkbox.checked)
            .count();
        report
            .progress
            .insert(plan.document.id.clone(), (done, parsed.checkboxes.len()));
        check_boxes(
            &plan.document,
            &parsed,
            inputs.existing_files,
            &mut report.findings,
        );
        if plan.pinned_spec_version < inputs.spec_version {
            report.findings.push(finding(
                "stale_plan",
                FindingStatus::Confirmed,
                Severity::Warning,
                format!(
                    "{} was written against revision {} of {}; the spec is at revision {}.",
                    plan.document.id, plan.pinned_spec_version, inputs.spec.id, inputs.spec_version
                ),
                &plan.document.id,
                Some(plan.document.path.clone()),
                "review_plan_against_spec",
            ));
        }
        plan_text.push((plan.document.id.clone(), plan.document.text.clone()));
    }

    // Requirement to plan to test.
    let mentions = |text: &str, id: &str| {
        text.split(|c: char| !c.is_ascii_alphanumeric())
            .any(|token| token == id)
            || ranges(text).iter().any(|(letters, from, to)| {
                let digits = &id[letters.len().min(id.len())..];
                id.starts_with(letters.as_str())
                    && digits
                        .parse::<u32>()
                        .is_ok_and(|n| (*from..=*to).contains(&n))
            })
    };
    for requirement in spec
        .requirements
        .iter()
        .filter(|requirement| seen.contains(requirement.id.as_str()))
    {
        if report
            .traces
            .iter()
            .any(|trace| trace.requirement == requirement.id)
        {
            continue;
        }
        let prefix = format!("{}_", requirement.id.to_lowercase());
        let tests: Vec<String> = inputs
            .test_names
            .iter()
            .filter(|name| {
                name.rsplit("::").next().is_some_and(|last| {
                    last.starts_with(&prefix) || last.contains(&format!("_{prefix}"))
                })
            })
            .cloned()
            .collect();
        let plans: Vec<String> = plan_text
            .iter()
            .filter(|(_, text)| mentions(text, &requirement.id))
            .map(|(id, _)| id.clone())
            .collect();
        if plans.is_empty() && !inputs.plans.is_empty() {
            report.findings.push(finding(
                "requirement_without_plan",
                FindingStatus::Confirmed,
                Severity::Warning,
                format!("No plan mentions scenario {}.", requirement.id),
                &inputs.spec.id,
                Some(format!("{}:{}", inputs.spec.path, requirement.line)),
                "add_to_a_plan",
            ));
        }
        if tests.is_empty() && !inputs.test_names.is_empty() {
            report.findings.push(finding(
                "requirement_without_test",
                FindingStatus::Suspected,
                Severity::Info,
                format!("No test name starts with `{prefix}`.",),
                &inputs.spec.id,
                Some(format!("{}:{}", inputs.spec.path, requirement.line)),
                "add_or_name_a_test",
            ));
        }
        report.traces.push(Trace {
            requirement: requirement.id.clone(),
            plans,
            tests,
        });
    }
    report
}

/// Ranges such as `G1-G10`, `G1 to G10` or `C4, C5, C6` written in a plan.
/// Returns (letters, from, to) for each range.
fn ranges(text: &str) -> Vec<(String, u32, u32)> {
    let tokens: Vec<&str> = text
        .split(|c: char| !(c.is_ascii_alphanumeric()))
        .filter(|token| !token.is_empty())
        .collect();
    let split = |token: &str| -> Option<(String, u32)> {
        if !scenario_id(token) {
            return None;
        }
        let letters = token.chars().take_while(char::is_ascii_uppercase).count();
        Some((token[..letters].to_string(), token[letters..].parse().ok()?))
    };
    let mut out = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        let Some((letters, from)) = split(token) else {
            continue;
        };
        let next = match tokens.get(index + 1) {
            Some(&"to") => tokens.get(index + 2),
            other => other,
        };
        if let Some((other_letters, to)) = next.and_then(|token| split(token)) {
            if other_letters == letters && to > from {
                out.push((letters, from, to));
            }
        }
    }
    out
}

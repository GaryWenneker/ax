//! Context Intelligence: which of the candidate blocks an agent actually
//! needs. The deterministic part removes duplicates, scores relevance, finds
//! conflicts and missing context, and fits the budget. Only when that leaves
//! real doubt, and the user allows it, a model is asked to choose among the
//! optional blocks.
//!
//! Mandatory blocks (critical and always-apply rules, the required inject)
//! are never dropped, reordered or changed, whatever a model answers.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use crate::capability::{approx_tokens, terms};
use crate::contract::{
    ContextItem, DataClass, ExecutionContext, ExecutionProfile, GenerationParams,
    IntelligenceRequest, IntelligenceResponse, ResponseStatus, TaskKind, CONTRACT_VERSION,
};
use crate::engine::{Call, Engine};
use crate::error::IntelligenceError;
use crate::runtime::CancelToken;

pub const PROMPT_VERSION: &str = "context/1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockClass {
    /// Never dropped.
    Mandatory,
    HighValue,
    Optional,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub id: String,
    /// `rule`, `skill`, `memory`, `source`, `spec`, `plan` or another kind.
    pub kind: String,
    pub class: BlockClass,
    pub data_class: Option<DataClass>,
    pub path: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Conflict {
    pub first: String,
    pub second: String,
    pub about: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Deterministic,
    Assisted,
    /// A model was wanted and none answered; the deterministic plan stands.
    Degraded,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ContextPlan {
    /// Ids to deliver, in delivery order.
    pub keep: Vec<String>,
    pub dropped: Vec<(String, &'static str)>,
    pub missing: Vec<String>,
    pub conflicts: Vec<Conflict>,
    pub tokens_before: u64,
    pub tokens_after: u64,
    pub mode: Mode,
    /// What the model said about its own answer. Uncalibrated: stored and
    /// shown, used for nothing.
    pub reported_confidence: Option<f64>,
    /// True when the deterministic scores could not tell the optional blocks apart.
    pub uncertain: bool,
}

/// Topics whose presence in a task calls for a kind of context. When the
/// task names the topic and no candidate covers it, it is reported missing.
pub(crate) const EXPECTED: &[(&str, &[&str], &[&str])] = &[
    (
        "authentication_policy",
        &[
            "auth",
            "authentication",
            "login",
            "password",
            "passkey",
            "token",
            "session",
            "oauth",
        ],
        &["auth", "security", "credential", "passkey", "token"],
    ),
    (
        "migration_rules",
        &[
            "migration",
            "migrate",
            "schema",
            "database",
            "table",
            "column",
        ],
        &["migration", "schema", "database", "rollback"],
    ),
    (
        "api_compatibility",
        &["api", "endpoint", "route", "rest", "breaking"],
        &["api", "compatib", "endpoint", "contract", "version"],
    ),
    (
        "design_system_rules",
        &["ui", "css", "component", "layout", "badge", "theme"],
        &["design", "css", "contrast", "badge", "theme", "layout"],
    ),
    (
        "historical_bug_fixes",
        &["failing", "fails", "regression", "bug", "flaky", "panic"],
        &["bug", "fix", "regression", "incident", "flaky"],
    ),
];

fn normal(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn jaccard(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    a.intersection(b).count() as f64 / a.union(b).count() as f64
}

/// Share of the task's distinct terms that the block contains.
fn relevance(task: &BTreeSet<String>, block: &BTreeSet<String>) -> f64 {
    if task.is_empty() {
        return 0.0;
    }
    task.intersection(block).count() as f64 / task.len() as f64
}

/// "never log tokens" against "always log tokens": the same words after an
/// opposite directive, in two blocks of kind rule.
pub(crate) fn directives(text: &str) -> Vec<(bool, String)> {
    let lower = normal(text);
    let words: Vec<&str> = lower.split(' ').collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let (polarity, skip) = match (words[i], words.get(i + 1).copied()) {
            ("never", _) | ("don't", _) | ("dont", _) => (Some(false), 1),
            ("do" | "must" | "should", Some("not")) => (Some(false), 2),
            ("always", _) | ("must", _) => (Some(true), 1),
            _ => (None, 1),
        };
        if let Some(positive) = polarity {
            let object: Vec<&str> = words[i + skip..]
                .iter()
                .take(3)
                .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
                .filter(|w| !w.is_empty())
                .collect();
            if object.len() >= 2 {
                out.push((positive, object.join(" ")));
            }
        }
        i += skip;
    }
    out
}

fn find_conflicts(candidates: &[&Candidate]) -> Vec<Conflict> {
    let rules: Vec<(&Candidate, Vec<(bool, String)>)> = candidates
        .iter()
        .filter(|candidate| candidate.kind == "rule")
        .map(|candidate| (*candidate, directives(&candidate.text)))
        .collect();
    let mut out = Vec::new();
    for (index, (first, first_directives)) in rules.iter().enumerate() {
        for (second, second_directives) in &rules[index + 1..] {
            for (positive, object) in first_directives {
                if second_directives
                    .iter()
                    .any(|(other, same)| other != positive && same == object)
                {
                    out.push(Conflict {
                        first: first.id.clone(),
                        second: second.id.clone(),
                        about: object.clone(),
                    });
                }
            }
        }
    }
    out
}

fn find_missing(task_terms: &BTreeSet<String>, kept: &[&Candidate]) -> Vec<String> {
    let covered: String = kept
        .iter()
        .map(|candidate| normal(&candidate.text))
        .collect::<Vec<_>>()
        .join(" ");
    EXPECTED
        .iter()
        .filter(|(_, triggers, _)| triggers.iter().any(|trigger| task_terms.contains(*trigger)))
        .filter(|(_, _, evidence)| !evidence.iter().any(|word| covered.contains(word)))
        .map(|(name, _, _)| (*name).to_string())
        .collect()
}

struct Scored<'a> {
    candidate: &'a Candidate,
    score: f64,
    tokens: u64,
}

/// Mandatory blocks in their given order, then the rest by score, as far as
/// the budget goes. A mandatory block is kept even when it alone is over budget.
fn fit(
    scored: &[Scored<'_>],
    allowed: Option<&BTreeSet<String>>,
    budget_tokens: u64,
    dropped: &mut Vec<(String, &'static str)>,
) -> (Vec<String>, u64) {
    let mut keep = Vec::new();
    let mut used = 0;
    for entry in scored
        .iter()
        .filter(|entry| entry.candidate.class == BlockClass::Mandatory)
    {
        keep.push(entry.candidate.id.clone());
        used += entry.tokens;
    }
    let mut rest: Vec<&Scored<'_>> = scored
        .iter()
        .filter(|entry| entry.candidate.class != BlockClass::Mandatory)
        .collect();
    rest.sort_by(|a, b| {
        let class = |entry: &Scored<'_>| u8::from(entry.candidate.class != BlockClass::HighValue);
        class(a).cmp(&class(b)).then(b.score.total_cmp(&a.score))
    });
    for entry in rest {
        if allowed.is_some_and(|allowed| !allowed.contains(&entry.candidate.id)) {
            dropped.push((entry.candidate.id.clone(), "not selected"));
        } else if entry.score == 0.0 && entry.candidate.class == BlockClass::Optional {
            dropped.push((entry.candidate.id.clone(), "not relevant"));
        } else if used + entry.tokens > budget_tokens {
            dropped.push((entry.candidate.id.clone(), "over budget"));
        } else {
            used += entry.tokens;
            keep.push(entry.candidate.id.clone());
        }
    }
    (keep, used)
}

struct Prepared<'a> {
    scored: Vec<Scored<'a>>,
    dropped: Vec<(String, &'static str)>,
    task_terms: BTreeSet<String>,
    tokens_before: u64,
    uncertain: bool,
}

fn prepare<'a>(task: &str, candidates: &'a [Candidate]) -> Prepared<'a> {
    let task_terms: BTreeSet<String> = terms(task).into_iter().collect();
    let tokens_before = candidates
        .iter()
        .map(|candidate| approx_tokens(&candidate.text))
        .sum();
    let mut dropped = Vec::new();
    let mut seen: BTreeMap<String, BlockClass> = BTreeMap::new();
    let mut kept: Vec<(&Candidate, BTreeSet<String>)> = Vec::new();
    // Mandatory blocks first, so that a duplicate never displaces one.
    let ordered = candidates
        .iter()
        .filter(|candidate| candidate.class == BlockClass::Mandatory)
        .chain(
            candidates
                .iter()
                .filter(|candidate| candidate.class != BlockClass::Mandatory),
        );
    for candidate in ordered {
        let key = normal(&candidate.text);
        let words: BTreeSet<String> = terms(&candidate.text).into_iter().collect();
        if candidate.class != BlockClass::Mandatory {
            if seen.contains_key(&key) {
                dropped.push((candidate.id.clone(), "duplicate"));
                continue;
            }
            if words.len() >= 8 && kept.iter().any(|(_, other)| jaccard(&words, other) >= 0.9) {
                dropped.push((candidate.id.clone(), "near duplicate"));
                continue;
            }
        }
        seen.insert(key, candidate.class);
        kept.push((candidate, words));
    }
    // Back to the given order.
    let position: BTreeMap<&str, usize> = candidates
        .iter()
        .enumerate()
        .map(|(index, candidate)| (candidate.id.as_str(), index))
        .collect();
    kept.sort_by_key(|(candidate, _)| position[candidate.id.as_str()]);
    let scored: Vec<Scored<'a>> = kept
        .into_iter()
        .map(|(candidate, words)| Scored {
            candidate,
            score: relevance(&task_terms, &words),
            tokens: approx_tokens(&candidate.text),
        })
        .collect();
    // Doubt: several optional blocks, and none stands out.
    let mut optional: Vec<f64> = scored
        .iter()
        .filter(|entry| entry.candidate.class != BlockClass::Mandatory)
        .map(|entry| entry.score)
        .collect();
    optional.sort_by(|a, b| b.total_cmp(a));
    let uncertain = optional.len() >= 3 && (optional[0] < 0.34 || optional[0] - optional[2] < 0.15);
    Prepared {
        scored,
        dropped,
        task_terms,
        tokens_before,
        uncertain,
    }
}

fn finish(
    prepared: Prepared<'_>,
    allowed: Option<&BTreeSet<String>>,
    budget_tokens: u64,
    mode: Mode,
    model: Option<&Value>,
) -> ContextPlan {
    let Prepared {
        scored,
        mut dropped,
        task_terms,
        tokens_before,
        uncertain,
    } = prepared;
    let (keep, tokens_after) = fit(&scored, allowed, budget_tokens, &mut dropped);
    let kept: Vec<&Candidate> = scored
        .iter()
        .map(|entry| entry.candidate)
        .filter(|candidate| keep.contains(&candidate.id))
        .collect();
    let mut missing = find_missing(&task_terms, &kept);
    if let Some(reported) = model
        .and_then(|output| output.get("missing_context"))
        .and_then(Value::as_array)
    {
        for name in reported.iter().filter_map(Value::as_str) {
            // A model's "missing" is a suggestion to retrieve, kept as text.
            let name: String = name
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                .take(64)
                .collect();
            if !name.is_empty() && !missing.contains(&name) {
                missing.push(name);
            }
        }
    }
    ContextPlan {
        conflicts: find_conflicts(&kept),
        keep,
        dropped,
        missing,
        tokens_before,
        tokens_after,
        mode,
        reported_confidence: model
            .and_then(|output| output.get("confidence"))
            .and_then(Value::as_f64)
            .filter(|c| (0.0..=1.0).contains(c)),
        uncertain,
    }
}

/// The deterministic plan. Always available, never calls anything.
pub fn plan(task: &str, candidates: &[Candidate], budget_tokens: u64) -> ContextPlan {
    finish(
        prepare(task, candidates),
        None,
        budget_tokens,
        Mode::Deterministic,
        None,
    )
}

pub fn output_schema() -> Value {
    json!({
        "type": "object",
        "required": ["relevant_context_ids"],
        "properties": {
            "relevant_context_ids": {"type": "array", "items": {"type": "string"}},
            "missing_context": {"type": "array", "items": {"type": "string"}},
            "confidence": {"type": "number"}
        }
    })
}

pub struct Assist<'a> {
    pub engine: &'a Engine<'a>,
    pub context: ExecutionContext,
    pub request_id: String,
    pub profile: ExecutionProfile,
    pub deadline_ms: u64,
    pub source_revision_hash: &'a str,
    /// True for the preflight path: use a cached selection or none.
    pub cache_only: bool,
    pub cancel: &'a CancelToken,
}

/// The plan, with a model's selection among the optional blocks when the
/// deterministic scores leave doubt. Falls back to [`plan`] on any failure
/// that is not the caller's own (permission, disabled).
pub async fn plan_assisted(
    task: &str,
    candidates: &[Candidate],
    budget_tokens: u64,
    assist: Assist<'_>,
) -> Result<ContextPlan, IntelligenceError> {
    let prepared = prepare(task, candidates);
    if !prepared.uncertain {
        // F2: the local step is enough.
        return Ok(finish(
            prepared,
            None,
            budget_tokens,
            Mode::Deterministic,
            None,
        ));
    }
    let input: Vec<ContextItem> = prepared
        .scored
        .iter()
        .filter(|entry| entry.candidate.class != BlockClass::Mandatory)
        .map(|entry| ContextItem {
            id: entry.candidate.id.clone(),
            class: entry.candidate.data_class,
            path: entry.candidate.path.clone(),
            text: entry.candidate.text.clone(),
            mandatory: false,
        })
        .collect();
    let request = IntelligenceRequest {
        schema_version: CONTRACT_VERSION,
        request_id: assist.request_id,
        task: TaskKind::ContextValidation,
        profile: assist.profile,
        context: assist.context,
        instructions: format!(
            "A coding agent is about to work on this task:\n{}\n\nFrom the data items, list in `relevant_context_ids` the ids the agent needs for the task. \
             Leave out items that do not help. In `missing_context` name, in snake_case, kinds of information the task needs and no item provides.",
            task.chars().take(2_000).collect::<String>()
        ),
        input,
        output_schema: Some(output_schema()),
        max_output_tokens: 600,
        deadline_ms: assist.deadline_ms,
        generation: GenerationParams::default(),
        prompt_version: PROMPT_VERSION.into(),
        model: String::new(),
    };
    let local = IntelligenceResponse {
        schema_version: CONTRACT_VERSION,
        task: TaskKind::ContextValidation,
        request_id: request.request_id.clone(),
        project_id: request.context.project_id.clone(),
        status: ResponseStatus::Completed,
        findings: Vec::new(),
        output: None,
        usage: Default::default(),
        execution: Default::default(),
    };
    let outcome = assist
        .engine
        .execute(Call {
            request,
            capability: "context",
            local_answer: Some(local),
            source_revision_hash: assist.source_revision_hash,
            cache_ttl_ms: 6 * 3_600_000,
            max_task_micros: None,
            cache_only: assist.cache_only,
            cancel: assist.cancel,
        })
        .await;
    match outcome {
        Ok(response) if response.status == ResponseStatus::Completed => {
            let output = response.output.unwrap_or(Value::Null);
            // The engine already removed every id that was not sent.
            let allowed: BTreeSet<String> = output
                .get("relevant_context_ids")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect();
            Ok(finish(
                prepared,
                Some(&allowed),
                budget_tokens,
                Mode::Assisted,
                Some(&output),
            ))
        }
        Ok(_) => Ok(finish(prepared, None, budget_tokens, Mode::Degraded, None)),
        Err(error @ (IntelligenceError::PermissionDenied | IntelligenceError::Disabled)) => {
            Err(error)
        }
        Err(_) => Ok(finish(prepared, None, budget_tokens, Mode::Degraded, None)),
    }
}

/// The plan as the JSON every surface prints.
pub fn to_json(plan: &ContextPlan) -> Value {
    json!({
        "schemaVersion": CONTRACT_VERSION,
        "task": "context_validation",
        "mode": match plan.mode { Mode::Deterministic => "deterministic", Mode::Assisted => "assisted", Mode::Degraded => "degraded" },
        "relevant_context_ids": plan.keep,
        "dropped": plan.dropped.iter().map(|(id, reason)| json!({"id": id, "reason": reason})).collect::<Vec<_>>(),
        "missing_context": plan.missing,
        "conflicts": plan.conflicts.iter().map(|c| json!({"first": c.first, "second": c.second, "about": c.about})).collect::<Vec<_>>(),
        "recommendation": if plan.missing.is_empty() { "none" } else { "retrieve_additional_context" },
        "tokens": {"before": plan.tokens_before, "after": plan.tokens_after},
        "uncertain": plan.uncertain,
        "reported_confidence": plan.reported_confidence,
    })
}

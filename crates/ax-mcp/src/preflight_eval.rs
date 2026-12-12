//! The preflight regression set: real prompts with the blocks they must and
//! must not get, and a noise ceiling (`ax preflight --eval <file>`).
//!
//! A fixture file is JSON:
//!
//! ```json
//! { "noiseCeiling": 0.2,
//!   "cases": [ { "name": "admin polish", "call": 47440,
//!                "prompt": "admin polish: budgets page and all AX Admin pages professional layout",
//!                "expect": ["rule:wcag-contrast", "rule:first-row-open"],
//!                "forbid": ["audit:java-review", "budget", "spec"] } ] }
//! ```
//!
//! Block names are the reply's `blocks`: `rule:<id>` and `skill:<name>` for
//! bodies, `ref:<id>` for one-line pointers, `audit:<name>`, `budget`,
//! `spec`, `project_memory`, `history`, `history:recent`, `nudge`,
//! `memories`. A name ending in `*` matches by prefix. Each case runs in a
//! fresh engine without a context marker, as a new agent would.

use std::path::Path;

use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvalSet {
    #[serde(default)]
    pub noise_ceiling: Option<f64>,
    pub cases: Vec<EvalCase>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvalCase {
    #[serde(default)]
    pub name: Option<String>,
    /// The call log id the prompt came from, for reference.
    #[serde(default)]
    pub call: Option<i64>,
    pub prompt: String,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub expect: Vec<String>,
    #[serde(default)]
    pub forbid: Vec<String>,
    #[serde(default)]
    pub noise_ceiling: Option<f64>,
    /// Why the case is here or why its ceiling differs.
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CaseResult {
    pub name: String,
    pub missing: Vec<String>,
    pub forbidden: Vec<String>,
    pub noise: f64,
    pub ceiling: f64,
    pub chars: usize,
    pub blocks: Vec<String>,
    /// Why each rule, skill or spec was kept.
    pub relevance: Value,
}

impl CaseResult {
    pub fn ok(&self) -> bool {
        self.missing.is_empty() && self.forbidden.is_empty() && self.noise <= self.ceiling
    }
}

/// Default noise ceiling when neither the case nor the set names one.
pub const DEFAULT_NOISE_CEILING: f64 = 0.2;

fn matches(pattern: &str, block: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => block.starts_with(prefix),
        None => pattern == block,
    }
}

/// An expected rule also counts as delivered by its reminder line (`ref:<id>`):
/// after the first injection in an agent context, preflight names the rule
/// instead of sending its body again.
fn delivers(pattern: &str, block: &str) -> bool {
    matches(pattern, block)
        || pattern
            .strip_prefix("rule:")
            .zip(block.strip_prefix("ref:"))
            .is_some_and(|(rule, reference)| matches(rule, reference))
}

/// Check one preflight reply against a case.
pub fn check(case: &EvalCase, set_ceiling: Option<f64>, reply: &Value) -> CaseResult {
    let blocks: Vec<String> = reply["blocks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();
    let missing = case
        .expect
        .iter()
        .filter(|p| !blocks.iter().any(|b| delivers(p, b)))
        .cloned()
        .collect();
    let forbidden = case
        .forbid
        .iter()
        .filter(|p| blocks.iter().any(|b| matches(p, b)))
        .cloned()
        .collect();
    CaseResult {
        name: case
            .name
            .clone()
            .unwrap_or_else(|| ax_utils::truncate_chars(&case.prompt, 60, "…")),
        missing,
        forbidden,
        noise: reply["noise"]["ratio"].as_f64().unwrap_or(0.0),
        ceiling: case
            .noise_ceiling
            .or(set_ceiling)
            .unwrap_or(DEFAULT_NOISE_CEILING),
        chars: reply["inject"].as_str().map_or(0, str::len),
        blocks,
        relevance: reply["relevance"].clone(),
    }
}

/// Run every case of `set` against the project at `root`.
pub async fn run(root: &Path, set: &EvalSet) -> Result<Vec<CaseResult>, String> {
    let mut out = Vec::new();
    for case in &set.cases {
        let mut engine = crate::McpEngine::with_project_root(root.to_path_buf());
        let reply = crate::call_tool(
            &mut engine,
            "ax_preflight",
            json!({ "prompt": case.prompt, "files": case.files }),
        )
        .await?;
        out.push(check(case, set.noise_ceiling, &reply));
    }
    Ok(out)
}

/// The report as text: one line per case, then what failed.
pub fn report(results: &[CaseResult]) -> String {
    let mut text = String::new();
    for r in results {
        text.push_str(&format!(
            "{} {} — noise {:.0}% (ceiling {:.0}%), {} chars\n",
            if r.ok() { "PASS" } else { "FAIL" },
            r.name,
            r.noise * 100.0,
            r.ceiling * 100.0,
            r.chars
        ));
        if !r.missing.is_empty() {
            text.push_str(&format!("  missing: {}\n", r.missing.join(", ")));
        }
        if !r.forbidden.is_empty() {
            text.push_str(&format!(
                "  forbidden but sent: {}\n",
                r.forbidden.join(", ")
            ));
        }
    }
    let passed = results.iter().filter(|r| r.ok()).count();
    text.push_str(&format!("{passed}/{} passed\n", results.len()));
    text
}

pub fn results_json(results: &[CaseResult]) -> Value {
    json!(results
        .iter()
        .map(|r| json!({
            "name": r.name, "ok": r.ok(), "missing": r.missing, "forbidden": r.forbidden,
            "noise": r.noise, "ceiling": r.ceiling, "chars": r.chars, "blocks": r.blocks,
        }))
        .collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_case_fails_on_a_missing_or_forbidden_block_or_too_much_noise() {
        let case: EvalCase = serde_json::from_value(json!({
            "prompt": "p", "expect": ["rule:a", "skill:*"], "forbid": ["audit:*", "budget"]
        }))
        .unwrap();
        let good =
            json!({ "blocks": ["rule:a", "skill:x"], "noise": { "ratio": 0.1 }, "inject": "x" });
        assert!(check(&case, None, &good).ok());
        let bad = json!({ "blocks": ["skill:x", "audit:java"], "noise": { "ratio": 0.5 } });
        let r = check(&case, Some(0.3), &bad);
        assert_eq!(r.missing, vec!["rule:a"]);
        assert_eq!(r.forbidden, vec!["audit:*"]);
        assert!(!r.ok());
    }
}

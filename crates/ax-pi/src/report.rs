//! Text and JSON economics reports. Figures are estimates.

use crate::economics::display_amount;
use crate::store::{ModelRow, OptimizationRow, PersistedSnapshot, TurnRow};
use crate::types::{BudgetSnapshot, ToolEconomicsRecord};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone, serde::Serialize)]
pub struct EconomicsReport {
    /// The session the report is filtered to; `None` when it covers every session.
    pub session_id: Option<String>,
    pub turns: usize,
    pub models: Vec<String>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_input_tokens: u64,
    pub tool_output_tokens: BTreeMap<String, u64>,
    pub repeated_output_tokens: u64,
    pub estimated_model_cost: Option<f64>,
    pub potential_optimization_cost: Option<f64>,
    pub largest_tool: Option<String>,
    pub currency: String,
    pub budget: Option<BudgetSnapshot>,
    /// Why a configured monthly budget is not in `budget`; absent when there
    /// is no monthly budget or it is compared.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget_omitted: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct OptimizationReport {
    pub items: Vec<OptimizationGroup>,
    pub total_estimated_avoidable_tokens: u64,
}

/// One item of the optimization report: the tool that was called, what to use
/// instead, and what that would save.
pub type OptimizationGroup = ax_usage::AdviceItem;

/// Advice stored by the agent runtime, as opposed to the read guard.
pub const SOURCE_AGENT_RUNTIME: &str = "agent-runtime";

/// Borrowed rows a report is built from, so a live integration can report
/// without copying its state.
pub(crate) struct ReportRows<'a> {
    pub turns: &'a [TurnRow],
    pub tools: &'a [ToolEconomicsRecord],
    pub models: &'a [ModelRow],
    pub optimizations: &'a [OptimizationRow],
}

impl<'a> ReportRows<'a> {
    fn of(snapshot: &'a PersistedSnapshot) -> Self {
        Self {
            turns: &snapshot.turns,
            tools: &snapshot.tools,
            models: &snapshot.models,
            optimizations: &snapshot.optimizations,
        }
    }
}

pub fn economics_from(
    snapshot: &PersistedSnapshot,
    session_filter: Option<&str>,
    currency: &str,
    budget: Option<BudgetSnapshot>,
) -> EconomicsReport {
    economics_of(&ReportRows::of(snapshot), session_filter, currency, budget)
}

pub(crate) fn economics_of(
    rows: &ReportRows<'_>,
    session_filter: Option<&str>,
    currency: &str,
    budget: Option<BudgetSnapshot>,
) -> EconomicsReport {
    let tools = filter_tools(rows.tools, session_filter);
    let turns = filter_turns(rows.turns, session_filter);
    let models = filter_models(rows.models, session_filter);
    let mut tool_output_tokens: BTreeMap<String, u64> = BTreeMap::new();
    let mut repeated_output_tokens = 0u64;
    for tool in &tools {
        *tool_output_tokens
            .entry(tool.tool_name.clone())
            .or_insert(0) += u64::from(tool.output_tokens);
        if tool.repeated {
            repeated_output_tokens += u64::from(tool.output_tokens);
        }
    }
    let largest_tool = tool_output_tokens
        .iter()
        .max_by_key(|(_, tokens)| *tokens)
        .map(|(name, _)| name.clone());
    let input_tokens = models.iter().filter_map(|model| model.input_tokens).sum();
    let output_tokens = models.iter().filter_map(|model| model.output_tokens).sum();
    let cached_input_tokens = models
        .iter()
        .filter_map(|model| model.cached_input_tokens)
        .sum();
    let estimated_model_cost = sum_optional(models.iter().map(|model| model.estimated_cost));
    EconomicsReport {
        session_id: session_filter.map(str::to_string),
        turns: turns.len(),
        models: distinct_models(&models),
        input_tokens,
        output_tokens,
        cached_input_tokens,
        tool_output_tokens,
        repeated_output_tokens,
        estimated_model_cost,
        potential_optimization_cost: potential_cost(rows.optimizations, &tools),
        largest_tool,
        currency: currency.to_string(),
        budget,
        budget_omitted: None,
    }
}

pub fn optimization_from(snapshot: &PersistedSnapshot) -> OptimizationReport {
    optimization_with(&snapshot.optimizations, &snapshot.tools)
}

/// The stored advice grouped per called tool and alternative. `tools` gives
/// the tool each piece of advice was about; advice whose call is not in it is
/// listed under its alternative.
pub(crate) fn optimization_with(
    optimizations: &[OptimizationRow],
    tools: &[ToolEconomicsRecord],
) -> OptimizationReport {
    let calls: HashMap<&str, &ToolEconomicsRecord> =
        tools.iter().map(|tool| (tool.id.as_str(), tool)).collect();
    // Per (called tool, alternative): the group and its saved tokens.
    let mut groups: BTreeMap<(String, String), OptimizationGroup> = BTreeMap::new();
    for row in optimizations {
        let alternative = &row.alternative.tool_name;
        let call = calls.get(row.tool_call_id.as_str());
        let label = call.map_or(alternative, |tool| &tool.tool_name);
        let saved = u64::from(
            row.alternative
                .estimated_current_tokens
                .saturating_sub(row.alternative.estimated_alternative_tokens),
        );
        let entry = groups
            .entry((label.clone(), alternative.clone()))
            .or_insert_with(|| {
                let (rule, advice) = stored_rule(alternative);
                OptimizationGroup {
                    label: label.clone(),
                    alternative: alternative.clone(),
                    calls: 0,
                    tokens: 0,
                    estimated_reduction_percent: 0.0,
                    source: if call.is_some_and(|tool| tool.input_hash == READ_GUARD_HASH) {
                        ax_usage::SOURCE_READ_GUARD.into()
                    } else {
                        SOURCE_AGENT_RUNTIME.into()
                    },
                    rule: rule.into(),
                    advice,
                    avoidable_tokens: 0,
                    measured: false,
                }
            });
        entry.calls += 1;
        entry.tokens += u64::from(row.alternative.estimated_current_tokens);
        entry.avoidable_tokens += saved;
    }
    let mut report = OptimizationReport {
        items: groups.into_values().collect(),
        total_estimated_avoidable_tokens: 0,
    };
    for group in &mut report.items {
        group.measured = group.tokens > 0;
        group.estimated_reduction_percent = if group.tokens == 0 {
            0.0
        } else {
            group.avoidable_tokens as f64 * 100.0 / group.tokens as f64
        };
    }
    finish(&mut report);
    report
}

/// `input_hash` of a tool call the read guard recorded.
const READ_GUARD_HASH: &str = "read-guard";

/// The rule behind a stored alternative and the sentence that says what to do.
/// The database keeps the alternative, not the rule that produced it.
fn stored_rule(alternative: &str) -> (&'static str, String) {
    match alternative {
        "ax_node" => (
            "indexed-read",
            "Open the symbol with ax_node instead of reading the whole file.".into(),
        ),
        "ax_explore" => (
            "known-symbol-search",
            "Ask ax_explore for the symbol instead of searching the files.".into(),
        ),
        "cached-result" => (
            "exact-repeat",
            "The same call already ran. Reuse its result.".into(),
        ),
        "filtered-output" => (
            "oversized-output",
            "The output was over the size threshold. Filter or narrow the call.".into(),
        ),
        other => ("stored", format!("Use {other} instead.")),
    }
}

/// Put the most avoidable first and total the report.
fn finish(report: &mut OptimizationReport) {
    ax_usage::sort_advice(&mut report.items);
    report.total_estimated_avoidable_tokens =
        report.items.iter().map(|item| item.avoidable_tokens).sum();
}

/// Add advice from another source, put the most avoidable first and total again.
pub fn merge_advice(report: &mut OptimizationReport, extra: Vec<OptimizationGroup>) {
    report.items.extend(extra);
    finish(report);
}

/// The optimization report of a snapshot plus the call-log advice, as text and
/// JSON. A call log that could not be read leaves the stored advice in place
/// and is named in the returned error.
pub fn advice_report(
    snapshot: &PersistedSnapshot,
    call_log: Result<Vec<OptimizationGroup>, String>,
) -> Result<(String, serde_json::Value, Option<String>), String> {
    let mut report = optimization_from(snapshot);
    let error = match call_log {
        Ok(extra) => {
            merge_advice(&mut report, extra);
            None
        }
        Err(err) => Some(err),
    };
    let json = serde_json::to_value(&report).map_err(|err| err.to_string())?;
    Ok((format_optimization(&report), json, error))
}

#[cfg(test)]
pub(crate) fn optimization_of(optimizations: &[OptimizationRow]) -> OptimizationReport {
    optimization_with(optimizations, &[])
}

/// Convert stored USD figures into the configured display currency.
/// Euro display needs `usd_per_eur`. Without that rate the label stays USD.
pub fn apply_display_currency(
    report: &mut EconomicsReport,
    currency: &str,
    usd_per_eur: Option<f64>,
) {
    let label = display_amount(
        report.estimated_model_cost.unwrap_or(0.0),
        currency,
        usd_per_eur,
    )
    .1;
    if let Some(cost) = report.estimated_model_cost {
        report.estimated_model_cost = Some(display_amount(cost, currency, usd_per_eur).0);
    }
    if let Some(cost) = report.potential_optimization_cost {
        report.potential_optimization_cost = Some(display_amount(cost, currency, usd_per_eur).0);
    }
    if let Some(budget) = report.budget.as_mut() {
        budget.spent = display_amount(budget.spent, currency, usd_per_eur).0;
        budget.remaining = display_amount(budget.remaining, currency, usd_per_eur).0;
        budget.projected = display_amount(budget.projected, currency, usd_per_eur).0;
        budget.currency = label.clone();
    }
    report.currency = label;
}

pub fn format_economics(report: &EconomicsReport) -> String {
    let mut lines = vec![
        "AX AGENT ECONOMICS".into(),
        String::new(),
        format!(
            "Session:\n{}",
            report.session_id.as_deref().unwrap_or("(all sessions)")
        ),
        String::new(),
        format!("Turns:\n{}", report.turns),
        String::new(),
        format!(
            "Model:\n{}",
            if report.models.is_empty() {
                "(none)".into()
            } else {
                report.models.join(", ")
            }
        ),
        String::new(),
        "Tokens:".into(),
        format!("Input       {}", format_int(report.input_tokens)),
        format!("Output       {}", format_int(report.output_tokens)),
        format!("Cached       {}", format_int(report.cached_input_tokens)),
        String::new(),
        "Tool output:".into(),
    ];
    if report.tool_output_tokens.is_empty() {
        lines.push("(none)".into());
    } else {
        for (name, tokens) in &report.tool_output_tokens {
            lines.push(format!("{name:<12} {}", format_int(*tokens)));
        }
    }
    lines.push(String::new());
    lines.push(format!(
        "Estimated cost:\n{}",
        money(report.estimated_model_cost, &report.currency)
    ));
    lines.push(String::new());
    lines.push(format!(
        "Potential optimization:\n{}",
        money(report.potential_optimization_cost, &report.currency)
    ));
    lines.push(String::new());
    lines.push(format!(
        "Largest source:\n{}",
        report.largest_tool.as_deref().unwrap_or("(none)")
    ));
    lines.push(String::new());
    lines.push(format!(
        "Repeated output:\n{} tokens",
        format_int(report.repeated_output_tokens)
    ));
    if let Some(budget) = &report.budget {
        lines.push(String::new());
        lines.push(format!(
            "Budget ({}):\nspent {}  remaining {}  projected {}",
            budget.currency,
            plain(budget.spent),
            plain(budget.remaining),
            plain(budget.projected)
        ));
    } else if let Some(reason) = &report.budget_omitted {
        lines.push(String::new());
        lines.push(format!("Budget:\n{reason}"));
    }
    lines.join("\n")
}

pub fn format_optimization(report: &OptimizationReport) -> String {
    let mut lines = vec![
        "AX OPTIMIZATION REPORT".into(),
        String::new(),
        "Potential savings".into(),
        String::new(),
    ];
    if report.items.is_empty() {
        lines.push("(none)".into());
    }
    for (index, item) in report.items.iter().enumerate() {
        lines.push(format!("{}. {}", index + 1, item.label));
        lines.push(format!("   use: {}", item.alternative));
        if !item.advice.is_empty() {
            lines.push(format!("   {}", item.advice));
        }
        lines.push(format!(
            "   {} {}",
            item.calls,
            if item.calls == 1 { "call" } else { "calls" }
        ));
        if item.measured {
            lines.push(format!("   {} tokens", format_int(item.tokens)));
            lines.push(format!(
                "   avoidable: {} tokens ({:.0}%)",
                format_int(item.avoidable_tokens),
                item.estimated_reduction_percent
            ));
        } else {
            lines.push("   size not measured".into());
        }
        lines.push(String::new());
    }
    lines.push(format!(
        "Total estimated avoidable context:\n{} tokens",
        format_int(report.total_estimated_avoidable_tokens)
    ));
    lines.push(String::new());
    lines.push("These figures are estimates.".into());
    lines.join("\n")
}

fn filter_tools<'a>(
    tools: &'a [ToolEconomicsRecord],
    session: Option<&str>,
) -> Vec<&'a ToolEconomicsRecord> {
    tools
        .iter()
        .filter(|tool| session.map(|id| tool.session_id == id).unwrap_or(true))
        .collect()
}

fn filter_turns<'a>(turns: &'a [TurnRow], session: Option<&str>) -> Vec<&'a TurnRow> {
    turns
        .iter()
        .filter(|turn| session.map(|id| turn.session_id == id).unwrap_or(true))
        .collect()
}

fn filter_models<'a>(models: &'a [ModelRow], session: Option<&str>) -> Vec<&'a ModelRow> {
    models
        .iter()
        .filter(|model| session.map(|id| model.session_id == id).unwrap_or(true))
        .collect()
}

fn potential_cost(rows: &[OptimizationRow], tools: &[&ToolEconomicsRecord]) -> Option<f64> {
    let by_id: HashMap<&str, &ToolEconomicsRecord> =
        tools.iter().map(|tool| (tool.id.as_str(), *tool)).collect();
    let mut total = 0.0;
    let mut any = false;
    for row in rows {
        let saved = row
            .alternative
            .estimated_current_tokens
            .saturating_sub(row.alternative.estimated_alternative_tokens);
        if let Some(tool) = by_id.get(row.tool_call_id.as_str()) {
            if let Some(cost) = tool.context_cost_usd {
                if tool.output_tokens > 0 {
                    total += cost * (f64::from(saved) / f64::from(tool.output_tokens));
                    any = true;
                }
            }
        }
    }
    any.then_some(total)
}

/// Model names in first-seen order, each listed once.
fn distinct_models(models: &[&ModelRow]) -> Vec<String> {
    let mut seen = HashSet::new();
    models
        .iter()
        .filter_map(|model| model.model.as_deref())
        .filter(|name| seen.insert(*name))
        .map(str::to_string)
        .collect()
}

fn sum_optional<I>(values: I) -> Option<f64>
where
    I: Iterator<Item = Option<f64>>,
{
    let mut total = 0.0;
    let mut any = false;
    for value in values.flatten() {
        total += value;
        any = true;
    }
    any.then_some(total)
}

fn format_int(value: u64) -> String {
    let raw = value.to_string();
    let mut out = String::new();
    for (index, ch) in raw.chars().rev().enumerate() {
        if index > 0 && index % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

fn money(amount: Option<f64>, currency: &str) -> String {
    match amount {
        Some(value) if currency.eq_ignore_ascii_case("eur") => format!("€{value:.2}"),
        Some(value) => format!("{value:.2} {currency}"),
        None => "unknown".into(),
    }
}

fn plain(value: f64) -> String {
    format!("{value:.2}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eur_display_divides_by_usd_per_eur() {
        let mut report = EconomicsReport {
            session_id: None,
            turns: 0,
            models: Vec::new(),
            input_tokens: 0,
            output_tokens: 0,
            cached_input_tokens: 0,
            tool_output_tokens: BTreeMap::new(),
            repeated_output_tokens: 0,
            estimated_model_cost: Some(1.08),
            potential_optimization_cost: Some(0.54),
            largest_tool: None,
            currency: "USD".into(),
            budget: None,
            budget_omitted: None,
        };
        apply_display_currency(&mut report, "EUR", Some(1.08));
        assert_eq!(report.currency, "EUR");
        assert!((report.estimated_model_cost.unwrap() - 1.0).abs() < 0.001);
        assert!((report.potential_optimization_cost.unwrap() - 0.5).abs() < 0.001);
        let text = format_economics(&report);
        assert!(text.contains("€1.00"));
    }

    #[test]
    fn eur_without_a_rate_stays_usd() {
        let mut report = EconomicsReport {
            session_id: None,
            turns: 0,
            models: Vec::new(),
            input_tokens: 0,
            output_tokens: 0,
            cached_input_tokens: 0,
            tool_output_tokens: BTreeMap::new(),
            repeated_output_tokens: 0,
            estimated_model_cost: Some(2.0),
            potential_optimization_cost: None,
            largest_tool: None,
            currency: "EUR".into(),
            budget: None,
            budget_omitted: None,
        };
        apply_display_currency(&mut report, "EUR", None);
        assert_eq!(report.currency, "USD");
        assert!((report.estimated_model_cost.unwrap() - 2.0).abs() < 0.001);
    }

    fn report_with_budget(currency: &str) -> EconomicsReport {
        EconomicsReport {
            session_id: None,
            turns: 0,
            models: Vec::new(),
            input_tokens: 0,
            output_tokens: 0,
            cached_input_tokens: 0,
            tool_output_tokens: BTreeMap::new(),
            repeated_output_tokens: 0,
            estimated_model_cost: None,
            potential_optimization_cost: None,
            largest_tool: None,
            currency: currency.into(),
            budget: Some(BudgetSnapshot {
                spent: 10.8,
                remaining: 54.0,
                projected: 21.6,
                currency: "USD".into(),
                days_elapsed: 10,
                days_remaining: 20,
            }),
            budget_omitted: None,
        }
    }

    #[test]
    fn eur_display_converts_every_budget_figure_and_labels_it() {
        let mut report = report_with_budget("USD");
        apply_display_currency(&mut report, "EUR", Some(1.08));
        assert_eq!(report.currency, "EUR");
        let budget = report.budget.expect("budget");
        assert_eq!(budget.currency, "EUR");
        assert!((budget.spent - 10.0).abs() < 1e-9, "{budget:?}");
        assert!((budget.remaining - 50.0).abs() < 1e-9, "{budget:?}");
        assert!((budget.projected - 20.0).abs() < 1e-9, "{budget:?}");
        assert_eq!((budget.days_elapsed, budget.days_remaining), (10, 20));
    }

    #[test]
    fn eur_display_without_a_rate_leaves_the_budget_in_usd() {
        let mut report = report_with_budget("EUR");
        apply_display_currency(&mut report, "EUR", None);
        assert_eq!(report.currency, "USD");
        let budget = report.budget.expect("budget");
        assert_eq!(budget.currency, "USD");
        assert!((budget.spent - 10.8).abs() < 1e-9, "{budget:?}");
        assert!((budget.remaining - 54.0).abs() < 1e-9, "{budget:?}");
    }
}

#[cfg(test)]
mod aggregate_tests {
    use super::*;
    use crate::store::SessionRow;
    use crate::types::{Confidence, ToolAlternative};

    fn session(id: &str) -> SessionRow {
        SessionRow {
            id: id.into(),
            project_id: "p".into(),
            created_at: 1,
            updated_at: 2,
            repository_root: None,
            active_branch: None,
            cache_namespace: String::new(),
        }
    }

    fn model(id: &str, session_id: &str, name: &str) -> ModelRow {
        ModelRow {
            id: id.into(),
            session_id: session_id.into(),
            turn_id: None,
            provider: Some("anthropic".into()),
            model: Some(name.into()),
            input_tokens: Some(10),
            output_tokens: Some(1),
            cached_input_tokens: None,
            estimated_cost: Some(0.01),
            created_at: 1,
        }
    }

    fn tool(id: &str, output_tokens: u32, cost: f64) -> ToolEconomicsRecord {
        ToolEconomicsRecord {
            id: id.into(),
            session_id: "s1".into(),
            turn_id: "t1".into(),
            tool_name: "rg".into(),
            input_hash: "h".into(),
            input_bytes: None,
            output_bytes: None,
            output_tokens,
            token_confidence: "estimated".into(),
            duration_ms: 0,
            execution_cost_usd: 0.0,
            context_cost_usd: Some(cost),
            cache_hit: false,
            repeated: false,
            alternative: None,
        }
    }

    fn optimization(id: &str, call: &str, current: u32, alternative: u32) -> OptimizationRow {
        let percent = if current == 0 {
            0.0
        } else {
            f64::from(current - alternative) * 100.0 / f64::from(current)
        };
        OptimizationRow {
            id: id.into(),
            tool_call_id: call.into(),
            accepted: false,
            alternative: ToolAlternative {
                tool_name: "ax_explore".into(),
                estimated_current_tokens: current,
                estimated_alternative_tokens: alternative,
                estimated_reduction_percent: percent,
                confidence: Confidence::High,
                reason: "graph".into(),
                rule: "rg-symbol".into(),
            },
        }
    }

    fn snapshot() -> PersistedSnapshot {
        PersistedSnapshot {
            sessions: vec![session("s1"), session("s2")],
            turns: Vec::new(),
            tools: Vec::new(),
            models: vec![
                model("m1", "s1", "claude"),
                model("m2", "s2", "claude"),
                model("m3", "s1", "gpt"),
                model("m4", "s1", "claude"),
            ],
            optimizations: Vec::new(),
        }
    }

    #[test]
    fn unfiltered_report_is_labelled_as_all_sessions() {
        let report = economics_from(&snapshot(), None, "USD", None);
        assert_eq!(report.session_id, None, "the totals cover every session");
        assert_eq!(report.input_tokens, 40);
        assert!(format_economics(&report).contains("Session:\n(all sessions)"));
        let filtered = economics_from(&snapshot(), Some("s2"), "USD", None);
        assert_eq!(filtered.session_id.as_deref(), Some("s2"));
        assert_eq!(filtered.input_tokens, 10);
    }

    #[test]
    fn report_lists_each_model_once_in_first_seen_order() {
        let report = economics_from(&snapshot(), None, "USD", None);
        assert_eq!(report.models, vec!["claude".to_string(), "gpt".to_string()]);
        assert!(format_economics(&report).contains("Model:\nclaude, gpt\n"));
    }

    #[test]
    fn group_reduction_is_saved_over_current_for_the_whole_group() {
        let report = optimization_of(&[
            optimization("o1", "c1", 7423, 668),
            optimization("o2", "c2", 0, 0),
        ]);
        let group = &report.items[0];
        assert_eq!((group.calls, group.tokens), (2, 7423));
        let expected = f64::from(7423 - 668) * 100.0 / 7423.0;
        assert!(
            (group.estimated_reduction_percent - expected).abs() < 1e-9,
            "{group:?}"
        );
        assert_eq!(report.total_estimated_avoidable_tokens, 7423 - 668);
    }

    #[test]
    fn potential_cost_matches_each_optimization_to_its_tool_call() {
        let tools = [tool("c1", 1000, 0.10), tool("c2", 500, 0.20)];
        let refs: Vec<&ToolEconomicsRecord> = tools.iter().collect();
        let rows = [
            optimization("o1", "c1", 1000, 500),
            optimization("o2", "c2", 500, 0),
            optimization("o3", "missing", 900, 0),
        ];
        let cost = potential_cost(&rows, &refs).expect("a cost");
        assert!((cost - (0.05 + 0.20)).abs() < 1e-9, "{cost}");
        assert_eq!(potential_cost(&rows[2..], &refs), None);
    }
}

#[cfg(test)]
mod advice_tests {
    use super::*;
    use crate::types::{Confidence, ToolAlternative};

    fn call(id: &str, name: &str, input_hash: &str) -> ToolEconomicsRecord {
        ToolEconomicsRecord {
            id: id.into(),
            session_id: "s".into(),
            turn_id: "t".into(),
            tool_name: name.into(),
            input_hash: input_hash.into(),
            input_bytes: None,
            output_bytes: None,
            output_tokens: 0,
            token_confidence: "estimated".into(),
            duration_ms: 0,
            execution_cost_usd: 0.0,
            context_cost_usd: None,
            cache_hit: false,
            repeated: false,
            alternative: None,
        }
    }

    fn advice(call: &str, alternative: &str, current: u32, smaller: u32) -> OptimizationRow {
        OptimizationRow {
            id: format!("opt-{call}"),
            tool_call_id: call.into(),
            accepted: false,
            alternative: ToolAlternative {
                tool_name: alternative.into(),
                estimated_current_tokens: current,
                estimated_alternative_tokens: smaller,
                estimated_reduction_percent: 0.0,
                confidence: Confidence::High,
                reason: String::new(),
                rule: "stored".into(),
            },
        }
    }

    fn stored() -> (Vec<OptimizationRow>, Vec<ToolEconomicsRecord>) {
        (
            vec![
                advice("c1", "ax_node", 2_000, 640),
                advice("c2", "ax_node", 1_000, 640),
                advice("c3", "ax_explore", 0, 0),
                advice("gone", "ax_node", 100, 50),
                advice("c5", "filtered-output", 9_000, 2_000),
            ],
            vec![
                call("c1", "read", "read-guard"),
                call("c2", "read", "read-guard"),
                call("c3", "rg", "read-guard"),
                call("c5", "bash", "a1b2"),
            ],
        )
    }

    #[test]
    fn advice_is_listed_under_the_tool_that_was_called() {
        let (rows, tools) = stored();
        let report = optimization_with(&rows, &tools);
        let seen: Vec<(&str, &str, u64, u64, u64, bool)> = report
            .items
            .iter()
            .map(|i| {
                (
                    i.label.as_str(),
                    i.alternative.as_str(),
                    i.calls,
                    i.tokens,
                    i.avoidable_tokens,
                    i.measured,
                )
            })
            .collect();
        assert_eq!(
            seen,
            vec![
                ("bash", "filtered-output", 1, 9_000, 7_000, true),
                ("read", "ax_node", 2, 3_000, 1_720, true),
                // Its tool call is gone, so it keeps the alternative as label.
                ("ax_node", "ax_node", 1, 100, 50, true),
                ("rg", "ax_explore", 1, 0, 0, false),
            ]
        );
        assert_eq!(report.total_estimated_avoidable_tokens, 8_770);
        let read = &report.items[1];
        assert!((read.estimated_reduction_percent - 1_720.0 * 100.0 / 3_000.0).abs() < 1e-9);
        assert_eq!(report.items[3].estimated_reduction_percent, 0.0);
    }

    #[test]
    fn each_item_names_its_source_rule_and_what_to_do() {
        let (rows, tools) = stored();
        let report = optimization_with(&rows, &tools);
        let seen: Vec<(&str, &str, &str)> = report
            .items
            .iter()
            .map(|i| (i.source.as_str(), i.rule.as_str(), i.advice.as_str()))
            .collect();
        assert_eq!(
            seen,
            vec![
                (
                    "agent-runtime",
                    "oversized-output",
                    "The output was over the size threshold. Filter or narrow the call."
                ),
                (
                    "read-guard",
                    "indexed-read",
                    "Open the symbol with ax_node instead of reading the whole file."
                ),
                (
                    "agent-runtime",
                    "indexed-read",
                    "Open the symbol with ax_node instead of reading the whole file."
                ),
                (
                    "read-guard",
                    "known-symbol-search",
                    "Ask ax_explore for the symbol instead of searching the files."
                ),
            ]
        );
        let other = optimization_with(&[advice("x", "cached-result", 10, 0)], &[]);
        assert_eq!(other.items[0].rule, "exact-repeat");
        assert_eq!(
            other.items[0].advice,
            "The same call already ran. Reuse its result."
        );
        let unknown = optimization_with(&[advice("x", "some_tool", 10, 0)], &[]);
        assert_eq!(unknown.items[0].rule, "stored");
        assert_eq!(unknown.items[0].advice, "Use some_tool instead.");
    }

    #[test]
    fn the_text_says_not_measured_where_no_size_was_recorded() {
        let (rows, tools) = stored();
        let text = format_optimization(&optimization_with(&rows, &tools));
        assert!(
            text.contains("4. rg\n   use: ax_explore\n   Ask ax_explore for the symbol instead of searching the files.\n   1 call\n   size not measured\n"),
            "{text}"
        );
        assert!(
            text.contains("2. read\n   use: ax_node\n   Open the symbol with ax_node instead of reading the whole file.\n   2 calls\n   3,000 tokens\n   avoidable: 1,720 tokens (57%)\n"),
            "{text}"
        );
        assert!(!text.contains("\n   0 tokens"), "{text}");
        assert!(
            text.contains("Total estimated avoidable context:\n8,770 tokens"),
            "{text}"
        );
        assert!(text.ends_with("These figures are estimates."), "{text}");
    }

    fn extra(label: &str, avoidable: u64) -> OptimizationGroup {
        OptimizationGroup {
            label: label.into(),
            alternative: "a narrower call".into(),
            calls: 2,
            tokens: avoidable * 2,
            estimated_reduction_percent: 50.0,
            source: ax_usage::SOURCE_CALL_LOG.into(),
            rule: "large-answer".into(),
            advice: "Narrow it.".into(),
            avoidable_tokens: avoidable,
            measured: true,
        }
    }

    #[test]
    fn merged_advice_is_ordered_and_totalled_again() {
        let (rows, tools) = stored();
        let mut report = optimization_with(&rows, &tools);
        merge_advice(
            &mut report,
            vec![extra("ax_explore", 3_500), extra("ax_search", 10)],
        );
        let labels: Vec<&str> = report.items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(
            labels,
            vec!["bash", "ax_explore", "read", "ax_node", "ax_search", "rg"]
        );
        assert_eq!(report.total_estimated_avoidable_tokens, 8_770 + 3_510);
    }

    fn snapshot_of(
        rows: Vec<OptimizationRow>,
        tools: Vec<ToolEconomicsRecord>,
    ) -> PersistedSnapshot {
        PersistedSnapshot {
            sessions: Vec::new(),
            turns: Vec::new(),
            tools,
            models: Vec::new(),
            optimizations: rows,
        }
    }

    #[test]
    fn the_advice_report_joins_stored_and_call_log_advice() {
        let (rows, tools) = stored();
        let (text, json, error) = advice_report(
            &snapshot_of(rows, tools),
            Ok(vec![extra("ax_explore", 3_500)]),
        )
        .unwrap();
        assert_eq!(error, None);
        assert_eq!(
            json["total_estimated_avoidable_tokens"],
            serde_json::json!(12_270)
        );
        let items = json["items"].as_array().unwrap();
        assert_eq!(items.len(), 5);
        assert_eq!(
            items[1],
            serde_json::json!({
                "label": "ax_explore",
                "alternative": "a narrower call",
                "calls": 2,
                "tokens": 7_000,
                "estimated_reduction_percent": 50.0,
                "source": "call-log",
                "rule": "large-answer",
                "advice": "Narrow it.",
                "avoidable_tokens": 3_500,
                "measured": true
            })
        );
        assert!(
            text.contains("2. ax_explore\n   use: a narrower call\n   Narrow it."),
            "{text}"
        );
    }

    #[test]
    fn a_call_log_that_cannot_be_read_keeps_the_stored_advice_and_names_the_error() {
        let (rows, tools) = stored();
        let (text, json, error) =
            advice_report(&snapshot_of(rows, tools), Err("database is locked".into())).unwrap();
        assert_eq!(error.as_deref(), Some("database is locked"));
        assert_eq!(json["items"].as_array().unwrap().len(), 4);
        assert_eq!(
            json["total_estimated_avoidable_tokens"],
            serde_json::json!(8_770)
        );
        assert!(text.contains("1. bash"), "{text}");
    }

    #[test]
    fn no_advice_at_all_says_none() {
        let (text, json, error) =
            advice_report(&snapshot_of(Vec::new(), Vec::new()), Ok(Vec::new())).unwrap();
        assert_eq!(error, None);
        assert_eq!(json["items"], serde_json::json!([]));
        assert!(text.contains("(none)"), "{text}");
    }
}

//! Roll up recorded usage events with the catalog cost quote.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Datelike, Local, NaiveDate};

use crate::budget::{
    currency_label, display_amount, effective_reset, format_money, load_settings, project_budget,
    project_budget_since, BudgetSettings, BudgetSnapshot, Currency, DaySpend,
};
use crate::cost::{calculate, Cost, CostConfidence, CostUsage};
use crate::period::{resolve_period, UsagePeriod};
use crate::pricing::price_for_cost;
use crate::pricing::ModelPricing;
use crate::savings::{query_savings_summary, SavingsQuery};
use crate::store::open_pool;

#[derive(Debug, Clone, PartialEq)]
pub struct RecordedUsage {
    pub agent: String,
    pub session_id: String,
    pub turn_id: String,
    pub project: Option<String>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub cache_read_tokens: Option<i64>,
    pub cache_write_tokens: Option<i64>,
    pub created_at: i64,
}

#[derive(Debug, Clone)]
struct Quoted {
    recorded: RecordedUsage,
    cost: Cost,
}

#[derive(Debug, Clone, Default)]
pub struct TokenTotals {
    pub input: i64,
    pub output: i64,
    pub cache_read: i64,
    pub cache_write: i64,
    pub input_known: bool,
    pub output_known: bool,
    pub cache_read_known: bool,
    pub cache_write_known: bool,
}

#[derive(Debug, Clone)]
pub struct GroupSpend {
    pub label: String,
    pub usd: f64,
    pub unknown_events: i64,
}

#[derive(Debug, Clone)]
pub struct CostReport {
    pub events: i64,
    pub known_events: i64,
    pub unknown_events: i64,
    pub spend_usd: f64,
    pub tokens: TokenTotals,
    pub by_model: Vec<GroupSpend>,
    pub by_project: Vec<GroupSpend>,
    pub by_day: Vec<DaySpend>,
    pub cycle_costs_usd: Vec<f64>,
    pub cycle_rows: Vec<(String, f64)>,
    pub tokens_avoided: i64,
    pub savings_usd_est: f64,
    /// Whole-file counterfactual from `ax savings`. Zero when that summary was not attached.
    pub counterfactual_tokens: i64,
    /// Graph response tokens from `ax savings`.
    pub selected_context_tokens: i64,
    pub by_agent: Vec<GroupSpend>,
    /// True when models, agents, and spend were taken from imported sessions
    /// because this period has no quoted usage events.
    pub session_sourced: bool,
    /// Recorded session minutes for this period. Set only when the report is session-sourced.
    pub session_minutes: Option<u64>,
    /// Imported sessions with no priced usage event whose catalog spend was added to this report.
    pub sessions_merged: usize,
    /// Imported sessions left out because their priced usage events already count them.
    pub sessions_excluded: usize,
    /// `(agent, session_id)` of every usage event in the report.
    event_sessions: BTreeSet<(String, String)>,
    /// `(agent, session_id)` of every usage event with a catalog price.
    priced_sessions: BTreeSet<(String, String)>,
}

pub fn quote_recorded(row: &RecordedUsage, pricing: Option<ModelPricing>) -> Cost {
    let usage = CostUsage {
        provider: row.provider.clone(),
        model: row.model.clone(),
        input_tokens: row.input_tokens,
        output_tokens: row.output_tokens,
        cache_read_tokens: row.cache_read_tokens,
        cache_write_tokens: row.cache_write_tokens,
        timestamp_ms: Some(row.created_at),
        session_id: Some(row.session_id.clone()),
        turn_id: Some(row.turn_id.clone()),
        confidence: CostConfidence::Estimated,
    };
    calculate(&usage, pricing)
}

pub fn build_report(
    rows: &[RecordedUsage],
    price_of: impl Fn(Option<&str>) -> Option<ModelPricing>,
    tokens_avoided: i64,
    savings_usd_est: f64,
) -> CostReport {
    let quoted: Vec<Quoted> = rows
        .iter()
        .cloned()
        .map(|recorded| {
            let pricing = price_of(recorded.model.as_deref());
            let cost = quote_recorded(&recorded, pricing);
            Quoted { recorded, cost }
        })
        .collect();
    let mut tokens = TokenTotals::default();
    let mut by_model: BTreeMap<String, (f64, i64)> = BTreeMap::new();
    let mut by_agent: BTreeMap<String, (f64, i64)> = BTreeMap::new();
    let mut by_project: BTreeMap<String, (f64, i64)> = BTreeMap::new();
    let mut by_day: BTreeMap<NaiveDate, f64> = BTreeMap::new();
    let mut cycle_costs = Vec::new();
    let mut cycle_rows = Vec::new();
    let mut spend = 0.0;
    let mut known = 0i64;
    let mut unknown = 0i64;
    let mut event_sessions = BTreeSet::new();
    let mut priced_sessions = BTreeSet::new();
    for item in &quoted {
        add_tokens(&mut tokens, &item.recorded);
        let key = (
            item.recorded.agent.clone(),
            item.recorded.session_id.clone(),
        );
        if item.cost.total_confidence == CostConfidence::Estimated {
            priced_sessions.insert(key.clone());
        }
        event_sessions.insert(key);
        let label = item
            .recorded
            .model
            .clone()
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| "unknown".into());
        let agent = {
            let name = item.recorded.agent.trim();
            if name.is_empty() {
                "unknown".to_string()
            } else {
                name.to_string()
            }
        };
        let project = item
            .recorded
            .project
            .clone()
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| "(no project)".into());
        if item.cost.total_confidence == CostConfidence::Estimated {
            let usd = item.cost.total_usd.unwrap_or(0.0);
            spend += usd;
            known += 1;
            cycle_costs.push(usd);
            cycle_rows.push((label.clone(), usd));
            by_model.entry(label).or_default().0 += usd;
            by_agent.entry(agent).or_default().0 += usd;
            by_project.entry(project).or_default().0 += usd;
            if let Some(day) = local_day(item.recorded.created_at) {
                *by_day.entry(day).or_default() += usd;
            }
        } else {
            unknown += 1;
            by_model.entry(label).or_default().1 += 1;
            by_agent.entry(agent).or_default().1 += 1;
            by_project.entry(project).or_default().1 += 1;
        }
    }
    CostReport {
        events: quoted.len() as i64,
        known_events: known,
        unknown_events: unknown,
        spend_usd: spend,
        tokens,
        by_model: groups(by_model),
        by_project: groups(by_project),
        by_agent: groups(by_agent),
        by_day: by_day
            .into_iter()
            .map(|(date, usd)| DaySpend { date, usd })
            .collect(),
        cycle_costs_usd: cycle_costs,
        cycle_rows,
        tokens_avoided,
        savings_usd_est,
        counterfactual_tokens: 0,
        selected_context_tokens: 0,
        session_sourced: false,
        session_minutes: None,
        sessions_merged: 0,
        sessions_excluded: 0,
        event_sessions,
        priced_sessions,
    }
}

/// Add spend known only from imported agent sessions.
///
/// With no usage events at all, the report is filled from the session totals.
/// Otherwise the two sources are merged per session: a session whose usage events
/// carry a catalog price is already counted and is left out, and every other session
/// adds its catalog spend to the model, agent and day totals. Its token counts are added
/// only when it has no usage events at all, so tokens are never counted twice.
pub fn apply_session_cost(report: &mut CostReport, coverage: &crate::savings::SessionCostCoverage) {
    if report.events == 0 {
        fill_from_sessions(report, coverage);
    } else {
        merge_sessions(report, coverage);
    }
}

fn fill_from_sessions(report: &mut CostReport, coverage: &crate::savings::SessionCostCoverage) {
    if coverage.models.is_empty() && coverage.agents.is_empty() {
        return;
    }
    report.by_model = coverage
        .models
        .iter()
        .map(|row| GroupSpend {
            label: row.label.clone(),
            usd: row.usd,
            unknown_events: 0,
        })
        .collect();
    report.by_agent = coverage
        .agents
        .iter()
        .map(|row| GroupSpend {
            label: row.label.clone(),
            usd: row.usd,
            unknown_events: 0,
        })
        .collect();
    report.spend_usd = coverage.spend_usd;
    if coverage.input_known {
        report.tokens.input = coverage.input_tokens;
        report.tokens.input_known = true;
    }
    if coverage.output_known {
        report.tokens.output = coverage.output_tokens;
        report.tokens.output_known = true;
    }
    report.by_day = coverage
        .by_day
        .iter()
        .filter_map(|row| parse_iso_date(&row.day).map(|date| DaySpend { date, usd: row.usd }))
        .collect();
    report.session_minutes = Some(coverage.minutes);
    report.session_sourced = true;
    report.sessions_merged = coverage.sessions.len();
}

fn merge_sessions(report: &mut CostReport, coverage: &crate::savings::SessionCostCoverage) {
    let mut by_model = regroup(&report.by_model);
    let mut by_agent = regroup(&report.by_agent);
    let mut by_day: BTreeMap<NaiveDate, f64> =
        report.by_day.iter().map(|d| (d.date, d.usd)).collect();
    for session in &coverage.sessions {
        let key = (session.agent.clone(), session.session_id.clone());
        if report.priced_sessions.contains(&key) {
            report.sessions_excluded += 1;
            continue;
        }
        report.sessions_merged += 1;
        let agent = match session.agent.trim() {
            "" => "unknown".to_string(),
            name => name.to_string(),
        };
        by_model.entry(session.model.clone()).or_default().0 += session.usd;
        by_agent.entry(agent).or_default().0 += session.usd;
        report.spend_usd += session.usd;
        if let Some(date) = session.day.as_deref().and_then(parse_iso_date) {
            *by_day.entry(date).or_default() += session.usd;
        }
        if report.event_sessions.contains(&key) {
            continue;
        }
        if let Some(n) = session.input_tokens {
            report.tokens.input += n;
            report.tokens.input_known = true;
        }
        if let Some(n) = session.output_tokens {
            report.tokens.output += n;
            report.tokens.output_known = true;
        }
    }
    report.by_model = groups(by_model);
    report.by_agent = groups(by_agent);
    report.by_day = by_day
        .into_iter()
        .map(|(date, usd)| DaySpend { date, usd })
        .collect();
}

fn regroup(rows: &[GroupSpend]) -> BTreeMap<String, (f64, i64)> {
    rows.iter()
        .map(|row| (row.label.clone(), (row.usd, row.unknown_events)))
        .collect()
}

fn plural_sessions(n: usize) -> String {
    if n == 1 {
        "1 imported session".to_string()
    } else {
        format!("{n} imported sessions")
    }
}

fn parse_iso_date(value: &str) -> Option<NaiveDate> {
    let mut parts = value.split('-');
    let year: i32 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    NaiveDate::from_ymd_opt(year, month, day)
}

fn add_tokens(totals: &mut TokenTotals, row: &RecordedUsage) {
    if let Some(n) = row.input_tokens {
        totals.input += n.max(0);
        totals.input_known = true;
    }
    if let Some(n) = row.output_tokens {
        totals.output += n.max(0);
        totals.output_known = true;
    }
    if let Some(n) = row.cache_read_tokens {
        totals.cache_read += n.max(0);
        totals.cache_read_known = true;
    }
    if let Some(n) = row.cache_write_tokens {
        totals.cache_write += n.max(0);
        totals.cache_write_known = true;
    }
}

fn groups(map: BTreeMap<String, (f64, i64)>) -> Vec<GroupSpend> {
    let mut rows: Vec<GroupSpend> = map
        .into_iter()
        .map(|(label, (usd, unknown_events))| GroupSpend {
            label,
            usd,
            unknown_events,
        })
        .collect();
    rows.sort_by(|a, b| {
        b.usd
            .partial_cmp(&a.usd)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.label.cmp(&b.label))
    });
    rows
}

pub fn today_iso() -> String {
    Local::now().date_naive().format("%Y-%m-%d").to_string()
}

fn local_day(ms: i64) -> Option<NaiveDate> {
    if ms <= 0 {
        return None;
    }
    DateTime::from_timestamp_millis(ms).map(|utc| utc.with_timezone(&Local).date_naive())
}

const AX_BANNER: &str = "\
 █████╗ ██╗  ██╗\n\
██╔══██╗╚██╗██╔╝\n\
███████║ ╚███╔╝ \n\
██╔══██║ ██╔██╗ \n\
██║  ██║██╔╝ ██╗\n\
╚═╝  ╚═╝╚═╝  ╚═╝\n\
";

pub fn format_summary(
    report: &CostReport,
    snapshot: &BudgetSnapshot,
    settings: &BudgetSettings,
    period_label: &str,
) -> String {
    let mut out = String::new();
    out.push_str(AX_BANNER);
    out.push('\n');
    out.push_str(&banner_info(period_label, report, settings));
    out.push_str("\n\nAX COST SUMMARY\n\n");
    out.push_str(&format!("Period: {period_label}\n\n"));
    out.push_str(&format!(
        "Budget                 {}\n",
        money_opt(snapshot.monthly_budget_usd, settings)
    ));
    out.push_str(&format!(
        "Spent                  {}\n",
        format_money(report.spend_usd, settings)
    ));
    out.push_str(&format!(
        "Remaining              {}\n",
        money_opt(snapshot.remaining_budget_usd, settings)
    ));
    out.push_str(&format!(
        "Projected              {}\n",
        format_money(snapshot.projected_spend_usd, settings)
    ));
    let pct = snapshot
        .usage_percent
        .map(|p| format!("{p:.0}%"))
        .unwrap_or_else(|| "unknown".into());
    out.push_str(&format!("Budget usage           {pct}\n"));
    if let Some(at) = snapshot
        .reset_at_ms
        .and_then(DateTime::from_timestamp_millis)
    {
        out.push_str(&format!(
            "Budget counts since    {}\nNot counted            {}\n",
            at.with_timezone(&Local).format("%Y-%m-%d %H:%M"),
            format_money(snapshot.spend_before_reset_usd, settings)
        ));
    }
    out.push('\n');
    let today_usd = report
        .by_day
        .iter()
        .find(|day| day.date == snapshot.today)
        .map(|day| day.usd)
        .unwrap_or(0.0);
    out.push_str(&format!(
        "Today                  {}\n",
        format_money(today_usd, settings)
    ));
    out.push_str(&format!(
        "Recommended/day        {}\n",
        money_opt(snapshot.recommended_daily_usd, settings)
    ));
    out.push_str(&format!(
        "Currency               {}\n",
        currency_label(settings)
    ));
    if !snapshot.fx_known {
        out.push_str("FX                     unknown (set budget.usdPerEur)\n");
    }
    out.push_str(&format!(
        "\nKnown events           {}\n",
        report.known_events
    ));
    out.push_str(&format!(
        "Unknown events         {}\n",
        report.unknown_events
    ));
    out.push_str("\nProvider / model\n--------------------------------\n");
    if report.by_model.is_empty() {
        out.push_str("(no recorded usage)\n");
    }
    for row in &report.by_model {
        let amount = if row.unknown_events > 0 && row.usd == 0.0 {
            "unknown".to_string()
        } else {
            format_money(row.usd, settings)
        };
        out.push_str(&format!("{:<24} {amount}\n", row.label));
        if row.unknown_events > 0 && row.usd > 0.0 {
            out.push_str(&format!("  unknown events       {}\n", row.unknown_events));
        }
    }
    out.push_str("\nAgents\n--------------------------------\n");
    if report.by_agent.is_empty() {
        out.push_str("(no recorded usage)\n");
    }
    for row in &report.by_agent {
        let amount = if row.unknown_events > 0 && row.usd == 0.0 {
            "unknown".to_string()
        } else {
            format_money(row.usd, settings)
        };
        out.push_str(&format!("{:<24} {amount}\n", row.label));
    }
    if report.session_sourced {
        out.push_str(
            "Models, agents, input tokens, and spend come from imported agent sessions.\n",
        );
    } else {
        if report.sessions_merged > 0 {
            out.push_str(&format!(
                "Spend includes {} without usage events.\n",
                plural_sessions(report.sessions_merged)
            ));
        }
        if report.sessions_excluded > 0 {
            out.push_str(&format!(
                "Left out {} with usage events; those events count instead.\n",
                plural_sessions(report.sessions_excluded)
            ));
        }
    }
    let minutes = report.session_minutes;
    out.push_str("\nTokens\n--------------------------------\n");
    push_optional_metric(
        &mut out,
        "Input",
        known_count(report.tokens.input, report.tokens.input_known),
        minutes,
    );
    push_optional_metric(
        &mut out,
        "Output",
        known_count(report.tokens.output, report.tokens.output_known),
        minutes,
    );
    push_optional_metric(
        &mut out,
        "Cache read",
        known_count(report.tokens.cache_read, report.tokens.cache_read_known),
        minutes,
    );
    push_optional_metric(
        &mut out,
        "Cache write",
        known_count(report.tokens.cache_write, report.tokens.cache_write_known),
        minutes,
    );
    push_session_time(&mut out, minutes);
    let cache_read = if report.tokens.cache_read_known {
        Some(report.tokens.cache_read)
    } else {
        None
    };
    let efficiency = crate::context_plan::efficiency(
        report.counterfactual_tokens,
        report.selected_context_tokens,
        cache_read,
        report.tokens_avoided,
    );
    out.push_str("\nContext efficiency\n--------------------------------\n");
    push_metric(
        &mut out,
        "Raw context",
        &efficiency.raw_context_tokens.to_string(),
    );
    push_metric(
        &mut out,
        "Selected context",
        &efficiency.selected_context_tokens.to_string(),
    );
    push_optional_metric(
        &mut out,
        "Cache read",
        efficiency.cache_read_tokens.map(|n| n.to_string()),
        minutes,
    );
    push_optional_metric(
        &mut out,
        "New context",
        efficiency.new_context_tokens.map(|n| n.to_string()),
        minutes,
    );
    push_session_time(&mut out, minutes);
    let cycles = u64::try_from(report.known_events).unwrap_or(0);
    let cycle = crate::context_plan::cycle_efficiency(
        cycles,
        report.spend_usd,
        report.tokens.input_known.then_some(report.tokens.input),
        report.tokens.output_known.then_some(report.tokens.output),
        report
            .tokens
            .cache_read_known
            .then_some(report.tokens.cache_read),
        report.tokens_avoided,
    );
    out.push_str("\nCycle efficiency\n--------------------------------\n");
    push_metric(&mut out, "Known cycles", &cycles.to_string());
    push_optional_metric(
        &mut out,
        "Cost/cycle",
        cycle.cost_per_cycle_usd.map(|v| format_money(v, settings)),
        minutes,
    );
    push_optional_metric(
        &mut out,
        "Input/cycle",
        cycle.input_per_cycle.map(|n| n.to_string()),
        minutes,
    );
    push_optional_metric(
        &mut out,
        "Output/cycle",
        cycle.output_per_cycle.map(|n| n.to_string()),
        minutes,
    );
    push_optional_metric(
        &mut out,
        "Cache hit ratio",
        cycle.cache_hit_ratio.map(|r| format!("{:.0}%", r * 100.0)),
        minutes,
    );
    if let Some(mins) = minutes {
        push_metric(&mut out, "Time", &format!("{mins} min"));
        if mins > 0 {
            push_metric(
                &mut out,
                "Cost/min",
                &format_rate(report.spend_usd / mins as f64, settings),
            );
            if report.tokens.input_known {
                let per_min = i64::try_from(mins).unwrap_or(i64::MAX);
                push_metric(
                    &mut out,
                    "Input/min",
                    &(report.tokens.input / per_min).to_string(),
                );
            }
        }
    }
    out.push_str("Known cycles are quoted usage events. This is not a completed-task count.\n");
    out.push_str("\nAx savings\n--------------------------------\n");
    out.push_str(&format!(
        "Tokens avoided         {}\n",
        report.tokens_avoided
    ));
    out.push_str(&format!(
        "Estimated savings      ${:.2}\n",
        report.savings_usd_est
    ));
    out.push_str("\nEstimated savings use the reference model input rate from ax savings.\n");
    out.push_str(
        "Event spend is a catalog estimate. Unknown means a token count or a rate was missing.\n",
    );
    out.push_str("Ax does not block provider API calls.\n");
    out
}

fn money_opt(usd: Option<f64>, settings: &BudgetSettings) -> String {
    usd.map(|v| format_money(v, settings))
        .unwrap_or_else(|| "unknown".into())
}

fn banner_info(period_label: &str, report: &CostReport, settings: &BudgetSettings) -> String {
    let mut parts = vec![
        period_label.to_string(),
        format_money(report.spend_usd, settings),
    ];
    if let Some(model) = report.by_model.first() {
        parts.push(model.label.clone());
    }
    if let Some(mins) = report.session_minutes {
        parts.push(format!("{mins} min"));
    }
    parts.join("  ·  ")
}

fn format_rate(usd: f64, settings: &BudgetSettings) -> String {
    match display_amount(usd, settings) {
        Some(amount) if amount.abs() > 0.0 && amount.abs() < 0.005 => match settings.currency {
            Currency::Usd => format!("${amount:.4}"),
            Currency::Eur => format!("€{amount:.4}"),
        },
        _ => format_money(usd, settings),
    }
}

fn push_metric(out: &mut String, label: &str, value: &str) {
    out.push_str(&format!("{label:<23}{value}\n"));
}

fn known_count(n: i64, known: bool) -> Option<String> {
    known.then(|| n.to_string())
}

/// A missing count stays "unknown" until session minutes exist. Then the row is omitted
/// and the section shows `Time` instead.
fn push_optional_metric(
    out: &mut String,
    label: &str,
    value: Option<String>,
    minutes: Option<u64>,
) {
    match (value, minutes) {
        (Some(text), _) => push_metric(out, label, &text),
        (None, None) => push_metric(out, label, "unknown"),
        (None, Some(_)) => {}
    }
}

fn push_session_time(out: &mut String, minutes: Option<u64>) {
    if let Some(mins) = minutes {
        push_metric(out, "Time", &format!("{mins} min"));
    }
}

/// Paint the six-line AX banner when `color` is set. The rest of the report stays uncolored.
pub fn color_cost_banner(text: &str, color: bool) -> String {
    if !color {
        return text.to_string();
    }
    const BANNER_LINES: usize = 6;
    let mut out = String::from("\u{1b}[96m");
    let mut rest_started = false;
    for (index, line) in text.split_inclusive('\n').enumerate() {
        if index == BANNER_LINES {
            out.push_str("\u{1b}[0m");
            rest_started = true;
        }
        out.push_str(line);
    }
    if !rest_started {
        out.push_str("\u{1b}[0m");
    }
    out
}

/// The budget numbers of the month that starts on `month` (at `month_from_ms`),
/// from that month's usage events and imported sessions. With a reset in this
/// month, only spend from the reset on is compared with the budget; the rest is
/// reported as `spend_before_reset_usd`.
pub fn month_budget(
    settings: &BudgetSettings,
    month: NaiveDate,
    today: NaiveDate,
    month_from_ms: i64,
    rows: &[RecordedUsage],
    sessions: &crate::savings::SessionCostCoverage,
    price_of: impl Fn(Option<&str>) -> Option<ModelPricing> + Copy,
) -> BudgetSnapshot {
    let mut whole = build_report(rows, price_of, 0, 0.0);
    apply_session_cost(&mut whole, sessions);
    let all = project_budget(settings, month, today, &whole.by_day);
    let Some(reset) = effective_reset(settings.reset_at_ms, month_from_ms) else {
        return all;
    };
    let kept: Vec<RecordedUsage> = rows
        .iter()
        .filter(|row| row.created_at >= reset)
        .cloned()
        .collect();
    let mut counted = build_report(&kept, price_of, 0, 0.0);
    apply_session_cost(&mut counted, &sessions.since(reset));
    let mut snapshot =
        project_budget_since(settings, month, today, &counted.by_day, local_day(reset));
    snapshot.reset_at_ms = Some(reset);
    snapshot.spend_before_reset_usd = (all.current_spend_usd - snapshot.current_spend_usd).max(0.0);
    snapshot
}

pub async fn collect_report(
    query: &SavingsQuery,
    project: Option<&std::path::Path>,
) -> Result<(CostReport, BudgetSnapshot, BudgetSettings), String> {
    let settings = load_settings(project);
    let range = resolve_period(query.period, query.from.as_deref(), query.to.as_deref())?;
    let rows = load_events(range.from_ms, range.to_ms).await?;
    let summary = query_savings_summary(query).await?;
    let month_range = resolve_period(UsagePeriod::MonthToDate, None, None)?;
    let same_range = range.from_ms == month_range.from_ms && range.to_ms == month_range.to_ms;
    // Month to date (every preflight's budget check) reads its events once.
    let (other_month_rows, month_sessions) = if same_range {
        (None, summary.session_cost.clone())
    } else {
        let rows = load_events(month_range.from_ms, month_range.to_ms).await?;
        let sessions = query_savings_summary(&SavingsQuery {
            period: UsagePeriod::MonthToDate,
            from: None,
            to: None,
        })
        .await?
        .session_cost;
        (Some(rows), sessions)
    };
    let month_rows = other_month_rows.as_deref().unwrap_or(&rows);

    let prices = PriceMemo::default();
    let price_of = |model: Option<&str>| prices.price(model);
    let mut report = build_report(
        &rows,
        price_of,
        summary.tokens_saved_est,
        summary.cost_saved_usd_est,
    );
    report.counterfactual_tokens = summary.counterfactual_tokens_est;
    report.selected_context_tokens = summary.graph_response_tokens_est;
    apply_session_cost(&mut report, &summary.session_cost);
    let today = Local::now().date_naive();
    let month = NaiveDate::from_ymd_opt(today.year(), today.month(), 1).unwrap_or(today);
    let snapshot = month_budget(
        &settings,
        month,
        today,
        month_range.from_ms,
        month_rows,
        &month_sessions,
        price_of,
    );
    Ok((report, snapshot, settings))
}

/// [`price_for_cost`] once per model name. A lookup compares the name with
/// every catalog id (613 on a synced machine), and a month holds a thousand or
/// more events of a handful of models: pricing each event on its own made the
/// budget check, which runs in every preflight, cost about 0.2 s.
#[derive(Default)]
struct PriceMemo {
    seen: std::cell::RefCell<std::collections::HashMap<String, Option<ModelPricing>>>,
}

impl PriceMemo {
    fn price(&self, model: Option<&str>) -> Option<ModelPricing> {
        let name = model?;
        if let Some(hit) = self.seen.borrow().get(name) {
            return *hit;
        }
        let pricing = price_for_cost(name).map(|(pricing, _)| pricing);
        self.seen.borrow_mut().insert(name.to_string(), pricing);
        pricing
    }
}

/// A cost report as the `usage` block of `ax_cost`: model calls, tokens and
/// cost for the period `from`..`to`. Money is in the display currency, or in
/// USD when a euro display has no rate. A token count is `null` when no event
/// carried it.
pub fn month_usage_json(
    report: &CostReport,
    settings: &BudgetSettings,
    from: &str,
    to: &str,
) -> serde_json::Value {
    // A euro display without a rate cannot be computed, so the block stays in USD.
    let (currency, rate) = match display_amount(1.0, settings) {
        Some(per_usd) => (currency_label(settings), per_usd),
        None => ("USD", 1.0),
    };
    let known = |n: i64, known: bool| known.then_some(n);
    let tokens = &report.tokens;
    serde_json::json!({
        "period": "month_to_date",
        "from": from,
        "to": to,
        "events": report.events,
        "pricedEvents": report.known_events,
        "unpricedEvents": report.unknown_events,
        "sessionsMerged": report.sessions_merged,
        "currency": currency,
        "cost": report.spend_usd * rate,
        "costUsd": report.spend_usd,
        "tokens": {
            "input": known(tokens.input, tokens.input_known),
            "output": known(tokens.output, tokens.output_known),
            "cacheRead": known(tokens.cache_read, tokens.cache_read_known),
            "cacheWrite": known(tokens.cache_write, tokens.cache_write_known),
        },
        "models": report.by_model.iter().map(|row| serde_json::json!({
            "model": row.label,
            "cost": row.usd * rate,
            "unpricedEvents": row.unknown_events,
        })).collect::<Vec<_>>(),
        "agents": report.by_agent.iter().map(|row| serde_json::json!({
            "agent": row.label,
            "cost": row.usd * rate,
        })).collect::<Vec<_>>(),
    })
}

/// One line for a text report: the period's cost and model calls.
pub fn month_usage_line(usage: &serde_json::Value) -> String {
    let cost = usage
        .get("cost")
        .and_then(serde_json::Value::as_f64)
        .unwrap_or(0.0);
    let events = usage
        .get("events")
        .and_then(serde_json::Value::as_i64)
        .unwrap_or(0);
    let sign = match usage.get("currency").and_then(serde_json::Value::as_str) {
        Some("EUR") => "€",
        _ => "$",
    };
    let calls = if events == 1 {
        "model call"
    } else {
        "model calls"
    };
    format!("Month to date: {sign}{cost:.2}, {events} {calls}")
}

/// Month-to-date model use on this machine, for `ax_cost`.
pub async fn month_usage(project: Option<&std::path::Path>) -> Result<serde_json::Value, String> {
    let query = SavingsQuery {
        period: UsagePeriod::MonthToDate,
        from: None,
        to: None,
    };
    let (report, _, settings) = collect_report(&query, project).await?;
    let range = resolve_period(UsagePeriod::MonthToDate, None, None)?;
    Ok(month_usage_json(
        &report,
        &settings,
        &range.from_date,
        &range.to_date,
    ))
}

pub async fn budget_check(project: Option<&std::path::Path>) -> Result<(String, String), String> {
    let (decision, text, _, _) = budget_status(project).await?;
    Ok((decision, text))
}

/// The month-to-date budget decision, its banner text, and the numbers behind them.
pub async fn budget_status(
    project: Option<&std::path::Path>,
) -> Result<(String, String, BudgetSnapshot, BudgetSettings), String> {
    let query = SavingsQuery {
        period: UsagePeriod::MonthToDate,
        from: None,
        to: None,
    };
    let (_, snapshot, settings) = collect_report(&query, project).await?;
    let decision = match snapshot.decision {
        crate::budget::BudgetDecision::Allow => "allow",
        crate::budget::BudgetDecision::Warn => "warn",
        crate::budget::BudgetDecision::Deny => "deny",
    };
    let text = crate::budget::banner(&snapshot, &settings).unwrap_or_else(|| {
        "AX BUDGET\n\nWithin the configured budget.\n\nAx does not block a provider API call."
            .into()
    });
    Ok((decision.to_string(), text, snapshot, settings))
}

pub async fn load_events(from_ms: i64, to_ms: i64) -> Result<Vec<RecordedUsage>, String> {
    let pool = open_pool().await.map_err(|e| e.to_string())?;
    type UsageEventRow = (
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        i64,
    );
    let rows: Vec<UsageEventRow> = sqlx::query_as(
        "SELECT agent, session_id, turn_id, project, provider, model,
                input_tokens, output_tokens, cache_read_tokens, cache_write_tokens, created_at
         FROM agent_usage_event
         WHERE created_at >= ? AND created_at <= ?",
    )
    .bind(from_ms)
    .bind(to_ms)
    .fetch_all(&pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(
            |(
                agent,
                session_id,
                turn_id,
                project,
                provider,
                model,
                input_tokens,
                output_tokens,
                cache_read_tokens,
                cache_write_tokens,
                created_at,
            )| {
                RecordedUsage {
                    agent,
                    session_id,
                    turn_id,
                    project,
                    provider,
                    model,
                    input_tokens,
                    output_tokens,
                    cache_read_tokens,
                    cache_write_tokens,
                    created_at,
                }
            },
        )
        .collect())
}

#[cfg(test)]
mod database_tests {
    use super::*;
    use crate::store::UsageDbEnv;

    async fn event(pool: &sqlx::SqlitePool, turn: &str, input: i64, at: i64) {
        sqlx::query(
            "INSERT INTO agent_usage_event (agent, session_id, turn_id, model, input_tokens, output_tokens, confidence, created_at)
             VALUES ('claude', 's', ?, 'a-model-no-catalog-prices', ?, 5, 'estimated', ?)",
        )
        .bind(turn)
        .bind(input)
        .bind(at)
        .execute(pool)
        .await
        .unwrap();
    }

    fn project(budget: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("ax.json"),
            format!(r#"{{"budget":{budget}}}"#),
        )
        .unwrap();
        dir
    }

    #[tokio::test]
    async fn month_usage_counts_the_recorded_events_and_a_reset_does_not_change_it() {
        let _env = UsageDbEnv::new().await;
        let pool = open_pool().await.unwrap();
        let now = Local::now().timestamp_millis();
        event(&pool, "t1", 100, now).await;
        event(&pool, "t2", 40, now).await;

        let plain = project(r#"{"enabled":true,"monthly":100}"#);
        let usage = month_usage(Some(plain.path())).await.unwrap();
        assert_eq!(usage["period"], "month_to_date");
        assert_eq!(usage["events"], 2);
        assert_eq!(usage["unpricedEvents"], 2);
        assert_eq!(usage["pricedEvents"], 0);
        assert_eq!(usage["tokens"]["input"], 140);
        assert_eq!(usage["tokens"]["output"], 10);
        assert_eq!(usage["tokens"]["cacheRead"], serde_json::Value::Null);
        assert_eq!(usage["from"].as_str().unwrap().len(), 10);
        assert_eq!(usage["to"], today_iso());

        let reset = project(&format!(
            r#"{{"enabled":true,"monthly":100,"resetAt":{now}}}"#
        ));
        assert_eq!(month_usage(Some(reset.path())).await.unwrap(), usage);
        let (_, _, snapshot, settings) = budget_status(Some(reset.path())).await.unwrap();
        assert_eq!(settings.reset_at_ms, Some(now));
        assert_eq!(snapshot.reset_at_ms, Some(now));
        let (_, _, snapshot, _) = budget_status(Some(plain.path())).await.unwrap();
        assert_eq!(snapshot.reset_at_ms, None);
    }
}

#[cfg(test)]
mod usage_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_price_memo_answers_like_the_catalog_once_per_model() {
        let memo = PriceMemo::default();
        assert_eq!(memo.price(None), None);
        for model in ["claude-opus-5-5", "claude-opus-5-5", "no-such-model-xyz"] {
            assert_eq!(
                memo.price(Some(model)),
                price_for_cost(model).map(|(pricing, _)| pricing)
            );
        }
        assert_eq!(memo.seen.borrow().len(), 2, "one lookup per distinct model");
    }

    fn priced(model: Option<&str>) -> Option<ModelPricing> {
        (model == Some("big") || model == Some("small")).then_some(ModelPricing {
            input_per_mtok: 2.0,
            output_per_mtok: 10.0,
            cache_read_per_mtok: Some(0.5),
            cache_write_per_mtok: Some(4.0),
        })
    }

    fn call(model: &str, input: i64, output: i64, cache_read: Option<i64>) -> RecordedUsage {
        RecordedUsage {
            agent: "claude".into(),
            session_id: "s".into(),
            turn_id: "t".into(),
            project: None,
            provider: None,
            model: Some(model.into()),
            input_tokens: Some(input),
            output_tokens: Some(output),
            cache_read_tokens: cache_read,
            cache_write_tokens: None,
            created_at: 1_795_000_000_000,
        }
    }

    fn report() -> CostReport {
        build_report(
            &[
                call("big", 1_000_000, 100_000, Some(2_000_000)), // 2 + 1 + 1 = $4, cache write unknown
                call("small", 500_000, 0, Some(0)),
                call("mystery", 7, 3, Some(1)),
            ],
            priced,
            0,
            0.0,
        )
    }

    #[test]
    fn usage_reports_calls_tokens_and_cost_per_model() {
        // A missing cache-write count makes an event unpriced, so give them one.
        let rows: Vec<RecordedUsage> = [
            call("big", 1_000_000, 100_000, Some(2_000_000)),
            call("small", 500_000, 0, Some(0)),
            call("mystery", 7, 3, Some(1)),
        ]
        .into_iter()
        .map(|mut row| {
            row.cache_write_tokens = Some(0);
            row
        })
        .collect();
        let report = build_report(&rows, priced, 0, 0.0);
        let usage = month_usage_json(
            &report,
            &BudgetSettings::default(),
            "2026-11-01",
            "2026-11-29",
        );
        assert_eq!(
            usage,
            json!({
                "period": "month_to_date",
                "from": "2026-11-01",
                "to": "2026-11-29",
                "events": 3,
                "pricedEvents": 2,
                "unpricedEvents": 1,
                "sessionsMerged": 0,
                "currency": "USD",
                "cost": 5.0,
                "costUsd": 5.0,
                "tokens": {"input": 1_500_007, "output": 100_003, "cacheRead": 2_000_001, "cacheWrite": 0},
                "models": [
                    {"model": "big", "cost": 4.0, "unpricedEvents": 0},
                    {"model": "small", "cost": 1.0, "unpricedEvents": 0},
                    {"model": "mystery", "cost": 0.0, "unpricedEvents": 1}
                ],
                "agents": [{"agent": "claude", "cost": 5.0}]
            })
        );
    }

    #[test]
    fn a_token_class_no_event_carried_is_null() {
        let usage = month_usage_json(&report(), &BudgetSettings::default(), "a", "b");
        assert_eq!(usage["tokens"]["cacheWrite"], serde_json::Value::Null);
        assert_eq!(usage["tokens"]["cacheRead"], json!(2_000_001));
        let empty = month_usage_json(
            &build_report(&[], priced, 0, 0.0),
            &BudgetSettings::default(),
            "a",
            "b",
        );
        assert_eq!(
            empty["tokens"],
            json!({"input": null, "output": null, "cacheRead": null, "cacheWrite": null})
        );
        assert_eq!(empty["events"], json!(0));
        assert_eq!(empty["cost"], json!(0.0));
        assert_eq!(empty["models"], json!([]));
    }

    fn euro(rate: Option<f64>) -> BudgetSettings {
        BudgetSettings {
            currency: Currency::Eur,
            usd_per_eur: rate,
            ..BudgetSettings::default()
        }
    }

    fn whole_rows() -> CostReport {
        let mut row = call("big", 1_000_000, 0, Some(0));
        row.cache_write_tokens = Some(0);
        build_report(&[row], priced, 0, 0.0) // $2
    }

    #[test]
    fn cost_is_shown_in_euro_only_with_a_rate() {
        let with_rate = month_usage_json(&whole_rows(), &euro(Some(1.25)), "a", "b");
        assert_eq!(with_rate["currency"], json!("EUR"));
        assert_eq!(with_rate["cost"], json!(1.6));
        assert_eq!(with_rate["costUsd"], json!(2.0));
        assert_eq!(with_rate["models"][0]["cost"], json!(1.6));
        assert_eq!(with_rate["agents"][0]["cost"], json!(1.6));

        let without = month_usage_json(&whole_rows(), &euro(None), "a", "b");
        assert_eq!(without["currency"], json!("USD"));
        assert_eq!(without["cost"], json!(2.0));
        assert_eq!(without["models"][0]["cost"], json!(2.0));
    }

    #[test]
    fn imported_sessions_are_counted_in_the_usage() {
        let mut report = build_report(&[], priced, 0, 0.0);
        let coverage = crate::savings::SessionCostCoverage {
            sessions: vec![crate::savings::SessionCostEntry {
                agent: "cursor".into(),
                session_id: "x".into(),
                model: "big".into(),
                usd: 3.0,
                day: Some("2026-11-05".into()),
                input_tokens: Some(40),
                output_tokens: None,
                started_at: Some(1),
            }],
            ..Default::default()
        }
        .since(0);
        apply_session_cost(&mut report, &coverage);
        let usage = month_usage_json(&report, &BudgetSettings::default(), "a", "b");
        assert_eq!(usage["events"], json!(0));
        assert_eq!(usage["sessionsMerged"], json!(1));
        assert_eq!(usage["cost"], json!(3.0));
        assert_eq!(usage["tokens"]["input"], json!(40));
        assert_eq!(usage["tokens"]["output"], serde_json::Value::Null);
        assert_eq!(
            usage["models"],
            json!([{"model": "big", "cost": 3.0, "unpricedEvents": 0}])
        );
        assert_eq!(usage["agents"], json!([{"agent": "cursor", "cost": 3.0}]));
    }

    #[test]
    fn the_text_line_gives_cost_and_calls() {
        let usage = month_usage_json(&whole_rows(), &euro(Some(1.25)), "a", "b");
        assert_eq!(
            month_usage_line(&usage),
            "Month to date: €1.60, 1 model call"
        );
        let dollars = json!({"currency": "USD", "cost": 1234.5, "events": 11022});
        assert_eq!(
            month_usage_line(&dollars),
            "Month to date: $1234.50, 11022 model calls"
        );
        assert_eq!(
            month_usage_line(&json!({})),
            "Month to date: $0.00, 0 model calls"
        );
    }
}

#[cfg(test)]
mod reset_tests {
    use super::*;
    use crate::budget::{banner, BudgetDecision};
    use crate::savings::{SessionCostCoverage, SessionCostEntry};
    use chrono::TimeZone;

    /// Noon local time on a day of November 2026, in Unix milliseconds.
    fn noon(day: u32) -> i64 {
        Local
            .with_ymd_and_hms(2026, 11, day, 12, 0, 0)
            .unwrap()
            .timestamp_millis()
    }

    fn date(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 11, day).unwrap()
    }

    /// One dollar per million input tokens.
    fn dollar(_: Option<&str>) -> Option<ModelPricing> {
        Some(ModelPricing {
            input_per_mtok: 1.0,
            output_per_mtok: 0.0,
            cache_read_per_mtok: Some(0.0),
            cache_write_per_mtok: Some(0.0),
        })
    }

    fn event(session: &str, at: i64, usd: i64) -> RecordedUsage {
        RecordedUsage {
            agent: "claude".into(),
            session_id: session.into(),
            turn_id: at.to_string(),
            project: None,
            provider: None,
            model: Some("m".into()),
            input_tokens: Some(usd * 1_000_000),
            output_tokens: Some(0),
            cache_read_tokens: Some(0),
            cache_write_tokens: Some(0),
            created_at: at,
        }
    }

    fn session(id: &str, started_at: i64, usd: f64) -> SessionCostEntry {
        SessionCostEntry {
            agent: "cursor".into(),
            session_id: id.into(),
            model: "m".into(),
            usd,
            day: DateTime::from_timestamp_millis(started_at)
                .map(|t| t.with_timezone(&Local).format("%Y-%m-%d").to_string()),
            input_tokens: Some(7),
            output_tokens: Some(3),
            started_at: Some(started_at),
        }
    }

    fn coverage(sessions: Vec<SessionCostEntry>) -> SessionCostCoverage {
        // Only `sessions` is read once the report has usage events; `since` rebuilds the totals.
        SessionCostCoverage {
            sessions,
            ..SessionCostCoverage::default()
        }
        .since(0)
    }

    fn budget(monthly: f64, reset_at_ms: Option<i64>) -> BudgetSettings {
        BudgetSettings {
            enabled: true,
            monthly,
            reset_at_ms,
            ..BudgetSettings::default()
        }
    }

    fn events() -> Vec<RecordedUsage> {
        vec![event("a", noon(10), 10), event("a", noon(20), 4)]
    }

    fn snapshot(settings: &BudgetSettings, sessions: &SessionCostCoverage) -> BudgetSnapshot {
        month_budget(
            settings,
            date(1),
            date(20),
            noon(1) - 43_200_000,
            &events(),
            sessions,
            dollar,
        )
    }

    #[test]
    fn without_a_reset_the_whole_month_counts() {
        let snap = snapshot(&budget(100.0, None), &SessionCostCoverage::default());
        assert_eq!(snap.current_spend_usd, 14.0);
        assert_eq!(snap.spend_before_reset_usd, 0.0);
        assert_eq!(snap.reset_at_ms, None);
        let percent = snap.usage_percent.unwrap();
        assert!((percent - 14.0).abs() < 1e-9, "{percent}");
    }

    #[test]
    fn spend_before_the_reset_is_not_compared_with_the_budget() {
        let reset = noon(15);
        let snap = snapshot(&budget(100.0, Some(reset)), &SessionCostCoverage::default());
        assert_eq!(snap.current_spend_usd, 4.0);
        assert_eq!(snap.spend_before_reset_usd, 10.0);
        assert_eq!(snap.reset_at_ms, Some(reset));
        assert_eq!(snap.usage_percent, Some(4.0));
        assert_eq!(snap.remaining_budget_usd, Some(96.0));
    }

    #[test]
    fn an_event_at_the_reset_moment_counts() {
        let snap = snapshot(
            &budget(100.0, Some(noon(20))),
            &SessionCostCoverage::default(),
        );
        assert_eq!(snap.current_spend_usd, 4.0);
        let snap = snapshot(
            &budget(100.0, Some(noon(20) + 1)),
            &SessionCostCoverage::default(),
        );
        assert_eq!(snap.current_spend_usd, 0.0);
        assert_eq!(snap.spend_before_reset_usd, 14.0);
    }

    #[test]
    fn the_decision_and_the_banner_follow_the_counted_spend() {
        let whole = snapshot(&budget(5.0, None), &SessionCostCoverage::default());
        assert_eq!(whole.decision, BudgetDecision::Deny);
        assert!(banner(&whole, &budget(5.0, None))
            .unwrap()
            .contains("280% of monthly budget"));

        let settings = budget(5.0, Some(noon(15)));
        let reset = snapshot(&settings, &SessionCostCoverage::default());
        assert_eq!(reset.decision, BudgetDecision::Warn);
        let text = banner(&reset, &settings).unwrap();
        assert!(text.contains("80% of monthly budget"), "{text}");
    }

    #[test]
    fn an_imported_session_counts_only_when_it_started_at_or_after_the_reset() {
        let reset = noon(15);
        let sessions = coverage(vec![
            session("before", noon(12), 2.0),
            session("at", reset, 0.5),
            session("after", noon(18), 1.0),
        ]);
        let whole = snapshot(&budget(100.0, None), &sessions);
        assert_eq!(whole.current_spend_usd, 17.5);
        let snap = snapshot(&budget(100.0, Some(reset)), &sessions);
        assert_eq!(snap.current_spend_usd, 5.5);
        assert_eq!(snap.spend_before_reset_usd, 12.0);
    }

    #[test]
    fn a_session_with_priced_events_after_the_reset_is_counted_once_by_its_events() {
        // Session "a" has the priced events; its session row must not add to them.
        let sessions = coverage(vec![session("a", noon(18), 50.0)]);
        let mut entry = sessions.sessions[0].clone();
        entry.agent = "claude".into();
        let sessions = coverage(vec![entry]);
        let snap = snapshot(&budget(100.0, Some(noon(15))), &sessions);
        assert_eq!(snap.current_spend_usd, 4.0);
    }

    #[test]
    fn a_reset_from_before_this_month_is_ignored() {
        let month_from = noon(1) - 43_200_000;
        let old = budget(100.0, Some(month_from - 1));
        let snap = snapshot(&old, &SessionCostCoverage::default());
        assert_eq!(
            snap,
            snapshot(&budget(100.0, None), &SessionCostCoverage::default())
        );
        assert_eq!(snap.reset_at_ms, None);
    }

    #[test]
    fn the_projection_counts_working_days_from_the_reset_day() {
        // Reset on Thursday 19th at noon; $4 on Friday 20th. 6 working days remain.
        let snap = snapshot(
            &budget(100.0, Some(noon(19))),
            &SessionCostCoverage::default(),
        );
        // Run rate 4 + 4/2 * 6 = 16; trailing 4 + (4/2) * 6 = 16.
        assert!(
            (snap.projected_spend_usd - 16.0).abs() < 1e-9,
            "{}",
            snap.projected_spend_usd
        );
    }

    #[test]
    fn the_cost_summary_says_since_when_the_budget_counts() {
        let settings = budget(100.0, Some(noon(15)));
        let report = build_report(&events(), dollar, 0, 0.0);
        let text = format_summary(
            &report,
            &snapshot(&settings, &SessionCostCoverage::default()),
            &settings,
            "Month to date",
        );
        // The total stays the whole month; the budget lines count from the reset.
        assert!(text.contains("Spent                  $14.00\n"), "{text}");
        assert!(text.contains("Remaining              $96.00\n"), "{text}");
        assert!(text.contains("Budget usage           4%\n"), "{text}");
        assert!(
            text.contains(
                "Budget counts since    2026-11-15 12:00\nNot counted            $10.00\n"
            ),
            "{text}"
        );

        let plain = budget(100.0, None);
        let text = format_summary(
            &report,
            &snapshot(&plain, &SessionCostCoverage::default()),
            &plain,
            "Month to date",
        );
        assert!(!text.contains("Budget counts since"), "{text}");
        assert!(!text.contains("Not counted"), "{text}");
        assert!(text.contains("Budget usage           14%\n"), "{text}");
    }

    #[test]
    fn since_keeps_later_sessions_and_rebuilds_the_totals() {
        let all = coverage(vec![
            session("old", noon(3), 2.0),
            session("new", noon(9), 1.5),
        ]);
        assert_eq!(all.spend_usd, 3.5);
        let later = all.since(noon(9));
        assert_eq!(later.sessions.len(), 1);
        assert_eq!(later.sessions[0].session_id, "new");
        assert_eq!(later.spend_usd, 1.5);
        assert_eq!(later.models.len(), 1);
        assert_eq!(
            (later.models[0].label.as_str(), later.models[0].usd),
            ("m", 1.5)
        );
        assert_eq!(
            (later.agents[0].label.as_str(), later.agents[0].usd),
            ("cursor", 1.5)
        );
        assert_eq!(later.by_day.len(), 1);
        assert_eq!(
            (later.by_day[0].day.as_str(), later.by_day[0].usd),
            ("2026-11-09", 1.5)
        );
        assert_eq!((later.input_tokens, later.input_known), (7, true));
        assert_eq!((later.output_tokens, later.output_known), (3, true));
        assert_eq!(later.minutes, 0);
    }

    #[test]
    fn since_leaves_out_a_session_without_a_start_time() {
        let mut entry = session("x", noon(9), 1.0);
        entry.started_at = None;
        let cov = SessionCostCoverage {
            sessions: vec![entry],
            ..SessionCostCoverage::default()
        };
        let later = cov.since(0);
        assert!(later.sessions.is_empty());
        assert_eq!(later.spend_usd, 0.0);
        assert!(!later.input_known && !later.output_known);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pricing::ModelPricing;

    fn row(model: &str, input: Option<i64>, cache_read: Option<i64>) -> RecordedUsage {
        RecordedUsage {
            agent: "claude".into(),
            session_id: "s".into(),
            turn_id: "1".into(),
            project: Some("ax".into()),
            provider: Some("anthropic".into()),
            model: Some(model.into()),
            input_tokens: input,
            output_tokens: Some(0),
            cache_read_tokens: cache_read,
            cache_write_tokens: Some(0),
            created_at: 1_759_000_000_000,
        }
    }

    fn price(model: Option<&str>) -> Option<ModelPricing> {
        match model {
            Some("known") => Some(ModelPricing {
                input_per_mtok: 3.0,
                output_per_mtok: 15.0,
                cache_read_per_mtok: Some(0.3),
                cache_write_per_mtok: Some(3.75),
            }),
            _ => None,
        }
    }

    #[test]
    fn known_and_unknown_events_stay_separate() {
        let report = build_report(
            &[
                row("known", Some(1_000_000), Some(0)),
                row("missing", Some(1_000_000), Some(0)),
            ],
            price,
            10,
            0.03,
        );
        assert_eq!(report.known_events, 1);
        assert_eq!(report.unknown_events, 1);
        assert!((report.spend_usd - 3.0).abs() < 1e-9);
        assert_eq!(report.cycle_costs_usd.len(), 1);
        let text = format_summary(
            &report,
            &project_budget(
                &BudgetSettings::default(),
                chrono::NaiveDate::from_ymd_opt(2026, 11, 1).unwrap(),
                chrono::NaiveDate::from_ymd_opt(2026, 11, 1).unwrap(),
                &report.by_day,
            ),
            &BudgetSettings::default(),
            "November 2026",
        );
        assert!(text.contains("AX COST SUMMARY"));
        assert!(text.contains("unknown"));
        assert!(text.contains("Tokens avoided"));
    }

    fn coverage_fixture() -> crate::savings::SessionCostCoverage {
        crate::savings::SessionCostCoverage {
            models: vec![
                crate::savings::SessionGroupSpend {
                    label: "grok-4.7".into(),
                    usd: 1.25,
                },
                crate::savings::SessionGroupSpend {
                    label: "claude-opus-5-5".into(),
                    usd: 0.5,
                },
            ],
            agents: vec![crate::savings::SessionGroupSpend {
                label: "cursor".into(),
                usd: 1.75,
            }],
            input_tokens: 140,
            input_known: true,
            output_tokens: 0,
            output_known: false,
            spend_usd: 1.75,
            by_day: vec![crate::savings::SessionDaySpend {
                day: "2026-10-05".into(),
                usd: 1.75,
            }],
            minutes: 46,
            sessions: vec![
                session_entry("cursor", "c1", "grok-4.7", 1.25, Some(100)),
                session_entry("cursor", "c2", "claude-opus-5-5", 0.5, Some(40)),
            ],
        }
    }

    fn session_entry(
        agent: &str,
        session_id: &str,
        model: &str,
        usd: f64,
        input: Option<i64>,
    ) -> crate::savings::SessionCostEntry {
        crate::savings::SessionCostEntry {
            agent: agent.into(),
            session_id: session_id.into(),
            model: model.into(),
            usd,
            day: Some("2026-10-05".into()),
            input_tokens: input,
            output_tokens: None,
            started_at: None,
        }
    }

    fn day(report: &CostReport, iso: &str) -> f64 {
        let date = parse_iso_date(iso).unwrap();
        report
            .by_day
            .iter()
            .filter(|d| d.date == date)
            .map(|d| d.usd)
            .sum()
    }

    #[test]
    fn imported_sessions_fill_empty_cost_report() {
        let mut report = build_report(&[], price, 0, 0.0);
        apply_session_cost(&mut report, &coverage_fixture());
        assert_eq!(report.events, 0);
        assert_eq!(report.known_events, 0);
        assert!(report.session_sourced);
        assert!((report.spend_usd - 1.75).abs() < 1e-9);
        assert_eq!(report.tokens.input, 140);
        assert!(report.tokens.input_known);
        assert!(!report.tokens.output_known);
        assert!(!report.tokens.cache_read_known);
        assert!(!report.tokens.cache_write_known);
        let labels: Vec<&str> = report.by_model.iter().map(|m| m.label.as_str()).collect();
        assert!(labels.contains(&"grok-4.7"), "{labels:?}");
        assert_eq!(report.by_agent.len(), 1);
        assert_eq!(report.by_agent[0].label, "cursor");
        assert_eq!(
            report.by_day[0].date,
            chrono::NaiveDate::from_ymd_opt(2026, 10, 5).unwrap()
        );
        let text = format_summary(
            &report,
            &project_budget(
                &BudgetSettings::default(),
                chrono::NaiveDate::from_ymd_opt(2026, 10, 1).unwrap(),
                chrono::NaiveDate::from_ymd_opt(2026, 10, 5).unwrap(),
                &report.by_day,
            ),
            &BudgetSettings::default(),
            "October 2026",
        );
        assert!(text.contains("grok-4.7"), "{text}");
        assert!(text.contains("\nAgents\n"), "{text}");
        assert!(text.contains("cursor"), "{text}");
        assert!(text.contains("imported agent sessions"), "{text}");
    }

    #[test]
    fn session_report_leads_with_ax_banner_and_minutes() {
        let mut report = build_report(&[], price, 0, 0.0);
        apply_session_cost(&mut report, &coverage_fixture());
        let text = format_summary(
            &report,
            &project_budget(
                &BudgetSettings::default(),
                chrono::NaiveDate::from_ymd_opt(2026, 10, 1).unwrap(),
                chrono::NaiveDate::from_ymd_opt(2026, 10, 5).unwrap(),
                &report.by_day,
            ),
            &BudgetSettings::default(),
            "Today",
        );
        assert!(text.contains("█████"), "{text}");
        assert!(text.starts_with("█████╗"), "{text}");
        assert!(text.contains("46 min"), "{text}");
        assert!(text.contains("Cost/min"), "{text}");
        assert!(text.contains("Input/min"), "{text}");
        let body = text
            .split("\nTokens\n")
            .nth(1)
            .unwrap()
            .split("\nAx savings\n")
            .next()
            .unwrap();
        assert!(!body.to_ascii_lowercase().contains("unknown"), "{body}");
        assert!(!body.contains("Output"), "{body}");
    }

    #[test]
    fn color_cost_banner_paints_only_the_six_art_lines() {
        let plain = "█████╗\n2\n3\n4\n5\n6\n\nToday\n";
        assert_eq!(color_cost_banner(plain, false), plain);
        let colored = color_cost_banner(plain, true);
        assert!(colored.starts_with("\u{1b}[96m█████╗\n"), "{colored}");
        assert!(colored.contains("6\n\u{1b}[0m\nToday\n"), "{colored}");
        assert!(!colored.contains("\u{1b}[96m\nToday"), "{colored}");
    }

    #[test]
    fn tiny_cost_per_minute_keeps_four_decimals() {
        let mut report = build_report(&[], price, 0, 0.0);
        let mut coverage = coverage_fixture();
        coverage.spend_usd = 0.5;
        coverage.minutes = 201;
        apply_session_cost(&mut report, &coverage);
        let text = format_summary(
            &report,
            &project_budget(
                &BudgetSettings::default(),
                chrono::NaiveDate::from_ymd_opt(2026, 10, 1).unwrap(),
                chrono::NaiveDate::from_ymd_opt(2026, 10, 5).unwrap(),
                &report.by_day,
            ),
            &BudgetSettings::default(),
            "Today",
        );
        assert!(
            text.lines()
                .any(|line| line.starts_with("Cost/min") && line.contains("$0.0025")),
            "{text}"
        );
    }

    #[test]
    fn sessions_without_usage_events_add_to_event_spend() {
        let mut report = build_report(&[row("known", Some(1_000_000), Some(0))], price, 0, 0.0);
        let event_spend = report.spend_usd;
        apply_session_cost(&mut report, &coverage_fixture());
        assert!((report.spend_usd - (event_spend + 1.75)).abs() < 1e-9);
        assert!(!report.session_sourced);
        assert_eq!(report.sessions_merged, 2);
        assert_eq!(report.sessions_excluded, 0);
        assert!(report.by_agent.iter().any(|row| row.label == "claude"));
        assert!(report
            .by_agent
            .iter()
            .any(|row| row.label == "cursor" && (row.usd - 1.75).abs() < 1e-9));
        assert!(report.by_model.iter().any(|m| m.label == "known"));
        assert!(report.by_model.iter().any(|m| m.label == "grok-4.7"));
        assert!((day(&report, "2026-10-05") - 1.75).abs() < 1e-9);
        assert_eq!(report.tokens.input, 1_000_000 + 140);
    }

    #[test]
    fn one_cheap_event_does_not_hide_imported_spend_from_the_budget() {
        let mut cheap = row("known", Some(10_000), Some(0));
        cheap.session_id = "claude-run".into();
        let mut report = build_report(&[cheap], price, 0, 0.0);
        let mut coverage = coverage_fixture();
        coverage.sessions = vec![session_entry("cursor", "c1", "grok-4.7", 55.0, Some(1))];
        coverage.spend_usd = 55.0;
        apply_session_cost(&mut report, &coverage);
        let total: f64 = report.by_day.iter().map(|d| d.usd).sum();
        assert!(total > 55.0, "{total}");
        let settings = BudgetSettings {
            enabled: true,
            monthly: 60.0,
            ..BudgetSettings::default()
        };
        let snapshot = project_budget(
            &settings,
            chrono::NaiveDate::from_ymd_opt(2026, 10, 1).unwrap(),
            chrono::NaiveDate::from_ymd_opt(2026, 10, 31).unwrap(),
            &report.by_day,
        );
        assert!(snapshot.usage_percent.unwrap_or(0.0) > 90.0, "{snapshot:?}");
    }

    #[test]
    fn unpriced_events_do_not_hide_session_spend() {
        let mut report = build_report(&[row("missing", Some(5), Some(0))], price, 0, 0.0);
        assert_eq!(report.known_events, 0);
        apply_session_cost(&mut report, &coverage_fixture());
        assert!((report.spend_usd - 1.75).abs() < 1e-9);
        assert_eq!(report.sessions_merged, 2);
    }

    #[test]
    fn a_session_with_quoted_events_is_counted_once() {
        let mut report = build_report(&[row("known", Some(1_000_000), Some(0))], price, 0, 0.0);
        let event_spend = report.spend_usd;
        let mut coverage = coverage_fixture();
        coverage
            .sessions
            .push(session_entry("claude", "s", "known", 9.0, Some(1_000_000)));
        apply_session_cost(&mut report, &coverage);
        assert!((report.spend_usd - (event_spend + 1.75)).abs() < 1e-9);
        assert_eq!(report.sessions_merged, 2);
        assert_eq!(report.sessions_excluded, 1);
        assert_eq!(report.tokens.input, 1_000_000 + 140);
        let text = format_summary(
            &report,
            &project_budget(
                &BudgetSettings::default(),
                chrono::NaiveDate::from_ymd_opt(2026, 10, 1).unwrap(),
                chrono::NaiveDate::from_ymd_opt(2026, 10, 5).unwrap(),
                &report.by_day,
            ),
            &BudgetSettings::default(),
            "October 2026",
        );
        assert!(
            text.contains("2 imported sessions without usage events"),
            "{text}"
        );
        assert!(
            text.contains("1 imported session with usage events"),
            "{text}"
        );
    }
}

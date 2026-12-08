//! SPEC-11 slice 11-B (U3, Q11-2, Q11-5): orchestration limits in the budget
//! settings. Each limit has a scope (project, agent, schedule, workflow,
//! vendor, installation), a period (calendar UTC day, ISO week or calendar
//! month) and `maxRuns`, `maxCostUsd` and `perRunDefaultUsd`. Installation
//! limits live in `~/.ax/config.json`, the others in the project's `ax.json`.

use ax_usage::budget_limits::{
    clear_orchestration_limits, migrate_machine_monthly_limit, parse_orchestration_limits,
    remove_orchestration_limit, save_orchestration_limit, LimitPeriod, LimitScope,
    OrchestrationLimit,
};
use chrono::{TimeZone, Utc};
use serde_json::json;

fn ms(y: i32, m: u32, d: u32, h: u32, min: u32, s: u32) -> i64 {
    Utc.with_ymd_and_hms(y, m, d, h, min, s)
        .unwrap()
        .timestamp_millis()
}

fn limit(value: serde_json::Value) -> OrchestrationLimit {
    serde_json::from_value(value).unwrap()
}

#[test]
fn limits_are_read_from_both_files_with_their_scope_target_and_period() {
    let machine = json!({ "budget": { "monthly": 50, "orchestrationLimits": [
        { "scope": "installation", "period": "month", "maxCostUsd": 300 }
    ]}});
    let project = json!({ "budget": { "orchestrationLimits": [
        { "scope": "project", "period": "day", "maxRuns": 10, "perRunDefaultUsd": 2 },
        { "scope": "agent", "target": "reviewer", "period": "week", "maxCostUsd": 20 },
        { "scope": "schedule", "target": "nightly", "period": "day", "maxRuns": 1 },
        { "scope": "workflow", "target": "release", "period": "month", "maxCostUsd": 40 },
        { "scope": "vendor", "target": "claude", "period": "week", "maxCostUsd": 90 }
    ]}});
    let parsed = parse_orchestration_limits(Some(&machine.to_string()), Some(&project.to_string()));
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    assert_eq!(parsed.limits.len(), 6);
    let agent = parsed
        .limits
        .iter()
        .find(|l| l.scope == LimitScope::Agent)
        .unwrap();
    assert_eq!(agent.target.as_deref(), Some("reviewer"));
    assert_eq!(agent.period, LimitPeriod::Week);
    assert_eq!(agent.max_cost_usd, Some(20.0));
    assert_eq!(agent.name(), "agent reviewer");
    let installation = parsed
        .limits
        .iter()
        .find(|l| l.scope == LimitScope::Installation)
        .unwrap();
    assert_eq!(installation.name(), "installation");
    // Nothing set: no limits and no errors.
    let none = parse_orchestration_limits(Some("{}"), None);
    assert!(none.limits.is_empty() && none.errors.is_empty());
}

#[test]
fn the_single_monthly_budget_keeps_working_beside_the_orchestration_limits() {
    let project = json!({ "budget": { "enabled": true, "monthly": 120, "orchestrationLimits": [
        { "scope": "project", "period": "week", "maxCostUsd": 5 }
    ]}});
    let (settings, diags) =
        ax_usage::parse_settings_with_diagnostics(None, Some(&project.to_string()));
    assert!(diags.is_empty(), "{diags:?}");
    assert!(settings.enabled);
    assert_eq!(settings.monthly, 120.0);
    assert_eq!(settings.orchestration.limits.len(), 1);
    assert_eq!(ax_usage::monthly_budget_usd(&settings), Some(120.0));
}

#[test]
fn a_limit_that_cannot_be_read_is_an_error_with_its_file_raw_value_and_reason() {
    let cases = [
        // Installation limits are machine-wide: not in a project's ax.json.
        (
            None,
            Some(json!({ "budget": { "orchestrationLimits": [
                    { "scope": "installation", "period": "day", "maxRuns": 1 }]}})),
            "config.json",
        ),
        // A project limit is not in the machine config.
        (
            Some(json!({ "budget": { "orchestrationLimits": [
                { "scope": "project", "period": "day", "maxRuns": 1 }]}})),
            None,
            "ax.json",
        ),
        (
            None,
            Some(json!({ "budget": { "orchestrationLimits": [
                    { "scope": "agent", "period": "day", "maxRuns": 1 }]}})),
            "target",
        ),
        (
            None,
            Some(json!({ "budget": { "orchestrationLimits": [
                    { "scope": "project", "period": "fortnight", "maxRuns": 1 }]}})),
            "fortnight",
        ),
        (
            None,
            Some(json!({ "budget": { "orchestrationLimits": [
                    { "scope": "project", "period": "day", "maxCostUsd": 0 }]}})),
            "above 0",
        ),
        (
            None,
            Some(json!({ "budget": { "orchestrationLimits": [
                { "scope": "project", "period": "day" }]}})),
            "at least one",
        ),
        (
            None,
            Some(json!({ "budget": { "orchestrationLimits": { "scope": "project" } }})),
            "list",
        ),
        (
            None,
            Some(json!({ "budget": { "orchestrationLimits": [
                { "scope": "project", "period": "day", "maxRuns": 1 },
                { "scope": "project", "period": "day", "maxRuns": 2 }]}})),
            "twice",
        ),
    ];
    for (machine, project, expect) in cases {
        let parsed = parse_orchestration_limits(
            machine.map(|v| v.to_string()).as_deref(),
            project.map(|v| v.to_string()).as_deref(),
        );
        assert_eq!(parsed.errors.len(), 1, "{expect}: {parsed:?}");
        let error = &parsed.errors[0];
        assert!(
            error.error.contains(expect) || error.file.contains(expect),
            "{expect}: {error:?}"
        );
        assert!(!error.raw.is_empty(), "{error:?}");
        assert!(!parsed.readable());
    }
    // A project file that is not JSON cannot be read as "no limits".
    let broken = parse_orchestration_limits(None, Some("{ not json"));
    assert_eq!(broken.errors.len(), 1);
    assert_eq!(broken.errors[0].file, "ax.json");
}

#[test]
fn a_day_is_the_calendar_utc_day() {
    let now = ms(2026, 12, 6, 13, 45, 0);
    assert_eq!(
        LimitPeriod::Day.window(now),
        (ms(2026, 12, 6, 0, 0, 0), ms(2026, 12, 7, 0, 0, 0))
    );
    // The last millisecond of a day is still that day.
    let last = ms(2026, 12, 7, 0, 0, 0) - 1;
    assert_eq!(LimitPeriod::Day.window(last).0, ms(2026, 12, 6, 0, 0, 0));
}

#[test]
fn a_week_is_the_iso_week_from_monday_in_utc() {
    // Sunday 2026-12-06 is in the week of Monday 2026-11-30.
    assert_eq!(
        LimitPeriod::Week.window(ms(2026, 12, 6, 23, 59, 59)),
        (ms(2026, 11, 30, 0, 0, 0), ms(2026, 12, 7, 0, 0, 0))
    );
    // Monday midnight starts a new week.
    assert_eq!(
        LimitPeriod::Week.window(ms(2026, 12, 7, 0, 0, 0)).0,
        ms(2026, 12, 7, 0, 0, 0)
    );
    // Across a year end: Friday 2027-01-01 is in the week of Monday 2026-12-28.
    assert_eq!(
        LimitPeriod::Week.window(ms(2027, 1, 1, 12, 0, 0)),
        (ms(2026, 12, 28, 0, 0, 0), ms(2027, 1, 4, 0, 0, 0))
    );
}

#[test]
fn a_month_is_the_calendar_month_in_utc_with_its_month_end() {
    assert_eq!(
        LimitPeriod::Month.window(ms(2026, 2, 28, 23, 59, 59)),
        (ms(2026, 2, 1, 0, 0, 0), ms(2026, 3, 1, 0, 0, 0))
    );
    assert_eq!(
        LimitPeriod::Month.window(ms(2026, 3, 1, 0, 0, 0)).0,
        ms(2026, 3, 1, 0, 0, 0)
    );
    // A leap year's February ends on the 29th.
    assert_eq!(
        LimitPeriod::Month.window(ms(2028, 2, 29, 12, 0, 0)).1,
        ms(2028, 3, 1, 0, 0, 0)
    );
    // December ends in January of the next year.
    assert_eq!(
        LimitPeriod::Month.window(ms(2026, 12, 31, 23, 59, 59)),
        (ms(2026, 12, 1, 0, 0, 0), ms(2027, 1, 1, 0, 0, 0))
    );
}

#[test]
fn a_limit_is_saved_replaced_and_removed_by_its_scope_target_and_period() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("ax.json");
    std::fs::write(
        &file,
        r#"{"index":{"exclude":["x"]},"budget":{"monthly":9}}"#,
    )
    .unwrap();
    let weekly = limit(
        json!({ "scope": "agent", "target": "reviewer", "period": "week",
        "maxCostUsd": 20 }),
    );
    save_orchestration_limit(&file, &weekly).unwrap();
    let mut changed = weekly.clone();
    changed.max_cost_usd = Some(25.0);
    save_orchestration_limit(&file, &changed).unwrap();
    let project = limit(json!({ "scope": "project", "period": "day", "maxRuns": 3 }));
    save_orchestration_limit(&file, &project).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    let parsed = parse_orchestration_limits(None, Some(&text));
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    assert_eq!(parsed.limits, vec![changed.clone(), project.clone()]);
    // Other keys stay.
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["index"]["exclude"], json!(["x"]));
    assert_eq!(value["budget"]["monthly"], json!(9));
    // A limit in the wrong file is refused and nothing is written.
    let installation = limit(json!({ "scope": "installation", "period": "month",
        "maxCostUsd": 5 }));
    let refused = save_orchestration_limit(&file, &installation).unwrap_err();
    assert!(refused.contains("config.json"), "{refused}");
    // An invalid limit is refused.
    let zero = limit(json!({ "scope": "project", "period": "week", "maxRuns": 0 }));
    assert!(save_orchestration_limit(&file, &zero).is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    // Remove by key.
    assert!(remove_orchestration_limit(
        &file,
        LimitScope::Agent,
        Some("reviewer"),
        LimitPeriod::Week
    )
    .unwrap());
    assert!(!remove_orchestration_limit(
        &file,
        LimitScope::Agent,
        Some("reviewer"),
        LimitPeriod::Week
    )
    .unwrap());
    let parsed = parse_orchestration_limits(None, Some(&std::fs::read_to_string(&file).unwrap()));
    assert_eq!(parsed.limits, vec![project]);
}

#[test]
fn clearing_a_scope_also_clears_entries_that_cannot_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("ax.json");
    std::fs::write(
        &file,
        json!({ "budget": { "orchestrationLimits": [
            { "scope": "project", "period": "day", "maxRuns": "ten" },
            { "scope": "agent", "target": "a", "period": "day", "maxRuns": 1 }
        ]}})
        .to_string(),
    )
    .unwrap();
    let before = parse_orchestration_limits(None, Some(&std::fs::read_to_string(&file).unwrap()));
    assert_eq!(before.errors.len(), 1);
    assert_eq!(
        clear_orchestration_limits(&file, Some(LimitScope::Project)).unwrap(),
        1
    );
    let after = parse_orchestration_limits(None, Some(&std::fs::read_to_string(&file).unwrap()));
    assert!(after.errors.is_empty(), "{:?}", after.errors);
    assert_eq!(after.limits.len(), 1);
    assert_eq!(after.limits[0].scope, LimitScope::Agent);
    // A value that is not a list is cleared as a whole.
    std::fs::write(&file, r#"{"budget":{"orchestrationLimits":"oops"}}"#).unwrap();
    clear_orchestration_limits(&file, Some(LimitScope::Project)).unwrap();
    let cleared = parse_orchestration_limits(None, Some(&std::fs::read_to_string(&file).unwrap()));
    assert!(cleared.errors.is_empty() && cleared.limits.is_empty());
}

#[test]
fn the_machine_monthly_limit_moves_once_into_an_installation_month_limit() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("config.json");
    std::fs::write(
        &file,
        json!({ "orchestration": { "enabled": true, "monthlyLimitUsd": 80,
                                   "defaultMaxCostUsd": 3 } })
        .to_string(),
    )
    .unwrap();
    assert_eq!(migrate_machine_monthly_limit(&file).unwrap(), Some(80.0));
    let text = std::fs::read_to_string(&file).unwrap();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert!(
        value["orchestration"].get("monthlyLimitUsd").is_none(),
        "{value}"
    );
    assert_eq!(value["orchestration"]["defaultMaxCostUsd"], json!(3));
    assert_eq!(value["orchestration"]["enabled"], json!(true));
    let parsed = parse_orchestration_limits(Some(&text), None);
    assert_eq!(
        parsed.limits,
        vec![limit(
            json!({ "scope": "installation", "period": "month", "maxCostUsd": 80 })
        )]
    );
    // Idempotent: a second run changes nothing.
    assert_eq!(migrate_machine_monthly_limit(&file).unwrap(), None);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    // An installation month limit set already is kept; the old key still goes.
    std::fs::write(
        &file,
        json!({ "orchestration": { "monthlyLimitUsd": 80 }, "budget": { "orchestrationLimits": [
            { "scope": "installation", "period": "month", "maxCostUsd": 30 }]}})
        .to_string(),
    )
    .unwrap();
    assert_eq!(migrate_machine_monthly_limit(&file).unwrap(), Some(80.0));
    let parsed = parse_orchestration_limits(Some(&std::fs::read_to_string(&file).unwrap()), None);
    assert_eq!(parsed.limits.len(), 1);
    assert_eq!(parsed.limits[0].max_cost_usd, Some(30.0));
    // No file: nothing to do.
    assert_eq!(
        migrate_machine_monthly_limit(&dir.path().join("missing.json")).unwrap(),
        None
    );
}

//! Review 09 round 12: the `schedules` and `scheduleShow` answers carry the
//! planned next fire (`nextFire`), the plan `scheduleNext` lists first, so a
//! late stored time that the missed policy skips is not shown as the next
//! run, and a time-based schedule with no fire time left says so with
//! `nextFire: null` (SPEC-09 U3, U7); and the Upcoming range error is one
//! plain sentence (SPEC-09 U3).

use ax_orchestrator::describe;
use ax_orchestrator::schedule::{self, NextFire, ScheduleRecord};
use serde_json::{json, Value};

const HOUR: i64 = 3_600_000;
const MINUTE: i64 = 60_000;
/// 2026-12-05 12:00 UTC.
const NOW: i64 = 1_796_472_000_000;

fn record(trigger: Value, missed: &str, next: Option<i64>) -> ScheduleRecord {
    record_with(trigger, missed, next, json!({}))
}

fn record_with(trigger: Value, missed: &str, next: Option<i64>, extra: Value) -> ScheduleRecord {
    let mut body = json!({ "id": "s", "agent": "site", "trigger": trigger, "missed": missed });
    for (key, value) in extra.as_object().unwrap() {
        body[key] = value.clone();
    }
    ScheduleRecord {
        schedule: serde_json::from_value(body).unwrap(),
        version: 1,
        enabled: true,
        next_run_at: next,
        last_run_at: None,
        last_fire: None,
    }
}

fn answer(record: &ScheduleRecord, now: i64) -> Value {
    serde_json::to_value(describe::described(record, now)).unwrap()
}

// ---- Finding 2: the answer names the planned next fire ----

#[test]
fn an_on_time_stored_time_is_the_next_fire() {
    let r = record(
        json!({ "kind": "interval", "everySecs": 3600 }),
        "skip",
        Some(NOW + 10 * MINUTE),
    );
    let a = answer(&r, NOW);
    assert_eq!(
        a["nextFire"],
        json!({ "at": NOW + 10 * MINUTE, "overdue": false })
    );
    // The stored field stays as it was, for older readers.
    assert_eq!(a["nextRunAt"], json!(NOW + 10 * MINUTE));
}

#[test]
fn a_late_stored_time_that_skip_drops_is_not_the_next_fire() {
    // Hourly at :00, stored 11:00, read at 12:00:30 (more than the grace late).
    let r = record(
        json!({ "kind": "cron", "expression": "0 * * * *" }),
        "skip",
        Some(NOW - HOUR),
    );
    let now = NOW + 30_000;
    let a = answer(&r, now);
    let planned = schedule::next_fires(&r, now, 1).unwrap();
    assert_eq!(
        planned,
        vec![NextFire {
            at: NOW + HOUR,
            overdue: false
        }]
    );
    assert_eq!(a["nextFire"], json!({ "at": NOW + HOUR, "overdue": false }));
    assert_eq!(
        a["nextRunAt"],
        json!(NOW - HOUR),
        "the stored time is kept unchanged"
    );
}

#[test]
fn a_late_stored_time_that_run_once_fires_is_overdue() {
    let r = record(
        json!({ "kind": "cron", "expression": "0 * * * *" }),
        "runOnce",
        Some(NOW - HOUR),
    );
    let a = answer(&r, NOW + 30_000);
    assert_eq!(a["nextFire"]["overdue"], json!(true));
    assert_eq!(
        a["nextFire"],
        serde_json::to_value(schedule::next_fires(&r, NOW + 30_000, 1).unwrap()[0]).unwrap()
    );
}

// ---- Finding 1: the server's signal for "finished" ----

#[test]
fn a_once_that_fired_has_no_next_fire() {
    let mut r = record(json!({ "kind": "once", "at": NOW - HOUR }), "runOnce", None);
    r.last_run_at = Some(NOW - HOUR);
    let a = answer(&r, NOW);
    assert!(
        a.as_object().unwrap().contains_key("nextFire"),
        "nextFire is always present: {a}"
    );
    assert_eq!(a["nextFire"], Value::Null);
}

#[test]
fn a_cron_past_its_end_has_no_next_fire() {
    let r = record_with(
        json!({ "kind": "cron", "expression": "0 9 * * *" }),
        "skip",
        None,
        json!({ "endAt": NOW - 24 * HOUR }),
    );
    assert_eq!(answer(&r, NOW)["nextFire"], Value::Null);
}

#[test]
fn an_event_trigger_has_no_next_fire_either() {
    let r = record(json!({ "kind": "manual" }), "skip", None);
    assert_eq!(answer(&r, NOW)["nextFire"], Value::Null);
}

// ---- Finding 4: the range error is one plain sentence ----

#[test]
fn the_upcoming_range_error_has_no_run_of_spaces() {
    let error = schedule::upcoming(&[], NOW, -1, NOW, None)
        .unwrap_err()
        .to_string();
    assert!(!error.contains("  "), "a run of spaces in: {error:?}");
    assert!(
        error.contains(&format!(
            "from is milliseconds since the epoch from 0 to {} (the year 9999), not -1",
            schedule::MAX_UPCOMING_TIME_MS
        )),
        "{error:?}"
    );
}

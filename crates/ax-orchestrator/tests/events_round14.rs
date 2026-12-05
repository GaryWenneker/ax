//! Review 09 round 14: an enabled schedule that cannot be planned is
//! reported as such while its stored time is still ahead (`nextFireError`,
//! as the scheduler's pass at that time pauses it); `scheduleUpcoming` skips
//! such a schedule and names it (`unplanned`) instead of failing for every
//! schedule; a paused overdue `once` says it fires when resumed; and a `once`
//! whose time lies outside its own `startAt`/`endAt` window is refused on
//! save and, stored before, never planned or fired (SPEC-09 C8).

use ax_orchestrator::describe;
use ax_orchestrator::runs;
use ax_orchestrator::schedule::{self, NextFire, Schedule, ScheduleRecord};
use ax_orchestrator::{AgentDefinition, ModuleStatus, Registry, Scope};
use serde_json::{json, Value};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::sync::Arc;
use std::time::Duration;

const HOUR: i64 = 3_600_000;
const MINUTE: i64 = 60_000;
const DAY: i64 = 86_400_000;
/// 2026-12-05 12:00 UTC.
const NOW: i64 = 1_796_472_000_000;

fn record(
    id: &str,
    trigger: Value,
    enabled: bool,
    next: Option<i64>,
    extra: Value,
) -> ScheduleRecord {
    let mut body = json!({ "id": id, "agent": "site", "trigger": trigger, "missed": "skip" });
    for (key, value) in extra.as_object().unwrap() {
        body[key] = value.clone();
    }
    ScheduleRecord {
        schedule: serde_json::from_value(body).unwrap(),
        version: 1,
        enabled,
        next_run_at: next,
        last_run_at: None,
        last_fire: None,
    }
}

fn answer(record: &ScheduleRecord, now: i64) -> Value {
    serde_json::to_value(describe::described(record, now)).unwrap()
}

/// Stored before a check that refuses it now: a zone or an expression that
/// no longer parses.
fn broken_crons(next: Option<i64>) -> Vec<(ScheduleRecord, &'static str)> {
    vec![
        (
            record(
                "zone",
                json!({ "kind": "cron", "expression": "0 * * * *" }),
                true,
                next,
                json!({ "timezone": "Mars/Olympus" }),
            ),
            "Mars/Olympus",
        ),
        (
            record(
                "expr",
                json!({ "kind": "cron", "expression": "61 * * * *" }),
                true,
                next,
                json!({}),
            ),
            "61",
        ),
    ]
}

// ---- Finding 1: a stored time still ahead does not hide an unplannable schedule ----

#[test]
fn an_unplannable_cron_with_a_stored_time_still_ahead_reports_next_fire_error() {
    for (r, word) in broken_crons(Some(NOW + 10 * MINUTE)) {
        let error = schedule::next_fires(&r, NOW, 1)
            .expect_err("a schedule that cannot be planned is not listed")
            .to_string();
        assert!(error.contains(word), "{error}");
        let a = answer(&r, NOW);
        assert_eq!(a["nextFire"], Value::Null, "{a}");
        assert_eq!(a["nextFireError"], json!(error), "{a}");
        assert!(!describe::described(&r, NOW).finished(), "{a}");
    }
}

#[test]
fn an_unplannable_cron_with_no_stored_time_is_not_finished() {
    for (r, word) in broken_crons(None) {
        let a = answer(&r, NOW);
        assert_eq!(a["nextFire"], Value::Null, "{a}");
        let error = a["nextFireError"].as_str().unwrap_or_default();
        assert!(error.contains(word), "{a}");
        assert!(!describe::described(&r, NOW).finished(), "{a}");
    }
}

#[test]
fn an_interval_and_a_once_plan_whatever_their_zone_as_the_scheduler_fires_them() {
    // The scheduler fires an interval or a once without reading the zone.
    for trigger in [
        json!({ "kind": "interval", "everySecs": 3600 }),
        json!({ "kind": "once", "at": NOW + 10 * MINUTE }),
    ] {
        let r = record(
            "s",
            trigger,
            true,
            Some(NOW + 10 * MINUTE),
            json!({ "timezone": "Mars/Olympus" }),
        );
        let a = answer(&r, NOW);
        assert_eq!(a["nextFireError"], Value::Null, "{a}");
        assert_eq!(
            a["nextFire"],
            json!({ "at": NOW + 10 * MINUTE, "overdue": false })
        );
    }
}

async fn open(path: std::path::PathBuf) -> SqlitePool {
    SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal)
                .busy_timeout(Duration::from_secs(20)),
        )
        .await
        .unwrap()
}

async fn setup(dir: &std::path::Path) -> (Registry, SqlitePool) {
    let pool = open(dir.join("ax.db")).await;
    let registry = Registry::new(open(dir.join("global.db")).await, Some(pool.clone()))
        .with_module(Arc::new(ModuleStatus::on()))
        .with_runtime("mock");
    let definition: AgentDefinition = serde_json::from_value(json!({
        "id": "site", "name": "site", "vendor": "mock",
        "permissions": { "filesystem": "write", "network": "any" } }))
    .unwrap();
    registry
        .create(Scope::Project, definition, "gary")
        .await
        .unwrap();
    registry.set_enabled("site", true).await.unwrap();
    (registry, pool)
}

/// The reviewer's probe: the read agrees with what the scheduler's pass at
/// the stored time does (it pauses the schedule as `schedule.invalid`).
#[tokio::test]
async fn the_read_of_an_unplannable_cron_agrees_with_the_pass_at_its_stored_time() {
    let dir = tempfile::tempdir().unwrap();
    let (registry, pool) = setup(dir.path()).await;
    let s: Schedule = serde_json::from_value(json!({
        "id": "c", "agent": "site", "prompt": "p",
        "trigger": { "kind": "cron", "expression": "0 * * * *" } }))
    .unwrap();
    schedule::save(&registry, s, "gary").await.unwrap();
    schedule::set_enabled(&registry, "c", true, "gary")
        .await
        .unwrap();
    let now = runs::now_ms();
    let t = now + 10 * MINUTE;
    sqlx::query(
        "UPDATE orch_schedules SET body = json_set(body, '$.timezone', 'Mars/Olympus'), \
         next_run_at = ?1 WHERE id = 'c'",
    )
    .bind(t)
    .execute(&pool)
    .await
    .unwrap();
    let r = schedule::get(&pool, "c").await.unwrap();
    let a = answer(&r, now);
    assert_eq!(a["nextFire"], Value::Null, "{a}");
    assert!(
        a["nextFireError"]
            .as_str()
            .is_some_and(|e| e.contains("Mars/Olympus")),
        "{a}"
    );
    let created = schedule::tick(&registry, t).await.unwrap();
    assert!(created.is_empty());
    assert!(!schedule::get(&pool, "c").await.unwrap().enabled);
}

// ---- Finding 2: upcoming skips an unplannable schedule and names it ----

#[test]
fn upcoming_lists_the_others_and_names_each_schedule_it_cannot_plan() {
    let good = record(
        "good",
        json!({ "kind": "interval", "everySecs": 3600 }),
        true,
        Some(NOW + HOUR),
        json!({}),
    );
    let mut records = vec![good];
    let broken = broken_crons(Some(NOW + 10 * MINUTE));
    for (r, _) in &broken {
        records.push(r.clone());
    }
    let window = schedule::upcoming(&records, NOW, NOW, NOW + 3 * HOUR, None)
        .expect("one schedule that cannot be planned does not fail the answer");
    let ats: Vec<(String, i64)> = window
        .entries
        .iter()
        .map(|e| (e.schedule_id.clone(), e.at))
        .collect();
    assert_eq!(
        ats,
        vec![
            ("good".to_string(), NOW + HOUR),
            ("good".to_string(), NOW + 2 * HOUR),
            ("good".to_string(), NOW + 3 * HOUR),
        ]
    );
    let value = serde_json::to_value(&window).unwrap();
    let unplanned = value["unplanned"].as_array().expect("unplanned is a list");
    let ids: Vec<&str> = unplanned
        .iter()
        .map(|u| u["scheduleId"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["expr", "zone"], "ordered by id: {value}");
    for (r, word) in &broken {
        let error = schedule::next_fires(r, NOW, 1).unwrap_err().to_string();
        let entry = unplanned
            .iter()
            .find(|u| u["scheduleId"] == json!(r.schedule.id))
            .unwrap();
        assert_eq!(entry["error"], json!(error), "{value}");
        assert!(error.contains(word));
    }
}

#[test]
fn upcoming_with_every_schedule_plannable_has_an_empty_unplanned_list() {
    let good = record(
        "good",
        json!({ "kind": "interval", "everySecs": 3600 }),
        true,
        Some(NOW + HOUR),
        json!({}),
    );
    let value =
        serde_json::to_value(schedule::upcoming(&[good], NOW, NOW, NOW + HOUR, None).unwrap())
            .unwrap();
    assert_eq!(value["unplanned"], json!([]), "{value}");
}

#[test]
fn upcoming_names_only_the_unplannable_schedules_it_was_asked_for_and_never_a_paused_one() {
    let (zone, _) = broken_crons(None).remove(0);
    let mut paused = record(
        "paused",
        json!({ "kind": "cron", "expression": "0 * * * *" }),
        false,
        None,
        json!({ "timezone": "Mars/Olympus" }),
    );
    paused.enabled = false;
    let good = record(
        "good",
        json!({ "kind": "interval", "everySecs": 3600 }),
        true,
        Some(NOW + HOUR),
        json!({}),
    );
    let records = vec![zone, paused, good];
    let all = schedule::upcoming(&records, NOW, NOW, NOW + HOUR, None).unwrap();
    let ids: Vec<&str> = all
        .unplanned
        .iter()
        .map(|u| u.schedule_id.as_str())
        .collect();
    assert_eq!(ids, vec!["zone"]);
    let only =
        schedule::upcoming(&records, NOW, NOW, NOW + HOUR, Some(&["good".to_string()])).unwrap();
    assert!(only.unplanned.is_empty());
    assert_eq!(only.entries.len(), 1);
}

// ---- Finding 3: a paused overdue once fires when resumed ----

#[test]
fn a_paused_overdue_once_says_it_fires_when_resumed() {
    let at = NOW - 10 * MINUTE;
    let r = record(
        "o",
        json!({ "kind": "once", "at": at }),
        false,
        None,
        json!({}),
    );
    let text = describe::described(&r, NOW).next_fire_line();
    assert!(text.contains(schedule::PAUSED_OVERDUE_NOTE), "{text}");
    assert!(!text.contains("next pass"), "{text}");
    assert_eq!(
        schedule::PAUSED_OVERDUE_NOTE,
        "overdue: passed without a fire; it fires when the schedule is resumed"
    );
    assert_eq!(schedule::overdue_note(false), schedule::PAUSED_OVERDUE_NOTE);
    assert_eq!(schedule::overdue_note(true), schedule::OVERDUE_NOTE);
    // The JSON is unchanged.
    assert_eq!(
        answer(&r, NOW)["nextFire"],
        json!({ "at": at, "overdue": true })
    );
}

#[test]
fn an_active_overdue_once_keeps_the_next_pass_note() {
    let at = NOW - 10 * MINUTE;
    let r = record(
        "o",
        json!({ "kind": "once", "at": at }),
        true,
        Some(at),
        json!({}),
    );
    let text = describe::described(&r, NOW).next_fire_line();
    assert!(text.contains(schedule::OVERDUE_NOTE), "{text}");
}

// ---- Finding 4: a once outside its own window ----

fn once_body(at: i64, window: Value) -> Schedule {
    let mut body = json!({ "id": "o", "agent": "site", "trigger": { "kind": "once", "at": at } });
    for (key, value) in window.as_object().unwrap() {
        body[key] = value.clone();
    }
    serde_json::from_value(body).unwrap()
}

#[test]
fn validation_refuses_a_once_outside_its_start_and_end() {
    for (at, window) in [
        (NOW, json!({ "startAt": NOW + HOUR })),
        (NOW + 5 * DAY, json!({ "endAt": NOW + 3 * DAY })),
        (
            NOW,
            json!({ "startAt": NOW + HOUR, "endAt": NOW + 2 * HOUR }),
        ),
    ] {
        let error = schedule::validate(&once_body(at, window.clone()))
            .expect_err("refused")
            .to_string();
        assert!(
            error
                .contains("the once time must lie between Starts at (startAt) and Ends at (endAt)"),
            "{window}: {error}"
        );
    }
    for (at, window) in [
        (NOW + HOUR, json!({ "startAt": NOW + HOUR })),
        (NOW + 3 * DAY, json!({ "endAt": NOW + 3 * DAY })),
        (
            NOW + HOUR,
            json!({ "startAt": NOW, "endAt": NOW + 2 * HOUR }),
        ),
        (NOW, json!({})),
    ] {
        schedule::validate(&once_body(at, window.clone()))
            .unwrap_or_else(|e| panic!("{window}: {e}"));
    }
}

#[test]
fn a_stored_paused_once_before_its_start_is_not_planned_on_resume() {
    for at in [NOW - 10 * MINUTE, NOW + 10 * MINUTE] {
        let r = record(
            "o",
            json!({ "kind": "once", "at": at }),
            false,
            None,
            json!({ "startAt": NOW + HOUR }),
        );
        assert_eq!(schedule::next_fires(&r, NOW, 3).unwrap(), vec![], "{at}");
        assert_eq!(answer(&r, NOW)["nextFire"], Value::Null);
    }
}

#[test]
fn a_stored_active_once_outside_its_window_is_not_planned_or_listed() {
    for (at, window) in [
        (NOW - 10 * MINUTE, json!({ "startAt": NOW + HOUR })),
        (NOW + 10 * MINUTE, json!({ "startAt": NOW + HOUR })),
        (NOW + 2 * HOUR, json!({ "endAt": NOW + HOUR })),
    ] {
        let r = record(
            "o",
            json!({ "kind": "once", "at": at }),
            true,
            Some(at),
            window.clone(),
        );
        assert_eq!(
            schedule::next_fires(&r, NOW, 3).unwrap(),
            Vec::<NextFire>::new(),
            "{window}"
        );
        let described = describe::described(&r, NOW);
        assert!(described.finished(), "{window}");
        let window_read =
            schedule::upcoming(std::slice::from_ref(&r), NOW, NOW, NOW + DAY, None).unwrap();
        assert!(window_read.entries.is_empty(), "{window}");
        assert!(window_read.unplanned.is_empty(), "{window}");
    }
}

#[tokio::test]
async fn a_stored_once_before_its_start_never_fires_on_resume_or_by_the_scheduler() {
    let dir = tempfile::tempdir().unwrap();
    let (registry, pool) = setup(dir.path()).await;
    let now = runs::now_ms();
    let at = now - 10 * MINUTE;
    let start = now + HOUR;
    // Stored the way an older ax accepted it.
    let s: Schedule = serde_json::from_value(json!({
        "id": "o", "agent": "site", "prompt": "p",
        "trigger": { "kind": "once", "at": now + 2 * HOUR } }))
    .unwrap();
    schedule::save(&registry, s, "gary").await.unwrap();
    sqlx::query(
        "UPDATE orch_schedules SET body = json_set(json_set(body, '$.trigger.at', ?1), \
         '$.startAt', ?2) WHERE id = 'o'",
    )
    .bind(at)
    .bind(start)
    .execute(&pool)
    .await
    .unwrap();
    let resumed = schedule::set_enabled(&registry, "o", true, "gary")
        .await
        .unwrap();
    assert_eq!(resumed.next_run_at, None, "resume does not plan it");
    // A record stored with that time already planned: the pass fires nothing,
    // records no missed fire, and plans nothing after it.
    sqlx::query("UPDATE orch_schedules SET next_run_at = ?1 WHERE id = 'o'")
        .bind(at)
        .execute(&pool)
        .await
        .unwrap();
    let created = schedule::tick(&registry, now).await.unwrap();
    assert!(created.is_empty());
    let after = schedule::get(&pool, "o").await.unwrap();
    assert!(after.enabled);
    assert_eq!(after.next_run_at, None);
    assert_eq!(after.last_fire, None, "no missed fire is recorded");
    assert_eq!(after.last_run_at, None);
}

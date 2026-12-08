//! Review 09 round 13: a cron or interval whose next match falls after its
//! `endAt` is finished while that end is still ahead; an enabled schedule
//! whose next fire cannot be worked out is reported as not planned
//! (`nextFireError`), never as finished; and a paused `once` whose time
//! passed and that never fired reads the time resume fires it at (SPEC-09
//! G5): overdue, followed by the normal next times.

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
/// 2026-12-05 12:00 UTC.
const NOW: i64 = 1_796_472_000_000;

fn record(trigger: Value, enabled: bool, next: Option<i64>, extra: Value) -> ScheduleRecord {
    let mut body = json!({ "id": "s", "agent": "site", "trigger": trigger, "missed": "skip" });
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

// ---- Finding 1: finished while the end is still ahead ----

#[test]
fn a_cron_whose_next_match_falls_after_a_future_end_is_finished() {
    // Daily 09:00, end today 17:00, read at 12:00 after today's fire: the
    // next match (tomorrow 09:00) falls after the end, so none is stored.
    let r = record(
        json!({ "kind": "cron", "expression": "0 9 * * *" }),
        true,
        None,
        json!({ "endAt": NOW + 5 * HOUR }),
    );
    let a = answer(&r, NOW);
    assert_eq!(a["nextFire"], Value::Null, "{a}");
    assert_eq!(a["nextFireError"], Value::Null, "{a}");
    let described = describe::described(&r, NOW);
    assert!(described.finished(), "{a}");
    assert_eq!(describe::next_fire_text(&r, None), "none left");
}

// ---- Finding 2: a schedule that cannot be planned is not finished ----

#[test]
fn an_enabled_schedule_whose_next_fire_cannot_be_worked_out_is_not_finished() {
    for (trigger, extra, word) in [
        (
            json!({ "kind": "cron", "expression": "0 * * * *" }),
            json!({ "timezone": "Mars/Olympus" }),
            "Mars/Olympus",
        ),
        (
            json!({ "kind": "cron", "expression": "61 * * * *" }),
            json!({}),
            "61",
        ),
    ] {
        // Stored before a check that refuses it now; its stored time passed.
        let r = record(trigger, true, Some(NOW - HOUR), extra);
        let error = schedule::next_fires(&r, NOW, 1).unwrap_err().to_string();
        let a = answer(&r, NOW);
        assert_eq!(a["nextFire"], Value::Null, "{a}");
        assert_eq!(a["nextFireError"], json!(error), "{a}");
        assert!(error.contains(word), "{error}");
        let described = describe::described(&r, NOW);
        assert!(!described.finished(), "not planned is not finished: {a}");
        assert_eq!(
            described.next_fire_line(),
            format!("cannot be worked out: {error}")
        );
    }
}

#[test]
fn a_planned_schedule_serves_next_fire_error_null() {
    let r = record(
        json!({ "kind": "interval", "everySecs": 3600 }),
        true,
        Some(NOW + 10 * MINUTE),
        json!({}),
    );
    let a = answer(&r, NOW);
    assert!(
        a.as_object().unwrap().contains_key("nextFireError"),
        "nextFireError is always present: {a}"
    );
    assert_eq!(a["nextFireError"], Value::Null);
    let described = describe::described(&r, NOW);
    assert!(!described.finished());
    assert_eq!(
        described.next_fire_line(),
        describe::wall_time(NOW + 10 * MINUTE, "UTC")
    );
}

// ---- Finding 3: a paused schedule reads the time resume would store ----

#[test]
fn a_paused_once_whose_time_passed_unfired_is_overdue_as_resume_fires_it() {
    let at = NOW - 10 * MINUTE;
    let r = record(json!({ "kind": "once", "at": at }), false, None, json!({}));
    let want = vec![NextFire { at, overdue: true }];
    assert_eq!(schedule::next_fires(&r, NOW, 3).unwrap(), want);
    let a = answer(&r, NOW);
    assert_eq!(a["nextFire"], json!({ "at": at, "overdue": true }), "{a}");
    let text = describe::next_fire_text(&r, describe::next_fire(&r, NOW));
    // Review 09 round 14: paused, it fires when resumed, not on a pass.
    assert!(text.contains(schedule::PAUSED_OVERDUE_NOTE), "{text}");
}

#[test]
fn a_paused_once_that_fired_has_none_left() {
    let at = NOW - 10 * MINUTE;
    let mut r = record(json!({ "kind": "once", "at": at }), false, None, json!({}));
    r.last_run_at = Some(at);
    assert_eq!(schedule::next_fires(&r, NOW, 3).unwrap(), vec![]);
    assert_eq!(answer(&r, NOW)["nextFire"], Value::Null);
}

#[test]
fn a_paused_cron_counts_from_now_as_before() {
    let r = record(
        json!({ "kind": "cron", "expression": "0 * * * *" }),
        false,
        None,
        json!({}),
    );
    let fires = schedule::next_fires(&r, NOW + 30_000, 3).unwrap();
    let want: Vec<NextFire> = [1, 2, 3]
        .into_iter()
        .map(|n| NextFire {
            at: NOW + n * HOUR,
            overdue: false,
        })
        .collect();
    assert_eq!(fires, want);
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

/// The reviewer's probe: the paused read agrees with the time resume stores.
#[tokio::test]
async fn a_paused_once_reads_the_time_resume_stores() {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(dir.path().join("ax.db")).await;
    let registry = Registry::new(open(dir.path().join("global.db")).await, Some(pool.clone()))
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

    let at = runs::now_ms() - 600_000;
    let s: Schedule = serde_json::from_value(json!({
        "id": "o", "agent": "site", "prompt": "p",
        "trigger": { "kind": "once", "at": at } }))
    .unwrap();
    let saved = schedule::save_as(&registry, s, "gary", ax_orchestrator::Expect::New)
        .await
        .unwrap();
    assert!(!saved.enabled);
    let next = describe::next_fire(&saved, runs::now_ms());
    let listed = schedule::next_fires(&saved, runs::now_ms(), 1).unwrap();
    let resumed = schedule::set_enabled(&registry, "o", true, "gary")
        .await
        .unwrap();
    assert_eq!(next.map(|f| f.at), resumed.next_run_at);
    assert_eq!(next, Some(NextFire { at, overdue: true }));
    assert_eq!(listed, vec![NextFire { at, overdue: true }]);
}

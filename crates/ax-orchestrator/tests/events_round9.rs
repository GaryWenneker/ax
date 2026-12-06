//! Review 09 round 9: an event that became visible only after the pass
//! fired its burst does not start a second run for that burst (SPEC-09 C3),
//! step 9 moves every outside dedupe key (also one that starts with
//! `external:`), and the next fire times of a stored schedule follow the
//! time the scheduler fires (SPEC-09 U3, C2).

use ax_orchestrator::events::{self, NewEvent};
use ax_orchestrator::runs::{self, Run};
use ax_orchestrator::schedule::{self, NextFire, Schedule, ScheduleRecord};
use ax_orchestrator::{AgentDefinition, ModuleStatus, Registry, Scope};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::sync::Arc;
use std::time::Duration;

struct Fixture {
    _dir: tempfile::TempDir,
    pool: SqlitePool,
    registry: Registry,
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

async fn fixture() -> Fixture {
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
    Fixture {
        _dir: dir,
        pool,
        registry,
    }
}

async fn listen(f: &Fixture, id: &str, trigger: serde_json::Value) {
    let schedule: Schedule = serde_json::from_value(json!({
        "id": id, "agent": "site", "prompt": "react", "overlap": "parallel",
        "maxConcurrent": 100, "trigger": trigger
    }))
    .unwrap();
    schedule::save(&f.registry, schedule, "gary").await.unwrap();
    schedule::set_enabled(&f.registry, id, true, "gary")
        .await
        .unwrap();
}

fn custom(kind: &str, payload: serde_json::Value) -> NewEvent {
    NewEvent {
        r#type: kind.into(),
        source: "watcher".into(),
        payload,
        dedupe_key: None,
        causation_run: None,
    }
}

/// (outcome, reason) of `event` for `schedule`.
async fn outcome_of(f: &Fixture, event: &str, schedule: &str) -> Option<(String, String)> {
    events::outcomes(&f.pool, event)
        .await
        .unwrap()
        .into_iter()
        .find(|o| o.schedule_id == schedule)
        .map(|o| (o.outcome, o.reason))
}

async fn runs_of(f: &Fixture, schedule: &str) -> Vec<Run> {
    runs::list_runs(&f.pool, None, Some(schedule), 10_000)
        .await
        .unwrap()
}

async fn set_at(f: &Fixture, event: &str, at: i64) {
    sqlx::query("UPDATE orch_events SET at = ?1 WHERE id = ?2")
        .bind(at)
        .bind(event)
        .execute(&f.pool)
        .await
        .unwrap();
}

/// The writer stamped the event's `at` but has not committed it yet: no
/// pass sees it. Marked handled here, which hides it from the pass's read
/// and from its MIN(at) cut alike.
async fn hide(f: &Fixture, event: &str) {
    sqlx::query("UPDATE orch_events SET processed_at = 0 WHERE id = ?1")
        .bind(event)
        .execute(&f.pool)
        .await
        .unwrap();
}

/// The insert commits: the event waits to be handled.
async fn commit(f: &Fixture, event: &str) {
    sqlx::query("UPDATE orch_events SET processed_at = NULL WHERE id = ?1")
        .bind(event)
        .execute(&f.pool)
        .await
        .unwrap();
}

const BURST_FIRED: &str = "its burst already fired without it";

/// Finding 2. D waits (debounce 10 s). E is recorded 5 s after D, but its
/// insert commits only after the pass at D + 11 s fired the burst {D}. By
/// recorded time E belongs to that burst: it is `debounced` and the burst
/// keeps its one run.
#[tokio::test]
async fn an_event_visible_only_after_its_burst_fired_starts_no_second_run() {
    let f = fixture().await;
    listen(
        &f,
        "deb",
        json!({ "kind": "event", "eventType": "custom.a", "debounceSecs": 10 }),
    )
    .await;
    let base = runs::now_ms() - 60_000;
    let d = events::emit(&f.pool, custom("custom.a", json!({ "n": "D" })))
        .await
        .unwrap();
    set_at(&f, &d.id, base).await;
    events::process_at(&f.registry, base + 1_000).await.unwrap();
    let e = events::emit(&f.pool, custom("custom.a", json!({ "n": "E" })))
        .await
        .unwrap();
    set_at(&f, &e.id, base + 5_000).await;
    hide(&f, &e.id).await;
    let made = events::process_at(&f.registry, base + 11_000)
        .await
        .unwrap();
    assert_eq!(made.len(), 1, "{made:?}");
    commit(&f, &e.id).await;
    events::process_at(&f.registry, base + 12_000)
        .await
        .unwrap();
    events::process_at(&f.registry, base + 30_000)
        .await
        .unwrap();
    assert_eq!(
        outcome_of(&f, &e.id, "deb").await,
        Some(("debounced".to_string(), BURST_FIRED.to_string()))
    );
    let all = runs_of(&f, "deb").await;
    assert_eq!(
        all.len(),
        1,
        "one burst {{D, E}} started {} runs",
        all.len()
    );
}

/// Finding 2 with maxWait: the burst A, B fires at A + 15 s (maxWait 15 s,
/// debounce 10 s) while B's quiet period runs to A + 18 s. An event recorded
/// before that fire deadline but visible only after the fire belonged to the
/// burst; one recorded after the deadline did not, even within the debounce
/// of B, and starts a new burst.
#[tokio::test]
async fn a_late_visible_event_is_measured_against_the_deadline_the_burst_fired_at() {
    let f = fixture().await;
    listen(
        &f,
        "deb",
        json!({ "kind": "event", "eventType": "custom.a", "debounceSecs": 10, "maxWaitSecs": 15 }),
    )
    .await;
    let base = runs::now_ms() - 120_000;
    let a = events::emit(&f.pool, custom("custom.a", json!({ "n": "A" })))
        .await
        .unwrap();
    set_at(&f, &a.id, base).await;
    events::process_at(&f.registry, base + 1_000).await.unwrap();
    let b = events::emit(&f.pool, custom("custom.a", json!({ "n": "B" })))
        .await
        .unwrap();
    set_at(&f, &b.id, base + 8_000).await;
    events::process_at(&f.registry, base + 9_000).await.unwrap();
    let c = events::emit(&f.pool, custom("custom.a", json!({ "n": "C" })))
        .await
        .unwrap();
    set_at(&f, &c.id, base + 12_000).await;
    hide(&f, &c.id).await;
    let d = events::emit(&f.pool, custom("custom.a", json!({ "n": "D" })))
        .await
        .unwrap();
    set_at(&f, &d.id, base + 17_000).await;
    hide(&f, &d.id).await;
    let made = events::process_at(&f.registry, base + 16_000)
        .await
        .unwrap();
    assert_eq!(made.len(), 1, "maxWait fires A, B at A + 15 s: {made:?}");
    commit(&f, &c.id).await;
    commit(&f, &d.id).await;
    events::process_at(&f.registry, base + 18_000)
        .await
        .unwrap();
    assert_eq!(
        outcome_of(&f, &c.id, "deb").await,
        Some(("debounced".to_string(), BURST_FIRED.to_string()))
    );
    assert_eq!(outcome_of(&f, &d.id, "deb").await.unwrap().0, "pending");
    events::process_at(&f.registry, base + 40_000)
        .await
        .unwrap();
    assert_eq!(outcome_of(&f, &d.id, "deb").await.unwrap().0, "started");
    assert_eq!(runs_of(&f, "deb").await.len(), 2);
}

/// Finding 3. A store at step 8 holds an outside event whose caller key
/// starts with the lowercase `external:`. Step 9 moves it like any other
/// raw key, so a redelivery of the same key finds it.
#[tokio::test]
async fn step_nine_moves_a_caller_key_that_starts_with_the_prefix() {
    let f = fixture().await;
    let ev = events::emit_external(&f.pool, custom("custom.a", json!({})))
        .await
        .unwrap();
    // As an older build stored it: the caller's own key, unprefixed.
    sqlx::query("UPDATE orch_events SET dedupe_key = 'external:abc' WHERE id = ?1")
        .bind(&ev.id)
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM orch_schema_version WHERE step >= 9")
        .execute(&f.pool)
        .await
        .unwrap();
    ax_orchestrator::recheck_schema(&f.pool).await.unwrap();
    let key: Option<String> =
        sqlx::query_scalar("SELECT dedupe_key FROM orch_events WHERE id = ?1")
            .bind(&ev.id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(key.as_deref(), Some("external:external:abc"));
    let again = events::emit_external(
        &f.pool,
        NewEvent {
            dedupe_key: Some("external:abc".into()),
            ..custom("custom.a", json!({}))
        },
    )
    .await
    .unwrap();
    assert_eq!(again.id, ev.id, "the redelivery made a second event");
}

/// Step 11 adds the record of the bursts that fired to a store at step 10;
/// its rows are kept.
#[tokio::test]
async fn step_eleven_adds_the_fired_bursts_and_keeps_the_rows() {
    let f = fixture().await;
    let ev = events::emit(&f.pool, custom("custom.a", json!({})))
        .await
        .unwrap();
    sqlx::query(
        "DROP TABLE orch_event_bursts;
         DELETE FROM orch_schema_version WHERE step >= 11",
    )
    .execute(&f.pool)
    .await
    .unwrap();
    assert_eq!(ax_orchestrator::schema_version(&f.pool).await.unwrap(), 10);
    ax_orchestrator::recheck_schema(&f.pool).await.unwrap();
    assert_eq!(
        ax_orchestrator::schema_version(&f.pool).await.unwrap(),
        ax_orchestrator::SCHEMA_VERSION
    );
    const { assert!(ax_orchestrator::SCHEMA_VERSION >= 11) };
    let bursts: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM orch_event_bursts")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(bursts, 0);
    assert_eq!(events::get(&f.pool, &ev.id).await.unwrap().id, ev.id);
}

// ---- Finding 1: the next fire times of a stored schedule ----

const HOUR: i64 = 3_600_000;
const MINUTE: i64 = 60_000;

fn record(trigger: serde_json::Value, missed: &str, next: Option<i64>) -> ScheduleRecord {
    ScheduleRecord {
        schedule: serde_json::from_value(json!({
            "id": "s", "agent": "site", "trigger": trigger, "missed": missed,
        }))
        .unwrap(),
        version: 1,
        enabled: true,
        next_run_at: next,
        last_run_at: None,
        last_fire: None,
    }
}

fn fire(at: i64, overdue: bool) -> NextFire {
    NextFire { at, overdue }
}

/// An hourly interval resumed at 10:00 fires at 11:00, 12:00; read at 10:20
/// or 10:21 it says so, not 11:20 or 11:21.
#[test]
fn an_interval_counts_from_its_stored_next_fire_time() {
    let resumed = 1_800_000_000_000;
    let every = record(
        json!({ "kind": "interval", "everySecs": 3600 }),
        "runOnce",
        Some(resumed + HOUR),
    );
    let want = vec![
        fire(resumed + HOUR, false),
        fire(resumed + 2 * HOUR, false),
        fire(resumed + 3 * HOUR, false),
    ];
    for read in [resumed + 20 * MINUTE, resumed + 21 * MINUTE] {
        assert_eq!(schedule::next_fires(&every, read, 3).unwrap(), want);
    }
    // The same times scheduleUpcoming lists.
    let window = schedule::upcoming(
        &[every],
        resumed + 20 * MINUTE,
        resumed + 20 * MINUTE,
        resumed + 3 * HOUR,
        None,
    )
    .unwrap();
    let listed: Vec<i64> = window.entries.iter().map(|e| e.at).collect();
    assert_eq!(listed, want.iter().map(|f| f.at).collect::<Vec<_>>());
}

/// An interval with a future startAt: the stored first time, however late
/// it is read.
#[test]
fn an_interval_with_a_future_start_follows_its_stored_first_time() {
    let saved = 1_800_000_000_000;
    let start = saved + 24 * HOUR;
    let mut every = record(
        json!({ "kind": "interval", "everySecs": 3600 }),
        "runOnce",
        None,
    );
    every.schedule.start_at = Some(start);
    let first = schedule::next_time(&every.schedule, saved)
        .unwrap()
        .unwrap();
    every.next_run_at = Some(first);
    let read = schedule::next_fires(&every, saved + 37 * MINUTE, 2).unwrap();
    assert_eq!(read, vec![fire(first, false), fire(first + HOUR, false)]);
}

/// A `once` whose time passed while ax was off fires once when the
/// scheduler runs (SPEC-09 C2): it is listed, overdue, not left out.
#[test]
fn a_once_whose_time_passed_is_listed_as_overdue() {
    let now = 1_800_000_000_000;
    let at = now - 10 * MINUTE;
    for missed in ["skip", "runOnce", "catchUp", "reschedule"] {
        let once = record(json!({ "kind": "once", "at": at }), missed, Some(at));
        assert_eq!(
            schedule::next_fires(&once, now, 5).unwrap(),
            vec![fire(at, true)],
            "{missed}"
        );
    }
}

/// An interval whose stored time passed long ago (ax was off): each missed
/// policy as the scheduler applies it on its next pass.
#[test]
fn an_overdue_interval_follows_its_missed_policy() {
    let now = 1_800_000_000_000;
    let stored = now - 5 * HOUR - 30 * MINUTE;
    let trigger = json!({ "kind": "interval", "everySecs": 3600 });
    // The passed times: stored + 0..=5 h; the last is now - 30 min.
    let last = stored + 5 * HOUR;
    let after = now - 1 + HOUR;
    let case = |missed: &str| {
        schedule::next_fires(&record(trigger.clone(), missed, Some(stored)), now, 4).unwrap()
    };
    assert_eq!(
        case("runOnce"),
        vec![
            fire(last, true),
            fire(after, false),
            fire(after + HOUR, false),
            fire(after + 2 * HOUR, false)
        ]
    );
    assert_eq!(
        case("catchUp"),
        vec![
            fire(last - 2 * HOUR, true),
            fire(last - HOUR, true),
            fire(last, true),
            fire(after, false)
        ]
    );
    let none_missed = vec![
        fire(after, false),
        fire(after + HOUR, false),
        fire(after + 2 * HOUR, false),
        fire(after + 3 * HOUR, false),
    ];
    assert_eq!(case("skip"), none_missed);
    let rescheduled: Vec<NextFire> = (1..=4).map(|n| fire(now + n * HOUR, false)).collect();
    assert_eq!(case("reschedule"), rescheduled);
}

/// A stored time that passed less than the grace ago still fires as it is.
#[test]
fn a_time_just_passed_is_overdue_and_the_next_ones_follow_it() {
    let now = 1_800_000_000_000;
    let stored = now - 30_000;
    let every = record(
        json!({ "kind": "interval", "everySecs": 3600 }),
        "skip",
        Some(stored),
    );
    assert_eq!(
        schedule::next_fires(&every, now, 2).unwrap(),
        vec![fire(stored, true), fire(stored + HOUR, false)]
    );
}

/// A paused schedule keeps the old answer: its times from now.
#[test]
fn a_paused_schedule_counts_from_now() {
    let now = 1_800_000_000_000;
    let mut every = record(
        json!({ "kind": "interval", "everySecs": 3600 }),
        "runOnce",
        Some(now - 5 * HOUR),
    );
    every.enabled = false;
    assert_eq!(
        schedule::next_fires(&every, now, 2).unwrap(),
        vec![fire(now + HOUR, false), fire(now + 2 * HOUR, false)]
    );
}

/// The overdue time is the one the scheduler fires, and the time after it
/// is the one it stores.
#[tokio::test]
async fn the_listed_times_are_the_ones_the_scheduler_fires() {
    let f = fixture().await;
    let every: Schedule = serde_json::from_value(json!({
        "id": "every", "agent": "site", "trigger": { "kind": "interval", "everySecs": 3600 }
    }))
    .unwrap();
    schedule::save(&f.registry, every, "gary").await.unwrap();
    schedule::set_enabled(&f.registry, "every", true, "gary")
        .await
        .unwrap();
    let now = runs::now_ms();
    sqlx::query("UPDATE orch_schedules SET next_run_at = ?1 WHERE id = 'every'")
        .bind(now - 2 * HOUR - 30 * MINUTE)
        .execute(&f.pool)
        .await
        .unwrap();
    let stored = schedule::get(&f.pool, "every").await.unwrap();
    let listed = schedule::next_fires(&stored, now, 2).unwrap();
    assert!(listed[0].overdue && !listed[1].overdue, "{listed:?}");
    let made = schedule::tick(&f.registry, now).await.unwrap();
    assert_eq!(made.len(), 1, "{made:?}");
    let after = schedule::get(&f.pool, "every").await.unwrap();
    assert_eq!(after.next_run_at, Some(listed[1].at));
}

//! Review 09 round 10: the upcoming times of a late interval follow the
//! plan the scheduler fires and `scheduleNext` lists (SPEC-09 U3, C2); a
//! failed debounced fire is put back even when its burst record cannot be
//! removed (SPEC-09 C3); and a late `catchUp` schedule with `catchUpLimit`
//! 0 names its own policy when it runs none of the missed times.

use ax_orchestrator::events::{self, NewEvent};
use ax_orchestrator::runs::{self, Run};
use ax_orchestrator::schedule::{self, NextFire, Schedule, ScheduleRecord};
use ax_orchestrator::{AgentDefinition, ModuleStatus, Registry, Scope};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

const HOUR: i64 = 3_600_000;
const MINUTE: i64 = 60_000;

struct Fixture {
    dir: tempfile::TempDir,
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

/// A registry on the fixture's files with the module from `module`.
async fn registry_on(
    dir: &std::path::Path,
    module: Arc<dyn ax_orchestrator::ModuleSource>,
) -> (SqlitePool, Registry) {
    let pool = open(dir.join("ax.db")).await;
    let registry = Registry::new(open(dir.join("global.db")).await, Some(pool.clone()))
        .with_module(module)
        .with_runtime("mock");
    (pool, registry)
}

async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let (pool, registry) = registry_on(dir.path(), Arc::new(ModuleStatus::on())).await;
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
        dir,
        pool,
        registry,
    }
}

/// Save `body` (with agent `site`) and resume it.
async fn active(f: &Fixture, body: serde_json::Value) {
    let mut full = json!({ "agent": "site", "prompt": "react", "overlap": "parallel",
        "maxConcurrent": 100 });
    for (key, value) in body.as_object().cloned().unwrap_or_default() {
        full[key] = value;
    }
    let schedule: Schedule = serde_json::from_value(full).unwrap();
    let id = schedule.id.clone();
    schedule::save(&f.registry, schedule, "gary").await.unwrap();
    schedule::set_enabled(&f.registry, &id, true, "gary")
        .await
        .unwrap();
}

async fn set_next(f: &Fixture, id: &str, at: i64) {
    sqlx::query("UPDATE orch_schedules SET next_run_at = ?1 WHERE id = ?2")
        .bind(at)
        .bind(id)
        .execute(&f.pool)
        .await
        .unwrap();
}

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

fn listed(upcoming: &schedule::Upcoming) -> Vec<i64> {
    upcoming.entries.iter().map(|e| e.at).collect()
}

/// The times `next_fires` lists that are not overdue.
fn on_time(fires: &[NextFire]) -> Vec<i64> {
    fires.iter().filter(|f| !f.overdue).map(|f| f.at).collect()
}

// ---- Finding 2: Upcoming follows the plan of a late interval ----

/// An hourly interval stored at 10:00 with `runOnce`, read at 13:20 (the
/// kill switch kept the scheduler from firing): `scheduleNext` says 13:00
/// overdue, then 14:19:59.999 and 15:19:59.999. Upcoming lists those two,
/// not 14:00 and 15:00, which never fire.
#[test]
fn upcoming_of_a_late_interval_lists_the_times_after_the_overdue_one() {
    let ten = 1_800_000_000_000;
    let now = ten + 3 * HOUR + 20 * MINUTE;
    let every = record(
        json!({ "kind": "interval", "everySecs": 3600 }),
        "runOnce",
        Some(ten),
    );
    let fires = schedule::next_fires(&every, now, 3).unwrap();
    assert_eq!(
        fires,
        vec![
            NextFire {
                at: ten + 3 * HOUR,
                overdue: true
            },
            NextFire {
                at: now - 1 + HOUR,
                overdue: false
            },
            NextFire {
                at: now - 1 + 2 * HOUR,
                overdue: false
            },
        ]
    );
    let window =
        schedule::upcoming(std::slice::from_ref(&every), now, now, now + 2 * HOUR, None).unwrap();
    assert_eq!(listed(&window), on_time(&fires));
}

/// Every missed policy of a late interval: Upcoming lists exactly the
/// times `scheduleNext` lists that are not overdue, also for a window that
/// starts later than now.
#[test]
fn upcoming_and_schedule_next_agree_for_every_missed_policy() {
    let ten = 1_800_000_000_000;
    let now = ten + 3 * HOUR + 20 * MINUTE;
    for missed in ["skip", "runOnce", "catchUp", "reschedule"] {
        let every = record(
            json!({ "kind": "interval", "everySecs": 3600 }),
            missed,
            Some(ten),
        );
        let fires = schedule::next_fires(&every, now, 8).unwrap();
        let window =
            schedule::upcoming(std::slice::from_ref(&every), now, now, now + 4 * HOUR, None)
                .unwrap();
        let want: Vec<i64> = on_time(&fires)
            .into_iter()
            .filter(|at| *at <= now + 4 * HOUR)
            .collect();
        assert_eq!(listed(&window), want, "{missed}");
        // A window from two hours on: the same plan, cut at its start.
        let later = schedule::upcoming(
            std::slice::from_ref(&every),
            now,
            now + 2 * HOUR,
            now + 4 * HOUR,
            None,
        )
        .unwrap();
        let want: Vec<i64> = on_time(&fires)
            .into_iter()
            .filter(|at| (now + 2 * HOUR..=now + 4 * HOUR).contains(at))
            .collect();
        assert_eq!(listed(&later), want, "{missed}");
    }
}

/// A late `once` lists nothing upcoming: its one time is overdue.
#[test]
fn upcoming_lists_no_overdue_once() {
    let now = 1_800_000_000_000;
    let at = now - 10 * MINUTE;
    let once = record(json!({ "kind": "once", "at": at }), "runOnce", Some(at));
    let window = schedule::upcoming(
        std::slice::from_ref(&once),
        now,
        at - HOUR,
        now + HOUR,
        None,
    )
    .unwrap();
    assert!(window.entries.is_empty(), "{:?}", window.entries);
}

/// With the kill switch on, the scheduler's pass fires nothing and keeps
/// the stored time; Upcoming already lists the time the pass after the
/// switch stores.
#[tokio::test]
async fn upcoming_lists_what_the_scheduler_stores_after_the_kill_switch() {
    let f = fixture().await;
    active(
        &f,
        json!({ "id": "every", "trigger": { "kind": "interval", "everySecs": 3600 },
            "missed": "runOnce" }),
    )
    .await;
    let now = runs::now_ms();
    set_next(&f, "every", now - 3 * HOUR - 20 * MINUTE).await;
    runs::set_kill_switch(&f.pool, true, "gary").await.unwrap();
    assert!(schedule::tick(&f.registry, now).await.unwrap().is_empty());
    let stored = schedule::get(&f.pool, "every").await.unwrap();
    assert_eq!(stored.next_run_at, Some(now - 3 * HOUR - 20 * MINUTE));
    let window = schedule::upcoming(
        std::slice::from_ref(&stored),
        now,
        now,
        now + 3 * HOUR,
        None,
    )
    .unwrap();
    runs::set_kill_switch(&f.pool, false, "gary").await.unwrap();
    let made = schedule::tick(&f.registry, now).await.unwrap();
    assert_eq!(made.len(), 1, "{made:?}");
    let after = schedule::get(&f.pool, "every").await.unwrap();
    assert_eq!(listed(&window).first().copied(), after.next_run_at);
}

// ---- Finding 3: a failed fire is put back even when its burst record stays ----

/// On for the first status read, off after it until `on` is set.
#[derive(Debug, Default)]
struct OffMidPass {
    reads: AtomicUsize,
    on: AtomicBool,
}

impl ax_orchestrator::ModuleSource for OffMidPass {
    fn status(&self) -> ModuleStatus {
        if self.on.load(Ordering::SeqCst) || self.reads.fetch_add(1, Ordering::SeqCst) == 0 {
            ModuleStatus::on()
        } else {
            ModuleStatus::off("switched off in Settings")
        }
    }
}

async fn pending_rows(f: &Fixture, schedule: &str) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM orch_event_pending WHERE schedule_id = ?1")
        .bind(schedule)
        .fetch_one(&f.pool)
        .await
        .unwrap()
}

async fn outcome_of(f: &Fixture, event: &str, schedule: &str) -> Option<String> {
    events::outcomes(&f.pool, event)
        .await
        .unwrap()
        .into_iter()
        .find(|o| o.schedule_id == schedule)
        .map(|o| o.outcome)
}

async fn runs_of(f: &Fixture, schedule: &str) -> Vec<Run> {
    runs::list_runs(&f.pool, None, Some(schedule), 10_000)
        .await
        .unwrap()
}

/// The fire of a debounced burst fails (the module went off) and the
/// removal of its burst record fails too. The fire is still put back, and
/// it fires once the module is on again.
#[tokio::test]
async fn a_failed_fire_is_put_back_when_its_burst_record_cannot_be_removed() {
    let f = fixture().await;
    active(
        &f,
        json!({ "id": "deb",
            "trigger": { "kind": "event", "eventType": "custom.a", "debounceSecs": 60 } }),
    )
    .await;
    let e = events::emit(
        &f.pool,
        NewEvent {
            r#type: "custom.a".into(),
            source: "watcher".into(),
            payload: json!({}),
            dedupe_key: None,
            causation_run: None,
        },
    )
    .await
    .unwrap();
    events::process_at(&f.registry, e.at + 1_000).await.unwrap();
    assert_eq!(pending_rows(&f, "deb").await, 1);
    sqlx::query(
        "CREATE TRIGGER keep_bursts BEFORE DELETE ON orch_event_bursts
         BEGIN SELECT RAISE(ABORT, 'the burst record cannot be removed'); END",
    )
    .execute(&f.pool)
    .await
    .unwrap();
    let switch = Arc::new(OffMidPass::default());
    let (_, flaky) = registry_on(f.dir.path(), switch.clone()).await;
    let stopped = events::process_at(&flaky, e.at + 61_000).await.unwrap_err();
    assert!(
        matches!(stopped, ax_orchestrator::Error::Disabled(_)),
        "the fire's own error, not the cleanup's: {stopped:?}"
    );
    assert_eq!(pending_rows(&f, "deb").await, 1, "put back");
    assert_eq!(
        outcome_of(&f, &e.id, "deb").await.as_deref(),
        Some("pending")
    );
    sqlx::query("DROP TRIGGER keep_bursts")
        .execute(&f.pool)
        .await
        .unwrap();
    switch.on.store(true, Ordering::SeqCst);
    let created = events::process_at(&flaky, e.at + 62_000).await.unwrap();
    assert_eq!(created.len(), 1, "{created:?}");
    assert_eq!(
        outcome_of(&f, &e.id, "deb").await.as_deref(),
        Some("started")
    );
    assert_eq!(runs_of(&f, "deb").await.len(), 1);
}

// ---- Finding 4: catchUp with catchUpLimit 0 names its own policy ----

/// `catchUpLimit` 0 is accepted (at most 50; the admin form takes 0 to 50)
/// and runs none of the missed times. The missed fire says so in the
/// schedule's own policy, not as `reschedule`.
#[tokio::test]
async fn a_late_catch_up_with_limit_zero_names_its_own_policy() {
    let f = fixture().await;
    active(
        &f,
        json!({ "id": "zero", "trigger": { "kind": "interval", "everySecs": 3600 },
            "missed": "catchUp", "catchUpLimit": 0 }),
    )
    .await;
    let now = runs::now_ms();
    set_next(&f, "zero", now - 2 * HOUR - 30 * MINUTE).await;
    let stored = schedule::get(&f.pool, "zero").await.unwrap();
    let fires = schedule::next_fires(&stored, now, 2).unwrap();
    assert!(fires.iter().all(|fire| !fire.overdue), "{fires:?}");
    assert!(schedule::tick(&f.registry, now).await.unwrap().is_empty());
    let last = schedule::get(&f.pool, "zero")
        .await
        .unwrap()
        .last_fire
        .unwrap();
    assert_eq!(last.outcome, "missed");
    assert!(!last.reason.contains("reschedule"), "{}", last.reason);
    assert!(
        last.reason
            .contains("the missed policy catchUp with catchUpLimit 0 runs none of them"),
        "{}",
        last.reason
    );
}

// ---- Round 11: the missed reason and the catchUpLimit 0 description ----

/// The `missed` reason does not guess why the fire times passed: ax or its
/// scheduler may not have run, or the kill switch held the fires.
#[tokio::test]
async fn a_missed_fire_names_every_cause_without_guessing_one() {
    let f = fixture().await;
    active(
        &f,
        json!({ "id": "late", "trigger": { "kind": "interval", "everySecs": 3600 },
            "missed": "skip" }),
    )
    .await;
    let now = runs::now_ms();
    set_next(&f, "late", now - 2 * HOUR - 30 * MINUTE).await;
    assert!(schedule::tick(&f.registry, now).await.unwrap().is_empty());
    let last = schedule::get(&f.pool, "late")
        .await
        .unwrap()
        .last_fire
        .unwrap();
    assert_eq!(last.outcome, "missed");
    assert!(!last.reason.contains("while ax was off"), "{}", last.reason);
    assert_eq!(
        last.reason,
        "3 fire time(s) passed without a fire (ax or its scheduler was not running, or the \
         kill switch was on); the missed policy skip runs none of them"
    );
}

/// `catchUpLimit` 0 reads as running none of the missed times, not as
/// "at most the last 0"; other limits keep their wording.
#[test]
fn a_catch_up_limit_of_zero_reads_as_none_in_words() {
    let of = |limit: u32| -> Schedule {
        serde_json::from_value(json!({
            "id": "s", "agent": "site", "prompt": "react",
            "trigger": { "kind": "interval", "everySecs": 3600 },
            "missed": "catchUp", "catchUpLimit": limit,
        }))
        .unwrap()
    };
    assert_eq!(
        ax_orchestrator::describe::missed(&of(0)),
        "If ax was off at a fire time: run none of the missed times."
    );
    assert_eq!(
        ax_orchestrator::describe::missed(&of(5)),
        "If ax was off at a fire time: run the missed times when back, at most the last 5."
    );
}

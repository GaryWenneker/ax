//! Review 09 round 11: a failed debounced fire's burst-record cleanup
//! removes only this claim's own record, never one another pass wrote after
//! the put back (SPEC-09 C3, U9); Upcoming never lists a time before now,
//! whatever `from` says (SPEC-09 U3); and a time less than the grace late
//! is listed overdue and fires whatever the missed policy (SPEC-09 C2).

use ax_orchestrator::events::{self, NewEvent};
use ax_orchestrator::runs::{self, Run};
use ax_orchestrator::schedule::{self, Schedule, ScheduleRecord};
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

/// Two schedulers on one database. Pass A's debounced fire fails (module
/// off) and is put back; before A's burst-record cleanup runs, pass B claims
/// the put-back row and records the burst as fired (simulated with a trigger
/// that does what B's claim transaction does). A's cleanup removes only its
/// own record, so B's stays and an event of that burst that becomes visible
/// late is `debounced`, not a second fire of the same burst.
#[tokio::test]
async fn cleanup_after_a_failed_fire_keeps_another_pass_burst_record() {
    let f = fixture().await;
    active(
        &f,
        json!({ "id": "deb",
            "trigger": { "kind": "event", "eventType": "custom.a", "debounceSecs": 60 } }),
    )
    .await;
    let new = || NewEvent {
        r#type: "custom.a".into(),
        source: "watcher".into(),
        payload: json!({}),
        dedupe_key: None,
        causation_run: None,
    };
    let e = events::emit(&f.pool, new()).await.unwrap();
    events::process_at(&f.registry, e.at + 1_000).await.unwrap();
    assert_eq!(pending_rows(&f, "deb").await, 1);
    // Pass B's claim, landing right after A's put back.
    sqlx::query(
        "CREATE TRIGGER pass_b AFTER INSERT ON orch_event_pending
         BEGIN
           DELETE FROM orch_event_pending WHERE schedule_id = NEW.schedule_id AND event_id = NEW.event_id;
           INSERT OR REPLACE INTO orch_event_bursts (schedule_id, event_id, first_at, deadline, fired_at)
             VALUES (NEW.schedule_id, NEW.event_id, NEW.first_at, NEW.deadline, 4242);
         END",
    )
    .execute(&f.pool)
    .await
    .unwrap();
    let switch = Arc::new(OffMidPass::default());
    let (_, flaky) = registry_on(f.dir.path(), switch.clone()).await;
    let _ = events::process_at(&flaky, e.at + 61_000).await.unwrap_err();
    sqlx::query("DROP TRIGGER pass_b")
        .execute(&f.pool)
        .await
        .unwrap();
    let b_record: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM orch_event_bursts WHERE schedule_id = 'deb' AND fired_at = 4242",
    )
    .fetch_one(&f.pool)
    .await
    .unwrap();
    // A late-visible event inside the burst B fired.
    let late = events::emit(&f.pool, new()).await.unwrap();
    sqlx::query("UPDATE orch_events SET at = ?1 WHERE id = ?2")
        .bind(e.at + 30_000)
        .bind(&late.id)
        .execute(&f.pool)
        .await
        .unwrap();
    events::process_at(&f.registry, e.at + 62_000)
        .await
        .unwrap();
    let late_outcome = outcome_of(&f, &late.id, "deb").await;
    assert_eq!(b_record, 1, "pass B's burst record was removed");
    assert_eq!(
        late_outcome.as_deref(),
        Some("debounced"),
        "late event opened a second fire"
    );
}

// ---- Finding 2: Upcoming never lists a time before now ----

fn record(id: &str, trigger: serde_json::Value, missed: &str, next: Option<i64>) -> ScheduleRecord {
    ScheduleRecord {
        schedule: serde_json::from_value(json!({
            "id": id, "agent": "site", "trigger": trigger, "missed": missed,
        }))
        .unwrap(),
        version: 1,
        enabled: true,
        next_run_at: next,
        last_run_at: None,
        last_fire: None,
    }
}

/// A `from` three hours back: an hourly cron lists its clock times from
/// now on, not the ones that already passed (and fired); an interval and a
/// once start where they did. The window end stays `to`.
#[test]
fn upcoming_with_a_from_in_the_past_starts_at_now() {
    let ten = 1_800_000_000_000;
    let now = ten + 20 * MINUTE;
    let cron = record(
        "cron",
        json!({ "kind": "cron", "expression": "0 * * * *" }),
        "skip",
        Some(ten + HOUR),
    );
    let every = record(
        "every",
        json!({ "kind": "interval", "everySecs": 3600 }),
        "skip",
        Some(ten + 40 * MINUTE),
    );
    let records = [cron, every];
    let window = schedule::upcoming(&records, now, ten - 3 * HOUR, now + 3 * HOUR, None).unwrap();
    let of = |id: &str| -> Vec<i64> {
        window
            .entries
            .iter()
            .filter(|e| e.schedule_id == id)
            .map(|e| e.at)
            .collect()
    };
    assert_eq!(of("cron"), vec![ten + HOUR, ten + 2 * HOUR, ten + 3 * HOUR]);
    assert_eq!(
        of("every"),
        vec![ten + 40 * MINUTE, ten + 100 * MINUTE, ten + 160 * MINUTE]
    );
    assert!(
        window.entries.iter().all(|e| e.at >= now),
        "{:?}",
        window.entries
    );
    // The same window from now lists the same times.
    let from_now = schedule::upcoming(&records, now, now, now + 3 * HOUR, None).unwrap();
    let at = |u: &schedule::Upcoming| u.entries.iter().map(|e| e.at).collect::<Vec<_>>();
    assert_eq!(at(&window), at(&from_now));
}

// ---- Finding 3: a time less than the grace late fires whatever the policy ----

/// A `skip` schedule whose stored time is 30 seconds late (less than the
/// 90-second grace): `scheduleNext` lists it overdue and the next pass
/// fires it.
#[tokio::test]
async fn a_skip_time_thirty_seconds_late_is_listed_overdue_and_fires() {
    let f = fixture().await;
    active(
        &f,
        json!({ "id": "every", "trigger": { "kind": "interval", "everySecs": 3600 },
            "missed": "skip" }),
    )
    .await;
    let now = runs::now_ms();
    set_next(&f, "every", now - 30_000).await;
    let stored = schedule::get(&f.pool, "every").await.unwrap();
    let fires = schedule::next_fires(&stored, now, 2).unwrap();
    assert_eq!(fires[0].at, now - 30_000, "{fires:?}");
    assert!(fires[0].overdue, "{fires:?}");
    let made = schedule::tick(&f.registry, now).await.unwrap();
    assert_eq!(made.len(), 1, "{made:?}");
    assert_eq!(runs_of(&f, "every").await.len(), 1);
}

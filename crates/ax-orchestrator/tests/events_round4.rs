//! Review 09 round 4 of the events engine: an event retried after a later
//! event of its burst was handled does not open a second fire (C3, U9); a
//! due pending fire refused by its window or hop limit is no last fire; and
//! a pending fire put back after an error does not outlive a pause, change
//! or delete that landed meanwhile.

use ax_orchestrator::events::{self, NewEvent};
use ax_orchestrator::runs::{self, Run};
use ax_orchestrator::schedule::{self, Schedule};
use ax_orchestrator::{AgentDefinition, ModuleStatus, Registry, Scope};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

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

/// A registry on the fixture's files with the module from `module`: another
/// process as far as the database can tell.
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

async fn save(f: &Fixture, id: &str, trigger: serde_json::Value, extra: serde_json::Value) {
    let mut body = json!({
        "id": id, "agent": "site", "prompt": "react", "overlap": "parallel",
        "maxConcurrent": 100, "trigger": trigger
    });
    for (key, value) in extra.as_object().cloned().unwrap_or_default() {
        body[key] = value;
    }
    let schedule: Schedule = serde_json::from_value(body).unwrap();
    schedule::save(&f.registry, schedule, "gary").await.unwrap();
}

async fn listen(f: &Fixture, id: &str, trigger: serde_json::Value) {
    save(f, id, trigger, json!({})).await;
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

async fn pending_rows(f: &Fixture, schedule: &str) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM orch_event_pending WHERE schedule_id = ?1")
        .bind(schedule)
        .fetch_one(&f.pool)
        .await
        .unwrap()
}

async fn set_claim(f: &Fixture, event: &str, claimed_at: i64) {
    sqlx::query("UPDATE orch_events SET claimed_at = ?1, processed_at = NULL WHERE id = ?2")
        .bind(claimed_at)
        .bind(event)
        .execute(&f.pool)
        .await
        .unwrap();
}

const LEASE_MS: i64 = events::CLAIM_LEASE_MS;

/// `event` is not visible to a pass yet: it was recorded late, with an
/// earlier time, by a process whose clock lags. Since review 09 round 8 an
/// event held by a live claim holds its burst back, so this is how an event
/// is still handled only after its burst fired.
async fn hide(f: &Fixture, event: &str) {
    sqlx::query("UPDATE orch_events SET processed_at = 0, claimed_at = NULL WHERE id = ?1")
        .bind(event)
        .execute(&f.pool)
        .await
        .unwrap();
}

// ---------------------------------------------------------------------------
// C3, U9: a retried event older than a handled one of its burst.
// ---------------------------------------------------------------------------

/// A burst E1, E2 on a debounced schedule. E1 is not visible yet; E2 is
/// handled and the burst fires with it. Then E1 is handled: a later event
/// of the schedule was already handled, so E1 is `debounced` and starts no
/// second fire.
#[tokio::test]
async fn a_retried_event_older_than_a_handled_one_of_its_burst_is_debounced() {
    let f = fixture().await;
    listen(
        &f,
        "deb",
        json!({ "kind": "event", "eventType": "custom.a", "debounceSecs": 60 }),
    )
    .await;
    let e1 = events::emit(&f.pool, custom("custom.a", json!({"n": 1})))
        .await
        .unwrap();
    let e2 = events::emit(&f.pool, custom("custom.a", json!({"n": 2})))
        .await
        .unwrap();
    // E1 is not visible yet (see `hide`).
    hide(&f, &e1.id).await;
    events::process_at(&f.registry, e2.at + 1_000)
        .await
        .unwrap();
    assert_eq!(outcome_of(&f, &e2.id, "deb").await.unwrap().0, "pending");
    let fired = events::process_at(&f.registry, e2.at + 61_000)
        .await
        .unwrap();
    assert_eq!(fired.len(), 1, "{fired:?}");
    // E1 becomes visible, with a claim whose lease ran out.
    set_claim(&f, &e1.id, runs::now_ms() - LEASE_MS - 1_000).await;
    let later = events::process_at(&f.registry, e2.at + 400_000)
        .await
        .unwrap();
    assert!(later.is_empty(), "{later:?}");
    assert_eq!(runs_of(&f, "deb").await.len(), 1, "one burst, one run");
    assert_eq!(pending_rows(&f, "deb").await, 0, "no second pending fire");
    assert_eq!(
        outcome_of(&f, &e1.id, "deb").await.unwrap(),
        (
            "debounced".to_string(),
            "a later event of the same schedule was already handled".to_string()
        )
    );
    assert_eq!(outcome_of(&f, &e2.id, "deb").await.unwrap().0, "started");
    assert!(events::get(&f.pool, &e1.id).await.unwrap().processed);
}

/// A later event refused for its own sake (here `too_deep`) never joined the
/// burst, so it does not hold back an older event handled after it: that one
/// still waits and fires.
#[tokio::test]
async fn a_later_event_refused_for_its_own_sake_does_not_hold_back_an_older_one() {
    let f = fixture().await;
    listen(
        &f,
        "deb",
        json!({ "kind": "event", "eventType": "custom.a", "debounceSecs": 60 }),
    )
    .await;
    let e1 = events::emit(&f.pool, custom("custom.a", json!({"n": 1})))
        .await
        .unwrap();
    let e2 = events::emit(&f.pool, custom("custom.a", json!({"n": 2})))
        .await
        .unwrap();
    // E2 was handled and refused on its own (as a pass does for an event at
    // maxDepth); E1's pass died and its lease ran out.
    sqlx::query(
        "INSERT INTO orch_event_outcomes (event_id, schedule_id, run_id, outcome, reason, at)
         VALUES (?1, 'deb', NULL, 'too_deep', 'deep', ?2)",
    )
    .bind(&e2.id)
    .bind(runs::now_ms())
    .execute(&f.pool)
    .await
    .unwrap();
    sqlx::query("UPDATE orch_events SET processed_at = ?1 WHERE id = ?2")
        .bind(runs::now_ms())
        .bind(&e2.id)
        .execute(&f.pool)
        .await
        .unwrap();
    set_claim(&f, &e1.id, runs::now_ms() - LEASE_MS - 1_000).await;
    events::process_at(&f.registry, e1.at + 1_000)
        .await
        .unwrap();
    assert_eq!(outcome_of(&f, &e1.id, "deb").await.unwrap().0, "pending");
    let fired = events::process_at(&f.registry, e1.at + 61_000)
        .await
        .unwrap();
    assert_eq!(fired.len(), 1, "{fired:?}");
    assert_eq!(outcome_of(&f, &e1.id, "deb").await.unwrap().0, "started");
}

/// Events handled in the order they came are unchanged: the earlier one
/// folds into the later one, which fires once.
#[tokio::test]
async fn a_burst_handled_in_order_still_folds_into_its_last_event() {
    let f = fixture().await;
    listen(
        &f,
        "deb",
        json!({ "kind": "event", "eventType": "custom.a", "debounceSecs": 60 }),
    )
    .await;
    let e1 = events::emit(&f.pool, custom("custom.a", json!({"n": 1})))
        .await
        .unwrap();
    let e2 = events::emit(&f.pool, custom("custom.a", json!({"n": 2})))
        .await
        .unwrap();
    events::process_at(&f.registry, e2.at + 1_000)
        .await
        .unwrap();
    let (outcome, reason) = outcome_of(&f, &e1.id, "deb").await.unwrap();
    assert_eq!(outcome, "debounced");
    assert_eq!(reason, format!("folded into the later event {}", e2.id));
    let fired = events::process_at(&f.registry, e2.at + 61_000)
        .await
        .unwrap();
    assert_eq!(fired.len(), 1, "{fired:?}");
    assert_eq!(fired[0].trigger_ref.as_deref(), Some(e2.id.as_str()));
}

// ---------------------------------------------------------------------------
// The last fire of a due pending fire that is refused.
// ---------------------------------------------------------------------------

/// A debounced fire refused at its deadline by the startAt/endAt window, or
/// by a hop limit lowered behind the save's back, is stored for the event
/// only, as for an event without debounce: it is no last fire.
#[tokio::test]
async fn a_due_pending_fire_refused_by_its_window_or_depth_is_no_last_fire() {
    // Outside the window: endAt passes during the quiet period.
    let f = fixture().await;
    let now = runs::now_ms();
    save(
        &f,
        "deb",
        json!({ "kind": "event", "eventType": "custom.a", "debounceSecs": 60 }),
        json!({ "endAt": now + 30_000 }),
    )
    .await;
    schedule::set_enabled(&f.registry, "deb", true, "gary")
        .await
        .unwrap();
    let e = events::emit(&f.pool, custom("custom.a", json!({})))
        .await
        .unwrap();
    events::process_at(&f.registry, e.at + 1_000).await.unwrap();
    assert!(events::process_at(&f.registry, e.at + 61_000)
        .await
        .unwrap()
        .is_empty());
    assert_eq!(
        outcome_of(&f, &e.id, "deb").await.unwrap().0,
        "outside_window"
    );
    let record = schedule::get(&f.pool, "deb").await.unwrap();
    assert_eq!(record.last_fire, None, "{record:?}");

    // Too deep: maxDepth drops to 0 in the stored body (a racing write that
    // skipped the save's cleanup), so the pending fire meets it at its
    // deadline.
    let f = fixture().await;
    listen(
        &f,
        "deb",
        json!({ "kind": "event", "eventType": "custom.a", "debounceSecs": 60 }),
    )
    .await;
    let e = events::emit(&f.pool, custom("custom.a", json!({})))
        .await
        .unwrap();
    events::process_at(&f.registry, e.at + 1_000).await.unwrap();
    let mut body = schedule::get(&f.pool, "deb").await.unwrap().schedule;
    body.trigger = serde_json::from_value(
        json!({ "kind": "event", "eventType": "custom.a", "debounceSecs": 60, "maxDepth": 0 }),
    )
    .unwrap();
    sqlx::query("UPDATE orch_schedules SET body = ?1 WHERE id = 'deb'")
        .bind(serde_json::to_string(&body).unwrap())
        .execute(&f.pool)
        .await
        .unwrap();
    assert!(events::process_at(&f.registry, e.at + 61_000)
        .await
        .unwrap()
        .is_empty());
    assert_eq!(outcome_of(&f, &e.id, "deb").await.unwrap().0, "too_deep");
    let record = schedule::get(&f.pool, "deb").await.unwrap();
    assert_eq!(record.last_fire, None, "{record:?}");
}

// ---------------------------------------------------------------------------
// A pending fire put back after an error.
// ---------------------------------------------------------------------------

/// On for the first status read. On the second, which comes from the fire
/// of a pending fire the pass already took, the schedule `deb` is paused
/// from another process and the module reads off from then on, until `on`
/// is set.
#[derive(Debug)]
struct PauseMidFire {
    dir: std::path::PathBuf,
    reads: AtomicUsize,
    on: AtomicBool,
}

impl ax_orchestrator::ModuleSource for PauseMidFire {
    fn status(&self) -> ModuleStatus {
        if self.on.load(Ordering::SeqCst) {
            return ModuleStatus::on();
        }
        match self.reads.fetch_add(1, Ordering::SeqCst) {
            0 => ModuleStatus::on(),
            1 => {
                let dir = self.dir.clone();
                std::thread::spawn(move || {
                    tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .unwrap()
                        .block_on(async {
                            let (_, other) = registry_on(&dir, Arc::new(ModuleStatus::on())).await;
                            schedule::set_enabled(&other, "deb", false, "gary")
                                .await
                                .unwrap();
                        });
                })
                .join()
                .unwrap();
                ModuleStatus::off("switched off in Settings")
            }
            _ => ModuleStatus::off("switched off in Settings"),
        }
    }
}

/// A pass takes a due pending fire; the module goes off before the run is
/// made, and the schedule is paused meanwhile. The fire is not put back:
/// the event is `refused` as paused, and resuming the schedule with the
/// module on again starts nothing.
#[tokio::test]
async fn a_pending_fire_paused_while_its_fire_failed_is_not_put_back() {
    let f = fixture().await;
    listen(
        &f,
        "deb",
        json!({ "kind": "event", "eventType": "custom.a", "debounceSecs": 60 }),
    )
    .await;
    let e = events::emit(&f.pool, custom("custom.a", json!({})))
        .await
        .unwrap();
    events::process_at(&f.registry, e.at + 1_000).await.unwrap();
    assert_eq!(outcome_of(&f, &e.id, "deb").await.unwrap().0, "pending");
    let switch = Arc::new(PauseMidFire {
        dir: f.dir.path().to_path_buf(),
        reads: AtomicUsize::new(0),
        on: AtomicBool::new(false),
    });
    let (_, flaky) = registry_on(f.dir.path(), switch.clone()).await;
    let stopped = events::process_at(&flaky, e.at + 61_000).await.unwrap_err();
    assert!(
        matches!(stopped, ax_orchestrator::Error::Disabled(_)),
        "{stopped:?}"
    );
    assert!(
        !schedule::get(&f.pool, "deb").await.unwrap().enabled,
        "paused meanwhile"
    );
    assert_eq!(pending_rows(&f, "deb").await, 0, "not put back");
    assert_eq!(
        outcome_of(&f, &e.id, "deb").await.unwrap(),
        (
            "refused".to_string(),
            "the schedule was paused before it fired".to_string()
        )
    );
    // The module is on again and the schedule resumed: nothing fires.
    switch.on.store(true, Ordering::SeqCst);
    schedule::set_enabled(&f.registry, "deb", true, "gary")
        .await
        .unwrap();
    let created = events::process_at(&flaky, e.at + 62_000).await.unwrap();
    assert!(created.is_empty(), "{created:?}");
    assert!(runs_of(&f, "deb").await.is_empty());
}

/// The same failure without a change in between still puts the fire back,
/// and it fires once the module is on again.
#[tokio::test]
async fn a_pending_fire_whose_fire_failed_is_put_back_when_nothing_changed() {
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
    let f = fixture().await;
    listen(
        &f,
        "deb",
        json!({ "kind": "event", "eventType": "custom.a", "debounceSecs": 60 }),
    )
    .await;
    let e = events::emit(&f.pool, custom("custom.a", json!({})))
        .await
        .unwrap();
    events::process_at(&f.registry, e.at + 1_000).await.unwrap();
    let switch = Arc::new(OffMidPass::default());
    let (_, flaky) = registry_on(f.dir.path(), switch.clone()).await;
    assert!(events::process_at(&flaky, e.at + 61_000).await.is_err());
    assert_eq!(pending_rows(&f, "deb").await, 1, "put back");
    assert_eq!(outcome_of(&f, &e.id, "deb").await.unwrap().0, "pending");
    switch.on.store(true, Ordering::SeqCst);
    let created = events::process_at(&flaky, e.at + 62_000).await.unwrap();
    assert_eq!(created.len(), 1, "{created:?}");
    assert_eq!(outcome_of(&f, &e.id, "deb").await.unwrap().0, "started");
}

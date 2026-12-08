//! Review 09 round 5 of the events engine: a retried event whose own burst
//! ended before a later event came fires on its own (C3, U9); a fire that
//! failed while a newer burst took the schedule's row is no `pending` for
//! ever (C7); and a waiting fire keeps its event through the retention, or
//! says so when the event is gone.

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

async fn set_at(f: &Fixture, event: &str, at: i64) {
    sqlx::query("UPDATE orch_events SET at = ?1 WHERE id = ?2")
        .bind(at)
        .bind(event)
        .execute(&f.pool)
        .await
        .unwrap();
}

/// The run `event` started for `schedule`.
async fn run_of(f: &Fixture, event: &str, schedule: &str) -> Run {
    runs_of(f, schedule)
        .await
        .into_iter()
        .find(|run| run.trigger_ref.as_deref() == Some(event))
        .unwrap_or_else(|| panic!("no run for event {event}"))
}

// ---------------------------------------------------------------------------
// C3, U9: a retried event is held back only by a later event of its burst.
// ---------------------------------------------------------------------------

/// Two bursts ten minutes apart on a schedule with a 60 s debounce. E1 is
/// not visible yet; E2 is handled and its burst fires. Then E1 is handled:
/// E2 came long after E1's quiet period, so it never joined E1's burst. That burst ended on its own and fires now, with
/// E1's payload: two bursts, two runs.
#[tokio::test]
async fn a_retried_event_of_an_earlier_separate_burst_fires_on_its_own() {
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
    let t2 = e1.at + 600_000;
    set_at(&f, &e2.id, t2).await;
    // E1 is not visible yet (see `hide`).
    hide(&f, &e1.id).await;
    events::process_at(&f.registry, t2 + 1_000).await.unwrap();
    let fired = events::process_at(&f.registry, t2 + 61_000).await.unwrap();
    assert_eq!(fired.len(), 1, "{fired:?}");
    // E1 becomes visible, with a claim whose lease ran out.
    set_claim(&f, &e1.id, runs::now_ms() - LEASE_MS - 1_000).await;
    let later = events::process_at(&f.registry, t2 + 120_000).await.unwrap();
    assert_eq!(later.len(), 1, "E1's own burst fires: {later:?}");
    assert_eq!(runs_of(&f, "deb").await.len(), 2, "two bursts, two runs");
    assert_eq!(pending_rows(&f, "deb").await, 0);
    assert_eq!(outcome_of(&f, &e1.id, "deb").await.unwrap().0, "started");
    assert_eq!(outcome_of(&f, &e2.id, "deb").await.unwrap().0, "started");
    let run = run_of(&f, &e1.id, "deb").await;
    assert!(run.prompt.contains(r#"{"n":1}"#), "{}", run.prompt);
    // A further pass changes nothing.
    let again = events::process_at(&f.registry, t2 + 400_000).await.unwrap();
    assert!(again.is_empty(), "{again:?}");
}

/// The same, but E2's burst still waits when E1 is retried. E1's burst fires
/// at once with E1's payload; E2's waiting fire is left alone and fires at
/// its own deadline.
#[tokio::test]
async fn a_retried_event_of_an_earlier_burst_leaves_the_waiting_fire_of_a_newer_one_alone() {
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
    let t2 = e1.at + 600_000;
    set_at(&f, &e2.id, t2).await;
    set_claim(&f, &e1.id, runs::now_ms()).await;
    events::process_at(&f.registry, t2 + 1_000).await.unwrap();
    assert_eq!(outcome_of(&f, &e2.id, "deb").await.unwrap().0, "pending");
    set_claim(&f, &e1.id, runs::now_ms() - LEASE_MS - 1_000).await;
    let retried = events::process_at(&f.registry, t2 + 30_000).await.unwrap();
    assert_eq!(retried.len(), 1, "{retried:?}");
    assert_eq!(retried[0].trigger_ref.as_deref(), Some(e1.id.as_str()));
    assert!(retried[0].prompt.contains(r#"{"n":1}"#));
    assert_eq!(outcome_of(&f, &e1.id, "deb").await.unwrap().0, "started");
    assert_eq!(pending_rows(&f, "deb").await, 1, "E2 still waits");
    assert_eq!(outcome_of(&f, &e2.id, "deb").await.unwrap().0, "pending");
    let fired = events::process_at(&f.registry, t2 + 61_000).await.unwrap();
    assert_eq!(fired.len(), 1, "{fired:?}");
    assert_eq!(fired[0].trigger_ref.as_deref(), Some(e2.id.as_str()));
    assert_eq!(runs_of(&f, "deb").await.len(), 2);
}

/// A later event that came within the debounce of the retried one (here at
/// the very end of it) joined its burst: the retried event is `debounced`
/// and fires nothing of its own.
#[tokio::test]
async fn a_retried_event_whose_burst_a_later_event_joined_is_still_debounced() {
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
    let t2 = e1.at + 60_000;
    set_at(&f, &e2.id, t2).await;
    hide(&f, &e1.id).await;
    events::process_at(&f.registry, t2 + 1_000).await.unwrap();
    let fired = events::process_at(&f.registry, t2 + 61_000).await.unwrap();
    assert_eq!(fired.len(), 1, "{fired:?}");
    set_claim(&f, &e1.id, runs::now_ms() - LEASE_MS - 1_000).await;
    let later = events::process_at(&f.registry, t2 + 120_000).await.unwrap();
    assert!(later.is_empty(), "{later:?}");
    assert_eq!(runs_of(&f, "deb").await.len(), 1, "one burst, one run");
    assert_eq!(pending_rows(&f, "deb").await, 0);
    assert_eq!(
        outcome_of(&f, &e1.id, "deb").await.unwrap(),
        (
            "debounced".to_string(),
            "a later event of the same schedule was already handled".to_string()
        )
    );
}

// ---------------------------------------------------------------------------
// C7: a failed fire that a newer burst keeps from being put back.
// ---------------------------------------------------------------------------

/// On for the first status read. On the second, which comes from the fire
/// of a pending fire the pass already took, another process handles a new
/// event (a new burst, which takes the schedule's row) and the module reads
/// off from then on, until `on` is set.
#[derive(Debug)]
struct NewBurstMidFire {
    dir: std::path::PathBuf,
    reads: AtomicUsize,
    on: AtomicBool,
}

impl ax_orchestrator::ModuleSource for NewBurstMidFire {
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
                            let (pool, other) =
                                registry_on(&dir, Arc::new(ModuleStatus::on())).await;
                            events::emit(&pool, custom("custom.a", json!({"n": 2})))
                                .await
                                .unwrap();
                            events::process_at(&other, runs::now_ms()).await.unwrap();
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

/// A due pending fire E1 is taken; while its fire is made, another process
/// handles E2, a new burst that takes the schedule's row, and the fire then
/// fails (the module went off). The row cannot be put back, so E1 is
/// `refused` with why, not `pending` for ever; E2's burst fires as usual.
#[tokio::test]
async fn a_failed_fire_a_newer_burst_keeps_from_being_put_back_is_refused() {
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
    // E1 came two minutes ago: its quiet period is over.
    let t1 = runs::now_ms() - 120_000;
    set_at(&f, &e1.id, t1).await;
    events::process_at(&f.registry, t1 + 1_000).await.unwrap();
    assert_eq!(outcome_of(&f, &e1.id, "deb").await.unwrap().0, "pending");
    let switch = Arc::new(NewBurstMidFire {
        dir: f.dir.path().to_path_buf(),
        reads: AtomicUsize::new(0),
        on: AtomicBool::new(false),
    });
    let (_, flaky) = registry_on(f.dir.path(), switch.clone()).await;
    assert!(events::process_at(&flaky, runs::now_ms()).await.is_err());
    let (outcome, reason) = outcome_of(&f, &e1.id, "deb").await.unwrap();
    assert_eq!(outcome, "refused", "{reason}");
    assert!(
        reason.starts_with("the fire failed (")
            && reason.ends_with(") and a later event of the schedule now waits"),
        "{reason}"
    );
    assert!(reason.contains("switched off in Settings"), "{reason}");
    switch.on.store(true, Ordering::SeqCst);
    let fired = events::process_at(&flaky, runs::now_ms() + 61_000)
        .await
        .unwrap();
    assert_eq!(fired.len(), 1, "{fired:?}");
    assert!(fired[0].prompt.contains(r#"{"n":2}"#));
    assert_eq!(runs_of(&f, "deb").await.len(), 1);
    assert_eq!(pending_rows(&f, "deb").await, 0);
    assert_eq!(outcome_of(&f, &e1.id, "deb").await.unwrap().0, "refused");
}

// ---------------------------------------------------------------------------
// The event of a waiting fire.
// ---------------------------------------------------------------------------

/// The retention runs while a debounced fire still waits (the scheduler was
/// down past the event's retention window). The event the fire waits on is
/// kept, and the fire happens once a pass takes it.
#[tokio::test]
async fn the_retention_keeps_the_event_of_a_waiting_fire() {
    let f = fixture().await;
    listen(
        &f,
        "deb",
        json!({ "kind": "event", "eventType": "custom.a", "debounceSecs": 86400,
            "maxAgeSecs": 604800 }),
    )
    .await;
    let e1 = events::emit(&f.pool, custom("custom.a", json!({"n": 1})))
        .await
        .unwrap();
    events::process_at(&f.registry, e1.at + 1_000)
        .await
        .unwrap();
    assert_eq!(outcome_of(&f, &e1.id, "deb").await.unwrap().0, "pending");
    // Two days on: the event is processed and older than a 1 day window.
    set_at(&f, &e1.id, runs::now_ms() - 2 * 86_400_000).await;
    sqlx::query(
        "UPDATE orch_event_pending SET first_at = first_at - 172800000,
            last_at = last_at - 172800000, deadline = deadline - 172800000",
    )
    .execute(&f.pool)
    .await
    .unwrap();
    let pruned = runs::prune(&f.pool, runs::now_ms() - 86_400_000)
        .await
        .unwrap();
    assert_eq!(pruned.events, 0, "{pruned:?}");
    assert!(events::get(&f.pool, &e1.id).await.is_ok());
    let fired = events::process_at(&f.registry, runs::now_ms())
        .await
        .unwrap();
    assert_eq!(fired.len(), 1, "{fired:?}");
    assert_eq!(outcome_of(&f, &e1.id, "deb").await.unwrap().0, "started");
    let record = schedule::get(&f.pool, "deb").await.unwrap();
    assert!(record.last_fire.is_some());
    // Once its fire is made, the retention takes the event as any other.
    let pruned = runs::prune(&f.pool, runs::now_ms() - 86_400_000)
        .await
        .unwrap();
    assert_eq!(pruned.events, 1, "{pruned:?}");
}

/// A waiting fire whose event was removed anyway is not dropped in silence:
/// the event's outcome says it was removed before it fired.
#[tokio::test]
async fn a_waiting_fire_whose_event_was_removed_is_refused_with_why() {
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
    events::process_at(&f.registry, e1.at + 1_000)
        .await
        .unwrap();
    assert_eq!(outcome_of(&f, &e1.id, "deb").await.unwrap().0, "pending");
    sqlx::query("DELETE FROM orch_events WHERE id = ?1")
        .bind(&e1.id)
        .execute(&f.pool)
        .await
        .unwrap();
    let fired = events::process_at(&f.registry, e1.at + 61_000)
        .await
        .unwrap();
    assert!(fired.is_empty(), "{fired:?}");
    assert_eq!(pending_rows(&f, "deb").await, 0);
    assert_eq!(
        outcome_of(&f, &e1.id, "deb").await.unwrap(),
        (
            "refused".to_string(),
            "the event was removed before it fired".to_string()
        )
    );
}

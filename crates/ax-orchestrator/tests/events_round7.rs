//! Review 09 round 7 of the events engine: a backlog over the pass limit
//! keeps one burst one run (SPEC-09 C3, U9), a retried event counts its
//! cooldown only from runs that came before it (C6), and a fire refused
//! because the kill switch turned on during the pass waits instead of being
//! `refused` for good.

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

/// A fixture whose registry reads the module from `module`, made from the
/// fixture's directory.
async fn fixture_with(
    module: impl FnOnce(&std::path::Path) -> Arc<dyn ax_orchestrator::ModuleSource>,
) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(dir.path().join("ax.db")).await;
    let registry = Registry::new(open(dir.path().join("global.db")).await, Some(pool.clone()))
        .with_module(module(dir.path()))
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

async fn fixture() -> Fixture {
    fixture_with(|_| Arc::new(ModuleStatus::on())).await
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

async fn set_claim(f: &Fixture, event: &str, claimed_at: i64) {
    sqlx::query("UPDATE orch_events SET claimed_at = ?1, processed_at = NULL WHERE id = ?2")
        .bind(claimed_at)
        .bind(event)
        .execute(&f.pool)
        .await
        .unwrap();
}

/// (claimed_at, processed_at) of `event`.
async fn claim_of(f: &Fixture, event: &str) -> (Option<i64>, Option<i64>) {
    sqlx::query_as("SELECT claimed_at, processed_at FROM orch_events WHERE id = ?1")
        .bind(event)
        .fetch_one(&f.pool)
        .await
        .unwrap()
}

/// The event the pending fire of `schedule` waits on.
async fn pending_of(f: &Fixture, schedule: &str) -> Option<String> {
    sqlx::query_scalar("SELECT event_id FROM orch_event_pending WHERE schedule_id = ?1")
        .bind(schedule)
        .fetch_optional(&f.pool)
        .await
        .unwrap()
}

/// A burst of 250 events (debounce 60 s, all within 25 s) that waited while
/// the scheduler was behind: the first pass handles 200 of them and must not
/// fire the burst yet, as the other 50 belong to it. The second pass handles
/// those and fires the burst once, with the last payload.
#[tokio::test]
async fn a_backlog_over_the_pass_limit_keeps_one_burst_one_run() {
    let f = fixture().await;
    listen(
        &f,
        "deb",
        json!({ "kind": "event", "eventType": "custom.a", "debounceSecs": 60 }),
    )
    .await;
    let mut ids = Vec::new();
    for n in 0..250 {
        let e = events::emit(&f.pool, custom("custom.a", json!({ "n": n })))
            .await
            .unwrap();
        ids.push(e.id);
    }
    let t0 = runs::now_ms();
    for (i, id) in ids.iter().enumerate() {
        set_at(&f, id, t0 + i as i64 * 100).await;
    }
    events::process_at(&f.registry, t0 + 200_000).await.unwrap();
    assert!(
        runs_of(&f, "deb").await.is_empty(),
        "the burst fired before its last 50 events were handled"
    );
    events::process_at(&f.registry, t0 + 201_000).await.unwrap();
    events::process_at(&f.registry, t0 + 400_000).await.unwrap();
    let all = runs_of(&f, "deb").await;
    assert_eq!(all.len(), 1, "one burst of 250 events starts one run");
    assert_eq!(all[0].trigger_ref.as_deref(), Some(ids[249].as_str()));
    let last = outcome_of(&f, &ids[249], "deb").await.unwrap();
    assert_eq!(last.0, "started", "{last:?}");
    for (n, id) in ids[..249].iter().enumerate() {
        let got = outcome_of(&f, id, "deb").await.unwrap();
        assert_eq!(got.0, "debounced", "event #{n}: {got:?}");
    }
}

/// A burst whose deadline is before every event still waiting in the
/// backlog cannot get another event: it fires in the pass that did not
/// drain the backlog.
#[tokio::test]
async fn a_burst_due_before_the_remaining_backlog_fires_in_the_same_pass() {
    let f = fixture().await;
    listen(
        &f,
        "deb",
        json!({ "kind": "event", "eventType": "custom.a", "debounceSecs": 60 }),
    )
    .await;
    let burst = events::emit(&f.pool, custom("custom.a", json!({ "n": 0 })))
        .await
        .unwrap();
    let t0 = burst.at;
    for n in 0..250 {
        let e = events::emit(&f.pool, custom("custom.b", json!({ "n": n })))
            .await
            .unwrap();
        set_at(&f, &e.id, t0 + 100_000 + n * 100).await;
    }
    events::process_at(&f.registry, t0 + 200_000).await.unwrap();
    let all = runs_of(&f, "deb").await;
    assert_eq!(all.len(), 1, "the due burst fires in the first pass");
    assert_eq!(all[0].trigger_ref.as_deref(), Some(burst.id.as_str()));
    let remaining: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM orch_events WHERE processed_at IS NULL")
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert!(remaining > 0, "the pass left a backlog");
}

/// A non-debounced schedule with cooldown 60 s. E1 (t0) is claimed by a
/// pass that dies; E2 (t0 + 600 s) is handled and starts a run. E1, taken
/// again after the lease, came 600 s before that run: no run came within
/// 60 s before it, so it starts.
#[tokio::test]
async fn a_retried_event_counts_its_cooldown_only_from_earlier_runs() {
    let f = fixture().await;
    listen(
        &f,
        "cool",
        json!({ "kind": "event", "eventType": "custom.a", "cooldownSecs": 60 }),
    )
    .await;
    let e1 = events::emit(&f.pool, custom("custom.a", json!({"n": 1})))
        .await
        .unwrap();
    let e2 = events::emit(&f.pool, custom("custom.a", json!({"n": 2})))
        .await
        .unwrap();
    let t0 = e1.at;
    set_at(&f, &e2.id, t0 + 600_000).await;
    set_claim(&f, &e1.id, runs::now_ms()).await;
    events::process_at(&f.registry, t0 + 601_000).await.unwrap();
    assert_eq!(outcome_of(&f, &e2.id, "cool").await.unwrap().0, "started");
    set_claim(&f, &e1.id, runs::now_ms() - events::CLAIM_LEASE_MS - 1_000).await;
    events::process_at(&f.registry, t0 + 602_000).await.unwrap();
    let got = outcome_of(&f, &e1.id, "cool").await.unwrap();
    assert_eq!(got.0, "started", "E1 retried: {got:?}");
    assert_eq!(runs_of(&f, "cool").await.len(), 2);
}

/// In order, an event 20 s after the one that started a run is still inside
/// the cooldown of 60 s, with 40 s left.
#[tokio::test]
async fn an_event_in_order_within_the_cooldown_is_refused_with_the_time_left() {
    let f = fixture().await;
    listen(
        &f,
        "cool",
        json!({ "kind": "event", "eventType": "custom.a", "cooldownSecs": 60 }),
    )
    .await;
    let e1 = events::emit(&f.pool, custom("custom.a", json!({"n": 1})))
        .await
        .unwrap();
    let e2 = events::emit(&f.pool, custom("custom.a", json!({"n": 2})))
        .await
        .unwrap();
    let t0 = e1.at;
    set_at(&f, &e2.id, t0 + 20_000).await;
    events::process_at(&f.registry, t0 + 21_000).await.unwrap();
    assert_eq!(outcome_of(&f, &e1.id, "cool").await.unwrap().0, "started");
    let got = outcome_of(&f, &e2.id, "cool").await.unwrap();
    assert_eq!(got.0, "cooldown", "{got:?}");
    assert!(got.1.contains("(40000 ms left)"), "{got:?}");
}

/// A module that is on, and turns the kill switch on (through another
/// connection, as another process would) at the second read after it is
/// armed: the pass's first look at the module passed, and the run creation
/// of the fire is next.
#[derive(Debug)]
struct KillMidPass {
    dir: std::path::PathBuf,
    armed: AtomicBool,
    reads: AtomicUsize,
}

impl ax_orchestrator::ModuleSource for KillMidPass {
    fn status(&self) -> ModuleStatus {
        if self.armed.load(Ordering::SeqCst) && self.reads.fetch_add(1, Ordering::SeqCst) == 1 {
            self.armed.store(false, Ordering::SeqCst);
            let dir = self.dir.clone();
            std::thread::spawn(move || {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap()
                    .block_on(async {
                        let pool = open(dir.join("ax.db")).await;
                        runs::set_kill_switch(&pool, true, "gary").await.unwrap();
                    });
            })
            .join()
            .unwrap();
        }
        ModuleStatus::on()
    }
}

async fn kill_fixture() -> (Fixture, Arc<KillMidPass>) {
    let mut kept = None;
    let f = fixture_with(|dir| {
        let module = Arc::new(KillMidPass {
            dir: dir.to_path_buf(),
            armed: AtomicBool::new(false),
            reads: AtomicUsize::new(0),
        });
        kept = Some(module.clone());
        module
    })
    .await;
    (f, kept.unwrap())
}

/// An event whose fire is refused because the kill switch turned on during
/// the pass is no `refused`: the pass stops, the claim is dropped, and once
/// the switch is off the event starts its run.
#[tokio::test]
async fn an_event_fire_stopped_by_the_kill_switch_mid_pass_waits() {
    let (f, module) = kill_fixture().await;
    listen(
        &f,
        "now",
        json!({ "kind": "event", "eventType": "custom.a" }),
    )
    .await;
    let e = events::emit(&f.pool, custom("custom.a", json!({"n": 1})))
        .await
        .unwrap();
    module.armed.store(true, Ordering::SeqCst);
    let pass = events::process_at(&f.registry, e.at + 1_000).await;
    assert!(
        runs::kill_switch(&f.pool).await.unwrap(),
        "the switch turned on"
    );
    assert!(pass.is_err(), "the pass stops: {pass:?}");
    assert_eq!(outcome_of(&f, &e.id, "now").await, None);
    assert_eq!(claim_of(&f, &e.id).await, (None, None));
    runs::set_kill_switch(&f.pool, false, "gary").await.unwrap();
    events::process_at(&f.registry, e.at + 2_000).await.unwrap();
    let got = outcome_of(&f, &e.id, "now").await.unwrap();
    assert_eq!(got.0, "started", "{got:?}");
    assert_eq!(runs_of(&f, "now").await.len(), 1);
}

/// A debounced fire stopped by the kill switch during the pass is put back
/// and fires once the switch is off.
#[tokio::test]
async fn a_debounced_fire_stopped_by_the_kill_switch_mid_pass_is_put_back() {
    let (f, module) = kill_fixture().await;
    listen(
        &f,
        "deb",
        json!({ "kind": "event", "eventType": "custom.a", "debounceSecs": 60 }),
    )
    .await;
    let e = events::emit(&f.pool, custom("custom.a", json!({"n": 1})))
        .await
        .unwrap();
    events::process_at(&f.registry, e.at + 1_000).await.unwrap();
    assert_eq!(pending_of(&f, "deb").await.as_deref(), Some(e.id.as_str()));
    module.armed.store(true, Ordering::SeqCst);
    let pass = events::process_at(&f.registry, e.at + 61_000).await;
    assert!(
        runs::kill_switch(&f.pool).await.unwrap(),
        "the switch turned on"
    );
    assert!(pass.is_err(), "the pass stops: {pass:?}");
    assert_eq!(pending_of(&f, "deb").await.as_deref(), Some(e.id.as_str()));
    assert_eq!(outcome_of(&f, &e.id, "deb").await.unwrap().0, "pending");
    runs::set_kill_switch(&f.pool, false, "gary").await.unwrap();
    events::process_at(&f.registry, e.at + 62_000)
        .await
        .unwrap();
    let got = outcome_of(&f, &e.id, "deb").await.unwrap();
    assert_eq!(got.0, "started", "{got:?}");
    assert_eq!(runs_of(&f, "deb").await.len(), 1);
}

//! Review 09 round 6 of the events engine: an event handled after its own
//! burst already fired without it starts no second run for that burst
//! (SPEC-09 C3, U9).

use ax_orchestrator::events::{self, NewEvent};
use ax_orchestrator::runs::{self, Run};
use ax_orchestrator::schedule::{self, Schedule};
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
        _dir: dir,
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

async fn set_claim(f: &Fixture, event: &str, claimed_at: i64) {
    sqlx::query("UPDATE orch_events SET claimed_at = ?1, processed_at = NULL WHERE id = ?2")
        .bind(claimed_at)
        .bind(event)
        .execute(&f.pool)
        .await
        .unwrap();
}

const LEASE_MS: i64 = events::CLAIM_LEASE_MS;

async fn set_at(f: &Fixture, event: &str, at: i64) {
    sqlx::query("UPDATE orch_events SET at = ?1 WHERE id = ?2")
        .bind(at)
        .bind(event)
        .execute(&f.pool)
        .await
        .unwrap();
}

/// D and E are one burst (E 30 s after D, debounce 60 s). The pass that took
/// E stalls (or dies); another pass handles D and then F, ten minutes later:
/// F's handling fires the ended row, which holds D's burst without E. When E
/// is handled again, its burst already fired: E is `debounced`, and the burst
/// keeps its one run.
async fn one_burst_one_run(newer_waits: bool) {
    let f = fixture().await;
    listen(
        &f,
        "deb",
        json!({ "kind": "event", "eventType": "custom.a", "debounceSecs": 60 }),
    )
    .await;
    let d = events::emit(&f.pool, custom("custom.a", json!({"n": "d"})))
        .await
        .unwrap();
    let e = events::emit(&f.pool, custom("custom.a", json!({"n": "e"})))
        .await
        .unwrap();
    let fe = events::emit(&f.pool, custom("custom.a", json!({"n": "f"})))
        .await
        .unwrap();
    let t0 = d.at;
    set_at(&f, &e.id, t0 + 30_000).await;
    let tf = t0 + 600_000;
    set_at(&f, &fe.id, tf).await;
    set_claim(&f, &e.id, runs::now_ms()).await;
    events::process_at(&f.registry, tf + 1_000).await.unwrap();
    if !newer_waits {
        events::process_at(&f.registry, tf + 61_000).await.unwrap();
    }
    set_claim(&f, &e.id, runs::now_ms() - LEASE_MS - 1_000).await;
    events::process_at(&f.registry, tf + 62_000).await.unwrap();
    events::process_at(&f.registry, tf + 200_000).await.unwrap();
    let (outcome, reason) = outcome_of(&f, &e.id, "deb").await.unwrap();
    assert_eq!(outcome, "debounced");
    assert_eq!(reason, "its burst already fired without it");
    assert_eq!(outcome_of(&f, &fe.id, "deb").await.unwrap().0, "started");
    let all = runs_of(&f, "deb").await;
    let burst: Vec<_> = all
        .iter()
        .filter(|r| r.trigger_ref.as_deref() != Some(fe.id.as_str()))
        .map(|r| (r.trigger_ref.clone(), r.prompt.contains(r#""n":"e""#)))
        .collect();
    assert_eq!(
        burst.len(),
        1,
        "burst D+E should start one run, got {burst:?}"
    );
}

#[tokio::test]
async fn an_event_whose_burst_fired_without_it_while_a_newer_burst_waits_is_debounced() {
    one_burst_one_run(true).await;
}

#[tokio::test]
async fn an_event_whose_burst_fired_without_it_after_the_newer_burst_fired_is_debounced() {
    one_burst_one_run(false).await;
}

/// In order, an event that comes within the debounce after a fire that
/// maxWait cut short starts a new burst: the round-6 rule holds only for an
/// event handled late.
#[tokio::test]
async fn an_event_after_a_fire_cut_by_max_wait_starts_a_new_burst() {
    let f = fixture().await;
    listen(
        &f,
        "deb",
        json!({ "kind": "event", "eventType": "custom.a", "debounceSecs": 60, "maxWaitSecs": 90 }),
    )
    .await;
    let a = events::emit(&f.pool, custom("custom.a", json!({"n": "a"})))
        .await
        .unwrap();
    let t0 = a.at;
    events::process_at(&f.registry, t0 + 1_000).await.unwrap();
    let b = events::emit(&f.pool, custom("custom.a", json!({"n": "b"})))
        .await
        .unwrap();
    set_at(&f, &b.id, t0 + 50_000).await;
    events::process_at(&f.registry, t0 + 51_000).await.unwrap();
    // maxWait ends the burst at t0 + 90 s with B's payload.
    let fired = events::process_at(&f.registry, t0 + 91_000).await.unwrap();
    assert_eq!(fired.len(), 1, "{fired:?}");
    let c = events::emit(&f.pool, custom("custom.a", json!({"n": "c"})))
        .await
        .unwrap();
    set_at(&f, &c.id, t0 + 100_000).await;
    events::process_at(&f.registry, t0 + 101_000).await.unwrap();
    assert_eq!(outcome_of(&f, &c.id, "deb").await.unwrap().0, "pending");
    let again = events::process_at(&f.registry, t0 + 161_000).await.unwrap();
    assert_eq!(again.len(), 1, "{again:?}");
    assert_eq!(outcome_of(&f, &c.id, "deb").await.unwrap().0, "started");
    assert_eq!(runs_of(&f, "deb").await.len(), 2);
}

//! Review 09 round 8 of the events engine: the sources are not read while
//! the kill switch is on, so a change made meanwhile never starts a run once
//! it is off (SPEC-09 C11, U8), and a waiting burst does not fire while an
//! event that may still join it is unhandled, also when another pass holds
//! that event (C3, U9).

use ax_orchestrator::events::{self, NewEvent};
use ax_orchestrator::runs::{self, Run};
use ax_orchestrator::schedule::{self, Schedule};
use ax_orchestrator::sources;
use ax_orchestrator::{AgentDefinition, ModuleStatus, Registry, Scope};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;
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
        dir,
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

/// Another pass holds a claim on `event`, taken at `claimed_at`.
async fn set_claim(f: &Fixture, event: &str, claimed_at: Option<i64>) {
    sqlx::query("UPDATE orch_events SET claimed_at = ?1, processed_at = NULL WHERE id = ?2")
        .bind(claimed_at)
        .bind(event)
        .execute(&f.pool)
        .await
        .unwrap();
}

/// The event the pending fire of `schedule` waits on.
async fn pending_of(f: &Fixture, schedule: &str) -> Option<String> {
    sqlx::query_scalar("SELECT event_id FROM orch_event_pending WHERE schedule_id = ?1")
        .bind(schedule)
        .fetch_optional(&f.pool)
        .await
        .unwrap()
}

async fn count_events(f: &Fixture, kind: &str) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM orch_events WHERE type = ?1")
        .bind(kind)
        .fetch_one(&f.pool)
        .await
        .unwrap()
}

/// A project store with a spec table the sources read, a schedule that
/// listens to `spec.updated`, and the source positions recorded.
async fn spec_fixture() -> Fixture {
    let f = fixture().await;
    sqlx::query(
        "CREATE TABLE spec_revisions (spec_id TEXT, version INTEGER, status TEXT, source TEXT)",
    )
    .execute(&f.pool)
    .await
    .unwrap();
    listen(
        &f,
        "specs",
        json!({ "kind": "event", "eventType": "spec.updated" }),
    )
    .await;
    // The first poll only records the positions.
    assert!(sources::poll(&f.pool, f.dir.path())
        .await
        .unwrap()
        .is_empty());
    f
}

async fn write_spec(f: &Fixture, id: &str) {
    sqlx::query("INSERT INTO spec_revisions VALUES (?1, 1, 'draft', 'edit')")
        .bind(id)
        .execute(&f.pool)
        .await
        .unwrap();
}

/// A spec written while the kill switch is on becomes no event: a service
/// tick then does not read the sources, and turning the switch off moves
/// them to now, so the tick after that starts nothing for it (SPEC-09 C11,
/// U8).
#[tokio::test]
async fn a_source_change_while_the_kill_switch_is_on_starts_nothing_after_it_is_off() {
    let f = spec_fixture().await;
    runs::set_kill_switch(&f.pool, true, "gary").await.unwrap();
    write_spec(&f, "while-killed").await;
    // A service tick while the switch is on: poll, then process.
    let seen = sources::poll(&f.pool, f.dir.path()).await.unwrap();
    assert!(
        seen.is_empty(),
        "the sources were read while the kill switch was on"
    );
    assert!(events::process(&f.registry).await.unwrap().is_empty());
    runs::set_kill_switch(&f.pool, false, "gary").await.unwrap();
    // The next tick, after the switch is off.
    assert!(sources::poll(&f.pool, f.dir.path())
        .await
        .unwrap()
        .is_empty());
    assert!(events::process(&f.registry).await.unwrap().is_empty());
    assert_eq!(count_events(&f, "spec.updated").await, 0);
    assert!(runs_of(&f, "specs").await.is_empty());
}

/// Guard: once the switch is off and the positions are recorded again, a
/// spec written still becomes an event that starts a run.
#[tokio::test]
async fn a_source_change_after_the_kill_switch_is_off_still_starts_a_run() {
    let f = spec_fixture().await;
    runs::set_kill_switch(&f.pool, true, "gary").await.unwrap();
    assert!(sources::poll(&f.pool, f.dir.path())
        .await
        .unwrap()
        .is_empty());
    runs::set_kill_switch(&f.pool, false, "gary").await.unwrap();
    // The first tick after the switch is off records the positions.
    assert!(sources::poll(&f.pool, f.dir.path())
        .await
        .unwrap()
        .is_empty());
    write_spec(&f, "after-off").await;
    let seen = sources::poll(&f.pool, f.dir.path()).await.unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].r#type, "spec.updated");
    let made = events::process(&f.registry).await.unwrap();
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].trigger_ref.as_deref(), Some(seen[0].id.as_str()));
}

/// A burst {D} waits (debounce 10 s) and E, 5 s after D, belongs to it.
/// Returns (base, D, E) with D handled and E still unhandled.
async fn burst_with_unhandled(f: &Fixture) -> (i64, String, String) {
    listen(
        f,
        "deb",
        json!({ "kind": "event", "eventType": "custom.a", "debounceSecs": 10 }),
    )
    .await;
    let base = runs::now_ms() - 60_000;
    let d = events::emit(&f.pool, custom("custom.a", json!({ "n": "D" })))
        .await
        .unwrap();
    set_at(f, &d.id, base).await;
    events::process_at(&f.registry, base + 1_000).await.unwrap();
    assert_eq!(pending_of(f, "deb").await.as_deref(), Some(d.id.as_str()));
    let e = events::emit(&f.pool, custom("custom.a", json!({ "n": "E" })))
        .await
        .unwrap();
    set_at(f, &e.id, base + 5_000).await;
    (base, d.id, e.id)
}

/// Two processes on one store. Process A holds a live claim on E and is
/// about to fold it into the waiting burst {D}. Process B's pass after D's
/// deadline does not see E (it is claimed), but E is unhandled and older
/// than that deadline, so the burst waits for it. Once A folds E, the burst
/// {D, E} starts one run, with E's payload (SPEC-09 C3, U9).
#[tokio::test]
async fn a_burst_waits_for_an_event_another_pass_holds() {
    let f = fixture().await;
    let (base, d, e) = burst_with_unhandled(&f).await;
    set_claim(&f, &e, Some(runs::now_ms())).await;
    // B's pass: D's deadline (base + 10 s) has passed.
    assert!(events::process_at(&f.registry, base + 11_000)
        .await
        .unwrap()
        .is_empty());
    assert!(runs_of(&f, "deb").await.is_empty());
    assert_eq!(pending_of(&f, "deb").await.as_deref(), Some(d.as_str()));
    // A folds E (simulated: its claim is dropped and a pass handles E).
    set_claim(&f, &e, None).await;
    events::process_at(&f.registry, base + 11_000)
        .await
        .unwrap();
    assert_eq!(pending_of(&f, "deb").await.as_deref(), Some(e.as_str()));
    let made = events::process_at(&f.registry, base + 30_000)
        .await
        .unwrap();
    assert_eq!(made.len(), 1);
    let all = runs_of(&f, "deb").await;
    assert_eq!(all.len(), 1, "one burst {{D, E}} must start one run");
    assert_eq!(all[0].trigger_ref.as_deref(), Some(e.as_str()));
    assert_eq!(
        outcome_of(&f, &d, "deb").await.map(|(outcome, _)| outcome),
        Some("debounced".into())
    );
    assert_eq!(
        outcome_of(&f, &e, "deb").await.map(|(outcome, _)| outcome),
        Some("started".into())
    );
}

/// A claim left by a pass that died holds the burst back for at most the
/// lease: once it ran out, the next pass takes the event, folds it, and the
/// burst starts one run with its payload.
#[tokio::test]
async fn a_dead_claim_holds_a_burst_back_for_the_lease_only() {
    let f = fixture().await;
    let (base, d, e) = burst_with_unhandled(&f).await;
    set_claim(&f, &e, Some(runs::now_ms() - events::CLAIM_LEASE_MS - 1)).await;
    // The pass takes E again, folds it, and fires the burst once it is due.
    assert!(events::process_at(&f.registry, base + 11_000)
        .await
        .unwrap()
        .is_empty());
    assert_eq!(pending_of(&f, "deb").await.as_deref(), Some(e.as_str()));
    events::process_at(&f.registry, base + 30_000)
        .await
        .unwrap();
    let all = runs_of(&f, "deb").await;
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].trigger_ref.as_deref(), Some(e.as_str()));
    assert_eq!(
        outcome_of(&f, &d, "deb").await.map(|(outcome, _)| outcome),
        Some("debounced".into())
    );
}

/// Guard: with no event left unhandled, a due burst fires as before.
#[tokio::test]
async fn a_due_burst_fires_once_the_backlog_is_drained() {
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
    assert!(events::process_at(&f.registry, base + 1_000)
        .await
        .unwrap()
        .is_empty());
    let made = events::process_at(&f.registry, base + 11_000)
        .await
        .unwrap();
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].trigger_ref.as_deref(), Some(d.id.as_str()));
}

/// Guard: an unhandled event that came after a burst's deadline cannot join
/// it, so it does not hold the burst back, claimed or not.
#[tokio::test]
async fn an_event_after_the_deadline_does_not_hold_a_burst_back() {
    let f = fixture().await;
    let (base, d, e) = burst_with_unhandled(&f).await;
    // E came after D's deadline (base + 10 s) and another pass holds it.
    set_at(&f, &e, base + 20_000).await;
    set_claim(&f, &e, Some(runs::now_ms())).await;
    let made = events::process_at(&f.registry, base + 11_000)
        .await
        .unwrap();
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].trigger_ref.as_deref(), Some(d.as_str()));
}

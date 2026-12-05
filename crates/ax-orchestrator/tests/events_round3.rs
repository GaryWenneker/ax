//! Review 09 round 3 of the events engine: a pending debounced fire past
//! `maxAgeSecs` expires (finding 1); a schedule change, delete or pause
//! drops its pending fire (finding 2); an event is claimed with a lease, so
//! a process that dies while handling it leaves it to the next pass (U9,
//! finding 3); the waiting reason names a readable time (finding 5); the
//! `fromRun` and `correlation` filters take an id prefix (U5); and a refused
//! last fire says what to do (`notFiring`, U7).

use ax_orchestrator::events::{self, NewEvent};
use ax_orchestrator::runs::{self, NewRun, Run};
use ax_orchestrator::schedule::{self, Schedule};
use ax_orchestrator::{AgentDefinition, Error, ModuleStatus, Registry, Scope};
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

/// A registry on the fixture's files with the module as `module` says:
/// another process as far as the database can tell.
async fn registry_on(dir: &std::path::Path, module: ModuleStatus) -> (SqlitePool, Registry) {
    let pool = open(dir.join("ax.db")).await;
    let registry = Registry::new(open(dir.join("global.db")).await, Some(pool.clone()))
        .with_module(Arc::new(module))
        .with_runtime("mock");
    (pool, registry)
}

async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let (pool, registry) = registry_on(dir.path(), ModuleStatus::on()).await;
    for id in ["site", "docs"] {
        let definition: AgentDefinition = serde_json::from_value(json!({
            "id": id, "name": id, "vendor": "mock",
            "permissions": { "filesystem": "write", "network": "any" } }))
        .unwrap();
        registry
            .create(Scope::Project, definition, "gary")
            .await
            .unwrap();
        registry.set_enabled(id, true).await.unwrap();
    }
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

const DAY: i64 = 86_400_000;

/// The claim lease of an event: 5 minutes.
const LEASE_MS: i64 = events::CLAIM_LEASE_MS;

// ---------------------------------------------------------------------------
// Finding 1: a pending debounced fire past maxAgeSecs expires.
// ---------------------------------------------------------------------------

/// A debounced event waits; the module is off for three days. When the
/// scheduler comes back, the pending fire is far past `maxAgeSecs`: it is
/// `expired`, per event and as the schedule's last fire, and no run starts.
#[tokio::test]
async fn a_pending_fire_past_max_age_after_the_module_was_off_expires() {
    let f = fixture().await;
    listen(
        &f,
        "deb",
        json!({ "kind": "event", "eventType": "custom.x", "debounceSecs": 60, "maxAgeSecs": 3600 }),
    )
    .await;
    let e = events::emit(&f.pool, custom("custom.x", json!({})))
        .await
        .unwrap();
    events::process_at(&f.registry, e.at + 1_000).await.unwrap();
    assert_eq!(
        outcome_of(&f, &e.id, "deb").await.unwrap().0,
        "pending",
        "the event waits for its quiet period"
    );
    // The module is off: a pass is refused and changes nothing.
    let (_, off) = registry_on(f.dir.path(), ModuleStatus::off("switched off")).await;
    assert!(events::process_at(&off, e.at + 61_000).await.is_err());
    assert_eq!(pending_rows(&f, "deb").await, 1);
    // Three days later the module is on again.
    let created = events::process_at(&f.registry, e.at + 3 * DAY)
        .await
        .unwrap();
    assert!(created.is_empty(), "{created:?}");
    assert!(runs_of(&f, "deb").await.is_empty());
    let (outcome, reason) = outcome_of(&f, &e.id, "deb").await.unwrap();
    assert_eq!(outcome, "expired", "{reason}");
    assert!(reason.contains("maxAgeSecs is 3600"), "{reason}");
    let fire = schedule::get(&f.pool, "deb")
        .await
        .unwrap()
        .last_fire
        .expect("the expired fire is the last fire");
    assert_eq!(fire.outcome, "expired", "{fire:?}");
    assert_eq!(fire.run_id, None);
    assert_eq!(
        pending_rows(&f, "deb").await,
        0,
        "the pending row is dropped"
    );
}

/// The kill switch holds every pass back; once it is off two days later, the
/// pending fire is past `maxAgeSecs` and expires.
#[tokio::test]
async fn a_pending_fire_past_max_age_after_the_kill_switch_expires() {
    let f = fixture().await;
    listen(
        &f,
        "deb",
        json!({ "kind": "event", "eventType": "custom.x", "debounceSecs": 60, "maxAgeSecs": 3600 }),
    )
    .await;
    let e = events::emit(&f.pool, custom("custom.x", json!({})))
        .await
        .unwrap();
    events::process_at(&f.registry, e.at + 1_000).await.unwrap();
    runs::set_kill_switch(&f.pool, true, "gary").await.unwrap();
    assert!(events::process_at(&f.registry, e.at + 61_000)
        .await
        .unwrap()
        .is_empty());
    runs::set_kill_switch(&f.pool, false, "gary").await.unwrap();
    let created = events::process_at(&f.registry, e.at + 2 * DAY)
        .await
        .unwrap();
    assert!(created.is_empty(), "{created:?}");
    assert!(runs_of(&f, "deb").await.is_empty());
    assert_eq!(outcome_of(&f, &e.id, "deb").await.unwrap().0, "expired");
    assert_eq!(
        schedule::get(&f.pool, "deb")
            .await
            .unwrap()
            .last_fire
            .map(|fire| fire.outcome)
            .as_deref(),
        Some("expired")
    );
}

/// In normal operation the deadline itself is exempt: a quiet period longer
/// than `maxAgeSecs` fires at its deadline (review 09 M1), and a pass a
/// little late (within `maxAgeSecs` of the deadline) still fires.
#[tokio::test]
async fn a_pending_fire_within_max_age_of_its_deadline_still_fires() {
    let f = fixture().await;
    listen(
        &f,
        "deb",
        json!({ "kind": "event", "eventType": "custom.x", "debounceSecs": 600, "maxAgeSecs": 60 }),
    )
    .await;
    let e = events::emit(&f.pool, custom("custom.x", json!({})))
        .await
        .unwrap();
    events::process_at(&f.registry, e.at + 1_000).await.unwrap();
    // The deadline is e.at + 600 s; the pass comes 30 s after it.
    let created = events::process_at(&f.registry, e.at + 630_000)
        .await
        .unwrap();
    assert_eq!(created.len(), 1, "{created:?}");
    assert_eq!(outcome_of(&f, &e.id, "deb").await.unwrap().0, "started");
}

// ---------------------------------------------------------------------------
// Finding 2: a schedule change, delete or pause drops its pending fire.
// ---------------------------------------------------------------------------

/// Listen with a 60 s debounce on `custom.a`, and leave one event pending.
async fn pending_fire(f: &Fixture) -> events::Event {
    listen(
        f,
        "deb",
        json!({ "kind": "event", "eventType": "custom.a", "debounceSecs": 60 }),
    )
    .await;
    let e = events::emit(&f.pool, custom("custom.a", json!({"k": "1"})))
        .await
        .unwrap();
    events::process_at(&f.registry, e.at + 1_000).await.unwrap();
    assert_eq!(outcome_of(f, &e.id, "deb").await.unwrap().0, "pending");
    e
}

#[tokio::test]
async fn a_changed_schedule_drops_its_pending_fire() {
    let f = fixture().await;
    let e = pending_fire(&f).await;
    // The owner changes the trigger to another type and a filter.
    save(
        &f,
        "deb",
        json!({ "kind": "event", "eventType": "custom.b", "filter": {"k": "2"}, "debounceSecs": 60 }),
        json!({}),
    )
    .await;
    assert!(schedule::get(&f.pool, "deb").await.unwrap().enabled);
    assert_eq!(pending_rows(&f, "deb").await, 0);
    let (outcome, reason) = outcome_of(&f, &e.id, "deb").await.unwrap();
    assert_eq!(outcome, "refused");
    assert_eq!(reason, "the schedule was changed before it fired");
    let created = events::process_at(&f.registry, e.at + 62_000)
        .await
        .unwrap();
    assert!(created.is_empty(), "{created:?}");
    assert!(runs_of(&f, "deb").await.is_empty());
}

/// A save that changes another field (the prompt) is a change too; a save of
/// the same body is no change and keeps the pending fire.
#[tokio::test]
async fn any_change_of_the_body_drops_the_pending_fire_and_the_same_body_keeps_it() {
    let f = fixture().await;
    let e = pending_fire(&f).await;
    save(
        &f,
        "deb",
        json!({ "kind": "event", "eventType": "custom.a", "debounceSecs": 60 }),
        json!({}),
    )
    .await;
    assert_eq!(
        pending_rows(&f, "deb").await,
        1,
        "the same body changes nothing"
    );
    save(
        &f,
        "deb",
        json!({ "kind": "event", "eventType": "custom.a", "debounceSecs": 60 }),
        json!({ "prompt": "react differently" }),
    )
    .await;
    assert_eq!(pending_rows(&f, "deb").await, 0);
    assert_eq!(outcome_of(&f, &e.id, "deb").await.unwrap().0, "refused");
}

#[tokio::test]
async fn a_deleted_schedule_drops_its_pending_fire_and_keeps_the_outcome() {
    let f = fixture().await;
    let e = pending_fire(&f).await;
    schedule::delete(&f.registry, "deb", "gary").await.unwrap();
    assert_eq!(pending_rows(&f, "deb").await, 0);
    events::process_at(&f.registry, e.at + 62_000)
        .await
        .unwrap();
    events::process_at(&f.registry, e.at + 10 * DAY)
        .await
        .unwrap();
    let (outcome, reason) = outcome_of(&f, &e.id, "deb").await.unwrap();
    assert_eq!(outcome, "refused");
    assert_eq!(reason, "the schedule was deleted before it fired");
    let detail = events::detail(&f.pool, &e.id).await.unwrap();
    let row = detail
        .rows
        .iter()
        .find(|row| row.schedule_id == "deb")
        .expect("the outcome row stays");
    assert_eq!(row.outcome, "refused");
    assert!(row.recorded);
    assert_eq!(row.agent, None, "the schedule is gone");
}

/// Deleted and created again under the same id, listening to another type:
/// the old event does not fire the new schedule.
#[tokio::test]
async fn a_schedule_created_again_under_the_same_id_does_not_inherit_the_pending_fire() {
    let f = fixture().await;
    let e = pending_fire(&f).await;
    schedule::delete(&f.registry, "deb", "gary").await.unwrap();
    listen(
        &f,
        "deb",
        json!({ "kind": "event", "eventType": "custom.other" }),
    )
    .await;
    let created = events::process_at(&f.registry, e.at + 62_000)
        .await
        .unwrap();
    assert!(created.is_empty(), "{created:?}");
    assert!(runs_of(&f, "deb").await.is_empty());
    assert_eq!(outcome_of(&f, &e.id, "deb").await.unwrap().0, "refused");
}

#[tokio::test]
async fn a_paused_schedule_drops_its_pending_fire() {
    let f = fixture().await;
    let e = pending_fire(&f).await;
    schedule::set_enabled(&f.registry, "deb", false, "gary")
        .await
        .unwrap();
    assert_eq!(pending_rows(&f, "deb").await, 0);
    let (outcome, reason) = outcome_of(&f, &e.id, "deb").await.unwrap();
    assert_eq!(outcome, "refused");
    assert_eq!(reason, "the schedule was paused before it fired");
    // Resumed before the deadline: the dropped fire does not come back.
    schedule::set_enabled(&f.registry, "deb", true, "gary")
        .await
        .unwrap();
    let created = events::process_at(&f.registry, e.at + 62_000)
        .await
        .unwrap();
    assert!(created.is_empty(), "{created:?}");
}

/// A change that lands between a pass's claim of the pending fire and the
/// fire itself: the fire checks the event type and the filter against the
/// schedule as it is now, and refuses.
#[tokio::test]
async fn a_due_pending_fire_checks_the_current_type_and_filter() {
    for changed in [
        json!({ "kind": "event", "eventType": "custom.b", "debounceSecs": 60 }),
        json!({ "kind": "event", "eventType": "custom.a", "filter": {"k": "2"}, "debounceSecs": 60 }),
    ] {
        let f = fixture().await;
        let e = pending_fire(&f).await;
        // The body as a racing save leaves it, without the save's cleanup.
        let mut body = schedule::get(&f.pool, "deb").await.unwrap().schedule;
        body.trigger = serde_json::from_value(changed.clone()).unwrap();
        sqlx::query("UPDATE orch_schedules SET body = ?1 WHERE id = 'deb'")
            .bind(serde_json::to_string(&body).unwrap())
            .execute(&f.pool)
            .await
            .unwrap();
        let created = events::process_at(&f.registry, e.at + 62_000)
            .await
            .unwrap();
        assert!(created.is_empty(), "{changed}: {created:?}");
        let (outcome, reason) = outcome_of(&f, &e.id, "deb").await.unwrap();
        assert_eq!(outcome, "refused", "{changed}");
        assert_eq!(reason, "the schedule was changed before it fired");
        assert_eq!(pending_rows(&f, "deb").await, 0);
    }
}

// ---------------------------------------------------------------------------
// Finding 3 (U9): an event is claimed with a lease.
// ---------------------------------------------------------------------------

async fn set_claim(f: &Fixture, event: &str, claimed_at: i64) {
    sqlx::query("UPDATE orch_events SET claimed_at = ?1, processed_at = NULL WHERE id = ?2")
        .bind(claimed_at)
        .bind(event)
        .execute(&f.pool)
        .await
        .unwrap();
}

/// What a process that died while handling an event leaves behind: the
/// claim (older than the lease), no `processed_at`, the outcome of one
/// schedule, and the run of another whose outcome it did not store. The next
/// pass finishes the rest: no second run, no outcome stored twice.
#[tokio::test]
async fn an_event_whose_handler_died_is_finished_by_the_next_pass_once() {
    let f = fixture().await;
    for id in ["done", "half", "todo"] {
        listen(&f, id, json!({ "kind": "event", "eventType": "custom.a" })).await;
    }
    let e = events::emit(&f.pool, custom("custom.a", json!({})))
        .await
        .unwrap();
    // "done": its run and its outcome were stored.
    let new_run = |schedule: &str| NewRun {
        agent_id: "site".into(),
        prompt: "react".into(),
        trigger_kind: "custom.a".into(),
        trigger_ref: Some(e.id.clone()),
        schedule_id: Some(schedule.into()),
        idempotency_key: Some(format!("event:{schedule}:{}", e.id)),
        correlation_id: Some(e.correlation_id.clone()),
        ..NewRun::default()
    };
    let done = runs::create_run(&f.registry, new_run("done"))
        .await
        .unwrap();
    let stored = events::EventOutcome {
        event_id: e.id.clone(),
        schedule_id: "done".into(),
        run_id: Some(done.id.clone()),
        outcome: "started".into(),
        reason: format!("run {} is queued", done.id),
        at: 1,
    };
    events::record_outcome(&f.pool, &stored).await.unwrap();
    // "half": its run exists, its outcome was not stored.
    let half = runs::create_run(&f.registry, new_run("half"))
        .await
        .unwrap();
    set_claim(&f, &e.id, runs::now_ms() - LEASE_MS - 1_000).await;
    assert!(!events::get(&f.pool, &e.id).await.unwrap().processed);

    let created = events::process_at(&f.registry, e.at + 1_000).await.unwrap();
    for id in ["done", "half", "todo"] {
        assert_eq!(runs_of(&f, id).await.len(), 1, "{id}: one run");
    }
    let outcomes = events::outcomes(&f.pool, &e.id).await.unwrap();
    assert_eq!(outcomes.len(), 3, "{outcomes:?}");
    let of = |id: &str| outcomes.iter().find(|o| o.schedule_id == id).unwrap();
    assert_eq!(of("done"), &stored, "the stored outcome is left alone");
    assert_eq!(of("half").outcome, "started");
    assert_eq!(of("half").run_id.as_deref(), Some(half.id.as_str()));
    assert_eq!(of("todo").outcome, "started");
    assert!(
        !created.iter().any(|run| run.id == done.id),
        "the stored run is not reported again"
    );
    assert!(events::get(&f.pool, &e.id).await.unwrap().processed);
    // A further pass changes nothing.
    assert!(events::process_at(&f.registry, e.at + 2_000)
        .await
        .unwrap()
        .is_empty());
    assert_eq!(events::outcomes(&f.pool, &e.id).await.unwrap(), outcomes);
}

/// A claim within its lease belongs to the pass that holds it: another
/// registry on the same database leaves the event alone.
#[tokio::test]
async fn a_fresh_claim_is_not_taken_by_another_pass() {
    let f = fixture().await;
    listen(&f, "s", json!({ "kind": "event", "eventType": "custom.a" })).await;
    let e = events::emit(&f.pool, custom("custom.a", json!({})))
        .await
        .unwrap();
    set_claim(&f, &e.id, runs::now_ms()).await;
    let (_, other) = registry_on(f.dir.path(), ModuleStatus::on()).await;
    let created = events::process_at(&other, e.at + 1_000).await.unwrap();
    assert!(created.is_empty(), "{created:?}");
    assert!(runs_of(&f, "s").await.is_empty());
    assert!(events::outcomes(&f.pool, &e.id).await.unwrap().is_empty());
    let event = events::get(&f.pool, &e.id).await.unwrap();
    assert!(!event.processed, "still in the other pass's hands");
    // The detail says it waits, as for an event no pass took yet.
    let detail = events::detail(&f.pool, &e.id).await.unwrap();
    assert_eq!(detail.rows[0].outcome, "waiting", "{detail:?}");
}

/// A pass that handled an event marks it processed and drops its claim.
/// (A pass that fails on it drops the claim at once: the M5/M6 tests of
/// `events_safeguards.rs` retry such an event on the next pass.)
#[tokio::test]
async fn a_handled_event_is_processed_without_a_claim() {
    assert_eq!(LEASE_MS, 5 * 60_000);
    let f = fixture().await;
    listen(&f, "s", json!({ "kind": "event", "eventType": "custom.a" })).await;
    let e = events::emit(&f.pool, custom("custom.a", json!({})))
        .await
        .unwrap();
    events::process_at(&f.registry, e.at + 1_000).await.unwrap();
    let (processed, claimed): (Option<i64>, Option<i64>) =
        sqlx::query_as("SELECT processed_at, claimed_at FROM orch_events WHERE id = ?1")
            .bind(&e.id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert!(processed.is_some());
    assert_eq!(claimed, None);
}

// ---------------------------------------------------------------------------
// Finding 5: the waiting reason names a readable time.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn the_waiting_reason_names_the_latest_fire_time_on_the_schedules_clock() {
    let f = fixture().await;
    save(
        &f,
        "deb",
        json!({ "kind": "event", "eventType": "custom.a", "debounceSecs": 60, "maxWaitSecs": 600 }),
        json!({ "timezone": "Europe/Amsterdam" }),
    )
    .await;
    schedule::set_enabled(&f.registry, "deb", true, "gary")
        .await
        .unwrap();
    let e = events::emit(&f.pool, custom("custom.a", json!({})))
        .await
        .unwrap();
    events::process_at(&f.registry, e.at + 1_000).await.unwrap();
    let (_, reason) = outcome_of(&f, &e.id, "deb").await.unwrap();
    let latest = ax_orchestrator::describe::wall_time(e.at + 600_000, "Europe/Amsterdam");
    assert!(
        reason.ends_with(&format!("it fires by {latest} at the latest")),
        "{reason}"
    );
    assert!(!reason.contains(&(e.at + 600_000).to_string()), "{reason}");
}

// ---------------------------------------------------------------------------
// U5: the fromRun and correlation filters take an id prefix.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn the_from_run_and_correlation_filters_take_a_prefix_of_eight_or_more() {
    let f = fixture().await;
    let run = runs::create_run(
        &f.registry,
        NewRun {
            agent_id: "site".into(),
            prompt: "p".into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await
    .unwrap();
    let caused = events::emit(
        &f.pool,
        NewEvent {
            causation_run: Some(run.id.clone()),
            ..custom("custom.a", json!({}))
        },
    )
    .await
    .unwrap();
    let other = events::emit(&f.pool, custom("custom.a", json!({})))
        .await
        .unwrap();
    let query = |from_run: Option<&str>, correlation: Option<&str>| events::EventQuery {
        from_run: from_run.map(str::to_string),
        correlation: correlation.map(str::to_string),
        limit: 50,
        ..Default::default()
    };
    let ids = |found: Vec<events::EventSummary>| -> Vec<String> {
        found.into_iter().map(|summary| summary.event.id).collect()
    };
    for from_run in [run.id.as_str(), &run.id[..8], &run.id[..12]] {
        let found = events::query(&f.pool, &query(Some(from_run), None))
            .await
            .unwrap();
        assert_eq!(ids(found), vec![caused.id.clone()], "{from_run}");
    }
    let correlation = other.correlation_id.clone();
    for prefix in [correlation.as_str(), &correlation[..8]] {
        let found = events::query(&f.pool, &query(None, Some(prefix)))
            .await
            .unwrap();
        assert_eq!(ids(found), vec![other.id.clone()], "{prefix}");
    }
    // Shorter than 8 characters is refused, with a plain message.
    for short in [&run.id[..7], ""] {
        let refused = events::query(&f.pool, &query(Some(short), None))
            .await
            .unwrap_err();
        assert!(matches!(refused, Error::Invalid(_)), "{refused:?}");
        assert!(refused.to_string().contains("at least 8"), "{refused}");
        let refused = events::query(&f.pool, &query(None, Some(short)))
            .await
            .unwrap_err();
        assert!(refused.to_string().contains("at least 8"), "{refused}");
    }
    // A wildcard is a character, not a pattern.
    for pattern in ["%%%%%%%%", "________"] {
        let found = events::query(&f.pool, &query(Some(pattern), None))
            .await
            .unwrap();
        assert!(found.is_empty(), "{pattern}");
        let found = events::query(&f.pool, &query(None, Some(pattern)))
            .await
            .unwrap();
        assert!(found.is_empty(), "{pattern}");
    }
}

// ---------------------------------------------------------------------------
// U7: a refused last fire says what to do.
// ---------------------------------------------------------------------------

fn not_firing(record: &schedule::ScheduleRecord) -> serde_json::Value {
    serde_json::to_value(record).unwrap()["lastFire"]["notFiring"].clone()
}

#[tokio::test]
async fn a_refused_last_fire_carries_the_not_firing_sentence() {
    let f = fixture().await;
    save(&f, "button", json!({ "kind": "manual" }), json!({})).await;
    // Fired with the agent enabled: started, nothing to say.
    schedule::trigger_with_request(&f.registry, "button", "gary", Some("one"))
        .await
        .unwrap();
    let record = schedule::get(&f.pool, "button").await.unwrap();
    assert_eq!(record.last_fire.as_ref().unwrap().outcome, "started");
    assert_eq!(not_firing(&record), serde_json::Value::Null);
    // The agent is disabled: refused, and the sentence says what to do.
    f.registry.set_enabled("site", false).await.unwrap();
    assert!(
        schedule::trigger_with_request(&f.registry, "button", "gary", Some("two"))
            .await
            .is_err()
    );
    let record = schedule::get(&f.pool, "button").await.unwrap();
    assert_eq!(record.last_fire.as_ref().unwrap().outcome, "refused");
    assert_eq!(
        not_firing(&record),
        json!("Not firing: agent `site` is disabled — enable it or pause this schedule")
    );
    let listed = schedule::list(&f.pool).await.unwrap();
    assert_eq!(not_firing(&listed[0]), not_firing(&record));
}

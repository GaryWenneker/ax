//! SPEC-09 slice 09-A: the schedule model. Every trigger kind fires through
//! its path (G4), event triggers are validated with the field named (U2),
//! the missed default is `RunOnce` for new schedules (C2), schedules are
//! duplicated (G1), the last fire attempt and per-event outcomes are stored
//! (C7), and the library writes check the module (U8).

use ax_orchestrator::events::{self, EventOutcome, NewEvent};
use ax_orchestrator::exec::{Enforced, ShellRuntime};
use ax_orchestrator::runs::{self, RunState};
use ax_orchestrator::schedule::{self, Missed, Schedule, Trigger};
use ax_orchestrator::service::{self, ServiceOptions};
use ax_orchestrator::{AgentDefinition, Error, ModuleSource, ModuleStatus, Registry, Scope};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone)]
struct Switch(Arc<std::sync::Mutex<ModuleStatus>>);

impl Switch {
    fn set(&self, status: ModuleStatus) {
        *self.0.lock().unwrap() = status;
    }
}

impl ModuleSource for Switch {
    fn status(&self) -> ModuleStatus {
        self.0.lock().unwrap().clone()
    }
}

struct Fixture {
    dir: tempfile::TempDir,
    pool: SqlitePool,
    global: SqlitePool,
    switch: Switch,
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
                .busy_timeout(Duration::from_secs(10)),
        )
        .await
        .unwrap()
}

async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(dir.path().join("ax.db")).await;
    let global = open(dir.path().join("global.db")).await;
    let switch = Switch(Arc::new(std::sync::Mutex::new(ModuleStatus::on())));
    let registry = Registry::new(global.clone(), Some(pool.clone()))
        .with_module(Arc::new(switch.clone()))
        .with_runtime("mock");
    for id in ["worker", "other"] {
        let definition: AgentDefinition = serde_json::from_value(json!({
            "id": id, "name": id, "vendor": "mock",
            "permissions": { "filesystem": "write", "network": "any", "gitCommit": true,
                             "gitPush": true, "deploy": true },
            "grants": { "git": "unenforced-accepted", "deploy": "unenforced-accepted" } }))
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
        global,
        switch,
        registry,
    }
}

fn schedule_of(id: &str, trigger: serde_json::Value) -> Schedule {
    serde_json::from_value(json!({ "id": id, "agent": "worker", "prompt": "go",
        "overlap": "queue", "trigger": trigger }))
    .unwrap()
}

async fn saved_and_resumed(f: &Fixture, schedule: Schedule) -> schedule::ScheduleRecord {
    let id = schedule.id.clone();
    schedule::save(&f.registry, schedule, "gary").await.unwrap();
    schedule::set_enabled(&f.registry, &id, true, "gary")
        .await
        .unwrap()
}

fn invalid_naming(result: ax_orchestrator::Result<()>, field: &str) {
    match result {
        Err(Error::Invalid(message)) => {
            assert!(
                message.contains(field),
                "{field} is not named in: {message}"
            )
        }
        other => panic!("expected a refusal naming {field}, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// G4: one backend test per trigger kind
// ---------------------------------------------------------------------------

#[tokio::test]
async fn an_interval_schedule_fires_through_tick_and_plans_the_next_interval() {
    let f = fixture().await;
    let resumed = saved_and_resumed(
        &f,
        schedule_of("every", json!({ "kind": "interval", "everySecs": 600 })),
    )
    .await;
    let due = resumed
        .next_run_at
        .expect("an interval plans its first time");
    let now = runs::now_ms();
    assert!(due > now && due - now <= 600_000, "{due} {now}");
    let fired = schedule::tick(&f.registry, due).await.unwrap();
    assert_eq!(fired.len(), 1);
    assert_eq!(fired[0].schedule_id.as_deref(), Some("every"));
    assert_eq!(fired[0].trigger_kind, "schedule");
    assert_eq!(fired[0].state, RunState::Queued);
    let next = schedule::get(&f.pool, "every").await.unwrap();
    assert_eq!(next.next_run_at, Some(due + 600_000));
    assert!(schedule::tick(&f.registry, due).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_once_schedule_fires_once_at_its_time_and_then_has_no_next_time() {
    let f = fixture().await;
    let at = runs::now_ms() + 300_000;
    let resumed =
        saved_and_resumed(&f, schedule_of("once", json!({ "kind": "once", "at": at }))).await;
    assert_eq!(resumed.next_run_at, Some(at));
    let fired = schedule::tick(&f.registry, at).await.unwrap();
    assert_eq!(fired.len(), 1);
    assert_eq!(fired[0].trigger_kind, "schedule");
    let after = schedule::get(&f.pool, "once").await.unwrap();
    assert_eq!(after.next_run_at, None);
    assert!(schedule::tick(&f.registry, at + 3_600_000)
        .await
        .unwrap()
        .is_empty());
}

/// Scenario 6 / C2: a `once` schedule late by 5 minutes fires once, whatever
/// the missed policy.
#[tokio::test]
async fn a_missed_once_schedule_fires_once_whatever_the_policy() {
    for missed in ["skip", "reschedule", "runOnce", "catchUp"] {
        let f = fixture().await;
        let at = runs::now_ms() + 60_000;
        let mut schedule = schedule_of("once", json!({ "kind": "once", "at": at }));
        schedule.missed = serde_json::from_value(json!(missed)).unwrap();
        saved_and_resumed(&f, schedule).await;
        let fired = schedule::tick(&f.registry, at + 5 * 60_000).await.unwrap();
        assert_eq!(fired.len(), 1, "missed = {missed}");
        assert!(schedule::tick(&f.registry, at + 10 * 60_000)
            .await
            .unwrap()
            .is_empty());
    }
}

/// G5: a `once` schedule resumed after its time still fires once.
#[tokio::test]
async fn a_once_schedule_resumed_after_its_time_fires_once() {
    let f = fixture().await;
    let at = runs::now_ms() - 60_000;
    let resumed =
        saved_and_resumed(&f, schedule_of("late", json!({ "kind": "once", "at": at }))).await;
    assert_eq!(resumed.next_run_at, Some(at), "{resumed:?}");
    let fired = schedule::tick(&f.registry, runs::now_ms()).await.unwrap();
    assert_eq!(fired.len(), 1);
    assert!(schedule::tick(&f.registry, runs::now_ms())
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn a_manual_schedule_fires_only_when_triggered_also_while_paused() {
    let f = fixture().await;
    schedule::save(
        &f.registry,
        schedule_of("button", json!({ "kind": "manual" })),
        "gary",
    )
    .await
    .unwrap();
    let resumed = schedule::set_enabled(&f.registry, "button", true, "gary")
        .await
        .unwrap();
    assert_eq!(resumed.next_run_at, None, "a manual trigger has no time");
    assert!(schedule::tick(&f.registry, runs::now_ms() + 86_400_000)
        .await
        .unwrap()
        .is_empty());
    schedule::set_enabled(&f.registry, "button", false, "gary")
        .await
        .unwrap();
    let run = schedule::trigger_now(&f.registry, "button", "gary")
        .await
        .unwrap();
    assert_eq!(run.trigger_kind, "manual");
    assert_eq!(run.schedule_id.as_deref(), Some("button"));
}

#[tokio::test]
async fn an_event_schedule_fires_through_process_once_per_event() {
    let f = fixture().await;
    saved_and_resumed(
        &f,
        schedule_of(
            "on-commit",
            json!({ "kind": "event", "eventType": "git.commit", "filter": { "branch": "main" } }),
        ),
    )
    .await;
    let event = events::emit(
        &f.pool,
        NewEvent {
            r#type: "git.commit".into(),
            source: "ax".into(),
            payload: json!({ "branch": "main" }),
            dedupe_key: Some("git.commit:abc".into()),
            causation_run: None,
        },
    )
    .await
    .unwrap();
    let started = events::process(&f.registry).await.unwrap();
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].schedule_id.as_deref(), Some("on-commit"));
    assert_eq!(started[0].trigger_ref.as_deref(), Some(event.id.as_str()));
    assert!(events::process(&f.registry).await.unwrap().is_empty());
}

fn service_options(f: &Fixture) -> ServiceOptions {
    let mut options = ServiceOptions::new(f.dir.path().to_path_buf(), "test");
    options.runtime = Some(Arc::new(ShellRuntime {
        vendor: "mock".into(),
        script: "echo hello".into(),
        enforced: Enforced::default(),
    }));
    options.exec.worktrees = false;
    options.exec.poll = Duration::from_millis(50);
    options
}

/// G6: startup schedules fire once per service start. `--once` passes fire
/// them only while `service.startup_fired` is unclaimed.
#[tokio::test]
async fn a_startup_schedule_fires_once_and_a_second_once_pass_does_not_fire_it_again() {
    let f = fixture().await;
    saved_and_resumed(&f, schedule_of("boot", json!({ "kind": "startup" }))).await;
    let registry = || {
        Registry::new(f.global.clone(), Some(f.pool.clone()))
            .with_module(Arc::new(f.switch.clone()))
            .with_runtime("mock")
    };
    let first = service::run_once(registry(), service_options(&f))
        .await
        .unwrap();
    assert_eq!(first.scheduled.len(), 1, "{first:?}");
    let run = runs::get_run(&f.pool, &first.scheduled[0]).await.unwrap();
    assert_eq!(run.trigger_kind, "startup");
    let second = service::run_once(registry(), service_options(&f))
        .await
        .unwrap();
    assert!(second.scheduled.is_empty(), "{second:?}");
    let startup_runs: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM orch_runs WHERE trigger_kind = 'startup'")
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(startup_runs, 1);
}

// ---------------------------------------------------------------------------
// U2: event trigger validation
// ---------------------------------------------------------------------------

fn event(trigger: serde_json::Value) -> Schedule {
    let mut body = json!({ "kind": "event" });
    for (key, value) in trigger.as_object().unwrap() {
        body[key] = value.clone();
    }
    schedule_of("on-event", body)
}

#[test]
fn an_event_type_must_be_known_or_custom() {
    for good in [
        "run.completed",
        "run.failed",
        "spec.updated",
        "spec.approved",
        "plan.updated",
        "plan.approved",
        "memory.changed",
        "git.commit",
        "custom.deploy",
        "custom.webhook.deploy-1_a",
    ] {
        schedule::validate(&event(json!({ "eventType": good })))
            .unwrap_or_else(|error| panic!("{good}: {error}"));
    }
    for bad in [
        "git.push",
        "file.changed",
        "custom.",
        "custom.Deploy",
        "custom.a b",
        "",
    ] {
        invalid_naming(
            schedule::validate(&event(json!({ "eventType": bad }))),
            "eventType",
        );
    }
    assert!(schedule::KNOWN_EVENT_TYPES.contains(&"git.commit"));
}

#[test]
fn filter_rows_are_bounded_and_their_keys_checked() {
    invalid_naming(
        schedule::validate(&event(
            json!({ "eventType": "git.commit", "filter": { "a b": "x" } }),
        )),
        "filter",
    );
    invalid_naming(
        schedule::validate(&event(
            json!({ "eventType": "git.commit", "filter": { "k".repeat(65): "x" } }),
        )),
        "filter",
    );
    invalid_naming(
        schedule::validate(&event(
            json!({ "eventType": "git.commit", "filter": { "branch": "v".repeat(257) } }),
        )),
        "filter",
    );
    let many: serde_json::Map<String, serde_json::Value> =
        (0..17).map(|n| (format!("k{n}"), json!("v"))).collect();
    invalid_naming(
        schedule::validate(&event(json!({ "eventType": "git.commit", "filter": many }))),
        "filter",
    );
    let sixteen: serde_json::Map<String, serde_json::Value> = (0..16)
        .map(|n| (format!("a.b_c-{n}"), json!("v")))
        .collect();
    schedule::validate(&event(
        json!({ "eventType": "git.commit", "filter": sixteen }),
    ))
    .unwrap();
    schedule::validate(&event(
        json!({ "eventType": "git.commit", "filter": { "k".repeat(64): "v".repeat(256) } }),
    ))
    .unwrap();
}

#[test]
fn event_trigger_bounds_name_their_field() {
    for (field, bad) in [
        ("maxDepth", json!(0)),
        ("maxDepth", json!(11)),
        ("debounceSecs", json!(86_401)),
        ("cooldownSecs", json!(86_401)),
        ("maxAgeSecs", json!(0)),
    ] {
        let mut trigger = json!({ "eventType": "git.commit" });
        trigger[field] = bad.clone();
        invalid_naming(schedule::validate(&event(trigger)), field);
    }
    invalid_naming(
        schedule::validate(&event(
            json!({ "eventType": "git.commit", "debounceSecs": 60, "maxWaitSecs": 59 }),
        )),
        "maxWaitSecs",
    );
    for bad in [0, 3601] {
        let mut schedule = event(json!({ "eventType": "git.commit" }));
        schedule.max_runs_per_hour = Some(bad);
        invalid_naming(schedule::validate(&schedule), "maxRunsPerHour");
    }
    let mut edge = event(json!({ "eventType": "git.commit", "maxDepth": 10,
        "debounceSecs": 86_400, "cooldownSecs": 86_400, "maxWaitSecs": 86_400 }));
    edge.max_runs_per_hour = Some(3600);
    schedule::validate(&edge).unwrap();
    // Time triggers take the limit too, and save refuses what validate refuses.
    let mut timed = schedule_of(
        "timed",
        json!({ "kind": "cron", "expression": "* * * * *" }),
    );
    timed.max_runs_per_hour = Some(1);
    schedule::validate(&timed).unwrap();
}

#[tokio::test]
async fn a_save_refuses_an_event_type_no_source_emits() {
    let f = fixture().await;
    match schedule::save(
        &f.registry,
        event(json!({ "eventType": "git.push" })),
        "gary",
    )
    .await
    {
        Err(Error::Invalid(message)) => assert!(message.contains("eventType"), "{message}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn new_event_fields_have_their_defaults_and_old_bodies_still_load() {
    let old: Schedule = serde_json::from_value(json!({ "id": "old", "agent": "worker",
        "trigger": { "kind": "event", "eventType": "git.commit", "debounceSecs": 30 } }))
    .unwrap();
    let Trigger::Event {
        max_wait_secs,
        max_age_secs,
        ..
    } = &old.trigger
    else {
        panic!("{old:?}");
    };
    assert_eq!(*max_wait_secs, None);
    assert_eq!(*max_age_secs, 3600);
    assert_eq!(old.trigger.max_wait_secs(), Some(300), "10 x debounce");
    assert_eq!(old.max_runs_per_hour, None);
    assert_eq!(old.runs_per_hour_limit(), Some(12), "Q9-5: 12 for events");
    let timed = schedule_of("t", json!({ "kind": "interval", "everySecs": 60 }));
    assert_eq!(timed.runs_per_hour_limit(), None, "unset for time triggers");
    let no_debounce = event(json!({ "eventType": "git.commit" }));
    assert_eq!(no_debounce.trigger.max_wait_secs(), None);
    // The camelCase names round-trip.
    let mut with = event(json!({ "eventType": "git.commit", "debounceSecs": 5,
        "maxWaitSecs": 50, "maxAgeSecs": 120 }));
    with.max_runs_per_hour = Some(3);
    let body = serde_json::to_value(&with).unwrap();
    assert_eq!(body["trigger"]["maxWaitSecs"], 50, "{body}");
    assert_eq!(body["trigger"]["maxAgeSecs"], 120, "{body}");
    assert_eq!(body["maxRunsPerHour"], 3, "{body}");
}

// ---------------------------------------------------------------------------
// C2: missed default
// ---------------------------------------------------------------------------

#[tokio::test]
async fn the_missed_default_is_run_once_and_a_stored_skip_is_kept() {
    let fresh = schedule_of(
        "fresh",
        json!({ "kind": "cron", "expression": "* * * * *" }),
    );
    assert_eq!(fresh.missed, Missed::RunOnce);
    let f = fixture().await;
    let saved = schedule::save(&f.registry, fresh, "gary").await.unwrap();
    let body: String = sqlx::query_scalar("SELECT body FROM orch_schedules WHERE id = 'fresh'")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert!(body.contains("\"missed\":\"runOnce\""), "{body}");
    assert_eq!(saved.schedule.missed, Missed::RunOnce);
    // A body stored by an older build, with its own `missed`.
    let stored = r#"{"agent":"worker","catchUpLimit":3,"id":"old","maxConcurrent":1,"missed":"skip","overlap":"skip","priority":0,"prompt":"","timezone":"UTC","trigger":{"expression":"* * * * *","kind":"cron"}}"#;
    sqlx::query(
        "INSERT INTO orch_schedules (id, body, version, enabled, created_at, updated_at)
         VALUES ('old', ?1, 1, 0, 0, 0)",
    )
    .bind(stored)
    .execute(&f.pool)
    .await
    .unwrap();
    assert_eq!(
        schedule::get(&f.pool, "old").await.unwrap().schedule.missed,
        Missed::Skip
    );
}

// ---------------------------------------------------------------------------
// G1: duplicate
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_duplicate_copies_every_field_but_the_id_and_is_paused() {
    let f = fixture().await;
    let source: Schedule = serde_json::from_value(json!({ "id": "nightly", "agent": "other",
        "trigger": { "kind": "event", "eventType": "custom.deploy", "filter": { "env": "prod" },
                     "debounceSecs": 30, "cooldownSecs": 60, "maxDepth": 2, "allowSelf": true,
                     "maxWaitSecs": 90, "maxAgeSecs": 600 },
        "timezone": "Europe/Amsterdam", "overlap": "parallel", "missed": "catchUp",
        "maxConcurrent": 3, "catchUpLimit": 5, "prompt": "deploy", "startAt": 1000,
        "endAt": 9_999_999_999_999_i64, "priority": 7, "maxRunsPerHour": 4 }))
    .unwrap();
    saved_and_resumed(&f, source.clone()).await;
    let copy = schedule::duplicate(&f.registry, "nightly", "nightly-copy", "gary")
        .await
        .unwrap();
    assert!(!copy.enabled, "a duplicate is stored paused");
    assert_eq!(copy.next_run_at, None);
    assert_eq!(copy.version, 1);
    let mut expected = source;
    expected.id = "nightly-copy".into();
    assert_eq!(copy.schedule, expected);
    match schedule::duplicate(&f.registry, "nightly", "nightly-copy", "gary").await {
        Err(Error::Exists { kind, id }) => {
            assert_eq!((kind.as_str(), id.as_str()), ("schedule", "nightly-copy"))
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        schedule::duplicate(&f.registry, "ghost", "ghost-copy", "gary").await,
        Err(Error::NotFound { .. })
    ));
    assert!(matches!(
        schedule::duplicate(&f.registry, "nightly", "bad id", "gary").await,
        Err(Error::Invalid(_))
    ));
}

// ---------------------------------------------------------------------------
// C7: lastFire and per-event outcomes
// ---------------------------------------------------------------------------

#[tokio::test]
async fn every_fire_attempt_is_stored_as_the_schedules_last_fire() {
    let f = fixture().await;
    let resumed = saved_and_resumed(
        &f,
        schedule_of("tick", json!({ "kind": "cron", "expression": "* * * * *" })),
    )
    .await;
    assert_eq!(resumed.last_fire, None);
    let due = resumed.next_run_at.unwrap();
    let run = schedule::tick(&f.registry, due).await.unwrap().remove(0);
    let fire = schedule::get(&f.pool, "tick")
        .await
        .unwrap()
        .last_fire
        .unwrap();
    assert_eq!(fire.outcome, "started");
    assert_eq!(fire.at, due);
    assert_eq!(fire.run_id.as_deref(), Some(run.id.as_str()));
    // The agent is switched off: the next fire is refused with the reason.
    f.registry.set_enabled("worker", false).await.unwrap();
    assert!(schedule::tick(&f.registry, due + 60_000)
        .await
        .unwrap()
        .is_empty());
    let fire = schedule::get(&f.pool, "tick")
        .await
        .unwrap()
        .last_fire
        .unwrap();
    assert_eq!(fire.outcome, "refused", "{fire:?}");
    assert!(fire.reason.contains("worker"), "{fire:?}");
    assert_eq!(fire.run_id, None);
    // trigger_now records its refusal too.
    assert!(schedule::trigger_now(&f.registry, "tick", "gary")
        .await
        .is_err());
    let manual = schedule::get(&f.pool, "tick")
        .await
        .unwrap()
        .last_fire
        .unwrap();
    assert_eq!(manual.outcome, "refused");
    assert_ne!(manual.at, due + 60_000, "the attempt of trigger_now");
    // A skip by the overlap policy says so.
    f.registry.set_enabled("worker", true).await.unwrap();
    let mut skipping = schedule_of("skip", json!({ "kind": "manual" }));
    skipping.overlap = ax_orchestrator::schedule::Overlap::Skip;
    schedule::save(&f.registry, skipping, "gary").await.unwrap();
    // Two separate requests (SPEC-09 U9: one request id, or one 2-second
    // bucket, is one run).
    schedule::trigger_with_request(&f.registry, "skip", "gary", Some("first"))
        .await
        .unwrap();
    let skipped = schedule::trigger_with_request(&f.registry, "skip", "gary", Some("second"))
        .await
        .unwrap();
    assert_eq!(skipped.state, RunState::Skipped);
    let fire = schedule::get(&f.pool, "skip")
        .await
        .unwrap()
        .last_fire
        .unwrap();
    assert_eq!(fire.outcome, "skipped");
    assert!(fire.reason.contains("still going"), "{fire:?}");
    // Missed times under `skip` are recorded as missed.
    let mut late = schedule_of("late", json!({ "kind": "cron", "expression": "* * * * *" }));
    late.missed = Missed::Skip;
    let due = saved_and_resumed(&f, late).await.next_run_at.unwrap();
    schedule::tick(&f.registry, due + 3_600_000).await.unwrap();
    let fire = schedule::get(&f.pool, "late")
        .await
        .unwrap()
        .last_fire
        .unwrap();
    assert_eq!(fire.outcome, "missed", "{fire:?}");
    // The record serialises as `lastFire`.
    let record = serde_json::to_value(schedule::get(&f.pool, "late").await.unwrap()).unwrap();
    assert_eq!(record["lastFire"]["outcome"], "missed", "{record}");
}

#[tokio::test]
async fn a_startup_fire_records_its_last_fire() {
    let f = fixture().await;
    saved_and_resumed(&f, schedule_of("boot", json!({ "kind": "startup" }))).await;
    let started = schedule::fire_startup(&f.registry).await.unwrap();
    let fire = schedule::get(&f.pool, "boot")
        .await
        .unwrap()
        .last_fire
        .unwrap();
    assert_eq!(fire.outcome, "started");
    assert_eq!(fire.run_id.as_deref(), Some(started[0].id.as_str()));
}

#[tokio::test]
async fn event_outcomes_are_written_and_read_per_event() {
    let f = fixture().await;
    ax_orchestrator::ensure_schema(&f.pool).await.unwrap();
    let outcome = EventOutcome {
        event_id: "e1".into(),
        schedule_id: "s1".into(),
        run_id: None,
        outcome: "cooldown".into(),
        reason: "inside the cooldown of 60 seconds".into(),
        at: 42,
    };
    events::record_outcome(&f.pool, &outcome).await.unwrap();
    // One outcome per event and schedule: a second write replaces it.
    let started = EventOutcome {
        run_id: Some("r1".into()),
        outcome: "started".into(),
        reason: String::new(),
        at: 43,
        ..outcome.clone()
    };
    events::record_outcome(&f.pool, &started).await.unwrap();
    assert_eq!(events::outcomes(&f.pool, "e1").await.unwrap(), [started]);
    assert!(events::outcomes(&f.pool, "e2").await.unwrap().is_empty());
}

#[tokio::test]
async fn process_records_an_outcome_per_listening_schedule() {
    let f = fixture().await;
    saved_and_resumed(
        &f,
        schedule_of(
            "fires",
            json!({ "kind": "event", "eventType": "custom.ping" }),
        ),
    )
    .await;
    saved_and_resumed(
        &f,
        schedule_of(
            "too-shallow",
            json!({ "kind": "event", "eventType": "custom.ping", "maxDepth": 1 }),
        ),
    )
    .await;
    let mut refused = schedule_of(
        "refused",
        json!({ "kind": "event", "eventType": "custom.ping" }),
    );
    refused.agent = "other".into();
    saved_and_resumed(&f, refused).await;
    f.registry.set_enabled("other", false).await.unwrap();
    let parent = runs::create_run(
        &f.registry,
        runs::NewRun {
            agent_id: "worker".into(),
            trigger_kind: "manual".into(),
            ..runs::NewRun::default()
        },
    )
    .await
    .unwrap();
    let event = events::emit(
        &f.pool,
        NewEvent {
            r#type: "custom.ping".into(),
            source: "cli".into(),
            payload: json!({}),
            dedupe_key: None,
            causation_run: Some(parent.id.clone()),
        },
    )
    .await
    .unwrap();
    // The event comes from `worker`'s own run: `fires` and `too-shallow`
    // listen as `worker`, so allowSelf decides for them first.
    let started = events::process(&f.registry).await.unwrap();
    assert!(started.is_empty(), "{started:?}");
    let outcomes = events::outcomes(&f.pool, &event.id).await.unwrap();
    let by: std::collections::BTreeMap<_, _> = outcomes
        .iter()
        .map(|o| (o.schedule_id.as_str(), o.outcome.as_str()))
        .collect();
    assert_eq!(by.get("fires"), Some(&"self_trigger"), "{outcomes:?}");
    assert_eq!(by.get("too-shallow"), Some(&"self_trigger"), "{outcomes:?}");
    assert_eq!(by.get("refused"), Some(&"refused"), "{outcomes:?}");
    let refusal = outcomes
        .iter()
        .find(|o| o.schedule_id == "refused")
        .unwrap();
    assert!(refusal.reason.contains("other"), "{refusal:?}");
    // An event no run caused starts `fires`.
    let free = events::emit(
        &f.pool,
        NewEvent {
            r#type: "custom.ping".into(),
            source: "cli".into(),
            payload: json!({}),
            dedupe_key: None,
            causation_run: None,
        },
    )
    .await
    .unwrap();
    let started = events::process(&f.registry).await.unwrap();
    let outcomes = events::outcomes(&f.pool, &free.id).await.unwrap();
    let fired = outcomes.iter().find(|o| o.schedule_id == "fires").unwrap();
    assert_eq!(fired.outcome, "started");
    assert!(started
        .iter()
        .any(|run| Some(&run.id) == fired.run_id.as_ref()));
}

// ---------------------------------------------------------------------------
// U8: the library writes check the module
// ---------------------------------------------------------------------------

#[tokio::test]
async fn library_writes_are_refused_while_the_module_is_off_but_pause_is_allowed() {
    let f = fixture().await;
    saved_and_resumed(
        &f,
        schedule_of("tick", json!({ "kind": "cron", "expression": "* * * * *" })),
    )
    .await;
    f.switch.set(ModuleStatus::off("turned off by the test"));
    fn disabled<T>(result: &ax_orchestrator::Result<T>) -> bool {
        matches!(result, Err(Error::Disabled(_)))
    }
    let save = schedule::save(
        &f.registry,
        schedule_of("new", json!({ "kind": "manual" })),
        "gary",
    )
    .await;
    assert!(disabled(&save), "{save:?}");
    let resume = schedule::set_enabled(&f.registry, "tick", true, "gary").await;
    assert!(disabled(&resume), "{resume:?}");
    let delete = schedule::delete(&f.registry, "tick", "gary").await;
    assert!(disabled(&delete), "{delete:?}");
    let copy = schedule::duplicate(&f.registry, "tick", "tick-copy", "gary").await;
    assert!(disabled(&copy), "{copy:?}");
    // Stopping work is allowed while off.
    let paused = schedule::set_enabled(&f.registry, "tick", false, "gary")
        .await
        .unwrap();
    assert!(!paused.enabled);
    assert_eq!(schedule::list(&f.pool).await.unwrap().len(), 1);
}

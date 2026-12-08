//! SPEC-10 slice 10-B, part 2: a workflow as the target of a schedule or an
//! event trigger (U2, Q10-2, scenario 11). A fire starts a workflow run
//! through the SPEC-09 fire path: overlap, window, rate limit, cooldown,
//! self-trigger, the kill switch, idempotency per fire key and `lastFire`.

use ax_orchestrator::events::{self, NewEvent};
use ax_orchestrator::runs::{self, NewRun};
use ax_orchestrator::schedule::{self, Fired, Schedule};
use ax_orchestrator::workflow::{self, Workflow};
use ax_orchestrator::{describe, AgentDefinition, ModuleStatus, Registry, Scope};
use serde_json::{json, Value};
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

async fn registry_on(dir: &std::path::Path) -> (SqlitePool, Registry) {
    let pool = open(dir.join("ax.db")).await;
    let registry = Registry::new(open(dir.join("global.db")).await, Some(pool.clone()))
        .with_module(Arc::new(ModuleStatus::on()))
        .with_runtime("mock");
    (pool, registry)
}

async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let (pool, registry) = registry_on(dir.path()).await;
    let definition: AgentDefinition = serde_json::from_value(json!({
        "id": "worker", "name": "worker", "vendor": "mock",
        "permissions": { "filesystem": "write", "network": "any" },
        "grants": { "git": "unenforced-accepted", "deploy": "unenforced-accepted" } }))
    .unwrap();
    registry
        .create(Scope::Project, definition, "gary")
        .await
        .unwrap();
    registry.set_enabled("worker", true).await.unwrap();
    // An approval first, so a started workflow run stays running.
    let flow: Workflow = serde_json::from_value(json!({
        "id": "flow", "name": "Flow",
        "nodes": [
            { "id": "ask", "kind": "approval" },
            { "id": "work", "kind": "agent", "agent": "worker", "prompt": "Do: {{input}}",
              "needs": ["ask"] }
        ] }))
    .unwrap();
    workflow::save(&registry, flow, "gary").await.unwrap();
    Fixture {
        dir,
        pool,
        registry,
    }
}

fn schedule_body(id: &str, trigger: Value, extra: Value) -> Value {
    let mut body = json!({ "id": id, "workflow": "flow", "prompt": "nightly" });
    body["trigger"] = trigger;
    for (key, value) in extra.as_object().cloned().unwrap_or_default() {
        body[key] = value;
    }
    body
}

/// Save and resume a schedule that targets workflow `flow`.
async fn target(f: &Fixture, id: &str, trigger: Value, extra: Value) {
    let schedule: Schedule = serde_json::from_value(schedule_body(id, trigger, extra)).unwrap();
    schedule::save(&f.registry, schedule, "gary").await.unwrap();
    schedule::set_enabled(&f.registry, id, true, "gary")
        .await
        .unwrap();
}

async fn workflow_runs(pool: &SqlitePool, schedule: &str) -> Vec<(String, String, String)> {
    sqlx::query_as(
        "SELECT id, input, trigger_kind FROM orch_workflow_runs WHERE schedule_id = ?1
         ORDER BY created_at, id",
    )
    .bind(schedule)
    .fetch_all(pool)
    .await
    .unwrap()
}

fn workflow_run_id(fired: &Fired) -> String {
    match fired {
        Fired::Workflow(run) => run.id.clone(),
        Fired::Run(run) => panic!("an agent run was started: {}", run.id),
    }
}

/// The target is checked on save: the workflow exists, a schedule names an
/// agent or a workflow (one of them), and a workflow whose required input
/// has no default cannot be started by a schedule. An agent schedule's
/// stored form does not change.
#[tokio::test]
async fn a_workflow_target_is_checked_on_save() {
    let f = fixture().await;
    let refused = |body: Value| {
        let registry = f.registry.clone();
        async move {
            let schedule: Schedule = serde_json::from_value(body).unwrap();
            schedule::save(&registry, schedule, "gary")
                .await
                .expect_err("saved")
                .to_string()
        }
    };
    let manual = json!({ "kind": "manual" });
    let mut ghost = schedule_body("ghost", manual.clone(), json!({}));
    ghost["workflow"] = json!("ghost");
    let error = refused(ghost).await;
    assert!(error.contains("workflow ghost"), "{error}");
    let both = schedule_body("both", manual.clone(), json!({ "agent": "worker" }));
    let error = refused(both).await;
    assert!(
        error.contains("agent") && error.contains("workflow"),
        "{error}"
    );
    let mut neither = schedule_body("neither", manual.clone(), json!({}));
    neither.as_object_mut().unwrap().remove("workflow");
    let error = refused(neither).await;
    assert!(
        error.contains("agent") && error.contains("workflow"),
        "{error}"
    );

    let needs: Workflow = serde_json::from_value(json!({
        "id": "needs", "name": "Needs",
        "inputs": { "site": { "type": "string", "required": true } },
        "nodes": [{ "id": "ask", "kind": "approval" }] }))
    .unwrap();
    workflow::save(&f.registry, needs, "gary").await.unwrap();
    let mut body = schedule_body("needs", manual.clone(), json!({}));
    body["workflow"] = json!("needs");
    let error = refused(body).await;
    assert!(error.contains("site"), "{error}");

    // An agent schedule is stored as before: no `workflow` key.
    let agent: Schedule = serde_json::from_value(json!({
        "id": "plain", "agent": "worker", "trigger": { "kind": "manual" } }))
    .unwrap();
    let stored = schedule::save(&f.registry, agent, "gary").await.unwrap();
    let body = serde_json::to_value(&stored.schedule).unwrap();
    assert_eq!(body["agent"], "worker");
    assert!(body.get("workflow").is_none(), "{body}");
}

/// 10-R11 S2: a preview runs the read-only target check of a save: the
/// workflow exists and has no required input without a default, and an
/// agent schedule's agent exists. Nothing is stored.
#[tokio::test]
async fn a_preview_checks_the_target_as_a_save_does() {
    let f = fixture().await;
    let check = |body: Value| {
        let registry = f.registry.clone();
        async move {
            let schedule: Schedule = serde_json::from_value(body).unwrap();
            schedule::check_target(&registry, &schedule)
                .await
                .map_err(|error| error.to_string())
        }
    };
    let manual = json!({ "kind": "manual" });
    check(schedule_body("fine", manual.clone(), json!({})))
        .await
        .unwrap();
    let mut ghost = schedule_body("ghost", manual.clone(), json!({}));
    ghost["workflow"] = json!("ghost");
    let error = check(ghost).await.unwrap_err();
    assert_eq!(error, "workflow ghost does not exist");
    let needs: Workflow = serde_json::from_value(json!({
        "id": "needs", "name": "Needs",
        "inputs": { "site": { "type": "string", "required": true } },
        "nodes": [{ "id": "ask", "kind": "approval" }] }))
    .unwrap();
    workflow::save(&f.registry, needs, "gary").await.unwrap();
    let mut body = schedule_body("needs", manual.clone(), json!({}));
    body["workflow"] = json!("needs");
    let error = check(body).await.unwrap_err();
    assert!(error.contains("requires input site"), "{error}");
    check(json!({ "id": "plain", "agent": "worker", "trigger": manual }))
        .await
        .unwrap();
    let error = check(json!({ "id": "plain", "agent": "nobody", "trigger": manual }))
        .await
        .unwrap_err();
    assert_eq!(error, "agent nobody was not found");
    assert!(schedule::list(&f.pool).await.unwrap().is_empty());
}

/// 10-R13 S1: a preview of a stored schedule's id refuses the switch between
/// an agent and a workflow that a save refuses, and passes a same-kind draft.
#[tokio::test]
async fn a_preview_refuses_the_kind_switch_a_save_refuses() {
    let f = fixture().await;
    let preview = |body: Value| {
        let registry = f.registry.clone();
        async move {
            let schedule: Schedule = serde_json::from_value(body).unwrap();
            schedule::check_preview(&registry, &schedule)
                .await
                .map_err(|error| error.to_string())
        }
    };
    let manual = json!({ "kind": "manual" });
    target(&f, "deploys", manual.clone(), json!({})).await;
    let error = preview(json!({ "id": "deploys", "agent": "worker", "trigger": manual }))
        .await
        .unwrap_err();
    assert!(
        error.contains("cannot change it to start an agent"),
        "{error}"
    );
    preview(schedule_body("deploys", manual.clone(), json!({})))
        .await
        .unwrap();
    let agent: Schedule = serde_json::from_value(json!({
        "id": "plain", "agent": "worker", "trigger": { "kind": "manual" } }))
    .unwrap();
    schedule::save(&f.registry, agent, "gary").await.unwrap();
    let error = preview(schedule_body("plain", manual.clone(), json!({})))
        .await
        .unwrap_err();
    assert!(
        error.contains("cannot change it to start a workflow"),
        "{error}"
    );
    preview(json!({ "id": "plain", "agent": "worker", "trigger": manual }))
        .await
        .unwrap();
    preview(json!({ "id": "fresh", "agent": "worker", "trigger": manual }))
        .await
        .unwrap();
}

/// A manual trigger starts one workflow run per request, with the
/// schedule's prompt as its input, and `lastFire` names the workflow run.
#[tokio::test]
async fn a_manual_trigger_starts_one_workflow_run_and_last_fire_names_it() {
    let f = fixture().await;
    target(&f, "nightly", json!({ "kind": "manual" }), json!({})).await;
    let first = schedule::trigger_fired(&f.registry, "nightly", "gary", Some("r1"))
        .await
        .unwrap();
    let again = schedule::trigger_fired(&f.registry, "nightly", "gary", Some("r1"))
        .await
        .unwrap();
    let id = workflow_run_id(&first);
    assert_eq!(workflow_run_id(&again), id, "one workflow run per request");
    let stored = workflow_runs(&f.pool, "nightly").await;
    assert_eq!(stored.len(), 1, "{stored:?}");
    assert_eq!(stored[0].1, "nightly");
    assert_eq!(stored[0].2, "manual");
    let record = schedule::get(&f.pool, "nightly").await.unwrap();
    let last = record.last_fire.unwrap();
    assert_eq!(last.outcome, "started");
    assert_eq!(last.run_id.as_deref(), Some(id.as_str()));
    assert!(last.reason.contains("workflow run"), "{}", last.reason);
    assert!(last.reason.contains("flow"), "{}", last.reason);
    // The agent run API says what to use instead.
    let error = schedule::trigger_with_request(&f.registry, "nightly", "gary", Some("r2"))
        .await
        .expect_err("an agent run API started a workflow");
    assert!(error.to_string().contains("workflow"), "{error}");
}

/// Interval and cron ticks start exactly one workflow run per fire time,
/// also when two pools tick the same time at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn interval_and_cron_ticks_start_one_workflow_run_per_fire() {
    let f = fixture().await;
    let parallel = json!({ "overlap": "parallel", "maxConcurrent": 10 });
    target(
        &f,
        "every",
        json!({ "kind": "interval", "everySecs": 60 }),
        parallel.clone(),
    )
    .await;
    let first = schedule::get(&f.pool, "every")
        .await
        .unwrap()
        .next_run_at
        .unwrap();
    schedule::tick(&f.registry, first).await.unwrap();
    schedule::tick(&f.registry, first).await.unwrap();
    assert_eq!(workflow_runs(&f.pool, "every").await.len(), 1);
    let next = schedule::get(&f.pool, "every")
        .await
        .unwrap()
        .next_run_at
        .unwrap();
    assert!(next > first);
    schedule::tick(&f.registry, next).await.unwrap();
    let stored = workflow_runs(&f.pool, "every").await;
    assert_eq!(stored.len(), 2, "{stored:?}");
    assert_eq!(stored[0].2, "schedule");
    let last = schedule::get(&f.pool, "every")
        .await
        .unwrap()
        .last_fire
        .unwrap();
    assert_eq!(last.run_id.as_deref(), Some(stored[1].0.as_str()));

    target(
        &f,
        "cron",
        json!({ "kind": "cron", "expression": "*/5 * * * *" }),
        parallel,
    )
    .await;
    let due = schedule::get(&f.pool, "cron")
        .await
        .unwrap()
        .next_run_at
        .unwrap();
    let (_, second) = registry_on(f.dir.path()).await;
    let one = {
        let registry = f.registry.clone();
        tokio::spawn(async move { schedule::tick(&registry, due).await })
    };
    let two = tokio::spawn(async move { schedule::tick(&second, due).await });
    let (one, two) = tokio::join!(one, two);
    one.unwrap().unwrap();
    two.unwrap().unwrap();
    assert_eq!(
        workflow_runs(&f.pool, "cron").await.len(),
        1,
        "two pools fired one time twice"
    );
}

/// An event starts the workflow with the payload fenced as its input, its
/// outcome names the workflow run, and two pools handling the event start
/// one workflow run. An event caused by an agent of the workflow is a self
/// trigger.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_event_starts_the_workflow_once_with_the_payload_fenced() {
    let f = fixture().await;
    target(
        &f,
        "deploys",
        json!({ "kind": "event", "eventType": "custom.deploy" }),
        json!({ "overlap": "parallel", "maxConcurrent": 10 }),
    )
    .await;
    let event = events::emit(
        &f.pool,
        NewEvent {
            r#type: "custom.deploy".into(),
            source: "watcher".into(),
            payload: json!({ "version": "1.2.3" }),
            dedupe_key: None,
            causation_run: None,
        },
    )
    .await
    .unwrap();
    let (_, second) = registry_on(f.dir.path()).await;
    let one = {
        let registry = f.registry.clone();
        tokio::spawn(async move { events::process(&registry).await })
    };
    let two = tokio::spawn(async move { events::process(&second).await });
    let (one, two) = tokio::join!(one, two);
    one.unwrap().unwrap();
    two.unwrap().unwrap();
    let stored = workflow_runs(&f.pool, "deploys").await;
    assert_eq!(stored.len(), 1, "{stored:?}");
    let (id, input, kind) = &stored[0];
    assert_eq!(kind, "custom.deploy");
    assert!(input.contains("1.2.3") && input.contains("```"), "{input}");
    let outcomes = events::outcomes(&f.pool, &event.id).await.unwrap();
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].outcome, "started");
    assert_eq!(outcomes[0].run_id.as_deref(), Some(id.as_str()));
    // 10-R11 S3: the event's detail row names the workflow the run is a run
    // of, so its run id reads as a workflow run's, not an agent run's.
    let detail = events::detail(&f.pool, &event.id).await.unwrap();
    assert_eq!(detail.rows.len(), 1, "{detail:?}");
    assert_eq!(detail.rows[0].workflow.as_deref(), Some("flow"));
    assert_eq!(detail.rows[0].agent, None);
    let value = serde_json::to_value(&detail).unwrap();
    assert_eq!(value["rows"][0]["workflow"], "flow", "{value}");
    assert_eq!(
        detail.rows[0].run_text().as_deref(),
        Some(format!("workflow run {id}").as_str())
    );
    // 10-R16 S1: the started row's reason names the run, so the note that
    // `ax event show` adds after it is empty.
    assert!(detail.rows[0].reason.contains(id.as_str()), "{detail:?}");
    assert_eq!(detail.rows[0].run_note(), None);

    // The input reaches the agent node's prompt inside a fence.
    let run = workflow::approve_node(&f.registry, id, "ask", "gary")
        .await
        .unwrap();
    let work = run.nodes.iter().find(|n| n.node == "work").unwrap();
    let prompt: String = sqlx::query_scalar("SELECT prompt FROM orch_runs WHERE id = ?1")
        .bind(work.run_id.as_deref().unwrap())
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert!(prompt.contains("1.2.3"), "{prompt}");

    // An event an agent of this workflow caused does not start it again.
    let own = runs::create_run(
        &f.registry,
        NewRun {
            agent_id: "worker".into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await
    .unwrap();
    let echo = events::emit(
        &f.pool,
        NewEvent {
            r#type: "custom.deploy".into(),
            source: "run".into(),
            payload: json!({ "version": "1.2.4" }),
            dedupe_key: None,
            causation_run: Some(own.id.clone()),
        },
    )
    .await
    .unwrap();
    events::process(&f.registry).await.unwrap();
    let outcomes = events::outcomes(&f.pool, &echo.id).await.unwrap();
    assert_eq!(outcomes[0].outcome, "self_trigger", "{outcomes:?}");
    assert_eq!(workflow_runs(&f.pool, "deploys").await.len(), 1);

    // 10-R11 S3: with the schedule gone, the row still names the workflow
    // its run is a run of, read from the workflow run.
    workflow::cancel(&f.registry, id, "gary").await.unwrap();
    schedule::delete(&f.registry, "deploys", "gary")
        .await
        .unwrap();
    let detail = events::detail(&f.pool, &event.id).await.unwrap();
    assert_eq!(
        detail.rows[0].workflow.as_deref(),
        Some("flow"),
        "{detail:?}"
    );
    assert_eq!(
        detail.rows[0].run_text().as_deref(),
        Some(format!("workflow run {id}").as_str())
    );
}

/// The overlap policy counts the schedule's active workflow runs, and the
/// hourly limit its workflow runs; each holds a fire back with its
/// `lastFire` outcome.
#[tokio::test]
async fn overlap_and_the_hourly_limit_hold_a_workflow_fire_back() {
    let f = fixture().await;
    target(&f, "single", json!({ "kind": "manual" }), json!({})).await;
    schedule::trigger_fired(&f.registry, "single", "gary", Some("r1"))
        .await
        .unwrap();
    let held = schedule::trigger_fired(&f.registry, "single", "gary", Some("r2")).await;
    assert!(held.is_err(), "{held:?}");
    let last = schedule::get(&f.pool, "single")
        .await
        .unwrap()
        .last_fire
        .unwrap();
    assert_eq!(last.outcome, "skipped", "{last:?}");
    assert_eq!(workflow_runs(&f.pool, "single").await.len(), 1);

    target(
        &f,
        "hourly",
        json!({ "kind": "manual" }),
        json!({ "overlap": "parallel", "maxConcurrent": 10, "maxRunsPerHour": 1 }),
    )
    .await;
    schedule::trigger_fired(&f.registry, "hourly", "gary", Some("r1"))
        .await
        .unwrap();
    let held = schedule::trigger_fired(&f.registry, "hourly", "gary", Some("r2")).await;
    assert!(held.is_err(), "{held:?}");
    let last = schedule::get(&f.pool, "hourly")
        .await
        .unwrap()
        .last_fire
        .unwrap();
    assert_eq!(last.outcome, "rate_limited", "{last:?}");
    assert_eq!(workflow_runs(&f.pool, "hourly").await.len(), 1);
}

/// The kill switch refuses a workflow fire; `lastFire` says so and what to do.
#[tokio::test]
async fn the_kill_switch_refuses_a_workflow_fire() {
    let f = fixture().await;
    target(&f, "nightly", json!({ "kind": "manual" }), json!({})).await;
    runs::set_kill_switch(&f.pool, true, "gary").await.unwrap();
    let refused = schedule::trigger_fired(&f.registry, "nightly", "gary", Some("r1")).await;
    assert!(refused.is_err());
    let last = schedule::get(&f.pool, "nightly")
        .await
        .unwrap()
        .last_fire
        .unwrap();
    assert_eq!(last.outcome, "refused");
    let sentence = last.not_firing.unwrap_or_default();
    assert!(sentence.contains("kill switch"), "{sentence}");
    assert!(workflow_runs(&f.pool, "nightly").await.is_empty());
}

/// The description says which workflow the schedule starts.
#[tokio::test]
async fn the_description_says_it_starts_the_workflow() {
    let schedule: Schedule = serde_json::from_value(schedule_body(
        "nightly",
        json!({ "kind": "manual" }),
        json!({}),
    ))
    .unwrap();
    let text = describe::schedule(&schedule).text;
    assert!(text.contains("starts workflow flow"), "{text}");
}

/// Review round 1: `parallel` starts a workflow run per fire only while
/// fewer than `maxConcurrent` of the schedule's workflow runs are going; a
/// fire over it is skipped. `queue` (a workflow run does not wait in a
/// queue) starts each fire.
#[tokio::test]
async fn parallel_is_bounded_by_max_concurrent_and_queue_starts_each_fire() {
    let f = fixture().await;
    target(
        &f,
        "pair",
        json!({ "kind": "manual" }),
        json!({ "overlap": "parallel", "maxConcurrent": 2 }),
    )
    .await;
    for key in ["r1", "r2"] {
        schedule::trigger_fired(&f.registry, "pair", "gary", Some(key))
            .await
            .unwrap();
    }
    let held = schedule::trigger_fired(&f.registry, "pair", "gary", Some("r3")).await;
    assert!(held.is_err(), "{held:?}");
    let last = schedule::get(&f.pool, "pair")
        .await
        .unwrap()
        .last_fire
        .unwrap();
    assert_eq!(last.outcome, "skipped", "{last:?}");
    assert!(
        last.reason
            .contains("2 workflow runs are going; the limit is 2"),
        "{last:?}"
    );
    assert_eq!(workflow_runs(&f.pool, "pair").await.len(), 2);

    target(
        &f,
        "line",
        json!({ "kind": "manual" }),
        json!({ "overlap": "queue" }),
    )
    .await;
    for key in ["r1", "r2", "r3"] {
        schedule::trigger_fired(&f.registry, "line", "gary", Some(key))
            .await
            .unwrap();
    }
    assert_eq!(workflow_runs(&f.pool, "line").await.len(), 3);
}

/// Review round 8 F1: the workflow runs a schedule started are read by its
/// id in the store, newest first, so another schedule of the same workflow
/// that fires more often does not push them out of the list.
#[tokio::test]
async fn the_workflow_runs_of_a_schedule_are_read_by_its_id() {
    let f = fixture().await;
    let insert = |id: &str, schedule: Option<&str>, at: i64| {
        sqlx::query(
            "INSERT INTO orch_workflow_runs
             (id, workflow_id, workflow_version, body, state, schedule_id, trigger_kind, created_at)
             VALUES (?1, 'flow', 1, '{}', 'completed', ?2, 'schedule', ?3)",
        )
        .bind(id.to_string())
        .bind(schedule.map(str::to_string))
        .bind(at)
        .execute(&f.pool)
    };
    insert("rare-1", Some("rare"), 1).await.unwrap();
    insert("rare-2", Some("rare"), 2).await.unwrap();
    for i in 0..5 {
        insert(&format!("often-{i}"), Some("often"), 100 + i)
            .await
            .unwrap();
    }
    insert("by-hand", None, 200).await.unwrap();
    // The workflow's newest runs hold none of `rare`'s.
    let newest = workflow::history(&f.pool, Some("flow"), 3).await.unwrap();
    assert!(newest
        .iter()
        .all(|run| run.schedule_id.as_deref() != Some("rare")));
    let rare = workflow::schedule_history(&f.pool, "rare", 3)
        .await
        .unwrap();
    let ids: Vec<&str> = rare.iter().map(|run| run.id.as_str()).collect();
    assert_eq!(ids, ["rare-2", "rare-1"]);
    let often = workflow::schedule_history(&f.pool, "often", 2)
        .await
        .unwrap();
    let ids: Vec<&str> = often.iter().map(|run| run.id.as_str()).collect();
    assert_eq!(ids, ["often-4", "often-3"]);
    assert!(workflow::schedule_history(&f.pool, "none", 5)
        .await
        .unwrap()
        .is_empty());
}

/// Emit one `custom.deploy` event, let the scheduler handle it, and return
/// the event id and the run id its one outcome stored.
async fn deploy_event(f: &Fixture) -> (String, String) {
    let event = events::emit(
        &f.pool,
        NewEvent {
            r#type: "custom.deploy".into(),
            source: "watcher".into(),
            payload: json!({ "version": "1.2.3" }),
            dedupe_key: None,
            causation_run: None,
        },
    )
    .await
    .unwrap();
    events::process(&f.registry).await.unwrap();
    let outcomes = events::outcomes(&f.pool, &event.id).await.unwrap();
    assert_eq!(outcomes.len(), 1, "{outcomes:?}");
    assert_eq!(outcomes[0].outcome, "started", "{outcomes:?}");
    (event.id, outcomes[0].run_id.clone().unwrap())
}

/// Store `body` as schedule `id` behind the save's back, as an older ax or
/// a hand edit could.
async fn store_body(f: &Fixture, id: &str, body: Value) {
    let schedule: Schedule = serde_json::from_value(body).unwrap();
    sqlx::query("UPDATE orch_schedules SET body = ?2 WHERE id = ?1")
        .bind(id)
        .bind(serde_json::to_string(&schedule).unwrap())
        .execute(&f.pool)
        .await
        .unwrap();
}

/// 10-R12 S1: a save cannot switch a stored schedule between an agent and a
/// workflow, and an event's row takes its kind from its run, not from the
/// schedule as it is now: a row of a workflow run stays a workflow run's
/// after the schedule was changed to start an agent.
#[tokio::test]
async fn a_row_keeps_its_workflow_run_after_the_schedule_switches_to_an_agent() {
    let f = fixture().await;
    let trigger = json!({ "kind": "event", "eventType": "custom.deploy" });
    target(&f, "deploys", trigger.clone(), json!({})).await;
    let (event, run) = deploy_event(&f).await;
    workflow::cancel(&f.registry, &run, "gary").await.unwrap();

    let agent: Schedule = serde_json::from_value(json!({
        "id": "deploys", "agent": "worker", "prompt": "nightly", "trigger": trigger }))
    .unwrap();
    let refused = schedule::save(&f.registry, agent, "gary")
        .await
        .unwrap_err()
        .to_string();
    assert!(
        refused.contains("schedule deploys starts workflow flow")
            && refused.contains("cannot change it to start an agent"),
        "{refused}"
    );
    let stored = schedule::get(&f.pool, "deploys").await.unwrap();
    assert_eq!(stored.schedule.workflow.as_deref(), Some("flow"));

    // The switch made anyway, behind the save's back.
    store_body(
        &f,
        "deploys",
        json!({ "id": "deploys", "agent": "worker", "prompt": "nightly", "trigger": trigger }),
    )
    .await;
    let detail = events::detail(&f.pool, &event).await.unwrap();
    assert_eq!(detail.rows.len(), 1, "{detail:?}");
    assert_eq!(
        detail.rows[0].workflow.as_deref(),
        Some("flow"),
        "{detail:?}"
    );
    assert_eq!(detail.rows[0].agent, None, "{detail:?}");
    assert_eq!(
        detail.rows[0].run_text().as_deref(),
        Some(format!("workflow run {run}").as_str())
    );
}

/// 10-R12 S1, the other way: an agent run's row stays an agent run's after
/// the schedule was changed to start a workflow, and the save that would do
/// it is refused.
#[tokio::test]
async fn a_row_keeps_its_agent_run_after_the_schedule_switches_to_a_workflow() {
    let f = fixture().await;
    let trigger = json!({ "kind": "event", "eventType": "custom.deploy" });
    let agent: Schedule = serde_json::from_value(json!({
        "id": "deploys", "agent": "worker", "prompt": "nightly", "trigger": trigger }))
    .unwrap();
    schedule::save(&f.registry, agent, "gary").await.unwrap();
    schedule::set_enabled(&f.registry, "deploys", true, "gary")
        .await
        .unwrap();
    let (event, run) = deploy_event(&f).await;

    let flow: Schedule =
        serde_json::from_value(schedule_body("deploys", trigger.clone(), json!({}))).unwrap();
    let refused = schedule::save(&f.registry, flow, "gary")
        .await
        .unwrap_err()
        .to_string();
    assert!(
        refused.contains("schedule deploys starts agent worker")
            && refused.contains("cannot change it to start a workflow"),
        "{refused}"
    );

    store_body(&f, "deploys", schedule_body("deploys", trigger, json!({}))).await;
    let detail = events::detail(&f.pool, &event).await.unwrap();
    assert_eq!(detail.rows.len(), 1, "{detail:?}");
    assert_eq!(
        detail.rows[0].agent.as_deref(),
        Some("worker"),
        "{detail:?}"
    );
    assert_eq!(detail.rows[0].workflow, None, "{detail:?}");
    assert_eq!(
        detail.rows[0].run_text().as_deref(),
        Some(format!("run {run}").as_str())
    );
}

/// 10-R12 S1: a duplicate is a new schedule, so it may start the other
/// kind; a change that keeps the kind is still saved.
#[tokio::test]
async fn a_new_schedule_or_a_same_kind_change_is_saved() {
    let f = fixture().await;
    let trigger = json!({ "kind": "event", "eventType": "custom.deploy" });
    target(&f, "deploys", trigger.clone(), json!({})).await;
    let changed: Schedule = serde_json::from_value(schedule_body(
        "deploys",
        trigger.clone(),
        json!({ "prompt": "changed" }),
    ))
    .unwrap();
    let saved = schedule::save(&f.registry, changed, "gary").await.unwrap();
    assert_eq!(saved.version, 2);
    let copy: Schedule = serde_json::from_value(json!({
        "id": "deploys-copy", "agent": "worker", "prompt": "nightly", "trigger": trigger }))
    .unwrap();
    schedule::save(&f.registry, copy, "gary").await.unwrap();
}

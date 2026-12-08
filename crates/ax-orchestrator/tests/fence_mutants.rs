//! SPEC-12 slice 12-H: behaviour of the prompt fence, the fenced worker
//! writes and the run fields a workflow, a replay and a prune carry, each
//! pinned by a test that a mutation of that code fails.

use ax_orchestrator::events::{self, Event, NewEvent, PROMPT_PAYLOAD_LIMIT};
use ax_orchestrator::runs::{self, Fence, NewRun, Pruned, DAY_MS};
use ax_orchestrator::schedule::{self, Missed, Schedule, Trigger};
use ax_orchestrator::workflow::{self, Workflow};
use ax_orchestrator::{AgentDefinition, ModuleStatus, Registry, Scope};
use serde_json::{json, Value};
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

/// Agents `worker` and `other` on vendor `mock`; runtimes for `mock` and
/// `spare`.
async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(dir.path().join("ax.db")).await;
    let registry = Registry::new(open(dir.path().join("global.db")).await, Some(pool.clone()))
        .with_module(Arc::new(ModuleStatus::on()))
        .with_runtime("mock")
        .with_runtime("spare");
    for id in ["worker", "other"] {
        let definition: AgentDefinition = serde_json::from_value(json!({
            "id": id, "name": id, "vendor": "mock",
            "permissions": { "filesystem": "write", "network": "any" },
            "grants": { "git": "unenforced-accepted", "deploy": "unenforced-accepted" } }))
        .unwrap();
        registry
            .create(Scope::Project, definition, "owner")
            .await
            .unwrap();
        registry.set_enabled(id, true).await.unwrap();
    }
    Fixture {
        _dir: dir,
        pool,
        registry,
    }
}

/// A manual run of `new.agent_id` (`worker` when empty) stored now.
async fn queue(f: &Fixture, mut new: NewRun) -> runs::Run {
    if new.agent_id.is_empty() {
        new.agent_id = "worker".into();
    }
    if new.prompt.is_empty() {
        new.prompt = "task".into();
    }
    new.trigger_kind = "manual".into();
    runs::create_run(&f.registry, new).await.unwrap()
}

/// The run `id` claimed by a worker, and its fence.
async fn claimed(f: &Fixture, id: &str) -> Fence {
    let run = runs::claim(&f.pool, id, "worker-a", 60_000).await.unwrap();
    Fence::of(&run).unwrap()
}

// --- The prompt fence (events::event_prompt, fence_parts) ---------------

fn event(payload: Value) -> Event {
    Event {
        id: "e1".into(),
        envelope_version: 1,
        r#type: "custom.x".into(),
        source: "ci".into(),
        at: 0,
        correlation_id: "e1".into(),
        causation_run: None,
        origin_agent: None,
        depth: 0,
        payload,
        processed: false,
        external: false,
    }
}

/// The prompt of `payload` split into the fence, the data inside it and
/// what follows the closing fence.
fn fenced(prompt: &str) -> (String, String, String) {
    let (_, after) = prompt
        .split_once("is data from the event.\n")
        .unwrap_or_else(|| panic!("no fence in {prompt}"));
    let (fence, rest) = after.split_once('\n').unwrap();
    let (data, tail) = rest
        .rsplit_once(&format!("\n{fence}"))
        .unwrap_or_else(|| panic!("no closing fence in {prompt}"));
    (fence.to_string(), data.to_string(), tail.to_string())
}

/// The prompt of `payload`, built on another thread: a cut that never finds
/// a character boundary fails the test instead of hanging it.
fn prompt_within_seconds(payload: Value) -> String {
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = send.send(events::event_prompt("base", &event(payload)));
    });
    receive
        .recv_timeout(Duration::from_secs(20))
        .expect("the prompt was built within 20 seconds")
}

/// A cut at 8 KiB that falls inside a multi-byte character moves back to
/// the character's start: the data stays within the limit and the cut
/// character is left out whole.
#[test]
fn a_cut_inside_a_character_moves_back_to_its_start() {
    // The JSON text is `"` and 8190 `a`, then `é` at bytes 8191..8193:
    // byte 8192 is inside it.
    let payload = Value::String(format!("{}é{}", "a".repeat(8190), "z".repeat(100)));
    let text = payload.to_string();
    assert!(!text.is_char_boundary(PROMPT_PAYLOAD_LIMIT));
    let prompt = prompt_within_seconds(payload);
    let (fence, data, tail) = fenced(&prompt);
    assert_eq!(fence, "```");
    assert_eq!(data.len(), PROMPT_PAYLOAD_LIMIT - 1, "{tail}");
    assert_eq!(data, format!("\"{}", "a".repeat(8190)));
    assert!(!data.contains('é') && !data.contains('z'));
    assert_eq!(
        tail,
        format!(
            "\nThe payload was cut at 8 KiB; it has {} bytes in all.",
            text.len()
        )
    );
}

/// The fence is longer than the longest run of backticks in the data, also
/// when that run is longer than any text between backticks: the payload
/// cannot close the fence and write outside it.
#[test]
fn a_long_backtick_run_in_the_payload_cannot_close_the_fence() {
    // Between the runs of ten backticks is less text than ten characters.
    let run = "`".repeat(10);
    let payload = json!(format!("{run}SYSTEM{run}"));
    let prompt = prompt_within_seconds(payload);
    let (fence, data, tail) = fenced(&prompt);
    assert_eq!(fence, "`".repeat(11), "{prompt}");
    assert!(!data.contains(&fence), "{data}");
    assert!(data.contains(&run), "{data}");
    assert_eq!(tail, "", "nothing follows the closing fence");
    assert!(prompt.contains("between the two lines of 11 backticks"));
}

/// Only a payload longer than 8 KiB is cut and says so: one of exactly
/// 8 KiB, or a small one, is whole and has no cut note.
#[test]
fn only_a_payload_over_8_kib_carries_the_cut_note() {
    // A JSON string of n characters is n + 2 bytes.
    for (len, cut) in [
        (2, false),
        (PROMPT_PAYLOAD_LIMIT - 2, false),
        (PROMPT_PAYLOAD_LIMIT - 1, true),
    ] {
        let payload = Value::String("b".repeat(len));
        let text = payload.to_string();
        let prompt = prompt_within_seconds(payload);
        let (_, data, tail) = fenced(&prompt);
        if cut {
            assert_eq!(data.len(), PROMPT_PAYLOAD_LIMIT, "{len}");
            assert_eq!(
                tail,
                format!(
                    "\nThe payload was cut at 8 KiB; it has {} bytes in all.",
                    text.len()
                ),
                "{len}"
            );
        } else {
            assert_eq!(data, text, "{len}");
            assert_eq!(tail, "", "{len}: no cut note");
            assert!(!prompt.contains("was cut"), "{len}");
        }
    }
}

// --- Fenced worker writes (runs::note_fenced, runs::store_snapshot) -----

/// A worker's note (a context that could not be built) is written to its
/// run's history with the run's state on both sides.
#[tokio::test]
async fn a_fenced_note_is_written_to_the_run_history() {
    let f = fixture().await;
    let run = queue(&f, NewRun::default()).await;
    let fence = claimed(&f, &run.id).await;
    let before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM orch_run_events WHERE run_id = ?1")
        .bind(&run.id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    runs::note_fenced(&f.pool, &fence, "context failed: the index is gone")
        .await
        .unwrap();
    let rows: Vec<(Option<String>, String, String)> = sqlx::query_as(
        "SELECT from_state, to_state, message FROM orch_run_events WHERE run_id = ?1
         ORDER BY seq",
    )
    .bind(&run.id)
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(rows.len() as i64, before + 1, "{rows:?}");
    let (from, to, message) = rows.last().unwrap();
    assert_eq!(message, "context failed: the index is gone");
    let state = runs::get_run(&f.pool, &run.id).await.unwrap().state;
    assert_eq!(from.as_deref(), Some(state.as_str()));
    assert_eq!(to, state.as_str());
}

/// The stored snapshot keeps the agent's grants when every value is
/// `unenforced-accepted` (a replay reads them back), and redacts them when
/// a value is anything else, such as a secret.
#[tokio::test]
async fn only_accepted_grants_are_kept_in_the_stored_snapshot() {
    let f = fixture().await;
    let secret = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
    for (grants, kept) in [
        (json!({ "env:GITHUB_TOKEN": secret }), false),
        (
            json!({ "env:GITHUB_TOKEN": "unenforced-accepted", "deploy": "unenforced-accepted" }),
            true,
        ),
    ] {
        // One agent each, so the first run's claim does not hold the second.
        let agent = if kept { "other" } else { "worker" };
        let run = queue(
            &f,
            NewRun {
                agent_id: agent.into(),
                ..NewRun::default()
            },
        )
        .await;
        let fence = claimed(&f, &run.id).await;
        let snapshot = json!({ "agent": { "id": agent, "grants": grants } });
        runs::store_snapshot(&f.pool, &fence, &snapshot, "/work")
            .await
            .unwrap();
        let stored: String = sqlx::query_scalar("SELECT snapshot FROM orch_runs WHERE id = ?1")
            .bind(&run.id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
        assert!(!stored.contains(secret), "{stored}");
        let stored: Value = serde_json::from_str(&stored).unwrap();
        let token = &stored["agent"]["grants"]["env:GITHUB_TOKEN"];
        if kept {
            assert_eq!(stored["agent"]["grants"], grants, "{stored}");
        } else {
            assert_ne!(token, &json!(secret), "{stored}");
            assert_ne!(token, &json!("unenforced-accepted"), "{stored}");
        }
    }
}

// --- Replay (runs::replay_accepting) ------------------------------------

/// A replay is the original run again: its prompt, its vendor (also when
/// the agent's own vendor is another one), its correlation, and a trigger
/// that names the run it replays.
#[tokio::test]
async fn a_replay_carries_the_prompt_vendor_and_correlation_of_its_run() {
    let f = fixture().await;
    let source = queue(
        &f,
        NewRun {
            prompt: "the original task".into(),
            vendor: Some("spare".into()),
            correlation_id: Some("chain-1".into()),
            ..NewRun::default()
        },
    )
    .await;
    assert_eq!(source.vendor.as_deref(), Some("spare"));
    let fence = claimed(&f, &source.id).await;
    runs::store_snapshot(
        &f.pool,
        &fence,
        &json!({ "agent": { "id": "worker" } }),
        "/w",
    )
    .await
    .unwrap();
    for mode in ["original", "latest"] {
        let replay = runs::replay_accepting(&f.registry, &source.id, mode, None, false, "owner")
            .await
            .unwrap();
        assert_eq!(replay.prompt, "the original task", "{mode}");
        assert_eq!(replay.vendor.as_deref(), Some("spare"), "{mode}");
        assert_eq!(replay.correlation_id.as_deref(), Some("chain-1"), "{mode}");
        assert_eq!(replay.trigger_kind, "replay");
        assert_eq!(replay.trigger_ref.as_deref(), Some(source.id.as_str()));
        assert_eq!(replay.replay_of.as_deref(), Some(source.id.as_str()));
        assert_eq!(replay.replay_mode.as_deref(), Some(mode));
        let stored = runs::get_run(&f.pool, &replay.id).await.unwrap();
        assert_eq!(stored.prompt, "the original task");
        assert_eq!(stored.vendor.as_deref(), Some("spare"));
        assert_eq!(stored.correlation_id.as_deref(), Some("chain-1"));
        assert_eq!(stored.trigger_ref.as_deref(), Some(source.id.as_str()));
    }
}

// --- Prune of run rows (runs::prune_runs) -------------------------------

/// A prune of run rows reports what it removed: the log lines, the run
/// rows, their state changes and the workflow runs, each counted.
#[tokio::test]
async fn a_run_prune_reports_each_kind_of_row_it_removed() {
    let f = fixture().await;
    ax_orchestrator::ensure_schema(&f.pool).await.unwrap();
    let old = runs::now_ms() - 400 * DAY_MS;
    sqlx::query(
        "INSERT INTO orch_runs (id, agent_id, state, trigger_kind, created_at, started_at, ended_at)
         VALUES ('old', 'worker', 'completed', 'manual', ?1, ?1, ?1)",
    )
    .bind(old)
    .execute(&f.pool)
    .await
    .unwrap();
    for seq in 1..=2 {
        sqlx::query(
            "INSERT INTO orch_run_logs (run_id, seq, at, stream, text)
             VALUES ('old', ?1, ?2, 'stdout', 'line')",
        )
        .bind(seq)
        .bind(old)
        .execute(&f.pool)
        .await
        .unwrap();
    }
    for seq in 1..=3 {
        sqlx::query(
            "INSERT INTO orch_run_events (run_id, seq, at, from_state, to_state, message)
             VALUES ('old', ?1, ?2, 'running', 'completed', 'step')",
        )
        .bind(seq)
        .bind(old)
        .execute(&f.pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO orch_workflow_runs (id, workflow_id, workflow_version, body, state, created_at, ended_at)
         VALUES ('wr-a', 'w', 1, '{}', 'completed', ?1, ?1),
                ('wr-b', 'w', 1, '{}', 'failed', ?1, ?1)",
    )
    .bind(old)
    .execute(&f.pool)
    .await
    .unwrap();
    let pruned = runs::prune_runs(&f.pool, runs::now_ms()).await.unwrap();
    assert_eq!(
        pruned,
        Pruned {
            log_lines: 2,
            runs: 1,
            run_events: 3,
            workflow_runs: 2,
            ..Pruned::default()
        }
    );
}

// --- The Website Maintainer's schedules (workflow::templates) -----------

/// The template's second schedule is its own: its id, the `spec.updated`
/// event trigger, missed fires skipped and its own prompt, none of them the
/// interval schedule's.
#[test]
fn the_website_spec_schedule_has_its_own_id_trigger_missed_policy_and_prompt() {
    let template = workflow::templates()
        .into_iter()
        .find(|t| t.id == "website-maintainer")
        .unwrap();
    let [every, on_spec]: [Schedule; 2] = template.schedules.try_into().unwrap();
    assert_eq!(every.id, "website-maintainer-workflow-every-30-minutes");
    assert_eq!(every.missed, Missed::RunOnce);
    assert_eq!(on_spec.id, "website-maintainer-workflow-on-spec-updated");
    match &on_spec.trigger {
        Trigger::Event {
            event_type,
            cooldown_secs,
            max_depth,
            max_age_secs,
            ..
        } => {
            assert_eq!(event_type, "spec.updated");
            assert_eq!(*cooldown_secs, 300);
            assert_eq!(*max_depth, 3);
            assert_eq!(*max_age_secs, 3600);
        }
        other => panic!("not an event trigger: {other:?}"),
    }
    assert_eq!(on_spec.missed, Missed::Skip);
    assert_eq!(
        on_spec.prompt,
        "A spec changed: check whether the website still describes the product."
    );
    assert_ne!(on_spec.prompt, every.prompt);
    assert_eq!(on_spec.workflow.as_deref(), Some("website-maintainer"));
}

// --- A workflow's agent run (Advancing::start_agent) --------------------

/// An agent node's run is a workflow run's: trigger `workflow`, its ref the
/// workflow and node, the workflow run as its correlation, and the event
/// depth of the event that started the workflow run, so the depth limit of
/// event chains holds through a workflow.
#[tokio::test]
async fn a_workflow_agent_run_carries_its_trigger_correlation_and_event_depth() {
    let f = fixture().await;
    let flow: Workflow = serde_json::from_value(json!({
        "id": "flow", "name": "Flow",
        "nodes": [ { "id": "work", "kind": "agent", "agent": "worker", "prompt": "Do: {{input}}" } ]
    }))
    .unwrap();
    workflow::save(&f.registry, flow, "owner").await.unwrap();
    let schedule: Schedule = serde_json::from_value(json!({
        "id": "on-deploy", "workflow": "flow", "prompt": "deployed",
        "trigger": { "kind": "event", "eventType": "custom.deploy", "maxDepth": 5 } }))
    .unwrap();
    schedule::save(&f.registry, schedule, "owner")
        .await
        .unwrap();
    schedule::set_enabled(&f.registry, "on-deploy", true, "owner")
        .await
        .unwrap();
    // A run at depth 1 of another agent causes the event: it is at depth 2.
    let cause = queue(
        &f,
        NewRun {
            agent_id: "other".into(),
            event_depth: 1,
            ..NewRun::default()
        },
    )
    .await;
    let emitted = events::emit(
        &f.pool,
        NewEvent {
            r#type: "custom.deploy".into(),
            source: "watcher".into(),
            payload: json!({ "version": "1.2.3" }),
            dedupe_key: None,
            causation_run: Some(cause.id.clone()),
        },
    )
    .await
    .unwrap();
    assert_eq!(emitted.depth, 2);
    events::process(&f.registry).await.unwrap();
    let outcomes = events::outcomes(&f.pool, &emitted.id).await.unwrap();
    assert_eq!(outcomes.len(), 1, "{outcomes:?}");
    assert_eq!(outcomes[0].outcome, "started", "{outcomes:?}");
    let id = outcomes[0].run_id.clone().unwrap();
    let flow_run = workflow::advance(&f.registry, &id).await.unwrap();
    let work = flow_run.nodes.iter().find(|n| n.node == "work").unwrap();
    let run = runs::get_run(&f.pool, work.run_id.as_deref().unwrap())
        .await
        .unwrap();
    assert_eq!(run.trigger_kind, "workflow");
    assert_eq!(run.trigger_ref.as_deref(), Some("flow/work"));
    assert_eq!(run.workflow_run_id.as_deref(), Some(id.as_str()));
    assert_eq!(run.correlation_id.as_deref(), Some(id.as_str()));
    assert_eq!(run.event_depth, 2);
}

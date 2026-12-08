//! SPEC-05 X1, phase 12 slice 12-H: each redaction call site of the
//! orchestrator that a call-site mutation run left uncovered has a test of
//! its own here. Every test drives the public API so that a secret-shaped
//! value passes through exactly one site, then reads the stored row and
//! checks that the secret is gone and the redaction marker is there.
//!
//! The sites a test cannot tell apart from their mutation are explained in
//! the comment at the end of this file.

use ax_orchestrator::exec::{self, ContextProvider, Enforced, ExecOptions, ShellRuntime};
use ax_orchestrator::runs::{self, Fence, NewRun, Outcome, Requeue, RunState};
use ax_orchestrator::settings::MachineSettings;
use ax_orchestrator::workflow::{self, Workflow, WorkflowRun};
use ax_orchestrator::{AgentDefinition, ModuleStatus, Registry, ResolvedAgent, Scope};
use serde_json::{json, Value};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::sync::Arc;
use std::time::Duration;

/// A GitHub token as it appears in text, and the part that must never be
/// stored (the same sample as `leaks.rs`).
const GITHUB_TOKEN: &str = "ghp_R8xKq2mZ7vLp4Ns9Tc3Wd6Yb1Hf5Jg0Ae2Q";
const GITHUB_BODY: &str = "R8xKq2mZ7vLp4Ns9Tc3Wd6Yb1Hf5Jg0Ae2Q";
/// A password in a `key=value` pair, and its value.
const PASSWORD_PAIR: &str = "password=hunter2hunter2";
const PASSWORD_BODY: &str = "hunter2hunter2";
const MARKER: &str = "[redacted]";

/// Free text that carries both secrets.
fn secret_text() -> String {
    format!("deploy with {GITHUB_TOKEN} and {PASSWORD_PAIR}")
}

/// `stored` holds neither secret and does hold the redaction marker.
fn assert_masked(what: &str, stored: &str) {
    for secret in [GITHUB_BODY, PASSWORD_BODY] {
        assert!(
            !stored.contains(secret),
            "{what} stores the secret {secret}: {stored}"
        );
    }
    assert!(
        stored.contains(MARKER),
        "{what} has no redaction marker: {stored}"
    );
}

struct Fixture {
    dir: tempfile::TempDir,
    pool: SqlitePool,
    registry: Registry,
}

async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let open = |name: &str| {
        SqlitePoolOptions::new().connect_with(
            SqliteConnectOptions::new()
                .filename(dir.path().join(name))
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal)
                .busy_timeout(Duration::from_secs(20)),
        )
    };
    let pool = open("ax.db").await.unwrap();
    let registry = Registry::new(open("global.db").await.unwrap(), Some(pool.clone()))
        .with_module(Arc::new(ModuleStatus::on()))
        .with_runtime("mock");
    add_agent(
        &registry,
        json!({ "id": "worker", "name": "worker", "vendor": "mock" }),
    )
    .await;
    // Its runs wait for a person's approval.
    add_agent(
        &registry,
        json!({ "id": "careful", "name": "careful", "vendor": "mock",
                "executionPolicy": { "requiresApproval": true } }),
    )
    .await;
    Fixture {
        dir,
        pool,
        registry,
    }
}

async fn add_agent(registry: &Registry, body: Value) {
    let mut body = body;
    body["permissions"] = json!({ "filesystem": "write", "network": "any", "gitCommit": true,
                                  "gitPush": true, "deploy": true });
    body["grants"] = json!({ "git": "unenforced-accepted", "deploy": "unenforced-accepted" });
    let id = body["id"].as_str().unwrap().to_string();
    let definition: AgentDefinition = serde_json::from_value(body).unwrap();
    registry
        .create(Scope::Project, definition, "owner")
        .await
        .unwrap();
    registry.set_enabled(&id, true).await.unwrap();
}

async fn save_flow(f: &Fixture, id: &str, nodes: Value) {
    let flow: Workflow =
        serde_json::from_value(json!({ "id": id, "name": id, "nodes": nodes })).unwrap();
    workflow::save(&f.registry, flow, "owner").await.unwrap();
}

/// A queued run of `worker`, claimed by a worker: the fence it writes with.
async fn claimed_run(f: &Fixture) -> Fence {
    let run = runs::create_run(
        &f.registry,
        NewRun {
            agent_id: "worker".into(),
            prompt: "task".into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await
    .unwrap();
    let claimed = runs::claim(&f.pool, &run.id, "w", 60_000).await.unwrap();
    Fence::of(&claimed).unwrap()
}

fn failed_outcome(message: &str) -> Outcome {
    Outcome {
        state: RunState::Failed,
        message: message.into(),
        exit_code: Some(1),
        output: None,
        cost_usd: None,
        turns: None,
        vendor_session: None,
    }
}

async fn node_message(pool: &SqlitePool, run: &str, node: &str) -> String {
    sqlx::query_scalar(
        "SELECT message FROM orch_workflow_nodes WHERE workflow_run_id = ?1 AND node_id = ?2",
    )
    .bind(run)
    .bind(node)
    .fetch_one(pool)
    .await
    .unwrap()
}

fn state<'a>(run: &'a WorkflowRun, node: &str) -> &'a str {
    &run.nodes.iter().find(|n| n.node == node).unwrap().state
}

// ------------------------------------------------------------- exec.rs

/// A context provider whose context carries both secrets.
struct SecretNotes;

impl ContextProvider for SecretNotes {
    fn context<'a>(
        &'a self,
        _agent: &'a ResolvedAgent,
        _prompt: &'a str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<Option<exec::BuiltContext>, String>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async move { Ok(Some(format!("notes\n{}\n", secret_text()).into())) })
    }
}

/// Site exec.rs `execute` (`let context = ... crate::redact(&built.text)`):
/// the context ax builds is redacted before it goes into the prompt the
/// runtime is given, and the sealed `contextHash` is the hash of that
/// redacted context. The runtime writes the prompt it got to a file that no
/// later redaction touches.
#[tokio::test]
async fn the_context_given_to_the_runtime_is_redacted() {
    let f = fixture().await;
    runs::create_run(
        &f.registry,
        NewRun {
            agent_id: "worker".into(),
            prompt: "task".into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await
    .unwrap();
    let seen = f.dir.path().join("prompt-seen.txt");
    let runtime = ShellRuntime {
        vendor: "mock".into(),
        script: format!("cat > '{}'; echo done", seen.display()),
        enforced: Enforced::default(),
    };
    let options = ExecOptions {
        poll: Duration::from_millis(50),
        context: Some(Arc::new(SecretNotes)),
        ..ExecOptions::local(f.dir.path(), true)
    };
    let done = exec::work_once(&f.registry, &options, Some(&runtime))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(done.state, RunState::Completed, "{done:?}");
    let prompt = std::fs::read_to_string(&seen).unwrap();
    assert!(prompt.contains("notes"), "{prompt}");
    assert_masked("the prompt given to the runtime", &prompt);
    let snapshot: String = sqlx::query_scalar("SELECT snapshot FROM orch_runs WHERE id = ?1")
        .bind(&done.id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    let snapshot: Value = serde_json::from_str(&snapshot).unwrap();
    let context = snapshot["context"].as_str().unwrap();
    assert_masked("the sealed context", context);
    assert_eq!(
        snapshot["contextHash"].as_str(),
        Some(ax_orchestrator::content_hash(context).as_str()),
        "the sealed hash is not the hash of the redacted context"
    );
}

// ------------------------------------------------------------- runs.rs

/// Site runs.rs `audit_in` (`.bind(crate::redact(detail))`): the reason a
/// worker gives for another attempt is redacted in its `run.requeue` audit
/// row.
#[tokio::test]
async fn a_requeue_reason_is_redacted_in_its_audit_row() {
    let f = fixture().await;
    let fence = claimed_run(&f).await;
    let (_, ended) = runs::finish_or_retry(
        &f.pool,
        &fence,
        failed_outcome("exit 1"),
        Some(Requeue {
            reason: secret_text(),
            delay_ms: 0,
            machine: MachineSettings::default(),
        }),
    )
    .await
    .unwrap();
    assert_eq!(ended, RunState::Failed);
    let detail: String = sqlx::query_scalar(
        "SELECT detail FROM orch_audit WHERE action = 'run.requeue' AND subject = ?1",
    )
    .bind(&fence.run_id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert!(detail.starts_with("deploy with"), "{detail}");
    assert_masked("the run.requeue audit detail", &detail);
}

/// Site runs.rs `add_event` (`.bind(crate::redact(message))`): a note a
/// worker writes to its run's history is redacted in `orch_run_events`.
#[tokio::test]
async fn a_note_in_a_run_history_is_redacted() {
    let f = fixture().await;
    let fence = claimed_run(&f).await;
    runs::note_fenced(
        &f.pool,
        &fence,
        &format!("context failed: {}", secret_text()),
    )
    .await
    .unwrap();
    let message: String = sqlx::query_scalar(
        "SELECT message FROM orch_run_events WHERE run_id = ?1 ORDER BY seq DESC LIMIT 1",
    )
    .bind(&fence.run_id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert!(message.starts_with("context failed:"), "{message}");
    assert_masked("the run event message", &message);
}

/// Site runs.rs `redact_snapshot` (`ax_utils::redact::redact_json`): the
/// snapshot a worker stores is redacted value by value, in the run row and
/// in its sealed manifest; the agent's grants stay as they are.
#[tokio::test]
async fn a_stored_snapshot_is_redacted_in_the_run_and_its_manifest() {
    let f = fixture().await;
    let fence = claimed_run(&f).await;
    let snapshot = json!({
        "runId": fence.run_id,
        "prompt": secret_text(),
        "agent": { "id": "worker",
                   "grants": { "env:GITHUB_TOKEN": "unenforced-accepted" } },
    });
    runs::store_snapshot(&f.pool, &fence, &snapshot, "/work")
        .await
        .unwrap();
    let (stored, manifest): (String, String) = sqlx::query_as(
        "SELECT run.snapshot, manifest.body FROM orch_runs AS run
           JOIN orch_context_manifests AS manifest ON manifest.id = run.manifest_id
         WHERE run.id = ?1",
    )
    .bind(&fence.run_id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_masked("the run snapshot", &stored);
    assert_masked("the context manifest", &manifest);
    let stored: Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(
        stored["agent"]["grants"]["env:GITHUB_TOKEN"],
        json!("unenforced-accepted")
    );
}

/// Site runs.rs `finish_or_retry` (`error` column,
/// `(state != Completed).then(|| crate::redact(&message))`): the message a
/// worker ends its run with is redacted in the run's `error`.
#[tokio::test]
async fn a_failure_message_is_redacted_in_the_run_error() {
    let f = fixture().await;
    let fence = claimed_run(&f).await;
    let run = runs::finish(&f.pool, &fence, failed_outcome(&secret_text()))
        .await
        .unwrap();
    assert_eq!(run.state, RunState::Failed);
    let error: Option<String> = sqlx::query_scalar("SELECT error FROM orch_runs WHERE id = ?1")
        .bind(&fence.run_id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    let error = error.expect("a failed run stores its error");
    assert!(error.starts_with("deploy with"), "{error}");
    assert_masked("the run error", &error);
}

// --------------------------------------------------------- workflow.rs

/// Site workflow.rs `step_fenced` (`.bind(crate::redact(message))`): a
/// person's reason for rejecting an approval node is redacted in the node's
/// message.
#[tokio::test]
async fn a_reject_reason_is_redacted_on_the_approval_node() {
    let f = fixture().await;
    save_flow(&f, "asks", json!([{ "id": "ask", "kind": "approval" }])).await;
    let run = workflow::start(&f.registry, "asks", "", "owner")
        .await
        .unwrap();
    assert_eq!(state(&run, "ask"), "waiting_for_approval");
    let run = workflow::reject_node(&f.registry, &run.id, "ask", "owner", &secret_text())
        .await
        .unwrap();
    assert_eq!(state(&run, "ask"), "failed");
    let message = node_message(&f.pool, &run.id, "ask").await;
    assert!(message.starts_with("rejected by owner: "), "{message}");
    assert_masked("the rejected node's message", &message);
}

/// Site workflow.rs `reject_waiting_run` (`.bind(crate::redact(message))`):
/// a person's reason for rejecting an agent node whose run waits for run
/// approval is redacted in the node's message.
#[tokio::test]
async fn a_reject_reason_is_redacted_on_an_agent_node_waiting_for_run_approval() {
    let f = fixture().await;
    save_flow(
        &f,
        "gated",
        json!([{ "id": "work", "kind": "agent", "agent": "careful", "prompt": "go" }]),
    )
    .await;
    let run = workflow::start(&f.registry, "gated", "", "owner")
        .await
        .unwrap();
    assert_eq!(state(&run, "work"), "running");
    let run = workflow::reject_node(&f.registry, &run.id, "work", "owner", &secret_text())
        .await
        .unwrap();
    assert_eq!(state(&run, "work"), "failed");
    let message = node_message(&f.pool, &run.id, "work").await;
    assert!(message.starts_with("rejected by owner: "), "{message}");
    assert_masked("the rejected agent node's message", &message);
}

/// Site workflow.rs `audit_failure` (`let detail = crate::redact(error)`):
/// an advance error that quotes a secret is audited once, redacted, and not
/// again on the next tick. The audit writer redacts the row it stores as
/// well, so the comparison with the last row is what tells the two apart: an
/// unredacted detail never equals the stored one, and every tick would add a
/// row.
#[tokio::test]
async fn an_advance_failure_quoting_a_secret_is_audited_once_redacted() {
    let f = fixture().await;
    save_flow(
        &f,
        "pause",
        json!([{ "id": "hold", "kind": "wait", "secs": 3600 }]),
    )
    .await;
    let broken = workflow::start(&f.registry, "pause", "", "owner")
        .await
        .unwrap();
    // The stored definition no longer parses, and the parse error quotes the
    // node kind it does not know: a secret-shaped one.
    let body = format!(
        r#"{{"id":"pause","name":"pause","nodes":[{{"id":"hold","kind":"{GITHUB_TOKEN}"}}]}}"#
    );
    sqlx::query("UPDATE orch_workflow_runs SET body = ?1 WHERE id = ?2")
        .bind(&body)
        .bind(&broken.id)
        .execute(&f.pool)
        .await
        .unwrap();
    let error = workflow::advance(&f.registry, &broken.id)
        .await
        .expect_err("a body that does not parse cannot be advanced")
        .to_string();
    assert!(error.contains(GITHUB_BODY), "the error quotes it: {error}");
    for _ in 0..2 {
        workflow::advance_all(&f.registry).await.unwrap();
    }
    let audited: Vec<String> = sqlx::query_scalar(
        "SELECT detail FROM orch_audit WHERE action = 'workflow.advance_failed' AND subject = ?1",
    )
    .bind(&broken.id)
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(audited.len(), 1, "audited once: {audited:?}");
    assert!(audited[0].contains("unknown variant"), "{audited:?}");
    assert!(!audited[0].contains(GITHUB_BODY), "{audited:?}");
    assert!(audited[0].contains(MARKER), "{audited:?}");
}

/// Site workflow.rs `cancel` (`crate::redact(&format!("cancelled by
/// {actor}"))`): the actor is the caller's text (a client's name over MCP);
/// a secret-shaped one is redacted in the message of every node the cancel
/// ends.
#[tokio::test]
async fn a_secret_shaped_actor_is_redacted_on_the_nodes_a_cancel_ends() {
    let f = fixture().await;
    save_flow(
        &f,
        "ship",
        json!([{ "id": "build", "kind": "agent", "agent": "worker", "prompt": "go" }]),
    )
    .await;
    let run = workflow::start(&f.registry, "ship", "", "owner")
        .await
        .unwrap();
    let run = workflow::cancel(&f.registry, &run.id, GITHUB_TOKEN)
        .await
        .unwrap();
    assert_eq!(state(&run, "build"), "cancelled");
    let message = node_message(&f.pool, &run.id, "build").await;
    assert_eq!(message, format!("cancelled by {MARKER}"));
}

/// Site workflow.rs `retry_node` (`crate::redact(&format!("retried by
/// {actor}"))`): a secret-shaped actor is redacted in the message of the
/// node it retries. The node's new run takes it to `running`, which keeps
/// the message.
#[tokio::test]
async fn a_secret_shaped_actor_is_redacted_on_the_node_it_retries() {
    let f = fixture().await;
    save_flow(
        &f,
        "ship",
        json!([{ "id": "build", "kind": "agent", "agent": "worker", "prompt": "go" }]),
    )
    .await;
    let run = workflow::start(&f.registry, "ship", "", "owner")
        .await
        .unwrap();
    workflow::cancel(&f.registry, &run.id, "owner")
        .await
        .unwrap();
    let run = workflow::retry_node(&f.registry, &run.id, "build", GITHUB_TOKEN)
        .await
        .unwrap();
    assert_eq!(state(&run, "build"), "running");
    let message = node_message(&f.pool, &run.id, "build").await;
    assert_eq!(message, format!("retried by {MARKER}"));
}

// Sites no test can tell from their mutation (equivalent mutants):
//
// - workflow.rs `record_output`, the `output_error` text
//   (`crate::redact(&format!("output does not match its schema: {why}"))`).
//   `why` comes from `conform`/`structured_output`, which never quote the
//   result's value: it is a path built from the schema's property names
//   (each checked by `valid_name`: ASCII letters, digits, `_` and `-`) and
//   fixed words or numbers from the schema. A name only ever appears after
//   `$.` inside one token, and no rule of the redactor matches a token or a
//   separator-delimited piece that starts with `$.`; so no secret can reach
//   this text, and redacting it changes nothing a secret could be in. (The
//   one change the redactor can make here is to over-redact the word after
//   a path whose last name is secret-like, as in `$.token: [redacted] a
//   string`; that text holds no secret.)
//
// - workflow.rs `step_attempt` (`.bind(crate::redact(message))`). Its only
//   callers are in `run_ended`, and its message is made of the attempt and
//   retry counts, the run's id and state, and `cause`: the message of the
//   run's last event, read back from `orch_run_events`, which `add_event`
//   (runs.rs) redacted when it was written and which no other writer fills
//   (the schema migration writes one fixed sentence). Redaction is
//   idempotent, so a second pass over that text changes nothing.
//
// - workflow.rs `block` (`mine.message == crate::redact(reason)`). The node
//   message it compares with is stored redacted by `step_fenced`, so with
//   the mutation a secret-bearing reason never compares equal and a node
//   that is blocked again takes the `blocked` -> `blocked` step instead of
//   being left as it is. That step writes the same state, the same
//   (redacted) message and keeps `ready_at`; it writes no event or audit
//   row, and the advance's `tried` set keeps it from trying the node again
//   in the same pass. A blocked node blocked twice with the same
//   secret-bearing reason (an agent whose 38-character vendor id the
//   redactor reads as a key, and no runtime for it), then advanced three
//   more times, left the same node row, the same audit, run-event and run
//   counts, the same workflow run row and the same returned statuses with
//   and without the mutation (checked by hand in phase 12, slice 12-H).

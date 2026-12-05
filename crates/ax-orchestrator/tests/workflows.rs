//! Workflows with a stand-in runtime.

use ax_orchestrator::exec::{self, Enforced, ExecOptions, ShellRuntime};
use ax_orchestrator::workflow::{self, Workflow};
use ax_orchestrator::{templates, AgentDefinition, Error, Registry, Scope};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use std::time::Duration;

struct Fixture {
    dir: tempfile::TempDir,
    pool: sqlx::SqlitePool,
    registry: Registry,
}

async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let open = |name: &str| {
        SqlitePoolOptions::new().connect_with(
            SqliteConnectOptions::new()
                .filename(dir.path().join(name))
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal),
        )
    };
    let pool = open("ax.db").await.unwrap();
    let registry = Registry::new(open("global.db").await.unwrap(), Some(pool.clone()))
        .with_module(std::sync::Arc::new(ax_orchestrator::ModuleStatus::on()))
        .with_runtime("mock");
    for id in ["planner", "developer", "reviewer", "fixer"] {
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
        registry,
    }
}

fn flow(nodes: serde_json::Value) -> Workflow {
    serde_json::from_value(json!({ "id": "ship", "name": "Ship", "nodes": nodes })).unwrap()
}

/// Run queued agent runs until none is left; the script decides which agent fails.
async fn drain(f: &Fixture, script: &str) {
    let runtime = ShellRuntime {
        vendor: "mock".into(),
        script: script.into(),
        enforced: Enforced::default(),
    };
    let options = ExecOptions {
        poll: Duration::from_millis(50),
        ..ExecOptions::local(f.dir.path(), true)
    };
    while exec::work_once(&f.registry, &options, Some(&runtime))
        .await
        .unwrap()
        .is_some()
    {}
}

fn state<'a>(run: &'a workflow::WorkflowRun, node: &str) -> &'a str {
    &run.nodes.iter().find(|n| n.node == node).unwrap().state
}

#[test]
fn a_cycle_a_missing_node_and_a_duplicate_are_refused() {
    let cycle = flow(json!([
        { "id": "a", "kind": "approval", "needs": ["b"] },
        { "id": "b", "kind": "approval", "needs": ["a"] }
    ]));
    assert!(matches!(workflow::validate(&cycle), Err(Error::Cycle(_))));
    let missing = flow(json!([{ "id": "a", "kind": "approval", "needs": ["ghost"] }]));
    assert!(workflow::validate(&missing).is_err());
    let twice = flow(json!([{ "id": "a", "kind": "approval" }, { "id": "a", "kind": "approval" }]));
    assert!(workflow::validate(&twice).is_err());
    let untested = flow(json!([
        { "id": "a", "kind": "approval" },
        { "id": "b", "kind": "approval", "when": { "node": "a", "is": "completed" } }
    ]));
    assert!(workflow::validate(&untested).is_err());
    let ordered = flow(json!([
        { "id": "c", "kind": "approval", "needs": ["a", "b"] },
        { "id": "a", "kind": "approval" },
        { "id": "b", "kind": "approval", "needs": ["a"] }
    ]));
    assert_eq!(workflow::validate(&ordered).unwrap(), ["a", "b", "c"]);
}

#[tokio::test]
async fn nodes_run_in_order_in_parallel_and_wait_for_approval() {
    let f = fixture().await;
    let definition = flow(json!([
        { "id": "plan", "kind": "agent", "agent": "planner", "prompt": "plan {{input}}" },
        { "id": "build", "kind": "agent", "prompt": "go", "agent": "developer", "needs": ["plan"] },
        { "id": "review", "kind": "agent", "prompt": "go", "agent": "reviewer", "needs": ["plan"] },
        { "id": "gate", "kind": "approval", "needs": ["build", "review"] },
        { "id": "fix", "kind": "agent", "prompt": "go", "agent": "fixer", "needs": ["review"],
          "when": { "node": "review", "is": "failed" } }
    ]));
    assert_eq!(
        workflow::save(&f.registry, definition.clone(), "gary")
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        workflow::save(&f.registry, definition, "gary")
            .await
            .unwrap(),
        1
    );
    let run = workflow::start(&f.registry, "ship", "the spec", "gary")
        .await
        .unwrap();
    assert_eq!(state(&run, "plan"), "running");
    assert_eq!(state(&run, "build"), "pending");
    drain(&f, "echo ok").await;
    let run = workflow::advance(&f.registry, &run.id).await.unwrap();
    assert_eq!(state(&run, "plan"), "completed");
    assert_eq!(
        (state(&run, "build"), state(&run, "review")),
        ("running", "running")
    );
    let prompt: String = sqlx::query_scalar("SELECT prompt FROM orch_runs WHERE node_id = 'plan'")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    // The input is placed inside a fence it cannot close (SPEC-10 G5).
    assert!(prompt.starts_with("plan \n"), "{prompt}");
    assert!(prompt.contains("```\nthe spec\n```"), "{prompt}");
    drain(&f, "echo ok").await;
    // A new registry over the same stores: the run continues after a restart.
    let run = workflow::advance_all(&f.registry).await.unwrap().remove(0);
    assert_eq!(state(&run, "gate"), "waiting_for_approval");
    assert_eq!(state(&run, "fix"), "skipped", "the review did not fail");
    assert_eq!(run.state, "running");
    assert!(
        workflow::approve_node(&f.registry, &run.id, "build", "gary")
            .await
            .is_err()
    );
    let run = workflow::approve_node(&f.registry, &run.id, "gate", "gary")
        .await
        .unwrap();
    assert_eq!(run.state, "completed");
    assert_eq!(
        workflow::history(&f.pool, Some("ship"), 10)
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn a_failed_node_takes_the_failure_branch_and_stops_what_needed_it() {
    let f = fixture().await;
    let definition = flow(json!([
        { "id": "review", "kind": "agent", "prompt": "go", "agent": "reviewer" },
        { "id": "fix", "kind": "agent", "prompt": "go", "agent": "fixer", "needs": ["review"],
          "when": { "node": "review", "is": "failed" } },
        { "id": "gate", "kind": "approval", "needs": ["review"] }
    ]));
    workflow::save(&f.registry, definition, "gary")
        .await
        .unwrap();
    let run = workflow::start(&f.registry, "ship", "", "gary")
        .await
        .unwrap();
    drain(&f, "test \"$AX_AGENT_ID\" != reviewer").await;
    let run = workflow::advance(&f.registry, &run.id).await.unwrap();
    assert_eq!(state(&run, "review"), "failed");
    assert_eq!(state(&run, "fix"), "running");
    assert_eq!(state(&run, "gate"), "skipped");
    drain(&f, "echo fixed").await;
    let run = workflow::advance(&f.registry, &run.id).await.unwrap();
    assert_eq!(state(&run, "fix"), "completed");
    assert_eq!(run.state, "failed", "a failed node fails the workflow");
}

#[tokio::test]
async fn a_workflow_run_can_be_cancelled_and_templates_install_disabled() {
    let f = fixture().await;
    let definition = flow(json!([
        { "id": "plan", "kind": "agent", "prompt": "go", "agent": "planner" },
        { "id": "gate", "kind": "approval", "needs": ["plan"] }
    ]));
    workflow::save(&f.registry, definition, "gary")
        .await
        .unwrap();
    let run = workflow::start(&f.registry, "ship", "", "gary")
        .await
        .unwrap();
    let run = workflow::cancel(&f.registry, &run.id, "gary")
        .await
        .unwrap();
    assert_eq!(run.state, "cancelled");
    assert!(run.nodes.iter().all(|node| node.state == "cancelled"));
    drain(&f, "echo should-not-run").await;
    let ran: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM orch_runs WHERE state = 'completed'")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(ran, 0);
    let installed = templates::install(
        &f.registry,
        "website-maintainer",
        None,
        Scope::Project,
        "gary",
    )
    .await
    .unwrap();
    assert!(!installed.enabled);
    assert_eq!(installed.source, "template");
    let resolved = f
        .registry
        .resolve("website-maintainer", None)
        .await
        .unwrap()
        .merged;
    assert_eq!(resolved.permissions, Default::default());
    assert_eq!(resolved.execution_policy.timeout_secs, Some(900));
    assert!(
        templates::install(&f.registry, "ghost", None, Scope::Project, "gary")
            .await
            .is_err()
    );
}

/// SPEC-07 U4: of saves that start from one stored version, exactly one is
/// stored; the others are refused with `conflict`, also when they run at the
/// same time. A create of a taken id is refused with `exists`. The same
/// holds for schedules.
#[tokio::test]
async fn saves_based_on_one_version_store_exactly_one() {
    use ax_orchestrator::schedule::{self, Schedule};
    use ax_orchestrator::Expect;
    let f = fixture().await;
    let named = |name: &str| -> Workflow {
        serde_json::from_value(
            json!({ "id": "ship", "name": name, "nodes": [{ "id": "ask", "kind": "approval" }] }),
        )
        .unwrap()
    };
    assert_eq!(
        workflow::save_as(&f.registry, named("first"), "gary", Expect::New)
            .await
            .unwrap(),
        1
    );
    let taken = workflow::save_as(&f.registry, named("again"), "gary", Expect::New)
        .await
        .unwrap_err();
    assert!(matches!(taken, Error::Exists { .. }), "{taken}");
    let attempts = (0..8).map(|n| {
        let registry = f.registry.clone();
        let flow = named(&format!("edit {n}"));
        tokio::spawn(
            async move { workflow::save_as(&registry, flow, "gary", Expect::Version(1)).await },
        )
    });
    let mut stored = 0;
    for attempt in attempts {
        match attempt.await.unwrap() {
            Ok(version) => {
                assert_eq!(version, 2);
                stored += 1;
            }
            Err(Error::Changed {
                current, based_on, ..
            }) => assert_eq!((current, based_on), (2, 1)),
            Err(other) => panic!("{other}"),
        }
    }
    assert_eq!(stored, 1);
    let (_, version) = workflow::get(&f.pool, "ship").await.unwrap();
    assert_eq!(version, 2);
    let revisions: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM orch_workflow_revisions WHERE workflow_id = 'ship'",
    )
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(revisions, 2);
    // A save that lands between the check and the write: the trigger bumps
    // the stored version just before the write, as that save would.
    sqlx::query(
        "CREATE TRIGGER other_save BEFORE INSERT ON orch_workflows
         BEGIN UPDATE orch_workflows SET version = version + 1 WHERE id = NEW.id; END",
    )
    .execute(&f.pool)
    .await
    .unwrap();
    let late = workflow::save_as(&f.registry, named("late"), "gary", Expect::Version(2))
        .await
        .unwrap_err();
    // The trigger's bump is undone with the refused write, so the stored
    // version reads 2 again afterwards; a real other save would have committed.
    assert!(matches!(late, Error::Changed { based_on: 2, .. }), "{late}");
    let (kept, _) = workflow::get(&f.pool, "ship").await.unwrap();
    assert_ne!(kept.name, "late");

    let nightly = |prompt: &str| -> Schedule {
        serde_json::from_value(json!({ "id": "nightly", "agent": "planner", "trigger": { "kind": "manual" }, "prompt": prompt }))
            .unwrap()
    };
    schedule::save_as(&f.registry, nightly("a"), "gary", Expect::New)
        .await
        .unwrap();
    let attempts = (0..8).map(|n| {
        let registry = f.registry.clone();
        let body = nightly(&format!("edit {n}"));
        tokio::spawn(
            async move { schedule::save_as(&registry, body, "gary", Expect::Version(1)).await },
        )
    });
    let mut stored = 0;
    for attempt in attempts {
        match attempt.await.unwrap() {
            Ok(record) => {
                assert_eq!(record.version, 2);
                stored += 1;
            }
            Err(Error::Changed { .. }) => {}
            Err(other) => panic!("{other}"),
        }
    }
    assert_eq!(stored, 1);
    sqlx::query(
        "CREATE TRIGGER other_schedule_save BEFORE INSERT ON orch_schedules
         BEGIN UPDATE orch_schedules SET version = version + 1 WHERE id = NEW.id; END",
    )
    .execute(&f.pool)
    .await
    .unwrap();
    let late = schedule::save_as(&f.registry, nightly("late"), "gary", Expect::Version(2))
        .await
        .unwrap_err();
    assert!(matches!(late, Error::Changed { based_on: 2, .. }), "{late}");
    assert_ne!(
        schedule::get(&f.pool, "nightly")
            .await
            .unwrap()
            .schedule
            .prompt,
        "late"
    );
    let missing = schedule::save_as(
        &f.registry,
        serde_json::from_value(
            json!({ "id": "none", "agent": "planner", "trigger": { "kind": "manual" } }),
        )
        .unwrap(),
        "gary",
        Expect::Version(1),
    )
    .await
    .unwrap_err();
    assert_eq!(missing.to_string(), "schedule none does not exist");
}

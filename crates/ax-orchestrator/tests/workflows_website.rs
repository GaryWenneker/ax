//! SPEC-10 U7 and scenario 10 (AOO-10-06): the Website Maintainer reference
//! workflow template. `inspect` → (needsUpdate = true) `update` →
//! `validate` → (passed = true) `approve` → `deploy`, with structured
//! outputs and guards, installed from the template with its agents and its
//! paused reference schedules, and started by a `spec.updated` event. The
//! runtime is a shell script that answers per step; the deploy step is a
//! stand-in that appends a line to a file. No paid runtime, no network, no
//! deployment.

use ax_orchestrator::events::{self, NewEvent};
use ax_orchestrator::exec::{self, Enforced, ExecOptions, ShellRuntime};
use ax_orchestrator::schedule::{self, Trigger};
use ax_orchestrator::workflow::{self, NodeKind, WorkflowRun};
use ax_orchestrator::{templates, Error, ModuleStatus, Registry, Scope};
use serde_json::{json, Value};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

const TEMPLATE: &str = "website-maintainer";

struct Fixture {
    dir: tempfile::TempDir,
    pool: SqlitePool,
    registry: Registry,
}

async fn open(path: PathBuf) -> SqlitePool {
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
    Fixture {
        dir,
        pool,
        registry,
    }
}

/// What an operator does after installing the agent templates: a vendor,
/// the grants for what the runtime does not enforce (this runtime enforces
/// nothing, so the deployment restriction too), the deploy permission on the
/// deployer only, and enable.
async fn prepare_agents(f: &Fixture) {
    for id in ["website-maintainer", "website-deployer"] {
        templates::install(&f.registry, id, None, Scope::Project, "gary")
            .await
            .unwrap();
        let record = f.registry.get(id).await.unwrap();
        let mut body = serde_json::to_value(&record.definition).unwrap();
        body["vendor"] = json!("mock");
        let grants = json!({ "network": "unenforced-accepted",
            "filesystem": "unenforced-accepted", "tools": "unenforced-accepted",
            "git": "unenforced-accepted", "deploy": "unenforced-accepted" });
        if id == "website-deployer" {
            body["permissions"] = json!({ "deploy": true });
        }
        body["grants"] = grants;
        let definition = serde_json::from_value(body).unwrap();
        f.registry
            .save(id, definition, record.version, "gary")
            .await
            .unwrap();
        f.registry.set_enabled(id, true).await.unwrap();
    }
}

/// A runtime that answers per step from the step line in the prompt; the
/// deploy step appends to `deploys` (a stand-in deploy command).
fn script(deploys: &std::path::Path) -> String {
    format!(
        r#"input=$(cat)
case "$input" in
  *"Website Maintainer step: inspect"*)
    case "$input" in
      *E2E-NEEDS-UPDATE:false*) printf '%s' '{{"needsUpdate":false,"summary":"the site matches the product"}}' ;;
      *) printf '%s' '{{"needsUpdate":true,"summary":"the install page names an old command"}}' ;;
    esac ;;
  *"Website Maintainer step: update"*) printf '%s' '{{"changed":true,"files":["site/install.md","site/index.md"]}}' ;;
  *"Website Maintainer step: validate"*) printf '%s' '{{"passed":true,"report":"build and link check passed"}}' ;;
  *"Website Maintainer step: deploy"*) echo deployed >> '{}'; printf '%s' '{{"deployed":true,"report":"stand-in deploy: nothing left this machine"}}' ;;
  *) printf '%s' '{{}}' ;;
esac
"#,
        deploys.display()
    )
}

/// Advance the workflow run and execute its queued runs until it stops
/// moving: it waits for a person or has ended.
async fn settle(f: &Fixture, id: &str, script: &str) -> WorkflowRun {
    let runtime = ShellRuntime {
        vendor: "mock".into(),
        script: script.into(),
        enforced: Enforced::default(),
    };
    let options = ExecOptions {
        poll: Duration::from_millis(50),
        ..ExecOptions::local(f.dir.path(), true)
    };
    let mut last = workflow::advance(&f.registry, id).await.unwrap();
    for _ in 0..20 {
        while exec::work_once(&f.registry, &options, Some(&runtime))
            .await
            .unwrap()
            .is_some()
        {}
        let now = workflow::advance(&f.registry, id).await.unwrap();
        if now == last {
            return now;
        }
        last = now;
    }
    last
}

fn node<'a>(run: &'a WorkflowRun, id: &str) -> &'a workflow::NodeStatus {
    run.nodes.iter().find(|n| n.node == id).unwrap()
}

fn live(run: &WorkflowRun, id: &str) -> String {
    let value: Value = serde_json::to_value(run).unwrap();
    value["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["node"] == id)
        .map(|n| n["liveState"].as_str().unwrap_or_default().to_string())
        .unwrap()
}

fn deploys(path: &std::path::Path) -> usize {
    std::fs::read_to_string(path)
        .map(|text| text.lines().count())
        .unwrap_or(0)
}

async fn agent_runs(pool: &SqlitePool, workflow_run: &str) -> Vec<(String, String)> {
    sqlx::query_as("SELECT node_id, state FROM orch_runs WHERE workflow_run_id = ?1 ORDER BY rowid")
        .bind(workflow_run)
        .fetch_all(pool)
        .await
        .unwrap()
}

/// The template is the reference of U7: five nodes with their kinds,
/// agents, schemas (a list of strings for `files`) and guards; the agents
/// it runs are agent templates; its two schedules are an interval and a
/// `spec.updated` event trigger that start this workflow.
#[test]
fn the_website_maintainer_template_is_the_reference_workflow() {
    let template = workflow::templates()
        .into_iter()
        .find(|t| t.id == TEMPLATE)
        .expect("a website-maintainer workflow template");
    assert!(workflow::problems(&template.workflow).is_empty());
    let ids: Vec<&str> = template
        .workflow
        .nodes
        .iter()
        .map(|n| n.id.as_str())
        .collect();
    assert_eq!(ids, ["inspect", "update", "validate", "approve", "deploy"]);
    let body = serde_json::to_value(&template.workflow).unwrap();
    let nodes = body["nodes"].as_array().unwrap();
    let by_id = |id: &str| nodes.iter().find(|n| n["id"] == id).unwrap().clone();
    let inspect = by_id("inspect");
    assert_eq!(inspect["agent"], json!("website-maintainer"));
    assert_eq!(
        inspect["output"]["schema"]["properties"]["needsUpdate"]["type"],
        json!("boolean")
    );
    let update = by_id("update");
    assert_eq!(
        update["when"],
        json!({ "node": "inspect", "field": "needsUpdate", "op": "eq", "value": true })
    );
    assert_eq!(
        update["output"]["schema"]["properties"]["files"],
        json!({ "type": "array", "items": { "type": "string" } })
    );
    let validate = by_id("validate");
    assert_eq!(validate["needs"], json!(["update"]));
    assert_eq!(
        validate["output"]["schema"]["properties"]["passed"]["type"],
        json!("boolean")
    );
    let approve = by_id("approve");
    assert_eq!(approve["kind"], json!("approval"));
    assert_eq!(
        approve["when"],
        json!({ "node": "validate", "field": "passed", "op": "eq", "value": true })
    );
    let deploy = by_id("deploy");
    assert_eq!(deploy["agent"], json!("website-deployer"));
    assert_eq!(deploy["needs"], json!(["approve"]));
    assert_eq!(
        deploy["retries"],
        json!(0),
        "a deploy is never retried by itself"
    );
    // Each agent step tells the runtime which step it is.
    for node in &template.workflow.nodes {
        if let NodeKind::Agent { prompt, .. } = &node.kind {
            let line = format!("Website Maintainer step: {}", node.id);
            assert!(prompt.starts_with(&line), "{prompt}");
        }
    }

    assert_eq!(template.agents, ["website-maintainer", "website-deployer"]);
    let agent_templates: Vec<String> = templates::templates().into_iter().map(|t| t.id).collect();
    for agent in &template.agents {
        assert!(agent_templates.contains(agent), "agent template {agent}");
    }
    assert_eq!(template.schedules.len(), 2);
    for planned in &template.schedules {
        assert_eq!(planned.workflow.as_deref(), Some(TEMPLATE));
        assert!(planned.agent.is_empty());
        schedule::validate(planned).unwrap();
    }
    assert!(matches!(
        template.schedules[0].trigger,
        Trigger::Interval { every_secs: 1800 }
    ));
    assert!(matches!(
        &template.schedules[1].trigger,
        Trigger::Event { event_type, .. } if event_type == "spec.updated"
    ));
}

/// Installing needs the agents it runs: without them the install is refused
/// with what to do, and nothing is stored.
#[tokio::test]
async fn the_template_without_its_agents_is_refused_with_what_to_do() {
    let f = fixture().await;
    let refused = workflow::install_template(&f.registry, TEMPLATE, None, "gary")
        .await
        .expect_err("installed without its agents");
    let text = refused.to_string();
    assert!(
        text.contains("website-maintainer")
            && text.contains("website-deployer")
            && text.contains("ax agent install"),
        "{text}"
    );
    assert!(matches!(
        workflow::get(&f.pool, TEMPLATE).await,
        Err(Error::NotFound { .. } | Error::MissingReference { .. })
    ));
    assert!(schedule::list(&f.pool).await.unwrap().is_empty());
}

/// Scenario 10: installed from the template with its paused schedules,
/// started by a `spec.updated` event, the run goes inspect → update →
/// validate → approve → deploy; each node's output is stored, the deploy
/// runs once. A second run whose inspection finds nothing to do ends
/// `completed` after inspect, with the rest skipped and no deploy.
#[tokio::test]
async fn a_spec_update_runs_the_website_maintainer_end_to_end() {
    let f = fixture().await;
    prepare_agents(&f).await;
    let installed = workflow::install_template(&f.registry, TEMPLATE, None, "gary")
        .await
        .unwrap();
    assert_eq!(installed.id, TEMPLATE);
    assert_eq!(installed.version, 1);
    assert_eq!(
        installed.schedules,
        [
            "website-maintainer-workflow-every-30-minutes",
            "website-maintainer-workflow-on-spec-updated"
        ]
    );
    for id in &installed.schedules {
        let stored = schedule::get(&f.pool, id).await.unwrap();
        assert!(!stored.enabled, "{id} is stored paused");
    }
    let on_spec = &installed.schedules[1];
    schedule::set_enabled(&f.registry, on_spec, true, "gary")
        .await
        .unwrap();

    // ax records a spec revision as `spec.updated` (its sources), and the
    // event trigger starts the workflow.
    let event = events::emit(
        &f.pool,
        NewEvent {
            r#type: "spec.updated".into(),
            source: "ax".into(),
            payload: json!({ "id": "website", "version": 3, "status": "draft", "origin": "edit" }),
            dedupe_key: Some("spec.updated:website:3".into()),
            causation_run: None,
        },
    )
    .await
    .unwrap();
    events::process(&f.registry).await.unwrap();
    let outcomes = events::outcomes(&f.pool, &event.id).await.unwrap();
    assert_eq!(outcomes.len(), 1, "{outcomes:?}");
    assert_eq!(outcomes[0].outcome, "started", "{outcomes:?}");
    let id = outcomes[0].run_id.clone().unwrap();
    let first = workflow::status(&f.pool, &id).await.unwrap();
    assert_eq!(first.trigger_kind, "spec.updated");
    assert_eq!(first.schedule_id.as_deref(), Some(on_spec.as_str()));

    let log = f.dir.path().join("deploys.log");
    let script = script(&log);
    let run = settle(&f, &id, &script).await;
    assert_eq!(live(&run, "approve"), "approval-required", "{run:?}");
    assert_eq!(
        node(&run, "inspect").output,
        Some(json!({ "needsUpdate": true, "summary": "the install page names an old command" }))
    );
    assert_eq!(
        node(&run, "update").output,
        Some(json!({ "changed": true, "files": ["site/install.md", "site/index.md"] }))
    );
    assert_eq!(
        node(&run, "validate").output,
        Some(json!({ "passed": true, "report": "build and link check passed" }))
    );
    assert_eq!(node(&run, "deploy").state, "pending");
    assert_eq!(deploys(&log), 0, "nothing is deployed before the approval");
    // The inspection's summary reached the update step's prompt, fenced.
    let prompt: String = sqlx::query_scalar("SELECT prompt FROM orch_runs WHERE id = ?1")
        .bind(node(&run, "update").run_id.as_deref().unwrap())
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert!(
        prompt.contains("the install page names an old command"),
        "{prompt}"
    );
    assert!(prompt.contains("```"), "{prompt}");

    workflow::approve_node(&f.registry, &id, "approve", "gary")
        .await
        .unwrap();
    let run = settle(&f, &id, &script).await;
    assert_eq!(run.state, "completed", "{run:?}");
    for step in ["inspect", "update", "validate", "approve", "deploy"] {
        assert_eq!(node(&run, step).state, "completed", "{step}");
    }
    assert_eq!(
        node(&run, "deploy").output,
        Some(json!({ "deployed": true, "report": "stand-in deploy: nothing left this machine" }))
    );
    assert_eq!(deploys(&log), 1, "deployed once");
    assert_eq!(
        agent_runs(&f.pool, &id)
            .await
            .into_iter()
            .map(|(node, state)| format!("{node}:{state}"))
            .collect::<Vec<_>>(),
        [
            "inspect:completed",
            "update:completed",
            "validate:completed",
            "deploy:completed"
        ],
        "one run per agent step"
    );

    // Nothing to update: completed after inspect, the rest skipped.
    let quiet = workflow::start(&f.registry, TEMPLATE, "E2E-NEEDS-UPDATE:false", "gary")
        .await
        .unwrap();
    let run = settle(&f, &quiet.id, &script).await;
    assert_eq!(run.state, "completed", "{run:?}");
    assert_eq!(node(&run, "inspect").state, "completed");
    assert_eq!(
        node(&run, "inspect").output.as_ref().unwrap()["needsUpdate"],
        json!(false)
    );
    for step in ["update", "validate", "approve", "deploy"] {
        assert_eq!(node(&run, step).state, "skipped", "{step}");
    }
    assert_eq!(agent_runs(&f.pool, &quiet.id).await.len(), 1);
    assert_eq!(deploys(&log), 1, "no second deploy");

    // A taken id is refused, and so is a taken schedule id under a new id.
    let again = workflow::install_template(&f.registry, TEMPLATE, None, "gary").await;
    assert!(matches!(again, Err(Error::Exists { .. })), "{again:?}");
    let copy = workflow::install_template(&f.registry, TEMPLATE, Some("site-two"), "gary")
        .await
        .unwrap();
    assert_eq!(
        copy.schedules,
        [
            "site-two-workflow-every-30-minutes",
            "site-two-workflow-on-spec-updated"
        ]
    );
    let stored = schedule::get(&f.pool, &copy.schedules[1]).await.unwrap();
    assert_eq!(stored.schedule.workflow.as_deref(), Some("site-two"));
}

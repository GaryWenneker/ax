//! SPEC-10 slice 10-C: one validator for workflows (U4) and the reads and
//! changes the interfaces gain (U8). The validator returns every problem at
//! once, each on its node or edge: references, required configuration,
//! connectivity, cycles, mappings and guards, bounds, and for each agent
//! node the agent itself (it exists, is enabled and approved, its runtime is
//! ready, its grants are present, and the node does not widen its limits).
//! Unknown keys are refused on save with their path (OD-38); a stored
//! workflow with unknown keys still loads and says so. Revisions are read
//! and restored; a workflow a schedule targets is not deleted; workflow
//! templates install. Scenario 4.

use ax_orchestrator::schedule::{self, Schedule};
use ax_orchestrator::workflow::{self, Problem};
use ax_orchestrator::{AgentDefinition, Error, Expect, ModuleStatus, Registry, Scope};
use serde_json::{json, Value};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::sync::Arc;

struct Fixture {
    _dir: tempfile::TempDir,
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
                .journal_mode(SqliteJournalMode::Wal),
        )
    };
    let pool = open("ax.db").await.unwrap();
    let registry = Registry::new(open("global.db").await.unwrap(), Some(pool.clone()))
        .with_module(Arc::new(ModuleStatus::on()))
        .with_runtime("mock");
    add_agent(
        &registry,
        json!({ "id": "inspector", "vendor": "mock" }),
        true,
    )
    .await;
    // Stored, but disabled: a run of it is refused.
    add_agent(
        &registry,
        json!({ "id": "sleeper", "vendor": "mock" }),
        false,
    )
    .await;
    // Its own limits, which a node may narrow and not widen.
    add_agent(
        &registry,
        json!({ "id": "bounded", "vendor": "mock",
                "executionPolicy": { "timeoutSecs": 600, "maxRetries": 2 } }),
        true,
    )
    .await;
    // A vendor with no runtime on this machine.
    add_agent(
        &registry,
        json!({ "id": "remote", "vendor": "elsewhere" }),
        true,
    )
    .await;
    // Restricted and without grants: no runtime here enforces its limits.
    let bare: AgentDefinition =
        serde_json::from_value(json!({ "id": "bare", "name": "bare", "vendor": "mock" })).unwrap();
    registry.create(Scope::Project, bare, "gary").await.unwrap();
    registry.set_enabled("bare", true).await.unwrap();
    Fixture {
        _dir: dir,
        pool,
        registry,
    }
}

/// An agent that may do everything a runtime cannot enforce, so a run of
/// it is not refused for its grants.
async fn add_agent(registry: &Registry, body: Value, enabled: bool) {
    let mut body = body;
    body["name"] = body["id"].clone();
    body["permissions"] = json!({ "filesystem": "write", "network": "any", "gitCommit": true,
                                  "gitPush": true, "deploy": true });
    body["grants"] = json!({ "git": "unenforced-accepted", "deploy": "unenforced-accepted" });
    let id = body["id"].as_str().unwrap().to_string();
    let definition: AgentDefinition = serde_json::from_value(body).unwrap();
    registry
        .create(Scope::Project, definition, "gary")
        .await
        .unwrap();
    registry.set_enabled(&id, enabled).await.unwrap();
}

fn valid_body() -> Value {
    json!({
        "id": "flow", "name": "Flow",
        "nodes": [
            { "id": "inspect", "kind": "agent", "agent": "inspector", "prompt": "Look",
              "output": { "schema": { "type": "object",
                  "properties": { "summary": { "type": "string" } } } } },
            { "id": "report", "kind": "agent", "agent": "bounded", "retries": 1,
              "prompt": "Report {{nodes.inspect.output.summary}}", "needs": ["inspect"] },
            { "id": "sign", "kind": "approval", "needs": ["report"] }
        ]
    })
}

/// The problem on `node` whose field contains `field`, or a panic that
/// lists them all.
fn on<'a>(problems: &'a [Problem], node: &str, field: &str) -> &'a Problem {
    problems
        .iter()
        .find(|p| p.node.as_deref() == Some(node) && p.field.contains(field))
        .unwrap_or_else(|| panic!("no problem on {node}.{field}: {problems:#?}"))
}

/// Scenario 4: an isolated node, a missing agent, a disabled agent, a node
/// that widens its agent's limits, a mapping to a node that is not an
/// ancestor, an unknown key and a wait of 0 are each reported on their node,
/// all in one answer; the save is refused with the same list and stores
/// nothing.
#[tokio::test]
async fn every_problem_is_reported_on_its_node_in_one_answer() {
    let f = fixture().await;
    let body = json!({
        "id": "flow", "name": "Flow", "colour": "red",
        "nodes": [
            { "id": "inspect", "kind": "agent", "agent": "inspector", "prompt": "Look" },
            { "id": "lonely", "kind": "approval" },
            { "id": "ghost", "kind": "agent", "prompt": "go", "agent": "nobody", "needs": ["inspect"] },
            { "id": "sleepy", "kind": "agent", "prompt": "go", "agent": "sleeper", "needs": ["inspect"] },
            { "id": "wide", "kind": "agent", "prompt": "go", "agent": "bounded", "retries": 4,
              "needs": ["inspect"] },
            { "id": "early", "kind": "agent", "agent": "inspector", "needs": ["inspect"],
              "prompt": "Use {{nodes.late.output.summary}}" },
            { "id": "late", "kind": "agent", "prompt": "go", "agent": "inspector", "needs": ["inspect"],
              "output": { "schema": { "type": "object",
                  "properties": { "summary": { "type": "string" } } } } },
            { "id": "pause", "kind": "wait", "secs": 0, "needs": ["inspect"] },
            { "id": "odd", "kind": "approval", "needs": ["inspect"], "colour": "blue" }
        ]
    });
    let problems = workflow::check(&f.registry, &body).await.unwrap();

    assert!(on(&problems, "lonely", "needs")
        .message
        .contains("not connected"));
    assert!(on(&problems, "ghost", "agent").message.contains("nobody"));
    assert!(on(&problems, "sleepy", "agent")
        .message
        .contains("disabled"));
    let wide = on(&problems, "wide", "retries");
    assert!(wide.message.contains("widens"), "{wide:?}");
    let early = on(&problems, "early", "prompt");
    assert!(early.message.contains("not an ancestor"), "{early:?}");
    assert!(on(&problems, "pause", "secs").message.contains("604800"));
    let odd = on(&problems, "odd", "colour");
    assert!(odd.message.contains("unknown key"), "{odd:?}");
    assert!(odd.message.contains("nodes[8].colour"), "the path: {odd:?}");
    let top = problems
        .iter()
        .find(|p| p.node.is_none() && p.field == "colour")
        .unwrap_or_else(|| panic!("no top-level unknown key: {problems:#?}"));
    assert!(top.message.contains("unknown key"), "{top:?}");
    // Nothing else is wrong: the valid nodes raise nothing.
    for fine in ["inspect", "late"] {
        assert!(
            problems.iter().all(|p| p.node.as_deref() != Some(fine)),
            "{fine}: {problems:#?}"
        );
    }

    // The save refuses with the same list and stores nothing.
    match workflow::save_value(&f.registry, &body, "gary", Expect::Any).await {
        Err(Error::Problems(refused)) => assert_eq!(refused, problems),
        other => panic!("the save was not refused with the problems: {other:?}"),
    }
    let text = workflow::save_value(&f.registry, &body, "gary", Expect::Any)
        .await
        .unwrap_err()
        .to_string();
    for node in ["lonely", "ghost", "sleepy", "wide", "early", "pause", "odd"] {
        assert!(text.contains(&format!("node {node}:")), "{node}: {text}");
    }
    assert!(matches!(
        workflow::get(&f.pool, "flow").await,
        Err(Error::NotFound { .. })
    ));
}

/// The agent checks: the runtime of its vendor is ready here, and the
/// grants a run needs on this runtime are present.
#[tokio::test]
async fn an_agent_node_needs_a_runtime_and_its_grants() {
    let f = fixture().await;
    let body = json!({
        "id": "flow",
        "nodes": [
            { "id": "far", "kind": "agent", "prompt": "go", "agent": "remote" },
            { "id": "open", "kind": "agent", "prompt": "go", "agent": "bare", "needs": ["far"] }
        ]
    });
    let problems = workflow::check(&f.registry, &body).await.unwrap();
    let far = on(&problems, "far", "vendor");
    assert!(far.message.contains("no runtime"), "{far:?}");
    let open = on(&problems, "open", "agent");
    assert!(open.message.contains("grant"), "{open:?}");
    assert_eq!(problems.len(), 2, "{problems:#?}");
}

/// A valid workflow has no problem, and its save stores it.
#[tokio::test]
async fn a_valid_workflow_has_no_problem_and_is_stored() {
    let f = fixture().await;
    assert_eq!(
        workflow::check(&f.registry, &valid_body()).await.unwrap(),
        Vec::<Problem>::new()
    );
    let version = workflow::save_value(&f.registry, &valid_body(), "gary", Expect::New)
        .await
        .unwrap();
    assert_eq!(version, 1);
}

/// Cycles, references, edges and structure are reported together; a
/// reference to a node that does not exist is on its edge.
#[tokio::test]
async fn references_cycles_and_bounds_are_reported_together() {
    let f = fixture().await;
    let body = json!({
        "id": "flow",
        "nodes": [
            { "id": "a", "kind": "approval", "needs": ["c"] },
            { "id": "b", "kind": "approval", "needs": ["a"] },
            { "id": "c", "kind": "approval", "needs": ["b"] },
            { "id": "d", "kind": "approval", "needs": ["missing"] },
            { "id": "e", "kind": "agent", "prompt": "go", "agent": "inspector", "retries": 9, "needs": ["d"] },
            { "id": "f", "kind": "approval", "needs": ["d"],
              "when": { "node": "e", "outcome": "completed" } }
        ]
    });
    let problems = workflow::check(&f.registry, &body).await.unwrap();
    for node in ["a", "b", "c"] {
        assert!(on(&problems, node, "needs").message.contains("cycle"));
    }
    let edge = on(&problems, "d", "needs");
    assert_eq!(
        edge.edge.as_ref().map(|e| (e.from.as_str(), e.to.as_str())),
        Some(("missing", "d")),
        "{edge:?}"
    );
    assert!(on(&problems, "e", "retries").message.contains("0 to 5"));
    assert!(on(&problems, "f", "when").message.contains("need"));
}

/// The optional layout block is kept and versioned with the workflow; a
/// position of a node that does not exist is a problem.
#[tokio::test]
async fn the_layout_is_kept_and_checked() {
    let f = fixture().await;
    let mut body = valid_body();
    body["layout"] = json!({ "inspect": { "x": 10, "y": 20 }, "sign": { "x": 300.5, "y": 0 } });
    workflow::save_value(&f.registry, &body, "gary", Expect::New)
        .await
        .unwrap();
    let shown = workflow::show(&f.registry, "flow").await.unwrap();
    assert_eq!(shown.workflow.layout["sign"].x, 300.5);
    body["layout"]["gone"] = json!({ "x": 1, "y": 1 });
    body["layout"]["inspect"]["z"] = json!(3);
    let problems = workflow::check(&f.registry, &body).await.unwrap();
    assert!(
        problems
            .iter()
            .any(|p| p.field == "layout.gone" && p.message.contains("gone")),
        "{problems:#?}"
    );
    assert!(
        problems
            .iter()
            .any(|p| p.message.contains("unknown key: layout.inspect.z")),
        "{problems:#?}"
    );
}

/// OD-38: a stored workflow with keys ax does not know still loads, and
/// says which keys it ignored.
#[tokio::test]
async fn a_stored_workflow_with_unknown_keys_loads_and_says_so() {
    let f = fixture().await;
    workflow::save_value(&f.registry, &valid_body(), "gary", Expect::New)
        .await
        .unwrap();
    let mut stored = valid_body();
    stored["owner"] = json!("someone");
    stored["nodes"][2]["note"] = json!("later");
    sqlx::query("UPDATE orch_workflows SET body = ?1 WHERE id = 'flow'")
        .bind(stored.to_string())
        .execute(&f.pool)
        .await
        .unwrap();
    let (loaded, _) = workflow::get(&f.pool, "flow").await.unwrap();
    assert_eq!(loaded.nodes.len(), 3);
    let shown = workflow::show(&f.registry, "flow").await.unwrap();
    let fields: Vec<&str> = shown
        .unknown_keys
        .iter()
        .map(|p| p.field.as_str())
        .collect();
    assert!(fields.contains(&"owner"), "{:?}", shown.unknown_keys);
    assert!(
        shown
            .unknown_keys
            .iter()
            .any(|p| p.node.as_deref() == Some("sign") && p.field == "note"),
        "{:?}",
        shown.unknown_keys
    );
    assert!(shown.problems.is_empty(), "{:?}", shown.problems);
}

/// Revisions are read oldest first, and an earlier one is written again as
/// a new version; `basedOn` holds as on a save.
#[tokio::test]
async fn revisions_are_read_and_an_earlier_one_is_restored() {
    let f = fixture().await;
    workflow::save_value(&f.registry, &valid_body(), "gary", Expect::New)
        .await
        .unwrap();
    let mut second = valid_body();
    second["name"] = json!("Second");
    workflow::save_value(&f.registry, &second, "ann", Expect::Version(1))
        .await
        .unwrap();
    let revisions = workflow::revisions(&f.pool, "flow").await.unwrap();
    let versions: Vec<i64> = revisions.iter().map(|r| r.version).collect();
    assert_eq!(versions, [1, 2]);
    assert_eq!(revisions[0].actor, "gary");
    assert_eq!(revisions[1].workflow["name"], json!("Second"));

    let stale = workflow::restore(&f.registry, "flow", 1, Some(1), "gary").await;
    assert!(matches!(stale, Err(Error::Changed { .. })), "{stale:?}");
    let restored = workflow::restore(&f.registry, "flow", 1, Some(2), "gary")
        .await
        .unwrap();
    assert_eq!(restored, 3);
    let (flow, version) = workflow::get(&f.pool, "flow").await.unwrap();
    assert_eq!((flow.name.as_str(), version), ("Flow", 3));
    let missing = workflow::restore(&f.registry, "flow", 9, None, "gary").await;
    assert!(
        matches!(missing, Err(Error::NotFound { .. })),
        "{missing:?}"
    );
    let audited: Vec<String> =
        sqlx::query_scalar("SELECT detail FROM orch_audit WHERE action = 'workflow.restore'")
            .fetch_all(&f.pool)
            .await
            .unwrap();
    assert_eq!(audited.len(), 1, "{audited:?}");
    assert!(audited[0].contains("version 1"), "{audited:?}");
}

/// A restore is checked as a save is: a revision whose agent was disabled
/// since is refused with its problem.
#[tokio::test]
async fn a_restore_is_checked_as_a_save_is() {
    let f = fixture().await;
    let mut first = valid_body();
    first["nodes"][1]["agent"] = json!("sleeper");
    f.registry.set_enabled("sleeper", true).await.unwrap();
    workflow::save_value(&f.registry, &first, "gary", Expect::New)
        .await
        .unwrap();
    workflow::save_value(&f.registry, &valid_body(), "gary", Expect::Version(1))
        .await
        .unwrap();
    f.registry.set_enabled("sleeper", false).await.unwrap();
    match workflow::restore(&f.registry, "flow", 1, None, "gary").await {
        Err(Error::Problems(problems)) => {
            assert!(on(&problems, "report", "agent")
                .message
                .contains("disabled"));
        }
        other => panic!("the restore was not refused: {other:?}"),
    }
}

/// A workflow that a schedule starts is not deleted; the refusal names the
/// schedule. Without it, the delete goes on.
#[tokio::test]
async fn a_workflow_a_schedule_targets_is_not_deleted() {
    let f = fixture().await;
    workflow::save_value(&f.registry, &valid_body(), "gary", Expect::New)
        .await
        .unwrap();
    let target: Schedule = serde_json::from_value(json!({
        "id": "nightly-flow", "workflow": "flow", "trigger": { "kind": "manual" } }))
    .unwrap();
    schedule::save(&f.registry, target, "gary").await.unwrap();
    let refused = workflow::delete(&f.pool, "flow", "gary")
        .await
        .unwrap_err()
        .to_string();
    assert!(refused.contains("nightly-flow"), "{refused}");
    assert!(workflow::get(&f.pool, "flow").await.is_ok());
    schedule::delete(&f.registry, "nightly-flow", "gary")
        .await
        .unwrap();
    workflow::delete(&f.pool, "flow", "gary").await.unwrap();
}

/// Fix batch 11 (the admin's "a confirmed Delete is lost"): a delete while
/// another connection writes (the orchestration service, a run's logs) waits
/// for that write, as the pool's busy timeout says, and is not refused with
/// "database is locked". A transaction that reads first and then writes
/// cannot wait: SQLite refuses its upgrade at once (SQLITE_BUSY, or
/// SQLITE_BUSY_SNAPSHOT when the other write committed after its read).
#[tokio::test]
async fn a_delete_waits_for_another_writer_instead_of_failing() {
    use sqlx::Connection;
    let f = fixture().await;
    workflow::save_value(&f.registry, &valid_body(), "gary", Expect::New)
        .await
        .unwrap();
    // Another connection holds the write lock for a moment, as the service does.
    let path = f._dir.path().join("ax.db");
    let mut other = sqlx::SqliteConnection::connect_with(
        &SqliteConnectOptions::new()
            .filename(&path)
            .journal_mode(SqliteJournalMode::Wal),
    )
    .await
    .unwrap();
    sqlx::query("BEGIN IMMEDIATE")
        .execute(&mut other)
        .await
        .unwrap();
    let holder = tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        sqlx::query("COMMIT").execute(&mut other).await.unwrap();
        other
    });
    let deleted = workflow::delete(&f.pool, "flow", "gary").await;
    holder.await.unwrap();
    deleted.unwrap();
    assert!(workflow::get(&f.pool, "flow").await.is_err());
}

/// Workflow templates are listed and install as a new workflow, checked as
/// a save is; a taken id is refused with `exists`.
#[tokio::test]
async fn a_workflow_template_installs_as_a_new_workflow() {
    let f = fixture().await;
    let all = workflow::templates();
    assert!(!all.is_empty());
    for template in &all {
        assert!(
            workflow::problems(&template.workflow).is_empty(),
            "{}",
            template.id
        );
    }
    let id = all[0].id.clone();
    let installed = workflow::install_template(&f.registry, &id, Some("my-gate"), "gary")
        .await
        .unwrap();
    assert_eq!(installed.version, 1);
    assert!(installed.schedules.is_empty());
    let (installed, _) = workflow::get(&f.pool, "my-gate").await.unwrap();
    assert_eq!(installed.nodes, all[0].workflow.nodes);
    let again = workflow::install_template(&f.registry, &id, Some("my-gate"), "gary").await;
    assert!(matches!(again, Err(Error::Exists { .. })), "{again:?}");
    let unknown = workflow::install_template(&f.registry, "nope", None, "gary").await;
    assert!(
        matches!(unknown, Err(Error::NotFound { .. })),
        "{unknown:?}"
    );
}

/// SPEC-10 G7, U4 (review round 1): an agent node's prompt is required
/// configuration. An empty or blank prompt is a problem on the node's
/// `prompt` and refuses the save; a workflow stored without one (by an
/// older build) still loads, and `show` reports it.
#[tokio::test]
async fn an_agent_node_without_a_prompt_is_a_problem_on_its_prompt() {
    let f = fixture().await;
    let mut body = valid_body();
    body["nodes"][0]["prompt"] = json!("");
    body["nodes"][1]["prompt"] = json!("  \n ");
    let problems = workflow::check(&f.registry, &body).await.unwrap();
    for node in ["inspect", "report"] {
        let problem = on(&problems, node, "prompt");
        assert_eq!(problem.field, "prompt", "{problem:?}");
        assert!(problem.message.contains("prompt"), "{node}: {problem:?}");
    }
    let mut missing = valid_body();
    missing["nodes"][0]
        .as_object_mut()
        .unwrap()
        .remove("prompt");
    let problems = workflow::check(&f.registry, &missing).await.unwrap();
    on(&problems, "inspect", "prompt");
    assert!(matches!(
        workflow::save_value(&f.registry, &missing, "gary", Expect::Any).await,
        Err(Error::Problems(_))
    ));

    // Stored without a prompt: it loads, and says what is wrong.
    workflow::save_value(&f.registry, &valid_body(), "gary", Expect::New)
        .await
        .unwrap();
    sqlx::query("UPDATE orch_workflows SET body = ?1 WHERE id = 'flow'")
        .bind(missing.to_string())
        .execute(&f.pool)
        .await
        .unwrap();
    let (loaded, _) = workflow::get(&f.pool, "flow").await.unwrap();
    assert_eq!(loaded.nodes.len(), 3);
    let shown = workflow::show(&f.registry, "flow").await.unwrap();
    on(&shown.problems, "inspect", "prompt");
}

/// 10-R20 S1: a node that cannot be read (a missing `agent` or `secs`, a
/// value of the wrong type, an unknown kind) is a problem on that node, and
/// the problems of the other nodes are still in the same answer.
#[tokio::test]
async fn a_node_that_cannot_be_read_is_a_problem_on_it_and_the_rest_is_checked() {
    let f = fixture().await;
    let body = json!({
        "id": "broken", "name": "Broken",
        "nodes": [
            { "id": "a", "kind": "approval", "timeoutSecs": 0 },
            { "id": "b", "kind": "agent", "prompt": "hi", "needs": ["a"] },
            { "id": "c", "kind": "approval", "needs": ["zz"] },
            { "id": "d", "kind": "wait", "needs": ["a"] },
            { "id": "e", "kind": "wait", "secs": -1, "needs": ["a"] },
            { "id": "g", "kind": "bogus", "needs": ["a"] },
            { "id": "h", "kind": "approval", "needs": ["b"] },
            { "id": "m", "kind": "agent", "agent": "inspector", "needs": ["b"],
              "prompt": "Use {{nodes.b.output.summary}}" }
        ]
    });
    let problems = workflow::check(&f.registry, &body).await.unwrap();
    assert_eq!(on(&problems, "b", "agent").field, "agent", "{problems:#?}");
    assert_eq!(on(&problems, "d", "secs").field, "secs", "{problems:#?}");
    on(&problems, "e", "");
    assert_eq!(on(&problems, "g", "kind").field, "kind", "{problems:#?}");
    // The other nodes' problems are in the same answer.
    on(&problems, "a", "timeoutSecs");
    assert!(
        problems
            .iter()
            .any(|p| p.node.as_deref() == Some("c") && p.message.contains("zz")),
        "{problems:#?}"
    );
    // No answer says the whole workflow cannot be read, and h, which needs
    // the unread b, has no problem of its own.
    assert!(
        problems
            .iter()
            .all(|p| p.node.is_some() || p.edge.is_some()),
        "{problems:#?}"
    );
    assert!(
        problems.iter().all(|p| p.node.as_deref() != Some("h")),
        "{problems:#?}"
    );
    // A mapping to the unread b waits until b reads.
    assert!(
        problems
            .iter()
            .all(|p| !(p.node.as_deref() == Some("m") && p.message.contains("nodes.b."))),
        "{problems:#?}"
    );
    // A save is refused with the same list and stores nothing.
    assert!(matches!(
        workflow::save_value(&f.registry, &body, "gary", Expect::Any).await,
        Err(Error::Problems(_))
    ));
    // A body whose top level cannot be read still says so once.
    let mut bad = valid_body();
    bad["name"] = json!(5);
    let problems = workflow::check(&f.registry, &bad).await.unwrap();
    assert!(
        problems
            .iter()
            .any(|p| p.node.is_none() && p.message.contains("cannot be read")),
        "{problems:#?}"
    );
}

/// Review round 21 of SPEC-10: only what an unread node's settings decide
/// waits for it; its id, its needs, its guard and every other node are
/// checked as they are.
#[tokio::test]
async fn an_unread_node_hides_nothing_that_does_not_depend_on_its_settings() {
    let f = fixture().await;
    let has = |problems: &[workflow::Problem], node: &str, text: &str| {
        problems
            .iter()
            .any(|p| p.node.as_deref() == Some(node) && p.message.contains(text))
    };
    let check = |body: serde_json::Value| {
        let registry = &f.registry;
        async move { workflow::check(registry, &body).await.unwrap() }
    };
    // F1: a duplicate id, one copy unread: the readable copy is checked.
    let problems = check(json!({ "id": "w", "name": "W", "nodes": [
        { "id": "a", "kind": "approval" },
        { "id": "x", "kind": "wait", "secs": 0, "needs": ["a", "ghost"] },
        { "id": "x", "kind": "wait", "needs": ["a"] }
    ] }))
    .await;
    assert!(has(&problems, "x", "secs is required"), "{problems:#?}");
    assert!(
        has(&problems, "x", "two nodes share the id x"),
        "{problems:#?}"
    );
    assert!(has(&problems, "x", "needs ghost"), "{problems:#?}");
    assert!(
        problems.iter().any(|p| p.node.as_deref() == Some("x")
            && p.field == "secs"
            && !p.message.contains("required")),
        "{problems:#?}"
    );
    // F1: the unread node's own needs and id are checked.
    let problems = check(json!({ "id": "w", "name": "W", "nodes": [
        { "id": "a", "kind": "approval" },
        { "id": "b", "kind": "wait", "needs": ["a", "nowhere"] },
        { "id": "Bad Id!", "kind": "wait", "needs": ["a"] }
    ] }))
    .await;
    assert!(has(&problems, "b", "needs nowhere"), "{problems:#?}");
    assert!(has(&problems, "Bad Id!", "is not valid"), "{problems:#?}");
    // F2: the string needs of an unread node count; nothing is falsely unconnected.
    let problems = check(json!({ "id": "w", "name": "W", "nodes": [
        { "id": "a", "kind": "approval" },
        { "id": "b", "kind": "wait", "secs": 5, "needs": ["a", 1] }
    ] }))
    .await;
    assert!(has(&problems, "b", ""), "{problems:#?}");
    assert!(!has(&problems, "a", "not connected"), "{problems:#?}");
    let problems = check(json!({ "id": "w", "name": "W", "nodes": [
        { "id": "a", "kind": "approval" },
        { "id": "b", "kind": "wait", "secs": 5, "needs": "a" }
    ] }))
    .await;
    assert!(!has(&problems, "a", "not connected"), "{problems:#?}");
    // F3: a guard that tests the unread node is checked, except for its field.
    let problems = check(json!({ "id": "w", "name": "W", "nodes": [
        { "id": "a", "kind": "approval" },
        { "id": "b", "kind": "wait", "needs": ["a"] },
        { "id": "c", "kind": "approval", "needs": ["a"], "when": { "node": "b", "outcome": "maybe" } },
        { "id": "d", "kind": "approval", "needs": ["b"], "when": { "node": "b", "outcome": "maybe" } },
        { "id": "e", "kind": "approval", "needs": ["b"], "when": { "node": "b", "field": "ok" } }
    ] }))
    .await;
    assert!(
        has(&problems, "c", "so it must also need it"),
        "{problems:#?}"
    );
    assert!(has(&problems, "d", "completed or failed"), "{problems:#?}");
    assert!(!has(&problems, "e", ""), "{problems:#?}");
    // F4: a mapping to the unread node is checked, except for its output fields.
    let problems = check(json!({ "id": "w", "name": "W", "nodes": [
        { "id": "a", "kind": "approval" },
        { "id": "b", "kind": "wait", "needs": ["a"] },
        { "id": "c", "kind": "agent", "agent": "inspector", "needs": ["a"],
          "prompt": "x {{nodes.b.output.f}} {{nodes.b.junk}}" },
        { "id": "d", "kind": "agent", "agent": "inspector", "needs": ["b"],
          "prompt": "x {{nodes.b.output.f}}" }
    ] }))
    .await;
    assert!(has(&problems, "c", "not an ancestor"), "{problems:#?}");
    assert!(has(&problems, "c", "nodes.b.junk is not"), "{problems:#?}");
    assert!(!has(&problems, "d", "nodes.b."), "{problems:#?}");
}

/// Review round 22 of SPEC-10: a guard's own rules are checked whatever it
/// tests; a readable node is checked as one, also next to an unread copy of
/// its id; and needs that cannot be read make no false connectivity problem.
#[tokio::test]
async fn an_unread_node_leaves_the_rules_that_do_not_read_it() {
    let f = fixture().await;
    let has = |problems: &[workflow::Problem], node: &str, text: &str| {
        problems
            .iter()
            .any(|p| p.node.as_deref() == Some(node) && p.message.contains(text))
    };
    let check = |body: serde_json::Value| {
        let registry = &f.registry;
        async move { workflow::check(registry, &body).await.unwrap() }
    };
    // F1: op and value rules of a guard on an unread node.
    let problems = check(json!({ "id": "w", "name": "W", "nodes": [
        { "id": "a", "kind": "agent", "prompt": "p" },
        { "id": "b", "kind": "approval", "needs": ["a"], "when": { "node": "a", "field": "f", "op": "in", "value": 5 } },
        { "id": "c", "kind": "approval", "needs": ["a"], "when": { "node": "a", "field": "f", "op": "eq" } },
        { "id": "d", "kind": "approval", "needs": ["a"], "when": { "node": "a", "field": "f", "op": "gt", "value": "high" } },
        { "id": "e", "kind": "approval", "needs": ["a"], "when": { "node": "a", "field": "f", "op": "gt", "value": 3 } }
    ] }))
    .await;
    assert!(has(&problems, "b", "needs a list"), "{problems:#?}");
    assert!(has(&problems, "c", "needs a value"), "{problems:#?}");
    assert!(has(&problems, "d", "compares numbers"), "{problems:#?}");
    assert!(!has(&problems, "e", ""), "{problems:#?}");
    // F2: the readable copy of a shared id is read for guards and mappings.
    let problems = check(json!({ "id": "w", "name": "W", "nodes": [
        { "id": "x", "kind": "agent", "prompt": "p" },
        { "id": "x", "kind": "agent", "agent": "inspector", "prompt": "p",
          "output": { "schema": { "type": "object", "properties": { "f": { "type": "string" } } } } },
        { "id": "y", "kind": "agent", "agent": "inspector", "needs": ["x"],
          "prompt": "{{nodes.x.output.zz}}", "when": { "node": "x", "field": "zz" } }
    ] }))
    .await;
    assert!(
        has(&problems, "y", "its guard reads field zz"),
        "{problems:#?}"
    );
    assert!(
        has(&problems, "y", "mapping nodes.x.output.zz reads field zz"),
        "{problems:#?}"
    );
    // F3: needs that cannot be read: no false connectivity or guard-needs problem.
    let problems = check(json!({ "id": "w", "name": "W", "nodes": [
        { "id": "a", "kind": "approval" },
        { "id": "b", "kind": "approval", "needs": { "a": true }, "when": { "node": "a", "outcome": "completed" } }
    ] }))
    .await;
    assert!(!has(&problems, "a", "not connected"), "{problems:#?}");
    assert!(!has(&problems, "b", "not connected"), "{problems:#?}");
    assert!(!has(&problems, "b", "must also need it"), "{problems:#?}");
    assert!(
        problems
            .iter()
            .any(|p| p.node.as_deref() == Some("b") && p.field == "needs"),
        "{problems:#?}"
    );
}

/// Review round 23 of SPEC-10: each part of a node that cannot be read is a
/// problem on its own field, and what a node with unknown needs leaves
/// unknown (its descendants' ancestors) is not claimed.
#[tokio::test]
async fn each_unread_part_of_a_node_is_its_own_problem() {
    let f = fixture().await;
    let on_field = |problems: &[workflow::Problem], node: &str, field: &str| {
        problems
            .iter()
            .any(|p| p.node.as_deref() == Some(node) && p.field == field)
    };
    let check = |body: serde_json::Value| {
        let registry = &f.registry;
        async move { workflow::check(registry, &body).await.unwrap() }
    };
    // S1: a bad guard op is a problem on the guard, not on kind; the rest is read.
    let problems = check(json!({ "id": "w", "name": "W", "nodes": [
        { "id": "a", "kind": "wait", "secs": 5 },
        { "id": "b", "kind": "wait", "secs": 5, "needs": ["a"], "when": { "node": "a", "outcome": "completed", "op": "bogus" } },
        { "id": "c", "kind": "agent", "prompt": "x", "needs": ["a"], "when": { "node": "a", "op": "bogus" } }
    ] }))
    .await;
    assert!(on_field(&problems, "b", "when"), "{problems:#?}");
    assert!(!on_field(&problems, "b", "kind"), "{problems:#?}");
    assert!(on_field(&problems, "c", "when"), "{problems:#?}");
    assert!(on_field(&problems, "c", "agent"), "{problems:#?}");
    // S4: needs with a non-name is a problem on needs, also when more cannot be read.
    let problems = check(json!({ "id": "w", "name": "W", "nodes": [
        { "id": "b", "kind": "wait", "secs": 5 },
        { "id": "a", "kind": "agent", "prompt": "x", "needs": ["b", 5] }
    ] }))
    .await;
    assert!(on_field(&problems, "a", "needs"), "{problems:#?}");
    assert!(on_field(&problems, "a", "agent"), "{problems:#?}");
    // S3: needs null is a problem on needs, and says the node needs none.
    let problems = check(json!({ "id": "w", "name": "W", "nodes": [
        { "id": "a", "kind": "wait", "secs": 5, "needs": null },
        { "id": "b", "kind": "wait", "secs": 5 },
        { "id": "c", "kind": "wait", "secs": 5 }
    ] }))
    .await;
    assert!(on_field(&problems, "a", "needs"), "{problems:#?}");
    assert!(
        problems
            .iter()
            .any(|p| p.node.as_deref() == Some("b") && p.message.contains("not connected")),
        "{problems:#?}"
    );
    // S2: below a node with unknown needs, ancestry is not known.
    let problems = check(json!({ "id": "w", "name": "W", "nodes": [
        { "id": "y", "kind": "agent", "agent": "inspector", "prompt": "p",
          "output": { "schema": { "type": "object", "properties": { "f": { "type": "string" } } } } },
        { "id": "u", "kind": "wait", "secs": 5, "needs": { "y": true } },
        { "id": "n", "kind": "agent", "agent": "inspector", "needs": ["u"], "prompt": "{{nodes.y.output.f}}" }
    ] }))
    .await;
    assert!(
        !problems
            .iter()
            .any(|p| p.message.contains("not an ancestor")),
        "{problems:#?}"
    );
    assert!(on_field(&problems, "u", "needs"), "{problems:#?}");
}

/// Review round 24 of SPEC-10: a kind is a name. A number, null or another
/// value is a problem on kind, not a variant index that reads as another kind.
#[tokio::test]
async fn a_kind_that_is_not_a_name_is_a_problem_on_kind() {
    let f = fixture().await;
    for kind in [json!(1), json!(0), json!(null), json!(true), json!({})] {
        let body = json!({ "id": "w", "name": "W", "nodes": [
            { "id": "a", "kind": "approval" },
            { "id": "b", "kind": kind, "secs": 5, "needs": ["a"] }
        ] });
        let problems = workflow::check(&f.registry, &body).await.unwrap();
        assert!(
            problems
                .iter()
                .any(|p| p.node.as_deref() == Some("b") && p.field == "kind"),
            "kind {kind}: {problems:#?}"
        );
        assert!(matches!(
            workflow::save_value(&f.registry, &body, "tester", Expect::Any).await,
            Err(Error::Problems(_))
        ));
    }
}

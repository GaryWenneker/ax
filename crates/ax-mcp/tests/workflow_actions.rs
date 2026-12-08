//! SPEC-10 slice 10-C (U4, U8): the workflow actions of `ax_orchestration`.
//! `workflowValidate` returns every problem on its node, agents included;
//! `workflowSave` refuses unknown keys with their path; `workflowShow`,
//! `workflowHistory` and `workflowRestore` read and restore revisions;
//! `workflowRetry` and `workflowReject` act on a node; `workflowTemplates`
//! and `workflowTemplateInstall` install a template; `workflowStart` takes
//! `input`; `workflowDelete` is refused while a schedule starts the workflow.
#![cfg(feature = "orchestration")]

use ax_mcp::remote::orchestration::{definition, tool};
use serde_json::{json, Value};

struct Project {
    dir: tempfile::TempDir,
    db: ax_db::Database,
}

impl Project {
    async fn new() -> Self {
        isolate();
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        let db = ax_db::Database::open(&dir.path().join(".ax").join("ax.db"))
            .await
            .unwrap();
        Self { dir, db }
    }

    async fn call(&self, args: Value) -> Result<Value, String> {
        tool(self.dir.path(), &args, "gary").await
    }

    async fn ok(&self, args: Value) -> Value {
        self.call(args.clone())
            .await
            .unwrap_or_else(|error| panic!("{args}: {error}"))
    }

    async fn refused(&self, args: Value) -> String {
        match self.call(args.clone()).await {
            Ok(answer) => panic!("{args} was accepted: {answer}"),
            Err(error) => error,
        }
    }

    /// An agent a workflow node can run: enabled, and granted what the
    /// runtime does not enforce.
    async fn agent(&self, id: &str) {
        self.ok(json!({"action": "agentSave", "body": {
            "id": id, "name": id, "vendor": "claude",
            "grants": {"network": "unenforced-accepted", "filesystem": "unenforced-accepted",
                       "git": "unenforced-accepted", "deploy": "unenforced-accepted"}}}))
            .await;
        self.ok(json!({"action": "agentEnable", "id": id})).await;
    }

    async fn scalar(&self, statement: &str) -> String {
        sqlx::query_scalar(sqlx::AssertSqlSafe(statement.to_string()))
            .fetch_one(self.db.pool())
            .await
            .unwrap_or_else(|error| panic!("{statement}: {error}"))
    }
}

/// The machine store lives in a temporary ax home, and the module is on for it.
fn isolate() {
    static HOME: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    let home = HOME.get_or_init(|| {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".ax")).unwrap();
        std::fs::write(
            home.path().join(".ax").join("config.json"),
            r#"{"orchestration":{"enabled":true}}"#,
        )
        .unwrap();
        home
    });
    std::env::set_var("AX_HOME_DIR", home.path());
}

fn review() -> Value {
    json!({"id": "review", "name": "Review", "nodes": [
        {"id": "write", "kind": "agent", "agent": "writer", "prompt": "Write {{input}}"},
        {"id": "ask", "kind": "approval", "needs": ["write"]}
    ]})
}

fn node<'a>(run: &'a Value, id: &str) -> &'a Value {
    run["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["node"] == json!(id))
        .unwrap_or_else(|| panic!("no node {id}: {run}"))
}

fn problems_on(answer: &Value, node: &str) -> Vec<String> {
    answer["problems"]
        .as_array()
        .unwrap_or_else(|| panic!("no problems: {answer}"))
        .iter()
        .filter(|problem| problem["node"] == json!(node))
        .map(|problem| format!("{}: {}", problem["field"], problem["message"]))
        .collect()
}

/// Scenario 4 through MCP: one answer with every problem on its node, the
/// agent checks included; the save refuses with the same problems.
#[tokio::test]
async fn validate_lists_every_problem_and_save_refuses_them() {
    let p = Project::new().await;
    p.agent("writer").await;
    p.ok(
        json!({"action": "agentSave", "body": {"id": "idle", "name": "idle", "vendor": "claude"}}),
    )
    .await;
    let body = json!({"id": "review", "nodes": [
        {"id": "write", "kind": "agent", "prompt": "go", "agent": "writer"},
        {"id": "lonely", "kind": "approval"},
        {"id": "ghost", "kind": "agent", "prompt": "go", "agent": "nobody", "needs": ["write"]},
        {"id": "sleepy", "kind": "agent", "prompt": "go", "agent": "idle", "needs": ["write"]},
        {"id": "pause", "kind": "wait", "secs": 0, "needs": ["write"], "colour": "red"}
    ]});
    let answer = p
        .ok(json!({"action": "workflowValidate", "body": body}))
        .await;
    assert_eq!(answer["valid"], json!(false), "{answer}");
    assert!(
        problems_on(&answer, "lonely")[0].contains("not connected"),
        "{answer}"
    );
    assert!(
        problems_on(&answer, "ghost")[0].contains("nobody"),
        "{answer}"
    );
    assert!(
        problems_on(&answer, "sleepy")
            .iter()
            .any(|p| p.contains("disabled")),
        "{answer}"
    );
    let pause = problems_on(&answer, "pause");
    assert!(pause.iter().any(|p| p.contains("secs")), "{answer}");
    assert!(
        pause
            .iter()
            .any(|p| p.contains("unknown key: nodes[4].colour")),
        "{answer}"
    );
    assert!(problems_on(&answer, "write").is_empty(), "{answer}");
    assert!(
        answer["text"].as_str().unwrap().contains("problems"),
        "{answer}"
    );

    let refused = p
        .refused(json!({"action": "workflowSave", "body": body}))
        .await;
    for node in ["lonely", "ghost", "sleepy", "pause"] {
        assert!(refused.contains(&format!("node {node}:")), "{refused}");
    }
    assert!(refused.contains("nodes[4].colour"), "{refused}");

    let valid = p
        .ok(json!({"action": "workflowValidate", "body": review()}))
        .await;
    assert_eq!(valid["valid"], json!(true), "{valid}");
    assert_eq!(valid["order"], json!(["write", "ask"]), "{valid}");
    assert_eq!(valid["problems"], json!([]), "{valid}");
}

/// `workflowShow`, `workflowHistory` and `workflowRestore`, as their agent
/// equivalents: the stored definition and its problems, the revisions
/// oldest first, and an earlier one written again under `basedOn`.
#[tokio::test]
async fn show_history_and_restore_read_and_restore_revisions() {
    let p = Project::new().await;
    p.agent("writer").await;
    p.ok(json!({"action": "workflowSave", "body": review(), "create": true}))
        .await;
    let mut second = review();
    second["name"] = json!("Second");
    second["layout"] = json!({"write": {"x": 10, "y": 20}});
    p.ok(json!({"action": "workflowSave", "body": second, "basedOn": 1}))
        .await;

    let shown = p
        .ok(json!({"action": "workflowShow", "id": "review"}))
        .await;
    assert_eq!(shown["version"], json!(2), "{shown}");
    assert_eq!(shown["workflow"]["name"], json!("Second"), "{shown}");
    assert_eq!(
        shown["workflow"]["layout"]["write"]["x"],
        json!(10.0),
        "{shown}"
    );
    assert_eq!(shown["problems"], json!([]), "{shown}");
    assert_eq!(shown["unknownKeys"], json!([]), "{shown}");

    let history = p
        .ok(json!({"action": "workflowHistory", "id": "review"}))
        .await;
    let versions: Vec<i64> = history["revisions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["version"].as_i64().unwrap())
        .collect();
    assert_eq!(versions, [1, 2], "{history}");
    assert_eq!(history["revisions"][0]["actor"], json!("gary"), "{history}");

    let stale = p
        .refused(json!({"action": "workflowRestore", "id": "review", "version": 1, "basedOn": 1}))
        .await;
    assert!(stale.contains("conflict"), "{stale}");
    let restored = p
        .ok(json!({"action": "workflowRestore", "id": "review", "version": 1, "basedOn": 2}))
        .await;
    assert_eq!(restored["version"], json!(3), "{restored}");
    let shown = p
        .ok(json!({"action": "workflowShow", "id": "review"}))
        .await;
    assert_eq!(shown["workflow"]["name"], json!("Review"), "{shown}");

    // A disabled agent shows as a problem of the stored workflow.
    p.ok(json!({"action": "agentDisable", "id": "writer"}))
        .await;
    let shown = p
        .ok(json!({"action": "workflowShow", "id": "review"}))
        .await;
    assert!(
        shown["problems"].to_string().contains("disabled"),
        "{shown}"
    );
    let missing = p
        .refused(json!({"action": "workflowShow", "id": "ghost"}))
        .await;
    assert!(missing.contains("ghost"), "{missing}");
}

/// `workflowStart` takes `input`; `prompt`, its older name, still works;
/// both at once are refused.
#[tokio::test]
async fn start_takes_input() {
    let p = Project::new().await;
    p.ok(
        json!({"action": "workflowSave", "body": {"id": "gate", "nodes": [
        {"id": "ask", "kind": "approval"}]}}),
    )
    .await;
    let run = p
        .ok(json!({"action": "workflowStart", "id": "gate", "input": "release 7"}))
        .await;
    let id = run["id"].as_str().unwrap().to_string();
    let stored = p
        .scalar(&format!(
            "SELECT input FROM orch_workflow_runs WHERE id = '{id}'"
        ))
        .await;
    assert_eq!(stored, "release 7");
    p.ok(json!({"action": "workflowStart", "id": "gate", "prompt": "older"}))
        .await;
    let both = p
        .refused(json!({"action": "workflowStart", "id": "gate", "input": "a", "prompt": "b"}))
        .await;
    assert!(both.contains("input"), "{both}");
}

/// `workflowReject` fails a waiting approval with its reason; `workflowRetry`
/// opens it again, so it waits again, and its skipped dependant is pending.
/// Both are audited. (An attempt counts runs: an approval has none.)
#[tokio::test]
async fn reject_and_retry_act_on_a_node() {
    let p = Project::new().await;
    p.ok(
        json!({"action": "workflowSave", "body": {"id": "gate", "nodes": [
        {"id": "ask", "kind": "approval"},
        {"id": "after", "kind": "wait", "secs": 60, "needs": ["ask"]}]}}),
    )
    .await;
    let run = p.ok(json!({"action": "workflowStart", "id": "gate"})).await;
    let id = run["id"].as_str().unwrap().to_string();
    // The schema's `maxLength: 2000` holds: a longer reason is refused and
    // the node still waits.
    let long = "x".repeat(2001);
    let too_long = p
        .refused(json!({"action": "workflowReject", "id": id, "node": "ask", "reason": long}))
        .await;
    assert!(too_long.contains("at most 2000 characters"), "{too_long}");
    let rejected = p
        .ok(json!({"action": "workflowReject", "id": id, "node": "ask", "reason": "not yet"}))
        .await;
    assert_eq!(rejected["state"], json!("failed"), "{rejected}");
    let ask = node(&rejected, "ask");
    assert_eq!(ask["state"], json!("failed"), "{rejected}");
    assert!(
        ask["message"].as_str().unwrap().contains("not yet"),
        "{rejected}"
    );
    let again = p
        .refused(json!({"action": "workflowReject", "id": id, "node": "ask"}))
        .await;
    assert!(again.contains("not waiting"), "{again}");

    let retried = p
        .ok(json!({"action": "workflowRetry", "id": id, "node": "ask"}))
        .await;
    assert_eq!(retried["state"], json!("running"), "{retried}");
    assert_eq!(
        node(&retried, "ask")["state"],
        json!("waiting_for_approval"),
        "{retried}"
    );
    assert_eq!(
        node(&retried, "after")["state"],
        json!("pending"),
        "{retried}"
    );
    let twice = p
        .refused(json!({"action": "workflowRetry", "id": id, "node": "ask"}))
        .await;
    assert!(twice.contains("only a failed"), "{twice}");

    let audit = p.ok(json!({"action": "audit"})).await.to_string();
    assert!(audit.contains("workflow.reject"), "{audit}");
    assert!(audit.contains("workflow.retry"), "{audit}");
    // A reason belongs to a reject only.
    let wrong = p
        .refused(json!({"action": "workflowApprove", "id": id, "node": "ask", "reason": "x"}))
        .await;
    assert!(wrong.contains("reason"), "{wrong}");
}

/// `workflowTemplates` lists the built-in workflows; `workflowTemplateInstall`
/// stores one under `newId`, and a taken id is refused with `exists`.
#[tokio::test]
async fn a_workflow_template_is_listed_and_installed() {
    let p = Project::new().await;
    let listed = p.ok(json!({"action": "workflowTemplates"})).await;
    let first = listed["templates"][0].clone();
    let template = first["id"].as_str().unwrap().to_string();
    assert!(first["workflow"]["nodes"].is_array(), "{listed}");
    let installed = p
        .ok(json!({"action": "workflowTemplateInstall", "id": template, "newId": "my-gate"}))
        .await;
    assert_eq!(installed["id"], json!("my-gate"), "{installed}");
    assert_eq!(installed["version"], json!(1), "{installed}");
    let taken = p
        .refused(json!({"action": "workflowTemplateInstall", "id": template, "newId": "my-gate"}))
        .await;
    assert!(taken.contains("exists"), "{taken}");
    p.ok(json!({"action": "workflowShow", "id": "my-gate"}))
        .await;
}

/// A workflow a schedule starts is not deleted, and the refusal names it.
#[tokio::test]
async fn a_workflow_a_schedule_starts_is_not_deleted() {
    let p = Project::new().await;
    p.ok(
        json!({"action": "workflowSave", "body": {"id": "gate", "nodes": [
        {"id": "ask", "kind": "approval"}]}}),
    )
    .await;
    p.ok(
        json!({"action": "scheduleSave", "body": {"id": "nightly-gate", "workflow": "gate",
        "trigger": {"kind": "manual"}}}),
    )
    .await;
    let refused = p
        .refused(json!({"action": "workflowDelete", "id": "gate"}))
        .await;
    assert!(refused.contains("nightly-gate"), "{refused}");
    p.ok(json!({"action": "scheduleDelete", "id": "nightly-gate"}))
        .await;
    p.ok(json!({"action": "workflowDelete", "id": "gate"}))
        .await;
}

/// The schema names every new action and argument.
#[test]
fn the_schema_lists_the_workflow_actions_and_arguments() {
    let schema = definition();
    let actions = schema["inputSchema"]["properties"]["action"]["enum"].to_string();
    let description = schema["description"].as_str().unwrap();
    for action in [
        "workflowShow",
        "workflowHistory",
        "workflowRestore",
        "workflowRetry",
        "workflowReject",
        "workflowTemplates",
        "workflowTemplateInstall",
    ] {
        assert!(actions.contains(&format!("\"{action}\"")), "{action}");
        assert!(description.contains(action), "{action}");
    }
    for argument in ["input", "reason"] {
        assert!(
            schema["inputSchema"]["properties"].get(argument).is_some(),
            "{argument}"
        );
    }
}

/// `workflowRun` carries the definition the run was started with
/// (`workflow`), so the designer can draw a run on its own graph and stored
/// layout, also after the workflow was changed (SPEC-10 U5).
#[tokio::test]
async fn a_workflow_run_carries_the_definition_it_started_with() {
    let p = Project::new().await;
    p.ok(
        json!({"action": "workflowSave", "body": {"id": "drawn", "nodes": [
        {"id": "ask", "kind": "approval"},
        {"id": "after", "kind": "wait", "secs": 60, "needs": ["ask"]}],
        "layout": {"ask": {"x": 10, "y": 20}, "after": {"x": 300, "y": 20}}}, "create": true}),
    )
    .await;
    let run = p
        .ok(json!({"action": "workflowStart", "id": "drawn"}))
        .await;
    let id = run["id"].as_str().unwrap().to_string();
    p.ok(
        json!({"action": "workflowSave", "basedOn": 1, "body": {"id": "drawn", "nodes": [
        {"id": "ask", "kind": "approval"},
        {"id": "other", "kind": "wait", "secs": 60, "needs": ["ask"]}]}}),
    )
    .await;
    let read = p.ok(json!({"action": "workflowRun", "id": id})).await;
    let nodes: Vec<&str> = read["workflow"]["nodes"]
        .as_array()
        .unwrap_or_else(|| panic!("no workflow: {read}"))
        .iter()
        .map(|node| node["id"].as_str().unwrap())
        .collect();
    assert_eq!(nodes, ["ask", "after"], "{read}");
    assert_eq!(
        read["workflow"]["layout"]["after"]["x"].as_f64(),
        Some(300.0),
        "{read}"
    );
    assert_eq!(
        node(&read, "ask")["liveState"],
        json!("approval-required"),
        "{read}"
    );
}

/// Review round 5, A1: a save that names the stored workflow it starts
/// from (`id`) is refused when its body carries another id. Without the
/// check, an edit of `wa` whose id was changed to `wb` passed `basedOn: 1`
/// against `wb` v1 and stored `wa`'s nodes as `wb` v2. Nothing is stored
/// on the refusal; the same save with the matching id goes through.
#[tokio::test]
async fn a_save_based_on_one_workflow_cannot_overwrite_another() {
    let p = Project::new().await;
    let flow = |id: &str, node: &str| json!({"id": id, "name": id, "nodes": [{"id": node, "kind": "approval"}]});
    p.ok(json!({"action": "workflowSave", "create": true, "body": flow("wa", "a")}))
        .await;
    p.ok(json!({"action": "workflowSave", "create": true, "body": flow("wb", "b")}))
        .await;
    let refused = p
        .refused(
            json!({"action": "workflowSave", "id": "wa", "basedOn": 1, "body": flow("wb", "a")}),
        )
        .await;
    assert!(
        refused.contains("wa") && refused.contains("wb") && refused.contains("create"),
        "{refused}"
    );
    let shown = p.ok(json!({"action": "workflowShow", "id": "wb"})).await;
    assert_eq!(shown["version"], json!(1), "{shown}");
    assert_eq!(
        p.scalar(
            "SELECT CAST(COUNT(*) AS TEXT) FROM orch_workflow_revisions WHERE workflow_id = 'wb'"
        )
        .await,
        "1"
    );
    p.ok(json!({"action": "workflowSave", "id": "wa", "basedOn": 1, "body": flow("wa", "a2")}))
        .await;
}

//! SPEC-07 U4: the server actions phase 07 adds to `ax_orchestration`:
//! `create`/`basedOn` on the save actions, `scheduleDelete` and
//! `workflowDelete`, `afterSeq` on `run`, the overview's window, blocked
//! runs, workflow approvals and readiness, unknown cost per agent, the real
//! isolation of the workers and the audit read.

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

    async fn sql(&self, statement: &str) {
        // A test helper: the statement lives for the test process.
        let statement: &'static str = Box::leak(statement.to_string().into_boxed_str());
        sqlx::raw_sql(statement)
            .execute(self.db.pool())
            .await
            .unwrap_or_else(|error| panic!("{statement}: {error}"));
    }

    /// One agent, so schedules and workflows have something to name.
    async fn agent(&self, id: &str) {
        self.ok(json!({"action": "agentSave", "body": {"id": id, "name": id, "vendor": "claude"}}))
            .await;
        // Run rows are written straight to the store below.
        ax_orchestrator::ensure_schema(self.db.pool())
            .await
            .unwrap();
    }

    /// A run row as a worker would leave it.
    async fn run(&self, id: &str, agent: &str, state: &str, cost: Option<f64>, created: i64) {
        let cost = cost.map_or("NULL".to_string(), |cost| cost.to_string());
        self.sql(&format!(
            "INSERT INTO orch_runs (id, agent_id, state, trigger_kind, cost_usd, created_at)
             VALUES ('{id}', '{agent}', '{state}', 'manual', {cost}, {created})"
        ))
        .await;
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

/// Scenario 4 (server side): `create` refuses a taken id with `exists`,
/// `basedOn` refuses a changed version with `conflict`, and an existing
/// schedule can be edited.
#[tokio::test]
async fn create_refuses_a_taken_id_and_based_on_refuses_a_changed_version() {
    let p = Project::new().await;
    p.agent("helper").await;

    // Agents.
    let agent = |name: &str| json!({"id": "writer", "name": name, "vendor": "claude"});
    let first = p
        .ok(json!({"action": "agentSave", "create": true, "body": agent("one")}))
        .await;
    assert_eq!(first["version"], json!(1), "{first}");
    let taken = p
        .refused(json!({"action": "agentSave", "create": true, "body": agent("two")}))
        .await;
    assert!(taken.starts_with("exists:"), "{taken}");
    let second = p
        .ok(json!({"action": "agentSave", "basedOn": 1, "body": agent("two")}))
        .await;
    assert_eq!(second["version"], json!(2), "{second}");
    let stale = p
        .refused(json!({"action": "agentSave", "basedOn": 1, "body": agent("three")}))
        .await;
    assert!(
        stale.starts_with("conflict:") && stale.contains('2'),
        "{stale}"
    );

    // Schedules: a new one, a taken id, an edit of the stored version, a stale edit.
    let schedule = |prompt: &str| json!({"id": "nightly", "agent": "helper", "trigger": {"kind": "manual"}, "prompt": prompt});
    let made = p
        .ok(json!({"action": "scheduleSave", "create": true, "body": schedule("a")}))
        .await;
    assert_eq!(made["version"], json!(1), "{made}");
    let taken = p
        .refused(json!({"action": "scheduleSave", "create": true, "body": schedule("b")}))
        .await;
    assert!(
        taken.starts_with("exists:") && taken.contains("nightly"),
        "{taken}"
    );
    let edited = p
        .ok(json!({"action": "scheduleSave", "basedOn": 1, "body": schedule("b")}))
        .await;
    assert_eq!(edited["version"], json!(2), "{edited}");
    assert_eq!(edited["schedule"]["prompt"], json!("b"), "{edited}");
    let stale = p
        .refused(json!({"action": "scheduleSave", "basedOn": 1, "body": schedule("c")}))
        .await;
    assert!(
        stale.starts_with("conflict:") && stale.contains("version 2"),
        "{stale}"
    );
    let stored = p.ok(json!({"action": "schedules"})).await;
    assert_eq!(
        stored["schedules"][0]["schedule"]["prompt"],
        json!("b"),
        "{stored}"
    );

    // Workflows.
    let flow = |name: &str| json!({"id": "review", "name": name, "nodes": [{"id": "ask", "kind": "approval"}]});
    let made = p
        .ok(json!({"action": "workflowSave", "create": true, "body": flow("one")}))
        .await;
    assert_eq!(made["version"], json!(1), "{made}");
    let taken = p
        .refused(json!({"action": "workflowSave", "create": true, "body": flow("two")}))
        .await;
    assert!(
        taken.starts_with("exists:") && taken.contains("review"),
        "{taken}"
    );
    p.ok(json!({"action": "workflowSave", "basedOn": 1, "body": flow("two")}))
        .await;
    let stale = p
        .refused(json!({"action": "workflowSave", "basedOn": 1, "body": flow("three")}))
        .await;
    assert!(
        stale.starts_with("conflict:") && stale.contains("version 2"),
        "{stale}"
    );

    // An edit of something that is not stored, and both switches at once.
    let missing = p
        .refused(json!({"action": "scheduleSave", "basedOn": 1, "body": {"id": "none", "agent": "helper", "trigger": {"kind": "manual"}}}))
        .await;
    assert!(missing.contains("none"), "{missing}");
    let both = p
        .refused(json!({"action": "workflowSave", "create": true, "basedOn": 1, "body": flow("x")}))
        .await;
    assert!(
        both.contains("create") && both.contains("basedOn"),
        "{both}"
    );
    let wrong = p
        .refused(json!({"action": "agentSave", "basedOn": "one", "body": agent("x")}))
        .await;
    assert!(wrong.contains("basedOn"), "{wrong}");
}

/// Schedules and workflows can be deleted; a workflow with an active run
/// cannot, and the refusal names the run. Runs stay readable.
#[tokio::test]
async fn schedules_and_workflows_are_deleted_and_an_active_run_blocks_a_workflow_delete() {
    let p = Project::new().await;
    p.agent("helper").await;
    p.ok(json!({"action": "scheduleSave", "body": {"id": "nightly", "agent": "helper", "trigger": {"kind": "manual"}}}))
        .await;
    let gone = p
        .ok(json!({"action": "scheduleDelete", "id": "nightly"}))
        .await;
    assert!(gone["text"].as_str().unwrap().contains("nightly"), "{gone}");
    let listed = p.ok(json!({"action": "schedules"})).await;
    assert_eq!(listed["schedules"], json!([]), "{listed}");
    let again = p
        .refused(json!({"action": "scheduleDelete", "id": "nightly"}))
        .await;
    assert!(again.contains("nightly"), "{again}");

    p.ok(json!({"action": "workflowSave", "body": {"id": "review", "nodes": [{"id": "ask", "kind": "approval"}]}}))
        .await;
    p.sql(
        "INSERT INTO orch_workflow_runs (id, workflow_id, workflow_version, body, state, created_at)
         VALUES ('wr-1', 'review', 1, '{}', 'running', 1)",
    )
    .await;
    let busy = p
        .refused(json!({"action": "workflowDelete", "id": "review"}))
        .await;
    assert!(busy.contains("wr-1"), "{busy}");
    let still = p.ok(json!({"action": "workflows"})).await;
    assert_eq!(still["workflows"].as_array().unwrap().len(), 1, "{still}");

    p.sql("UPDATE orch_workflow_runs SET state = 'completed' WHERE id = 'wr-1'")
        .await;
    p.ok(json!({"action": "workflowDelete", "id": "review"}))
        .await;
    let listed = p.ok(json!({"action": "workflows"})).await;
    assert_eq!(listed["workflows"], json!([]), "{listed}");
    let history = p
        .ok(json!({"action": "workflowRuns", "id": "review"}))
        .await;
    assert_eq!(
        history["workflowRuns"].as_array().unwrap().len(),
        1,
        "{history}"
    );
    let missing = p
        .refused(json!({"action": "workflowDelete", "id": "review"}))
        .await;
    assert!(missing.contains("review"), "{missing}");

    let audit = p.ok(json!({"action": "audit"})).await;
    let actions: Vec<&str> = audit["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["action"].as_str().unwrap())
        .collect();
    assert!(actions.contains(&"schedule.delete"), "{audit}");
    assert!(actions.contains(&"workflow.delete"), "{audit}");
}

/// Scenario 7 (server side): `run` with `afterSeq` returns only the newer lines.
#[tokio::test]
async fn run_returns_only_the_log_lines_after_after_seq() {
    let p = Project::new().await;
    p.agent("helper").await;
    p.run("r-1", "helper", "running", None, 1).await;
    for seq in 1..=3 {
        p.sql(&format!(
            "INSERT INTO orch_run_logs (run_id, seq, at, stream, text) VALUES ('r-1', {seq}, {seq}, 'stdout', 'line {seq}')"
        ))
        .await;
    }
    let all = p.ok(json!({"action": "run", "id": "r-1"})).await;
    assert_eq!(all["logs"].as_array().unwrap().len(), 3, "{all}");
    let newer = p
        .ok(json!({"action": "run", "id": "r-1", "afterSeq": 2}))
        .await;
    let lines = newer["logs"].as_array().unwrap();
    assert_eq!(lines.len(), 1, "{newer}");
    assert_eq!(lines[0]["text"], json!("line 3"), "{newer}");
    let none = p
        .ok(json!({"action": "run", "id": "r-1", "afterSeq": 3}))
        .await;
    assert_eq!(none["logs"], json!([]), "{none}");
    let wrong = p
        .refused(json!({"action": "run", "id": "r-1", "afterSeq": -1}))
        .await;
    assert!(wrong.contains("afterSeq"), "{wrong}");
    // An argument another action reads is refused, not ignored.
    let elsewhere = p.refused(json!({"action": "runs", "afterSeq": 2})).await;
    assert!(
        elsewhere.contains("afterSeq is not an argument of runs"),
        "{elsewhere}"
    );
    let create = p
        .refused(json!({"action": "scheduleTrigger", "id": "x", "create": true}))
        .await;
    assert!(create.contains("create is not an argument"), "{create}");
}

/// Scenario 12 (server side): each overview figure is a named field, the
/// window says how many runs were counted, blocked runs and workflow
/// approvals are counted, readiness is reported, and agents say how many of
/// their finished runs have no known cost.
#[tokio::test]
async fn the_overview_names_its_window_blocked_runs_approvals_and_readiness() {
    let p = Project::new().await;
    p.agent("helper").await;
    p.run("r-ok", "helper", "completed", Some(1.5), 1).await;
    p.run("r-bad", "helper", "failed", None, 2).await;
    p.run("r-blocked", "helper", "cancelled", None, 3).await;
    // Blocked by the execution gate: it ends failed, but it is blocked, not a failure.
    p.run("r-gated", "helper", "failed", None, 6).await;
    p.run("r-wait", "helper", "waiting_for_approval", None, 4)
        .await;
    p.run("r-live", "helper", "running", None, 5).await;
    // Only these started; a blocked run never did, so it has no cost to be unknown.
    p.sql("UPDATE orch_runs SET started_at = created_at WHERE id IN ('r-ok', 'r-bad', 'r-live')")
        .await;
    p.sql(
        "INSERT INTO orch_run_events (run_id, seq, at, from_state, to_state, message) VALUES
         ('r-blocked', 1, 3, NULL, 'pending', 'created'),
         ('r-blocked', 2, 3, 'pending', 'cancelled', 'blocked: the kill switch is on'),
         ('r-bad', 1, 2, 'running', 'failed', 'exit 1'),
         ('r-gated', 1, 6, 'preparing', 'failed', 'blocked: this runtime cannot enforce the network restriction')",
    )
    .await;
    p.sql(
        "INSERT INTO orch_workflow_runs (id, workflow_id, workflow_version, body, state, created_at)
         VALUES ('wr-1', 'review', 1, '{}', 'running', 1)",
    )
    .await;
    p.sql(
        "INSERT INTO orch_workflow_nodes (workflow_run_id, node_id, state) VALUES ('wr-1', 'ask', 'waiting_for_approval')",
    )
    .await;

    let overview = p.ok(json!({"action": "overview"})).await;
    assert_eq!(overview["window"]["counted"], json!(6), "{overview}");
    assert_eq!(overview["window"]["limit"], json!(200), "{overview}");
    assert_eq!(overview["window"]["latest"], json!(true), "{overview}");
    // Blocked runs are counted once: as blocked, whether they ended cancelled or failed.
    assert_eq!(overview["blocked"], json!(2), "{overview}");
    assert_eq!(overview["recentFailures"], json!(1), "{overview}");
    // A blocked run is no attempt: the success rate is over r-ok and r-bad.
    assert_eq!(overview["successRate"], json!(0.5), "{overview}");
    assert_eq!(overview["runsWithUnknownCost"], json!(1), "{overview}");
    assert_eq!(overview["workflowApprovals"], json!(1), "{overview}");
    assert_eq!(overview["waitingForApproval"], json!(2), "{overview}");
    let readiness = &overview["readiness"];
    assert_eq!(readiness["module"]["enabled"], json!(true), "{overview}");
    assert_eq!(readiness["service"], json!("absent"), "{overview}");
    assert!(readiness["runtimes"].is_array(), "{overview}");

    let agents = p.ok(json!({"action": "agents"})).await;
    let helper = agents["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == json!("helper"))
        .unwrap()
        .clone();
    assert_eq!(helper["knownCostUsd"], json!(1.5), "{helper}");
    // r-bad ran and ended without a cost; the blocked runs never ran; running and
    // waiting runs have not ended.
    assert_eq!(helper["runsWithUnknownCost"], json!(1), "{helper}");
}

/// Workers report the isolation this project gets: a worktree per writing
/// run in a Git repository, none elsewhere.
#[tokio::test]
async fn workers_report_the_real_isolation() {
    let p = Project::new().await;
    p.agent("helper").await;
    let plain = p.ok(json!({"action": "workers"})).await;
    assert_eq!(plain["isolation"]["kind"], json!("none"), "{plain}");
    assert!(
        plain["isolation"]["text"]
            .as_str()
            .unwrap()
            .contains("not a Git repository"),
        "{plain}"
    );
    std::fs::create_dir_all(p.dir.path().join(".git")).unwrap();
    let git = p.ok(json!({"action": "workers"})).await;
    assert_eq!(git["isolation"]["kind"], json!("worktree"), "{git}");
}

/// The audit trail is read newest first, up to `limit`, redacted as stored.
#[tokio::test]
async fn the_audit_trail_is_read_newest_first_and_redacted() {
    let p = Project::new().await;
    p.agent("helper").await;
    ax_orchestrator::runs::audit(
        p.db.pool(),
        "gary",
        "test.secret",
        "helper",
        "token ghp_R8xKq2mZ7vLp4Ns9Tc3Wd6Yb1Hf5Jg0Ae2Q",
    )
    .await
    .unwrap();
    ax_orchestrator::runs::audit(p.db.pool(), "gary", "test.last", "helper", "")
        .await
        .unwrap();
    let audit = p.ok(json!({"action": "audit", "limit": 2})).await;
    let entries = audit["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2, "{audit}");
    assert_eq!(entries[0]["action"], json!("test.last"), "{audit}");
    assert_eq!(entries[1]["action"], json!("test.secret"), "{audit}");
    assert!(!audit.to_string().contains("ghp_R8xKq2mZ"), "{audit}");
    for key in ["id", "at", "actor", "subject", "detail"] {
        assert!(entries[0].get(key).is_some(), "{key}: {audit}");
    }
}

/// The schema names every new action and argument, so a client can find them.
#[test]
fn the_schema_lists_the_new_actions_and_arguments() {
    let schema = definition();
    let actions = schema["inputSchema"]["properties"]["action"]["enum"].to_string();
    for action in ["scheduleDelete", "workflowDelete", "audit"] {
        assert!(actions.contains(&format!("\"{action}\"")), "{action}");
    }
    for argument in ["create", "basedOn", "afterSeq"] {
        assert!(
            schema["inputSchema"]["properties"].get(argument).is_some(),
            "{argument}"
        );
    }
}

/// SPEC-07 C1: a page that is open when the module is switched off reads
/// data that is stored already. Each such answer says the module is off, so
/// the page shows the off panel and not the rows with their actions.
#[tokio::test]
async fn a_read_while_the_module_is_off_says_so() {
    let p = Project::new().await;
    p.agent("helper").await;
    p.run("r-1", "helper", "completed", Some(0.1), 1).await;
    let on = p.ok(json!({"action": "runs"})).await;
    assert!(on.get("module").is_none(), "{on}");
    std::fs::write(
        p.dir.path().join("ax.json"),
        r#"{"orchestration":{"enabled":false}}"#,
    )
    .unwrap();
    for action in ["runs", "schedules", "workflows", "events", "workers"] {
        let off = p.ok(json!({"action": action})).await;
        assert_eq!(off["module"]["enabled"], json!(false), "{action}: {off}");
    }
    // The stored rows are still in the answer: reading and stopping go on.
    let runs = p.ok(json!({"action": "runs"})).await;
    assert_eq!(runs["runs"].as_array().map(Vec::len), Some(1), "{runs}");
    // Policy agents exist whatever the module state; their reads are not marked.
    let agents = p.ok(json!({"action": "agents"})).await;
    assert!(agents.get("module").is_none(), "{agents}");
    // One agent's read carries its stored runs (the Run tab), so it is marked too.
    let agent = p.ok(json!({"action": "agent", "id": "helper"})).await;
    assert_eq!(agent["module"]["enabled"], json!(false), "{agent}");
    let history = p
        .ok(json!({"action": "agentHistory", "id": "helper"}))
        .await;
    assert!(history.get("module").is_none(), "{history}");
}

/// SPEC-09 U1/U10 (G1): `scheduleDuplicate {id, newId}` copies every field
/// but the id, stores the copy paused, refuses a taken id with `exists`,
/// and is a schedule change for the gate.
#[tokio::test]
async fn schedule_duplicate_copies_a_schedule_paused_and_refuses_a_taken_id() {
    let p = Project::new().await;
    p.agent("helper").await;
    let body = json!({"id": "nightly", "agent": "helper", "prompt": "go",
        "trigger": {"kind": "cron", "expression": "0 3 * * *"}, "timezone": "Europe/Amsterdam",
        "overlap": "queue", "missed": "catchUp", "priority": 4, "maxRunsPerHour": 2});
    p.ok(json!({"action": "scheduleSave", "body": body})).await;
    p.ok(json!({"action": "scheduleResume", "id": "nightly"}))
        .await;
    let copy = p
        .ok(json!({"action": "scheduleDuplicate", "id": "nightly", "newId": "nightly-2"}))
        .await;
    assert_eq!(copy["enabled"], json!(false), "{copy}");
    assert_eq!(copy["version"], json!(1), "{copy}");
    let mut expected = body.clone();
    expected["id"] = json!("nightly-2");
    for field in [
        "agent",
        "prompt",
        "trigger",
        "timezone",
        "overlap",
        "missed",
        "priority",
        "maxRunsPerHour",
    ] {
        assert_eq!(copy["schedule"][field], expected[field], "{field}: {copy}");
    }
    assert_eq!(copy["schedule"]["id"], json!("nightly-2"), "{copy}");
    let taken = p
        .refused(json!({"action": "scheduleDuplicate", "id": "nightly", "newId": "nightly-2"}))
        .await;
    assert!(taken.starts_with("exists:"), "{taken}");
    let no_new = p
        .refused(json!({"action": "scheduleDuplicate", "id": "nightly"}))
        .await;
    assert!(no_new.contains("newId"), "{no_new}");
    let audit = p.ok(json!({"action": "audit", "limit": 5})).await;
    assert!(audit.to_string().contains("nightly-2"), "{audit}");
}

/// SPEC-09 C7 (Q9-6): `scheduleShow {id}` and `schedules` serve `lastFire`,
/// with the reason a fire was refused.
#[tokio::test]
async fn schedule_show_and_schedules_serve_the_last_fire() {
    let p = Project::new().await;
    p.agent("helper").await;
    p.ok(json!({"action": "scheduleSave", "body": {"id": "button", "agent": "helper", "trigger": {"kind": "manual"}}}))
        .await;
    let before = p
        .ok(json!({"action": "scheduleShow", "id": "button"}))
        .await;
    assert_eq!(before["schedule"]["id"], json!("button"), "{before}");
    assert_eq!(before["lastFire"], Value::Null, "{before}");
    // The agent is disabled (agentSave stores it so): the fire is refused.
    p.refused(json!({"action": "scheduleTrigger", "id": "button"}))
        .await;
    let shown = p
        .ok(json!({"action": "scheduleShow", "id": "button"}))
        .await;
    assert_eq!(shown["lastFire"]["outcome"], json!("refused"), "{shown}");
    assert!(
        shown["lastFire"]["reason"]
            .as_str()
            .unwrap()
            .contains("helper"),
        "{shown}"
    );
    assert!(
        shown["text"].as_str().unwrap().contains("refused"),
        "{shown}"
    );
    let listed = p.ok(json!({"action": "schedules"})).await;
    assert_eq!(
        listed["schedules"][0]["lastFire"]["outcome"],
        json!("refused"),
        "{listed}"
    );
    let missing = p
        .refused(json!({"action": "scheduleShow", "id": "ghost"}))
        .await;
    assert!(missing.contains("ghost"), "{missing}");
}

/// SPEC-09 U2: a schedule save names the event-trigger field it refuses.
#[tokio::test]
async fn schedule_save_names_the_event_trigger_field_it_refuses() {
    let p = Project::new().await;
    p.agent("helper").await;
    for (trigger, field) in [
        (
            json!({"kind": "event", "eventType": "git.push"}),
            "eventType",
        ),
        (
            json!({"kind": "event", "eventType": "git.commit", "filter": {"a b": "x"}}),
            "filter",
        ),
        (
            json!({"kind": "event", "eventType": "git.commit", "maxDepth": 0}),
            "maxDepth",
        ),
    ] {
        let refused = p
            .refused(json!({"action": "scheduleSave", "body": {"id": "on", "agent": "helper", "trigger": trigger}}))
            .await;
        assert!(refused.contains(field), "{field}: {refused}");
    }
}

#[test]
fn the_schema_lists_the_phase_09_schedule_actions() {
    let schema = definition();
    let actions = schema["inputSchema"]["properties"]["action"]["enum"].to_string();
    for action in ["scheduleDuplicate", "scheduleShow"] {
        assert!(actions.contains(&format!("\"{action}\"")), "{action}");
    }
    let description = schema["description"].as_str().unwrap();
    assert!(description.contains("scheduleDuplicate"), "{description}");
    assert!(description.contains("scheduleShow"), "{description}");
}

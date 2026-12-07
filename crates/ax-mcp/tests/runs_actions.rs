//! SPEC-11 slice 11-D (U6, U7; scenarios 10 and 11), server side: `runs`
//! filtered by the server with a cursor, `run` with its detail fields and a
//! log limit, and `runReplay` with its gate and audit.
#![cfg(feature = "orchestration")]

use ax_mcp::remote::orchestration::{definition, remote_tool, tool};
use ax_orchestrator::gate::Identity;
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
        let statement: &'static str = Box::leak(statement.to_string().into_boxed_str());
        sqlx::raw_sql(statement)
            .execute(self.db.pool())
            .await
            .unwrap_or_else(|error| panic!("{statement}: {error}"));
    }

    async fn agent(&self, id: &str) {
        self.ok(json!({"action": "agentSave", "body": {"id": id, "name": id, "vendor": "claude"}}))
            .await;
        self.ok(json!({"action": "agentEnable", "id": id})).await;
        ax_orchestrator::ensure_schema(self.db.pool())
            .await
            .unwrap();
    }

    async fn run(&self, id: &str, state: &str, trigger: &str, created: i64) {
        self.sql(&format!(
            "INSERT INTO orch_runs (id, agent_id, agent_version, vendor, model, state, trigger_kind,
                                    trigger_ref, created_at)
             VALUES ('{id}', 'helper', 2, 'claude', 'sonnet', '{state}', '{trigger}', 'ann', {created})"
        ))
        .await;
    }
}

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

fn ids(answer: &Value) -> Vec<String> {
    answer["runs"]
        .as_array()
        .unwrap_or_else(|| panic!("{answer}"))
        .iter()
        .map(|run| run["id"].as_str().unwrap().to_string())
        .collect()
}

const DAY: i64 = 24 * 60 * 60 * 1000;

/// Scenario 10, server side: `runs` filters by state and date range on the
/// server, finds a run outside the newest 100, and pages with `nextCursor`.
#[tokio::test]
async fn runs_are_filtered_by_the_server_and_paged_with_a_cursor() {
    let p = Project::new().await;
    p.agent("helper").await;
    let now = 1_800_000_000_000_i64;
    let mut rows = Vec::new();
    for n in 0..110 {
        rows.push(format!(
            "('n-{n:03}', 'helper', 'completed', 'manual', {})",
            now - n
        ));
    }
    p.sql(&format!(
        "INSERT INTO orch_runs (id, agent_id, state, trigger_kind, created_at) VALUES {}",
        rows.join(", ")
    ))
    .await;
    p.run("old", "failed", "schedule", now - 40 * DAY).await;
    let newest = p.ok(json!({"action": "runs", "limit": 100})).await;
    assert_eq!(ids(&newest).len(), 100);
    assert!(!ids(&newest).contains(&"old".to_string()));
    let cursor = newest["nextCursor"]
        .as_str()
        .expect("a next page")
        .to_string();
    let next = p
        .ok(json!({"action": "runs", "limit": 100, "cursor": cursor}))
        .await;
    assert_eq!(ids(&next).len(), 11, "{next}");
    assert!(next["nextCursor"].is_null(), "{next}");
    let found = p
        .ok(
            json!({"action": "runs", "state": "failed", "from": now - 41 * DAY,
            "to": now - 39 * DAY}),
        )
        .await;
    assert_eq!(ids(&found), ["old"], "{found}");
    let by_trigger = p.ok(json!({"action": "runs", "trigger": "schedule"})).await;
    assert_eq!(ids(&by_trigger), ["old"]);
    let by_vendor = p.ok(json!({"action": "runs", "vendor": "claude"})).await;
    assert_eq!(ids(&by_vendor), ["old"]);
    let by_text = p.ok(json!({"action": "runs", "query": "OL"})).await;
    assert_eq!(ids(&by_text), ["old"]);
    for (args, named) in [
        (json!({"action": "runs", "state": "asleep"}), "asleep"),
        (json!({"action": "runs", "cursor": "nope"}), "cursor"),
        (json!({"action": "runs", "from": "yesterday"}), "from"),
    ] {
        let refused = p.refused(args).await;
        assert!(refused.contains(named), "{refused}");
    }
    // A filter another action does not read is refused there.
    let elsewhere = p.refused(json!({"action": "audit", "cursor": "1:a"})).await;
    assert!(
        elsewhere.contains("cursor is not an argument of audit"),
        "{elsewhere}"
    );
}

/// U6: `run` gives the detail fields (agent revision, runtime, model, trigger
/// and its reference, blocking reason, snapshot, cost with its kind) and pages
/// the log with `afterSeq` and `limit`.
#[tokio::test]
async fn run_gives_the_detail_fields_and_pages_the_log() {
    let p = Project::new().await;
    p.agent("helper").await;
    p.run("waits", "waiting_for_approval", "manual", 5).await;
    p.sql(
        "INSERT INTO orch_run_events (run_id, seq, at, from_state, to_state, message)
         VALUES ('waits', 1, 5, NULL, 'pending', 'trigger: manual'),
                ('waits', 2, 6, 'pending', 'waiting_for_approval', 'the agent requires approval')",
    )
    .await;
    for seq in 1..=5 {
        p.sql(&format!(
            "INSERT INTO orch_run_logs (run_id, seq, at, stream, text) VALUES ('waits', {seq}, {seq}, 'stdout', 'line {seq}')"
        ))
        .await;
    }
    let detail = p
        .ok(json!({"action": "run", "id": "waits", "limit": 2}))
        .await;
    assert_eq!(detail["run"]["agentVersion"], json!(2), "{detail}");
    assert_eq!(detail["run"]["vendor"], json!("claude"));
    assert_eq!(detail["run"]["model"], json!("sonnet"));
    assert_eq!(detail["run"]["triggerKind"], json!("manual"));
    assert_eq!(detail["run"]["triggerRef"], json!("ann"));
    assert_eq!(detail["run"]["costKind"], json!("unknown"));
    assert_eq!(
        detail["blockingReason"],
        json!("the agent requires approval"),
        "{detail}"
    );
    assert!(detail["snapshot"].is_null(), "{detail}");
    assert_eq!(detail["logs"].as_array().unwrap().len(), 2);
    assert_eq!(detail["logsMore"], json!(true), "{detail}");
    let rest = p
        .ok(json!({"action": "run", "id": "waits", "afterSeq": 2, "limit": 10}))
        .await;
    assert_eq!(rest["logs"].as_array().unwrap().len(), 3);
    assert_eq!(rest["logsMore"], json!(false));
    // Without a limit the whole log after afterSeq comes, as before.
    let all = p.ok(json!({"action": "run", "id": "waits"})).await;
    assert_eq!(all["logs"].as_array().unwrap().len(), 5);
}

/// U6, scenario 10: `runReplay` starts a replay of a finished run, with the
/// gate of a run start and an audit row; a run without a snapshot and a
/// client key are refused; `mode` is read by `runReplay` only.
#[tokio::test]
async fn run_replay_starts_a_replay_through_the_gate_and_is_audited() {
    let p = Project::new().await;
    p.agent("helper").await;
    p.run("done", "completed", "manual", 5).await;
    p.sql("UPDATE orch_runs SET snapshot_hash = 'h-1', started_at = 6, ended_at = 7 WHERE id = 'done'")
        .await;
    p.run("never", "cancelled", "manual", 5).await;
    let replay = p.ok(json!({"action": "runReplay", "id": "done"})).await;
    assert_eq!(replay["triggerKind"], json!("replay"), "{replay}");
    assert_eq!(replay["triggerRef"], json!("done"));
    assert_eq!(replay["replayOf"], json!("done"));
    assert_eq!(replay["replayMode"], json!("original"));
    assert!(
        replay["text"].as_str().unwrap().contains("replay"),
        "{replay}"
    );
    let latest = p
        .ok(json!({"action": "runReplay", "id": "done", "mode": "latest"}))
        .await;
    assert_eq!(latest["replayMode"], json!("latest"));
    let audit = p.ok(json!({"action": "audit"})).await;
    let replays: Vec<&Value> = audit["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["action"] == "run.replay" && entry["subject"] == "done")
        .collect();
    assert_eq!(replays.len(), 2, "{audit}");
    assert_eq!(replays[0]["actor"], json!("gary"));
    let refused = p
        .refused(json!({"action": "runReplay", "id": "never"}))
        .await;
    assert!(refused.contains("no snapshot"), "{refused}");
    let mode = p
        .refused(json!({"action": "runReplay", "id": "done", "mode": "sideways"}))
        .await;
    assert!(mode.contains("original or latest"), "{mode}");
    let elsewhere = p
        .refused(json!({"action": "run", "id": "done", "mode": "latest"}))
        .await;
    assert!(
        elsewhere.contains("mode is not an argument of run"),
        "{elsewhere}"
    );
    // A client key may not start runs, so it may not replay one.
    let client = remote_tool(
        p.dir.path(),
        &json!({"action": "runReplay", "id": "done"}),
        &Identity::Client {
            actor: "client-1".into(),
        },
    )
    .await
    .unwrap_err();
    assert!(!client.is_empty());
    // A person's start from MCP is audited as run.start.
    let started = p.ok(json!({"action": "runStart", "id": "helper"})).await;
    let audit = p.ok(json!({"action": "audit"})).await;
    assert!(
        audit["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| { entry["action"] == "run.start" && entry["subject"] == started["id"] }),
        "{audit}"
    );
}

#[test]
fn the_schema_lists_run_replay_and_the_runs_filters() {
    let schema = definition();
    let actions = schema["inputSchema"]["properties"]["action"]["enum"].to_string();
    assert!(actions.contains("\"runReplay\""), "{actions}");
    for argument in ["trigger", "query", "cursor", "mode"] {
        assert!(
            schema["inputSchema"]["properties"].get(argument).is_some(),
            "{argument}"
        );
    }
}

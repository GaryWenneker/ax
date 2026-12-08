//! SPEC-11 slice 11-A on the server: `limits` gives each limit its `kind`,
//! `used` and `remaining`, shows limits that cannot be parsed with their
//! text and error instead of failing, and the cost per agent; `limitsSet`
//! takes `perRunDefaultUsd`; `agents` says unknown cost in words; the agent
//! preview lists the post-hoc cost cap (U2, U4; scenarios 4, 6-8).
#![cfg(feature = "orchestration")]

use ax_mcp::remote::orchestration::tool;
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
        tool(self.dir.path(), &args, "tester").await
    }

    async fn ok(&self, args: Value) -> Value {
        self.call(args.clone())
            .await
            .unwrap_or_else(|error| panic!("{args}: {error}"))
    }

    async fn sql(&self, statement: &str) {
        let statement: &'static str = Box::leak(statement.to_string().into_boxed_str());
        sqlx::raw_sql(statement)
            .execute(self.db.pool())
            .await
            .unwrap_or_else(|error| panic!("{statement}: {error}"));
    }

    async fn agent(&self, body: Value) {
        self.ok(json!({"action": "agentSave", "body": body})).await;
        ax_orchestrator::ensure_schema(self.db.pool())
            .await
            .unwrap();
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

/// The use of the limit under the 11-A `key`; since 11-B the project's
/// limits per UTC day (SPEC-11 U3).
fn usage<'a>(answer: &'a Value, key: &str) -> &'a Value {
    let (period, key) = match key {
        "maxRunsPerDay" => (Some("day"), "maxRuns"),
        "maxCostPerDayUsd" => (Some("day"), "maxCostUsd"),
        other => (None, other),
    };
    answer["usage"]
        .as_array()
        .unwrap_or_else(|| panic!("no usage: {answer}"))
        .iter()
        .find(|entry| entry["key"] == key && period.is_none_or(|period| entry["period"] == period))
        .unwrap_or_else(|| panic!("no usage for {key}: {answer}"))
}

/// Scenario 8 and 7 on the server: each limit has `kind`, `used` and
/// `remaining`, the per-run cap is an `estimate`, `perRunDefaultUsd` is
/// stored, and the cost per agent says unknown in words.
#[tokio::test]
async fn limits_give_kind_used_and_remaining_and_the_cost_per_agent() {
    let p = Project::new().await;
    p.agent(json!({"id": "helper", "name": "helper", "vendor": "claude"}))
        .await;
    p.ok(json!({"action": "limitsSet", "body":
        {"maxRunsPerDay": 4, "maxCostPerDayUsd": 10, "perRunDefaultUsd": 2}}))
        .await;
    let now = ax_orchestrator::runs::now_ms();
    // Two runs that ran and ended without a reported cost, each with its
    // ledger row as a worker leaves it.
    for id in ["r-1", "r-2"] {
        p.sql(&format!(
            "INSERT INTO orch_runs (id, agent_id, state, trigger_kind, reserved_usd, created_at,
                                    started_at)
             VALUES ('{id}', 'helper', 'completed', 'manual', 2.0, {now}, {now});
             INSERT INTO orch_budget_ledger (run_id, attempt, reserved_usd, reported_usd, kind, at)
             VALUES ('{id}', 1, 2.0, NULL, 'unknown', {now})"
        ))
        .await;
    }
    let limits = p.ok(json!({"action": "limits"})).await;
    assert_eq!(limits["source"], "settings", "{limits}");
    assert_eq!(limits["limits"][0]["scope"], "project", "{limits}");
    assert_eq!(
        limits["limits"][0]["perRunDefaultUsd"],
        json!(2.0),
        "{limits}"
    );
    assert_eq!(limits["limits"][0]["maxRuns"], json!(4), "{limits}");
    let runs = usage(&limits, "maxRunsPerDay");
    assert_eq!(runs["kind"], "hard", "{runs}");
    assert_eq!(runs["used"], json!(2.0), "{runs}");
    assert_eq!(runs["remaining"], json!(2.0), "{runs}");
    let day = usage(&limits, "maxCostPerDayUsd");
    assert_eq!(day["kind"], "hard", "{day}");
    assert_eq!(day["used"], json!(4.0), "{day}");
    assert_eq!(day["remaining"], json!(6.0), "{day}");
    assert_eq!(usage(&limits, "budget.maxCostUsd")["kind"], "estimate");
    let helper = &limits["agents"][0];
    assert_eq!(helper["id"], "helper", "{limits}");
    assert_eq!(helper["cost"], "unknown (2 runs)", "{limits}");
    assert_eq!(helper["runsWithUnknownCost"], json!(2), "{limits}");
    let text = limits["text"].as_str().unwrap_or_default();
    assert!(text.contains("unknown (2 runs)"), "{limits}");

    let agents = p.ok(json!({"action": "agents"})).await;
    let row = agents["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == "helper")
        .unwrap();
    assert_eq!(row["runsWithUnknownCost"], json!(2), "{row}");
    assert_eq!(row["cost"], "unknown (2 runs)", "{row}");
}

/// Scenario 4 on the server: limits that cannot be parsed are shown with
/// their text and the parse error, not as a failed read, and a new set
/// still works.
#[tokio::test]
async fn unreadable_limits_are_shown_with_their_text_and_a_set_still_works() {
    let p = Project::new().await;
    p.agent(json!({"id": "helper", "name": "helper", "vendor": "claude"}))
        .await;
    p.sql(
        "INSERT OR REPLACE INTO orch_flags (key, value, updated_at)
         VALUES ('period_limits', 'not json', 1)",
    )
    .await;
    let limits = p.ok(json!({"action": "limits"})).await;
    assert_eq!(limits["source"], "unreadable", "{limits}");
    assert_eq!(limits["raw"], "not json", "{limits}");
    assert!(limits["error"].is_string(), "{limits}");
    assert!(
        limits["text"].as_str().unwrap().contains("cannot be read"),
        "{limits}"
    );
    p.ok(json!({"action": "limitsSet", "body": {}})).await;
    let limits = p.ok(json!({"action": "limits"})).await;
    assert_eq!(limits["source"], "none", "{limits}");
    assert_eq!(limits["error"], Value::Null, "{limits}");
}

/// Scenario 6 on the server: an agent with `maxCostUsd` shows the cap as
/// `cost cap (post-hoc)` in the preview.
#[tokio::test]
async fn the_preview_lists_the_cost_cap_as_post_hoc() {
    let p = Project::new().await;
    p.agent(json!({"id": "capped", "name": "capped", "vendor": "claude",
        "budget": {"maxCostUsd": 2.5}}))
        .await;
    p.agent(json!({"id": "open", "name": "open", "vendor": "claude"}))
        .await;
    let shown = p
        .ok(json!({"action": "agentPreview", "id": "capped"}))
        .await;
    let listed = shown["unenforced"].as_array().unwrap();
    assert!(
        listed.contains(&json!("cost cap (post-hoc)")),
        "{}",
        shown["unenforced"]
    );
    assert_eq!(shown["cost"]["cap"], "post-hoc", "{}", shown["cost"]);
    let open = p.ok(json!({"action": "agentPreview", "id": "open"})).await;
    assert!(
        !open["unenforced"]
            .as_array()
            .unwrap()
            .contains(&json!("cost cap (post-hoc)")),
        "{}",
        open["unenforced"]
    );
    assert_eq!(open["cost"]["cap"], Value::Null, "{}", open["cost"]);
}

/// AOO-11-07, the fix batch: MCP `agents` gives the cost per agent from the
/// same source as `limits.agents` (and so `ax run budget` and the admin's
/// Budgets page): the budget ledger over every attempt of every run. A run
/// with three attempts counts all three, and a run older than the newest
/// 500 runs still counts.
#[tokio::test]
async fn agents_cost_is_the_ledger_over_every_attempt_as_in_limits() {
    let p = Project::new().await;
    p.agent(json!({"id": "helper", "name": "helper", "vendor": "claude"}))
        .await;
    p.agent(json!({"id": "busy", "name": "busy", "vendor": "claude"}))
        .await;
    let now = ax_orchestrator::runs::now_ms();
    // helper: an old run of three attempts, each with its reported cost; the
    // run row keeps the cost of its latest attempt only.
    p.sql(&format!(
        "INSERT INTO orch_runs (id, agent_id, state, trigger_kind, attempt, cost_usd,
                                created_at, started_at, ended_at)
         VALUES ('old', 'helper', 'completed', 'manual', 3, 1.25, {old}, {old}, {old});
         INSERT INTO orch_budget_ledger (run_id, attempt, reserved_usd, reported_usd, kind, at)
         VALUES ('old', 1, NULL, 1.0, 'reported', {old}),
                ('old', 2, NULL, 2.0, 'reported', {old}),
                ('old', 3, NULL, 1.25, 'reported', {old});
         INSERT INTO orch_runs (id, agent_id, state, trigger_kind, attempt, cost_usd,
                                created_at, started_at, ended_at)
         VALUES ('recent', 'helper', 'completed', 'manual', 2, 0.5, {now}, {now}, {now});
         INSERT INTO orch_budget_ledger (run_id, attempt, reserved_usd, reported_usd, kind, at)
         VALUES ('recent', 1, NULL, 0.75, 'reported', {now}),
                ('recent', 2, NULL, 0.5, 'reported', {now});",
        old = now - 3_600_000,
    ))
    .await;
    // 500 newer runs of another agent push the old run out of the newest 500.
    p.sql(&format!(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 500)
         INSERT INTO orch_runs (id, agent_id, state, trigger_kind, attempt, cost_usd,
                                created_at, started_at, ended_at)
         SELECT 'busy-' || i, 'busy', 'completed', 'manual', 1, 0.01,
                {now} - 1000 + i, {now} - 1000 + i, {now} - 1000 + i FROM n;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 500)
         INSERT INTO orch_budget_ledger (run_id, attempt, reserved_usd, reported_usd, kind, at)
         SELECT 'busy-' || i, 1, NULL, 0.01, 'reported', {now} FROM n;"
    ))
    .await;
    let limits = p.ok(json!({"action": "limits"})).await;
    let ledger = |id: &str| {
        limits["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == id)
            .cloned()
            .unwrap_or_else(|| panic!("no {id} in {limits}"))
    };
    let agents = p.ok(json!({"action": "agents"})).await;
    let row = |id: &str| {
        agents["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == id)
            .cloned()
            .unwrap_or_else(|| panic!("no {id} in {agents}"))
    };
    // Every attempt: 1.00 + 2.00 + 1.25 + 0.75 + 0.50.
    assert_eq!(ledger("helper")["cost"], "$5.50", "{limits}");
    for id in ["helper", "busy"] {
        let (from_agents, from_limits) = (row(id), ledger(id));
        for key in ["knownCostUsd", "runsWithUnknownCost", "cost"] {
            assert_eq!(
                from_agents[key], from_limits[key],
                "{id} {key}: agents {from_agents} limits {from_limits}"
            );
        }
    }
}

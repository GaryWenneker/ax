//! SPEC-11 slice 11-B on the server (U3, Q11-5): `limitsSet` takes and
//! `limits` returns scoped limits (scope, target, period) in 11-A's report
//! shape; the limits of before 11-B are migrated once; with the module off
//! the budget section reads no orchestrator database (master N1).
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
        ax_orchestrator::ensure_schema(db.pool()).await.unwrap();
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

    fn ax_json(&self) -> Value {
        std::fs::read_to_string(self.dir.path().join("ax.json"))
            .map(|text| serde_json::from_str(&text).unwrap())
            .unwrap_or(Value::Null)
    }
}

/// The machine store lives in a temporary ax home, and the module is on for it.
fn isolate() -> std::path::PathBuf {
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
    home.path().to_path_buf()
}

fn usage<'a>(answer: &'a Value, scope: &str, period: &str, key: &str) -> &'a Value {
    answer["usage"]
        .as_array()
        .unwrap_or_else(|| panic!("no usage: {answer}"))
        .iter()
        .find(|entry| entry["scope"] == scope && entry["period"] == period && entry["key"] == key)
        .unwrap_or_else(|| panic!("no {scope}/{period}/{key}: {answer}"))
}

/// Scenario 5 on the server: an agent limit per week is stored in the
/// project's ax.json, listed with its scope, target, period, kind, used and
/// remaining, changed and removed.
#[tokio::test]
async fn limits_set_takes_and_limits_returns_scoped_limits() {
    let p = Project::new().await;
    let limit = json!({"action": "limitsSet", "body": {"scope": "agent", "target": "helper",
        "period": "week", "maxCostUsd": 5, "perRunDefaultUsd": 1}});
    // A limit names a stored agent.
    let unknown = p.call(limit.clone()).await.unwrap_err();
    assert!(unknown.contains("agent helper was not found"), "{unknown}");
    p.ok(json!({"action": "agentSave", "create": true,
        "body": {"id": "helper", "name": "helper", "vendor": "claude"}}))
        .await;
    let set = p.ok(limit).await;
    assert_eq!(set["limits"][0]["scope"], "agent", "{set}");
    assert_eq!(
        p.ax_json()["budget"]["orchestrationLimits"],
        json!([{"scope": "agent", "target": "helper", "period": "week", "maxCostUsd": 5.0,
                "perRunDefaultUsd": 1.0}])
    );
    let now = ax_orchestrator::runs::now_ms();
    p.sql(&format!(
        "INSERT INTO orch_runs (id, agent_id, vendor, state, trigger_kind, created_at, started_at)
         VALUES ('r-1', 'helper', 'claude', 'completed', 'manual', {now}, {now}),
                ('r-2', 'other', 'claude', 'completed', 'manual', {now}, {now});
         INSERT INTO orch_budget_ledger (run_id, attempt, reserved_usd, reported_usd, kind, at)
         VALUES ('r-1', 1, 1.0, 3.0, 'reported', {now}),
                ('r-2', 1, 1.0, 4.0, 'reported', {now})"
    ))
    .await;
    let limits = p.ok(json!({"action": "limits"})).await;
    let week = usage(&limits, "agent", "week", "maxCostUsd");
    assert_eq!(week["target"], "helper", "{week}");
    assert_eq!(week["kind"], "hard");
    assert_eq!(week["used"], json!(3.0), "only helper's runs: {week}");
    assert_eq!(week["remaining"], json!(2.0));
    assert!(
        week["periodStart"].is_i64() && week["periodEnd"].is_i64(),
        "{week}"
    );
    let text = limits["text"].as_str().unwrap();
    assert!(text.contains("agent helper: cost per ISO week"), "{text}");
    // Changed in place.
    p.ok(
        json!({"action": "limitsSet", "body": {"scope": "agent", "target": "helper",
        "period": "week", "maxCostUsd": 8}}),
    )
    .await;
    let limits = p.ok(json!({"action": "limits"})).await;
    assert_eq!(limits["limits"].as_array().unwrap().len(), 1, "{limits}");
    assert_eq!(
        usage(&limits, "agent", "week", "maxCostUsd")["remaining"],
        json!(5.0)
    );
    // Refusals in the server's words.
    let bad = p
        .call(
            json!({"action": "limitsSet", "body": {"scope": "team", "period": "day",
            "maxRuns": 1}}),
        )
        .await
        .unwrap_err();
    assert!(bad.contains("unknown scope"), "{bad}");
    let bad = p
        .call(
            json!({"action": "limitsSet", "body": {"scope": "agent", "period": "day",
            "maxRuns": 1}}),
        )
        .await
        .unwrap_err();
    assert!(bad.contains("names its target"), "{bad}");
    let bad = p
        .call(
            json!({"action": "limitsSet", "body": {"scope": "installation",
            "target": "x", "period": "day", "maxRuns": 1}}),
        )
        .await
        .unwrap_err();
    assert!(bad.contains("has no target"), "{bad}");
    // Removed.
    p.ok(
        json!({"action": "limitsSet", "body": {"scope": "agent", "target": "helper",
        "period": "week", "remove": true}}),
    )
    .await;
    let limits = p.ok(json!({"action": "limits"})).await;
    assert_eq!(limits["source"], "none", "{limits}");
    let missing = p
        .call(
            json!({"action": "limitsSet", "body": {"scope": "agent", "target": "helper",
            "period": "week", "remove": true}}),
        )
        .await
        .unwrap_err();
    assert!(missing.contains("no agent limit per week"), "{missing}");
}

/// A body without a scope is the project's limits in 11-A's terms: it
/// replaces the project's limits, the 30 days are a calendar month.
#[tokio::test]
async fn a_body_without_a_scope_sets_the_project_limits() {
    let p = Project::new().await;
    p.ok(json!({"action": "limitsSet", "body": {"maxRunsPerDay": 4,
        "maxCostPer30DaysUsd": 50, "perRunDefaultUsd": 2}}))
        .await;
    assert_eq!(
        p.ax_json()["budget"]["orchestrationLimits"],
        json!([
            {"scope": "project", "period": "day", "maxRuns": 4, "perRunDefaultUsd": 2.0},
            {"scope": "project", "period": "month", "maxCostUsd": 50.0, "perRunDefaultUsd": 2.0}
        ])
    );
    p.ok(json!({"action": "limitsSet", "body": {"maxCostPerDayUsd": 9}}))
        .await;
    assert_eq!(
        p.ax_json()["budget"]["orchestrationLimits"],
        json!([{"scope": "project", "period": "day", "maxCostUsd": 9.0}]),
        "replaced, as 11-A's limitsSet replaced"
    );
    p.ok(json!({"action": "limitsSet", "body": {}})).await;
    let limits = p.ok(json!({"action": "limits"})).await;
    assert_eq!(limits["source"], "none", "{limits}");
}

/// Q11-5 on the server: `limits` moves the old project limits into ax.json
/// once; the old key is kept.
#[tokio::test]
async fn limits_migrate_the_old_project_limits_once() {
    let p = Project::new().await;
    p.sql(
        "INSERT INTO orch_flags (key, value, updated_at)
         VALUES ('period_limits', '{\"maxCostPerDayUsd\": 7, \"maxCostPer30DaysUsd\": 70}', 1)",
    )
    .await;
    let limits = p.ok(json!({"action": "limits"})).await;
    assert_eq!(limits["limits"][0]["source"], "ax.json", "{limits}");
    assert_eq!(
        p.ax_json()["budget"]["orchestrationLimits"],
        json!([
            {"scope": "project", "period": "day", "maxCostUsd": 7.0},
            {"scope": "project", "period": "month", "maxCostUsd": 70.0}
        ])
    );
    let again = p.ok(json!({"action": "limits"})).await;
    assert_eq!(again["limits"], limits["limits"]);
    let old: Option<String> =
        sqlx::query_scalar("SELECT value FROM orch_flags WHERE key = 'period_limits'")
            .fetch_optional(p.db.pool())
            .await
            .unwrap();
    assert!(old.is_some(), "the old key is left readable");
}

/// Master N1: with the module off, the budget section of `ax budget` and
/// `ax_budget` lists the limits from the settings and opens no orchestrator
/// database. The project's database here is not a database at all: reading
/// it would fail, as it does once the module is on.
#[tokio::test]
async fn with_the_module_off_the_budget_section_opens_no_orchestrator_database() {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
    std::fs::write(dir.path().join(".ax").join("ax.db"), "not a database").unwrap();
    let limits = json!([{"scope": "agent", "target": "helper", "period": "week",
        "maxCostUsd": 5}]);
    std::fs::write(
        dir.path().join("ax.json"),
        json!({"orchestration": {"enabled": false},
               "budget": {"orchestrationLimits": limits}})
        .to_string(),
    )
    .unwrap();
    let off = ax_mcp::orchestration_host::budget_section(dir.path()).await;
    assert_eq!(off["module"], "off", "{off}");
    assert_eq!(off["limits"][0]["target"], "helper", "{off}");
    assert_eq!(off["usage"], Value::Null);
    assert!(off.get("error").is_none(), "{off}");
    let text = off["text"].as_str().unwrap();
    assert!(text.contains("agent helper, per week: $5.00"), "{text}");
    assert!(text.contains("not read"), "{text}");
    assert_eq!(
        std::fs::read_to_string(dir.path().join(".ax").join("ax.db")).unwrap(),
        "not a database"
    );
    // Module on for the project: now the database is read, and its failure
    // is said, not shown as no limits.
    std::fs::write(
        dir.path().join("ax.json"),
        json!({"budget": {"orchestrationLimits": limits}}).to_string(),
    )
    .unwrap();
    let on = ax_mcp::orchestration_host::budget_section(dir.path()).await;
    assert_eq!(on["module"], "on", "{on}");
    assert!(on["error"].is_string(), "{on}");
    assert_eq!(on["limits"][0]["target"], "helper", "{on}");
}

//! SPEC-11 U10, scenario 13 (AOO-11-11): an upgrade from 2026.3.0. A
//! project store and an ax home as the first released build left them, with
//! project and global agents, a project override of a global agent, a
//! schedule, runs in several states with their events and logs, audit rows,
//! the old period limits and the machine settings, are opened by this build.
//!
//! Checked, in order:
//! - the module stays off until it is switched on, and nothing touches the
//!   orchestration tables while it is off;
//! - the schema is brought to the current step and every row is kept; the
//!   budget ledger gets one row per run that reserved or ran;
//! - the PLAN-04 migration report (`ax agent migrate`) names every stored
//!   agent and override with its outcome, and a second run changes nothing;
//! - the old limits move into the budget settings once, the other settings
//!   stay;
//! - a second open is idempotent, and a store whose recorded steps and an
//!   index were lost is repaired without duplicating ledger rows.
//!
//! With `AX_UPGRADE_DB_OUT=<file>` the upgraded project store is copied
//! there, for the check with the previous binary (EVIDENCE-11, 11-E).
//!
//! This binary holds one test: it sets `AX_HOME_DIR` for the process.
#![cfg(feature = "orchestration")]

use ax_mcp::orchestration_host::policy_definitions;
use ax_orchestrator::settings::{ConfigFiles, ModuleSource};
use ax_orchestrator::{
    canonical_json, content_hash, ensure_schema, health, recheck_schema, runs, schedule,
    schema_version, AgentDefinition, Registry, SCHEMA_VERSION,
};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::path::Path;

const FIRST_RELEASE: &str =
    include_str!("../../ax-orchestrator/tests/fixtures/orch_schema_2026_3_0.sql");

async fn script(pool: &SqlitePool, text: &str) {
    for statement in text.split(';').filter(|s| !s.trim().is_empty()) {
        sqlx::query(sqlx::AssertSqlSafe(statement.to_string()))
            .execute(pool)
            .await
            .unwrap_or_else(|error| panic!("{statement}: {error}"));
    }
}

async fn count(pool: &SqlitePool, sql: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_string()))
        .fetch_one(pool)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
}

async fn orch_tables(pool: &SqlitePool) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name LIKE 'orch_%' ORDER BY name",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

/// Every column of every orchestration table, as `table.column`.
async fn orch_columns(pool: &SqlitePool) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT m.name || '.' || c.name FROM sqlite_master AS m, pragma_table_info(m.name) AS c
         WHERE m.type = 'table' AND m.name LIKE 'orch_%' ORDER BY m.name, c.cid",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

/// One stored agent as the 2026.3.0 registry wrote it: the agent row and
/// one revision per body.
async fn stored_agent(
    pool: &SqlitePool,
    id: &str,
    bodies: &[Value],
    enabled: bool,
    archived: bool,
) {
    let versions = bodies.len() as i64;
    sqlx::query(
        "INSERT INTO orch_agents (id, kind, parent, current_version, enabled, archived_at,
                                 created_at, updated_at)
         VALUES (?1, 'agent', NULL, ?2, ?3, ?4, 1000, 2000)",
    )
    .bind(id)
    .bind(versions)
    .bind(enabled)
    .bind(archived.then_some(3000_i64))
    .execute(pool)
    .await
    .unwrap();
    for (n, body) in bodies.iter().enumerate() {
        let definition: AgentDefinition = serde_json::from_value(body.clone()).unwrap();
        let text = canonical_json(&definition).unwrap();
        sqlx::query(
            "INSERT INTO orch_agent_revisions
                 (agent_id, version, body, content_hash, based_on, source, actor, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 'cli', 'person', ?6)",
        )
        .bind(id)
        .bind(n as i64 + 1)
        .bind(&text)
        .bind(content_hash(&text))
        .bind((n > 0).then_some(n as i64))
        .bind(1000 + n as i64)
        .execute(pool)
        .await
        .unwrap();
    }
}

/// The project store of 2026.3.0: agents, an override, a schedule, runs with
/// events and logs, audit rows, the period limits and the kill switch flag.
async fn old_project(pool: &SqlitePool) {
    script(pool, FIRST_RELEASE).await;
    stored_agent(
        pool,
        "reviewer",
        &[
            json!({"id": "reviewer", "name": "Reviewer", "vendor": "mock", "instructions": "v1"}),
            json!({"id": "reviewer", "name": "Reviewer", "vendor": "mock", "instructions": "v2"}),
        ],
        true,
        false,
    )
    .await;
    stored_agent(
        pool,
        "retired",
        &[json!({"id": "retired", "name": "Retired", "vendor": "mock"})],
        false,
        true,
    )
    .await;
    let patch = json!({"permissions": {"filesystem": "read"}}).to_string();
    sqlx::query(
        "INSERT INTO orch_agent_overrides (agent_id, version, body, content_hash, actor, created_at)
         VALUES ('g-helper', 1, ?1, ?2, 'person', 1500)",
    )
    .bind(&patch)
    .bind(content_hash(&patch))
    .execute(pool)
    .await
    .unwrap();
    let nightly: schedule::Schedule = serde_json::from_value(json!({
        "id": "nightly", "agent": "reviewer",
        "trigger": {"kind": "cron", "expression": "0 3 * * *"}, "timezone": "UTC"}))
    .unwrap();
    let body = serde_json::to_string(&nightly).unwrap();
    sqlx::query(
        "INSERT INTO orch_schedules (id, body, version, enabled, next_run_at, last_run_at,
                                    created_at, updated_at)
         VALUES ('nightly', ?1, 1, 1, 4102455600000, 50, 10, 10)",
    )
    .bind(&body)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO orch_schedule_revisions (schedule_id, version, body, actor, created_at)
         VALUES ('nightly', 1, ?1, 'person', 10)",
    )
    .bind(&body)
    .execute(pool)
    .await
    .unwrap();
    script(
        pool,
        "INSERT INTO orch_runs (id, agent_id, agent_version, vendor, state, trigger_kind,
                                trigger_ref, schedule_id, attempt, reserved_usd, cost_usd,
                                cost_kind, output, created_at, started_at, ended_at)
             VALUES ('r-done', 'reviewer', 2, 'mock', 'completed', 'schedule', 'nightly@50',
                     'nightly', 2, 4.0, 1.5, 'reported', 'all done', 50, 51, 60);
         INSERT INTO orch_runs (id, agent_id, agent_version, vendor, state, trigger_kind,
                                reserved_usd, error, created_at, started_at, ended_at)
             VALUES ('r-lost', 'reviewer', 2, 'mock', 'failed', 'manual', 3.0, 'exit 1',
                     70, 71, 80);
         INSERT INTO orch_runs (id, agent_id, agent_version, vendor, state, trigger_kind,
                                reserved_usd, created_at)
             VALUES ('r-next', 'reviewer', 2, 'mock', 'queued', 'manual', 2.0, 90);
         INSERT INTO orch_runs (id, agent_id, agent_version, vendor, state, trigger_kind,
                                reserved_usd, created_at)
             VALUES ('r-wait', 'reviewer', 2, 'mock', 'waiting_for_approval', 'manual', 2.0, 95);
         INSERT INTO orch_run_events (run_id, seq, at, from_state, to_state, message)
             VALUES ('r-done', 1, 51, 'queued', 'running', 'started');
         INSERT INTO orch_run_events (run_id, seq, at, from_state, to_state, message)
             VALUES ('r-done', 2, 60, 'running', 'completed', 'completed');
         INSERT INTO orch_run_events (run_id, seq, at, from_state, to_state, message)
             VALUES ('r-lost', 1, 80, 'running', 'failed', 'exit 1');
         INSERT INTO orch_run_logs (run_id, seq, at, stream, text)
             VALUES ('r-done', 1, 55, 'stdout', 'line one');
         INSERT INTO orch_run_logs (run_id, seq, at, stream, text)
             VALUES ('r-done', 2, 56, 'stdout', 'line two');
         INSERT INTO orch_audit (at, actor, action, subject, detail)
             VALUES (5, 'person', 'agent.enable', 'reviewer', '{}');
         INSERT INTO orch_audit (at, actor, action, subject, detail)
             VALUES (6, 'person', 'budget.set', 'project', '{}');
         INSERT INTO orch_audit (at, actor, action, subject, detail)
             VALUES (7, 'person', 'schedule.save', 'nightly', '{}');
         INSERT INTO orch_flags (key, value, updated_at)
             VALUES ('period_limits',
                     '{\"maxRunsPerDay\":10,\"maxCostPerDayUsd\":5,\"maxCostPer30DaysUsd\":40}', 6);
         INSERT INTO orch_flags (key, value, updated_at) VALUES ('kill_switch', 'off', 6);
         INSERT INTO orch_events (id, type, source, at, correlation_id, payload, processed_at)
             VALUES ('e1', 'run.completed', 'orchestrator', 60, 'c1', '{}', 61)",
    )
    .await;
}

/// The machine store of 2026.3.0 with two global agents.
async fn old_global(pool: &SqlitePool) {
    script(pool, FIRST_RELEASE).await;
    stored_agent(
        pool,
        "g-helper",
        &[json!({"id": "g-helper", "name": "Helper", "vendor": "mock",
                 "permissions": {"filesystem": "write"}})],
        true,
        false,
    )
    .await;
    stored_agent(
        pool,
        "g-writer",
        &[json!({"id": "g-writer", "name": "Writer", "vendor": "mock"})],
        true,
        false,
    )
    .await;
}

/// A budget ledger row: run, attempt, reserved, reported, kind.
type LedgerRow = (String, i64, Option<f64>, Option<f64>, String);

/// The rows a 2026.3.0 store holds per table, and that an upgrade keeps.
const KEPT: [(&str, i64); 10] = [
    ("orch_agents", 2),
    ("orch_agent_revisions", 3),
    ("orch_agent_overrides", 1),
    ("orch_schedules", 1),
    ("orch_schedule_revisions", 1),
    ("orch_runs", 4),
    ("orch_run_events", 3),
    ("orch_run_logs", 2),
    ("orch_audit", 3),
    ("orch_events", 1),
];

async fn assert_kept(pool: &SqlitePool, at: &str) {
    for (table, rows) in KEPT {
        let have = count(pool, &format!("SELECT COUNT(*) FROM {table}")).await;
        if table == "orch_audit" {
            // The upgrade itself may add audit rows (the limits move); the
            // old ones stay.
            let old = count(pool, "SELECT COUNT(*) FROM orch_audit WHERE at <= 7").await;
            assert_eq!(old, rows, "{at}: the old audit rows are kept");
            continue;
        }
        assert_eq!(have, rows, "{at}: {table}");
    }
}

fn write(path: &Path, value: &Value) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, serde_json::to_string_pretty(value).unwrap()).unwrap();
}

fn read(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[tokio::test]
async fn an_upgrade_from_2026_3_0_keeps_every_row_and_setting_and_leaves_the_module_off() {
    let home = tempfile::tempdir().unwrap();
    std::env::set_var("AX_HOME_DIR", home.path());
    // Its own machine stores: a caller's overrides (the release-gate script
    // points every test at one shared global database) must not leak in.
    std::env::remove_var("AX_GLOBAL_DB");
    std::env::remove_var("AX_USAGE_DB");
    let root_dir = tempfile::tempdir().unwrap();
    let root = root_dir.path();
    std::fs::create_dir_all(root.join(".ax")).unwrap();
    let machine_config = home.path().join(".ax").join("config.json");
    // The machine settings as 2026.3.0 wrote them: the module never switched
    // on, a default cost bound and the old monthly limit, beside other keys.
    write(
        &machine_config,
        &json!({"orchestration": {"defaultMaxCostUsd": 1.5, "monthlyLimitUsd": 50.0},
                "telemetry": {"enabled": false}}),
    );
    write(&root.join("ax.json"), &json!({"name": "upgraded"}));
    let db = ax_db::Database::open(&root.join(".ax").join("ax.db"))
        .await
        .unwrap();
    let pool = db.pool().clone();
    old_project(&pool).await;
    let global = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
        .await
        .unwrap();
    old_global(&global).await;
    let tables_before = orch_tables(&pool).await;

    // 1. This build starts with the module off: nothing reads or changes the
    //    orchestration tables.
    let files = ConfigFiles::new(Some(home.path()), Some(root));
    let module = files.status();
    assert!(!module.enabled, "the module stays off: {module:?}");
    let off = health::read(root, &module, Some(&pool)).await.unwrap();
    assert!(!off.ready && off.database.is_none() && off.runs.is_none());
    let registry = Registry::new(global.clone(), Some(pool.clone()))
        .with_module(files.clone().shared())
        .with_definitions(policy_definitions(&pool, root));
    let refused = runs::create_run(
        &registry,
        runs::NewRun {
            agent_id: "reviewer".into(),
            trigger_kind: "manual".into(),
            ..runs::NewRun::default()
        },
    )
    .await
    .expect_err("no run while the module is off");
    assert!(
        matches!(refused, ax_orchestrator::Error::Disabled(_)),
        "{refused}"
    );
    assert_eq!(orch_tables(&pool).await, tables_before, "no table added");
    let recorded: i64 = count(
        &pool,
        "SELECT COUNT(*) FROM sqlite_master WHERE name = 'orch_schema_version'",
    )
    .await;
    assert_eq!(recorded, 0, "no schema step recorded while off");
    assert_kept(&pool, "while off").await;

    // 1b. (review 12 RD-1) The reads of the interfaces while off: the runs,
    //     the schedules, the overview (with the service lease holder), the
    //     workers, the agents and health. Each answers what is stored, never
    //     an error and never "nothing stored", and none creates a table,
    //     adds a column or records a schema step, in the project store or in
    //     the machine store (AOO-02-04).
    let global_tables_before = orch_tables(&global).await;
    let columns_before = orch_columns(&pool).await;
    let global_columns_before = orch_columns(&global).await;
    for action in [
        "runs",
        "schedules",
        "overview",
        "workers",
        "agents",
        "health",
    ] {
        let answer =
            ax_mcp::remote::orchestration::tool(root, &json!({ "action": action }), "person").await;
        let value = answer.unwrap_or_else(|error| panic!("{action} while off: {error}"));
        let text = value.to_string();
        assert!(
            value.get("empty").is_none(),
            "{action}: stored data is not shown as nothing stored: {text}"
        );
        match action {
            "runs" => {
                for id in ["r-done", "r-lost", "r-next", "r-wait"] {
                    assert!(text.contains(id), "{action}: {id} in {text}");
                }
            }
            "schedules" => assert!(text.contains("nightly"), "{action}: {text}"),
            "agents" => {
                for id in ["g-helper", "g-writer"] {
                    assert!(text.contains(id), "{action}: {id} in {text}");
                }
            }
            _ => {}
        }
        assert_eq!(
            orch_tables(&pool).await,
            tables_before,
            "{action}: no table added to the project store while off"
        );
        assert_eq!(
            orch_tables(&global).await,
            global_tables_before,
            "{action}: no table added to the machine store while off"
        );
        assert_eq!(
            orch_columns(&pool).await,
            columns_before,
            "{action}: no column added"
        );
        assert_eq!(
            orch_columns(&global).await,
            global_columns_before,
            "{action}: no column added to the machine store"
        );
        for store in [&pool, &global] {
            assert_eq!(
                count(
                    store,
                    "SELECT COUNT(*) FROM sqlite_master WHERE name = 'orch_schema_version'"
                )
                .await,
                0,
                "{action}: no schema step recorded while off"
            );
        }
    }
    // The service functions themselves, on the view the interfaces read an
    // older store through while the module is off.
    let view = ax_orchestrator::stored_view(&pool).await.unwrap();
    let listed = runs::list_runs(&view, None, None, 10).await.unwrap();
    assert_eq!(listed.len(), 4, "{listed:?}");
    let schedules = schedule::list(&view).await.unwrap();
    assert_eq!(schedules.len(), 1, "{schedules:?}");
    ax_orchestrator::service::lease_holder(&view).await.unwrap();
    // A change through the view fails; it is never kept in the copy alone.
    let changed = sqlx::query("DELETE FROM orch_runs").execute(&view).await;
    assert!(changed.is_err(), "{changed:?}");
    view.close().await;
    assert_eq!(orch_tables(&pool).await, tables_before, "no table added");
    assert_eq!(orch_columns(&pool).await, columns_before, "no column added");
    assert_kept(&pool, "after the reads while off").await;

    // 2. The person switches the module on.
    let mut machine = read(&machine_config);
    machine["orchestration"]["enabled"] = json!(true);
    write(&machine_config, &machine);
    assert!(files.status().enabled);

    // 3. The schema is brought forward; every row stays.
    ensure_schema(&pool).await.unwrap();
    ensure_schema(&global).await.unwrap();
    assert_eq!(schema_version(&pool).await.unwrap(), SCHEMA_VERSION);
    assert_eq!(schema_version(&global).await.unwrap(), SCHEMA_VERSION);
    assert_kept(&pool, "after the schema steps").await;
    let ledger: Vec<LedgerRow> = sqlx::query_as(
        "SELECT run_id, attempt, reserved_usd, reported_usd, kind FROM orch_budget_ledger
         ORDER BY run_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        ledger,
        [
            ("r-done".into(), 2, Some(4.0), Some(1.5), "reported".into()),
            ("r-lost".into(), 1, Some(3.0), None, "unknown".into()),
            ("r-next".into(), 1, Some(2.0), None, "reserved".into()),
        ]
    );
    for (id, state) in [
        ("r-done", runs::RunState::Completed),
        ("r-lost", runs::RunState::Failed),
        ("r-next", runs::RunState::Queued),
        ("r-wait", runs::RunState::WaitingForApproval),
    ] {
        let run = runs::get_run(&pool, id).await.unwrap();
        assert_eq!(run.state, state, "{id}");
    }
    let done = runs::get_run(&pool, "r-done").await.unwrap();
    assert_eq!(done.output.as_deref(), Some("all done"));
    assert_eq!(done.cost_usd, Some(1.5));
    let logs = runs::logs(&pool, "r-done", 0).await.unwrap();
    assert_eq!(logs.len(), 2);
    let kept = schedule::get(&pool, "nightly").await.unwrap();
    assert!(kept.enabled);
    assert_eq!(kept.next_run_at, Some(4_102_455_600_000));
    assert_eq!(kept.schedule.agent, "reviewer");

    // 4. The migration report: every stored project agent and the override,
    //    then the run, then a second run that changes nothing. The global
    //    agents stay global.
    let dry = ax_mcp::agent_migration::migrate(&registry, &pool, root, true)
        .await
        .unwrap();
    let mut items: Vec<(String, String, String, i64)> = dry
        .items
        .iter()
        .map(|i| {
            (
                i.agent.clone(),
                i.kind.clone(),
                i.outcome.clone(),
                i.version,
            )
        })
        .collect();
    items.sort();
    assert_eq!(
        items,
        [
            ("g-helper".into(), "override".into(), "imported".into(), 1),
            ("retired".into(), "agent".into(), "imported".into(), 1),
            ("reviewer".into(), "agent".into(), "imported".into(), 2),
        ],
        "{dry:?}"
    );
    assert!(dry.backup.is_none());
    let report = ax_mcp::agent_migration::migrate(&registry, &pool, root, false)
        .await
        .unwrap();
    assert!(report.backup.is_some(), "{report:?}");
    let reviewer = registry.get("reviewer").await.unwrap();
    assert_eq!(
        (reviewer.source.as_str(), reviewer.version, reviewer.enabled),
        ("policy", 2, true)
    );
    assert!(!registry.get("retired").await.unwrap().enabled);
    let writer = registry.get("g-writer").await.unwrap();
    assert_eq!(writer.scope, ax_orchestrator::Scope::Global, "{writer:?}");
    assert!(writer.enabled, "{writer:?}");
    let helper = registry.resolve("g-helper", None).await.unwrap();
    assert_eq!(
        helper.merged.permissions.filesystem,
        ax_orchestrator::Filesystem::Read,
        "the project override still applies"
    );
    let again = ax_mcp::agent_migration::migrate(&registry, &pool, root, false)
        .await
        .unwrap();
    assert!(again.backup.is_none());
    assert!(
        again.items.iter().all(|i| i.outcome == "merged"),
        "{again:?}"
    );
    assert!(registry
        .usages("reviewer")
        .await
        .unwrap()
        .contains(&"schedule nightly".to_string()));

    // 5. The limits move into the budget settings once; other settings stay.
    let moved = runs::migrate_period_limits(&pool, &files).await.unwrap();
    assert_eq!(moved.machine_monthly_usd, Some(50.0));
    let mut periods: Vec<String> = moved
        .project
        .iter()
        .map(|l| format!("{}:{}", l.scope.as_str(), l.period.as_str()))
        .collect();
    periods.sort();
    periods.dedup();
    assert_eq!(periods, ["project:day", "project:month"], "{moved:?}");
    let machine = read(&machine_config);
    assert_eq!(machine["telemetry"], json!({"enabled": false}));
    assert_eq!(machine["orchestration"]["defaultMaxCostUsd"], json!(1.5));
    assert!(machine["orchestration"].get("monthlyLimitUsd").is_none());
    assert_eq!(read(&root.join("ax.json"))["name"], json!("upgraded"));
    let status = files.status();
    assert_eq!(status.machine.default_max_cost_usd, Some(1.5));
    assert!(status.machine.limits.errors.is_empty(), "{status:?}");
    let report = runs::budget_report(&pool, &status.machine).await.unwrap();
    assert_eq!(report.source, "settings", "{report:?}");
    let month_cost = report
        .usage
        .iter()
        .find(|u| u.scope.as_deref() == Some("installation") && u.unit == "usd")
        .expect("the installation month limit");
    assert_eq!(month_cost.limit, Some(50.0));
    let second = runs::migrate_period_limits(&pool, &files).await.unwrap();
    assert!(second.project.is_empty() && second.machine_monthly_usd.is_none());
    let flag: Option<String> =
        sqlx::query_scalar("SELECT value FROM orch_flags WHERE key = 'period_limits'")
            .fetch_optional(&pool)
            .await
            .unwrap();
    assert!(flag.is_some(), "the old key stays for an older binary");

    // 6. Opened again by a new pool: nothing changes.
    let audit_rows = count(&pool, "SELECT COUNT(*) FROM orch_audit").await;
    let reopened = ax_db::Database::open(&root.join(".ax").join("ax.db"))
        .await
        .unwrap();
    ensure_schema(reopened.pool()).await.unwrap();
    assert_kept(reopened.pool(), "reopened").await;
    assert_eq!(
        count(reopened.pool(), "SELECT COUNT(*) FROM orch_budget_ledger").await,
        3
    );
    assert_eq!(
        count(reopened.pool(), "SELECT COUNT(*) FROM orch_audit").await,
        audit_rows
    );

    // 7. Repaired: the record of the later steps and an index are lost (an
    //    interrupted or hand-edited store); a recheck brings them back and
    //    adds no second ledger row.
    script(
        reopened.pool(),
        "DROP INDEX orch_runs_created; DELETE FROM orch_schema_version WHERE step >= 16",
    )
    .await;
    assert!(schema_version(reopened.pool()).await.unwrap() < SCHEMA_VERSION);
    recheck_schema(reopened.pool()).await.unwrap();
    assert_eq!(
        schema_version(reopened.pool()).await.unwrap(),
        SCHEMA_VERSION
    );
    assert_eq!(
        count(
            reopened.pool(),
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'orch_runs_created'"
        )
        .await,
        1
    );
    assert_eq!(
        count(reopened.pool(), "SELECT COUNT(*) FROM orch_budget_ledger").await,
        3
    );
    assert_kept(reopened.pool(), "repaired").await;

    if let Some(out) = std::env::var_os("AX_UPGRADE_DB_OUT") {
        let out = std::path::PathBuf::from(out);
        let _ = std::fs::remove_file(&out);
        sqlx::query("VACUUM INTO ?1")
            .bind(out.to_string_lossy().to_string())
            .execute(reopened.pool())
            .await
            .unwrap();
    }
}

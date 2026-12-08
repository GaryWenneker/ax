//! SPEC-11 U5, scenario 9: one health model, each field read from runtime
//! evidence. Every test traces one field to its source: the module status,
//! the service lease, the component heartbeats in the lease, the runtime
//! detection, the schema version, the busy errors, the WAL file, the
//! integrity incident and SQL counts over the run table.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use ax_orchestrator::health;
use ax_orchestrator::service::{self, ComponentHealth, Health, ServiceState};
use ax_orchestrator::{ensure_schema, schema_version, vendor, ModuleStatus, SCHEMA_VERSION};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;

async fn open(path: &Path, busy: Duration) -> SqlitePool {
    SqlitePoolOptions::new()
        .max_connections(2)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal)
                .busy_timeout(busy),
        )
        .await
        .unwrap()
}

/// A project folder with `.ax/ax.db`, migrated.
async fn project() -> (tempfile::TempDir, SqlitePool) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
    let pool = open(&dir.path().join(".ax/ax.db"), Duration::from_secs(5)).await;
    ensure_schema(&pool).await.unwrap();
    (dir, pool)
}

async fn sql(pool: &SqlitePool, statement: &str) {
    for part in statement.split(';').filter(|s| !s.trim().is_empty()) {
        sqlx::query(sqlx::AssertSqlSafe(part.to_string()))
            .execute(pool)
            .await
            .unwrap_or_else(|error| panic!("{part}: {error}"));
    }
}

/// The module field is the module status; with the module off nothing
/// else is read and no orchestration table is created (master N1).
#[tokio::test]
async fn the_module_field_is_the_module_status_and_off_reads_nothing() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
    let pool = open(&dir.path().join(".ax/ax.db"), Duration::from_secs(5)).await;
    let off = ModuleStatus::off("agent orchestration is off on this machine");
    let read = health::read(dir.path(), &off, Some(&pool)).await.unwrap();
    assert!(!read.module.enabled);
    assert_eq!(read.module.reason, off.reason);
    assert!(!read.ready);
    assert!(read.database.is_none() && read.runs.is_none() && read.runtimes.is_none());
    assert_eq!(read.service.state, "not read");
    assert!(
        !ax_orchestrator::has_tables(&pool).await.unwrap(),
        "no table created"
    );
    let on = health::read(dir.path(), &ModuleStatus::on(), Some(&pool))
        .await
        .unwrap();
    assert!(on.module.enabled);
}

/// The service state is the live lease: owner, host, fencing and the
/// heartbeat age measured from `heartbeat_at`.
#[tokio::test]
async fn the_service_state_is_the_live_lease_with_its_heartbeat_age() {
    let (dir, pool) = project().await;
    let none = health::read(dir.path(), &ModuleStatus::on(), Some(&pool))
        .await
        .unwrap();
    assert_eq!(none.service.state, "none");
    assert!(
        none.blockers.iter().any(|b| b.contains("service")),
        "{:?}",
        none.blockers
    );

    let fencing = service::acquire_lease(&pool, "owner-1", "remote-mcp", Duration::from_secs(30))
        .await
        .unwrap()
        .unwrap();
    let beat = ax_orchestrator::runs::now_ms() - 4_000;
    sqlx::query("UPDATE orch_service_lease SET heartbeat_at = ?1")
        .bind(beat)
        .execute(&pool)
        .await
        .unwrap();
    let read = health::read(dir.path(), &ModuleStatus::on(), Some(&pool))
        .await
        .unwrap();
    let holder = service::lease_holder(&pool).await.unwrap().unwrap();
    assert_eq!(read.service.state, "running");
    assert_eq!(read.service.owner.as_deref(), Some("owner-1"));
    assert_eq!(read.service.host.as_deref(), Some("remote-mcp"));
    assert_eq!(read.service.fencing, Some(fencing));
    assert_eq!(read.service.heartbeat_at, Some(holder.heartbeat_at));
    assert_eq!(
        read.service.heartbeat_age_ms,
        Some(read.checked_at - beat),
        "the age is measured from the lease's heartbeat"
    );
    assert!(read.service.live);
    // An expired lease is reported as such.
    sql(&pool, "UPDATE orch_service_lease SET expires_at = 1").await;
    let read = health::read(dir.path(), &ModuleStatus::on(), Some(&pool))
        .await
        .unwrap();
    assert_eq!(read.service.state, "expired");
    assert!(!read.service.live);
}

/// The scheduler and worker heartbeats are the components the lease holder
/// last reported, each with its age.
#[tokio::test]
async fn the_component_heartbeats_come_from_the_lease_holders_report() {
    let (dir, pool) = project().await;
    let fencing = service::acquire_lease(&pool, "owner-2", "server", Duration::from_secs(30))
        .await
        .unwrap()
        .unwrap();
    let now = ax_orchestrator::runs::now_ms();
    let mut components = BTreeMap::new();
    components.insert(
        "scheduler".to_string(),
        ComponentHealth {
            runs: 7,
            last_ok_at: Some(now - 3_000),
            ..ComponentHealth::default()
        },
    );
    components.insert(
        "workers".to_string(),
        ComponentHealth {
            runs: 2,
            last_ok_at: Some(now - 1_000),
            consecutive_failures: 2,
            last_error: Some("claim failed".into()),
            ..ComponentHealth::default()
        },
    );
    let report = Health {
        owner: "owner-2".into(),
        host: "server".into(),
        service: ServiceState::Running {
            since: now,
            fencing,
        },
        slots: 4,
        busy: 1,
        components,
        updated_at: now,
    };
    assert!(service::renew_lease(
        &pool,
        "owner-2",
        fencing,
        Duration::from_secs(30),
        &serde_json::to_string(&report).unwrap(),
    )
    .await
    .unwrap());
    let read = health::read(dir.path(), &ModuleStatus::on(), Some(&pool))
        .await
        .unwrap();
    let scheduler = &read.components["scheduler"];
    assert_eq!(scheduler.last_ok_at, Some(now - 3_000));
    assert_eq!(scheduler.age_ms, Some(read.checked_at - (now - 3_000)));
    assert_eq!(scheduler.runs, 7);
    let workers = &read.components["workers"];
    assert_eq!(workers.age_ms, Some(read.checked_at - (now - 1_000)));
    assert_eq!(workers.consecutive_failures, 2);
    assert_eq!(workers.last_error.as_deref(), Some("claim failed"));
    assert_eq!(read.service.slots, Some(4));
    assert_eq!(read.service.busy, Some(1));
}

/// Queue depth, active, waiting, and blocked runs are SQL counts over the
/// whole run table, not over the latest 200 runs.
#[tokio::test]
async fn the_run_counts_are_sql_counts_not_a_window_of_the_latest_runs() {
    let (dir, pool) = project().await;
    // 205 old queued runs, then 250 newer finished ones: the latest 200
    // hold none of the queued.
    let mut values = Vec::new();
    for i in 0..205 {
        values.push(format!("('q{i}', 'a', 'queued', 'manual', {i})"));
    }
    for i in 0..250 {
        values.push(format!(
            "('c{i}', 'a', 'completed', 'manual', {})",
            10_000 + i
        ));
    }
    values.push("('r1', 'a', 'running', 'manual', 20000)".into());
    values.push("('r2', 'a', 'preparing', 'manual', 20001)".into());
    values.push("('w1', 'a', 'waiting_for_approval', 'manual', 1)".into());
    values.push("('t1', 'a', 'retrying', 'manual', 2)".into());
    values.push("('b1', 'a', 'cancelled', 'manual', 3)".into());
    values.push("('b2', 'a', 'failed', 'manual', 4)".into());
    values.push("('f1', 'a', 'failed', 'manual', 5)".into());
    sql(
        &pool,
        &format!(
            "INSERT INTO orch_runs (id, agent_id, state, trigger_kind, created_at) VALUES {}",
            values.join(", ")
        ),
    )
    .await;
    sql(
        &pool,
        "INSERT INTO orch_run_events (run_id, seq, at, from_state, to_state, message) VALUES
         ('b1', 1, 3, 'pending', 'cancelled', 'blocked: the kill switch is on'),
         ('b2', 1, 4, 'preparing', 'failed', 'blocked: this runtime cannot enforce it'),
         ('f1', 1, 5, 'running', 'failed', 'exit 1')",
    )
    .await;
    let read = health::read(dir.path(), &ModuleStatus::on(), Some(&pool))
        .await
        .unwrap();
    let runs = read.runs.unwrap();
    let count = |state: &str| {
        let pool = pool.clone();
        let state = state.to_string();
        async move {
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM orch_runs WHERE state = ?1")
                .bind(state)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    assert_eq!(runs.queued, count("queued").await);
    assert_eq!(runs.queued, 205);
    assert_eq!(runs.retrying, 1);
    assert_eq!(runs.queue_depth, 206, "queued and retrying");
    assert_eq!(runs.active, 2, "preparing and running");
    assert_eq!(runs.waiting_for_approval, 1);
    assert_eq!(runs.blocked, 2, "the runs whose last change says blocked");
}

/// The database fields: the schema version the store recorded, the WAL
/// file's size, and the last integrity incident ax-db wrote.
#[tokio::test]
async fn the_database_fields_are_the_schema_version_the_wal_size_and_the_incident() {
    let (dir, pool) = project().await;
    let db = dir.path().join(".ax/ax.db");
    let read = health::read(dir.path(), &ModuleStatus::on(), Some(&pool))
        .await
        .unwrap();
    let database = read.database.unwrap();
    assert_eq!(
        database.schema_version,
        schema_version(&pool).await.unwrap()
    );
    assert_eq!(database.schema_version, SCHEMA_VERSION);
    assert_eq!(database.expected_version, SCHEMA_VERSION);
    let wal = std::fs::metadata(db.with_file_name("ax.db-wal"))
        .map(|meta| meta.len())
        .ok();
    assert!(wal.is_some(), "a WAL store has a -wal file");
    assert_eq!(database.wal_bytes, wal);
    assert!(database.incident.is_none());
    // An incident ax-db recorded is reported until it is cleared.
    ax_db::integrity::note_sql_incident(&db, "database disk image is malformed").unwrap();
    let read = health::read(dir.path(), &ModuleStatus::on(), Some(&pool))
        .await
        .unwrap();
    let incident = read.database.unwrap().incident.expect("the incident");
    assert_eq!(incident["ok"], serde_json::json!(false), "{incident}");
    assert!(incident.to_string().contains("malformed"), "{incident}");
    assert!(
        read.blockers.iter().any(|b| b.contains("incident")),
        "{:?}",
        read.blockers
    );
    ax_db::integrity::clear_incident(&db);
    let read = health::read(dir.path(), &ModuleStatus::on(), Some(&pool))
        .await
        .unwrap();
    assert!(read.database.unwrap().incident.is_none());
}

/// The busy count goes up when an orchestration query meets SQLITE_BUSY.
#[tokio::test]
async fn the_busy_count_counts_busy_errors_since_start() {
    let (dir, pool) = project().await;
    let before = health::read(dir.path(), &ModuleStatus::on(), Some(&pool))
        .await
        .unwrap()
        .database
        .unwrap()
        .busy_errors;
    // Another connection holds the write lock; a pool that does not wait
    // meets SQLITE_BUSY on its write.
    let mut holder = pool.acquire().await.unwrap();
    sqlx::query("BEGIN IMMEDIATE")
        .execute(&mut *holder)
        .await
        .unwrap();
    let impatient = open(&dir.path().join(".ax/ax.db"), Duration::ZERO).await;
    let refused = ax_orchestrator::runs::set_flag(&impatient, "probe", "1").await;
    assert!(refused.is_err(), "the write meets the lock");
    sqlx::query("ROLLBACK").execute(&mut *holder).await.unwrap();
    drop(holder);
    let after = health::read(dir.path(), &ModuleStatus::on(), Some(&pool))
        .await
        .unwrap()
        .database
        .unwrap()
        .busy_errors;
    assert!(after > before, "{before} -> {after}");
    assert_eq!(after, health::busy_errors());
}

/// Runtime readiness is the runtime detection, cached for a minute: the
/// vendors found are the ones `detect_runtimes` finds, and a second read
/// within the minute gives the same check time.
#[tokio::test]
async fn runtime_readiness_is_the_cached_detection() {
    let (dir, pool) = project().await;
    let read = health::read(dir.path(), &ModuleStatus::on(), Some(&pool))
        .await
        .unwrap();
    let runtimes = read.runtimes.unwrap();
    let detected: Vec<String> = vendor::detect_runtimes(dir.path())
        .unwrap()
        .into_iter()
        .map(|d| d.vendor)
        .collect();
    let found: Vec<String> = runtimes.found.iter().map(|d| d.vendor.clone()).collect();
    assert_eq!(found, detected);
    assert_eq!(runtimes.ready, !found.is_empty());
    let again = health::read(dir.path(), &ModuleStatus::on(), Some(&pool))
        .await
        .unwrap()
        .runtimes
        .unwrap();
    assert_eq!(again.checked_at, runtimes.checked_at, "cached");
}

/// Ready only when everything a run needs holds; each failing part is named.
#[tokio::test]
async fn ready_names_every_blocker() {
    let (dir, pool) = project().await;
    ax_orchestrator::runs::set_flag(&pool, "kill_switch", "on")
        .await
        .unwrap();
    let read = health::read(dir.path(), &ModuleStatus::on(), Some(&pool))
        .await
        .unwrap();
    assert!(!read.ready);
    assert_eq!(read.kill_switch, Some(true));
    assert!(
        read.blockers.iter().any(|b| b.contains("kill switch")),
        "{:?}",
        read.blockers
    );
    // The same readiness from a service's own report, as `/health` reads it.
    let stopped = Health {
        owner: "o".into(),
        host: "h".into(),
        service: ServiceState::Stopped {
            reason: "agent orchestration is off".into(),
        },
        slots: 0,
        busy: 0,
        components: BTreeMap::new(),
        updated_at: 0,
    };
    let summary = health::services_summary(&[stopped]);
    assert_eq!(summary.stopped, 1);
    assert!(
        summary.ready,
        "a service the module keeps off is not a failure"
    );
    let failing = Health {
        owner: "o".into(),
        host: "h".into(),
        service: ServiceState::Running {
            since: 1,
            fencing: 1,
        },
        slots: 1,
        busy: 0,
        components: BTreeMap::from([(
            "scheduler".to_string(),
            ComponentHealth {
                consecutive_failures: health::FAILING_AFTER,
                ..ComponentHealth::default()
            },
        )]),
        updated_at: 0,
    };
    let summary = health::services_summary(&[failing]);
    assert_eq!(summary.running, 1);
    assert_eq!(summary.failing, 1);
    assert!(!summary.ready);
}

//! SPEC-11 U9 (AOO-11-09, 11-10, 11-22): the measurement harness. Every
//! test here is `#[ignore]`: it is run on purpose, never by a plain
//! `cargo test`. Nothing calls the network or a paid runtime. The driver
//! `docs/specs/agent-orchestration-overhaul/evidence/11/measure.sh` runs
//! them with the variables below and writes the numbers into
//! `evidence/11/measurements.json`.
//!
//! - `measure_contention`: two busy slots on the store at `AX_MEASURE_DB`
//!   (a project's `.ax/ax.db`, opened with ax-db's own connect options:
//!   WAL and its busy timeout) for `AX_MEASURE_SECS` seconds. Each slot
//!   creates a run, claims it (`claim_next_within`, timed), holds it with a
//!   heartbeat every `AX_MEASURE_HEARTBEAT_MS` (`heartbeat`, timed) for
//!   two seconds and finishes it; the service lease is taken and renewed
//!   every 2 s (`renew_lease`, timed), as the service does. A lost lease is
//!   a heartbeat refused as stale, a renewal refused, or no successful
//!   heartbeat or renewal for longer than the lease (30 s, the default).
//!   The busy errors are this process's SQLITE_BUSY count. Run it beside
//!   `ax sync` writing the same store to measure contention.
//! - `measure_history_and_events`: a new store with `AX_MEASURE_AGENTS`
//!   agents, `AX_MEASURE_RUNS` finished runs and `AX_MEASURE_EVENTS`
//!   events; the hot reads are timed (`AX_MEASURE_REPEAT` times each).
//!
//! `AX_MEASURE_OUT` names the JSON file a test writes; without it the JSON
//! is printed.

use ax_orchestrator::events::{self, NewEvent};
use ax_orchestrator::runs::{self, Fence, NewRun, Outcome, RunFilter, RunState};
use ax_orchestrator::schedule::{self, Schedule};
use ax_orchestrator::{health, service, AgentDefinition, ModuleStatus, Registry, Scope};
use serde_json::{json, Value};
use sqlx::sqlite::SqlitePoolOptions;
use sqlx::SqlitePool;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn env_u64(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// p50, p95 and the maximum of `samples`, in milliseconds.
fn summary(samples: &[f64]) -> Value {
    if samples.is_empty() {
        return json!({"count": 0});
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let at = |q: f64| sorted[((sorted.len() as f64 - 1.0) * q).round() as usize];
    let round = |v: f64| (v * 100.0).round() / 100.0;
    json!({
        "count": sorted.len(),
        "p50Ms": round(at(0.50)),
        "p95Ms": round(at(0.95)),
        "maxMs": round(*sorted.last().unwrap()),
    })
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn write_out(value: &Value) {
    let text = serde_json::to_string_pretty(value).unwrap();
    match std::env::var_os("AX_MEASURE_OUT") {
        Some(path) => std::fs::write(path, text + "\n").unwrap(),
        None => println!("{text}"),
    }
}

async fn open_ax_db(path: &std::path::Path, max: u32) -> SqlitePool {
    SqlitePoolOptions::new()
        .max_connections(max)
        .connect_with(ax_db::connect_options(path, true))
        .await
        .unwrap()
}

fn module_on(max: u32) -> ModuleStatus {
    let mut on = ModuleStatus::on();
    on.machine.max_concurrency = max;
    on.max_concurrency = max;
    on
}

async fn worker_agent(registry: &Registry, id: &str) {
    let definition: AgentDefinition = serde_json::from_value(json!({
        "id": id, "name": id, "vendor": "mock",
        "permissions": { "filesystem": "write", "network": "any" } }))
    .unwrap();
    if registry.get(id).await.is_err() {
        registry
            .create(Scope::Project, definition, "measure")
            .await
            .unwrap();
    }
    registry.set_enabled(id, true).await.unwrap();
}

#[derive(Default)]
struct Samples {
    claim: Vec<f64>,
    heartbeat: Vec<f64>,
    renew: Vec<f64>,
    create: Vec<f64>,
    errors: Vec<String>,
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "measurement: run by evidence/11/measure.sh"]
async fn measure_contention() {
    let Some(db) = std::env::var_os("AX_MEASURE_DB") else {
        eprintln!("AX_MEASURE_DB is not set; nothing measured");
        return;
    };
    let db = std::path::PathBuf::from(db);
    let secs = env_u64("AX_MEASURE_SECS", 60);
    let beat = Duration::from_millis(env_u64("AX_MEASURE_HEARTBEAT_MS", 500));
    let lease = Duration::from_secs(30);
    let scratch = tempfile::tempdir().unwrap();
    let pool = open_ax_db(&db, 4).await;
    let global = open_ax_db(&scratch.path().join("global.db"), 2).await;
    let registry = Registry::new(global, Some(pool.clone()))
        .with_module(Arc::new(module_on(2)))
        .with_runtime("mock");
    worker_agent(&registry, "measure-worker").await;
    let busy_before = health::busy_errors();
    let samples = Arc::new(Mutex::new(Samples::default()));
    let lost = Arc::new(AtomicU64::new(0));
    let runs_done = Arc::new(AtomicU64::new(0));
    let deadline = Instant::now() + Duration::from_secs(secs);
    let owner = format!("measure-{}", std::process::id());

    // The service lease, renewed every 2 s.
    let lease_task = {
        let pool = pool.clone();
        let samples = samples.clone();
        let lost = lost.clone();
        let owner = owner.clone();
        tokio::spawn(async move {
            let fencing = loop {
                match service::acquire_lease(&pool, &owner, "measure", lease).await {
                    Ok(Some(fencing)) => break fencing,
                    Ok(None) => tokio::time::sleep(Duration::from_millis(500)).await,
                    Err(error) => {
                        samples.lock().unwrap().errors.push(error.to_string());
                        tokio::time::sleep(Duration::from_millis(500)).await;
                    }
                }
            };
            let mut last_ok = Instant::now();
            while Instant::now() < deadline {
                tokio::time::sleep(Duration::from_secs(2)).await;
                let start = Instant::now();
                let result = service::renew_lease(&pool, &owner, fencing, lease, "{}").await;
                samples.lock().unwrap().renew.push(ms(start));
                match result {
                    Ok(true) => last_ok = Instant::now(),
                    Ok(false) => {
                        lost.fetch_add(1, Ordering::SeqCst);
                        break;
                    }
                    Err(error) => samples.lock().unwrap().errors.push(error.to_string()),
                }
                if last_ok.elapsed() > lease {
                    lost.fetch_add(1, Ordering::SeqCst);
                    break;
                }
            }
            let _ = service::release_lease(&pool, &owner, fencing).await;
        })
    };

    // Two busy slots.
    let mut slots = Vec::new();
    for slot in 0..2 {
        let registry = registry.clone();
        let pool = pool.clone();
        let samples = samples.clone();
        let lost = lost.clone();
        let runs_done = runs_done.clone();
        let worker = format!("{owner}-slot{slot}");
        slots.push(tokio::spawn(async move {
            while Instant::now() < deadline {
                let start = Instant::now();
                let created = runs::create_run(
                    &registry,
                    NewRun {
                        agent_id: "measure-worker".into(),
                        prompt: "measure".into(),
                        trigger_kind: "manual".into(),
                        ..NewRun::default()
                    },
                )
                .await;
                samples.lock().unwrap().create.push(ms(start));
                if let Err(error) = created {
                    samples.lock().unwrap().errors.push(error.to_string());
                    continue;
                }
                let start = Instant::now();
                let claimed =
                    runs::claim_next_within(&pool, &worker, lease.as_millis() as i64, Some(2))
                        .await;
                samples.lock().unwrap().claim.push(ms(start));
                let run = match claimed {
                    Ok(Some(run)) => run,
                    Ok(None) => continue,
                    Err(error) => {
                        samples.lock().unwrap().errors.push(error.to_string());
                        continue;
                    }
                };
                let fence = Fence::of(&run).unwrap();
                let fencing = fence.token;
                let _ = runs::transition_fenced(&pool, &fence, RunState::Running, "measure").await;
                let held = Instant::now();
                let mut last_ok = Instant::now();
                let mut gone = false;
                while held.elapsed() < Duration::from_secs(2) {
                    tokio::time::sleep(beat).await;
                    let start = Instant::now();
                    let result =
                        runs::heartbeat(&pool, &run.id, &worker, fencing, lease.as_millis() as i64)
                            .await;
                    samples.lock().unwrap().heartbeat.push(ms(start));
                    match result {
                        Ok(()) => last_ok = Instant::now(),
                        Err(ax_orchestrator::Error::StaleWorker(_)) => {
                            gone = true;
                            break;
                        }
                        Err(error) => samples.lock().unwrap().errors.push(error.to_string()),
                    }
                    if last_ok.elapsed() > lease {
                        gone = true;
                        break;
                    }
                }
                if gone {
                    lost.fetch_add(1, Ordering::SeqCst);
                    continue;
                }
                let finished = runs::finish(
                    &pool,
                    &fence,
                    Outcome {
                        state: RunState::Completed,
                        message: "completed".into(),
                        exit_code: Some(0),
                        output: Some("measured".into()),
                        cost_usd: None,
                        turns: None,
                        vendor_session: None,
                    },
                )
                .await;
                match finished {
                    Ok(_) => {
                        runs_done.fetch_add(1, Ordering::SeqCst);
                    }
                    Err(error) => samples.lock().unwrap().errors.push(error.to_string()),
                }
            }
        }));
    }
    for slot in slots {
        slot.await.unwrap();
    }
    lease_task.await.unwrap();
    let samples = samples.lock().unwrap();
    let mut errors = samples.errors.clone();
    errors.sort();
    errors.dedup();
    write_out(&json!({
        "label": std::env::var("AX_MEASURE_LABEL").unwrap_or_default(),
        "seconds": secs,
        "slots": 2,
        "heartbeatEveryMs": beat.as_millis() as u64,
        "leaseMs": lease.as_millis() as u64,
        "runsCompleted": runs_done.load(Ordering::SeqCst),
        "create": summary(&samples.create),
        "claim": summary(&samples.claim),
        "heartbeat": summary(&samples.heartbeat),
        "serviceLeaseRenew": summary(&samples.renew),
        "lostLeases": lost.load(Ordering::SeqCst),
        "busyErrors": health::busy_errors() - busy_before,
        "errors": samples.errors.len(),
        "errorKinds": errors.into_iter().take(5).collect::<Vec<_>>(),
    }));
}

/// Time `repeat` calls of `f`.
async fn timed<F, Fut, T>(repeat: u64, mut f: F) -> Value
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = T>,
{
    let mut samples = Vec::new();
    for _ in 0..repeat {
        let start = Instant::now();
        let _ = f().await;
        samples.push(ms(start));
    }
    summary(&samples)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "measurement: run by evidence/11/measure.sh"]
async fn measure_history_and_events() {
    let agents = env_u64("AX_MEASURE_AGENTS", 200);
    let history = env_u64("AX_MEASURE_RUNS", 100_000);
    let volume = env_u64("AX_MEASURE_EVENTS", 10_000);
    let repeat = env_u64("AX_MEASURE_REPEAT", 20);
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
    let pool = open_ax_db(&dir.path().join(".ax/ax.db"), 4).await;
    let global = open_ax_db(&dir.path().join("global.db"), 2).await;
    let registry = Registry::new(global, Some(pool.clone()))
        .with_module(Arc::new(module_on(2)))
        .with_runtime("mock");
    let mut out = serde_json::Map::new();

    // N agents.
    let start = Instant::now();
    for n in 0..agents {
        worker_agent(&registry, &format!("agent-{n:04}")).await;
    }
    out.insert("agents".into(), json!(agents));
    out.insert(
        "agentsCreateTotalMs".into(),
        json!((ms(start) * 10.0).round() / 10.0),
    );
    out.insert(
        "agentList".into(),
        timed(repeat, || registry.list(false)).await,
    );

    // A large history: finished runs spread over a year, one ledger row
    // each, written in one transaction (the write path is measured by the
    // contention test).
    let start = Instant::now();
    let year = 365 * runs::DAY_MS;
    let now = runs::now_ms();
    let mut tx = pool.begin().await.unwrap();
    for n in 0..history as i64 {
        let at = now - year + n * (year / history.max(1) as i64);
        let state = match n % 10 {
            0 => "failed",
            1 => "cancelled",
            _ => "completed",
        };
        let agent = format!("agent-{:04}", n % agents.max(1) as i64);
        sqlx::query(
            "INSERT INTO orch_runs (id, agent_id, vendor, state, trigger_kind, attempt,
                                    cost_usd, cost_kind, created_at, started_at, ended_at)
             VALUES (?1, ?2, 'mock', ?3, 'manual', 1, 0.01, 'reported', ?4, ?4, ?4 + 1000)",
        )
        .bind(format!("hist-{n:07}"))
        .bind(&agent)
        .bind(state)
        .bind(at)
        .execute(&mut *tx)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO orch_budget_ledger (run_id, attempt, reserved_usd, reported_usd, kind, at)
             VALUES (?1, 1, NULL, 0.01, 'reported', ?2)",
        )
        .bind(format!("hist-{n:07}"))
        .bind(at)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();
    out.insert("runs".into(), json!(history));
    out.insert(
        "historyInsertTotalMs".into(),
        json!((ms(start) * 10.0).round() / 10.0),
    );
    let page = |filter: RunFilter| {
        let pool = pool.clone();
        move || {
            let pool = pool.clone();
            let filter = filter.clone();
            async move { runs::list_runs_page(&pool, &filter, 100).await.unwrap() }
        }
    };
    out.insert(
        "runsFirstPage".into(),
        timed(repeat, page(RunFilter::default())).await,
    );
    out.insert(
        "runsStateFilter".into(),
        timed(
            repeat,
            page(RunFilter {
                state: Some("failed".into()),
                ..RunFilter::default()
            }),
        )
        .await,
    );
    out.insert(
        "runsAgentFilter".into(),
        timed(
            repeat,
            page(RunFilter {
                agent: Some("agent-0007".into()),
                ..RunFilter::default()
            }),
        )
        .await,
    );
    out.insert(
        "runsTextQuery".into(),
        timed(
            repeat,
            page(RunFilter {
                text: Some("hist-00123".into()),
                ..RunFilter::default()
            }),
        )
        .await,
    );
    out.insert(
        "runCounts".into(),
        timed(repeat, || health::run_counts(&pool)).await,
    );
    let machine = module_on(2).machine;
    out.insert(
        "budgetReport".into(),
        timed(repeat, || runs::budget_report(&pool, &machine)).await,
    );
    let module = module_on(2);
    out.insert(
        "healthRead".into(),
        timed(repeat, || health::read(dir.path(), &module, Some(&pool))).await,
    );

    // High event volume: one schedule listens; every event is emitted, then
    // passes of the events engine handle them all.
    let listener: Schedule = serde_json::from_value(json!({
        "id": "on-measure", "agent": "agent-0000",
        "trigger": {"kind": "event", "eventType": "custom.measure.tick", "debounceSecs": 3600},
        "overlap": "skip" }))
    .unwrap();
    schedule::save(&registry, listener, "measure")
        .await
        .unwrap();
    schedule::set_enabled(&registry, "on-measure", true, "measure")
        .await
        .unwrap();
    let mut emits = Vec::new();
    for n in 0..volume {
        let start = Instant::now();
        events::emit(
            &pool,
            NewEvent {
                r#type: "custom.measure.tick".into(),
                source: "measure".into(),
                payload: json!({"n": n}),
                dedupe_key: Some(format!("measure-{n}")),
                causation_run: None,
            },
        )
        .await
        .unwrap();
        emits.push(ms(start));
    }
    out.insert("events".into(), json!(volume));
    out.insert("eventEmit".into(), summary(&emits));
    let start = Instant::now();
    let mut passes = 0;
    loop {
        passes += 1;
        events::process(&registry).await.unwrap();
        let left: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM orch_events WHERE processed_at IS NULL")
                .fetch_one(&pool)
                .await
                .unwrap();
        if left == 0 || passes > 10_000 {
            break;
        }
    }
    out.insert(
        "eventsProcessTotalMs".into(),
        json!((ms(start) * 10.0).round() / 10.0),
    );
    out.insert("eventPasses".into(), json!(passes));
    let size = std::fs::metadata(dir.path().join(".ax/ax.db"))
        .map(|m| m.len())
        .unwrap_or(0);
    out.insert("storeBytes".into(), json!(size));
    write_out(&Value::Object(out));
}

/// SPEC.md "Scheduler tick while N runs execute": p95 tick latency under 1 s
/// for N up to the worker slots, never blocked by a run. The service runs
/// with its production timing (a 2 s tick for the lease, a 2 s step for the
/// scheduler, events, workflows and maintenance) and 2 slots, both busy with
/// a run that sleeps longer than the window. The health of this process is
/// read every 10 ms for `AX_MEASURE_SECS` seconds (default 30): a step's
/// latency is how much later than its interval it ended (the gap between
/// two successful ends minus the interval), and the lease renewals are the
/// gaps between two stored heartbeats minus the tick.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "measurement: run by evidence/11/measure.sh"]
async fn measure_tick_latency() {
    let secs = env_u64("AX_MEASURE_SECS", 30);
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
    let pool = open_ax_db(&dir.path().join(".ax/ax.db"), 8).await;
    let global = open_ax_db(&dir.path().join("global.db"), 2).await;
    let registry = Registry::new(global, Some(pool.clone()))
        .with_module(Arc::new(module_on(2)))
        .with_runtime("mock");
    worker_agent(&registry, "measure-worker").await;
    let mut options = service::ServiceOptions::new(dir.path().to_path_buf(), "measure");
    options.runtime = Some(Arc::new(ax_orchestrator::exec::ShellRuntime {
        vendor: "mock".into(),
        script: format!("sleep {}", secs + 60),
        enforced: ax_orchestrator::exec::Enforced::all(),
    }));
    options.exec.worktrees = false;
    options.shutdown_grace = Duration::from_millis(500);
    let tick = options.tick;
    let every = options.component_every;
    for _ in 0..2 {
        runs::create_run(
            &registry,
            NewRun {
                agent_id: "measure-worker".into(),
                prompt: "hold a slot".into(),
                trigger_kind: "manual".into(),
                ..NewRun::default()
            },
        )
        .await
        .unwrap();
    }
    let supervisor = service::Supervisor::start(registry.clone(), options);
    let started = Instant::now();
    while supervisor.health().busy < 2 {
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "the runs did not start"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let names = ["scheduler", "events", "workflows", "maintenance"];
    let mut ends: std::collections::BTreeMap<&str, Vec<i64>> = Default::default();
    let mut beats: Vec<i64> = Vec::new();
    let mut busy_min = u32::MAX;
    let deadline = Instant::now() + Duration::from_secs(secs);
    let mut next_beat_read = Instant::now();
    while Instant::now() < deadline {
        let health = supervisor.health();
        busy_min = busy_min.min(health.busy);
        for name in names {
            if let Some(at) = health.components.get(name).and_then(|c| c.last_ok_at) {
                let seen = ends.entry(name).or_default();
                if seen.last() != Some(&at) {
                    seen.push(at);
                }
            }
        }
        if Instant::now() >= next_beat_read {
            next_beat_read = Instant::now() + Duration::from_millis(100);
            if let Ok(Some(holder)) = service::lease_holder(&pool).await {
                if beats.last() != Some(&holder.heartbeat_at) {
                    beats.push(holder.heartbeat_at);
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let late = |at: &[i64], interval: Duration| -> Vec<f64> {
        at.windows(2)
            .map(|w| (w[1] - w[0]) as f64 - interval.as_millis() as f64)
            .collect()
    };
    let mut out = serde_json::Map::new();
    out.insert("seconds".into(), json!(secs));
    out.insert("slots".into(), json!(2));
    out.insert("busySlotsMin".into(), json!(busy_min));
    out.insert("tickMs".into(), json!(tick.as_millis() as u64));
    out.insert("componentEveryMs".into(), json!(every.as_millis() as u64));
    for name in names {
        out.insert(
            format!("{name}LatenessMs"),
            summary(&late(ends.get(name).map_or(&[][..], |v| v), every)),
        );
    }
    out.insert(
        "leaseRenewalLatenessMs".into(),
        summary(&late(&beats, tick)),
    );
    let health = supervisor.health();
    for name in names {
        if let Some(c) = health.components.get(name) {
            out.insert(format!("{name}SlowestStepMs"), json!(c.slowest_ms));
        }
    }
    supervisor.stop().await;
    write_out(&Value::Object(out));
}

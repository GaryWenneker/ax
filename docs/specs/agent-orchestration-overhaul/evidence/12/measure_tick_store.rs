//! 12-G (SPEC-12 V6, G8): scheduler tick latency on a given store, so that it
//! can run beside `ax sync` writing the same `.ax/ax.db`.
//!
//! This is `measure_tick_latency` of `crates/ax-orchestrator/tests/measure.rs`
//! with one change: the service runs on the project at `AX_MEASURE_PROJECT`
//! (its `.ax/ax.db`, opened with ax-db's connect options) instead of a new
//! temporary store. Production timing (2 s tick, 2 s component step), 2 slots,
//! both busy with a run that sleeps past the window.
//!
//! It is not part of the crate. `evidence/12/measure.sh` copies it into
//! `crates/ax-orchestrator/tests/` for one `cargo test` run and removes it
//! again, so the working tree is unchanged afterwards.
//!
//! Variables: `AX_MEASURE_PROJECT` (required), `AX_MEASURE_SECS` (default 30),
//! `AX_MEASURE_OUT` (the JSON file; printed without it).

use ax_orchestrator::runs::{self, NewRun};
use ax_orchestrator::{service, AgentDefinition, ModuleStatus, Registry, Scope};
use serde_json::{json, Value};
use sqlx::sqlite::SqlitePoolOptions;
use sqlx::SqlitePool;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn env_u64(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "measurement: run by evidence/12/measure.sh"]
async fn measure_tick_latency_on_store() {
    let Some(project) = std::env::var_os("AX_MEASURE_PROJECT") else {
        eprintln!("AX_MEASURE_PROJECT is not set; nothing measured");
        return;
    };
    let project = std::path::PathBuf::from(project);
    let secs = env_u64("AX_MEASURE_SECS", 30);
    let scratch = tempfile::tempdir().unwrap();
    let pool = open_ax_db(&project.join(".ax/ax.db"), 8).await;
    let global = open_ax_db(&scratch.path().join("global.db"), 2).await;
    let registry = Registry::new(global, Some(pool.clone()))
        .with_module(Arc::new(module_on(2)))
        .with_runtime("mock");
    worker_agent(&registry, "measure-tick-worker").await;
    let mut options = service::ServiceOptions::new(project.clone(), "measure-tick");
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
                agent_id: "measure-tick-worker".into(),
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
    // The service lease of an earlier measurement may still be held: wait
    // for it to expire (30 s) before the runs can start.
    while supervisor.health().busy < 2 {
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "the runs did not start"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let waited_for_start_ms = started.elapsed().as_millis() as u64;
    let names = ["scheduler", "events", "workflows", "maintenance"];
    let mut ends: std::collections::BTreeMap<&str, Vec<i64>> = Default::default();
    let mut beats: Vec<i64> = Vec::new();
    let mut busy_min = u32::MAX;
    let deadline = Instant::now() + Duration::from_secs(secs);
    let mut next_beat_read = Instant::now();
    let mut lease_read_errors = 0u64;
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
            match service::lease_holder(&pool).await {
                Ok(Some(holder)) => {
                    if beats.last() != Some(&holder.heartbeat_at) {
                        beats.push(holder.heartbeat_at);
                    }
                }
                Ok(None) => {}
                Err(_) => lease_read_errors += 1,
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
    out.insert("store".into(), json!("the project's .ax/ax.db"));
    out.insert("slots".into(), json!(2));
    out.insert("busySlotsMin".into(), json!(busy_min));
    out.insert("waitedForStartMs".into(), json!(waited_for_start_ms));
    out.insert("leaseReadErrors".into(), json!(lease_read_errors));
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

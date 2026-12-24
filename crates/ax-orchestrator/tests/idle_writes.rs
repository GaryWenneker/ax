//! SPEC.md performance target "Idle host": at most 1 write statement per tick
//! when the queue is empty (target 0: the claim query reads first). The
//! service runs with its production timing on an empty queue, and every SQL
//! statement it sends is counted from sqlx's statement log.
//!
//! The statement log is process-wide (one tracing subscriber), so this file
//! holds one test.

use ax_orchestrator::service::{ServiceOptions, ServiceState, Supervisor};
use ax_orchestrator::{AgentDefinition, ModuleStatus, Registry, Scope};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::ConnectOptions;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tracing::field::{Field, Visit};
use tracing_subscriber::layer::{Context, SubscriberExt};
use tracing_subscriber::Layer;

/// The statements sqlx ran, with when they ended.
#[derive(Clone, Default)]
struct Statements(Arc<Mutex<Vec<(Instant, String)>>>);

struct Summary(Option<String>);

impl Visit for Summary {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "summary" {
            self.0 = Some(value.to_string());
        }
    }
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "summary" && self.0.is_none() {
            self.0 = Some(format!("{value:?}").trim_matches('"').to_string());
        }
    }
}

impl<S: tracing::Subscriber> Layer<S> for Statements {
    fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
        if event.metadata().target() != "sqlx::query" {
            return;
        }
        let mut summary = Summary(None);
        event.record(&mut summary);
        if let Some(sql) = summary.0 {
            self.0.lock().unwrap().push((Instant::now(), sql));
        }
    }
}

/// A statement that writes, or takes the write lock.
fn writes(sql: &str) -> bool {
    let sql = sql.trim_start().to_ascii_uppercase();
    ["INSERT", "UPDATE", "DELETE", "REPLACE", "BEGIN IMMEDIATE"]
        .iter()
        .any(|keyword| sql.starts_with(keyword))
}

async fn open(path: std::path::PathBuf) -> sqlx::SqlitePool {
    SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal)
                .busy_timeout(Duration::from_secs(10))
                .log_statements(log::LevelFilter::Info),
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn an_idle_service_writes_at_most_one_statement_per_tick() {
    let statements = Statements::default();
    tracing::subscriber::set_global_default(
        tracing_subscriber::registry().with(statements.clone()),
    )
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let pool = open(dir.path().join("ax.db")).await;
    let global = open(dir.path().join("global.db")).await;
    let registry = Registry::new(global, Some(pool.clone()))
        .with_module(Arc::new(ModuleStatus::on()))
        .with_runtime("mock");
    let definition: AgentDefinition = serde_json::from_value(json!({
        "id": "worker", "name": "Worker", "vendor": "mock" }))
    .unwrap();
    registry
        .create(Scope::Project, definition, "gary")
        .await
        .unwrap();
    registry.set_enabled("worker", true).await.unwrap();
    // Production timing: the defaults of the service.
    let options = ServiceOptions::new(dir.path().to_path_buf(), "test");
    let tick = options.tick;
    let supervisor = Supervisor::start(registry, options);
    let deadline = Instant::now() + Duration::from_secs(20);
    while !matches!(supervisor.health().service, ServiceState::Running { .. }) {
        assert!(Instant::now() < deadline, "the service did not start");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // The start is behind us once every component has made its first pass: the
    // lease is taken, the startup schedules are marked, and the hourly prune,
    // which is due on the first pass, has run. A component that looks before
    // the lease is taken makes that pass one `component_every` later, so a
    // fixed wait of one tick after the start left it 0.3 s: on a slow machine
    // the prune's statements then fell inside the counted window. After the
    // first passes, four ticks of an empty queue are counted.
    const COMPONENTS: [&str; 4] = ["scheduler", "events", "workflows", "maintenance"];
    loop {
        let health = supervisor.health();
        if COMPONENTS
            .iter()
            .all(|name| health.components.get(*name).is_some_and(|c| c.runs > 0))
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "a component did not make its first pass: {:#?}",
            health.components
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let from = Instant::now();
    let ticks = 4u32;
    tokio::time::sleep(tick * ticks).await;
    let to = Instant::now();
    supervisor.stop().await;
    let window: Vec<String> = statements
        .0
        .lock()
        .unwrap()
        .iter()
        .filter(|(at, _)| *at >= from && *at < to)
        .map(|(_, sql)| sql.clone())
        .collect();
    let written: Vec<&String> = window.iter().filter(|sql| writes(sql)).collect();
    let mut kinds: std::collections::BTreeMap<&str, usize> = Default::default();
    for sql in &written {
        *kinds.entry(sql.as_str()).or_default() += 1;
    }
    eprintln!(
        "{} statements in {ticks} ticks, {} write: {kinds:#?}",
        window.len(),
        written.len()
    );
    assert!(!window.is_empty(), "no statement was logged");
    // A tick boundary can fall inside the window: one renewal more at most.
    assert!(
        written.len() as u32 <= ticks + 1,
        "{} write statements in {ticks} ticks: {kinds:#?}",
        written.len()
    );
}

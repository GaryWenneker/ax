//! The orchestration service: what keeps agents running without a terminal.
//!
//! A long-running ax process (`ax mcp remote serve`, `ax server run`) starts
//! one [`Supervisor`] per project. The supervisor follows the module setting:
//! it starts the service when Agent orchestration is on and automatic start is
//! set, and stops it when either goes off. `ax schedule serve` runs the same
//! supervisor in the foreground, for diagnostics.
//!
//! One process per project holds the service lease (a row with an owner, an
//! expiry and a fencing token). Only the holder schedules, processes events,
//! advances workflows, recovers expired leases and claims runs; every other
//! process stands by and takes over when the lease expires. A Replica never
//! takes it.
//!
//! The work is split into components that never wait on each other:
//! scheduler, event processor, workflow engine, maintenance (recovery and
//! pruning), and a worker pool with a bounded number of slots. Each run
//! executes in its own task, so a long agent run never delays a fire time.
//! A component that fails or panics is retried with a bounded backoff and
//! counted in the health report; it never ends the service.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use sqlx::SqlitePool;
use tokio::task::JoinSet;

use crate::error::{Error, Result};
use crate::exec::{self, ContextProvider, ExecOptions, VendorAdapter};
use crate::runs::{self, now_ms, RunState};
use crate::settings::{Access, ModuleStatus};
use crate::store::Registry;
use crate::{events, schedule, sources, workflow};

/// The key of the one lease row of a project.
const LEASE_KEY: &str = "service";

/// How often a supervisor whose service is switched off reads the setting.
const OFF_POLL: Duration = Duration::from_millis(500);

/// How one supervisor runs. [`ServiceOptions::new`] holds the defaults.
#[derive(Clone)]
pub struct ServiceOptions {
    pub project_root: PathBuf,
    /// Who holds the lease: unique per process and project.
    pub owner: String,
    /// What hosts this service, for the status: `remote-mcp`, `server`, `cli`.
    pub host: String,
    /// How often the supervisor reads the module and renews the lease.
    pub tick: Duration,
    /// How often the scheduler, events and workflows run.
    pub component_every: Duration,
    /// How long the service lease is valid without a renewal.
    pub lease: Duration,
    /// How long a stop waits for running runs before it cancels them.
    pub shutdown_grace: Duration,
    /// Longest wait before a failing component is tried again.
    pub max_backoff: Duration,
    /// Longest a component step may take before it counts as failed.
    pub step_timeout: Duration,
    /// Where project context comes from.
    pub context: Option<Arc<dyn ContextProvider>>,
    /// A runtime that replaces the agents' own, for tests.
    pub runtime: Option<Arc<dyn VendorAdapter>>,
    /// Execution timing, as for a local worker. Its `enabled` and
    /// `default_timeout` are set from the module for every run.
    pub exec: ExecOptions,
    /// Fault injection for tests only: called at the start of every pass of
    /// the supervisor loop, so a test can make the supervisor task itself
    /// panic. Hosts leave it `None`.
    #[doc(hidden)]
    pub supervisor_fault: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl ServiceOptions {
    pub fn new(project_root: PathBuf, host: &str) -> Self {
        let owner = format!(
            "{host}-{}-{}",
            std::process::id(),
            &uuid::Uuid::new_v4().simple().to_string()[..8]
        );
        let mut exec = ExecOptions::local(&project_root, true);
        exec.worker = owner.clone();
        Self {
            project_root,
            owner,
            host: host.to_string(),
            tick: Duration::from_secs(2),
            component_every: Duration::from_secs(2),
            lease: Duration::from_secs(30),
            shutdown_grace: Duration::from_secs(30),
            max_backoff: Duration::from_secs(60),
            step_timeout: Duration::from_secs(120),
            context: None,
            runtime: None,
            exec,
            supervisor_fault: None,
        }
    }
}

/// What a component reports.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComponentHealth {
    pub runs: u64,
    pub last_ok_at: Option<i64>,
    pub last_error: Option<String>,
    pub last_error_at: Option<i64>,
    pub consecutive_failures: u32,
    /// Steps that panicked or timed out and were started again.
    pub restarts: u32,
    /// Longest step so far, in milliseconds.
    pub slowest_ms: u64,
}

/// The state of the service in this process.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum ServiceState {
    /// The module is off, or automatic start is off.
    Stopped { reason: String },
    /// Another process holds the lease, or this node is a Replica.
    Standby { reason: String },
    /// This process schedules and executes.
    Running { since: i64, fencing: i64 },
    /// Stopping: no claims, running runs get the grace period.
    Stopping,
}

/// What `status` shows about the service of this process.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    pub owner: String,
    pub host: String,
    pub service: ServiceState,
    pub slots: u32,
    pub busy: u32,
    pub components: BTreeMap<String, ComponentHealth>,
    pub updated_at: i64,
}

/// The row other processes see: who holds the service of this project.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LeaseHolder {
    pub owner: String,
    pub host: String,
    pub fencing: i64,
    pub expires_at: i64,
    pub started_at: i64,
    pub heartbeat_at: i64,
    /// The holder's last health report.
    pub health: serde_json::Value,
    /// The lease has not run out.
    pub live: bool,
}

/// The service lease of a project, or `None` when there is none (or no table).
pub async fn lease_holder(pool: &SqlitePool) -> Result<Option<LeaseHolder>> {
    if !crate::schema::has_tables(pool).await? {
        return Ok(None);
    }
    crate::schema::ensure_schema(pool).await?;
    let row: Option<(String, String, i64, i64, i64, i64, String)> = sqlx::query_as(
        "SELECT owner, host, fencing, expires_at, started_at, heartbeat_at, health
         FROM orch_service_lease WHERE key = ?1",
    )
    .bind(LEASE_KEY)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(
        |(owner, host, fencing, expires_at, started_at, heartbeat_at, health)| LeaseHolder {
            owner,
            host,
            fencing,
            expires_at,
            started_at,
            heartbeat_at,
            health: serde_json::from_str(&health).unwrap_or(serde_json::Value::Null),
            live: expires_at > now_ms(),
        },
    ))
}

/// Take the lease when it is free, expired, or already ours. Returns the new
/// fencing token, or `None` when another process holds it.
pub async fn acquire_lease(
    pool: &SqlitePool,
    owner: &str,
    host: &str,
    lease: Duration,
) -> Result<Option<i64>> {
    crate::schema::ensure_schema(pool).await?;
    let now = now_ms();
    let fencing: Option<i64> = sqlx::query_scalar(
        "INSERT INTO orch_service_lease
            (key, owner, host, fencing, expires_at, started_at, heartbeat_at, health)
         VALUES (?1, ?2, ?3, 1, ?4, ?5, ?5, '{}')
         ON CONFLICT(key) DO UPDATE SET
            owner = excluded.owner, host = excluded.host,
            fencing = orch_service_lease.fencing + 1,
            expires_at = excluded.expires_at, started_at = excluded.started_at,
            heartbeat_at = excluded.heartbeat_at
         WHERE orch_service_lease.expires_at < ?5 OR orch_service_lease.owner = excluded.owner
         RETURNING fencing",
    )
    .bind(LEASE_KEY)
    .bind(owner)
    .bind(host)
    .bind(now + lease.as_millis() as i64)
    .bind(now)
    .fetch_optional(pool)
    .await?;
    Ok(fencing)
}

/// Extend the lease. `Ok(false)`: it is no longer ours.
pub async fn renew_lease(
    pool: &SqlitePool,
    owner: &str,
    fencing: i64,
    lease: Duration,
    health: &str,
) -> Result<bool> {
    let now = now_ms();
    let updated = sqlx::query(
        "UPDATE orch_service_lease SET expires_at = ?1, heartbeat_at = ?2, health = ?3
         WHERE key = ?4 AND owner = ?5 AND fencing = ?6",
    )
    .bind(now + lease.as_millis() as i64)
    .bind(now)
    .bind(health)
    .bind(LEASE_KEY)
    .bind(owner)
    .bind(fencing)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(updated == 1)
}

/// Give the lease up, so another process can take it at once.
pub async fn release_lease(pool: &SqlitePool, owner: &str, fencing: i64) -> Result<()> {
    sqlx::query(
        "UPDATE orch_service_lease SET expires_at = 0 WHERE key = ?1 AND owner = ?2 AND fencing = ?3",
    )
    .bind(LEASE_KEY)
    .bind(owner)
    .bind(fencing)
    .execute(pool)
    .await?;
    Ok(())
}

/// This machine's replication role, from the machine store. `Ok(None)`: no
/// replication is set up. A read error is an error: the caller then does not
/// execute (it cannot prove it is not a Replica).
pub async fn replication_role(global: &SqlitePool) -> Result<Option<String>> {
    let found = sqlx::query_scalar::<_, String>(
        "SELECT role FROM local_replication_status WHERE singleton = 1",
    )
    .fetch_optional(global)
    .await;
    match found {
        Ok(role) => Ok(role),
        Err(sqlx::Error::Database(error)) if error.message().contains("no such table") => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Ok only on a node that is proven not to be a Replica (SPEC-03 S4, N4):
/// no replication is set up, or this node is the Primary. A Replica is
/// refused, and so is a role that cannot be read (fail closed). Every path
/// that executes a run in this process asks it first: the service, `ax
/// schedule serve --once`, and a run started here by `ax agent run` or `ax
/// run replay` (review 12 RD-2).
pub async fn require_primary(registry: &Registry) -> Result<()> {
    match replication_role(registry.global()).await {
        Ok(Some(role)) if role.eq_ignore_ascii_case("replica") => Err(Error::Disabled(
            "this node is a Replica: the Primary schedules and executes".into(),
        )),
        Ok(_) => Ok(()),
        Err(error) => Err(Error::Disabled(format!(
            "the replication role cannot be read ({error}); nothing runs until it can"
        ))),
    }
}

/// What is shared between the supervisor and its components.
struct Shared {
    registry: Registry,
    options: ServiceOptions,
    /// True while this process holds the lease and the module allows work.
    leading: AtomicBool,
    /// True once a stop was asked for: components end.
    stopping: AtomicBool,
    health: Mutex<Health>,
    /// Woken when a run ends, so workflows move on without waiting a tick.
    run_ended: tokio::sync::Notify,
    /// True once the worker pool has stopped claiming and drained its runs.
    /// The lease is released only after that, so a run claimed while a stop
    /// arrives is never left running without the service lease.
    pool_done: AtomicBool,
    /// True once this process fired the startup schedules.
    startup_fired: AtomicBool,
}

impl Shared {
    fn pool(&self) -> Result<&SqlitePool> {
        self.registry
            .project()
            .ok_or_else(|| Error::Invalid("no project store is open".into()))
    }

    fn set_state(&self, state: ServiceState) {
        let mut health = self.health.lock().unwrap_or_else(|e| e.into_inner());
        if health.service != state {
            tracing_line(&self.options, &format!("service: {state:?}"));
        }
        health.service = state;
        health.updated_at = now_ms();
    }

    fn record(&self, name: &str, outcome: std::result::Result<u64, String>, restarted: bool) {
        let mut health = self.health.lock().unwrap_or_else(|e| e.into_inner());
        let entry = health.components.entry(name.to_string()).or_default();
        entry.runs += 1;
        match outcome {
            Ok(ms) => {
                entry.last_ok_at = Some(now_ms());
                entry.consecutive_failures = 0;
                entry.slowest_ms = entry.slowest_ms.max(ms);
            }
            Err(error) => {
                entry.last_error = Some(error);
                entry.last_error_at = Some(now_ms());
                entry.consecutive_failures = entry.consecutive_failures.saturating_add(1);
            }
        }
        if restarted {
            entry.restarts = entry.restarts.saturating_add(1);
        }
    }
}

/// One line on stderr for a change a person would want to see in the log.
fn tracing_line(options: &ServiceOptions, text: &str) {
    eprintln!(
        "ax orchestration [{}] {}: {text}",
        options.project_root.display(),
        options.host
    );
}

/// A running supervisor. Call [`Supervisor::stop`]: dropping it aborts its
/// tasks without a grace period, the release of the lease or the stop of the
/// process groups (runs then end as `unknown_outcome` through recovery).
pub struct Supervisor {
    shared: Arc<Shared>,
    tasks: JoinSet<()>,
    stop: Arc<tokio::sync::watch::Sender<bool>>,
}

/// Asks a supervisor to stop, from anywhere (a signal handler, for example).
#[derive(Clone)]
pub struct Stopper {
    shared: Arc<Shared>,
    stop: Arc<tokio::sync::watch::Sender<bool>>,
}

impl Stopper {
    /// No new claims from now on; the supervisor drains and releases its lease.
    pub fn signal(&self) {
        self.shared.stopping.store(true, Ordering::SeqCst);
        let _ = self.stop.send(true);
    }
}

impl Supervisor {
    /// Start the supervisor and its components for one project.
    pub fn start(registry: Registry, options: ServiceOptions) -> Self {
        let health = Health {
            owner: options.owner.clone(),
            host: options.host.clone(),
            service: ServiceState::Stopped {
                reason: "starting".into(),
            },
            slots: 0,
            busy: 0,
            components: BTreeMap::new(),
            updated_at: now_ms(),
        };
        let shared = Arc::new(Shared {
            registry,
            options,
            leading: AtomicBool::new(false),
            stopping: AtomicBool::new(false),
            health: Mutex::new(health),
            run_ended: tokio::sync::Notify::new(),
            pool_done: AtomicBool::new(false),
            startup_fired: AtomicBool::new(false),
        });
        let (stop, stopped) = tokio::sync::watch::channel(false);
        let mut tasks = JoinSet::new();
        tasks.spawn(supervise_restarting(shared.clone(), stopped.clone()));
        tasks.spawn(component(
            shared.clone(),
            stopped.clone(),
            "scheduler",
            scheduler_step,
        ));
        tasks.spawn(component(
            shared.clone(),
            stopped.clone(),
            "events",
            events_step,
        ));
        tasks.spawn(component(
            shared.clone(),
            stopped.clone(),
            "workflows",
            workflows_step,
        ));
        tasks.spawn(component(
            shared.clone(),
            stopped.clone(),
            "maintenance",
            maintenance_step,
        ));
        tasks.spawn(worker_pool(shared.clone(), stopped));
        Self {
            shared,
            tasks,
            stop: Arc::new(stop),
        }
    }

    /// A handle that asks this supervisor to stop.
    pub fn stopper(&self) -> Stopper {
        Stopper {
            shared: self.shared.clone(),
            stop: self.stop.clone(),
        }
    }

    /// A handle that reads this supervisor's health, for a host that answers
    /// `/health` while the supervisor runs.
    pub fn health_handle(&self) -> HealthHandle {
        HealthHandle(self.shared.clone())
    }

    /// The health of this process's service.
    pub fn health(&self) -> Health {
        self.shared
            .health
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Stop: no new claims; running runs get the grace period and are then
    /// stopped (their process groups stopped): a workflow node's run ends as
    /// a restart ends it (`interrupted` or `unknown_outcome`), any other run
    /// is cancelled; the lease is released.
    pub async fn stop(self) {
        self.stopper().signal();
        self.join().await;
    }

    /// Wait until a signalled supervisor has drained and stopped.
    pub async fn join(mut self) {
        while self.tasks.join_next().await.is_some() {}
    }
}

/// Reads one supervisor's health from memory; no database is read.
#[derive(Clone)]
pub struct HealthHandle(Arc<Shared>);

impl HealthHandle {
    pub fn get(&self) -> Health {
        self.0
            .health
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

/// What the supervisor loop knows that must outlive a panic of the loop: the
/// lease it holds and whether the module was on at its last pass.
#[derive(Default)]
struct Memory {
    lease: Held,
    was_enabled: Option<bool>,
}

/// Ends a spawned task when dropped, so a supervisor that is dropped without a
/// stop leaves no loop running on behind it.
struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Runs the supervisor loop and starts it again after a panic of the loop
/// itself (AOO-03-14). The lease and the module state are kept across the
/// restart, so the lease stays with this process and is renewed again; while
/// the loop is down this process does not lead.
async fn supervise_restarting(shared: Arc<Shared>, stopped: tokio::sync::watch::Receiver<bool>) {
    let memory = Arc::new(tokio::sync::Mutex::new(Memory::default()));
    let mut panics: u32 = 0;
    loop {
        let guard = memory.clone().lock_owned().await;
        let started = tokio::time::Instant::now();
        let mut task = AbortOnDrop(tokio::spawn(supervise(
            shared.clone(),
            stopped.clone(),
            guard,
        )));
        match (&mut task.0).await {
            Ok(()) => return,
            Err(error) if error.is_panic() => {
                shared.leading.store(false, Ordering::SeqCst);
                shared.record(
                    "supervisor",
                    Err(format!("the supervisor loop panicked: {error}")),
                    true,
                );
                tracing_line(
                    &shared.options,
                    "the supervisor loop panicked; it is started again",
                );
                // A loop that ran a while before it panicked starts again at
                // once; one that panics again and again waits longer each time.
                if started.elapsed() > shared.options.max_backoff {
                    panics = 0;
                }
                panics = panics.saturating_add(1);
                let wait = backoff(shared.options.tick, panics - 1, shared.options.max_backoff);
                // A stop asked for meanwhile does not wait: the loop starts
                // again at once and goes to the drain.
                let mut stop = stopped.clone();
                if !shared.stopping.load(Ordering::SeqCst) {
                    tokio::select! {
                        _ = stop.changed() => {}
                        _ = tokio::time::sleep(wait) => {}
                    }
                }
            }
            // Cancelled: the runtime is shutting down.
            Err(_) => return,
        }
    }
}

/// Follows the module and the lease: starts and stops the service.
async fn supervise(
    shared: Arc<Shared>,
    mut stopped: tokio::sync::watch::Receiver<bool>,
    mut memory: tokio::sync::OwnedMutexGuard<Memory>,
) {
    let Memory { lease, was_enabled } = &mut *memory;
    loop {
        // A loop started again after a stop was asked for goes straight to
        // the drain below.
        if shared.stopping.load(Ordering::SeqCst) {
            break;
        }
        if let Some(fault) = &shared.options.supervisor_fault {
            fault();
        }
        let module = shared.registry.module();
        let wanted = module.enabled && module.machine.auto_start;
        // Switched off: what waits is cancelled and what runs is asked to stop.
        if *was_enabled == Some(true) && !module.enabled && lease.fencing.is_some() {
            if let Ok(pool) = shared.pool() {
                let reason = module.reason.clone().unwrap_or_else(|| "turned off".into());
                match runs::stop_for_disable(pool, &reason).await {
                    Ok(report) => tracing_line(
                        &shared.options,
                        &format!(
                            "{reason}: {} waiting runs cancelled, {} running runs asked to stop",
                            report.cancelled.len(),
                            report.stopping.len()
                        ),
                    ),
                    Err(error) => shared.record("supervisor", Err(error.to_string()), false),
                }
            }
        }
        *was_enabled = Some(module.enabled);
        let next = if !wanted {
            shared.leading.store(false, Ordering::SeqCst);
            lease.release(&shared).await;
            ServiceState::Stopped {
                reason: if module.enabled {
                    "automatic start is off (orchestration.autoStart)".into()
                } else {
                    module
                        .reason
                        .clone()
                        .unwrap_or_else(|| "agent orchestration is off".into())
                },
            }
        } else {
            let state = lead(&shared, lease).await;
            shared.leading.store(
                matches!(state, ServiceState::Running { .. }),
                Ordering::SeqCst,
            );
            state
        };
        shared.set_state(next);
        // While the service is switched off nothing is renewed, so the setting
        // is read more often: a module turned on again runs within half a second
        // instead of a whole tick.
        let wait = if wanted {
            shared.options.tick
        } else {
            shared.options.tick.min(OFF_POLL)
        };
        tokio::select! {
            _ = stopped.changed() => break,
            _ = tokio::time::sleep(wait) => {}
        }
    }
    // Stopping: the worker pool drains while the lease is still renewed, so no
    // other process takes over before the runs here have ended.
    shared.leading.store(false, Ordering::SeqCst);
    shared.set_state(ServiceState::Stopping);
    if lease.fencing.is_some() {
        let deadline =
            // The pool's own drain: grace, cancel, 15 s for the executors to
            // stop their groups. The extra margin covers reaching the drain
            // (a claim in progress) and the cancel writes.
            tokio::time::Instant::now() + shared.options.shutdown_grace + Duration::from_secs(30);
        while !shared.pool_done.load(Ordering::SeqCst) && tokio::time::Instant::now() < deadline {
            lease.renew(&shared).await;
            tokio::time::sleep(shared.options.tick.min(Duration::from_millis(500))).await;
        }
        lease.release(&shared).await;
    }
    shared.set_state(ServiceState::Stopped {
        reason: "stopped".into(),
    });
}

/// The service lease as this process holds it.
#[derive(Default)]
struct Held {
    fencing: Option<i64>,
    /// When the lease was last renewed (or taken).
    renewed_at: Option<tokio::time::Instant>,
    since: Option<i64>,
}

impl Held {
    async fn renew(&mut self, shared: &Shared) -> Option<std::result::Result<bool, String>> {
        let fencing = self.fencing?;
        let pool = shared.pool().ok()?;
        let options = &shared.options;
        let health =
            serde_json::to_string(&*shared.health.lock().unwrap_or_else(|e| e.into_inner()))
                .unwrap_or_else(|_| "{}".into());
        let result = renew_lease(pool, &options.owner, fencing, options.lease, &health)
            .await
            .map_err(|e| e.to_string());
        if let Ok(true) = result {
            self.renewed_at = Some(tokio::time::Instant::now());
        }
        Some(result)
    }

    async fn release(&mut self, shared: &Shared) {
        if let (Some(held), Ok(pool)) = (self.fencing.take(), shared.pool()) {
            let _ = release_lease(pool, &shared.options.owner, held).await;
        }
        self.renewed_at = None;
        self.since = None;
    }

    /// Still safely ours: renewed within the lease, with a margin of two ticks.
    fn fresh(&self, shared: &Shared) -> bool {
        let margin = shared.options.tick.saturating_mul(2);
        self.renewed_at
            .is_some_and(|at| at.elapsed() + margin < shared.options.lease)
    }
}

/// Take or keep the lease, and say what this process may do now.
async fn lead(shared: &Shared, lease: &mut Held) -> ServiceState {
    // Primary-only: a Replica never schedules or executes.
    match replication_role(shared.registry.global()).await {
        Ok(Some(role)) if role.eq_ignore_ascii_case("replica") => {
            lease.release(shared).await;
            return ServiceState::Standby {
                reason: "this node is a Replica: the Primary schedules and executes".into(),
            };
        }
        Ok(_) => {}
        // Not proven to be no Replica: do nothing, but keep the lease (a
        // passing read error must not hand the service to another process
        // and back, which would fire startup schedules again).
        Err(error) => {
            let _ = lease.renew(shared).await;
            return ServiceState::Standby {
                reason: format!(
                    "the replication role cannot be read ({error}); nothing runs until it can"
                ),
            };
        }
    }
    let options = &shared.options;
    if let Some(fencing) = lease.fencing {
        match lease.renew(shared).await {
            Some(Ok(true)) => {}
            Some(Ok(false)) => {
                tracing_line(
                    options,
                    "the service lease was taken over; this process stands by",
                );
                lease.fencing = None;
                lease.renewed_at = None;
                lease.since = None;
                return standby_elsewhere(shared).await;
            }
            // A database error: keep leading only while the last renewal is
            // safely inside the lease, so two processes never lead at once.
            Some(Err(error)) => {
                shared.record("lease", Err(error), false);
                if !lease.fresh(shared) {
                    return ServiceState::Standby {
                        reason: "the service lease cannot be renewed (database errors)".into(),
                    };
                }
            }
            None => {}
        }
        return ServiceState::Running {
            since: lease.since.unwrap_or_else(now_ms),
            fencing,
        };
    }
    let Ok(pool) = shared.pool() else {
        return ServiceState::Standby {
            reason: "no project store".into(),
        };
    };
    match acquire_lease(pool, &options.owner, &options.host, options.lease).await {
        Ok(Some(fencing)) => {
            lease.fencing = Some(fencing);
            lease.renewed_at = Some(tokio::time::Instant::now());
            lease.since = Some(now_ms());
            let _ = lease.renew(shared).await;
            ServiceState::Running {
                since: lease.since.unwrap_or_else(now_ms),
                fencing,
            }
        }
        Ok(None) => standby_elsewhere(shared).await,
        Err(error) => {
            shared.record("lease", Err(error.to_string()), false);
            ServiceState::Standby {
                reason: "the service lease cannot be read (database error)".into(),
            }
        }
    }
}

async fn standby_elsewhere(shared: &Shared) -> ServiceState {
    let reason = match shared.pool().map(lease_holder) {
        Ok(future) => match future.await {
            Ok(Some(holder)) if holder.live => {
                format!("the service runs in {} ({})", holder.owner, holder.host)
            }
            _ => "the lease is held elsewhere".into(),
        },
        Err(_) => "no project store".into(),
    };
    ServiceState::Standby { reason }
}

type Step =
    fn(Arc<Shared>) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send>>;

/// Run one component: a step every `component_every` while this process
/// leads. A failed, timed-out or panicking step is recorded and tried again
/// after a backoff that doubles up to `max_backoff`.
async fn component(
    shared: Arc<Shared>,
    mut stopped: tokio::sync::watch::Receiver<bool>,
    name: &'static str,
    step: Step,
) {
    let every = shared.options.component_every;
    let mut wait = Duration::ZERO;
    loop {
        tokio::select! {
            _ = stopped.changed() => return,
            _ = tokio::time::sleep(wait) => {}
        }
        if shared.stopping.load(Ordering::SeqCst) {
            return;
        }
        if !shared.leading.load(Ordering::SeqCst) {
            wait = every;
            continue;
        }
        let started = std::time::Instant::now();
        let mut task = tokio::spawn(step(shared.clone()));
        let outcome = tokio::select! {
            // A stop does not wait for a slow step.
            _ = stopped.changed() => {
                task.abort();
                return;
            }
            outcome = tokio::time::timeout(shared.options.step_timeout, &mut task) => outcome,
        };
        if outcome.is_err() {
            // Timed out: end it, so it cannot run on next to the next step.
            task.abort();
        }
        let elapsed = started.elapsed().as_millis() as u64;
        let (result, restarted) = match outcome {
            Ok(Ok(Ok(()))) => (Ok(elapsed), false),
            // Switched off between the check and the step: nothing to do.
            Ok(Ok(Err(Error::Disabled(_)))) => (Ok(elapsed), false),
            Ok(Ok(Err(error))) => (Err(error.to_string()), false),
            Ok(Err(panic)) => (Err(format!("the step panicked: {panic}")), true),
            Err(_) => (
                Err(format!(
                    "the step took longer than {} s",
                    shared.options.step_timeout.as_secs()
                )),
                true,
            ),
        };
        let failed = result.is_err();
        shared.record(name, result, restarted);
        wait = if failed {
            let failures = shared
                .health
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .components
                .get(name)
                .map_or(1, |c| c.consecutive_failures);
            backoff(every, failures, shared.options.max_backoff)
        } else {
            every
        };
    }
}

/// `every` doubled for each failure in a row, at most `max`.
pub fn backoff(every: Duration, failures: u32, max: Duration) -> Duration {
    let factor = 1u32 << failures.min(16);
    every.saturating_mul(factor).min(max).max(every)
}

fn scheduler_step(
    shared: Arc<Shared>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send>> {
    Box::pin(async move {
        let registry = &shared.registry;
        // Startup schedules fire once per service start of this process.
        let fencing = match &shared
            .health
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .service
        {
            ServiceState::Running { fencing, .. } => Some(*fencing),
            _ => None,
        };
        let pool = shared.pool()?;
        if let Some(fencing) = fencing {
            // Startup schedules fire once per service start (this process),
            // whatever happens to its lease. The mark is claimed first, in one
            // statement, so a failure afterwards never fires them twice.
            // The process-local mark keeps a lease handed back and forth from
            // firing them again here; the shared flag keeps a process that
            // fired them from firing them twice after a restart of its task.
            let _ = fencing;
            if !shared.startup_fired.load(Ordering::SeqCst)
                && runs::claim_flag(pool, "service.startup_fired", &shared.options.owner).await?
            {
                shared.startup_fired.store(true, Ordering::SeqCst);
                schedule::fire_startup(registry).await?;
            }
        }
        schedule::tick(registry, now_ms()).await.map(|_| ())
    })
}

fn events_step(
    shared: Arc<Shared>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send>> {
    Box::pin(async move {
        let pool = shared.pool()?;
        // Switched off since this process last saw the module: no source is
        // read, so a change made while off never becomes an event that
        // waits for the switch-on (SPEC-09 C11, U8).
        shared.registry.require(Access::Execute)?;
        // Switched off and on since the last look: what changed meanwhile
        // starts nothing (SPEC-09 C11).
        sources::resume_after_enable(pool, shared.registry.module().enabled_at).await?;
        sources::poll(pool, &shared.options.project_root).await?;
        events::process(&shared.registry).await.map(|_| ())
    })
}

fn workflows_step(
    shared: Arc<Shared>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send>> {
    Box::pin(async move { workflow::advance_all(&shared.registry).await.map(|_| ()) })
}

fn maintenance_step(
    shared: Arc<Shared>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send>> {
    Box::pin(async move {
        let pool = shared.pool()?;
        // An expired lease is recorded as interrupted or unknown_outcome: it is
        // never started again by itself.
        for run in runs::recover_expired(pool).await? {
            // The process that held it is gone: stop what it left running here.
            // Best effort per run: the run is recorded already, and a failure
            // here must not leave the other runs' processes alone.
            if let Err(error) = exec::stop_orphan(pool, &run.id).await {
                shared.record(
                    "maintenance",
                    Err(format!("run {}: {error}", run.id)),
                    false,
                );
            }
        }
        // A group whose stop was cut off (the step aborted, or the stop
        // failed) after its run was recovered is still recorded: stop it now.
        for run_id in exec::recorded_orphans(pool).await? {
            if let Err(error) = exec::stop_orphan(pool, &run_id).await {
                shared.record("maintenance", Err(format!("run {run_id}: {error}")), false);
            }
        }
        runs::recover_stranded(&shared.registry).await?;
        let module = shared.registry.module();
        runs::cancel_stale_queued(pool, module.enabled_at).await?;
        runs::prune_if_due(pool).await?;
        Ok(())
    })
}

/// The worker pool: as many runs at once as the module allows, each in its
/// own task. Claims stop while every slot is taken (backpressure), while this
/// process does not lead, and once a stop was asked for.
async fn worker_pool(shared: Arc<Shared>, mut stopped: tokio::sync::watch::Receiver<bool>) {
    let mut running: JoinSet<Result<runs::Run>> = JoinSet::new();
    let idle = Duration::from_millis(500);
    let mut failures: u32 = 0;
    loop {
        // Collect finished runs.
        while let Some(done) = running.try_join_next() {
            if let Err(panic) = done {
                shared.record(
                    "workers",
                    Err(format!("a run task panicked: {panic}")),
                    true,
                );
            }
            shared.run_ended.notify_waiters();
        }
        let module = shared.registry.module();
        let slots = module.max_concurrency;
        {
            let mut health = shared.health.lock().unwrap_or_else(|e| e.into_inner());
            health.slots = slots;
            health.busy = running.len() as u32;
        }
        if *stopped.borrow() || shared.stopping.load(Ordering::SeqCst) {
            break;
        }
        let may_claim = shared.leading.load(Ordering::SeqCst)
            && module.require(Access::Execute).is_ok()
            && (running.len() as u32) < slots;
        let mut claimed = false;
        if may_claim {
            match claim(&shared, &module).await {
                Ok(Some((run, runtime))) => {
                    claimed = true;
                    failures = 0;
                    let shared_run = shared.clone();
                    running.spawn(async move { execute(shared_run, run, runtime, module).await });
                }
                Ok(None) => failures = 0,
                Err(error) => {
                    failures = failures.saturating_add(1);
                    shared.record("workers", Err(error.to_string()), false);
                }
            }
        }
        if claimed {
            // Look for the next queued run at once, up to the slot limit.
            continue;
        }
        let wait = if failures > 0 {
            backoff(idle, failures, shared.options.max_backoff)
        } else {
            idle
        };
        tokio::select! {
            _ = stopped.changed() => {}
            _ = tokio::time::sleep(wait) => {}
            Some(done) = running.join_next(), if !running.is_empty() => {
                if let Err(panic) = done {
                    shared.record("workers", Err(format!("a run task panicked: {panic}")), true);
                }
                shared.run_ended.notify_waiters();
            }
        }
    }
    drain(&shared, &mut running).await;
    shared.pool_done.store(true, Ordering::SeqCst);
}

/// Claim one queued run within the project's maximum.
async fn claim(
    shared: &Shared,
    module: &ModuleStatus,
) -> Result<Option<(runs::Run, Arc<dyn VendorAdapter>)>> {
    let pool = shared.pool()?;
    let exec = &shared.options.exec;
    runs::cancel_stale_queued(pool, module.enabled_at).await?;
    let max = Some(i64::from(module.max_concurrency));
    let Some(run) = runs::claim_next_within(
        pool,
        &shared.options.owner,
        exec.lease.as_millis() as i64,
        max,
    )
    .await?
    else {
        return Ok(None);
    };
    let runtime: Arc<dyn VendorAdapter> = match &shared.options.runtime {
        Some(runtime) => runtime.clone(),
        None => match run.vendor.as_deref().map(exec::runtime_for) {
            Some(Ok(runtime)) => Arc::from(runtime),
            Some(Err(error)) => {
                exec::fail_claimed(&shared.registry, &run, &format!("blocked: {error}")).await?;
                return Ok(None);
            }
            None => {
                exec::fail_claimed(
                    &shared.registry,
                    &run,
                    "blocked: the agent names no vendor and no default runtime is set",
                )
                .await?;
                return Ok(None);
            }
        },
    };
    Ok(Some((run, runtime)))
}

async fn execute(
    shared: Arc<Shared>,
    run: runs::Run,
    runtime: Arc<dyn VendorAdapter>,
    module: ModuleStatus,
) -> Result<runs::Run> {
    let mut options = shared.options.exec.clone();
    options.worker = shared.options.owner.clone();
    options.default_timeout = Duration::from_secs(module.machine.default_timeout_secs);
    options.context = shared.options.context.clone();
    exec::execute(&shared.registry, run, runtime.as_ref(), &options).await
}

/// A stop: wait for running runs up to the grace period, then ask them to
/// stop (their executors stop the process groups) and wait for that.
async fn drain(shared: &Shared, running: &mut JoinSet<Result<runs::Run>>) {
    if running.is_empty() {
        return;
    }
    let grace = shared.options.shutdown_grace;
    tracing_line(
        &shared.options,
        &format!(
            "stopping: {} running runs get {} s to finish",
            running.len(),
            grace.as_secs()
        ),
    );
    let deadline = tokio::time::Instant::now() + grace;
    while !running.is_empty() && tokio::time::Instant::now() < deadline {
        tokio::select! {
            _ = running.join_next() => {}
            _ = tokio::time::sleep_until(deadline) => {}
        }
    }
    if !running.is_empty() {
        if let Ok(pool) = shared.pool() {
            // A workflow node's run ends as a restart ends it, so its node
            // retries or fails with "interrupted by a restart" instead of
            // cancelling the whole workflow (SPEC-10 U6, scenario 9).
            let _ = runs::stop_workflow_runs_for_service(pool, &shared.options.owner).await;
            if let Ok(mine) = runs::active_of(pool, &shared.options.owner).await {
                for id in mine {
                    let _ = runs::cancel(pool, &id, "ax (service stopping)").await;
                }
            }
        }
        // The executors see `cancelling` at their next poll and stop the group.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        while !running.is_empty() && tokio::time::Instant::now() < deadline {
            tokio::select! {
                _ = running.join_next() => {}
                _ = tokio::time::sleep_until(deadline) => {}
            }
        }
        // Whatever is left loses its task; its lease expires and recovery
        // records `unknown_outcome`. It is not run again by itself.
        running.abort_all();
    }
    let mut health = shared.health.lock().unwrap_or_else(|e| e.into_inner());
    health.busy = 0;
}

/// The state of the runs an owner holds, for tests and status.
pub async fn held_by(pool: &SqlitePool, owner: &str) -> Result<Vec<(String, RunState)>> {
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT id, state FROM orch_runs WHERE lease_owner = ?1")
            .bind(owner)
            .fetch_all(pool)
            .await?;
    rows.into_iter()
        .map(|(id, state)| Ok((id, RunState::parse(&state)?)))
        .collect()
}

/// What one diagnostic pass did.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PassReport {
    pub recovered: Vec<String>,
    pub requeued: Vec<String>,
    pub scheduled: Vec<String>,
    pub from_events: Vec<String>,
    pub finished: Vec<(String, String)>,
}

/// One pass of every component in the foreground (`ax schedule serve
/// --once`): recovery, the scheduler, events, workflows, then the queued runs
/// up to the concurrency limit, in parallel, until the queue is empty. Takes
/// the service lease for the pass, so it never runs next to a live service.
pub async fn run_once(registry: Registry, options: ServiceOptions) -> Result<PassReport> {
    let module = registry.require(Access::Execute)?;
    require_primary(&registry).await?;
    let pool = registry
        .project()
        .ok_or_else(|| Error::Invalid("no project store is open".into()))?
        .clone();
    let Some(fencing) = acquire_lease(&pool, &options.owner, &options.host, options.lease).await?
    else {
        let holder = lease_holder(&pool).await?;
        return Err(Error::Invalid(format!(
            "the orchestration service runs in {}; a pass would run next to it",
            holder.map_or_else(
                || "another process".into(),
                |h| format!("{} ({})", h.owner, h.host)
            )
        )));
    };
    // The lease is renewed for as long as the pass runs.
    let renewer = {
        let (pool, owner, lease) = (pool.clone(), options.owner.clone(), options.lease);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(lease / 3).await;
                // A transient error is retried at the next interval; only a
                // lease that is no longer ours ends the renewal.
                if let Ok(false) = renew_lease(&pool, &owner, fencing, lease, "{}").await {
                    break;
                }
            }
        })
    };
    let result = pass(&registry, &options, &pool, &module).await;
    renewer.abort();
    release_lease(&pool, &options.owner, fencing).await?;
    result
}

async fn pass(
    registry: &Registry,
    options: &ServiceOptions,
    pool: &SqlitePool,
    module: &ModuleStatus,
) -> Result<PassReport> {
    let mut report = PassReport::default();
    for run in runs::recover_expired(pool).await? {
        let _ = exec::stop_orphan(pool, &run.id).await;
        report.recovered.push(run.id);
    }
    for run_id in exec::recorded_orphans(pool).await? {
        let _ = exec::stop_orphan(pool, &run_id).await;
    }
    report.requeued = runs::recover_stranded(registry).await?;
    runs::cancel_stale_queued(pool, module.enabled_at).await?;
    // A pass is not a service start: it fires the startup schedules only
    // while no service or earlier pass has claimed them (SPEC-09 G6, U9).
    if runs::claim_unset_flag(pool, "service.startup_fired", &options.owner).await? {
        for run in schedule::fire_startup(registry).await? {
            report.scheduled.push(run.id);
        }
    }
    for run in schedule::tick(registry, now_ms()).await? {
        report.scheduled.push(run.id);
    }
    sources::resume_after_enable(pool, module.enabled_at).await?;
    sources::poll(pool, &options.project_root).await?;
    for run in events::process(registry).await? {
        report.from_events.push(run.id);
    }
    workflow::advance_all(registry).await?;
    let shared = Arc::new(Shared {
        registry: registry.clone(),
        options: options.clone(),
        leading: AtomicBool::new(true),
        stopping: AtomicBool::new(false),
        health: Mutex::new(Health {
            owner: options.owner.clone(),
            host: options.host.clone(),
            service: ServiceState::Stopping,
            slots: module.max_concurrency,
            busy: 0,
            components: BTreeMap::new(),
            updated_at: now_ms(),
        }),
        run_ended: tokio::sync::Notify::new(),
        pool_done: AtomicBool::new(false),
        startup_fired: AtomicBool::new(false),
    });
    let mut running: JoinSet<Result<runs::Run>> = JoinSet::new();
    let mut failure: Option<Error> = None;
    'pass: loop {
        while (running.len() as u32) < module.max_concurrency {
            match claim(&shared, module).await {
                Ok(Some((run, runtime))) => {
                    let shared = shared.clone();
                    let module = module.clone();
                    running.spawn(async move { execute(shared, run, runtime, module).await });
                }
                Ok(None) => break,
                Err(error) => {
                    failure = Some(error);
                    break 'pass;
                }
            }
        }
        let Some(done) = running.join_next().await else {
            break;
        };
        if let Ok(Ok(run)) = done {
            report
                .finished
                .push((run.id.clone(), run.state.as_str().to_string()));
        }
        if let Err(error) = workflow::advance_all(registry).await {
            failure = Some(error);
            break;
        }
    }
    // Never return with runs still going: they finish within the grace
    // period, or are stopped with their process groups.
    drain(&shared, &mut running).await;
    if let Some(error) = failure {
        return Err(error);
    }
    Ok(report)
}

/// The orchestration service as MCP `workers` shows it: the live lease
/// holder of this project, and the workers that hold a claim on an active
/// run among the newest `recent` runs.
pub struct Workers {
    pub service: Option<LeaseHolder>,
    pub claims: std::collections::BTreeSet<String>,
}

pub async fn workers(pool: &SqlitePool, recent: i64) -> Result<Workers> {
    let active = runs::list_runs(pool, None, None, recent).await?;
    let claims = active
        .iter()
        .filter(|run| run.state.is_active())
        .filter_map(|run| run.lease_owner.clone())
        .collect();
    // The worker is the orchestration service that holds this project's
    // lease, as it reported itself; none when no service runs.
    let service = lease_holder(pool).await?.filter(|holder| holder.live);
    Ok(Workers { service, claims })
}

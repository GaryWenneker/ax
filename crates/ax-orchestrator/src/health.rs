//! The one health model of agent orchestration (SPEC-11 U5): MCP
//! `overview` and `health`, `ax worker health` and the admin's Overview read
//! it through [`read`]. Every field comes from runtime evidence:
//!
//! - `module`: the module status the caller resolved (settings).
//! - `service`: the service lease row (`orch_service_lease`): owner, host,
//!   fencing and the heartbeat age, measured from `heartbeat_at`.
//! - `components`: the scheduler, worker and other component heartbeats the
//!   lease holder last wrote into its lease (`service::Health`), with ages.
//! - `runtimes`: the runtime detection (`vendor::detect_runtimes`), cached
//!   for a minute per project.
//! - `database`: the recorded schema step, the busy errors this process met
//!   since it started, the size of the `-wal` file, and the last integrity
//!   incident ax-db recorded (`integrity.json` beside the database).
//! - `runs`: SQL counts over the whole run table (not a window of runs).
//!
//! With the module off nothing else is read (master N1): no table is
//! created, no runtime is detected.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Serialize;
use sqlx::SqlitePool;

use crate::error::{Error, Result};
use crate::runs::now_ms;
use crate::service::{self, ServiceState};
use crate::settings::ModuleStatus;
use crate::vendor::{self, Detection};

/// A component that failed this many times in a row makes the service not
/// ready.
pub const FAILING_AFTER: u32 = 3;

/// How long a runtime detection is reused.
const RUNTIMES_FRESH: std::time::Duration = std::time::Duration::from_secs(60);

/// The runs per state that count as waiting, queued or active.
pub(crate) const STATE_COUNTS_SQL: &str = "SELECT state, COUNT(*) FROM orch_runs
     WHERE state IN ('pending', 'queued', 'retrying', 'waiting_for_approval', 'preparing',
                     'running', 'cancelling')
     GROUP BY state";

/// Runs that never ran because something blocked them: they ended
/// cancelled or failed and their last change says `blocked: …`.
pub(crate) const BLOCKED_COUNT_SQL: &str = "SELECT COUNT(*) FROM orch_runs r
     WHERE r.state IN ('cancelled', 'failed')
       AND (SELECT message FROM orch_run_events
            WHERE run_id = r.id ORDER BY seq DESC LIMIT 1) LIKE 'blocked:%'";

/// The health of a project's orchestration.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrchestrationHealth {
    /// When this was read (milliseconds); every age is measured from it.
    pub checked_at: i64,
    /// Runs can execute here: every check below holds.
    pub ready: bool,
    /// Why not, one sentence each.
    pub blockers: Vec<String>,
    pub module: ModuleStatus,
    pub service: ServiceHealth,
    /// Per component of the lease holder: `scheduler`, `events`,
    /// `workflows`, `maintenance`, `workers`, `supervisor`.
    pub components: BTreeMap<String, ComponentAge>,
    pub runtimes: Option<RuntimeReadiness>,
    pub database: Option<DatabaseHealth>,
    pub runs: Option<RunCounts>,
    pub kill_switch: Option<bool>,
    /// Where each field comes from, in words.
    pub sources: BTreeMap<&'static str, &'static str>,
}

/// The service lease of the project.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceHealth {
    /// `running` (a live lease), `expired` (the holder stopped renewing),
    /// `none` (no lease was ever taken), or `not read` (the module is off).
    pub state: String,
    pub live: bool,
    pub owner: Option<String>,
    pub host: Option<String>,
    pub fencing: Option<i64>,
    pub started_at: Option<i64>,
    pub heartbeat_at: Option<i64>,
    pub heartbeat_age_ms: Option<i64>,
    pub expires_at: Option<i64>,
    /// Run slots of the holder and how many are busy, from its report.
    pub slots: Option<u64>,
    pub busy: Option<u64>,
}

/// One component's heartbeat as the lease holder reported it.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComponentAge {
    pub last_ok_at: Option<i64>,
    pub age_ms: Option<i64>,
    pub runs: u64,
    pub consecutive_failures: u32,
    pub restarts: u32,
    pub last_error: Option<String>,
    pub last_error_at: Option<i64>,
}

/// The runtimes found on this machine.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeReadiness {
    /// At least one runtime was found.
    pub ready: bool,
    pub checked_at: i64,
    pub found: Vec<Detection>,
}

/// The project database as orchestration uses it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseHealth {
    /// The last schema step the store recorded (`orch_schema_version`).
    pub schema_version: i64,
    /// The step this build needs.
    pub expected_version: i64,
    /// SQLITE_BUSY errors this process met since it started.
    pub busy_errors: u64,
    /// The size of the `-wal` file; `None` when there is none.
    pub wal_bytes: Option<u64>,
    /// The last integrity incident ax-db recorded, without the file path.
    pub incident: Option<serde_json::Value>,
}

/// Runs by what they wait for, counted over the whole run table.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunCounts {
    /// Pending, queued and retrying: what the workers will take.
    pub queue_depth: i64,
    pub pending: i64,
    pub queued: i64,
    pub retrying: i64,
    /// Preparing, running and cancelling.
    pub active: i64,
    pub waiting_for_approval: i64,
    /// Runs that never ran because something blocked them.
    pub blocked: i64,
}

/// What hosted services report, for HTTP `/health`: counts by state only.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServicesSummary {
    /// No hosted service has a failing component.
    pub ready: bool,
    pub running: u32,
    pub standby: u32,
    pub stopped: u32,
    pub stopping: u32,
    /// Services with a component that failed [`FAILING_AFTER`] times in a row.
    pub failing: u32,
}

/// The busy errors this process met since it started.
pub fn busy_errors() -> u64 {
    ax_utils::sqlite_busy::count()
}

/// Whether a service's own report shows a failing component.
fn failing(health: &service::Health) -> bool {
    health
        .components
        .values()
        .any(|component| component.consecutive_failures >= FAILING_AFTER)
}

/// The readiness of the services a process hosts, from their own reports
/// (no database read): `/health` answers with it.
pub fn services_summary(healths: &[service::Health]) -> ServicesSummary {
    let mut summary = ServicesSummary::default();
    for health in healths {
        match health.service {
            ServiceState::Running { .. } => summary.running += 1,
            ServiceState::Standby { .. } => summary.standby += 1,
            ServiceState::Stopped { .. } => summary.stopped += 1,
            ServiceState::Stopping => summary.stopping += 1,
        }
        if failing(health) {
            summary.failing += 1;
        }
    }
    summary.ready = summary.failing == 0;
    summary
}

/// The runtimes found for `root`, detected at most once a minute.
pub async fn runtimes(root: &Path) -> Result<RuntimeReadiness> {
    type Cached = BTreeMap<PathBuf, (std::time::Instant, RuntimeReadiness)>;
    static CACHE: std::sync::Mutex<Cached> = std::sync::Mutex::new(BTreeMap::new());
    {
        let cached = CACHE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((at, found)) = cached.get(root) {
            if at.elapsed() < RUNTIMES_FRESH {
                return Ok(found.clone());
            }
        }
    }
    let folder = root.to_path_buf();
    let found = tokio::task::spawn_blocking(move || vendor::detect_runtimes(&folder))
        .await
        .map_err(|error| Error::Storage(error.to_string()))??;
    let readiness = RuntimeReadiness {
        ready: !found.is_empty(),
        checked_at: now_ms(),
        found,
    };
    let mut cached = CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    // One entry per project; stale ones go when a new one is added.
    cached.retain(|_, (at, _)| at.elapsed() < RUNTIMES_FRESH);
    cached.insert(
        root.to_path_buf(),
        (std::time::Instant::now(), readiness.clone()),
    );
    Ok(readiness)
}

/// The service lease and the components its holder reported.
async fn lease(
    pool: &SqlitePool,
    at: i64,
) -> Result<(ServiceHealth, BTreeMap<String, ComponentAge>)> {
    let Some(holder) = service::lease_holder(pool).await? else {
        return Ok((
            ServiceHealth {
                state: "none".into(),
                ..ServiceHealth::default()
            },
            BTreeMap::new(),
        ));
    };
    let report = &holder.health;
    let number = |key: &str| report.get(key).and_then(serde_json::Value::as_u64);
    let mut components = BTreeMap::new();
    if let Some(reported) = report.get("components").and_then(|c| c.as_object()) {
        for (name, value) in reported {
            let field = |key: &str| value.get(key);
            let last_ok_at = field("lastOkAt").and_then(serde_json::Value::as_i64);
            components.insert(
                name.clone(),
                ComponentAge {
                    last_ok_at,
                    age_ms: last_ok_at.map(|ok| at - ok),
                    runs: field("runs").and_then(|v| v.as_u64()).unwrap_or(0),
                    consecutive_failures: field("consecutiveFailures")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u32,
                    restarts: field("restarts").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
                    last_error: field("lastError")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                    last_error_at: field("lastErrorAt").and_then(|v| v.as_i64()),
                },
            );
        }
    }
    let service = ServiceHealth {
        state: if holder.live { "running" } else { "expired" }.into(),
        live: holder.live,
        owner: Some(holder.owner.clone()),
        host: Some(holder.host.clone()),
        fencing: Some(holder.fencing),
        started_at: Some(holder.started_at),
        heartbeat_at: Some(holder.heartbeat_at),
        heartbeat_age_ms: Some(at - holder.heartbeat_at),
        expires_at: Some(holder.expires_at),
        slots: number("slots"),
        busy: number("busy"),
    };
    Ok((service, components))
}

/// The runs per waiting and active state, and the blocked ones.
pub async fn run_counts(pool: &SqlitePool) -> Result<RunCounts> {
    if !crate::schema::has_tables(pool).await? {
        return Ok(RunCounts::default());
    }
    let rows: Vec<(String, i64)> = sqlx::query_as(STATE_COUNTS_SQL).fetch_all(pool).await?;
    let mut counts = RunCounts::default();
    for (state, count) in rows {
        match state.as_str() {
            "pending" => counts.pending = count,
            "queued" => counts.queued = count,
            "retrying" => counts.retrying = count,
            "waiting_for_approval" => counts.waiting_for_approval = count,
            "preparing" | "running" | "cancelling" => counts.active += count,
            _ => {}
        }
    }
    counts.queue_depth = counts.pending + counts.queued + counts.retrying;
    counts.blocked = sqlx::query_scalar(BLOCKED_COUNT_SQL)
        .fetch_one(pool)
        .await?;
    Ok(counts)
}

/// The database file of a pool; `None` for a database in memory.
fn database_file(pool: &SqlitePool) -> Option<PathBuf> {
    let options = pool.connect_options();
    let file = options.get_filename();
    let text = file.to_string_lossy();
    (!text.is_empty() && !text.starts_with(':')).then(|| file.to_path_buf())
}

async fn database(pool: &SqlitePool) -> Result<DatabaseHealth> {
    let file = database_file(pool);
    let wal_bytes = file.as_ref().and_then(|file| {
        let mut wal = file.as_os_str().to_owned();
        wal.push("-wal");
        std::fs::metadata(PathBuf::from(wal))
            .ok()
            .map(|meta| meta.len())
    });
    // ax-db writes its incident to `integrity.json` beside the database
    // (`ax_db::integrity::record_incident`) and removes it once repaired.
    let incident = file
        .as_ref()
        .and_then(|file| file.parent().map(|dir| dir.join("integrity.json")))
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .map(|mut value| {
            if let Some(object) = value.as_object_mut() {
                object.remove("database");
            }
            value
        });
    Ok(DatabaseHealth {
        schema_version: crate::schema::schema_version(pool).await?,
        expected_version: crate::schema::SCHEMA_VERSION,
        busy_errors: busy_errors(),
        wal_bytes,
        incident,
    })
}

async fn kill_switch(pool: &SqlitePool) -> Result<bool> {
    if !crate::schema::has_tables(pool).await? {
        return Ok(false);
    }
    let value: Option<String> =
        sqlx::query_scalar("SELECT value FROM orch_flags WHERE key = 'kill_switch'")
            .fetch_optional(pool)
            .await?;
    Ok(value.as_deref() == Some("on"))
}

fn sources() -> BTreeMap<&'static str, &'static str> {
    BTreeMap::from([
        ("module", "the module settings (machine and project)"),
        ("service", "the service lease row orch_service_lease"),
        (
            "components",
            "the component heartbeats the lease holder wrote into its lease",
        ),
        ("runtimes", "the runtime detection, reused for a minute"),
        (
            "database",
            "orch_schema_version, this process's busy count, the -wal file, integrity.json",
        ),
        ("runs", "SQL counts over orch_runs"),
        ("killSwitch", "the kill_switch flag in orch_flags"),
    ])
}

/// Read the health of the project at `root`. `pool` is its database; with
/// the module off it is not read and no runtime is detected.
pub async fn read(
    root: &Path,
    module: &ModuleStatus,
    pool: Option<&SqlitePool>,
) -> Result<OrchestrationHealth> {
    let checked_at = now_ms();
    let mut health = OrchestrationHealth {
        checked_at,
        ready: false,
        blockers: Vec::new(),
        module: module.clone(),
        service: ServiceHealth {
            state: "not read".into(),
            ..ServiceHealth::default()
        },
        components: BTreeMap::new(),
        runtimes: None,
        database: None,
        runs: None,
        kill_switch: None,
        sources: sources(),
    };
    if !module.enabled {
        health.blockers.push(format!(
            "the module is off: {}",
            module
                .reason
                .as_deref()
                .unwrap_or("agent orchestration is off")
        ));
        return Ok(health);
    }
    let runtimes = runtimes(root).await?;
    if !runtimes.ready {
        health
            .blockers
            .push("no vendor runtime was found on this machine".into());
    }
    health.runtimes = Some(runtimes);
    let Some(pool) = pool else {
        health
            .blockers
            .push("the project has no database to read".into());
        return Ok(health);
    };
    let (service, components) = lease(pool, checked_at).await?;
    match service.state.as_str() {
        "running" => {}
        "expired" => health.blockers.push(format!(
            "the orchestration service stopped renewing its lease ({} ms since its heartbeat): \
             runs are recorded but not executed",
            service.heartbeat_age_ms.unwrap_or_default()
        )),
        _ => health
            .blockers
            .push("no orchestration service runs: runs are recorded but not executed".into()),
    }
    for (name, component) in &components {
        if service.live && component.consecutive_failures >= FAILING_AFTER {
            health.blockers.push(format!(
                "the service's {name} failed {} times in a row",
                component.consecutive_failures
            ));
        }
    }
    health.service = service;
    health.components = components;
    let database = database(pool).await?;
    let stored = crate::schema::has_tables(pool).await?;
    if stored && database.schema_version < database.expected_version {
        health.blockers.push(format!(
            "the store is at schema step {}; this build needs {}",
            database.schema_version, database.expected_version
        ));
    }
    if database.incident.is_some() {
        health
            .blockers
            .push("a database integrity incident is recorded: run `ax db repair`".into());
    }
    health.database = Some(database);
    health.runs = Some(run_counts(pool).await?);
    let kill = kill_switch(pool).await?;
    if kill {
        health
            .blockers
            .push("the kill switch is on: no run starts until it is turned off".into());
    }
    health.kill_switch = Some(kill);
    health.ready = health.blockers.is_empty();
    Ok(health)
}

/// What MCP `overview` shows, read in one call (SPEC-12 V9): the agents,
/// the schedules, the newest `window` runs and which of them were blocked,
/// the workflow approvals that wait, the service lease, the health model,
/// the run counts over every run and the kill switch.
pub struct Overview {
    pub agents: Vec<crate::AgentRecord>,
    pub schedules: Vec<crate::schedule::ScheduleRecord>,
    pub recent: Vec<crate::runs::Run>,
    pub blocked: Vec<String>,
    pub workflow_approvals: i64,
    pub service: Option<service::LeaseHolder>,
    pub health: OrchestrationHealth,
    pub counts: RunCounts,
    pub kill_switch: bool,
}

pub async fn overview(
    registry: &crate::Registry,
    pool: &SqlitePool,
    root: &Path,
    module: &ModuleStatus,
    window: i64,
) -> Result<Overview> {
    let agents = registry.list(false).await?;
    let schedules = crate::schedule::list(pool).await?;
    let recent = crate::runs::list_runs(pool, None, None, window).await?;
    let blocked = crate::runs::blocked_among_latest(pool, window).await?;
    let workflow_approvals = crate::workflow::waiting_approvals(pool).await?;
    let service = service::lease_holder(pool).await?;
    // The one health model (SPEC-11 U5); the run counts are SQL counts over
    // every run, not over the window.
    let health = Box::pin(read(root, module, Some(pool))).await?;
    let counts = run_counts(pool).await?;
    let kill_switch = crate::runs::kill_switch(pool).await?;
    Ok(Overview {
        agents,
        schedules,
        recent,
        blocked,
        workflow_approvals,
        service,
        health,
        counts,
        kill_switch,
    })
}

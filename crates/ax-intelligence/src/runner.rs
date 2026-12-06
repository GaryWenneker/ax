//! The background runner: queues what is due and runs the jobs it knows.
//! Called once a minute per project by `ax mcp remote serve`.
//!
//! It does nothing at all while intelligence is off, and nothing on a
//! Replica: jobs run on the Primary, or on a node without replication.

use std::path::Path;

use serde_json::json;
use sqlx::SqlitePool;

use crate::budget::Ledger;
use crate::cache::Cache;
use crate::config;
use crate::dispatch::Paths;
use crate::engine::DEFAULT_CACHE_BYTES;
use crate::error::IntelligenceError;
use crate::jobs::{self, Job};
use crate::storage::{self, Scope};

/// Jobs this runner can do by itself, without data from another ax crate.
pub const BUILT_IN: &[&str] = &["cache_cleanup", "budget_recover", "evaluate"];
/// Lease of one job. A job still running after this is taken over.
pub const LEASE_MS: i64 = 10 * 60_000;
/// At most this many jobs per project per tick.
pub const JOBS_PER_TICK: usize = 8;
/// A reservation older than this is settled at its estimate.
pub const RESERVATION_MAX_AGE_MS: i64 = 30 * 60_000;

/// `primary`, `replica`, or `standalone` when this project has no
/// replication setup. Read from `.ax/command-center-node.json`.
pub fn node_role(root: &Path) -> &'static str {
    let path = root.join(".ax").join("command-center-node.json");
    let Ok(text) = std::fs::read_to_string(path) else {
        return "standalone";
    };
    let role = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|value| {
            value
                .get("role")
                .and_then(|role| role.as_str())
                .map(str::to_lowercase)
        });
    match role.as_deref() {
        Some("primary") => "primary",
        // A file ax cannot read is treated as a Replica: the safe side.
        _ => "replica",
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Tick {
    /// Why nothing ran, when nothing could.
    pub skipped: Option<&'static str>,
    pub queued: u32,
    pub succeeded: Vec<String>,
    pub failed: Vec<String>,
}

async fn run_job(
    job: &Job,
    root: &Path,
    pool: &SqlitePool,
    paths: &Paths,
    now_ms: i64,
) -> Result<(), IntelligenceError> {
    match job.capability.as_str() {
        "cache_cleanup" => {
            Cache::new(pool, DEFAULT_CACHE_BYTES)
                .cleanup(now_ms)
                .await?;
            Ok(())
        }
        "budget_recover" => {
            if !paths.user_db.is_file() {
                return Ok(());
            }
            let user = storage::open_user(&paths.user_db).await?;
            storage::migrate(&user, Scope::User).await?;
            Ledger::new(&user)
                .recover(now_ms, RESERVATION_MAX_AGE_MS)
                .await?;
            Ok(())
        }
        "evaluate" => crate::dispatch::handle_for_root(root, "benchmark", &json!({}), Some(pool))
            .await
            .map(|_| ())
            .map_err(IntelligenceError::Storage),
        // Every other capability reads data the runner does not read yet.
        _ => Err(IntelligenceError::NotImplemented),
    }
}

/// One tick for one project.
pub async fn tick(
    root: &Path,
    pool: &SqlitePool,
    paths: &Paths,
    owner: &str,
    now_ms: i64,
) -> Result<Tick, IntelligenceError> {
    let loaded = config::load(Some(&paths.user_config), root);
    if !loaded.config.enabled {
        return Ok(Tick {
            skipped: Some("intelligence is off"),
            ..Tick::default()
        });
    }
    if !jobs::may_run(node_role(root)) {
        return Ok(Tick {
            skipped: Some("this node is a Replica"),
            ..Tick::default()
        });
    }
    // Nothing to do on a project that never used intelligence: no table is
    // created just to look.
    if storage::version(pool, Scope::Project).await? == 0 {
        return Ok(Tick {
            skipped: Some("no intelligence data in this project"),
            ..Tick::default()
        });
    }
    storage::migrate(pool, Scope::Project).await?;
    let mut out = Tick {
        queued: jobs::tick(pool, now_ms).await?,
        ..Tick::default()
    };
    for _ in 0..JOBS_PER_TICK {
        let Some(job) = jobs::claim(pool, owner, LEASE_MS, now_ms).await? else {
            break;
        };
        let result = run_job(&job, root, pool, paths, now_ms).await;
        let succeeded = result.is_ok();
        let recorded = match result {
            // A capability the runner cannot do fails for good, without retries.
            Err(IntelligenceError::NotImplemented) => jobs::give_up(pool, &job, now_ms).await?,
            _ => jobs::finish(pool, &job, succeeded, 60_000, now_ms).await?,
        };
        if recorded {
            if succeeded {
                out.succeeded.push(job.job_id.clone());
            } else {
                out.failed.push(job.job_id.clone());
            }
        }
    }
    Ok(out)
}

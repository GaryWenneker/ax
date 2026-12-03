//! Schedules: when an agent runs. A schedule is its own entity; an agent has
//! zero or more. Only time triggers and manual triggers exist here.

use crate::cron::{self, Cron};
use crate::error::{Error, Result};
use crate::model::{canonical_json, Expect};
use crate::runs::{self, now_ms, NewRun, Run};
use crate::schema::ensure_schema;
use crate::store::Registry;
use crate::validate::valid_id;
use serde::{Deserialize, Serialize};
use sqlx::{Row, SqlitePool};

/// What makes a schedule fire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Trigger {
    /// Five-field cron expression in the schedule's timezone.
    Cron { expression: String },
    /// Every so many seconds.
    #[serde(rename_all = "camelCase")]
    Interval { every_secs: u64 },
    /// Once, at this instant (milliseconds since the epoch).
    Once { at: i64 },
    /// When the scheduler starts.
    Startup,
    /// Only when a person or a caller triggers it.
    Manual,
    /// When a matching event is recorded. See [`crate::events::process`].
    #[serde(rename_all = "camelCase")]
    Event {
        event_type: String,
        /// Payload fields that must equal these values.
        #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
        filter: std::collections::BTreeMap<String, String>,
        /// Fold events inside this window into one run.
        #[serde(default)]
        debounce_secs: u64,
        /// After a run, ignore events for this long.
        #[serde(default)]
        cooldown_secs: u64,
        /// Ignore events more than this many hops from their first cause.
        #[serde(default = "three")]
        max_depth: u32,
        /// Let the agent's own events trigger it again.
        #[serde(default)]
        allow_self: bool,
    },
}

/// What happens when the previous run of a schedule is still going.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Overlap {
    #[default]
    Skip,
    Queue,
    Replace,
    Parallel,
}

/// What happens to fire times that passed while the scheduler was down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Missed {
    #[default]
    Skip,
    RunOnce,
    CatchUp,
    Reschedule,
}

fn utc() -> String {
    "UTC".into()
}
fn one() -> u32 {
    1
}
fn three() -> u32 {
    3
}

/// One schedule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Schedule {
    pub id: String,
    /// The agent to run.
    pub agent: String,
    pub trigger: Trigger,
    #[serde(default = "utc")]
    pub timezone: String,
    #[serde(default)]
    pub overlap: Overlap,
    #[serde(default)]
    pub missed: Missed,
    #[serde(default = "one")]
    pub max_concurrent: u32,
    /// The most runs one catch-up creates.
    #[serde(default = "three")]
    pub catch_up_limit: u32,
    #[serde(default)]
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_at: Option<i64>,
    #[serde(default)]
    pub priority: i64,
}

/// A schedule with its stored state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleRecord {
    pub schedule: Schedule,
    pub version: i64,
    pub enabled: bool,
    pub next_run_at: Option<i64>,
    pub last_run_at: Option<i64>,
}

/// A fire time later than this is a missed one.
const GRACE_MS: i64 = 90_000;

/// Check a schedule without storing it.
pub fn validate(schedule: &Schedule) -> Result<()> {
    if !valid_id(&schedule.id) {
        return Err(Error::Invalid(format!(
            "schedule id {:?} is not valid",
            schedule.id
        )));
    }
    cron::zone(&schedule.timezone)?;
    match &schedule.trigger {
        Trigger::Cron { expression } => {
            Cron::parse(expression)?;
        }
        Trigger::Interval { every_secs } if *every_secs < 10 => {
            return Err(Error::Invalid("an interval is at least 10 seconds".into()));
        }
        _ => {}
    }
    if schedule.max_concurrent == 0 || schedule.max_concurrent > 100 {
        return Err(Error::Invalid("maxConcurrent is 1 to 100".into()));
    }
    if schedule.catch_up_limit > 50 {
        return Err(Error::Invalid("catchUpLimit is at most 50".into()));
    }
    if matches!((schedule.start_at, schedule.end_at), (Some(start), Some(end)) if end <= start) {
        return Err(Error::Invalid("endAt is after startAt".into()));
    }
    Ok(())
}

/// The first fire time after `after_ms`, or `None` when there is none.
pub fn next_time(schedule: &Schedule, after_ms: i64) -> Result<Option<i64>> {
    let after = after_ms.max(schedule.start_at.unwrap_or(i64::MIN).saturating_sub(1));
    let next = match &schedule.trigger {
        Trigger::Cron { expression } => {
            Cron::parse(expression)?.next_after(cron::zone(&schedule.timezone)?, after)
        }
        Trigger::Interval { every_secs } => Some(after + (*every_secs as i64) * 1000),
        Trigger::Once { at } => (*at > after).then_some(*at),
        Trigger::Startup | Trigger::Manual | Trigger::Event { .. } => None,
    };
    Ok(next.filter(|time| schedule.end_at.is_none_or(|end| *time <= end)))
}

/// The next `count` fire times after `from_ms`.
pub fn next_times(schedule: &Schedule, from_ms: i64, count: usize) -> Result<Vec<i64>> {
    let mut times = Vec::new();
    let mut after = from_ms;
    while times.len() < count {
        let Some(next) = next_time(schedule, after)? else {
            break;
        };
        times.push(next);
        after = next;
    }
    Ok(times)
}

fn project(registry: &Registry) -> Result<&SqlitePool> {
    registry
        .project()
        .ok_or_else(|| Error::Invalid("no project store is open".into()))
}

fn record(row: &sqlx::sqlite::SqliteRow) -> Result<ScheduleRecord> {
    let body: String = row.try_get("body")?;
    Ok(ScheduleRecord {
        schedule: serde_json::from_str(&body).map_err(|e| Error::Invalid(e.to_string()))?,
        version: row.try_get("version")?,
        enabled: row.try_get::<i64, _>("enabled")? != 0,
        next_run_at: row.try_get("next_run_at")?,
        last_run_at: row.try_get("last_run_at")?,
    })
}

/// Read one schedule.
pub async fn get(pool: &SqlitePool, id: &str) -> Result<ScheduleRecord> {
    ensure_schema(pool).await?;
    let row = sqlx::query("SELECT * FROM orch_schedules WHERE id = ?1")
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| Error::NotFound(format!("schedule {id}")))?;
    record(&row)
}

/// Every schedule, by id.
pub async fn list(pool: &SqlitePool) -> Result<Vec<ScheduleRecord>> {
    ensure_schema(pool).await?;
    sqlx::query("SELECT * FROM orch_schedules ORDER BY id")
        .fetch_all(pool)
        .await?
        .iter()
        .map(record)
        .collect()
}

/// Create or change a schedule. Each change is a new revision. A new schedule
/// is disabled until it is resumed.
pub async fn save(registry: &Registry, schedule: Schedule, actor: &str) -> Result<ScheduleRecord> {
    save_as(registry, schedule, actor, Expect::Any).await
}

/// [`save`] that first checks what is stored: `New` refuses a taken id with
/// `exists`, `Version` refuses another stored version with `conflict`. The
/// check is repeated by the write itself, so of two saves based on one
/// version only one is stored.
pub async fn save_as(
    registry: &Registry,
    schedule: Schedule,
    actor: &str,
    expect: Expect,
) -> Result<ScheduleRecord> {
    let pool = project(registry)?;
    ensure_schema(pool).await?;
    validate(&schedule)?;
    registry.get(&schedule.agent).await?;
    let body = canonical_json(&schedule)?;
    let now = now_ms();
    let current: Option<(i64, String, i64)> =
        sqlx::query_as("SELECT version, body, enabled FROM orch_schedules WHERE id = ?1")
            .bind(&schedule.id)
            .fetch_optional(pool)
            .await?;
    expect.check(
        "schedule",
        &schedule.id,
        current.as_ref().map(|(version, _, _)| *version),
    )?;
    let version = match &current {
        Some((_, stored, _)) if stored == &body => return get(pool, &schedule.id).await,
        Some((version, _, _)) => version + 1,
        None => 1,
    };
    let enabled = current
        .as_ref()
        .is_some_and(|(_, _, enabled)| *enabled != 0);
    let next = if enabled {
        next_time(&schedule, now)?
    } else {
        None
    };
    let mut tx = pool.begin().await?;
    // Another save may have come first: the stored version is checked again
    // by the write, which then changes no row.
    let stored_before = current.as_ref().map_or(0, |(version, _, _)| *version);
    let written = sqlx::query(
        "INSERT INTO orch_schedules (id, body, version, enabled, next_run_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, 0, NULL, ?4, ?4)
         ON CONFLICT (id) DO UPDATE SET body = ?2, version = ?3, next_run_at = ?5, updated_at = ?4
         WHERE orch_schedules.version = ?6",
    )
    .bind(&schedule.id)
    .bind(&body)
    .bind(version)
    .bind(now)
    .bind(next)
    .bind(stored_before)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if written == 0 {
        tx.rollback().await?;
        let stored = get(pool, &schedule.id)
            .await
            .ok()
            .map(|record| record.version);
        expect.check("schedule", &schedule.id, stored)?;
        return Err(Error::Changed {
            kind: "schedule".into(),
            id: schedule.id.clone(),
            current: stored.unwrap_or(0),
            based_on: stored_before,
        });
    }
    sqlx::query(
        "INSERT INTO orch_schedule_revisions (schedule_id, version, body, actor, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )
    .bind(&schedule.id)
    .bind(version)
    .bind(&body)
    .bind(actor)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    runs::audit(
        pool,
        actor,
        "schedule.save",
        &schedule.id,
        &format!("version {version}"),
    )
    .await?;
    get(pool, &schedule.id).await
}

/// Pause or resume. Resuming computes the next fire time from now.
pub async fn set_enabled(
    pool: &SqlitePool,
    id: &str,
    enabled: bool,
    actor: &str,
) -> Result<ScheduleRecord> {
    let current = get(pool, id).await?;
    let next = if enabled {
        next_time(&current.schedule, now_ms())?
    } else {
        None
    };
    sqlx::query(
        "UPDATE orch_schedules SET enabled = ?1, next_run_at = ?2, updated_at = ?3 WHERE id = ?4",
    )
    .bind(i64::from(enabled))
    .bind(next)
    .bind(now_ms())
    .bind(id)
    .execute(pool)
    .await?;
    runs::audit(
        pool,
        actor,
        if enabled {
            "schedule.resume"
        } else {
            "schedule.pause"
        },
        id,
        "",
    )
    .await?;
    get(pool, id).await
}

/// Remove a schedule and its revisions. Its runs stay.
pub async fn delete(pool: &SqlitePool, id: &str, actor: &str) -> Result<()> {
    get(pool, id).await.map_err(|error| match error {
        Error::NotFound(_) => Error::MissingReference {
            kind: "schedule".into(),
            id: id.into(),
        },
        other => other,
    })?;
    let mut tx = pool.begin().await?;
    for statement in [
        "DELETE FROM orch_schedules WHERE id = ?1",
        "DELETE FROM orch_schedule_revisions WHERE schedule_id = ?1",
    ] {
        sqlx::query(statement).bind(id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    runs::audit(pool, actor, "schedule.delete", id, "").await
}

async fn fire(
    registry: &Registry,
    record: &ScheduleRecord,
    time: i64,
    trigger_kind: &str,
) -> Result<Run> {
    let pool = project(registry)?;
    let schedule = &record.schedule;
    let active: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM orch_runs WHERE schedule_id = ?1
         AND state IN ('pending', 'queued', 'waiting_for_approval', 'preparing', 'running',
                       'paused', 'cancelling', 'retrying')",
    )
    .bind(&schedule.id)
    .fetch_one(pool)
    .await?;
    let mut skip_reason = None;
    match schedule.overlap {
        Overlap::Skip if active > 0 => {
            skip_reason = Some("the previous run is still going".to_string());
        }
        Overlap::Parallel if active >= i64::from(schedule.max_concurrent) => {
            skip_reason = Some(format!(
                "{active} runs are going; the limit is {}",
                schedule.max_concurrent
            ));
        }
        Overlap::Replace if active > 0 => {
            let ids: Vec<String> = sqlx::query_scalar(
                "SELECT id FROM orch_runs WHERE schedule_id = ?1
                 AND state IN ('pending', 'queued', 'waiting_for_approval', 'running', 'paused')",
            )
            .bind(&schedule.id)
            .fetch_all(pool)
            .await?;
            for id in ids {
                // A run that just finished cannot be cancelled; that is fine.
                let _ = runs::cancel(pool, &id, "scheduler").await;
            }
        }
        _ => {}
    }
    runs::create_run(
        registry,
        NewRun {
            agent_id: schedule.agent.clone(),
            prompt: schedule.prompt.clone(),
            trigger_kind: trigger_kind.to_string(),
            trigger_ref: Some(format!("{}@{time}", schedule.id)),
            schedule_id: Some(schedule.id.clone()),
            idempotency_key: Some(format!("schedule:{}:{time}", schedule.id)),
            priority: schedule.priority,
            concurrency_limit: Some(match schedule.overlap {
                Overlap::Parallel => i64::from(schedule.max_concurrent),
                _ => 1,
            }),
            skip_reason,
            ..NewRun::default()
        },
    )
    .await
}

/// Run a schedule now, whatever its trigger. A paused schedule can be triggered.
pub async fn trigger_now(registry: &Registry, id: &str, actor: &str) -> Result<Run> {
    registry.require(crate::settings::Access::Execute)?;
    let pool = project(registry)?;
    let record = get(pool, id).await?;
    let run = fire(registry, &record, now_ms(), "manual").await?;
    runs::audit(pool, actor, "schedule.trigger", id, &run.id).await?;
    Ok(run)
}

/// Fire every `startup` schedule once. Called when the scheduler starts.
pub async fn fire_startup(registry: &Registry) -> Result<Vec<Run>> {
    registry.require(crate::settings::Access::Execute)?;
    let pool = project(registry)?;
    ensure_schema(pool).await?;
    let rows = sqlx::query("SELECT * FROM orch_schedules WHERE enabled = 1 ORDER BY id")
        .fetch_all(pool)
        .await?;
    let mut started = Vec::new();
    // A schedule that cannot be read is left to `tick`, which pauses and names it;
    // a startup run that cannot be made stops that schedule only.
    for record in rows.iter().filter_map(|row| record(row).ok()) {
        if record.schedule.trigger != Trigger::Startup {
            continue;
        }
        match fire(registry, &record, now_ms(), "startup").await {
            Ok(run) => started.push(run),
            Err(error @ Error::Disabled(_)) => return Err(error),
            Err(error) => {
                runs::audit(
                    pool,
                    "scheduler",
                    "schedule.error",
                    &record.schedule.id,
                    &error.to_string(),
                )
                .await?;
            }
        }
    }
    Ok(started)
}

/// Create the runs that are due at `now`. Safe to call from one scheduler
/// only; a second call for the same fire time creates no second run.
pub async fn tick(registry: &Registry, now: i64) -> Result<Vec<Run>> {
    registry.require(crate::settings::Access::Execute)?;
    let pool = project(registry)?;
    ensure_schema(pool).await?;
    if runs::kill_switch(pool).await? {
        return Ok(Vec::new());
    }
    let due = sqlx::query(
        "SELECT * FROM orch_schedules WHERE enabled = 1 AND next_run_at IS NOT NULL AND next_run_at <= ?1",
    )
    .bind(now)
    .fetch_all(pool)
    .await?;
    let mut created = Vec::new();
    for row in &due {
        let id: String = row.try_get("id").unwrap_or_default();
        match tick_one(registry, pool, row, now, &mut created).await {
            Ok(()) => {}
            // Switched off mid-tick, or a database error: stop here; the fire
            // times stay due and the component tries again after its backoff.
            Err(error @ (Error::Disabled(_) | Error::Storage(_))) => return Err(error),
            // One schedule that cannot be read or planned is paused and named;
            // the others still fire.
            Err(error) => {
                sqlx::query("UPDATE orch_schedules SET enabled = 0 WHERE id = ?1")
                    .bind(&id)
                    .execute(pool)
                    .await?;
                runs::audit(
                    pool,
                    "scheduler",
                    "schedule.invalid",
                    &id,
                    &error.to_string(),
                )
                .await?;
            }
        }
    }
    Ok(created)
}

/// Fire one due schedule and plan its next time.
async fn tick_one(
    registry: &Registry,
    pool: &SqlitePool,
    row: &sqlx::sqlite::SqliteRow,
    now: i64,
    created: &mut Vec<Run>,
) -> Result<()> {
    let record = record(row)?;
    let schedule = &record.schedule;
    let first = record.next_run_at.unwrap_or(now);
    let late = now - first > GRACE_MS;
    // The fire times this tick answers for, oldest first.
    let mut times = vec![first];
    let mut resume_after = first;
    if late {
        let mut passed = vec![first];
        while let Some(next) = next_time(schedule, *passed.last().unwrap_or(&first))? {
            if next > now || passed.len() > 10_000 {
                break;
            }
            passed.push(next);
        }
        resume_after = *passed.last().unwrap_or(&first);
        times = match schedule.missed {
            Missed::Skip => Vec::new(),
            Missed::Reschedule => {
                resume_after = now;
                Vec::new()
            }
            Missed::RunOnce => vec![resume_after],
            Missed::CatchUp => {
                let keep = schedule.catch_up_limit as usize;
                passed.split_off(passed.len().saturating_sub(keep))
            }
        };
    }
    let mut fired = false;
    for time in times {
        match fire(registry, &record, time, "schedule").await {
            Ok(run) => {
                fired = true;
                created.push(run);
            }
            // Switched off, or a database error: the fire time stays due.
            Err(error @ (Error::Disabled(_) | Error::Storage(_))) => return Err(error),
            // A disabled or deleted agent stops this schedule's run, not the scheduler.
            Err(error) => {
                runs::audit(
                    pool,
                    "scheduler",
                    "schedule.error",
                    &schedule.id,
                    &error.to_string(),
                )
                .await?;
            }
        }
    }
    let next = next_time(
        schedule,
        resume_after.max(if late { now - 1 } else { resume_after }),
    )?;
    sqlx::query(
        "UPDATE orch_schedules SET next_run_at = ?1,
            last_run_at = CASE WHEN ?2 THEN ?3 ELSE last_run_at END WHERE id = ?4",
    )
    .bind(next)
    .bind(fired)
    .bind(now)
    .bind(&schedule.id)
    .execute(pool)
    .await?;
    Ok(())
}

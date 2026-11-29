//! Background work: jobs, schedules and the lease that keeps one job from
//! running twice. There was no scheduler in ax to reuse; this one is small
//! and lives in the project database.
//!
//! A job is claimed in one immediate transaction. The claim raises the job's
//! fencing counter, and only the holder of the current counter can finish
//! the job, so a worker that lost its lease cannot write a stale result.
//!
//! Times are UTC with a fixed offset per schedule. Daylight saving changes
//! are not followed: ax carries no time zone database.

use serde_json::Value;
use sqlx::{Row, SqlitePool};

use crate::error::IntelligenceError;

fn storage(error: sqlx::Error) -> IntelligenceError {
    IntelligenceError::Storage(error.to_string())
}

fn invalid(key: &str, reason: &str) -> IntelligenceError {
    IntelligenceError::ConfigInvalid {
        key: key.into(),
        reason: reason.into(),
    }
}

const MINUTE_MS: i64 = 60_000;
const DAY_MS: i64 = 86_400_000;

/// Five fields: minute, hour, day of month, month, day of week (0 is Sunday).
/// Each is `*`, a number, a range `a-b`, a list `a,b`, or any of those with a
/// step `/n`. As in cron, when both day fields are restricted a day matches
/// when either does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cron {
    minutes: Vec<bool>,
    hours: Vec<bool>,
    days: Vec<bool>,
    months: Vec<bool>,
    weekdays: Vec<bool>,
    day_any: bool,
    weekday_any: bool,
}

fn field(text: &str, min: u32, max: u32) -> Result<(Vec<bool>, bool), IntelligenceError> {
    let bad = || {
        invalid(
            "cron",
            "a field is not a number, range, list or step within its bounds",
        )
    };
    let mut set = vec![false; max as usize + 1];
    for part in text.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((range, step)) => (
                range,
                step.parse::<u32>()
                    .ok()
                    .filter(|step| *step > 0)
                    .ok_or_else(bad)?,
            ),
            None => (part, 1),
        };
        let (from, to) = if range == "*" {
            (min, max)
        } else if let Some((from, to)) = range.split_once('-') {
            (
                from.parse().map_err(|_| bad())?,
                to.parse().map_err(|_| bad())?,
            )
        } else {
            let value: u32 = range.parse().map_err(|_| bad())?;
            (value, if part.contains('/') { max } else { value })
        };
        if from < min || to > max || from > to {
            return Err(bad());
        }
        let mut value = from;
        while value <= to {
            set[value as usize] = true;
            value += step;
        }
    }
    Ok((set, text == "*"))
}

/// Days since 1970-01-01 to (year, month, day).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

impl Cron {
    pub fn parse(expression: &str) -> Result<Self, IntelligenceError> {
        let fields: Vec<&str> = expression.split_whitespace().collect();
        if fields.len() != 5 {
            return Err(invalid(
                "cron",
                "needs five fields: minute hour day month weekday",
            ));
        }
        let (minutes, _) = field(fields[0], 0, 59)?;
        let (hours, _) = field(fields[1], 0, 23)?;
        let (days, day_any) = field(fields[2], 1, 31)?;
        let (months, _) = field(fields[3], 1, 12)?;
        let (mut weekdays, weekday_any) = field(fields[4], 0, 7)?;
        // 7 is Sunday too.
        if weekdays[7] {
            weekdays[0] = true;
        }
        Ok(Self {
            minutes,
            hours,
            days,
            months,
            weekdays,
            day_any,
            weekday_any,
        })
    }

    fn day_matches(&self, days_since_epoch: i64) -> bool {
        let (_, month, day) = civil(days_since_epoch);
        if !self.months[month as usize] {
            return false;
        }
        let weekday = (days_since_epoch + 4).rem_euclid(7) as usize; // 1970-01-01 was a Thursday
        match (self.day_any, self.weekday_any) {
            (true, true) => true,
            (false, true) => self.days[day as usize],
            (true, false) => self.weekdays[weekday],
            (false, false) => self.days[day as usize] || self.weekdays[weekday],
        }
    }

    /// The first matching minute strictly after `after_ms`, in the schedule's
    /// local time (`utc_offset_minutes` east of UTC). `None` when nothing
    /// matches within five years, such as the 31st of February.
    pub fn next_after(&self, after_ms: i64, utc_offset_minutes: i32) -> Option<i64> {
        let offset = i64::from(utc_offset_minutes) * MINUTE_MS;
        let local = after_ms + offset;
        let first_day = local.div_euclid(DAY_MS);
        let first_minute = local.rem_euclid(DAY_MS) / MINUTE_MS + 1;
        (first_day..first_day + 366 * 5).find_map(|day| {
            if !self.day_matches(day) {
                return None;
            }
            let from = if day == first_day { first_minute } else { 0 };
            (from..1_440)
                .find(|minute| {
                    self.hours[(minute / 60) as usize] && self.minutes[(minute % 60) as usize]
                })
                .map(|minute| day * DAY_MS + minute * MINUTE_MS - offset)
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum When {
    Once {
        at_ms: i64,
    },
    Every {
        interval_ms: i64,
    },
    Cron {
        expression: String,
        utc_offset_minutes: i32,
    },
    /// Runs when the named event is fired: `index_changed`, `spec_approved`,
    /// `plan_completed`, `memory_written`, `session_ended`.
    Event {
        name: String,
    },
}

pub const EVENTS: &[&str] = &[
    "index_changed",
    "spec_approved",
    "plan_completed",
    "memory_written",
    "session_ended",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missed {
    /// Runs that were due while nothing was running are dropped.
    Skip,
    /// However many were missed, run once.
    RunOnce,
    /// Run each missed occurrence, up to 100.
    CatchUp,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Schedule {
    pub schedule_id: String,
    pub project_id: String,
    pub capability: String,
    pub enabled: bool,
    pub when: When,
    pub missed: Missed,
    pub max_attempts: u32,
    pub args: Value,
}

impl Schedule {
    /// The first occurrence strictly after `after_ms`.
    pub fn next_after(&self, after_ms: i64) -> Result<Option<i64>, IntelligenceError> {
        Ok(match &self.when {
            When::Once { at_ms } => (*at_ms > after_ms).then_some(*at_ms),
            When::Every { interval_ms } if *interval_ms >= MINUTE_MS => {
                Some(after_ms + interval_ms)
            }
            When::Every { .. } => return Err(invalid("interval", "must be at least one minute")),
            When::Cron {
                expression,
                utc_offset_minutes,
            } => Cron::parse(expression)?.next_after(after_ms, *utc_offset_minutes),
            When::Event { name } if EVENTS.contains(&name.as_str()) => None,
            When::Event { .. } => return Err(invalid("event", "is not an event ax fires")),
        })
    }

    fn to_json(&self) -> Value {
        let when = match &self.when {
            When::Once { at_ms } => serde_json::json!({"once": at_ms}),
            When::Every { interval_ms } => serde_json::json!({"everyMs": interval_ms}),
            When::Cron {
                expression,
                utc_offset_minutes,
            } => serde_json::json!({"cron": expression, "utcOffsetMinutes": utc_offset_minutes}),
            When::Event { name } => serde_json::json!({"event": name}),
        };
        let missed = match self.missed {
            Missed::Skip => "skip",
            Missed::RunOnce => "runOnce",
            Missed::CatchUp => "catchUp",
        };
        serde_json::json!({"when": when, "missed": missed, "maxAttempts": self.max_attempts, "args": self.args})
    }

    fn from_row(row: &sqlx::sqlite::SqliteRow) -> Option<Self> {
        let json: Value = serde_json::from_str(&row.get::<String, _>("schedule_json")).ok()?;
        let when = &json["when"];
        let when = if let Some(at_ms) = when.get("once").and_then(Value::as_i64) {
            When::Once { at_ms }
        } else if let Some(interval_ms) = when.get("everyMs").and_then(Value::as_i64) {
            When::Every { interval_ms }
        } else if let Some(expression) = when.get("cron").and_then(Value::as_str) {
            When::Cron {
                expression: expression.to_string(),
                utc_offset_minutes: when
                    .get("utcOffsetMinutes")
                    .and_then(Value::as_i64)
                    .unwrap_or(0) as i32,
            }
        } else {
            When::Event {
                name: when.get("event").and_then(Value::as_str)?.to_string(),
            }
        };
        Some(Self {
            schedule_id: row.get("schedule_id"),
            project_id: row.get("project_id"),
            capability: row.get("capability"),
            enabled: row.get("enabled"),
            when,
            missed: match json["missed"].as_str() {
                Some("runOnce") => Missed::RunOnce,
                Some("catchUp") => Missed::CatchUp,
                _ => Missed::Skip,
            },
            max_attempts: json["maxAttempts"].as_u64().unwrap_or(3) as u32,
            args: json["args"].clone(),
        })
    }
}

/// Store or replace a schedule. Its next run is counted from `now_ms`.
pub async fn save_schedule(
    pool: &SqlitePool,
    schedule: &Schedule,
    now_ms: i64,
) -> Result<Option<i64>, IntelligenceError> {
    if schedule.schedule_id.is_empty()
        || schedule.capability.is_empty()
        || schedule.max_attempts == 0
    {
        return Err(invalid(
            "schedule",
            "needs an id, a capability and at least one attempt",
        ));
    }
    let next = schedule.next_after(now_ms)?;
    sqlx::query(
        "INSERT INTO intelligence_schedules (schedule_id, project_id, capability, enabled, schedule_json, next_run_ms)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT (schedule_id) DO UPDATE SET capability = excluded.capability, enabled = excluded.enabled,
             schedule_json = excluded.schedule_json, next_run_ms = excluded.next_run_ms
         WHERE project_id = excluded.project_id",
    )
    .bind(&schedule.schedule_id)
    .bind(&schedule.project_id)
    .bind(&schedule.capability)
    .bind(schedule.enabled)
    .bind(schedule.to_json().to_string())
    .bind(next)
    .execute(pool)
    .await
    .map_err(storage)?;
    Ok(next)
}

pub async fn schedules(
    pool: &SqlitePool,
    project_id: &str,
) -> Result<Vec<Schedule>, IntelligenceError> {
    let rows = sqlx::query("SELECT schedule_id, project_id, capability, enabled, schedule_json FROM intelligence_schedules WHERE project_id = ? ORDER BY schedule_id")
        .bind(project_id)
        .fetch_all(pool)
        .await
        .map_err(storage)?;
    Ok(rows.iter().filter_map(Schedule::from_row).collect())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    pub job_id: String,
    pub project_id: String,
    pub capability: String,
    /// `queued`, `running`, `succeeded`, `failed` or `cancelled`.
    pub state: String,
    pub attempt: u32,
    pub owner: String,
    pub fencing: u64,
    pub args: Value,
}

fn job_from(row: &sqlx::sqlite::SqliteRow) -> Job {
    let json: Value =
        serde_json::from_str(&row.get::<String, _>("job_json")).unwrap_or(Value::Null);
    Job {
        job_id: row.get("job_id"),
        project_id: row.get("project_id"),
        capability: row.get("capability"),
        state: row.get("state"),
        attempt: row.get::<i64, _>("attempt") as u32,
        owner: row.get("owner"),
        fencing: row.get::<i64, _>("fencing") as u64,
        args: json.get("args").cloned().unwrap_or(Value::Null),
    }
}

const JOB_COLUMNS: &str =
    "job_id, project_id, capability, state, attempt, owner, fencing, job_json";

/// Queue a job. A second call with the same idempotency key queues nothing
/// and returns false: the same occurrence is never run twice.
pub async fn enqueue(
    pool: &SqlitePool,
    project_id: &str,
    capability: &str,
    idempotency_key: &str,
    args: &Value,
    max_attempts: u32,
    now_ms: i64,
) -> Result<bool, IntelligenceError> {
    let job_id = format!(
        "job-{}",
        &blake3::hash(format!("{project_id}\n{idempotency_key}").as_bytes()).to_hex()[..20]
    );
    let done = sqlx::query(
        "INSERT OR IGNORE INTO intelligence_jobs (job_id, project_id, capability, state, idempotency_key, job_json, created_at_ms)
         VALUES (?, ?, ?, 'queued', ?, ?, ?)",
    )
    .bind(job_id)
    .bind(project_id)
    .bind(capability)
    .bind(format!("{project_id}\n{idempotency_key}"))
    .bind(serde_json::json!({"args": args, "maxAttempts": max_attempts.max(1)}).to_string())
    .bind(now_ms)
    .execute(pool)
    .await
    .map_err(storage)?;
    Ok(done.rows_affected() == 1)
}

/// A node that may run jobs: the primary, or a node with no replication.
pub fn may_run(node_role: &str) -> bool {
    matches!(node_role, "primary" | "standalone")
}

/// Take the oldest job that is queued and due, or whose lease ran out. The
/// claim and the fencing bump are one immediate transaction: of two workers
/// asking at once, one gets the job.
pub async fn claim(
    pool: &SqlitePool,
    owner: &str,
    lease_ms: i64,
    now_ms: i64,
) -> Result<Option<Job>, IntelligenceError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.map_err(storage)?;
    // Safe: the column list is a constant of this module.
    let select = format!(
        "SELECT {JOB_COLUMNS} FROM intelligence_jobs
         WHERE (state = 'queued' AND lease_until_ms <= ?) OR (state = 'running' AND lease_until_ms <= ?)
         ORDER BY created_at_ms, job_id LIMIT 1"
    );
    let Some(row) = sqlx::query(sqlx::AssertSqlSafe(select))
        .bind(now_ms)
        .bind(now_ms)
        .fetch_optional(&mut *tx)
        .await
        .map_err(storage)?
    else {
        return Ok(None);
    };
    let mut job = job_from(&row);
    let json: Value =
        serde_json::from_str(&row.get::<String, _>("job_json")).unwrap_or(Value::Null);
    let max_attempts = json["maxAttempts"].as_u64().unwrap_or(3) as u32;
    if job.attempt >= max_attempts {
        // It was claimed as often as allowed and never finished.
        sqlx::query(
            "UPDATE intelligence_jobs SET state = 'failed', finished_at_ms = ? WHERE job_id = ?",
        )
        .bind(now_ms)
        .bind(&job.job_id)
        .execute(&mut *tx)
        .await
        .map_err(storage)?;
        tx.commit().await.map_err(storage)?;
        return Ok(None);
    }
    job.attempt += 1;
    job.fencing += 1;
    job.state = "running".into();
    job.owner = owner.to_string();
    sqlx::query("UPDATE intelligence_jobs SET state = 'running', owner = ?, attempt = ?, fencing = ?, lease_until_ms = ? WHERE job_id = ?")
        .bind(owner)
        .bind(i64::from(job.attempt))
        .bind(job.fencing as i64)
        .bind(now_ms + lease_ms)
        .bind(&job.job_id)
        .execute(&mut *tx)
        .await
        .map_err(storage)?;
    tx.commit().await.map_err(storage)?;
    Ok(Some(job))
}

/// Finish a job as `succeeded` or `failed`. Only the worker that holds the
/// current fencing counter can; a failed job with attempts left goes back to
/// the queue after `retry_in_ms`. Returns false for a stale worker.
pub async fn finish(
    pool: &SqlitePool,
    job: &Job,
    succeeded: bool,
    retry_in_ms: i64,
    now_ms: i64,
) -> Result<bool, IntelligenceError> {
    let row = sqlx::query("SELECT job_json FROM intelligence_jobs WHERE job_id = ?")
        .bind(&job.job_id)
        .fetch_optional(pool)
        .await
        .map_err(storage)?;
    let max_attempts = row
        .and_then(|row| serde_json::from_str::<Value>(&row.get::<String, _>("job_json")).ok())
        .and_then(|json| json["maxAttempts"].as_u64())
        .unwrap_or(3) as u32;
    let (state, lease, finished) = if succeeded {
        ("succeeded", 0, Some(now_ms))
    } else if job.attempt < max_attempts {
        ("queued", now_ms + retry_in_ms.max(0), None)
    } else {
        ("failed", 0, Some(now_ms))
    };
    let done = sqlx::query(
        "UPDATE intelligence_jobs SET state = ?, lease_until_ms = ?, finished_at_ms = ?
         WHERE job_id = ? AND state = 'running' AND owner = ? AND fencing = ?",
    )
    .bind(state)
    .bind(lease)
    .bind(finished)
    .bind(&job.job_id)
    .bind(&job.owner)
    .bind(job.fencing as i64)
    .execute(pool)
    .await
    .map_err(storage)?;
    Ok(done.rows_affected() == 1)
}

/// End a running job as `failed` with no retry, as its current lease holder.
pub async fn give_up(pool: &SqlitePool, job: &Job, now_ms: i64) -> Result<bool, IntelligenceError> {
    let done = sqlx::query(
        "UPDATE intelligence_jobs SET state = 'failed', lease_until_ms = 0, finished_at_ms = ?
         WHERE job_id = ? AND state = 'running' AND owner = ? AND fencing = ?",
    )
    .bind(now_ms)
    .bind(&job.job_id)
    .bind(&job.owner)
    .bind(job.fencing as i64)
    .execute(pool)
    .await
    .map_err(storage)?;
    Ok(done.rows_affected() == 1)
}

/// Cancel a job that has not finished. A running job's worker finds out when
/// it tries to finish: its result is refused.
pub async fn cancel(
    pool: &SqlitePool,
    project_id: &str,
    job_id: &str,
    now_ms: i64,
) -> Result<bool, IntelligenceError> {
    let done = sqlx::query("UPDATE intelligence_jobs SET state = 'cancelled', finished_at_ms = ? WHERE project_id = ? AND job_id = ? AND state IN ('queued', 'running')")
        .bind(now_ms)
        .bind(project_id)
        .bind(job_id)
        .execute(pool)
        .await
        .map_err(storage)?;
    Ok(done.rows_affected() == 1)
}

pub async fn jobs(
    pool: &SqlitePool,
    project_id: &str,
    limit: i64,
) -> Result<Vec<Job>, IntelligenceError> {
    // Safe: the column list is a constant of this module.
    let select = format!("SELECT {JOB_COLUMNS} FROM intelligence_jobs WHERE project_id = ? ORDER BY created_at_ms DESC, job_id DESC LIMIT ?");
    let rows = sqlx::query(sqlx::AssertSqlSafe(select))
        .bind(project_id)
        .bind(limit.clamp(1, 1_000))
        .fetch_all(pool)
        .await
        .map_err(storage)?;
    Ok(rows.iter().map(job_from).collect())
}

/// Queue what is due. For each enabled schedule whose next run has come:
/// queue it according to its missed-run policy and move its next run past
/// `now_ms`. The idempotency key is the schedule and the occurrence time, so
/// two nodes ticking at once queue each occurrence once. Returns how many
/// jobs were queued.
pub async fn tick(pool: &SqlitePool, now_ms: i64) -> Result<u32, IntelligenceError> {
    let rows = sqlx::query(
        "SELECT schedule_id, project_id, capability, enabled, schedule_json, next_run_ms FROM intelligence_schedules
         WHERE enabled = 1 AND next_run_ms IS NOT NULL AND next_run_ms <= ? ORDER BY schedule_id",
    )
    .bind(now_ms)
    .fetch_all(pool)
    .await
    .map_err(storage)?;
    let mut queued = 0;
    for row in rows {
        let Some(schedule) = Schedule::from_row(&row) else {
            continue;
        };
        let first: i64 = row.get("next_run_ms");
        let mut occurrences = vec![first];
        while occurrences.len() < 100 {
            match schedule.next_after(*occurrences.last().unwrap_or(&first))? {
                Some(next) if next <= now_ms => occurrences.push(next),
                _ => break,
            }
        }
        let run: Vec<i64> = match schedule.missed {
            // Only an occurrence that is due now, within a minute, runs.
            Missed::Skip => occurrences
                .iter()
                .copied()
                .filter(|at| now_ms - at < MINUTE_MS)
                .collect(),
            Missed::RunOnce => occurrences.last().copied().into_iter().collect(),
            Missed::CatchUp => occurrences.clone(),
        };
        for at in run {
            if enqueue(
                pool,
                &schedule.project_id,
                &schedule.capability,
                &format!("{}@{at}", schedule.schedule_id),
                &schedule.args,
                schedule.max_attempts,
                now_ms,
            )
            .await?
            {
                queued += 1;
            }
        }
        sqlx::query("UPDATE intelligence_schedules SET last_run_ms = ?, next_run_ms = ? WHERE schedule_id = ?")
            .bind(now_ms)
            .bind(schedule.next_after(now_ms)?)
            .bind(&schedule.schedule_id)
            .execute(pool)
            .await
            .map_err(storage)?;
    }
    Ok(queued)
}

/// Fire an event for one project. `key` identifies the occurrence (a commit,
/// a spec revision, a session id) so that the same event fired twice queues
/// its jobs once.
pub async fn fire(
    pool: &SqlitePool,
    project_id: &str,
    event: &str,
    key: &str,
    now_ms: i64,
) -> Result<u32, IntelligenceError> {
    if !EVENTS.contains(&event) {
        return Err(invalid("event", "is not an event ax fires"));
    }
    let mut queued = 0;
    for schedule in schedules(pool, project_id).await? {
        if schedule.enabled
            && schedule.when
                == (When::Event {
                    name: event.to_string(),
                })
        {
            let idempotency = format!("{}#{event}#{key}", schedule.schedule_id);
            if enqueue(
                pool,
                project_id,
                &schedule.capability,
                &idempotency,
                &schedule.args,
                schedule.max_attempts,
                now_ms,
            )
            .await?
            {
                queued += 1;
            }
        }
    }
    Ok(queued)
}

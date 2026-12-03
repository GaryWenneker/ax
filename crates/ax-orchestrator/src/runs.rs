//! Runs: the persisted state machine, the queue, claims with a lease and a
//! fencing token, the kill switch and the audit trail.

use crate::error::{Error, Result};
use crate::model::AgentKind;
use crate::schema::ensure_schema;
use crate::store::Registry;
use serde::Serialize;
use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqlitePool};

/// Milliseconds since the Unix epoch.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

/// The state of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Pending,
    Queued,
    Preparing,
    WaitingForApproval,
    Running,
    Paused,
    Cancelling,
    Completed,
    Failed,
    Cancelled,
    TimedOut,
    BudgetExceeded,
    Retrying,
    Skipped,
    Interrupted,
    UnknownOutcome,
}

use RunState::*;

const ALL_STATES: [RunState; 16] = [
    Pending,
    Queued,
    Preparing,
    WaitingForApproval,
    Running,
    Paused,
    Cancelling,
    Completed,
    Failed,
    Cancelled,
    TimedOut,
    BudgetExceeded,
    Retrying,
    Skipped,
    Interrupted,
    UnknownOutcome,
];

impl RunState {
    /// The name stored in the database and printed in JSON.
    pub fn as_str(self) -> &'static str {
        match self {
            Pending => "pending",
            Queued => "queued",
            Preparing => "preparing",
            WaitingForApproval => "waiting_for_approval",
            Running => "running",
            Paused => "paused",
            Cancelling => "cancelling",
            Completed => "completed",
            Failed => "failed",
            Cancelled => "cancelled",
            TimedOut => "timed_out",
            BudgetExceeded => "budget_exceeded",
            Retrying => "retrying",
            Skipped => "skipped",
            Interrupted => "interrupted",
            UnknownOutcome => "unknown_outcome",
        }
    }

    /// Parse a stored state name.
    pub fn parse(name: &str) -> Result<RunState> {
        ALL_STATES
            .into_iter()
            .find(|state| state.as_str() == name)
            .ok_or_else(|| Error::Invalid(format!("unknown run state {name}")))
    }

    /// The states a run may move to from this one.
    pub fn next(self) -> &'static [RunState] {
        match self {
            Pending => &[
                Queued,
                WaitingForApproval,
                Skipped,
                Cancelled,
                BudgetExceeded,
            ],
            WaitingForApproval => &[Queued, Cancelled],
            Queued => &[Preparing, Cancelled, Skipped],
            Preparing => &[Running, Failed, Cancelled, BudgetExceeded, Interrupted],
            Running => &[
                Completed,
                Failed,
                Cancelling,
                TimedOut,
                Paused,
                Interrupted,
                UnknownOutcome,
                BudgetExceeded,
            ],
            Paused => &[Running, Cancelling],
            Cancelling => &[Cancelled, UnknownOutcome, Failed],
            Failed | TimedOut => &[Retrying],
            Interrupted => &[Retrying, UnknownOutcome],
            Retrying => &[Queued],
            Completed | Cancelled | BudgetExceeded | Skipped | UnknownOutcome => &[],
        }
    }

    /// True when a worker holds or may hold the run.
    pub fn is_active(self) -> bool {
        matches!(self, Preparing | Running | Paused | Cancelling)
    }

    /// True when nothing more happens to the run without a person.
    pub fn is_finished(self) -> bool {
        !matches!(
            self,
            Pending
                | Queued
                | WaitingForApproval
                | Preparing
                | Running
                | Paused
                | Cancelling
                | Retrying
        )
    }
}

/// One run of one agent.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub id: String,
    pub agent_id: String,
    pub agent_version: Option<i64>,
    pub vendor: Option<String>,
    pub model: Option<String>,
    pub state: RunState,
    pub prompt: String,
    pub trigger_kind: String,
    pub trigger_ref: Option<String>,
    pub schedule_id: Option<String>,
    pub workflow_run_id: Option<String>,
    pub node_id: Option<String>,
    pub correlation_id: Option<String>,
    pub accept_unenforced: bool,
    /// How many event hops led to this run.
    pub event_depth: i64,
    pub replay_of: Option<String>,
    /// `original` or `latest`.
    pub replay_mode: Option<String>,
    pub attempt: i64,
    pub lease_owner: Option<String>,
    pub lease_expires_at: Option<i64>,
    pub fencing: i64,
    pub snapshot_hash: Option<String>,
    pub workdir: Option<String>,
    pub exit_code: Option<i64>,
    pub error: Option<String>,
    pub output: Option<String>,
    /// `None` is unknown, never zero.
    pub cost_usd: Option<f64>,
    /// `reported`, `estimated` or `unknown`.
    pub cost_kind: String,
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
}

fn run_from(row: &SqliteRow) -> Result<Run> {
    Ok(Run {
        id: row.try_get("id")?,
        agent_id: row.try_get("agent_id")?,
        agent_version: row.try_get("agent_version")?,
        vendor: row.try_get("vendor")?,
        model: row.try_get("model")?,
        state: RunState::parse(&row.try_get::<String, _>("state")?)?,
        prompt: row.try_get("prompt")?,
        trigger_kind: row.try_get("trigger_kind")?,
        trigger_ref: row.try_get("trigger_ref")?,
        schedule_id: row.try_get("schedule_id")?,
        workflow_run_id: row.try_get("workflow_run_id")?,
        node_id: row.try_get("node_id")?,
        correlation_id: row.try_get("correlation_id")?,
        accept_unenforced: row.try_get::<i64, _>("accept_unenforced")? != 0,
        event_depth: row.try_get("event_depth")?,
        replay_of: row.try_get("replay_of")?,
        replay_mode: row.try_get("replay_mode")?,
        attempt: row.try_get("attempt")?,
        lease_owner: row.try_get("lease_owner")?,
        lease_expires_at: row.try_get("lease_expires_at")?,
        fencing: row.try_get("fencing")?,
        snapshot_hash: row.try_get("snapshot_hash")?,
        workdir: row.try_get("workdir")?,
        exit_code: row.try_get("exit_code")?,
        error: row.try_get("error")?,
        output: row.try_get("output")?,
        cost_usd: row.try_get("cost_usd")?,
        cost_kind: row.try_get("cost_kind")?,
        created_at: row.try_get("created_at")?,
        started_at: row.try_get("started_at")?,
        ended_at: row.try_get("ended_at")?,
    })
}

/// What starts a run.
#[derive(Debug, Clone, Default)]
pub struct NewRun {
    pub agent_id: String,
    pub prompt: String,
    /// `manual`, `schedule`, `workflow`, `retry` or an event type.
    pub trigger_kind: String,
    pub trigger_ref: Option<String>,
    pub schedule_id: Option<String>,
    pub workflow_run_id: Option<String>,
    pub node_id: Option<String>,
    /// A second run with the same key is the first run, not a new one.
    pub idempotency_key: Option<String>,
    pub correlation_id: Option<String>,
    /// The runtime to use instead of the agent's own vendor.
    pub vendor: Option<String>,
    /// A person accepted, for this run, the controls the runtime cannot enforce.
    pub accept_unenforced: bool,
    pub priority: i64,
    pub concurrency_limit: Option<i64>,
    /// Record the run as skipped instead of queueing it, with this reason.
    pub skip_reason: Option<String>,
    pub event_depth: i64,
    pub replay_of: Option<String>,
    pub replay_mode: Option<String>,
}

fn project(registry: &Registry) -> Result<&SqlitePool> {
    registry
        .project()
        .ok_or_else(|| Error::Invalid("no project store is open".into()))
}

/// Append an audit row.
pub async fn audit(
    pool: &SqlitePool,
    actor: &str,
    action: &str,
    subject: &str,
    detail: &str,
) -> Result<()> {
    ensure_schema(pool).await?;
    sqlx::query(
        "INSERT INTO orch_audit (at, actor, action, subject, detail) VALUES (?1, ?2, ?3, ?4, ?5)",
    )
    .bind(now_ms())
    .bind(actor)
    .bind(action)
    .bind(subject)
    .bind(crate::redact(detail))
    .execute(pool)
    .await?;
    Ok(())
}

/// Read a stored flag.
pub async fn flag(pool: &SqlitePool, key: &str) -> Result<Option<String>> {
    ensure_schema(pool).await?;
    Ok(
        sqlx::query_scalar("SELECT value FROM orch_flags WHERE key = ?1")
            .bind(key)
            .fetch_optional(pool)
            .await?,
    )
}

/// Set a flag to `value` unless it holds that value already, in one
/// statement. True when this call changed it.
pub async fn claim_flag(pool: &SqlitePool, key: &str, value: &str) -> Result<bool> {
    ensure_schema(pool).await?;
    let changed: Option<String> = sqlx::query_scalar(
        "INSERT INTO orch_flags (key, value, updated_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at
         WHERE orch_flags.value != excluded.value
         RETURNING key",
    )
    .bind(key)
    .bind(value)
    .bind(now_ms())
    .fetch_optional(pool)
    .await?;
    Ok(changed.is_some())
}

/// Store a flag.
pub async fn set_flag(pool: &SqlitePool, key: &str, value: &str) -> Result<()> {
    ensure_schema(pool).await?;
    sqlx::query("INSERT OR REPLACE INTO orch_flags (key, value, updated_at) VALUES (?1, ?2, ?3)")
        .bind(key)
        .bind(value)
        .bind(now_ms())
        .execute(pool)
        .await?;
    Ok(())
}

/// The number of days after which the scheduler prunes finished runs by
/// itself, or `None` when it never does.
pub async fn retention_days(pool: &SqlitePool) -> Result<Option<i64>> {
    Ok(flag(pool, "retention_days")
        .await?
        .and_then(|days| days.parse().ok())
        .filter(|days| *days >= 1))
}

/// Set or clear automatic pruning.
pub async fn set_retention_days(pool: &SqlitePool, days: Option<i64>, actor: &str) -> Result<()> {
    if days.is_some_and(|days| days < 1) {
        return Err(Error::Invalid("retention is at least 1 day".into()));
    }
    let value = days.map(|days| days.to_string()).unwrap_or_default();
    set_flag(pool, "retention_days", &value).await?;
    audit(pool, actor, "retention.set", "project", &value).await
}

/// Prune when automatic pruning is set and the last prune was over an hour ago.
pub async fn prune_if_due(pool: &SqlitePool) -> Result<Option<Pruned>> {
    let Some(days) = retention_days(pool).await? else {
        return Ok(None);
    };
    let now = now_ms();
    let last: i64 = flag(pool, "retention_last")
        .await?
        .and_then(|at| at.parse().ok())
        .unwrap_or(0);
    if now - last < 3_600_000 {
        return Ok(None);
    }
    set_flag(pool, "retention_last", &now.to_string()).await?;
    prune(pool, now - days * DAY_MS).await.map(Some)
}

/// True when the kill switch is on: nothing is queued, claimed or started.
pub async fn kill_switch(pool: &SqlitePool) -> Result<bool> {
    ensure_schema(pool).await?;
    let value: Option<String> =
        sqlx::query_scalar("SELECT value FROM orch_flags WHERE key = 'kill_switch'")
            .fetch_optional(pool)
            .await?;
    Ok(value.as_deref() == Some("on"))
}

/// Turn the kill switch on or off. Turning it on asks every active run to stop.
pub async fn set_kill_switch(pool: &SqlitePool, on: bool, actor: &str) -> Result<Vec<String>> {
    ensure_schema(pool).await?;
    sqlx::query(
        "INSERT OR REPLACE INTO orch_flags (key, value, updated_at) VALUES ('kill_switch', ?1, ?2)",
    )
    .bind(if on { "on" } else { "off" })
    .bind(now_ms())
    .execute(pool)
    .await?;
    audit(
        pool,
        actor,
        "kill_switch",
        "installation",
        if on { "on" } else { "off" },
    )
    .await?;
    let mut stopped = Vec::new();
    if on {
        let ids: Vec<String> =
            sqlx::query_scalar("SELECT id FROM orch_runs WHERE state IN ('running', 'paused')")
                .fetch_all(pool)
                .await?;
        for id in ids {
            if transition(pool, &id, Cancelling, "kill switch", None)
                .await
                .is_ok()
            {
                stopped.push(id);
            }
        }
    }
    Ok(stopped)
}

async fn add_event(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    id: &str,
    from: Option<RunState>,
    to: RunState,
    message: &str,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO orch_run_events (run_id, seq, at, from_state, to_state, message)
         VALUES (?1, (SELECT COALESCE(MAX(seq), 0) + 1 FROM orch_run_events WHERE run_id = ?1),
                 ?2, ?3, ?4, ?5)",
    )
    .bind(id)
    .bind(now_ms())
    .bind(from.map(RunState::as_str))
    .bind(to.as_str())
    .bind(crate::redact(message))
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Period limits of this project. An absent limit does not bind.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PeriodLimits {
    /// Most runs started per UTC day.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_runs_per_day: Option<i64>,
    /// Most money per UTC day: reported cost of finished runs plus what running ones reserved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_cost_per_day_usd: Option<f64>,
    /// The same over the last 30 days.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_cost_per_30_days_usd: Option<f64>,
}

/// The stored period limits.
pub async fn period_limits(pool: &SqlitePool) -> Result<PeriodLimits> {
    ensure_schema(pool).await?;
    let value: Option<String> =
        sqlx::query_scalar("SELECT value FROM orch_flags WHERE key = 'period_limits'")
            .fetch_optional(pool)
            .await?;
    match value {
        Some(text) => serde_json::from_str(&text).map_err(|e| Error::Invalid(e.to_string())),
        None => Ok(PeriodLimits::default()),
    }
}

/// Store the period limits.
pub async fn set_period_limits(pool: &SqlitePool, limits: PeriodLimits, actor: &str) -> Result<()> {
    ensure_schema(pool).await?;
    let positive = |value: Option<f64>| value.is_none_or(|v| v.is_finite() && v > 0.0);
    if limits.max_runs_per_day.is_some_and(|runs| runs <= 0)
        || !positive(limits.max_cost_per_day_usd)
        || !positive(limits.max_cost_per_30_days_usd)
    {
        return Err(Error::Invalid("a limit is above 0".into()));
    }
    let text = serde_json::to_string(&limits).map_err(|e| Error::Invalid(e.to_string()))?;
    sqlx::query(
        "INSERT OR REPLACE INTO orch_flags (key, value, updated_at) VALUES ('period_limits', ?1, ?2)",
    )
    .bind(&text)
    .bind(now_ms())
    .execute(pool)
    .await?;
    audit(pool, actor, "budget.set", "project", &text).await
}

/// What a new run meets when it is checked against the period limits.
enum BudgetVerdict {
    Fits,
    /// A money limit is set and this run's cost cannot be bounded.
    NeedsApproval(String),
    Over(String),
}

const DAY_MS: i64 = 86_400_000;

/// Runs inside the transaction that inserted the run, so two runs cannot
/// both take the last of a limit.
async fn budget_verdict(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    id: &str,
    reserve: Option<f64>,
    machine_default: Option<PeriodLimits>,
) -> Result<BudgetVerdict> {
    let value: Option<String> =
        sqlx::query_scalar("SELECT value FROM orch_flags WHERE key = 'period_limits'")
            .fetch_optional(&mut **tx)
            .await?;
    // The project's own limits win; the machine's default applies when the
    // project has none (never set, cleared to `{}`, or a value that does not
    // parse). Without a machine default an unreadable value still binds
    // nothing: OD-32 (fail-open), handled with the budget phase.
    let own = value
        .and_then(|text| serde_json::from_str::<PeriodLimits>(&text).ok())
        .filter(|limits| *limits != PeriodLimits::default());
    let Some(limits) = own.or(machine_default) else {
        return Ok(BudgetVerdict::Fits);
    };
    let now = now_ms();
    let day_start = now - now.rem_euclid(DAY_MS);
    if let Some(max) = limits.max_runs_per_day {
        let started: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM orch_runs WHERE created_at >= ?1 AND id != ?2
             AND state NOT IN ('skipped', 'budget_exceeded')",
        )
        .bind(day_start)
        .bind(id)
        .fetch_one(&mut **tx)
        .await?;
        if started >= max {
            return Ok(BudgetVerdict::Over(format!(
                "{started} runs today; the limit is {max}"
            )));
        }
    }
    for (limit, since, label) in [
        (limits.max_cost_per_day_usd, day_start, "today"),
        (
            limits.max_cost_per_30_days_usd,
            now - 30 * DAY_MS,
            "in 30 days",
        ),
    ] {
        let Some(limit) = limit else { continue };
        let Some(reserve) = reserve else {
            return Ok(BudgetVerdict::NeedsApproval(
                "a cost limit is set and this agent has no budget.maxCostUsd, so its cost cannot be bounded".into(),
            ));
        };
        // A finished run counts its reported cost, or its reservation when the
        // runtime reported none: unknown is never counted as zero.
        let used: f64 = sqlx::query_scalar(
            "SELECT TOTAL(COALESCE(cost_usd, reserved_usd, 0.0)) FROM orch_runs
             WHERE created_at >= ?1 AND id != ?2 AND state NOT IN ('skipped', 'budget_exceeded')",
        )
        .bind(since)
        .bind(id)
        .fetch_one(&mut **tx)
        .await?;
        if used + reserve > limit {
            return Ok(BudgetVerdict::Over(format!(
                "${used:.2} used or reserved {label} plus ${reserve:.2} for this run passes the limit of ${limit:.2}"
            )));
        }
    }
    Ok(BudgetVerdict::Fits)
}

/// Read one run.
pub async fn get_run(pool: &SqlitePool, id: &str) -> Result<Run> {
    ensure_schema(pool).await?;
    let row = sqlx::query("SELECT * FROM orch_runs WHERE id = ?1")
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| Error::NotFound(format!("run {id}")))?;
    run_from(&row)
}

/// Move a run to another state. An invalid move is refused. A worker passes
/// its fencing token; an older token than the stored one is refused.
pub async fn transition(
    pool: &SqlitePool,
    id: &str,
    to: RunState,
    message: &str,
    fencing: Option<i64>,
) -> Result<Run> {
    let mut tx = pool.begin().await?;
    // The first statement writes, so two movers of one run are serialized.
    sqlx::query("UPDATE orch_runs SET state = state WHERE id = ?1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let row = sqlx::query("SELECT state, fencing FROM orch_runs WHERE id = ?1")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| Error::NotFound(format!("run {id}")))?;
    let from = RunState::parse(&row.try_get::<String, _>("state")?)?;
    if fencing.is_some_and(|token| token != row.try_get::<i64, _>("fencing").unwrap_or(-1)) {
        return Err(Error::StaleWorker(id.to_string()));
    }
    if !from.next().contains(&to) {
        return Err(Error::InvalidTransition {
            from: from.as_str().into(),
            to: to.as_str().into(),
        });
    }
    let now = now_ms();
    sqlx::query(
        "UPDATE orch_runs SET state = ?1,
            started_at = CASE WHEN ?1 = 'running' AND started_at IS NULL THEN ?2 ELSE started_at END,
            ended_at = CASE WHEN ?3 THEN ?2 ELSE ended_at END,
            lease_owner = CASE WHEN ?4 THEN lease_owner ELSE NULL END,
            lease_expires_at = CASE WHEN ?4 THEN lease_expires_at ELSE NULL END
         WHERE id = ?5",
    )
    .bind(to.as_str())
    .bind(now)
    .bind(to.is_finished())
    .bind(to.is_active())
    .bind(id)
    .execute(&mut *tx)
    .await?;
    add_event(&mut tx, id, Some(from), to, message).await?;
    tx.commit().await?;
    get_run(pool, id).await
}

/// Create a run. It is queued, or waits for approval when the agent requires
/// it. With an idempotency key that already exists, the existing run is returned.
pub async fn create_run(registry: &Registry, new: NewRun) -> Result<Run> {
    // Before any table is touched: an off module queues nothing and writes nothing.
    let module = registry.require(crate::settings::Access::Execute)?;
    let pool = project(registry)?;
    ensure_schema(pool).await?;
    if let Some(key) = &new.idempotency_key {
        let existing: Option<String> =
            sqlx::query_scalar("SELECT id FROM orch_runs WHERE idempotency_key = ?1")
                .bind(key)
                .fetch_optional(pool)
                .await?;
        if let Some(id) = existing {
            return get_run(pool, &id).await;
        }
    }
    if kill_switch(pool).await? {
        return Err(Error::Disabled("the kill switch is on".into()));
    }
    let record = registry.get(&new.agent_id).await?;
    if record.definition.kind == AgentKind::Template {
        return Err(Error::Invalid("a template cannot run".into()));
    }
    if !record.enabled {
        return Err(Error::Invalid(format!(
            "agent {} is disabled",
            new.agent_id
        )));
    }
    let resolved = registry
        .resolve(&new.agent_id, new.vendor.as_deref())
        .await?;
    let vendor = new
        .vendor
        .clone()
        .or_else(|| resolved.merged.vendor.clone())
        .or_else(|| module.machine.default_runtime.clone());
    let id = uuid::Uuid::new_v4().simple().to_string();
    let mut tx = pool.begin().await?;
    let inserted = sqlx::query(
        "INSERT INTO orch_runs
            (id, agent_id, agent_version, vendor, model, state, prompt, trigger_kind, trigger_ref,
             schedule_id, workflow_run_id, node_id, idempotency_key, correlation_id,
             accept_unenforced, priority, concurrency_limit, created_at, event_depth,
             replay_of, replay_mode)
         VALUES (?1, ?2, ?3, ?4, ?5, 'pending', ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                 ?18, ?19, ?20)",
    )
    .bind(&id)
    .bind(&new.agent_id)
    .bind(record.version)
    .bind(&vendor)
    .bind(&resolved.merged.model)
    .bind(crate::redact(&new.prompt))
    .bind(&new.trigger_kind)
    .bind(&new.trigger_ref)
    .bind(&new.schedule_id)
    .bind(&new.workflow_run_id)
    .bind(&new.node_id)
    .bind(&new.idempotency_key)
    .bind(new.correlation_id.clone().unwrap_or_else(|| id.clone()))
    .bind(i64::from(new.accept_unenforced))
    .bind(new.priority)
    .bind(new.concurrency_limit.unwrap_or(1_000_000))
    .bind(now_ms())
    .bind(new.event_depth)
    .bind(&new.replay_of)
    .bind(&new.replay_mode)
    .execute(&mut *tx)
    .await;
    if let Err(error) = inserted {
        // Two triggers raced on one idempotency key: the other one's run stands.
        let unique = error
            .as_database_error()
            .is_some_and(|database| database.is_unique_violation());
        drop(tx);
        return match (&new.idempotency_key, unique) {
            (Some(key), true) => {
                let existing: String =
                    sqlx::query_scalar("SELECT id FROM orch_runs WHERE idempotency_key = ?1")
                        .bind(key)
                        .fetch_one(pool)
                        .await?;
                get_run(pool, &existing).await
            }
            _ => Err(error.into()),
        };
    }
    add_event(
        &mut tx,
        &id,
        None,
        Pending,
        &format!("trigger: {}", new.trigger_kind),
    )
    .await?;
    // The machine's default per-run limit stands in for an agent that sets none.
    let reserve = resolved
        .merged
        .budget
        .max_cost_usd
        .or(module.machine.default_max_cost_usd);
    let fallback = module.machine.monthly_limit_usd.map(|limit| PeriodLimits {
        max_cost_per_30_days_usd: Some(limit),
        ..PeriodLimits::default()
    });
    let verdict = if new.skip_reason.is_some() {
        BudgetVerdict::Fits
    } else {
        budget_verdict(&mut tx, &id, reserve, fallback).await?
    };
    if matches!(verdict, BudgetVerdict::Fits) && new.skip_reason.is_none() {
        sqlx::query("UPDATE orch_runs SET reserved_usd = ?1 WHERE id = ?2")
            .bind(reserve)
            .bind(&id)
            .execute(&mut *tx)
            .await?;
    }
    // The run's first real state is decided in the transaction that made it:
    // a crash can never leave a `pending` run that skipped its gates.
    let (to, message) = if let Some(reason) = &new.skip_reason {
        (Skipped, reason.clone())
    } else {
        match verdict {
            BudgetVerdict::Over(reason) => (BudgetExceeded, reason),
            BudgetVerdict::NeedsApproval(reason) => (WaitingForApproval, reason),
            BudgetVerdict::Fits if resolved.merged.execution_policy.requires_approval => (
                WaitingForApproval,
                "the agent requires approval".to_string(),
            ),
            BudgetVerdict::Fits => (Queued, "queued".to_string()),
        }
    };
    sqlx::query(
        "UPDATE orch_runs SET state = ?1, ended_at = CASE WHEN ?2 THEN ?3 ELSE ended_at END
         WHERE id = ?4",
    )
    .bind(to.as_str())
    .bind(to.is_finished())
    .bind(now_ms())
    .bind(&id)
    .execute(&mut *tx)
    .await?;
    add_event(&mut tx, &id, Some(Pending), to, &message).await?;
    tx.commit().await?;
    get_run(pool, &id).await
}

/// What [`stop_for_disable`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StopReport {
    /// Runs that had not started and are now cancelled.
    pub cancelled: Vec<String>,
    /// Runs whose process is asked to stop; their worker records the end.
    pub stopping: Vec<String>,
}

/// The module was turned off: nothing new may start and what runs stops.
/// Runs that wait (pending, queued, waiting for approval) and runs that are
/// preparing are cancelled; running and paused runs move to `cancelling`, so
/// their worker kills the process group and records `cancelled`. Every row,
/// log and snapshot stays. Writes nothing when the tables do not exist.
pub async fn stop_for_disable(pool: &SqlitePool, reason: &str) -> Result<StopReport> {
    let mut report = StopReport::default();
    if !crate::schema::has_tables(pool).await? {
        return Ok(report);
    }
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, state FROM orch_runs WHERE state IN
            ('pending', 'queued', 'waiting_for_approval', 'preparing', 'running', 'paused')
         ORDER BY created_at",
    )
    .fetch_all(pool)
    .await?;
    let message = format!("orchestration was turned off: {reason}");
    for (id, state) in rows {
        let to = if matches!(state.as_str(), "running" | "paused") {
            Cancelling
        } else {
            Cancelled
        };
        // A run that moved on meanwhile is left to its worker.
        if transition(pool, &id, to, &message, None).await.is_ok() {
            if to == Cancelling {
                report.stopping.push(id);
            } else {
                report.cancelled.push(id);
            }
        }
    }
    if !report.cancelled.is_empty() || !report.stopping.is_empty() {
        audit(
            pool,
            "ax",
            "module.disabled",
            "project",
            &format!(
                "{} cancelled, {} stopping",
                report.cancelled.len(),
                report.stopping.len()
            ),
        )
        .await?;
    }
    Ok(report)
}

/// Cancel queued runs created before the module was last switched on: they
/// waited through an off period and are not started by surprise.
pub async fn cancel_stale_queued(
    pool: &SqlitePool,
    enabled_at: Option<i64>,
) -> Result<Vec<String>> {
    let Some(enabled_at) = enabled_at else {
        return Ok(Vec::new());
    };
    // The time a run last entered the queue, not when it was made: a run a
    // person retries or approves after the switch is a new request.
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT r.id FROM orch_runs r WHERE r.state = 'queued'
           AND COALESCE((SELECT MAX(e.at) FROM orch_run_events e
                         WHERE e.run_id = r.id AND e.to_state = 'queued'), r.created_at) < ?1",
    )
    .bind(enabled_at)
    .fetch_all(pool)
    .await?;
    let mut cancelled = Vec::new();
    for id in ids {
        let message = "queued before orchestration was last turned on; not started";
        if transition(pool, &id, Cancelled, message, None)
            .await
            .is_ok()
        {
            cancelled.push(id);
        }
    }
    Ok(cancelled)
}

/// Runs that hold a worker now: preparing, running, paused or cancelling.
pub async fn active_count(pool: &SqlitePool) -> Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COUNT(*) FROM orch_runs WHERE state IN ('preparing', 'running', 'paused', 'cancelling')",
    )
    .fetch_one(pool)
    .await?)
}

/// A person approves a waiting run, through the module gate. Interfaces call
/// this; [`approve`] is the store operation without the gate.
pub async fn approve_run(registry: &Registry, id: &str, actor: &str) -> Result<Run> {
    registry.require(crate::settings::Access::Execute)?;
    approve(project(registry)?, id, actor).await
}

/// A person queues a failed run again, through the module gate.
pub async fn retry_run(registry: &Registry, id: &str, actor: &str) -> Result<Run> {
    registry.require(crate::settings::Access::Execute)?;
    retry(project(registry)?, id, &format!("retried by {actor}"), 0).await
}

/// A person approves a waiting run.
pub async fn approve(pool: &SqlitePool, id: &str, actor: &str) -> Result<Run> {
    let run = transition(pool, id, Queued, &format!("approved by {actor}"), None).await?;
    audit(pool, actor, "run.approve", id, "").await?;
    Ok(run)
}

/// Cancel a run: at once when no worker holds it, otherwise ask the worker.
pub async fn cancel(pool: &SqlitePool, id: &str, actor: &str) -> Result<Run> {
    let run = get_run(pool, id).await?;
    let to = match run.state {
        Running | Paused => Cancelling,
        _ => Cancelled,
    };
    let run = transition(pool, id, to, &format!("cancelled by {actor}"), None).await?;
    audit(pool, actor, "run.cancel", id, "").await?;
    Ok(run)
}

/// Queue a failed, timed-out or interrupted run again as its next attempt.
/// One transaction: a crash cannot leave the run in `retrying`.
pub async fn retry(pool: &SqlitePool, id: &str, reason: &str, delay_ms: i64) -> Result<Run> {
    let mut tx = pool.begin().await?;
    // Write first, so the transaction holds the write lock from its start: a
    // read that later upgrades can fail with SQLITE_BUSY under concurrency.
    sqlx::query("UPDATE orch_runs SET state = state WHERE id = ?1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let state: String = sqlx::query_scalar("SELECT state FROM orch_runs WHERE id = ?1")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| Error::NotFound(format!("run {id}")))?;
    let from = RunState::parse(&state)?;
    if !from.next().contains(&Retrying) {
        return Err(Error::InvalidTransition {
            from: from.as_str().into(),
            to: Retrying.as_str().into(),
        });
    }
    sqlx::query(
        "UPDATE orch_runs SET state = 'queued', attempt = attempt + 1, not_before = ?1,
            ended_at = NULL, exit_code = NULL, error = NULL WHERE id = ?2",
    )
    .bind(now_ms() + delay_ms)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    add_event(&mut tx, id, Some(from), Retrying, reason).await?;
    add_event(
        &mut tx,
        id,
        Some(Retrying),
        Queued,
        "queued for another attempt",
    )
    .await?;
    // The process group recorded for the previous attempt is that attempt's
    // only; the next attempt records its own.
    sqlx::query("DELETE FROM orch_flags WHERE key = ?1")
        .bind(format!("pgroup:{id}"))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    get_run(pool, id).await
}

/// Claim the next queued run for a worker, atomically. The claim carries a
/// lease and a fencing token that is higher than every earlier one.
pub async fn claim_next(pool: &SqlitePool, worker: &str, lease_ms: i64) -> Result<Option<Run>> {
    claim_next_within(pool, worker, lease_ms, None).await
}

/// [`claim_next`] that also respects a project-wide maximum of active runs.
/// The count is part of the claiming statement, so two processes cannot
/// both take the last slot.
pub async fn claim_next_within(
    pool: &SqlitePool,
    worker: &str,
    lease_ms: i64,
    max_active: Option<i64>,
) -> Result<Option<Run>> {
    if kill_switch(pool).await? {
        return Ok(None);
    }
    let now = now_ms();
    let mut tx = pool.begin().await?;
    let id: Option<String> = sqlx::query_scalar(
        "UPDATE orch_runs
         SET state = 'preparing', lease_owner = ?1, lease_expires_at = ?2, fencing = fencing + 1
         WHERE id = (
             SELECT q.id FROM orch_runs q
             WHERE q.state = 'queued' AND q.not_before <= ?3
               AND (q.schedule_id IS NULL OR (
                    SELECT COUNT(*) FROM orch_runs a
                    WHERE a.schedule_id = q.schedule_id
                      AND a.state IN ('preparing', 'running', 'paused', 'cancelling')
                   ) < q.concurrency_limit)
               AND (?4 IS NULL OR (SELECT COUNT(*) FROM orch_runs b
                    WHERE b.state IN ('preparing', 'running', 'paused', 'cancelling')) < ?4)
             ORDER BY q.priority DESC, q.created_at, q.id LIMIT 1)
         RETURNING id",
    )
    .bind(worker)
    .bind(now + lease_ms)
    .bind(now)
    .bind(max_active)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(id) = id else { return Ok(None) };
    add_event(
        &mut tx,
        &id,
        Some(Queued),
        Preparing,
        &format!("claimed by {worker}"),
    )
    .await?;
    tx.commit().await?;
    get_run(pool, &id).await.map(Some)
}

/// Claim one specific queued run, for a caller that starts it and waits.
pub async fn claim(pool: &SqlitePool, id: &str, worker: &str, lease_ms: i64) -> Result<Run> {
    claim_within(pool, id, worker, lease_ms, None).await
}

/// [`claim`] within a project-wide maximum of active runs, counted in the
/// claiming statement. At the limit: `Error::AtCapacity`.
pub async fn claim_within(
    pool: &SqlitePool,
    id: &str,
    worker: &str,
    lease_ms: i64,
    max_active: Option<i64>,
) -> Result<Run> {
    if kill_switch(pool).await? {
        return Err(Error::Disabled("the kill switch is on".into()));
    }
    let mut tx = pool.begin().await?;
    let claimed = sqlx::query(
        "UPDATE orch_runs
         SET state = 'preparing', lease_owner = ?1, lease_expires_at = ?2, fencing = fencing + 1
         WHERE id = ?3 AND state = 'queued'
           AND (?4 IS NULL OR (SELECT COUNT(*) FROM orch_runs b
                WHERE b.state IN ('preparing', 'running', 'paused', 'cancelling')) < ?4)",
    )
    .bind(worker)
    .bind(now_ms() + lease_ms)
    .bind(id)
    .bind(max_active)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if claimed == 0 {
        drop(tx);
        let run = get_run(pool, id).await?;
        if let (Queued, Some(max)) = (run.state, max_active) {
            return Err(Error::AtCapacity(format!(
                "{} runs are active, the maximum is {max}",
                active_count(pool).await?
            )));
        }
        return Err(Error::InvalidTransition {
            from: run.state.as_str().into(),
            to: Preparing.as_str().into(),
        });
    }
    add_event(
        &mut tx,
        id,
        Some(Queued),
        Preparing,
        &format!("claimed by {worker}"),
    )
    .await?;
    tx.commit().await?;
    get_run(pool, id).await
}

/// Extend the lease of a claimed run. Refused when another claim replaced this one.
pub async fn heartbeat(
    pool: &SqlitePool,
    id: &str,
    worker: &str,
    fencing: i64,
    lease_ms: i64,
) -> Result<()> {
    let updated = sqlx::query(
        "UPDATE orch_runs SET lease_expires_at = ?1
         WHERE id = ?2 AND lease_owner = ?3 AND fencing = ?4",
    )
    .bind(now_ms() + lease_ms)
    .bind(id)
    .bind(worker)
    .bind(fencing)
    .execute(pool)
    .await?
    .rows_affected();
    if updated == 0 {
        return Err(Error::StaleWorker(id.to_string()));
    }
    Ok(())
}

/// Move runs whose lease ran out: a run that never started is interrupted;
/// a run that was started has an unknown outcome. The fencing token is raised
/// so the lost worker can no longer write.
pub async fn recover_expired(pool: &SqlitePool) -> Result<Vec<Run>> {
    ensure_schema(pool).await?;
    let rows = sqlx::query(
        "SELECT id, state FROM orch_runs
         WHERE state IN ('preparing', 'running', 'paused', 'cancelling')
           AND lease_expires_at IS NOT NULL AND lease_expires_at < ?1",
    )
    .bind(now_ms())
    .fetch_all(pool)
    .await?;
    let mut recovered = Vec::new();
    for row in rows {
        let id: String = row.try_get("id")?;
        let from = RunState::parse(&row.try_get::<String, _>("state")?)?;
        // Never back to running, and never started again by itself.
        let to = match from {
            Preparing => Interrupted,
            // Not a valid edge from paused; nothing moves a run there today (OD-36).
            Paused => continue,
            _ => UnknownOutcome,
        };
        // One transaction, and the lease is checked again in the statement:
        // a worker that renewed meanwhile keeps its run.
        let mut tx = pool.begin().await?;
        let taken = sqlx::query(
            "UPDATE orch_runs SET fencing = fencing + 1, state = ?1, ended_at = ?2, lease_owner = NULL
             WHERE id = ?3 AND state = ?4 AND lease_expires_at < ?2",
        )
        .bind(to.as_str())
        .bind(now_ms())
        .bind(&id)
        .bind(from.as_str())
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if taken == 0 {
            continue;
        }
        add_event(&mut tx, &id, Some(from), to, "the worker's lease expired").await?;
        tx.commit().await?;
        recovered.push(get_run(pool, &id).await?);
    }
    Ok(recovered)
}

/// Runs that a crash left between two steps with no worker: `pending` (made,
/// not yet queued) and `retrying` (between attempts) for over a minute. No
/// runtime ever started for them, so they are queued, not guessed at.
pub async fn recover_stranded(pool: &SqlitePool) -> Result<Vec<String>> {
    ensure_schema(pool).await?;
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT r.id, r.state FROM orch_runs r WHERE r.state IN ('pending', 'retrying')
           AND COALESCE((SELECT MAX(e.at) FROM orch_run_events e WHERE e.run_id = r.id), r.created_at) < ?1",
    )
    .bind(now_ms() - 60_000)
    .fetch_all(pool)
    .await?;
    let mut recovered = Vec::new();
    for (id, state) in rows {
        // `pending`: its approval, budget and skip gates were never applied, so
        // it is not queued; a person starts it again. `retrying` (an attempt
        // whose gates passed) goes back to the queue.
        let (to, message) = if state == "pending" {
            (Cancelled, "recovered: made by a process that stopped before its gates were checked; not started")
        } else {
            (
                Queued,
                "recovered: left between two attempts by a stopped process",
            )
        };
        if transition(pool, &id, to, message, None).await.is_ok() {
            recovered.push(id);
        }
    }
    Ok(recovered)
}
/// The active runs a worker holds.
pub async fn active_of(pool: &SqlitePool, owner: &str) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM orch_runs WHERE lease_owner = ?1
           AND state IN ('preparing', 'running', 'paused')",
    )
    .bind(owner)
    .fetch_all(pool)
    .await?)
}

/// Runs, newest first.
pub async fn list_runs(
    pool: &SqlitePool,
    agent: Option<&str>,
    schedule: Option<&str>,
    limit: i64,
) -> Result<Vec<Run>> {
    ensure_schema(pool).await?;
    sqlx::query(
        "SELECT * FROM orch_runs
         WHERE (?1 IS NULL OR agent_id = ?1) AND (?2 IS NULL OR schedule_id = ?2)
         ORDER BY created_at DESC, id LIMIT ?3",
    )
    .bind(agent)
    .bind(schedule)
    .bind(limit)
    .fetch_all(pool)
    .await?
    .iter()
    .map(run_from)
    .collect()
}

/// One recorded state change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunEvent {
    pub seq: i64,
    pub at: i64,
    pub from: Option<String>,
    pub to: String,
    pub message: String,
}

/// The state changes of a run, in order.
pub async fn events(pool: &SqlitePool, id: &str) -> Result<Vec<RunEvent>> {
    let rows = sqlx::query(
        "SELECT seq, at, from_state, to_state, message FROM orch_run_events
         WHERE run_id = ?1 ORDER BY seq",
    )
    .bind(id)
    .fetch_all(pool)
    .await?;
    rows.iter()
        .map(|row| {
            Ok(RunEvent {
                seq: row.try_get("seq")?,
                at: row.try_get("at")?,
                from: row.try_get("from_state")?,
                to: row.try_get("to_state")?,
                message: row.try_get("message")?,
            })
        })
        .collect()
}

/// One line of output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogLine {
    pub seq: i64,
    pub at: i64,
    pub stream: String,
    pub text: String,
}

/// Append a line of output to a run's log.
pub async fn append_log(pool: &SqlitePool, id: &str, stream: &str, text: &str) -> Result<()> {
    sqlx::query(
        "INSERT INTO orch_run_logs (run_id, seq, at, stream, text)
         VALUES (?1, (SELECT COALESCE(MAX(seq), 0) + 1 FROM orch_run_logs WHERE run_id = ?1),
                 ?2, ?3, ?4)",
    )
    .bind(id)
    .bind(now_ms())
    .bind(stream)
    .bind(crate::redact(text))
    .execute(pool)
    .await?;
    Ok(())
}

/// Log lines after `after_seq`, in order. Poll with the last seq to follow a run.
pub async fn logs(pool: &SqlitePool, id: &str, after_seq: i64) -> Result<Vec<LogLine>> {
    let rows = sqlx::query(
        "SELECT seq, at, stream, text FROM orch_run_logs
         WHERE run_id = ?1 AND seq > ?2 ORDER BY seq",
    )
    .bind(id)
    .bind(after_seq)
    .fetch_all(pool)
    .await?;
    rows.iter()
        .map(|row| {
            Ok(LogLine {
                seq: row.try_get("seq")?,
                at: row.try_get("at")?,
                stream: row.try_get("stream")?,
                text: row.try_get("text")?,
            })
        })
        .collect()
}

/// Start a replay of a finished run. `original` reuses the agent exactly as
/// the first run was given it; `latest` resolves the agent again. A replay
/// never has push or deployment permission.
pub async fn replay(
    registry: &Registry,
    id: &str,
    mode: &str,
    vendor: Option<String>,
    actor: &str,
) -> Result<Run> {
    registry.require(crate::settings::Access::Execute)?;
    let pool = project(registry)?;
    if !matches!(mode, "original" | "latest") {
        return Err(Error::Invalid(
            "the replay mode is original or latest".into(),
        ));
    }
    let source = get_run(pool, id).await?;
    if source.snapshot_hash.is_none() {
        return Err(Error::Invalid(format!(
            "run {id} has no snapshot to replay"
        )));
    }
    let run = create_run(
        registry,
        NewRun {
            agent_id: source.agent_id.clone(),
            prompt: source.prompt.clone(),
            trigger_kind: "replay".into(),
            trigger_ref: Some(id.to_string()),
            vendor: vendor.or(source.vendor.clone()),
            correlation_id: source.correlation_id.clone(),
            replay_of: Some(id.to_string()),
            replay_mode: Some(mode.to_string()),
            ..NewRun::default()
        },
    )
    .await?;
    audit(pool, actor, "run.replay", id, &run.id).await?;
    Ok(run)
}

/// What a prune removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pruned {
    pub log_lines: u64,
    pub snapshots: u64,
    pub events: u64,
}

/// Remove the logs, snapshots and output of finished runs that ended before
/// `before_ms`, and processed events older than that. The run rows and their
/// state changes stay.
pub async fn prune(pool: &SqlitePool, before_ms: i64) -> Result<Pruned> {
    ensure_schema(pool).await?;
    let log_lines = sqlx::query(
        "DELETE FROM orch_run_logs WHERE run_id IN
            (SELECT id FROM orch_runs WHERE ended_at IS NOT NULL AND ended_at < ?1)",
    )
    .bind(before_ms)
    .execute(pool)
    .await?
    .rows_affected();
    let snapshots = sqlx::query(
        "UPDATE orch_runs SET snapshot = NULL, output = NULL
         WHERE ended_at IS NOT NULL AND ended_at < ?1 AND (snapshot IS NOT NULL OR output IS NOT NULL)",
    )
    .bind(before_ms)
    .execute(pool)
    .await?
    .rows_affected();
    let events = sqlx::query("DELETE FROM orch_events WHERE processed_at IS NOT NULL AND at < ?1")
        .bind(before_ms)
        .execute(pool)
        .await?
        .rows_affected();
    Ok(Pruned {
        log_lines,
        snapshots,
        events,
    })
}

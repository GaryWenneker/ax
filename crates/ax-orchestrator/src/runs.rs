//! Runs: the persisted state machine, the queue, claims with a lease and a
//! fencing token, the kill switch and the audit trail.

use crate::error::{Error, Result};
use crate::model::AgentKind;
use crate::schema::ensure_schema;
use crate::store::Registry;
pub use ax_usage::budget_limits::{LimitPeriod, LimitScope, LimitsError, OrchestrationLimit};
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

const ALL_STATES: [RunState; 15] = [
    Pending,
    Queued,
    Preparing,
    WaitingForApproval,
    Running,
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
    /// Every state, in order.
    pub fn all() -> &'static [RunState] {
        &ALL_STATES
    }

    /// The name stored in the database and printed in JSON.
    pub fn as_str(self) -> &'static str {
        match self {
            Pending => "pending",
            Queued => "queued",
            Preparing => "preparing",
            WaitingForApproval => "waiting_for_approval",
            Running => "running",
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
            WaitingForApproval => &[Queued, Cancelled, BudgetExceeded],
            Queued => &[Preparing, Cancelled, Skipped],
            Preparing => &[Running, Failed, Cancelled, BudgetExceeded, Interrupted],
            Running => &[
                Completed,
                Failed,
                Cancelling,
                TimedOut,
                Interrupted,
                UnknownOutcome,
                BudgetExceeded,
            ],
            Cancelling => &[Cancelled, UnknownOutcome, Failed],
            Failed | TimedOut => &[Retrying],
            Interrupted => &[Retrying, UnknownOutcome],
            Retrying => &[Queued, BudgetExceeded],
            Completed | Cancelled | BudgetExceeded | Skipped | UnknownOutcome => &[],
        }
    }

    /// True when a worker holds or may hold the run.
    pub fn is_active(self) -> bool {
        matches!(self, Preparing | Running | Cancelling)
    }

    /// True when nothing more happens to the run without a person.
    pub fn is_finished(self) -> bool {
        !matches!(
            self,
            Pending | Queued | WaitingForApproval | Preparing | Running | Cancelling | Retrying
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
    /// The turns the vendor reported; `None` is unknown.
    pub turns: Option<i64>,
    /// The vendor's session id, from its output; `None` is unknown.
    pub vendor_session: Option<String>,
    /// The limits of the workflow node that made this run, narrower than
    /// its agent's (SPEC-10 U2); `None` for any other run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limits: Option<RunLimits>,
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
        turns: row.try_get("turns")?,
        vendor_session: row.try_get("vendor_session")?,
        // A value that does not parse narrows nothing; it was written by
        // this build, so it does not happen.
        limits: row
            .try_get::<Option<String>, _>("limits")?
            .and_then(|text| serde_json::from_str(&text).ok()),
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
    /// The safeguards of the schedule that fires this run, checked inside the
    /// transaction that stores it (SPEC-09 U9). Needs `schedule_id`.
    pub guard: Option<FireGuard>,
    /// A workflow node's own limits, applied on top of the agent's (SPEC-10
    /// U2): stored with the run, so the gates, the reservation and the
    /// executor use them.
    pub limits: Option<RunLimits>,
    /// What the workflow advance that starts this node's run read (SPEC-10
    /// U6, scenario 8): the run is stored only while the node is still on
    /// that attempt and the workflow run still on that retry epoch. Needs
    /// `workflow_run_id` and `node_id`.
    pub node_fence: Option<NodeFence>,
}

/// The attempt of a workflow node and the retry epoch of its workflow run,
/// as an advance read them when it decided to start the node. A person's
/// retry raises the epoch (its dependants' needs changed), a new attempt the
/// attempt: a start decided on an older read changes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NodeFence {
    pub attempt: i64,
    pub epoch: i64,
}

/// The limits of a workflow node that narrow its agent's for one run
/// (SPEC-10 U2). A node may only narrow: the save checked each against the
/// agent, and [`RunLimits::apply`] takes the lower of the two for the
/// numbers, so an agent narrowed after the save stays narrowed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunLimits {
    /// The model the runtime is given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
    /// The per-run cost limit, also what the run reserves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_cost_usd: Option<f64>,
    /// The executor's own retries of this run. A node with `retries` sets
    /// 0: its retries are new attempts of the node, not of the run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_retries: Option<u64>,
}

impl RunLimits {
    /// Whether these limits change nothing.
    pub fn is_empty(&self) -> bool {
        *self == RunLimits::default()
    }

    /// Narrow `agent` to these limits.
    pub fn apply(&self, agent: &mut crate::resolve::ResolvedAgent) {
        let lower_u64 = |mine: Option<u64>, own: Option<u64>| match (mine, own) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        if let Some(model) = &self.model {
            agent.merged.model = Some(model.clone());
        }
        let policy = &mut agent.merged.execution_policy;
        policy.timeout_secs = lower_u64(self.timeout_secs, policy.timeout_secs);
        policy.max_retries = lower_u64(self.max_retries, policy.max_retries);
        let budget = &mut agent.merged.budget;
        budget.max_cost_usd = match (self.max_cost_usd, budget.max_cost_usd) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
    }
}

/// What a schedule allows when it fires (SPEC-09 C6, C8, U6). Every check
/// runs again inside the transaction that inserts the run, after the insert
/// took the write lock, so two schedulers on one database cannot both take
/// the last place.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FireGuard {
    /// Refuse (`rate_limited`) when the schedule created this many runs in
    /// the last hour. Skipped and over-budget runs do not count.
    pub max_runs_per_hour: Option<u32>,
    /// Refuse (`cooldown`) when the schedule's last started run is less than
    /// `cooldown_ms` before `cooldown_from` (the time of the triggering event).
    /// Both ends are event times: the last run counts from the event that
    /// started it, or from its creation when no event did (a manual or time
    /// run). So a backlog handled late keeps the spacing of its events
    /// (review 09 L4). Only runs whose time is at or before `cooldown_from`
    /// count: an event retried after a later one started its run is spaced
    /// from the runs before it, not from that later run (review 09 round 7).
    pub cooldown_ms: i64,
    pub cooldown_from: i64,
    /// Store the run as skipped when this many runs of the schedule are
    /// active (the overlap policy: 1 for skip, maxConcurrent for parallel).
    pub max_active: Option<i64>,
}

const HOUR_MS: i64 = 3_600_000;

/// Runs of schedule `?1` created after `?3`, the run `?2` left out.
pub(crate) const SCHEDULE_RUNS_LAST_HOUR_SQL: &str =
    "SELECT COUNT(*) FROM orch_runs WHERE schedule_id = ?1 AND id != ?2
     AND created_at > ?3 AND state NOT IN ('skipped', 'budget_exceeded')";

/// The refusal of `guard` for a new run of `schedule`, not counting the run
/// `except` (the one being inserted), or `None` when it may go on.
async fn throttled(
    conn: &mut sqlx::SqliteConnection,
    schedule: &str,
    guard: &FireGuard,
    except: &str,
) -> Result<Option<Error>> {
    if guard.cooldown_ms > 0 {
        let last: Option<i64> = sqlx::query_scalar(
            "SELECT MAX(COALESCE(e.at, r.created_at)) FROM orch_runs r
             LEFT JOIN orch_events e ON e.id = r.trigger_ref
             WHERE r.schedule_id = ?1 AND r.id != ?2
             AND r.state NOT IN ('skipped', 'budget_exceeded')
             AND COALESCE(e.at, r.created_at) <= ?3",
        )
        .bind(schedule)
        .bind(except)
        .bind(guard.cooldown_from)
        .fetch_one(&mut *conn)
        .await?;
        if let Some(last) = last.filter(|last| guard.cooldown_from - last < guard.cooldown_ms) {
            let left = (guard.cooldown_ms - (guard.cooldown_from - last)).max(0);
            return Ok(Some(Error::Throttled {
                outcome: "cooldown".into(),
                reason: format!(
                    "inside the cooldown of {} seconds after the last run of schedule {schedule} \
                     ({} ms left)",
                    guard.cooldown_ms / 1000,
                    left
                ),
            }));
        }
    }
    if let Some(limit) = guard.max_runs_per_hour {
        let count: i64 = sqlx::query_scalar(SCHEDULE_RUNS_LAST_HOUR_SQL)
            .bind(schedule)
            .bind(except)
            .bind(now_ms() - HOUR_MS)
            .fetch_one(&mut *conn)
            .await?;
        if count >= i64::from(limit) {
            return Ok(Some(Error::Throttled {
                outcome: "rate_limited".into(),
                reason: format!(
                    "rate limited: schedule {schedule} started {count} runs in the last hour; \
                     its maxRunsPerHour is {limit}"
                ),
            }));
        }
    }
    Ok(None)
}

/// Why the overlap policy skips a new run of `schedule`, or `None`.
async fn overlap_skip(
    conn: &mut sqlx::SqliteConnection,
    schedule: &str,
    max_active: i64,
    except: &str,
) -> Result<Option<String>> {
    let active: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM orch_runs WHERE schedule_id = ?1 AND id != ?2
         AND state IN ('pending', 'queued', 'waiting_for_approval', 'preparing', 'running',
                       'paused', 'cancelling', 'retrying')",
    )
    .bind(schedule)
    .bind(except)
    .fetch_one(&mut *conn)
    .await?;
    Ok((active >= max_active).then(|| {
        if max_active <= 1 {
            "the previous run is still going".to_string()
        } else {
            format!("{active} runs are going; the limit is {max_active}")
        }
    }))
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

/// Append an audit row inside a transaction that also changes the run, so
/// the change and its audit row are stored together (SPEC-11 U7).
pub(crate) async fn audit_in(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    actor: &str,
    action: &str,
    subject: &str,
    detail: &str,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO orch_audit (at, actor, action, subject, detail) VALUES (?1, ?2, ?3, ?4, ?5)",
    )
    .bind(now_ms())
    .bind(actor)
    .bind(action)
    .bind(subject)
    .bind(crate::redact(detail))
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Audit an operator's acceptance of unenforced controls for a run that was
/// just created. When the audit row cannot be written the run is cancelled, so
/// no queued run exists without its audit and a retry does not leave a second
/// run behind (review 08-1). The error names whether the cancel succeeded.
pub async fn audit_acceptance(pool: &SqlitePool, actor: &str, run_id: &str) -> Result<()> {
    let Err(failure) = audit(pool, actor, "run.accept_unenforced", run_id, "").await else {
        return Ok(());
    };
    let outcome = match cancel(pool, run_id, actor).await {
        Ok(_) => format!("run {run_id} was cancelled"),
        Err(cancel) => format!("run {run_id} could not be cancelled either ({cancel})"),
    };
    Err(Error::Refused(format!(
        "the acceptance of unenforced controls could not be audited ({failure}); {outcome}"
    )))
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

/// Store `value` under `key` only when the key is unset. Returns whether
/// this call set it.
pub async fn claim_unset_flag(pool: &SqlitePool, key: &str, value: &str) -> Result<bool> {
    ensure_schema(pool).await?;
    let changed = sqlx::query(
        "INSERT INTO orch_flags (key, value, updated_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO NOTHING",
    )
    .bind(key)
    .bind(value)
    .bind(now_ms())
    .execute(pool)
    .await?
    .rows_affected();
    Ok(changed == 1)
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

/// The number of days after which the service prunes the logs, snapshots
/// and output of finished runs by itself, or `None` when it never does.
/// Unless set, [`DEFAULT_LOG_RETENTION_DAYS`] (SPEC-11 Q11-12).
pub async fn retention_days(pool: &SqlitePool) -> Result<Option<i64>> {
    Ok(retention(pool).await?.log_days)
}

/// A retention flag: no row is the default; an empty value (what turning
/// it off has always written) or `off` is off; a number of days is that.
/// A value that cannot be read is the default.
fn retention_value(stored: Option<String>, default: i64) -> (Option<i64>, bool) {
    match stored.as_deref().map(str::trim) {
        None => (Some(default), false),
        Some("") | Some("off") => (None, true),
        Some(days) => match days.parse::<i64>() {
            Ok(days) if days >= 1 => (Some(days), true),
            _ => (Some(default), false),
        },
    }
}

/// Days after which logs, snapshots and output are pruned when nothing is set.
pub const DEFAULT_LOG_RETENTION_DAYS: i64 = 90;
/// Days after which run rows and their events are pruned when nothing is set.
pub const DEFAULT_RUN_RETENTION_DAYS: i64 = 365;

/// The retention that applies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Retention {
    pub log_days: Option<i64>,
    pub log_days_set: bool,
    pub run_days: Option<i64>,
    pub run_days_set: bool,
}

/// The retention that applies: the stored settings, else the defaults
/// (SPEC-11 Q11-12). The audit is never pruned automatically.
pub async fn retention(pool: &SqlitePool) -> Result<Retention> {
    let (log_days, log_days_set) = retention_value(
        flag(pool, "retention_days").await?,
        DEFAULT_LOG_RETENTION_DAYS,
    );
    let (run_days, run_days_set) = retention_value(
        flag(pool, "retention_run_days").await?,
        DEFAULT_RUN_RETENTION_DAYS,
    );
    Ok(Retention {
        log_days,
        log_days_set,
        run_days,
        run_days_set,
    })
}

/// Set (`Some`) or turn off (`None`) the automatic pruning of finished run
/// rows and their state changes.
pub async fn set_run_retention_days(
    pool: &SqlitePool,
    days: Option<i64>,
    actor: &str,
) -> Result<()> {
    if days.is_some_and(|days| days < 1) {
        return Err(Error::Invalid("retention is at least 1 day".into()));
    }
    let value = days.map(|days| days.to_string()).unwrap_or_default();
    set_flag(pool, "retention_run_days", &value).await?;
    audit(pool, actor, "retention.runs.set", "project", &value).await
}

/// Set (`Some`) or turn off (`None`) the automatic pruning of logs,
/// snapshots and output.
pub async fn set_retention_days(pool: &SqlitePool, days: Option<i64>, actor: &str) -> Result<()> {
    if days.is_some_and(|days| days < 1) {
        return Err(Error::Invalid("retention is at least 1 day".into()));
    }
    let value = days.map(|days| days.to_string()).unwrap_or_default();
    set_flag(pool, "retention_days", &value).await?;
    audit(pool, actor, "retention.set", "project", &value).await
}

/// Prune when automatic pruning is on (it is by default) and the last prune
/// was over an hour ago: logs, snapshots and output after the log retention,
/// finished run rows with their events after the run retention. The audit
/// is never pruned.
pub async fn prune_if_due(pool: &SqlitePool) -> Result<Option<Pruned>> {
    let retention = retention(pool).await?;
    if retention.log_days.is_none() && retention.run_days.is_none() {
        return Ok(None);
    }
    let now = now_ms();
    let last: i64 = flag(pool, "retention_last")
        .await?
        .and_then(|at| at.parse().ok())
        .unwrap_or(0);
    if now - last < 3_600_000 {
        return Ok(None);
    }
    set_flag(pool, "retention_last", &now.to_string()).await?;
    let mut pruned = match retention.log_days {
        Some(days) => prune(pool, now - days * DAY_MS).await?,
        None => Pruned::default(),
    };
    if let Some(days) = retention.run_days {
        let rows = prune_runs(pool, now - days * DAY_MS).await?;
        pruned.runs = rows.runs;
        pruned.run_events = rows.run_events;
        pruned.log_lines += rows.log_lines;
        pruned.workflow_runs = rows.workflow_runs;
    }
    Ok(Some(pruned))
}

/// The refusal (`Error::Disabled`) of a run made or claimed while the kill
/// switch is on.
pub(crate) const KILL_SWITCH_ON: &str = "the kill switch is on";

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
    let was_on = kill_switch(pool).await?;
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
    if was_on && !on {
        // What the sources saw change while the switch was on starts nothing
        // now (SPEC-09 C11).
        crate::sources::skip_to_now(pool).await?;
    }
    let mut stopped = Vec::new();
    if on {
        let ids: Vec<String> =
            sqlx::query_scalar("SELECT id FROM orch_runs WHERE state = 'running'")
                .fetch_all(pool)
                .await?;
        for id in ids {
            if transition_by_person(pool, &id, Cancelling, "kill switch")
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

/// The project's period limits of before 11-B, stored in `orch_flags` under
/// `period_limits`. They bind, as project limits, until
/// [`migrate_period_limits`] moves them into the budget settings (SPEC-11
/// Q11-5). An absent limit does not bind.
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
    /// What a run reserves under these limits when its agent sets no
    /// `budget.maxCostUsd`. It wins over the machine's `defaultMaxCostUsd`
    /// (SPEC-11 U1, Q11-4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per_run_default_usd: Option<f64>,
}

impl PeriodLimits {
    /// True when a money limit is set.
    pub fn limits_money(&self) -> bool {
        self.max_cost_per_day_usd.is_some() || self.max_cost_per_30_days_usd.is_some()
    }

    /// True when nothing binds: no limit and no per-run default.
    pub fn is_empty(&self) -> bool {
        *self == PeriodLimits::default()
    }
}

/// The period limits as stored: the value, and when it cannot be parsed,
/// the text as stored and the parse error (SPEC-11 U2). Limits that cannot
/// be parsed fail closed: every run under them needs approval.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredLimits {
    /// The parsed limits; empty when none are stored or they cannot be parsed.
    pub limits: PeriodLimits,
    /// The stored text, when it cannot be parsed.
    pub raw: Option<String>,
    /// Why the stored text cannot be parsed.
    pub error: Option<String>,
}

impl StoredLimits {
    fn read(value: Option<String>) -> Self {
        match value {
            None => Self::default(),
            Some(text) => match serde_json::from_str::<PeriodLimits>(&text) {
                Ok(limits) => Self {
                    limits,
                    raw: None,
                    error: None,
                },
                Err(error) => Self {
                    limits: PeriodLimits::default(),
                    raw: Some(text),
                    error: Some(error.to_string()),
                },
            },
        }
    }
}

/// The stored period limits. A value that cannot be parsed is returned with
/// its text and the parse error, not as an error.
pub async fn period_limits(pool: &SqlitePool) -> Result<StoredLimits> {
    ensure_schema(pool).await?;
    let value: Option<String> =
        sqlx::query_scalar("SELECT value FROM orch_flags WHERE key = 'period_limits'")
            .fetch_optional(pool)
            .await?;
    Ok(StoredLimits::read(value))
}

/// Store the period limits of before 11-B. ax itself no longer writes this
/// key (limits live in the budget settings, [`set_limit`]); this stays for
/// tests and fixtures of a database from before 11-B.
pub async fn set_period_limits(pool: &SqlitePool, limits: PeriodLimits, actor: &str) -> Result<()> {
    ensure_schema(pool).await?;
    let positive = |value: Option<f64>| value.is_none_or(|v| v.is_finite() && v > 0.0);
    if limits.max_runs_per_day.is_some_and(|runs| runs <= 0)
        || !positive(limits.max_cost_per_day_usd)
        || !positive(limits.max_cost_per_30_days_usd)
        || !positive(limits.per_run_default_usd)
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

/// One attempt of a run in the budget ledger (SPEC-11 U1): what it
/// reserved and what the runtime reported. A row is written when the attempt
/// is queued and is never overwritten by a later attempt.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LedgerRow {
    pub run_id: String,
    pub attempt: i64,
    pub reserved_usd: Option<f64>,
    pub reported_usd: Option<f64>,
    /// `reserved` while the attempt has not ended, `reported` when the
    /// runtime reported its cost, `unknown` when it ended without one. A
    /// row an older binary left `reserved` after its run ended reads as the
    /// run row says (review 12 RD-4).
    pub kind: String,
    pub at: i64,
}

/// A ledger row as it is read: run, attempt, reserved, reported, kind, at.
type LedgerTuple = (String, i64, Option<f64>, Option<f64>, String, i64);

/// The states of a run that has not ended: its attempt's reservation holds.
macro_rules! active_states {
    () => {
        "('pending', 'queued', 'waiting_for_approval', 'preparing', 'running', 'cancelling', \
         'retrying')"
    };
}

/// A ledger row of `l` (joined with its run `r`) as it is counted (review
/// 12 RD-4). A row still `reserved` whose attempt has ended (a later
/// attempt exists, or the run is in an end state) is settled from the run
/// row, as an older binary or a cancel before the start left it: the cost
/// the run reported for its current attempt, else unknown. Unknown counts
/// its reservation (U1: unknown is never zero). Read this way, nothing is
/// written: it holds on a store read while the module is off as well.
macro_rules! settled_reported {
    () => {
        concat!(
            "(CASE WHEN l.kind = 'reserved' AND l.attempt = r.attempt AND r.state NOT IN ",
            active_states!(),
            " THEN r.cost_usd ELSE l.reported_usd END)"
        )
    };
}

/// The kind of a ledger row as it is counted; see [`settled_reported`].
macro_rules! settled_kind {
    () => {
        concat!(
            "(CASE WHEN l.kind = 'reserved' AND (l.attempt < r.attempt OR r.state NOT IN ",
            active_states!(),
            ") THEN (CASE WHEN l.attempt = r.attempt AND r.cost_usd IS NOT NULL \
             THEN 'reported' ELSE 'unknown' END) ELSE l.kind END)"
        )
    };
}

/// The ledger rows of one run, by attempt: the ledger's primary key.
pub(crate) const LEDGER_OF_RUN_SQL: &str = concat!(
    "SELECT l.run_id, l.attempt, l.reserved_usd, ",
    settled_reported!(),
    ", ",
    settled_kind!(),
    ", l.at FROM orch_budget_ledger l JOIN orch_runs r ON r.id = l.run_id
     WHERE l.run_id = ?1 ORDER BY l.attempt"
);

/// The ledger rows of one run, by attempt.
pub async fn ledger(pool: &SqlitePool, run_id: &str) -> Result<Vec<LedgerRow>> {
    ensure_schema(pool).await?;
    let rows: Vec<LedgerTuple> = sqlx::query_as(LEDGER_OF_RUN_SQL)
        .bind(run_id)
        .fetch_all(pool)
        .await?;
    Ok(rows
        .into_iter()
        .map(
            |(run_id, attempt, reserved_usd, reported_usd, kind, at)| LedgerRow {
                run_id,
                attempt,
                reserved_usd,
                reported_usd,
                kind,
                at,
            },
        )
        .collect())
}

/// What one limit can promise and how much of it is used now (SPEC-11 U4),
/// with the scope, target and period it binds (U3).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitUsage {
    /// The amount's key in the settings (`maxRuns`, `maxCostUsd`), or
    /// `budget.maxCostUsd` for the per-run cap of each agent.
    pub key: String,
    pub label: String,
    /// `project`, `agent`, `schedule`, `workflow`, `vendor` or
    /// `installation`; none for the per-run cap.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// The agent, schedule, workflow or vendor id of a scope that names one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// `day`, `week` or `month`, in UTC.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub period: Option<String>,
    /// The period counted now, start (included) and end (excluded), in ms.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub period_start: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub period_end: Option<i64>,
    /// `hard`: checked before the run starts, with a reservation for money.
    /// `estimate`: checked after the run, against the cost it reported.
    pub kind: String,
    /// `runs` or `usd`.
    pub unit: String,
    pub limit: Option<f64>,
    pub used: Option<f64>,
    pub remaining: Option<f64>,
    /// Of `used`, what attempts reserved without a reported cost (still
    /// going, or ended with an unknown cost).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reserved_usd: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// The cost of one agent's runs, every attempt counted. An attempt that
/// ended without a reported cost is counted as unknown, never as $0.00.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentCost {
    pub id: String,
    pub known_cost_usd: f64,
    pub runs_with_unknown_cost: i64,
    /// `$1.50`, `unknown (2 runs)` or `$1.50 + 2 unknown`.
    pub cost: String,
}

/// Known cost and runs of unknown cost in words: `$1.50`,
/// `unknown (2 runs)` or `$1.50 + 2 unknown`. The admin's `knownCost`
/// writes the same.
pub fn cost_text(known_usd: f64, unknown_runs: i64) -> String {
    if unknown_runs > 0 && known_usd == 0.0 {
        let plural = if unknown_runs == 1 { "" } else { "s" };
        return format!("unknown ({unknown_runs} run{plural})");
    }
    if unknown_runs > 0 {
        return format!("${known_usd:.2} + {unknown_runs} unknown");
    }
    format!("${known_usd:.2}")
}

/// The cost per agent over every attempt in the budget ledger. A run counts
/// as one of unknown cost when one of its attempts ended, after the run had
/// started, without a reported cost.
pub async fn agent_costs(pool: &SqlitePool) -> Result<Vec<AgentCost>> {
    ensure_schema(pool).await?;
    let rows: Vec<(String, f64, i64)> = sqlx::query_as(concat!(
        "SELECT r.agent_id, TOTAL(",
        settled_reported!(),
        "), COUNT(DISTINCT CASE WHEN ",
        settled_reported!(),
        " IS NULL AND r.started_at IS NOT NULL
                          AND (l.attempt < r.attempt OR r.state NOT IN ",
        active_states!(),
        ") THEN r.id END)
         FROM orch_budget_ledger l JOIN orch_runs r ON r.id = l.run_id
         WHERE r.state != 'skipped'
         GROUP BY r.agent_id ORDER BY r.agent_id"
    ))
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, known_cost_usd, unknown)| AgentCost {
            cost: cost_text(known_cost_usd, unknown),
            id,
            known_cost_usd,
            runs_with_unknown_cost: unknown,
        })
        .collect())
}

/// One limit that binds runs, and where it is set.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BindingLimit {
    #[serde(flatten)]
    pub limit: OrchestrationLimit,
    /// `ax.json` or `config.json` (the budget settings), or, until
    /// [`migrate_period_limits`] moved them, `orch_flags.period_limits` and
    /// `orchestration.monthlyLimitUsd`.
    pub source: String,
}

/// The limits that bind runs now, what cannot be read, and how much of each
/// is used, and the cost per agent: what `ax run budget`, `ax budget`, MCP
/// `limits` and the admin's Budgets page show (SPEC-11 U2, U3, U4).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BudgetReport {
    /// Every limit that binds, narrowest scope and period first.
    pub limits: Vec<BindingLimit>,
    /// `settings` (limits are set), `none`, or `unreadable` (something set
    /// cannot be read: every run needs approval).
    pub source: String,
    /// The first value that cannot be read, as stored, and why.
    pub raw: Option<String>,
    pub error: Option<String>,
    /// Every value that cannot be read: its file, the value and the reason.
    pub errors: Vec<LimitsError>,
    pub usage: Vec<LimitUsage>,
    pub agents: Vec<AgentCost>,
}

impl BudgetReport {
    /// The report in words, one line each, as `ax run budget` prints it and
    /// MCP `limits` gives it as its text.
    pub fn text(&self) -> String {
        let money = |usd: f64| format!("${usd:.2}");
        let mut lines = Vec::new();
        for error in &self.errors {
            lines.push(format!(
                "Limits in {} cannot be read ({}); stored value: {}. Every run needs approval \
                 and none can be approved until they are set again or cleared \
                 (`ax run budget --clear`).",
                error.file, error.error, error.raw
            ));
        }
        if self.limits.is_empty() && self.errors.is_empty() {
            lines.push("No orchestration limits are set.".to_string());
        } else if !self.limits.is_empty() {
            lines.push("Orchestration limits (UTC periods):".to_string());
        }
        for entry in &self.usage {
            let line = match (entry.limit, entry.used, entry.remaining) {
                (Some(limit), Some(used), Some(remaining)) if entry.unit == "runs" => format!(
                    "  {}: {used} of {limit} used, {remaining} remaining ({})",
                    entry.label, entry.kind
                ),
                (Some(limit), Some(used), Some(remaining)) => {
                    let reserved = match entry.reserved_usd {
                        Some(reserved) if reserved > 0.0 => format!(
                            " ({} of it reserved without a reported cost)",
                            money(reserved)
                        ),
                        _ => String::new(),
                    };
                    format!(
                        "  {}: {} of {} used{reserved}, {} remaining ({})",
                        entry.label,
                        money(used),
                        money(limit),
                        money(remaining),
                        entry.kind
                    )
                }
                _ => format!(
                    "  {}: {} ({})",
                    entry.label,
                    entry.note.as_deref().unwrap_or_default(),
                    entry.kind
                ),
            };
            lines.push(line);
        }
        for binding in &self.limits {
            if let Some(default) = binding.limit.per_run_default_usd {
                lines.push(format!(
                    "  {} ({}): a run whose agent sets no budget.maxCostUsd reserves {}",
                    binding.limit.name(),
                    binding.limit.period.as_str(),
                    money(default)
                ));
            }
        }
        if self.agents.is_empty() {
            lines.push("Cost per agent: no attempt recorded".to_string());
        } else {
            lines.push("Cost per agent, every attempt:".to_string());
            for agent in &self.agents {
                lines.push(format!("  {}: {}", agent.id, agent.cost));
            }
        }
        lines.join("\n")
    }
}

/// The run a budget check is for: what decides which limits apply to it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BudgetTarget {
    pub agent_id: String,
    pub vendor: Option<String>,
    pub schedule_id: Option<String>,
    pub workflow_run_id: Option<String>,
}

/// The pre-11-B project limits as scoped limits (SPEC-11 Q11-5): the day
/// stays a day, the 30 days become a calendar month, and the per-run
/// default goes with each (with a day limit of its own when it is the only
/// value).
pub fn legacy_limits(old: &PeriodLimits) -> Vec<OrchestrationLimit> {
    let project = |period, max_runs: Option<i64>, max_cost_usd| OrchestrationLimit {
        scope: LimitScope::Project,
        target: None,
        period,
        max_runs: max_runs.and_then(|runs| u64::try_from(runs).ok()),
        max_cost_usd,
        per_run_default_usd: old.per_run_default_usd,
    };
    let mut out = Vec::new();
    if old.max_runs_per_day.is_some()
        || old.max_cost_per_day_usd.is_some()
        || (old.max_cost_per_30_days_usd.is_none() && old.per_run_default_usd.is_some())
    {
        out.push(project(
            LimitPeriod::Day,
            old.max_runs_per_day,
            old.max_cost_per_day_usd,
        ));
    }
    if old.max_cost_per_30_days_usd.is_some() {
        out.push(project(
            LimitPeriod::Month,
            None,
            old.max_cost_per_30_days_usd,
        ));
    }
    out
}

/// The flag that says the pre-11-B `period_limits` were moved into the
/// budget settings. The old key stays readable for an older ax, but is no
/// longer read here once this is set.
const MIGRATED_FLAG: &str = "period_limits_migrated";

/// The limits that bind now, read in `conn`, narrowest first, and why some
/// cannot be read. Besides the budget settings, the pre-11-B project limits
/// and the machine's `monthlyLimitUsd` bind until they are migrated, so a
/// project that has not migrated yet is not left without its limits.
async fn binding_limits(
    conn: &mut sqlx::SqliteConnection,
    machine: &crate::settings::MachineSettings,
) -> Result<(Vec<BindingLimit>, Vec<LimitsError>)> {
    let mut limits: Vec<BindingLimit> = machine
        .limits
        .limits
        .iter()
        .map(|limit| BindingLimit {
            limit: limit.clone(),
            source: limit.scope.file().to_string(),
        })
        .collect();
    let mut errors = machine.limits.errors.clone();
    let migrated: Option<String> =
        sqlx::query_scalar("SELECT value FROM orch_flags WHERE key = ?1")
            .bind(MIGRATED_FLAG)
            .fetch_optional(&mut *conn)
            .await?;
    if migrated.is_none() {
        let value: Option<String> =
            sqlx::query_scalar("SELECT value FROM orch_flags WHERE key = 'period_limits'")
                .fetch_optional(&mut *conn)
                .await?;
        let stored = StoredLimits::read(value);
        match (&stored.error, &stored.raw) {
            (Some(error), raw) => errors.push(LimitsError {
                file: "orch_flags.period_limits".into(),
                raw: raw.clone().unwrap_or_default(),
                error: error.clone(),
            }),
            _ => {
                limits.extend(
                    legacy_limits(&stored.limits)
                        .into_iter()
                        .map(|limit| BindingLimit {
                            limit,
                            source: "orch_flags.period_limits".into(),
                        }),
                )
            }
        }
    }
    if let Some(limit) = machine.monthly_limit_usd {
        limits.push(BindingLimit {
            limit: OrchestrationLimit {
                scope: LimitScope::Installation,
                target: None,
                period: LimitPeriod::Month,
                max_runs: None,
                max_cost_usd: Some(limit),
                per_run_default_usd: None,
            },
            source: "orchestration.monthlyLimitUsd".into(),
        });
    }
    limits.sort_by_key(|binding| (binding.limit.scope, binding.limit.period));
    Ok((limits, errors))
}

/// Why runs need approval when something set cannot be read (SPEC-11 U2).
fn unreadable(errors: &[LimitsError]) -> Option<String> {
    errors.first().map(|error| {
        format!(
            "the orchestration limits in {} cannot be read ({}), so every run needs approval \
             and none can be approved; set them again or clear them (`ax run budget --clear`, \
             or the admin's Budgets page)",
            error.file, error.error
        )
    })
}

/// The SQL condition that picks a scope's runs out of `orch_runs r`: `?5`
/// is the scope, `?3` the target. One static statement for every scope.
macro_rules! scope_filter {
    () => {
        "CASE ?5
        WHEN 'agent' THEN r.agent_id = ?3
        WHEN 'vendor' THEN r.vendor = ?3
        WHEN 'schedule' THEN r.schedule_id = ?3
        WHEN 'workflow' THEN r.workflow_run_id IN
            (SELECT id FROM orch_workflow_runs WHERE workflow_id = ?3)
        ELSE 1 END"
    };
}

/// Money used in a period by a scope, over the ledger by its time index:
/// `?1` and `?2` the period, `?3` the target, `?5` the scope.
pub(crate) const SPENT_SQL: &str = concat!(
    "SELECT TOTAL(COALESCE(",
    settled_reported!(),
    ", l.reserved_usd, 0.0)),
            TOTAL(CASE WHEN ",
    settled_reported!(),
    " IS NULL THEN COALESCE(l.reserved_usd, 0.0) ELSE 0.0 END)
     FROM orch_budget_ledger l JOIN orch_runs r ON r.id = l.run_id
     WHERE l.at >= ?1 AND l.at < ?2 AND r.state != 'skipped' AND ",
    scope_filter!()
);

/// Runs a scope started in a period, by the creation-time index: `?1` and
/// `?2` the period, `?3` the target, `?4` the run left out, `?5` the scope.
pub(crate) const STARTED_SQL: &str = concat!(
    "SELECT COUNT(*) FROM orch_runs r WHERE r.created_at >= ?1 AND r.created_at < ?2
     AND r.id != ?4 AND r.state NOT IN ('skipped', 'budget_exceeded') AND ",
    scope_filter!()
);

/// The target a scope's filter is bound with.
fn scope_target(limit: &OrchestrationLimit) -> Option<String> {
    limit
        .scope
        .needs_target()
        .then(|| limit.target.clone())
        .flatten()
}

/// Money used in `[since, until)` by the runs of `limit`'s scope, over the
/// budget ledger, and the part of it that is reservations without a
/// reported cost. An attempt counts its reported cost, or its reservation
/// when none was reported: unknown is never zero. A run skipped from the
/// queue never started and counts nothing.
async fn spent(
    conn: &mut sqlx::SqliteConnection,
    limit: &OrchestrationLimit,
    (since, until): (i64, i64),
) -> Result<(f64, f64)> {
    let (used, reserved): (f64, f64) = sqlx::query_as(SPENT_SQL)
        .bind(since)
        .bind(until)
        .bind(scope_target(limit))
        .bind("")
        .bind(limit.scope.as_str())
        .fetch_one(&mut *conn)
        .await?;
    Ok((used, reserved))
}

/// Runs of `limit`'s scope started in `[since, until)`, refused and skipped
/// ones left out, and the run `exclude`.
async fn started(
    conn: &mut sqlx::SqliteConnection,
    limit: &OrchestrationLimit,
    (since, until): (i64, i64),
    exclude: &str,
) -> Result<i64> {
    Ok(sqlx::query_scalar(STARTED_SQL)
        .bind(since)
        .bind(until)
        .bind(scope_target(limit))
        .bind(exclude)
        .bind(limit.scope.as_str())
        .fetch_one(&mut *conn)
        .await?)
}

/// `agent reviewer: runs per ISO week`, as a report labels a limit.
fn usage_label(limit: &OrchestrationLimit, what: &str) -> String {
    let per = match limit.period {
        LimitPeriod::Day => "per UTC day",
        LimitPeriod::Week => "per ISO week (UTC)",
        LimitPeriod::Month => "per calendar month (UTC)",
    };
    format!("{}: {what} {per}", limit.name())
}

/// The limits with their use now, and the cost per agent.
pub async fn budget_report(
    pool: &SqlitePool,
    machine: &crate::settings::MachineSettings,
) -> Result<BudgetReport> {
    ensure_schema(pool).await?;
    let mut conn = pool.acquire().await?;
    let (limits, errors) = binding_limits(&mut conn, machine).await?;
    let now = now_ms();
    let mut usage = Vec::new();
    for binding in &limits {
        let limit = &binding.limit;
        let window = limit.period.window(now);
        let base = |key: &str, label: String, unit: &str| LimitUsage {
            key: key.into(),
            label,
            scope: Some(limit.scope.as_str().into()),
            target: limit.target.clone(),
            period: Some(limit.period.as_str().into()),
            period_start: Some(window.0),
            period_end: Some(window.1),
            kind: "hard".into(),
            unit: unit.into(),
            limit: None,
            used: None,
            remaining: None,
            reserved_usd: None,
            note: None,
        };
        if let Some(max) = limit.max_runs {
            let used = started(&mut conn, limit, window, "").await? as f64;
            usage.push(LimitUsage {
                limit: Some(max as f64),
                used: Some(used),
                remaining: Some((max as f64 - used).max(0.0)),
                ..base("maxRuns", usage_label(limit, "runs"), "runs")
            });
        }
        if let Some(max) = limit.max_cost_usd {
            let (used, reserved) = spent(&mut conn, limit, window).await?;
            usage.push(LimitUsage {
                limit: Some(max),
                used: Some(used),
                remaining: Some((max - used).max(0.0)),
                reserved_usd: Some(reserved),
                note: Some(
                    "checked before each run with its reservation; an attempt without a \
                     reported cost counts its reservation"
                        .into(),
                ),
                ..base("maxCostUsd", usage_label(limit, "cost"), "usd")
            });
        }
    }
    usage.push(LimitUsage {
        key: "budget.maxCostUsd".into(),
        label: "per-run cost cap (post-hoc)".into(),
        scope: None,
        target: None,
        period: None,
        period_start: None,
        period_end: None,
        kind: "estimate".into(),
        unit: "usd".into(),
        limit: None,
        used: None,
        remaining: None,
        reserved_usd: None,
        note: Some(
            "each agent's own cap, checked after the run against the cost the runtime \
             reported; a run is not stopped when it passes it"
                .into(),
        ),
    });
    drop(conn);
    let source = if !errors.is_empty() {
        "unreadable"
    } else if limits.is_empty() {
        "none"
    } else {
        "settings"
    };
    Ok(BudgetReport {
        source: source.into(),
        raw: errors.first().map(|error| error.raw.clone()),
        error: errors.first().map(|error| error.error.clone()),
        errors,
        limits,
        usage,
        agents: agent_costs(pool).await?,
    })
}

pub const DAY_MS: i64 = 86_400_000;

/// What a new run meets when it is checked against the limits.
enum BudgetVerdict {
    Fits,
    /// A money limit is set and this run's cost cannot be bounded, or the
    /// limits cannot be read.
    NeedsApproval(String),
    Over(String),
}

/// The workflow a workflow run is of.
async fn workflow_of(
    conn: &mut sqlx::SqliteConnection,
    workflow_run_id: Option<&str>,
) -> Result<Option<String>> {
    let Some(id) = workflow_run_id else {
        return Ok(None);
    };
    Ok(
        sqlx::query_scalar("SELECT workflow_id FROM orch_workflow_runs WHERE id = ?1")
            .bind(id)
            .fetch_optional(&mut *conn)
            .await?,
    )
}

/// The limits of `limits` that bind a run of `target`: project and
/// installation limits always, the others when their target is the run's
/// agent, vendor, schedule or workflow. Narrowest first, as given.
fn applying<'a>(
    limits: &'a [BindingLimit],
    target: &BudgetTarget,
    workflow: Option<&str>,
) -> Vec<&'a OrchestrationLimit> {
    limits
        .iter()
        .map(|binding| &binding.limit)
        .filter(|limit| {
            let id = limit.target.as_deref();
            match limit.scope {
                LimitScope::Project | LimitScope::Installation => true,
                LimitScope::Agent => id == Some(target.agent_id.as_str()),
                LimitScope::Vendor => id.is_some() && id == target.vendor.as_deref(),
                LimitScope::Schedule => id.is_some() && id == target.schedule_id.as_deref(),
                LimitScope::Workflow => id.is_some() && id == workflow,
            }
        })
        .collect()
}

/// The target of run `id` as stored.
async fn target_of(conn: &mut sqlx::SqliteConnection, id: &str) -> Result<BudgetTarget> {
    let row = sqlx::query(
        "SELECT agent_id, vendor, schedule_id, workflow_run_id FROM orch_runs WHERE id = ?1",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or_else(|| Error::not_found("run", id.to_string()))?;
    Ok(BudgetTarget {
        agent_id: row.try_get("agent_id")?,
        vendor: row.try_get("vendor")?,
        schedule_id: row.try_get("schedule_id")?,
        workflow_run_id: row.try_get("workflow_run_id")?,
    })
}

/// What a run of `target` would reserve when its agent sets no cost bound:
/// the `perRunDefaultUsd` of the narrowest limit that applies and sets one,
/// with that limit's name and period; else none (the machine's
/// `defaultMaxCostUsd` comes after it). What the agent preview shows.
pub async fn per_run_default(
    pool: &SqlitePool,
    machine: &crate::settings::MachineSettings,
    target: &BudgetTarget,
) -> Result<Option<(f64, String)>> {
    ensure_schema(pool).await?;
    let mut conn = pool.acquire().await?;
    let (limits, _) = binding_limits(&mut conn, machine).await?;
    let workflow = workflow_of(&mut conn, target.workflow_run_id.as_deref()).await?;
    Ok(applying(&limits, target, workflow.as_deref())
        .into_iter()
        .find_map(|limit| {
            limit
                .per_run_default_usd
                .map(|usd| (usd, format!("{} ({})", limit.name(), limit.period.as_str())))
        }))
}

/// What a run is checked with: the limits that bind it now, read in `tx`,
/// and what the run reserves. Every limit that applies to the run binds it:
/// the project's, its agent's, its schedule's, its workflow's, its
/// vendor's and the installation's (SPEC-11 U3). The reserve is the run's
/// own bound (its agent's `budget.maxCostUsd`), else the `perRunDefaultUsd`
/// of the narrowest applying limit that sets one, else the machine's
/// `defaultMaxCostUsd` (U1, Q11-4). The narrowest limit that refuses is
/// named.
///
/// Runs inside the transaction that stores the run's move (its insert, its
/// approval or its retry), so two runs cannot both take the last of a limit.
/// The run `id` is left out of the run count; its earlier attempts' ledger
/// rows count, as they spent.
async fn budget_verdict(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    id: &str,
    target: &BudgetTarget,
    own_bound: Option<f64>,
    machine: &crate::settings::MachineSettings,
) -> Result<(BudgetVerdict, Option<f64>)> {
    let (limits, errors) = binding_limits(tx, machine).await?;
    let workflow = workflow_of(tx, target.workflow_run_id.as_deref()).await?;
    let applying = applying(&limits, target, workflow.as_deref());
    let per_run_default = applying.iter().find_map(|limit| limit.per_run_default_usd);
    let reserve = own_bound
        .or(per_run_default)
        .or(machine.default_max_cost_usd);
    // Limits that cannot be read fail closed (SPEC-11 U2).
    if let Some(reason) = unreadable(&errors) {
        return Ok((BudgetVerdict::NeedsApproval(reason), reserve));
    }
    let now = now_ms();
    for limit in applying {
        let window = limit.period.window(now);
        let name = limit.name();
        let period = limit.period.adjective();
        if let Some(max) = limit.max_runs {
            let started = started(tx, limit, window, id).await?;
            if started >= max as i64 {
                return Ok((
                    BudgetVerdict::Over(format!(
                        "{name}: {period} runs: {started} started, the limit is {max}"
                    )),
                    reserve,
                ));
            }
        }
        if let Some(max) = limit.max_cost_usd {
            let Some(reserve) = reserve else {
                return Ok((BudgetVerdict::NeedsApproval(NO_BOUND.into()), None));
            };
            let (used, _) = spent(tx, limit, window).await?;
            if used + reserve > max {
                return Ok((
                    BudgetVerdict::Over(format!(
                        "{name}: {period} cost ${used:.2} used + ${reserve:.2} reserve passes ${max:.2}"
                    )),
                    Some(reserve),
                ));
            }
        }
    }
    Ok((BudgetVerdict::Fits, reserve))
}

/// Why a run waits for approval, and an approval is refused, when a money
/// limit is set and nothing bounds the run's cost.
const NO_BOUND: &str = "a cost limit is set and this agent has no budget.maxCostUsd, so its cost \
     cannot be bounded; set budget.maxCostUsd on the agent, perRunDefaultUsd on a limit that \
     applies (`ax run budget --per-run-default`), or the machine's \
     orchestration.defaultMaxCostUsd";

/// The settings file a scope's limits are stored in.
fn limits_file(
    files: &crate::settings::ConfigFiles,
    scope: LimitScope,
) -> Result<std::path::PathBuf> {
    match scope {
        LimitScope::Installation => files.machine.clone().ok_or_else(|| {
            Error::Invalid("the machine config file (~/.ax/config.json) is not known".into())
        }),
        _ => files
            .project_root
            .as_ref()
            .map(|root| root.join(ax_usage::budget_limits::PROJECT_FILE))
            .ok_or_else(|| Error::Invalid("the project's ax.json is not known".into())),
    }
}

/// Store `limit` in the budget settings, in place of one with the same
/// scope, target and period: installation limits in `~/.ax/config.json`,
/// the others in the project's `ax.json` (SPEC-11 U3). Audited as
/// `budget.set`.
pub async fn set_limit(
    pool: &SqlitePool,
    files: &crate::settings::ConfigFiles,
    limit: &OrchestrationLimit,
    actor: &str,
) -> Result<()> {
    ensure_schema(pool).await?;
    limit.validate().map_err(Error::Invalid)?;
    let path = limits_file(files, limit.scope)?;
    ax_usage::budget_limits::save_orchestration_limit(&path, limit).map_err(Error::Invalid)?;
    let text = serde_json::to_string(limit).map_err(|e| Error::Invalid(e.to_string()))?;
    audit(pool, actor, "budget.set", limit.scope.as_str(), &text).await
}

/// Remove the limit with this scope, target and period. True when one was
/// set. Audited as `budget.remove`.
pub async fn remove_limit(
    pool: &SqlitePool,
    files: &crate::settings::ConfigFiles,
    scope: LimitScope,
    target: Option<&str>,
    period: LimitPeriod,
    actor: &str,
) -> Result<bool> {
    ensure_schema(pool).await?;
    let path = limits_file(files, scope)?;
    let removed = ax_usage::budget_limits::remove_orchestration_limit(&path, scope, target, period)
        .map_err(Error::Invalid)?;
    if removed {
        let detail = serde_json::json!({ "scope": scope, "target": target, "period": period });
        audit(
            pool,
            actor,
            "budget.remove",
            scope.as_str(),
            &detail.to_string(),
        )
        .await?;
    }
    Ok(removed)
}

/// Remove every limit of `scope`, and every entry of its file that cannot
/// be read, so limits that fail closed can always be cleared (SPEC-11 U2).
/// Clearing the project scope also ends the pre-11-B `period_limits`: they
/// are no longer read, also when they cannot be parsed. Audited as
/// `budget.clear`.
pub async fn clear_limits(
    pool: &SqlitePool,
    files: &crate::settings::ConfigFiles,
    scope: LimitScope,
    actor: &str,
) -> Result<usize> {
    ensure_schema(pool).await?;
    let path = limits_file(files, scope)?;
    let removed = ax_usage::budget_limits::clear_orchestration_limits(&path, Some(scope))
        .map_err(Error::Invalid)?;
    if scope == LimitScope::Project {
        claim_unset_flag(pool, MIGRATED_FLAG, &now_ms().to_string()).await?;
    }
    audit(
        pool,
        actor,
        "budget.clear",
        scope.as_str(),
        &format!("{removed} entries"),
    )
    .await?;
    Ok(removed)
}

/// What `ax run budget` and MCP `limitsSet` change when they name no scope:
/// the project's limits per UTC day and per calendar month, in the terms of
/// before 11-B. `maxCostPer30DaysUsd` is the old name of the month (SPEC-11
/// Q11-5). An absent value keeps what is set.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectLimitsPatch {
    #[serde(default)]
    pub max_runs_per_day: Option<i64>,
    #[serde(default)]
    pub max_cost_per_day_usd: Option<f64>,
    #[serde(default, alias = "maxCostPer30DaysUsd")]
    pub max_cost_per_month_usd: Option<f64>,
    /// Goes with each project limit set; with none, with a day limit of its own.
    #[serde(default)]
    pub per_run_default_usd: Option<f64>,
}

impl ProjectLimitsPatch {
    pub fn is_empty(&self) -> bool {
        *self == ProjectLimitsPatch::default()
    }
}

/// Apply `patch` to the project's day and month limits in `ax.json`. Every
/// value is checked before anything is written. Audited as `budget.set`.
pub async fn set_project_limits(
    pool: &SqlitePool,
    files: &crate::settings::ConfigFiles,
    patch: &ProjectLimitsPatch,
    actor: &str,
) -> Result<()> {
    ensure_schema(pool).await?;
    if patch.max_runs_per_day.is_some_and(|runs| runs <= 0) {
        return Err(Error::Invalid("project: maxRuns is above 0".into()));
    }
    let root = files
        .project_root
        .as_deref()
        .ok_or_else(|| Error::Invalid("the project's ax.json is not known".into()))?;
    let stored = ax_usage::budget_limits::load_orchestration_limits(None, Some(root));
    let current = |period| {
        stored
            .limits
            .iter()
            .find(|limit| limit.scope == LimitScope::Project && limit.period == period)
            .cloned()
            .unwrap_or(OrchestrationLimit {
                scope: LimitScope::Project,
                target: None,
                period,
                max_runs: None,
                max_cost_usd: None,
                per_run_default_usd: None,
            })
    };
    let mut day = current(LimitPeriod::Day);
    let mut month = current(LimitPeriod::Month);
    if let Some(runs) = patch.max_runs_per_day {
        day.max_runs = u64::try_from(runs).ok();
    }
    if let Some(cost) = patch.max_cost_per_day_usd {
        day.max_cost_usd = Some(cost);
    }
    if let Some(cost) = patch.max_cost_per_month_usd {
        month.max_cost_usd = Some(cost);
    }
    let set = |limit: &OrchestrationLimit| {
        limit.max_runs.is_some()
            || limit.max_cost_usd.is_some()
            || limit.per_run_default_usd.is_some()
    };
    if let Some(default) = patch.per_run_default_usd {
        let month_set = set(&month);
        if set(&day) || !month_set {
            day.per_run_default_usd = Some(default);
        }
        if month_set {
            month.per_run_default_usd = Some(default);
        }
    }
    let changed: Vec<&OrchestrationLimit> = [&day, &month].into_iter().filter(|l| set(l)).collect();
    for limit in &changed {
        limit.validate().map_err(Error::Invalid)?;
    }
    for limit in changed {
        set_limit(pool, files, limit, actor).await?;
    }
    Ok(())
}

/// What [`migrate_period_limits`] moved.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitsMigration {
    /// The machine's `monthlyLimitUsd`, now an installation month limit.
    pub machine_monthly_usd: Option<f64>,
    /// The project limits written to `ax.json` from `orch_flags.period_limits`.
    pub project: Vec<OrchestrationLimit>,
    /// Why the old project limits were not moved: they cannot be parsed.
    /// They keep failing closed until they are cleared.
    pub unreadable: Option<String>,
}

/// Moves the limits of before 11-B into the budget settings, once (SPEC-11
/// Q11-5): the project's `orch_flags.period_limits` into `ax.json` (a day
/// stays a day, 30 days become a calendar month; a limit with the same
/// scope and period set there already is kept), and the machine's
/// `orchestration.monthlyLimitUsd` into an installation month limit in
/// `~/.ax/config.json`, where the old key is removed. The project's old key
/// is left as it is, readable for an older ax, and is no longer read or
/// written once `period_limits_migrated` is set. Running it again does
/// nothing. Called only while the module is on.
pub async fn migrate_period_limits(
    pool: &SqlitePool,
    files: &crate::settings::ConfigFiles,
) -> Result<LimitsMigration> {
    ensure_schema(pool).await?;
    let mut report = LimitsMigration::default();
    if let Some(machine) = &files.machine {
        report.machine_monthly_usd =
            ax_usage::budget_limits::migrate_machine_monthly_limit(machine)
                .map_err(Error::Invalid)?;
    }
    let Some(root) = &files.project_root else {
        return Ok(report);
    };
    if flag(pool, MIGRATED_FLAG).await?.is_some() {
        return Ok(report);
    }
    let value: Option<String> =
        sqlx::query_scalar("SELECT value FROM orch_flags WHERE key = 'period_limits'")
            .fetch_optional(pool)
            .await?;
    if value.is_none() {
        return Ok(report);
    }
    let stored = StoredLimits::read(value);
    if let Some(error) = stored.error {
        report.unreadable = Some(error);
        return Ok(report);
    }
    let path = root.join(ax_usage::budget_limits::PROJECT_FILE);
    let existing = ax_usage::budget_limits::load_orchestration_limits(None, Some(root));
    for limit in legacy_limits(&stored.limits) {
        if existing.limits.iter().any(|other| other.same_key(&limit)) {
            continue;
        }
        ax_usage::budget_limits::save_orchestration_limit(&path, &limit).map_err(Error::Invalid)?;
        report.project.push(limit);
    }
    if claim_unset_flag(pool, MIGRATED_FLAG, &now_ms().to_string()).await? {
        let detail = serde_json::to_string(&report).map_err(|e| Error::Invalid(e.to_string()))?;
        audit(pool, "system", "budget.migrate", "project", &detail).await?;
    }
    Ok(report)
}

/// The attempt the run is on reserves `reserve`: its ledger row, and the
/// run's `reserved_usd` as the latest attempt's. A row that exists is kept.
async fn reserve_attempt(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    id: &str,
    reserve: Option<f64>,
) -> Result<()> {
    sqlx::query("UPDATE orch_runs SET reserved_usd = ?1 WHERE id = ?2")
        .bind(reserve)
        .bind(id)
        .execute(&mut **tx)
        .await?;
    sqlx::query(
        "INSERT INTO orch_budget_ledger (run_id, attempt, reserved_usd, reported_usd, kind, at)
         SELECT id, attempt, ?1, NULL, 'reserved', ?2 FROM orch_runs WHERE id = ?3
         ON CONFLICT (run_id, attempt) DO NOTHING",
    )
    .bind(reserve)
    .bind(now_ms())
    .bind(id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Read one run.
pub async fn get_run(pool: &SqlitePool, id: &str) -> Result<Run> {
    ensure_schema(pool).await?;
    let row = sqlx::query(concat!(
        "SELECT ",
        crate::schema::run_columns!(),
        " FROM orch_runs WHERE id = ?1"
    ))
    .bind(id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| Error::not_found("run", id.to_string()))?;
    run_from(&row)
}

/// A worker's right to write a run: the lease owner and the fencing token of
/// its claim (SPEC-05 X2). Every write a worker makes takes one; a write whose
/// token is not the run's current one is refused with [`Error::StaleWorker`].
/// Writes by a person are the `*_by_person` functions and take none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fence {
    pub run_id: String,
    pub owner: String,
    pub token: i64,
}

impl Fence {
    /// The fence of a run a worker just claimed.
    pub fn of(run: &Run) -> Result<Fence> {
        let owner = run
            .lease_owner
            .clone()
            .ok_or_else(|| Error::StaleWorker(run.id.clone()))?;
        Ok(Fence {
            run_id: run.id.clone(),
            owner,
            token: run.fencing,
        })
    }
}

/// Take the run's row for this transaction, as long as the fence still holds:
/// the token is the run's, and the lease is the worker's or was given up by
/// the worker's own last move. The first statement writes, so two writers of
/// one run are serialized.
async fn hold(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>, fence: &Fence) -> Result<()> {
    let held = sqlx::query(
        "UPDATE orch_runs SET state = state
         WHERE id = ?1 AND fencing = ?2 AND (lease_owner = ?3 OR lease_owner IS NULL)",
    )
    .bind(&fence.run_id)
    .bind(fence.token)
    .bind(&fence.owner)
    .execute(&mut **tx)
    .await?
    .rows_affected();
    if held == 0 {
        // Gone, or another claim (or a person) took it.
        get_one(&mut **tx, &fence.run_id).await?;
        return Err(Error::StaleWorker(fence.run_id.clone()));
    }
    Ok(())
}

async fn get_one<'e, E>(executor: E, id: &str) -> Result<sqlx::sqlite::SqliteRow>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    sqlx::query(concat!(
        "SELECT ",
        crate::schema::run_columns!(),
        " FROM orch_runs WHERE id = ?1"
    ))
    .bind(id)
    .fetch_optional(executor)
    .await?
    .ok_or_else(|| Error::not_found("run", id.to_string()))
}

/// Move a run, inside `tx`, from its stored state to `to`. Refused when the
/// edge is not allowed. A move by a person that takes the run away from its
/// worker raises the fencing token, so that worker writes nothing more.
async fn move_run(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    id: &str,
    to: RunState,
    message: &str,
    by_person: bool,
) -> Result<()> {
    let row = get_one(&mut **tx, id).await?;
    let from = RunState::parse(&row.try_get::<String, _>("state")?)?;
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
            lease_expires_at = CASE WHEN ?4 THEN lease_expires_at ELSE NULL END,
            fencing = CASE WHEN ?5 THEN fencing + 1 ELSE fencing END
         WHERE id = ?6",
    )
    .bind(to.as_str())
    .bind(now)
    .bind(to.is_finished())
    .bind(to.is_active())
    .bind(by_person && from.is_active() && !to.is_active())
    .bind(id)
    .execute(&mut **tx)
    .await?;
    if !to.is_active() {
        // The run's token stops counting when it is no longer active.
        sqlx::query("DELETE FROM orch_run_tokens WHERE run_id = ?1")
            .bind(id)
            .execute(&mut **tx)
            .await?;
    }
    add_event(tx, id, Some(from), to, message).await
}

/// A person (or the system acting for one: the kill switch, the module going
/// off, recovery) moves a run. An invalid move is refused.
pub async fn transition_by_person(
    pool: &SqlitePool,
    id: &str,
    to: RunState,
    message: &str,
) -> Result<Run> {
    let mut tx = crate::schema::begin_write(pool).await?;
    // The first statement writes, so two movers of one run are serialized.
    sqlx::query("UPDATE orch_runs SET state = state WHERE id = ?1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    move_run(&mut tx, id, to, message, true).await?;
    tx.commit().await?;
    get_run(pool, id).await
}

/// A worker moves the run it holds. Refused when the fence no longer holds.
pub async fn transition_fenced(
    pool: &SqlitePool,
    fence: &Fence,
    to: RunState,
    message: &str,
) -> Result<Run> {
    let mut tx = crate::schema::begin_write(pool).await?;
    hold(&mut tx, fence).await?;
    move_run(&mut tx, &fence.run_id, to, message, false).await?;
    tx.commit().await?;
    get_run(pool, &fence.run_id).await
}

/// The snapshot as it may be stored: every value redacted, except the
/// agent's grants. A grant's name (`env:GITHUB_TOKEN`) looks like a secret
/// key, but its value is always `unenforced-accepted`; a replay reads it back.
fn redact_snapshot(snapshot: &serde_json::Value) -> serde_json::Value {
    let mut out = ax_utils::redact::redact_json(snapshot);
    if let (Some(grants), Some(slot)) = (
        snapshot.pointer("/agent/grants"),
        out.pointer_mut("/agent/grants"),
    ) {
        let only_grants = grants.as_object().is_some_and(|map| {
            map.values()
                .all(|value| value.as_str() == Some("unenforced-accepted"))
        });
        if only_grants {
            *slot = grants.clone();
        }
    }
    out
}

/// A worker stores what its run was given: the sealed snapshot and the
/// working directory. The snapshot is redacted value by value here, then
/// sealed: its canonical JSON is stored with its SHA-256, which is returned.
/// No caller can store it unredacted (SPEC-05 X1).
pub async fn store_snapshot(
    pool: &SqlitePool,
    fence: &Fence,
    snapshot: &serde_json::Value,
    workdir: &str,
) -> Result<String> {
    let snapshot = crate::canonical_json(&redact_snapshot(snapshot))?;
    let hash = crate::content_hash(&snapshot);
    let snapshot = snapshot.as_str();
    let hash = hash.as_str();
    let mut tx = crate::schema::begin_write(pool).await?;
    hold(&mut tx, fence).await?;
    // The manifest is the sealed record (SPEC-05 X20); `snapshot` keeps the
    // same body for readers of older runs.
    let manifest = uuid::Uuid::new_v4().simple().to_string();
    sqlx::query(
        "INSERT INTO orch_context_manifests (id, run_id, hash, body, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )
    .bind(&manifest)
    .bind(&fence.run_id)
    .bind(hash)
    .bind(snapshot)
    .bind(now_ms())
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE orch_runs SET snapshot = ?1, snapshot_hash = ?2, workdir = ?3, manifest_id = ?4
         WHERE id = ?5",
    )
    .bind(snapshot)
    .bind(hash)
    .bind(workdir)
    .bind(&manifest)
    .bind(&fence.run_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(hash.to_string())
}

/// A worker writes a note to its run's history without changing its state,
/// such as a context that could not be built.
pub async fn note_fenced(pool: &SqlitePool, fence: &Fence, message: &str) -> Result<()> {
    let mut tx = crate::schema::begin_write(pool).await?;
    hold(&mut tx, fence).await?;
    let state: String = sqlx::query_scalar("SELECT state FROM orch_runs WHERE id = ?1")
        .bind(&fence.run_id)
        .fetch_one(&mut *tx)
        .await?;
    let state = RunState::parse(&state)?;
    add_event(&mut tx, &fence.run_id, Some(state), state, message).await?;
    tx.commit().await?;
    Ok(())
}

/// The sealed body of a run: its context manifest (SPEC-05 X20), or the
/// snapshot of a run from before manifests.
pub async fn sealed_body(pool: &SqlitePool, id: &str) -> Result<serde_json::Value> {
    let row: Option<(Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT m.body, r.snapshot FROM orch_runs r
         LEFT JOIN orch_context_manifests m ON m.id = r.manifest_id WHERE r.id = ?1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let text = row
        .and_then(|(manifest, snapshot)| manifest.or(snapshot))
        .ok_or_else(|| Error::not_found("the snapshot of run", id.to_string()))?;
    serde_json::from_str(&text).map_err(|error| Error::Invalid(error.to_string()))
}

/// A run's context manifest: its id, hash and body.
pub async fn manifest(
    pool: &SqlitePool,
    id: &str,
) -> Result<Option<(String, String, serde_json::Value)>> {
    let row: Option<(String, String, String)> = sqlx::query_as(
        "SELECT m.id, m.hash, m.body FROM orch_runs r
         JOIN orch_context_manifests m ON m.id = r.manifest_id WHERE r.id = ?1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    row.map(|(id, hash, body)| {
        serde_json::from_str(&body)
            .map(|body| (id, hash, body))
            .map_err(|error| Error::Invalid(error.to_string()))
    })
    .transpose()
}

/// A worker records the process group of its run, so recovery after a crash
/// can stop it.
pub async fn record_group(pool: &SqlitePool, fence: &Fence, pid: u32) -> Result<()> {
    let record = crate::exec::group_record(pid).await;
    let mut tx = crate::schema::begin_write(pool).await?;
    hold(&mut tx, fence).await?;
    sqlx::query("INSERT OR REPLACE INTO orch_flags (key, value, updated_at) VALUES (?1, ?2, ?3)")
        .bind(format!("pgroup:{}", fence.run_id))
        .bind(record)
        .bind(now_ms())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// A worker gives its run process a new run token (SPEC-05 X12) and gets it
/// back to pass on. Only the token's hash is stored.
pub async fn issue_token(pool: &SqlitePool, fence: &Fence) -> Result<String> {
    let token = crate::gate::new_token()?;
    let mut tx = crate::schema::begin_write(pool).await?;
    hold(&mut tx, fence).await?;
    crate::gate::store_token(&mut tx, &fence.run_id, &token).await?;
    tx.commit().await?;
    Ok(token)
}

/// A worker forgets the process group of its run once the group is stopped.
pub async fn forget_group(pool: &SqlitePool, fence: &Fence) -> Result<()> {
    let mut tx = crate::schema::begin_write(pool).await?;
    hold(&mut tx, fence).await?;
    sqlx::query("DELETE FROM orch_flags WHERE key = ?1")
        .bind(format!("pgroup:{}", fence.run_id))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// How a run's process ended, as its worker saw it.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub state: RunState,
    pub message: String,
    pub exit_code: Option<i64>,
    pub output: Option<String>,
    pub cost_usd: Option<f64>,
    pub turns: Option<i64>,
    pub vendor_session: Option<String>,
}

/// A worker stores how its run ended, in one transaction. When a person
/// cancelled the run before the process ended, the run is `cancelled` and its
/// output is kept: a cancel that came first wins, and the race is no error
/// (SPEC-05 X3).
pub async fn finish(pool: &SqlitePool, fence: &Fence, outcome: Outcome) -> Result<Run> {
    finish_or_retry(pool, fence, outcome, None)
        .await
        .map(|(run, _)| run)
}

/// The next attempt a worker asks for when its attempt fails.
#[derive(Debug, Clone, PartialEq)]
pub struct Requeue {
    pub reason: String,
    pub delay_ms: i64,
    /// The machine settings the next attempt's reservation and budget
    /// re-check use.
    pub machine: crate::settings::MachineSettings,
}

/// [`finish`] that also queues the next attempt when the run ended `failed`
/// or `timed_out` and `retry` is given, in the same transaction: no reader
/// (a workflow tick) ever sees `failed` for a run that is queued again
/// (SPEC-10 U6). Returns the run as stored and the state the attempt ended in.
pub async fn finish_or_retry(
    pool: &SqlitePool,
    fence: &Fence,
    outcome: Outcome,
    retry: Option<Requeue>,
) -> Result<(Run, RunState)> {
    let mut tx = crate::schema::begin_write(pool).await?;
    hold(&mut tx, fence).await?;
    let row = get_one(&mut *tx, &fence.run_id).await?;
    let current = RunState::parse(&row.try_get::<String, _>("state")?)?;
    let (state, message) = if current == Cancelling && outcome.state != Cancelled {
        (
            Cancelled,
            format!("cancelled; the runtime had ended: {}", outcome.message),
        )
    } else {
        (outcome.state, outcome.message.clone())
    };
    sqlx::query(
        "UPDATE orch_runs SET exit_code = ?1, output = ?2, cost_usd = ?3, cost_kind = ?4, error = ?5,
            turns = ?6, vendor_session = ?7
         WHERE id = ?8",
    )
    .bind(outcome.exit_code)
    .bind(outcome.output.as_deref().map(crate::redact))
    .bind(outcome.cost_usd)
    .bind(if outcome.cost_usd.is_some() { "reported" } else { "unknown" })
    .bind((state != Completed).then(|| crate::redact(&message)))
    .bind(outcome.turns)
    .bind(outcome.vendor_session.as_deref().map(crate::redact))
    .bind(&fence.run_id)
    .execute(&mut *tx)
    .await?;
    // The attempt's ledger row gets what the runtime reported; earlier
    // attempts keep theirs (SPEC-11 U1).
    sqlx::query(
        "INSERT INTO orch_budget_ledger (run_id, attempt, reserved_usd, reported_usd, kind, at)
         SELECT id, attempt, reserved_usd, ?1, ?2, ?3 FROM orch_runs WHERE id = ?4
         ON CONFLICT (run_id, attempt)
         DO UPDATE SET reported_usd = excluded.reported_usd, kind = excluded.kind",
    )
    .bind(outcome.cost_usd)
    .bind(if outcome.cost_usd.is_some() {
        "reported"
    } else {
        "unknown"
    })
    .bind(now_ms())
    .bind(&fence.run_id)
    .execute(&mut *tx)
    .await?;
    // A workflow node's declared output is checked on the result as the
    // runtime gave it, before redaction, and stored with the run's end
    // (SPEC-10 U3).
    if state == Completed {
        let workflow_run: Option<String> = row.try_get("workflow_run_id")?;
        let node: Option<String> = row.try_get("node_id")?;
        if let (Some(workflow_run), Some(node)) = (workflow_run, node) {
            crate::workflow::record_output(
                &mut tx,
                &workflow_run,
                &node,
                &fence.run_id,
                outcome.output.as_deref(),
            )
            .await?;
        }
    }
    move_run(&mut tx, &fence.run_id, state, &message, false).await?;
    // The run's process group has ended with it.
    sqlx::query("DELETE FROM orch_flags WHERE key = ?1")
        .bind(format!("pgroup:{}", fence.run_id))
        .execute(&mut *tx)
        .await?;
    let mut refused = None;
    if let Some(retry) = retry.filter(|_| matches!(state, Failed | TimedOut)) {
        // A retry the budget refuses leaves the attempt's end as it is.
        if let Requeued::Refused(reason) = requeue(
            &mut tx,
            &fence.run_id,
            &retry.reason,
            retry.delay_ms,
            &retry.machine,
            true,
        )
        .await?
        {
            refused = Some(reason);
        }
    }
    tx.commit().await?;
    if let Some(reason) = refused {
        // The run's end is stored; a lost audit row must not undo it.
        let _ = audit(
            pool,
            "system",
            "run.retry",
            &fence.run_id,
            &format!("refused: {reason}"),
        )
        .await;
    }
    Ok((get_run(pool, &fence.run_id).await?, state))
}

/// The approval and budget gates of a `pending` run, inside the transaction
/// that moves it on: the state it goes to and why. A run that is queued
/// reserves its attempt in the ledger; one that waits for approval reserves
/// when it is approved (SPEC-11 U1).
async fn gates(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    id: &str,
    resolved: &crate::resolve::ResolvedAgent,
    module: &crate::settings::ModuleStatus,
) -> Result<(RunState, String)> {
    let own = resolved.merged.budget.max_cost_usd;
    // The run's own bound, which its approval and its retries reserve.
    sqlx::query("UPDATE orch_runs SET cost_bound_usd = ?1 WHERE id = ?2")
        .bind(own)
        .bind(id)
        .execute(&mut **tx)
        .await?;
    let target = target_of(tx, id).await?;
    let (verdict, reserve) =
        Box::pin(budget_verdict(tx, id, &target, own, &module.machine)).await?;
    let (to, message) = match verdict {
        BudgetVerdict::Over(reason) => (BudgetExceeded, reason),
        BudgetVerdict::NeedsApproval(reason) => (WaitingForApproval, reason),
        BudgetVerdict::Fits if resolved.merged.execution_policy.requires_approval => (
            WaitingForApproval,
            "the agent requires approval".to_string(),
        ),
        BudgetVerdict::Fits => (Queued, "queued".to_string()),
    };
    if to == Queued {
        reserve_attempt(tx, id, reserve).await?;
    }
    Ok((to, message))
}

/// Whether the period limits would refuse a new run of `agent_id` now, and
/// why, without storing anything: the check [`create_run`] makes inside its
/// transaction, in one that is rolled back. A workflow node that a used-up
/// period budget blocked uses it on each tick, so a tick stores no
/// `budget_exceeded` run while the period lasts (SPEC-10 U5).
pub(crate) async fn period_refusal(
    registry: &Registry,
    agent_id: &str,
    vendor: Option<&str>,
    limits: Option<&RunLimits>,
    workflow_run_id: Option<&str>,
) -> Result<Option<String>> {
    let module = registry.require(crate::settings::Access::Execute)?;
    let pool = project(registry)?;
    let mut resolved = registry.resolve(agent_id, vendor).await?;
    if let Some(limits) = limits {
        limits.apply(&mut resolved);
    }
    // The vendor the run would get, picked as `create_run` picks it.
    let target = BudgetTarget {
        agent_id: agent_id.to_string(),
        vendor: vendor
            .map(str::to_string)
            .or_else(|| resolved.merged.vendor.clone())
            .or_else(|| module.machine.default_runtime.clone()),
        schedule_id: None,
        workflow_run_id: workflow_run_id.map(str::to_string),
    };
    let mut tx = pool.begin().await?;
    let (verdict, _) = Box::pin(budget_verdict(
        &mut tx,
        "",
        &target,
        resolved.merged.budget.max_cost_usd,
        &module.machine,
    ))
    .await?;
    tx.rollback().await?;
    Ok(match verdict {
        BudgetVerdict::Over(reason) => Some(reason),
        _ => None,
    })
}

/// Create a run. It is queued, or waits for approval when the agent requires
/// it. With an idempotency key that already exists, the existing run is returned.
pub async fn create_run(registry: &Registry, new: NewRun) -> Result<Run> {
    create_run_checked(registry, new).await.map(|(run, _)| run)
}

/// [`create_run`] that also says whether the run is new: `false` when the
/// idempotency key named a run that existed already (also one another
/// process stored first). A schedule with overlap `replace` cancels its
/// other runs only for a new run (review 09 H1).
pub(crate) async fn create_run_checked(registry: &Registry, new: NewRun) -> Result<(Run, bool)> {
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
            return Ok((get_run(pool, &id).await?, false));
        }
    }
    if kill_switch(pool).await? {
        return Err(Error::Disabled(KILL_SWITCH_ON.into()));
    }
    // A first look without the lock, so a storm is refused cheaply; the
    // transaction below decides.
    if let (Some(guard), Some(schedule)) = (&new.guard, &new.schedule_id) {
        let mut conn = pool.acquire().await?;
        if let Some(refusal) = throttled(&mut conn, schedule, guard, "").await? {
            return Err(refusal);
        }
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
    // Refused before anything is stored: a run no runtime can execute is never
    // claimed (SPEC-05 X5).
    match vendor.as_deref() {
        Some(name) if registry.has_runtime(name) => {}
        Some(name) => {
            return Err(Error::NoRuntime(format!("no runtime for vendor '{name}'")));
        }
        None => {
            return Err(Error::NoRuntime(
                "no runtime: the agent names no vendor and the machine sets no default".into(),
            ));
        }
    }
    // The gates, the model and the reservation use the agent as it runs: with
    // the overrides of the vendor picked above, also when the caller named
    // none (review 08-2; the preview resolves the same way).
    let mut resolved = match (&new.vendor, &vendor) {
        (None, Some(picked)) => registry.resolve(&new.agent_id, Some(picked)).await?,
        _ => resolved,
    };
    // A workflow node's own limits: the model stored, the reservation and
    // the gates use them (SPEC-10 U2).
    let limits = new.limits.clone().filter(|limits| !limits.is_empty());
    if let Some(limits) = &limits {
        limits.apply(&mut resolved);
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    let mut tx = crate::schema::begin_write(pool).await?;
    let inserted = sqlx::query(
        "INSERT INTO orch_runs
            (id, agent_id, agent_version, vendor, model, state, prompt, trigger_kind, trigger_ref,
             schedule_id, workflow_run_id, node_id, idempotency_key, correlation_id,
             accept_unenforced, priority, concurrency_limit, created_at, event_depth,
             replay_of, replay_mode, limits)
         VALUES (?1, ?2, ?3, ?4, ?5, 'pending', ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                 ?18, ?19, ?20, ?21)",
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
    .bind(limits.as_ref().map(crate::canonical_json).transpose()?)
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
                Ok((get_run(pool, &existing).await?, false))
            }
            _ => Err(error.into()),
        };
    }
    // A run of a workflow node is stored only while its workflow run goes on
    // and the node waits to start (pending, or blocked and tried again), on
    // the attempt and retry epoch the advance read, and the node takes the
    // run in this same transaction: a cancel or a person's retry that
    // committed first refuses it, a cancel that commits later finds the run
    // and cancels it (SPEC-10 U6).
    if let (Some(workflow_run), Some(node)) = (&new.workflow_run_id, &new.node_id) {
        let claimed = sqlx::query(
            "UPDATE orch_workflow_nodes SET state = 'running', run_id = ?1
             WHERE workflow_run_id = ?2 AND node_id = ?3 AND state IN ('pending', 'blocked')
               AND (?4 IS NULL OR attempt = ?4)
               AND EXISTS (SELECT 1 FROM orch_workflow_runs WHERE id = ?2 AND state = 'running'
                           AND (?5 IS NULL OR epoch = ?5))",
        )
        .bind(&id)
        .bind(workflow_run)
        .bind(node)
        .bind(new.node_fence.map(|fence| fence.attempt))
        .bind(new.node_fence.map(|fence| fence.epoch))
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if claimed == 0 {
            drop(tx);
            return Err(Error::Moved {
                run: workflow_run.clone(),
                node: node.clone(),
            });
        }
    }
    add_event(
        &mut tx,
        &id,
        None,
        Pending,
        &format!("trigger: {}", new.trigger_kind),
    )
    .await?;
    // The safeguards of the schedule, now that this transaction holds the
    // write lock: of two schedulers only one sees room (SPEC-09 U9).
    let mut skip_reason = new.skip_reason.clone();
    if let (Some(guard), Some(schedule)) = (&new.guard, &new.schedule_id) {
        if let Some(refusal) = throttled(&mut tx, schedule, guard, &id).await? {
            drop(tx);
            return Err(refusal);
        }
        if let (None, Some(max)) = (&skip_reason, guard.max_active) {
            skip_reason = overlap_skip(&mut tx, schedule, max, &id).await?;
        }
    }
    let (to, message) = match &skip_reason {
        Some(reason) => (Skipped, reason.clone()),
        None => gates(&mut tx, &id, &resolved, &module).await?,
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
    // A person's start and every budget refusal are audit rows, stored with
    // the run (SPEC-11 U7). A person's own run is manual, of no schedule or
    // workflow, and its reference is the person; a schedule a person fires
    // is audited as `schedule.trigger`.
    let person = (new.trigger_kind == "manual"
        && new.schedule_id.is_none()
        && new.workflow_run_id.is_none())
    .then(|| new.trigger_ref.as_deref().unwrap_or("person"));
    if let Some(person) = person {
        audit_in(&mut tx, person, "run.start", &id, to.as_str()).await?;
    }
    if to == BudgetExceeded {
        audit_in(
            &mut tx,
            person.unwrap_or("system"),
            "run.budget_refused",
            &id,
            &message,
        )
        .await?;
    }
    tx.commit().await?;
    Ok((get_run(pool, &id).await?, true))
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
/// preparing are cancelled; running runs move to `cancelling`, so
/// their worker kills the process group and records `cancelled`. Every row,
/// log and snapshot stays. Writes nothing when the tables do not exist.
pub async fn stop_for_disable(pool: &SqlitePool, reason: &str) -> Result<StopReport> {
    let mut report = StopReport::default();
    if !crate::schema::has_tables(pool).await? {
        return Ok(report);
    }
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, state FROM orch_runs WHERE state IN
            ('pending', 'queued', 'waiting_for_approval', 'preparing', 'running')
         ORDER BY created_at",
    )
    .fetch_all(pool)
    .await?;
    let message = format!("orchestration was turned off: {reason}");
    for (id, state) in rows {
        let to = if state == "running" {
            Cancelling
        } else {
            Cancelled
        };
        // A run that moved on meanwhile is left to its worker.
        if transition_by_person(pool, &id, to, &message).await.is_ok() {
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
        if transition_by_person(pool, &id, Cancelled, message)
            .await
            .is_ok()
        {
            cancelled.push(id);
        }
    }
    Ok(cancelled)
}

/// Runs that hold a worker now: preparing, running or cancelling.
pub async fn active_count(pool: &SqlitePool) -> Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COUNT(*) FROM orch_runs WHERE state IN ('preparing', 'running', 'cancelling')",
    )
    .fetch_one(pool)
    .await?)
}

/// A person approves a waiting run, through the module gate. Interfaces call
/// this; [`approve`] is the store operation without the gate.
pub async fn approve_run(registry: &Registry, id: &str, actor: &str) -> Result<Run> {
    let module = registry.require(crate::settings::Access::Execute)?;
    approve(project(registry)?, id, actor, &module.machine).await
}

/// A person queues a failed run again, through the module gate.
///
/// The run of a workflow node is refused: its node ended with it, so
/// requeueing the run would leave the node failed while the run goes on
/// (SPEC-10 U6). The error names the workflow retry, which makes a new
/// attempt of the node and reopens its workflow run.
pub async fn retry_run(registry: &Registry, id: &str, actor: &str) -> Result<Run> {
    let module = registry.require(crate::settings::Access::Execute)?;
    let pool = project(registry)?;
    let run = get_run(pool, id).await?;
    if let (Some(workflow_run), Some(node)) = (&run.workflow_run_id, &run.node_id) {
        return Err(Error::Invalid(format!(
            "run {id} belongs to node {node} of workflow run {workflow_run}: retry the node \
             instead (workflowRetry {{id: {workflow_run}, node: {node}}}, \
             `ax workflow retry {workflow_run} {node}`), which makes a new attempt and \
             reopens the workflow run"
        )));
    }
    // A person's retry is audited, also when it is refused (SPEC-11 U7).
    match retry(pool, id, &format!("retried by {actor}"), 0, &module.machine).await {
        Ok(run) => {
            audit(pool, actor, "run.retry", id, run.state.as_str()).await?;
            if run.state == BudgetExceeded {
                let reason = events(pool, id)
                    .await?
                    .pop()
                    .map(|event| event.message)
                    .unwrap_or_default();
                audit(pool, actor, "run.budget_refused", id, &reason).await?;
            }
            Ok(run)
        }
        Err(error) => {
            if matches!(error, Error::Refused(_)) {
                audit(pool, actor, "run.retry", id, &format!("refused: {error}")).await?;
            }
            Err(error)
        }
    }
}

/// A person approves a waiting run.
///
/// The budget is checked again in the transaction that queues the run
/// (SPEC-11 U1): a run that fits reserves its attempt in the ledger; one
/// that would pass a limit becomes `budget_exceeded`; and the approval is
/// refused, the run left waiting, when a money limit is set and nothing
/// bounds the run's cost, or the limits cannot be parsed. The refusal names
/// what to set.
///
/// A run of a `replace` schedule replaced nothing while it waited (review
/// 09-18): once approved it will run, so it cancels the schedule's earlier
/// active runs now. A catch-up time queued behind its siblings is not told
/// apart here, so approving it replaces the earlier runs of its tick too.
pub async fn approve(
    pool: &SqlitePool,
    id: &str,
    actor: &str,
    machine: &crate::settings::MachineSettings,
) -> Result<Run> {
    ensure_schema(pool).await?;
    let mut tx = crate::schema::begin_write(pool).await?;
    // The first statement writes, so two movers of one run are serialized.
    sqlx::query("UPDATE orch_runs SET state = state WHERE id = ?1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let row = get_one(&mut *tx, id).await?;
    let from = RunState::parse(&row.try_get::<String, _>("state")?)?;
    if !from.next().contains(&Queued) {
        return Err(Error::InvalidTransition {
            from: from.as_str().into(),
            to: Queued.as_str().into(),
        });
    }
    let own: Option<f64> = row.try_get("cost_bound_usd")?;
    let target = target_of(&mut tx, id).await?;
    let (verdict, reserve) = Box::pin(budget_verdict(&mut tx, id, &target, own, machine)).await?;
    let run = match verdict {
        BudgetVerdict::NeedsApproval(reason) => {
            tx.rollback().await?;
            let reason = format!("approval of run {id} refused: {reason}");
            audit(pool, actor, "run.approve_refused", id, &reason).await?;
            return Err(Error::Refused(reason));
        }
        BudgetVerdict::Over(reason) => {
            move_run(&mut tx, id, BudgetExceeded, &reason, true).await?;
            audit_in(&mut tx, actor, "run.budget_refused", id, &reason).await?;
            tx.commit().await?;
            audit(
                pool,
                actor,
                "run.approve",
                id,
                &format!("budget_exceeded: {reason}"),
            )
            .await?;
            return get_run(pool, id).await;
        }
        BudgetVerdict::Fits => {
            reserve_attempt(&mut tx, id, reserve).await?;
            move_run(&mut tx, id, Queued, &format!("approved by {actor}"), true).await?;
            tx.commit().await?;
            get_run(pool, id).await?
        }
    };
    audit(pool, actor, "run.approve", id, "").await?;
    if let Some(schedule_id) = run.schedule_id.as_deref() {
        // A schedule deleted since the run was stored has no policy left to apply.
        if let Ok(record) = crate::schedule::get(pool, schedule_id).await {
            if record.schedule.overlap == crate::schedule::Overlap::Replace {
                crate::schedule::replace_earlier(pool, schedule_id, &run.id).await?;
            }
        }
    }
    Ok(run)
}

/// Cancel a run: at once when no worker holds it, otherwise ask the worker.
/// A run that is already `cancelling` is returned as it is.
///
/// The state is read inside the write transaction that moves the run (review
/// 09-17): a worker that starts the run between a read outside it and the
/// move would otherwise turn `Cancelled` into a refused `Running -> Cancelled`.
pub async fn cancel(pool: &SqlitePool, id: &str, actor: &str) -> Result<Run> {
    let mut tx = crate::schema::begin_write(pool).await?;
    // The first statement writes, so the worker's move waits for this one.
    sqlx::query("UPDATE orch_runs SET state = state WHERE id = ?1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let row = get_one(&mut *tx, id).await?;
    let to = match RunState::parse(&row.try_get::<String, _>("state")?)? {
        Running => Cancelling,
        // Already asked to stop (review round 5, S1): the worker finishes
        // the run, or its lease expires into `unknown_outcome`. Finishing
        // it here would raise the fence while the process may still run,
        // and a retry could then start a second one beside it.
        Cancelling => {
            tx.rollback().await?;
            return get_run(pool, id).await;
        }
        _ => Cancelled,
    };
    move_run(&mut tx, id, to, &format!("cancelled by {actor}"), true).await?;
    tx.commit().await?;
    audit(pool, actor, "run.cancel", id, "").await?;
    get_run(pool, id).await
}

/// Cancel a run inside a transaction that already holds the write lock: at
/// once when no worker holds it, otherwise ask the worker. A run that ended
/// or is being cancelled is left as it is: a `cancelling` run keeps its
/// fence and lease until its worker reports it stopped (review round 5,
/// S1). True when the run moved.
pub(crate) async fn cancel_in(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    id: &str,
    actor: &str,
) -> Result<bool> {
    let row = get_one(&mut **tx, id).await?;
    let from = RunState::parse(&row.try_get::<String, _>("state")?)?;
    if from == Cancelling {
        return Ok(false);
    }
    let to = if from == Running {
        Cancelling
    } else {
        Cancelled
    };
    if !from.next().contains(&to) {
        return Ok(false);
    }
    move_run(tx, id, to, &format!("cancelled by {actor}"), true).await?;
    Ok(true)
}

/// Queue a failed, timed-out or interrupted run again as its next attempt.
/// One transaction: a crash cannot leave the run in `retrying`. The budget
/// is checked again in it (SPEC-11 U1): an attempt that fits reserves a new
/// ledger row, one that would pass a limit makes the run `budget_exceeded`
/// and starts nothing, and the retry is refused, the run left as it is, when
/// a money limit is set and nothing bounds its cost or the limits cannot be
/// parsed.
pub async fn retry(
    pool: &SqlitePool,
    id: &str,
    reason: &str,
    delay_ms: i64,
    machine: &crate::settings::MachineSettings,
) -> Result<Run> {
    ensure_schema(pool).await?;
    let mut tx = crate::schema::begin_write(pool).await?;
    // Write first, so the transaction holds the write lock from its start: a
    // read that later upgrades can fail with SQLITE_BUSY under concurrency.
    sqlx::query("UPDATE orch_runs SET state = state WHERE id = ?1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    if let Requeued::Refused(refusal) =
        requeue(&mut tx, id, reason, delay_ms, machine, false).await?
    {
        tx.rollback().await?;
        return Err(Error::Refused(format!(
            "retry of run {id} refused: {refusal}"
        )));
    }
    tx.commit().await?;
    get_run(pool, id).await
}

/// A worker queues the run it held again after a failed attempt. Refused when
/// the fence no longer holds, and as [`retry`] is by the budget.
pub async fn retry_fenced(
    pool: &SqlitePool,
    fence: &Fence,
    reason: &str,
    delay_ms: i64,
    machine: &crate::settings::MachineSettings,
) -> Result<Run> {
    let mut tx = crate::schema::begin_write(pool).await?;
    hold(&mut tx, fence).await?;
    if let Requeued::Refused(refusal) =
        requeue(&mut tx, &fence.run_id, reason, delay_ms, machine, true).await?
    {
        tx.rollback().await?;
        return Err(Error::Refused(format!(
            "retry of run {} refused: {refusal}",
            fence.run_id
        )));
    }
    tx.commit().await?;
    get_run(pool, &fence.run_id).await
}

/// What [`requeue`] did.
enum Requeued {
    /// The next attempt is queued with its reservation.
    Queued,
    /// The next attempt would pass a limit: the run is `budget_exceeded`.
    Exceeded,
    /// Nothing changed: the budget cannot be checked for the next attempt.
    Refused(String),
}

/// `automatic`: the system requeues after a failed attempt; the requeue and
/// a budget refusal are then audited here, in the transaction (SPEC-11 U7).
/// A person's retry is audited by [`retry_run`].
async fn requeue(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    id: &str,
    reason: &str,
    delay_ms: i64,
    machine: &crate::settings::MachineSettings,
    automatic: bool,
) -> Result<Requeued> {
    let row = sqlx::query("SELECT state, cost_bound_usd FROM orch_runs WHERE id = ?1")
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(|| Error::not_found("run", id.to_string()))?;
    let from = RunState::parse(&row.try_get::<String, _>("state")?)?;
    if !from.next().contains(&Retrying) {
        return Err(Error::InvalidTransition {
            from: from.as_str().into(),
            to: Retrying.as_str().into(),
        });
    }
    let own: Option<f64> = row.try_get("cost_bound_usd")?;
    let target = target_of(tx, id).await?;
    let (verdict, reserve) = Box::pin(budget_verdict(tx, id, &target, own, machine)).await?;
    let outcome = match verdict {
        BudgetVerdict::NeedsApproval(refusal) => return Ok(Requeued::Refused(refusal)),
        BudgetVerdict::Over(over) => {
            // Nothing starts: the run ends here, the attempt it had is its last.
            sqlx::query(
                "UPDATE orch_runs SET state = 'budget_exceeded', ended_at = ?1 WHERE id = ?2",
            )
            .bind(now_ms())
            .bind(id)
            .execute(&mut **tx)
            .await?;
            add_event(tx, id, Some(from), Retrying, reason).await?;
            add_event(tx, id, Some(Retrying), BudgetExceeded, &over).await?;
            if automatic {
                audit_in(tx, "system", "run.budget_refused", id, &over).await?;
            }
            Requeued::Exceeded
        }
        BudgetVerdict::Fits => {
            // The run shows its latest attempt: the new one has no cost yet.
            sqlx::query(
                "UPDATE orch_runs SET state = 'queued', attempt = attempt + 1, not_before = ?1,
                    ended_at = NULL, exit_code = NULL, error = NULL, cost_usd = NULL,
                    cost_kind = 'unknown'
                 WHERE id = ?2",
            )
            .bind(now_ms() + delay_ms)
            .bind(id)
            .execute(&mut **tx)
            .await?;
            reserve_attempt(tx, id, reserve).await?;
            add_event(tx, id, Some(from), Retrying, reason).await?;
            add_event(tx, id, Some(Retrying), Queued, "queued for another attempt").await?;
            if automatic {
                audit_in(tx, "system", "run.requeue", id, reason).await?;
            }
            Requeued::Queued
        }
    };
    // The process group recorded for the previous attempt is that attempt's
    // only; the next attempt records its own.
    sqlx::query("DELETE FROM orch_flags WHERE key = ?1")
        .bind(format!("pgroup:{id}"))
        .execute(&mut **tx)
        .await?;
    Ok(outcome)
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
    // An empty queue is the common case of an idle service: it is read, not
    // written (SPEC.md "Idle host": the claim query reads first). A run
    // queued after this read is claimed at the next look.
    let waiting: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM orch_runs WHERE state = 'queued' AND not_before <= ?1)",
    )
    .bind(now)
    .fetch_one(pool)
    .await?;
    if !waiting {
        return Ok(None);
    }
    let mut tx = crate::schema::begin_write(pool).await?;
    let id: Option<String> = sqlx::query_scalar(
        "UPDATE orch_runs
         SET state = 'preparing', lease_owner = ?1, lease_expires_at = ?2, fencing = fencing + 1
         WHERE id = (
             SELECT q.id FROM orch_runs q
             WHERE q.state = 'queued' AND q.not_before <= ?3
               AND (q.schedule_id IS NULL OR (
                    SELECT COUNT(*) FROM orch_runs a
                    WHERE a.schedule_id = q.schedule_id
                      AND a.state IN ('preparing', 'running', 'cancelling')
                   ) < q.concurrency_limit)
               AND (?4 IS NULL OR (SELECT COUNT(*) FROM orch_runs b
                    WHERE b.state IN ('preparing', 'running', 'cancelling')) < ?4)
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
        return Err(Error::Disabled(KILL_SWITCH_ON.into()));
    }
    let mut tx = crate::schema::begin_write(pool).await?;
    let claimed = sqlx::query(
        "UPDATE orch_runs
         SET state = 'preparing', lease_owner = ?1, lease_expires_at = ?2, fencing = fencing + 1
         WHERE id = ?3 AND state = 'queued' AND not_before <= ?5
           AND (?4 IS NULL OR (SELECT COUNT(*) FROM orch_runs b
                WHERE b.state IN ('preparing', 'running', 'cancelling')) < ?4)",
    )
    .bind(worker)
    .bind(now_ms() + lease_ms)
    .bind(id)
    .bind(max_active)
    .bind(now_ms())
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if claimed == 0 {
        drop(tx);
        let run = get_run(pool, id).await?;
        let not_before: i64 = sqlx::query_scalar("SELECT not_before FROM orch_runs WHERE id = ?1")
            .bind(id)
            .fetch_one(pool)
            .await?;
        if run.state == Queued && not_before > now_ms() {
            return Err(Error::Invalid(format!(
                "run {id} waits until {not_before} before another attempt"
            )));
        }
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
/// so the lost worker can no longer write. A `cancelling` run is stored
/// `unknown_outcome` too, since nothing confirmed its process stopped; its
/// event keeps `from_state = 'cancelling'`, so a workflow node reads the
/// person's cancel from it and ends `cancelled` (review round 6, S1).
pub async fn recover_expired(pool: &SqlitePool) -> Result<Vec<Run>> {
    recover_expired_pausing(pool, |_| async {}).await
}

/// [`recover_expired`] with `pause` awaited for each run between the read
/// and the update, so a test can renew a lease in that window. Not for
/// other use.
#[doc(hidden)]
pub async fn recover_expired_pausing<F, Fut>(pool: &SqlitePool, mut pause: F) -> Result<Vec<Run>>
where
    F: FnMut(String) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    ensure_schema(pool).await?;
    let rows = sqlx::query(
        "SELECT id, state FROM orch_runs
         WHERE state IN ('preparing', 'running', 'cancelling')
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
            _ => UnknownOutcome,
        };
        pause(id.clone()).await;
        // One transaction, and the lease is checked again in the statement:
        // a worker that renewed meanwhile keeps its run.
        let mut tx = crate::schema::begin_write(pool).await?;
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
        sqlx::query("DELETE FROM orch_run_tokens WHERE run_id = ?1")
            .bind(&id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        recovered.push(get_run(pool, &id).await?);
    }
    Ok(recovered)
}

/// Runs that a crash left between two steps with no worker: `pending` (made,
/// not yet queued) and `retrying` (between attempts) for over a minute. No
/// runtime ever started for them. A `pending` run goes through its gates
/// again, now (SPEC-05 X4): it is queued, waits for approval, is over budget,
/// or, when a gate refuses it (the kill switch, a disabled or removed agent),
/// is cancelled with `blocked: <reason>`. A `retrying` run goes back to the
/// queue: its gates passed for the attempt before.
pub async fn recover_stranded(registry: &Registry) -> Result<Vec<String>> {
    let pool = project(registry)?;
    ensure_schema(pool).await?;
    let rows: Vec<(String, String, String, Option<String>)> = sqlx::query_as(
        "SELECT r.id, r.state, r.agent_id, r.vendor FROM orch_runs r
         WHERE r.state IN ('pending', 'retrying')
           AND COALESCE((SELECT MAX(e.at) FROM orch_run_events e WHERE e.run_id = r.id), r.created_at) < ?1",
    )
    .bind(now_ms() - 60_000)
    .fetch_all(pool)
    .await?;
    let mut recovered = Vec::new();
    for (id, state, agent_id, vendor) in rows {
        let moved = if state == "pending" {
            regate(registry, pool, &id, &agent_id, vendor.as_deref()).await
        } else {
            transition_by_person(
                pool,
                &id,
                Queued,
                "recovered: left between two attempts by a stopped process",
            )
            .await
            .map(|_| ())
        };
        // A run another process moved meanwhile is left alone.
        if moved.is_ok() {
            recovered.push(id);
        }
    }
    Ok(recovered)
}

/// Why a gate refuses a stranded run before its budget is looked at, if one does.
async fn refusal(
    registry: &Registry,
    pool: &SqlitePool,
    agent_id: &str,
    vendor: Option<&str>,
) -> Result<std::result::Result<crate::resolve::ResolvedAgent, String>> {
    if kill_switch(pool).await? {
        return Ok(Err("the kill switch is on".into()));
    }
    let record = match registry.get(agent_id).await {
        Ok(record) => record,
        Err(error) => return Ok(Err(error.to_string())),
    };
    if record.definition.kind == AgentKind::Template {
        return Ok(Err("a template cannot run".into()));
    }
    if !record.enabled {
        return Ok(Err(format!("agent {agent_id} is disabled")));
    }
    let resolved = match registry.resolve(agent_id, vendor).await {
        Ok(resolved) => resolved,
        Err(error) => return Ok(Err(error.to_string())),
    };
    // The runtime gate of queue time (SPEC-05 X4, X5).
    if let Some(name) = vendor.or(resolved.merged.vendor.as_deref()) {
        if !registry.has_runtime(name) {
            return Ok(Err(format!("no runtime for vendor '{name}'")));
        }
    }
    Ok(Ok(resolved))
}

async fn regate(
    registry: &Registry,
    pool: &SqlitePool,
    id: &str,
    agent_id: &str,
    vendor: Option<&str>,
) -> Result<()> {
    let module = registry.require(crate::settings::Access::Execute)?;
    let checked = refusal(registry, pool, agent_id, vendor).await?;
    let mut tx = crate::schema::begin_write(pool).await?;
    let held =
        sqlx::query("UPDATE orch_runs SET state = state WHERE id = ?1 AND state = 'pending'")
            .bind(id)
            .execute(&mut *tx)
            .await?
            .rows_affected();
    if held == 0 {
        return Err(Error::InvalidTransition {
            from: "not pending".into(),
            to: Queued.as_str().into(),
        });
    }
    let (to, message) = match checked {
        Err(reason) => (Cancelled, format!("blocked: {reason}")),
        Ok(resolved) => gates(&mut tx, id, &resolved, &module).await?,
    };
    move_run(&mut tx, id, to, &message, true).await?;
    tx.commit().await?;
    Ok(())
}

/// What a service stop records on a workflow node's run that it cuts off.
pub const SERVICE_STOP_MESSAGE: &str = "the service stopped while the run was going";

/// A service stop ends the workflow node runs `owner` still holds after its
/// grace period as a restart does, not as a person's cancel: a run that had
/// not started is `interrupted`, a started one has an `unknown_outcome`
/// (SPEC-10 U6, scenario 9). The fencing token is raised, so the executor
/// loses its lease, stops the process group and writes nothing more. The
/// workflow node then retries when it has `retries` left, else fails with
/// "interrupted by a restart". Other runs are left to [`cancel`]. Returns
/// the runs it ended.
pub async fn stop_workflow_runs_for_service(pool: &SqlitePool, owner: &str) -> Result<Vec<String>> {
    let held: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, state FROM orch_runs WHERE lease_owner = ?1
           AND state IN ('preparing', 'running') AND workflow_run_id IS NOT NULL",
    )
    .bind(owner)
    .fetch_all(pool)
    .await?;
    let mut ended = Vec::new();
    for (id, state) in held {
        let from = RunState::parse(&state)?;
        let to = match from {
            Preparing => Interrupted,
            _ => UnknownOutcome,
        };
        let mut tx = crate::schema::begin_write(pool).await?;
        let taken = sqlx::query(
            "UPDATE orch_runs SET fencing = fencing + 1, state = ?1, ended_at = ?2, lease_owner = NULL
             WHERE id = ?3 AND state = ?4 AND lease_owner = ?5",
        )
        .bind(to.as_str())
        .bind(now_ms())
        .bind(&id)
        .bind(from.as_str())
        .bind(owner)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if taken == 0 {
            continue;
        }
        add_event(&mut tx, &id, Some(from), to, SERVICE_STOP_MESSAGE).await?;
        sqlx::query("DELETE FROM orch_run_tokens WHERE run_id = ?1")
            .bind(&id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        ended.push(id);
    }
    Ok(ended)
}

/// The active runs a worker holds.
pub async fn active_of(pool: &SqlitePool, owner: &str) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM orch_runs WHERE lease_owner = ?1
           AND state IN ('preparing', 'running')",
    )
    .bind(owner)
    .fetch_all(pool)
    .await?)
}

/// What [`list_runs_where`] and [`list_runs_page`] keep: every field that
/// is set must match (SPEC-11 U6).
#[derive(Debug, Clone, Default)]
pub struct RunFilter {
    pub agent: Option<String>,
    pub schedule: Option<String>,
    /// The event that started the run (its `trigger_ref`).
    pub event: Option<String>,
    pub correlation: Option<String>,
    /// One run state (`failed`, `waiting_for_approval`, ...).
    pub state: Option<String>,
    /// The trigger kind: `manual`, `schedule`, `event`, `replay`, ...
    pub trigger: Option<String>,
    pub vendor: Option<String>,
    /// Created at or after, milliseconds since the epoch.
    pub from: Option<i64>,
    /// Created before, milliseconds since the epoch.
    pub to: Option<i64>,
    /// Found in the run id, the agent or the reason, whatever its case.
    pub text: Option<String>,
    /// Where the previous page ended: its `next_cursor`.
    pub cursor: Option<String>,
    /// Runs to skip, for a window of the list (virtual lists); 0 when unset.
    pub offset: Option<i64>,
}

/// One value of a [`list_runs_query`], bound in order.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Bound {
    Text(String),
    Number(i64),
}

/// Where a page of runs ended: the creation time and id of its last run, in
/// the order `created_at DESC, id`.
fn parse_cursor(cursor: &str) -> Result<(i64, String)> {
    cursor
        .split_once(':')
        .and_then(|(at, id)| Some((at.parse::<i64>().ok()?, id)))
        .filter(|(_, id)| !id.is_empty())
        .map(|(at, id)| (at, id.to_string()))
        .ok_or_else(|| {
            Error::Invalid(format!(
                "cursor {cursor:?} is not one a page of runs gave: pass nextCursor as it came"
            ))
        })
}

fn cursor_of(run: &Run) -> String {
    format!("{}:{}", run.created_at, run.id)
}

/// The read of [`list_runs_where`] and [`list_runs_page`]: one condition per
/// filter that is set, so the indexes of schema step 17 serve it (SPEC-11
/// U8), with the values to bind in order, the limit last.
pub(crate) fn list_runs_query(filter: &RunFilter) -> Result<(String, Vec<Bound>)> {
    let (conditions, binds) = run_conditions(filter)?;
    let mut sql = String::from(concat!(
        "SELECT ",
        crate::schema::run_columns!(),
        " FROM orch_runs "
    ));
    if !conditions.is_empty() {
        sql.push_str("WHERE ");
        sql.push_str(&conditions);
        sql.push(' ');
    }
    sql.push_str("ORDER BY created_at DESC, id LIMIT ?");
    // A whole number written into the SQL: never text from the caller.
    if let Some(offset) = filter.offset.filter(|n| *n > 0) {
        sql.push_str(&format!(" OFFSET {offset}"));
    }
    Ok((sql, binds))
}

/// The conditions of a run filter joined with AND, and the values to bind in order.
fn run_conditions(filter: &RunFilter) -> Result<(String, Vec<Bound>)> {
    let mut conditions: Vec<&str> = Vec::new();
    let mut binds = Vec::new();
    let mut text = |condition: &'static str, value: Option<String>| {
        if let Some(value) = value {
            conditions.push(condition);
            binds.push(Bound::Text(value));
        }
    };
    text("agent_id = ?", filter.agent.clone());
    text("schedule_id = ?", filter.schedule.clone());
    text("trigger_ref = ?", filter.event.clone());
    text("correlation_id = ?", filter.correlation.clone());
    let state = match &filter.state {
        Some(state) => Some(RunState::parse(state)?.as_str().to_string()),
        None => None,
    };
    text("state = ?", state);
    text("trigger_kind = ?", filter.trigger.clone());
    text("vendor = ?", filter.vendor.clone());
    if let Some(from) = filter.from {
        conditions.push("created_at >= ?");
        binds.push(Bound::Number(from));
    }
    if let Some(to) = filter.to {
        conditions.push("created_at < ?");
        binds.push(Bound::Number(to));
    }
    if let Some(needle) = filter.text.as_deref().filter(|text| !text.is_empty()) {
        // `instr`, not LIKE: a % or _ in the text is text.
        conditions.push(
            "(instr(lower(id), ?) > 0 OR instr(lower(agent_id), ?) > 0 \
             OR instr(lower(COALESCE(error, '')), ?) > 0)",
        );
        let needle = needle.to_lowercase();
        binds.extend(std::iter::repeat_n(Bound::Text(needle), 3));
    }
    if let Some(cursor) = &filter.cursor {
        let (at, id) = parse_cursor(cursor)?;
        // After the last run of the page in `created_at DESC, id` order;
        // written as a range on created_at so the index seeks to it.
        conditions.push("created_at <= ? AND (created_at < ? OR id > ?)");
        binds.extend([Bound::Number(at), Bound::Number(at), Bound::Text(id)]);
    }
    Ok((conditions.join(" AND "), binds))
}

/// How many runs match `filter` (its cursor and offset aside): the total a
/// virtual list of runs scrolls over.
pub async fn count_runs(pool: &SqlitePool, filter: &RunFilter) -> Result<i64> {
    ensure_schema(pool).await?;
    let whole = RunFilter {
        cursor: None,
        offset: None,
        ..filter.clone()
    };
    let (conditions, binds) = run_conditions(&whole)?;
    let mut sql = String::from("SELECT COUNT(*) FROM orch_runs");
    if !conditions.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&conditions);
    }
    let mut query = sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(sql));
    for value in binds {
        query = match value {
            Bound::Text(text) => query.bind(text),
            Bound::Number(number) => query.bind(number),
        };
    }
    Ok(query.fetch_one(pool).await?)
}

/// The SQL of [`list_runs_query`], for the query plans.
#[cfg(test)]
pub(crate) fn list_runs_sql(filter: &RunFilter) -> String {
    list_runs_query(filter).expect("a valid filter").0
}

async fn fetch_runs(pool: &SqlitePool, filter: &RunFilter, limit: i64) -> Result<Vec<Run>> {
    ensure_schema(pool).await?;
    let (sql, binds) = list_runs_query(filter)?;
    let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
    for value in binds {
        query = match value {
            Bound::Text(text) => query.bind(text),
            Bound::Number(number) => query.bind(number),
        };
    }
    query
        .bind(limit)
        .fetch_all(pool)
        .await?
        .iter()
        .map(run_from)
        .collect()
}

/// Runs that match `filter`, newest first.
pub async fn list_runs_where(
    pool: &SqlitePool,
    filter: &RunFilter,
    limit: i64,
) -> Result<Vec<Run>> {
    fetch_runs(pool, filter, limit).await
}

/// One page of runs (SPEC-11 U6): at most `limit`, newest first, and the
/// cursor of the next page when more match.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunPage {
    pub runs: Vec<Run>,
    pub next_cursor: Option<String>,
    /// Every run that matches, when it was asked for (a window with an offset).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
}

/// Runs that match `filter`, newest first, a page of at most `limit`, from
/// the filter's cursor on. Filtered by the server: a run outside the newest
/// ones is found (Q11-13).
pub async fn list_runs_page(pool: &SqlitePool, filter: &RunFilter, limit: i64) -> Result<RunPage> {
    // One more than the page: whether a next page exists, without a count.
    let mut runs = fetch_runs(pool, filter, limit + 1).await?;
    let more = runs.len() as i64 > limit;
    runs.truncate(limit.max(0) as usize);
    let next_cursor = if more {
        runs.last().map(cursor_of)
    } else {
        None
    };
    let total = match filter.offset {
        Some(_) => Some(count_runs(pool, filter).await?),
        None => None,
    };
    Ok(RunPage {
        runs,
        next_cursor,
        total,
    })
}

/// Runs, newest first.
pub async fn list_runs(
    pool: &SqlitePool,
    agent: Option<&str>,
    schedule: Option<&str>,
    limit: i64,
) -> Result<Vec<Run>> {
    let filter = RunFilter {
        agent: agent.map(str::to_string),
        schedule: schedule.map(str::to_string),
        ..RunFilter::default()
    };
    list_runs_where(pool, &filter, limit).await
}

/// The ids of the latest `limit` runs (as [`list_runs`] orders them) that were
/// blocked: their last recorded change says `blocked: …` (a gate, the
/// module, the kill switch or a runtime that cannot enforce the agent). A
/// blocked run ends `cancelled` or, when the execution gate stops it,
/// `failed`; either way it never ran.
pub async fn blocked_among_latest(pool: &SqlitePool, limit: i64) -> Result<Vec<String>> {
    ensure_schema(pool).await?;
    Ok(sqlx::query_scalar(
        "SELECT id FROM (
             SELECT id FROM orch_runs ORDER BY created_at DESC, id LIMIT ?1
         ) AS latest
         WHERE (
             SELECT message FROM orch_run_events
             WHERE run_id = latest.id ORDER BY seq DESC LIMIT 1
         ) LIKE 'blocked:%'",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

/// One entry of the audit trail. `detail` was redacted when it was written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntry {
    pub id: i64,
    pub at: i64,
    pub actor: String,
    pub action: String,
    pub subject: String,
    pub detail: String,
}

/// The audit trail, newest first.
pub async fn audit_trail(pool: &SqlitePool, limit: i64) -> Result<Vec<AuditEntry>> {
    ensure_schema(pool).await?;
    let rows = sqlx::query(
        "SELECT id, at, actor, action, subject, detail FROM orch_audit
         ORDER BY id DESC LIMIT ?1",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;
    rows.iter()
        .map(|row| {
            Ok(AuditEntry {
                id: row.try_get("id")?,
                at: row.try_get("at")?,
                actor: row.try_get("actor")?,
                action: row.try_get("action")?,
                subject: row.try_get("subject")?,
                detail: row.try_get("detail")?,
            })
        })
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

/// A worker appends lines of output to its run's log, in one transaction:
/// `(stream, text)` pairs, numbered on from the last stored line.
pub async fn append_logs(
    pool: &SqlitePool,
    fence: &Fence,
    lines: &[(String, String)],
) -> Result<()> {
    if lines.is_empty() {
        return Ok(());
    }
    let mut tx = crate::schema::begin_write(pool).await?;
    hold(&mut tx, fence).await?;
    let last: i64 =
        sqlx::query_scalar("SELECT COALESCE(MAX(seq), 0) FROM orch_run_logs WHERE run_id = ?1")
            .bind(&fence.run_id)
            .fetch_one(&mut *tx)
            .await?;
    let at = now_ms();
    for (n, (stream, text)) in lines.iter().enumerate() {
        sqlx::query(
            "INSERT INTO orch_run_logs (run_id, seq, at, stream, text) VALUES (?1, ?2, ?3, ?4, ?5)",
        )
        .bind(&fence.run_id)
        .bind(last + 1 + n as i64)
        .bind(at)
        .bind(stream)
        .bind(crate::redact(text))
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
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

/// A page of output: at most the limit asked for, and whether more lines
/// follow (SPEC-11 U6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogPage {
    pub lines: Vec<LogLine>,
    pub more: bool,
}

/// At most `limit` log lines after `after_seq`, in order, and whether more
/// follow. Poll with the last seq to follow a run.
pub async fn logs_page(pool: &SqlitePool, id: &str, after_seq: i64, limit: i64) -> Result<LogPage> {
    if limit < 1 {
        return Err(Error::Invalid(format!(
            "the log limit is 1 or more, not {limit}"
        )));
    }
    let rows = sqlx::query(
        "SELECT seq, at, stream, text FROM orch_run_logs
         WHERE run_id = ?1 AND seq > ?2 ORDER BY seq LIMIT ?3",
    )
    .bind(id)
    .bind(after_seq)
    .bind(limit + 1)
    .fetch_all(pool)
    .await?;
    let mut lines = rows
        .iter()
        .map(|row| {
            Ok(LogLine {
                seq: row.try_get("seq")?,
                at: row.try_get("at")?,
                stream: row.try_get("stream")?,
                text: row.try_get("text")?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let more = lines.len() as i64 > limit;
    lines.truncate(limit as usize);
    Ok(LogPage { lines, more })
}

/// Where a run's context snapshot is: its hash and, for a sealed manifest,
/// the manifest id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotRef {
    pub hash: String,
    pub manifest_id: Option<String>,
}

/// One run as its detail shows it (SPEC-11 U6): the run (agent revision,
/// runtime, model, trigger and its reference, cost with its kind), its state
/// changes, what keeps it from going on, and its snapshot.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunDetail {
    pub run: Run,
    pub events: Vec<RunEvent>,
    pub blocking_reason: Option<String>,
    pub snapshot: Option<SnapshotRef>,
}

/// What keeps a run from going on, from its own state changes: the reason
/// of a run that was blocked (its last change says `blocked: …`), and of a
/// run that waits for approval, went over a budget or was skipped. `None`
/// for any other run.
pub fn blocking_reason(state: RunState, events: &[RunEvent]) -> Option<String> {
    let last = events.last()?;
    if last.message.starts_with("blocked:")
        || matches!(state, WaitingForApproval | BudgetExceeded | Skipped)
    {
        Some(last.message.clone())
    } else {
        None
    }
}

/// One run with its state changes, blocking reason and snapshot.
pub async fn run_detail(pool: &SqlitePool, id: &str) -> Result<RunDetail> {
    let run = get_run(pool, id).await?;
    let events = events(pool, id).await?;
    let snapshot = match &run.snapshot_hash {
        // A sealed manifest is named by its own id and hash (SPEC-05 X20).
        Some(hash) => Some(match manifest(pool, id).await? {
            Some((manifest, sealed, _)) => SnapshotRef {
                hash: sealed,
                manifest_id: Some(manifest),
            },
            None => SnapshotRef {
                hash: hash.clone(),
                manifest_id: None,
            },
        }),
        None => None,
    };
    Ok(RunDetail {
        blocking_reason: blocking_reason(run.state, &events),
        snapshot,
        run,
        events,
    })
}

/// The vendor matrix cell a cross-vendor replay needs to be `supported`.
pub const REPLAY_CELL: &str = "nonInteractiveExecution";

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
    replay_accepting(registry, id, mode, vendor, false, actor).await
}

/// [`replay`], where the person who asks for it may accept, for this replay
/// only, what the runtime cannot enforce (`--accept-unenforced`, remote
/// `acceptUnenforced`; audited as `run.accept_unenforced`, as for a manual
/// run). The replay still uses no git or deploy grant: it runs without push
/// and deployment permission (SPEC-05 X15, review 12 RD-5).
pub async fn replay_accepting(
    registry: &Registry,
    id: &str,
    mode: &str,
    vendor: Option<String>,
    accept_unenforced: bool,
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
        // A run that started had a snapshot; prune removed it.
        return Err(Error::Invalid(if source.started_at.is_some() {
            format!("run {id} has no snapshot (pruned)")
        } else {
            format!("run {id} has no snapshot to replay")
        }));
    }
    // Another vendor replays only where the vendor matrix says it runs
    // without a person (SPEC-05 X21).
    if let Some(target) = vendor.as_deref() {
        if source.vendor.as_deref() != Some(target) {
            let cell = crate::vendor::matrix_entry(target)
                .map(|entry| {
                    entry["capabilities"][REPLAY_CELL]["state"]
                        .as_str()
                        .unwrap_or("not_verified")
                        .to_string()
                })
                .unwrap_or_else(|_| "unknown".to_string());
            if cell != "supported" {
                return Err(Error::Refused(format!(
                    "a replay with vendor {target} is refused: its matrix cell {REPLAY_CELL} is {cell}, not supported"
                )));
            }
        }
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
            accept_unenforced,
            ..NewRun::default()
        },
    )
    .await?;
    audit(pool, actor, "run.replay", id, &run.id).await?;
    if accept_unenforced {
        audit_acceptance(pool, actor, &run.id).await?;
    }
    Ok(run)
}

/// The finished runs that ended before `?1`, and whose workflow run, when
/// one is stored, ended before it too (SPEC-11 Q11-12).
pub(crate) const PRUNE_RUNS_SQL: &str = "SELECT id FROM orch_runs
     WHERE ended_at IS NOT NULL AND ended_at < ?1
       AND state NOT IN ('pending', 'queued', 'waiting_for_approval', 'preparing', 'running',
                         'cancelling', 'retrying')
       AND NOT EXISTS (SELECT 1 FROM orch_workflow_runs w
                       WHERE w.id = orch_runs.workflow_run_id
                         AND (w.ended_at IS NULL OR w.ended_at >= ?1))";

/// Finished workflow runs that ended before `?1` and have no run left.
const PRUNE_WORKFLOW_RUNS_SQL: &str = "SELECT id FROM orch_workflow_runs w
     WHERE ended_at IS NOT NULL AND ended_at < ?1
       AND NOT EXISTS (SELECT 1 FROM orch_runs WHERE workflow_run_id = w.id)";

/// Remove finished run rows that ended before `before_ms`, with their state
/// changes, logs, run token, manifest, write marks and budget ledger rows,
/// and finished workflow runs that ended before it with their nodes once no
/// run of theirs is left (SPEC-11 Q11-12). A ledger row is read only with
/// its run and a budget period is at most a calendar month, so the ledger
/// rows go with the run. The audit stays.
pub async fn prune_runs(pool: &SqlitePool, before_ms: i64) -> Result<Pruned> {
    ensure_schema(pool).await?;
    let mut tx = crate::schema::begin_write(pool).await?;
    let removed = |table: &str| format!("DELETE FROM {table} WHERE run_id IN ({PRUNE_RUNS_SQL})");
    let run_events = sqlx::query(sqlx::AssertSqlSafe(removed("orch_run_events")))
        .bind(before_ms)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    let log_lines = sqlx::query(sqlx::AssertSqlSafe(removed("orch_run_logs")))
        .bind(before_ms)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    for table in [
        "orch_run_tokens",
        "orch_context_manifests",
        "orch_write_marks",
        "orch_budget_ledger",
    ] {
        sqlx::query(sqlx::AssertSqlSafe(removed(table)))
            .bind(before_ms)
            .execute(&mut *tx)
            .await?;
    }
    let runs = sqlx::query(sqlx::AssertSqlSafe(format!(
        "DELETE FROM orch_runs WHERE id IN ({PRUNE_RUNS_SQL})"
    )))
    .bind(before_ms)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "DELETE FROM orch_workflow_nodes WHERE workflow_run_id IN ({PRUNE_WORKFLOW_RUNS_SQL})"
    )))
    .bind(before_ms)
    .execute(&mut *tx)
    .await?;
    let workflow_runs = sqlx::query(sqlx::AssertSqlSafe(format!(
        "DELETE FROM orch_workflow_runs WHERE id IN ({PRUNE_WORKFLOW_RUNS_SQL})"
    )))
    .bind(before_ms)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    tx.commit().await?;
    Ok(Pruned {
        log_lines,
        runs,
        run_events,
        workflow_runs,
        ..Pruned::default()
    })
}

/// What a prune removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pruned {
    pub log_lines: u64,
    pub snapshots: u64,
    pub events: u64,
    /// Kept run worktrees (`.ax/runs/<id>`) removed.
    #[serde(default)]
    pub worktrees: u64,
    /// Run rows removed, with their state changes.
    #[serde(default)]
    pub runs: u64,
    #[serde(default)]
    pub run_events: u64,
    /// Workflow runs removed with their nodes.
    #[serde(default)]
    pub workflow_runs: u64,
}

/// Remove the logs, snapshots and output of finished runs that ended before
/// `before_ms`, processed events older than that, except the event a
/// debounced fire still waits on, and the records of debounced bursts that
/// fired before it. The run rows and their state changes stay.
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
    // The manifest goes with the snapshot it seals (SPEC-05 X10, X20).
    let mut tx = crate::schema::begin_write(pool).await?;
    sqlx::query(
        "DELETE FROM orch_context_manifests WHERE run_id IN
            (SELECT id FROM orch_runs WHERE ended_at IS NOT NULL AND ended_at < ?1)",
    )
    .bind(before_ms)
    .execute(&mut *tx)
    .await?;
    let snapshots = sqlx::query(
        "UPDATE orch_runs SET snapshot = NULL, snapshot_hash = NULL, output = NULL,
                manifest_id = NULL
         WHERE ended_at IS NOT NULL AND ended_at < ?1
           AND (snapshot IS NOT NULL OR snapshot_hash IS NOT NULL OR output IS NOT NULL
                OR manifest_id IS NOT NULL)",
    )
    .bind(before_ms)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    tx.commit().await?;
    // The record of a fired burst is kept as long as an event: an event of
    // the burst handled after it is measured against it (review 09 round 9).
    sqlx::query("DELETE FROM orch_event_bursts WHERE fired_at < ?1")
        .bind(before_ms)
        .execute(pool)
        .await?;
    // The event a debounced fire still waits on stays until the fire is made
    // (review 09 round 5).
    let events = sqlx::query(
        "DELETE FROM orch_events WHERE processed_at IS NOT NULL AND at < ?1
           AND id NOT IN (SELECT event_id FROM orch_event_pending)",
    )
    .bind(before_ms)
    .execute(pool)
    .await?
    .rows_affected();
    // Worktrees a run kept (its agent keeps them, or it failed with changes).
    let kept: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, workdir FROM orch_runs
         WHERE ended_at IS NOT NULL AND ended_at < ?1 AND workdir IS NOT NULL",
    )
    .bind(before_ms)
    .fetch_all(pool)
    .await?;
    let mut worktrees = 0;
    for (id, workdir) in kept {
        let path = std::path::Path::new(&workdir);
        // Only a run worktree: `<project>/.ax/runs/<run id>`.
        let Some(root) = path
            .parent()
            .filter(|runs| runs.ends_with(".ax/runs") && path.ends_with(&id))
            .and_then(|runs| runs.parent())
            .and_then(|ax| ax.parent())
        else {
            continue;
        };
        let existed = path.exists();
        if !existed || crate::exec::remove_worktree(root, path).await {
            sqlx::query("UPDATE orch_runs SET workdir = NULL WHERE id = ?1")
                .bind(&id)
                .execute(pool)
                .await?;
            worktrees += u64::from(existed);
        }
    }
    Ok(Pruned {
        log_lines,
        snapshots,
        events,
        worktrees,
        ..Pruned::default()
    })
}

// The calls of the interfaces (SPEC-12 V9): each MCP action and CLI command
// calls one service function. These compose what one call needs.

/// An agent with what its interfaces show beside it: the schedules that
/// start it, its latest runs and its cost over every attempt.
#[derive(Default)]
pub struct AgentActivity {
    pub agents: Vec<crate::AgentRecord>,
    pub schedules: Vec<crate::schedule::ScheduleRecord>,
    /// The newest runs of every agent, at most `recent`.
    pub runs: Vec<Run>,
    pub costs: Vec<AgentCost>,
}

/// The agents (archived ones included), and, when the project stores
/// orchestration data (`stored`), their schedules, the newest `recent` runs
/// and the cost per agent. Reading creates no table when nothing is stored.
pub async fn agent_activity(
    registry: &Registry,
    pool: &SqlitePool,
    stored: bool,
    recent: i64,
) -> Result<AgentActivity> {
    let agents = registry.list(true).await?;
    if !stored {
        return Ok(AgentActivity {
            agents,
            ..AgentActivity::default()
        });
    }
    Ok(AgentActivity {
        agents,
        schedules: crate::schedule::list(pool).await?,
        runs: list_runs(pool, None, None, recent).await?,
        costs: agent_costs(pool).await?,
    })
}

/// One agent: its record, the agent resolved for `vendor` (or why it cannot
/// be resolved) and, when the project stores orchestration data, its newest
/// `limit` runs.
pub struct AgentDetail {
    pub record: crate::AgentRecord,
    pub resolved: Result<crate::ResolvedAgent>,
    pub runs: Vec<Run>,
}

pub async fn agent_detail(
    registry: &Registry,
    pool: &SqlitePool,
    id: &str,
    vendor: Option<&str>,
    limit: i64,
    stored: bool,
) -> Result<AgentDetail> {
    let record = registry.get(id).await?;
    let resolved = registry.resolve(id, vendor).await;
    let runs = if stored {
        list_runs(pool, Some(id), None, limit).await?
    } else {
        Vec::new()
    };
    Ok(AgentDetail {
        record,
        resolved,
        runs,
    })
}

/// A manual run (`ax agent run`, MCP `runStart`): created, and, when it
/// was started although the runtime does not enforce a restriction, that
/// acceptance audited.
pub async fn start_manual(registry: &Registry, new: NewRun, actor: &str) -> Result<Run> {
    let accepted = new.accept_unenforced;
    let run = create_run(registry, new).await?;
    if accepted {
        audit_acceptance(project(registry)?, actor, &run.id).await?;
    }
    Ok(run)
}

/// Log lines after `after_seq`: every one, or at most `limit` with whether
/// more follow; with `state`, whether the run has finished, read after the
/// lines.
pub struct LogTail {
    pub page: LogPage,
    pub finished: Option<bool>,
}

pub async fn log_tail(
    pool: &SqlitePool,
    id: &str,
    after_seq: i64,
    limit: Option<i64>,
    state: bool,
) -> Result<LogTail> {
    let page = match limit {
        Some(limit) => logs_page(pool, id, after_seq, limit).await?,
        None => LogPage {
            lines: logs(pool, id, after_seq).await?,
            more: false,
        },
    };
    let finished = if state && !page.more {
        Some(get_run(pool, id).await?.state.is_finished())
    } else {
        None
    };
    Ok(LogTail { page, finished })
}

/// A run's detail with its log lines after `after_seq` (MCP `run`).
pub async fn run_with_logs(
    pool: &SqlitePool,
    id: &str,
    after_seq: i64,
    limit: Option<i64>,
) -> Result<(RunDetail, LogPage)> {
    let detail = run_detail(pool, id).await?;
    let tail = log_tail(pool, id, after_seq, limit, false).await?;
    Ok((detail, tail.page))
}

/// A run's sealed context and its manifest (id, hash), when it has one.
pub struct Snapshot {
    pub body: serde_json::Value,
    pub manifest: Option<(String, String, serde_json::Value)>,
}

/// The sealed context of a run (SPEC-05 X20). A run without one is
/// [`Error::NotFound`].
pub async fn snapshot(pool: &SqlitePool, id: &str) -> Result<Snapshot> {
    let body = sealed_body(pool, id).await?;
    let manifest = manifest(pool, id).await?;
    Ok(Snapshot { body, manifest })
}

/// Two runs, for a comparison (`ax run diff`).
pub async fn run_pair(pool: &SqlitePool, first: &str, second: &str) -> Result<(Run, Run)> {
    Ok((get_run(pool, first).await?, get_run(pool, second).await?))
}

/// What `ax run prune` asks: the automatic retention to set (0 turns it
/// off), and what to prune now (days since a run ended).
#[derive(Debug, Clone, Copy, Default)]
pub struct PruneRequest {
    pub auto_days: Option<i64>,
    pub auto_run_days: Option<i64>,
    pub days: Option<i64>,
    pub run_days: Option<i64>,
}

/// The retention after a [`PruneRequest`], and what was pruned now.
pub struct PruneReport {
    pub retention: Retention,
    pub pruned: Option<Pruned>,
    pub pruned_runs: Option<Pruned>,
}

/// Sets the automatic retention, then prunes now. The retention is set
/// before a prune is checked, as each step is its own change.
pub async fn prune_with(
    pool: &SqlitePool,
    request: PruneRequest,
    actor: &str,
) -> Result<PruneReport> {
    if let Some(auto) = request.auto_days {
        set_retention_days(pool, (auto > 0).then_some(auto), actor).await?;
    }
    if let Some(auto) = request.auto_run_days {
        set_run_retention_days(pool, (auto > 0).then_some(auto), actor).await?;
    }
    let retention = retention(pool).await?;
    let pruned = match request.days {
        Some(days) if days < 1 => return Err(Error::Request("--days is at least 1".into())),
        Some(days) => Some(prune(pool, now_ms() - days * DAY_MS).await?),
        None => None,
    };
    let pruned_runs = match request.run_days {
        Some(days) if days < 1 => return Err(Error::Request("--run-days is at least 1".into())),
        Some(days) => Some(prune_runs(pool, now_ms() - days * DAY_MS).await?),
        None => None,
    };
    Ok(PruneReport {
        retention,
        pruned,
        pruned_runs,
    })
}

/// A change to the orchestration limits, before the report is read again.
pub enum LimitsChange {
    /// Nothing: the report only.
    None,
    /// MCP `limitsSet`'s body; see [`set_limits`].
    Body(serde_json::Value),
    /// `ax run budget` without `--scope`: the project's limits cleared
    /// (`clear`), then the day and month limits set from the patch.
    Project {
        clear: bool,
        patch: ProjectLimitsPatch,
    },
}

/// The limits report after a change (MCP `limits` and `limitsSet`, `ax run
/// budget`). With `migrate`, the limits of the earlier period settings move
/// into the budget settings first (SPEC-11 Q11-5).
pub async fn limits_report(
    registry: &Registry,
    pool: &SqlitePool,
    files: &crate::settings::ConfigFiles,
    migrate: bool,
    change: LimitsChange,
    actor: &str,
) -> Result<BudgetReport> {
    if migrate {
        Box::pin(migrate_period_limits(pool, files)).await?;
    }
    match change {
        LimitsChange::None => {}
        LimitsChange::Body(body) => {
            // A limit for an agent names an agent that is stored, as a
            // schedule for one does. Removing or clearing needs no agent: a
            // limit left behind by a removed agent can always be taken away.
            let sets = !["remove", "clear"]
                .iter()
                .any(|key| body.get(key).and_then(serde_json::Value::as_bool) == Some(true));
            if sets && body.get("scope").and_then(serde_json::Value::as_str) == Some("agent") {
                if let Some(target) = body.get("target").and_then(serde_json::Value::as_str) {
                    if matches!(registry.lookup(target).await?, (None, None)) {
                        return Err(Error::not_found("agent", target.to_string()));
                    }
                }
            }
            Box::pin(set_limits(pool, files, body, actor)).await?
        }
        LimitsChange::Project { clear, patch } => {
            if clear {
                clear_limits(pool, files, LimitScope::Project, actor).await?;
            }
            if !patch.is_empty() {
                set_project_limits(pool, files, &patch, actor).await?;
            }
        }
    }
    // Read again, the machine's settings too: the change is in the
    // settings files.
    Box::pin(budget_report(pool, &registry.module().machine)).await
}

/// MCP `limitsSet`'s body: a scoped limit (`scope`, `target`, `period`,
/// `maxRuns`, `maxCostUsd`, `perRunDefaultUsd`; with `remove: true` it is
/// removed), a scope cleared (`clear: true`, `scope`), or, with no `scope`,
/// the project's limits in the earlier terms (`maxRunsPerDay`,
/// `maxCostPerDayUsd`, `maxCostPerMonthUsd` or `maxCostPer30DaysUsd`,
/// `perRunDefaultUsd`), which replace the project's limits (SPEC-11 U3).
/// The earlier period limits are migrated first.
pub async fn set_limits(
    pool: &SqlitePool,
    files: &crate::settings::ConfigFiles,
    mut body: serde_json::Value,
    actor: &str,
) -> Result<()> {
    use serde_json::Value;
    let request = |error: serde_json::Error| Error::Request(error.to_string());
    migrate_period_limits(pool, files).await?;
    let Some(object) = body.as_object_mut() else {
        return Err(Error::Request("body must be an object".into()));
    };
    let flag = |object: &mut serde_json::Map<String, Value>, key: &str| match object.remove(key) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(on)) => Ok(on),
        Some(_) => Err(Error::Request(format!("{key} must be true or false"))),
    };
    let remove = flag(object, "remove")?;
    let clear = flag(object, "clear")?;
    let Some(scope) = object.get("scope").cloned() else {
        if remove || clear {
            return Err(Error::Request("remove and clear name a scope".into()));
        }
        let patch: ProjectLimitsPatch = serde_json::from_value(body).map_err(request)?;
        clear_limits(pool, files, LimitScope::Project, actor).await?;
        if !patch.is_empty() {
            set_project_limits(pool, files, &patch, actor).await?;
        }
        return Ok(());
    };
    let scope = scope.as_str().and_then(LimitScope::parse).ok_or_else(|| {
        Error::Request(format!(
            "unknown scope {scope}: use project, agent, schedule, workflow, vendor or installation"
        ))
    })?;
    if clear {
        clear_limits(pool, files, scope, actor).await?;
        return Ok(());
    }
    if remove {
        let target = object.get("target").and_then(Value::as_str);
        let period = object
            .get("period")
            .and_then(Value::as_str)
            .and_then(LimitPeriod::parse)
            .ok_or_else(|| Error::Request("remove names the period: day, week or month".into()))?;
        if !remove_limit(pool, files, scope, target, period, actor).await? {
            return Err(Error::Request(format!(
                "no {} limit per {} is set{}",
                scope.as_str(),
                period.as_str(),
                target.map(|t| format!(" for {t}")).unwrap_or_default()
            )));
        }
        return Ok(());
    }
    let limit: OrchestrationLimit = serde_json::from_value(body).map_err(request)?;
    set_limit(pool, files, &limit, actor).await
}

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
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM orch_runs WHERE schedule_id = ?1 AND id != ?2
             AND created_at > ?3 AND state NOT IN ('skipped', 'budget_exceeded')",
        )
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

    /// Why runs under these limits need approval, when they cannot be parsed.
    fn unreadable(&self) -> Option<String> {
        self.error.as_ref().map(|error| {
            format!(
                "the period limits cannot be read ({error}), so every run needs approval and \
                 none can be approved; set them again with `ax run budget` or clear them with \
                 `ax run budget --clear`"
            )
        })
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

/// Store the period limits.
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
    /// runtime reported its cost, `unknown` when it ended without one.
    pub kind: String,
    pub at: i64,
}

/// A ledger row as it is read: run, attempt, reserved, reported, kind, at.
type LedgerTuple = (String, i64, Option<f64>, Option<f64>, String, i64);

/// The ledger rows of one run, by attempt.
pub async fn ledger(pool: &SqlitePool, run_id: &str) -> Result<Vec<LedgerRow>> {
    ensure_schema(pool).await?;
    let rows: Vec<LedgerTuple> = sqlx::query_as(
        "SELECT run_id, attempt, reserved_usd, reported_usd, kind, at FROM orch_budget_ledger
         WHERE run_id = ?1 ORDER BY attempt",
    )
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

/// What one limit can promise and how much of it is used now (SPEC-11 U4).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitUsage {
    /// The limit's key, as stored (`maxRunsPerDay`, …), or
    /// `budget.maxCostUsd` for the per-run cap of each agent.
    pub key: String,
    pub label: String,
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
    let rows: Vec<(String, f64, i64)> = sqlx::query_as(
        "SELECT r.agent_id, TOTAL(l.reported_usd),
                COUNT(DISTINCT CASE WHEN l.reported_usd IS NULL AND r.started_at IS NOT NULL
                          AND (l.attempt < r.attempt
                               OR r.state NOT IN ('pending', 'queued', 'waiting_for_approval',
                                                  'preparing', 'running', 'cancelling',
                                                  'retrying'))
                     THEN r.id END)
         FROM orch_budget_ledger l JOIN orch_runs r ON r.id = l.run_id
         WHERE r.state != 'skipped'
         GROUP BY r.agent_id ORDER BY r.agent_id",
    )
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

/// The period limits, what each can promise and how much of it is used,
/// and the cost per agent: what `ax run budget`, MCP `limits` and the
/// admin's Budgets page show (SPEC-11 U2, U4).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BudgetReport {
    /// The project's own limits as stored; empty when none are stored or
    /// they cannot be parsed.
    #[serde(flatten)]
    pub limits: PeriodLimits,
    /// Which limits bind: `project`, `machine` (the machine's
    /// `monthlyLimitUsd`, for a project without its own), `none`, or
    /// `unreadable` (stored limits that cannot be parsed: every run needs
    /// approval).
    pub source: String,
    /// The stored text, when it cannot be parsed.
    pub raw: Option<String>,
    /// Why the stored text cannot be parsed.
    pub error: Option<String>,
    pub usage: Vec<LimitUsage>,
    pub agents: Vec<AgentCost>,
}

impl BudgetReport {
    /// The report in words, one line each, as `ax run budget` prints it and
    /// MCP `limits` gives it as its text.
    pub fn text(&self) -> String {
        let money = |usd: f64| format!("${usd:.2}");
        let mut lines = Vec::new();
        match self.source.as_str() {
            "unreadable" => lines.push(format!(
                "The period limits cannot be read ({}); stored value: {}. Every run needs \
                 approval and none can be approved until they are set again with \
                 `ax run budget` or cleared with `ax run budget --clear`.",
                self.error.as_deref().unwrap_or_default(),
                self.raw.as_deref().unwrap_or_default()
            )),
            "none" => lines.push("No period limits are set.".to_string()),
            "machine" => lines.push(
                "Period limits: the machine's monthlyLimitUsd (this project sets none)".to_string(),
            ),
            _ => lines.push("Period limits:".to_string()),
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
        if let Some(default) = self.limits.per_run_default_usd {
            lines.push(format!(
                "  reserved for a run whose agent sets no budget.maxCostUsd: {}",
                money(default)
            ));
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

/// The machine's limits for a project that sets none: its
/// `monthlyLimitUsd` as a 30-day limit.
fn machine_limits(machine: &crate::settings::MachineSettings) -> Option<PeriodLimits> {
    machine.monthly_limit_usd.map(|limit| PeriodLimits {
        max_cost_per_30_days_usd: Some(limit),
        ..PeriodLimits::default()
    })
}

/// The limits that bind a run now, read in `conn`: the project's own, or
/// the machine's when the project has none (never set, or cleared to `{}`).
/// `Err` holds the stored limits when they cannot be parsed.
async fn binding_limits(
    conn: &mut sqlx::SqliteConnection,
    machine: Option<PeriodLimits>,
) -> Result<(StoredLimits, Option<PeriodLimits>, &'static str)> {
    let value: Option<String> =
        sqlx::query_scalar("SELECT value FROM orch_flags WHERE key = 'period_limits'")
            .fetch_optional(&mut *conn)
            .await?;
    let stored = StoredLimits::read(value);
    if stored.error.is_some() {
        return Ok((stored, None, "unreadable"));
    }
    if !stored.limits.is_empty() {
        let own = stored.limits;
        return Ok((stored, Some(own), "project"));
    }
    match machine {
        Some(limits) => Ok((stored, Some(limits), "machine")),
        None => Ok((stored, None, "none")),
    }
}

/// Money used since `since`, over the budget ledger, and the part of it
/// that is reservations without a reported cost. An attempt counts its
/// reported cost, or its reservation when none was reported: unknown is
/// never zero. A run skipped from the queue never started and counts nothing.
async fn spent(conn: &mut sqlx::SqliteConnection, since: i64) -> Result<(f64, f64)> {
    let (used, reserved): (f64, f64) = sqlx::query_as(
        "SELECT TOTAL(COALESCE(l.reported_usd, l.reserved_usd, 0.0)),
                TOTAL(CASE WHEN l.reported_usd IS NULL THEN COALESCE(l.reserved_usd, 0.0)
                           ELSE 0.0 END)
         FROM orch_budget_ledger l JOIN orch_runs r ON r.id = l.run_id
         WHERE l.at >= ?1 AND r.state != 'skipped'",
    )
    .bind(since)
    .fetch_one(&mut *conn)
    .await?;
    Ok((used, reserved))
}

/// Runs started since `since`, refused and skipped ones left out, and the
/// run `exclude`.
async fn started(conn: &mut sqlx::SqliteConnection, since: i64, exclude: &str) -> Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COUNT(*) FROM orch_runs WHERE created_at >= ?1 AND id != ?2
         AND state NOT IN ('skipped', 'budget_exceeded')",
    )
    .bind(since)
    .bind(exclude)
    .fetch_one(&mut *conn)
    .await?)
}

/// The period limits with their use now, and the cost per agent.
pub async fn budget_report(
    pool: &SqlitePool,
    machine: &crate::settings::MachineSettings,
) -> Result<BudgetReport> {
    ensure_schema(pool).await?;
    let mut conn = pool.acquire().await?;
    let (stored, binding, source) = binding_limits(&mut conn, machine_limits(machine)).await?;
    let now = now_ms();
    let day_start = now - now.rem_euclid(DAY_MS);
    let mut usage = Vec::new();
    if let Some(limits) = binding {
        if let Some(max) = limits.max_runs_per_day {
            let used = started(&mut conn, day_start, "").await? as f64;
            usage.push(LimitUsage {
                key: "maxRunsPerDay".into(),
                label: "runs per UTC day".into(),
                kind: "hard".into(),
                unit: "runs".into(),
                limit: Some(max as f64),
                used: Some(used),
                remaining: Some((max as f64 - used).max(0.0)),
                reserved_usd: None,
                note: None,
            });
        }
        for (key, label, limit, since) in [
            (
                "maxCostPerDayUsd",
                "cost per UTC day",
                limits.max_cost_per_day_usd,
                day_start,
            ),
            (
                "maxCostPer30DaysUsd",
                "cost per 30 days",
                limits.max_cost_per_30_days_usd,
                now - 30 * DAY_MS,
            ),
        ] {
            let Some(limit) = limit else { continue };
            let (used, reserved) = spent(&mut conn, since).await?;
            usage.push(LimitUsage {
                key: key.into(),
                label: label.into(),
                kind: "hard".into(),
                unit: "usd".into(),
                limit: Some(limit),
                used: Some(used),
                remaining: Some((limit - used).max(0.0)),
                reserved_usd: Some(reserved),
                note: Some(
                    "checked before each run with its reservation; an attempt without a \
                     reported cost counts its reservation"
                        .into(),
                ),
            });
        }
    }
    usage.push(LimitUsage {
        key: "budget.maxCostUsd".into(),
        label: "per-run cost cap (post-hoc)".into(),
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
    Ok(BudgetReport {
        limits: stored.limits,
        source: source.into(),
        raw: stored.raw,
        error: stored.error,
        usage,
        agents: agent_costs(pool).await?,
    })
}

/// What a new run meets when it is checked against the period limits.
enum BudgetVerdict {
    Fits,
    /// A money limit is set and this run's cost cannot be bounded.
    NeedsApproval(String),
    Over(String),
}

const DAY_MS: i64 = 86_400_000;

/// What a run is checked with: the limits that bind now, read in `tx`, and
/// what the run reserves. The reserve is the run's own bound (its agent's
/// `budget.maxCostUsd`), else the limits' `perRunDefaultUsd`, else the
/// machine's `defaultMaxCostUsd` (SPEC-11 U1, Q11-4).
///
/// Runs inside the transaction that stores the run's move (its insert, its
/// approval or its retry), so two runs cannot both take the last of a limit.
/// The run `id` is left out of the run count; its earlier attempts' ledger
/// rows count, as they spent.
async fn budget_verdict(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    id: &str,
    own_bound: Option<f64>,
    machine: &crate::settings::MachineSettings,
) -> Result<(BudgetVerdict, Option<f64>)> {
    let (stored, binding, _) = binding_limits(tx, machine_limits(machine)).await?;
    let per_run_default = binding.and_then(|limits| limits.per_run_default_usd);
    let reserve = own_bound
        .or(per_run_default)
        .or(machine.default_max_cost_usd);
    // Limits that cannot be parsed fail closed (SPEC-11 U2).
    if let Some(reason) = stored.unreadable() {
        return Ok((BudgetVerdict::NeedsApproval(reason), reserve));
    }
    let Some(limits) = binding else {
        return Ok((BudgetVerdict::Fits, reserve));
    };
    let now = now_ms();
    let day_start = now - now.rem_euclid(DAY_MS);
    if let Some(max) = limits.max_runs_per_day {
        let started = started(tx, day_start, id).await?;
        if started >= max {
            return Ok((
                BudgetVerdict::Over(format!("{started} runs today; the limit is {max}")),
                reserve,
            ));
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
            return Ok((BudgetVerdict::NeedsApproval(NO_BOUND.into()), None));
        };
        let (used, _) = spent(tx, since).await?;
        if used + reserve > limit {
            return Ok((
                BudgetVerdict::Over(format!(
                    "${used:.2} used or reserved {label} plus ${reserve:.2} for this run passes the limit of ${limit:.2}"
                )),
                Some(reserve),
            ));
        }
    }
    Ok((BudgetVerdict::Fits, reserve))
}

/// Why a run waits for approval, and an approval is refused, when a money
/// limit is set and nothing bounds the run's cost.
const NO_BOUND: &str = "a cost limit is set and this agent has no budget.maxCostUsd, so its cost \
     cannot be bounded; set budget.maxCostUsd on the agent, perRunDefaultUsd on the period \
     limits (`ax run budget --per-run-default`), or the machine's \
     orchestration.defaultMaxCostUsd";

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
    let row = sqlx::query("SELECT * FROM orch_runs WHERE id = ?1")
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
    sqlx::query("SELECT * FROM orch_runs WHERE id = ?1")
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
    let mut tx = pool.begin().await?;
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
    let mut tx = pool.begin().await?;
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
    let mut tx = pool.begin().await?;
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
    let mut tx = pool.begin().await?;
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
    let mut tx = pool.begin().await?;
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
    let mut tx = pool.begin().await?;
    hold(&mut tx, fence).await?;
    crate::gate::store_token(&mut tx, &fence.run_id, &token).await?;
    tx.commit().await?;
    Ok(token)
}

/// A worker forgets the process group of its run once the group is stopped.
pub async fn forget_group(pool: &SqlitePool, fence: &Fence) -> Result<()> {
    let mut tx = pool.begin().await?;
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
    let mut tx = pool.begin().await?;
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
    let (verdict, reserve) = Box::pin(budget_verdict(tx, id, own, &module.machine)).await?;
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
) -> Result<Option<String>> {
    let module = registry.require(crate::settings::Access::Execute)?;
    let pool = project(registry)?;
    let mut resolved = registry.resolve(agent_id, vendor).await?;
    if let Some(limits) = limits {
        limits.apply(&mut resolved);
    }
    let mut tx = pool.begin().await?;
    let (verdict, _) = Box::pin(budget_verdict(
        &mut tx,
        "",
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
    let mut tx = pool.begin().await?;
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
    let mut tx = pool.begin().await?;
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
    let (verdict, reserve) = Box::pin(budget_verdict(&mut tx, id, own, machine)).await?;
    let run = match verdict {
        BudgetVerdict::NeedsApproval(reason) => {
            tx.rollback().await?;
            let reason = format!("approval of run {id} refused: {reason}");
            audit(pool, actor, "run.approve_refused", id, &reason).await?;
            return Err(Error::Refused(reason));
        }
        BudgetVerdict::Over(reason) => {
            move_run(&mut tx, id, BudgetExceeded, &reason, true).await?;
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
    let mut tx = pool.begin().await?;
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
    let mut tx = pool.begin().await?;
    // Write first, so the transaction holds the write lock from its start: a
    // read that later upgrades can fail with SQLITE_BUSY under concurrency.
    sqlx::query("UPDATE orch_runs SET state = state WHERE id = ?1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    if let Requeued::Refused(refusal) = requeue(&mut tx, id, reason, delay_ms, machine).await? {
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
    let mut tx = pool.begin().await?;
    hold(&mut tx, fence).await?;
    if let Requeued::Refused(refusal) =
        requeue(&mut tx, &fence.run_id, reason, delay_ms, machine).await?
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

async fn requeue(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    id: &str,
    reason: &str,
    delay_ms: i64,
    machine: &crate::settings::MachineSettings,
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
    let (verdict, reserve) = Box::pin(budget_verdict(tx, id, own, machine)).await?;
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
    let mut tx = pool.begin().await?;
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
    let mut tx = pool.begin().await?;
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
        let mut tx = pool.begin().await?;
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

/// What [`list_runs_where`] keeps: every field that is set must match.
#[derive(Debug, Clone, Default)]
pub struct RunFilter {
    pub agent: Option<String>,
    pub schedule: Option<String>,
    /// The event that started the run (its `trigger_ref`).
    pub event: Option<String>,
    pub correlation: Option<String>,
}

/// Runs that match `filter`, newest first.
pub async fn list_runs_where(
    pool: &SqlitePool,
    filter: &RunFilter,
    limit: i64,
) -> Result<Vec<Run>> {
    ensure_schema(pool).await?;
    sqlx::query(
        "SELECT * FROM orch_runs
         WHERE (?1 IS NULL OR agent_id = ?1) AND (?2 IS NULL OR schedule_id = ?2)
           AND (?3 IS NULL OR trigger_ref = ?3) AND (?4 IS NULL OR correlation_id = ?4)
         ORDER BY created_at DESC, id LIMIT ?5",
    )
    .bind(&filter.agent)
    .bind(&filter.schedule)
    .bind(&filter.event)
    .bind(&filter.correlation)
    .bind(limit)
    .fetch_all(pool)
    .await?
    .iter()
    .map(run_from)
    .collect()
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
    let mut tx = pool.begin().await?;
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
    /// Kept run worktrees (`.ax/runs/<id>`) removed.
    #[serde(default)]
    pub worktrees: u64,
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
    let mut tx = pool.begin().await?;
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
    })
}

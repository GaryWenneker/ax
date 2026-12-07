//! Schedules: when an agent runs, or a workflow (SPEC-10 U2). A schedule is
//! its own entity; an agent or a workflow has zero or more. Time, startup
//! and manual fires start here; event fires (`crate::events`) go through the
//! same fire path.

use crate::cron::{self, Cron};
use crate::error::{Error, Result};
use crate::model::{canonical_json, Expect};
use crate::runs::{self, now_ms, NewRun, Run, RunState};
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
        /// Trailing edge: a matching event waits until no other came for
        /// this long, and the run gets the last one's payload (SPEC-09 C3).
        #[serde(default)]
        debounce_secs: u64,
        /// After the last started run, ignore events for this long.
        #[serde(default)]
        cooldown_secs: u64,
        /// Ignore events more than this many hops from their first cause.
        #[serde(default = "three")]
        max_depth: u32,
        /// Let the agent's own events trigger it again.
        #[serde(default)]
        allow_self: bool,
        /// The longest a debounced burst waits before it fires; unset means
        /// 10 x `debounceSecs` (see [`Trigger::max_wait_secs`]).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_wait_secs: Option<u64>,
        /// An event older than this when it is handled is not acted on.
        #[serde(default = "hour")]
        max_age_secs: u64,
    },
}

impl Trigger {
    /// The longest wait of a debounced burst: the stored `maxWaitSecs`, else
    /// 10 x `debounceSecs`; `None` for a trigger without debounce.
    pub fn max_wait_secs(&self) -> Option<u64> {
        match self {
            Trigger::Event {
                max_wait_secs: Some(wait),
                ..
            } => Some(*wait),
            Trigger::Event { debounce_secs, .. } if *debounce_secs > 0 => {
                Some(debounce_secs.saturating_mul(10))
            }
            _ => None,
        }
    }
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

/// What happens to fire times that passed while the scheduler was down. A
/// `once` trigger fires once when it was missed, whatever this says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Missed {
    Skip,
    /// The default for a new schedule (master spec N6, SPEC-09 C2). A stored
    /// schedule keeps the value in its body.
    #[default]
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
fn hour() -> u64 {
    3600
}

/// The event types ax itself emits (`crate::sources`, runs, `ax event emit`
/// of a run). An event trigger names one of these or a custom type.
pub const KNOWN_EVENT_TYPES: &[&str] = &[
    "run.completed",
    "run.failed",
    "spec.updated",
    "spec.approved",
    "plan.updated",
    "plan.approved",
    "memory.changed",
    "git.commit",
];

/// The prefix of a custom event type, as `ax event emit custom.deploy` records it.
pub const CUSTOM_EVENT_PREFIX: &str = "custom.";

/// The longest `maxWaitSecs`: 10 x the longest debounce.
pub const MAX_WAIT_SECS: u64 = 864_000;

/// The longest `maxAgeSecs`: one week.
pub const MAX_AGE_SECS: u64 = 604_800;

/// The runs per hour an event trigger allows when `maxRunsPerHour` is unset
/// (SPEC-09 Q9-5). A time trigger has no default limit.
pub const DEFAULT_EVENT_RUNS_PER_HOUR: u32 = 12;

/// One schedule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Schedule {
    pub id: String,
    /// The agent to run. Empty (and not stored) when the schedule starts a
    /// workflow instead.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub agent: String,
    /// The workflow to start instead of an agent (SPEC-10 U2): a fire starts
    /// a workflow run with the prompt (or the event's prompt with its
    /// payload fenced) as the workflow's input. A schedule sets `agent` or
    /// `workflow`, not both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow: Option<String>,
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
    /// The most runs this schedule creates in one hour. Unset: 12 for an
    /// event trigger (SPEC-09 C6), no limit for any other trigger.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_runs_per_hour: Option<u32>,
}

impl Schedule {
    /// What a fire starts, in words: `agent site` or `workflow nightly`.
    pub fn target(&self) -> String {
        match &self.workflow {
            Some(workflow) => format!("workflow {workflow}"),
            None => format!("agent {}", self.agent),
        }
    }

    /// The runs-per-hour limit that applies: the stored one, else
    /// [`DEFAULT_EVENT_RUNS_PER_HOUR`] for an event trigger, else none.
    pub fn runs_per_hour_limit(&self) -> Option<u32> {
        self.max_runs_per_hour.or(match self.trigger {
            Trigger::Event { .. } => Some(DEFAULT_EVENT_RUNS_PER_HOUR),
            _ => None,
        })
    }
}

/// The last fire attempt of a schedule (SPEC-09 C7): when, what came of it,
/// why, and the run it made (or found again). The outcome is `started` (the
/// run exists; the reason says when it waits for approval), `skipped` by the
/// overlap policy, `refused` (run creation refused it, or the period limits
/// stopped its run at once: `over budget: ...`), `rate_limited` by
/// `maxRunsPerHour`, `cooldown`, or `missed` (fire times passed while ax was
/// off and the missed policy runs none of them).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LastFire {
    pub at: i64,
    pub outcome: String,
    pub reason: String,
    pub run_id: Option<String>,
    /// For a `refused` fire, the one sentence every surface shows (SPEC-09
    /// U7): `Not firing: <reason> — <what to do>`; see [`not_firing`].
    /// `None` for any other outcome.
    pub not_firing: Option<String>,
}

/// The sentence a schedule whose last fire was refused shows on the
/// Schedules page, in `ax schedule show` and in `scheduleShow`/`schedules`
/// (SPEC-09 U7): `Not firing: <reason> — <advice>`, for `agent` the
/// schedule's agent. Only `refused` means the schedule cannot fire as it
/// is: `skipped`, `cooldown`, `rate_limited`, `missed` and `expired` hold
/// one fire back and the next one goes ahead, and `started` fired. Each
/// cause run creation names has its own advice:
///
/// - the agent is disabled: enable it or pause this schedule;
/// - the agent is archived: unarchive it or pause this schedule;
/// - the agent does not exist: create it or point the schedule elsewhere;
/// - the agent is a template: point the schedule at an agent made from it;
/// - no runtime for the vendor: install it here or give the agent another;
/// - the kill switch is on: turn it off;
/// - over budget: raise the period limit or wait for the next period;
/// - a runtime that cannot enforce a restriction: loosen it or pick a
///   vendor that enforces it;
/// - anything else: fix the cause or pause this schedule.
pub fn not_firing(outcome: &str, reason: &str, agent: &str) -> Option<String> {
    if outcome != "refused" {
        return None;
    }
    // The error's own prefix says which error it was; the sentence starts
    // with what happened.
    let what = ["invalid definition: ", "failed: ", "orchestration is off: "]
        .iter()
        .find_map(|prefix| reason.strip_prefix(prefix))
        .unwrap_or(reason)
        .trim();
    let named = format!("agent {agent} ");
    let (what, advice) = if what == format!("{named}is disabled") {
        (
            format!("agent `{agent}` is disabled"),
            "enable it or pause this schedule".to_string(),
        )
    } else if what == format!("{named}is archived") {
        (
            format!("agent `{agent}` is archived"),
            "unarchive it or pause this schedule".to_string(),
        )
    } else if what == format!("{named}was not found") || what == format!("{named}does not exist") {
        (
            format!("agent `{agent}` does not exist"),
            "create it or point this schedule at another agent".to_string(),
        )
    } else if what == "a template cannot run" {
        (
            format!("agent `{agent}` is a template, which cannot run"),
            "point this schedule at an agent made from it".to_string(),
        )
    } else if what.starts_with("no runtime") {
        (
            what.to_string(),
            format!(
                "install that vendor's command on this machine or give agent `{agent}` another vendor"
            ),
        )
    } else if what == "the kill switch is on" {
        (
            what.to_string(),
            "turn it off to let schedules fire again".to_string(),
        )
    } else if what.starts_with("over budget") {
        (
            what.to_string(),
            "raise the period limit or wait for the next period".to_string(),
        )
    } else if what.starts_with("blocked: this runtime cannot enforce") {
        (
            what.to_string(),
            "loosen the agent's restrictions or give it a vendor that enforces them".to_string(),
        )
    } else {
        (
            what.to_string(),
            "fix the cause or pause this schedule".to_string(),
        )
    };
    Some(format!("Not firing: {what} — {advice}"))
}

/// [`not_firing`] for a schedule that starts `workflow` (SPEC-10 U2): the
/// workflow does not exist, the kill switch, an input the workflow needs, or
/// anything else. What its agent nodes meet is said on the node.
pub fn not_firing_workflow(outcome: &str, reason: &str, workflow: &str) -> Option<String> {
    if outcome != "refused" {
        return None;
    }
    let what = ["invalid definition: ", "failed: ", "orchestration is off: "]
        .iter()
        .find_map(|prefix| reason.strip_prefix(prefix))
        .unwrap_or(reason)
        .trim();
    let (what, advice) = if what == format!("workflow {workflow} does not exist") {
        (
            format!("workflow `{workflow}` does not exist"),
            "create it or point this schedule at another workflow",
        )
    } else if what == "the kill switch is on" {
        (what.to_string(), "turn it off to let schedules fire again")
    } else if what.starts_with("input ") {
        (
            what.to_string(),
            "give the input a default in the workflow, or start it by hand",
        )
    } else {
        (what.to_string(), "fix the cause or pause this schedule")
    };
    Some(format!("Not firing: {what} — {advice}"))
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
    /// The last fire attempt, or `None` before the first.
    pub last_fire: Option<LastFire>,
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
    match (schedule.agent.trim().is_empty(), &schedule.workflow) {
        (false, None) => {}
        (true, Some(workflow)) if valid_id(workflow) => {}
        (true, Some(workflow)) => {
            return Err(Error::Invalid(format!(
                "workflow id {workflow:?} is not valid"
            )))
        }
        (false, Some(_)) => {
            return Err(Error::Invalid(
                "a schedule starts an agent or a workflow: set agent or workflow, not both".into(),
            ))
        }
        (true, None) => {
            return Err(Error::Invalid(
                "a schedule starts an agent or a workflow: set agent or workflow".into(),
            ))
        }
    }
    cron::zone(&schedule.timezone)?;
    match &schedule.trigger {
        Trigger::Cron { expression } => {
            Cron::parse(expression)?;
        }
        Trigger::Interval { every_secs } if *every_secs < 10 => {
            return Err(Error::Invalid("an interval is at least 10 seconds".into()));
        }
        Trigger::Event { .. } => validate_event(&schedule.trigger)?,
        // SPEC-09 C8: a once fires only inside its own window (review 09
        // round 14).
        Trigger::Once { at } if !in_window(schedule, *at) => {
            return Err(Error::Invalid(
                "the once time must lie between Starts at (startAt) and Ends at (endAt)".into(),
            ));
        }
        _ => {}
    }
    if let Some(limit) = schedule.max_runs_per_hour {
        if !(1..=3600).contains(&limit) {
            return Err(Error::Invalid(format!(
                "maxRunsPerHour is 1 to 3600, not {limit}"
            )));
        }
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

/// Whether `name` is a custom event type: `custom.` and then one or more of
/// a-z, 0-9, dot, dash and underscore, 100 characters in all at most.
pub fn is_custom_event_type(name: &str) -> bool {
    name.len() <= 100
        && name.strip_prefix(CUSTOM_EVENT_PREFIX).is_some_and(|rest| {
            !rest.is_empty()
                && rest.bytes().all(|b| {
                    b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'_')
                })
        })
}

fn valid_filter_key(key: &str) -> bool {
    (1..=64).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

/// The checks of an event trigger (SPEC-09 U2). Each error names its field.
fn validate_event(trigger: &Trigger) -> Result<()> {
    let Trigger::Event {
        event_type,
        filter,
        debounce_secs,
        cooldown_secs,
        max_depth,
        max_wait_secs,
        max_age_secs,
        ..
    } = trigger
    else {
        return Ok(());
    };
    if !KNOWN_EVENT_TYPES.contains(&event_type.as_str()) && !is_custom_event_type(event_type) {
        return Err(Error::Invalid(format!(
            "eventType {event_type:?} is not an event ax records; use one of {} or a custom \
             type custom.<name> (a-z, 0-9, dot, dash, underscore), as `ax event emit` records it",
            KNOWN_EVENT_TYPES.join(", ")
        )));
    }
    if filter.len() > 16 {
        return Err(Error::Invalid(format!(
            "filter has {} rows; at most 16",
            filter.len()
        )));
    }
    for (key, value) in filter {
        if !valid_filter_key(key) {
            return Err(Error::Invalid(format!(
                "filter key {key:?} is 1 to 64 of A-Z, a-z, 0-9, underscore, dot and dash"
            )));
        }
        if value.chars().count() > 256 {
            return Err(Error::Invalid(format!(
                "filter value of {key:?} is at most 256 characters"
            )));
        }
    }
    if !(1..=10).contains(max_depth) {
        return Err(Error::Invalid(format!(
            "maxDepth is 1 to 10, not {max_depth}"
        )));
    }
    if *debounce_secs > 86_400 {
        return Err(Error::Invalid(format!(
            "debounceSecs is 0 to 86400, not {debounce_secs}"
        )));
    }
    if *cooldown_secs > 86_400 {
        return Err(Error::Invalid(format!(
            "cooldownSecs is 0 to 86400, not {cooldown_secs}"
        )));
    }
    if let Some(wait) = max_wait_secs {
        if wait < debounce_secs || *wait > MAX_WAIT_SECS {
            return Err(Error::Invalid(format!(
                "maxWaitSecs is at least debounceSecs ({debounce_secs}) and at most \
                 {MAX_WAIT_SECS}, not {wait}"
            )));
        }
    }
    if !(1..=MAX_AGE_SECS).contains(max_age_secs) {
        return Err(Error::Invalid(format!(
            "maxAgeSecs is 1 to {MAX_AGE_SECS}, not {max_age_secs}"
        )));
    }
    Ok(())
}

/// Whether `at` lies inside the schedule's own window: not before
/// `startAt`, not after `endAt` (SPEC-09 C8).
fn in_window(schedule: &Schedule, at: i64) -> bool {
    schedule.start_at.is_none_or(|start| at >= start) && schedule.end_at.is_none_or(|end| at <= end)
}

/// Whether the scheduler can plan this schedule at all: a cron needs its
/// zone and its expression, which [`next_time`] reads for every time it
/// plans; an interval or a once is planned without either. A schedule that
/// fails it is paused by the scheduler's pass (`schedule.invalid`), so
/// [`next_fires`] and [`upcoming`] check it before reading a stored time
/// (review 09 round 14).
fn plannable(schedule: &Schedule) -> Result<()> {
    if let Trigger::Cron { expression } = &schedule.trigger {
        Cron::parse(expression)?;
        cron::zone(&schedule.timezone)?;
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
        Trigger::Interval { every_secs } => after.checked_add(
            i64::try_from(*every_secs)
                .unwrap_or(i64::MAX)
                .saturating_mul(1000),
        ),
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

/// One coming fire time of a stored schedule (`ax schedule next`,
/// `scheduleNext`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NextFire {
    /// Milliseconds since the epoch: the fire time the run is made for.
    pub at: i64,
    /// The time is before `now`: it passed without a fire (ax or the
    /// scheduler was not running, the kill switch was on, or the pass is
    /// still to come within the grace), and the scheduler fires it on its
    /// next pass once it runs, as the missed policy says (SPEC-09 C2); for
    /// a paused schedule, when it is resumed ([`overdue_note`]).
    pub overdue: bool,
}

/// The note `ax schedule next` and the admin put after an overdue time
/// (review 09 round 10).
pub const OVERDUE_NOTE: &str =
    "overdue: passed without a fire; the scheduler fires it on its next pass once it runs";

/// The note after the overdue time of a paused schedule: no pass fires it
/// while it is paused; resuming it does (SPEC-09 G5; review 09 round 14).
pub const PAUSED_OVERDUE_NOTE: &str =
    "overdue: passed without a fire; it fires when the schedule is resumed";

/// The note `ax schedule next`, `scheduleNext` and the next-fire text put
/// after an overdue time: [`OVERDUE_NOTE`] for an enabled schedule,
/// [`PAUSED_OVERDUE_NOTE`] for a paused one.
pub fn overdue_note(enabled: bool) -> &'static str {
    if enabled {
        OVERDUE_NOTE
    } else {
        PAUSED_OVERDUE_NOTE
    }
}

/// The next `count` fire times of a stored schedule, read at `now`, as the
/// scheduler fires them (review 09 round 9). An enabled schedule starts from
/// its stored next fire time, which is the time the scheduler fires and
/// `scheduleUpcoming` lists, so an interval does not move with the time it
/// is read. A stored time that already passed is handled as the scheduler's
/// next pass would handle it at `now`: the times the missed policy still
/// fires come first, `overdue`, and the times after them follow. A paused
/// schedule has no stored time: its first time is the one resuming it now
/// stores ([`resumed_next`]), so a `once` whose time passed and that never
/// fired is that time, `overdue` (SPEC-09 G5; review 09 round 13), and the
/// times after it follow. A schedule the scheduler cannot plan
/// ([`plannable`]) is an error, also while its stored time is still ahead,
/// and a `once` outside its own window has no time (review 09 round 14).
pub fn next_fires(record: &ScheduleRecord, now: i64, count: usize) -> Result<Vec<NextFire>> {
    let schedule = &record.schedule;
    // Also when the stored time is still ahead: the pass at that time could
    // not plan it either (review 09 round 14).
    plannable(schedule)?;
    let plan = if record.enabled {
        planned(record, now)?
    } else {
        Planned {
            overdue: Vec::new(),
            next: resumed_next(schedule, record.last_run_at, now)?,
        }
    };
    let mut fires: Vec<NextFire> = plan
        .overdue
        .iter()
        .map(|&at| NextFire { at, overdue: true })
        .collect();
    let Some(next) = plan.next else {
        fires.truncate(count);
        return Ok(fires);
    };
    fires.push(NextFire {
        at: next,
        overdue: next < now,
    });
    let mut after = next;
    while fires.len() < count {
        let Some(next) = next_time(schedule, after)? else {
            break;
        };
        fires.push(NextFire {
            at: next,
            overdue: next < now,
        });
        after = next;
    }
    fires.truncate(count);
    Ok(fires)
}

/// What the scheduler does with an enabled schedule from `now` on.
struct Planned {
    /// The stored times that passed and that its next pass still fires, as
    /// the missed policy says: overdue.
    overdue: Vec<i64>,
    /// The first time it fires after them; the times after it follow from
    /// [`next_time`].
    next: Option<i64>,
}

/// The plan of an enabled schedule read at `now`: its stored time when that
/// is still to come, or else what the scheduler's next pass fires
/// ([`due_plan`]) and stores. [`next_fires`] and [`upcoming`] both read it,
/// so they cannot drift apart (review 09 round 10).
fn planned(record: &ScheduleRecord, now: i64) -> Result<Planned> {
    // The scheduler fires only a stored time.
    let Some(stored) = record.next_run_at else {
        return Ok(Planned {
            overdue: Vec::new(),
            next: None,
        });
    };
    if stored >= now {
        // A once stored outside its own window (accepted before round 14)
        // is never fired ([`due_plan`]).
        return Ok(Planned {
            overdue: Vec::new(),
            next: Some(stored).filter(|at| {
                !matches!(record.schedule.trigger, Trigger::Once { .. })
                    || in_window(&record.schedule, *at)
            }),
        });
    }
    let plan = due_plan(&record.schedule, stored, now)?;
    Ok(Planned {
        overdue: plan.times,
        next: plan.next,
    })
}

/// The most entries [`upcoming`] returns.
pub const UPCOMING_CAP: usize = 500;

/// One upcoming fire time of a schedule (SPEC-09 U3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpcomingEntry {
    pub schedule_id: String,
    /// The agent it runs; empty when it starts a workflow.
    pub agent: String,
    /// The workflow it starts, if it starts one (SPEC-10 U2).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workflow: Option<String>,
    /// Milliseconds since the epoch.
    pub at: i64,
    /// `at` as ISO 8601 UTC: `2026-03-29T01:00:00Z`.
    pub at_utc: String,
    /// `at` on the schedule's clock: `2026-03-29 03:00 +02:00 Europe/Amsterdam`.
    pub local: String,
    pub timezone: String,
    /// The UTC offset of the schedule's zone at `at`: `+02:00`.
    pub offset: String,
    /// The offset differs from the one of this schedule's previous entry (for
    /// its first entry: from the offset at the start of the window).
    pub dst_shift: bool,
    /// The trigger in words.
    pub trigger: String,
    /// The overlap policy in words.
    pub overlap: String,
    /// The missed policy in words.
    pub missed: String,
}

impl UpcomingEntry {
    /// What the fire starts, as [`Schedule::target`] says it: `agent X`, or
    /// `workflow X` for a schedule that starts one (review 10 round 10 S1).
    pub fn target(&self) -> String {
        match &self.workflow {
            Some(workflow) => format!("workflow {workflow}"),
            None => format!("agent {}", self.agent),
        }
    }
}

/// The fire times of the enabled time schedules in a window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Upcoming {
    pub from: i64,
    pub to: i64,
    pub entries: Vec<UpcomingEntry>,
    /// More fire times fall in the window than [`UPCOMING_CAP`].
    pub capped: bool,
    pub cap: usize,
    /// The enabled schedules in the answer whose fire times cannot be worked
    /// out (a zone or expression stored before a check that refuses it now),
    /// ordered by id; the others are still listed (review 09 round 14).
    pub unplanned: Vec<Unplanned>,
}

/// The words for one [`Unplanned`] schedule in `ax schedule upcoming` and
/// the `scheduleUpcoming` text, as the admin says it:
/// `<id>: its next fire time cannot be worked out: <error>`.
pub fn unplanned_text(unplanned: &Unplanned) -> String {
    format!(
        "{}: its next fire time cannot be worked out: {}",
        unplanned.schedule_id, unplanned.error
    )
}

/// An enabled schedule [`upcoming`] cannot plan, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Unplanned {
    pub schedule_id: String,
    /// The same error `scheduleNext` and `nextFireError` give.
    pub error: String,
}

/// The fire times of every enabled `cron`, `interval` and `once` schedule
/// from `from` to `to` (both included), ordered by time and then id, as
/// the scheduler fires them read at `now`. A `from` before `now` starts at
/// `now`: no time before it is listed. A schedule that cannot be planned is
/// left out and named in [`Upcoming::unplanned`] (review 09 round 14).
pub fn upcoming(
    records: &[ScheduleRecord],
    now: i64,
    from: i64,
    to: i64,
    ids: Option<&[String]>,
) -> Result<Upcoming> {
    // Caller input: bounded before any arithmetic on it (review 09 L5).
    for (name, value) in [("from", from), ("to", to)] {
        if !(0..=MAX_UPCOMING_TIME_MS).contains(&value) {
            return Err(Error::Invalid(format!(
                "{name} is milliseconds since the epoch from 0 to \
                 {MAX_UPCOMING_TIME_MS} (the year 9999), not {value}"
            )));
        }
    }
    if to <= from {
        return Err(Error::Invalid(
            "the window ends before it starts: to is after from".into(),
        ));
    }
    if to - from > MAX_UPCOMING_WINDOW_MS {
        return Err(Error::Invalid(
            "the window is at most 366 days: choose a later from or an earlier to".into(),
        ));
    }
    if let Some(ids) = ids {
        if let Some(missing) = ids
            .iter()
            .find(|id| !records.iter().any(|record| &record.schedule.id == *id))
        {
            return Err(Error::not_found("schedule", missing.to_string()));
        }
    }
    let mut entries = Vec::new();
    let mut unplanned = Vec::new();
    let mut capped = false;
    for record in records {
        let schedule = &record.schedule;
        if !record.enabled || ids.is_some_and(|ids| !ids.contains(&schedule.id)) {
            continue;
        }
        // One schedule that cannot be planned is named; the others are
        // still listed (review 09 round 14).
        let times = match window_times(record, now, from, to) {
            Ok(times) => times,
            Err(error) => {
                unplanned.push(Unplanned {
                    schedule_id: schedule.id.clone(),
                    error: error.to_string(),
                });
                continue;
            }
        };
        // More than the cap from one schedule: the window holds more than the cap.
        capped |= times.len() > UPCOMING_CAP;
        let trigger = crate::describe::trigger(schedule);
        let overlap = crate::describe::overlap(schedule);
        let missed = crate::describe::missed(schedule);
        let mut previous = crate::describe::offset(from.max(now), &schedule.timezone);
        for at in times.into_iter().take(UPCOMING_CAP) {
            let offset = crate::describe::offset(at, &schedule.timezone);
            entries.push(UpcomingEntry {
                schedule_id: schedule.id.clone(),
                agent: schedule.agent.clone(),
                workflow: schedule.workflow.clone(),
                at,
                at_utc: crate::describe::utc_iso(at),
                local: crate::describe::wall_time(at, &schedule.timezone),
                timezone: schedule.timezone.clone(),
                dst_shift: offset != previous,
                offset: offset.clone(),
                trigger: trigger.clone(),
                overlap: overlap.clone(),
                missed: missed.clone(),
            });
            previous = offset;
        }
    }
    entries.sort_by(|a, b| {
        a.at.cmp(&b.at)
            .then_with(|| a.schedule_id.cmp(&b.schedule_id))
    });
    capped |= entries.len() > UPCOMING_CAP;
    entries.truncate(UPCOMING_CAP);
    unplanned.sort_by(|a: &Unplanned, b: &Unplanned| a.schedule_id.cmp(&b.schedule_id));
    Ok(Upcoming {
        from,
        to,
        entries,
        capped,
        cap: UPCOMING_CAP,
        unplanned,
    })
}

/// The longest window [`upcoming`] reads: 366 days.
const MAX_UPCOMING_WINDOW_MS: i64 = 366 * 86_400_000;

/// The latest `from` or `to` [`upcoming`] accepts: 9999-12-31T23:59:59.999Z.
pub const MAX_UPCOMING_TIME_MS: i64 = 253_402_300_799_999;

/// The fire times of one enabled schedule from `from` to `to`, at most one
/// more than [`UPCOMING_CAP`]. A cron follows the clock from `from`. An
/// interval and a once follow the plan the scheduler fires read at `now`
/// ([`planned`], the one [`next_fires`] lists): the stored next fire time,
/// or, when that passed, the time the scheduler's next pass stores after
/// the overdue ones. Overdue times are not listed. An interval counts from
/// that time in steps of its interval up to `from` (review 09 round 10).
/// No time before `now` is listed, for any kind: a `from` in the past
/// starts at `now`, so a cron does not list clock times that already
/// passed (review 09 round 11). The window still ends at `to`.
fn window_times(record: &ScheduleRecord, now: i64, from: i64, to: i64) -> Result<Vec<i64>> {
    let schedule = &record.schedule;
    plannable(schedule)?;
    let from = from.max(now);
    let first = match &schedule.trigger {
        Trigger::Cron { .. } => next_time(schedule, from - 1)?,
        Trigger::Interval { every_secs } => match planned(record, now)?.next {
            Some(next) if next < from => {
                let every = i64::try_from(*every_secs)
                    .unwrap_or(i64::MAX)
                    .max(1)
                    .saturating_mul(1000);
                let steps = from.saturating_sub(next).saturating_add(every - 1) / every;
                next.checked_add(steps.saturating_mul(every))
                    .filter(|at| schedule.end_at.is_none_or(|end| *at <= end))
            }
            next => next,
        },
        Trigger::Once { .. } => planned(record, now)?.next,
        _ => None,
    };
    let mut times = Vec::new();
    let mut next = first.filter(|at| *at >= from);
    while let Some(at) = next.filter(|at| *at <= to) {
        times.push(at);
        if times.len() > UPCOMING_CAP {
            break;
        }
        next = next_time(schedule, at)?;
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
    let schedule: Schedule =
        serde_json::from_str(&body).map_err(|e| Error::Invalid(e.to_string()))?;
    Ok(ScheduleRecord {
        version: row.try_get("version")?,
        enabled: row.try_get::<i64, _>("enabled")? != 0,
        next_run_at: row.try_get("next_run_at")?,
        last_run_at: row.try_get("last_run_at")?,
        last_fire: match row.try_get::<Option<i64>, _>("last_fire_at")? {
            Some(at) => {
                let outcome: String = row
                    .try_get::<Option<String>, _>("last_fire_outcome")?
                    .unwrap_or_default();
                let reason: String = row
                    .try_get::<Option<String>, _>("last_fire_reason")?
                    .unwrap_or_default();
                Some(LastFire {
                    at,
                    not_firing: match &schedule.workflow {
                        Some(workflow) => not_firing_workflow(&outcome, &reason, workflow),
                        None => not_firing(&outcome, &reason, &schedule.agent),
                    },
                    outcome,
                    reason,
                    run_id: row.try_get("last_fire_run")?,
                })
            }
            None => None,
        },
        schedule,
    })
}

/// Read one schedule.
pub async fn get(pool: &SqlitePool, id: &str) -> Result<ScheduleRecord> {
    ensure_schema(pool).await?;
    let row = sqlx::query(concat!(
        "SELECT ",
        crate::schema::schedule_columns!(),
        " FROM orch_schedules WHERE id = ?1"
    ))
    .bind(id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| Error::not_found("schedule", id.to_string()))?;
    record(&row)
}

/// Every schedule, by id.
pub async fn list(pool: &SqlitePool) -> Result<Vec<ScheduleRecord>> {
    ensure_schema(pool).await?;
    sqlx::query(concat!(
        "SELECT ",
        crate::schema::schedule_columns!(),
        " FROM orch_schedules ORDER BY id"
    ))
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
    registry.require(crate::settings::Access::Author)?;
    let pool = project(registry)?;
    ensure_schema(pool).await?;
    validate(&schedule)?;
    check_target(registry, &schedule).await?;
    let body = canonical_json(&schedule)?;
    let now = now_ms();
    let current: Option<(i64, String, i64, Option<i64>)> = sqlx::query_as(
        "SELECT version, body, enabled, last_run_at FROM orch_schedules WHERE id = ?1",
    )
    .bind(&schedule.id)
    .fetch_optional(pool)
    .await?;
    expect.check(
        "schedule",
        &schedule.id,
        current.as_ref().map(|(version, _, _, _)| *version),
    )?;
    if let Some((_, stored, _, _)) = &current {
        let stored: Schedule =
            serde_json::from_str(stored).map_err(|e| Error::Storage(e.to_string()))?;
        same_kind(&stored, &schedule)?;
    }
    let version = match &current {
        Some((_, stored, _, _)) if stored == &body => return get(pool, &schedule.id).await,
        Some((version, _, _, _)) => version + 1,
        None => 1,
    };
    let enabled = current
        .as_ref()
        .is_some_and(|(_, _, enabled, _)| *enabled != 0);
    let next = if enabled {
        let last_run_at = current.as_ref().and_then(|(_, _, _, last)| *last);
        resumed_next(&schedule, last_run_at, now)?
    } else {
        None
    };
    let mut tx = crate::schema::begin_write(pool).await?;
    // Another save may have come first: the stored version is checked again
    // by the write, which then changes no row. A change clears the last fire:
    // it described the schedule as it was (its history keeps the runs, the
    // audit trail the refusal).
    let stored_before = current.as_ref().map_or(0, |(version, _, _, _)| *version);
    let written = sqlx::query(
        "INSERT INTO orch_schedules (id, body, version, enabled, next_run_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, 0, NULL, ?4, ?4)
         ON CONFLICT (id) DO UPDATE SET body = ?2, version = ?3, next_run_at = ?5, updated_at = ?4,
            last_fire_at = NULL, last_fire_outcome = NULL, last_fire_reason = NULL,
            last_fire_run = NULL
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
    // A waiting debounced fire belongs to the schedule as it was: the change
    // drops it, and its event says why (review 09 round 3).
    crate::events::drop_pending(&mut tx, &schedule.id, crate::events::Dropped::Changed).await?;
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

/// A save keeps what a stored schedule starts: an agent schedule stays an
/// agent schedule and a workflow schedule a workflow schedule (10-R12 S1).
/// Its last fire, its history and the rows of the events it handled name
/// runs of that kind; a schedule for the other kind is a new schedule.
fn same_kind(stored: &Schedule, next: &Schedule) -> Result<()> {
    let (from, to) = match (&stored.workflow, &next.workflow) {
        (Some(workflow), None) => (format!("workflow {workflow}"), "an agent"),
        (None, Some(_)) => (format!("agent {}", stored.agent), "a workflow"),
        _ => return Ok(()),
    };
    Err(Error::Invalid(format!(
        "schedule {id} starts {from}; a save cannot change it to start {to}. \
         Create a new schedule with another id for {to} instead",
        id = stored.id
    )))
}

/// The checks of a save that a preview runs after [`validate`], read-only:
/// [`check_target`], and for an id that is stored, the refusal to switch the
/// schedule between an agent and a workflow (10-R13 S1). `ax schedule
/// preview` and `schedulePreview` run it, so a preview gives the checks of a
/// save, except the version check of an update.
pub async fn check_preview(registry: &Registry, schedule: &Schedule) -> Result<()> {
    check_target(registry, schedule).await?;
    let pool = project(registry)?;
    ensure_schema(pool).await?;
    let stored: Option<(String,)> = sqlx::query_as("SELECT body FROM orch_schedules WHERE id = ?1")
        .bind(&schedule.id)
        .fetch_optional(pool)
        .await?;
    if let Some((stored,)) = stored {
        let stored: Schedule =
            serde_json::from_str(&stored).map_err(|e| Error::Storage(e.to_string()))?;
        same_kind(&stored, schedule)?;
    }
    Ok(())
}

/// The target check of a save, read-only: a workflow schedule's workflow
/// exists and a fire can start it, an agent schedule's agent exists. A save
/// runs it after [`validate`], and a preview through [`check_preview`]
/// (10-R11 S2).
pub async fn check_target(registry: &Registry, schedule: &Schedule) -> Result<()> {
    match &schedule.workflow {
        Some(workflow) => {
            let pool = project(registry)?;
            ensure_schema(pool).await?;
            check_workflow_target(pool, workflow).await
        }
        None => registry.get(&schedule.agent).await.map(|_| ()),
    }
}

/// A workflow a schedule starts exists, and a fire can start it: every input
/// it requires has a default, as a fire gives no input values.
async fn check_workflow_target(pool: &SqlitePool, id: &str) -> Result<()> {
    let (workflow, _) = crate::workflow::get(pool, id)
        .await
        .map_err(|error| match error {
            Error::NotFound { .. } => Error::MissingReference {
                kind: "workflow".into(),
                id: id.into(),
            },
            other => other,
        })?;
    if let Some((name, _)) = workflow
        .inputs
        .iter()
        .find(|(_, spec)| spec.required && spec.default.is_none())
    {
        return Err(Error::Invalid(format!(
            "workflow {id} requires input {name}, which a schedule does not give: give it a \
             default or start the workflow by hand"
        )));
    }
    Ok(())
}

/// The next fire time of an enabled schedule that is resumed or changed at
/// `now`: from now, except that a `once` schedule whose time passed and that
/// has not fired yet is due at once (SPEC-09 G5; review 09 L1 for a change).
fn resumed_next(schedule: &Schedule, last_run_at: Option<i64>, now: i64) -> Result<Option<i64>> {
    Ok(match &schedule.trigger {
        // Only inside its own window: a once stored before its startAt
        // (accepted before round 14) does not fire on resume (SPEC-09 C8).
        Trigger::Once { at } if *at <= now && last_run_at.is_none() => {
            Some(*at).filter(|at| in_window(schedule, *at))
        }
        _ => next_time(schedule, now)?,
    })
}

/// Pause or resume. Resuming computes the next fire time from now; a `once`
/// schedule resumed after its time that has not fired yet is due at once
/// (SPEC-09 G5). Resuming also clears the last fire, which described the
/// schedule before the pause. A schedule that is already in the asked state
/// is left as it is. Pausing stops work, so it is allowed while the module is
/// off; resuming is not.
pub async fn set_enabled(
    registry: &Registry,
    id: &str,
    enabled: bool,
    actor: &str,
) -> Result<ScheduleRecord> {
    registry.require(if enabled {
        crate::settings::Access::Author
    } else {
        crate::settings::Access::Shutdown
    })?;
    let pool = project(registry)?;
    let current = get(pool, id).await?;
    let now = now_ms();
    let next = if enabled {
        resumed_next(&current.schedule, current.last_run_at, now)?
    } else {
        None
    };
    // Only a change of state writes: resuming a schedule that runs keeps its
    // last fire and its next time, and pausing a paused one changes nothing
    // (review 09 round 2). The state is compared in the statement itself, so
    // of two calls that race only one changes it.
    let mut tx = crate::schema::begin_write(pool).await?;
    let changed = sqlx::query(
        "UPDATE orch_schedules SET enabled = ?1, next_run_at = ?2, updated_at = ?3,
            last_fire_at = CASE WHEN ?1 THEN NULL ELSE last_fire_at END,
            last_fire_outcome = CASE WHEN ?1 THEN NULL ELSE last_fire_outcome END,
            last_fire_reason = CASE WHEN ?1 THEN NULL ELSE last_fire_reason END,
            last_fire_run = CASE WHEN ?1 THEN NULL ELSE last_fire_run END
         WHERE id = ?4 AND enabled != ?1",
    )
    .bind(i64::from(enabled))
    .bind(next)
    .bind(now_ms())
    .bind(id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if changed == 0 {
        tx.rollback().await?;
        return get(pool, id).await;
    }
    // A pause drops a waiting debounced fire, and its event says why
    // (review 09 round 3); resuming does not bring it back.
    if !enabled {
        crate::events::drop_pending(&mut tx, id, crate::events::Dropped::Paused).await?;
    }
    tx.commit().await?;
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
pub async fn delete(registry: &Registry, id: &str, actor: &str) -> Result<()> {
    registry.require(crate::settings::Access::Author)?;
    let pool = project(registry)?;
    get(pool, id).await.map_err(|error| match error {
        Error::NotFound { .. } => Error::MissingReference {
            kind: "schedule".into(),
            id: id.into(),
        },
        other => other,
    })?;
    let mut tx = crate::schema::begin_write(pool).await?;
    for statement in [
        "DELETE FROM orch_schedules WHERE id = ?1",
        "DELETE FROM orch_schedule_revisions WHERE schedule_id = ?1",
    ] {
        sqlx::query(statement).bind(id).execute(&mut *tx).await?;
    }
    // The outcome row of a waiting debounced fire stays, with why, so the
    // event's detail says what became of it (review 09 round 3).
    crate::events::drop_pending(&mut tx, id, crate::events::Dropped::Deleted).await?;
    tx.commit().await?;
    runs::audit(pool, actor, "schedule.delete", id, "").await
}

/// Copy schedule `id` to `new_id` with every other field as it is. The copy
/// is a new schedule: stored paused at version 1, refused with `exists` when
/// `new_id` is taken.
pub async fn duplicate(
    registry: &Registry,
    id: &str,
    new_id: &str,
    actor: &str,
) -> Result<ScheduleRecord> {
    registry.require(crate::settings::Access::Author)?;
    let pool = project(registry)?;
    let mut copy = get(pool, id).await?.schedule;
    copy.id = new_id.to_string();
    let saved = save_as(registry, copy, actor, Expect::New).await?;
    runs::audit(
        pool,
        actor,
        "schedule.duplicate",
        new_id,
        &format!("from {id}"),
    )
    .await?;
    Ok(saved)
}

/// Store the last fire attempt of a schedule (SPEC-09 C7).
pub(crate) async fn record_fire(
    pool: &SqlitePool,
    id: &str,
    at: i64,
    outcome: &str,
    reason: &str,
    run_id: Option<&str>,
) -> Result<()> {
    sqlx::query(
        "UPDATE orch_schedules SET last_fire_at = ?1, last_fire_outcome = ?2,
            last_fire_reason = ?3, last_fire_run = ?4 WHERE id = ?5",
    )
    .bind(at)
    .bind(outcome)
    .bind(reason)
    .bind(run_id)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// One fire of a schedule: what the run is made from. A time fire uses
/// [`FireRequest::at_time`]; an event fire (`crate::events`) names its event.
#[derive(Debug, Clone)]
pub(crate) struct FireRequest {
    /// The time of the fire, stored as the schedule's last fire.
    pub time: i64,
    pub trigger_kind: String,
    pub trigger_ref: String,
    /// One run per key: a second fire with it returns the first run.
    pub key: String,
    pub prompt: String,
    pub correlation_id: Option<String>,
    pub event_depth: i64,
    /// The time the cooldown is measured at; `None` for a trigger without one.
    pub cooldown: Option<(u64, i64)>,
    /// A later catch-up time of the tick that fired an earlier one (SPEC-09
    /// U7, G21): it is queued behind its siblings whatever the overlap
    /// policy, so the run the earlier time just created neither skips it
    /// (`skip`, `parallel` at its limit) nor is cancelled by it (`replace`).
    /// The first fire time of a tick goes through the policy as usual.
    pub sibling: bool,
}

impl FireRequest {
    fn at_time(schedule: &Schedule, time: i64, trigger_kind: &str, key: String) -> Self {
        FireRequest {
            time,
            trigger_kind: trigger_kind.to_string(),
            trigger_ref: format!("{}@{time}", schedule.id),
            key,
            prompt: schedule.prompt.clone(),
            correlation_id: None,
            event_depth: 0,
            cooldown: None,
            sibling: false,
        }
    }
}

/// `replace`: cancel the active runs of `schedule_id` stored before `run_id`.
///
/// It cancels only the runs stored before its own, by rowid: SQLite stores
/// one row at a time, so of two fires that race (two processes) the later
/// one sees the earlier one's run and cancels it, and the earlier one does
/// not see or cancel the later one. The newest run is the one that stays. A
/// timestamp would not do: a fire can take its time before another and store
/// its run after it. A run a worker has claimed (`preparing`) or that waits
/// to retry is as active as a queued or running one, as `overlap_skip`
/// counts it (review 09-16).
pub(crate) async fn replace_earlier(
    pool: &SqlitePool,
    schedule_id: &str,
    run_id: &str,
) -> Result<()> {
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM orch_runs WHERE schedule_id = ?1
         AND rowid < (SELECT rowid FROM orch_runs WHERE id = ?2)
         AND state IN ('pending', 'queued', 'waiting_for_approval', 'preparing', 'running',
                       'paused', 'retrying')",
    )
    .bind(schedule_id)
    .bind(run_id)
    .fetch_all(pool)
    .await?;
    for id in ids {
        // A run that just finished cannot be cancelled; that is fine.
        let _ = runs::cancel(pool, &id, "scheduler").await;
    }
    Ok(())
}

/// Fire one schedule for `time`, and store the attempt as its last fire:
/// `started`, `skipped` by the overlap policy, `rate_limited` or `cooldown`
/// by its safeguards, or `refused` with the reason run creation gave or the
/// period limit that stopped the run (see [`fire_outcome`]). A refusal by the
/// module writes nothing.
async fn fire(
    registry: &Registry,
    record: &ScheduleRecord,
    time: i64,
    trigger_kind: &str,
    sibling: bool,
) -> Result<Fired> {
    let key = format!("schedule:{}:{time}", record.schedule.id);
    let request = FireRequest {
        sibling,
        ..FireRequest::at_time(&record.schedule, time, trigger_kind, key)
    };
    fire_request(registry, record, &request)
        .await
        .map(|(fired, _)| fired)
}

/// What a fire started: an agent run, or a workflow run of a schedule that
/// targets a workflow (SPEC-10 U2).
#[derive(Debug, Clone)]
pub enum Fired {
    Run(Box<Run>),
    Workflow(crate::workflow::WorkflowRun),
}

impl Fired {
    /// The id of the run or workflow run.
    pub fn id(&self) -> &str {
        match self {
            Fired::Run(run) => &run.id,
            Fired::Workflow(run) => &run.id,
        }
    }

    /// The agent run, when the fire started one.
    pub fn run(self) -> Option<Run> {
        match self {
            Fired::Run(run) => Some(*run),
            Fired::Workflow(_) => None,
        }
    }
}

/// [`fire`] for any request, the one path of time, manual and event fires
/// (SPEC-09 C8). Returns the run and, when the overlap policy skipped it,
/// why.
pub(crate) async fn fire_request(
    registry: &Registry,
    record: &ScheduleRecord,
    request: &FireRequest,
) -> Result<(Fired, Option<String>)> {
    let pool = project(registry)?;
    let attempt = match &record.schedule.workflow {
        Some(workflow) => fire_workflow(registry, record, workflow, request)
            .await
            .map(|run| (Fired::Workflow(run), None)),
        None => fire_unrecorded(registry, record, request)
            .await
            .map(|(run, skipped)| (Fired::Run(Box::new(run)), skipped)),
    };
    let id = &record.schedule.id;
    let time = request.time;
    match &attempt {
        Ok((fired, skipped)) => {
            let (outcome, reason) = fire_outcome(pool, fired, skipped.as_deref()).await?;
            record_fire(pool, id, time, outcome, &reason, Some(fired.id())).await?
        }
        Err(Error::Storage(_)) => {}
        Err(Error::Disabled(_)) if registry.require(crate::settings::Access::Execute).is_err() => {}
        Err(Error::Throttled { outcome, reason }) => {
            record_fire(pool, id, time, outcome, reason, None).await?
        }
        Err(error) => record_fire(pool, id, time, "refused", &error.to_string(), None).await?,
    }
    attempt
}

/// What a fire that made (or found again) `run` comes to, as the schedule's
/// last fire and the event outcome (SPEC-09 U7, C7): `skipped` by the
/// overlap policy; `refused` when the run was stopped by the period limits
/// at once (it never runs), with the limit; otherwise `started`, with the
/// gate's reason when the run waits for approval.
pub(crate) async fn fire_outcome(
    pool: &SqlitePool,
    fired: &Fired,
    skipped: Option<&str>,
) -> Result<(&'static str, String)> {
    if let Some(reason) = skipped {
        return Ok(("skipped", reason.to_string()));
    }
    let run = match fired {
        Fired::Run(run) => run,
        // A workflow run is started; what its nodes meet is said on them.
        Fired::Workflow(run) => {
            return Ok((
                "started",
                format!(
                    "workflow run {} of workflow {} is {}",
                    run.id, run.workflow_id, run.state
                ),
            ))
        }
    };
    let gate = match run.state {
        RunState::BudgetExceeded | RunState::WaitingForApproval => runs::events(pool, &run.id)
            .await?
            .into_iter()
            .rev()
            .find(|event| event.to == run.state.as_str())
            .map(|event| event.message),
        _ => None,
    };
    Ok(match (run.state, gate) {
        (RunState::BudgetExceeded, gate) => (
            "refused",
            format!(
                "over budget: {}; run {} is budget_exceeded",
                gate.unwrap_or_else(|| "a period limit is reached".into()),
                run.id
            ),
        ),
        (state, Some(gate)) => (
            "started",
            format!("run {} is {}: {gate}", run.id, state.as_str()),
        ),
        (state, None) => ("started", format!("run {} is {}", run.id, state.as_str())),
    })
}

async fn fire_unrecorded(
    registry: &Registry,
    record: &ScheduleRecord,
    request: &FireRequest,
) -> Result<(Run, Option<String>)> {
    let pool = project(registry)?;
    let schedule = &record.schedule;
    // Overlap, cooldown and the hourly limit are checked by `create_run`
    // inside the transaction that stores the run (SPEC-09 U9).
    let (cooldown_ms, cooldown_from) = request
        .cooldown
        .map(|(secs, from)| ((secs as i64).saturating_mul(1000), from))
        .unwrap_or((0, 0));
    let guard = runs::FireGuard {
        max_runs_per_hour: schedule.runs_per_hour_limit(),
        cooldown_ms,
        cooldown_from,
        max_active: match schedule.overlap {
            _ if request.sibling => None,
            Overlap::Skip => Some(1),
            Overlap::Parallel => Some(i64::from(schedule.max_concurrent)),
            Overlap::Queue | Overlap::Replace => None,
        },
    };
    let (run, new) = runs::create_run_checked(
        registry,
        NewRun {
            agent_id: schedule.agent.clone(),
            prompt: request.prompt.clone(),
            trigger_kind: request.trigger_kind.clone(),
            trigger_ref: Some(request.trigger_ref.clone()),
            schedule_id: Some(schedule.id.clone()),
            idempotency_key: Some(request.key.clone()),
            correlation_id: request.correlation_id.clone(),
            priority: schedule.priority,
            concurrency_limit: Some(match schedule.overlap {
                Overlap::Parallel => i64::from(schedule.max_concurrent),
                _ => 1,
            }),
            event_depth: request.event_depth,
            guard: Some(guard),
            ..NewRun::default()
        },
    )
    .await?;
    // `replace` cancels the other active runs of the schedule only once a
    // new run exists that will run (review 09 H1). A refused fire (cooldown,
    // rate limit, kill switch, agent, runtime), one that found its run again
    // by key (a double click in one bucket, a repeated request id, a fire
    // time fired twice) or one stopped at once by the period limits cancels
    // nothing, so a schedule is never left without its running run.
    // Review 09-18: a run that waits for approval will not run until a person
    // approves it, so it replaces nothing yet; `runs::approve` replaces then.
    if schedule.overlap == Overlap::Replace
        && !request.sibling
        && new
        && !run.state.is_finished()
        && run.state != runs::RunState::WaitingForApproval
    {
        replace_earlier(pool, &schedule.id, &run.id).await?;
    }
    let skipped = if run.state == runs::RunState::Skipped {
        runs::events(pool, &run.id)
            .await?
            .last()
            .map(|event| event.message.clone())
    } else {
        None
    };
    Ok((run, skipped))
}

/// A fire of a schedule that starts `workflow` (SPEC-10 U2): the same
/// safeguards as an agent fire, counted over the schedule's workflow runs
/// and checked inside the transaction that stores the workflow run; one
/// workflow run per fire key; the prompt is its input. `replace` cancels
/// the schedule's earlier workflow runs once the new one is stored.
async fn fire_workflow(
    registry: &Registry,
    record: &ScheduleRecord,
    workflow: &str,
    request: &FireRequest,
) -> Result<crate::workflow::WorkflowRun> {
    let schedule = &record.schedule;
    let (cooldown_ms, cooldown_from) = request
        .cooldown
        .map(|(secs, from)| ((secs as i64).saturating_mul(1000), from))
        .unwrap_or((0, 0));
    let guard = runs::FireGuard {
        max_runs_per_hour: schedule.runs_per_hour_limit(),
        cooldown_ms,
        cooldown_from,
        // A workflow run does not wait in a queue: `queue` and `replace`
        // start each fire.
        max_active: match schedule.overlap {
            _ if request.sibling => None,
            Overlap::Skip => Some(1),
            Overlap::Parallel => Some(i64::from(schedule.max_concurrent)),
            Overlap::Queue | Overlap::Replace => None,
        },
    };
    let origin = crate::workflow::Origin {
        schedule_id: &schedule.id,
        trigger_kind: &request.trigger_kind,
        trigger_ref: &request.trigger_ref,
        key: &request.key,
        event_depth: request.event_depth,
        guard: &guard,
    };
    let (run, new) = crate::workflow::start_in(
        registry,
        workflow,
        &request.prompt,
        &serde_json::Map::new(),
        "scheduler",
        Some(&origin),
    )
    .await?;
    if schedule.overlap == Overlap::Replace && !request.sibling && new {
        crate::workflow::replace_earlier(registry, &schedule.id, &run.id).await?;
    }
    Ok(run)
}

/// Run a schedule now, whatever its trigger. A paused schedule can be
/// triggered. Two calls within one 2-second bucket are one run; see
/// [`trigger_with_request`] for a caller's own key.
pub async fn trigger_now(registry: &Registry, id: &str, actor: &str) -> Result<Run> {
    trigger_with_request(registry, id, actor, None).await
}

/// [`trigger_now`] with the caller's request id (SPEC-09 U9): a repeated
/// request with the same id is the first run, not a new one. Without one,
/// the request falls in a 2-second bucket, so a double click starts one run.
pub async fn trigger_with_request(
    registry: &Registry,
    id: &str,
    actor: &str,
    request_id: Option<&str>,
) -> Result<Run> {
    registry.require(crate::settings::Access::Execute)?;
    let record = get(project(registry)?, id).await?;
    if let Some(workflow) = &record.schedule.workflow {
        return Err(Error::Invalid(format!(
            "schedule {id} starts workflow {workflow}, not an agent run: trigger it with \
             trigger_fired (scheduleTrigger and `ax schedule trigger` do)"
        )));
    }
    trigger_fired(registry, id, actor, request_id)
        .await?
        .run()
        .ok_or_else(|| Error::Invalid(format!("schedule {id} started no agent run")))
}

/// [`trigger_with_request`] for a schedule of either target: the agent run
/// or the workflow run the fire started (SPEC-10 U2).
pub async fn trigger_fired(
    registry: &Registry,
    id: &str,
    actor: &str,
    request_id: Option<&str>,
) -> Result<Fired> {
    registry.require(crate::settings::Access::Execute)?;
    let pool = project(registry)?;
    let record = get(pool, id).await?;
    let now = now_ms();
    let key = match request_id {
        Some(request) => {
            if request.is_empty() || request.len() > 128 || request.chars().any(char::is_control) {
                return Err(Error::Invalid(
                    "requestId is 1 to 128 characters without control characters".into(),
                ));
            }
            format!("manual:{id}:request:{request}")
        }
        None => format!("manual:{id}:{}", now - now.rem_euclid(MANUAL_BUCKET_MS)),
    };
    let request = FireRequest::at_time(&record.schedule, now, "manual", key);
    let (fired, _) = fire_request(registry, &record, &request).await?;
    runs::audit(pool, actor, "schedule.trigger", id, fired.id()).await?;
    Ok(fired)
}

/// Manual triggers without a request id within this many milliseconds are one.
const MANUAL_BUCKET_MS: i64 = 2_000;

/// Fire every `startup` schedule once. Called when the scheduler starts.
pub async fn fire_startup(registry: &Registry) -> Result<Vec<Run>> {
    registry.require(crate::settings::Access::Execute)?;
    let pool = project(registry)?;
    ensure_schema(pool).await?;
    let rows = sqlx::query(concat!(
        "SELECT ",
        crate::schema::schedule_columns!(),
        " FROM orch_schedules WHERE enabled = 1 ORDER BY id"
    ))
    .fetch_all(pool)
    .await?;
    let mut started = Vec::new();
    // A schedule that cannot be read is left to `tick`, which pauses and names it;
    // a startup run that cannot be made stops that schedule only.
    for record in rows.iter().filter_map(|row| record(row).ok()) {
        if record.schedule.trigger != Trigger::Startup {
            continue;
        }
        match fire(registry, &record, now_ms(), "startup", false).await {
            Ok(fired) => started.extend(fired.run()),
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
    let due = sqlx::query(concat!(
        "SELECT ",
        crate::schema::schedule_columns!(),
        " FROM orch_schedules WHERE enabled = 1 AND next_run_at IS NOT NULL AND next_run_at <= ?1"
    ))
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

/// What the scheduler does with a schedule whose stored fire time `first`
/// is due at `now`.
struct DuePlan {
    /// The fire times it fires now, oldest first.
    times: Vec<i64>,
    /// How many fire times passed (more than the grace late only).
    passed: usize,
    /// The fire time it stores next.
    next: Option<i64>,
}

/// The fire times a pass at `now` fires for the due stored time `first`,
/// by the missed policy when `first` is more than the grace late (SPEC-09
/// C2), and the time it stores after them. [`tick_one`] fires it;
/// [`next_fires`] lists it, so the two cannot drift apart.
fn due_plan(schedule: &Schedule, first: i64, now: i64) -> Result<DuePlan> {
    // A once stored outside its own window (accepted before round 14) never
    // fires and is not a missed fire either: nothing is left (SPEC-09 C8).
    if matches!(schedule.trigger, Trigger::Once { .. }) && !in_window(schedule, first) {
        return Ok(DuePlan {
            times: Vec::new(),
            passed: 0,
            next: None,
        });
    }
    let late = now - first > GRACE_MS;
    // The fire times this tick answers for, oldest first.
    let mut times = vec![first];
    let mut resume_after = first;
    let mut passed_count = 0;
    if late {
        let mut passed = vec![first];
        while let Some(next) = next_time(schedule, *passed.last().unwrap_or(&first))? {
            if next > now || passed.len() > 10_000 {
                break;
            }
            passed.push(next);
        }
        passed_count = passed.len();
        resume_after = *passed.last().unwrap_or(&first);
        times = match (&schedule.trigger, schedule.missed) {
            // A `once` trigger has one fire time: missed, it fires once.
            (Trigger::Once { .. }, _) => vec![first],
            (_, Missed::Skip) => Vec::new(),
            (_, Missed::Reschedule) => {
                resume_after = now;
                Vec::new()
            }
            (_, Missed::RunOnce) => vec![resume_after],
            (_, Missed::CatchUp) => {
                let keep = schedule.catch_up_limit as usize;
                passed.split_off(passed.len().saturating_sub(keep))
            }
        };
    }
    let next = next_time(
        schedule,
        resume_after.max(if late { now - 1 } else { resume_after }),
    )?;
    Ok(DuePlan {
        times,
        passed: passed_count,
        next,
    })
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
    let plan = due_plan(schedule, first, now)?;
    if plan.times.is_empty() && plan.passed > 0 {
        let reason = format!(
            // Which cause held the fires is not known here: ax or its
            // scheduler not running, or the kill switch (review 09 round 11).
            "{} fire time(s) passed without a fire (ax or its scheduler was not running, or \
             the kill switch was on); the missed policy {} runs none of them",
            plan.passed,
            match schedule.missed {
                Missed::Skip => "skip".to_string(),
                // catchUpLimit 0 keeps none of the missed times (review 09
                // round 10).
                Missed::CatchUp => format!("catchUp with catchUpLimit {}", schedule.catch_up_limit),
                Missed::RunOnce => "runOnce".to_string(),
                Missed::Reschedule => "reschedule".to_string(),
            }
        );
        record_fire(pool, &schedule.id, now, "missed", &reason, None).await?;
    }
    let mut fired = false;
    for (n, time) in plan.times.into_iter().enumerate() {
        match fire(registry, &record, time, "schedule", n > 0).await {
            Ok(started) => {
                fired = true;
                // A workflow run is not an agent run: the tick lists agent
                // runs only.
                created.extend(started.run());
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
    let next = plan.next;
    // By CAS on the time this tick fired: a second scheduler that fired the
    // same time (and got the same run back) changes nothing (SPEC-09 U9).
    sqlx::query(
        "UPDATE orch_schedules SET next_run_at = ?1,
            last_run_at = CASE WHEN ?2 THEN ?3 ELSE last_run_at END
         WHERE id = ?4 AND next_run_at IS ?5",
    )
    .bind(next)
    .bind(fired)
    .bind(now)
    .bind(&schedule.id)
    .bind(record.next_run_at)
    .execute(pool)
    .await?;
    Ok(())
}

/// A schedule with the agent runs and the workflow runs it started, each
/// newest first and read by the schedule's id (MCP `scheduleHistory`, `ax
/// schedule history`).
pub struct History {
    pub record: ScheduleRecord,
    pub runs: Vec<Run>,
    pub workflow_runs: Vec<crate::workflow::WorkflowRun>,
}

pub async fn history(pool: &SqlitePool, id: &str, limit: i64) -> Result<History> {
    let record = get(pool, id).await?;
    let runs = runs::list_runs(pool, None, Some(id), limit).await?;
    // The workflow runs it started, read by its id (review round 8 F1).
    let workflow_runs = crate::workflow::schedule_history(pool, id, limit).await?;
    Ok(History {
        record,
        runs,
        workflow_runs,
    })
}

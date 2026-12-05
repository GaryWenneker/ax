//! Schedules in plain language (SPEC-09 U4): one description of each trigger
//! and of each overlap and missed policy, shared by the CLI text output and
//! the `description` fields `ax_orchestration` serves, so the admin and the
//! CLI say the same words.
//!
//! The cron phrase follows the admin's `describeCron`
//! (`crates/ax-admin/web-ui/src/orchestrationModel.ts`) word for word.

use crate::schedule::{Missed, NextFire, Overlap, Schedule, ScheduleRecord, Trigger};
use chrono::{Datelike, Offset, TimeZone, Utc};
use serde::Serialize;

/// The rule for clock changes (SPEC-09 C9), as every description says it.
pub const CLOCK_CHANGE_RULE: &str = "Clock changes: a time skipped by a clock change runs at \
     the first minute after it; a repeated time runs once.";

const DAYS: [&str; 8] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

fn plain(field: &str) -> bool {
    !field.is_empty() && field.bytes().all(|b| b.is_ascii_digit())
}

fn two(field: &str) -> String {
    format!("{field:0>2}")
}

/// `*/step` in the minute field: every `step` minutes only when the step
/// divides the hour; otherwise the minutes it fires at (review 09-16).
fn every_minutes(step: &str) -> String {
    let n: usize = step.parse().unwrap_or(0);
    if n == 0 || n > 59 {
        return if n == 0 {
            format!("Every {step} minutes")
        } else {
            "Every hour, on the hour".to_string()
        };
    }
    if 60 % n == 0 {
        return format!("Every {n} minutes");
    }
    let minutes: Vec<String> = (0..60).step_by(n).map(|m| m.to_string()).collect();
    let (last, rest) = minutes.split_last().expect("minute 0 is always there");
    format!("Every hour at minutes {} and {last}", rest.join(", "))
}

/// A cron expression in words, for the common shapes; anything else is its
/// five fields, so the description never says more than the expression.
pub fn cron(expression: &str) -> String {
    let parts: Vec<&str> = expression.split_whitespace().collect();
    let [minute, hour, day, month, weekday] = parts[..] else {
        return "A cron expression has five fields: minute, hour, day of month, month, day of \
                week."
            .to_string();
    };
    let every_day = day == "*" && month == "*";
    let step = minute.strip_prefix("*/").filter(|step| plain(step));
    if let Some(step) = step {
        if hour == "*" && every_day && weekday == "*" {
            return every_minutes(step);
        }
    }
    if plain(minute) && hour == "*" && every_day && weekday == "*" {
        return if minute == "0" {
            "Every hour, on the hour".to_string()
        } else {
            format!("Every hour at minute {minute}")
        };
    }
    if plain(minute) && plain(hour) {
        let at = format!("{}:{}", two(hour), two(minute));
        if every_day && weekday == "*" {
            return format!("Every day at {at}");
        }
        if every_day && weekday == "1-5" {
            return format!("Weekdays at {at}");
        }
        if every_day && plain(weekday) {
            let name = weekday
                .parse::<usize>()
                .ok()
                .and_then(|n| DAYS.get(n))
                .map(|name| name.to_string())
                .unwrap_or_else(|| format!("day {weekday}"));
            return format!("Every {name} at {at}");
        }
        if plain(day) && month == "*" && weekday == "*" {
            return format!("Day {day} of every month at {at}");
        }
    }
    format!(
        "minute {minute}, hour {hour}, day of month {day}, month {month}, day of week {weekday}"
    )
}

/// A number of seconds in words: `1 hour`, `5 minutes`, `45 seconds`.
pub fn duration(secs: u64) -> String {
    let (n, unit) = if secs > 0 && secs.is_multiple_of(3600) {
        (secs / 3600, "hour")
    } else if secs > 0 && secs.is_multiple_of(60) {
        (secs / 60, "minute")
    } else {
        (secs, "second")
    };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

/// When `schedule` fires, in one sentence without a final period.
pub fn trigger(schedule: &Schedule) -> String {
    let mut text = match &schedule.trigger {
        Trigger::Cron { expression } => format!("{} ({})", cron(expression), schedule.timezone),
        Trigger::Interval { every_secs } => match duration(*every_secs) {
            one if one.starts_with("1 ") => format!("Every {}", &one[2..]),
            many => format!("Every {many}"),
        },
        Trigger::Once { at } => format!("Once, at {}", wall_time(*at, &schedule.timezone)),
        Trigger::Startup => "When the scheduler starts".to_string(),
        Trigger::Manual => "Only when someone triggers it".to_string(),
        Trigger::Event {
            event_type,
            filter,
            debounce_secs,
            cooldown_secs,
            ..
        } => {
            let mut text = format!("When a {event_type} event is recorded");
            if !filter.is_empty() {
                let rows: Vec<String> = filter
                    .iter()
                    .map(|(key, value)| format!("{key} = {value}"))
                    .collect();
                text.push_str(&format!(" whose payload has {}", rows.join(" and ")));
            }
            if *debounce_secs > 0 {
                let wait = schedule.trigger.max_wait_secs().unwrap_or(*debounce_secs);
                text.push_str(&format!(
                    "; it waits until no such event came for {} (at most {}) and runs with the \
                     last one",
                    duration(*debounce_secs),
                    duration(wait)
                ));
            }
            if *cooldown_secs > 0 {
                text.push_str(&format!(
                    "; not within {} of its last started run",
                    duration(*cooldown_secs)
                ));
            }
            text
        }
    };
    if let Some(limit) = schedule.runs_per_hour_limit() {
        text.push_str(&format!(
            "; at most {limit} run{} per hour",
            if limit == 1 { "" } else { "s" }
        ));
    }
    if let Trigger::Event {
        max_depth,
        allow_self,
        ..
    } = &schedule.trigger
    {
        text.push_str(&format!(
            "; events {max_depth} or more hops from their first cause{} are ignored",
            match (allow_self, &schedule.workflow) {
                (true, _) => "",
                (false, None) => " and events of its own agent",
                (false, Some(_)) => " and events of the workflow's own agents",
            }
        ));
    }
    text
}

/// What happens when the previous run is still going.
pub fn overlap(schedule: &Schedule) -> String {
    let what = match schedule.overlap {
        Overlap::Skip => "skip this one".to_string(),
        Overlap::Queue => "queue this one; it starts when that run ends".to_string(),
        Overlap::Replace => "cancel it and start this one".to_string(),
        Overlap::Parallel => format!(
            "start this one too, up to {} at a time",
            schedule.max_concurrent
        ),
    };
    format!("If a run is still going: {what}.")
}

/// What happens to fire times that passed while ax was off.
pub fn missed(schedule: &Schedule) -> String {
    match &schedule.trigger {
        // A missed `once` fires once, whatever the policy (SPEC-09 C2).
        Trigger::Once { .. } => "If ax was off at its time: run once when back.".to_string(),
        Trigger::Startup => {
            "Nothing is missed while ax is off: it runs when the scheduler starts.".to_string()
        }
        Trigger::Manual => {
            "Nothing is missed while ax is off: it runs only when triggered.".to_string()
        }
        Trigger::Event { max_age_secs, .. } => format!(
            "An event older than {} when ax handles it is not acted on.",
            duration(*max_age_secs)
        ),
        Trigger::Cron { .. } | Trigger::Interval { .. } => {
            let what = match schedule.missed {
                Missed::Skip => "skip the missed times".to_string(),
                Missed::RunOnce => "run once when back".to_string(),
                // catchUpLimit 0 keeps none of them (review 09 round 11).
                Missed::CatchUp if schedule.catch_up_limit == 0 => {
                    "run none of the missed times".to_string()
                }
                Missed::CatchUp => format!(
                    "run the missed times when back, at most the last {}",
                    schedule.catch_up_limit
                ),
                Missed::Reschedule => {
                    "skip the missed times and count the next one from when ax is back".to_string()
                }
            };
            format!("If ax was off at a fire time: {what}.")
        }
    }
}

/// Whether `zone` changes its clock: its offsets in January and July differ.
fn has_clock_changes(zone: &str) -> bool {
    let Ok(zone) = crate::cron::zone(zone) else {
        return false;
    };
    let year = Utc
        .timestamp_millis_opt(crate::runs::now_ms())
        .single()
        .map_or(2026, |now| now.year());
    let offset_in = |month: u32| {
        Utc.with_ymd_and_hms(year, month, 1, 12, 0, 0)
            .single()
            .map(|at| at.with_timezone(&zone).offset().fix().local_minus_utc())
    };
    offset_in(1) != offset_in(7)
}

/// What a clock change does to this schedule, when its zone has clock changes
/// and its trigger has fire times on the clock.
pub fn clock_changes(schedule: &Schedule) -> Option<String> {
    if !has_clock_changes(&schedule.timezone) {
        return None;
    }
    match schedule.trigger {
        Trigger::Cron { .. } => Some(CLOCK_CHANGE_RULE.to_string()),
        Trigger::Interval { .. } => {
            Some("Clock changes do not move it: the interval is counted in real time.".to_string())
        }
        _ => None,
    }
}

/// A schedule in words: each part, and all of them as one text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Description {
    pub trigger: String,
    /// What a fire starts, for a schedule that starts a workflow: `It
    /// starts workflow X.` (SPEC-10 U2). `None` for an agent schedule, whose
    /// description says no more than before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    pub overlap: String,
    pub missed: String,
    pub clock_changes: Option<String>,
    /// From `startAt` and `endAt`, when either is set.
    pub window: Option<String>,
    pub text: String,
}

/// Describe `schedule`.
pub fn schedule(schedule: &Schedule) -> Description {
    let zone = &schedule.timezone;
    let window = match (schedule.start_at, schedule.end_at) {
        (None, None) => None,
        (Some(start), None) => Some(format!("It fires only from {}.", wall_time(start, zone))),
        (None, Some(end)) => Some(format!("It fires only until {}.", wall_time(end, zone))),
        (Some(start), Some(end)) => Some(format!(
            "It fires only from {} until {}.",
            wall_time(start, zone),
            wall_time(end, zone)
        )),
    };
    let mut description = Description {
        trigger: trigger(schedule),
        target: schedule
            .workflow
            .as_ref()
            .map(|workflow| format!("It starts workflow {workflow}.")),
        overlap: overlap(schedule),
        missed: missed(schedule),
        clock_changes: clock_changes(schedule),
        window,
        text: String::new(),
    };
    let mut parts = vec![format!("{}.", description.trigger)];
    parts.extend(description.target.clone());
    parts.extend([description.overlap.clone(), description.missed.clone()]);
    parts.extend(description.clock_changes.clone());
    parts.extend(description.window.clone());
    description.text = parts.join(" ");
    description
}

/// A stored schedule with its description, as `schedules` and `scheduleShow`
/// serve it: the record's fields, `description`, `nextFire` and
/// `nextFireError`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Described<'a> {
    #[serde(flatten)]
    pub record: &'a ScheduleRecord,
    pub description: Description,
    /// The planned next fire read at `now`: the first time `scheduleNext`
    /// lists ([`crate::schedule::next_fires`]), `overdue` when it passed
    /// without a fire. A stored `nextRunAt` that is more than the grace late
    /// and that the missed policy skips is not it (review 09 round 12).
    /// `None` (null) when no fire time is left: a `once` that fired, a cron
    /// or interval past its end, and an event, startup or manual trigger.
    /// For a paused schedule it is the time it would fire if resumed now:
    /// a `once` whose time passed and that never fired is that time,
    /// `overdue` (review 09 round 13). `None` too when it cannot be worked
    /// out: `nextFireError` then says why.
    pub next_fire: Option<NextFire>,
    /// Why the next fire cannot be worked out, or `None` (null) when it can:
    /// a stored schedule whose zone or expression no longer parses (it was
    /// saved before a check that refuses it now). Such a schedule is not
    /// planned, and never "finished" (review 09 round 13).
    pub next_fire_error: Option<String>,
}

impl Described<'_> {
    /// Whether it is finished: an enabled time-based schedule with no fire
    /// time left ([`finished`]), never one whose next fire cannot be worked
    /// out.
    pub fn finished(&self) -> bool {
        self.next_fire_error.is_none() && finished(self.record, self.next_fire)
    }

    /// What follows "next fire" in the text of `ax schedule list` / `show`
    /// and `scheduleShow`: the planned time in words ([`next_fire_text`]),
    /// or `cannot be worked out: <error>`.
    pub fn next_fire_line(&self) -> String {
        match &self.next_fire_error {
            Some(error) => format!("cannot be worked out: {error}"),
            None => next_fire_text(self.record, self.next_fire),
        }
    }
}

/// `record` with its description and its planned next fire read at `now`.
pub fn described(record: &ScheduleRecord, now: i64) -> Described<'_> {
    let (next_fire, next_fire_error) = match planned_next_fire(record, now) {
        Ok(next_fire) => (next_fire, None),
        Err(error) => (None, Some(error)),
    };
    Described {
        record,
        description: schedule(&record.schedule),
        next_fire,
        next_fire_error,
    }
}

/// The first time [`crate::schedule::next_fires`] lists at `now`, `None`
/// when none is left, or why it cannot be worked out: a stored schedule
/// that cannot be planned (it was saved before a check that refuses it
/// now). Listing the others goes on.
pub fn planned_next_fire(record: &ScheduleRecord, now: i64) -> Result<Option<NextFire>, String> {
    crate::schedule::next_fires(record, now, 1)
        .map(|fires| fires.into_iter().next())
        .map_err(|error| error.to_string())
}

/// The first time [`crate::schedule::next_fires`] lists at `now`, or `None`
/// when none is left or it cannot be worked out ([`planned_next_fire`]
/// tells the two apart).
pub fn next_fire(record: &ScheduleRecord, now: i64) -> Option<NextFire> {
    planned_next_fire(record, now).ok().flatten()
}

/// Whether an enabled time-based schedule (`once`, `cron`, `interval`) has
/// no fire time left: a `once` that fired, a cron or interval past its end.
/// It is "finished" in the admin and in `ax schedule list` (review 09 round
/// 12). A paused schedule, and an event, startup or manual trigger, never is.
/// `next_fire` is the planned one; a schedule whose next fire cannot be
/// worked out is not finished either ([`Described::finished`], round 13).
pub fn finished(record: &ScheduleRecord, next_fire: Option<NextFire>) -> bool {
    record.enabled
        && next_fire.is_none()
        && matches!(
            record.schedule.trigger,
            Trigger::Once { .. } | Trigger::Cron { .. } | Trigger::Interval { .. }
        )
}

/// The planned next fire in words, as `ax schedule list` / `show` and
/// `scheduleShow` print it: the time on the schedule's clock, with the
/// overdue note when it passed without a fire; "none left" for a finished
/// schedule, "none of its own" for an event, startup or manual trigger.
pub fn next_fire_text(record: &ScheduleRecord, next_fire: Option<NextFire>) -> String {
    match next_fire {
        // A paused schedule fires its overdue time when resumed, not on a
        // pass (review 09 round 14).
        Some(fire) if fire.overdue => format!(
            "{} ({})",
            wall_time(fire.at, &record.schedule.timezone),
            crate::schedule::overdue_note(record.enabled)
        ),
        Some(fire) => wall_time(fire.at, &record.schedule.timezone),
        None if matches!(
            record.schedule.trigger,
            Trigger::Once { .. } | Trigger::Cron { .. } | Trigger::Interval { .. }
        ) =>
        {
            "none left".into()
        }
        None => "none of its own".into(),
    }
}

fn zoned(ms: i64, zone: &str) -> chrono::DateTime<chrono::FixedOffset> {
    let zone = crate::cron::zone(zone).unwrap_or(chrono_tz::UTC);
    let utc = Utc.timestamp_millis_opt(ms).single().unwrap_or_default();
    utc.with_timezone(&zone).fixed_offset()
}

/// `ms` as an ISO 8601 UTC time to the second: `2026-03-29T01:00:00Z`.
pub fn utc_iso(ms: i64) -> String {
    zoned(ms, "UTC").format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// The UTC offset of `zone` at `ms`: `+02:00`. An unknown zone is UTC.
pub fn offset(ms: i64, zone: &str) -> String {
    zoned(ms, zone).format("%:z").to_string()
}

/// `ms` on the clock of `zone`, with its offset and the zone:
/// `2026-03-29 03:00 +02:00 Europe/Amsterdam`. An unknown zone is UTC.
pub fn wall_time(ms: i64, zone: &str) -> String {
    let name = if crate::cron::zone(zone).is_ok() {
        zone
    } else {
        "UTC"
    };
    format!("{} {name}", zoned(ms, zone).format("%Y-%m-%d %H:%M %:z"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn of(body: serde_json::Value) -> Schedule {
        let mut body = body;
        body["id"] = json!("s");
        body["agent"] = json!("helper");
        serde_json::from_value(body).unwrap()
    }

    /// The admin's `describeCron` cases (orchestrationModel.test.ts), word for word.
    #[test]
    fn cron_phrases_match_the_admin() {
        for (expression, words) in [
            ("*/30 * * * *", "Every 30 minutes"),
            ("*/45 * * * *", "Every hour at minutes 0 and 45"),
            ("*/7 * * * *", "Every hour at minutes 0, 7, 14, 21, 28, 35, 42, 49 and 56"),
            ("*/60 * * * *", "Every hour, on the hour"),
            ("0 * * * *", "Every hour, on the hour"),
            ("30 2 * * *", "Every day at 02:30"),
            ("0 9 * * 1-5", "Weekdays at 09:00"),
            ("0 8 * * 1", "Every Monday at 08:00"),
            ("0 6 1 * *", "Day 1 of every month at 06:00"),
            ("15 * * * *", "Every hour at minute 15"),
            ("0 12 * * 7", "Every Sunday at 12:00"),
            (
                "5 4 1,15 * *",
                "minute 5, hour 4, day of month 1,15, month *, day of week *",
            ),
            (
                "* *",
                "A cron expression has five fields: minute, hour, day of month, month, day of week.",
            ),
        ] {
            assert_eq!(cron(expression), words, "{expression}");
        }
    }

    #[test]
    fn each_trigger_kind_is_described() {
        for (body, words) in [
            (
                json!({"trigger": {"kind": "cron", "expression": "0 9 * * 1-5"}, "timezone": "Europe/Amsterdam"}),
                "Weekdays at 09:00 (Europe/Amsterdam)",
            ),
            (
                json!({"trigger": {"kind": "interval", "everySecs": 3600}}),
                "Every hour",
            ),
            (
                json!({"trigger": {"kind": "interval", "everySecs": 7200}}),
                "Every 2 hours",
            ),
            (
                json!({"trigger": {"kind": "interval", "everySecs": 1800}}),
                "Every 30 minutes",
            ),
            (
                json!({"trigger": {"kind": "interval", "everySecs": 45}}),
                "Every 45 seconds",
            ),
            (
                json!({"trigger": {"kind": "once", "at": 1_774_746_000_000_i64}, "timezone": "Europe/Amsterdam"}),
                "Once, at 2026-03-29 03:00 +02:00 Europe/Amsterdam",
            ),
            (
                json!({"trigger": {"kind": "startup"}}),
                "When the scheduler starts",
            ),
            (
                json!({"trigger": {"kind": "manual"}}),
                "Only when someone triggers it",
            ),
            (
                json!({"trigger": {"kind": "event", "eventType": "git.commit"}}),
                "When a git.commit event is recorded; at most 12 runs per hour; events 3 or \
                 more hops from their first cause and events of its own agent are ignored",
            ),
            (
                json!({"trigger": {"kind": "event", "eventType": "custom.deploy",
                    "filter": {"env": "prod", "repo.branch": "main"}, "debounceSecs": 30,
                    "cooldownSecs": 600, "maxDepth": 2, "allowSelf": true},
                    "maxRunsPerHour": 4}),
                "When a custom.deploy event is recorded whose payload has env = prod and \
                 repo.branch = main; it waits until no such event came for 30 seconds (at most \
                 5 minutes) and runs with the last one; not within 10 minutes of its last \
                 started run; at most 4 runs per hour; events 2 or more hops from their first \
                 cause are ignored",
            ),
            (
                json!({"trigger": {"kind": "cron", "expression": "0 3 * * *"}, "maxRunsPerHour": 2}),
                "Every day at 03:00 (UTC); at most 2 runs per hour",
            ),
        ] {
            assert_eq!(trigger(&of(body.clone())), words, "{body}");
        }
    }

    #[test]
    fn each_policy_is_one_sentence() {
        let cron = json!({"kind": "cron", "expression": "0 3 * * *"});
        for (overlap_policy, words) in [
            ("skip", "If a run is still going: skip this one."),
            (
                "queue",
                "If a run is still going: queue this one; it starts when that run ends.",
            ),
            (
                "replace",
                "If a run is still going: cancel it and start this one.",
            ),
            (
                "parallel",
                "If a run is still going: start this one too, up to 3 at a time.",
            ),
        ] {
            let s = of(json!({"trigger": cron, "overlap": overlap_policy, "maxConcurrent": 3}));
            assert_eq!(overlap(&s), words, "{overlap_policy}");
        }
        for (missed_policy, words) in [
            (
                "skip",
                "If ax was off at a fire time: skip the missed times.",
            ),
            (
                "runOnce",
                "If ax was off at a fire time: run once when back.",
            ),
            (
                "catchUp",
                "If ax was off at a fire time: run the missed times when back, at most the last 5.",
            ),
            (
                "reschedule",
                "If ax was off at a fire time: skip the missed times and count the next one from \
                 when ax is back.",
            ),
        ] {
            let s = of(json!({"trigger": cron, "missed": missed_policy, "catchUpLimit": 5}));
            assert_eq!(missed(&s), words, "{missed_policy}");
        }
        for (trigger_body, words) in [
            (
                json!({"kind": "once", "at": 1}),
                "If ax was off at its time: run once when back.",
            ),
            (
                json!({"kind": "startup"}),
                "Nothing is missed while ax is off: it runs when the scheduler starts.",
            ),
            (
                json!({"kind": "manual"}),
                "Nothing is missed while ax is off: it runs only when triggered.",
            ),
            (
                json!({"kind": "event", "eventType": "git.commit", "maxAgeSecs": 3600}),
                "An event older than 1 hour when ax handles it is not acted on.",
            ),
        ] {
            let s = of(json!({"trigger": trigger_body, "missed": "skip"}));
            assert_eq!(missed(&s), words, "{trigger_body}");
        }
    }

    #[test]
    fn clock_changes_are_stated_where_they_apply() {
        let rule = "Clock changes: a time skipped by a clock change runs at the first minute \
                    after it; a repeated time runs once.";
        assert_eq!(CLOCK_CHANGE_RULE, rule);
        let amsterdam = of(
            json!({"trigger": {"kind": "cron", "expression": "*/15 * * * *"},
            "timezone": "Europe/Amsterdam"}),
        );
        assert_eq!(clock_changes(&amsterdam).as_deref(), Some(rule));
        let sydney = of(
            json!({"trigger": {"kind": "cron", "expression": "0 2 * * *"},
            "timezone": "Australia/Sydney"}),
        );
        assert_eq!(clock_changes(&sydney).as_deref(), Some(rule));
        // No clock changes in UTC or in Asia/Kolkata.
        for zone in ["UTC", "Asia/Kolkata"] {
            let s = of(
                json!({"trigger": {"kind": "cron", "expression": "0 2 * * *"}, "timezone": zone}),
            );
            assert_eq!(clock_changes(&s), None, "{zone}");
        }
        let interval = of(json!({"trigger": {"kind": "interval", "everySecs": 3600},
            "timezone": "Europe/Amsterdam"}));
        assert_eq!(
            clock_changes(&interval).as_deref(),
            Some("Clock changes do not move it: the interval is counted in real time.")
        );
        let manual = of(json!({"trigger": {"kind": "manual"}, "timezone": "Europe/Amsterdam"}));
        assert_eq!(clock_changes(&manual), None);
    }

    #[test]
    fn the_whole_text_reads_as_the_spec_example() {
        let s = of(
            json!({"trigger": {"kind": "cron", "expression": "0 9 * * 1-5"},
            "timezone": "Europe/Amsterdam", "overlap": "skip", "missed": "runOnce"}),
        );
        assert_eq!(
            schedule(&s).text,
            "Weekdays at 09:00 (Europe/Amsterdam). If a run is still going: skip this one. If \
             ax was off at a fire time: run once when back. Clock changes: a time skipped by a \
             clock change runs at the first minute after it; a repeated time runs once."
        );
        let window = of(
            json!({"trigger": {"kind": "manual"}, "startAt": 1_774_746_000_000_i64,
            "timezone": "Europe/Amsterdam"}),
        );
        assert!(
            schedule(&window)
                .text
                .contains("It fires only from 2026-03-29 03:00 +02:00 Europe/Amsterdam."),
            "{}",
            schedule(&window).text
        );
    }

    #[test]
    fn times_are_written_in_utc_and_on_the_zone_clock() {
        // 2026-03-29T01:00:00Z: 03:00 CEST, just after the spring change.
        let ms = 1_774_746_000_000;
        assert_eq!(utc_iso(ms), "2026-03-29T01:00:00Z");
        assert_eq!(offset(ms, "Europe/Amsterdam"), "+02:00");
        assert_eq!(offset(ms - 1, "Europe/Amsterdam"), "+01:00");
        assert_eq!(
            wall_time(ms, "Europe/Amsterdam"),
            "2026-03-29 03:00 +02:00 Europe/Amsterdam"
        );
        assert_eq!(
            wall_time(ms, "Asia/Kolkata"),
            "2026-03-29 06:30 +05:30 Asia/Kolkata"
        );
        assert_eq!(wall_time(ms, "UTC"), "2026-03-29 01:00 +00:00 UTC");
        assert_eq!(wall_time(ms, "Mars/Olympus"), "2026-03-29 01:00 +00:00 UTC");
    }
}

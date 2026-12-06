//! SPEC-09 slice 09-C: the reads. Upcoming fire times of every enabled time
//! schedule with zone, UTC, a DST mark and the policies in words (U3,
//! scenario 5); clock changes for intervals and for the missed-run
//! enumeration of `tick` (C9, scenario 4); events filtered on the server,
//! with their outcome per schedule, the listening schedules and the known
//! types (U5, scenario 7); runs filtered by event and correlation.

use ax_orchestrator::events::{self, EventQuery, NewEvent};
use ax_orchestrator::runs::{self, RunFilter};
use ax_orchestrator::schedule::{self, Schedule, ScheduleRecord};
use ax_orchestrator::{AgentDefinition, ModuleSource, ModuleStatus, Registry, Scope};
use chrono::TimeZone;
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone)]
struct On;

impl ModuleSource for On {
    fn status(&self) -> ModuleStatus {
        ModuleStatus::on()
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    pool: SqlitePool,
    registry: Registry,
}

async fn open(path: std::path::PathBuf) -> SqlitePool {
    SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal)
                .busy_timeout(Duration::from_secs(10)),
        )
        .await
        .unwrap()
}

async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(dir.path().join("ax.db")).await;
    let global = open(dir.path().join("global.db")).await;
    let registry = Registry::new(global, Some(pool.clone()))
        .with_module(Arc::new(On))
        .with_runtime("mock");
    let definition: AgentDefinition = serde_json::from_value(json!({
        "id": "worker", "name": "worker", "vendor": "mock" }))
    .unwrap();
    registry
        .create(Scope::Project, definition, "gary")
        .await
        .unwrap();
    registry.set_enabled("worker", true).await.unwrap();
    Fixture {
        _dir: dir,
        pool,
        registry,
    }
}

fn utc(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> i64 {
    chrono::Utc
        .with_ymd_and_hms(y, mo, d, h, mi, 0)
        .unwrap()
        .timestamp_millis()
}

fn schedule_of(id: &str, body: serde_json::Value) -> Schedule {
    let mut body = body;
    body["id"] = json!(id);
    body["agent"] = json!("worker");
    serde_json::from_value(body).unwrap()
}

/// A stored schedule as the store reads it, without a database.
fn record(schedule: Schedule, enabled: bool, next_run_at: Option<i64>) -> ScheduleRecord {
    ScheduleRecord {
        schedule,
        version: 1,
        enabled,
        next_run_at,
        last_run_at: None,
        last_fire: None,
    }
}

// ---------------------------------------------------------------------------
// U3, scenario 5: upcoming fire times
// ---------------------------------------------------------------------------

#[test]
fn upcoming_lists_three_schedules_in_order_with_zone_utc_dst_mark_and_policies() {
    let nightly = record(
        schedule_of(
            "nightly",
            json!({"trigger": {"kind": "cron", "expression": "0 2 * * *"},
                "timezone": "Europe/Amsterdam", "overlap": "skip", "missed": "runOnce"}),
        ),
        true,
        None,
    );
    let every = record(
        schedule_of(
            "every-3h",
            json!({"trigger": {"kind": "interval", "everySecs": 10800},
                "timezone": "Europe/Amsterdam", "overlap": "queue", "missed": "catchUp"}),
        ),
        true,
        Some(utc(2026, 3, 29, 0, 0)),
    );
    let launch_at = utc(2026, 3, 29, 8, 0);
    let launch = record(
        schedule_of(
            "launch",
            json!({"trigger": {"kind": "once", "at": launch_at}}),
        ),
        true,
        Some(launch_at),
    );
    let paused = record(
        schedule_of(
            "paused",
            json!({"trigger": {"kind": "cron", "expression": "* * * * *"}}),
        ),
        false,
        None,
    );
    let manual = record(
        schedule_of("button", json!({"trigger": {"kind": "manual"}})),
        true,
        None,
    );
    let records = [nightly, every, launch, paused, manual];
    let from = utc(2026, 3, 28, 12, 0);
    let to = utc(2026, 3, 29, 8, 0);
    let upcoming = schedule::upcoming(&records, from, from, to, None).unwrap();
    assert!(!upcoming.capped);
    let rows: Vec<(String, &str, String, bool)> = upcoming
        .entries
        .iter()
        .map(|e| {
            (
                e.at_utc.clone(),
                e.schedule_id.as_str(),
                e.local.clone(),
                e.dst_shift,
            )
        })
        .collect();
    let want = [
        (
            "2026-03-29T00:00:00Z",
            "every-3h",
            "2026-03-29 01:00 +01:00 Europe/Amsterdam",
            false,
        ),
        // 02:00 does not exist on the spring day: 03:00, the first minute after it.
        (
            "2026-03-29T01:00:00Z",
            "nightly",
            "2026-03-29 03:00 +02:00 Europe/Amsterdam",
            true,
        ),
        (
            "2026-03-29T03:00:00Z",
            "every-3h",
            "2026-03-29 05:00 +02:00 Europe/Amsterdam",
            true,
        ),
        (
            "2026-03-29T06:00:00Z",
            "every-3h",
            "2026-03-29 08:00 +02:00 Europe/Amsterdam",
            false,
        ),
        (
            "2026-03-29T08:00:00Z",
            "launch",
            "2026-03-29 08:00 +00:00 UTC",
            false,
        ),
    ];
    let want: Vec<(String, &str, String, bool)> = want
        .iter()
        .map(|(a, b, c, d)| (a.to_string(), *b, c.to_string(), *d))
        .collect();
    assert_eq!(rows, want);
    let first = &upcoming.entries[1];
    assert_eq!(first.at, utc(2026, 3, 29, 1, 0));
    assert_eq!(first.agent, "worker");
    assert_eq!(first.timezone, "Europe/Amsterdam");
    assert_eq!(first.offset, "+02:00");
    assert_eq!(first.trigger, "Every day at 02:00 (Europe/Amsterdam)");
    assert_eq!(first.overlap, "If a run is still going: skip this one.");
    assert_eq!(
        first.missed,
        "If ax was off at a fire time: run once when back."
    );
    assert_eq!(
        upcoming.entries[0].overlap,
        "If a run is still going: queue this one; it starts when that run ends."
    );
    // Only the schedules asked for; an unknown one is named.
    let only = schedule::upcoming(&records, from, from, to, Some(&["launch".to_string()])).unwrap();
    assert_eq!(only.entries.len(), 1);
    assert_eq!(only.entries[0].schedule_id, "launch");
    let unknown = schedule::upcoming(&records, from, from, to, Some(&["ghost".to_string()]))
        .unwrap_err()
        .to_string();
    assert!(unknown.contains("ghost"), "{unknown}");
    // A window that ends before it starts, or longer than a year, is refused.
    assert!(schedule::upcoming(&records, to, to, from, None).is_err());
    assert!(schedule::upcoming(&records, from, from, from + 400 * 86_400_000, None).is_err());
}

#[test]
fn upcoming_is_capped_at_500_entries_and_says_so() {
    let start = utc(2026, 6, 1, 0, 0);
    let busy = record(
        schedule_of(
            "busy",
            json!({"trigger": {"kind": "interval", "everySecs": 60}}),
        ),
        true,
        Some(start + 60_000),
    );
    let upcoming = schedule::upcoming(&[busy], start, start, start + 7 * 86_400_000, None).unwrap();
    assert_eq!(upcoming.entries.len(), schedule::UPCOMING_CAP);
    assert_eq!(schedule::UPCOMING_CAP, 500);
    assert!(upcoming.capped);
    let times: Vec<i64> = upcoming.entries.iter().map(|e| e.at).collect();
    assert!(times.windows(2).all(|pair| pair[1] - pair[0] == 60_000));
}

// ---------------------------------------------------------------------------
// C9, scenario 4: intervals and missed runs across clock changes
// ---------------------------------------------------------------------------

#[test]
fn an_hourly_interval_keeps_a_3600_s_gap_in_utc_across_both_clock_changes() {
    for (anchor, shifted) in [
        // Spring: 01:00 CET, then 03:00 CEST.
        (
            utc(2026, 3, 28, 23, 0),
            "2026-03-29 03:00 +02:00 Europe/Amsterdam",
        ),
        // Autumn: 02:00 CEST, then 02:00 CET again.
        (
            utc(2026, 10, 24, 23, 0),
            "2026-10-25 02:00 +01:00 Europe/Amsterdam",
        ),
    ] {
        let hourly = record(
            schedule_of(
                "hourly",
                json!({"trigger": {"kind": "interval", "everySecs": 3600},
                    "timezone": "Europe/Amsterdam"}),
            ),
            true,
            Some(anchor),
        );
        let upcoming = schedule::upcoming(
            std::slice::from_ref(&hourly),
            anchor - 1,
            anchor - 1,
            anchor + 5 * 3_600_000,
            None,
        )
        .unwrap();
        let times: Vec<i64> = upcoming.entries.iter().map(|e| e.at).collect();
        assert_eq!(times.len(), 6, "{times:?}");
        assert!(
            times.windows(2).all(|pair| pair[1] - pair[0] == 3_600_000),
            "{times:?}"
        );
        let marked: Vec<&str> = upcoming
            .entries
            .iter()
            .filter(|e| e.dst_shift)
            .map(|e| e.local.as_str())
            .collect();
        assert_eq!(marked, [shifted]);
        // The scheduler's own chain says the same.
        let chain = schedule::next_times(&hourly.schedule, anchor, 5).unwrap();
        assert!(chain.windows(2).all(|pair| pair[1] - pair[0] == 3_600_000));
    }
}

/// The fire times `tick` answered for, from the runs it created.
async fn fired_times(f: &Fixture, id: &str) -> Vec<String> {
    let mut times: Vec<String> = runs::list_runs(&f.pool, None, Some(id), 100)
        .await
        .unwrap()
        .iter()
        .filter_map(|run| run.trigger_ref.as_deref()?.split_once('@'))
        .map(|(_, at)| {
            ax_orchestrator::describe::wall_time(at.parse().unwrap(), "Europe/Amsterdam")
        })
        .collect();
    times.sort();
    times
}

#[tokio::test]
async fn catch_up_across_a_clock_change_runs_each_real_fire_time_once() {
    for (id, due, now, want) in [
        // Autumn: 02:00 happens twice; the hourly cron fires its first pass only.
        (
            "autumn",
            utc(2026, 10, 24, 23, 0),
            utc(2026, 10, 25, 4, 30),
            &[
                "2026-10-25 01:00 +02:00 Europe/Amsterdam",
                "2026-10-25 02:00 +02:00 Europe/Amsterdam",
                "2026-10-25 03:00 +01:00 Europe/Amsterdam",
                "2026-10-25 04:00 +01:00 Europe/Amsterdam",
                "2026-10-25 05:00 +01:00 Europe/Amsterdam",
            ][..],
        ),
        // Spring: 02:00 does not exist; it fires at 03:00, once.
        (
            "spring",
            utc(2027, 3, 28, 0, 0),
            utc(2027, 3, 28, 3, 30),
            &[
                "2027-03-28 01:00 +01:00 Europe/Amsterdam",
                "2027-03-28 03:00 +02:00 Europe/Amsterdam",
                "2027-03-28 04:00 +02:00 Europe/Amsterdam",
                "2027-03-28 05:00 +02:00 Europe/Amsterdam",
            ][..],
        ),
    ] {
        let f = fixture().await;
        let hourly = schedule_of(
            id,
            json!({"trigger": {"kind": "cron", "expression": "0 * * * *"},
                "timezone": "Europe/Amsterdam", "overlap": "queue", "missed": "catchUp",
                "catchUpLimit": 50}),
        );
        schedule::save(&f.registry, hourly, "gary").await.unwrap();
        schedule::set_enabled(&f.registry, id, true, "gary")
            .await
            .unwrap();
        sqlx::query("UPDATE orch_schedules SET next_run_at = ?1 WHERE id = ?2")
            .bind(due)
            .bind(id)
            .execute(&f.pool)
            .await
            .unwrap();
        schedule::tick(&f.registry, now).await.unwrap();
        assert_eq!(fired_times(&f, id).await, want, "{id}");
    }
}

// ---------------------------------------------------------------------------
// U5, scenario 7: events and runs read with filters
// ---------------------------------------------------------------------------

async fn listen(f: &Fixture, id: &str, trigger: serde_json::Value, resume: bool) {
    let s = schedule_of(id, json!({"trigger": trigger, "overlap": "queue"}));
    schedule::save(&f.registry, s, "gary").await.unwrap();
    if resume {
        schedule::set_enabled(&f.registry, id, true, "gary")
            .await
            .unwrap();
    }
}

fn new_event(kind: &str, payload: serde_json::Value, cause: Option<&str>) -> NewEvent {
    NewEvent {
        r#type: kind.into(),
        source: "ax".into(),
        payload,
        dedupe_key: None,
        causation_run: cause.map(str::to_string),
    }
}

#[tokio::test]
async fn events_are_read_with_filters_outcome_summaries_and_a_detail_per_schedule() {
    let f = fixture().await;
    listen(
        &f,
        "fires",
        json!({"kind": "event", "eventType": "custom.ping"}),
        true,
    )
    .await;
    listen(
        &f,
        "debounced",
        json!({"kind": "event", "eventType": "custom.ping", "debounceSecs": 60}),
        true,
    )
    .await;
    listen(
        &f,
        "filtered",
        json!({"kind": "event", "eventType": "custom.ping", "filter": {"env": "prod"}}),
        true,
    )
    .await;
    listen(
        &f,
        "paused",
        json!({"kind": "event", "eventType": "custom.ping"}),
        false,
    )
    .await;
    listen(
        &f,
        "on-pong",
        json!({"kind": "event", "eventType": "custom.pong"}),
        true,
    )
    .await;

    let ping = events::emit(
        &f.pool,
        new_event("custom.ping", json!({"env": "dev"}), None),
    )
    .await
    .unwrap();
    let started = events::process(&f.registry).await.unwrap();
    assert_eq!(started.len(), 1, "{started:?}");
    let run = started[0].clone();
    // An event from outside, and one the run caused; neither is handled yet.
    let outside = events::emit_external(
        &f.pool,
        NewEvent {
            source: "ci".into(),
            ..new_event("custom.pong", json!({}), None)
        },
    )
    .await
    .unwrap();
    let caused = events::emit(&f.pool, new_event("custom.pong", json!({}), Some(&run.id)))
        .await
        .unwrap();

    let ids = |found: &[events::EventSummary]| -> Vec<String> {
        found.iter().map(|e| e.event.id.clone()).collect()
    };
    let one = |id: &str| vec![id.to_string()];
    let query = |q: EventQuery| {
        let pool = f.pool.clone();
        async move { events::query(&pool, &q).await.unwrap() }
    };
    let all = query(EventQuery {
        limit: 50,
        ..EventQuery::default()
    })
    .await;
    assert_eq!(all.len(), 3);
    let by_type = query(EventQuery {
        r#type: Some("custom.ping".into()),
        limit: 50,
        ..EventQuery::default()
    })
    .await;
    assert_eq!(ids(&by_type), one(&ping.id));
    for outcome in ["started", "pending"] {
        let by_outcome = query(EventQuery {
            outcome: Some(outcome.into()),
            limit: 50,
            ..EventQuery::default()
        })
        .await;
        assert_eq!(ids(&by_outcome), one(&ping.id), "{outcome}");
    }
    let by_correlation = query(EventQuery {
        correlation: Some(ping.correlation_id.clone()),
        limit: 50,
        ..EventQuery::default()
    })
    .await;
    // The run inherits the event's correlation, and the event it causes too.
    assert_eq!(ids(&by_correlation), [caused.id.clone(), ping.id.clone()]);
    let by_cause = query(EventQuery {
        from_run: Some(run.id.clone()),
        limit: 50,
        ..EventQuery::default()
    })
    .await;
    assert_eq!(ids(&by_cause), one(&caused.id));
    let limited = query(EventQuery {
        limit: 1,
        ..EventQuery::default()
    })
    .await;
    assert_eq!(limited.len(), 1);

    // Each event carries its outcomes per schedule, summed, and its label.
    let summary = all.iter().find(|e| e.event.id == ping.id).unwrap();
    assert_eq!(
        summary.outcome_counts,
        [("pending".to_string(), 1), ("started".to_string(), 1)]
            .into_iter()
            .collect()
    );
    assert_eq!(summary.outcome_summary, "2 schedules: 1 pending, 1 started");
    assert_eq!(summary.source_label, "ax");
    let waiting = all.iter().find(|e| e.event.id == outside.id).unwrap();
    assert_eq!(waiting.outcome_summary, "waiting to be handled");
    assert_eq!(waiting.source_label, "external: ci");
    assert!(waiting.event.external);

    // The detail: a row per outcome, and the listeners without one.
    let detail = events::detail(&f.pool, &ping.id).await.unwrap();
    assert_eq!(detail.event.id, ping.id);
    let rows: Vec<(&str, &str, bool)> = detail
        .rows
        .iter()
        .map(|row| (row.schedule_id.as_str(), row.outcome.as_str(), row.recorded))
        .collect();
    assert_eq!(
        rows,
        [
            ("debounced", "pending", true),
            ("filtered", "not_matched", false),
            ("fires", "started", true),
            ("paused", "paused", false),
        ]
    );
    let fired = detail
        .rows
        .iter()
        .find(|r| r.schedule_id == "fires")
        .unwrap();
    assert_eq!(fired.run_id.as_deref(), Some(run.id.as_str()));
    assert_eq!(fired.agent.as_deref(), Some("worker"));
    // 10-R11 S3: an agent schedule's row has no workflow; its run is a run.
    assert_eq!(fired.workflow, None);
    assert_eq!(fired.run_text(), Some(format!("run {}", run.id)));
    // 10-R16 S1: a reason that names the run gets no note after it.
    assert_eq!(
        fired.run_note(),
        (!fired.reason.contains(run.id.as_str())).then(|| format!("run {}", run.id))
    );
    let filtered = detail
        .rows
        .iter()
        .find(|r| r.schedule_id == "filtered")
        .unwrap();
    assert!(filtered.reason.contains("env"), "{filtered:?}");
    let pong = events::detail(&f.pool, &outside.id).await.unwrap();
    assert_eq!(pong.source_label, "external: ci");
    let pong_rows: Vec<(&str, &str)> = pong
        .rows
        .iter()
        .map(|row| (row.schedule_id.as_str(), row.outcome.as_str()))
        .collect();
    assert_eq!(pong_rows, [("on-pong", "waiting")]);
    let missing = events::detail(&f.pool, "ghost")
        .await
        .unwrap_err()
        .to_string();
    assert!(missing.contains("ghost"), "{missing}");

    // Runs by the event that started them, and by correlation.
    let by_event = runs::list_runs_where(
        &f.pool,
        &RunFilter {
            event: Some(ping.id.clone()),
            ..RunFilter::default()
        },
        20,
    )
    .await
    .unwrap();
    assert_eq!(
        by_event.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        [run.id.as_str()]
    );
    let by_correlation = runs::list_runs_where(
        &f.pool,
        &RunFilter {
            correlation: Some(ping.correlation_id.clone()),
            ..RunFilter::default()
        },
        20,
    )
    .await
    .unwrap();
    assert_eq!(by_correlation.len(), 1);
    let none = runs::list_runs_where(
        &f.pool,
        &RunFilter {
            correlation: Some("nothing".into()),
            ..RunFilter::default()
        },
        20,
    )
    .await
    .unwrap();
    assert!(none.is_empty());
}

#[test]
fn the_known_event_types_name_their_source_and_the_custom_rule() {
    let types = events::types();
    let names: Vec<&str> = types.types.iter().map(|t| t.r#type.as_str()).collect();
    assert_eq!(names, schedule::KNOWN_EVENT_TYPES);
    assert_eq!(names.len(), 8);
    for known in &types.types {
        assert!(known.description.len() > 20, "{known:?}");
        assert!(known.reserved, "{known:?}");
    }
    let commit = types
        .types
        .iter()
        .find(|t| t.r#type == "git.commit")
        .unwrap();
    assert!(commit.description.contains("commit"), "{commit:?}");
    assert!(types.custom.contains("custom."), "{}", types.custom);
    assert!(types.custom.contains("ax event emit"), "{}", types.custom);
}

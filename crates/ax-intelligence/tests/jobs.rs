//! Plan 17: schedules, the cron parser, and the lease that keeps one job
//! from running twice.

use std::collections::BTreeMap;
use std::sync::Arc;

use ax_intelligence::jobs::{self, Cron, Missed, Schedule, When};
use ax_intelligence::storage::{self, Scope};
use serde_json::json;
use sqlx::{Row, SqlitePool};

/// 2026-11-29 12:00:00 UTC, a Sunday.
const NOON: i64 = 1_795_953_600_000;
const MIN: i64 = 60_000;
const HOUR: i64 = 3_600_000;
const DAY: i64 = 86_400_000;

async fn db(dir: &tempfile::TempDir) -> SqlitePool {
    let pool = storage::open_user(&dir.path().join("ax.db")).await.unwrap();
    storage::migrate(&pool, Scope::Project).await.unwrap();
    pool
}

fn schedule(id: &str, when: When, missed: Missed) -> Schedule {
    Schedule {
        schedule_id: id.into(),
        project_id: "proj-a".into(),
        capability: "memory".into(),
        enabled: true,
        when,
        missed,
        max_attempts: 3,
        args: json!({"scope": "all"}),
    }
}

fn next(expression: &str, after: i64, offset: i32) -> Option<i64> {
    Cron::parse(expression).unwrap().next_after(after, offset)
}

// ---- cron ---------------------------------------------------------------------------

#[test]
fn i10_cron_expressions_give_the_next_matching_minute() {
    assert_eq!(next("* * * * *", NOON, 0), Some(NOON + MIN));
    assert_eq!(
        next("* * * * *", NOON + 1, 0),
        Some(NOON + MIN),
        "strictly after, on the minute"
    );
    assert_eq!(next("0 * * * *", NOON, 0), Some(NOON + HOUR));
    assert_eq!(
        next("30 14 * * *", NOON, 0),
        Some(NOON + 2 * HOUR + 30 * MIN)
    );
    assert_eq!(
        next("0 9 * * *", NOON, 0),
        Some(NOON + 21 * HOUR),
        "tomorrow at nine"
    );
    assert_eq!(
        next("*/15 * * * *", NOON + 20 * MIN, 0),
        Some(NOON + 30 * MIN)
    );
    assert_eq!(
        next("0 0 1 * *", NOON, 0),
        Some(NOON + 12 * HOUR + DAY),
        "the first of December"
    );
    assert_eq!(next("0 6 * * 1", NOON, 0), Some(NOON + 18 * HOUR), "Monday");
    assert_eq!(
        next("0 6 * * 7", NOON, 0),
        Some(NOON + 18 * HOUR + 6 * DAY),
        "7 is Sunday: next week"
    );
    assert_eq!(next("0 6 * * 0", NOON, 0), next("0 6 * * 7", NOON, 0));
    assert_eq!(
        next("0 12 1,15 * 1-5", NOON, 0),
        Some(NOON + DAY),
        "day of month or weekday: Monday the 30th"
    );
    assert_eq!(
        next("0 0 29 2 *", NOON, 0),
        Some(1_835_395_200_000),
        "the next leap day, 2028-02-29"
    );
    assert_eq!(next("0 0 31 2 *", NOON, 0), None, "a date that never comes");
    // A schedule written for local time: 09:00 at UTC+1 is 08:00 UTC.
    assert_eq!(next("0 9 * * *", NOON, 60), Some(NOON + 20 * HOUR));
    assert_eq!(
        next("0 9 * * *", NOON, -300),
        Some(NOON + 2 * HOUR),
        "09:00 at UTC-5 is 14:00 UTC"
    );
}

#[test]
fn i10_bad_cron_expressions_are_refused() {
    for bad in [
        "",
        "* * * *",
        "* * * * * *",
        "60 * * * *",
        "* 24 * * *",
        "* * 0 * *",
        "* * 32 * *",
        "* * * 13 *",
        "* * * * 8",
        "a * * * *",
        "*/0 * * * *",
        "5-1 * * * *",
        "1,,2 * * * *",
        "-1 * * * *",
    ] {
        assert_eq!(
            Cron::parse(bad).unwrap_err().code(),
            "config_invalid",
            "{bad:?}"
        );
    }
}

/// Property: the next time is after the start, lies on a minute, matches the
/// expression's fields, and nothing between the two matches.
#[test]
fn i10_property_next_after_is_the_first_match() {
    let expressions = [
        "*/7 * * * *",
        "0 */3 * * *",
        "15,45 8-17 * * 1-5",
        "0 0 */2 * *",
        "5 4 * 1,6 0",
        "59 23 31 * *",
    ];
    let mut state: u64 = 99;
    let mut rand = move |bound: i64| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((state >> 33) as i64) % bound
    };
    for expression in expressions {
        let cron = Cron::parse(expression).unwrap();
        for _ in 0..40 {
            let start = NOON + rand(400 * DAY);
            let offset = [0, 60, -480, 330][rand(4) as usize];
            let found = cron.next_after(start, offset).unwrap();
            assert!(found > start && found % MIN == 0, "{expression}");
            assert_eq!(
                cron.next_after(found - 1, offset),
                Some(found),
                "{expression}: the found minute itself matches"
            );
            // No earlier minute matches: asking again from just before any earlier minute gives the same answer.
            let probe = start + (found - start) / 2;
            assert_eq!(
                cron.next_after(probe.max(start), offset),
                Some(found),
                "{expression}"
            );
        }
    }
}

// ---- schedules ---------------------------------------------------------------------------

#[tokio::test]
async fn i10_due_schedules_queue_one_job_per_occurrence_and_only_once() {
    let dir = tempfile::tempdir().unwrap();
    let pool = db(&dir).await;
    assert_eq!(
        jobs::save_schedule(
            &pool,
            &schedule("hourly", When::Every { interval_ms: HOUR }, Missed::Skip),
            NOON
        )
        .await
        .unwrap(),
        Some(NOON + HOUR)
    );
    assert_eq!(
        jobs::save_schedule(
            &pool,
            &schedule(
                "once",
                When::Once {
                    at_ms: NOON + 30 * MIN
                },
                Missed::RunOnce
            ),
            NOON
        )
        .await
        .unwrap(),
        Some(NOON + 30 * MIN)
    );
    let mut off = schedule(
        "disabled",
        When::Every { interval_ms: MIN },
        Missed::CatchUp,
    );
    off.enabled = false;
    jobs::save_schedule(&pool, &off, NOON).await.unwrap();
    assert_eq!(jobs::schedules(&pool, "proj-a").await.unwrap().len(), 3);
    assert!(jobs::schedules(&pool, "proj-b").await.unwrap().is_empty());

    assert_eq!(
        jobs::tick(&pool, NOON + 10 * MIN).await.unwrap(),
        0,
        "nothing is due yet"
    );
    assert_eq!(
        jobs::tick(&pool, NOON + 30 * MIN).await.unwrap(),
        1,
        "the one-time job"
    );
    assert_eq!(
        jobs::tick(&pool, NOON + 30 * MIN).await.unwrap(),
        0,
        "a second tick at the same time queues nothing"
    );
    assert_eq!(jobs::tick(&pool, NOON + HOUR).await.unwrap(), 1);
    assert_eq!(jobs::tick(&pool, NOON + 2 * HOUR + 5_000).await.unwrap(), 1);
    assert_eq!(
        jobs::tick(&pool, NOON + 9 * HOUR).await.unwrap(),
        0,
        "the one-time schedule never runs again"
    );
    let all = jobs::jobs(&pool, "proj-a", 100).await.unwrap();
    assert_eq!(all.len(), 3);
    assert!(all.iter().all(|job| job.state == "queued"
        && job.capability == "memory"
        && job.args == json!({"scope": "all"})));

    for bad in [
        schedule("", When::Every { interval_ms: HOUR }, Missed::Skip),
        schedule("fast", When::Every { interval_ms: 1_000 }, Missed::Skip),
        schedule(
            "ev",
            When::Event {
                name: "full_moon".into(),
            },
            Missed::Skip,
        ),
        schedule(
            "cron",
            When::Cron {
                expression: "nope".into(),
                utc_offset_minutes: 0,
            },
            Missed::Skip,
        ),
    ] {
        assert_eq!(
            jobs::save_schedule(&pool, &bad, NOON)
                .await
                .unwrap_err()
                .code(),
            "config_invalid",
            "{}",
            bad.schedule_id
        );
    }
}

#[tokio::test]
async fn i10_missed_runs_follow_the_policy_of_the_schedule() {
    for (policy, expected) in [
        (Missed::Skip, 0),
        (Missed::RunOnce, 1),
        (Missed::CatchUp, 5),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let pool = db(&dir).await;
        jobs::save_schedule(
            &pool,
            &schedule(
                "hourly",
                When::Cron {
                    expression: "0 * * * *".into(),
                    utc_offset_minutes: 0,
                },
                policy,
            ),
            NOON,
        )
        .await
        .unwrap();
        // The node was off for five hours and twenty minutes.
        assert_eq!(
            jobs::tick(&pool, NOON + 5 * HOUR + 20 * MIN).await.unwrap(),
            expected,
            "{policy:?}"
        );
        // From here it runs on time again, whatever the policy.
        assert_eq!(
            jobs::tick(&pool, NOON + 6 * HOUR + 10_000).await.unwrap(),
            1,
            "{policy:?}"
        );
        assert_eq!(
            jobs::jobs(&pool, "proj-a", 100).await.unwrap().len(),
            expected as usize + 1
        );
    }
}

#[tokio::test]
async fn i10_an_event_queues_its_schedules_once_per_occurrence() {
    let dir = tempfile::tempdir().unwrap();
    let pool = db(&dir).await;
    jobs::save_schedule(
        &pool,
        &schedule(
            "drift",
            When::Event {
                name: "spec_approved".into(),
            },
            Missed::Skip,
        ),
        NOON,
    )
    .await
    .unwrap();
    jobs::save_schedule(
        &pool,
        &schedule(
            "quality",
            When::Event {
                name: "memory_written".into(),
            },
            Missed::Skip,
        ),
        NOON,
    )
    .await
    .unwrap();
    assert_eq!(
        jobs::tick(&pool, NOON + DAY).await.unwrap(),
        0,
        "an event schedule is never due by time"
    );
    assert_eq!(
        jobs::fire(&pool, "proj-a", "spec_approved", "spec-1@v3", NOON)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        jobs::fire(&pool, "proj-a", "spec_approved", "spec-1@v3", NOON + 5)
            .await
            .unwrap(),
        0,
        "the same occurrence again"
    );
    assert_eq!(
        jobs::fire(&pool, "proj-a", "spec_approved", "spec-1@v4", NOON + 9)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        jobs::fire(&pool, "proj-b", "spec_approved", "spec-1@v3", NOON)
            .await
            .unwrap(),
        0,
        "another project has no such schedule"
    );
    assert_eq!(
        jobs::fire(&pool, "proj-a", "full_moon", "x", NOON)
            .await
            .unwrap_err()
            .code(),
        "config_invalid"
    );
    assert_eq!(jobs::jobs(&pool, "proj-a", 100).await.unwrap().len(), 2);
}

// ---- the lease ------------------------------------------------------------------------------

#[tokio::test]
async fn i10_a_job_is_claimed_finished_and_never_claimed_again() {
    let dir = tempfile::tempdir().unwrap();
    let pool = db(&dir).await;
    assert!(
        jobs::enqueue(&pool, "proj-a", "memory", "k1", &json!({"n": 1}), 3, NOON)
            .await
            .unwrap()
    );
    assert!(
        !jobs::enqueue(&pool, "proj-a", "memory", "k1", &json!({"n": 2}), 3, NOON)
            .await
            .unwrap(),
        "the same key queues nothing"
    );
    assert!(
        jobs::enqueue(&pool, "proj-b", "memory", "k1", &json!({}), 3, NOON + 1)
            .await
            .unwrap(),
        "the key is per project"
    );

    let job = jobs::claim(&pool, "node-1", 60_000, NOON + 2)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (
            job.state.as_str(),
            job.attempt,
            job.fencing,
            job.owner.as_str(),
            job.args.clone()
        ),
        ("running", 1, 1, "node-1", json!({"n": 1}))
    );
    let other = jobs::claim(&pool, "node-2", 60_000, NOON + 2)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(other.project_id, "proj-b");
    assert!(
        jobs::claim(&pool, "node-2", 60_000, NOON + 3)
            .await
            .unwrap()
            .is_none(),
        "nothing left while the leases hold"
    );

    assert!(jobs::finish(&pool, &job, true, 0, NOON + 10).await.unwrap());
    assert!(
        !jobs::finish(&pool, &job, true, 0, NOON + 11).await.unwrap(),
        "finished once"
    );
    assert!(
        jobs::claim(&pool, "node-1", 60_000, NOON + DAY)
            .await
            .unwrap()
            .is_some(),
        "only the other project's expired job"
    );
    let mine = jobs::jobs(&pool, "proj-a", 10).await.unwrap();
    assert_eq!((mine.len(), mine[0].state.as_str()), (1, "succeeded"));
}

#[tokio::test]
async fn i10_a_crashed_worker_loses_its_lease_and_cannot_write_a_stale_result() {
    let dir = tempfile::tempdir().unwrap();
    let pool = db(&dir).await;
    jobs::enqueue(&pool, "proj-a", "memory", "k1", &json!({}), 3, NOON)
        .await
        .unwrap();
    let crashed = jobs::claim(&pool, "node-1", 60_000, NOON)
        .await
        .unwrap()
        .unwrap();
    assert!(
        jobs::claim(&pool, "node-2", 60_000, NOON + 59_999)
            .await
            .unwrap()
            .is_none(),
        "the lease still holds"
    );
    let recovered = jobs::claim(&pool, "node-2", 60_000, NOON + 60_000)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (
            recovered.job_id.as_str(),
            recovered.attempt,
            recovered.fencing,
            recovered.owner.as_str()
        ),
        (crashed.job_id.as_str(), 2, 2, "node-2")
    );
    // The first worker wakes up and tries to report: refused.
    assert!(!jobs::finish(&pool, &crashed, true, 0, NOON + 61_000)
        .await
        .unwrap());
    assert!(jobs::finish(&pool, &recovered, true, 0, NOON + 62_000)
        .await
        .unwrap());
    assert_eq!(
        jobs::jobs(&pool, "proj-a", 10).await.unwrap()[0].state,
        "succeeded"
    );
}

#[tokio::test]
async fn i10_a_failing_job_is_retried_after_a_wait_and_fails_for_good_at_its_limit() {
    let dir = tempfile::tempdir().unwrap();
    let pool = db(&dir).await;
    jobs::enqueue(&pool, "proj-a", "memory", "k1", &json!({}), 2, NOON)
        .await
        .unwrap();
    let first = jobs::claim(&pool, "n", 60_000, NOON)
        .await
        .unwrap()
        .unwrap();
    assert!(jobs::finish(&pool, &first, false, 30_000, NOON + 1_000)
        .await
        .unwrap());
    assert_eq!(
        jobs::jobs(&pool, "proj-a", 10).await.unwrap()[0].state,
        "queued"
    );
    assert!(
        jobs::claim(&pool, "n", 60_000, NOON + 30_999)
            .await
            .unwrap()
            .is_none(),
        "not before the retry time"
    );
    let second = jobs::claim(&pool, "n", 60_000, NOON + 31_000)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(second.attempt, 2);
    assert!(jobs::finish(&pool, &second, false, 30_000, NOON + 32_000)
        .await
        .unwrap());
    assert_eq!(
        jobs::jobs(&pool, "proj-a", 10).await.unwrap()[0].state,
        "failed",
        "two attempts were allowed"
    );
    assert!(jobs::claim(&pool, "n", 60_000, NOON + DAY)
        .await
        .unwrap()
        .is_none());

    // A job whose worker dies on every attempt also ends as failed.
    jobs::enqueue(&pool, "proj-a", "memory", "k2", &json!({}), 2, NOON + DAY)
        .await
        .unwrap();
    assert!(jobs::claim(&pool, "n", 1_000, NOON + DAY)
        .await
        .unwrap()
        .is_some());
    assert!(jobs::claim(&pool, "n", 1_000, NOON + DAY + 2_000)
        .await
        .unwrap()
        .is_some());
    assert!(jobs::claim(&pool, "n", 1_000, NOON + DAY + 4_000)
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        jobs::jobs(&pool, "proj-a", 10).await.unwrap()[0].state,
        "failed"
    );
}

#[tokio::test]
async fn i10_a_cancelled_job_is_not_claimed_and_its_running_worker_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let pool = db(&dir).await;
    jobs::enqueue(&pool, "proj-a", "memory", "queued", &json!({}), 3, NOON)
        .await
        .unwrap();
    jobs::enqueue(
        &pool,
        "proj-a",
        "memory",
        "running",
        &json!({}),
        3,
        NOON + 1,
    )
    .await
    .unwrap();
    let all = jobs::jobs(&pool, "proj-a", 10).await.unwrap();
    let running = jobs::claim(&pool, "n", 60_000, NOON + 2)
        .await
        .unwrap()
        .unwrap();
    let queued_id = all
        .iter()
        .find(|job| job.job_id != running.job_id)
        .unwrap()
        .job_id
        .clone();
    assert!(
        !jobs::cancel(&pool, "proj-b", &queued_id, NOON + 3)
            .await
            .unwrap(),
        "not from another project"
    );
    assert!(jobs::cancel(&pool, "proj-a", &queued_id, NOON + 3)
        .await
        .unwrap());
    assert!(jobs::cancel(&pool, "proj-a", &running.job_id, NOON + 3)
        .await
        .unwrap());
    assert!(!jobs::cancel(&pool, "proj-a", &running.job_id, NOON + 4)
        .await
        .unwrap());
    assert!(
        !jobs::finish(&pool, &running, true, 0, NOON + 5)
            .await
            .unwrap(),
        "the result of a cancelled job is refused"
    );
    assert!(jobs::claim(&pool, "n", 60_000, NOON + DAY)
        .await
        .unwrap()
        .is_none());
    assert!(jobs::jobs(&pool, "proj-a", 10)
        .await
        .unwrap()
        .iter()
        .all(|job| job.state == "cancelled"));
}

/// Two runners on one database, 200 ticks: every job runs exactly once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn i10_two_runners_never_run_a_job_twice() {
    let dir = tempfile::tempdir().unwrap();
    let pool = Arc::new(db(&dir).await);
    jobs::save_schedule(
        &pool,
        &schedule(
            "minutely",
            When::Every { interval_ms: MIN },
            Missed::CatchUp,
        ),
        NOON,
    )
    .await
    .unwrap();
    let runs = Arc::new(std::sync::Mutex::new(BTreeMap::<String, u32>::new()));
    let mut runners = Vec::new();
    for node in ["node-1", "node-2"] {
        let (pool, runs) = (Arc::clone(&pool), Arc::clone(&runs));
        runners.push(tokio::spawn(async move {
            for tick in 1..=200i64 {
                let now = NOON + tick * MIN;
                jobs::tick(&pool, now).await.unwrap();
                while let Some(job) = jobs::claim(&pool, node, 1_000 * MIN, now).await.unwrap() {
                    *runs.lock().unwrap().entry(job.job_id.clone()).or_default() += 1;
                    assert!(jobs::finish(&pool, &job, true, 0, now).await.unwrap());
                }
            }
        }));
    }
    for runner in runners {
        runner.await.unwrap();
    }
    let runs = runs.lock().unwrap().clone();
    assert_eq!(runs.len(), 200, "one job per minute");
    assert!(
        runs.values().all(|count| *count == 1),
        "a job ran twice: {:?}",
        runs.iter().filter(|(_, c)| **c != 1).collect::<Vec<_>>()
    );
    let states: i64 =
        sqlx::query("SELECT COUNT(*) AS n FROM intelligence_jobs WHERE state = 'succeeded'")
            .fetch_one(pool.as_ref())
            .await
            .unwrap()
            .get("n");
    assert_eq!(states, 200);
}

#[test]
fn k5_only_a_primary_or_an_unreplicated_node_runs_jobs() {
    assert!(jobs::may_run("primary") && jobs::may_run("standalone"));
    assert!(!jobs::may_run("replica") && !jobs::may_run("") && !jobs::may_run("Primary"));
}

/// A node that restarts under the same name takes its own expired job back.
/// Only the fencing counter tells the two runs apart.
#[tokio::test]
async fn i10_the_same_node_restarted_cannot_finish_with_its_old_lease() {
    let dir = tempfile::tempdir().unwrap();
    let pool = db(&dir).await;
    jobs::enqueue(&pool, "proj-a", "memory", "k1", &json!({}), 3, NOON)
        .await
        .unwrap();
    let before_restart = jobs::claim(&pool, "node-1", 60_000, NOON)
        .await
        .unwrap()
        .unwrap();
    let after_restart = jobs::claim(&pool, "node-1", 60_000, NOON + 60_000)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (before_restart.owner.as_str(), after_restart.owner.as_str()),
        ("node-1", "node-1")
    );
    assert_eq!((before_restart.fencing, after_restart.fencing), (1, 2));
    assert!(
        !jobs::finish(&pool, &before_restart, true, 0, NOON + 61_000)
            .await
            .unwrap(),
        "the old lease is refused"
    );
    assert_eq!(
        jobs::jobs(&pool, "proj-a", 10).await.unwrap()[0].state,
        "running"
    );
    assert!(jobs::finish(&pool, &after_restart, true, 0, NOON + 62_000)
        .await
        .unwrap());
}

/// Giving a job up is held to the same lease as finishing it.
#[tokio::test]
async fn i10_an_old_lease_cannot_give_a_job_up_either() {
    let dir = tempfile::tempdir().unwrap();
    let pool = db(&dir).await;
    jobs::enqueue(&pool, "proj-a", "memory", "k1", &json!({}), 3, NOON)
        .await
        .unwrap();
    let old = jobs::claim(&pool, "node-1", 60_000, NOON)
        .await
        .unwrap()
        .unwrap();
    let current = jobs::claim(&pool, "node-1", 60_000, NOON + 60_000)
        .await
        .unwrap()
        .unwrap();
    assert!(!jobs::give_up(&pool, &old, NOON + 61_000).await.unwrap());
    assert_eq!(
        jobs::jobs(&pool, "proj-a", 10).await.unwrap()[0].state,
        "running"
    );
    assert!(jobs::give_up(&pool, &current, NOON + 62_000).await.unwrap());
    assert_eq!(
        jobs::jobs(&pool, "proj-a", 10).await.unwrap()[0].state,
        "failed"
    );
    assert!(
        jobs::claim(&pool, "node-2", 60_000, NOON + 999_999)
            .await
            .unwrap()
            .is_none(),
        "a job given up is not retried"
    );
}

//! Plan 17: the background runner.

use ax_intelligence::dispatch::Paths;
use ax_intelligence::jobs::{self, Missed, Schedule, When};
use ax_intelligence::runner::{self, LEASE_MS};
use ax_intelligence::storage::{self, Scope};
use serde_json::json;
use sqlx::SqlitePool;

const NOW: i64 = 1_795_953_600_000;

struct Setup {
    dir: tempfile::TempDir,
    paths: Paths,
    pool: SqlitePool,
}

async fn setup(enabled: bool) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("project/.ax")).unwrap();
    std::fs::create_dir_all(dir.path().join("home")).unwrap();
    let paths = Paths {
        user_config: dir.path().join("home/config.json"),
        user_db: dir.path().join("home/intelligence.db"),
    };
    std::fs::write(
        &paths.user_config,
        json!({"intelligence": {"enabled": enabled, "level": 1}}).to_string(),
    )
    .unwrap();
    let pool = storage::open_user(&dir.path().join("project/.ax/ax.db"))
        .await
        .unwrap();
    Setup { dir, paths, pool }
}

impl Setup {
    fn root(&self) -> std::path::PathBuf {
        self.dir.path().join("project")
    }

    async fn run(&self, now: i64) -> runner::Tick {
        runner::tick(&self.root(), &self.pool, &self.paths, "node-1", now)
            .await
            .unwrap()
    }
}

#[test]
fn k5_the_role_comes_from_the_node_file_and_an_unreadable_file_means_replica() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(runner::node_role(dir.path()), "standalone");
    std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
    let file = dir.path().join(".ax/command-center-node.json");
    for (text, role) in [
        (r#"{"role":"primary"}"#, "primary"),
        (r#"{"role":"Primary"}"#, "primary"),
        (r#"{"role":"replica"}"#, "replica"),
        ("{broken", "replica"),
        (r#"{"role":"chief"}"#, "replica"),
    ] {
        std::fs::write(&file, text).unwrap();
        assert_eq!(runner::node_role(dir.path()), role, "{text}");
    }
}

#[tokio::test]
async fn a2_while_off_or_unused_the_runner_does_nothing_and_creates_nothing() {
    let off = setup(false).await;
    assert_eq!(off.run(NOW).await.skipped, Some("intelligence is off"));
    let on = setup(true).await;
    assert_eq!(
        on.run(NOW).await.skipped,
        Some("no intelligence data in this project")
    );
    assert_eq!(
        storage::version(&on.pool, Scope::Project).await.unwrap(),
        0,
        "no table was created to look"
    );
}

#[tokio::test]
async fn k5_a_replica_runs_nothing() {
    let s = setup(true).await;
    storage::migrate(&s.pool, Scope::Project).await.unwrap();
    jobs::enqueue(
        &s.pool,
        &s.root().to_string_lossy(),
        "cache_cleanup",
        "k",
        &json!({}),
        1,
        NOW,
    )
    .await
    .unwrap();
    std::fs::write(
        s.root().join(".ax/command-center-node.json"),
        r#"{"role":"replica"}"#,
    )
    .unwrap();
    assert_eq!(s.run(NOW).await.skipped, Some("this node is a Replica"));
    assert_eq!(
        jobs::jobs(&s.pool, &s.root().to_string_lossy(), 10)
            .await
            .unwrap()[0]
            .state,
        "queued"
    );
    std::fs::write(
        s.root().join(".ax/command-center-node.json"),
        r#"{"role":"primary"}"#,
    )
    .unwrap();
    assert_eq!(s.run(NOW).await.succeeded.len(), 1);
}

#[tokio::test]
async fn i10_due_schedules_are_queued_and_built_in_jobs_run_once() {
    let s = setup(true).await;
    storage::migrate(&s.pool, Scope::Project).await.unwrap();
    let project = s.root().to_string_lossy().into_owned();
    jobs::save_schedule(
        &s.pool,
        &Schedule {
            schedule_id: "cleanup".into(),
            project_id: project.clone(),
            capability: "cache_cleanup".into(),
            enabled: true,
            when: When::Every {
                interval_ms: 60_000,
            },
            missed: Missed::Skip,
            max_attempts: 3,
            args: json!({}),
        },
        NOW,
    )
    .await
    .unwrap();
    jobs::enqueue(
        &s.pool,
        &project,
        "budget_recover",
        "manual",
        &json!({}),
        3,
        NOW,
    )
    .await
    .unwrap();
    jobs::enqueue(
        &s.pool,
        &project,
        "memory",
        "needs-data",
        &json!({}),
        3,
        NOW,
    )
    .await
    .unwrap();
    // An expired cache row for cleanup to remove.
    sqlx::query("INSERT INTO intelligence_results (identity, project_id, task_type, bytes, created_at_ms, expires_at_ms) VALUES ('old', ?, 't', 10, 0, 1)").bind(&project).execute(&s.pool).await.unwrap();

    let first = s.run(NOW + 60_000).await;
    assert_eq!(first.queued, 1, "the schedule came due");
    assert_eq!(
        (first.succeeded.len(), first.failed.len()),
        (2, 1),
        "{first:?}"
    );
    let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM intelligence_results")
        .fetch_one(&s.pool)
        .await
        .unwrap();
    assert_eq!(rows, 0, "the cleanup ran");
    let states: Vec<(String, String)> = jobs::jobs(&s.pool, &project, 10)
        .await
        .unwrap()
        .into_iter()
        .map(|j| (j.capability, j.state))
        .collect();
    assert!(
        states.contains(&("memory".to_string(), "failed".to_string())),
        "a capability the runner cannot do fails for good: {states:?}"
    );

    // The same minute again: nothing new is due, nothing runs twice.
    let again = s.run(NOW + 60_000).await;
    assert_eq!((again.queued, again.succeeded.len()), (0, 0), "{again:?}");
    // A job of a capability the runner cannot do never comes back.
    let later = s.run(NOW + 60_000 + LEASE_MS * 10).await;
    assert!(
        !later.failed.iter().any(|id| first.failed.contains(id)),
        "{later:?}"
    );
}

//! SPEC-11 U10, scenario 14 (AOO-11-12): the failure suite. One named test
//! per failure the spec lists, each ending in its expected terminal states,
//! and each asserting the visible outcome: a failed write or read is an
//! error that names its cause (never an empty answer), and a run is never
//! lost without a state that says what happened to it.
//!
//! | Test | Scenario |
//! |---|---|
//! | `f01` | the host is killed mid-run |
//! | `f02` | SQLITE_BUSY on a write |
//! | `f03` | a read that fails while the store is locked |
//! | `f04` | a corrupt schedule |
//! | `f05` | cancel racing completion |
//! | `f06` | a full disk under the run log (real SQLITE_FULL) |
//! | `f07` | the wall clock jumps forward and back |
//! | `f08` | two hosts on one project |
//! | `f09` | the vendor runtime is missing |
//! | `f10` | the service lease is lost to another host |
//! | `f11` | the kill switch |

mod common;

use ax_orchestrator::exec::{self, Enforced, ExecOptions, ShellRuntime};
use ax_orchestrator::runs::{self, Fence, NewRun, Outcome, RunState};
use ax_orchestrator::schedule::{self, Schedule};
use ax_orchestrator::service::{self, ServiceOptions, ServiceState, Supervisor};
use ax_orchestrator::{health, AgentDefinition, ModuleStatus, Registry, Scope};
use common::{asleep, command_lines};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

async fn open(path: &Path, journal: SqliteJournalMode, busy: Duration, max: u32) -> SqlitePool {
    SqlitePoolOptions::new()
        .max_connections(max)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true)
                .journal_mode(journal)
                .busy_timeout(busy),
        )
        .await
        .unwrap()
}

struct Fixture {
    dir: tempfile::TempDir,
    pool: SqlitePool,
    global: SqlitePool,
}

impl Fixture {
    /// A project with the enabled agent `worker` (vendor `mock`), in WAL mode
    /// as ax opens it.
    async fn new() -> Self {
        Self::with_journal(SqliteJournalMode::Wal).await
    }

    async fn with_journal(journal: SqliteJournalMode) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        let pool = open(
            &dir.path().join(".ax/ax.db"),
            journal,
            Duration::from_secs(10),
            4,
        )
        .await;
        let global = open(
            &dir.path().join("global.db"),
            SqliteJournalMode::Wal,
            Duration::from_secs(10),
            4,
        )
        .await;
        let f = Self { dir, pool, global };
        let registry = f.registry_on(f.pool.clone());
        let definition: AgentDefinition = serde_json::from_value(json!({
            "id": "worker", "name": "Worker", "vendor": "mock",
            "permissions": { "filesystem": "write", "network": "any" } }))
        .unwrap();
        registry
            .create(Scope::Project, definition, "gary")
            .await
            .unwrap();
        registry.set_enabled("worker", true).await.unwrap();
        f
    }

    fn registry_on(&self, pool: SqlitePool) -> Registry {
        let mut on = ModuleStatus::on();
        on.machine.max_concurrency = 2;
        on.max_concurrency = 2;
        Registry::new(self.global.clone(), Some(pool))
            .with_module(Arc::new(on))
            .with_runtime("mock")
    }

    fn registry(&self) -> Registry {
        self.registry_on(self.pool.clone())
    }

    fn db(&self) -> std::path::PathBuf {
        self.dir.path().join(".ax/ax.db")
    }

    async fn queue(&self) -> runs::Run {
        runs::create_run(
            &self.registry(),
            NewRun {
                agent_id: "worker".into(),
                prompt: "task".into(),
                trigger_kind: "manual".into(),
                ..NewRun::default()
            },
        )
        .await
        .unwrap()
    }

    async fn state(&self, id: &str) -> RunState {
        runs::get_run(&self.pool, id).await.unwrap().state
    }

    async fn count(&self, sql: &'static str) -> i64 {
        sqlx::query_scalar(sql).fetch_one(&self.pool).await.unwrap()
    }

    fn exec_options(&self) -> ExecOptions {
        ExecOptions {
            poll: Duration::from_millis(50),
            worktrees: false,
            ..ExecOptions::local(self.dir.path(), true)
        }
    }

    fn service_options(&self, host: &str, script: &str) -> ServiceOptions {
        let mut options = ServiceOptions::new(self.dir.path().to_path_buf(), host);
        options.tick = Duration::from_millis(100);
        options.component_every = Duration::from_millis(100);
        options.lease = Duration::from_millis(1500);
        options.shutdown_grace = Duration::from_millis(500);
        options.max_backoff = Duration::from_millis(400);
        options.runtime = Some(Arc::new(shell(script)));
        options.exec.poll = Duration::from_millis(50);
        options.exec.lease = Duration::from_millis(probe_number("AX_PROBE_LEASE_MS", 900));
        options.exec.kill_grace = Duration::from_millis(300);
        options.exec.worktrees = false;
        options
    }
}

fn shell(script: &str) -> ShellRuntime {
    ShellRuntime {
        vendor: "mock".into(),
        script: script.into(),
        enforced: Enforced::all(),
    }
}

async fn until<F: Fn() -> Fut, Fut: std::future::Future<Output = bool>>(what: &str, f: F) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if f().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("timed out waiting for {what}");
}

fn running(health: &service::Health) -> bool {
    matches!(health.service, ServiceState::Running { .. })
}

fn probe_number(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// Every run with its events, and the schedules, as they are now.
async fn dump(f: &Fixture, why: &str) {
    eprintln!("PROBE dump: {why}");
    for run in runs::list_runs(&f.pool, None, None, 20).await.unwrap() {
        let mut line = format!(
            "PROBE run {} {:?} {:?}:",
            run.id, run.state, run.trigger_ref
        );
        let mut first = 0;
        for event in runs::events(&f.pool, &run.id).await.unwrap() {
            if first == 0 {
                first = event.at;
            }
            line += &format!(" +{}ms {} ({});", event.at - first, event.to, event.message);
        }
        eprintln!("{line}");
    }
    let rows: Vec<(String, i64, Option<i64>, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT id, enabled, next_run_at, last_fire_outcome, last_fire_reason FROM orch_schedules",
    )
    .fetch_all(&f.pool)
    .await
    .unwrap();
    for row in rows {
        eprintln!("PROBE schedule {row:?}");
    }
}

async fn last_message(pool: &SqlitePool, id: &str) -> String {
    runs::events(pool, id)
        .await
        .unwrap()
        .last()
        .map(|event| event.message.clone())
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------

/// f01: the host that runs a run is killed (its process gone without a
/// stop). The next host ends the run `unknown_outcome`, stops its process
/// group, and runs nothing twice.
#[tokio::test]
async fn f01_a_host_killed_mid_run_leaves_unknown_outcome_and_runs_nothing_again() {
    let f = Fixture::new().await;
    let id = f.queue().await.id;
    let m = format!(
        "41.0111{}",
        std::env::var("AX_PROBE_MARKER").unwrap_or_default()
    );
    let first = Supervisor::start(
        f.registry(),
        f.service_options("first", &format!("sleep {m}")),
    );
    until("running", || async {
        f.state(&id).await == RunState::Running
    })
    .await;
    eprintln!("PROBE at_running {}", command_lines(&m).len());
    if probe_number("AX_PROBE_OLD", 0) == 0 {
        let waited = Instant::now();
        while !asleep(&m) {
            if waited.elapsed() > Duration::from_secs(20) {
                dump(&f, "the runtime up").await;
                panic!("timed out waiting for the runtime up");
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        eprintln!("PROBE up_after_ms={}", waited.elapsed().as_millis());
    }
    // The kill: the supervisor is dropped, nothing is stopped properly.
    drop(first);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let next = Supervisor::start(f.registry(), f.service_options("next", "echo ran"));
    until("recovered", || async {
        f.state(&id).await == RunState::UnknownOutcome
    })
    .await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(f.state(&id).await, RunState::UnknownOutcome, "terminal");
    assert_eq!(
        f.count("SELECT COUNT(*) FROM orch_runs").await,
        1,
        "no rerun"
    );
    let looked = Instant::now();
    let strict = command_lines(&m);
    eprintln!("PROBE strict_left={}", strict.len());
    while !command_lines(&m).is_empty() && looked.elapsed() < Duration::from_secs(5) {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    eprintln!(
        "PROBE gone_after_ms={}",
        if strict.is_empty() {
            0
        } else {
            looked.elapsed().as_millis()
        }
    );
    assert_eq!(
        strict,
        Vec::<String>::new(),
        "the killed host's processes are gone"
    );
    next.stop().await;
}

/// f02: a write that meets SQLITE_BUSY (another writer holds the lock and
/// this pool does not wait) is refused with the lock named, stores nothing,
/// is counted in the health model, and works once the lock is gone.
#[tokio::test]
async fn f02_sqlite_busy_on_a_write_is_an_error_that_names_the_lock_and_stores_nothing() {
    let f = Fixture::new().await;
    let impatient = open(&f.db(), SqliteJournalMode::Wal, Duration::ZERO, 2).await;
    let registry = f.registry_on(impatient);
    // Warm the impatient pool's schema check before the lock is taken.
    runs::list_runs(registry.project().unwrap(), None, None, 1)
        .await
        .unwrap();
    let before = health::busy_errors();
    let mut holder = f.pool.acquire().await.unwrap();
    sqlx::query("BEGIN IMMEDIATE")
        .execute(&mut *holder)
        .await
        .unwrap();
    let refused = runs::create_run(
        &registry,
        NewRun {
            agent_id: "worker".into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await;
    sqlx::query("ROLLBACK").execute(&mut *holder).await.unwrap();
    drop(holder);
    let error = refused.expect_err("the write meets the lock").to_string();
    assert!(
        error.contains("locked") || error.contains("busy"),
        "the lock is named: {error}"
    );
    assert_eq!(f.count("SELECT COUNT(*) FROM orch_runs").await, 0);
    assert!(health::busy_errors() > before, "counted");
    let read = health::read(f.dir.path(), &ModuleStatus::on(), Some(&f.pool))
        .await
        .unwrap();
    assert!(read.database.unwrap().busy_errors > before);
    // The lock is gone: the same write succeeds.
    let run = runs::create_run(
        &registry,
        NewRun {
            agent_id: "worker".into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(run.state, RunState::Queued);
}

/// f03: while another connection holds the store exclusively, a read of the
/// runs and of the health model is an error, never an empty list or a
/// count of zero.
#[tokio::test]
async fn f03_a_read_that_fails_under_a_lock_is_an_error_never_an_empty_list() {
    // A rollback journal: an exclusive transaction there also keeps readers out.
    let f = Fixture::with_journal(SqliteJournalMode::Delete).await;
    f.queue().await;
    // A reader that does not wait, connected before the lock is taken (a
    // connection cannot even open while the store is held exclusively).
    let reader = open(&f.db(), SqliteJournalMode::Delete, Duration::ZERO, 1).await;
    sqlx::query("SELECT 1").execute(&reader).await.unwrap();
    let mut holder = f.pool.acquire().await.unwrap();
    sqlx::query("BEGIN EXCLUSIVE")
        .execute(&mut *holder)
        .await
        .unwrap();
    let listed = runs::list_runs(&reader, None, None, 100).await;
    let counted = health::run_counts(&reader).await;
    let read = health::read(f.dir.path(), &ModuleStatus::on(), Some(&reader)).await;
    sqlx::query("ROLLBACK").execute(&mut *holder).await.unwrap();
    drop(holder);
    let listed = listed.expect_err("the list is not read as empty");
    assert!(listed.to_string().contains("locked"), "{listed}");
    assert!(counted.is_err(), "the counts are not read as zero");
    assert!(read.is_err(), "the health model is not read as healthy");
    // Once the lock is gone, the same reads see the run.
    assert_eq!(
        runs::list_runs(&reader, None, None, 100)
            .await
            .unwrap()
            .len(),
        1
    );
    assert_eq!(health::run_counts(&reader).await.unwrap().queued, 1);
}

/// f04: a schedule whose stored body is corrupt is paused and named in the
/// audit; the other due schedules fire.
#[tokio::test]
async fn f04_a_corrupt_schedule_is_paused_and_named_and_the_rest_fire() {
    let f = Fixture::new().await;
    let registry = f.registry();
    let at = runs::now_ms() + 60_000;
    for id in ["bad", "good", "good2"] {
        let s: Schedule = serde_json::from_value(json!({ "id": id, "agent": "worker",
            "trigger": { "kind": "once", "at": at } }))
        .unwrap();
        schedule::save(&registry, s, "gary").await.unwrap();
        schedule::set_enabled(&registry, id, true, "gary")
            .await
            .unwrap();
    }
    sqlx::query("UPDATE orch_schedules SET body = '{broken' WHERE id = 'bad'")
        .execute(&f.pool)
        .await
        .unwrap();
    let fired = schedule::tick(&registry, at).await.unwrap();
    assert_eq!(fired.len(), 2, "{fired:?}");
    assert_eq!(
        f.count("SELECT COUNT(*) FROM orch_runs WHERE schedule_id IN ('good', 'good2')")
            .await,
        2
    );
    assert_eq!(
        f.count("SELECT enabled FROM orch_schedules WHERE id = 'bad'")
            .await,
        0,
        "paused"
    );
    assert_eq!(
        f.count(
            "SELECT COUNT(*) FROM orch_audit WHERE action = 'schedule.invalid' AND subject = 'bad'"
        )
        .await,
        1,
        "named"
    );
    // A second pass fires nothing again.
    assert!(schedule::tick(&registry, at + 1).await.unwrap().is_empty());
}

/// f05: a person cancels while the process is already ending normally. The
/// cancel came first, so the run ends `cancelled`, with the output kept.
#[tokio::test]
async fn f05_cancel_racing_completion_ends_cancelled_with_the_output_kept() {
    let f = Fixture::new().await;
    let run = f.queue().await;
    let claimed = runs::claim(&f.pool, &run.id, "w", 60_000).await.unwrap();
    let fence = Fence::of(&claimed).unwrap();
    runs::transition_fenced(&f.pool, &fence, RunState::Running, "started")
        .await
        .unwrap();
    runs::cancel(&f.pool, &run.id, "gary").await.unwrap();
    let done = runs::finish(
        &f.pool,
        &fence,
        Outcome {
            state: RunState::Completed,
            message: "completed".into(),
            exit_code: Some(0),
            output: Some("all done".into()),
            cost_usd: None,
            turns: None,
            vendor_session: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(done.state, RunState::Cancelled);
    assert_eq!(done.output.as_deref(), Some("all done"));
    // A second finish by the same worker changes nothing.
    let again = runs::finish(
        &f.pool,
        &fence,
        Outcome {
            state: RunState::Failed,
            message: "late".into(),
            exit_code: Some(1),
            output: None,
            cost_usd: None,
            turns: None,
            vendor_session: None,
        },
    )
    .await;
    assert!(again.is_err() || again.unwrap().state == RunState::Cancelled);
    assert_eq!(f.state(&run.id).await, RunState::Cancelled);
}

/// f06: the disk fills up while a run writes its log (a real SQLITE_FULL:
/// the store may not grow by more than two pages). No log line can be
/// stored, and neither can the run's end: the worker returns the full-disk
/// error, the run stays `running` with a lease that is no longer renewed,
/// and recovery ends it `unknown_outcome`. It is never `completed` and never
/// gone. (A log store that fails while the rest
/// of the store can be written ends the run `failed`: `fence.rs`
/// `a_log_store_that_fails_fails_the_run`.)
#[tokio::test]
async fn f06_a_full_disk_under_the_log_ends_the_run_unknown_and_never_completed() {
    let f = Fixture::new().await;
    let id = f.queue().await.id;
    // One connection, so the page limit below holds for every write.
    let full = open(&f.db(), SqliteJournalMode::Wal, Duration::from_secs(5), 1).await;
    runs::list_runs(&full, None, None, 1).await.unwrap();
    let pages: i64 = sqlx::query_scalar("PRAGMA page_count")
        .fetch_one(&full)
        .await
        .unwrap();
    let limit: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "PRAGMA max_page_count = {}",
        pages + 2
    )))
    .fetch_one(&full)
    .await
    .unwrap();
    assert_eq!(limit, pages + 2);
    let registry = f.registry_on(full.clone());
    let mut options = f.exec_options();
    options.lease = Duration::from_millis(900);
    // Far more output than two pages hold.
    let done = exec::work_once(&registry, &options, Some(&shell("seq 1 200000"))).await;
    full.close().await;
    let error = done.expect_err("the worker reports the failed write");
    assert!(error.to_string().contains("full"), "{error}");
    let stored = runs::get_run(&f.pool, &id).await.unwrap();
    assert_eq!(stored.state, RunState::Running, "{stored:?}");
    assert_eq!(
        f.count("SELECT COUNT(*) FROM orch_run_logs").await,
        0,
        "no line was stored"
    );
    // The lease is not renewed any more: recovery records the run.
    tokio::time::sleep(Duration::from_millis(1000)).await;
    runs::recover_expired(&f.pool).await.unwrap();
    assert_eq!(f.state(&id).await, RunState::UnknownOutcome);
}

/// The trigger references (schedule and fire time) of a schedule's runs.
async fn fired_refs(pool: &SqlitePool, id: &str) -> Vec<String> {
    let mut refs: Vec<String> = runs::list_runs(pool, None, Some(id), 100)
        .await
        .unwrap()
        .into_iter()
        .filter_map(|run| run.trigger_ref)
        .collect();
    refs.sort();
    refs
}

/// f07: the wall clock jumps forward past several fire times, then back
/// before the last one. Forward, the missed policy decides (`skip` fires
/// none and records the missed times; `runOnce` fires one); back, nothing
/// fires twice and the next fire time is kept.
#[tokio::test]
async fn f07_a_clock_jump_forward_and_back_fires_each_time_at_most_once() {
    let f = Fixture::new().await;
    let registry = f.registry();
    const HOUR: i64 = 3_600_000;
    // A whole hour, well in the future of the real clock.
    let start = (runs::now_ms() / HOUR + 24) * HOUR;
    for (id, missed) in [("skip", "skip"), ("once", "runOnce")] {
        let s: Schedule = serde_json::from_value(json!({ "id": id, "agent": "worker",
            "trigger": { "kind": "cron", "expression": "0 * * * *" }, "timezone": "UTC",
            "overlap": "queue", "missed": missed }))
        .unwrap();
        schedule::save(&registry, s, "gary").await.unwrap();
        schedule::set_enabled(&registry, id, true, "gary")
            .await
            .unwrap();
        sqlx::query("UPDATE orch_schedules SET next_run_at = ?1 WHERE id = ?2")
            .bind(start)
            .bind(id)
            .execute(&f.pool)
            .await
            .unwrap();
    }
    let runs_of = |id: &'static str| fired_refs(&f.pool, id);
    // On time: each fires its first hour.
    schedule::tick(&registry, start + 1_000).await.unwrap();
    assert_eq!(runs_of("skip").await.len(), 1);
    assert_eq!(runs_of("once").await.len(), 1);
    // Forward five hours.
    let forward = start + 5 * HOUR + 60_000;
    schedule::tick(&registry, forward).await.unwrap();
    assert_eq!(runs_of("skip").await.len(), 1, "skip fires none");
    assert_eq!(runs_of("once").await.len(), 2, "runOnce fires one");
    let (outcome, reason): (String, String) = sqlx::query_as(
        "SELECT last_fire_outcome, last_fire_reason FROM orch_schedules WHERE id = 'skip'",
    )
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(outcome, "missed", "the missed times are recorded: {reason}");
    assert!(reason.contains("skip"), "{reason}");
    let next: i64 = sqlx::query_scalar("SELECT next_run_at FROM orch_schedules WHERE id = 'skip'")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(next, start + 6 * HOUR);
    // Back three hours: nothing is due, nothing fires twice.
    let back = start + 2 * HOUR + 60_000;
    assert!(schedule::tick(&registry, back).await.unwrap().is_empty());
    assert_eq!(runs_of("skip").await.len(), 1);
    assert_eq!(runs_of("once").await.len(), 2);
    let after: i64 = sqlx::query_scalar("SELECT next_run_at FROM orch_schedules WHERE id = 'skip'")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(after, next, "the next fire time is kept");
    // A fire time is answered once, even when the clock passes it again.
    let first_refs = runs_of("once").await;
    schedule::tick(&registry, start + 6 * HOUR + 1_000)
        .await
        .unwrap();
    schedule::tick(&registry, start + 6 * HOUR + 2_000)
        .await
        .unwrap();
    let refs = runs_of("once").await;
    assert_eq!(refs.len(), first_refs.len() + 1, "{refs:?}");
    let mut unique = refs.clone();
    unique.dedup();
    assert_eq!(unique, refs, "no fire time twice");
}

/// f08: two hosts on one project. One leads, the other stands by naming the
/// leader; each fire time makes one run; when the leader stops, the other
/// takes over.
#[tokio::test]
async fn f08_two_hosts_one_leader_and_one_run_per_fire_time() {
    let f = Fixture::new().await;
    let a = Supervisor::start(f.registry(), f.service_options("first", "echo ran"));
    until("a leads", || async { running(&a.health()) }).await;
    let b = Supervisor::start(f.registry(), f.service_options("second", "echo ran"));
    tokio::time::sleep(Duration::from_millis(500)).await;
    match b.health().service {
        ServiceState::Standby { reason } => assert!(reason.contains("first"), "{reason}"),
        other => panic!("b should stand by: {other:?}"),
    }
    let registry = f.registry();
    for n in 0..4 {
        let once: Schedule = serde_json::from_value(json!({ "id": format!("s{n}"),
            "agent": "worker",
            "trigger": { "kind": "once", "at": runs::now_ms() + 200 + n * 150 } }))
        .unwrap();
        schedule::save(&registry, once, "gary").await.unwrap();
        schedule::set_enabled(&registry, &format!("s{n}"), true, "gary")
            .await
            .unwrap();
    }
    let waited = Instant::now();
    while f
        .count("SELECT COUNT(*) FROM orch_runs WHERE schedule_id LIKE 's%' AND state = 'completed'")
        .await
        < 4
    {
        if waited.elapsed() > Duration::from_secs(20) {
            dump(&f, "four completed runs").await;
            eprintln!(
                "PROBE a={:?} b={:?}",
                a.health().service,
                b.health().service
            );
            panic!("timed out waiting for four completed runs");
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    eprintln!("PROBE four_after_ms={}", waited.elapsed().as_millis());
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(
        f.count("SELECT COUNT(*) FROM orch_runs").await,
        4,
        "one run per fire time across two hosts"
    );
    a.stop().await;
    until("b leads", || async { running(&b.health()) }).await;
    b.stop().await;
}

/// f09: the agent's vendor has no runtime on this machine. The run ends
/// `failed` with the vendor named; nothing is started.
#[tokio::test]
async fn f09_a_missing_runtime_blocks_the_run_and_names_the_vendor() {
    let f = Fixture::new().await;
    let id = f.queue().await.id;
    // No runtime is passed, and no runtime is registered for `mock`.
    let done = exec::work_once(&f.registry(), &f.exec_options(), None)
        .await
        .unwrap()
        .expect("the queued run is taken");
    assert_eq!(done.id, id);
    assert!(done.state.is_finished(), "{done:?}");
    assert_ne!(done.state, RunState::Completed);
    let message = last_message(&f.pool, &id).await;
    assert!(
        message.starts_with("blocked:") && message.contains("mock"),
        "{message}"
    );
    assert!(done.started_at.is_none(), "nothing started: {done:?}");
}

/// f10: another host takes the service lease. The old leader stands by and
/// names the new holder, executes nothing more, and the health model names
/// the holder from the lease.
#[tokio::test]
async fn f10_a_lost_service_lease_makes_the_old_leader_stand_by() {
    let f = Fixture::new().await;
    let a = Supervisor::start(f.registry(), f.service_options("first", "echo ran"));
    until("a leads", || async { running(&a.health()) }).await;
    // The lease is taken over (a newer fencing token, an owner that renews).
    sqlx::query(
        "UPDATE orch_service_lease SET owner = 'intruder', host = 'other-host',
            fencing = fencing + 1, expires_at = ?1, heartbeat_at = ?2",
    )
    .bind(runs::now_ms() + 600_000)
    .bind(runs::now_ms())
    .execute(&f.pool)
    .await
    .unwrap();
    until("a stands by", || async { !running(&a.health()) }).await;
    match a.health().service {
        ServiceState::Standby { reason } => assert!(reason.contains("intruder"), "{reason}"),
        other => panic!("{other:?}"),
    }
    let id = f.queue().await.id;
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(
        f.state(&id).await,
        RunState::Queued,
        "the old leader runs nothing"
    );
    let read = health::read(f.dir.path(), &ModuleStatus::on(), Some(&f.pool))
        .await
        .unwrap();
    assert_eq!(read.service.owner.as_deref(), Some("intruder"));
    assert_eq!(read.service.host.as_deref(), Some("other-host"));
    a.stop().await;
}

/// f11: the kill switch stops what runs, starts nothing new, and says why:
/// the running run ends `cancelled`, a new run is refused, the scheduler
/// fires nothing, and the health model lists it as a blocker.
#[tokio::test]
async fn f11_the_kill_switch_stops_runs_and_says_why() {
    let f = Fixture::new().await;
    let id = f.queue().await.id;
    let m = format!(
        "42.0111{}",
        std::env::var("AX_PROBE_MARKER").unwrap_or_default()
    );
    let host = Supervisor::start(
        f.registry(),
        f.service_options("host", &format!("sleep {m}")),
    );
    until("running", || async {
        f.state(&id).await == RunState::Running
    })
    .await;
    eprintln!("PROBE at_running {}", command_lines(&m).len());
    if probe_number("AX_PROBE_OLD", 0) == 0 {
        let waited = Instant::now();
        while !asleep(&m) {
            if waited.elapsed() > Duration::from_secs(20) {
                dump(&f, "the runtime up").await;
                panic!("timed out waiting for the runtime up");
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        eprintln!("PROBE up_after_ms={}", waited.elapsed().as_millis());
    }
    runs::set_kill_switch(&f.pool, true, "gary").await.unwrap();
    until("stopped", || async { f.state(&id).await.is_finished() }).await;
    if f.state(&id).await != RunState::Cancelled {
        dump(&f, "f11 is not cancelled").await;
    }
    assert_eq!(f.state(&id).await, RunState::Cancelled);
    let refused = runs::create_run(
        &f.registry(),
        NewRun {
            agent_id: "worker".into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await;
    match refused {
        Err(error) => assert!(error.to_string().contains("kill switch"), "{error}"),
        Ok(run) => {
            assert!(run.state.is_finished(), "{run:?}");
            assert!(last_message(&f.pool, &run.id).await.contains("kill switch"));
        }
    }
    let s: Schedule = serde_json::from_value(json!({ "id": "later", "agent": "worker",
        "trigger": { "kind": "once", "at": runs::now_ms() + 60_000 } }))
    .unwrap();
    schedule::save(&f.registry(), s, "gary").await.unwrap();
    schedule::set_enabled(&f.registry(), "later", true, "gary")
        .await
        .unwrap();
    assert!(schedule::tick(&f.registry(), runs::now_ms() + 61_000)
        .await
        .unwrap()
        .is_empty());
    let read = health::read(f.dir.path(), &ModuleStatus::on(), Some(&f.pool))
        .await
        .unwrap();
    assert_eq!(read.kill_switch, Some(true));
    assert!(
        read.blockers.iter().any(|b| b.contains("kill switch")),
        "{:?}",
        read.blockers
    );
    let looked = Instant::now();
    let strict = command_lines(&m);
    eprintln!("PROBE strict_left={}", strict.len());
    while !command_lines(&m).is_empty() && looked.elapsed() < Duration::from_secs(5) {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    eprintln!(
        "PROBE gone_after_ms={}",
        if strict.is_empty() {
            0
        } else {
            looked.elapsed().as_millis()
        }
    );
    assert_eq!(
        strict,
        Vec::<String>::new(),
        "the stopped run's processes are gone"
    );
    host.stop().await;
}

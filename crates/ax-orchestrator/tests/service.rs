//! The orchestration service (agent-orchestration-overhaul SPEC-03): it starts
//! and stops with the module, holds one lease per project, keeps the scheduler
//! free of long runs, bounds concurrency, recovers without re-running work
//! whose outcome is unknown, stops process trees, and never leads on a Replica.
//!
//! Unix only: the runs are `sh` commands, process trees are checked with
//! `ps`, and the crash tests start real process groups. On Windows these
//! service paths are not covered by this file (SPEC-12 V5).
#![cfg(unix)]

use ax_orchestrator::exec::{ContextProvider, Enforced, ShellRuntime};
use ax_orchestrator::runs::{self, NewRun, RunState};
use ax_orchestrator::schedule::{self, Schedule};
use ax_orchestrator::service::{self, ServiceOptions, ServiceState, Supervisor};
use ax_orchestrator::{AgentDefinition, ModuleSource, ModuleStatus, Registry, Scope};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
struct Switch(Arc<std::sync::Mutex<ModuleStatus>>);

impl Switch {
    fn set(&self, status: ModuleStatus) {
        *self.0.lock().unwrap() = status;
    }
}

impl ModuleSource for Switch {
    fn status(&self) -> ModuleStatus {
        self.0.lock().unwrap().clone()
    }
}

fn on(max: u32) -> ModuleStatus {
    let mut status = ModuleStatus::on();
    status.machine.max_concurrency = max;
    status.max_concurrency = max;
    status
}

struct Fixture {
    dir: tempfile::TempDir,
    pool: SqlitePool,
    global: SqlitePool,
    switch: Switch,
}

async fn open(path: PathBuf) -> SqlitePool {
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

impl Fixture {
    async fn new(module: ModuleStatus) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let pool = open(dir.path().join("ax.db")).await;
        let global = open(dir.path().join("global.db")).await;
        let f = Self {
            dir,
            pool,
            global,
            switch: Switch(Arc::new(std::sync::Mutex::new(on(2)))),
        };
        let registry = f.registry();
        let definition: AgentDefinition = serde_json::from_value(json!({
            "id": "worker", "name": "Worker", "vendor": "mock",
            "permissions": { "filesystem": "write", "network": "any", "gitCommit": true,
                             "gitPush": true, "deploy": true }, "grants": { "git": "unenforced-accepted", "deploy": "unenforced-accepted" } }))
        .unwrap();
        registry
            .create(Scope::Project, definition, "gary")
            .await
            .unwrap();
        registry.set_enabled("worker", true).await.unwrap();
        f.switch.set(module);
        f
    }

    /// A registry as one process would open it.
    fn registry(&self) -> Registry {
        Registry::new(self.global.clone(), Some(self.pool.clone()))
            .with_module(Arc::new(self.switch.clone()))
            .with_runtime("mock")
    }

    fn options(&self, host: &str, script: &str) -> ServiceOptions {
        let mut options = ServiceOptions::new(self.dir.path().to_path_buf(), host);
        options.tick = Duration::from_millis(100);
        options.component_every = Duration::from_millis(100);
        options.lease = Duration::from_millis(1500);
        options.shutdown_grace = Duration::from_millis(500);
        options.max_backoff = Duration::from_millis(400);
        options.runtime = Some(Arc::new(ShellRuntime {
            vendor: "mock".into(),
            script: script.into(),
            enforced: Enforced::default(),
        }));
        options.exec.poll = Duration::from_millis(50);
        options.exec.lease = Duration::from_millis(900);
        options.exec.kill_grace = Duration::from_millis(300);
        options.exec.worktrees = false;
        options
    }

    async fn queue(&self, n: usize) -> Vec<String> {
        let registry = self.registry();
        let mut ids = Vec::new();
        for _ in 0..n {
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
            ids.push(run.id);
        }
        ids
    }

    async fn state(&self, id: &str) -> RunState {
        runs::get_run(&self.pool, id).await.unwrap().state
    }

    async fn count(&self, sql: &'static str) -> i64 {
        sqlx::query_scalar(sql).fetch_one(&self.pool).await.unwrap()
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

/// A live (not defunct) process with this marker in its command line exists.
/// `pgrep -f` also matches an unreaped leader the test itself started, so
/// `ps` is read and zombies are skipped.
fn alive(marker: &str) -> bool {
    let out = std::process::Command::new("ps")
        .args(["-eo", "stat=,args="])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).lines().any(|line| {
        let line = line.trim_start();
        !line.starts_with('Z') && line.contains(marker)
    })
}

// ---------------------------------------------------------------------------

#[tokio::test]
async fn l1_the_service_starts_when_switched_on_and_stops_when_switched_off() {
    let f = Fixture::new(ModuleStatus::off("off for the test")).await;
    let supervisor = Supervisor::start(f.registry(), f.options("test", "echo ran"));
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(matches!(
        supervisor.health().service,
        ServiceState::Stopped { .. }
    ));
    assert!(service::lease_holder(&f.pool).await.unwrap().is_none());
    // Switched on: running within a few ticks, with the lease.
    f.switch.set(on(2));
    until("running", || async { running(&supervisor.health()) }).await;
    let holder = service::lease_holder(&f.pool).await.unwrap().unwrap();
    assert!(holder.live);
    assert_eq!(holder.owner, supervisor.health().owner);
    // Work queued now is done without anyone calling a command.
    let ids = f.queue(1).await;
    until("completed", || async {
        f.state(&ids[0]).await == RunState::Completed
    })
    .await;
    // Switched off: stopped, the lease is given up at once.
    f.switch.set(ModuleStatus::off("off for the test"));
    until("stopped", || async {
        matches!(supervisor.health().service, ServiceState::Stopped { .. })
    })
    .await;
    until("lease released", || async {
        !service::lease_holder(&f.pool).await.unwrap().unwrap().live
    })
    .await;
    supervisor.stop().await;
}

#[tokio::test]
async fn l2_without_automatic_start_nothing_runs_by_itself() {
    let mut manual = on(2);
    manual.machine.auto_start = false;
    let f = Fixture::new(manual).await;
    let ids = f.queue(1).await;
    let supervisor = Supervisor::start(f.registry(), f.options("test", "echo ran"));
    tokio::time::sleep(Duration::from_millis(600)).await;
    match supervisor.health().service {
        ServiceState::Stopped { reason } => assert!(reason.contains("autoStart"), "{reason}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(f.state(&ids[0]).await, RunState::Queued);
    supervisor.stop().await;
}

#[tokio::test]
async fn l3_a_long_run_does_not_delay_the_scheduler() {
    let f = Fixture::new(on(2)).await;
    // One slot busy for 30 s.
    let long = f.queue(1).await;
    let supervisor = Supervisor::start(f.registry(), f.options("test", "sleep 30"));
    until("the long run runs", || async {
        f.state(&long[0]).await == RunState::Running
    })
    .await;
    // A schedule due in a moment fires and its run starts in the other slot.
    let at = runs::now_ms() + 300;
    let once: Schedule = serde_json::from_value(json!({ "id": "soon", "agent": "worker",
        "trigger": { "kind": "once", "at": at } }))
    .unwrap();
    let registry = f.registry();
    schedule::save(&registry, once, "gary").await.unwrap();
    schedule::set_enabled(&registry, "soon", true, "gary")
        .await
        .unwrap();
    let started = Instant::now();
    until("the scheduled run", || async {
        f.count("SELECT COUNT(*) FROM orch_runs WHERE schedule_id = 'soon'")
            .await
            == 1
    })
    .await;
    let fired_after = started.elapsed();
    assert!(
        fired_after < Duration::from_secs(3),
        "fired after {fired_after:?}"
    );
    until("both run", || async {
        f.count("SELECT COUNT(*) FROM orch_runs WHERE state = 'running'")
            .await
            == 2
    })
    .await;
    // The scheduler kept ticking the whole time.
    let scheduler = supervisor.health().components["scheduler"].clone();
    assert!(
        scheduler.runs >= 3 && scheduler.consecutive_failures == 0,
        "{scheduler:?}"
    );
    supervisor.stop().await;
}

#[tokio::test]
async fn l4_concurrency_is_bounded_and_the_queue_waits() {
    let f = Fixture::new(on(2)).await;
    let ids = f.queue(5).await;
    let supervisor = Supervisor::start(f.registry(), f.options("test", "sleep 0.4"));
    let mut most = 0;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let active = runs::active_count(&f.pool).await.unwrap();
        most = most.max(active);
        let done = f
            .count("SELECT COUNT(*) FROM orch_runs WHERE state = 'completed'")
            .await;
        if done == 5 || Instant::now() > deadline {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(most, 2, "never more than the maximum, and it was reached");
    for id in &ids {
        assert_eq!(f.state(id).await, RunState::Completed);
    }
    supervisor.stop().await;
}

#[tokio::test]
async fn l5_two_processes_one_service_and_a_takeover() {
    let f = Fixture::new(on(2)).await;
    let a = Supervisor::start(f.registry(), f.options("first", "echo ran"));
    until("a leads", || async { running(&a.health()) }).await;
    let b = Supervisor::start(f.registry(), f.options("second", "echo ran"));
    tokio::time::sleep(Duration::from_millis(500)).await;
    match b.health().service {
        ServiceState::Standby { reason } => assert!(reason.contains("first"), "{reason}"),
        other => panic!("b should stand by: {other:?}"),
    }
    // Five fire times while both processes are up: each makes exactly one run.
    let registry = f.registry();
    for n in 0..5 {
        let once: Schedule =
            serde_json::from_value(json!({ "id": format!("s{n}"), "agent": "worker",
            "trigger": { "kind": "once", "at": runs::now_ms() + 200 + n * 150 } }))
            .unwrap();
        schedule::save(&registry, once, "gary").await.unwrap();
        schedule::set_enabled(&registry, &format!("s{n}"), true, "gary")
            .await
            .unwrap();
    }
    until("five runs", || async {
        f.count("SELECT COUNT(*) FROM orch_runs WHERE schedule_id LIKE 's%'")
            .await
            >= 5
    })
    .await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(
        f.count("SELECT COUNT(*) FROM orch_runs WHERE schedule_id LIKE 's%'")
            .await,
        5,
        "one run per fire time across two processes"
    );
    // The leader stops; the other takes over without waiting for expiry.
    a.stop().await;
    until("b leads", || async { running(&b.health()) }).await;
    b.stop().await;
}

#[tokio::test]
async fn l6_a_crashed_process_leaves_unknown_outcome_and_nothing_runs_again() {
    let f = Fixture::new(on(2)).await;
    let ids = f.queue(1).await;
    let a = Supervisor::start(f.registry(), f.options("crashing", "sleep 31.111"));
    until("running", || async {
        f.state(&ids[0]).await == RunState::Running
    })
    .await;
    // A crash: the process is gone without stopping anything properly.
    drop(a);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let b = Supervisor::start(f.registry(), f.options("after", "echo ran"));
    until("recovered", || async {
        f.state(&ids[0]).await == RunState::UnknownOutcome
    })
    .await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(
        f.state(&ids[0]).await,
        RunState::UnknownOutcome,
        "not run again"
    );
    assert_eq!(
        f.count("SELECT COUNT(*) FROM orch_runs").await,
        1,
        "no new run"
    );
    assert!(
        !alive("sleep 31.111"),
        "the crashed run's process was stopped with its task"
    );
    b.stop().await;
}

// The process tree is read with `ps`, a Unix tool.
#[cfg(unix)]
#[tokio::test]
async fn l7_a_graceful_stop_waits_then_cancels_and_stops_the_tree() {
    let f = Fixture::new(on(2)).await;
    let ids = f.queue(1).await;
    // The agent ignores SIGTERM and starts a grandchild.
    let script = "trap '' TERM; sleep 32.222 & sleep 32.222; wait";
    let supervisor = Supervisor::start(f.registry(), f.options("graceful", script));
    until("running", || async {
        f.state(&ids[0]).await == RunState::Running
    })
    .await;
    until("tree up", || async { alive("sleep 32.222") }).await;
    let started = Instant::now();
    supervisor.stop().await;
    let took = started.elapsed();
    // The 500 ms grace, then SIGTERM with its 300 ms grace, then SIGKILL.
    assert!(
        took >= Duration::from_millis(800),
        "the grace periods were waited: {took:?}"
    );
    assert!(took < Duration::from_secs(10), "{took:?}");
    assert_eq!(f.state(&ids[0]).await, RunState::Cancelled);
    assert!(!alive("sleep 32.222"), "child and grandchild are gone");
    assert!(!service::lease_holder(&f.pool).await.unwrap().unwrap().live);
}

#[tokio::test]
async fn l8_switching_off_stops_running_work_and_cancels_the_queue() {
    let f = Fixture::new(on(1)).await;
    let ids = f.queue(3).await;
    let supervisor = Supervisor::start(f.registry(), f.options("test", "sleep 33.333"));
    until("one runs", || async {
        f.state(&ids[0]).await == RunState::Running
    })
    .await;
    f.switch.set(ModuleStatus::off("off for the test"));
    until("all ended", || async {
        f.count("SELECT COUNT(*) FROM orch_runs WHERE state = 'cancelled'")
            .await
            == 3
    })
    .await;
    assert!(!alive("sleep 33.333"));
    assert_eq!(
        f.count("SELECT COUNT(*) FROM orch_runs").await,
        3,
        "nothing deleted"
    );
    supervisor.stop().await;
}

#[tokio::test]
async fn l9_a_replica_never_leads_and_an_unreadable_role_fails_closed() {
    let f = Fixture::new(on(2)).await;
    sqlx::query(
        "CREATE TABLE local_replication_status (singleton INTEGER PRIMARY KEY, node_id TEXT,
         role TEXT, primary_url TEXT, last_sync_at INTEGER, sync_state TEXT)",
    )
    .execute(&f.global)
    .await
    .unwrap();
    sqlx::query("INSERT INTO local_replication_status (singleton, role) VALUES (1, 'replica')")
        .execute(&f.global)
        .await
        .unwrap();
    let ids = f.queue(1).await;
    let replica = Supervisor::start(f.registry(), f.options("replica", "echo ran"));
    tokio::time::sleep(Duration::from_millis(600)).await;
    match replica.health().service {
        ServiceState::Standby { reason } => assert!(reason.contains("Replica"), "{reason}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(f.state(&ids[0]).await, RunState::Queued);
    assert!(service::lease_holder(&f.pool).await.unwrap().is_none());
    replica.stop().await;
    // A role that cannot be read is not "standalone".
    sqlx::query("DROP TABLE local_replication_status")
        .execute(&f.global)
        .await
        .unwrap();
    sqlx::query("CREATE TABLE local_replication_status (singleton INTEGER PRIMARY KEY)")
        .execute(&f.global)
        .await
        .unwrap();
    let unsure = Supervisor::start(f.registry(), f.options("unsure", "echo ran"));
    tokio::time::sleep(Duration::from_millis(600)).await;
    match unsure.health().service {
        ServiceState::Standby { reason } => assert!(reason.contains("cannot be read"), "{reason}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(f.state(&ids[0]).await, RunState::Queued);
    unsure.stop().await;
}

#[tokio::test]
async fn l10_a_broken_schedule_is_paused_and_the_rest_keeps_firing() {
    let f = Fixture::new(on(2)).await;
    let registry = f.registry();
    for id in ["bad", "good", "good2"] {
        let s: Schedule = serde_json::from_value(json!({ "id": id, "agent": "worker",
            "trigger": { "kind": "once", "at": runs::now_ms() + 200 } }))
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
    let supervisor = Supervisor::start(f.registry(), f.options("test", "echo ran"));
    until("both good ones fire", || async {
        f.count("SELECT COUNT(*) FROM orch_runs WHERE schedule_id IN ('good', 'good2')")
            .await
            == 2
    })
    .await;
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
        1
    );
    assert!(running(&supervisor.health()));
    supervisor.stop().await;
}

/// Context that takes longer than the run lease.
struct Slow(Duration);

impl ContextProvider for Slow {
    fn context<'a>(
        &'a self,
        _agent: &'a ax_orchestrator::ResolvedAgent,
        _prompt: &'a str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<Option<ax_orchestrator::exec::BuiltContext>, String>,
                > + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            tokio::time::sleep(self.0).await;
            Ok(Some(String::from("context").into()))
        })
    }
}

#[tokio::test]
async fn l11_a_slow_preparation_keeps_its_lease() {
    let f = Fixture::new(on(2)).await;
    let ids = f.queue(1).await;
    let mut options = f.options("test", "echo ran");
    // 3 × the run lease (900 ms) spent preparing.
    options.context = Some(Arc::new(Slow(Duration::from_millis(2700))));
    let supervisor = Supervisor::start(f.registry(), options);
    until("completed", || async {
        f.state(&ids[0]).await == RunState::Completed
    })
    .await;
    let history: Vec<String> = runs::events(&f.pool, &ids[0])
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.to)
        .collect();
    assert!(!history.contains(&"interrupted".to_string()), "{history:?}");
    supervisor.stop().await;
}

#[tokio::test]
async fn l12_a_database_held_by_another_writer_slows_the_service_but_does_not_stop_it() {
    let f = Fixture::new(on(2)).await;
    let ids = f.queue(1).await;
    // As in production, the run lease (here 5 s; 30 s by default) outlasts the
    // lock. A lock held longer than the lease fences the run out as
    // unknown_outcome, which is the safe result.
    let mut options = f.options("test", "sleep 1");
    options.exec.lease = Duration::from_secs(5);
    options.lease = Duration::from_secs(5);
    let supervisor = Supervisor::start(f.registry(), options);
    until("running", || async {
        f.state(&ids[0]).await == RunState::Running
    })
    .await;
    // Another writer (the indexer, say) holds the write lock for 2 s.
    let mut other = f.pool.acquire().await.unwrap();
    sqlx::query("BEGIN IMMEDIATE")
        .execute(&mut *other)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_secs(2)).await;
    sqlx::query("COMMIT").execute(&mut *other).await.unwrap();
    drop(other);
    until("completed", || async {
        f.state(&ids[0]).await == RunState::Completed
    })
    .await;
    until("still running", || async { running(&supervisor.health()) }).await;
    supervisor.stop().await;
}

/// AOO-03-14 (SPEC-12 V2): a panic of the supervisor task itself, not of a
/// component step, restarts the service loop. Without that the lease is no
/// longer renewed while this process's components and workers go on, so a
/// second process takes the lease and two processes lead at once.
#[tokio::test]
async fn l14_a_panic_of_the_supervisor_task_restarts_the_service_loop() {
    use std::sync::atomic::{AtomicU32, Ordering};
    let f = Fixture::new(on(2)).await;
    let armed = Arc::new(AtomicU32::new(0));
    let mut options = f.options("first", "echo ran");
    let fault = armed.clone();
    options.supervisor_fault = Some(Arc::new(move || {
        // Each arm makes exactly one pass of the loop panic.
        // A compare-exchange loop: `fetch_update` is deprecated on newer
        // toolchains (renamed `try_update`), which the CI clippy denies.
        let mut n = fault.load(Ordering::SeqCst);
        while n > 0 {
            match fault.compare_exchange(n, n - 1, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => panic!("injected supervisor panic"),
                Err(now) => n = now,
            }
        }
    }));
    let lease = options.lease;
    let a = Supervisor::start(f.registry(), options);
    until("a leads", || async { running(&a.health()) }).await;
    let owner = a.health().owner;
    let b = Supervisor::start(f.registry(), f.options("second", "echo ran"));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(matches!(b.health().service, ServiceState::Standby { .. }));

    // Two panics in a row: the loop comes back after each.
    armed.store(2, Ordering::SeqCst);
    until("the injected panics happened", || async {
        armed.load(Ordering::SeqCst) == 0
    })
    .await;
    let panicked_at = runs::now_ms();
    // Longer than the lease: without a restart it would have run out.
    tokio::time::sleep(lease * 2).await;
    let holder = service::lease_holder(&f.pool).await.unwrap().unwrap();
    assert_eq!(
        holder.owner, owner,
        "the lease stays with the first process"
    );
    assert!(holder.live, "the lease is still renewed after the panic");
    assert!(
        holder.heartbeat_at > panicked_at,
        "renewed after the panic: {} <= {panicked_at}",
        holder.heartbeat_at
    );
    assert!(
        matches!(b.health().service, ServiceState::Standby { .. }),
        "the second process never leads: {:?}",
        b.health().service
    );
    let supervisor = a
        .health()
        .components
        .get("supervisor")
        .cloned()
        .unwrap_or_default();
    assert!(
        supervisor.restarts >= 2,
        "the restarts are counted in the health report: {supervisor:?}"
    );
    assert!(running(&a.health()), "{:?}", a.health().service);
    // Runs are still claimed and finished by the restarted loop.
    let ids = f.queue(1).await;
    until("completed after the restart", || async {
        f.state(&ids[0]).await == RunState::Completed
    })
    .await;
    // A stop still drains and releases the lease; the other process takes over.
    a.stop().await;
    until("b leads", || async { running(&b.health()) }).await;
    b.stop().await;
}

#[test]
fn l13_the_backoff_doubles_and_is_bounded() {
    let every = Duration::from_millis(100);
    let max = Duration::from_secs(60);
    assert_eq!(service::backoff(every, 0, max), every);
    assert_eq!(service::backoff(every, 1, max), Duration::from_millis(200));
    assert_eq!(service::backoff(every, 3, max), Duration::from_millis(800));
    assert_eq!(service::backoff(every, 30, max), max);
}

// ---------------------------------------------------------------------------
// Review round 1 of phase 03 (EVIDENCE-03)
// ---------------------------------------------------------------------------

/// The shell that leads a leaked group. macOS hides the environment of its
/// own (platform) binaries from other processes, so a group of only
/// `/bin/sh` and `sleep` could never be confirmed as the run's own. A real
/// run is led by the vendor CLI, which is not such a binary; an ad-hoc signed
/// copy of bash stands in for it here.
#[cfg(unix)]
fn group_shell() -> PathBuf {
    if !cfg!(target_os = "macos") {
        return PathBuf::from("sh");
    }
    static SHELL: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    SHELL
        .get_or_init(|| {
            let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
                .join(format!("leaked-group-shell-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let shell = dir.join("bash");
            std::fs::copy("/bin/bash", &shell).unwrap();
            let signed = std::process::Command::new("codesign")
                .args(["--force", "-s", "-"])
                .arg(&shell)
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap();
            assert!(signed.success(), "ad-hoc signing the test shell");
            shell
        })
        .clone()
}

/// Start a real process group that outlives its starter, as an agent does
/// when the ax process that ran it crashes.
#[cfg(unix)]
fn leaked_group(marker: &str, run_id: &str) -> u32 {
    use std::os::unix::process::CommandExt;
    let child = std::process::Command::new(group_shell())
        .args(["-c", &format!("sleep {marker} & sleep {marker}; wait")])
        .env("AX_RUN_ID", run_id)
        .process_group(0)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let pid = child.id();
    // Reap the leader when it ends, as init would after the real parent died.
    std::thread::spawn(move || {
        let mut child = child;
        let _ = child.wait();
    });
    pid
}

/// A run that a crashed process held: running, its lease about to expire.
async fn held_run(f: &Fixture) -> String {
    let ids = f.queue(1).await;
    let claimed = runs::claim(&f.pool, &ids[0], "crashed-process", 200)
        .await
        .unwrap();
    runs::transition_fenced(
        &f.pool,
        &runs::Fence::of(&claimed).unwrap(),
        RunState::Running,
        "started",
    )
    .await
    .unwrap();
    ids[0].clone()
}

// Process groups are a Unix concept.
#[cfg(unix)]
#[tokio::test]
async fn r1_after_a_real_crash_recovery_stops_the_left_over_process_group() {
    let f = Fixture::new(on(2)).await;
    let id = held_run(&f).await;
    let pid = leaked_group("37.701", &id);
    ax_orchestrator::exec::record_process_group(&f.pool, &id, pid)
        .await
        .unwrap();
    until("tree up", || async { alive("sleep 37.701") }).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let supervisor = Supervisor::start(f.registry(), f.options("after", "echo ran"));
    until("recovered", || async {
        f.state(&id).await == RunState::UnknownOutcome
    })
    .await;
    until("the group is gone", || async { !alive("sleep 37.701") }).await;
    assert_eq!(
        f.count("SELECT COUNT(*) FROM orch_runs").await,
        1,
        "not run again"
    );
    supervisor.stop().await;
}

// Process groups are a Unix concept.
#[cfg(unix)]
#[tokio::test]
async fn r2_a_process_that_does_not_belong_to_the_run_is_left_alone() {
    let f = Fixture::new(on(2)).await;
    let id = held_run(&f).await;
    // The recorded pid now leads a group of another run (a reused pid).
    let pid = leaked_group("38.802", "some-other-run");
    ax_orchestrator::exec::record_process_group(&f.pool, &id, pid)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let supervisor = Supervisor::start(f.registry(), f.options("after", "echo ran"));
    until("recovered", || async {
        f.state(&id).await == RunState::UnknownOutcome
    })
    .await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let survived = alive("sleep 38.802");
    supervisor.stop().await;
    let _ = std::process::Command::new("kill")
        .args(["-KILL", "--", &format!("-{pid}")])
        .status();
    assert!(survived, "a process of another run is never signalled");
}

#[tokio::test]
async fn r3_a_crashed_leader_is_replaced_once_its_lease_expires() {
    let f = Fixture::new(on(2)).await;
    let a = Supervisor::start(f.registry(), f.options("first", "echo ran"));
    until("a leads", || async { running(&a.health()) }).await;
    let b = Supervisor::start(f.registry(), f.options("second", "echo ran"));
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(!running(&b.health()));
    // A crash: no release.
    drop(a);
    let started = Instant::now();
    until("b leads", || async { running(&b.health()) }).await;
    // Not before the 1.5 s lease ran out.
    assert!(
        started.elapsed() >= Duration::from_millis(900),
        "{:?}",
        started.elapsed()
    );
    let ids = f.queue(1).await;
    until("b executes", || async {
        f.state(&ids[0]).await == RunState::Completed
    })
    .await;
    b.stop().await;
}

#[tokio::test]
async fn r4_stranded_runs_never_skip_their_gates() {
    let f = Fixture::new(on(2)).await;
    let ids = f.queue(2).await;
    let old = runs::now_ms() - 120_000;
    // An old build left one run `pending` (its gates never decided) and one
    // between two attempts.
    for (state, id) in [("pending", &ids[0]), ("retrying", &ids[1])] {
        sqlx::query("UPDATE orch_runs SET state = ?1, created_at = ?2 WHERE id = ?3")
            .bind(state)
            .bind(old)
            .bind(id)
            .execute(&f.pool)
            .await
            .unwrap();
    }
    sqlx::query("UPDATE orch_run_events SET at = ?1")
        .bind(old)
        .execute(&f.pool)
        .await
        .unwrap();
    let recovered = runs::recover_stranded(&f.registry()).await.unwrap();
    assert_eq!(recovered.len(), 2);
    // SPEC-05 X4: a pending run goes through its gates again; this one passes.
    assert_eq!(
        f.state(&ids[0]).await,
        RunState::Queued,
        "pending is gated again"
    );
    assert_eq!(
        f.state(&ids[1]).await,
        RunState::Queued,
        "retrying had passed its gates"
    );
    // A run that needs approval is decided in the transaction that made it.
    let careful: AgentDefinition = serde_json::from_value(json!({
        "id": "careful", "name": "Careful", "vendor": "mock",
        "executionPolicy": { "requiresApproval": true },
        "permissions": { "filesystem": "write", "network": "any", "gitCommit": true,
                         "gitPush": true, "deploy": true }, "grants": { "git": "unenforced-accepted", "deploy": "unenforced-accepted" } }))
    .unwrap();
    let registry = f.registry();
    registry
        .create(Scope::Project, careful, "gary")
        .await
        .unwrap();
    registry.set_enabled("careful", true).await.unwrap();
    let run = runs::create_run(
        &registry,
        NewRun {
            agent_id: "careful".into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(run.state, RunState::WaitingForApproval);
    let history: Vec<(Option<String>, String)> = runs::events(&f.pool, &run.id)
        .await
        .unwrap()
        .into_iter()
        .map(|e| (e.from, e.to))
        .collect();
    assert_eq!(history[0].1, "pending");
    assert_eq!(
        history[1],
        (Some("pending".into()), "waiting_for_approval".into())
    );
}

// ---------------------------------------------------------------------------
// Review round 2 of phase 03 (EVIDENCE-03)
// ---------------------------------------------------------------------------

// Process groups are a Unix concept.
#[cfg(unix)]
#[tokio::test]
async fn r5_a_group_whose_stop_was_cut_off_is_stopped_by_a_later_pass() {
    let f = Fixture::new(on(2)).await;
    let id = held_run(&f).await;
    let pid = leaked_group("39.903", &id);
    ax_orchestrator::exec::record_process_group(&f.pool, &id, pid)
        .await
        .unwrap();
    until("tree up", || async { alive("sleep 39.903") }).await;
    // Recovered already (by a pass that was cut off before it stopped the
    // group): no later recovery returns this run again.
    sqlx::query("UPDATE orch_runs SET state = 'unknown_outcome', lease_owner = NULL WHERE id = ?1")
        .bind(&id)
        .execute(&f.pool)
        .await
        .unwrap();
    let supervisor = Supervisor::start(f.registry(), f.options("after", "echo ran"));
    until("the group is gone", || async { !alive("sleep 39.903") }).await;
    assert_eq!(f.state(&id).await, RunState::UnknownOutcome);
    assert_eq!(
        f.count("SELECT COUNT(*) FROM orch_flags WHERE key LIKE 'pgroup:%'")
            .await,
        0,
        "the record is gone"
    );
    supervisor.stop().await;
}

// Process groups are a Unix concept.
#[cfg(unix)]
#[tokio::test]
async fn r6_a_retried_run_s_live_group_is_never_signalled_as_an_orphan() {
    let f = Fixture::new(on(2)).await;
    // The run was recovered, then retried and claimed again: its new attempt
    // runs and has recorded its own group.
    let id = held_run(&f).await;
    let pid = leaked_group("40.104", &id);
    ax_orchestrator::exec::record_process_group(&f.pool, &id, pid)
        .await
        .unwrap();
    until("tree up", || async { alive("sleep 40.104") }).await;
    assert_eq!(f.state(&id).await, RunState::Running);
    let stopped = ax_orchestrator::exec::stop_orphan(&f.pool, &id)
        .await
        .unwrap();
    assert!(!stopped, "a running run's group is not an orphan");
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert!(alive("sleep 40.104"), "the live attempt keeps running");
    assert_eq!(
        f.count("SELECT COUNT(*) FROM orch_flags WHERE key LIKE 'pgroup:%'")
            .await,
        1,
        "its record stays"
    );
    let _ = std::process::Command::new("kill")
        .args(["-KILL", "--", &format!("-{pid}")])
        .status();
}

#[tokio::test]
async fn r7_a_retry_forgets_the_previous_attempt_s_group() {
    let f = Fixture::new(on(2)).await;
    let id = held_run(&f).await;
    ax_orchestrator::exec::record_process_group(&f.pool, &id, 999_999)
        .await
        .unwrap();
    sqlx::query("UPDATE orch_runs SET state = 'interrupted', lease_owner = NULL WHERE id = ?1")
        .bind(&id)
        .execute(&f.pool)
        .await
        .unwrap();
    runs::retry_run(&f.registry(), &id, "tester").await.unwrap();
    assert_eq!(f.state(&id).await, RunState::Queued);
    assert_eq!(
        f.count("SELECT COUNT(*) FROM orch_flags WHERE key LIKE 'pgroup:%'")
            .await,
        0
    );
}

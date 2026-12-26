//! SPEC-10 scenario 9 (U6, G12, AOO-10-07): the orchestration service is
//! stopped mid-workflow, with one agent node running and one approval node
//! waiting, and a new service is started on the same database. The running
//! node makes a new attempt when it has `retries`, else it fails with
//! "interrupted by a restart"; the approval still waits and can be approved
//! afterwards; nothing runs twice. Both a graceful stop and a crash (the
//! process gone without stopping anything) are covered. The runtime is a
//! shell script; no paid runtime runs.

use ax_orchestrator::exec::{Enforced, ShellRuntime};
use ax_orchestrator::runs::{self, RunState};
use ax_orchestrator::service::{ServiceOptions, Supervisor};
use ax_orchestrator::workflow::{self, Workflow, WorkflowRun};
use ax_orchestrator::{AgentDefinition, ModuleStatus, Registry, Scope};
use serde_json::{json, Value};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Fixture {
    dir: tempfile::TempDir,
    pool: SqlitePool,
    global: SqlitePool,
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

fn module() -> ModuleStatus {
    let mut status = ModuleStatus::on();
    status.machine.max_concurrency = 2;
    status.max_concurrency = 2;
    status
}

impl Fixture {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let pool = open(dir.path().join("ax.db")).await;
        let global = open(dir.path().join("global.db")).await;
        let f = Self { dir, pool, global };
        let registry = f.registry();
        // `steady` has no retries of its own; `patient` allows one, so a node
        // may ask for one (a node narrows its agent, never widens it).
        for (id, policy) in [
            ("steady", json!({})),
            ("patient", json!({ "maxRetries": 1 })),
        ] {
            let definition: AgentDefinition = serde_json::from_value(json!({
                "id": id, "name": id, "vendor": "mock",
                "permissions": { "filesystem": "write", "network": "any" },
                "grants": { "git": "unenforced-accepted", "deploy": "unenforced-accepted" },
                "executionPolicy": policy }))
            .unwrap();
            registry
                .create(Scope::Project, definition, "gary")
                .await
                .unwrap();
            registry.set_enabled(id, true).await.unwrap();
        }
        f
    }

    /// A registry as one process opens it: a new service is a new process.
    fn registry(&self) -> Registry {
        Registry::new(self.global.clone(), Some(self.pool.clone()))
            .with_module(Arc::new(module()))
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

    /// Save the workflow: `work` runs agent `agent` (with `retries` when
    /// given) while `gate` waits for a person; `end` joins them.
    async fn save(&self, agent: &str, retries: Option<u64>) {
        let mut work = json!({ "id": "work", "kind": "agent", "agent": agent, "prompt": "work" });
        if let Some(retries) = retries {
            work["retries"] = json!(retries);
        }
        let flow: Workflow = serde_json::from_value(json!({
            "id": "restart", "name": "Restart",
            "nodes": [
                work,
                { "id": "gate", "kind": "approval" },
                { "id": "end", "kind": "wait", "secs": 1, "needs": ["work", "gate"] }
            ] }))
        .unwrap();
        workflow::save(&self.registry(), flow, "gary")
            .await
            .unwrap();
    }

    async fn status(&self, id: &str) -> WorkflowRun {
        workflow::status(&self.pool, id).await.unwrap()
    }

    /// The idempotency key and state of every run of node `work`, oldest first.
    async fn work_runs(&self, workflow_run: &str) -> Vec<(String, String)> {
        sqlx::query_as(
            "SELECT idempotency_key, state FROM orch_runs
             WHERE workflow_run_id = ?1 AND node_id = 'work' ORDER BY rowid",
        )
        .bind(workflow_run)
        .fetch_all(&self.pool)
        .await
        .unwrap()
    }

    async fn all_runs(&self) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM orch_runs")
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}

fn node<'a>(run: &'a WorkflowRun, id: &str) -> &'a workflow::NodeStatus {
    run.nodes.iter().find(|n| n.node == id).unwrap()
}

fn live(run: &WorkflowRun, id: &str) -> String {
    let value: Value = serde_json::to_value(run).unwrap();
    value["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["node"] == id)
        .map(|n| n["liveState"].as_str().unwrap_or_default().to_string())
        .unwrap()
}

// EXPERIMENT ONLY: timings for scripts/windows_exit_probe.py.
static T0: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
fn probe(line: &str) {
    let t0 = *T0.get_or_init(Instant::now);
    eprintln!("PROBE t_ms={} {line}", t0.elapsed().as_millis());
}

async fn until<F: Fn() -> Fut, Fut: std::future::Future<Output = bool>>(what: &str, f: F) {
    let started = Instant::now();
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        if f().await {
            probe(&format!(
                "until what={what:?} waited_ms={}",
                started.elapsed().as_millis()
            ));
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    probe(&format!(
        "until what={what:?} waited_ms={} TIMED_OUT",
        started.elapsed().as_millis()
    ));
    panic!("timed out waiting for {what}");
}

/// A live (not defunct) process with this marker in its command line.
#[cfg(unix)]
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

/// EXPERIMENT ONLY: the new check (read in this process) or, with
/// `AX_PROBE_ALIVE=wmi`, the old one (PowerShell and WMI), each with its time.
#[cfg(windows)]
fn alive(marker: &str) -> bool {
    let started = Instant::now();
    let wmi = std::env::var("AX_PROBE_ALIVE").as_deref() == Ok("wmi");
    let (found, detail) = if wmi {
        alive_wmi(marker)
    } else {
        alive_list(marker)
    };
    probe(&format!(
        "alive impl={} marker={marker} found={found} ms={} {detail}",
        if wmi { "wmi" } else { "list" },
        started.elapsed().as_millis()
    ));
    found
}

#[cfg(windows)]
fn alive_wmi(marker: &str) -> (bool, String) {
    let out = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-CimInstance Win32_Process | ForEach-Object { $_.CommandLine }",
        ])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let matched: Vec<&str> = text.lines().filter(|line| line.contains(marker)).collect();
    let errors: String = String::from_utf8_lossy(&out.stderr)
        .chars()
        .take(300)
        .collect();
    (
        !matched.is_empty(),
        format!(
            "exit={:?} stdout_bytes={} lines={} matched={matched:?} stderr={errors:?}",
            out.status.code(),
            out.stdout.len(),
            text.lines().count()
        ),
    )
}

#[cfg(windows)]
fn alive_list(marker: &str) -> (bool, String) {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let mut system = System::new().unwrap();
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always),
    );
    let matched: Vec<String> = system
        .processes()
        .iter()
        .filter(|(_, process)| {
            process
                .cmd()
                .iter()
                .any(|part| part.to_string_lossy().contains(marker))
        })
        .map(|(pid, process)| format!("{pid}:{:?}:{:?}", process.name(), process.cmd()))
        .collect();
    (
        !matched.is_empty(),
        format!("processes={} matched={matched:?}", system.processes().len()),
    )
}

#[derive(Clone, Copy, PartialEq)]
enum Stop {
    /// `Supervisor::stop`: the grace period, then the running runs are ended.
    Graceful,
    /// The process is gone: its tasks are dropped, the lease runs out.
    Crash,
}

/// Start the workflow under a first service whose runtime sleeps, wait until
/// `work` runs and `gate` waits, stop that service as `how` says, and start
/// a second one on the same database whose runtime ends at once.
async fn stop_mid_workflow(f: &Fixture, how: Stop, marker: &str) -> (String, String, Supervisor) {
    let first = Supervisor::start(
        f.registry(),
        f.options("before", &format!("sleep {marker}")),
    );
    let started = workflow::start(&f.registry(), "restart", "", "gary")
        .await
        .unwrap();
    let id = started.id.clone();
    until("work running and gate waiting", || async {
        let run = f.status(&id).await;
        live(&run, "work") == "running" && live(&run, "gate") == "approval-required"
    })
    .await;
    until("the runtime up", || async { alive(marker) }).await;
    let cut = node(&f.status(&id).await, "work").run_id.clone().unwrap();
    probe("stop begins");
    match how {
        Stop::Graceful => first.stop().await,
        Stop::Crash => drop(first),
    }
    probe("stop returned");
    let second = Supervisor::start(f.registry(), f.options("after", "echo ran"));
    (id, cut, second)
}

/// Graceful stop, a node with `retries: 1`: the run the stop cut off is not
/// read as a person's cancel. It ends `unknown_outcome`, the node starts its
/// second attempt under the new service, the approval still waits and is
/// approved afterwards, and the workflow completes. Two runs of `work` in
/// all, one per attempt key; nothing else runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_graceful_restart_retries_the_running_node_and_the_approval_still_waits() {
    probe("start");
    let f = Fixture::new().await;
    f.save("patient", Some(1)).await;
    let (id, cut, second) = stop_mid_workflow(&f, Stop::Graceful, "36.101").await;
    let ended = runs::get_run(&f.pool, &cut).await.unwrap().state;
    assert_eq!(
        ended,
        RunState::UnknownOutcome,
        "a run the service stop cut off is not a person's cancel"
    );
    // EXPERIMENT ONLY: how long the marker stays in the list after the stop.
    #[cfg(windows)]
    if std::env::var("AX_PROBE_ALIVE").as_deref() != Ok("wmi") {
        for wait in [0u64, 5, 20, 100, 400] {
            std::thread::sleep(Duration::from_millis(wait));
            probe(&format!("after_stop wait_ms={wait}"));
            let _ = alive("36.101");
        }
    }
    // The marker alone: on Windows the command line of `sleep` is its program
    // path and then `36.101`.
    assert!(!alive("36.101"), "the cut-off runtime is stopped");

    until("the second attempt completed", || async {
        node(&f.status(&id).await, "work").state == "completed"
    })
    .await;
    let run = f.status(&id).await;
    assert_eq!(node(&run, "work").attempt, 2);
    assert_eq!(
        live(&run, "gate"),
        "approval-required",
        "the approval still waits"
    );
    assert_eq!(run.state, "running");

    workflow::approve_node(&f.registry(), &id, "gate", "gary")
        .await
        .unwrap();
    until("the workflow completed", || async {
        f.status(&id).await.state == "completed"
    })
    .await;
    let work = f.work_runs(&id).await;
    assert_eq!(
        work,
        vec![
            (
                workflow::attempt_key(&id, "work", 1),
                "unknown_outcome".into()
            ),
            (workflow::attempt_key(&id, "work", 2), "completed".into()),
        ],
        "one run per attempt"
    );
    second.stop().await;
    assert_eq!(f.all_runs().await, 2, "nothing ran twice");
}

/// Graceful stop, a node without retries: it fails with "interrupted by a
/// restart", the approval still waits and is approved, `end` is skipped and
/// the workflow ends `failed`. One run in all.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_graceful_restart_fails_a_node_without_retries_with_the_reason() {
    probe("start");
    let f = Fixture::new().await;
    f.save("steady", None).await;
    let (id, cut, second) = stop_mid_workflow(&f, Stop::Graceful, "36.202").await;
    until("work failed", || async {
        node(&f.status(&id).await, "work").state == "failed"
    })
    .await;
    let run = f.status(&id).await;
    let message = &node(&run, "work").message;
    assert!(
        message.starts_with("interrupted by a restart") && message.contains(&cut),
        "{message}"
    );
    assert_eq!(
        live(&run, "gate"),
        "approval-required",
        "the approval still waits"
    );
    assert_eq!(run.state, "running", "the workflow waits for the approval");

    workflow::approve_node(&f.registry(), &id, "gate", "gary")
        .await
        .unwrap();
    until("the workflow ended", || async {
        f.status(&id).await.state == "failed"
    })
    .await;
    let run = f.status(&id).await;
    assert_eq!(node(&run, "gate").state, "completed");
    assert_eq!(node(&run, "end").state, "skipped");
    tokio::time::sleep(Duration::from_millis(500)).await;
    second.stop().await;
    assert_eq!(
        f.work_runs(&id).await,
        vec![(
            workflow::attempt_key(&id, "work", 1),
            "unknown_outcome".into()
        )]
    );
    assert_eq!(f.all_runs().await, 1, "nothing ran twice");
}

/// A crash, a node with `retries: 1`: the new service's recovery records
/// `unknown_outcome` once the run's lease has run out, and the node makes
/// its second attempt; the approval still waits and is approved.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn after_a_crash_the_running_node_retries_and_the_approval_still_waits() {
    probe("start");
    let f = Fixture::new().await;
    f.save("patient", Some(1)).await;
    let (id, cut, second) = stop_mid_workflow(&f, Stop::Crash, "36.303").await;
    until("the second attempt completed", || async {
        node(&f.status(&id).await, "work").state == "completed"
    })
    .await;
    assert_eq!(
        runs::get_run(&f.pool, &cut).await.unwrap().state,
        RunState::UnknownOutcome
    );
    let run = f.status(&id).await;
    assert_eq!(node(&run, "work").attempt, 2);
    assert_eq!(live(&run, "gate"), "approval-required");
    workflow::approve_node(&f.registry(), &id, "gate", "gary")
        .await
        .unwrap();
    until("the workflow completed", || async {
        f.status(&id).await.state == "completed"
    })
    .await;
    second.stop().await;
    assert_eq!(f.work_runs(&id).await.len(), 2);
    assert_eq!(f.all_runs().await, 2, "nothing ran twice");
}

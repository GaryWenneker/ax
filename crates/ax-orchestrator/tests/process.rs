//! SPEC-05 slice 05-C: the vendor is checked at queue time, the lease holds
//! through preparation, the prompt goes through stdin, the process group is
//! stopped on every way out, and run worktrees are cleaned up (scenarios 7–10,
//! 12, 13).

use ax_orchestrator::exec::{
    self, ContextProvider, Enforced, ExecOptions, ShellRuntime, VendorAdapter,
};
use ax_orchestrator::runs::{self, NewRun, RunState};
use ax_orchestrator::{AgentDefinition, Error, Registry, ResolvedAgent, Scope};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use std::path::Path;
use std::time::Duration;

struct Fixture {
    dir: tempfile::TempDir,
    pool: sqlx::SqlitePool,
    registry: Registry,
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

async fn fixture(agents: serde_json::Value) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let open = |name: &str| {
        SqlitePoolOptions::new().connect_with(
            SqliteConnectOptions::new()
                .filename(dir.path().join(name))
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal),
        )
    };
    let pool = open("ax.db").await.unwrap();
    let registry = Registry::new(open("global.db").await.unwrap(), Some(pool.clone()))
        .with_module(std::sync::Arc::new(ax_orchestrator::ModuleStatus::on()))
        .with_runtime("mock");
    for agent in agents.as_array().unwrap() {
        let definition: AgentDefinition = serde_json::from_value(agent.clone()).unwrap();
        let id = definition.id.clone();
        registry
            .create(Scope::Project, definition, "gary")
            .await
            .unwrap();
        registry.set_enabled(&id, true).await.unwrap();
    }
    Fixture {
        dir,
        pool,
        registry,
    }
}

fn agent(id: &str, extra: serde_json::Value) -> serde_json::Value {
    let mut value = json!({ "id": id, "name": id, "vendor": "mock",
        "permissions": { "filesystem": "write", "network": "any" } });
    value
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    value
}

async fn queue(f: &Fixture, agent: &str, prompt: &str) -> runs::Run {
    runs::create_run(
        &f.registry,
        NewRun {
            agent_id: agent.into(),
            prompt: prompt.into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await
    .unwrap()
}

fn options(f: &Fixture) -> ExecOptions {
    ExecOptions {
        poll: Duration::from_millis(50),
        kill_grace: Duration::from_millis(300),
        ..ExecOptions::local(f.dir.path(), true)
    }
}

fn shell(script: &str) -> ShellRuntime {
    ShellRuntime {
        vendor: "mock".into(),
        script: script.into(),
        enforced: Enforced::all(),
    }
}

/// Scenario 7: a vendor no runtime serves is refused when the run is queued,
/// and nothing is stored.
#[tokio::test]
async fn a_vendor_without_a_runtime_is_refused_when_queued() {
    let f = fixture(json!([agent("odd", json!({ "vendor": "nope" }))])).await;
    let refused = runs::create_run(
        &f.registry,
        NewRun {
            agent_id: "odd".into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(refused, Error::NoRuntime(_)), "{refused:?}");
    assert_eq!(refused.to_string(), "failed: no runtime for vendor 'nope'");
    let stored: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM orch_runs")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(stored, 0);
    // The executor's own lookup says the same.
    let error = exec::runtime_for("nope").err().unwrap();
    assert_eq!(error.to_string(), "failed: no runtime for vendor 'nope'");
}

struct Slow(Duration);
impl ContextProvider for Slow {
    fn context<'a>(
        &'a self,
        _agent: &'a ResolvedAgent,
        _prompt: &'a str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<Option<exec::BuiltContext>, String>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            tokio::time::sleep(self.0).await;
            Ok(None)
        })
    }
}

/// Scenario 8: a context provider that takes three leases does not cost the
/// run its lease, and the executor starts no blocking process.
#[tokio::test]
async fn a_slow_context_keeps_the_lease_and_nothing_blocks() {
    let f = fixture(json!([agent("w", json!({}))])).await;
    queue(&f, "w", "task").await;
    // EXPERIMENT ONLY: the lease comes from the environment, and the test
    // prints how little of it was ever left and how long its slowest round took.
    let lease_ms: u64 = std::env::var("AX_PROBE_LEASE_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(800);
    let lease = Duration::from_millis(lease_ms);
    let options = ExecOptions {
        lease,
        context: Some(std::sync::Arc::new(Slow(lease * 3))),
        ..options(&f)
    };
    let recovering = {
        let pool = f.pool.clone();
        tokio::spawn(async move {
            let mut taken = 0;
            let mut least_left = i64::MAX;
            let mut slowest_round = 0u128;
            for _ in 0..(lease_ms * 3 + 300) / 60 {
                let round = std::time::Instant::now();
                taken += runs::recover_expired(&pool).await.unwrap().len();
                let expires: Option<Option<i64>> =
                    sqlx::query_scalar("SELECT lease_expires_at FROM orch_runs LIMIT 1")
                        .fetch_optional(&pool)
                        .await
                        .unwrap();
                if let Some(expires) = expires.flatten() {
                    least_left = least_left.min(expires - runs::now_ms());
                }
                tokio::time::sleep(Duration::from_millis(60)).await;
                slowest_round = slowest_round.max(round.elapsed().as_millis());
            }
            println!(
                "PROBE lease_ms={lease_ms} least_left_ms={least_left} slowest_round_ms={slowest_round} taken={taken}"
            );
            taken
        })
    };
    let done = exec::work_once(&f.registry, &options, Some(&shell("echo ok"))).await;
    println!(
        "PROBE outcome={}",
        match &done {
            Ok(Some(run)) => format!("{:?}", run.state),
            Ok(None) => "nothing-claimed".to_string(),
            Err(error) => format!("error:{error:?}").replace(' ', "_"),
        }
    );
    let taken_early = recovering.await.unwrap();
    println!("PROBE recovered={taken_early}");
    let recovering = async move { Ok::<usize, tokio::task::JoinError>(taken_early) };
    let done = done.unwrap().unwrap();
    assert_eq!(done.state, RunState::Completed, "{done:?}");
    assert_eq!(recovering.await.unwrap(), 0, "recovery took the run");
    let source = include_str!("../src/exec.rs");
    assert!(!source.contains("std::process::Command"));
}

struct Big(String);
impl ContextProvider for Big {
    fn context<'a>(
        &'a self,
        _agent: &'a ResolvedAgent,
        _prompt: &'a str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<Option<exec::BuiltContext>, String>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async move { Ok(Some(self.0.clone().into())) })
    }
}

/// Scenario 9: the prompt is in neither argv nor the environment, and a 1 MB
/// context arrives whole on standard input.
#[tokio::test]
async fn the_prompt_goes_through_stdin_only() {
    let f = fixture(json!([agent("w", json!({}))])).await;
    let marker = "PROMPT-MARKER-7f3a";
    queue(&f, "w", marker).await;
    let context: String = (0..17_000)
        .map(|i| format!("context line {i:05} the quick brown fox jumps over a lazy dog\n"))
        .collect();
    assert!(context.len() >= 1_000_000);
    let out = f.dir.path().join("seen");
    std::fs::create_dir(&out).unwrap();
    let script = format!(
        "cat > '{0}/stdin'; printf '%s\\n' \"$0\" \"$@\" > '{0}/argv'; env > '{0}/env'",
        out.display()
    );
    let options = ExecOptions {
        context: Some(std::sync::Arc::new(Big(context.clone()))),
        ..options(&f)
    };
    let done = exec::work_once(&f.registry, &options, Some(&shell(&script)))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(done.state, RunState::Completed, "{done:?}");
    let stdin = std::fs::read_to_string(out.join("stdin")).unwrap();
    assert!(stdin.starts_with(marker), "{}", &stdin[..80]);
    assert!(
        stdin.contains(context.trim_end()),
        "the context was cut off"
    );
    for file in ["argv", "env"] {
        let text = std::fs::read_to_string(out.join(file)).unwrap();
        assert!(!text.contains(marker), "{file} holds the prompt");
        assert!(!text.contains("context line"), "{file} holds the context");
    }
    // The real Claude runtime: no prompt in argv, instructions in a private file.
    let resolved = f.registry.resolve("w", None).await.unwrap();
    let mut resolved_with = resolved.clone();
    resolved_with.merged.instructions = "be careful".into();
    let command = ax_orchestrator::vendor::ClaudeCode
        .execute(&resolved_with, marker)
        .unwrap();
    assert!(!command.args.iter().any(|arg| arg.contains(marker)));
    assert!(!command.args.iter().any(|arg| arg.contains("be careful")));
    assert_eq!(command.stdin, marker);
    let file = command
        .args
        .iter()
        .position(|arg| arg == "--append-system-prompt-file")
        .map(|at| std::path::PathBuf::from(&command.args[at + 1]))
        .unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "be careful");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    assert_eq!(command.temporary, vec![file.clone()]);
    std::fs::remove_file(file).unwrap();
}

/// The live processes whose environment names this run (Linux reads /proc).
#[cfg(target_os = "linux")]
fn processes_of(run_id: &str) -> Vec<String> {
    let wanted = format!("AX_RUN_ID={run_id}");
    std::fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let stat = std::fs::read_to_string(format!("/proc/{name}/stat")).ok()?;
            // A zombie is gone, only not reaped yet.
            if stat.rsplit_once(')')?.1.trim_start().starts_with('Z') {
                return None;
            }
            let environ = std::fs::read(format!("/proc/{name}/environ")).ok()?;
            environ
                .split(|b| *b == 0)
                .any(|entry| entry == wanted.as_bytes())
                .then_some(name)
        })
        .collect()
}

#[cfg(target_os = "linux")]
async fn until_gone(run_id: &str) -> Vec<String> {
    for _ in 0..50 {
        let left = processes_of(run_id);
        if left.is_empty() {
            return left;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    processes_of(run_id)
}

/// A runtime that starts a grandchild, and neither of them stops on SIGTERM.
#[cfg(target_os = "linux")]
const STUBBORN: &str = "trap '' TERM; (trap '' TERM; sleep 300) & echo started; sleep 300";

#[cfg(target_os = "linux")]
async fn wait_running(f: &Fixture, id: &str) {
    for _ in 0..100 {
        let logged = !runs::logs(&f.pool, id, 0).await.unwrap().is_empty();
        if logged && processes_of(id).len() >= 2 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the run never started its grandchild");
}

/// Scenario 10: after a cancel, a timeout, a dropped executor future and an
/// error inside the executor, no process of the run is left.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn the_process_group_goes_on_every_way_out() {
    let f = fixture(json!([
        agent("w", json!({})),
        agent("quick", json!({ "executionPolicy": { "timeoutSecs": 1 } }))
    ]))
    .await;

    // Cancel.
    let run = queue(&f, "w", "task").await;
    let worker = {
        let (registry, options) = (f.registry.clone(), options(&f));
        tokio::spawn(async move {
            exec::work_once(&registry, &options, Some(&shell(STUBBORN)))
                .await
                .unwrap()
                .unwrap()
        })
    };
    wait_running(&f, &run.id).await;
    runs::cancel(&f.pool, &run.id, "gary").await.unwrap();
    assert_eq!(worker.await.unwrap().state, RunState::Cancelled);
    assert_eq!(until_gone(&run.id).await, Vec::<String>::new(), "cancel");

    // Timeout.
    let run = queue(&f, "quick", "task").await;
    let done = exec::work_once(&f.registry, &options(&f), Some(&shell(STUBBORN)))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(done.state, RunState::TimedOut, "{done:?}");
    assert_eq!(until_gone(&run.id).await, Vec::<String>::new(), "timeout");

    // An error inside the executor while the runtime runs: the log store
    // starts refusing rows, and the run ends on that error.
    let run = queue(&f, "w", "task").await;
    let chatty = "trap '' TERM; (trap '' TERM; sleep 300) & \
                  while true; do echo tick; sleep 0.1; done";
    let worker = {
        let (registry, options) = (f.registry.clone(), options(&f));
        tokio::spawn(
            async move { exec::work_once(&registry, &options, Some(&shell(chatty))).await },
        )
    };
    wait_running(&f, &run.id).await;
    sqlx::query(
        "CREATE TRIGGER no_logs BEFORE INSERT ON orch_run_logs
         BEGIN SELECT RAISE(ABORT, 'injected'); END",
    )
    .execute(&f.pool)
    .await
    .unwrap();
    let ended = worker.await.unwrap();
    let state = runs::get_run(&f.pool, &run.id).await.unwrap();
    assert!(
        state
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("log store failed"),
        "{ended:?} {state:?}"
    );
    assert_eq!(until_gone(&run.id).await, Vec::<String>::new(), "error");
    sqlx::query("DROP TRIGGER no_logs")
        .execute(&f.pool)
        .await
        .unwrap();

    // Last, because the dropped run stays active and holds the agent's slot.
    // The executor's future is dropped while the runtime runs: the drop guard
    // stops the group.
    let run = queue(&f, "w", "task").await;
    let worker = {
        let (registry, options) = (f.registry.clone(), options(&f));
        tokio::spawn(async move {
            let _ = exec::work_once(&registry, &options, Some(&shell(STUBBORN))).await;
        })
    };
    wait_running(&f, &run.id).await;
    worker.abort();
    let _ = worker.await;
    assert_eq!(until_gone(&run.id).await, Vec::<String>::new(), "drop");
}

/// Scenario 12: after five runs only the kept worktrees are left: the one
/// whose agent keeps it and the failed one with changes. Prune removes them
/// after the retention period. Scenario 13: prune clears the snapshot hash.
#[tokio::test]
async fn only_kept_worktrees_are_left_and_prune_removes_them() {
    let f = fixture(json!([
        agent("w", json!({})),
        agent(
            "keeper",
            json!({ "executionPolicy": { "keepWorktree": true } })
        )
    ]))
    .await;
    let root = f.dir.path();
    git(root, &["init", "-q"]);
    std::fs::write(root.join("README.md"), "hello\n").unwrap();
    std::fs::write(root.join(".gitignore"), "*.db*\n.ax/\n").unwrap();
    git(root, &["add", "."]);
    git(
        root,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "commit",
            "-q",
            "-m",
            "init",
        ],
    );
    let worktrees = || {
        git(root, &["worktree", "list", "--porcelain"])
            .lines()
            .filter(|line| line.starts_with("worktree "))
            .count()
    };
    let mut ran = Vec::new();
    for (agent, script, state) in [
        ("w", "echo ok", RunState::Completed),
        ("w", "echo changed > README.md", RunState::Completed),
        ("keeper", "echo ok", RunState::Completed),
        ("w", "echo broke; exit 1", RunState::Failed),
        ("w", "echo half > README.md; exit 1", RunState::Failed),
    ] {
        queue(&f, agent, "task").await;
        let done = exec::work_once(&f.registry, &options(&f), Some(&shell(script)))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(done.state, state, "{script}: {done:?}");
        ran.push(done);
    }
    let exists = |i: usize| Path::new(ran[i].workdir.as_deref().unwrap()).exists();
    assert_eq!(
        (0..5).map(exists).collect::<Vec<_>>(),
        [false, false, true, false, true]
    );
    assert_eq!(worktrees(), 3, "main, the kept one and the failed one");

    let pruned = runs::prune(&f.pool, runs::now_ms() + 1000).await.unwrap();
    assert_eq!(pruned.worktrees, 2);
    assert_eq!(worktrees(), 1);
    for run in &ran {
        let after = runs::get_run(&f.pool, &run.id).await.unwrap();
        assert_eq!(after.snapshot_hash, None, "the hash goes with the snapshot");
    }
    let refused = runs::replay(&f.registry, &ran[0].id, "latest", None, "gary")
        .await
        .unwrap_err();
    assert!(refused.to_string().contains("has no snapshot (pruned)"));
}

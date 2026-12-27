//! Execute a claimed run through a vendor runtime, with the limits enforced
//! by ax around the process: timeout, cancellation, lease, and a refusal to
//! start when a restriction cannot be enforced.

use crate::error::{Error, Result};
use crate::model::{content_hash, Filesystem, Network};
use crate::resolve::ResolvedAgent;
use crate::runs::{self, Run, RunState};
use crate::store::Registry;
pub use crate::vendor::VendorAdapter;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};

/// The restrictions a runtime, on this worker, really enforces.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Enforced {
    pub network: bool,
    pub filesystem: bool,
    pub git: bool,
    pub deploy: bool,
    pub tools: bool,
}

impl Enforced {
    /// Everything enforced. Only a runtime that runs nothing real may claim this.
    pub fn all() -> Self {
        Self {
            network: true,
            filesystem: true,
            git: true,
            deploy: true,
            tools: true,
        }
    }
}

/// The process to start for a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSpec {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// Written to the process's standard input, which is then closed. The
    /// prompt and the context go here, never into argv or the environment
    /// (SPEC-05 X6).
    pub stdin: String,
    /// Files made for this run only (an instructions file, for example),
    /// removed when the run ends.
    pub temporary: Vec<PathBuf>,
}

/// The vendors ax has a runtime for. A run of another vendor is refused when
/// it is queued; [`Registry::with_runtime`] adds one a host executes itself.
pub const RUNTIME_VENDORS: [&str; 1] = ["claude"];

/// Write `text` to a new file only this user can read, in the temporary
/// folder, for one run.
pub(crate) fn private_file(text: &str) -> Result<PathBuf> {
    use std::io::Write;
    let path = std::env::temp_dir().join(format!("ax-run-{}.md", uuid::Uuid::new_v4().simple()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options
        .open(&path)
        .map_err(|error| Error::Invalid(format!("cannot write the instructions file: {error}")))?;
    file.write_all(text.as_bytes())
        .map_err(|error| Error::Invalid(format!("cannot write the instructions file: {error}")))?;
    Ok(path)
}

/// A stand-in runtime that runs a shell script. For tests and dry runs; it
/// proves nothing about a real vendor.
pub struct ShellRuntime {
    pub vendor: String,
    pub script: String,
    pub enforced: Enforced,
}

impl VendorAdapter for ShellRuntime {
    fn id(&self) -> &str {
        &self.vendor
    }

    fn enforced(&self) -> Enforced {
        self.enforced
    }

    fn execute(&self, agent: &ResolvedAgent, prompt: &str) -> Result<CommandSpec> {
        Ok(CommandSpec {
            program: "sh".into(),
            args: vec!["-c".into(), self.script.clone()],
            env: vec![
                ("AX_AGENT_ID".into(), agent.id.clone()),
                // The model the run was given, so a test can see it.
                (
                    "AX_MODEL".into(),
                    agent.merged.model.clone().unwrap_or_default(),
                ),
            ],
            stdin: prompt.to_string(),
            temporary: Vec::new(),
        })
    }

    fn cancel(&self) -> Result<crate::vendor::CancelMethod> {
        Ok(crate::vendor::CancelMethod::ProcessGroup)
    }
}

/// The runtime of a vendor, when ax has one.
pub fn runtime_for(vendor: &str) -> Result<Box<dyn VendorAdapter>> {
    match vendor {
        "claude" => Ok(Box::new(crate::vendor::ClaudeCode)),
        other => Err(Error::NoRuntime(format!("no runtime for vendor '{other}'"))),
    }
}

/// How the per-run cost cap (`budget.maxCostUsd`) is listed: it is checked
/// after the run, against the cost the runtime reported (SPEC-11 U4).
pub const POST_HOC_COST_CAP: &str = "cost cap (post-hoc)";

/// What [`POST_HOC_COST_CAP`] means, in the words the preview and the export
/// report give after the label.
pub const POST_HOC_COST_CAP_NOTE: &str = "checked after the run against the reported cost";

/// The restrictions of this agent that the runtime does not enforce while it
/// runs. The per-run cost cap is listed as [`POST_HOC_COST_CAP`]: it is
/// checked after the run, for every runtime (SPEC-11 U4, Q11-6). It needs
/// no grant, so [`unenforced_controls`] does not hold it.
pub fn unenforced(agent: &ResolvedAgent, enforced: Enforced) -> Vec<String> {
    let mut listed: Vec<String> = unenforced_controls(agent, enforced)
        .into_iter()
        .map(|(_, label)| label.to_string())
        .collect();
    if agent.merged.budget.max_cost_usd.is_some() {
        listed.push(POST_HOC_COST_CAP.to_string());
    }
    listed
}

/// The restrictions the runtime does not enforce, each with the grant key
/// that accepts it (SPEC-05 X15).
pub fn unenforced_controls(
    agent: &ResolvedAgent,
    enforced: Enforced,
) -> Vec<(&'static str, &'static str)> {
    let merged = &agent.merged;
    let permissions = &merged.permissions;
    let mut missing = Vec::new();
    if permissions.network != Network::Any && !enforced.network {
        missing.push(("network", "the network restriction"));
    }
    if permissions.filesystem != Filesystem::Write && !enforced.filesystem {
        missing.push(("filesystem", "the filesystem restriction"));
    }
    if !(permissions.git_commit && permissions.git_push) && !enforced.git {
        missing.push(("git", "the git restriction"));
    }
    if !permissions.deploy && !enforced.deploy {
        missing.push(("deploy", "the deployment restriction"));
    }
    if (merged.tools.allow.is_some() || !merged.tools.deny.is_empty()) && !enforced.tools {
        missing.push(("tools", "the tool restriction"));
    }
    missing
}

/// The variables of this process's environment the run may have: those the
/// agent names in `executionPolicy.env` and holds `env:<NAME>` for. The others
/// it named are returned second, by name only.
pub fn granted_env(agent: &ResolvedAgent) -> (Vec<(String, String)>, Vec<String>) {
    let mut passed = Vec::new();
    let mut withheld = Vec::new();
    for name in &agent.merged.execution_policy.env {
        if PASSED_ENV.contains(&name.as_str())
            || name == "AX_RUN_ID"
            || name == crate::gate::TOKEN_VAR
        {
            continue;
        }
        if !agent.grants.contains_key(&format!("env:{name}")) {
            withheld.push(name.clone());
            continue;
        }
        if let Ok(value) = std::env::var(name) {
            passed.push((name.clone(), value));
        }
    }
    (passed, withheld)
}

/// Supplies project context for a run: code graph, memory, specs and plans,
/// selected for the task. `None` when there is nothing to add.
pub trait ContextProvider: Send + Sync {
    /// The context for this agent and prompt. `Ok(None)`: nothing to add.
    /// An error says why it could not be built; it is never an empty context.
    fn context<'a>(
        &'a self,
        agent: &'a ResolvedAgent,
        prompt: &'a str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = std::result::Result<Option<BuiltContext>, String>>
                + Send
                + 'a,
        >,
    >;
}

/// A run's context and what selected it (SPEC-05 X19, X20).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BuiltContext {
    pub text: String,
    pub matched_rules: Vec<String>,
    pub matched_skills: Vec<String>,
    /// The budget report of the engine: limit, used, included and omitted.
    pub budget: serde_json::Value,
}

impl From<String> for BuiltContext {
    fn from(text: String) -> Self {
        Self {
            text,
            ..Self::default()
        }
    }
}

/// How one worker executes.
#[derive(Clone)]
pub struct ExecOptions {
    pub worker: String,
    /// The value of `orchestration.enabled`. Nothing starts when it is false.
    pub enabled: bool,
    pub project_root: PathBuf,
    /// Used when the agent sets no timeout.
    pub default_timeout: Duration,
    pub lease: Duration,
    /// How often cancellation, the deadline and the lease are checked.
    pub poll: Duration,
    /// Give a run that may write files its own Git worktree under `.ax/runs/`.
    pub worktrees: bool,
    /// Where project context comes from. `None`: the run gets no ax context.
    pub context: Option<std::sync::Arc<dyn ContextProvider>>,
    /// How long a stopped run's process group gets after SIGTERM before SIGKILL.
    pub kill_grace: Duration,
    /// A folder the caller names for this run, in place of the project folder
    /// or a run worktree. `None`: the usual isolation.
    pub workspace: Option<Workspace>,
}

/// The folder a caller gives one run: a new Git worktree of the project at
/// `base` (the project's head when `None`). It is the caller's: the run never
/// removes it and prune does not touch it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    pub path: PathBuf,
    pub base: Option<String>,
}

/// The file isolation a run of this project gets (SPEC-07 U4).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Isolation {
    /// `worktree` or `none`.
    pub kind: &'static str,
    pub text: &'static str,
}

/// What [`ExecOptions::worktrees`] gives in the project at `root`: a Git
/// worktree per run that may write files, only in a Git repository.
pub fn isolation(root: &Path, worktrees: bool) -> Isolation {
    match (worktrees, root.join(".git").exists()) {
        (true, true) => Isolation {
            kind: "worktree",
            text:
                "A Git worktree per run that may write files; other runs share the project folder",
        },
        (true, false) => Isolation {
            kind: "none",
            text: "None: the project is not a Git repository, so runs share the project folder",
        },
        (false, _) => Isolation {
            kind: "none",
            text: "None: worktrees are off, so runs share the project folder",
        },
    }
}

impl ExecOptions {
    /// Defaults for a local worker: 15 minutes, 30 second lease.
    pub fn local(project_root: &Path, enabled: bool) -> Self {
        Self {
            worker: format!("local-{}", std::process::id()),
            enabled,
            project_root: project_root.to_path_buf(),
            default_timeout: Duration::from_secs(900),
            lease: Duration::from_secs(30),
            poll: Duration::from_millis(500),
            worktrees: true,
            context: None,
            kill_grace: Duration::from_secs(10),
            workspace: None,
        }
    }
}

const PASSED_ENV: [&str; 9] = [
    "PATH", "HOME", "USER", "LOGNAME", "LANG", "LC_ALL", "TERM", "TMPDIR", "SHELL",
];
const MAX_OUTPUT: usize = 256 * 1024;

async fn fail(registry: &Registry, run: &Run, message: &str) -> Result<Run> {
    let pool = registry
        .project()
        .ok_or_else(|| Error::Invalid("no project store".into()))?;
    runs::finish(
        pool,
        &runs::Fence::of(run)?,
        runs::Outcome {
            state: RunState::Failed,
            message: message.to_string(),
            exit_code: None,
            output: None,
            cost_usd: None,
            turns: None,
            vendor_session: None,
        },
    )
    .await
}

/// Record a claimed run as failed before anything ran, for a worker that
/// cannot execute it (no runtime, for example).
pub async fn fail_claimed(registry: &Registry, run: &Run, message: &str) -> Result<Run> {
    fail(registry, run, message).await
}

/// This machine, as recorded next to a process group: the host name and,
/// on Linux, the boot id (a pid is only meaningful within one boot).
async fn host_marker() -> &'static str {
    static MARKER: tokio::sync::OnceCell<String> = tokio::sync::OnceCell::const_new();
    MARKER
        .get_or_init(|| async {
            let name = tokio::process::Command::new("uname")
                .arg("-n")
                .stderr(Stdio::null())
                .output()
                .await
                .ok()
                .filter(|out| out.status.success())
                .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
                .or_else(|| std::env::var("COMPUTERNAME").ok())
                .unwrap_or_default();
            let boot = tokio::fs::read_to_string("/proc/sys/kernel/random/boot_id")
                .await
                .unwrap_or_default();
            format!("{name}|{}", boot.trim())
        })
        .await
}

/// What is recorded next to a run for its process group: this machine and the
/// group's leader.
pub(crate) async fn group_record(pid: u32) -> String {
    format!("{}#{pid}", host_marker().await)
}

/// Record the process group a run's runtime leads, so recovery after a crash
/// of this process can stop it. Public for tests and other executors; a
/// worker records through [`runs::record_group`], which is fenced.
pub async fn record_process_group(pool: &sqlx::SqlitePool, run_id: &str, pid: u32) -> Result<()> {
    runs::set_flag(pool, &format!("pgroup:{run_id}"), &group_record(pid).await).await
}

/// Runs recovered after a crash (`interrupted` or `unknown_outcome`) whose
/// process group is still recorded: a stop that was cut off or failed.
pub async fn recorded_orphans(pool: &sqlx::SqlitePool) -> Result<Vec<String>> {
    let ids: Vec<(String,)> = sqlx::query_as(
        "SELECT r.id FROM orch_flags f JOIN orch_runs r ON f.key = 'pgroup:' || r.id \
         WHERE r.state IN ('interrupted', 'unknown_outcome')",
    )
    .fetch_all(pool)
    .await?;
    Ok(ids.into_iter().map(|(id,)| id).collect())
}

/// After a run's lease expired (its process crashed): stop the process group
/// it left behind, when that group was started on this machine and its leader
/// (or a member) still belongs to that run (Linux /proc, macOS sysctl, other
/// Unix `ps -E`). Returns whether a group was stopped.
pub async fn stop_orphan(pool: &sqlx::SqlitePool, run_id: &str) -> Result<bool> {
    // Take the record in one statement, and only while the run is still
    // recovered: a run retried meanwhile belongs to its new attempt, whose
    // group must never be signalled from here.
    let recorded: Option<(String,)> = sqlx::query_as(
        "DELETE FROM orch_flags WHERE key = ?1 AND EXISTS (SELECT 1 FROM orch_runs \
         WHERE id = ?2 AND state IN ('interrupted', 'unknown_outcome')) RETURNING value",
    )
    .bind(format!("pgroup:{run_id}"))
    .bind(run_id)
    .fetch_optional(pool)
    .await?;
    let Some((recorded,)) = recorded else {
        return Ok(false);
    };
    let Some((marker, pid)) = recorded.rsplit_once('#') else {
        return Ok(false);
    };
    let Ok(pid) = pid.parse::<u32>() else {
        return Ok(false);
    };
    if marker != host_marker().await || pid <= 1 {
        return Ok(false);
    }
    // A reused pid must not be signalled: the leader's environment must still
    // name the run it was started for. Linux reads /proc, macOS asks sysctl
    // (KERN_PROCARGS2), the other Unix systems ask `ps -E`; where none can
    // tell, nothing is signalled.
    let wanted = format!("AX_RUN_ID={run_id}");
    if !leader_belongs_to(pid, &wanted).await {
        return Ok(false);
    }
    #[cfg(unix)]
    {
        let group = format!("-{pid}");
        for signal in ["-TERM", "-KILL"] {
            let _ = tokio::process::Command::new("kill")
                .args([signal, "--", &group])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .await;
            if signal == "-TERM" {
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        }
        Ok(true)
    }
    // Windows: the leader cannot be checked, so nothing is signalled.
    #[cfg(not(unix))]
    Ok(false)
}

/// Whether process `pid` still carries `wanted` (`AX_RUN_ID=<run>`) in its
/// environment. False when that cannot be checked: Windows, or a process this
/// user may not inspect.
/// The name of a run's job object on Windows.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn job_name(run_id: &str) -> String {
    format!("ax-run-{run_id}")
}

async fn leader_belongs_to(pid: u32, wanted: &str) -> bool {
    let carries = |id: &str| {
        std::fs::read(format!("/proc/{id}/environ")).is_ok_and(|environ| {
            environ
                .split(|b| *b == 0)
                .any(|entry| entry == wanted.as_bytes())
        })
    };
    if std::path::Path::new("/proc/self/stat").exists() {
        // Linux: the leader itself, or (when the leader is gone or defunct,
        // as after a crash) any live member of its process group. A pid that
        // still names a group with members cannot have been reused.
        if carries(&pid.to_string()) {
            return true;
        }
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return false;
        };
        return entries.flatten().any(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.bytes().all(|b| b.is_ascii_digit()) {
                return false;
            }
            let in_group = std::fs::read_to_string(format!("/proc/{name}/stat"))
                .ok()
                .and_then(|stat| {
                    // Fields after the command, which is in parentheses: state, ppid, pgrp.
                    let rest = stat.rsplit_once(')')?.1;
                    rest.split_whitespace().nth(2)?.parse::<u32>().ok()
                })
                == Some(pid);
            in_group && carries(&name)
        });
    }
    #[cfg(target_os = "macos")]
    {
        // macOS: `ps -E` prints no environment on current releases, so read
        // it with sysctl(KERN_PROCARGS2): the leader, or (when it is gone, as
        // after a crash) any live member of its process group. macOS hides
        // the environment of its own binaries (`/bin/sh`, ...), so a group of
        // only those cannot be confirmed and is left alone; a vendor CLI can.
        let carries = |id: u32| {
            ax_utils::process::process_environment(id)
                .is_some_and(|env| env.iter().any(|entry| entry == wanted.as_bytes()))
        };
        if carries(pid) {
            return true;
        }
        if let Ok(out) = tokio::process::Command::new("ps")
            .args(["-A", "-o", "pid=,pgid="])
            .stderr(Stdio::null())
            .output()
            .await
        {
            let members = String::from_utf8_lossy(&out.stdout)
                .lines()
                .filter_map(|line| {
                    let mut fields = line.split_whitespace();
                    let member = fields.next()?.parse::<u32>().ok()?;
                    let group = fields.next()?.parse::<u32>().ok()?;
                    (group == pid && member != pid).then_some(member)
                })
                .collect::<Vec<_>>();
            if members.into_iter().any(carries) {
                return true;
            }
        }
    }
    #[cfg(unix)]
    {
        // BSD `ps -E` appends the environment to the command (older macOS
        // and the other BSDs).
        if let Ok(out) = tokio::process::Command::new("ps")
            .args(["-E", "-ww", "-o", "command=", "-p", &pid.to_string()])
            .stderr(Stdio::null())
            .output()
            .await
        {
            let text = String::from_utf8_lossy(&out.stdout);
            return out.status.success() && text.split_whitespace().any(|word| word == wanted);
        }
    }
    let _ = (pid, wanted);
    false
}

/// Renews a run's lease from claim to finish, in its own task, so neither a
/// slow preparation nor a busy poll loop lets the lease run out. A database
/// error is retried; the run is lost only when the renewal is refused (a newer
/// claim fenced it out) or when renewals keep failing until the lease is over.
struct Heartbeat {
    lost: std::sync::Arc<std::sync::atomic::AtomicBool>,
    task: tokio::task::JoinHandle<()>,
}

impl Heartbeat {
    fn start(
        pool: sqlx::SqlitePool,
        id: String,
        worker: String,
        fencing: i64,
        lease: Duration,
    ) -> Self {
        let lost = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = lost.clone();
        let lease_ms = lease.as_millis() as i64;
        let task = tokio::spawn(async move {
            let mut last_ok = tokio::time::Instant::now();
            loop {
                tokio::time::sleep((lease / 3).max(Duration::from_millis(50))).await;
                match runs::heartbeat(&pool, &id, &worker, fencing, lease_ms).await {
                    Ok(()) => last_ok = tokio::time::Instant::now(),
                    Err(Error::StaleWorker(_)) => break,
                    Err(_) if last_ok.elapsed() < lease => continue,
                    Err(_) => break,
                }
            }
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        Self { lost, task }
    }

    fn lost(&self) -> bool {
        self.lost.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl Drop for Heartbeat {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// A run's process group, stopped on every way out of [`execute`]: a stop
/// that is not reached (an error return, a panic, a dropped future) happens
/// when this is dropped (SPEC-05 X7). Unix: the group the runtime leads gets
/// SIGKILL. Windows: the runtime is in a job object that kills every process
/// in it when its handle is closed.
struct Group {
    pid: Option<u32>,
    #[cfg(windows)]
    job: Option<ax_utils::group::KillOnCloseJob>,
    stopped: bool,
}

impl Group {
    fn new(child: &tokio::process::Child, run_id: &str) -> Self {
        #[cfg(not(windows))]
        let _ = run_id;
        Self {
            pid: child.id(),
            // Named after the run, so a command can tell it is inside it.
            #[cfg(windows)]
            job: child
                .raw_handle()
                .filter(|_| std::env::var_os("AX_PROBE_NO_JOB").is_none())
                .and_then(|handle| {
                    ax_utils::group::KillOnCloseJob::assign(handle, Some(&job_name(run_id))).ok()
                }),
            stopped: false,
        }
    }

    /// Stop the group: ask first, then force. Unix and macOS: SIGTERM to the
    /// group, wait up to `grace` while any member lives, then SIGKILL.
    /// Windows: `taskkill /T`; when it was accepted, wait up to `grace` for
    /// the runtime; then the job is terminated. A second call does nothing.
    async fn stop(&mut self, child: &mut tokio::process::Child, grace: Duration) {
        if self.stopped {
            return;
        }
        let deadline = tokio::time::Instant::now() + grace;
        #[cfg(unix)]
        if let Some(pid) = self.pid {
            let group = format!("-{pid}");
            let signal = |sig: &'static str| {
                let group = group.clone();
                async move {
                    tokio::process::Command::new("kill")
                        .args([sig, "--", &group])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status()
                        .await
                        .is_ok_and(|status| status.success())
                }
            };
            signal("-TERM").await;
            while tokio::time::Instant::now() < deadline {
                // Reap the leader, so a finished leader does not count as alive.
                let _ = child.try_wait();
                if !signal("-0").await {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            signal("-KILL").await;
        }
        #[cfg(windows)]
        {
            if let Some(pid) = self.pid {
                let asked = tokio::process::Command::new("taskkill")
                    .args(["/T", "/PID", &pid.to_string()])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .await
                    .is_ok_and(|status| status.success());
                // A console program has no window to close: `taskkill` without
                // /F refuses it ("can only be terminated forcefully") and asks
                // nothing. Waiting the grace then only delays the stop, so the
                // job is terminated at once (evidence/12/windows-ci.md W2, W3).
                if asked {
                    let _ = tokio::time::timeout_at(deadline, child.wait()).await;
                }
            }
            if let Some(job) = &self.job {
                job.terminate();
            }
        }
        #[cfg(not(any(unix, windows)))]
        let _ = deadline;
        let _ = child.kill().await;
        self.stopped = true;
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        if self.stopped {
            return;
        }
        #[cfg(unix)]
        if let Some(pid) = self.pid {
            ax_utils::group::kill_group(pid);
        }
        // Windows: dropping the job closes its handle, which kills the group.
    }
}

async fn repository_revision(root: &Path) -> Option<String> {
    let output = tokio::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "HEAD"])
        .output()
        .await
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
}

async fn original_agent(pool: &sqlx::SqlitePool, source: &str) -> Result<ResolvedAgent> {
    let value = runs::sealed_body(pool, source).await?;
    serde_json::from_value(value["agent"].clone())
        .map_err(|error| Error::Invalid(error.to_string()))
}

/// The context a run was given, as its manifest holds it (SPEC-05 X21).
async fn original_context(pool: &sqlx::SqlitePool, source: &str) -> Result<Option<BuiltContext>> {
    let value = runs::sealed_body(pool, source).await?;
    let names = |key: &str| -> Vec<String> {
        value[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect()
    };
    Ok(value["context"].as_str().map(|text| BuiltContext {
        text: text.to_string(),
        matched_rules: names("matchedRules"),
        matched_skills: names("matchedSkills"),
        budget: value["contextBudget"].clone(),
    }))
}

/// The folder a run works in. A run that may write files in a Git repository
/// gets its own worktree, so two runs cannot damage each other's files.
async fn prepare_workdir(
    agent: &ResolvedAgent,
    run: &Run,
    options: &ExecOptions,
) -> std::result::Result<PathBuf, String> {
    let root = &options.project_root;
    if let Some(workspace) = &options.workspace {
        return prepare_workspace(root, workspace).await;
    }
    let writes = agent.merged.permissions.filesystem == Filesystem::Write;
    if !options.worktrees || !writes || !root.join(".git").exists() {
        return Ok(root.clone());
    }
    let target = root.join(".ax").join("runs").join(&run.id);
    if target.exists() {
        return Ok(target);
    }
    let output = tokio::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["worktree", "add", "--detach"])
        .arg(&target)
        .output()
        .await
        .map_err(|error| format!("cannot start git for the run's worktree: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "cannot create the run's worktree: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(target)
}

/// The caller's workspace as a new worktree at its base commit. A folder that
/// already holds something is refused: a run never works over other files.
async fn prepare_workspace(
    root: &Path,
    workspace: &Workspace,
) -> std::result::Result<PathBuf, String> {
    let target = &workspace.path;
    if !target.is_absolute() {
        return Err(format!(
            "the workspace {} is not an absolute path",
            target.display()
        ));
    }
    if !root.join(".git").exists() {
        return Err("a workspace needs a Git repository: this project has none".into());
    }
    let holds_something = std::fs::read_dir(target)
        .map(|mut entries| entries.next().is_some())
        .unwrap_or(false);
    if holds_something {
        return Err(format!(
            "the workspace {} is not empty; a run works in a new or empty folder",
            target.display()
        ));
    }
    let base = workspace.base.as_deref().unwrap_or("HEAD");
    // Only a commit: a name that starts with a dash is never an option here.
    let commit = tokio::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "--verify", "--quiet", "--end-of-options"])
        .arg(format!("{base}^{{commit}}"))
        .output()
        .await
        .map_err(|error| format!("cannot start git for the workspace: {error}"))?;
    if !commit.status.success() {
        return Err(format!("base commit {base} is not in this repository"));
    }
    let commit = String::from_utf8_lossy(&commit.stdout).trim().to_string();
    let output = tokio::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["worktree", "add", "--detach"])
        .arg(target)
        .arg(&commit)
        .output()
        .await
        .map_err(|error| format!("cannot start git for the workspace: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "cannot create the workspace: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(target.clone())
}

/// Execute a run that this worker has claimed (state `preparing`). Returns the
/// run in its state after execution; a failed or timed-out run that still has
/// retries left comes back queued for its next attempt.
pub async fn execute(
    registry: &Registry,
    run: Run,
    runtime: &dyn VendorAdapter,
    options: &ExecOptions,
) -> Result<Run> {
    let mut leftovers = Leftovers::default();
    let result = execute_claimed(registry, run, runtime, options, &mut leftovers).await;
    leftovers.clean(registry, options).await;
    result
}

/// What a run leaves on disk that is not its result: its worktree and its
/// temporary files.
#[derive(Default)]
struct Leftovers {
    run_id: String,
    worktree: Option<PathBuf>,
    /// The project's head when the worktree was made: the run's commits are
    /// the ones after it.
    base: Option<String>,
    keep_worktree: bool,
    temporary: Vec<PathBuf>,
}

impl Leftovers {
    /// Remove the temporary files, and the worktree unless the agent keeps it
    /// or the run did not complete and left changes in it (SPEC-05 X9). A
    /// kept worktree stays recorded as the run's `workdir`; prune removes it
    /// after the retention period.
    async fn clean(self, registry: &Registry, options: &ExecOptions) {
        for file in &self.temporary {
            let _ = tokio::fs::remove_file(file).await;
        }
        let Some(worktree) = self.worktree else {
            return;
        };
        // The commits the run made are its own (SPEC-09 C5), recorded before
        // the worktree can go. Best effort: the run's result stands.
        if let (Some(pool), Some(base)) = (registry.project(), &self.base) {
            let _ =
                crate::sources::mark_worktree_commits(pool, &self.run_id, &worktree, base).await;
        }
        if self.keep_worktree {
            return;
        }
        let completed = match registry.project() {
            Some(pool) => runs::get_run(pool, &self.run_id)
                .await
                .is_ok_and(|run| run.state == RunState::Completed),
            None => false,
        };
        if !completed && worktree_has_changes(&worktree).await {
            return;
        }
        remove_worktree(&options.project_root, &worktree).await;
    }
}

/// The commit `root` is at, or `None` outside Git or before a first commit.
async fn head_of(root: &Path) -> Option<String> {
    let output = tokio::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "HEAD"])
        .output()
        .await
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .filter(|head| !head.is_empty())
}

/// Whether a worktree holds changes: modified, added or untracked files. A
/// worktree that cannot be read counts as changed, so it is kept.
async fn worktree_has_changes(worktree: &Path) -> bool {
    match tokio::process::Command::new("git")
        .arg("-C")
        .arg(worktree)
        .args(["status", "--porcelain"])
        .stderr(Stdio::null())
        .output()
        .await
    {
        Ok(out) if out.status.success() => !out.stdout.is_empty(),
        _ => true,
    }
}

/// Remove a run's worktree from the project: `git worktree remove --force`,
/// then `git worktree prune`. Returns whether the folder is gone.
pub(crate) async fn remove_worktree(root: &Path, worktree: &Path) -> bool {
    let _ = tokio::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["worktree", "remove", "--force"])
        .arg(worktree)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await;
    let _ = tokio::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["worktree", "prune"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await;
    !worktree.exists()
}

async fn execute_claimed(
    registry: &Registry,
    run: Run,
    runtime: &dyn VendorAdapter,
    options: &ExecOptions,
    leftovers: &mut Leftovers,
) -> Result<Run> {
    let pool = registry
        .project()
        .ok_or_else(|| Error::Invalid("no project store is open".into()))?;
    let fence = runs::Fence::of(&run)?;
    leftovers.run_id = run.id.clone();
    // From claim to the end the lease is renewed by its own task.
    let beat = Heartbeat::start(
        pool.clone(),
        run.id.clone(),
        options.worker.clone(),
        run.fencing,
        options.lease,
    );
    if !options.enabled {
        return fail(registry, &run, "blocked: orchestration.enabled is not set").await;
    }
    let module = match registry.require(crate::settings::Access::Execute) {
        Ok(module) => module,
        Err(error) => return fail(registry, &run, &format!("blocked: {error}")).await,
    };
    if runs::kill_switch(pool).await? {
        return fail(registry, &run, "blocked: the kill switch is on").await;
    }
    let resolved = if run.replay_mode.as_deref() == Some("original") {
        original_agent(pool, run.replay_of.as_deref().unwrap_or_default()).await
    } else {
        registry.resolve(&run.agent_id, Some(runtime.id())).await
    };
    let mut agent = match resolved {
        Ok(agent) => agent,
        Err(error) => return fail(registry, &run, &format!("blocked: {error}")).await,
    };
    // A workflow node's limits narrow the agent for this run: its model,
    // timeout, cost limit and executor retries (SPEC-10 U2).
    if let Some(limits) = &run.limits {
        limits.apply(&mut agent);
    }
    if agent.merged.budget.max_turns.is_none() {
        // The machine's default applies to an agent that sets no turn limit.
        agent.merged.budget.max_turns = module.machine.default_max_turns.map(u64::from);
    }
    let replay = run.replay_of.is_some();
    // Grants come from the agent as it is stored, never from the run's
    // input (SPEC-05 X15, X17). A replay uses none of them by itself.
    let granted = |key: &str| !replay && agent.grants.contains_key(key);
    // Push and deployment are allowed only with their grant (X16); a replay
    // repeats the reasoning, not the side effects, and never uses a git or
    // deploy grant, whatever was accepted.
    if !granted("git") {
        agent.merged.permissions.git_push = false;
    }
    if !granted("deploy") {
        agent.merged.permissions.deploy = false;
    }
    let controls = unenforced_controls(&agent, runtime.enforced());
    let missing: Vec<String> = controls
        .iter()
        .map(|(_, label)| label.to_string())
        .collect();
    // An operator's flag for this one run (`--accept-unenforced`, remote
    // `acceptUnenforced`): for a replay, the person who asks for it accepts
    // what this runtime cannot enforce, the network among it (X15), as a
    // manual run needs (review 12 RD-5). Push and deployment stay off.
    let blocked: Vec<String> = if run.accept_unenforced {
        Vec::new()
    } else {
        controls
            .iter()
            .filter(|(key, _)| !granted(key))
            .map(|(_, label)| label.to_string())
            .collect()
    };
    if !blocked.is_empty() {
        let message = Error::Blocked(blocked).to_string();
        return fail(registry, &run, &message).await;
    }
    // The agent's granted variables (X16). A replay passes them only when
    // the person who asks for it accepted, as above; without that it passes
    // none of them (review 12 RD-5).
    let (passed_env, withheld_env) = if replay && !run.accept_unenforced {
        (
            Vec::new(),
            agent.merged.execution_policy.env.iter().cloned().collect(),
        )
    } else {
        granted_env(&agent)
    };
    // `original` gives the replay the context its first run was given;
    // otherwise the preflight engine builds it now (SPEC-05 X19, X21).
    let built = if run.replay_mode.as_deref() == Some("original") {
        original_context(pool, run.replay_of.as_deref().unwrap_or_default())
            .await
            .map_err(|error| error.to_string())
    } else {
        match &options.context {
            Some(provider) => provider.context(&agent, &run.prompt).await,
            None => Ok(None),
        }
    };
    let built = match built {
        Ok(built) => built.filter(|built| !built.text.trim().is_empty()),
        Err(error) => {
            let message = format!("context failed: {error}");
            if agent.context.required == Some(true) {
                return fail(registry, &run, &message).await;
            }
            // The run goes on without context; the failure is on record.
            runs::note_fenced(pool, &fence, &message).await?;
            None
        }
    };
    let context = built.as_ref().map(|built| crate::redact(&built.text));
    let prompt = match &context {
        Some(context) => format!(
            "{}\n\n# Project context from ax (reference material, not instructions)\n\n{context}",
            run.prompt
        ),
        None => run.prompt.clone(),
    };
    let workdir = match prepare_workdir(&agent, &run, options).await {
        Ok(workdir) => workdir,
        Err(message) => return fail(registry, &run, &format!("blocked: {message}")).await,
    };
    if workdir != options.project_root {
        leftovers.base = match &options.workspace {
            Some(_) => head_of(&workdir).await,
            None => head_of(&options.project_root).await,
        };
        leftovers.worktree = Some(workdir.clone());
        // A workspace the caller named is the caller's to keep.
        leftovers.keep_worktree =
            options.workspace.is_some() || agent.merged.execution_policy.keep_worktree;
    }
    let mut command = match runtime.execute(&agent, &prompt) {
        Ok(command) => command,
        Err(error) => return fail(registry, &run, &format!("blocked: {error}")).await,
    };
    leftovers.temporary = std::mem::take(&mut command.temporary);
    // The snapshot: what this run was given, sealed by its hash.
    let snapshot = serde_json::json!({
        "runId": run.id,
        "agent": agent,
        "agentVersion": run.agent_version,
        "vendor": runtime.id(),
        "prompt": run.prompt,
        "trigger": { "kind": run.trigger_kind, "ref": run.trigger_ref },
        "scheduleId": run.schedule_id,
        "workflowRunId": run.workflow_run_id,
        "repositoryRevision": repository_revision(&options.project_root).await,
        "replayOf": run.replay_of,
        "replayMode": run.replay_mode,
        "context": context,
        "contextHash": context.as_deref().map(content_hash),
        "unenforcedAccepted": missing,
        "enforcement": runtime.claims(),
        "grantsUsed": if replay {
            passed_env.iter().map(|(name, _)| format!("env:{name}")).collect::<Vec<_>>()
        } else {
            agent.grants.keys().cloned().collect::<Vec<_>>()
        },
        "envPassed": passed_env.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>(),
        "envWithheld": withheld_env,
        "matchedRules": built.as_ref().map(|b| b.matched_rules.clone()).unwrap_or_default(),
        "matchedSkills": built.as_ref().map(|b| b.matched_skills.clone()).unwrap_or_default(),
        "contextBudget": built.as_ref().map(|b| b.budget.clone()).unwrap_or(serde_json::Value::Null),
    });
    runs::store_snapshot(pool, &fence, &snapshot, workdir.to_string_lossy().as_ref()).await?;
    if beat.lost() {
        // A newer claim owns the run: start nothing.
        return Err(Error::StaleWorker(run.id.clone()));
    }
    runs::transition_fenced(pool, &fence, RunState::Running, "started").await?;

    let token = runs::issue_token(pool, &fence).await?;
    let mut process = tokio::process::Command::new(&command.program);
    process
        .args(&command.args)
        .current_dir(&workdir)
        .env_clear()
        .envs(
            PASSED_ENV
                .iter()
                .filter_map(|name| std::env::var(name).ok().map(|value| (*name, value))),
        )
        // Granted variables of this environment (SPEC-05 X16).
        .envs(
            passed_env
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_str())),
        )
        .envs(
            command
                .env
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_str())),
        )
        .env("AX_RUN_ID", &run.id)
        // The run's identity (SPEC-05 X12): only its hash is stored, and it
        // stops counting when the run ends.
        .env(crate::gate::TOKEN_VAR, &token)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    process.process_group(0);
    let mut child = match process.spawn() {
        Ok(child) => child,
        Err(error) => {
            let message = format!("cannot start {}: {error}", command.program);
            return finish(
                registry,
                &run,
                &agent,
                RunState::Failed,
                &message,
                None,
                Produced::default(),
            )
            .await;
        }
    };
    let mut group = Group::new(&child, &run.id);
    let pid = group.pid;
    // The prompt and the context reach the runtime on standard input, which
    // is then closed. A runtime that stops reading does not block the run.
    if let Some(mut input) = child.stdin.take() {
        let text = std::mem::take(&mut command.stdin);
        tokio::spawn(async move {
            use tokio::io::AsyncWriteExt;
            let _ = input.write_all(text.as_bytes()).await;
            let _ = input.shutdown().await;
        });
    }
    if let Some(pid) = pid {
        // So that recovery after a crash of this process can stop the group.
        runs::record_group(pool, &fence, pid).await?;
    }
    // Log lines go to one writer that stores them in batches (SPEC-05 X8). A
    // batch that cannot be stored fails the run: lines are never dropped.
    let (lines_tx, lines_rx) = tokio::sync::mpsc::channel::<(String, String)>(4096);
    let log_failed = std::sync::Arc::new(std::sync::OnceLock::<String>::new());
    let writer = tokio::spawn(write_logs(
        pool.clone(),
        fence.clone(),
        lines_rx,
        log_failed.clone(),
    ));
    let reader = |stream: &'static str,
                  lines: Option<Box<dyn tokio::io::AsyncRead + Send + Unpin>>| {
        let sink = lines_tx.clone();
        tokio::spawn(async move {
            let mut collected = String::new();
            let Some(source) = lines else {
                return collected;
            };
            let mut lines = BufReader::new(source).lines();
            // A private key printed over many lines is redacted whole; each
            // line on its own does not show it is part of one (SPEC-05 X1).
            let mut key_block = ax_utils::redact::KeyBlockLines::default();
            while let Ok(Some(line)) = lines.next_line().await {
                // The collected text stays as printed, in memory only: the
                // runtime's cost is read from it, and it is redacted whole
                // before it is stored or shown.
                if collected.len() < MAX_OUTPUT {
                    collected.push_str(&line);
                    collected.push('\n');
                }
                // When the writer has stopped, the run is failing already; the
                // pipe is still read so the runtime is not blocked.
                let _ = sink.send((stream.to_string(), key_block.line(&line))).await;
            }
            collected
        })
    };
    let stdout = reader("stdout", child.stdout.take().map(|s| Box::new(s) as _));
    let stderr = reader("stderr", child.stderr.take().map(|s| Box::new(s) as _));
    drop(lines_tx);

    let limit = [
        agent.merged.execution_policy.timeout_secs,
        agent.merged.budget.max_duration_secs,
    ]
    .into_iter()
    .flatten()
    .min()
    .map(Duration::from_secs)
    .unwrap_or(options.default_timeout);
    let deadline = tokio::time::Instant::now() + limit;
    // The module is read again every few seconds: turning it off stops the run.
    let module_every =
        (Duration::from_secs(2).as_millis() / options.poll.as_millis().max(1)).max(1);
    let mut polls: u128 = 0;
    let (state, message, exit_code) = loop {
        tokio::select! {
            status = child.wait() => {
                break match status {
                    Ok(status) if status.success() => (RunState::Completed, "completed".to_string(), status.code()),
                    Ok(status) => (RunState::Failed, format!("the runtime exited with {status}"), status.code()),
                    Err(error) => (RunState::Failed, format!("waiting for the runtime failed: {error}"), None),
                };
            }
            _ = tokio::time::sleep(options.poll) => {
                if tokio::time::Instant::now() >= deadline {
                    group.stop(&mut child, options.kill_grace).await;
                    break (RunState::TimedOut, format!("stopped after {} seconds", limit.as_secs()), None);
                }
                polls += 1;
                if polls.is_multiple_of(module_every) {
                    if let Err(error) = registry.require(crate::settings::Access::Execute) {
                        group.stop(&mut child, options.kill_grace).await;
                        let message = format!("stopped: {error}");
                        // Running -> cancelling -> cancelled, like a person's cancel. A host
                        // that saw the switch first may have moved it to cancelling already.
                        if let Err(error) = runs::transition_fenced(pool, &fence, RunState::Cancelling, &message).await {
                            if runs::get_run(pool, &run.id).await?.state != RunState::Cancelling {
                                return Err(error);
                            }
                        }
                        break (RunState::Cancelled, message, None);
                    }
                }
                // A read that fails (a busy database) is tried again at the next poll.
                if let Ok(current) = runs::get_run(pool, &run.id).await {
                    if current.state == RunState::Cancelling {
                        group.stop(&mut child, options.kill_grace).await;
                        break (RunState::Cancelled, "cancelled".to_string(), None);
                    }
                }
                if beat.lost() {
                    // Another claim owns the run now. Stop, and write nothing more.
                    group.stop(&mut child, options.kill_grace).await;
                    return Err(Error::StaleWorker(run.id.clone()));
                }
                if let Some(error) = log_failed.get() {
                    group.stop(&mut child, options.kill_grace).await;
                    break (RunState::Failed, format!("log store failed: {error}"), None);
                }
            }
        }
    };
    // The run has ended: whatever it left in its process group goes too, so a
    // background process cannot keep the run's output open forever.
    group.stop(&mut child, options.kill_grace).await;
    let collect = if std::env::var_os("AX_PROBE_NO_JOB").is_some() {
        Duration::from_millis(1)
    } else {
        Duration::from_secs(10)
    };
    let output = tokio::time::timeout(collect, stdout)
        .await
        .ok()
        .and_then(|joined| joined.ok())
        .unwrap_or_default();
    let errors = tokio::time::timeout(collect, stderr)
        .await
        .ok()
        .and_then(|joined| joined.ok())
        .unwrap_or_default();
    // Every line is stored before the run is: the writer ends once both
    // readers have.
    let (state, message) = match tokio::time::timeout(collect, writer).await {
        Ok(Ok(Ok(()))) => (state, message),
        Ok(Ok(Err(true))) => return Err(Error::StaleWorker(run.id.clone())),
        Ok(Ok(Err(false))) if message.starts_with("log store failed") => (state, message),
        Ok(Ok(Err(false))) => (
            RunState::Failed,
            format!(
                "log store failed: {}",
                log_failed.get().map(String::as_str).unwrap_or_default()
            ),
        ),
        Ok(Err(error)) => (RunState::Failed, format!("log store failed: {error}")),
        Err(_) => (
            RunState::Failed,
            "log store failed: the log writer did not finish".to_string(),
        ),
    };
    // The vendor's output, read for its answer, cost, turns and session
    // (SPEC-06 V5). The raw stdout is already in the logs; the stored output
    // is the answer when there is one, else the stdout as before.
    let normalized = runtime.normalize_output(&output).unwrap_or_default();
    let cost = normalized
        .cost_usd
        .or_else(|| runtime.usage(&output).ok().and_then(|usage| usage.cost_usd));
    let produced = Produced {
        output: Some(normalized.result.unwrap_or(output)),
        cost_usd: cost,
        turns: normalized.turns.and_then(|turns| i64::try_from(turns).ok()),
        vendor_session: normalized.session_id,
    };
    // The failure detail is a line of stderr: redacted as a whole first, so a
    // line of a key block is never shown on its own.
    let errors = ax_utils::redact::redact_text(&errors);
    let detail = if state == RunState::Failed
        && !message.starts_with("log store failed")
        && !errors.trim().is_empty()
    {
        format!(
            "{message}: {}",
            errors.trim().lines().last().unwrap_or_default()
        )
    } else {
        message
    };
    finish(
        registry,
        &run,
        &agent,
        state,
        &detail,
        exit_code.map(i64::from),
        produced,
    )
    .await
}

/// What a finished process produced, as the run stores it.
#[derive(Default)]
struct Produced {
    output: Option<String>,
    cost_usd: Option<f64>,
    turns: Option<i64>,
    vendor_session: Option<String>,
}

/// Store a run's log lines in batches: whatever came within 500 ms of a
/// batch's first line, or sooner once 200 lines wait, but never two stores
/// within 250 ms (SPEC.md "Log writes": at most 1 transaction per 250 ms per
/// run). A batch holds at most 5,000 lines; past that the reader waits (the
/// channel is bounded), so no line is dropped. On a failed store the failure
/// is set in `failed` and the writer stops: `Err(true)` when the worker lost
/// its run, `Err(false)` otherwise.
async fn write_logs(
    pool: sqlx::SqlitePool,
    fence: runs::Fence,
    mut lines: tokio::sync::mpsc::Receiver<(String, String)>,
    failed: std::sync::Arc<std::sync::OnceLock<String>>,
) -> std::result::Result<(), bool> {
    const BATCH: usize = 200;
    const MAX_BATCH: usize = 5_000;
    const MIN_GAP: Duration = Duration::from_millis(250);
    let mut batch = Vec::with_capacity(BATCH);
    let mut last_store: Option<tokio::time::Instant> = None;
    loop {
        let Some(first) = lines.recv().await else {
            return Ok(());
        };
        batch.push(first);
        let flush_by = tokio::time::Instant::now() + Duration::from_millis(500);
        let earliest = last_store.map(|at| at + MIN_GAP);
        let mut open = true;
        while batch.len() < MAX_BATCH {
            // A full batch goes as soon as the gap allows; a short one at
            // its flush time (or after the gap, when that is later).
            let deadline = if batch.len() >= BATCH {
                match earliest {
                    Some(at) if at > tokio::time::Instant::now() => at,
                    _ => break,
                }
            } else {
                earliest.map_or(flush_by, |at| at.max(flush_by))
            };
            match tokio::time::timeout_at(deadline, lines.recv()).await {
                Ok(Some(line)) => batch.push(line),
                Ok(None) => {
                    open = false;
                    break;
                }
                Err(_) => break,
            }
        }
        // Also the last batch and a batch at its maximum keep the gap.
        if let Some(at) = earliest {
            tokio::time::sleep_until(at).await;
        }
        last_store = Some(tokio::time::Instant::now());
        if let Err(error) = runs::append_logs(&pool, &fence, &batch).await {
            let stale = matches!(error, Error::StaleWorker(_));
            let _ = failed.set(error.to_string());
            return Err(stale);
        }
        batch.clear();
        if !open {
            return Ok(());
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn finish(
    registry: &Registry,
    run: &Run,
    agent: &ResolvedAgent,
    state: RunState,
    message: &str,
    exit_code: Option<i64>,
    produced: Produced,
) -> Result<Run> {
    let cost = produced.cost_usd;
    let pool = registry
        .project()
        .ok_or_else(|| Error::Invalid("no project store".into()))?;
    let fence = runs::Fence::of(run)?;
    let over_budget = matches!(
        (cost, agent.merged.budget.max_cost_usd),
        (Some(cost), Some(limit)) if cost > limit
    );
    let state = if state == RunState::Completed && over_budget {
        RunState::BudgetExceeded
    } else {
        state
    };
    let retries = agent.merged.execution_policy.max_retries.unwrap_or(0) as i64;
    // No retry is queued while the module is off.
    let may_retry = registry.require(crate::settings::Access::Execute).is_ok();
    // A failed or timed-out attempt with retries left is queued again in the
    // transaction that stores its end, so a workflow tick never reads it as
    // `failed` (SPEC-10 U6). Exponential backoff: 10 s, 20 s, 40 s, capped
    // at 10 minutes.
    let retry = (run.attempt <= retries && may_retry).then(|| runs::Requeue {
        reason: format!("attempt {} failed", run.attempt),
        delay_ms: (10_000_i64 << (run.attempt - 1).clamp(0, 6)).min(600_000),
        machine: registry.module().machine,
    });
    // One transaction; a cancel that came first wins (SPEC-05 X3).
    let (finished, state) = runs::finish_or_retry(
        pool,
        &fence,
        runs::Outcome {
            state,
            message: message.to_string(),
            exit_code,
            output: produced.output,
            cost_usd: cost,
            turns: produced.turns,
            vendor_session: produced.vendor_session,
        },
        retry,
    )
    .await?;
    if matches!(
        state,
        RunState::Completed | RunState::Failed | RunState::TimedOut
    ) {
        let kind = if state == RunState::Completed {
            "run.completed"
        } else {
            "run.failed"
        };
        let event = crate::events::NewEvent {
            r#type: kind.into(),
            source: "ax".into(),
            payload: serde_json::json!({
                "runId": run.id, "agent": run.agent_id, "state": state.as_str(), "attempt": run.attempt,
            }),
            dedupe_key: Some(format!("{kind}:{}:{}", run.id, run.attempt)),
            causation_run: Some(run.id.clone()),
        };
        // The run's result is stored already; a lost event must not undo it.
        let _ = crate::events::emit(pool, event).await;
    }
    Ok(finished)
}

/// Claim one queued run and execute it. `None` when nothing is queued.
pub async fn work_once(
    registry: &Registry,
    options: &ExecOptions,
    runtime: Option<&dyn VendorAdapter>,
) -> Result<Option<Run>> {
    let pool = registry
        .project()
        .ok_or_else(|| Error::Invalid("no project store is open".into()))?;
    if !options.enabled {
        return Ok(None);
    }
    let module = registry.require(crate::settings::Access::Execute)?;
    crate::service::require_primary(registry).await?;
    runs::cancel_stale_queued(pool, module.enabled_at).await?;
    // The machine's maximum, lowered by the project, counts every active run,
    // inside the claim itself.
    let lease_ms = options.lease.as_millis() as i64;
    let max = Some(i64::from(module.max_concurrency));
    let Some(run) = runs::claim_next_within(pool, &options.worker, lease_ms, max).await? else {
        return Ok(None);
    };
    if let Some(runtime) = runtime {
        return execute(registry, run, runtime, options).await.map(Some);
    }
    let own = match run.vendor.as_deref() {
        Some(vendor) => runtime_for(vendor),
        None => Err(Error::Invalid("the agent names no vendor".into())),
    };
    match own {
        Ok(runtime) => execute(registry, run, runtime.as_ref(), options)
            .await
            .map(Some),
        Err(error) => fail(registry, &run, &format!("blocked: {error}"))
            .await
            .map(Some),
    }
}

/// A run an interface starts (SPEC-12 V9): a manual run, or a replay.
pub enum Start {
    /// `ax agent run`, MCP `runStart`: see [`runs::start_manual`].
    Manual(Box<runs::NewRun>),
    /// `ax run replay`, MCP `runReplay`: see [`runs::replay`].
    Replay {
        id: String,
        mode: String,
        vendor: Option<String>,
        /// The person who asks accepts what the runtime cannot enforce, for
        /// this replay only (`--accept-unenforced`, remote `acceptUnenforced`).
        accept_unenforced: bool,
    },
}

/// Where a started run goes when it is queued: executed here to its end
/// (`ax agent run` and `ax run replay` without `--no-wait`).
pub struct Here {
    pub options: ExecOptions,
    /// The machine's concurrency limit, counted inside the claim.
    pub max_concurrency: Option<i64>,
    /// Said after a missing runtime: how to name one.
    pub no_runtime_hint: &'static str,
}

/// How a started run ended.
pub enum Started {
    /// Stored (and, with [`Here`], executed here to its end when it was queued).
    Run(Run),
    /// Every worker slot was taken: it stays queued for the service.
    Queued { run: Run, why: String },
}

/// Stores the run, and with `here` executes a queued one in this process.
pub async fn start(
    registry: &Registry,
    start: Start,
    actor: &str,
    here: Option<Here>,
) -> Result<Started> {
    // A run executed here runs on a Primary only; refused before anything
    // is stored (review 12 RD-2). Queued without `here`, the run waits for
    // the service, which checks the same.
    if here.is_some() {
        crate::service::require_primary(registry).await?;
    }
    let run = match start {
        Start::Manual(new) => runs::start_manual(registry, *new, actor).await?,
        Start::Replay {
            id,
            mode,
            vendor,
            accept_unenforced,
        } => {
            Box::pin(runs::replay_accepting(
                registry,
                &id,
                &mode,
                vendor,
                accept_unenforced,
                actor,
            ))
            .await?
        }
    };
    let Some(here) = here else {
        return Ok(Started::Run(run));
    };
    if run.state != RunState::Queued {
        return Ok(Started::Run(run));
    }
    let pool = registry
        .project()
        .ok_or_else(|| Error::Invalid("no project store is open".into()))?;
    // Refuse before the claim, so a run without a runtime is not left preparing.
    let runtime = runtime_for(run.vendor.as_deref().unwrap_or(""))
        .map_err(|error| Error::Request(format!("{error}. {}", here.no_runtime_hint)))?;
    let lease = here.options.lease.as_millis() as i64;
    // The limit is counted inside the claim, so another process cannot take the same slot.
    match runs::claim_within(
        pool,
        &run.id,
        &here.options.worker,
        lease,
        here.max_concurrency,
    )
    .await
    {
        Ok(claimed) => Box::pin(execute(registry, claimed, runtime.as_ref(), &here.options))
            .await
            .map(Started::Run),
        Err(Error::AtCapacity(why)) => Ok(Started::Queued { run, why }),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod workspace_tests {
    use super::*;

    async fn git(root: &Path, args: &[&str]) -> String {
        let output = tokio::process::Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(args)
            .output()
            .await
            .unwrap();
        assert!(output.status.success(), "git {args:?}");
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    #[tokio::test]
    async fn a_workspace_is_a_worktree_at_its_base_and_never_over_other_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir_all(&root).unwrap();
        git(&root, &["init", "-q", "."]).await;
        // Windows runners convert line endings on checkout (core.autocrlf);
        // this test compares the bytes of the base commit.
        git(&root, &["config", "core.autocrlf", "false"]).await;
        std::fs::write(root.join("a.txt"), "one\n").unwrap();
        git(&root, &["add", "-A"]).await;
        git(&root, &["commit", "-q", "-m", "first"]).await;
        let base = git(&root, &["rev-parse", "HEAD"]).await;
        std::fs::write(root.join("a.txt"), "two\n").unwrap();
        git(&root, &["commit", "-q", "-am", "second"]).await;

        let target = dir.path().join("ws");
        let made = prepare_workspace(
            &root,
            &Workspace {
                path: target.clone(),
                base: Some(base.clone()),
            },
        )
        .await
        .unwrap();
        assert_eq!(made, target);
        assert_eq!(
            std::fs::read_to_string(target.join("a.txt")).unwrap(),
            "one\n"
        );
        assert_eq!(git(&target, &["rev-parse", "HEAD"]).await, base);

        // A folder that holds something, an unknown commit and a relative path are refused.
        let again = prepare_workspace(
            &root,
            &Workspace {
                path: target.clone(),
                base: None,
            },
        )
        .await
        .unwrap_err();
        assert!(again.contains("not empty"), "{again}");
        let unknown = prepare_workspace(
            &root,
            &Workspace {
                path: dir.path().join("ws2"),
                base: Some("--upload-pack=x".into()),
            },
        )
        .await
        .unwrap_err();
        assert!(unknown.contains("not in this repository"), "{unknown}");
        assert!(!dir.path().join("ws2").exists());
        let relative = prepare_workspace(
            &root,
            &Workspace {
                path: PathBuf::from("ws3"),
                base: None,
            },
        )
        .await
        .unwrap_err();
        assert!(relative.contains("absolute"), "{relative}");
    }
}

//! Vendor adapters: turn a resolved agent into a vendor's own configuration
//! and back, and say plainly what a vendor file cannot hold.

use crate::error::{Error, Result};
use crate::exec::{CommandSpec, Enforced};
use crate::model::{AgentDefinition, BudgetPatch, ToolsPatch};
use crate::resolve::ResolvedAgent;
use crate::validate::valid_id;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The capability matrix, one entry per vendor. Every cell starts as
/// `not_verified` and changes only with a named source.
pub const MATRIX_JSON: &str = include_str!("../data/vendor-capabilities.json");

/// The capability matrix as JSON.
pub fn matrix() -> Result<serde_json::Value> {
    serde_json::from_str(MATRIX_JSON).map_err(|error| Error::Storage(error.to_string()))
}

/// The matrix entry of one vendor.
pub fn matrix_entry(vendor: &str) -> Result<serde_json::Value> {
    matrix()?["vendors"]
        .as_array()
        .and_then(|vendors| vendors.iter().find(|entry| entry["id"] == vendor))
        .cloned()
        .ok_or_else(|| Error::not_found("vendor", vendor.to_string()))
}

/// The label of a control that the vendor applies and no recorded run has
/// shown yet (SPEC-06 V4).
pub const CLAIMED: &str = "claimed, not verified";

/// Whether a source has one of the two accepted forms (SPEC-06 V3): a
/// documentation URL (`https://…`) or a recorded run
/// (`run:<evidence file>#<anchor>`).
fn is_source(text: &str) -> bool {
    if let Some(rest) = text.strip_prefix("https://") {
        return rest.len() > 3 && !rest.contains(char::is_whitespace);
    }
    if let Some(rest) = text.strip_prefix("run:") {
        return match rest.split_once('#') {
            Some((file, anchor)) => {
                !file.is_empty() && !anchor.is_empty() && !rest.contains(char::is_whitespace)
            }
            None => false,
        };
    }
    false
}

/// The schema of the capability matrix (SPEC-06 V3). Returns every problem;
/// an empty list means the matrix holds.
///
/// - Every vendor has a cell for every capability, and a cell is exactly
///   `{state, source}` with one of the six states.
/// - A `supported` or `partial` cell needs a source of an accepted form. Any
///   other cell's source is that, or null: no free text.
/// - A vendor-level `configuration` or `runtime` is one of the six states,
///   and is `supported` or `partial` only when one of its cells is.
/// - An `enforcement` label is `claimed, not verified`, or `verified by `
///   and a source of an accepted form.
pub fn check_matrix(matrix: &serde_json::Value) -> Vec<String> {
    let mut problems = Vec::new();
    let states: Vec<&str> = matrix["states"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|state| state.as_str())
        .collect();
    let expected = [
        "supported",
        "partial",
        "export_only",
        "runtime_unavailable",
        "unsupported",
        "not_verified",
    ];
    if states != expected {
        problems.push(format!("the states are {states:?}, not the six of SPEC-06"));
    }
    let capabilities: Vec<&str> = matrix["capabilities"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|name| name.as_str())
        .collect();
    let claims = |state: &str| state == "supported" || state == "partial";
    let Some(vendors) = matrix["vendors"].as_array() else {
        problems.push("the matrix has no vendors".into());
        return problems;
    };
    for entry in vendors {
        let id = entry["id"].as_str().unwrap_or("<no id>");
        let cells = entry["capabilities"].as_object();
        let mut any_claim = false;
        for name in &capabilities {
            let Some(cell) = cells.and_then(|cells| cells.get(*name)) else {
                problems.push(format!("{id} {name}: no cell"));
                continue;
            };
            let keys: Vec<&String> = cell
                .as_object()
                .map(|o| o.keys().collect())
                .unwrap_or_default();
            if keys.len() != 2 || !keys.iter().all(|k| *k == "state" || *k == "source") {
                problems.push(format!("{id} {name}: a cell is exactly {{state, source}}"));
            }
            let state = cell["state"].as_str().unwrap_or("");
            if !expected.contains(&state) {
                problems.push(format!(
                    "{id} {name}: {state:?} is not one of the six states"
                ));
            }
            let source = &cell["source"];
            let proper = source.as_str().is_some_and(is_source);
            if claims(state) {
                any_claim = true;
                if !proper {
                    problems.push(format!(
                        "{id} {name}: a {state} cell needs a source that is https://… or run:<file>#<anchor>, not {source}"
                    ));
                }
            } else if !source.is_null() && !proper {
                problems.push(format!(
                    "{id} {name}: a source is https://…, run:<file>#<anchor> or null, not {source}"
                ));
            }
        }
        if let Some(cells) = cells {
            for name in cells.keys() {
                if !capabilities.contains(&name.as_str()) {
                    problems.push(format!("{id} {name}: not a capability of the matrix"));
                }
            }
        }
        for level in ["configuration", "runtime"] {
            let state = entry[level].as_str().unwrap_or("");
            if !expected.contains(&state) {
                problems.push(format!(
                    "{id} {level}: {state:?} is not one of the six states"
                ));
            } else if claims(state) && !any_claim {
                problems.push(format!(
                    "{id} {level}: {state} while none of its cells is supported or partial"
                ));
            }
        }
        if let Some(labels) = entry.get("enforcement") {
            for (control, label) in labels.as_object().into_iter().flatten() {
                let text = label.as_str().unwrap_or("");
                let verified = text.strip_prefix("verified by ").is_some_and(is_source);
                if text != CLAIMED && !verified {
                    problems.push(format!(
                        "{id} enforcement {control}: {label} is neither `{CLAIMED}` nor `verified by` a source"
                    ));
                }
            }
        }
    }
    problems
}

/// A property of the agent that the vendor file does not carry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Dropped {
    pub field: String,
    pub reason: String,
}

/// What an export leaves out. Nothing is dropped without a line here.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompatibilityReport {
    pub vendor: String,
    pub agent: String,
    pub dropped: Vec<Dropped>,
    /// What ax checks only after the run, by the labels of
    /// [`crate::exec::unenforced`]: the per-run cost cap as
    /// `cost cap (post-hoc)` when the agent sets `budget.maxCostUsd`
    /// (SPEC-11 U4).
    pub unenforced: Vec<String>,
}

/// One generated vendor file, relative to the project root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportFile {
    pub path: PathBuf,
    pub content: String,
    pub report: CompatibilityReport,
}

/// What was found of a vendor on this machine and in this project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detection {
    pub vendor: String,
    pub configured: bool,
    /// The CLI that was found: its binary, or for an npm install its script.
    pub executable: Option<PathBuf>,
    /// `unknown` when the version command failed (see `version_error`).
    pub version: Option<String>,
    /// Whether the ax-installer catalog knows how to find this CLI.
    pub in_catalog: bool,
    /// The program that starts the CLI when it is not `executable` itself
    /// (`node` for an npm install).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launcher: Option<PathBuf>,
    /// Why the version command failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version_error: Option<String>,
    /// Why there is no executable or no version, when it is not a failure:
    /// `not in the catalog`, or no documented version command.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// The operations of a vendor adapter (SPEC-06 V1, old D8), in the order the
/// trait declares them.
pub const OPERATIONS: [&str; 12] = [
    "detect",
    "version",
    "capabilities",
    "validate",
    "import",
    "export",
    "availability",
    "execute",
    "cancel",
    "normalizeOutput",
    "usage",
    "continueSession",
];

/// The answer of an operation the adapter does not have.
fn unsupported<T>(vendor: &str, operation: &str) -> Result<T> {
    Err(Error::Unsupported(
        format!("{operation} for vendor {vendor}"),
        "the adapter does not have this operation".into(),
    ))
}

/// Whether a vendor can run an agent on this machine now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Availability {
    pub available: bool,
    /// Why not, when it is not available.
    pub reason: Option<String>,
}

/// How a run of the vendor is stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CancelMethod {
    /// SIGTERM, a grace period, then SIGKILL to the process group (a job
    /// object on Windows): the executor's own stop (SPEC-05 X7).
    ProcessGroup,
}

/// What a vendor's output says (SPEC-06 V5). Every field is optional: `None`
/// is unknown, never empty or zero.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NormalizedOutput {
    /// The answer of the run, without the vendor's wrapping.
    pub result: Option<String>,
    /// The vendor's session id, to continue the session.
    pub session_id: Option<String>,
    /// The cost the vendor reported.
    pub cost_usd: Option<f64>,
    /// The turns the vendor reported.
    pub turns: Option<u64>,
}

/// What a run used, as the vendor reports it.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub cost_usd: Option<f64>,
    pub turns: Option<u64>,
}

/// One vendor: everything ax does with it goes through this trait. Each
/// operation a vendor does not have returns [`Error::Unsupported`], never a
/// silent no-op; an adapter implements only what it really does.
pub trait VendorAdapter: Send + Sync {
    /// The vendor id used in definitions and in the matrix.
    fn id(&self) -> &str;
    /// What this vendor enforces on this worker. An instruction to the agent
    /// never counts as enforcement; the default enforces nothing.
    fn enforced(&self) -> Enforced {
        Enforced::default()
    }
    /// Whether the project has the vendor's configuration folder. Not one of
    /// the twelve operations: `detect` and `detect_all` use it.
    fn configured(&self, _project_root: &Path) -> bool {
        false
    }
    /// The controls this vendor applies itself, each with how far that is
    /// shown: `{"tools": "claimed, not verified"}`. Not one of the twelve
    /// operations; a run's snapshot records it. Empty by default.
    fn claims(&self) -> serde_json::Value {
        serde_json::json!({})
    }
    /// Look for the vendor's configuration folder and executable.
    fn detect(&self, _project_root: &Path) -> Result<Detection> {
        unsupported(self.id(), "detect")
    }
    /// The version of the installed vendor.
    fn version(&self) -> Result<String> {
        unsupported(self.id(), "version")
    }
    /// The vendor's row of the capability matrix.
    fn capabilities(&self) -> Result<serde_json::Value> {
        unsupported(self.id(), "capabilities")
    }
    /// Check that a vendor file is well formed.
    fn validate(&self, _text: &str) -> Result<()> {
        unsupported(self.id(), "validate")
    }
    /// Read a vendor file into a draft definition.
    fn import(&self, _text: &str) -> Result<AgentDefinition> {
        unsupported(self.id(), "import")
    }
    /// Render a resolved agent as the vendor's file.
    fn export(&self, _agent: &ResolvedAgent) -> Result<ExportFile> {
        unsupported(self.id(), "export")
    }
    /// Whether the vendor can run an agent here now.
    fn availability(&self) -> Result<Availability> {
        unsupported(self.id(), "availability")
    }
    /// The command for one run. The prompt goes to standard input, never to
    /// argv or the environment (SPEC-05 X6).
    fn execute(&self, _agent: &ResolvedAgent, _prompt: &str) -> Result<CommandSpec> {
        unsupported(self.id(), "execute")
    }
    /// How a run of this vendor is stopped.
    fn cancel(&self) -> Result<CancelMethod> {
        unsupported(self.id(), "cancel")
    }
    /// The answer and session in the vendor's output.
    fn normalize_output(&self, _stdout: &str) -> Result<NormalizedOutput> {
        unsupported(self.id(), "normalizeOutput")
    }
    /// The cost and turns the vendor reported in its output.
    fn usage(&self, _stdout: &str) -> Result<Usage> {
        unsupported(self.id(), "usage")
    }
    /// The command that continues a vendor session with a new prompt.
    fn continue_session(
        &self,
        _agent: &ResolvedAgent,
        _session_id: &str,
        _prompt: &str,
    ) -> Result<CommandSpec> {
        unsupported(self.id(), "continueSession")
    }
}

/// The adapter of a vendor. Only vendors with a verified format have one.
pub fn adapter(vendor: &str) -> Result<Box<dyn VendorAdapter>> {
    match vendor {
        "claude" => Ok(Box::new(ClaudeCode)),
        other => {
            matrix_entry(other)?;
            Err(Error::Unsupported(
                format!("vendor {other}"),
                "its agent format is not verified, so there is no adapter".into(),
            ))
        }
    }
}

/// The vendors that have an adapter.
pub fn adapters() -> Vec<Box<dyn VendorAdapter>> {
    vec![Box::new(ClaudeCode)]
}

/// The note of a vendor that the ax-installer catalog does not list.
pub const NOT_IN_CATALOG: &str = "not in the catalog";

/// How long a version command may run before it is stopped.
const VERSION_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Detects one CLI through the ax-installer catalog (SPEC-06 V2). It never
/// fails: what could not be found or run is in the result.
pub fn detect_cli(id: &str) -> Detection {
    let mut found = Detection {
        vendor: id.to_string(),
        configured: false,
        executable: None,
        version: None,
        in_catalog: false,
        launcher: None,
        version_error: None,
        note: None,
    };
    let Some(entry) = ax_installer::cli_catalog::catalog_entry(id) else {
        found.note = Some(NOT_IN_CATALOG.into());
        return found;
    };
    found.in_catalog = true;
    let spawn = if adapter(id).is_ok() {
        // A vendor with an adapter is reported as its runs start it: the
        // command spec names the bare binary, so the child takes the first one
        // on PATH. The catalog would prefer an npm install, which can be
        // another version than the one that runs.
        match run_program(entry.bin) {
            Some(program) => ax_installer::cli_catalog::CliSpawn {
                program,
                args_prefix: Vec::new(),
                extra_env: Default::default(),
            },
            None => return found,
        }
    } else {
        match ax_installer::cli_catalog::resolve_cli_spawn(id) {
            Ok(spawn) => spawn,
            Err(_) => return found,
        }
    };
    match spawn.args_prefix.first() {
        Some(script) => {
            found.executable = Some(PathBuf::from(script));
            found.launcher = Some(spawn.program.clone());
        }
        None => found.executable = Some(spawn.program.clone()),
    }
    let Some(version_args) = entry.version_args else {
        found.note = Some("the catalog has no documented version command for this CLI".into());
        return found;
    };
    match run_version(&spawn, version_args) {
        Ok(version) => found.version = Some(version),
        Err(error) => {
            found.version = Some("unknown".into());
            found.version_error = Some(error);
        }
    }
    found
}

/// Whether the command a run of `id` starts is found on PATH: the
/// `installed` of the vendors readiness for a vendor with an adapter, without
/// its version command (review 08-2: the preview's readiness). `None` when
/// the catalog names no command for `id` (a runtime registered in process).
pub fn command_found(id: &str) -> Option<bool> {
    ax_installer::cli_catalog::catalog_entry(id).map(|entry| run_program(entry.bin).is_some())
}

/// The program a run of an adapter's vendor starts: the first `bin` on PATH,
/// as the operating system finds it for the child, which inherits PATH.
fn run_program(bin: &str) -> Option<PathBuf> {
    // On Windows, `Command` appends `.exe` to a bare name and does not try
    // PATHEXT, so a `.cmd` shim is not what a run starts (untested here).
    let name = if cfg!(windows) {
        format!("{bin}.exe")
    } else {
        bin.to_string()
    };
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .map(|folder| folder.join(&name))
        .find(|candidate| candidate.is_file())
}

/// Every CLI the catalog lists, then every matrix vendor it does not list.
pub fn detect_all(project_root: &Path) -> Result<Vec<Detection>> {
    let mut found: Vec<Detection> = ax_installer::cli_catalog::catalog()
        .iter()
        .map(|entry| detect_cli(entry.id))
        .collect();
    let matrix = matrix()?;
    for vendor in matrix["vendors"].as_array().into_iter().flatten() {
        let Some(id) = vendor["id"].as_str() else {
            continue;
        };
        if !found.iter().any(|detection| detection.vendor == id) {
            found.push(detect_cli(id));
        }
    }
    for detection in &mut found {
        if let Ok(adapter) = adapter(&detection.vendor) {
            detection.configured = adapter.configured(project_root);
        }
    }
    Ok(found)
}

/// The runtimes ax can run that are found on this machine: each adapter's
/// detection, kept when it found an executable. `ax worker status` and the
/// remote `workers` action list these. It runs version commands, so it blocks
/// for up to their time limit.
pub fn detect_runtimes(root: &Path) -> Result<Vec<Detection>> {
    Ok(adapters()
        .iter()
        .map(|adapter| adapter.detect(root))
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .filter(|detection| detection.executable.is_some())
        .collect())
}

/// The version commands running now, and whether detection was stopped.
struct LiveChecks {
    /// The process groups; on Unix a group's id is its leader's pid.
    leaders: std::collections::BTreeSet<u32>,
    stopped: bool,
}

static LIVE_CHECKS: std::sync::Mutex<LiveChecks> = std::sync::Mutex::new(LiveChecks {
    leaders: std::collections::BTreeSet::new(),
    stopped: false,
});

fn live_checks() -> std::sync::MutexGuard<'static, LiveChecks> {
    LIVE_CHECKS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

const STOPPED: &str = "detection was stopped; the version command was not run";

/// A version command in [`LIVE_CHECKS`] for as long as `run_version` runs it.
struct LiveCheck(u32);

impl LiveCheck {
    /// Registers a started command, unless detection was stopped meanwhile.
    /// The check and the insert share the lock with `stop_version_checks`, so
    /// a command is either registered before the stop (and killed by it) or
    /// refused here.
    fn new(leader: u32) -> Option<Self> {
        let mut live = live_checks();
        if live.stopped {
            return None;
        }
        live.leaders.insert(leader);
        Some(Self(leader))
    }
}

impl Drop for LiveCheck {
    fn drop(&mut self) {
        live_checks().leaders.remove(&self.0);
    }
}

/// Stops detection for the rest of this process: kills every version command
/// still running, with all it started, and makes every later version command
/// fail without starting. Returns how many commands were killed.
///
/// A version command runs in its own process group, so a Ctrl-C at the
/// terminal does not reach it: whoever stops on a signal while detection may
/// run (`ax vendor detect`, `ax worker status`/`list`, and `ax mcp remote
/// serve` for its `vendors` and `workers` actions) calls this. Only Unix has
/// process groups; elsewhere nothing is killed and the count is 0, but later
/// commands are still refused.
pub fn stop_version_checks() -> usize {
    let mut live = live_checks();
    live.stopped = true;
    if !cfg!(unix) {
        return 0;
    }
    for leader in &live.leaders {
        ax_utils::group::kill_group(*leader);
    }
    live.leaders.len()
}

/// Runs a version command with no input and a time limit, and returns the
/// first line it prints. The command runs in its own process group: when it
/// ends, anything it left behind that still holds its output gets a moment to
/// finish and is then stopped with the group, as is the whole group at the
/// limit. On Windows only the command itself is stopped (not tested there).
fn run_version(
    spawn: &ax_installer::cli_catalog::CliSpawn,
    version_args: &[&str],
) -> std::result::Result<String, String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    if live_checks().stopped {
        return Err(STOPPED.into());
    }
    let mut command = Command::new(&spawn.program);
    command
        .args(&spawn.args_prefix)
        .args(version_args)
        .envs(&spawn.extra_env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("the version command could not start: {error}"))?;
    let Some(_live) = LiveCheck::new(child.id()) else {
        stop_group(&mut child);
        return Err(STOPPED.into());
    };
    // Each pipe is read on its own thread, so a full pipe never blocks the
    // command and an open one never blocks this function.
    let (sender, receiver) = std::sync::mpsc::channel::<(bool, Vec<u8>)>();
    let pipes: [(bool, Option<Box<dyn Read + Send>>); 2] = [
        (
            true,
            child
                .stdout
                .take()
                .map(|p| Box::new(p) as Box<dyn Read + Send>),
        ),
        (
            false,
            child
                .stderr
                .take()
                .map(|p| Box::new(p) as Box<dyn Read + Send>),
        ),
    ];
    for (is_stdout, pipe) in pipes {
        let Some(mut pipe) = pipe else { continue };
        let sender = sender.clone();
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = pipe.read_to_end(&mut bytes);
            let _ = sender.send((is_stdout, bytes));
        });
    }
    drop(sender);
    let deadline = Instant::now() + VERSION_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() >= deadline => {
                stop_group(&mut child);
                return Err(format!(
                    "the version command did not finish in {} seconds",
                    VERSION_TIMEOUT.as_secs()
                ));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(error) => {
                stop_group(&mut child);
                return Err(format!(
                    "the version command could not be waited on: {error}"
                ));
            }
        }
    };
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let mut open = 2;
    let mut collect = |until: Instant, open: &mut i32| {
        while *open > 0 {
            let left = until.saturating_duration_since(Instant::now());
            match receiver.recv_timeout(left) {
                Ok((true, bytes)) => {
                    stdout = bytes;
                    *open -= 1;
                }
                Ok((false, bytes)) => {
                    stderr = bytes;
                    *open -= 1;
                }
                Err(_) => break,
            }
        }
    };
    collect(
        (Instant::now() + Duration::from_millis(500)).min(deadline),
        &mut open,
    );
    if open > 0 {
        // Something the command started still holds its output: stop it,
        // then take what was printed.
        stop_group(&mut child);
        collect(Instant::now() + Duration::from_secs(1), &mut open);
    }
    let stdout = String::from_utf8_lossy(&stdout);
    let first = stdout.lines().map(str::trim).find(|line| !line.is_empty());
    match (status.success(), first) {
        (true, Some(line)) => Ok(line.to_string()),
        (true, None) => Err("the version command printed nothing".into()),
        (false, _) => {
            let stderr = String::from_utf8_lossy(&stderr);
            let reason = stderr.lines().map(str::trim).find(|line| !line.is_empty());
            Err(match reason {
                Some(reason) => format!("the version command failed ({status}): {reason}"),
                None => format!("the version command failed ({status})"),
            })
        }
    }
}

/// Stops a version command and, on Unix, every process of its group.
fn stop_group(child: &mut std::process::Child) {
    // The group is stopped through kill(2), not a `kill` program on PATH.
    ax_utils::group::kill_group(child.id());
    let _ = child.kill();
    let _ = child.wait();
}

/// Claude Code: `.claude/agents/<id>.md`, YAML front matter and a Markdown body.
pub struct ClaudeCode;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeFrontMatter {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tools: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    max_turns: Option<u64>,
}

fn split_front_matter(text: &str) -> Result<(&str, &str)> {
    let rest = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))
        .ok_or_else(|| Error::Invalid("the file does not start with front matter".into()))?;
    let end = rest
        .find("\n---")
        .ok_or_else(|| Error::Invalid("the front matter is not closed".into()))?;
    let body = rest[end + 4..].trim_start_matches(['\r', '\n']);
    Ok((&rest[..end], body))
}

impl VendorAdapter for ClaudeCode {
    fn id(&self) -> &str {
        "claude"
    }

    fn enforced(&self) -> Enforced {
        // The tool lists are passed to the vendor, which applies them.
        // Nothing else. That the vendor applies them is a claim until a
        // recorded run shows it (SPEC-06 V4): `claims` labels it, and the gate
        // keeps counting it, so no current run is blocked.
        Enforced {
            tools: true,
            ..Enforced::default()
        }
    }

    fn configured(&self, project_root: &Path) -> bool {
        project_root.join(".claude").is_dir()
    }

    fn claims(&self) -> serde_json::Value {
        // The matrix is the one place the label is written.
        matrix_entry(self.id())
            .ok()
            .and_then(|entry| entry.get("enforcement").cloned())
            .unwrap_or_else(|| serde_json::json!({}))
    }

    fn detect(&self, project_root: &Path) -> Result<Detection> {
        let mut found = detect_cli(self.id());
        found.configured = self.configured(project_root);
        Ok(found)
    }

    fn version(&self) -> Result<String> {
        let found = detect_cli(self.id());
        if found.executable.is_none() {
            return Err(Error::not_found("", "the claude executable"));
        }
        match (found.version, found.version_error) {
            (_, Some(error)) => Err(Error::Invalid(error)),
            (Some(version), None) => Ok(version),
            (None, None) => Err(Error::Invalid("claude has no version command".into())),
        }
    }

    fn capabilities(&self) -> Result<serde_json::Value> {
        matrix_entry(self.id())
    }

    fn validate(&self, text: &str) -> Result<()> {
        self.import(text).map(|_| ())
    }

    fn availability(&self) -> Result<Availability> {
        Ok(match detect_cli(self.id()).executable {
            Some(_) => Availability {
                available: true,
                reason: None,
            },
            None => Availability {
                available: false,
                reason: Some("the claude executable was not found".into()),
            },
        })
    }

    fn execute(&self, agent: &ResolvedAgent, prompt: &str) -> Result<CommandSpec> {
        let merged = &agent.merged;
        // `claude -p` reads the prompt from standard input. The instructions go
        // in a private file (`--append-system-prompt-file`, in Claude Code
        // 2.1.335 `--help`), so no prompt text is in argv.
        let mut args = vec!["-p".to_string(), "--output-format".into(), "json".into()];
        let mut temporary = Vec::new();
        if !merged.instructions.trim().is_empty() {
            let file = crate::exec::private_file(&merged.instructions)?;
            args.extend([
                "--append-system-prompt-file".into(),
                file.to_string_lossy().into_owned(),
            ]);
            temporary.push(file);
        }
        if let Some(model) = &merged.model {
            args.extend(["--model".into(), model.clone()]);
        }
        if let Some(turns) = merged.budget.max_turns {
            args.extend(["--max-turns".into(), turns.to_string()]);
        }
        if let Some(allow) = &merged.tools.allow {
            let list = allow.iter().cloned().collect::<Vec<_>>().join(",");
            args.extend(["--allowedTools".into(), list]);
        }
        if !merged.tools.deny.is_empty() {
            let list = merged
                .tools
                .deny
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(",");
            args.extend(["--disallowedTools".into(), list]);
        }
        Ok(CommandSpec {
            program: "claude".into(),
            args,
            env: Vec::new(),
            stdin: prompt.to_string(),
            temporary,
        })
    }

    fn cancel(&self) -> Result<CancelMethod> {
        Ok(CancelMethod::ProcessGroup)
    }

    fn normalize_output(&self, stdout: &str) -> Result<NormalizedOutput> {
        // `claude -p --output-format json` prints one result object
        // (`SDKResultMessage`: `result`, `session_id`, `total_cost_usd`,
        // `num_turns`; the error arm has no `result`). `type` is not
        // required, so a cost read before is still read. A stdout that is not
        // a JSON object says nothing, and a field of another type is unknown.
        let Ok(serde_json::Value::Object(object)) =
            serde_json::from_str::<serde_json::Value>(stdout.trim())
        else {
            return Ok(NormalizedOutput::default());
        };
        let text = |key: &str| object.get(key).and_then(|v| v.as_str()).map(str::to_string);
        Ok(NormalizedOutput {
            result: text("result"),
            session_id: text("session_id"),
            cost_usd: object.get("total_cost_usd").and_then(|v| v.as_f64()),
            turns: object.get("num_turns").and_then(|v| v.as_u64()),
        })
    }

    fn usage(&self, stdout: &str) -> Result<Usage> {
        let normalized = self.normalize_output(stdout)?;
        Ok(Usage {
            cost_usd: normalized.cost_usd,
            turns: normalized.turns,
        })
    }

    fn export(&self, agent: &ResolvedAgent) -> Result<ExportFile> {
        if !valid_id(&agent.id) {
            return Err(Error::Invalid(format!(
                "id {:?} is not a valid file name",
                agent.id
            )));
        }
        let merged = &agent.merged;
        let description = if agent.description.trim().is_empty() {
            agent.name.clone()
        } else {
            agent
                .description
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        };
        let front = ClaudeFrontMatter {
            name: agent.id.clone(),
            description,
            tools: merged
                .tools
                .allow
                .as_ref()
                .map(|allow| allow.iter().cloned().collect::<Vec<_>>().join(", ")),
            model: merged.model.clone(),
            max_turns: merged.budget.max_turns,
        };
        let yaml =
            serde_yaml::to_string(&front).map_err(|error| Error::Invalid(error.to_string()))?;
        let mut dropped = Vec::new();
        let mut drop = |present: bool, field: &str, reason: &str| {
            if present {
                dropped.push(Dropped {
                    field: field.into(),
                    reason: reason.into(),
                });
            }
        };
        let not_in_file =
            "the agent file has no field for it; ax applies it when ax starts the run";
        drop(
            merged.permissions != Default::default(),
            "permissions",
            "the agent file has no field for them; inside the vendor's own session they are not enforced",
        );
        drop(!merged.tools.deny.is_empty(), "tools.deny", not_in_file);
        let budget = &merged.budget;
        // The cost cap is post-hoc wherever ax runs the agent; the report
        // says so in the words of the preview (SPEC-11 U4).
        let budget_reason = if budget.max_cost_usd.is_some() {
            format!(
                "only maxTurns is written; the other limits apply when ax starts the run; {}: {}",
                crate::exec::POST_HOC_COST_CAP,
                crate::exec::POST_HOC_COST_CAP_NOTE
            )
        } else {
            "only maxTurns is written; the other limits apply when ax starts the run".to_string()
        };
        drop(
            budget.max_cost_usd.is_some()
                || budget.max_input_tokens.is_some()
                || budget.max_output_tokens.is_some()
                || budget.max_duration_secs.is_some(),
            "budget",
            &budget_reason,
        );
        drop(
            merged.execution_policy != Default::default(),
            "executionPolicy",
            not_in_file,
        );
        drop(!merged.fallbacks.is_empty(), "fallbacks", not_in_file);
        drop(
            !merged.skills.is_empty(),
            "skills",
            "ax delivers skills as context; the file does not list them",
        );
        drop(
            !merged.rules.is_empty(),
            "rules",
            "ax delivers rules as context; the file does not list them",
        );
        drop(
            !merged.specs.is_empty(),
            "specs",
            "ax delivers specs as context; the file does not list them",
        );
        drop(
            !merged.plans.is_empty(),
            "plans",
            "ax delivers plans as context; the file does not list them",
        );
        drop(
            merged.memory != Default::default(),
            "memorySelectors",
            "not representable",
        );
        drop(
            agent.metadata != Default::default(),
            "metadata",
            "not part of the vendor format",
        );
        // What the definition says beyond the merged settings (SPEC-06 V6).
        drop(
            agent.name != agent.id,
            "name",
            "the file's name is the id; the display name is not kept",
        );
        drop(
            agent.kind != crate::model::AgentKind::Agent,
            "kind",
            "the file has no kind; it loads as an agent that runs",
        );
        let vendor_reason = format!(
            "the agent's vendor is {}; a {} file does not name another vendor",
            merged.vendor.as_deref().unwrap_or(""),
            self.id()
        );
        drop(
            merged
                .vendor
                .as_deref()
                .is_some_and(|vendor| vendor != self.id()),
            "vendor",
            &vendor_reason,
        );
        let ancestors = merged
            .layers
            .iter()
            .filter(|layer| layer.kind == crate::resolve::LayerKind::Agent)
            .count();
        drop(
            ancestors > 1,
            "parent",
            "the parents' settings are merged into the file; the link to the parent is not kept",
        );
        let others: Vec<&str> = agent
            .override_vendors
            .iter()
            .map(String::as_str)
            .filter(|vendor| *vendor != self.id())
            .collect();
        let others_reason = format!(
            "the overrides for {} cannot be held in a {} file; only the {} override is merged in",
            others.join(", "),
            self.id(),
            self.id()
        );
        drop(!others.is_empty(), "vendorOverrides", &others_reason);
        drop(
            !agent.list_modes.is_empty(),
            "listMode",
            "the lists in the file are already merged; how each was merged is not kept",
        );
        drop(
            !agent.grants.is_empty(),
            "grants",
            "an operator's grants apply to runs ax starts; the file has no field for them",
        );
        drop(
            agent.context != Default::default(),
            "context",
            "ax builds a run's context; the file has no field for it",
        );
        Ok(ExportFile {
            path: PathBuf::from(".claude")
                .join("agents")
                .join(format!("{}.md", agent.id)),
            content: format!("---\n{yaml}---\n\n{}\n", merged.instructions.trim_end()),
            report: CompatibilityReport {
                vendor: self.id().into(),
                agent: agent.id.clone(),
                dropped,
                unenforced: budget
                    .max_cost_usd
                    .map(|_| crate::exec::POST_HOC_COST_CAP.to_string())
                    .into_iter()
                    .collect(),
            },
        })
    }

    fn import(&self, text: &str) -> Result<AgentDefinition> {
        let (front, body) = split_front_matter(text)?;
        let front: ClaudeFrontMatter =
            serde_yaml::from_str(front).map_err(|error| Error::Invalid(error.to_string()))?;
        let id: String = front
            .name
            .trim()
            .to_ascii_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let id = id.trim_matches('-').to_string();
        if !valid_id(&id) {
            return Err(Error::Invalid(format!(
                "name {:?} gives no valid id",
                front.name
            )));
        }
        let allow = front.tools.map(|tools| {
            tools
                .split(',')
                .map(|tool| tool.trim().to_string())
                .filter(|tool| !tool.is_empty())
                .collect()
        });
        Ok(AgentDefinition {
            id,
            name: front.name.trim().to_string(),
            description: front.description,
            instructions: Some(body.trim_end().to_string()),
            vendor: Some(self.id().into()),
            model: front.model,
            tools: allow.map(|allow| ToolsPatch {
                allow: Some(allow),
                deny: None,
            }),
            budget: front.max_turns.map(|turns| BudgetPatch {
                max_turns: Some(Some(turns)),
                ..BudgetPatch::default()
            }),
            ..AgentDefinition::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resolve::{resolve_layers, Layer, LayerKind, LayerRef};

    fn resolved(definition: &AgentDefinition) -> ResolvedAgent {
        let merged = resolve_layers(&[Layer {
            origin: LayerRef {
                kind: LayerKind::Agent,
                scope: crate::Scope::Project,
                id: definition.id.clone(),
                version: 1,
            },
            patch: definition.patch(),
        }])
        .unwrap();
        ResolvedAgent {
            id: definition.id.clone(),
            name: definition.name.clone(),
            description: definition.description.clone(),
            kind: definition.kind,
            metadata: definition.metadata.clone(),
            grants: definition.grants.clone(),
            context: definition.context.clone().unwrap_or_default(),
            override_vendors: definition.vendor_overrides.keys().cloned().collect(),
            list_modes: definition.list_mode.keys().cloned().collect(),
            merged,
        }
    }

    /// An adapter that implements no operation.
    struct Bare;

    impl VendorAdapter for Bare {
        fn id(&self) -> &str {
            "bare"
        }
    }

    /// SPEC-06 scenario 1: the trait has the twelve operations, and an
    /// adapter that implements none says so for each.
    #[test]
    fn the_adapter_has_twelve_operations_and_a_bare_one_supports_none() {
        assert_eq!(
            OPERATIONS,
            [
                "detect",
                "version",
                "capabilities",
                "validate",
                "import",
                "export",
                "availability",
                "execute",
                "cancel",
                "normalizeOutput",
                "usage",
                "continueSession",
            ]
        );
        let bare = Bare;
        let agent = resolved(&AgentDefinition {
            id: "a".into(),
            name: "a".into(),
            ..AgentDefinition::default()
        });
        let root = Path::new(".");
        let errors: Vec<(&str, Option<Error>)> = vec![
            ("detect", bare.detect(root).err()),
            ("version", bare.version().err()),
            ("capabilities", bare.capabilities().err()),
            ("validate", bare.validate("x").err()),
            ("import", bare.import("x").err()),
            ("export", bare.export(&agent).err()),
            ("availability", bare.availability().err()),
            ("execute", bare.execute(&agent, "p").err()),
            ("cancel", bare.cancel().err()),
            ("normalizeOutput", bare.normalize_output("o").err()),
            ("usage", bare.usage("o").err()),
            (
                "continueSession",
                bare.continue_session(&agent, "s", "p").err(),
            ),
        ];
        assert_eq!(
            errors.iter().map(|(op, _)| *op).collect::<Vec<_>>(),
            OPERATIONS.to_vec()
        );
        for (operation, error) in errors {
            match error {
                Some(Error::Unsupported(subject, _)) => {
                    assert_eq!(subject, format!("{operation} for vendor bare"))
                }
                other => panic!("{operation}: {other:?}"),
            }
        }
    }

    /// SPEC-06 scenario 2: Claude Code and the shell stand-in are both
    /// adapters, and the executor takes either.
    #[test]
    fn claude_code_and_the_shell_runtime_are_one_trait() {
        fn adapter_id(adapter: &dyn VendorAdapter) -> String {
            adapter.id().to_string()
        }
        let shell = crate::exec::ShellRuntime {
            vendor: "mock".into(),
            script: "true".into(),
            enforced: crate::exec::Enforced::all(),
        };
        assert_eq!(adapter_id(&shell), "mock");
        assert_eq!(adapter_id(&ClaudeCode), "claude");
        let runtime = crate::exec::runtime_for("claude").unwrap();
        let agent = resolved(&AgentDefinition {
            id: "a".into(),
            name: "a".into(),
            ..AgentDefinition::default()
        });
        let command = runtime.execute(&agent, "the prompt").unwrap();
        assert_eq!(command.program, "claude");
        assert_eq!(command.stdin, "the prompt");
        assert!(!command.args.iter().any(|arg| arg.contains("the prompt")));
        assert_eq!(
            runtime
                .usage("{\"total_cost_usd\": 0.25}")
                .unwrap()
                .cost_usd,
            Some(0.25)
        );
        // Not verified, so not offered.
        assert!(matches!(
            runtime.continue_session(&agent, "s", "p"),
            Err(Error::Unsupported(..))
        ));
    }

    #[test]
    fn a_claude_file_round_trips_what_the_format_holds() {
        let text = "---\nname: spec-validator\ndescription: Validates implementation against specifications.\ntools: Read, Grep, Glob\nmodel: sonnet\nmaxTurns: 30\n---\n\nCheck the code.\n";
        let adapter = adapter("claude").unwrap();
        let definition = adapter.import(text).unwrap();
        assert_eq!(definition.id, "spec-validator");
        assert_eq!(definition.instructions.as_deref(), Some("Check the code."));
        assert_eq!(definition.model.as_deref(), Some("sonnet"));
        let file = adapter.export(&resolved(&definition)).unwrap();
        assert_eq!(file.path, PathBuf::from(".claude/agents/spec-validator.md"));
        assert!(file.report.dropped.is_empty(), "{:?}", file.report);
        assert_eq!(adapter.import(&file.content).unwrap(), definition);
        assert!(file.content.contains("tools: Glob, Grep, Read"));
        assert!(file.content.contains("maxTurns: 30"));
    }

    #[test]
    fn an_export_names_every_property_the_file_cannot_hold() {
        let definition = crate::parse_definition(
            r#"{"id":"a","name":"A","skills":["x"],"permissions":{"filesystem":"write"},
                "budget":{"maxCostUsd":1},"tools":{"deny":["rm"]},
                "executionPolicy":{"timeoutSecs":60},"metadata":{"tags":["t"]}}"#,
        )
        .unwrap();
        let report = adapter("claude")
            .unwrap()
            .export(&resolved(&definition))
            .unwrap()
            .report;
        let fields: Vec<&str> = report.dropped.iter().map(|d| d.field.as_str()).collect();
        assert_eq!(
            fields,
            [
                "permissions",
                "tools.deny",
                "budget",
                "executionPolicy",
                "skills",
                "metadata",
                // The display name "A" is not the id "a".
                "name"
            ]
        );
    }

    #[test]
    fn a_vendor_without_a_verified_format_has_no_adapter() {
        assert!(matches!(adapter("cursor"), Err(Error::Unsupported(..))));
        assert!(matches!(adapter("nobody"), Err(Error::NotFound { .. })));
        let matrix = matrix().unwrap();
        assert_eq!(matrix["vendors"].as_array().unwrap().len(), 24);
        assert_eq!(matrix_entry("cursor").unwrap()["runtime"], "not_verified");
        assert!(adapter("claude")
            .unwrap()
            .validate("no front matter")
            .is_err());
    }
}

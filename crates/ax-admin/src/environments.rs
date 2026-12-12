//! Local environments: the `ax mcp remote serve` instances on this computer,
//! one per folder and port, that AX Admin lists, starts, stops and restarts.
//!
//! The list is kept in the user's ax configuration
//! (`<home>/.ax/admin-environments.json`, never in a project or in git). For
//! each entry the status is read from the computer itself: which process
//! listens on the port, its command line, how long it runs, the version of
//! its program, what `/health` answers, and whether launchd, systemd or a
//! Windows service manages it.
//!
//! Stopping is careful: a process AX Admin started itself (same pid and the
//! same start time as recorded) is stopped on request. Any other process is
//! only stopped after the user confirmed it in a dialog, and only when its
//! command line shows it is `ax mcp remote serve`. A process that a service
//! manager keeps alive is never stopped from here: the page shows the command
//! for that manager instead.
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, SystemTime},
};

const FILE_VERSION: u32 = 1;
const MAX_ENVIRONMENTS: usize = 64;
const HEALTH_TIMEOUT: Duration = Duration::from_millis(1500);
/// Loading the projects and the first index check can take a while.
pub const START_TIMEOUT: Duration = Duration::from_secs(60);
const STOP_TIMEOUT: Duration = Duration::from_secs(30);

// ---------------------------------------------------------------- host ----

/// The computer AX Admin runs on, as the page needs it to write commands.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Host {
    /// `macos`, `linux`, `windows` or another `std::env::consts::OS` value.
    pub os: String,
    /// `posix` (sh, bash, zsh) or `powershell`.
    pub shell: &'static str,
    /// The user's home folder.
    pub home: String,
    /// How ax is called in a terminal: `ax`, or `ax.exe` on Windows.
    pub ax_program: &'static str,
    /// How ax-admin is called in a terminal.
    pub admin_program: &'static str,
    /// The path separator of this computer.
    pub separator: &'static str,
}

/// This computer. Detected here, in the process, never from the browser.
pub fn host() -> Host {
    let windows = cfg!(windows);
    Host {
        os: std::env::consts::OS.to_owned(),
        shell: if windows { "powershell" } else { "posix" },
        home: ax_utils::paths::home_dir()
            .map(|h| h.display().to_string())
            .unwrap_or_default(),
        ax_program: if windows { "ax.exe" } else { "ax" },
        admin_program: if windows { "ax-admin.exe" } else { "ax-admin" },
        separator: if windows { "\\" } else { "/" },
    }
}

// --------------------------------------------------------------- store ----

/// One environment as it is saved.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Environment {
    pub id: String,
    pub name: String,
    /// The folder ax runs in (the project root).
    pub folder: PathBuf,
    pub port: u16,
    /// The remote MCP configuration it serves.
    pub config: PathBuf,
    /// The process AX Admin started for it, while that may still run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<Started>,
}

/// A process AX Admin started: its pid and its start time as the system
/// reports it, so a reused pid is never mistaken for it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Started {
    pub pid: u32,
    pub since: String,
    pub log: PathBuf,
}

#[derive(Serialize, Deserialize, Default)]
struct File {
    version: u32,
    #[serde(default)]
    environments: Vec<Environment>,
}

/// What the user enters in the blade.
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Input {
    #[serde(default)]
    pub name: Option<String>,
    pub folder: String,
    pub port: u16,
    #[serde(default)]
    pub config: Option<String>,
}

/// The default configuration of a folder: `<folder>/.ax/remote-mcp.json`.
pub fn default_config(folder: &Path) -> PathBuf {
    folder.join(".ax").join("remote-mcp.json")
}

/// `<home>/.ax/admin-environments.json`.
pub fn default_file() -> Option<PathBuf> {
    ax_utils::paths::home_dir().map(|h| h.join(".ax").join("admin-environments.json"))
}

fn load(path: &Path) -> Result<Vec<Environment>, String> {
    match std::fs::read(path) {
        Ok(bytes) => {
            let file: File = serde_json::from_slice(&bytes)
                .map_err(|e| format!("{} is not valid: {e}", path.display()))?;
            if file.version != FILE_VERSION {
                return Err(format!(
                    "{} has version {}, this AX Admin reads version {FILE_VERSION}",
                    path.display(),
                    file.version
                ));
            }
            Ok(file.environments)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("Cannot read {}: {e}", path.display())),
    }
}

fn save(path: &Path, list: &[Environment]) -> Result<(), String> {
    let dir = path
        .parent()
        .ok_or_else(|| "The environments file has no folder".to_string())?;
    std::fs::create_dir_all(dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
    let body = serde_json::to_vec_pretty(&File {
        version: FILE_VERSION,
        environments: list.to_vec(),
    })
    .map_err(|e| e.to_string())?;
    let tmp = path.with_extension(format!("json.tmp-{}", std::process::id()));
    std::fs::write(&tmp, body).map_err(|e| format!("Cannot write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Cannot write {}: {e}", path.display())
    })
}

/// Checks and normalises what the user entered. `others` are the saved
/// environments except the one being edited; `admin_port` is AX Admin's own.
pub fn validate(
    input: &Input,
    others: &[Environment],
    admin_port: u16,
) -> Result<(String, PathBuf, u16, PathBuf), String> {
    let folder_text = input.folder.trim();
    if folder_text.is_empty() {
        return Err("Enter the folder ax runs in".into());
    }
    let folder = PathBuf::from(expand_home(folder_text));
    if !folder.is_absolute() {
        return Err("Enter the full path of the folder".into());
    }
    if !folder.is_dir() {
        return Err(format!(
            "{} is not a folder on this computer",
            folder.display()
        ));
    }
    let port = input.port;
    if port < 1024 {
        return Err("Choose a port from 1024 to 65535".into());
    }
    if port == admin_port {
        return Err(format!("Port {port} is AX Admin's own port"));
    }
    if let Some(other) = others.iter().find(|e| e.port == port) {
        return Err(format!("Port {port} is already used by {}", other.name));
    }
    let config = match input
        .config
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())
    {
        Some(c) => {
            let c = PathBuf::from(expand_home(c));
            let c = if c.is_absolute() { c } else { folder.join(c) };
            if c.extension().and_then(|e| e.to_str()) != Some("json") {
                return Err("The configuration is a .json file".into());
            }
            c
        }
        None => default_config(&folder),
    };
    let name = input
        .name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(|n| n.chars().filter(|c| !c.is_control()).take(80).collect())
        .unwrap_or_else(|| {
            folder
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| folder.display().to_string())
        });
    Ok((name, folder, port, config))
}

fn expand_home(path: &str) -> String {
    let rest = path
        .strip_prefix("~/")
        .or_else(|| path.strip_prefix("~\\"))
        .or_else(|| (path == "~").then_some(""));
    match (rest, ax_utils::paths::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest).display().to_string(),
        _ => path.to_owned(),
    }
}

/// A free loopback port, from `from` upwards, that no saved environment uses.
pub fn free_port(from: u16, taken: &[u16]) -> Option<u16> {
    (from..=u16::MAX)
        .filter(|p| !taken.contains(p))
        .take(400)
        .find(|p| std::net::TcpListener::bind(("127.0.0.1", *p)).is_ok())
}

// -------------------------------------------------------------- status ----

/// What runs on a port.
#[derive(Debug, Clone, Serialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// `running` (answers 200), `unhealthy` (listens, health is not 200),
    /// `stopped` (nothing listens) or `other` (another program holds the port).
    pub state: &'static str,
    pub pid: Option<u32>,
    pub program: Option<String>,
    /// The command line, with secrets hidden.
    pub command: Option<String>,
    /// The folder the process runs in, when the system says.
    pub cwd: Option<String>,
    pub uptime_secs: Option<u64>,
    pub version: Option<String>,
    /// The HTTP status `/health` answered.
    pub health: Option<u16>,
    /// Why `/health` gave no answer.
    pub health_error: Option<String>,
    /// A service manager that keeps this process alive.
    pub managed: Option<Managed>,
    /// AX Admin started this very process.
    pub started_here: bool,
    /// The configuration on its command line.
    pub config: Option<String>,
    /// Where AX Admin wrote its output, when AX Admin started it.
    pub log: Option<String>,
}

/// A service manager that owns a process.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Managed {
    /// `launchd`, `systemd`, `windows-service` or `ax-stack`.
    pub by: &'static str,
    /// The label, unit, service or part name.
    pub name: String,
    /// `ax-stack` is on this computer (it manages the local stack on a Mac).
    pub ax_stack: bool,
    /// The user id, for `launchctl ... gui/<uid>/<label>`.
    pub uid: Option<u32>,
}

/// The process information the status needs.
#[derive(Debug, Clone, Default)]
pub struct Proc {
    pub program: Option<String>,
    pub command: String,
    pub since: Option<String>,
    pub uptime_secs: Option<u64>,
    pub cwd: Option<String>,
}

/// Reads the status of `port`. `env` is the saved environment, when there is one.
pub async fn status(port: u16, env: Option<&Environment>, versions: &VersionCache) -> Status {
    let (pid, proc_info) = tokio::task::spawn_blocking(move || {
        let pid = listener_pid(port);
        (pid, pid.and_then(process))
    })
    .await
    .unwrap_or((None, None));
    let (health, health_error) = health(port).await;
    let mut out = Status {
        pid,
        health,
        health_error,
        ..Status::default()
    };
    let Some(pid) = pid else {
        out.state = "stopped";
        // Health without a listener we can see: another user's process, or a
        // system without lsof. Say what answers.
        if out.health == Some(200) {
            out.state = "running";
        }
        return out;
    };
    if let Some(p) = &proc_info {
        out.program = p.program.clone();
        out.command = Some(crate::processes::shown(
            Path::new(p.program.as_deref().unwrap_or("")),
            &split_command(&p.command, p.program.as_deref()),
        ));
        out.uptime_secs = p.uptime_secs;
        out.cwd = p.cwd.clone();
        out.config = config_arg(&p.command);
        out.started_here = env
            .and_then(|e| e.started.as_ref())
            .is_some_and(|s| s.pid == pid && p.since.as_deref() == Some(s.since.as_str()));
        if out.started_here {
            out.log = env
                .and_then(|e| e.started.as_ref())
                .map(|s| s.log.display().to_string());
        }
        if let Some(program) = &p.program {
            out.version = versions.get(Path::new(program)).await;
        }
    }
    let is_ax = proc_info
        .as_ref()
        .is_some_and(|p| is_remote_serve(&p.command));
    out.state = if !is_ax && proc_info.is_some() {
        "other"
    } else if out.health == Some(200) {
        "running"
    } else {
        "unhealthy"
    };
    out.managed = tokio::task::spawn_blocking(move || managed_by(pid))
        .await
        .ok()
        .flatten();
    out
}

/// The command line runs `ax mcp remote serve`.
pub fn is_remote_serve(command: &str) -> bool {
    command.contains("mcp remote serve")
}

/// The value of `--config` on a command line.
pub fn config_arg(command: &str) -> Option<String> {
    let mut words = split_words(command).into_iter();
    while let Some(w) = words.next() {
        if w == "--config" {
            return words.next();
        }
        if let Some(v) = w.strip_prefix("--config=") {
            return Some(v.to_owned());
        }
    }
    None
}

/// Splits a command line on white space, keeping double-quoted parts together.
fn split_words(command: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in command.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn split_command(command: &str, program: Option<&str>) -> Vec<String> {
    let rest = program
        .and_then(|p| command.strip_prefix(p))
        .map(str::to_owned)
        .unwrap_or_else(|| {
            let mut w = split_words(command);
            if !w.is_empty() {
                w.remove(0);
            }
            w.join(" ")
        });
    split_words(&rest)
}

async fn health(port: u16) -> (Option<u16>, Option<String>) {
    let Ok(http) = reqwest::Client::builder()
        .timeout(HEALTH_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
    else {
        return (None, Some("No HTTP client".into()));
    };
    match http
        .get(format!("http://127.0.0.1:{port}/health"))
        .send()
        .await
    {
        Ok(r) => (Some(r.status().as_u16()), None),
        Err(e) if e.is_timeout() => (None, Some("No answer in time".into())),
        Err(e) if e.is_connect() => (None, Some("Connection refused".into())),
        Err(_) => (None, Some("No HTTP answer".into())),
    }
}

/// `ax version` per program file, kept until the file changes.
#[derive(Default)]
pub struct VersionCache(tokio::sync::Mutex<HashMap<PathBuf, Seen>>);

/// The file time a version was read at, and the version.
type Seen = (Option<SystemTime>, Option<String>);

impl VersionCache {
    pub async fn get(&self, program: &Path) -> Option<String> {
        let modified = std::fs::metadata(program).and_then(|m| m.modified()).ok();
        if let Some((m, v)) = self.0.lock().await.get(program) {
            if *m == modified {
                return v.clone();
            }
        }
        let p = program.to_owned();
        let version = tokio::time::timeout(Duration::from_secs(5), async move {
            tokio::process::Command::new(&p)
                .arg("version")
                .stdin(std::process::Stdio::null())
                .kill_on_drop(true)
                .output()
                .await
                .ok()
        })
        .await
        .ok()
        .flatten()
        .filter(|o| o.status.success())
        .and_then(|o| parse_version(&String::from_utf8_lossy(&o.stdout)));
        self.0
            .lock()
            .await
            .insert(program.to_owned(), (modified, version.clone()));
        version
    }
}

/// The first line of `ax version`, without colour codes.
pub fn parse_version(text: &str) -> Option<String> {
    let mut clean = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // ESC [ ... letter
            if chars.peek() == Some(&'[') {
                chars.next();
                for d in chars.by_ref() {
                    if d.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        clean.push(c);
    }
    clean
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| l.chars().take(120).collect())
}

/// `ps -o etime` (`[[dd-]hh:]mm:ss`) in seconds.
pub fn parse_etime(text: &str) -> Option<u64> {
    let text = text.trim();
    let (days, rest) = match text.split_once('-') {
        Some((d, r)) => (d.parse::<u64>().ok()?, r),
        None => (0, text),
    };
    let parts: Vec<u64> = rest
        .split(':')
        .map(|p| p.parse::<u64>().ok())
        .collect::<Option<_>>()?;
    let (h, m, s) = match parts.as_slice() {
        [m, s] => (0, *m, *s),
        [h, m, s] => (*h, *m, *s),
        _ => return None,
    };
    Some(days * 86_400 + h * 3_600 + m * 60 + s)
}

/// The pid in `lsof -t` output (first line).
pub fn parse_lsof_pid(text: &str) -> Option<u32> {
    text.lines().find_map(|l| l.trim().parse().ok())
}

/// The pid of the process listening on `port` in `ss -ltnpH` output.
pub fn parse_ss_pid(text: &str, port: u16) -> Option<u32> {
    let suffix = format!(":{port}");
    text.lines()
        .filter(|l| {
            l.split_whitespace()
                .nth(3)
                .is_some_and(|local| local.ends_with(&suffix))
        })
        .find_map(|l| {
            let at = l.find("pid=")? + 4;
            l[at..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
                .parse()
                .ok()
        })
}

/// The pid listening on `port` in `netstat -ano -p TCP` output (Windows).
pub fn parse_netstat_pid(text: &str, port: u16) -> Option<u32> {
    let suffix = format!(":{port}");
    text.lines().find_map(|l| {
        let w: Vec<&str> = l.split_whitespace().collect();
        (w.len() >= 5
            && w[0].eq_ignore_ascii_case("TCP")
            && w[1].ends_with(&suffix)
            && w[3].eq_ignore_ascii_case("LISTENING"))
        .then(|| w[4].parse().ok())
        .flatten()
    })
}

/// The label of the job with `pid` in `launchctl list` output.
pub fn parse_launchctl(text: &str, pid: u32) -> Option<String> {
    text.lines().find_map(|l| {
        let mut w = l.split('\t');
        let p = w.next()?.trim();
        let _status = w.next()?;
        let label = w.next()?.trim();
        (p.parse::<u32>().ok() == Some(pid)).then(|| label.to_owned())
    })
}

/// The systemd unit in `/proc/<pid>/cgroup`, unless it is a login session or
/// the user manager itself.
pub fn parse_cgroup_unit(text: &str) -> Option<String> {
    text.lines()
        .filter_map(|l| l.rsplit('/').next())
        .map(str::trim)
        .find(|unit| unit.ends_with(".service") && !unit.starts_with("user@"))
        .map(str::to_owned)
}

/// The service names in `tasklist /svc /fo csv /nh` output (Windows).
pub fn parse_tasklist_services(text: &str) -> Option<String> {
    let line = text.lines().find(|l| !l.trim().is_empty())?;
    let fields: Vec<&str> = line.split("\",\"").collect();
    let services = fields.get(2)?.trim_matches('"').trim();
    (!services.is_empty() && !services.eq_ignore_ascii_case("N/A")).then(|| services.to_owned())
}

fn run(program: &str, args: &[&str]) -> Option<String> {
    let mut command = std::process::Command::new(program);
    command
        .args(args)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let out = command.output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The pid listening on loopback `port`, when this user may see it.
pub fn listener_pid(port: u16) -> Option<u32> {
    #[cfg(windows)]
    {
        run("netstat", &["-ano", "-p", "TCP"]).and_then(|t| parse_netstat_pid(&t, port))
    }
    #[cfg(not(windows))]
    {
        let lsof = run(
            "lsof",
            &["-nP", &format!("-iTCP:{port}"), "-sTCP:LISTEN", "-t"],
        )
        .and_then(|t| parse_lsof_pid(&t));
        if lsof.is_some() {
            return lsof;
        }
        run("ss", &["-ltnpH"]).and_then(|t| parse_ss_pid(&t, port))
    }
}

/// What the system says about `pid`.
pub fn process(pid: u32) -> Option<Proc> {
    #[cfg(unix)]
    {
        let p = pid.to_string();
        let field = |f: &str| {
            run("ps", &["-o", &format!("{f}="), "-p", &p])
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
        };
        let command = field("args")?;
        #[cfg(target_os = "linux")]
        let program = std::fs::read_link(format!("/proc/{pid}/exe"))
            .ok()
            .map(|p| p.display().to_string());
        #[cfg(not(target_os = "linux"))]
        let program = field("comm").filter(|c| c.starts_with('/'));
        #[cfg(target_os = "linux")]
        let cwd = std::fs::read_link(format!("/proc/{pid}/cwd"))
            .ok()
            .map(|p| p.display().to_string());
        #[cfg(not(target_os = "linux"))]
        let cwd = run("lsof", &["-a", "-p", &p, "-d", "cwd", "-Fn"]).and_then(|t| {
            t.lines()
                .find_map(|l| l.strip_prefix('n').map(str::to_owned))
        });
        Some(Proc {
            program,
            command,
            since: field("lstart"),
            uptime_secs: field("etime").and_then(|e| parse_etime(&e)),
            cwd,
        })
    }
    #[cfg(windows)]
    {
        let script = format!(
            "$p = Get-CimInstance Win32_Process -Filter \"ProcessId={pid}\"; if ($p) {{ [pscustomobject]@{{ExecutablePath=$p.ExecutablePath; CommandLine=$p.CommandLine; Created=$p.CreationDate.ToString('o'); Seconds=[int]((Get-Date) - $p.CreationDate).TotalSeconds}} | ConvertTo-Json -Compress }}"
        );
        let out = run(
            "powershell.exe",
            &["-NoProfile", "-NonInteractive", "-Command", &script],
        )?;
        let v: serde_json::Value = serde_json::from_str(out.trim()).ok()?;
        Some(Proc {
            program: v["ExecutablePath"].as_str().map(str::to_owned),
            command: v["CommandLine"].as_str().unwrap_or_default().to_owned(),
            since: v["Created"].as_str().map(str::to_owned),
            uptime_secs: v["Seconds"].as_u64(),
            cwd: None,
        })
    }
}

/// The ax-stack folder (`AX_STACK_DIR`, else `~/.ax-stack`).
fn ax_stack_dir() -> Option<PathBuf> {
    std::env::var_os("AX_STACK_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| ax_utils::paths::home_dir().map(|h| h.join(".ax-stack")))
}

/// The ax-stack part whose pid file names `pid`.
fn ax_stack_part(pid: u32) -> Option<String> {
    let run_dir = ax_stack_dir()?.join("run");
    std::fs::read_dir(run_dir).ok()?.flatten().find_map(|e| {
        let name = e.file_name().to_string_lossy().into_owned();
        let part = name.strip_suffix(".pid")?;
        let text = std::fs::read_to_string(e.path()).ok()?;
        (text.trim().parse::<u32>().ok() == Some(pid)).then(|| part.to_owned())
    })
}

/// The service manager that keeps `pid` alive, if any.
pub fn managed_by(pid: u32) -> Option<Managed> {
    let ax_stack = crate::processes::ax_stack().is_some();
    if let Some(part) = ax_stack_part(pid) {
        return Some(Managed {
            by: "ax-stack",
            name: part,
            ax_stack,
            uid: None,
        });
    }
    #[cfg(target_os = "macos")]
    {
        let label = run("launchctl", &["list"]).and_then(|t| parse_launchctl(&t, pid))?;
        let uid = run("id", &["-u"]).and_then(|t| t.trim().parse().ok());
        Some(Managed {
            by: "launchd",
            name: label,
            ax_stack,
            uid,
        })
    }
    #[cfg(target_os = "linux")]
    {
        let unit = std::fs::read_to_string(format!("/proc/{pid}/cgroup"))
            .ok()
            .and_then(|t| parse_cgroup_unit(&t))?;
        Some(Managed {
            by: "systemd",
            name: unit,
            ax_stack,
            uid: None,
        })
    }
    #[cfg(windows)]
    {
        let services = run(
            "tasklist",
            &["/svc", "/fi", &format!("PID eq {pid}"), "/fo", "csv", "/nh"],
        )
        .and_then(|t| parse_tasklist_services(&t))?;
        Some(Managed {
            by: "windows-service",
            name: services,
            ax_stack,
            uid: None,
        })
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        let _ = ax_stack;
        None
    }
}

// ------------------------------------------------------------- control ----

/// Why an action did not happen. The message is shown to the user as is.
#[derive(Debug, PartialEq)]
pub enum ControlError {
    /// A service manager owns the process; use its own command.
    Managed(String),
    /// The process was not started by AX Admin: ask the user first.
    NeedsConfirm(String),
    /// Another program holds the port, or the folder is not set up.
    Refused(String),
    /// Starting or stopping went wrong.
    Failed(String),
}

impl ControlError {
    pub fn message(&self) -> &str {
        match self {
            Self::Managed(m) | Self::NeedsConfirm(m) | Self::Refused(m) | Self::Failed(m) => m,
        }
    }
}

/// The ax program to start: `AX_ADMIN_AX_BINARY`, else the ax beside this
/// program, else `ax` on the PATH.
pub fn ax_binary() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("AX_ADMIN_AX_BINARY").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(p));
    }
    let name = if cfg!(windows) { "ax.exe" } else { "ax" };
    if let Ok(me) = std::env::current_exe() {
        if me.file_name().and_then(|n| n.to_str()) == Some(name) {
            return Some(me);
        }
        if let Some(beside) = me.parent().map(|d| d.join(name)).filter(|p| p.is_file()) {
            return Some(beside);
        }
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

fn tail(path: &Path, lines: usize) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

/// Starts `env` when nothing listens on its port, and waits until it answers.
/// Its output goes to `log_dir/env-<id>.log`. The process keeps running when
/// AX Admin stops. Returns what to record as started.
pub async fn start(env: &Environment, log_dir: &Path) -> Result<Option<Started>, ControlError> {
    let port = env.port;
    if let Some(pid) = tokio::task::spawn_blocking(move || listener_pid(port))
        .await
        .ok()
        .flatten()
    {
        let command = tokio::task::spawn_blocking(move || process(pid))
            .await
            .ok()
            .flatten()
            .map(|p| p.command)
            .unwrap_or_default();
        if is_remote_serve(&command) {
            return Ok(None);
        }
        return Err(ControlError::Refused(format!(
            "Port {port} is held by another program (pid {pid}); choose another port."
        )));
    }
    if health(port).await.0 == Some(200) {
        return Ok(None);
    }
    if !env.folder.is_dir() {
        return Err(ControlError::Refused(format!(
            "The folder {} is not there any more.",
            env.folder.display()
        )));
    }
    if !env.config.is_file() {
        return Err(ControlError::Refused(format!(
            "There is no configuration at {} yet. Set the folder up first (see the commands below).",
            env.config.display()
        )));
    }
    let program = ax_binary().ok_or_else(|| {
        ControlError::Failed("ax was not found beside AX Admin or on the PATH.".into())
    })?;
    std::fs::create_dir_all(log_dir)
        .map_err(|e| ControlError::Failed(format!("Cannot create the log folder: {e}")))?;
    let log_path = log_dir.join(format!("env-{}.log", env.id));
    let open = || {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
            .map_err(|e| ControlError::Failed(format!("Cannot open the log file: {e}")))
    };
    let (out, err) = (open()?, open()?);
    let mut command = tokio::process::Command::new(&program);
    command
        .args(["mcp", "remote", "serve", "--config"])
        .arg(&env.config)
        .args(["--bind", "127.0.0.1", "--port", &port.to_string()])
        .current_dir(&env.folder)
        .stdin(std::process::Stdio::null())
        .stdout(out)
        .stderr(err)
        .kill_on_drop(false);
    // Its own process group: Ctrl+C on AX Admin does not stop it.
    #[cfg(unix)]
    command.process_group(0);
    #[cfg(windows)]
    command.creation_flags(0x0000_0008 | 0x0000_0200); // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
    let mut child = command
        .spawn()
        .map_err(|e| ControlError::Failed(format!("Cannot start ax: {e}")))?;
    let pid = child.id().unwrap_or(0);
    let deadline = tokio::time::Instant::now() + START_TIMEOUT;
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            return Err(ControlError::Failed(format!(
                "ax stopped right after starting ({status}). The end of its output ({}):\n{}",
                log_path.display(),
                tail(&log_path, 12)
            )));
        }
        if health(port).await.0 == Some(200) {
            tokio::spawn(async move {
                let _ = child.wait().await;
            });
            let since = tokio::task::spawn_blocking(move || process(pid))
                .await
                .ok()
                .flatten()
                .and_then(|p| p.since)
                .unwrap_or_default();
            return Ok(Some(Started {
                pid,
                since,
                log: log_path,
            }));
        }
        if tokio::time::Instant::now() >= deadline {
            tokio::spawn(async move {
                let _ = child.wait().await;
            });
            return Err(ControlError::Failed(format!(
                "ax did not answer within {} seconds. Its output is in {}",
                START_TIMEOUT.as_secs(),
                log_path.display()
            )));
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// Stops what serves `env`'s port. See the module documentation for when.
pub async fn stop(env: &Environment, confirmed: bool) -> Result<(), ControlError> {
    let port = env.port;
    let Some(pid) = tokio::task::spawn_blocking(move || listener_pid(port))
        .await
        .ok()
        .flatten()
    else {
        return Ok(());
    };
    let info = tokio::task::spawn_blocking(move || process(pid))
        .await
        .ok()
        .flatten()
        .ok_or_else(|| {
            ControlError::Refused(format!(
                "Process {pid} on port {port} cannot be read; it was left alone."
            ))
        })?;
    if !is_remote_serve(&info.command) {
        return Err(ControlError::Refused(format!(
            "Port {port} is held by another program (pid {pid}); it was left alone."
        )));
    }
    if let Some(m) = tokio::task::spawn_blocking(move || managed_by(pid))
        .await
        .ok()
        .flatten()
    {
        return Err(ControlError::Managed(format!(
            "Managed by {} ({}): stop or restart it with {}, not from here.",
            m.by,
            m.name,
            if m.ax_stack { "ax-stack" } else { m.by }
        )));
    }
    let ours = env
        .started
        .as_ref()
        .is_some_and(|s| s.pid == pid && info.since.as_deref() == Some(s.since.as_str()));
    if !ours && !confirmed {
        return Err(ControlError::NeedsConfirm(format!(
            "AX Admin did not start this process (pid {pid}, {}). Stop it anyway?",
            crate::processes::shown(
                Path::new(info.program.as_deref().unwrap_or("")),
                &split_command(&info.command, info.program.as_deref())
            )
        )));
    }
    if !crate::processes::stop(pid) {
        return Err(ControlError::Failed(format!(
            "Could not stop process {pid}."
        )));
    }
    // A running index may hold the stop up; the server stops answering
    // before it has released its lease, so wait until the process is gone.
    if !crate::processes::wait_gone(pid, STOP_TIMEOUT).await {
        return Err(ControlError::Failed(format!(
            "Process {pid} did not end within {} seconds (an index run may still be finishing).",
            STOP_TIMEOUT.as_secs()
        )));
    }
    Ok(())
}

// ------------------------------------------------------------- manager ----

/// The saved list, behind a lock; file access happens on the blocking pool.
pub struct Manager {
    file: Mutex<Option<PathBuf>>,
    pub versions: VersionCache,
    /// One action per environment at a time; different environments in parallel.
    busy: Mutex<HashMap<String, std::sync::Arc<tokio::sync::Mutex<()>>>>,
}

impl Manager {
    pub fn new(file: Option<PathBuf>) -> Self {
        Self {
            file: Mutex::new(file),
            versions: VersionCache::default(),
            busy: Mutex::new(HashMap::new()),
        }
    }

    /// The lock of one environment's actions.
    pub fn lock_of(&self, id: &str) -> std::sync::Arc<tokio::sync::Mutex<()>> {
        self.busy
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(id.to_owned())
            .or_default()
            .clone()
    }

    /// Points the list at another file (tests, `AX_ADMIN_ENVIRONMENTS_FILE`).
    pub fn set_file(&self, file: PathBuf) {
        *self.file.lock().unwrap_or_else(|e| e.into_inner()) = Some(file);
    }

    pub fn file(&self) -> Option<PathBuf> {
        self.file.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn path(&self) -> Result<PathBuf, String> {
        self.file()
            .ok_or_else(|| "The home folder is not known; environments cannot be saved".into())
    }

    pub async fn list(&self) -> Result<Vec<Environment>, String> {
        let path = self.path()?;
        tokio::task::spawn_blocking(move || load(&path))
            .await
            .map_err(|e| e.to_string())?
    }

    /// Applies `change` to the list and saves it.
    pub async fn update<T: Send + 'static>(
        &self,
        change: impl FnOnce(&mut Vec<Environment>) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let path = self.path()?;
        tokio::task::spawn_blocking(move || {
            let mut list = load(&path)?;
            let out = change(&mut list)?;
            if list.len() > MAX_ENVIRONMENTS {
                return Err(format!("At most {MAX_ENVIRONMENTS} environments"));
            }
            save(&path, &list)?;
            Ok(out)
        })
        .await
        .map_err(|e| e.to_string())?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_matches_the_platform() {
        let h = host();
        assert_eq!(h.os, std::env::consts::OS);
        if cfg!(windows) {
            assert_eq!((h.shell, h.ax_program), ("powershell", "ax.exe"));
        } else {
            assert_eq!((h.shell, h.ax_program), ("posix", "ax"));
        }
    }

    #[test]
    fn etime_is_read_in_every_form() {
        assert_eq!(parse_etime("00:05"), Some(5));
        assert_eq!(parse_etime(" 12:34 "), Some(754));
        assert_eq!(parse_etime("01:00:01"), Some(3601));
        assert_eq!(
            parse_etime("2-03:04:05"),
            Some(2 * 86400 + 3 * 3600 + 4 * 60 + 5)
        );
        assert_eq!(parse_etime("x"), None);
    }

    #[test]
    fn listeners_are_read_from_lsof_ss_and_netstat() {
        assert_eq!(parse_lsof_pid("75475\n"), Some(75475));
        assert_eq!(parse_lsof_pid(""), None);
        let ss = "LISTEN 0 1024 127.0.0.1:7081 0.0.0.0:* users:((\"ax\",pid=4242,fd=9))\nLISTEN 0 1024 127.0.0.1:70810 0.0.0.0:* users:((\"x\",pid=1,fd=9))";
        assert_eq!(parse_ss_pid(ss, 7081), Some(4242));
        assert_eq!(parse_ss_pid(ss, 7082), None);
        let netstat = "\r\nActive Connections\r\n\r\n  Proto  Local Address          Foreign Address        State           PID\r\n  TCP    127.0.0.1:7081         0.0.0.0:0              LISTENING       5120\r\n  TCP    127.0.0.1:7081         127.0.0.1:50000        ESTABLISHED     5120\r\n";
        assert_eq!(parse_netstat_pid(netstat, 7081), Some(5120));
        assert_eq!(parse_netstat_pid(netstat, 7080), None);
    }

    #[test]
    fn service_managers_are_recognised() {
        let list = "PID\tStatus\tLabel\n75475\t0\tdev.ax.remote-local\n-\t0\tcom.apple.x\n";
        assert_eq!(
            parse_launchctl(list, 75475).as_deref(),
            Some("dev.ax.remote-local")
        );
        assert_eq!(parse_launchctl(list, 1), None);
        let cgroup =
            "0::/user.slice/user-1000.slice/user@1000.service/app.slice/ax-remote.service\n";
        assert_eq!(
            parse_cgroup_unit(cgroup).as_deref(),
            Some("ax-remote.service")
        );
        assert_eq!(
            parse_cgroup_unit("0::/user.slice/user-1000.slice/session-2.scope\n"),
            None
        );
        assert_eq!(
            parse_tasklist_services("\"ax.exe\",\"5120\",\"AxRemote\"\r\n").as_deref(),
            Some("AxRemote")
        );
        assert_eq!(
            parse_tasklist_services("\"ax.exe\",\"5120\",\"N/A\"\r\n"),
            None
        );
    }

    #[test]
    fn version_and_config_are_read_from_output_and_command_lines() {
        assert_eq!(
            parse_version("\u{1b}[1max\u{1b}[0m 2026.11.0 (headless)\n").as_deref(),
            Some("ax 2026.11.0 (headless)")
        );
        assert_eq!(
            config_arg("/u/ax mcp remote serve --config /p/.ax/remote-mcp.json --port 7081")
                .as_deref(),
            Some("/p/.ax/remote-mcp.json")
        );
        assert_eq!(
            config_arg("ax.exe mcp remote serve --config \"C:\\My Folder\\r.json\"").as_deref(),
            Some("C:\\My Folder\\r.json")
        );
        assert!(is_remote_serve("/x/ax mcp remote serve --config a.json"));
        assert!(!is_remote_serve("/usr/bin/python3 -m http.server 7081"));
    }

    fn input(folder: &Path, port: u16) -> Input {
        Input {
            name: None,
            folder: folder.display().to_string(),
            port,
            config: None,
        }
    }

    #[test]
    fn input_is_checked_before_it_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        let (name, folder, port, config) = validate(&input(dir.path(), 7291), &[], 7080).unwrap();
        assert_eq!(folder, dir.path());
        assert_eq!(port, 7291);
        assert_eq!(config, default_config(dir.path()));
        assert_eq!(name, dir.path().file_name().unwrap().to_string_lossy());
        assert!(validate(&input(dir.path(), 7080), &[], 7080)
            .unwrap_err()
            .contains("AX Admin's own port"));
        assert!(validate(&input(dir.path(), 80), &[], 7080).is_err());
        assert!(validate(&input(Path::new("relative/x"), 7291), &[], 7080).is_err());
        assert!(
            validate(&input(&dir.path().join("missing"), 7291), &[], 7080)
                .unwrap_err()
                .contains("not a folder")
        );
        let other = Environment {
            id: "a".into(),
            name: "Other".into(),
            folder: dir.path().into(),
            port: 7291,
            config: default_config(dir.path()),
            started: None,
        };
        assert!(validate(&input(dir.path(), 7291), &[other], 7080)
            .unwrap_err()
            .contains("Other"));
        let mut with_config = input(dir.path(), 7292);
        with_config.config = Some("custom.json".into());
        assert_eq!(
            validate(&with_config, &[], 7080).unwrap().3,
            dir.path().join("custom.json")
        );
        with_config.config = Some("custom.txt".into());
        assert!(validate(&with_config, &[], 7080).is_err());
    }

    #[tokio::test]
    async fn the_list_is_saved_in_its_own_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(".ax").join("admin-environments.json");
        let manager = Manager::new(Some(file.clone()));
        assert!(manager.list().await.unwrap().is_empty());
        let folder = dir.path().to_owned();
        manager
            .update(move |list| {
                list.push(Environment {
                    id: "e1".into(),
                    name: "One".into(),
                    folder: folder.clone(),
                    port: 7291,
                    config: default_config(&folder),
                    started: None,
                });
                Ok(())
            })
            .await
            .unwrap();
        let list = manager.list().await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "One");
        let raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(raw["version"], 1);
        std::fs::write(&file, b"{\"version\":9}").unwrap();
        assert!(manager.list().await.unwrap_err().contains("version 9"));
    }

    #[test]
    fn a_free_port_is_free_and_not_taken() {
        let busy = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = busy.local_addr().unwrap().port();
        let found = free_port(port, &[port + 1]).unwrap();
        assert_ne!(found, port);
        assert_ne!(found, port + 1);
    }

    #[tokio::test]
    async fn a_closed_port_is_stopped_and_stopping_it_does_nothing() {
        let port = {
            let l = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
            l.local_addr().unwrap().port()
        };
        let s = status(port, None, &VersionCache::default()).await;
        assert_eq!(s.state, "stopped");
        assert_eq!(s.pid, None);
        let env = Environment {
            id: "x".into(),
            name: "x".into(),
            folder: std::env::temp_dir(),
            port,
            config: std::env::temp_dir().join("none.json"),
            started: None,
        };
        assert_eq!(stop(&env, false).await, Ok(()));
    }

    #[tokio::test]
    async fn start_refuses_a_folder_without_configuration() {
        let dir = tempfile::tempdir().unwrap();
        let port = {
            let l = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
            l.local_addr().unwrap().port()
        };
        let env = Environment {
            id: "x".into(),
            name: "x".into(),
            folder: dir.path().into(),
            port,
            config: default_config(dir.path()),
            started: None,
        };
        match start(&env, &dir.path().join("logs")).await {
            Err(ControlError::Refused(m)) => assert!(m.contains("no configuration")),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn another_program_on_the_port_is_never_stopped() {
        // This test process listens: it is not `ax mcp remote serve`.
        let l = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        let env = Environment {
            id: "x".into(),
            name: "x".into(),
            folder: std::env::temp_dir(),
            port,
            config: std::env::temp_dir().join("none.json"),
            started: None,
        };
        if listener_pid(port).is_none() {
            return; // no lsof or ss on this machine
        }
        match stop(&env, true).await {
            Err(ControlError::Refused(m)) => assert!(m.contains("another program")),
            other => panic!("unexpected {other:?}"),
        }
        let s = status(port, Some(&env), &VersionCache::default()).await;
        assert_eq!(s.state, "other");
        assert_eq!(s.pid, Some(std::process::id()));
    }
}

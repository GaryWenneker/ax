//! Finds remote MCP servers on this computer, and starts a stopped one.
//!
//! `ax mcp remote serve` keeps a small JSON file in
//! [`ax_utils::paths::remote_runtime_dir`] (written by
//! `ax_mcp::remote::runtime_file`). While it runs the file says where it
//! listens; after a clean stop it is kept with the details needed to start the
//! server again on the same address. Each file is read as untrusted input: only
//! loopback `http://` project addresses that pass [`project_url`] are offered.
//! A server counts as running only when it answers its `/health` check; nothing
//! else is sent to it from here.
use crate::store::project_url;
use serde::{Deserialize, Serialize};
use std::{
    net::IpAddr,
    path::{Path, PathBuf},
    time::Duration,
};
use url::Url;

const FILE_VERSION: u32 = 1;
const MAX_FILES: usize = 32;
const MAX_FILE_BYTES: u64 = 64 * 1024;
const MAX_PROJECTS: usize = 64;
const HEALTH_TIMEOUT: Duration = Duration::from_millis(800);
/// Loading the projects and the first index check can take a while.
const START_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RuntimeFile {
    version: u32,
    /// The process that wrote the file while it runs; null once it stopped.
    #[serde(default)]
    pid: Option<u32>,
    #[serde(default)]
    label: String,
    local_url: String,
    #[serde(default)]
    public_url: String,
    #[serde(default)]
    start: Option<StartDetails>,
    #[serde(default)]
    projects: Vec<RuntimeProject>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StartDetails {
    ax_binary: PathBuf,
    config_path: PathBuf,
    bind: String,
    port: u16,
    #[serde(default)]
    socket: Option<PathBuf>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RuntimeProject {
    id: String,
    #[serde(default)]
    label: String,
    local_url: String,
    #[serde(default)]
    public_url: String,
}

/// One project on a local server, ready to fill the connection form.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Discovered {
    /// The announcing server; pass it to [`start_in`].
    pub server_id: String,
    pub name: String,
    pub url: String,
    pub public_url: String,
    pub project_id: String,
    pub running: bool,
    /// The project folder, from the configuration the server was started with.
    pub folder: Option<String>,
    /// Started from a configuration file AX Admin can add an API key to and restart.
    pub can_make_key: bool,
}

/// A parsed announcement.
struct Server {
    id: String,
    pid: Option<u32>,
    origin: Url,
    start: Option<StartDetails>,
    projects: Vec<Discovered>,
}

fn is_loopback_http(url: &Url) -> bool {
    url.scheme() == "http"
        && match url.host() {
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            Some(url::Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
            None => false,
        }
}

fn short(value: &str, max: usize) -> String {
    value
        .chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect()
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Start details that can be used as they are, or `None`.
fn usable_start(start: &StartDetails, origin: &Url) -> Option<StartDetails> {
    let bind: IpAddr = start.bind.parse().ok()?;
    let name = start.ax_binary.file_name()?.to_str()?.to_ascii_lowercase();
    let usable = start.ax_binary.is_absolute()
        && name.starts_with("ax")
        && start.config_path.is_absolute()
        && (bind.is_loopback() || bind.is_unspecified())
        && start.port != 0
        && origin.port() == Some(start.port)
        && start.socket.as_ref().is_none_or(|s| s.is_absolute());
    usable.then(|| start.clone())
}

/// Parses one announcement. Anything malformed or not on this computer is dropped.
fn parse(id: &str, bytes: &[u8]) -> Option<Server> {
    if !valid_id(id) {
        return None;
    }
    let file: RuntimeFile = serde_json::from_slice(bytes).ok()?;
    if file.version != FILE_VERSION {
        return None;
    }
    let origin = Url::parse(&file.local_url).ok()?;
    if !is_loopback_http(&origin) || origin.path() != "/" {
        return None;
    }
    let label = if file.label.is_empty() {
        &file.public_url
    } else {
        &file.label
    };
    let label = label.strip_prefix("https://").unwrap_or(label);
    let label = label.strip_prefix("http://").unwrap_or(label);
    let server = short(&own_address(label.trim_end_matches('/'), &origin), 80);
    let start = file.start.as_ref().and_then(|s| usable_start(s, &origin));
    let roots = start
        .as_ref()
        .map(|s| project_roots(&s.config_path))
        .unwrap_or_default();
    let projects = file
        .projects
        .iter()
        .take(MAX_PROJECTS)
        .filter_map(|p| {
            let url = project_url(&p.local_url).ok()?;
            // A project address must be on the announced listener.
            if url.origin() != origin.origin() || url.path() != format!("/projects/{}/mcp", p.id) {
                return None;
            }
            let label = short(if p.label.is_empty() { &p.id } else { &p.label }, 64);
            Some(Discovered {
                server_id: id.to_owned(),
                name: if server.is_empty() {
                    format!("This computer / {label}")
                } else {
                    format!("{server} / {label} (this computer)")
                },
                url: url.to_string(),
                public_url: short(
                    if p.public_url.is_empty() {
                        &file.public_url
                    } else {
                        &p.public_url
                    },
                    2048,
                ),
                project_id: p.id.clone(),
                running: false,
                folder: roots.get(&p.id).cloned(),
                can_make_key: start.is_some(),
            })
        })
        .collect();
    Some(Server {
        id: id.to_owned(),
        pid: file.pid,
        origin,
        start,
        projects,
    })
}

/// The server part of a name. A public address on this computer that is not the listener
/// itself (a stale `localhost:54020` from an old configuration) gives way to the listener's
/// own address, so the name matches where the server really answers.
fn own_address(label: &str, origin: &Url) -> String {
    let host = label.split(['/', ':']).next().unwrap_or("");
    let loopback = matches!(host, "localhost" | "127.0.0.1" | "[::1]" | "::1");
    let here = match (origin.host_str(), origin.port_or_known_default()) {
        (Some(h), Some(p)) => format!("{h}:{p}"),
        _ => return label.to_owned(),
    };
    if loopback && !label.ends_with(&format!(":{}", origin.port_or_known_default().unwrap_or(0))) {
        here
    } else {
        label.to_owned()
    }
}

/// Project id → root folder from a remote MCP configuration file (`projects[].root`).
fn project_roots(config: &Path) -> std::collections::HashMap<String, String> {
    const MAX_CONFIG_BYTES: u64 = 1024 * 1024;
    let mut roots = std::collections::HashMap::new();
    let Ok(meta) = std::fs::metadata(config) else {
        return roots;
    };
    if !meta.is_file() || meta.len() > MAX_CONFIG_BYTES {
        return roots;
    }
    let Some(value) = std::fs::read(config)
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
    else {
        return roots;
    };
    for p in value["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .take(MAX_PROJECTS)
    {
        if let (Some(id), Some(root)) = (p["id"].as_str(), p["root"].as_str()) {
            let root = Path::new(root);
            let root = if root.is_absolute() {
                root.to_path_buf()
            } else {
                // A relative root is relative to the configuration's folder.
                config.parent().map(|d| d.join(root)).unwrap_or_default()
            };
            if root.is_absolute() {
                let root = root.canonicalize().unwrap_or(root);
                roots.insert(id.to_owned(), short(&root.display().to_string(), 4096));
            }
        }
    }
    roots
}

/// Every announced project, without asking the servers whether they answer
/// (for the folder of an address). Blocking: reads the announcement files.
pub fn announced(dir: &Path) -> Vec<Discovered> {
    read_dir(dir).into_iter().flat_map(|s| s.projects).collect()
}

/// Adds a new admin API key for `project` to the configuration server `id` was
/// started with (`ax mcp remote key`, run with the server's own `ax`), and
/// returns the key. The server loads it on its next start: restart it with
/// [`restart_in`]. The key is never written anywhere else.
pub async fn make_key(dir: &Path, id: &str, project: &str) -> Result<String, StartError> {
    if !valid_id(id) {
        return Err(StartError::Unknown);
    }
    let server = {
        let (dir, id) = (dir.to_owned(), id.to_owned());
        tokio::task::spawn_blocking(move || read_one(&dir, &id))
            .await
            .ok()
            .flatten()
            .ok_or(StartError::Unknown)?
    };
    if !server.projects.iter().any(|p| p.project_id == project) {
        return Err(StartError::Unknown);
    }
    let start = server.start.ok_or_else(|| {
        StartError::NotStartable(
            "This server was not started from a configuration file, so AX Admin cannot add a key to it. Paste a key instead."
                .into(),
        )
    })?;
    let key_id = format!(
        "ax-admin-{}",
        &uuid::Uuid::new_v4().simple().to_string()[..8]
    );
    let run = tokio::process::Command::new(&start.ax_binary)
        .arg("mcp")
        .arg("remote")
        .arg("key")
        .arg("--config")
        .arg(&start.config_path)
        .args([
            "--id",
            &key_id,
            "--grant",
            "admin",
            "--project",
            project,
            "--json",
        ])
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(Duration::from_secs(30), run)
        .await
        .map_err(|_| StartError::Failed("Making the API key took too long.".into()))?
        .map_err(|e| StartError::Failed(format!("Could not run ax to make the API key: {e}")))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let line = err
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("");
        return Err(StartError::Failed(format!(
            "ax could not make the API key{}",
            if line.is_empty() {
                String::new()
            } else {
                format!(": {}", short(line.trim(), 300))
            }
        )));
    }
    key_from_output(&out.stdout)
        .ok_or_else(|| StartError::Failed("ax made no API key (unexpected output).".into()))
}

/// The token in the `--json` output of `ax mcp remote key`.
fn key_from_output(stdout: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(stdout);
    let line = text
        .lines()
        .rev()
        .find(|l| l.trim_start().starts_with('{'))?;
    let value: serde_json::Value = serde_json::from_str(line).ok()?;
    let token = value["token"].as_str()?.trim();
    (!token.is_empty() && value["added"].as_bool() == Some(true)).then(|| token.to_owned())
}

fn read_one(dir: &Path, id: &str) -> Option<Server> {
    let path = dir.join(format!("{id}.json"));
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return None;
    }
    parse(id, &std::fs::read(path).ok()?)
}

fn read_dir(dir: &Path) -> Vec<Server> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut ids: Vec<String> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let id = name.strip_suffix(".json")?;
            valid_id(id).then(|| id.to_owned())
        })
        .collect();
    ids.sort();
    ids.into_iter()
        .take(MAX_FILES)
        .filter_map(|id| read_one(dir, &id))
        .collect()
}

fn health_client() -> Option<reqwest::Client> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .timeout(HEALTH_TIMEOUT)
        .build()
        .ok()
}

async fn alive(http: &reqwest::Client, origin: &Url) -> bool {
    let Ok(url) = origin.join("/health") else {
        return false;
    };
    let Ok(response) = http.get(url).send().await else {
        return false;
    };
    if !response.status().is_success() {
        return false;
    }
    let Ok(body) = response.bytes().await else {
        return false;
    };
    serde_json::from_slice::<serde_json::Value>(&body)
        .ok()
        .and_then(|v| v.get("ready").and_then(|r| r.as_bool()))
        == Some(true)
}

/// Local projects from the announcements in `dir`, sorted by name: running
/// servers, and stopped ones that can be started again. A stopped server
/// without start details (or that crashed without them) is left out.
pub async fn discover_in(dir: Option<&Path>) -> Vec<Discovered> {
    let Some(dir) = dir else {
        return Vec::new();
    };
    let dir = dir.to_owned();
    let servers = tokio::task::spawn_blocking(move || read_dir(&dir))
        .await
        .unwrap_or_default();
    let Some(http) = health_client() else {
        return Vec::new();
    };
    let handles: Vec<_> = servers
        .into_iter()
        .map(|server| {
            let http = http.clone();
            tokio::spawn(async move {
                let running = alive(&http, &server.origin).await;
                if !running && server.start.is_none() {
                    return Vec::new();
                }
                server
                    .projects
                    .into_iter()
                    .map(|p| Discovered { running, ..p })
                    .collect()
            })
        })
        .collect();
    let mut found: Vec<Discovered> = Vec::new();
    for handle in handles {
        for item in handle.await.unwrap_or_default() {
            if !found.iter().any(|f| f.url == item.url) {
                found.push(item);
            }
        }
    }
    found.sort_by(|a, b| a.name.cmp(&b.name).then(a.url.cmp(&b.url)));
    found
}

/// Live local projects from the default announcement folder.
pub async fn discover() -> Vec<Discovered> {
    discover_in(ax_utils::paths::remote_runtime_dir().as_deref()).await
}

/// Why a start did not happen. The message is shown to the user as is.
#[derive(Debug, PartialEq)]
pub enum StartError {
    /// No announcement with this id.
    Unknown,
    /// The announcement has no usable start details, or a file they name is gone.
    NotStartable(String),
    /// The process could not be started, stopped at once, or did not answer.
    Failed(String),
}

impl StartError {
    pub fn message(&self) -> String {
        match self {
            Self::Unknown => "That server is no longer known on this computer".into(),
            Self::NotStartable(m) | Self::Failed(m) => m.clone(),
        }
    }
}

/// The command line of a running process, or `None` (also on Windows, where
/// restarting from here is not offered).
#[cfg(unix)]
fn command_of(pid: u32) -> Option<String> {
    let out = std::process::Command::new("ps")
        .args(["-o", "command=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .filter(|c| !c.is_empty())
}

#[cfg(not(unix))]
fn command_of(_pid: u32) -> Option<String> {
    None
}

/// True when `command` is `ax mcp remote serve` with this server's configuration.
fn is_this_server(command: &str, start: &StartDetails) -> bool {
    let config_name = start
        .config_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    command.contains("mcp remote serve") && !config_name.is_empty() && command.contains(config_name)
}

/// Stops the running server `id` and starts it again as it last ran, so it
/// picks up the `ax` program as it is now on disk. Only the process the
/// announcement names is stopped, and only when its command line shows it is
/// that server. A server that is not running is simply started.
pub async fn restart_in(dir: &Path, id: &str, log_dir: &Path) -> Result<(), StartError> {
    if !valid_id(id) {
        return Err(StartError::Unknown);
    }
    let server = {
        let (dir, id) = (dir.to_owned(), id.to_owned());
        tokio::task::spawn_blocking(move || read_one(&dir, &id))
            .await
            .ok()
            .flatten()
            .ok_or(StartError::Unknown)?
    };
    let start = server.start.clone().ok_or_else(|| {
        StartError::NotStartable(
            "This server cannot be restarted from here: it was not started from a configuration file."
                .into(),
        )
    })?;
    let http =
        health_client().ok_or_else(|| StartError::Failed("Cannot check the server".into()))?;
    if alive(&http, &server.origin).await {
        let pid = server.pid.ok_or_else(|| {
            StartError::NotStartable(
                "The running server did not record its process; restart it where it runs.".into(),
            )
        })?;
        let command = command_of(pid).ok_or_else(|| {
            StartError::NotStartable(if cfg!(unix) {
                "The recorded process is not running; start the server where it runs.".into()
            } else {
                "Restarting from here works on macOS and Linux; restart the server where it runs."
                    .into()
            })
        })?;
        if !is_this_server(&command, &start) {
            return Err(StartError::NotStartable(
                "The recorded process is not this Ax server any more; nothing was stopped.".into(),
            ));
        }
        let stopped = std::process::Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !stopped {
            return Err(StartError::Failed(
                "Could not stop the running server.".into(),
            ));
        }
        // A running index may hold the stop up; it finishes first. The server stops
        // answering before it has released its publication lease; a new server
        // started in that window is refused, so wait until the process has exited.
        let deadline = tokio::time::Instant::now() + START_TIMEOUT;
        while alive(&http, &server.origin).await || process_running(pid) {
            if tokio::time::Instant::now() >= deadline {
                return Err(StartError::Failed(format!(
                    "The server did not stop within {} seconds (an index run may still be finishing). Try again in a moment.",
                    START_TIMEOUT.as_secs()
                )));
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
    start_in(dir, id, log_dir).await
}

/// Whether process `pid` still exists (`kill -0`). Always false where `kill` is missing.
fn process_running(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Starts the stopped server `id` from `dir` with the binary, configuration,
/// bind address and port it last ran with, and waits until it answers. Its
/// output goes to `log_dir/remote-<id>.log`. The server keeps running when
/// ax-admin stops. Starting a server that already runs does nothing.
pub async fn start_in(dir: &Path, id: &str, log_dir: &Path) -> Result<(), StartError> {
    if !valid_id(id) {
        return Err(StartError::Unknown);
    }
    let server = {
        let (dir, id) = (dir.to_owned(), id.to_owned());
        tokio::task::spawn_blocking(move || read_one(&dir, &id))
            .await
            .ok()
            .flatten()
            .ok_or(StartError::Unknown)?
    };
    let http =
        health_client().ok_or_else(|| StartError::Failed("Cannot check the server".into()))?;
    if alive(&http, &server.origin).await {
        return Ok(());
    }
    let start = server.start.ok_or_else(|| {
        StartError::NotStartable(
            "This server cannot be started from here: it was not started from a configuration file. Start it with `ax mcp remote serve --config <file>` once."
                .into(),
        )
    })?;
    if !start.ax_binary.is_file() {
        return Err(StartError::NotStartable(format!(
            "The ax program it ran with is gone: {}",
            start.ax_binary.display()
        )));
    }
    if !start.config_path.is_file() {
        return Err(StartError::NotStartable(format!(
            "Its configuration file is gone: {}",
            start.config_path.display()
        )));
    }
    std::fs::create_dir_all(log_dir)
        .map_err(|e| StartError::Failed(format!("Cannot create the log folder: {e}")))?;
    let log_path = log_dir.join(format!("remote-{}.log", server.id));
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .map_err(|e| StartError::Failed(format!("Cannot open the log file: {e}")))?;
    let log_err = log
        .try_clone()
        .map_err(|e| StartError::Failed(format!("Cannot open the log file: {e}")))?;
    let mut command = tokio::process::Command::new(&start.ax_binary);
    command
        .args(["mcp", "remote", "serve", "--config"])
        .arg(&start.config_path)
        .args(["--bind", &start.bind, "--port", &start.port.to_string()]);
    if let Some(socket) = &start.socket {
        command.arg("--socket").arg(socket);
    }
    command
        .stdin(std::process::Stdio::null())
        .stdout(log)
        .stderr(log_err)
        .kill_on_drop(false);
    // Its own process group: Ctrl+C on ax-admin does not stop the server.
    #[cfg(unix)]
    command.process_group(0);
    #[cfg(windows)]
    command.creation_flags(0x0000_0008 | 0x0000_0200); // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
    let mut child = command
        .spawn()
        .map_err(|e| StartError::Failed(format!("Cannot start ax: {e}")))?;
    let deadline = tokio::time::Instant::now() + START_TIMEOUT;
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            return Err(StartError::Failed(format!(
                "The server stopped right after starting ({status}). Its output is in {}",
                log_path.display()
            )));
        }
        if alive(&http, &server.origin).await {
            // Reap the process when it ends some day; never stop it from here.
            tokio::spawn(async move {
                let _ = child.wait().await;
            });
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            tokio::spawn(async move {
                let _ = child.wait().await;
            });
            return Err(StartError::Failed(format!(
                "The server did not answer within {} seconds. Its output is in {}",
                START_TIMEOUT.as_secs(),
                log_path.display()
            )));
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

#[cfg(test)]
mod tests {

    #[cfg(unix)]
    #[test]
    fn a_process_counts_as_running_until_it_has_exited() {
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        assert!(process_running(child.id()));
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(!process_running(child.id()));
    }

    use super::*;
    use serde_json::json;

    const ID: &str = "abc123";

    /// An absolute path on this system for a Unix-style test path: Windows needs a
    /// drive letter before it counts a path as absolute.
    fn abs(unix: &str) -> String {
        if cfg!(windows) {
            format!("C:{}", unix.replace('/', "\\"))
        } else {
            unix.to_string()
        }
    }

    fn file(local: &str, project_url: &str) -> Vec<u8> {
        serde_json::to_vec(&json!({
            "version": 1, "pid": 1, "label": "https://ax.example.com", "localUrl": local,
            "publicUrl": "https://ax.example.com",
            "projects": [{"id": "alpha", "label": "alpha", "localUrl": project_url,
                          "publicUrl": "https://ax.example.com/projects/alpha/mcp"}]
        }))
        .unwrap()
    }

    fn with_start(local: &str, port: u16, binary: &Path, config: &Path) -> Vec<u8> {
        let mut value: serde_json::Value =
            serde_json::from_slice(&file(local, &format!("{local}/projects/alpha/mcp"))).unwrap();
        value["state"] = json!("stopped");
        value["start"] =
            json!({"axBinary": binary, "configPath": config, "bind": "127.0.0.1", "port": port});
        serde_json::to_vec(&value).unwrap()
    }

    #[test]
    fn the_folder_comes_from_the_configuration_the_server_started_with() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("proj");
        std::fs::create_dir_all(&project).unwrap();
        let config = dir.path().join("remote-mcp.json");
        std::fs::write(
            &config,
            serde_json::to_vec(&json!({"projects": [{"id": "alpha", "root": project}, {"id": "beta", "root": "rel"}]})).unwrap(),
        )
        .unwrap();
        let binary = dir.path().join("ax");
        let server = parse(
            ID,
            &with_start("http://127.0.0.1:7081", 7081, &binary, &config),
        )
        .unwrap();
        let alpha = &server.projects[0];
        assert!(alpha.can_make_key);
        assert_eq!(
            alpha.folder.as_deref(),
            Some(
                project
                    .canonicalize()
                    .unwrap()
                    .display()
                    .to_string()
                    .as_str()
            )
        );
        // Without start details nothing can be read or keyed.
        let plain = parse(
            ID,
            &file(
                "http://127.0.0.1:7081",
                "http://127.0.0.1:7081/projects/alpha/mcp",
            ),
        )
        .unwrap();
        assert_eq!(plain.projects[0].folder, None);
        assert!(!plain.projects[0].can_make_key);
        let roots = project_roots(&config);
        assert!(roots["beta"].ends_with("rel"), "{roots:?}");
        assert!(project_roots(&dir.path().join("missing.json")).is_empty());
    }

    #[test]
    fn only_an_added_key_is_taken_from_the_output() {
        assert_eq!(
            key_from_output(b"note\n{\"token\":\"axk_1\",\"added\":true}\n").as_deref(),
            Some("axk_1")
        );
        assert_eq!(
            key_from_output(b"{\"token\":\"axk_1\",\"added\":false}"),
            None
        );
        assert_eq!(key_from_output(b"{\"token\":\"\",\"added\":true}"), None);
        assert_eq!(key_from_output(b"not json"), None);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn make_key_runs_the_servers_own_ax_with_the_project() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("remote-mcp.json");
        std::fs::write(&config, "{}").unwrap();
        let args = dir.path().join("args.txt");
        let binary = dir.path().join("ax");
        std::fs::write(
            &binary,
            format!(
                "#!/bin/sh\necho \"$@\" > '{}'\necho '{{\"token\":\"axk_secret\",\"added\":true}}'\n",
                args.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(
            dir.path().join(format!("{ID}.json")),
            with_start("http://127.0.0.1:7081", 7081, &binary, &config),
        )
        .unwrap();
        let token = make_key(dir.path(), ID, "alpha").await.unwrap();
        assert_eq!(token, "axk_secret");
        let ran = std::fs::read_to_string(&args).unwrap();
        assert!(ran.starts_with("mcp remote key --config "), "{ran}");
        assert!(
            ran.contains("--grant admin --project alpha --json"),
            "{ran}"
        );
        assert!(ran.contains("--id ax-admin-"), "{ran}");
        assert!(matches!(
            make_key(dir.path(), ID, "beta").await,
            Err(StartError::Unknown)
        ));
    }

    #[test]
    fn accepts_a_loopback_announcement() {
        let server = parse(
            ID,
            &file(
                "http://127.0.0.1:7081",
                "http://127.0.0.1:7081/projects/alpha/mcp",
            ),
        )
        .unwrap();
        assert_eq!(server.origin.as_str(), "http://127.0.0.1:7081/");
        assert_eq!(server.projects.len(), 1);
        assert_eq!(
            server.projects[0].url,
            "http://127.0.0.1:7081/projects/alpha/mcp"
        );
        assert_eq!(
            server.projects[0].name,
            "ax.example.com / alpha (this computer)"
        );
        assert!(server.start.is_none());
    }

    #[test]
    fn drops_anything_not_on_this_computer_or_not_matching() {
        for (local, project) in [
            (
                "http://10.0.0.5:7081",
                "http://10.0.0.5:7081/projects/alpha/mcp",
            ),
            (
                "https://127.0.0.1:7081",
                "https://127.0.0.1:7081/projects/alpha/mcp",
            ),
            (
                "http://127.0.0.1:7081/x",
                "http://127.0.0.1:7081/projects/alpha/mcp",
            ),
        ] {
            assert!(parse(ID, &file(local, project)).is_none(), "{local}");
        }
        for project in [
            "http://127.0.0.1:9999/projects/alpha/mcp",
            "https://evil.example/projects/alpha/mcp",
            "http://127.0.0.1:7081/projects/beta/mcp",
            "http://127.0.0.1:7081/projects/alpha/mcp?x=1",
        ] {
            let server = parse(ID, &file("http://127.0.0.1:7081", project)).unwrap();
            assert!(server.projects.is_empty(), "{project}");
        }
        assert!(parse(ID, b"not json").is_none());
        assert!(parse(ID, br#"{"version":2,"localUrl":"http://127.0.0.1:1"}"#).is_none());
        assert!(parse(
            "../x",
            &file(
                "http://127.0.0.1:1",
                "http://127.0.0.1:1/projects/alpha/mcp"
            )
        )
        .is_none());
    }

    #[test]
    fn start_details_must_be_local_absolute_and_match_the_address() {
        let ok = |binary: &str, config: &str, bind: &str, port: u16| {
            let value: serde_json::Value = serde_json::from_slice(&file(
                "http://127.0.0.1:7081",
                "http://127.0.0.1:7081/projects/alpha/mcp",
            ))
            .unwrap();
            let mut value = value;
            value["start"] =
                json!({"axBinary": binary, "configPath": config, "bind": bind, "port": port});
            parse(ID, &serde_json::to_vec(&value).unwrap())
                .unwrap()
                .start
                .is_some()
        };
        assert!(ok(
            &abs("/usr/local/bin/ax"),
            &abs("/etc/ax/remote.json"),
            "127.0.0.1",
            7081
        ));
        assert!(ok(
            &abs("/usr/local/bin/ax-slim"),
            &abs("/etc/ax/remote.json"),
            "0.0.0.0",
            7081
        ));
        assert!(!ok("ax", &abs("/etc/ax/remote.json"), "127.0.0.1", 7081));
        assert!(!ok(
            &abs("/bin/sh"),
            &abs("/etc/ax/remote.json"),
            "127.0.0.1",
            7081
        ));
        assert!(!ok(
            &abs("/usr/local/bin/ax"),
            "remote.json",
            "127.0.0.1",
            7081
        ));
        assert!(!ok(
            &abs("/usr/local/bin/ax"),
            &abs("/etc/ax/remote.json"),
            "10.0.0.5",
            7081
        ));
        assert!(!ok(
            &abs("/usr/local/bin/ax"),
            &abs("/etc/ax/remote.json"),
            "127.0.0.1",
            7082
        ));
    }

    async fn health_server(ready: bool) -> u16 {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let app = axum::Router::new().route(
            "/health",
            axum::routing::get(move || async move { axum::Json(json!({"ready": ready})) }),
        );
        tokio::spawn(async move { axum::serve(listener, app).await });
        port
    }

    fn closed_port() -> u16 {
        let l = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        l.local_addr().unwrap().port()
    }

    #[tokio::test]
    async fn offers_running_servers_and_startable_stopped_ones() {
        let temp = tempfile::tempdir().unwrap();
        let live = health_server(true).await;
        let not_ax = health_server(false).await;
        let closed = closed_port();
        let startable = closed_port();
        for (id, port) in [("aa", live), ("bb", not_ax), ("cc", closed)] {
            let origin = format!("http://127.0.0.1:{port}");
            std::fs::write(
                temp.path().join(format!("{id}.json")),
                file(&origin, &format!("{origin}/projects/alpha/mcp")),
            )
            .unwrap();
        }
        let origin = format!("http://127.0.0.1:{startable}");
        std::fs::write(
            temp.path().join("dd.json"),
            with_start(
                &origin,
                startable,
                Path::new(&abs("/usr/local/bin/ax")),
                Path::new(&abs("/etc/ax.json")),
            ),
        )
        .unwrap();
        std::fs::write(temp.path().join(".tmp.json"), b"{}").unwrap();
        let found = discover_in(Some(temp.path())).await;
        let summary: Vec<_> = found
            .iter()
            .map(|d| (d.server_id.as_str(), d.running))
            .collect();
        assert_eq!(summary.len(), 2, "{summary:?}");
        assert!(summary.contains(&("aa", true)));
        assert!(summary.contains(&("dd", false)));
        assert!(discover_in(Some(&temp.path().join("missing")))
            .await
            .is_empty());
        assert!(discover_in(None).await.is_empty());
    }

    #[tokio::test]
    async fn start_refuses_unknown_and_unstartable_servers() {
        let temp = tempfile::tempdir().unwrap();
        let logs = temp.path().join("logs");
        assert_eq!(
            start_in(temp.path(), "../x", &logs).await,
            Err(StartError::Unknown)
        );
        assert_eq!(
            start_in(temp.path(), "ee", &logs).await,
            Err(StartError::Unknown)
        );
        let port = closed_port();
        let origin = format!("http://127.0.0.1:{port}");
        std::fs::write(
            temp.path().join("ff.json"),
            file(&origin, &format!("{origin}/projects/alpha/mcp")),
        )
        .unwrap();
        assert!(matches!(
            start_in(temp.path(), "ff", &logs).await,
            Err(StartError::NotStartable(_))
        ));
        std::fs::write(
            temp.path().join("ff.json"),
            with_start(
                &origin,
                port,
                &temp.path().join("ax-missing"),
                &temp.path().join("c.json"),
            ),
        )
        .unwrap();
        let Err(StartError::NotStartable(message)) = start_in(temp.path(), "ff", &logs).await
        else {
            panic!("missing binary must not start");
        };
        assert!(message.contains("ax program"));
    }

    #[tokio::test]
    async fn start_of_a_running_server_does_nothing() {
        let temp = tempfile::tempdir().unwrap();
        let live = health_server(true).await;
        let origin = format!("http://127.0.0.1:{live}");
        std::fs::write(
            temp.path().join("aa.json"),
            with_start(
                &origin,
                live,
                Path::new("/nonexistent/ax"),
                Path::new("/nonexistent.json"),
            ),
        )
        .unwrap();
        assert_eq!(
            start_in(temp.path(), "aa", &temp.path().join("logs")).await,
            Ok(())
        );
    }

    #[test]
    fn only_this_servers_command_line_counts() {
        let start = StartDetails {
            ax_binary: "/usr/local/bin/ax".into(),
            config_path: "/Users/me/proj/.ax/remote-mcp.json".into(),
            bind: "127.0.0.1".into(),
            port: 7081,
            socket: None,
        };
        assert!(is_this_server(
            "/usr/local/bin/ax mcp remote serve --config ./.ax/remote-mcp.json --port 7081",
            &start
        ));
        assert!(!is_this_server(
            "/usr/local/bin/ax mcp remote serve --config ./other.json",
            &start
        ));
        assert!(!is_this_server("vim remote-mcp.json", &start));
    }

    #[tokio::test]
    async fn restart_refuses_unknown_and_unrestartable_servers() {
        let temp = tempfile::tempdir().unwrap();
        let logs = temp.path().join("logs");
        assert_eq!(
            restart_in(temp.path(), "../x", &logs).await,
            Err(StartError::Unknown)
        );
        let live = health_server(true).await;
        let origin = format!("http://127.0.0.1:{live}");
        // Running, but without start details: never stopped from here.
        std::fs::write(
            temp.path().join("aa.json"),
            file(&origin, &format!("{origin}/projects/alpha/mcp")),
        )
        .unwrap();
        assert!(matches!(
            restart_in(temp.path(), "aa", &logs).await,
            Err(StartError::NotStartable(_))
        ));
        // Running with start details but a pid that is not this server: nothing is stopped.
        let mut value: serde_json::Value = serde_json::from_slice(&with_start(
            &origin,
            live,
            Path::new(&abs("/usr/local/bin/ax")),
            Path::new(&abs("/tmp/remote-mcp.json")),
        ))
        .unwrap();
        value["pid"] = json!(std::process::id());
        std::fs::write(
            temp.path().join("bb.json"),
            serde_json::to_vec(&value).unwrap(),
        )
        .unwrap();
        let Err(StartError::NotStartable(message)) = restart_in(temp.path(), "bb", &logs).await
        else {
            panic!("a pid of another process must not be stopped");
        };
        // Windows cannot read the process command line here, so it refuses with its own message.
        let expected = if cfg!(windows) {
            "restart the server where it runs"
        } else {
            "nothing was stopped"
        };
        assert!(message.contains(expected), "{message}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_server_that_exits_at_once_is_reported_with_its_log() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let binary = temp.path().join("ax-fake");
        std::fs::write(&binary, "#!/bin/sh\necho \"started with $*\"\nexit 3\n").unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
        let config = temp.path().join("remote.json");
        std::fs::write(&config, "{}").unwrap();
        let port = closed_port();
        let origin = format!("http://127.0.0.1:{port}");
        std::fs::write(
            temp.path().join("ab.json"),
            with_start(&origin, port, &binary, &config),
        )
        .unwrap();
        let logs = temp.path().join("logs");
        let Err(StartError::Failed(message)) = start_in(temp.path(), "ab", &logs).await else {
            panic!("an exiting server must be reported");
        };
        assert!(
            message.contains("stopped right after starting"),
            "{message}"
        );
        let log = std::fs::read_to_string(logs.join("remote-ab.log")).unwrap();
        assert!(
            log.contains(&format!(
                "mcp remote serve --config {} --bind 127.0.0.1 --port {port}",
                config.display()
            )),
            "{log}"
        );
    }

    #[test]
    fn a_stale_loopback_public_address_gives_way_to_the_listener() {
        let origin = Url::parse("http://127.0.0.1:7081/").unwrap();
        assert_eq!(own_address("localhost:54020", &origin), "127.0.0.1:7081");
        assert_eq!(own_address("localhost:7081", &origin), "localhost:7081");
        assert_eq!(own_address("ax.example.com", &origin), "ax.example.com");
        assert_eq!(own_address("mcp.wenneker.dev", &origin), "mcp.wenneker.dev");
    }
}

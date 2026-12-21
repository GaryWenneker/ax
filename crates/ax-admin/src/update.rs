//! Release check and one-click update for AX Admin and the ax beside it.
//!
//! The check asks the same places as the installers and `ax upgrade --check`:
//! the latest-release page on GitHub and `getax.wenneker.io/releases/latest.txt`,
//! and takes the newer answer. The answer is kept for six hours (in memory and in
//! `<home>/update-check.json`); a failed check is tried again after an hour.
//! An offline computer simply sees no update: nothing here ever fails a page.
//!
//! The update runs the official installers (`install-slim` for ax,
//! `install-admin` for the standalone ax-admin) with the folder of the program
//! that is running, then restarts what must run the new build: the local Ax
//! server of the active connection and AX Admin itself.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// What the website says the newest release is.
pub const LATEST_URL: &str = "https://getax.wenneker.io/releases/latest.txt";
/// GitHub redirects this to `/releases/tag/<newest tag>`.
pub const GITHUB_LATEST_URL: &str = "https://github.com/GaryWenneker/ax/releases/latest";
const RELEASES_URL: &str = "https://github.com/GaryWenneker/ax/releases";
/// Where the installers are published.
pub const INSTALLER_BASE: &str = "https://getax.wenneker.io";
/// How long an answer is used before the next check.
pub const CACHE_TTL: Duration = Duration::from_secs(6 * 3600);
/// How long a failed check is remembered.
pub const FAILURE_BACKOFF: Duration = Duration::from_secs(3600);
const CHECK_TIMEOUT: Duration = Duration::from_secs(8);
const INSTALL_TIMEOUT: Duration = Duration::from_secs(600);
const VERSION_TIMEOUT: Duration = Duration::from_secs(20);
const LOG_LINES: usize = 200;

/// Only in test mode (`AX_ADMIN_SECRET_STORE=memory`): the newest release to
/// report instead of asking the network.
pub const TEST_LATEST_ENV: &str = "AX_ADMIN_TEST_LATEST";
/// Only in test mode: a folder (or address) with stand-in installers.
pub const TEST_INSTALLER_ENV: &str = "AX_ADMIN_TEST_INSTALLER_BASE";
/// Set on a restarted AX Admin: wait for the port the old process still holds.
pub const RESTARTED_ENV: &str = "AX_ADMIN_RESTARTED";

/// The command that updates ax on another computer.
pub const REMOTE_COMMAND_UNIX: &str = "curl -fsSL https://getax.wenneker.io/install-slim.sh | sh";
pub const REMOTE_COMMAND_WINDOWS: &str = "irm https://getax.wenneker.io/install-slim.ps1 | iex";

/// Test mode: the automated UI tests run with keys in memory only.
pub fn test_mode() -> bool {
    std::env::var("AX_ADMIN_SECRET_STORE").as_deref() == Ok("memory")
}

fn check_disabled() -> bool {
    matches!(
        std::env::var("AX_NO_UPDATE_CHECK").as_deref(),
        Ok("1") | Ok("true") | Ok("yes")
    )
}

/// `major.minor.patch` of a release. A pre-release (`-rc.1`) or build
/// suffix (`+abc`) is not a release and gives `None`.
pub fn parse_release(version: &str) -> Option<(u64, u64, u64)> {
    let t = version.trim();
    let t = t.strip_prefix('v').unwrap_or(t);
    if t.contains('-') || t.contains('+') {
        return None;
    }
    let mut parts = t.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// The first `x.y.z` in a line of text (`ax 2026.11.0 (headless)`, with or
/// without colours).
pub fn find_version(text: &str) -> Option<String> {
    text.split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .map(|word| word.trim_matches('.'))
        .find(|word| parse_release(word).is_some())
        .map(str::to_owned)
}

/// True when `latest` is a release newer than `current`.
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (
        parse_release(latest),
        find_version(current).as_deref().and_then(parse_release),
    ) {
        (Some(latest), Some(current)) => latest > current,
        _ => false,
    }
}

/// The release notes of `version` on GitHub.
pub fn release_notes_url(version: &str) -> String {
    format!("{RELEASES_URL}/tag/v{}", version.trim_start_matches('v'))
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// The last answer, kept on disk so a restart does not ask again.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CheckCache {
    pub checked_at: i64,
    #[serde(default)]
    pub latest: Option<String>,
    #[serde(default)]
    pub failed_at: Option<i64>,
}

/// Whether the network must be asked: no answer yet, an answer older than
/// [`CACHE_TTL`], or `force`. A recent failure waits [`FAILURE_BACKOFF`],
/// also when forced, so a page that keeps asking does not hammer the network.
pub fn needs_check(cache: Option<&CheckCache>, now: i64, force: bool) -> bool {
    let Some(cache) = cache else { return true };
    let within = |at: i64, span: Duration| {
        let age = now.saturating_sub(at);
        age >= 0 && (age as u64) < span.as_secs()
    };
    if cache
        .failed_at
        .is_some_and(|at| within(at, FAILURE_BACKOFF))
    {
        return false;
    }
    force || cache.latest.is_none() || !within(cache.checked_at, CACHE_TTL)
}

fn http_client(timeout: Duration) -> Result<reqwest::Client, String> {
    // Proxies come from the environment, as for ax's other downloads.
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::limited(5))
        .timeout(timeout)
        .user_agent(concat!("ax-admin/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())
}

/// The newer of two release versions; one that is no release does not count.
pub fn newest_release(a: Option<&str>, b: Option<&str>) -> Option<String> {
    let parsed = |v: Option<&str>| v.and_then(parse_release);
    let best = match (parsed(a), parsed(b)) {
        (Some(a), Some(b)) => a.max(b),
        (Some(v), None) | (None, Some(v)) => v,
        (None, None) => return None,
    };
    Some(format!("{}.{}.{}", best.0, best.1, best.2))
}

/// The newest release: the newer of GitHub's latest-release page and the
/// website's pointer. GitHub names a release once all its programs are
/// published. The pointer moves later, by a pull request, and can stay behind
/// (it did for a day when a documentation test stopped that pull request), so
/// it alone would hide a release the installers already install. Either
/// answer is enough; both must fail for an error.
pub async fn resolve_latest(latest_url: &str, github_url: &str) -> Result<String, String> {
    let client = http_client(CHECK_TIMEOUT)?;
    let mut errors = Vec::new();
    let github = match client.get(github_url).send().await {
        Ok(response) => {
            let path = response.url().path().to_owned();
            let tag = path
                .rsplit_once("/releases/tag/")
                .map(|(_, tag)| tag.to_owned())
                .filter(|tag| parse_release(tag).is_some());
            if tag.is_none() {
                errors.push(format!("{github_url} named no release"));
            }
            tag
        }
        Err(e) => {
            errors.push(format!("{github_url}: {e}"));
            None
        }
    };
    let pointer = match client.get(latest_url).send().await {
        Ok(response) if response.status().is_success() => {
            let text = response.text().await.unwrap_or_default();
            if parse_release(&text).is_none() {
                errors.push(format!("{latest_url} holds no release version"));
            }
            Some(text)
        }
        Ok(response) => {
            errors.push(format!("{latest_url} answered {}", response.status()));
            None
        }
        Err(e) => {
            errors.push(format!("{latest_url}: {e}"));
            None
        }
    };
    newest_release(github.as_deref(), pointer.as_deref()).ok_or_else(|| errors.join("; "))
}

/// How AX Admin was started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Host {
    /// The standalone `ax-admin` program.
    Standalone,
    /// `ax admin`, inside ax. `full` is the full ax, which updates itself.
    Ax { full: bool },
}

/// An ax program on this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalAx {
    pub path: PathBuf,
    pub version: String,
    pub headless: bool,
}

/// One thing the update does, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Run `install-slim` into the folder of this ax.
    InstallAx(PathBuf),
    /// Run `install-admin` into the folder of this ax-admin.
    InstallAdmin(PathBuf),
    /// `<ax> admin prepare`: fetch and check the interface of the new ax.
    PrepareUi(PathBuf),
    /// Record and stop the processes that run the binaries being replaced
    /// (short calls are waited for).
    StopProcesses,
    /// Start the stopped servers again with the command lines they had.
    StartProcesses,
    /// Restart the local Ax server the active connection uses.
    RestartServer { id: String, name: String },
    /// Start AX Admin again on the new program.
    RestartAdmin,
}

impl Step {
    fn id(&self) -> &'static str {
        match self {
            Step::InstallAx(_) => "ax",
            Step::InstallAdmin(_) => "admin",
            Step::PrepareUi(_) => "interface",
            Step::RestartServer { .. } => "server",
            Step::StopProcesses => "stop",
            Step::StartProcesses => "start",
            Step::RestartAdmin => "restart",
        }
    }

    fn label(&self, latest: &str) -> String {
        match self {
            Step::InstallAx(_) => format!("Update ax to {latest}"),
            Step::InstallAdmin(_) => format!("Update AX Admin to {latest}"),
            Step::PrepareUi(_) => format!("Get the AX Admin interface of {latest}"),
            Step::RestartServer { name, .. } => format!("Restart the local Ax server ({name})"),
            Step::StopProcesses => "Stop the ax processes that use the old programs".into(),
            Step::StartProcesses => "Start the stopped ax servers again".into(),
            Step::RestartAdmin => "Restart AX Admin".into(),
        }
    }
}

/// What the plan is made from.
#[derive(Debug, Clone)]
pub struct PlanInput<'a> {
    pub host: &'a Host,
    /// The program that runs AX Admin.
    pub exe: Option<&'a Path>,
    pub admin_version: &'a str,
    /// For the standalone ax-admin: the ax found beside it.
    pub ax: Option<&'a LocalAx>,
    pub latest: &'a str,
    /// The local server of the active connection: (id, name).
    pub server: Option<(&'a str, &'a str)>,
    /// The version that server reports, when the page knows it.
    pub server_version: Option<&'a str>,
    /// Allow a program in a build folder (tests only).
    pub allow_build_dir: bool,
}

/// A program in a Cargo build folder: it is updated by building it again.
pub fn is_build_dir(path: &Path) -> bool {
    path.components().any(|c| {
        c.as_os_str()
            .to_str()
            .is_some_and(|name| name == "target" || name.starts_with("target-"))
    })
}

/// The steps of the update, or why AX Admin cannot do it here. An empty
/// list means everything here is up to date.
pub fn plan(input: &PlanInput<'_>) -> Result<Vec<Step>, String> {
    let exe = input
        .exe
        .ok_or_else(|| "AX Admin cannot find its own program file.".to_string())?;
    if !input.allow_build_dir && is_build_dir(exe) {
        return Err(format!(
            "This is a local build ({}). Build it again to update it.",
            exe.display()
        ));
    }
    let server_old = input
        .server_version
        .is_some_and(|v| is_newer(input.latest, v));
    let mut steps = Vec::new();
    match input.host {
        Host::Ax { full: true } => {
            return Err(
                "This is the full ax, which updates itself: run `ax upgrade` in a terminal, then start `ax admin` again."
                    .into(),
            )
        }
        Host::Ax { full: false } => {
            let installing = is_newer(input.latest, input.admin_version);
            if installing {
                steps.push(Step::StopProcesses);
                steps.push(Step::InstallAx(exe.to_owned()));
                steps.push(Step::PrepareUi(exe.to_owned()));
                steps.push(Step::StartProcesses);
            } else if let Some((id, name)) = input.server.filter(|_| server_old) {
                // ax is current but the local server still runs an older build.
                steps.push(Step::RestartServer {
                    id: id.into(),
                    name: name.into(),
                });
            }
            if installing {
                steps.push(Step::RestartAdmin);
            }
        }
        Host::Standalone => {
            let mut installs = Vec::new();
            if let Some(ax) = input.ax {
                let in_build = !input.allow_build_dir && is_build_dir(&ax.path);
                if ax.headless && !in_build && is_newer(input.latest, &ax.version) {
                    installs.push(Step::InstallAx(ax.path.clone()));
                }
            }
            let ax_installed = !installs.is_empty();
            let admin = is_newer(input.latest, input.admin_version);
            if admin {
                installs.push(Step::InstallAdmin(exe.to_owned()));
            }
            if !installs.is_empty() {
                steps.push(Step::StopProcesses);
                steps.extend(installs);
                steps.push(Step::StartProcesses);
            }
            if !ax_installed {
                if let Some((id, name)) = input.server.filter(|_| server_old) {
                    steps.push(Step::RestartServer {
                        id: id.into(),
                        name: name.into(),
                    });
                }
            }
            if admin {
                steps.push(Step::RestartAdmin);
            }
        }
    }
    Ok(steps)
}

/// The program files the steps replace, and which of them is ax-admin.
pub fn replaced(steps: &[Step]) -> (Vec<PathBuf>, Option<PathBuf>) {
    let mut files = Vec::new();
    let mut admin = None;
    for step in steps {
        match step {
            Step::InstallAx(p) => files.push(p.clone()),
            Step::InstallAdmin(p) => {
                files.push(p.clone());
                admin = Some(p.clone());
            }
            _ => {}
        }
    }
    (files, admin)
}

/// The processes the update stops, in the order it stops them.
pub fn inventory(steps: &[Step]) -> Vec<crate::processes::Running> {
    let (files, admin) = replaced(steps);
    if files.is_empty() {
        return Vec::new();
    }
    crate::processes::list(&files, admin.as_deref(), std::process::id())
}

/// The program `ax` on this computer, for the standalone ax-admin: `AX_BIN`,
/// then `PATH`, then the folders the installers use.
pub fn find_ax() -> Option<PathBuf> {
    let name = if cfg!(windows) { "ax.exe" } else { "ax" };
    let mut candidates = Vec::new();
    if let Some(bin) = std::env::var_os("AX_BIN").filter(|v| !v.is_empty()) {
        candidates.push(PathBuf::from(bin));
    }
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path).map(|dir| dir.join(name)));
    }
    if cfg!(windows) {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            candidates.push(PathBuf::from(local).join("ax-slim").join("bin").join(name));
        }
    } else if let Some(home) = std::env::var_os("HOME") {
        candidates.push(PathBuf::from(home).join(".local").join("bin").join(name));
        candidates.push(PathBuf::from("/usr/local/bin").join(name));
    }
    candidates.into_iter().find(|p| p.is_file())
}

fn quiet(command: &mut tokio::process::Command) {
    command
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
}

/// The version a program reports (`<path> version`).
pub async fn program_version(path: &Path) -> Option<(String, bool)> {
    let mut command = tokio::process::Command::new(path);
    command.arg("version");
    quiet(&mut command);
    let output = tokio::time::timeout(VERSION_TIMEOUT, command.output())
        .await
        .ok()?
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.lines().find(|line| find_version(line).is_some())?;
    Some((find_version(line)?, line.contains("(headless)")))
}

/// The state of one step, as the page shows it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepState {
    pub id: &'static str,
    pub label: String,
    /// `pending`, `running`, `done`, `skipped` or `failed`.
    pub state: &'static str,
    pub detail: String,
}

/// The running or last update.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    /// `idle`, `running`, `done`, `failed` or `restarting`.
    pub state: &'static str,
    pub target: String,
    pub steps: Vec<StepState>,
    pub message: String,
    pub log: VecDeque<String>,
}

impl Default for Job {
    fn default() -> Self {
        Self {
            state: "idle",
            target: String::new(),
            steps: Vec::new(),
            message: String::new(),
            log: VecDeque::new(),
        }
    }
}

impl Job {
    fn add_log(&mut self, text: &str) {
        for line in text.lines() {
            let line: String = line.chars().filter(|c| !c.is_control()).collect();
            if line.trim().is_empty() {
                continue;
            }
            if self.log.len() >= LOG_LINES {
                self.log.pop_front();
            }
            self.log.push_back(line);
        }
    }
}

/// How AX Admin runs, set once when it starts.
#[derive(Debug, Clone)]
pub struct Setup {
    pub host: Host,
    pub exe: Option<PathBuf>,
    /// The arguments that start this AX Admin again (without the program).
    pub restart_args: Vec<String>,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            host: Host::Standalone,
            exe: std::env::current_exe().ok(),
            restart_args: Vec::new(),
        }
    }
}

#[derive(Default)]
struct Known {
    cache: Option<CheckCache>,
    ax: Option<Option<LocalAx>>,
}

/// The update check and the update job of one AX Admin.
pub struct Updater {
    home: PathBuf,
    log_dir: PathBuf,
    /// Changes with every start, so the page sees that a restart happened.
    pub instance: String,
    setup: Mutex<Setup>,
    known: tokio::sync::Mutex<Known>,
    job: Arc<Mutex<Job>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Updater {
    pub fn new(home: &Path) -> Self {
        Self {
            home: home.to_owned(),
            log_dir: home.join("logs"),
            instance: uuid::Uuid::new_v4().simple().to_string(),
            setup: Mutex::new(Setup::default()),
            known: tokio::sync::Mutex::new(Known::default()),
            job: Arc::new(Mutex::new(Job::default())),
        }
    }

    pub fn configure(&self, setup: Setup) {
        *lock(&self.setup) = setup;
    }

    pub fn setup(&self) -> Setup {
        lock(&self.setup).clone()
    }

    pub fn job(&self) -> Job {
        lock(&self.job).clone()
    }

    fn cache_path(&self) -> PathBuf {
        self.home.join("update-check.json")
    }

    fn read_cache(&self) -> Option<CheckCache> {
        std::fs::read(self.cache_path())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
    }

    fn write_cache(&self, cache: &CheckCache) {
        if let Ok(bytes) = serde_json::to_vec(cache) {
            let _ = std::fs::create_dir_all(&self.home);
            let _ = std::fs::write(self.cache_path(), bytes);
        }
    }

    /// The newest release, or `None` when it is not known (offline, check off).
    pub async fn latest(&self, force: bool) -> (Option<String>, i64) {
        if test_mode() {
            if let Some(v) = std::env::var(TEST_LATEST_ENV)
                .ok()
                .filter(|v| !v.is_empty())
            {
                return (Some(v.trim_start_matches('v').to_owned()), now_secs());
            }
        }
        if check_disabled() {
            return (None, 0);
        }
        let mut known = self.known.lock().await;
        if known.cache.is_none() {
            known.cache = self.read_cache();
        }
        let now = now_secs();
        if needs_check(known.cache.as_ref(), now, force) {
            let mut cache = known.cache.clone().unwrap_or_default();
            match resolve_latest(LATEST_URL, GITHUB_LATEST_URL).await {
                Ok(latest) => {
                    cache = CheckCache {
                        checked_at: now,
                        latest: Some(latest),
                        failed_at: None,
                    };
                }
                Err(error) => {
                    tracing::debug!("update check failed: {error}");
                    cache.failed_at = Some(now);
                }
            }
            self.write_cache(&cache);
            known.cache = Some(cache);
        }
        let cache = known.cache.clone().unwrap_or_default();
        (cache.latest, cache.checked_at)
    }

    /// The ax beside this AX Admin (the program itself under `ax admin`).
    pub async fn local_ax(&self, force: bool) -> Option<LocalAx> {
        let setup = self.setup();
        if let Host::Ax { full } = setup.host {
            return setup.exe.map(|path| LocalAx {
                path,
                version: crate::cli::VERSION.to_owned(),
                headless: !full,
            });
        }
        let mut known = self.known.lock().await;
        if force || known.ax.is_none() {
            let found = match find_ax() {
                Some(path) => program_version(&path)
                    .await
                    .map(|(version, headless)| LocalAx {
                        path,
                        version,
                        headless,
                    }),
                None => None,
            };
            known.ax = Some(found);
        }
        known.ax.clone().flatten()
    }

    /// Everything the page needs for the banner.
    /// `with_processes`: also list the ax processes the update would stop.
    pub async fn status(
        &self,
        force: bool,
        server: Option<(String, String)>,
        with_processes: bool,
    ) -> Value {
        let setup = self.setup();
        let (latest, checked_at) = self.latest(force).await;
        let ax = self.local_ax(force).await;
        let admin_version = crate::cli::VERSION;
        let program = match setup.host {
            Host::Standalone => "ax-admin",
            Host::Ax { .. } => "ax admin",
        };
        let mut planned = Vec::new();
        let (available, can_update, blocked) = match latest.as_deref() {
            None => (false, false, None),
            Some(latest) => {
                let ax_old = ax.as_ref().is_some_and(|ax| is_newer(latest, &ax.version));
                let available = ax_old || is_newer(latest, admin_version);
                match plan(&PlanInput {
                    host: &setup.host,
                    exe: setup.exe.as_deref(),
                    admin_version,
                    ax: ax.as_ref(),
                    latest,
                    server: server
                        .as_ref()
                        .map(|(id, name)| (id.as_str(), name.as_str())),
                    server_version: None,
                    allow_build_dir: test_mode(),
                }) {
                    Ok(steps) => {
                        let can = !steps.is_empty();
                        planned = steps;
                        (available, can, None)
                    }
                    Err(reason) => (available, false, Some(reason)),
                }
            }
        };
        let processes = if with_processes && !planned.is_empty() {
            tokio::task::spawn_blocking(move || inventory(&planned))
                .await
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        json!({
            "processes": processes,
            "instance": self.instance,
            "program": program,
            "adminVersion": admin_version,
            "ax": ax,
            "latest": latest,
            "checkedAt": checked_at,
            "releaseNotes": latest.as_deref().map(release_notes_url),
            "updateAvailable": available,
            "canUpdate": can_update,
            "blocked": blocked,
            "serverIsLocal": server.is_some(),
            "remoteCommand": REMOTE_COMMAND_UNIX,
            "remoteCommandWindows": REMOTE_COMMAND_WINDOWS,
            "job": self.job(),
        })
    }

    /// Starts the update. Fails when one is running or there is nothing to do.
    pub async fn start(
        self: &Arc<Self>,
        server: Option<(String, String)>,
        server_version: Option<String>,
        runtime_dir: Option<PathBuf>,
    ) -> Result<Job, String> {
        if lock(&self.job).state == "running" || lock(&self.job).state == "restarting" {
            return Err("An update is already running.".into());
        }
        let setup = self.setup();
        let (latest, _) = self.latest(true).await;
        let latest = latest.ok_or_else(|| {
            "The newest release could not be found. Check the network and try again.".to_string()
        })?;
        let ax = self.local_ax(true).await;
        let steps = plan(&PlanInput {
            host: &setup.host,
            exe: setup.exe.as_deref(),
            admin_version: crate::cli::VERSION,
            ax: ax.as_ref(),
            latest: &latest,
            server: server
                .as_ref()
                .map(|(id, name)| (id.as_str(), name.as_str())),
            server_version: server_version.as_deref(),
            allow_build_dir: test_mode(),
        })?;
        if steps.is_empty() {
            return Err(format!("Everything here already runs {latest}."));
        }
        let installers = installer_base()?;
        {
            let mut job = lock(&self.job);
            *job = Job {
                state: "running",
                target: latest.clone(),
                steps: steps
                    .iter()
                    .map(|step| StepState {
                        id: step.id(),
                        label: step.label(&latest),
                        state: "pending",
                        detail: String::new(),
                    })
                    .collect(),
                message: format!("Updating to {latest}…"),
                log: VecDeque::new(),
            };
        }
        let this = self.clone();
        tokio::spawn(async move {
            this.run(steps, latest, installers, setup, runtime_dir)
                .await;
        });
        Ok(self.job())
    }

    fn mark(&self, index: usize, state: &'static str, detail: impl Into<String>) {
        let mut job = lock(&self.job);
        if let Some(step) = job.steps.get_mut(index) {
            step.state = state;
            step.detail = detail.into();
        }
    }

    fn log(&self, text: &str) {
        lock(&self.job).add_log(text);
    }

    async fn run(
        self: Arc<Self>,
        steps: Vec<Step>,
        latest: String,
        installers: String,
        setup: Setup,
        runtime_dir: Option<PathBuf>,
    ) {
        // What was stopped, to start exactly those again.
        let mut stopped: Vec<crate::processes::Running> = Vec::new();
        let mut editors = 0usize;
        for (index, step) in steps.iter().enumerate() {
            self.mark(index, "running", "");
            let outcome = match step {
                Step::StopProcesses => {
                    let all = {
                        let steps = steps.clone();
                        tokio::task::spawn_blocking(move || inventory(&steps))
                            .await
                            .unwrap_or_default()
                    };
                    let (detail, servers, stdio) = self.stop_processes(&all).await;
                    stopped = servers;
                    editors = stdio;
                    Ok(detail)
                }
                Step::StartProcesses => Ok(self.start_processes(&stopped, editors).await),
                Step::InstallAx(bin) => {
                    self.install(&installers, Installer::Ax, bin, &latest).await
                }
                Step::InstallAdmin(bin) => {
                    self.install(&installers, Installer::Admin, bin, &latest)
                        .await
                }
                Step::PrepareUi(ax) => self.prepare_ui(ax).await,
                Step::RestartServer { id, .. } => match runtime_dir.as_deref() {
                    Some(dir) => match crate::discover::restart_in(dir, id, &self.log_dir).await {
                        Ok(()) => Ok("Runs the new build.".to_string()),
                        Err(e) => {
                            // The update itself worked; the server keeps running the old build.
                            self.mark(index, "skipped", e.message());
                            continue;
                        }
                    },
                    None => {
                        self.mark(index, "skipped", "Restart it where it runs.");
                        continue;
                    }
                },
                Step::RestartAdmin => match self.restart_admin(&setup) {
                    Ok(()) => {
                        self.mark(index, "done", "Starting again…");
                        let mut job = lock(&self.job);
                        job.state = "restarting";
                        job.message = format!(
                            "AX Admin {latest} is starting. This page reconnects by itself."
                        );
                        drop(job);
                        tokio::spawn(async {
                            // Time for the page to read the last state.
                            tokio::time::sleep(Duration::from_millis(1500)).await;
                            std::process::exit(0);
                        });
                        return;
                    }
                    Err(e) => Err(e),
                },
            };
            match outcome {
                Ok(detail) => self.mark(index, "done", detail),
                Err(error) => {
                    self.mark(index, "failed", error.clone());
                    // The old programs are still in place: start what was stopped.
                    let again = if stopped.is_empty() {
                        String::new()
                    } else {
                        format!(" {}", self.start_processes(&stopped, editors).await)
                    };
                    let mut job = lock(&self.job);
                    job.state = "failed";
                    job.message = format!("The update stopped: {error}.{again}");
                    return;
                }
            }
        }
        // Fresh versions for the next status.
        *self.known.lock().await = Known::default();
        let mut job = lock(&self.job);
        job.state = "done";
        job.message = format!("Everything here runs {latest} now.");
    }

    /// Waits for short calls, then stops editors' MCP servers and servers.
    /// Returns the summary, the stopped servers and the number of editors'
    /// MCP servers stopped.
    async fn stop_processes(
        &self,
        all: &[crate::processes::Running],
    ) -> (String, Vec<crate::processes::Running>, usize) {
        use crate::processes::{stop, stop_order, wait_gone, Kind};
        let mut servers = Vec::new();
        let (mut waited, mut busy, mut stdio, mut stuck) = (0, 0, 0, Vec::new());
        for r in stop_order(all) {
            match r.kind {
                Kind::ShortLived => {
                    waited += 1;
                    if !wait_gone(r.pid, Duration::from_secs(5)).await {
                        busy += 1;
                        self.log(&format!("still running: {}", r.shown));
                    }
                }
                Kind::Stdio | Kind::Server => {
                    self.log(&format!("stopping {} (pid {})", r.shown, r.pid));
                    let gone = stop(r.pid) && wait_gone(r.pid, Duration::from_secs(15)).await;
                    if !gone {
                        stuck.push(r.shown.clone());
                    }
                    if r.kind == Kind::Stdio {
                        stdio += 1;
                    } else {
                        servers.push(r.clone());
                    }
                }
                Kind::Helper => {
                    // It ends with its parent, which is stopped by now.
                    if !wait_gone(r.pid, Duration::from_secs(3)).await {
                        stop(r.pid);
                    }
                }
                Kind::ThisAdmin => {}
            }
        }
        let mut parts = Vec::new();
        if !servers.is_empty() {
            parts.push(format!("Stopped {} server(s)", servers.len()));
        }
        if stdio > 0 {
            parts.push(format!(
                "stopped {stdio} MCP server(s) of editors or agents"
            ));
        }
        if waited > 0 {
            parts.push(format!("waited for {waited} short call(s)"));
        }
        if busy > 0 {
            parts.push(format!(
                "{busy} still running (they keep the old version until they end)"
            ));
        }
        if !stuck.is_empty() {
            parts.push(format!("did not stop: {}", stuck.join("; ")));
        }
        let detail = if parts.is_empty() {
            "No other ax process was running.".to_string()
        } else {
            format!("{}.", parts.join(", "))
        };
        (detail, servers, stdio)
    }

    /// Starts the stopped servers again with their own command lines.
    async fn start_processes(
        &self,
        stopped: &[crate::processes::Running],
        editors: usize,
    ) -> String {
        use crate::processes::{alive, list, restart_order, start_again};
        let _ = std::fs::create_dir_all(&self.log_dir);
        let mut started = Vec::new();
        let mut failed = Vec::new();
        let files: Vec<PathBuf> = stopped.iter().map(|r| r.program.clone()).collect();
        let now_running = {
            let files = files.clone();
            tokio::task::spawn_blocking(move || list(&files, None, std::process::id()))
                .await
                .unwrap_or_default()
        };
        for r in restart_order(stopped) {
            // Something else (a service manager) may have started it already.
            if now_running
                .iter()
                .any(|n| n.program == r.program && n.args == r.args)
            {
                started.push(format!("{} (already running)", r.shown));
                continue;
            }
            let log = self.log_dir.join(format!("restart-{}.log", r.pid));
            match start_again(r, &log) {
                Ok(pid) => {
                    tokio::time::sleep(Duration::from_millis(1500)).await;
                    if alive(pid) {
                        self.log(&format!("started {} (pid {pid})", r.shown));
                        started.push(r.shown.clone());
                    } else {
                        failed.push(format!(
                            "{} (stopped at once; see {})",
                            r.shown,
                            log.display()
                        ));
                    }
                }
                Err(e) => failed.push(e),
            }
        }
        if let Some(stack) = crate::processes::ax_stack() {
            // ax-stack keeps its own records; show what it sees now.
            let mut command = tokio::process::Command::new(stack);
            command.arg("status");
            quiet(&mut command);
            if let Ok(Ok(out)) =
                tokio::time::timeout(Duration::from_secs(30), command.output()).await
            {
                self.log(&format!(
                    "ax-stack status:\n{}",
                    String::from_utf8_lossy(&out.stdout)
                ));
            }
        }
        let mut parts = Vec::new();
        parts.push(if started.is_empty() {
            "No server to start again".to_string()
        } else {
            format!("Started again: {}", started.join("; "))
        });
        if !failed.is_empty() {
            parts.push(format!("not started: {}", failed.join("; ")));
        }
        if editors > 0 {
            parts.push("reload your editor or agent: its next ax call starts the new ax".into());
        }
        format!("{}.", parts.join(". "))
    }

    async fn install(
        &self,
        base: &str,
        which: Installer,
        bin: &Path,
        latest: &str,
    ) -> Result<String, String> {
        let script = which.script();
        let body = fetch_installer(base, script).await?;
        let dir = self.home.join("updates");
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        let path = dir.join(script);
        std::fs::write(&path, body).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        self.log(&format!("Running {script} for {}", bin.display()));
        let aside = prepare_running_program(which, bin)?;
        let result = run_installer(which, &path, bin, latest).await;
        let output = match result {
            Ok(output) => output,
            Err(error) => {
                restore_running_program(bin, aside.as_deref());
                return Err(error);
            }
        };
        self.log(&output.text);
        if !output.success {
            restore_running_program(bin, aside.as_deref());
            return Err(format!(
                "{script} failed{}",
                output
                    .text
                    .lines()
                    .rev()
                    .find(|l| !l.trim().is_empty())
                    .map(|l| format!(": {}", l.trim()))
                    .unwrap_or_default()
            ));
        }
        match program_version(bin).await {
            Some((now, _)) if !is_newer(latest, &now) => {
                Ok(format!("{} runs {now}.", bin.display()))
            }
            Some((now, _)) => Err(format!(
                "the installer finished, but {} still reports {now}",
                bin.display()
            )),
            None => Err(format!("{} does not start after the update", bin.display())),
        }
    }

    async fn prepare_ui(&self, ax: &Path) -> Result<String, String> {
        let mut command = tokio::process::Command::new(ax);
        command.args(["admin", "prepare"]);
        quiet(&mut command);
        let output = tokio::time::timeout(INSTALL_TIMEOUT, command.output())
            .await
            .map_err(|_| "getting the interface took too long".to_string())?
            .map_err(|e| format!("cannot start {}: {e}", ax.display()))?;
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        self.log(&text);
        if output.status.success() {
            Ok("Downloaded and checked.".into())
        } else {
            Err(text
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("could not get the interface")
                .trim()
                .to_owned())
        }
    }

    fn restart_admin(&self, setup: &Setup) -> Result<(), String> {
        let exe = setup
            .exe
            .as_ref()
            .ok_or_else(|| "AX Admin cannot find its own program file".to_string())?;
        std::fs::create_dir_all(&self.log_dir).map_err(|e| e.to_string())?;
        let log_path = self.log_dir.join("ax-admin-restart.log");
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
            .map_err(|e| format!("cannot open {}: {e}", log_path.display()))?;
        let log_err = log.try_clone().map_err(|e| e.to_string())?;
        let mut command = std::process::Command::new(exe);
        command
            .args(&setup.restart_args)
            .env(RESTARTED_ENV, "1")
            .stdin(std::process::Stdio::null())
            .stdout(log)
            .stderr(log_err);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0000_0008 | 0x0000_0200); // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
        }
        command
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("cannot start {}: {e}", exe.display()))
    }
}

/// Which installer an update step runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Installer {
    Ax,
    Admin,
}

impl Installer {
    pub fn script(self) -> &'static str {
        match (self, cfg!(windows)) {
            (Installer::Ax, false) => "install-slim.sh",
            (Installer::Ax, true) => "install-slim.ps1",
            (Installer::Admin, false) => "install-admin.sh",
            (Installer::Admin, true) => "install-admin.ps1",
        }
    }
}

/// Where the installers come from. In test mode only a stand-in folder is
/// used, so a test can never replace a real program from the website.
fn installer_base() -> Result<String, String> {
    if test_mode() {
        return std::env::var(TEST_INSTALLER_ENV)
            .ok()
            .filter(|v| !v.is_empty())
            .ok_or_else(|| {
                format!("Test mode: set {TEST_INSTALLER_ENV} to a folder with stand-in installers.")
            });
    }
    Ok(INSTALLER_BASE.to_owned())
}

/// The installer: downloaded from `base` (an address), or read from the
/// folder `base` (tests).
pub async fn fetch_installer(base: &str, script: &str) -> Result<Vec<u8>, String> {
    if base.starts_with("https://") || base.starts_with("http://") {
        let url = format!("{}/{script}", base.trim_end_matches('/'));
        let client = http_client(Duration::from_secs(60))?;
        let response = client
            .get(&url)
            .send()
            .await
            .map_err(|e| format!("cannot download {url}: {e}"))?;
        if !response.status().is_success() {
            return Err(format!("{url} answered {}", response.status()));
        }
        let bytes = response.bytes().await.map_err(|e| e.to_string())?;
        Ok(bytes.to_vec())
    } else {
        let path = Path::new(base).join(script);
        std::fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))
    }
}

/// The installer's own folder settings for the program at `bin`.
pub fn installer_env(which: Installer, bin: &Path, windows: bool) -> Vec<(String, String)> {
    let dir = bin.parent().unwrap_or(Path::new("."));
    if windows {
        // The installers put the program in `<install dir>\bin`.
        let root = if dir
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("bin"))
        {
            dir.parent().unwrap_or(dir)
        } else {
            dir
        };
        let name = match which {
            Installer::Ax => "AX_SLIM_INSTALL_DIR",
            Installer::Admin => "AX_ADMIN_INSTALL_DIR",
        };
        vec![(name.into(), root.display().to_string())]
    } else {
        vec![("AX_BIN_DIR".into(), dir.display().to_string())]
    }
}

pub struct InstallOutput {
    pub success: bool,
    pub text: String,
}

/// Runs the installer at `script` for the program at `bin`, pinned to `latest`.
pub async fn run_installer(
    which: Installer,
    script: &Path,
    bin: &Path,
    latest: &str,
) -> Result<InstallOutput, String> {
    let mut command = if cfg!(windows) {
        // Per user, no administrator rights: the same script as
        // `irm … | iex`, read from the file this program downloaded.
        let mut c = tokio::process::Command::new("powershell.exe");
        c.args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            "iex (Get-Content -Raw -LiteralPath $env:AX_UPDATE_SCRIPT)",
        ])
        .env("AX_UPDATE_SCRIPT", script);
        c
    } else {
        let mut c = tokio::process::Command::new("sh");
        c.arg(script);
        c
    };
    for (name, value) in installer_env(which, bin, cfg!(windows)) {
        command.env(name, value);
    }
    command.env("AX_VERSION", format!("v{}", latest.trim_start_matches('v')));
    quiet(&mut command);
    let output = tokio::time::timeout(INSTALL_TIMEOUT, command.output())
        .await
        .map_err(|_| "the installer took more than ten minutes".to_string())?
        .map_err(|e| format!("cannot start the installer: {e}"))?;
    Ok(InstallOutput {
        success: output.status.success(),
        text: format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ),
    })
}

/// Windows cannot overwrite a running program but can rename it. The
/// standalone ax-admin moves itself aside before its installer runs; the
/// slim installer does that for ax by itself.
fn prepare_running_program(which: Installer, bin: &Path) -> Result<Option<PathBuf>, String> {
    if !cfg!(windows) || which != Installer::Admin {
        return Ok(None);
    }
    let same = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.canonicalize().ok())
        .zip(bin.canonicalize().ok())
        .is_some_and(|(a, b)| a == b);
    if !same {
        return Ok(None);
    }
    let aside = bin.with_extension(format!("exe.old-{}", uuid::Uuid::new_v4().simple()));
    std::fs::rename(bin, &aside)
        .map_err(|e| format!("cannot move the running {} aside: {e}", bin.display()))?;
    Ok(Some(aside))
}

fn restore_running_program(bin: &Path, aside: Option<&Path>) {
    if let Some(aside) = aside {
        if !bin.exists() {
            let _ = std::fs::rename(aside, bin);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_release_is_the_newer_of_github_and_the_pointer() {
        // The pointer stayed behind after a release: GitHub's answer wins.
        assert_eq!(
            newest_release(Some("v2026.13.12"), Some("v2026.13.11\n")).as_deref(),
            Some("2026.13.12")
        );
        // A pointer ahead of GitHub (a mirror that lags) wins the same way.
        assert_eq!(
            newest_release(Some("v2026.13.11"), Some("2026.13.12")).as_deref(),
            Some("2026.13.12")
        );
        // Versions compare by number, not as text.
        assert_eq!(
            newest_release(Some("v2026.9.30"), Some("v2026.13.0")).as_deref(),
            Some("2026.13.0")
        );
        // One answer is enough, whichever it is.
        assert_eq!(
            newest_release(None, Some("v2026.13.11")).as_deref(),
            Some("2026.13.11")
        );
        assert_eq!(
            newest_release(Some("v2026.13.12"), None).as_deref(),
            Some("2026.13.12")
        );
        // A pre-release or a page of text is no release.
        assert_eq!(
            newest_release(Some("v2026.14.0-rc.1"), Some("v2026.13.12")).as_deref(),
            Some("2026.13.12")
        );
        assert_eq!(newest_release(Some("<html>"), None), None);
        assert_eq!(newest_release(None, None), None);
    }

    /// A web server on loopback that answers every request the same way:
    /// `redirect` sends the client to that path first, then `body` is served.
    async fn serve(redirect: Option<&'static str>, body: &'static str) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let mut request = vec![0u8; 4096];
                let read = socket.read(&mut request).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..read]).into_owned();
                let path = request.split_whitespace().nth(1).unwrap_or("/");
                let reply = match redirect.filter(|to| path != *to) {
                    Some(to) => format!(
                        "HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    ),
                    None => format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    ),
                };
                let _ = socket.write_all(reply.as_bytes()).await;
            }
        });
        address
    }

    #[tokio::test]
    async fn a_pointer_that_stayed_behind_does_not_hide_the_release_github_names() {
        // The state of 2026-12-21: GitHub's latest release is 2026.13.12, the
        // website's pointer still says 2026.13.11.
        let github = serve(Some("/GaryWenneker/ax/releases/tag/v2026.13.12"), "").await;
        let pointer = serve(None, "v2026.13.11\n").await;
        let latest = resolve_latest(
            &format!("{pointer}/releases/latest.txt"),
            &format!("{github}/GaryWenneker/ax/releases/latest"),
        )
        .await;
        assert_eq!(latest.as_deref(), Ok("2026.13.12"));
    }

    #[tokio::test]
    async fn either_place_alone_answers_and_both_failing_is_an_error() {
        let github = serve(Some("/GaryWenneker/ax/releases/tag/v2026.13.12"), "").await;
        let pointer = serve(None, "v2026.13.11\n").await;
        let nowhere = "http://127.0.0.1:9";
        assert_eq!(
            resolve_latest(
                &format!("{nowhere}/latest.txt"),
                &format!("{github}/latest")
            )
            .await
            .as_deref(),
            Ok("2026.13.12")
        );
        assert_eq!(
            resolve_latest(
                &format!("{pointer}/latest.txt"),
                &format!("{nowhere}/latest")
            )
            .await
            .as_deref(),
            Ok("2026.13.11")
        );
        let error = resolve_latest(
            &format!("{nowhere}/latest.txt"),
            &format!("{nowhere}/latest"),
        )
        .await
        .unwrap_err();
        assert!(
            error.contains("/latest.txt") && error.contains("/latest:"),
            "{error}"
        );
    }

    #[test]
    fn releases_parse_and_prereleases_do_not() {
        assert_eq!(parse_release("2026.12.0"), Some((2026, 12, 0)));
        assert_eq!(parse_release("v2026.12.1\n"), Some((2026, 12, 1)));
        assert_eq!(parse_release("2026.12.0-rc.1"), None);
        assert_eq!(parse_release("2026.12"), None);
        assert_eq!(parse_release("<html>"), None);
        assert_eq!(parse_release("1.2.3.4"), None);
    }

    #[test]
    fn versions_are_found_in_program_output() {
        assert_eq!(
            find_version("ax 2026.11.0 (headless)").as_deref(),
            Some("2026.11.0")
        );
        assert_eq!(
            find_version("\x1b[1max\x1b[0m 2026.9.3").as_deref(),
            Some("2026.9.3")
        );
        assert_eq!(
            find_version("ax-admin 2026.11.0").as_deref(),
            Some("2026.11.0")
        );
        assert_eq!(find_version("no version"), None);
    }

    #[test]
    fn newer_compares_numbers_not_text() {
        assert!(is_newer("2026.12.0", "2026.11.0"));
        assert!(is_newer("2026.10.0", "2026.9.9"));
        assert!(!is_newer("2026.11.0", "2026.11.0"));
        assert!(!is_newer("2026.10.0", "2026.11.0"));
        assert!(is_newer("2026.12.0", "ax 2026.11.0 (headless)"));
        // A pre-release is never offered.
        assert!(!is_newer("2027.1.0-rc.1", "2026.11.0"));
        assert!(!is_newer("2026.12.0", "unknown"));
    }

    #[test]
    fn release_notes_point_at_the_tag() {
        assert_eq!(
            release_notes_url("2026.12.0"),
            "https://github.com/GaryWenneker/ax/releases/tag/v2026.12.0"
        );
        assert_eq!(
            release_notes_url("v2026.12.0"),
            "https://github.com/GaryWenneker/ax/releases/tag/v2026.12.0"
        );
    }

    #[test]
    fn the_cache_answers_for_six_hours_and_a_failure_waits_an_hour() {
        let now = 1_000_000;
        assert!(needs_check(None, now, false));
        let fresh = CheckCache {
            checked_at: now - 3600,
            latest: Some("2026.12.0".into()),
            failed_at: None,
        };
        assert!(!needs_check(Some(&fresh), now, false));
        assert!(needs_check(Some(&fresh), now, true));
        let old = CheckCache {
            checked_at: now - 7 * 3600,
            ..fresh.clone()
        };
        assert!(needs_check(Some(&old), now, false));
        let failed = CheckCache {
            failed_at: Some(now - 600),
            ..old.clone()
        };
        assert!(!needs_check(Some(&failed), now, false));
        assert!(!needs_check(Some(&failed), now, true));
        let failed_long_ago = CheckCache {
            failed_at: Some(now - 2 * 3600),
            ..old
        };
        assert!(needs_check(Some(&failed_long_ago), now, false));
        // A clock that moved back makes the answer stale.
        let future = CheckCache {
            checked_at: now + 100,
            ..fresh
        };
        assert!(needs_check(Some(&future), now, false));
    }

    #[tokio::test]
    async fn the_cache_file_is_used_after_a_restart() {
        let home = tempfile::tempdir().unwrap();
        let updater = Updater::new(home.path());
        updater.write_cache(&CheckCache {
            checked_at: now_secs(),
            latest: Some("2026.12.0".into()),
            failed_at: None,
        });
        // A fresh answer on disk: no network is asked.
        let fresh = Updater::new(home.path());
        if !check_disabled() && !test_mode() {
            assert_eq!(fresh.latest(false).await.0.as_deref(), Some("2026.12.0"));
        }
    }

    fn input<'a>(host: &'a Host, exe: &'a Path, latest: &'a str) -> PlanInput<'a> {
        PlanInput {
            host,
            exe: Some(exe),
            admin_version: "2026.11.0",
            ax: None,
            latest,
            server: None,
            server_version: None,
            allow_build_dir: false,
        }
    }

    #[test]
    fn ax_admin_inside_ax_updates_ax_then_restarts() {
        let host = Host::Ax { full: false };
        let exe = PathBuf::from("/home/me/.local/bin/ax");
        let mut i = input(&host, &exe, "2026.12.0");
        i.server = Some(("abc", "alpha"));
        assert_eq!(
            plan(&i).unwrap(),
            // The local server runs the replaced ax: it is stopped and started
            // again with the other processes.
            vec![
                Step::StopProcesses,
                Step::InstallAx(exe.clone()),
                Step::PrepareUi(exe.clone()),
                Step::StartProcesses,
                Step::RestartAdmin,
            ]
        );
        // Up to date: nothing to do.
        assert!(plan(&input(&host, &exe, "2026.11.0")).unwrap().is_empty());
    }

    #[test]
    fn an_old_local_server_is_restarted_even_when_ax_is_current() {
        let host = Host::Ax { full: false };
        let exe = PathBuf::from("/usr/local/bin/ax");
        let mut i = input(&host, &exe, "2026.11.0");
        i.server = Some(("abc", "alpha"));
        i.server_version = Some("2026.10.0");
        assert_eq!(
            plan(&i).unwrap(),
            vec![Step::RestartServer {
                id: "abc".into(),
                name: "alpha".into()
            }]
        );
    }

    #[test]
    fn the_full_ax_and_local_builds_are_not_updated_from_here() {
        let full = Host::Ax { full: true };
        let exe = PathBuf::from("/usr/local/bin/ax");
        assert!(plan(&input(&full, &exe, "2026.12.0"))
            .unwrap_err()
            .contains("ax upgrade"));
        let slim = Host::Ax { full: false };
        let built = PathBuf::from("/src/ax/target-dev/release/ax");
        assert!(plan(&input(&slim, &built, "2026.12.0"))
            .unwrap_err()
            .contains("local build"));
        let mut allowed = input(&slim, &built, "2026.12.0");
        allowed.allow_build_dir = true;
        assert_eq!(plan(&allowed).unwrap().len(), 5);
    }

    #[test]
    fn the_standalone_admin_updates_ax_beside_it_and_itself() {
        let host = Host::Standalone;
        let exe = PathBuf::from("/home/me/.local/bin/ax-admin");
        let ax = LocalAx {
            path: PathBuf::from("/home/me/.local/bin/ax"),
            version: "2026.10.0".into(),
            headless: true,
        };
        let mut i = input(&host, &exe, "2026.12.0");
        i.ax = Some(&ax);
        i.server = Some(("abc", "alpha"));
        assert_eq!(
            plan(&i).unwrap(),
            vec![
                Step::StopProcesses,
                Step::InstallAx(ax.path.clone()),
                Step::InstallAdmin(exe.clone()),
                Step::StartProcesses,
                Step::RestartAdmin,
            ]
        );
        // A full ax beside it is left to `ax upgrade`.
        let full = LocalAx {
            headless: false,
            ..ax.clone()
        };
        i.ax = Some(&full);
        i.server = None;
        assert_eq!(
            plan(&i).unwrap(),
            vec![
                Step::StopProcesses,
                Step::InstallAdmin(exe.clone()),
                Step::StartProcesses,
                Step::RestartAdmin
            ]
        );
        // Only ax-admin is replaced, the local server is older: it is restarted on its own.
        i.server = Some(("abc", "alpha"));
        i.server_version = Some("2026.10.0");
        assert_eq!(
            replaced(&plan(&i).unwrap()),
            (vec![exe.clone()], Some(exe.clone()))
        );
        assert!(plan(&i).unwrap().contains(&Step::RestartServer {
            id: "abc".into(),
            name: "alpha".into()
        }));
        // ax-admin current, ax old: only ax, no restart of AX Admin.
        let mut j = input(&host, &exe, "2026.11.0");
        let old = LocalAx {
            version: "2026.9.0".into(),
            ..ax
        };
        j.ax = Some(&old);
        let steps = plan(&j).unwrap();
        assert_eq!(
            steps,
            vec![
                Step::StopProcesses,
                Step::InstallAx(old.path.clone()),
                Step::StartProcesses
            ]
        );
        assert_eq!(replaced(&steps), (vec![old.path.clone()], None));
    }

    #[test]
    fn installers_get_the_folder_of_the_running_program() {
        let unix = installer_env(Installer::Ax, Path::new("/home/me/.local/bin/ax"), false);
        assert_eq!(
            unix,
            vec![("AX_BIN_DIR".into(), "/home/me/.local/bin".into())]
        );
        let win = installer_env(
            Installer::Admin,
            Path::new("/Users/me/AppData/Local/ax-admin/bin/ax-admin.exe"),
            true,
        );
        assert_eq!(
            win,
            vec![(
                "AX_ADMIN_INSTALL_DIR".into(),
                "/Users/me/AppData/Local/ax-admin".into()
            )]
        );
        let slim = installer_env(
            Installer::Ax,
            Path::new("/Users/me/AppData/Local/ax-slim/bin/ax.exe"),
            true,
        );
        assert_eq!(slim[0].0, "AX_SLIM_INSTALL_DIR");
        assert_eq!(slim[0].1, "/Users/me/AppData/Local/ax-slim");
    }

    #[tokio::test]
    async fn installers_are_read_from_a_test_folder() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("install-slim.sh"), "echo hi\n").unwrap();
        let body = fetch_installer(dir.path().to_str().unwrap(), "install-slim.sh")
            .await
            .unwrap();
        assert_eq!(body, b"echo hi\n");
        assert!(
            fetch_installer(dir.path().to_str().unwrap(), "install-admin.sh")
                .await
                .is_err()
        );
    }

    /// The whole install step against a stand-in installer and a fake ax in a
    /// temporary folder: the real ax on this computer is never touched.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_install_replaces_the_program_in_its_own_folder() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        let bin_dir = tempfile::tempdir().unwrap();
        let installers = tempfile::tempdir().unwrap();
        let fake = |version: &str| format!("#!/bin/sh\necho \"ax {version} (headless)\"\n");
        let ax = bin_dir.path().join("ax");
        std::fs::write(&ax, fake("2026.11.0")).unwrap();
        std::fs::set_permissions(&ax, std::fs::Permissions::from_mode(0o755)).unwrap();
        // The stand-in installer writes a newer fake ax into AX_BIN_DIR.
        let script = "#!/bin/sh\nset -eu\nv=\"${AX_VERSION#v}\"\nprintf '#!/bin/sh\\necho \"ax %s (headless)\"\\n' \"$v\" > \"$AX_BIN_DIR/ax.new\"\nchmod 0755 \"$AX_BIN_DIR/ax.new\"\nmv -f \"$AX_BIN_DIR/ax.new\" \"$AX_BIN_DIR/ax\"\necho \"ax: installed $AX_VERSION\"\n".to_string();
        std::fs::write(installers.path().join("install-slim.sh"), script).unwrap();
        assert_eq!(program_version(&ax).await, Some(("2026.11.0".into(), true)));
        let updater = Updater::new(home.path());
        let detail = updater
            .install(
                installers.path().to_str().unwrap(),
                Installer::Ax,
                &ax,
                "2026.12.0",
            )
            .await
            .unwrap();
        assert!(detail.contains("2026.12.0"), "{detail}");
        assert_eq!(program_version(&ax).await, Some(("2026.12.0".into(), true)));
        assert!(updater
            .job()
            .log
            .iter()
            .any(|l| l.contains("installed v2026.12.0")));
        // An installer that fails stops the step with its last line.
        std::fs::write(
            installers.path().join("install-slim.sh"),
            "#!/bin/sh\necho 'ax: download failed' >&2\nexit 1\n",
        )
        .unwrap();
        let error = updater
            .install(
                installers.path().to_str().unwrap(),
                Installer::Ax,
                &ax,
                "2026.13.0",
            )
            .await
            .unwrap_err();
        assert!(error.contains("download failed"), "{error}");
    }
}

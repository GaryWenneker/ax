//! `ax init` for a folder on this computer, run from AX Admin.
//!
//! A run is a job: AX Admin starts `ax init <folder> --non-interactive` with the
//! options the user chose, and, when asked, `ax mcp remote init` to write the
//! serving configuration with an admin key. The output is kept line by line for
//! the page to show while it runs. The key printed by `ax mcp remote init` stays
//! in this process: it is never in the output and only used to connect.
//!
//! A folder that already has `.ax` is refused unless the user asks to re-run;
//! even then nothing is passed that rebuilds or replaces anything: `ax init`
//! on an existing project only syncs, and `ax mcp remote init` never replaces
//! an existing configuration (it is then skipped).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::Mutex;

/// The IDEs and agents `ax init` can connect (`ax_installer::TARGETS`).
pub const IDES: &[(&str, &str)] = &[
    ("claude", "Claude Code"),
    ("cursor", "Cursor"),
    ("codex", "Codex"),
    ("opencode", "OpenCode"),
    ("hermes", "Hermes"),
    ("gemini", "Gemini CLI"),
    ("antigravity", "Antigravity"),
    ("kiro", "Kiro"),
    ("vscode", "VS Code (Copilot)"),
    ("windsurf", "Windsurf"),
    ("zed", "Zed"),
    ("continue", "Continue"),
    ("jetbrains", "JetBrains"),
];
/// What `ax init` does with the project's skills and rules (`ax_policy::seeding::Profile`):
/// `existing` keeps the selection and every rule and skill already there, `custom` enables
/// exactly the ids given, `import` applies a selection saved with `ax configure --export`.
pub const PROFILES: &[&str] = &[
    "existing",
    "clean",
    "recommended",
    "full",
    "custom",
    "import",
];
/// How agents use ax: the hard choice of `ax init --mode`.
pub const MODES: &[&str] = &["mcp", "cli"];
/// What `ax init --with` can add beside what MCP or CLI needs; nothing by default.
pub const EXTRAS: &[&str] = &["policy", "stacks", "savings", "statusline"];
const MAX_LINES: usize = 4000;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub folder: String,
    /// `mcp` or `cli`. Left out: what the project saved, else MCP.
    #[serde(default)]
    pub mode: Option<String>,
    /// Extras beside what MCP or CLI needs ([`EXTRAS`]). Left out or empty: none.
    #[serde(default)]
    pub extras: Option<Vec<String>>,
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub workspace: bool,
    /// Add the git hooks that run `ax sync`; false passes `--no-hooks`. Left out:
    /// a new project gets them, an existing one keeps having them or not.
    #[serde(default)]
    pub hooks: Option<bool>,
    /// IDE ids to connect; empty connects none. Left out: what `ax init`
    /// chooses itself (the saved list, else the IDEs found on this computer).
    #[serde(default)]
    pub ides: Option<Vec<String>>,
    /// Run on a folder that already has `.ax`.
    #[serde(default)]
    pub rerun: bool,
    /// Also write `<folder>/.ax/remote-mcp.json` for serving on this port.
    #[serde(default)]
    pub serve_port: Option<u16>,
    /// Set Claude Code's status line to `ax statusline` (plan limits): the same
    /// as the extra `statusline`. Left out or `false`: not added.
    #[serde(default)]
    pub statusline: Option<bool>,
    /// Skill and rule ids: on top of the profile, or (profile `custom`) exactly these.
    #[serde(default)]
    pub select: Vec<String>,
    /// Profile `import`: the file `ax configure --export` wrote.
    #[serde(default)]
    pub import: Option<String>,
    /// A team policy folder or git repository to register (`--shared-policy`).
    #[serde(default)]
    pub shared_policy: Option<String>,
}

/// What will run, checked.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub folder: PathBuf,
    pub mode: Option<String>,
    pub extras: Vec<String>,
    pub profile: String,
    pub workspace: bool,
    pub hooks: bool,
    pub ides: Option<Vec<String>>,
    pub serve_port: Option<u16>,
    pub statusline: bool,
    pub select: Vec<String>,
    pub import: Option<PathBuf>,
    pub shared_policy: Option<String>,
    pub config: PathBuf,
    pub existing: bool,
}

/// A skill or rule id as the catalog writes them.
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.:/".contains(c))
}

#[derive(Debug, PartialEq)]
pub enum PlanError {
    Invalid(String),
    /// The folder has `.ax` and re-running was not asked for.
    Initialized(String),
}

impl PlanError {
    pub fn message(&self) -> &str {
        match self {
            PlanError::Invalid(m) | PlanError::Initialized(m) => m,
        }
    }
}

/// Check a request against the folder on disk.
pub fn plan(req: &Request, home: Option<&Path>) -> Result<Plan, PlanError> {
    let raw = req.folder.trim();
    if raw.is_empty() {
        return Err(PlanError::Invalid("Choose a folder.".into()));
    }
    let folder = PathBuf::from(raw);
    if !folder.is_absolute() {
        return Err(PlanError::Invalid(
            "Give the full path of the folder (it starts at the root of the disk).".into(),
        ));
    }
    if !folder.is_dir() {
        return Err(PlanError::Invalid(format!("There is no folder {raw}.")));
    }
    let folder = folder.canonicalize().unwrap_or(folder);
    if folder.parent().is_none() {
        return Err(PlanError::Invalid(
            "ax is not set up for the root of a disk.".into(),
        ));
    }
    if let Some(home) = home {
        let home = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
        if folder == home {
            return Err(PlanError::Invalid(
                "ax is not set up for your home folder; choose a project folder.".into(),
            ));
        }
    }
    let existing = folder.join(".ax").exists();
    // Left out: keep what an existing project has; a new one starts clean.
    let profile = match req.profile.as_deref().map(str::trim) {
        None | Some("") => (if existing { "existing" } else { "clean" }).to_string(),
        Some("keep") => "existing".into(),
        Some(p) => p.to_lowercase(),
    };
    if !PROFILES.contains(&profile.as_str()) {
        return Err(PlanError::Invalid(format!(
            "Unknown profile {profile}: use {}.",
            PROFILES.join(", ")
        )));
    }
    let mut select: Vec<String> = Vec::new();
    for id in req
        .select
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        if !valid_id(id) {
            return Err(PlanError::Invalid(format!(
                "{id} is not a skill or rule id."
            )));
        }
        if !select.iter().any(|s| s == id) {
            select.push(id.to_string());
        }
    }
    if profile == "custom" && select.is_empty() {
        return Err(PlanError::Invalid(
            "Name the skills and rules to enable (their ids, separated by commas).".into(),
        ));
    }
    let import = if profile == "import" {
        let raw = req.import.as_deref().map(str::trim).unwrap_or("");
        let file = PathBuf::from(raw);
        if raw.is_empty() || !file.is_absolute() || !file.is_file() {
            return Err(PlanError::Invalid(
                "Give the full path of a selection file saved with ax configure --export.".into(),
            ));
        }
        if !select.is_empty() {
            return Err(PlanError::Invalid(
                "An imported selection takes no extra ids; add them to the file.".into(),
            ));
        }
        Some(file)
    } else {
        None
    };
    let shared_policy = match req.shared_policy.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(s) if s.chars().any(char::is_control) || s.starts_with('-') => {
            return Err(PlanError::Invalid(
                "The team policy location is not a folder or git address.".into(),
            ))
        }
        Some(s) => Some(s.to_string()),
    };
    let mode = match req.mode.as_deref().map(|m| m.trim().to_ascii_lowercase()) {
        None => None,
        Some(m) if m.is_empty() => None,
        Some(m) if m == "cli-only" || m == "cli_only" => Some("cli".to_string()),
        Some(m) if MODES.contains(&m.as_str()) => Some(m),
        Some(m) => {
            return Err(PlanError::Invalid(format!(
                "Unknown mode {m}: use mcp or cli."
            )))
        }
    };
    let mut extras: Vec<String> = Vec::new();
    for extra in req.extras.iter().flatten() {
        let extra = extra.trim().to_ascii_lowercase();
        if !EXTRAS.contains(&extra.as_str()) {
            return Err(PlanError::Invalid(format!(
                "Unknown extra {extra}: use {}.",
                EXTRAS.join(", ")
            )));
        }
        if !extras.contains(&extra) {
            extras.push(extra);
        }
    }
    if req.statusline == Some(true) && !extras.iter().any(|e| e == "statusline") {
        extras.push("statusline".into());
    }
    // A profile that switches bundled rules or skills on, or ids to enable,
    // is the choice for rules and skills.
    let wants_policy = matches!(
        profile.as_str(),
        "recommended" | "full" | "custom" | "import"
    ) || !select.is_empty();
    if wants_policy && !extras.iter().any(|e| e == "policy") {
        extras.push("policy".into());
    }
    let ides = match &req.ides {
        None => None,
        Some(list) => {
            let mut ides: Vec<String> = Vec::new();
            for ide in list {
                if !IDES.iter().any(|(id, _)| id == ide) {
                    return Err(PlanError::Invalid(format!("Unknown IDE {ide}.")));
                }
                if !ides.contains(ide) {
                    ides.push(ide.clone());
                }
            }
            Some(ides)
        }
    };
    if let Some(port) = req.serve_port {
        if port < 1024 {
            return Err(PlanError::Invalid("Choose a port from 1024 up.".into()));
        }
    }
    if existing && !req.rerun {
        return Err(PlanError::Initialized(format!(
            "{} is already an ax project. Tick “Re-run on an existing project” under the folder to run ax init again; it only syncs and leaves .ax as it is.",
            folder.display()
        )));
    }
    let statusline = extras.iter().any(|e| e == "statusline");
    let hooks = req
        .hooks
        .unwrap_or_else(|| !existing || ax_utils::init_stamp::has_sync_hooks(&folder));
    Ok(Plan {
        config: crate::environments::default_config(&folder),
        folder,
        mode,
        extras,
        profile,
        workspace: req.workspace,
        hooks,
        ides,
        serve_port: req.serve_port,
        statusline,
        select,
        import,
        shared_policy,
        existing,
    })
}

impl Plan {
    /// Arguments of `ax init`.
    pub fn init_args(&self) -> Vec<String> {
        let mut args = vec![
            "init".to_string(),
            self.folder.display().to_string(),
            "--non-interactive".into(),
        ];
        if let Some(mode) = &self.mode {
            args.push("--mode".into());
            args.push(mode.clone());
        }
        if !self.extras.is_empty() {
            args.push("--with".into());
            args.push(self.extras.join(","));
        }
        match (self.profile.as_str(), &self.import) {
            ("import", Some(file)) => {
                args.push("--import".into());
                args.push(file.display().to_string());
            }
            // Exactly these ids: `--select` without a profile.
            ("custom", _) => {}
            (profile, _) => {
                args.push("--profile".into());
                args.push(profile.to_string());
            }
        }
        if !self.select.is_empty() {
            args.push("--select".into());
            args.push(self.select.join(","));
        }
        if let Some(location) = &self.shared_policy {
            args.push("--shared-policy".into());
            args.push(location.clone());
        }
        if self.workspace {
            args.push("--workspace".into());
        }
        if !self.hooks {
            args.push("--no-hooks".into());
        }
        args
    }

    /// `AX_INIT_IDES`, the answer to the IDE question; `None` lets ax choose.
    pub fn ides_answer(&self) -> Option<String> {
        let ides = self.ides.as_ref()?;
        Some(if ides.is_empty() {
            "none".into()
        } else {
            ides.join(" ")
        })
    }

    /// Arguments of `ax mcp remote init`, when serving is asked for and the
    /// configuration is not there yet.
    pub fn serve_args(&self) -> Option<Vec<String>> {
        let port = self.serve_port?;
        if self.config.exists() {
            return None;
        }
        Some(vec![
            "mcp".into(),
            "remote".into(),
            "init".into(),
            "--config".into(),
            self.config.display().to_string(),
            "--path".into(),
            self.folder.display().to_string(),
            "--port".into(),
            port.to_string(),
            "--json".into(),
        ])
    }
}

/// A command as a person would type it, quoted for the shell of this computer.
pub fn shown(program: &str, args: &[String], env: Option<(&str, &str)>) -> String {
    let windows = cfg!(windows);
    let quote = |s: &str| {
        if !s.is_empty()
            && s.chars().all(|c| {
                c.is_ascii_alphanumeric() || "-_./:=@+,".contains(c) || (windows && c == '\\')
            })
        {
            s.to_string()
        } else if windows {
            format!("'{}'", s.replace('\'', "''"))
        } else {
            format!("'{}'", s.replace('\'', "'\\''"))
        }
    };
    let mut out = String::new();
    if let Some((k, v)) = env {
        if windows {
            out.push_str(&format!("$env:{k}={}; ", quote(v)));
        } else {
            out.push_str(&format!("{k}={} ", quote(v)));
        }
    }
    out.push_str(program);
    for a in args {
        out.push(' ');
        out.push_str(&quote(a));
    }
    out
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Running,
    Done,
    Failed,
}

#[derive(Debug)]
pub struct Job {
    pub id: String,
    pub plan: Plan,
    pub commands: Vec<String>,
    pub state: State,
    pub lines: Vec<String>,
    pub error: Option<String>,
    /// From `ax mcp remote init --json`: never sent to the browser.
    pub token: Option<String>,
    pub project_url: Option<String>,
    pub config_written: bool,
}

impl Job {
    pub fn json(&self, from: usize) -> serde_json::Value {
        let from = from.min(self.lines.len());
        serde_json::json!({
            "id": self.id,
            "state": self.state,
            "folder": self.plan.folder,
            "port": self.plan.serve_port,
            "config": self.plan.config,
            "commands": self.commands,
            "lines": &self.lines[from..],
            "next": self.lines.len(),
            "error": self.error,
            "canConnect": self.state == State::Done && self.token.is_some(),
            "configWritten": self.config_written,
            "configExists": self.plan.config.exists(),
            "projectUrl": self.project_url,
        })
    }

    fn push(&mut self, line: impl Into<String>) {
        if self.lines.len() < MAX_LINES {
            self.lines.push(line.into());
        } else if self.lines.len() == MAX_LINES {
            self.lines.push("… (more output not shown)".into());
        }
    }
}

pub type Shared = Arc<Mutex<Job>>;

#[derive(Default)]
pub struct Jobs {
    jobs: Mutex<HashMap<String, Shared>>,
}

impl Jobs {
    pub async fn get(&self, id: &str) -> Option<Shared> {
        self.jobs.lock().await.get(id).cloned()
    }

    /// Start the commands of `plan` with `program`; returns the job.
    pub async fn start(&self, plan: Plan, program: PathBuf) -> Shared {
        let id = uuid::Uuid::new_v4().simple().to_string();
        let name = program
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "ax".into());
        let name = name.trim_end_matches(".exe").to_string();
        let answer = plan.ides_answer();
        let mut commands = vec![shown(
            &name,
            &plan.init_args(),
            answer.as_deref().map(|a| ("AX_INIT_IDES", a)),
        )];
        if let Some(args) = plan.serve_args() {
            commands.push(shown(&name, &args, None));
        }
        let job = Arc::new(Mutex::new(Job {
            id: id.clone(),
            plan,
            commands,
            state: State::Running,
            lines: Vec::new(),
            error: None,
            token: None,
            project_url: None,
            config_written: false,
        }));
        self.jobs.lock().await.insert(id, job.clone());
        tokio::spawn(run(job.clone(), program));
        job
    }
}

async fn run(job: Shared, program: PathBuf) {
    let (plan, first) = {
        let j = job.lock().await;
        (j.plan.clone(), j.commands[0].clone())
    };
    job.lock().await.push(format!("$ {first}"));
    let mut init = tokio::process::Command::new(&program);
    init.args(plan.init_args())
        .env("NO_COLOR", "1")
        .current_dir(&plan.folder);
    if let Some(answer) = plan.ides_answer() {
        init.env("AX_INIT_IDES", answer);
    }
    match stream(init, &job).await {
        Ok(status) if status.success() => {}
        Ok(status) => return fail(&job, format!("ax init stopped with {status}.")).await,
        Err(e) => return fail(&job, format!("Cannot run ax: {e}")).await,
    }
    if plan.serve_port.is_some() {
        match plan.serve_args() {
            None => job.lock().await.push(format!(
                "{} is already there; ax keeps it as it is.",
                plan.config.display()
            )),
            Some(args) => {
                let second = job
                    .lock()
                    .await
                    .commands
                    .get(1)
                    .cloned()
                    .unwrap_or_default();
                job.lock().await.push(format!("$ {second}"));
                let out = tokio::process::Command::new(&program)
                    .args(&args)
                    .current_dir(&plan.folder)
                    .stdin(Stdio::null())
                    .output()
                    .await;
                match out {
                    Ok(out) if out.status.success() => {
                        let value: serde_json::Value =
                            serde_json::from_slice(&out.stdout).unwrap_or_default();
                        let mut j = job.lock().await;
                        j.token = value["token"].as_str().map(str::to_string);
                        j.project_url = value["local_url"].as_str().map(str::to_string);
                        j.config_written = true;
                        let key = value["key_id"].as_str().unwrap_or("admin").to_string();
                        j.push(format!("Created {}.", plan.config.display()));
                        j.push(format!(
                            "API key '{key}' (admin) made; AX Admin keeps it to connect and does not show it."
                        ));
                        if let Some(url) = &j.project_url {
                            let url = url.clone();
                            j.push(format!("Address: {url}"));
                        }
                    }
                    Ok(out) => {
                        let text = String::from_utf8_lossy(&out.stderr).into_owned();
                        {
                            let mut j = job.lock().await;
                            for line in text.lines() {
                                j.push(line.to_string());
                            }
                        }
                        return fail(
                            &job,
                            format!("ax mcp remote init stopped with {}.", out.status),
                        )
                        .await;
                    }
                    Err(e) => return fail(&job, format!("Cannot run ax: {e}")).await,
                }
            }
        }
    }
    let mut j = job.lock().await;
    j.push("Done.");
    j.state = State::Done;
}

async fn fail(job: &Shared, message: String) {
    let mut j = job.lock().await;
    j.push(message.clone());
    j.error = Some(message);
    j.state = State::Failed;
}

/// Run a command and keep its stdout and stderr, line by line, in the job.
async fn stream(
    mut command: tokio::process::Command,
    job: &Shared,
) -> std::io::Result<std::process::ExitStatus> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn()?;
    let out = child.stdout.take();
    let err = child.stderr.take();
    let pump = |reader: Option<Box<dyn tokio::io::AsyncRead + Unpin + Send>>| {
        let job = job.clone();
        async move {
            if let Some(r) = reader {
                let mut lines = BufReader::new(r).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    job.lock().await.push(strip_ansi(&line));
                }
            }
        }
    };
    let a = pump(out.map(|o| Box::new(o) as _));
    let b = pump(err.map(|e| Box::new(e) as _));
    tokio::join!(a, b);
    child.wait().await
}

fn strip_ansi(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for n in chars.by_ref() {
                    if n.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(folder: &Path) -> Request {
        Request {
            folder: folder.display().to_string(),
            mode: None,
            extras: None,
            profile: None,
            workspace: false,
            hooks: Some(true),
            ides: Some(vec![]),
            rerun: false,
            serve_port: None,
            statusline: None,
            select: vec![],
            import: None,
            shared_policy: None,
        }
    }

    #[test]
    fn a_new_folder_gets_clean_init_and_no_ides() {
        let dir = tempfile::tempdir().unwrap();
        let p = plan(&req(dir.path()), None).unwrap();
        assert_eq!(p.profile, "clean");
        assert!(!p.existing);
        assert!(p.init_args().contains(&"--non-interactive".to_string()));
        assert!(!p.init_args().iter().any(|a| a == "--force"));
        assert!(!p.init_args().iter().any(|a| a == "--no-hooks"));
        let quiet = plan(
            &Request {
                hooks: Some(false),
                ..req(dir.path())
            },
            None,
        )
        .unwrap();
        assert!(quiet.init_args().iter().any(|a| a == "--no-hooks"));
        let defaulted: Request = serde_json::from_str(r#"{"folder":"/x"}"#).unwrap();
        assert_eq!(defaulted.hooks, None);
        // Left out, a new project gets the hooks; an existing one without them keeps none.
        let left_out = |rerun| Request {
            hooks: None,
            rerun,
            ..req(dir.path())
        };
        assert!(plan(&left_out(false), None).unwrap().hooks);
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        assert!(!plan(&left_out(true), None).unwrap().hooks);
        std::fs::remove_dir_all(dir.path().join(".ax")).unwrap();
        assert_eq!(p.ides_answer().as_deref(), Some("none"));
        let auto = plan(
            &Request {
                ides: None,
                ..req(dir.path())
            },
            None,
        )
        .unwrap();
        assert_eq!(auto.ides_answer(), None);
        assert!(p.serve_args().is_none());
    }

    #[test]
    fn an_existing_project_needs_rerun_and_keeps_its_configuration() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        let mut r = req(dir.path());
        r.serve_port = Some(7444);
        assert!(matches!(plan(&r, None), Err(PlanError::Initialized(_))));
        r.rerun = true;
        let p = plan(&r, None).unwrap();
        assert!(p.existing);
        assert!(p.serve_args().is_some());
        std::fs::write(dir.path().join(".ax/remote-mcp.json"), "{}").unwrap();
        assert!(
            p.serve_args().is_none(),
            "an existing configuration is never replaced"
        );
    }

    #[test]
    fn refuses_what_is_not_a_project_folder() {
        let dir = tempfile::tempdir().unwrap();
        let bad =
            |r: Request, home: Option<&Path>| matches!(plan(&r, home), Err(PlanError::Invalid(_)));
        assert!(bad(
            Request {
                folder: "relative/path".into(),
                ..req(dir.path())
            },
            None
        ));
        assert!(bad(req(&dir.path().join("missing")), None));
        assert!(bad(req(dir.path()), Some(dir.path())));
        assert!(bad(req(Path::new("/")), None));
        assert!(bad(
            Request {
                profile: Some("everything".into()),
                ..req(dir.path())
            },
            None
        ));
        assert!(bad(
            Request {
                ides: Some(vec!["notepad".into()]),
                ..req(dir.path())
            },
            None
        ));
        assert!(bad(
            Request {
                serve_port: Some(80),
                ..req(dir.path())
            },
            None
        ));
    }

    #[test]
    fn a_new_folder_gets_only_what_mcp_or_cli_needs() {
        let dir = tempfile::tempdir().unwrap();
        let p = plan(&req(dir.path()), None).unwrap();
        assert!(p.extras.is_empty());
        assert!(!p.statusline);
        assert_eq!(
            &p.init_args()[2..],
            ["--non-interactive", "--profile", "clean"]
        );
        let cli = plan(
            &Request {
                mode: Some("CLI-only".into()),
                extras: Some(vec!["stacks".into(), "savings".into(), "stacks".into()]),
                ..req(dir.path())
            },
            None,
        )
        .unwrap();
        assert_eq!(
            &cli.init_args()[2..],
            [
                "--non-interactive",
                "--mode",
                "cli",
                "--with",
                "stacks,savings",
                "--profile",
                "clean"
            ]
        );
        let bad = |r: Request| matches!(plan(&r, None), Err(PlanError::Invalid(_)));
        assert!(bad(Request {
            mode: Some("ssh".into()),
            ..req(dir.path())
        }));
        assert!(bad(Request {
            extras: Some(vec!["everything".into()]),
            ..req(dir.path())
        }));
    }

    #[test]
    fn options_become_arguments() {
        let dir = tempfile::tempdir().unwrap();
        let r = Request {
            profile: Some("Full".into()),
            workspace: true,
            ides: Some(vec!["claude".into(), "cursor".into(), "claude".into()]),
            serve_port: Some(7444),
            ..req(dir.path())
        };
        let p = plan(&r, None).unwrap();
        let args = p.init_args();
        assert_eq!(
            &args[2..],
            [
                "--non-interactive",
                "--with",
                "policy",
                "--profile",
                "full",
                "--workspace"
            ]
        );
        assert_eq!(p.ides_answer().as_deref(), Some("claude cursor"));
        let off = plan(
            &Request {
                statusline: Some(false),
                ..req(dir.path())
            },
            None,
        )
        .unwrap();
        // Not choosing the status line adds nothing; it is no longer turned off for good.
        assert_eq!(
            &off.init_args()[2..],
            ["--non-interactive", "--profile", "clean"]
        );
        let on = plan(
            &Request {
                statusline: Some(true),
                ..req(dir.path())
            },
            None,
        )
        .unwrap();
        assert_eq!(
            &on.init_args()[2..],
            [
                "--non-interactive",
                "--with",
                "statusline",
                "--profile",
                "clean"
            ]
        );
        let serve = p.serve_args().unwrap();
        assert!(serve.windows(2).any(|w| w == ["--port", "7444"]));
        assert!(serve.contains(&"--json".to_string()));
    }

    #[cfg(unix)]
    #[test]
    fn an_existing_project_keeps_its_skills_and_rules_unless_told_otherwise() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        let r = Request {
            rerun: true,
            ..req(dir.path())
        };
        let p = plan(&r, None).unwrap();
        assert_eq!(p.profile, "existing");
        assert_eq!(
            &p.init_args()[2..],
            ["--non-interactive", "--profile", "existing"]
        );
        let keep = plan(
            &Request {
                profile: Some("keep".into()),
                ..r.clone()
            },
            None,
        )
        .unwrap();
        assert_eq!(keep.profile, "existing");
        let clean = plan(
            &Request {
                profile: Some("clean".into()),
                ..r
            },
            None,
        )
        .unwrap();
        assert_eq!(clean.profile, "clean");
    }

    #[test]
    fn the_other_variants_become_their_own_arguments() {
        let dir = tempfile::tempdir().unwrap();
        let extra = plan(
            &Request {
                profile: Some("recommended".into()),
                select: vec!["old-coder".into(), " capture ".into(), "old-coder".into()],
                shared_policy: Some("git@example.com:team/policy.git".into()),
                ..req(dir.path())
            },
            None,
        )
        .unwrap();
        assert_eq!(
            &extra.init_args()[2..],
            [
                "--non-interactive",
                "--with",
                "policy",
                "--profile",
                "recommended",
                "--select",
                "old-coder,capture",
                "--shared-policy",
                "git@example.com:team/policy.git"
            ]
        );
        let custom = plan(
            &Request {
                profile: Some("custom".into()),
                select: vec!["capture".into()],
                ..req(dir.path())
            },
            None,
        )
        .unwrap();
        assert_eq!(
            &custom.init_args()[2..],
            [
                "--non-interactive",
                "--with",
                "policy",
                "--select",
                "capture"
            ]
        );
        let file = dir.path().join("selection.json");
        std::fs::write(&file, "{}").unwrap();
        let import = plan(
            &Request {
                profile: Some("import".into()),
                import: Some(file.display().to_string()),
                ..req(dir.path())
            },
            None,
        )
        .unwrap();
        assert_eq!(
            &import.init_args()[2..],
            [
                "--non-interactive".to_string(),
                "--with".into(),
                "policy".into(),
                "--import".into(),
                file.display().to_string()
            ]
        );
        let bad = |r: Request| matches!(plan(&r, None), Err(PlanError::Invalid(_)));
        assert!(bad(Request {
            profile: Some("custom".into()),
            ..req(dir.path())
        }));
        assert!(bad(Request {
            profile: Some("import".into()),
            import: Some("relative.json".into()),
            ..req(dir.path())
        }));
        assert!(bad(Request {
            select: vec!["no spaces".into()],
            ..req(dir.path())
        }));
        assert!(bad(Request {
            shared_policy: Some("--force".into()),
            ..req(dir.path())
        }));
    }

    #[test]
    fn shown_quotes_for_the_shell() {
        let args = vec!["init".to_string(), "/tmp/my project".to_string()];
        // PowerShell on Windows sets a variable as its own statement.
        let expected = if cfg!(windows) {
            "$env:AX_INIT_IDES='claude cursor'; ax init '/tmp/my project'"
        } else {
            "AX_INIT_IDES='claude cursor' ax init '/tmp/my project'"
        };
        assert_eq!(
            shown("ax", &args, Some(("AX_INIT_IDES", "claude cursor"))),
            expected
        );
    }

    #[test]
    fn colours_are_taken_out_of_the_output() {
        assert_eq!(strip_ansi("\u{1b}[32mok\u{1b}[0m done"), "ok done");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_job_streams_output_and_finishes() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("ax");
        std::fs::write(
            &fake,
            "#!/bin/sh\nif [ \"$1\" = mcp ]; then echo '{\"token\":\"secret-token\",\"key_id\":\"admin\",\"local_url\":\"http://127.0.0.1:7444/projects/p/mcp\"}'; exit 0; fi\necho \"init $2 ides=$AX_INIT_IDES\"\necho warn >&2\n",
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let project = dir.path().join("project");
        std::fs::create_dir(&project).unwrap();
        let mut r = req(&project);
        r.ides = Some(vec!["claude".into()]);
        r.serve_port = Some(7444);
        let jobs = Jobs::default();
        let job = jobs.start(plan(&r, None).unwrap(), fake).await;
        for _ in 0..200 {
            if job.lock().await.state != State::Running {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        let j = job.lock().await;
        assert_eq!(j.state, State::Done, "{:?}", j.lines);
        assert!(j.lines.iter().any(|l| l.contains("ides=claude")));
        assert!(j.lines.iter().any(|l| l == "warn"));
        assert_eq!(j.token.as_deref(), Some("secret-token"));
        let shown = j.json(0).to_string();
        assert!(
            !shown.contains("secret-token"),
            "the key never leaves AX Admin"
        );
        assert_eq!(j.json(0)["canConnect"], true);
    }
}

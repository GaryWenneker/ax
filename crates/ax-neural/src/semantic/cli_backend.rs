//! Vendor CLIs as the answer backend: the coding CLIs already installed and signed in on
//! this machine (Claude Code, GitHub Copilot CLI, OpenAI Codex, Cursor agent) can word an
//! answer in place of ax's local model.
//!
//! Rules (Gary, 2026-12-12): never an API key. ax never passes, stores or reads one; every
//! CLI is spawned with a clean, minimal environment (an allow-list, so `*_API_KEY` and token
//! variables never reach it) and uses the login the user made with that CLI. The CLI only
//! formulates text from the evidence ax gives: every tool, file edit, shell and MCP server
//! is switched off with the vendor's own flags, it runs in an empty temporary folder, with a
//! timeout and cancellation. ax's grounding check still drops every unsupported line, and on
//! failure ax falls back to the local model, then to its own answer.
//!
//! The choice is per machine (`~/.ax/models/answer-backend.json`); the default is the local
//! model.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// A vendor CLI ax can use to word answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Vendor {
    Claude,
    Copilot,
    Codex,
    Cursor,
}

pub const VENDORS: [Vendor; 4] = [
    Vendor::Claude,
    Vendor::Copilot,
    Vendor::Codex,
    Vendor::Cursor,
];

/// How long an answer may take before ax gives up on the CLI and falls back.
pub const ANSWER_TIMEOUT: Duration = Duration::from_secs(120);
/// How long a version or sign-in check may take.
pub const STATUS_TIMEOUT: Duration = Duration::from_secs(15);

/// The one-line system prompt for CLIs that take one: it replaces the CLI's own agent prompt.
const SHORT_SYSTEM: &str = "You are a text writer inside ax. You have no tools and you never act. Follow the instructions in the message and answer only from the facts it gives.";

impl Vendor {
    pub fn id(self) -> &'static str {
        match self {
            Vendor::Claude => "claude",
            Vendor::Copilot => "copilot",
            Vendor::Codex => "codex",
            Vendor::Cursor => "cursor",
        }
    }

    /// The name the UI shows after "by", e.g. "by Claude CLI".
    pub fn label(self) -> &'static str {
        match self {
            Vendor::Claude => "Claude CLI",
            Vendor::Copilot => "Copilot CLI",
            Vendor::Codex => "Codex CLI",
            Vendor::Cursor => "Cursor CLI",
        }
    }

    pub fn product(self) -> &'static str {
        match self {
            Vendor::Claude => "Claude Code",
            Vendor::Copilot => "GitHub Copilot CLI",
            Vendor::Codex => "OpenAI Codex CLI",
            Vendor::Cursor => "Cursor CLI",
        }
    }

    pub fn from_id(id: &str) -> Option<Vendor> {
        VENDORS.into_iter().find(|v| v.id() == id.trim())
    }

    /// The program names to look for, in order. Cursor: `cursor-agent`, not `agent` (since
    /// Grok Build, `agent` may run the Grok CLI; see the install script at
    /// https://cursor.com/install?win32=true).
    fn programs(self) -> &'static [&'static str] {
        match self {
            Vendor::Claude => &["claude"],
            Vendor::Copilot => &["copilot"],
            Vendor::Codex => &["codex"],
            Vendor::Cursor => &["cursor-agent"],
        }
    }

    /// The vendor's own install and sign-in page.
    pub fn docs(self) -> &'static str {
        match self {
            Vendor::Claude => "https://code.claude.com/docs/en/setup",
            Vendor::Copilot => {
                "https://docs.github.com/en/copilot/how-tos/set-up/install-copilot-cli"
            }
            Vendor::Codex => "https://learn.chatgpt.com/docs/cli.md",
            Vendor::Cursor => "https://cursor.com/cli",
        }
    }
}

// ---------------------------------------------------------------------------------------
// The choice (per machine)
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct Choice {
    /// `local` or a vendor id.
    #[serde(default)]
    backend: Option<String>,
    /// The vendor's model name, when the user set one for answers (`AX_ANSWER_MODEL` too).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
}

/// The model a CLI answers with: the one set for answers, else the vendor default for
/// answers. Cursor: `auto`, the model every plan includes (a chosen premium model may be
/// out of usage, see `cursor-agent --list-models`).
pub fn answer_model_for(vendor: Vendor) -> Option<String> {
    if let Ok(m) = std::env::var("AX_ANSWER_MODEL") {
        return Some(m).filter(|m| !m.trim().is_empty());
    }
    let set = choice_path()
        .ok()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|raw| serde_json::from_slice::<Choice>(&raw).ok())
        .and_then(|c| c.model)
        .filter(|m| !m.trim().is_empty());
    set.or_else(|| default_model(vendor).map(str::to_string))
}

/// The vendor default for answers when none is set.
pub fn default_model(vendor: Vendor) -> Option<&'static str> {
    match vendor {
        Vendor::Cursor => Some("auto"),
        _ => None,
    }
}

fn choice_path() -> Result<PathBuf, String> {
    Ok(super::models_dir()?.join("answer-backend.json"))
}

/// The vendor CLI answers come from on this machine; `None` is the local model (default).
pub fn chosen() -> Option<Vendor> {
    // A process-wide override (tests, a trial server) that leaves the machine's choice alone.
    if let Ok(id) = std::env::var("AX_ANSWER_BACKEND") {
        return Vendor::from_id(&id);
    }
    let raw = std::fs::read(choice_path().ok()?).ok()?;
    let choice: Choice = serde_json::from_slice(&raw).ok()?;
    Vendor::from_id(choice.backend.as_deref()?)
}

/// Chooses the backend: `local` or a vendor id.
pub fn choose(id: &str) -> Result<Option<Vendor>, String> {
    let id = id.trim();
    let vendor = match id {
        "local" | "" => None,
        other => Some(Vendor::from_id(other).ok_or_else(|| {
            format!("unknown answer backend '{other}'; use local, claude, copilot, codex or cursor")
        })?),
    };
    let choice = Choice {
        backend: Some(vendor.map_or("local", Vendor::id).to_string()),
        model: None,
    };
    super::write_atomic(
        &choice_path()?,
        &serde_json::to_vec_pretty(&choice).map_err(|e| e.to_string())?,
    )?;
    Ok(vendor)
}

// ---------------------------------------------------------------------------------------
// Finding the program (macOS, Linux, Windows)
// ---------------------------------------------------------------------------------------

/// Folders vendor installers use that may be missing from a GUI app's PATH.
fn extra_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = ax_utils::paths::home_dir() {
        dirs.push(home.join(".local").join("bin"));
        dirs.push(home.join(".claude").join("local"));
        dirs.push(home.join(".npm-global").join("bin"));
        dirs.push(home.join(".volta").join("bin"));
        dirs.push(home.join(".bun").join("bin"));
    }
    if cfg!(windows) {
        for var in ["APPDATA", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(var) {
                let base = PathBuf::from(base);
                dirs.push(base.join("npm"));
                dirs.push(base.join("Microsoft").join("WinGet").join("Links"));
                dirs.push(base.join("cursor-agent"));
                dirs.push(base.join("Programs").join("claude"));
            }
        }
    } else {
        dirs.push(PathBuf::from("/opt/homebrew/bin"));
        dirs.push(PathBuf::from("/usr/local/bin"));
        dirs.push(PathBuf::from("/usr/bin"));
    }
    dirs
}

/// The file names a program may have here: on Windows with each PATHEXT extension
/// (`.exe` before `.cmd` shims).
fn candidates(name: &str, windows: bool) -> Vec<String> {
    if !windows {
        return vec![name.to_string()];
    }
    let mut exts = vec![".exe".to_string(), ".cmd".to_string(), ".bat".to_string()];
    if let Ok(pathext) = std::env::var("PATHEXT") {
        for ext in pathext.split(';').map(str::to_lowercase) {
            if !ext.is_empty() && !exts.contains(&ext) && ext != ".ps1" {
                exts.push(ext);
            }
        }
    }
    exts.into_iter().map(|e| format!("{name}{e}")).collect()
}

fn find_in(dirs: &[PathBuf], names: &[&str], windows: bool) -> Option<PathBuf> {
    for name in names {
        for dir in dirs {
            for file in candidates(name, windows) {
                let path = dir.join(&file);
                if path.is_file() {
                    return Some(path);
                }
            }
        }
    }
    None
}

/// Where the vendor's CLI is on this machine.
pub fn find_program(vendor: Vendor) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    dirs.extend(extra_dirs());
    find_in(&dirs, vendor.programs(), cfg!(windows))
}

/// A Windows npm shim (`copilot.cmd`) runs `node <package>\x.js %*`. Batch files cannot
/// carry a multi-line argument safely, so ax runs node with the script itself. `None` when
/// the shim is not an npm one.
pub fn npm_shim_target(shim: &Path, body: &str) -> Option<PathBuf> {
    let dir = shim.parent()?;
    let at = body.find("%dp0%\\")? + "%dp0%\\".len();
    let rest = &body[at..];
    let end = rest.find('"')?;
    let rel = &rest[..end];
    if !rel.ends_with(".js") && !rel.ends_with(".mjs") && !rel.ends_with(".cjs") {
        return None;
    }
    Some(dir.join(rel.replace('\\', std::path::MAIN_SEPARATOR_STR)))
}

/// The program and leading arguments to start a CLI found at `path`.
fn launcher(path: &Path) -> (PathBuf, Vec<String>) {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_lowercase);
    if matches!(ext.as_deref(), Some("cmd") | Some("bat")) {
        if let Ok(body) = std::fs::read_to_string(path) {
            if let Some(script) = npm_shim_target(path, &body).filter(|s| s.is_file()) {
                let node = path
                    .parent()
                    .map(|d| d.join("node.exe"))
                    .filter(|n| n.is_file())
                    .unwrap_or_else(|| PathBuf::from("node"));
                return (node, vec![script.to_string_lossy().into_owned()]);
            }
        }
    }
    (path.to_path_buf(), Vec::new())
}

// ---------------------------------------------------------------------------------------
// The environment: an allow-list, never a key
// ---------------------------------------------------------------------------------------

/// Variables a CLI needs to find its home, its login and a shell; nothing else is passed.
const ENV_ALLOW: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TMPDIR",
    "TEMP",
    "TMP",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_STATE_HOME",
    "XDG_RUNTIME_DIR",
    "DBUS_SESSION_BUS_ADDRESS",
    // Windows
    "USERPROFILE",
    "USERNAME",
    "USERDOMAIN",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "PROGRAMDATA",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "SystemRoot",
    "SystemDrive",
    "windir",
    "ComSpec",
    "PATHEXT",
    "OS",
    "PROCESSOR_ARCHITECTURE",
    "NUMBER_OF_PROCESSORS",
    // Where each CLI keeps its login when the user moved it.
    "CLAUDE_CONFIG_DIR",
    "COPILOT_HOME",
    "CODEX_HOME",
    "CURSOR_CONFIG_DIR",
    // Corporate proxies and certificates (a work laptop).
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "NO_PROXY",
    "https_proxy",
    "http_proxy",
    "no_proxy",
    "NODE_EXTRA_CA_CERTS",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
];

/// Whether a variable carries a credential or would switch a CLI off its stored login.
/// Sources: Claude https://code.claude.com/docs/en/authentication (precedence: cloud
/// provider, ANTHROPIC_AUTH_TOKEN, ANTHROPIC_API_KEY, apiKeyHelper, CLAUDE_CODE_OAUTH_TOKEN);
/// Copilot https://docs.github.com/en/copilot/reference/cli-command-reference
/// (COPILOT_GITHUB_TOKEN > GH_TOKEN > GITHUB_TOKEN); Codex
/// https://learn.chatgpt.com/docs/non-interactive-mode (CODEX_API_KEY); Cursor
/// `cursor-agent --help` (CURSOR_API_KEY).
pub fn is_secret_var(name: &str) -> bool {
    let up = name.to_ascii_uppercase();
    up.ends_with("_API_KEY")
        || up.ends_with("_TOKEN")
        || up.contains("SECRET")
        || up.contains("PASSWORD")
        || matches!(
            up.as_str(),
            "ANTHROPIC_PROFILE"
                | "ANTHROPIC_FEDERATION_RULE_ID"
                | "ANTHROPIC_ORGANIZATION_ID"
                | "ANTHROPIC_BASE_URL"
                | "CLAUDE_CODE_USE_BEDROCK"
                | "CLAUDE_CODE_USE_VERTEX"
                | "CLAUDE_CODE_USE_FOUNDRY"
                | "COPILOT_ALLOW_ALL"
                | "COPILOT_GH_HOST"
                | "GH_HOST"
                | "CURSOR_API_ENDPOINT"
        )
}

/// The environment a CLI gets: the allow-listed variables of `from`, minus any secret.
pub fn clean_env<I>(from: I) -> Vec<(String, String)>
where
    I: IntoIterator<Item = (String, String)>,
{
    let mut out: Vec<(String, String)> = from
        .into_iter()
        .filter(|(k, _)| {
            ENV_ALLOW.iter().any(|a| {
                if cfg!(windows) {
                    a.eq_ignore_ascii_case(k)
                } else {
                    a == k
                }
            }) && !is_secret_var(k)
        })
        .collect();
    // A GUI app may start with a short PATH: add the installers' folders so a CLI's own
    // helpers (node for npm installs) are found too.
    let extra = extra_dirs();
    match out.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case("PATH")) {
        Some((_, path)) => {
            let mut dirs: Vec<PathBuf> = std::env::split_paths(path.as_str()).collect();
            for d in extra {
                if !dirs.contains(&d) {
                    dirs.push(d);
                }
            }
            if let Ok(joined) = std::env::join_paths(dirs) {
                *path = joined.to_string_lossy().into_owned();
            }
        }
        None => {
            if let Ok(joined) = std::env::join_paths(extra) {
                out.push(("PATH".into(), joined.to_string_lossy().into_owned()));
            }
        }
    }
    out.push(("NO_COLOR".into(), "1".into()));
    out
}

// ---------------------------------------------------------------------------------------
// The command per vendor
// ---------------------------------------------------------------------------------------

/// What to run for one answer: arguments after the program, and what goes to stdin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invocation {
    pub args: Vec<String>,
    pub stdin: Option<String>,
    /// Codex writes its last message here (relative to the work folder).
    pub output_file: Option<String>,
}

/// The whole prompt as one message: ax's instructions, then the facts and the question.
pub fn full_prompt(system: &str, user: &str) -> String {
    format!(
        "INSTRUCTIONS (from ax; you have no tools, only write the answer):\n{}\n\n{}",
        system.trim(),
        strip_chat_markers(user).trim()
    )
}

/// The local model's prompt carries Qwen chat markers; a vendor CLI gets plain text.
pub fn strip_chat_markers(text: &str) -> String {
    text.replace("<|im_start|>user\n", "")
        .replace("<|im_start|>assistant\n", "")
        .replace("<|im_start|>system\n", "")
        .replace("<|im_end|>", "")
}

/// The arguments that make each CLI a print-only text writer: no tools, no edits, no
/// shell, no MCP, no session kept. `model` is the vendor's model name when one is set.
pub fn invocation(vendor: Vendor, system: &str, user: &str, model: Option<&str>) -> Invocation {
    let prompt = full_prompt(system, user);
    let s = |v: &[&str]| v.iter().map(|a| a.to_string()).collect::<Vec<String>>();
    let mut inv = match vendor {
        // `claude --help` (2.1.278) and https://code.claude.com/docs/en/cli-reference:
        // --tools "" disables every built-in tool; --strict-mcp-config without --mcp-config
        // loads no MCP server; --setting-sources "" skips user/project/local settings (their
        // hooks and permissions); --permission-mode dontAsk denies whatever would ask. Not
        // --bare: it reads only ANTHROPIC_API_KEY, never the subscription login.
        Vendor::Claude => Invocation {
            args: s(&[
                "-p",
                "--output-format",
                "json",
                "--tools",
                "",
                "--strict-mcp-config",
                "--setting-sources",
                "",
                "--permission-mode",
                "dontAsk",
                "--disable-slash-commands",
                "--no-session-persistence",
                "--system-prompt",
                SHORT_SYSTEM,
            ]),
            stdin: Some(prompt),
            output_file: None,
        },
        // https://docs.github.com/en/copilot/reference/cli-command-reference and
        // .../copilot-cli-reference/cli-programmatic-reference: -p runs once and exits
        // (stdin is ignored with -p); "Requests that still require your approval are denied
        // in non-interactive runs", and deny rules win over any allow rule. Never
        // --allow-all-tools.
        Vendor::Copilot => {
            let mut args = s(&[
                "-s",
                "--no-color",
                "--no-ask-user",
                "--no-custom-instructions",
                "--disable-builtin-mcps",
                "--deny-tool=shell",
                "--deny-tool=write",
                "--deny-tool=read",
                "--deny-tool=url",
                "--deny-tool=memory",
            ]);
            args.push("-p".into());
            args.push(prompt);
            Invocation {
                args,
                stdin: None,
                output_file: None,
            }
        }
        // https://learn.chatgpt.com/docs/non-interactive-mode and
        // https://learn.chatgpt.com/docs/config-file/config-reference: exec runs once, in a
        // read-only sandbox, approvals never asked, shell/web/image tools off, no user config
        // (its MCP servers) and no rollout files; the prompt comes from stdin (`-`).
        Vendor::Codex => Invocation {
            args: s(&[
                "exec",
                "--sandbox",
                "read-only",
                "-c",
                "approval_policy=\"never\"",
                "-c",
                "web_search=\"disabled\"",
                "-c",
                "features.shell_tool=false",
                "-c",
                "features.view_image=false",
                "--ignore-user-config",
                "--ignore-rules",
                "--skip-git-repo-check",
                "--ephemeral",
                "--color",
                "never",
                "-o",
                "answer.txt",
                "-",
            ]),
            stdin: Some(prompt),
            output_file: Some("answer.txt".into()),
        },
        // `cursor-agent --help` (2026.11.13): --mode ask is read-only Q&A; without --force
        // commands are not run; the sandbox is on and the workspace is the empty folder.
        // Cursor's docs now redirect to Grok Build, so these flags come from the binary.
        Vendor::Cursor => {
            let mut args = s(&[
                "-p",
                "--output-format",
                "json",
                "--mode",
                "ask",
                "--sandbox",
                "enabled",
                "--trust",
                "--workspace",
                ".",
            ]);
            args.push(prompt);
            Invocation {
                args,
                stdin: None,
                output_file: None,
            }
        }
    };
    if let Some(m) = model.map(str::trim).filter(|m| !m.is_empty()) {
        let at = if vendor == Vendor::Codex { 1 } else { 0 };
        inv.args.insert(at, m.to_string());
        inv.args.insert(at, "--model".into());
    }
    inv
}

/// The answer text from a CLI's output. Claude and Cursor print one JSON result
/// (`{"type":"result","is_error":…,"result":"…"}`); the others print plain text.
pub fn parse_output(vendor: Vendor, stdout: &str) -> Result<String, String> {
    let trimmed = stdout.trim();
    if matches!(vendor, Vendor::Claude | Vendor::Cursor) {
        // The result is the last JSON line (a CLI may log before it).
        let parsed = trimmed
            .lines()
            .rev()
            .find_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
            .or_else(|| serde_json::from_str::<Value>(trimmed).ok());
        if let Some(v) = parsed {
            let result = v.get("result").and_then(Value::as_str).unwrap_or("");
            if v.get("is_error").and_then(Value::as_bool) == Some(true)
                || v.get("subtype")
                    .and_then(Value::as_str)
                    .is_some_and(|s| s.starts_with("error"))
            {
                return Err(sign_in_hint(
                    vendor,
                    if result.is_empty() {
                        "the CLI reported an error"
                    } else {
                        result
                    },
                ));
            }
            if !result.trim().is_empty() {
                return Ok(result.trim().to_string());
            }
        }
    }
    if trimmed.is_empty() {
        return Err(format!("{} returned no text", vendor.label()));
    }
    Ok(trimmed.to_string())
}

/// `text` cut to at most `max` characters at the end of a line (the local model's token
/// cap, for a CLI that has none); a first line longer than that is cut at a char.
pub fn clip_lines(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let mut out = String::new();
    for line in text.lines() {
        if out.len() + line.len() + 1 > max {
            break;
        }
        out.push_str(line);
        out.push('\n');
    }
    if out.is_empty() {
        out = text.chars().take(max).collect();
    }
    out.trim_end().to_string()
}

fn sign_in_hint(vendor: Vendor, msg: &str) -> String {
    let lower = msg.to_lowercase();
    if lower.contains("not logged in") || lower.contains("/login") || lower.contains("log in") {
        format!(
            "{} is not signed in on this machine: {}",
            vendor.label(),
            login_command(vendor)
        )
    } else {
        format!("{}: {}", vendor.label(), clip(msg, 300))
    }
}

fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}

// ---------------------------------------------------------------------------------------
// Running
// ---------------------------------------------------------------------------------------

/// What a finished process gave.
#[derive(Debug)]
pub struct Output {
    pub status: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Runs `program args` in `dir` with the clean environment, `stdin` written and closed,
/// killed at `timeout` or when `cancel` turns true.
pub fn run_process(
    program: &Path,
    args: &[String],
    stdin: Option<&str>,
    dir: &Path,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Output, String> {
    let (exe, mut lead) = launcher(program);
    lead.extend(args.iter().cloned());
    let mut cmd = Command::new(&exe);
    cmd.args(&lead)
        .current_dir(dir)
        .env_clear()
        .envs(clean_env(std::env::vars()))
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("cannot start {}: {e}", program.display()))?;
    if let Some(text) = stdin {
        if let Some(mut pipe) = child.stdin.take() {
            let text = text.to_string();
            std::thread::spawn(move || {
                let _ = pipe.write_all(text.as_bytes());
            });
        }
    }
    let mut out_pipe = child.stdout.take();
    let mut err_pipe = child.stderr.take();
    let out_reader = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(p) = out_pipe.as_mut() {
            let _ = p.read_to_string(&mut s);
        }
        s
    });
    let err_reader = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(p) = err_pipe.as_mut() {
            let _ = p.read_to_string(&mut s);
        }
        s
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(e) => return Err(e.to_string()),
        }
        if cancel.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("cancelled".into());
        }
        if started.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("timed out after {} s", timeout.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    Ok(Output {
        status: status.code(),
        stdout: out_reader.join().unwrap_or_default(),
        stderr: err_reader.join().unwrap_or_default(),
    })
}

/// Words an answer with the vendor's CLI. Returns the text, or why it failed.
pub fn generate(
    vendor: Vendor,
    system: &str,
    user: &str,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<String, String> {
    let program = find_program(vendor)
        .ok_or_else(|| format!("{} is not installed on this machine", vendor.label()))?;
    generate_with(vendor, &program, system, user, timeout, cancel)
}

/// [`generate`] with a given program (tests run a mock CLI).
pub fn generate_with(
    vendor: Vendor,
    program: &Path,
    system: &str,
    user: &str,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<String, String> {
    let work = tempfile::Builder::new()
        .prefix("ax-answer-")
        .tempdir()
        .map_err(|e| format!("cannot make a work folder: {e}"))?;
    let model = answer_model_for(vendor);
    let inv = invocation(vendor, system, user, model.as_deref());
    let out = run_process(
        program,
        &inv.args,
        inv.stdin.as_deref(),
        work.path(),
        timeout,
        cancel,
    )?;
    if let Some(file) = &inv.output_file {
        if let Ok(text) = std::fs::read_to_string(work.path().join(file)) {
            if !text.trim().is_empty() && out.status == Some(0) {
                return Ok(text.trim().to_string());
            }
        }
    }
    match parse_output(vendor, &out.stdout) {
        Ok(text) if out.status == Some(0) => Ok(text),
        Ok(text) if !matches!(vendor, Vendor::Claude | Vendor::Cursor) => Err(sign_in_hint(
            vendor,
            &format!(
                "exit {}: {}",
                out.status.unwrap_or(-1),
                if out.stderr.trim().is_empty() {
                    text
                } else {
                    out.stderr.trim().to_string()
                }
            ),
        )),
        Ok(text) => Ok(text),
        Err(e) if !out.stderr.trim().is_empty() && !e.contains("signed in") => {
            Err(sign_in_hint(vendor, out.stderr.trim()))
        }
        Err(e) => Err(e),
    }
}

// ---------------------------------------------------------------------------------------
// Detection
// ---------------------------------------------------------------------------------------

/// What ax knows about a vendor CLI on this machine.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detection {
    pub id: &'static str,
    pub label: &'static str,
    pub product: &'static str,
    pub installed: bool,
    pub path: Option<String>,
    pub version: Option<String>,
    /// `None`: this CLI has no cheap status command; Test tells.
    pub signed_in: Option<bool>,
    pub account: Option<String>,
    pub note: Option<String>,
}

/// The version from `--version` output: the first token that looks like one.
pub fn parse_version(text: &str) -> Option<String> {
    text.split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '-'))
        .map(|w| w.trim_start_matches('v').trim_end_matches(['.', '-']))
        .find(|w| w.chars().next().is_some_and(|c| c.is_ascii_digit()) && w.contains('.'))
        .map(str::to_string)
}

/// Whether the CLI is signed in, from its status output. `None` when unknown.
pub fn parse_signed_in(
    vendor: Vendor,
    status: Option<i32>,
    text: &str,
) -> (Option<bool>, Option<String>) {
    let json = serde_json::from_str::<Value>(text.trim()).ok();
    match vendor {
        // `claude auth status` prints {"loggedIn":…, "authMethod":…, "email"?…}.
        Vendor::Claude => match json {
            Some(v) => (
                v.get("loggedIn").and_then(Value::as_bool),
                v.get("email")
                    .or_else(|| v.get("account"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| {
                        v.get("authMethod")
                            .and_then(Value::as_str)
                            .filter(|m| *m != "none")
                            .map(str::to_string)
                    }),
            ),
            None => (None, None),
        },
        // `cursor-agent status --format json`; the shape is not documented, so read the
        // likely keys and fall back to the words.
        Vendor::Cursor => {
            if let Some(v) = json {
                for key in ["isAuthenticated", "authenticated", "loggedIn", "isLoggedIn"] {
                    if let Some(b) = v.get(key).and_then(Value::as_bool) {
                        let who = v
                            .get("email")
                            .or_else(|| v.get("userEmail"))
                            .and_then(Value::as_str)
                            .map(str::to_string);
                        return (Some(b), who);
                    }
                }
                if let Some(e) = v.get("email").and_then(Value::as_str) {
                    return (Some(true), Some(e.to_string()));
                }
            }
            words_signed_in(text)
        }
        // `codex login status` exits 0 when logged in.
        Vendor::Codex => match status {
            Some(0) => (
                Some(true),
                Some(text.trim().lines().next().unwrap_or("").to_string())
                    .filter(|s| !s.is_empty()),
            ),
            Some(_) => (Some(false), None),
            None => (None, None),
        },
        Vendor::Copilot => (None, None),
    }
}

fn words_signed_in(text: &str) -> (Option<bool>, Option<String>) {
    let lower = text.to_lowercase();
    if lower.contains("not logged in")
        || lower.contains("not authenticated")
        || lower.contains("logged out")
    {
        (Some(false), None)
    } else if lower.contains("logged in") || lower.contains("authenticated") {
        (Some(true), None)
    } else {
        (None, None)
    }
}

fn status_args(vendor: Vendor) -> Option<&'static [&'static str]> {
    match vendor {
        Vendor::Claude => Some(&["auth", "status"]),
        Vendor::Cursor => Some(&["status", "--format", "json"]),
        Vendor::Codex => Some(&["login", "status"]),
        // No status command is documented for Copilot CLI; Test runs a probe.
        Vendor::Copilot => None,
    }
}

fn quick(program: &Path, args: &[&str]) -> Option<Output> {
    let dir = std::env::temp_dir();
    let never = AtomicBool::new(false);
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    run_process(program, &args, None, &dir, STATUS_TIMEOUT, &never).ok()
}

/// Looks for one vendor's CLI: path, version and (where cheap) whether it is signed in.
pub fn detect(vendor: Vendor) -> Detection {
    let mut d = Detection {
        id: vendor.id(),
        label: vendor.label(),
        product: vendor.product(),
        installed: false,
        path: None,
        version: None,
        signed_in: None,
        account: None,
        note: None,
    };
    let Some(program) = find_program(vendor) else {
        return d;
    };
    d.installed = true;
    d.path = Some(program.display().to_string());
    if let Some(out) = quick(&program, &["--version"]) {
        d.version = parse_version(&format!("{}\n{}", out.stdout, out.stderr));
    }
    match status_args(vendor) {
        Some(args) => match quick(&program, args) {
            Some(out) => {
                let (signed, who) =
                    parse_signed_in(vendor, out.status, &format!("{}{}", out.stdout, out.stderr));
                d.signed_in = signed;
                d.account = who;
            }
            None => d.note = Some("The sign-in check did not answer; use Test.".into()),
        },
        None => d.note = Some("This CLI has no sign-in check; use Test.".into()),
    }
    d
}

/// Every vendor, detected now.
pub fn detect_all() -> Vec<Detection> {
    let handles: Vec<_> = VENDORS
        .into_iter()
        .map(|v| std::thread::spawn(move || detect(v)))
        .collect();
    handles.into_iter().filter_map(|h| h.join().ok()).collect()
}

/// Runs a tiny probe ("Say OK") through a CLI: whether it works with the login here.
pub fn test(vendor: Vendor) -> Value {
    let started = Instant::now();
    let never = AtomicBool::new(false);
    let result = generate(
        vendor,
        "Reply with the single word OK.",
        "Say OK",
        Duration::from_secs(90),
        &never,
    );
    let ms = started.elapsed().as_millis() as u64;
    match result {
        Ok(text) => {
            json!({ "ok": true, "backend": vendor.id(), "label": vendor.label(), "text": clip(&text, 200), "ms": ms })
        }
        Err(e) => {
            json!({ "ok": false, "backend": vendor.id(), "label": vendor.label(), "error": e, "ms": ms })
        }
    }
}

// ---------------------------------------------------------------------------------------
// Install and sign-in help for this machine
// ---------------------------------------------------------------------------------------

/// The machine as install help needs it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Platform {
    /// macos, linux or windows.
    pub os: String,
    /// debian, fedora, alpine, arch, … (Linux only).
    pub family: Option<String>,
    pub arch: String,
}

/// This machine.
pub fn platform() -> Platform {
    let family = if std::env::consts::OS == "linux" {
        std::fs::read_to_string("/etc/os-release")
            .ok()
            .map(|t| linux_family(&t))
    } else {
        None
    };
    Platform {
        os: match std::env::consts::OS {
            "macos" => "macos",
            "windows" => "windows",
            _ => "linux",
        }
        .into(),
        family,
        arch: std::env::consts::ARCH.into(),
    }
}

/// The distro family from /etc/os-release (`ID` and `ID_LIKE`).
pub fn linux_family(os_release: &str) -> String {
    let mut ids = Vec::new();
    for line in os_release.lines() {
        if let Some(v) = line
            .strip_prefix("ID=")
            .or_else(|| line.strip_prefix("ID_LIKE="))
        {
            ids.extend(
                v.trim_matches('"')
                    .split_whitespace()
                    .map(str::to_lowercase),
            );
        }
    }
    for (family, members) in [
        ("debian", &["debian", "ubuntu"][..]),
        ("fedora", &["fedora", "rhel", "centos"][..]),
        ("alpine", &["alpine"][..]),
        ("arch", &["arch"][..]),
        ("suse", &["suse", "opensuse"][..]),
    ] {
        if ids.iter().any(|i| members.contains(&i.as_str())) {
            return family.into();
        }
    }
    "other".into()
}

/// One way to install, as a command to copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstallCommand {
    pub label: &'static str,
    pub command: &'static str,
    /// macos, linux, windows: where it works.
    pub os: &'static [&'static str],
}

const MAC: &[&str] = &["macos"];
const UNIX: &[&str] = &["macos", "linux"];
const WIN: &[&str] = &["windows"];
const ALL: &[&str] = &["macos", "linux", "windows"];

/// Every official install command of a vendor, from its docs (see [`Vendor::docs`]).
pub fn install_commands(vendor: Vendor) -> Vec<InstallCommand> {
    let c = |label, command, os| InstallCommand { label, command, os };
    match vendor {
        // https://code.claude.com/docs/en/setup
        Vendor::Claude => vec![
            c("Native installer", "curl -fsSL https://claude.ai/install.sh | bash", UNIX),
            c("Homebrew", "brew install --cask claude-code", MAC),
            c("PowerShell", "irm https://claude.ai/install.ps1 | iex", WIN),
            c("WinGet", "winget install Anthropic.ClaudeCode", WIN),
            c(
                "Command Prompt",
                "curl -fsSL https://claude.ai/install.cmd -o install.cmd && install.cmd && del install.cmd",
                WIN,
            ),
            c("npm (Node 18+)", "npm install -g @anthropic-ai/claude-code@latest", ALL),
        ],
        // https://docs.github.com/en/copilot/how-tos/set-up/install-copilot-cli
        Vendor::Copilot => vec![
            c("Homebrew", "brew install --cask copilot-cli", UNIX),
            c("Install script", "curl -fsSL https://gh.io/copilot-install | bash", UNIX),
            c("WinGet", "winget install GitHub.Copilot", WIN),
            c("npm (Node 22+)", "npm install -g @github/copilot", ALL),
        ],
        // https://learn.chatgpt.com/docs/cli.md
        Vendor::Codex => vec![
            c("Install script", "curl -fsSL https://chatgpt.com/codex/install.sh | sh", UNIX),
            c("Homebrew", "brew install --cask codex", MAC),
            c(
                "PowerShell",
                "powershell -ExecutionPolicy ByPass -c \"irm https://chatgpt.com/codex/install.ps1 | iex\"",
                WIN,
            ),
            c("npm", "npm install -g @openai/codex", ALL),
        ],
        // The install scripts at https://cursor.com/install and
        // https://cursor.com/install?win32=true (Cursor's CLI docs now redirect to Grok Build).
        Vendor::Cursor => vec![
            c("Install script", "curl https://cursor.com/install -fsS | bash", UNIX),
            c("PowerShell", "irm 'https://cursor.com/install?win32=true' | iex", WIN),
        ],
    }
}

/// The command that signs a CLI in with the user's own account (never an API key).
pub fn login_command(vendor: Vendor) -> &'static str {
    match vendor {
        Vendor::Claude => "claude auth login",
        Vendor::Copilot => "copilot login",
        Vendor::Codex => "codex login",
        Vendor::Cursor => "cursor-agent login",
    }
}

/// Install help for a vendor on a platform: the commands for it first, the rest apart.
pub fn install_help(vendor: Vendor, p: &Platform) -> Value {
    let (fits, other): (Vec<InstallCommand>, Vec<InstallCommand>) = install_commands(vendor)
        .into_iter()
        .partition(|c| c.os.contains(&p.os.as_str()));
    json!({
        "docs": vendor.docs(),
        "commands": fits,
        "other": other,
        "login": login_command(vendor),
    })
}

/// Everything Settings → Answer model shows.
pub fn overview() -> Value {
    let p = platform();
    let chosen = chosen();
    let backends: Vec<Value> = detect_all()
        .into_iter()
        .map(|d| {
            let vendor = Vendor::from_id(d.id).expect("known vendor");
            let mut v = serde_json::to_value(&d).unwrap_or(Value::Null);
            v["install"] = install_help(vendor, &p);
            v
        })
        .collect();
    json!({
        "chosen": chosen.map_or("local", Vendor::id),
        "platform": p,
        "backends": backends,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_vendor_forbids_tools() {
        let claude = invocation(
            Vendor::Claude,
            "SYS",
            "<|im_start|>user\nQ<|im_end|>\n",
            None,
        );
        let a = claude.args.join(" ");
        assert!(
            a.starts_with("-p --output-format json --tools  --strict-mcp-config"),
            "{a}"
        );
        let tools = claude.args.iter().position(|x| x == "--tools").unwrap();
        assert_eq!(claude.args[tools + 1], "");
        assert!(a.contains("--permission-mode dontAsk"));
        assert!(a.contains("--setting-sources "));
        assert!(!a.contains("--bare"), "bare skips the subscription login");
        assert!(!a.contains("bypassPermissions") && !a.contains("--allowedTools"));
        let stdin = claude.stdin.unwrap();
        assert!(stdin.contains("SYS") && stdin.contains("Q") && !stdin.contains("<|im"));

        let copilot = invocation(Vendor::Copilot, "S", "U", None).args;
        for deny in ["shell", "write", "read", "url", "memory"] {
            assert!(copilot.contains(&format!("--deny-tool={deny}")), "{deny}");
        }
        assert!(copilot.contains(&"--disable-builtin-mcps".to_string()));
        assert!(!copilot.iter().any(|a| a.starts_with("--allow")));
        let p = copilot.iter().position(|x| x == "-p").unwrap();
        assert!(copilot[p + 1].contains("S") && copilot[p + 1].contains("U"));

        let codex = invocation(Vendor::Codex, "S", "U", None);
        let a = codex.args.join(" ");
        assert!(a.starts_with("exec --sandbox read-only"));
        assert!(a.contains("approval_policy=\"never\"") && a.contains("features.shell_tool=false"));
        assert!(a.contains("--ignore-user-config") && a.contains("--ephemeral"));
        assert!(!a.contains("danger-full-access") && !a.contains("--full-auto"));
        assert_eq!(codex.args.last().unwrap(), "-");
        assert_eq!(codex.output_file.as_deref(), Some("answer.txt"));

        let cursor = invocation(Vendor::Cursor, "S", "U", None).args.join(" ");
        assert!(cursor.contains("--mode ask") && cursor.contains("--sandbox enabled"));
        assert!(
            !cursor.contains("--force")
                && !cursor.contains("--yolo")
                && !cursor.contains("--api-key")
        );
    }

    #[test]
    fn a_model_goes_after_the_subcommand() {
        let codex = invocation(Vendor::Codex, "S", "U", Some("gpt-5")).args;
        assert_eq!(&codex[..3], &["exec", "--model", "gpt-5"]);
        let claude = invocation(Vendor::Claude, "S", "U", Some("haiku")).args;
        assert_eq!(&claude[..2], &["--model", "haiku"]);
        assert!(!invocation(Vendor::Claude, "S", "U", Some(" "))
            .args
            .contains(&"--model".to_string()));
    }

    #[test]
    fn env_is_an_allow_list_without_keys() {
        let from = vec![
            ("PATH".to_string(), "/usr/bin".to_string()),
            ("HOME".to_string(), "/Users/x".to_string()),
            ("ANTHROPIC_API_KEY".to_string(), "sk-1".to_string()),
            ("OPENAI_API_KEY".to_string(), "sk-2".to_string()),
            ("CODEX_API_KEY".to_string(), "k".to_string()),
            ("CURSOR_API_KEY".to_string(), "k".to_string()),
            ("GITHUB_TOKEN".to_string(), "t".to_string()),
            ("GH_TOKEN".to_string(), "t".to_string()),
            ("COPILOT_GITHUB_TOKEN".to_string(), "t".to_string()),
            ("CLAUDE_CODE_OAUTH_TOKEN".to_string(), "t".to_string()),
            ("ANTHROPIC_AUTH_TOKEN".to_string(), "t".to_string()),
            ("ANTHROPIC_BASE_URL".to_string(), "http://proxy".to_string()),
            ("AWS_SECRET_ACCESS_KEY".to_string(), "s".to_string()),
            ("SOME_RANDOM".to_string(), "r".to_string()),
            ("CLAUDE_CONFIG_DIR".to_string(), "/c".to_string()),
        ];
        let env = clean_env(from);
        let names: Vec<&str> = env.iter().map(|(k, _)| k.as_str()).collect();
        assert!(names.contains(&"HOME") && names.contains(&"CLAUDE_CONFIG_DIR"));
        for bad in [
            "ANTHROPIC_API_KEY",
            "OPENAI_API_KEY",
            "CODEX_API_KEY",
            "CURSOR_API_KEY",
            "GITHUB_TOKEN",
            "GH_TOKEN",
            "COPILOT_GITHUB_TOKEN",
            "CLAUDE_CODE_OAUTH_TOKEN",
            "ANTHROPIC_AUTH_TOKEN",
            "ANTHROPIC_BASE_URL",
            "AWS_SECRET_ACCESS_KEY",
            "SOME_RANDOM",
        ] {
            assert!(!names.contains(&bad), "{bad} leaked");
        }
        assert!(env.iter().all(|(k, _)| !is_secret_var(k)));
        let path = &env.iter().find(|(k, _)| k == "PATH").unwrap().1;
        assert!(path.starts_with("/usr/bin"));
        for allowed in ENV_ALLOW {
            assert!(
                !is_secret_var(allowed),
                "{allowed} is on the allow list and looks secret"
            );
        }
    }

    #[test]
    fn outputs_are_read_per_vendor() {
        let ok = r#"{"type":"result","subtype":"success","is_error":false,"result":"OK"}"#;
        assert_eq!(parse_output(Vendor::Claude, ok).unwrap(), "OK");
        assert_eq!(
            parse_output(Vendor::Cursor, &format!("log line\n{ok}")).unwrap(),
            "OK"
        );
        let not = r#"{"type":"result","subtype":"success","is_error":true,"result":"Not logged in · Please run /login"}"#;
        let e = parse_output(Vendor::Claude, not).unwrap_err();
        assert!(
            e.contains("not signed in") && e.contains("claude auth login"),
            "{e}"
        );
        assert_eq!(parse_output(Vendor::Copilot, "  Hello\n").unwrap(), "Hello");
        assert!(parse_output(Vendor::Codex, " \n").is_err());
    }

    #[test]
    fn detection_reads_versions_and_sign_ins() {
        assert_eq!(
            parse_version("2.1.278 (Claude Code)").as_deref(),
            Some("2.1.278")
        );
        assert_eq!(parse_version("codex-cli 0.98.0").as_deref(), Some("0.98.0"));
        assert_eq!(
            parse_version("2026.11.13-eacade1").as_deref(),
            Some("2026.11.13-eacade1")
        );
        assert_eq!(
            parse_version("GitHub Copilot CLI v1.2.3.").as_deref(),
            Some("1.2.3")
        );
        assert_eq!(parse_version("no version"), None);

        let (s, who) = parse_signed_in(
            Vendor::Claude,
            Some(0),
            r#"{"loggedIn":true,"authMethod":"claude.ai","email":"a@b"}"#,
        );
        assert_eq!((s, who.as_deref()), (Some(true), Some("a@b")));
        let (s, who) = parse_signed_in(
            Vendor::Claude,
            Some(1),
            r#"{"loggedIn":false,"authMethod":"none"}"#,
        );
        assert_eq!((s, who), (Some(false), None));
        assert_eq!(
            parse_signed_in(Vendor::Codex, Some(0), "Logged in using ChatGPT\n"),
            (Some(true), Some("Logged in using ChatGPT".into()))
        );
        assert_eq!(
            parse_signed_in(Vendor::Codex, Some(1), "Not logged in").0,
            Some(false)
        );
        assert_eq!(
            parse_signed_in(
                Vendor::Cursor,
                Some(0),
                r#"{"isAuthenticated":true,"email":"c@d"}"#
            )
            .0,
            Some(true)
        );
        assert_eq!(
            parse_signed_in(Vendor::Cursor, Some(1), "Not logged in").0,
            Some(false)
        );
        assert_eq!(parse_signed_in(Vendor::Copilot, Some(0), "x").0, None);
    }

    #[test]
    fn install_help_fits_the_machine() {
        let mac = Platform {
            os: "macos".into(),
            family: None,
            arch: "aarch64".into(),
        };
        let win = Platform {
            os: "windows".into(),
            family: None,
            arch: "x86_64".into(),
        };
        let linux = Platform {
            os: "linux".into(),
            family: Some("debian".into()),
            arch: "x86_64".into(),
        };
        let h = install_help(Vendor::Claude, &mac);
        let cmds: Vec<&str> = h["commands"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["command"].as_str().unwrap())
            .collect();
        assert!(cmds.contains(&"curl -fsSL https://claude.ai/install.sh | bash"));
        assert!(cmds.contains(&"brew install --cask claude-code"));
        assert!(!cmds.iter().any(|c| c.contains("install.ps1")));
        assert!(h["other"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["command"].as_str().unwrap().contains("install.ps1")));
        assert_eq!(h["login"], "claude auth login");
        assert_eq!(h["docs"], "https://code.claude.com/docs/en/setup");

        let w = install_help(Vendor::Copilot, &win);
        let cmds: Vec<&str> = w["commands"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["command"].as_str().unwrap())
            .collect();
        assert_eq!(
            cmds,
            vec![
                "winget install GitHub.Copilot",
                "npm install -g @github/copilot"
            ]
        );
        let l = install_help(Vendor::Codex, &linux);
        assert!(l["commands"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| !c["command"]
                .as_str()
                .unwrap()
                .contains("brew install --cask codex")));
        for v in VENDORS {
            for p in [&mac, &win, &linux] {
                assert!(
                    !install_help(v, p)["commands"]
                        .as_array()
                        .unwrap()
                        .is_empty(),
                    "{v:?} {p:?}"
                );
            }
            assert!(install_help(v, &mac)["docs"]
                .as_str()
                .unwrap()
                .starts_with("https://"));
        }
        assert_eq!(linux_family("ID=ubuntu\nID_LIKE=debian\n"), "debian");
        assert_eq!(
            linux_family("ID=\"rocky\"\nID_LIKE=\"rhel centos fedora\"\n"),
            "fedora"
        );
        assert_eq!(linux_family("ID=nixos\n"), "other");
    }

    #[test]
    fn windows_npm_shims_run_node_directly() {
        let shim = Path::new("C:/Users/g/AppData/Roaming/npm/copilot.cmd");
        let body = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\"%_prog%\"  \"%dp0%\\node_modules\\@github\\copilot\\npm-loader.js\" %*\r\n";
        let target = npm_shim_target(shim, body).unwrap();
        let t = target.to_string_lossy().replace('\\', "/");
        assert!(
            t.ends_with("npm/node_modules/@github/copilot/npm-loader.js"),
            "{t}"
        );
        assert_eq!(npm_shim_target(shim, "@echo off\r\nsomething.exe %*"), None);
        assert_eq!(candidates("claude", false), vec!["claude"]);
        let w = candidates("claude", true);
        assert_eq!(&w[..3], &["claude.exe", "claude.cmd", "claude.bat"]);
    }

    #[test]
    fn long_answers_are_cut_at_a_line() {
        assert_eq!(clip_lines("short", 100), "short");
        assert_eq!(clip_lines("- one\n- two\n- three", 12), "- one\n- two");
        assert_eq!(clip_lines("abcdefghij", 4), "abcd");
    }

    #[test]
    fn choices_are_known_ids() {
        assert_eq!(Vendor::from_id("claude"), Some(Vendor::Claude));
        assert_eq!(Vendor::from_id("gemini"), None);
        for v in VENDORS {
            assert!(v.label().ends_with("CLI"));
        }
    }

    /// A mock CLI: a shell script that records its environment and prints a canned answer.
    #[cfg(unix)]
    fn mock_cli(dir: &Path, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("mock-cli");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[cfg(unix)]
    #[test]
    fn mock_cli_end_to_end_strips_keys_and_runs_in_an_empty_folder() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("seen.txt");
        let script = format!(
            "env > '{log}'; echo \"CWD=$(pwd) FILES=$(ls -A | wc -l)\" >> '{log}'; cat > /dev/null; echo '{{\"type\":\"result\",\"is_error\":false,\"result\":\"- Did it [1]\"}}'",
            log = log.display()
        );
        let cli = mock_cli(dir.path(), &script);
        // The parent process has keys; the child must not see them.
        std::env::set_var("ANTHROPIC_API_KEY", "sk-test-should-not-leak");
        std::env::set_var("GH_TOKEN", "gh-should-not-leak");
        let never = AtomicBool::new(false);
        let text = generate_with(
            Vendor::Claude,
            &cli,
            "SYS",
            "Q",
            Duration::from_secs(10),
            &never,
        )
        .unwrap();
        std::env::remove_var("ANTHROPIC_API_KEY");
        std::env::remove_var("GH_TOKEN");
        assert_eq!(text, "- Did it [1]");
        let seen = std::fs::read_to_string(&log).unwrap();
        assert!(!seen.contains("should-not-leak"), "{seen}");
        assert!(
            seen.contains("ax-answer-"),
            "runs in its own temp folder: {seen}"
        );
        assert!(
            seen.contains("FILES=0") || seen.contains("FILES=       0"),
            "{seen}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn mock_cli_timeout_cancel_and_failure() {
        let dir = tempfile::tempdir().unwrap();
        let slow = mock_cli(dir.path(), "sleep 5; echo late");
        let never = AtomicBool::new(false);
        let started = Instant::now();
        let e = generate_with(
            Vendor::Copilot,
            &slow,
            "S",
            "U",
            Duration::from_millis(300),
            &never,
        )
        .unwrap_err();
        assert!(e.contains("timed out"), "{e}");
        assert!(started.elapsed() < Duration::from_secs(3));
        let stop = AtomicBool::new(true);
        let e = generate_with(
            Vendor::Copilot,
            &slow,
            "S",
            "U",
            Duration::from_secs(10),
            &stop,
        )
        .unwrap_err();
        assert_eq!(e, "cancelled");
        let dir2 = tempfile::tempdir().unwrap();
        let failing = mock_cli(dir2.path(), "echo 'Error: not logged in' >&2; exit 1");
        let e = generate_with(
            Vendor::Codex,
            &failing,
            "S",
            "U",
            Duration::from_secs(10),
            &never,
        )
        .unwrap_err();
        assert!(e.contains("codex login"), "{e}");
    }
}

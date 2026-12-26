//! Chat history import from every agent vendor on this machine.
//!
//! Each vendor module finds its sessions ([`scan`]) and reads their turns
//! ([`read`]): one request and the answer to it, nothing else. Vendor agents,
//! skills, rules, plans, checkpoints, memories, config and usage are never read.
//! The engine ([`import_chats`]) writes new turns into `ax_session_turn` and the
//! conversation store, and keeps one ledger row per session
//! (`ax_chat_import_ledger`), so a second run reads only sessions that changed
//! and adds only turns that are not there yet.

pub mod antigravity;
pub mod claude;
pub mod codex;
pub mod continue_dev;
pub mod copilot_cli;
pub mod cursor_cli;
pub mod cursor_ide;
pub mod default_project;
pub mod gemini;
pub mod hermes;
pub mod jetbrains;
mod jobs;
pub mod kiro;
mod ledger;
pub mod opencode;
pub mod safety;
pub mod session_state;
pub mod vscode_copilot;
pub mod zed;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use serde_json::Value;
use sqlx::SqlitePool;

use crate::session_registry::{
    record_turn_end_with, record_turn_start_with, register_session_with, RegisterSession, TurnStart,
};

pub use jobs::{job_status, start_import_job, ImportProgress};

/// Most bytes of one conversation entry (the store's own limit).
const ENTRY_BYTES: usize = 8_000;
/// A turn with the same request this close in time is the same turn (a live hook
/// may have kept it under another id).
pub(crate) const SAME_TURN_MS: i64 = 10 * 60 * 1000;
/// A session written to this recently may still be answering its last request;
/// that request waits for the next run.
const IN_PROGRESS_MS: i64 = 60 * 1000;
/// An automatic import runs at most this often.
const AUTO_EVERY_MS: i64 = 5 * 60 * 1000;

/// Where a folder's chats are kept: the project root, and the folder itself
/// when it is not that root.
pub type PlaceOf<'a> = &'a (dyn Fn(&Path) -> (PathBuf, Option<String>) + Send + Sync);

/// An agent whose chats ax can import.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Vendor {
    Claude,
    Codex,
    CursorCli,
    CopilotCli,
    CursorIde,
    VscodeCopilot,
    Gemini,
    Opencode,
    Antigravity,
    Kiro,
    Continue,
    Zed,
    Hermes,
    Jetbrains,
}

impl Vendor {
    pub const ALL: [Vendor; 14] = [
        Vendor::Claude,
        Vendor::Codex,
        Vendor::CursorCli,
        Vendor::CopilotCli,
        Vendor::CursorIde,
        Vendor::VscodeCopilot,
        Vendor::Gemini,
        Vendor::Opencode,
        Vendor::Antigravity,
        Vendor::Kiro,
        Vendor::Continue,
        Vendor::Zed,
        Vendor::Hermes,
        Vendor::Jetbrains,
    ];

    /// The name in `--vendor`, `source = import:<name>` and the ledger.
    pub fn name(self) -> &'static str {
        match self {
            Vendor::Claude => "claude",
            Vendor::Codex => "codex",
            Vendor::CursorCli => "cursor-cli",
            Vendor::CopilotCli => "copilot-cli",
            Vendor::CursorIde => "cursor-ide",
            Vendor::VscodeCopilot => "vscode-copilot",
            Vendor::Gemini => "gemini",
            Vendor::Opencode => "opencode",
            Vendor::Antigravity => "antigravity",
            Vendor::Kiro => "kiro",
            Vendor::Continue => "continue",
            Vendor::Zed => "zed",
            Vendor::Hermes => "hermes",
            Vendor::Jetbrains => "jetbrains",
        }
    }

    /// What people call it.
    pub fn label(self) -> &'static str {
        match self {
            Vendor::Claude => "Claude Code",
            Vendor::Codex => "Codex",
            Vendor::CursorCli => "Cursor CLI",
            Vendor::CopilotCli => "Copilot CLI",
            Vendor::CursorIde => "Cursor IDE",
            Vendor::VscodeCopilot => "VS Code Copilot Chat",
            Vendor::Gemini => "Gemini CLI",
            Vendor::Opencode => "opencode",
            Vendor::Antigravity => "Antigravity",
            Vendor::Kiro => "Kiro",
            Vendor::Continue => "Continue",
            Vendor::Zed => "Zed",
            Vendor::Hermes => "Hermes Agent",
            Vendor::Jetbrains => "JetBrains AI Assistant",
        }
    }

    /// Whether this build reads the vendor's chats.
    pub fn supported(self) -> bool {
        true
    }

    /// Every vendor this build reads.
    pub fn supported_all() -> Vec<Vendor> {
        Vendor::ALL.into_iter().filter(|v| v.supported()).collect()
    }

    pub fn parse(text: &str) -> Option<Vendor> {
        let text = text.trim().to_ascii_lowercase().replace('_', "-");
        Vendor::ALL.into_iter().find(|v| v.name() == text)
    }

    /// The prefix of the session ids this vendor's chats get. Claude keeps its
    /// own session id, so imported turns meet the turns its hooks logged.
    pub fn session_prefix(self) -> &'static str {
        match self {
            Vendor::Claude => "",
            Vendor::Codex => "cx_",
            Vendor::CursorCli => "cur_",
            Vendor::CopilotCli => "cpl_",
            Vendor::CursorIde => "curide_",
            Vendor::VscodeCopilot => "vsc_",
            Vendor::Gemini => "gem_",
            Vendor::Opencode => "oc_",
            Vendor::Antigravity => "agy_",
            Vendor::Kiro => "kiro_",
            Vendor::Continue => "cont_",
            Vendor::Zed => "zed_",
            Vendor::Hermes => "her_",
            Vendor::Jetbrains => "jb_",
        }
    }

    /// The agent family History filters by (`--agent cursor`, `copilot`, …).
    pub fn agent(self) -> &'static str {
        match self {
            Vendor::Claude => "claude",
            Vendor::Codex => "codex",
            Vendor::CursorCli | Vendor::CursorIde => "cursor",
            Vendor::CopilotCli | Vendor::VscodeCopilot => "copilot",
            Vendor::Gemini => "gemini",
            Vendor::Opencode => "opencode",
            Vendor::Antigravity => "antigravity",
            Vendor::Kiro => "kiro",
            Vendor::Continue => "continue",
            Vendor::Zed => "zed",
            Vendor::Hermes => "hermes",
            Vendor::Jetbrains => "jetbrains",
        }
    }

    /// `ax_session_turn.source` of an imported turn.
    pub fn source(self) -> String {
        format!("import:{}", self.name())
    }
}

/// The vendors `vendor` names: one, or every one for `all` (or nothing given).
pub fn parse_vendors(vendor: Option<&str>) -> Result<Vec<Vendor>, String> {
    let text = vendor.map(str::trim).unwrap_or("");
    if text.is_empty() || text == "all" {
        return Ok(Vendor::supported_all());
    }
    // A comma list names several: `cursor-ide,gemini`.
    let mut out = Vec::new();
    for name in text.split(',').map(str::trim).filter(|n| !n.is_empty()) {
        let vendor = Vendor::parse(name)
            .filter(|v| v.supported())
            .ok_or_else(|| {
                let names: Vec<&str> = Vendor::supported_all().iter().map(|v| v.name()).collect();
                format!("unknown vendor {name:?}: use all, {}", names.join(", "))
            })?;
        if !out.contains(&vendor) {
            out.push(vendor);
        }
    }
    Ok(out)
}

/// The folders vendor data is read from.
#[derive(Debug, Clone)]
pub struct SourceHome {
    /// The person's home folder (`~`).
    pub home: PathBuf,
    /// `~/.claude/projects`, or `$CLAUDE_CONFIG_DIR/projects`.
    pub claude_projects: PathBuf,
    /// Where desktop apps keep their data: `~/Library/Application Support` on
    /// macOS, `~/.config` elsewhere (`%APPDATA%` on Windows).
    pub app_data: PathBuf,
    /// `~/.local/share`, or `$XDG_DATA_HOME`: where opencode keeps its data on
    /// every system, and Zed on Linux.
    pub xdg_data: PathBuf,
    /// Data an app keeps for this machine only: `~/Library/Application Support`
    /// on macOS, `%LOCALAPPDATA%` on Windows, `xdg_data` elsewhere.
    pub local_data: PathBuf,
}

impl SourceHome {
    /// Every vendor folder under `home`.
    pub fn at(home: &Path) -> SourceHome {
        let app_data = if cfg!(target_os = "macos") {
            home.join("Library").join("Application Support")
        } else if cfg!(windows) {
            home.join("AppData").join("Roaming")
        } else {
            home.join(".config")
        };
        let xdg_data = home.join(".local").join("share");
        let local_data = if cfg!(target_os = "macos") {
            app_data.clone()
        } else if cfg!(windows) {
            home.join("AppData").join("Local")
        } else {
            xdg_data.clone()
        };
        SourceHome {
            home: home.to_path_buf(),
            claude_projects: home.join(".claude").join("projects"),
            app_data,
            xdg_data,
            local_data,
        }
    }

    /// The vendor folders of this machine: `AX_CHAT_SOURCES_HOME` when set, else
    /// the home folder (`AX_HOME_DIR` in tests, so a test never reads the real one).
    pub fn detect() -> Option<SourceHome> {
        if let Some(dir) = std::env::var_os("AX_CHAT_SOURCES_HOME").filter(|d| !d.is_empty()) {
            return Some(SourceHome::at(Path::new(&dir)));
        }
        let home = ax_utils::paths::home_dir()?;
        let mut out = SourceHome::at(&home);
        // In a sandboxed home (`AX_HOME_DIR`, tests) an outside Claude folder is never read.
        let sandboxed = std::env::var_os("AX_HOME_DIR").is_some_and(|v| !v.is_empty());
        if let Ok(dir) = std::env::var("CLAUDE_CONFIG_DIR") {
            let dir = PathBuf::from(dir);
            if !dir.as_os_str().is_empty() && (!sandboxed || dir.starts_with(&home)) {
                out.claude_projects = dir.join("projects");
            }
        }
        if let Some(dir) = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from) {
            if dir.is_absolute() && (!sandboxed || dir.starts_with(&home)) {
                if !cfg!(target_os = "macos") && !cfg!(windows) {
                    out.local_data = dir.clone();
                }
                out.xdg_data = dir;
            }
        }
        Some(out)
    }
}

/// One chat session a vendor keeps.
#[derive(Debug, Clone, Default)]
pub struct SessionRef {
    /// The vendor's own id of the session (a file stem, a thread id, …).
    pub external_id: String,
    /// The file (or database) it is in.
    pub path: PathBuf,
    /// Last change (ms) and size of what it was read from; unchanged values mean
    /// an unchanged session.
    pub mtime_ms: i64,
    pub size: i64,
    /// The number of turns, when the source knows it without reading them.
    pub count_hint: Option<i64>,
    /// The folder the chat ran in.
    pub cwd: Option<String>,
    pub updated_ms: Option<i64>,
    pub title: Option<String>,
    /// Turns the scan already read (database sources).
    pub preloaded: Option<Vec<ChatTurn>>,
}

/// One request and the answer to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatTurn {
    /// Stable key of the turn within its session.
    pub turn_key: String,
    /// The session the turn belongs to when it is not the session's own id
    /// (Claude Code: a transcript can hold lines of another session).
    pub session: Option<String>,
    pub at_ms: i64,
    pub end_ms: i64,
    pub prompt: String,
    pub answer: String,
    /// The git branch the agent says the turn ran on, when its own record
    /// says so (Claude Code: `gitBranch`).
    pub branch: Option<String>,
}

/// The folders a vendor's chats are read from, for display.
pub fn source_paths(vendor: Vendor, home: &SourceHome) -> Vec<PathBuf> {
    match vendor {
        Vendor::Claude => vec![home.claude_projects.clone()],
        Vendor::Codex => codex::roots(home),
        Vendor::CursorCli => vec![cursor_cli::root(home)],
        Vendor::CopilotCli => copilot_cli::roots(home),
        Vendor::CursorIde => vec![cursor_ide::db_path(home)],
        Vendor::VscodeCopilot => vscode_copilot::roots(home),
        Vendor::Gemini => vec![gemini::root(home)],
        Vendor::Opencode => opencode::roots(home),
        Vendor::Antigravity => antigravity::roots(home),
        Vendor::Kiro => kiro::roots(home),
        Vendor::Continue => vec![continue_dev::root(home)],
        Vendor::Zed => zed::roots(home),
        Vendor::Hermes => hermes::roots(home),
        Vendor::Jetbrains => jetbrains::roots(home),
    }
}

/// Whether this machine has any of the vendor's chat folders.
pub fn detect(vendor: Vendor, home: &SourceHome) -> bool {
    source_paths(vendor, home).iter().any(|p| p.exists())
}

/// The vendor's sessions changed at or after `since_ms`.
pub async fn scan(
    vendor: Vendor,
    home: &SourceHome,
    since_ms: Option<i64>,
) -> Result<Vec<SessionRef>, String> {
    match vendor {
        Vendor::Claude => Ok(claude::scan(home, since_ms)),
        Vendor::Codex => Ok(codex::scan(home, since_ms).await),
        Vendor::CursorCli => Ok(cursor_cli::scan(home, since_ms)),
        Vendor::CopilotCli => copilot_cli::scan(home, since_ms).await,
        Vendor::CursorIde => cursor_ide::scan(home, since_ms).await,
        Vendor::VscodeCopilot => Ok(vscode_copilot::scan(home, since_ms)),
        Vendor::Gemini => Ok(gemini::scan(home, since_ms)),
        Vendor::Opencode => opencode::scan(home, since_ms).await,
        Vendor::Antigravity => Ok(antigravity::scan(home, since_ms).await),
        Vendor::Kiro => Ok(kiro::scan(home, since_ms).await),
        Vendor::Continue => Ok(continue_dev::scan(home, since_ms)),
        Vendor::Zed => zed::scan(home, since_ms).await,
        Vendor::Hermes => hermes::scan(home, since_ms).await,
        Vendor::Jetbrains => Ok(jetbrains::scan(home, since_ms)),
    }
}

/// What reading a session gives: its turns, oldest first, and the folder and
/// title when the scan did not know them.
#[derive(Debug, Clone, Default)]
pub struct SessionData {
    pub turns: Vec<ChatTurn>,
    pub cwd: Option<String>,
    pub title: Option<String>,
}

impl From<Vec<ChatTurn>> for SessionData {
    fn from(turns: Vec<ChatTurn>) -> Self {
        SessionData {
            turns,
            ..SessionData::default()
        }
    }
}

/// Every turn of one session.
pub async fn read(vendor: Vendor, session: &SessionRef) -> Result<SessionData, String> {
    if let Some(turns) = &session.preloaded {
        return Ok(turns.clone().into());
    }
    match vendor {
        Vendor::Claude => claude::read(session),
        Vendor::Codex => codex::read(session).map(Into::into),
        Vendor::CursorCli => cursor_cli::read(session).map(Into::into),
        Vendor::CopilotCli => copilot_cli::read(session).map(Into::into),
        Vendor::CursorIde => cursor_ide::read(session).await,
        Vendor::VscodeCopilot => vscode_copilot::read(session),
        Vendor::Gemini => gemini::read(session),
        Vendor::Opencode => opencode::read(session).await,
        Vendor::Antigravity => antigravity::read(session),
        Vendor::Kiro => kiro::read(session).await,
        Vendor::Continue => continue_dev::read(session),
        Vendor::Zed => zed::read(session).await,
        Vendor::Hermes => hermes::read(session).await,
        Vendor::Jetbrains => jetbrains::read(session),
    }
}

/// The turns after `cursor` (a turn key), or every turn when the key is not
/// among them.
pub fn read_from(turns: &[ChatTurn], cursor: Option<&str>) -> Vec<ChatTurn> {
    match cursor.and_then(|key| turns.iter().position(|t| t.turn_key == key)) {
        Some(at) => turns[at + 1..].to_vec(),
        None => turns.to_vec(),
    }
}

// ---------------------------------------------------------------- helpers

/// Text of a message's content: a string, or the `text` parts of an array.
pub(crate) fn content_text(content: &Value) -> Option<String> {
    match content {
        Value::String(text) => Some(text.clone()),
        Value::Array(items) => {
            let parts: Vec<&str> = items
                .iter()
                .filter(|item| {
                    matches!(
                        item.get("type").and_then(Value::as_str),
                        Some("text" | "input_text" | "output_text") | None
                    )
                })
                .filter_map(|item| item.get("text").and_then(Value::as_str))
                .collect();
            (!parts.is_empty()).then(|| parts.join("\n"))
        }
        _ => None,
    }
}

pub(crate) fn rfc3339_ms(stamp: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(stamp.trim())
        .ok()
        .map(|t| t.timestamp_millis())
}

/// A time since 1970 in milliseconds, from a number an agent wrote in
/// seconds, milliseconds, microseconds or nanoseconds: the size tells which.
pub(crate) fn epoch_ms(value: f64) -> Option<i64> {
    if !value.is_finite() || value <= 0.0 {
        return None;
    }
    let ms = if value < 1e11 {
        value * 1000.0
    } else if value < 1e14 {
        value
    } else if value < 1e17 {
        value / 1000.0
    } else {
        value / 1_000_000.0
    };
    Some(ms as i64)
}

/// A time an agent wrote as a date (`2026-12-01T10:00:00Z`) or as a number in
/// text (`1796119200000`).
pub(crate) fn stamp_ms(stamp: &str) -> Option<i64> {
    let stamp = stamp.trim();
    rfc3339_ms(stamp).or_else(|| stamp.parse::<f64>().ok().and_then(epoch_ms))
}

/// The folder an agent wrote down as a `file://` address or as a path. Only
/// an absolute folder counts.
pub(crate) fn folder_of(text: &str) -> Option<String> {
    let text = text.trim();
    let is_uri = text
        .get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case("file://"));
    let path = if is_uri {
        let rest = vscode_copilot::percent_decode(&text[7..]);
        let drive = rest.as_bytes();
        if drive.len() > 2 && drive[0] == b'/' && drive[2] == b':' {
            // `file:///C:/work/app` is `C:/work/app`.
            rest[1..].to_string()
        } else if rest.starts_with('/') {
            rest
        } else {
            // `file://server/share` is a share on another machine.
            format!("//{rest}")
        }
    } else {
        text.to_string()
    };
    let bytes = path.as_bytes();
    let drive = bytes.len() > 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'/' | b'\\');
    (path.starts_with('/') || path.starts_with('\\') || drive).then_some(path)
}

/// The turns of a chat read message by message: a request opens a turn, and
/// what the agent says after it joins that turn.
#[derive(Debug, Default)]
pub(crate) struct Turns {
    turns: Vec<ChatTurn>,
}

impl Turns {
    /// A message of the person. One that holds nothing the person wrote opens
    /// no turn.
    pub(crate) fn request(&mut self, key: impl Into<String>, at_ms: i64, text: &str) {
        let prompt = spoken_prompt(text);
        if prompt.is_empty() {
            return;
        }
        self.turns.push(ChatTurn {
            turn_key: key.into(),
            session: None,
            at_ms,
            end_ms: at_ms,
            prompt,
            answer: String::new(),
            branch: None,
        });
    }

    /// Text the agent said, added to the turn that is open.
    pub(crate) fn answer(&mut self, at_ms: i64, text: &str) {
        let text = text.trim();
        if let (Some(turn), false) = (self.turns.last_mut(), text.is_empty()) {
            if !turn.answer.is_empty() {
                turn.answer.push_str("\n\n");
            }
            turn.answer.push_str(text);
            turn.end_ms = turn.end_ms.max(at_ms);
        }
    }

    pub(crate) fn finish(self) -> Vec<ChatTurn> {
        self.turns
    }
}

/// The time in a `<timestamp>Mon, Dec 12, 2026, 10:12 PM (UTC+1)</timestamp>`
/// block that Cursor and Codex put in front of a request.
pub(crate) fn wrapper_time_ms(text: &str) -> Option<i64> {
    let start = text.find("<timestamp>")? + "<timestamp>".len();
    let end = start + text[start..].find("</timestamp>")?;
    let stamp = text[start..end].trim();
    if let Some(ms) = rfc3339_ms(stamp) {
        return Some(ms);
    }
    let (when, zone) = match stamp.rfind('(') {
        Some(at) => (
            stamp[..at].trim(),
            stamp[at + 1..].trim_end_matches(')').trim(),
        ),
        None => (stamp, "UTC"),
    };
    // "Mon, Dec 12, 2026, 10:12 PM": the weekday goes.
    let when = when.split_once(", ").map_or(when, |(day, rest)| {
        if day.len() <= 4 && day.chars().all(char::is_alphabetic) {
            rest
        } else {
            when
        }
    });
    let local = chrono::NaiveDateTime::parse_from_str(when, "%b %d, %Y, %I:%M %p")
        .or_else(|_| chrono::NaiveDateTime::parse_from_str(when, "%b %d, %Y, %I:%M:%S %p"))
        .ok()?;
    let offset = zone_offset_secs(zone)?;
    let zone = chrono::FixedOffset::east_opt(offset)?;
    local
        .and_local_timezone(zone)
        .single()
        .map(|t| t.timestamp_millis())
}

fn zone_offset_secs(zone: &str) -> Option<i32> {
    let rest = zone
        .strip_prefix("UTC")
        .or_else(|| zone.strip_prefix("GMT"))?;
    if rest.is_empty() {
        return Some(0);
    }
    let (sign, rest) = match rest.as_bytes()[0] {
        b'+' => (1, &rest[1..]),
        b'-' => (-1, &rest[1..]),
        _ => return None,
    };
    let (hours, minutes) = match rest.split_once(':') {
        Some((h, m)) => (h.parse::<i32>().ok()?, m.parse::<i32>().ok()?),
        None => (rest.parse::<i32>().ok()?, 0),
    };
    Some(sign * (hours * 3600 + minutes * 60))
}

/// What the person wrote: the `<timestamp>` block and client wrappers such as
/// `<available_subagents>` or `<system-reminder>` go, a `<user_query>` stays.
pub(crate) fn spoken_prompt(text: &str) -> String {
    let mut text = text.to_string();
    while let Some(start) = text.find("<timestamp>") {
        let end = text[start..]
            .find("</timestamp>")
            .map_or(text.len(), |e| start + e + "</timestamp>".len());
        text.replace_range(start..end, "");
    }
    let spoken = crate::session_registry::spoken_text(&text)
        .trim()
        .to_string();
    if spoken.is_empty() {
        // A request that is only a slash command (`/review`) is still a request;
        // spoken_text drops such lines because they mostly sit next to real words.
        let command = text.trim();
        if command.starts_with('/') && !command.contains(char::is_whitespace) && command.len() < 40
        {
            return command.to_string();
        }
    }
    spoken
}

/// A short stable hash of `text`.
pub(crate) fn short_hash(text: &str) -> String {
    blake3::hash(text.as_bytes()).to_hex()[..12].to_string()
}

/// Last change (ms) and size of a file.
pub(crate) fn file_stamp(path: &Path) -> Option<(i64, i64)> {
    let meta = std::fs::metadata(path).ok()?;
    let changed = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as i64);
    Some((changed, meta.len() as i64))
}

/// When a file was made (ms), or its last change when the system does not say.
pub(crate) fn file_birth_ms(path: &Path) -> i64 {
    let meta = std::fs::metadata(path).ok();
    meta.as_ref()
        .and_then(|m| m.created().or_else(|_| m.modified()).ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as i64)
}

/// The hash of a run of turns: keys and requests, so a rewritten history is
/// noticed while an answer that is still growing is not.
pub(crate) fn turns_hash(turns: &[ChatTurn]) -> String {
    let mut hasher = blake3::Hasher::new();
    for turn in turns {
        hasher.update(turn.turn_key.as_bytes());
        hasher.update(&[0]);
        hasher.update(turn.prompt.as_bytes());
        hasher.update(&[0]);
    }
    hasher.finalize().to_hex()[..32].to_string()
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

// ---------------------------------------------------------------- engine

/// What to import.
#[derive(Clone, Default)]
pub struct ImportOptions {
    pub vendors: Vec<Vendor>,
    /// Count only; write nothing (no turns, no ledger, no unassigned rows).
    pub dry_run: bool,
    /// Only turns from this moment on (and sessions changed since then).
    pub since_ms: Option<i64>,
    /// Only chats that belong to this project.
    pub project: Option<PathBuf>,
    /// Stop starting new sessions after this moment (the ledger resumes later).
    pub deadline: Option<Instant>,
    /// Where a chat that names no project goes instead of Unassigned: the
    /// person's default project ([`default_project`]); `None` parks it.
    pub default_project: Option<PathBuf>,
    pub progress: Option<Arc<ImportProgress>>,
}

/// What an import found and did for one vendor.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VendorReport {
    pub vendor: String,
    pub label: String,
    pub detected: bool,
    pub path: String,
    pub sessions_found: usize,
    /// Sessions none of whose turns were kept before.
    pub new_sessions: usize,
    /// Sessions kept before that got new turns.
    pub updated_sessions: usize,
    pub new_turns: usize,
    /// Turns that were already kept (an earlier import, or the live hooks).
    pub already_indexed: usize,
    /// Sessions the ledger shows unchanged; not read again.
    pub unchanged_sessions: usize,
    /// Sessions that name no ax project, waiting in the unassigned list.
    pub unassigned_sessions: usize,
    /// Sessions that name no ax project, written into the default project.
    #[serde(default)]
    pub default_project_sessions: usize,
    /// Sessions of another project than the one asked for.
    pub other_project_sessions: usize,
    pub errors: Vec<String>,
    pub last_import_ms: Option<i64>,
    /// Hook turns of an imported chat whose prompt the transcript does not
    /// have (subagent prompts the Copilot hook recorded as requests), marked
    /// `origin = agent` by this run. Never deleted.
    #[serde(default)]
    pub agent_turns_marked: usize,
}

/// What an import found and did.
/// One chat a run imports (or a dry run would): a row of the preview list.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionPreview {
    pub vendor: String,
    pub session_id: String,
    pub title: String,
    /// The project folder, or None when the chat waits unassigned.
    pub project: Option<String>,
    pub new_turns: usize,
    pub first_ms: i64,
    pub last_ms: i64,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatImportReport {
    pub dry_run: bool,
    /// False when a deadline stopped the run; the next run continues.
    pub complete: bool,
    pub vendors: Vec<VendorReport>,
    pub sessions_found: usize,
    pub new_sessions: usize,
    pub new_turns: usize,
    pub already_indexed: usize,
    /// Vendor chats waiting under Unassigned in total, from every run so far.
    #[serde(default)]
    pub parked_total: usize,
    /// When the automatic import (on history reads, at most every five
    /// minutes) last ran; None when it never did.
    #[serde(default)]
    pub auto_last_ms: Option<i64>,
    /// How often the automatic import may run at most.
    #[serde(default)]
    pub auto_every_ms: i64,
    /// The chats with new turns, for the preview list (read a range at a time
    /// through `import_status`, never sent whole).
    #[serde(skip)]
    pub sessions: Vec<SessionPreview>,
}

impl ChatImportReport {
    fn total(&mut self) {
        self.sessions_found = self.vendors.iter().map(|v| v.sessions_found).sum();
        self.new_sessions = self.vendors.iter().map(|v| v.new_sessions).sum();
        self.new_turns = self.vendors.iter().map(|v| v.new_turns).sum();
        self.already_indexed = self.vendors.iter().map(|v| v.already_indexed).sum();
    }
}

/// The report in words, one line per vendor.
pub fn format_report(report: &ChatImportReport) -> String {
    format_report_at(report, now_ms())
}

/// "12 min ago", "3 h ago", "2 days ago" between `at_ms` and `now_ms`.
pub fn ago(at_ms: i64, now_ms: i64) -> String {
    let secs = ((now_ms - at_ms).max(0)) / 1000;
    match secs {
        0..=59 => "just now".into(),
        60..=3_599 => format!("{} min ago", secs / 60),
        3_600..=172_799 => format!("{} h ago", secs / 3_600),
        _ => format!("{} days ago", secs / 86_400),
    }
}

/// A moment as UTC date and time with how long ago it was.
fn when(at_ms: i64, now_ms: i64) -> String {
    let stamp = chrono::DateTime::from_timestamp_millis(at_ms)
        .map(|d| d.format("%Y-%m-%d %H:%M UTC").to_string())
        .unwrap_or_default();
    format!("{stamp} ({})", ago(at_ms, now_ms))
}

/// [`format_report`] with a fixed clock (tests).
pub fn format_report_at(report: &ChatImportReport, now_ms: i64) -> String {
    let verb = if report.dry_run {
        "would import"
    } else {
        "imported"
    };
    let mut lines = Vec::new();
    for v in &report.vendors {
        if !v.detected {
            lines.push(format!("{}: not on this machine", v.label));
            continue;
        }
        let mut line = format!(
            "{}: {} chat(s) found; {verb} {} new turn(s) ({} new chat(s)); {} already indexed",
            v.label, v.sessions_found, v.new_turns, v.new_sessions, v.already_indexed
        );
        if v.default_project_sessions > 0 {
            line.push_str(&format!(
                "; {} chat(s) without a project went to the default project",
                v.default_project_sessions
            ));
        }
        if v.unassigned_sessions > 0 {
            line.push_str(&format!(
                "; {} chat(s) name no project (AX Admin > History > Import assigns them)",
                v.unassigned_sessions
            ));
        }
        if !v.errors.is_empty() {
            line.push_str(&format!("; {} could not be read", v.errors.len()));
        }
        if v.agent_turns_marked > 0 {
            line.push_str(&format!(
                "; {} hook turn(s) the transcript does not have marked as agent prompts",
                v.agent_turns_marked
            ));
        }
        match v.last_import_ms.filter(|ms| *ms > 0) {
            Some(at) => line.push_str(&format!(
                "; last import before this run {}",
                when(at, now_ms)
            )),
            None => line.push_str("; never imported before"),
        }
        lines.push(line);
    }
    if report.parked_total > 0 {
        lines.push(format!(
            "{} chat(s) in total wait under Unassigned: they reach History once assigned (ax history assign, or AX Admin > History > Import), or set a default project for new ones (ax history default-project <folder>)",
            report.parked_total
        ));
    }
    let every = if report.auto_every_ms > 0 {
        report.auto_every_ms
    } else {
        AUTO_EVERY_MS
    };
    lines.push(format!(
        "Automatic import: runs when history is read (ax history, ax_history, AX Admin), at most every {} min; {}",
        every / 60_000,
        match report.auto_last_ms.filter(|ms| *ms > 0) {
            Some(at) => format!("last ran {}", when(at, now_ms)),
            None => "has not run yet".into(),
        }
    ));
    if !report.complete {
        lines
            .push("Stopped at the time limit; the next run continues where this one ended.".into());
    }
    lines.join("\n")
}

/// One vendor's import state, for `ax doctor`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VendorImportRun {
    pub vendor: String,
    pub label: String,
    pub detected: bool,
    pub last_import_ms: Option<i64>,
}

/// When each vendor's chats were last imported and when the automatic import
/// last ran, read from the import ledger without importing anything.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportRuns {
    pub vendors: Vec<VendorImportRun>,
    pub auto_last_ms: Option<i64>,
    pub auto_every_ms: i64,
}

impl ImportRuns {
    /// The latest import of any detected vendor.
    pub fn latest_ms(&self) -> Option<i64> {
        self.vendors
            .iter()
            .filter(|v| v.detected)
            .filter_map(|v| v.last_import_ms)
            .max()
    }
}

/// [`ImportRuns`] from `pool` (the home store's ledger) for the vendors under `home`.
pub async fn import_runs_in(pool: &SqlitePool, home: &SourceHome) -> ImportRuns {
    let mut vendors = Vec::new();
    for vendor in Vendor::supported_all() {
        vendors.push(VendorImportRun {
            vendor: vendor.name().into(),
            label: vendor.label().into(),
            detected: detect(vendor, home),
            last_import_ms: ledger::last_run(pool, vendor.name())
                .await
                .filter(|ms| *ms > 0),
        });
    }
    ImportRuns {
        vendors,
        auto_last_ms: ledger::last_auto_run(pool).await,
        auto_every_ms: AUTO_EVERY_MS,
    }
}

/// [`import_runs_in`] for this machine; None without a home folder or store.
pub async fn import_runs() -> Option<ImportRuns> {
    let home = SourceHome::detect()?;
    let pool = crate::store::open_pool().await.ok()?;
    Some(import_runs_in(&pool, &home).await)
}

/// Where the import writes: one pool for everything (tests), or the home store
/// for the ledger and each project's own store for its turns.
#[derive(Clone, Copy)]
enum Target<'a> {
    Fixed(&'a SqlitePool),
    Stores,
}

/// Import the chats of `options.vendors` found under `home`.
pub async fn import_chats(
    home: &SourceHome,
    options: &ImportOptions,
    place_of: PlaceOf<'_>,
) -> Result<ChatImportReport, String> {
    import_into(Target::Stores, home, options, place_of).await
}

/// [`import_chats`] into one pool: the ledger, the unassigned list and every turn.
pub async fn import_chats_into(
    pool: &SqlitePool,
    home: &SourceHome,
    options: &ImportOptions,
    place_of: PlaceOf<'_>,
) -> Result<ChatImportReport, String> {
    import_into(Target::Fixed(pool), home, options, place_of).await
}

async fn import_into(
    target: Target<'_>,
    home: &SourceHome,
    options: &ImportOptions,
    place_of: PlaceOf<'_>,
) -> Result<ChatImportReport, String> {
    let ledger_pool = match target {
        Target::Fixed(pool) => pool.clone(),
        Target::Stores => crate::store::open_pool().await.map_err(|e| e.to_string())?,
    };
    let mut report = ChatImportReport {
        dry_run: options.dry_run,
        complete: true,
        ..ChatImportReport::default()
    };
    let only = options
        .project
        .as_ref()
        .map(|p| crate::context_cache::project_scope(p));
    for vendor in &options.vendors {
        let vendor = *vendor;
        let mut out = VendorReport {
            vendor: vendor.name().into(),
            label: vendor.label().into(),
            detected: detect(vendor, home),
            path: source_paths(vendor, home)
                .first()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            last_import_ms: ledger::last_run(&ledger_pool, vendor.name()).await,
            ..VendorReport::default()
        };
        if let Some(progress) = &options.progress {
            progress.set_vendor(vendor.name());
        }
        if out.detected {
            match scan(vendor, home, options.since_ms).await {
                Ok(sessions) => {
                    out.sessions_found = sessions.len();
                    if let Some(progress) = &options.progress {
                        progress.add_total(sessions.len());
                    }
                    for session in &sessions {
                        if options.deadline.is_some_and(|d| Instant::now() >= d) {
                            report.complete = false;
                            break;
                        }
                        let before = out.new_turns;
                        match import_session(
                            target,
                            home,
                            &ledger_pool,
                            vendor,
                            session,
                            options,
                            only.as_deref(),
                            place_of,
                            &mut out,
                        )
                        .await
                        {
                            Ok(Some(row)) => report.sessions.push(row),
                            Ok(None) => {}
                            Err(e) => out.errors.push(format!("{}: {e}", session.path.display())),
                        }
                        if let Some(progress) = &options.progress {
                            progress.session_done(out.new_turns - before);
                        }
                    }
                }
                Err(e) => out.errors.push(e),
            }
            if !options.dry_run && report.complete {
                ledger::mark_run(&ledger_pool, vendor.name(), now_ms()).await;
            }
        }
        report.vendors.push(out);
        if !report.complete {
            break;
        }
    }
    report.total();
    report.parked_total = parked_total(&ledger_pool).await;
    report.auto_last_ms = ledger::last_auto_run(&ledger_pool).await;
    report.auto_every_ms = AUTO_EVERY_MS;
    Ok(report)
}

/// How far the chat import reached for one vendor (F-039): its chats written to
/// a project, those parked under Unassigned, and its last import.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VendorCoverage {
    pub vendor: String,
    pub label: String,
    /// Chats the ledger knows that went into a project.
    pub imported: usize,
    /// Chats that wait under Unassigned.
    pub parked: usize,
    pub last_import_ms: Option<i64>,
}

/// [`VendorCoverage`] of every vendor this build reads, from the home store.
pub async fn coverage(pool: &SqlitePool) -> Vec<VendorCoverage> {
    let mut out = Vec::new();
    for vendor in Vendor::supported_all() {
        let imported = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM ax_chat_import_ledger WHERE source = ?1 AND project_id IS NOT NULL",
        )
        .bind(vendor.name())
        .fetch_one(pool)
        .await
        .unwrap_or(0)
        .max(0) as usize;
        let parked = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM ax_import_unassigned WHERE source = ?1",
        )
        .bind(vendor.source())
        .fetch_one(pool)
        .await
        .unwrap_or(0)
        .max(0) as usize;
        out.push(VendorCoverage {
            vendor: vendor.name().into(),
            label: vendor.label().into(),
            imported,
            parked,
            last_import_ms: ledger::last_run(pool, vendor.name()).await,
        });
    }
    out
}

/// The coverage in words: one line per vendor that has chats or ran.
pub fn format_coverage(rows: &[VendorCoverage], default: Option<&Path>) -> String {
    let mut lines: Vec<String> = rows
        .iter()
        .filter(|r| r.imported + r.parked > 0 || r.last_import_ms.is_some())
        .map(|r| {
            let last = r.last_import_ms.map_or_else(
                || "never imported".to_string(),
                |ms| {
                    chrono::DateTime::from_timestamp_millis(ms)
                        .map(|t| format!("last import {}", t.format("%Y-%m-%d %H:%M UTC")))
                        .unwrap_or_default()
                },
            );
            format!(
                "{}: {} chat(s) in History, {} parked under Unassigned, {last}",
                r.label, r.imported, r.parked
            )
        })
        .collect();
    if lines.is_empty() {
        lines.push("No agent chats imported yet.".into());
    }
    lines.push(match default {
        Some(root) => format!(
            "Chats without a project go to the default project {}.",
            root.display()
        ),
        None => {
            "Chats without a project are parked under Unassigned (no default project set).".into()
        }
    });
    lines.join("\n")
}

/// From this many parked chats on, doctor and preflight say so.
pub const PARKED_WARN_AT: usize = 10;

/// A warning when many chats wait under Unassigned, with what to do; `None` below [`PARKED_WARN_AT`].
pub fn parked_warning(parked: usize) -> Option<String> {
    (parked >= PARKED_WARN_AT).then(|| {
        format!(
            "{parked} agent chat(s) name no ax project and wait under Unassigned, so History does not show them. Assign them (ax history unassigned, ax history assign <id> --project <folder>, or AX Admin > History > Import), or set a default project for chats without one (ax history default-project <folder>)."
        )
    })
}

/// [`parked_total`] of this machine's home store; 0 when it cannot be read.
pub async fn parked_total_here() -> usize {
    match crate::store::open_pool().await {
        Ok(pool) => parked_total(&pool).await,
        Err(_) => 0,
    }
}

/// Vendor chats parked under Unassigned (the claude.ai export's own rows aside).
pub async fn parked_total(pool: &SqlitePool) -> usize {
    sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM ax_import_unassigned WHERE source LIKE 'import:%'",
    )
    .fetch_one(pool)
    .await
    .unwrap_or(0)
    .max(0) as usize
}

/// After a parked chat was assigned to the project at `root`: the ledger keeps
/// that project, so the chat's later turns go there instead of being parked again.
pub(crate) async fn remember_assignment(
    ledger_pool: &SqlitePool,
    body: &Value,
    root: &Path,
) -> Result<(), String> {
    let Some(vendor) = body
        .get("vendor")
        .and_then(Value::as_str)
        .and_then(Vendor::parse)
    else {
        return Ok(());
    };
    let Some(uuid) = body.get("uuid").and_then(Value::as_str) else {
        return Ok(());
    };
    let external = uuid.strip_prefix(vendor.session_prefix()).unwrap_or(uuid);
    sqlx::query(
        "UPDATE ax_chat_import_ledger SET project_id = ?1 WHERE source = ?2 AND external_session_id = ?3",
    )
    .bind(crate::context_cache::project_scope(root))
    .bind(vendor.name())
    .bind(external)
    .execute(ledger_pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

enum Placement {
    Project(PathBuf, Option<String>),
    Unassigned,
}

fn placement(vendor: Vendor, cwd: Option<&str>, home: &Path, place_of: PlaceOf<'_>) -> Placement {
    let folder = cwd.map(PathBuf::from);
    // The home folder holds `~/.ax` but is never a project.
    let is_home = |root: &Path| {
        let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        canon(root) == canon(home)
    };
    if vendor == Vendor::Claude {
        // As the Claude Code hooks do: a folder that is no project keeps its own history.
        let folder = folder.unwrap_or_default();
        let (root, source) = place_of(&folder);
        if is_home(&root) && !folder.as_os_str().is_empty() {
            return Placement::Project(folder.canonicalize().unwrap_or(folder), None);
        }
        return Placement::Project(root, source);
    }
    match folder {
        Some(folder) if folder.is_absolute() => {
            let (root, source) = place_of(&folder);
            if !is_home(&root) && crate::project_store::history_db_path(&root).is_some() {
                Placement::Project(root, source)
            } else {
                Placement::Unassigned
            }
        }
        _ => Placement::Unassigned,
    }
}

#[allow(clippy::too_many_arguments)]
async fn import_session(
    target: Target<'_>,
    home: &SourceHome,
    ledger_pool: &SqlitePool,
    vendor: Vendor,
    session: &SessionRef,
    options: &ImportOptions,
    only: Option<&str>,
    place_of: PlaceOf<'_>,
    out: &mut VendorReport,
) -> Result<Option<SessionPreview>, String> {
    let row = ledger::get(ledger_pool, vendor.name(), &session.external_id).await;
    if let Some(row) = &row {
        let unchanged = row.file_mtime == Some(session.mtime_ms)
            && row.file_size == Some(session.size)
            && session.count_hint.is_none_or(|n| n == row.turn_count);
        if unchanged && options.since_ms.is_none() {
            out.unchanged_sessions += 1;
            out.already_indexed += row.turn_count.max(0) as usize;
            return Ok(None);
        }
    }
    let data = read(vendor, session).await?;
    let mut turns = data.turns;
    let cwd = session.cwd.clone().or(data.cwd);
    let title = session.title.clone().or(data.title);
    turns.retain(|t| !t.prompt.trim().is_empty());
    let mut turns = same_turns_once(turns);
    if let Some(since) = options.since_ms {
        turns.retain(|t| t.at_ms >= since);
    }
    // A session written a moment ago may still be answering: its last request
    // waits for the next run, and the ledger keeps no stamp so that run reads it.
    let recent = now_ms() - session.mtime_ms < IN_PROGRESS_MS;
    let held_back = recent && turns.last().is_some_and(|t| t.answer.trim().is_empty());
    if held_back {
        turns.pop();
    }
    if turns.is_empty() {
        return Ok(None);
    }
    // Resume after the last turn the ledger has, when the turns up to it are unchanged.
    let start = row
        .as_ref()
        .and_then(|row| {
            let key = row.last_turn_key.as_deref()?;
            let at = turns.iter().position(|t| t.turn_key == key)?;
            (row.content_hash.as_deref() == Some(turns_hash(&turns[..=at]).as_str()))
                .then_some(at + 1)
        })
        .unwrap_or(0);
    let fresh_turns = &turns[start..];

    let mut placement = placement(vendor, cwd.as_deref(), &home.home, place_of);
    // A chat someone assigned earlier keeps that project.
    if let (Placement::Unassigned, Some(assigned)) = (
        &placement,
        row.as_ref().and_then(|r| r.project_id.as_deref()),
    ) {
        let root = PathBuf::from(assigned);
        if crate::project_store::history_db_path(&root).is_some() {
            placement = Placement::Project(root, None);
        }
    }
    // Else the person's default project takes it, with the folder it ran in kept.
    let mut to_default = false;
    if let (Placement::Unassigned, Some(default)) = (&placement, options.default_project.as_ref()) {
        if crate::project_store::history_db_path(default).is_some() {
            placement = Placement::Project(default.clone(), cwd.clone());
            to_default = true;
        }
    }
    let project_id = match &placement {
        Placement::Project(root, _) => Some(crate::context_cache::project_scope(root)),
        Placement::Unassigned => None,
    };
    if let Some(only) = only {
        if project_id.as_deref() != Some(only) {
            out.other_project_sessions += 1;
            return Ok(None);
        }
    }
    // A project that keeps what turns did (`history.actions`) also gets the
    // commands and edits of its Claude Code transcripts; each call once.
    if let (Vendor::Claude, Placement::Project(root, _), false) =
        (vendor, &placement, options.dry_run)
    {
        use ax_memory::intel::actions;
        if actions::mode(root) != actions::Mode::Off {
            if let Ok(text) = std::fs::read_to_string(&session.path) {
                let _ = actions::record_claude_transcript(root, &text);
            }
        }
    }
    let default_session = format!("{}{}", vendor.session_prefix(), session.external_id);
    let (new, known) = match &placement {
        Placement::Project(root, source_dir) => {
            out.already_indexed += start;
            let opened;
            let pool = match target {
                Target::Fixed(pool) => Some(pool),
                Target::Stores => {
                    if options.dry_run
                        && crate::project_store::active_store_path(root)
                            .is_some_and(|p| !p.is_file())
                    {
                        // A dry run creates no store: every turn is new there.
                        None
                    } else {
                        opened = crate::project_store::open_project_pool(root)
                            .await
                            .map_err(|e| e.to_string())?;
                        Some(&opened)
                    }
                }
            };
            match pool {
                Some(pool) => {
                    let written = write_turns(
                        pool,
                        root,
                        source_dir.clone(),
                        vendor,
                        &default_session,
                        title.as_deref(),
                        fresh_turns,
                        options.dry_run,
                    )
                    .await?;
                    if !options.dry_run && hook_records_subagents(vendor) {
                        out.agent_turns_marked +=
                            mark_agent_turns(pool, root, vendor, &default_session, &turns).await;
                    }
                    written
                }
                None => (fresh_turns.len(), 0),
            }
        }
        Placement::Unassigned => {
            out.unassigned_sessions += 1;
            let home = match target {
                Target::Fixed(pool) => pool.clone(),
                Target::Stores => crate::store::open_pool().await.map_err(|e| e.to_string())?,
            };
            park(
                &home,
                vendor,
                &default_session,
                title.as_deref(),
                cwd.as_deref(),
                &turns,
                options.dry_run,
            )
            .await?
        }
    };
    out.already_indexed += known;
    out.new_turns += new;
    if to_default && new > 0 {
        out.default_project_sessions += 1;
    }
    let preview = (new > 0).then(|| SessionPreview {
        vendor: vendor.name().to_string(),
        session_id: default_session.clone(),
        title: title
            .clone()
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| crate::session_registry::summary_line(&turns[0].prompt)),
        project: match &placement {
            Placement::Project(root, _) => Some(root.display().to_string()),
            Placement::Unassigned => None,
        },
        new_turns: new,
        first_ms: turns.first().map_or(0, |t| t.at_ms),
        last_ms: turns.last().map_or(0, |t| t.end_ms.max(t.at_ms)),
    });
    if new > 0 {
        if start == 0 && known == 0 {
            out.new_sessions += 1;
        } else {
            out.updated_sessions += 1;
        }
    }
    if !options.dry_run {
        let last = turns.last().expect("turns is not empty");
        ledger::put(
            ledger_pool,
            &ledger::Row {
                source: vendor.name().into(),
                external_session_id: session.external_id.clone(),
                source_path: session.path.display().to_string(),
                project_id,
                last_turn_key: Some(last.turn_key.clone()),
                last_turn_at_ms: Some(last.at_ms),
                turn_count: turns.len() as i64,
                content_hash: Some(turns_hash(&turns)),
                file_mtime: (!held_back).then_some(session.mtime_ms),
                file_size: (!held_back).then_some(session.size),
                imported_at_ms: now_ms(),
            },
        )
        .await?;
    }
    Ok(preview)
}

/// A transcript can log one request more than once (Cursor writes it again
/// when a run continues): a request with the same words as an earlier one of the
/// same session, close in time, is that earlier turn. Its answer joins it.
pub(crate) fn same_turns_once(turns: Vec<ChatTurn>) -> Vec<ChatTurn> {
    let mut out: Vec<ChatTurn> = Vec::with_capacity(turns.len());
    let mut summaries: Vec<String> = Vec::with_capacity(turns.len());
    for turn in turns {
        let summary = crate::session_registry::summary_line(&turn.prompt);
        let earlier = out.iter().zip(&summaries).rposition(|(t, s)| {
            *s == summary
                && t.session == turn.session
                && (t.at_ms - turn.at_ms).abs() < SAME_TURN_MS
        });
        match earlier {
            Some(at) => {
                let kept = &mut out[at];
                if !turn.answer.trim().is_empty() && !kept.answer.contains(turn.answer.trim()) {
                    if !kept.answer.is_empty() {
                        kept.answer.push_str("\n\n");
                    }
                    kept.answer.push_str(turn.answer.trim());
                }
                kept.end_ms = kept.end_ms.max(turn.end_ms);
            }
            None => {
                summaries.push(summary);
                out.push(turn);
            }
        }
    }
    out
}

fn turn_id(vendor: Vendor, key: &str) -> String {
    if vendor == Vendor::Claude {
        key.to_string()
    } else {
        format!("{}{key}", vendor.session_prefix())
    }
}

/// The session a chat's turns go into. A hook may have registered the chat
/// first under its own id: ax's Copilot hook as the raw `<id>`, a hand-made one
/// as `copilot-<id>` with `external_chat_id = <id>`;
/// its turns then join that session instead of a second `<prefix><id>` one.
/// The oldest session of the chat wins, so the choice never flips between runs.
async fn session_for_chat(
    pool: &SqlitePool,
    project: &str,
    vendor: Vendor,
    session: &str,
) -> String {
    if vendor == Vendor::Claude {
        return session.to_string();
    }
    let chat = session
        .strip_prefix(vendor.session_prefix())
        .unwrap_or(session);
    sqlx::query_scalar::<_, String>(
        "SELECT session_id FROM ax_session
         WHERE project_id = ?1 AND (session_id IN (?2, ?3) OR external_chat_id = ?3)
         ORDER BY created_at_ms ASC, session_id ASC LIMIT 1",
    )
    .bind(project)
    .bind(session)
    .bind(chat)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
    .unwrap_or_else(|| session.to_string())
}

async fn turn_is_known(
    pool: &SqlitePool,
    project: &str,
    session: &str,
    turn_id: &str,
    turn: &ChatTurn,
) -> bool {
    let summary = crate::session_registry::summary_line(&turn.prompt);
    sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM ax_session_turn
         WHERE project_id = ?1 AND session_id = ?2
           AND (turn_id = ?3 OR (prompt_summary = ?4 AND ABS(started_at_ms - ?5) < ?6))",
    )
    .bind(project)
    .bind(session)
    .bind(turn_id)
    .bind(summary)
    .bind(turn.at_ms)
    .bind(SAME_TURN_MS)
    .fetch_one(pool)
    .await
    .unwrap_or(0)
        > 0
}

pub(crate) async fn append_text(
    pool: &SqlitePool,
    conversation: &str,
    kind: &str,
    text: &str,
    at_ms: i64,
) -> Result<(), String> {
    let text = crate::redact::redact_text(text);
    let mut rest = text.as_str();
    while !rest.is_empty() {
        let mut cut = rest.len().min(ENTRY_BYTES);
        while !rest.is_char_boundary(cut) {
            cut -= 1;
        }
        let (part, tail) = rest.split_at(cut);
        rest = tail;
        if !part.trim().is_empty() {
            crate::durable::append_entry_at(pool, conversation, kind, part, at_ms).await?;
        }
    }
    Ok(())
}

/// Write the turns that are not kept yet into `pool` as the project at `root`.
/// Returns (new, already kept). With `dry_run`, only counts.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn write_turns(
    pool: &SqlitePool,
    root: &Path,
    source_dir: Option<String>,
    vendor: Vendor,
    default_session: &str,
    title: Option<&str>,
    turns: &[ChatTurn],
    dry_run: bool,
) -> Result<(usize, usize), String> {
    let project = crate::context_cache::project_scope(root);
    let (mut new, mut known) = (0, 0);
    let mut registered: Vec<String> = Vec::new();
    let mut resolved: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for turn in turns {
        let named = turn.session.as_deref().unwrap_or(default_session);
        if !resolved.contains_key(named) {
            let target = session_for_chat(pool, &project, vendor, named).await;
            resolved.insert(named.to_string(), target);
        }
        let session = resolved[named].as_str();
        // A session deleted on purpose is not imported again; its turns count as kept.
        if crate::session_registry::is_deleted_with(pool, &project, session).await? {
            known += 1;
            continue;
        }
        let chat = (vendor != Vendor::Claude).then(|| {
            named
                .strip_prefix(vendor.session_prefix())
                .unwrap_or(named)
                .to_string()
        });
        let id = turn_id(vendor, &turn.turn_key);
        if turn_is_known(pool, &project, session, &id, turn).await {
            known += 1;
            continue;
        }
        new += 1;
        if dry_run {
            continue;
        }
        if !registered.iter().any(|s| s == session) {
            registered.push(session.to_string());
            // Always registered, so the chat id is kept: the next run (and a hook
            // that starts later) finds this session by it.
            register_session_with(
                pool,
                &project,
                RegisterSession {
                    session_id: session.to_string(),
                    source: vendor.source(),
                    agent: Some(vendor.agent().into()),
                    title: title
                        .map(str::trim)
                        .filter(|t| !t.is_empty())
                        .map(str::to_string),
                    external_chat_id: chat.clone(),
                    at_ms: Some(turn.at_ms),
                    origin: Some("recovered".into()),
                    ..RegisterSession::default()
                },
            )
            .await?;
        }
        record_turn_start_with(
            pool,
            &project,
            TurnStart {
                session_id: session.to_string(),
                turn_id: id.clone(),
                prompt: turn.prompt.clone(),
                agent: Some(vendor.agent().into()),
                agent_turn_id: None,
                source: vendor.source(),
                started_at_ms: turn.at_ms,
                origin: Some("recovered".into()),
                source_dir: source_dir.clone(),
            },
        )
        .await?;
        record_turn_end_with(pool, &project, session, &id, "finished", None, turn.end_ms).await?;
        let conversation = crate::durable::project_conversation(pool, root, session).await?;
        append_text(pool, &conversation, "user", &turn.prompt, turn.at_ms).await?;
        if !turn.answer.trim().is_empty() {
            append_text(pool, &conversation, "assistant", &turn.answer, turn.end_ms).await?;
        }
        keep_imported_turn(root, vendor, session, &id, title, turn);
    }
    Ok((new, known))
}

/// Keeps an imported turn as a turn of the project (`.ax/intel/turns.jsonl`),
/// so a chat no hook saw counts for where work was left and for its feature.
/// Only a turn that has its answer: one still being answered is read again.
/// Its branch is the one the agent's own record names, never the one checked
/// out here now.
fn keep_imported_turn(
    root: &Path,
    vendor: Vendor,
    session: &str,
    turn_id: &str,
    title: Option<&str>,
    turn: &ChatTurn,
) {
    if turn.answer.trim().is_empty()
        || std::env::var("AX_INTEL_KEEP_IMPORTED").is_ok_and(|v| v == "0")
    {
        return;
    }
    let end = ax_memory::intel::TurnEnd {
        turn_id: turn_id.to_string(),
        session_id: session.to_string(),
        session_name: title.map(str::trim).unwrap_or_default().to_string(),
        request: spoken_prompt(&turn.prompt),
        outcome: turn.answer.clone(),
        source: vendor.source(),
        at_ms: turn.end_ms.max(turn.at_ms),
        speaker: crate::envelope::speaker(&turn.prompt),
        branch: turn.branch.clone().unwrap_or_default(),
        elsewhere: true,
        ..Default::default()
    };
    if end.request.trim().is_empty() {
        return;
    }
    if let Err(error) = ax_memory::intel::record_turn(root, end) {
        tracing::debug!("imported turn not kept for project intelligence: {error}");
    }
}

/// Vendors whose prompt hook also fires for the agent's own subagent prompts
/// (Copilot's `userPromptSubmitted`), so the hook records them as requests.
fn hook_records_subagents(vendor: Vendor) -> bool {
    matches!(vendor, Vendor::CopilotCli | Vendor::VscodeCopilot)
}

/// Whether a hook turn's summary is one of the transcript's requests: the
/// same line, or one is the start of the other (a hook may keep a shorter or
/// longer form of the same message), close in time.
fn hook_turn_in_transcript(summary: &str, at_ms: i64, transcript: &[(String, i64)]) -> bool {
    let summary = summary.trim();
    if summary.is_empty() {
        return true;
    }
    transcript.iter().any(|(line, t)| {
        if (at_ms - t).abs() >= SAME_TURN_MS {
            return false;
        }
        let line = line.trim();
        line == summary
            || (summary.chars().count() >= 20 && line.starts_with(summary))
            || (line.chars().count() >= 20 && summary.starts_with(line))
    })
}

/// Mark the hook turns of an imported chat that match no request of its
/// transcript as `origin = agent`: prompts the agent sent to its subagents,
/// not the person's. Only turns inside the transcript's time span are
/// judged; imported and already marked turns are left alone, and nothing is
/// deleted. Returns how many were marked.
pub(crate) async fn mark_agent_turns(
    pool: &SqlitePool,
    root: &Path,
    vendor: Vendor,
    default_session: &str,
    turns: &[ChatTurn],
) -> usize {
    let (Some(first), Some(last)) = (turns.first(), turns.last()) else {
        return 0;
    };
    let project = crate::context_cache::project_scope(root);
    let transcript: Vec<(String, i64)> = turns
        .iter()
        .map(|t| (crate::session_registry::summary_line(&t.prompt), t.at_ms))
        .collect();
    let mut sessions: Vec<String> = Vec::new();
    for named in turns
        .iter()
        .map(|t| t.session.as_deref().unwrap_or(default_session))
    {
        let target = session_for_chat(pool, &project, vendor, named).await;
        if !sessions.contains(&target) {
            sessions.push(target);
        }
    }
    let (lo, hi) = (
        first.at_ms - SAME_TURN_MS,
        last.end_ms.max(last.at_ms) + SAME_TURN_MS,
    );
    let mut marked = 0;
    for session in &sessions {
        let rows: Vec<(String, String, i64)> = sqlx::query_as(
            "SELECT turn_id, prompt_summary, started_at_ms FROM ax_session_turn
             WHERE project_id = ?1 AND session_id = ?2
               AND source NOT LIKE 'import:%' AND origin NOT IN ('recovered', 'agent')
               AND started_at_ms BETWEEN ?3 AND ?4",
        )
        .bind(&project)
        .bind(session)
        .bind(lo)
        .bind(hi)
        .fetch_all(pool)
        .await
        .unwrap_or_default();
        for (turn_id, summary, at_ms) in rows {
            if hook_turn_in_transcript(&summary, at_ms, &transcript) {
                continue;
            }
            let done = sqlx::query(
                "UPDATE ax_session_turn SET origin = 'agent'
                 WHERE project_id = ?1 AND session_id = ?2 AND turn_id = ?3",
            )
            .bind(&project)
            .bind(session)
            .bind(&turn_id)
            .execute(pool)
            .await;
            if done.is_ok_and(|d| d.rows_affected() == 1) {
                marked += 1;
            }
        }
    }
    marked
}

/// Keep a chat that names no project in the unassigned list (the list the
/// claude.ai import uses), until someone assigns it. Returns (new, known) turns.
async fn park(
    home: &SqlitePool,
    vendor: Vendor,
    session_id: &str,
    title: Option<&str>,
    cwd: Option<&str>,
    turns: &[ChatTurn],
    dry_run: bool,
) -> Result<(usize, usize), String> {
    let stored: Option<i64> =
        sqlx::query_scalar("SELECT turns FROM ax_import_unassigned WHERE conversation_uuid = ?")
            .bind(session_id)
            .fetch_optional(home)
            .await
            .map_err(|e| e.to_string())?;
    let known = (stored.unwrap_or(0).max(0) as usize).min(turns.len());
    let new = turns.len() - known;
    if dry_run || new == 0 {
        return Ok((new, known));
    }
    let created = turns.first().map_or(0, |t| t.at_ms);
    let title = title
        .map(str::to_string)
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| crate::session_registry::summary_line(&turns[0].prompt));
    let body = serde_json::json!({
        "uuid": session_id,
        "name": title,
        "created_ms": created,
        "vendor": vendor.name(),
        "cwd": cwd,
        "turns": turns.iter().map(|t| serde_json::json!({
            "id": turn_id(vendor, &t.turn_key),
            "session": t.session,
            "at_ms": t.at_ms,
            "end_ms": t.end_ms,
            "prompt": crate::redact::redact_text(&t.prompt),
            "answer": crate::redact::redact_text(&t.answer),
        })).collect::<Vec<_>>(),
    });
    sqlx::query(
        "INSERT INTO ax_import_unassigned (conversation_uuid, source, title, created_at_ms, turns, body_json, imported_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(conversation_uuid) DO UPDATE SET title = excluded.title, turns = excluded.turns, body_json = excluded.body_json",
    )
    .bind(session_id)
    .bind(vendor.source())
    .bind(&title)
    .bind(created)
    .bind(turns.len() as i64)
    .bind(body.to_string())
    .bind(now_ms())
    .execute(home)
    .await
    .map_err(|e| e.to_string())?;
    Ok((new, known))
}

/// Write a parked chat (an `import:<vendor>` row of the unassigned list) into
/// the project at `root`. Returns the turns written.
pub(crate) async fn write_parked(
    pool: &SqlitePool,
    root: &Path,
    body: &Value,
) -> Result<usize, String> {
    let vendor = body
        .get("vendor")
        .and_then(Value::as_str)
        .and_then(Vendor::parse)
        .ok_or("the stored chat names no vendor")?;
    let session = body
        .get("uuid")
        .and_then(Value::as_str)
        .ok_or("the stored chat has no id")?;
    let title = body.get("name").and_then(Value::as_str);
    let prefix = vendor.session_prefix();
    let turns: Vec<ChatTurn> = body
        .get("turns")
        .and_then(Value::as_array)
        .map(|turns| {
            turns
                .iter()
                .filter_map(|t| {
                    let id = t.get("id")?.as_str()?;
                    Some(ChatTurn {
                        turn_key: id.strip_prefix(prefix).unwrap_or(id).to_string(),
                        session: t.get("session").and_then(Value::as_str).map(str::to_string),
                        at_ms: t.get("at_ms")?.as_i64()?,
                        end_ms: t.get("end_ms")?.as_i64()?,
                        prompt: t.get("prompt")?.as_str()?.to_string(),
                        answer: t.get("answer")?.as_str().unwrap_or("").to_string(),
                        branch: None,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let source_dir = body.get("cwd").and_then(Value::as_str).map(str::to_string);
    let (new, _) = write_turns(
        pool, root, source_dir, vendor, session, title, &turns, false,
    )
    .await?;
    Ok(new)
}

// ---------------------------------------------------------------- automatic runs

/// Import every vendor's new chats, at most every five minutes over all ax
/// processes. History reads call it, so chats no hook saw are found too.
/// `None` when it did not run. A first run is a full backfill; `deadline` makes
/// a long one stop early, and the ledger continues it the next time.
pub async fn import_new_chats(
    place_of: PlaceOf<'_>,
    deadline: Option<Instant>,
) -> Option<ChatImportReport> {
    let home = SourceHome::detect()?;
    let pool = crate::store::open_pool().await.ok()?;
    let now = now_ms();
    if !ledger::claim_auto_run(&pool, now, AUTO_EVERY_MS).await {
        return None;
    }
    let options = ImportOptions {
        vendors: Vendor::supported_all(),
        deadline,
        default_project: default_project::configured(),
        ..ImportOptions::default()
    };
    let report = import_chats(&home, &options, place_of).await.ok()?;
    if !report.complete {
        // Let the next read go on with the backfill instead of waiting five minutes.
        ledger::release_auto_run(&pool).await;
    }
    Some(report)
}

// The fixtures use the macOS and Linux folder layouts of the vendors (Cursor's
// project folder names are Unix paths with `-`); Windows layouts are not covered yet.
#[cfg(all(test, unix))]
mod tests;

#[cfg(test)]
mod tests_agents;

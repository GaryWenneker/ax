//! The chat a command-line call belongs to.
//!
//! Over MCP the server knows the chat of every call (the connection's chat or
//! the `session` argument) and registers it, logs the call under it and indexes
//! the reply as a session event. A CLI call is a fresh process each time, so it
//! needs the same answer from somewhere else. [`resolve`] gives it, in order:
//!
//! 1. the `--session` the command was given;
//! 2. `AX_SESSION` from the environment;
//! 3. the chat of the turn a hook opened (`.ax/turns/current.json`);
//! 4. the project's current CLI session (`.ax/cli-session.json`) while it was
//!    used within the idle window (`AX_CLI_SESSION_IDLE_MINUTES`, default 240);
//! 5. a new session id.
//!
//! `ax preflight` adds one step after this: when the chat came from the hook's
//! open turn (3) and the preflight's prompt is not that turn's prompt, the
//! caller is another agent in the chat (a subagent started by the agent the
//! user talks to). It gets a new chat linked to the parent
//! ([`fork_for_other_caller`]), never the parent's chat.
//!
//! The chosen id is registered in the session registry (source `cli`), stored
//! as the project's current CLI session, and kept for the rest of the process,
//! so the call log, the verbose log, activity and session events of this
//! command all carry it. A turn begun with `ax turn begin` is remembered beside
//! it until `ax turn finish` / `fail`, so commands in between are correlated
//! with that turn too.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Default idle window after which the current CLI session is not reused.
pub const CLI_SESSION_IDLE_MINUTES: i64 = 240;

static PROCESS: Mutex<Option<CliBinding>> = Mutex::new(None);

/// The session (and open CLI turn) a command runs under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliBinding {
    pub session_id: String,
    pub turn_id: Option<String>,
    /// Where the id came from: `flag`, `env`, `hook-turn`, `current`, `new`.
    pub origin: &'static str,
    /// True when this call registered the session for the first time.
    pub created: bool,
    /// A turn left open in the session this one replaced because it idled out
    /// or was ended: `(session, turn)`. The caller finishes it so its memory is written.
    pub previous_open_turn: Option<(String, String)>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct CurrentFile {
    session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    turn_id: Option<String>,
    /// True when `turn_id` was opened by ax itself (preflight or a tool call)
    /// and not by `ax turn begin`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    turn_auto: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    agent: Option<String>,
    updated_at_ms: i64,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn current_path(root: &Path) -> PathBuf {
    root.join(".ax").join("cli-session.json")
}

fn idle_window_ms() -> i64 {
    std::env::var("AX_CLI_SESSION_IDLE_MINUTES")
        .ok()
        .and_then(|v| v.trim().parse::<i64>().ok())
        .filter(|m| *m > 0)
        .unwrap_or(CLI_SESSION_IDLE_MINUTES)
        .saturating_mul(60_000)
}

fn usable(raw: Option<&str>) -> Option<String> {
    raw.and_then(crate::reuse_cache::usable_session)
}

fn read_current(root: &Path) -> Option<CurrentFile> {
    let raw = std::fs::read(current_path(root)).ok()?;
    let file: CurrentFile = serde_json::from_slice(&raw).ok()?;
    usable(Some(&file.session_id))?;
    Some(file)
}

fn write_current(root: &Path, change: impl FnOnce(Option<CurrentFile>) -> Option<CurrentFile>) {
    // Only an initialized project keeps a current CLI session.
    if !root.join(".ax").is_dir() {
        return;
    }
    let path = current_path(root);
    let _ = ax_utils::update_locked(&path, |raw| {
        let current = raw.and_then(|b| serde_json::from_slice::<CurrentFile>(&b).ok());
        match change(current) {
            Some(next) => serde_json::to_vec_pretty(&next)
                .map(Some)
                .map_err(|e| std::io::Error::other(e.to_string())),
            None => Ok(Some(b"{}".to_vec())),
        }
    });
}

/// A new session id, in the same shape the MCP server mints.
pub fn mint_cli_session_id() -> String {
    use sha2::{Digest, Sha256};
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut h = Sha256::new();
    h.update(format!("{nanos}\n{}\n{seq}", std::process::id()).as_bytes());
    format!("axs_{}", &hex::encode(h.finalize())[..16])
}

/// The coding agent running this command, when it says so: `AX_AGENT`, or a
/// variable the agent sets for its child processes.
pub fn detect_cli_agent() -> Option<String> {
    let set = |name: &str| {
        std::env::var(name)
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    if let Some(agent) = set("AX_AGENT") {
        return Some(agent);
    }
    let known = [
        ("CLAUDECODE", "claude"),
        ("CLAUDE_CODE_ENTRYPOINT", "claude"),
        ("CURSOR_AGENT", "cursor"),
        ("CURSOR_TRACE_ID", "cursor"),
        ("CODEX_SANDBOX", "codex"),
        ("CODEX_HOME", "codex"),
        ("GEMINI_CLI", "gemini"),
        ("CLINE_ACTIVE", "cline"),
    ];
    known
        .iter()
        .find(|(var, _)| set(var).is_some())
        .map(|(_, agent)| (*agent).to_string())
}

/// The binding of this process, once [`resolve`] (or [`bind`]) ran.
pub fn process_binding() -> Option<CliBinding> {
    PROCESS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The session id of this process, once bound.
pub fn process_session() -> Option<String> {
    process_binding().map(|b| b.session_id)
}

fn set_process(binding: CliBinding) {
    *PROCESS.lock().unwrap_or_else(|e| e.into_inner()) = Some(binding);
}

/// The session and turn a log line belongs to when this process is a CLI
/// command bound to a session. Other processes (the MCP server) are never
/// bound, so their lines keep their own correlation.
pub(crate) fn log_correlation() -> Option<(String, Option<String>)> {
    process_binding().map(|b| (b.session_id, b.turn_id))
}

fn hook_turn_session(root: &Path) -> Option<String> {
    crate::mcp_verbose_log::open_turn_session(root)
}

/// Whether `session_id` is a session of this project: registered, or left in
/// older records (notes, activity, CLI turns). An id nobody issued is not.
pub async fn known_session(root: &Path, session_id: &str) -> bool {
    if matches!(
        crate::session_registry::get_session(root, session_id).await,
        Ok(Some(_))
    ) {
        return true;
    }
    if matches!(
        crate::working_context::project_working_context(root, session_id).await,
        Ok(Some(_))
    ) {
        return true;
    }
    if crate::activity::session_cli_turns(root, session_id)
        .await
        .is_ok_and(|turns| !turns.is_empty())
    {
        return true;
    }
    crate::context_cache::project_session_activity(root, 5_000)
        .await
        .is_ok_and(|rows| rows.iter().any(|a| a.session_id == session_id))
}

/// Refuse a `--session` that names a session this project does not hold, so a
/// mistyped id is reported instead of becoming a session. `None` (no flag) and
/// ids that are not usable at all are left to the caller.
pub async fn require_known(root: &Path, explicit: Option<&str>) -> Result<(), String> {
    let Some(id) = usable(explicit) else {
        return Ok(());
    };
    if known_session(root, &id).await {
        return Ok(());
    }
    Err(format!(
        "session not found in this project: {id}. Start one with `ax session start`, or leave --session out to use the current session."
    ))
}

/// Pick, register and remember the session this command runs under.
/// `explicit` is the command's `--session`. Never fails the command: a
/// registry error is logged and the id is still used.
pub async fn resolve(root: &Path, explicit: Option<&str>) -> CliBinding {
    match resolve_with(root, explicit, true).await {
        Some(binding) => binding,
        None => unreachable!("resolve_with mints when asked to"),
    }
}

/// [`resolve`] for maintenance commands (`ax index`, `ax sync`, `ax status`):
/// they join the session an agent is working in, but never start a new one.
pub async fn resolve_existing(root: &Path, explicit: Option<&str>) -> Option<CliBinding> {
    resolve_with(root, explicit, false).await
}

async fn resolve_with(root: &Path, explicit: Option<&str>, mint: bool) -> Option<CliBinding> {
    if let Some(existing) = process_binding() {
        match usable(explicit) {
            Some(id) if id != existing.session_id => {}
            _ => return Some(existing),
        }
    }
    let now = now_ms();
    let current = read_current(root);
    let fresh = current
        .as_ref()
        .filter(|f| now - f.updated_at_ms <= idle_window_ms());
    let env = std::env::var("AX_SESSION").ok();
    let (session_id, origin) = if let Some(id) = usable(explicit) {
        (id, "flag")
    } else if let Some(id) = usable(env.as_deref()) {
        (id, "env")
    } else if let Some(id) = hook_turn_session(root) {
        (id, "hook-turn")
    } else if let Some(file) = fresh {
        (file.session_id.clone(), "current")
    } else if mint {
        (mint_cli_session_id(), "new")
    } else {
        return None;
    };
    // A new session replaces the current one: its open turn would never be closed.
    let previous_open_turn = match (origin, current.as_ref()) {
        ("new", Some(file)) if file.session_id != session_id => file
            .turn_id
            .clone()
            .map(|turn| (file.session_id.clone(), turn)),
        _ => None,
    };
    // The open CLI turn only belongs to this binding when it is the same chat.
    let turn_id = current
        .as_ref()
        .filter(|f| f.session_id == session_id)
        .and_then(|f| f.turn_id.clone());
    let agent = detect_cli_agent();
    let created = !matches!(
        crate::session_registry::get_session(root, &session_id).await,
        Ok(Some(_))
    );
    let register = crate::session_registry::RegisterSession {
        session_id: session_id.clone(),
        source: "cli".into(),
        agent: agent.clone(),
        ..Default::default()
    };
    if let Err(error) = crate::session_registry::register_session(root, register).await {
        let hint = if error.contains("was deleted") {
            ""
        } else {
            "; run ax sessions repair"
        };
        crate::log_cli(
            Some(root),
            format!("session registry: {session_id} not registered ({error}){hint}"),
        );
    }
    {
        let session_id = session_id.clone();
        let turn_id = turn_id.clone();
        write_current(root, move |_| {
            Some(CurrentFile {
                session_id,
                turn_id,
                turn_auto: false,
                agent,
                updated_at_ms: now,
            })
        });
    }
    let binding = CliBinding {
        session_id,
        turn_id,
        origin,
        created,
        previous_open_turn,
    };
    set_process(binding.clone());
    Some(binding)
}

/// The prompt of the turn the IDE hook opened in `session_id`
/// (`.ax/turns/<hash>.json`, written by `ax turn-hook start`).
pub fn hook_turn_prompt(root: &Path, session_id: &str) -> Option<String> {
    let name = &blake3::hash(session_id.as_bytes()).to_hex()[..16];
    let path = root.join(".ax").join("turns").join(format!("{name}.json"));
    let raw = std::fs::read(path).ok()?;
    let value: serde_json::Value = serde_json::from_slice(&raw).ok()?;
    value
        .get("prompt")
        .and_then(|p| p.as_str())
        .map(str::to_string)
}

fn prompt_words(text: &str) -> std::collections::BTreeSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .map(str::to_lowercase)
        .collect()
}

/// Whether `prompt` is (most of) the prompt the hook recorded for the open
/// turn: the agent that got the user's message is calling preflight itself.
pub fn same_caller_prompt(hook_prompt: &str, prompt: &str) -> bool {
    let theirs = prompt_words(prompt);
    if theirs.is_empty() {
        return true;
    }
    let hook = prompt_words(hook_prompt);
    if hook.is_empty() {
        return true;
    }
    let shared = theirs.iter().filter(|w| hook.contains(*w)).count();
    shared * 10 >= theirs.len() * 6
}

/// A CLI preflight that joined the chat of the hook's open turn without
/// naming it (`--session` / `AX_SESSION`), with a prompt that is not that
/// turn's prompt, comes from another agent working in the chat: a subagent.
/// It gets a chat of its own, linked to the parent (`parent_session_id`), so
/// it never inherits what the parent received. The project's current CLI
/// session stays the parent's. Pass the printed `--session` to stay in the
/// new chat.
pub async fn fork_for_other_caller(
    root: &Path,
    binding: &CliBinding,
    explicit: Option<&str>,
    prompt: &str,
) -> Option<CliBinding> {
    if binding.origin != "hook-turn" || usable(explicit).is_some() || prompt.trim().is_empty() {
        return None;
    }
    let hook_prompt = hook_turn_prompt(root, &binding.session_id)?;
    if same_caller_prompt(&hook_prompt, prompt) {
        return None;
    }
    let session_id = mint_cli_session_id();
    let register = crate::session_registry::RegisterSession {
        session_id: session_id.clone(),
        source: "cli".into(),
        agent: detect_cli_agent(),
        parent_session_id: Some(binding.session_id.clone()),
        ..Default::default()
    };
    if let Err(error) = crate::session_registry::register_session(root, register).await {
        crate::log_cli(
            Some(root),
            format!("session registry: subagent chat {session_id} not registered ({error})"),
        );
    }
    let forked = CliBinding {
        session_id,
        turn_id: None,
        origin: "subagent",
        created: true,
        previous_open_turn: None,
    };
    set_process(forked.clone());
    Some(forked)
}

/// Make `session_id` the project's current CLI session (after `ax session
/// start`, for example) and this process's binding.
pub fn bind(root: &Path, session_id: &str, origin: &'static str) {
    let Some(id) = usable(Some(session_id)) else {
        return;
    };
    let now = now_ms();
    let agent = detect_cli_agent();
    let id_for_file = id.clone();
    let mut kept_turn = None;
    write_current(root, |current| {
        let kept = current.filter(|c| c.session_id == id_for_file);
        let turn_auto = kept.as_ref().is_some_and(|c| c.turn_auto);
        kept_turn = kept.and_then(|c| c.turn_id);
        Some(CurrentFile {
            session_id: id_for_file,
            turn_id: kept_turn.clone(),
            turn_auto: turn_auto && kept_turn.is_some(),
            agent,
            updated_at_ms: now,
        })
    });
    set_process(CliBinding {
        session_id: id,
        turn_id: kept_turn,
        origin,
        created: false,
        previous_open_turn: None,
    });
}

/// Remember the CLI turn that is open in `session_id` (or none).
pub fn set_open_turn(root: &Path, session_id: &str, turn_id: Option<&str>) {
    set_open_turn_by(root, session_id, turn_id, false);
}

/// [`set_open_turn`], saying whether ax opened the turn itself (`auto`) or
/// `ax turn begin` did.
pub fn set_open_turn_by(root: &Path, session_id: &str, turn_id: Option<&str>, auto: bool) {
    let Some(id) = usable(Some(session_id)) else {
        return;
    };
    let now = now_ms();
    let turn = turn_id.map(str::to_owned);
    let turn_for_file = turn.clone();
    let agent = detect_cli_agent();
    write_current(root, move |current| {
        let agent = current.as_ref().and_then(|c| c.agent.clone()).or(agent);
        Some(CurrentFile {
            session_id: id,
            turn_auto: auto && turn_for_file.is_some(),
            turn_id: turn_for_file,
            agent,
            updated_at_ms: now,
        })
    });
    let mut slot = PROCESS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(binding) = slot.as_mut() {
        if binding.session_id == session_id {
            binding.turn_id = turn;
        }
    }
}

/// The open CLI turn of `session_id`, if one was begun and not finished.
pub fn open_cli_turn(root: &Path, session_id: &str) -> Option<String> {
    read_current(root)
        .filter(|f| f.session_id == session_id)
        .and_then(|f| f.turn_id)
}

/// Whether the open turn of `session_id` was opened by ax itself and not by
/// `ax turn begin`.
pub fn open_turn_is_auto(root: &Path, session_id: &str) -> bool {
    read_current(root).is_some_and(|f| f.session_id == session_id && f.turn_auto)
}

/// Forget the project's current CLI session when it is `session_id` (after
/// `ax session end`), so the next command starts a new one.
pub fn forget(root: &Path, session_id: &str) {
    if read_current(root).is_some_and(|f| f.session_id == session_id) {
        let _ = std::fs::remove_file(current_path(root));
    }
    let mut slot = PROCESS.lock().unwrap_or_else(|e| e.into_inner());
    if slot.as_ref().is_some_and(|b| b.session_id == session_id) {
        *slot = None;
    }
}

#[cfg(test)]
pub(crate) fn reset_process_for_tests() {
    *PROCESS.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::UsageDbEnv;

    #[test]
    fn the_hook_turn_prompt_decides_who_is_calling() {
        let user = "admin polish: budgets page and all AX Admin pages professional layout";
        assert!(same_caller_prompt(
            user,
            "admin polish: budgets page and all AX Admin pages professional layout"
        ));
        assert!(same_caller_prompt(user, "polish the budgets page layout"));
        assert!(!same_caller_prompt(
            user,
            "find where the budget banner is rendered in preflight"
        ));
        assert!(same_caller_prompt("", "anything"));
    }

    #[tokio::test]
    async fn a_turn_marker_left_days_ago_names_no_chat() {
        let (_env, dir) = setup().await;
        let root = dir.path();
        std::fs::create_dir_all(root.join(".ax/turns")).unwrap();
        let marker = root.join(".ax/turns/current.json");
        std::fs::write(
            &marker,
            serde_json::json!({ "session_id": "old-chat", "turn_id": "9" }).to_string(),
        )
        .unwrap();
        let days_ago = std::time::SystemTime::now()
            - crate::mcp_verbose_log::OPEN_TURN_MAX_AGE
            - std::time::Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(&marker)
            .unwrap()
            .set_modified(days_ago)
            .unwrap();
        let binding = resolve_with(root, None, true).await.unwrap();
        assert_ne!(binding.session_id, "old-chat");
        assert_ne!(binding.origin, "hook-turn");
    }

    #[tokio::test]
    async fn a_subagent_preflight_in_the_hook_turn_gets_its_own_chat() {
        let (_env, dir) = setup().await;
        let root = dir.path();
        let parent = "parent-chat-1";
        std::fs::create_dir_all(root.join(".ax/turns")).unwrap();
        std::fs::write(
            root.join(".ax/turns/current.json"),
            serde_json::json!({ "session_id": parent, "turn_id": "3" }).to_string(),
        )
        .unwrap();
        let name = &blake3::hash(parent.as_bytes()).to_hex()[..16];
        std::fs::write(
            root.join(format!(".ax/turns/{name}.json")),
            serde_json::json!({ "turn": "3", "prompt": "fix the admin budgets page layout" })
                .to_string(),
        )
        .unwrap();
        let binding = resolve(root, None).await;
        assert_eq!(binding.origin, "hook-turn");
        assert_eq!(binding.session_id, parent);
        // The parent's own prompt: same chat.
        assert!(
            fork_for_other_caller(root, &binding, None, "fix the admin budgets page layout")
                .await
                .is_none()
        );
        // An explicit --session is never forked.
        assert!(
            fork_for_other_caller(root, &binding, Some(parent), "search the call log code")
                .await
                .is_none()
        );
        // A subagent's own prompt: a new chat, linked to the parent.
        let forked = fork_for_other_caller(root, &binding, None, "search the call log code")
            .await
            .expect("forked");
        assert_ne!(forked.session_id, parent);
        assert_eq!(forked.origin, "subagent");
        let row = crate::session_registry::get_session(root, &forked.session_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row.parent_session_id.as_deref(), Some(parent));
        // The project's current CLI session is still the parent's.
        assert_ne!(
            read_current(root).map(|c| c.session_id).as_deref(),
            Some(forked.session_id.as_str())
        );
    }

    /// A project folder with `.ax/`, a fresh usage database and no inherited binding.
    async fn setup() -> (UsageDbEnv, tempfile::TempDir) {
        let env = UsageDbEnv::new().await;
        std::env::remove_var("AX_SESSION");
        reset_process_for_tests();
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        (env, dir)
    }

    #[tokio::test]
    async fn a_call_without_session_starts_registers_and_reuses_one() {
        let (_env, dir) = setup().await;
        let first = resolve(dir.path(), None).await;
        assert_eq!(first.origin, "new");
        assert!(first.created);
        assert!(first.session_id.starts_with("axs_"));
        let row = crate::session_registry::get_session(dir.path(), &first.session_id)
            .await
            .unwrap()
            .expect("registered");
        assert_eq!(row.source, "cli");

        // The next CLI process (no binding yet) lands in the same session.
        reset_process_for_tests();
        let second = resolve(dir.path(), None).await;
        assert_eq!(second.session_id, first.session_id);
        assert_eq!(second.origin, "current");
        assert!(!second.created);
        assert_eq!(
            process_session().as_deref(),
            Some(first.session_id.as_str())
        );
        reset_process_for_tests();
    }

    #[tokio::test]
    async fn an_explicit_session_wins_and_becomes_current() {
        let (_env, dir) = setup().await;
        resolve(dir.path(), None).await;
        reset_process_for_tests();
        let named = resolve(dir.path(), Some("agent-chat-1")).await;
        assert_eq!(named.session_id, "agent-chat-1");
        assert_eq!(named.origin, "flag");
        reset_process_for_tests();
        assert_eq!(resolve(dir.path(), None).await.session_id, "agent-chat-1");
        reset_process_for_tests();
    }

    #[tokio::test]
    async fn maintenance_commands_never_start_a_session() {
        let (_env, dir) = setup().await;
        assert!(resolve_existing(dir.path(), None).await.is_none());
        assert!(!current_path(dir.path()).exists());
        let started = resolve(dir.path(), None).await;
        reset_process_for_tests();
        let joined = resolve_existing(dir.path(), None).await.expect("joins");
        assert_eq!(joined.session_id, started.session_id);
        reset_process_for_tests();
    }

    #[tokio::test]
    async fn an_idle_current_session_is_not_reused() {
        let (_env, dir) = setup().await;
        let old = resolve(dir.path(), None).await;
        reset_process_for_tests();
        write_current(dir.path(), |c| {
            let mut c = c.unwrap();
            c.updated_at_ms -= idle_window_ms() + 1;
            Some(c)
        });
        let next = resolve(dir.path(), None).await;
        assert_ne!(next.session_id, old.session_id);
        assert_eq!(next.origin, "new");
        reset_process_for_tests();
    }

    #[tokio::test]
    async fn a_new_session_reports_the_turn_the_idle_one_left_open() {
        let (_env, dir) = setup().await;
        let old = resolve(dir.path(), None).await;
        set_open_turn(dir.path(), &old.session_id, Some("trn_left"));
        reset_process_for_tests();
        write_current(dir.path(), |c| {
            let mut c = c.unwrap();
            c.updated_at_ms -= idle_window_ms() + 1;
            Some(c)
        });
        let next = resolve(dir.path(), None).await;
        assert_eq!(
            next.previous_open_turn,
            Some((old.session_id.clone(), "trn_left".into()))
        );
        assert_eq!(next.turn_id, None);
        reset_process_for_tests();
    }

    #[tokio::test]
    async fn the_open_turn_is_kept_until_finished_and_end_forgets_the_session() {
        let (_env, dir) = setup().await;
        let b = resolve(dir.path(), None).await;
        set_open_turn(dir.path(), &b.session_id, Some("trn_1"));
        assert_eq!(
            open_cli_turn(dir.path(), &b.session_id).as_deref(),
            Some("trn_1")
        );
        assert_eq!(process_binding().unwrap().turn_id.as_deref(), Some("trn_1"));
        assert_eq!(
            log_correlation(),
            Some((b.session_id.clone(), Some("trn_1".into())))
        );
        reset_process_for_tests();
        assert_eq!(
            resolve(dir.path(), None).await.turn_id.as_deref(),
            Some("trn_1")
        );
        set_open_turn(dir.path(), &b.session_id, None);
        assert_eq!(open_cli_turn(dir.path(), &b.session_id), None);
        forget(dir.path(), &b.session_id);
        assert!(process_binding().is_none());
        assert_ne!(resolve(dir.path(), None).await.session_id, b.session_id);
        reset_process_for_tests();
    }

    #[tokio::test]
    async fn a_cli_call_is_logged_with_its_session_and_indexed_as_a_session_event() {
        let (_env, dir) = setup().await;
        let b = resolve(dir.path(), None).await;
        crate::stash_cli_result(
            "ax_explore",
            &serde_json::json!({"text": "fn main() {}"}),
            "fn main() {} -- explore result",
        );
        crate::flush_cli_call("explore", Some(dir.path()), 5, true)
            .await
            .unwrap();
        let pool = crate::store::open_pool().await.unwrap();
        let (tool, transport, session): (String, String, Option<String>) = sqlx::query_as(
            "SELECT tool, transport, session_id FROM mcp_call_log ORDER BY id DESC LIMIT 1",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(tool, "ax_explore");
        assert_eq!(transport, "cli");
        assert_eq!(session.as_deref(), Some(b.session_id.as_str()));
        let events: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM mcp_session_index WHERE session_id = ? AND tool = 'ax_explore'",
        )
        .bind(&b.session_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(events, 1);
        reset_process_for_tests();
    }
}

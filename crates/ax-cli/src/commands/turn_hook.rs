//! Hidden `ax turn-hook start|end` — one local `turn` memory per agent turn that changed files
//! or made a commit (docs/specs/per-turn-memory.md).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ax_memory::TurnRecord;

use crate::commands::git_status;
use serde::{Deserialize, Serialize};

/// Which side of an agent turn the hook runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum TurnPhase {
    /// Before the prompt is handled: save the snapshot.
    Start,
    /// After the agent stopped: write the turn memory.
    End,
    /// After each assistant message (Cursor `afterAgentResponse`): keep the latest reply.
    Response,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HookInput {
    pub conversation: String,
    pub generation: Option<String>,
    pub prompt: String,
    pub root: Option<PathBuf>,
    /// Cursor `afterAgentResponse` `text`, or Claude `Stop` `last_assistant_message`.
    pub reply: Option<String>,
    /// `hook_event_name` when the IDE sends one.
    pub event: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Snapshot {
    turn: String,
    counter: u64,
    prompt: String,
    head: Option<String>,
    dirty: BTreeMap<String, String>,
    #[serde(default)]
    outcome: Option<String>,
    /// The folder git is read in when it is not the project root: the linked
    /// worktree or the plain folder the agent ran in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    work: Option<String>,
}

/// Where a hook turn is kept and where its work happens. Every chat is kept,
/// in the running ax's central store: in the nearest ax project (a linked
/// worktree counts as its main checkout), or under the folder itself when no
/// project holds it. `source_dir` names the folder when it is not the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    pub(crate) store: PathBuf,
    pub(crate) work: PathBuf,
    pub(crate) source_dir: Option<String>,
}

pub(crate) fn place_for(dir: &Path) -> Place {
    let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let store = super::find_project_root(&dir).unwrap_or_else(|| dir.clone());
    // git runs in the project root when the folder is inside it, so a project
    // in a subfolder of its repository keeps its old view; elsewhere in the folder.
    let work = if dir.starts_with(&store) {
        store.clone()
    } else {
        dir.clone()
    };
    let source_dir = (dir != store).then(|| dir.to_string_lossy().into_owned());
    Place {
        store,
        work,
        source_dir,
    }
}

impl Place {
    #[cfg(test)]
    pub(crate) fn at(root: &Path) -> Place {
        Place {
            store: root.to_path_buf(),
            work: root.to_path_buf(),
            source_dir: None,
        }
    }
}

/// A turn memory keeps this much of the request; the conversation keeps all of it.
const PROMPT_CHARS: usize = 4_000;
const OUTCOME_CHARS: usize = 20_000;
const TITLE_CHARS: usize = 80;
const MAX_COMMITS: &str = "50";
const MAX_FILES_IN_BODY: usize = 30;
const MAX_FILES: usize = 200;
/// Dirty files up to this size are hashed by content; larger ones are
/// fingerprinted by size and modification time so a turn never reads them.
const MAX_HASHED_BYTES: u64 = 32 * 1024 * 1024;

/// Hook entry point. Always returns `Ok` and prints nothing: memory capture never blocks a turn.
pub async fn run(phase: TurnPhase) -> Result<(), String> {
    use std::io::{IsTerminal, Read};
    if disabled_by_env(std::env::var("AX_NO_STOP_HOOK").ok().as_deref()) {
        return Ok(());
    }
    let mut stdin = std::io::stdin();
    let mut raw = String::new();
    if stdin.is_terminal() || stdin.read_to_string(&mut raw).is_err() {
        return Ok(());
    }
    let value = serde_json::from_str(&raw).unwrap_or(serde_json::Value::Null);
    match phase {
        TurnPhase::Start => {
            if let Some(chat) = chat_id(&value) {
                // A lost marker only means MCP calls fall back to the id preflight printed.
                let _ = ax_usage::write_active_cursor_session(&chat);
            }
            if parse_input(&value).is_none() && !raw.trim().is_empty() {
                hook_error(
                    input_dir(&value).as_deref(),
                    "turn start: the hook input names no chat (session_id, conversation_id or sessionId)",
                );
            }
            if let Some(input) = parse_input(&value) {
                let place = hook_place(&input);
                let (at, hook) = (place.clone(), input.clone());
                // A missing snapshot only means this turn writes no memory.
                let started = tokio::task::spawn_blocking(move || start_turn_at(&at, &hook)).await;
                if !matches!(started, Ok(Some(()))) {
                    hook_error(
                        Some(&place.store),
                        &format!(
                            "turn start not recorded: chat {} in {}",
                            input.conversation,
                            place.store.display()
                        ),
                    );
                }
                if matches!(started, Ok(Some(()))) {
                    register_hook_turn_start_from(&place, &input).await;
                    append_to_conversation(
                        &place.store,
                        &input.conversation,
                        "user",
                        &input.prompt,
                    )
                    .await;
                }
            }
        }
        TurnPhase::End => end_from_input(&value).await,
        TurnPhase::Response => {
            if let Some(input) = parse_input(&value) {
                let root = hook_place(&input).store;
                // A lost reply only means the turn memory has no outcome.
                let _ = tokio::task::spawn_blocking(move || record_response(&root, &input)).await;
            }
        }
    }
    Ok(())
}

/// Turn end for an already-parsed hook payload (Cursor `stop`, Claude `Stop` via `ax stop-hook`).
pub(crate) async fn end_from_input(value: &serde_json::Value) {
    if disabled_by_env(std::env::var("AX_NO_STOP_HOOK").ok().as_deref()) {
        return;
    }
    let Some(input) = parse_input(value) else {
        return;
    };
    // A subagent finishing is not the end of the main agent's turn.
    if input.event.as_deref() == Some("SubagentStop") {
        return;
    }
    let root = hook_place(&input).store;
    // Memory capture must never fail or block the turn; a lost turn memory is acceptable.
    // The answer as the hook gave it, or the last reply kept during the turn.
    let answer = input.reply.clone().or_else(|| {
        read_snapshot(&root, &input.conversation).and_then(|snapshot| snapshot.outcome)
    });
    let turn = read_snapshot(&root, &input.conversation).map(|snapshot| snapshot.turn);
    if let Some(violation) = answer
        .as_deref()
        .and_then(|answer| emoji_violation(&root, &input, turn.as_deref(), answer))
    {
        if let Err(error) = ax_usage::rule_violations::record(&violation).await {
            ax_usage::log_cli(Some(&root), format!("emoji check not stored ({error})"));
        }
    }
    let memory = end_turn(&root, &input.conversation, input.reply, now_ms()).await;
    register_hook_turn_end(&root, &input.conversation, memory.as_deref()).await;
    if let Some(answer) = answer {
        append_to_conversation(&root, &input.conversation, "assistant", &answer).await;
    }
}

/// The answer's emoji outside the moments `chat.emoji` allows, as a row for
/// usage.db; `None` when it kept the rule. A few microseconds: two small
/// config reads and one pass over the text.
pub(crate) fn emoji_violation(
    root: &Path,
    input: &HookInput,
    turn: Option<&str>,
    answer: &str,
) -> Option<ax_usage::rule_violations::Violation> {
    let style = ax_policy::emoji::EmojiStyle::load(root);
    let scan = ax_policy::emoji::scan(answer, &style);
    (scan.violations > 0).then(|| ax_usage::rule_violations::Violation {
        project: root.display().to_string(),
        rule: ax_policy::emoji::RULE_ID.into(),
        agent: hook_agent(input).unwrap_or_default(),
        session_id: input.conversation.clone(),
        turn_id: turn.unwrap_or_default().to_string(),
        hits: i64::from(scan.emoji),
        violations: i64::from(scan.violations),
        sample: scan.sample,
        created_at: now_ms(),
    })
}

/// The place of the folder the hook names, or of the current folder.
fn hook_place(input: &HookInput) -> Place {
    let dir = input
        .root
        .clone()
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    place_for(&dir)
}

/// The agent that sent a hook: Cursor sends a `generation_id`, Claude Code does not.
fn hook_agent(input: &HookInput) -> Option<String> {
    if input.generation.is_some() {
        return Some("cursor".into());
    }
    if input.event.as_deref() == Some(COPILOT_EVENT) {
        return Some("copilot".into());
    }
    ax_usage::detect_cli_agent().or_else(|| Some("claude".into()))
}

/// Add the hook turn to the session registry, as a CLI or MCP turn is: the agent's
/// chat becomes a registered session with this turn open. Registry trouble never
/// blocks the turn.
#[cfg(test)]
pub(crate) async fn register_hook_turn_start(root: &Path, input: &HookInput) {
    register_hook_turn_start_from(&Place::at(root), input).await;
}

pub(crate) async fn register_hook_turn_start_from(place: &Place, input: &HookInput) {
    let root = place.store.as_path();
    let Some(snapshot) = read_snapshot(root, &input.conversation) else {
        return;
    };
    let start = ax_usage::TurnStart {
        source_dir: place.source_dir.clone(),
        session_id: input.conversation.clone(),
        turn_id: snapshot.turn,
        prompt: input.prompt.clone(),
        agent: hook_agent(input),
        agent_turn_id: input.generation.clone(),
        source: "hook".into(),
        started_at_ms: now_ms(),
        origin: None,
    };
    if let Err(error) = ax_usage::record_turn_start(root, start).await {
        ax_usage::log_cli(Some(root), format!("hook turn not registered ({error})"));
    }
}

/// Mark the conversation's hook turn finished in the session registry, with the
/// turn memory when one was written.
pub(crate) async fn register_hook_turn_end(root: &Path, conversation: &str, memory: Option<&str>) {
    let turn = match read_snapshot(root, conversation) {
        Some(snapshot) => snapshot.turn,
        None => match current_ids(root) {
            Some((session, turn)) if session == conversation => turn,
            _ => return,
        },
    };
    if let Err(error) =
        ax_usage::record_turn_end(root, conversation, &turn, "finished", memory, now_ms()).await
    {
        ax_usage::log_cli(
            Some(root),
            format!("hook turn end not registered ({error})"),
        );
    }
}

/// The chat id for `~/.ax/active-cursor-session`, in the session hook's order.
pub(crate) fn chat_id(v: &serde_json::Value) -> Option<String> {
    ["session_id", "conversation_id", "sessionId"]
        .iter()
        .find_map(|key| {
            let id = v.get(*key)?.as_str()?.trim();
            (!id.is_empty()).then(|| id.to_string())
        })
}

pub(crate) fn parse_input(v: &serde_json::Value) -> Option<HookInput> {
    let text = |key: &str| {
        v.get(key)
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    // GitHub Copilot sends camelCase (`sessionId`, `cwd`, `prompt`).
    let copilot = text("sessionId").is_some() && text("session_id").is_none();
    let conversation = text("conversation_id")
        .or_else(|| text("session_id"))
        .or_else(|| text("sessionId"))?;
    let root = input_dir(v);
    Some(HookInput {
        conversation,
        generation: text("generation_id"),
        prompt: text("prompt").unwrap_or_default(),
        root,
        reply: text("text").or_else(|| text("last_assistant_message")),
        event: text("hook_event_name").or_else(|| copilot.then(|| COPILOT_EVENT.to_string())),
    })
}

/// The `event` of a GitHub Copilot hook payload, which names no event.
const COPILOT_EVENT: &str = "copilot";

/// The folder a hook payload names: the first workspace root, else `cwd`.
fn input_dir(v: &serde_json::Value) -> Option<PathBuf> {
    v.get("workspace_roots")
        .and_then(|r| r.get(0))
        .and_then(|r| r.as_str())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            v.get("cwd")
                .and_then(|c| c.as_str())
                .filter(|s| !s.is_empty())
        })
        .map(PathBuf::from)
}

const HOOK_ERRORS_LOG: &str = "hook-errors.log";

/// `<project>/.ax/hook-errors.log` when `dir` lies in an ax project (one
/// whose `.ax/` already exists), else `<ax home>/hook-errors.log`. The hook
/// never creates `.ax/` in a folder that is not an ax project.
pub(crate) fn hook_error_log_path(dir: Option<&Path>) -> PathBuf {
    dir.and_then(super::find_project_root)
        .map(|root| ax_context::directory::get_ax_dir(&root))
        .filter(|ax| ax.is_dir())
        .map(|ax| ax.join(HOOK_ERRORS_LOG))
        .unwrap_or_else(home_hook_error_log_path)
}

fn home_hook_error_log_path() -> PathBuf {
    ax_usage::usage_db_path().with_file_name(HOOK_ERRORS_LOG)
}

/// The hook error logs that exist for `root`: the project's first, then the
/// home fallback (older ax versions and hooks outside a project write there).
pub(crate) fn hook_error_logs(root: &Path) -> Vec<PathBuf> {
    let mut logs = Vec::new();
    for path in [hook_error_log_path(Some(root)), home_hook_error_log_path()] {
        if path.is_file() && !logs.contains(&path) {
            logs.push(path);
        }
    }
    logs
}

/// The newest line of the first hook error log for `root` that has one
/// (project first, then home).
pub(crate) fn last_hook_error(root: &Path) -> Option<String> {
    hook_error_logs(root).iter().find_map(|path| {
        std::fs::read_to_string(path)
            .ok()?
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .map(str::to_string)
    })
}

/// One line in the project's `.ax/hook-errors.log` (home fallback, see
/// [`hook_error_log_path`]) when a hook could not record a turn. The hook
/// itself stays silent and exits 0.
pub(crate) fn hook_error(dir: Option<&Path>, message: &str) {
    write_hook_error(&hook_error_log_path(dir), message);
}

fn write_hook_error(path: &Path, message: &str) {
    use std::io::Write;
    // Milliseconds since 1970 (UTC), so the line needs no date library.
    let line = format!("{} {}\n", now_ms(), message.replace('\n', " "));
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = file.write_all(line.as_bytes());
    }
}

pub(crate) fn disabled_by_env(value: Option<&str>) -> bool {
    value == Some("1")
}

/// `ax.json` `memory.perTurn: false` switches per-turn memories off; anything else keeps them on.
fn per_turn_enabled(root: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(root.join("ax.json")) else {
        return true;
    };
    let Ok(config) = serde_json::from_str::<serde_json::Value>(&text) else {
        return true;
    };
    config.pointer("/memory/perTurn").and_then(|v| v.as_bool()) != Some(false)
}

/// The project's `.ax/turns`, or for a folder without ax a folder of its own
/// next to the central store.
fn turns_dir(root: &Path) -> PathBuf {
    let ax = ax_context::directory::get_ax_dir(root);
    if ax.is_dir() {
        return ax.join("turns");
    }
    let key = ax_usage::project_scope(root);
    let name = &blake3::hash(key.as_bytes()).to_hex()[..16];
    let store = ax_usage::usage_db_path();
    store
        .parent()
        .map_or_else(|| PathBuf::from(".ax"), Path::to_path_buf)
        .join("turns")
        .join(name)
}

fn snapshot_path(root: &Path, conversation: &str) -> PathBuf {
    let name = &blake3::hash(conversation.as_bytes()).to_hex()[..16];
    turns_dir(root).join(format!("{name}.json"))
}

fn read_snapshot(root: &Path, conversation: &str) -> Option<Snapshot> {
    let text = std::fs::read_to_string(snapshot_path(root, conversation)).ok()?;
    serde_json::from_str(&text).ok()
}

/// Save the turn-start snapshot. `None` only when per-turn capture is off.
#[cfg(test)]
pub(crate) fn start_turn(root: &Path, input: &HookInput) -> Option<()> {
    start_turn_at(&Place::at(root), input)
}

/// Save the turn-start snapshot for `place`. A folder without git or without
/// ax is still a turn: it has no files or commits, only the chat.
pub(crate) fn start_turn_at(place: &Place, input: &HookInput) -> Option<()> {
    let root = place.store.as_path();
    if !per_turn_enabled(root) {
        return None;
    }
    let dirty = dirty_files(&place.work).unwrap_or_default();
    let counter = read_snapshot(root, &input.conversation).map_or(1, |s| s.counter + 1);
    let snapshot = Snapshot {
        turn: input
            .generation
            .clone()
            .unwrap_or_else(|| counter.to_string()),
        counter,
        prompt: clip(&ax_memory::redact_secrets(&input.prompt), PROMPT_CHARS),
        head: head(&place.work),
        dirty,
        outcome: None,
        work: (place.work != place.store).then(|| place.work.to_string_lossy().into_owned()),
    };
    let dir = turns_dir(root);
    std::fs::create_dir_all(&dir).ok()?;
    std::fs::write(dir.join(".gitignore"), "*\n").ok()?;
    write_snapshot(root, &input.conversation, &snapshot)?;
    if !input.conversation.is_empty() && !snapshot.turn.is_empty() {
        let body = serde_json::json!({
            "session_id": input.conversation,
            "turn_id": snapshot.turn,
        });
        std::fs::write(dir.join("current.json"), body.to_string()).ok()?;
    }
    Some(())
}

fn write_snapshot(root: &Path, conversation: &str, snapshot: &Snapshot) -> Option<()> {
    let path = snapshot_path(root, conversation);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(snapshot).ok()?).ok()?;
    std::fs::rename(&tmp, &path).ok()
}

/// Keep the latest assistant reply in the turn snapshot. `None` when there is no snapshot.
pub(crate) fn record_response(root: &Path, input: &HookInput) -> Option<()> {
    let mut snapshot = read_snapshot(root, &input.conversation)?;
    snapshot.outcome = input.reply.as_deref().map(outcome_text);
    write_snapshot(root, &input.conversation, &snapshot)
}

/// Redacted reply, cut to `OUTCOME_CHARS`.
fn outcome_text(reply: &str) -> String {
    let redacted = ax_memory::redact_secrets(reply);
    if redacted.chars().count() <= OUTCOME_CHARS {
        return redacted;
    }
    format!("{}[truncated]", clip(&redacted, OUTCOME_CHARS))
}

/// What a turn end needs, computed with one working-tree scan and one log.
/// The request of a turn digest: the words inside an envelope, else the spoken text.
fn digest_request(prompt: &str) -> String {
    let unwrapped = ax_usage::envelope::unwrap(prompt).text;
    if unwrapped.trim().is_empty() {
        ax_usage::spoken_text(prompt)
    } else {
        unwrapped
    }
}

struct TurnEnd {
    /// The turn id from this conversation's own snapshot.
    turn: String,
    /// The turn memory, or `None` when the turn changed nothing.
    record: Option<TurnRecord>,
    /// Short hashes of the commits made during the turn.
    commits: Vec<String>,
    /// The request as the snapshot kept it, and the last reply it kept.
    prompt: String,
    outcome: Option<String>,
    /// The branch of the folder the agent ran in; empty when it has none.
    branch: String,
}

/// The end of the turn since this conversation's last snapshot. `None` when
/// there is no snapshot or git could not be read.
fn turn_end(root: &Path, conversation: &str, reply: Option<&str>) -> Option<TurnEnd> {
    let snapshot = read_snapshot(root, conversation)?;
    let work = snapshot
        .work
        .as_ref()
        .map_or_else(|| root.to_path_buf(), PathBuf::from);
    let now_dirty = dirty_files(&work).unwrap_or_default();
    let commits = commits_since(&work, snapshot.head.as_deref()).unwrap_or_default();
    Some(TurnEnd {
        turn: snapshot.turn.clone(),
        prompt: snapshot.prompt.clone(),
        outcome: snapshot.outcome.clone(),
        commits: commits.iter().map(|commit| commit.hash.clone()).collect(),
        branch: ax_memory::intel::current_branch(&work).unwrap_or_default(),
        record: build_record(&work, conversation, reply, snapshot, &now_dirty, &commits),
    })
}

/// The memory for the turn since the last snapshot, or `None` when it changed nothing.
/// `reply` (Claude `last_assistant_message`) wins over the reply kept in the snapshot.
#[cfg(test)]
pub(crate) fn turn_record(
    root: &Path,
    conversation: &str,
    reply: Option<&str>,
) -> Option<TurnRecord> {
    turn_end(root, conversation, reply)?.record
}

fn build_record(
    root: &Path,
    conversation: &str,
    reply: Option<&str>,
    snapshot: Snapshot,
    now_dirty: &BTreeMap<String, String>,
    commits: &[Commit],
) -> Option<TurnRecord> {
    let mut files: Vec<String> = snapshot
        .dirty
        .keys()
        .chain(now_dirty.keys())
        .filter(|path| snapshot.dirty.get(*path) != now_dirty.get(*path))
        .cloned()
        .collect();
    files.extend(commits.iter().flat_map(|c| c.files.iter().cloned()));
    files.sort();
    files.dedup();
    if files.is_empty() && commits.is_empty() {
        return None;
    }
    files.truncate(MAX_FILES);

    let changes = file_change_lines(root, snapshot.head.as_deref(), &files);
    let id_source = format!("{conversation}\n{}", snapshot.turn);
    let id = format!(
        "turn-{}",
        &blake3::hash(id_source.as_bytes()).to_hex()[..16]
    );
    Some(TurnRecord {
        id,
        title: turn_title(&snapshot.prompt, files.len()),
        body: turn_body(
            (conversation, &snapshot.turn),
            &snapshot.prompt,
            &files,
            commits,
            &changes,
            reply.map(outcome_text).or(snapshot.outcome).as_deref(),
        ),
        files,
    })
}

/// Close this conversation's row in `agent_turns` with the outcome, files and
/// commits. The turn id comes from the conversation's own snapshot, so another
/// session starting in the same project in the meantime does not hide it;
/// without a snapshot it falls back to `turns/current.json` when that names
/// this conversation.
async fn finish_named_turn(
    root: &Path,
    conversation: &str,
    reply: Option<&str>,
    end: Option<&TurnEnd>,
) {
    let turn_id = match end {
        Some(end) => end.turn.clone(),
        None => match current_ids(root) {
            Some((session, turn)) if session == conversation => turn,
            _ => return,
        },
    };
    if turn_id.is_empty() {
        return;
    }
    let files = end
        .and_then(|end| end.record.as_ref())
        .map(|record| record.files.clone())
        .unwrap_or_default();
    let commits = end.map(|end| end.commits.clone()).unwrap_or_default();
    let db_path = ax_context::directory::get_ax_dir(root).join("ax.db");
    let Ok(db) = ax_db::Database::open(&db_path).await else {
        return;
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let _ = ax_memory::save_file_changes(db.pool(), &files, conversation, &turn_id, now).await;
    let _ = ax_db::hook_turns::finish_hook_turn(
        db.pool(),
        &ax_db::hook_turns::HookTurnEnd {
            turn_id,
            outcome: reply.map(outcome_text),
            files,
            commits,
        },
    )
    .await;
    db.close().await;
}

fn current_ids(root: &Path) -> Option<(String, String)> {
    let text = std::fs::read_to_string(turns_dir(root).join("current.json")).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    let session = value.get("session_id")?.as_str()?.trim();
    let turn = value.get("turn_id")?.as_str()?.trim();
    if session.is_empty() || turn.is_empty() {
        return None;
    }
    Some((session.to_string(), turn.to_string()))
}

pub(crate) async fn end_turn(
    root: &Path,
    conversation: &str,
    reply: Option<String>,
    now_ms: i64,
) -> Option<String> {
    let (dir, id, text) = (root.to_path_buf(), conversation.to_string(), reply.clone());
    let end = tokio::task::spawn_blocking(move || turn_end(&dir, &id, text.as_deref()))
        .await
        .ok()
        .flatten();
    // A folder without ax keeps its chat in the central store only: no project
    // database is opened, so none is created there.
    if !ax_context::directory::get_ax_dir(root).is_dir() {
        return None;
    }
    finish_named_turn(root, conversation, reply.as_deref(), end.as_ref()).await;
    keep_for_intel(root, conversation, reply.as_deref(), end.as_ref()).await;
    if !per_turn_enabled(root) {
        return None;
    }
    let end = end?;
    let turn = end.turn.clone();
    let record = match end.record {
        Some(record) => record,
        // A turn that changed no file is still a turn: its request and answer.
        None => chat_record(root, conversation, &end, reply.as_deref())?,
    };
    let ax = ax_core::Ax::open(root).await.ok()?;
    // Filed under this chat and its own turn, never under the chat that started
    // a turn last in the project (turns/current.json).
    ax_memory::save_turn_of(ax.db_pool(), &record, conversation, &turn, now_ms)
        .await
        .ok()?;
    // A failed prune only delays retention by one turn; the memory itself is saved.
    let backups = ax_context::directory::get_ax_dir(root).join("backups");
    let _ = ax_memory::prune_turns(
        ax.db_pool(),
        now_ms,
        ax_memory::TURN_RETENTION_DAYS,
        &backups,
    )
    .await;
    Some(record.id)
}

/// Keeps the finished turn for project intelligence (`.ax/intel`): request,
/// reply, files, commits and ax's own summary. A turn without a request (no
/// snapshot) is left out.
async fn keep_for_intel(
    root: &Path,
    conversation: &str,
    reply: Option<&str>,
    end: Option<&TurnEnd>,
) {
    let Some(end) = end else {
        return;
    };
    if end.prompt.trim().is_empty() || end.turn.is_empty() {
        return;
    }
    let session_name = ax_usage::get_session(root, conversation)
        .await
        .ok()
        .flatten()
        .and_then(|s| s.title)
        .unwrap_or_default();
    // A background task reporting, another agent's message or a coordinator's
    // own note is kept as that, not as something the person asked.
    let speaker = ax_usage::envelope::speaker(&end.prompt);
    let input = ax_memory::intel::TurnEnd {
        turn_id: end.turn.clone(),
        session_id: conversation.to_string(),
        session_name,
        // A relayed prompt keeps the words in it, not the envelope's tag line.
        request: digest_request(&end.prompt),
        outcome: reply
            .map(outcome_text)
            .or_else(|| end.outcome.clone())
            .unwrap_or_default(),
        files: end
            .record
            .as_ref()
            .map(|r| r.files.clone())
            .unwrap_or_default(),
        commits: end.commits.clone(),
        source: "hook".into(),
        at_ms: 0,
        speaker: speaker.clone(),
        branch: end.branch.clone(),
        ..Default::default()
    };
    let turn = ax_mcp::topic_promote::TurnRef {
        session: conversation.to_string(),
        turn: end.turn.clone(),
        request: ax_usage::spoken_text(&end.prompt),
        relayed: !speaker.is_empty(),
    };
    let at = root.to_path_buf();
    let _ =
        tokio::task::spawn_blocking(move || ax_memory::intel::on_turn_finished(&at, input)).await;
    // Durable lines of this turn into the topic notes, with their source: for
    // every agent whose hook ends a turn (Claude Code, Copilot, Cursor, Codex).
    if std::env::var("AX_INTEL_PROMOTE").is_ok_and(|v| v == "0") {
        return;
    }
    let ax = ax_core::Ax::open(root).await.ok();
    let pool = ax.as_ref().map(|ax| ax.db_pool());
    let _ = ax_mcp::topic_promote::promote(root, pool, Some(&turn)).await;
}

/// `ax.json` `memory.chatTurns: false` keeps the older behaviour: only a turn
/// that changed files or made a commit is recorded, and the hooks write nothing
/// to the session's conversation.
fn chat_turns_enabled(root: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(root.join("ax.json")) else {
        return true;
    };
    let Ok(config) = serde_json::from_str::<serde_json::Value>(&text) else {
        return true;
    };
    config
        .pointer("/memory/chatTurns")
        .and_then(|v| v.as_bool())
        != Some(false)
}

/// The memory of a turn without file changes: the request and the answer.
/// `None` when chat turns are off or the turn has no request.
fn chat_record(
    root: &Path,
    conversation: &str,
    end: &TurnEnd,
    reply: Option<&str>,
) -> Option<TurnRecord> {
    if !chat_turns_enabled(root) || end.prompt.trim().is_empty() {
        return None;
    }
    let id_source = format!("{conversation}\n{}", end.turn);
    Some(TurnRecord {
        id: format!(
            "turn-{}",
            &blake3::hash(id_source.as_bytes()).to_hex()[..16]
        ),
        title: turn_title(&end.prompt, 0),
        body: turn_body(
            (conversation, &end.turn),
            &end.prompt,
            &[],
            &[],
            &[],
            reply.map(outcome_text).or(end.outcome.clone()).as_deref(),
        ),
        files: Vec::new(),
    })
}

/// Most bytes of one entry in a session's conversation (the store's own limit).
const ENTRY_BYTES: usize = 8_000;

/// Write `text` to the conversation of session `conversation` as `kind`
/// (`user` or `assistant`), redacted, in entries the store accepts. Trouble
/// here never blocks the turn: the conversation then misses this text.
pub(crate) async fn append_to_conversation(
    root: &Path,
    conversation: &str,
    kind: &str,
    text: &str,
) {
    if conversation.is_empty() || text.trim().is_empty() || !chat_turns_enabled(root) {
        return;
    }
    let text = ax_memory::redact_secrets(text);
    let mut rest = text.as_str();
    while !rest.is_empty() {
        let mut cut = rest.len().min(ENTRY_BYTES);
        while !rest.is_char_boundary(cut) {
            cut -= 1;
        }
        let (part, tail) = rest.split_at(cut);
        rest = tail;
        if part.trim().is_empty() {
            continue;
        }
        let request = serde_json::json!({ "action": "append", "kind": kind, "body": part });
        if let Err(error) = ax_usage::durable_project_apply(root, conversation, &request).await {
            ax_usage::log_cli(
                Some(root),
                format!("hook conversation entry not written ({error})"),
            );
            return;
        }
    }
}

/// The first line the person wrote: wrappers a client adds (`<skill-context>`,
/// `<system-reminder>`, a slash command line) are not a title.
fn turn_title(prompt: &str, file_count: usize) -> String {
    // Envelopes (a relay, a wake, a task notification) are titled by the human text inside.
    if let Some(title) = ax_usage::envelope::clean_title(prompt, TITLE_CHARS) {
        return title;
    }
    match ax_usage::envelope::unwrap(prompt).kind {
        Some(kind) => format!("{} message", kind.label()),
        None => format!("Agent turn changed {file_count} file(s)"),
    }
}

/// `Changes:` lines (`M path`) for the turn's files: tracked changes since the turn's start
/// commit, plus untracked new files.
fn file_change_lines(root: &Path, since: Option<&str>, files: &[String]) -> Vec<String> {
    if files.is_empty() {
        return Vec::new();
    }
    let wanted: BTreeSet<&str> = files.iter().map(String::as_str).collect();
    let mut found: BTreeMap<String, ax_memory::FileChangeKind> = BTreeMap::new();
    let mut args = vec!["diff", "-z", "--name-status"];
    if let Some(since) = since {
        args.push(since);
    }
    if let Some(out) = git_output(root, &args) {
        for (path, kind) in ax_memory::parse_git_name_status(&out) {
            if wanted.contains(path.as_str()) {
                found.insert(path, kind);
            }
        }
    }
    if let Some(out) = git_output(root, &git_status::STATUS_ARGS) {
        for entry in git_status::parse_porcelain_z(&out) {
            if entry.is_untracked() && wanted.contains(entry.path.as_str()) {
                found
                    .entry(entry.path)
                    .or_insert(ax_memory::FileChangeKind::Added);
            }
        }
    }
    found
        .into_iter()
        .map(|(path, kind)| format!("{} {path}", kind.letter()))
        .collect()
}

fn turn_body(
    chat: (&str, &str),
    prompt: &str,
    files: &[String],
    commits: &[Commit],
    changes: &[String],
    outcome: Option<&str>,
) -> String {
    let mut body = prompt.to_string();
    if !files.is_empty() {
        let shown: Vec<&str> = files
            .iter()
            .take(MAX_FILES_IN_BODY)
            .map(String::as_str)
            .collect();
        body.push_str(&format!("\n\nFiles: {}", shown.join(", ")));
        if files.len() > shown.len() {
            body.push_str(&format!(" (+{} more)", files.len() - shown.len()));
        }
    }
    // Where the whole exchange is: the chat and its transcript.
    let (conversation, turn) = chat;
    if !conversation.is_empty() {
        body.push_str(&format!(
            "\n\nChat: {conversation}, turn {turn} (transcript: ax durable read --session {conversation})"
        ));
    }
    if !commits.is_empty() {
        body.push_str("\n\nCommits:");
        for commit in commits {
            body.push_str(&format!("\n- {} {}", commit.hash, commit.subject));
        }
    }
    if !changes.is_empty() {
        body.push_str("\n\nChanges:\n");
        body.push_str(&changes.join("\n"));
    }
    // Only the real outcome may carry the marker: readers split on its first occurrence.
    let mut body =
        ax_memory::redact_secrets(&body).replace(ax_memory::OUTCOME_MARKER, "\n\nOutcome - ");
    if let Some(outcome) = outcome.filter(|o| !o.is_empty()) {
        body.push_str(ax_memory::OUTCOME_MARKER);
        body.push_str(outcome);
    }
    body
}

fn clip(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn git_output(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let output = std::process::Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .ok()?;
    output.status.success().then_some(output.stdout)
}

fn head(root: &Path) -> Option<String> {
    let out = git_output(root, &["rev-parse", "--verify", "-q", "HEAD"])?;
    Some(String::from_utf8_lossy(&out).trim().to_string()).filter(|s| !s.is_empty())
}

/// Dirty paths (tracked changes and untracked files) mapped to a content hash; `-` when deleted.
///
/// Keys are relative to the repository top level, as git prints them, which
/// is not `root` when the ax project is a subdirectory of the repository; the
/// files are read from the top level.
fn dirty_files(root: &Path) -> Option<BTreeMap<String, String>> {
    #[cfg(test)]
    tests::count_dirty_pass(root);
    let out = git_output(root, &git_status::STATUS_ARGS)?;
    let top = git_status::toplevel(root)?;
    let top = top.canonicalize().unwrap_or(top);
    // `root` relative to the top level, so `.ax/` runtime files are recognised
    // in a subdirectory project too.
    let prefix = root
        .canonicalize()
        .ok()
        .and_then(|r| r.strip_prefix(&top).ok().map(Path::to_path_buf))
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .filter(|p| !p.is_empty())
        .map(|p| format!("{p}/"));
    let mut dirty = BTreeMap::new();
    for entry in git_status::parse_porcelain_z(&out) {
        let in_root = match &prefix {
            Some(prefix) => entry.path.strip_prefix(prefix.as_str()),
            None => Some(entry.path.as_str()),
        };
        if in_root.is_some_and(is_ax_runtime_file) {
            continue;
        }
        if let Some(source) = entry.source {
            dirty.insert(source, "-".to_string());
        }
        let hash = content_fingerprint(&top.join(&entry.path));
        dirty.insert(entry.path, hash);
    }
    Some(dirty)
}

/// A blake3 content hash read in chunks; for a file over [`MAX_HASHED_BYTES`]
/// its size and modification time instead; `-` when it cannot be read.
fn content_fingerprint(path: &Path) -> String {
    let Ok(mut file) = std::fs::File::open(path) else {
        return "-".to_string();
    };
    let Ok(meta) = file.metadata() else {
        return "-".to_string();
    };
    if !meta.is_file() {
        return "-".to_string();
    }
    if meta.len() > MAX_HASHED_BYTES {
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        return format!("size:{}:mtime:{mtime}", meta.len());
    }
    let mut hasher = blake3::Hasher::new();
    match std::io::copy(&mut file, &mut hasher) {
        Ok(_) => hasher.finalize().to_hex().to_string(),
        Err(_) => "-".to_string(),
    }
}

/// ax's own database, logs and snapshots under `.ax/`; the shareable `policy/` and `memory/`
/// folders still count as changes.
fn is_ax_runtime_file(path: &str) -> bool {
    path.strip_prefix(".ax/")
        .is_some_and(|rest| !rest.starts_with("policy/") && !rest.starts_with("memory/"))
}

struct Commit {
    hash: String,
    subject: String,
    files: Vec<String>,
}

/// Commits in `since..HEAD` (all of `HEAD` when the turn started without commits).
fn commits_since(root: &Path, since: Option<&str>) -> Option<Vec<Commit>> {
    let Some(now) = head(root) else {
        return Some(Vec::new());
    };
    if since == Some(now.as_str()) {
        return Some(Vec::new());
    }
    let range = since.map_or_else(|| "HEAD".to_string(), |s| format!("{s}..HEAD"));
    let out = git_output(
        root,
        &[
            "log",
            "-n",
            MAX_COMMITS,
            "--format=%x00%h%x09%s",
            "--name-only",
            &range,
        ],
    )?;
    let text = String::from_utf8_lossy(&out);
    let commits = text
        .split('\0')
        .filter_map(|chunk| {
            let mut lines = chunk.lines();
            let (hash, subject) = lines.next()?.split_once('\t')?;
            Some(Commit {
                hash: hash.to_string(),
                subject: subject.to_string(),
                files: lines
                    .filter(|l| !l.trim().is_empty())
                    .map(str::to_string)
                    .collect(),
            })
        })
        .collect();
    Some(commits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    const DAY_MS: i64 = 86_400_000;
    const NOW: i64 = 1_790_000_000_000;

    fn git(root: &Path, args: &[&str]) {
        let status = Command::new("git")
            .current_dir(root)
            .args([
                "-c",
                "user.email=t@example.com",
                "-c",
                "user.name=t",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }

    fn write(root: &Path, rel: &str, text: &str) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn hook_errors_go_to_the_project_then_home() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        write(&root, ".ax/ax.db", "");
        std::fs::create_dir_all(root.join("src/deep")).unwrap();
        let log = hook_error_log_path(Some(&root.join("src/deep")));
        assert_eq!(log, root.join(".ax").join(HOOK_ERRORS_LOG));
        write_hook_error(&log, "turn start not recorded:\nchat x");
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(
            text.ends_with(" turn start not recorded: chat x\n"),
            "{text}"
        );
        assert_eq!(hook_error_logs(&root).first(), Some(&log));
        write_hook_error(&log, "second");
        assert!(last_hook_error(&root).unwrap().ends_with(" second"));

        let plain = tempfile::tempdir().unwrap();
        assert_eq!(
            hook_error_log_path(Some(plain.path())),
            home_hook_error_log_path()
        );
        assert_eq!(hook_error_log_path(None), home_hook_error_log_path());
        assert!(!plain.path().join(".ax").exists());
    }

    #[test]
    fn input_dir_prefers_workspace_roots_then_cwd() {
        let v = serde_json::json!({"workspace_roots": ["/a"], "cwd": "/b"});
        assert_eq!(input_dir(&v), Some(PathBuf::from("/a")));
        let v = serde_json::json!({"cwd": "/b"});
        assert_eq!(input_dir(&v), Some(PathBuf::from("/b")));
        assert_eq!(input_dir(&serde_json::json!({})), None);
    }

    /// A git repo with `.ax/` and one committed file `src/a.rs`.
    fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git(root, &["init", "-q"]);
        write(root, "src/a.rs", "fn a() {}\n");
        git(root, &["add", "."]);
        git(root, &["commit", "-q", "-m", "initial"]);
        std::fs::create_dir_all(root.join(".ax")).unwrap();
        dir
    }

    #[test]
    fn dirty_files_hashes_content_when_project_is_a_repo_subdirectory() {
        let dir = repo();
        let api = dir.path().join("services/api");
        write(dir.path(), "services/api/src/b.rs", "fn b() {}\n");
        git(dir.path(), &["add", "."]);
        git(dir.path(), &["commit", "-q", "-m", "api"]);
        write(dir.path(), "services/api/src/b.rs", "fn changed() {}\n");
        let dirty = dirty_files(&api).unwrap();
        let expected = blake3::hash(b"fn changed() {}\n").to_hex().to_string();
        assert_eq!(
            dirty.get("services/api/src/b.rs"),
            Some(&expected),
            "{dirty:?}"
        );
    }

    static DIRTY_PASSES: std::sync::Mutex<BTreeMap<PathBuf, usize>> =
        std::sync::Mutex::new(BTreeMap::new());

    pub(super) fn count_dirty_pass(root: &Path) {
        *DIRTY_PASSES
            .lock()
            .unwrap()
            .entry(root.to_path_buf())
            .or_default() += 1;
    }

    fn dirty_passes(root: &Path) -> usize {
        DIRTY_PASSES.lock().unwrap().get(root).copied().unwrap_or(0)
    }

    #[tokio::test]
    async fn ending_a_turn_scans_the_working_tree_once() {
        let dir = repo();
        let root = dir.path();
        drop(ax_core::Ax::init(root).await.unwrap());
        start_turn(root, &input("fix", Some("gen-1"))).unwrap();
        assert_eq!(dirty_passes(root), 1);
        write(root, "src/a.rs", "fn a() { 1 }\n");
        assert!(end_turn(root, "conv-1", Some("done".into()), NOW)
            .await
            .is_some());
        assert_eq!(dirty_passes(root), 2, "start plus one pass at the end");
    }

    #[test]
    fn dirty_files_fingerprints_large_files_without_hashing_them() {
        let dir = repo();
        let root = dir.path();
        let big = std::fs::File::create(root.join("data.bin")).unwrap();
        big.set_len(MAX_HASHED_BYTES + 1).unwrap();
        drop(big);
        let first = dirty_files(root).unwrap()["data.bin"].clone();
        assert!(first.starts_with("size:"), "{first}");
        let big = std::fs::OpenOptions::new()
            .write(true)
            .open(root.join("data.bin"))
            .unwrap();
        big.set_len(MAX_HASHED_BYTES + 2).unwrap();
        drop(big);
        let second = dirty_files(root).unwrap()["data.bin"].clone();
        assert_ne!(first, second, "a changed large file must still count");
        write(root, "small.txt", "x");
        let small = dirty_files(root).unwrap()["small.txt"].clone();
        assert_eq!(small, blake3::hash(b"x").to_hex().to_string());
    }

    #[test]
    fn start_turn_publishes_session_and_turn_for_logging() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join(".ax")).unwrap();
        assert!(std::process::Command::new("git")
            .args(["init"])
            .current_dir(root)
            .status()
            .unwrap()
            .success());
        start_turn(root, &input("fix logging", Some("gen-1"))).unwrap();
        let written = std::fs::read_to_string(root.join(".ax/turns/current.json"))
            .expect("current turn file");
        let value: serde_json::Value = serde_json::from_str(&written).unwrap();
        assert_eq!(value["session_id"], "conv-1");
        assert_eq!(value["turn_id"], "gen-1");
    }

    fn input(prompt: &str, generation: Option<&str>) -> HookInput {
        HookInput {
            conversation: "conv-1".into(),
            generation: generation.map(str::to_string),
            prompt: prompt.into(),
            root: None,
            reply: None,
            event: None,
        }
    }

    #[tokio::test]
    async fn a_hook_turn_is_a_registered_turn_of_the_agents_chat() {
        // The registry lives in the usage database; this test gets its own.
        let usage = tempfile::tempdir().unwrap();
        let db = usage.path().join("usage.db");
        let _env = crate::test_env::scoped_env(&[("AX_USAGE_DB", db.as_os_str())]).await;
        let dir = repo();
        let root = dir.path();
        drop(ax_core::Ax::init(root).await.unwrap());
        let mut hook = input("Fix the cache bug", None);
        hook.conversation = "hook-chat-registry".into();
        start_turn(root, &hook).unwrap();
        register_hook_turn_start(root, &hook).await;

        let turns = ax_usage::session_turn_records(root, "hook-chat-registry")
            .await
            .unwrap();
        assert_eq!(turns.len(), 1);
        assert_eq!(
            (turns[0].turn_id.as_str(), turns[0].state.as_str()),
            ("1", "open")
        );
        assert_eq!(turns[0].source, "hook");
        assert_eq!(turns[0].prompt_summary, "Fix the cache bug");

        write(root, "src/a.rs", "fn a() { fixed() }\n");
        let memory = end_turn(root, "hook-chat-registry", None, NOW).await;
        assert!(memory.is_some(), "the turn changed a file");
        register_hook_turn_end(root, "hook-chat-registry", memory.as_deref()).await;
        let turns = ax_usage::session_turn_records(root, "hook-chat-registry")
            .await
            .unwrap();
        assert_eq!(turns[0].state, "finished");
        assert_eq!(turns[0].memory_id, memory);
        let session = ax_usage::get_session(root, "hook-chat-registry")
            .await
            .unwrap()
            .expect("the chat is a registered session");
        assert_eq!(session.source, "hook");
    }

    /// Gary, 2026-12-12: a turn of chat 9ed29552 was filed under e6db2b70,
    /// the chat that started a turn last in the same project.
    #[tokio::test]
    async fn a_turn_is_filed_under_its_own_chat_when_another_chat_started_later() {
        let usage = tempfile::tempdir().unwrap();
        let db = usage.path().join("usage.db");
        let _env = crate::test_env::scoped_env(&[("AX_USAGE_DB", db.as_os_str())]).await;
        let dir = repo();
        let root = dir.path();
        drop(ax_core::Ax::init(root).await.unwrap());
        let mut first = input("de animatie werkt, maar ik zou het leuker vinden", None);
        first.conversation = "chat-9ed29552".into();
        start_turn(root, &first).unwrap();
        // Another chat in the same project starts a turn before the first ends.
        let mut other = input("Chocolatey provisioning", Some("gen-7"));
        other.conversation = "chat-e6db2b70".into();
        start_turn(root, &other).unwrap();

        write(root, "src/a.rs", "fn a() { opzichtiger() }\n");
        let memory = end_turn(root, "chat-9ed29552", None, NOW)
            .await
            .expect("the turn changed a file");
        let ax = ax_core::Ax::open(root).await.unwrap();
        let (session, turn): (String, String) =
            sqlx::query_as("SELECT session_id, turn_id FROM memories WHERE id = ?")
                .bind(&memory)
                .fetch_one(ax.db_pool())
                .await
                .unwrap();
        assert_eq!(session, "chat-9ed29552");
        assert_eq!(turn, "1");
    }

    #[test]
    fn emoji_outside_the_moments_is_a_violation_and_the_check_is_fast() {
        let dir = tempfile::tempdir().unwrap();
        let hook = input("fix it", Some("g"));
        let ok = "Fixed.\n\n```\nlet x = \"\u{1F680}\";\n```\n\u{2705} Done";
        assert!(emoji_violation(dir.path(), &hook, Some("t1"), ok).is_none());
        // The hook budget is a few ms: the best of five runs (a busy test machine
        // stalls single runs) must stay under it, config reads included.
        let fastest = (0..5)
            .map(|_| {
                let started = std::time::Instant::now();
                let _ = emoji_violation(dir.path(), &hook, Some("t1"), "Great \u{1F680}");
                started.elapsed()
            })
            .min()
            .unwrap();
        assert!(fastest < std::time::Duration::from_millis(5), "{fastest:?}");
        let bad = emoji_violation(
            dir.path(),
            &hook,
            Some("t1"),
            "Great \u{1F680} news \u{1F389}",
        )
        .unwrap();
        assert_eq!((bad.hits, bad.violations), (2, 2));
        assert_eq!(bad.agent, "cursor");
        assert_eq!(bad.turn_id, "t1");
        std::fs::write(dir.path().join("ax.json"), r#"{"chat":{"emoji":"free"}}"#).unwrap();
        assert!(emoji_violation(dir.path(), &hook, None, "Great \u{1F680}").is_none());
    }

    #[test]
    fn parses_cursor_hook_input() {
        let v = serde_json::json!({
            "conversation_id": "c1",
            "generation_id": "g1",
            "prompt": "Fix it",
            "workspace_roots": ["/work/repo", "/work/other"]
        });
        assert_eq!(
            parse_input(&v),
            Some(HookInput {
                conversation: "c1".into(),
                generation: Some("g1".into()),
                prompt: "Fix it".into(),
                root: Some(PathBuf::from("/work/repo")),
                reply: None,
                event: None,
            })
        );
    }

    #[test]
    fn parses_claude_hook_input() {
        let v = serde_json::json!({ "session_id": "s1", "cwd": "/work/repo", "prompt": "Fix it" });
        assert_eq!(
            parse_input(&v),
            Some(HookInput {
                conversation: "s1".into(),
                generation: None,
                prompt: "Fix it".into(),
                root: Some(PathBuf::from("/work/repo")),
                reply: None,
                event: None,
            })
        );
    }

    #[test]
    fn input_without_a_conversation_is_ignored() {
        assert_eq!(parse_input(&serde_json::json!({ "prompt": "x" })), None);
        assert_eq!(parse_input(&serde_json::Value::Null), None);
    }

    #[test]
    fn only_ax_no_stop_hook_1_disables() {
        assert!(disabled_by_env(Some("1")));
        assert!(!disabled_by_env(Some("0")));
        assert!(!disabled_by_env(None));
    }

    #[test]
    fn t1_file_edited_during_the_turn_is_recorded() {
        let dir = repo();
        let root = dir.path();
        start_turn(root, &input("Fix the cache bug in a.rs", Some("g1"))).unwrap();
        write(root, "src/a.rs", "fn a() { fixed() }\n");

        let record = turn_record(root, "conv-1", None).expect("turn changed a file");
        assert_eq!(record.files, vec!["src/a.rs".to_string()]);
        assert_eq!(record.title, "Fix the cache bug in a.rs");
        assert!(
            record.body.contains("Fix the cache bug in a.rs"),
            "{}",
            record.body
        );
        assert!(record.body.contains("src/a.rs"), "{}", record.body);
    }

    #[test]
    fn t1_changes_record_added_modified_and_deleted() {
        let dir = repo();
        let root = dir.path();
        write(root, "src/gone.rs", "fn g() {}\n");
        git(root, &["add", "."]);
        git(root, &["commit", "-q", "-m", "gone"]);
        start_turn(root, &input("Rework files", Some("g1"))).unwrap();
        write(root, "src/a.rs", "fn a() { fixed() }\n");
        write(root, "src/new.rs", "fn n() {}\n");
        std::fs::remove_file(root.join("src/gone.rs")).unwrap();

        let record = turn_record(root, "conv-1", None).expect("turn changed files");
        let mut changes = ax_memory::file_changes_from_body(&record.body);
        changes.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(
            changes,
            vec![
                ("src/a.rs".to_string(), ax_memory::FileChangeKind::Modified),
                (
                    "src/gone.rs".to_string(),
                    ax_memory::FileChangeKind::Deleted
                ),
                ("src/new.rs".to_string(), ax_memory::FileChangeKind::Added),
            ],
            "{}",
            record.body
        );
    }

    #[test]
    fn t2_turn_without_changes_is_not_recorded() {
        let dir = repo();
        let root = dir.path();
        start_turn(root, &input("Explain a.rs", Some("g1"))).unwrap();
        assert_eq!(turn_record(root, "conv-1", None), None);
    }

    #[test]
    fn t3_file_dirty_before_the_turn_and_untouched_is_not_listed() {
        let dir = repo();
        let root = dir.path();
        write(root, "src/a.rs", "fn a() { wip() }\n");
        start_turn(root, &input("Explain a.rs", Some("g1"))).unwrap();
        assert_eq!(turn_record(root, "conv-1", None), None);

        write(root, "src/b.rs", "fn b() {}\n");
        let record = turn_record(root, "conv-1", None).expect("b.rs is new");
        assert_eq!(record.files, vec!["src/b.rs".to_string()]);
        assert_eq!(
            ax_memory::file_changes_from_body(&record.body),
            vec![("src/b.rs".to_string(), ax_memory::FileChangeKind::Added)],
            "{}",
            record.body
        );
    }

    #[test]
    fn file_dirty_before_the_turn_and_edited_again_is_listed() {
        let dir = repo();
        let root = dir.path();
        write(root, "src/a.rs", "fn a() { wip() }\n");
        start_turn(root, &input("Finish a.rs", Some("g1"))).unwrap();
        write(root, "src/a.rs", "fn a() { done() }\n");
        let record = turn_record(root, "conv-1", None).expect("a.rs changed again");
        assert_eq!(record.files, vec!["src/a.rs".to_string()]);
    }

    #[test]
    fn t4_commit_during_the_turn_lists_subject_and_files() {
        let dir = repo();
        let root = dir.path();
        start_turn(root, &input("Fix eviction", Some("g1"))).unwrap();
        write(root, "src/a.rs", "fn a() { evict() }\n");
        git(root, &["commit", "-q", "-am", "Fix cache eviction"]);

        let record = turn_record(root, "conv-1", None).expect("turn made a commit");
        assert_eq!(record.files, vec!["src/a.rs".to_string()]);
        assert!(
            record.body.contains("Fix cache eviction"),
            "{}",
            record.body
        );
        assert!(
            !record.body.contains("initial"),
            "pre-turn commit listed: {}",
            record.body
        );
    }

    #[test]
    fn new_file_in_a_new_directory_and_deleted_file_are_listed() {
        let dir = repo();
        let root = dir.path();
        start_turn(root, &input("Move a.rs", Some("g1"))).unwrap();
        write(root, "src/new/x.rs", "fn x() {}\n");
        std::fs::remove_file(root.join("src/a.rs")).unwrap();

        let record = turn_record(root, "conv-1", None).expect("files changed");
        assert_eq!(
            record.files,
            vec!["src/a.rs".to_string(), "src/new/x.rs".to_string()]
        );
    }

    #[test]
    fn snapshot_file_itself_is_not_a_change() {
        let dir = repo();
        let root = dir.path();
        start_turn(root, &input("Explain", Some("g1"))).unwrap();
        start_turn(root, &input("Explain again", Some("g2"))).unwrap();
        assert_eq!(turn_record(root, "conv-1", None), None);
    }

    #[test]
    fn ax_runtime_files_are_not_changes_but_shared_ax_files_are() {
        let dir = repo();
        let root = dir.path();
        write(root, ".ax/ax.db", "before");
        start_turn(root, &input("Explain", Some("g1"))).unwrap();
        write(root, ".ax/ax.db", "after");
        write(root, ".ax/ax.db-wal", "wal");
        write(root, ".ax/mcp-verbose-2026-09-24.log", "log");
        assert_eq!(turn_record(root, "conv-1", None), None);

        write(root, ".ax/policy/rules/new.mdc", "rule");
        write(root, ".ax/memory/shared.jsonl", "{}");
        let record = turn_record(root, "conv-1", None).expect("shared ax files changed");
        assert_eq!(
            record.files,
            vec![
                ".ax/memory/shared.jsonl".to_string(),
                ".ax/policy/rules/new.mdc".to_string()
            ]
        );
    }

    #[test]
    fn snapshots_are_ignored_by_git() {
        let dir = repo();
        let root = dir.path();
        start_turn(root, &input("Secret plan", Some("g1"))).unwrap();
        let out = Command::new("git")
            .current_dir(root)
            .args(["status", "--porcelain", "--untracked-files=all"])
            .output()
            .unwrap();
        let status = String::from_utf8(out.stdout).unwrap();
        assert!(!status.contains(".ax/turns/"), "{status}");
    }

    #[test]
    fn t5_same_turn_end_twice_gives_the_same_id() {
        let dir = repo();
        let root = dir.path();
        start_turn(root, &input("Edit", Some("g1"))).unwrap();
        write(root, "src/a.rs", "fn a() { 1 }\n");
        let first = turn_record(root, "conv-1", None).unwrap();
        let second = turn_record(root, "conv-1", None).unwrap();
        assert_eq!(first.id, second.id);
    }

    #[test]
    fn t5_different_turns_get_different_ids() {
        let dir = repo();
        let root = dir.path();
        start_turn(root, &input("Edit", Some("g1"))).unwrap();
        write(root, "src/a.rs", "fn a() { 1 }\n");
        let cursor_one = turn_record(root, "conv-1", None).unwrap().id;
        start_turn(root, &input("Edit", Some("g2"))).unwrap();
        write(root, "src/a.rs", "fn a() { 2 }\n");
        let cursor_two = turn_record(root, "conv-1", None).unwrap().id;
        assert_ne!(cursor_one, cursor_two);

        start_turn(root, &input("Edit", None)).unwrap();
        write(root, "src/a.rs", "fn a() { 3 }\n");
        let claude_one = turn_record(root, "conv-1", None).unwrap().id;
        start_turn(root, &input("Edit", None)).unwrap();
        write(root, "src/a.rs", "fn a() { 4 }\n");
        let claude_two = turn_record(root, "conv-1", None).unwrap().id;
        assert_ne!(claude_one, claude_two);
        assert_ne!(claude_one, cursor_two);
    }

    #[test]
    fn t6_no_snapshot_means_no_record() {
        let dir = repo();
        let root = dir.path();
        write(root, "src/a.rs", "fn a() { 1 }\n");
        assert_eq!(turn_record(root, "conv-1", None), None);
        start_turn(root, &input("Edit", Some("g1"))).unwrap();
        write(root, "src/a.rs", "fn a() { 2 }\n");
        assert_eq!(turn_record(root, "other-conversation", None), None);
    }

    #[tokio::test]
    async fn a_turn_that_changed_nothing_is_recorded_unless_chat_turns_are_off() {
        let dir = repo();
        let root = dir.path();
        drop(ax_core::Ax::init(root).await.unwrap());
        start_turn(root, &input("Why is the cache keyed by path?", Some("g1"))).unwrap();
        let id = end_turn(
            root,
            "conv-1",
            Some("Because paths are stable.".into()),
            NOW,
        )
        .await
        .expect("a chat turn is a turn");
        let ax = ax_core::Ax::open(root).await.unwrap();
        let memory = ax_memory::get(ax.db_pool(), &id).await.unwrap().unwrap();
        assert_eq!(memory.title, "Why is the cache keyed by path?");
        assert!(
            memory.body.contains("Because paths are stable."),
            "{}",
            memory.body
        );
        assert!(memory.files.is_empty());
        drop(ax);

        write(root, "ax.json", r#"{ "memory": { "chatTurns": false } }"#);
        start_turn(root, &input("Another question", Some("g2"))).unwrap();
        // ax.json itself is new here, so look at the record of a turn without changes only.
        let end = TurnEnd {
            turn: "g2".into(),
            record: None,
            commits: Vec::new(),
            prompt: "Another question".into(),
            outcome: None,
            branch: String::new(),
        };
        assert!(chat_record(root, "conv-1", &end, None).is_none());
    }

    #[tokio::test]
    async fn t7_per_turn_false_in_ax_json_disables_both_hooks() {
        let dir = repo();
        let root = dir.path();
        drop(ax_core::Ax::init(root).await.unwrap());
        start_turn(root, &input("Edit", Some("g1"))).unwrap();
        write(root, "src/a.rs", "fn a() { 1 }\n");
        write(root, "ax.json", r#"{ "memory": { "perTurn": false } }"#);

        assert_eq!(end_turn(root, "conv-1", None, NOW).await, None);
        std::fs::remove_dir_all(root.join(".ax/turns")).unwrap();
        assert_eq!(start_turn(root, &input("Edit", Some("g2"))), None);
        assert!(!root.join(".ax/turns").exists());
    }

    #[test]
    fn per_turn_true_or_other_ax_json_keeps_it_on() {
        let dir = repo();
        let root = dir.path();
        write(
            root,
            "ax.json",
            r#"{ "memory": { "perTurn": true }, "members": [] }"#,
        );
        start_turn(root, &input("Edit", Some("g1"))).unwrap();
        write(root, "src/a.rs", "fn a() { 1 }\n");
        assert!(turn_record(root, "conv-1", None).is_some());
    }

    #[test]
    fn t12_secret_in_the_prompt_never_reaches_disk_or_the_record() {
        let dir = repo();
        let root = dir.path();
        let key = "sk-abcdefghijklmnopqrstuvwx1234";
        start_turn(
            root,
            &input(&format!("Use key {key} for the client"), Some("g1")),
        )
        .unwrap();
        for entry in std::fs::read_dir(root.join(".ax/turns")).unwrap() {
            let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
            assert!(!text.contains(key), "snapshot leaked the key");
        }
        write(root, "src/a.rs", "fn a() { 1 }\n");
        let record = turn_record(root, "conv-1", None).unwrap();
        assert!(!record.body.contains(key) && !record.title.contains(key));
        assert!(record.body.contains("[redacted]"), "{}", record.body);
    }

    #[test]
    fn prompt_is_cut_to_4000_characters_and_title_to_80() {
        let dir = repo();
        let root = dir.path();
        let prompt = "word ".repeat(1000);
        start_turn(root, &input(&prompt, Some("g1"))).unwrap();
        write(root, "src/a.rs", "fn a() { 1 }\n");
        let record = turn_record(root, "conv-1", None).unwrap();
        assert_eq!(record.title.chars().count(), 80);
        assert!(record.body.contains(&prompt[..4000]));
        assert!(!record.body.contains(&prompt[..4001]));
    }

    #[test]
    fn a_turn_is_titled_by_what_the_person_wrote_and_names_its_chat() {
        let dir = repo();
        let root = dir.path();
        let prompt = "<skill-context name=\"deploy\">\nHow to deploy\n</skill-context>\nShip the release notes";
        start_turn(root, &input(prompt, Some("g1"))).unwrap();
        write(root, "src/a.rs", "fn a() { 1 }\n");
        let record = turn_record(root, "conv-1", None).unwrap();
        assert_eq!(record.title, "Ship the release notes");
        assert!(
            record.body.contains("Chat: conv-1, turn "),
            "{}",
            record.body
        );
        assert!(
            record.body.contains("ax durable read --session conv-1"),
            "{}",
            record.body
        );
    }

    #[tokio::test]
    async fn t14_every_folder_keeps_its_chat_without_creating_an_ax_dir() {
        let db = tempfile::tempdir().unwrap();
        let usage = db.path().join("usage.db");
        let _env = crate::test_env::scoped_env(&[("AX_USAGE_DB", usage.as_os_str())]).await;
        // A folder without git or ax: the turn is kept, beside the central store.
        let plain = tempfile::tempdir().unwrap();
        assert_eq!(
            start_turn(plain.path(), &input("Plan the week", Some("g1"))),
            Some(())
        );
        assert!(
            !plain.path().join(".ax").exists(),
            "a plain folder got an .ax dir"
        );
        assert!(db.path().join("turns").is_dir());
        assert_eq!(
            end_turn(plain.path(), "conv-1", Some("ok".into()), NOW).await,
            None
        );
        assert!(!plain.path().join(".ax").exists());

        // An ax project without git still records the chat turn.
        let no_git = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(no_git.path().join(".ax")).unwrap();
        assert_eq!(
            start_turn(no_git.path(), &input("Edit", Some("g1"))),
            Some(())
        );
        assert_eq!(turn_record(no_git.path(), "conv-1", None), None);
    }

    #[test]
    fn a_worktree_turn_is_kept_in_its_main_checkout_with_its_folder() {
        let top = tempfile::tempdir().unwrap();
        let top = top.path().canonicalize().unwrap();
        let main = top.join("main");
        std::fs::create_dir_all(main.join(".git/worktrees/wt")).unwrap();
        std::fs::create_dir_all(main.join(".ax")).unwrap();
        std::fs::write(main.join(".ax/ax.db"), "").unwrap();
        let wt = top.join("wt");
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::write(
            wt.join(".git"),
            format!("gitdir: {}\n", main.join(".git/worktrees/wt").display()),
        )
        .unwrap();
        let place = place_for(&wt);
        assert_eq!(place.store, main);
        assert_eq!(place.work, wt);
        assert_eq!(place.source_dir.as_deref(), Some(wt.to_str().unwrap()));
        // A folder in no project is its own place.
        let lone = top.join("lone");
        std::fs::create_dir_all(&lone).unwrap();
        let place = place_for(&lone);
        assert_eq!(
            (place.store.clone(), place.source_dir),
            (lone.clone(), None)
        );
    }

    #[tokio::test]
    async fn end_turn_saves_the_memory_and_prunes_old_turns() {
        let dir = repo();
        let root = dir.path();
        let ax = ax_core::Ax::init(root).await.unwrap();
        let old = TurnRecord {
            id: "turn-old".into(),
            title: "old".into(),
            body: "old".into(),
            files: vec![],
        };
        ax_memory::save_turn(ax.db_pool(), &old, NOW - 91 * DAY_MS)
            .await
            .unwrap();
        drop(ax);

        start_turn(root, &input("Fix the cache bug", Some("g1"))).unwrap();
        write(root, "src/a.rs", "fn a() { fixed() }\n");
        let id = end_turn(root, "conv-1", None, NOW)
            .await
            .expect("memory written");
        assert_eq!(
            end_turn(root, "conv-1", None, NOW).await.as_deref(),
            Some(id.as_str())
        );

        let ax = ax_core::Ax::open(root).await.unwrap();
        let row = ax_memory::get(ax.db_pool(), &id)
            .await
            .unwrap()
            .expect("saved");
        assert_eq!(row.kind, ax_memory::TURN_KIND);
        assert_eq!(row.files, vec!["src/a.rs".to_string()]);
        let archived = ax_memory::get(ax.db_pool(), "turn-old")
            .await
            .unwrap()
            .expect("old turns are archived");
        assert_eq!(archived.tier, "t3");
        let backups: Vec<_> = std::fs::read_dir(root.join(".ax/backups"))
            .expect("pruned turns are backed up under .ax/backups")
            .collect();
        assert_eq!(backups.len(), 1);
    }

    #[tokio::test]
    async fn ending_the_named_turn_stores_the_redacted_outcome_and_the_file() {
        let dir = repo();
        let root = dir.path();
        drop(ax_core::Ax::init(root).await.unwrap());
        std::fs::create_dir_all(root.join(".ax/turns")).unwrap();
        let db = ax_db::Database::open(&root.join(".ax/ax.db"))
            .await
            .unwrap();
        for (session, id) in [("conv-1", "gen-1"), ("other", "gen-2")] {
            ax_db::hook_turns::record_hook_turn(
                db.pool(),
                &ax_db::hook_turns::HookTurn {
                    project_id: root.display().to_string(),
                    session_id: session.into(),
                    turn_id: id.into(),
                    prompt: "fix".into(),
                },
            )
            .await
            .unwrap();
        }
        db.close().await;

        start_turn(root, &input("Fix the cache bug", Some("gen-1"))).unwrap();
        // Another session's prompt makes it the project's current turn.
        std::fs::write(
            root.join(".ax/turns/current.json"),
            r#"{"session_id":"other","turn_id":"gen-2"}"#,
        )
        .unwrap();
        write(root, "src/a.rs", "fn a() { 1 }\n");
        end_turn(
            root,
            "conv-1",
            Some("use key sk-abcdefghijklmnopqrstuvwx now".into()),
            NOW,
        )
        .await;
        let db = ax_db::Database::open(&root.join(".ax/ax.db"))
            .await
            .unwrap();
        let other: Option<String> =
            sqlx::query_scalar("SELECT outcome FROM agent_turns WHERE id = 'gen-2'")
                .fetch_one(db.pool())
                .await
                .unwrap();
        let row: (String, String) =
            sqlx::query_as("SELECT outcome, files FROM agent_turns WHERE id = 'gen-1'")
                .fetch_one(db.pool())
                .await
                .unwrap();
        db.close().await;
        assert_eq!(other, None);
        assert_eq!(row.0, "use key [redacted] now");
        assert!(row.1.contains("src/a.rs"), "{}", row.1);
    }

    #[tokio::test]
    async fn a_later_session_starting_does_not_lose_the_first_sessions_turn_end() {
        let dir = repo();
        let root = dir.path();
        drop(ax_core::Ax::init(root).await.unwrap());
        let db = ax_db::Database::open(&root.join(".ax/ax.db"))
            .await
            .unwrap();
        for (session, id) in [("conv-1", "gen-a"), ("conv-2", "gen-b")] {
            ax_db::hook_turns::record_hook_turn(
                db.pool(),
                &ax_db::hook_turns::HookTurn {
                    project_id: root.display().to_string(),
                    session_id: session.into(),
                    turn_id: id.into(),
                    prompt: "work".into(),
                },
            )
            .await
            .unwrap();
        }
        db.close().await;

        // Session A starts, then session B starts and becomes current.json.
        start_turn(root, &input("A works", Some("gen-a"))).unwrap();
        let b = HookInput {
            conversation: "conv-2".into(),
            ..input("B works", Some("gen-b"))
        };
        start_turn(root, &b).unwrap();
        write(root, "src/a.rs", "fn a() { by_a() }\n");

        end_turn(root, "conv-1", Some("A is done".into()), NOW).await;

        let db = ax_db::Database::open(&root.join(".ax/ax.db"))
            .await
            .unwrap();
        let a: (Option<String>, Option<String>) =
            sqlx::query_as("SELECT outcome, files FROM agent_turns WHERE id = 'gen-a'")
                .fetch_one(db.pool())
                .await
                .unwrap();
        let b: Option<String> =
            sqlx::query_scalar("SELECT outcome FROM agent_turns WHERE id = 'gen-b'")
                .fetch_one(db.pool())
                .await
                .unwrap();
        db.close().await;
        assert_eq!(a.0.as_deref(), Some("A is done"));
        assert!(a.1.unwrap_or_default().contains("src/a.rs"));
        assert_eq!(b, None);
    }

    #[tokio::test]
    async fn without_a_snapshot_the_turn_end_uses_current_json_for_this_session() {
        let dir = repo();
        let root = dir.path();
        drop(ax_core::Ax::init(root).await.unwrap());
        let db = ax_db::Database::open(&root.join(".ax/ax.db"))
            .await
            .unwrap();
        ax_db::hook_turns::record_hook_turn(
            db.pool(),
            &ax_db::hook_turns::HookTurn {
                project_id: root.display().to_string(),
                session_id: "conv-1".into(),
                turn_id: "gen-1".into(),
                prompt: "work".into(),
            },
        )
        .await
        .unwrap();
        db.close().await;
        std::fs::create_dir_all(root.join(".ax/turns")).unwrap();
        std::fs::write(
            root.join(".ax/turns/current.json"),
            r#"{"session_id":"conv-1","turn_id":"gen-1"}"#,
        )
        .unwrap();

        end_turn(root, "conv-1", Some("done".into()), NOW).await;

        let db = ax_db::Database::open(&root.join(".ax/ax.db"))
            .await
            .unwrap();
        let outcome: Option<String> =
            sqlx::query_scalar("SELECT outcome FROM agent_turns WHERE id = 'gen-1'")
                .fetch_one(db.pool())
                .await
                .unwrap();
        db.close().await;
        assert_eq!(outcome.as_deref(), Some("done"));
    }

    fn reply_input(text: &str) -> HookInput {
        HookInput {
            reply: Some(text.into()),
            ..input("", Some("g1"))
        }
    }

    fn outcome_of(record: &TurnRecord) -> Option<&str> {
        ax_memory::turn_outcome(&record.body)
    }

    #[test]
    fn chat_id_prefers_session_then_conversation_and_skips_blanks() {
        let both = serde_json::json!({ "session_id": "s1", "conversation_id": "c1" });
        assert_eq!(chat_id(&both).as_deref(), Some("s1"));
        let cursor = serde_json::json!({ "session_id": "  ", "conversation_id": " c1 " });
        assert_eq!(chat_id(&cursor).as_deref(), Some("c1"));
        assert_eq!(chat_id(&serde_json::json!({ "generation_id": "g1" })), None);
        assert_eq!(chat_id(&serde_json::Value::Null), None);
    }

    #[test]
    fn parses_cursor_after_agent_response_and_claude_stop_replies() {
        let cursor = serde_json::json!({
            "conversation_id": "c1",
            "generation_id": "g1",
            "hook_event_name": "afterAgentResponse",
            "text": "Fixed the dropdown.",
            "workspace_roots": ["/work/repo"]
        });
        let parsed = parse_input(&cursor).unwrap();
        assert_eq!(parsed.reply.as_deref(), Some("Fixed the dropdown."));
        assert_eq!(parsed.event.as_deref(), Some("afterAgentResponse"));

        let claude = serde_json::json!({
            "session_id": "s1",
            "cwd": "/work/repo",
            "hook_event_name": "Stop",
            "last_assistant_message": "Refactor done."
        });
        let parsed = parse_input(&claude).unwrap();
        assert_eq!(parsed.reply.as_deref(), Some("Refactor done."));
        assert_eq!(parsed.event.as_deref(), Some("Stop"));
    }

    #[test]
    fn o1_cursor_reply_becomes_the_outcome() {
        let dir = repo();
        let root = dir.path();
        start_turn(root, &input("Fix the dropdown", Some("g1"))).unwrap();
        record_response(root, &reply_input("Looking at Settings.tsx first.")).unwrap();
        write(root, "src/a.rs", "fn a() { fixed() }\n");
        record_response(
            root,
            &reply_input("Fixed the dropdown, 11 languages now load."),
        )
        .unwrap();

        let record = turn_record(root, "conv-1", None).unwrap();
        assert!(
            record
                .body
                .ends_with("\n\nOutcome: Fixed the dropdown, 11 languages now load."),
            "{}",
            record.body
        );
        assert_eq!(
            outcome_of(&record),
            Some("Fixed the dropdown, 11 languages now load.")
        );
    }

    #[test]
    fn o2_claude_last_assistant_message_wins_over_the_snapshot() {
        let dir = repo();
        let root = dir.path();
        start_turn(root, &input("Refactor", None)).unwrap();
        record_response(root, &reply_input("older")).unwrap();
        write(root, "src/a.rs", "fn a() { 1 }\n");
        let record = turn_record(root, "conv-1", Some("Refactor done.")).unwrap();
        assert_eq!(outcome_of(&record), Some("Refactor done."));
    }

    #[test]
    fn o3_full_reply_is_kept_up_to_20000_characters() {
        let dir = repo();
        let root = dir.path();
        let medium: String = "abcde ".repeat(1_000);
        start_turn(root, &input("Edit", Some("g1"))).unwrap();
        write(root, "src/a.rs", "fn a() { 1 }\n");
        let record = turn_record(root, "conv-1", Some(&medium)).unwrap();
        assert_eq!(outcome_of(&record), Some(medium.as_str()));

        let huge: String = "x".repeat(25_000);
        let record = turn_record(root, "conv-1", Some(&huge)).unwrap();
        let expected = format!("{}[truncated]", "x".repeat(20_000));
        assert_eq!(outcome_of(&record), Some(expected.as_str()));

        record_response(root, &reply_input(&huge)).unwrap();
        let record = turn_record(root, "conv-1", None).unwrap();
        assert_eq!(outcome_of(&record), Some(expected.as_str()));
    }

    #[test]
    fn o4_secret_in_the_reply_never_reaches_disk_or_the_record() {
        let dir = repo();
        let root = dir.path();
        let token = "ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZ0123";
        start_turn(root, &input("Set up CI", Some("g1"))).unwrap();
        record_response(root, &reply_input(&format!("Use token {token} in CI."))).unwrap();
        for entry in std::fs::read_dir(root.join(".ax/turns")).unwrap() {
            let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
            assert!(!text.contains(token), "snapshot leaked the token");
        }
        write(root, "src/a.rs", "fn a() { 1 }\n");
        let record = turn_record(root, "conv-1", None).unwrap();
        assert_eq!(outcome_of(&record), Some("Use token [redacted] in CI."));

        let record = turn_record(root, "conv-1", Some(&format!("Done with {token}"))).unwrap();
        assert_eq!(outcome_of(&record), Some("Done with [redacted]"));
    }

    #[test]
    fn o5_no_reply_means_no_outcome_section() {
        let dir = repo();
        let root = dir.path();
        start_turn(root, &input("Edit", Some("g1"))).unwrap();
        write(root, "src/a.rs", "fn a() { 1 }\n");
        let record = turn_record(root, "conv-1", None).unwrap();
        assert!(!record.body.contains("Outcome:"), "{}", record.body);
        let record = turn_record(root, "conv-1", Some("")).unwrap();
        assert!(!record.body.contains("Outcome:"), "{}", record.body);
    }

    #[test]
    fn a_prompt_quoting_the_outcome_marker_is_not_an_outcome() {
        let dir = repo();
        let root = dir.path();
        start_turn(root, &input("Paste:\n\nOutcome: fake", Some("g1"))).unwrap();
        write(root, "src/a.rs", "fn a() { 1 }\n");
        let record = turn_record(root, "conv-1", None).unwrap();
        assert_eq!(outcome_of(&record), None, "{}", record.body);
        let record = turn_record(root, "conv-1", Some("real")).unwrap();
        assert_eq!(outcome_of(&record), Some("real"), "{}", record.body);
    }

    #[test]
    fn reply_without_a_snapshot_writes_nothing() {
        let dir = repo();
        let root = dir.path();
        assert_eq!(record_response(root, &reply_input("Hello")), None);
        assert!(!root.join(".ax/turns").exists());
    }

    #[test]
    fn a_new_turn_starts_without_the_previous_reply() {
        let dir = repo();
        let root = dir.path();
        start_turn(root, &input("First", Some("g1"))).unwrap();
        record_response(root, &reply_input("First reply")).unwrap();
        start_turn(root, &input("Second", Some("g2"))).unwrap();
        write(root, "src/a.rs", "fn a() { 2 }\n");
        let record = turn_record(root, "conv-1", None).unwrap();
        assert_eq!(outcome_of(&record), None, "{}", record.body);
    }

    #[tokio::test]
    async fn o6_subagent_stop_does_not_end_the_turn() {
        let dir = repo();
        let root = dir.path();
        drop(ax_core::Ax::init(root).await.unwrap());
        start_turn(root, &input("Refactor", None)).unwrap();
        write(root, "src/a.rs", "fn a() { 1 }\n");
        let payload = |event: &str, reply: &str| {
            serde_json::json!({
                "session_id": "conv-1",
                "cwd": root.to_string_lossy(),
                "hook_event_name": event,
                "last_assistant_message": reply
            })
        };

        end_from_input(&payload("SubagentStop", "Subagent report")).await;
        let ax = ax_core::Ax::open(root).await.unwrap();
        let (rows, _) = ax_memory::list(ax.db_pool(), 50, 0).await.unwrap();
        assert!(
            rows.iter().all(|r| r.kind != ax_memory::TURN_KIND),
            "SubagentStop wrote a turn memory"
        );
        drop(ax);

        end_from_input(&payload("Stop", "Main agent summary")).await;
        let ax = ax_core::Ax::open(root).await.unwrap();
        let (rows, _) = ax_memory::list(ax.db_pool(), 50, 0).await.unwrap();
        let turns: Vec<_> = rows
            .iter()
            .filter(|r| r.kind == ax_memory::TURN_KIND)
            .collect();
        assert_eq!(turns.len(), 1);
        assert_eq!(
            ax_memory::turn_outcome(&turns[0].body),
            Some("Main agent summary")
        );
    }
}

//! What an agent did in the turn of a preflight call, read from its own transcript.
//!
//! The call log only sees ax calls. Most agents read, search and edit with
//! their own tools and answer straight from the preflight, so preflight
//! quality scored from ax calls alone leaves most turns without a score.
//! Claude Code writes every turn to `~/.claude/projects/<folder>/<session>.jsonl`
//! (subagents one folder deeper) with a timestamp on each line. This module
//! finds each preflight in those transcripts (an `ax_preflight` tool call, an
//! `ax preflight` command, or the `UserPromptSubmit` hook that runs it) and
//! keeps what the agent did in that turn: files it read, files it edited,
//! searches, commands and the text it wrote. GitHub Copilot CLI writes each
//! session to `~/.copilot/session-state/<id>/events.jsonl` ([`parse_copilot`]:
//! `user.message` starts a turn, `tool.execution_start` is a tool call with
//! its arguments, `tool.execution_complete` its result, `assistant.message`
//! the text). [`anchors_since`] caches the
//! result per file (path, size and change time), so a later call rereads
//! only transcripts that changed.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::Value;

/// Characters of turn text kept for matching (agent text and tool inputs).
pub const TEXT_MAX: usize = 200_000;

/// What the agent did in one turn.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TurnActivity {
    /// Files the agent read (`Read`, `NotebookRead`, …), as written in the transcript.
    pub read: BTreeSet<String>,
    /// Files the agent edited or wrote.
    pub edited: BTreeSet<String>,
    /// Searches with the agent's own tools (`Grep`, `Glob`): pattern and path.
    pub searches: Vec<String>,
    /// Tool calls of the turn, ax calls included.
    pub tool_calls: i64,
    /// Lowercased agent text and tool inputs of the turn, at most [`TEXT_MAX`] characters.
    pub text: String,
}

impl TurnActivity {
    /// Whether the turn shows anything the agent did.
    pub fn is_empty(&self) -> bool {
        self.tool_calls == 0 && self.text.trim().is_empty()
    }
}

/// One preflight found in a transcript.
#[derive(Debug, Clone)]
pub struct Anchor {
    /// When the preflight ran (the tool call, or the hook's output).
    pub at: i64,
    /// The ax session the call passed (`session` argument), when it did.
    pub session: Option<String>,
    /// The `UserPromptSubmit` hook ran it (not the agent).
    pub hook: bool,
    /// The agent that wrote the transcript.
    pub agent: &'static str,
    pub turn: Arc<TurnActivity>,
    /// What the preflight sent the agent, as the transcript kept it.
    pub inject: Option<Arc<str>>,
}

/// Characters of a preflight reply kept per anchor.
pub const INJECT_MAX: usize = 400_000;

fn capped(text: &str) -> Arc<str> {
    let mut end = text.len().min(INJECT_MAX);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    Arc::from(&text[..end])
}

/// The text of a tool result block: a string or a list of text parts.
fn result_text(block: &Value) -> String {
    match block.get("content") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|p| p.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// A hook's output, or the file it was saved to when it was too large to show.
fn hook_text(content: &str) -> String {
    if let Some(at) = content.find("Full output saved to: ") {
        let rest = &content[at + "Full output saved to: ".len()..];
        let path: String = rest.chars().take_while(|c| !c.is_whitespace()).collect();
        if let Ok(full) = std::fs::read_to_string(path.trim_end_matches(['.', ')'])) {
            return full;
        }
    }
    content.to_string()
}

fn millis(ts: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(ts)
        .ok()
        .map(|t| t.timestamp_millis())
}

fn push_text(out: &mut String, text: &str) {
    if out.len() >= TEXT_MAX {
        return;
    }
    let room = TEXT_MAX - out.len();
    let piece: String = text.chars().take(room).collect();
    out.push_str(&piece.to_lowercase());
    out.push('\n');
}

/// Whether a tool call is a preflight, and the session it passed.
fn preflight_call(name: &str, input: &Value) -> Option<Option<String>> {
    let session = |v: &Value| {
        v.get("session")
            .and_then(Value::as_str)
            .map(str::to_string)
            .filter(|s| !s.is_empty())
    };
    if name.ends_with("ax_preflight") {
        return Some(session(input));
    }
    if input.get("toolName").and_then(Value::as_str) == Some("ax_preflight") {
        return Some(
            input
                .get("arguments")
                .and_then(session)
                .or_else(|| session(input)),
        );
    }
    let command = input.get("command").and_then(Value::as_str).unwrap_or("");
    if command.contains("ax preflight") || command.contains("ax turn begin") {
        let mut words = command.split_whitespace();
        let mut found = None;
        while let Some(w) = words.next() {
            if w == "--session" {
                found = words.next().map(|s| s.trim_matches('"').to_string());
            }
        }
        return Some(found);
    }
    None
}

fn path_of(input: &Value) -> Option<String> {
    [
        "file_path",
        "notebook_path",
        "path",
        "target_file",
        "filePath",
    ]
    .iter()
    .find_map(|k| input.get(*k).and_then(Value::as_str))
    .filter(|p| !p.is_empty())
    .map(str::to_string)
}

/// Record one tool call of the agent.
fn record_tool(turn: &mut TurnActivity, name: &str, input: &Value) {
    turn.tool_calls += 1;
    let lower = name.to_ascii_lowercase();
    let base = lower.rsplit("__").next().unwrap_or(&lower);
    match base {
        "read" | "notebookread" | "read_file" | "view" => {
            if let Some(p) = path_of(input) {
                turn.read.insert(p);
            }
        }
        "edit" | "multiedit" | "write" | "notebookedit" | "str_replace" | "create"
        | "edit_file" | "write_file" | "strreplace" | "search_replace" | "apply_patch" => {
            if let Some(p) = path_of(input) {
                turn.edited.insert(p);
            }
        }
        "grep" | "glob" | "codebase_search" | "grep_search" | "file_search" => {
            let pattern = ["pattern", "query", "glob"]
                .iter()
                .find_map(|k| input.get(*k).and_then(Value::as_str))
                .unwrap_or("");
            let path = path_of(input).unwrap_or_default();
            turn.searches
                .push(format!("{pattern} {path}").trim().to_string());
        }
        _ => {}
    }
    // Tool names and inputs are what the agent did: an edit's new text, a command, a query.
    push_text(&mut turn.text, name);
    push_text(&mut turn.text, &input.to_string());
}

/// A user line that starts a new turn: the person's words, not a tool result.
fn starts_turn(line: &Value) -> bool {
    if line.get("type").and_then(Value::as_str) != Some("user") {
        return false;
    }
    if line.get("isMeta").and_then(Value::as_bool) == Some(true) {
        return false;
    }
    match line.get("message").and_then(|m| m.get("content")) {
        Some(Value::String(_)) => true,
        Some(Value::Array(blocks)) => blocks
            .iter()
            .any(|b| b.get("type").and_then(Value::as_str) == Some("text")),
        _ => false,
    }
}

/// The output of a `UserPromptSubmit` hook that ran a preflight.
fn hook_preflight(line: &Value) -> Option<String> {
    let a = line.get("attachment")?;
    if a.get("hookEvent").and_then(Value::as_str) != Some("UserPromptSubmit") {
        return None;
    }
    let content = match a.get("content") {
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
        None => return None,
    };
    let text = hook_text(&content);
    (text.contains("ax_policy") || text.contains("Ax context") || text.contains("ax_chat"))
        .then_some(text)
}

/// One preflight of the open turn, waiting for the turn to end.
struct Pending {
    at: i64,
    session: Option<String>,
    hook: bool,
    tool_use_id: Option<String>,
    inject: Option<Arc<str>>,
}

/// The preflights of one Claude Code transcript, each with its turn.
pub fn parse_claude(text: &str) -> Vec<Anchor> {
    let mut out = Vec::new();
    // Anchors of the open turn, waiting for the turn to end.
    let mut open: Vec<Pending> = Vec::new();
    let mut turn = TurnActivity::default();
    let close = |open: &mut Vec<Pending>, turn: &mut TurnActivity, out: &mut Vec<Anchor>| {
        if open.is_empty() {
            *turn = TurnActivity::default();
            return;
        }
        let shared = Arc::new(std::mem::take(turn));
        for p in open.drain(..) {
            out.push(Anchor {
                at: p.at,
                session: p.session,
                hook: p.hook,
                agent: "claude",
                turn: Arc::clone(&shared),
                inject: p.inject,
            });
        }
    };
    for raw in text.lines() {
        if raw.trim().is_empty() {
            continue;
        }
        let Ok(line) = serde_json::from_str::<Value>(raw) else {
            continue;
        };
        let at = line
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(millis);
        if starts_turn(&line) {
            close(&mut open, &mut turn, &mut out);
            continue;
        }
        if let Some(text) = hook_preflight(&line) {
            if let Some(at) = at {
                open.push(Pending {
                    at,
                    session: None,
                    hook: true,
                    tool_use_id: None,
                    inject: Some(capped(&text)),
                });
            }
            continue;
        }
        if line.get("type").and_then(Value::as_str) == Some("user") {
            // A tool result: the reply of a preflight of this turn.
            if let Some(Value::Array(blocks)) = line.get("message").and_then(|m| m.get("content")) {
                for block in blocks {
                    let id = block.get("tool_use_id").and_then(Value::as_str);
                    if let Some(p) = open.iter_mut().find(|p| {
                        p.inject.is_none() && p.tool_use_id.as_deref() == id && id.is_some()
                    }) {
                        p.inject = Some(capped(&result_text(block)));
                    }
                }
            }
            continue;
        }
        if line.get("type").and_then(Value::as_str) != Some("assistant") {
            continue;
        }
        let Some(Value::Array(blocks)) = line.get("message").and_then(|m| m.get("content")) else {
            continue;
        };
        for block in blocks {
            match block.get("type").and_then(Value::as_str) {
                Some("text") => {
                    push_text(
                        &mut turn.text,
                        block.get("text").and_then(Value::as_str).unwrap_or(""),
                    );
                }
                Some("tool_use") => {
                    let name = block.get("name").and_then(Value::as_str).unwrap_or("");
                    let input = block.get("input").cloned().unwrap_or(Value::Null);
                    if let (Some(session), Some(at)) = (preflight_call(name, &input), at) {
                        open.push(Pending {
                            at,
                            session,
                            hook: false,
                            tool_use_id: block
                                .get("id")
                                .and_then(Value::as_str)
                                .map(str::to_string),
                            inject: None,
                        });
                        turn.tool_calls += 1;
                        continue;
                    }
                    record_tool(&mut turn, name, &input);
                }
                _ => {}
            }
        }
    }
    close(&mut open, &mut turn, &mut out);
    out
}

/// The preflights of one Copilot CLI `events.jsonl`, each with its turn.
pub fn parse_copilot(text: &str) -> Vec<Anchor> {
    let mut out = Vec::new();
    let mut open: Vec<Pending> = Vec::new();
    let mut turn = TurnActivity::default();
    // Without `tool.execution_start` events (older files) the tool requests of
    // `assistant.message` are the calls.
    let has_starts = text.contains("\"tool.execution_start\"");
    let close = |open: &mut Vec<Pending>, turn: &mut TurnActivity, out: &mut Vec<Anchor>| {
        if open.is_empty() {
            *turn = TurnActivity::default();
            return;
        }
        let shared = Arc::new(std::mem::take(turn));
        for p in open.drain(..) {
            out.push(Anchor {
                at: p.at,
                session: p.session,
                hook: false,
                agent: "copilot-cli",
                turn: Arc::clone(&shared),
                inject: p.inject,
            });
        }
    };
    let call = |open: &mut Vec<Pending>,
                turn: &mut TurnActivity,
                at: Option<i64>,
                id: Option<&str>,
                name: &str,
                input: &Value| {
        if let (Some(session), Some(at)) = (preflight_call(name, input), at) {
            open.push(Pending {
                at,
                session,
                hook: false,
                tool_use_id: id.map(str::to_string),
                inject: None,
            });
            turn.tool_calls += 1;
        } else {
            record_tool(turn, name, input);
        }
    };
    for raw in text.lines() {
        let Ok(line) = serde_json::from_str::<Value>(raw) else {
            continue;
        };
        let kind = line.get("type").and_then(Value::as_str).unwrap_or("");
        let data = line.get("data").unwrap_or(&Value::Null);
        let at = line
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(millis);
        match kind {
            "user.message" => close(&mut open, &mut turn, &mut out),
            "assistant.message" => {
                if let Some(t) = data.get("content").and_then(Value::as_str) {
                    push_text(&mut turn.text, t);
                }
                if !has_starts {
                    for req in data
                        .get("toolRequests")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        let name = req.get("name").and_then(Value::as_str).unwrap_or("");
                        let input = req.get("arguments").cloned().unwrap_or(Value::Null);
                        let id = req.get("toolCallId").and_then(Value::as_str);
                        call(&mut open, &mut turn, at, id, name, &input);
                    }
                }
            }
            "tool.execution_start" => {
                let name = data.get("toolName").and_then(Value::as_str).unwrap_or("");
                let input = data.get("arguments").cloned().unwrap_or(Value::Null);
                let id = data.get("toolCallId").and_then(Value::as_str);
                call(&mut open, &mut turn, at, id, name, &input);
            }
            "tool.execution_complete" => {
                let id = data.get("toolCallId").and_then(Value::as_str);
                if let Some(p) = open
                    .iter_mut()
                    .find(|p| p.inject.is_none() && id.is_some() && p.tool_use_id.as_deref() == id)
                {
                    let result = data.get("result").unwrap_or(&Value::Null);
                    let body = result
                        .get("detailedContent")
                        .or_else(|| result.get("content"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    p.inject = Some(capped(body));
                }
            }
            _ => {}
        }
    }
    close(&mut open, &mut turn, &mut out);
    out
}

/// Every Claude Code transcript under `projects` changed at or after `since`,
/// subagent transcripts included.
fn transcripts(projects: &Path, since: i64) -> Vec<PathBuf> {
    walkdir::WalkDir::new(projects)
        .max_depth(4)
        .into_iter()
        .flatten()
        .filter(|e| e.file_type().is_file())
        .map(|e| e.into_path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("jsonl"))
        .filter(|p| crate::chat_sources::file_stamp(p).is_some_and(|(m, _)| m >= since))
        .collect()
}

type Cache = HashMap<PathBuf, ((i64, i64), Arc<Vec<Anchor>>)>;

fn cache() -> &'static Mutex<Cache> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The `events.jsonl` of every Copilot CLI session under `dir` changed since `since`.
fn copilot_transcripts(dir: &Path, since: i64) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|e| e.path().join("events.jsonl"))
        .filter(|p| crate::chat_sources::file_stamp(p).is_some_and(|(m, _)| m >= since))
        .collect()
}

/// The preflights in the transcripts under `projects` changed since `since`,
/// oldest first. Each file is parsed once per change.
pub fn anchors_in(projects: &Path, since: i64) -> Vec<Anchor> {
    anchors_of(transcripts(projects, since), since, parse_claude)
}

/// [`anchors_in`] for Copilot CLI's `session-state` folder.
pub fn copilot_anchors_in(session_state: &Path, since: i64) -> Vec<Anchor> {
    anchors_of(
        copilot_transcripts(session_state, since),
        since,
        parse_copilot,
    )
}

fn anchors_of(paths: Vec<PathBuf>, since: i64, parse: fn(&str) -> Vec<Anchor>) -> Vec<Anchor> {
    let mut out = Vec::new();
    for path in paths {
        let Some(stamp) = crate::chat_sources::file_stamp(&path) else {
            continue;
        };
        let cached = cache().lock().ok().and_then(|c| {
            c.get(&path)
                .filter(|(s, _)| *s == stamp)
                .map(|(_, a)| Arc::clone(a))
        });
        let anchors = match cached {
            Some(a) => a,
            None => {
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let parsed = Arc::new(
                    if text.contains("preflight") || text.contains("turn begin") {
                        parse(&text)
                    } else {
                        Vec::new()
                    },
                );
                if let Ok(mut c) = cache().lock() {
                    c.insert(path.clone(), (stamp, Arc::clone(&parsed)));
                }
                parsed
            }
        };
        out.extend(anchors.iter().filter(|a| a.at >= since).cloned());
    }
    out.sort_by_key(|a| a.at);
    out
}

/// [`anchors_in`] on this machine's Claude Code folder.
pub fn anchors_since(since: i64) -> Vec<Anchor> {
    // A unit test never reads this machine's own transcripts: a real preflight
    // made while the test ran matched the test's calls by time and gave them
    // that chat's agent. Tests pass transcripts in through [`anchors_in`].
    if cfg!(test) || std::env::var_os("AX_QUALITY_NO_TRANSCRIPTS").is_some() {
        return Vec::new();
    }
    let Some(home) = crate::chat_sources::SourceHome::detect() else {
        return Vec::new();
    };
    let mut out = anchors_in(&home.claude_projects, since);
    out.extend(copilot_anchors_in(
        &crate::chat_sources::copilot_cli::session_state_dir(&home),
        since,
    ));
    out.sort_by_key(|a| a.at);
    out
}

/// A call log row to match: when it ended, how long it ran, its session.
#[derive(Debug, Clone)]
pub struct CallStamp {
    pub id: i64,
    pub at: i64,
    pub duration_ms: i64,
    pub session: Option<String>,
}

/// Pair each call with the transcript preflight that made it: the anchor in
/// `[at - duration - 15 s, at + 5 s]`, one anchor per call, a matching
/// session first, then the nearest in time. Returns call id → anchor index.
pub fn match_calls(calls: &[CallStamp], anchors: &[Anchor]) -> HashMap<i64, usize> {
    let mut taken = vec![false; anchors.len()];
    let mut out = HashMap::new();
    let mut order: Vec<&CallStamp> = calls.iter().collect();
    order.sort_by_key(|c| c.at);
    for call in order {
        let lo = call.at - call.duration_ms.max(0) - 15_000;
        let hi = call.at + 5_000;
        let start = anchors.partition_point(|a| a.at < lo);
        let mut best: Option<(bool, i64, usize)> = None;
        for (i, a) in anchors.iter().enumerate().skip(start) {
            if a.at > hi {
                break;
            }
            if taken[i] {
                continue;
            }
            let same = matches!((&call.session, &a.session), (Some(x), Some(y)) if x == y);
            let differs = matches!((&call.session, &a.session), (Some(x), Some(y)) if x != y);
            if differs {
                continue;
            }
            let key = (!same, (call.at - a.at).abs(), i);
            if best.is_none_or(|b| key < b) {
                best = Some(key);
            }
        }
        if let Some((_, _, i)) = best {
            taken[i] = true;
            out.insert(call.id, i);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(v: Value) -> String {
        v.to_string()
    }

    #[test]
    fn a_turn_keeps_reads_edits_and_text_after_the_preflight() {
        let t = [
            line(serde_json::json!({"type":"user","timestamp":"2026-12-13T10:00:00Z","message":{"content":"fix the trend"}})),
            line(serde_json::json!({"type":"assistant","timestamp":"2026-12-13T10:00:01Z","message":{"content":[
                {"type":"tool_use","id":"tu_1","name":"mcp__ax__ax_preflight","input":{"prompt":"fix","session":"axs_1"}}]}})),
            line(serde_json::json!({"type":"user","timestamp":"2026-12-13T10:00:05Z","message":{"content":[{"type":"tool_result","tool_use_id":"tu_1","content":[{"type":"text","text":"### [CRITICAL] modal-forms"}]}]}})),
            line(serde_json::json!({"type":"assistant","timestamp":"2026-12-13T10:00:06Z","message":{"content":[
                {"type":"text","text":"I follow Modal-Forms here."},
                {"type":"tool_use","name":"Read","input":{"file_path":"/repo/crates/a/src/x.rs"}},
                {"type":"tool_use","name":"Edit","input":{"file_path":"/repo/web/y.tsx","old_string":"a","new_string":"b"}},
                {"type":"tool_use","name":"Grep","input":{"pattern":"trend","path":"/repo/web"}}]}})),
            line(serde_json::json!({"type":"user","timestamp":"2026-12-13T10:05:00Z","message":{"content":"next"}})),
            line(serde_json::json!({"type":"assistant","timestamp":"2026-12-13T10:05:01Z","message":{"content":[
                {"type":"tool_use","name":"Read","input":{"file_path":"/repo/other.rs"}}]}})),
        ]
        .join("\n");
        let anchors = parse_claude(&t);
        assert_eq!(anchors.len(), 1);
        let a = &anchors[0];
        assert_eq!(a.session.as_deref(), Some("axs_1"));
        assert!(!a.hook);
        assert!(a.turn.read.contains("/repo/crates/a/src/x.rs"));
        assert!(
            !a.turn.read.contains("/repo/other.rs"),
            "the next turn is not this one"
        );
        assert!(a.turn.edited.contains("/repo/web/y.tsx"));
        assert_eq!(a.turn.searches, vec!["trend /repo/web".to_string()]);
        assert!(a.turn.text.contains("modal-forms"));
        assert!(
            !a.turn.text.contains("### [critical]"),
            "the preflight reply is not something the agent did"
        );
        assert_eq!(a.inject.as_deref(), Some("### [CRITICAL] modal-forms"));
        assert_eq!(a.turn.tool_calls, 4);
    }

    #[test]
    fn a_hook_preflight_and_a_cli_preflight_share_their_turn() {
        let t = [
            line(serde_json::json!({"type":"user","timestamp":"2026-12-13T10:00:00Z","message":{"content":"go"}})),
            line(serde_json::json!({"type":"attachment","timestamp":"2026-12-13T10:00:02Z","attachment":{"hookEvent":"UserPromptSubmit","content":"<ax_policy note=x>"}})),
            line(serde_json::json!({"type":"assistant","timestamp":"2026-12-13T10:00:03Z","message":{"content":[
                {"type":"tool_use","name":"Bash","input":{"command":"ax preflight --session axs_9 --prompt-stdin"}},
                {"type":"tool_use","name":"Write","input":{"file_path":"/r/z.md","content":"x"}}]}})),
        ]
        .join("\n");
        let anchors = parse_claude(&t);
        assert_eq!(anchors.len(), 2);
        assert!(anchors[0].hook);
        assert_eq!(anchors[1].session.as_deref(), Some("axs_9"));
        assert!(Arc::ptr_eq(&anchors[0].turn, &anchors[1].turn));
        assert!(anchors[0].turn.edited.contains("/r/z.md"));
    }

    #[test]
    fn a_turn_without_a_preflight_gives_no_anchor() {
        let t = line(
            serde_json::json!({"type":"assistant","timestamp":"2026-12-13T10:00:03Z","message":{"content":[
            {"type":"tool_use","name":"Read","input":{"file_path":"/r/a.rs"}}]}}),
        );
        assert!(parse_claude(&t).is_empty());
    }

    fn anchor(at: i64, session: Option<&str>) -> Anchor {
        Anchor {
            at,
            session: session.map(str::to_string),
            hook: false,
            agent: "claude",
            turn: Arc::new(TurnActivity::default()),
            inject: None,
        }
    }

    #[test]
    fn calls_match_the_nearest_free_anchor_in_their_window_and_their_session_first() {
        let anchors = vec![
            anchor(1_000, Some("a")),
            anchor(1_500, Some("b")),
            anchor(100_000, None),
        ];
        let calls = vec![
            CallStamp {
                id: 1,
                at: 2_000,
                duration_ms: 500,
                session: Some("b".into()),
            },
            CallStamp {
                id: 2,
                at: 2_100,
                duration_ms: 500,
                session: None,
            },
            CallStamp {
                id: 3,
                at: 60_000,
                duration_ms: 100,
                session: None,
            },
        ];
        let m = match_calls(&calls, &anchors);
        assert_eq!(
            m.get(&1),
            Some(&1),
            "its own session wins over a nearer one"
        );
        assert_eq!(m.get(&2), Some(&0), "the other call takes the anchor left");
        assert_eq!(m.get(&3), None, "no anchor in its window");
    }

    #[test]
    fn a_call_never_takes_an_anchor_of_another_session() {
        let anchors = vec![anchor(1_000, Some("x"))];
        let calls = vec![CallStamp {
            id: 1,
            at: 1_200,
            duration_ms: 0,
            session: Some("y".into()),
        }];
        assert!(match_calls(&calls, &anchors).is_empty());
    }

    #[test]
    fn a_copilot_session_state_turn_keeps_views_edits_and_the_reply() {
        let t = [
            line(serde_json::json!({"type":"session.start","timestamp":"2026-12-15T10:00:00Z","data":{"context":{"cwd":"/w/app"}}})),
            line(serde_json::json!({"type":"user.message","timestamp":"2026-12-15T10:00:01Z","data":{"content":"fix the footer"}})),
            line(serde_json::json!({"type":"tool.execution_start","timestamp":"2026-12-15T10:00:02Z","data":{"toolCallId":"c1","toolName":"bash","arguments":{"command":"ax preflight --session axs_9 --prompt-stdin"}}})),
            line(serde_json::json!({"type":"tool.execution_complete","timestamp":"2026-12-15T10:00:04Z","data":{"toolCallId":"c1","success":true,"result":{"content":"### [CRITICAL] modal-forms\nUse modals"}}})),
            line(serde_json::json!({"type":"tool.execution_start","timestamp":"2026-12-15T10:00:05Z","data":{"toolCallId":"c2","toolName":"view","arguments":{"path":"/w/app/src/Footer.tsx"}}})),
            line(serde_json::json!({"type":"tool.execution_start","timestamp":"2026-12-15T10:00:06Z","data":{"toolCallId":"c3","toolName":"edit","arguments":{"path":"/w/app/src/Footer.tsx","new_str":"<Modal/>"}}})),
            line(serde_json::json!({"type":"assistant.message","timestamp":"2026-12-15T10:00:07Z","data":{"content":"The footer form now opens in a modal, per modal-forms.","toolRequests":[]}})),
            line(serde_json::json!({"type":"user.message","timestamp":"2026-12-15T10:01:00Z","data":{"content":"thanks"}})),
        ]
        .join("\n");
        let anchors = parse_copilot(&t);
        assert_eq!(anchors.len(), 1);
        let a = &anchors[0];
        assert_eq!(a.agent, "copilot-cli");
        assert_eq!(a.session.as_deref(), Some("axs_9"));
        assert!(a.inject.as_deref().unwrap().contains("modal-forms"));
        assert!(a.turn.read.contains("/w/app/src/Footer.tsx"));
        assert!(a.turn.edited.contains("/w/app/src/Footer.tsx"));
        assert!(a.turn.text.contains("per modal-forms"));
        assert_eq!(a.turn.tool_calls, 3);
    }

    #[test]
    fn copilot_anchors_are_read_from_the_session_state_folder() {
        let dir = tempfile::tempdir().unwrap();
        let s = dir.path().join("sess-1");
        std::fs::create_dir_all(&s).unwrap();
        let t = [
            line(serde_json::json!({"type":"user.message","timestamp":"2026-12-15T10:00:01Z","data":{"content":"go"}})),
            line(serde_json::json!({"type":"assistant.message","timestamp":"2026-12-15T10:00:02Z","data":{"content":"","toolRequests":[{"toolCallId":"m1","name":"ax-ax_preflight","arguments":{"prompt":"go","session":"axs_2"}}]}})),
        ]
        .join("\n");
        std::fs::write(s.join("events.jsonl"), t).unwrap();
        let anchors = copilot_anchors_in(dir.path(), 0);
        assert_eq!(anchors.len(), 1);
        assert_eq!(anchors[0].session.as_deref(), Some("axs_2"));
    }
}

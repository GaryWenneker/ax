//! Project intelligence: what ax keeps of every finished turn, and what it
//! proposes to remember. Everything is in `.ax/intel/` of the project, outside
//! git and per person:
//!
//! ```text
//! .ax/intel/turns.jsonl       one line per finished turn: request, outcome,
//!                             files, commits and a summary ax wrote itself
//! .ax/intel/summaries.jsonl   the better summary of the local answer model,
//!                             written later in the background, by turn id
//! .ax/intel/proposals.jsonl   memories ax proposes; accept, merge or dismiss
//!                             add a line, the newest line of an id wins
//! .ax/intel/features/         one record per feature (a branch): where it
//!                             stands, updated when a turn is kept ([`handoff`])
//! ```
//!
//! The files only grow by appended lines, so two agents that finish at once do
//! not overwrite each other. [`earlier_work_block`] reads them for the
//! preflight block "Earlier work on <topic>".

use std::collections::{HashMap, HashSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::artifacts;
use crate::project_notes;

pub mod actions;
pub(crate) mod checkout;
pub mod handoff;
pub mod rebuild;

/// The folder, relative to the project.
pub const INTEL_DIR: &str = ".ax/intel";
const TURNS_FILE: &str = "turns.jsonl";
const SUMMARIES_FILE: &str = "summaries.jsonl";
const PROPOSALS_FILE: &str = "proposals.jsonl";
/// Characters of an outcome a digest keeps: what is still open or not checked
/// is usually said at its end.
const DIGEST_TEXT_MAX: usize = 4_000;
/// Characters of a request a digest keeps: what an IDE hook keeps of a prompt,
/// so the second half of a long request (often the nuance) is not lost.
const DIGEST_REQUEST_MAX: usize = 4_000;
/// Characters the earlier-work block may use.
pub const EARLIER_WORK_BUDGET_CHARS: usize = 2_400;
/// A request of at least this many characters that is asked again word for
/// word counts once in earlier work.
const REPEAT_MIN_CHARS: usize = 40;
/// Bytes read from the end of `turns.jsonl` for a preflight: recent turns only.
const TAIL_BYTES: u64 = 1024 * 1024;

/// A commit a turn made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DigestCommit {
    pub hash: String,
    #[serde(default)]
    pub subject: String,
}

/// One finished turn, as ax keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnDigest {
    pub turn_id: String,
    pub session_id: String,
    /// The session's title when it was known at the end of the turn.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub session_name: String,
    /// Milliseconds since the epoch.
    pub at_ms: i64,
    pub request: String,
    #[serde(default)]
    pub outcome: String,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub commits: Vec<DigestCommit>,
    /// The summary ax writes itself, always there.
    pub summary: String,
    /// The answer model's summary, filled in when one was written.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model_summary: String,
    /// `hook` (IDE hooks) or `cli` (`ax turn finish`, MCP).
    #[serde(default)]
    pub source: String,
    /// Who sent the request when it was not the person: `Task update` (a
    /// background task reporting), `Agent report`, `Coordinator` (another
    /// session's own note) or `Wake`. Empty when the person asked.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub speaker: String,
    /// The git branch the turn worked on, when the folder was a checkout of one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub branch: String,
    /// The spec the turn was bound to (`specs/<folder>`), when its request,
    /// its files or the turns before it on its branch named one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub spec: String,
    /// The plan under that spec, when the agent named one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub plan: String,
    /// The step of the spec or plan: `phase 2`, `step B.1`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub step: String,
    /// How the turn was bound: `named`, `request`, `files` or `feature`
    /// (see [`handoff::TurnBinding::by`]).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub bound_by: String,
    /// `summary` is a line of the turn that a search found, not the turn's own.
    #[serde(skip)]
    pub excerpt: bool,
}

impl TurnDigest {
    /// Whether the person asked for this turn in their own words.
    pub fn asked_by_person(&self) -> bool {
        self.speaker.is_empty()
    }

    /// Whether the request only reports that something finished (a background
    /// task, another agent): the turn says nothing about a topic by itself.
    pub fn is_notification(&self) -> bool {
        matches!(self.speaker.as_str(), "Task update" | "Agent report")
            || (self.speaker.is_empty() && is_unlabelled_notification(&self.request))
    }

    /// What the turn is about: the request and the answer, or the answer only
    /// when nobody asked in words (a background task that finished, a turn
    /// whose request was not kept).
    /// What the block shows of the turn by itself.
    fn headline_summary(&self) -> String {
        if self.is_notification() || self.request.trim().is_empty() {
            first_sentence(&self.outcome, 240)
        } else {
            self.summary.clone()
        }
    }

    /// How the turn opens: the start of the request and of the answer.
    fn headline(&self) -> String {
        let answer: String = self.outcome.chars().take(320).collect();
        if self.is_notification() || self.request.trim().is_empty() {
            answer
        } else {
            let asked: String = self.request.chars().take(240).collect();
            format!("{asked}\n{answer}")
        }
    }

    fn about(&self) -> String {
        if self.is_notification() || self.request.trim().is_empty() {
            self.outcome.clone()
        } else {
            format!("{}\n{}", self.request, self.outcome)
        }
    }
}

/// A notification from before turns recorded who sent them: the fixed openings
/// a host gives a finished background command or task, a finished agent and
/// an approval of one command.
pub fn is_unlabelled_notification(request: &str) -> bool {
    let r = request.trim_start();
    r.starts_with("Background command \"")
        || r.starts_with("Briefly inform the user about the task result")
        // What ax itself writes as the request of a turn it got no prompt of.
        || (r.starts_with("Agent turn changed ") && r.trim_end().ends_with("file(s)"))
        || r.starts_with("[Subagent hand-back]")
        || r.starts_with("Permission granted for this exact command")
        || (r.starts_with("Agent \"")
            && ["\" finished", "\" is waiting", "\" completed", "\" failed"]
                .iter()
                .any(|end| r.contains(end)))
}

/// What a turn end hands to [`record_turn`].
#[derive(Debug, Clone, Default)]
pub struct TurnEnd {
    pub turn_id: String,
    pub session_id: String,
    pub session_name: String,
    pub request: String,
    pub outcome: String,
    pub files: Vec<String>,
    /// `hash subject` lines, or bare hashes.
    pub commits: Vec<String>,
    pub source: String,
    pub at_ms: i64,
    /// See [`TurnDigest::speaker`]; empty when the person asked.
    pub speaker: String,
    /// See [`TurnDigest::branch`]. Empty: an IDE hook found none; for every
    /// other turn [`on_turn_finished`] reads the branch of the project.
    pub branch: String,
    /// The agent's own turn names no branch and the project's checkout is not
    /// where it worked (a session over the remote server, an imported chat):
    /// the branch checked out here is not taken for it.
    pub elsewhere: bool,
    /// The spec, plan and step the agent itself named for the turn. Empty:
    /// [`record_turn`] tells them from the request, the files and the branch.
    pub spec: String,
    pub plan: String,
    pub step: String,
}

/// A memory ax proposes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Proposal {
    pub id: String,
    /// decision, fix, lesson, convention or preference.
    pub kind: String,
    pub title: String,
    pub body: String,
    /// The trigger name the memory would get.
    #[serde(default)]
    pub trigger: String,
    /// A project note topic, when it belongs to one.
    #[serde(default)]
    pub topic: String,
    #[serde(default)]
    pub turn_id: String,
    #[serde(default)]
    pub session_id: String,
    pub at_ms: i64,
    /// pending, accepted, merged or dismissed.
    pub status: String,
    /// The memory it became (accepted) or the one it was merged into.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub memory_id: String,
    /// Who proposed it: `model`, `agent` or `session-state`.
    #[serde(default)]
    pub origin: String,
    /// Where it was found: for a session-state proposal the vendor, session
    /// and file (`copilot-cli:<session>/checkpoints/003.md`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
}

pub fn intel_dir(root: &Path) -> PathBuf {
    root.join(INTEL_DIR)
}

fn ensure_dir(root: &Path) -> Result<PathBuf, String> {
    let dir = intel_dir(root);
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    let ignore = dir.join(".gitignore");
    if !ignore.exists() {
        let _ = std::fs::write(ignore, "*\n");
    }
    Ok(dir)
}

fn append_line<T: Serialize>(root: &Path, file: &str, value: &T) -> Result<(), String> {
    let dir = ensure_dir(root)?;
    let mut line = serde_json::to_string(value).map_err(|e| e.to_string())?;
    line.push('\n');
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(file))
        .map_err(|e| e.to_string())?;
    // One write per line: appends of a few KB do not interleave.
    f.write_all(line.as_bytes()).map_err(|e| e.to_string())
}

fn read_lines<T: for<'de> Deserialize<'de>>(path: &Path, tail: Option<u64>) -> Vec<T> {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let mut skip_first = false;
    if let Some(tail) = tail {
        if len > tail {
            let _ = f.seek(SeekFrom::Start(len - tail));
            skip_first = true;
        }
    }
    let mut text = String::new();
    let mut bytes = Vec::new();
    if f.read_to_end(&mut bytes).is_err() {
        return Vec::new();
    }
    text.push_str(&String::from_utf8_lossy(&bytes));
    text.lines()
        .skip(usize::from(skip_first))
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn clip(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// `text` within `max` characters, keeping its start and its end: an answer
/// closes with what comes next or the question it asks, and the next prompt
/// ("yes") is about exactly that.
fn clip_middle(text: &str, max: usize) -> String {
    const GAP: &str = "\n…\n";
    let text = text.trim();
    let count = text.chars().count();
    if count <= max {
        return text.to_string();
    }
    let tail = max / 3;
    let head = max.saturating_sub(tail + GAP.chars().count());
    let start: String = text.chars().take(head).collect();
    let end: String = text.chars().skip(count - tail).collect();
    format!("{}{GAP}{}", start.trim_end(), end.trim_start())
}

fn first_line(text: &str) -> &str {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
}

/// The first sentence (or line) of `text`, at most `max` characters.
fn first_sentence(text: &str, max: usize) -> String {
    let line = first_line(text);
    let end = line
        .char_indices()
        .find(|(i, c)| {
            matches!(c, '.' | '!' | '?')
                && line[i + c.len_utf8()..]
                    .chars()
                    .next()
                    .is_none_or(char::is_whitespace)
        })
        .map(|(i, c)| i + c.len_utf8())
        .unwrap_or(line.len());
    clip(&line[..end], max)
}

fn parse_commit(raw: &str) -> Option<DigestCommit> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let (hash, subject) = raw.split_once(char::is_whitespace).unwrap_or((raw, ""));
    Some(DigestCommit {
        hash: hash.chars().take(12).collect(),
        subject: clip(subject, 120),
    })
}

/// Before the last checkpoint in the outcome of a turn ax closed itself.
pub const LAST_CHECKPOINT: &str = "Last checkpoint: ";

/// The summary ax writes without a model: what was asked, what came of it,
/// which files changed and which commits were made.
pub fn deterministic_summary(
    request: &str,
    outcome: &str,
    files: &[String],
    commits: &[DigestCommit],
) -> String {
    let mut out = String::new();
    let end = |s: String| {
        if s.is_empty() || s.ends_with(['.', '!', '?', '…']) {
            s
        } else {
            format!("{s}.")
        }
    };
    let asked = end(first_sentence(request, 140));
    if !asked.is_empty() {
        out.push_str(&format!("Asked: {asked}"));
    }
    // A turn ax closed itself has no outcome of its own, at most a last checkpoint.
    let (label, result) = if outcome.starts_with("Closed by ax") {
        let last = outcome
            .split_once(LAST_CHECKPOINT)
            .map(|(_, note)| clip(note, 200))
            .unwrap_or_default();
        ("Not finished; last checkpoint", end(last))
    } else {
        ("Result", end(first_sentence(outcome, 200)))
    };
    if !result.is_empty() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&format!("{label}: {result}"));
    }
    if !files.is_empty() {
        let shown: Vec<&str> = files.iter().take(3).map(String::as_str).collect();
        let more = files.len().saturating_sub(shown.len());
        out.push_str(&format!(
            " Changed {} file(s): {}{}.",
            files.len(),
            shown.join(", "),
            if more > 0 {
                format!(" and {more} more")
            } else {
                String::new()
            }
        ));
    }
    if !commits.is_empty() {
        let shown: Vec<String> = commits
            .iter()
            .take(2)
            .map(|c| {
                if c.subject.is_empty() {
                    c.hash.chars().take(8).collect()
                } else {
                    format!(
                        "{} {}",
                        c.hash.chars().take(8).collect::<String>(),
                        c.subject
                    )
                }
            })
            .collect();
        out.push_str(&format!(" Commits: {}.", shown.join("; ")));
    }
    out.trim().to_string()
}

/// Keeps a finished turn with its summary. A turn recorded twice (a retried
/// finish, a hook and `ax turn finish` both) is kept once: readers take the
/// newest line of a turn id.
pub fn record_turn(root: &Path, end: TurnEnd) -> Result<TurnDigest, String> {
    if end.turn_id.trim().is_empty() {
        return Err("a turn without an id is not kept".into());
    }
    let request = crate::redact_secrets(&clip(&end.request, DIGEST_REQUEST_MAX));
    let outcome = crate::redact_secrets(&clip_middle(&end.outcome, DIGEST_TEXT_MAX));
    let commits: Vec<DigestCommit> = end.commits.iter().filter_map(|c| parse_commit(c)).collect();
    // ax's own files are not the work of the turn.
    let mut files: Vec<String> = end
        .files
        .iter()
        .filter(|f| !f.starts_with(".ax/") && !f.contains("/.ax/"))
        .cloned()
        .collect();
    files.truncate(50);
    let summary = deterministic_summary(&request, &outcome, &files, &commits);
    let at_ms = if end.at_ms > 0 {
        end.at_ms
    } else {
        chrono::Utc::now().timestamp_millis()
    };
    let branch = clip(&end.branch, 120);
    let binding = if end.spec.trim().is_empty() {
        handoff::binding_for(root, &request, &files, &branch)
    } else {
        Some(handoff::TurnBinding {
            spec: clip(&end.spec, 200),
            plan: clip(&end.plan, 200),
            step: clip(&end.step, 60),
            by: "named".into(),
        })
    }
    .unwrap_or_default();
    let digest = TurnDigest {
        turn_id: end.turn_id,
        session_id: end.session_id,
        session_name: clip(&end.session_name, 120),
        at_ms,
        request,
        outcome,
        files,
        commits,
        summary,
        model_summary: String::new(),
        source: end.source,
        speaker: clip(&end.speaker, 40),
        branch,
        spec: binding.spec,
        plan: binding.plan,
        step: binding.step,
        bound_by: binding.by,
        excerpt: false,
    };
    append_line(root, TURNS_FILE, &digest)?;
    handoff::keep_in_record(root, &digest);
    Ok(digest)
}

/// `hash subject` for bare commit hashes, read with one `git log` call.
fn with_subjects(root: &Path, commits: &[String]) -> Vec<String> {
    let bare: Vec<&str> = commits
        .iter()
        .map(|c| c.trim())
        .filter(|c| !c.is_empty() && !c.contains(char::is_whitespace))
        .collect();
    if bare.is_empty() {
        return commits.to_vec();
    }
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["log", "--no-walk=unsorted", "--format=%h %s"])
        .args(&bare)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    let subjects: Vec<String> = match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout)
            .lines()
            .map(str::to_string)
            .collect(),
        _ => return commits.to_vec(),
    };
    commits
        .iter()
        .map(|c| {
            let c = c.trim();
            subjects
                .iter()
                .find(|s| {
                    let short = s.split_whitespace().next().unwrap_or("");
                    !short.is_empty() && (c.starts_with(short) || short.starts_with(c))
                })
                .map(|s| {
                    let subject = s.split_once(' ').map(|x| x.1).unwrap_or("");
                    format!("{c} {subject}")
                })
                .unwrap_or_else(|| c.to_string())
        })
        .collect()
}

/// The branch `dir` has checked out. `None` outside a git checkout and on a
/// detached HEAD, which names no line of work.
pub fn current_branch(dir: &Path) -> Option<String> {
    // The checkout's own files say it without a git process ([`checkout`]).
    match checkout::Checkout::of(dir).and_then(|c| c.head()) {
        Some(checkout::Head::Branch(name)) => return Some(name),
        Some(checkout::Head::Detached) => return None,
        None => {}
    }
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !name.is_empty() && name != "HEAD").then_some(name)
}

/// The tracked files `dir` has changed against its last commit, at most 200.
/// Empty outside a git checkout.
pub fn changed_files(dir: &Path) -> Vec<String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["diff", "--name-only", "HEAD"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .take(200)
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

/// The end of a turn: keeps it ([`record_turn`], commit subjects read from
/// git) and starts the background summary of the answer model
/// ([`spawn_summarizer`]). Never blocks on the model; errors are only logged.
pub fn on_turn_finished(root: &Path, mut end: TurnEnd) -> Option<TurnDigest> {
    end.commits = with_subjects(root, &end.commits);
    // An IDE hook names the branch of the folder its agent ran in (a worktree
    // has its own); every other turn ran in the project.
    if end.branch.is_empty() && end.source != "hook" && !end.elsewhere {
        end.branch = current_branch(root).unwrap_or_default();
    }
    // The IDE hooks promote durable lines themselves, in the same process.
    let promote_here = end.source != "hook";
    match record_turn(root, end) {
        Ok(digest) => {
            spawn_summarizer(root);
            if promote_here {
                spawn_promoter(root, &digest.turn_id);
            }
            Some(digest)
        }
        Err(error) => {
            tracing::debug!("turn not kept for project intelligence: {error}");
            None
        }
    }
}

/// Starts `ax intel summarize` for this project as a separate process, which
/// writes the answer model's summary and proposals for the newest turns and
/// exits (at once when no answer model is on). Only the `ax` program does
/// this (not tests); `AX_INTEL_MODEL_SUMMARY=0` turns it off, and it is not
/// started while a summarizer of this project runs.
pub fn spawn_summarizer(root: &Path) {
    if std::env::var("AX_INTEL_MODEL_SUMMARY").is_ok_and(|v| v == "0") {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if exe.file_stem().and_then(|s| s.to_str()) != Some("ax") {
        return;
    }
    if intel_dir(root).join("summarize.lock").exists() {
        return;
    }
    let child = std::process::Command::new(exe)
        .args(["intel", "summarize", "--quiet", "--path"])
        .arg(root)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Ok(mut child) = child {
        // Reaped on its own thread, so a long-running server keeps no zombies.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
}

/// Starts `ax intel promote` for this turn as a separate process: it adds the
/// durable lines of the turn (a directive the user stated, approved specs and
/// rules, vault decisions with a trigger) to the topic notes, each with its
/// source, and exits. Only the `ax` program does this; `AX_INTEL_PROMOTE=0`
/// turns it off.
pub fn spawn_promoter(root: &Path, turn_id: &str) {
    if std::env::var("AX_INTEL_PROMOTE").is_ok_and(|v| v == "0") {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if exe.file_stem().and_then(|s| s.to_str()) != Some("ax") {
        return;
    }
    let child = std::process::Command::new(exe)
        .args(["intel", "promote", "--quiet", "--turn", turn_id, "--path"])
        .arg(root)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Ok(mut child) = child {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModelSummary {
    turn_id: String,
    /// The turn's session. Lines written before turns were told apart by
    /// session have none and match on the turn id alone.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    session_id: String,
    summary: String,
    at_ms: i64,
}

/// Stores the answer model's summary of a turn of a session.
pub fn record_model_summary(
    root: &Path,
    session_id: &str,
    turn_id: &str,
    summary: &str,
) -> Result<(), String> {
    let summary = clip(&crate::redact_secrets(summary), 600);
    if summary.is_empty() {
        return Ok(());
    }
    append_line(
        root,
        SUMMARIES_FILE,
        &ModelSummary {
            turn_id: turn_id.to_string(),
            session_id: session_id.to_string(),
            summary,
            at_ms: chrono::Utc::now().timestamp_millis(),
        },
    )
}

/// Turns as readers see them: one per turn of a session, the newest line of
/// it, with the answer model's summary when one was written. An IDE hook
/// numbers the turns of each chat from 1, so a turn is told apart by its
/// session and its id together; the id alone would fold the first turn of
/// every chat into one.
fn merge_digests(root: &Path, raw: Vec<TurnDigest>) -> Vec<TurnDigest> {
    let mut summaries: HashMap<(String, String), String> = HashMap::new();
    for s in read_lines::<ModelSummary>(&intel_dir(root).join(SUMMARIES_FILE), Some(TAIL_BYTES)) {
        summaries.insert((s.session_id, s.turn_id), s.summary);
    }
    let mut by_id: HashMap<(String, String), usize> = HashMap::new();
    let mut out: Vec<TurnDigest> = Vec::new();
    for mut d in raw {
        let key = (d.session_id.clone(), d.turn_id.clone());
        // A summary line from before sessions were recorded has no session.
        let summary = summaries
            .get(&key)
            .or_else(|| summaries.get(&(String::new(), d.turn_id.clone())));
        if let Some(s) = summary {
            d.model_summary = s.clone();
        }
        match by_id.get(&key) {
            Some(&i) => {
                // A later line of the same turn fills in what the earlier one lacked.
                let old = &out[i];
                if d.files.is_empty() {
                    d.files = old.files.clone();
                }
                if d.commits.is_empty() {
                    d.commits = old.commits.clone();
                }
                if d.session_name.is_empty() {
                    d.session_name = old.session_name.clone();
                }
                if d.speaker.is_empty() {
                    d.speaker = old.speaker.clone();
                }
                if d.branch.is_empty() {
                    d.branch = old.branch.clone();
                }
                if d.spec.is_empty() {
                    d.spec = old.spec.clone();
                    d.plan = old.plan.clone();
                    d.step = old.step.clone();
                    d.bound_by = old.bound_by.clone();
                }
                // A hook can end the same turn twice, the second time without
                // the reply: the outcome the first line kept is not lost.
                if d.outcome.trim().is_empty() && d.request == old.request {
                    d.outcome = old.outcome.clone();
                    d.summary = old.summary.clone();
                }
                out[i] = d;
            }
            None => {
                by_id.insert(key, out.len());
                out.push(d);
            }
        }
    }
    out.sort_by_key(|t| std::cmp::Reverse(t.at_ms));
    out
}

/// Recent turns, newest first (the end of the file only).
pub fn recent_turns(root: &Path) -> Vec<TurnDigest> {
    let raw = read_lines(&intel_dir(root).join(TURNS_FILE), Some(TAIL_BYTES));
    merge_digests(root, raw)
}

/// Every kept turn, newest first.
pub fn all_turns(root: &Path) -> Vec<TurnDigest> {
    let raw = read_lines(&intel_dir(root).join(TURNS_FILE), None);
    merge_digests(root, raw)
}

/// The newest turn with this id. Ids from `ax turn` are unique in a project;
/// an IDE hook's are only unique within a chat, so name the session with
/// [`turn_in`] when it is known.
pub fn turn(root: &Path, turn_id: &str) -> Option<TurnDigest> {
    all_turns(root).into_iter().find(|d| d.turn_id == turn_id)
}

/// One turn of one session.
pub fn turn_in(root: &Path, session_id: &str, turn_id: &str) -> Option<TurnDigest> {
    all_turns(root)
        .into_iter()
        .find(|d| d.turn_id == turn_id && d.session_id == session_id)
}

// ---------------------------------------------------------------- proposals

fn proposal_id(title: &str, body: &str) -> String {
    let hash = blake3::hash(format!("{}\n{}", normalize_title(title), body.trim()).as_bytes());
    format!("prop-{}", &hash.to_hex()[..12])
}

/// A title as compared for duplicates: lower case words only.
pub fn normalize_title(title: &str) -> String {
    title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

fn word_set(text: &str) -> std::collections::HashSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .map(str::to_lowercase)
        .collect()
}

/// How alike the words of two texts are (Dice coefficient), 0.0 to 1.0.
pub fn similarity(a: &str, b: &str) -> f32 {
    let (a, b) = (word_set(a), word_set(b));
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    2.0 * a.intersection(&b).count() as f32 / (a.len() + b.len()) as f32
}

/// The same memory: the same trigger, the same title, or nearly the same words.
pub fn is_duplicate(
    a_title: &str,
    a_body: &str,
    a_trigger: &str,
    b_title: &str,
    b_body: &str,
    b_trigger: &str,
) -> bool {
    let (ta, tb) = (normalize_title(a_trigger), normalize_title(b_trigger));
    if !ta.is_empty() && ta == tb {
        return true;
    }
    let (na, nb) = (normalize_title(a_title), normalize_title(b_title));
    if !na.is_empty() && na == nb {
        return true;
    }
    similarity(
        &format!("{a_title} {a_body}"),
        &format!("{b_title} {b_body}"),
    ) >= 0.8
}

/// Every proposal with its newest state, newest first.
pub fn proposals(root: &Path) -> Vec<Proposal> {
    let raw: Vec<Proposal> = read_lines(&intel_dir(root).join(PROPOSALS_FILE), None);
    let mut by_id: HashMap<String, Proposal> = HashMap::new();
    let mut first_at: HashMap<String, i64> = HashMap::new();
    for p in raw {
        first_at.entry(p.id.clone()).or_insert(p.at_ms);
        by_id.insert(p.id.clone(), p);
    }
    let mut out: Vec<Proposal> = by_id
        .into_values()
        .map(|mut p| {
            p.at_ms = first_at.get(&p.id).copied().unwrap_or(p.at_ms);
            p
        })
        .collect();
    out.sort_by(|a, b| b.at_ms.cmp(&a.at_ms).then(a.id.cmp(&b.id)));
    out
}

/// What [`propose`] did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Proposed {
    /// A new pending proposal.
    Added(Proposal),
    /// The same as a proposal that is already there; nothing was added.
    Duplicate(Proposal),
}

/// Adds a proposal, unless one with the same trigger, title or nearly the same
/// words exists (pending, accepted or merged): then that one is returned.
pub fn propose(root: &Path, mut p: Proposal) -> Result<Proposed, String> {
    p.title = clip(&crate::redact_secrets(&p.title), 200);
    p.body = clip(&crate::redact_secrets(&p.body), 2_000);
    if p.title.is_empty() || p.body.is_empty() {
        return Err("a proposal needs a title and a body".into());
    }
    if p.id.is_empty() {
        p.id = proposal_id(&p.title, &p.body);
    }
    if p.at_ms == 0 {
        p.at_ms = chrono::Utc::now().timestamp_millis();
    }
    p.status = "pending".into();
    p.kind = normalize_proposal_kind(&p.kind);
    if !p.topic.is_empty() {
        p.topic = project_notes::topic_slug(&p.topic).unwrap_or_default();
    }
    for old in proposals(root) {
        if old.status != "dismissed"
            && (old.id == p.id
                || is_duplicate(
                    &old.title,
                    &old.body,
                    &old.trigger,
                    &p.title,
                    &p.body,
                    &p.trigger,
                ))
        {
            return Ok(Proposed::Duplicate(old));
        }
    }
    append_line(root, PROPOSALS_FILE, &p)?;
    Ok(Proposed::Added(p))
}

fn normalize_proposal_kind(kind: &str) -> String {
    let kind = kind.trim().to_ascii_lowercase();
    match kind.as_str() {
        "decision" | "fix" | "lesson" | "convention" | "preference" => kind,
        _ => "lesson".into(),
    }
}

/// Sets the state of a proposal: accepted or merged (with the memory id) or dismissed.
pub fn settle(root: &Path, id: &str, status: &str, memory_id: &str) -> Result<Proposal, String> {
    if !matches!(status, "accepted" | "merged" | "dismissed" | "pending") {
        return Err(format!("unknown proposal state {status}"));
    }
    let mut p = proposals(root)
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| format!("no proposal {id}"))?;
    p.status = status.to_string();
    p.memory_id = memory_id.to_string();
    append_line(root, PROPOSALS_FILE, &p)?;
    Ok(p)
}

/// Changes the words of a pending proposal before it is accepted.
pub fn edit_proposal(
    root: &Path,
    id: &str,
    title: Option<&str>,
    body: Option<&str>,
    trigger: Option<&str>,
    topic: Option<&str>,
) -> Result<Proposal, String> {
    let mut p = proposals(root)
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| format!("no proposal {id}"))?;
    if let Some(t) = title.filter(|t| !t.trim().is_empty()) {
        p.title = clip(t, 200);
    }
    if let Some(b) = body.filter(|b| !b.trim().is_empty()) {
        p.body = clip(b, 2_000);
    }
    if let Some(t) = trigger {
        p.trigger = t.trim().to_string();
    }
    if let Some(t) = topic {
        p.topic = if t.trim().is_empty() {
            String::new()
        } else {
            project_notes::topic_slug(t)?
        };
    }
    append_line(root, PROPOSALS_FILE, &p)?;
    Ok(p)
}

// ---------------------------------------------------------------- the model

/// The system prompt of the turn summary. The model answers in a fixed form
/// that [`parse_model_reply`] reads.
pub const SUMMARY_SYSTEM_PROMPT: &str = "You summarize one finished turn of a coding agent for the team's project memory. Write in English. Reply in exactly this form and nothing else:\nSUMMARY: one to three sentences on what was asked, what was done and what is next.\nMEMORY: kind | trigger-name | title | one sentence body\nWrite a MEMORY line only for a decision, fix, lesson, convention or user preference that will matter in later work; at most two. kind is one of decision, fix, lesson, convention, preference. Never include secrets, tokens, passwords or trivia.";

/// The user turn the model gets for a digest.
pub fn model_prompt(d: &TurnDigest) -> String {
    let mut out = format!(
        "Request:\n{}\n\nOutcome:\n{}\n",
        clip(&d.request, 800),
        clip(&d.outcome, 1_000)
    );
    if !d.files.is_empty() {
        out.push_str(&format!(
            "\nFiles changed: {}\n",
            d.files
                .iter()
                .take(10)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    for c in d.commits.iter().take(5) {
        out.push_str(&format!("Commit: {} {}\n", c.hash, c.subject));
    }
    out
}

/// Reads the model's reply: the summary and the proposed memories.
pub fn parse_model_reply(text: &str) -> (String, Vec<Proposal>) {
    let mut summary = Vec::new();
    let mut memories = Vec::new();
    let mut in_summary = false;
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("SUMMARY:") {
            in_summary = true;
            if !rest.trim().is_empty() {
                summary.push(rest.trim().to_string());
            }
        } else if let Some(rest) = line.strip_prefix("MEMORY:") {
            in_summary = false;
            let parts: Vec<&str> = rest.split('|').map(str::trim).collect();
            if parts.len() >= 4 && !parts[2].is_empty() && !parts[3].is_empty() {
                memories.push(Proposal {
                    id: String::new(),
                    kind: normalize_proposal_kind(parts[0]),
                    trigger: parts[1].to_string(),
                    title: parts[2].to_string(),
                    body: parts[3..].join(" | "),
                    topic: String::new(),
                    turn_id: String::new(),
                    session_id: String::new(),
                    at_ms: 0,
                    status: "pending".into(),
                    memory_id: String::new(),
                    origin: "model".into(),
                    source: String::new(),
                });
            }
        } else if in_summary && !line.is_empty() {
            summary.push(line.to_string());
        }
    }
    memories.truncate(2);
    (clip(&summary.join(" "), 600), memories)
}

// ---------------------------------------------------------------- earlier work

/// Words that say nothing about a topic: function words, and the verbs and
/// adverbs every request uses ("maak", "klaar", "please"), Dutch and English.
const STOP: &str = "the and for with that this from into what when how are was were you your can \
will should would make add use all but not have has now then also been being does did done just \
only more most some any its our their them they there here than too very get got let please which \
who whom whose why where about after before again one two yes okay continue \
een het van voor met dat die niet ook nog wat hoe dan dus als maar dit deze hier daar waar wel \
geen naar bij uit aan zijn ben bent waren wordt worden werd heb hebt heeft hebben had kan kun kunt \
kunnen moet moeten mag wil wilt willen zal zou zullen zouden gaan gaat doen doe doet deed gedaan \
maken maakt maak gemaakt krijg krijgt gekregen zie ziet zien laat laten weten weet jij jou jouw \
mij mijn hem haar ons onze zij hun wij jullie alles iets niks niets heel graag even gewoon echt \
helemaal goed klaar totaal sinds steeds straks gelijk nieuwe nieuw wanneer eens elke alle andere \
veel meer over door ervan eruit tot omdat zodat indien enkel vanaf zelf ding dingen zaken werkt \
werken geef gegeven geven staat staan komt komen ging moest nodig zeker natuurlijk misschien prima \
oke breng allebei één beide eerst ruim soort \
merge merged mergen gemerged commit committed push pushed";

fn words(text: &str) -> Vec<String> {
    static SET: std::sync::OnceLock<std::collections::HashSet<&'static str>> =
        std::sync::OnceLock::new();
    let stop = SET.get_or_init(|| STOP.split_whitespace().collect());
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .map(str::to_lowercase)
        .filter(|w| !stop.contains(w.as_str()))
        .collect()
}

/// Words a reply opens with: the prompt answers the turn before it.
const REPLY_OPENERS: &[&str] = &[
    "ja",
    "jawel",
    "yes",
    "yep",
    "nee",
    "no",
    "ok",
    "oke",
    "oké",
    "okay",
    "prima",
    "goed",
    "goedgekeurd",
    "akkoord",
    "gedaan",
    "done",
    "continue",
    "approved",
    "sure",
];
/// Openers of two words.
const REPLY_PHRASES: &[&str] = &["ga door", "ga verder", "go on", "go ahead"];
/// A reply is short; a longer prompt says itself what it is about.
const REPLY_MAX_WORDS: usize = 8;

/// Whether `prompt` only answers the turn before it ("ja", "ga door", "yes,
/// build it"), so that its own words name no topic.
pub fn is_reply(prompt: &str) -> bool {
    let tokens: Vec<String> = prompt
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    if tokens.is_empty() || tokens.len() > REPLY_MAX_WORDS {
        return false;
    }
    let two = tokens.iter().take(2).cloned().collect::<Vec<_>>().join(" ");
    REPLY_OPENERS.contains(&tokens[0].as_str())
        || REPLY_PHRASES.contains(&two.as_str())
        || words(prompt).is_empty()
}

/// Characters of the turn before that a reply inherits.
const INHERIT_MAX_CHARS: usize = 400;

/// What a reply is about: the question the session's last turn closed with,
/// or its last paragraph when it asked none. `None` for a prompt that is no
/// reply, or when the session has no kept turn.
pub fn answered_by(root: &Path, session: &str, prompt: &str) -> Option<String> {
    if session.is_empty() || !is_reply(prompt) {
        return None;
    }
    let last = recent_turns(root)
        .into_iter()
        .find(|d| d.session_id == session && !d.outcome.trim().is_empty())?;
    let lines: Vec<&str> = last
        .outcome
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && *l != "…")
        .collect();
    let line = lines
        .iter()
        .rev()
        .find(|l| l.contains('?'))
        .or(lines.last())?;
    Some(clip(line, INHERIT_MAX_CHARS)).filter(|l| !words(l).is_empty())
}

/// A request as compared for repeats: its words, lower case, one space apart.
fn request_key(request: &str) -> String {
    request
        .split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The sessions that are test runs: one turn, of a request other sessions asked
/// too, that changed and committed nothing. They repeat a question to measure
/// the answer; nobody worked in them.
fn test_runs(turns: &[TurnDigest]) -> std::collections::HashSet<String> {
    let mut count: HashMap<&str, usize> = HashMap::new();
    let mut askers: HashMap<String, std::collections::HashSet<&str>> = HashMap::new();
    for d in turns {
        *count.entry(d.session_id.as_str()).or_default() += 1;
        askers
            .entry(request_key(&d.request))
            .or_default()
            .insert(d.session_id.as_str());
    }
    turns
        .iter()
        .filter(|d| {
            !d.session_id.is_empty()
                && count[d.session_id.as_str()] == 1
                && d.files.is_empty()
                && d.commits.is_empty()
                && askers[&request_key(&d.request)].len() > 1
        })
        .map(|d| d.session_id.clone())
        .collect()
}

/// A text as the search compares it: its words, and the ones long enough to
/// match an inflected form.
struct SearchText {
    words: std::collections::HashSet<String>,
}

impl SearchText {
    fn new(text: &str) -> Self {
        Self {
            words: words(text).into_iter().collect(),
        }
    }

    fn has(&self, word: &str) -> bool {
        self.words.contains(word)
            || (word.len() >= 5
                && self
                    .words
                    .iter()
                    .any(|t| t.len() >= 5 && (t.starts_with(word) || word.starts_with(t.as_str()))))
    }
}

/// A project with fewer turns than this weighs a word as if it had this many:
/// in a small history every word is common.
const SEARCH_MIN_TURNS: usize = 60;
/// One matching word carries a prompt of one word only when it is this rare
/// (in fewer than about one turn in twelve): "bridge" does, "release" does not.
const SEARCH_ONE_WORD: f64 = 2.5;
/// What the matching words of a longer prompt weigh together at least.
const SEARCH_MIN_WEIGHT: f64 = 4.0;
/// The share of the prompt, in weight of the words ever used here, a turn covers
/// at least. A long prompt has everyday words enough to touch any turn.
const SEARCH_COVERS: f64 = 0.45;
/// A turn scoring under this share of the best match is left out.
const SEARCH_NEAR_BEST: f64 = 0.8;
/// A turn that has the words in its headline (what was asked and how the answer
/// opens) is about them; one that has them further down mentions them.
const SEARCH_HEADLINE: f64 = 1.3;
/// How recent a turn is that everyday words in its headline may find: "is the
/// release done" is about the release of these days.
const SEARCH_RECENT_MS: i64 = 3 * 24 * 3600 * 1000;
/// Turns found that way at most.
const SEARCH_RECENT_MAX: usize = 2;

/// The turns `prompt` is about, best first, with whether the best one covers
/// most of the prompt. Words count by how rare they are in the history, so two
/// everyday words are no match. `session` is the chat that asks: its newest
/// turns are in its context already.
fn search_turns(
    turns: Vec<TurnDigest>,
    prompt: &str,
    session: &str,
    max: usize,
) -> (Vec<TurnDigest>, bool) {
    let mut query = words(prompt);
    query.sort();
    query.dedup();
    // A reply says what it wants only when it names two things ("ja, merge en
    // maak een release"); then the headlines decide.
    let reply = is_reply(prompt);
    if query.is_empty() || (reply && query.len() < 2) {
        return (Vec::new(), false);
    }
    let now = turns.first().map_or(0, |d| d.at_ms);
    let runs = test_runs(&turns);
    let mut own = 0usize;
    let docs: Vec<(TurnDigest, SearchText, SearchText)> = turns
        .into_iter()
        .filter(|d| !runs.contains(&d.session_id))
        .filter(|d| {
            if session.is_empty() || d.session_id != session {
                return true;
            }
            own += 1;
            own > IN_CONTEXT_TURNS
        })
        .map(|d| {
            let (text, head) = (SearchText::new(&d.about()), SearchText::new(&d.headline()));
            (d, text, head)
        })
        .collect();
    let total = docs.len().max(SEARCH_MIN_TURNS) as f64 + 1.0;
    let weights: Vec<(String, f64, bool)> = query
        .into_iter()
        .map(|w| {
            let n = docs.iter().filter(|(_, t, _)| t.has(&w)).count();
            (w, (total / (n as f64 + 0.5)).ln(), n > 0)
        })
        .collect();
    let all: f64 = weights.iter().map(|w| w.1).sum();
    let seen: f64 = weights.iter().filter(|w| w.2).map(|w| w.1).sum();
    let known: Vec<&(String, f64, bool)> = weights.iter().filter(|w| w.2).collect();
    // Everyday words: the newest turns that have all of them in the headline.
    let recent: Vec<(f64, TurnDigest)> = docs
        .iter()
        .filter(|(d, _, head)| {
            !known.is_empty()
                && (!reply || known.len() >= 2)
                && 2 * known.len() >= weights.len()
                && now - d.at_ms <= SEARCH_RECENT_MS
                && known.iter().all(|w| head.has(&w.0))
        })
        .take(SEARCH_RECENT_MAX)
        .map(|(d, _, _)| (seen, d.clone()))
        .collect();
    let mut scored: Vec<(f64, TurnDigest)> = docs
        .into_iter()
        .filter(|_| !reply)
        .filter_map(|(d, text, head)| {
            let hits: Vec<f64> = weights
                .iter()
                .filter(|w| w.2 && text.has(&w.0))
                .map(|w| w.1)
                .collect();
            let score: f64 = hits.iter().sum();
            let matches = match hits.len() {
                0 => false,
                // The one word of the prompt, or the only one ever used here.
                1 => {
                    score >= SEARCH_ONE_WORD
                        && (weights.len() == 1 || (known.len() == 1 && head.has(&known[0].0)))
                }
                _ => score >= SEARCH_MIN_WEIGHT && score >= SEARCH_COVERS * seen,
            };
            let headline = weights
                .iter()
                .filter(|w| w.2 && text.has(&w.0))
                .all(|w| head.has(&w.0));
            let score = if headline {
                score * SEARCH_HEADLINE
            } else {
                score
            };
            matches.then_some((score, d))
        })
        .collect();
    if scored.is_empty() {
        scored = recent;
    }
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.at_ms.cmp(&a.1.at_ms)));
    let best = scored.first().map_or(0.0, |s| s.0);
    let close = best > 0.0 && best >= 0.6 * all;
    let mut asked: std::collections::HashSet<String> = std::collections::HashSet::new();
    let named: Vec<String> = weights.into_iter().map(|w| w.0).collect();
    let found = scored
        .into_iter()
        .filter(|(score, _)| *score >= SEARCH_NEAR_BEST * best)
        .filter(|(_, d)| {
            // The same long request sent again is one piece of earlier work.
            let key = request_key(&d.request);
            key.chars().count() < REPEAT_MIN_CHARS || asked.insert(key)
        })
        .take(max)
        .map(|(_, d)| with_readable_summary(d, &named))
        .collect();
    (found, close)
}

/// At most `max` characters of `line`, starting just before the first of
/// `named` in it.
fn around(line: &str, named: &[String], max: usize) -> String {
    if line.chars().count() <= max {
        return line.to_string();
    }
    let lower: Vec<String> = line.split_whitespace().map(str::to_lowercase).collect();
    let first = lower
        .iter()
        .position(|w| named.iter().any(|n| w.contains(n.as_str())))
        .unwrap_or(0)
        .saturating_sub(6);
    let rest = line
        .split_whitespace()
        .skip(first)
        .collect::<Vec<_>>()
        .join(" ");
    let start = if first > 0 { "…" } else { "" };
    clip(&format!("{start}{rest}"), max)
}

/// The turn with a summary that says why it was found. Its own summary opens
/// with the first sentence of the request, which for a relayed message is its
/// envelope and for a reply is "Ja.": then the line with the most of the words
/// asked for takes its place.
fn with_readable_summary(mut d: TurnDigest, named: &[String]) -> TurnDigest {
    let hits = |text: &str| {
        let text = SearchText::new(text);
        named.iter().filter(|w| text.has(w)).count()
    };
    let relayed = d.request.trim_start().starts_with('<');
    if !d.model_summary.is_empty()
        || (!relayed && !is_reply(&d.request) && hits(&d.headline_summary()) > 0)
    {
        return d;
    }
    let mut plain = String::new();
    let mut tag = false;
    for c in d.about().chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            _ if !tag => plain.push(c),
            _ => {}
        }
    }
    // The first of the best lines: `max_by_key` alone keeps the last.
    let best = plain
        .lines()
        .map(|l| l.trim().trim_start_matches(['-', '#', ' ']))
        // A heading or a label is no sentence to show.
        .filter(|l| l.split_whitespace().count() >= 4)
        .map(|l| (hits(l), l))
        .rev()
        .max_by_key(|(n, _)| *n);
    if let Some((n, line)) = best {
        if n > 0 {
            d.summary = around(&line.replace("**", ""), named, 240);
            d.excerpt = true;
        }
    }
    d
}

/// The newest turns of the asking session, which its context still holds.
const IN_CONTEXT_TURNS: usize = 3;

fn overlap(prompt: &[String], text: &str) -> usize {
    let them = word_set(text);
    prompt
        .iter()
        .filter(|w| {
            them.contains(w.as_str())
                || them.iter().any(|t| {
                    t.len() >= 5
                        && w.len() >= 5
                        && (t.starts_with(w.as_str()) || w.starts_with(t.as_str()))
                })
        })
        .count()
}

/// The topics a short prompt fits equally well, when there are two or more:
/// the names of the project notes and artifact topics that share the most
/// words with it. Empty when one topic fits best, or none. A prompt of more
/// than `SHORT_PROMPT_WORDS` words says enough about what it means.
pub fn ambiguous_topics(root: &Path, prompt: &str) -> Vec<String> {
    const SHORT_PROMPT_WORDS: usize = 12;
    if prompt.split_whitespace().count() > SHORT_PROMPT_WORDS {
        return Vec::new();
    }
    let prompt_words = words(prompt);
    if prompt_words.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(usize, String)> = Vec::new();
    for n in project_notes::list(root) {
        let score = overlap(&prompt_words, &n.topic.replace('-', " "));
        if score > 0 {
            scored.push((score, n.topic));
        }
    }
    for a in artifacts::list(root) {
        let score = overlap(&prompt_words, &a.topic.replace('-', " "));
        if score > 0 && !a.topic.is_empty() {
            scored.push((score, a.topic));
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.dedup_by(|a, b| a.1 == b.1);
    let Some(best) = scored.first().map(|s| s.0) else {
        return Vec::new();
    };
    let tied: Vec<String> = scored
        .into_iter()
        .filter(|s| s.0 == best)
        .map(|s| s.1)
        .take(4)
        .collect();
    if tied.len() < 2 {
        Vec::new()
    } else {
        tied
    }
}

/// A decision or other memory the caller found for the block.
#[derive(Debug, Clone, Default, Serialize)]
pub struct BlockMemory {
    pub id: String,
    pub kind: String,
    pub title: String,
}

/// The pieces of the earlier-work block, for AX Admin and tests.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EarlierWork {
    pub topic: String,
    pub turns: Vec<TurnDigest>,
    pub artifacts: Vec<artifacts::ArtifactMeta>,
    pub note: Option<String>,
    pub note_lines: Vec<String>,
    /// The best turn covers most of what the prompt names.
    pub close: bool,
}

/// The topic a prompt is about and what ax kept of it: the best-matching
/// project note (or artifact topic), the turns about it, newest first, and its
/// artifacts. `None` when nothing earlier matches.
pub fn earlier_work(root: &Path, prompt: &str, max_turns: usize) -> Option<EarlierWork> {
    earlier_work_for(root, prompt, "", max_turns)
}

/// [`earlier_work`] for a chat: the turns `session` still has in its context
/// are left out.
pub fn earlier_work_for(
    root: &Path,
    prompt: &str,
    session: &str,
    max_turns: usize,
) -> Option<EarlierWork> {
    let prompt_words = words(prompt);
    if prompt_words.is_empty() || (is_reply(prompt) && prompt_words.len() < 2) {
        return None;
    }
    let notes = project_notes::list(root);
    let arts = artifacts::list(root);
    // The topic: the note or artifact topic whose name the prompt shares most words with.
    let mut topics: Vec<(usize, String)> = Vec::new();
    for n in &notes {
        let score = overlap(&prompt_words, &n.topic.replace('-', " ")) * 2
            + overlap(&prompt_words, &n.description);
        // One word of a description is chance; its name, or two words, is not.
        if score >= 2 {
            topics.push((score, n.topic.clone()));
        }
    }
    for a in &arts {
        if a.topic.is_empty() {
            continue;
        }
        let score = overlap(&prompt_words, &a.topic.replace('-', " ")) * 2;
        if score > 0 {
            topics.push((score, a.topic.clone()));
        }
    }
    topics.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let topic = topics.first().map(|t| t.1.clone()).unwrap_or_default();
    let topic_words = words(&topic.replace('-', " "));

    let recent = recent_turns(root);
    // Turns about the topic as a whole, for a topic the prompt names.
    let runs = test_runs(&recent);
    let on_topic: Vec<TurnDigest> = if topic_words.is_empty() {
        Vec::new()
    } else {
        recent
            .iter()
            .filter(|d| !runs.contains(&d.session_id) && !d.is_notification())
            .filter(|d| session.is_empty() || d.session_id != session)
            .filter(|d| {
                let text = format!("{} {} {}", d.request, d.summary, d.files.join(" "));
                overlap(&topic_words, &text) == topic_words.len()
            })
            .take(max_turns)
            .cloned()
            .collect()
    };
    let (mut turns, close) = search_turns(recent, prompt, session, max_turns);
    for d in on_topic {
        if turns.len() >= max_turns {
            break;
        }
        if !turns
            .iter()
            .any(|t| t.session_id == d.session_id && t.turn_id == d.turn_id)
        {
            turns.push(d);
        }
    }
    turns.sort_by_key(|t| std::cmp::Reverse(t.at_ms));

    let mut topic_arts: Vec<artifacts::ArtifactMeta> = if topic.is_empty() {
        Vec::new()
    } else {
        arts.iter().filter(|a| a.topic == topic).cloned().collect()
    };
    for a in &arts {
        if topic_arts.len() >= 4 {
            break;
        }
        if !topic_arts.iter().any(|t| t.slug == a.slug) && overlap(&prompt_words, &a.title) >= 2 {
            topic_arts.push(a.clone());
        }
    }
    topic_arts.truncate(4);

    let note = notes.iter().find(|n| n.topic == topic);
    let note_lines: Vec<String> = note
        .map(|n| {
            let dated: Vec<String> = n
                .body
                .lines()
                .filter(|l| l.trim_start().starts_with("- 20"))
                .map(|l| l.trim().to_string())
                .collect();
            dated.into_iter().rev().take(3).collect()
        })
        .unwrap_or_default();
    if turns.is_empty() && topic_arts.is_empty() && note.is_none() {
        return None;
    }
    Some(EarlierWork {
        topic: if topic.is_empty() {
            "this request".into()
        } else {
            topic
        },
        turns,
        artifacts: topic_arts,
        note: note.map(|n| n.topic.clone()),
        note_lines,
        close,
    })
}

fn day_of(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%Y-%m-%d")
                .to_string()
        })
        .unwrap_or_default()
}

/// The text of the block, within `budget` characters. `decisions` are the
/// memories the caller found for the topic.
pub fn format_earlier_work(work: &EarlierWork, decisions: &[BlockMemory], budget: usize) -> String {
    let mut out = format!("Earlier work on {}:\n", work.topic);
    let push = |out: &mut String, line: String| -> bool {
        if out.chars().count() + line.chars().count() + 1 > budget {
            return false;
        }
        out.push_str(&line);
        out.push('\n');
        true
    };
    let mut commits: Vec<(String, String)> = Vec::new();
    if !work.turns.is_empty() {
        push(&mut out, "Turns (newest first):".into());
        for d in &work.turns {
            // A notification names no question; what the turn found does.
            let summary = if !d.model_summary.is_empty() {
                d.model_summary.clone()
            } else if d.excerpt {
                d.summary.clone()
            } else if d.is_notification() || d.request.trim().is_empty() {
                format!("Result: {}", first_sentence(&d.outcome, 240))
            } else {
                d.summary.clone()
            };
            let summary = &summary;
            let session = if d.session_name.is_empty() {
                format!("session {}", d.session_id)
            } else {
                format!(
                    "session \"{}\" ({})",
                    clip(&d.session_name, 60),
                    d.session_id
                )
            };
            if !push(
                &mut out,
                format!("- {} {session}: {}", day_of(d.at_ms), clip(summary, 260)),
            ) {
                break;
            }
            for c in &d.commits {
                if !commits.iter().any(|(h, _)| *h == c.hash) {
                    commits.push((c.hash.clone(), c.subject.clone()));
                }
            }
        }
    }
    if !commits.is_empty() {
        let line = commits
            .iter()
            .take(5)
            .map(|(h, s)| format!("{} {}", h.chars().take(8).collect::<String>(), clip(s, 60)))
            .collect::<Vec<_>>()
            .join("; ");
        push(&mut out, format!("Commits: {line}"));
    }
    if !decisions.is_empty() {
        push(&mut out, "Decisions:".into());
        for m in decisions {
            if !push(
                &mut out,
                format!("- {} {} ({})", m.kind, clip(&m.title, 140), m.id),
            ) {
                break;
            }
        }
    }
    if let Some(note) = &work.note {
        let mut line = format!("Note: {note} (ax_project_memory action=get topic={note})");
        if !work.note_lines.is_empty() {
            line.push_str(&format!("; latest: {}", work.note_lines.join(" ")));
        }
        push(&mut out, clip(&line, 500));
    }
    if !work.artifacts.is_empty() {
        push(&mut out, "Artifacts:".into());
        for a in &work.artifacts {
            if !push(
                &mut out,
                format!(
                    "- {} \"{}\" v{} ({}, updated {}): ax_artifact action=get slug={}",
                    a.kind,
                    clip(&a.title, 80),
                    a.latest,
                    a.slug,
                    a.updated.get(..10).unwrap_or(&a.updated),
                    a.slug
                ),
            ) {
                break;
            }
        }
    }
    out.trim_end().to_string()
}

/// The short form a later turn of the same session gets when it already has
/// the full block.
pub fn earlier_work_reminder(work: &EarlierWork) -> String {
    format!(
        "Earlier work on {}: unchanged since an earlier turn of this session ({} turn(s), {} artifact(s)); it is already in your context.",
        work.topic,
        work.turns.len(),
        work.artifacts.len()
    )
}

// ---------------------------------------------------------------- where you left off

/// Characters the block for a new chat may use.
pub const RESUME_BUDGET_CHARS: usize = 4_000;
/// Characters the last turns of one session may use (`resume` with a session).
pub const RESUME_SESSION_BUDGET_CHARS: usize = 8_000;
/// Characters of the block kept for the notes index, so the sessions cannot
/// push it out.
const RESUME_NOTES_CHARS: usize = 500;
/// Topics the notes index of a new chat lists at most.
const RESUME_MAX_NOTES: usize = 12;
/// A session older than this is not where anyone left off.
const RESUME_MAX_AGE_MS: i64 = 14 * 24 * 3600 * 1000;
/// Characters of that outcome the first session of the block shows, and a later one.
const RESUME_ENDED_FIRST: usize = 2_000;
const RESUME_ENDED_LATER: usize = 420;
/// Characters of a request a session carries.
const RESUME_REQUEST_CHARS: usize = 400;
/// Sessions whose turns kept no outcome the block names at most, and the
/// characters they get on top of the block's budget.
const RESUME_MAX_QUIET: usize = 2;
const RESUME_QUIET_CHARS: usize = 600;

/// Which chats got the block, so a chat gets it once.
const RESUME_SHOWN_FILE: &str = "resume-shown.json";

fn resume_shown(root: &Path) -> HashMap<String, i64> {
    std::fs::read_to_string(intel_dir(root).join(RESUME_SHOWN_FILE))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

/// Whether `session` is a new chat that did not get the block yet; true once,
/// as it is noted. A chat with a kept turn is not new.
pub fn claim_resume(root: &Path, session: &str, now_ms: i64) -> bool {
    if session.is_empty() {
        return false;
    }
    let mut shown = resume_shown(root);
    if shown.contains_key(session) || recent_turns(root).iter().any(|d| d.session_id == session) {
        return false;
    }
    shown.retain(|_, at| now_ms - *at <= RESUME_MAX_AGE_MS);
    shown.insert(session.to_string(), now_ms);
    let Ok(dir) = ensure_dir(root) else {
        return false;
    };
    serde_json::to_string(&shown)
        .ok()
        .is_some_and(|raw| std::fs::write(dir.join(RESUME_SHOWN_FILE), raw).is_ok())
}

/// Whether a chat got the block within the last `within_ms`: the prompt hook
/// sends it just before the agent's own first preflight, which knows the chat
/// by another id.
pub fn resume_shown_within(root: &Path, now_ms: i64, within_ms: i64) -> bool {
    resume_shown(root)
        .values()
        .any(|at| (0..=within_ms).contains(&(now_ms - *at)))
}

/// Now, in milliseconds since the epoch: the time [`resume`] measures age from.
pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// `text` on one line: every run of whitespace is one space. At most `max`
/// characters.
fn one_line(text: &str, max: usize) -> String {
    clip(&text.split_whitespace().collect::<Vec<_>>().join(" "), max)
}

/// `ms` as a local date and minute: `2026-12-24 15:40`.
pub fn minute_of(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

/// A turn an IDE hook saw start: what `ax turn-hook` writes to `.ax/turns`
/// when a prompt is sent. It stays there when the turn never ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartedTurn {
    pub turn_id: String,
    /// The prompt as the agent got it, envelope and all.
    pub prompt: String,
    /// When the file was written.
    pub at_ms: i64,
}

/// The newest turn an IDE hook saw start in `session_id`, ended or not.
pub fn started_turn(root: &Path, session_id: &str) -> Option<StartedTurn> {
    #[derive(Deserialize)]
    struct Snapshot {
        turn: String,
        #[serde(default)]
        prompt: String,
    }
    let name = &blake3::hash(session_id.as_bytes()).to_hex()[..16];
    let path = root.join(".ax/turns").join(format!("{name}.json"));
    let text = std::fs::read_to_string(&path).ok()?;
    let snapshot: Snapshot = serde_json::from_str(&text).ok()?;
    let at_ms = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as i64);
    Some(StartedTurn {
        turn_id: snapshot.turn,
        prompt: snapshot.prompt,
        at_ms,
    })
}

/// What a prompt says and who sent it when that was not the person. The
/// caller passes the reader of the agents' envelopes; this crate has none.
pub type ReadPrompt<'a> = &'a dyn Fn(&str) -> (String, String);

/// A prompt read as it stands, from the person.
pub fn prompt_as_is(prompt: &str) -> (String, String) {
    (prompt.to_string(), String::new())
}

/// A turn of a session before the one it ended with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumeTurn {
    pub turn_id: String,
    /// Who sent the request when that was not the person.
    pub speaker: String,
    pub asked: String,
    pub outcome: String,
    pub at_ms: i64,
}

/// A request a session got that has no outcome: the session stopped there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumeOpen {
    pub turn_id: String,
    /// Who sent it when that was not the person.
    pub speaker: String,
    pub request: String,
    pub at_ms: i64,
}

/// One earlier session of the project, as a new chat gets it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumeSession {
    pub session_id: String,
    pub session_name: String,
    /// When its newest turn ended.
    pub at_ms: i64,
    pub turns: usize,
    /// Where it ended: the first sentence of its newest outcome.
    pub last: String,
    /// Its newest outcome, on one line: what is done, what is not checked and
    /// what waits are in the sentences after the first.
    pub ended: String,
    /// The turn that outcome belongs to.
    pub ended_turn: String,
    /// The turns before that one that left an outcome, newest first, at most
    /// three: how the session got where it ended.
    pub before: Vec<ResumeTurn>,
    /// What the person asked last, newest first: the session's own name is
    /// only its first prompt.
    pub asked: Vec<String>,
    /// A request newer than that outcome that got none.
    pub open: Option<ResumeOpen>,
    /// The branches it worked on, newest first.
    pub branches: Vec<String>,
    /// The files it changed, newest first, and how many in all.
    pub files: Vec<String>,
    pub file_count: usize,
    /// The commits it made, newest first, and how many in all.
    pub commits: Vec<DigestCommit>,
    pub commit_count: usize,
    /// It worked on the branch the new chat is on.
    pub same_branch: bool,
    /// How many of the files that are changed now it changed too.
    pub shared_files: usize,
}

/// What a new chat gets before its prompt says anything: the sessions of this
/// project that ended most recently, the ones on the current branch first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Resume {
    pub branch: String,
    pub sessions: Vec<ResumeSession>,
    /// Sessions of two or more turns whose turns kept no outcome (their hook
    /// passed no reply), newest first, at most two. They take no place among
    /// `sessions`: what was asked of them is all that is known.
    pub quiet: Vec<ResumeSession>,
    /// The index of the project's notes: every topic with its one line. A new
    /// chat sees what is kept and opens the note it needs, whatever words its
    /// prompt uses.
    pub notes: Vec<(String, String)>,
    /// The feature the chat starts on, when its branch or its prompt tells
    /// one: its handoff leads the block.
    pub feature: Option<handoff::ChatFeature>,
    /// The other features under way, one line each.
    pub open_features: Vec<handoff::FeatureHandoff>,
    /// The sessions among `sessions` that are about what the prompt asks.
    pub about_prompt: usize,
    /// How many sessions at the top get the room of a first one: two when a
    /// session about the prompt stands before the newest.
    pub lead: usize,
}

/// Each value once, in the order given, at most `max`; and how many there are.
fn distinct<T: Clone + PartialEq>(all: impl Iterator<Item = T>, max: usize) -> (Vec<T>, usize) {
    let mut seen: Vec<T> = Vec::new();
    for v in all {
        if !seen.contains(&v) {
            seen.push(v);
        }
    }
    let count = seen.len();
    seen.truncate(max);
    (seen, count)
}

/// The request of `session_id` that has no outcome, when its newest turn is
/// one: a kept turn that ended without an outcome, or a turn an IDE hook saw
/// start and never saw end. `list` is the session's kept turns, newest first.
fn open_request(
    root: &Path,
    session_id: &str,
    list: &[&TurnDigest],
    read: ReadPrompt,
) -> Option<ResumeOpen> {
    let newest = list.first()?;
    if let Some(started) = started_turn(root, session_id) {
        let kept = list.iter().any(|d| d.turn_id == started.turn_id);
        if !kept && started.at_ms >= newest.at_ms && !started.prompt.trim().is_empty() {
            let (text, speaker) = read(&started.prompt);
            return Some(ResumeOpen {
                turn_id: started.turn_id,
                speaker,
                request: one_line(&crate::redact_secrets(&text), RESUME_REQUEST_CHARS),
                at_ms: started.at_ms,
            });
        }
    }
    let without_outcome =
        newest.outcome.trim().is_empty() || newest.outcome.starts_with("Closed by ax");
    (without_outcome && !newest.request.trim().is_empty()).then(|| ResumeOpen {
        turn_id: newest.turn_id.clone(),
        speaker: newest.speaker.clone(),
        request: one_line(&newest.request, RESUME_REQUEST_CHARS),
        at_ms: newest.at_ms,
    })
}

/// Where work in this project was left: at most `max` sessions other than
/// `current_session`: first the ones that worked on `branch` or changed one of
/// `files` (the files that are changed now), then the newest.
/// A session that is one turn of a request other sessions asked too (a test
/// run that repeats its questions) is no work to pick up, nor is a session
/// whose turns left no outcome. `now_ms` is the time to measure age from;
/// `read` reads the prompt of a turn that never ended.
pub fn resume(
    root: &Path,
    branch: &str,
    files: &[String],
    current_session: &str,
    max: usize,
    now_ms: i64,
    read: ReadPrompt,
) -> Option<Resume> {
    resume_for(root, branch, files, current_session, max, now_ms, read, "")
}

/// A session is about a prompt when it has this share of the prompt's words,
/// weighted by how rare each is among the sessions, and at least
/// [`ABOUT_WORDS`] of them.
const ABOUT_SHARE: f64 = 0.5;
const ABOUT_WORDS: usize = 3;
/// A session about the prompt goes before the newest one only when the
/// newest has at most this part of its share: the newest session is where a
/// new chat most often goes on, so it keeps its place against a near match.
const ABOUT_OVER_NEWEST: f64 = 0.5;
/// The newest turns of a session whose words count for what it is about.
const ABOUT_TURNS: usize = 8;

/// How much of what `prompt` asks each session is about: the share of the
/// prompt's words it has, weighted by how rare each is among the sessions,
/// and how many of them. Empty for a reply ("yes", "go on"), for a host's own
/// message (a finished background task, an approved command) and for a prompt
/// of fewer than three words of its own: those name nothing.
fn about_prompt(
    prompt: &str,
    by_session: &HashMap<String, Vec<&TurnDigest>>,
) -> HashMap<String, (f64, usize)> {
    let wanted: HashSet<String> = words(prompt).into_iter().collect();
    // What a host says when a background task finished or a command was
    // approved is not what the chat is about: its words are the host's.
    if is_reply(prompt) || is_unlabelled_notification(prompt) || wanted.len() < ABOUT_WORDS {
        return HashMap::new();
    }
    let texts: HashMap<&String, HashSet<String>> = by_session
        .iter()
        .map(|(id, list)| {
            let mut text = String::new();
            for d in list.iter().take(ABOUT_TURNS) {
                text.push_str(&d.request);
                text.push(' ');
                text.push_str(&d.outcome);
                text.push(' ');
                text.push_str(&d.branch.replace(['/', '-', '_'], " "));
                text.push(' ');
                for f in &d.files {
                    text.push_str(&f.replace(['/', '-', '_', '.'], " "));
                    text.push(' ');
                }
            }
            (id, words(&text).into_iter().collect())
        })
        .collect();
    let n = texts.len().max(1) as f64;
    let weight = |w: &String| {
        let df = texts.values().filter(|set| set.contains(w)).count() as f64;
        (1.0 + n / (1.0 + df)).ln()
    };
    let all: f64 = wanted.iter().map(weight).sum();
    if all <= 0.0 {
        return HashMap::new();
    }
    texts
        .iter()
        .map(|(id, set)| {
            let shared: Vec<&String> = wanted.iter().filter(|w| set.contains(*w)).collect();
            let share = shared.iter().map(|w| weight(w)).sum::<f64>() / all;
            ((*id).clone(), (share, shared.len()))
        })
        .collect()
}

/// [`resume`] for a chat whose first prompt is `prompt`: the sessions near
/// this work first, then the ones that are about what the prompt asks, then
/// the newest. When the chat's branch or its prompt tells the feature it
/// starts on, that feature's handoff leads ([`handoff::chat_feature`]).
#[allow(clippy::too_many_arguments)]
pub fn resume_for(
    root: &Path,
    branch: &str,
    files: &[String],
    current_session: &str,
    max: usize,
    now_ms: i64,
    read: ReadPrompt,
    prompt: &str,
) -> Option<Resume> {
    let turns: Vec<TurnDigest> = recent_turns(root)
        .into_iter()
        .filter(|d| now_ms - d.at_ms <= RESUME_MAX_AGE_MS)
        .collect();
    let runs = test_runs(&turns);
    // Newest first, so a session's first digest here is its newest turn.
    let mut order: Vec<String> = Vec::new();
    let mut by_session: HashMap<String, Vec<&TurnDigest>> = HashMap::new();
    for d in &turns {
        if d.session_id.is_empty() || d.session_id == current_session {
            continue;
        }
        let list = by_session.entry(d.session_id.clone()).or_default();
        if list.is_empty() {
            order.push(d.session_id.clone());
        }
        list.push(d);
    }
    let mut sessions: Vec<ResumeSession> = order
        .iter()
        .filter_map(|id| {
            let list = &by_session[id];
            if runs.contains(id) {
                return None;
            }
            let ended = list
                .iter()
                .find(|d| !d.outcome.trim().is_empty() && !d.outcome.starts_with("Closed by ax"));
            // A chat of one turn that left no outcome is no work to pick up.
            // A longer one is: its hook kept no reply, but what was asked of
            // it is known.
            if ended.is_none() && list.len() < 2 {
                return None;
            }
            let (said, _) = distinct(
                list.iter()
                    .filter(|d| said_by_person(d) && !d.request.trim().is_empty())
                    .map(|d| one_line(&d.request, RESUME_REQUEST_CHARS)),
                3,
            );
            let (branches, _) = distinct(
                list.iter()
                    .filter(|d| !d.branch.is_empty())
                    .map(|d| d.branch.clone()),
                3,
            );
            let (changed, file_count) =
                distinct(list.iter().flat_map(|d| d.files.iter().cloned()), 6);
            let (commits, commit_count) =
                distinct(list.iter().flat_map(|d| d.commits.iter().cloned()), 4);
            Some(ResumeSession {
                session_id: id.clone(),
                session_name: list
                    .iter()
                    .map(|d| d.session_name.as_str())
                    .find(|n| !n.is_empty())
                    .unwrap_or_default()
                    .to_string(),
                at_ms: list[0].at_ms,
                turns: list.len(),
                last: ended.map_or_else(String::new, |d| first_sentence(&d.outcome, 200)),
                ended: ended.map_or_else(String::new, |d| one_line(&d.outcome, DIGEST_TEXT_MAX)),
                ended_turn: ended.map_or_else(String::new, |d| d.turn_id.clone()),
                before: list
                    .iter()
                    .skip_while(|d| ended.is_some_and(|e| !std::ptr::eq(**d, *e)))
                    .skip(usize::from(ended.is_some()))
                    .filter(|d| {
                        !d.outcome.trim().is_empty() && !d.outcome.starts_with("Closed by ax")
                    })
                    .take(3)
                    .map(|d| ResumeTurn {
                        turn_id: d.turn_id.clone(),
                        speaker: d.speaker.clone(),
                        asked: one_line(&d.request, RESUME_REQUEST_CHARS),
                        outcome: one_line(&d.outcome, DIGEST_TEXT_MAX),
                        at_ms: d.at_ms,
                    })
                    .collect(),
                asked: said,
                open: open_request(root, id, list, read),
                branches,
                files: changed,
                file_count,
                commits,
                commit_count,
                same_branch: !branch.is_empty() && list.iter().any(|d| d.branch == branch),
                shared_files: files
                    .iter()
                    .filter(|f| list.iter().any(|d| d.files.contains(f)))
                    .count(),
            })
        })
        .collect();
    let records = handoff::handoffs(root);
    // Git is only asked for the default branch when there is a feature to tell.
    let default = if records.is_empty() || branch.is_empty() {
        None
    } else {
        handoff::default_branch(root)
    };
    // What this chat did itself is nothing to hand over to it.
    let feature = handoff::chat_feature(default.as_deref(), branch, prompt, &records)
        .map(|f| handoff::ChatFeature {
            handoff: f.handoff.without(current_session),
            by: f.by,
        })
        .filter(|f| f.handoff.last.is_some() || f.handoff.open.is_some());
    // A session that worked on the feature the chat starts on is near this
    // work, as one on the chat's branch is.
    let on_feature: HashSet<&str> = feature
        .iter()
        .flat_map(|f| f.handoff.sessions.iter().map(|s| s.session_id.as_str()))
        .collect();
    let near = |s: &ResumeSession| {
        s.same_branch || s.shared_files > 0 || on_feature.contains(s.session_id.as_str())
    };
    // The sessions about what the prompt asks, when the newest session that
    // is not near this work is clearly less about it: they go before it.
    let shares = about_prompt(prompt, &by_session);
    let share_of = |id: &str| shares.get(id).copied().unwrap_or((0.0, 0));
    let newest_share = sessions
        .iter()
        .find(|s| !near(s) && !s.ended.is_empty())
        .map_or(0.0, |s| share_of(&s.session_id).0);
    let about: HashSet<String> = sessions
        .iter()
        .filter(|s| !near(s) && !s.ended.is_empty())
        .skip(1)
        .filter(|s| {
            let (share, shared) = share_of(&s.session_id);
            share >= ABOUT_SHARE
                && shared >= ABOUT_WORDS
                && newest_share <= ABOUT_OVER_NEWEST * share
        })
        .map(|s| s.session_id.clone())
        .collect();
    // Stable: within "near this work", "about the prompt" and "elsewhere" the
    // newest stays first.
    sessions.sort_by_key(|s| (!near(s), !about.contains(&s.session_id)));
    let (mut sessions, mut quiet): (Vec<ResumeSession>, Vec<ResumeSession>) =
        sessions.into_iter().partition(|s| !s.ended.is_empty());
    sessions.truncate(max);
    quiet.truncate(RESUME_MAX_QUIET);
    let about_prompt = sessions
        .iter()
        .filter(|s| about.contains(&s.session_id))
        .count();
    // The newest session keeps the room of a first one when a session about
    // the prompt was put before it: either can be the one the chat goes on.
    let lead = if sessions
        .first()
        .is_some_and(|s| about.contains(&s.session_id))
    {
        2
    } else {
        1
    };
    // A feature whose last turn is a session of the list is said there.
    let said = |h: &handoff::FeatureHandoff| {
        h.sessions.iter().all(|s| s.session_id == current_session)
            || h.last.as_ref().is_some_and(|l| {
                sessions
                    .iter()
                    .any(|s| s.session_id == l.session_id && s.ended_turn == l.turn_id)
            })
    };
    let open_features: Vec<handoff::FeatureHandoff> = handoff::open_features(
        &records,
        feature.as_ref().map(|f| f.handoff.feature.as_str()),
        now_ms,
    )
    .into_iter()
    .filter(|h| !said(h))
    .collect();
    let notes: Vec<(String, String)> = project_notes::list(root)
        .into_iter()
        .take(RESUME_MAX_NOTES)
        .map(|n| (n.topic, n.description))
        .collect();
    (!sessions.is_empty()
        || !quiet.is_empty()
        || !notes.is_empty()
        || feature.is_some()
        || !open_features.is_empty())
    .then(|| Resume {
        branch: branch.to_string(),
        sessions,
        quiet,
        notes,
        feature,
        open_features,
        about_prompt,
        lead,
    })
}

/// Characters of a whole outcome the vault gives back at most.
const WHOLE_OUTCOME_MAX: usize = 8_000;

/// The whole outcome of a kept turn, from the memory an IDE hook or the CLI
/// writes of every turn: the turns file keeps the start of a long outcome
/// (1,200 characters before 2026.13.15), the vault all of it. `kept` is what
/// the turns file holds: the vault's text is taken only when it starts the
/// same, so a turn id two chats share does not mix their outcomes.
pub async fn whole_outcome(
    pool: &sqlx::SqlitePool,
    session_id: &str,
    turn_id: &str,
    kept: &str,
) -> Option<String> {
    let bodies: Vec<(String,)> = sqlx::query_as(
        "SELECT body FROM memories WHERE session_id = ? AND turn_id = ? AND kind = 'turn'
         ORDER BY created_at DESC LIMIT 5",
    )
    .bind(session_id)
    .bind(turn_id)
    .fetch_all(pool)
    .await
    .ok()?;
    let start: String = one_line(kept.trim_end_matches('…'), usize::MAX)
        .chars()
        .take(160)
        .collect();
    let have = one_line(kept, usize::MAX).chars().count();
    bodies.iter().find_map(|(body,)| {
        let whole = one_line(
            &crate::redact_secrets(crate::turns::turn_outcome(body)?),
            WHOLE_OUTCOME_MAX,
        );
        (!start.is_empty() && whole.starts_with(&start) && whole.chars().count() > have)
            .then_some(whole)
    })
}

/// Gives every session of `resume` the whole of the outcome it ended with,
/// where the vault holds more than the turns file.
pub async fn with_whole_outcomes(pool: &sqlx::SqlitePool, resume: &mut Resume) {
    for s in &mut resume.sessions {
        if let Some(whole) = whole_outcome(pool, &s.session_id, &s.ended_turn, &s.ended).await {
            s.ended = whole;
        }
    }
    if let Some(feature) = resume.feature.as_mut() {
        with_whole_outcome_of_feature(pool, &mut feature.handoff).await;
    }
}

/// The same for the turn a feature ended with.
pub async fn with_whole_outcome_of_feature(
    pool: &sqlx::SqlitePool,
    handoff: &mut handoff::FeatureHandoff,
) {
    if let Some(last) = handoff.last.as_mut() {
        if let Some(whole) =
            whole_outcome(pool, &last.session_id, &last.turn_id, &last.outcome).await
        {
            last.outcome = whole;
        }
    }
}

/// The same for the newest turns of one session.
pub async fn with_whole_outcomes_of(pool: &sqlx::SqlitePool, detail: &mut ResumeDetail) {
    let session = detail.session_id.clone();
    for d in detail.turns.iter_mut().rev().take(2) {
        if let Some(whole) = whole_outcome(pool, &session, &d.turn_id, &d.outcome).await {
            d.outcome = whole;
        }
    }
}

/// Whether the person asked for this turn. A turn kept before turns named
/// their speaker has none: there the agent host's own wording of a finished
/// background task tells it apart.
fn said_by_person(d: &TurnDigest) -> bool {
    d.asked_by_person() && !d.request.starts_with("Background command \"")
}

/// `text` within `max` characters, by leaving out its middle: an outcome
/// opens with where things stand and closes with what is still open, so both
/// ends stay. Three fifths go to the start.
fn clip_middle_line(text: &str, max: usize) -> String {
    const GAP: &str = " […] ";
    let text = text.trim();
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max {
        return text.to_string();
    }
    let room = max.saturating_sub(GAP.chars().count());
    if room < 40 {
        return clip(text, max);
    }
    let head = room * 3 / 5;
    let tail = room - head;
    let start: String = chars[..head].iter().collect();
    let end: String = chars[chars.len() - tail..].iter().collect();
    format!("{}{GAP}{}", start.trim_end(), end.trim_start())
}

/// `line` within `max` characters, its indent and both its ends kept.
fn clip_line(line: &str, max: usize) -> String {
    let indent = line.len() - line.trim_start().len();
    format!(
        "{}{}",
        &line[..indent],
        clip_middle_line(&line[indent..], max.saturating_sub(indent))
    )
}

fn from_speaker(speaker: &str) -> String {
    if speaker.is_empty() {
        String::new()
    } else {
        format!(", from {speaker}")
    }
}

fn files_line(files: &[String], count: usize) -> String {
    let more = count.saturating_sub(files.len());
    format!(
        "Changed {count} file(s): {}{}",
        files.join(", "),
        if more > 0 {
            format!(" and {more} more")
        } else {
            String::new()
        }
    )
}

fn commits_line(commits: &[DigestCommit], count: usize) -> String {
    let shown: Vec<String> = commits
        .iter()
        .map(|c| {
            let hash: String = c.hash.chars().take(8).collect();
            if c.subject.is_empty() {
                hash
            } else {
                format!("{hash} {}", clip(&c.subject, 70))
            }
        })
        .collect();
    let more = count.saturating_sub(commits.len());
    format!(
        "Commits: {}{}",
        shown.join("; "),
        if more > 0 {
            format!(" and {more} more")
        } else {
            String::new()
        }
    )
}

/// The index of the notes, within `budget` characters.
fn format_notes(notes: &[(String, String)], budget: usize) -> String {
    let head = "Project notes kept (read one with ax_project_memory action=get topic=<name>):\n";
    if notes.is_empty() || head.chars().count() >= budget {
        return String::new();
    }
    let mut out = head.to_string();
    for (topic, description) in notes {
        let line = if description.is_empty() {
            format!("- {topic}\n")
        } else {
            format!("- {topic}: {}\n", clip(description, 110))
        };
        if out.chars().count() + line.chars().count() >= budget {
            break;
        }
        out.push_str(&line);
    }
    if out == head {
        String::new()
    } else {
        out
    }
}

/// The lines of one session of the block, before room is given out.
struct SessionLines {
    head: String,
    /// Where it stopped, when a request got no outcome.
    stopped: Option<String>,
    /// How it ended: `(label, outcome)`, the outcome shortened to fit.
    ended: (String, String),
    /// What the person asked last. It keeps its room: a long outcome is
    /// shortened before this line is left out.
    asked: Option<String>,
    /// Lines that are left out when there is no room: the commits, the files.
    more: Vec<String>,
}

impl SessionLines {
    /// Characters the session needs for where it stopped, how it ended and
    /// what the person asked.
    fn need(&self, ended_max: usize) -> usize {
        let line = |l: &Option<String>| l.as_ref().map_or(0, |l| l.chars().count() + 1);
        let ended = self.ended.0.chars().count() + self.ended.1.chars().count().min(ended_max) + 1;
        self.head.chars().count() + line(&self.stopped) + ended + line(&self.asked)
    }

    /// The session within `room` characters; `more` holds the lines of
    /// [`Self::more`] that got room.
    fn render(&self, room: usize, more: &[&String]) -> String {
        let mut out = self.head.clone();
        let mut left = room.saturating_sub(out.chars().count());
        let ended = self.ended.0.chars().count() + self.ended.1.chars().count() + 1;
        // What the person asked keeps its room while how the session ended
        // still gets a line of its own.
        let asked = self.asked.as_ref().filter(|l| {
            l.chars().count() + 1 + ended.min(self.ended.0.chars().count() + 80) <= left
        });
        left -= asked.map_or(0, |l| l.chars().count() + 1);
        if let Some(stopped) = &self.stopped {
            let len = stopped.chars().count() + 1;
            if len + ended <= left {
                out.push_str(stopped);
                out.push('\n');
                left -= len;
            } else {
                // Never more than half of what the session has: how it ended
                // needs the rest.
                let part = len.min(left / 2);
                if part > 40 {
                    out.push_str(&clip_line(stopped, part - 1));
                    out.push('\n');
                    left -= part;
                }
            }
        }
        let label = self.ended.0.chars().count();
        if ended <= left {
            out.push_str(&self.ended.0);
            out.push_str(&self.ended.1);
            out.push('\n');
        } else if left > label + 40 {
            out.push_str(&self.ended.0);
            out.push_str(&clip_middle_line(&self.ended.1, left - label - 1));
            out.push('\n');
        }
        if let Some(line) = asked {
            out.push_str(line);
            out.push('\n');
        }
        for line in more {
            out.push_str(line);
            out.push('\n');
        }
        out
    }
}

/// The text of the block, within `budget` characters. The first session gets
/// the most room: it is the one a new chat most likely goes on with. The notes
/// index keeps a part of the budget of its own.
pub fn format_resume(resume: &Resume, budget: usize) -> String {
    format_resume_with(resume, budget, 0)
}

/// [`format_resume`], and when `depth` is more than nothing the turns before
/// the first session's last one in at most `depth` characters more: for a
/// chat whose prompt asks to go on, so it needs no second call.
pub fn format_resume_with(resume: &Resume, budget: usize, depth: usize) -> String {
    let notes = format_notes(
        &resume.notes,
        budget.min(RESUME_NOTES_CHARS.max(budget / 5)),
    );
    let room = budget.saturating_sub(notes.chars().count());
    let mut out = String::new();
    let open = handoff::format_open_features(&resume.open_features, 400.min(room / 8));
    let mut room = room.saturating_sub(open.chars().count());
    // The feature the chat starts on leads. A feature of several sessions
    // gets its own block, and the session it stopped in is not said twice
    // below it. A feature of one session that stopped where the feature
    // stopped gets a line: that session, first in the list, says the rest.
    let stopped_in = |h: &handoff::FeatureHandoff, s: &ResumeSession| {
        let same = |t: &Option<handoff::HandoffTurn>, turn: &str| {
            t.as_ref()
                .is_some_and(|t| t.session_id == s.session_id && t.turn_id == turn)
        };
        same(&h.last, &s.ended_turn) || s.open.as_ref().is_some_and(|o| same(&h.open, &o.turn_id))
    };
    // A session that went on to something else after the feature does not
    // say where the feature stopped: the feature then gets its own block too.
    let own_block = resume.feature.as_ref().filter(|f| {
        f.handoff.sessions.len() > 1 || !resume.sessions.iter().any(|s| stopped_in(&f.handoff, s))
    });
    if let Some(chat) = &resume.feature {
        if own_block.is_some() {
            let cap = room * 45 / 100;
            let own = handoff::format_chat_feature(chat, cap, 0);
            room = room.saturating_sub(own.chars().count());
            if depth > 0 {
                out.push_str(&handoff::format_chat_feature(chat, cap, depth));
            } else {
                out.push_str(&own);
            }
        } else {
            let line = handoff::format_chat_feature_line(chat);
            room = room.saturating_sub(line.chars().count());
            out.push_str(&line);
        }
    }
    // The turns before go with the feature when it has its own block.
    let depth = if own_block.is_some() { 0 } else { depth };
    let sessions: Vec<&ResumeSession> = resume
        .sessions
        .iter()
        .filter(|s| !own_block.is_some_and(|f| stopped_in(&f.handoff, s)))
        .collect();
    if !sessions.is_empty() || !resume.quiet.is_empty() {
        let foot = "The last turns of one session in full: ax_intel action=resume sessionId=<id> (CLI: ax intel resume --session-id <id>).\n";
        let head = if own_block.is_some() {
            "The other sessions of this project (newest first):\n".to_string()
        } else if resume.feature.is_some() {
            "Where work in this project was left (the session of this feature first):\n".to_string()
        } else if resume.branch.is_empty() {
            "Where work in this project was left (newest first):\n".to_string()
        } else {
            format!(
                "Where work in this project was left (you are on branch {}; sessions on it or on the files changed now first):\n",
                resume.branch
            )
        };
        let room = room.saturating_sub(foot.chars().count() + head.chars().count());
        out.push_str(&head);
        let lines: Vec<SessionLines> = sessions
            .iter()
            .enumerate()
            .map(|(i, s)| session_lines(resume, s, i == 0))
            .collect();
        let lead = resume.lead.max(1);
        let cap = |i: usize| {
            if i < lead {
                RESUME_ENDED_FIRST
            } else {
                RESUME_ENDED_LATER
            }
        };
        // Room by need: the first session counts for four, a later one for
        // two. A session that needs less than its part leaves the rest to
        // the others, so one long outcome is not cut while room stands empty.
        let weight = |i: usize| if i < lead { 4 } else { 2 };
        let mut given: Vec<Option<usize>> = vec![None; lines.len()];
        let mut left = room;
        loop {
            let open: Vec<usize> = (0..lines.len()).filter(|i| given[*i].is_none()).collect();
            let parts: usize = open.iter().map(|i| weight(*i)).sum();
            let fits: Vec<usize> = open
                .iter()
                .copied()
                .filter(|i| lines[*i].need(cap(*i)) <= left * weight(*i) / parts.max(1))
                .collect();
            if fits.is_empty() {
                for i in open {
                    given[i] = Some(left * weight(i) / parts.max(1));
                }
                break;
            }
            for i in fits {
                let need = lines[i].need(cap(i));
                given[i] = Some(need);
                left = left.saturating_sub(need);
            }
            if given.iter().all(Option::is_some) {
                break;
            }
        }
        let used: usize = given.iter().flatten().sum();
        let mut spare = room.saturating_sub(used);
        // What is left goes to the other lines: the commits of every session
        // first, then the files.
        let mut more: Vec<Vec<&String>> = vec![Vec::new(); lines.len()];
        let most = lines.iter().map(|l| l.more.len()).max().unwrap_or(0);
        for kind in 0..most {
            for (i, session) in lines.iter().enumerate() {
                if let Some(line) = session.more.get(kind) {
                    let len = line.chars().count() + 1;
                    if len <= spare {
                        spare -= len;
                        more[i].push(line);
                    }
                }
            }
        }
        for (i, session) in lines.iter().enumerate() {
            let own = given[i].unwrap_or(0);
            // A later session that got too little room to say how it ended
            // is left out, and so are the ones after it.
            if i > 0 && own < session.need(cap(i)) && own < session.head.chars().count() + 60 {
                break;
            }
            let ended_cap = SessionLines {
                head: session.head.clone(),
                stopped: session.stopped.clone(),
                ended: (
                    session.ended.0.clone(),
                    clip_middle_line(&session.ended.1, cap(i)),
                ),
                asked: session.asked.clone(),
                more: Vec::new(),
            };
            out.push_str(&ended_cap.render(own, &more[i]));
            if i == 0 && depth > 0 {
                out.push_str(&before_lines(sessions[0], depth));
            }
        }
        out.push_str(&quiet_lines(resume));
        out.push_str(foot);
    }
    out.push_str(&open);
    out.push_str(&notes);
    out.trim_end().to_string()
}

/// The sessions whose turns kept no outcome, one line each: what they were
/// asked last. Within [`RESUME_QUIET_CHARS`], on top of the block's budget.
fn quiet_lines(resume: &Resume) -> String {
    if resume.quiet.is_empty() {
        return String::new();
    }
    let head = "Sessions whose turns kept no outcome; what they were asked last:\n";
    let mut out = head.to_string();
    for s in &resume.quiet {
        let name = if s.session_name.is_empty() {
            format!("session {}", s.session_id)
        } else {
            format!(
                "session \"{}\" ({})",
                clip(&s.session_name, 40),
                s.session_id
            )
        };
        let stopped = s.open.as_ref().map_or_else(String::new, |open| {
            format!(
                " stopped at (turn {}{}) \"{}\"",
                open.turn_id,
                from_speaker(&open.speaker),
                clip(&open.request, 140)
            )
        });
        // What the person asked, when that is not the request it stopped at.
        let asked = s
            .asked
            .first()
            .filter(|a| {
                s.open
                    .as_ref()
                    .is_none_or(|open| !open.request.starts_with(a.trim_end_matches('…')))
            })
            .map_or_else(String::new, |a| {
                format!("; the person asked last \"{}\"", clip(a, 120))
            });
        let line = format!(
            "- {} {name}, {} turn(s){}:{stopped}{asked}\n",
            day_of(s.at_ms),
            s.turns,
            if s.same_branch { ", this branch" } else { "" }
        );
        if out.chars().count() + line.chars().count() > RESUME_QUIET_CHARS {
            break;
        }
        out.push_str(&line);
    }
    if out == head {
        String::new()
    } else {
        out
    }
}

/// The lines of one session, each whole.
fn session_lines(resume: &Resume, s: &ResumeSession, first: bool) -> SessionLines {
    let name = if s.session_name.is_empty() {
        format!("session {}", s.session_id)
    } else {
        format!(
            "session \"{}\" ({})",
            clip(&s.session_name, 60),
            s.session_id
        )
    };
    let place = match (s.same_branch, s.shared_files) {
        (true, 0) => ", this branch".to_string(),
        (true, n) => format!(", this branch, {n} of the files changed now"),
        (false, 0) => String::new(),
        (false, n) => format!(", {n} of the files changed now"),
    };
    let other: Vec<&str> = s
        .branches
        .iter()
        .map(String::as_str)
        .filter(|b| *b != resume.branch)
        .collect();
    let on = if other.is_empty() {
        String::new()
    } else {
        format!(", on branch {}", other.join(", "))
    };
    let stopped = s.open.as_ref().map(|open| {
        format!(
            "  Stopped at (turn {}{}, no outcome kept): \"{}\"",
            open.turn_id,
            from_speaker(&open.speaker),
            clip(
                &open.request,
                if first { RESUME_REQUEST_CHARS } else { 240 }
            )
        )
    });
    let mut more: Vec<String> = Vec::new();
    let mut asked = None;
    let said: Vec<String> = s
        .asked
        .iter()
        .take(if first { 2 } else { 1 })
        .map(|a| format!("\"{}\"", clip(a, if first { 240 } else { 160 })))
        .collect();
    if !said.is_empty() {
        asked = Some(format!(
            "  The person asked last: {}",
            said.join("; before that ")
        ));
    }
    if s.commit_count > 0 {
        more.push(format!("  {}", commits_line(&s.commits, s.commit_count)));
    }
    if s.file_count > 0 {
        more.push(format!("  {}", files_line(&s.files, s.file_count)));
    }
    SessionLines {
        head: format!(
            "- {} {name}, {} turn(s){place}{on}\n",
            day_of(s.at_ms),
            s.turns
        ),
        stopped,
        ended: (
            format!(
                "  {} (turn {}): ",
                if s.open.is_some() {
                    "Before that it ended"
                } else {
                    "Ended"
                },
                s.ended_turn
            ),
            s.ended.clone(),
        ),
        asked,
        more,
    }
}

/// The turns before the one a session ended with, oldest first, within
/// `budget` characters: the newest of them gets the most.
fn before_lines(s: &ResumeSession, budget: usize) -> String {
    if s.before.is_empty() {
        return String::new();
    }
    let head = "  The turns before that, oldest first:\n";
    let mut blocks: Vec<String> = Vec::new();
    let mut used = head.chars().count();
    for (back, turn) in s.before.iter().enumerate() {
        let room = if back == 0 { 700 } else { 400 };
        let block = format!(
            "    Turn {}{}: asked \"{}\"; outcome: {}\n",
            turn.turn_id,
            from_speaker(&turn.speaker),
            clip_middle_line(&turn.asked, 200),
            clip_middle_line(&turn.outcome, room)
        );
        let len = block.chars().count();
        if used + len > budget {
            break;
        }
        used += len;
        blocks.push(block);
    }
    if blocks.is_empty() {
        return String::new();
    }
    blocks.reverse();
    format!("{head}{}", blocks.concat())
}

/// The last turns of one session, as a chat that goes on with it gets them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumeDetail {
    pub session_id: String,
    pub session_name: String,
    /// Every kept turn of the session.
    pub turn_count: usize,
    /// The newest turns, oldest first.
    pub turns: Vec<TurnDigest>,
    pub open: Option<ResumeOpen>,
}

/// The newest `max` kept turns of the session `id` names: its whole id, or
/// the start of it when one session only starts so. Read from every kept
/// turn, not only the recent ones.
pub fn resume_session(
    root: &Path,
    id: &str,
    max: usize,
    read: ReadPrompt,
) -> Result<ResumeDetail, String> {
    let id = id.trim();
    if id.is_empty() {
        return Err("sessionId is required".into());
    }
    let all = all_turns(root);
    let (matches, _) = distinct(
        all.iter()
            .filter(|d| d.session_id == id || (id.len() >= 6 && d.session_id.starts_with(id)))
            .map(|d| d.session_id.clone()),
        usize::MAX,
    );
    let session_id = match matches.as_slice() {
        [] => return Err(format!("no kept turn of a session {id}")),
        [one] => one.clone(),
        many if many.iter().any(|m| m == id) => id.to_string(),
        many => {
            return Err(format!(
                "{} sessions start with {id}: {}",
                many.len(),
                many.iter().take(5).cloned().collect::<Vec<_>>().join(", ")
            ))
        }
    };
    let list: Vec<&TurnDigest> = all.iter().filter(|d| d.session_id == session_id).collect();
    let open = open_request(root, &session_id, &list, read);
    let mut turns: Vec<TurnDigest> = list.iter().take(max.max(1)).map(|d| (*d).clone()).collect();
    turns.reverse();
    Ok(ResumeDetail {
        session_name: list
            .iter()
            .map(|d| d.session_name.as_str())
            .find(|n| !n.is_empty())
            .unwrap_or_default()
            .to_string(),
        turn_count: list.len(),
        session_id,
        turns,
        open,
    })
}

/// The text of one session's last turns, within `budget` characters: the
/// newest turn whole, older ones shorter the further back they are.
pub fn format_resume_session(detail: &ResumeDetail, budget: usize) -> String {
    let mut head = format!(
        "Session \"{}\" ({}): the last {} of {} kept turn(s), oldest first.\n",
        clip(&detail.session_name, 80),
        detail.session_id,
        detail.turns.len(),
        detail.turn_count
    );
    let mut tail = String::new();
    if let Some(open) = &detail.open {
        tail = format!(
            "Stopped at turn {} ({}{}), no outcome kept: \"{}\"\n",
            open.turn_id,
            minute_of(open.at_ms),
            from_speaker(&open.speaker),
            open.request
        );
    }
    let fixed = head.chars().count() + tail.chars().count();
    // Newest first while filling, so the budget goes to the end of the session.
    let mut blocks: Vec<String> = Vec::new();
    let mut used = fixed;
    for (back, d) in detail.turns.iter().rev().enumerate() {
        if detail.open.as_ref().is_some_and(|o| o.turn_id == d.turn_id)
            && d.outcome.trim().is_empty()
        {
            continue;
        }
        let (request_max, outcome_max) = match back {
            0 => (1_200, 4_000),
            1 => (600, 1_500),
            _ => (300, 600),
        };
        let mut block = format!(
            "Turn {} ({}{}{}):\n  Asked: {}\n",
            d.turn_id,
            minute_of(d.at_ms),
            from_speaker(&d.speaker),
            if d.branch.is_empty() {
                String::new()
            } else {
                format!(", branch {}", d.branch)
            },
            one_line(&d.request, request_max)
        );
        if !d.outcome.trim().is_empty() {
            block.push_str(&format!(
                "  Outcome: {}\n",
                clip_middle_line(&one_line(&d.outcome, WHOLE_OUTCOME_MAX), outcome_max)
            ));
        }
        if !d.commits.is_empty() {
            let (commits, count) = distinct(d.commits.iter().cloned(), 6);
            block.push_str(&format!("  {}\n", commits_line(&commits, count)));
        }
        if !d.files.is_empty() {
            let (files, count) = distinct(d.files.iter().cloned(), 8);
            block.push_str(&format!("  {}\n", files_line(&files, count)));
        }
        let len = block.chars().count();
        if used + len > budget {
            if blocks.is_empty() {
                blocks.push(clip(&block, budget.saturating_sub(used).max(200)) + "\n");
            }
            break;
        }
        used += len;
        blocks.push(block);
    }
    blocks.reverse();
    for block in blocks {
        head.push_str(&block);
    }
    head.push_str(&tail);
    head.trim_end().to_string()
}

// ---------------------------------------------------------------- features

/// Merge commits older than this are not looked up.
const MERGED_SINCE: &str = "--since=120.days";

/// A pull request that was merged with a merge commit: its number, its branch
/// and the commits it brought in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MergedPull {
    /// The merge commit.
    pub merge: String,
    pub number: u64,
    pub branch: String,
    pub commits: Vec<String>,
    pub at_ms: i64,
}

fn git_lines(root: &Path, args: &[&str]) -> Option<Vec<String>> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    out.status.success().then(|| {
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::to_string)
            .collect()
    })
}

/// `Merge pull request #12 from owner/feat/x` → `(12, "feat/x")`.
fn merge_subject(subject: &str) -> Option<(u64, String)> {
    let rest = subject.strip_prefix("Merge pull request #")?;
    let (number, rest) = rest.split_once(' ')?;
    let from = rest.strip_prefix("from ")?;
    let (_owner, branch) = from.split_once('/')?;
    let branch = branch.split_whitespace().next()?;
    Some((number.parse().ok()?, branch.to_string()))
}

/// The pull requests merged into the default branch in the last 120 days,
/// newest first, read from its merge commits. A pull request that was squashed
/// leaves no merge commit and is not among them.
///
/// Two calls of git, whatever the number of merges: the history with every
/// commit's parents, and the merge commits on the first-parent line. What a
/// merge brought in is walked here: from its second parent back to a commit
/// the default branch already had.
pub fn merged_pulls(root: &Path) -> Vec<MergedPull> {
    let Some(base) = [
        "origin/HEAD",
        "origin/main",
        "origin/master",
        "main",
        "master",
    ]
    .into_iter()
    .find(|r| git_lines(root, &["rev-parse", "--verify", "-q", r]).is_some_and(|l| !l.is_empty())) else {
        return Vec::new();
    };
    let (Some(history), Some(line)) = (
        git_lines(root, &["log", MERGED_SINCE, "--format=%H %P", base]),
        git_lines(
            root,
            &[
                "log",
                "--first-parent",
                MERGED_SINCE,
                "--format=%H%x09%ct%x09%s",
                base,
            ],
        ),
    ) else {
        return Vec::new();
    };
    let parents: HashMap<&str, Vec<&str>> = history
        .iter()
        .filter_map(|l| {
            let mut parts = l.split_whitespace();
            Some((parts.next()?, parts.collect()))
        })
        .collect();
    // What the default branch had: its own line first, then every commit an
    // earlier merge brought in. Oldest merge first, so a branch that was
    // built on another one gets only its own commits.
    let mut had: HashSet<&str> = line.iter().filter_map(|l| l.split('\t').next()).collect();
    let mut pulls: Vec<MergedPull> = Vec::new();
    for l in line.iter().rev() {
        let mut parts = l.splitn(3, '\t');
        let (Some(merge), Some(at), Some(subject)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let Some(second) = parents.get(merge).and_then(|p| p.get(1)) else {
            continue;
        };
        let mut commits: Vec<String> = Vec::new();
        let mut walk = vec![*second];
        while let Some(commit) = walk.pop() {
            if !had.insert(commit) {
                continue;
            }
            commits.push(commit.to_string());
            walk.extend(parents.get(commit).into_iter().flatten().copied());
        }
        if let Some((number, branch)) = merge_subject(subject) {
            pulls.push(MergedPull {
                merge: merge.to_string(),
                number,
                branch,
                commits,
                at_ms: at.parse::<i64>().unwrap_or(0) * 1000,
            });
        }
    }
    pulls.reverse();
    pulls
}

/// The feature a turn worked on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnFeature {
    /// The branch.
    pub feature: String,
    /// The turn named no branch itself: the branch is that of the pull
    /// request that merged one of its commits.
    pub derived: bool,
}

/// Which merged pull request brought a commit in, by the start of its hash.
pub struct PullIndex {
    pulls: Vec<MergedPull>,
    by_start: HashMap<String, Vec<(usize, usize)>>,
}

/// Characters of a hash the index is keyed on: a turn keeps at least seven.
const HASH_KEY: usize = 7;

impl PullIndex {
    pub fn new(pulls: Vec<MergedPull>) -> Self {
        let mut by_start: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
        for (p, pull) in pulls.iter().enumerate() {
            for (c, commit) in pull.commits.iter().enumerate() {
                if let Some(start) = commit.get(..HASH_KEY) {
                    by_start.entry(start.to_string()).or_default().push((p, c));
                }
            }
        }
        Self { pulls, by_start }
    }

    /// The pull request that merged the commit a turn names by `hash`.
    pub fn pull_of(&self, hash: &str) -> Option<&MergedPull> {
        let start = hash.get(..HASH_KEY)?;
        self.by_start.get(start)?.iter().find_map(|(p, c)| {
            let pull = &self.pulls[*p];
            pull.commits[*c].starts_with(hash).then_some(pull)
        })
    }

    /// The pull request of a branch, the newest when it was merged twice.
    pub fn pull_of_branch(&self, branch: &str) -> Option<&MergedPull> {
        self.pulls.iter().find(|p| p.branch == branch)
    }
}

/// The feature of a kept turn: the branch it names, or for a turn kept before
/// turns named one the branch of the pull request that merged one of its
/// commits. `None` when it names no branch and none of its commits was merged
/// with a merge commit.
pub fn feature_of(d: &TurnDigest, pulls: &PullIndex) -> Option<TurnFeature> {
    if !d.branch.is_empty() {
        return Some(TurnFeature {
            feature: d.branch.clone(),
            derived: false,
        });
    }
    d.commits
        .iter()
        .find_map(|c| pulls.pull_of(&c.hash))
        .map(|pull| TurnFeature {
            feature: pull.branch.clone(),
            derived: true,
        })
}

/// What one feature took, counted from the kept turns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeatureCount {
    /// The branch.
    pub feature: String,
    /// The pull request that merged it, when it was merged with a merge commit.
    pub pull: Option<u64>,
    pub turns: usize,
    /// Turns the person asked for in their own words.
    pub asked: usize,
    /// Of those, the ones that reject or redo the answer before them
    /// ([`handoff::is_correction`]).
    pub corrections: usize,
    pub sessions: usize,
    pub commits: usize,
    pub files: usize,
    pub first_ms: i64,
    pub last_ms: i64,
    /// Turns whose feature was derived from their commits.
    pub derived: usize,
    /// The spec its newest turn that names one was bound to, and the step.
    pub spec: String,
    pub step: String,
}

/// How many kept turns name a feature, and how many a spec.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeatureCoverage {
    pub turns: usize,
    /// Turns that name their branch themselves.
    pub named: usize,
    /// Turns whose feature was derived from their commits.
    pub derived: usize,
    /// Turns with a commit of their own and no feature: the commit was not
    /// merged with a merge commit (a squash, or not merged yet).
    pub unplaced_with_commits: usize,
    /// Turns bound to a spec: by their request, their files or their branch.
    pub bound: usize,
    /// Of those, the turns kept before turns were bound: told now.
    pub bound_now: usize,
    /// The specs those turns are bound to.
    pub specs: usize,
    /// Sessions with a kept turn, and the ones whose turns are bound to more
    /// than one spec: a session moves between specs.
    pub sessions: usize,
    pub sessions_bound: usize,
    pub sessions_on_more_specs: usize,
    /// Features whose every turn named its branch itself: their whole course
    /// is counted, not only the turns that committed.
    pub whole_course: usize,
}

/// Every feature the kept turns worked on, the newest first, and how many
/// turns could be placed. Only turns that name a branch or made a commit that
/// was merged count for a feature: a turn kept before turns named their branch
/// that only talked is not placed. A turn kept before turns were bound to a
/// spec is bound here, by the same rule ([`handoff::bind_turn`]).
pub fn features(root: &Path) -> (Vec<FeatureCount>, FeatureCoverage) {
    let turns = all_turns(root);
    let index = PullIndex::new(merged_pulls(root));
    let default = handoff::default_branch(root);
    // The records follow: a turn that named no branch is placed by a commit
    // a pull request merged since, and a merged feature gets its number.
    handoff::rebuild_from(root, &turns, &index, default.as_deref());
    let mut coverage = FeatureCoverage {
        turns: turns.len(),
        ..Default::default()
    };
    struct Acc {
        count: FeatureCount,
        sessions: HashSet<String>,
        commits: HashSet<String>,
        files: HashSet<String>,
    }
    let mut order: Vec<String> = Vec::new();
    let mut by_feature: HashMap<String, Acc> = HashMap::new();
    let mut carried: HashMap<String, handoff::TurnBinding> = HashMap::new();
    let mut specs: HashSet<String> = HashSet::new();
    let mut session_specs: HashMap<&str, HashSet<String>> = HashMap::new();
    // Oldest first: a turn is bound by the turns before it on its branch.
    for d in turns.iter().rev() {
        let placed = feature_of(d, &index);
        let branch = placed
            .as_ref()
            .map(|p| p.feature.as_str())
            .filter(|b| handoff::is_feature_branch(default.as_deref(), b));
        let binding = if d.spec.is_empty() {
            let told = handoff::bind_turn(
                root,
                &d.request,
                &d.files,
                branch.and_then(|b| carried.get(b)),
            );
            coverage.bound_now += usize::from(told.is_some());
            told
        } else {
            Some(handoff::TurnBinding {
                spec: d.spec.clone(),
                plan: d.plan.clone(),
                step: d.step.clone(),
                by: d.bound_by.clone(),
            })
        };
        let in_session = session_specs.entry(d.session_id.as_str()).or_default();
        if let Some(binding) = &binding {
            coverage.bound += 1;
            specs.insert(binding.spec.clone());
            in_session.insert(binding.spec.clone());
            if let Some(b) = branch {
                carried.insert(b.to_string(), binding.clone());
            }
        }
        let Some(placed) = placed else {
            if !d.commits.is_empty() {
                coverage.unplaced_with_commits += 1;
            }
            continue;
        };
        if placed.derived {
            coverage.derived += 1;
        } else {
            coverage.named += 1;
        }
        let acc = by_feature
            .entry(placed.feature.clone())
            .or_insert_with(|| Acc {
                count: FeatureCount {
                    pull: index.pull_of_branch(&placed.feature).map(|p| p.number),
                    feature: placed.feature.clone(),
                    turns: 0,
                    asked: 0,
                    corrections: 0,
                    sessions: 0,
                    commits: 0,
                    files: 0,
                    first_ms: d.at_ms,
                    last_ms: d.at_ms,
                    derived: 0,
                    spec: String::new(),
                    step: String::new(),
                },
                sessions: HashSet::new(),
                commits: HashSet::new(),
                files: HashSet::new(),
            });
        // A feature's place in the list is that of its newest turn.
        order.retain(|name| name != &placed.feature);
        order.push(placed.feature.clone());
        acc.count.turns += 1;
        acc.count.asked += usize::from(said_by_person(d));
        acc.count.corrections += usize::from(handoff::is_correction(d));
        acc.count.derived += usize::from(placed.derived);
        acc.count.first_ms = acc.count.first_ms.min(d.at_ms);
        acc.count.last_ms = acc.count.last_ms.max(d.at_ms);
        if let Some(binding) = binding {
            acc.count.spec = binding.spec;
            acc.count.step = binding.step;
        }
        acc.sessions.insert(d.session_id.clone());
        acc.commits.extend(d.commits.iter().map(|c| c.hash.clone()));
        acc.files.extend(d.files.iter().cloned());
    }
    coverage.specs = specs.len();
    coverage.sessions = session_specs.len();
    coverage.sessions_bound = session_specs.values().filter(|s| !s.is_empty()).count();
    coverage.sessions_on_more_specs = session_specs.values().filter(|s| s.len() > 1).count();
    let list: Vec<FeatureCount> = order
        .iter()
        .rev()
        .filter_map(|name| by_feature.remove(name))
        .map(|acc| FeatureCount {
            sessions: acc.sessions.len(),
            commits: acc.commits.len(),
            files: acc.files.len(),
            ..acc.count
        })
        .collect();
    coverage.whole_course = list.iter().filter(|f| f.derived == 0).count();
    (list, coverage)
}

fn percent(part: usize, whole: usize) -> String {
    if whole == 0 {
        "0%".to_string()
    } else {
        format!("{:.1}%", part as f64 * 100.0 / whole as f64)
    }
}

/// The list as text: one line per feature, at most `max`.
pub fn format_features(list: &[FeatureCount], coverage: &FeatureCoverage, max: usize) -> String {
    let mut out = format!(
        "{} of {} kept turn(s) belong to a feature ({}): {} name their branch, {} got it from a commit a pull request merged. {} more made a commit that no merge commit brought in.\n",
        coverage.named + coverage.derived,
        coverage.turns,
        percent(coverage.named + coverage.derived, coverage.turns),
        coverage.named,
        coverage.derived,
        coverage.unplaced_with_commits
    );
    out.push_str(&format!(
        "{} turn(s) are bound to a spec ({}), {} spec(s) in all; {} of them were kept before turns were bound and are told now. {} of {} session(s) have a bound turn, {} of them on more than one spec.\n",
        coverage.bound,
        percent(coverage.bound, coverage.turns),
        coverage.specs,
        coverage.bound_now,
        coverage.sessions_bound,
        coverage.sessions,
        coverage.sessions_on_more_specs
    ));
    out.push_str(&format!(
        "{} of {} feature(s) are counted over their whole course ({}): every turn of theirs named its branch.\n",
        coverage.whole_course,
        list.len(),
        percent(coverage.whole_course, list.len())
    ));
    for f in list.iter().take(max) {
        let days = if day_of(f.first_ms) == day_of(f.last_ms) {
            day_of(f.last_ms)
        } else {
            format!("{} to {}", day_of(f.first_ms), day_of(f.last_ms))
        };
        let spec = if f.spec.is_empty() {
            String::new()
        } else if f.step.is_empty() {
            format!("; spec {}", f.spec)
        } else {
            format!("; spec {}, {}", f.spec, f.step)
        };
        out.push_str(&format!(
            "- {}{}: {} turn(s), {} asked by the person, {} correction(s), {} session(s), {} commit(s), {} file(s), {days}{spec}{}\n",
            f.feature,
            f.pull.map(|n| format!(" (pull request {n})")).unwrap_or_default(),
            f.turns,
            f.asked,
            f.corrections,
            f.sessions,
            f.commits,
            f.files,
            if f.derived > 0 {
                format!("; {} turn(s) placed by their commits", f.derived)
            } else {
                String::new()
            }
        ));
    }
    if list.len() > max {
        out.push_str(&format!(
            "{} more feature(s): pass a higher limit.\n",
            list.len() - max
        ));
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end(turn: &str, request: &str, outcome: &str, at_ms: i64) -> TurnEnd {
        TurnEnd {
            turn_id: turn.into(),
            session_id: "s-1".into(),
            session_name: "Release work".into(),
            request: request.into(),
            outcome: outcome.into(),
            files: vec!["src/release.rs".into()],
            commits: vec!["abc1234def Release: tag first".into()],
            source: "cli".into(),
            at_ms,
            speaker: String::new(),
            branch: String::new(),
            ..Default::default()
        }
    }

    #[test]
    fn deterministic_summary_names_request_result_files_and_commits() {
        let s = deterministic_summary(
            "Fix the release flow. It fails on Windows.",
            "Fixed it by tagging first. Tests pass.",
            &["a.rs".into(), "b.rs".into(), "c.rs".into(), "d.rs".into()],
            &[DigestCommit {
                hash: "abc1234def".into(),
                subject: "Release: tag first".into(),
            }],
        );
        assert_eq!(
            s,
            "Asked: Fix the release flow. Result: Fixed it by tagging first. Changed 4 file(s): a.rs, b.rs, c.rs and 1 more. Commits: abc1234d Release: tag first."
        );
        assert_eq!(
            deterministic_summary(
                "How does the release work",
                "Closed by ax: the next turn began without `ax turn finish`.",
                &[],
                &[]
            ),
            "Asked: How does the release work."
        );
    }

    #[test]
    fn turns_are_kept_once_with_the_model_summary_and_secrets_redacted() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        record_turn(root, end("t1", "release flow fix", "done", 1_000)).unwrap();
        let mut again = end("t1", "release flow fix", "done, retried", 2_000);
        again.files.clear();
        record_turn(root, again).unwrap();
        record_turn(
            root,
            end(
                "t2",
                &format!(
                    "token {} leak",
                    concat!("gh", "p_", "abcdefghijklmnopqrstuvwxyz0123456789")
                ),
                "x",
                3_000,
            ),
        )
        .unwrap();
        record_model_summary(
            root,
            "s-1",
            "t1",
            "Fixed the release flow; next is the site.",
        )
        .unwrap();
        let all = all_turns(root);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].turn_id, "t2");
        assert!(!all[0].request.contains("ghp_abcdef"), "{}", all[0].request);
        assert_eq!(all[1].outcome, "done, retried");
        assert_eq!(all[1].files, vec!["src/release.rs".to_string()]);
        assert_eq!(
            all[1].model_summary,
            "Fixed the release flow; next is the site."
        );
        assert_eq!(
            std::fs::read_to_string(intel_dir(root).join(".gitignore")).unwrap(),
            "*\n"
        );
        assert!(record_turn(root, end("", "x", "y", 1)).is_err());
    }

    #[test]
    fn proposals_merge_duplicates_and_settle() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let p = |title: &str, trigger: &str| Proposal {
            id: String::new(),
            kind: "decision".into(),
            title: title.into(),
            body: "Collect the work of a batch in one pull request.".into(),
            trigger: trigger.into(),
            topic: "PR flow".into(),
            turn_id: "t1".into(),
            session_id: "s-1".into(),
            at_ms: 0,
            status: String::new(),
            memory_id: String::new(),
            origin: "model".into(),
            source: String::new(),
        };
        let Proposed::Added(first) = propose(root, p("One batch PR", "batch-pr")).unwrap() else {
            panic!("first is new");
        };
        assert_eq!(first.topic, "pr-flow");
        assert!(matches!(
            propose(root, p("Something else", "batch-pr")).unwrap(),
            Proposed::Duplicate(_)
        ));
        assert!(matches!(
            propose(root, p("one batch pr!", "")).unwrap(),
            Proposed::Duplicate(_)
        ));
        settle(root, &first.id, "accepted", "mem-1").unwrap();
        let all = proposals(root);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].status, "accepted");
        assert_eq!(all[0].memory_id, "mem-1");
        assert!(settle(root, "nope", "accepted", "").is_err());
        assert!(is_duplicate(
            "a",
            "release tag first then publish",
            "",
            "b",
            "release tag first then publish",
            ""
        ));
        assert!(!is_duplicate(
            "a",
            "release tag first",
            "",
            "b",
            "database locks windows",
            ""
        ));
    }

    #[test]
    fn model_reply_is_read_line_by_line() {
        let (summary, memories) = parse_model_reply(
            "SUMMARY: Moved notes to .ax/memory.\nNext: docs.\nMEMORY: decision | notes-location | Notes live in .ax/memory | They are per person and outside git.\nMEMORY: bogus\n",
        );
        assert_eq!(summary, "Moved notes to .ax/memory. Next: docs.");
        assert_eq!(memories.len(), 1);
        assert_eq!(memories[0].trigger, "notes-location");
        assert_eq!(memories[0].kind, "decision");
    }

    #[test]
    fn earlier_work_finds_the_topic_turns_note_and_artifacts() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        project_notes::set(
            root,
            "release flow",
            "- 2026-12-10: tag first",
            "How ax is released",
        )
        .unwrap();
        artifacts::create(
            root,
            artifacts::NewArtifact {
                title: "Release plan".into(),
                kind: "plan".into(),
                topic: "release flow".into(),
                body: "1. Tag".into(),
                session: Some("s-1".into()),
                slug: String::new(),
                attachments: Vec::new(),
            },
        )
        .unwrap();
        record_turn(
            root,
            end(
                "t1",
                "Fix the release flow on Windows",
                "Tagged first.",
                1_000,
            ),
        )
        .unwrap();
        record_turn(
            root,
            end("t2", "Make the history page faster", "Paged it.", 2_000),
        )
        .unwrap();
        let work = earlier_work(root, "how does the release work now?", 3).unwrap();
        assert_eq!(work.topic, "release-flow");
        assert_eq!(work.turns.len(), 1);
        assert_eq!(work.turns[0].turn_id, "t1");
        assert_eq!(work.artifacts.len(), 1);
        assert_eq!(work.note_lines, vec!["- 2026-12-10: tag first".to_string()]);
        let text = format_earlier_work(
            &work,
            &[BlockMemory {
                id: "m1".into(),
                kind: "decision".into(),
                title: "Tag before publish".into(),
            }],
            2_000,
        );
        assert!(text.starts_with("Earlier work on release-flow:"), "{text}");
        assert!(text.contains("session \"Release work\" (s-1)"), "{text}");
        assert!(
            text.contains("Commits: abc1234d Release: tag first"),
            "{text}"
        );
        assert!(
            text.contains("- decision Tag before publish (m1)"),
            "{text}"
        );
        assert!(
            text.contains("ax_artifact action=get slug=release-plan"),
            "{text}"
        );
        let small = format_earlier_work(&work, &[], 120);
        assert!(small.chars().count() <= 120, "{small}");
        assert!(earlier_work(root, "unrelated weather question", 3).is_none());
    }

    fn asked(session: &str, turn: &str, request: &str, at_ms: i64) -> TurnEnd {
        TurnEnd {
            session_id: session.into(),
            files: Vec::new(),
            commits: Vec::new(),
            ..end(turn, request, "Done.", at_ms)
        }
    }

    #[test]
    fn the_first_turn_of_every_chat_is_its_own_turn() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        // An IDE hook numbers the turns of each chat from 1.
        record_turn(root, asked("chat-a", "1", "Fix the release flow", 1_000)).unwrap();
        record_turn(
            root,
            asked("chat-b", "1", "Speed up the history page", 2_000),
        )
        .unwrap();
        record_turn(root, asked("chat-b", "2", "Now page the results", 3_000)).unwrap();
        // The same turn written twice (a retried finish) is still one turn.
        record_turn(root, asked("chat-b", "2", "Now page the results", 3_500)).unwrap();

        let turns = recent_turns(root);
        assert_eq!(turns.len(), 3, "{turns:?}");
        assert_eq!(
            turn_in(root, "chat-a", "1").unwrap().request,
            "Fix the release flow"
        );
        assert_eq!(
            turn_in(root, "chat-b", "1").unwrap().request,
            "Speed up the history page"
        );
        assert!(turn_in(root, "chat-c", "1").is_none());
    }

    #[test]
    fn a_model_summary_belongs_to_the_turn_of_its_session() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        record_turn(root, asked("chat-a", "1", "Fix the release flow", 1_000)).unwrap();
        record_turn(
            root,
            asked("chat-b", "1", "Speed up the history page", 2_000),
        )
        .unwrap();
        record_model_summary(root, "chat-a", "1", "Tagged before publishing.").unwrap();
        assert_eq!(
            turn_in(root, "chat-a", "1").unwrap().model_summary,
            "Tagged before publishing."
        );
        assert_eq!(turn_in(root, "chat-b", "1").unwrap().model_summary, "");
    }

    #[test]
    fn a_long_request_keeps_its_second_half() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let request = format!(
            "{} and keep the buttons below the values",
            "x".repeat(2_000)
        );
        let kept = record_turn(root, asked("chat-a", "1", &request, 1_000)).unwrap();
        assert!(
            kept.request.ends_with("below the values"),
            "{}",
            kept.request
        );
    }

    #[test]
    fn earlier_work_leaves_out_test_runs_and_notifications() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let question = "What is resilient memory in ax and in which phases was it built?";
        // A test run asks the same question in a new chat every time.
        for (i, chat) in ["run-1", "run-2", "run-3", "run-4"].iter().enumerate() {
            record_turn(root, asked(chat, "1", question, 1_000 + i as i64)).unwrap();
        }
        record_turn(
            root,
            asked(
                "work",
                "1",
                "Add a phase to resilient memory for offline events",
                500,
            ),
        )
        .unwrap();
        record_turn(
            root,
            TurnEnd {
                speaker: "Task update".into(),
                ..asked(
                    "work",
                    "2",
                    "Background command \"Build resilient memory phases\" completed (exit code 0)",
                    2_000,
                )
            },
        )
        .unwrap();

        let work = earlier_work(root, "how is resilient memory built in phases?", 5).unwrap();
        let ids: Vec<(String, String)> = work
            .turns
            .iter()
            .map(|t| (t.session_id.clone(), t.turn_id.clone()))
            .collect();
        assert_eq!(
            ids,
            vec![("work".to_string(), "1".to_string())],
            "the real work only: no test run, no notification"
        );
    }

    #[test]
    fn a_short_request_asked_again_is_different_work_every_time() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for (i, chat) in ["a", "b"].iter().enumerate() {
            record_turn(
                root,
                TurnEnd {
                    outcome: "Merged the release flow change.".into(),
                    commits: vec![format!("abc123{i} Merge the release flow")],
                    ..asked(chat, "1", "merge the release flow", 1_000 + i as i64)
                },
            )
            .unwrap();
        }
        let work = earlier_work(root, "release flow merge", 5).unwrap();
        assert_eq!(work.turns.len(), 2);
    }

    fn told(session: &str, turn: &str, request: &str, outcome: &str, at_ms: i64) -> TurnEnd {
        TurnEnd {
            outcome: outcome.into(),
            ..asked(session, turn, request, at_ms)
        }
    }

    /// A history like a real one: one session of work, everyday words all over
    /// it, and forty chats that each ask one of four test questions.
    fn busy_history(root: &Path) {
        for i in 0..40_i64 {
            let q = [
                "voor de logging wil ik ook per item iets als dit",
                "de map op architecture is nog steeds traag op de mac",
                "kan ik ax provisionen via homebrew?",
                "zeg alleen ok",
            ][i as usize % 4];
            record_turn(
                root,
                told(&format!("run-{i}"), "1", q, "Ik verander niets.", i),
            )
            .unwrap();
        }
        for i in 0..30_i64 {
            record_turn(
                root,
                told(
                    "daily",
                    &format!("{i}"),
                    &format!("merge de release op de mac, ronde {i}"),
                    "De release staat op main en op de mac.",
                    1_000 + i,
                ),
            )
            .unwrap();
        }
        record_turn(
            root,
            told(
                "bridge",
                "1",
                "los de berichten in de zip van de bridge op",
                "De bridge leest de zip en meldt 67 berichten.",
                2_000,
            ),
        )
        .unwrap();
        record_turn(
            root,
            told(
                "bridge",
                "2",
                "Background command \"Wait for the CI run\" completed (exit code 0)",
                "Alle fixes van de bridge staan op main.",
                2_001,
            ),
        )
        .unwrap();
    }

    fn found(root: &Path, prompt: &str) -> Vec<String> {
        earlier_work(root, prompt, 4)
            .map(|w| {
                w.turns
                    .iter()
                    .map(|t| format!("{}/{}", t.session_id, t.turn_id))
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn a_rare_word_finds_its_work_and_everyday_words_find_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        busy_history(root);
        // One rare word is enough, also when the turn was a notification whose
        // answer is about it.
        assert_eq!(
            found(root, "Is alles gedaan van de bridge?"),
            ["bridge/2", "bridge/1"]
        );
        assert_eq!(
            found(
                root,
                "de zip die je gekregen hebt van de bridge moet opgelost"
            ),
            ["bridge/1"]
        );
        for prompt in [
            "laat weten wanneer de release klaar is",
            "dus in totaal is er helemaal niks gedaan op de mac",
            "Ik zie op de mac niets lopen?",
            "ja",
            "ga door",
            "ja, merge de release",
        ] {
            assert_eq!(found(root, prompt), Vec::<String>::new(), "{prompt}");
        }
    }

    #[test]
    fn a_notification_is_shown_by_what_it_found() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        busy_history(root);
        let work = earlier_work(root, "Is alles gedaan van de bridge?", 4).unwrap();
        let text = format_earlier_work(&work, &[], EARLIER_WORK_BUDGET_CHARS);
        assert!(
            text.contains("Result: Alle fixes van de bridge staan op main."),
            "{text}"
        );
        assert!(!text.contains("Background command"), "{text}");
    }

    #[test]
    fn a_chat_does_not_get_back_what_it_still_has_in_its_context() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        busy_history(root);
        assert!(earlier_work_for(root, "Is alles gedaan van de bridge?", "bridge", 4).is_none());
        assert!(earlier_work_for(root, "Is alles gedaan van de bridge?", "new", 4).is_some());
    }

    #[test]
    fn a_reply_is_about_the_question_it_answers() {
        for reply in [
            "ja",
            "Ja, bouw het",
            "ga door",
            "yes",
            "Gedaan",
            "ok, laat weten wanneer",
        ] {
            assert!(is_reply(reply), "{reply}");
        }
        for own in [
            "",
            "Test of die bridge echt goed werkt",
            "goede uitleg over de bridge graag",
        ] {
            assert!(!is_reply(own), "{own}");
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let long = format!(
            "PR 7 is ready.\n\n{}\n\nZal ik PR 7 mergen en de release starten?",
            "Details. ".repeat(400)
        );
        record_turn(root, told("s", "1", "fix it", &long, 1_000)).unwrap();
        assert_eq!(
            answered_by(root, "s", "ja").as_deref(),
            Some("Zal ik PR 7 mergen en de release starten?"),
            "the closing question of a long answer is kept"
        );
        assert_eq!(answered_by(root, "other", "ja"), None);
        assert_eq!(
            answered_by(root, "s", "Test of die bridge echt goed werkt"),
            None
        );
    }

    #[test]
    fn a_new_chat_claims_the_block_once() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        record_turn(root, told("old", "1", "fix it", "Done.", 1_000)).unwrap();
        assert!(!claim_resume(root, "", 5_000));
        assert!(!claim_resume(root, "old", 5_000), "it has turns already");
        assert!(!resume_shown_within(root, 5_000, 1_000));
        assert!(claim_resume(root, "new", 5_000));
        assert!(!claim_resume(root, "new", 6_000));
        assert!(resume_shown_within(root, 5_500, 1_000));
        assert!(!resume_shown_within(root, 7_000, 1_000));
    }

    #[test]
    fn a_turn_keeps_who_sent_its_request() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let relayed = record_turn(
            root,
            TurnEnd {
                speaker: "Coordinator".into(),
                ..asked("chat-a", "1", "From now on install on the Mac", 1_000)
            },
        )
        .unwrap();
        assert!(!relayed.asked_by_person());
        assert!(!relayed.is_notification());
        let own = record_turn(root, asked("chat-a", "2", "Fix the chart", 2_000)).unwrap();
        assert!(own.asked_by_person());
        assert!(!own.is_notification());
        // What ax writes as the request of a turn it got no prompt of is no
        // request of the person; a request that only starts like it is.
        let changed = record_turn(
            root,
            asked("chat-a", "3", "Agent turn changed 2 file(s)", 3_000),
        )
        .unwrap();
        assert!(changed.is_notification());
        assert!(!is_unlabelled_notification(
            "Agent turn changed the header, check the file"
        ));
        // A turn the person asked writes no speaker at all.
        let line = serde_json::to_string(&own).unwrap();
        assert!(!line.contains("speaker"), "{line}");
        assert_eq!(turn_in(root, "chat-a", "1").unwrap().speaker, "Coordinator");
    }

    const DAY: i64 = 24 * 3600 * 1000;

    fn worked(
        session: &str,
        turn: &str,
        request: &str,
        outcome: &str,
        branch: &str,
        at_ms: i64,
    ) -> TurnEnd {
        TurnEnd {
            outcome: outcome.into(),
            branch: branch.into(),
            session_name: format!("{session} work"),
            ..asked(session, turn, request, at_ms)
        }
    }

    #[test]
    fn a_new_chat_gets_the_sessions_of_its_branch_first_then_the_newest() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let now = 100 * DAY;
        record_turn(
            root,
            worked(
                "old-branch",
                "1",
                "Add the public address",
                "The address works behind a key. Docs follow.",
                "feat/public",
                now - 3 * DAY,
            ),
        )
        .unwrap();
        record_turn(
            root,
            worked(
                "other",
                "1",
                "Speed up the history page",
                "Paged it.",
                "feat/history",
                now - 2 * DAY,
            ),
        )
        .unwrap();
        record_turn(
            root,
            worked(
                "other",
                "2",
                "Now page the results",
                "Pages of 50. Tests pass.",
                "feat/history",
                now - DAY,
            ),
        )
        .unwrap();
        record_turn(root, worked("me", "1", "Continue", "", "feat/public", now)).unwrap();

        let resume = resume(root, "feat/public", &[], "me", 3, now, &prompt_as_is).unwrap();
        let ids: Vec<&str> = resume
            .sessions
            .iter()
            .map(|s| s.session_id.as_str())
            .collect();
        assert_eq!(
            ids,
            ["old-branch", "other"],
            "this branch first, then the newest; never the chat itself"
        );
        assert!(resume.sessions[0].same_branch);
        assert_eq!(resume.sessions[1].turns, 2);
        assert_eq!(
            resume.sessions[1].last, "Pages of 50.",
            "where the session ended, not where it began"
        );

        let text = format_resume(&resume, RESUME_BUDGET_CHARS);
        assert!(
            text.starts_with(&format!(
                "This feature: feat/public (no merge commit found; you are on its branch). 2 turn(s) in 1 session(s), {} to {}; 2 asked by the person. Its session is the first below.\nWhere work in this project was left (the session of this feature first):\n- {} session \"old-branch work\" (old-branch), 1 turn(s), this branch\n  Ended (turn 1): The address works behind a key. Docs follow.\n  The person asked last: \"Add the public address\"\n",
                day_of(now - 3 * DAY),
                day_of(now),
                day_of(now - 3 * DAY)
            )),
            "a feature of one session gets a line, and that session leads the list with the whole outcome; what this chat asked itself is not handed over\n{text}"
        );
        assert!(
            !text.contains("Other features under way"),
            "feat/history is the session the list shows\n{text}"
        );
        assert!(
            text.contains("session \"other work\" (other), 2 turn(s), on branch feat/history\n"),
            "{text}"
        );
    }

    #[test]
    fn a_feature_of_several_sessions_leads_with_its_own_block() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let now = 100 * DAY;
        record_turn(
            root,
            worked(
                "one",
                "1",
                "Start the ledger",
                "Totals are summed.",
                "feat/ledger",
                now - 4 * DAY,
            ),
        )
        .unwrap();
        record_turn(
            root,
            worked(
                "two",
                "1",
                "Round the ledger totals",
                "Rounded half-up. Open: refunds still round up.",
                "feat/ledger",
                now - 3 * DAY,
            ),
        )
        .unwrap();
        record_turn(
            root,
            worked(
                "other",
                "1",
                "Fix the legend",
                "The legend is fixed.",
                "main",
                now - DAY,
            ),
        )
        .unwrap();
        // The chat is on no branch; its prompt names the feature.
        let resume = resume_for(
            root,
            "",
            &[],
            "me",
            3,
            now,
            &prompt_as_is,
            "Go on with feat/ledger",
        )
        .unwrap();
        assert_eq!(
            resume.sessions[0].session_id, "two",
            "the sessions of the feature the prompt names first"
        );
        let text = format_resume_with(&resume, RESUME_BUDGET_CHARS, RESUME_BUDGET_CHARS);
        assert!(
            text.starts_with("This feature: feat/ledger (no merge commit found; your prompt names it). 2 turn(s) in 2 session(s)"),
            "{text}"
        );
        assert!(
            text.contains("\"two work\" (two), turn 1): Rounded half-up. Open: refunds still round up.\n  The person asked last: \"Round the ledger totals\"\n  and before that: \"Start the ledger\"\n    Turn 1 ("),
            "how it ended, what was asked, and for a chat that goes on the turn before\n{text}"
        );
        assert!(
            text.contains(
                "Sessions on it: \"two work\" (two), 1 turn(s); \"one work\" (one), 1 turn(s)"
            ),
            "{text}"
        );
        let below = &text[text
            .find("The other sessions of this project")
            .expect(&text)..];
        assert!(
            !below.contains("(two), 1 turn(s)")
                && below.contains("(one), 1 turn(s)")
                && below.contains("(other), 1 turn(s)"),
            "the session the feature stopped in is not said twice\n{text}"
        );
    }

    #[test]
    fn a_feature_whose_session_went_on_to_another_keeps_its_own_block() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let now = 100 * DAY;
        record_turn(
            root,
            worked(
                "one",
                "1",
                "Round the ledger totals",
                "Rounded. Shall I merge the pull request?",
                "feat/ledger",
                now - 2 * DAY,
            ),
        )
        .unwrap();
        record_turn(
            root,
            worked(
                "one",
                "2",
                "Now the legend",
                "The legend is fixed.",
                "fix/legend",
                now - DAY,
            ),
        )
        .unwrap();
        let resume = resume_for(
            root,
            "feat/ledger",
            &[],
            "me",
            3,
            now,
            &prompt_as_is,
            "ga door",
        )
        .unwrap();
        let text = format_resume(&resume, RESUME_BUDGET_CHARS);
        assert!(
            text.starts_with("This feature: feat/ledger (no merge commit found; you are on its branch). 1 turn(s) in 1 session(s)")
                && text.contains("turn 1): Rounded. Shall I merge the pull request?\n  The person asked last: \"Round the ledger totals\""),
            "where the feature stopped, not where its session went afterwards\n{text}"
        );
        assert!(
            text.contains("The other sessions of this project (newest first):")
                && text.contains("Ended (turn 2): The legend is fixed."),
            "and the session with what it did last\n{text}"
        );
    }

    #[test]
    fn a_session_about_the_prompt_comes_before_the_newest_on_a_clear_match_only() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let now = 100 * DAY;
        record_turn(
            root,
            worked(
                "ledger",
                "1",
                "Round the ledger totals for invoices half-up",
                "Invoices round half-up now. Open: the yearly ledger report still truncates.",
                "",
                now - 3 * DAY,
            ),
        )
        .unwrap();
        record_turn(
            root,
            worked(
                "legend",
                "1",
                "Fix the chart legend",
                "The legend is fixed.",
                "",
                now - DAY,
            ),
        )
        .unwrap();
        let first = |prompt: &str| {
            let resume = resume_for(root, "", &[], "me", 3, now, &prompt_as_is, prompt).unwrap();
            (resume.sessions[0].session_id.clone(), resume.lead)
        };
        assert_eq!(
            first("Go on with the yearly ledger report for invoices"),
            ("ledger".to_string(), 2),
            "the session about the prompt first, and the newest keeps the room of a first one"
        );
        assert_eq!(
            first("ga door"),
            ("legend".to_string(), 1),
            "a reply names nothing"
        );
        assert_eq!(
            first("Deploy the website"),
            ("legend".to_string(), 1),
            "no session is about it: the newest"
        );
        assert_eq!(
            first("Background command \"round ledger invoices totals yearly\" completed (exit code 0)"),
            ("legend".to_string(), 1),
            "a host's own message is not what the chat is about"
        );
        // The newest session is about it too: it keeps its place.
        record_turn(
            root,
            worked(
                "legend",
                "2",
                "And the yearly ledger report for invoices?",
                "The yearly ledger report for invoices sums right.",
                "",
                now - DAY + 5,
            ),
        )
        .unwrap();
        assert_eq!(
            first("Go on with the yearly ledger report for invoices"),
            ("legend".to_string(), 1)
        );
    }

    #[test]
    fn a_session_that_changed_a_file_changed_now_comes_first_too() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let now = 100 * DAY;
        record_turn(
            root,
            TurnEnd {
                files: vec!["src/money.rs".into()],
                ..worked(
                    "ledger",
                    "1",
                    "Fix the ledger total",
                    "Rounding happens once.",
                    "main",
                    now - 4 * DAY,
                )
            },
        )
        .unwrap();
        record_turn(
            root,
            worked(
                "newer",
                "1",
                "Rename the report",
                "Renamed.",
                "main",
                now - DAY,
            ),
        )
        .unwrap();
        let files = vec!["src/money.rs".to_string()];
        let resume = resume(root, "feat/else", &files, "me", 3, now, &prompt_as_is).unwrap();
        assert_eq!(resume.sessions[0].session_id, "ledger");
        assert_eq!(resume.sessions[0].shared_files, 1);
        assert!(format_resume(&resume, RESUME_BUDGET_CHARS).contains("1 of the files changed now"));
    }

    #[test]
    fn test_runs_old_sessions_and_sessions_without_an_outcome_are_not_where_work_was_left() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let now = 100 * DAY;
        // A test run: the same question, each in its own one-turn chat.
        for (i, chat) in ["run-1", "run-2", "run-3"].iter().enumerate() {
            record_turn(
                root,
                worked(
                    chat,
                    "1",
                    "What is resilient memory in ax?",
                    "An answer.",
                    "main",
                    now - i as i64,
                ),
            )
            .unwrap();
        }
        record_turn(
            root,
            worked(
                "stale",
                "1",
                "Something long ago",
                "Done then.",
                "main",
                now - 20 * DAY,
            ),
        )
        .unwrap();
        record_turn(
            root,
            worked(
                "empty",
                "1",
                "A turn that never answered",
                "",
                "main",
                now - 10,
            ),
        )
        .unwrap();
        assert!(resume(root, "main", &[], "me", 3, now, &prompt_as_is).is_none());

        record_turn(
            root,
            worked(
                "real",
                "1",
                "Fix the chart",
                "The chart draws again.",
                "main",
                now - 5,
            ),
        )
        .unwrap();
        let resume = resume(root, "main", &[], "me", 3, now, &prompt_as_is).unwrap();
        let ids: Vec<&str> = resume
            .sessions
            .iter()
            .map(|s| s.session_id.as_str())
            .collect();
        assert_eq!(ids, ["real"]);
    }

    #[test]
    fn a_turn_keeps_its_branch() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let kept =
            record_turn(root, worked("a", "1", "Fix it", "Fixed.", "feat/x", 1_000)).unwrap();
        assert_eq!(kept.branch, "feat/x");
        assert_eq!(turn_in(root, "a", "1").unwrap().branch, "feat/x");
        // No branch (not a checkout, a detached HEAD): the line has no field.
        let bare = record_turn(root, asked("a", "2", "Again", 2_000)).unwrap();
        assert!(!serde_json::to_string(&bare).unwrap().contains("branch"));
        assert_eq!(
            current_branch(root),
            None,
            "a folder that is no checkout names no branch"
        );
    }

    #[test]
    fn a_short_prompt_that_fits_two_topics_names_both_and_a_clear_one_names_none() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        project_notes::set(
            root,
            "admin sessions",
            "- 2026-12-10: first row open",
            "The sessions page",
        )
        .unwrap();
        project_notes::set(
            root,
            "admin logging",
            "- 2026-12-11: filters",
            "The logging page",
        )
        .unwrap();
        project_notes::set(
            root,
            "release flow",
            "- 2026-12-10: tag first",
            "How ax is released",
        )
        .unwrap();
        assert_eq!(
            ambiguous_topics(root, "make the admin faster"),
            vec!["admin-logging".to_string(), "admin-sessions".to_string()]
        );
        assert!(ambiguous_topics(root, "make the admin sessions page faster").is_empty());
        assert!(ambiguous_topics(root, "fix the release flow").is_empty());
        assert!(ambiguous_topics(root, "what time is it").is_empty());
        let long = "make the admin faster and also tidy the code and then write the docs for all of it please";
        assert!(
            ambiguous_topics(root, long).is_empty(),
            "a long prompt says what it means"
        );
    }

    #[test]
    fn a_new_chat_gets_the_index_of_the_project_notes_even_without_an_earlier_session() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        project_notes::set(
            root,
            "admin ui",
            "- 2026-12-10: blades for editing",
            "AX Admin UI conventions",
        )
        .unwrap();
        let resume = resume(root, "main", &[], "me", 3, 100 * DAY, &prompt_as_is).unwrap();
        assert!(resume.sessions.is_empty());
        let text = format_resume(&resume, RESUME_BUDGET_CHARS);
        assert_eq!(
            text,
            "Project notes kept (read one with ax_project_memory action=get topic=<name>):\n- admin-ui: AX Admin UI conventions"
        );
        // The block never grows past its budget.
        assert!(format_resume(&resume, 40).chars().count() <= 40);
    }

    #[test]
    fn a_new_chat_gets_the_request_a_session_stopped_at_and_what_it_did() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let now = 100 * DAY;
        record_turn(
            root,
            TurnEnd {
                files: vec!["Cargo.lock".into(), "crates/ax-plugins/Cargo.toml".into()],
                commits: vec!["a1b2c3d4e Bump the parser with its exact pin".into()],
                ..worked(
                    "deps",
                    "7",
                    "Merge the dependency updates",
                    "PR 12 is not merged: the lockfile clashes with the pin.\n\n**Open:** PR 14 waits for the weekly check.",
                    "fix/parser",
                    now - 2000,
                )
            },
        )
        .unwrap();
        record_turn(
            root,
            TurnEnd {
                speaker: "Coordinator".into(),
                ..worked(
                    "deps",
                    "8",
                    "Wait for the check on Thursday, then merge PR 14 and close PR 12.",
                    "",
                    "fix/parser",
                    now - 1000,
                )
            },
        )
        .unwrap();

        let resume = resume(root, "main", &[], "me", 3, now, &prompt_as_is).unwrap();
        let s = &resume.sessions[0];
        assert_eq!(s.open.as_ref().unwrap().turn_id, "8");
        assert_eq!(s.ended_turn, "7");
        assert_eq!(
            s.asked,
            ["Merge the dependency updates"],
            "a coordinator's note is not the person's"
        );
        assert_eq!((s.file_count, s.commit_count), (2, 1));
        let text = format_resume(&resume, RESUME_BUDGET_CHARS);
        let expected = format!(
            "- {} session \"deps work\" (deps), 2 turn(s), on branch fix/parser\n  \
            Stopped at (turn 8, from Coordinator, no outcome kept): \"Wait for the check on Thursday, then merge PR 14 and close PR 12.\"\n  \
            Before that it ended (turn 7): PR 12 is not merged: the lockfile clashes with the pin. **Open:** PR 14 waits for the weekly check.\n  \
            The person asked last: \"Merge the dependency updates\"\n  \
            Commits: a1b2c3d4 Bump the parser with its exact pin\n  \
            Changed 2 file(s): Cargo.lock, crates/ax-plugins/Cargo.toml\n\
            The last turns of one session in full: ax_intel action=resume sessionId=<id>",
            day_of(now - 1000)
        );
        assert!(text.contains(&expected), "{text}");
    }

    #[test]
    fn a_turn_that_started_and_never_ended_is_where_the_session_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let now = now_ms();
        record_turn(
            root,
            worked(
                "cut",
                "4",
                "Build the release",
                "Built. Not installed yet.",
                "main",
                now - 60_000,
            ),
        )
        .unwrap();
        // What the IDE hook writes when a prompt is sent.
        let name = &blake3::hash(b"cut").to_hex()[..16];
        std::fs::create_dir_all(root.join(".ax/turns")).unwrap();
        let file = root.join(".ax/turns").join(format!("{name}.json"));
        std::fs::write(
            &file,
            r#"{"turn":"4","counter":4,"prompt":"Build the release","head":null,"dirty":{}}"#,
        )
        .unwrap();
        let resumed = resume(root, "main", &[], "me", 3, now + 1000, &prompt_as_is).unwrap();
        assert!(
            resumed.sessions[0].open.is_none(),
            "turn 4 ended: it is kept"
        );

        std::fs::write(
            &file,
            r#"{"turn":"5","counter":5,"prompt":"<relay>Now install it on the laptop</relay>","head":null,"dirty":{}}"#,
        )
        .unwrap();
        let strip = |p: &str| {
            (
                p.replace("<relay>", "").replace("</relay>", ""),
                "Coordinator".to_string(),
            )
        };
        let resumed = resume(root, "main", &[], "me", 3, now + 1000, &strip).unwrap();
        let open = resumed.sessions[0]
            .open
            .as_ref()
            .expect("turn 5 never ended");
        assert_eq!(
            (
                open.turn_id.as_str(),
                open.request.as_str(),
                open.speaker.as_str()
            ),
            ("5", "Now install it on the laptop", "Coordinator")
        );
        let text = format_resume(&resumed, RESUME_BUDGET_CHARS);
        assert!(
            text.contains("Stopped at (turn 5, from Coordinator, no outcome kept): \"Now install it on the laptop\"\n  Before that it ended (turn 4): Built. Not installed yet."),
            "{text}"
        );
    }

    #[test]
    fn long_sessions_do_not_push_the_notes_index_out_and_the_block_keeps_its_budget() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let now = 100 * DAY;
        project_notes::set(
            root,
            "admin ui",
            "- 2026-12-10: blades",
            "AX Admin UI conventions",
        )
        .unwrap();
        for (i, chat) in ["one", "two", "three"].iter().enumerate() {
            record_turn(
                root,
                worked(
                    chat,
                    "1",
                    &format!("Request of {chat} {}", "word ".repeat(200)),
                    &format!("Outcome of {chat}. {}", "detail ".repeat(500)),
                    "main",
                    now - 1000 * (i as i64 + 1),
                ),
            )
            .unwrap();
        }
        let resume = resume(root, "main", &[], "me", 3, now, &prompt_as_is).unwrap();
        let text = format_resume(&resume, RESUME_BUDGET_CHARS);
        assert!(
            text.chars().count() <= RESUME_BUDGET_CHARS,
            "{}",
            text.chars().count()
        );
        for chat in ["one", "two", "three"] {
            assert!(
                text.contains(&format!("Ended (turn 1): Outcome of {chat}.")),
                "{text}"
            );
        }
        assert!(
            text.ends_with("- admin-ui: AX Admin UI conventions"),
            "{text}"
        );
        for line in text.lines().filter(|l| l.contains("Ended (turn")) {
            assert!(
                line.starts_with("  Ended"),
                "a shortened line keeps its indent: {line}"
            );
        }
        let first = text.find("Outcome of one").unwrap();
        let second = text.find("(two)").unwrap();
        let third = text.find("(three)").unwrap();
        assert!(
            second - first > text.len() - third,
            "the first session gets the most room\n{text}"
        );
    }

    #[test]
    fn a_finished_background_task_is_not_what_the_person_asked() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let now = 100 * DAY;
        record_turn(
            root,
            worked(
                "rel",
                "1",
                "Make a new release",
                "Started.",
                "main",
                now - 3,
            ),
        )
        .unwrap();
        // Kept before turns named their speaker.
        record_turn(
            root,
            worked(
                "rel",
                "2",
                "Background command \"Run the release\" completed (exit code 0)",
                "Released.",
                "main",
                now - 2,
            ),
        )
        .unwrap();
        record_turn(
            root,
            TurnEnd {
                speaker: "Task update".into(),
                ..worked(
                    "rel",
                    "3",
                    "The site deploy finished",
                    "Deployed.",
                    "main",
                    now - 1,
                )
            },
        )
        .unwrap();
        let resume = resume(root, "main", &[], "me", 3, now, &prompt_as_is).unwrap();
        assert_eq!(resume.sessions[0].asked, ["Make a new release"]);
        assert_eq!(resume.sessions[0].ended, "Deployed.");
    }

    #[test]
    fn a_long_outcome_is_shown_with_its_start_and_its_end() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let now = 100 * DAY;
        let outcome = format!(
            "Step one is done. {}Still open: the build is not installed.",
            "Detail of the build. ".repeat(170)
        );
        record_turn(
            root,
            worked("long", "1", "Build it", &outcome, "main", now - 1),
        )
        .unwrap();
        let resume = resume(root, "main", &[], "me", 3, now, &prompt_as_is).unwrap();
        let text = format_resume(&resume, RESUME_BUDGET_CHARS);
        let line = text.lines().find(|l| l.contains("Ended (turn 1)")).unwrap();
        assert!(
            line.starts_with("  Ended (turn 1): Step one is done.")
                && line.ends_with("Still open: the build is not installed.")
                && line.contains(" […] "),
            "{line}"
        );
        assert!(line.chars().count() <= RESUME_ENDED_FIRST + 20, "{line}");
        assert_eq!(clip_middle_line("short", 100), "short");
    }

    #[test]
    fn a_short_session_leaves_its_room_to_a_long_one() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let now = 100 * DAY;
        // 1,900 characters: more than the first session's part of the room
        // when three sessions share it by weight alone.
        let long = format!(
            "Installed. {}Still open: the admin waits for a click.",
            "One more check passed. ".repeat(80)
        );
        record_turn(
            root,
            worked("first", "9", "Install it", &long, "main", now - 1),
        )
        .unwrap();
        record_turn(
            root,
            worked("second", "1", "Merge it", "Merged.", "other", now - 2),
        )
        .unwrap();
        record_turn(
            root,
            worked("third", "1", "Tag it", "Tagged.", "other", now - 3),
        )
        .unwrap();
        let resume = resume(root, "main", &[], "me", 3, now, &prompt_as_is).unwrap();
        let text = format_resume(&resume, RESUME_BUDGET_CHARS);
        assert!(text.chars().count() <= RESUME_BUDGET_CHARS);
        assert!(
            text.contains(&format!(
                "  Ended (turn 9): {}\n",
                one_line(&long, usize::MAX)
            )),
            "whole: nothing left out of the middle\n{text}"
        );
        for line in [
            "  Ended (turn 1): Merged.\n  The person asked last: \"Merge it\"",
            "  Ended (turn 1): Tagged.\n  The person asked last: \"Tag it\"",
        ] {
            assert!(text.contains(line), "{text}");
        }
    }

    #[test]
    fn a_long_outcome_is_shortened_before_what_the_person_asked_is_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let now = 100 * DAY;
        for (i, chat) in ["one", "two", "three"].iter().enumerate() {
            record_turn(
                root,
                worked(
                    chat,
                    "1",
                    &format!("Request of {chat}"),
                    &format!("Outcome of {chat}. {}End of {chat}.", "detail ".repeat(520)),
                    "main",
                    now - 1000 * (i as i64 + 1),
                ),
            )
            .unwrap();
        }
        let resume = resume(root, "main", &[], "me", 3, now, &prompt_as_is).unwrap();
        let text = format_resume(&resume, RESUME_BUDGET_CHARS);
        assert!(
            text.chars().count() <= RESUME_BUDGET_CHARS,
            "{}",
            text.chars().count()
        );
        for chat in ["one", "two", "three"] {
            assert!(
                text.contains(&format!(
                    "End of {chat}.\n  The person asked last: \"Request of {chat}\""
                )),
                "{text}"
            );
        }
    }

    #[test]
    fn a_chat_that_asks_to_go_on_gets_the_turns_before_the_last_one_too() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let now = 100 * DAY;
        for (turn, request, outcome) in [
            ("1", "Plan the release", "Planned: tag, build, publish."),
            ("2", "Build it", "Built for six platforms."),
            (
                "3",
                "Publish it",
                "Published. The site is not deployed yet.",
            ),
        ] {
            record_turn(
                root,
                worked(
                    "rel",
                    turn,
                    request,
                    outcome,
                    "main",
                    now - 10 + turn.parse::<i64>().unwrap(),
                ),
            )
            .unwrap();
        }
        let resume = resume(root, "main", &[], "me", 3, now, &prompt_as_is).unwrap();
        assert_eq!(
            resume.sessions[0]
                .before
                .iter()
                .map(|t| t.turn_id.as_str())
                .collect::<Vec<_>>(),
            ["2", "1"],
            "newest first"
        );
        let plain = format_resume(&resume, RESUME_BUDGET_CHARS);
        assert!(!plain.contains("The turns before that"), "{plain}");
        let deep = format_resume_with(&resume, RESUME_BUDGET_CHARS, 2_000);
        assert!(
            deep.contains(
                "  Ended (turn 3): Published. The site is not deployed yet.\n  The person asked last: \"Publish it\"; before that \"Build it\"\n  The turns before that, oldest first:\n    Turn 1: asked \"Plan the release\"; outcome: Planned: tag, build, publish.\n    Turn 2: asked \"Build it\"; outcome: Built for six platforms.\n"
            ),
            "{deep}"
        );
        assert!(deep.chars().count() <= RESUME_BUDGET_CHARS + 2_000);
        // No room for them: none, and never half a turn.
        assert!(!format_resume_with(&resume, RESUME_BUDGET_CHARS, 60).contains("Turn 2: asked"));
    }

    #[test]
    fn a_turn_ended_twice_keeps_the_outcome_of_the_first_time() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let now = 100 * DAY;
        record_turn(
            root,
            worked(
                "twice",
                "6",
                "Build the release",
                "Built and installed.",
                "main",
                now - 20,
            ),
        )
        .unwrap();
        // The hook fired again for the same turn, without the reply.
        record_turn(
            root,
            worked("twice", "6", "Build the release", "", "main", now - 10),
        )
        .unwrap();
        let turns = all_turns(root);
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0].outcome, "Built and installed.");
        assert!(turns[0].summary.contains("Result: Built and installed."));
        let resume = resume(root, "main", &[], "me", 3, now, &prompt_as_is).unwrap();
        assert_eq!(resume.sessions[0].ended, "Built and installed.");

        // A turn id used again for another request is another turn's line.
        record_turn(root, worked("twice", "6", "Now deploy", "", "main", now)).unwrap();
        assert_eq!(all_turns(root)[0].outcome, "");
    }

    #[test]
    fn a_session_whose_turns_kept_no_outcome_is_shown_with_what_was_asked() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let now = 100 * DAY;
        record_turn(
            root,
            worked("quiet", "1", "Make the chart taller", "", "main", now - 20),
        )
        .unwrap();
        record_turn(
            root,
            worked(
                "quiet",
                "2",
                "And the scale must start at zero",
                "",
                "main",
                now - 10,
            ),
        )
        .unwrap();
        // A session that did leave an outcome, older: it keeps its place.
        record_turn(
            root,
            worked(
                "spoke",
                "1",
                "Fix the legend",
                "The legend is fixed.",
                "main",
                now - 30,
            ),
        )
        .unwrap();
        let resume = resume(root, "main", &[], "me", 3, now, &prompt_as_is).unwrap();
        assert_eq!(resume.sessions.len(), 1);
        assert_eq!(resume.sessions[0].session_id, "spoke");
        let s = &resume.quiet[0];
        assert_eq!(
            (s.session_id.as_str(), s.ended.as_str(), s.turns),
            ("quiet", "", 2)
        );
        let text = format_resume(&resume, RESUME_BUDGET_CHARS);
        assert!(
            text.contains(&format!(
                "  Ended (turn 1): The legend is fixed.\n  The person asked last: \"Fix the legend\"\nSessions whose turns kept no outcome; what they were asked last:\n- {} session \"quiet work\" (quiet), 2 turn(s), this branch: stopped at (turn 2) \"And the scale must start at zero\"\nThe last turns of one session in full:",
                day_of(now - 10)
            )),
            "{text}"
        );
        assert!(text.chars().count() <= RESUME_BUDGET_CHARS + RESUME_QUIET_CHARS);
    }

    #[test]
    fn an_outcome_keeps_its_end() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let outcome = format!(
            "Installed. {}Still open: the admin waits for a click.",
            "x".repeat(3000)
        );
        let kept =
            record_turn(root, worked("s", "1", "Install it", &outcome, "main", DAY)).unwrap();
        assert!(kept.outcome.ends_with("the admin waits for a click."));
    }

    #[test]
    fn the_last_turns_of_one_session_come_in_full_oldest_first() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let now = 100 * DAY;
        let long = format!(
            "Released. {}The second admin still runs the old version.",
            "check ".repeat(150)
        );
        for (turn, request, outcome) in [
            ("1", "Plan the release", "Planned."),
            ("2", "Merge it", "Merged as abc."),
            ("3", "Release it", long.as_str()),
        ] {
            record_turn(
                root,
                worked(
                    "c0ffee11-aaaa",
                    turn,
                    request,
                    outcome,
                    "main",
                    now - 10_000 + turn.parse::<i64>().unwrap(),
                ),
            )
            .unwrap();
        }
        record_turn(
            root,
            worked(
                "c0ffee11-aaaa",
                "4",
                "Now restart the second admin",
                "",
                "main",
                now,
            ),
        )
        .unwrap();
        record_turn(
            root,
            worked("other", "1", "Something else", "Done.", "main", now),
        )
        .unwrap();

        let detail = resume_session(root, "c0ffee", 3, &prompt_as_is).unwrap();
        assert_eq!(
            (detail.session_id.as_str(), detail.turn_count),
            ("c0ffee11-aaaa", 4)
        );
        let text = format_resume_session(&detail, RESUME_SESSION_BUDGET_CHARS);
        assert!(text.starts_with("Session \"c0ffee11-aaaa work\" (c0ffee11-aaaa): the last 3 of 4 kept turn(s), oldest first.\nTurn 2 ("), "{text}");
        assert!(!text.contains("Plan the release"), "{text}");
        assert!(
            text.contains("  Asked: Release it\n  Outcome: Released. check"),
            "{text}"
        );
        assert!(
            text.contains("The second admin still runs the old version."),
            "the newest outcome whole\n{text}"
        );
        assert!(text.contains("Stopped at turn 4 ("), "{text}");
        assert!(
            text.ends_with("no outcome kept: \"Now restart the second admin\""),
            "{text}"
        );

        assert!(resume_session(root, "nope-nope", 3, &prompt_as_is)
            .unwrap_err()
            .contains("no kept turn"));
        assert!(format_resume_session(&detail, 600).chars().count() <= 900);
    }

    fn git(root: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(root)
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// A repository whose `main` merged pull request 7 from `feat/ledger`
    /// with a merge commit. Returns the hash of the commit on the branch.
    fn repo_with_a_merged_pull(root: &Path) -> String {
        git(root, &["init", "-q", "-b", "main"]);
        std::fs::write(root.join("a.txt"), "a").unwrap();
        git(root, &["add", "a.txt"]);
        git(root, &["commit", "-q", "-m", "Start"]);
        git(root, &["checkout", "-q", "-b", "feat/ledger"]);
        std::fs::write(root.join("b.txt"), "b").unwrap();
        git(root, &["add", "b.txt"]);
        git(root, &["commit", "-q", "-m", "Round the ledger total"]);
        let on_branch = git(root, &["rev-parse", "HEAD"]);
        git(root, &["checkout", "-q", "main"]);
        git(
            root,
            &[
                "merge",
                "-q",
                "--no-ff",
                "-m",
                "Merge pull request #7 from owner/feat/ledger",
                "feat/ledger",
            ],
        );
        on_branch
    }

    #[test]
    fn a_merge_commit_names_the_pull_request_and_its_branch() {
        assert_eq!(
            merge_subject("Merge pull request #769 from GaryWenneker/fix/earlier-work-no-noise"),
            Some((769, "fix/earlier-work-no-noise".to_string()))
        );
        assert_eq!(
            merge_subject("Bump tokio (#753)"),
            None,
            "a squash has no branch"
        );
        assert_eq!(merge_subject("Merge branch 'main' into feat/x"), None);
    }

    #[test]
    fn a_turn_belongs_to_the_feature_it_names_or_the_one_that_merged_its_commit() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let hash = repo_with_a_merged_pull(root);
        let pulls = merged_pulls(root);
        assert_eq!(pulls.len(), 1, "{pulls:?}");
        assert_eq!(
            (
                pulls[0].number,
                pulls[0].branch.as_str(),
                pulls[0].commits.as_slice()
            ),
            (7, "feat/ledger", [hash.clone()].as_slice())
        );

        let now = 100 * DAY;
        // Kept before turns named their branch: placed by the commit it made.
        record_turn(
            root,
            TurnEnd {
                commits: vec![format!("{} Round the ledger total", &hash[..9])],
                files: vec!["b.txt".into()],
                ..worked(
                    "old",
                    "1",
                    "The total is off by a cent",
                    "Rounded.",
                    "",
                    now - 3 * DAY,
                )
            },
        )
        .unwrap();
        // Kept before, and it only talked: no feature.
        record_turn(
            root,
            worked(
                "old",
                "2",
                "Why a cent?",
                "Half-up rounding.",
                "",
                now - 3 * DAY + 1,
            ),
        )
        .unwrap();
        // Names its branch itself; a background task's report is not the person's.
        record_turn(
            root,
            worked(
                "new",
                "1",
                "Now the same for refunds",
                "Done for refunds.",
                "feat/ledger",
                now - DAY,
            ),
        )
        .unwrap();
        record_turn(
            root,
            TurnEnd {
                speaker: "Task update".into(),
                ..worked(
                    "new",
                    "2",
                    "The tests finished",
                    "All green.",
                    "feat/ledger",
                    now - DAY + 1,
                )
            },
        )
        .unwrap();
        // A commit no merge commit brought in.
        record_turn(
            root,
            TurnEnd {
                commits: vec!["0123456789ab Something squashed".into()],
                ..worked("other", "1", "Fix the typo", "Fixed.", "", now - 2 * DAY)
            },
        )
        .unwrap();

        let (list, coverage) = features(root);
        assert_eq!(
            coverage,
            FeatureCoverage {
                turns: 5,
                named: 2,
                derived: 1,
                unplaced_with_commits: 1,
                sessions: 3,
                // One feature, and one of its turns was placed by its commit.
                whole_course: 0,
                ..Default::default()
            }
        );
        assert_eq!(list.len(), 1, "{list:?}");
        let f = &list[0];
        assert_eq!((f.feature.as_str(), f.pull), ("feat/ledger", Some(7)));
        assert_eq!(
            (f.turns, f.asked, f.sessions, f.commits, f.files, f.derived),
            (3, 2, 2, 1, 1, 1)
        );
        let text = format_features(&list, &coverage, 20);
        assert!(
            text.starts_with(&format!("3 of 5 kept turn(s) belong to a feature (60.0%): 2 name their branch, 1 got it from a commit a pull request merged. 1 more made a commit that no merge commit brought in.\n0 turn(s) are bound to a spec (0.0%), 0 spec(s) in all; 0 of them were kept before turns were bound and are told now. 0 of 3 session(s) have a bound turn, 0 of them on more than one spec.\n0 of 1 feature(s) are counted over their whole course (0.0%): every turn of theirs named its branch.\n- feat/ledger (pull request 7): 3 turn(s), 2 asked by the person, 0 correction(s), 2 session(s), 1 commit(s), 1 file(s), {} to {}; 1 turn(s) placed by their commits", day_of(now - 3 * DAY), day_of(now - DAY + 1))),
            "{text}"
        );
    }

    #[test]
    fn a_branch_built_on_another_gets_only_its_own_commits() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let ledger = repo_with_a_merged_pull(root);
        // A second branch starts from the first one's tip, not from main.
        git(
            root,
            &["checkout", "-q", "-b", "feat/refunds", "feat/ledger"],
        );
        std::fs::write(root.join("c.txt"), "c").unwrap();
        git(root, &["add", "c.txt"]);
        git(root, &["commit", "-q", "-m", "Round refunds too"]);
        let refunds = git(root, &["rev-parse", "HEAD"]);
        git(root, &["checkout", "-q", "main"]);
        git(
            root,
            &[
                "merge",
                "-q",
                "--no-ff",
                "-m",
                "Merge pull request #8 from owner/feat/refunds",
                "feat/refunds",
            ],
        );
        let pulls = merged_pulls(root);
        assert_eq!(
            pulls
                .iter()
                .map(|p| (p.number, p.commits.clone()))
                .collect::<Vec<_>>(),
            [(8, vec![refunds]), (7, vec![ledger])],
            "newest first, each with its own commit"
        );
    }

    #[test]
    fn a_project_without_git_has_turns_and_no_derived_feature() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(merged_pulls(root).is_empty());
        record_turn(root, worked("s", "1", "Do it", "Done.", "", DAY)).unwrap();
        let (list, coverage) = features(root);
        assert!(list.is_empty());
        assert_eq!(
            (coverage.turns, coverage.named, coverage.derived),
            (1, 0, 0)
        );
    }
}

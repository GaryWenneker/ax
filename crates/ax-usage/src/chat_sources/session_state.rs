//! Durable facts in the agents' own session-state folders: checkpoints, plans
//! and notes, read only (nothing in a vendor folder is ever changed).
//!
//! The chat import reads turns. Some agents also keep what they learned in
//! files of their own: Copilot CLI writes `checkpoints/*.md` (with a
//! `technical_details` part), `plan.md` and `files/*.md` per session; Claude
//! Code keeps topic memories in `projects/<folder>/memory/*.md`; VS Code
//! Copilot keeps memory-tool notes per workspace; Codex keeps what its memory
//! pipeline took from each thread in `memories_<n>.sqlite`. This module finds those
//! files ([`discover`]) and pulls candidate durable facts out of them
//! ([`candidates`]): bullet lines that state a fix, decision, convention or
//! lesson, never PR or ticket status, secrets, code or copied files. What to do
//! with them (dedupe, propose as memories) is the caller's.
//!
//! Every candidate carries a stable key: vendor, session, artifact path and a
//! hash of its text, so a later scan recognises what it already saw.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::{safety, SourceHome, Vendor};

/// The most bytes of one session-state file that are read.
const FILE_MAX_BYTES: u64 = 512 * 1024;
/// The shortest and longest line that can be a durable fact.
const FACT_MIN_CHARS: usize = 40;
const FACT_MAX_CHARS: usize = 400;
/// Candidates one file gives at most.
const PER_FILE_MAX: usize = 12;

/// One session-state file of an agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateFile {
    pub vendor: Vendor,
    /// The vendor's own session id (or the folder name for per-project memories).
    pub session: String,
    /// The folder the session ran in, when the vendor records it.
    pub cwd: Option<PathBuf>,
    pub path: PathBuf,
    /// The path inside the session folder, e.g. `checkpoints/003-fix.md`.
    pub artifact: String,
    /// checkpoint, plan, note or memory.
    pub kind: &'static str,
    pub mtime_ms: i64,
    pub size: u64,
    /// The text, for a memory that is a database row rather than a file
    /// (`path` is then the database with `#` and the row's key).
    pub text: Option<String>,
}

/// A durable fact found in a session-state file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// decision, fix, lesson or convention.
    pub kind: String,
    pub title: String,
    pub body: String,
    /// vendor + session + artifact + content hash: the same fact in the same
    /// file always has the same key, on every machine.
    pub key: String,
}

/// Why a line was left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skip {
    /// PR or ticket status, a date-bound state, a to-do.
    Temporary,
    /// It reads like a credential.
    Secret,
    /// Code, a path or a copied file.
    Copied,
}

fn stamp(path: &Path) -> Option<(i64, u64)> {
    super::file_stamp(path).map(|(m, s)| (m, s.max(0) as u64))
}

fn md_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "md"))
        .collect();
    out.sort();
    out
}

fn push_file(
    out: &mut Vec<StateFile>,
    vendor: Vendor,
    session: &str,
    cwd: &Option<PathBuf>,
    base: &Path,
    path: PathBuf,
    kind: &'static str,
) {
    let Some((mtime_ms, size)) = stamp(&path) else {
        return;
    };
    let artifact = path
        .strip_prefix(base)
        .unwrap_or(&path)
        .to_string_lossy()
        .replace('\\', "/");
    out.push(StateFile {
        vendor,
        session: session.to_string(),
        cwd: cwd.clone(),
        path,
        artifact,
        kind,
        mtime_ms,
        size,
        text: None,
    });
}

/// Copilot CLI: `session-state/<id>/{checkpoints/*.md, plan.md, files/*.md}`,
/// with the folder from the first line of `events.jsonl`.
fn copilot_cli(home: &SourceHome, out: &mut Vec<StateFile>) {
    let dir = super::copilot_cli::session_state_dir(home);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    for entry in entries.flatten() {
        let session_dir = entry.path();
        if !session_dir.is_dir() {
            continue;
        }
        let session = entry.file_name().to_string_lossy().into_owned();
        let cwd = safety::first_line(&session_dir.join("events.jsonl"))
            .and_then(|l| super::copilot_cli::cwd_of_line(&l))
            .map(PathBuf::from);
        for p in md_files(&session_dir.join("checkpoints")) {
            push_file(
                out,
                Vendor::CopilotCli,
                &session,
                &cwd,
                &session_dir,
                p,
                "checkpoint",
            );
        }
        let plan = session_dir.join("plan.md");
        if plan.is_file() {
            push_file(
                out,
                Vendor::CopilotCli,
                &session,
                &cwd,
                &session_dir,
                plan,
                "plan",
            );
        }
        for p in md_files(&session_dir.join("files")) {
            push_file(
                out,
                Vendor::CopilotCli,
                &session,
                &cwd,
                &session_dir,
                p,
                "note",
            );
        }
    }
}

/// The working folder of a Claude Code project folder: the `cwd` of the
/// first transcript line that has one.
fn claude_cwd(project_dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(project_dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "jsonl") {
            continue;
        }
        let Ok(text) = safety::read_text(&path) else {
            continue;
        };
        for line in text.lines().take(50) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
                if let Some(cwd) = v.get("cwd").and_then(|c| c.as_str()) {
                    return Some(PathBuf::from(cwd));
                }
            }
        }
    }
    None
}

/// Claude Code: `projects/<folder>/memory/*.md` (the index `MEMORY.md` left
/// out) and `~/.claude/plans/*.md` (plans name no folder).
fn claude(home: &SourceHome, out: &mut Vec<StateFile>) {
    if let Ok(entries) = std::fs::read_dir(&home.claude_projects) {
        for entry in entries.flatten() {
            let project_dir = entry.path();
            let memory = project_dir.join("memory");
            let files: Vec<PathBuf> = md_files(&memory)
                .into_iter()
                .filter(|p| p.file_name().is_some_and(|n| n != "MEMORY.md"))
                .collect();
            if files.is_empty() {
                continue;
            }
            let folder = entry.file_name().to_string_lossy().into_owned();
            let cwd = claude_cwd(&project_dir);
            for p in files {
                push_file(
                    out,
                    Vendor::Claude,
                    &folder,
                    &cwd,
                    &project_dir,
                    p,
                    "memory",
                );
            }
        }
    }
    let plans = home.home.join(".claude").join("plans");
    for p in md_files(&plans) {
        push_file(out, Vendor::Claude, "plans", &None, &plans, p, "plan");
    }
}

/// Cursor (CLI and IDE share it): `~/.cursor/plans/*.md`; plans name no folder.
fn cursor(home: &SourceHome, out: &mut Vec<StateFile>) {
    let plans = home.home.join(".cursor").join("plans");
    for p in md_files(&plans) {
        push_file(out, Vendor::CursorCli, "plans", &None, &plans, p, "plan");
    }
}

/// VS Code Copilot Chat memory-tool notes per workspace:
/// `Code/User/workspaceStorage/<id>/GitHub.copilot-chat/memory-tool/memories/*.md`,
/// with the folder from that workspace's `workspace.json`.
fn vscode_copilot(home: &SourceHome, out: &mut Vec<StateFile>) {
    let storage = home
        .app_data
        .join("Code")
        .join("User")
        .join("workspaceStorage");
    let Ok(entries) = std::fs::read_dir(&storage) else {
        return;
    };
    for entry in entries.flatten() {
        let ws = entry.path();
        let memories = ws
            .join("GitHub.copilot-chat")
            .join("memory-tool")
            .join("memories");
        let files = md_files(&memories);
        if files.is_empty() {
            continue;
        }
        let cwd = std::fs::read_to_string(ws.join("workspace.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .and_then(|v| v.get("folder").and_then(|f| f.as_str()).map(str::to_string))
            .and_then(|uri| uri.strip_prefix("file://").map(percent_decode))
            .map(PathBuf::from);
        let session = entry.file_name().to_string_lossy().into_owned();
        for p in files {
            push_file(
                out,
                Vendor::VscodeCopilot,
                &session,
                &cwd,
                &memories,
                p,
                "memory",
            );
        }
    }
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(b) = u8::from_str_radix(&text[i + 1..i + 3], 16) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Gemini CLI: the `## Gemini Added Memories` of `~/.gemini/GEMINI.md`
/// (machine-wide, no folder).
fn gemini(home: &SourceHome, out: &mut Vec<StateFile>) {
    let base = home.home.join(".gemini");
    let file = base.join("GEMINI.md");
    if file.is_file() {
        push_file(out, Vendor::Gemini, "global", &None, &base, file, "memory");
    }
}

/// The highest-numbered `<stem>_<n>.sqlite` in `dir` (Codex numbers its
/// databases by schema).
fn newest_db(dir: &Path, stem: &str) -> Option<PathBuf> {
    let prefix = format!("{stem}_");
    let mut best: Option<(u32, PathBuf)> = None;
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(n) = name
            .strip_prefix(&prefix)
            .and_then(|r| r.strip_suffix(".sqlite"))
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        if entry.path().is_file() && best.as_ref().is_none_or(|(b, _)| n > *b) {
            best = Some((n, entry.path()));
        }
    }
    best.map(|(_, p)| p)
}

/// Codex: what its memory pipeline took from each thread
/// (`stage1_outputs.raw_memory` in `~/.codex/memories_<n>.sqlite`), with the
/// thread's folder from `threads.cwd` in `~/.codex/state_<n>.sqlite`, and the
/// Markdown under `~/.codex/memories/` (machine-wide, no folder). The
/// databases are opened read-only (a copy when their log holds changes).
pub async fn discover_codex(home: &SourceHome) -> Vec<StateFile> {
    let codex = home.home.join(".codex");
    let mut out = Vec::new();
    let folder = codex.join("memories");
    for p in md_files(&folder) {
        push_file(
            &mut out,
            Vendor::Codex,
            "memories",
            &None,
            &folder,
            p,
            "memory",
        );
    }
    let Some(db) = newest_db(&codex, "memories") else {
        return out;
    };
    let Ok(opened) = safety::open_sqlite(&db, true).await else {
        return out;
    };
    let rows = sqlx::query_as::<_, (String, i64, String)>(
        "SELECT thread_id, source_updated_at, raw_memory FROM stage1_outputs \
         ORDER BY source_updated_at DESC, thread_id DESC LIMIT 2000",
    )
    .fetch_all(&opened.pool)
    .await
    .unwrap_or_default();
    drop(opened);
    if rows.is_empty() {
        return out;
    }
    let mut cwds: std::collections::HashMap<String, String> = Default::default();
    if let Some(state) = newest_db(&codex, "state") {
        if let Ok(opened) = safety::open_sqlite(&state, true).await {
            cwds = sqlx::query_as::<_, (String, String)>(
                "SELECT id, cwd FROM threads WHERE cwd != ''",
            )
            .fetch_all(&opened.pool)
            .await
            .unwrap_or_default()
            .into_iter()
            .collect();
        }
    }
    let name = db
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    for (thread, updated, memory) in rows {
        if memory.trim().is_empty() || memory.len() as u64 > FILE_MAX_BYTES {
            continue;
        }
        out.push(StateFile {
            vendor: Vendor::Codex,
            cwd: cwds.get(&thread).map(PathBuf::from),
            path: PathBuf::from(format!("{}#{thread}", db.display())),
            artifact: format!("{name}#{thread}"),
            session: thread,
            kind: "memory",
            mtime_ms: updated,
            size: memory.len() as u64,
            text: Some(memory),
        });
    }
    out
}

/// Every session-state file of the given vendors on this machine. Codex keeps
/// its memories in a database: [`discover_codex`] reads those. Cursor's plans
/// are listed under `cursor-cli`.
pub fn discover(home: &SourceHome, vendors: &[Vendor]) -> Vec<StateFile> {
    let mut out = Vec::new();
    for v in vendors {
        match v {
            Vendor::CopilotCli => copilot_cli(home, &mut out),
            Vendor::Claude => claude(home, &mut out),
            Vendor::CursorCli => cursor(home, &mut out),
            Vendor::VscodeCopilot => vscode_copilot(home, &mut out),
            Vendor::Gemini => gemini(home, &mut out),
            // These keep no session-state files ax reads.
            Vendor::Codex
            | Vendor::CursorIde
            | Vendor::Opencode
            | Vendor::Antigravity
            | Vendor::Kiro
            | Vendor::Continue
            | Vendor::Zed
            | Vendor::Hermes
            | Vendor::Jetbrains => {}
        }
    }
    out
}

/// Reads one session-state file (at most [`FILE_MAX_BYTES`]).
pub fn read(file: &StateFile) -> Option<String> {
    if let Some(text) = &file.text {
        return Some(text.clone());
    }
    if file.size > FILE_MAX_BYTES {
        return None;
    }
    safety::read_text(&file.path).ok()
}

fn hash(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .take(10)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The stable key of a fact: vendor, session, artifact and its normalised text.
pub fn fact_key(file: &StateFile, text: &str) -> String {
    let norm: String = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    format!(
        "{}|{}|{}|{}",
        file.vendor.name(),
        file.session,
        file.artifact,
        hash(&norm)
    )
}

/// Section names whose lines are durable knowledge (headings or
/// `<technical_details>`-style tags), lower case.
const DURABLE_SECTIONS: &[&str] = &[
    "technical details",
    "technical_details",
    "decisions",
    "decision",
    "conventions",
    "lessons",
    "lessons learned",
    "learnings",
    "gotchas",
    "notes",
    "key facts",
    "important",
    "constraints",
    "fixes",
    "gemini added memories",
];

/// Section names whose lines are state of the work, never durable.
const TEMPORARY_SECTIONS: &[&str] = &[
    "next steps",
    "next_steps",
    "history",
    "work done",
    "work_done",
    "important files",
    "important_files",
    "todo",
    "todos",
    "status",
    "progress",
    "checkpoint_title",
];

/// Words that mark a line as a lasting fact.
const DURABLE_WORDS: &[&str] = &[
    "always",
    "never",
    "must",
    "should",
    "don't",
    "do not",
    "use ",
    "prefer",
    "instead",
    "because",
    "requires",
    "convention",
    "rule",
    "root cause",
    "fix",
    "fixed",
    "avoid",
    "only works",
    "works only",
    "important",
    "remember",
    "caused by",
    "workaround",
];

fn is_status(lower: &str) -> bool {
    let names_item = lower.contains("pr ")
        || lower.contains("pull request")
        || lower.contains("work item")
        || lower.contains("ticket")
        || lower.contains("dia ")
        || lower.split_whitespace().any(|w| {
            let w = w.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '#' && c != '!');
            (w.starts_with('#') || w.starts_with('!'))
                && w.len() > 3
                && w[1..].chars().all(|c| c.is_ascii_digit())
        });
    let state_words = [
        "merged",
        "approved",
        "draft",
        "pending",
        "waiting",
        "in review",
        "completed",
        "abandoned",
        "published",
        "vote",
        "reviewer",
        "is open",
        "closed",
        "assigned",
    ];
    names_item && state_words.iter().any(|w| lower.contains(w))
}

/// Whether a line is left out, and why.
pub fn skip_reason(line: &str) -> Option<Skip> {
    let lower = line.to_lowercase();
    if ax_memory::redact_secrets(line) != line {
        return Some(Skip::Secret);
    }
    if is_status(&lower)
        || lower.starts_with("[ ]")
        || lower.starts_with("[x]")
        || [
            "today",
            "yesterday",
            "tomorrow",
            "currently",
            "right now",
            "this session",
            "next step",
            "todo",
        ]
        .iter()
        .any(|w| lower.contains(w))
    {
        return Some(Skip::Temporary);
    }
    let code_marks = line.matches('`').count() >= 6
        || line.contains("{ ")
        || line.trim_start().starts_with("$ ")
        || line.contains("();");
    let path_heavy = line
        .split_whitespace()
        .filter(|w| w.matches('/').count() >= 2 || w.matches('\\').count() >= 2)
        .count()
        * 3
        >= line.split_whitespace().count().max(1);
    if code_marks || path_heavy {
        return Some(Skip::Copied);
    }
    None
}

fn kind_of(lower: &str) -> &'static str {
    if ["fix", "root cause", "caused by", "workaround", "bug"]
        .iter()
        .any(|w| lower.contains(w))
    {
        "fix"
    } else if ["decided", "decision", "we chose", "chose ", "agreed"]
        .iter()
        .any(|w| lower.contains(w))
    {
        "decision"
    } else if [
        "always",
        "never",
        "must",
        "convention",
        "rule",
        "do not",
        "don't",
        "prefer",
    ]
    .iter()
    .any(|w| lower.contains(w))
    {
        "convention"
    } else {
        "lesson"
    }
}

fn title_of(text: &str) -> String {
    let first = text
        .split_terminator(['.', ';', ':'])
        .next()
        .unwrap_or(text)
        .trim();
    let mut title: String = first.chars().take(90).collect();
    if first.chars().count() > 90 {
        title = title.trim_end().to_string();
        title.push('…');
    }
    title
}

/// A section heading or tag: `## Technical details`, `<technical_details>`, `**Notes:**`.
fn section_of(line: &str) -> Option<String> {
    let t = line.trim();
    if let Some(h) = t.strip_prefix('#') {
        return Some(
            h.trim_start_matches('#')
                .trim()
                .trim_end_matches(':')
                .to_lowercase(),
        );
    }
    if t.starts_with('<') && t.ends_with('>') && !t.contains(' ') {
        let name = t
            .trim_start_matches("</")
            .trim_start_matches('<')
            .trim_end_matches('>');
        return Some(if t.starts_with("</") {
            String::new()
        } else {
            name.replace('_', " ").to_lowercase()
        });
    }
    if t.starts_with("**") && t.ends_with("**") || t.starts_with("**") && t.ends_with(":**") {
        return Some(t.trim_matches('*').trim_end_matches(':').to_lowercase());
    }
    None
}

/// The text of a list line (`- x`, `* x`, `1. x`), else `None`.
fn bullet(line: &str) -> Option<&str> {
    let t = line.trim_start();
    if let Some(rest) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
        return Some(rest.trim());
    }
    let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && t[digits..].starts_with(". ") {
        return Some(t[digits + 2..].trim());
    }
    None
}

/// What a front matter (`---` … `---`) says: name and description.
fn front_matter(text: &str) -> (Option<String>, Option<String>, &str) {
    let Some(rest) = text.strip_prefix("---") else {
        return (None, None, text);
    };
    let Some(end) = rest.find("\n---") else {
        return (None, None, text);
    };
    let (head, body) = (&rest[..end], &rest[end + 4..]);
    let field = |k: &str| {
        head.lines()
            .find_map(|l| {
                l.trim()
                    .strip_prefix(&format!("{k}:"))
                    .map(|v| v.trim().trim_matches('"').to_string())
            })
            .filter(|v| !v.is_empty())
    };
    (
        field("name"),
        field("description"),
        body.trim_start_matches('\n'),
    )
}

/// The candidate durable facts of a file, and how many lines were left out
/// (temporary, secret, copied).
pub fn candidates(file: &StateFile, text: &str) -> (Vec<Candidate>, usize) {
    let mut out: Vec<Candidate> = Vec::new();
    let mut skipped = 0;
    // A Claude Code, memory-tool or Codex memory is one fact: its name, description and body.
    if file.kind == "memory" && file.vendor != Vendor::Gemini {
        let (name, description, body) = front_matter(text);
        let body: String = body
            .lines()
            .filter(|l| !l.trim_start().starts_with("```"))
            .collect::<Vec<_>>()
            .join("\n");
        let body = body.trim();
        let whole = match &description {
            Some(d) if !body.contains(d.as_str()) => format!("{d}\n{body}"),
            _ => body.to_string(),
        };
        if whole.chars().count() < FACT_MIN_CHARS / 2 {
            return (out, 0);
        }
        if let Some(reason) = skip_reason(&whole) {
            if reason == Skip::Secret {
                return (out, 1);
            }
        }
        let title = name
            .or_else(|| {
                body.lines()
                    .find(|l| l.trim_start().starts_with('#'))
                    .map(|l| l.trim_start_matches('#').trim().to_string())
            })
            .unwrap_or_else(|| title_of(&whole));
        let body: String = whole.chars().take(1_800).collect();
        out.push(Candidate {
            kind: kind_of(&body.to_lowercase()).to_string(),
            title: title.chars().take(120).collect(),
            key: fact_key(file, &body),
            body,
        });
        return (out, skipped);
    }
    // Notes, checkpoints and plans: list lines of durable sections; in a note,
    // a list line anywhere that reads like a lasting fact.
    let mut section = String::new();
    let mut in_code = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            continue;
        }
        if let Some(s) = section_of(line) {
            section = s;
            continue;
        }
        let Some(item) = bullet(line) else {
            continue;
        };
        let durable_section = DURABLE_SECTIONS.iter().any(|d| section == *d);
        let temporary_section = TEMPORARY_SECTIONS.iter().any(|d| section == *d);
        if temporary_section || (!durable_section && file.kind != "note") {
            continue;
        }
        let item = item.trim_start_matches("**").replace("**", "");
        let n = item.chars().count();
        if !(FACT_MIN_CHARS..=FACT_MAX_CHARS).contains(&n) {
            continue;
        }
        let lower = item.to_lowercase();
        if !DURABLE_WORDS.iter().any(|w| lower.contains(w)) {
            continue;
        }
        if skip_reason(&item).is_some() {
            skipped += 1;
            continue;
        }
        let key = fact_key(file, &item);
        if out.iter().any(|c| c.key == key) {
            continue;
        }
        out.push(Candidate {
            kind: kind_of(&lower).to_string(),
            title: title_of(&item),
            body: item.clone(),
            key,
        });
        if out.len() >= PER_FILE_MAX {
            break;
        }
    }
    (out, skipped)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> (tempfile::TempDir, SourceHome) {
        let dir = tempfile::tempdir().unwrap();
        let home = SourceHome::at(dir.path());
        (dir, home)
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    const CHECKPOINT: &str = "<overview>\nFixed the footer build.\n</overview>\n<technical_details>\n- Always run `npm ci` in web-ui before the Rust build, because build.rs reads dist.\n- PR 120876 is approved and must wait for the merge by the owner.\n- The SQLite journal must stay in WAL mode, otherwise the admin feed misses writes.\n- token = ghp_abcdefghijklmnopqrstuvwxyz0123456789ABCD should never be committed again\n- short\n</technical_details>\n<next_steps>\n- Always ask Ann before the release, because she owns the tag.\n</next_steps>\n";

    #[test]
    fn copilot_checkpoints_plans_and_notes_are_found_with_their_folder() {
        let (_d, home) = home();
        let s = home.home.join(".copilot/session-state/cp-1");
        write(
            &s.join("events.jsonl"),
            r#"{"type":"session.start","data":{"context":{"cwd":"/w/app"}}}"#,
        );
        write(&s.join("checkpoints/001-footer.md"), CHECKPOINT);
        write(&s.join("plan.md"), "# Plan\n");
        write(&s.join("files/notes.md"), "- x\n");
        let files = discover(&home, &[Vendor::CopilotCli]);
        let kinds: Vec<(&str, &str)> = files
            .iter()
            .map(|f| (f.kind, f.artifact.as_str()))
            .collect();
        assert_eq!(
            kinds,
            vec![
                ("checkpoint", "checkpoints/001-footer.md"),
                ("plan", "plan.md"),
                ("note", "files/notes.md")
            ]
        );
        assert_eq!(files[0].cwd.as_deref(), Some(Path::new("/w/app")));
        assert_eq!(files[0].session, "cp-1");
    }

    #[test]
    fn durable_lines_are_kept_and_status_secrets_and_next_steps_are_not() {
        let (_d, home) = home();
        let s = home.home.join(".copilot/session-state/cp-1");
        write(&s.join("checkpoints/001.md"), CHECKPOINT);
        let file = &discover(&home, &[Vendor::CopilotCli])[0];
        let (found, skipped) = candidates(file, CHECKPOINT);
        let bodies: Vec<&str> = found.iter().map(|c| c.body.as_str()).collect();
        assert_eq!(bodies.len(), 2, "{bodies:?}");
        assert!(bodies[0].starts_with("Always run `npm ci`"));
        assert!(bodies[1].contains("WAL mode"));
        assert_eq!(found[0].kind, "convention");
        assert_eq!(skipped, 2, "the PR status and the token");
        // The same text gives the same key; another file another key.
        let (again, _) = candidates(file, CHECKPOINT);
        assert_eq!(found[0].key, again[0].key);
        let mut other = file.clone();
        other.artifact = "checkpoints/002.md".into();
        assert_ne!(candidates(&other, CHECKPOINT).0[0].key, found[0].key);
    }

    #[test]
    fn a_claude_memory_file_is_one_fact_with_its_project_folder() {
        let (_d, home) = home();
        let p = home.claude_projects.join("-w-app");
        write(
            &p.join("s1.jsonl"),
            "{\"type\":\"user\",\"cwd\":\"/w/app\"}\n",
        );
        write(&p.join("memory/MEMORY.md"), "- [x](x.md)\n");
        write(
            &p.join("memory/no-symlink.md"),
            "---\nname: No node_modules symlink\ndescription: build.rs runs npm ci, which empties a symlinked node_modules\n---\nNever symlink node_modules in a build worktree; run npm ci instead.\n",
        );
        let files = discover(&home, &[Vendor::Claude]);
        assert_eq!(files.len(), 1, "MEMORY.md is the index, not a memory");
        assert_eq!(files[0].cwd.as_deref(), Some(Path::new("/w/app")));
        let text = read(&files[0]).unwrap();
        let (found, _) = candidates(&files[0], &text);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, "No node_modules symlink");
        assert!(found[0].body.contains("empties a symlinked node_modules"));
        assert_eq!(found[0].kind, "convention");
    }

    #[test]
    fn vendors_without_a_folder_give_nothing_and_plans_have_no_project() {
        let (_d, home) = home();
        write(&home.home.join(".cursor/plans/a.plan.md"), "# Plan\n");
        write(&home.home.join(".gemini/GEMINI.md"), "## Gemini Added Memories\n- Always answer in English when the user writes Dutch to the agent.\n");
        let files = discover(&home, &Vendor::ALL);
        assert!(files.iter().all(|f| f.cwd.is_none()));
        let gem = files.iter().find(|f| f.vendor == Vendor::Gemini).unwrap();
        let (found, _) = candidates(gem, &read(gem).unwrap());
        assert_eq!(found.len(), 1);
        assert!(discover(&home, &[Vendor::Codex]).is_empty());
    }
}

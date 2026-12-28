//! What a turn did: the build, test and version-control commands an agent ran,
//! with their exit status, and the text its edits replaced.
//!
//! Off unless the project turns it on: `history.actions` in `ax.json` is `off`
//! (the default), `commands` or `edits` (commands and edits). Reading an agent's
//! tool calls is a wider reach than reading what was said, so nothing here runs
//! for a project that did not ask for it.
//!
//! - A command is kept when its program is on the allowlist ([`tool_of`]) and
//!   it is not destructive ([`is_destructive`]). One shell call can hold several
//!   commands; each is one line. The exit status of the call is given to a
//!   command only where the shell's rules leave no doubt ([`statuses`]): a
//!   command whose output is piped to another has no status of its own.
//! - An edit keeps the path, the text it replaced and a fingerprint of the
//!   lines it wrote, for [`EDIT_DAYS`] days. The fingerprints tie a function's
//!   current source to the turns that wrote it ([`behind`]).
//!
//! The store is two files in `.ax/intel/`: `commands.jsonl` and `edits.jsonl`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{append_line, clip, ensure_dir, intel_dir, minute_of, now_ms, read_lines, TurnDigest};

const COMMANDS_FILE: &str = "commands.jsonl";
const EDITS_FILE: &str = "edits.jsonl";
/// Most commands kept; the oldest go when the file passes this.
const MAX_COMMANDS: usize = 20_000;
/// What is left after the oldest went.
const KEPT_COMMANDS: usize = 15_000;
/// How long an edit is kept.
pub const EDIT_DAYS: i64 = 30;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// Most text of one edit's replaced bytes that is kept.
const MAX_REPLACED: usize = 64 * 1024;
/// Most bytes of `edits.jsonl`; the oldest edits go when it passes this.
const MAX_EDITS_BYTES: u64 = 32 * 1024 * 1024;
const MAX_LINE_CHARS: usize = 300;
const MAX_ERROR_LINES: usize = 3;
const MAX_ERROR_CHARS: usize = 200;
/// Most line fingerprints kept of one edit.
const MAX_WROTE: usize = 200;
/// A line shorter than this says too little to tie an edit to a function.
const MIN_WROTE_CHARS: usize = 12;
/// How much of the end of a transcript the stop hook reads.
const TAIL_BYTES: u64 = 4 * 1024 * 1024;

// ------------------------------------------------------------------- mode

/// The project's `history.actions` setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mode {
    Off,
    Commands,
    Edits,
}

impl Mode {
    pub const OPTIONS: &'static [(&'static str, &'static str)] = &[
        ("off", "Off"),
        ("commands", "Commands"),
        ("edits", "Commands and edits"),
    ];

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "off" => Some(Self::Off),
            "commands" => Some(Self::Commands),
            "edits" => Some(Self::Edits),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Commands => "commands",
            Self::Edits => "edits",
        }
    }
}

/// The mode an `ax.json` names; anything it does not name clearly is off.
pub fn mode_of(ax_json: &Value) -> Mode {
    ax_json
        .get("history")
        .and_then(|h| h.get("actions"))
        .and_then(Value::as_str)
        .and_then(Mode::parse)
        .unwrap_or(Mode::Off)
}

/// The mode of the project at `root`.
pub fn mode(root: &Path) -> Mode {
    std::fs::read_to_string(root.join("ax.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .map(|json| mode_of(&json))
        .unwrap_or(Mode::Off)
}

// ---------------------------------------------------------------- records

/// Whether a command passed, by the exit status of its shell call.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Passed,
    Failed,
    /// The call's exit status does not say: the command was piped, ran in the
    /// background, or another command of the call decided the status.
    #[default]
    Unknown,
}

/// What a kept command is for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// It builds, tests or lints: a check of the code.
    Check,
    /// Version control.
    Vcs,
    /// A build tool doing something else (`cargo add`, `npm install`).
    #[default]
    Other,
}

/// One command an agent ran.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Command {
    /// The tool call's id and the command's place in it: one call is read once.
    pub id: String,
    pub session: String,
    pub at_ms: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub branch: String,
    /// The program: `cargo`, `git`, `pytest`.
    pub tool: String,
    pub kind: Kind,
    /// The command on one line, with what looks like a secret masked.
    pub line: String,
    /// The exit status of the shell call it was part of.
    pub exit: Option<i32>,
    pub status: Status,
    /// For a command that failed: the lines of its output that name the failure.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
}

/// One edit an agent made to a file of the project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Edit {
    pub id: String,
    pub session: String,
    pub at_ms: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub branch: String,
    /// Relative to the project, with `/`.
    pub path: String,
    /// `Edit`, `MultiEdit` or `Write`.
    pub tool: String,
    /// The text the edit replaced. For `Write` the whole file as it was.
    pub replaced: String,
    /// `replaced` was longer than ax keeps and is cut.
    pub cut: bool,
    /// The file did not exist before.
    pub created: bool,
    /// Fingerprints of the lines the edit wrote.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub wrote: Vec<u64>,
}

/// What one reading of a transcript found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    pub commands: Vec<Command>,
    pub edits: Vec<Edit>,
}

/// How many of them were new and are now kept.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Recorded {
    pub commands: usize,
    pub edits: usize,
}

// ------------------------------------------------------- reading a shell call

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    And,
    Or,
    Seq,
    Pipe,
    Background,
    End,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Segment {
    text: String,
    after: Op,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ctx {
    Single,
    Double,
    Tick,
    /// `$(` or a plain `(` inside one.
    Paren,
}

/// Words that open a loop, a branch or a group: such a call is not a plain
/// list of commands, and nothing of it is kept.
const KEYWORDS: &[&str] = &[
    "for", "while", "until", "if", "case", "select", "function", "{", "}", "do", "done", "then",
    "else", "elif", "fi", "esac", "!", "[[", "[", "test", "coproc",
];

/// The commands of one shell call, in order, with what joins each to the next.
/// `None`: the call is not a plain list of commands (a loop, a group, a quote
/// that never closes).
fn split_call(call: &str) -> Option<Vec<Segment>> {
    let chars: Vec<char> = call.chars().collect();
    let mut stack: Vec<Ctx> = Vec::new();
    let mut cur = String::new();
    let mut out: Vec<Segment> = Vec::new();
    let mut heredocs: Vec<String> = Vec::new();
    let mut i = 0;
    let end = |cur: &mut String, out: &mut Vec<Segment>, op: Op| -> bool {
        let text = one_spaced(cur);
        cur.clear();
        if text.is_empty() {
            // `a; ; b` and a newline after `&&` are fine; `&& &&` is not.
            return matches!(op, Op::Seq | Op::End) || out.last().is_some_and(|s| s.after != op);
        }
        out.push(Segment { text, after: op });
        true
    };
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        match stack.last().copied() {
            Some(Ctx::Single) => {
                if c == '\'' {
                    stack.pop();
                }
                cur.push(if c == '\n' { ' ' } else { c });
                i += 1;
                continue;
            }
            Some(Ctx::Double) => {
                if c == '\\' {
                    cur.push(c);
                    if let Some(n) = next {
                        cur.push(if n == '\n' { ' ' } else { n });
                    }
                    i += 2;
                    continue;
                }
                if c == '$' && next == Some('(') {
                    stack.push(Ctx::Paren);
                    cur.push_str("$(");
                    i += 2;
                    continue;
                }
                if c == '"' {
                    stack.pop();
                } else if c == '`' {
                    stack.push(Ctx::Tick);
                }
                cur.push(if c == '\n' { ' ' } else { c });
                i += 1;
                continue;
            }
            Some(Ctx::Tick) => {
                if c == '\\' {
                    cur.push(c);
                    if let Some(n) = next {
                        cur.push(if n == '\n' { ' ' } else { n });
                    }
                    i += 2;
                    continue;
                }
                if c == '`' {
                    stack.pop();
                }
                cur.push(if c == '\n' { ' ' } else { c });
                i += 1;
                continue;
            }
            Some(Ctx::Paren) | None => {}
        }
        let top = stack.is_empty();
        match c {
            '\\' => {
                if next == Some('\n') {
                    cur.push(' ');
                } else {
                    cur.push(c);
                    if let Some(n) = next {
                        cur.push(n);
                    }
                }
                i += 2;
                continue;
            }
            '\'' => stack.push(Ctx::Single),
            '"' => stack.push(Ctx::Double),
            '`' => stack.push(Ctx::Tick),
            '$' if next == Some('(') => {
                stack.push(Ctx::Paren);
                cur.push_str("$(");
                i += 2;
                continue;
            }
            '(' => {
                if top && cur.trim().is_empty() {
                    return None;
                }
                stack.push(Ctx::Paren);
            }
            ')' => {
                if !top {
                    stack.pop();
                }
            }
            '#' if cur.is_empty() || cur.ends_with(char::is_whitespace) => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            '<' if next == Some('<') && chars.get(i + 2) != Some(&'<') => {
                // A here-document: its body is text, not commands.
                let mut j = i + 2;
                if chars.get(j) == Some(&'-') {
                    j += 1;
                }
                while chars.get(j).is_some_and(|c| *c == ' ' || *c == '\t') {
                    j += 1;
                }
                let mut word = String::new();
                while let Some(&w) = chars.get(j) {
                    if w.is_whitespace() || matches!(w, ';' | '&' | '|' | ')' | '<' | '>') {
                        break;
                    }
                    word.push(w);
                    j += 1;
                }
                let name: String = word
                    .chars()
                    .filter(|c| !matches!(c, '\'' | '"' | '\\'))
                    .collect();
                if name.is_empty() {
                    return None;
                }
                cur.push_str("<<");
                cur.push_str(&name);
                heredocs.push(name);
                i = j;
                continue;
            }
            '<' if next == Some('<') => {
                cur.push_str("<<<");
                i += 3;
                continue;
            }
            '\n' => {
                i += 1;
                for name in heredocs.drain(..) {
                    loop {
                        if i >= chars.len() {
                            break;
                        }
                        let start = i;
                        while i < chars.len() && chars[i] != '\n' {
                            i += 1;
                        }
                        let line: String = chars[start..i].iter().collect();
                        i = (i + 1).min(chars.len());
                        if line.trim() == name {
                            break;
                        }
                    }
                }
                if top {
                    if !end(&mut cur, &mut out, Op::Seq) {
                        return None;
                    }
                } else {
                    cur.push(' ');
                }
                continue;
            }
            '&' if top && next == Some('&') => {
                if !end(&mut cur, &mut out, Op::And) {
                    return None;
                }
                i += 2;
                continue;
            }
            '|' if top && next == Some('|') => {
                if !end(&mut cur, &mut out, Op::Or) {
                    return None;
                }
                i += 2;
                continue;
            }
            '|' if top => {
                if !end(&mut cur, &mut out, Op::Pipe) {
                    return None;
                }
                i += if next == Some('&') { 2 } else { 1 };
                continue;
            }
            ';' if top => {
                if next == Some(';') || !end(&mut cur, &mut out, Op::Seq) {
                    return None;
                }
                i += 1;
                continue;
            }
            '&' if top => {
                // `2>&1`, `>&2` and `&>file` redirect; a lone `&` runs in the background.
                let redirect = next == Some('>') || cur.ends_with('>') || cur.ends_with('<');
                if !redirect {
                    if !end(&mut cur, &mut out, Op::Background) {
                        return None;
                    }
                    i += 1;
                    continue;
                }
            }
            _ => {}
        }
        cur.push(c);
        i += 1;
    }
    if !stack.is_empty() {
        return None;
    }
    if !end(&mut cur, &mut out, Op::End) {
        return None;
    }
    if let Some(last) = out.last_mut() {
        if last.after == Op::Seq {
            last.after = Op::End;
        }
    }
    Some(out)
}

fn one_spaced(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The first words of a command, quotes taken off.
fn words(segment: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut any = false;
    for c in segment.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => cur.push(c),
            None if c == '\'' || c == '"' => {
                quote = Some(c);
                any = true;
            }
            None if c.is_whitespace() => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                    if out.len() >= 24 {
                        return out;
                    }
                }
            }
            None => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn is_assignment(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else {
        return false;
    };
    !name.is_empty()
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !name.starts_with(|c: char| c.is_ascii_digit())
}

/// Commands that are taken to have worked: they set the scene for the next.
const NEUTRAL: &[&str] = &[
    "cd", "export", "echo", "printf", "true", ":", "set", "pwd", "source", ".", "unset", "umask",
    "pushd", "popd",
];

/// Programs that pass their input on and end in 0 on any input. After `set -o
/// pipefail` a pipeline that fails behind one of these failed before it.
/// `grep` is not one: it ends in 1 when nothing matches.
const QUIET_FILTERS: &[&str] = &[
    "tail", "head", "tee", "cat", "cut", "sort", "uniq", "wc", "tr", "nl", "fold", "column",
];

/// A command killed by the closed pipe of the one after it (`128 + SIGPIPE`).
const EXIT_SIGPIPE: i32 = 141;

const CHECK_TOOLS: &[&str] = &[
    "cargo",
    "npm",
    "pnpm",
    "yarn",
    "bun",
    "deno",
    "make",
    "cmake",
    "ctest",
    "ninja",
    "just",
    "go",
    "gradle",
    "gradlew",
    "mvn",
    "mvnw",
    "dotnet",
    "msbuild",
    "pytest",
    "tox",
    "nox",
    "ruff",
    "mypy",
    "pyright",
    "uv",
    "poetry",
    "eslint",
    "tsc",
    "jest",
    "vitest",
    "playwright",
    "prettier",
    "biome",
    "swift",
    "xcodebuild",
    "bazel",
    "rustc",
    "rustfmt",
    "zig",
    "phpunit",
    "composer",
    "bundle",
    "rake",
    "rspec",
    "mix",
    "sbt",
    "flutter",
    "dart",
    "node",
    "unittest",
];
const VCS_TOOLS: &[&str] = &["git", "gh", "jj", "hg", "svn"];
/// Tools that only ever check.
const PURE_CHECKS: &[&str] = &[
    "pytest",
    "tox",
    "nox",
    "ruff",
    "mypy",
    "pyright",
    "eslint",
    "tsc",
    "jest",
    "vitest",
    "playwright",
    "ctest",
    "phpunit",
    "rspec",
    "unittest",
];
/// Python modules `python -m` runs that are build or test tools.
const PY_MODULES: &[&str] = &["pytest", "unittest", "mypy", "ruff", "tox", "nox", "build"];
/// A subcommand, script or target with one of these names checks the code.
const CHECK_WORDS: &[&str] = &[
    "test",
    "tests",
    "build",
    "check",
    "clippy",
    "fmt",
    "format",
    "lint",
    "typecheck",
    "vet",
    "verify",
    "bench",
    "nextest",
    "doc",
    "compile",
    "e2e",
    "ci",
];

fn base_name(word: &str) -> String {
    let name = word.rsplit(['/', '\\']).next().unwrap_or(word);
    let name = name.to_ascii_lowercase();
    name.strip_suffix(".exe")
        .or_else(|| name.strip_suffix(".cmd"))
        .unwrap_or(&name)
        .to_string()
}

/// The allowlisted program a command runs and where its own words start.
/// Assignments and `env`, `time`, `timeout`, `nice`, `command`, `nohup` before
/// it are skipped. `python -m pytest` is `pytest`; a plain `python script.py`
/// or `node script.js` is not a build tool and gives `None`.
pub fn tool_of(words: &[String]) -> Option<(String, usize)> {
    let mut i = 0;
    while i < words.len() {
        let w = words[i].as_str();
        if is_assignment(w) || matches!(w, "env" | "time" | "command" | "nohup" | "exec") {
            i += 1;
        } else if matches!(w, "timeout" | "nice") {
            i += 1;
            while words.get(i).is_some_and(|a| a.starts_with('-')) {
                i += if words[i] == "-n" || words[i] == "-s" || words[i] == "-k" {
                    2
                } else {
                    1
                };
            }
            if w == "timeout" {
                i += 1;
            }
        } else {
            break;
        }
    }
    let first = words.get(i)?;
    let base = base_name(first);
    if matches!(base.as_str(), "python" | "python3" | "py") {
        let m = words[i..].iter().position(|w| w == "-m")?;
        let module = words.get(i + m + 1)?.to_ascii_lowercase();
        return PY_MODULES
            .contains(&module.as_str())
            .then_some((module, i + m + 1));
    }
    if base == "node" {
        return words[i..]
            .iter()
            .any(|w| w == "--test")
            .then_some((base, i));
    }
    (CHECK_TOOLS.contains(&base.as_str()) || VCS_TOOLS.contains(&base.as_str()))
        .then_some((base, i))
}

/// The word that says what the tool was asked to do: `test` in
/// `cargo +nightly test -p x` and in `npm run test`.
fn subject_of(words: &[String], at: usize) -> Option<String> {
    words[at + 1..]
        .iter()
        .filter(|w| !w.starts_with('-') && !w.starts_with('+'))
        .find(|w| !matches!(w.as_str(), "run" | "run-script" | "exec" | "x"))
        .map(|w| w.to_ascii_lowercase())
}

fn kind_of(tool: &str, words: &[String], at: usize) -> Kind {
    if VCS_TOOLS.contains(&tool) {
        return Kind::Vcs;
    }
    if PURE_CHECKS.contains(&tool) || tool == "node" {
        return Kind::Check;
    }
    match subject_of(words, at) {
        Some(subject) => {
            let stem = subject.split([':', '-', '_']).next().unwrap_or("");
            if CHECK_WORDS.contains(&subject.as_str())
                || CHECK_WORDS.contains(&stem)
                || PURE_CHECKS.contains(&subject.as_str())
            {
                Kind::Check
            } else {
                Kind::Other
            }
        }
        // A bare `make`, `ninja` or `tsc` builds.
        None => Kind::Check,
    }
}

/// Words that make any kept tool's command one ax never keeps and never
/// proposes: it deletes, overwrites or publishes.
const DESTRUCTIVE_WORDS: &[&str] = &[
    "clean",
    "distclean",
    "purge",
    "prune",
    "destroy",
    "drop",
    "wipe",
    "nuke",
    "publish",
    "unpublish",
    "deploy",
    "release",
    "uninstall",
    "yank",
    "delete",
    "erase",
];
/// The same as part of a script or target name: `clean-all`, `deploy:prod`.
const DESTRUCTIVE_PARTS: &[&str] = &[
    "clean", "deploy", "publish", "release", "destroy", "purge", "wipe", "delete",
];
const DESTRUCTIVE_FLAGS: &[&str] = &["--force", "--prune", "--delete"];
/// For a version-control tool these also rewrite history, throw work away or
/// change something for others.
const VCS_DESTRUCTIVE: &[&str] = &[
    "reset",
    "rebase",
    "filter-branch",
    "filter-repo",
    "--force-with-lease",
    "--hard",
    "--amend",
    "--mirror",
    "restore",
    "revert",
    "expire",
    "close",
    "merge",
    "-d",
    "-X",
    "--method",
    "clear",
    "stash",
    "gc",
    "rm",
    "remove",
    "update-ref",
    "reflog",
    "worktree",
    "--discard-changes",
];
/// Tools whose words after the tool are script or target names.
const TARGET_TOOLS: &[&str] = &[
    "make", "just", "ninja", "rake", "npm", "pnpm", "yarn", "bun",
];

/// Whether a kept tool's command deletes, overwrites, rewrites history or
/// publishes. Conservative: a word that can mean one of those is enough.
pub fn is_destructive(tool: &str, words: &[String], at: usize) -> bool {
    let rest = &words[(at + 1).min(words.len())..];
    let parted = |w: &str| {
        w.split([':', '-', '_', '.'])
            .any(|part| DESTRUCTIVE_PARTS.contains(&part))
    };
    let subject = subject_of(words, at);
    for w in rest {
        if w.starts_with('-') {
            if DESTRUCTIVE_FLAGS.contains(&w.as_str()) {
                return true;
            }
            continue;
        }
        let lower = w.to_ascii_lowercase();
        if DESTRUCTIVE_WORDS.contains(&lower.as_str())
            || (TARGET_TOOLS.contains(&tool) && parted(&lower))
        {
            return true;
        }
    }
    if subject.as_deref().is_some_and(parted) {
        return true;
    }
    if !VCS_TOOLS.contains(&tool) {
        return false;
    }
    if rest.iter().any(|w| {
        VCS_DESTRUCTIVE.contains(&w.as_str())
            // `-f` and `-D`, alone or in a cluster such as `-fd`.
            || (w.starts_with('-')
                && !w.starts_with("--")
                && w.chars().any(|c| c == 'f' || c == 'D'))
    }) {
        return true;
    }
    match rest
        .iter()
        .find(|w| !w.starts_with('-'))
        .map(String::as_str)
    {
        // `git checkout -- file`, `git checkout .` and `-B`/`-C` overwrite.
        Some("checkout" | "switch") => rest
            .iter()
            .any(|w| matches!(w.as_str(), "--" | "." | "-B" | "-C")),
        Some("push") => rest
            .iter()
            .any(|w| w.starts_with('+') || w.starts_with(':')),
        Some("branch" | "tag") => rest.iter().any(|w| w == "-M" || w == "-m"),
        _ => false,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Class {
    Neutral,
    Kept {
        tool: String,
        kind: Kind,
    },
    /// On the allowlist, and destructive: it counts for the status, and is not kept.
    Dropped,
    /// One of [`QUIET_FILTERS`].
    Filter,
    Other,
}

/// `None`: the command opens a loop, a branch or a group.
fn class_of(segment: &str) -> Option<Class> {
    let words = words(segment);
    let Some(first) = words.first() else {
        return Some(Class::Neutral);
    };
    if KEYWORDS.contains(&first.as_str()) {
        return None;
    }
    if words.iter().all(|w| is_assignment(w)) || NEUTRAL.contains(&first.as_str()) {
        return Some(Class::Neutral);
    }
    Some(match tool_of(&words) {
        Some((tool, at)) if is_destructive(&tool, &words, at) => Class::Dropped,
        Some((tool, at)) => {
            let kind = kind_of(&tool, &words, at);
            Class::Kept { tool, kind }
        }
        None if QUIET_FILTERS.contains(&first.as_str()) => Class::Filter,
        None => Class::Other,
    })
}

/// What the exit status of a shell call says about each of its commands.
///
/// - A command piped into another has no status of its own.
/// - `a || b` and `a &` hide which one decided: nothing is said.
/// - Status 0: a command passed when nothing after it could have run without
///   it passing, which is every command up to the end joined by `&&` only.
///   After `set -o pipefail` that holds for a piped command too, and a
///   pipeline that fails behind `tail`, `head` or another quiet filter failed
///   in the command before it.
/// - Another status: the commands after the last `;` or newline can have
///   failed. A command failed when it is the only one of them that is not a
///   scene-setter (`cd`, `export`), and the output does not say the `cd` failed.
fn statuses(
    segments: &[Segment],
    classes: &[Class],
    exit: Option<i32>,
    output: &str,
) -> Vec<Status> {
    let unknown = vec![Status::Unknown; segments.len()];
    let Some(exit) = exit else {
        return unknown;
    };
    if segments
        .iter()
        .any(|s| matches!(s.after, Op::Or | Op::Background))
    {
        return unknown;
    }
    let last_list = segments
        .iter()
        .rposition(|s| s.after == Op::Seq)
        .map_or(0, |i| i + 1);
    let ends_pipeline = |i: usize| matches!(segments[i].after, Op::And | Op::End);
    // With `set -o pipefail` a pipeline that ends in 0 had no command fail.
    let pipefail = segments
        .iter()
        .any(|s| s.text.starts_with("set ") && s.text.contains("pipefail"));
    let mut out = unknown;
    if exit == 0 {
        for (i, status) in out.iter_mut().enumerate().skip(last_list) {
            if ends_pipeline(i) || pipefail {
                *status = Status::Passed;
            }
        }
        return out;
    }
    // Without `pipefail` the status is that of each pipeline's last command.
    // With it, any command of the pipeline can have set it, except a filter
    // that never fails. A command the next one hung up on says nothing.
    let piped = segments[last_list..].iter().any(|s| s.after == Op::Pipe);
    if pipefail && piped && exit == EXIT_SIGPIPE {
        return out;
    }
    let can_fail: Vec<usize> = (last_list..segments.len())
        .filter(|i| classes[*i] != Class::Neutral)
        .filter(|i| {
            if pipefail {
                classes[*i] != Class::Filter
            } else {
                ends_pipeline(*i)
            }
        })
        .collect();
    let cd_failed = output
        .lines()
        .take(6)
        .any(|l| l.contains("cd: ") && l.contains("o such file"));
    if let [only] = can_fail[..] {
        if !cd_failed {
            out[only] = Status::Failed;
        }
    }
    out
}

/// One kept command of a shell call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallCommand {
    pub tool: String,
    pub kind: Kind,
    pub line: String,
    pub status: Status,
}

/// The commands of one shell call that ax keeps, each with what the call's
/// exit status says about it. `output` is only read for a failed `cd`.
pub fn commands_of(call: &str, exit: Option<i32>, output: &str) -> Vec<CallCommand> {
    let Some(segments) = split_call(call) else {
        return Vec::new();
    };
    let mut classes = Vec::with_capacity(segments.len());
    for s in &segments {
        match class_of(&s.text) {
            Some(class) => classes.push(class),
            None => return Vec::new(),
        }
    }
    let statuses = statuses(&segments, &classes, exit, output);
    segments
        .iter()
        .zip(classes)
        .zip(statuses)
        .filter_map(|((segment, class), status)| match class {
            Class::Kept { tool, kind } => Some(CallCommand {
                tool,
                kind,
                line: clip(&crate::redact_secrets(&segment.text), MAX_LINE_CHARS),
                status,
            }),
            _ => None,
        })
        .collect()
}

fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for n in chars.by_ref() {
                if n.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// The lines of a failed command's output that name the failure.
pub fn error_lines(output: &str) -> Vec<String> {
    const MARKS: &[&str] = &[
        "error",
        "failed",
        "panicked",
        "fatal:",
        "exception",
        "not found",
        "cannot ",
        "undefined",
        "denied",
        "no such",
    ];
    let mut out: Vec<String> = Vec::new();
    for line in strip_ansi(output).lines() {
        let line = one_spaced(line);
        let lower = line.to_lowercase();
        if line.len() < 8 || !MARKS.iter().any(|m| lower.contains(m)) {
            continue;
        }
        let line = clip(&crate::redact_secrets(&line), MAX_ERROR_CHARS);
        if !out.contains(&line) {
            out.push(line);
        }
        if out.len() >= MAX_ERROR_LINES {
            break;
        }
    }
    out
}

// ------------------------------------------------------ reading a transcript

fn fnv(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Fingerprints of the lines of `text` that say enough to recognise them.
pub fn line_prints(text: &str) -> Vec<u64> {
    let mut seen = HashSet::new();
    text.lines()
        .map(str::trim)
        .filter(|l| l.chars().count() >= MIN_WROTE_CHARS && l.chars().any(char::is_alphanumeric))
        .map(fnv)
        .filter(|h| seen.insert(*h))
        .take(MAX_WROTE)
        .collect()
}

/// A file whose name says it holds secrets: no edit of it is kept.
fn secret_path(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    name.starts_with(".env")
        || name.starts_with("id_rsa")
        || name.starts_with("id_ed25519")
        || name.contains("credential")
        || name.contains("secret")
        || [".pem", ".key", ".p12", ".pfx", ".keystore"]
            .iter()
            .any(|ext| name.ends_with(ext))
}

/// `path` relative to `root` with `/`, when it is inside the project and not
/// in `.git` or `.ax`.
fn project_path(roots: &[PathBuf], cwd: Option<&str>, path: &str) -> Option<String> {
    let path = Path::new(path);
    let whole: PathBuf = if path.is_absolute() {
        path.to_path_buf()
    } else {
        Path::new(cwd?).join(path)
    };
    let rel = below_a_root(roots, &whole)?;
    let mut parts = Vec::new();
    for part in rel.components() {
        match part {
            Component::Normal(p) => parts.push(p.to_string_lossy().into_owned()),
            Component::CurDir => {}
            _ => return None,
        }
    }
    let first = parts.first()?;
    (first != ".git" && first != ".ax").then(|| parts.join("/"))
}

/// The project's folder as ax was given it, and its real path when that is
/// another one.
fn roots_of(root: &Path) -> Vec<PathBuf> {
    let mut roots = vec![root.to_path_buf()];
    if let Ok(real) = std::fs::canonicalize(root) {
        if real != root {
            roots.push(real);
        }
    }
    roots
}

/// `whole` below one of `roots`. The agent names a file as it opened it and
/// ax knows the project by its real path, so a path with no root in front of
/// it is resolved first: a project behind a link, and every path on Windows,
/// where a real path starts with `\\?\`.
fn below_a_root(roots: &[PathBuf], whole: &Path) -> Option<PathBuf> {
    let below = |path: &Path| {
        roots
            .iter()
            .find_map(|root| path.strip_prefix(root).ok().map(Path::to_path_buf))
    };
    below(whole).or_else(|| below(&real_path(whole)?))
}

/// The real path of `path`: that of its nearest folder that exists, with the
/// rest behind it. The file an edit names can be gone again.
fn real_path(path: &Path) -> Option<PathBuf> {
    let mut rest = Vec::new();
    let mut at = path;
    loop {
        if let Ok(real) = std::fs::canonicalize(at) {
            return Some(rest.iter().rev().fold(real, |whole, part| whole.join(part)));
        }
        rest.push(at.file_name()?);
        at = at.parent()?;
    }
}

fn kept_replaced(text: &str) -> (String, bool) {
    let text = crate::redact_secrets(text);
    if text.len() <= MAX_REPLACED {
        return (text, false);
    }
    let mut end = MAX_REPLACED;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (text[..end].to_string(), true)
}

struct Call {
    name: String,
    input: Value,
}

fn result_text(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .filter_map(|item| item.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// The exit status a Claude Code shell result gives: 0 when it is no error,
/// the number after `Exit code` when it is one. `None`: the call did not run
/// to its end (refused, interrupted, sent to the background).
fn claude_exit(result: &Value, line: &Value, input: &Value) -> Option<(i32, String)> {
    let extra = line.get("toolUseResult");
    let flag = |name: &str| {
        extra
            .and_then(|e| e.get(name))
            .is_some_and(|v| v.as_bool() == Some(true) || v.is_string())
    };
    if input.get("run_in_background").and_then(Value::as_bool) == Some(true)
        || flag("interrupted")
        || flag("backgroundTaskId")
    {
        return None;
    }
    let text = result_text(result.get("content").unwrap_or(&Value::Null));
    if result.get("is_error").and_then(Value::as_bool) != Some(true) {
        return Some((0, text));
    }
    let rest = text.strip_prefix("Exit code ")?;
    let (code, output) = rest.split_once('\n').unwrap_or((rest, ""));
    Some((code.trim().parse().ok()?, output.to_string()))
}

/// The commands and edits in a Claude Code transcript (JSON lines) that
/// `mode` asks for. Side chains are left out, as the chat import leaves them
/// out. A call without its result in `text` is not read.
pub fn from_claude_transcript(text: &str, mode: Mode, root: &Path) -> Found {
    let mut found = Found::default();
    if mode == Mode::Off {
        return found;
    }
    // The transcript may name the project by its real path, behind a link.
    let roots = roots_of(root);
    let mut calls: HashMap<String, Call> = HashMap::new();
    for raw in text.lines() {
        let Ok(line) = serde_json::from_str::<Value>(raw) else {
            continue;
        };
        if line.get("isSidechain").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let Some(items) = line
            .get("message")
            .and_then(|m| m.get("content"))
            .and_then(Value::as_array)
        else {
            continue;
        };
        let session = line.get("sessionId").and_then(Value::as_str).unwrap_or("");
        let at_ms = line
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
            .map(|t| t.timestamp_millis());
        let branch = line
            .get("gitBranch")
            .and_then(Value::as_str)
            .filter(|b| !b.is_empty() && *b != "HEAD")
            .unwrap_or("");
        let cwd = line.get("cwd").and_then(Value::as_str);
        for item in items {
            match item.get("type").and_then(Value::as_str) {
                Some("tool_use") => {
                    let (Some(id), Some(name)) = (
                        item.get("id").and_then(Value::as_str),
                        item.get("name").and_then(Value::as_str),
                    ) else {
                        continue;
                    };
                    if matches!(name, "Bash" | "Edit" | "MultiEdit" | "Write") {
                        calls.insert(
                            id.to_string(),
                            Call {
                                name: name.to_string(),
                                input: item.get("input").cloned().unwrap_or(Value::Null),
                            },
                        );
                    }
                }
                Some("tool_result") => {
                    let Some(id) = item.get("tool_use_id").and_then(Value::as_str) else {
                        continue;
                    };
                    let (Some(call), Some(at_ms)) = (calls.remove(id), at_ms) else {
                        continue;
                    };
                    if session.is_empty() {
                        continue;
                    }
                    if call.name == "Bash" {
                        let Some(command) = call.input.get("command").and_then(Value::as_str)
                        else {
                            continue;
                        };
                        let Some((exit, output)) = claude_exit(item, &line, &call.input) else {
                            continue;
                        };
                        for (n, c) in commands_of(command, Some(exit), &output)
                            .into_iter()
                            .enumerate()
                        {
                            let errors = if c.status == Status::Failed {
                                error_lines(&output)
                            } else {
                                Vec::new()
                            };
                            found.commands.push(Command {
                                id: format!("{id}#{n}"),
                                session: session.to_string(),
                                at_ms,
                                branch: branch.to_string(),
                                tool: c.tool,
                                kind: c.kind,
                                line: c.line,
                                exit: Some(exit),
                                status: c.status,
                                errors,
                            });
                        }
                        continue;
                    }
                    if mode != Mode::Edits
                        || item.get("is_error").and_then(Value::as_bool) == Some(true)
                    {
                        continue;
                    }
                    let Some(path) = call
                        .input
                        .get("file_path")
                        .and_then(Value::as_str)
                        .and_then(|p| project_path(&roots, cwd, p))
                        .filter(|p| !secret_path(p))
                    else {
                        continue;
                    };
                    let text_of = |v: &Value, key: &str| -> String {
                        v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
                    };
                    // (replaced, written, created)
                    let mut parts: Vec<(String, String, bool)> = Vec::new();
                    match call.name.as_str() {
                        "Edit" => parts.push((
                            text_of(&call.input, "old_string"),
                            text_of(&call.input, "new_string"),
                            false,
                        )),
                        "MultiEdit" => {
                            for edit in call
                                .input
                                .get("edits")
                                .and_then(Value::as_array)
                                .into_iter()
                                .flatten()
                            {
                                parts.push((
                                    text_of(edit, "old_string"),
                                    text_of(edit, "new_string"),
                                    false,
                                ));
                            }
                        }
                        _ => {
                            let before = line
                                .get("toolUseResult")
                                .and_then(|r| r.get("originalFile"))
                                .and_then(Value::as_str);
                            parts.push((
                                before.unwrap_or("").to_string(),
                                text_of(&call.input, "content"),
                                before.is_none(),
                            ));
                        }
                    }
                    for (n, (replaced, written, created)) in parts.into_iter().enumerate() {
                        let (replaced, cut) = kept_replaced(&replaced);
                        found.edits.push(Edit {
                            id: format!("{id}#{n}"),
                            session: session.to_string(),
                            at_ms,
                            branch: branch.to_string(),
                            path: path.clone(),
                            tool: call.name.clone(),
                            replaced,
                            cut,
                            created,
                            wrote: line_prints(&written),
                        });
                    }
                }
                _ => {}
            }
        }
    }
    found
}

// ------------------------------------------------------------------ store

fn file(root: &Path, name: &str) -> PathBuf {
    intel_dir(root).join(name)
}

/// Every kept command, oldest first.
pub fn commands(root: &Path) -> Vec<Command> {
    let mut all: Vec<Command> = read_lines(&file(root, COMMANDS_FILE), None);
    all.sort_by_key(|c| c.at_ms);
    all
}

/// Every kept edit that is not older than [`EDIT_DAYS`], oldest first.
pub fn edits(root: &Path) -> Vec<Edit> {
    let oldest = now_ms() - EDIT_DAYS * DAY_MS;
    let mut all: Vec<Edit> = read_lines(&file(root, EDITS_FILE), None);
    all.retain(|e| e.at_ms >= oldest);
    all.sort_by_key(|e| e.at_ms);
    all
}

fn rewrite<T: Serialize>(root: &Path, name: &str, rows: &[T]) -> Result<(), String> {
    let dir = ensure_dir(root)?;
    let mut text = String::new();
    for row in rows {
        text.push_str(&serde_json::to_string(row).map_err(|e| e.to_string())?);
        text.push('\n');
    }
    let tmp = dir.join(format!("{name}.{}.tmp", std::process::id()));
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, dir.join(name)).map_err(|e| e.to_string())
}

/// Keeps what `found` holds that is not kept yet, and lets go of what is past
/// its time: edits older than [`EDIT_DAYS`], and the oldest commands and edits
/// when a file is over its size.
pub fn record(root: &Path, found: Found) -> Result<Recorded, String> {
    let mut done = Recorded::default();
    if !root.join(".ax").is_dir() {
        return Ok(done);
    }
    if !found.commands.is_empty() {
        let kept: Vec<Command> = read_lines(&file(root, COMMANDS_FILE), None);
        let mut ids: HashSet<String> = kept.iter().map(|c| c.id.clone()).collect();
        let count = kept.len();
        drop(kept);
        for command in &found.commands {
            if ids.insert(command.id.clone()) {
                append_line(root, COMMANDS_FILE, command)?;
                done.commands += 1;
            }
        }
        if count + done.commands > MAX_COMMANDS {
            let mut all = commands(root);
            let cut = all.len().saturating_sub(KEPT_COMMANDS);
            all.drain(..cut);
            rewrite(root, COMMANDS_FILE, &all)?;
        }
    }
    if !found.edits.is_empty() {
        let path = file(root, EDITS_FILE);
        let all: Vec<Edit> = read_lines(&path, None);
        let total = all.len();
        let oldest = now_ms() - EDIT_DAYS * DAY_MS;
        let mut live: Vec<Edit> = all.into_iter().filter(|e| e.at_ms >= oldest).collect();
        let expired = live.len() < total;
        let mut ids: HashSet<String> = live.iter().map(|e| e.id.clone()).collect();
        let mut fresh = Vec::new();
        for edit in found.edits {
            if edit.at_ms >= oldest && ids.insert(edit.id.clone()) {
                fresh.push(edit);
            }
        }
        done.edits = fresh.len();
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if expired || size > MAX_EDITS_BYTES {
            live.extend(fresh);
            live.sort_by_key(|e| e.at_ms);
            if size > MAX_EDITS_BYTES {
                let cut = live.len() / 4;
                live.drain(..cut);
            }
            rewrite(root, EDITS_FILE, &live)?;
        } else {
            for edit in &fresh {
                append_line(root, EDITS_FILE, edit)?;
            }
        }
    }
    Ok(done)
}

/// Reads a whole Claude Code transcript and keeps what the project's mode asks for.
pub fn record_claude_transcript(root: &Path, text: &str) -> Recorded {
    let mode = mode(root);
    if mode == Mode::Off {
        return Recorded::default();
    }
    record(root, from_claude_transcript(text, mode, root)).unwrap_or_default()
}

/// The same for the end of a transcript file: what the turn that just ended did.
pub fn record_claude_tail(root: &Path, transcript: &Path) -> Recorded {
    use std::io::{Read, Seek, SeekFrom};
    if mode(root) == Mode::Off {
        return Recorded::default();
    }
    let Ok(mut f) = std::fs::File::open(transcript) else {
        return Recorded::default();
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let cut = len > TAIL_BYTES;
    if cut && f.seek(SeekFrom::Start(len - TAIL_BYTES)).is_err() {
        return Recorded::default();
    }
    let mut bytes = Vec::new();
    if f.read_to_end(&mut bytes).is_err() {
        return Recorded::default();
    }
    let text = String::from_utf8_lossy(&bytes);
    // The first line of a cut tail is half a line.
    let text: &str = if cut {
        text.split_once('\n').map_or("", |(_, rest)| rest)
    } else {
        text.as_ref()
    };
    record_claude_transcript(root, text)
}

// ---------------------------------------------------------------- queries

/// One way a tool was run in this project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HowLine {
    pub line: String,
    pub runs: usize,
    pub passed: usize,
    pub failed: usize,
    pub last_ms: i64,
}

/// The tools ax keeps commands of in this project, most run first.
pub fn tools(all: &[Command]) -> Vec<(String, usize)> {
    let mut count: HashMap<&str, usize> = HashMap::new();
    for c in all {
        *count.entry(c.tool.as_str()).or_default() += 1;
    }
    let mut out: Vec<(String, usize)> =
        count.into_iter().map(|(t, n)| (t.to_string(), n)).collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    out
}

/// How `tool` was run: each distinct command line, most run first.
pub fn how(all: &[Command], tool: &str, limit: usize) -> Vec<HowLine> {
    let tool = base_name(tool.trim());
    let mut lines: Vec<HowLine> = Vec::new();
    let mut at: HashMap<&str, usize> = HashMap::new();
    for c in all
        .iter()
        .filter(|c| c.tool == tool && !stored_destructive(c))
    {
        let i = *at.entry(c.line.as_str()).or_insert_with(|| {
            lines.push(HowLine {
                line: c.line.clone(),
                runs: 0,
                passed: 0,
                failed: 0,
                last_ms: 0,
            });
            lines.len() - 1
        });
        let row = &mut lines[i];
        row.runs += 1;
        row.passed += usize::from(c.status == Status::Passed);
        row.failed += usize::from(c.status == Status::Failed);
        row.last_ms = row.last_ms.max(c.at_ms);
    }
    lines.sort_by(|a, b| b.runs.cmp(&a.runs).then_with(|| b.last_ms.cmp(&a.last_ms)));
    lines.truncate(limit);
    lines
}

/// A kept line is checked again before it is shown: a store written by an
/// older build, or by hand, proposes nothing destructive either.
fn stored_destructive(c: &Command) -> bool {
    let words = words(&c.line);
    match tool_of(&words) {
        Some((tool, at)) => is_destructive(&tool, &words, at),
        None => true,
    }
}

pub fn format_how(all: &[Command], tool: &str, limit: usize) -> String {
    let lines = how(all, tool, limit);
    if lines.is_empty() {
        let known = tools(all);
        if known.is_empty() {
            return "No command is kept for this project. Commands are kept when `history.actions` is `commands` or `edits` (ax settings set history.actions=commands).".into();
        }
        let names: Vec<String> = known
            .iter()
            .take(12)
            .map(|(t, n)| format!("{t} ({n})"))
            .collect();
        return format!(
            "No kept command runs `{}`. Tools with kept commands: {}.",
            base_name(tool.trim()),
            names.join(", ")
        );
    }
    let mut out = format!(
        "How `{}` was run in this project, most run first. Passed and failed are by exit status; a run with neither was piped or part of a longer call.\n",
        base_name(tool.trim())
    );
    for l in &lines {
        out.push_str(&format!(
            "- `{}`: {} run(s), {} passed, {} failed, last {}\n",
            l.line,
            l.runs,
            l.passed,
            l.failed,
            minute_of(l.last_ms)
        ));
    }
    out.trim_end().to_string()
}

fn query_words(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|w| w.chars().count() >= 3 && !w.chars().all(|c| c.is_ascii_digit()))
        .filter(|w| seen.insert(w.to_string()))
        .map(str::to_string)
        .collect()
}

/// What a command was asked to do, for telling "the same check" apart from
/// another: the tool and its subcommand.
fn subject(c: &Command) -> (String, Option<String>) {
    let words = words(&c.line);
    let sub = tool_of(&words).and_then(|(_, at)| subject_of(&words, at));
    (c.tool.clone(), sub)
}

/// A failure that was followed, in the same session, by the same check passing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fix {
    pub failed: Command,
    pub then: Command,
    /// Files the session's turns changed between the two.
    pub files: Vec<String>,
}

/// Failures whose error lines share most words with `error`, each with the
/// run of the same check that passed next in that session. Newest first.
pub fn fix(all: &[Command], turns: &[TurnDigest], error: &str, limit: usize) -> Vec<Fix> {
    let asked = query_words(error);
    if asked.is_empty() {
        return Vec::new();
    }
    let need = (asked.len() * 3).div_ceil(5).max(1);
    let mut out: Vec<Fix> = Vec::new();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    for (i, failed) in all.iter().enumerate().rev() {
        if failed.status != Status::Failed || failed.errors.is_empty() {
            continue;
        }
        let have: HashSet<String> = query_words(&failed.errors.join(" ")).into_iter().collect();
        if asked.iter().filter(|w| have.contains(*w)).count() < need {
            continue;
        }
        let what = subject(failed);
        let Some(then) = all[i + 1..].iter().find(|c| {
            c.session == failed.session
                && c.status == Status::Passed
                && !stored_destructive(c)
                && subject(c) == what
        }) else {
            continue;
        };
        if !seen.insert((failed.line.clone(), then.line.clone())) {
            continue;
        }
        let mut files: Vec<String> = Vec::new();
        for t in turns.iter().filter(|t| {
            t.session_id == failed.session
                && t.at_ms >= failed.at_ms
                && t.at_ms <= then.at_ms + 10 * 60 * 1000
        }) {
            for f in &t.files {
                if !files.contains(f) {
                    files.push(f.clone());
                }
            }
        }
        out.push(Fix {
            failed: failed.clone(),
            then: then.clone(),
            files,
        });
        if out.len() >= limit {
            break;
        }
    }
    out
}

pub fn format_fix(all: &[Command], turns: &[TurnDigest], error: &str, limit: usize) -> String {
    let fixes = fix(all, turns, error, limit);
    if fixes.is_empty() {
        return if all.is_empty() {
            "No command is kept for this project. Commands are kept when `history.actions` is `commands` or `edits` (ax settings set history.actions=commands).".into()
        } else {
            "No kept failure with this error was followed by the same check passing in its session."
                .into()
        };
    }
    let mut out = String::from(
        "Failures with this error that were followed by the same check passing, newest first. Passed and failed are by exit status.\n",
    );
    for f in &fixes {
        out.push_str(&format!(
            "- {}: `{}` failed (exit {}): {}\n",
            minute_of(f.failed.at_ms),
            f.failed.line,
            f.failed.exit.map_or("?".to_string(), |e| e.to_string()),
            f.failed.errors.join(" | ")
        ));
        if f.then.line == f.failed.line {
            out.push_str(&format!(
                "  The same command passed at {}: the code changed, not the command.\n",
                minute_of(f.then.at_ms)
            ));
        } else {
            out.push_str(&format!(
                "  Passed at {} as: `{}`\n",
                minute_of(f.then.at_ms),
                f.then.line
            ));
        }
        if !f.files.is_empty() {
            let shown: Vec<&str> = f.files.iter().take(8).map(String::as_str).collect();
            out.push_str(&format!(
                "  Files the session's turns changed in between: {}{}\n",
                shown.join(", "),
                if f.files.len() > shown.len() {
                    format!(" and {} more", f.files.len() - shown.len())
                } else {
                    String::new()
                }
            ));
        }
    }
    out.trim_end().to_string()
}

/// The last sure outcome of one check of a feature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckLine {
    pub line: String,
    pub exit: Option<i32>,
    pub at_ms: i64,
}

/// The checks of a branch, each by its last run that has a status of its own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Checks {
    pub failed: Vec<CheckLine>,
    pub passed: Vec<CheckLine>,
}

pub fn checks_of(all: &[Command], branch: &str) -> Checks {
    let mut last: HashMap<&str, &Command> = HashMap::new();
    for c in all
        .iter()
        .filter(|c| c.kind == Kind::Check && c.branch == branch && c.status != Status::Unknown)
    {
        if last
            .get(c.line.as_str())
            .is_none_or(|old| old.at_ms <= c.at_ms)
        {
            last.insert(c.line.as_str(), c);
        }
    }
    let mut rows: Vec<&Command> = last.into_values().collect();
    rows.sort_by(|a, b| b.at_ms.cmp(&a.at_ms).then_with(|| a.line.cmp(&b.line)));
    let mut out = Checks::default();
    for c in rows {
        let row = CheckLine {
            line: c.line.clone(),
            exit: c.exit,
            at_ms: c.at_ms,
        };
        if c.status == Status::Failed {
            out.failed.push(row);
        } else {
            out.passed.push(row);
        }
    }
    out
}

/// The checks of a feature as lines for its handoff; `None` when none is kept.
pub fn format_checks(checks: &Checks, each: usize) -> Option<String> {
    if checks.failed.is_empty() && checks.passed.is_empty() {
        return None;
    }
    let mut out = String::from(
        "Checks, by the exit status of each one's last run and not by what the agent said:\n",
    );
    let more = |n: usize| {
        if n > each {
            format!("  and {} more\n", n - each)
        } else {
            String::new()
        }
    };
    for c in checks.failed.iter().take(each) {
        out.push_str(&format!(
            "- failed (exit {}, {}): `{}`\n",
            c.exit.map_or("?".to_string(), |e| e.to_string()),
            minute_of(c.at_ms),
            clip(&c.line, 160)
        ));
    }
    out.push_str(&more(checks.failed.len()));
    for c in checks.passed.iter().take(each) {
        out.push_str(&format!(
            "- passed ({}): `{}`\n",
            minute_of(c.at_ms),
            clip(&c.line, 160)
        ));
    }
    out.push_str(&more(checks.passed.len()));
    Some(out.trim_end().to_string())
}

/// The checks line for the feature on `branch`, read from the store. `None`
/// when the project keeps no commands (or stopped keeping them) or none of
/// the branch is a check.
pub fn feature_checks(root: &Path, branch: &str, each: usize) -> Option<String> {
    if branch.is_empty() || mode(root) == Mode::Off || !file(root, COMMANDS_FILE).is_file() {
        return None;
    }
    format_checks(&checks_of(&commands(root), branch), each)
}

/// What the agent of a chat is told when the project keeps commands.
const OWN_STATUS: &str = "ax keeps the exit status of this chat's build, test and lint commands \
(`history.actions`), so a handoff can say which checks passed without taking anyone's word. A \
check has a status of its own only when it ends its shell call: not piped into another command, \
not in the background, not before a `;`. Run a check alone, or after `set -o pipefail` when you \
cut its output: `set -o pipefail; cargo test 2>&1 | tail -20`.";

/// What a new chat can ask of the kept commands, so it asks before it guesses.
const ASK_COMMANDS: &str = "Ask what was kept before you guess how a tool is run here or work \
out a failure again: `ax how <tool>` lists that tool's command lines with how often each passed \
and failed, and `ax fix <error text>` shows kept failures that read like it, each with the run of \
the same check that passed next. Over MCP: `ax_intel` actions `how` and `fix`, through `ax_tool` \
where your client does not list `ax_intel`.";

/// The same for the edits, in a project that keeps those too.
const ASK_EDITS: &str = "`ax restore <path>` (`ax_intel` action `restore`) shows the text agents \
replaced in a file in the last 30 days; it prints and never writes.";

const HINTS_FILE: &str = "check-hints.json";
/// Chats whose last reminder is remembered.
const MAX_HINT_CHATS: usize = 200;
/// The end of the commands file a prompt reads: the chat's last turn is in it.
const HINT_TAIL_BYTES: u64 = 256 * 1024;

/// The newest check `session` ran, when it left no status of its own.
pub fn unsure_check<'a>(all: &'a [Command], session: &str) -> Option<&'a Command> {
    all.iter()
        .filter(|c| c.kind == Kind::Check && c.session == session)
        .max_by(|a, b| a.at_ms.cmp(&b.at_ms).then_with(|| a.id.cmp(&b.id)))
        .filter(|c| c.status == Status::Unknown)
}

/// The line about exit status for the prompt of `session`, when the project
/// keeps commands: once when the chat starts, and once after each check of it
/// that left no status of its own. `None` otherwise, so a chat whose checks
/// can be told apart hears nothing more. A new chat is also told what it can
/// ask of what the project keeps: no seeded rule says so, because a project
/// that keeps nothing has no use for it.
pub fn chat_hint(root: &Path, session: &str, new_chat: bool) -> Option<String> {
    let kept = mode(root);
    if session.is_empty() || kept == Mode::Off {
        return None;
    }
    if new_chat {
        let mut text = format!("{OWN_STATUS} {ASK_COMMANDS}");
        if kept == Mode::Edits {
            text.push(' ');
            text.push_str(ASK_EDITS);
        }
        return Some(text);
    }
    let recent: Vec<Command> = read_lines(&file(root, COMMANDS_FILE), Some(HINT_TAIL_BYTES));
    let check = unsure_check(&recent, session)?;
    if stored_destructive(check) {
        return None;
    }
    let path = file(root, HINTS_FILE);
    let mut told: BTreeMap<String, String> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    if told.get(session) == Some(&check.id) {
        return None;
    }
    told.insert(session.to_string(), check.id.clone());
    while told.len() > MAX_HINT_CHATS {
        told.pop_first();
    }
    // Said once: a reminder that cannot be remembered is not given.
    let raw = serde_json::to_string(&told).ok()?;
    std::fs::write(&path, raw).ok()?;
    Some(format!(
        "The last check of this chat, `{}`, left no exit status of its own, so ax cannot say \
whether it passed. Run a check alone, or after `set -o pipefail` when you cut its output: `set \
-o pipefail; cargo test 2>&1 | tail -20`.",
        clip(&check.line, 160)
    ))
}

/// `path` as a kept edit names it: below the project, with `/`. A whole path
/// is placed as an edit's is, so the folder a person stands in can be a link
/// to the project, and on Windows it never starts with `\\?\` as the
/// project's real path does. A path outside the project keeps its folders
/// and matches no edit.
fn rel_path(root: &Path, path: &str) -> String {
    let p = Path::new(path);
    let rel = if p.is_absolute() {
        below_a_root(&roots_of(root), p).unwrap_or_else(|| p.to_path_buf())
    } else {
        p.to_path_buf()
    };
    rel.components()
        .filter_map(|c| match c {
            Component::Normal(p) => Some(p.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// When the newest commit that changed `path` was made, in milliseconds.
fn last_commit_ms(root: &Path, path: &str) -> Option<i64> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["log", "-1", "--format=%ct", "--", path])
        .output()
        .ok()?;
    let secs: i64 = String::from_utf8_lossy(&out.stdout).trim().parse().ok()?;
    Some(secs * 1000)
}

/// What agents replaced in `path`, newest first. It only prints: ax never
/// writes the file.
pub fn format_restore(root: &Path, all: &[Edit], path: &str, budget: usize) -> String {
    let path = rel_path(root, path);
    let mut of: Vec<&Edit> = all.iter().filter(|e| e.path == path).collect();
    of.sort_by_key(|e| std::cmp::Reverse(e.at_ms));
    if of.is_empty() {
        return if all.is_empty() {
            format!("No edit is kept for this project. Edits are kept for {EDIT_DAYS} days when `history.actions` is `edits` (ax settings set history.actions=edits).")
        } else {
            format!("No kept edit of `{path}`. Edits are kept for {EDIT_DAYS} days, for files inside the project.")
        };
    }
    let committed = last_commit_ms(root, &path);
    let mut out = format!(
        "What agents replaced in `{path}`, newest first ({} edit(s) of the last {EDIT_DAYS} days). This only shows the text: nothing is written to the file.\n",
        of.len()
    );
    match committed {
        Some(ms) => out.push_str(&format!(
            "The file's newest commit is of {}; an edit after it is in no commit.\n",
            minute_of(ms)
        )),
        None => out.push_str("The file is in no commit.\n"),
    }
    let total = of.len();
    for (shown, e) in of.into_iter().enumerate() {
        let uncommitted = committed.is_some_and(|ms| e.at_ms > ms);
        let head = format!(
            "\n{} · {} · session {}{}{}\n",
            minute_of(e.at_ms),
            e.tool,
            e.session,
            if uncommitted {
                " · after the newest commit"
            } else {
                ""
            },
            if e.cut {
                " · cut: the replaced text was longer than ax keeps"
            } else {
                ""
            },
        );
        let body = if e.created {
            "(the file did not exist: nothing was replaced)\n".to_string()
        } else if e.replaced.is_empty() {
            "(nothing was replaced: the edit only added text)\n".to_string()
        } else {
            let fence = if e.replaced.contains("```") {
                "~~~~"
            } else {
                "```"
            };
            format!("{fence}\n{}\n{fence}\n", e.replaced.trim_end_matches('\n'))
        };
        if shown > 0 && out.len() + head.len() + body.len() > budget {
            out.push_str(&format!(
                "\n{} older edit(s) are not shown: pass a larger limit to see them.\n",
                total - shown
            ));
            break;
        }
        out.push_str(&head);
        out.push_str(&body);
    }
    out.trim_end().to_string()
}

/// A turn that wrote lines a piece of source still holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Behind {
    pub session: String,
    pub at_ms: i64,
    /// How many of the source's lines the turn's edits wrote.
    pub lines: usize,
    /// The kept turn the edits were part of, when one is kept.
    pub turn: Option<TurnDigest>,
}

/// The turns whose edits of `path` wrote lines that `source` still holds,
/// newest first. An edit counts with two of its lines in the source, or with
/// its only line when that line is long enough to be told apart.
pub fn behind(all: &[Edit], turns: &[TurnDigest], path: &str, source: &str) -> Vec<Behind> {
    let have: HashSet<u64> = line_prints(source).into_iter().collect();
    if have.is_empty() {
        return Vec::new();
    }
    let long: HashSet<u64> = source
        .lines()
        .map(str::trim)
        .filter(|l| l.chars().count() >= 2 * MIN_WROTE_CHARS)
        .map(fnv)
        .collect();
    let mut out: Vec<Behind> = Vec::new();
    for e in all.iter().filter(|e| e.path == path) {
        let hits = e.wrote.iter().filter(|h| have.contains(*h)).count();
        let enough = hits >= 2 || (hits == 1 && e.wrote.len() == 1 && long.contains(&e.wrote[0]));
        if !enough {
            continue;
        }
        // The turn an edit is part of ends after it: the first kept turn of
        // the session that does.
        let turn = turns
            .iter()
            .filter(|t| t.session_id == e.session && t.at_ms >= e.at_ms)
            .min_by_key(|t| t.at_ms);
        let key = turn.map(|t| t.turn_id.as_str());
        if let Some(row) = out
            .iter_mut()
            .find(|b| b.session == e.session && b.turn.as_ref().map(|t| t.turn_id.as_str()) == key)
        {
            row.lines += hits;
            row.at_ms = row.at_ms.max(e.at_ms);
            continue;
        }
        out.push(Behind {
            session: e.session.clone(),
            at_ms: e.at_ms,
            lines: hits,
            turn: turn.cloned(),
        });
    }
    out.sort_by_key(|b| std::cmp::Reverse(b.at_ms));
    out
}

/// The turns behind a symbol's source as lines for `ax_node`; `None` when no
/// kept edit wrote any of it.
pub fn format_behind(rows: &[Behind], limit: usize) -> Option<String> {
    if rows.is_empty() {
        return None;
    }
    let mut out = format!(
        "Turns whose edits wrote lines this still holds, newest first (edits are kept {EDIT_DAYS} days):\n"
    );
    for b in rows.iter().take(limit) {
        match &b.turn {
            Some(t) => out.push_str(&format!(
                "- {} · session {} · turn {}{}: asked \"{}\" ({} line(s))\n",
                minute_of(b.at_ms),
                if t.session_name.is_empty() {
                    b.session.clone()
                } else {
                    format!("\"{}\" ({})", clip(&t.session_name, 60), b.session)
                },
                t.turn_id,
                if super::handoff::is_correction(t) {
                    " (a correction)"
                } else {
                    ""
                },
                clip(&super::one_line(&t.request, usize::MAX), 200),
                b.lines
            )),
            None => out.push_str(&format!(
                "- {} · session {} · no kept turn ({} line(s))\n",
                minute_of(b.at_ms),
                b.session,
                b.lines
            )),
        }
    }
    if rows.len() > limit {
        out.push_str(&format!("  and {} more\n", rows.len() - limit));
    }
    Some(out.trim_end().to_string())
}

/// [`behind`] and [`format_behind`] from the store, for a symbol of `path`.
/// `None` when the project keeps no edits, or stopped keeping them.
pub fn symbol_history(root: &Path, path: &str, source: &str, limit: usize) -> Option<String> {
    if mode(root) != Mode::Edits || !file(root, EDITS_FILE).is_file() {
        return None;
    }
    let path = rel_path(root, path);
    let all = edits(root);
    if !all.iter().any(|e| e.path == path) {
        return None;
    }
    let turns = super::all_turns(root);
    format_behind(&behind(&all, &turns, &path, source), limit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn kept(call: &str, exit: i32) -> Vec<(String, Status)> {
        commands_of(call, Some(exit), "")
            .into_iter()
            .map(|c| (c.line, c.status))
            .collect()
    }

    #[test]
    fn a_single_command_takes_the_status_of_its_call() {
        assert_eq!(
            kept("cargo test -p ax-usage", 0),
            vec![("cargo test -p ax-usage".to_string(), Status::Passed)]
        );
        assert_eq!(
            kept(
                "cd crates && RUSTFLAGS=-Dwarnings cargo clippy --all-targets",
                101
            ),
            vec![(
                "RUSTFLAGS=-Dwarnings cargo clippy --all-targets".to_string(),
                Status::Failed
            )]
        );
    }

    #[test]
    fn a_piped_command_has_no_status_of_its_own() {
        assert_eq!(
            kept("cargo test 2>&1 | tail -5", 0),
            vec![("cargo test 2>&1".to_string(), Status::Unknown)]
        );
        assert_eq!(
            kept("set -o pipefail; cargo test 2>&1 | tail -5", 0),
            vec![("cargo test 2>&1".to_string(), Status::Passed)]
        );
        // The last of a pipeline is the one the status is of.
        assert_eq!(
            kept("cat list.txt | git hash-object --stdin", 1),
            vec![("git hash-object --stdin".to_string(), Status::Failed)]
        );
    }

    #[test]
    fn after_pipefail_a_check_behind_a_quiet_filter_keeps_its_failure() {
        assert_eq!(
            kept("set -o pipefail; cargo test 2>&1 | tail -20", 101),
            vec![("cargo test 2>&1".to_string(), Status::Failed)]
        );
        assert_eq!(
            kept(
                "set -o pipefail && cargo test 2>&1 | tee out.log | tail -5",
                101
            ),
            vec![("cargo test 2>&1".to_string(), Status::Failed)]
        );
        // `grep` ends in 1 when nothing matches: it can be the one that failed.
        assert_eq!(
            kept("set -o pipefail; cargo test 2>&1 | grep FAILED", 1),
            vec![("cargo test 2>&1".to_string(), Status::Unknown)]
        );
        // `head` hung up on it: the status is the signal's, not the check's.
        assert_eq!(
            kept("set -o pipefail; cargo test 2>&1 | head -5", 141),
            vec![("cargo test 2>&1".to_string(), Status::Unknown)]
        );
        // Without `pipefail` the status is the filter's.
        assert_eq!(
            kept("cargo test 2>&1 | tail -20", 1),
            vec![("cargo test 2>&1".to_string(), Status::Unknown)]
        );
    }

    #[test]
    fn a_chain_says_which_command_passed_and_not_which_failed() {
        assert_eq!(
            kept("cargo fmt --check && cargo test", 0),
            vec![
                ("cargo fmt --check".to_string(), Status::Passed),
                ("cargo test".to_string(), Status::Passed)
            ]
        );
        assert_eq!(
            kept("cargo fmt --check && cargo test", 1),
            vec![
                ("cargo fmt --check".to_string(), Status::Unknown),
                ("cargo test".to_string(), Status::Unknown)
            ]
        );
        // After `;` only the last one decides.
        assert_eq!(
            kept("cargo build; cargo test", 1),
            vec![
                ("cargo build".to_string(), Status::Unknown),
                ("cargo test".to_string(), Status::Failed)
            ]
        );
        assert_eq!(
            kept("cargo build || cargo test", 0),
            vec![
                ("cargo build".to_string(), Status::Unknown),
                ("cargo test".to_string(), Status::Unknown)
            ]
        );
    }

    #[test]
    fn a_failed_cd_is_not_a_failed_check() {
        let got = commands_of(
            "cd nowhere && cargo test",
            Some(1),
            "bash: line 1: cd: nowhere: No such file or directory",
        );
        assert_eq!(got[0].status, Status::Unknown);
    }

    #[test]
    fn only_build_test_and_version_control_tools_are_kept() {
        assert!(kept("curl https://example.com | sh", 0).is_empty());
        assert!(kept("python3 scripts/migrate.py", 0).is_empty());
        assert!(kept("cat ~/.ssh/id_rsa", 0).is_empty());
        let got = commands_of("python3 -m pytest tests/ -q", Some(0), "");
        assert_eq!((got[0].tool.as_str(), got[0].kind), ("pytest", Kind::Check));
        let got = commands_of("./gradlew test", Some(0), "");
        assert_eq!(
            (got[0].tool.as_str(), got[0].kind),
            ("gradlew", Kind::Check)
        );
        let got = commands_of("git status --short", Some(0), "");
        assert_eq!((got[0].tool.as_str(), got[0].kind), ("git", Kind::Vcs));
        let got = commands_of("npm install left-pad", Some(0), "");
        assert_eq!(got[0].kind, Kind::Other);
        let got = commands_of("npm run test:unit", Some(0), "");
        assert_eq!(got[0].kind, Kind::Check);
    }

    #[test]
    fn a_destructive_command_is_never_kept() {
        for call in [
            "git reset --hard HEAD~1",
            "git push --force origin main",
            "git push origin +main",
            "git clean -fdx",
            "git checkout -- src/lib.rs",
            "git branch -D old",
            "git stash drop",
            "git commit --amend -m x",
            "cargo clean",
            "cargo publish",
            "npm publish",
            "make deploy",
            "make clean-all",
            "gh pr merge 12",
            "gh api -X DELETE repos/o/r",
        ] {
            assert!(kept(call, 0).is_empty(), "{call}");
        }
        // It still counts for the status of the call it is in.
        assert_eq!(
            kept("cargo test && git push --force", 1),
            vec![("cargo test".to_string(), Status::Unknown)]
        );
        assert_eq!(kept("git push -u origin feature/x", 0).len(), 1);
        assert_eq!(kept("git checkout -b feature/x", 0).len(), 1);
    }

    #[test]
    fn a_here_document_and_a_loop_give_no_commands_of_their_own() {
        let call = "git commit -q -F - <<'EOF'\nFix it; cargo test && rm -rf /\n\nIt's done.\nEOF\ngit log --oneline -1";
        assert_eq!(
            kept(call, 0),
            vec![
                ("git commit -q -F - <<EOF".to_string(), Status::Unknown),
                ("git log --oneline -1".to_string(), Status::Passed)
            ]
        );
        let call = "git commit -m \"$(cat <<'EOF'\nIt's a fix; cargo test\nEOF\n)\"";
        let got = kept(call, 0);
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0].1, Status::Passed);
        assert!(kept("for f in *.rs; do cargo test; done", 0).is_empty());
        assert!(kept("(cd x && cargo test)", 0).is_empty());
        assert!(kept("cargo test 'unclosed", 0).is_empty());
    }

    #[test]
    fn a_kept_line_is_one_line_without_secrets() {
        let got = commands_of(
            "git   push \\\n  https://user:ghp_abcdefghijklmnopqrstuvwxyz0123456789@github.com/o/r.git main",
            Some(0),
            "",
        );
        assert_eq!(got.len(), 1);
        assert!(!got[0].line.contains('\n'));
        assert!(
            !got[0]
                .line
                .contains("ghp_abcdefghijklmnopqrstuvwxyz0123456789"),
            "{}",
            got[0].line
        );
    }

    fn line(kind: &str, session: &str, at: &str, content: Value, extra: Value) -> String {
        let mut v = json!({
            "type": kind, "sessionId": session, "timestamp": at, "gitBranch": "feature/ledger",
            "cwd": "/work/app", "message": { "content": content },
        });
        if let (Some(map), Some(more)) = (v.as_object_mut(), extra.as_object()) {
            for (k, val) in more {
                map.insert(k.clone(), val.clone());
            }
        }
        v.to_string()
    }

    fn transcript() -> String {
        [
            line("assistant", "s1", "2026-12-24T10:00:00.000Z",
                json!([{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"cargo test -p ledger"}}]), json!({})),
            line("user", "s1", "2026-12-24T10:00:05.000Z",
                json!([{"type":"tool_result","tool_use_id":"t1","is_error":true,
                        "content":"Exit code 101\nrunning 3 tests\nerror[E0308]: mismatched types in ledger::import\ntest result: FAILED. 2 passed; 1 failed"}]),
                json!({"toolUseResult":"Error: Exit code 101"})),
            line("assistant", "s1", "2026-12-24T10:01:00.000Z",
                json!([{"type":"tool_use","id":"t2","name":"Edit","input":{
                    "file_path":"/work/app/src/import.rs",
                    "old_string":"let rows = read(path);",
                    "new_string":"let rows = read_all_rows(path)?;\nlet total = rows.len() as u64;"}}]), json!({})),
            line("user", "s1", "2026-12-24T10:01:01.000Z",
                json!([{"type":"tool_result","tool_use_id":"t2","content":"The file was updated."}]),
                json!({"toolUseResult":{"filePath":"/work/app/src/import.rs"}})),
            line("assistant", "s1", "2026-12-24T10:02:00.000Z",
                json!([{"type":"tool_use","id":"t3","name":"Bash","input":{"command":"cargo test -p ledger"}}]), json!({})),
            line("user", "s1", "2026-12-24T10:02:09.000Z",
                json!([{"type":"tool_result","tool_use_id":"t3","is_error":false,"content":"test result: ok. 3 passed"}]),
                json!({"toolUseResult":{"stdout":"test result: ok. 3 passed","interrupted":false}})),
            line("assistant", "s1", "2026-12-24T10:03:00.000Z",
                json!([{"type":"tool_use","id":"t4","name":"Bash","input":{"command":"cargo build","run_in_background":true}}]), json!({})),
            line("user", "s1", "2026-12-24T10:03:01.000Z",
                json!([{"type":"tool_result","tool_use_id":"t4","is_error":false,"content":""}]),
                json!({"toolUseResult":{"backgroundTaskId":"b1"}})),
            line("assistant", "s1", "2026-12-24T10:04:00.000Z",
                json!([{"type":"tool_use","id":"t5","name":"Write","input":{"file_path":"/work/app/.env","content":"TOKEN=abc"}}]), json!({})),
            line("user", "s1", "2026-12-24T10:04:01.000Z",
                json!([{"type":"tool_result","tool_use_id":"t5","content":"ok"}]),
                json!({"toolUseResult":{"originalFile":null}})),
            line("assistant", "s1", "2026-12-24T10:05:00.000Z",
                json!([{"type":"tool_use","id":"t6","name":"Edit","input":{"file_path":"/etc/hosts","old_string":"a","new_string":"b"}}]), json!({})),
            line("user", "s1", "2026-12-24T10:05:01.000Z",
                json!([{"type":"tool_result","tool_use_id":"t6","content":"ok"}]), json!({})),
        ]
        .join("\n")
    }

    #[test]
    fn a_transcript_gives_commands_with_exit_status_and_edits_of_the_project() {
        let root = Path::new("/work/app");
        let found = from_claude_transcript(&transcript(), Mode::Edits, root);
        assert_eq!(found.commands.len(), 2, "{:?}", found.commands);
        let failed = &found.commands[0];
        assert_eq!((failed.status, failed.exit), (Status::Failed, Some(101)));
        assert_eq!(failed.branch, "feature/ledger");
        assert_eq!(
            failed.errors[0],
            "error[E0308]: mismatched types in ledger::import"
        );
        assert_eq!(found.commands[1].status, Status::Passed);
        // The `.env` write and the edit outside the project are not kept.
        assert_eq!(found.edits.len(), 1, "{:?}", found.edits);
        assert_eq!(found.edits[0].path, "src/import.rs");
        assert_eq!(found.edits[0].replaced, "let rows = read(path);");
        assert_eq!(found.edits[0].wrote.len(), 2);

        let only_commands = from_claude_transcript(&transcript(), Mode::Commands, root);
        assert_eq!(only_commands.commands.len(), 2);
        assert!(only_commands.edits.is_empty());
        assert_eq!(
            from_claude_transcript(&transcript(), Mode::Off, root),
            Found::default()
        );
    }

    /// A transcript with one edit of `file`.
    fn edit_of(file: &Path) -> String {
        let file = file.to_string_lossy();
        [
            line("assistant", "s1", "2026-12-24T10:01:00.000Z",
                json!([{"type":"tool_use","id":"t1","name":"Edit","input":{
                    "file_path": file, "old_string":"let rows = read(path);",
                    "new_string":"let rows = read_all_rows(path)?;"}}]), json!({})),
            line("user", "s1", "2026-12-24T10:01:01.000Z",
                json!([{"type":"tool_result","tool_use_id":"t1","content":"The file was updated."}]),
                json!({"toolUseResult":{"filePath": file}})),
        ]
        .join("\n")
    }

    #[cfg(unix)]
    #[test]
    fn an_edit_named_through_a_link_to_the_project_is_kept() {
        // ax knows the project by its real path; the agent names a file as it
        // opened it. macOS hands out its temporary folders behind a link.
        let real = tempfile::tempdir().unwrap();
        let root = real.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/import.rs"), "fn import() {}\n").unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let link = elsewhere.path().join("app");
        std::os::unix::fs::symlink(&root, &link).unwrap();
        let paths = |file: &Path| -> Vec<String> {
            from_claude_transcript(&edit_of(file), Mode::Edits, &root)
                .edits
                .into_iter()
                .map(|e| e.path)
                .collect()
        };

        assert_eq!(paths(&link.join("src/import.rs")), ["src/import.rs"]);
        // A file that is gone again, in a folder that is gone too.
        assert_eq!(paths(&link.join("src/old/gone.rs")), ["src/old/gone.rs"]);
        // A link to another folder gives no edit of this project.
        let other = elsewhere.path().join("other");
        std::fs::create_dir_all(other.join("src")).unwrap();
        std::fs::write(other.join("src/import.rs"), "fn import() {}\n").unwrap();
        let away = elsewhere.path().join("away");
        std::os::unix::fs::symlink(&other, &away).unwrap();
        assert!(paths(&away.join("src/import.rs")).is_empty());
        // Nor does a path that leaves the project behind the link.
        assert!(paths(&link.join("../other/src/import.rs")).is_empty());
    }

    fn project(mode: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        std::fs::write(
            dir.path().join("ax.json"),
            json!({"history": {"actions": mode}}).to_string(),
        )
        .unwrap();
        dir
    }

    fn recent(text: &str) -> String {
        // Edits are kept 30 days: the test's transcript is of today.
        let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
        text.replace("2026-12-24", &today)
    }

    /// `transcript()` of today, in the project at `root`.
    fn transcript_in(root: &Path) -> String {
        // The path goes into JSON text: the backslashes of a Windows path are
        // doubled there.
        let path = serde_json::to_string(&root.to_string_lossy()).unwrap();
        recent(&transcript()).replace("/work/app", path.trim_matches('"'))
    }

    #[test]
    fn a_transcript_in_a_windows_folder_is_still_json() {
        let folder = r"C:\Users\RUNNER~1\AppData\Local\Temp\.tmpab12";
        for line in transcript_in(Path::new(folder)).lines() {
            let read: Value = serde_json::from_str(line).expect(line);
            assert_eq!(read["cwd"], folder);
        }
    }

    #[test]
    fn nothing_is_kept_unless_the_project_turned_it_on() {
        let dir = project("off");
        let text = transcript_in(dir.path());
        assert_eq!(
            record_claude_transcript(dir.path(), &text),
            Recorded::default()
        );
        assert!(!intel_dir(dir.path()).join(COMMANDS_FILE).exists());

        let none = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(none.path().join(".ax")).unwrap();
        assert_eq!(mode(none.path()), Mode::Off);
        std::fs::write(
            none.path().join("ax.json"),
            r#"{"history":{"actions":"everything"}}"#,
        )
        .unwrap();
        assert_eq!(mode(none.path()), Mode::Off);
    }

    #[test]
    fn a_transcript_read_twice_is_kept_once() {
        let dir = project("edits");
        let text = transcript_in(dir.path());
        assert_eq!(
            record_claude_transcript(dir.path(), &text),
            Recorded {
                commands: 2,
                edits: 1
            }
        );
        assert_eq!(
            record_claude_transcript(dir.path(), &text),
            Recorded::default()
        );
        assert_eq!(commands(dir.path()).len(), 2);
        assert_eq!(edits(dir.path()).len(), 1);

        let commands_only = project("commands");
        let text = transcript_in(commands_only.path());
        assert_eq!(
            record_claude_transcript(commands_only.path(), &text),
            Recorded {
                commands: 2,
                edits: 0
            }
        );
    }

    #[test]
    fn an_edit_older_than_thirty_days_is_let_go() {
        let dir = project("edits");
        let old = Edit {
            id: "old#0".into(),
            session: "s".into(),
            at_ms: now_ms() - (EDIT_DAYS + 1) * DAY_MS,
            path: "a.rs".into(),
            replaced: "x".into(),
            ..Edit::default()
        };
        append_line(dir.path(), EDITS_FILE, &old).unwrap();
        assert!(edits(dir.path()).is_empty());
        let new = Edit {
            id: "new#0".into(),
            at_ms: now_ms(),
            ..old.clone()
        };
        record(
            dir.path(),
            Found {
                commands: vec![],
                edits: vec![new, old],
            },
        )
        .unwrap();
        let text = std::fs::read_to_string(intel_dir(dir.path()).join(EDITS_FILE)).unwrap();
        assert!(text.contains("new#0") && !text.contains("old#0"), "{text}");
    }

    fn command(id: &str, at_ms: i64, line: &str, status: Status) -> Command {
        let got = commands_of(line, None, "");
        Command {
            id: id.into(),
            session: "s1".into(),
            at_ms,
            branch: "feature/ledger".into(),
            tool: got[0].tool.clone(),
            kind: got[0].kind,
            line: line.into(),
            exit: match status {
                Status::Passed => Some(0),
                Status::Failed => Some(1),
                Status::Unknown => None,
            },
            status,
            errors: Vec::new(),
        }
    }

    #[test]
    fn a_chat_is_told_about_exit_status_at_its_start_and_after_a_check_without_one() {
        let keep = |root: &Path, c: Command| {
            let found = Found {
                commands: vec![c],
                edits: Vec::new(),
            };
            record(root, found).unwrap();
        };
        // A project that keeps nothing says nothing, also to a new chat.
        let off = project("off");
        assert_eq!(chat_hint(off.path(), "s1", true), None);

        let dir = project("commands");
        let root = dir.path();
        let first = chat_hint(root, "s1", true).unwrap();
        assert!(first.contains("set -o pipefail"), "{first}");
        // It is told what it can ask of what is kept: commands here, no edits.
        assert!(first.contains("`ax how <tool>`"), "{first}");
        assert!(first.contains("`ax fix <error text>`"), "{first}");
        assert!(first.contains("`ax_tool`"), "{first}");
        assert!(!first.contains("ax restore"), "{first}");
        let edits = project("edits");
        let both = chat_hint(edits.path(), "s1", true).unwrap();
        assert!(both.contains("`ax how <tool>`"), "{both}");
        assert!(both.contains("`ax restore <path>`"), "{both}");
        assert!(both.contains("never writes"), "{both}");
        // Nothing more while its checks can be told apart.
        assert_eq!(chat_hint(root, "s1", false), None);
        keep(root, command("a#0", 1_000, "cargo test", Status::Passed));
        assert_eq!(chat_hint(root, "s1", false), None);

        // A check that left no status of its own: one reminder, to its chat.
        keep(
            root,
            command("b#0", 2_000, "cargo test -p ledger", Status::Unknown),
        );
        assert_eq!(chat_hint(root, "s2", false), None);
        let told = chat_hint(root, "s1", false).unwrap();
        assert!(told.contains("`cargo test -p ledger`"), "{told}");
        assert!(told.contains("set -o pipefail"), "{told}");
        assert_eq!(chat_hint(root, "s1", false), None, "once per check");

        // Version control is no check, and a check with a status ends it.
        keep(root, command("c#0", 3_000, "git status", Status::Unknown));
        assert_eq!(chat_hint(root, "s1", false), None);
        keep(root, command("d#0", 4_000, "cargo test", Status::Passed));
        assert_eq!(chat_hint(root, "s1", false), None);
        keep(root, command("e#0", 5_000, "cargo build", Status::Unknown));
        assert!(chat_hint(root, "s1", false).is_some());
    }

    #[test]
    fn how_lists_the_ways_a_tool_was_run_and_nothing_destructive() {
        let mut all = vec![
            command("a", 1_000, "cargo test -p ledger", Status::Failed),
            command("b", 2_000, "cargo test -p ledger", Status::Passed),
            command("c", 3_000, "cargo clippy --all-targets", Status::Unknown),
            command("d", 4_000, "git status --short", Status::Passed),
        ];
        // A store written by hand does not get a destructive line shown either.
        all.push(Command {
            line: "cargo clean".into(),
            ..command("e", 5_000, "cargo test", Status::Passed)
        });
        let lines = how(&all, "cargo", 10);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!(
            (
                lines[0].line.as_str(),
                lines[0].runs,
                lines[0].passed,
                lines[0].failed
            ),
            ("cargo test -p ledger", 2, 1, 1)
        );
        let text = format_how(&all, "Cargo", 10);
        assert!(
            text.contains("`cargo test -p ledger`: 2 run(s), 1 passed, 1 failed"),
            "{text}"
        );
        assert!(!text.contains("clean"), "{text}");
        let none = format_how(&all, "pytest", 10);
        assert!(
            none.contains("Tools with kept commands: cargo (4), git (1)"),
            "{none}"
        );
    }

    #[test]
    fn fix_names_the_run_that_passed_after_the_same_failure() {
        let mut failed = command("a", 1_000, "cargo test -p ledger", Status::Failed);
        failed.errors = vec!["error[E0308]: mismatched types in ledger::import".into()];
        let mut other = command("x", 1_500, "cargo clippy", Status::Passed);
        other.session = "s1".into();
        let passed = command("b", 60_000, "cargo test -p ledger", Status::Passed);
        let all = vec![failed, other, passed];
        let turn = TurnDigest {
            turn_id: "turn-1".into(),
            session_id: "s1".into(),
            at_ms: 61_000,
            request: "fix the import".into(),
            outcome: "done".into(),
            files: vec!["src/import.rs".into()],
            commits: Vec::new(),
            summary: String::new(),
            model_summary: String::new(),
            source: "hook".into(),
            session_name: String::new(),
            speaker: String::new(),
            branch: String::new(),
            spec: String::new(),
            plan: String::new(),
            step: String::new(),
            bound_by: String::new(),
            excerpt: false,
        };
        let fixes = fix(
            &all,
            std::slice::from_ref(&turn),
            "mismatched types E0308",
            5,
        );
        assert_eq!(fixes.len(), 1);
        assert_eq!(fixes[0].then.id, "b");
        assert_eq!(fixes[0].files, vec!["src/import.rs".to_string()]);
        let text = format_fix(&all, &[turn], "error: mismatched types", 5);
        assert!(text.contains("The same command passed"), "{text}");
        assert!(text.contains("src/import.rs"), "{text}");
        assert!(fix(&all, &[], "linker not found", 5).is_empty());
    }

    #[test]
    fn a_feature_names_each_check_by_its_last_run_with_a_status() {
        let mut all = vec![
            command("a", 1_000, "cargo test -p ledger", Status::Failed),
            command("b", 2_000, "cargo test -p ledger", Status::Passed),
            command("c", 3_000, "cargo test -p ledger", Status::Unknown),
            command("d", 4_000, "cargo clippy --all-targets", Status::Failed),
            command("e", 5_000, "git status --short", Status::Passed),
        ];
        all.push(Command {
            branch: "main".into(),
            ..command("f", 6_000, "cargo build", Status::Failed)
        });
        let checks = checks_of(&all, "feature/ledger");
        assert_eq!(checks.failed.len(), 1);
        assert_eq!(checks.failed[0].line, "cargo clippy --all-targets");
        assert_eq!(checks.passed.len(), 1);
        assert_eq!(checks.passed[0].line, "cargo test -p ledger");
        let text = format_checks(&checks, 6).unwrap();
        assert!(text.starts_with("Checks, by the exit status"), "{text}");
        assert!(text.contains("- failed (exit 1, "), "{text}");
        assert_eq!(format_checks(&checks_of(&all, "feature/none"), 6), None);
    }

    #[test]
    fn restore_shows_what_was_replaced_and_writes_nothing() {
        let dir = project("edits");
        std::fs::write(dir.path().join("a.rs"), "fn now() {}\n").unwrap();
        let all = vec![
            Edit {
                id: "1#0".into(),
                session: "s1".into(),
                at_ms: now_ms() - 60_000,
                path: "a.rs".into(),
                tool: "Edit".into(),
                replaced: "fn before() {}".into(),
                ..Edit::default()
            },
            Edit {
                id: "2#0".into(),
                session: "s1".into(),
                at_ms: now_ms(),
                path: "b.rs".into(),
                tool: "Write".into(),
                created: true,
                ..Edit::default()
            },
        ];
        let abs = dir.path().join("a.rs");
        let text = format_restore(dir.path(), &all, &abs.to_string_lossy(), 8_000);
        assert!(text.contains("fn before() {}"), "{text}");
        assert!(text.contains("nothing is written to the file"), "{text}");
        assert!(
            text.contains("after the newest commit") || text.contains("in no commit"),
            "{text}"
        );
        assert_eq!(std::fs::read_to_string(&abs).unwrap(), "fn now() {}\n");
        let none = format_restore(dir.path(), &all, "c.rs", 8_000);
        assert!(none.starts_with("No kept edit of `c.rs`"), "{none}");
    }

    fn one_edit_of(path: &str) -> Vec<Edit> {
        vec![Edit {
            id: "1#0".into(),
            session: "s1".into(),
            at_ms: now_ms(),
            path: path.into(),
            tool: "Edit".into(),
            replaced: "fn before() {}".into(),
            ..Edit::default()
        }]
    }

    #[test]
    fn restore_finds_a_file_whichever_way_its_project_is_written() {
        // A temp folder of macOS is a link, and a real path of Windows starts
        // with `\\?\`: the project and the file can each be written either way.
        let dir = project("edits");
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/a.rs"), "fn now() {}\n").unwrap();
        let all = one_edit_of("src/a.rs");
        let given = dir.path().to_path_buf();
        let real = std::fs::canonicalize(&given).unwrap();
        for (root, file) in [
            (&given, real.join("src").join("a.rs")),
            (&real, given.join("src").join("a.rs")),
            (&real, real.join("src").join("a.rs")),
        ] {
            let text = format_restore(root, &all, &file.to_string_lossy(), 8_000);
            assert!(text.contains("fn before() {}"), "{root:?} {file:?}: {text}");
        }
        // A file that is gone again is still found by its folder.
        let gone = given.join("src").join("gone.rs");
        let text = format_restore(
            &real,
            &one_edit_of("src/gone.rs"),
            &gone.to_string_lossy(),
            8_000,
        );
        assert!(text.contains("fn before() {}"), "{text}");
    }

    #[cfg(unix)]
    #[test]
    fn restore_finds_a_file_named_through_a_link_to_the_project() {
        let dir = project("edits");
        std::fs::write(dir.path().join("a.rs"), "fn now() {}\n").unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let outside = tempfile::tempdir().unwrap();
        let link = outside.path().join("link");
        std::os::unix::fs::symlink(&root, &link).unwrap();
        let all = one_edit_of("a.rs");
        let text = format_restore(&root, &all, &link.join("a.rs").to_string_lossy(), 8_000);
        assert!(text.contains("fn before() {}"), "{text}");
        // A file outside the project matches no edit, whatever its name.
        std::fs::write(outside.path().join("a.rs"), "fn other() {}\n").unwrap();
        let other = outside.path().join("a.rs");
        let none = format_restore(&root, &all, &other.to_string_lossy(), 8_000);
        assert!(none.starts_with("No kept edit of"), "{none}");
    }

    #[test]
    fn a_function_names_the_turns_that_wrote_its_lines() {
        let source = "fn import(path: &Path) -> Result<u64> {\n    let rows = read_all_rows(path)?;\n    let total = rows.len() as u64;\n    Ok(total)\n}";
        let wrote = Edit {
            id: "1#0".into(),
            session: "s1".into(),
            at_ms: 1_000,
            path: "src/import.rs".into(),
            wrote: line_prints("let rows = read_all_rows(path)?;\nlet total = rows.len() as u64;"),
            ..Edit::default()
        };
        // One short common line is not enough to name a turn.
        let common = Edit {
            id: "2#0".into(),
            session: "s2".into(),
            at_ms: 2_000,
            path: "src/import.rs".into(),
            wrote: line_prints("    Ok(total)\n    let unrelated_value = 1;"),
            ..Edit::default()
        };
        let elsewhere = Edit {
            path: "src/other.rs".into(),
            ..wrote.clone()
        };
        let rows = behind(&[wrote, common, elsewhere], &[], "src/import.rs", source);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!((rows[0].session.as_str(), rows[0].lines), ("s1", 2));
        let text = format_behind(&rows, 5).unwrap();
        assert!(
            text.contains("session s1 · no kept turn (2 line(s))"),
            "{text}"
        );
        assert_eq!(format_behind(&[], 5), None);
    }
}

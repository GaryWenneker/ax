//! Lines ax writes into the project's topic notes (`.ax/memory/<topic>.md`) by
//! itself, after a turn: a directive the user stated, an approved spec or rule,
//! a vault decision with a trigger. Every line names where it comes from, and
//! nothing is written without a source:
//!
//! ```text
//! - 2026-12-12: Money is stored as integer cents. (source: session axs_1 turn t_4)
//! ```
//!
//! The guard (`add`) rejects a line without a source, a line from a draft (a
//! spec or rule that is not approved), a line that holds a secret, and a line
//! that repeats one already in the note. A note that grows past
//! [`AUTO_NOTE_CAP_CHARS`] drops its oldest sourced lines first; lines a person
//! wrote are never dropped. `.ax/intel/promoted.jsonl` remembers what was
//! promoted, so a line a person removed does not come back.

use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::intel;
use crate::project_notes;

/// Characters of a note that ax fills by itself; older sourced lines go first.
pub const AUTO_NOTE_CAP_CHARS: usize = 8_000;
/// Characters of one promoted line (its text, before the source).
pub const LINE_MAX_CHARS: usize = 280;
/// The ledger of promoted sources, in `.ax/intel/`.
pub const LEDGER_FILE: &str = "promoted.jsonl";
/// What marks a line ax wrote with its source.
pub const SOURCE_MARK: &str = " (source: ";

/// Where a line comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Source {
    /// A turn of a session: the user said it.
    Turn { session: String, turn: String },
    /// An approved spec revision.
    Spec {
        id: String,
        revision: i64,
        approved: bool,
    },
    /// An approved rule.
    Rule { id: String, approved: bool },
    /// A vault memory with a trigger name.
    Memory { id: String, trigger: String },
    /// A commit.
    Commit { hash: String },
}

impl Source {
    /// The text after `source:` in the note.
    pub fn tag(&self) -> String {
        match self {
            Source::Turn { session, turn } => format!("session {session} turn {turn}"),
            Source::Spec { id, revision, .. } => format!("spec {id} r{revision}"),
            Source::Rule { id, .. } => format!("rule {id}"),
            Source::Memory { id, trigger } => format!("memory {} trigger {trigger}", short(id)),
            Source::Commit { hash } => format!("commit {}", short(hash)),
        }
    }

    /// Why this source cannot carry a line, if it cannot.
    pub fn refusal(&self) -> Option<&'static str> {
        let blank = |s: &str| s.trim().is_empty();
        match self {
            Source::Turn { session, turn } if blank(session) || blank(turn) => {
                Some("a turn source needs its session and turn")
            }
            Source::Spec { id, .. } if blank(id) => Some("a spec source needs its id"),
            Source::Spec { revision, .. } if *revision < 1 => {
                Some("a spec source needs its revision")
            }
            Source::Spec {
                approved: false, ..
            } => Some("the spec revision is a draft, not approved"),
            Source::Rule { id, .. } if blank(id) => Some("a rule source needs its id"),
            Source::Rule {
                approved: false, ..
            } => Some("the rule is a draft, not approved"),
            Source::Memory { id, trigger } if blank(id) || blank(trigger) => {
                Some("a memory source needs its id and trigger")
            }
            Source::Commit { hash } if hash.trim().len() < 7 => {
                Some("a commit source needs its hash")
            }
            _ => None,
        }
    }
}

fn short(id: &str) -> String {
    id.chars().take(12).collect()
}

/// What happened to one line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "camelCase")]
pub enum Outcome {
    Added { topic: String, line: String },
    Duplicate { topic: String },
    Rejected { reason: String },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LedgerRow {
    key: String,
    topic: String,
    at_ms: i64,
}

fn ledger_path(root: &Path) -> PathBuf {
    root.join(intel::INTEL_DIR).join(LEDGER_FILE)
}

/// The ledger key of a line: its source and its normalized words.
pub fn ledger_key(source: &Source, text: &str) -> String {
    format!("{}|{}", source.tag(), intel::normalize_title(text))
}

fn ledger(root: &Path) -> HashSet<String> {
    std::fs::read_to_string(ledger_path(root))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<LedgerRow>(l).ok())
        .map(|r| r.key)
        .collect()
}

/// True when this source was promoted before (also when a person removed the line since).
pub fn was_promoted(root: &Path, source: &Source, text: &str) -> bool {
    ledger(root).contains(&ledger_key(source, text))
}

fn remember(root: &Path, key: String, topic: &str) {
    let path = ledger_path(root);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
        if !dir.join(".gitignore").exists() {
            let _ = std::fs::write(dir.join(".gitignore"), "*\n");
        }
    }
    let row = LedgerRow {
        key,
        topic: topic.to_string(),
        at_ms: chrono::Utc::now().timestamp_millis(),
    };
    if let (Ok(mut f), Ok(line)) = (
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path),
        serde_json::to_string(&row),
    ) {
        let _ = writeln!(f, "{line}");
    }
}

/// The topic a line belongs to: the existing note whose topic name or
/// description it shares most words with, or `fallback` when none fits.
pub fn pick_topic(root: &Path, text: &str, fallback: &str) -> String {
    let words = content_words(text);
    let mut best: Option<(usize, String)> = None;
    for note in project_notes::list(root) {
        let topic_words = content_words(&note.topic.replace('-', " "));
        let desc_words = content_words(&note.description);
        let score = words
            .iter()
            .map(|w| {
                if topic_words.contains(w) {
                    3
                } else if desc_words.contains(w) {
                    1
                } else {
                    0
                }
            })
            .sum::<usize>();
        // A topic word counts on its own; description words need two to agree.
        if score >= 2 && best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((score, note.topic.clone()));
        }
    }
    best.map(|(_, t)| t).unwrap_or_else(|| fallback.to_string())
}

fn content_words(text: &str) -> HashSet<String> {
    const STOP: &[&str] = &[
        "the",
        "and",
        "for",
        "with",
        "that",
        "this",
        "from",
        "are",
        "was",
        "use",
        "always",
        "never",
        "must",
        "should",
        "een",
        "het",
        "de",
        "van",
        "voor",
        "met",
        "die",
        "dat",
        "dit",
        "moet",
        "altijd",
        "nooit",
        "you",
        "we",
        "our",
        "not",
        "into",
        "when",
        "how",
        "what",
        "about",
        "decisions",
        "notes",
    ];
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3 && !STOP.contains(w))
        .map(str::to_string)
        .collect()
}

/// The text of a note line without its date and source.
fn line_text(line: &str) -> &str {
    let line = line.trim().trim_start_matches("- ");
    let line = match line.split_once(": ") {
        Some((date, rest)) if date.len() == 10 && date.chars().nth(4) == Some('-') => rest,
        _ => line,
    };
    match line.find(SOURCE_MARK) {
        Some(at) => &line[..at],
        None => line,
    }
}

/// Add one sourced line to a topic note: the never-invent guard. `topic` is the
/// note it goes to (see [`pick_topic`]).
pub fn add(root: &Path, topic: &str, text: &str, source: Option<&Source>) -> Outcome {
    let reject = |reason: &str| Outcome::Rejected {
        reason: reason.to_string(),
    };
    let Some(source) = source else {
        return reject("a line without a source is never written");
    };
    if let Some(reason) = source.refusal() {
        return reject(reason);
    }
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = text.trim().trim_end_matches(['.', ';']).trim();
    if text.chars().count() < 8 {
        return reject("the line is too short to say anything");
    }
    let redacted = crate::redact_secrets(text);
    if redacted != text {
        return reject("the line holds what looks like a secret");
    }
    let text: String = text.chars().take(LINE_MAX_CHARS).collect();
    let slug = match project_notes::topic_slug(topic) {
        Ok(slug) => slug,
        Err(e) => return reject(&e),
    };
    let key = ledger_key(source, &text);
    if ledger(root).contains(&key) {
        return Outcome::Duplicate { topic: slug };
    }
    let old = project_notes::get(root, &slug).ok().flatten();
    // The same words already in the note (any line, by a person or by ax).
    if let Some(note) = &old {
        let dup = note.body.lines().any(|l| {
            let have = line_text(l);
            !have.trim().is_empty() && intel::is_duplicate(have, "", "", &text, "", "")
        });
        if dup {
            remember(root, key, &slug);
            return Outcome::Duplicate { topic: slug };
        }
    }
    let line = format!(
        "- {}: {text}.{SOURCE_MARK}{})",
        chrono::Local::now().format("%Y-%m-%d"),
        source.tag()
    );
    let mut lines: Vec<String> = old
        .as_ref()
        .map(|n| n.body.lines().map(str::to_string).collect())
        .unwrap_or_default();
    lines.push(line.clone());
    // The cap: drop the oldest lines ax wrote until the note fits.
    let size = |lines: &[String]| lines.iter().map(|l| l.chars().count() + 1).sum::<usize>();
    while size(&lines) > AUTO_NOTE_CAP_CHARS {
        let Some(oldest) = lines
            .iter()
            .position(|l| l.contains(SOURCE_MARK) && *l != line)
        else {
            break;
        };
        lines.remove(oldest);
    }
    if size(&lines) > AUTO_NOTE_CAP_CHARS {
        return reject("the note is full of lines a person wrote; ax adds nothing more");
    }
    let description = match &old {
        Some(n) if !n.description.trim().is_empty() => String::new(),
        _ => format!(
            "What was decided about {} (ax keeps it, with sources)",
            slug.replace('-', " ")
        ),
    };
    match project_notes::set(root, &slug, &lines.join("\n"), &description) {
        Ok(_) => {
            remember(root, key, &slug);
            Outcome::Added { topic: slug, line }
        }
        Err(e) => reject(&e),
    }
}

/// Removes the lines ax derived from memory `id` from every topic note, when
/// that memory is purged: the line said what a memory that no longer exists
/// decided. A note that holds nothing else goes too. Lines a person wrote and
/// lines from other sources stay. Returns how many lines were removed.
pub fn forget_memory(root: &Path, id: &str) -> usize {
    let id = id.trim();
    if id.is_empty() {
        return 0;
    }
    let mark = format!("{SOURCE_MARK}memory {} trigger ", short(id));
    let mut removed = 0;
    for note in project_notes::list(root) {
        let kept: Vec<&str> = note.body.lines().filter(|l| !l.contains(&mark)).collect();
        let gone = note.body.lines().count() - kept.len();
        if gone == 0 {
            continue;
        }
        let done = if kept.iter().all(|l| l.trim().is_empty()) {
            project_notes::delete(root, &note.topic).is_ok()
        } else {
            project_notes::set(root, &note.topic, &kept.join("\n"), "").is_ok()
        };
        if done {
            removed += gone;
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn() -> Source {
        Source::Turn {
            session: "axs_claude".into(),
            turn: "t1".into(),
        }
    }

    #[test]
    fn a_line_without_a_source_or_from_a_draft_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(matches!(
            add(root, "money", "Store money as integer cents", None),
            Outcome::Rejected { .. }
        ));
        let draft = Source::Spec {
            id: "billing".into(),
            revision: 2,
            approved: false,
        };
        assert!(matches!(
            add(root, "money", "Invoices round half to even", Some(&draft)),
            Outcome::Rejected { .. }
        ));
        let rule = Source::Rule {
            id: "x".into(),
            approved: false,
        };
        assert!(matches!(
            add(root, "money", "Invoices round half to even", Some(&rule)),
            Outcome::Rejected { .. }
        ));
        let blank = Source::Turn {
            session: "".into(),
            turn: "t".into(),
        };
        assert!(matches!(
            add(root, "money", "Invoices round half to even", Some(&blank)),
            Outcome::Rejected { .. }
        ));
        assert!(project_notes::list(root).is_empty());
    }

    #[test]
    fn a_sourced_line_lands_once_with_its_source_and_the_index() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let out = add(
            root,
            "money",
            "Store money as integer cents.",
            Some(&turn()),
        );
        assert!(matches!(out, Outcome::Added { .. }), "{out:?}");
        let note = project_notes::get(root, "money").unwrap().unwrap();
        assert!(note
            .body
            .contains("Store money as integer cents. (source: session axs_claude turn t1)"));
        let index = std::fs::read_to_string(root.join(".ax/memory/MEMORY.md")).unwrap();
        assert!(index.contains("money"), "{index}");
        // The same words again, from another turn: not added twice.
        let other = Source::Turn {
            session: "axs_copilot".into(),
            turn: "t9".into(),
        };
        let again = add(root, "money", "store money as integer cents", Some(&other));
        assert!(matches!(again, Outcome::Duplicate { .. }), "{again:?}");
        // A line a person removed does not come back from the same source.
        project_notes::set(root, "money", "Hand-written line about money.", "").unwrap();
        let back = add(root, "money", "Store money as integer cents", Some(&turn()));
        assert!(matches!(back, Outcome::Duplicate { .. }), "{back:?}");
    }

    #[test]
    fn a_purged_memory_takes_its_derived_lines_along() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let memory = |id: &str| Source::Memory {
            id: id.into(),
            trigger: "cue".into(),
        };
        let added = |o: Outcome| matches!(o, Outcome::Added { .. });
        assert!(added(add(
            root,
            "decisions",
            "The export timeout is ninety seconds",
            Some(&memory("mem-export-timeout-0001"))
        )));
        assert!(added(add(
            root,
            "decisions",
            "Deploys go out on Thursday afternoon",
            Some(&memory("mem-deploy-day-0002"))
        )));
        assert!(added(add(
            root,
            "scratch",
            "Widgets are calibrated every Monday",
            Some(&memory("mem-export-timeout-0001"))
        )));
        assert_eq!(forget_memory(root, "mem-export-timeout-0001"), 2);
        let decisions = project_notes::get(root, "decisions").unwrap().unwrap();
        assert!(!decisions.body.contains("ninety seconds"));
        assert!(decisions.body.contains("Thursday afternoon"));
        // The note that held nothing else is gone; a second purge finds nothing.
        assert!(project_notes::get(root, "scratch").unwrap().is_none());
        assert_eq!(forget_memory(root, "mem-export-timeout-0001"), 0);
        assert_eq!(forget_memory(root, ""), 0);
    }

    #[test]
    fn secrets_are_refused_and_the_cap_drops_old_auto_lines_only() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let secret = add(
            root,
            "deploy",
            &format!(
                "Use the token {} for deploys",
                concat!("gh", "p_", "abcdefghijklmnopqrstuvwxyz0123456789")
            ),
            Some(&turn()),
        );
        assert!(matches!(secret, Outcome::Rejected { .. }), "{secret:?}");
        project_notes::set(root, "deploy", "A person wrote this line.", "How we deploy").unwrap();
        for i in 0..80 {
            let s = Source::Turn {
                session: "s".into(),
                turn: format!("t{i}"),
            };
            let words: Vec<String> = (0..14)
                .map(|k| format!("q{}z{k}", i * 97 + k * 13))
                .collect();
            let text = format!("Deploy step number {i} {}", words.join(" "));
            add(root, "deploy", &text, Some(&s));
        }
        let note = project_notes::get(root, "deploy").unwrap().unwrap();
        assert!(note.chars <= AUTO_NOTE_CAP_CHARS, "{}", note.chars);
        assert!(note.body.starts_with("A person wrote this line."));
        assert!(note.body.contains("number 79"));
        assert!(!note.body.contains("number 0 "));
        assert_eq!(note.description, "How we deploy");
    }

    #[test]
    fn the_topic_is_an_existing_note_when_one_fits() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        project_notes::set(root, "release-flow", "x", "How this project is released").unwrap();
        assert_eq!(
            pick_topic(
                root,
                "Always tag the release before publishing",
                "decisions"
            ),
            "release-flow"
        );
        assert_eq!(
            pick_topic(root, "Store money as integer cents", "decisions"),
            "decisions"
        );
    }
}

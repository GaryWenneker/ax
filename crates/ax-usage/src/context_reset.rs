//! When an agent's context window was last compacted or cleared.
//!
//! The ax hook for Claude Code runs on `PreCompact` and on `SessionStart` with
//! source `compact`, `clear` or `resume` and calls [`record_reset`]. Preflight
//! compares the time with the last use of a `<ax_ctx>` marker: a marker used
//! before the reset no longer proves the agent holds the bodies, so they are
//! sent again. The file is per project and holds one time, so a reset in one
//! chat makes every context of the project resend once; that costs a resend,
//! never a missing body.
//!
//! A compaction also leaves a [`Capture`]: which chat lost its context, the
//! branch and commit it was on and the turn it was in. The chat's next prompt
//! claims it ([`claim_capture`]) and gets back what ax kept of the chat, once.
//! The capture holds no more than that; what the chat did is read from the
//! kept turns and the `ax_session` notes when the block is built.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Captures kept: one per chat that was compacted, the newest first.
const MAX_CAPTURES: usize = 32;
/// Most characters of the request a capture keeps.
const CAPTURE_REQUEST_CHARS: usize = 600;

fn reset_path(root: &Path) -> PathBuf {
    root.join(".ax").join("ctx-resets.json")
}

/// Record that an agent context was compacted, cleared or resumed now.
pub fn record_reset(root: &Path, reason: &str) -> std::io::Result<()> {
    record_reset_at(root, reason, now_ms())
}

pub fn record_reset_at(root: &Path, reason: &str, at_ms: i64) -> std::io::Result<()> {
    let ax = root.join(".ax");
    if !ax.is_dir() {
        return Ok(());
    }
    let body = serde_json::json!({ "at_ms": at_ms, "reason": reason });
    let path = reset_path(root);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, body.to_string())?;
    std::fs::rename(tmp, path)
}

/// The last reset of the project, in Unix ms.
pub fn last_reset_ms(root: &Path) -> Option<i64> {
    let raw = std::fs::read(reset_path(root)).ok()?;
    let value: serde_json::Value = serde_json::from_slice(&raw).ok()?;
    value.get("at_ms")?.as_i64()
}

/// What `ax context-hook` notes when a chat's context is compacted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Capture {
    /// The chat, by the id its agent gives it.
    pub session: String,
    /// The branch the chat's folder was on: its feature. Empty on a detached
    /// `HEAD` and outside a git checkout.
    pub feature: String,
    /// The commit `HEAD` named. Empty when it is not known.
    pub head: String,
    /// The folder the chat ran in: a worktree has its own `HEAD`.
    pub folder: String,
    /// The hook event, with its source: `PreCompact:auto`.
    pub reason: String,
    pub at_ms: i64,
    /// The turn the chat was in, when a hook saw one start.
    pub turn: String,
    /// What that turn was asked, redacted and on one line.
    pub request: String,
    /// When the chat got its recovery block. 0 while it waits.
    pub sent_ms: i64,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Captures {
    captures: Vec<Capture>,
}

fn captures_path(root: &Path) -> PathBuf {
    root.join(".ax").join("ctx-captures.json")
}

fn read_captures(root: &Path) -> Vec<Capture> {
    std::fs::read(captures_path(root))
        .ok()
        .and_then(|raw| serde_json::from_slice::<Captures>(&raw).ok())
        .map(|c| c.captures)
        .unwrap_or_default()
}

fn write_captures(root: &Path, mut captures: Vec<Capture>) -> std::io::Result<()> {
    captures.sort_by_key(|c| std::cmp::Reverse(c.at_ms));
    captures.truncate(MAX_CAPTURES);
    let path = captures_path(root);
    let tmp = path.with_extension("json.tmp");
    let body = serde_json::to_vec(&Captures { captures })?;
    std::fs::write(&tmp, body)?;
    std::fs::rename(tmp, path)
}

/// Whether a hook event is a compaction: `PreCompact`, or `SessionStart` with
/// source `compact`. A cleared chat starts over on purpose and a resumed one
/// has its transcript back, so neither leaves a capture.
pub fn is_compaction_event(event: &str, source: Option<&str>) -> bool {
    match event.to_ascii_lowercase().as_str() {
        "precompact" => true,
        "sessionstart" => source.is_some_and(|s| s.eq_ignore_ascii_case("compact")),
        _ => false,
    }
}

/// Note that `capture.session` was compacted. A capture of the chat that
/// still waits is kept as it is: `PreCompact` and the `SessionStart` after it
/// are one compaction, and of two compactions in a row the first one says
/// where the chat was when it last held everything.
pub fn record_capture(root: &Path, capture: Capture) -> std::io::Result<()> {
    if capture.session.trim().is_empty() || !root.join(".ax").is_dir() {
        return Ok(());
    }
    let mut captures = read_captures(root);
    if captures
        .iter()
        .any(|c| c.session == capture.session && c.sent_ms == 0)
    {
        return Ok(());
    }
    captures.retain(|c| c.session != capture.session);
    captures.push(capture);
    write_captures(root, captures)
}

/// Whether a chat of the project still waits for its recovery block: the
/// cheap check before the ids of the chat that asks are looked up.
pub fn capture_waits(root: &Path) -> bool {
    read_captures(root).iter().any(|c| c.sent_ms == 0)
}

/// The capture of one of `sessions` that still waits. It is marked as sent:
/// a second call gets `None`, in this process or another.
pub fn claim_capture(root: &Path, sessions: &[String], now_ms: i64) -> Option<Capture> {
    let mut captures = read_captures(root);
    let found = captures
        .iter_mut()
        .filter(|c| c.sent_ms == 0 && sessions.contains(&c.session))
        .max_by_key(|c| c.at_ms)?;
    let claimed = found.clone();
    found.sent_ms = now_ms.max(1);
    write_captures(root, captures).ok()?;
    Some(claimed)
}

/// Build the capture of `session`, whose folder is `dir`, as it stands now:
/// its branch, the commit `HEAD` names and the turn a hook last saw start.
pub fn capture_now(root: &Path, dir: &Path, session: &str, reason: &str) -> Capture {
    let started = ax_memory::intel::started_turn(root, session);
    let request = started
        .as_ref()
        .map(|t| {
            let said = crate::spoken_text(&crate::envelope::unwrap(&t.prompt).text);
            let line = said.split_whitespace().collect::<Vec<_>>().join(" ");
            ax_memory::redact_secrets(&line)
                .chars()
                .take(CAPTURE_REQUEST_CHARS)
                .collect::<String>()
        })
        .unwrap_or_default();
    Capture {
        session: session.to_string(),
        feature: ax_memory::intel::current_branch(dir).unwrap_or_default(),
        head: git_head(dir).unwrap_or_default(),
        folder: dir.display().to_string(),
        reason: reason.to_string(),
        at_ms: now_ms(),
        turn: started.map(|t| t.turn_id).unwrap_or_default(),
        request,
        sent_ms: 0,
    }
}

/// The commit `HEAD` names in the checkout at `dir`.
pub fn git_head(dir: &Path) -> Option<String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "--verify", "-q", "HEAD"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|s| !s.is_empty())
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Whether a hook event means the agent's context lost what it held:
/// `PreCompact`, or `SessionStart` with source `compact`, `clear` or `resume`
/// (Claude Code); `preCompact` / `sessionStart` for Cursor.
pub fn is_reset_event(event: &str, source: Option<&str>) -> bool {
    match event.to_ascii_lowercase().as_str() {
        "precompact" => true,
        "sessionstart" => matches!(
            source.map(str::to_ascii_lowercase).as_deref(),
            Some("compact" | "clear" | "resume")
        ),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reset_is_recorded_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(last_reset_ms(dir.path()), None);
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        record_reset_at(dir.path(), "compact", 42).unwrap();
        assert_eq!(last_reset_ms(dir.path()), Some(42));
    }

    #[test]
    fn only_compaction_clear_and_resume_reset_a_context() {
        assert!(is_reset_event("PreCompact", None));
        assert!(is_reset_event("SessionStart", Some("compact")));
        assert!(is_reset_event("SessionStart", Some("clear")));
        assert!(is_reset_event("SessionStart", Some("resume")));
        assert!(!is_reset_event("SessionStart", Some("startup")));
        assert!(!is_reset_event("UserPromptSubmit", None));
    }

    #[test]
    fn only_a_compaction_leaves_a_capture() {
        assert!(is_compaction_event("PreCompact", Some("auto")));
        assert!(is_compaction_event("preCompact", None));
        assert!(is_compaction_event("SessionStart", Some("compact")));
        assert!(!is_compaction_event("SessionStart", Some("clear")));
        assert!(!is_compaction_event("SessionStart", Some("resume")));
        assert!(!is_compaction_event("SessionStart", None));
    }

    fn capture(session: &str, at_ms: i64) -> Capture {
        Capture {
            session: session.into(),
            feature: "feature/x".into(),
            head: "abc".into(),
            reason: "PreCompact:auto".into(),
            at_ms,
            ..Capture::default()
        }
    }

    #[test]
    fn a_capture_is_claimed_once_by_the_chat_it_is_of() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join(".ax")).unwrap();
        record_capture(root, capture("chat-a", 10)).unwrap();
        record_capture(root, capture("chat-b", 20)).unwrap();
        assert!(capture_waits(root));
        let other = ["chat-c".to_string()];
        assert_eq!(claim_capture(root, &other, 30), None);
        let ids = ["axs_1".to_string(), "chat-a".to_string()];
        let got = claim_capture(root, &ids, 30).unwrap();
        assert_eq!((got.session.as_str(), got.at_ms), ("chat-a", 10));
        assert_eq!(claim_capture(root, &ids, 31), None, "sent once");
        assert!(claim_capture(root, &["chat-b".to_string()], 32).is_some());
        assert!(!capture_waits(root));
    }

    #[test]
    fn the_events_of_one_compaction_leave_one_capture() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join(".ax")).unwrap();
        record_capture(root, capture("chat-a", 10)).unwrap();
        // `SessionStart` with source `compact`, a moment after `PreCompact`.
        let mut later = capture("chat-a", 12);
        later.head = "def".into();
        record_capture(root, later).unwrap();
        let ids = ["chat-a".to_string()];
        let got = claim_capture(root, &ids, 30).unwrap();
        assert_eq!((got.at_ms, got.head.as_str()), (10, "abc"));
        // The next compaction of the chat leaves a new one.
        record_capture(root, capture("chat-a", 40)).unwrap();
        assert_eq!(claim_capture(root, &ids, 50).unwrap().at_ms, 40);
    }

    #[test]
    fn a_capture_needs_a_chat_and_an_ax_project() {
        let dir = tempfile::tempdir().unwrap();
        record_capture(dir.path(), capture("chat-a", 10)).unwrap();
        assert!(!captures_path(dir.path()).exists(), "no .ax folder");
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        record_capture(dir.path(), capture(" ", 10)).unwrap();
        assert!(!captures_path(dir.path()).exists(), "no chat id");
    }

    #[test]
    fn only_the_newest_captures_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join(".ax")).unwrap();
        for n in 0..(MAX_CAPTURES as i64 + 5) {
            record_capture(root, capture(&format!("chat-{n}"), n)).unwrap();
        }
        let kept = read_captures(root);
        assert_eq!(kept.len(), MAX_CAPTURES);
        assert_eq!(kept[0].session, format!("chat-{}", MAX_CAPTURES + 4));
    }
}

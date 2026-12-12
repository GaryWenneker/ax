//! When an agent's context window was last compacted or cleared.
//!
//! The ax hook for Claude Code runs on `PreCompact` and on `SessionStart` with
//! source `compact`, `clear` or `resume` and calls [`record_reset`]. Preflight
//! compares the time with the last use of a `<ax_ctx>` marker: a marker used
//! before the reset no longer proves the agent holds the bodies, so they are
//! sent again. The file is per project and holds one time, so a reset in one
//! chat makes every context of the project resend once; that costs a resend,
//! never a missing body.

use std::path::{Path, PathBuf};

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
}

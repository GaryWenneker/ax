//! The commit this program was built from and when it was built (see build.rs).

use serde_json::{json, Value};

/// The package version, such as 2026.11.0.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The short commit hash, `-dirty` when the tree had changes; empty outside git.
pub const COMMIT: &str = env!("AX_BUILD_COMMIT");
/// The commit's own time (RFC 3339); empty outside git.
pub const COMMIT_TIME: &str = env!("AX_BUILD_COMMIT_TIME");
const EPOCH: &str = env!("AX_BUILD_EPOCH");

/// When the program was built, in Unix milliseconds.
pub fn built_at_ms() -> i64 {
    EPOCH.parse::<i64>().unwrap_or(0) * 1000
}

/// A time in this machine's zone, for a sentence.
pub fn local_time(ms: i64) -> String {
    ax_usage::work_overview::local_time(ms, "%Y-%m-%d %H:%M (UTC%:z)")
}

/// The stamp alone: `commit a1b2c3d4e, built 2026-12-12 15:40 (UTC+01:00)`;
/// empty when the program carries none.
pub fn details() -> String {
    let mut parts = Vec::new();
    if !COMMIT.is_empty() {
        parts.push(format!("commit {COMMIT}"));
    }
    if built_at_ms() > 0 {
        parts.push(format!("built {}", local_time(built_at_ms())));
    }
    parts.join(", ")
}

/// One line: `ax 2026.11.0 (commit a1b2c3d4e, built 2026-12-12 15:40 (UTC+01:00))`.
pub fn line(program: &str) -> String {
    match details() {
        d if d.is_empty() => format!("{program} {VERSION}"),
        d => format!("{program} {VERSION} ({d})"),
    }
}

/// The same as JSON, for ax_status and the MCP serverInfo.
pub fn json(program: &str) -> Value {
    json!({
        "program": program,
        "version": VERSION,
        "commit": COMMIT,
        "commitTime": COMMIT_TIME,
        "builtAtMs": built_at_ms(),
        "builtAt": local_time(built_at_ms()),
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_version_line_closes_every_parenthesis() {
        let line = super::line("ax");
        assert_eq!(
            line.matches('(').count(),
            line.matches(')').count(),
            "{line}"
        );
        let details = super::details();
        assert_eq!(
            details.matches('(').count(),
            details.matches(')').count(),
            "{details}"
        );
        assert!(!details.starts_with('('));
    }
}

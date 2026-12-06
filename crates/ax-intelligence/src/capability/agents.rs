//! Agent Intelligence, reduced (spec decision D12): which installed agent
//! environment suits a task. Agent definitions and their export wait for the
//! agent-orchestration spec.
//!
//! The capability matrix states only what has a source. What ax's own
//! installer does for a target is known from this repository. What a vendor
//! supports beyond that is `not_verified` until someone checks the vendor's
//! documentation and records the source; ax does not guess.

use std::collections::BTreeMap;

/// The install targets of `ax-installer` (`targets.rs`).
pub const TARGETS: &[&str] = &[
    "claude",
    "cursor",
    "codex",
    "opencode",
    "hermes",
    "gemini",
    "antigravity",
    "kiro",
    "vscode",
    "windsurf",
    "zed",
    "continue",
    "jetbrains",
];

/// Targets for which the installer's CLI catalog holds a headless mode.
const HEADLESS: &[&str] = &["claude", "cursor", "codex", "gemini", "opencode", "kiro"];

pub const CAPABILITIES: &[&str] = &[
    "instructions_file",
    "headless_cli",
    "mcp",
    "skills",
    "subagents",
    "hooks",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Support {
    Yes { source: String },
    No { source: String },
    NotVerified,
}

pub type Matrix = BTreeMap<String, BTreeMap<String, Support>>;

/// The matrix as far as this repository can vouch for it.
pub fn builtin_matrix() -> Matrix {
    TARGETS
        .iter()
        .map(|target| {
            let mut row: BTreeMap<String, Support> = CAPABILITIES
                .iter()
                .map(|capability| ((*capability).to_string(), Support::NotVerified))
                .collect();
            row.insert(
                "instructions_file".into(),
                Support::Yes {
                    source: "ax-installer writes its bootstrap instructions for this target".into(),
                },
            );
            if HEADLESS.contains(target) {
                row.insert(
                    "headless_cli".into(),
                    Support::Yes {
                        source: "ax-installer cli_catalog has a headless mode for this target"
                            .into(),
                    },
                );
            }
            ((*target).to_string(), row)
        })
        .collect()
}

/// Record a checked fact. A cell is only ever set with a source.
pub fn record(
    matrix: &mut Matrix,
    target: &str,
    capability: &str,
    supported: bool,
    source: &str,
) -> bool {
    if source.trim().is_empty() || !CAPABILITIES.contains(&capability) {
        return false;
    }
    let Some(row) = matrix.get_mut(target) else {
        return false;
    };
    let source = source.trim().to_string();
    row.insert(
        capability.to_string(),
        if supported {
            Support::Yes { source }
        } else {
            Support::No { source }
        },
    );
    true
}

#[derive(Debug, Clone, PartialEq)]
pub struct Match {
    pub target: String,
    /// Needed capabilities that are known to be there.
    pub confirmed: Vec<String>,
    /// Needed capabilities nobody has verified for this target.
    pub unverified: Vec<String>,
    pub reason: String,
}

/// Installed targets that are not known to lack anything the task needs,
/// best first: more confirmed needs, then fewer unverified ones, then name.
pub fn match_task(needs: &[&str], installed: &[&str], matrix: &Matrix) -> Vec<Match> {
    let mut out: Vec<Match> = installed
        .iter()
        .filter_map(|target| {
            let row = matrix.get(*target)?;
            let mut confirmed = Vec::new();
            let mut unverified = Vec::new();
            for need in needs {
                match row.get(*need) {
                    Some(Support::Yes { .. }) => confirmed.push((*need).to_string()),
                    Some(Support::No { .. }) => return None,
                    _ => unverified.push((*need).to_string()),
                }
            }
            let reason = match (confirmed.is_empty(), unverified.is_empty()) {
                (_, true) => format!("has everything the task needs: {}", confirmed.join(", ")),
                (true, false) => {
                    format!("nothing is verified for it yet: {}", unverified.join(", "))
                }
                (false, false) => format!(
                    "has {}; not verified: {}",
                    confirmed.join(", "),
                    unverified.join(", ")
                ),
            };
            Some(Match {
                target: (*target).to_string(),
                confirmed,
                unverified,
                reason,
            })
        })
        .collect();
    out.sort_by(|a, b| {
        b.confirmed
            .len()
            .cmp(&a.confirmed.len())
            .then(a.unverified.len().cmp(&b.unverified.len()))
            .then(a.target.cmp(&b.target))
    });
    out
}

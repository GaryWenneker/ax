//! Which ax version last ran `ax init` in a project, and whether a newer ax asks for it again.
//!
//! A successful `ax init` writes its version to `.ax/init-version`. An ax that is newer than
//! that stamp, or finds none in an existing project, reports the project as due: the CLI and
//! AX Admin then offer to run `ax init`. Nothing here runs it.

use std::path::{Path, PathBuf};

/// The stamp file inside `.ax/`.
pub const STAMP_FILE: &str = "init-version";

/// A project whose last `ax init` was done by an older ax.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitDue {
    /// The version that last ran `ax init`; `None` when no version was recorded.
    pub last: Option<String>,
    /// The ax version that asks for it now.
    pub current: String,
}

impl InitDue {
    /// One sentence for people and agents, without the command to run.
    pub fn reason(&self) -> String {
        match &self.last {
            Some(last) => format!(
                "ax {} is installed, but `ax init` last ran here with {last}.",
                self.current
            ),
            None => format!(
                "ax {} is installed, and it has no record of an `ax init` here.",
                self.current
            ),
        }
    }

    /// The fields the JSON answers carry.
    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({ "lastVersion": self.last, "version": self.current })
    }
}

fn stamp_path(root: &Path) -> PathBuf {
    root.join(".ax").join(STAMP_FILE)
}

/// The version alone, from a version or the line `ax version` prints
/// (`ax 2026.14.0 (headless)`), without a leading `v`.
fn bare(version: &str) -> &str {
    version
        .split_whitespace()
        .map(|word| word.strip_prefix('v').unwrap_or(word))
        .find(|word| word.starts_with(|c: char| c.is_ascii_digit()))
        .unwrap_or_default()
}

/// `major.minor.patch`; a pre-release or build suffix is ignored.
fn parse(version: &str) -> Option<[u64; 3]> {
    let core = bare(version).split(['-', '+']).next()?;
    let mut parts = core.split('.').map(|part| part.parse::<u64>().ok());
    let parsed = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(parsed)
}

/// Record that `version` ran `ax init` in `root`.
pub fn record(root: &Path, version: &str) -> std::io::Result<()> {
    crate::atomic_write(&stamp_path(root), version.trim().as_bytes())
}

/// Whether `root` is an ax project that `current` has not been initialized with yet.
/// An older ax than the stamp asks for nothing.
pub fn due(root: &Path, current: &str) -> Option<InitDue> {
    if !root.join(".ax").join("ax.db").is_file() {
        return None;
    }
    let now = parse(current)?;
    let last = std::fs::read_to_string(stamp_path(root))
        .ok()
        .map(|text| text.trim().to_string())
        .filter(|text| parse(text).is_some());
    if last
        .as_deref()
        .and_then(parse)
        .is_some_and(|last| last >= now)
    {
        return None;
    }
    Some(InitDue {
        last,
        current: bare(current).to_string(),
    })
}

/// Whether git runs `ax sync` from the hooks of the repository `root` is in. A project
/// initialized with `--no-hooks` has none, and a re-run that keeps its choices adds none.
pub fn has_sync_hooks(root: &Path) -> bool {
    let Some(git) = root
        .ancestors()
        .map(|dir| dir.join(".git"))
        .find(|p| p.exists())
    else {
        return false;
    };
    let mut dir = git.clone();
    // A linked worktree: `.git` is a file that names its folder, which names the shared one.
    if let Ok(text) = std::fs::read_to_string(&git) {
        let Some(own) = text.trim().strip_prefix("gitdir:") else {
            return false;
        };
        dir = git.parent().unwrap_or(root).join(own.trim());
        if let Ok(common) = std::fs::read_to_string(dir.join("commondir")) {
            dir = dir.join(common.trim());
        }
    }
    ["post-commit", "post-merge", "post-checkout"]
        .iter()
        .any(|name| {
            std::fs::read_to_string(dir.join("hooks").join(name)).is_ok_and(|text| {
                text.lines().any(|line| {
                    !line.trim_start().starts_with('#') && line.contains("sync --quiet")
                })
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_hooks_are_found_in_a_repository_and_in_a_linked_worktree() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        let hooks = repo.join(".git/hooks");
        std::fs::create_dir_all(&hooks).unwrap();
        assert!(!has_sync_hooks(&repo));
        std::fs::write(hooks.join("post-commit"), "#!/bin/sh\n# ax sync --quiet\n").unwrap();
        assert!(!has_sync_hooks(&repo), "a comment is no hook");
        std::fs::write(
            hooks.join("post-commit"),
            "#!/bin/sh\n/opt/ax sync --quiet\n",
        )
        .unwrap();
        assert!(has_sync_hooks(&repo));
        assert!(has_sync_hooks(&repo.join("sub/folder")));
        let own = repo.join(".git/worktrees/wt");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(own.join("commondir"), "../..\n").unwrap();
        let tree = dir.path().join("wt");
        std::fs::create_dir(&tree).unwrap();
        std::fs::write(tree.join(".git"), format!("gitdir: {}\n", own.display())).unwrap();
        assert!(has_sync_hooks(&tree));
        assert!(!has_sync_hooks(dir.path()));
    }

    fn project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".ax")).unwrap();
        std::fs::write(dir.path().join(".ax/ax.db"), b"").unwrap();
        dir
    }

    #[test]
    fn a_folder_without_ax_is_never_due() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(due(dir.path(), "2026.14.0"), None);
    }

    #[test]
    fn a_newer_ax_is_due_until_init_ran() {
        let dir = project();
        assert_eq!(due(dir.path(), "2026.14.0").unwrap().last, None);
        record(dir.path(), "2026.13.14").unwrap();
        let found = due(dir.path(), "2026.14.0").unwrap();
        assert_eq!(found.last.as_deref(), Some("2026.13.14"));
        assert!(found.reason().contains("2026.13.14"), "{}", found.reason());
        record(dir.path(), "2026.14.0").unwrap();
        assert_eq!(due(dir.path(), "2026.14.0"), None);
    }

    #[test]
    fn versions_compare_as_numbers_and_an_older_ax_asks_nothing() {
        let dir = project();
        record(dir.path(), "2026.9.0").unwrap();
        assert!(due(dir.path(), "2026.10.0").is_some());
        assert_eq!(due(dir.path(), "2026.8.9"), None);
        // As AX Admin reads it from `ax version`.
        let found = due(dir.path(), "ax 2026.10.0 (headless)").unwrap();
        assert_eq!(found.current, "2026.10.0");
    }

    #[test]
    fn an_unreadable_stamp_counts_as_none() {
        let dir = project();
        record(dir.path(), "local-build").unwrap();
        assert_eq!(due(dir.path(), "2026.14.0").unwrap().last, None);
    }
}

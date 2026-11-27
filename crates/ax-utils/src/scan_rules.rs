//! Which project paths the indexer may take.
//!
//! The full scan walks the tree and prunes entries by name. Every other way a
//! path reaches the index (the file watcher, an explicit re-index of a list of
//! paths) has to apply the same names, or `.git` internals and build output
//! slip in through the side door. Keep this the single list.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Directory and file names always skipped, even when not gitignored.
pub const BUILTIN_SKIP_DIRS: &[&str] = &[
    "node_modules",
    "target",
    "dist",
    "build",
    ".git",
    "vendor",
    "tmp",
    "temp",
    ".ax",
    ".fastembed_cache",
];

/// Dot-directories that still contain project source. Every other name that
/// starts with a dot is skipped (e.g. `.git`, `.claude`, `.idea`, `.env`).
pub const INDEXED_DOT_DIRS: &[&str] = &[".scripts"];

/// Whether a single directory or file name may be walked into or indexed.
pub fn keep_entry_name(name: &str) -> bool {
    if BUILTIN_SKIP_DIRS.contains(&name) {
        return false;
    }
    if name.starts_with('.') {
        return INDEXED_DOT_DIRS.contains(&name);
    }
    true
}

/// Whether a project-relative path passes the name rules on every segment.
///
/// Rejects empty, absolute, and `..` paths: those are never project files.
/// Gitignore and `ax.json` excludes are separate checks the caller makes.
pub fn keep_rel_path(rel: &str) -> bool {
    let rel = rel.replace('\\', "/");
    if rel.is_empty() || rel.starts_with('/') || has_drive_prefix(&rel) {
        return false;
    }
    rel.split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .all(|s| s != ".." && keep_entry_name(s))
}

/// Whether `dir` is the checkout of a linked git worktree: its `.git` is a file
/// whose `gitdir:` points into some repository's `worktrees/` folder.
///
/// A worktree nested inside the project (e.g. `.claude/worktrees/<name>`) is a
/// second copy of the whole tree, so indexing it duplicates every symbol.
/// Submodules also have a `.git` file, but theirs points into `modules/`, and
/// they stay indexed.
pub fn is_linked_worktree(dir: &Path) -> bool {
    let dot_git = dir.join(".git");
    match std::fs::symlink_metadata(&dot_git) {
        Ok(meta) if meta.is_file() => {}
        _ => return false,
    }
    std::fs::read_to_string(&dot_git)
        .map(|text| {
            text.lines().any(|line| {
                line.trim()
                    .strip_prefix("gitdir:")
                    .is_some_and(|g| g.replace('\\', "/").contains("/worktrees/"))
            })
        })
        .unwrap_or(false)
}

/// Whether a directory between `root` (exclusive) and the file at `rel` is a
/// linked worktree. The project root itself may be a worktree; that is fine.
/// `cache` remembers each directory's answer across a batch of paths.
pub fn inside_nested_worktree(root: &Path, rel: &str, cache: &mut HashMap<PathBuf, bool>) -> bool {
    let rel = rel.replace('\\', "/");
    let mut segments: Vec<&str> = rel.split('/').filter(|s| !s.is_empty()).collect();
    segments.pop(); // the file itself
    let mut dir = root.to_path_buf();
    for segment in segments {
        dir.push(segment);
        let hit = *cache
            .entry(dir.clone())
            .or_insert_with(|| is_linked_worktree(&dir));
        if hit {
            return true;
        }
    }
    false
}

fn has_drive_prefix(rel: &str) -> bool {
    let b = rel.as_bytes();
    b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_internals_are_never_kept() {
        for rel in [
            ".git/config",
            ".git/gk/config",
            ".git/objects/fc/4062f0e196e80879e9d350ce03945cd199a370",
            ".git/logs/refs/heads/main",
            "sub/.git/HEAD",
        ] {
            assert!(!keep_rel_path(rel), "{rel}");
        }
    }

    #[test]
    fn builtin_and_dot_dirs_follow_the_scan() {
        assert!(keep_rel_path("src/lib.rs"));
        assert!(keep_rel_path(".scripts/wcag/Triage.cs"));
        assert!(keep_rel_path("./src/lib.rs"));
        for rel in [
            "node_modules/x/index.js",
            "a/target/debug/x.rs",
            ".ax/ax.db",
            ".claude/worktrees/w/src/lib.rs",
            ".env",
            "../outside.rs",
            "/abs/path.rs",
            "C:/abs/path.rs",
            "",
        ] {
            assert!(!keep_rel_path(rel), "{rel}");
        }
    }

    #[test]
    fn nested_linked_worktrees_are_found_and_submodules_are_not() {
        let dir = std::env::temp_dir().join(format!(
            "ax-scan-rules-wt-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(dir.join("wt/src")).unwrap();
        std::fs::create_dir_all(dir.join("sub/src")).unwrap();
        std::fs::write(dir.join("wt/.git"), "gitdir: /repo/.git/worktrees/wt\n").unwrap();
        std::fs::write(dir.join("sub/.git"), "gitdir: ../.git/modules/sub\n").unwrap();
        // The project root may itself be a worktree; that must not hide it.
        std::fs::write(dir.join(".git"), "gitdir: /repo/.git/worktrees/root\n").unwrap();
        let mut cache = HashMap::new();
        assert!(is_linked_worktree(&dir.join("wt")));
        assert!(!is_linked_worktree(&dir.join("sub")));
        assert!(inside_nested_worktree(&dir, "wt/src/lib.rs", &mut cache));
        assert!(!inside_nested_worktree(&dir, "sub/src/lib.rs", &mut cache));
        assert!(!inside_nested_worktree(&dir, "src/lib.rs", &mut cache));
        assert!(!inside_nested_worktree(&dir, "wt", &mut cache));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

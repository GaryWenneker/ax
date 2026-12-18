//! The git hooks ax writes never fail or hold up the Git command that runs
//! them: every line passes `--git-hook` and ends in `|| true`, post-checkout
//! runs no quality gate, the commands return at once while a rebase,
//! cherry-pick, revert, merge or bisect is in progress, and the gate copes
//! with a repository that has no `main` branch.

mod common;

use std::path::Path;

use common::{ax_command, git};

fn ax(root: &Path, args: &[&str]) -> std::process::Output {
    ax_command()
        .current_dir(root)
        .args(args)
        .output()
        .expect("run ax")
}

/// A repository on `trunk` only: no `main`, `master`, `develop` or remote.
fn trunk_repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "trunk"]);
    git(root, &["config", "user.email", "ax@test"]);
    git(root, &["config", "user.name", "ax"]);
    std::fs::write(root.join("lib.rs"), "pub fn a() {}\n").unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "init"]);
    dir
}

#[test]
fn hooks_never_fail_checkout_commit_or_rebase_in_a_repo_without_main() {
    let dir = trunk_repo();
    let root = dir.path();
    let init = ax(root, &["init"]);
    assert!(
        init.status.success(),
        "{}",
        String::from_utf8_lossy(&init.stderr)
    );

    let hooks = root.join(".git").join("hooks");
    let checkout = std::fs::read_to_string(hooks.join("post-checkout")).unwrap();
    assert!(!checkout.contains(" ship "), "{checkout}");
    for name in ["post-commit", "post-merge", "post-checkout"] {
        let text = std::fs::read_to_string(hooks.join(name)).unwrap();
        for line in text.lines().filter(|l| !l.starts_with("#!")) {
            assert!(line.ends_with(" --git-hook || true"), "{name}: {line}");
        }
    }

    // The gate itself copes with the missing base branch.
    let gate = ax(root, &["ship", "--evaluate", "--quiet"]);
    assert!(
        gate.status.success(),
        "{}",
        String::from_utf8_lossy(&gate.stderr)
    );

    // Branch switch, commits (post-commit runs the gate) and a rebase all succeed.
    git(root, &["checkout", "-q", "-b", "feature"]);
    // ax keeps its own files in .ax/: only the source files are committed.
    std::fs::write(root.join(".git").join("info").join("exclude"), ".ax/\n").unwrap();
    std::fs::write(root.join("b.rs"), "pub fn b() {}\n").unwrap();
    git(root, &["add", "b.rs"]);
    git(root, &["commit", "-q", "-m", "feature"]);
    git(root, &["checkout", "-q", "trunk"]);
    std::fs::write(root.join("c.rs"), "pub fn c() {}\n").unwrap();
    git(root, &["add", "c.rs"]);
    git(root, &["commit", "-q", "-m", "trunk"]);
    git(root, &["checkout", "-q", "feature"]);
    git(root, &["rebase", "-q", "trunk"]);
    assert!(root.join("c.rs").is_file() && root.join("b.rs").is_file());
}

#[test]
fn a_hook_run_returns_at_once_while_a_rebase_is_in_progress() {
    let dir = trunk_repo();
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git").join("rebase-merge")).unwrap();
    // Without --quiet this would print the missing project and exit 1.
    for args in [
        &["sync", "--git-hook"][..],
        &["ship", "--evaluate", "--git-hook"][..],
    ] {
        let out = ax(root, args);
        assert!(out.status.success(), "{args:?}");
        assert!(out.stdout.is_empty() && out.stderr.is_empty(), "{args:?}");
    }
}

#[test]
fn a_hook_run_that_fails_still_exits_zero() {
    let dir = trunk_repo();
    // Not initialized: without --git-hook, `ax sync` exits 1.
    let plain = ax(dir.path(), &["sync"]);
    assert_eq!(plain.status.code(), Some(1));
    let hooked = ax(dir.path(), &["sync", "--git-hook"]);
    assert!(hooked.status.success());
    assert!(
        String::from_utf8_lossy(&hooked.stderr).contains("ax (git hook): the command failed"),
        "{}",
        String::from_utf8_lossy(&hooked.stderr)
    );
}

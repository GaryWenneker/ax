//! What a checkout's own files say about its branches, read without starting
//! git. The prompt hook is a new process for every prompt and asks for the
//! branch and the default branch each time; a `git` process costs about 10 ms
//! each on macOS (measured 2026-12-24), reading two small files does not.
//!
//! Only the plain layout is read here: a `.git` directory, or the `.git` file
//! of a linked worktree, with refs as files and `packed-refs`. Anything else
//! (a reftable store, a git directory named by the environment, a bare
//! repository) gives `None`, and the caller asks git as before.

use std::path::{Path, PathBuf};

/// The git directories of a checkout.
pub(crate) struct Checkout {
    /// Where this working tree's own `HEAD` is.
    git_dir: PathBuf,
    /// Where the refs all working trees share are.
    common: PathBuf,
}

/// What a checkout's `HEAD` names.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Head {
    /// A branch that exists.
    Branch(String),
    /// A commit: no line of work.
    Detached,
}

impl Checkout {
    /// The checkout `dir` is in. `None` when `dir` is no folder, no `.git` is
    /// found from it upwards, or the repository is not in the plain layout.
    pub(crate) fn of(dir: &Path) -> Option<Self> {
        // git itself would read these instead of the folder's `.git`.
        const OVERRIDES: &[&str] = &[
            "GIT_DIR",
            "GIT_COMMON_DIR",
            "GIT_WORK_TREE",
            "GIT_CEILING_DIRECTORIES",
            "GIT_DISCOVERY_ACROSS_FILESYSTEM",
        ];
        if OVERRIDES
            .iter()
            .any(|name| std::env::var_os(name).is_some())
            || !dir.is_dir()
        {
            return None;
        }
        let mut at = Some(dir);
        while let Some(folder) = at {
            let dot = folder.join(".git");
            if let Ok(meta) = std::fs::metadata(&dot) {
                let git_dir = if meta.is_dir() {
                    dot
                } else {
                    // A linked worktree or a submodule: `gitdir: <path>`.
                    let text = std::fs::read_to_string(&dot).ok()?;
                    let path = Path::new(text.lines().next()?.strip_prefix("gitdir:")?.trim());
                    if path.is_absolute() {
                        path.to_path_buf()
                    } else {
                        folder.join(path)
                    }
                };
                let common = match std::fs::read_to_string(git_dir.join("commondir")) {
                    Ok(text) => {
                        let path = Path::new(text.trim());
                        if path.is_absolute() {
                            path.to_path_buf()
                        } else {
                            git_dir.join(path)
                        }
                    }
                    Err(_) => git_dir.clone(),
                };
                // Refs in a reftable store are no files.
                if common.join("reftable").exists() || !git_dir.join("HEAD").is_file() {
                    return None;
                }
                return Some(Self { git_dir, common });
            }
            at = folder.parent();
        }
        None
    }

    /// What `HEAD` names. `None` when the files do not settle it (a branch
    /// without a commit yet, a `HEAD` that names something else than a
    /// branch): git answers then.
    pub(crate) fn head(&self) -> Option<Head> {
        let text = std::fs::read_to_string(self.git_dir.join("HEAD")).ok()?;
        let text = text.trim();
        match text.strip_prefix("ref:").map(str::trim) {
            Some(target) => {
                let branch = target.strip_prefix("refs/heads/")?;
                self.has_ref(target)
                    .then(|| Head::Branch(branch.to_string()))
            }
            None => (text.len() >= 40 && text.bytes().all(|b| b.is_ascii_hexdigit()))
                .then_some(Head::Detached),
        }
    }

    /// The branch `origin/HEAD` points at (`main`), when it points at one.
    pub(crate) fn origin_head(&self) -> Option<String> {
        let text = std::fs::read_to_string(self.common.join("refs/remotes/origin/HEAD")).ok()?;
        let name = text
            .trim()
            .strip_prefix("ref:")?
            .trim()
            .strip_prefix("refs/remotes/origin/")?;
        (!name.is_empty()).then(|| name.to_string())
    }

    /// Whether the ref `name` (`refs/heads/main`) exists, as a file or in
    /// `packed-refs`.
    pub(crate) fn has_ref(&self, name: &str) -> bool {
        if self.common.join(name).is_file() || self.git_dir.join(name).is_file() {
            return true;
        }
        std::fs::read_to_string(self.common.join("packed-refs")).is_ok_and(|packed| {
            packed.lines().any(|line| {
                line.split_once(' ').is_some_and(|(hash, packed_name)| {
                    !hash.starts_with('^') && packed_name == name
                })
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "-q", "-b", "main"]);
        std::fs::write(dir.path().join("a.txt"), "a").unwrap();
        git(dir.path(), &["add", "a.txt"]);
        git(dir.path(), &["commit", "-q", "-m", "first"]);
        dir
    }

    #[test]
    fn head_names_the_branch_as_git_does() {
        let dir = repo();
        git(dir.path(), &["checkout", "-q", "-b", "feat/hook-time"]);
        let sub = dir.path().join("crates/deep");
        std::fs::create_dir_all(&sub).unwrap();
        for at in [dir.path(), sub.as_path()] {
            assert_eq!(
                Checkout::of(at).unwrap().head(),
                Some(Head::Branch("feat/hook-time".into()))
            );
            assert_eq!(
                git(at, &["rev-parse", "--abbrev-ref", "HEAD"]),
                "feat/hook-time"
            );
        }
    }

    #[test]
    fn a_packed_branch_is_found() {
        let dir = repo();
        git(dir.path(), &["checkout", "-q", "-b", "packed"]);
        git(dir.path(), &["pack-refs", "--all"]);
        assert!(!dir.path().join(".git/refs/heads/packed").exists());
        let checkout = Checkout::of(dir.path()).unwrap();
        assert_eq!(checkout.head(), Some(Head::Branch("packed".into())));
        assert!(checkout.has_ref("refs/heads/main"));
        assert!(!checkout.has_ref("refs/heads/mai"));
    }

    #[test]
    fn a_detached_head_names_no_branch() {
        let dir = repo();
        git(dir.path(), &["checkout", "-q", "--detach"]);
        assert_eq!(
            Checkout::of(dir.path()).unwrap().head(),
            Some(Head::Detached)
        );
    }

    #[test]
    fn a_branch_without_a_commit_is_left_to_git() {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "-q", "-b", "main"]);
        assert_eq!(Checkout::of(dir.path()).unwrap().head(), None);
    }

    #[test]
    fn a_linked_worktree_has_its_own_head_and_the_shared_refs() {
        let dir = repo();
        let other = tempfile::tempdir().unwrap();
        let tree = other.path().join("tree");
        git(
            dir.path(),
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "side",
                tree.to_str().unwrap(),
            ],
        );
        let checkout = Checkout::of(&tree).unwrap();
        assert_eq!(checkout.head(), Some(Head::Branch("side".into())));
        assert!(checkout.has_ref("refs/heads/main"));
        assert_eq!(
            Checkout::of(dir.path()).unwrap().head(),
            Some(Head::Branch("main".into()))
        );
    }

    #[test]
    fn origin_head_is_read_when_set() {
        let dir = repo();
        let checkout = Checkout::of(dir.path()).unwrap();
        assert_eq!(checkout.origin_head(), None);
        let clone = tempfile::tempdir().unwrap();
        git(
            clone.path(),
            &["clone", "-q", dir.path().to_str().unwrap(), "copy"],
        );
        let copy = clone.path().join("copy");
        assert_eq!(
            Checkout::of(&copy).unwrap().origin_head(),
            Some("main".into())
        );
        assert_eq!(
            git(
                &copy,
                &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"]
            ),
            "origin/main"
        );
    }

    #[test]
    fn no_checkout_outside_git_and_for_a_missing_folder() {
        let dir = tempfile::tempdir().unwrap();
        // A temp folder can sit inside a checkout on a developer's machine.
        if Checkout::of(dir.path()).is_none() {
            assert!(Checkout::of(&dir.path().join("gone")).is_none());
        }
        let inside = repo();
        assert!(Checkout::of(&inside.path().join("gone")).is_none());
    }
}

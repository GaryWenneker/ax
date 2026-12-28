//! Resolve git repositories for the quality gate (workspace may contain multiple repos).

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use ax_git::{diff_vs_base, ChangedFile, ChangedHunk, GitContext, GitError};
use ax_remote::ShipConfig;

/// Relative folder names under `workspace` that contain a `.git` directory (depth 1).
pub fn discover_git_repos(workspace: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(workspace) else {
        return Vec::new();
    };

    let mut repos: Vec<String> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !entry.file_type().ok()?.is_dir() {
                return None;
            }
            if !path.join(".git").exists() {
                return None;
            }
            path.file_name()?.to_str().map(str::to_string)
        })
        .collect();

    repos.sort();
    repos
}

/// Fill `ship.git_roots` from discovery and merge newly cloned repos into the list.
///
/// With no repos configured, `git_roots` becomes the discovered depth-1 repos.
/// With `git_roots` configured, every entry that is still a git repository on
/// disk is kept (nested paths such as `services/api` included), in its
/// configured order, and newly discovered repos are appended. A configuration
/// that names only the single `git_root` is left as it is. Persists to
/// `.ax/ship.toml` only when `git_roots` changes.
pub fn sync_discovered_git_roots(workspace: &Path, config: &mut ShipConfig) -> Vec<String> {
    let discovered = discover_git_repos(workspace);

    if workspace.join(".git").exists() {
        return discovered;
    }

    let has_single_root = config
        .ship
        .git_root
        .as_ref()
        .is_some_and(|s| !s.trim().is_empty());

    if config.ship.git_roots.is_empty() {
        if !has_single_root && !discovered.is_empty() {
            config.ship.git_roots = discovered.clone();
            let _ = ax_remote::save_ship_config(workspace, config);
            return discovered;
        }
    } else if !discovered.is_empty() {
        let before = config.ship.git_roots.clone();
        config.ship.git_roots.retain(|r| is_git_repo(workspace, r));
        for repo in &discovered {
            if !config.ship.git_roots.contains(repo) {
                config.ship.git_roots.push(repo.clone());
            }
        }
        if config.ship.git_roots != before {
            let _ = ax_remote::save_ship_config(workspace, config);
        }
    }

    resolve_sonar_repo_names(workspace, config)
}

/// Whether `rel` (relative to `workspace`) is a git repository on disk.
fn is_git_repo(workspace: &Path, rel: &str) -> bool {
    let rel = rel.trim();
    !rel.is_empty() && workspace.join(rel).join(".git").exists()
}

/// Git repo folder names for Sonar provisioning — configured roots plus any autodiscovered repos.
/// Repos listed in `sonar.exclude_repos` are filtered out.
pub fn resolve_sonar_repo_names(workspace: &Path, config: &ShipConfig) -> Vec<String> {
    let discovered = discover_git_repos(workspace);
    let mut names = if config.ship.git_roots.is_empty() {
        discovered
    } else {
        let mut merged: Vec<String> = config
            .ship
            .git_roots
            .iter()
            .filter(|r| is_git_repo(workspace, r))
            .cloned()
            .collect();
        for repo in discovered {
            if !merged.contains(&repo) {
                merged.push(repo);
            }
        }
        merged.sort();
        merged.dedup();
        merged
    };
    let excluded: HashSet<&str> = config
        .sonar
        .exclude_repos
        .iter()
        .map(|s| s.as_str())
        .collect();
    if !excluded.is_empty() {
        names.retain(|name| !excluded.contains(name.as_str()));
    }
    names
}

/// All git repo paths used by the quality gate.
pub fn resolve_git_roots(workspace: &Path, config: &ShipConfig) -> Result<Vec<PathBuf>, String> {
    if !config.ship.git_roots.is_empty() {
        return resolve_paths(workspace, &config.ship.git_roots);
    }

    if let Some(single) = config
        .ship
        .git_root
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return resolve_paths(workspace, &[single.to_string()]);
    }

    if workspace.join(".git").exists() {
        return Ok(vec![workspace.to_path_buf()]);
    }

    let discovered = discover_git_repos(workspace);
    if discovered.is_empty() {
        return Err(format!(
            "{} is not a git repository and contains no child folders with .git. \
             Clone repos into this workspace or set ship.git_roots in .ax/ship.toml.",
            workspace.display()
        ));
    }

    resolve_paths(workspace, &discovered)
}

/// Backward-compatible single-repo resolver (first of `resolve_git_roots`).
pub fn resolve_git_root(workspace: &Path, config: &ShipConfig) -> Result<PathBuf, String> {
    resolve_git_roots(workspace, config)?
        .into_iter()
        .next()
        .ok_or_else(|| "no git repositories configured".into())
}

pub fn resolve_git_root_from(
    workspace: &Path,
    configured: Option<&str>,
) -> Result<PathBuf, String> {
    if let Some(single) = configured.map(str::trim).filter(|s| !s.is_empty()) {
        return resolve_paths(workspace, &[single.to_string()])?
            .into_iter()
            .next()
            .ok_or_else(|| "no git repositories configured".into());
    }
    let mut config = ax_remote::load_ship_config(workspace);
    sync_discovered_git_roots(workspace, &mut config);
    resolve_git_root(workspace, &config)
}

fn resolve_paths(workspace: &Path, rel_paths: &[String]) -> Result<Vec<PathBuf>, String> {
    let mut roots = Vec::with_capacity(rel_paths.len());
    for rel in rel_paths {
        let path = workspace.join(rel);
        if path.join(".git").exists() {
            roots.push(path);
        } else {
            return Err(format!(
                "ship.git_roots entry '{rel}' is not a git repository ({})",
                path.display()
            ));
        }
    }
    Ok(roots)
}

#[derive(Debug, Clone)]
pub struct MultiRepoDiff {
    pub context: Option<GitContext>,
    pub files: Vec<ChangedFile>,
    pub hunks: Vec<ChangedHunk>,
    pub repos_scanned: usize,
    pub repos_with_changes: usize,
}

/// Resolve the git diff base branch for a single repository.
pub fn resolve_repo_base_branch(
    repo_path: &Path,
    default_base: &str,
    overrides: &BTreeMap<String, String>,
) -> String {
    let repo_name = repo_path.file_name().and_then(|n| n.to_str()).unwrap_or("");

    if let Some(branch) = overrides.get(repo_name).filter(|b| !b.trim().is_empty()) {
        return branch.trim().to_string();
    }

    if let Some(branch) = detect_integration_branch(repo_path) {
        if git_ref_exists(repo_path, &branch) {
            return branch;
        }
    }

    let head = ax_git::current_branch(repo_path).ok().flatten();
    if head
        .as_deref()
        .is_some_and(|h| h != "main" && h != "master")
        && git_ref_exists(repo_path, "develop")
    {
        return "develop".into();
    }

    if git_ref_exists(repo_path, default_base) {
        return default_base.to_string();
    }

    for candidate in ["develop", "main", "master"] {
        if git_ref_exists(repo_path, candidate) {
            return candidate.into();
        }
    }

    default_base.to_string()
}

fn git_ref_exists(repo_path: &Path, branch: &str) -> bool {
    std::process::Command::new("git")
        .current_dir(repo_path)
        .args(["rev-parse", "--verify", &format!("{branch}^{{commit}}")])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Integration branch from `origin/HEAD` (e.g. `develop`, `main`).
fn detect_integration_branch(repo_path: &Path) -> Option<String> {
    let output = std::process::Command::new("git")
        .current_dir(repo_path)
        .args(["symbolic-ref", "--short", "refs/remotes/origin/HEAD"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let symref = String::from_utf8_lossy(&output.stdout).trim().to_string();
    symref.strip_prefix("origin/").map(str::to_string)
}

/// What a path inside the repository `root` starts with once it is written
/// relative to `workspace`, the way the index stores it: nothing for the
/// workspace's own repository, the folder's path below the workspace for a
/// repository inside it (`api/`, `services/api/`), and `{repo_name}/` for a
/// repository elsewhere.
fn workspace_prefix(workspace: &Path, root: &Path, repo_name: &str) -> String {
    if is_same_dir(workspace, root) {
        return String::new();
    }
    match path_below(workspace, root) {
        Some(below) => format!("{below}/"),
        None => format!("{repo_name}/"),
    }
}

/// `dir` as it is written from `base`, with forward slashes, when it lies
/// below `base`. Both are followed through links and `..` when they exist.
fn path_below(base: &Path, dir: &Path) -> Option<String> {
    let followed = base
        .canonicalize()
        .ok()
        .zip(dir.canonicalize().ok())
        .and_then(|(base, dir)| dir.strip_prefix(&base).ok().map(Path::to_path_buf));
    let relative = match followed {
        Some(relative) => relative,
        None => dir.strip_prefix(base).ok()?.to_path_buf(),
    };
    let parts: Vec<&str> = relative
        .components()
        .map(|part| match part {
            std::path::Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect::<Option<_>>()?;
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Whether two paths name one directory, also when one of them is written
/// through a link or with `..` (a `git_roots` entry may be).
fn is_same_dir(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// Run `git diff` against each repo's resolved base branch and merge the
/// changed paths, each relative to `workspace`: `{file}` for the workspace's
/// own repository, `{folder}/{file}` for a repository in a folder of it,
/// however deep that folder lies.
pub fn diff_all_repos(
    workspace: &Path,
    git_roots: &[PathBuf],
    default_base: &str,
    per_repo: &BTreeMap<String, String>,
) -> Result<MultiRepoDiff, String> {
    let mut all_files = Vec::new();
    let mut all_hunks = Vec::new();
    let mut primary_context = None;
    let mut repos_with_changes = 0;
    let mut errors = Vec::new();

    for root in git_roots {
        let prefix = root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("repo")
            .to_string();
        let in_workspace = workspace_prefix(workspace, root, &prefix);
        let base = resolve_repo_base_branch(root, default_base, per_repo);
        // A repository without `main` (or any other base) or without a first
        // commit has nothing to diff against: the gate skips it instead of
        // failing (a failing post-checkout hook fails `git checkout`).
        if !git_ref_exists(root, "HEAD") {
            errors.push(format!(
                "{prefix}: base ref '{base}' not found (no commits yet)"
            ));
            continue;
        }
        if !git_ref_exists(root, &base) {
            errors.push(format!("{prefix}: base ref '{base}' not found"));
            continue;
        }

        match diff_vs_base(root, &base) {
            Ok(diff) => {
                if primary_context.is_none() {
                    primary_context = Some(diff.context);
                }
                if !diff.files.is_empty() {
                    repos_with_changes += 1;
                }
                for mut file in diff.files {
                    file.path = format!("{in_workspace}{}", file.path);
                    all_files.push(file);
                }
                for mut hunk in diff.hunks {
                    hunk.path = format!("{in_workspace}{}", hunk.path);
                    all_hunks.push(hunk);
                }
            }
            Err(GitError::RefNotFound(_)) => {
                errors.push(format!("{prefix}: base ref '{base}' not found"));
            }
            Err(e) => errors.push(format!("{prefix}: {e}")),
        }
    }

    if git_roots.is_empty() {
        return Err("no git repositories to diff".into());
    }

    if all_files.is_empty() && !errors.is_empty() && errors.len() == git_roots.len() {
        return Err(errors.join("; "));
    }

    Ok(MultiRepoDiff {
        context: primary_context,
        files: all_files,
        hunks: all_hunks,
        repos_scanned: git_roots.len(),
        repos_with_changes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_workspace() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    fn git(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .expect("git runs");
        assert!(out.status.success(), "git {args:?}: {out:?}");
    }

    #[test]
    fn diff_without_any_base_branch_reports_a_missing_base_ref() {
        let dir = temp_workspace();
        let repo = dir.path();
        git(repo, &["init", "-q", "-b", "trunk"]);
        git(repo, &["config", "user.email", "t@example.com"]);
        git(repo, &["config", "user.name", "t"]);
        git(repo, &["config", "commit.gpgsign", "false"]);
        let err = diff_all_repos(repo, &[repo.to_path_buf()], "main", &BTreeMap::new())
            .expect_err("no commits yet");
        assert!(err.contains("base ref"), "{err}");

        fs::write(repo.join("a.txt"), "a").unwrap();
        git(repo, &["add", "a.txt"]);
        git(repo, &["commit", "-q", "-m", "init"]);
        let err = diff_all_repos(repo, &[repo.to_path_buf()], "main", &BTreeMap::new())
            .expect_err("no main, master or develop");
        // The ship pipeline skips the gate on exactly this text.
        assert!(err.contains("base ref 'main' not found"), "{err}");
    }

    /// A repository with `main` and a branch `change` that edits `src/a.rs`.
    fn repo_with_a_change(repo: &Path) {
        fs::create_dir_all(repo.join("src")).unwrap();
        git(repo, &["init", "-q", "-b", "main"]);
        git(repo, &["config", "user.email", "t@example.com"]);
        git(repo, &["config", "user.name", "t"]);
        git(repo, &["config", "commit.gpgsign", "false"]);
        fs::write(repo.join("src/a.rs"), "pub fn a() -> u8 {\n    1\n}\n").unwrap();
        git(repo, &["add", "."]);
        git(repo, &["commit", "-q", "-m", "init"]);
        git(repo, &["checkout", "-q", "-b", "change"]);
        fs::write(repo.join("src/a.rs"), "pub fn a() -> u8 {\n    2\n}\n").unwrap();
        git(repo, &["commit", "-q", "-am", "change a"]);
    }

    fn changed_paths(diff: &MultiRepoDiff) -> (Vec<&str>, Vec<&str>) {
        (
            diff.files.iter().map(|f| f.path.as_str()).collect(),
            diff.hunks.iter().map(|h| h.path.as_str()).collect(),
        )
    }

    /// The index stores `src/a.rs`. A path with the repository's folder name
    /// in front matches no node, so the gate would select no tests.
    #[test]
    fn the_workspace_repository_reports_paths_as_the_index_stores_them() {
        let dir = temp_workspace();
        let ws = dir.path();
        repo_with_a_change(ws);
        let roots = resolve_git_roots(ws, &ShipConfig::default()).unwrap();
        let diff = diff_all_repos(ws, &roots, "main", &BTreeMap::new()).unwrap();
        let (files, hunks) = changed_paths(&diff);
        assert_eq!(files, ["src/a.rs"]);
        assert_eq!(hunks, ["src/a.rs"]);
    }

    #[test]
    fn a_workspace_configured_as_its_own_git_root_reports_the_same_paths() {
        let dir = temp_workspace();
        let ws = dir.path();
        repo_with_a_change(ws);
        let config = ShipConfig {
            ship: ax_remote::ShipSection {
                git_root: Some(".".into()),
                ..Default::default()
            },
            ..Default::default()
        };
        let roots = resolve_git_roots(ws, &config).unwrap();
        let diff = diff_all_repos(ws, &roots, "main", &BTreeMap::new()).unwrap();
        let (files, hunks) = changed_paths(&diff);
        assert_eq!(files, ["src/a.rs"]);
        assert_eq!(hunks, ["src/a.rs"]);
    }

    #[test]
    fn a_git_root_written_with_dots_is_still_the_workspace_itself() {
        let tmp = tempfile::tempdir().unwrap();
        let workspace = tmp.path().join("shop");
        std::fs::create_dir_all(&workspace).unwrap();
        repo_with_a_change(&workspace);
        let config = ShipConfig {
            ship: ax_remote::ShipSection {
                git_roots: vec!["../shop".into()],
                ..Default::default()
            },
            ..Default::default()
        };
        let roots = resolve_git_roots(&workspace, &config).unwrap();

        let diff = diff_all_repos(&workspace, &roots, "main", &BTreeMap::new()).unwrap();
        let (files, hunks) = changed_paths(&diff);
        assert_eq!(files, ["src/a.rs"]);
        assert_eq!(hunks, ["src/a.rs"]);
    }

    #[test]
    fn a_repository_in_a_folder_of_the_workspace_keeps_its_folder_name() {
        let dir = temp_workspace();
        let ws = dir.path();
        repo_with_a_change(&ws.join("api"));
        let roots = resolve_git_roots(ws, &ShipConfig::default()).unwrap();
        let diff = diff_all_repos(ws, &roots, "main", &BTreeMap::new()).unwrap();
        let (files, hunks) = changed_paths(&diff);
        assert_eq!(files, ["api/src/a.rs"]);
        assert_eq!(hunks, ["api/src/a.rs"]);
    }

    #[test]
    fn a_repository_two_folders_deep_keeps_its_whole_path() {
        let dir = temp_workspace();
        let ws = dir.path();
        repo_with_a_change(&ws.join("services/api"));
        let config = ShipConfig {
            ship: ax_remote::ShipSection {
                git_roots: vec!["services/api".into()],
                ..Default::default()
            },
            ..Default::default()
        };
        let roots = resolve_git_roots(ws, &config).unwrap();
        let diff = diff_all_repos(ws, &roots, "main", &BTreeMap::new()).unwrap();
        let (files, hunks) = changed_paths(&diff);
        assert_eq!(files, ["services/api/src/a.rs"]);
        assert_eq!(hunks, ["services/api/src/a.rs"]);
    }

    #[test]
    fn a_repository_outside_the_workspace_keeps_its_folder_name() {
        let dir = temp_workspace();
        let ws = dir.path().join("workspace");
        fs::create_dir_all(&ws).unwrap();
        repo_with_a_change(&dir.path().join("elsewhere"));
        let config = ShipConfig {
            ship: ax_remote::ShipSection {
                git_roots: vec!["../elsewhere".into()],
                ..Default::default()
            },
            ..Default::default()
        };
        let roots = resolve_git_roots(&ws, &config).unwrap();
        let diff = diff_all_repos(&ws, &roots, "main", &BTreeMap::new()).unwrap();
        let (files, _) = changed_paths(&diff);
        assert_eq!(files, ["elsewhere/src/a.rs"]);
    }

    #[test]
    fn resolve_sonar_repo_names_skips_missing_git_roots() {
        let dir = temp_workspace();
        let ws = dir.path();
        fs::create_dir_all(ws.join("alpha")).unwrap();
        fs::create_dir_all(ws.join("alpha/.git")).unwrap();
        fs::create_dir_all(ws.join("ghost")).unwrap();

        let config = ShipConfig {
            ship: ax_remote::ShipSection {
                git_roots: vec!["alpha".into(), "ghost".into(), "missing".into()],
                ..Default::default()
            },
            ..Default::default()
        };

        let names = resolve_sonar_repo_names(ws, &config);
        assert_eq!(names, vec!["alpha"]);
    }

    #[test]
    fn discovers_immediate_child_git_repos() {
        let dir = temp_workspace();
        let ws = dir.path();
        fs::create_dir_all(ws.join("alpha")).unwrap();
        fs::create_dir_all(ws.join("beta")).unwrap();
        fs::create_dir_all(ws.join("alpha/.git")).unwrap();
        fs::create_dir_all(ws.join("beta/.git")).unwrap();
        fs::create_dir_all(ws.join("no-git")).unwrap();

        let repos = discover_git_repos(ws);
        assert_eq!(repos, vec!["alpha", "beta"]);
    }

    fn nested_workspace() -> tempfile::TempDir {
        let dir = temp_workspace();
        let ws = dir.path();
        fs::create_dir_all(ws.join("services/api/.git")).unwrap();
        fs::create_dir_all(ws.join("services/web/.git")).unwrap();
        fs::create_dir_all(ws.join("tools/.git")).unwrap();
        dir
    }

    #[test]
    fn sync_keeps_configured_nested_git_roots() {
        let dir = nested_workspace();
        let ws = dir.path();
        let mut config = ShipConfig {
            ship: ax_remote::ShipSection {
                git_roots: vec!["services/api".into(), "services/web".into()],
                ..Default::default()
            },
            ..Default::default()
        };

        sync_discovered_git_roots(ws, &mut config);
        assert_eq!(
            config.ship.git_roots,
            vec!["services/api", "services/web", "tools"]
        );
        let saved = ax_remote::load_ship_config(ws);
        assert_eq!(saved.ship.git_roots, config.ship.git_roots);
        let roots = resolve_git_roots(ws, &config).unwrap();
        assert!(roots.contains(&ws.join("services/api")));
    }

    #[test]
    fn sync_drops_only_configured_roots_that_are_gone() {
        let dir = nested_workspace();
        let ws = dir.path();
        let mut config = ShipConfig {
            ship: ax_remote::ShipSection {
                git_roots: vec!["services/api".into(), "removed".into()],
                ..Default::default()
            },
            ..Default::default()
        };

        sync_discovered_git_roots(ws, &mut config);
        assert_eq!(config.ship.git_roots, vec!["services/api", "tools"]);
    }

    #[test]
    fn sync_leaves_a_single_git_root_alone() {
        let dir = nested_workspace();
        let ws = dir.path();
        let mut config = ShipConfig {
            ship: ax_remote::ShipSection {
                git_root: Some("services/api".into()),
                ..Default::default()
            },
            ..Default::default()
        };

        sync_discovered_git_roots(ws, &mut config);
        assert!(
            config.ship.git_roots.is_empty(),
            "{:?}",
            config.ship.git_roots
        );
        assert!(!ws.join(".ax/ship.toml").exists());
        let roots = resolve_git_roots(ws, &config).unwrap();
        assert_eq!(roots, vec![ws.join("services/api")]);
    }

    #[test]
    fn sonar_names_keep_configured_nested_roots() {
        let dir = nested_workspace();
        let ws = dir.path();
        let config = ShipConfig {
            ship: ax_remote::ShipSection {
                git_roots: vec!["services/api".into()],
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(
            resolve_sonar_repo_names(ws, &config),
            vec!["services/api", "tools"]
        );
    }
}

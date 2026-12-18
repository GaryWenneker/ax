//! Git hook installer for ax sync, ship evaluate, memory capture, and policy pack sync.

use std::fs;
use std::path::{Path, PathBuf};

use ax_utils::errors::{AxError, FileError};

const SYNC_REST: &str = "sync --quiet";
const SHIP_REST: &str = "ship --evaluate --quiet";
/// Written by ax before v5.0.3; replaced in place so the gate never runs twice.
const LEGACY_SHIP_REST: &str = "ship --evaluate";
const CAPTURE_COMMIT_REST: &str = "capture-git --limit 1 --quiet";
const CAPTURE_MERGE_REST: &str = "capture-git --limit 20 --quiet";
const MEMORY_EXPORT_REST: &str = "memory export --quiet";
const MEMORY_IMPORT_REST: &str = "memory import --quiet";
const POLICY_PACK_EXPORT_REST: &str = "policy pack export --quiet";
const POLICY_PACK_IMPORT_REST: &str = "policy pack import --quiet";
const SHEBANG: &str = "#!/bin/sh";
/// Flag every hook line passes to ax: the command returns at once while a
/// rebase, cherry-pick, revert, merge or bisect is in progress, and never
/// exits non-zero (Git makes a failing post-checkout fail the checkout).
pub const GIT_HOOK_FLAG: &str = "--git-hook";
/// Appended to every ax hook line. `|| true` keeps the hook at exit 0 even
/// when ax is missing or crashes.
const HOOK_SUFFIX: &str = " --git-hook || true";
const EXE_NAME: &str = if cfg!(windows) { "ax.exe" } else { "ax" };
const MISSING_BIN: &str = "ax binary not found; run ax install or repair hooks from a working ax";
const MANAGED_RESTS: [&str; 9] = [
    SYNC_REST,
    SHIP_REST,
    LEGACY_SHIP_REST,
    CAPTURE_COMMIT_REST,
    CAPTURE_MERGE_REST,
    MEMORY_EXPORT_REST,
    MEMORY_IMPORT_REST,
    POLICY_PACK_EXPORT_REST,
    POLICY_PACK_IMPORT_REST,
];

/// Back-compat names for tests and docs that refer to bare PATH lines.
#[allow(dead_code)]
const SYNC_LINE: &str = "ax sync --quiet";
#[allow(dead_code)]
const SHIP_LINE: &str = "ax ship --evaluate --quiet";
#[allow(dead_code)]
const LEGACY_SHIP_LINE: &str = "ax ship --evaluate";
#[allow(dead_code)]
const CAPTURE_COMMIT_LINE: &str = "ax capture-git --limit 1 --quiet";
#[allow(dead_code)]
const CAPTURE_MERGE_LINE: &str = "ax capture-git --limit 20 --quiet";
#[allow(dead_code)]
const MEMORY_EXPORT_LINE: &str = "ax memory export --quiet";
#[allow(dead_code)]
const MEMORY_IMPORT_LINE: &str = "ax memory import --quiet";
#[allow(dead_code)]
const POLICY_PACK_EXPORT_LINE: &str = "ax policy pack export --quiet";
#[allow(dead_code)]
const POLICY_PACK_IMPORT_LINE: &str = "ax policy pack import --quiet";

fn resolve_ax_binary() -> Result<PathBuf, AxError> {
    if let Ok(exe) = std::env::current_exe() {
        if exe.is_file() {
            return Ok(exe);
        }
    }
    if let Some(path_env) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_env).filter(|d| d.is_absolute()) {
            let candidate = dir.join(EXE_NAME);
            if is_executable(&candidate) {
                return Ok(candidate);
            }
        }
    }
    Err(AxError::Other(MISSING_BIN.into()))
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

fn shell_bin(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let normalized = if cfg!(windows) {
        let stripped = if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
            format!("//{unc}")
        } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
            rest.to_string()
        } else {
            raw.into_owned()
        };
        stripped.replace('\\', "/")
    } else {
        raw.into_owned()
    };
    // Single quotes keep every byte literal in /bin/sh, so `$`, backticks,
    // `;` or `(` in the install path can neither break nor run anything.
    format!("'{}'", normalized.replace('\'', r"'\''"))
}

fn format_ax_line(bin: &str, rest: &str) -> String {
    format!("{bin} {rest}{HOOK_SUFFIX}")
}

fn hook_lines(name: &str, memory_sync: bool, policy_sync: bool, bin: &str) -> Vec<String> {
    let line = |rest: &str| format_ax_line(bin, rest);
    let mut lines: Vec<String> = match name {
        "post-commit" => vec![line(SYNC_REST), line(SHIP_REST), line(CAPTURE_COMMIT_REST)],
        "post-merge" => vec![line(SYNC_REST), line(SHIP_REST), line(CAPTURE_MERGE_REST)],
        // No quality gate on checkout: Git waits for this hook on every
        // branch switch and every rebase step, and its exit status becomes
        // the checkout's.
        "post-checkout" => vec![line(SYNC_REST)],
        _ => vec![line(SYNC_REST), line(SHIP_REST)],
    };
    if memory_sync {
        match name {
            "post-commit" => lines.push(line(MEMORY_EXPORT_REST)),
            "post-merge" => lines.push(line(MEMORY_IMPORT_REST)),
            _ => {}
        }
    }
    if policy_sync {
        match name {
            "post-commit" => lines.push(line(POLICY_PACK_EXPORT_REST)),
            "post-merge" => lines.push(line(POLICY_PACK_IMPORT_REST)),
            _ => {}
        }
    }
    lines
}

fn merge_hook_content(existing: &str, required: &[&str]) -> String {
    let mut lines: Vec<String> = existing.lines().map(String::from).collect();
    for line in required {
        if !existing.contains(line) {
            lines.push(line.to_string());
        }
    }
    lines.join("\n") + "\n"
}

/// Git skips a hook without a shebang or execute bit on macOS/Linux; Git for Windows runs it through `sh` regardless.
fn with_shebang(content: &str) -> String {
    if content.starts_with("#!") {
        content.to_string()
    } else {
        format!("{SHEBANG}\n{content}")
    }
}

/// `line` runs ax with `rest`, in the current form (`... --git-hook || true`)
/// or the form ax wrote before it (`<bin> <rest>`).
fn line_is_ax_invoke(line: &str, rest: &str) -> bool {
    let line = line.strip_suffix(HOOK_SUFFIX).unwrap_or(line);
    if line == format!("ax {rest}") {
        return true;
    }
    let suffix = format!(" {rest}");
    if !line.ends_with(&suffix) {
        return false;
    }
    is_binary_word(line[..line.len() - suffix.len()].trim_end())
}

/// One shell word that runs the ax binary: `ax`, or a path or whole
/// single- or double-quoted path (as `shell_bin` writes it) whose last
/// component is an ax program (`ax`, `ax-*` or `ax_*`, with an optional
/// `.exe`; a test binary such as `ax_sync-<hash>` counts too). `echo x`,
/// `pnpm lint &&` or `/usr/local/bin/mytool` are not, so user lines that end
/// in the same words stay.
fn is_binary_word(prefix: &str) -> bool {
    let quoted_by = |q: char| {
        prefix.len() >= 2
            && prefix.starts_with(q)
            && prefix.ends_with(q)
            && (q == '\'' || !prefix[1..prefix.len() - 1].contains(q))
    };
    if quoted_by('\'') || quoted_by('"') {
        return names_ax(&prefix[1..prefix.len() - 1]);
    }
    if prefix.contains(char::is_whitespace) {
        return false;
    }
    let is_path = prefix.contains(['/', '\\']);
    prefix == "ax" || prefix == "ax.exe" || (is_path && names_ax(prefix))
}

/// A path (or bare name) whose last component is an ax program.
fn names_ax(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let name = name.strip_suffix(".exe").unwrap_or(name);
    name == "ax" || name.starts_with("ax-") || name.starts_with("ax_")
}

fn rewrite_ax_binary_paths(content: &str, bin: &str) -> String {
    let out: Vec<String> = content
        .lines()
        .map(|l| {
            let trimmed = l.trim();
            for rest in MANAGED_RESTS {
                if line_is_ax_invoke(trimmed, rest) {
                    let expected = format_ax_line(bin, rest);
                    if trimmed != expected {
                        return expected;
                    }
                }
            }
            l.to_string()
        })
        .collect();
    let mut joined = out.join("\n");
    if content.ends_with('\n') {
        joined.push('\n');
    }
    joined
}

fn upgrade_legacy_lines(content: &str, bin: &str) -> String {
    let replacement = format_ax_line(bin, SHIP_REST);
    if !content
        .lines()
        .any(|l| line_is_ax_invoke(l.trim(), LEGACY_SHIP_REST))
    {
        return content.to_string();
    }
    let mut out: String = content
        .lines()
        .map(|l| {
            if line_is_ax_invoke(l.trim(), LEGACY_SHIP_REST) {
                replacement.clone()
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    if content.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// post-checkout no longer runs the quality gate: drop the ship lines ax
/// wrote there before. Other hooks keep them.
fn drop_checkout_gate(name: &str, content: &str) -> String {
    if name != "post-checkout" {
        return content.to_string();
    }
    let is_gate = |l: &str| {
        let t = l.trim();
        line_is_ax_invoke(t, SHIP_REST) || line_is_ax_invoke(t, LEGACY_SHIP_REST)
    };
    if !content.lines().any(is_gate) {
        return content.to_string();
    }
    let mut out = content
        .lines()
        .filter(|l| !is_gate(l))
        .collect::<Vec<_>>()
        .join("\n");
    if content.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// The Git operation in progress in the checkout at `root` (`rebase`,
/// `cherry-pick`, `revert`, `merge` or `bisect`), from the state files Git
/// keeps in the worktree's git dir and from `GIT_REFLOG_ACTION`, which Git
/// sets for the hooks it runs during a rebase. `None` when there is none or
/// `root` is not a checkout.
pub fn git_operation_in_progress(root: &Path) -> Option<&'static str> {
    let reflog = std::env::var("GIT_REFLOG_ACTION").ok();
    operation_in_progress(root, reflog.as_deref())
}

fn operation_in_progress(root: &Path, reflog_action: Option<&str>) -> Option<&'static str> {
    if let Some(action) = reflog_action.map(str::trim) {
        for op in ["rebase", "cherry-pick", "revert", "bisect"] {
            if action.starts_with(op) {
                return Some(op);
            }
        }
    }
    let git_dir = absolute_from(root, &git_stdout(root, &["rev-parse", "--git-dir"])?);
    let states: [(&str, &'static str); 8] = [
        ("rebase-merge", "rebase"),
        ("rebase-apply", "rebase"),
        ("CHERRY_PICK_HEAD", "cherry-pick"),
        ("REVERT_HEAD", "revert"),
        ("sequencer", "cherry-pick"),
        ("MERGE_HEAD", "merge"),
        ("BISECT_LOG", "bisect"),
        ("BISECT_START", "bisect"),
    ];
    states
        .iter()
        .find(|(file, _)| git_dir.join(file).exists())
        .map(|(_, op)| *op)
}

fn file_error(e: std::io::Error, path: &Path) -> AxError {
    AxError::File(FileError::with_path(
        e.to_string(),
        path.display().to_string(),
    ))
}

#[cfg(unix)]
fn ensure_executable(path: &Path) -> Result<(), AxError> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = fs::metadata(path)
        .map_err(|e| file_error(e, path))?
        .permissions();
    let mode = perms.mode();
    if mode & 0o755 != 0o755 {
        perms.set_mode(mode | 0o755);
        fs::set_permissions(path, perms).map_err(|e| file_error(e, path))?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn ensure_executable(_path: &Path) -> Result<(), AxError> {
    Ok(())
}

fn write_hook(path: &Path, existing: Option<&str>, content: &str) -> Result<(), AxError> {
    if existing != Some(content) {
        fs::write(path, content).map_err(|e| file_error(e, path))?;
    }
    ensure_executable(path)
}

/// Where `ax install` put its hooks, or why it did not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookInstall {
    /// The hooks were written (or were already current) in this directory.
    Installed(PathBuf),
    /// The project root is not the top of a Git checkout.
    NotARepo,
    /// `core.hooksPath` points Git at this directory, which another tool
    /// (husky, lefthook, ...) manages, so ax wrote nothing.
    ManagedElsewhere(PathBuf),
}

/// Run git in `root` and return its trimmed stdout when it succeeds.
fn git_stdout(root: &Path, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

fn absolute_from(root: &Path, path: &str) -> PathBuf {
    let p = PathBuf::from(path);
    if p.is_absolute() {
        p
    } else {
        root.join(p)
    }
}

/// The `hooks` folder in the common Git dir of the checkout at
/// `project_root`. In a linked worktree or submodule `.git` is a file, and
/// Git reads hooks from the common dir, not from `.git/hooks`.
fn default_hooks_dir(project_root: &Path) -> Option<PathBuf> {
    let dot_git = project_root.join(".git");
    if !dot_git.exists() {
        return None;
    }
    if let Some(common) = git_stdout(project_root, &["rev-parse", "--git-common-dir"]) {
        return Some(absolute_from(project_root, &common).join("hooks"));
    }
    // No usable git binary: read the layout by hand.
    if dot_git.is_dir() {
        return Some(dot_git.join("hooks"));
    }
    let text = fs::read_to_string(&dot_git).ok()?;
    let git_dir = absolute_from(project_root, text.trim().strip_prefix("gitdir:")?.trim());
    let common = match fs::read_to_string(git_dir.join("commondir")) {
        Ok(c) => absolute_from(&git_dir, c.trim()),
        Err(_) => git_dir,
    };
    Some(common.join("hooks"))
}

/// `core.hooksPath`, when the checkout (or the user's Git config) sets it
/// to a folder other than `default_hooks`. `--path` makes Git expand a
/// leading `~` the way it does when it runs hooks. A value that names the
/// default hooks folder (some templates set `.git/hooks` explicitly) is not
/// another tool's folder, so it returns `None`.
fn custom_hooks_path(project_root: &Path, default_hooks: &Path) -> Option<PathBuf> {
    git_stdout(project_root, &["rev-parse", "--git-dir"])?;
    let path = git_stdout(
        project_root,
        &["config", "--path", "--get", "core.hooksPath"],
    )?;
    let custom = absolute_from(project_root, &path);
    let canonical = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    (canonical(&custom) != canonical(default_hooks)).then_some(custom)
}

/// The hook's text. A file that exists but cannot be read as UTF-8 text is
/// an error: rewriting it would destroy the user's script.
fn read_existing_hook(path: &Path) -> Result<Option<String>, AxError> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(AxError::File(FileError::with_path(
            format!("cannot read this hook as UTF-8 text ({e}); left it unchanged"),
            path.display().to_string(),
        ))),
    }
}

/// Run `apply` for every hook and keep going past a failing one; the first
/// error is returned once all hooks were tried.
fn for_each_hook(
    hooks_dir: &Path,
    mut apply: impl FnMut(&Path) -> Result<(), AxError>,
) -> Result<(), AxError> {
    let mut first_error = None;
    for name in ["post-commit", "post-merge", "post-checkout"] {
        if let Err(e) = apply(&hooks_dir.join(name)) {
            first_error.get_or_insert(e);
        }
    }
    first_error.map_or(Ok(()), Err)
}

pub fn install_git_sync_hooks(project_root: &Path) -> Result<HookInstall, AxError> {
    let Some(hooks_dir) = default_hooks_dir(project_root) else {
        return Ok(HookInstall::NotARepo);
    };
    if let Some(custom) = custom_hooks_path(project_root, &hooks_dir) {
        return Ok(HookInstall::ManagedElsewhere(custom));
    }
    fs::create_dir_all(&hooks_dir).map_err(|e| file_error(e, &hooks_dir))?;
    let bin = shell_bin(&resolve_ax_binary()?);
    let memory_sync = root_bool_flag(project_root, "memorySync");
    let policy_sync = root_bool_flag(project_root, "policySync");
    for_each_hook(&hooks_dir, |hook_path| {
        let name = hook_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let required = hook_lines(name, memory_sync, policy_sync, &bin);
        let required_refs: Vec<&str> = required.iter().map(String::as_str).collect();
        let existing = read_existing_hook(hook_path)?;
        let upgraded = existing
            .as_deref()
            .map(|e| upgrade_legacy_lines(e, &bin))
            .map(|e| rewrite_ax_binary_paths(&e, &bin))
            .map(|e| drop_checkout_gate(name, &e));
        let content = match upgraded.as_deref() {
            Some(e) if required_refs.iter().all(|line| e.contains(line)) => with_shebang(e),
            Some(e) => with_shebang(&merge_hook_content(e, &required_refs)),
            None => with_shebang(&(required.join("\n") + "\n")),
        };
        write_hook(hook_path, existing.as_deref(), &content)
    })?;
    Ok(HookInstall::Installed(hooks_dir))
}

/// Give hooks that ax wrote a shebang and execute bit. Hooks without an ax line are left alone.
pub fn repair_git_hooks(project_root: &Path) -> Result<(), AxError> {
    let Some(hooks_dir) = default_hooks_dir(project_root) else {
        return Ok(());
    };
    if !hooks_dir.is_dir() {
        return Ok(());
    }
    let bin = shell_bin(&resolve_ax_binary()?);
    for_each_hook(&hooks_dir, |hook_path| {
        let Some(existing) = read_existing_hook(hook_path)? else {
            return Ok(());
        };
        if !existing.lines().any(is_ax_line) {
            return Ok(());
        }
        let name = hook_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let body = rewrite_ax_binary_paths(&upgrade_legacy_lines(&existing, &bin), &bin);
        let content = with_shebang(&drop_checkout_gate(name, &body));
        write_hook(hook_path, Some(&existing), &content)
    })
}

/// A line ax manages: an ax binary (bare, by path or quoted) followed by
/// exactly one of the managed argument lists. A user's own variant such as
/// `ax ship --evaluate --open`, or text that merely mentions `ax sync`, is
/// not one.
fn is_ax_line(line: &str) -> bool {
    let trimmed = line.trim();
    MANAGED_RESTS
        .iter()
        .any(|rest| line_is_ax_invoke(trimmed, rest))
}

fn root_bool_flag(project_root: &Path, key: &str) -> bool {
    for name in ["ax.json", ".ax.json"] {
        let path = project_root.join(name);
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) {
            if v.get(key).and_then(|x| x.as_bool()) == Some(true) {
                return true;
            }
        }
    }
    false
}

/// What `remove_git_sync_hooks` did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookRemoval {
    /// The ax lines are gone from the hooks (or there was nothing to remove).
    Removed,
    /// The hooks folder is shared with another checkout of the same
    /// repository that still has `.ax/` (the path here), so the ax lines stay.
    KeptShared(PathBuf),
}

/// Another checkout (`git worktree list`) of the repository at
/// `project_root` that still has `.ax/`. All worktrees share one hooks
/// folder, so removing the ax lines would stop sync there too.
fn other_initialized_worktree(project_root: &Path) -> Option<PathBuf> {
    let list = git_stdout(project_root, &["worktree", "list", "--porcelain"])?;
    let me = fs::canonicalize(project_root).ok()?;
    list.lines()
        .filter_map(|l| l.strip_prefix("worktree "))
        .map(PathBuf::from)
        .filter(|p| fs::canonicalize(p).map_or(true, |c| c != me))
        .find(|p| p.join(".ax").is_dir())
}

/// Remove the ax lines from the git hooks. When another worktree of the
/// same repository still has `.ax/`, the shared hooks are left as they are.
pub fn remove_git_sync_hooks(project_root: &Path) -> Result<HookRemoval, AxError> {
    let Some(hooks_dir) = default_hooks_dir(project_root) else {
        return Ok(HookRemoval::Removed);
    };
    if let Some(other) = other_initialized_worktree(project_root) {
        return Ok(HookRemoval::KeptShared(other));
    }
    for_each_hook(&hooks_dir, |hook_path| {
        let Some(content) = read_existing_hook(hook_path)? else {
            return Ok(());
        };
        let mut filtered = content
            .lines()
            .filter(|l| !is_ax_line(l))
            .collect::<Vec<_>>()
            .join("\n");
        if content.ends_with('\n') && !filtered.is_empty() {
            filtered.push('\n');
        }
        if filtered == content {
            return Ok(());
        }
        fs::write(hook_path, filtered).map_err(|e| file_error(e, hook_path))
    })?;
    Ok(HookRemoval::Removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hook_bin() -> String {
        shell_bin(&resolve_ax_binary().expect("test binary"))
    }

    fn line(rest: &str) -> String {
        format_ax_line(&hook_bin(), rest)
    }

    #[test]
    fn post_commit_includes_capture_git() {
        let lines = hook_lines("post-commit", false, false, &hook_bin());
        assert!(lines.iter().any(|l| l.contains("capture-git")));
    }

    #[test]
    fn post_checkout_skips_capture_git() {
        let lines = hook_lines("post-checkout", false, false, &hook_bin());
        assert!(!lines.iter().any(|l| l.contains("capture-git")));
    }

    #[test]
    fn memory_sync_adds_export_on_commit() {
        let bin = hook_bin();
        let lines = hook_lines("post-commit", true, false, &bin);
        assert!(lines.contains(&line(MEMORY_EXPORT_REST)));
        let merge = hook_lines("post-merge", true, false, &bin);
        assert!(merge.contains(&line(MEMORY_IMPORT_REST)));
    }

    #[test]
    fn policy_sync_adds_pack_on_commit_and_merge() {
        let bin = hook_bin();
        let lines = hook_lines("post-commit", false, true, &bin);
        assert!(lines.contains(&line(POLICY_PACK_EXPORT_REST)));
        let merge = hook_lines("post-merge", false, true, &bin);
        assert!(merge.contains(&line(POLICY_PACK_IMPORT_REST)));
    }

    #[test]
    fn merge_adds_missing_lines() {
        let bin = hook_bin();
        let lines = hook_lines("post-commit", false, false, &bin);
        let required: Vec<&str> = lines.iter().map(String::as_str).collect();
        let merged = merge_hook_content(&format!("{SYNC_LINE}\n"), &required);
        assert!(merged.contains(&line(SHIP_REST)));
        assert!(merged.contains(&line(CAPTURE_COMMIT_REST)));
    }

    fn repo_with_hooks() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".git").join("hooks")).unwrap();
        dir
    }

    fn hook(dir: &tempfile::TempDir, name: &str) -> std::path::PathBuf {
        dir.path().join(".git").join("hooks").join(name)
    }

    fn write_hook(dir: &tempfile::TempDir, name: &str, content: &str, mode: u32) {
        let path = hook(dir, name);
        fs::write(&path, content).unwrap();
        set_mode(&path, mode);
    }

    #[cfg(unix)]
    fn set_mode(path: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[cfg(not(unix))]
    fn set_mode(_path: &Path, _mode: u32) {}

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    fn assert_executable(path: &Path) {
        #[cfg(unix)]
        assert_eq!(
            mode(path) & 0o755,
            0o755,
            "{} is not executable",
            path.display()
        );
        #[cfg(not(unix))]
        let _ = path;
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    fn post_commit_body() -> String {
        format!(
            "{}\n{}\n{}\n",
            line(SYNC_REST),
            line(SHIP_REST),
            line(CAPTURE_COMMIT_REST)
        )
    }

    #[test]
    fn new_hook_gets_shebang_and_exec_bit() {
        let dir = repo_with_hooks();
        install_git_sync_hooks(dir.path()).unwrap();
        let bin = hook_bin();
        for name in ["post-commit", "post-merge", "post-checkout"] {
            let path = hook(&dir, name);
            let content = read(&path);
            assert!(content.starts_with("#!/bin/sh\n"), "{name}: {content:?}");
            assert!(content.contains(&format_ax_line(&bin, SYNC_REST)));
            assert_executable(&path);
        }
    }

    #[test]
    fn broken_ax_hook_is_repaired_on_install() {
        let dir = repo_with_hooks();
        write_hook(&dir, "post-commit", "ax sync --quiet\n", 0o644);
        install_git_sync_hooks(dir.path()).unwrap();
        let path = hook(&dir, "post-commit");
        let content = read(&path);
        assert_eq!(content, format!("#!/bin/sh\n{}", post_commit_body()));
        assert_executable(&path);
    }

    #[test]
    fn user_shebang_and_lines_are_kept() {
        let dir = repo_with_hooks();
        write_hook(
            &dir,
            "post-commit",
            "#!/usr/bin/env bash\necho custom\n",
            0o644,
        );
        install_git_sync_hooks(dir.path()).unwrap();
        let path = hook(&dir, "post-commit");
        let content = read(&path);
        assert!(
            content.starts_with("#!/usr/bin/env bash\necho custom\n"),
            "{content:?}"
        );
        assert_eq!(content.matches("#!").count(), 1, "{content:?}");
        assert!(content.contains(&line(CAPTURE_COMMIT_REST)));
        assert_executable(&path);
    }

    #[test]
    fn complete_hook_is_left_untouched() {
        let dir = repo_with_hooks();
        let complete = format!("#!/bin/sh\n{}", post_commit_body());
        write_hook(&dir, "post-commit", &complete, 0o755);
        let path = hook(&dir, "post-commit");
        let before = fs::metadata(&path).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        install_git_sync_hooks(dir.path()).unwrap();
        assert_eq!(read(&path), complete);
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before);
        #[cfg(unix)]
        assert_eq!(mode(&path), 0o755);
    }

    #[test]
    fn all_lines_but_no_shebang_is_repaired() {
        let dir = repo_with_hooks();
        write_hook(&dir, "post-commit", &post_commit_body(), 0o644);
        install_git_sync_hooks(dir.path()).unwrap();
        let path = hook(&dir, "post-commit");
        assert_eq!(read(&path), format!("#!/bin/sh\n{}", post_commit_body()));
        assert_executable(&path);
    }

    #[test]
    fn repair_fixes_broken_ax_hook() {
        let dir = repo_with_hooks();
        write_hook(
            &dir,
            "post-merge",
            &format!("{}\n{}\n", line(SYNC_REST), line(SHIP_REST)),
            0o644,
        );
        repair_git_hooks(dir.path()).unwrap();
        let path = hook(&dir, "post-merge");
        assert_eq!(
            read(&path),
            format!("#!/bin/sh\n{}\n{}\n", line(SYNC_REST), line(SHIP_REST))
        );
        assert_executable(&path);
    }

    #[test]
    fn repair_rewrites_stale_absolute_binary() {
        let dir = repo_with_hooks();
        let stale = "/definitely/missing/ax";
        write_hook(
            &dir,
            "post-commit",
            &format!("{stale} sync --quiet\n"),
            0o644,
        );
        repair_git_hooks(dir.path()).unwrap();
        assert_eq!(
            read(&hook(&dir, "post-commit")),
            format!("#!/bin/sh\n{}\n", line(SYNC_REST))
        );
    }

    #[test]
    fn repair_ignores_hooks_without_ax_lines() {
        let dir = repo_with_hooks();
        write_hook(&dir, "post-commit", "echo mine\n", 0o644);
        repair_git_hooks(dir.path()).unwrap();
        let path = hook(&dir, "post-commit");
        assert_eq!(read(&path), "echo mine\n");
        #[cfg(unix)]
        assert_eq!(mode(&path), 0o644);
        assert!(!hook(&dir, "post-merge").exists());
    }

    #[test]
    fn remove_strips_every_ax_line_and_keeps_the_rest() {
        let dir = repo_with_hooks();
        let content = format!(
            "#!/bin/sh\necho mine\n{}\n{}\n{}\n{}\n{}\n",
            line(SYNC_REST),
            line(SHIP_REST),
            line(CAPTURE_COMMIT_REST),
            line(MEMORY_EXPORT_REST),
            line(POLICY_PACK_EXPORT_REST)
        );
        write_hook(&dir, "post-commit", &content, 0o755);
        remove_git_sync_hooks(dir.path()).unwrap();
        assert_eq!(read(&hook(&dir, "post-commit")), "#!/bin/sh\necho mine\n");
    }

    #[test]
    fn new_hooks_run_the_gate_quietly() {
        let dir = repo_with_hooks();
        install_git_sync_hooks(dir.path()).unwrap();
        let quiet = line(SHIP_REST);
        for name in ["post-commit", "post-merge"] {
            let content = read(&hook(&dir, name));
            assert!(content.lines().any(|l| l == quiet), "{name}: {content:?}");
            assert!(
                !content.lines().any(|l| l == line(LEGACY_SHIP_REST)),
                "{name}: {content:?}"
            );
        }
    }

    #[test]
    fn legacy_ship_line_is_replaced_in_place_on_install() {
        let dir = repo_with_hooks();
        write_hook(
            &dir,
            "post-commit",
            &format!("#!/bin/sh\n{SYNC_LINE}\n{LEGACY_SHIP_LINE}\n{CAPTURE_COMMIT_LINE}\n"),
            0o755,
        );
        install_git_sync_hooks(dir.path()).unwrap();
        assert_eq!(
            read(&hook(&dir, "post-commit")),
            format!("#!/bin/sh\n{}", post_commit_body())
        );
    }

    #[test]
    fn repair_replaces_legacy_ship_line() {
        let dir = repo_with_hooks();
        write_hook(
            &dir,
            "post-merge",
            &format!("{SYNC_LINE}\n{LEGACY_SHIP_LINE}\n"),
            0o644,
        );
        repair_git_hooks(dir.path()).unwrap();
        let path = hook(&dir, "post-merge");
        assert_eq!(
            read(&path),
            format!("#!/bin/sh\n{}\n{}\n", line(SYNC_REST), line(SHIP_REST))
        );
        assert_executable(&path);
    }

    #[test]
    fn user_ship_variant_is_left_alone() {
        let dir = repo_with_hooks();
        write_hook(
            &dir,
            "post-checkout",
            "#!/bin/sh\nax ship --evaluate --open\n",
            0o755,
        );
        repair_git_hooks(dir.path()).unwrap();
        assert_eq!(
            read(&hook(&dir, "post-checkout")),
            "#!/bin/sh\nax ship --evaluate --open\n"
        );
    }

    #[test]
    fn user_ship_variant_next_to_legacy_line_is_left_alone() {
        let dir = repo_with_hooks();
        write_hook(
            &dir,
            "post-commit",
            "#!/bin/sh\nax ship --evaluate\nax ship --evaluate --open\n",
            0o755,
        );
        repair_git_hooks(dir.path()).unwrap();
        assert_eq!(
            read(&hook(&dir, "post-commit")),
            format!(
                "#!/bin/sh\n{}\nax ship --evaluate --open\n",
                line(SHIP_REST)
            )
        );
    }

    #[test]
    fn post_checkout_never_runs_the_gate() {
        let dir = repo_with_hooks();
        install_git_sync_hooks(dir.path()).unwrap();
        let content = read(&hook(&dir, "post-checkout"));
        assert_eq!(content, format!("#!/bin/sh\n{}\n", line(SYNC_REST)));
    }

    #[test]
    fn old_post_checkout_gate_is_dropped_on_install_and_repair() {
        let old = format!("#!/bin/sh\necho mine\n{SYNC_LINE}\n{SHIP_LINE}\n{LEGACY_SHIP_LINE}\n");
        let expected = format!("#!/bin/sh\necho mine\n{}\n", line(SYNC_REST));
        let dir = repo_with_hooks();
        write_hook(&dir, "post-checkout", &old, 0o755);
        install_git_sync_hooks(dir.path()).unwrap();
        assert_eq!(read(&hook(&dir, "post-checkout")), expected);

        let dir = repo_with_hooks();
        write_hook(&dir, "post-checkout", &old, 0o755);
        repair_git_hooks(dir.path()).unwrap();
        assert_eq!(read(&hook(&dir, "post-checkout")), expected);
    }

    #[test]
    fn every_hook_line_passes_the_hook_flag_and_cannot_fail() {
        let dir = repo_with_hooks();
        fs::write(
            dir.path().join("ax.json"),
            r#"{"memorySync": true, "policySync": true}"#,
        )
        .unwrap();
        install_git_sync_hooks(dir.path()).unwrap();
        for name in ["post-commit", "post-merge", "post-checkout"] {
            let content = read(&hook(&dir, name));
            for l in content.lines().skip(1) {
                assert!(
                    l.ends_with(" --git-hook || true"),
                    "{name}: {l:?} can fail the git command"
                );
            }
        }
    }

    #[test]
    fn old_lines_are_rewritten_to_the_safe_form() {
        let dir = repo_with_hooks();
        write_hook(
            &dir,
            "post-commit",
            &format!("#!/bin/sh\n{SYNC_LINE}\n{SHIP_LINE}\n{CAPTURE_COMMIT_LINE}\n"),
            0o755,
        );
        install_git_sync_hooks(dir.path()).unwrap();
        assert_eq!(
            read(&hook(&dir, "post-commit")),
            format!("#!/bin/sh\n{}", post_commit_body())
        );
        // Removing still finds both forms.
        remove_git_sync_hooks(dir.path()).unwrap();
        assert_eq!(read(&hook(&dir, "post-commit")), "#!/bin/sh\n");
    }

    #[test]
    fn operation_in_progress_reads_git_state_and_reflog_action() {
        let dir = git_repo();
        let root = dir.path();
        assert_eq!(operation_in_progress(root, None), None);
        assert_eq!(operation_in_progress(root, Some("checkout")), None);
        assert_eq!(
            operation_in_progress(root, Some("rebase (start)")),
            Some("rebase")
        );
        assert_eq!(
            operation_in_progress(root, Some("cherry-pick")),
            Some("cherry-pick")
        );
        for (file, op) in [
            ("rebase-merge", "rebase"),
            ("rebase-apply", "rebase"),
            ("CHERRY_PICK_HEAD", "cherry-pick"),
            ("REVERT_HEAD", "revert"),
            ("MERGE_HEAD", "merge"),
            ("BISECT_LOG", "bisect"),
        ] {
            let path = root.join(".git").join(file);
            if file.starts_with("rebase") {
                fs::create_dir_all(&path).unwrap();
            } else {
                fs::write(&path, "x").unwrap();
            }
            assert_eq!(operation_in_progress(root, None), Some(op), "{file}");
            if path.is_dir() {
                fs::remove_dir_all(&path).unwrap();
            } else {
                fs::remove_file(&path).unwrap();
            }
        }
        let plain = tempfile::tempdir().unwrap();
        assert_eq!(operation_in_progress(plain.path(), None), None);
    }

    #[test]
    fn missing_hooks_dir_is_a_no_op() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            install_git_sync_hooks(dir.path()).unwrap(),
            HookInstall::NotARepo
        );
        repair_git_hooks(dir.path()).unwrap();
        assert!(!dir.path().join(".git").exists());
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

    fn git_repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "-q"]);
        git(dir.path(), &["config", "user.email", "t@example.com"]);
        git(dir.path(), &["config", "user.name", "t"]);
        git(dir.path(), &["config", "commit.gpgsign", "false"]);
        fs::write(dir.path().join("a.txt"), "a").unwrap();
        git(dir.path(), &["add", "a.txt"]);
        git(dir.path(), &["commit", "-q", "-m", "init"]);
        dir
    }

    #[test]
    fn linked_worktree_gets_hooks_in_the_common_git_dir() {
        let main = git_repo();
        let wt = main.path().join("wt");
        git(
            main.path(),
            &["worktree", "add", "-q", wt.to_str().unwrap()],
        );
        assert!(wt.join(".git").is_file());
        install_git_sync_hooks(&wt).unwrap();
        let hook = main.path().join(".git").join("hooks").join("post-commit");
        assert!(hook.is_file(), "no hook in the common git dir");
        assert!(read(&hook).contains(&line(SYNC_REST)));
    }

    #[test]
    fn uninit_in_a_worktree_keeps_hooks_another_initialized_checkout_shares() {
        let main = git_repo();
        fs::create_dir_all(main.path().join(".ax")).unwrap();
        let wt = main.path().join("wt");
        git(
            main.path(),
            &["worktree", "add", "-q", wt.to_str().unwrap()],
        );
        fs::create_dir_all(wt.join(".ax")).unwrap();
        install_git_sync_hooks(&wt).unwrap();
        let hook = main.path().join(".git").join("hooks").join("post-commit");
        let before = read(&hook);
        let report = remove_git_sync_hooks(&wt).unwrap();
        assert!(
            matches!(report, HookRemoval::KeptShared(ref p) if p.join(".ax").is_dir()),
            "{report:?}"
        );
        assert_eq!(read(&hook), before, "shared hooks lost their ax lines");
    }

    #[test]
    fn uninit_in_a_worktree_removes_shared_hooks_when_no_other_checkout_uses_ax() {
        let main = git_repo();
        let wt = main.path().join("wt");
        git(
            main.path(),
            &["worktree", "add", "-q", wt.to_str().unwrap()],
        );
        fs::create_dir_all(wt.join(".ax")).unwrap();
        install_git_sync_hooks(&wt).unwrap();
        let report = remove_git_sync_hooks(&wt).unwrap();
        assert_eq!(report, HookRemoval::Removed);
        let hook = main.path().join(".git").join("hooks").join("post-commit");
        assert!(!read(&hook).contains(&line(SYNC_REST)));
    }

    #[test]
    fn uninit_in_the_main_checkout_keeps_hooks_an_initialized_worktree_shares() {
        let main = git_repo();
        fs::create_dir_all(main.path().join(".ax")).unwrap();
        let wt = main.path().join("wt");
        git(
            main.path(),
            &["worktree", "add", "-q", wt.to_str().unwrap()],
        );
        fs::create_dir_all(wt.join(".ax")).unwrap();
        install_git_sync_hooks(main.path()).unwrap();
        let report = remove_git_sync_hooks(main.path()).unwrap();
        assert!(matches!(report, HookRemoval::KeptShared(_)), "{report:?}");
        let hook = main.path().join(".git").join("hooks").join("post-commit");
        assert!(read(&hook).contains(&line(SYNC_REST)));
    }

    #[test]
    fn hooks_managed_by_core_hooks_path_are_not_written() {
        let repo = git_repo();
        fs::create_dir_all(repo.path().join(".husky")).unwrap();
        git(repo.path(), &["config", "core.hooksPath", ".husky"]);
        let report = install_git_sync_hooks(repo.path()).unwrap();
        assert_eq!(
            report,
            HookInstall::ManagedElsewhere(repo.path().join(".husky"))
        );
        assert!(!repo.path().join(".husky").join("post-commit").exists());
        assert!(!repo
            .path()
            .join(".git")
            .join("hooks")
            .join("post-commit")
            .exists());
    }

    #[test]
    fn core_hooks_path_set_to_the_default_folder_still_installs() {
        let repo = git_repo();
        git(repo.path(), &["config", "core.hooksPath", ".git/hooks"]);
        let report = install_git_sync_hooks(repo.path()).unwrap();
        assert!(matches!(report, HookInstall::Installed(_)), "{report:?}");
        let hook = repo.path().join(".git").join("hooks").join("post-commit");
        assert!(read(&hook).contains(&line(SYNC_REST)));
    }

    #[test]
    fn core_hooks_path_with_a_tilde_is_expanded_like_git_does() {
        let repo = git_repo();
        git(
            repo.path(),
            &["config", "core.hooksPath", "~/ax-test-hooks"],
        );
        let report = install_git_sync_hooks(repo.path()).unwrap();
        let HookInstall::ManagedElsewhere(dir) = report else {
            panic!("{report:?}");
        };
        assert!(!dir.to_string_lossy().contains('~'), "{dir:?}");
        assert!(dir.ends_with("ax-test-hooks"), "{dir:?}");
    }

    #[test]
    fn unreadable_hook_is_never_overwritten() {
        let dir = repo_with_hooks();
        let latin1: &[u8] = b"#!/bin/sh\n# Pr\xFCfung\nmake lint\n";
        let path = hook(&dir, "post-commit");
        fs::write(&path, latin1).unwrap();
        assert!(install_git_sync_hooks(dir.path()).is_err());
        assert_eq!(fs::read(&path).unwrap(), latin1);
        assert!(remove_git_sync_hooks(dir.path()).is_err());
        assert_eq!(fs::read(&path).unwrap(), latin1);
    }

    #[cfg(unix)]
    #[test]
    fn binary_path_with_shell_metacharacters_is_quoted() {
        let path = Path::new("/Users/o'brien/$(echo sub)/a b/`echo x`;&/ax");
        let quoted = shell_bin(path);
        let out = std::process::Command::new("sh")
            .arg("-c")
            .arg(format!("printf %s {quoted}"))
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), path.to_str().unwrap());
        assert!(line_is_ax_invoke(
            &format_ax_line(&quoted, SYNC_REST),
            SYNC_REST
        ));
    }

    #[test]
    fn a_line_from_another_program_with_the_same_arguments_is_not_ax() {
        for rest in MANAGED_RESTS {
            for bin in [
                "/usr/local/bin/mytool",
                "'/opt/x/tool'",
                "\"/opt/x/tool\"",
                "C:/tools/mytool.exe",
                "/usr/bin/relax",
            ] {
                let line = format_ax_line(bin, rest);
                assert!(!is_ax_line(&line), "{line}");
            }
            for bin in [
                "ax",
                "/usr/local/bin/ax",
                "'/Users/o b/ax'",
                "\"C:/Program Files/ax/ax.exe\"",
                "/repo/target/debug/deps/ax_sync-0123abcd",
            ] {
                let line = format_ax_line(bin, rest);
                assert!(is_ax_line(&line), "{line}");
            }
        }
    }

    #[test]
    fn remove_keeps_user_lines_that_only_mention_ax() {
        let dir = repo_with_hooks();
        let content = format!(
            "#!/bin/sh\npnpm lint && relax sync-check\nax ship --evaluate --open\necho \"run ax sync later\"\n{}\n",
            line(SYNC_REST)
        );
        write_hook(&dir, "post-commit", &content, 0o755);
        remove_git_sync_hooks(dir.path()).unwrap();
        assert_eq!(
            read(&hook(&dir, "post-commit")),
            "#!/bin/sh\npnpm lint && relax sync-check\nax ship --evaluate --open\necho \"run ax sync later\"\n"
        );
    }

    #[test]
    fn remove_does_not_touch_a_hook_without_ax_lines() {
        let dir = repo_with_hooks();
        write_hook(&dir, "post-commit", "echo mine\n", 0o755);
        let path = hook(&dir, "post-commit");
        let before = fs::metadata(&path).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        remove_git_sync_hooks(dir.path()).unwrap();
        assert_eq!(read(&path), "echo mine\n");
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before);
    }
}

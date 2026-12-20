//! CLI command implementations.

#[cfg(feature = "admin")]
pub mod admin;
pub mod affected;
pub mod agent;
pub mod answer;
pub mod api;
pub(crate) mod ax_process;
pub mod bootstrap;
pub mod bridge;
pub mod budget_cmd;
pub mod cache_cmd;
pub mod callees;
pub mod callers;
pub(crate) mod cli_engine;
pub mod context;
pub mod context_hook;
pub mod costs;
pub mod cursor;
pub mod cycles;
pub mod daemon;
pub mod db;
pub mod desktop;
pub mod diff;
pub mod docs_catalog;
pub mod doctor;
pub mod durable_cmd;
pub mod explore;
pub mod export;
pub mod export_concepts;
pub mod export_okf;
pub mod files;
pub mod git_status;
pub mod global;
pub mod impact;
pub mod index;
pub mod init;
pub mod insights;
pub mod install;
pub mod intel_cmd;
pub mod lsp;
pub mod mcp;
pub mod memory;
pub mod memory_manage;
pub mod model;
pub mod neural;
pub mod node;
pub mod offline;
pub mod offload;
#[cfg(feature = "orchestration")]
pub mod orch;
pub mod path;
pub mod plugins_cmd;
pub mod policy;
pub mod policy_managers;
pub mod policy_pull;
pub mod policy_share;
pub mod preflight;
pub mod pricing;
pub mod prompt_hook;
pub mod query;
pub mod read_guard;
pub mod replay;
pub mod report;
pub mod savings;
pub mod seeding_cmd;
pub mod session_cmd;
pub mod session_hook;
pub mod settings_cmd;
pub mod share;
pub mod shared_policy;
pub mod ship;
pub mod skill_catalog;
pub mod spec;
pub mod status;
pub mod statusline;
pub mod stop_hook;
pub mod sync;
pub mod telemetry;
pub mod test_impact;
pub mod tool_cmd;
pub mod turn_cmd;
pub mod turn_hook;
pub mod uninit;
pub mod uninstall;
pub mod unlock;
pub mod upgrade;
pub mod validate;
pub mod web;
pub mod welcome;

use std::path::{Path, PathBuf};

/// Error for a command that the headless build (`--no-default-features`, see `slim/`) leaves out.
#[cfg(any(not(feature = "web"), not(feature = "desktop")))]
pub fn unavailable_in_headless_build(command: &str) -> String {
    format!("`{command}` is not included in this headless ax build; use the full ax distribution")
}

/// The directory a command that creates, indexes or removes a project acts on: `path` as
/// given, else the current directory. `ax init`, `install`, `uninit`, `index`, `sync`,
/// `ship` and `bootstrap` use it, so they never reach up into a parent project.
pub fn resolve_target_dir(path: Option<String>) -> PathBuf {
    path.map(PathBuf::from).unwrap_or_else(current_dir)
}

/// Process exit status requested by [`exit_with_status`].
static EXIT_STATUS: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// Make the process exit with `code` once the command has finished.
///
/// For gates (`ax policy guard`, `ax mcp audit`) that print their result,
/// in text or JSON alike, and must still fail for CI. `main` applies the
/// status after telemetry and usage records are flushed, which a
/// `std::process::exit` in the middle of a command would skip.
pub fn exit_with_status(code: i32) {
    EXIT_STATUS.store(code, std::sync::atomic::Ordering::SeqCst);
}

/// The status set by [`exit_with_status`], 0 when none was set.
pub fn pending_exit_status() -> i32 {
    EXIT_STATUS.load(std::sync::atomic::Ordering::SeqCst)
}

/// The project a command works on: `path` as given; otherwise the nearest ancestor of the
/// current directory that holds an initialized project (`.ax/ax.db`), never `$HOME` (whose
/// `.ax` is the global ax folder). With no such ancestor it is the current directory, so
/// the command reports "project not initialized" as before. Every command that reads or
/// updates an existing project and every hook use this one rule, which matches the MCP
/// server.
pub fn resolve_project_root(path: Option<String>) -> PathBuf {
    match path {
        Some(path) => PathBuf::from(path),
        None => {
            let cwd = current_dir();
            match find_project_root(&cwd) {
                Some(root) => {
                    note_passed_over_ax_folder(&cwd, &root);
                    root
                }
                None => cwd,
            }
        }
    }
}

/// A folder between `start` and the project `root` that has its own `.ax`
/// without a project in it: the nearest one, or none.
pub fn passed_over_ax_folder(start: &Path, root: &Path) -> Option<PathBuf> {
    let start = start.canonicalize().unwrap_or_else(|_| start.to_path_buf());
    // A worktree uses its main checkout, which is not above it: nothing between.
    if !start.starts_with(root) {
        return None;
    }
    start
        .ancestors()
        .take_while(|dir| *dir != root)
        .find(|dir| dir.join(".ax").is_dir() && !ax_context::directory::is_initialized(dir))
        .map(Path::to_path_buf)
}

/// Says on stderr, once per command, that the project in use is not the folder
/// with its own `.ax` the command was run in. Without it a command in a scratch
/// folder with an empty `.ax` wrote to the project above it unnoticed (five
/// test memories landed in the owner's vault that way).
fn note_passed_over_ax_folder(start: &Path, root: &Path) {
    static NOTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let Some(folder) = passed_over_ax_folder(start, root) else {
        return;
    };
    if NOTED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    eprintln!(
        "ax: {} has its own .ax without a project in it; using the project at {}.\n    Run `ax init` there for a project of its own, or pass --path.",
        folder.display(),
        root.display()
    );
}

/// The nearest directory at or above `start` with an initialized project, skipping `$HOME`.
/// The result is canonical when `start` exists.
pub fn find_project_root(start: &Path) -> Option<PathBuf> {
    let start = start.canonicalize().unwrap_or_else(|_| start.to_path_buf());
    let home = ax_utils::paths::home_dir();
    let home_canonical = home.as_deref().and_then(|h| h.canonicalize().ok());
    start
        .ancestors()
        .filter(|dir| Some(*dir) != home.as_deref() && Some(*dir) != home_canonical.as_deref())
        .find_map(|dir| {
            if ax_context::directory::is_initialized(dir) {
                return Some(dir.to_path_buf());
            }
            // A linked git worktree without its own ax uses its main checkout's.
            ax_context::directory::worktree_main_checkout(dir)
                .filter(|main| ax_context::directory::is_initialized(main))
        })
}

fn current_dir() -> PathBuf {
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

/// Git hooks call `--quiet` commands in every checkout; one that was never initialized
/// (a fresh worktree) is not an error for them, and must not get a `.ax/` either.
pub fn quiet_and_uninitialized(root: &Path, quiet: bool) -> bool {
    quiet && !ax_context::directory::is_initialized(root)
}

pub fn check_unsafe_root(path: &Path) -> Result<(), String> {
    if let Some(reason) = ax_context::unsafe_index_root_reason(path) {
        return Err(reason);
    }
    Ok(())
}

pub(crate) fn stash_cli_graph(tool: &str, value: &impl serde::Serialize, text: &str) {
    let structured = serde_json::to_value(value).unwrap_or_else(|_| serde_json::json!({}));
    ax_usage::stash_cli_result(tool, &structured, text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_nearer_ax_folder_without_a_project_is_named() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let scratch = root.join("scratch");
        let deep = scratch.join("src");
        std::fs::create_dir_all(&deep).unwrap();
        // No .ax in between: nothing to say.
        assert_eq!(passed_over_ax_folder(&deep, &root), None);
        std::fs::create_dir_all(scratch.join(".ax")).unwrap();
        assert_eq!(passed_over_ax_folder(&deep, &root), Some(scratch.clone()));
        assert_eq!(passed_over_ax_folder(&scratch, &root), Some(scratch));
        // The project itself, and a project that is not above the folder.
        assert_eq!(passed_over_ax_folder(&root, &root), None);
        let elsewhere = tempfile::tempdir().unwrap();
        assert_eq!(
            passed_over_ax_folder(&deep, &elsewhere.path().canonicalize().unwrap()),
            None
        );
    }
}

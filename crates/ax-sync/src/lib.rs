//! File watcher, git hooks, and worktree support.

pub mod git_hooks;
pub mod pending_registry;
pub mod watch_policy;
pub mod watcher;
pub mod worktree;

pub use git_hooks::{
    git_operation_in_progress, install_git_sync_hooks, remove_git_sync_hooks, repair_git_hooks,
    HookInstall, HookRemoval,
};
pub use pending_registry::{pending_files as global_pending_files, publish as publish_pending};
pub use watcher::{FileWatcher, WatcherOptions};
pub use worktree::{detect_worktree_index_mismatch, worktree_mismatch_warning};

//! Concurrency, security, and utility primitives for ax.

pub mod child;
#[cfg(feature = "credential-store")]
pub mod credential_store;
pub mod debounce;
pub mod errors;
pub mod file_lock;
pub mod fs_safe;
pub mod group;
pub mod logger;
pub mod memory;
pub mod mutex;
pub mod node_id;
pub mod paths;
pub mod process;
pub mod redact;
pub mod security;
pub mod sqlite_busy;
pub mod stdout_tap;
pub mod text;
pub mod text_encoding;

pub use debounce::{debounce, Throttle};
pub use errors::*;
pub use file_lock::{clear_stale_lock, FileLock, DEFAULT_LOCK_WAIT};
pub use fs_safe::{
    atomic_write, atomic_write_private, contained_join, ensure_within, read_bounded,
    read_to_end_bounded, safe_relative, update_locked, update_locked_at, PathEscape,
};
pub use logger::{get_logger, set_logger, Logger};
pub use memory::{current_rss_bytes, MemoryMonitor};
pub use mutex::AsyncMutex;
pub use node_id::stable_node_id;
pub use paths::{is_test_path, validate_path_within_root};
pub use process::{is_pid_alive, pids_listening_on_port, process_start_time_ms};
pub use security::{is_config_leaf_node, CONFIG_LEAF_LANGUAGES, SENSITIVE_PATHS};
pub use text::{
    ceil_char_boundary, floor_char_boundary, prefix_bytes, slice_bytes, suffix_bytes,
    truncate_chars,
};
pub use text_encoding::read_text_file;

/// Process items in batches to avoid OOM on large result sets.
pub async fn process_in_batches<T, F, Fut>(
    items: Vec<T>,
    batch_size: usize,
    mut callback: F,
) -> Result<(), AxError>
where
    T: Clone,
    F: FnMut(Vec<T>) -> Fut,
    Fut: std::future::Future<Output = Result<(), AxError>>,
{
    if batch_size == 0 {
        return Err(AxError::Config(ConfigError::new("batch_size must be > 0")));
    }
    let mut offset = 0;
    while offset < items.len() {
        let end = std::cmp::min(offset + batch_size, items.len());
        let batch = items[offset..end].to_vec();
        callback(batch).await?;
        offset = end;
    }
    Ok(())
}

/// Synchronous batch processing variant.
pub fn process_in_batches_sync<T, F>(
    items: Vec<T>,
    batch_size: usize,
    mut callback: F,
) -> Result<(), AxError>
where
    T: Clone,
    F: FnMut(Vec<T>) -> Result<(), AxError>,
{
    if batch_size == 0 {
        return Err(AxError::Config(ConfigError::new("batch_size must be > 0")));
    }
    let mut offset = 0;
    while offset < items.len() {
        let end = std::cmp::min(offset + batch_size, items.len());
        let batch = items[offset..end].to_vec();
        callback(batch)?;
        offset = end;
    }
    Ok(())
}

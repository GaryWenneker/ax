//! Limits that bound every spool operation. Defaults follow SPEC.md section 7;
//! Phase F reads overrides from the `"offline"` key of `ax.json`.

use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// Largest event file read or written.
    pub max_event_size_bytes: u64,
    /// Total bytes the spool may hold before publishing fails.
    pub max_storage_bytes: u64,
    /// Most events one discovery pass returns.
    pub max_batch_size: usize,
    /// Most `depends_on` entries in one event.
    pub max_dependencies: usize,
    /// Longest string value inside a payload.
    pub max_string_bytes: usize,
    /// Most items in one payload array.
    pub max_array_items: usize,
    /// Deepest JSON nesting inside a payload.
    pub max_depth: usize,
    /// A claim older than this is returned to `pending/`.
    pub claim_timeout: Duration,
    /// An unparseable event younger than this is treated as still being written.
    pub malformed_grace: Duration,
    /// Synced events older than this may be pruned.
    pub retention: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_event_size_bytes: 1024 * 1024,
            max_storage_bytes: 100 * 1024 * 1024,
            max_batch_size: 100,
            max_dependencies: 64,
            max_string_bytes: 256 * 1024,
            max_array_items: 1000,
            max_depth: 16,
            claim_timeout: Duration::from_secs(300),
            malformed_grace: Duration::from_secs(60),
            retention: Duration::from_secs(30 * 24 * 60 * 60),
        }
    }
}

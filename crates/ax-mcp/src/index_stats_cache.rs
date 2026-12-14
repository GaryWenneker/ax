//! Index statistics for preflight, without waiting for a full count.
//!
//! [`ax_db::queries::QueryBuilder::get_stats`] counts and groups every node,
//! edge and unresolved reference. On the parent folder of many projects
//! (`~/io`: 1.35M nodes, 8.9M edges, a 16.8 GB database that a sync writes to
//! nearly all the time) that took 12 s of a 13 s preflight, and it shares the
//! project's three pooled connections with every other call. Preflight only
//! shows three counts from it, so it reads them from a per-project cache:
//! a value younger than [`FRESH_FOR`] is used as is; otherwise one refresh
//! runs in its own task and preflight waits for it at most its budget, then
//! answers with the last value (or none). The refresh keeps running and fills
//! the cache for the next call. `ax_status` still counts in full.

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use ax_types::GraphStats;

/// How long a counted value is used without counting again.
pub const FRESH_FOR: Duration = Duration::from_secs(120);
/// How long preflight waits for a count before it answers without one.
pub const PREFLIGHT_BUDGET: Duration = Duration::from_millis(300);

#[derive(Default)]
struct Slot {
    value: Option<(GraphStats, Instant)>,
    refreshing: bool,
}

fn slots() -> &'static Mutex<HashMap<PathBuf, Arc<Mutex<Slot>>>> {
    static SLOTS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<Slot>>>>> = OnceLock::new();
    SLOTS.get_or_init(Default::default)
}

fn slot(root: &Path) -> Arc<Mutex<Slot>> {
    slots()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(root.to_path_buf())
        .or_default()
        .clone()
}

/// The statistics of `root`: cached when fresh, else what `count` returns
/// within `budget`, else the last value (possibly stale), else `None`.
///
/// At most one count per root runs at a time; it runs in its own task, so a
/// count cut off by the budget still finishes and fills the cache.
pub async fn stats_within<F>(root: &Path, budget: Duration, count: F) -> Option<GraphStats>
where
    F: Future<Output = Option<GraphStats>> + Send + 'static,
{
    let slot = slot(root);
    let stale = {
        let mut s = slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((value, at)) = &s.value {
            if at.elapsed() < FRESH_FOR {
                return Some(value.clone());
            }
        }
        if s.refreshing {
            return s.value.as_ref().map(|(v, _)| v.clone());
        }
        s.refreshing = true;
        s.value.as_ref().map(|(v, _)| v.clone())
    };
    let filler = slot.clone();
    let task = tokio::spawn(async move {
        let counted = count.await;
        let mut s = filler.lock().unwrap_or_else(|e| e.into_inner());
        s.refreshing = false;
        if let Some(value) = &counted {
            s.value = Some((value.clone(), Instant::now()));
        }
        counted
    });
    match tokio::time::timeout(budget, task).await {
        Ok(Ok(Some(value))) => Some(value),
        Ok(_) => stale,
        Err(_) => {
            crate::perf::warn_repeated(
                "preflight_index_stats_pending",
                &format!(
                    "index statistics took longer than {} ms; preflight used the last counted values",
                    budget.as_millis()
                ),
            );
            stale
        }
    }
}

/// Forgets the cached statistics of `root` (after a sync or a reindex).
pub fn forget(root: &Path) {
    if let Some(slot) = slots().lock().unwrap_or_else(|e| e.into_inner()).get(root) {
        slot.lock().unwrap_or_else(|e| e.into_inner()).value = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats(files: i64) -> GraphStats {
        GraphStats {
            file_count: files,
            ..GraphStats::default()
        }
    }

    #[tokio::test]
    async fn a_slow_count_does_not_hold_preflight_and_fills_the_cache() {
        let root = tempfile::tempdir().unwrap();
        let started = Instant::now();
        let first = stats_within(root.path(), Duration::from_millis(50), async {
            tokio::time::sleep(Duration::from_millis(400)).await;
            Some(stats(7))
        })
        .await;
        assert!(first.is_none(), "no value yet: {first:?}");
        assert!(
            started.elapsed() < Duration::from_millis(300),
            "{:?}",
            started.elapsed()
        );
        // While the count runs, a second call does not start another one.
        let second = stats_within(root.path(), Duration::from_millis(50), async {
            panic!("a second count while the first runs")
        })
        .await;
        assert!(second.is_none());
        tokio::time::sleep(Duration::from_millis(500)).await;
        // The finished count is served without counting again.
        let third = stats_within(root.path(), Duration::from_millis(50), async {
            panic!("counted again while the value is fresh")
        })
        .await;
        assert_eq!(third.map(|s| s.file_count), Some(7));
    }

    #[tokio::test]
    async fn a_fast_count_is_returned_at_once() {
        let root = tempfile::tempdir().unwrap();
        let got = stats_within(root.path(), Duration::from_millis(500), async {
            Some(stats(3))
        })
        .await;
        assert_eq!(got.map(|s| s.file_count), Some(3));
        forget(root.path());
        let got = stats_within(root.path(), Duration::from_millis(500), async {
            Some(stats(4))
        })
        .await;
        assert_eq!(
            got.map(|s| s.file_count),
            Some(4),
            "forgotten values are counted again"
        );
    }

    #[tokio::test]
    async fn a_failed_count_keeps_the_last_value() {
        let root = tempfile::tempdir().unwrap();
        stats_within(root.path(), Duration::from_millis(500), async {
            Some(stats(9))
        })
        .await;
        // Make the value stale without waiting FRESH_FOR.
        {
            let s = slot(root.path());
            let mut s = s.lock().unwrap();
            let (v, _) = s.value.take().unwrap();
            s.value = Some((v, Instant::now() - FRESH_FOR - Duration::from_secs(1)));
        }
        let got = stats_within(root.path(), Duration::from_millis(500), async { None }).await;
        assert_eq!(got.map(|s| s.file_count), Some(9));
    }
}

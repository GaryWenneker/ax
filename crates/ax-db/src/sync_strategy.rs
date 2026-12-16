//! Index vs sync decisions based on project metadata (`last_full_sync`).

use crate::queries::QueryBuilder;
use ax_utils::errors::AxError;

pub const LAST_FULL_SYNC_METADATA_KEY: &str = "last_full_sync";

/// When a sync or index last compared the index with the files on disk, also
/// when it found nothing to change. `GraphStats::last_updated` is the newest
/// node write, so an index of a checkout nobody edited looked stale although
/// every sync confirmed it current.
pub const LAST_INDEX_CHECK_METADATA_KEY: &str = "last_index_check";

/// Match the global-sync TypeScript policy: weekly full rebuild at most.
const FULL_REBUILD_INTERVAL_MS: i64 = 7 * 24 * 60 * 60 * 1000;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Pure helper — `needsFullRebuild` in `src/database/sync-strategy.ts`.
pub fn needs_full_rebuild_from_timestamp(last_ms: Option<i64>, now_ms: i64) -> bool {
    let Some(ts) = last_ms else {
        return true;
    };
    if ts <= 0 {
        return true;
    }
    now_ms.saturating_sub(ts) > FULL_REBUILD_INTERVAL_MS
}

impl QueryBuilder {
    /// Returns whether the project needs a full re-index (no recent `last_full_sync`).
    pub async fn needs_full_rebuild(&self) -> Result<bool, AxError> {
        let raw = self.get_metadata(LAST_FULL_SYNC_METADATA_KEY).await?;
        let last = raw.as_deref().and_then(|s| s.parse::<i64>().ok());
        Ok(needs_full_rebuild_from_timestamp(last, now_ms()))
    }

    pub async fn record_full_sync(&self) -> Result<(), AxError> {
        self.set_metadata(LAST_FULL_SYNC_METADATA_KEY, &now_ms().to_string())
            .await
    }

    /// Records that a sync or index just reconciled the index with the disk.
    pub async fn record_index_check(&self) -> Result<(), AxError> {
        self.set_metadata(LAST_INDEX_CHECK_METADATA_KEY, &now_ms().to_string())
            .await
    }

    /// Unix ms of the last [`Self::record_index_check`], if any.
    pub async fn last_index_check(&self) -> Result<Option<i64>, AxError> {
        Ok(self
            .get_metadata(LAST_INDEX_CHECK_METADATA_KEY)
            .await?
            .and_then(|s| s.parse::<i64>().ok())
            .filter(|ms| *ms > 0))
    }
}

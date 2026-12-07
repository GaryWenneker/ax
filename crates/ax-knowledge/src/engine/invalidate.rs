//! Invalidation, supersession and staleness (decision 6, P06.D, P06.G).
//!
//! - **A source stops supporting a record** (deleted or missing from its
//!   source's listing, disabled, rejected, emptied, or now stating
//!   something else): the source is removed from the record's lineage.
//!   - No source left: the record is invalidated with the reason; the store
//!     drops its statement and keeps only id, reason and time.
//!   - Sources left: every remaining source is enabled and not rejected
//!     (those are detached when seen), so the record is still supported. It
//!     is downgraded at once to unverified and not training-eligible (fail
//!     closed), and the run's refresh pass recomputes it exactly from the
//!     remaining sources. A record that keeps only agent claims therefore
//!     ends unverified, exactly as a fresh consolidation would make it.
//! - **Supersession** (a source's `supersedes` link, kept in the store's
//!   `supersession_links`): the old record's `valid_until` ends and the new
//!   record lists it in `supersedes`. The run's settle phase applies every
//!   link from the stored state, so the order the sources are read in does
//!   not matter, and opens the validity again when the superseding source
//!   goes. A superseded record keeps its statement and status as history,
//!   but is never training-eligible.
//! - **Staleness** (a source anchor is stale or orphaned): the record moves
//!   `active` → `stale` (and back when no anchor is stale any more).
//!
//! The store appends the event of every transition.

use crate::error::Result;
use crate::model::{InvalidationReason, KnowledgeStatus, SourceRef, VerificationStatus};
use crate::store::Batch;

/// What [`detach_source`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detached {
    /// The record did not hold the source.
    NotHeld,
    /// The record lost its last source and is now invalidated.
    Invalidated,
    /// The record lost its last source and already was invalidated.
    AlreadyInvalidated,
    /// Other sources remain; the record was downgraded and needs a refresh.
    Remaining,
}

/// Remove `source` from the lineage of `knowledge_id` and invalidate or
/// downgrade the record as the module documentation describes.
pub async fn detach_source(
    batch: &mut Batch,
    knowledge_id: &str,
    source: &SourceRef,
    reason: InvalidationReason,
    at_ms: i64,
) -> Result<Detached> {
    if !batch.remove_lineage(knowledge_id, source).await? {
        return Ok(Detached::NotHeld);
    }
    let Some(record) = batch.record_unchecked(knowledge_id).await? else {
        return Ok(Detached::NotHeld);
    };
    if record.source_ids.is_empty() {
        let changed = batch.mark_invalidated(knowledge_id, reason, at_ms).await?;
        return Ok(if changed {
            Detached::Invalidated
        } else {
            Detached::AlreadyInvalidated
        });
    }
    if record.status.keeps_statement()
        && (record.verification_status == VerificationStatus::Verified || record.training_eligible)
    {
        let mut downgraded = record;
        downgraded.verification_status = VerificationStatus::Unverified;
        downgraded.training_eligible = false;
        // An empty lineage slice keeps the remaining lineage as it is.
        batch.upsert(&downgraded, &[]).await?;
    }
    Ok(Detached::Remaining)
}

/// Mark every record in `old_ids` (other than `new_id`) as superseded by
/// `new_id`. Returns the records that changed.
pub async fn supersede(
    batch: &mut Batch,
    old_ids: &[String],
    new_id: &str,
    at_ms: i64,
) -> Result<Vec<String>> {
    let mut changed = Vec::new();
    for old_id in old_ids {
        if old_id != new_id && batch.set_superseded(old_id, new_id, at_ms).await? {
            changed.push(old_id.clone());
        }
    }
    Ok(changed)
}

/// Whether a record in `status` takes part in staleness moves.
pub fn may_go_stale(status: KnowledgeStatus) -> bool {
    matches!(status, KnowledgeStatus::Active | KnowledgeStatus::Stale)
}

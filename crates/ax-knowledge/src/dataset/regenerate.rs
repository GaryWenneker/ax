//! Incremental regeneration, reconciliation and revocation (spec §5.2,
//! §5.3, P07 decision 8, step H).
//!
//! Every dataset build starts here, on one snapshot of the knowledge store
//! (`KnowledgeStore::read_snapshot_unchecked`): the events after the
//! reflections store's cursor and the [`KnowledgeView`] come from the same
//! read transaction, so the plan, the view and the seq the manifest records
//! describe the same state (P07-R06-F03).
//!
//! 1. **Feed (fast path).** Each event after the cursor is mapped to an
//!    invalidation reason ([`ReflectionInvalidationReason::for_event`]); a
//!    created record or a new near-duplicate link changes no evidence and is
//!    skipped. The reflections that cite an affected knowledge id and are
//!    not yet invalidated ([`ReflectionStore::reflections_citing`]) are
//!    invalidated. A reflection citing several affected records takes the
//!    reason of the latest event.
//! 2. **Reconciliation (always).** The feed alone is not enough: the
//!    knowledge store's retention purge deletes the events of purged
//!    records, whatever the cursor is (P07-R06-F01). So every build also
//!    judges every stored reflection that is not invalidated against the
//!    current view ([`ReflectionStore::reconciliation_rows`], then
//!    `Validator::evidence_failure`, the same evidence checks validation
//!    runs): a `valid` row whose evidence no longer holds (an evidence id is
//!    missing, its content hash differs, or it is no longer eligible for the
//!    row's answer kind) is invalidated, and so is a `rejected` row whose
//!    evidence is missing or changed (its text came from evidence that is
//!    gone). The cost is linear: two queries for the rows and their
//!    evidence, and one lookup per evidence id in the view.
//! 3. **Gap detection.** The feed has a gap when an event after the cursor
//!    was deleted (fewer events after the cursor than the seq range up to
//!    the store's high-water mark holds) or the cursor is past that mark.
//!    The mark is the events table's `AUTOINCREMENT` counter, which never
//!    decreases, so purging the newest events is detected too
//!    (P07-C01-F01). The plan records it
//!    ([`RegenerationPlan::gap_detected`]); reconciliation already covers
//!    what the gap lost.
//! 4. **Datasets.** Every `built` dataset that lists a reflection
//!    invalidated in step 1 or 2, or a reflection whose stored row is
//!    invalidated or gone, is marked `revoked` (`reflection_invalidated`)
//!    and its items files are deleted; the manifest stays as the hash-only
//!    record (the §5.3 deletion contract).
//! 5. The cursor moves to the snapshot's event seq high-water mark.
//!
//! Invalidation drops a reflection's question and answer; only the id, the
//! lineage, the reason and the time remain. It does not ban the id: when
//! the same evidence content holds again, the build regenerates the
//! reflection and replaces the invalidated row (P07-R06-F02; see
//! `crate::reflection::validate`). Reconciliation never touches an
//! invalidated row, so the two never fight: a row is invalidated while its
//! evidence fails and is valid again once a fresh candidate passes.
//!
//! Steps 1, 2, 4 and 5 are applied in one reflections-store transaction.
//! The items files are deleted before that transaction commits: if the
//! commit fails, the files are gone but the dataset is still `built` and
//! the cursor has not moved, so the next build revokes it again (fail
//! towards deletion). Running it twice changes nothing the second time.
//!
//! Callers hold the project's build lock (`ReflectionStore::begin_build`);
//! `crate::dataset::build` does. The planning step only reads, so a dry
//! run reports what would happen and writes nothing.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::dataset::manifest::{delete_items, is_dataset_version};
use crate::error::{KnowledgeError, Result};
use crate::model::{KnowledgeEvent, KnowledgeStatus};
use crate::reflection::model::{
    DatasetState, Reflection, ReflectionInvalidationReason, ReflectionStatus, RevocationReason,
};
use crate::reflection::store::ReflectionStore;
use crate::reflection::validate::{RejectReason, ValidateOptions, Validator};
use crate::reflection::KnowledgeView;
use crate::store::{KnowledgeSnapshot, KnowledgeStore};

/// Knowledge events read per page by callers that page the feed
/// themselves. The build reads the feed from one snapshot.
pub const EVENTS_PAGE: u32 = 1000;

/// The part of a knowledge snapshot regeneration reads: the events after
/// the cursor and the seq range the store still holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EventFeed {
    /// The reflections store's cursor the events were read after.
    pub from_seq: i64,
    /// The events after `from_seq`, oldest first.
    pub events: Vec<KnowledgeEvent>,
    /// The snapshot's event seq high-water mark (0 when there was none):
    /// the highest seq ever assigned, retained or not, so it never
    /// decreases (P07-C01-F01).
    pub last_event_seq: i64,
    /// The oldest event seq the store still holds.
    pub oldest_event_seq: Option<i64>,
}

impl EventFeed {
    /// The feed part of `snapshot`, read after `from_seq`. Takes the events
    /// out of the snapshot.
    pub fn take(snapshot: &mut KnowledgeSnapshot, from_seq: i64) -> Self {
        Self {
            from_seq,
            events: std::mem::take(&mut snapshot.events),
            last_event_seq: snapshot.last_event_seq,
            oldest_event_seq: snapshot.oldest_event_seq,
        }
    }

    /// Whether events after the cursor were deleted before they were read,
    /// or the cursor is past the high-water mark (module documentation,
    /// step 3). Seqs are `AUTOINCREMENT` and `last_event_seq` is the
    /// high-water mark, not the newest retained seq, so without deletions
    /// the events after the cursor are exactly `from_seq + 1 ..=
    /// last_event_seq`, and any deletion in that range, the newest events
    /// included, makes the count fall short.
    pub fn gap_detected(&self) -> bool {
        if self.last_event_seq < self.from_seq {
            return true;
        }
        let expected = self.last_event_seq - self.from_seq;
        i64::try_from(self.events.len()).unwrap_or(i64::MAX) != expected
    }
}

/// What regeneration will do. Ids and reasons only, never text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RegenerationPlan {
    /// The cursor the plan started from.
    pub from_seq: i64,
    /// The event seq high-water mark of the snapshot: the cursor after the
    /// plan is applied.
    pub to_seq: i64,
    /// Events read.
    pub events_read: u64,
    /// Knowledge ids whose events invalidate what cites them, sorted.
    pub knowledge_ids: Vec<String>,
    /// Reflection id → reason, for every reflection to invalidate (feed and
    /// reconciliation).
    pub invalidations: BTreeMap<String, ReflectionInvalidationReason>,
    /// The `built` datasets to revoke, sorted.
    pub datasets: Vec<String>,
    /// The feed had a gap (module documentation, step 3).
    pub gap_detected: bool,
    /// Stored reflections that are not invalidated, judged against the
    /// view.
    pub reflections_reconciled: u64,
    /// Of `invalidations`, how many only reconciliation found.
    pub invalidated_by_reconciliation: u64,
}

impl RegenerationPlan {
    /// The reflection ids the plan invalidates.
    pub fn invalidated_ids(&self) -> BTreeSet<String> {
        self.invalidations.keys().cloned().collect()
    }

    fn reasons(&self) -> BTreeMap<String, u64> {
        let mut out = BTreeMap::new();
        for reason in self.invalidations.values() {
            *out.entry(reason.as_str().to_string()).or_insert(0) += 1;
        }
        out
    }

    fn report(&self, dry_run: bool) -> RegenerationReport {
        RegenerationReport {
            dry_run,
            from_seq: self.from_seq,
            to_seq: self.to_seq,
            events_read: self.events_read,
            knowledge_ids_affected: self.knowledge_ids.len() as u64,
            gap_detected: self.gap_detected,
            reflections_reconciled: self.reflections_reconciled,
            invalidated_by_reconciliation: self.invalidated_by_reconciliation,
            ..RegenerationReport::default()
        }
    }

    /// The report of this plan as a dry run: nothing applied.
    pub fn dry_run_report(&self) -> RegenerationReport {
        RegenerationReport {
            reflections_invalidated: self.invalidations.len() as u64,
            by_reason: self.reasons(),
            datasets_revoked: self.datasets.clone(),
            ..self.report(true)
        }
    }
}

/// What regeneration did (or, for a dry run, would do). Ids and counts
/// only.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegenerationReport {
    pub dry_run: bool,
    pub from_seq: i64,
    pub to_seq: i64,
    pub events_read: u64,
    pub knowledge_ids_affected: u64,
    pub reflections_invalidated: u64,
    /// Invalidated reflections per reason name.
    pub by_reason: BTreeMap<String, u64>,
    /// Datasets marked revoked, sorted.
    pub datasets_revoked: Vec<String>,
    /// Partition directories of items deleted.
    pub item_dirs_deleted: u64,
    /// The knowledge event feed had a gap since the last build (events
    /// purged before they were read); reconciliation covered it.
    #[serde(default)]
    pub gap_detected: bool,
    /// Stored reflections judged against the current view.
    #[serde(default)]
    pub reflections_reconciled: u64,
    /// Reflections invalidated by reconciliation that the feed did not
    /// name.
    #[serde(default)]
    pub invalidated_by_reconciliation: u64,
    /// Invalidated and rejected reflection rows deleted by retention
    /// (filled in by the build).
    #[serde(default)]
    pub reflections_purged: u64,
    /// Dataset directories without a recorded dataset that were removed
    /// (filled in by the build).
    #[serde(default)]
    pub orphan_dirs_removed: u64,
}

/// The reason reconciliation records for `row`, whose evidence no longer
/// holds in `view`: the first evidence record that is missing, then the
/// first whose content changed, named by its current state.
fn reconcile_reason(row: &Reflection, view: &KnowledgeView) -> ReflectionInvalidationReason {
    use ReflectionInvalidationReason as R;
    let pairs = || {
        row.evidence_ids
            .iter()
            .zip(row.evidence_content_hashes.iter())
    };
    if pairs().any(|(id, _)| view.record(id).is_none()) {
        return R::EvidenceMissing;
    }
    let by_state = |id: &String| -> Option<R> {
        let record = view.record(id)?;
        Some(match record.status {
            KnowledgeStatus::Conflicted => R::EvidenceConflicted,
            KnowledgeStatus::Stale => R::EvidenceStale,
            KnowledgeStatus::Invalidated => R::EvidenceInvalidated,
            KnowledgeStatus::Quarantined => R::EvidenceQuarantined,
            KnowledgeStatus::Active if record.valid_until_ms.is_some() => R::EvidenceSuperseded,
            KnowledgeStatus::Active => R::EvidenceUpdated,
        })
    };
    let changed = pairs().find(|(id, hash)| {
        view.record(id)
            .is_some_and(|record| &record.content_hash != *hash)
    });
    if let Some((id, _)) = changed {
        return by_state(id).unwrap_or(R::EvidenceUpdated);
    }
    let not_current = pairs().find(|(id, _)| {
        view.record(id).is_some_and(|record| {
            record.status != KnowledgeStatus::Active || record.valid_until_ms.is_some()
        })
    });
    match not_current {
        Some((id, _)) => by_state(id).unwrap_or(R::EvidenceUpdated),
        None => R::EvidenceUpdated,
    }
}

/// Whether reconciliation invalidates a stored row with this evidence
/// failure: any failure for a `valid` row; only missing or changed evidence
/// for a `rejected` row (its text may come from evidence that is gone; any
/// other evidence failure is already why it was rejected).
fn reconcile_applies(status: ReflectionStatus, failure: RejectReason) -> bool {
    match status {
        ReflectionStatus::Valid => true,
        ReflectionStatus::Rejected => matches!(
            failure,
            RejectReason::EvidenceMissing | RejectReason::EvidenceChanged
        ),
        ReflectionStatus::Invalidated => false,
    }
}

/// Work out which reflections and datasets `feed` and the current `view`
/// affect (module documentation, steps 1 to 4). Reads only.
pub async fn plan_with_view(
    reflections: &ReflectionStore,
    feed: &EventFeed,
    view: &KnowledgeView,
) -> Result<RegenerationPlan> {
    if view.project_key != reflections.project().key {
        return Err(KnowledgeError::Invalid(
            "the knowledge view and the reflections store belong to different projects".into(),
        ));
    }
    // 1. Feed: knowledge id → (seq, reason) of its latest invalidating
    // event.
    let mut latest: BTreeMap<String, (i64, ReflectionInvalidationReason)> = BTreeMap::new();
    for event in &feed.events {
        if let Some(reason) = ReflectionInvalidationReason::for_event(event.kind) {
            latest.insert(event.knowledge_id.clone(), (event.seq, reason));
        }
    }
    // Latest event first, so a reflection citing several affected records
    // takes the reason of the most recent change.
    let mut ordered: Vec<(&String, &(i64, ReflectionInvalidationReason))> = latest.iter().collect();
    ordered.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then_with(|| a.0.cmp(b.0)));
    let mut invalidations: BTreeMap<String, ReflectionInvalidationReason> = BTreeMap::new();
    for (knowledge_id, (_, reason)) in ordered {
        for reflection_id in reflections
            .reflections_citing(std::slice::from_ref(knowledge_id))
            .await?
        {
            invalidations.entry(reflection_id).or_insert(*reason);
        }
    }

    // 2. Reconciliation against the view.
    let rows = reflections.reconciliation_rows().await?;
    let validator = Validator::new(view, ValidateOptions::new(&[], &[]));
    let mut invalidated_by_reconciliation: u64 = 0;
    for row in &rows {
        // An item citing no evidence (`insufficient_information` about an
        // unknown subject) has nothing to reconcile: no knowledge change
        // can invalidate it.
        if row.evidence_ids.is_empty() || invalidations.contains_key(&row.reflection_id) {
            continue;
        }
        let Some(failure) = validator.evidence_failure(row) else {
            continue;
        };
        if reconcile_applies(row.status, failure) {
            invalidations.insert(row.reflection_id.clone(), reconcile_reason(row, view));
            invalidated_by_reconciliation += 1;
        }
    }

    // 3. Datasets.
    let mut datasets: BTreeSet<String> = BTreeSet::new();
    for (version, reflection_id, status) in reflections.built_dataset_items().await? {
        let gone = !matches!(
            status,
            Some(ReflectionStatus::Valid) | Some(ReflectionStatus::Rejected)
        );
        if gone || invalidations.contains_key(&reflection_id) {
            datasets.insert(version);
        }
    }

    Ok(RegenerationPlan {
        from_seq: feed.from_seq,
        to_seq: feed.last_event_seq,
        events_read: feed.events.len() as u64,
        knowledge_ids: latest.into_keys().collect(),
        invalidations,
        datasets: datasets.into_iter().collect(),
        gap_detected: feed.gap_detected(),
        reflections_reconciled: rows.len() as u64,
        invalidated_by_reconciliation,
    })
}

/// The view and the event feed of one snapshot of `knowledge`, read after
/// the reflections store's cursor.
pub async fn snapshot_view(
    knowledge: &KnowledgeStore,
    reflections: &ReflectionStore,
) -> Result<(KnowledgeView, EventFeed)> {
    if knowledge.project().key != reflections.project().key {
        return Err(KnowledgeError::Invalid(
            "the knowledge and reflections stores belong to different projects".into(),
        ));
    }
    let from_seq = reflections.events_cursor().await?;
    let mut snapshot = knowledge.read_snapshot_unchecked(from_seq).await?;
    let feed = EventFeed::take(&mut snapshot, from_seq);
    let view = KnowledgeView::new(
        knowledge.project().key.clone(),
        snapshot.schema_version,
        snapshot.last_event_seq,
        snapshot.records,
        snapshot.conflicts,
        snapshot.near_duplicates,
        snapshot.supersession_pairs,
    );
    Ok((view, feed))
}

/// Read one snapshot of `knowledge` and plan regeneration from it. Reads
/// only.
pub async fn plan_regeneration(
    knowledge: &KnowledgeStore,
    reflections: &ReflectionStore,
) -> Result<RegenerationPlan> {
    let (view, feed) = snapshot_view(knowledge, reflections).await?;
    plan_with_view(reflections, &feed, &view).await
}

/// Apply `plan` in one reflections-store transaction: invalidate, revoke,
/// delete items files, move the cursor (module documentation). `at_ms` is
/// recorded as the invalidation and revocation time.
pub async fn apply_regeneration(
    reflections: &ReflectionStore,
    plan: &RegenerationPlan,
    at_ms: i64,
) -> Result<RegenerationReport> {
    let mut report = plan.report(false);
    let mut by_reason: BTreeMap<ReflectionInvalidationReason, Vec<String>> = BTreeMap::new();
    for (reflection_id, reason) in &plan.invalidations {
        by_reason
            .entry(*reason)
            .or_default()
            .push(reflection_id.clone());
    }

    let mut batch = reflections.batch().await?;
    for (reason, ids) in &by_reason {
        let changed = batch.invalidate(ids, *reason, at_ms).await?;
        if changed > 0 {
            report
                .by_reason
                .insert(reason.as_str().to_string(), changed);
        }
        report.reflections_invalidated += changed;
    }
    for version in &plan.datasets {
        if batch
            .revoke_dataset(version, RevocationReason::ReflectionInvalidated, at_ms)
            .await?
        {
            report.datasets_revoked.push(version.clone());
        }
    }
    let cursor = batch.events_cursor().await?;
    if plan.to_seq != cursor {
        // Forward normally. The high-water mark never decreases, so the
        // cursor moves back only when the knowledge store was recreated (a
        // gap); later events are then read from the new mark.
        batch.set_events_cursor(plan.to_seq).await?;
    }
    // Delete before the commit: a failed commit leaves the dataset `built`
    // and the cursor where it was, so the next build revokes it again.
    let datasets_dir = reflections.datasets_dir();
    for version in &report.datasets_revoked {
        report.item_dirs_deleted += delete_items_if_present(&datasets_dir, version)?;
    }
    batch.commit().await?;
    report.datasets_revoked.sort();
    Ok(report)
}

/// Plan and, unless `dry_run`, apply regeneration. Returns the plan and the
/// report.
pub async fn regenerate(
    knowledge: &KnowledgeStore,
    reflections: &ReflectionStore,
    dry_run: bool,
    at_ms: i64,
) -> Result<(RegenerationPlan, RegenerationReport)> {
    let plan = plan_regeneration(knowledge, reflections).await?;
    let report = if dry_run {
        plan.dry_run_report()
    } else {
        apply_regeneration(reflections, &plan, at_ms).await?
    };
    Ok((plan, report))
}

/// Delete the items files of every `revoked` dataset that still has them
/// (an earlier deletion that failed half way). Returns how many partition
/// directories were removed. Call under the build lock.
pub async fn delete_revoked_items(reflections: &ReflectionStore) -> Result<u64> {
    let datasets_dir = reflections.datasets_dir();
    let mut removed = 0;
    for row in reflections.datasets(Some(DatasetState::Revoked)).await? {
        removed += delete_items_if_present(&datasets_dir, &row.dataset_version)?;
    }
    Ok(removed)
}

/// Retention of reflection rows (P07-R06-F12): delete the invalidated and
/// rejected rows last changed before `cutoff_ms` that no `built` dataset
/// lists, in its own transaction. Returns how many went. Call under the
/// build lock.
pub async fn purge_expired_reflections(
    reflections: &ReflectionStore,
    cutoff_ms: i64,
) -> Result<u64> {
    let mut batch = reflections.batch().await?;
    let purged = batch.purge_expired(cutoff_ms).await?;
    batch.commit().await?;
    Ok(purged)
}

/// [`delete_items`], where a dataset without a manifest on disk counts as
/// nothing to delete.
fn delete_items_if_present(datasets_dir: &std::path::Path, version: &str) -> Result<u64> {
    if !is_dataset_version(version) {
        return Ok(0);
    }
    match delete_items(datasets_dir, version) {
        Ok(removed) => Ok(removed),
        Err(KnowledgeError::NotFound(_)) => Ok(0),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::StoreLimits;
    use crate::dataset::build::tests::{fixture, options, record, STATEMENTS, T};
    use crate::dataset::build::{build_dataset, BuildStatus};
    use crate::dataset::manifest::{read_items, read_manifest};
    use crate::model::{InvalidationReason, LineageEntry, SourceKind, SourceRef};
    use crate::reflection::store::ReflectionFilter;

    #[tokio::test]
    async fn regeneration_invalidates_revokes_and_deletes_items_once() {
        let fx = fixture(STATEMENTS).await;
        let built = build_dataset(&fx.knowledge, &fx.reflections, options(7))
            .await
            .expect("build");
        assert_eq!(built.status, BuildStatus::Built);
        let version = built.dataset_version.clone().expect("version");
        let datasets_dir = fx.reflections.datasets_dir();
        let manifest = read_manifest(&datasets_dir, &version).expect("manifest");
        let cited_evidence = manifest
            .items
            .iter()
            .find_map(|item| item.evidence.first())
            .expect("an item with evidence")
            .clone();
        let cited = cited_evidence.knowledge_id.clone();
        let valid_before = fx
            .reflections
            .list(&ReflectionFilter {
                status: Some(ReflectionStatus::Valid),
                limit: 10_000,
                ..ReflectionFilter::default()
            })
            .await
            .expect("list");
        let citing = fx
            .reflections
            .reflections_citing(std::slice::from_ref(&cited))
            .await
            .expect("citing");
        assert!(!citing.is_empty());

        fx.knowledge
            .mark_invalidated(&cited, InvalidationReason::SourceDeleted, 1)
            .await
            .expect("invalidate knowledge");

        // A dry run reports and writes nothing.
        let (_, dry) = regenerate(&fx.knowledge, &fx.reflections, true, 2)
            .await
            .expect("dry");
        assert!(dry.dry_run);
        assert_eq!(dry.reflections_invalidated, citing.len() as u64);
        assert_eq!(dry.datasets_revoked, vec![version.clone()]);
        assert_eq!(
            fx.reflections
                .dataset_state(&version)
                .await
                .expect("state")
                .expect("row")
                .state,
            DatasetState::Built
        );

        let (_, report) = regenerate(&fx.knowledge, &fx.reflections, false, 3)
            .await
            .expect("regenerate");
        assert!(!report.dry_run);
        assert_eq!(report.reflections_invalidated, citing.len() as u64);
        assert_eq!(
            report.by_reason.get("evidence_invalidated").copied(),
            Some(citing.len() as u64)
        );
        assert_eq!(report.datasets_revoked, vec![version.clone()]);
        assert!(report.item_dirs_deleted > 0);
        assert_eq!(
            fx.reflections.events_cursor().await.expect("cursor"),
            report.to_seq
        );

        let state = fx
            .reflections
            .dataset_state(&version)
            .await
            .expect("state")
            .expect("row");
        assert_eq!(state.state, DatasetState::Revoked);
        assert_eq!(
            state.revoked_reason,
            Some(RevocationReason::ReflectionInvalidated)
        );
        // The manifest stays; the items are gone.
        let manifest = read_manifest(&datasets_dir, &version).expect("manifest stays");
        assert_eq!(
            read_items(&datasets_dir, &manifest)
                .expect_err("items deleted")
                .code(),
            "not_found"
        );
        // Invalidated reflections keep no text; the others are untouched.
        for id in &citing {
            let reflection = fx.reflections.get(id).await.expect("get").expect("present");
            assert_eq!(reflection.status, ReflectionStatus::Invalidated);
            assert!(reflection.question.is_none() && reflection.answer.is_none());
        }
        for before in valid_before
            .iter()
            .filter(|r| !citing.contains(&r.reflection_id))
        {
            let after = fx
                .reflections
                .get(&before.reflection_id)
                .await
                .expect("get")
                .expect("present");
            assert_eq!(&after, before);
        }

        // Idempotent: nothing new to do.
        let (_, again) = regenerate(&fx.knowledge, &fx.reflections, false, 4)
            .await
            .expect("again");
        assert_eq!(again.reflections_invalidated, 0);
        assert!(again.datasets_revoked.is_empty());
        assert_eq!(again.events_read, 0);
        assert_eq!(again.from_seq, report.to_seq);
        assert_eq!(
            delete_revoked_items(&fx.reflections).await.expect("sweep"),
            0
        );
    }

    fn event(seq: i64) -> KnowledgeEvent {
        KnowledgeEvent {
            seq,
            knowledge_id: "knw_a".into(),
            kind: crate::model::KnowledgeEventKind::Updated,
            detail: None,
            run_id: None,
            at_ms: 0,
        }
    }

    #[test]
    fn a_gap_in_the_feed_is_detected() {
        let feed = |from_seq: i64, seqs: &[i64], last: i64| EventFeed {
            from_seq,
            events: seqs.iter().copied().map(event).collect(),
            last_event_seq: last,
            oldest_event_seq: seqs.first().copied(),
        };
        assert!(!feed(0, &[], 0).gap_detected());
        assert!(!feed(3, &[4, 5, 6], 6).gap_detected());
        assert!(!feed(6, &[], 6).gap_detected());
        // Event 5 was purged before it was read.
        assert!(feed(3, &[4, 6], 6).gap_detected());
        // Every event after the cursor was purged.
        assert!(feed(3, &[], 6).gap_detected());
        // The cursor is past the high-water mark.
        assert!(feed(9, &[], 6).gap_detected());
    }

    /// P07-R06-F01: delete a record, let retention purge the record and its
    /// events (so the feed never names it), then build: the old dataset is
    /// still revoked, its items deleted, and the reflections citing the
    /// record keep no text.
    #[tokio::test]
    async fn purged_events_still_revoke_the_old_dataset() {
        let fx = fixture(STATEMENTS).await;
        let built = build_dataset(&fx.knowledge, &fx.reflections, options(7))
            .await
            .expect("build");
        let version = built.dataset_version.clone().expect("version");
        let datasets_dir = fx.reflections.datasets_dir();
        let manifest = read_manifest(&datasets_dir, &version).expect("manifest");
        let cited_evidence = manifest
            .items
            .iter()
            .find_map(|item| item.evidence.first())
            .expect("an item with evidence")
            .clone();
        let cited = cited_evidence.knowledge_id.clone();
        let citing = fx
            .reflections
            .reflections_citing(std::slice::from_ref(&cited))
            .await
            .expect("citing");
        assert!(!citing.is_empty());

        fx.knowledge
            .mark_invalidated(&cited, InvalidationReason::SourceDeleted, 1)
            .await
            .expect("invalidate knowledge");
        // Retention 0: the first purge deletes the record and its old
        // events, the second the `purged` event too.
        let purging = KnowledgeStore::open_at(
            fx.knowledge.dir(),
            fx.knowledge.project(),
            StoreLimits {
                invalidated_retention_days: 0,
                ..StoreLimits::default()
            },
        )
        .await
        .expect("purging handle");
        assert_eq!(purging.purge_expired(2).await.expect("purge"), 1);
        purging
            .purge_expired(crate::model::now_ms() + 86_400_000)
            .await
            .expect("purge events");
        let left: Vec<_> = fx
            .knowledge
            .events_since(0, 0)
            .await
            .expect("events")
            .into_iter()
            .filter(|event| event.knowledge_id == cited)
            .collect();
        assert!(left.is_empty(), "{left:?}");

        let mut later = options(7);
        later.created_at_ms += 60_000;
        let second = build_dataset(&fx.knowledge, &fx.reflections, later)
            .await
            .expect("second build");
        // The `invalidated` (and `purged`) events of the cited record came
        // after the first build's cursor and are gone, whichever record is
        // cited: the high-water mark counts them, so this is a gap
        // (P07-C01-F01).
        assert!(
            second.regeneration.gap_detected,
            "{:?}",
            second.regeneration
        );
        assert_eq!(second.regeneration.datasets_revoked, vec![version.clone()]);
        assert!(second.regeneration.item_dirs_deleted > 0);
        assert!(second.regeneration.invalidated_by_reconciliation >= citing.len() as u64);
        let state = fx
            .reflections
            .dataset_state(&version)
            .await
            .expect("state")
            .expect("row");
        assert_eq!(state.state, DatasetState::Revoked);
        let kept = read_manifest(&datasets_dir, &version).expect("manifest stays");
        assert_eq!(
            read_items(&datasets_dir, &kept)
                .expect_err("items deleted")
                .code(),
            "not_found"
        );
        for id in &citing {
            let row = fx.reflections.get(id).await.expect("get").expect("row");
            assert_eq!(row.status, ReflectionStatus::Invalidated, "{id}");
            assert!(row.question.is_none() && row.answer.is_none());
            assert_eq!(
                row.status_reason.as_deref(),
                Some("evidence_missing"),
                "{id}"
            );
        }
        // The new dataset cites nothing of the purged record.
        if let Some(new_version) = second.dataset_version.as_deref() {
            let manifest = read_manifest(&datasets_dir, new_version).expect("manifest");
            assert!(manifest
                .items
                .iter()
                .all(|item| item.evidence.iter().all(|e| e.knowledge_id != cited)));
        }
    }

    /// P07-C01-F01: when retention purges the newest events, the snapshot's
    /// high-water mark does not fall back. The next build reports the gap
    /// and moves the cursor to the mark; the build after it reports none.
    #[tokio::test]
    async fn purging_the_newest_events_keeps_the_high_water_mark() {
        let fx = fixture(STATEMENTS).await;
        let first = build_dataset(&fx.knowledge, &fx.reflections, options(7))
            .await
            .expect("first build");
        assert!(!first.regeneration.gap_detected, "{:?}", first.regeneration);
        let cursor = fx.reflections.events_cursor().await.expect("cursor");
        assert_eq!(cursor, first.knowledge_event_seq);

        // The newest events: an invalidation and the purge of its record.
        let target = record(STATEMENTS[0]).knowledge_id;
        assert!(fx
            .knowledge
            .mark_invalidated(&target, InvalidationReason::SourceDeleted, 1)
            .await
            .expect("invalidate knowledge"));
        let purging = KnowledgeStore::open_at(
            fx.knowledge.dir(),
            fx.knowledge.project(),
            StoreLimits {
                invalidated_retention_days: 0,
                ..StoreLimits::default()
            },
        )
        .await
        .expect("purging handle");
        assert_eq!(purging.purge_expired(2).await.expect("purge"), 1);
        purging
            .purge_expired(crate::model::now_ms() + 86_400_000)
            .await
            .expect("purge events");
        let retained_max = fx
            .knowledge
            .events_since(0, 0)
            .await
            .expect("events")
            .iter()
            .map(|event| event.seq)
            .max()
            .unwrap_or(0);
        assert!(
            retained_max <= cursor,
            "the events after the cursor are gone"
        );

        let mut snapshot = fx
            .knowledge
            .read_snapshot_unchecked(cursor)
            .await
            .expect("snapshot");
        assert!(snapshot.events.is_empty());
        assert!(
            snapshot.last_event_seq > cursor,
            "the mark counts the purged events: {} vs cursor {cursor}",
            snapshot.last_event_seq
        );
        let feed = EventFeed::take(&mut snapshot, cursor);
        assert!(feed.gap_detected());

        let mut later = options(7);
        later.created_at_ms += 60_000;
        let second = build_dataset(&fx.knowledge, &fx.reflections, later)
            .await
            .expect("second build");
        assert!(
            second.regeneration.gap_detected,
            "{:?}",
            second.regeneration
        );
        assert_eq!(second.regeneration.from_seq, cursor);
        assert_eq!(second.regeneration.to_seq, feed.last_event_seq);
        assert_eq!(
            fx.reflections.events_cursor().await.expect("cursor"),
            feed.last_event_seq,
            "the cursor moves to the mark, never back"
        );

        // Nothing changed since: no gap, in the other direction too.
        let mut again = options(7);
        again.created_at_ms += 120_000;
        let third = build_dataset(&fx.knowledge, &fx.reflections, again)
            .await
            .expect("third build");
        assert!(!third.regeneration.gap_detected, "{:?}", third.regeneration);
        assert_eq!(third.regeneration.from_seq, feed.last_event_seq);
        assert_eq!(third.regeneration.to_seq, feed.last_event_seq);
        assert_eq!(third.regeneration.events_read, 0);
    }

    /// P07-R06-F02: a record goes stale, then is refreshed to the same
    /// content. The invalidated reflections come back valid and enter the
    /// next dataset.
    #[tokio::test]
    async fn a_refreshed_record_brings_its_reflections_back() {
        let fx = fixture(STATEMENTS).await;
        let first = build_dataset(&fx.knowledge, &fx.reflections, options(7))
            .await
            .expect("first build");
        let first_version = first.dataset_version.clone().expect("version");
        let datasets_dir = fx.reflections.datasets_dir();
        let first_manifest = read_manifest(&datasets_dir, &first_version).expect("manifest");
        let cited_evidence = first_manifest
            .items
            .iter()
            .find_map(|item| item.evidence.first())
            .expect("an item with evidence")
            .clone();
        let cited = cited_evidence.knowledge_id.clone();
        let (n, statement) = STATEMENTS
            .iter()
            .enumerate()
            .find(|(_, statement)| record(statement).knowledge_id == cited)
            .expect("a fixture statement");
        let in_first: BTreeSet<String> = first_manifest
            .items
            .iter()
            .filter(|item| item.evidence.iter().any(|e| e.knowledge_id == cited))
            .map(|item| item.reflection_id.clone())
            .collect();
        assert!(!in_first.is_empty());

        let mut batch = fx.knowledge.batch(None).await.expect("batch");
        assert!(batch.set_stale(&cited, true, T + 1).await.expect("stale"));
        batch.commit().await.expect("commit");
        let mut stale_build = options(7);
        stale_build.created_at_ms += 60_000;
        let second = build_dataset(&fx.knowledge, &fx.reflections, stale_build)
            .await
            .expect("second build");
        assert_eq!(second.regeneration.datasets_revoked, vec![first_version]);
        for id in &in_first {
            let row = fx.reflections.get(id).await.expect("get").expect("row");
            assert_eq!(row.status, ReflectionStatus::Invalidated, "{id}");
        }

        // Refresh: the record is active again with exactly its old content.
        let lineage = LineageEntry {
            knowledge_id: cited.clone(),
            source: SourceRef::new(SourceKind::Memory, format!("m{n}")),
            source_revision: format!("blake3:rev{n}"),
            observed_at_ms: T,
        };
        fx.knowledge
            .upsert(&record(statement), &[lineage])
            .await
            .expect("refresh");
        let current = fx
            .knowledge
            .record_unchecked(&cited)
            .await
            .expect("read")
            .expect("record");
        assert_eq!(
            current.content_hash, cited_evidence.content_hash,
            "the refreshed record has its old content"
        );

        let mut refreshed = options(7);
        refreshed.created_at_ms += 120_000;
        let third = build_dataset(&fx.knowledge, &fx.reflections, refreshed)
            .await
            .expect("third build");
        let third_version = third.dataset_version.clone().expect("version");
        let third_manifest = read_manifest(&datasets_dir, &third_version).expect("manifest");
        let in_third: BTreeSet<String> = third_manifest
            .items
            .iter()
            .map(|item| item.reflection_id.clone())
            .collect();
        for id in &in_first {
            let row = fx.reflections.get(id).await.expect("get").expect("row");
            assert_eq!(row.status, ReflectionStatus::Valid, "{id}");
            assert!(row.question.is_some() && row.answer.is_some(), "{id}");
            assert!(in_third.contains(id), "{id} is back in the next dataset");
        }
        let first_ids: BTreeSet<String> = first_manifest
            .items
            .iter()
            .map(|item| item.reflection_id.clone())
            .collect();
        assert_eq!(in_third, first_ids);
    }

    /// P07-R06-F03 and F14: the build's read is one snapshot that needs no
    /// write lock. A write held open is not seen, and the read neither
    /// waits for it nor takes the knowledge quota check.
    #[tokio::test]
    async fn the_snapshot_is_one_point_in_time_without_a_write_lock() {
        let fx = fixture(STATEMENTS).await;
        let before = fx
            .knowledge
            .read_snapshot_unchecked(0)
            .await
            .expect("snapshot");
        assert_eq!(before.records.len(), STATEMENTS.len());
        assert_eq!(
            before.events.len() as i64,
            before.last_event_seq,
            "every event since 0"
        );
        let (view, feed) = snapshot_view(&fx.knowledge, &fx.reflections)
            .await
            .expect("view");
        assert_eq!(view.knowledge_event_seq, feed.last_event_seq);
        assert_eq!(feed.events.len() as i64, feed.last_event_seq);

        // A consolidation holds an open write with a new record.
        let extra = record("A record written while the build reads its snapshot");
        let mut batch = fx.knowledge.batch(None).await.expect("batch");
        batch
            .upsert(
                &extra,
                &[LineageEntry {
                    knowledge_id: extra.knowledge_id.clone(),
                    source: SourceRef::new(SourceKind::Memory, "m-extra"),
                    source_revision: "blake3:extra".into(),
                    observed_at_ms: T,
                }],
            )
            .await
            .expect("upsert");
        let during = fx
            .knowledge
            .read_snapshot_unchecked(before.last_event_seq)
            .await
            .expect("snapshot during the write");
        assert_eq!(during.last_event_seq, before.last_event_seq);
        assert!(during.events.is_empty());
        assert!(during
            .records
            .iter()
            .all(|r| r.knowledge_id != extra.knowledge_id));
        batch.commit().await.expect("commit");

        let after = fx
            .knowledge
            .read_snapshot_unchecked(before.last_event_seq)
            .await
            .expect("snapshot after the write");
        assert_eq!(after.events.len(), 1);
        assert_eq!(after.last_event_seq, before.last_event_seq + 1);
        assert!(after
            .records
            .iter()
            .any(|r| r.knowledge_id == extra.knowledge_id));

        // A build records the snapshot's seq, and the next build reads the
        // events after it, so nothing between is skipped.
        let built = build_dataset(&fx.knowledge, &fx.reflections, options(7))
            .await
            .expect("build");
        assert_eq!(built.knowledge_event_seq, after.last_event_seq);
        assert_eq!(
            fx.reflections.events_cursor().await.expect("cursor"),
            after.last_event_seq
        );
    }
}

//! Incremental regeneration and revocation (spec §5.2, §5.3, P07
//! decision 8, step H).
//!
//! Every dataset build first consumes the knowledge store's append-only
//! event feed (`KnowledgeStore::events_since`) from the reflections store's
//! cursor:
//!
//! 1. Each event is mapped to an invalidation reason
//!    ([`ReflectionInvalidationReason::for_event`]); a created record or a
//!    new near-duplicate link changes no evidence and is skipped.
//! 2. The reflections that cite an affected knowledge id and are not yet
//!    invalidated ([`ReflectionStore::reflections_citing`]) are
//!    invalidated: their question and answer are dropped, only the id, the
//!    lineage, the reason and the time remain. A reflection citing several
//!    affected records takes the reason of the latest event. Nothing else is
//!    touched: only the affected reflections change.
//! 3. Every `built` dataset that lists one of them is marked `revoked`
//!    (`reflection_invalidated`) and its items files are deleted; the
//!    manifest stays as the hash-only record (the §5.3 deletion contract).
//! 4. The cursor advances to the last event read.
//!
//! Steps 2 to 4 happen in one reflections-store transaction. The items
//! files are deleted before that transaction commits: if the commit fails,
//! the files are gone but the dataset is still `built` and the cursor has
//! not moved, so the next build revokes it again (fail towards deletion).
//! Running it twice changes nothing the second time.
//!
//! Callers hold the project's build lock (`ReflectionStore::begin_build`);
//! `crate::dataset::build` does. The planning step only reads, so a dry
//! run reports what would happen and writes nothing.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::dataset::manifest::{delete_items, is_dataset_version};
use crate::error::{KnowledgeError, Result};
use crate::reflection::model::{DatasetState, ReflectionInvalidationReason, RevocationReason};
use crate::reflection::store::ReflectionStore;
use crate::store::KnowledgeStore;

/// Knowledge events read per page.
pub const EVENTS_PAGE: u32 = 1000;

/// What regeneration will do. Ids and reasons only, never text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RegenerationPlan {
    /// The cursor the plan started from.
    pub from_seq: i64,
    /// The last event seq read (`from_seq` when there was none).
    pub to_seq: i64,
    /// Events read.
    pub events_read: u64,
    /// Knowledge ids whose events invalidate what cites them, sorted.
    pub knowledge_ids: Vec<String>,
    /// Reflection id → reason, for every reflection to invalidate.
    pub invalidations: BTreeMap<String, ReflectionInvalidationReason>,
    /// The `built` datasets holding any of them, sorted.
    pub datasets: Vec<String>,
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

    /// The report of this plan as a dry run: nothing applied.
    pub fn dry_run_report(&self) -> RegenerationReport {
        RegenerationReport {
            dry_run: true,
            from_seq: self.from_seq,
            to_seq: self.to_seq,
            events_read: self.events_read,
            knowledge_ids_affected: self.knowledge_ids.len() as u64,
            reflections_invalidated: self.invalidations.len() as u64,
            by_reason: self.reasons(),
            datasets_revoked: self.datasets.clone(),
            item_dirs_deleted: 0,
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
}

/// Read the knowledge events after the reflections store's cursor and work
/// out which reflections and datasets they affect. Reads only.
pub async fn plan_regeneration(
    knowledge: &KnowledgeStore,
    reflections: &ReflectionStore,
) -> Result<RegenerationPlan> {
    if knowledge.project().key != reflections.project().key {
        return Err(KnowledgeError::Invalid(
            "the knowledge and reflections stores belong to different projects".into(),
        ));
    }
    let from_seq = reflections.events_cursor().await?;
    let mut to_seq = from_seq;
    let mut events_read: u64 = 0;
    // Knowledge id → (seq, reason) of its latest invalidating event.
    let mut latest: BTreeMap<String, (i64, ReflectionInvalidationReason)> = BTreeMap::new();
    loop {
        let page = knowledge.events_since(to_seq, EVENTS_PAGE).await?;
        let Some(last_seq) = page.last().map(|event| event.seq) else {
            break;
        };
        if last_seq <= to_seq {
            return Err(KnowledgeError::Storage(
                "the knowledge event feed did not advance".into(),
            ));
        }
        events_read += page.len() as u64;
        for event in &page {
            if let Some(reason) = ReflectionInvalidationReason::for_event(event.kind) {
                latest.insert(event.knowledge_id.clone(), (event.seq, reason));
            }
        }
        to_seq = last_seq;
        if page.len() < EVENTS_PAGE as usize {
            break;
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
    let ids: Vec<String> = invalidations.keys().cloned().collect();
    let datasets = if ids.is_empty() {
        Vec::new()
    } else {
        reflections.datasets_containing(&ids).await?
    };
    Ok(RegenerationPlan {
        from_seq,
        to_seq,
        events_read,
        knowledge_ids: latest.into_keys().collect(),
        invalidations,
        datasets,
    })
}

/// Apply `plan` in one reflections-store transaction: invalidate, revoke,
/// delete items files, advance the cursor (module documentation). `at_ms`
/// is recorded as the invalidation and revocation time.
pub async fn apply_regeneration(
    reflections: &ReflectionStore,
    plan: &RegenerationPlan,
    at_ms: i64,
) -> Result<RegenerationReport> {
    let mut report = RegenerationReport {
        dry_run: false,
        from_seq: plan.from_seq,
        to_seq: plan.to_seq,
        events_read: plan.events_read,
        knowledge_ids_affected: plan.knowledge_ids.len() as u64,
        ..RegenerationReport::default()
    };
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
    let ids: Vec<String> = plan.invalidations.keys().cloned().collect();
    let datasets = if ids.is_empty() {
        Vec::new()
    } else {
        batch.datasets_containing(&ids).await?
    };
    for version in &datasets {
        if batch
            .revoke_dataset(version, RevocationReason::ReflectionInvalidated, at_ms)
            .await?
        {
            report.datasets_revoked.push(version.clone());
        }
    }
    let cursor = batch.events_cursor().await?;
    if plan.to_seq > cursor {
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

/// Plan and, unless `dry_run`, apply regeneration. Returns the plan (the
/// ids a dry run must still treat as invalidated) and the report.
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
    use crate::dataset::build::tests::{fixture, options, STATEMENTS};
    use crate::dataset::build::{build_dataset, BuildStatus};
    use crate::dataset::manifest::{read_items, read_manifest};
    use crate::model::InvalidationReason;
    use crate::reflection::model::ReflectionStatus;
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
        let cited = manifest.items[0].evidence[0].knowledge_id.clone();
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
}

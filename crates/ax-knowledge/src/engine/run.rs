//! Run orchestration (decisions 4 and 10): [`consolidate`].
//!
//! A run:
//!
//! 1. **Takes the run.** [`KnowledgeStore::begin_run`] takes the project
//!    lock (`busy` when another run holds it). A run row a crashed or
//!    failed run left `running` is taken over and its checkpoint resumed.
//! 2. **Extracts** each source from its stored cursor, one page of
//!    `limits().batch_size` rows per [`Batch`]. The batch holds every write
//!    for the page, the new cursor and the run checkpoint, and commits all
//!    or nothing.
//!    Every row handled, whether it made a record or not, is recorded with
//!    its revision in the store's `source_seen` table, and its own
//!    `supersedes` list in `supersession_links`.
//! 3. **Reconciles** each source: its [`Source::revisions`] listing is
//!    compared with the lineage and with `source_seen`. A source id that is
//!    no longer listed is detached from every record (`source_missing`) and
//!    forgotten. A listed id whose revision differs from the lineage or
//!    from `source_seen`, or that was never seen, was not paged by the
//!    cursor: it changed without moving its `updated_at` (an approval
//!    without an event, `set_enabled`, a status change), or it sits behind
//!    the cursor (an offline import with an old capture time, a replicated
//!    row). The source is then paged again from the start and every such
//!    row is extracted and classified again (which also creates the records
//!    of a re-enabled or newly authoritative row, and detaches disabled and
//!    rejected rows). The `Source` contract has no single-row read, so this
//!    re-page is the only way to fetch them; it happens only when some id
//!    differs, and writes no cursor. So an incremental run ends where a
//!    rebuild from an empty store ends.
//! 4. **Settles** supersession and conflicts from the stored state, so the
//!    result does not depend on the order the sources were read in:
//!    - every record whose source is listed in the `supersession_links` of
//!      a source of a verified, active record gets `valid_until` and is
//!      listed in the newer record's `supersedes` (a verified record whose
//!      only open conflict is with the old one counts as well: the link
//!      settles it). An unverified or disputed record never supersedes
//!      (T3, audit finding P06-C01-A-F01);
//!    - a superseded record whose superseding source went (deleted,
//!      disabled, now stating something else) or whose superseding record
//!      no longer qualifies gets its validity back, and a
//!      `supersedes` entry without a link is dropped; such records are
//!      refreshed;
//!    - an open conflict with a side that is invalidated, or superseded by
//!      such a verified record in this settle, is resolved by the engine (`side invalidated` / `side superseded`) and
//!      the other side is refreshed, so it is not left `conflicted` by a
//!      record that no longer counts.
//! 5. **Refreshes** the records whose support could not be computed exactly
//!    during extraction (a source left a record that still has others, or a
//!    held source changed revision): their remaining sources are paged and
//!    verification, classification, access, staleness and eligibility are
//!    recomputed from all of them.
//! 6. **Analyses** every record written in the run against the live records
//!    for near-duplicates (linked) and contradictions (conflict opened),
//!    bounded by `max_comparisons`. Superseded records are history and take
//!    no part. A conflict the engine resolved itself may be opened again; one
//!    a person resolved is not.
//! 7. **Finishes** the run with its report as summary.
//!
//! **Retention.** A run that is not a dry run calls
//! [`KnowledgeStore::purge_expired`] once it holds the lock and again when
//! it finishes, so invalidated records past retention, and their old
//! events, go away, and a store that reached a limit recovers.
//!
//! **Interruption.** On an error the open batch rolls back, the lock is
//! released and the run row stays `running` with the checkpoint of its last
//! committed batch, exactly as after a crash. The next run takes it over:
//! extraction continues from the committed cursors, and the ids written and
//! still to refresh come from the checkpoint, so the result converges to
//! that of an uninterrupted run. Every phase is idempotent.
//!
//! **Dry run.** Everything runs in one batch that is rolled back at the
//! end; the report counts what a real run would do (cursors, conflicts and
//! links of the run itself are seen through the batch and the lineage
//! overlay). Nothing is written and no run row is created.
//!
//! The config gate (`memoryProviders.providers.learned`) is the caller's:
//! the surfaces check it before opening the store.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::canonical::tokens;
use crate::error::{KnowledgeError, Result};
use crate::model::{
    now_ms, ConflictState, InvalidationReason, KnowledgeEventKind, KnowledgeRecord,
    KnowledgeStatus, KnowledgeType, LineageEntry, QuarantineReason, RunState, SourceKind,
    SourceRef,
};
use crate::sources::{Cursor, Source, SourceRecord};
use crate::store::{
    is_automatic_resolution, Batch, Checkpoint, KnowledgeStore, RecordFilter, RunHandle,
    UpsertOutcome, RESOLUTION_SIDE_INVALIDATED, RESOLUTION_SIDE_SUPERSEDED,
};

use super::conflict;
use super::dedup;
use super::extract::{self, Candidate, Extraction, Support};
use super::invalidate::{self, Detached};
use super::lineage::LineageView;

/// Records read per page when the engine lists the store.
const RECORD_PAGE: u32 = 500;

/// How to run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunOptions {
    /// Compute the report without writing anything.
    #[serde(default)]
    pub dry_run: bool,
    /// Recompute every record that is not invalidated from its sources
    /// (for example after conflicts were resolved by hand). Pages every
    /// source kind those records name.
    #[serde(default)]
    pub refresh_all: bool,
    /// Pairs compared for near-duplicates and conflicts in this run;
    /// `None` is [`dedup::DEFAULT_MAX_COMPARISONS`].
    #[serde(default)]
    pub max_comparisons: Option<u64>,
}

/// Counts of one source kind.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KindCounts {
    /// Source rows read and handled.
    pub seen: u64,
    pub created: u64,
    pub updated: u64,
    pub unchanged: u64,
    /// Records invalidated because a source of this kind stopped
    /// supporting them.
    pub invalidated: u64,
    pub quarantined: u64,
    pub skipped: u64,
}

/// What a run did (or, for a dry run, would do). Counts only, never text.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunReport {
    pub run_id: String,
    pub dry_run: bool,
    /// The run took over a run left `running` and resumed its checkpoint.
    pub resumed: bool,
    pub batches_committed: u64,
    pub created: u64,
    pub updated: u64,
    pub unchanged: u64,
    pub invalidated: u64,
    pub quarantined: u64,
    pub conflicts_opened: u64,
    pub near_duplicates_linked: u64,
    pub superseded: u64,
    /// Superseded records whose validity was opened again (the superseding
    /// source went).
    #[serde(default)]
    pub supersession_cleared: u64,
    /// Open conflicts the engine resolved because a side was invalidated or
    /// superseded.
    #[serde(default)]
    pub conflicts_auto_resolved: u64,
    /// Invalidated records deleted by the retention purge.
    #[serde(default)]
    pub purged: u64,
    /// Records that went stale in this run.
    pub stale: u64,
    /// Records the refresh pass changed.
    pub refreshed: u64,
    pub skipped: u64,
    /// Skipped source rows per reason (`disabled`, `rejected`,
    /// `empty_statement`, `wrong_kind`).
    pub skipped_reasons: BTreeMap<String, u64>,
    /// Per source kind name.
    pub by_kind: BTreeMap<String, KindCounts>,
    /// Pairs compared for near-duplicates and conflicts.
    pub comparisons: u64,
    /// The comparison bound was reached; some pairs were not compared.
    pub analysis_truncated: bool,
}

impl RunReport {
    fn kind_mut(&mut self, kind: SourceKind) -> &mut KindCounts {
        self.by_kind.entry(kind.as_str().to_string()).or_default()
    }

    fn totals(&mut self) {
        let mut sum = KindCounts::default();
        for counts in self.by_kind.values() {
            sum.created += counts.created;
            sum.updated += counts.updated;
            sum.unchanged += counts.unchanged;
            sum.invalidated += counts.invalidated;
            sum.quarantined += counts.quarantined;
            sum.skipped += counts.skipped;
        }
        self.created = sum.created;
        self.updated = sum.updated;
        self.unchanged = sum.unchanged;
        self.invalidated = sum.invalidated;
        self.quarantined = sum.quarantined;
        self.skipped = sum.skipped;
    }
}

/// Run one consolidation of `sources` into `store`.
///
/// Fails with `invalid` when two sources have the same kind, `busy` when
/// another run holds the project lock, and with the source's or store's
/// error otherwise (the run then stays resumable).
pub async fn consolidate(
    store: &KnowledgeStore,
    sources: &[Box<dyn Source>],
    options: RunOptions,
) -> Result<RunReport> {
    let mut kinds = BTreeSet::new();
    for source in sources {
        if !kinds.insert(source.kind()) {
            return Err(KnowledgeError::Invalid(format!(
                "two sources of kind {} in one run",
                source.kind()
            )));
        }
    }
    let run = store.begin_run(options.dry_run).await?;
    let mut engine = Engine::new(store, run, options);
    match engine.run_phases(sources).await {
        Ok(()) => engine.finish().await,
        Err(error) => {
            engine.abandon().await;
            Err(error)
        }
    }
}

/// What [`Engine::apply`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Applied {
    outcome: UpsertOutcome,
    quarantined: bool,
    marked_stale: bool,
}

/// A record taking part in the analysis.
struct Live {
    id: String,
    knowledge_type: KnowledgeType,
    tokens: BTreeSet<String>,
    directives: Vec<(bool, String)>,
}

impl Live {
    fn of(record: &KnowledgeRecord) -> Option<Self> {
        if !matches!(
            record.status,
            KnowledgeStatus::Active | KnowledgeStatus::Stale | KnowledgeStatus::Conflicted
        ) || record.is_superseded()
        {
            return None;
        }
        let statement = record.statement.as_deref()?;
        Some(Self {
            id: record.knowledge_id.clone(),
            knowledge_type: record.knowledge_type,
            tokens: tokens(statement),
            directives: conflict::directives(statement),
        })
    }
}

/// A write the analysis decided on.
enum Finding {
    NearDuplicate(String, String, f64),
    Conflict(String, String),
}

/// Open `slot`'s batch if none is open, and return it.
async fn open_batch<'b>(
    store: &KnowledgeStore,
    run_id: &str,
    slot: &'b mut Option<Batch>,
) -> Result<&'b mut Batch> {
    if slot.is_none() {
        *slot = Some(store.batch(Some(run_id)).await?);
    }
    slot.as_mut()
        .ok_or_else(|| KnowledgeError::Storage("no open batch".into()))
}

fn ids_from(extra: &serde_json::Value, key: &str) -> BTreeSet<String> {
    extra
        .get(key)
        .and_then(|value| serde_json::from_value(value.clone()).ok())
        .unwrap_or_default()
}

fn ordered(a: &str, b: &str) -> (String, String) {
    if a <= b {
        (a.to_string(), b.to_string())
    } else {
        (b.to_string(), a.to_string())
    }
}

struct Engine<'s> {
    store: &'s KnowledgeStore,
    project: String,
    options: RunOptions,
    run_id: String,
    dry_run: bool,
    run: Option<RunHandle>,
    batch: Option<Batch>,
    batch_size: usize,
    writes_in_batch: usize,
    phase: &'static str,
    view: LineageView,
    /// Every record this run wrote (persisted in the checkpoint).
    touched: BTreeSet<String>,
    /// Records whose support must be recomputed exactly (persisted).
    refresh: BTreeSet<String>,
    /// Source rows this run handled, per kind, with their revision: laid
    /// over the committed `source_seen` rows (a dry run never commits).
    seen: BTreeMap<SourceKind, BTreeMap<String, String>>,
    report: RunReport,
}

impl<'s> Engine<'s> {
    fn new(store: &'s KnowledgeStore, run: RunHandle, options: RunOptions) -> Self {
        let batch_size = usize::try_from(store.limits().batch_size)
            .unwrap_or(usize::MAX)
            .max(1);
        let (touched, refresh) = match &run.checkpoint {
            Some(checkpoint) if run.resumed => (
                ids_from(&checkpoint.extra, "touched"),
                ids_from(&checkpoint.extra, "refresh"),
            ),
            _ => (BTreeSet::new(), BTreeSet::new()),
        };
        let report = RunReport {
            run_id: run.run_id.clone(),
            dry_run: run.dry_run,
            resumed: run.resumed,
            ..RunReport::default()
        };
        Self {
            store,
            project: store.project().key.clone(),
            options,
            run_id: run.run_id.clone(),
            dry_run: run.dry_run,
            run: Some(run),
            batch: None,
            batch_size,
            writes_in_batch: 0,
            phase: "extract",
            view: LineageView::default(),
            touched,
            refresh,
            seen: BTreeMap::new(),
            report,
        }
    }

    async fn run_phases(&mut self, sources: &[Box<dyn Source>]) -> Result<()> {
        if !self.dry_run {
            self.report.purged += self.store.purge_expired(now_ms()).await?;
        }
        for source in sources {
            self.extract_source(source.as_ref()).await?;
        }
        for source in sources {
            self.reconcile_source(source.as_ref()).await?;
        }
        self.settle().await?;
        self.refresh_records(sources).await?;
        self.analyse().await
    }

    async fn finish(mut self) -> Result<RunReport> {
        if self.dry_run {
            if let Some(batch) = self.batch.take() {
                batch.rollback().await?;
            }
        } else {
            self.phase = "finished";
            self.commit_point(None, None).await?;
            self.report.purged += self.store.purge_expired(now_ms()).await?;
        }
        self.report.totals();
        let summary = serde_json::to_value(&self.report)?;
        let run = self
            .run
            .take()
            .ok_or_else(|| KnowledgeError::Invalid("the run already ended".into()))?;
        self.store
            .finish_run(run, RunState::Finished, &summary)
            .await?;
        Ok(self.report)
    }

    /// Roll back the open batch and release the lock. The run row stays
    /// `running` with its last checkpoint, so the next run resumes it.
    async fn abandon(mut self) {
        if let Some(batch) = self.batch.take() {
            // Dropping the batch rolls it back as well.
            let _ = batch.rollback().await;
        }
        drop(self.run.take());
    }

    // ---- batches ----

    fn extra(&self) -> serde_json::Value {
        serde_json::json!({ "touched": self.touched, "refresh": self.refresh })
    }

    /// Commit the open batch with a checkpoint. A no-op in a dry run, whose
    /// single batch is rolled back at the end.
    async fn commit_point(
        &mut self,
        source_kind: Option<SourceKind>,
        cursor: Option<Cursor>,
    ) -> Result<()> {
        if self.dry_run {
            return Ok(());
        }
        let Some(mut batch) = self.batch.take() else {
            return Ok(());
        };
        let checkpoint = Checkpoint {
            phase: self.phase.to_string(),
            source_kind,
            cursor,
            batches_committed: self.report.batches_committed + 1,
            extra: self.extra(),
        };
        let run = self
            .run
            .as_ref()
            .ok_or_else(|| KnowledgeError::Invalid("the run already ended".into()))?;
        batch.checkpoint(run, &checkpoint, now_ms()).await?;
        batch.commit().await?;
        self.report.batches_committed += 1;
        self.writes_in_batch = 0;
        Ok(())
    }

    async fn maybe_commit(&mut self, source_kind: Option<SourceKind>) -> Result<()> {
        if self.writes_in_batch >= self.batch_size {
            self.commit_point(source_kind, None).await?;
        }
        Ok(())
    }

    /// A record as this run sees it: through the open batch when there is
    /// one, otherwise committed.
    async fn read_record(&mut self, knowledge_id: &str) -> Result<Option<KnowledgeRecord>> {
        match self.batch.as_mut() {
            Some(batch) => batch.record_unchecked(knowledge_id).await,
            None => self.store.record_unchecked(knowledge_id).await,
        }
    }

    /// Every record id in the store (committed) plus those this run wrote.
    async fn all_record_ids(&self) -> Result<BTreeSet<String>> {
        let mut ids = self.touched.clone();
        let mut after: Option<String> = None;
        loop {
            let page = self
                .store
                .records_unchecked(&RecordFilter {
                    after: after.clone(),
                    limit: RECORD_PAGE,
                    ..RecordFilter::default()
                })
                .await?;
            let full = page.len() >= RECORD_PAGE as usize;
            after = page.last().map(|record| record.knowledge_id.clone());
            ids.extend(page.into_iter().map(|record| record.knowledge_id));
            if !full || after.is_none() {
                break;
            }
        }
        Ok(ids)
    }

    fn skip(&mut self, kind: SourceKind, reason: &str) {
        self.report.kind_mut(kind).skipped += 1;
        *self
            .report
            .skipped_reasons
            .entry(reason.to_string())
            .or_default() += 1;
    }

    // ---- phase 2: extraction ----

    async fn extract_source(&mut self, source: &dyn Source) -> Result<()> {
        let kind = source.kind();
        self.phase = "extract";
        let mut cursor = self.store.cursor(kind).await?;
        loop {
            let page = source.page(cursor.as_ref(), self.batch_size).await?;
            let Some(last) = page.records.last() else {
                break;
            };
            let next = Cursor::after(last);
            for record in &page.records {
                if record.kind != kind {
                    self.skip(kind, "wrong_kind");
                    continue;
                }
                self.process(record).await?;
            }
            let batch = open_batch(self.store, &self.run_id, &mut self.batch).await?;
            batch.set_cursor(kind, &next, now_ms()).await?;
            self.commit_point(Some(kind), Some(next.clone())).await?;
            if page.next.is_none() {
                break;
            }
            cursor = Some(next);
        }
        Ok(())
    }

    /// Extract one source row and write what it means.
    async fn process(&mut self, source: &SourceRecord) -> Result<()> {
        let kind = source.kind;
        let source_ref = source.source_ref();
        self.report.kind_mut(kind).seen += 1;
        let prior = self.view.records_for(self.store, &source_ref).await?;
        let now = now_ms();
        let extraction = extract::extract(&self.project, source);
        {
            // What was seen, and what the source supersedes while it states
            // something (the settle phase applies the links).
            let links: &[String] = match &extraction {
                Extraction::Record(_) => source.supersedes.as_slice(),
                Extraction::Withdraw { .. } => &[],
            };
            let batch = open_batch(self.store, &self.run_id, &mut self.batch).await?;
            batch
                .mark_seen(kind, &source.id, &source.revision, now)
                .await?;
            batch
                .set_supersession_links(kind, &source.id, links)
                .await?;
            self.seen
                .entry(kind)
                .or_default()
                .insert(source.id.clone(), source.revision.clone());
        }
        match extraction {
            Extraction::Withdraw { reason, skip } => {
                self.skip(kind, skip);
                for knowledge_id in &prior {
                    self.detach(knowledge_id, &source_ref, reason, now).await?;
                }
            }
            Extraction::Record(candidate) => {
                let id = candidate.knowledge_id.clone();
                let own = source_ref.qualified();
                let existing = self.read_record_in_batch(&id).await?;
                let mut support = Support::of(source);
                if let Some(existing) = &existing {
                    if existing.source_ids.iter().any(|held| *held != own) {
                        // Other sources are not at hand: merge
                        // conservatively, and recompute exactly when this
                        // source replaces an older revision of itself.
                        support = Support::from_record(existing).merge(&support);
                        if existing.source_ids.iter().any(|held| *held == own) {
                            self.refresh.insert(id.clone());
                        }
                    }
                }
                let lineage = [LineageEntry {
                    knowledge_id: id.clone(),
                    source: source_ref.clone(),
                    source_revision: source.revision.clone(),
                    observed_at_ms: now,
                }];
                let applied = self.apply(&candidate, &support, &lineage, now).await?;
                self.view.record_added(&source_ref, &id, &source.revision);
                self.count(kind, &id, applied);

                // The source no longer states what it stated before.
                for old_id in prior.iter().filter(|old_id| **old_id != id) {
                    self.detach(old_id, &source_ref, InvalidationReason::SourceMissing, now)
                        .await?;
                }
            }
        }
        self.writes_in_batch += 1;
        Ok(())
    }

    async fn read_record_in_batch(
        &mut self,
        knowledge_id: &str,
    ) -> Result<Option<KnowledgeRecord>> {
        let batch = open_batch(self.store, &self.run_id, &mut self.batch).await?;
        batch.record_unchecked(knowledge_id).await
    }

    /// Upsert `candidate` with `support` and `lineage`, handling
    /// quarantine and staleness transitions.
    async fn apply(
        &mut self,
        candidate: &Candidate,
        support: &Support,
        lineage: &[LineageEntry],
        now: i64,
    ) -> Result<Applied> {
        let batch = open_batch(self.store, &self.run_id, &mut self.batch).await?;
        let id = candidate.knowledge_id.as_str();
        let existing = batch.record_unchecked(id).await?;
        let existing_status = existing.as_ref().map(|record| record.status);
        let mut candidate = candidate.clone();
        // Quarantine is sticky: text that once held a secret is never
        // restored automatically.
        if candidate.quarantine.is_none() && existing_status == Some(KnowledgeStatus::Quarantined) {
            candidate.quarantine = Some(
                existing
                    .as_ref()
                    .and_then(|record| record.status_reason.as_deref())
                    .and_then(QuarantineReason::parse)
                    .unwrap_or(QuarantineReason::SecretPattern),
            );
        }
        let desired_stale = support.anchors_stale;
        let status = if candidate.quarantine.is_some() {
            KnowledgeStatus::Quarantined
        } else if existing_status == Some(KnowledgeStatus::Stale) && desired_stale {
            KnowledgeStatus::Stale
        } else {
            KnowledgeStatus::Active
        };
        if status == KnowledgeStatus::Active && existing_status == Some(KnowledgeStatus::Stale) {
            // Clear first, so the upsert below computes eligibility for an
            // active record.
            batch.set_stale(id, false, now).await?;
        }
        let record = extract::build_record(
            &self.project,
            &candidate,
            support,
            status,
            existing.as_ref(),
            now,
        );
        let outcome = batch.upsert(&record, lineage).await?;
        let mut quarantined = false;
        if let Some(reason) = candidate.quarantine {
            if existing_status != Some(KnowledgeStatus::Quarantined) {
                batch
                    .append_event(
                        id,
                        KnowledgeEventKind::Quarantined,
                        Some(reason.as_str()),
                        now,
                    )
                    .await?;
                quarantined = true;
            }
        }
        let marked_stale = status == KnowledgeStatus::Active
            && desired_stale
            && batch.set_stale(id, true, now).await?;
        Ok(Applied {
            outcome,
            quarantined,
            marked_stale,
        })
    }

    fn count(&mut self, kind: SourceKind, knowledge_id: &str, applied: Applied) {
        let counts = self.report.kind_mut(kind);
        match applied.outcome {
            UpsertOutcome::Inserted => counts.created += 1,
            UpsertOutcome::Updated => counts.updated += 1,
            UpsertOutcome::Unchanged => counts.unchanged += 1,
        }
        if applied.quarantined {
            counts.quarantined += 1;
        }
        if applied.marked_stale {
            self.report.stale += 1;
        }
        if applied.outcome != UpsertOutcome::Unchanged
            || applied.quarantined
            || applied.marked_stale
        {
            self.touched.insert(knowledge_id.to_string());
        }
    }

    async fn detach(
        &mut self,
        knowledge_id: &str,
        source: &SourceRef,
        reason: InvalidationReason,
        now: i64,
    ) -> Result<()> {
        let batch = open_batch(self.store, &self.run_id, &mut self.batch).await?;
        let detached = invalidate::detach_source(batch, knowledge_id, source, reason, now).await?;
        self.view.record_removed(source, knowledge_id);
        match detached {
            Detached::NotHeld => {}
            Detached::Invalidated => {
                self.report.kind_mut(source.kind).invalidated += 1;
                self.refresh.remove(knowledge_id);
                self.touched.insert(knowledge_id.to_string());
            }
            Detached::AlreadyInvalidated => {
                self.refresh.remove(knowledge_id);
                self.touched.insert(knowledge_id.to_string());
            }
            Detached::Remaining => {
                self.refresh.insert(knowledge_id.to_string());
                self.touched.insert(knowledge_id.to_string());
            }
        }
        self.writes_in_batch += 1;
        Ok(())
    }

    // ---- phase 3: reconciliation ----

    async fn reconcile_source(&mut self, source: &dyn Source) -> Result<()> {
        let kind = source.kind();
        self.phase = "reconcile";
        let listed: BTreeMap<String, String> = source.revisions().await?.into_iter().collect();
        let lineage = self.view.by_kind(self.store, kind).await?;
        let mut seen = self.store.seen_by_kind(kind).await?;
        if let Some(handled) = self.seen.get(&kind) {
            seen.extend(
                handled
                    .iter()
                    .map(|(id, revision)| (id.clone(), revision.clone())),
            );
        }
        let mut changed: BTreeSet<String> = BTreeSet::new();
        let now = now_ms();
        // Listed ids the cursor did not deliver at their listed revision:
        // never seen (behind the cursor), or seen at another revision.
        for (source_id, revision) in &listed {
            if seen.get(source_id) != Some(revision) {
                changed.insert(source_id.clone());
            }
        }
        // Seen ids that are gone from the source.
        for source_id in seen.keys().filter(|id| !listed.contains_key(*id)) {
            let batch = open_batch(self.store, &self.run_id, &mut self.batch).await?;
            batch.forget_source(kind, source_id).await?;
            if let Some(handled) = self.seen.get_mut(&kind) {
                handled.remove(source_id);
            }
            self.writes_in_batch += 1;
            self.maybe_commit(Some(kind)).await?;
        }
        for (source_id, holders) in &lineage {
            let source_ref = SourceRef::new(kind, source_id.clone());
            match listed.get(source_id) {
                None => {
                    for knowledge_id in holders.keys() {
                        self.detach(
                            knowledge_id,
                            &source_ref,
                            InvalidationReason::SourceMissing,
                            now,
                        )
                        .await?;
                        self.maybe_commit(Some(kind)).await?;
                    }
                }
                Some(revision) => {
                    if holders.values().any(|held| held != revision) {
                        changed.insert(source_id.clone());
                    }
                }
            }
        }
        self.commit_point(Some(kind), None).await?;
        if changed.is_empty() {
            return Ok(());
        }
        // Changed without a cursor move: page again from the start and
        // extract those rows again.
        let mut cursor: Option<Cursor> = None;
        loop {
            let page = source.page(cursor.as_ref(), self.batch_size).await?;
            let Some(last) = page.records.last() else {
                break;
            };
            let next = Cursor::after(last);
            for record in &page.records {
                if record.kind == kind && changed.contains(&record.id) {
                    self.process(record).await?;
                }
            }
            self.commit_point(Some(kind), None).await?;
            if page.next.is_none() {
                break;
            }
            cursor = Some(next);
        }
        Ok(())
    }

    // ---- phase 4: settle supersession and conflicts ----

    async fn settle(&mut self) -> Result<()> {
        self.phase = "settle";
        let now = now_ms();

        // Supersession from the links, whatever order the sources came in.
        let pairs = open_batch(self.store, &self.run_id, &mut self.batch)
            .await?
            .supersession_pairs()
            .await?;
        let mut superseded: BTreeSet<String> = BTreeSet::new();
        let mut wanted: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (old, new) in &pairs {
            superseded.insert(old.clone());
            wanted.entry(new.clone()).or_default().push(old.clone());
            let batch = open_batch(self.store, &self.run_id, &mut self.batch).await?;
            let changed = invalidate::supersede(batch, std::slice::from_ref(old), new, now).await?;
            if !changed.is_empty() {
                self.report.superseded += changed.len() as u64;
                self.touched.insert(new.clone());
                self.touched.extend(changed);
                self.writes_in_batch += 1;
                self.maybe_commit(None).await?;
            }
        }

        // Supersession whose link or superseding record went.
        let ended = open_batch(self.store, &self.run_id, &mut self.batch)
            .await?
            .superseded_ids()
            .await?;
        for id in ended.iter().filter(|id| !superseded.contains(*id)) {
            let batch = open_batch(self.store, &self.run_id, &mut self.batch).await?;
            if batch.clear_superseded(id, now).await? {
                self.report.supersession_cleared += 1;
                self.refresh.insert(id.clone());
                self.touched.insert(id.clone());
                self.writes_in_batch += 1;
                self.maybe_commit(None).await?;
            }
        }
        let listing = open_batch(self.store, &self.run_id, &mut self.batch)
            .await?
            .superseding_ids()
            .await?;
        for id in listing.iter().filter(|id| !wanted.contains_key(*id)) {
            let batch = open_batch(self.store, &self.run_id, &mut self.batch).await?;
            if batch.set_supersedes(id, Vec::new(), now).await? {
                self.touched.insert(id.clone());
                self.writes_in_batch += 1;
                self.maybe_commit(None).await?;
            }
        }
        for (id, olds) in wanted {
            let batch = open_batch(self.store, &self.run_id, &mut self.batch).await?;
            if batch.set_supersedes(&id, olds, now).await? {
                self.touched.insert(id);
                self.writes_in_batch += 1;
                self.maybe_commit(None).await?;
            }
        }

        // Open conflicts with a side that no longer counts.
        let open = open_batch(self.store, &self.run_id, &mut self.batch)
            .await?
            .open_conflicts()
            .await?;
        for found in open {
            let batch = open_batch(self.store, &self.run_id, &mut self.batch).await?;
            let mut resolution: Option<&'static str> = None;
            let mut sides: Vec<String> = Vec::new();
            for side in [&found.knowledge_a, &found.knowledge_b] {
                match batch.record_unchecked(side).await? {
                    None => resolution = Some(RESOLUTION_SIDE_INVALIDATED),
                    Some(record) if record.status == KnowledgeStatus::Invalidated => {
                        resolution = Some(RESOLUTION_SIDE_INVALIDATED);
                    }
                    Some(record) => {
                        // Only a supersession this settle applied counts:
                        // its superseding record is verified and active.
                        if resolution.is_none()
                            && record.is_superseded()
                            && superseded.contains(&record.knowledge_id)
                        {
                            resolution = Some(RESOLUTION_SIDE_SUPERSEDED);
                        }
                        sides.push(record.knowledge_id);
                    }
                }
            }
            let Some(resolution) = resolution else {
                continue;
            };
            batch
                .resolve_conflict(&found.conflict_id, resolution, now)
                .await?;
            self.report.conflicts_auto_resolved += 1;
            for side in sides {
                self.refresh.insert(side.clone());
                self.touched.insert(side);
            }
            self.writes_in_batch += 1;
            self.maybe_commit(None).await?;
        }
        self.commit_point(None, None).await
    }

    // ---- phase 5: refresh ----

    async fn refresh_records(&mut self, sources: &[Box<dyn Source>]) -> Result<()> {
        self.phase = "refresh";
        let mut ids = self.refresh.clone();
        if self.options.refresh_all {
            ids.extend(self.all_record_ids().await?);
        }
        if ids.is_empty() {
            return Ok(());
        }
        let mut plans: Vec<(String, Vec<(SourceRef, String)>)> = Vec::new();
        let mut wanted: BTreeMap<SourceKind, BTreeSet<String>> = BTreeMap::new();
        for id in &ids {
            let Some(record) = self.read_record(id).await? else {
                continue;
            };
            if record.status == KnowledgeStatus::Invalidated {
                continue;
            }
            let pairs: Vec<(SourceRef, String)> = record
                .source_ids
                .iter()
                .zip(record.source_revisions.iter())
                .filter_map(|(qualified, revision)| {
                    SourceRef::parse_qualified(qualified).map(|source| (source, revision.clone()))
                })
                .collect();
            if pairs.is_empty() {
                continue;
            }
            for (source, _) in &pairs {
                wanted
                    .entry(source.kind)
                    .or_default()
                    .insert(source.id.clone());
            }
            plans.push((id.clone(), pairs));
        }

        let mut found: BTreeMap<SourceRef, SourceRecord> = BTreeMap::new();
        for source in sources {
            let kind = source.kind();
            let Some(want) = wanted.get(&kind) else {
                continue;
            };
            let mut cursor: Option<Cursor> = None;
            loop {
                let page = source.page(cursor.as_ref(), self.batch_size).await?;
                let Some(last) = page.records.last() else {
                    break;
                };
                let next = Cursor::after(last);
                let more = page.next.is_some();
                for record in page.records {
                    if record.kind == kind && want.contains(&record.id) {
                        found.insert(record.source_ref(), record);
                    }
                }
                if !more {
                    break;
                }
                cursor = Some(next);
            }
        }

        for (id, pairs) in plans {
            let support_rows: Vec<&SourceRecord> = pairs
                .iter()
                .filter_map(|(source, revision)| {
                    found.get(source).filter(|row| row.revision == *revision)
                })
                .collect();
            // A source moved since: the next run reconciles it; the record
            // keeps its conservative state until then.
            if support_rows.len() != pairs.len() {
                continue;
            }
            let mut candidate: Option<Candidate> = None;
            let mut support: Option<Support> = None;
            let mut usable = true;
            for row in &support_rows {
                match extract::extract(&self.project, row) {
                    Extraction::Record(found_candidate) if found_candidate.knowledge_id == id => {
                        support = Some(match support {
                            None => Support::of(row),
                            Some(merged) => merged.merge(&Support::of(row)),
                        });
                        candidate = Some(match candidate {
                            None => found_candidate,
                            Some(mut merged) => {
                                merged.quarantine =
                                    merged.quarantine.or(found_candidate.quarantine);
                                merged
                            }
                        });
                    }
                    _ => {
                        usable = false;
                        break;
                    }
                }
            }
            let (true, Some(candidate), Some(support)) = (usable, candidate, support) else {
                continue;
            };
            let kind = support_rows
                .first()
                .map_or(SourceKind::Memory, |row| row.kind);
            let now = now_ms();
            let lineage: Vec<LineageEntry> = pairs
                .iter()
                .map(|(source, revision)| LineageEntry {
                    knowledge_id: id.clone(),
                    source: source.clone(),
                    source_revision: revision.clone(),
                    observed_at_ms: now,
                })
                .collect();
            let applied = self.apply(&candidate, &support, &lineage, now).await?;
            if applied.outcome == UpsertOutcome::Updated {
                self.report.refreshed += 1;
            }
            if applied.quarantined {
                self.report.kind_mut(kind).quarantined += 1;
            }
            if applied.marked_stale {
                self.report.stale += 1;
            }
            if applied.outcome != UpsertOutcome::Unchanged
                || applied.quarantined
                || applied.marked_stale
            {
                self.touched.insert(id.clone());
            }
            self.refresh.remove(&id);
            self.writes_in_batch += 1;
            self.maybe_commit(None).await?;
        }
        self.commit_point(None, None).await
    }

    // ---- phase 6: analysis ----

    async fn analyse(&mut self) -> Result<()> {
        self.phase = "analyse";
        if self.touched.is_empty() {
            return Ok(());
        }
        let mut live: BTreeMap<String, Live> = BTreeMap::new();
        let mut after: Option<String> = None;
        loop {
            let page = self
                .store
                .records_unchecked(&RecordFilter {
                    after: after.clone(),
                    limit: RECORD_PAGE,
                    ..RecordFilter::default()
                })
                .await?;
            let full = page.len() >= RECORD_PAGE as usize;
            after = page.last().map(|record| record.knowledge_id.clone());
            for record in &page {
                if let Some(entry) = Live::of(record) {
                    live.insert(entry.id.clone(), entry);
                }
            }
            if !full || after.is_none() {
                break;
            }
        }
        // What this run wrote, as the run sees it (in a dry run the store
        // has not committed it).
        let touched: Vec<String> = self.touched.iter().cloned().collect();
        for id in &touched {
            match self.read_record(id).await?.as_ref().and_then(Live::of) {
                Some(entry) => {
                    live.insert(id.clone(), entry);
                }
                None => {
                    live.remove(id);
                }
            }
        }
        // A pair with an open conflict, or one a person resolved, is not
        // opened again; one the engine resolved (a side was invalidated or
        // superseded) may be, now that both sides count again.
        let mut known: BTreeSet<(String, String)> = self
            .store
            .conflicts_unchecked(None)
            .await?
            .into_iter()
            .filter(|conflict| {
                conflict.state == ConflictState::Open
                    || !is_automatic_resolution(conflict.resolution.as_deref())
            })
            .map(|conflict| (conflict.knowledge_a, conflict.knowledge_b))
            .collect();

        let cap = self
            .options
            .max_comparisons
            .unwrap_or(dedup::DEFAULT_MAX_COMPARISONS);
        let mut comparisons: u64 = 0;
        let mut truncated = false;
        let mut findings: Vec<Finding> = Vec::new();
        'subjects: for subject in touched.iter().filter_map(|id| live.get(id)) {
            for other in live.values() {
                if other.id == subject.id
                    || (self.touched.contains(&other.id) && other.id < subject.id)
                {
                    continue;
                }
                if comparisons >= cap {
                    truncated = true;
                    break 'subjects;
                }
                comparisons += 1;
                if other.knowledge_type == subject.knowledge_type {
                    if let Some(similarity) =
                        dedup::near_duplicate_tokens(&subject.tokens, &other.tokens)
                    {
                        findings.push(Finding::NearDuplicate(
                            subject.id.clone(),
                            other.id.clone(),
                            similarity,
                        ));
                    }
                }
                if conflict::compatible(subject.knowledge_type, other.knowledge_type)
                    && conflict::contradicts(&subject.directives, &other.directives)
                {
                    let pair = ordered(&subject.id, &other.id);
                    if known.insert(pair.clone()) {
                        findings.push(Finding::Conflict(pair.0, pair.1));
                    }
                }
            }
        }
        self.report.comparisons += comparisons;
        self.report.analysis_truncated |= truncated;

        for finding in findings {
            let now = now_ms();
            let batch = open_batch(self.store, &self.run_id, &mut self.batch).await?;
            match finding {
                Finding::NearDuplicate(a, b, similarity) => {
                    if batch.link_near_duplicate(&a, &b, similarity, now).await? {
                        self.report.near_duplicates_linked += 1;
                    }
                }
                Finding::Conflict(a, b) => {
                    batch
                        .open_conflict(&a, &b, conflict::CONFLICT_REASON, now)
                        .await?;
                    self.report.conflicts_opened += 1;
                }
            }
            self.writes_in_batch += 1;
            self.maybe_commit(None).await?;
        }
        self.commit_point(None, None).await
    }
}

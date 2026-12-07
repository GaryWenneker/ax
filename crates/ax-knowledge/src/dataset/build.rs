//! The dataset build (spec §5.2, P07 decisions 6 to 9, step H).
//!
//! [`build_dataset`] runs under the project's build lock
//! (`ReflectionStore::begin_build` / `finish_build`), so a project has at
//! most one build at a time:
//!
//! 1. **Snapshot**: one read transaction of the knowledge store
//!    (`super::regenerate::snapshot_view`): the events after the cursor and
//!    every record, conflict, near-duplicate link and supersession pair,
//!    the schema version and the event seq high-water mark, as a
//!    [`KnowledgeView`].
//!    The plan, the view and the seq the manifest records all describe the
//!    same state (P07-R06-F03), and the read takes no write lock and no
//!    quota check (F14).
//! 2. **Regenerate** (`super::regenerate`): the feed invalidates the
//!    reflections whose evidence changed, reconciliation invalidates every
//!    stored reflection whose evidence no longer holds in the view (F01),
//!    and the datasets holding any of them are revoked and their items
//!    deleted. Then, under the lock: the items of revoked datasets that are
//!    still on disk, temporary directories and dataset directories that no
//!    recorded dataset owns (F04) are removed, and invalidated and rejected
//!    rows older than the knowledge store's `invalidatedRetentionDays` that
//!    no built dataset lists are deleted (F12).
//! 3. **Generate**: the local template generator
//!    (`reflection::generate::default_generator`) twice, once under the
//!    build seed and once under the held-out seed, so held-out questions
//!    have their own seed (plan decision 6). No model, no network.
//! 4. **Validate** both sets in batch (`reflection::validate`) against the
//!    view, with the template words and the fixed answers
//!    ([`fixed_answer_forms`]). An id the store holds as invalidated is
//!    judged like any other (F02): when its evidence holds again it is
//!    valid and replaces the invalidated row.
//! 5. **Cap** the distinct accepted ids at `maxReflectionsPerBuild`,
//!    keeping the lowest ids. The cap is a documented cut, not a refusal
//!    (F10): the report records `capped` and the cap, and the outcome
//!    carries a warning.
//! 6. **Partition** (`super::partition`) every accepted variant under both
//!    seeds. A group drawn into `held_out` keeps the held-out seed's
//!    variants; any other group keeps the build seed's variants. All
//!    variants of one piece of evidence share a group, and every question
//!    of every variant joined the grouping, so the kept items form a
//!    refinement of the drawn groups: no group and no question crosses a
//!    partition. The kept items' `group_id`s are recomputed on the final
//!    split, so the leakage check recomputes them exactly. A group that
//!    holds an evidence-free item is evaluation-only: `held_out` or `test`,
//!    never `train` or `validation` (P07-C01-F02). With
//!    `heldOutPercent` 0 (only reachable through the API; the config
//!    refuses it) there is no held-out partition and the outcome carries a
//!    warning (F18).
//! 7. **Leakage check** (`super::leakage`); the build fails and writes
//!    nothing when it is not clean.
//! 8. **Manifest and write**: `build_manifest`, then, in one
//!    reflections-store transaction, the items (upserted valid), the
//!    rejections (upserted rejected, except over a row that is invalidated
//!    or that a `built` dataset lists (F19), and except ids accepted under
//!    the other seed), `record_dataset`, and the atomic `write_dataset`,
//!    which runs before the commit (a crash between the two leaves an
//!    orphan directory, which the next build's sweep removes). A dataset
//!    whose version is already recorded is `unchanged`: nothing is written.
//! 9. **Report** ([`super::report`]), stored in the build summary.
//!
//! A dry run computes all of it and writes nothing: no rows, no files, no
//! cursor, no sweep (regeneration is planned only). The transfer rule
//! (`crate::transfer`) is asked for every record and must deny;
//! `may_transfer` is recorded false.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::canonical::normalise_statement;
use crate::config::DatasetLimits;
use crate::dataset::leakage::{check as check_leakage, LeakageReport};
use crate::dataset::manifest::{
    build_manifest, dataset_exists, read_manifest, remove_orphan_dirs, remove_temp_dirs,
    write_dataset, DatasetConfiguration, DatasetManifest, ManifestHeader,
};
use crate::dataset::partition::{group_ids, partition_reflections, PartitionOptions};
use crate::dataset::regenerate::{
    apply_regeneration, delete_revoked_items, plan_with_view, purge_expired_reflections,
    snapshot_view, RegenerationReport,
};
use crate::dataset::report::{quality_report, QualityReport, ReportInputs, StepReport};
use crate::error::{KnowledgeError, Result};
use crate::model::RunState;
use crate::reflection::generate::templates::{answer_key, render, variants};
use crate::reflection::generate::{default_generator, TEMPLATE_WORDS};
use crate::reflection::model::{
    content_hash, AnswerKind, DatasetState, Partition, Reflection, ReflectionCategory,
    ReflectionStatus,
};
use crate::reflection::store::ReflectionStore;
use crate::reflection::validate::{
    validate_batch, RejectReason, ValidateOptions, EVIDENCE_ID_PLACEHOLDER,
};
use crate::reflection::{require_permitted, seeded_u64, Generator, KnowledgeView};
use crate::store::{KnowledgeStore, UpsertOutcome};
use crate::transfer::{may_transfer, Decision, TransferPurpose};

/// The build seed when the caller names none.
pub const DEFAULT_SEED: u64 = 0;
/// Hash domain of the default held-out seed.
pub const HELD_OUT_SEED_DOMAIN: &str = "dataset/held_out_seed";

/// The held-out seed derived from `seed` when none is given: a fixed hash
/// domain, so it is reproducible and differs from the build seed. Recorded
/// in the manifest.
pub fn default_held_out_seed(seed: u64) -> u64 {
    seeded_u64(seed, HELD_OUT_SEED_DOMAIN, "held_out_seed")
}

/// How to build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuildOptions {
    pub seed: u64,
    /// `None`: [`default_held_out_seed`] of `seed`.
    pub held_out_seed: Option<u64>,
    /// Compute everything, write nothing.
    pub dry_run: bool,
    /// Stamped on every reflection and the manifest; not part of any hash.
    pub created_at_ms: i64,
    pub limits: DatasetLimits,
}

impl BuildOptions {
    /// A real build with the default held-out seed.
    pub fn new(seed: u64, created_at_ms: i64, limits: DatasetLimits) -> Self {
        Self {
            seed,
            held_out_seed: None,
            dry_run: false,
            created_at_ms,
            limits,
        }
    }

    /// The held-out seed in force.
    pub fn held_out_seed(&self) -> u64 {
        self.held_out_seed
            .unwrap_or_else(|| default_held_out_seed(self.seed))
    }
}

/// What a build did (or, for a dry run, would do).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuildStatus {
    /// A new dataset was written.
    Built,
    /// The dataset these inputs give is already recorded; nothing written.
    Unchanged,
    /// No reflection was accepted; no dataset.
    Empty,
}

impl BuildStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            BuildStatus::Built => "built",
            BuildStatus::Unchanged => "unchanged",
            BuildStatus::Empty => "empty",
        }
    }
}

/// Rows a build wrote to the reflections store.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowCounts {
    pub inserted: u64,
    pub updated: u64,
    pub unchanged: u64,
    /// Rejected reflections stored.
    pub rejected: u64,
}

impl RowCounts {
    fn add(&mut self, outcome: UpsertOutcome) {
        match outcome {
            UpsertOutcome::Inserted => self.inserted += 1,
            UpsertOutcome::Updated => self.updated += 1,
            UpsertOutcome::Unchanged => self.unchanged += 1,
        }
    }
}

/// The result of [`build_dataset`]. Ids, counts and reasons only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildOutcome {
    pub build_id: String,
    pub dry_run: bool,
    pub status: BuildStatus,
    /// Whether anything was written (never for a dry run or `unchanged`).
    pub written: bool,
    /// The dataset version these inputs give, when there are items.
    pub dataset_version: Option<String>,
    /// The state the dataset was already recorded with (`unchanged`).
    pub existing_state: Option<DatasetState>,
    /// The dataset directory; left out of the build summary and of remote
    /// answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dataset_dir: Option<String>,
    #[serde(with = "crate::reflection::model::seed_text")]
    pub seed: u64,
    #[serde(with = "crate::reflection::model::seed_text")]
    pub held_out_seed: u64,
    pub generator_revision: String,
    pub knowledge_event_seq: i64,
    pub rows: RowCounts,
    /// Builds a crashed process left running, closed as failed.
    pub interrupted_builds: Vec<String>,
    pub regeneration: RegenerationReport,
    pub report: QualityReport,
    /// Always false.
    pub may_transfer: bool,
    /// Why the transfer rule denies (it always does).
    pub transfer_denied: String,
    /// What the build did not do as configured: the cap cut accepted
    /// reflections (F10), or there is no held-out partition (F18). Text
    /// written here, never source text.
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// A failed build: the error, and the summary recorded for it (counts and
/// ids only).
struct Failure {
    error: KnowledgeError,
    summary: serde_json::Value,
}

impl From<KnowledgeError> for Failure {
    fn from(error: KnowledgeError) -> Self {
        let summary = serde_json::json!({ "error": error.code() });
        Self { error, summary }
    }
}

type Step<T> = std::result::Result<T, Failure>;

/// The fixed abstention and contradiction answers in the form validation
/// compares (P07-R02/R03 integration): every answer template of an
/// abstain or contradiction category rendered with every placeholder set
/// to [`EVIDENCE_ID_PLACEHOLDER`], normalised, sorted and deduplicated.
pub fn fixed_answer_forms() -> Vec<String> {
    let values = [
        ("id", EVIDENCE_ID_PLACEHOLDER),
        ("first", EVIDENCE_ID_PLACEHOLDER),
        ("second", EVIDENCE_ID_PLACEHOLDER),
        ("old_id", EVIDENCE_ID_PLACEHOLDER),
    ];
    let mut out = BTreeSet::new();
    for category in ReflectionCategory::ALL {
        if category.answer_kind() == AnswerKind::Answer {
            continue;
        }
        for template in variants(&answer_key(*category)) {
            out.insert(normalise_statement(&render(template, &values)));
        }
    }
    out.into_iter().collect()
}

/// The knowledge view of `store` at one point in time: every record,
/// conflict, near-duplicate link and supersession pair and the schema
/// version, read in one read transaction
/// (`KnowledgeStore::read_snapshot_unchecked`, one query per table), with
/// `knowledge_event_seq` as the last event seq it reflects. Unchecked
/// reads: the view never leaves the build. A build itself takes the view
/// and the event feed from one snapshot (`super::regenerate::snapshot_view`).
pub async fn load_view(store: &KnowledgeStore, knowledge_event_seq: i64) -> Result<KnowledgeView> {
    // `i64::MAX`: no event is after it, so no event is read.
    let snapshot = store.read_snapshot_unchecked(i64::MAX).await?;
    Ok(KnowledgeView::new(
        store.project().key.clone(),
        snapshot.schema_version,
        knowledge_event_seq,
        snapshot.records,
        snapshot.conflicts,
        snapshot.near_duplicates,
        snapshot.supersession_pairs,
    ))
}

/// Ask the transfer rule about every record of the view for external
/// training. It must deny each; an `Allowed` answer is refused here with
/// `prohibited` (fail closed). Returns the denial reason.
fn transfer_denied(view: &KnowledgeView) -> Result<String> {
    let mut reason: Option<String> = None;
    for record in view.records() {
        match may_transfer(record, TransferPurpose::ExternalTraining) {
            Decision::Allowed => {
                return Err(KnowledgeError::Prohibited(
                    "the transfer rule allowed external training; datasets never leave the machine"
                        .into(),
                ))
            }
            Decision::Denied { reason: denied } => {
                if reason.is_none() {
                    reason = Some(denied);
                }
            }
        }
    }
    Ok(reason.unwrap_or_else(|| {
        "external training of learned knowledge is not permitted: external transfer is closed in this release".into()
    }))
}

/// The accepted variants of one reflection id.
#[derive(Debug, Default)]
struct Variants {
    /// Under the build seed.
    main: Option<Reflection>,
    /// Under the held-out seed.
    held: Option<Reflection>,
}

/// What the cap and the seed selection produced.
struct Selection {
    split: BTreeMap<Partition, Vec<Reflection>>,
    accepted: u64,
    capped: u64,
    dropped_other_seed: u64,
}

/// Steps 5 and 6 of the module documentation. Pure.
fn select(
    main: Vec<Reflection>,
    held: Vec<Reflection>,
    view: &KnowledgeView,
    options: &PartitionOptions,
    max_reflections: u64,
) -> Selection {
    let mut by_id: BTreeMap<String, Variants> = BTreeMap::new();
    for reflection in main {
        let entry = by_id.entry(reflection.reflection_id.clone()).or_default();
        if entry.main.is_none() {
            entry.main = Some(reflection);
        }
    }
    for reflection in held {
        let entry = by_id.entry(reflection.reflection_id.clone()).or_default();
        if entry.held.is_none() {
            entry.held = Some(reflection);
        }
    }
    let accepted = by_id.len() as u64;
    let cap = usize::try_from(max_reflections).unwrap_or(usize::MAX);
    let capped = by_id.len().saturating_sub(cap) as u64;
    if by_id.len() > cap {
        by_id = by_id.into_iter().take(cap).collect();
    }

    let representatives: Vec<Reflection> = by_id
        .values()
        .filter_map(|variants| variants.main.clone().or_else(|| variants.held.clone()))
        .collect();
    let drawn = partition_reflections(representatives, view, options);
    let mut chosen: Vec<(Partition, Reflection)> = Vec::new();
    let mut dropped_other_seed: u64 = 0;
    for (partition, list) in &drawn {
        for representative in list {
            let Some(variants) = by_id.get(&representative.reflection_id) else {
                continue;
            };
            let pick = if *partition == Partition::HeldOut {
                &variants.held
            } else {
                &variants.main
            };
            match pick {
                Some(reflection) => chosen.push((*partition, reflection.clone())),
                None => dropped_other_seed += 1,
            }
        }
    }
    let groups = {
        let refs: Vec<&Reflection> = chosen.iter().map(|(_, reflection)| reflection).collect();
        group_ids(&refs, view)
    };
    let mut split: BTreeMap<Partition, Vec<Reflection>> = BTreeMap::new();
    for ((partition, mut reflection), group) in chosen.into_iter().zip(groups) {
        reflection.group_id = Some(group);
        reflection.content_hash = content_hash(&reflection);
        split.entry(partition).or_default().push(reflection);
    }
    for list in split.values_mut() {
        list.sort_by(|a, b| a.reflection_id.cmp(&b.reflection_id));
    }
    Selection {
        split,
        accepted,
        capped,
        dropped_other_seed,
    }
}

/// What step 8 produced.
struct Written {
    leakage: LeakageReport,
    manifest: Option<DatasetManifest>,
    status: BuildStatus,
    existing_state: Option<DatasetState>,
    written: bool,
    rows: RowCounts,
    dataset_dir: Option<String>,
    steps: Vec<StepReport>,
}

/// Steps 7 and 8 of the module documentation: the leakage check first (a
/// failure writes nothing), then the manifest, then (unless `dry_run` or
/// the dataset is already recorded) every write in one transaction.
async fn seal_and_write(
    reflections: &ReflectionStore,
    view: &KnowledgeView,
    split: &BTreeMap<Partition, Vec<Reflection>>,
    rejected: &[Reflection],
    header: &ManifestHeader,
    dry_run: bool,
    at_ms: i64,
) -> Step<Written> {
    let mut steps = Vec::new();
    let clock = Instant::now();
    let item_count: usize = split.values().map(Vec::len).sum();
    let leakage = check_leakage(split, view);
    steps.push(StepReport::since(
        "leakage",
        clock,
        item_count as u64,
        leakage.groups,
    ));
    if !leakage.ok() {
        let error = KnowledgeError::Invalid(format!(
            "the split failed the leakage check ({} group crossings, {} held-out overlaps, {} duplicate questions, {} duplicate reflections, {} group id mismatches); no dataset was written",
            leakage.crossings.len(),
            leakage.held_out_overlaps.len(),
            leakage.duplicate_questions.len(),
            leakage.duplicate_reflections.len(),
            leakage.group_id_mismatches.len()
        ));
        let summary = serde_json::json!({
            "error": error.code(),
            "reason": "leakage",
            "leakage": leakage,
        });
        return Err(Failure { error, summary });
    }

    let clock = Instant::now();
    let manifest = if item_count == 0 {
        None
    } else {
        Some(build_manifest(header, split)?)
    };
    let existing_state = match &manifest {
        Some(manifest) => reflections
            .dataset_state(&manifest.dataset_version)
            .await?
            .map(|row| row.state),
        None => None,
    };
    let status = match (&manifest, existing_state) {
        (None, _) => BuildStatus::Empty,
        (Some(_), Some(_)) => BuildStatus::Unchanged,
        (Some(_), None) => BuildStatus::Built,
    };
    steps.push(StepReport::since(
        "manifest",
        clock,
        item_count as u64,
        manifest.as_ref().map_or(0, |m| m.item_count),
    ));
    let mut written = Written {
        leakage,
        manifest,
        status,
        existing_state,
        written: false,
        rows: RowCounts::default(),
        dataset_dir: None,
        steps,
    };
    if dry_run || status == BuildStatus::Unchanged {
        return Ok(written);
    }

    let clock = Instant::now();
    let mut batch = reflections.batch().await?;
    for list in split.values() {
        for reflection in list {
            written.rows.add(batch.upsert(reflection).await?);
        }
    }
    // A rejection never replaces an invalidated row (it keeps no text and
    // its evidence may come back, F02) nor a row a `built` dataset lists
    // (F19: the dataset's own items file holds its text; the row stays the
    // valid record of what the dataset holds). Ids only, one query each
    // (F12).
    let invalidated = batch.ids_with_status(ReflectionStatus::Invalidated).await?;
    let in_built = batch.ids_in_built_datasets().await?;
    for reflection in rejected {
        if invalidated.contains(&reflection.reflection_id)
            || in_built.contains(&reflection.reflection_id)
        {
            continue;
        }
        batch.upsert(reflection).await?;
        written.rows.rejected += 1;
    }
    if let Some(manifest) = &written.manifest {
        let items: Vec<(String, Partition)> = split
            .iter()
            .flat_map(|(partition, list)| {
                list.iter()
                    .map(move |reflection| (reflection.reflection_id.clone(), *partition))
            })
            .collect();
        batch
            .record_dataset(&manifest.dataset_version, &items, at_ms)
            .await?;
        let datasets_dir = reflections.datasets_dir();
        let dir = if dataset_exists(&datasets_dir, &manifest.dataset_version) {
            // Written by a build whose commit failed: the same version is
            // the same content, so verify it and record it.
            read_manifest(&datasets_dir, &manifest.dataset_version)?;
            datasets_dir.join(&manifest.dataset_version)
        } else {
            write_dataset(&datasets_dir, manifest, split)?
        };
        written.dataset_dir = Some(dir.to_string_lossy().into_owned());
    }
    batch.commit().await?;
    written.written = true;
    written.steps.push(StepReport::since(
        "write",
        clock,
        item_count as u64 + rejected.len() as u64,
        written.rows.inserted
            + written.rows.updated
            + written.rows.unchanged
            + written.rows.rejected,
    ));
    Ok(written)
}

/// Build a dataset of `reflections`'s project from `knowledge` (module
/// documentation). `busy` when another build holds the lock; `invalid` when
/// the split fails the leakage check (nothing is written then).
pub async fn build_dataset(
    knowledge: &KnowledgeStore,
    reflections: &ReflectionStore,
    options: BuildOptions,
) -> Result<BuildOutcome> {
    if knowledge.project().key != reflections.project().key {
        return Err(KnowledgeError::Invalid(
            "the knowledge and reflections stores belong to different projects".into(),
        ));
    }
    let handle = reflections
        .begin_build(options.dry_run, options.seed)
        .await?;
    let build_id = handle.build_id.clone();
    let interrupted = handle.interrupted_builds.clone();
    match run_build(knowledge, reflections, &options, &build_id).await {
        Ok(mut outcome) => {
            outcome.interrupted_builds = interrupted;
            let mut summary = serde_json::to_value(&outcome)?;
            if let Some(object) = summary.as_object_mut() {
                object.remove("dataset_dir");
            }
            reflections
                .finish_build(
                    handle,
                    RunState::Finished,
                    Some(outcome.knowledge_event_seq),
                    outcome.dataset_version.as_deref(),
                    &summary,
                )
                .await?;
            Ok(outcome)
        }
        Err(failure) => {
            // The build's own error wins over a failure to record it.
            let _ = reflections
                .finish_build(handle, RunState::Failed, None, None, &failure.summary)
                .await;
            Err(failure.error)
        }
    }
}

async fn run_build(
    knowledge: &KnowledgeStore,
    reflections: &ReflectionStore,
    options: &BuildOptions,
    build_id: &str,
) -> Step<BuildOutcome> {
    let dry_run = options.dry_run;
    let held_out_seed = options.held_out_seed();
    let mut steps = Vec::new();

    // 1. One snapshot: the view and the event feed. The transfer rule.
    let clock = Instant::now();
    let (view, feed) = snapshot_view(knowledge, reflections).await?;
    let transfer = transfer_denied(&view)?;
    let view_step = StepReport::since(
        "load_view",
        clock,
        view.record_count() as u64,
        view.record_count() as u64,
    );

    // 2. Regenerate: feed, reconciliation, revocation; then the sweeps and
    // retention.
    let clock = Instant::now();
    let plan = plan_with_view(reflections, &feed, &view).await?;
    let regeneration = if dry_run {
        plan.dry_run_report()
    } else {
        let mut report = apply_regeneration(reflections, &plan, options.created_at_ms).await?;
        delete_revoked_items(reflections).await?;
        let datasets_dir = reflections.datasets_dir();
        remove_temp_dirs(&datasets_dir)?;
        let recorded: BTreeSet<String> = reflections
            .datasets(None)
            .await?
            .into_iter()
            .map(|row| row.dataset_version)
            .collect();
        report.orphan_dirs_removed = remove_orphan_dirs(&datasets_dir, &recorded)?;
        let cutoff = options
            .created_at_ms
            .saturating_sub(knowledge.limits().retention_ms());
        report.reflections_purged = purge_expired_reflections(reflections, cutoff).await?;
        report
    };
    steps.push(StepReport::since(
        "regenerate",
        clock,
        plan.events_read + plan.reflections_reconciled,
        regeneration.reflections_invalidated,
    ));
    steps.push(view_step);

    // 3. Generate under both seeds.
    let clock = Instant::now();
    let generator = default_generator(options.created_at_ms);
    require_permitted(&generator)?;
    let main = generator.generate(&view, options.seed)?;
    let held = generator.generate(&view, held_out_seed)?;
    let candidates = main.len() as u64;
    let candidates_held = held.len() as u64;
    steps.push(StepReport::since(
        "generate",
        clock,
        view.record_count() as u64,
        candidates + candidates_held,
    ));

    // 4. Validate.
    let clock = Instant::now();
    let fixed = fixed_answer_forms();
    let fixed_refs: Vec<&str> = fixed.iter().map(String::as_str).collect();
    let validate_options = ValidateOptions::new(TEMPLATE_WORDS, &fixed_refs);
    let main_outcome = validate_batch(main, &view, validate_options);
    let held_outcome = validate_batch(held, &view, validate_options);
    // P07-R06-F11: the rejections per reason and category, for the report.
    let tally =
        crate::dataset::report::RejectionTally::new(&main_outcome.rejected, &held_outcome.rejected);
    let mut reject_counts: BTreeMap<RejectReason, u64> = main_outcome.reject_counts();
    for (reason, count) in held_outcome.reject_counts() {
        *reject_counts.entry(reason).or_insert(0) += count;
    }
    let accepted_ids: BTreeSet<String> = main_outcome
        .accepted
        .iter()
        .chain(held_outcome.accepted.iter())
        .map(|reflection| reflection.reflection_id.clone())
        .collect();
    // Rejections to store: one per id (the build seed's first), never for
    // an id accepted under either seed; `seal_and_write` also skips ids
    // whose stored row is invalidated or listed by a built dataset.
    let mut rejected: BTreeMap<String, Reflection> = BTreeMap::new();
    for rejection in main_outcome
        .rejected
        .into_iter()
        .chain(held_outcome.rejected)
    {
        // `malformed` records fail the store's own invariants and cannot
        // be stored at all.
        if rejection.reason == RejectReason::Malformed
            || accepted_ids.contains(&rejection.reflection.reflection_id)
        {
            continue;
        }
        rejected
            .entry(rejection.reflection.reflection_id.clone())
            .or_insert(rejection.reflection);
    }
    let rejected: Vec<Reflection> = rejected.into_values().collect();
    steps.push(StepReport::since(
        "validate",
        clock,
        candidates + candidates_held,
        accepted_ids.len() as u64,
    ));

    // 5 and 6. Cap, partition, choose the seed's variant.
    let clock = Instant::now();
    let partition_options = PartitionOptions {
        seed: options.seed,
        held_out_seed,
        limits: options.limits,
    };
    let selection = select(
        main_outcome.accepted,
        held_outcome.accepted,
        &view,
        &partition_options,
        options.limits.max_reflections_per_build,
    );
    let item_count: u64 = selection.split.values().map(|list| list.len() as u64).sum();
    steps.push(StepReport::since(
        "partition",
        clock,
        selection.accepted,
        item_count,
    ));

    // 7 and 8. Leakage, manifest, write.
    let header = ManifestHeader {
        project_key: view.project_key.clone(),
        created_at_ms: options.created_at_ms,
        seed: options.seed,
        held_out_seed,
        configuration: DatasetConfiguration::from(&options.limits),
        knowledge_schema_version: view.knowledge_schema_version,
        knowledge_event_seq: view.knowledge_event_seq,
        nondeterminism: Vec::new(),
    };
    let written = seal_and_write(
        reflections,
        &view,
        &selection.split,
        &rejected,
        &header,
        dry_run,
        options.created_at_ms,
    )
    .await?;
    steps.extend(written.steps.iter().cloned());

    // 9. Report.
    let mut report = quality_report(ReportInputs {
        records: view.record_count() as u64,
        candidates,
        candidates_held_out_seed: candidates_held,
        accepted: selection.accepted,
        reject_counts: &reject_counts,
        capped: selection.capped,
        max_reflections_per_build: options.limits.max_reflections_per_build,
        dropped_other_seed: selection.dropped_other_seed,
        split: &selection.split,
        leakage: &written.leakage,
    });
    report.add_rejections(tally);
    report.steps = steps;

    let mut warnings = Vec::new();
    if selection.capped > 0 {
        warnings.push(format!(
            "maxReflectionsPerBuild ({}) cut {} accepted reflections (the highest ids); the dataset is smaller than the knowledge allows",
            options.limits.max_reflections_per_build, selection.capped
        ));
    }
    if options.limits.held_out_percent == 0 {
        warnings.push(
            "heldOutPercent is 0: this dataset has no held-out evaluation partition".to_string(),
        );
    }

    Ok(BuildOutcome {
        build_id: build_id.to_string(),
        dry_run,
        status: written.status,
        written: written.written,
        dataset_version: written
            .manifest
            .as_ref()
            .map(|manifest| manifest.dataset_version.clone()),
        existing_state: written.existing_state,
        dataset_dir: written.dataset_dir,
        seed: options.seed,
        held_out_seed,
        generator_revision: generator.revision(),
        knowledge_event_seq: view.knowledge_event_seq,
        rows: written.rows,
        interrupted_builds: Vec::new(),
        regeneration,
        report,
        may_transfer: false,
        transfer_denied: transfer,
        warnings,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::canonical::knowledge_id;
    use crate::config::StoreLimits;
    use crate::dataset::manifest::{list_dataset_versions, read_items};
    use crate::model::{
        AccessScope, Classification, KnowledgeRecord, KnowledgeStatus, KnowledgeType, LineageEntry,
        SourceKind, SourceRef, VerificationStatus, KNOWLEDGE_SCHEMA_VERSION,
    };
    use crate::project::{KeySource, ProjectKey};
    use crate::reflection::generate::templates::robustness_evidence_count;
    use crate::reflection::store::REFLECTIONS_DIR;

    pub(crate) const KEY: &str = "proj-dataset";
    pub(crate) const T: i64 = 1_765_000_000_000;

    /// Verified, eligible decision statements, one source each.
    pub(crate) const STATEMENTS: &[&str] = &[
        "The reflections store lives beside the knowledge store on this machine",
        "Dataset manifests list every item hash together with its lineage",
        "Partition shares come from a seeded hash of the group id",
        "The build lock keeps one dataset build per project at a time",
        "Revoked datasets keep their manifest while their items files are deleted",
        "Template answers are rendered from verified statements without a model",
        "The events cursor advances in the same transaction as the invalidations",
        "Held-out questions are generated under their own seed for evaluation",
        "Owner-only evidence stays out of datasets until per-user access rules arrive",
        "Leakage groups join reflections that share a knowledge id or a source",
    ];

    pub(crate) fn project() -> ProjectKey {
        ProjectKey::new(KEY, KeySource::Replication, None).expect("key")
    }

    pub(crate) fn record(statement: &str) -> KnowledgeRecord {
        KnowledgeRecord {
            schema_version: KNOWLEDGE_SCHEMA_VERSION,
            knowledge_id: knowledge_id(KEY, KnowledgeType::Decision, statement),
            project_id: KEY.into(),
            knowledge_type: KnowledgeType::Decision,
            statement: Some(statement.into()),
            source_ids: vec![],
            source_revisions: vec![],
            verification_status: VerificationStatus::Verified,
            training_eligible: true,
            security_classification: Classification::Internal,
            created_at_ms: T,
            valid_from_ms: T,
            valid_until_ms: None,
            supersedes: vec![],
            content_hash: String::new(),
            status: KnowledgeStatus::Active,
            status_reason: None,
            quality_flags: vec![],
            access: AccessScope::project(KEY),
        }
    }

    pub(crate) struct Fixture {
        pub(crate) _dir: tempfile::TempDir,
        pub(crate) knowledge: KnowledgeStore,
        pub(crate) reflections: ReflectionStore,
    }

    /// A temporary knowledge store holding one verified decision record per
    /// statement (each with its own memory source), and an empty
    /// reflections store beside it.
    pub(crate) async fn fixture(statements: &[&str]) -> Fixture {
        let dir = tempfile::tempdir().expect("tempdir");
        let knowledge = KnowledgeStore::open_at(
            &dir.path().join("knowledge"),
            &project(),
            StoreLimits::default(),
        )
        .await
        .expect("knowledge store");
        for (n, statement) in statements.iter().enumerate() {
            let record = record(statement);
            let lineage = LineageEntry {
                knowledge_id: record.knowledge_id.clone(),
                source: SourceRef::new(SourceKind::Memory, format!("m{n}")),
                source_revision: format!("blake3:rev{n}"),
                observed_at_ms: T,
            };
            knowledge
                .upsert(&record, &[lineage])
                .await
                .expect("upsert record");
        }
        let reflections = ReflectionStore::open_at(&dir.path().join(REFLECTIONS_DIR), &project())
            .await
            .expect("reflections store");
        Fixture {
            _dir: dir,
            knowledge,
            reflections,
        }
    }

    pub(crate) fn options(seed: u64) -> BuildOptions {
        BuildOptions::new(seed, T, DatasetLimits::default())
    }

    fn no_rows(counts: &BTreeMap<String, BTreeMap<String, u64>>) -> bool {
        counts.values().all(BTreeMap::is_empty)
    }

    #[test]
    fn fixed_answer_forms_use_only_the_id_placeholder() {
        let forms = fixed_answer_forms();
        assert!(!forms.is_empty());
        for form in &forms {
            for name in ["{first}", "{second}", "{old_id}"] {
                assert!(!form.contains(name), "{form}");
            }
        }
        // Every category that cites evidence names it in its answer; a
        // category whose items cite none (unknown subjects) has no `{id}`.
        let values = [
            ("id", EVIDENCE_ID_PLACEHOLDER),
            ("first", EVIDENCE_ID_PLACEHOLDER),
            ("second", EVIDENCE_ID_PLACEHOLDER),
            ("old_id", EVIDENCE_ID_PLACEHOLDER),
        ];
        for category in ReflectionCategory::ALL {
            if category.answer_kind() == AnswerKind::Answer
                || robustness_evidence_count(*category) == Some(0)
            {
                continue;
            }
            for template in variants(&answer_key(*category)) {
                let form = render(template, &values);
                assert!(form.contains(EVIDENCE_ID_PLACEHOLDER), "{form}");
            }
        }
        // Every abstain and contradiction variant is there, once.
        let expected: usize = ReflectionCategory::ALL
            .iter()
            .filter(|category| category.answer_kind() != AnswerKind::Answer)
            .map(|category| variants(&answer_key(*category)).len())
            .sum();
        assert_eq!(forms.len(), expected);
        assert_ne!(default_held_out_seed(1), 1);
        assert_eq!(default_held_out_seed(1), default_held_out_seed(1));
    }

    #[tokio::test]
    async fn a_build_writes_a_verified_dataset_end_to_end() {
        let fx = fixture(STATEMENTS).await;
        let outcome = build_dataset(&fx.knowledge, &fx.reflections, options(7))
            .await
            .expect("build");
        assert_eq!(outcome.status, BuildStatus::Built);
        assert!(outcome.written);
        assert!(!outcome.may_transfer);
        assert!(outcome.transfer_denied.contains("not permitted"));
        assert_eq!(outcome.held_out_seed, default_held_out_seed(7));
        let version = outcome.dataset_version.clone().expect("version");
        let datasets_dir = fx.reflections.datasets_dir();
        assert_eq!(
            list_dataset_versions(&datasets_dir).expect("list"),
            vec![version.clone()]
        );
        let manifest = read_manifest(&datasets_dir, &version).expect("manifest");
        assert!(!manifest.may_transfer);
        assert_eq!(manifest.seed, 7);
        assert_eq!(manifest.held_out_seed, default_held_out_seed(7));
        assert_eq!(manifest.knowledge_event_seq, outcome.knowledge_event_seq);
        assert!(outcome.knowledge_event_seq > 0);
        let items = read_items(&datasets_dir, &manifest).expect("items");
        let item_count: usize = items.values().map(Vec::len).sum();
        assert_eq!(item_count as u64, manifest.item_count);
        assert_eq!(outcome.report.items, manifest.item_count);
        assert!(outcome.report.leakage_ok);
        assert_eq!(outcome.report.evidence_coverage.count, manifest.item_count);
        assert!(!outcome.report.may_transfer);
        let steps: Vec<&str> = outcome
            .report
            .steps
            .iter()
            .map(|step| step.step.as_str())
            .collect();
        assert_eq!(
            steps,
            vec![
                "regenerate",
                "load_view",
                "generate",
                "validate",
                "partition",
                "leakage",
                "manifest",
                "write"
            ]
        );
        // Every item is a valid stored reflection citing evidence of the
        // view, and the held-out items carry the held-out seed.
        for (partition, list) in &items {
            for item in list {
                let stored = fx
                    .reflections
                    .get(&item.reflection_id)
                    .await
                    .expect("get")
                    .expect("stored");
                assert_eq!(stored.status, ReflectionStatus::Valid);
                assert_eq!(stored.content_hash, item.content_hash);
                assert!(
                    !item.evidence_ids.is_empty()
                        || item.category == ReflectionCategory::InsufficientInformation,
                    "{}",
                    item.reflection_id
                );
                // Evidence-free items are evaluation-only (P07-C01-F02).
                assert!(
                    !item.evidence_ids.is_empty()
                        || matches!(partition, Partition::Test | Partition::HeldOut),
                    "{} is in {partition:?}",
                    item.reflection_id
                );
                let expected_seed = if *partition == Partition::HeldOut {
                    default_held_out_seed(7)
                } else {
                    7
                };
                assert_eq!(item.seed, expected_seed);
            }
        }
        let state = fx
            .reflections
            .dataset_state(&version)
            .await
            .expect("state")
            .expect("row");
        assert_eq!(state.state, DatasetState::Built);
        assert_eq!(state.item_count, manifest.item_count);
        assert_eq!(
            fx.reflections.events_cursor().await.expect("cursor"),
            outcome.knowledge_event_seq
        );
        let last = fx
            .reflections
            .last_build()
            .await
            .expect("last")
            .expect("row");
        assert_eq!(last.state, RunState::Finished);
        assert_eq!(last.dataset_version.as_deref(), Some(version.as_str()));
        let summary = last.summary.expect("summary").to_string();
        assert!(!summary.contains("dataset_dir"));
        for statement in STATEMENTS {
            assert!(!summary.contains(statement), "the summary holds no text");
        }
    }

    #[tokio::test]
    async fn an_unchanged_rebuild_gives_the_same_version_and_writes_nothing() {
        let fx = fixture(STATEMENTS).await;
        let first = build_dataset(&fx.knowledge, &fx.reflections, options(3))
            .await
            .expect("first");
        assert_eq!(first.status, BuildStatus::Built);
        let mut later = options(3);
        later.created_at_ms += 60_000;
        let second = build_dataset(&fx.knowledge, &fx.reflections, later)
            .await
            .expect("second");
        assert_eq!(second.status, BuildStatus::Unchanged);
        assert!(!second.written);
        assert_eq!(second.dataset_version, first.dataset_version);
        assert_eq!(second.existing_state, Some(DatasetState::Built));
        assert_eq!(second.rows, RowCounts::default());
        assert_eq!(
            list_dataset_versions(&fx.reflections.datasets_dir())
                .expect("list")
                .len(),
            1
        );
        assert_eq!(
            fx.reflections.datasets(None).await.expect("datasets").len(),
            1
        );
    }

    #[tokio::test]
    async fn a_dry_run_writes_nothing_and_predicts_the_version() {
        let fx = fixture(STATEMENTS).await;
        let mut dry = options(5);
        dry.dry_run = true;
        let predicted = build_dataset(&fx.knowledge, &fx.reflections, dry)
            .await
            .expect("dry run");
        assert!(predicted.dry_run);
        assert!(!predicted.written);
        assert_eq!(predicted.status, BuildStatus::Built);
        assert!(predicted.dataset_version.is_some());
        assert!(predicted.regeneration.dry_run);
        assert!(list_dataset_versions(&fx.reflections.datasets_dir())
            .expect("list")
            .is_empty());
        assert!(no_rows(&fx.reflections.counts().await.expect("counts")));
        assert_eq!(fx.reflections.events_cursor().await.expect("cursor"), 0);
        assert!(fx.reflections.last_build().await.expect("last").is_none());
        assert!(fx.reflections.datasets(None).await.expect("ds").is_empty());

        let real = build_dataset(&fx.knowledge, &fx.reflections, options(5))
            .await
            .expect("real");
        assert_eq!(real.dataset_version, predicted.dataset_version);
        assert_eq!(real.report.items, predicted.report.items);
    }

    #[tokio::test]
    async fn the_cap_keeps_the_lowest_ids() {
        let fx = fixture(STATEMENTS).await;
        let mut capped = options(9);
        capped.limits.max_reflections_per_build = 3;
        let outcome = build_dataset(&fx.knowledge, &fx.reflections, capped)
            .await
            .expect("build");
        assert!(outcome.report.capped > 0);
        assert_eq!(
            outcome.report.accepted - outcome.report.capped,
            3,
            "{:?}",
            outcome.report
        );
        assert!(outcome.report.items <= 3);
        // P07-R06-F10: the cut is reported, not silent.
        assert_eq!(outcome.report.max_reflections_per_build, 3);
        assert!(
            outcome
                .warnings
                .iter()
                .any(|warning| warning.contains("maxReflectionsPerBuild")),
            "{:?}",
            outcome.warnings
        );
    }

    /// P07-R06-F04: a finished dataset directory that no `dataset_state`
    /// row lists (a crash between `write_dataset` and the commit) is
    /// removed by the next build, under its lock; a recorded one is kept.
    #[tokio::test]
    async fn an_orphan_dataset_directory_is_swept_by_the_next_build() {
        let fx = fixture(STATEMENTS).await;
        let first = build_dataset(&fx.knowledge, &fx.reflections, options(7))
            .await
            .expect("first build");
        let version = first.dataset_version.clone().expect("version");
        let datasets_dir = fx.reflections.datasets_dir();
        let orphan = format!("ds_{}", "0".repeat(32));
        assert!(crate::dataset::manifest::is_dataset_version(&orphan));
        std::fs::create_dir_all(datasets_dir.join(&orphan)).expect("orphan dir");
        std::fs::write(datasets_dir.join(&orphan).join("items.jsonl"), b"{}\n")
            .expect("orphan file");

        let mut later = options(7);
        later.created_at_ms += 60_000;
        let second = build_dataset(&fx.knowledge, &fx.reflections, later)
            .await
            .expect("second build");
        assert_eq!(second.regeneration.orphan_dirs_removed, 1);
        assert!(!datasets_dir.join(&orphan).exists());
        assert_eq!(
            list_dataset_versions(&datasets_dir).expect("list"),
            vec![version]
        );

        // A dry run sweeps nothing.
        std::fs::create_dir_all(datasets_dir.join(&orphan)).expect("orphan dir");
        let mut dry = options(7);
        dry.dry_run = true;
        let predicted = build_dataset(&fx.knowledge, &fx.reflections, dry)
            .await
            .expect("dry run");
        assert_eq!(predicted.regeneration.orphan_dirs_removed, 0);
        assert!(datasets_dir.join(&orphan).exists());
    }

    /// P07-R06-F12: invalidated and rejected rows older than the knowledge
    /// store's retention are deleted by a build, except rows a `built`
    /// dataset lists.
    #[tokio::test]
    async fn old_invalidated_rows_are_purged_but_built_items_stay() {
        let fx = fixture(STATEMENTS).await;
        let first = build_dataset(&fx.knowledge, &fx.reflections, options(7))
            .await
            .expect("first build");
        let first_version = first.dataset_version.clone().expect("version");
        let datasets_dir = fx.reflections.datasets_dir();
        let manifest = read_manifest(&datasets_dir, &first_version).expect("manifest");
        let cited = manifest
            .items
            .iter()
            .find_map(|item| item.evidence.first())
            .expect("an item with evidence")
            .knowledge_id
            .clone();
        let citing = fx
            .reflections
            .reflections_citing(std::slice::from_ref(&cited))
            .await
            .expect("citing");
        assert!(!citing.is_empty());
        fx.knowledge
            .mark_invalidated(
                &cited,
                crate::model::InvalidationReason::SourceDeleted,
                T + 1,
            )
            .await
            .expect("invalidate");

        let mut second_options = options(7);
        second_options.created_at_ms += 60_000;
        let second = build_dataset(&fx.knowledge, &fx.reflections, second_options)
            .await
            .expect("second build");
        assert_eq!(second.regeneration.datasets_revoked, vec![first_version]);
        assert_eq!(
            second.regeneration.reflections_purged, 0,
            "nothing is old yet"
        );
        for id in &citing {
            let row = fx.reflections.get(id).await.expect("get").expect("row");
            assert_eq!(row.status, ReflectionStatus::Invalidated, "{id}");
        }
        let second_version = second.dataset_version.clone().expect("second version");
        let second_manifest = read_manifest(&datasets_dir, &second_version).expect("manifest");

        let retention = fx.knowledge.limits().retention_ms();
        let mut late = options(7);
        late.created_at_ms = T + 60_000 + retention + 86_400_000;
        let third = build_dataset(&fx.knowledge, &fx.reflections, late)
            .await
            .expect("third build");
        assert!(
            third.regeneration.reflections_purged >= citing.len() as u64,
            "{:?}",
            third.regeneration
        );
        assert!(fx
            .reflections
            .ids_with_status(ReflectionStatus::Invalidated)
            .await
            .expect("ids")
            .is_empty());
        // The built dataset's rows stay, whatever their age.
        let state = fx
            .reflections
            .dataset_state(&second_version)
            .await
            .expect("state")
            .expect("row");
        assert_eq!(state.state, DatasetState::Built);
        for item in &second_manifest.items {
            let row = fx
                .reflections
                .get(&item.reflection_id)
                .await
                .expect("get")
                .expect("a built item stays");
            assert_eq!(row.status, ReflectionStatus::Valid);
        }
    }

    /// P07-R06-F19: a rejection never overwrites the row of an item a
    /// `built` dataset lists.
    #[tokio::test]
    async fn a_rejection_never_overwrites_an_item_of_a_built_dataset() {
        let fx = fixture(STATEMENTS).await;
        let built = build_dataset(&fx.knowledge, &fx.reflections, options(7))
            .await
            .expect("build");
        let version = built.dataset_version.clone().expect("version");
        let datasets_dir = fx.reflections.datasets_dir();
        let manifest = read_manifest(&datasets_dir, &version).expect("manifest");
        let items = read_items(&datasets_dir, &manifest).expect("items");
        let item = items.values().flatten().next().expect("an item").clone();
        let mut rejection = item.clone();
        rejection.reject("unsupported_answer");

        let view = load_view(&fx.knowledge, built.knowledge_event_seq)
            .await
            .expect("view");
        let header = ManifestHeader {
            project_key: KEY.into(),
            created_at_ms: T + 1,
            seed: 7,
            held_out_seed: default_held_out_seed(7),
            configuration: DatasetConfiguration::from(&DatasetLimits::default()),
            knowledge_schema_version: view.knowledge_schema_version,
            knowledge_event_seq: built.knowledge_event_seq,
            nondeterminism: Vec::new(),
        };
        let empty = BTreeMap::new();
        let written = match seal_and_write(
            &fx.reflections,
            &view,
            &empty,
            std::slice::from_ref(&rejection),
            &header,
            false,
            T + 1,
        )
        .await
        {
            Ok(written) => written,
            Err(failure) => panic!("{:?}", failure.summary),
        };
        assert_eq!(written.rows.rejected, 0);
        let stored = fx
            .reflections
            .get(&item.reflection_id)
            .await
            .expect("get")
            .expect("row");
        assert_eq!(stored.status, ReflectionStatus::Valid);
        assert_eq!(stored.question, item.question);
        assert_eq!(stored.answer, item.answer);
    }

    #[tokio::test]
    async fn a_leakage_failure_writes_nothing() {
        let fx = fixture(STATEMENTS).await;
        let view = load_view(&fx.knowledge, 0).await.expect("view");
        let first = record(STATEMENTS[0]).knowledge_id;
        // Two reflections over the same record, put in different
        // partitions: one group crossing.
        let candidates: Vec<Reflection> = default_generator(T)
            .generate(&view, 1)
            .expect("generate")
            .into_iter()
            .filter(|reflection| reflection.evidence_ids.contains(&first))
            .collect();
        assert!(candidates.len() >= 2, "{}", candidates.len());
        let mut split = BTreeMap::new();
        split.insert(Partition::Train, vec![candidates[0].clone()]);
        split.insert(Partition::Test, vec![candidates[1].clone()]);
        let header = ManifestHeader {
            project_key: KEY.into(),
            created_at_ms: T,
            seed: 1,
            held_out_seed: 2,
            configuration: DatasetConfiguration::from(&DatasetLimits::default()),
            knowledge_schema_version: view.knowledge_schema_version,
            knowledge_event_seq: 0,
            nondeterminism: Vec::new(),
        };
        let failure =
            match seal_and_write(&fx.reflections, &view, &split, &[], &header, false, T).await {
                Ok(_) => panic!("a crossing split must fail"),
                Err(failure) => failure,
            };
        assert_eq!(failure.error.code(), "invalid");
        assert_eq!(failure.summary["reason"], "leakage");
        assert!(list_dataset_versions(&fx.reflections.datasets_dir())
            .expect("list")
            .is_empty());
        assert!(no_rows(&fx.reflections.counts().await.expect("counts")));
        assert!(fx.reflections.datasets(None).await.expect("ds").is_empty());
    }
}

//! The one service behind the surfaces (P06-R04, plan decision 10):
//! `ax learned-memory` (ax-cli) and `ax_learned_memory` (ax-mcp) both call
//! these functions, so the two answer the same way.
//!
//! | Action | Gate | Store | Writes |
//! |---|---|---|---|
//! | [`status`] | reported, never required | opened read-only when it exists | nothing |
//! | [`consolidate`] | required | created when missing | records, lineage, events, runs |
//! | [`consolidate`], dry run | required | the existing store, opened unchanged; else a temporary one, deleted afterwards | nothing |
//! | [`show`] | required | opened read-only when it exists | nothing |
//! | [`list`] | required | opened read-only when it exists | nothing |
//! | [`conflicts`] | required | opened read-only when it exists | nothing |
//! | [`resolve_conflict`] | required | opened only when it exists | the resolution, then a refresh run |
//! | [`dataset_list`] | required | reflections store opened read-only when it exists | nothing |
//! | [`dataset_show`] | required | reflections and knowledge stores opened read-only | nothing |
//! | [`dataset_validate`] | required | reflections and knowledge stores opened read-only | nothing: it counts orphan dataset directories, which the next build sweeps (P07-C01-F04) |
//! | [`dataset_build`] | required | the existing knowledge store; the reflections store created when missing | reflections, dataset state, build log, `datasets/<version>/` |
//! | [`dataset_build`], dry run | required | the knowledge store opened unchanged; the reflections store read-only, else a temporary one, deleted afterwards | nothing: no reflections directory, no lock file (P07-R06-F17) |
//! | [`affected`] | required | both stores opened read-only when they exist | nothing: ids only (P14 decision 4) |
//! | [`sweep`] | required | both stores, only when they exist | consolidation, dataset revocation, the surface's adapter markers, retention, `VACUUM` |
//! | [`sweep`], dry run | required | the knowledge store opened unchanged; the reflections store read-only | nothing; no `VACUUM` |
//!
//! **Read-time source re-check (P14 decision 3, finding F05).** `show`,
//! `list` and `dataset_show` check every source of a record they would
//! return with its statement against the project `ax.db`
//! (`SourceCheck`): a memory that is gone or tombstoned, a spec or plan
//! revision that is gone, a code-graph edge that vanished, a session turn
//! that is gone. A record with any such source (fail closed: one is enough)
//! is returned as `invalidated` with `status_reason: source_missing` and no
//! statement, and a dataset item whose evidence has such a record is
//! withheld. The store is not written: the next `consolidate` or `sweep`
//! invalidates the record for good. Cost: one indexed lookup per distinct
//! source of the returned records.
//!
//! The check also applies the replica lease at read time (OD-37 answer 5,
//! P14-R10-F04): while this checkout's lease does not admit replica-origin
//! sources (expired, refused, or replica data without a binding), a
//! replica-origin memory counts as unavailable, and a record it supports is
//! returned `invalidated` with `status_reason: source_revoked` and no
//! statement, at once, without waiting for the next run. `dataset_validate`
//! (which training uses before it starts and before it packages) runs the
//! same check over every evidence record (P14-R10-F03), so a purged or
//! lease-refused source makes the dataset's next build revoke it and
//! training refuses it. The check does not re-judge a source that is still
//! present but disabled, rejected or downgraded: that takes effect at the
//! next `consolidate` or `sweep` (SV-F06).
//!
//! **Replica lease (P14 decision 5).** Every run of the sources
//! (`consolidate`, its dry run, the refresh after `resolve_conflict`, and
//! `sweep`) judges this checkout's replication binding
//! ([`crate::project::read_replica_binding`]) against
//! `learnedMemory.replication.leaseDays` at the time of the run, so an
//! expired or refused lease detaches replica-origin sources with
//! `source_revoked`. Without a matching binding the lease fails closed when
//! there is replica data to judge (`detached`, P14-R10-F01). `status`
//! reports the binding and the lease.
//!
//! **Datasets (P07).** Reflection datasets are built from the knowledge
//! store by `crate::dataset::build` under the project's build lock. The
//! reflections store's reads are unchecked, so every dataset read here
//! filters by caller (T1): a dataset or item whose access scope excludes
//! the caller's principal is not found (lists count it as hidden), and item
//! text is returned only by `dataset_show` with `items` > 0, only for items
//! whose reflection is still valid and whose evidence the caller can read
//! unchanged through the knowledge store's checked reads.
//!
//! **Reads never write.** `status`, `show` and `conflicts` open the store
//! read-only ([`KnowledgeStore::open_read_only_at`]): no migration, no
//! manifest write, no write lock, so they never wait for a run (a dry run
//! holds its one batch for the whole run). A store written by an older
//! schema is refused by `show` and `conflicts` with `invalid` ("run
//! consolidate"), and reported by `status` in its note.
//!
//! **A dry run creates nothing.** No store directory, database, manifest or
//! lock file, and no project identity in `ax.db`: the key is read without
//! creating it. With an existing current store the dry run works on it,
//! opened without any write, and its single batch is rolled back. Without
//! one it works on a temporary store in a private (`0700`) directory under
//! the learned-memory root (`<root>/.tmp/dry-run-…`, a name no project
//! directory can take), deleted afterwards together with any parent the
//! dry run had to create, keyed by [`DRY_RUN_PROJECT_KEY`] when the project
//! has no identity yet; the report then reads as a first run.
//!
//! **Gate.** The engine does not read the config gate; every action but
//! `status` checks it here first and is refused with `prohibited` while
//! learned memory is off. `status` works when off: it reports the gate, its
//! warnings and the limits, and a store summary only when a store already
//! exists. It creates no store, no directory and no project identity.
//!
//! **Project key.** The replication id is not resolvable for a local
//! checkout yet (P12), so the key is the per-database offline identity of
//! the project `ax.db` ([`crate::project`]). `consolidate` creates that
//! identity when the project has none (as the offline spool does); the other
//! actions (and a dry run) only read it, and a project without one has no
//! store.
//!
//! **Caller.** The surface has already decided that the caller may use this
//! project (the local server serves its own project; the remote server
//! checks the project grant and, for `consolidate` and `resolve_conflict`,
//! the admin grant). [`ServiceCaller`] carries what is left for the store's
//! checked reads (T1): whether the caller may read memory at all, and its
//! principal for owner-only records. Reads never use the unchecked store
//! API, so a record the caller may not read is reported as not found and
//! its text never leaves the store; the one exception is `status`, which
//! counts the records the caller may not read ([`StatusReport::hidden_records`])
//! without returning any of them. Invalidated and quarantined records never
//! carry text.
//!
//! **Local principal.** A record derived from a memory tagged `private`,
//! `noshare` or `local` is readable by that memory's author only
//! (`memories.author`). No ax write path sets that column today (it keeps
//! its default, empty), so there is no local author identity to map the
//! local caller onto: the local CLI and the stdio MCP server call with
//! [`ServiceCaller::local`] (no principal), and a remote caller with its
//! remote principal. A private memory without an author makes a record that
//! is owner-only for nobody, so it is invisible to every caller, its local
//! author included, until per-user memory ACLs arrive (P14); `status`
//! counts it in `hidden_records` so the local user can see that it exists.
//!
//! **Resolutions** are scanned with the same secret filter as source text
//! (`engine::secrets::scan`): every reader of the conflict sees them, so a
//! resolution that looks like it holds a secret is refused with `invalid`.
//!
//! Results are plain serde structs; the surfaces print them as JSON or as a
//! short text.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use ax_memory::provider::CallerScope;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::config::{
    self, Gate, LoadedDatasetLimits, LoadedLimits, LoadedReplicationLimits, StoreLimits,
};
use crate::dataset::regenerate::{
    delete_revoked_items, purge_expired_reflections, regenerate, RegenerationReport,
};
use crate::dataset::{
    build_dataset, is_dataset_version, read_items, read_manifest, BuildOptions, BuildOutcome,
    DatasetConfiguration, DatasetManifest, DEFAULT_SEED, ITEMS_FILE,
};
use crate::engine::secrets;
use crate::engine::{consolidate as run_consolidation, RunOptions, RunReport};
use crate::error::{KnowledgeError, Result};
use crate::model::{
    now_ms, Classification, Conflict, ConflictState, InvalidationReason, KnowledgeRecord,
    KnowledgeStatus, KnowledgeType, LineageEntry, NearDuplicate, RunState, SourceKind, SourceRef,
};
use crate::project::{
    canonical_root, read_replica_binding, resolve_project_key, KeySource, ProjectKey, ReplicaLease,
};
use crate::reflection::model::{
    AnswerKind, DatasetState, Partition, Reflection, ReflectionCategory, ReflectionStatus,
    RevocationReason,
};
use crate::reflection::store::{BuildHandle, DatasetStateRow, ReflectionStore, REFLECTIONS_DIR};
use crate::sources::adapters::{all as all_sources, SourceOptions};
use crate::store::{
    KnowledgeCaller, KnowledgeStore, RecordFilter, StoreSummary, VacuumReport, DB_FILE,
};

/// Longest conflict resolution note, in characters.
pub const MAX_RESOLUTION_CHARS: usize = 2000;

/// The project key a dry run uses when the project has no identity yet (a
/// dry run never creates one). Only counts leave a dry run, so the key is
/// never stored.
pub const DRY_RUN_PROJECT_KEY: &str = "dry-run";

/// Records read per page when `status` counts hidden records.
const HIDDEN_COUNT_PAGE: u32 = 500;

/// Longest knowledge or conflict id a caller may pass, in bytes.
const MAX_ID_BYTES: usize = 128;

/// The `project_metadata` key of the offline project identity. The same key
/// as `ax_memory::offline::project_identity`, which only has a creating
/// accessor; `status` must read without creating.
const OFFLINE_PROJECT_ID_KEY: &str = "offline_project_id";

/// Where the machine config and the knowledge stores are. The surfaces use
/// [`Locations::current`]; tests pass their own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locations {
    /// The machine config file (`<home>/.ax/config.json`), if any.
    pub machine_config: Option<PathBuf>,
    /// `<home>/.ax/learned-memory`; `None` without a home directory.
    pub learned_memory_root: Option<PathBuf>,
}

impl Locations {
    /// The machine's own locations (`ax_utils::paths::home_dir`, so
    /// `AX_HOME_DIR` redirects them).
    pub fn current() -> Self {
        Self {
            machine_config: config::machine_config_path(),
            learned_memory_root: crate::store::learned_memory_root().ok(),
        }
    }

    /// The knowledge directory of `project`.
    pub fn knowledge_dir(&self, project: &ProjectKey) -> Result<PathBuf> {
        self.learned_memory_root
            .as_ref()
            .map(|root| root.join(project.directory_name()).join("knowledge"))
            .ok_or_else(|| KnowledgeError::Io("no home directory".into()))
    }

    /// The config gate for the project at `root`.
    pub fn gate(&self, root: &Path) -> Gate {
        config::gate_with(self.machine_config.as_deref(), root)
    }

    /// The store limits for the project at `root`.
    pub fn limits(&self, root: &Path) -> LoadedLimits {
        config::load_limits(self.machine_config.as_deref(), root)
    }

    /// The replica lease for the project at `root`
    /// (`learnedMemory.replication.leaseDays`, P14 decision 5).
    pub fn replication_limits(&self, root: &Path) -> LoadedReplicationLimits {
        config::load_replication_limits(self.machine_config.as_deref(), root)
    }
}

/// Who calls, as far as the store's checked reads need to know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceCaller {
    /// The caller may read memory (`ax_memory::provider::CallerScope`).
    pub may_read: bool,
    /// The authenticated principal, for records only their owner may read.
    /// `None` for the local user: no ax write path records a memory author,
    /// so there is no local identity to match, and records derived from
    /// private memories stay hidden from every caller until per-user ACLs
    /// arrive (P14). See the module documentation.
    pub principal: Option<String>,
}

impl ServiceCaller {
    /// The local user of this checkout.
    pub fn local() -> Self {
        Self {
            may_read: true,
            principal: None,
        }
    }

    /// An authenticated principal that may read memory.
    pub fn principal(principal: impl Into<String>) -> Self {
        Self {
            may_read: true,
            principal: Some(principal.into()),
        }
    }

    /// The store caller for `project`. The project scope is the resolved
    /// key itself: the surface has already authorised the caller for this
    /// project.
    pub fn for_project(&self, project: &ProjectKey) -> KnowledgeCaller {
        KnowledgeCaller {
            scope: CallerScope {
                project_ids: vec![project.key.clone()],
                may_read_memory: self.may_read,
            },
            principal: self.principal.clone(),
        }
    }

    fn require_read(&self) -> Result<()> {
        if self.may_read {
            Ok(())
        } else {
            Err(KnowledgeError::Unauthorised(
                "caller may not read memory".into(),
            ))
        }
    }
}

/// The store limits in force, as reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LimitsView {
    pub max_records: u64,
    pub max_database_bytes: u64,
    pub invalidated_retention_days: u64,
    pub batch_size: u64,
}

impl From<StoreLimits> for LimitsView {
    fn from(limits: StoreLimits) -> Self {
        Self {
            max_records: limits.max_records,
            max_database_bytes: limits.max_database_bytes,
            invalidated_retention_days: limits.invalidated_retention_days,
            batch_size: limits.batch_size,
        }
    }
}

/// What `status` reports. Counts only, never statement text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatusReport {
    /// Learned memory may run for this project.
    pub enabled: bool,
    /// What the gate and the limits ignored on the way.
    pub warnings: Vec<String>,
    pub limits: LimitsView,
    /// The project key, when the project has one.
    pub project_key: Option<String>,
    pub key_source: Option<KeySource>,
    /// Where the store is or would be. Surfaces that answer remote callers
    /// leave it out.
    pub store_path: Option<String>,
    pub store_exists: bool,
    /// Counts of the store, when it exists.
    pub summary: Option<StoreSummary>,
    /// Why there is no store summary, when there is none.
    pub note: Option<String>,
    /// Records this caller may not read (owner-only for another principal,
    /// or for nobody: a private memory without an author). Counted, never
    /// shown; 0 when there is no store.
    #[serde(default)]
    pub hidden_records: u64,
    /// This checkout's replication binding and replica lease (P14
    /// decisions 5 and 6); `None` when the project has no identity yet.
    #[serde(default)]
    pub replication: Option<ReplicationView>,
}

/// The replication binding as `status` reports it. Ids and states only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplicationView {
    /// The cluster id of the verified binding; `None` when unbound.
    pub cluster: Option<String>,
    /// The replication project id this checkout is bound to (an alias of
    /// the offline identity, which stays the knowledge key).
    pub project: Option<String>,
    /// `primary` or `replica`.
    pub role: Option<String>,
    /// `unbound`, `detached`, `live`, `expired` or `refused`. `detached`
    /// is replica data without a binding (P14-R10-F01): replica-origin
    /// memories, or a binding recorded for another checkout, and none for
    /// this one.
    pub lease: ReplicaLease,
    /// The lease in force, in days.
    pub lease_days: u64,
}

/// What `consolidate` did (or, for a dry run, would do).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConsolidateResult {
    /// The project key; [`DRY_RUN_PROJECT_KEY`] for a dry run of a project
    /// without an identity.
    pub project_key: String,
    pub key_source: KeySource,
    /// Where the store is (or would be); empty for a dry run of a project
    /// without an identity, which has no store location yet.
    pub store_path: String,
    pub report: RunReport,
}

/// One record the caller may read, with its lineage and links.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShowResult {
    pub record: KnowledgeRecord,
    pub lineage: Vec<LineageEntry>,
    /// Conflicts of this record whose other side the caller may read.
    pub conflicts: Vec<Conflict>,
    /// Near-duplicate links whose other side the caller may read.
    pub near_duplicates: Vec<NearDuplicate>,
}

/// Conflicts whose both sides the caller may read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConflictsResult {
    pub state: Option<ConflictState>,
    pub conflicts: Vec<Conflict>,
}

/// A resolved conflict and the refresh run that recomputed eligibility.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolveResult {
    pub conflict: Conflict,
    /// The report of the refresh run, when it ran.
    pub refresh: Option<RunReport>,
    /// Why the refresh did not run (for example `busy`). The resolution is
    /// recorded either way; `consolidate --refresh-all` recomputes later.
    pub refresh_error: Option<String>,
}

fn check_id(id: &str, what: &str) -> Result<()> {
    if id.is_empty() || id.trim() != id || id.len() > MAX_ID_BYTES {
        return Err(KnowledgeError::Invalid(format!(
            "{what} must be a non-empty id of at most {MAX_ID_BYTES} bytes"
        )));
    }
    Ok(())
}

/// The offline project identity, if the project has one. Reads only.
async fn existing_identity(pool: &SqlitePool) -> Result<Option<String>> {
    let table: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'project_metadata'",
    )
    .fetch_optional(pool)
    .await?;
    if table.is_none() {
        return Ok(None);
    }
    let value: Option<String> =
        sqlx::query_scalar("SELECT value FROM project_metadata WHERE key = ?1")
            .bind(OFFLINE_PROJECT_ID_KEY)
            .fetch_optional(pool)
            .await?;
    Ok(value.filter(|value| !value.is_empty() && value.trim() == value))
}

/// The project key without creating anything; `None` when the project has
/// no identity yet (and so no store).
async fn existing_key(pool: &SqlitePool, root: &Path) -> Result<Option<ProjectKey>> {
    let Some(identity) = existing_identity(pool).await? else {
        return Ok(None);
    };
    let alias = Some(canonical_root(root).to_string_lossy().into_owned());
    ProjectKey::new(identity, KeySource::OfflineIdentity, alias).map(Some)
}

/// The store of the project, if it exists, opened read-only. Creates and
/// writes nothing.
async fn readable_store(
    locations: &Locations,
    root: &Path,
    pool: &SqlitePool,
    limits: StoreLimits,
) -> Result<Option<(ProjectKey, KnowledgeStore)>> {
    let Some(key) = existing_key(pool, root).await? else {
        return Ok(None);
    };
    let dir = locations.knowledge_dir(&key)?;
    Ok(KnowledgeStore::open_read_only_at(&dir, &key, limits)
        .await?
        .map(|store| (key, store)))
}

/// The store of the project, if it exists, opened for writing (migrated
/// when older). Creates nothing.
async fn existing_store(
    locations: &Locations,
    root: &Path,
    pool: &SqlitePool,
    limits: StoreLimits,
) -> Result<Option<(ProjectKey, KnowledgeStore)>> {
    let Some(key) = existing_key(pool, root).await? else {
        return Ok(None);
    };
    let dir = locations.knowledge_dir(&key)?;
    Ok(KnowledgeStore::open_existing_at(&dir, &key, limits)
        .await?
        .map(|store| (key, store)))
}

/// `status` with the machine's own [`Locations`].
pub async fn status(
    root: &Path,
    pool: Option<&SqlitePool>,
    caller: &ServiceCaller,
) -> Result<StatusReport> {
    status_in(&Locations::current(), root, pool, caller).await
}

/// Whether learned memory is on for the project at `root`, the limits in
/// force, and the store's counts when a store exists. Works while off.
/// `pool` is the project `ax.db`, `None` when the project is not
/// initialised. Writes nothing.
pub async fn status_in(
    locations: &Locations,
    root: &Path,
    pool: Option<&SqlitePool>,
    caller: &ServiceCaller,
) -> Result<StatusReport> {
    let gate = locations.gate(root);
    let loaded = locations.limits(root);
    let mut warnings = gate.warnings.clone();
    warnings.extend(loaded.warnings.iter().cloned());
    let mut report = StatusReport {
        enabled: gate.enabled,
        warnings,
        limits: loaded.limits.into(),
        project_key: None,
        key_source: None,
        store_path: None,
        store_exists: false,
        summary: None,
        note: None,
        hidden_records: 0,
        replication: None,
    };
    let Some(pool) = pool else {
        report.note = Some("the project is not initialised (ax init); it has no store".into());
        return Ok(report);
    };
    let Some(key) = existing_key(pool, root).await? else {
        report.note = Some("the project has no identity yet; it has no store".into());
        return Ok(report);
    };
    report.project_key = Some(key.key.clone());
    report.key_source = Some(key.source);
    let (replication, mut lease_warnings) = replication_view(locations, root, pool, &key).await;
    report.replication = replication;
    report.warnings.append(&mut lease_warnings);
    let Ok(dir) = locations.knowledge_dir(&key) else {
        report.note = Some("no home directory; no store can exist".into());
        return Ok(report);
    };
    report.store_path = Some(dir.join(DB_FILE).to_string_lossy().into_owned());
    match KnowledgeStore::open_read_only_or_outdated_at(&dir, &key, loaded.limits).await? {
        Some(Err(found)) => {
            report.store_exists = true;
            report.note = Some(format!(
                "the store has schema {found}, older than this build; run consolidate to upgrade it"
            ));
        }
        Some(Ok(store)) => {
            report.store_exists = true;
            let caller = caller.for_project(&key);
            let counted = match store.summary(&caller).await {
                Ok(summary) => hidden_records(&store, &caller)
                    .await
                    .map(|hidden| (summary, hidden)),
                Err(error) => Err(error),
            };
            store.close().await;
            let (summary, hidden) = counted?;
            report.summary = Some(summary);
            report.hidden_records = hidden;
        }
        None => {
            report.note = Some("no consolidation has run for this project yet".into());
        }
    }
    Ok(report)
}

/// The binding and lease of the checkout at `root`, and the warnings that
/// go with them: the lease config's own, an ended lease, and a binding that
/// was recorded for another identity or root. Reads only; a binding that
/// cannot be read is a warning (status never fails on it), without the
/// error text.
async fn replication_view(
    locations: &Locations,
    root: &Path,
    pool: &SqlitePool,
    key: &ProjectKey,
) -> (Option<ReplicationView>, Vec<String>) {
    let loaded = locations.replication_limits(root);
    let mut warnings = loaded.warnings.clone();
    let binding = match read_replica_binding(pool, key, loaded.limits.lease_ms(), now_ms()).await {
        Ok(binding) => binding,
        Err(_) => {
            warnings.push("the replication binding could not be read".into());
            return (None, warnings);
        }
    };
    match binding.lease {
        ReplicaLease::Expired => warnings.push(
            "the replication lease expired: replica-origin memories no longer count in learned memory until the next successful sync"
                .into(),
        ),
        ReplicaLease::Refused => warnings.push(
            "the primary refused this node: replica-origin memories no longer count in learned memory"
                .into(),
        ),
        ReplicaLease::Detached => {
            warnings.push(
                "replica data without a binding: replica-origin memories do not count in learned memory until the next successful sync binds this checkout"
                    .into(),
            );
            // `read_recorded` is unverified: used for this text only.
            let recorded = ax_db::replication_binding::read_recorded(pool).await;
            if matches!(recorded, Ok(Some(_))) {
                warnings.push(
                    "the replication binding was recorded for another checkout or identity; it applies again after the next sync binds this one"
                        .into(),
                );
            }
        }
        ReplicaLease::Unbound | ReplicaLease::Live => {}
    }
    let view = ReplicationView {
        cluster: binding.binding.as_ref().map(|b| b.cluster_id.clone()),
        project: binding.binding.as_ref().map(|b| b.project_id.clone()),
        role: binding
            .binding
            .as_ref()
            .map(|b| b.role.as_str().to_string()),
        lease: binding.lease,
        lease_days: loaded.limits.lease_days,
    };
    (Some(view), warnings)
}

/// The source options of one run for `key`: the store's batch size and
/// this checkout's replica lease, judged now (P14 decision 5). A binding
/// that cannot be read fails the run (fail closed).
async fn run_source_options(
    locations: &Locations,
    root: &Path,
    pool: &SqlitePool,
    key: &ProjectKey,
    limits: &StoreLimits,
) -> Result<SourceOptions> {
    let lease = current_lease(locations, root, pool, key).await?;
    Ok(SourceOptions::from_limits(limits).with_replica_lease(lease))
}

/// This checkout's replica lease, judged now against
/// `learnedMemory.replication.leaseDays` (P14 decision 5). A binding that
/// cannot be read is an error (fail closed).
async fn current_lease(
    locations: &Locations,
    root: &Path,
    pool: &SqlitePool,
    key: &ProjectKey,
) -> Result<ReplicaLease> {
    let replication = locations.replication_limits(root).limits;
    let binding = read_replica_binding(pool, key, replication.lease_ms(), now_ms()).await?;
    Ok(binding.lease)
}

/// Records the store holds that `caller` may not read. Only access fields
/// are looked at; nothing of a record leaves this function but the count.
/// The caller's project scope was checked by [`KnowledgeStore::summary`].
async fn hidden_records(store: &KnowledgeStore, caller: &KnowledgeCaller) -> Result<u64> {
    let mut hidden: u64 = 0;
    let mut after: Option<String> = None;
    loop {
        let page = store
            .records_unchecked(&RecordFilter {
                after: after.clone(),
                limit: HIDDEN_COUNT_PAGE,
                ..RecordFilter::default()
            })
            .await?;
        let full = page.len() >= HIDDEN_COUNT_PAGE as usize;
        after = page.last().map(|record| record.knowledge_id.clone());
        hidden += page
            .iter()
            .filter(|record| !record.access.owner_permits(caller.principal.as_deref()))
            .count() as u64;
        if !full || after.is_none() {
            return Ok(hidden);
        }
    }
}

/// `consolidate` with the machine's own [`Locations`].
pub async fn consolidate(
    root: &Path,
    pool: &SqlitePool,
    options: RunOptions,
    caller: &ServiceCaller,
) -> Result<ConsolidateResult> {
    consolidate_in(&Locations::current(), root, pool, options, caller).await
}

/// Run one consolidation of the project's sources into its store, creating
/// the store when missing. `prohibited` while learned memory is off; `busy`
/// when another run holds the project lock. The report holds counts only.
///
/// `_caller` is not consulted: the surface decides who may run this (the
/// admin tier remotely); the parameter keeps every action the same shape.
pub async fn consolidate_in(
    locations: &Locations,
    root: &Path,
    pool: &SqlitePool,
    options: RunOptions,
    _caller: &ServiceCaller,
) -> Result<ConsolidateResult> {
    locations.gate(root).require()?;
    let limits = locations.limits(root).limits;
    if options.dry_run {
        return dry_run_in(locations, root, pool, options, limits).await;
    }
    let key = resolve_project_key(pool, None, root).await?;
    let source_options = run_source_options(locations, root, pool, &key, &limits).await?;
    let dir = locations.knowledge_dir(&key)?;
    let store = KnowledgeStore::open_at(&dir, &key, limits).await?;
    let sources = all_sources(pool, source_options);
    let outcome = run_consolidation(&store, &sources, options).await;
    store.close().await;
    Ok(ConsolidateResult {
        project_key: key.key.clone(),
        key_source: key.source,
        store_path: dir.join(DB_FILE).to_string_lossy().into_owned(),
        report: outcome?,
    })
}

/// The folder under the learned-memory root that holds dry-run scratch
/// stores. Project directories never start with a dot.
const SCRATCH_DIR: &str = ".tmp";

/// Attempts at a fresh scratch name before giving up.
const SCRATCH_ATTEMPTS: u32 = 16;

/// A directory builder that creates private (`0700`) directories.
fn private_dir_builder(recursive: bool) -> std::fs::DirBuilder {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(recursive);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
}

/// A private temporary directory for a dry run without a store:
/// `<learned-memory root>/.tmp/dry-run-<pid>-<nanos>-<n>`, mode `0700`,
/// always newly created (never an existing directory). Dropping it removes
/// it and then every parent it had to create, so a dry run leaves nothing.
struct ScratchDir {
    path: Option<PathBuf>,
    /// The parents created for it, deepest first.
    created: Vec<PathBuf>,
}

impl ScratchDir {
    fn new(root: &Path) -> Result<Self> {
        let parent = root.join(SCRATCH_DIR);
        let mut scratch = Self {
            path: None,
            created: parent
                .ancestors()
                .take_while(|dir| !dir.exists())
                .map(Path::to_path_buf)
                .collect(),
        };
        private_dir_builder(true).create(&parent)?;
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0);
        for attempt in 0..SCRATCH_ATTEMPTS {
            let path = parent.join(format!("dry-run-{}-{nanos}-{attempt}", std::process::id()));
            match private_dir_builder(false).create(&path) {
                Ok(()) => {
                    scratch.path = Some(path);
                    return Ok(scratch);
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.into()),
            }
        }
        Err(KnowledgeError::Io(
            "no free temporary directory for the dry run".into(),
        ))
    }

    /// Where the scratch store goes.
    fn store_dir(&self) -> Result<PathBuf> {
        self.path
            .as_ref()
            .map(|path| path.join("knowledge"))
            .ok_or_else(|| KnowledgeError::Io("no temporary directory for the dry run".into()))
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        if let Some(path) = &self.path {
            let _ = std::fs::remove_dir_all(path);
        }
        // Only empty directories go: another dry run may still use them.
        for dir in &self.created {
            let _ = std::fs::remove_dir(dir);
        }
    }
}

/// A dry run that creates nothing (module documentation).
async fn dry_run_in(
    locations: &Locations,
    root: &Path,
    pool: &SqlitePool,
    options: RunOptions,
    limits: StoreLimits,
) -> Result<ConsolidateResult> {
    let alias = Some(canonical_root(root).to_string_lossy().into_owned());
    let (key, store_path, existing) = match existing_key(pool, root).await? {
        Some(key) => {
            let dir = locations.knowledge_dir(&key)?;
            let store = KnowledgeStore::open_unchanged_at(&dir, &key, limits).await?;
            let path = dir.join(DB_FILE).to_string_lossy().into_owned();
            (key, path, store)
        }
        None => (
            ProjectKey::new(DRY_RUN_PROJECT_KEY, KeySource::OfflineIdentity, alias)?,
            String::new(),
            None,
        ),
    };
    let source_options = match run_source_options(locations, root, pool, &key, &limits).await {
        Ok(source_options) => source_options,
        Err(error) => {
            if let Some(store) = existing {
                store.close().await;
            }
            return Err(error);
        }
    };
    let sources = all_sources(pool, source_options);
    let outcome = match existing {
        Some(store) => {
            let outcome = run_consolidation(&store, &sources, options).await;
            store.close().await;
            outcome
        }
        None => {
            let root = locations
                .learned_memory_root
                .as_ref()
                .ok_or_else(|| KnowledgeError::Io("no home directory".into()))?;
            let scratch = ScratchDir::new(root)?;
            let store = KnowledgeStore::open_at(&scratch.store_dir()?, &key, limits).await?;
            let outcome = run_consolidation(&store, &sources, options).await;
            store.close().await;
            drop(scratch);
            outcome
        }
    };
    Ok(ConsolidateResult {
        project_key: key.key.clone(),
        key_source: key.source,
        store_path,
        report: outcome?,
    })
}

/// `show` with the machine's own [`Locations`].
pub async fn show(
    root: &Path,
    pool: &SqlitePool,
    knowledge_id: &str,
    caller: &ServiceCaller,
) -> Result<ShowResult> {
    show_in(&Locations::current(), root, pool, knowledge_id, caller).await
}

/// One record with its lineage, conflicts and near-duplicates, through the
/// store's checked reads. `not_found` when it does not exist or the caller
/// may not read it (its existence is not disclosed).
pub async fn show_in(
    locations: &Locations,
    root: &Path,
    pool: &SqlitePool,
    knowledge_id: &str,
    caller: &ServiceCaller,
) -> Result<ShowResult> {
    locations.gate(root).require()?;
    check_id(knowledge_id, "knowledge id")?;
    caller.require_read()?;
    let limits = locations.limits(root).limits;
    let Some((key, store)) = readable_store(locations, root, pool, limits).await? else {
        return Err(not_found_record(knowledge_id));
    };
    let result = match current_lease(locations, root, pool, &key).await {
        Ok(lease) => {
            let mut check = SourceCheck::new(pool, lease);
            show_from(&store, &mut check, &caller.for_project(&key), knowledge_id).await
        }
        Err(error) => Err(error),
    };
    store.close().await;
    result
}

fn not_found_record(knowledge_id: &str) -> KnowledgeError {
    KnowledgeError::NotFound(format!("no knowledge record {knowledge_id}"))
}

async fn show_from(
    store: &KnowledgeStore,
    check: &mut SourceCheck<'_>,
    caller: &KnowledgeCaller,
    knowledge_id: &str,
) -> Result<ShowResult> {
    let mut record = store
        .read(caller, knowledge_id)
        .await?
        .ok_or_else(|| not_found_record(knowledge_id))?;
    // The store already drops the text of these; never rely on it alone.
    if !record.status.keeps_statement() {
        record.statement = None;
    } else if let Some(reason) = check.problem(&record).await? {
        hide_unsupported(&mut record, reason);
    }
    let lineage = store.lineage(caller, knowledge_id).await?;
    let conflicts = store
        .conflicts(caller, None)
        .await?
        .into_iter()
        .filter(|conflict| {
            conflict.knowledge_a == knowledge_id || conflict.knowledge_b == knowledge_id
        })
        .collect();
    let mut near_duplicates = Vec::new();
    for link in store.near_duplicates_unchecked(knowledge_id).await? {
        let other = if link.knowledge_a == knowledge_id {
            link.knowledge_b.as_str()
        } else {
            link.knowledge_a.as_str()
        };
        if store.read(caller, other).await?.is_some() {
            near_duplicates.push(link);
        }
    }
    Ok(ShowResult {
        record,
        lineage,
        conflicts,
        near_duplicates,
    })
}

/// Records `list` returns per page when the caller names no limit.
pub const DEFAULT_LIST_LIMIT: u32 = 50;

/// Records `list` returns per page at most.
pub const MAX_LIST_LIMIT: u32 = 200;

/// What `list` pages over (P13 decision 4).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListOptions {
    pub status: Option<KnowledgeStatus>,
    pub knowledge_type: Option<KnowledgeType>,
    /// Only records with a greater id: the `next` of the previous page.
    pub after: Option<String>,
    /// Records per page; 0 means [`DEFAULT_LIST_LIMIT`], and more than
    /// [`MAX_LIST_LIMIT`] is cut to it.
    pub limit: u32,
}

/// One page of records the caller may read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListResult {
    /// In id order. Invalidated and quarantined records carry no text.
    pub records: Vec<KnowledgeRecord>,
    /// The `after` of the next page; `None` at the end of the store.
    pub next: Option<String>,
    /// Records matching the filter that this caller may not read, among
    /// those this page passed over. Counted, never shown.
    pub hidden: u64,
    /// The page size used.
    pub limit: u32,
    /// Records of this page returned without their statement because a
    /// source of theirs is gone from the project `ax.db` (P14 decision 3),
    /// or is a replica-origin memory the replica lease no longer admits
    /// (OD-37 answer 5); the next `consolidate` or `sweep` invalidates them.
    #[serde(default)]
    pub stale_sources: u64,
}

/// `list` with the machine's own [`Locations`].
pub async fn list(
    root: &Path,
    pool: &SqlitePool,
    options: &ListOptions,
    caller: &ServiceCaller,
) -> Result<ListResult> {
    list_in(&Locations::current(), root, pool, options, caller).await
}

/// One page of the records the caller may read, through the store's
/// checked reads. It reads on until it has `limit` readable records or the
/// store ends, so a hidden record never shortens a page silently: it is
/// counted in [`ListResult::hidden`]. Empty when the project has no store
/// yet. `prohibited` while learned memory is off. Writes nothing.
pub async fn list_in(
    locations: &Locations,
    root: &Path,
    pool: &SqlitePool,
    options: &ListOptions,
    caller: &ServiceCaller,
) -> Result<ListResult> {
    locations.gate(root).require()?;
    if let Some(after) = &options.after {
        check_id(after, "after")?;
    }
    caller.require_read()?;
    let limit = match options.limit {
        0 => DEFAULT_LIST_LIMIT,
        limit => limit.min(MAX_LIST_LIMIT),
    };
    let limits = locations.limits(root).limits;
    let Some((key, store)) = readable_store(locations, root, pool, limits).await? else {
        return Ok(ListResult {
            records: Vec::new(),
            next: None,
            hidden: 0,
            limit,
            stale_sources: 0,
        });
    };
    let filter = RecordFilter {
        status: options.status,
        knowledge_type: options.knowledge_type,
        after: options.after.clone(),
        limit,
    };
    let page = store.list_page(&caller.for_project(&key), &filter).await;
    store.close().await;
    let mut page = page?;
    let lease = current_lease(locations, root, pool, &key).await?;
    let mut check = SourceCheck::new(pool, lease);
    let mut stale_sources = 0;
    for record in &mut page.records {
        // The store already drops the text of these; never rely on it alone.
        if !record.status.keeps_statement() {
            record.statement = None;
        } else if let Some(reason) = check.problem(record).await? {
            hide_unsupported(record, reason);
            stale_sources += 1;
        }
    }
    Ok(ListResult {
        records: page.records,
        next: page.next,
        hidden: page.hidden,
        limit,
        stale_sources,
    })
}

/// `conflicts` with the machine's own [`Locations`].
pub async fn conflicts(
    root: &Path,
    pool: &SqlitePool,
    state: Option<ConflictState>,
    caller: &ServiceCaller,
) -> Result<ConflictsResult> {
    conflicts_in(&Locations::current(), root, pool, state, caller).await
}

/// Conflicts in `state` (all when `None`) whose both sides the caller may
/// read. Empty when the project has no store yet.
pub async fn conflicts_in(
    locations: &Locations,
    root: &Path,
    pool: &SqlitePool,
    state: Option<ConflictState>,
    caller: &ServiceCaller,
) -> Result<ConflictsResult> {
    locations.gate(root).require()?;
    caller.require_read()?;
    let limits = locations.limits(root).limits;
    let Some((key, store)) = readable_store(locations, root, pool, limits).await? else {
        return Ok(ConflictsResult {
            state,
            conflicts: Vec::new(),
        });
    };
    let found = store.conflicts(&caller.for_project(&key), state).await;
    store.close().await;
    Ok(ConflictsResult {
        state,
        conflicts: found?,
    })
}

/// `resolve_conflict` with the machine's own [`Locations`].
pub async fn resolve_conflict(
    root: &Path,
    pool: &SqlitePool,
    conflict_id: &str,
    resolution: &str,
    caller: &ServiceCaller,
) -> Result<ResolveResult> {
    resolve_conflict_in(
        &Locations::current(),
        root,
        pool,
        conflict_id,
        resolution,
        caller,
    )
    .await
}

/// Record a person's resolution of a conflict whose both sides the caller
/// may read, then run a refresh-only consolidation so the two records'
/// eligibility is recomputed (P06-R03: the store only lifts `conflicted`).
///
/// The engine has no refresh of named records, so the refresh is a run with
/// `refresh_all`: it recomputes every record that is not invalidated from
/// its sources, which includes the two. When that run cannot happen (another
/// run holds the lock, say) the resolution stays recorded and
/// [`ResolveResult::refresh_error`] says why.
pub async fn resolve_conflict_in(
    locations: &Locations,
    root: &Path,
    pool: &SqlitePool,
    conflict_id: &str,
    resolution: &str,
    caller: &ServiceCaller,
) -> Result<ResolveResult> {
    locations.gate(root).require()?;
    check_id(conflict_id, "conflict id")?;
    caller.require_read()?;
    let resolution = resolution.trim();
    if resolution.is_empty() {
        return Err(KnowledgeError::Invalid("resolution is required".into()));
    }
    if resolution.chars().count() > MAX_RESOLUTION_CHARS {
        return Err(KnowledgeError::Invalid(format!(
            "resolution must be at most {MAX_RESOLUTION_CHARS} characters"
        )));
    }
    if secrets::scan(resolution).is_some() {
        return Err(KnowledgeError::Invalid(
            "the resolution looks like it contains a secret".into(),
        ));
    }
    let limits = locations.limits(root).limits;
    let Some((key, store)) = existing_store(locations, root, pool, limits).await? else {
        return Err(not_found_conflict(conflict_id));
    };
    // A binding that cannot be read stops only the refresh, as any other
    // refresh failure does: the resolution is still recorded.
    let refresh_sources = run_source_options(locations, root, pool, &key, &limits).await;
    let outcome = resolve_on(
        &store,
        &key,
        pool,
        refresh_sources,
        conflict_id,
        resolution,
        caller,
    )
    .await;
    store.close().await;
    outcome
}

fn not_found_conflict(conflict_id: &str) -> KnowledgeError {
    KnowledgeError::NotFound(format!("no conflict {conflict_id}"))
}

async fn resolve_on(
    store: &KnowledgeStore,
    key: &ProjectKey,
    pool: &SqlitePool,
    refresh_sources: Result<SourceOptions>,
    conflict_id: &str,
    resolution: &str,
    caller: &ServiceCaller,
) -> Result<ResolveResult> {
    let visible = store.conflicts(&caller.for_project(key), None).await?;
    if !visible
        .iter()
        .any(|conflict| conflict.conflict_id == conflict_id)
    {
        return Err(not_found_conflict(conflict_id));
    }
    let mut batch = store.batch(None).await?;
    let conflict = batch
        .resolve_conflict(conflict_id, resolution, now_ms())
        .await?;
    batch.commit().await?;

    let refresh_options = RunOptions {
        refresh_all: true,
        ..RunOptions::default()
    };
    let (refresh, refresh_error) = match refresh_sources {
        Ok(source_options) => {
            let sources = all_sources(pool, source_options);
            match run_consolidation(store, &sources, refresh_options).await {
                Ok(report) => (Some(report), None),
                Err(error) => (None, Some(error.to_string())),
            }
        }
        Err(error) => (None, Some(error.to_string())),
    };
    Ok(ResolveResult {
        conflict,
        refresh,
        refresh_error,
    })
}

// ---- Datasets (P07-R04, plan decisions 8 to 10) ----

/// Items `dataset_show` returns at most.
pub const MAX_SHOWN_ITEMS: u32 = 200;

impl Locations {
    /// The reflections directory of `project`, beside its knowledge store.
    pub fn reflections_dir(&self, project: &ProjectKey) -> Result<PathBuf> {
        self.learned_memory_root
            .as_ref()
            .map(|root| root.join(project.directory_name()).join(REFLECTIONS_DIR))
            .ok_or_else(|| KnowledgeError::Io("no home directory".into()))
    }

    /// The dataset limits for the project at `root`.
    pub fn dataset_limits(&self, root: &Path) -> LoadedDatasetLimits {
        config::load_dataset_limits(self.machine_config.as_deref(), root)
    }
}

/// One dataset as `dataset_list` shows it. Ids and counts only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatasetEntry {
    pub dataset_version: String,
    pub state: DatasetState,
    pub item_count: u64,
    pub created_at_ms: i64,
    pub revoked_reason: Option<RevocationReason>,
    pub revoked_at_ms: Option<i64>,
    /// The manifest is on disk and verifies.
    pub manifest_present: bool,
    /// Items files are on disk (never for a revoked dataset).
    pub items_present: bool,
    /// `{category: {partition: n}}` from the manifest; empty without one.
    pub counts: BTreeMap<String, BTreeMap<String, u64>>,
}

/// What `dataset_list` returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatasetListResult {
    /// The project key, when the project has one.
    pub project_key: Option<String>,
    /// Newest first.
    pub datasets: Vec<DatasetEntry>,
    /// Datasets whose access scope does not include this caller. Counted,
    /// never listed.
    pub hidden: u64,
}

/// The manifest without its item list. No text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestSummary {
    pub schema_version: u32,
    pub dataset_version: String,
    pub project_key: String,
    pub created_at_ms: i64,
    pub generator_revisions: Vec<String>,
    #[serde(with = "crate::reflection::model::seed_text")]
    pub seed: u64,
    #[serde(with = "crate::reflection::model::seed_text")]
    pub held_out_seed: u64,
    pub configuration: DatasetConfiguration,
    pub knowledge_schema_version: u32,
    pub reflection_schema_version: u32,
    pub knowledge_event_seq: i64,
    pub item_count: u64,
    pub counts: BTreeMap<String, BTreeMap<String, u64>>,
    pub max_classification: Classification,
    /// The access scope is the whole project (no owner-only restriction).
    pub project_wide: bool,
    pub nondeterminism: Vec<String>,
    pub may_transfer: bool,
}

impl From<&DatasetManifest> for ManifestSummary {
    fn from(manifest: &DatasetManifest) -> Self {
        Self {
            schema_version: manifest.schema_version,
            dataset_version: manifest.dataset_version.clone(),
            project_key: manifest.project_key.clone(),
            created_at_ms: manifest.created_at_ms,
            generator_revisions: manifest.generator_revisions.clone(),
            seed: manifest.seed,
            held_out_seed: manifest.held_out_seed,
            configuration: manifest.configuration,
            knowledge_schema_version: manifest.knowledge_schema_version,
            reflection_schema_version: manifest.reflection_schema_version,
            knowledge_event_seq: manifest.knowledge_event_seq,
            item_count: manifest.item_count,
            counts: manifest.counts.clone(),
            max_classification: manifest.max_classification,
            project_wide: manifest.access.owner_only.is_none(),
            nondeterminism: manifest.nondeterminism.clone(),
            may_transfer: manifest.may_transfer,
        }
    }
}

/// One item `dataset_show` returns with its text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownItem {
    pub reflection_id: String,
    pub partition: Partition,
    pub category: ReflectionCategory,
    pub answer_kind: AnswerKind,
    pub question: String,
    pub answer: String,
    pub evidence_ids: Vec<String>,
}

/// What `dataset_show` returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatasetShowResult {
    pub dataset_version: String,
    pub state: DatasetStateRow,
    /// `None` when the manifest cannot be read; see `manifest_error`.
    pub manifest: Option<ManifestSummary>,
    pub manifest_error: Option<String>,
    /// The summary of the newest finished build that produced this
    /// version: the quality report, the regeneration counts and the row
    /// counts. No text.
    pub build_summary: Option<serde_json::Value>,
    /// Items with text, only when asked for (`items` > 0), and only those
    /// in the caller's access scope whose reflection is still valid and
    /// whose evidence is unchanged and readable by the caller.
    pub items: Vec<ShownItem>,
    /// Items looked at but not shown.
    pub items_withheld: u64,
    /// Why no items are shown, when asked for and none could be.
    pub items_note: Option<String>,
}

/// An evidence record of a dataset item that no longer holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StaleEvidence {
    pub reflection_id: String,
    pub knowledge_id: String,
    /// `missing` (gone, or not readable by this caller), `changed` (its
    /// content hash differs) or `not_active` (an answer item's evidence is
    /// no longer active).
    pub problem: String,
}

/// A dataset item whose reflection is no longer valid in the store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvalidReflection {
    pub reflection_id: String,
    /// The stored status; `None` when the row is gone.
    pub status: Option<ReflectionStatus>,
}

/// What `dataset_validate` found. Ids and reasons only. It writes nothing
/// and takes no lock: the next build's reconciliation revokes a built
/// dataset whose evidence or reflections no longer hold
/// (`revocation_pending`), and the next build's sweep removes the orphan
/// directories it counts (`orphan_dirs`, P07-C01-F04).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatasetValidateResult {
    pub dataset_version: String,
    pub state: DatasetState,
    pub revoked: bool,
    /// Everything holds: built, manifest and items verify, the recorded
    /// items match the manifest, every reflection is valid and every
    /// evidence record is unchanged.
    pub ok: bool,
    /// The manifest re-hashes to its version.
    pub manifest_ok: bool,
    pub manifest_error: Option<String>,
    /// The item count recorded in the store equals the manifest's.
    pub item_count_matches: bool,
    /// The items recorded in the store are exactly the manifest's, in the
    /// same partitions.
    pub recorded_items_match: bool,
    pub items_present: bool,
    /// Every items line matches the manifest hash; `None` when the items
    /// are deleted.
    pub items_ok: Option<bool>,
    pub items_error: Option<String>,
    pub items_checked: u64,
    pub evidence_checked: u64,
    pub stale_evidence: Vec<StaleEvidence>,
    pub invalid_reflections: Vec<InvalidReflection>,
    /// The dataset is `built` but its evidence or reflections no longer
    /// hold: the next build revokes it and deletes its items (P07-R06-F01).
    #[serde(default)]
    pub revocation_pending: bool,
    /// Dataset directories that no recorded dataset owns (left by a build
    /// that crashed between writing and committing). Counted only; the
    /// next real build removes them under its lock. A build running while
    /// validate reads may add its own not-yet-committed directory to the
    /// count.
    #[serde(default)]
    pub orphan_dirs: u64,
}

/// What `dataset_build` did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatasetBuildResult {
    pub project_key: String,
    /// What the dataset limits ignored on the way.
    pub warnings: Vec<String>,
    pub outcome: BuildOutcome,
}

fn check_dataset_version(dataset_version: &str) -> Result<()> {
    if is_dataset_version(dataset_version) {
        Ok(())
    } else {
        Err(KnowledgeError::Invalid(
            "a dataset version is ds_ followed by 32 lowercase hex digits".into(),
        ))
    }
}

fn not_found_dataset(dataset_version: &str) -> KnowledgeError {
    KnowledgeError::NotFound(format!("no dataset {dataset_version}"))
}

fn no_knowledge_store() -> KnowledgeError {
    KnowledgeError::NotFound(
        "this project has no knowledge store yet; run `ax learned-memory consolidate` first".into(),
    )
}

/// Whether items files of `dataset_version` are on disk.
fn items_present(datasets_dir: &Path, dataset_version: &str) -> bool {
    is_dataset_version(dataset_version)
        && Partition::ALL.iter().any(|partition| {
            datasets_dir
                .join(dataset_version)
                .join(partition.as_str())
                .join(ITEMS_FILE)
                .is_file()
        })
}

/// The project key and its reflections store opened read-only, when they
/// exist. Creates and writes nothing.
async fn readable_reflections(
    locations: &Locations,
    root: &Path,
    pool: &SqlitePool,
) -> Result<(Option<ProjectKey>, Option<ReflectionStore>)> {
    let Some(key) = existing_key(pool, root).await? else {
        return Ok((None, None));
    };
    let dir = locations.reflections_dir(&key)?;
    let store = ReflectionStore::open_read_only_at(&dir, &key).await?;
    Ok((Some(key), store))
}

/// The summary of the newest finished build that recorded
/// `dataset_version`. Reads only.
async fn build_summary_for(
    store: &ReflectionStore,
    dataset_version: &str,
) -> Result<Option<serde_json::Value>> {
    let text: Option<String> = sqlx::query_scalar(
        "SELECT summary_json FROM builds
          WHERE dataset_version = ? AND state = 'finished' AND summary_json IS NOT NULL
          ORDER BY started_at_ms DESC, build_id DESC LIMIT 1",
    )
    .bind(dataset_version)
    .fetch_optional(store.pool())
    .await?;
    Ok(match text {
        Some(text) => Some(serde_json::from_str(&text)?),
        None => None,
    })
}

/// `dataset_list` with the machine's own [`Locations`].
pub async fn dataset_list(
    root: &Path,
    pool: &SqlitePool,
    caller: &ServiceCaller,
) -> Result<DatasetListResult> {
    dataset_list_in(&Locations::current(), root, pool, caller).await
}

/// Every dataset of the project, newest first, with its state and counts.
/// Empty when the project has no reflections store. Writes nothing.
pub async fn dataset_list_in(
    locations: &Locations,
    root: &Path,
    pool: &SqlitePool,
    caller: &ServiceCaller,
) -> Result<DatasetListResult> {
    locations.gate(root).require()?;
    caller.require_read()?;
    let (key, store) = readable_reflections(locations, root, pool).await?;
    let mut result = DatasetListResult {
        project_key: key.map(|key| key.key),
        datasets: Vec::new(),
        hidden: 0,
    };
    let Some(store) = store else {
        return Ok(result);
    };
    let listed = list_datasets(&store, caller, &mut result).await;
    store.close().await;
    listed.map(|()| result)
}

async fn list_datasets(
    store: &ReflectionStore,
    caller: &ServiceCaller,
    result: &mut DatasetListResult,
) -> Result<()> {
    let datasets_dir = store.datasets_dir();
    for row in store.datasets(None).await? {
        let manifest = read_manifest(&datasets_dir, &row.dataset_version).ok();
        if manifest
            .as_ref()
            .is_some_and(|manifest| !manifest.access.owner_permits(caller.principal.as_deref()))
        {
            result.hidden += 1;
            continue;
        }
        result.datasets.push(DatasetEntry {
            items_present: items_present(&datasets_dir, &row.dataset_version),
            manifest_present: manifest.is_some(),
            counts: manifest.map(|manifest| manifest.counts).unwrap_or_default(),
            dataset_version: row.dataset_version,
            state: row.state,
            item_count: row.item_count,
            created_at_ms: row.created_at_ms,
            revoked_reason: row.revoked_reason,
            revoked_at_ms: row.revoked_at_ms,
        });
    }
    Ok(())
}

/// `dataset_show` with the machine's own [`Locations`].
pub async fn dataset_show(
    root: &Path,
    pool: &SqlitePool,
    dataset_version: &str,
    items: u32,
    caller: &ServiceCaller,
) -> Result<DatasetShowResult> {
    dataset_show_in(
        &Locations::current(),
        root,
        pool,
        dataset_version,
        items,
        caller,
    )
    .await
}

/// One dataset: its state, its manifest without the item list, and the
/// summary (quality report) of the build that made it. With `items` > 0,
/// up to that many items (at most [`MAX_SHOWN_ITEMS`]) with their question
/// and answer, read from the dataset's own items file (never from the
/// reflections store, whose row a later build may change; a build never
/// overwrites the row of a built dataset's item with a rejection,
/// P07-R06-F19), each only when the caller's principal is within the item's
/// access scope, its reflection is still valid, and every evidence record is
/// unchanged and readable by the caller through the knowledge store's
/// checked reads (T1). `not_found` when the dataset does not exist or its
/// scope excludes the caller. Writes nothing.
pub async fn dataset_show_in(
    locations: &Locations,
    root: &Path,
    pool: &SqlitePool,
    dataset_version: &str,
    items: u32,
    caller: &ServiceCaller,
) -> Result<DatasetShowResult> {
    locations.gate(root).require()?;
    check_dataset_version(dataset_version)?;
    caller.require_read()?;
    let (Some(key), Some(store)) = readable_reflections(locations, root, pool).await? else {
        return Err(not_found_dataset(dataset_version));
    };
    let limits = locations.limits(root).limits;
    let lease = match current_lease(locations, root, pool, &key).await {
        Ok(lease) => lease,
        Err(error) => {
            store.close().await;
            return Err(error);
        }
    };
    let shown = show_dataset(
        DatasetReader {
            locations,
            key: &key,
            store: &store,
            pool,
            lease,
            limits,
        },
        dataset_version,
        items.min(MAX_SHOWN_ITEMS),
        caller,
    )
    .await;
    store.close().await;
    shown
}

/// What `dataset_show` reads from: the project, its reflections store, the
/// project `ax.db` and the replica lease for the read-time source check,
/// and the store limits.
struct DatasetReader<'a> {
    locations: &'a Locations,
    key: &'a ProjectKey,
    store: &'a ReflectionStore,
    pool: &'a SqlitePool,
    lease: ReplicaLease,
    limits: StoreLimits,
}

async fn show_dataset(
    reader: DatasetReader<'_>,
    dataset_version: &str,
    limit: u32,
    caller: &ServiceCaller,
) -> Result<DatasetShowResult> {
    let DatasetReader {
        locations,
        key,
        store,
        pool,
        lease,
        limits,
    } = reader;
    let principal = caller.principal.as_deref();
    let Some(state) = store.dataset_state(dataset_version).await? else {
        return Err(not_found_dataset(dataset_version));
    };
    let datasets_dir = store.datasets_dir();
    let (manifest, manifest_error) = match read_manifest(&datasets_dir, dataset_version) {
        Ok(manifest) => (Some(manifest), None),
        Err(error) => (None, Some(error.to_string())),
    };
    if manifest
        .as_ref()
        .is_some_and(|manifest| !manifest.access.owner_permits(principal))
    {
        return Err(not_found_dataset(dataset_version));
    }
    let mut result = DatasetShowResult {
        dataset_version: dataset_version.to_string(),
        manifest: manifest.as_ref().map(ManifestSummary::from),
        manifest_error,
        build_summary: build_summary_for(store, dataset_version).await?,
        items: Vec::new(),
        items_withheld: 0,
        items_note: None,
        state,
    };
    if limit == 0 {
        return Ok(result);
    }
    if result.state.state != DatasetState::Built {
        result.items_note = Some("the dataset is revoked; its items are deleted".into());
        return Ok(result);
    }
    let Some(manifest) = manifest else {
        result.items_note = Some("the manifest cannot be read; no items are shown".into());
        return Ok(result);
    };
    let partitions = match read_items(&datasets_dir, &manifest) {
        Ok(partitions) => partitions,
        Err(error) => {
            result.items_note = Some(error.to_string());
            return Ok(result);
        }
    };
    let knowledge =
        KnowledgeStore::open_read_only_at(&locations.knowledge_dir(key)?, key, limits).await?;
    let store_caller = caller.for_project(key);
    let mut check = SourceCheck::new(pool, lease);
    let mut shown: Result<()> = Ok(());
    'items: for (partition, list) in &partitions {
        for item in list {
            if result.items.len() >= limit as usize {
                break 'items;
            }
            let readable = item_readable(
                item,
                store,
                knowledge.as_ref(),
                &store_caller,
                principal,
                &mut check,
            )
            .await;
            match readable {
                Ok(true) => result.items.push(ShownItem {
                    reflection_id: item.reflection_id.clone(),
                    partition: *partition,
                    category: item.category,
                    answer_kind: item.answer_kind,
                    question: item.question.clone().unwrap_or_default(),
                    answer: item.answer.clone().unwrap_or_default(),
                    evidence_ids: item.evidence_ids.clone(),
                }),
                Ok(false) => result.items_withheld += 1,
                Err(error) => {
                    shown = Err(error);
                    break 'items;
                }
            }
        }
    }
    if let Some(knowledge) = knowledge {
        knowledge.close().await;
    }
    shown?;
    if result.items.is_empty() && result.items_withheld > 0 {
        result.items_note = Some(
            "no item may be shown: their reflections or evidence changed, or are not readable by this caller"
                .into(),
        );
    }
    Ok(result)
}

/// Whether the text of the dataset item `item` may be returned to
/// `caller`: also never when an evidence record has a source that is gone
/// from the project `ax.db` (P14 decision 3).
async fn item_readable(
    item: &Reflection,
    store: &ReflectionStore,
    knowledge: Option<&KnowledgeStore>,
    caller: &KnowledgeCaller,
    principal: Option<&str>,
    check: &mut SourceCheck<'_>,
) -> Result<bool> {
    if !item.access.owner_permits(principal) || item.question.is_none() || item.answer.is_none() {
        return Ok(false);
    }
    match store.get(&item.reflection_id).await? {
        Some(stored) if stored.status == ReflectionStatus::Valid => {}
        _ => return Ok(false),
    }
    let Some(knowledge) = knowledge else {
        return Ok(false);
    };
    for (knowledge_id, hash) in item
        .evidence_ids
        .iter()
        .zip(item.evidence_content_hashes.iter())
    {
        match knowledge.read(caller, knowledge_id).await? {
            Some(record)
                if &record.content_hash == hash
                    && !matches!(
                        record.status,
                        KnowledgeStatus::Invalidated | KnowledgeStatus::Quarantined
                    ) =>
            {
                if !check.holds(&record).await? {
                    return Ok(false);
                }
            }
            _ => return Ok(false),
        }
    }
    Ok(true)
}

/// `dataset_validate` with the machine's own [`Locations`].
pub async fn dataset_validate(
    root: &Path,
    pool: &SqlitePool,
    dataset_version: &str,
    caller: &ServiceCaller,
) -> Result<DatasetValidateResult> {
    dataset_validate_in(&Locations::current(), root, pool, dataset_version, caller).await
}

/// Re-verify one dataset: the manifest hash, every items line against the
/// manifest, the items the store recorded, that every reflection is still
/// valid, and that every evidence record still exists with the content
/// hash it had (and, for answer items, is still active), through the
/// knowledge store's checked reads: a reconciliation of this dataset
/// against the current knowledge. Reports revoked and stale parts, and
/// whether the next build will revoke it, and counts dataset directories
/// that no recorded dataset owns. It changes no row, removes nothing and
/// never takes the build lock, so it cannot make a concurrent build fail
/// `busy` (P07-C01-F04); the sweep runs in builds only. `not_found`
/// when the dataset does not exist or its scope excludes the caller.
pub async fn dataset_validate_in(
    locations: &Locations,
    root: &Path,
    pool: &SqlitePool,
    dataset_version: &str,
    caller: &ServiceCaller,
) -> Result<DatasetValidateResult> {
    locations.gate(root).require()?;
    check_dataset_version(dataset_version)?;
    caller.require_read()?;
    let (Some(key), Some(store)) = readable_reflections(locations, root, pool).await? else {
        return Err(not_found_dataset(dataset_version));
    };
    let limits = locations.limits(root).limits;
    // The same read-time source check as `show`, `list` and
    // `dataset_show` (P14-R10-F03): training validates with this function
    // before it starts and before it packages.
    let validated = match current_lease(locations, root, pool, &key).await {
        Ok(lease) => {
            let mut check = SourceCheck::new(pool, lease);
            validate_dataset(
                locations,
                &key,
                &store,
                limits,
                dataset_version,
                caller,
                &mut check,
            )
            .await
        }
        Err(error) => Err(error),
    };
    let validated = match validated {
        Ok(mut result) => {
            result.orphan_dirs = count_orphan_dirs(&store).await;
            Ok(result)
        }
        Err(error) => Err(error),
    };
    store.close().await;
    validated
}

/// How many dataset directories no recorded dataset owns (P07-R06-F04),
/// without removing any and without the build lock (P07-C01-F04: a read
/// must not hold the lock a build needs). The build's own sweep removes
/// them. Best effort: 0 when the directory or the rows cannot be read.
async fn count_orphan_dirs(store: &ReflectionStore) -> u64 {
    let Ok(rows) = store.datasets(None).await else {
        return 0;
    };
    let recorded: BTreeSet<String> = rows.into_iter().map(|row| row.dataset_version).collect();
    let Ok(entries) = std::fs::read_dir(store.datasets_dir()) else {
        return 0;
    };
    entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false))
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            is_dataset_version(&name) && !recorded.contains(&name)
        })
        .count() as u64
}

async fn validate_dataset(
    locations: &Locations,
    key: &ProjectKey,
    store: &ReflectionStore,
    limits: StoreLimits,
    dataset_version: &str,
    caller: &ServiceCaller,
    check: &mut SourceCheck<'_>,
) -> Result<DatasetValidateResult> {
    let Some(state) = store.dataset_state(dataset_version).await? else {
        return Err(not_found_dataset(dataset_version));
    };
    let datasets_dir = store.datasets_dir();
    let mut result = DatasetValidateResult {
        dataset_version: dataset_version.to_string(),
        state: state.state,
        revoked: state.state == DatasetState::Revoked,
        ok: false,
        manifest_ok: false,
        manifest_error: None,
        item_count_matches: false,
        recorded_items_match: false,
        items_present: items_present(&datasets_dir, dataset_version),
        items_ok: None,
        items_error: None,
        items_checked: 0,
        evidence_checked: 0,
        stale_evidence: Vec::new(),
        invalid_reflections: Vec::new(),
        revocation_pending: false,
        orphan_dirs: 0,
    };
    let manifest = match read_manifest(&datasets_dir, dataset_version) {
        Ok(manifest) => manifest,
        Err(error) => {
            result.manifest_error = Some(error.to_string());
            return Ok(result);
        }
    };
    if !manifest.access.owner_permits(caller.principal.as_deref()) {
        return Err(not_found_dataset(dataset_version));
    }
    result.manifest_ok = true;
    result.item_count_matches = manifest.item_count == state.item_count;

    if result.items_present {
        match read_items(&datasets_dir, &manifest) {
            Ok(partitions) => {
                result.items_ok = Some(true);
                result.items_checked = partitions.values().map(|list| list.len() as u64).sum();
            }
            Err(error) => {
                result.items_ok = Some(false);
                result.items_error = Some(error.to_string());
            }
        }
    }

    let recorded: BTreeMap<String, Partition> = store
        .dataset_items(dataset_version)
        .await?
        .into_iter()
        .collect();
    let listed: BTreeMap<String, Partition> = manifest
        .items
        .iter()
        .map(|item| (item.reflection_id.clone(), item.partition))
        .collect();
    result.recorded_items_match = recorded == listed;

    for item in &manifest.items {
        match store.get(&item.reflection_id).await? {
            Some(stored) if stored.status == ReflectionStatus::Valid => {}
            other => result.invalid_reflections.push(InvalidReflection {
                reflection_id: item.reflection_id.clone(),
                status: other.map(|stored| stored.status),
            }),
        }
    }

    let knowledge =
        KnowledgeStore::open_read_only_at(&locations.knowledge_dir(key)?, key, limits).await?;
    let store_caller = caller.for_project(key);
    let checked = check_evidence(
        &manifest,
        knowledge.as_ref(),
        &store_caller,
        check,
        &mut result,
    )
    .await;
    if let Some(knowledge) = knowledge {
        knowledge.close().await;
    }
    checked?;

    result.revocation_pending = state.state == DatasetState::Built
        && (!result.stale_evidence.is_empty() || !result.invalid_reflections.is_empty());
    result.ok = state.state == DatasetState::Built
        && result.manifest_ok
        && result.item_count_matches
        && result.recorded_items_match
        && result.items_ok == Some(true)
        && result.stale_evidence.is_empty()
        && result.invalid_reflections.is_empty();
    Ok(result)
}

/// What `check_evidence` learned of one evidence record.
struct EvidenceState {
    content_hash: String,
    status: KnowledgeStatus,
    /// Why a source of a record that still carries text no longer holds
    /// (the read-time source check, P14-R10-F03); `None` when it holds or
    /// the record carries no text.
    source_problem: Option<InvalidationReason>,
}

/// Check every evidence record of every manifest item, reading each once,
/// and run the read-time source check over every evidence record that
/// still carries text (P14-R10-F03): a source that is gone (purged,
/// deleted) or a replica-origin source the lease no longer admits makes the
/// evidence stale (`source_missing` / `source_revoked`) before any run
/// invalidates the record, so training refuses the dataset.
async fn check_evidence(
    manifest: &DatasetManifest,
    knowledge: Option<&KnowledgeStore>,
    caller: &KnowledgeCaller,
    check: &mut SourceCheck<'_>,
    result: &mut DatasetValidateResult,
) -> Result<()> {
    // Knowledge id → what the caller may read of it.
    let mut seen: HashMap<String, Option<EvidenceState>> = HashMap::new();
    for item in &manifest.items {
        let answer_item = item.category.answer_kind() == AnswerKind::Answer;
        for evidence in &item.evidence {
            result.evidence_checked += 1;
            if !seen.contains_key(&evidence.knowledge_id) {
                let record = match knowledge {
                    Some(knowledge) => knowledge.read(caller, &evidence.knowledge_id).await?,
                    None => None,
                };
                let found = match record {
                    Some(record) => {
                        let source_problem = if record.status.keeps_statement() {
                            check.problem(&record).await?
                        } else {
                            None
                        };
                        Some(EvidenceState {
                            content_hash: record.content_hash,
                            status: record.status,
                            source_problem,
                        })
                    }
                    None => None,
                };
                seen.insert(evidence.knowledge_id.clone(), found);
            }
            let problem = match seen.get(&evidence.knowledge_id).and_then(Option::as_ref) {
                None => Some("missing"),
                Some(state) if state.content_hash != evidence.content_hash => Some("changed"),
                Some(state) if answer_item && state.status != KnowledgeStatus::Active => {
                    Some("not_active")
                }
                Some(EvidenceState {
                    source_problem: Some(reason),
                    ..
                }) => Some(reason.as_str()),
                Some(_) => None,
            };
            if let Some(problem) = problem {
                result.stale_evidence.push(StaleEvidence {
                    reflection_id: item.reflection_id.clone(),
                    knowledge_id: evidence.knowledge_id.clone(),
                    problem: problem.to_string(),
                });
            }
        }
    }
    Ok(())
}

/// `dataset_build` with the machine's own [`Locations`].
pub async fn dataset_build(
    root: &Path,
    pool: &SqlitePool,
    seed: Option<u64>,
    dry_run: bool,
    caller: &ServiceCaller,
) -> Result<DatasetBuildResult> {
    dataset_build_in(&Locations::current(), root, pool, seed, dry_run, caller).await
}

/// Build a reflection dataset from the project's knowledge store
/// (`crate::dataset::build`). `prohibited` while learned memory is off;
/// `not_found` without a knowledge store; `busy` while another build holds
/// the project's build lock; `invalid` when the split fails the leakage
/// check. The seed defaults to [`crate::dataset::DEFAULT_SEED`].
///
/// A dry run writes nothing: the knowledge store is opened without any
/// write (its one read batch is rolled back), an existing reflections store
/// read-only, and without one a temporary store under the learned-memory
/// root is used and deleted afterwards. It creates no reflections directory
/// and no lock file: it takes the build lock only when the lock file
/// already exists (P07-R06-F17).
///
/// `_caller` is not consulted: the surface decides who may build (the
/// admin tier remotely).
pub async fn dataset_build_in(
    locations: &Locations,
    root: &Path,
    pool: &SqlitePool,
    seed: Option<u64>,
    dry_run: bool,
    _caller: &ServiceCaller,
) -> Result<DatasetBuildResult> {
    locations.gate(root).require()?;
    let loaded = locations.dataset_limits(root);
    let store_limits = locations.limits(root).limits;
    let options = BuildOptions {
        seed: seed.unwrap_or(DEFAULT_SEED),
        held_out_seed: None,
        dry_run,
        created_at_ms: now_ms(),
        limits: loaded.limits,
    };
    let Some(key) = existing_key(pool, root).await? else {
        return Err(no_knowledge_store());
    };
    let knowledge_dir = locations.knowledge_dir(&key)?;
    let reflections_dir = locations.reflections_dir(&key)?;
    let outcome = if dry_run {
        let Some(knowledge) =
            KnowledgeStore::open_unchanged_at(&knowledge_dir, &key, store_limits).await?
        else {
            return Err(no_knowledge_store());
        };
        let outcome = dry_run_build(locations, &key, &knowledge, &reflections_dir, options).await;
        knowledge.close().await;
        outcome?
    } else {
        let Some(knowledge) =
            KnowledgeStore::open_existing_at(&knowledge_dir, &key, store_limits).await?
        else {
            return Err(no_knowledge_store());
        };
        let outcome = match ReflectionStore::open_at(&reflections_dir, &key).await {
            Ok(reflections) => {
                let outcome = build_dataset(&knowledge, &reflections, options).await;
                reflections.close().await;
                outcome
            }
            Err(error) => Err(error),
        };
        knowledge.close().await;
        outcome?
    };
    Ok(DatasetBuildResult {
        project_key: key.key.clone(),
        warnings: loaded.warnings,
        outcome,
    })
}

/// A dry-run build: on the existing reflections store opened read-only,
/// or on a temporary one that is deleted afterwards.
async fn dry_run_build(
    locations: &Locations,
    key: &ProjectKey,
    knowledge: &KnowledgeStore,
    reflections_dir: &Path,
    options: BuildOptions,
) -> Result<BuildOutcome> {
    if let Some(reflections) = ReflectionStore::open_read_only_at(reflections_dir, key).await? {
        let outcome = build_dataset(knowledge, &reflections, options).await;
        reflections.close().await;
        return outcome;
    }
    let root = locations
        .learned_memory_root
        .as_ref()
        .ok_or_else(|| KnowledgeError::Io("no home directory".into()))?;
    let scratch = ScratchDir::new(root)?;
    let dir = scratch.store_dir()?.with_file_name(REFLECTIONS_DIR);
    let reflections = ReflectionStore::open_at(&dir, key).await?;
    let outcome = build_dataset(knowledge, &reflections, options).await;
    reflections.close().await;
    drop(scratch);
    outcome
}

// ---- Read-time source re-check (P14 decision 3, finding F05) ----

/// The code-graph edge kinds the graph source serves (`sources::graph`):
/// an edge source id is `<source>|<kind>|<target>`.
const GRAPH_EDGE_KINDS: [&str; 6] = [
    "calls",
    "imports",
    "extends",
    "implements",
    "overrides",
    "instantiates",
];

/// What the read-time check found for one source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SourceState {
    /// Present, and admitted by the replica lease when it is replica-origin.
    Present,
    /// Gone, tombstoned, or its id does not parse.
    Missing,
    /// A replica-origin memory while the replica lease does not admit
    /// replica sources (OD-37 answer 5, P14-R10-F04).
    Revoked,
}

impl SourceState {
    fn found(found: bool) -> Self {
        if found {
            SourceState::Present
        } else {
            SourceState::Missing
        }
    }
}

/// Checks the sources of records against the project `ax.db` and this
/// checkout's replica lease (module documentation). Reads only; each
/// distinct source is looked up once per check, with one indexed query, and
/// each table's existence once.
struct SourceCheck<'a> {
    pool: &'a SqlitePool,
    /// Whether the replica lease admits replica-origin sources, judged once
    /// per check by the caller ([`current_lease`]).
    admits_replica_sources: bool,
    tables: HashMap<&'static str, bool>,
    present: HashMap<String, SourceState>,
}

impl<'a> SourceCheck<'a> {
    fn new(pool: &'a SqlitePool, lease: ReplicaLease) -> Self {
        Self {
            pool,
            admits_replica_sources: lease.admits_replica_sources(),
            tables: HashMap::new(),
            present: HashMap::new(),
        }
    }

    /// Whether every source of `record` is still present and admitted.
    async fn holds(&mut self, record: &KnowledgeRecord) -> Result<bool> {
        Ok(self.problem(record).await?.is_none())
    }

    /// Why `record` no longer holds, `None` when every source is present
    /// and admitted: `source_missing` when a source is gone (it wins), else
    /// `source_revoked` when a replica-origin source is not admitted by the
    /// lease. A record without sources, or with a source id that does not
    /// parse, does not hold (fail closed: the engine invalidates a record
    /// that lost its last source, so a record with text always has one).
    async fn problem(&mut self, record: &KnowledgeRecord) -> Result<Option<InvalidationReason>> {
        if record.source_ids.is_empty() {
            return Ok(Some(InvalidationReason::SourceMissing));
        }
        let mut revoked = false;
        for qualified in &record.source_ids {
            match self.source_state(qualified).await? {
                SourceState::Present => {}
                SourceState::Missing => return Ok(Some(InvalidationReason::SourceMissing)),
                SourceState::Revoked => revoked = true,
            }
        }
        Ok(revoked.then_some(InvalidationReason::SourceRevoked))
    }

    async fn source_state(&mut self, qualified: &str) -> Result<SourceState> {
        if let Some(found) = self.present.get(qualified) {
            return Ok(*found);
        }
        let found = match SourceRef::parse_qualified(qualified) {
            Some(source) => self.lookup(&source).await?,
            None => SourceState::Missing,
        };
        self.present.insert(qualified.to_string(), found);
        Ok(found)
    }

    async fn table(&mut self, name: &'static str) -> Result<bool> {
        if let Some(found) = self.tables.get(name) {
            return Ok(*found);
        }
        let found: Option<i64> =
            sqlx::query_scalar("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1")
                .bind(name)
                .fetch_optional(self.pool)
                .await?;
        self.tables.insert(name, found.is_some());
        Ok(found.is_some())
    }

    /// One indexed lookup. A source whose table does not exist is missing.
    async fn lookup(&mut self, source: &SourceRef) -> Result<SourceState> {
        let id = source.id.as_str();
        match source.kind {
            SourceKind::Memory => self.memory_state(id).await,
            _ => self.lookup_present(source).await.map(SourceState::found),
        }
    }

    /// A memory: missing when gone or tombstoned; revoked when it is
    /// replica-origin (`sources::memory::is_replica_origin`) and the lease
    /// does not admit replica sources.
    async fn memory_state(&mut self, id: &str) -> Result<SourceState> {
        if !self.table("memories").await? {
            return Ok(SourceState::Missing);
        }
        let sql = if self.table("memory_tombstones").await? {
            "SELECT m.source FROM memories m WHERE m.id = ?1
                AND NOT EXISTS (SELECT 1 FROM memory_tombstones t WHERE t.memory_id = ?1)"
        } else {
            "SELECT source FROM memories WHERE id = ?1"
        };
        let source: Option<String> = sqlx::query_scalar(sql)
            .bind(id.to_string())
            .fetch_optional(self.pool)
            .await?;
        Ok(match source {
            None => SourceState::Missing,
            Some(source)
                if !self.admits_replica_sources
                    && crate::sources::memory::is_replica_origin(id, &source) =>
            {
                SourceState::Revoked
            }
            Some(_) => SourceState::Present,
        })
    }

    /// Whether a source that is not a memory is still present.
    async fn lookup_present(&mut self, source: &SourceRef) -> Result<bool> {
        let id = source.id.as_str();
        match source.kind {
            SourceKind::Memory => Ok(self.memory_state(id).await? == SourceState::Present),
            SourceKind::SpecRevision => {
                self.revision_exists(
                    "spec_revisions",
                    "SELECT 1 FROM spec_revisions WHERE spec_id = ?1 AND version = ?2",
                    id,
                )
                .await
            }
            SourceKind::PlanRevision => {
                self.revision_exists(
                    "plan_revisions",
                    "SELECT 1 FROM plan_revisions WHERE plan_id = ?1 AND version = ?2",
                    id,
                )
                .await
            }
            SourceKind::CodeRelationship => {
                if !self.table("edges").await? {
                    return Ok(false);
                }
                for kind in GRAPH_EDGE_KINDS {
                    let needle = format!("|{kind}|");
                    for (at, _) in id.match_indices(needle.as_str()) {
                        let (from, to) = (&id[..at], &id[at + needle.len()..]);
                        if self
                            .exists(
                                "SELECT 1 FROM edges WHERE source = ?1 AND kind = ?2 AND target = ?3",
                                &[from, kind, to],
                            )
                            .await?
                        {
                            return Ok(true);
                        }
                    }
                }
                Ok(false)
            }
            SourceKind::SessionOutcome => {
                if !self.table("agent_turns").await? {
                    return Ok(false);
                }
                self.exists(
                    "SELECT 1 FROM agent_turns
                      WHERE id = ?1 AND outcome IS NOT NULL AND TRIM(outcome) != ''",
                    &[id],
                )
                .await
            }
        }
    }

    /// `<artifact id>@<version>` in `table`.
    async fn revision_exists(
        &mut self,
        table: &'static str,
        sql: &'static str,
        id: &str,
    ) -> Result<bool> {
        let Some((artifact, version)) = id.rsplit_once('@') else {
            return Ok(false);
        };
        let Ok(version) = version.parse::<i64>() else {
            return Ok(false);
        };
        if artifact.is_empty() || !self.table(table).await? {
            return Ok(false);
        }
        let found: Option<i64> = sqlx::query_scalar(sql)
            .bind(artifact.to_string())
            .bind(version)
            .fetch_optional(self.pool)
            .await?;
        Ok(found.is_some())
    }

    async fn exists(&self, sql: &'static str, binds: &[&str]) -> Result<bool> {
        let mut query = sqlx::query_scalar::<_, i64>(sql);
        for value in binds {
            query = query.bind(value.to_string());
        }
        Ok(query.fetch_optional(self.pool).await?.is_some())
    }
}

/// The answer for a record whose source is gone (`source_missing`) or no
/// longer admitted by the replica lease (`source_revoked`): no statement,
/// `invalidated` with `reason`, not eligible. Only the answer changes; the
/// store is not written.
fn hide_unsupported(record: &mut KnowledgeRecord, reason: InvalidationReason) {
    record.statement = None;
    record.status = KnowledgeStatus::Invalidated;
    record.status_reason = Some(reason.as_str().to_string());
    record.training_eligible = false;
}

// ---- affected and sweep (P14 decision 4) ----

/// Longest `sourceId` `affected` accepts, in bytes.
pub const MAX_SOURCE_ID_BYTES: usize = 1024;

/// What `sweep` answers for its model step: there is no model to retrain or
/// erase yet (OD-26).
pub const SWEEP_MODEL_STEP: &str = "deferred (OD-26)";

/// The adapter step of `affected` and `sweep`, passed in by the surface so
/// ax-knowledge keeps no ax-training dependency. Ids and counts only.
pub trait AdapterStep: Sync {
    /// The ids of the draft adapters trained on one of `datasets` that are
    /// not revoked yet, sorted. Writes nothing.
    fn adapters_for(
        &self,
        project: &ProjectKey,
        datasets: &BTreeSet<String>,
    ) -> Result<Vec<String>>;

    /// Mark the draft adapters trained on one of `datasets` revoked; a dry
    /// run reports what it would mark and writes nothing.
    fn revoke(
        &self,
        project: &ProjectKey,
        datasets: &BTreeSet<String>,
        dry_run: bool,
    ) -> Result<AdapterSweep>;
}

/// What the adapter step of `sweep` did (or would do).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterSweep {
    /// Adapters newly marked revoked (in a dry run: that would be), sorted.
    pub revoked: Vec<String>,
    /// Adapters of a revoked dataset that were already marked.
    pub already_revoked: u64,
    /// Adapter manifests that could not be read; left as they are.
    pub unreadable: u64,
}

/// What depends on one source: ids only, never text (P14 decision 4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AffectedResult {
    /// The source, qualified (`<kind>:<id>`).
    pub source_id: String,
    /// The project key, when the project has one.
    pub project_key: Option<String>,
    /// Records derived from the source that are not invalidated.
    pub records: Vec<String>,
    /// Reflections citing a record derived from the source that are not
    /// invalidated.
    pub reflections: Vec<String>,
    /// `built` datasets listing a reflection of such a record, whatever
    /// the reflection's status (one invalidated but not yet revoked from
    /// its dataset counts).
    pub datasets: Vec<String>,
    /// Draft adapters trained on one of `datasets`, not revoked yet.
    pub adapters: Vec<String>,
    /// Whether the surface passed an adapter step; without one `adapters`
    /// is empty because nobody looked.
    pub adapters_checked: bool,
}

/// What `sweep` did (or, for a dry run, would do). Counts and ids only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SweepResult {
    pub dry_run: bool,
    /// The project key, when the project has one.
    pub project_key: Option<String>,
    /// Step 1: the consolidation run.
    pub consolidate: Option<RunReport>,
    /// Step 2: reflection invalidation and dataset revocation, without a
    /// build. `None` when the project has no reflections store.
    pub regeneration: Option<RegenerationReport>,
    /// Step 2: partition directories of revoked datasets deleted.
    pub revoked_items_deleted: u64,
    /// Step 2: invalidated and rejected reflections past retention deleted.
    pub reflections_purged: u64,
    /// Step 3: adapter revocation markers; `None` when the surface passed no
    /// adapter step.
    pub adapters: Option<AdapterSweep>,
    /// Step 4: invalidated records past retention deleted (in a dry run:
    /// that would be).
    pub records_purged: u64,
    /// Step 5: `VACUUM` of both stores; `None` in a dry run.
    pub vacuum: Option<SweepVacuum>,
    /// The model step: always [`SWEEP_MODEL_STEP`].
    pub model: String,
    /// Why nothing was swept, when nothing was.
    pub note: Option<String>,
}

/// The `VACUUM` of the two stores. Sizes only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SweepVacuum {
    pub knowledge: VacuumReport,
    /// `None` when the project has no reflections store.
    pub reflections: Option<VacuumReport>,
}

/// `affected` with the machine's own [`Locations`].
pub async fn affected(
    root: &Path,
    pool: &SqlitePool,
    source_id: &str,
    adapters: Option<&dyn AdapterStep>,
    caller: &ServiceCaller,
) -> Result<AffectedResult> {
    affected_in(
        &Locations::current(),
        root,
        pool,
        source_id,
        adapters,
        caller,
    )
    .await
}

/// The ids of the records, reflections, datasets and draft adapters that
/// depend on `source_id` (`memory:<id>`, `spec_revision:<spec>@<n>`, ...).
/// Ids only, never text. `prohibited` while learned memory is off;
/// `invalid` for a source id that does not parse. Empty lists when the
/// project has no store. Writes nothing.
///
/// Records are the live records of the lineage (`records_by_source`).
/// Reflections are those that are not invalidated and cite any record the
/// lineage still names, invalidated records included (`records_for_source`),
/// so what the next regeneration would invalidate is found. Datasets are
/// the `built` ones listing a reflection of those records whatever its
/// status: `reflections_citing` leaves invalidated reflections out, so a
/// dataset whose reflection is invalidated but not yet revoked would be
/// missed otherwise (P14-R03 note).
///
/// `_caller` is not consulted: the surface requires the admin grant
/// (`affected` is admin-only, because the ids of owner-only records would
/// disclose their existence).
pub async fn affected_in(
    locations: &Locations,
    root: &Path,
    pool: &SqlitePool,
    source_id: &str,
    adapters: Option<&dyn AdapterStep>,
    _caller: &ServiceCaller,
) -> Result<AffectedResult> {
    locations.gate(root).require()?;
    let source = parse_source_id(source_id)?;
    let mut result = AffectedResult {
        source_id: source.qualified(),
        project_key: None,
        records: Vec::new(),
        reflections: Vec::new(),
        datasets: Vec::new(),
        adapters: Vec::new(),
        adapters_checked: adapters.is_some(),
    };
    let Some(key) = existing_key(pool, root).await? else {
        return Ok(result);
    };
    result.project_key = Some(key.key.clone());
    let limits = locations.limits(root).limits;
    let knowledge_dir = locations.knowledge_dir(&key)?;
    let Some(knowledge) = KnowledgeStore::open_read_only_at(&knowledge_dir, &key, limits).await?
    else {
        return Ok(result);
    };
    let records = knowledge.records_by_source(&source).await;
    let lineage = knowledge.records_for_source(&source).await;
    knowledge.close().await;
    result.records = records?;
    let lineage = lineage?;
    let reflections_dir = locations.reflections_dir(&key)?;
    let Some(reflections) = ReflectionStore::open_read_only_at(&reflections_dir, &key).await?
    else {
        return Ok(result);
    };
    let citing = reflections.reflections_citing(&lineage).await;
    let any_status = reflections_citing_any_status(&reflections, &lineage).await;
    let datasets = match &any_status {
        Ok(ids) => reflections.datasets_holding(ids).await,
        Err(_) => Ok(Vec::new()),
    };
    reflections.close().await;
    any_status?;
    result.reflections = citing?;
    result.datasets = datasets?;
    if let Some(step) = adapters {
        if !result.datasets.is_empty() {
            let datasets: BTreeSet<String> = result.datasets.iter().cloned().collect();
            result.adapters = step.adapters_for(&key, &datasets)?;
        }
    }
    Ok(result)
}

/// A caller's `sourceId`, parsed. `invalid` when it is empty, padded, holds
/// a control character, is longer than [`MAX_SOURCE_ID_BYTES`] or is not
/// `<kind>:<id>`.
fn parse_source_id(source_id: &str) -> Result<SourceRef> {
    let usable = !source_id.is_empty()
        && source_id.trim() == source_id
        && source_id.len() <= MAX_SOURCE_ID_BYTES
        && !source_id.chars().any(char::is_control);
    let parsed = if usable {
        SourceRef::parse_qualified(source_id)
    } else {
        None
    };
    parsed.ok_or_else(|| {
        KnowledgeError::Invalid(format!(
            "sourceId must be <kind>:<id> of at most {MAX_SOURCE_ID_BYTES} bytes, with kind \
             memory, spec_revision, plan_revision, code_relationship or session_outcome"
        ))
    })
}

/// The reflections citing any of `knowledge_ids`, whatever their status,
/// sorted. Ids only; one query.
async fn reflections_citing_any_status(
    store: &ReflectionStore,
    knowledge_ids: &[String],
) -> Result<Vec<String>> {
    if knowledge_ids.is_empty() {
        return Ok(Vec::new());
    }
    let ids = serde_json::to_string(knowledge_ids)?;
    Ok(sqlx::query_scalar(
        "SELECT DISTINCT reflection_id FROM reflection_evidence
          WHERE knowledge_id IN (SELECT value FROM json_each(?1))
          ORDER BY reflection_id",
    )
    .bind(ids)
    .fetch_all(store.pool())
    .await?)
}

/// `sweep` with the machine's own [`Locations`].
pub async fn sweep(
    root: &Path,
    pool: &SqlitePool,
    dry_run: bool,
    adapters: Option<&dyn AdapterStep>,
    caller: &ServiceCaller,
) -> Result<SweepResult> {
    sweep_in(&Locations::current(), root, pool, dry_run, adapters, caller).await
}

/// Apply the deletion contract to what is derived from the project's
/// sources (P14 decision 4), in this order:
///
/// 1. `consolidate`: deleted, purged, disabled, rejected and revoked
///    sources invalidate what they supported (the run takes and releases
///    the knowledge run lock itself);
/// 2. then, holding the knowledge run lock and the reflections build lock
///    until the end: regeneration without a build (reflections citing
///    invalidated records are invalidated, the `built` datasets holding
///    them are revoked and their items deleted), the items of revoked
///    datasets an earlier deletion left, and the reflections' retention;
/// 3. the surface's adapter step with every revoked dataset;
/// 4. the knowledge store's retention purge;
/// 5. `VACUUM` of the knowledge store, then of the reflections store, so no
///    dropped page keeps deleted text.
///
/// The model step is [`SWEEP_MODEL_STEP`]: nothing is trained yet. A dry
/// run writes nothing: it runs a dry consolidation on the store opened
/// unchanged, plans regeneration on the current state (so a dataset that
/// only this sweep's consolidation would revoke is not counted), passes
/// `dry_run` to the adapter step, counts what retention would purge, and
/// never vacuums. Empty, with a note, when the project has no identity or
/// no knowledge store. `prohibited` while off; `busy` while a run or a
/// build holds a lock.
///
/// `_caller` is not consulted: the surface requires the admin grant.
pub async fn sweep_in(
    locations: &Locations,
    root: &Path,
    pool: &SqlitePool,
    dry_run: bool,
    adapters: Option<&dyn AdapterStep>,
    _caller: &ServiceCaller,
) -> Result<SweepResult> {
    locations.gate(root).require()?;
    let limits = locations.limits(root).limits;
    let mut result = SweepResult {
        dry_run,
        project_key: None,
        consolidate: None,
        regeneration: None,
        revoked_items_deleted: 0,
        reflections_purged: 0,
        adapters: None,
        records_purged: 0,
        vacuum: None,
        model: SWEEP_MODEL_STEP.to_string(),
        note: None,
    };
    let Some(key) = existing_key(pool, root).await? else {
        result.note = Some("the project has no identity yet; it has no store to sweep".into());
        return Ok(result);
    };
    result.project_key = Some(key.key.clone());
    let source_options = run_source_options(locations, root, pool, &key, &limits).await?;
    let knowledge_dir = locations.knowledge_dir(&key)?;
    let knowledge = if dry_run {
        KnowledgeStore::open_unchanged_at(&knowledge_dir, &key, limits).await?
    } else {
        KnowledgeStore::open_existing_at(&knowledge_dir, &key, limits).await?
    };
    let Some(knowledge) = knowledge else {
        result.note =
            Some("no consolidation has run for this project yet; nothing to sweep".into());
        return Ok(result);
    };
    let sweep = Sweep {
        locations,
        key: &key,
        pool,
        dry_run,
        adapters,
    };
    let swept = sweep.run(&knowledge, source_options, &mut result).await;
    knowledge.close().await;
    swept.map(|()| result)
}

/// One `sweep` of one project.
struct Sweep<'a> {
    locations: &'a Locations,
    key: &'a ProjectKey,
    pool: &'a SqlitePool,
    dry_run: bool,
    adapters: Option<&'a dyn AdapterStep>,
}

impl Sweep<'_> {
    async fn run(
        &self,
        knowledge: &KnowledgeStore,
        source_options: SourceOptions,
        result: &mut SweepResult,
    ) -> Result<()> {
        let sources = all_sources(self.pool, source_options);
        let options = RunOptions {
            dry_run: self.dry_run,
            ..RunOptions::default()
        };
        result.consolidate = Some(run_consolidation(knowledge, &sources, options).await?);

        // From here on a real sweep holds the knowledge run lock (a dry run
        // writes nothing, so it excludes nobody). A dry handle has no run
        // row: it is the lock alone.
        let run_lock = if self.dry_run {
            None
        } else {
            Some(knowledge.begin_run(true).await?)
        };
        let reflections_dir = self.locations.reflections_dir(self.key)?;
        let reflections = if self.dry_run {
            ReflectionStore::open_read_only_at(&reflections_dir, self.key).await
        } else {
            ReflectionStore::open_existing_at(&reflections_dir, self.key).await
        };
        let mut build = None;
        let swept = match &reflections {
            Ok(reflections) => {
                self.steps(knowledge, reflections.as_ref(), &mut build, result)
                    .await
            }
            Err(_) => Ok(()),
        };

        // Release the build lock, then the run lock. The sweep's own error
        // wins over a failure to record its end.
        let mut ended: Result<()> = Ok(());
        if let (Ok(Some(store)), Some(handle)) = (reflections.as_ref(), build) {
            let (state, seq, summary) = match &swept {
                Ok(()) => (
                    RunState::Finished,
                    result.regeneration.as_ref().map(|report| report.to_seq),
                    serde_json::json!({ "sweep": true, "regeneration": result.regeneration }),
                ),
                Err(_) => (
                    RunState::Failed,
                    None,
                    serde_json::json!({ "sweep": true, "reason": "failed" }),
                ),
            };
            ended = store.finish_build(handle, state, seq, None, &summary).await;
        }
        let reflections = match reflections {
            Ok(Some(store)) => {
                store.close().await;
                Ok(())
            }
            Ok(None) => Ok(()),
            Err(error) => Err(error),
        };
        if let Some(handle) = run_lock {
            let released = knowledge
                .finish_run(handle, RunState::Finished, &serde_json::json!({}))
                .await;
            if ended.is_ok() {
                ended = released;
            }
        }
        reflections?;
        swept?;
        ended
    }

    /// Steps 2 to 5 of [`sweep_in`].
    async fn steps(
        &self,
        knowledge: &KnowledgeStore,
        reflections: Option<&ReflectionStore>,
        build: &mut Option<BuildHandle>,
        result: &mut SweepResult,
    ) -> Result<()> {
        let now = now_ms();
        let cutoff = now.saturating_sub(knowledge.limits().retention_ms());
        let mut revoked: BTreeSet<String> = BTreeSet::new();
        if let Some(reflections) = reflections {
            *build = Some(reflections.begin_build(self.dry_run, DEFAULT_SEED).await?);
            let (plan, report) = regenerate(knowledge, reflections, self.dry_run, now).await?;
            if self.dry_run {
                revoked.extend(plan.datasets.iter().cloned());
            } else {
                result.revoked_items_deleted = delete_revoked_items(reflections).await?;
                result.reflections_purged = purge_expired_reflections(reflections, cutoff).await?;
            }
            revoked.extend(
                reflections
                    .datasets(Some(DatasetState::Revoked))
                    .await?
                    .into_iter()
                    .map(|row| row.dataset_version),
            );
            result.regeneration = Some(report);
        }
        if let Some(step) = self.adapters {
            result.adapters = Some(if revoked.is_empty() {
                AdapterSweep::default()
            } else {
                step.revoke(self.key, &revoked, self.dry_run)?
            });
        }
        if self.dry_run {
            let expired: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM records WHERE status = 'invalidated' AND updated_at_ms < ?1",
            )
            .bind(cutoff)
            .fetch_one(knowledge.pool())
            .await?;
            result.records_purged = u64::try_from(expired).unwrap_or(0);
            return Ok(());
        }
        result.records_purged = knowledge.purge_expired(now).await?;
        let knowledge_vacuum = knowledge.vacuum().await?;
        let reflections_vacuum = match reflections {
            Some(reflections) => Some(reflections.vacuum().await?),
            None => None,
        };
        result.vacuum = Some(SweepVacuum {
            knowledge: knowledge_vacuum,
            reflections: reflections_vacuum,
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::KnowledgeStatus;
    use serde_json::json;

    #[test]
    fn a_scratch_dir_is_private_under_the_root_and_leaves_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("home").join("learned-memory");
        let scratch = ScratchDir::new(&root).expect("scratch");
        let store_dir = scratch.store_dir().expect("store dir");
        let path = scratch.path.clone().expect("path");
        assert!(path.starts_with(root.join(SCRATCH_DIR)));
        assert!(store_dir.starts_with(&path));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).expect("meta").permissions().mode();
            assert_eq!(mode & 0o077, 0, "{mode:o}");
        }
        // A second scratch dir never reuses the first one.
        let other = ScratchDir::new(&root).expect("second scratch");
        let other_path = other.path.clone().expect("other path");
        assert_ne!(other_path, path);
        drop(other);
        assert!(!other_path.exists());
        assert!(path.exists(), "the first one is still in use");
        // The first one created the parents, so it removes them too.
        drop(scratch);
        assert!(!dir.path().join("home").exists());
    }

    struct Fixture {
        dir: tempfile::TempDir,
        db: ax_db::Database,
        locations: Locations,
    }

    impl Fixture {
        async fn new() -> Self {
            let dir = tempfile::tempdir().expect("tempdir");
            let root = dir.path().join("project");
            std::fs::create_dir_all(root.join(".ax")).expect("project");
            let db = ax_db::Database::open(&root.join(".ax").join("ax.db"))
                .await
                .expect("ax.db");
            let locations = Locations {
                machine_config: Some(dir.path().join("config.json")),
                learned_memory_root: Some(dir.path().join("home").join("learned-memory")),
            };
            Self { dir, db, locations }
        }

        fn root(&self) -> PathBuf {
            self.dir.path().join("project")
        }

        fn pool(&self) -> &SqlitePool {
            self.db.pool()
        }

        fn enable(&self) {
            let config = json!({
                "memoryProviders": { "enabled": true, "providers": { "learned": true } }
            });
            std::fs::write(
                self.dir.path().join("config.json"),
                serde_json::to_vec(&config).expect("json"),
            )
            .expect("config");
        }

        async fn memory(&self, id: &str, tags: &str, author: &str) {
            sqlx::query(
                "INSERT INTO memories
                   (id, kind, title, body, tags, source, created_at, updated_at,
                    status, enabled, trust_level, instruction_like, author)
                 VALUES (?1, 'decision', ?2, ?3, ?4, 'manual', 10, 10,
                         'active', 1, 'trusted', 0, ?5)",
            )
            .bind(id)
            .bind(format!("Billing decision {id}"))
            .bind(format!("Invoices for {id} are issued monthly in euros."))
            .bind(tags)
            .bind(author)
            .execute(self.pool())
            .await
            .expect("insert memory");
        }

        async fn approved_spec(&self) {
            ax_usage::ensure_hierarchy_schema(self.pool())
                .await
                .expect("hierarchy schema");
            for sql in [
                "INSERT INTO specs (id, project_id, title, markdown_path, created_at)
                 VALUES ('s1', 'p', 'Billing', 'docs/specs/s1/SPEC.md', 1)",
                "INSERT INTO spec_revisions
                   (spec_id, version, status, body, content_hash, source, created_at)
                 VALUES ('s1', 1, 'approved', 'Refunds are paid within ten days.', 'h1', 'create', 20)",
            ] {
                sqlx::query(sql)
                    .execute(self.pool())
                    .await
                    .expect("insert spec");
            }
        }

        async fn records(&self) -> Vec<KnowledgeRecord> {
            let key = existing_key(self.pool(), &self.root())
                .await
                .expect("key")
                .expect("identity");
            let dir = self.locations.knowledge_dir(&key).expect("dir");
            let store = KnowledgeStore::open_existing_at(&dir, &key, StoreLimits::default())
                .await
                .expect("open")
                .expect("store exists");
            let records = store
                .records_unchecked(&RecordFilter {
                    limit: 500,
                    ..RecordFilter::default()
                })
                .await
                .expect("records");
            store.close().await;
            records
        }
    }

    fn statement_of<'a>(records: &'a [KnowledgeRecord], needle: &str) -> &'a KnowledgeRecord {
        records
            .iter()
            .find(|record| {
                record
                    .statement
                    .as_deref()
                    .is_some_and(|text| text.contains(needle))
            })
            .unwrap_or_else(|| panic!("no record with {needle}"))
    }

    #[tokio::test]
    async fn off_refuses_every_action_but_status_and_status_creates_nothing() {
        let f = Fixture::new().await;
        let caller = ServiceCaller::local();
        f.memory("m1", "[]", "").await;

        let refused = consolidate_in(
            &f.locations,
            &f.root(),
            f.pool(),
            RunOptions::default(),
            &caller,
        )
        .await
        .expect_err("off");
        assert_eq!(refused.code(), "prohibited");
        let refused = show_in(&f.locations, &f.root(), f.pool(), "knw_x", &caller)
            .await
            .expect_err("off");
        assert_eq!(refused.code(), "prohibited");
        let refused = conflicts_in(&f.locations, &f.root(), f.pool(), None, &caller)
            .await
            .expect_err("off");
        assert_eq!(refused.code(), "prohibited");
        let refused = resolve_conflict_in(
            &f.locations,
            &f.root(),
            f.pool(),
            "cfl_x",
            "kept a",
            &caller,
        )
        .await
        .expect_err("off");
        assert_eq!(refused.code(), "prohibited");

        let report = status_in(&f.locations, &f.root(), Some(f.pool()), &caller)
            .await
            .expect("status works when off");
        assert!(!report.enabled);
        assert!(!report.store_exists);
        assert!(report.summary.is_none());
        assert!(report.project_key.is_none());
        assert_eq!(report.limits, LimitsView::from(StoreLimits::default()));
        let uninitialised = status_in(&f.locations, &f.root(), None, &caller)
            .await
            .expect("status without ax.db");
        assert!(uninitialised.note.is_some());

        // Nothing was created: no store directory, no project identity.
        assert!(!f.dir.path().join("home").exists());
        assert_eq!(existing_identity(f.pool()).await.expect("read"), None);
    }

    #[tokio::test]
    async fn on_consolidates_memories_and_approved_specs_into_records() {
        let f = Fixture::new().await;
        f.enable();
        let caller = ServiceCaller::local();
        f.memory("m1", "[]", "").await;
        f.approved_spec().await;

        let result = consolidate_in(
            &f.locations,
            &f.root(),
            f.pool(),
            RunOptions::default(),
            &caller,
        )
        .await
        .expect("consolidate");
        assert_eq!(result.key_source, KeySource::OfflineIdentity);
        assert!(result.report.created >= 2, "{:?}", result.report);
        assert!(result.report.by_kind.contains_key("memory"));
        assert!(result.report.by_kind.contains_key("spec_revision"));

        let status = status_in(&f.locations, &f.root(), Some(f.pool()), &caller)
            .await
            .expect("status");
        assert!(status.enabled && status.store_exists);
        assert_eq!(
            status.project_key.as_deref(),
            Some(result.project_key.as_str())
        );
        let summary = status.summary.expect("summary");
        assert!(summary.records_by_status["active"] >= 2, "{summary:?}");

        let records = f.records().await;
        let memory = statement_of(&records, "monthly in euros");
        let shown = show_in(
            &f.locations,
            &f.root(),
            f.pool(),
            &memory.knowledge_id,
            &caller,
        )
        .await
        .expect("show");
        assert_eq!(shown.record.knowledge_id, memory.knowledge_id);
        assert!(shown.record.statement.is_some());
        assert_eq!(shown.lineage.len(), 1);
        assert_eq!(shown.lineage[0].source.id, "m1");

        let none = conflicts_in(&f.locations, &f.root(), f.pool(), None, &caller)
            .await
            .expect("conflicts");
        assert!(none.conflicts.is_empty());

        let missing = show_in(&f.locations, &f.root(), f.pool(), "knw_missing", &caller)
            .await
            .expect_err("missing");
        assert_eq!(missing.code(), "not_found");
        let missing = resolve_conflict_in(
            &f.locations,
            &f.root(),
            f.pool(),
            "cfl_missing",
            "kept the newer one",
            &caller,
        )
        .await
        .expect_err("missing");
        assert_eq!(missing.code(), "not_found");
        let empty = resolve_conflict_in(&f.locations, &f.root(), f.pool(), "cfl_x", "  ", &caller)
            .await
            .expect_err("empty");
        assert_eq!(empty.code(), "invalid");

        // A second run changes nothing.
        let again = consolidate_in(
            &f.locations,
            &f.root(),
            f.pool(),
            RunOptions::default(),
            &caller,
        )
        .await
        .expect("again");
        assert_eq!(again.report.created, 0, "{:?}", again.report);
    }

    #[tokio::test]
    async fn a_private_memory_without_an_author_is_hidden_from_everyone_and_counted() {
        let f = Fixture::new().await;
        f.enable();
        // What every local write stores: no author.
        f.memory("mine", r#"["private"]"#, "").await;
        f.memory("open", "[]", "").await;
        consolidate_in(
            &f.locations,
            &f.root(),
            f.pool(),
            RunOptions::default(),
            &ServiceCaller::local(),
        )
        .await
        .expect("consolidate");
        let records = f.records().await;
        let private = statement_of(&records, "mine are issued");
        assert_eq!(private.access.owner_only.as_deref(), Some(""));
        assert!(!private.training_eligible);
        let open = statement_of(&records, "open are issued");
        assert_eq!(open.access.owner_only, None);

        for caller in [
            ServiceCaller::local(),
            ServiceCaller::principal(""),
            ServiceCaller::principal("alice"),
        ] {
            let hidden = show_in(
                &f.locations,
                &f.root(),
                f.pool(),
                &private.knowledge_id,
                &caller,
            )
            .await
            .expect_err("owner-only for nobody");
            assert_eq!(hidden.code(), "not_found", "{caller:?}");
            show_in(
                &f.locations,
                &f.root(),
                f.pool(),
                &open.knowledge_id,
                &caller,
            )
            .await
            .expect("a project record is readable");
            let report = status_in(&f.locations, &f.root(), Some(f.pool()), &caller)
                .await
                .expect("status");
            assert_eq!(report.hidden_records, 1, "{caller:?}");
            let summary = report.summary.expect("summary");
            assert_eq!(summary.records_by_status["active"], 2);
        }
    }

    #[tokio::test]
    async fn list_never_returns_text_of_invalidated_or_quarantined() {
        let f = Fixture::new().await;
        let caller = ServiceCaller::local();
        let refused = list_in(
            &f.locations,
            &f.root(),
            f.pool(),
            &ListOptions::default(),
            &caller,
        )
        .await
        .expect_err("off");
        assert_eq!(refused.code(), "prohibited");

        f.enable();
        let empty = list_in(
            &f.locations,
            &f.root(),
            f.pool(),
            &ListOptions::default(),
            &caller,
        )
        .await
        .expect("no store yet");
        assert!(empty.records.is_empty() && empty.next.is_none());
        assert_eq!(empty.limit, DEFAULT_LIST_LIMIT);

        for id in ["kept", "gone", "held"] {
            f.memory(id, "[]", "").await;
        }
        consolidate_in(
            &f.locations,
            &f.root(),
            f.pool(),
            RunOptions::default(),
            &caller,
        )
        .await
        .expect("consolidate");
        let records = f.records().await;
        let gone = statement_of(&records, "gone are issued")
            .knowledge_id
            .clone();
        let held = statement_of(&records, "held are issued")
            .knowledge_id
            .clone();
        let key = existing_key(f.pool(), &f.root())
            .await
            .expect("key")
            .expect("identity");
        let dir = f.locations.knowledge_dir(&key).expect("dir");
        let store = KnowledgeStore::open_existing_at(&dir, &key, StoreLimits::default())
            .await
            .expect("open")
            .expect("store exists");
        assert!(store
            .mark_invalidated(
                &gone,
                crate::model::InvalidationReason::SourceDeleted,
                now_ms()
            )
            .await
            .expect("invalidate"));
        assert!(store
            .quarantine(
                &held,
                crate::model::QuarantineReason::SecretPattern,
                now_ms()
            )
            .await
            .expect("quarantine"));
        store.close().await;

        let page = list_in(
            &f.locations,
            &f.root(),
            f.pool(),
            &ListOptions {
                limit: 1_000,
                ..ListOptions::default()
            },
            &caller,
        )
        .await
        .expect("list");
        assert_eq!(page.limit, MAX_LIST_LIMIT, "the limit is capped");
        assert_eq!(page.next, None);
        assert_eq!(page.hidden, 0);
        let by_id = |id: &str| {
            page.records
                .iter()
                .find(|record| record.knowledge_id == id)
                .unwrap_or_else(|| panic!("{id} is listed"))
        };
        assert_eq!(by_id(&gone).status, KnowledgeStatus::Invalidated);
        assert_eq!(by_id(&gone).statement, None);
        assert_eq!(by_id(&held).status, KnowledgeStatus::Quarantined);
        assert_eq!(by_id(&held).statement, None);
        assert!(page.records.iter().any(|record| record.statement.is_some()));
        let text = serde_json::to_string(&page).expect("json");
        assert!(!text.contains("gone are issued") && !text.contains("held are issued"));

        // A status filter and an invalid cursor.
        let quarantined = list_in(
            &f.locations,
            &f.root(),
            f.pool(),
            &ListOptions {
                status: Some(KnowledgeStatus::Quarantined),
                ..ListOptions::default()
            },
            &caller,
        )
        .await
        .expect("filtered");
        assert_eq!(quarantined.records.len(), 1);
        assert_eq!(quarantined.records[0].knowledge_id, held);
        let bad = list_in(
            &f.locations,
            &f.root(),
            f.pool(),
            &ListOptions {
                after: Some(" padded ".into()),
                ..ListOptions::default()
            },
            &caller,
        )
        .await
        .expect_err("bad cursor");
        assert_eq!(bad.code(), "invalid");
    }

    #[tokio::test]
    async fn a_private_record_is_hidden_from_another_principal() {
        let f = Fixture::new().await;
        f.enable();
        f.memory("mine", r#"["private"]"#, "alice").await;
        consolidate_in(
            &f.locations,
            &f.root(),
            f.pool(),
            RunOptions::default(),
            &ServiceCaller::local(),
        )
        .await
        .expect("consolidate");
        let records = f.records().await;
        let private = statement_of(&records, "mine are issued");
        assert_eq!(private.access.owner_only.as_deref(), Some("alice"));
        assert_eq!(private.status, KnowledgeStatus::Active);

        let id = private.knowledge_id.clone();
        let shown = show_in(
            &f.locations,
            &f.root(),
            f.pool(),
            &id,
            &ServiceCaller::principal("alice"),
        )
        .await
        .expect("the owner reads it");
        assert!(shown.record.statement.is_some());
        for other in [ServiceCaller::principal("bob"), ServiceCaller::local()] {
            let hidden = show_in(&f.locations, &f.root(), f.pool(), &id, &other)
                .await
                .expect_err("hidden");
            assert_eq!(hidden.code(), "not_found");
            assert!(!hidden.to_string().contains("issued"));
        }
        // `status` counts what each caller may not read.
        for (caller, hidden) in [
            (ServiceCaller::principal("alice"), 0),
            (ServiceCaller::principal("bob"), 1),
            (ServiceCaller::local(), 1),
        ] {
            let report = status_in(&f.locations, &f.root(), Some(f.pool()), &caller)
                .await
                .expect("status");
            assert_eq!(report.hidden_records, hidden, "{caller:?}");
        }
        let blind = ServiceCaller {
            may_read: false,
            principal: Some("alice".into()),
        };
        let refused = show_in(&f.locations, &f.root(), f.pool(), &id, &blind)
            .await
            .expect_err("no read permission");
        assert_eq!(refused.code(), "unauthorised");
    }

    #[tokio::test]
    async fn a_dry_run_creates_nothing_and_reports_what_a_run_would_do() {
        let f = Fixture::new().await;
        f.enable();
        let caller = ServiceCaller::local();
        f.memory("m1", "[]", "").await;
        f.approved_spec().await;
        let dry = consolidate_in(
            &f.locations,
            &f.root(),
            f.pool(),
            RunOptions {
                dry_run: true,
                ..RunOptions::default()
            },
            &caller,
        )
        .await
        .expect("dry run");
        assert!(dry.report.dry_run);
        assert!(dry.report.created >= 2, "{:?}", dry.report);
        assert_eq!(dry.project_key, DRY_RUN_PROJECT_KEY);
        assert!(dry.store_path.is_empty());
        // No store directory, no project identity.
        assert!(!f.dir.path().join("home").exists());
        assert_eq!(existing_identity(f.pool()).await.expect("read"), None);

        let real = consolidate_in(
            &f.locations,
            &f.root(),
            f.pool(),
            RunOptions::default(),
            &caller,
        )
        .await
        .expect("consolidate");
        assert_eq!(real.report.created, dry.report.created);

        // With a store, a dry run works on it and changes nothing.
        let before = f.records().await;
        f.memory("m2", "[]", "").await;
        let dry = consolidate_in(
            &f.locations,
            &f.root(),
            f.pool(),
            RunOptions {
                dry_run: true,
                ..RunOptions::default()
            },
            &caller,
        )
        .await
        .expect("dry run on a store");
        assert_eq!(dry.project_key, real.project_key);
        assert_eq!(dry.report.created, 1, "{:?}", dry.report);
        assert_eq!(f.records().await, before);
    }

    #[tokio::test]
    async fn reads_go_on_while_a_write_is_held_and_never_migrate() {
        let f = Fixture::new().await;
        f.enable();
        let caller = ServiceCaller::local();
        f.memory("m1", "[]", "").await;
        consolidate_in(
            &f.locations,
            &f.root(),
            f.pool(),
            RunOptions::default(),
            &caller,
        )
        .await
        .expect("consolidate");
        let records = f.records().await;
        let id = statement_of(&records, "monthly in euros")
            .knowledge_id
            .clone();

        let key = existing_key(f.pool(), &f.root())
            .await
            .expect("key")
            .expect("identity");
        let dir = f.locations.knowledge_dir(&key).expect("dir");
        let writer = KnowledgeStore::open_at(&dir, &key, StoreLimits::default())
            .await
            .expect("open");
        let held = writer.batch(None).await.expect("hold a write transaction");
        show_in(&f.locations, &f.root(), f.pool(), &id, &caller)
            .await
            .expect("show while a write is held");
        conflicts_in(&f.locations, &f.root(), f.pool(), None, &caller)
            .await
            .expect("conflicts while a write is held");
        let status = status_in(&f.locations, &f.root(), Some(f.pool()), &caller)
            .await
            .expect("status while a write is held");
        assert!(status.summary.is_some());
        held.rollback().await.expect("rollback");

        // An older store is refused by the reads, reported by status, and
        // left as it is.
        sqlx::query("DELETE FROM knowledge_schema_versions WHERE version = ?")
            .bind(i64::from(crate::schema::current()))
            .execute(writer.pool())
            .await
            .expect("pretend an older schema");
        let refused = show_in(&f.locations, &f.root(), f.pool(), &id, &caller)
            .await
            .expect_err("outdated");
        assert_eq!(refused.code(), "invalid");
        assert!(refused.to_string().contains("consolidate"));
        let status = status_in(&f.locations, &f.root(), Some(f.pool()), &caller)
            .await
            .expect("status");
        assert!(status.store_exists && status.summary.is_none());
        assert!(status.note.unwrap_or_default().contains("consolidate"));
        assert_eq!(
            crate::schema::version(writer.pool())
                .await
                .expect("version")
                + 1,
            crate::schema::current()
        );
        writer.close().await;
    }

    #[tokio::test]
    async fn a_resolution_with_a_secret_is_refused() {
        let f = Fixture::new().await;
        f.enable();
        let token = format!("ghp_{}", "A1b2".repeat(9));
        let refused = resolve_conflict_in(
            &f.locations,
            &f.root(),
            f.pool(),
            "cfl_x",
            &format!("kept a; deploy with {token}"),
            &ServiceCaller::local(),
        )
        .await
        .expect_err("secret");
        assert_eq!(refused.code(), "invalid");
        assert!(refused.to_string().contains("secret"));
        assert!(!refused.to_string().contains(&token));
    }

    #[tokio::test]
    async fn dataset_actions_follow_the_gate_and_need_a_knowledge_store() {
        let f = Fixture::new().await;
        let caller = ServiceCaller::local();
        let version = format!("ds_{}", "0".repeat(32));
        let refused = dataset_list_in(&f.locations, &f.root(), f.pool(), &caller)
            .await
            .expect_err("off");
        assert_eq!(refused.code(), "prohibited");
        let refused = dataset_show_in(&f.locations, &f.root(), f.pool(), &version, 0, &caller)
            .await
            .expect_err("off");
        assert_eq!(refused.code(), "prohibited");
        let refused = dataset_validate_in(&f.locations, &f.root(), f.pool(), &version, &caller)
            .await
            .expect_err("off");
        assert_eq!(refused.code(), "prohibited");
        for dry_run in [false, true] {
            let refused =
                dataset_build_in(&f.locations, &f.root(), f.pool(), None, dry_run, &caller)
                    .await
                    .expect_err("off");
            assert_eq!(refused.code(), "prohibited");
        }

        f.enable();
        let listed = dataset_list_in(&f.locations, &f.root(), f.pool(), &caller)
            .await
            .expect("list without a store");
        assert!(listed.datasets.is_empty());
        let missing = dataset_show_in(&f.locations, &f.root(), f.pool(), &version, 5, &caller)
            .await
            .expect_err("no dataset");
        assert_eq!(missing.code(), "not_found");
        let malformed = dataset_validate_in(&f.locations, &f.root(), f.pool(), "ds_x", &caller)
            .await
            .expect_err("malformed");
        assert_eq!(malformed.code(), "invalid");
        for dry_run in [false, true] {
            let missing =
                dataset_build_in(&f.locations, &f.root(), f.pool(), Some(1), dry_run, &caller)
                    .await
                    .expect_err("no knowledge store");
            assert_eq!(missing.code(), "not_found");
        }
        let unreadable = ServiceCaller {
            may_read: false,
            principal: None,
        };
        let refused = dataset_list_in(&f.locations, &f.root(), f.pool(), &unreadable)
            .await
            .expect_err("may not read");
        assert_eq!(refused.code(), "unauthorised");
        // Nothing was created.
        assert!(!f.dir.path().join("home").exists());
    }

    // ---- P14-R04: read-time source re-check, affected, sweep, status ----

    /// The title of the replica copy [`Fixture::replica_memory`] writes.
    const REPLICA_TITLE: &str = "The node snapshot keeps schema three with exactly four files";

    /// Verified decision memories without a title (the statement is the
    /// body), enough for a dataset build (the P07 statements).
    const ELIGIBLE: [(&str, &str); 6] = [
        (
            "m-store",
            "The reflections store lives beside the knowledge store on this machine",
        ),
        (
            "m-manifest",
            "Dataset manifests list every item hash together with its lineage",
        ),
        (
            "m-shares",
            "Partition shares come from a seeded hash of the group id",
        ),
        (
            "m-lock",
            "The build lock keeps one dataset build per project at a time",
        ),
        (
            "m-revoked",
            "Revoked datasets keep their manifest while their items files are deleted",
        ),
        (
            "m-templates",
            "Template answers are rendered from verified statements without a model",
        ),
    ];

    impl Fixture {
        async fn eligible(&self) {
            for (n, (id, body)) in ELIGIBLE.iter().enumerate() {
                sqlx::query(
                    "INSERT INTO memories
                       (id, kind, title, body, tags, source, created_at, updated_at,
                        status, enabled, trust_level, instruction_like, author)
                     VALUES (?1, 'decision', '', ?2, '[]', 'manual', ?3, ?3,
                             'active', 1, 'trusted', 0, '')",
                )
                .bind(*id)
                .bind(*body)
                .bind(10 + n as i64)
                .execute(self.pool())
                .await
                .expect("insert memory");
            }
        }

        /// What `ax memory purge` leaves: a tombstone (the row may stay).
        async fn purge(&self, id: &str) {
            sqlx::query("INSERT INTO memory_tombstones (memory_id, purged_at) VALUES (?1, 1)")
                .bind(id)
                .execute(self.pool())
                .await
                .expect("tombstone");
        }

        async fn delete_memory(&self, id: &str) {
            sqlx::query("DELETE FROM memories WHERE id = ?1")
                .bind(id)
                .execute(self.pool())
                .await
                .expect("delete memory");
        }

        async fn consolidate(&self) -> ConsolidateResult {
            consolidate_in(
                &self.locations,
                &self.root(),
                self.pool(),
                RunOptions::default(),
                &ServiceCaller::local(),
            )
            .await
            .expect("consolidate")
        }

        /// A real dataset build; its version.
        async fn build(&self) -> String {
            let built = dataset_build_in(
                &self.locations,
                &self.root(),
                self.pool(),
                None,
                false,
                &ServiceCaller::local(),
            )
            .await
            .expect("build");
            built.outcome.dataset_version.expect("a built dataset")
        }

        async fn key(&self) -> ProjectKey {
            existing_key(self.pool(), &self.root())
                .await
                .expect("key")
                .expect("identity")
        }

        /// A replica copy as `ax server sync` writes it (id `replica:0a1b`,
        /// an `ax-replica:` source, the stored defaults).
        async fn replica_memory(&self) {
            sqlx::query(
                "INSERT INTO memories
                   (id, kind, title, body, tags, source, created_at, updated_at,
                    status, enabled, trust_level, instruction_like, author)
                 VALUES ('replica:0a1b', 'decision', ?1, '',
                         '[]', 'ax-replica:cluster-1:project_a:node-1', 10, 10,
                         'active', 1, 'trusted', 0, '')",
            )
            .bind(REPLICA_TITLE)
            .execute(self.pool())
            .await
            .expect("replica memory");
        }

        /// The binding target of this checkout, as the node process writes
        /// it.
        async fn binding_target(&self) -> ax_db::replication_binding::BindingTarget {
            let key = self.key().await;
            ax_db::replication_binding::BindingTarget {
                cluster_id: "cluster-1".into(),
                project_id: "project_a".into(),
                node_id: "node-2".into(),
                role: ax_db::replication_binding::BindingRole::Replica,
                offline_identity: key.key.clone(),
                canonical_root: key.local_alias.clone().expect("alias"),
            }
        }

        async fn dataset(&self, version: &str) -> DatasetEntry {
            dataset_list_in(
                &self.locations,
                &self.root(),
                self.pool(),
                &ServiceCaller::local(),
            )
            .await
            .expect("dataset list")
            .datasets
            .into_iter()
            .find(|entry| entry.dataset_version == version)
            .expect("listed")
        }
    }

    /// An adapter step that names one adapter per dataset and records how
    /// it was called.
    #[derive(Default)]
    struct FakeAdapters {
        calls: std::sync::Mutex<Vec<(BTreeSet<String>, bool)>>,
    }

    fn adapter_of(dataset: &str) -> String {
        format!("adp_{dataset}")
    }

    impl AdapterStep for FakeAdapters {
        fn adapters_for(
            &self,
            _project: &ProjectKey,
            datasets: &BTreeSet<String>,
        ) -> Result<Vec<String>> {
            Ok(datasets
                .iter()
                .map(|dataset: &String| adapter_of(dataset.as_str()))
                .collect())
        }

        fn revoke(
            &self,
            _project: &ProjectKey,
            datasets: &BTreeSet<String>,
            dry_run: bool,
        ) -> Result<AdapterSweep> {
            self.calls
                .lock()
                .expect("calls")
                .push((datasets.clone(), dry_run));
            Ok(AdapterSweep {
                revoked: datasets
                    .iter()
                    .map(|dataset: &String| adapter_of(dataset.as_str()))
                    .collect(),
                ..AdapterSweep::default()
            })
        }
    }

    #[tokio::test]
    async fn show_hides_the_statement_of_a_purged_source_before_consolidate() {
        let f = Fixture::new().await;
        f.enable();
        let caller = ServiceCaller::local();
        f.memory("m1", "[]", "").await;
        f.memory("m2", "[]", "").await;
        f.consolidate().await;
        let records = f.records().await;
        let gone = statement_of(&records, "m1 are issued").knowledge_id.clone();
        let kept = statement_of(&records, "m2 are issued").knowledge_id.clone();
        let before = show_in(&f.locations, &f.root(), f.pool(), &gone, &caller)
            .await
            .expect("show");
        assert!(before.record.statement.is_some());

        // Purged (a tombstone; the row is still there), no consolidate yet.
        f.purge("m1").await;
        let shown = show_in(&f.locations, &f.root(), f.pool(), &gone, &caller)
            .await
            .expect("still found");
        assert_eq!(shown.record.status, KnowledgeStatus::Invalidated);
        assert_eq!(
            shown.record.status_reason.as_deref(),
            Some("source_missing")
        );
        assert_eq!(shown.record.statement, None);
        assert!(!shown.record.training_eligible);
        let text = serde_json::to_string(&shown).expect("json");
        assert!(!text.contains("m1 are issued"), "{text}");

        // The other record is untouched, and the store was not written.
        let other = show_in(&f.locations, &f.root(), f.pool(), &kept, &caller)
            .await
            .expect("kept");
        assert!(other.record.statement.is_some());
        let stored = f
            .records()
            .await
            .into_iter()
            .find(|record| record.knowledge_id == gone)
            .expect("stored");
        assert_eq!(stored.status, KnowledgeStatus::Active);
        assert!(stored.statement.is_some());

        // The next consolidate invalidates it for good.
        let run = f.consolidate().await;
        assert!(run.report.invalidated >= 1, "{:?}", run.report);
        let shown = show_in(&f.locations, &f.root(), f.pool(), &gone, &caller)
            .await
            .expect("invalidated");
        assert_eq!(shown.record.status, KnowledgeStatus::Invalidated);
        assert_eq!(shown.record.statement, None);
    }

    #[tokio::test]
    async fn list_counts_stale_sources_and_never_returns_their_text() {
        let f = Fixture::new().await;
        f.enable();
        let caller = ServiceCaller::local();
        for id in ["kept", "gone"] {
            f.memory(id, "[]", "").await;
        }
        f.consolidate().await;
        let records = f.records().await;
        let gone = statement_of(&records, "gone are issued")
            .knowledge_id
            .clone();
        let kept = statement_of(&records, "kept are issued")
            .knowledge_id
            .clone();
        let fresh = list_in(
            &f.locations,
            &f.root(),
            f.pool(),
            &ListOptions::default(),
            &caller,
        )
        .await
        .expect("list");
        assert_eq!(fresh.stale_sources, 0);

        f.delete_memory("gone").await;
        let page = list_in(
            &f.locations,
            &f.root(),
            f.pool(),
            &ListOptions::default(),
            &caller,
        )
        .await
        .expect("list");
        assert_eq!(page.stale_sources, 1);
        let by_id = |id: &str| {
            page.records
                .iter()
                .find(|record| record.knowledge_id == id)
                .unwrap_or_else(|| panic!("{id} is listed"))
        };
        assert_eq!(by_id(&gone).status, KnowledgeStatus::Invalidated);
        assert_eq!(
            by_id(&gone).status_reason.as_deref(),
            Some("source_missing")
        );
        assert_eq!(by_id(&gone).statement, None);
        assert!(by_id(&kept).statement.is_some());
        let text = serde_json::to_string(&page).expect("json");
        assert!(!text.contains("gone are issued"), "{text}");
        assert!(text.contains("\"stale_sources\":1"), "{text}");
    }

    #[tokio::test]
    async fn dataset_show_hides_items_citing_a_deleted_source() {
        let f = Fixture::new().await;
        f.enable();
        let caller = ServiceCaller::local();
        f.eligible().await;
        f.consolidate().await;
        let version = f.build().await;
        let records = f.records().await;
        let gone = statement_of(&records, "reflections store lives beside")
            .knowledge_id
            .clone();
        let before = dataset_show_in(
            &f.locations,
            &f.root(),
            f.pool(),
            &version,
            MAX_SHOWN_ITEMS,
            &caller,
        )
        .await
        .expect("dataset show");
        assert!(
            before
                .items
                .iter()
                .any(|item| item.evidence_ids.contains(&gone)),
            "an item cites the record"
        );

        f.delete_memory("m-store").await;
        let after = dataset_show_in(
            &f.locations,
            &f.root(),
            f.pool(),
            &version,
            MAX_SHOWN_ITEMS,
            &caller,
        )
        .await
        .expect("dataset show");
        assert!(after
            .items
            .iter()
            .all(|item| !item.evidence_ids.contains(&gone)));
        assert!(after.items_withheld > before.items_withheld);
        let text = serde_json::to_string(&after).expect("json");
        assert!(!text.contains(ELIGIBLE[0].1), "{text}");
        // Nothing was written: the dataset is still built with its items.
        let entry = f.dataset(&version).await;
        assert_eq!(entry.state, DatasetState::Built);
        assert!(entry.items_present);
    }

    #[tokio::test]
    async fn affected_lists_records_reflections_datasets_and_adapters() {
        let f = Fixture::new().await;
        let caller = ServiceCaller::local();
        let refused = affected_in(&f.locations, &f.root(), f.pool(), "memory:x", None, &caller)
            .await
            .expect_err("off");
        assert_eq!(refused.code(), "prohibited");

        f.enable();
        let none = affected_in(&f.locations, &f.root(), f.pool(), "memory:x", None, &caller)
            .await
            .expect("no identity yet");
        assert!(none.project_key.is_none() && none.records.is_empty());

        f.eligible().await;
        f.consolidate().await;
        let version = f.build().await;
        let records = f.records().await;
        let gone = statement_of(&records, "reflections store lives beside")
            .knowledge_id
            .clone();

        let adapters = FakeAdapters::default();
        let found = affected_in(
            &f.locations,
            &f.root(),
            f.pool(),
            "memory:m-store",
            Some(&adapters),
            &caller,
        )
        .await
        .expect("affected");
        assert_eq!(found.source_id, "memory:m-store");
        assert_eq!(found.records, vec![gone.clone()]);
        assert!(!found.reflections.is_empty());
        assert!(found
            .reflections
            .iter()
            .all(|id| !id.is_empty() && !id.contains(' ')));
        assert_eq!(found.datasets, vec![version.clone()]);
        assert_eq!(found.adapters, vec![adapter_of(&version)]);
        assert!(found.adapters_checked);
        // Ids only, never text.
        let text = serde_json::to_string(&found).expect("json");
        for (_, statement) in ELIGIBLE {
            assert!(!text.contains(statement), "{text}");
        }
        // Without an adapter step nobody looked.
        let unchecked = affected_in(
            &f.locations,
            &f.root(),
            f.pool(),
            "memory:m-store",
            None,
            &caller,
        )
        .await
        .expect("affected");
        assert!(unchecked.adapters.is_empty() && !unchecked.adapters_checked);
        assert_eq!(unchecked.datasets, found.datasets);
        // A source nothing derives from.
        let unknown = affected_in(
            &f.locations,
            &f.root(),
            f.pool(),
            "spec_revision:s9@1",
            Some(&adapters),
            &caller,
        )
        .await
        .expect("affected");
        assert!(unknown.records.is_empty() && unknown.datasets.is_empty());
        assert!(unknown.adapters.is_empty());
        // Malformed source ids.
        for bad in [
            "m-store",
            " memory:m-store",
            "memory:",
            "nokind:x",
            "memory:a\nb",
        ] {
            let error = affected_in(&f.locations, &f.root(), f.pool(), bad, None, &caller)
                .await
                .expect_err("malformed");
            assert_eq!(error.code(), "invalid", "{bad:?}");
        }
        let long = format!("memory:{}", "x".repeat(MAX_SOURCE_ID_BYTES));
        let error = affected_in(&f.locations, &f.root(), f.pool(), &long, None, &caller)
            .await
            .expect_err("too long");
        assert_eq!(error.code(), "invalid");
    }

    #[tokio::test]
    async fn sweep_dry_run_writes_nothing() {
        let f = Fixture::new().await;
        f.enable();
        let caller = ServiceCaller::local();
        f.eligible().await;
        f.consolidate().await;
        let version = f.build().await;
        f.purge("m-store").await;
        let before = f.records().await;

        let adapters = FakeAdapters::default();
        let dry = sweep_in(
            &f.locations,
            &f.root(),
            f.pool(),
            true,
            Some(&adapters),
            &caller,
        )
        .await
        .expect("dry sweep");
        assert!(dry.dry_run);
        let consolidated = dry.consolidate.as_ref().expect("consolidate step");
        assert!(consolidated.dry_run);
        assert!(consolidated.invalidated >= 1, "{consolidated:?}");
        assert!(dry.regeneration.as_ref().expect("regeneration").dry_run);
        assert_eq!(dry.vacuum, None);
        assert_eq!(dry.model, SWEEP_MODEL_STEP);
        assert_eq!(dry.revoked_items_deleted, 0);
        assert!(dry.adapters.is_some());
        assert!(adapters
            .calls
            .lock()
            .expect("calls")
            .iter()
            .all(|(_, dry_run)| *dry_run));

        // Nothing changed: the records, the dataset and its items.
        assert_eq!(f.records().await, before);
        let entry = f.dataset(&version).await;
        assert_eq!(entry.state, DatasetState::Built);
        assert!(entry.items_present);
        let still = affected_in(
            &f.locations,
            &f.root(),
            f.pool(),
            "memory:m-store",
            None,
            &caller,
        )
        .await
        .expect("affected");
        assert_eq!(still.datasets, vec![version]);
    }

    #[tokio::test]
    async fn sweep_revokes_datasets_and_reports_model_deferred() {
        let f = Fixture::new().await;
        let caller = ServiceCaller::local();
        let refused = sweep_in(&f.locations, &f.root(), f.pool(), false, None, &caller)
            .await
            .expect_err("off");
        assert_eq!(refused.code(), "prohibited");

        f.enable();
        let nothing = sweep_in(&f.locations, &f.root(), f.pool(), false, None, &caller)
            .await
            .expect("no store yet");
        assert!(nothing.note.is_some() && nothing.consolidate.is_none());
        assert_eq!(nothing.model, SWEEP_MODEL_STEP);

        f.eligible().await;
        f.consolidate().await;
        let version = f.build().await;
        let gone = statement_of(&f.records().await, "reflections store lives beside")
            .knowledge_id
            .clone();
        f.purge("m-store").await;

        let adapters = FakeAdapters::default();
        let swept = sweep_in(
            &f.locations,
            &f.root(),
            f.pool(),
            false,
            Some(&adapters),
            &caller,
        )
        .await
        .expect("sweep");
        assert!(!swept.dry_run);
        let consolidated = swept.consolidate.as_ref().expect("consolidate step");
        assert!(consolidated.invalidated >= 1, "{consolidated:?}");
        let regeneration = swept.regeneration.as_ref().expect("regeneration");
        assert_eq!(regeneration.datasets_revoked, vec![version.clone()]);
        assert!(regeneration.reflections_invalidated >= 1);
        assert!(regeneration.item_dirs_deleted >= 1);
        assert_eq!(
            swept.adapters.as_ref().map(|step| step.revoked.clone()),
            Some(vec![adapter_of(&version)])
        );
        assert_eq!(
            *adapters.calls.lock().expect("calls"),
            vec![(BTreeSet::from([version.clone()]), false)]
        );
        let vacuum = swept.vacuum.as_ref().expect("vacuumed");
        assert!(vacuum.reflections.is_some());
        assert_eq!(swept.model, "deferred (OD-26)");
        let text = serde_json::to_string(&swept).expect("json");
        assert!(text.contains("deferred (OD-26)"));
        for (_, statement) in ELIGIBLE {
            assert!(!text.contains(statement), "{text}");
        }

        // The dataset is revoked and its items are gone; nothing depends on
        // the purged memory any more; the record is invalidated in the store.
        let entry = f.dataset(&version).await;
        assert_eq!(entry.state, DatasetState::Revoked);
        assert!(!entry.items_present);
        let after = affected_in(
            &f.locations,
            &f.root(),
            f.pool(),
            "memory:m-store",
            Some(&adapters),
            &caller,
        )
        .await
        .expect("affected");
        assert!(after.records.is_empty());
        assert!(after.reflections.is_empty());
        assert!(after.datasets.is_empty());
        assert!(after.adapters.is_empty());
        let stored = f
            .records()
            .await
            .into_iter()
            .find(|record| record.knowledge_id == gone)
            .expect("kept until retention");
        assert_eq!(stored.status, KnowledgeStatus::Invalidated);
        assert_eq!(stored.statement, None);

        // A second sweep revokes nothing new.
        let again = sweep_in(&f.locations, &f.root(), f.pool(), false, None, &caller)
            .await
            .expect("second sweep");
        let regeneration = again.regeneration.expect("regeneration");
        assert!(regeneration.datasets_revoked.is_empty());
        assert_eq!(again.adapters, None);
    }

    #[tokio::test]
    async fn status_reports_binding_and_lease() {
        use ax_db::replication_binding::{
            write_refused, write_success, BindingRole, BindingTarget,
        };

        let f = Fixture::new().await;
        f.enable();
        let caller = ServiceCaller::local();
        let without = status_in(&f.locations, &f.root(), Some(f.pool()), &caller)
            .await
            .expect("status");
        assert_eq!(without.replication, None, "no identity yet");

        f.memory("m1", "[]", "").await;
        f.consolidate().await;
        let status = status_in(&f.locations, &f.root(), Some(f.pool()), &caller)
            .await
            .expect("status");
        let unbound = status.replication.expect("replication");
        assert_eq!(unbound.lease, ReplicaLease::Unbound);
        assert_eq!(unbound.cluster, None);
        assert_eq!(unbound.lease_days, crate::config::DEFAULT_LEASE_DAYS);
        assert!(
            !status
                .warnings
                .iter()
                .any(|warning| warning.contains("replication") || warning.contains("refused")),
            "{:?}",
            status.warnings
        );

        let key = f.key().await;
        let target = BindingTarget {
            cluster_id: "cluster-1".into(),
            project_id: "project_a".into(),
            node_id: "node-2".into(),
            role: BindingRole::Replica,
            offline_identity: key.key.clone(),
            canonical_root: key.local_alias.clone().expect("alias"),
        };
        write_success(f.pool(), &target, now_ms())
            .await
            .expect("bind");
        let status = status_in(&f.locations, &f.root(), Some(f.pool()), &caller)
            .await
            .expect("status");
        let live = status.replication.clone().expect("replication");
        assert_eq!(live.lease, ReplicaLease::Live);
        assert_eq!(live.cluster.as_deref(), Some("cluster-1"));
        assert_eq!(live.project.as_deref(), Some("project_a"));
        assert_eq!(live.role.as_deref(), Some("replica"));
        assert!(
            !status
                .warnings
                .iter()
                .any(|warning| warning.contains("replication") || warning.contains("refused")),
            "{:?}",
            status.warnings
        );
        let json = serde_json::to_value(&status).expect("json");
        assert_eq!(json["replication"]["lease"], "live");
        assert_eq!(json["replication"]["cluster"], "cluster-1");

        write_refused(f.pool(), &target, now_ms())
            .await
            .expect("refuse");
        let status = status_in(&f.locations, &f.root(), Some(f.pool()), &caller)
            .await
            .expect("status");
        assert_eq!(
            status.replication.expect("replication").lease,
            ReplicaLease::Refused
        );
        assert!(
            status
                .warnings
                .iter()
                .any(|warning| warning.contains("refused this node")),
            "{:?}",
            status.warnings
        );

        // A project may only shorten the lease; a longer one is a warning.
        std::fs::write(
            f.root().join("ax.json"),
            r#"{ "learnedMemory": { "replication": { "leaseDays": 400 } } }"#,
        )
        .expect("ax.json");
        let status = status_in(&f.locations, &f.root(), Some(f.pool()), &caller)
            .await
            .expect("status");
        assert_eq!(
            status.replication.expect("replication").lease_days,
            crate::config::DEFAULT_LEASE_DAYS
        );
        assert!(
            status
                .warnings
                .iter()
                .any(|warning| warning.contains("lengthen")),
            "{:?}",
            status.warnings
        );

        // Bound for another root: not bound here, and the lease fails
        // closed (P14-R10-F01), with both warnings.
        let moved = BindingTarget {
            canonical_root: "/elsewhere/checkout".into(),
            ..target
        };
        write_success(f.pool(), &moved, now_ms())
            .await
            .expect("bind elsewhere");
        let status = status_in(&f.locations, &f.root(), Some(f.pool()), &caller)
            .await
            .expect("status");
        let detached = status.replication.clone().expect("replication");
        assert_eq!(detached.lease, ReplicaLease::Detached);
        assert_eq!(detached.cluster, None);
        for expected in ["another checkout", "replica data without a binding"] {
            assert!(
                status
                    .warnings
                    .iter()
                    .any(|warning| warning.contains(expected)),
                "{expected}: {:?}",
                status.warnings
            );
        }
        let json = serde_json::to_value(&status).expect("json");
        assert_eq!(json["replication"]["lease"], "detached");
    }

    /// P14-R10-F01: replica-origin memories without any binding row (a
    /// Replica that has not synced since bindings exist) are reported as
    /// replica data without a binding, and a project without replica data
    /// stays `unbound` without that warning.
    #[tokio::test]
    async fn status_reports_replica_data_without_a_binding() {
        let f = Fixture::new().await;
        f.enable();
        let caller = ServiceCaller::local();
        f.memory("m1", "[]", "").await;
        f.consolidate().await;
        let plain = status_in(&f.locations, &f.root(), Some(f.pool()), &caller)
            .await
            .expect("status");
        assert_eq!(
            plain.replication.expect("replication").lease,
            ReplicaLease::Unbound
        );
        assert!(
            !plain
                .warnings
                .iter()
                .any(|warning| warning.contains("without a binding")),
            "{:?}",
            plain.warnings
        );

        f.replica_memory().await;
        let status = status_in(&f.locations, &f.root(), Some(f.pool()), &caller)
            .await
            .expect("status");
        assert_eq!(
            status.replication.expect("replication").lease,
            ReplicaLease::Detached
        );
        assert!(
            status
                .warnings
                .iter()
                .any(|warning| warning.contains("replica data without a binding")),
            "{:?}",
            status.warnings
        );
        assert!(
            !status
                .warnings
                .iter()
                .any(|warning| warning.contains("another checkout")),
            "no binding row is recorded: {:?}",
            status.warnings
        );
    }

    /// OD-37 answer 5 (P14-R10-F04): a refusal ends the lease at once, also
    /// for reads. Without any run in between, `show` and `list` return the
    /// record a replica-origin memory supports as `invalidated` with
    /// `source_revoked` and no statement; the store is not written, and a
    /// native record is untouched. A new success admits it again.
    #[tokio::test]
    async fn reads_apply_the_replica_lease_at_once() {
        use ax_db::replication_binding::{write_refused, write_success};

        let f = Fixture::new().await;
        f.enable();
        let caller = ServiceCaller::local();
        f.memory("m1", "[]", "").await;
        f.consolidate().await;
        f.replica_memory().await;
        let target = f.binding_target().await;
        write_success(f.pool(), &target, now_ms())
            .await
            .expect("bind");
        f.consolidate().await;
        let records = f.records().await;
        let replica = records
            .iter()
            .find(|record| {
                record
                    .source_ids
                    .contains(&"memory:replica:0a1b".to_string())
            })
            .expect("a record of the replica memory")
            .knowledge_id
            .clone();
        let native = statement_of(&records, "m1 are issued").knowledge_id.clone();
        let before = show_in(&f.locations, &f.root(), f.pool(), &replica, &caller)
            .await
            .expect("show");
        assert!(before.record.statement.is_some());

        // Refused: no consolidate, no sweep.
        write_refused(f.pool(), &target, now_ms())
            .await
            .expect("refuse");
        let shown = show_in(&f.locations, &f.root(), f.pool(), &replica, &caller)
            .await
            .expect("still found");
        assert_eq!(shown.record.status, KnowledgeStatus::Invalidated);
        assert_eq!(
            shown.record.status_reason.as_deref(),
            Some("source_revoked")
        );
        assert_eq!(shown.record.statement, None);
        assert!(!shown.record.training_eligible);
        let text = serde_json::to_string(&shown).expect("json");
        assert!(!text.contains(REPLICA_TITLE), "{text}");

        let page = list_in(
            &f.locations,
            &f.root(),
            f.pool(),
            &ListOptions::default(),
            &caller,
        )
        .await
        .expect("list");
        assert_eq!(page.stale_sources, 1);
        let listed = page
            .records
            .iter()
            .find(|record| record.knowledge_id == replica)
            .expect("listed");
        assert_eq!(listed.status_reason.as_deref(), Some("source_revoked"));
        assert_eq!(listed.statement, None);
        let text = serde_json::to_string(&page).expect("json");
        assert!(!text.contains(REPLICA_TITLE), "{text}");

        // The native record is untouched, and the store was not written.
        let other = show_in(&f.locations, &f.root(), f.pool(), &native, &caller)
            .await
            .expect("native");
        assert!(other.record.statement.is_some());
        let stored = f
            .records()
            .await
            .into_iter()
            .find(|record| record.knowledge_id == replica)
            .expect("stored");
        assert_eq!(stored.status, KnowledgeStatus::Active);

        // A new success admits the replica source again at read time.
        write_success(f.pool(), &target, now_ms())
            .await
            .expect("bind again");
        let again = show_in(&f.locations, &f.root(), f.pool(), &replica, &caller)
            .await
            .expect("show");
        assert!(again.record.statement.is_some());
    }

    /// P14-R10-F03: `dataset_validate` (what training validates with before
    /// it starts and before it packages) re-checks the sources of every
    /// evidence record. A memory purged after the build makes the dataset
    /// stale at once, without a consolidate or sweep in between, so its next
    /// build revokes it and training refuses it.
    #[tokio::test]
    async fn dataset_validate_rechecks_sources_without_a_run() {
        let f = Fixture::new().await;
        f.enable();
        let caller = ServiceCaller::local();
        f.eligible().await;
        f.consolidate().await;
        let version = f.build().await;
        let valid = dataset_validate_in(&f.locations, &f.root(), f.pool(), &version, &caller)
            .await
            .expect("validate");
        assert!(valid.ok, "{valid:?}");
        assert!(valid.stale_evidence.is_empty(), "{valid:?}");

        // The purge (a tombstone), through the real write path; no run.
        assert!(ax_memory::store::purge_memory(f.pool(), "m-store")
            .await
            .expect("purge"));
        let stale = dataset_validate_in(&f.locations, &f.root(), f.pool(), &version, &caller)
            .await
            .expect("validate");
        assert!(!stale.ok, "{stale:?}");
        assert!(stale.revocation_pending, "{stale:?}");
        assert!(
            stale
                .stale_evidence
                .iter()
                .any(|evidence| evidence.problem == "source_missing"),
            "{stale:?}"
        );
        // Nothing was written: the dataset is still built with its items.
        let entry = f.dataset(&version).await;
        assert_eq!(entry.state, DatasetState::Built);
        assert!(entry.items_present);
    }

    /// The lease reaches every run of the sources: a refused binding
    /// invalidates what a replica-origin memory supported at the next
    /// `consolidate` (`source_revoked`), and `sweep` runs with it too.
    #[tokio::test]
    async fn consolidate_and_sweep_apply_the_replica_lease() {
        use ax_db::replication_binding::{
            write_refused, write_success, BindingRole, BindingTarget,
        };

        let f = Fixture::new().await;
        f.enable();
        sqlx::query(
            "INSERT INTO memories
               (id, kind, title, body, tags, source, created_at, updated_at,
                status, enabled, trust_level, instruction_like, author)
             VALUES ('replica:0a1b', 'decision',
                     'The node snapshot keeps schema three with exactly four files', '',
                     '[]', 'ax-replica:cluster-1:project_a:node-1', 10, 10,
                     'active', 1, 'trusted', 0, '')",
        )
        .execute(f.pool())
        .await
        .expect("replica memory");
        f.memory("m1", "[]", "").await;
        f.consolidate().await;
        let key = f.key().await;
        let target = BindingTarget {
            cluster_id: "cluster-1".into(),
            project_id: "project_a".into(),
            node_id: "node-2".into(),
            role: BindingRole::Replica,
            offline_identity: key.key.clone(),
            canonical_root: key.local_alias.clone().expect("alias"),
        };
        write_success(f.pool(), &target, now_ms())
            .await
            .expect("bind");
        f.consolidate().await;
        let replica = |records: &[KnowledgeRecord]| {
            records
                .iter()
                .find(|record| {
                    record
                        .source_ids
                        .contains(&"memory:replica:0a1b".to_string())
                })
                .cloned()
        };
        let live = replica(&f.records().await).expect("a record of the replica memory");
        assert_eq!(live.status, KnowledgeStatus::Active);
        assert!(!live.training_eligible);

        write_refused(f.pool(), &target, now_ms())
            .await
            .expect("refuse");
        let swept = sweep_in(
            &f.locations,
            &f.root(),
            f.pool(),
            false,
            None,
            &ServiceCaller::local(),
        )
        .await
        .expect("sweep");
        assert!(swept.consolidate.expect("consolidate").invalidated >= 1);
        let revoked = f
            .records()
            .await
            .into_iter()
            .find(|record| record.knowledge_id == live.knowledge_id)
            .expect("kept until retention");
        assert_eq!(revoked.status, KnowledgeStatus::Invalidated);
        assert_eq!(revoked.status_reason.as_deref(), Some("source_revoked"));
        let native = statement_of(&f.records().await, "m1 are issued").clone();
        assert_eq!(native.status, KnowledgeStatus::Active);
    }
}

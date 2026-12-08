//! The one service behind the training and evaluation surfaces (P08-R04,
//! plan decision 9): `ax learned-memory hardware | train | evaluate |
//! feasibility` (ax-cli) and the `ax_learned_memory` actions `hardware`,
//! `train`, `train_status`, `train_cancel`, `evaluate` and `feasibility`
//! (ax-mcp) call these functions, so the two answer the same way. The
//! shape mirrors `ax_knowledge::service`: plain functions with `_in`
//! variants that take [`Locations`], a [`ServiceCaller`], and serde
//! result structs.
//!
//! | Action | Gate | Writes |
//! |---|---|---|
//! | [`hardware()`] | none (reported); works while learned memory is off | nothing |
//! | [`train_status`] | learned memory | nothing (job store opened read-only) |
//! | [`feasibility`] | learned memory | nothing |
//! | [`evaluate`] | learned memory; the dataset must validate for the caller | `evaluations/<eval_id>.json` and `evaluations/feasibility.json` |
//! | [`train_plan`] (dry run) | training | nothing: no job store, no lock, no spawn |
//! | [`train`] / [`start_train_in`] | training | a job, its directories, a draft adapter |
//! | [`train_cancel`] | learned memory | the job's state |
//!
//! **Gates.** Training needs the training gate
//! ([`crate::config::TrainingGate`]): learned memory on, training enabled
//! in the machine config and a trainer configured there. Everything else
//! here only reads what is on the machine and needs the learned-memory
//! gate (P06). `hardware` needs neither: it reports the machine and why
//! training is off. `train_cancel` needs only the learned-memory gate, so
//! a job can always be stopped, also after training was switched off
//! (stopping never starts work).
//!
//! **Authorisation.** The surface has decided that the caller may use this
//! project (the local server serves its own project; the remote server
//! checks the project grant, and the admin grant for `train`,
//! `train_cancel` and `evaluate`). What is left is checked here:
//! - The project key and the datasets come from
//!   `ax_knowledge::service::dataset_list_in` with the caller, so a dataset
//!   whose access scope excludes the caller is not found (T1).
//! - `evaluate` runs the retrieval baseline, which has no scope check of
//!   its own (P08-R03), only after `dataset_validate_in` for this caller
//!   reports the dataset `ok`: built, not revoked, every evidence record
//!   unchanged and readable by the caller through the knowledge store's
//!   checked reads. Its report holds ids, counts and metrics only.
//! - `train_status`, `train_cancel` and `feasibility` show only jobs and
//!   evaluations whose dataset version is in the caller's `dataset_list`
//!   (P08-R06/SV-F02, F16): a job or evaluation of a dataset the caller
//!   may not see is not found, or left out of a listing, and the
//!   feasibility record is shown only when its dataset is visible.
//! - The trainer's pid is returned to the local user only: a caller with
//!   a principal (a remote caller) gets job records without `pid` and no
//!   pid events.
//!
//! **Hardware override.** [`RunOptions::allow_unsupported_hardware`] is a
//! test and operator override. Only [`train_in`] takes it, for the local
//! CLI flag `--allow-unsupported-hardware`. [`start_train_in`], the entry
//! the MCP tool uses, always runs with [`RunOptions::default`], so no
//! remote caller can set it.
//!
//! **Replica refusal** (P14-R05, plan decision 10, OD-37 answer 7).
//! [`refuse_on_replica`] is the pure rule the surfaces apply to `train`
//! (and its dry run) before anything else: a Replica is refused
//! `prohibited`, and so is a node whose role cannot be read or is not a
//! known role (fail closed, as the orchestrator's `require_primary`). The
//! surfaces read `local_replication_status.role` from the machine store
//! and pass it through [`role_for_refusal`]. `consolidate`, `dataset_build`
//! and reads stay allowed on a Replica: they use this node's own store.
//!
//! **Adapter revocation** (P14-R05, plan decisions 4 and 9).
//! [`revoked_dataset_versions_in`] lists the datasets revoked on disk and
//! [`revoke_adapters_in`] marks the draft adapters trained on them
//! (`revocation.json`); together they are the adapter step of `sweep`,
//! which the surface passes to the knowledge layer, so ax-knowledge keeps
//! no ax-training dependency. Ids and counts only.
//!
//! **No local paths for remote callers.** Results that carry a local path
//! name it in a `*_path` field (or, for the dry run, inside the request),
//! which the MCP surface removes for remote callers. Job records, events,
//! evaluation reports and the feasibility record carry none. The trainer's
//! own error text is never returned (`JobOutcome::trainer_error` is not
//! serialised).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ax_knowledge::dataset::manifest::is_dataset_version;
use ax_knowledge::project::canonical_root;
use ax_knowledge::reflection::store::DATASETS_DIR;
use ax_knowledge::service::{dataset_list_in, dataset_validate_in};
use ax_knowledge::{
    DatasetListResult, DatasetState, KeySource, KnowledgeStore, Locations, ProjectKey,
    ServiceCaller,
};
use serde::Serialize;
use serde_json::{Map, Value};
use sqlx::SqlitePool;

use crate::config::{training_gate, TrainingConfig, TrainingGate, TrainingLimits};
use crate::error::{Result, TrainingError};
use crate::evaluation::{
    evaluate_with_baseline, list_reports, read_feasibility, read_report, record_feasibility,
    write_report, BaselineConfig, EvaluationReport, EvaluationSet, FeasibilityRecord,
    EVALUATIONS_DIR, FEASIBILITY_FILE,
};
use crate::hardware::{self, HardwareReport, MethodSupport};
use crate::jobs::model::{is_job_id, JobEvent, JobEventKind, JobRecord, JobSpec, JobState};
use crate::jobs::store::{JobFilter, JobStore, CHECKPOINTS_DIR, DB_FILE, JOBS_DIR, OUTPUT_DIR};
use crate::models;
use crate::package::{revoke_adapters_for, AdapterRevocationReport};
use crate::protocol::{
    DatasetInputs, Hyperparameters, RequestLimits, TrainRequest, TrainingMethod, PROTOCOL_VERSION,
};
use crate::runner::{
    cancel_job, run_job, CancelOutcome, CancelToken, DatasetSource, DatasetVerdict, JobOutcome,
    P07Datasets, RunHooks, RunObserver, RunOptions, RunRequest, RunUpdate,
};

/// Most jobs `train_status` lists.
pub const MAX_STATUS_JOBS: u32 = 100;
/// Most events `train_status` returns for one job (the newest).
pub const MAX_STATUS_EVENTS: usize = 200;

// ---- results ----

/// What `hardware` reports. No local paths: base models are named by id.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HardwareResult {
    /// The P06 learned-memory gate.
    pub learned_memory_enabled: bool,
    /// The training gate (learned memory, training enabled, a trainer).
    pub training_enabled: bool,
    /// Why training is off, when it is.
    pub training_off_reason: Option<String>,
    pub hardware: HardwareReport,
    /// Every method's support state against `maxMemoryMb`.
    pub support: Vec<MethodSupport>,
    pub limits: TrainingLimits,
    /// The ids of the configured base models.
    pub base_models: Vec<String>,
    pub warnings: Vec<String>,
}

/// What `train_status` returns. Ids, states, counts and metrics only.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TrainStatusResult {
    /// The project key, when the project has one.
    pub project_key: Option<String>,
    pub training_enabled: bool,
    pub training_off_reason: Option<String>,
    /// Newest first; the one job when a job id was given.
    pub jobs: Vec<JobRecord>,
    /// The newest events of the one job asked for, oldest first; empty for
    /// a listing.
    pub events: Vec<JobEvent>,
    /// Older events of that job that were left out.
    pub events_omitted: u64,
}

/// What a training dry run would send. Local only: the request names the
/// dataset files, the model path and the job directories.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TrainPlan {
    pub project_key: String,
    pub job_id: String,
    /// The state of an earlier job with the same id, if there is one.
    pub existing_state: Option<JobState>,
    /// Why the run would be refused, if it would.
    pub refused: Option<String>,
    pub hardware: HardwareReport,
    pub support: MethodSupport,
    /// The hardware is unsupported and `--allow-unsupported-hardware` was
    /// given: the run would go ahead and record the override.
    pub hardware_overridden: bool,
    /// The full P07 validation of the dataset.
    pub dataset: DatasetVerdict,
    /// The line the trainer would get on stdin (no spawn).
    pub request: TrainRequest,
    pub warnings: Vec<String>,
}

/// A job started in the background ([`start_train_in`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TrainStarted {
    pub job_id: String,
    pub attempt: u32,
    /// `queued` when the call returns; follow it with `train_status`.
    pub state: JobState,
    pub dataset_version: String,
    pub base_model_id: String,
}

/// What `evaluate` did.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EvaluateResult {
    /// The stored report: ids, counts and metrics, never item text.
    pub report: EvaluationReport,
    /// The feasibility record written with it (`not_measured`, OD-26).
    pub feasibility: FeasibilityRecord,
    /// Where the report is. Remote answers leave it out.
    pub report_path: Option<String>,
    /// Where the feasibility record is. Remote answers leave it out.
    pub feasibility_path: Option<String>,
}

/// What `feasibility` reports.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FeasibilityResult {
    pub project_key: Option<String>,
    /// The record, when an evaluation wrote one.
    pub record: Option<FeasibilityRecord>,
    /// The ids of the stored evaluation reports, sorted.
    pub evaluations: Vec<String>,
    /// Why there is no record, when there is none.
    pub note: Option<String>,
    /// Where the record is or would be. Remote answers leave it out.
    pub feasibility_path: Option<String>,
}

/// What to train. Anything left out takes its default.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrainInput {
    /// Default: the newest built dataset the caller may see.
    pub dataset_version: Option<String>,
    /// Default: the one base model configured on the machine.
    pub base_model_id: Option<String>,
    pub hyperparameters: Hyperparameters,
    pub seed: u64,
}

// ---- helpers ----

fn require_read(caller: &ServiceCaller) -> Result<()> {
    if caller.may_read {
        Ok(())
    } else {
        Err(TrainingError::Unauthorised(
            "caller may not read memory".into(),
        ))
    }
}

/// `<learned-memory>/<project dir>`.
fn project_dir(locations: &Locations, key: &ProjectKey) -> Result<PathBuf> {
    locations
        .learned_memory_root
        .as_ref()
        .map(|root| root.join(key.directory_name()))
        .ok_or_else(|| TrainingError::Io("no home directory".into()))
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// The project key and the datasets the caller may see, or `None` when the
/// project has no identity yet (and so no datasets, jobs or evaluations).
/// Checks the learned-memory gate and the caller's read permission.
async fn project_in(
    locations: &Locations,
    root: &Path,
    pool: &SqlitePool,
    caller: &ServiceCaller,
) -> Result<Option<(ProjectKey, DatasetListResult)>> {
    let listed = dataset_list_in(locations, root, pool, caller).await?;
    let Some(key) = listed.project_key.clone() else {
        return Ok(None);
    };
    let alias = Some(path_text(&canonical_root(root)));
    let key = ProjectKey::new(key, KeySource::OfflineIdentity, alias)?;
    Ok(Some((key, listed)))
}

/// The dataset versions the caller may see (its `dataset_list`).
fn visible_versions(listed: &DatasetListResult) -> BTreeSet<String> {
    listed
        .datasets
        .iter()
        .map(|entry| entry.dataset_version.clone())
        .collect()
}

/// The local user of this checkout (no principal). Only the local user
/// gets trainer pids.
fn is_local(caller: &ServiceCaller) -> bool {
    caller.principal.is_none()
}

/// Remove the trainer pid from job records and events.
fn hide_pids(jobs: &mut [JobRecord], events: &mut Vec<JobEvent>) {
    for job in jobs.iter_mut() {
        job.pid = None;
    }
    events.retain(|event| event.kind != JobEventKind::Pid);
    for event in events.iter_mut() {
        if let Some(detail) = event.detail.as_object_mut() {
            detail.remove("pid");
        }
    }
}

fn no_datasets() -> TrainingError {
    TrainingError::NotFound(
        "this project has no datasets yet; run `ax learned-memory dataset build` first".into(),
    )
}

/// `requested` when the caller may see it, else the newest built dataset
/// with its items on disk. A dataset the caller may not see is not found.
pub fn pick_dataset(listed: &DatasetListResult, requested: Option<&str>) -> Result<String> {
    match requested {
        Some(version) => {
            if !is_dataset_version(version) {
                return Err(TrainingError::Invalid(
                    "a dataset version is ds_ followed by 32 lowercase hex digits".into(),
                ));
            }
            if listed
                .datasets
                .iter()
                .any(|entry| entry.dataset_version == version)
            {
                Ok(version.to_string())
            } else {
                Err(TrainingError::NotFound(format!("no dataset {version}")))
            }
        }
        None => listed
            .datasets
            .iter()
            .find(|entry| entry.state == DatasetState::Built && entry.items_present)
            .map(|entry| entry.dataset_version.clone())
            .ok_or_else(|| {
                TrainingError::NotFound(
                    "this project has no built dataset; run `ax learned-memory dataset build` first"
                        .into(),
                )
            }),
    }
}

/// `requested`, else the one configured base model. `invalid` when several
/// are configured and none was named; `not_found` when none is.
pub fn pick_base_model(config: &TrainingConfig, requested: Option<&str>) -> Result<String> {
    if let Some(id) = requested {
        return Ok(id.to_string());
    }
    match config.base_models.as_slice() {
        [] => Err(TrainingError::NotFound(
            "no base model is configured: add one to learnedMemory.training.baseModels in ~/.ax/config.json"
                .into(),
        )),
        [only] => Ok(only.id.clone()),
        several => Err(TrainingError::Invalid(format!(
            "several base models are configured; name one ({})",
            several
                .iter()
                .map(|model| model.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

/// Hyperparameters from `name=value` pairs: the value is JSON when it
/// parses as JSON (`8`, `0.5`, `true`, `[1,2]`), else text. A name given
/// twice is refused.
pub fn parse_hyperparameters(pairs: &[String]) -> Result<Hyperparameters> {
    let mut map = Map::new();
    for pair in pairs {
        let (name, value) = pair.split_once('=').ok_or_else(|| {
            TrainingError::Invalid(format!("a hyperparameter is name=value, not {pair:?}"))
        })?;
        let name = name.trim();
        if name.is_empty() {
            return Err(TrainingError::Invalid(
                "a hyperparameter name is empty".into(),
            ));
        }
        let value = serde_json::from_str::<Value>(value)
            .unwrap_or_else(|_| Value::String(value.to_string()));
        if map.insert(name.to_string(), value).is_some() {
            return Err(TrainingError::Invalid(format!(
                "hyperparameter {name} is given twice"
            )));
        }
    }
    Hyperparameters::from_value(Value::Object(map))
}

async fn discover_hardware() -> Result<HardwareReport> {
    tokio::task::spawn_blocking(hardware::discover_cached)
        .await
        .map_err(|_| TrainingError::Io("hardware discovery failed".into()))
}

fn gate_for(locations: &Locations, root: &Path) -> TrainingGate {
    training_gate(locations.machine_config.as_deref(), root)
}

// ---- hardware ----

/// [`hardware_in`] with the machine's own [`Locations`].
pub async fn hardware(root: &Path) -> Result<HardwareResult> {
    hardware_in(&Locations::current(), root).await
}

/// The machine's hardware, every method's support state, the training
/// limits and why training is off. Works while learned memory is off: it
/// reads only the machine. Writes nothing.
pub async fn hardware_in(locations: &Locations, root: &Path) -> Result<HardwareResult> {
    let gate = gate_for(locations, root);
    let report = discover_hardware().await?;
    let support = hardware::support_all(&report, &gate.config);
    Ok(HardwareResult {
        learned_memory_enabled: gate.learned_memory_enabled,
        training_enabled: gate.enabled,
        training_off_reason: gate.reason().map(str::to_string),
        hardware: report,
        support,
        limits: gate.config.limits,
        base_models: gate
            .config
            .base_models
            .iter()
            .map(|model| model.id.clone())
            .collect(),
        warnings: gate.warnings,
    })
}

// ---- train status ----

/// [`train_status_in`] with the machine's own [`Locations`].
pub async fn train_status(
    root: &Path,
    pool: &SqlitePool,
    job_id: Option<&str>,
    caller: &ServiceCaller,
) -> Result<TrainStatusResult> {
    train_status_in(&Locations::current(), root, pool, job_id, caller).await
}

/// The project's jobs, newest first, or one job with its newest events.
/// Needs the learned-memory gate; reports the training gate. The job store
/// is opened read-only and never created. `not_found` for an unknown job.
pub async fn train_status_in(
    locations: &Locations,
    root: &Path,
    pool: &SqlitePool,
    job_id: Option<&str>,
    caller: &ServiceCaller,
) -> Result<TrainStatusResult> {
    locations.gate(root).require()?;
    require_read(caller)?;
    if let Some(id) = job_id {
        if !is_job_id(id) {
            return Err(TrainingError::Invalid(
                "a job id is job_ followed by 32 lowercase hex digits".into(),
            ));
        }
    }
    let gate = gate_for(locations, root);
    let mut result = TrainStatusResult {
        project_key: None,
        training_enabled: gate.enabled,
        training_off_reason: gate.reason().map(str::to_string),
        jobs: Vec::new(),
        events: Vec::new(),
        events_omitted: 0,
    };
    let no_job = |id: &str| TrainingError::NotFound(format!("no job {id}"));
    let Some((key, listed)) = project_in(locations, root, pool, caller).await? else {
        return match job_id {
            Some(id) => Err(no_job(id)),
            None => Ok(result),
        };
    };
    let visible = visible_versions(&listed);
    result.project_key = Some(key.key.clone());
    let dir = project_dir(locations, &key)?.join(JOBS_DIR);
    let Some(store) = JobStore::open_read_only_at(&dir, &key).await? else {
        return match job_id {
            Some(id) => Err(no_job(id)),
            None => Ok(result),
        };
    };
    let read = read_status(&store, job_id, &visible, &mut result).await;
    store.close().await;
    read?;
    if !is_local(caller) {
        hide_pids(&mut result.jobs, &mut result.events);
    }
    Ok(result)
}

async fn read_status(
    store: &JobStore,
    job_id: Option<&str>,
    visible: &BTreeSet<String>,
    result: &mut TrainStatusResult,
) -> Result<()> {
    match job_id {
        Some(id) => {
            let job = store.require(id).await?;
            if !visible.contains(&job.dataset_version) {
                // A job of a dataset the caller may not see does not exist
                // for it (T1).
                return Err(TrainingError::NotFound(format!("no job {id}")));
            }
            result.jobs.push(job);
            let mut events = store.events(id).await?;
            if events.len() > MAX_STATUS_EVENTS {
                let omitted = events.len() - MAX_STATUS_EVENTS;
                events.drain(..omitted);
                result.events_omitted = omitted as u64;
            }
            result.events = events;
        }
        None => {
            // Visibility before the limit (P08-C01-N05).
            result.jobs = store
                .list_for_datasets(
                    &JobFilter {
                        state: None,
                        limit: MAX_STATUS_JOBS,
                    },
                    visible,
                )
                .await?;
        }
    }
    Ok(())
}

// ---- train ----

/// Everything a run needs, resolved and checked against the gate.
struct Resolved {
    key: ProjectKey,
    gate: TrainingGate,
    request: RunRequest,
    datasets: P07Datasets,
    jobs_dir: PathBuf,
}

async fn resolve_train(
    locations: &Locations,
    root: &Path,
    pool: &SqlitePool,
    input: &TrainInput,
    caller: &ServiceCaller,
) -> Result<Resolved> {
    let gate = gate_for(locations, root);
    gate.require()?;
    if gate.config.allow_external_training {
        return Err(TrainingError::Prohibited(
            "external training is not permitted in this release".into(),
        ));
    }
    require_read(caller)?;
    let (key, listed) = project_in(locations, root, pool, caller)
        .await?
        .ok_or_else(no_datasets)?;
    let dataset_version = pick_dataset(&listed, input.dataset_version.as_deref())?;
    let base_model_id = pick_base_model(&gate.config, input.base_model_id.as_deref())?;
    let datasets = P07Datasets::new(
        locations.clone(),
        root.to_path_buf(),
        pool.clone(),
        caller.clone(),
        &key,
    )?;
    let jobs_dir = project_dir(locations, &key)?.join(JOBS_DIR);
    Ok(Resolved {
        key,
        gate,
        request: RunRequest {
            dataset_version,
            base_model_id,
            method: TrainingMethod::Lora,
            hyperparameters: input.hyperparameters.clone(),
            seed: input.seed,
        },
        datasets,
        jobs_dir,
    })
}

/// [`train_plan_in`] with the machine's own [`Locations`].
pub async fn train_plan(
    root: &Path,
    pool: &SqlitePool,
    input: &TrainInput,
    allow_unsupported_hardware: bool,
    caller: &ServiceCaller,
) -> Result<TrainPlan> {
    train_plan_in(
        &Locations::current(),
        root,
        pool,
        input,
        allow_unsupported_hardware,
        caller,
    )
    .await
}

/// A training dry run: the checks [`run_job`] makes before it takes the
/// lock (gate, model, hardware, the full P07 dataset validation, the
/// inputs), the job id, and the request the trainer would get. Starts no
/// process, takes no lock, creates no job store or directory. A refusal of
/// the gate, the model or the dataset is an `Err`, as in a real run;
/// unsupported hardware (without the override) and a duplicate are
/// reported in [`TrainPlan::refused`], so the request is still shown.
pub async fn train_plan_in(
    locations: &Locations,
    root: &Path,
    pool: &SqlitePool,
    input: &TrainInput,
    allow_unsupported_hardware: bool,
    caller: &ServiceCaller,
) -> Result<TrainPlan> {
    let resolved = resolve_train(locations, root, pool, input, caller).await?;
    let request = &resolved.request;
    let model = models::select(&resolved.gate.config.base_models, &request.base_model_id)?.clone();
    let report = discover_hardware().await?;
    let support = hardware::support_for(&report, &resolved.gate.config, request.method);
    let supported = support.state.is_supported();
    let mut refused = None;
    if !supported && !allow_unsupported_hardware {
        refused = Some(format!(
            "{}: {}",
            crate::runner::UNSUPPORTED_HARDWARE,
            support.state.reason()
        ));
    }
    let verdict = resolved.datasets.validate(&request.dataset_version).await?;
    verdict.require_trainable(&request.dataset_version)?;
    let datasets_dir = resolved.datasets.datasets_dir();
    crate::runner::dataset::check_project(
        &datasets_dir,
        &request.dataset_version,
        &resolved.key.key,
    )?;
    let inputs = DatasetInputs::from_dataset(&datasets_dir, &request.dataset_version)?;
    crate::runner::dataset::check_inputs(&datasets_dir, &inputs)?;
    let spec = JobSpec {
        project_key: resolved.key.key.clone(),
        dataset_version: request.dataset_version.clone(),
        dataset_manifest_hash: inputs.manifest_hash.clone(),
        base_model_id: model.id.clone(),
        base_model_revision: model.revision.clone(),
        method: request.method,
        hyperparameters: request.hyperparameters.clone(),
        seed: request.seed,
    };
    spec.validate()?;
    let job_id = spec.job_id();
    let existing = match JobStore::open_read_only_at(&resolved.jobs_dir, &resolved.key).await? {
        Some(store) => {
            let found = store.get(&job_id).await;
            store.close().await;
            found?
        }
        None => None,
    };
    let (attempt, resume_from) = match &existing {
        None => (1, None),
        Some(record) => match record.state {
            JobState::Queued => (record.attempt, None),
            JobState::Failed | JobState::Cancelled => (
                record.attempt.saturating_add(1),
                record.last_checkpoint.clone(),
            ),
            state => {
                refused.get_or_insert_with(|| {
                    format!("job {job_id} is already {state}: an identical job is refused")
                });
                (record.attempt, None)
            }
        },
    };
    let job_dir = resolved.jobs_dir.join(&job_id);
    let limits = resolved.gate.config.limits;
    // The trainer gets the staged copies, never the dataset directory.
    let staged =
        crate::runner::dataset::staged_inputs(&inputs, &job_dir.join(crate::runner::INPUTS_DIR));
    let train_request = TrainRequest {
        protocol_version: PROTOCOL_VERSION,
        job_id: job_id.clone(),
        attempt,
        method: request.method,
        base_model: model,
        dataset: staged,
        hyperparameters: request.hyperparameters.clone(),
        seed: request.seed.to_string(),
        output_dir: job_dir.join(OUTPUT_DIR),
        checkpoint_dir: job_dir.join(CHECKPOINTS_DIR),
        resume_from,
        limits: RequestLimits {
            max_memory_mb: limits.max_memory_mb,
            max_wall_seconds: limits.max_wall_seconds,
            max_output_bytes: limits.max_output_bytes,
        },
    };
    train_request.validate()?;
    Ok(TrainPlan {
        project_key: resolved.key.key,
        job_id,
        existing_state: existing.map(|record| record.state),
        refused,
        hardware: report,
        support,
        hardware_overridden: !supported && allow_unsupported_hardware,
        dataset: verdict,
        request: train_request,
        warnings: resolved.gate.warnings,
    })
}

/// [`train_in`] with the machine's own [`Locations`].
pub async fn train(
    root: &Path,
    pool: &SqlitePool,
    input: &TrainInput,
    allow_unsupported_hardware: bool,
    hooks: &RunHooks,
    caller: &ServiceCaller,
) -> Result<JobOutcome> {
    train_in(
        &Locations::current(),
        root,
        pool,
        input,
        allow_unsupported_hardware,
        hooks,
        caller,
    )
    .await
}

/// Run one training job to its end in this task ([`run_job`]); the local
/// CLI. `allow_unsupported_hardware` is the operator override of the local
/// CLI flag; no remote surface reaches this function.
pub async fn train_in(
    locations: &Locations,
    root: &Path,
    pool: &SqlitePool,
    input: &TrainInput,
    allow_unsupported_hardware: bool,
    hooks: &RunHooks,
    caller: &ServiceCaller,
) -> Result<JobOutcome> {
    let resolved = resolve_train(locations, root, pool, input, caller).await?;
    let store = JobStore::open_at(&resolved.jobs_dir, &resolved.key).await?;
    let options = RunOptions {
        allow_unsupported_hardware,
        ..RunOptions::default()
    };
    let outcome = run_job(
        &store,
        &resolved.gate,
        &resolved.datasets,
        &resolved.request,
        &options,
        hooks,
    )
    .await;
    store.close().await;
    outcome
}

/// Start one training job in a background task and return once the job is
/// queued (or the run was refused before it existed); the MCP tool. Always
/// [`RunOptions::default`]: the hardware override is never available here.
/// The runner's project run lock refuses a second run (`busy`) while one is
/// running, in this process or another. Follow the job with
/// [`train_status_in`]; stop it with [`train_cancel_in`]. When the process
/// ends before the job does, the next run (or a cancel) recovers the job as
/// `failed (interrupted)`.
pub async fn start_train_in(
    locations: &Locations,
    root: &Path,
    pool: &SqlitePool,
    input: &TrainInput,
    caller: &ServiceCaller,
) -> Result<TrainStarted> {
    let Resolved {
        key,
        gate,
        request,
        datasets,
        jobs_dir,
    } = resolve_train(locations, root, pool, input, caller).await?;
    let store = JobStore::open_at(&jobs_dir, &key).await?;
    let (sender, receiver) = tokio::sync::oneshot::channel::<(String, u32)>();
    let sender = Arc::new(Mutex::new(Some(sender)));
    let observer: RunObserver = Arc::new(move |update: &RunUpdate| {
        if let RunUpdate::Queued { job_id, attempt } = update {
            let taken = sender.lock().ok().and_then(|mut slot| slot.take());
            if let Some(sender) = taken {
                let _ = sender.send((job_id.clone(), *attempt));
            }
        }
    });
    let hooks = RunHooks {
        cancel: CancelToken::new(),
        observer: Some(observer),
    };
    let dataset_version = request.dataset_version.clone();
    let base_model_id = request.base_model_id.clone();
    let task = tokio::spawn(async move {
        let options = RunOptions::default();
        let result = run_job(&store, &gate, &datasets, &request, &options, &hooks).await;
        // Dropping the hooks drops the sender, so a run refused before its
        // job existed wakes the caller.
        drop(hooks);
        store.close().await;
        match &result {
            Ok(outcome) => ax_utils::logger::log_debug(&format!(
                "training: job {} ended {}",
                outcome.record.job_id, outcome.record.state
            )),
            Err(error) => ax_utils::logger::log_debug(&format!("training: run refused: {error}")),
        }
        result
    });
    match receiver.await {
        Ok((job_id, attempt)) => Ok(TrainStarted {
            job_id,
            attempt,
            state: JobState::Queued,
            dataset_version,
            base_model_id,
        }),
        Err(_) => match task.await {
            Ok(Ok(outcome)) => Ok(TrainStarted {
                job_id: outcome.record.job_id,
                attempt: outcome.record.attempt,
                state: outcome.record.state,
                dataset_version,
                base_model_id,
            }),
            Ok(Err(error)) => Err(error),
            Err(_) => Err(TrainingError::Io("the training task failed".into())),
        },
    }
}

// ---- cancel ----

/// [`train_cancel_in`] with the machine's own [`Locations`].
pub async fn train_cancel(
    root: &Path,
    pool: &SqlitePool,
    job_id: &str,
    caller: &ServiceCaller,
) -> Result<CancelOutcome> {
    train_cancel_in(&Locations::current(), root, pool, job_id, caller).await
}

/// Cancel a job ([`cancel_job`]): a queued job at once; a running one
/// through its runner (cancel line, grace period, kill), or by recovery when
/// its runner is gone. Needs the learned-memory gate only, so a job can be
/// stopped after training was switched off. `not_found` when the project
/// has no such job; `invalid` when it already finished.
pub async fn train_cancel_in(
    locations: &Locations,
    root: &Path,
    pool: &SqlitePool,
    job_id: &str,
    caller: &ServiceCaller,
) -> Result<CancelOutcome> {
    locations.gate(root).require()?;
    require_read(caller)?;
    if !is_job_id(job_id) {
        return Err(TrainingError::Invalid(
            "a job id is job_ followed by 32 lowercase hex digits".into(),
        ));
    }
    let no_job = || TrainingError::NotFound(format!("no job {job_id}"));
    let (key, listed) = project_in(locations, root, pool, caller)
        .await?
        .ok_or_else(no_job)?;
    let visible = visible_versions(&listed);
    let dir = project_dir(locations, &key)?.join(JOBS_DIR);
    if !dir.join(DB_FILE).is_file() {
        return Err(no_job());
    }
    let store = JobStore::open_at(&dir, &key).await?;
    let outcome = match store.get(job_id).await {
        Ok(Some(job)) if visible.contains(&job.dataset_version) => cancel_job(&store, job_id).await,
        Ok(_) => Err(no_job()),
        Err(error) => Err(error),
    };
    store.close().await;
    let mut outcome = outcome?;
    if !is_local(caller) {
        outcome.record.pid = None;
    }
    Ok(outcome)
}

// ---- evaluate ----

/// [`evaluate_in`] with the machine's own [`Locations`].
pub async fn evaluate(
    root: &Path,
    pool: &SqlitePool,
    dataset_version: Option<&str>,
    caller: &ServiceCaller,
) -> Result<EvaluateResult> {
    evaluate_in(&Locations::current(), root, pool, dataset_version, caller).await
}

/// Evaluate a dataset's held-out set (else its test set) with the retrieval
/// baseline, store the report, and record the feasibility gate as
/// `not_measured` (OD-26) with the baseline's summary. Needs the
/// learned-memory gate; the training gate does not apply (nothing trains).
/// The dataset must validate for this caller first (see the module
/// documentation). `pool` is the project `ax.db`; recall only reads it.
pub async fn evaluate_in(
    locations: &Locations,
    root: &Path,
    pool: &SqlitePool,
    dataset_version: Option<&str>,
    caller: &ServiceCaller,
) -> Result<EvaluateResult> {
    let gate = locations.gate(root);
    gate.require()?;
    require_read(caller)?;
    let (key, listed) = project_in(locations, root, pool, caller)
        .await?
        .ok_or_else(no_datasets)?;
    let version = pick_dataset(&listed, dataset_version)?;
    // The baseline checks no scope itself (P08-R03): authorise first.
    let checked = dataset_validate_in(locations, root, pool, &version, caller).await?;
    if !checked.ok || checked.revoked || checked.revocation_pending {
        return Err(TrainingError::Invalid(format!(
            "dataset {version} does not validate for this caller; run `ax learned-memory dataset validate {version}`"
        )));
    }
    let project = project_dir(locations, &key)?;
    let set = EvaluationSet::from_dataset(&project.join(DATASETS_DIR), &version)?;
    let knowledge = KnowledgeStore::open_read_only_at(
        &locations.knowledge_dir(&key)?,
        &key,
        locations.limits(root).limits,
    )
    .await?
    .ok_or_else(|| {
        TrainingError::NotFound(
            "this project has no knowledge store yet; run `ax learned-memory consolidate` first"
                .into(),
        )
    })?;
    let hardware = match discover_hardware().await {
        Ok(report) => report,
        Err(error) => {
            knowledge.close().await;
            return Err(error);
        }
    };
    let report = evaluate_with_baseline(
        &gate,
        &set,
        &knowledge,
        pool,
        &BaselineConfig::default(),
        hardware.clone(),
        ax_knowledge::model::now_ms(),
    )
    .await;
    knowledge.close().await;
    drop(set);
    let report = report?;
    let dir = project.join(EVALUATIONS_DIR);
    let report_path = write_report(&dir, &report)?;
    let feasibility = FeasibilityRecord::not_measured(
        &key.key,
        hardware,
        Some(&report),
        ax_knowledge::model::now_ms(),
    )?;
    let feasibility_path = record_feasibility(&dir, &feasibility)?;
    Ok(EvaluateResult {
        report,
        feasibility,
        report_path: Some(path_text(&report_path)),
        feasibility_path: Some(path_text(&feasibility_path)),
    })
}

// ---- feasibility ----

/// [`feasibility_in`] with the machine's own [`Locations`].
pub async fn feasibility(
    root: &Path,
    pool: &SqlitePool,
    caller: &ServiceCaller,
) -> Result<FeasibilityResult> {
    feasibility_in(&Locations::current(), root, pool, caller).await
}

/// The feasibility record and the stored evaluation ids. Needs the
/// learned-memory gate. Writes nothing.
pub async fn feasibility_in(
    locations: &Locations,
    root: &Path,
    pool: &SqlitePool,
    caller: &ServiceCaller,
) -> Result<FeasibilityResult> {
    locations.gate(root).require()?;
    require_read(caller)?;
    let mut result = FeasibilityResult {
        project_key: None,
        record: None,
        evaluations: Vec::new(),
        note: None,
        feasibility_path: None,
    };
    let Some((key, listed)) = project_in(locations, root, pool, caller).await? else {
        result.note = Some("the project has no identity yet; nothing was evaluated".into());
        return Ok(result);
    };
    let visible = visible_versions(&listed);
    result.project_key = Some(key.key.clone());
    let dir = project_dir(locations, &key)?.join(EVALUATIONS_DIR);
    result.feasibility_path = Some(path_text(&dir.join(FEASIBILITY_FILE)));
    // Only evaluations of datasets the caller may see (T1); an unreadable
    // report is left out.
    result.evaluations = list_reports(&dir)?
        .into_iter()
        .filter(|eval_id| {
            read_report(&dir, eval_id).is_ok_and(|report| visible.contains(&report.dataset_version))
        })
        .collect();
    let record = read_feasibility(&dir)?;
    let hidden = record.as_ref().is_some_and(|record| {
        [&record.baseline, &record.learned]
            .into_iter()
            .flatten()
            .any(|summary| !visible.contains(&summary.dataset_version))
    });
    if hidden {
        result.note =
            Some("the feasibility record covers a dataset this caller may not see".into());
    } else {
        result.record = record;
        if result.record.is_none() {
            result.note = Some(
                "no feasibility record yet; `ax learned-memory evaluate` records one (not_measured under OD-26)"
                    .into(),
            );
        }
    }
    Ok(result)
}

// ---- replica refusal (P14-R05, plan decision 10) ----

/// `local_replication_status.role` of a Replica.
pub const REPLICA_ROLE: &str = "replica";
/// `local_replication_status.role` of a Primary.
pub const PRIMARY_ROLE: &str = "primary";
/// The role [`role_for_refusal`] gives a machine with no replication set
/// up (no `local_replication_status` row).
pub const STANDALONE_ROLE: &str = "standalone";
/// The refusal on a Replica.
pub const REPLICA_REFUSAL_TEXT: &str =
    "this node is a Replica: training runs only on a Primary or a node without replication";
/// The refusal when the role cannot be read or is not known.
pub const ROLE_UNKNOWN_TEXT: &str =
    "the replication role of this node cannot be read; training is refused until it can";

/// The rule of plan decision 10: `Ok` only for a node proven not to be a
/// Replica, that is [`PRIMARY_ROLE`] or [`STANDALONE_ROLE`] (ASCII case
/// and surrounding spaces ignored). [`REPLICA_ROLE`] is `prohibited`
/// ([`REPLICA_REFUSAL_TEXT`]); `None` (the role could not be read) and any
/// other text are `prohibited` too ([`ROLE_UNKNOWN_TEXT`], fail closed).
pub fn refuse_on_replica(role: Option<&str>) -> Result<()> {
    let Some(role) = role.map(str::trim) else {
        return Err(TrainingError::Prohibited(ROLE_UNKNOWN_TEXT.into()));
    };
    if role.eq_ignore_ascii_case(REPLICA_ROLE) {
        return Err(TrainingError::Prohibited(REPLICA_REFUSAL_TEXT.into()));
    }
    if role.eq_ignore_ascii_case(PRIMARY_ROLE) || role.eq_ignore_ascii_case(STANDALONE_ROLE) {
        return Ok(());
    }
    Err(TrainingError::Prohibited(ROLE_UNKNOWN_TEXT.into()))
}

/// The argument of [`refuse_on_replica`] from a read of this machine's
/// replication role (for example `ax_global_db::access::
/// local_replication_status(pool).await.map(|row| row.map(|row| row.role))`):
/// a role is itself, no row (no replication set up) is [`STANDALONE_ROLE`],
/// and a read error is `None` (refused).
pub fn role_for_refusal<E>(read: std::result::Result<Option<String>, E>) -> Option<String> {
    match read {
        Ok(Some(role)) => Some(role),
        Ok(None) => Some(STANDALONE_ROLE.to_string()),
        Err(_) => None,
    }
}

// ---- adapter revocation (P14-R05, plan decisions 4 and 9) ----

/// The dataset versions of `key` that are revoked on disk (manifest kept,
/// train items gone: the P07 revocation), sorted. A project without a
/// datasets directory has none.
pub fn revoked_dataset_versions_in(
    locations: &Locations,
    key: &ProjectKey,
) -> Result<BTreeSet<String>> {
    let datasets_dir = project_dir(locations, key)?.join(DATASETS_DIR);
    let entries = match std::fs::read_dir(&datasets_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(error) => return Err(error.into()),
    };
    let mut revoked = BTreeSet::new();
    for entry in entries {
        let entry = entry?;
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if is_dataset_version(&name)
            && crate::runner::recover::dataset_revoked_on_disk(&datasets_dir, &name)
        {
            revoked.insert(name);
        }
    }
    Ok(revoked)
}

/// Mark the draft adapters of `key` trained on one of `datasets` revoked
/// (`revocation.json`, [`crate::package::revoke_adapters_for`]); with
/// `dry_run`, only count them. The surface has checked the admin grant.
pub fn revoke_adapters_in(
    locations: &Locations,
    key: &ProjectKey,
    datasets: &BTreeSet<String>,
    dry_run: bool,
) -> Result<AdapterRevocationReport> {
    let jobs_dir = project_dir(locations, key)?.join(JOBS_DIR);
    revoke_adapters_for(&jobs_dir, datasets, ax_knowledge::model::now_ms(), dry_run)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ax_knowledge::DatasetEntry;
    use serde_json::json;

    fn version(c: char) -> String {
        format!("ds_{}", c.to_string().repeat(32))
    }

    fn entry(c: char, state: DatasetState, items_present: bool) -> DatasetEntry {
        DatasetEntry {
            dataset_version: version(c),
            state,
            item_count: 3,
            created_at_ms: 1,
            revoked_reason: None,
            revoked_at_ms: None,
            manifest_present: true,
            items_present,
            counts: Default::default(),
        }
    }

    fn listed(entries: Vec<DatasetEntry>) -> DatasetListResult {
        DatasetListResult {
            project_key: Some("proj".into()),
            datasets: entries,
            hidden: 1,
        }
    }

    #[test]
    fn the_default_dataset_is_the_newest_built_one_with_items() {
        let list = listed(vec![
            entry('a', DatasetState::Revoked, false),
            entry('b', DatasetState::Built, false),
            entry('c', DatasetState::Built, true),
            entry('d', DatasetState::Built, true),
        ]);
        assert_eq!(pick_dataset(&list, None).expect("newest"), version('c'));
        // A named dataset must be visible to the caller.
        assert_eq!(
            pick_dataset(&list, Some(&version('a'))).expect("listed"),
            version('a')
        );
        let hidden = pick_dataset(&list, Some(&version('e'))).expect_err("hidden");
        assert_eq!(hidden.code(), "not_found");
        assert_eq!(
            pick_dataset(&list, Some("ds_nope"))
                .expect_err("shape")
                .code(),
            "invalid"
        );
        let empty = listed(vec![entry('a', DatasetState::Revoked, false)]);
        assert_eq!(
            pick_dataset(&empty, None).expect_err("none").code(),
            "not_found"
        );
    }

    #[test]
    fn the_default_model_is_the_only_one() {
        let mut config = TrainingConfig::default();
        assert_eq!(
            pick_base_model(&config, None).expect_err("none").code(),
            "not_found"
        );
        assert_eq!(pick_base_model(&config, Some("x")).expect("named"), "x");
        let model = |id: &str| crate::models::BaseModelDescriptor {
            id: id.into(),
            revision: crate::models::tests::REVISION.into(),
            licence: "apache-2.0".into(),
            path: PathBuf::from("/nonexistent"),
            parameters: 1,
            format: crate::models::ModelFormat::ALL[0],
        };
        config.base_models.push(model("org/one"));
        assert_eq!(pick_base_model(&config, None).expect("one"), "org/one");
        config.base_models.push(model("org/two"));
        let error = pick_base_model(&config, None).expect_err("several");
        assert_eq!(error.code(), "invalid");
        assert!(error.message().contains("org/one, org/two"), "{error}");
    }

    #[test]
    fn hyperparameters_parse_json_values_and_text() {
        let parsed = parse_hyperparameters(&[
            "rank=8".into(),
            "alpha=0.5".into(),
            "name=plain text".into(),
            "layers=[1,2]".into(),
        ])
        .expect("parsed");
        assert_eq!(
            parsed.to_value(),
            json!({"rank": 8, "alpha": 0.5, "name": "plain text", "layers": [1, 2]})
        );
        assert_eq!(
            parse_hyperparameters(&["rank".into()])
                .expect_err("no =")
                .code(),
            "invalid"
        );
        assert_eq!(
            parse_hyperparameters(&["=1".into()])
                .expect_err("no name")
                .code(),
            "invalid"
        );
        assert_eq!(
            parse_hyperparameters(&["a=1".into(), "a=2".into()])
                .expect_err("twice")
                .code(),
            "invalid"
        );
        assert_eq!(
            parse_hyperparameters(&[]).expect("empty"),
            Hyperparameters::empty()
        );
    }

    fn locations(home: &Path, machine: Option<PathBuf>) -> Locations {
        Locations {
            machine_config: machine,
            learned_memory_root: Some(home.join("learned-memory")),
        }
    }

    async fn memory_pool() -> SqlitePool {
        sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .expect("pool")
    }

    /// Off by default: hardware answers, every other action is refused
    /// before it touches the project, and nothing is written.
    #[tokio::test]
    async fn only_hardware_works_while_learned_memory_is_off() {
        let home = tempfile::tempdir().expect("home");
        let project = tempfile::tempdir().expect("project");
        let locations = locations(home.path(), None);
        let root = project.path();
        let pool = memory_pool().await;
        let caller = ServiceCaller::local();

        let hardware = hardware_in(&locations, root).await.expect("hardware");
        assert!(!hardware.learned_memory_enabled);
        assert!(!hardware.training_enabled);
        assert!(hardware
            .training_off_reason
            .as_deref()
            .is_some_and(|reason| reason.starts_with("learned memory is off")));
        assert_eq!(hardware.support.len(), TrainingMethod::ALL.len());

        let input = TrainInput::default();
        let errors = [
            train_status_in(&locations, root, &pool, None, &caller)
                .await
                .map(|_| ())
                .expect_err("status"),
            train_plan_in(&locations, root, &pool, &input, false, &caller)
                .await
                .map(|_| ())
                .expect_err("plan"),
            train_in(
                &locations,
                root,
                &pool,
                &input,
                true,
                &RunHooks::default(),
                &caller,
            )
            .await
            .map(|_| ())
            .expect_err("train"),
            start_train_in(&locations, root, &pool, &input, &caller)
                .await
                .map(|_| ())
                .expect_err("start"),
            train_cancel_in(
                &locations,
                root,
                &pool,
                &format!("job_{}", "0".repeat(32)),
                &caller,
            )
            .await
            .map(|_| ())
            .expect_err("cancel"),
            evaluate_in(&locations, root, &pool, None, &caller)
                .await
                .map(|_| ())
                .expect_err("evaluate"),
            feasibility_in(&locations, root, &pool, &caller)
                .await
                .map(|_| ())
                .expect_err("feasibility"),
        ];
        for error in errors {
            assert_eq!(error.code(), "prohibited", "{error}");
        }
        assert!(!home.path().join("learned-memory").exists());
    }

    /// Learned memory on, training off: training is refused with the
    /// training reason; the reads are not refused by the training gate.
    #[tokio::test]
    async fn training_needs_the_training_gate() {
        let home = tempfile::tempdir().expect("home");
        let project = tempfile::tempdir().expect("project");
        let machine = home.path().join("config.json");
        std::fs::write(
            &machine,
            r#"{"memoryProviders": {"enabled": true, "providers": {"learned": true}}}"#,
        )
        .expect("config");
        let locations = locations(home.path(), Some(machine));
        let root = project.path();
        let pool = memory_pool().await;
        let caller = ServiceCaller::local();
        let input = TrainInput::default();
        for error in [
            train_plan_in(&locations, root, &pool, &input, false, &caller)
                .await
                .map(|_| ())
                .expect_err("plan"),
            train_in(
                &locations,
                root,
                &pool,
                &input,
                true,
                &RunHooks::default(),
                &caller,
            )
            .await
            .map(|_| ())
            .expect_err("train"),
            start_train_in(&locations, root, &pool, &input, &caller)
                .await
                .map(|_| ())
                .expect_err("start"),
        ] {
            assert_eq!(error.code(), "prohibited", "{error}");
            assert!(error.message().starts_with("training is off"), "{error}");
        }
        let hardware = hardware_in(&locations, root).await.expect("hardware");
        assert!(hardware.learned_memory_enabled);
        assert!(!hardware.training_enabled);
        // Reads pass the gate; this project has no identity, so nothing is
        // listed.
        let status = train_status_in(&locations, root, &pool, None, &caller)
            .await
            .expect("status");
        assert!(status.jobs.is_empty() && status.project_key.is_none());
        assert!(!status.training_enabled);
        let none = feasibility_in(&locations, root, &pool, &caller)
            .await
            .expect("feasibility");
        assert!(none.record.is_none() && none.note.is_some());
    }

    #[test]
    fn pids_are_hidden_from_remote_callers() {
        assert!(is_local(&ServiceCaller::local()));
        assert!(!is_local(&ServiceCaller::principal("remote-user")));
        let spec = crate::jobs::model::tests::spec();
        let mut jobs = vec![JobRecord {
            job_id: spec.job_id(),
            project_key: spec.project_key.clone(),
            dataset_version: spec.dataset_version.clone(),
            dataset_manifest_hash: spec.dataset_manifest_hash.clone(),
            base_model_id: spec.base_model_id.clone(),
            base_model_revision: spec.base_model_revision.clone(),
            method: spec.method,
            hyperparameters: spec.hyperparameters.clone(),
            seed: spec.seed,
            state: JobState::Running,
            attempt: 1,
            pid: Some(4242),
            created_at_ms: 1,
            updated_at_ms: 1,
            started_at_ms: Some(1),
            finished_at_ms: None,
            last_checkpoint: None,
            last_checkpoint_step: None,
            progress_step: None,
            progress_total: None,
            metrics: Default::default(),
            failure_reason: None,
            error: None,
            adapter_id: None,
            cpu_seconds: 0.0,
            wall_seconds: 0.0,
        }];
        let event = |kind: JobEventKind, detail: Value| JobEvent {
            seq: 1,
            job_id: jobs_id(),
            attempt: 1,
            kind,
            from_state: None,
            to_state: None,
            detail,
            at_ms: 1,
        };
        let mut events = vec![
            event(JobEventKind::Pid, json!({"pid": 4242})),
            event(JobEventKind::Recovered, json!({"pid": 4242})),
            event(JobEventKind::Metric, json!({"name": "loss"})),
        ];
        hide_pids(&mut jobs, &mut events);
        assert_eq!(jobs[0].pid, None);
        assert_eq!(events.len(), 2);
        assert!(!serde_json::to_string(&events)
            .expect("json")
            .contains("4242"));
    }

    fn jobs_id() -> String {
        format!("job_{}", "0".repeat(32))
    }

    #[test]
    fn a_reader_without_memory_access_is_unauthorised() {
        let caller = ServiceCaller {
            may_read: false,
            principal: None,
        };
        assert_eq!(
            require_read(&caller).expect_err("no").code(),
            "unauthorised"
        );
    }

    /// P14-R05 (plan decision 10, OD-37 answer 7).
    #[test]
    fn replica_role_refuses_training_and_unknown_role_fails_closed() {
        for role in ["primary", "Primary", " primary ", "standalone"] {
            refuse_on_replica(Some(role)).expect(role);
        }
        for role in ["replica", "REPLICA", " replica\n"] {
            let error = refuse_on_replica(Some(role)).expect_err(role);
            assert_eq!(error.code(), "prohibited");
            assert_eq!(error.message(), REPLICA_REFUSAL_TEXT);
        }
        for role in [None, Some(""), Some("secondary"), Some("replica-ish")] {
            let error = refuse_on_replica(role).expect_err("unknown");
            assert_eq!(error.code(), "prohibited", "{role:?}");
            assert_eq!(error.message(), ROLE_UNKNOWN_TEXT, "{role:?}");
        }
        // From a read of the machine store.
        let read = |result: std::result::Result<Option<String>, String>| {
            refuse_on_replica(role_for_refusal(result).as_deref())
        };
        assert!(read(Ok(None)).is_ok(), "no replication set up");
        assert!(read(Ok(Some("primary".into()))).is_ok());
        assert!(read(Ok(Some("replica".into()))).is_err());
        assert!(read(Err("database is locked".into())).is_err());
    }

    #[test]
    fn revoked_datasets_are_found_on_disk_and_their_adapters_marked() {
        use ax_knowledge::dataset::manifest::{ITEMS_FILE, MANIFEST_FILE};
        let home = tempfile::tempdir().expect("home");
        let locations = locations(home.path(), None);
        let key = ProjectKey::new("proj-r05", KeySource::OfflineIdentity, None).expect("key");
        assert!(revoked_dataset_versions_in(&locations, &key)
            .expect("none yet")
            .is_empty());
        let datasets = project_dir(&locations, &key)
            .expect("dir")
            .join(DATASETS_DIR);
        let train = ax_knowledge::Partition::Train.as_str();
        for (c, items) in [('a', false), ('b', true)] {
            let dir = datasets.join(version(c));
            std::fs::create_dir_all(dir.join(train)).expect("dirs");
            std::fs::write(dir.join(MANIFEST_FILE), b"{}").expect("manifest");
            if items {
                std::fs::write(dir.join(train).join(ITEMS_FILE), b"").expect("items");
            }
        }
        std::fs::create_dir_all(datasets.join("not-a-dataset")).expect("other");
        let revoked = revoked_dataset_versions_in(&locations, &key).expect("revoked");
        assert_eq!(revoked, BTreeSet::from([version('a')]));
        // No jobs yet: nothing to mark.
        let report = revoke_adapters_in(&locations, &key, &revoked, false).expect("sweep");
        assert!(report.revoked.is_empty() && !report.dry_run);
        // Without a home there is nowhere to look.
        let homeless = Locations {
            machine_config: None,
            learned_memory_root: None,
        };
        assert!(revoke_adapters_in(&homeless, &key, &revoked, true).is_err());
    }
}

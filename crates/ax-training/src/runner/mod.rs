//! The job runner (P08.D/E/F, plan decisions 5 and 6).
//!
//! [`run_job`] drives one training job from request to a draft adapter:
//!
//! 1. **Gate and inputs.** The training gate must be on; the base model is
//!    selected from the machine's list and validated (local path, exact
//!    revision, known licence; nothing is downloaded); the hardware must
//!    support the method (`unsupported_hardware` otherwise, unless
//!    [`RunOptions::allow_unsupported_hardware`], a test and operator
//!    override that is off by default).
//! 2. **Locks and recovery.** The project's run lock and the machine-wide
//!    training lock (`maxParallelJobs = 1` per machine) are taken for the
//!    whole run (`busy` when another runner holds either), and jobs left
//!    active by a dead runner are recovered first ([`recover`]), which also
//!    deletes the files of finished jobs whose dataset is now revoked. The
//!    run is registered with [`supervisor`] for its whole life, so a
//!    process that exits stops and records it first.
//! 3. **Dataset.** Full P07 `dataset_validate` ([`dataset::DatasetSource`]):
//!    a revoked dataset is refused (`dataset_revoked`, and the files of
//!    earlier attempts on it are deleted), an invalid one too
//!    (`dataset_invalid`). The trainer gets the train and validation item
//!    files only ([`dataset::check_inputs`]), staged into the job's
//!    `inputs/` directory (read-only copies: [`dataset::stage_inputs`])
//!    so it is never pointed at the dataset directory; the runner never
//!    reads item text.
//! 4. **Job.** Created as `queued` (or a failed or cancelled job with the
//!    same id queued again as a new attempt; a `queued` job left by a
//!    runner that died before starting it is adopted), then `running`.
//!    A new attempt resumes from the last checkpoint the trainer reported
//!    (`resume_from`) when it is still on disk.
//! 5. **Trainer.** Spawned without a shell, in a clean environment, in its
//!    own process group at low priority ([`spawn`]). The request goes on
//!    stdin as one line; stdin stays open for control lines. Events are
//!    read line by line under [`crate::protocol::MAX_EVENT_LINE_BYTES`]
//!    and ordered by [`events::Sequencer`]: the first event is `hello` with
//!    this protocol version, `done` needs an `artifact`. Progress,
//!    checkpoints (contained in the checkpoint directory) and metrics go
//!    to the store. Metric names are closed (`[a-z0-9_.]`, at most 64
//!    distinct), and a trainer error code is stored only when it is in the
//!    protocol's closed set (else `trainer_error`).
//! 6. **Limits** ([`limits`]): wall time, job directory size (without the
//!    staged inputs) and (Linux) the PSS of the process group are polled
//!    every [`RunOptions::poll_interval`]; a breach kills the group and
//!    fails the job (`wall_time`, `output_quota`, `memory_limit`). CPU and
//!    wall seconds are added to the job's local cost on every ending,
//!    with a last sample when supervision ends.
//! 7. **Cancel** ([`cancel`]): the token, or `cancelling` in the store
//!    (set by [`cancel_job`] from another process), sends the cancel line,
//!    waits `cancelGraceSeconds`, kills the group; the job ends
//!    `cancelled`. A cancel wins over a later limit breach or `done`.
//! 8. **Done.** The dataset is validated again (revoked: `dataset_revoked`,
//!    and every partial artifact, checkpoint and log of the job is
//!    deleted), its manifest hash must be unchanged, the artifact format
//!    must be one of [`crate::package::ADAPTER_FORMATS`] and the artifact
//!    contained in the output directory, and the draft adapter is packaged
//!    ([`crate::package::package_adapter`]). The job ends `succeeded` with
//!    the adapter id.
//!
//! On any failure or cancel the output, temporary and staged-input
//! directories are deleted; checkpoints stay for a resume, except when the
//! dataset is revoked: then the checkpoints and the trainer log go too,
//! whatever the ending (the dataset is checked again on every ending). On
//! success the temporary and staged-input directories and the checkpoints
//! are deleted; the adapter and its `adapter.json` stay in
//! `jobs/<id>/output/`.
//!
//! Layout of a job: `jobs/<id>/{checkpoints,inputs,output,tmp}/` and
//! `jobs/<id>/trainer.log` (the trainer's stderr, capped, local only).
//!
//! **No network.** The runner opens no connection and downloads nothing;
//! the trainer's environment carries no proxy or credential variables.
//! External training is always refused.
//!
//! **Errors.** A refusal before the job exists (gate, model, hardware,
//! dataset, lock) is an `Err`. Once the job exists, every failure is a
//! recorded `failed` job with a [`FailureReason`] and a path-free error
//! text, returned in `Ok(JobOutcome)`. An `Err` after that point means the
//! job store itself failed; the trainer's group is killed (a guard) and the
//! next run or [`recover`] closes the job.

pub mod cancel;
pub mod dataset;
pub mod events;
pub mod limits;
pub mod process;
pub mod recover;
pub mod spawn;
pub mod supervisor;

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::io::AsyncWriteExt;
use tokio::process::{Child, ChildStdin};
use tokio::sync::mpsc;
use tokio::time::MissedTickBehavior;

use crate::config::{TrainerCommand, TrainingConfig, TrainingGate, TrainingLimits};
use crate::error::{Result, TrainingError};
use crate::hardware::{self, HardwareReport, MethodSupport};
use crate::jobs::model::{FailureReason, JobRecord, JobSpec, JobState};
use crate::jobs::store::{make_private_dir, JobStore, TransitionDetail};
use crate::models::{self, BaseModelDescriptor};
use crate::package::{package_adapter, AdapterInput, AdapterManifest};
use crate::protocol::{
    is_contained_relative, parse_event, ArtifactEvent, ControlMessage, DatasetInputs, Done,
    ErrorEvent, Hello, Hyperparameters, RequestLimits, TrainRequest, TrainingMethod,
    MAX_EVENT_LINE_BYTES, PROTOCOL_VERSION,
};

pub use cancel::{cancel_job, CancelOutcome, CancelToken};
pub use dataset::{DatasetSource, DatasetVerdict, P07Datasets};
pub use limits::{check_limits, LimitBreach, Measurements};
pub use recover::{recover, RecoveryReport};
pub use supervisor::{active_supervised, shutdown_supervised, Supervision, SHUTDOWN_GRACE};

use events::{resolve_contained, Sequencer, Step};
use spawn::LineRead;

/// The prefix of the error of a refusal on unsupported hardware.
pub const UNSUPPORTED_HARDWARE: &str = "unsupported_hardware";
/// Default interval between limit and cancel polls.
pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_secs(2);
/// Shortest poll interval (tests).
pub const MIN_POLL_INTERVAL: Duration = Duration::from_millis(20);
/// Longest poll interval.
pub const MAX_POLL_INTERVAL: Duration = Duration::from_secs(60);
/// Default cap of the trainer log (stderr).
pub const DEFAULT_STDERR_CAP_BYTES: u64 = 1024 * 1024;
/// How long stdout may stay open after the trainer exited (a grandchild
/// holding the pipe).
pub const EXIT_DRAIN: Duration = Duration::from_secs(5);
/// Longest wait for a write to the trainer's stdin.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
/// Temporary directory of a job (`TMPDIR` of the trainer).
pub const TMP_DIR: &str = "tmp";
/// The trainer's stderr, capped, inside the job directory.
pub const TRAINER_LOG: &str = "trainer.log";
/// The staged train and validation item files of a job.
pub const INPUTS_DIR: &str = "inputs";

/// What to train.
#[derive(Debug, Clone, PartialEq)]
pub struct RunRequest {
    pub dataset_version: String,
    /// An id from `learnedMemory.training.baseModels`.
    pub base_model_id: String,
    pub method: TrainingMethod,
    pub hyperparameters: Hyperparameters,
    pub seed: u64,
}

/// How to run.
#[derive(Debug, Clone, PartialEq)]
pub struct RunOptions {
    /// **Test and operator override; default false.** Run even when the
    /// hardware report says the method is unsupported (the stub-trainer
    /// tests run in a container without an accelerator). The outcome
    /// records that the override was used.
    pub allow_unsupported_hardware: bool,
    /// A hardware report to use instead of discovering one (tests).
    pub hardware: Option<HardwareReport>,
    /// Interval of the limit, cancel and store polls; clamped to
    /// [`MIN_POLL_INTERVAL`]..=[`MAX_POLL_INTERVAL`].
    pub poll_interval: Duration,
    /// Extra trainer variables, `AX_TRAINER_*` names only and never a
    /// proxy or credential name (tests: a stub mode).
    pub extra_env: Vec<(String, String)>,
    /// Most bytes of stderr kept in `trainer.log`.
    pub stderr_cap_bytes: u64,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            allow_unsupported_hardware: false,
            hardware: None,
            poll_interval: DEFAULT_POLL_INTERVAL,
            extra_env: Vec::new(),
            stderr_cap_bytes: DEFAULT_STDERR_CAP_BYTES,
        }
    }
}

impl RunOptions {
    /// The poll interval, clamped.
    pub fn poll_interval(&self) -> Duration {
        self.poll_interval
            .clamp(MIN_POLL_INTERVAL, MAX_POLL_INTERVAL)
    }
}

/// What the runner reports while it works. Ids and numbers only.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RunUpdate {
    Queued {
        job_id: String,
        attempt: u32,
    },
    Started {
        job_id: String,
        attempt: u32,
        resume_from: Option<String>,
    },
    Hello {
        runtime: String,
        runtime_version: String,
    },
    Progress {
        step: u64,
        total: Option<u64>,
    },
    Checkpoint {
        step: u64,
    },
    Metric {
        name: String,
        value: f64,
    },
    Cancelling,
    Finished {
        state: JobState,
        failure_reason: Option<FailureReason>,
    },
}

/// A callback for [`RunUpdate`]s.
pub type RunObserver = Arc<dyn Fn(&RunUpdate) + Send + Sync>;

/// Cancellation and progress hooks of a run.
#[derive(Clone, Default)]
pub struct RunHooks {
    pub cancel: CancelToken,
    pub observer: Option<RunObserver>,
}

impl fmt::Debug for RunHooks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RunHooks")
            .field("cancelled", &self.cancel.is_cancelled())
            .field("observer", &self.observer.is_some())
            .finish()
    }
}

impl RunHooks {
    fn observe(&self, update: RunUpdate) {
        if let Some(observer) = &self.observer {
            observer(&update);
        }
    }
}

/// How a run ended. No local paths except inside the adapter manifest,
/// which names its artifact relative to its own directory.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JobOutcome {
    /// The job in its final state (with costs).
    pub record: JobRecord,
    /// The draft adapter, when the job succeeded.
    pub adapter: Option<AdapterManifest>,
    pub hardware: HardwareReport,
    pub support: MethodSupport,
    /// The hardware was unsupported and the override was used.
    pub hardware_overridden: bool,
    /// The checkpoint this attempt resumed from.
    pub resumed_from: Option<String>,
    /// The trainer's `error` event. Local diagnostics only: its message is
    /// the trainer's text and is never stored or logged.
    #[serde(skip)]
    pub trainer_error: Option<ErrorEvent>,
    /// Jobs recovered before this run.
    pub recovered: Vec<String>,
    pub warnings: Vec<String>,
}

/// The directories of one job.
#[derive(Debug, Clone)]
struct JobDirs {
    job: PathBuf,
    checkpoints: PathBuf,
    output: PathBuf,
    tmp: PathBuf,
    inputs: PathBuf,
    log: PathBuf,
}

fn remove_if_exists(path: &Path) -> std::io::Result<()> {
    let result = match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
    };
    match result {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

impl JobDirs {
    /// Create the directories (0700); empty the output, temporary and
    /// staged-input directories of an earlier attempt; keep the
    /// checkpoints.
    fn prepare(store: &JobStore, job_id: &str) -> Result<Self> {
        let job = store.job_dir(job_id)?;
        let dirs = Self {
            checkpoints: store.checkpoint_dir(job_id)?,
            output: store.output_dir(job_id)?,
            tmp: job.join(TMP_DIR),
            inputs: job.join(INPUTS_DIR),
            log: job.join(TRAINER_LOG),
            job,
        };
        make_private_dir(&dirs.job)?;
        make_private_dir(&dirs.checkpoints)?;
        remove_if_exists(&dirs.output)?;
        remove_if_exists(&dirs.tmp)?;
        remove_if_exists(&dirs.inputs)?;
        make_private_dir(&dirs.output)?;
        make_private_dir(&dirs.tmp)?;
        Ok(dirs)
    }

    /// Delete what the final state does not keep. `revoked`: the job's
    /// dataset is revoked, so the checkpoints and the trainer log go too.
    /// Best effort; returns warnings.
    fn clean_up(&self, state: JobState, revoked: bool) -> Vec<String> {
        let mut remove: Vec<(&Path, &str)> = vec![
            (&self.tmp, "temporary directory"),
            (&self.inputs, "staged inputs"),
        ];
        match state {
            JobState::Succeeded => remove.push((&self.checkpoints, "checkpoints")),
            _ => {
                remove.push((&self.output, "partial output"));
                if revoked {
                    remove.push((&self.checkpoints, "checkpoints"));
                }
            }
        }
        if revoked {
            remove.push((&self.log, "trainer log"));
        }
        remove
            .into_iter()
            .filter_map(|(path, what)| {
                remove_if_exists(path)
                    .err()
                    .map(|error| format!("could not delete the job's {what}: {}", error.kind()))
            })
            .collect()
    }
}

/// How a job is closed.
#[derive(Debug, Clone, PartialEq)]
enum Final {
    Succeeded(Box<AdapterManifest>),
    Cancelled(String),
    Failed(FailureReason, String),
}

/// Close the job, retrying when the row changed under us. A success that
/// meets a `cancelling` job becomes `cancelled` (cancel wins). A job that
/// is already terminal (closed by `cancel_job` or recovery) stays as it
/// is.
async fn finish(store: &JobStore, job_id: &str, close: &Final) -> Result<JobRecord> {
    for _ in 0..3 {
        let current = store.require(job_id).await?;
        if current.state.is_terminal() {
            return Ok(current);
        }
        let (to, detail) = match close {
            Final::Succeeded(_) if current.state == JobState::Cancelling => (
                JobState::Cancelled,
                TransitionDetail {
                    error: Some("cancelled after the trainer finished".into()),
                    ..TransitionDetail::default()
                },
            ),
            Final::Succeeded(manifest) => (
                JobState::Succeeded,
                TransitionDetail {
                    adapter_id: Some(manifest.adapter_id.clone()),
                    ..TransitionDetail::default()
                },
            ),
            Final::Cancelled(text) => (
                JobState::Cancelled,
                TransitionDetail {
                    error: Some(text.clone()),
                    ..TransitionDetail::default()
                },
            ),
            Final::Failed(reason, text) => (
                JobState::Failed,
                TransitionDetail {
                    failure_reason: Some(*reason),
                    error: Some(text.clone()),
                    adapter_id: None,
                },
            ),
        };
        match store.transition(job_id, to, detail).await {
            Ok(record) => return Ok(record),
            Err(TrainingError::Busy(_)) => continue,
            Err(error) => return Err(error),
        }
    }
    Err(TrainingError::Busy(format!(
        "job {job_id} kept changing while it was being closed"
    )))
}

async fn check_hardware(
    config: &TrainingConfig,
    method: TrainingMethod,
    options: &RunOptions,
) -> Result<(HardwareReport, MethodSupport, bool)> {
    let report = match &options.hardware {
        Some(report) => report.clone(),
        None => tokio::task::spawn_blocking(hardware::discover_cached)
            .await
            .map_err(|_| TrainingError::Io("hardware discovery failed".into()))?,
    };
    let support = hardware::support_for(&report, config, method);
    if support.state.is_supported() {
        return Ok((report, support, false));
    }
    if options.allow_unsupported_hardware {
        return Ok((report, support, true));
    }
    Err(TrainingError::Prohibited(format!(
        "{UNSUPPORTED_HARDWARE}: {}",
        support.state.reason()
    )))
}

/// The job of `spec`: a queued job with its id is adopted (a runner died
/// before starting it; the run lock is ours, so nobody else will), else
/// [`JobStore::create`] (new, or a failed or cancelled job queued again).
async fn create_or_adopt(store: &JobStore, spec: &JobSpec) -> Result<JobRecord> {
    if let Some(existing) = store.get(&spec.job_id()).await? {
        if existing.state == JobState::Queued {
            if existing.dataset_manifest_hash != spec.dataset_manifest_hash
                || existing.base_model_id != spec.base_model_id
            {
                return Err(TrainingError::Invalid(format!(
                    "job {} exists with another dataset manifest or base model id",
                    existing.job_id
                )));
            }
            return Ok(existing);
        }
    }
    store.create(spec).await
}

/// Run one training job; see the module documentation. `datasets`
/// validates the dataset ([`P07Datasets`] in production).
pub async fn run_job(
    store: &JobStore,
    gate: &TrainingGate,
    datasets: &dyn DatasetSource,
    request: &RunRequest,
    options: &RunOptions,
    hooks: &RunHooks,
) -> Result<JobOutcome> {
    gate.require()?;
    if gate.config.allow_external_training {
        return Err(TrainingError::Prohibited(
            "external training is not permitted in this release".into(),
        ));
    }
    let trainer = gate
        .config
        .trainer
        .clone()
        .ok_or_else(|| TrainingError::Prohibited("no trainer is configured".into()))?;
    if trainer.command.is_empty() {
        return Err(TrainingError::Invalid(
            "the trainer command is empty".into(),
        ));
    }
    let model = models::select(&gate.config.base_models, &request.base_model_id)?.clone();
    let (hardware, support, hardware_overridden) =
        check_hardware(&gate.config, request.method, options).await?;

    let lock = store.lock_run().await?;
    let machine_lock = store.lock_machine().await?;
    let supervision = supervisor::Supervision::register(&hooks.cancel);
    let recovery = recover::recover_locked(store).await?;
    let mut warnings = Vec::new();
    if !recovery.still_alive.is_empty() {
        return Err(TrainingError::Busy(
            "a trainer of an earlier run is still alive after it was killed; try again later"
                .into(),
        ));
    }
    if !recovery.recovered.is_empty() {
        warnings.push(format!(
            "closed {} job(s) left active by a runner that is gone",
            recovery.recovered.len()
        ));
    }
    if !recovery.revoked_files_deleted.is_empty() {
        warnings.push(format!(
            "deleted the files of {} finished job(s) whose dataset is revoked",
            recovery.revoked_files_deleted.len()
        ));
    }

    let datasets_dir = datasets.datasets_dir();
    let verdict = datasets.validate(&request.dataset_version).await?;
    if verdict.revoked {
        // Earlier attempts on this dataset keep nothing derived from it.
        recover::sweep_dataset(store, &request.dataset_version).await?;
    }
    verdict.require_trainable(&request.dataset_version)?;
    dataset::check_project(
        &datasets_dir,
        &request.dataset_version,
        &store.project().key,
    )?;
    let inputs = DatasetInputs::from_dataset(&datasets_dir, &request.dataset_version)?;
    dataset::check_inputs(&datasets_dir, &inputs)?;

    let spec = JobSpec {
        project_key: store.project().key.clone(),
        dataset_version: request.dataset_version.clone(),
        dataset_manifest_hash: inputs.manifest_hash.clone(),
        base_model_id: model.id.clone(),
        base_model_revision: model.revision.clone(),
        method: request.method,
        hyperparameters: request.hyperparameters.clone(),
        seed: request.seed,
    };
    let job_id = spec.job_id();
    // Check the extra variables before the job exists.
    spawn::trainer_env(Vec::new(), Path::new("/"), &job_id, &options.extra_env)?;
    let record = create_or_adopt(store, &spec).await?;
    supervision.set_job(store, &record.job_id);
    hooks.observe(RunUpdate::Queued {
        job_id: record.job_id.clone(),
        attempt: record.attempt,
    });
    let dirs = JobDirs::prepare(store, &job_id)?;

    let run = Run {
        store,
        datasets,
        request,
        options,
        hooks,
        trainer,
        limits: gate.config.limits,
        model,
        inputs,
        datasets_dir,
        dirs,
        job_id,
        hardware,
        support,
        hardware_overridden,
        recovered: recovery.recovered,
        supervision: &supervision,
    };
    let result = run.drive(record).await;
    drop(run);
    drop(supervision);
    drop(machine_lock);
    drop(lock);
    let mut outcome = result?;
    warnings.append(&mut outcome.warnings);
    outcome.warnings = warnings;
    Ok(outcome)
}

/// How supervision ended.
#[derive(Debug, Clone, PartialEq)]
enum Ending {
    Done,
    Cancelled,
    Failed(FailureReason, String),
}

/// What supervision saw.
#[derive(Debug)]
struct Supervised {
    ending: Ending,
    hello: Option<Hello>,
    artifact: Option<ArtifactEvent>,
    done: Option<Done>,
    trainer_error: Option<ErrorEvent>,
    cpu_seconds: f64,
    wall_seconds: f64,
    /// The job store failed during supervision (the run ends with it,
    /// after the cost is recorded).
    store_error: Option<TrainingError>,
}

/// The state of the supervision loop. The decisions on it are pure.
#[derive(Debug)]
struct Watch {
    started: Instant,
    sequencer: Sequencer,
    trainer_error: Option<ErrorEvent>,
    /// A failure that ends the run (protocol, trainer error, limit).
    failure: Option<(FailureReason, String)>,
    /// End of the cancel grace period, once a cancel was requested.
    cancel_until: Option<Instant>,
    /// How long the trainer may take to exit after `done`.
    done_until: Option<Instant>,
    exited_at: Option<Instant>,
    exit: Option<ExitStatus>,
    stdout_open: bool,
    cpu_ticks: u64,
}

impl Watch {
    fn new(method: TrainingMethod) -> Self {
        Self {
            started: Instant::now(),
            sequencer: Sequencer::new(method),
            trainer_error: None,
            failure: None,
            cancel_until: None,
            done_until: None,
            exited_at: None,
            exit: None,
            stdout_open: true,
            cpu_ticks: 0,
        }
    }

    /// Whether supervision is over at `now`: a failure, the cancel grace
    /// period passed, the trainer exited and its output is drained (or the
    /// drain took longer than [`EXIT_DRAIN`]), or it did not exit within
    /// the grace period after `done`.
    fn finished(&self, now: Instant) -> bool {
        self.failure.is_some()
            || self.cancel_until.is_some_and(|until| now >= until)
            || (self.exit.is_some() && !self.stdout_open)
            || self
                .exited_at
                .is_some_and(|at| now.duration_since(at) >= EXIT_DRAIN)
            || (self.exit.is_none() && self.done_until.is_some_and(|until| now >= until))
    }

    /// How the run ended. A cancel wins over everything; then a failure;
    /// then `done` (unless the trainer exited non-zero on its own after
    /// it); else the trainer stopped early.
    fn ending(&self) -> Ending {
        if self.cancel_until.is_some() {
            return Ending::Cancelled;
        }
        if let Some((reason, text)) = &self.failure {
            return Ending::Failed(*reason, text.clone());
        }
        if self.sequencer.done().is_some() {
            return match self.exit {
                Some(status) if !status.success() => Ending::Failed(
                    FailureReason::TrainerError,
                    format!(
                        "the trainer reported done, then ended with {}",
                        describe_exit(self.exit)
                    ),
                ),
                // Exited cleanly, or did not exit within the grace period
                // after done (it is killed; the artifact was complete).
                _ => Ending::Done,
            };
        }
        Ending::Failed(
            FailureReason::TrainerError,
            format!(
                "the trainer stopped before done ({})",
                describe_exit(self.exit)
            ),
        )
    }
}

fn describe_exit(status: Option<ExitStatus>) -> String {
    match status {
        None => "the trainer did not exit".into(),
        Some(status) => match status.code() {
            Some(code) => format!("exit code {code}"),
            None => "ended by a signal".into(),
        },
    }
}

/// One run of a prepared job.
struct Run<'a> {
    store: &'a JobStore,
    datasets: &'a dyn DatasetSource,
    request: &'a RunRequest,
    options: &'a RunOptions,
    hooks: &'a RunHooks,
    trainer: TrainerCommand,
    limits: TrainingLimits,
    model: BaseModelDescriptor,
    inputs: DatasetInputs,
    datasets_dir: PathBuf,
    dirs: JobDirs,
    job_id: String,
    hardware: HardwareReport,
    support: MethodSupport,
    hardware_overridden: bool,
    recovered: Vec<String>,
    supervision: &'a supervisor::Supervision,
}

impl Run<'_> {
    fn outcome(&self, record: JobRecord) -> JobOutcome {
        JobOutcome {
            record,
            adapter: None,
            hardware: self.hardware.clone(),
            support: self.support.clone(),
            hardware_overridden: self.hardware_overridden,
            resumed_from: None,
            trainer_error: None,
            recovered: self.recovered.clone(),
            warnings: Vec::new(),
        }
    }

    /// Whether the job's dataset is revoked now: the revocation left on
    /// disk, or the dataset's state row. Not a full P07 validation, which
    /// would read every item and evidence record on each ending
    /// (P08-C01-N07).
    async fn dataset_revoked_now(&self) -> bool {
        let version = &self.request.dataset_version;
        recover::dataset_revoked_on_disk(&self.datasets_dir, version)
            || matches!(self.datasets.is_revoked(version).await, Ok(true))
    }

    /// Close the job, clean up, report. On every ending other than
    /// success the dataset is checked again: when it is revoked, the
    /// checkpoints and the trainer log are deleted too (P08-R06-F03).
    async fn close(&self, close: Final, mut outcome: JobOutcome) -> Result<JobOutcome> {
        let record = finish(self.store, &self.job_id, &close).await?;
        let revoked_reason = record.failure_reason == Some(FailureReason::DatasetRevoked);
        let revoked = revoked_reason
            || (record.state != JobState::Succeeded && self.dataset_revoked_now().await);
        let mut warnings = self.dirs.clean_up(record.state, revoked);
        if revoked && !revoked_reason {
            warnings.push(
                "the job's dataset is revoked: its checkpoints and trainer log were deleted".into(),
            );
        }
        if record.state == JobState::Succeeded {
            if let Final::Succeeded(manifest) = close {
                outcome.adapter = Some(*manifest);
            }
        }
        self.hooks.observe(RunUpdate::Finished {
            state: record.state,
            failure_reason: record.failure_reason,
        });
        outcome.record = record;
        outcome.warnings.append(&mut warnings);
        Ok(outcome)
    }

    /// The checkpoint to resume from: the last one reported, when it is
    /// still inside the checkpoint directory.
    fn resume_from(&self, record: &JobRecord, warnings: &mut Vec<String>) -> Option<String> {
        let last = record.last_checkpoint.as_ref()?;
        if is_contained_relative(last) && resolve_contained(&self.dirs.checkpoints, last).is_ok() {
            Some(last.clone())
        } else {
            warnings.push("the last checkpoint is gone; this attempt starts fresh".into());
            None
        }
    }

    fn train_request(
        &self,
        record: &JobRecord,
        resume_from: Option<String>,
        dataset: &DatasetInputs,
    ) -> TrainRequest {
        TrainRequest {
            protocol_version: PROTOCOL_VERSION,
            job_id: self.job_id.clone(),
            attempt: record.attempt,
            method: self.request.method,
            base_model: self.model.clone(),
            dataset: dataset.clone(),
            hyperparameters: self.request.hyperparameters.clone(),
            seed: self.request.seed.to_string(),
            output_dir: self.dirs.output.clone(),
            checkpoint_dir: self.dirs.checkpoints.clone(),
            resume_from,
            limits: RequestLimits {
                max_memory_mb: self.limits.max_memory_mb,
                max_wall_seconds: self.limits.max_wall_seconds,
                max_output_bytes: self.limits.max_output_bytes,
            },
        }
    }

    async fn drive(&self, record: JobRecord) -> Result<JobOutcome> {
        let mut outcome = self.outcome(record.clone());
        let resume_from = self.resume_from(&record, &mut outcome.warnings);
        outcome.resumed_from = resume_from.clone();

        if self.hooks.cancel.is_cancelled() {
            return self
                .close(Final::Cancelled(cancel::CANCELLED_TEXT.into()), outcome)
                .await;
        }
        // The copies are blocking file I/O: off the async worker
        // (P08-C01-N07).
        let staging = {
            let inputs = self.inputs.clone();
            let staging_dir = self.dirs.inputs.clone();
            tokio::task::spawn_blocking(move || dataset::stage_inputs(&inputs, &staging_dir))
                .await
                .unwrap_or_else(|error| Err(TrainingError::Io(format!("staging stopped: {error}"))))
        };
        let (staged, staged_bytes) = match staging {
            Ok(staged) => staged,
            Err(error) => {
                let text = format!(
                    "the dataset items could not be staged for the trainer: {}",
                    error.code()
                );
                return self
                    .close(Final::Failed(FailureReason::DatasetInvalid, text), outcome)
                    .await;
            }
        };
        let line = match self
            .train_request(&record, resume_from.clone(), &staged)
            .to_line()
        {
            Ok(line) => line,
            Err(error) => {
                let text = format!("the trainer request is invalid: {}", error.message());
                return self
                    .close(Final::Failed(FailureReason::SpawnFailed, text), outcome)
                    .await;
            }
        };
        let env = spawn::trainer_env(
            std::env::vars_os(),
            &self.dirs.tmp,
            &self.job_id,
            &self.options.extra_env,
        )?;
        let working_dir = self
            .trainer
            .working_dir
            .clone()
            .unwrap_or_else(|| self.dirs.job.clone());

        if let Err(error) = self
            .store
            .transition(&self.job_id, JobState::Running, TransitionDetail::default())
            .await
        {
            // Cancelled by `cancel_job` while queued: report that.
            if let Some(current) = self.store.get(&self.job_id).await? {
                if current.state.is_terminal() {
                    outcome.record = current;
                    return Ok(outcome);
                }
            }
            return Err(error);
        }
        self.hooks.observe(RunUpdate::Started {
            job_id: self.job_id.clone(),
            attempt: record.attempt,
            resume_from,
        });

        let children_before = limits::children_cpu_seconds();
        let mut child = match spawn::build_command(&self.trainer, &working_dir, &env)
            .and_then(|mut command| command.spawn().map_err(TrainingError::from))
        {
            Ok(child) => child,
            Err(error) => {
                let text = format!("could not start the trainer: {}", error.message());
                return self
                    .close(Final::Failed(FailureReason::SpawnFailed, text), outcome)
                    .await;
            }
        };
        let pid = child.id();
        let mut guard = process::GroupGuard::new(if cfg!(unix) { pid } else { None });
        self.supervision
            .set_pgid(if cfg!(unix) { pid } else { None });
        if pid.is_some() {
            self.store.set_pid(&self.job_id, pid).await?;
        }
        let stderr_task = child.stderr.take().map(|stderr| {
            tokio::spawn(spawn::drain_stderr(
                stderr,
                Some(self.dirs.log.clone()),
                self.options.stderr_cap_bytes,
            ))
        });
        let mut stdin = child.stdin.take();
        if let Some(pipe) = stdin.as_mut() {
            // A trainer that exits at once closes the pipe, and one that
            // never reads may not take a long line: neither blocks the run
            // (its exit or silence is handled by supervision).
            let _ = tokio::time::timeout(WRITE_TIMEOUT, async {
                if pipe.write_all(line.as_bytes()).await.is_ok() {
                    let _ = pipe.flush().await;
                }
            })
            .await;
        }

        let mut supervised = self
            .supervise(&mut child, &mut stdin, pid, staged_bytes)
            .await;
        // Whatever happened, the tree is gone before we go on.
        guard.kill();
        let _ = child.start_kill();
        let _ = child.wait().await;
        guard.kill();
        guard.disarm();
        // The leader is reaped: its pid (the group id) may be reused by an
        // unrelated process, so a shutdown during packaging must not
        // signal it (P08-C01-N03). Leftovers that carry the job's marker
        // are still found on Linux.
        self.supervision.set_pgid(None);
        drop(stdin);
        if let Some(task) = stderr_task {
            let abort = task.abort_handle();
            if tokio::time::timeout(Duration::from_secs(2), task)
                .await
                .is_err()
            {
                abort.abort();
            }
        }
        // The reaped trainer's own CPU time (its last seconds are not in
        // any group sample once it was waited for).
        if let (Some(before), Some(after)) = (children_before, limits::children_cpu_seconds()) {
            let reaped = after - before;
            if reaped.is_finite() && reaped > supervised.cpu_seconds {
                supervised.cpu_seconds = reaped;
            }
        }
        // The cost is recorded on every ending, also when the store failed
        // during supervision.
        let recorded = self
            .store
            .record_cost(
                &self.job_id,
                supervised.cpu_seconds,
                supervised.wall_seconds,
            )
            .await;
        if let Some(error) = supervised.store_error.take() {
            return Err(error);
        }
        recorded?;
        outcome.trainer_error = supervised.trainer_error.clone();

        let close = match supervised.ending.clone() {
            Ending::Cancelled => Final::Cancelled(cancel::CANCELLED_TEXT.into()),
            Ending::Failed(reason, text) => Final::Failed(reason, text),
            Ending::Done => match self.package(&supervised).await? {
                Ok(manifest) => Final::Succeeded(Box::new(manifest)),
                Err((reason, text)) => Final::Failed(reason, text),
            },
        };
        self.close(close, outcome).await
    }

    /// Move the job to `cancelling` (if it is running), send the cancel
    /// line, and return the end of the grace period.
    async fn begin_cancel(&self, stdin: &mut Option<ChildStdin>) -> Result<Instant> {
        cancel::mark_cancelling(self.store, &self.job_id).await?;
        if let Some(pipe) = stdin.as_mut() {
            let line = ControlMessage::Cancel.to_line();
            let _ = tokio::time::timeout(WRITE_TIMEOUT, async {
                if pipe.write_all(line.as_bytes()).await.is_ok() {
                    let _ = pipe.flush().await;
                }
            })
            .await;
        }
        self.hooks.observe(RunUpdate::Cancelling);
        Ok(Instant::now() + Duration::from_secs(self.limits.cancel_grace_seconds))
    }

    /// Handle one stdout line. `Some` ends the run as failed.
    async fn on_line(
        &self,
        read: LineRead,
        sequencer: &mut Sequencer,
        trainer_error: &mut Option<ErrorEvent>,
    ) -> Result<Option<(FailureReason, String)>> {
        let text = match read {
            LineRead::Line(text) => text,
            LineRead::TooLong => {
                return Ok(Some((
                    FailureReason::ProtocolError,
                    format!(
                        "the trainer sent an event line longer than {MAX_EVENT_LINE_BYTES} bytes"
                    ),
                )))
            }
            LineRead::NotUtf8 => {
                return Ok(Some((
                    FailureReason::ProtocolError,
                    "the trainer sent an event line that is not UTF-8".into(),
                )))
            }
            LineRead::Failed(kind) => {
                return Ok(Some((
                    FailureReason::TrainerError,
                    format!("reading the trainer's output failed: {kind}"),
                )))
            }
        };
        // The parser's message may quote the trainer's output; it is not
        // recorded.
        let Ok(event) = parse_event(&text) else {
            return Ok(Some((
                FailureReason::ProtocolError,
                "the trainer sent a malformed or unknown event".into(),
            )));
        };
        let step = match sequencer.accept(event) {
            Ok(step) => step,
            Err(rule) => return Ok(Some((FailureReason::ProtocolError, rule))),
        };
        match step {
            Step::Hello(hello) => self.hooks.observe(RunUpdate::Hello {
                runtime: hello.runtime,
                runtime_version: hello.runtime_version,
            }),
            Step::Progress(progress) => {
                self.store
                    .record_progress(&self.job_id, progress.step, progress.total_steps)
                    .await?;
                self.hooks.observe(RunUpdate::Progress {
                    step: progress.step,
                    total: progress.total_steps,
                });
            }
            Step::Checkpoint(checkpoint) => {
                if let Err(why) = resolve_contained(&self.dirs.checkpoints, &checkpoint.path) {
                    return Ok(Some((
                        FailureReason::ProtocolError,
                        format!("the trainer reported a checkpoint whose {why}"),
                    )));
                }
                self.store
                    .record_checkpoint(&self.job_id, checkpoint.step, &checkpoint.path)
                    .await?;
                self.hooks.observe(RunUpdate::Checkpoint {
                    step: checkpoint.step,
                });
            }
            Step::Metric(metric) => {
                self.store
                    .record_metric(&self.job_id, &metric.name, metric.value, metric.step)
                    .await?;
                self.hooks.observe(RunUpdate::Metric {
                    name: metric.name,
                    value: metric.value,
                });
            }
            Step::Artifact(_) | Step::Done(_) => {}
            Step::Error(error) => {
                // Only a code of the protocol's closed set is stored; the
                // message never is (P08-R06-F07).
                let code = crate::protocol::stored_error_code(&error.code);
                let text = format!("the trainer reported error {code}");
                *trainer_error = Some(error);
                return Ok(Some((FailureReason::TrainerError, text)));
            }
        }
        Ok(None)
    }

    /// Watch the trainer until it ends, fails, breaks a limit or is
    /// cancelled. The caller kills and reaps it afterwards.
    /// A store failure is carried in [`Supervised::store_error`], so the
    /// caller still records the cost before it returns the error.
    async fn supervise(
        &self,
        child: &mut Child,
        stdin: &mut Option<ChildStdin>,
        pid: Option<u32>,
        staged_bytes: u64,
    ) -> Supervised {
        let mut watch = Watch::new(self.request.method);
        let store_error = match child.stdout.take() {
            None => Some(TrainingError::Io("the trainer has no stdout".into())),
            Some(stdout) => {
                let (tx, mut rx) = mpsc::channel::<LineRead>(64);
                let reader = tokio::spawn(spawn::read_lines(stdout, tx));
                let watched = self
                    .watch(child, stdin, pid, &mut rx, &mut watch, staged_bytes)
                    .await;
                reader.abort();
                watched.err()
            }
        };
        // A last sample of the group before it is killed (P08-R06/SV-F08).
        if let Some(pid) = pid {
            if let Ok(Some(usage)) =
                tokio::task::spawn_blocking(move || limits::group_usage(pid)).await
            {
                watch.cpu_ticks = watch.cpu_ticks.max(usage.cpu_ticks);
            }
        }
        let ticks_per_second = limits::clock_ticks_per_second() as f64;
        Supervised {
            ending: watch.ending(),
            hello: watch.sequencer.hello().cloned(),
            artifact: watch.sequencer.artifact().cloned(),
            done: watch.sequencer.done().cloned(),
            trainer_error: watch.trainer_error,
            cpu_seconds: watch.cpu_ticks as f64 / ticks_per_second,
            wall_seconds: watch.started.elapsed().as_secs_f64(),
            store_error,
        }
    }

    /// The supervision loop; its state lives in `watch`.
    async fn watch(
        &self,
        child: &mut Child,
        stdin: &mut Option<ChildStdin>,
        pid: Option<u32>,
        rx: &mut mpsc::Receiver<LineRead>,
        watch: &mut Watch,
        staged_bytes: u64,
    ) -> Result<()> {
        let mut ticker = tokio::time::interval(self.options.poll_interval());
        ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let grace = Duration::from_secs(self.limits.cancel_grace_seconds);
        while !watch.finished(Instant::now()) {
            tokio::select! {
                _ = self.hooks.cancel.cancelled(), if watch.cancel_until.is_none() => {
                    watch.cancel_until = Some(self.begin_cancel(stdin).await?);
                }
                read = rx.recv(), if watch.stdout_open => match read {
                    None => watch.stdout_open = false,
                    Some(read) => {
                        watch.failure = self
                            .on_line(read, &mut watch.sequencer, &mut watch.trainer_error)
                            .await?;
                        if watch.sequencer.done().is_some() && watch.done_until.is_none() {
                            watch.done_until = Some(Instant::now() + grace);
                        }
                    }
                },
                status = child.wait(), if watch.exit.is_none() => {
                    match status {
                        Ok(status) => watch.exit = Some(status),
                        Err(error) => {
                            watch.failure = Some((
                                FailureReason::TrainerError,
                                format!("waiting for the trainer failed: {}", error.kind()),
                            ));
                        }
                    }
                    watch.exited_at = Some(Instant::now());
                }
                _ = ticker.tick() => {
                    if watch.cancel_until.is_none() {
                        let state = self.store.get(&self.job_id).await?.map(|job| job.state);
                        if state == Some(JobState::Cancelling) {
                            watch.cancel_until = Some(self.begin_cancel(stdin).await?);
                        }
                    }
                    let job_dir = self.dirs.job.clone();
                    let sample = tokio::task::spawn_blocking(move || {
                        (limits::dir_size(&job_dir), pid.and_then(limits::group_usage))
                    })
                    .await
                    .ok();
                    // The staged inputs are the dataset's, not output.
                    let (output_bytes, usage) = match sample {
                        Some((bytes, usage)) => (Some(bytes.saturating_sub(staged_bytes)), usage),
                        None => (None, None),
                    };
                    if let Some(usage) = usage {
                        watch.cpu_ticks = watch.cpu_ticks.max(usage.cpu_ticks);
                    }
                    let measurements = Measurements {
                        elapsed: watch.started.elapsed(),
                        output_bytes,
                        rss_bytes: usage.map(|usage| usage.memory_bytes),
                    };
                    if let Some(breach) = check_limits(&self.limits, &measurements) {
                        watch.failure = Some((breach.reason(), breach.message()));
                    }
                }
            }
        }
        Ok(())
    }

    /// Revalidate the dataset and package the draft adapter. The inner
    /// `Err` is a job failure; the outer one a store failure.
    async fn package(
        &self,
        supervised: &Supervised,
    ) -> Result<std::result::Result<AdapterManifest, (FailureReason, String)>> {
        let (Some(hello), Some(artifact), Some(done)) = (
            supervised.hello.as_ref(),
            supervised.artifact.as_ref(),
            supervised.done.as_ref(),
        ) else {
            return Ok(Err((
                FailureReason::ProtocolError,
                "the trainer finished without hello, artifact and done".into(),
            )));
        };
        let version = &self.request.dataset_version;
        match self.datasets.validate(version).await {
            Err(error) => {
                return Ok(Err((
                    FailureReason::DatasetInvalid,
                    format!(
                        "the dataset could not be validated again before packaging: {}",
                        error.code()
                    ),
                )))
            }
            Ok(verdict) if verdict.revoked => {
                return Ok(Err((
                    FailureReason::DatasetRevoked,
                    format!(
                        "the dataset was revoked during training: {}; its partial artifacts were deleted",
                        verdict.summary()
                    ),
                )))
            }
            Ok(verdict) if !verdict.ok => {
                return Ok(Err((
                    FailureReason::DatasetInvalid,
                    format!(
                        "the dataset is no longer valid: {}",
                        verdict.summary()
                    ),
                )))
            }
            Ok(_) => {}
        }
        match DatasetInputs::from_dataset(&self.datasets_dir, version) {
            Ok(now) if now.manifest_hash == self.inputs.manifest_hash => {}
            _ => {
                return Ok(Err((
                    FailureReason::DatasetInvalid,
                    "the dataset manifest changed during training".into(),
                )))
            }
        }
        if !crate::package::is_allowed_adapter_format(&artifact.format) {
            // The trainer's format text is not echoed.
            return Ok(Err((
                FailureReason::PackagingFailed,
                format!(
                    "the trainer reported an artifact format that is not one of {}",
                    crate::package::ADAPTER_FORMATS.join(", ")
                ),
            )));
        }
        let artifact_path = match resolve_contained(&self.dirs.output, &artifact.path) {
            Ok(path) => path,
            Err(why) => {
                return Ok(Err((
                    FailureReason::PackagingFailed,
                    format!("the trainer reported an artifact whose {why}"),
                )))
            }
        };
        let record = self.store.require(&self.job_id).await?;
        let input = AdapterInput {
            project_key: record.project_key.clone(),
            job_id: record.job_id.clone(),
            attempt: record.attempt,
            base_model: self.model.clone(),
            method: self.request.method,
            runtime_name: hello.runtime.clone(),
            runtime_version: hello.runtime_version.clone(),
            dataset_version: record.dataset_version.clone(),
            dataset_manifest_hash: record.dataset_manifest_hash.clone(),
            hyperparameters: record.hyperparameters.clone(),
            seed: record.seed,
            metrics: record.metrics.clone(),
            artifact_path,
            artifact_format: artifact.format.clone(),
            created_at_ms: ax_knowledge::model::now_ms(),
            nondeterminism: done.nondeterminism.clone(),
        };
        let packaged = tokio::task::spawn_blocking(move || package_adapter(&input)).await;
        Ok(match packaged {
            Ok(Ok((manifest, _path))) => Ok(manifest),
            Ok(Err(error)) => Err((
                FailureReason::PackagingFailed,
                format!("the adapter could not be packaged: {}", error.message()),
            )),
            Err(_) => Err((
                FailureReason::PackagingFailed,
                "the adapter could not be packaged: the packaging task failed".into(),
            )),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_default_to_the_safe_side() {
        let options = RunOptions::default();
        assert!(!options.allow_unsupported_hardware);
        assert!(options.extra_env.is_empty());
        assert_eq!(options.poll_interval(), DEFAULT_POLL_INTERVAL);
        let fast = RunOptions {
            poll_interval: Duration::ZERO,
            ..RunOptions::default()
        };
        assert_eq!(fast.poll_interval(), MIN_POLL_INTERVAL);
    }

    #[cfg(unix)]
    #[test]
    fn the_watch_decides_when_and_how_a_run_ends() {
        use crate::protocol::{Event, PROTOCOL_VERSION};
        use std::os::unix::process::ExitStatusExt;

        let clean = ExitStatus::from_raw(0);
        let code_one = ExitStatus::from_raw(1 << 8);
        let finished_run = || {
            let mut watch = Watch::new(TrainingMethod::Lora);
            for event in [
                Event::Hello(Hello {
                    protocol_version: PROTOCOL_VERSION,
                    runtime: "stub".into(),
                    runtime_version: "1".into(),
                    methods: vec![TrainingMethod::Lora],
                    licence_note: None,
                }),
                Event::Artifact(ArtifactEvent {
                    path: "adapter".into(),
                    format: "safetensors".into(),
                }),
                Event::Done(Done::default()),
            ] {
                watch.sequencer.accept(event).expect("accepted");
            }
            watch
        };
        let now = Instant::now();

        // Nothing yet: running; had it stopped, it stopped before done.
        let watch = Watch::new(TrainingMethod::Lora);
        assert!(!watch.finished(now));
        assert!(matches!(
            watch.ending(),
            Ending::Failed(FailureReason::TrainerError, _)
        ));

        // Done, clean exit, output drained.
        let mut watch = finished_run();
        assert!(!watch.finished(now));
        watch.exit = Some(clean);
        watch.exited_at = Some(now);
        assert!(!watch.finished(now), "stdout still open");
        watch.stdout_open = false;
        assert!(watch.finished(now));
        assert_eq!(watch.ending(), Ending::Done);

        // Done, then a non-zero exit of its own.
        watch.exit = Some(code_one);
        assert!(matches!(
            watch.ending(),
            Ending::Failed(FailureReason::TrainerError, _)
        ));

        // Done but no exit within the grace period: killed, still done.
        let mut watch = finished_run();
        watch.done_until = Some(now);
        assert!(watch.finished(now));
        assert_eq!(watch.ending(), Ending::Done);

        // Exited, but a grandchild holds stdout: stop after the drain.
        let mut watch = Watch::new(TrainingMethod::Lora);
        watch.exit = Some(clean);
        watch.exited_at = Some(now);
        assert!(!watch.finished(now));
        assert!(watch.finished(now + EXIT_DRAIN));

        // A failure ends the run; a cancel wins over it.
        let mut watch = finished_run();
        watch.failure = Some((FailureReason::MemoryLimit, "m".into()));
        assert!(watch.finished(now));
        assert_eq!(
            watch.ending(),
            Ending::Failed(FailureReason::MemoryLimit, "m".into())
        );
        watch.cancel_until = Some(now + Duration::from_secs(30));
        assert_eq!(watch.ending(), Ending::Cancelled);

        // The cancel grace period ends supervision.
        let mut watch = Watch::new(TrainingMethod::Lora);
        watch.cancel_until = Some(now + Duration::from_secs(30));
        assert!(!watch.finished(now));
        assert!(watch.finished(now + Duration::from_secs(30)));
        assert_eq!(watch.ending(), Ending::Cancelled);
    }

    #[test]
    fn exits_are_described_without_paths() {
        assert_eq!(describe_exit(None), "the trainer did not exit");
    }

    #[test]
    fn clean_up_keeps_checkpoints_for_a_resume_only() {
        let dir = tempfile::tempdir().expect("tempdir");
        let job = dir.path().join("job_0123456789abcdef0123456789abcdef");
        let dirs = JobDirs {
            checkpoints: job.join("checkpoints"),
            output: job.join("output"),
            tmp: job.join(TMP_DIR),
            inputs: job.join(INPUTS_DIR),
            log: job.join(TRAINER_LOG),
            job: job.clone(),
        };
        let fill = |dirs: &JobDirs| {
            for path in [&dirs.checkpoints, &dirs.output, &dirs.tmp, &dirs.inputs] {
                std::fs::create_dir_all(path).expect("dir");
                std::fs::write(path.join("f"), b"x").expect("file");
            }
            std::fs::write(&dirs.log, b"log").expect("log");
        };

        fill(&dirs);
        assert!(dirs.clean_up(JobState::Failed, false).is_empty());
        assert!(dirs.checkpoints.exists() && dirs.log.exists());
        assert!(!dirs.output.exists() && !dirs.tmp.exists() && !dirs.inputs.exists());

        fill(&dirs);
        dirs.clean_up(JobState::Failed, true);
        assert!(!dirs.checkpoints.exists() && !dirs.output.exists() && !dirs.log.exists());

        fill(&dirs);
        dirs.clean_up(JobState::Succeeded, false);
        assert!(dirs.output.exists() && !dirs.checkpoints.exists() && !dirs.tmp.exists());
        assert!(!dirs.inputs.exists());

        fill(&dirs);
        dirs.clean_up(JobState::Cancelled, false);
        assert!(dirs.checkpoints.exists() && !dirs.output.exists());

        // A cancelled job of a revoked dataset keeps nothing derived.
        fill(&dirs);
        dirs.clean_up(JobState::Cancelled, true);
        assert!(!dirs.checkpoints.exists() && !dirs.log.exists() && !dirs.output.exists());
    }
}

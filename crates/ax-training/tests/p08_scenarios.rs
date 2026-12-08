//! P08 acceptance scenarios (AX-SPEC-INTELLIGENCE-001 P08, round P08-R05):
//! the optional training runtime end to end, with a stub trainer.
//!
//! **The stub trainer.** `tests/support/stub_trainer.rs` is this package's
//! `ax-training-stub-trainer` binary target; cargo builds it before the
//! integration tests and hands its path to them as
//! `CARGO_BIN_EXE_ax-training-stub-trainer`. A separate binary (rather
//! than this test binary re-executing itself) keeps libtest's own stdout
//! lines ("running 1 test", ...) out of the strict trainer protocol. Its
//! mode comes from `AX_TRAINER_STUB`, passed through
//! `RunOptions::extra_env` (only `AX_TRAINER_*` names pass), and it is inert
//! without it.
//!
//! **Real data.** The runner scenarios train on a real P07 dataset:
//! memories are written to a temporary project `ax.db`, consolidated into a
//! temporary knowledge store and built into a dataset with the
//! `ax_knowledge::service` functions, under explicit [`Locations`] in a
//! temporary home, so nothing reads or writes the machine's `~/.ax`. The
//! production dataset source ([`P07Datasets`]) validates it before start
//! and before packaging; revocation goes through the P07 regeneration path
//! (a memory is deleted, the store consolidated and the dataset rebuilt).
//!
//! **Hardware.** Scenarios inject a [`HardwareReport`]
//! (`RunOptions::hardware`), so they behave the same on every machine.
//!
//! Scenario map (P08 plan, R05 row):
//!
//! | # | Scenario | Test |
//! |---|---|---|
//! | 1 | full job to a verified draft adapter | `a_full_job_ends_in_a_verified_draft_adapter` |
//! | 2 | only train and validation items reach the trainer | `the_trainer_gets_only_train_and_validation_items` |
//! | 3 | cancellation, honoured and ignored | `a_cancel_the_trainer_honours_ends_within_the_grace_period`, `a_trainer_that_ignores_cancel_is_killed_after_the_grace_period` |
//! | 4 | wall-time, output-quota and memory kills | `limits_stop_the_trainer_with_the_matching_reason` |
//! | 5 | crash, requeue, resume | `a_crash_after_a_checkpoint_resumes_from_it_on_the_next_attempt` |
//! | 6 | duplicate refusal, busy lock | `identical_jobs_are_refused_and_one_job_runs_at_a_time` |
//! | 7 | revoked dataset | `a_revoked_dataset_is_refused_before_start`, `a_dataset_revoked_during_training_fails_the_job_and_deletes_its_artifacts` |
//! | 8 | malformed protocol fails closed; trainer text never stored | `malformed_protocol_fails_closed`, `the_trainers_error_text_is_never_stored` |
//! | 9 | clean environment | `the_trainer_environment_carries_no_proxy_or_credential_variables` |
//! | 10 | off by default; the project cannot enable | `training_is_off_by_default_and_a_project_cannot_switch_it_on` |
//! | 11 | unsupported hardware | `unsupported_hardware_is_reported_with_reasons_and_refused_without_the_override`, `the_hardware_override_runs_on_unsupported_hardware` |
//! | 12 | recovery | `recovery_closes_jobs_whose_runner_is_gone` |
//! | 13 | evaluation and feasibility | `the_retrieval_baseline_is_measured_and_feasibility_stays_not_measured` |
//!
//! Corrective round P08-C01 (the P08-R06 audit) adds:
//!
//! | Finding | Test |
//! |---|---|
//! | F01 a job never outlives its supervisor | `a_shutdown_stops_and_records_a_supervised_job` |
//! | F02 one job per machine | `one_training_job_runs_per_machine_across_projects` |
//! | F03 revoked datasets lose their job files | `a_revoked_dataset_loses_the_files_of_its_finished_jobs` |
//! | SV-F03 artifact format allow-list | `an_artifact_format_off_the_allow_list_fails_packaging` |
//!
//! Round P14-R05 adds:
//!
//! | Finding | Test |
//! |---|---|
//! | P14-F07 adapter content checked against its format | `a_pickle_labelled_safetensors_fails_packaging` |
//! | F07/F08 closed error codes and metric names | `error_codes_and_metric_names_are_closed_sets` |
//! | F18 marker scan in recovery | `recovery_kills_marked_processes_whose_leader_is_gone` |
//!
//! Corrective round P14-C01 adds:
//!
//! | Finding | Test |
//! |---|---|
//! | P14-R10-F03 training re-checks sources | `a_memory_purged_after_the_build_is_never_staged_without_a_run` |
//!
//! Scenarios that run the trainer are unix-only: they rely on process
//! groups and signals (`#[cfg(unix)]`).

#![cfg_attr(not(unix), allow(dead_code, unused_imports))]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ax_db::Database;
use ax_knowledge::service::{self as kservice, Locations, ServiceCaller};
use ax_knowledge::{KeySource, KnowledgeStore, Partition, ProjectKey};
use ax_training::config::{
    training_gate, TrainerCommand, TrainingConfig, TrainingGate, TrainingLimits,
};
use ax_training::evaluation::{
    evaluate_with_baseline, read_feasibility, read_report, record_feasibility, write_report,
    BaselineConfig, EvaluationSet, FeasibilityRecord, FeasibilityState, SystemStatus,
    LEARNED_NOT_MEASURED_REASON, NOT_MEASURED_DECIDED_BY, NOT_MEASURED_REASON, SYSTEM_LEARNED,
    SYSTEM_RETRIEVAL_BASELINE,
};
use ax_training::hardware::{self, GpuInfo, HardwareReport, SupportState, UnsupportedCode};
use ax_training::jobs::model::{FailureReason, JobEventKind, JobSpec, JobState};
use ax_training::jobs::store::{JobFilter, JobStore, TransitionDetail, INTERRUPTED_TEXT};
use ax_training::models::{BaseModelDescriptor, ModelFormat};
use ax_training::package::{checksum_path, read_adapter_manifest, AdapterState};
use ax_training::protocol::{DatasetInputs, Hyperparameters, TrainingMethod};
use ax_training::runner::dataset::{check_inputs, BoxFuture};
use ax_training::{
    cancel_job, recover, run_job, CancelToken, DatasetSource, DatasetVerdict, JobOutcome,
    P07Datasets, RunHooks, RunObserver, RunOptions, RunRequest, RunUpdate, TrainingError,
};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use tempfile::TempDir;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

const MODEL_ID: &str = "stub/base";
const REVISION: &str = "0123456789abcdef0123456789abcdef01234567";
const STUB_ENV: &str = "AX_TRAINER_STUB";
const POLL: Duration = Duration::from_millis(25);
/// The longest a scenario waits for a runner update.
const UPDATE_WAIT: Duration = Duration::from_secs(60);

/// Verified, eligible decision memories `(id, body)` (P07 statements).
const MEMORIES: [(&str, &str); 10] = [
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
    (
        "m-cursor",
        "The events cursor advances in the same transaction as the invalidations",
    ),
    (
        "m-heldout",
        "Held-out questions are generated under their own seed for evaluation",
    ),
    (
        "m-owner",
        "Owner-only evidence stays out of datasets until per-user access rules arrive",
    ),
    (
        "m-leakage",
        "Leakage groups join reflections that share a knowledge id or a source",
    ),
];

/// More memories for the evaluation, so the held-out set is not empty.
const EVAL_MEMORIES: [(&str, &str); 12] = [
    (
        "e-alpha",
        "The alpha service keeps its ledger in a separate table",
    ),
    (
        "e-bravo",
        "The bravo service retries failed uploads three times",
    ),
    (
        "e-charlie",
        "The charlie worker compresses archives before they are moved",
    ),
    (
        "e-delta",
        "The delta scheduler runs nightly reports at two in the morning",
    ),
    (
        "e-echo",
        "The echo gateway rejects requests without a project header",
    ),
    (
        "e-foxtrot",
        "The foxtrot cache expires entries after ten minutes",
    ),
    (
        "e-golf",
        "The golf indexer skips generated files under the build directory",
    ),
    (
        "e-hotel",
        "The hotel exporter writes one file per project and day",
    ),
    (
        "e-india",
        "The india parser keeps comments attached to the next declaration",
    ),
    (
        "e-juliet",
        "The juliet queue drops duplicate events within one second",
    ),
    (
        "e-kilo",
        "The kilo backup copies the database before every migration",
    ),
    (
        "e-lima",
        "The lima watcher ignores changes inside hidden directories",
    ),
];

// ---- the planted environment (scenario 9) ----

/// Proxy and credential variables this test process carries, so the clean
/// environment scenario proves they never reach the trainer.
const PLANTED: [(&str, &str); 8] = [
    ("HTTPS_PROXY", "http://proxy.invalid:3128"),
    ("http_proxy", "http://proxy.invalid:3128"),
    ("ALL_PROXY", "socks5://proxy.invalid:1080"),
    ("P08_STUB_API_TOKEN", "planted-token"),
    ("P08_STUB_API_KEY", "planted-key"),
    ("P08_STUB_SECRET", "planted-secret"),
    ("P08_STUB_PASSWORD", "planted-password"),
    ("LC_P08_SECRET", "planted-under-an-allowed-prefix"),
];

/// Sets [`PLANTED`] before `main`, while the process has one thread
/// (setting the environment later would race with other test threads).
#[cfg(unix)]
extern "C" fn plant_environment() {
    for (name, value) in PLANTED {
        std::env::set_var(name, value);
    }
}

#[cfg(unix)]
#[used]
#[allow(dead_code)]
#[cfg_attr(target_vendor = "apple", link_section = "__DATA,__mod_init_func")]
#[cfg_attr(not(target_vendor = "apple"), link_section = ".init_array")]
static PLANT_ENVIRONMENT: extern "C" fn() = plant_environment;

// ---- fixtures ----

fn stub_path() -> String {
    env!("CARGO_BIN_EXE_ax-training-stub-trainer").to_string()
}

fn model_dir(home: &Path) -> PathBuf {
    home.join("models").join("base")
}

fn descriptor(path: &Path) -> BaseModelDescriptor {
    BaseModelDescriptor {
        id: MODEL_ID.into(),
        revision: REVISION.into(),
        licence: "apache-2.0".into(),
        path: path.to_path_buf(),
        parameters: 1_000,
        format: ModelFormat::Safetensors,
    }
}

fn model_json(home: &Path) -> Value {
    json!({
        "id": MODEL_ID,
        "revision": REVISION,
        "licence": "apache-2.0",
        "path": model_dir(home),
        "parameters": 1000,
        "format": "safetensors"
    })
}

/// A machine with an NVIDIA GPU and enough memory: `supported`.
fn capable_hardware() -> HardwareReport {
    HardwareReport {
        os: "linux".into(),
        arch: "x86_64".into(),
        cpu_cores: 16,
        total_memory_mb: Some(65_536),
        apple_silicon: false,
        unified_memory_mb: None,
        nvidia_smi_found: true,
        nvidia_gpus: vec![GpuInfo {
            name: "Stub GPU".into(),
            memory_mb: 24_576,
        }],
        notes: Vec::new(),
    }
}

/// A machine like the build container: 8 GiB, no accelerator.
fn container_hardware() -> HardwareReport {
    HardwareReport {
        os: "linux".into(),
        arch: "x86_64".into(),
        cpu_cores: 4,
        total_memory_mb: Some(8_192),
        apple_silicon: false,
        unified_memory_mb: None,
        nvidia_smi_found: false,
        nvidia_gpus: Vec::new(),
        notes: Vec::new(),
    }
}

/// Run options for the stub in `mode`, on capable (injected) hardware.
fn options(mode: &str) -> RunOptions {
    RunOptions {
        allow_unsupported_hardware: false,
        hardware: Some(capable_hardware()),
        poll_interval: POLL,
        extra_env: vec![(STUB_ENV.to_string(), mode.to_string())],
        stderr_cap_bytes: 64 * 1024,
    }
}

fn with_env(mut options: RunOptions, name: &str, value: &str) -> RunOptions {
    options
        .extra_env
        .push((name.to_string(), value.to_string()));
    options
}

/// A training gate that is on, without any config file.
fn manual_gate(model_path: &Path) -> TrainingGate {
    TrainingGate {
        enabled: true,
        learned_memory_enabled: true,
        training_enabled: true,
        trainer_configured: true,
        config: TrainingConfig {
            enabled: true,
            trainer: Some(TrainerCommand {
                command: vec![stub_path()],
                working_dir: None,
            }),
            allow_external_training: false,
            external_training_requested: false,
            limits: TrainingLimits::default(),
            base_models: vec![descriptor(model_path)],
        },
        warnings: Vec::new(),
    }
}

/// A dataset source for scenarios refused before any dataset is read.
struct NoDatasets(PathBuf);

impl DatasetSource for NoDatasets {
    fn datasets_dir(&self) -> PathBuf {
        self.0.clone()
    }

    fn validate<'a>(
        &'a self,
        _dataset_version: &'a str,
    ) -> BoxFuture<'a, ax_training::Result<DatasetVerdict>> {
        Box::pin(async move {
            Err::<DatasetVerdict, TrainingError>(TrainingError::NotFound(
                "this scenario has no datasets".into(),
            ))
        })
    }
}

fn dummy_version() -> String {
    format!("ds_{}", "a".repeat(32))
}

fn request_for(dataset_version: &str, seed: u64) -> RunRequest {
    RunRequest {
        dataset_version: dataset_version.to_string(),
        base_model_id: MODEL_ID.into(),
        method: TrainingMethod::Lora,
        hyperparameters: Hyperparameters::from_value(json!({"rank": 4, "alpha": 8}))
            .expect("hyperparameters"),
        seed,
    }
}

fn locations_for(home: &Path) -> Locations {
    Locations {
        machine_config: Some(home.join(".ax").join("config.json")),
        learned_memory_root: Some(home.join(".ax").join("learned-memory")),
    }
}

fn write_json(path: &Path, value: &Value) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("directory");
    std::fs::write(path, serde_json::to_vec_pretty(value).expect("json")).expect("write");
}

/// The machine config of an enabled machine: learned memory, training with
/// the stub trainer, one base model.
fn machine_config(home: &Path, held_out_percent: Option<u64>) -> Value {
    let mut dataset = json!({});
    if let Some(percent) = held_out_percent {
        dataset["heldOutPercent"] = json!(percent);
    }
    json!({
        "memoryProviders": { "enabled": true, "providers": { "learned": true } },
        "learnedMemory": {
            "dataset": dataset,
            "training": {
                "enabled": true,
                "trainer": { "command": [stub_path()] },
                "cancelGraceSeconds": 2,
                "baseModels": [model_json(home)]
            }
        }
    })
}

async fn insert_memories(pool: &SqlitePool, memories: &[(&str, &str)]) {
    for (n, &(id, body)) in memories.iter().enumerate() {
        sqlx::query(
            "INSERT INTO memories
               (id, kind, title, body, tags, source, created_at, updated_at,
                status, enabled, trust_level, instruction_like, author)
             VALUES (?1, 'decision', '', ?2, '[]', 'manual', ?3, ?3,
                     'active', 1, 'trusted', 0, '')",
        )
        .bind(id)
        .bind(body)
        .bind(10 + n as i64)
        .execute(pool)
        .await
        .expect("insert memory");
    }
}

/// A machine home and a project with a built P07 dataset.
struct World {
    home: TempDir,
    project: TempDir,
    db: Database,
    key: ProjectKey,
    version: String,
}

impl World {
    async fn new() -> Self {
        Self::with(&MEMORIES, None).await
    }

    async fn with(memories: &[(&str, &str)], held_out_percent: Option<u64>) -> Self {
        let home = tempfile::tempdir().expect("home");
        let project = tempfile::tempdir().expect("project");
        std::fs::create_dir_all(project.path().join(".ax")).expect("ax dir");
        std::fs::create_dir_all(model_dir(home.path())).expect("model dir");
        let db = Database::open(&project.path().join(".ax").join("ax.db"))
            .await
            .expect("open ax.db");
        insert_memories(db.pool(), memories).await;
        let locations = locations_for(home.path());
        write_json(
            locations.machine_config.as_deref().expect("config path"),
            &machine_config(home.path(), held_out_percent),
        );
        let consolidated = kservice::consolidate_in(
            &locations,
            project.path(),
            db.pool(),
            ax_knowledge::RunOptions::default(),
            &ServiceCaller::local(),
        )
        .await
        .expect("consolidate");
        let key = ProjectKey::new(
            consolidated.project_key.clone(),
            consolidated.key_source,
            None,
        )
        .expect("project key");
        let built = kservice::dataset_build_in(
            &locations,
            project.path(),
            db.pool(),
            None,
            false,
            &ServiceCaller::local(),
        )
        .await
        .expect("dataset build");
        let version = built
            .outcome
            .dataset_version
            .clone()
            .unwrap_or_else(|| panic!("a dataset was built: {:?}", built.outcome.status));
        Self {
            home,
            project,
            db,
            key,
            version,
        }
    }

    fn root(&self) -> &Path {
        self.project.path()
    }

    fn pool(&self) -> &SqlitePool {
        self.db.pool()
    }

    fn locations(&self) -> Locations {
        locations_for(self.home.path())
    }

    fn project_dir(&self) -> PathBuf {
        self.home
            .path()
            .join(".ax")
            .join("learned-memory")
            .join(self.key.directory_name())
    }

    fn datasets_dir(&self) -> PathBuf {
        self.project_dir().join("datasets")
    }

    fn version_dir(&self) -> PathBuf {
        self.datasets_dir().join(&self.version)
    }

    fn datasets(&self) -> P07Datasets {
        P07Datasets::new(
            self.locations(),
            self.root().to_path_buf(),
            self.pool().clone(),
            ServiceCaller::local(),
            &self.key,
        )
        .expect("dataset source")
    }

    async fn store(&self) -> JobStore {
        JobStore::open_at(&self.project_dir().join("jobs"), &self.key)
            .await
            .expect("job store")
    }

    /// The gate from the machine config file.
    fn gate(&self) -> TrainingGate {
        let locations = self.locations();
        let gate = training_gate(locations.machine_config.as_deref(), self.root());
        assert!(gate.enabled, "the training gate is on: {:?}", gate.reason());
        gate
    }

    fn request(&self, seed: u64) -> RunRequest {
        request_for(&self.version, seed)
    }

    /// Revoke the dataset through P07 regeneration: delete memories,
    /// consolidate, rebuild.
    async fn revoke(&self, memory_ids: &[&str]) {
        for id in memory_ids {
            assert!(
                ax_memory::store::delete(self.pool(), id)
                    .await
                    .expect("delete memory"),
                "{id} existed"
            );
        }
        let locations = self.locations();
        kservice::consolidate_in(
            &locations,
            self.root(),
            self.pool(),
            ax_knowledge::RunOptions::default(),
            &ServiceCaller::local(),
        )
        .await
        .expect("consolidate after the delete");
        kservice::dataset_build_in(
            &locations,
            self.root(),
            self.pool(),
            None,
            false,
            &ServiceCaller::local(),
        )
        .await
        .expect("rebuild");
    }
}

/// Hooks that record every runner update.
fn recorder() -> (RunHooks, UnboundedReceiver<RunUpdate>) {
    let (sender, receiver) = unbounded_channel::<RunUpdate>();
    let observer: RunObserver = Arc::new(move |update: &RunUpdate| {
        let _ = sender.send(update.clone());
    });
    (
        RunHooks {
            cancel: CancelToken::new(),
            observer: Some(observer),
        },
        receiver,
    )
}

fn drain(receiver: &mut UnboundedReceiver<RunUpdate>) -> Vec<RunUpdate> {
    let mut updates = Vec::new();
    while let Ok(update) = receiver.try_recv() {
        updates.push(update);
    }
    updates
}

/// Wait for an update that `wanted` accepts, keeping every update in
/// `seen`. False when the run finished first or nothing came in time.
async fn wait_for(
    receiver: &mut UnboundedReceiver<RunUpdate>,
    seen: &mut Vec<RunUpdate>,
    wanted: impl Fn(&RunUpdate) -> bool,
) -> bool {
    let deadline = tokio::time::Instant::now() + UPDATE_WAIT;
    loop {
        match tokio::time::timeout_at(deadline, receiver.recv()).await {
            Ok(Some(update)) => {
                let hit = wanted(&update);
                let finished = matches!(update, RunUpdate::Finished { .. });
                seen.push(update);
                if hit {
                    return true;
                }
                if finished {
                    return false;
                }
            }
            _ => return false,
        }
    }
}

fn queued_job_id(updates: &[RunUpdate]) -> Option<String> {
    updates.iter().find_map(|update| match update {
        RunUpdate::Queued { job_id, .. } => Some(job_id.clone()),
        _ => None,
    })
}

/// The pid the runner recorded for the job's trainer.
async fn trainer_pid(store: &JobStore, job_id: &str) -> Option<u32> {
    store
        .events(job_id)
        .await
        .expect("events")
        .iter()
        .filter(|event| event.kind == JobEventKind::Pid)
        .find_map(|event| event.detail["pid"].as_u64())
        .and_then(|pid| u32::try_from(pid).ok())
}

async fn transitions(store: &JobStore, job_id: &str) -> Vec<JobState> {
    store
        .events(job_id)
        .await
        .expect("events")
        .iter()
        .filter(|event| event.kind == JobEventKind::Transition)
        .filter_map(|event| event.to_state)
        .collect()
}

fn entry_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = match std::fs::read_dir(dir) {
        Ok(entries) => entries
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect(),
        Err(_) => Vec::new(),
    };
    names.sort();
    names
}

/// The stub's artifact: the request it got, its environment names, TMPDIR.
/// The artifact is a `safetensors` file; the document is its header.
fn artifact_document(store: &JobStore, job_id: &str) -> Value {
    let path = store
        .output_dir(job_id)
        .expect("output dir")
        .join("adapter.bin");
    let bytes = std::fs::read(path).expect("artifact");
    let length: [u8; 8] = bytes[..8].try_into().expect("header length");
    let end = 8 + usize::try_from(u64::from_le_bytes(length)).expect("length");
    serde_json::from_slice(&bytes[8..end]).expect("artifact header JSON")
}

fn assert_failed(outcome: &JobOutcome, reason: FailureReason) {
    let record = &outcome.record;
    assert_eq!(record.state, JobState::Failed, "{record:?}");
    assert_eq!(record.failure_reason, Some(reason), "{record:?}");
    assert!(outcome.adapter.is_none(), "{outcome:?}");
    assert_eq!(record.adapter_id, None);
}

fn job_spec(key: &ProjectKey, seed: u64) -> JobSpec {
    JobSpec {
        project_key: key.key.clone(),
        dataset_version: dummy_version(),
        dataset_manifest_hash: format!("blake3:{}", "b".repeat(64)),
        base_model_id: MODEL_ID.into(),
        base_model_revision: REVISION.into(),
        method: TrainingMethod::Lora,
        hyperparameters: Hyperparameters::empty(),
        seed,
    }
}

// ---- 1. a full job ----

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_full_job_ends_in_a_verified_draft_adapter() {
    let world = World::new().await;
    let store = world.store().await;
    let gate = world.gate();
    let datasets = world.datasets();
    let (hooks, mut receiver) = recorder();

    let outcome = run_job(
        &store,
        &gate,
        &datasets,
        &world.request(1),
        &options("ok"),
        &hooks,
    )
    .await
    .expect("the job runs");
    let updates = drain(&mut receiver);
    let record = &outcome.record;
    assert_eq!(record.state, JobState::Succeeded, "{outcome:?}");
    assert_eq!(record.attempt, 1);
    assert_eq!(record.failure_reason, None);
    assert!(!outcome.hardware_overridden);
    assert!(outcome.support.state.is_supported());
    assert_eq!(outcome.resumed_from, None);

    // The draft adapter: lineage recorded, checksum verified.
    let manifest = outcome.adapter.clone().expect("an adapter");
    assert_eq!(manifest.state, AdapterState::Draft);
    assert_eq!(AdapterState::ALL, &[AdapterState::Draft], "draft only");
    assert!(!manifest.may_transfer);
    assert_eq!(manifest.job_id, record.job_id);
    assert_eq!(manifest.base_model.id, MODEL_ID);
    assert_eq!(manifest.base_model.revision, REVISION);
    assert_eq!(manifest.compatibility.base_model_revision, REVISION);
    assert_eq!(manifest.runtime.name, "stub");
    assert_eq!(manifest.dataset.dataset_version, world.version);
    let manifest_hash = checksum_path(&world.version_dir().join("manifest.json"))
        .expect("manifest checksum")
        .digest;
    assert_eq!(manifest.dataset.manifest_hash, manifest_hash);
    assert_eq!(record.dataset_manifest_hash, manifest_hash);
    assert_eq!(record.base_model_revision, REVISION);
    assert_eq!(
        record.adapter_id.as_deref(),
        Some(manifest.adapter_id.as_str())
    );
    assert_eq!(manifest.metrics.get("loss"), Some(&0.25));
    assert_eq!(record.metrics.get("loss"), Some(&0.25));
    let output = store.output_dir(&record.job_id).expect("output dir");
    assert_eq!(
        read_adapter_manifest(&output).expect("the manifest verifies"),
        manifest
    );
    // Only the artifact and its manifest: nothing activates the adapter.
    assert_eq!(entry_names(&output), ["adapter.bin", "adapter.json"]);

    // Checkpoints were reported, then removed with the success.
    assert_eq!(record.last_checkpoint.as_deref(), Some("step-2"));
    assert_eq!(record.last_checkpoint_step, Some(2));
    let job_dir = store.job_dir(&record.job_id).expect("job dir");
    assert!(!job_dir.join("checkpoints").exists());
    assert!(!job_dir.join("tmp").exists());
    assert!(record.wall_seconds > 0.0, "{record:?}");

    // What the observer saw and what the store recorded.
    assert!(
        matches!(updates.first(), Some(RunUpdate::Queued { attempt: 1, .. })),
        "{updates:?}"
    );
    assert!(updates.iter().any(|update| matches!(
        update,
        RunUpdate::Started {
            resume_from: None,
            ..
        }
    )));
    assert!(updates
        .iter()
        .any(|update| matches!(update, RunUpdate::Hello { .. })));
    assert_eq!(
        updates
            .iter()
            .filter(|update| matches!(update, RunUpdate::Checkpoint { .. }))
            .count(),
        2
    );
    assert!(
        matches!(
            updates.last(),
            Some(RunUpdate::Finished {
                state: JobState::Succeeded,
                failure_reason: None
            })
        ),
        "{updates:?}"
    );
    assert_eq!(
        transitions(&store, &record.job_id).await,
        [JobState::Running, JobState::Succeeded]
    );

    // A changed artifact no longer verifies.
    std::fs::write(output.join("adapter.bin"), b"tampered").expect("tamper");
    assert_eq!(
        read_adapter_manifest(&output).expect_err("tampered").code(),
        "invalid"
    );
    store.close().await;
}

// ---- 2. only train and validation items ----

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_trainer_gets_only_train_and_validation_items() {
    let world = World::new().await;
    let store = world.store().await;
    let outcome = run_job(
        &store,
        &world.gate(),
        &world.datasets(),
        &world.request(2),
        &options("ok"),
        &RunHooks::default(),
    )
    .await
    .expect("the job runs");
    assert_eq!(outcome.record.state, JobState::Succeeded, "{outcome:?}");

    let document = artifact_document(&store, &outcome.record.job_id);
    let request = &document["request"];
    let dataset = request["dataset"].as_object().expect("dataset inputs");
    let mut keys: Vec<&str> = dataset.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "dataset_version",
            "manifest_hash",
            "train_items",
            "validation_items"
        ]
    );
    let version_dir = world.version_dir();
    // Staged copies in the job directory, never the dataset directory
    // (P08-R06/SV-F06); deleted when the job ends.
    let staged = store
        .job_dir(&outcome.record.job_id)
        .expect("job dir")
        .join("inputs");
    assert_eq!(
        dataset["train_items"],
        json!(staged.join("train").join("items.jsonl"))
    );
    match &dataset["validation_items"] {
        Value::Null => {}
        validation => assert_eq!(
            validation,
            &json!(staged.join("validation").join("items.jsonl"))
        ),
    }
    assert!(!staged.exists(), "the staged inputs were deleted");
    let text = request.to_string();
    assert!(
        !text.contains(&version_dir.display().to_string()),
        "the dataset directory reached the trainer"
    );
    for partition in ["held_out", "test"] {
        let dir = version_dir.join(partition).display().to_string();
        assert!(!text.contains(&dir), "{partition} reached the trainer");
    }
    assert!(!text.contains("://"), "no network endpoint: {text}");
    assert_eq!(request["protocol_version"], json!(1));
    assert_eq!(request["attempt"], json!(1));
    assert_eq!(request["seed"], json!("2"));
    assert_eq!(request["resume_from"], Value::Null);
    assert_eq!(request["base_model"]["revision"], json!(REVISION));
    assert_eq!(
        request["output_dir"],
        json!(store.output_dir(&outcome.record.job_id).expect("output"))
    );

    // The input check refuses a held-out or test file outright.
    let inputs =
        DatasetInputs::from_dataset(&world.datasets_dir(), &world.version).expect("inputs");
    check_inputs(&world.datasets_dir(), &inputs).expect("train and validation pass");
    for partition in ["held_out", "test"] {
        let wrong = DatasetInputs {
            train_items: version_dir.join(partition).join("items.jsonl"),
            ..inputs.clone()
        };
        assert_eq!(
            check_inputs(&world.datasets_dir(), &wrong)
                .expect_err(partition)
                .code(),
            "invalid"
        );
    }
    store.close().await;
}

// ---- 3. cancellation ----

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancel_the_trainer_honours_ends_within_the_grace_period() {
    let world = World::new().await;
    let store = world.store().await;
    let mut gate = world.gate();
    let grace = Duration::from_secs(5);
    gate.config.limits.cancel_grace_seconds = grace.as_secs();
    let datasets = world.datasets();
    let request = world.request(3);
    let run_options = options("slow");
    let (hooks, mut receiver) = recorder();
    let token = hooks.cancel.clone();
    let mut seen = Vec::new();

    let run = run_job(&store, &gate, &datasets, &request, &run_options, &hooks);
    let driver = async {
        let started = wait_for(&mut receiver, &mut seen, |update| {
            matches!(update, RunUpdate::Checkpoint { .. })
        })
        .await;
        token.cancel();
        (started, Instant::now())
    };
    let (outcome, (started, cancelled_at)) = tokio::join!(run, driver);
    let took = cancelled_at.elapsed();
    seen.extend(drain(&mut receiver));
    assert!(started, "the trainer reported a checkpoint: {seen:?}");
    let outcome = outcome.expect("the job runs");
    let record = &outcome.record;
    assert_eq!(record.state, JobState::Cancelled, "{outcome:?}");
    assert_eq!(record.error.as_deref(), Some("cancelled on request"));
    assert!(
        took < grace,
        "the trainer left on the cancel line ({took:?})"
    );
    assert!(seen
        .iter()
        .any(|update| matches!(update, RunUpdate::Cancelling)));
    assert_eq!(
        transitions(&store, &record.job_id).await,
        [JobState::Running, JobState::Cancelling, JobState::Cancelled]
    );
    // Partial output deleted, checkpoints kept for a resume.
    let job_dir = store.job_dir(&record.job_id).expect("job dir");
    assert!(!job_dir.join("output").exists());
    assert!(job_dir.join("checkpoints").join("step-1").is_file());
    let pid = trainer_pid(&store, &record.job_id).await.expect("a pid");
    assert!(!ax_training::runner::process::is_alive(pid));
    store.close().await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_trainer_that_ignores_cancel_is_killed_after_the_grace_period() {
    let world = World::new().await;
    let store = world.store().await;
    let mut gate = world.gate();
    let grace = Duration::from_secs(1);
    gate.config.limits.cancel_grace_seconds = grace.as_secs();
    let datasets = world.datasets();
    let request = world.request(4);
    let run_options = options("ignore_cancel");
    let (hooks, mut receiver) = recorder();
    let token = hooks.cancel.clone();
    let mut seen = Vec::new();

    let run = run_job(&store, &gate, &datasets, &request, &run_options, &hooks);
    let driver = async {
        let started = wait_for(&mut receiver, &mut seen, |update| {
            matches!(update, RunUpdate::Checkpoint { .. })
        })
        .await;
        token.cancel();
        (started, Instant::now())
    };
    let (outcome, (started, cancelled_at)) = tokio::join!(run, driver);
    let took = cancelled_at.elapsed();
    assert!(started, "the trainer reported a checkpoint: {seen:?}");
    let outcome = outcome.expect("the job runs");
    let record = &outcome.record;
    assert_eq!(record.state, JobState::Cancelled, "{outcome:?}");
    assert!(took >= grace, "the grace period was kept ({took:?})");
    assert!(
        took < grace + Duration::from_secs(30),
        "then the trainer was killed ({took:?})"
    );
    let pid = trainer_pid(&store, &record.job_id).await.expect("a pid");
    assert!(
        !ax_training::runner::process::is_alive(pid),
        "the process group was killed"
    );
    let job_dir = store.job_dir(&record.job_id).expect("job dir");
    assert!(!job_dir.join("output").exists());
    assert!(job_dir.join("checkpoints").join("step-1").is_file());
    store.close().await;
}

// ---- 4. limits ----

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn limits_stop_the_trainer_with_the_matching_reason() {
    let world = World::new().await;
    let store = world.store().await;
    let datasets = world.datasets();

    // Wall time.
    let mut gate = world.gate();
    gate.config.limits.max_wall_seconds = 1;
    let started = Instant::now();
    let outcome = run_job(
        &store,
        &gate,
        &datasets,
        &world.request(40),
        &options("sleep_forever"),
        &RunHooks::default(),
    )
    .await
    .expect("the job runs");
    assert_failed(&outcome, FailureReason::WallTime);
    assert!(outcome
        .record
        .error
        .as_deref()
        .is_some_and(|text| text.contains("maxWallSeconds")));
    assert!(started.elapsed() >= Duration::from_secs(1));
    assert!(started.elapsed() < Duration::from_secs(60));

    // Output quota: the stub writes 1 MiB against a 256 KiB quota.
    let mut gate = world.gate();
    gate.config.limits.max_output_bytes = 256 * 1024;
    let outcome = run_job(
        &store,
        &gate,
        &datasets,
        &world.request(41),
        &with_env(
            options("big_output"),
            "AX_TRAINER_STUB_BYTES",
            &(1024 * 1024).to_string(),
        ),
        &RunHooks::default(),
    )
    .await
    .expect("the job runs");
    assert_failed(&outcome, FailureReason::OutputQuota);
    assert!(outcome
        .record
        .error
        .as_deref()
        .is_some_and(|text| text.contains("maxOutputBytes")));
    let job_dir = store.job_dir(&outcome.record.job_id).expect("job dir");
    assert!(!job_dir.join("output").exists(), "the output was deleted");

    // Resident memory (Linux exposes it; elsewhere it is advisory).
    #[cfg(target_os = "linux")]
    {
        let mut gate = world.gate();
        gate.config.limits.max_memory_mb = 1;
        let outcome = run_job(
            &store,
            &gate,
            &datasets,
            &world.request(42),
            &options("slow"),
            &RunHooks::default(),
        )
        .await
        .expect("the job runs");
        assert_failed(&outcome, FailureReason::MemoryLimit);
    }
    store.close().await;
}

// ---- 5. crash, then resume ----

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_crash_after_a_checkpoint_resumes_from_it_on_the_next_attempt() {
    let world = World::new().await;
    let store = world.store().await;
    let gate = world.gate();
    let datasets = world.datasets();
    let request = world.request(5);
    let run_options = options("crash_after_checkpoint");

    let first = run_job(
        &store,
        &gate,
        &datasets,
        &request,
        &run_options,
        &RunHooks::default(),
    )
    .await
    .expect("the first attempt runs");
    let record = &first.record;
    assert_eq!(record.state, JobState::Failed, "{first:?}");
    assert!(
        matches!(
            record.failure_reason,
            Some(FailureReason::TrainerError | FailureReason::Interrupted)
        ),
        "{record:?}"
    );
    assert_eq!(record.attempt, 1);
    assert_eq!(record.last_checkpoint.as_deref(), Some("step-1"));
    let job_dir = store.job_dir(&record.job_id).expect("job dir");
    assert!(job_dir.join("checkpoints").join("step-1").is_file());
    assert!(!job_dir.join("output").exists());

    let (hooks, mut receiver) = recorder();
    let second = run_job(&store, &gate, &datasets, &request, &run_options, &hooks)
        .await
        .expect("the second attempt runs");
    let updates = drain(&mut receiver);
    let record = &second.record;
    assert_eq!(record.job_id, first.record.job_id, "the same job");
    assert_eq!(record.state, JobState::Succeeded, "{second:?}");
    assert_eq!(record.attempt, 2);
    assert_eq!(second.resumed_from.as_deref(), Some("step-1"));
    assert!(
        updates.iter().any(|update| matches!(
            update,
            RunUpdate::Started { attempt: 2, resume_from: Some(from), .. } if from == "step-1"
        )),
        "{updates:?}"
    );
    let document = artifact_document(&store, &record.job_id);
    assert_eq!(document["request"]["resume_from"], json!("step-1"));
    assert_eq!(document["request"]["attempt"], json!(2));
    assert_eq!(second.adapter.as_ref().expect("adapter").attempt, 2);
    assert_eq!(
        transitions(&store, &record.job_id).await,
        [
            JobState::Running,
            JobState::Failed,
            JobState::Queued,
            JobState::Running,
            JobState::Succeeded
        ]
    );
    store.close().await;
}

// ---- 6. duplicates and the busy lock ----

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn identical_jobs_are_refused_and_one_job_runs_at_a_time() {
    let world = World::new().await;
    let store = world.store().await;
    let gate = world.gate();
    let datasets = world.datasets();

    // Succeeded: an identical job is refused.
    let done = run_job(
        &store,
        &gate,
        &datasets,
        &world.request(6),
        &options("ok"),
        &RunHooks::default(),
    )
    .await
    .expect("the job runs");
    assert_eq!(done.record.state, JobState::Succeeded, "{done:?}");
    let again = run_job(
        &store,
        &gate,
        &datasets,
        &world.request(6),
        &options("ok"),
        &RunHooks::default(),
    )
    .await
    .expect_err("an identical job is refused");
    assert_eq!(again.code(), "invalid", "{again}");
    assert!(again.message().contains("duplicate"), "{again}");

    // Queued: the store refuses a second identical job.
    let mut spec = done.record.spec();
    spec.seed = 600;
    let queued = store.create(&spec).await.expect("queued");
    assert_eq!(queued.state, JobState::Queued);
    let duplicate = store.create(&spec).await.expect_err("duplicate");
    assert_eq!(duplicate.code(), "invalid");
    assert!(duplicate.message().contains("duplicate"), "{duplicate}");
    let cancelled = cancel_job(&store, &queued.job_id).await.expect("cancel");
    assert_eq!(cancelled.record.state, JobState::Cancelled);

    // Running: a second run is busy, and the store refuses a duplicate.
    let (hooks, mut receiver) = recorder();
    let token = hooks.cancel.clone();
    let request = world.request(7);
    let slow = options("slow");
    let mut seen = Vec::new();
    let run = run_job(&store, &gate, &datasets, &request, &slow, &hooks);
    let driver = async {
        let started = wait_for(&mut receiver, &mut seen, |update| {
            matches!(update, RunUpdate::Checkpoint { .. })
        })
        .await;
        let same = run_job(
            &store,
            &gate,
            &datasets,
            &request,
            &slow,
            &RunHooks::default(),
        )
        .await
        .map(|outcome| outcome.record.state);
        let other = run_job(
            &store,
            &gate,
            &datasets,
            &world.request(8),
            &options("ok"),
            &RunHooks::default(),
        )
        .await
        .map(|outcome| outcome.record.state);
        let job_id = queued_job_id(&seen).expect("a queued job");
        let running = store.require(&job_id).await.expect("the running job");
        let duplicate = store
            .create(&running.spec())
            .await
            .map(|record| record.state);
        token.cancel();
        (started, running.state, same, other, duplicate)
    };
    let (outcome, (started, running_state, same, other, duplicate)) = tokio::join!(run, driver);
    assert!(started, "{seen:?}");
    assert_eq!(running_state, JobState::Running);
    for (label, result) in [("the same job", same), ("another job", other)] {
        let error = result.expect_err(label);
        assert_eq!(error.code(), "busy", "{label}: {error}");
    }
    let duplicate = duplicate.expect_err("a running job is not created twice");
    assert_eq!(duplicate.code(), "invalid");
    assert!(duplicate.message().contains("duplicate"), "{duplicate}");
    assert_eq!(
        outcome.expect("the job runs").record.state,
        JobState::Cancelled
    );
    store.close().await;
}

// ---- 7. revocation ----

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_revoked_dataset_is_refused_before_start() {
    let world = World::new().await;
    let store = world.store().await;
    let datasets = world.datasets();
    world.revoke(&["m-store", "m-manifest"]).await;
    let verdict = datasets
        .validate(&world.version)
        .await
        .expect("the dataset validates");
    assert!(verdict.revoked, "{verdict:?}");

    let error = run_job(
        &store,
        &world.gate(),
        &datasets,
        &world.request(9),
        &options("ok"),
        &RunHooks::default(),
    )
    .await
    .expect_err("a revoked dataset is refused");
    assert_eq!(error.code(), "prohibited", "{error}");
    assert!(error.message().contains("dataset_revoked"), "{error}");
    assert!(
        store
            .list(&JobFilter::default())
            .await
            .expect("jobs")
            .is_empty(),
        "no job was created"
    );
    store.close().await;
}

/// P14-R10-F03: a memory purged after the dataset was built, with no
/// consolidate, sweep or rebuild in between, still keeps its question and
/// answer away from the trainer. The pre-start validation runs the
/// read-time source check over every evidence record, so the dataset is
/// refused as revoked, no job is created and nothing is staged.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_memory_purged_after_the_build_is_never_staged_without_a_run() {
    let world = World::new().await;
    let store = world.store().await;
    let datasets = world.datasets();
    let valid = datasets
        .validate(&world.version)
        .await
        .expect("the dataset validates");
    assert!(valid.ok && !valid.revoked, "{valid:?}");

    // The purge (a tombstone, the row gone) through the real write path;
    // nothing runs afterwards.
    for id in ["m-store", "m-manifest"] {
        assert!(
            ax_memory::store::purge_memory(world.pool(), id)
                .await
                .expect("purge"),
            "{id} existed"
        );
    }
    let verdict = datasets
        .validate(&world.version)
        .await
        .expect("the dataset validates");
    assert!(verdict.revoked, "{verdict:?}");
    assert!(!verdict.ok, "{verdict:?}");

    let error = run_job(
        &store,
        &world.gate(),
        &datasets,
        &world.request(11),
        &options("ok"),
        &RunHooks::default(),
    )
    .await
    .expect_err("a dataset citing a purged memory is refused");
    assert_eq!(error.code(), "prohibited", "{error}");
    assert!(error.message().contains("dataset_revoked"), "{error}");
    assert!(
        store
            .list(&JobFilter::default())
            .await
            .expect("jobs")
            .is_empty(),
        "no job was created"
    );
    // No job directory exists, so nothing was staged for a trainer.
    let job_dirs: Vec<String> = entry_names(&world.project_dir().join("jobs"))
        .into_iter()
        .filter(|name| name.starts_with("job_"))
        .collect();
    assert!(job_dirs.is_empty(), "{job_dirs:?}");
    store.close().await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dataset_revoked_during_training_fails_the_job_and_deletes_its_artifacts() {
    let world = World::new().await;
    let store = world.store().await;
    let gate = world.gate();
    let datasets = world.datasets();
    let request = world.request(10);
    let go = world.home.path().join("go");
    let run_options = with_env(
        options("ok"),
        "AX_TRAINER_STUB_GO_FILE",
        &go.display().to_string(),
    );
    let (hooks, mut receiver) = recorder();
    let mut seen = Vec::new();

    let run = run_job(&store, &gate, &datasets, &request, &run_options, &hooks);
    let driver = async {
        // The stub has written its checkpoints and waits for the go file.
        let training = wait_for(&mut receiver, &mut seen, |update| {
            matches!(update, RunUpdate::Metric { .. })
        })
        .await;
        world.revoke(&["m-store", "m-manifest"]).await;
        std::fs::write(go.as_path(), b"go").expect("go file");
        training
    };
    let (outcome, training) = tokio::join!(run, driver);
    assert!(training, "{seen:?}");
    let outcome = outcome.expect("the job runs");
    assert_failed(&outcome, FailureReason::DatasetRevoked);
    let job_dir = store.job_dir(&outcome.record.job_id).expect("job dir");
    for partial in ["output", "checkpoints", "trainer.log", "tmp"] {
        assert!(!job_dir.join(partial).exists(), "{partial} was deleted");
    }
    store.close().await;
}

// ---- 8. malformed protocol, trainer text ----

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn malformed_protocol_fails_closed() {
    let world = World::new().await;
    let store = world.store().await;
    let gate = world.gate();
    let datasets = world.datasets();
    for (seed, mode) in [(11, "bad_hello"), (12, "not_json"), (13, "no_artifact")] {
        let outcome = run_job(
            &store,
            &gate,
            &datasets,
            &world.request(seed),
            &options(mode),
            &RunHooks::default(),
        )
        .await
        .expect(mode);
        assert_failed(&outcome, FailureReason::ProtocolError);
        let job_dir = store.job_dir(&outcome.record.job_id).expect("job dir");
        assert!(!job_dir.join("output").exists(), "{mode}");
    }
    store.close().await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_trainers_error_text_is_never_stored() {
    let world = World::new().await;
    let store = world.store().await;
    let secret = "p08-stub-secret-4b1d9e";
    let outcome = run_job(
        &store,
        &world.gate(),
        &world.datasets(),
        &world.request(14),
        &with_env(options("error"), "AX_TRAINER_STUB_MESSAGE", secret),
        &RunHooks::default(),
    )
    .await
    .expect("the job runs");
    assert_failed(&outcome, FailureReason::TrainerError);
    let error = outcome.record.error.clone().expect("an error text");
    assert_eq!(error, "the trainer reported error internal_error");
    assert!(!error.contains(secret), "{error}");
    // Kept in memory for the caller, never serialised or stored.
    assert_eq!(
        outcome
            .trainer_error
            .as_ref()
            .map(|event| event.message.as_str()),
        Some(secret)
    );
    let serialised = serde_json::to_string(&outcome).expect("outcome JSON");
    assert!(!serialised.contains(secret), "{serialised}");
    let events =
        serde_json::to_string(&store.events(&outcome.record.job_id).await.expect("events"))
            .expect("events JSON");
    assert!(!events.contains(secret), "{events}");
    let stored = store.require(&outcome.record.job_id).await.expect("record");
    assert!(!format!("{stored:?}").contains(secret));
    store.close().await;
}

// ---- 9. clean environment ----

fn denied_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    [
        "PROXY",
        "TOKEN",
        "SECRET",
        "PASSWORD",
        "CREDENTIAL",
        "KEY",
        "AUTH",
        "COOKIE",
        "SESSION",
    ]
    .iter()
    .any(|fragment| upper.contains(fragment))
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_trainer_environment_carries_no_proxy_or_credential_variables() {
    // The process itself carries them (planted before main).
    for (name, value) in PLANTED {
        assert_eq!(std::env::var(name).as_deref(), Ok(value), "{name}");
    }
    let world = World::new().await;
    let store = world.store().await;
    let gate = world.gate();
    let datasets = world.datasets();
    let outcome = run_job(
        &store,
        &gate,
        &datasets,
        &world.request(15),
        &with_env(options("print_env"), "AX_TRAINER_EXTRA", "1"),
        &RunHooks::default(),
    )
    .await
    .expect("the job runs");
    assert_eq!(outcome.record.state, JobState::Succeeded, "{outcome:?}");
    let job_id = outcome.record.job_id.clone();
    let document = artifact_document(&store, &job_id);
    let names: Vec<String> = document["env_names"]
        .as_array()
        .expect("names")
        .iter()
        .map(|name| name.as_str().expect("a name").to_string())
        .collect();
    for name in &names {
        assert!(!denied_name(name), "{name} reached the trainer");
    }
    for (planted, _) in PLANTED {
        assert!(!names.iter().any(|name| name == planted), "{planted}");
    }
    for expected in [
        "AX_TRAINER_JOB",
        "AX_TRAINER_PROTOCOL",
        "AX_TRAINER_EXTRA",
        "AX_TRAINER_STUB",
        "TMPDIR",
    ] {
        assert!(names.iter().any(|name| name == expected), "{expected}");
    }
    #[cfg(target_os = "linux")]
    for name in &names {
        let allowed = [
            "PATH", "HOME", "LANG", "LANGUAGE", "TZ", "TMPDIR", "TMP", "TEMP",
        ]
        .contains(&name.as_str())
            || name.starts_with("LC_")
            || name.starts_with("AX_TRAINER_");
        assert!(allowed, "{name} is not on the allow-list");
    }
    let tmp = store.job_dir(&job_id).expect("job dir").join("tmp");
    assert_eq!(document["tmpdir"], json!(tmp));

    // An extra variable with a credential name is refused before a job exists.
    let before = store.list(&JobFilter::default()).await.expect("jobs").len();
    let error = run_job(
        &store,
        &gate,
        &datasets,
        &world.request(16),
        &with_env(options("ok"), "AX_TRAINER_TOKEN", "x"),
        &RunHooks::default(),
    )
    .await
    .expect_err("a credential name is refused");
    assert_eq!(error.code(), "invalid", "{error}");
    assert_eq!(
        store.list(&JobFilter::default()).await.expect("jobs").len(),
        before
    );
    store.close().await;
}

// ---- 10. off by default ----

#[tokio::test]
async fn training_is_off_by_default_and_a_project_cannot_switch_it_on() {
    let home = tempfile::tempdir().expect("home");
    let project = tempfile::tempdir().expect("project");
    let root = project.path();
    let machine = home.path().join(".ax").join("config.json");
    std::fs::create_dir_all(model_dir(home.path())).expect("model dir");

    // Nothing configured.
    let gate = training_gate(Some(machine.as_path()), root);
    assert!(!gate.enabled);
    assert!(!gate.learned_memory_enabled);
    assert!(!gate.training_enabled);
    assert!(!gate.trainer_configured);
    assert_eq!(gate.require().expect_err("off").code(), "prohibited");

    // Learned memory on, training not configured.
    let learned_on =
        json!({ "memoryProviders": { "enabled": true, "providers": { "learned": true } } });
    write_json(&machine, &learned_on);
    let gate = training_gate(Some(machine.as_path()), root);
    assert!(gate.learned_memory_enabled && !gate.enabled);
    assert!(gate
        .reason()
        .is_some_and(|reason| reason.starts_with("training is off")));

    // The project tries to switch training on and name a trainer.
    write_json(
        &root.join("ax.json"),
        &json!({ "learnedMemory": { "training": {
            "enabled": true,
            "trainer": { "command": [stub_path()] },
            "allowExternalTraining": true,
            "baseModels": [model_json(home.path())],
            "maxWallSeconds": 600
        } } }),
    );
    let gate = training_gate(Some(machine.as_path()), root);
    assert!(!gate.enabled);
    assert!(!gate.training_enabled);
    assert!(!gate.trainer_configured);
    assert_eq!(gate.config.trainer, None);
    assert!(gate.config.base_models.is_empty());
    assert!(!gate.config.allow_external_training);
    assert!(!gate.config.external_training_requested);
    assert!(
        gate.warnings
            .iter()
            .any(|warning| warning.contains("may only be set in the machine config")),
        "{:?}",
        gate.warnings
    );
    assert!(gate
        .warnings
        .iter()
        .any(|warning| warning.contains("cannot switch on")));

    // The machine switches it on; the project may only switch it off or
    // lower a limit.
    let mut machine_on = machine_config(home.path(), None);
    machine_on["learnedMemory"]["training"]["maxWallSeconds"] = json!(3600);
    machine_on["learnedMemory"]["training"]["allowExternalTraining"] = json!(true);
    write_json(&machine, &machine_on);
    write_json(
        &root.join("ax.json"),
        &json!({ "learnedMemory": { "training": { "maxWallSeconds": 7200 } } }),
    );
    let gate = training_gate(Some(machine.as_path()), root);
    assert!(gate.enabled, "{:?}", gate.reason());
    assert_eq!(gate.config.limits.max_wall_seconds, 3600, "never widened");
    assert!(!gate.config.allow_external_training, "never effective");
    assert!(gate.config.external_training_requested);
    write_json(
        &root.join("ax.json"),
        &json!({ "learnedMemory": { "training": { "maxWallSeconds": 120 } } }),
    );
    assert_eq!(
        training_gate(Some(machine.as_path()), root)
            .config
            .limits
            .max_wall_seconds,
        120
    );
    write_json(
        &root.join("ax.json"),
        &json!({ "learnedMemory": { "training": { "enabled": false } } }),
    );
    let off = training_gate(Some(machine.as_path()), root);
    assert!(!off.enabled);

    // The runner refuses while off, and an effective external-training
    // flag, before a job exists.
    let key = ProjectKey::new("proj-p08-off", KeySource::Replication, None).expect("key");
    let store = JobStore::open_at(&home.path().join("jobs"), &key)
        .await
        .expect("store");
    let datasets = NoDatasets(home.path().join("datasets"));
    let request = request_for(&dummy_version(), 0);
    let error = run_job(
        &store,
        &off,
        &datasets,
        &request,
        &RunOptions::default(),
        &RunHooks::default(),
    )
    .await
    .expect_err("off");
    assert_eq!(error.code(), "prohibited", "{error}");
    let mut external = manual_gate(&model_dir(home.path()));
    external.config.allow_external_training = true;
    let error = run_job(
        &store,
        &external,
        &datasets,
        &request,
        &RunOptions::default(),
        &RunHooks::default(),
    )
    .await
    .expect_err("external training");
    assert_eq!(error.code(), "prohibited", "{error}");
    assert!(error.message().contains("external training"), "{error}");
    assert!(store
        .list(&JobFilter::default())
        .await
        .expect("jobs")
        .is_empty());
    store.close().await;
}

// ---- 11. unsupported hardware ----

#[tokio::test]
async fn unsupported_hardware_is_reported_with_reasons_and_refused_without_the_override() {
    let config = TrainingConfig::default();
    let support = hardware::support_for(&container_hardware(), &config, TrainingMethod::Lora);
    match &support.state {
        SupportState::Unsupported { reasons } => {
            let codes: Vec<UnsupportedCode> = reasons.iter().map(|reason| reason.code).collect();
            assert_eq!(
                codes,
                [
                    UnsupportedCode::InsufficientMemory,
                    UnsupportedCode::NoAccelerator
                ]
            );
        }
        SupportState::Supported => panic!("8 GiB without an accelerator is unsupported"),
    }
    let reason = support.state.reason();
    assert!(reason.contains("insufficient memory"), "{reason}");
    assert!(reason.contains("no supported accelerator"), "{reason}");
    assert!(
        hardware::support_for(&capable_hardware(), &config, TrainingMethod::Lora)
            .state
            .is_supported()
    );
    let apple = HardwareReport {
        os: "macos".into(),
        arch: "aarch64".into(),
        total_memory_mb: Some(32_768),
        apple_silicon: true,
        unified_memory_mb: Some(32_768),
        ..container_hardware()
    };
    assert!(hardware::support_for(&apple, &config, TrainingMethod::Lora)
        .state
        .is_supported());

    // This machine: every method has an explicit state.
    let report = tokio::task::spawn_blocking(hardware::discover)
        .await
        .expect("discover");
    let all = hardware::support_all(&report, &config);
    assert_eq!(all.len(), TrainingMethod::ALL.len());
    for method in &all {
        match &method.state {
            SupportState::Supported => {}
            SupportState::Unsupported { reasons } => assert!(!reasons.is_empty()),
        }
    }

    // Refused without the override, before a job exists.
    let home = tempfile::tempdir().expect("home");
    std::fs::create_dir_all(model_dir(home.path())).expect("model dir");
    let key = ProjectKey::new("proj-p08-hardware", KeySource::Replication, None).expect("key");
    let store = JobStore::open_at(&home.path().join("jobs"), &key)
        .await
        .expect("store");
    let run_options = RunOptions {
        hardware: Some(container_hardware()),
        ..RunOptions::default()
    };
    let error = run_job(
        &store,
        &manual_gate(&model_dir(home.path())),
        &NoDatasets(home.path().join("datasets")),
        &request_for(&dummy_version(), 0),
        &run_options,
        &RunHooks::default(),
    )
    .await
    .expect_err("unsupported");
    assert_eq!(error.code(), "prohibited", "{error}");
    assert!(
        error.message().starts_with("unsupported_hardware"),
        "{error}"
    );
    assert!(error.message().contains("insufficient memory"), "{error}");
    assert!(store
        .list(&JobFilter::default())
        .await
        .expect("jobs")
        .is_empty());
    store.close().await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_hardware_override_runs_on_unsupported_hardware() {
    let world = World::new().await;
    let store = world.store().await;
    let run_options = RunOptions {
        allow_unsupported_hardware: true,
        hardware: Some(container_hardware()),
        ..options("ok")
    };
    let outcome = run_job(
        &store,
        &world.gate(),
        &world.datasets(),
        &world.request(17),
        &run_options,
        &RunHooks::default(),
    )
    .await
    .expect("the override runs");
    assert_eq!(outcome.record.state, JobState::Succeeded, "{outcome:?}");
    assert!(outcome.hardware_overridden);
    assert!(!outcome.support.state.is_supported());
    assert_eq!(outcome.hardware, container_hardware());
    store.close().await;
}

// ---- 12. recovery ----

/// The pid of a process that has exited and been reaped.
#[cfg(unix)]
fn dead_pid() -> u32 {
    let mut child = std::process::Command::new(stub_path())
        .env_remove(STUB_ENV)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn");
    let pid = child.id();
    child.wait().expect("wait");
    pid
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn recovery_closes_jobs_whose_runner_is_gone() {
    let dir = tempfile::tempdir().expect("dir");
    let key = ProjectKey::new("proj-p08-recover", KeySource::Replication, None).expect("key");
    let store = JobStore::open_at(&dir.path().join("jobs"), &key)
        .await
        .expect("store");

    // A running job whose trainer is gone: failed (interrupted).
    let running = store.create(&job_spec(&key, 1)).await.expect("create");
    store
        .transition(
            &running.job_id,
            JobState::Running,
            TransitionDetail::default(),
        )
        .await
        .expect("running");
    store
        .set_pid(&running.job_id, Some(dead_pid()))
        .await
        .expect("pid");
    let report = recover(&store).await.expect("recover");
    assert!(!report.busy);
    assert_eq!(report.recovered, std::slice::from_ref(&running.job_id));
    assert!(report.killed.is_empty() && report.still_alive.is_empty());
    let record = store.require(&running.job_id).await.expect("record");
    assert_eq!(record.state, JobState::Failed);
    assert_eq!(record.failure_reason, Some(FailureReason::Interrupted));
    assert_eq!(record.error.as_deref(), Some(INTERRUPTED_TEXT));
    assert_eq!(record.pid, None);
    assert!(store
        .events(&running.job_id)
        .await
        .expect("events")
        .iter()
        .any(|event| event.kind == JobEventKind::Recovered));

    // A cancelling job whose trainer is gone: cancelled.
    let cancelling = store.create(&job_spec(&key, 2)).await.expect("create");
    for to in [JobState::Running, JobState::Cancelling] {
        store
            .transition(&cancelling.job_id, to, TransitionDetail::default())
            .await
            .expect("transition");
    }
    store
        .set_pid(&cancelling.job_id, Some(dead_pid()))
        .await
        .expect("pid");
    let report = recover(&store).await.expect("recover");
    assert_eq!(report.recovered, std::slice::from_ref(&cancelling.job_id));
    assert_eq!(
        store
            .require(&cancelling.job_id)
            .await
            .expect("record")
            .state,
        JobState::Cancelled
    );

    // While a runner holds the lock, recovery touches nothing.
    let lock = store.lock_run().await.expect("lock");
    assert!(recover(&store).await.expect("recover").busy);
    drop(lock);

    // An orphaned trainer of a running job is killed (Linux reads the
    // job marker from /proc).
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;

        let orphaned = store.create(&job_spec(&key, 3)).await.expect("create");
        store
            .transition(
                &orphaned.job_id,
                JobState::Running,
                TransitionDetail::default(),
            )
            .await
            .expect("running");
        let mut child = std::process::Command::new(stub_path())
            .env_clear()
            .env(STUB_ENV, "sleep_forever")
            .env("AX_TRAINER_JOB", &orphaned.job_id)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .process_group(0)
            .spawn()
            .expect("spawn the orphan");
        let pid = child.id();
        // Wait until the child runs the stub (its environment is the stub's).
        let marker = format!("AX_TRAINER_JOB={}", orphaned.job_id);
        let deadline = Instant::now() + Duration::from_secs(10);
        while !std::fs::read(format!("/proc/{pid}/environ"))
            .map(|environ| String::from_utf8_lossy(&environ).contains(&marker))
            .unwrap_or(false)
        {
            assert!(Instant::now() < deadline, "the orphan did not start");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        store
            .set_pid(&orphaned.job_id, Some(pid))
            .await
            .expect("pid");
        let report = recover(&store).await.expect("recover");
        assert_eq!(report.killed, std::slice::from_ref(&orphaned.job_id));
        assert_eq!(report.recovered, std::slice::from_ref(&orphaned.job_id));
        let status = child.wait().expect("wait");
        assert_eq!(status.code(), None, "ended by a signal: {status:?}");
        let record = store.require(&orphaned.job_id).await.expect("record");
        assert_eq!(record.failure_reason, Some(FailureReason::Interrupted));
    }

    // An interrupted job may be queued again as a new attempt.
    let requeued = store.create(&job_spec(&key, 1)).await.expect("requeue");
    assert_eq!(requeued.job_id, running.job_id);
    assert_eq!(requeued.state, JobState::Queued);
    assert_eq!(requeued.attempt, 2);
    store.close().await;
}

// ---- P08-C01: corrective round for the P08-R06 audit ----

/// F01: a process that exits stops and records the jobs it supervises.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shutdown_stops_and_records_a_supervised_job() {
    use ax_training::runner::supervisor::{shutdown_supervised_matching, SHUTDOWN_TEXT};

    let world = World::new().await;
    let store = world.store().await;
    let gate = world.gate();
    let datasets = world.datasets();
    let request = world.request(30);
    // A trainer that ignores cancel: only the group kill stops it.
    let run_options = options("ignore_cancel");
    let (hooks, mut receiver) = recorder();
    let mut seen = Vec::new();

    let run = run_job(&store, &gate, &datasets, &request, &run_options, &hooks);
    let driver = async {
        let started = wait_for(&mut receiver, &mut seen, |update| {
            matches!(update, RunUpdate::Checkpoint { .. })
        })
        .await;
        let job_id = queued_job_id(&seen).expect("a queued job");
        assert!(ax_training::active_supervised() >= 1);
        // Synchronous, as right before `std::process::exit`, but on a
        // blocking thread: in the daemon the runner task keeps being
        // polled by other workers, while here it shares this task and
        // could otherwise be frozen inside a store transaction. Only this
        // test's job: other tests run in this process too.
        let wanted = job_id.clone();
        let closed = tokio::task::spawn_blocking(move || {
            shutdown_supervised_matching(Duration::from_secs(1), move |id| id == wanted)
        })
        .await
        .expect("shutdown thread");
        (started, job_id, closed)
    };
    let (_after_shutdown, (started, job_id, closed)) = tokio::join!(run, driver);
    assert!(started, "the trainer reported a checkpoint: {seen:?}");
    assert_eq!(closed, std::slice::from_ref(&job_id));

    // Either the shutdown recorded the job as interrupted, or the runner,
    // which saw the cancel and the kill first, closed it as cancelled.
    let record = store.require(&job_id).await.expect("record");
    match record.state {
        JobState::Failed => {
            assert_eq!(record.failure_reason, Some(FailureReason::Interrupted));
            assert_eq!(record.error.as_deref(), Some(SHUTDOWN_TEXT));
        }
        JobState::Cancelled => {}
        other => panic!("the job is still {other:?}: {record:?}"),
    }
    let pid = trainer_pid(&store, &job_id).await.expect("a pid");
    assert!(
        !ax_training::runner::process::is_alive(pid),
        "the trainer's group was killed"
    );
    let job_dir = store.job_dir(&job_id).expect("job dir");
    for partial in ["output", "tmp", "inputs"] {
        assert!(!job_dir.join(partial).exists(), "{partial} was deleted");
    }
    assert!(job_dir.join("checkpoints").join("step-1").is_file());
    // Nothing of this job is left to shut down.
    let again_id = job_id.clone();
    assert!(shutdown_supervised_matching(Duration::ZERO, move |id| id == again_id).is_empty());
    store.close().await;
}

/// F02: the run lock is per project; a second lock under the
/// learned-memory root allows one job per machine.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_training_job_runs_per_machine_across_projects() {
    let world = World::new().await;
    let store = world.store().await;
    let gate = world.gate();
    let datasets = world.datasets();
    let other_key =
        ProjectKey::new("proj-p08-other-project", KeySource::Replication, None).expect("key");
    let other = JobStore::open_at(
        &world
            .home
            .path()
            .join(".ax")
            .join("learned-memory")
            .join(other_key.directory_name())
            .join("jobs"),
        &other_key,
    )
    .await
    .expect("the other project's store");
    assert_ne!(store.dir(), other.dir());
    assert_eq!(store.machine_lock_dir(), other.machine_lock_dir());

    // The other project runs a job: this project's job is busy.
    let held = other.lock_machine().await.expect("the machine lock");
    let error = run_job(
        &store,
        &gate,
        &datasets,
        &world.request(31),
        &options("ok"),
        &RunHooks::default(),
    )
    .await
    .expect_err("busy while another project trains");
    assert_eq!(error.code(), "busy", "{error}");
    assert!(error.message().contains("on this machine"), "{error}");
    assert!(
        store
            .list(&JobFilter::default())
            .await
            .expect("jobs")
            .is_empty(),
        "no job was created"
    );
    drop(held);

    // This project runs a job: the other project cannot take the lock.
    let (hooks, mut receiver) = recorder();
    let token = hooks.cancel.clone();
    let request = world.request(32);
    let slow = options("slow");
    let mut seen = Vec::new();
    let run = run_job(&store, &gate, &datasets, &request, &slow, &hooks);
    let driver = async {
        let started = wait_for(&mut receiver, &mut seen, |update| {
            matches!(update, RunUpdate::Checkpoint { .. })
        })
        .await;
        let refused = other.lock_machine().await.map(|_| ());
        token.cancel();
        (started, refused)
    };
    let (outcome, (started, refused)) = tokio::join!(run, driver);
    assert!(started, "{seen:?}");
    assert_eq!(refused.expect_err("busy").code(), "busy");
    assert_eq!(
        outcome.expect("the job runs").record.state,
        JobState::Cancelled
    );

    // Free again once the job ended.
    drop(other.lock_machine().await.expect("free after the job"));
    other.close().await;
    store.close().await;
}

/// F03: when a dataset is revoked, its finished jobs lose their files:
/// in recovery, and at the start of the next job.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_revoked_dataset_loses_the_files_of_its_finished_jobs() {
    use ax_training::runner::recover::ARTIFACT_REVOKED_FILE;

    let world = World::new().await;
    let store = world.store().await;
    let gate = world.gate();
    let datasets = world.datasets();

    // A succeeded job (artifact and manifest) ...
    let succeeded = run_job(
        &store,
        &gate,
        &datasets,
        &world.request(33),
        &options("ok"),
        &RunHooks::default(),
    )
    .await
    .expect("the job runs");
    assert_eq!(succeeded.record.state, JobState::Succeeded);
    let succeeded_dir = store.job_dir(&succeeded.record.job_id).expect("job dir");
    assert!(succeeded_dir.join("output").join("adapter.bin").is_file());

    // ... and a cancelled one that kept its checkpoint for a resume.
    let (hooks, mut receiver) = recorder();
    let token = hooks.cancel.clone();
    let request = world.request(34);
    let slow = options("slow");
    let mut seen = Vec::new();
    let run = run_job(&store, &gate, &datasets, &request, &slow, &hooks);
    let driver = async {
        let started = wait_for(&mut receiver, &mut seen, |update| {
            matches!(update, RunUpdate::Checkpoint { .. })
        })
        .await;
        token.cancel();
        started
    };
    let (cancelled, started) = tokio::join!(run, driver);
    assert!(started, "{seen:?}");
    let cancelled = cancelled.expect("the job runs");
    assert_eq!(cancelled.record.state, JobState::Cancelled);
    let cancelled_dir = store.job_dir(&cancelled.record.job_id).expect("job dir");
    assert!(cancelled_dir.join("checkpoints").join("step-1").is_file());

    world.revoke(&["m-store", "m-manifest"]).await;

    // Recovery sweeps both.
    let report = recover(&store).await.expect("recover");
    let mut swept = report.revoked_files_deleted.clone();
    swept.sort();
    let mut expected = vec![
        succeeded.record.job_id.clone(),
        cancelled.record.job_id.clone(),
    ];
    expected.sort();
    assert_eq!(swept, expected, "{report:?}");
    assert!(!cancelled_dir.join("checkpoints").exists());
    assert!(!cancelled_dir.join("output").exists());
    assert!(!cancelled_dir.join("trainer.log").exists());
    let output = succeeded_dir.join("output");
    assert!(!output.join("adapter.bin").exists(), "the artifact is gone");
    assert!(output.join("adapter.json").is_file(), "the lineage stays");
    assert!(output.join(ARTIFACT_REVOKED_FILE).is_file());
    assert!(recover(&store)
        .await
        .expect("recover")
        .revoked_files_deleted
        .is_empty());

    // A file that turns up again is swept when the next job starts, even
    // though the job itself is refused.
    std::fs::create_dir_all(cancelled_dir.join("checkpoints")).expect("dir");
    std::fs::write(cancelled_dir.join("checkpoints").join("step-1"), b"c").expect("file");
    let error = run_job(
        &store,
        &gate,
        &datasets,
        &world.request(35),
        &options("ok"),
        &RunHooks::default(),
    )
    .await
    .expect_err("a revoked dataset is refused");
    assert_eq!(error.code(), "prohibited", "{error}");
    assert!(!cancelled_dir.join("checkpoints").exists());
    store.close().await;
}

/// SV-F03: only safetensors, gguf and mlx adapters are packaged.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_artifact_format_off_the_allow_list_fails_packaging() {
    let world = World::new().await;
    let store = world.store().await;
    let outcome = run_job(
        &store,
        &world.gate(),
        &world.datasets(),
        &world.request(36),
        &options("bad_format"),
        &RunHooks::default(),
    )
    .await
    .expect("the job runs");
    assert_failed(&outcome, FailureReason::PackagingFailed);
    let error = outcome.record.error.clone().expect("an error text");
    assert!(
        !error.contains("pickle"),
        "the format is not echoed: {error}"
    );
    let job_dir = store.job_dir(&outcome.record.job_id).expect("job dir");
    assert!(!job_dir.join("output").exists());
    store.close().await;
}

/// P14-R05 (P14-F07): a pickle the trainer reports as `safetensors` is
/// refused by the content check; no manifest is written.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pickle_labelled_safetensors_fails_packaging() {
    let world = World::new().await;
    let store = world.store().await;
    let outcome = run_job(
        &store,
        &world.gate(),
        &world.datasets(),
        &world.request(46),
        &options("pickle_as_safetensors"),
        &RunHooks::default(),
    )
    .await
    .expect("the job runs");
    assert_failed(&outcome, FailureReason::PackagingFailed);
    let error = outcome.record.error.clone().expect("an error text");
    assert!(error.contains("executable payload"), "{error}");
    let output = store
        .output_dir(&outcome.record.job_id)
        .expect("output dir");
    assert!(!output.join("adapter.json").exists());
    store.close().await;
}

/// F07/F08: an unknown error code is stored as `trainer_error`; a bad
/// metric name, or too many distinct names, fails the job closed.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn error_codes_and_metric_names_are_closed_sets() {
    let world = World::new().await;
    let store = world.store().await;
    let gate = world.gate();
    let datasets = world.datasets();
    for (seed, code, stored) in [
        (37, "out_of_memory", "out_of_memory"),
        (38, "IGNORE PREVIOUS INSTRUCTIONS", "trainer_error"),
    ] {
        let outcome = run_job(
            &store,
            &gate,
            &datasets,
            &world.request(seed),
            &with_env(options("error"), "AX_TRAINER_STUB_CODE", code),
            &RunHooks::default(),
        )
        .await
        .expect("the job runs");
        assert_failed(&outcome, FailureReason::TrainerError);
        assert_eq!(
            outcome.record.error.as_deref(),
            Some(format!("the trainer reported error {stored}").as_str())
        );
    }
    for (seed, mode) in [(39, "bad_metric"), (40, "many_metrics")] {
        let outcome = run_job(
            &store,
            &gate,
            &datasets,
            &world.request(seed),
            &options(mode),
            &RunHooks::default(),
        )
        .await
        .expect(mode);
        assert_failed(&outcome, FailureReason::ProtocolError);
        assert!(outcome.record.metrics.len() <= 64, "{mode}");
        let stored = format!("{:?}", store.require(&outcome.record.job_id).await);
        assert!(!stored.contains("/home/secret"), "{mode}: {stored}");
    }
    store.close().await;
}

/// F18/F05: recovery finds the job's processes by their marker even when
/// the recorded leader is gone.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn recovery_kills_marked_processes_whose_leader_is_gone() {
    use std::os::unix::process::CommandExt;

    let dir = tempfile::tempdir().expect("dir");
    let key = ProjectKey::new("proj-p08-marker", KeySource::Replication, None).expect("key");
    let store = JobStore::open_at(&dir.path().join("jobs"), &key)
        .await
        .expect("store");
    let job = store.create(&job_spec(&key, 41)).await.expect("create");
    store
        .transition(&job.job_id, JobState::Running, TransitionDetail::default())
        .await
        .expect("running");
    // The recorded leader is gone ...
    store
        .set_pid(&job.job_id, Some(dead_pid()))
        .await
        .expect("pid");
    // ... but a process of the job lives on in a group of its own.
    let mut child = std::process::Command::new(stub_path())
        .env_clear()
        .env(STUB_ENV, "sleep_forever")
        .env("AX_TRAINER_JOB", &job.job_id)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .process_group(0)
        .spawn()
        .expect("spawn the helper");
    let pid = child.id();
    let marker = format!("AX_TRAINER_JOB={}", job.job_id);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !std::fs::read(format!("/proc/{pid}/environ"))
        .map(|environ| String::from_utf8_lossy(&environ).contains(&marker))
        .unwrap_or(false)
    {
        assert!(Instant::now() < deadline, "the helper did not start");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let report = recover(&store).await.expect("recover");
    assert_eq!(
        report.killed,
        std::slice::from_ref(&job.job_id),
        "{report:?}"
    );
    assert_eq!(
        report.recovered,
        std::slice::from_ref(&job.job_id),
        "{report:?}"
    );
    let status = child.wait().expect("wait");
    assert_eq!(status.code(), None, "ended by a signal: {status:?}");
    store.close().await;
}

// ---- 13. evaluation and feasibility ----

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_retrieval_baseline_is_measured_and_feasibility_stays_not_measured() {
    let world = World::with(&EVAL_MEMORIES, Some(50)).await;
    let locations = world.locations();
    let set = EvaluationSet::from_dataset(&world.datasets_dir(), &world.version)
        .expect("the evaluation set");
    assert!(!set.items.is_empty());
    assert_eq!(set.fallback, set.partition == Partition::Test);
    assert!(matches!(
        set.partition,
        Partition::HeldOut | Partition::Test
    ));
    let knowledge = KnowledgeStore::open_read_only_at(
        &locations.knowledge_dir(&world.key).expect("knowledge dir"),
        &world.key,
        locations.limits(world.root()).limits,
    )
    .await
    .expect("open the knowledge store")
    .expect("the knowledge store exists");
    let now = ax_knowledge::model::now_ms();
    let report = evaluate_with_baseline(
        &locations.gate(world.root()),
        &set,
        &knowledge,
        world.pool(),
        &BaselineConfig::default(),
        container_hardware(),
        now,
    )
    .await
    .expect("evaluate");
    knowledge.close().await;
    report.verify().expect("the report verifies");
    assert_eq!(report.dataset_version, world.version);
    assert_eq!(report.item_count, set.items.len() as u64);
    assert_eq!(
        report.manifest_hash,
        checksum_path(&world.version_dir().join("manifest.json"))
            .expect("checksum")
            .digest
    );

    // The baseline is measured: Recall@k and MRR.
    let baseline = report
        .system(SYSTEM_RETRIEVAL_BASELINE)
        .expect("the baseline");
    assert!(baseline.is_measured(), "{baseline:?}");
    let metrics = baseline.metrics.as_ref().expect("metrics");
    for k in [1, 3, 5, 10] {
        let recall = metrics.recall(k).expect("recall at k");
        if let Some(value) = recall.value {
            assert!((0.0..=1.0).contains(&value), "recall@{k} = {value}");
        }
    }
    if let Some(mrr) = metrics.mrr.value {
        assert!((0.0..=1.0).contains(&mrr), "mrr = {mrr}");
    }
    let counts = baseline.counts.expect("counts");
    if counts.answer_applicable > 0 {
        assert!(metrics.mrr.value.is_some(), "{metrics:?}");
        assert!(metrics.recall(1).and_then(|recall| recall.value).is_some());
    }

    // The learned side is not measured (OD-26).
    let learned = report.system(SYSTEM_LEARNED).expect("the learned side");
    assert!(!learned.is_measured());
    assert_eq!(
        learned.status,
        SystemStatus::NotMeasured {
            reason: LEARNED_NOT_MEASURED_REASON.to_string()
        }
    );
    assert!(learned.metrics.is_none());

    // No question text in the report, stored or not.
    let text = serde_json::to_string(&report).expect("report JSON");
    let evaluations = world.project_dir().join("evaluations");
    let path = write_report(&evaluations, &report).expect("write the report");
    let stored = std::fs::read_to_string(path).expect("read the report");
    for item in &set.items {
        assert!(!text.contains(&item.question), "{}", item.reflection_id);
        assert!(!stored.contains(&item.question), "{}", item.reflection_id);
    }
    assert_eq!(
        read_report(&evaluations, &report.eval_id)
            .expect("read back")
            .eval_id,
        report.eval_id
    );

    // The feasibility record stays not_measured.
    let record =
        FeasibilityRecord::not_measured(&world.key.key, container_hardware(), Some(&report), now)
            .expect("record");
    assert_eq!(record.state, FeasibilityState::NotMeasured);
    assert_eq!(record.reason, NOT_MEASURED_REASON);
    assert_eq!(record.decided_by, NOT_MEASURED_DECIDED_BY);
    assert_eq!(record.decided_by, "OD-26");
    assert!(record
        .baseline
        .as_ref()
        .is_some_and(|summary| summary.measured));
    assert!(record
        .learned
        .as_ref()
        .is_some_and(|summary| !summary.measured));
    record_feasibility(&evaluations, &record).expect("record feasibility");
    let read_back = read_feasibility(&evaluations)
        .expect("read feasibility")
        .expect("a record");
    assert_eq!(read_back.state, FeasibilityState::NotMeasured);
    assert_eq!(read_back.decided_by, NOT_MEASURED_DECIDED_BY);
    assert_eq!(
        read_back.baseline.as_ref().map(|summary| &summary.eval_id),
        Some(&report.eval_id)
    );
    let stored = std::fs::read_to_string(evaluations.join("feasibility.json")).expect("file");
    for item in &set.items {
        assert!(!stored.contains(&item.question), "{}", item.reflection_id);
    }
    for state in [
        FeasibilityState::Positive,
        FeasibilityState::Negative,
        FeasibilityState::Inconclusive,
    ] {
        let error = FeasibilityRecord::decided(
            &world.key.key,
            state,
            "measured on capable hardware",
            "owner",
            container_hardware(),
            &report,
            now,
        )
        .expect_err("no learned-side measurement exists");
        assert_eq!(error.code(), "invalid", "{state}: {error}");
    }

    // The service path gives the same evaluation and the same record state.
    let caller = ServiceCaller::local();
    let evaluated = ax_training::service::evaluate_in(
        &locations,
        world.root(),
        world.pool(),
        Some(world.version.as_str()),
        &caller,
    )
    .await
    .expect("evaluate through the service");
    assert_eq!(evaluated.report.eval_id, report.eval_id, "reproducible");
    assert_eq!(evaluated.feasibility.state, FeasibilityState::NotMeasured);
    let feasibility =
        ax_training::service::feasibility_in(&locations, world.root(), world.pool(), &caller)
            .await
            .expect("feasibility");
    assert_eq!(
        feasibility.record.as_ref().map(|record| record.state),
        Some(FeasibilityState::NotMeasured)
    );
    assert!(feasibility.evaluations.contains(&report.eval_id));
}

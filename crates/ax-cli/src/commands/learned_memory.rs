//! `ax learned-memory`: knowledge derived from the project's confirmed
//! memories and approved spec and plan revisions (AX-SPEC-INTELLIGENCE-001
//! P06). The same service (`ax_knowledge::service`) backs the
//! `ax_learned_memory` MCP tool, so both answer the same way.
//!
//! Off by default: the machine enables `memoryProviders` and
//! `memoryProviders.providers.learned` in `~/.ax/config.json`, and a project
//! may only switch it off. While off only `status` and `hardware` work; every
//! other subcommand fails with `prohibited` (exit 8). Output names ids,
//! states and counts; statement text appears only in `show` of a record the
//! caller may read and in the JSON of `list` (P13, the same answer as the
//! `ax_learned_memory` `list` action), and never for an invalidated or
//! quarantined record.
//!
//! `dataset` (P07) lists, builds, validates and shows reflection datasets:
//! question and answer items generated from verified knowledge records by
//! local templates (no model, no network), kept under
//! `~/.ax/learned-memory/<project>/datasets/`. `show --items N` is the only
//! output with question and answer text.
//!
//! `hardware`, `train`, `evaluate` and `feasibility` (P08, under owner
//! decision OD-26) call `ax_training::service`. Training is optional and
//! off by default: it needs learned memory, `learnedMemory.training.enabled`
//! and an external trainer command in the machine config, and produces a
//! draft adapter that nothing activates. `evaluate` runs the retrieval
//! baseline on a dataset's held-out items and records the feasibility gate
//! as `not_measured` (no learned model is measured). The trainer's own error
//! text is never printed. `--allow-unsupported-hardware` is an operator
//! override of this local CLI only; no MCP action accepts it.
//!
//! `affected <source-id>` and `sweep [--dry-run]` (P14 decision 4) are the
//! deletion contract's lineage read (ids only) and run (counts; the model
//! step is deferred). `train` and its dry run are refused on a Replica and
//! while the replication role cannot be read (P14 decision 10).
//!
//! The local CLI calls as [`ServiceCaller::local`], without a principal:
//! ax records no memory author, so there is no local identity to carry, and
//! a record derived from a private memory is shown to nobody until per-user
//! memory ACLs arrive (P14). `status` counts such records as hidden.

use std::path::Path;

use ax_knowledge::service::{self, ServiceCaller};
use ax_knowledge::{ConflictState, KnowledgeError, KnowledgeStatus, KnowledgeType, RunOptions};
use ax_mcp::tools::{refuse_training_on_replica, ErrorCode, TrainingAdapterStep};
use ax_training::service as training;
use ax_training::{CancelToken, RunHooks, RunObserver, RunUpdate, TrainingError};
use clap::Subcommand;
use serde::Serialize;

use super::resolve_project_root;

/// The `unsupported` answer to an `ax learned-memory` operation that is not
/// built: a deferred one (`ax_capability::DEFERRED_OPERATIONS`) or an
/// unsupported one (`ax_capability::UNSUPPORTED_OPERATIONS`, `doctor`), for
/// the command line `args` (`args[0]` is the program). `None` for any other
/// command line.
///
/// The words are no clap subcommand (P12 decision 3), so clap would call
/// them a usage error (exit 2); `main` asks this first when parsing fails
/// and exits 3 with the message instead (P12-R06 F2). Flags before
/// `learned-memory` and before the operation words are skipped
/// (`ax --json learned-memory query`, P12-SV-F03); a help or version flag
/// there keeps clap's own answer. The words up to the next flag are
/// matched: two words (`models list`) before one (`query`).
pub fn deferred_message(args: &[String]) -> Option<String> {
    let asks_help = |word: &str| matches!(word, "-h" | "--help" | "-V" | "--version");
    let mut rest = args.iter().skip(1).map(String::as_str);
    loop {
        let word = rest.next()?;
        if asks_help(word) {
            return None;
        }
        if word.starts_with('-') {
            continue;
        }
        if word != "learned-memory" {
            return None;
        }
        break;
    }
    let mut words: Vec<&str> = Vec::new();
    for word in rest {
        if word.starts_with('-') {
            if !words.is_empty() {
                break;
            }
            if asks_help(word) {
                return None;
            }
            continue;
        }
        words.push(word);
        if words.len() == 2 {
            break;
        }
    }
    (1..=words.len()).rev().find_map(|n| {
        let phrase = format!("learned-memory {}", words[..n].join(" "));
        ax_mcp::capabilities::refused_by_cli(&phrase)
    })
}

#[derive(Subcommand)]
pub enum LearnedMemoryCommand {
    /// On or off, the limits in force and the store's counts (works while off)
    Status {
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Derive or refresh knowledge records from the project's sources
    Consolidate {
        /// Report what would change without writing anything
        #[arg(long)]
        dry_run: bool,
        /// Recompute every record from its sources (for example after resolving conflicts)
        #[arg(long)]
        refresh_all: bool,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// One record with its lineage, conflicts and near-duplicates
    Show {
        /// The knowledge id (knw_...)
        knowledge_id: String,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// One page of the records you may read, in id order; pass the page's `next` as --after for the next one
    List {
        /// Only records in this status: active, stale, conflicted, invalidated or quarantined
        #[arg(long)]
        status: Option<String>,
        /// Only records of this knowledge type (for example decision)
        #[arg(long = "type", value_name = "TYPE")]
        knowledge_type: Option<String>,
        /// Only records after this knowledge id (the `next` of the previous page)
        #[arg(long)]
        after: Option<String>,
        /// Records per page (default 50, at most 200)
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
        limit: Option<u32>,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Contradictions between records, waiting for a person; `resolve` records a decision
    Conflicts {
        #[command(subcommand)]
        action: Option<ConflictsAction>,
        /// open or resolved; omit for both
        #[arg(long)]
        state: Option<String>,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Reflection datasets generated from the knowledge records: list, build, validate, show
    Dataset {
        #[command(subcommand)]
        action: DatasetAction,
    },
    /// This machine's hardware, training support and why training is off (works while off)
    Hardware {
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Train a draft adapter with the machine's external trainer (off by default); `status` and `cancel` follow a job
    Train {
        #[command(subcommand)]
        action: Option<TrainAction>,
        /// The dataset version (ds_...); default the newest built dataset
        #[arg(long)]
        dataset: Option<String>,
        /// A base model id from learnedMemory.training.baseModels; default the only one configured
        #[arg(long)]
        model: Option<String>,
        /// Training seed (default 0); part of the job id
        #[arg(long, default_value_t = 0)]
        seed: u64,
        /// A hyperparameter as NAME=VALUE (VALUE is JSON when it parses, else text); repeatable
        #[arg(long = "param", value_name = "NAME=VALUE")]
        params: Vec<String>,
        /// Run every check and print the request the trainer would get, without starting it
        #[arg(long)]
        dry_run: bool,
        /// Operator override: run although the hardware report says the method is unsupported
        #[arg(long)]
        allow_unsupported_hardware: bool,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Evaluate a dataset's held-out items with the retrieval baseline and record the feasibility gate
    Evaluate {
        /// The dataset version (ds_...); default the newest built dataset
        #[arg(long)]
        dataset: Option<String>,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// The recorded feasibility gate (not_measured until a learned model is measured)
    Feasibility {
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// The ids of the records, reflections, datasets and draft adapters that depend on one source (never text)
    Affected {
        /// The source as <kind>:<id> (memory, spec_revision, plan_revision, code_relationship or session_outcome)
        source_id: String,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Apply the deletion contract: consolidate, revoke datasets and mark their draft adapters, purge past retention, VACUUM
    Sweep {
        /// Report what would change without writing anything
        #[arg(long)]
        dry_run: bool,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
}

#[derive(Subcommand)]
pub enum TrainAction {
    /// The project's training jobs, or one job with its events
    Status {
        /// A job id (job_...); omit to list the jobs
        job: Option<String>,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Cancel a queued or running job (the trainer gets a grace period, then is stopped)
    Cancel {
        /// The job id (job_...)
        job: String,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
}

#[derive(Subcommand)]
pub enum DatasetAction {
    /// Every dataset with its state (built or revoked) and counts
    List {
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Build a dataset from the current knowledge records (local templates, no model)
    Build {
        /// Report what would be built without writing anything
        #[arg(long)]
        dry_run: bool,
        /// Generation and partition seed (default 0); the same inputs and seed give the same dataset
        #[arg(long)]
        seed: Option<u64>,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Re-verify a dataset: manifest hash, items, reflections and evidence
    Validate {
        /// The dataset version (ds_...)
        dataset_version: String,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// One dataset: state, manifest summary and quality report
    Show {
        /// The dataset version (ds_...)
        dataset_version: String,
        /// Also show up to this many items with their question and answer (at most 200)
        #[arg(long, default_value_t = 0)]
        items: u32,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
}

#[derive(Subcommand)]
pub enum ConflictsAction {
    /// Record how a conflict was decided, then recompute the records' eligibility
    Resolve {
        conflict_id: String,
        /// What was decided (at most 2000 characters)
        #[arg(long)]
        resolution: String,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
}

/// A training error as a coded CLI error: the training layer uses the
/// knowledge layer's codes (`revoked` is `prohibited`,
/// `TrainingError::surface_code`).
fn training_error(error: TrainingError) -> String {
    match ErrorCode::from_knowledge_code(error.surface_code()) {
        Some(code) => crate::coded_error(code, error),
        None => error.to_string(),
    }
}

/// A knowledge error as a coded CLI error: the exit status follows the
/// ADR-002 taxonomy (`ErrorCode::from_knowledge_code`).
fn knowledge_error(error: KnowledgeError) -> String {
    match ErrorCode::from_knowledge_code(error.code()) {
        Some(code) => crate::coded_error(code, error),
        None => error.to_string(),
    }
}

fn print<T: Serialize>(json: bool, value: &T, text: impl FnOnce() -> String) -> Result<(), String> {
    if json {
        let rendered = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
        println!("{rendered}");
    } else {
        println!("{}", text());
    }
    Ok(())
}

/// The project database for an action other than `status`. When the project
/// cannot be opened the gate still answers first, so learned memory that is
/// off reads as `prohibited` everywhere.
async fn open_project(root: &Path) -> Result<ax_core::Ax, String> {
    match ax_core::Ax::open(root).await {
        Ok(ax) => Ok(ax),
        Err(error) => {
            ax_knowledge::gate(root)
                .require()
                .map_err(knowledge_error)?;
            Err(crate::coded_error(ErrorCode::Unavailable, error))
        }
    }
}

pub async fn run(command: LearnedMemoryCommand) -> Result<(), String> {
    let root = resolve_project_root(None);
    let caller = ServiceCaller::local();
    match command {
        LearnedMemoryCommand::Status { json } => {
            let ax = ax_core::Ax::open(&root).await.ok();
            let report = service::status(&root, ax.as_ref().map(|ax| ax.db_pool()), &caller)
                .await
                .map_err(knowledge_error)?;
            print(json, &report, || status_text(&report))
        }
        LearnedMemoryCommand::Consolidate {
            dry_run,
            refresh_all,
            json,
        } => {
            let ax = open_project(&root).await?;
            let options = RunOptions {
                dry_run,
                refresh_all,
                ..RunOptions::default()
            };
            let result = service::consolidate(&root, ax.db_pool(), options, &caller)
                .await
                .map_err(knowledge_error)?;
            print(json, &result, || consolidate_text(&result))
        }
        LearnedMemoryCommand::Show { knowledge_id, json } => {
            let ax = open_project(&root).await?;
            let shown = service::show(&root, ax.db_pool(), &knowledge_id, &caller)
                .await
                .map_err(knowledge_error)?;
            print(json, &shown, || show_text(&shown))
        }
        LearnedMemoryCommand::List {
            status,
            knowledge_type,
            after,
            limit,
            json,
        } => {
            let options = list_options(status, knowledge_type, after, limit)?;
            let ax = open_project(&root).await?;
            let page = service::list(&root, ax.db_pool(), &options, &caller)
                .await
                .map_err(knowledge_error)?;
            print(json, &page, || list_text(&page))
        }
        LearnedMemoryCommand::Conflicts {
            action:
                Some(ConflictsAction::Resolve {
                    conflict_id,
                    resolution,
                    json,
                }),
            ..
        } => {
            let ax = open_project(&root).await?;
            let resolved =
                service::resolve_conflict(&root, ax.db_pool(), &conflict_id, &resolution, &caller)
                    .await
                    .map_err(knowledge_error)?;
            print(json, &resolved, || {
                match &resolved.refresh_error {
                None => format!(
                    "conflict {} resolved; records refreshed",
                    resolved.conflict.conflict_id
                ),
                Some(error) => format!(
                    "conflict {} resolved; the refresh did not run ({error}): run `ax learned-memory consolidate --refresh-all` later",
                    resolved.conflict.conflict_id
                ),
            }
            })
        }
        LearnedMemoryCommand::Conflicts {
            action: None,
            state,
            json,
        } => {
            let state = match state.as_deref() {
                None => None,
                Some(name) => Some(ConflictState::parse(name).ok_or_else(|| {
                    crate::coded_error(ErrorCode::Invalid, "--state must be open or resolved")
                })?),
            };
            let ax = open_project(&root).await?;
            let listed = service::conflicts(&root, ax.db_pool(), state, &caller)
                .await
                .map_err(knowledge_error)?;
            print(json, &listed, || {
                let mut out = format!("{} conflicts", listed.conflicts.len());
                for conflict in &listed.conflicts {
                    out.push_str(&format!(
                        "\n  {}  {}  {} <> {}  {}",
                        conflict.conflict_id,
                        conflict.state,
                        conflict.knowledge_a,
                        conflict.knowledge_b,
                        conflict.reason
                    ));
                }
                out
            })
        }
        LearnedMemoryCommand::Dataset { action } => run_dataset(&root, &caller, action).await,
        LearnedMemoryCommand::Hardware { json } => {
            let report = training::hardware(&root).await.map_err(training_error)?;
            print(json, &report, || hardware_text(&report))
        }
        LearnedMemoryCommand::Train {
            action: Some(action),
            ..
        } => run_train_action(&root, &caller, action).await,
        LearnedMemoryCommand::Train {
            action: None,
            dataset,
            model,
            seed,
            params,
            dry_run,
            allow_unsupported_hardware,
            json,
        } => {
            let input = training::TrainInput {
                dataset_version: dataset,
                base_model_id: model,
                hyperparameters: training::parse_hyperparameters(&params)
                    .map_err(training_error)?,
                seed,
            };
            run_train(
                &root,
                &caller,
                &input,
                dry_run,
                allow_unsupported_hardware,
                json,
            )
            .await
        }
        LearnedMemoryCommand::Evaluate { dataset, json } => {
            let ax = open_project(&root).await?;
            let result = training::evaluate(&root, ax.db_pool(), dataset.as_deref(), &caller)
                .await
                .map_err(training_error)?;
            print(json, &result, || evaluate_text(&result))
        }
        LearnedMemoryCommand::Feasibility { json } => {
            let ax = open_project(&root).await?;
            let result = training::feasibility(&root, ax.db_pool(), &caller)
                .await
                .map_err(training_error)?;
            print(json, &result, || feasibility_text(&result))
        }
        LearnedMemoryCommand::Affected { source_id, json } => {
            let ax = open_project(&root).await?;
            let step = TrainingAdapterStep::current();
            let found = service::affected(&root, ax.db_pool(), &source_id, Some(&step), &caller)
                .await
                .map_err(knowledge_error)?;
            print(json, &found, || affected_text(&found))
        }
        LearnedMemoryCommand::Sweep { dry_run, json } => {
            let ax = open_project(&root).await?;
            let step = TrainingAdapterStep::current();
            let swept = service::sweep(&root, ax.db_pool(), dry_run, Some(&step), &caller)
                .await
                .map_err(knowledge_error)?;
            print(json, &swept, || sweep_text(&swept))
        }
    }
}

/// `affected`: per kind the count and the ids (ids only, never text).
fn affected_text(found: &service::AffectedResult) -> String {
    let mut out = format!("{} depends on:", found.source_id);
    for (kind, ids) in [
        ("records", found.records.as_slice()),
        ("reflections", found.reflections.as_slice()),
        ("datasets", found.datasets.as_slice()),
        ("draft adapters", found.adapters.as_slice()),
    ] {
        out.push_str(&format!("\n  {kind}: {}", ids.len()));
        for id in ids {
            out.push_str(&format!("\n    {id}"));
        }
    }
    if !found.adapters_checked {
        out.push_str("\n  draft adapters were not checked");
    }
    out
}

/// `sweep`: the counts of each step and the deferred model step.
fn sweep_text(swept: &service::SweepResult) -> String {
    let mut out = String::from(if swept.dry_run {
        "dry run: nothing was written"
    } else {
        "swept"
    });
    if let Some(note) = &swept.note {
        out.push_str(&format!("\n  {note}"));
    }
    if let Some(run) = &swept.consolidate {
        out.push_str(&format!(
            "\n  consolidate: {} invalidated, {} quarantined, {} purged after retention",
            run.invalidated, run.quarantined, run.purged
        ));
    }
    if let Some(regeneration) = &swept.regeneration {
        out.push_str(&format!(
            "\n  datasets: {} reflections invalidated, {} datasets revoked, {} item folders deleted, {} reflections purged",
            regeneration.reflections_invalidated,
            regeneration.datasets_revoked.len(),
            swept.revoked_items_deleted,
            swept.reflections_purged
        ));
        for version in &regeneration.datasets_revoked {
            out.push_str(&format!("\n    revoked {version}"));
        }
    }
    if let Some(adapters) = &swept.adapters {
        out.push_str(&format!(
            "\n  adapters: {} marked revoked, {} already revoked, {} unreadable",
            adapters.revoked.len(),
            adapters.already_revoked,
            adapters.unreadable
        ));
    }
    out.push_str(&format!(
        "\n  records purged after retention: {}",
        swept.records_purged
    ));
    if let Some(vacuum) = &swept.vacuum {
        out.push_str(&format!(
            "\n  vacuum: knowledge store {} -> {} bytes",
            vacuum.knowledge.bytes_before, vacuum.knowledge.bytes_after
        ));
        if let Some(reflections) = &vacuum.reflections {
            out.push_str(&format!(
                ", reflections store {} -> {} bytes",
                reflections.bytes_before, reflections.bytes_after
            ));
        }
    }
    out.push_str(&format!("\n  model: {}", swept.model));
    out
}

/// `train` without a subcommand: a dry run, or a job run to its end in
/// this process (Ctrl-C cancels it gracefully). A job that does not
/// succeed exits `unavailable`.
async fn run_train(
    root: &Path,
    caller: &ServiceCaller,
    input: &training::TrainInput,
    dry_run: bool,
    allow_unsupported_hardware: bool,
    json: bool,
) -> Result<(), String> {
    // P14 decision 10: no training on a Replica, nor while the role cannot
    // be read; the dry run included.
    refuse_training_on_replica().await.map_err(training_error)?;
    let ax = open_project(root).await?;
    if dry_run {
        let plan = training::train_plan(
            root,
            ax.db_pool(),
            input,
            allow_unsupported_hardware,
            caller,
        )
        .await
        .map_err(training_error)?;
        print(json, &plan, || train_plan_text(&plan))?;
        return match &plan.refused {
            None => Ok(()),
            Some(reason) if reason.starts_with(ax_training::runner::UNSUPPORTED_HARDWARE) => {
                Err(crate::coded_error(ErrorCode::Prohibited, reason))
            }
            Some(reason) => Err(crate::coded_error(ErrorCode::Invalid, reason)),
        };
    }
    let hooks = train_hooks(json);
    let watcher = {
        let token = hooks.cancel.clone();
        tokio::spawn(async move {
            if tokio::signal::ctrl_c().await.is_ok() {
                token.cancel();
            }
        })
    };
    let outcome = training::train(
        root,
        ax.db_pool(),
        input,
        allow_unsupported_hardware,
        &hooks,
        caller,
    )
    .await;
    watcher.abort();
    let outcome = outcome.map_err(training_error)?;
    print(json, &outcome, || train_outcome_text(&outcome))?;
    match outcome.record.state {
        ax_training::JobState::Succeeded => Ok(()),
        state => Err(crate::coded_error(
            ErrorCode::Unavailable,
            format!("job {} ended {state}", outcome.record.job_id),
        )),
    }
}

async fn run_train_action(
    root: &Path,
    caller: &ServiceCaller,
    action: TrainAction,
) -> Result<(), String> {
    match action {
        TrainAction::Status { job, json } => {
            let ax = open_project(root).await?;
            let status = training::train_status(root, ax.db_pool(), job.as_deref(), caller)
                .await
                .map_err(training_error)?;
            print(json, &status, || train_status_text(&status))
        }
        TrainAction::Cancel { job, json } => {
            let ax = open_project(root).await?;
            let cancelled = training::train_cancel(root, ax.db_pool(), &job, caller)
                .await
                .map_err(training_error)?;
            print(json, &cancelled, || {
                let mut out = format!("{}: {}", cancelled.record.job_id, cancelled.record.state);
                if cancelled.runner_alive {
                    out.push_str(
                        "\n  the running trainer gets the cancel line and its grace period, then is stopped",
                    );
                }
                if cancelled.killed {
                    out.push_str("\n  the orphaned trainer was stopped");
                }
                out
            })
        }
    }
}

/// Progress lines on stderr while a job runs (not with `--json`), and the
/// cancel token Ctrl-C fires. Ids and numbers only.
fn train_hooks(json: bool) -> RunHooks {
    let observer: Option<RunObserver> = if json {
        None
    } else {
        Some(std::sync::Arc::new(|update: &RunUpdate| {
            eprintln!("{}", run_update_text(update));
        }))
    };
    RunHooks {
        cancel: CancelToken::new(),
        observer,
    }
}

fn run_update_text(update: &RunUpdate) -> String {
    match update {
        RunUpdate::Queued { job_id, attempt } => format!("queued {job_id} (attempt {attempt})"),
        RunUpdate::Started {
            job_id,
            resume_from,
            ..
        } => match resume_from {
            Some(checkpoint) => format!("started {job_id}, resuming from {checkpoint}"),
            None => format!("started {job_id}"),
        },
        RunUpdate::Hello {
            runtime,
            runtime_version,
        } => format!("trainer: {runtime} {runtime_version}"),
        RunUpdate::Progress { step, total } => match total {
            Some(total) => format!("step {step}/{total}"),
            None => format!("step {step}"),
        },
        RunUpdate::Checkpoint { step } => format!("checkpoint at step {step}"),
        RunUpdate::Metric { name, value } => format!("{name} = {value}"),
        RunUpdate::Cancelling => "cancelling".to_string(),
        RunUpdate::Finished { state, .. } => format!("finished: {state}"),
    }
}

fn job_line(job: &ax_training::JobRecord) -> String {
    let mut out = format!(
        "{}  {}  attempt {}  dataset {}  model {}  seed {}",
        job.job_id, job.state, job.attempt, job.dataset_version, job.base_model_id, job.seed
    );
    if let Some(step) = job.progress_step {
        match job.progress_total {
            Some(total) => out.push_str(&format!("  step {step}/{total}")),
            None => out.push_str(&format!("  step {step}")),
        }
    }
    if let Some(reason) = job.failure_reason {
        out.push_str(&format!("  failed: {reason}"));
    }
    if let Some(adapter) = &job.adapter_id {
        out.push_str(&format!("  adapter {adapter} (draft)"));
    }
    out
}

fn hardware_text(report: &training::HardwareResult) -> String {
    let mut out = format!(
        "training: {}",
        if report.training_enabled { "on" } else { "off" }
    );
    if let Some(reason) = &report.training_off_reason {
        out.push_str(&format!("\n  {reason}"));
    }
    let hardware = &report.hardware;
    out.push_str(&format!(
        "\n{} {}, {} cores, memory {}",
        hardware.os,
        hardware.arch,
        hardware.cpu_cores,
        hardware
            .total_memory_mb
            .map(|mb| format!("{mb} MiB"))
            .unwrap_or_else(|| "unknown".into())
    ));
    if hardware.apple_silicon {
        out.push_str("\n  Apple Silicon (unified memory)");
    }
    if hardware.nvidia_gpus.is_empty() {
        out.push_str(if hardware.nvidia_smi_found {
            "\n  NVIDIA: no GPU reported"
        } else {
            "\n  NVIDIA: nvidia-smi not found"
        });
    }
    for gpu in &hardware.nvidia_gpus {
        out.push_str(&format!("\n  NVIDIA {} ({} MiB)", gpu.name, gpu.memory_mb));
    }
    for note in &hardware.notes {
        out.push_str(&format!("\n  note: {note}"));
    }
    for method in &report.support {
        if method.state.is_supported() {
            out.push_str(&format!("\n{}: supported", method.method));
        } else {
            out.push_str(&format!(
                "\n{}: unsupported: {}",
                method.method,
                method.state.reason()
            ));
        }
    }
    let limits = &report.limits;
    out.push_str(&format!(
        "\nlimits: memory {} MiB, wall time {} s, output {} bytes, {} job at a time, cancel grace {} s",
        limits.max_memory_mb,
        limits.max_wall_seconds,
        limits.max_output_bytes,
        limits.max_parallel_jobs,
        limits.cancel_grace_seconds
    ));
    if report.base_models.is_empty() {
        out.push_str("\nbase models: none configured");
    } else {
        out.push_str(&format!("\nbase models: {}", report.base_models.join(", ")));
    }
    for warning in &report.warnings {
        out.push_str(&format!("\nwarning: {warning}"));
    }
    out
}

fn train_status_text(status: &training::TrainStatusResult) -> String {
    let mut out = format!(
        "training: {}",
        if status.training_enabled { "on" } else { "off" }
    );
    if let Some(reason) = &status.training_off_reason {
        out.push_str(&format!("\n  {reason}"));
    }
    out.push_str(&format!("\n{} jobs", status.jobs.len()));
    for job in &status.jobs {
        out.push_str(&format!("\n  {}", job_line(job)));
        if let Some(error) = &job.error {
            out.push_str(&format!("\n    {error}"));
        }
        if !job.metrics.is_empty() {
            let metrics: Vec<String> = job
                .metrics
                .iter()
                .map(|(name, value)| format!("{name} {value}"))
                .collect();
            out.push_str(&format!("\n    metrics: {}", metrics.join(", ")));
        }
    }
    if status.events_omitted > 0 {
        out.push_str(&format!(
            "\n  {} older events not shown",
            status.events_omitted
        ));
    }
    for event in &status.events {
        out.push_str(&format!(
            "\n  {}  attempt {}  {}",
            ax_knowledge::model::iso_from_ms(event.at_ms),
            event.attempt,
            event.kind
        ));
        if let (Some(from), Some(to)) = (event.from_state, event.to_state) {
            out.push_str(&format!("  {from} -> {to}"));
        }
    }
    out
}

fn train_plan_text(plan: &training::TrainPlan) -> String {
    let mut out = format!("dry run: job {}", plan.job_id);
    if let Some(state) = plan.existing_state {
        out.push_str(&format!(" (exists: {state})"));
    }
    match &plan.refused {
        Some(reason) => out.push_str(&format!("\nwould be refused: {reason}")),
        None => out.push_str("\nwould start the trainer with this request (not started):"),
    }
    if plan.hardware_overridden {
        out.push_str(&format!(
            "\nwarning: unsupported hardware, overridden: {}",
            plan.support.state.reason()
        ));
    }
    out.push_str(&format!("\ndataset: {}", plan.dataset.summary()));
    match serde_json::to_string_pretty(&plan.request) {
        Ok(request) => out.push_str(&format!("\n{request}")),
        Err(error) => out.push_str(&format!("\nrequest: {error}")),
    }
    for warning in &plan.warnings {
        out.push_str(&format!("\nwarning: {warning}"));
    }
    out
}

fn train_outcome_text(outcome: &ax_training::JobOutcome) -> String {
    let mut out = job_line(&outcome.record);
    if let Some(error) = &outcome.record.error {
        out.push_str(&format!("\n  {error}"));
    }
    if let Some(adapter) = &outcome.adapter {
        out.push_str(&format!(
            "\n  draft adapter {} (never activated; nothing reads it for inference)",
            adapter.adapter_id
        ));
    }
    if outcome.hardware_overridden {
        out.push_str(&format!(
            "\n  ran on unsupported hardware (override): {}",
            outcome.support.state.reason()
        ));
    }
    if let Some(checkpoint) = &outcome.resumed_from {
        out.push_str(&format!("\n  resumed from {checkpoint}"));
    }
    out.push_str(&format!(
        "\n  cost: {:.1} CPU s, {:.1} wall s",
        outcome.record.cpu_seconds, outcome.record.wall_seconds
    ));
    for warning in &outcome.warnings {
        out.push_str(&format!("\nwarning: {warning}"));
    }
    out
}

fn summary_text(summary: &ax_training::evaluation::SystemSummary) -> String {
    if !summary.measured {
        return format!(
            "{}: not measured ({})",
            summary.system,
            summary.reason.as_deref().unwrap_or("no reason recorded")
        );
    }
    let value = |value: Option<f64>| {
        value
            .map(|v| format!("{v:.3}"))
            .unwrap_or_else(|| "n/a".into())
    };
    let recall: Vec<String> = summary
        .recall_at_k
        .iter()
        .map(|recall| format!("R@{} {}", recall.k, value(recall.value)))
        .collect();
    format!(
        "{}: {}, MRR {}, evidence coverage {}, abstention P {} R {}, latency P50 {} ms",
        summary.system,
        recall.join(", "),
        value(summary.mrr),
        value(summary.evidence_coverage),
        value(summary.abstention_precision),
        value(summary.abstention_recall),
        value(summary.latency_p50_ms)
    )
}

fn feasibility_record_text(record: &ax_training::FeasibilityRecord) -> String {
    let mut out = format!(
        "feasibility: {} ({}; decided by {}, {})",
        record.state, record.reason, record.decided_by, record.evaluated_at
    );
    for summary in [&record.baseline, &record.learned].into_iter().flatten() {
        out.push_str(&format!("\n  {}", summary_text(summary)));
    }
    out
}

fn evaluate_text(result: &training::EvaluateResult) -> String {
    let report = &result.report;
    let mut out = format!(
        "evaluation {} of {}: {} {} items{}",
        report.eval_id,
        report.dataset_version,
        report.item_count,
        report.set_partition,
        if report.set_fallback {
            " (no held-out items; test used)"
        } else {
            ""
        }
    );
    out.push_str(&format!(
        "\n{}",
        feasibility_record_text(&result.feasibility)
    ));
    for note in &report.nondeterminism {
        out.push_str(&format!("\n  not deterministic: {note}"));
    }
    if let Some(path) = &result.report_path {
        out.push_str(&format!("\nreport: {path}"));
    }
    out
}

fn feasibility_text(result: &training::FeasibilityResult) -> String {
    let mut out = match &result.record {
        Some(record) => feasibility_record_text(record),
        None => "feasibility: no record".to_string(),
    };
    if let Some(note) = &result.note {
        out.push_str(&format!("\n{note}"));
    }
    out.push_str(&format!(
        "\n{} evaluations stored",
        result.evaluations.len()
    ));
    out
}

async fn run_dataset(
    root: &Path,
    caller: &ServiceCaller,
    action: DatasetAction,
) -> Result<(), String> {
    match action {
        DatasetAction::List { json } => {
            let ax = open_project(root).await?;
            let listed = service::dataset_list(root, ax.db_pool(), caller)
                .await
                .map_err(knowledge_error)?;
            print(json, &listed, || dataset_list_text(&listed))
        }
        DatasetAction::Build {
            dry_run,
            seed,
            json,
        } => {
            let ax = open_project(root).await?;
            let built = service::dataset_build(root, ax.db_pool(), seed, dry_run, caller)
                .await
                .map_err(knowledge_error)?;
            print(json, &built, || dataset_build_text(&built))
        }
        DatasetAction::Validate {
            dataset_version,
            json,
        } => {
            let ax = open_project(root).await?;
            let checked = service::dataset_validate(root, ax.db_pool(), &dataset_version, caller)
                .await
                .map_err(knowledge_error)?;
            print(json, &checked, || dataset_validate_text(&checked))?;
            if checked.ok {
                Ok(())
            } else {
                Err(crate::coded_error(
                    ErrorCode::Invalid,
                    format!("dataset {dataset_version} does not validate"),
                ))
            }
        }
        DatasetAction::Show {
            dataset_version,
            items,
            json,
        } => {
            let ax = open_project(root).await?;
            let shown = service::dataset_show(root, ax.db_pool(), &dataset_version, items, caller)
                .await
                .map_err(knowledge_error)?;
            print(json, &shown, || dataset_show_text(&shown))
        }
    }
}

/// `{category: {partition: n}}` as `partition n, ...` totals.
fn partition_totals(
    counts: &std::collections::BTreeMap<String, std::collections::BTreeMap<String, u64>>,
) -> String {
    let mut totals: std::collections::BTreeMap<&str, u64> = std::collections::BTreeMap::new();
    for partitions in counts.values() {
        for (partition, count) in partitions {
            *totals.entry(partition.as_str()).or_insert(0) += count;
        }
    }
    if totals.is_empty() {
        return "no items".into();
    }
    totals
        .iter()
        .map(|(partition, count)| format!("{partition} {count}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn dataset_list_text(listed: &ax_knowledge::DatasetListResult) -> String {
    let mut out = format!("{} datasets", listed.datasets.len());
    for entry in &listed.datasets {
        out.push_str(&format!(
            "\n  {}  {}  {} items ({})",
            entry.dataset_version,
            entry.state,
            entry.item_count,
            partition_totals(&entry.counts)
        ));
        if let Some(reason) = entry.revoked_reason {
            out.push_str(&format!("  revoked: {reason}"));
        }
    }
    if listed.hidden > 0 {
        out.push_str(&format!("\n  hidden from you: {}", listed.hidden));
    }
    out
}

fn dataset_build_text(built: &ax_knowledge::DatasetBuildResult) -> String {
    let outcome = &built.outcome;
    let report = &outcome.report;
    let what = match (outcome.dry_run, outcome.status) {
        (true, ax_knowledge::BuildStatus::Built) => "dry run: would build",
        (true, ax_knowledge::BuildStatus::Unchanged) => "dry run: unchanged",
        (true, ax_knowledge::BuildStatus::Empty) => "dry run: nothing to build",
        (false, ax_knowledge::BuildStatus::Built) => "built",
        (false, ax_knowledge::BuildStatus::Unchanged) => "unchanged",
        (false, ax_knowledge::BuildStatus::Empty) => "nothing to build",
    };
    let mut out = match &outcome.dataset_version {
        Some(version) => format!(
            "{what} {version}: {} items ({})",
            report.items,
            partition_totals(&report.counts)
        ),
        None => format!("{what}: no reflection was accepted"),
    };
    out.push_str(&format!(
        "\n  candidates: {} (+{} under the held-out seed), accepted {}, rejected {}, capped {}",
        report.candidates,
        report.candidates_held_out_seed,
        report.accepted,
        report.rejected,
        report.capped
    ));
    for (reason, count) in &report.reject_reasons {
        out.push_str(&format!("\n    {reason}: {count}"));
    }
    out.push_str(&format!(
        "\n  evidence coverage {}/{}, abstentions {}, contradictions {}, duplicate questions {}",
        report.evidence_coverage.count,
        report.evidence_coverage.total,
        report.abstention_share.count,
        report.contradiction_share.count,
        report.duplicate_questions.count
    ));
    if report.evaluation_only > 0 {
        out.push_str(&format!(
            "\n  evaluation-only (test and held-out only): {}",
            report.evaluation_only
        ));
    }
    out.push_str(&format!(
        "\n  groups: {} (largest {}), leakage check: {}",
        report.groups,
        report.largest_group,
        if report.leakage_ok { "clean" } else { "failed" }
    ));
    let regeneration = &outcome.regeneration;
    out.push_str(&format!(
        "\n  regeneration: {} events, {} reflections invalidated, {} datasets revoked",
        regeneration.events_read,
        regeneration.reflections_invalidated,
        regeneration.datasets_revoked.len()
    ));
    for version in &regeneration.datasets_revoked {
        out.push_str(&format!("\n    revoked {version}"));
    }
    if regeneration.gap_detected {
        out.push_str(
            "\n    knowledge events were purged before this build read them; reconciliation covered them",
        );
    }
    out.push_str(&format!(
        "\n  seed {}, held-out seed {}; never transferred off this machine",
        outcome.seed, outcome.held_out_seed
    ));
    // The limits' warnings, then the build's own (P07-C01-F05: the cap cut
    // and a missing held-out partition must show without `--json`).
    for warning in built.warnings.iter().chain(outcome.warnings.iter()) {
        out.push_str(&format!("\nwarning: {warning}"));
    }
    out
}

fn dataset_validate_text(checked: &ax_knowledge::DatasetValidateResult) -> String {
    let mut out = format!(
        "{}  {}: {}",
        checked.dataset_version,
        checked.state,
        if checked.ok {
            "valid"
        } else {
            "does not validate"
        }
    );
    if let Some(error) = &checked.manifest_error {
        out.push_str(&format!("\n  manifest: {error}"));
    } else {
        out.push_str("\n  manifest: hash verified");
    }
    match (checked.items_ok, &checked.items_error) {
        (None, _) => out.push_str("\n  items: deleted"),
        (Some(true), _) => out.push_str(&format!(
            "\n  items: {} verified against the manifest",
            checked.items_checked
        )),
        (Some(false), Some(error)) => out.push_str(&format!("\n  items: {error}")),
        (Some(false), None) => out.push_str("\n  items: do not match the manifest"),
    }
    if !checked.item_count_matches || !checked.recorded_items_match {
        out.push_str("\n  the recorded items differ from the manifest");
    }
    out.push_str(&format!(
        "\n  evidence checked: {}, stale: {}",
        checked.evidence_checked,
        checked.stale_evidence.len()
    ));
    for stale in &checked.stale_evidence {
        out.push_str(&format!(
            "\n    {} cites {}: {}",
            stale.reflection_id, stale.knowledge_id, stale.problem
        ));
    }
    for invalid in &checked.invalid_reflections {
        out.push_str(&format!(
            "\n    {} is {}",
            invalid.reflection_id,
            invalid
                .status
                .map(|status| status.as_str())
                .unwrap_or("missing")
        ));
    }
    if checked.revocation_pending {
        out.push_str(
            "\nwarning: revocation pending: the next build revokes this dataset and deletes its items",
        );
    }
    if checked.orphan_dirs > 0 {
        out.push_str(&format!(
            "\n  dataset folders without a record: {} (the next build removes them)",
            checked.orphan_dirs
        ));
    }
    out
}

fn dataset_show_text(shown: &ax_knowledge::DatasetShowResult) -> String {
    let state = &shown.state;
    let mut out = format!(
        "{}  {}  {} items",
        shown.dataset_version, state.state, state.item_count
    );
    if let Some(reason) = state.revoked_reason {
        out.push_str(&format!("  revoked: {reason}"));
    }
    match &shown.manifest {
        Some(manifest) => {
            out.push_str(&format!(
                "\n  {} ({}); seed {}, held-out seed {}; knowledge event seq {}",
                partition_totals(&manifest.counts),
                manifest.generator_revisions.join(", "),
                manifest.seed,
                manifest.held_out_seed,
                manifest.knowledge_event_seq
            ));
            for (category, partitions) in &manifest.counts {
                let total: u64 = partitions.values().sum();
                out.push_str(&format!("\n    {category}: {total}"));
            }
        }
        None => {
            if let Some(error) = &shown.manifest_error {
                out.push_str(&format!("\n  manifest: {error}"));
            }
        }
    }
    for item in &shown.items {
        out.push_str(&format!(
            "\n\n{}  {} {}\nQ: {}\nA: {}",
            item.reflection_id, item.partition, item.category, item.question, item.answer
        ));
    }
    if shown.items_withheld > 0 {
        out.push_str(&format!("\n  items withheld: {}", shown.items_withheld));
    }
    if let Some(note) = &shown.items_note {
        out.push_str(&format!("\n  {note}"));
    }
    out
}

fn status_text(report: &ax_knowledge::StatusReport) -> String {
    let mut out = format!(
        "learned memory: {}",
        if report.enabled { "on" } else { "off" }
    );
    if !report.enabled {
        out.push_str(
            "\n  enable it in ~/.ax/config.json: \"memoryProviders\": {\"enabled\": true, \"providers\": {\"learned\": true}}",
        );
    }
    if let Some(key) = &report.project_key {
        out.push_str(&format!("\nproject key: {key}"));
    }
    if let Some(path) = &report.store_path {
        out.push_str(&format!("\nstore: {path}"));
    }
    match &report.summary {
        Some(summary) => {
            for (status, count) in &summary.records_by_status {
                out.push_str(&format!("\n  {status}: {count}"));
            }
            out.push_str(&format!(
                "\n  open conflicts: {}\n  near-duplicates: {}",
                summary.open_conflicts, summary.near_duplicates
            ));
            if report.hidden_records > 0 {
                out.push_str(&format!(
                    "\n  hidden from you: {} (derived from private memories; readable by their author only, and memories record no author yet)",
                    report.hidden_records
                ));
            }
            if let Some(run) = &summary.last_run {
                out.push_str(&format!("\nlast run: {} ({})", run.run_id, run.state));
            }
        }
        None => {
            if let Some(note) = &report.note {
                out.push_str(&format!("\n{note}"));
            }
        }
    }
    if let Some(replication) = &report.replication {
        out.push_str(&replication_text(replication));
    }
    let limits = &report.limits;
    out.push_str(&format!(
        "\nlimits: {} records, {} bytes, invalidated kept {} days, batches of {}",
        limits.max_records,
        limits.max_database_bytes,
        limits.invalidated_retention_days,
        limits.batch_size
    ));
    for warning in &report.warnings {
        out.push_str(&format!("\nwarning: {warning}"));
    }
    out
}

/// The binding and the replica lease (P14 decisions 5 and 6): ids and
/// states only.
fn replication_text(replication: &service::ReplicationView) -> String {
    let mut out = match (&replication.cluster, &replication.project) {
        (Some(cluster), Some(project)) => format!(
            "\nreplication: {} of {project} in {cluster}",
            replication.role.as_deref().unwrap_or("node")
        ),
        _ => "\nreplication: not bound".to_string(),
    };
    out.push_str(&format!(
        "\n  replica lease: {} ({} days)",
        replication.lease.as_str(),
        replication.lease_days
    ));
    out
}

fn consolidate_text(result: &ax_knowledge::ConsolidateResult) -> String {
    let report = &result.report;
    let mut out = format!(
        "{}{}: {} created, {} updated, {} unchanged, {} invalidated, {} quarantined, {} skipped",
        if report.dry_run {
            "dry run"
        } else {
            "consolidated"
        },
        if report.resumed { " (resumed)" } else { "" },
        report.created,
        report.updated,
        report.unchanged,
        report.invalidated,
        report.quarantined,
        report.skipped
    );
    out.push_str(&format!(
        "\n  conflicts opened: {}, near-duplicates linked: {}, superseded: {}, stale: {}, refreshed: {}",
        report.conflicts_opened,
        report.near_duplicates_linked,
        report.superseded,
        report.stale,
        report.refreshed
    ));
    out.push_str(&format!(
        "\n  supersessions cleared: {}, conflicts closed (side invalidated or superseded): {}, purged after retention: {}",
        report.supersession_cleared,
        report.conflicts_auto_resolved,
        report.purged
    ));
    for (kind, counts) in &report.by_kind {
        out.push_str(&format!(
            "\n  {kind}: {} seen, {} created, {} updated",
            counts.seen, counts.created, counts.updated
        ));
    }
    if report.analysis_truncated {
        out.push_str("\n  the comparison bound was reached; some pairs were not compared");
    }
    out
}

/// The service options of `list`, or a coded `invalid` error for a status
/// or type that does not exist. The service applies the default and the
/// cap of the limit.
fn list_options(
    status: Option<String>,
    knowledge_type: Option<String>,
    after: Option<String>,
    limit: Option<u32>,
) -> Result<service::ListOptions, String> {
    let status = match status.as_deref() {
        None => None,
        Some(name) => Some(KnowledgeStatus::parse(name).ok_or_else(|| {
            crate::coded_error(
                ErrorCode::Invalid,
                "--status must be active, stale, conflicted, invalidated or quarantined",
            )
        })?),
    };
    let knowledge_type = match knowledge_type.as_deref() {
        None => None,
        Some(name) => Some(KnowledgeType::parse(name).ok_or_else(|| {
            crate::coded_error(
                ErrorCode::Invalid,
                format!("--type must be a knowledge type, not {name}"),
            )
        })?),
    };
    Ok(service::ListOptions {
        status,
        knowledge_type,
        after,
        limit: limit.unwrap_or(0),
    })
}

/// One line per record: id, status, type, verification and whether it is
/// training-eligible; no statement text. Then the hidden count and the
/// next page.
fn list_text(page: &service::ListResult) -> String {
    let mut out = format!("{} records", page.records.len());
    for record in &page.records {
        out.push_str(&format!(
            "
  {}  {} {}  {}  training eligible: {}",
            record.knowledge_id,
            record.status,
            record.knowledge_type,
            record.verification_status,
            record.training_eligible
        ));
    }
    if page.hidden > 0 {
        out.push_str(&format!(
            "
hidden from you: {} (readable by their owner only)",
            page.hidden
        ));
    }
    if page.stale_sources > 0 {
        out.push_str(&format!(
            "
without text because a source is gone: {} (`ax learned-memory sweep` invalidates them)",
            page.stale_sources
        ));
    }
    if let Some(next) = &page.next {
        out.push_str(&format!(
            "
next page: ax learned-memory list --after {next}"
        ));
    }
    out
}

fn show_text(shown: &ax_knowledge::ShowResult) -> String {
    let record = &shown.record;
    let mut out = format!(
        "{}  {} {}  {}  training eligible: {}",
        record.knowledge_id,
        record.status,
        record.knowledge_type,
        record.verification_status,
        record.training_eligible
    );
    if let Some(reason) = &record.status_reason {
        out.push_str(&format!("\nreason: {reason}"));
    }
    if let Some(statement) = &record.statement {
        out.push_str(&format!("\n\n{statement}\n"));
    }
    out.push_str("\nsources:");
    for entry in &shown.lineage {
        out.push_str(&format!(
            "\n  {}  {}",
            entry.source.qualified(),
            entry.source_revision
        ));
    }
    for conflict in &shown.conflicts {
        out.push_str(&format!(
            "\nconflict {} ({}): {} <> {}",
            conflict.conflict_id, conflict.state, conflict.knowledge_a, conflict.knowledge_b
        ));
    }
    for link in &shown.near_duplicates {
        out.push_str(&format!(
            "\nnear-duplicate: {} <> {} ({:.2})",
            link.knowledge_a, link.knowledge_b, link.similarity
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(warnings: Vec<String>) -> ax_knowledge::BuildOutcome {
        ax_knowledge::BuildOutcome {
            build_id: "build_1".into(),
            dry_run: false,
            status: ax_knowledge::BuildStatus::Built,
            written: true,
            dataset_version: Some(format!("ds_{}", "0".repeat(32))),
            existing_state: None,
            dataset_dir: None,
            seed: 7,
            held_out_seed: 8,
            generator_revision: "templates/v1".into(),
            knowledge_event_seq: 3,
            rows: ax_knowledge::dataset::build::RowCounts::default(),
            interrupted_builds: Vec::new(),
            regeneration: ax_knowledge::RegenerationReport::default(),
            report: ax_knowledge::QualityReport::default(),
            may_transfer: false,
            transfer_denied: "never".into(),
            warnings,
        }
    }

    /// P07-C01-F05: the build's own warnings show in the text output.
    #[test]
    fn build_text_prints_the_build_warnings() {
        let built = ax_knowledge::DatasetBuildResult {
            project_key: "p".into(),
            warnings: vec!["a limit was ignored".into()],
            outcome: outcome(vec![
                "maxReflectionsPerBuild (10) cut 4 accepted reflections".into(),
                "heldOutPercent is 0: this dataset has no held-out evaluation partition".into(),
            ]),
        };
        let text = dataset_build_text(&built);
        assert!(text.contains("warning: a limit was ignored"), "{text}");
        assert!(
            text.contains("warning: maxReflectionsPerBuild (10) cut 4"),
            "{text}"
        );
        assert!(text.contains("warning: heldOutPercent is 0"), "{text}");
    }

    /// P07-C01-F05: a pending revocation shows in the text output.
    #[test]
    fn validate_text_prints_a_pending_revocation() {
        let checked = ax_knowledge::DatasetValidateResult {
            dataset_version: format!("ds_{}", "0".repeat(32)),
            state: ax_knowledge::DatasetState::Built,
            revoked: false,
            ok: false,
            manifest_ok: true,
            manifest_error: None,
            item_count_matches: true,
            recorded_items_match: true,
            items_present: true,
            items_ok: Some(true),
            items_error: None,
            items_checked: 2,
            evidence_checked: 2,
            stale_evidence: Vec::new(),
            invalid_reflections: Vec::new(),
            revocation_pending: true,
            orphan_dirs: 1,
        };
        let text = dataset_validate_text(&checked);
        assert!(text.contains("revocation pending"), "{text}");
        assert!(text.contains("without a record: 1"), "{text}");
    }

    #[derive(clap::Parser)]
    struct Probe {
        #[command(subcommand)]
        command: LearnedMemoryCommand,
    }

    fn parse(args: &[&str]) -> Result<LearnedMemoryCommand, clap::Error> {
        use clap::Parser;
        let mut argv = vec!["learned-memory"];
        argv.extend_from_slice(args);
        Probe::try_parse_from(argv).map(|probe| probe.command)
    }

    /// P08-R04: `train` starts a job with its flags; `train status [JOB]`
    /// and `train cancel JOB` follow one.
    #[test]
    fn train_parses_its_flags_and_subcommands() {
        match parse(&[
            "train",
            "--dataset",
            "ds_x",
            "--param",
            "rank=8",
            "--param",
            "alpha=16",
            "--seed",
            "7",
            "--dry-run",
        ])
        .expect("train")
        {
            LearnedMemoryCommand::Train {
                action: None,
                dataset,
                model,
                seed,
                params,
                dry_run,
                allow_unsupported_hardware,
                json,
            } => {
                assert_eq!(dataset.as_deref(), Some("ds_x"));
                assert_eq!(model, None);
                assert_eq!(seed, 7);
                assert_eq!(params, vec!["rank=8".to_string(), "alpha=16".to_string()]);
                assert!(dry_run && !allow_unsupported_hardware && !json);
            }
            _ => panic!("not a train run"),
        }
        match parse(&["train", "status", "--json"]).expect("status") {
            LearnedMemoryCommand::Train {
                action: Some(TrainAction::Status { job: None, json }),
                ..
            } => assert!(json),
            _ => panic!("not train status"),
        }
        match parse(&["train", "cancel", "job_1"]).expect("cancel") {
            LearnedMemoryCommand::Train {
                action: Some(TrainAction::Cancel { job, .. }),
                ..
            } => assert_eq!(job, "job_1"),
            _ => panic!("not train cancel"),
        }
        assert!(parse(&["train", "cancel"]).is_err());
        assert!(matches!(
            parse(&["evaluate", "--dataset", "ds_x"]).expect("evaluate"),
            LearnedMemoryCommand::Evaluate { .. }
        ));
        assert!(matches!(
            parse(&["hardware", "--json"]).expect("hardware"),
            LearnedMemoryCommand::Hardware { json: true }
        ));
        assert!(matches!(
            parse(&["feasibility"]).expect("feasibility"),
            LearnedMemoryCommand::Feasibility { json: false }
        ));
    }

    /// P14 decision 4: `affected <source-id>` and `sweep [--dry-run]` parse,
    /// print the service's answers as they are with `--json` (ids and
    /// counts, the model step deferred), and their texts hold no statement.
    #[test]
    fn affected_and_sweep_json_shape() {
        match parse(&["affected", "memory:m1", "--json"]).expect("affected") {
            LearnedMemoryCommand::Affected { source_id, json } => {
                assert_eq!(source_id, "memory:m1");
                assert!(json);
            }
            _ => panic!("not affected"),
        }
        assert!(parse(&["affected"]).is_err(), "the source id is required");
        match parse(&["sweep", "--dry-run"]).expect("sweep") {
            LearnedMemoryCommand::Sweep { dry_run, json } => assert!(dry_run && !json),
            _ => panic!("not sweep"),
        }
        assert!(matches!(
            parse(&["sweep", "--json"]).expect("sweep"),
            LearnedMemoryCommand::Sweep {
                dry_run: false,
                json: true
            }
        ));
        assert_eq!(
            deferred_message(&line("ax learned-memory affected x")),
            None
        );
        assert_eq!(deferred_message(&line("ax learned-memory sweep")), None);

        let found = service::AffectedResult {
            source_id: "memory:m1".into(),
            project_key: Some("p".into()),
            records: vec!["knw_a".into()],
            reflections: vec!["rfl_a".into()],
            datasets: vec!["ds_a".into()],
            adapters: vec!["adp_a".into()],
            adapters_checked: true,
        };
        let value = serde_json::to_value(&found).expect("json");
        let mut keys: Vec<&str> = value
            .as_object()
            .expect("object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "adapters",
                "adapters_checked",
                "datasets",
                "project_key",
                "records",
                "reflections",
                "source_id"
            ]
        );
        let text = affected_text(&found);
        for id in ["knw_a", "rfl_a", "ds_a", "adp_a"] {
            assert!(text.contains(id), "{text}");
        }
        assert!(text.contains("draft adapters: 1"), "{text}");

        let swept = service::SweepResult {
            dry_run: true,
            project_key: Some("p".into()),
            consolidate: None,
            regeneration: Some(ax_knowledge::RegenerationReport {
                reflections_invalidated: 2,
                datasets_revoked: vec!["ds_a".into()],
                ..ax_knowledge::RegenerationReport::default()
            }),
            revoked_items_deleted: 1,
            reflections_purged: 0,
            adapters: Some(service::AdapterSweep {
                revoked: vec!["adp_a".into()],
                already_revoked: 1,
                unreadable: 0,
            }),
            records_purged: 3,
            vacuum: None,
            model: service::SWEEP_MODEL_STEP.into(),
            note: None,
        };
        let value = serde_json::to_value(&swept).expect("json");
        let mut keys: Vec<&str> = value
            .as_object()
            .expect("object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "adapters",
                "consolidate",
                "dry_run",
                "model",
                "note",
                "project_key",
                "records_purged",
                "reflections_purged",
                "regeneration",
                "revoked_items_deleted",
                "vacuum"
            ]
        );
        assert_eq!(value["model"], "deferred (OD-26)");
        let text = sweep_text(&swept);
        assert!(text.starts_with("dry run"), "{text}");
        assert!(text.contains("1 datasets revoked"), "{text}");
        assert!(
            text.contains("1 marked revoked, 1 already revoked"),
            "{text}"
        );
        assert!(text.contains("records purged after retention: 3"), "{text}");
        assert!(text.contains("model: deferred (OD-26)"), "{text}");
    }

    /// P14 decision 4 and 10: the exit status of `sweep` (and `affected`)
    /// follows the knowledge code (off: prohibited; another run: conflict;
    /// a bad source id: invalid; storage: internal), and the training
    /// refusals (a Replica, a revoked adapter) exit as prohibited.
    #[test]
    fn sweep_exit_codes() {
        let status = |error: String| crate::error_exit(&error).0;
        for (error, code) in [
            (
                KnowledgeError::Prohibited("off".into()),
                ErrorCode::Prohibited,
            ),
            (KnowledgeError::Busy("a run".into()), ErrorCode::Conflict),
            (
                KnowledgeError::Invalid("sourceId".into()),
                ErrorCode::Invalid,
            ),
            (KnowledgeError::Storage("disk".into()), ErrorCode::Internal),
            (KnowledgeError::Io("disk".into()), ErrorCode::Internal),
        ] {
            let what = error.to_string();
            assert_eq!(
                status(knowledge_error(error)),
                code.cli_exit_code(),
                "{what}"
            );
        }
        for error in [
            TrainingError::Prohibited(training::REPLICA_REFUSAL_TEXT.into()),
            TrainingError::Prohibited(training::ROLE_UNKNOWN_TEXT.into()),
            TrainingError::Revoked("adapter revoked".into()),
        ] {
            let what = error.to_string();
            assert_eq!(
                status(training_error(error)),
                ErrorCode::Prohibited.cli_exit_code(),
                "{what}"
            );
        }
        assert_ne!(
            ErrorCode::Prohibited.cli_exit_code(),
            ErrorCode::Conflict.cli_exit_code()
        );
    }

    #[test]
    fn progress_lines_carry_ids_and_numbers_only() {
        assert_eq!(
            run_update_text(&RunUpdate::Progress {
                step: 3,
                total: Some(10)
            }),
            "step 3/10"
        );
        assert_eq!(
            run_update_text(&RunUpdate::Queued {
                job_id: "job_1".into(),
                attempt: 2
            }),
            "queued job_1 (attempt 2)"
        );
    }

    fn line(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_owned).collect()
    }

    /// P12-R06 F2: every deferred phrase answers its deferral message; a
    /// real subcommand, a partial phrase, another command or a help flag
    /// does not.
    #[test]
    fn deferred_phrases_answer_their_message() {
        for (text, action) in [
            ("ax learned-memory query", "query"),
            ("ax learned-memory query some words --json", "query"),
            ("ax learned-memory models list", "models_list"),
            ("ax learned-memory models activate x", "models_activate"),
            ("ax learned-memory models rollback", "models_rollback"),
            ("ax learned-memory benchmark", "benchmark"),
            ("ax learned-memory enable", "enable"),
            ("ax learned-memory disable", "disable"),
            // P12-SV-F03: leading flags are skipped.
            ("ax --json learned-memory query", "query"),
            ("ax learned-memory --json query", "query"),
            ("ax --json learned-memory --json models list", "models_list"),
        ] {
            let message = deferred_message(&line(text)).unwrap_or_else(|| panic!("{text}"));
            assert!(
                message.contains(&format!("`{action}`")),
                "{text}: {message}"
            );
            assert!(message.contains("deferred to"), "{message}");
        }
        // P12-SV-F02: `doctor` is unsupported, not deferred, and still
        // answers (exit 3).
        let message = deferred_message(&line("ax learned-memory doctor")).expect("doctor");
        assert!(message.contains("`doctor`"), "{message}");
        assert!(message.contains("is not supported"), "{message}");
        assert!(!message.contains("deferred to"), "{message}");
        for text in [
            "ax learned-memory status",
            "ax learned-memory models",
            "ax memory query",
            "ax query learned-memory query",
            "ax --json memory query",
            "ax --help learned-memory query",
            "ax learned-memory --help query",
            "ax",
        ] {
            assert_eq!(deferred_message(&line(text)), None, "{text}");
        }
    }

    /// P13 plan decision 4: `ax learned-memory list --json` prints the
    /// service's page as is (the `ax_learned_memory` `list` answer), and its
    /// text names no statement.
    #[test]
    fn learned_memory_list_json_shape() {
        match parse(&[
            "list", "--status", "active", "--type", "decision", "--after", "knw_a", "--limit",
            "10", "--json",
        ])
        .expect("list")
        {
            LearnedMemoryCommand::List {
                status,
                knowledge_type,
                after,
                limit,
                json,
            } => {
                let options = list_options(status, knowledge_type, after, limit).expect("options");
                assert_eq!(options.status, Some(KnowledgeStatus::Active));
                assert_eq!(options.knowledge_type, Some(KnowledgeType::Decision));
                assert_eq!(options.after.as_deref(), Some("knw_a"));
                assert_eq!(options.limit, 10);
                assert!(json);
            }
            _ => panic!("not list"),
        }
        assert!(parse(&["list", "--limit", "0"]).is_err());
        match parse(&["list"]).expect("bare list") {
            LearnedMemoryCommand::List {
                status,
                knowledge_type,
                after,
                limit,
                json,
            } => {
                let options = list_options(status, knowledge_type, after, limit).expect("options");
                assert_eq!(options, service::ListOptions::default());
                assert!(!json);
            }
            _ => panic!("not list"),
        }
        let bad = list_options(Some("gone".into()), None, None, None).expect_err("status");
        assert!(bad.contains("--status must be"), "{bad}");
        let bad = list_options(None, Some("nothing".into()), None, None).expect_err("type");
        assert!(bad.contains("--type must be"), "{bad}");
        assert_eq!(deferred_message(&line("ax learned-memory list")), None);

        let record = ax_knowledge::KnowledgeRecord {
            schema_version: ax_knowledge::KNOWLEDGE_SCHEMA_VERSION,
            knowledge_id: "knw_a".into(),
            project_id: "p".into(),
            knowledge_type: KnowledgeType::Decision,
            statement: Some("Invoices are issued monthly.".into()),
            source_ids: vec!["memory:m1".into()],
            source_revisions: vec!["blake3:1".into()],
            verification_status: ax_knowledge::VerificationStatus::Verified,
            training_eligible: true,
            security_classification: ax_knowledge::Classification::Internal,
            created_at_ms: 1,
            valid_from_ms: 1,
            valid_until_ms: None,
            supersedes: vec![],
            content_hash: "h".into(),
            status: KnowledgeStatus::Active,
            status_reason: None,
            quality_flags: vec![],
            access: ax_knowledge::AccessScope::project("p"),
        };
        let page = service::ListResult {
            records: vec![record],
            next: Some("knw_a".into()),
            hidden: 2,
            limit: 1,
            stale_sources: 0,
        };
        let value = serde_json::to_value(&page).expect("json");
        let mut keys: Vec<&str> = value
            .as_object()
            .expect("object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            ["hidden", "limit", "next", "records", "stale_sources"]
        );
        assert_eq!(value["records"][0]["knowledge_id"], "knw_a");
        assert_eq!(value["next"], "knw_a");
        assert_eq!(value["hidden"], 2);
        let text = list_text(&page);
        assert!(text.contains("knw_a  active decision"), "{text}");
        assert!(text.contains("hidden from you: 2"), "{text}");
        assert!(text.contains("--after knw_a"), "{text}");
        assert!(!text.contains("Invoices"), "{text}");
    }
}

//! `ax learned-memory`: knowledge derived from the project's confirmed
//! memories and approved spec and plan revisions (AX-SPEC-INTELLIGENCE-001
//! P06). The same service (`ax_knowledge::service`) backs the
//! `ax_learned_memory` MCP tool, so both answer the same way.
//!
//! Off by default: the machine enables `memoryProviders` and
//! `memoryProviders.providers.learned` in `~/.ax/config.json`, and a project
//! may only switch it off. While off only `status` works; every other
//! subcommand fails with `prohibited` (exit 8). Output names ids, states and
//! counts; statement text appears only in `show` of a record the caller may
//! read, and never for an invalidated or quarantined record.
//!
//! `dataset` (P07) lists, builds, validates and shows reflection datasets:
//! question and answer items generated from verified knowledge records by
//! local templates (no model, no network), kept under
//! `~/.ax/learned-memory/<project>/datasets/`. `show --items N` is the only
//! output with question and answer text.
//!
//! The local CLI calls as [`ServiceCaller::local`], without a principal:
//! ax records no memory author, so there is no local identity to carry, and
//! a record derived from a private memory is shown to nobody until per-user
//! memory ACLs arrive (P14). `status` counts such records as hidden.

use std::path::Path;

use ax_knowledge::service::{self, ServiceCaller};
use ax_knowledge::{ConflictState, KnowledgeError, RunOptions};
use ax_mcp::tools::ErrorCode;
use clap::Subcommand;
use serde::Serialize;

use super::resolve_project_root;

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
    }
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
}

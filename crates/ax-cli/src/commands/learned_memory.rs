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
    }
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

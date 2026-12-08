//! Write vendor files for agents, and never overwrite a file ax does not own.

use crate::error::{Error, Result};
use crate::model::{content_hash, AgentKind, Scope};
use crate::store::{AgentRecord, Registry};
use crate::vendor::{self, CompatibilityReport};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// What sync did, or would do, with one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SyncStatus {
    Create,
    Update,
    Unchanged,
    /// The file exists and ax does not own it, or it was edited since ax wrote it.
    Conflict,
}

/// The outcome for one agent and vendor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncItem {
    pub agent: String,
    pub vendor: String,
    pub path: PathBuf,
    pub status: SyncStatus,
    pub written: bool,
    pub diff: Vec<String>,
    pub report: CompatibilityReport,
}

/// Options of one sync.
#[derive(Debug, Clone, Default)]
pub struct SyncOptions {
    /// Report only; write nothing.
    pub dry_run: bool,
    /// Overwrite a file in conflict. The explicit authorization to do so.
    pub force: bool,
    /// Only these agents. Empty: every enabled agent.
    pub agents: Vec<String>,
}

/// Lines only in `old` (prefixed `-`) and only in `new` (prefixed `+`).
pub fn line_diff(old: &str, new: &str) -> Vec<String> {
    let old_lines: Vec<&str> = old.lines().collect();
    let new_lines: Vec<&str> = new.lines().collect();
    let removed = old_lines
        .iter()
        .filter(|line| !new_lines.contains(line))
        .map(|line| format!("-{line}"));
    let added = new_lines
        .iter()
        .filter(|line| !old_lines.contains(line))
        .map(|line| format!("+{line}"));
    removed.chain(added).take(400).collect()
}

/// Generate the vendor files of the selected agents under `project_root`.
pub async fn sync(
    registry: &Registry,
    project_root: &Path,
    vendor_id: &str,
    options: &SyncOptions,
) -> Result<Vec<SyncItem>> {
    let adapter = vendor::adapter(vendor_id)?;
    let pool = registry
        .project()
        .ok_or_else(|| Error::Invalid("no project store is open".into()))?;
    let selected: Vec<AgentRecord> = registry
        .list(false)
        .await?
        .into_iter()
        .filter(|record| record.definition.kind == AgentKind::Agent)
        .filter(|record| {
            if options.agents.is_empty() {
                record.enabled
            } else {
                options.agents.contains(&record.definition.id)
            }
        })
        .collect();
    if let Some(missing) = options
        .agents
        .iter()
        .find(|id| !selected.iter().any(|record| &record.definition.id == *id))
    {
        return Err(Error::not_found("agent", missing.clone()));
    }
    let mut items = Vec::new();
    for record in selected {
        let id = record.definition.id.clone();
        let file = adapter.export(&registry.resolve(&id, Some(vendor_id)).await?)?;
        let target = project_root.join(&file.path);
        let existing = std::fs::read_to_string(&target).ok();
        let owned: Option<String> = sqlx::query_scalar(
            "SELECT content_hash FROM orch_vendor_files WHERE vendor = ?1 AND agent_id = ?2",
        )
        .bind(vendor_id)
        .bind(&id)
        .fetch_optional(pool)
        .await?;
        let status = match &existing {
            None => SyncStatus::Create,
            Some(current) if current == &file.content => SyncStatus::Unchanged,
            Some(current) if owned.as_deref() == Some(content_hash(current).as_str()) => {
                SyncStatus::Update
            }
            Some(_) => SyncStatus::Conflict,
        };
        let write = !options.dry_run
            && match status {
                SyncStatus::Create | SyncStatus::Update => true,
                SyncStatus::Conflict => options.force,
                SyncStatus::Unchanged => false,
            };
        if write {
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| Error::Storage(e.to_string()))?;
            }
            std::fs::write(&target, &file.content).map_err(|e| Error::Storage(e.to_string()))?;
            sqlx::query(
                "INSERT OR REPLACE INTO orch_vendor_files
                     (vendor, agent_id, path, content_hash, agent_version, written_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )
            .bind(vendor_id)
            .bind(&id)
            .bind(file.path.to_string_lossy().as_ref())
            .bind(content_hash(&file.content))
            .bind(record.version)
            .bind(crate::runs::now_ms())
            .execute(pool)
            .await?;
        }
        items.push(SyncItem {
            agent: id,
            vendor: vendor_id.to_string(),
            path: file.path,
            status,
            written: write,
            diff: match (&existing, status) {
                (Some(current), SyncStatus::Update | SyncStatus::Conflict) => {
                    line_diff(current, &file.content)
                }
                _ => Vec::new(),
            },
            report: file.report,
        });
    }
    Ok(items)
}

/// Read a hand-maintained vendor file into a new agent. The file is not
/// taken over: ax owns only what it writes itself.
pub async fn import_file(
    registry: &Registry,
    vendor_id: &str,
    file: &Path,
    scope: Scope,
    actor: &str,
) -> Result<AgentRecord> {
    let text = std::fs::read_to_string(file).map_err(|e| Error::Storage(e.to_string()))?;
    let definition = vendor::adapter(vendor_id)?.import(&text)?;
    registry
        .create_with_source(scope, definition, actor, "import")
        .await
}

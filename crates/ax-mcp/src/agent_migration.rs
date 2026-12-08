//! `ax agent migrate`: move the agents the orchestrator stored in its own
//! project tables into policy, the one definition store
//! (agent-orchestration-overhaul SPEC-04 R12, R13).
//!
//! The old tables are only read: after a migration a policy agent hides the
//! stored one with its id, and the registry no longer writes them. A run
//! records a backup first; `--rollback` puts back what the run changed.

use std::path::{Path, PathBuf};

use ax_orchestrator::policy_view::{policy_from_definition, policy_from_override};
use ax_orchestrator::{AgentRecord, Registry};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqlitePool;

/// What happened, or would happen, to one stored agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationItem {
    pub agent: String,
    /// `agent` or `override` (this project's override of a global agent).
    pub kind: String,
    /// `imported`, `merged` (policy already holds the same definition) or
    /// `conflict` (policy holds a different one; nothing is written).
    pub outcome: String,
    pub version: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationReport {
    pub dry_run: bool,
    pub items: Vec<MigrationItem>,
    /// Claude Code files the orchestrator wrote that policy now owns.
    pub adopted: Vec<String>,
    /// The backup a rollback restores from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backup: Option<String>,
}

/// What a run changed for one agent, so a rollback can put it back.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    agent: String,
    /// The Claude Code file before the run, when there was one.
    ide_file: Option<String>,
    /// The orchestrator's ownership row of that file.
    vendor_row: Option<(String, String, i64, i64)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Backup {
    created_at: i64,
    saved: Vec<Saved>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn backups_dir(root: &Path) -> PathBuf {
    root.join(".ax").join("backups")
}

fn imported_from(id: &str, version: i64) -> String {
    format!("orch:{id}@{version}")
}

async fn policy_row(
    pool: &SqlitePool,
    id: &str,
) -> Result<Option<ax_orchestrator::policy_view::PolicyRow>, String> {
    Ok(ax_orchestrator::policy_view::load_rows(pool)
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|row| row.name == id))
}

/// The plan for every stored agent and override: what a run would do.
async fn plan(registry: &Registry, pool: &SqlitePool) -> Result<Vec<MigrationItem>, String> {
    let mut items = Vec::new();
    for record in registry
        .stored_project_agents()
        .await
        .map_err(|e| e.to_string())?
    {
        let id = record.definition.id.clone();
        let stored = ax_orchestrator::policy_view::as_stored(&record.definition)
            .map_err(|e| format!("agent {id}: {e}"))?;
        let (outcome, reason) = match policy_row(pool, &id).await? {
            None if ax_policy::earlier_revisions(pool, &id).await? > 0 => (
                "conflict",
                Some(
                    "policy keeps revisions of an earlier agent with this id; their version \
                     numbers are taken"
                        .to_string(),
                ),
            ),
            None => ("imported", None),
            Some(row) => match ax_orchestrator::policy_view::definition_from_policy(&row) {
                Ok(existing) if existing == stored => ("merged", None),
                Ok(_) => (
                    "conflict",
                    Some("a policy agent with this id holds a different definition".to_string()),
                ),
                Err(error) => ("conflict", Some(error.to_string())),
            },
        };
        items.push(MigrationItem {
            agent: id,
            kind: "agent".into(),
            outcome: outcome.into(),
            version: record.version,
            reason,
        });
    }
    for (id, version, patch) in registry
        .stored_overrides()
        .await
        .map_err(|e| e.to_string())?
    {
        let (outcome, reason) = match policy_row(pool, &id).await? {
            None => ("imported", None),
            Some(row) if ax_orchestrator::policy_view::is_override(&row) => {
                match ax_orchestrator::policy_view::override_from_policy(&row) {
                    Ok(existing) if existing == patch => ("merged", None),
                    _ => (
                        "conflict",
                        Some("this project's override in policy differs".to_string()),
                    ),
                }
            }
            Some(_) => (
                "conflict",
                Some("a policy agent with this id is not an override".to_string()),
            ),
        };
        items.push(MigrationItem {
            agent: id,
            kind: "override".into(),
            outcome: outcome.into(),
            version,
            reason,
        });
    }
    Ok(items)
}

/// Write one override as a new policy file: refused when a policy agent with
/// that name appeared since the plan.
async fn save_override(
    pool: &SqlitePool,
    root: &Path,
    mut frontmatter: Value,
    body: &str,
    from: String,
) -> Result<(), String> {
    frontmatter["importedFrom"] = json!(from);
    let frontmatter = ax_policy::AgentFrontmatter::from_json(&frontmatter)?;
    ax_policy::save_agent_based_on(pool, root, frontmatter, body, 0).await?;
    Ok(())
}

/// Move one stored agent with every stored revision into policy, keeping its
/// version number. Policy does it under its writer locks, so a second
/// migration or a save in between cannot interleave.
async fn import_agent(
    pool: &SqlitePool,
    root: &Path,
    registry: &Registry,
    record: &AgentRecord,
    enabled: bool,
) -> Result<(), String> {
    let id = &record.definition.id;
    let (mut frontmatter, body) =
        policy_from_definition(&record.definition, enabled).map_err(|e| e.to_string())?;
    frontmatter["importedFrom"] = json!(imported_from(id, record.version));
    let frontmatter = ax_policy::AgentFrontmatter::from_json(&frontmatter)?;
    let mut history = Vec::new();
    for old in registry
        .stored_history(id)
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|old| old.version < record.version)
    {
        let (old_frontmatter, old_body) =
            policy_from_definition(&old.definition, old.enabled).map_err(|e| e.to_string())?;
        let old_frontmatter = ax_policy::AgentFrontmatter::from_json(&old_frontmatter)?;
        history.push(ax_policy::ImportedRevision {
            version: old.version,
            raw: ax_policy::serialize_agent(&old_frontmatter, &old_body, true),
            created_at: old.created_at,
        });
    }
    ax_policy::import_agent_with_history(pool, root, frontmatter, &body, &history, record.version)
        .await?;
    Ok(())
}

async fn snapshot(pool: &SqlitePool, root: &Path, id: &str) -> Result<Saved, String> {
    let file = root
        .join(ax_policy::IDE_AGENTS_DIR)
        .join(format!("{id}.md"));
    let ide_file = std::fs::symlink_metadata(&file)
        .ok()
        .filter(|meta| meta.is_file())
        .and_then(|_| std::fs::read_to_string(&file).ok());
    let vendor_row: Option<(String, String, i64, i64)> = sqlx::query_as(
        "SELECT path, content_hash, agent_version, written_at FROM orch_vendor_files
         WHERE vendor = 'claude' AND agent_id = ?1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
    .unwrap_or(None);
    Ok(Saved {
        agent: id.to_string(),
        ide_file,
        vendor_row,
    })
}

/// Move every stored project agent and override into policy. `dry_run`
/// reports and writes nothing. A second run changes nothing.
pub async fn migrate(
    registry: &Registry,
    pool: &SqlitePool,
    root: &Path,
    dry_run: bool,
) -> Result<MigrationReport, String> {
    let items = plan(registry, pool).await?;
    let to_import: Vec<&MigrationItem> = items
        .iter()
        .filter(|item| item.outcome == "imported")
        .collect();
    if dry_run || to_import.is_empty() {
        return Ok(MigrationReport {
            dry_run,
            items,
            adopted: Vec::new(),
            backup: None,
        });
    }
    // The backup is written before anything changes.
    let mut saved = Vec::new();
    for item in &to_import {
        saved.push(snapshot(pool, root, &item.agent).await?);
    }
    let backup = Backup {
        created_at: now_ms(),
        saved,
    };
    let dir = backups_dir(root);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(format!("agent-migrate-{}.json", backup.created_at));
    let text = serde_json::to_string_pretty(&backup).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;

    let stored = registry
        .stored_project_agents()
        .await
        .map_err(|e| e.to_string())?;
    let overrides = registry
        .stored_overrides()
        .await
        .map_err(|e| e.to_string())?;
    for item in &to_import {
        if item.kind == "agent" {
            let record = stored
                .iter()
                .find(|record| record.definition.id == item.agent)
                .ok_or_else(|| format!("agent {} went away during the migration", item.agent))?;
            // An archived agent has no archived state in policy: it is off.
            let enabled = record.enabled && !record.archived;
            import_agent(pool, root, registry, record, enabled).await?;
        } else if let Some((id, version, patch)) =
            overrides.iter().find(|(id, _, _)| id == &item.agent)
        {
            let (frontmatter, body) = policy_from_override(id, patch).map_err(|e| e.to_string())?;
            save_override(pool, root, frontmatter, &body, imported_from(id, *version)).await?;
        }
    }
    let adopted = crate::orchestration_host::adopt_orchestrator_files(pool, root).await?;
    // The exports follow the imported agents (written, or removed when off).
    let names: Vec<String> = to_import.iter().map(|item| item.agent.clone()).collect();
    ax_policy::export_agents(pool, root, &names, false, false).await?;
    Ok(MigrationReport {
        dry_run: false,
        items,
        adopted,
        backup: Some(path.display().to_string()),
    })
}

/// The newest backup that was not rolled back yet.
fn latest_backup(root: &Path) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(backups_dir(root))
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("agent-migrate-") && name.ends_with(".json"))
        })
        .collect();
    found.sort();
    found.pop()
}

/// MCP `agentMigrate`: `state` is `dryRun` (report only), `run` or
/// `rollback`; a run or a rollback is audited as `action`.
pub async fn apply(
    registry: &Registry,
    pool: &SqlitePool,
    root: &Path,
    state: &str,
    actor: &str,
    action: &str,
) -> Result<Value, String> {
    let report = match state {
        "dryRun" | "run" => {
            let report = migrate(registry, pool, root, state == "dryRun").await?;
            serde_json::to_value(&report).map_err(|error| error.to_string())?
        }
        "rollback" => {
            let report = rollback(pool, root, None).await?;
            serde_json::to_value(&report).map_err(|error| error.to_string())?
        }
        other => {
            return Err(format!(
                "unknown state {other}: use dryRun, run or rollback"
            ))
        }
    };
    if state != "dryRun" {
        ax_orchestrator::runs::audit(pool, actor, action, state, "")
            .await
            .map_err(|error| error.to_string())?;
    }
    Ok(report)
}

/// Put back what a migration changed: its policy agents go, the Claude Code
/// files and the orchestrator's ownership rows return. The stored agents were
/// never changed, so the registry sees them again.
pub async fn rollback(
    pool: &SqlitePool,
    root: &Path,
    backup: Option<&Path>,
) -> Result<RollbackReport, String> {
    let path = match backup {
        Some(path) => path.to_path_buf(),
        None => latest_backup(root).ok_or("no migration backup to roll back")?,
    };
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let backup: Backup = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    // A name from the backup becomes a path: check them all before any change.
    if let Some(bad) = backup
        .saved
        .iter()
        .find(|saved| !ax_policy::is_valid_agent_name(&saved.agent))
    {
        return Err(format!(
            "{}: agent name {:?} is not valid; nothing was rolled back",
            path.display(),
            bad.agent
        ));
    }
    let mut report = RollbackReport::default();
    for saved in &backup.saved {
        ax_policy::delete_agent(pool, root, &saved.agent).await?;
        sqlx::query("DELETE FROM policy_revisions WHERE kind = 'agent' AND item_id = ?1")
            .bind(&saved.agent)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
        let rel = format!("{}/{}.md", ax_policy::IDE_AGENTS_DIR, saved.agent);
        let file = root.join(&rel);
        // The old file comes back only where nothing else stands: not through
        // a link, and not over a file someone wrote since the migration.
        let mut file_back = true;
        if let Some(content) = &saved.ide_file {
            if ax_policy::reached_through_link(root, &saved.agent) {
                report.left.push(format!(
                    "{rel} is reached through a symbolic link; it was not written"
                ));
                file_back = false;
            } else {
                match std::fs::read(&file) {
                    Ok(now) if now == content.as_bytes() => {}
                    Ok(_) => {
                        report.left.push(format!(
                            "{rel} was changed after the migration; it was left as it is"
                        ));
                        file_back = false;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        if let Some(dir) = file.parent() {
                            std::fs::create_dir_all(dir)
                                .map_err(|e| format!("{}: {e}", dir.display()))?;
                        }
                        std::fs::write(&file, content)
                            .map_err(|e| format!("{}: {e}", file.display()))?;
                    }
                    Err(e) => return Err(format!("{}: {e}", file.display())),
                }
            }
        }
        if let (true, Some((rel, hash, version, at))) = (file_back, &saved.vendor_row) {
            sqlx::query(
                "INSERT OR REPLACE INTO orch_vendor_files
                     (vendor, agent_id, path, content_hash, agent_version, written_at)
                 VALUES ('claude', ?1, ?2, ?3, ?4, ?5)",
            )
            .bind(&saved.agent)
            .bind(rel)
            .bind(hash)
            .bind(version)
            .bind(at)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
        }
        report.restored.push(saved.agent.clone());
    }
    let done = path.with_extension("rolled-back");
    std::fs::rename(&path, &done).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(report)
}

/// What a rollback did.
#[derive(Debug, Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RollbackReport {
    /// The agents back in the orchestrator's store.
    pub restored: Vec<String>,
    /// Claude Code files that were not put back, with the reason.
    pub left: Vec<String>,
}

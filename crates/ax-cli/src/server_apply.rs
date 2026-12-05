//! Opt-in, conflict-safe projection of authenticated replica memories.
//!
//! Project-state transport and selective export remain independent.
//! A replica only writes namespaced memory IDs; native/local records are never
//! replaced or deleted. Policies stay staged for explicit review.

use crate::{server_config::ServerConfig, server_snapshot::Snapshot};
use ax_memory::{embed, types::MemoryRow};
use ax_policy::types::{PolicyRuleRow, PolicySkillRow, RuleFrontmatter, SkillFrontmatter};
use sqlx::{Row, Sqlite, Transaction};
use std::collections::HashSet;
use std::{fs, io::Write, path::Path};

const MEMORY_PATH: &str = "state/memories.json";
const RULE_PATH: &str = "state/rules.json";
const SKILL_PATH: &str = "state/skills.json";

fn stored_to_row(row: &sqlx::sqlite::SqliteRow) -> Result<MemoryRow, String> {
    let read = |name| -> Result<String, String> {
        row.try_get::<String, _>(name).map_err(|e| e.to_string())
    };
    Ok(MemoryRow {
        id: read("id")?,
        kind: read("kind")?,
        title: read("title")?,
        body: read("body")?,
        tags: serde_json::from_str(&read("tags")?).map_err(|e| e.to_string())?,
        files: serde_json::from_str(&read("files")?).map_err(|e| e.to_string())?,
        confidence: row.try_get("confidence").map_err(|e| e.to_string())?,
        source: read("source")?,
        enabled: row
            .try_get::<i64, _>("enabled")
            .map_err(|e| e.to_string())?
            != 0,
        created_at: row.try_get("created_at").map_err(|e| e.to_string())?,
        updated_at: row.try_get("updated_at").map_err(|e| e.to_string())?,
        tier: row.try_get("tier").map_err(|e| e.to_string())?,
    })
}

async fn current_memory(
    tx: &mut Transaction<'_, Sqlite>,
    id: &str,
) -> Result<Option<MemoryRow>, String> {
    let row = sqlx::query(
        "SELECT id, kind, title, body, tags, files, confidence, source, enabled, created_at, updated_at, COALESCE(tier, 't2') AS tier FROM memories WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|e| e.to_string())?;
    row.as_ref().map(stored_to_row).transpose()
}

async fn write_memory(
    tx: &mut Transaction<'_, Sqlite>,
    memory: &MemoryRow,
    exists: bool,
) -> Result<(), String> {
    let tags = serde_json::to_string(&memory.tags).map_err(|e| e.to_string())?;
    let files = serde_json::to_string(&memory.files).map_err(|e| e.to_string())?;
    let embedding = embed::embedding_to_blob(&embed::embed_text(&format!(
        "{} {} {}",
        memory.title,
        memory.body,
        memory.tags.join(" ")
    )));
    let statement = if exists {
        "UPDATE memories SET kind=?, title=?, body=?, tags=?, files=?, confidence=?, source=?, created_at=?, updated_at=?, embedding=?, enabled=?, tier=? WHERE id=?"
    } else {
        "INSERT INTO memories (kind,title,body,tags,files,confidence,source,created_at,updated_at,embedding,enabled,tier,id) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?)"
    };
    sqlx::query(statement)
        .bind(&memory.kind)
        .bind(&memory.title)
        .bind(&memory.body)
        .bind(tags)
        .bind(files)
        .bind(memory.confidence)
        .bind(&memory.source)
        .bind(memory.created_at)
        .bind(memory.updated_at)
        .bind(embedding)
        .bind(i64::from(memory.enabled))
        .bind(&memory.tier)
        .bind(&memory.id)
        .execute(&mut **tx)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[derive(Debug, Default)]
pub struct ApplyResult {
    pub inserted: usize,
    pub updated: usize,
    pub unchanged: usize,
    pub retained: usize,
    pub policy_queued: usize,
    pub conflicts: usize,
}

/// Project a validated mirror into the local memory vault. The exact last
/// applied version is recorded in a ledger; locally edited records are never
/// overwritten by subsequent automatic syncs. A missing remote record never deletes a local record.
pub async fn apply(config: &ServerConfig, snapshot: &Snapshot) -> Result<ApplyResult, String> {
    crate::server_snapshot::validate(snapshot, &config.cluster_id, &snapshot.project_id)?;
    let project = config
        .projects
        .iter()
        .find(|p| p.id == snapshot.project_id)
        .ok_or("project not registered")?;
    let rows: Vec<MemoryRow> = serde_json::from_str(
        snapshot
            .files
            .get(MEMORY_PATH)
            .ok_or("snapshot has no memories")?,
    )
    .map_err(|e| e.to_string())?;
    let ax = ax_core::Ax::open(&project.path)
        .await
        .map_err(|e| e.to_string())?;
    let mut tx = ax.db_pool().begin().await.map_err(|e| e.to_string())?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS ax_replica_memory_ledger (source TEXT NOT NULL, remote_id TEXT NOT NULL, local_id TEXT NOT NULL, last_applied TEXT NOT NULL, PRIMARY KEY(source, remote_id))",
    )
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;

    let source = format!(
        "ax-replica:{}:{}:{}",
        config.cluster_id, snapshot.project_id, snapshot.primary_node_id
    );
    let mut report = ApplyResult::default();
    let mut remote_ids = HashSet::new();

    for row in &rows {
        if row.source == format!("ax-cluster:{}", config.node_id) {
            report.unchanged += 1;
            continue;
        }
        remote_ids.insert(row.id.clone());
        let local_id = replica_memory_id(&source, &row.id);
        let mut local = row.clone();
        local.id = local_id.clone();
        local.source = if row.source.starts_with("ax-cluster:") {
            format!("{}; {}", source, row.source)
        } else {
            source.clone()
        };

        let previous: Option<(String, String)> = sqlx::query_as(
            "SELECT local_id, last_applied FROM ax_replica_memory_ledger WHERE source=? AND remote_id=?",
        )
        .bind(&source)
        .bind(&row.id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;

        let current = current_memory(&mut tx, &local_id).await?;
        if let Some((owned_id, stored)) = &previous {
            if owned_id != &local_id {
                report.conflicts += 1;
                continue;
            }
            let before: MemoryRow =
                serde_json::from_str(stored).map_err(|e| format!("invalid replica ledger: {e}"))?;
            if current.as_ref().is_none_or(|actual| {
                serde_json::to_value(actual).ok() != serde_json::to_value(&before).ok()
            }) {
                report.conflicts += 1;
                continue;
            }
            if serde_json::to_value(&local).ok() == serde_json::to_value(&before).ok() {
                report.unchanged += 1;
                continue;
            }
            write_memory(&mut tx, &local, true).await?;
            report.updated += 1;
        } else if current.is_some() {
            report.conflicts += 1;
            continue;
        } else {
            write_memory(&mut tx, &local, false).await?;
            report.inserted += 1;
        }

        sqlx::query(
            "INSERT INTO ax_replica_memory_ledger (source,remote_id,local_id,last_applied) VALUES (?,?,?,?) ON CONFLICT (source,remote_id) DO UPDATE SET local_id=excluded.local_id,last_applied=excluded.last_applied",
        )
        .bind(&source)
        .bind(&row.id)
        .bind(&local_id)
        .bind(serde_json::to_string(&local).map_err(|e| e.to_string())?)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    }

    let known: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT remote_id, local_id, last_applied FROM ax_replica_memory_ledger WHERE source=?",
    )
    .bind(&source)
    .fetch_all(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    for (remote_id, local_id, previous) in known {
        if remote_ids.contains(&remote_id) {
            continue;
        }
        // Absence is not an authenticated deletion. Preserve both unchanged
        // imports and local edits when a peer is empty or has been reset.
        let _ = previous;
        if current_memory(&mut tx, &local_id).await?.is_some() {
            report.retained += 1;
        }
    }
    tx.commit().await.map_err(|e| e.to_string())?;
    // Policy files enter Ax's existing pending review queue. They are never
    // approved or silently made active by a node synchronization operation.
    let files_config = config.clone();
    let files_snapshot = snapshot.clone();
    let files_root = project.path.clone();
    // Finish accepted pending files even if a client disconnects; this job only
    // creates review copies and never replaces an existing file.
    let (queued, conflicts) = tokio::task::spawn_blocking(move || {
        stage_policies(&files_config, &files_snapshot, &files_root)
    })
    .await
    .map_err(|e| format!("policy staging task failed: {e}"))??;
    report.policy_queued = queued;
    report.conflicts += conflicts;
    let mut ledger = ax.db_pool().begin().await.map_err(|e| e.to_string())?;
    sqlx::query("CREATE TABLE IF NOT EXISTS ax_replica_policy_imports (kind TEXT NOT NULL,record_key TEXT NOT NULL,PRIMARY KEY(kind,record_key))").execute(&mut *ledger).await.map_err(|e| e.to_string())?;
    for (kind, path, key) in [("rule", RULE_PATH, "id"), ("skill", SKILL_PATH, "name")] {
        let rows: Vec<serde_json::Value> =
            serde_json::from_str(&snapshot.files[path]).map_err(|e| e.to_string())?;
        for row in rows {
            if row
                .get("properties")
                .and_then(|p| p.get(crate::server_exchange::ORIGIN))
                .and_then(|v| v.as_str())
                == Some(config.node_id.as_str())
            {
                continue;
            }
            let remote = row
                .get(key)
                .and_then(|v| v.as_str())
                .ok_or("invalid policy key")?;
            let origin = format!(
                "{}:{}:{}",
                config.cluster_id, snapshot.project_id, snapshot.primary_node_id
            );
            let local = format!(
                "replica-{}",
                blake3::hash(format!("{origin}|{kind}|{remote}").as_bytes()).to_hex()
            );
            sqlx::query(
                "INSERT OR IGNORE INTO ax_replica_policy_imports (kind,record_key) VALUES (?,?)",
            )
            .bind(kind)
            .bind(local)
            .execute(&mut *ledger)
            .await
            .map_err(|e| e.to_string())?;
        }
    }
    ledger.commit().await.map_err(|e| e.to_string())?;
    Ok(report)
}

/// Present policy records to Ax's review queue only, under stable namespaced
/// identifiers. Keep a hash ledger so approving an unchanged rule/skill does
/// not cause it to reappear as pending on the next poll.
fn stage_policies(
    config: &ServerConfig,
    snapshot: &Snapshot,
    project_root: &Path,
) -> Result<(usize, usize), String> {
    let rules: Vec<PolicyRuleRow> =
        serde_json::from_str(snapshot.files.get(RULE_PATH).ok_or("missing rules")?)
            .map_err(|e| e.to_string())?;
    let skills: Vec<PolicySkillRow> =
        serde_json::from_str(snapshot.files.get(SKILL_PATH).ok_or("missing skills")?)
            .map_err(|e| e.to_string())?;
    let origin = format!(
        "{}:{}:{}",
        config.cluster_id, snapshot.project_id, snapshot.primary_node_id
    );
    let ax_dir = project_root.join(".ax");
    let ledger_dir = ax_dir.join("server/policy-review");
    fs::create_dir_all(&ledger_dir).map_err(|e| e.to_string())?;
    if fs::symlink_metadata(&ledger_dir)
        .map_err(|e| e.to_string())?
        .file_type()
        .is_symlink()
    {
        return Err("unsafe replica policy ledger directory".into());
    }
    let ledger_path = ledger_dir.join(format!("{}.json", blake3::hash(origin.as_bytes()).to_hex()));
    let mut ledger: std::collections::BTreeMap<String, String> = fs::read_to_string(&ledger_path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    let mut queued = 0;
    let mut conflicts = 0;
    for rule in rules {
        let source = policy_source(config, snapshot, &rule.properties, &rule.id);
        if rule
            .properties
            .get(crate::server_exchange::ORIGIN)
            .and_then(|v| v.as_str())
            == Some(config.node_id.as_str())
        {
            continue;
        }
        // A bundled rule this project switched off stays off (SPEC D9).
        if ax_policy::seeding::blocks_replica_item(
            project_root,
            ax_policy::seeding::ComponentKind::Rule,
            &rule.id,
        ) {
            continue;
        }
        let item_key = format!("rule:{}", rule.id);
        let id = format!(
            "replica-{}",
            blake3::hash(format!("{origin}|rule|{}", rule.id).as_bytes()).to_hex()
        );
        let frontmatter = RuleFrontmatter {
            id: id.clone(),
            level: rule.level,
            always_apply: rule.always_apply,
            globs: rule.globs,
            triggers: rule.triggers,
            tags: rule.tags,
            priority: rule.priority,
            enabled: rule.enabled,
            status: "pending".into(),
            share: false,
            scope: rule.scope,
            storage: None,
            source: None,
            root_id: None,
            group: (!rule.group.is_empty()).then_some(rule.group),
            properties: rule.properties,
        };
        let raw = ax_policy::parse::serialize_rule(&frontmatter, &rule.body);
        let digest = blake3::hash(raw.as_bytes()).to_hex().to_string();
        if ledger.get(&item_key) == Some(&digest) {
            continue;
        }
        let output = ax_policy::paths::pending_rules_dir(&ax_dir).join(format!("{id}.mdc"));
        match queue_policy(&output, &raw)? {
            true => queued += 1,
            false => conflicts += 1,
        }
        if output.is_file() && fs::read_to_string(&output).ok().as_deref() == Some(raw.as_str()) {
            ax_policy::provenance::record_pending_origin(&output, &raw, &source)
                .map_err(|e| e.to_string())?;
            ledger.insert(item_key, digest);
        }
    }
    for skill in skills {
        let source = policy_source(config, snapshot, &skill.properties, &skill.name);
        if skill
            .properties
            .get(crate::server_exchange::ORIGIN)
            .and_then(|v| v.as_str())
            == Some(config.node_id.as_str())
        {
            continue;
        }
        if ax_policy::seeding::blocks_replica_item(
            project_root,
            ax_policy::seeding::ComponentKind::Skill,
            &skill.name,
        ) {
            continue;
        }
        let item_key = format!("skill:{}", skill.name);
        let name = format!(
            "replica-{}",
            blake3::hash(format!("{origin}|skill|{}", skill.name).as_bytes()).to_hex()
        );
        let frontmatter = SkillFrontmatter {
            name: name.clone(),
            description: skill.description,
            always_apply: skill.always_apply,
            triggers: skill.triggers,
            tags: skill.tags,
            priority: skill.priority,
            context_task: skill.context_task,
            enabled: skill.enabled,
            status: "pending".into(),
            share: false,
            scope: skill.scope,
            storage: None,
            source: None,
            root_id: None,
            group: (!skill.group.is_empty()).then_some(skill.group),
            properties: skill.properties,
        };
        let raw = ax_policy::parse::serialize_skill(&frontmatter, &skill.body);
        let digest = blake3::hash(raw.as_bytes()).to_hex().to_string();
        if ledger.get(&item_key) == Some(&digest) {
            continue;
        }
        let output = ax_policy::paths::pending_skills_dir(&ax_dir)
            .join(name)
            .join("SKILL.md");
        match queue_policy(&output, &raw)? {
            true => queued += 1,
            false => conflicts += 1,
        }
        if output.is_file() && fs::read_to_string(&output).ok().as_deref() == Some(raw.as_str()) {
            ax_policy::provenance::record_pending_origin(&output, &raw, &source)
                .map_err(|e| e.to_string())?;
            ledger.insert(item_key, digest);
        }
    }
    let mut temp = tempfile::NamedTempFile::new_in(&ledger_dir).map_err(|e| e.to_string())?;
    serde_json::to_writer_pretty(&mut temp, &ledger).map_err(|e| e.to_string())?;
    temp.write_all(b"\n").map_err(|e| e.to_string())?;
    temp.as_file().sync_all().map_err(|e| e.to_string())?;
    ax_utils::fs_safe::persist_temp(temp, &ledger_path).map_err(|e| e.to_string())?;
    Ok((queued, conflicts))
}

/// Local id of the replica copy of memory `remote_id` from `source`.
///
/// The separator is the two characters backslash and `0`, not a NUL byte.
/// Ids already stored in replica ledgers depend on it, so it must not change.
fn replica_memory_id(source: &str, remote_id: &str) -> String {
    format!(
        "replica:{}",
        blake3::hash(format!("{source}\\0{remote_id}").as_bytes()).to_hex()
    )
}

fn queue_policy(path: &Path, body: &str) -> Result<bool, String> {
    let parent = path.parent().ok_or("invalid pending policy path")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    if fs::symlink_metadata(parent)
        .map_err(|e| e.to_string())?
        .file_type()
        .is_symlink()
    {
        return Err("unsafe pending policy directory".into());
    }
    if path.exists() {
        // A reviewer may have edited the pending item; never clobber it.
        return Ok(false);
    }
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    file.write_all(body.as_bytes()).map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())?;
    Ok(true)
}

fn policy_source(
    config: &ServerConfig,
    snapshot: &Snapshot,
    properties: &ax_policy::types::PolicyProperties,
    name: &str,
) -> String {
    let node = properties
        .get(crate::server_exchange::ORIGIN)
        .and_then(|v| v.as_str())
        .unwrap_or(&snapshot.primary_node_id);
    let role = if node == snapshot.primary_node_id {
        "Primary"
    } else {
        "Replica"
    };
    format!(
        "{role} node {node} · project {} · policy {name} · cluster {} · revision {}",
        snapshot.project_id, config.cluster_id, snapshot.revision
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server_config::NodeRole;
    use std::collections::BTreeMap;

    #[test]
    fn replica_memory_ids_are_stable_and_namespaced() {
        let id = replica_memory_id("ax-replica:c:p:n", "memory");
        assert_eq!(
            id,
            format!(
                "replica:{}",
                blake3::hash(b"ax-replica:c:p:n\\0memory").to_hex()
            ),
            "stored ledgers depend on the exact derivation"
        );
        assert_eq!(id, replica_memory_id("ax-replica:c:p:n", "memory"));
        assert_ne!(id, replica_memory_id("ax-replica:c:p:other", "memory"));
        assert_ne!(id, replica_memory_id("ax-replica:c:p:n", "memory2"));
    }

    fn config() -> ServerConfig {
        ServerConfig {
            schema_version: 1,
            cluster_id: "cluster".into(),
            node_id: "replica-node".into(),
            role: NodeRole::Replica,
            primary_url: None,
            projects: Vec::new(),
        }
    }

    fn snapshot(rules: serde_json::Value) -> Snapshot {
        let mut files = BTreeMap::new();
        files.insert(RULE_PATH.to_string(), rules.to_string());
        files.insert(SKILL_PATH.to_string(), "[]".to_string());
        Snapshot {
            schema_version: 1,
            cluster_id: "cluster".into(),
            primary_node_id: "primary-node".into(),
            project_id: "project".into(),
            revision: "r1".into(),
            files,
        }
    }

    fn rule(id: &str, body: &str, origin: Option<&str>) -> serde_json::Value {
        let mut value = serde_json::json!({
            "id": id, "level": "CRITICAL", "alwaysApply": true, "globs": [],
            "triggers": [], "tags": [], "priority": 1, "body": body, "sourcePath": ""
        });
        if let Some(origin) = origin {
            value["properties"] = serde_json::json!({ crate::server_exchange::ORIGIN: origin });
        }
        value
    }

    fn pending_files(root: &Path) -> Vec<std::path::PathBuf> {
        let dir = ax_policy::paths::pending_rules_dir(&root.join(".ax"));
        let mut files: Vec<_> = fs::read_dir(dir)
            .map(|entries| entries.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        files.retain(|p| p.extension().is_some_and(|e| e == "mdc"));
        files
    }

    #[test]
    fn staged_policies_never_overwrite_a_reviewed_pending_item() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let config = config();

        let first = snapshot(serde_json::json!([rule("r", "first body", None)]));
        assert_eq!(stage_policies(&config, &first, root).unwrap(), (1, 0));
        assert_eq!(
            stage_policies(&config, &first, root).unwrap(),
            (0, 0),
            "an unchanged rule is not queued again"
        );

        let pending = pending_files(root);
        assert_eq!(pending.len(), 1);
        fs::write(&pending[0], "reviewer edit\n").unwrap();

        let second = snapshot(serde_json::json!([rule("r", "second body", None)]));
        assert_eq!(stage_policies(&config, &second, root).unwrap(), (0, 1));
        assert_eq!(fs::read_to_string(&pending[0]).unwrap(), "reviewer edit\n");
    }

    #[test]
    fn staged_policies_skip_rules_that_came_from_this_node() {
        let dir = tempfile::tempdir().unwrap();
        let config = config();
        let own = snapshot(serde_json::json!([rule("r", "body", Some("replica-node"))]));
        assert_eq!(stage_policies(&config, &own, dir.path()).unwrap(), (0, 0));
        assert!(pending_files(dir.path()).is_empty());
    }

    #[test]
    fn a_replica_does_not_stage_a_bundled_rule_the_project_switched_off() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join(".ax")).unwrap();
        let target = ax_policy::seeding::Target::project(root);
        let on: std::collections::BTreeSet<String> = ["rule:utf8-no-bom".to_string()].into();
        let plan = ax_policy::seeding::plan(&target, &on, "custom", Default::default()).unwrap();
        ax_policy::seeding::apply(&target, &plan).unwrap();
        let off =
            ax_policy::seeding::plan(&target, &Default::default(), "clean", Default::default())
                .unwrap();
        ax_policy::seeding::apply(&target, &off).unwrap();

        let config = config();
        let incoming = snapshot(serde_json::json!([
            rule("utf8-no-bom", "peer copy", None),
            rule("team-own", "peer rule", None)
        ]));
        assert_eq!(stage_policies(&config, &incoming, root).unwrap(), (1, 0));
        assert_eq!(
            pending_files(root).len(),
            1,
            "only the team's own rule is staged"
        );
    }
}

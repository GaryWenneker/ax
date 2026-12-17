//! Authenticated, additive node exchange. Native data is never replaced by an
//! empty peer. Every record a node ever sent stays in the project database:
//! absent records retain their last value and different origins retain both.
//! Per node, the history is kept as its latest revision plus one compacted
//! revision that holds the last value of every older record.
//!
//! Revocation (AX-SPEC-INTELLIGENCE-001 P14 plan decision 2): the retained
//! contributions of a node whose project access or whose node is revoked
//! leave the published merge, its memories, rules, skills and datasets
//! alike. Its rows stay, so a re-grant restores them. The Primary's own
//! contributions are never left out. Every publish also binds the project
//! on this node (decision 6, [`crate::server_binding`]).
use crate::{
    server_config::{NodeRole, ServerConfig},
    server_snapshot::{self, Snapshot},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Serialize, Deserialize)]
pub struct ExchangeReply {
    pub snapshot: Snapshot,
    pub contributed_revision: String,
    pub memory_conflicts: usize,
}
use sqlx::{Sqlite, SqlitePool, Transaction};
use std::collections::{BTreeMap, BTreeSet};

pub const ORIGIN: &str = "axNodeOrigin";
pub const CONTENT: &str = "axNodeContentHash";
const MAX_ARCHIVE_BYTES: i64 = 64 * 1024 * 1024;
const MAX_NODES: i64 = 64;

pub fn policy_fingerprint(value: &Value) -> String {
    let mut value = value.clone();
    if let Some(row) = value.as_object_mut() {
        if let Some(body) = row
            .get_mut("body")
            .and_then(|v| v.as_str().map(str::to_owned))
        {
            row.insert("body".into(), Value::String(body.trim().to_owned()));
        }
        // Import IDs, storage and review state are local projections, not edits.
        for key in [
            "id",
            "name",
            "status",
            "share",
            "sourcePath",
            "stubPath",
            "rootId",
            "source",
            "storage",
            "effectiveStorage",
            "storageIsOverride",
        ] {
            row.remove(key);
        }
        if let Some(properties) = row.get_mut("properties").and_then(Value::as_object_mut) {
            properties.remove(ORIGIN);
            properties.remove(CONTENT);
            if properties.is_empty() {
                row.remove("properties");
            }
        }
    }
    blake3::hash(
        serde_json::to_string(&value)
            .expect("JSON serializes")
            .as_bytes(),
    )
    .to_hex()
    .to_string()
}

pub fn unedited_policy_import(value: &Value) -> bool {
    value
        .get("properties")
        .and_then(|p| p.get(ORIGIN))
        .and_then(Value::as_str)
        .is_some()
        && value
            .get("properties")
            .and_then(|p| p.get(CONTENT))
            .and_then(Value::as_str)
            == Some(policy_fingerprint(value).as_str())
}

fn merge(histories: &[Snapshot], config: &ServerConfig, project: &str) -> Result<Snapshot, String> {
    let mut files = BTreeMap::new();
    for (path, key) in [
        ("state/memories.json", "id"),
        ("state/rules.json", "id"),
        ("state/skills.json", "name"),
    ] {
        let mut records = BTreeMap::<String, Value>::new();
        for history in histories {
            let rows: Vec<Value> =
                serde_json::from_str(history.files.get(path).ok_or("missing state file")?)
                    .map_err(|e| e.to_string())?;
            for mut row in rows {
                let normalized = match path {
                    "state/memories.json" => serde_json::to_value(
                        serde_json::from_value::<ax_memory::types::MemoryRow>(row.clone())
                            .map_err(|e| e.to_string())?,
                    ),
                    "state/rules.json" => serde_json::to_value(
                        serde_json::from_value::<ax_policy::types::PolicyRuleRow>(row.clone())
                            .map_err(|e| e.to_string())?,
                    ),
                    _ => serde_json::to_value(
                        serde_json::from_value::<ax_policy::types::PolicySkillRow>(row.clone())
                            .map_err(|e| e.to_string())?,
                    ),
                }
                .map_err(|e| e.to_string())?;
                for (key, value) in normalized.as_object().ok_or("invalid record")? {
                    row.as_object_mut()
                        .ok_or("invalid record")?
                        .entry(key.clone())
                        .or_insert_with(|| value.clone());
                }
                let original = row
                    .get(key)
                    .and_then(Value::as_str)
                    .ok_or("invalid record key")?;
                let id = format!(
                    "cluster-{}",
                    blake3::hash(
                        format!("{}\0{path}\0{original}", history.primary_node_id).as_bytes()
                    )
                    .to_hex()
                );
                let object = row.as_object_mut().ok_or("invalid state record")?;
                object.insert(key.into(), Value::String(id.clone()));
                if path == "state/memories.json" {
                    object.insert(
                        "source".into(),
                        Value::String(format!("ax-cluster:{}", history.primary_node_id)),
                    );
                } else {
                    let fingerprint = policy_fingerprint(&row);
                    let properties = row
                        .as_object_mut()
                        .unwrap()
                        .entry("properties")
                        .or_insert_with(|| serde_json::json!({}))
                        .as_object_mut()
                        .ok_or("invalid policy properties")?;
                    properties.insert(
                        ORIGIN.into(),
                        Value::String(history.primary_node_id.clone()),
                    );
                    properties.insert(CONTENT.into(), Value::String(fingerprint));
                }
                // No remove operation: omission cannot erase an earlier record.
                records.insert(id, row);
            }
        }
        files.insert(
            path.into(),
            serde_json::to_string(&records.into_values().collect::<Vec<_>>())
                .map_err(|e| e.to_string())?,
        );
    }
    let mut result = Snapshot {
        schema_version: 2,
        cluster_id: config.cluster_id.clone(),
        primary_node_id: config.node_id.clone(),
        project_id: project.into(),
        revision: String::new(),
        files,
    };
    result.revision = server_snapshot::revision(&result)?;
    server_snapshot::validate(&result, &config.cluster_id, project)?;
    Ok(result)
}

async fn retain(
    tx: &mut Transaction<'_, Sqlite>,
    root: &std::path::Path,
    snapshot: &Snapshot,
) -> Result<(), String> {
    let mut knowledge = snapshot.clone();
    if snapshot.schema_version == 3 {
        for mut item in crate::server_data::manifests(snapshot)? {
            let previous: Option<String> = sqlx::query_scalar("SELECT manifest FROM ax_node_datasets WHERE cluster_id=? AND project_id=? AND node_id=?")
                .bind(&snapshot.cluster_id).bind(&snapshot.project_id).bind(&item.origin).fetch_optional(&mut **tx).await.map_err(|e|e.to_string())?;
            if let Some(previous) = previous {
                let old: ax_db::replication::Dataset =
                    serde_json::from_str(&previous).map_err(|e| e.to_string())?;
                ax_usage::replication::retain(root, &old, &mut item).await?;
                ax_db::replication::retain_logs(root, &old, &mut item)
                    .map_err(|e| e.to_string())?;
            }
            ax_db::replication::pin(root, &item).map_err(|e| e.to_string())?;
            sqlx::query("INSERT INTO ax_node_datasets VALUES (?,?,?,?) ON CONFLICT(cluster_id,project_id,node_id) DO UPDATE SET manifest=excluded.manifest")
                .bind(&snapshot.cluster_id).bind(&snapshot.project_id).bind(&item.origin).bind(serde_json::to_string(&item).map_err(|e|e.to_string())?).execute(&mut **tx).await.map_err(|e|e.to_string())?;
        }
        knowledge.files.remove(ax_db::replication::DATA_PATH);
        knowledge.schema_version = 2;
        knowledge.revision = server_snapshot::revision(&knowledge)?;
    }
    let snapshot = &knowledge;
    sqlx::query("INSERT OR IGNORE INTO ax_node_contributions (cluster_id,project_id,node_id,revision,snapshot) VALUES (?,?,?,?,?)")
        .bind(&snapshot.cluster_id).bind(&snapshot.project_id).bind(&snapshot.primary_node_id).bind(&snapshot.revision)
        .bind(serde_json::to_string(snapshot).map_err(|e| e.to_string())?)
        .execute(&mut **tx).await.map_err(|e| e.to_string())?;
    // Re-selecting a previously accepted revision is a legitimate local
    // rollback. Keep its original payload, but move its selection after this
    // node's other revisions so peers receive the current value. Identical
    // consecutive contributions remain idempotent and omissions retain data.
    sqlx::query("UPDATE ax_node_contributions SET seq=(SELECT MAX(seq)+1 FROM ax_node_contributions) WHERE cluster_id=? AND project_id=? AND node_id=? AND revision=? AND seq<(SELECT MAX(seq) FROM ax_node_contributions WHERE cluster_id=? AND project_id=? AND node_id=?)")
        .bind(&snapshot.cluster_id).bind(&snapshot.project_id).bind(&snapshot.primary_node_id).bind(&snapshot.revision)
        .bind(&snapshot.cluster_id).bind(&snapshot.project_id).bind(&snapshot.primary_node_id)
        .execute(&mut **tx).await.map_err(|e| e.to_string())?;
    Ok(())
}

/// Replaces all but the latest revision of one node with a single folded revision.
struct Compaction {
    /// Rows to remove; the first (lowest) seq is reused for the folded revision.
    seqs: Vec<i64>,
    /// `None` when the folded revision equals the latest one, which already covers it.
    folded: Option<Snapshot>,
}

/// Per node with three or more retained revisions, folds every revision but the
/// latest into one, keeping the last value of each record in `seq` order. Ids in
/// [`merge`] include the node, so folding one node's revisions in order gives the
/// same merged result as replaying them all.
fn plan_compaction(histories: &[(i64, Snapshot)]) -> Result<Vec<Compaction>, String> {
    let mut by_node = BTreeMap::<&str, Vec<&(i64, Snapshot)>>::new();
    for entry in histories {
        by_node
            .entry(entry.1.primary_node_id.as_str())
            .or_default()
            .push(entry);
    }
    let mut plan = Vec::new();
    for revisions in by_node.into_values() {
        let Some((latest, older)) = revisions.split_last() else {
            continue;
        };
        if older.len() < 2 {
            continue;
        }
        let mut folded = older[0].1.clone();
        for path in [
            "state/memories.json",
            "state/rules.json",
            "state/skills.json",
        ] {
            let key = if path == "state/skills.json" {
                "name"
            } else {
                "id"
            };
            let mut records = BTreeMap::<String, Value>::new();
            for (_, snapshot) in older {
                let rows: Vec<Value> =
                    serde_json::from_str(snapshot.files.get(path).ok_or("missing state file")?)
                        .map_err(|e| e.to_string())?;
                for row in rows {
                    let id = row
                        .get(key)
                        .and_then(Value::as_str)
                        .ok_or("invalid record key")?
                        .to_owned();
                    records.insert(id, row);
                }
            }
            folded.files.insert(
                path.into(),
                serde_json::to_string(&records.into_values().collect::<Vec<_>>())
                    .map_err(|e| e.to_string())?,
            );
        }
        folded.revision = server_snapshot::revision(&folded)?;
        server_snapshot::validate(&folded, &folded.cluster_id, &folded.project_id)?;
        plan.push(Compaction {
            seqs: older.iter().map(|(seq, _)| *seq).collect(),
            folded: (folded.revision != latest.1.revision).then_some(folded),
        });
    }
    Ok(plan)
}

async fn apply_compaction(
    tx: &mut Transaction<'_, Sqlite>,
    compaction: Compaction,
) -> Result<(), String> {
    for seq in &compaction.seqs {
        sqlx::query("DELETE FROM ax_node_contributions WHERE seq=?")
            .bind(seq)
            .execute(&mut **tx)
            .await
            .map_err(|e| e.to_string())?;
    }
    if let Some(folded) = compaction.folded {
        sqlx::query("INSERT INTO ax_node_contributions (seq,cluster_id,project_id,node_id,revision,snapshot) VALUES (?,?,?,?,?,?)")
            .bind(compaction.seqs[0])
            .bind(&folded.cluster_id).bind(&folded.project_id).bind(&folded.primary_node_id).bind(&folded.revision)
            .bind(serde_json::to_string(&folded).map_err(|e| e.to_string())?)
            .execute(&mut **tx).await.map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn require_primary(config: &ServerConfig) -> Result<(), String> {
    if config.role != NodeRole::Primary {
        return Err("only primaries coordinate node exchange".into());
    }
    Ok(())
}

/// The revoked nodes of `project_id` in this machine's access database. No
/// access database means no node was ever paired, so none is revoked; a
/// database that cannot be read fails the publish (fail closed).
async fn machine_revocations(project_id: &str) -> Result<Vec<String>, String> {
    let path = ax_global_db::global_db_path().map_err(|e| e.to_string())?;
    if !path.exists() {
        return Ok(Vec::new());
    }
    let pool = ax_global_db::open_pool(&path, false)
        .await
        .map_err(|e| e.to_string())?;
    let revoked = ax_global_db::access::revoked_nodes_for_project(&pool, project_id).await;
    pool.close().await;
    revoked.map_err(|e| format!("cannot read node revocations: {e}"))
}

/// Only the authenticated Primary calls this. Incoming identity is separately
/// bound to the authorized node header by the HTTP handler before this point.
/// Revoked nodes are read from this machine's access database; the HTTP
/// server passes its own pool to [`publish_with_access`].
pub async fn publish(
    config: &ServerConfig,
    project_id: &str,
    incoming: Option<&Snapshot>,
) -> Result<Snapshot, String> {
    require_primary(config)?;
    let revoked = machine_revocations(project_id).await?;
    publish_excluding(config, project_id, incoming, &revoked).await
}

/// [`publish`] with the revoked nodes read from `access_db`, the access
/// database the server authenticates nodes against.
pub async fn publish_with_access(
    config: &ServerConfig,
    project_id: &str,
    incoming: Option<&Snapshot>,
    access_db: &SqlitePool,
) -> Result<Snapshot, String> {
    require_primary(config)?;
    let revoked = ax_global_db::access::revoked_nodes_for_project(access_db, project_id)
        .await
        .map_err(|e| format!("cannot read node revocations: {e}"))?;
    publish_excluding(config, project_id, incoming, &revoked).await
}

/// The merge and retention of [`publish`]. Contributions of the nodes in
/// `revoked` are retained and compacted as before but left out of the
/// published memories, rules, skills and datasets. The Primary's own node
/// id is never left out.
async fn publish_excluding(
    config: &ServerConfig,
    project_id: &str,
    incoming: Option<&Snapshot>,
    revoked: &[String],
) -> Result<Snapshot, String> {
    require_primary(config)?;
    let excluded: BTreeSet<String> = revoked
        .iter()
        .filter(|node| **node != config.node_id)
        .cloned()
        .collect();
    if let Some(snapshot) = incoming {
        server_snapshot::validate(snapshot, &config.cluster_id, project_id)?;
        if snapshot.primary_node_id == config.node_id {
            return Err("a replica cannot contribute as the Primary".into());
        }
    }
    if let Some(snapshot) = incoming.filter(|s| s.schema_version == 3) {
        crate::server_data::verify_contribution(config, project_id, snapshot).await?;
    }
    let native = server_snapshot::export_native(config, project_id).await?;
    let project = config
        .projects
        .iter()
        .find(|p| p.id == project_id)
        .ok_or("project not registered")?;
    let ax = ax_core::Ax::open(&project.path)
        .await
        .map_err(|e| e.to_string())?;
    let pool = ax.db_pool();
    sqlx::query("CREATE TABLE IF NOT EXISTS ax_node_contributions (seq INTEGER PRIMARY KEY AUTOINCREMENT, cluster_id TEXT NOT NULL, project_id TEXT NOT NULL, node_id TEXT NOT NULL, revision TEXT NOT NULL, snapshot TEXT NOT NULL, UNIQUE(cluster_id,project_id,node_id,revision))")
        .execute(pool).await.map_err(|e| e.to_string())?;
    sqlx::query("CREATE TABLE IF NOT EXISTS ax_node_datasets (cluster_id TEXT NOT NULL,project_id TEXT NOT NULL,node_id TEXT NOT NULL,manifest TEXT NOT NULL,PRIMARY KEY(cluster_id,project_id,node_id))").execute(pool).await.map_err(|e|e.to_string())?;
    // IMMEDIATE takes the write lock up front: retain() reads before it writes, and a
    // deferred transaction that upgrades after another exchange committed fails with
    // SQLITE_BUSY_SNAPSHOT instead of waiting behind busy_timeout.
    let mut tx = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|e| e.to_string())?;
    retain(&mut tx, &project.path, &native).await?;
    if let Some(snapshot) = incoming {
        retain(&mut tx, &project.path, snapshot).await?;
    }
    let raw: Vec<(i64, String)> = sqlx::query_as("SELECT seq, snapshot FROM ax_node_contributions WHERE cluster_id=? AND project_id=? ORDER BY seq")
        .bind(&config.cluster_id).bind(project_id).fetch_all(&mut *tx).await.map_err(|e| e.to_string())?;
    let mut histories = Vec::with_capacity(raw.len());
    for (seq, raw) in raw {
        let item: Snapshot =
            serde_json::from_str(&raw).map_err(|e| format!("invalid retained snapshot: {e}"))?;
        server_snapshot::validate(&item, &config.cluster_id, project_id)?;
        histories.push((seq, item));
    }
    // Validate merged limits before committing a new contribution. Records are
    // never dropped to make space; only superseded values of the same record are.
    let merge_config = config.clone();
    let merge_project = project_id.to_owned();
    let merge_excluded = excluded.clone();
    let (mut result, compactions) = tokio::task::spawn_blocking(move || {
        // Revoked nodes leave the merge; their rows are still compacted and kept.
        let snapshots: Vec<Snapshot> = histories
            .iter()
            .filter(|(_, s)| !merge_excluded.contains(&s.primary_node_id))
            .map(|(_, s)| s.clone())
            .collect();
        let merged = merge(&snapshots, &merge_config, &merge_project)?;
        let compactions = plan_compaction(&histories)?;
        Ok::<_, String>((merged, compactions))
    })
    .await
    .map_err(|e| format!("node merge task failed: {e}"))??;
    for compaction in compactions {
        apply_compaction(&mut tx, compaction).await?;
    }
    let (bytes, nodes): (i64, i64) = sqlx::query_as("SELECT COALESCE(SUM(length(CAST(snapshot AS BLOB))),0), COUNT(DISTINCT node_id) FROM ax_node_contributions WHERE cluster_id=? AND project_id=?")
        .bind(&config.cluster_id).bind(project_id).fetch_one(&mut *tx).await.map_err(|e| e.to_string())?;
    if bytes > MAX_ARCHIVE_BYTES || nodes > MAX_NODES {
        return Err("node retention capacity reached; existing history was preserved, no contribution was accepted".into());
    }
    let raw: Vec<(String, String)> = sqlx::query_as("SELECT node_id, manifest FROM ax_node_datasets WHERE cluster_id=? AND project_id=? ORDER BY node_id")
        .bind(&config.cluster_id).bind(project_id).fetch_all(&mut *tx).await.map_err(|e| e.to_string())?;
    let items: Vec<ax_db::replication::Dataset> = raw
        .iter()
        .filter(|(node, _)| !excluded.contains(node))
        .map(|(_, s)| serde_json::from_str(s).map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    result.schema_version = 3;
    result.files.insert(
        ax_db::replication::DATA_PATH.into(),
        serde_json::to_string(&items).map_err(|e| e.to_string())?,
    );
    result.revision = server_snapshot::revision(&result)?;
    server_snapshot::validate(&result, &config.cluster_id, project_id)?;
    tx.commit().await.map_err(|e| e.to_string())?;
    // Decision 6: every publish binds this project on the Primary. Ordinary
    // replication never depends on it, so a failed write is only reported.
    if let Err(error) = crate::server_binding::record_in(
        pool,
        config,
        project,
        crate::server_binding::Outcome::Success,
        crate::server_binding::now_ms(),
    )
    .await
    {
        tracing::warn!(project = %project_id, "replication binding not recorded: {}", error);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::server_config::ProjectRegistration;
    use ax_memory::types::MemoryRow;

    /// The merge with no revoked node, for the tests that predate node
    /// revocation (P14 decision 2). It shadows [`super::publish`], which
    /// reads this machine's access database (`AX_GLOBAL_DB` or
    /// `~/.ax/global.db`): a developer's real database must not change
    /// these results. Revocation is tested through [`publish_with_access`]
    /// with a temporary access database.
    async fn publish(
        config: &ServerConfig,
        project_id: &str,
        incoming: Option<&Snapshot>,
    ) -> Result<Snapshot, String> {
        publish_excluding(config, project_id, incoming, &[]).await
    }

    fn snapshot(node: &str, body: Option<&str>) -> Snapshot {
        let rows: Vec<MemoryRow> = body
            .into_iter()
            .map(|body| MemoryRow {
                id: "same-id".into(),
                kind: "note".into(),
                title: "Existing knowledge".into(),
                body: body.into(),
                tags: vec![],
                files: vec![],
                confidence: 1.0,
                source: "manual".into(),
                enabled: true,
                created_at: 1,
                updated_at: 1,
                tier: "t2".into(),
            })
            .collect();
        let mut s = Snapshot {
            schema_version: 2,
            cluster_id: "team".into(),
            primary_node_id: node.into(),
            project_id: "project".into(),
            revision: String::new(),
            files: BTreeMap::from([
                (
                    "state/memories.json".into(),
                    serde_json::to_string(&rows).unwrap(),
                ),
                ("state/rules.json".into(), "[]".into()),
                ("state/skills.json".into(), "[]".into()),
            ]),
        };
        s.revision = server_snapshot::revision(&s).unwrap();
        s
    }
    fn config(path: &std::path::Path) -> ServerConfig {
        ServerConfig {
            schema_version: 1,
            cluster_id: "team".into(),
            node_id: "primary".into(),
            role: NodeRole::Primary,
            primary_url: None,
            projects: vec![ProjectRegistration {
                id: "project".into(),
                path: path.into(),
                token_env: "TEST_TOKEN".into(),
            }],
        }
    }
    #[test]
    fn empty_primary_and_omitted_records_cannot_erase_populated_replica() {
        let c = config(std::path::Path::new("."));
        let result = merge(
            &[
                snapshot("primary", None),
                snapshot("replica", Some("Months of work")),
                snapshot("replica", None),
            ],
            &c,
            "project",
        )
        .unwrap();
        let rows: Vec<MemoryRow> =
            serde_json::from_str(&result.files["state/memories.json"]).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].body, "Months of work");
    }
    #[test]
    fn colliding_ids_from_different_nodes_preserve_both_values() {
        let c = config(std::path::Path::new("."));
        let result = merge(
            &[
                snapshot("primary", Some("Primary decision")),
                snapshot("replica", Some("Replica decision")),
            ],
            &c,
            "project",
        )
        .unwrap();
        let rows: Vec<MemoryRow> =
            serde_json::from_str(&result.files["state/memories.json"]).unwrap();
        assert_eq!(rows.len(), 2);
        assert_ne!(rows[0].id, rows[1].id);
        assert!(rows.iter().any(|r| r.body == "Primary decision"));
        assert!(rows.iter().any(|r| r.body == "Replica decision"));
    }
    #[tokio::test]
    async fn history_is_durable_idempotent_and_rejects_cross_cluster() {
        let _usage = crate::test_env::own_usage_db().await;
        let dir = tempfile::tempdir().unwrap();
        let ax = ax_core::Ax::init(dir.path()).await.unwrap();
        let c = config(dir.path());
        let original = snapshot("replica", Some("First version"));
        publish(&c, "project", Some(&original)).await.unwrap();
        publish(&c, "project", Some(&original)).await.unwrap();
        let updated = snapshot("replica", Some("Second version"));
        publish(&c, "project", Some(&updated)).await.unwrap();
        let raw: Vec<(String,)> = sqlx::query_as(
            "SELECT snapshot FROM ax_node_contributions WHERE node_id='replica' ORDER BY seq",
        )
        .fetch_all(ax.db_pool())
        .await
        .unwrap();
        assert_eq!(raw.len(), 2);
        assert!(raw[0].0.contains("First version"));
        assert!(raw[1].0.contains("Second version"));
        let mut invalid = original;
        invalid.cluster_id = "other".into();
        invalid.revision = server_snapshot::revision(&invalid).unwrap();
        assert!(publish(&c, "project", Some(&invalid)).await.is_err());
    }

    #[tokio::test]
    async fn returning_to_an_earlier_revision_preserves_history_and_publishes_current_value() {
        let _usage = crate::test_env::own_usage_db().await;
        let dir = tempfile::tempdir().unwrap();
        let ax = ax_core::Ax::init(dir.path()).await.unwrap();
        let c = config(dir.path());
        let earlier = snapshot("replica", Some("Earlier decision"));
        publish(&c, "project", Some(&earlier)).await.unwrap();
        publish(
            &c,
            "project",
            Some(&snapshot("replica", Some("Later decision"))),
        )
        .await
        .unwrap();
        publish(&c, "project", Some(&earlier)).await.unwrap();
        let retained = || async {
            let raw: Vec<(String,)> = sqlx::query_as(
                "SELECT snapshot FROM ax_node_contributions WHERE node_id='replica'",
            )
            .fetch_all(ax.db_pool())
            .await
            .unwrap();
            raw.into_iter().map(|r| r.0).collect::<Vec<_>>()
        };
        let raw = retained().await;
        assert_eq!(raw.len(), 2);
        assert!(raw.iter().any(|r| r.contains("Earlier decision")));
        assert!(raw.iter().any(|r| r.contains("Later decision")));
        let result = publish(&c, "project", Some(&snapshot("replica", None)))
            .await
            .unwrap();
        let rows: Vec<MemoryRow> =
            serde_json::from_str(&result.files["state/memories.json"]).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].body, "Earlier decision");
        // The two older revisions are folded into one; the superseded value of the
        // same record is gone, the selected value stays.
        let raw = retained().await;
        assert_eq!(raw.len(), 2);
        assert!(raw.iter().any(|r| r.contains("Earlier decision")));
        assert!(!raw.iter().any(|r| r.contains("Later decision")));
    }

    #[tokio::test]
    async fn populated_replica_seeds_empty_primary_and_other_replica_without_echo() {
        let _usage = crate::test_env::own_usage_db().await;
        let primary_dir = tempfile::tempdir().unwrap();
        let primary_ax = ax_core::Ax::init(primary_dir.path()).await.unwrap();
        let primary = config(primary_dir.path());
        let replica_dir = tempfile::tempdir().unwrap();
        let replica_ax = ax_core::Ax::init(replica_dir.path()).await.unwrap();
        let mut replica = config(replica_dir.path());
        replica.node_id = "replica".into();
        replica.role = NodeRole::Replica;
        let memory = ax_memory::store::remember(
            replica_ax.db_pool(),
            ax_memory::types::RememberInput {
                title: "Months of work".into(),
                body: "Do not lose this existing decision".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let native = server_snapshot::export_native(&replica, "project")
            .await
            .unwrap();
        for hash in ax_db::replication::hashes(&crate::server_data::manifests(&native).unwrap()) {
            ax_db::replication::store_chunk(
                primary_dir.path(),
                &hash,
                &ax_db::replication::read_chunk(replica_dir.path(), &hash).unwrap(),
            )
            .unwrap();
        }
        let cluster = publish(&primary, "project", Some(&native)).await.unwrap();
        crate::server_apply::apply(&primary, &cluster)
            .await
            .unwrap();
        crate::server_apply::apply(&replica, &cluster)
            .await
            .unwrap();
        let unchanged: String = sqlx::query_scalar("SELECT body FROM memories WHERE id=?")
            .bind(&memory.id)
            .fetch_one(replica_ax.db_pool())
            .await
            .unwrap();
        assert_eq!(unchanged, memory.body);
        let primary_memories: Vec<MemoryRow> = ax_memory::store::list(primary_ax.db_pool(), 100, 0)
            .await
            .unwrap()
            .0;
        assert_eq!(primary_memories.len(), 1);
        assert_eq!(primary_memories[0].body, memory.body);
        let other_dir = tempfile::tempdir().unwrap();
        let other_ax = ax_core::Ax::init(other_dir.path()).await.unwrap();
        let mut other = config(other_dir.path());
        other.node_id = "other".into();
        other.role = NodeRole::Replica;
        crate::server_apply::apply(&other, &cluster).await.unwrap();
        for _ in 0..3 {
            let outgoing = server_snapshot::export_native(&other, "project")
                .await
                .unwrap();
            let rows: Vec<MemoryRow> =
                serde_json::from_str(&outgoing.files["state/memories.json"]).unwrap();
            assert!(rows.is_empty());
            for hash in
                ax_db::replication::hashes(&crate::server_data::manifests(&outgoing).unwrap())
            {
                ax_db::replication::store_chunk(
                    primary_dir.path(),
                    &hash,
                    &ax_db::replication::read_chunk(other_dir.path(), &hash).unwrap(),
                )
                .unwrap();
            }
            let again = publish(&primary, "project", Some(&outgoing)).await.unwrap();
            crate::server_apply::apply(&other, &again).await.unwrap();
            assert_eq!(
                ax_memory::store::list(other_ax.db_pool(), 100, 0)
                    .await
                    .unwrap()
                    .0
                    .len(),
                1
            );
        }
    }

    #[tokio::test]
    async fn empty_snapshot_retains_imports_and_local_edits_are_not_overwritten() {
        let _usage = crate::test_env::own_usage_db().await;
        let dir = tempfile::tempdir().unwrap();
        let ax = ax_core::Ax::init(dir.path()).await.unwrap();
        let mut replica = config(dir.path());
        replica.node_id = "replica".into();
        replica.role = NodeRole::Replica;
        crate::server_apply::apply(&replica, &snapshot("primary", Some("Imported decision")))
            .await
            .unwrap();
        let report = crate::server_apply::apply(&replica, &snapshot("primary", None))
            .await
            .unwrap();
        assert_eq!(report.retained, 1);
        sqlx::query(
            "UPDATE memories SET body='Locally edited decision' WHERE source LIKE 'ax-replica:%'",
        )
        .execute(ax.db_pool())
        .await
        .unwrap();
        let report = crate::server_apply::apply(
            &replica,
            &snapshot("primary", Some("Different remote decision")),
        )
        .await
        .unwrap();
        assert_eq!(report.conflicts, 1);
        let local: String = sqlx::query_scalar("SELECT body FROM memories")
            .fetch_one(ax.db_pool())
            .await
            .unwrap();
        assert_eq!(local, "Locally edited decision");
        let outgoing = server_snapshot::export_native(&replica, "project")
            .await
            .unwrap();
        let rows: Vec<MemoryRow> =
            serde_json::from_str(&outgoing.files["state/memories.json"]).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].body, "Locally edited decision");
    }

    #[tokio::test]
    async fn received_policy_is_pending_and_unchanged_imports_do_not_loop() {
        let _usage = crate::test_env::own_usage_db().await;
        let dir = tempfile::tempdir().unwrap();
        let ax = ax_core::Ax::init(dir.path()).await.unwrap();
        let c = config(dir.path());
        let mut incoming = snapshot("replica", None);
        incoming.files.insert("state/rules.json".into(),serde_json::json!([{"id":"older-rule","level":"CRITICAL","alwaysApply":true,"globs":[],"triggers":[],"tags":[],"priority":90,"body":"Existing safety rule","sourcePath":"","enabled":false,"status":"approved","scope":"project"}]).to_string());
        incoming.files.insert("state/skills.json".into(),serde_json::json!([{"name":"older-skill","description":"Existing workflow","alwaysApply":false,"triggers":[],"tags":[],"priority":70,"body":"Existing workflow body","sourcePath":"","enabled":true,"status":"approved","scope":"project"}]).to_string());
        incoming.revision = server_snapshot::revision(&incoming).unwrap();
        let cluster = publish(&c, "project", Some(&incoming)).await.unwrap();
        let records: Vec<Value> = serde_json::from_str(&cluster.files["state/rules.json"]).unwrap();
        let transport_properties: std::collections::HashSet<&str> = records[0]["properties"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            transport_properties,
            std::collections::HashSet::from([ORIGIN, CONTENT]),
            "Source display must not add policy properties that older peers count as edits"
        );
        let report = crate::server_apply::apply(&c, &cluster).await.unwrap();
        assert_eq!(report.policy_queued, 2);
        let pending = ax_policy::paths::pending_rules_dir(&dir.path().join(".ax"));
        let path = std::fs::read_dir(&pending)
            .unwrap()
            .map(Result::unwrap)
            .find(|entry| entry.path().extension().and_then(|ext| ext.to_str()) == Some("mdc"))
            .unwrap()
            .path();
        let raw = std::fs::read_to_string(&path).unwrap();
        let origin = ax_policy::provenance::pending_origin(&path, &raw)
            .await
            .unwrap();
        assert_eq!(
            origin,
            format!(
                "Replica node replica · project {} · policy {} · cluster {} · revision {}",
                cluster.project_id,
                records[0]["id"].as_str().unwrap(),
                c.cluster_id,
                cluster.revision
            )
        );
        let imported = ax_policy::parse::parse_rule_file(&path, &raw).unwrap();
        assert_eq!(imported.frontmatter.status, "pending");
        assert!(!imported.frontmatter.enabled);
        let native = server_snapshot::export_native(&c, "project").await.unwrap();
        assert!(!native.files["state/rules.json"].contains("Existing safety rule"));
        assert!(!native.files["state/skills.json"].contains("Existing workflow body"));
        ax_policy::review::approve_pending(ax.db_pool(), dir.path(), &imported.frontmatter.id)
            .await
            .unwrap();
        assert!(!path.with_extension("origin.json").exists());
        let native = server_snapshot::export_native(&c, "project").await.unwrap();
        assert!(!native.files["state/rules.json"].contains("Existing safety rule"));
        let approved = ax_policy::list_rules(ax.db_pool()).await.unwrap();
        let path = std::path::PathBuf::from(
            &approved
                .iter()
                .find(|r| r.id == imported.frontmatter.id)
                .unwrap()
                .source_path,
        );
        let raw = std::fs::read_to_string(&path).unwrap();
        std::fs::write(
            &path,
            raw.replace("Existing safety rule", "Locally edited safety rule"),
        )
        .unwrap();
        ax.index_policy(true).await.unwrap();
        let native = server_snapshot::export_native(&c, "project").await.unwrap();
        assert!(native.files["state/rules.json"].contains("Locally edited safety rule"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_exchanges_queue_instead_of_failing_busy() {
        let _usage = crate::test_env::own_usage_db().await;
        let dir = tempfile::tempdir().unwrap();
        let _ax = ax_core::Ax::init(dir.path()).await.unwrap();
        let c = std::sync::Arc::new(config(dir.path()));
        publish(&c, "project", None).await.unwrap();
        for round in 0..3 {
            let tasks: Vec<_> = (0..4)
                .map(|i| {
                    let c = c.clone();
                    tokio::spawn(async move {
                        let incoming =
                            snapshot(&format!("replica-{i}"), Some(&format!("round {round}")));
                        publish(&c, "project", Some(&incoming)).await
                    })
                })
                .collect();
            for task in tasks {
                task.await
                    .unwrap()
                    .expect("a concurrent exchange must not fail with SQLITE_BUSY");
            }
        }
    }

    fn memories(snapshot: &Snapshot) -> Vec<MemoryRow> {
        serde_json::from_str(&snapshot.files["state/memories.json"]).unwrap()
    }

    /// A replica snapshot holding one memory per `(id, body)` pair.
    fn snapshot_with(node: &str, rows: &[(&str, &str)]) -> Snapshot {
        let template = memories(&snapshot(node, Some("template"))).remove(0);
        let rows: Vec<MemoryRow> = rows
            .iter()
            .map(|(id, body)| MemoryRow {
                id: (*id).into(),
                body: (*body).into(),
                ..template.clone()
            })
            .collect();
        let mut s = snapshot(node, None);
        s.files.insert(
            "state/memories.json".into(),
            serde_json::to_string(&rows).unwrap(),
        );
        s.revision = server_snapshot::revision(&s).unwrap();
        s
    }

    async fn replica_rows(ax: &ax_core::Ax) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM ax_node_contributions WHERE node_id='replica'")
            .fetch_one(ax.db_pool())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn history_of_a_changing_node_is_compacted_without_losing_records() {
        let _usage = crate::test_env::own_usage_db().await;
        let dir = tempfile::tempdir().unwrap();
        let ax = ax_core::Ax::init(dir.path()).await.unwrap();
        let c = config(dir.path());
        // Each revision adds a record and edits the shared one; earlier records are then omitted.
        let mut result = None;
        for i in 0..8 {
            let id = format!("record-{i}");
            let body = format!("version {i}");
            let incoming = snapshot_with("replica", &[(&id, "kept"), ("shared", &body)]);
            result = Some(publish(&c, "project", Some(&incoming)).await.unwrap());
        }
        assert!(
            replica_rows(&ax).await <= 2,
            "history must not grow with every revision"
        );
        let rows = memories(&result.unwrap());
        assert_eq!(rows.len(), 9, "every record ever sent is still published");
        assert_eq!(rows.iter().filter(|r| r.body == "kept").count(), 8);
        assert!(rows.iter().any(|r| r.body == "version 7"));
        assert!(!rows.iter().any(|r| r.body == "version 6"));
        // Re-sending an older revision still makes it the current value.
        let older = snapshot_with("replica", &[("record-0", "kept"), ("shared", "version 0")]);
        let rows = memories(&publish(&c, "project", Some(&older)).await.unwrap());
        assert!(rows.iter().any(|r| r.body == "version 0"));
        assert!(!rows.iter().any(|r| r.body == "version 7"));
        assert_eq!(rows.len(), 9);
    }

    #[tokio::test]
    async fn history_above_the_retention_cap_recovers_by_compaction() {
        let _usage = crate::test_env::own_usage_db().await;
        let dir = tempfile::tempdir().unwrap();
        let ax = ax_core::Ax::init(dir.path()).await.unwrap();
        let c = config(dir.path());
        publish(&c, "project", None).await.unwrap();
        // Many large revisions of one record, as left behind by an older ax.
        let big = "x".repeat(4 * 1024 * 1024);
        for i in 0..17 {
            let s = snapshot("replica", Some(&format!("{i}{big}")));
            sqlx::query("INSERT INTO ax_node_contributions (cluster_id,project_id,node_id,revision,snapshot) VALUES (?,?,?,?,?)")
                .bind(&s.cluster_id).bind(&s.project_id).bind(&s.primary_node_id).bind(&s.revision)
                .bind(serde_json::to_string(&s).unwrap())
                .execute(ax.db_pool()).await.unwrap();
        }
        let result = publish(&c, "project", None)
            .await
            .expect("a full history is compacted instead of failing every exchange");
        let rows = memories(&result);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].body.starts_with("16x"));
        assert!(replica_rows(&ax).await <= 2);
    }

    #[tokio::test]
    async fn oversized_union_is_rejected_without_pruning_accepted_data() {
        let _usage = crate::test_env::own_usage_db().await;
        let dir = tempfile::tempdir().unwrap();
        let ax = ax_core::Ax::init(dir.path()).await.unwrap();
        let c = config(dir.path());
        let mut full = snapshot("replica", Some("Retained knowledge"));
        let template: MemoryRow =
            serde_json::from_str::<Vec<MemoryRow>>(&full.files["state/memories.json"])
                .unwrap()
                .remove(0);
        let rows: Vec<_> = (0..server_snapshot::MAX_RECORDS_PER_KIND)
            .map(|i| {
                let mut row = template.clone();
                row.id = format!("known-{i}");
                row
            })
            .collect();
        full.files.insert(
            "state/memories.json".into(),
            serde_json::to_string(&rows).unwrap(),
        );
        full.revision = server_snapshot::revision(&full).unwrap();
        publish(&c, "project", Some(&full)).await.unwrap();
        assert!(publish(
            &c,
            "project",
            Some(&snapshot("replica", Some("New record beyond capacity")))
        )
        .await
        .is_err());
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM ax_node_contributions WHERE node_id='replica'",
        )
        .fetch_one(ax.db_pool())
        .await
        .unwrap();
        assert_eq!(count, 1);
        let result = publish(&c, "project", None).await.unwrap();
        let rows: Vec<MemoryRow> =
            serde_json::from_str(&result.files["state/memories.json"]).unwrap();
        assert_eq!(rows.len(), server_snapshot::MAX_RECORDS_PER_KIND);
    }

    async fn access_db(dir: &std::path::Path, nodes: &[&str]) -> SqlitePool {
        let db = ax_global_db::open_and_init(&dir.join("access.db"))
            .await
            .unwrap();
        for node in nodes {
            ax_global_db::access::register_trusted_replica(&db, node, node, None, "project")
                .await
                .unwrap();
        }
        db
    }

    fn bodies(snapshot: &Snapshot) -> BTreeSet<String> {
        memories(snapshot).into_iter().map(|row| row.body).collect()
    }

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|item| (*item).to_string()).collect()
    }

    fn origins(snapshot: &Snapshot) -> Vec<String> {
        crate::server_data::manifests(snapshot)
            .unwrap()
            .into_iter()
            .map(|item| item.origin)
            .collect()
    }

    async fn retained_rows(ax: &ax_core::Ax, table: &str, node: &str) -> i64 {
        // The table name is a test constant, never input.
        sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT COUNT(*) FROM {table} WHERE node_id=?"
        )))
        .bind(node)
        .fetch_one(ax.db_pool())
        .await
        .unwrap()
    }

    /// A retained dataset manifest for `node`, as an earlier exchange of
    /// that node would have left it (a copy of the Primary's own manifest).
    async fn retain_dataset_of(ax: &ax_core::Ax, published: &Snapshot, node: &str) {
        let mut item = crate::server_data::manifests(published)
            .unwrap()
            .into_iter()
            .find(|item| item.origin == "primary")
            .unwrap();
        item.origin = node.into();
        sqlx::query("INSERT INTO ax_node_datasets VALUES ('team','project',?,?)")
            .bind(node)
            .bind(serde_json::to_string(&item).unwrap())
            .execute(ax.db_pool())
            .await
            .unwrap();
    }

    /// P14 plan decision 2 (finding F03): after `revoke_node_project` or
    /// `revoke_node`, the node's retained memories and datasets leave the
    /// published merge. Its rows stay.
    #[tokio::test]
    async fn revoked_node_contributions_leave_the_merge() {
        let dir = tempfile::tempdir().unwrap();
        let ax = ax_core::Ax::init(dir.path()).await.unwrap();
        let c = config(dir.path());
        let db = access_db(dir.path(), &["replica", "other"]).await;
        let first = publish_with_access(
            &c,
            "project",
            Some(&snapshot("replica", Some("Replica decision"))),
            &db,
        )
        .await
        .unwrap();
        retain_dataset_of(&ax, &first, "replica").await;
        let both = publish_with_access(
            &c,
            "project",
            Some(&snapshot("other", Some("Other decision"))),
            &db,
        )
        .await
        .unwrap();
        assert_eq!(bodies(&both), set(&["Replica decision", "Other decision"]));
        assert_eq!(origins(&both), vec!["primary", "replica"]);

        // The project grant of `replica` is revoked.
        assert!(
            ax_global_db::access::revoke_node_project(&db, "replica", "project")
                .await
                .unwrap()
        );
        let without_replica = publish_with_access(&c, "project", None, &db).await.unwrap();
        assert_eq!(bodies(&without_replica), set(&["Other decision"]));
        assert_eq!(origins(&without_replica), vec!["primary"]);

        // The node `other` is revoked everywhere.
        assert!(ax_global_db::access::revoke_node(&db, "other")
            .await
            .unwrap());
        let neither = publish_with_access(&c, "project", None, &db).await.unwrap();
        assert!(bodies(&neither).is_empty());
        assert_eq!(origins(&neither), vec!["primary"]);

        // Nothing was deleted: the retained contributions and the dataset
        // manifest are still there.
        assert_eq!(
            retained_rows(&ax, "ax_node_contributions", "replica").await,
            1
        );
        assert_eq!(
            retained_rows(&ax, "ax_node_contributions", "other").await,
            1
        );
        assert_eq!(retained_rows(&ax, "ax_node_datasets", "replica").await, 1);
    }

    /// A re-grant restores what revocation left out, because the rows were
    /// kept.
    #[tokio::test]
    async fn regranted_node_contributions_return() {
        let dir = tempfile::tempdir().unwrap();
        let ax = ax_core::Ax::init(dir.path()).await.unwrap();
        let c = config(dir.path());
        let db = access_db(dir.path(), &["replica"]).await;
        let first = publish_with_access(
            &c,
            "project",
            Some(&snapshot("replica", Some("Months of work"))),
            &db,
        )
        .await
        .unwrap();
        retain_dataset_of(&ax, &first, "replica").await;
        ax_global_db::access::revoke_node_project(&db, "replica", "project")
            .await
            .unwrap();
        let revoked = publish_with_access(&c, "project", None, &db).await.unwrap();
        assert!(bodies(&revoked).is_empty());
        assert_eq!(origins(&revoked), vec!["primary"]);

        ax_global_db::access::grant_node_project(&db, "replica", "project")
            .await
            .unwrap();
        let restored = publish_with_access(&c, "project", None, &db).await.unwrap();
        assert_eq!(bodies(&restored), set(&["Months of work"]));
        assert_eq!(origins(&restored), vec!["primary", "replica"]);

        // A node revoke followed by re-enrollment: allowing re-enrollment
        // alone (the node is `pending`) does not bring its contributions
        // back (P14-R10-F02); being trusted again does.
        ax_global_db::access::revoke_node(&db, "replica")
            .await
            .unwrap();
        assert!(bodies(&publish_with_access(&c, "project", None, &db).await.unwrap()).is_empty());
        assert!(
            ax_global_db::access::allow_node_reenrollment(&db, "replica")
                .await
                .unwrap()
        );
        assert!(bodies(&publish_with_access(&c, "project", None, &db).await.unwrap()).is_empty());
        ax_global_db::access::register_trusted_replica(&db, "replica", "replica", None, "project")
            .await
            .unwrap();
        assert_eq!(
            bodies(&publish_with_access(&c, "project", None, &db).await.unwrap()),
            set(&["Months of work"])
        );
    }

    /// The Primary's own contributions stay in the merge even when its node
    /// id is on the revoked list of its own access database.
    #[tokio::test]
    async fn primary_contribution_is_never_excluded() {
        let dir = tempfile::tempdir().unwrap();
        let ax = ax_core::Ax::init(dir.path()).await.unwrap();
        let c = config(dir.path());
        ax_memory::store::remember(
            ax.db_pool(),
            ax_memory::types::RememberInput {
                title: "Primary knowledge".into(),
                body: "The primary's own decision".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let db = access_db(dir.path(), &["primary"]).await;
        ax_global_db::access::revoke_node_project(&db, "primary", "project")
            .await
            .unwrap();
        ax_global_db::access::revoke_node(&db, "primary")
            .await
            .unwrap();
        assert_eq!(
            ax_global_db::access::revoked_nodes_for_project(&db, "project")
                .await
                .unwrap(),
            vec!["primary".to_string()]
        );
        let published = publish_with_access(&c, "project", None, &db).await.unwrap();
        assert_eq!(bodies(&published), set(&["The primary's own decision"]));
        assert_eq!(origins(&published), vec!["primary"]);
        // The direct form agrees.
        let direct = publish_excluding(&c, "project", None, &["primary".to_string()])
            .await
            .unwrap();
        assert_eq!(bodies(&direct), bodies(&published));
    }

    /// AC06: P14 changes no wire format. A published snapshot is schema 3
    /// with exactly its four files and the same JSON fields, the exchange
    /// reply keeps its fields, and the protocol header stays 3.
    #[tokio::test]
    async fn snapshot_wire_format_is_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let _ax = ax_core::Ax::init(dir.path()).await.unwrap();
        let c = config(dir.path());
        let db = access_db(dir.path(), &["replica"]).await;
        let published = publish_with_access(
            &c,
            "project",
            Some(&snapshot("replica", Some("Wire format"))),
            &db,
        )
        .await
        .unwrap();
        assert_eq!(published.schema_version, 3);
        assert_eq!(server_snapshot::MAX_SNAPSHOT_FILES, 4);
        assert_eq!(
            published
                .files
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            vec![
                "state/datasets.json",
                "state/memories.json",
                "state/rules.json",
                "state/skills.json"
            ]
        );
        assert_eq!(ax_db::replication::DATA_PATH, "state/datasets.json");
        assert_eq!(published.primary_node_id, "primary");
        assert_eq!(
            published.revision,
            server_snapshot::revision(&published).unwrap()
        );
        server_snapshot::validate(&published, "team", "project").unwrap();
        let fields = |value: Value| -> Vec<String> {
            let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
            keys.sort();
            keys
        };
        assert_eq!(
            fields(serde_json::to_value(&published).unwrap()),
            vec![
                "cluster_id",
                "files",
                "primary_node_id",
                "project_id",
                "revision",
                "schema_version"
            ]
        );
        let reply = ExchangeReply {
            snapshot: published.clone(),
            contributed_revision: "revision".into(),
            memory_conflicts: 0,
        };
        assert_eq!(
            fields(serde_json::to_value(&reply).unwrap()),
            vec!["contributed_revision", "memory_conflicts", "snapshot"]
        );
        // A published memory row has exactly the MemoryRow fields plus none
        // added by P14.
        let row = serde_json::from_str::<Vec<Value>>(&published.files["state/memories.json"])
            .unwrap()
            .remove(0);
        let template = serde_json::to_value(&memories(&published)[0]).unwrap();
        assert_eq!(fields(row), fields(template));
        // The protocol header both sides send and accept.
        assert_eq!(crate::server_replica::PROTOCOL, "3");
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert("x-ax-replication-protocol", "3".parse().unwrap());
        assert!(crate::server_replica::peer_warning(&headers).is_ok());
        headers.insert("x-ax-replication-protocol", "4".parse().unwrap());
        assert!(crate::server_replica::peer_warning(&headers).is_err());
    }
}

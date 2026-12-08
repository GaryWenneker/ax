//! Verified chunk transfer for the complete project datasets.
use crate::{
    server_config::{ProjectRegistration, ServerConfig},
    server_snapshot::Snapshot,
};
use ax_db::replication::{self, Dataset};

pub fn manifests(snapshot: &Snapshot) -> Result<Vec<Dataset>, String> {
    if snapshot.schema_version != 3 {
        return Err("complete replication requires protocol 3; update both nodes".into());
    }
    let items: Vec<Dataset> = serde_json::from_str(
        snapshot
            .files
            .get(replication::DATA_PATH)
            .ok_or("missing datasets")?,
    )
    .map_err(|e| e.to_string())?;
    replication::validate(&items).map_err(|e| e.to_string())?;
    if items.iter().any(|d| d.history.is_none()) {
        return Err("Snapshot lacks complete conversation history; update both nodes".into());
    }
    Ok(items)
}
fn project<'a>(config: &'a ServerConfig, id: &str) -> Result<&'a ProjectRegistration, String> {
    config
        .projects
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "project not registered".into())
}

pub async fn verify_contribution(
    config: &ServerConfig,
    id: &str,
    snapshot: &Snapshot,
) -> Result<(), String> {
    let items = manifests(snapshot)?;
    if items.len() != 1 || items[0].origin != snapshot.primary_node_id {
        return Err("dataset origin does not match the authenticated node".into());
    }
    let root = &project(config, id)?.path;
    let ax = ax_core::Ax::open(root).await.map_err(|e| e.to_string())?;
    replication::verify(root, ax.db_pool(), &items)
        .await
        .map_err(|e| e.to_string())?;
    for item in &items {
        let path = history_file(root, item).await?;
        ax_usage::replication::verify(&path, item.history_rows).await?;
    }
    for item in items {
        replication::pin(root, &item).map_err(|e| e.to_string())?;
    }
    Ok(())
}
fn url(
    config: &ServerConfig,
    project: &ProjectRegistration,
    hash: &str,
) -> Result<reqwest::Url, String> {
    reqwest::Url::parse(config.primary_url.as_deref().ok_or("missing primary URL")?)
        .map_err(|e| e.to_string())?
        .join(&format!("/v1/projects/{}/chunks/{hash}", project.id))
        .map_err(|e| e.to_string())
}
/// Errors keep the primary's HTTP status (P14-R10-F06).
pub async fn upload(
    client: &reqwest::Client,
    config: &ServerConfig,
    project: &ProjectRegistration,
    snapshot: &Snapshot,
) -> Result<(), crate::server_replica::ReplicationError> {
    let token = crate::server_replica::node_credential(config)?;
    for hash in replication::hashes(&manifests(snapshot)?) {
        let url = url(config, project, &hash)?;
        let head = client
            .head(url.clone())
            .bearer_auth(&token)
            .header("x-ax-node-id", &config.node_id)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if head.status().is_success() {
            continue;
        }
        if head.status() != reqwest::StatusCode::NOT_FOUND {
            return Err(crate::server_replica::refused("chunk check", head.status()));
        }
        let root = project.path.clone();
        let id = hash.clone();
        let bytes = tokio::task::spawn_blocking(move || replication::read_chunk(&root, &id))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        let response = client
            .put(url)
            .bearer_auth(&token)
            .header("x-ax-node-id", &config.node_id)
            .header("content-type", "application/octet-stream")
            .body(bytes)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !response.status().is_success() {
            return Err(crate::server_replica::refused(
                "chunk upload",
                response.status(),
            ));
        }
    }
    Ok(())
}
/// Errors keep the primary's HTTP status (P14-R10-F06).
pub async fn download(
    client: &reqwest::Client,
    config: &ServerConfig,
    project: &ProjectRegistration,
    snapshot: &Snapshot,
) -> Result<(), crate::server_replica::ReplicationError> {
    let items = manifests(snapshot)?;
    let token = crate::server_replica::node_credential(config)?;
    for hash in replication::hashes(&items) {
        let root = project.path.clone();
        let id = hash.clone();
        if tokio::task::spawn_blocking(move || replication::read_chunk(&root, &id))
            .await
            .map_err(|e| e.to_string())?
            .is_ok()
        {
            continue;
        }
        let mut response = client
            .get(url(config, project, &hash)?)
            .bearer_auth(&token)
            .header("x-ax-node-id", &config.node_id)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !response.status().is_success() {
            return Err(crate::server_replica::refused(
                "chunk download",
                response.status(),
            ));
        }
        if response
            .content_length()
            .is_some_and(|n| n > replication::CHUNK_BYTES as u64)
        {
            return Err("chunk response too large".into());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
            if bytes.len().saturating_add(chunk.len()) > replication::CHUNK_BYTES {
                return Err("chunk response exceeded limit".into());
            }
            bytes.extend_from_slice(&chunk);
        }
        let root = project.path.clone();
        tokio::task::spawn_blocking(move || replication::store_chunk(&root, &hash, &bytes))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
    }
    for item in items {
        replication::pin(&project.path, &item).map_err(|e| e.to_string())?;
    }
    Ok(())
}
pub async fn apply(config: &ServerConfig, snapshot: &Snapshot) -> Result<(), String> {
    let root = &project(config, &snapshot.project_id)?.path;
    let ax = ax_core::Ax::open(root).await.map_err(|e| e.to_string())?;
    let items = manifests(snapshot)?;
    for item in items.iter().filter(|d| d.origin != config.node_id) {
        let path = history_file(root, item).await?;
        ax_usage::replication::verify(&path, item.history_rows).await?;
    }
    replication::project(root, &config.node_id, ax.db_pool(), &items)
        .await
        .map_err(|e| e.to_string())?;
    for item in items.iter().filter(|d| d.origin != config.node_id) {
        let path = history_file(root, item).await?;
        ax_usage::replication::project(root, &item.origin, &path, item.history_rows).await?;
    }
    Ok(())
}

async fn history_file(
    root: &std::path::Path,
    item: &Dataset,
) -> Result<std::path::PathBuf, String> {
    let history = item.history.clone().ok_or("Missing conversation history")?;
    let path = root.join(".ax/server/datasets").join(&item.origin);
    match std::fs::symlink_metadata(&path) {
        Ok(m) if !m.is_dir() || m.file_type().is_symlink() => {
            return Err("Unsafe history directory".into())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            std::fs::create_dir(&path).map_err(|e| e.to_string())?
        }
        Err(e) => return Err(e.to_string()),
        _ => {}
    }
    let path = path.join(format!("history-{}.db", history.digest));
    let root = root.to_owned();
    let dest = path.clone();
    tokio::task::spawn_blocking(move || replication::assemble(&root, &history, &dest))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    Ok(path)
}
